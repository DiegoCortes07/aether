//! The user's computer in Aether's hands, in real time (docs/aether-desktop.md).
//!
//! The user opens a session and from then on asks for things in the chat or aloud; a model looks at the screen and acts until
//! the thing is done, and hears every correction meanwhile. The eyes, the hands and the loop are `crates/aether-desktop`;
//! here is who may use them: one session at a time, opened only by the user, for a limited time, audited, and ended by any of
//! the user's stops. Other agents come in through `share`, into that same session and under its same rules.
//!
//! The supervised window of `computer` is another thing and stays as it is: there every action is confirmed.
mod intent;
mod motor;
pub(crate) use motor::motors;
mod plan;
mod session;
#[cfg(windows)]
mod connect;
#[cfg(windows)]
mod share;
#[cfg(windows)]
pub(crate) mod shim;
#[cfg(all(test, windows))]
mod live;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use session::Trail;
#[cfg(test)]
pub(crate) use tests::{asks, at_work};

use super::*;
use aether_desktop::control::Stop;
use serde_json::{json, Value};
use session::{Bell, Body, Session};
pub(crate) use session::{Mark, Over, Progress, Step};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::Duration;

pub(super) const TOOL: &str = "computer_task";
pub(super) const AUDIT: &str = "computer_live";
const AUDIT_ACT: &str = "computer_live_act";
/// Ends the session from any application.
pub(crate) const STOP_KEY: &str = "Ctrl+Alt+Shift+Backspace";
/// The hidden mode of this program that is the worker of a session.
pub(crate) const WORKER_FLAG: &str = "--desktop-worker";
const MINUTES: u32 = 30;
const MAX_MINUTES: u32 = 120;
const GOAL_CHARS: usize = 4_000;
const USAGE: &str = "Escribe /computer on [30m] y pídeme cosas, o /computer <lo que quieres que haga>. También: pausa, sigue, para, off, motor [alias] y connect <claude|codex|opencode|agy>. Una sola ventana, confirmando cada acción: /computer window.";
const OPENING: &str = "Abriendo el control del escritorio…";
const PLAN: &str = "en un servicio de solo lectura no controlo el escritorio; usa un chat con permiso para actuar";

/// Says something in the chat of whoever opened the session.
type Notify = Box<dyn Fn(&str) + Send + Sync>;
/// How the hands are made: the real worker, or a fake in the tests.
type Start = Arc<dyn Fn(Arc<Bell>) -> Result<Box<dyn Body>, String> + Send + Sync>;

#[derive(Default)]
pub(in crate::aether) struct State {
    live: Mutex<Option<Arc<Session>>>,
    /// The session that is still opening, so that a stop reaches it too.
    opening: Mutex<Option<Arc<Bell>>>,
    /// The tasks that ended and the chat did not say yet: one that was cut because its session closed is among them.
    over: Arc<Mutex<Vec<Over>>>,
    start: Mutex<Option<Start>>,
    /// The last message the user did not want for the desktop. Sent again, it is for the chat.
    declined: Mutex<Option<String>>,
    /// The model of the tests, which have no key of any.
    #[cfg(test)]
    brain: Mutex<Option<Arc<dyn aether_desktop::driver::Brain>>>,
    /// Held by the thread of a session from before its hands exist until they are gone: the next one never meets the hotkeys or
    /// the pipe of the last.
    seat: Mutex<()>,
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { of.lock().unwrap_or_else(|e| e.into_inner()) }

impl State {
    fn live(&self) -> Option<Arc<Session>> { lock(&self.live).clone().filter(|s| s.live()) }
    /// Ends whatever is open or opening. True when there was something.
    pub(super) fn close(&self) -> bool {
        let opening = lock(&self.opening).take().inspect(|bell| bell.control.stop(Stop::Killed)).is_some();
        let live = lock(&self.live).take();
        // The hands may take a moment to leave: nobody waits for them here.
        if let Some(session) = &live {
            session.control().stop(Stop::Killed);
            let session = session.clone();
            let _ = std::thread::Builder::new().name("aether-desktop-end".into()).spawn(move || session.close());
        }
        opening || live.is_some()
    }
}

/// What the user approves: a session and, perhaps, the first thing to do in it.
#[derive(Clone)]
pub(super) struct Request {
    goal: Option<String>,
    minutes: u32,
    /// It was said, not typed: so are the answers.
    voice: bool,
    /// The message this was understood from, when nobody but `intent` said that it was for the desktop.
    guessed: Option<String>,
}

impl Request {
    pub(super) fn target(&self) -> String { "escritorio".into() }
    pub(super) fn summary(&self) -> String {
        let what = self.goal.as_ref().map_or_else(String::new, |goal| format!(" para: «{}»", short(goal, 300)));
        format!("controlar tu ratón y tu teclado hasta {} minutos{what}", self.minutes)
    }
    pub(super) fn parts(&self) -> Vec<ConfirmPart> {
        let mut parts = vec![ConfirmPart::action(format!("controlar tu ratón y tu teclado hasta {} minutos", self.minutes))];
        if let Some(goal) = &self.goal { parts.push(ConfirmPart::data("Qué haré", goal.clone())); }
        parts.push(ConfirmPart::data("Mientras dure", format!("El modelo recibe imágenes de tu pantalla. Enviar, pagar, borrar o publicar te lo pregunto antes. Esc dos veces me detiene y {STOP_KEY} lo cierra.")));
        parts
    }
    pub(super) fn audit_payload(&self) -> String {
        json!({"minutes": self.minutes, "task": self.goal.is_some()}).to_string()
    }
}

/// One line, cut with an ellipsis.
fn short(text: &str, chars: usize) -> String {
    let line = clean(text, chars + 1);
    if line.chars().count() <= chars { return line; }
    let mut cut: String = line.chars().take(chars.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// What `/computer …` asks for. A goal is anything of two words or more that is not one of the command's own: «para» stops, and
/// «para la música» is something to do.
#[derive(Debug, PartialEq, Eq)]
enum Words<'a> { Window, Status, Off, On(Option<u32>), BadTime, Pause, Resume, Stop, Motor(&'a str), Connect(&'a str), Goal(&'a str), Unknown }

impl<'a> Words<'a> {
    fn of(arg: &'a str) -> Self {
        let arg = arg.trim();
        let (first, rest) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
        let rest = rest.trim();
        let (word, more) = (crate::voice::text::normalize(first), rest.split_whitespace().count());
        match (word.as_str(), more) {
            ("window" | "allow" | "models" | "model", _) => Self::Window,
            ("" | "status" | "estado", 0) => Self::Status,
            ("off" | "apaga" | "apagar" | "cierra" | "cerrar", 0) => Self::Off,
            ("on" | "activa" | "activar", 0) => Self::On(None),
            ("on", _) => minutes(rest).map_or(Self::BadTime, |minutes| Self::On(Some(minutes))),
            ("pausa" | "pause", 0) => Self::Pause,
            ("sigue" | "continua" | "resume", 0) => Self::Resume,
            ("para" | "stop" | "detente", 0) => Self::Stop,
            ("motor", 0 | 1) => Self::Motor(rest),
            // «conecta el bluetooth» is something to do; «connect codex» is not.
            ("connect" | "conecta" | "conectar", 0 | 1) => Self::Connect(rest),
            (_, 0) => Self::Unknown,
            _ => Self::Goal(arg),
        }
    }
}

/// The task in the words of a `/computer`, to show it as something the user said.
pub(crate) fn goal(arg: &str) -> Option<&str> { if let Words::Goal(goal) = Words::of(arg) { Some(goal) } else { None } }
/// Whether these words run another program's command, which takes seconds.
pub(crate) fn connects(arg: &str) -> bool { matches!(Words::of(arg), Words::Connect(program) if !program.is_empty()) }

/// `30`, `30m`, `30 min`, `1h`.
fn minutes(words: &str) -> Option<u32> {
    let words = words.trim().to_lowercase();
    let digits = words.chars().take_while(char::is_ascii_digit).count();
    let n: u32 = words[..digits].parse().ok()?;
    let n = match words[digits..].trim() { "" | "m" | "min" | "minuto" | "minutos" => n, "h" | "hora" | "horas" => n.checked_mul(60)?, _ => return None };
    (1..=MAX_MINUTES).contains(&n).then_some(n)
}

/// The tool a chat model has to do something on the desktop. The user approves it with the keyboard; from there on the desktop
/// loop does it, not the chat.
fn tools() -> Vec<Value> {
    if !cfg!(windows) { return Vec::new(); }
    vec![json!({
        "name": TOOL,
        "description": "Operate the user's Windows desktop in real time with mouse and keyboard, across any applications, to do one concrete thing the user asked for (open programs, click, type, fill in, look something up in an application). Use it when the request needs a graphical application and no other tool does it. Call it at once with everything the user said: Aether itself asks them to confirm, so never ask first. Another loop then sees the screen, acts and reports in the chat: do not describe steps, and do not claim it is done.",
        "inputSchema": {"type": "object", "properties": {"goal": {"type": "string", "maxLength": GOAL_CHARS, "description": "What to achieve, complete and in the user's language, with every name, text and detail they gave."}}, "required": ["goal"], "additionalProperties": false},
    })]
}

/// The entry of the worker process of a session.
#[cfg(windows)]
pub(crate) fn worker_entry() -> i32 { aether_desktop::worker::entry(super::child_process::trusted_parent) }

#[cfg(windows)]
fn real_hands(bell: Arc<Bell>) -> Result<Box<dyn Body>, String> {
    let exe = std::env::current_exe().map_err(|_| "no encontré el programa de Aether".to_owned())?;
    let mut command = std::process::Command::new(exe);
    command.arg(WORKER_FLAG);
    let worker = aether_desktop::client::Worker::start(
        command,
        |child| super::child_process::contain(child).map(|job| Box::new(job) as Box<dyn std::any::Any + Send + Sync>),
        move |signal| bell.hear(signal),
    )?;
    Ok(Box::new(worker))
}
#[cfg(not(windows))]
fn real_hands(_bell: Arc<Bell>) -> Result<Box<dyn Body>, String> { Err("el control del escritorio necesita Windows".into()) }

/// Audit rows written apart: an act never waits for the disk. It ends with the session.
fn ledger(memory: Arc<crate::persistence::Memory>) -> Option<mpsc::Sender<crate::persistence::AuditEntry>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("aether-desktop-audit".into()).spawn(move || for row in rx { let _ = memory.audit_insert(&row); }).ok()?;
    Some(tx)
}

impl Aether {
    /// `/computer …`. `None` when the words are for the supervised window (`computer_command`). Empty when there is nothing to
    /// say: the desktop has the words.
    pub(crate) fn pilot_command(&self, arg: &str) -> Option<String> {
        let session = self.pilot.live();
        Some(match Words::of(arg) {
            Words::Window => return None,
            Words::Status => return session.map(|s| s.status()),
            Words::Off => {
                if !self.pilot.close() { return None; }
                self.computer.revoke();
                "Control del escritorio cerrado.".into()
            }
            Words::BadTime => format!("El tiempo va de 1 minuto a {MAX_MINUTES}: /computer on 45m."),
            Words::On(minutes) if session.is_some() => self.with_pilot(|s| s.open_again(minutes.map(|m| Duration::from_secs(u64::from(m) * 60)))),
            Words::On(minutes) => self.pilot_request(Request { goal: None, minutes: minutes.unwrap_or(MINUTES), voice: false, guessed: None }),
            Words::Pause => self.with_pilot(|s| { s.pause(); "En pausa. /computer sigue continúa.".into() }),
            Words::Resume => self.with_pilot(|s| { s.resume(); "Sigo.".into() }),
            Words::Stop => self.with_pilot(|s| if s.halt() { "Deteniendo…".into() } else { "No estaba haciendo nada.".into() }),
            Words::Motor(choice) => self.pilot_motor(choice),
            #[cfg(windows)]
            Words::Connect(program) => connect::command(program),
            #[cfg(not(windows))]
            Words::Connect(_) => "El control del escritorio necesita Windows.".into(),
            Words::Goal(goal) => match session {
                Some(session) => { self.pilot_record(goal); session.hear(goal, false); String::new() }
                None => self.pilot_request(Request { goal: Some(goal.to_owned()), minutes: MINUTES, voice: false, guessed: None }),
            },
            Words::Unknown => USAGE.into(),
        })
    }

    fn with_pilot(&self, act: impl FnOnce(&Session) -> String) -> String {
        self.pilot.live().map_or_else(|| "El control del escritorio está cerrado: ábrelo con /computer on.".into(), |s| act(&s))
    }

    /// The typed command is the user's own approval.
    fn pilot_request(&self, request: Request) -> String {
        if let Some(goal) = &request.goal { self.pilot_record(goal); }
        self.run_op(&Op::Pilot(Box::new(request)), true).unwrap_or_else(|why| why)
    }

    /// The gate of every way in: the user's approval, never read-only access, one session.
    pub(super) fn pilot_check(&self, request: &Request, approved: bool) -> Result<(), String> {
        if !approved { return Err("controlar el escritorio requiere tu confirmación explícita; no hice nada".into()); }
        if self.read_only_host() { return Err(PLAN.into()); }
        if lock(&self.pilot.opening).is_some() { return Err("el control del escritorio ya se está abriendo".into()); }
        if self.pilot.live().is_some_and(|s| s.working()) { return Err("ya estoy usando el escritorio: dime el cambio y lo aplico".into()); }
        if let (Some(_), Err(why)) = (&request.goal, self.pilot_brain()) { return Err(why); }
        Ok(())
    }

    /// Opens the session on a thread of its own, which then watches over it until it ends.
    pub(super) fn pilot_open(&self, request: &Request) -> Result<String, String> {
        // Open from the task before: this is the next one.
        if let Some(session) = self.pilot.live() {
            return Ok(match &request.goal {
                Some(goal) => { session.hear(goal, request.voice); "Voy.".into() }
                None => session.open_again(None),
            });
        }
        let engine = self.me.get().cloned().unwrap_or_default();
        // Without a model of its own a session still serves the agents that bring theirs; `pilot_check` refuses a task.
        let brain = self.pilot_brain();
        // The two never overlap: they answer to the same stop keys.
        self.computer.revoke();
        let bell = Arc::new(Bell::default());
        {
            let mut opening = lock(&self.pilot.opening);
            if opening.is_some() { return Err("el control del escritorio ya se está abriendo".into()); }
            *opening = Some(bell.clone());
        }
        let start = lock(&self.pilot.start).clone().unwrap_or_else(|| Arc::new(real_hands));
        let (state, request, ledger) = (self.pilot.clone(), request.clone(), self.assistant.memory().and_then(ledger));
        let named = brain.as_ref().map_or_else(|_| None, |b| Some(b.name()));
        let spawned = std::thread::Builder::new().name("aether-desktop-session".into()).spawn(move || {
            let _seat = lock(&state.seat);
            let say = notifier(engine.clone());
            let body = match start(bell.clone()) {
                Ok(body) => body,
                Err(why) => {
                    lock(&state.opening).take();
                    say(&format!("No pude abrir el control del escritorio: {why}."));
                    return;
                }
            };
            let session = {
                // A stop finds the session here, as one that opens, or in `live`, never in between.
                let mut opening = lock(&state.opening);
                if opening.take().is_none() {
                    drop(opening);
                    body.end();
                    return;
                }
                // Without a model that sees, the desktop is for other agents and the chat goes on being the chat.
                let direct = request.goal.is_none() && brain.is_ok();
                let session = Session::new(bell, body, brain.ok(), Duration::from_secs(u64::from(request.minutes) * 60), direct, notifier(engine.clone()), ledger, state.over.clone());
                *lock(&state.live) = Some(session.clone());
                session
            };
            #[cfg(windows)]
            let _share = share::Share::open(&session);
            #[cfg(windows)]
            connect::refresh();
            match (&request.goal, named) {
                (Some(goal), _) => session.hear(goal, request.voice),
                (None, Some(name)) => say(&format!("Tengo el control del escritorio durante {} min con {name}. Hasta que lo cierres, lo que escribas o digas aquí es para el escritorio. Esc dos veces me detiene.", request.minutes)),
                (None, None) => say(&format!("El escritorio queda abierto {} min para los agentes conectados. No hay un modelo con visión listo para mí: míralos con /computer motor.", request.minutes)),
            }
            let why = session.keep();
            session.close();
            { let mut live = lock(&state.live); if live.as_ref().is_some_and(|l| Arc::ptr_eq(l, &session)) { *live = None; } }
            if let Some(why) = why { say(why); }
        });
        if spawned.is_err() {
            lock(&self.pilot.opening).take();
            return Err("no se pudo abrir el hilo del control del escritorio".into());
        }
        Ok(OPENING.into())
    }

    /// What the user wrote or said while a session is open goes to the desktop, not to the chat. True when it was taken.
    pub(crate) fn pilot_hears(&self, text: &str, voice: bool) -> bool {
        let Some(session) = self.pilot.live() else { return false };
        let text = text.trim();
        if text.is_empty() { return false; }
        let answer = protocol::parse_answer(text);
        if session.control().reviewing() {
            use protocol::Answer;
            match answer {
                Answer::Yes | Answer::Phrase if voice => session.say("Eso solo se confirma con el teclado: Ctrl+Alt+Enter."),
                Answer::Yes | Answer::Phrase => session.control().decide(true),
                Answer::No => session.control().decide(false),
                // Another agent waits at the door, and this is not about it: a no for that one, and the words go where they were going.
                Answer::Other if session.entering() => {
                    let mine = session.listens_to_user();
                    if mine { self.pilot_record(text); session.hear(text, voice); }
                    session.control().decide(false);
                    return mine;
                }
                // Something else instead of a yes is a no, and a correction.
                Answer::Other => { session.control().decide(false); self.pilot_record(text); session.hear(text, voice); }
            }
            return true;
        }
        if (session.listens() || session.has_guest()) && crate::voice::text::urgent(text).is_some_and(|urgent| self.pilot_urgent(urgent)) { return true; }
        // Between tasks the chat is the chat, except for one more thing that can only be for the desktop: it was already
        // allowed. What only seems to be gets its card (`pilot_chat`).
        if !session.listens() && !(session.sees() && intent::of(text, &|name| session.installed(name)) == Some(intent::Wish::Do { sure: true })) { return false; }
        self.pilot_record(text);
        session.hear(text, voice);
        true
    }

    /// A stop, a pause or a go on, by voice or typed. False for a «sigue» with nothing paused: those are ordinary words, about
    /// what was done before.
    pub(crate) fn pilot_urgent(&self, urgent: crate::voice::text::Urgent) -> bool {
        use crate::voice::text::Urgent;
        let Some(session) = self.pilot.live() else { return false };
        match urgent {
            Urgent::Stop => { session.halt(); true }
            Urgent::Pause => { if session.working() || session.has_guest() { session.pause(); } true }
            Urgent::Resume => { let paused = session.control().paused(); session.resume(); paused }
        }
    }

    /// Ctrl+X in the chat: stops what the desktop is doing. False when it was doing nothing.
    pub(crate) fn pilot_halt(&self) -> bool { self.pilot.live().is_some_and(|s| s.halt()) }
    pub(crate) fn pilot_live(&self) -> bool { self.pilot.live().is_some() }
    /// Whether the user is talking to the desktop, so the microphone stays open.
    pub(crate) fn pilot_listens_aloud(&self) -> bool { self.pilot.live().is_some_and(|s| s.listens_aloud()) }
    pub(crate) fn pilot_working(&self) -> bool { self.pilot.live().is_some_and(|s| s.working()) }
    /// Whether it waits for the user's yes or no.
    pub(crate) fn pilot_asks(&self) -> bool { self.pilot.live().is_some_and(|s| s.control().reviewing()) }
    /// Whether the user pressed Ctrl+Shift+Space since the last time.
    pub(crate) fn pilot_take_talk(&self) -> bool { self.pilot.live().is_some_and(|s| s.take_talk()) }
    /// What a task asked aloud wants read aloud.
    pub(crate) fn pilot_take_speech(&self) -> Vec<String> { self.pilot.live().map(|s| s.take_speech()).unwrap_or_default() }

    /// What the desktop is doing and the seconds the session has left. Read on every tick of the terminal.
    pub(crate) fn pilot_indicator(&self) -> Option<(Mark, u64)> {
        let session = self.pilot.live()?;
        Some((session.mark(), session.left().as_millis().div_ceil(1000) as u64))
    }

    /// The user's task on the desktop, for the rows the chat shows while it lasts.
    pub(crate) fn pilot_progress(&self) -> Option<Progress> { self.pilot.live()?.progress() }
    /// The tasks that ended since the last time, for the line each one leaves in the chat.
    pub(crate) fn pilot_take_over(&self) -> Vec<Over> { std::mem::take(&mut *lock(&self.pilot.over)) }

    /// The tool of the chat's model, only while it can work: a model that sees is ready, the user is not in read-only access, and the
    /// desktop is not already busy.
    pub(super) fn pilot_tools(&self) -> Vec<Value> {
        if self.read_only_host() || self.pilot_working() || self.pilot_brain().is_err() { return Vec::new(); }
        tools()
    }

    /// `computer_task` of the chat's model: the card the user answers with the keyboard.
    pub(super) fn pilot_tool(&self, call: &Call) -> ToolOutcome {
        let goal = call.text("goal");
        let goal = goal.trim();
        if goal.is_empty() || goal.chars().count() > GOAL_CHARS { return self.refuse(TOOL, "falta decir qué hacer, o es demasiado largo"); }
        let request = Request { goal: Some(goal.to_owned()), minutes: MINUTES, voice: false, guessed: None };
        if let Err(why) = self.pilot_check(&request, true) { return self.refuse(TOOL, &why); }
        self.ask_op(Op::Pilot(Box::new(request)), vec![])
    }

    /// An ordinary message that asks for the desktop: the card at once, without waiting for a model. `None` leaves it to the chat.
    pub(super) fn pilot_chat(&self, text: &str, voice: bool) -> Option<String> {
        // The hands exist only on Windows; a test brings its own, so the rest of this runs on every platform.
        if !cfg!(any(windows, test)) { return None; }
        let wish = intent::of(text, &installed)?;
        let text = text.trim();
        // Not for the desktop: the user already said so.
        if lock(&self.pilot.declined).take_if(|declined| declined.as_str() == text).is_some() { return None; }
        let goal = match wish {
            intent::Wish::Open => None,
            // In read-only access nothing is done, and a plan can well be about this.
            intent::Wish::Do { .. } if self.read_only_host() => return None,
            intent::Wish::Do { .. } => Some(text.to_owned()),
        };
        let request = Request { goal, minutes: MINUTES, voice, guessed: Some(text.to_owned()) };
        if let Err(why) = self.pilot_check(&request, true) {
            let again = self.pilot_declined(&request).unwrap_or_default();
            return Some(format!("No puedo usar tu computador ahora: {}. {again}", why.trim_end_matches('.')).trim_end().to_owned());
        }
        match self.ask_op(Op::Pilot(Box::new(request)), vec![]) {
            ToolOutcome::Ask(question) => Some(question),
            ToolOutcome::Result(why) => Some(why),
        }
    }

    /// The user said no to a card nobody asked for: the same message, sent again, is for the chat. What to tell them about it.
    pub(super) fn pilot_declined(&self, request: &Request) -> Option<&'static str> {
        let guessed = request.guessed.clone()?;
        *lock(&self.pilot.declined) = Some(guessed);
        Some("Si era para el chat, envíalo otra vez.")
    }

    /// Whether this conversation is one that is kept.
    fn pilot_keeps(&self) -> bool { self.thread.portable.saves_transcript(&self.assistant.engine_snapshot()) }

    /// The user's words stay in the conversation, so the chat knows later what was asked.
    fn pilot_record(&self, text: &str) {
        if !self.pilot_keeps() { return; }
        if let Some(memory) = self.assistant.memory() {
            let _ = record_turn(&memory, self.conversation_key().as_ref(), "user", &clean(text, GOAL_CHARS), crate::collector::now_ms());
        }
    }

    fn pilot_say(&self, text: &str) {
        let conversation = self.conversation_key();
        if let Some(memory) = self.assistant.memory().filter(|_| self.pilot_keeps()) { let _ = record_turn(&memory, conversation.as_ref(), "aether", text, crate::collector::now_ms()); }
        Self::emit_background_notice(&self.me.get().cloned().unwrap_or_default(), &self.sink, conversation.as_deref(), text.to_owned());
    }
}

#[cfg(all(windows, not(test)))]
fn installed(name: &str) -> bool { aether_desktop::win::apps::installed(name) }
/// The tests do not depend on what this computer has.
#[cfg(any(not(windows), test))]
fn installed(_name: &str) -> bool { false }

fn notifier(engine: Weak<Aether>) -> Notify {
    Box::new(move |text| if let Some(aether) = engine.upgrade() { aether.pilot_say(text) })
}
