//! The orders in the chat. The model says which agents an order needs, or which order some words are about; what an order may
//! do is read here from what the user typed. What needs no model («1» to its question, «pausa el encargo de pagos», «sí» to a
//! plan) is understood here too, also while the chat is busy with something else.
use super::model::{cut, Asks, Change, Command, Land, Order, Question, Reply, State as Stage, Status, Step, Telling, Work};
use super::words::{self, Say, Whom};
use super::{says, trees};
use crate::aether::investigation_intent::fold;
use crate::aether::protocol::{parse_answer, Answer};
use crate::aether::read_progress::bare_session_id;
use crate::aether::refusal::{self, Because};
use crate::aether::{batch, processes, questionnaire, recent_turns, record_turn, Aether, AetherEvent, Call, ToolOutcome};
use crate::assistant::{base_name, clean, redact};
use crate::collector::now_ms;
use crate::persistence::{orders::Told, Memory};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub(in crate::aether) const START: &str = "start_order";
pub(in crate::aether) const TELL: &str = "order_tell";
pub(in crate::aether) const STATUS: &str = "orders_status";
pub(in crate::aether) const TOOLS: [&str; 3] = [START, TELL, STATUS];

/// Messages with something pasted in them whose typed part is remembered.
const TYPED: usize = 20;
/// How long an order that ended is still listed.
const DAY_MS: u64 = 24 * 60 * 60_000;
/// Of their last messages, how many keep when they were sent.
const SAID: usize = 50;
/// How far back an order counts as begun with words that nobody saw typed here: they came back from disk with its news.
const MONTH_MS: u64 = 30 * DAY_MS;
/// Of an id, what is shown and what is enough to name an order.
const ID_CHARS: usize = 8;
const ID_ENOUGH: usize = 6;
const LISTED: usize = 12;

/// What launches, joins or builds by hand: not for a turn whose words are a whole order.
const BY_HAND: [&str; 7] = ["dispatch_mission", "start_agent", "dispatch_pipeline", "workbench_start", "worktrees_integrate_apply",
    "schedule_worktree_integration", "integrate_agent_projects"];

/// What the model reads, once, when a turn whose words are an order ends without having begun it.
pub(in crate::aether) const NUDGE: &str = "[AETHER: your last reply ended this turn without calling start_order, so nothing began; that reply was not shown. The user's words are an order: agents, and what comes after them. Call start_order now, in this reply, with one agent per independent part. Reply with \"say\" and no calls only when you need an answer of theirs first, and then do not say or imply that anything was, is being or will be started.]\n";

const GUIDE: &str = "
ORDERS (encargos): work of agents that AETHER takes to its end by itself, also with this window closed. It launches and follows them, replaces the ones that fall, joins their branches into main or the target branch, checks and builds, repairs what fails and leaves the result where the user said — keeping this chat free and responsive.
- Prefer delegating multi-part implementation, feature work, and post-agent merges/verification via start_order instead of executing heavy work inline. When the user asks for agents and for what comes after them (join, test, build, leave it in a branch), call start_order once and nothing else for that: never launch, join, schedule or build it yourself. You only split the work: one agent per independent part, with a task that stands alone, because it reads nothing of this chat. Where it ends, where it is checked and whether it is built are read from the user's own words; into, where, build and ask_before only say what you understood, for the plan they may be shown.
- Words of the user about an order that goes on are given to it with order_tell: AETHER reads the answer or the change from what they typed. Never answer for them, and ask them when it is not clear which order it is.
- One call for each project of the message. Nothing of an order needs you to wait for it or to look at it again.
- When what it understood is not enough to begin, start_order shows the user the plan. Once they say yes, call it again the same way: it begins that plan.
{\"tool\":\"start_order\",\"args\":{\"repo\":\"absolute path\",\"title\":\"few words\",\"agents\":[{\"title\":\"few words\",\"task\":\"all it has to know\",\"after\":[1],\"program\":\"only if the user named it\",\"model\":\"optional\",\"effort\":\"optional\",\"profile\":\"optional\"}],\"order\":\"optional id of an open one, to add these agents to it\",\"into\":\"optional branch, or apart\",\"where\":\"optional cloud|here\",\"build\":\"optional true\",\"ask_before\":\"optional true\",\"then\":\"optional: what else they asked for once it ends\"}}
";
/// What is enough while one is open and the message is about something else.
const MANAGE: &str = "{\"tool\":\"order_tell\",\"args\":{\"id\":\"id or title\",\"as\":\"words (it answers or changes the order)|agent (it is for one of its agents)|without (go on without a step)\",\"step\":\"optional: which agent or step\"}}   (carries what the user typed in this message)
{\"tool\":\"orders_status\",\"args\":{\"id\":\"optional\"}}   (read-only: steps, agents, problems, decisions, questions)
";

/// What a call about an order leaves said.
pub(super) enum Said {
    /// The user reads it as it is, and the turn has nothing else to do.
    Ends(String),
    /// The same, and it waits for what they answer.
    Asks(String),
    /// The user reads it as it is at once, and the model goes on with what else they asked.
    Shown(String),
    /// Only the model reads it.
    Goes(String),
}

/// What the model reads before what the user asked for after an order that went well.
const LEFT: &str = "El encargo ya hizo su parte y el usuario ya leyó cómo terminó: no repitas nada de eso. De lo que pidió queda esto, que es para ti: ";

/// What the model reads with what the user has read already.
const READ: &str = "El usuario ya leyó lo de abajo: no lo repitas. Sigue con lo demás que pidió en su mensaje. Si no queda nada, termina con una frase corta.";

type Carrier = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// What some words do to the orders, ready to be done. It says what to answer.
pub(crate) type Deed = Box<dyn FnOnce(&Aether) -> String + Send>;

/// What the chat keeps of the orders while the program is open. The orders themselves are in the store.
#[derive(Default)]
pub(in crate::aether) struct State {
    /// One begins at a time, so that the same words never begin two.
    starting: Mutex<()>,
    seen: Mutex<Seen>,
    /// Sees to it that a process carries them. Only a window has one.
    carrier: OnceLock<Carrier>,
    calling: Arc<AtomicBool>,
    trouble: Arc<Mutex<Trouble>>,
}

#[derive(Default)]
struct Seen {
    /// What was typed of each message that carried something pasted or quoted.
    typed: VecDeque<(String, String)>,
    wrote_ms: u64,
    /// Their last messages, in one line, and when each was sent.
    said: VecDeque<(String, u64)>,
    shown: Option<Shown>,
    /// Words that no order could be made for, or whose order is over: what they ask is done with the other tools.
    by_hand: VecDeque<String>,
    which: Option<Which>,
    /// What a turn ended with: all of it is for the user to read.
    last: String,
}

/// An order that is ready to begin.
pub(super) struct Plan {
    pub order: Order,
    pub branches: Vec<String>,
    pub not_there: Option<(&'static str, bool)>,
    pub note: &'static str,
    /// Its message asked for something else too, which is for the model to go on with.
    pub more: bool,
}

impl Plan {
    /// Their «sí» stays with what they wrote for it.
    pub(super) fn agreed(mut self, words: &str) -> Self {
        self.order.grant.later.push(super::model::Said { ms: now_ms(), words: redact(words.trim()) });
        self
    }
}

/// One that waits for a «sí».
struct Shown {
    chat: Option<String>,
    plan: Plan,
    text: String,
    at: u64,
    /// The user wrote something after it: this message is the last one it has to do with.
    answered: bool,
}

/// «¿Cuál?»: what they asked for, of one of these.
#[derive(Clone)]
struct Which { chat: Option<String>, say: Say, text: String, at: u64, orders: Vec<(String, String)> }

/// Why nobody carries them, told once.
#[derive(Default)]
struct Trouble { now: Option<String>, told: Option<String> }

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> { what.lock().unwrap_or_else(|e| e.into_inner()) }

impl State {
    pub(super) fn one_start(&self) -> MutexGuard<'_, ()> { lock(&self.starting) }

    fn seen(&self) -> MutexGuard<'_, Seen> { lock(&self.seen) }

    /// The user sent a message. `typed`: what they wrote of it, without what they pasted or quoted.
    pub(in crate::aether) fn heard(&self, chat: Option<&str>, whole: &str, typed: Option<&str>, now: u64) {
        let mut seen = self.seen();
        seen.wrote_ms = now;
        seen.said.push_back((one_line(whole), now));
        if seen.said.len() > SAID { seen.said.pop_front(); }
        seen.which = None;
        if let Some(typed) = typed.map(str::trim).filter(|typed| *typed != whole.trim()) {
            seen.typed.push_back((whole.trim().to_owned(), typed.to_owned()));
            if seen.typed.len() > TYPED { seen.typed.pop_front(); }
        }
        if seen.shown.as_ref().is_some_and(|shown| shown.chat.as_deref() == chat) {
            seen.shown = seen.shown.take().filter(|shown| !shown.answered).map(|shown| Shown { answered: true, ..shown });
        }
    }

    /// `text` with only what was typed of each message it holds, as it was written or in one line.
    pub(in crate::aether) fn only_typed(&self, text: &str) -> String {
        let without = |text: String, (whole, typed): &(String, String)| text.replace(whole, typed).replace(&one_line(whole), &one_line(typed));
        self.seen().typed.iter().fold(text.to_owned(), without).trim().to_owned()
    }

    /// The conversation is forgotten: no plan waits for a «sí» in it, and no question about which order.
    pub(in crate::aether) fn forget(&self, chat: Option<&str>) {
        let mut seen = self.seen();
        seen.shown.take_if(|shown| shown.chat.as_deref() == chat);
        seen.which.take_if(|which| which.chat.as_deref() == chat);
    }

    /// Whether `text` is what a turn says of an order, which is never cut.
    pub(in crate::aether) fn says(&self, text: &str) -> bool {
        let seen = self.seen();
        !seen.last.is_empty() && text.contains(seen.last.as_str())
    }

    pub(super) fn by_hand(&self, words: &str) {
        let mut seen = self.seen();
        seen.by_hand.push_back(one_line(words));
        if seen.by_hand.len() > TYPED { seen.by_hand.pop_front(); }
    }

    fn is_by_hand(&self, words: &str) -> bool { self.seen().by_hand.contains(&one_line(words)) }

    /// When they last sent that message here.
    fn said_at(&self, message: &str) -> Option<u64> {
        let message = one_line(message);
        self.seen().said.iter().rev().find(|(said, _)| *said == message).map(|(_, at)| *at)
    }

    pub(super) fn show(&self, chat: Option<String>, plan: Plan, text: &str) { self.seen().shown = Some(Shown { chat, plan, text: text.to_owned(), at: now_ms(), answered: false }); }

    /// What the plan that this message answers was about.
    pub(super) fn answered(&self, chat: Option<&str>) -> Option<String> {
        self.seen().shown.as_ref().filter(|shown| shown.answered && shown.chat.as_deref() == chat).map(|shown| shown.plan.order.grant.words.clone())
    }

    /// The plan that this message answers, when it is about that project.
    pub(super) fn take_answered(&self, chat: Option<&str>, repo: &str) -> Option<Plan> {
        self.seen().shown.take_if(|shown| shown.answered && shown.chat.as_deref() == chat && shown.plan.order.repo == repo).map(|shown| shown.plan)
    }

    /// The plan that waits for a «sí» in that chat: its text, when it was shown, and whether the model has to go on after it.
    fn waits(&self, chat: Option<&str>) -> Option<(String, u64, bool)> {
        self.seen().shown.as_ref().filter(|shown| !shown.answered && shown.chat.as_deref() == chat).map(|shown| (shown.text.clone(), shown.at, shown.plan.more))
    }

    fn take_plan(&self) -> Option<Plan> { self.seen().shown.take().map(|shown| shown.plan) }
}

impl Aether {
    // ---- the tools ---------------------------------------------------------------------------------------------------

    pub(in crate::aether) fn order_tool(&self, call: &Call) -> ToolOutcome {
        let said = match call.tool.as_str() {
            START => self.start_order(call),
            TELL => self.tell_order(call),
            _ => self.look_at_orders(call).map(Said::Goes),
        };
        let done = |text: &str| self.emit(AetherEvent::Tool { tool: call.tool.clone(), ok: true, summary: clean(text.lines().next().unwrap_or_default(), 160).replace("**", "") });
        if let Ok(Said::Ends(text) | Said::Asks(text)) = &said { self.orders.seen().last = text.trim().to_owned(); }
        match said {
            Ok(Said::Ends(text)) => {
                done(&text);
                // The turn ends here and nothing waits for an answer: its line is closed already.
                *self.call_in_flight.lock().unwrap() = None;
                ToolOutcome::Ask(text)
            }
            Ok(Said::Asks(text)) => ToolOutcome::Ask(text),
            Ok(Said::Shown(text)) => {
                done(&text);
                self.keep_line("aether", &text);
                Self::emit_background_notice(&self.me.get().cloned().unwrap_or_default(), &self.sink, self.conversation_key().as_deref(), text.clone());
                ToolOutcome::Result(format!("{READ}\n{text}"))
            }
            Ok(Said::Goes(text)) => { done(if call.tool == STATUS { "" } else { &text }); ToolOutcome::Result(text) }
            Err(why) => self.refuse(&call.tool, &why),
        }
    }

    /// What the user typed for this turn: without what they pasted or quoted, and nothing in a turn they did not ask for.
    pub(super) fn own_words(&self) -> String { self.orders.only_typed(&self.order_text()) }

    /// What they had asked for before this message, when it goes on with that: the plan that it answers, or an order of theirs
    /// that is still open.
    pub(super) fn went_before(&self) -> Option<String> {
        let kept = || self.kept_order().filter(|_| !self.waits.goes_on()).map(|order| self.orders.only_typed(&questionnaire::chosen(&order)));
        self.orders.answered(self.conversation_key().as_deref()).or_else(kept)
    }

    /// Those words with the ones that they go on with.
    pub(super) fn order_words(&self) -> String {
        let typed = self.own_words();
        match self.went_before() {
            Some(before) if !typed.is_empty() => if one_line(&before).ends_with(&one_line(&typed)) { before } else { format!("{before}\n{typed}") },
            _ => typed,
        }
    }

    /// The order that `words`, the ones of this turn, have already begun: with this message, or before it when it only goes on
    /// with what they had asked for. The same words in a message of its own are another order.
    pub(super) fn begun(&self, memory: &Memory, words: &str, of: impl Fn(&Order) -> bool) -> Result<Option<Order>, String> {
        let chat = self.orders_chat();
        let since = match self.kept_order() {
            Some(order) if self.orders.answered(self.conversation_key().as_deref()).is_none() =>
                self.orders.said_at(questionnaire::asked_for(&order)).unwrap_or_else(|| now_ms().saturating_sub(MONTH_MS)),
            _ => self.orders.seen().wrote_ms,
        };
        let (orders, kept) = (memory.orders_seen(since).map_err(|why| Because::State.says(&why))?, redact(words));
        Ok(orders.into_iter().rev().find(|order| order.conversation == chat && order.created_ms >= since && speaks_for(order, &kept) && of(order)))
    }

    /// The chat that keeps what is said of an order. None for one that is not kept, where its news would stay on disk.
    pub(super) fn orders_chat(&self) -> Option<String> { self.conversation_key().filter(|_| self.keeps_chat()) }

    fn keeps_chat(&self) -> bool {
        let named = self.conversation_key().is_some() && self.assistant.memory().is_some();
        self.thread.portable.saves_lines(&self.assistant.engine_snapshot(), named)
    }

    /// A line of the chat that no turn writes.
    fn keep_line(&self, role: &str, text: &str) {
        let (chat, now) = (self.conversation_key(), now_ms());
        match self.assistant.memory().filter(|_| self.keeps_chat()) {
            Some(memory) => { let _ = record_turn(&memory, chat.as_ref(), role, text, now); }
            None => self.thread.add_turn(chat.as_ref(), role, text, now),
        }
    }

    /// Words of the user for an order that goes on. The model says which one and whom they are for, never what they mean.
    fn tell_order(&self, call: &Call) -> Result<Said, String> {
        let typed = self.own_words();
        if typed.is_empty() { return Err(Because::Permission.says("un encargo solo cambia por lo que el usuario escribe en este chat")); }
        let memory = self.order_memory()?;
        let open = memory.orders_seen(u64::MAX).map_err(|why| Because::State.says(&why))?;
        let order = read_in(&open, &call.text("id"))?;
        let words = redact(&typed);
        let found = match call.text("as").as_str() {
            "agent" => {
                let step = step_in(order, &call.text("step"), |step| matches!(step.work, Work::Agent { .. }))?;
                vec![match &step.question {
                    Some(asked) if step.state == Stage::Asking && asked.asks == Asks::Agent => answer(step, asked, Reply::Tell(words.clone()), &words),
                    _ => change(order, Change::Tell { step: step.id.clone(), text: words.clone() }, &words),
                }]
            }
            "without" => {
                if !leaves_out(&typed) { return Err(Because::Arguments.says("el usuario no pidió dejar nada fuera. Pregúntale antes, con el nombre de lo que quedaría fuera")); }
                let step = step_in(order, &call.text("step"), |_| true)?;
                vec![match &step.question {
                    Some(asked) if step.state == Stage::Asking => answer(step, asked, Reply::Without, &words),
                    _ => change(order, Change::Without { step: step.id.clone() }, &words),
                }]
            }
            _ => {
                // Its only question: with more, a number may be for another one.
                if order.questions().count() == 1 && order.questions().any(|(_, asked)| calls_off(asked, &typed)) { return self.command(std::slice::from_ref(order), Say::Cancel).map(Said::Goes); }
                let names = [(order.id.clone(), order.title.clone())];
                match words::say(&typed, &names) {
                    Some((Say::How, _)) => return Ok(Said::Goes(says::summary(order))),
                    Some((say, _)) => return self.command(std::slice::from_ref(order), say).map(Said::Goes),
                    None => {}
                }
                let found = self.read_for(order, &typed, &words);
                if found.is_empty() {
                    return Err(Because::Arguments.says(&format!("no leo en sus palabras qué cambia de «{}». Si son para uno de sus agentes usa as: agent; si no, pregúntale qué quiere con una pregunta corta", order.title)));
                }
                found
            }
        };
        self.give(&memory, order, found).map(Said::Goes)
    }

    /// What `typed` answers of an order, and what it changes of it besides. `words`: the same, as it is kept.
    fn read_for(&self, order: &Order, typed: &str, words: &str) -> Vec<(Command, String)> {
        let branches = trees::branches(&*self.runner, Path::new(&order.repo)).unwrap_or_default();
        let mut found = replies(order, typed, words, &branches);
        let replied = |which: fn(&Reply) -> bool| found.iter().any(|(command, _)| matches!(command, Command::Answer { reply, .. } if which(reply)));
        let (land, place) = (replied(|reply| matches!(reply, Reply::Branch(_) | Reply::Apart | Reply::Without)), replied(|reply| matches!(reply, Reply::Place(_))));
        let asked = words::changes(typed, &branches);
        let changes = asked.land.filter(|land_in| !land && *land_in != Land::Unsaid).map(Change::Land).into_iter()
            .chain(asked.place.filter(|_| !place).map(Change::Place)).chain(asked.build.map(Change::Build))
            .chain(asked.holds.into_iter().map(|(hold, wait)| Change::Hold(hold, wait)));
        let changes: Vec<_> = changes.map(|what| change(order, what, words)).collect();
        found.extend(changes);
        found
    }

    /// Writes down what was understood for an order, and says it back.
    fn give(&self, memory: &Memory, order: &Order, found: Vec<(Command, String)>) -> Result<String, String> {
        let now = now_ms();
        let mut done = Vec::with_capacity(found.len());
        for (command, said) in found {
            if !memory.order_command(&order.id, &command, now).map_err(|why| Because::State.says(&why))? { return Err(Because::State.says(&format!("«{}» ya terminó", order.title))); }
            done.push(said);
        }
        self.carry_orders();
        Ok(says::noted(order, &done))
    }

    /// The same for one that is the same for all of them.
    fn command(&self, orders: &[Order], say: Say) -> Result<String, String> {
        let command = match say {
            Say::Pause => Command::Pause,
            Say::Resume => Command::Resume,
            Say::Cancel => Command::Cancel,
            Say::How => return Ok(says::told(say, orders)),
        };
        let (memory, now) = (self.order_memory()?, now_ms());
        for order in orders {
            if !memory.order_command(&order.id, &command, now).map_err(|why| Because::State.says(&why))? && orders.len() == 1 { return Err(Because::State.says(&format!("«{}» ya terminó", order.title))); }
        }
        self.carry_orders();
        Ok(says::told(say, orders))
    }

    fn order_memory(&self) -> Result<Arc<Memory>, String> { self.assistant.memory().ok_or_else(|| Because::State.says("ahora no puedo leer los encargos")) }

    // ---- what needs no model -----------------------------------------------------------------------------------------

    /// Words for the orders that need no turn, also while one runs. What comes back does what they ask and answers in the
    /// chat: on a thread of its own, because another process may be writing.
    pub(crate) fn order_control(&self, text: &str) -> Option<Box<dyn FnOnce() + Send>> {
        let (deed, me, text) = (self.order_say(text, false)?, self.me.get()?.upgrade()?, text.trim().to_owned());
        Some(Box::new(move || {
            let said = me.order_done(&text, deed);
            Self::emit_background_notice(&Arc::downgrade(&me), &me.sink, me.conversation_key().as_deref(), said);
        }))
    }

    /// Does it, and keeps in the chat what they wrote and what it answers.
    pub(in crate::aether) fn order_done(&self, text: &str, deed: Deed) -> String {
        self.keep_line("user", text.trim());
        let said = deed(self);
        self.keep_line("aether", &said);
        said
    }

    /// What the user says to the orders in so many words. `None`: it is for the model. `git`: whether there is time to ask it.
    pub(in crate::aether) fn order_say(&self, text: &str, git: bool) -> Option<Deed> {
        if !self.direct_chat() || self.read_only_host() { return None; }
        let memory = self.assistant.memory()?;
        let chat = self.conversation_key();
        // A card, a form or the options of an answer take the short ones first.
        let free = self.nothing_asked() && !self.options_open();
        if let Some(deed) = free.then(|| self.answer_plan(chat.as_deref(), text)).flatten() { return Some(deed); }
        let open = memory.orders_seen(u64::MAX).ok().filter(|orders| !orders.is_empty())?;
        let plain = |done: Result<String, String>| done.unwrap_or_else(|why| refusal::bare(&why).to_owned());
        let does = |say: Say, orders: Vec<Order>| -> Deed { Box::new(move |aether: &Aether| plain(aether.command(&orders, say))) };
        if let Some((say, one)) = free.then(|| self.which_one(chat.as_deref(), text)).flatten() {
            return Some(does(say, open.into_iter().filter(|order| order.id == one).collect()));
        }
        let ends = |order: &&Order| order.questions().any(|(_, asked)| self.said_last(&asked.text) && calls_off(asked, text));
        if let Some(order) = open.iter().find(|order| free && ends(order)).cloned() { return Some(does(Say::Cancel, vec![order])); }
        let names: Vec<(String, String)> = open.iter().map(|order| (order.id.clone(), order.title.clone())).collect();
        if let Some((say, whom)) = words::say(text, &names) {
            let fits = |order: &&Order| match say { Say::Pause => order.status == Status::Working, Say::Resume => order.status == Status::Paused, Say::Cancel | Say::How => true };
            // «Pausa» alone is for an order when the chat was talking about one.
            if whom == Whom::Any && !fold(text).contains("encargo") && !(free && self.talks_of(&open)) { return None; }
            let found: Vec<Order> = open.iter().filter(|order| match &whom { Whom::One(id) => order.id == *id, _ => fits(order) }).cloned().collect();
            return match found.len() {
                0 => None,
                2.. if whom == Whom::Any && say != Say::How => Some(Box::new(move |aether: &Aether| aether.ask_which(chat, say, &found))),
                _ => Some(does(say, found)),
            };
        }
        // A short answer to what an order asked: only when that is the last thing that was said here.
        let order = open.into_iter().find(|order| free && order.questions().any(|(_, asked)| self.said_last(&asked.text)))?;
        let words = redact(text);
        let listed: Vec<String> = order.questions().filter(|(_, asked)| asked.asks == Asks::Target).flat_map(|(_, asked)| asked.options.clone()).collect();
        let mut found = replies(&order, text, &words, &listed);
        // Git is asked only for the name of a branch that the question did not list.
        if git && found.is_empty() && !listed.is_empty() {
            found = replies(&order, text, &words, &trees::branches(&*self.runner, Path::new(&order.repo)).unwrap_or_default());
        }
        (!found.is_empty()).then(|| -> Deed { Box::new(move |aether: &Aether| plain(aether.order_memory().and_then(|memory| aether.give(&memory, &order, found)))) })
    }

    /// «Sí» or «no» to the plan that was just shown.
    fn answer_plan(&self, chat: Option<&str>, text: &str) -> Option<Deed> {
        let (waits, at, more) = self.orders.waits(chat)?;
        if !self.nothing_since(at, &waits) { return None; }
        match parse_answer(text) {
            Answer::Yes if !more => {
                let plan = self.orders.take_plan()?.agreed(text);
                Some(Box::new(move |aether: &Aether| aether.order_memory().and_then(|memory| aether.launch_order(&memory, plan, now_ms()))
                    .unwrap_or_else(|why| format!("No pude partir: {}.", refusal::bare(&why).trim_end_matches('.')))))
            }
            Answer::No if !more => { self.orders.take_plan(); Some(Box::new(|_: &Aether| "Listo, no partí nada.".to_owned())) }
            _ => None,
        }
    }

    /// Whether the last answer of this chat left options on screen.
    fn options_open(&self) -> bool {
        self.last_options.lock().unwrap_or_else(|e| e.into_inner()).get(&self.conversation_key()).is_some_and(|offered| !offered.labels.is_empty())
    }

    fn ask_which(&self, chat: Option<String>, say: Say, orders: &[Order]) -> String {
        let text = says::which_order(say, orders);
        let orders = orders.iter().map(|order| (order.id.clone(), order.title.clone())).collect();
        self.orders.seen().which = Some(Which { chat, say, text: text.clone(), at: now_ms(), orders });
        text
    }

    fn which_one(&self, chat: Option<&str>, text: &str) -> Option<(Say, String)> {
        let which = self.orders.seen().which.clone().filter(|which| which.chat.as_deref() == chat)?;
        if !self.nothing_since(which.at, &which.text) { return None; }
        let titles: Vec<String> = which.orders.iter().map(|(_, title)| title.clone()).collect();
        let one = words::choice(text, &titles).and_then(|at| which.orders.get(at)).map(|(id, _)| id.clone())
            .or_else(|| words::named(text, &which.orders).map(str::to_owned))?;
        self.orders.seen().which = None;
        Some((which.say, one))
    }

    /// The last thing that was said in this chat, also in one that is not written down: when, who and what.
    fn last_said(&self) -> Option<(u64, String, String)> {
        let chat = self.conversation_key();
        let kept = self.assistant.memory().and_then(|memory| recent_turns(&memory, chat.as_ref(), 1).pop()).map(|turn| (turn.ts, turn.role, turn.text));
        kept.into_iter().chain(self.thread.turns(chat.as_ref()).pop()).max_by_key(|(at, ..)| *at)
    }

    /// Whether `text` is the last thing that was said in this chat.
    fn said_last(&self, text: &str) -> bool { self.last_said().is_some_and(|(_, role, last)| role == "aether" && last.contains(text)) }

    /// Whether nothing else was said since `at`, when this chat said `text`.
    fn nothing_since(&self, at: u64, text: &str) -> bool { self.last_said().is_none_or(|(when, role, last)| when < at || role == "aether" && last.contains(text)) }

    /// Whether the last thing that was said here is about one of them.
    fn talks_of(&self, orders: &[Order]) -> bool {
        self.last_said().is_some_and(|(_, role, last)| role == "aether" && orders.iter().any(|order| last.contains(&format!("«{}»", order.title)) || last.contains(&format!("**{}**", order.title))))
    }

    // ---- what a turn knows and may do --------------------------------------------------------------------------------

    /// The tools of the orders for a turn: whole when its words are about one, and short while one is open.
    pub(in crate::aether) fn orders_prompt(&self, user: &str) -> String {
        if !self.direct_chat() || self.read_only_host() { return String::new(); }
        let open = self.assistant.memory().and_then(|memory| memory.orders_seen(u64::MAX).ok()).unwrap_or_default();
        let about = fold(user).contains("encargo") || TOOLS.iter().any(|tool| user.contains(tool)) || words::asked(user, &[]).is_some();
        if !about && open.is_empty() { return String::new(); }
        let mut text = if about { format!("{GUIDE}{MANAGE}") } else { format!("\n{MANAGE}") };
        if !open.is_empty() {
            text.push_str("Open orders, which go on by themselves:\n");
            for order in open.iter().rev().take(LISTED) {
                let (done, all) = order.tally();
                let asks: Vec<String> = order.questions().map(|(step, asked)| format!(" · asks the user about «{}»: {}", step.title, cut(&says::with_options(&asked.text, &asked.options), 400))).collect();
                let paused = if order.status == Status::Paused { ", paused" } else { "" };
                text.push_str(&format!("- {} «{}» · {} · {done} of {all} steps{paused}{}\n", short(&order.id), clean(&order.title, 80), base_name(&order.repo), clean(&asks.concat(), 900)));
            }
        }
        text
    }

    /// Why a call that launches, joins or builds by hand is not for this turn: its words are an order, and orders have a way
    /// that goes on without the chat.
    pub(in crate::aether) fn order_refuses(&self, call: &Call) -> Option<String> {
        let by_hand = |call: &Call| BY_HAND.contains(&call.tool.as_str())
            || call.tool == "cloud_machine" && matches!(call.text("action").as_str(), "build" | "deliver")
            || processes::is_build_command(&call.text("command"));
        let any = if call.tool == batch::TOOL { batch::calls(call).is_ok_and(|calls| calls.iter().any(by_hand)) } else { by_hand(call) };
        if !any { return None; }
        let words = self.order_words();
        if !is_whole(&words) || self.orders.is_by_hand(&words) { return None; }
        let memory = self.assistant.memory()?;
        Some(Because::State.says(&match self.begun(&memory, &words, |_| true).ok()? {
            Some(order) if order.ended_ms.is_none() => format!("de eso ya se encarga «{}» ({}), que sigue solo. No lo hagas tú también", order.title, short(&order.id)),
            Some(order) => format!("de eso ya se encargó «{}» ({}), que terminó. No lo hagas otra vez", order.title, short(&order.id)),
            None => super::start::way_in(),
        }))
    }

    /// Why a saved session is not for anybody else to open: an order that goes on is using it.
    pub(in crate::aether) fn order_with_session(&self, session: &str) -> Option<String> {
        let open = self.assistant.memory()?.orders_seen(u64::MAX).ok()?;
        let uses = |step: &Step| matches!(step.state, Stage::Working | Stage::Asking)
            && step.runs.last().and_then(|run| run.session.as_deref()).is_some_and(|used| bare_session_id(used) == bare_session_id(session));
        let (order, step) = open.iter().find_map(|order| order.steps.iter().find(|step| uses(step)).map(|step| (order, step)))?;
        Some(Because::State.says(&format!("esa sesión es de «{}», del encargo «{}» ({}), que la sigue solo. Lo que el usuario quiera decirle va con order_tell", step.title, order.title, short(&order.id))))
    }

    /// Whether the words of this turn are a whole order that has not begun, which ends with a call and never with a sentence.
    pub(in crate::aether) fn asks_for_an_order(&self) -> bool {
        let words = self.order_words();
        is_whole(&words) && !self.orders.is_by_hand(&words)
            && !self.assistant.memory().is_some_and(|memory| self.begun(&memory, &words, |_| true).is_ok_and(|order| order.is_some()))
    }

    /// Whether an order that this chat gave is not over: the chat tells how it ends.
    pub(in crate::aether) fn orders_go_on(&self) -> bool {
        let chat = self.orders_chat();
        self.assistant.memory().and_then(|memory| memory.orders_seen(u64::MAX).ok()).is_some_and(|orders| orders.iter().any(|order| order.conversation == chat))
    }

    /// What there is to know of the orders, as data.
    fn look_at_orders(&self, call: &Call) -> Result<String, String> {
        let (memory, now) = (self.order_memory()?, now_ms());
        let seen = memory.orders_seen(now.saturating_sub(DAY_MS)).map_err(|why| Because::State.says(&why))?;
        let id = call.text("id");
        if id.is_empty() {
            let list: Vec<Value> = seen.iter().rev().take(LISTED).map(|order| brief(order, now)).collect();
            return Ok(json!({ "orders": list, "more": seen.len().saturating_sub(LISTED) }).to_string());
        }
        Ok(whole(read_in(&seen, &id)?, now).to_string())
    }

    // ---- while the window is open ------------------------------------------------------------------------------------

    /// Gives this window the way to keep a process with the orders. Nothing carries them from here without it.
    pub(crate) fn carried_by(&self, carrier: impl Fn() -> Result<(), String> + Send + Sync + 'static) { let _ = self.orders.carrier.set(Arc::new(carrier)); }

    /// Sees to it that somebody carries them. On a thread of its own, because it may have to copy the program.
    pub(super) fn carry_orders(&self) {
        struct Over(Arc<AtomicBool>);
        impl Drop for Over { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }
        let Some(carrier) = self.orders.carrier.get().cloned() else { return };
        if self.orders.calling.swap(true, Ordering::SeqCst) { return; }
        let (over, trouble) = (Over(self.orders.calling.clone()), self.orders.trouble.clone());
        let _ = std::thread::Builder::new().name("aether-orders".into()).spawn(move || {
            let _over = over;
            let why = carrier().err();
            lock(&trouble).now = why;
        });
    }

    /// About once a second, never on the thread that draws: keeps somebody carrying the orders, and tells in the chat that is
    /// open what they left to tell.
    pub(crate) fn orders_tick(&self) {
        let Some(memory) = self.assistant.memory() else { return };
        if memory.orders_to_run().is_ok_and(|orders| !orders.is_empty()) { self.carry_orders(); }
        let (chat, now) = (self.conversation_key(), now_ms());
        let trouble = {
            let mut trouble = lock(&self.orders.trouble);
            let news = trouble.now.clone().filter(|why| trouble.told.as_ref() != Some(why));
            if news.is_some() || trouble.now.is_none() { trouble.told = trouble.now.clone(); }
            news
        };
        let told = memory.orders_tell(self.orders_chat().as_deref(), now).unwrap_or_default();
        let me = self.me.get().cloned().unwrap_or_default();
        let told = told.into_iter().map(|told| (left_to_do(&memory, &told), told.text, told.here));
        for (left, text, here) in told.chain(trouble.map(|why| (None, format!("**Los encargos no avanzan.** {why}"), false))) {
            // The one of the chat that gave the order is already in it.
            if !here { self.keep_line("aether", &text); }
            Self::emit_background_notice(&me, &self.sink, chat.as_deref(), text.clone());
            // What they asked for after it is for the model, with their words and in a turn of its own.
            if let Some((words, left)) = left {
                self.orders.by_hand(&words);
                Self::follow(&me, &self.waits.adopt(chat.as_ref(), &words), &text, &left);
            }
        }
    }
}

// ---- reading -----------------------------------------------------------------------------------------------------------

/// Whether those words ask for agents and for what comes after them.
fn is_whole(words: &str) -> bool { words::asked(words, &[]).is_some_and(|asked| asked.whole) }

fn one_line(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ") }

/// Whether `words` are the ones `order` was made with. The answers to a form, or a few words more, go after the ones that opened
/// it; the order of a plan has before them the ones that the plan was made for.
fn speaks_for(order: &Order, words: &str) -> bool {
    let (made, words) = (one_line(&order.grant.words), one_line(words));
    let more = words.strip_prefix(made.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    let less = made.strip_suffix(words.as_str()).is_some_and(|rest| rest.is_empty() || rest.ends_with(' '));
    !made.is_empty() && !words.is_empty() && (more || less)
}

/// What the user asked to be done after an order that went well: all their words, and which part of them is left.
fn left_to_do(memory: &Memory, told: &Told) -> Option<(String, String)> {
    let grant = memory.order_load(&told.order).ok().flatten().filter(|order| told.kind == Telling::Done && order.status == Status::Done)?.grant;
    let words = std::iter::once(grant.words).chain(grant.later.into_iter().map(|said| said.words)).collect::<Vec<_>>().join("\n");
    (!grant.then.is_empty() && !words.trim().is_empty()).then(|| (words, format!("{LEFT}{}", grant.then)))
}

/// Whether a step of what the user asked is one that an order does by itself after its agents.
pub(in crate::aether) fn is_part(step: &str) -> bool {
    const BEFORE: [&str; 50] = ["and", "then", "when", "they", "both", "are", "done", "finish", "finally", "it", "them", "y", "e", "luego", "despues", "entonces", "finalmente", "al", "final", "por", "ultimo", "cuando", "apenas", "una", "vez", "terminen", "termine", "terminan", "acaben",
        "acabe", "acabar", "terminar", "esten", "este", "listos", "listo", "hayan", "haya", "terminado", "ambos", "todos", "todas", "ellos", "agentes", "que", "lo", "la", "los", "las", "me"];
    /// It also says by itself when it ends.
    const ITS_OWN: [&str; 26] = ["avis", "notific", "integr", "une", "unelo", "unir", "junta", "merge", "fusion", "mezcl", "compil", "recompil", "build", "compruebalo", "comprueba", "prueb", "prob", "test",
        "verifi", "valid", "deja", "dejal", "push", "sube", "subel", "entreg"];
    const DO: [&str; 13] = ["haz", "hace", "hacer", "haces", "corre", "correle", "correles", "pasa", "pasale", "pasales", "pasalos", "ejecuta", "do"];
    let text = fold(step);
    let mut words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty() && !BEFORE.contains(word));
    let own = |word: &str| ITS_OWN.iter().any(|stem| word.starts_with(stem));
    match words.next() { Some(first) if DO.contains(&first) => words.take(4).any(own), Some(first) => own(first), None => false }
}

pub(super) fn short(id: &str) -> &str { id.get(..ID_CHARS).unwrap_or(id) }

/// The order that `name` says: its id, the beginning of it, or its title. Nothing said is enough when there is only one.
pub(super) fn read_in<'a>(orders: &'a [Order], name: &str) -> Result<&'a Order, String> {
    let name = name.trim().trim_matches(['«', '»', '"']).trim();
    let listed = || orders.iter().map(|order| format!("«{}» ({})", order.title, short(&order.id))).collect::<Vec<_>>().join(", ");
    let only = |found: Vec<&'a Order>| match found[..] { [one] => Some(one), _ => None };
    if orders.is_empty() { return Err(Because::State.says("no hay ningún encargo abierto")); }
    let same = |order: &&Order| fold(&order.title) == fold(name);
    let found = if name.is_empty() { only(orders.iter().collect()) } else {
        orders.iter().find(|order| order.id == name)
            .or_else(|| only(orders.iter().filter(|order| name.len() >= ID_ENOUGH && order.id.starts_with(name)).collect()))
            .or_else(|| only(orders.iter().filter(same).collect()))
            .or_else(|| only(orders.iter().filter(|order| fold(&order.title).contains(&fold(name))).collect()))
    };
    found.ok_or_else(|| Because::Arguments.says(&format!("di cuál con su id: {}", listed())))
}

/// The step that `name` says: its id, its number among the agents, or its title. Nothing said is enough when only one fits.
fn step_in<'a>(order: &'a Order, name: &str, fits: impl Fn(&Step) -> bool) -> Result<&'a Step, String> {
    let (name, open) = (name.trim(), order.steps.iter().filter(|step| !step.state.is_over() && fits(step)).collect::<Vec<_>>());
    let only = |found: Vec<&'a Step>| match found[..] { [one] => Some(one), _ => None };
    let found = if name.is_empty() {
        only(open.iter().copied().filter(|step| step.state == Stage::Asking).collect()).or_else(|| only(open.clone()))
    } else {
        open.iter().copied().find(|step| step.id == name || step.id.strip_prefix("agent-") == Some(name) || fold(&step.title) == fold(name))
            .or_else(|| only(open.iter().copied().filter(|step| fold(&step.title).contains(&fold(name))).collect()))
    };
    found.ok_or_else(|| Because::Arguments.says(&if open.is_empty() { format!("en «{}» ya no queda ningún paso así", order.title) } else {
        format!("di en «step» cuál: {}", open.iter().map(|step| format!("{} «{}»", step.id, step.title)).collect::<Vec<_>>().join(", "))
    }))
}

fn answer(step: &Step, asked: &Question, reply: Reply, words: &str) -> (Command, String) {
    let said = says::answered(step, &reply);
    (Command::Answer { step: step.id.clone(), asked_ms: asked.asked_ms, reply, words: words.to_owned() }, said)
}

fn change(order: &Order, change: Change, words: &str) -> (Command, String) {
    let said = says::changed(&change, order);
    (Command::Change { change, words: words.to_owned() }, said)
}

/// What `typed` answers of what an order asked.
fn replies(order: &Order, typed: &str, words: &str, branches: &[String]) -> Vec<(Command, String)> {
    let asked: Vec<(&Step, &Question)> = order.questions().collect();
    let questions: Vec<&Question> = asked.iter().map(|(_, asked)| *asked).collect();
    words::answers(typed, &questions, branches).into_iter().zip(asked).filter_map(|(reply, (step, asked))| Some(answer(step, asked, reply?, words))).collect()
}

/// Whether `typed` picks, of what is asked, the option that ends the whole order: an answer is never that by itself.
fn calls_off(asked: &Question, typed: &str) -> bool {
    words::choice(typed, &asked.options).is_some_and(|at| matches!(words::say(&asked.options[at], &[]), Some((Say::Cancel, _))))
}

/// Whether they ask for something to be left out.
fn leaves_out(typed: &str) -> bool {
    const OUT: [&str; 13] = ["sin", "quita", "saca", "descarta", "elimina", "omite", "salta", "deja", "ignora", "without", "skip", "drop", "remove"];
    fold(typed).split(|c: char| !c.is_alphanumeric()).any(|word| OUT.iter().any(|out| word == *out || ["lo", "la", "los", "las", "r", "rlo", "rla"].iter().any(|end| word.strip_suffix(end) == Some(out))))
}

// ---- as data -----------------------------------------------------------------------------------------------------------

fn minutes(since: u64, now: u64) -> u64 { now.saturating_sub(since) / 60_000 }

fn asked(order: &Order) -> Vec<Value> {
    order.questions().map(|(step, asked)| json!({ "step": step.id, "about": clean(&step.title, 80), "text": clean(&asked.text, 900), "options": asked.options })).collect()
}

fn brief(order: &Order, now: u64) -> Value {
    let (done, all) = order.tally();
    let going: Vec<Value> = order.steps.iter().filter(|step| matches!(step.state, Stage::Working | Stage::Asking))
        .map(|step| json!({ "step": clean(&step.title, 80), "note": clean(&step.note, 200) })).collect();
    json!({
        "id": short(&order.id), "title": clean(&order.title, 80), "project": order.repo, "status": order.status.as_str(), "done": done, "steps": all, "now": going,
        "questions": asked(order), "startedMinutesAgo": minutes(order.created_ms, now), "endedMinutesAgo": order.ended_ms.map(|at| minutes(at, now)),
    })
}

fn whole(order: &Order, now: u64) -> Value {
    let steps: Vec<Value> = order.steps.iter().map(|step| {
        let agents: Vec<Value> = step.runs.iter().map(|run| json!({
            "program": run.program, "model": run.model, "mission": run.mission, "branch": run.tree.branch, "folder": run.tree.path, "over": run.is_over(), "minutes": minutes(run.since_ms, now),
        })).collect();
        let troubles: Vec<Value> = step.troubles.iter().map(|trouble| json!({ "problem": trouble.problem.said(), "about": clean(&trouble.about, 120), "said": clean(&trouble.said, 400), "tries": trouble.tries })).collect();
        json!({ "id": step.id, "title": clean(&step.title, 80), "state": step.state, "note": clean(&step.note, 300), "agents": agents, "problems": troubles })
    }).collect();
    let decisions: Vec<Value> = order.log.iter().rev().take(40).rev().map(|said| json!({ "minutesAgo": minutes(said.ms, now), "what": clean(&said.words, 300) })).collect();
    let files: Vec<Value> = order.passed().into_iter().flat_map(|report| &report.files).map(|file| json!({ "path": file.path, "sha256": file.sha256 })).collect();
    let mut all = brief(order, now);
    let more = json!({
        "asked": clean(&order.grant.words, 1_200), "agreed": says::plan(order), "branch": order.tree.as_ref().map(|tree| &tree.branch), "folder": order.tree.as_ref().map(|tree| &tree.path),
        "steps": steps, "decisions": decisions, "files": files,
    });
    if let (Some(all), Value::Object(more)) = (all.as_object_mut(), more) { all.extend(more); }
    all
}
