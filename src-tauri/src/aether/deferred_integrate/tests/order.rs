//! A scheduled integration in the chat of the product, which has no cards. The order that asked for it lets it go in, and
//! what the user should decide is asked with one plain question, where they are (`Aether::ask_deferred`).
use super::awaiting::{case, Case, QUIET};
use super::*;
use crate::aether::questionnaire::BETWEEN;
use crate::aether::worktree_tools::tests::{commit_file, harness_over, harness_with_provider, one_call};
use crate::aether::{console_queue, HostAccess};
use crate::assistant::{AssistantError, Limits, Provider, ProviderReply};
use crate::model::Kind;
use crate::persistence::AutonomySettings;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const ORDER: &str = "Cuando terminen los dos, integra uno y dos en main";
const DONE: &str = r#"{"say":"De acuerdo."}"#;
const ENDED: &str = "Terminó la integración de worktrees en ";

/// What they say when they want to decide at the end.
fn decide() -> Value { json!({ "mode": "confirm_when_ready" }) }

/// The model of the chat. It makes the calls each test gives it, and what it reads stays here.
#[derive(Default)]
struct Model { calls: Mutex<VecDeque<String>>, read: Mutex<Vec<String>> }
impl Provider for Model {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "script".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        self.read.lock().unwrap().push(prompt.to_owned());
        let response = self.calls.lock().unwrap().pop_front().unwrap_or_else(|| DONE.to_owned());
        Ok(ProviderReply { response, model: "script".into(), usage: None })
    }
}

/// `case` in that chat, with both agents at work and what waits kept in a file.
struct Chat { c: Case, model: Arc<Model>, console: console_queue::Receiver }

impl Chat {
    fn new() -> Self {
        let c = case();
        let memory = Memory::open(&c.repo.root.join("radar.db")).unwrap();
        memory.set_settings(&AutonomySettings { enabled: true, edits: true, ..Default::default() }, 1).unwrap();
        memory.aether_add_root(&c.repo.root.to_string_lossy(), 2).unwrap();
        for slug in ["uno", "dos"] { c.terminal(slug, |t| t.idle_ms = Some(500)); }
        Self::over(c, Arc::new(memory))
    }

    fn over(mut c: Case, memory: Arc<Memory>) -> Self {
        let model = Arc::new(Model::default());
        c.h = harness_with_provider(model.clone(), memory);
        Arc::get_mut(&mut c.h.aether).unwrap().host_access = HostAccess::Interactive;
        c.h.aether.assistant.set_terminals(c.host.clone());
        c.h.aether.bind_conversation("tui");
        let _ = c.h.aether.me.set(Arc::downgrade(&c.h.aether));
        // `/undo` looks for the files of a turn, and never among the ones of this PC.
        *c.h.aether.checkpoints.lock().unwrap() = None;
        let console = c.h.aether.console_events();
        Self { c, model, console }
    }

    /// Closes AETHER, and opens it again after `meanwhile`.
    fn reopened(self, meanwhile: impl FnOnce(&Case)) -> Self {
        let Self { mut c, .. } = self;
        let memory = c.h.memory.clone();
        c.h = harness_over(&[""], Arc::new(Memory::open_in_memory().unwrap()));
        meanwhile(&c);
        Self::over(c, memory)
    }

    /// What the model reads in the turn that `open` opens, where it makes `calls`: a text for each time it is asked.
    fn reads(&self, calls: &[&str], open: impl FnOnce(&Aether)) -> Vec<String> {
        *self.model.calls.lock().unwrap() = calls.iter().map(|call| (*call).to_owned()).collect();
        self.model.read.lock().unwrap().clear();
        open(&self.c.h.aether);
        self.model.read.lock().unwrap().clone()
    }

    /// The user types `words` for the model to schedule it, with `more` in the call. What the tool tells the model.
    fn orders(&self, words: &str, more: Value) -> String {
        let mut args = json!({ "repo": self.c.repo.repo.to_string_lossy(), "branches": ["uno", "dos"] });
        for (name, value) in more.as_object().unwrap() { args[name.as_str()] = value.clone(); }
        let call = one_call("schedule_worktree_integration", args);
        self.reads(&[&call], |aether| { aether.say(words).unwrap(); })[1..].concat()
    }

    /// `ORDER` in a conversation of its own, which they leave open and go back to the first one. Its id.
    fn orders_elsewhere(&self, more: Value) -> String {
        self.says("Hola");
        let own = self.c.h.aether.new_conversation().unwrap().id;
        self.orders(ORDER, more);
        self.c.h.aether.resume_conversation("tui").unwrap();
        own
    }

    /// The user types `words`, and the model only agrees. What they read.
    fn says(&self, words: &str) -> String {
        self.model.calls.lock().unwrap().clear();
        self.c.h.aether.say(words).unwrap().reply
    }

    /// The turn that opens by itself.
    fn wakes(&self, calls: &[&str]) -> Vec<String> {
        self.reads(calls, |aether| { assert!(aether.wake_due()); aether.wake().unwrap(); })
    }

    fn rest(&self) { for slug in ["uno", "dos"] { self.c.terminal(slug, |t| t.idle_ms = Some(QUIET)); } }

    /// What the conversation keeps of the integration, the newest last.
    fn lines(&self) -> Vec<String> {
        self.c.h.aether.history().into_iter().filter(|turn| turn.role == "aether" && turn.text.contains("ntegración")).map(|turn| turn.text).collect()
    }

    fn questions(&self) -> Vec<String> { self.lines().into_iter().filter(|line| line.ends_with("¿La integro? Responde sí o no.")).collect() }

    fn cards(&self) -> usize {
        self.console.try_iter().filter(|shown| matches!(shown, ConsoleMessage::Event(told) if matches!(told.event, AetherEvent::Confirm { .. }))).count()
    }

    /// Whose work is in main.
    fn inside(&self) -> Vec<&'static str> { ["uno", "dos"].into_iter().filter(|slug| self.c.repo.repo.join(format!("{slug}.txt")).is_file()).collect() }

    /// Looks at it, which has to ask: nothing goes in, and looking again asks nothing else. The question.
    fn asks(&self) -> String {
        let before = self.inside();
        assert_eq!((self.c.look(), self.c.look()), ("ready".into(), "ready".into()), "{:?}", self.lines());
        assert_eq!((self.inside(), self.cards()), (before, 0));
        self.questions().pop().unwrap()
    }

    /// Waits for the end of the integration that runs, which opens a turn. The line that tells it.
    fn ends(&self) -> String { self.until(|| self.c.h.aether.wake_due()) }

    /// The last line of it once `over`.
    fn until(&self, over: impl Fn() -> bool) -> String {
        let until = Instant::now() + Duration::from_secs(120);
        while !over() {
            assert!(Instant::now() < until, "it never ended: {:?}", self.lines());
            std::thread::sleep(Duration::from_millis(20));
        }
        self.lines().pop().unwrap()
    }

    /// The turn its end opens goes on with what they had asked for: the model reads it, and a next step of it runs.
    fn goes_on(&self, order: &str) {
        let step = one_call("run_operation", json!({ "folder": self.c.repo.repo, "command": "echo next-step", "purpose": "Comprobar la configuración local" }));
        let read = self.wakes(&[&step]);
        assert!(read[0].contains(&format!("- Lo que había pedido{BETWEEN}{order}\n")), "{}", read[0]);
        let ran = |row: &crate::persistence::AuditEntry| row.action_kind == "aether_operation" && row.execution_status == "auto_ok" && !row.approved_by_user;
        assert!(self.c.h.memory.audit_list(100).iter().any(ran), "{read:?}");
    }
}

/// Neither a question in between nor what its agents commit while they work changes that.
#[test]
fn what_an_order_schedules_goes_in_when_it_is_due_and_its_end_goes_on_with_the_order() {
    let chat = Chat::new();
    let read = chat.orders(ORDER, json!({}));
    assert!(read.contains("Integración preautorizada int-") && read.contains("espero a [uno, dos] para integrar en «main» [uno, dos]"), "{read}");
    chat.says("¿Qué falta?");
    commit_file(&chat.c.tree("uno"), "uno.txt", "uno, otra vez");
    assert_eq!((chat.c.look(), chat.inside()), ("waiting".into(), vec![]));
    chat.rest();
    assert_eq!(chat.c.look(), "started");
    let ended = chat.ends();
    assert!(ended.starts_with(ENDED) && ended.contains("Hecho."), "{ended}");
    assert_eq!(std::fs::read_to_string(chat.c.repo.repo.join("uno.txt")).unwrap().trim(), "uno, otra vez");
    chat.goes_on(ORDER);
    assert_eq!((chat.inside(), chat.questions(), chat.cards()), (vec!["uno", "dos"], vec![], 0));
}

#[test]
fn an_order_whose_agents_had_finished_goes_in_at_once() {
    let chat = Chat::new();
    chat.rest();
    let read = chat.orders("Integra uno y dos en main", json!({}));
    assert!(read.contains("nadie sigue trabajando en ellas y empiezo ya a integrar en «main»"), "{read}");
    assert!(chat.ends().starts_with(ENDED));
    assert_eq!((chat.inside(), chat.questions(), chat.cards()), (vec!["uno", "dos"], vec![], 0));
}

/// The model is woken to ask it, and the order does not let it answer for them.
#[test]
fn what_they_want_to_decide_at_the_end_is_asked_once_and_waits_for_their_answer() {
    for yes in [true, false] {
        let chat = Chat::new();
        let read = chat.orders(ORDER, decide());
        assert!(read.contains("espero a [uno, dos] y entonces te pregunto si puedo integrar en «main» [uno, dos]"), "{read}");
        chat.rest();
        let question = chat.asks();
        assert!(question.starts_with("Integración diferida int-") && question.contains(" lista para integrar en «main» [uno, dos]"), "{question}");
        let integrate = one_call("worktrees_integrate_apply", json!({ "folder": chat.c.repo.repo, "only": ["aether/uno-a1b2c3", "aether/dos-a1b2c3"] }));
        let read = chat.wakes(&[&integrate]);
        assert!(read[0].contains(&question) && read[1..].concat().contains("[permission] Nadie ha pedido esto en el chat"), "{read:?}");
        assert_eq!((chat.asks(), chat.questions().len(), chat.c.h.aether.wake_due()), (question, 1, false));
        if yes {
            assert_eq!(chat.says("sí"), "De acuerdo: integro [uno, dos] en «main» y te cuento aquí cómo termina.");
            assert!(chat.ends().starts_with(ENDED));
            chat.goes_on(ORDER);
            assert_eq!(chat.inside(), ["uno", "dos"]);
        } else {
            let said = chat.says("no");
            assert!(said.starts_with("No la integro: cancelé la integración int-") && said.ends_with("Las ramas siguen como estaban."), "{said}");
            assert_eq!((chat.c.look(), chat.inside(), chat.c.h.aether.wake_due()), ("cancelled".into(), vec![], false));
        }
        assert_eq!(chat.cards(), 0);
    }
}

/// What follows from their yes goes on in the chat that asked for it, and this one reads how it ended.
#[test]
fn it_is_asked_where_they_are_and_goes_on_where_it_was_asked_for() {
    for stopped in [false, true] {
        let chat = Chat::new();
        let own = chat.orders_elsewhere(decide());
        chat.rest();
        let question = chat.asks();
        assert!(question.contains(" Es de otra conversación, en el proyecto «"), "{question}");
        assert!(chat.wakes(&[])[0].contains(&question));
        if stopped {
            std::fs::write(chat.c.tree("uno").join("a medias.txt"), "x").unwrap();
            chat.c.terminal("uno", |t| t.alive = false);
        }
        assert!(chat.says("sí").starts_with("De acuerdo: integro [uno, dos]"));
        let over = |line: &String| if stopped { line.contains(" bloqueada: ") } else { line.starts_with(ENDED) };
        chat.until(|| chat.lines().last().is_some_and(over));
        assert!(!chat.c.h.aether.wake_due(), "it asked for nothing else");

        chat.c.h.aether.resume_conversation(&own).unwrap();
        let ended = chat.ends();
        assert!(over(&ended), "{ended}");
        assert!(chat.lines().iter().any(|line| line.ends_with(" lista: te la pregunté en la conversación que tenías abierta.")), "{:?}", chat.lines());
        chat.goes_on(ORDER);
        assert_eq!((chat.inside(), chat.cards()), (if stopped { vec![] } else { vec!["uno", "dos"] }, 0));
    }
}

/// Before any turn asked it, and none is left to be opened for it.
#[test]
fn words_against_it_answer_a_question_that_waits_for_its_turn() {
    let chat = Chat::new();
    chat.orders(ORDER, decide());
    chat.rest();
    chat.asks();
    assert!(chat.c.h.aether.wake_due());
    assert!(chat.says("cancela").starts_with("No la integro: cancelé la integración int-"));
    assert_eq!((chat.c.look(), chat.inside(), chat.c.h.aether.wake_due()), ("cancelled".into(), vec![], false));
}

/// It may come while the model answers, and that answer may ask something too.
#[test]
fn a_yes_to_what_the_model_asked_after_it_is_not_for_it() {
    let chat = Chat::new();
    chat.orders(ORDER, decide());
    chat.rest();
    let question = chat.asks();
    let aether = &chat.c.h.aether;
    crate::aether::record_turn(&chat.c.h.memory, aether.conversation_key().as_ref(), "aether", "¿Reviso también el informe?", crate::collector::now_ms()).unwrap();
    let read = chat.says("sí");
    assert!(!read.contains("integro"), "{read}");
    assert_eq!((chat.c.look(), chat.inside(), chat.questions().len()), ("ready".into(), vec![], 1));
    assert!(chat.wakes(&[])[0].contains(&question));
}

/// What is no answer leaves the first one waiting, and a yes is for the one that was asked last.
#[test]
fn two_that_are_due_are_asked_one_after_the_other() {
    let chat = Chat::new();
    for slug in ["uno", "dos"] { chat.orders(&format!("Integra {slug} en main"), json!({ "branches": [slug], "mode": "confirm_when_ready" })); }
    chat.rest();
    assert!(chat.asks().contains(" lista para integrar en «main» [uno]"), "{:?}", chat.questions());
    assert_eq!(chat.questions().len(), 1);
    chat.wakes(&[]);
    chat.says("¿Qué cambia en uno?");
    assert!(chat.asks().contains(" lista para integrar en «main» [dos]"), "{:?}", chat.questions());
    assert_eq!(chat.says("dale"), "De acuerdo: integro [dos] en «main» y te cuento aquí cómo termina.");
    assert!(chat.ends().starts_with(ENDED));
    assert_eq!((chat.c.look(), chat.inside(), chat.questions().len()), ("ready".into(), vec!["dos"], 2));
}

/// It waits for what runs in the repository, and until then they may change their mind where they said it.
#[test]
fn words_against_it_take_back_a_yes_that_it_had_not_used_yet() {
    let ways: [fn(&Chat); 3] = [
        |chat| { chat.orders(ORDER, decide()); },
        |chat| { chat.orders(ORDER, decide()); chat.says("Ya no hace falta"); },
        |chat| { chat.orders_elsewhere(decide()); },
    ];
    for order in ways {
        let chat = Chat::new();
        order(&chat);
        chat.rest();
        chat.asks();
        let repo = chat.c.repo.repo.to_string_lossy().into_owned();
        let other = chat.c.h.aether.background.start("aether_publish", &repo, "publicar", crate::collector::now_ms(), 1).unwrap();
        assert!(chat.says("sí").starts_with("De acuerdo: integro [uno, dos]"));
        assert_eq!((chat.c.look(), chat.c.waiting_on()), ("ready".into(), vec!["la operación en curso en el repositorio".to_owned()]));
        chat.says("mejor no");
        drop(other);
        chat.asks();
        assert_eq!((chat.questions().len(), chat.inside()), (2, vec![]));
    }
}

/// `/reset` closes its order too, so their yes is for this alone.
#[test]
fn a_question_they_left_behind_is_asked_again_in_the_chat_they_opened() {
    let chat = Chat::new();
    chat.orders(ORDER, decide());
    chat.rest();
    chat.asks();
    let aether = &chat.c.h.aether;
    let left = aether.conversation_id().unwrap();
    aether.new_conversation().unwrap();
    assert!(chat.questions().is_empty());
    chat.asks();
    assert_eq!(chat.questions().len(), 1);
    assert!(chat.says("sí").starts_with("De acuerdo: integro [uno, dos]"));
    assert!(chat.ends().starts_with(ENDED));
    chat.goes_on("Integra [uno, dos] en «main»");
    assert_eq!(chat.inside(), ["uno", "dos"]);
    aether.resume_conversation(&left).unwrap();
    assert!(!aether.wake_due(), "it waits for no answer there");
}

/// Somebody else may have left it halfway.
#[test]
fn a_branch_that_moved_with_nobody_at_work_on_it_is_asked_for_first() {
    let chat = Chat::new();
    chat.c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    let read = chat.orders(ORDER, json!({}));
    assert!(read.contains("espero a [dos] para integrar"), "{read}");
    commit_file(&chat.c.tree("uno"), "uno.txt", "de otro");
    assert_eq!(chat.c.look(), "waiting");
    chat.rest();
    let question = chat.asks();
    assert!(question.contains("«uno» cambió sin que su agente estuviera trabajando."), "{question}");
    assert!(chat.says("sí").starts_with("De acuerdo: integro [uno, dos]"));
    assert!(chat.ends().starts_with(ENDED));
    chat.goes_on(ORDER);
    assert_eq!(chat.inside(), ["uno", "dos"]);
}

#[test]
fn an_agent_that_stopped_halfway_is_asked_for_first() {
    let chat = Chat::new();
    chat.orders(ORDER, json!({}));
    chat.rest();
    chat.c.event("dos", Kind::ToolStart, 0, |e| e.tool = Some("Bash".into()));
    // It wrote until it closed.
    chat.c.terminal("dos", |t| (t.idle_ms, t.alive) = (Some(0), false));
    let question = chat.asks();
    assert!(question.contains("El agente de «dos» se detuvo a medio trabajo."), "{question}");
}

/// It goes in too once there is room under the cap.
#[test]
fn a_spending_cap_holds_it_until_they_say_yes_or_raise_it() {
    use crate::persistence::budgets::BudgetKind;
    use crate::persistence::usage_ledger::{PricingSource, Source, UsageRow};
    for raised in [false, true] {
        let chat = Chat::new();
        chat.orders(ORDER, json!({}));
        let (memory, project) = (&chat.c.h.memory, chat.c.repo.repo.to_string_lossy().into_owned());
        let cap = |usd: f64| memory.budget_set(BudgetKind::ProjectDailyUsd, Some(&project), usd, "test", 10).unwrap();
        cap(2.50);
        memory.usage_record(&UsageRow {
            ts_ms: crate::collector::now_ms() - 60_000, source: Source::AetherChat, project_key: Some(project.clone()), mission_id: None, session_id: "s".into(),
            provider: "p".into(), model: "m".into(), input_tokens: 1000, cached_input_tokens: 0, output_tokens: 100, estimated_usd: Some(2.51),
            pricing_source: PricingSource::LocalTable, dedupe_key: "a".into(),
        }).unwrap();
        chat.rest();
        let question = chat.asks();
        assert!(question.contains("gastó US$2.51 de US$2.50 hoy") && question.contains("/budget set project 5"), "{question}");
        if raised {
            cap(5.0);
            assert_eq!(chat.c.look(), "started");
        } else {
            assert!(chat.says("sí").starts_with("De acuerdo: integro [uno, dos]"));
        }
        assert!(chat.ends().starts_with(ENDED));
        assert_eq!(chat.inside(), ["uno", "dos"]);
    }
}

/// Nor does the next AETHER start it because of them, however soon this one was closed.
#[test]
fn an_order_they_took_back_leaves_it_to_ask() {
    let ways: [fn(&Chat); 4] = [
        |chat| { chat.says("Ya no hace falta"); },
        |chat| { chat.c.h.aether.undo_exchange().unwrap(); },
        |chat| { chat.c.h.aether.new_conversation().unwrap(); },
        |chat| chat.c.h.aether.forget(),
    ];
    for take_back in ways {
        for closed in [false, true] {
            let mut chat = Chat::new();
            chat.orders(ORDER, json!({}));
            take_back(&chat);
            if closed { chat = chat.reopened(|_| {}); }
            chat.rest();
            let question = chat.asks();
            let why = if closed { "La programaste en una ventana de AETHER que ya se cerró." } else { "La petición de esta integración ya se cerró." };
            assert!(question.contains(why), "{question}");
        }
    }
}

/// The order goes on, and what it had scheduled for the first branch is theirs to decide.
#[test]
fn an_order_that_goes_to_another_branch_now_leaves_what_it_had_scheduled_to_ask() {
    for (words, asks) in [("mejor en develop", true), ("espera, mejor en develop", true), ("en main no", true), ("en español", false), ("sí, en main", false)] {
        for closed in [false, true] {
            let mut chat = Chat::new();
            chat.orders(ORDER, json!({}));
            chat.says(words);
            if closed { chat = chat.reopened(|_| {}); }
            chat.rest();
            if !asks {
                assert_eq!(chat.c.look(), "started", "{words}");
                chat.ends();
                continue;
            }
            let question = chat.asks();
            let why = if closed { "La programaste en una ventana de AETHER que ya se cerró." } else { "Después dijiste que fuera a otra rama." };
            assert!(question.contains(why), "{words}: {question}");
        }
    }
}

/// Its agents may have gone on meanwhile.
#[test]
fn the_order_kept_on_disk_lets_it_go_in_when_aether_is_opened_again() {
    let chat = Chat::new();
    chat.orders(ORDER, json!({}));
    assert_eq!(chat.c.look(), "waiting");
    let chat = chat.reopened(|c| commit_file(&c.tree("uno"), "uno.txt", "uno, otra vez"));
    chat.rest();
    assert_eq!(chat.c.look(), "started");
    assert!(chat.ends().starts_with(ENDED));
    chat.goes_on(ORDER);
    assert_eq!((chat.inside(), chat.questions(), chat.cards()), (vec!["uno", "dos"], vec![], 0));
}

#[test]
fn a_branch_that_moved_while_aether_was_closed_with_nobody_at_work_is_asked_for_first() {
    let chat = Chat::new();
    chat.c.terminal("uno", |t| t.idle_ms = Some(QUIET));
    chat.orders(ORDER, json!({}));
    assert_eq!(chat.c.look(), "waiting");
    let chat = chat.reopened(|c| commit_file(&c.tree("uno"), "uno.txt", "de otro"));
    chat.rest();
    let question = chat.asks();
    assert!(question.contains("«uno» cambió sin que su agente estuviera trabajando."), "{question}");
}

#[test]
fn the_order_is_kept_on_disk_without_its_secrets() {
    let chat = Chat::new();
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    chat.orders(&format!("{ORDER}. Mi token es {secret}"), json!({}));
    let (_, kept) = chat.c.h.memory.deferred_all().unwrap().remove(0);
    assert!(kept.contains(ORDER) && !kept.contains(&secret), "{kept}");
}
