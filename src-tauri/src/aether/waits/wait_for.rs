//! `wait_for`: a wait the model leaves behind, which is what makes «te aviso cuando conteste» true. It looks at an agent or
//! at the clock from a thread of its own, it is one more row of `/processes`, where the user stops it, and its news come
//! back like the end of any job (`Aether::arrive`). A message can leave one for a requested reply (`await_answer`). It
//! only looks: it writes in no terminal and answers nothing.
use super::{count, Origin, State};
use crate::aether::activity::Trace;
use crate::aether::changes::in_turn;
use crate::aether::deferred_integrate::awaiting;
use crate::aether::dispatch::watch::{self, Settle, Settled, Watch};
use crate::aether::processes::{self, Running};
use crate::aether::{background, clean, read_progress, record_turn, Aether, AetherEvent};
use crate::assistant::actions::{launch, targets, ACTION_WRITE};
use crate::assistant::{self, redact, short_session, waits as left_running, SessionRow};
use crate::collector::now_ms;
use crate::model::{self, AgentEvent, Kind};
use crate::terminal::console::PROGRAM_SHELL;
use crate::terminal::protocol::SessionInfo;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, Weak};
use std::time::Duration;

pub(in crate::aether) const TOOL: &str = "wait_for";
/// Waits that run at once.
const MAX_WAITS: usize = 8;
/// The longest one, and how long one for an agent lasts when nobody says.
pub(in crate::aether) const MAX_MINUTES: u64 = 720;
const AGENT_MINUTES: u64 = 120;
const MINUTE_MS: u64 = 60_000;
/// Characters of what the model noted, and of the agent's words it reads.
pub(in crate::aether) const NOTE_CHARS: usize = 300;
const SAID_CHARS: usize = 3_000;
/// Rows of its terminal the model reads when nobody records the agent's words, and the characters of each.
const SCREEN_ROWS: usize = 30;
const SCREEN_ROW_CHARS: usize = 300;
/// How many times `Settle::active_ms` an error, or the end of a session whose terminal is still open, stays as it is
/// before it is news: the agent may try again, or open another session there.
const PATIENCE: u64 = 6;
/// How many times `Settle::idle_ms` a terminal is silent, with the agent's turn still open, before it is news.
const SILENT: u64 = 15;
/// What a conversation keeps when the chat closes while other jobs would still have brought the model back.
const JOBS_LEFT: &str = "Se cerró Aether con trabajo en marcha y dejé de esperarlo. Pregúntame cómo quedó.";

/// Whom a wait looks at. A terminal may change of session, and a session may have no terminal here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::aether) struct Agent {
    pub(in crate::aether) hosted: Option<String>,
    pub(in crate::aether) session: Option<String>,
    /// How the chat names it: «Claude Code en proyecto».
    label: String,
}

/// What ends a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::aether) enum News {
    /// Its turn closed: whether on a question, and what it left running.
    Rested { asks: bool, left: left_running::Waits },
    /// It called a tool that asks the user, and waits in its terminal.
    Asking,
    Interrupted,
    Failed,
    Ended,
    Exited(Option<i64>),
    /// Its terminal has been silent for long, and nothing says how it goes.
    Silent,
    Gone,
    /// The time ran out.
    Late,
}

pub(super) struct Wait {
    /// It is seen while it waits; its own line of the chat tells its end.
    _trace: Trace,
    task: Arc<Running>,
    origin: Origin,
    agent: Option<Agent>,
    /// Only what the agent did from here on is news.
    since: u64,
    began: u64,
    until: u64,
    /// What the model meant to do then.
    note: String,
    over: AtomicBool,
}

/// What a wait has seen of the agent it looks at.
pub(in crate::aether) struct Look {
    agent: Agent,
    began: u64,
    settle: Settle,
    /// For an agent nobody records: its terminal worked, and then went quiet.
    terminal: Watch,
    /// Since when its terminal is closed, or not listed.
    closed: Option<u64>,
}

impl Agent {
    /// The agent of the terminal `hosted`.
    pub(in crate::aether) fn in_terminal(list: &[SessionInfo], hosted: &str) -> Option<Self> {
        let target = targets(list).into_iter().find(|target| target.hosted_id == hosted)?;
        let session = list.iter().find(|terminal| terminal.id == hosted).and_then(session_in);
        Some(Self { hosted: Some(target.hosted_id), session, label: label(&target.agent, &target.cwd) })
    }

    /// The agent of an observed session, with its terminal when it is one of this host's.
    fn of_session(row: &SessionRow, list: &[SessionInfo]) -> Self {
        let program = row.source.as_deref().filter(|source| *source == crate::pi_session::SOURCE).unwrap_or(&row.agent);
        Self {
            hosted: list.iter().find(|terminal| terminal.alive && awaiting::runs(terminal, &row.id)).map(|terminal| terminal.id.clone()),
            session: Some(row.id.clone()),
            label: label(program, row.project.as_deref().unwrap_or_default()),
        }
    }

    fn is(&self, other: &Self) -> bool {
        self.hosted.is_some() && self.hosted == other.hosted || self.session.is_some() && self.session == other.session
    }

    /// What names it for the tools that read more of it.
    fn references(&self) -> String {
        let names = [
            self.hosted.as_ref().map(|id| format!("terminal t-{id}")),
            self.session.as_ref().map(|id| format!("sesión #{}", short_session(id))),
        ];
        names.into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }
}

/// The session a terminal runs now: a console may have had several.
pub(in crate::aether) fn session_in(terminal: &SessionInfo) -> Option<String> {
    let session = if terminal.program == PROGRAM_SHELL {
        terminal.agents.iter().rev().find(|run| run.running())?.session_id.clone()
    } else {
        terminal.linked_session_id.clone()
    };
    session.filter(|id| !id.is_empty())
}

fn label(program: &str, folder: &str) -> String {
    let program = clean(launch::label(program), 30);
    match assistant::base_name(folder) {
        "" => program,
        folder => format!("{program} en {}", clean(folder, 40)),
    }
}

impl News {
    /// What happened, in the user's words, after the name of the agent.
    fn says(self) -> String {
        match self {
            News::Rested { asks: true, .. } => "cerró su turno con una pregunta".into(),
            News::Rested { left, .. } if left.any() => format!("cerró su turno y {}", left.words()),
            News::Rested { .. } => "cerró su turno".into(),
            News::Asking => "espera una respuesta en su terminal".into(),
            News::Interrupted => "se interrumpió antes de terminar".into(),
            News::Failed => "se detuvo por un error".into(),
            News::Ended => "su sesión terminó".into(),
            News::Exited(Some(code)) => format!("su terminal terminó con código {code}"),
            News::Exited(None) => "su terminal terminó".into(),
            News::Silent => "su terminal lleva un buen rato en silencio y no puedo confirmar que haya terminado".into(),
            News::Gone => "ya no veo su terminal".into(),
            News::Late => "se cumplió el tiempo de espera sin novedades suyas".into(),
        }
    }

    /// Whether the agent stopped, and whoever else follows it sees that too. What it left running may still give it work.
    fn stops(self) -> bool {
        match self {
            News::Rested { left, .. } => !left.any(),
            News::Asking | News::Interrupted | News::Failed | News::Ended | News::Exited(_) => true,
            News::Silent | News::Gone | News::Late => false,
        }
    }

    /// How an agent that does nothing now stands, and whether what it left running may give it another turn; nothing
    /// while it works.
    fn at_rest(row: &SessionRow, events: &[AgentEvent], now: u64) -> Option<(Self, bool)> {
        if row.ended { return Some((News::Ended, false)); }
        if in_turn(row) { return None; }
        let left = left_running::unfinished(events, &row.id, row.last_ts, now);
        let news = match row.state {
            "waiting-answer" if !row.open_tools.is_empty() => News::Asking,
            "interrupted" => News::Interrupted,
            "error" => News::Failed,
            state => News::Rested { asks: state == "waiting-answer", left },
        };
        Some((news, left.any()))
    }
}

impl Look {
    pub(in crate::aether) fn new(agent: Agent, settle: Settle, began: u64) -> Self {
        Self { agent, began, settle, terminal: Watch::new(began, Settle { max_ms: u64::MAX, ..settle }), closed: None }
    }

    /// What `events` and the terminals (`None` when they cannot be read now) say of the agent since `since`. A session is
    /// heard once it is quiet: its last words may still be on their way.
    pub(in crate::aether) fn news(&mut self, since: u64, terminals: Option<&[SessionInfo]>, events: &[AgentEvent], now: u64) -> Option<News> {
        let Settle { active_ms, idle_ms, .. } = self.settle;
        let place = self.agent.hosted.as_deref().zip(terminals);
        let terminal = place.and_then(|(id, list)| list.iter().find(|terminal| terminal.id == id));
        if let Some(session) = terminal.and_then(session_in) { self.agent.session = Some(session); }
        let session = self.agent.session.as_deref();
        if place.is_some() && terminal.is_none_or(|terminal| !terminal.alive) {
            let closed = now.saturating_sub(*self.closed.get_or_insert(now));
            match terminal {
                Some(terminal) => {
                    let cut = session.is_some_and(|id| watch::interrupted_root_turn(events, id, since));
                    return (closed >= active_ms).then_some(if cut { News::Interrupted } else { News::Exited(terminal.exit_code) });
                }
                None if closed >= idle_ms => return Some(News::Gone),
                // One missed look says nothing, and its session may still tell.
                None => {}
            }
        } else {
            self.closed = None;
        }
        let rows = assistant::session_rows(events);
        let Some(row) = session.and_then(|id| rows.iter().find(|row| row.id == id)) else {
            return (self.terminal.observe(terminal, now) == Some(Settled::Idle)).then_some(News::Silent);
        };
        let quiet = |ms: u64| now.saturating_sub(row.last_ts) >= ms;
        let own = |is: &dyn Fn(&AgentEvent) -> bool| events.iter()
            .any(|e| e.session_id == row.id && e.actor_id.is_none() && e.ts >= since && is(e));
        if row.ended || terminals.is_some_and(|list| awaiting::ended_by_host(row, list, now)) {
            return quiet(active_ms * if terminal.is_some() { PATIENCE } else { 1 }).then_some(News::Ended);
        }
        match row.state {
            "error" if own(&|e| e.kind == Kind::Error) => quiet(active_ms * PATIENCE).then_some(News::Failed),
            "interrupted" if watch::interrupted_root_turn(events, &row.id, since) => quiet(active_ms).then_some(News::Interrupted),
            "waiting-answer" if !row.open_tools.is_empty() => {
                let asked = own(&|e| e.kind == Kind::ToolStart && e.tool.as_deref().is_some_and(model::asks_with_tool));
                (asked && quiet(active_ms)).then_some(News::Asking)
            }
            "idle" | "waiting-answer" if own(&|e| e.kind == Kind::TurnEnd) => {
                // What it left running may give it another turn soon.
                let left = left_running::unfinished(events, &row.id, row.last_ts, now);
                quiet(if left.any() { idle_ms } else { active_ms }).then_some(News::Rested { asks: row.state == "waiting-answer", left })
            }
            "working" | "running-tool" => {
                let silent = terminal.and_then(|terminal| terminal.idle_ms).map_or(0, |ms| ms.min(now.saturating_sub(self.began)));
                (silent >= idle_ms.saturating_mul(SILENT)).then_some(News::Silent)
            }
            // A permission waits for the user, and the chat already says so (`attention`).
            _ => None,
        }
    }
}

/// Where the news of a session begin for whoever waits from now on: right after what AETHER read of it. What it did a moment
/// ago may still be on its way, with an older time than now, and it is news too.
fn read_up_to(row: &SessionRow, events: &[AgentEvent]) -> Option<u64> {
    let last = events.iter().filter(|e| e.session_id == row.id && e.actor_id.is_none()).map(|e| e.ts).max()?;
    // The end of a turn may carry the time of its last line.
    Some(if in_turn(row) { last } else { last.saturating_add(1) })
}

/// When the agent of `session` last did something; 0 when nobody recorded it.
fn worked(events: &[AgentEvent], session: &str) -> u64 {
    events.iter().filter(|e| e.session_id == session && e.actor_id.is_none() && !matches!(e.kind, Kind::SessionStart | Kind::SessionEnd | Kind::Observation))
        .map(|e| e.ts).max().unwrap_or(0)
}

/// The agent's last words since `since`, masked. A turn may carry its answer in its own end.
pub(in crate::aether) fn said(events: &[AgentEvent], session: &str, since: u64) -> Option<String> {
    let (_, last) = events.iter()
        .filter(|e| e.session_id == session && e.actor_id.is_none() && e.ts >= since && matches!(e.kind, Kind::Message | Kind::TurnEnd))
        .filter_map(|e| Some((e.ts, e.text.as_deref().map(str::trim).filter(|text| !text.is_empty())?)))
        .max_by_key(|(ts, _)| *ts)?;
    Some(both_ends(&redact(last), SAID_CHARS))
}

/// `text` in at most `max` characters: a long one keeps how it begins and how it ends.
fn both_ends(text: &str, max: usize) -> String {
    let size = count(text);
    if size <= max { return text.to_owned(); }
    let tail = max / 2;
    text.chars().take(max.saturating_sub(tail + 3)).chain("\n…\n".chars()).chain(text.chars().skip(size - tail)).collect()
}

/// The terminals, when the host answers: one that misses its probe looks like one without any.
pub(in crate::aether) fn terminals(aether: &Aether) -> Option<Vec<SessionInfo>> {
    let (list, connected) = aether.assistant.terminals()?.list_observed().ok()?;
    (connected != Some(false)).then_some(list)
}

/// What the terminal of an agent shows, masked, for one whose words nobody records.
pub(in crate::aether) fn screen(aether: &Aether, hosted: &str) -> Option<String> {
    let host = aether.assistant.terminals()?;
    let rows = host.screen(hosted).or_else(|_| host.tail(hosted, SCREEN_ROWS)).ok()?;
    let mut rows: Vec<String> = redact(&rows.join("\n")).lines().filter(|row| !row.trim().is_empty())
        .map(|row| clean(row, SCREEN_ROW_CHARS)).collect();
    let rows = rows.split_off(rows.len().saturating_sub(SCREEN_ROWS));
    (!rows.is_empty()).then(|| rows.join("\n"))
}

impl Wait {
    /// Whoever gets true ends it: its own news, or another wait that takes its place.
    fn end(&self) -> bool { !self.over.swap(true, Ordering::SeqCst) }

    fn open(&self) -> bool { !self.over.load(Ordering::SeqCst) && !self.task.stopping() }

    fn minutes(&self) -> u64 { self.until.saturating_sub(self.began).div_ceil(MINUTE_MS) }

    /// The line of the chat.
    fn line(&self, agent: Option<&Agent>, news: News) -> String {
        let (id, minutes) = (self.task.id(), self.minutes());
        match agent {
            Some(agent) => format!("{id} · {}: {}.", agent.label, news.says()),
            None if self.note.is_empty() => format!("{id} · Pasaron {minutes} min."),
            None => format!("{id} · Pasaron {minutes} min: {}.", self.note.trim_end_matches('.')),
        }
    }

    /// What only the model reads: the agent's words, how to read more, and what it had in mind. The end of it is what is
    /// kept when there is little room (`Arrival::shown`).
    fn output(&self, aether: &Aether, agent: Option<&Agent>, events: &[AgentEvent]) -> String {
        let mut parts = Vec::new();
        if let Some(agent) = agent {
            if let Some(said) = agent.session.as_deref().and_then(|id| said(events, id, self.since)) {
                parts.push(format!("Su último mensaje:\n{said}"));
            } else if let Some(rows) = agent.hosted.as_deref().and_then(|id| screen(aether, id)) {
                parts.push(format!("Lo último en su terminal:\n{rows}"));
            }
            parts.push(format!("Es {}.", agent.references()));
        }
        if !self.note.is_empty() { parts.push(format!("Lo que ibas a hacer entonces: {}", self.note)); }
        parts.join("\n")
    }

    /// Looks until there are news, and brings them. It ends without a word when the user stops it, when nothing may come of
    /// it any more («parar todo», «olvida»), and when another wait takes its place.
    fn run(self: Arc<Self>, engine: &Weak<Aether>, settle: Settle) {
        let poll = (settle.active_ms / 2).clamp(10, 2_000);
        let mut look = self.agent.clone().map(|agent| Look::new(agent, settle, self.began));
        loop {
            std::thread::sleep(Duration::from_millis(self.until.saturating_sub(now_ms()).clamp(1, poll)));
            let Some(aether) = engine.upgrade() else { return };
            if !self.open() || !aether.waits.stands(&self.origin) { return; }
            let events = aether.assistant.events_arc();
            let now = now_ms();
            let news = look.as_mut().and_then(|look| look.news(self.since, terminals(&aether).as_deref(), &events, now))
                .or_else(|| (now >= self.until).then_some(News::Late));
            let Some(news) = news else { continue };
            let agent = look.as_ref().map(|look| &look.agent);
            let (text, output) = (self.line(agent, news), self.output(&aether, agent, &events));
            if !self.end() { return; }
            let who = agent.and_then(|agent| agent.session.as_deref().or(agent.hosted.as_deref())).filter(|_| news.stops());
            let first = who.is_none_or(|who| aether.first_to_tell(&self.origin, who, self.began));
            let origin = self.origin.clone();
            // Off the list first: the turn it opens reads what still runs.
            drop(self);
            Aether::tell(engine, Some(&aether.sink), aether.assistant.memory().as_deref(), &origin, text, first.then_some(&output));
            return;
        }
    }
}

impl State {
    /// The waits that run now.
    fn open_waits(&self) -> Vec<Arc<Wait>> {
        let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
        waits.retain(|wait| wait.strong_count() > 0);
        waits.iter().filter_map(Weak::upgrade).filter(|wait| wait.open()).collect()
    }

    /// The chat closes: the conversations where something would still have brought the model back, besides its waits and
    /// what goes on once AETHER opens again (`kept`, a chat for each). Each is given once.
    fn left_with_jobs(&self, kept: &[u64]) -> Vec<Option<String>> {
        let waits: Vec<u64> = self.waits.lock().unwrap_or_else(PoisonError::into_inner).iter()
            .filter_map(Weak::upgrade).map(|wait| wait.origin.chat).collect();
        self.book().chats.iter_mut().filter_map(|(conversation, chat)| {
            let held = Arc::strong_count(&std::mem::take(&mut chat.live));
            let known = waits.iter().chain(kept).filter(|id| **id == chat.id).count();
            (held > 1 + known).then(|| conversation.clone())
        }).collect()
    }

    /// The part of the model's world that says what this conversation waits for, empty when it waits for nothing.
    pub(in crate::aether) fn world_text(&self, conversation: Option<&String>, now: u64) -> String {
        let Some(chat) = self.book().chats.get(&conversation.cloned()).map(|chat| chat.id) else { return String::new() };
        let rows: String = self.open_waits().iter().filter(|wait| wait.origin.chat == chat).map(|wait| {
            let whom = wait.agent.as_ref().map_or_else(|| "the clock".to_owned(), |agent| format!("{} ({})", agent.label, agent.references()));
            let then = if wait.note.is_empty() { String::new() } else { format!(" · then: {}", wait.note) };
            format!("- {} on {whom}, for {}, {} left at most{then}\n", wait.task.id(),
                background::elapsed(now.saturating_sub(wait.began)), background::elapsed(wait.until.saturating_sub(now)))
        }).collect();
        if rows.is_empty() { return rows; }
        format!("\n## Waits (running now)\nWhat this chat waits for. News of any of them open a turn of your own, before the user writes: answer now, without polling. User stop: /kill <id>.\n{rows}")
    }
}

/// The text of an argument, without blanks around it.
fn text(args: &Value, name: &str) -> String { args.get(name).and_then(Value::as_str).unwrap_or_default().trim().to_owned() }

fn minutes(args: &Value) -> Result<Option<u64>, String> {
    let value = args.get("minutes").unwrap_or(&Value::Null);
    let given: Option<f64> = value.as_f64().or_else(|| value.as_str()?.trim().parse().ok());
    // Some models fill in every argument: a blank or a zero asks for nothing.
    if value.is_null() || given == Some(0.0) || value.as_str().is_some_and(|text| text.trim().is_empty()) { return Ok(None); }
    given.filter(|minutes| (1.0..=MAX_MINUTES as f64).contains(minutes))
        .map(|minutes| Some(minutes.ceil() as u64))
        .ok_or_else(|| format!("«minutes» va de 1 a {MAX_MINUTES}"))
}

impl Aether {
    /// The tool `wait_for`. Its words are for the model; an error says why nothing was left waiting.
    pub(in crate::aether) fn wait_for(&self, args: &Value) -> Result<String, String> {
        if !self.goes_on_alone() {
            return Err("en esta ventana ningún turno se abre solo: el resultado de lo que quede en marcha se dice en el chat y lo lees con el siguiente mensaje del usuario. No prometas volver por tu cuenta".into());
        }
        let (named, minutes) = (text(args, "agent"), minutes(args)?);
        let origin = self.origin();
        let unasked = self.waits.unasked();
        if !unasked && !named.is_empty() && origin.follow_up.timer && !origin.follows_agent() {
            return Err("el usuario pidió una revisión por tiempo, no un aviso al responder el agente. Usa solo minutes con el plazo solicitado".into());
        }
        let requested = if named.is_empty() { origin.follow_up.timer } else { origin.follows_agent() };
        const NOT_ASKED: &str = "el usuario no pidió este seguimiento. No programes consultas ni prometas volver; responde solo a lo que pidió";
        if unasked { return Err(NOT_ASKED.into()); }
        let expected = if requested { None } else {
            // An offered wait has no independent timer or model-authored follow-up.
            if minutes.is_some() || !text(args, "then").is_empty() { return Err(NOT_ASKED.into()); }
            Some(self.waits.take_refusal_wait(&origin, &named).ok_or(NOT_ASKED)?)
        };
        // What a web page says must not come back later as the model's own plan.
        let note = if self.web_tainted() { String::new() } else { clean(&text(args, "then"), NOTE_CHARS) };
        let agent = if named.is_empty() { None } else { Some(self.waited_agent(&named)?) };
        if let Some(session) = expected {
            if !agent.as_ref().is_some_and(|a| a.hosted.as_deref() == named.strip_prefix("t-") && a.session.as_ref() == Some(&session)) {
                return Err(NOT_ASKED.into());
            }
        }
        // What one that already finished said is there to read now, unless a message is on its way to it.
        let rest = agent.as_ref().filter(|agent| !self.awaited(agent)).and_then(|agent| self.at_rest(agent));
        let minutes = match (&agent, minutes, &rest) {
            (None, None, _) => return Err("di a qué agente esperas (agent), cuántos minutos (minutes) o las dos cosas".into()),
            (Some(agent), None, Some((rest, false))) => return Ok(format!(
                "No dejé ninguna espera, porque ahora no trabaja. {rest}\nEs {}. Si va a recibir más trabajo por otra vía, repite la llamada con «minutes».", agent.references())),
            (_, minutes, _) => minutes.unwrap_or(AGENT_MINUTES),
        };
        let whom = agent.as_ref().map(|agent| agent.label.clone());
        let id = self.leave_wait(origin, agent, minutes, &note, None)?;
        let about = whom.clone().unwrap_or_else(|| format!("{minutes} min"));
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: format!("{id} · {about}") });
        let left = match whom {
            Some(whom) => format!("Espero a {whom} ({id}). Cuando cierre su turno, pregunte, falle o termine, y a los {minutes} min como tarde, este chat te abre un turno solo con lo que diga. Cuéntale al usuario en una frase qué esperas y termina tu respuesta: no consultes mientras tanto."),
            None => format!("Dejé un aviso a los {minutes} min ({id}): entonces este chat te abre un turno solo. Cuéntaselo al usuario en una frase y termina tu respuesta."),
        };
        Ok(match rest {
            Some((rest, true)) => format!("{left}\nAhora no trabaja, aunque lo que dejó en marcha puede darle otro turno. {rest}"),
            Some((rest, false)) => format!("{left}\nAhora no trabaja, así que espero lo próximo que haga. {rest}"),
            None => left,
        })
    }

    /// The tool `background_status`: what the chat left running, and any part of what one of its jobs wrote, also once it
    /// ended.
    pub(in crate::aether) fn background_status(&self, args: &Value) -> Result<String, String> {
        let (id, page, chat) = (text(args, "id"), processes::Page::of(args)?, self.waits.chat_id(self.conversation_key().as_ref()));
        if !id.is_empty() { return self.processes.report(Some(&id), page, chat); }
        let now = now_ms();
        Ok(format!("{}\n{}{}", self.processes.report(None, page, chat)?, self.background_text(now),
            self.waits.world_text(self.conversation_key().as_ref(), now)))
    }

    /// A message of the chat `origin` reached the agent of the terminal `hosted` at `sent_ms`: what it answers brings the
    /// model back. The words that say so, or nothing where no such turn would come, and then nothing is promised.
    pub(in crate::aether) fn await_answer(&self, origin: Origin, hosted: &str, sent_ms: u64) -> Option<String> {
        if !origin.follows_agent() || !self.goes_on_alone() { return None; }
        let agent = Agent::in_terminal(&terminals(self)?, hosted.strip_prefix("t-").unwrap_or(hosted))?;
        let id = self.leave_wait(origin, Some(agent), AGENT_MINUTES, "", Some(sent_ms)).ok()?;
        Some(format!("Espero su respuesta ({id}) y sigo aquí en cuanto llegue."))
    }

    /// `await_answer` for an action of this chat that was carried out on the terminal `target`: only a message has an answer.
    pub(in crate::aether) fn await_reply(&self, action: &str, target: &str, sent_ms: u64) -> Option<String> {
        if action != ACTION_WRITE { return None; }
        self.await_answer(self.origin(), target, sent_ms)
    }

    /// The chat closes, and with it every wait. Its conversation keeps a line that says so: it had said it would come back.
    pub(in crate::aether) fn close_waits(&self) {
        let engine = self.me.get().cloned().unwrap_or_default();
        // A job in the cloud goes on without anybody following it, and others end here: their promise is over too.
        let kept: Vec<u64> = self.scheduled.waiting().iter().filter(|item| item.kept.is_some())
            .filter_map(|item| item.origin.as_ref()).map(Origin::chat_id).collect();
        for conversation in self.waits.left_with_jobs(&kept) {
            let Some(memory) = self.assistant.memory() else { break };
            let _ = record_turn(&memory, conversation.as_ref(), "aether", JOBS_LEFT, now_ms());
        }
        for wait in self.waits.open_waits().into_iter().filter(|wait| wait.end()) {
            let what = wait.agent.as_ref().map_or_else(|| format!("corté la espera de {} min", wait.minutes()), |agent| format!("dejé de esperar a {}", agent.label));
            let text = format!("{} · Se cerró Aether y {what}.", wait.task.id());
            Aether::tell(&engine, None, self.assistant.memory().as_deref(), &wait.origin, text, None);
        }
    }

    /// Whether the chat of `origin` already went on from how the agent of `session` stands now.
    pub(in crate::aether) fn heard_of(&self, origin: &Origin, session: &str) -> bool {
        self.waits.knows(origin, session, worked(&self.assistant.events_arc(), session))
    }

    /// Whether the news that an agent stopped, about to be told in the chat of `origin`, open a turn: the first ones do, and
    /// whoever tells the same later only shows its line. `who`: its session or, when it has none, its terminal. What was told
    /// before `since` was another matter.
    pub(in crate::aether) fn first_to_tell(&self, origin: &Origin, who: &str, since: u64) -> bool {
        self.waits.first(origin, who, worked(&self.assistant.events_arc(), who).max(since))
    }

    /// `first_to_tell` for the end of an agent that something else than a wait follows. A wait of that chat has the say: it
    /// knows what the model meant to do then.
    pub(in crate::aether) fn goes_on_from(&self, origin: &Origin, who: &str) -> bool {
        let waited = |wait: &Arc<Wait>| wait.origin.chat == origin.chat
            && wait.agent.as_ref().is_some_and(|agent| [&agent.session, &agent.hosted].into_iter().flatten().any(|id| id == who));
        !self.waits.open_waits().iter().any(waited) && self.first_to_tell(origin, who, 0)
    }

    /// The user stopped the agent of the terminal `hosted`: nobody waits for it any more.
    pub(in crate::aether) fn leave_agent(&self, hosted: &str) {
        let hosted = hosted.strip_prefix("t-").unwrap_or(hosted);
        for wait in self.waits.open_waits() {
            if wait.agent.as_ref().is_some_and(|agent| agent.hosted.as_deref() == Some(hosted)) && wait.end() {
                wait.task.stop.store(true, Ordering::SeqCst);
            }
        }
    }

    /// The last words of a session, masked, for the model alone; empty when nobody recorded them.
    pub(in crate::aether) fn last_words(&self, session: &str) -> String {
        said(&self.assistant.events_arc(), session, 0).map(|said| format!("Su último mensaje:\n{said}")).unwrap_or_default()
    }

    /// Leaves a wait behind, and returns its id in `/processes`. One for the same agent in the same chat takes the place of
    /// the one there was: `sent`, when a message reached the agent just now, is when its news begin.
    fn leave_wait(&self, origin: Origin, agent: Option<Agent>, minutes: u64, note: &str, sent: Option<u64>) -> Result<String, String> {
        let (now, settle) = (now_ms(), *self.settle.lock().unwrap());
        let (mut until, mut note) = (now.saturating_add((minutes * MINUTE_MS).min(settle.max_ms)), note.to_owned());
        let mut since = sent.or_else(|| self.read_of(agent.as_ref()?)).unwrap_or(now);
        let mut open = self.waits.open_waits();
        if let Some(agent) = &agent {
            open.retain(|old| {
                let same = old.origin.chat == origin.chat && old.agent.as_ref().is_some_and(|other| other.is(agent)) && old.end();
                if same {
                    // What the model asks for now is what it tells the user; a message only makes the wait longer.
                    if sent.is_none() { since = old.since; } else { until = until.max(old.until); }
                    if note.is_empty() { note.clone_from(&old.note); }
                    old.task.stop.store(true, Ordering::SeqCst);
                }
                !same
            });
        }
        if open.len() >= MAX_WAITS { return Err(format!("ya hay {MAX_WAITS} esperas en marcha; el usuario las ve con /processes y quita una con /kill")); }
        let title = agent.as_ref().map_or_else(|| format!("{minutes} min"), |agent| agent.label.clone());
        let mut trace = self.activity("wait_for", &format!("Espera {}{title}", if agent.is_some() { "a " } else { "" }));
        trace.told(true);
        let task = self.processes.register_for(processes::Kind::Wait, title, None, self.conversation_key())?;
        let id = task.id().to_owned();
        trace.at("", &id);
        trace.running(&note);
        let wait = Arc::new(Wait { _trace: trace, task, origin, agent, since, began: now, until, note, over: AtomicBool::new(false) });
        self.waits.waits.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&wait));
        let engine = self.me.get().cloned().unwrap_or_default();
        std::thread::Builder::new().name(format!("aether-{id}")).spawn(move || wait.run(&engine, settle))
            .map_err(|_| "no pude dejar la espera en marcha en este equipo".to_owned())?;
        Ok(id)
    }

    /// Where the news of `agent` begin (`read_up_to`). Nothing was read of a terminal whose session is not known yet: what
    /// that one has said by the time it is known is news.
    fn read_of(&self, agent: &Agent) -> Option<u64> {
        let Some(session) = agent.session.as_deref() else { return Some(0) };
        let events = self.assistant.events_arc();
        let rows = assistant::session_rows(&events);
        rows.iter().find(|row| row.id == session).map_or(Some(0), |row| read_up_to(row, &events))
    }

    fn awaited(&self, agent: &Agent) -> bool {
        let chat = self.origin().chat;
        self.waits.open_waits().iter().any(|wait| wait.origin.chat == chat && wait.agent.as_ref().is_some_and(|other| other.is(agent)))
    }

    /// The agent `named`: a terminal, a mission, or a session by its id or by the tag the chat shows.
    fn waited_agent(&self, named: &str) -> Result<Agent, String> {
        let list = terminals(self).unwrap_or_default();
        let unknown = match self.resolve_agent(named, &list) {
            Ok(reference) => {
                let hosted = reference.strip_prefix("t-").unwrap_or(&reference);
                return Agent::in_terminal(&list, hosted)
                    .ok_or_else(|| format!("no veo ninguna terminal activa «{}»; consúltalas con terminal_agents", clean(named, 40)));
            }
            Err(why) => why,
        };
        let tag = named.trim_start_matches('#');
        let (events, hidden) = (self.assistant.events_arc(), self.hidden_session_ids());
        let mut rows = assistant::session_rows(&events);
        rows.retain(|row| (row.id == tag || short_session(&row.id) == tag) && !row.spawned && row.parent.is_none()
            && !hidden.contains(read_progress::bare_session_id(&row.id))
            && !row.project.as_deref().is_some_and(|folder| self.assistant.internal_folder(folder)));
        match rows.as_slice() {
            [row] => Ok(Agent::of_session(row, &list)),
            [] => Err(format!("{unknown}. Los procesos, las operaciones y los trabajos en la nube de este chat ya vuelven solos, menos un proceso con after: leave: no necesitan una espera")),
            _ => Err("hay varias sesiones con esa referencia; usa la de su terminal (t-...)".into()),
        }
    }

    /// How an agent that already finished stands, with its last words, which are there to read now, and whether it may go
    /// on by itself (`News::at_rest`).
    fn at_rest(&self, agent: &Agent) -> Option<(String, bool)> {
        let (session, events, now) = (agent.session.as_deref()?, self.assistant.events_arc(), now_ms());
        let rows = assistant::session_rows(&events);
        let row = rows.iter().find(|row| row.id == session)?;
        let (news, goes_on) = News::at_rest(row, &events, now)?;
        let said = said(&events, session, 0).map_or_else(|| "No tengo su texto: léelo con session_read o terminal_agents.".to_owned(), |said| format!("Su último mensaje:\n{said}"));
        Some((format!("{}: {} (hace {}). {said}", agent.label, news.says(), background::elapsed(now.saturating_sub(row.last_ts))), goes_on))
    }
}

#[cfg(test)]
#[path = "wait_for_tests.rs"]
mod tests;
