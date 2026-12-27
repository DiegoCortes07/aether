//! One open session: the hands, what the user wants now, and what is being done with them.
use super::Notify;
use aether_desktop::control::{Control, Decision, Stop};
use aether_desktop::driver::{self, Brain, End, Event, Limits, Trouble};
use aether_desktop::{Act, Desk, Hud, Look, Point, Signal, Status};
use crate::persistence::AuditEntry;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

/// Nobody asked for anything in this time: the hands are put away.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// The same for a session opened for one thing: only long enough to ask for the next one.
const AFTER_TASK: Duration = Duration::from_secs(2 * 60);
/// One request of the user. A task that needs more is told apart in parts.
const TASK: Duration = Duration::from_secs(15 * 60);
const ACTS: u32 = 300;
const REQUESTS: u32 = 150;
/// How long a question about sending, paying or deleting stays on screen. No answer is a no.
const REVIEW: Duration = Duration::from_secs(90);
const ANSWER: Duration = Duration::from_secs(120);
/// An immediate order waits this long for the user to let go of the mouse.
const HANDS_OFF: Duration = Duration::from_secs(20);
/// How often the session checks its clock and the health of the hands.
const BEAT: Duration = Duration::from_secs(1);
const LAST: usize = 8;
/// Different acts in a row of a task that the chat shows at once.
const STEPS: usize = 3;
/// Requests of before the model is reminded of, and how much of each.
const BEFORE: usize = 4;
const BEFORE_CHARS: usize = 300;

/// The eyes and hands of a session: the real worker, or a fake in the tests.
pub(super) trait Body: Desk {
    /// A new task begins.
    fn arm(&self);
    /// The act under way is no longer wanted.
    fn abandon(&self);
    fn installed(&self, name: &str) -> bool;
    fn alive(&self) -> bool;
    /// Puts the hands away at once, whatever they were doing.
    fn end(&self);
}

#[cfg(windows)]
impl Body for aether_desktop::client::Worker {
    fn arm(&self) { aether_desktop::client::Worker::arm(self) }
    fn abandon(&self) { aether_desktop::client::Worker::abandon(self) }
    fn installed(&self, name: &str) -> bool { aether_desktop::client::Worker::installed(self, name) }
    fn alive(&self) -> bool { aether_desktop::client::Worker::alive(self) }
    fn end(&self) { aether_desktop::client::Worker::end(self) }
}

/// What the hooks and hotkeys of the hands write, and the session reads. It exists before the hands do.
#[derive(Default)]
pub(super) struct Bell {
    pub(super) control: Control,
    talk: AtomicBool,
    /// Every stop of the user, whatever was going on. Another agent is let in until the next one.
    stops: AtomicU64,
}

impl Bell {
    pub(super) fn hear(&self, signal: Signal) {
        if signal == Signal::Talk { self.talk.store(true, Ordering::SeqCst); return; }
        if signal == Signal::Halt { self.stops.fetch_add(1, Ordering::SeqCst); }
        self.control.signal(signal);
    }
}

/// Who has the hands now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Busy { Task { goal: String }, Agent(String) }

/// Acts of a task that came one after the other and were the same, as the hands said them (`grammar::describe`): never a text
/// that was typed, nor the title of a window (`untitled`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) what: String,
    /// The program they landed on, as people call it. Empty when it is not known.
    pub(crate) app: String,
    pub(crate) done: bool,
    pub(crate) times: u32,
}

/// What a task did: how many acts, how many of them were not done, and the newest ones, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Trail {
    pub(crate) acts: u32,
    pub(crate) undone: u32,
    pub(crate) steps: VecDeque<Step>,
}

/// What an act did without the names the model gave: a window goes by its title, and what it tries to open may be a path or an
/// address.
fn untitled(what: &str, app: &str) -> String {
    match what.split_once(' ') {
        Some(("pasa", _)) if app.is_empty() => "pasa a otra ventana".into(),
        Some(("pasa", _)) => app.strip_prefix("el ").map_or_else(|| format!("pasa a {app}"), |app| format!("pasa al {app}")),
        Some(("abre", name)) if name.contains(['/', '\\']) => "abre un programa".into(),
        _ => what.to_owned(),
    }
}

impl Trail {
    /// `window` is where it landed, «program · title»: of it only the program is kept, as in the audit.
    fn add(&mut self, what: &str, window: &str, done: bool) {
        let process = window.split(" · ").next().unwrap_or_default();
        let app = if process.is_empty() { String::new() } else { aether_desktop::risk::application(process) };
        let what = untitled(what, &app);
        self.acts += 1;
        self.undone += u32::from(!done);
        if let Some(same) = self.steps.back_mut().filter(|step| step.what == what && step.app == app && step.done == done) {
            same.times += 1;
            return;
        }
        self.steps.push_back(Step { what, app, done, times: 1 });
        if self.steps.len() > STEPS { self.steps.pop_front(); }
    }
}

/// What the chat shows of the user's task while it lasts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    pub(crate) state: Mark,
    /// Held because the user asked it to wait, and not by their hand on the mouse.
    pub(crate) paused: bool,
    pub(crate) trail: Trail,
}

/// A task that ended, for the line it leaves in the chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Over { pub(crate) trail: Trail, pub(crate) took: Duration }

struct View {
    busy: Option<Busy>,
    /// What the task under way did so far, and when it began.
    trail: Trail,
    began: Instant,
    /// The same, as it was when the model was last asked for the next step (`Session::progress`).
    told: Trail,
    /// Waiting for the user: a question, or their key for something delicate.
    asking: bool,
    /// What it waits for is whether another agent may come in.
    entering: bool,
    /// Another agent was let in, and how many stops there had been by then: one more and it is out.
    guest: Option<u64>,
    held: bool,
    used: Instant,
    last: VecDeque<String>,
    /// What was asked before in this session and how it ended, so that «ahora el otro» means something.
    before: VecDeque<(String, String)>,
    /// How long the model took to say its first line, each time.
    first_line: Vec<u32>,
    /// The task was asked aloud, so what is said is also spoken.
    voice: bool,
    speech: Vec<String>,
}

/// What the screen shows of a session. Cheap to compare on every tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark { Ready, Acting, Held, Asking }

pub(crate) struct Session {
    bell: Arc<Bell>,
    body: Box<dyn Body>,
    brain: Option<Arc<dyn Brain>>,
    until: Mutex<Instant>,
    /// Opened to talk to the desktop («/computer on»): everything the user says is for it. A session opened for one task
    /// leaves the chat to the chat as soon as the task ends.
    direct: AtomicBool,
    /// The last thing asked was said, not typed.
    aloud: AtomicBool,
    view: Mutex<View>,
    /// The tasks that ended and the chat did not say yet. It reads them once the session closed too.
    over: Arc<Mutex<Vec<Over>>>,
    notify: Notify,
    ledger: Option<mpsc::Sender<AuditEntry>>,
    /// To hand itself to the thread of a task.
    me: OnceLock<Weak<Session>>,
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(bell: Arc<Bell>, body: Box<dyn Body>, brain: Option<Arc<dyn Brain>>, life: Duration, direct: bool, notify: Notify, ledger: Option<mpsc::Sender<AuditEntry>>, over: Arc<Mutex<Vec<Over>>>) -> Arc<Self> {
        let now = Instant::now();
        let view = View { busy: None, trail: Trail::default(), began: now, told: Trail::default(), asking: false, entering: false, guest: None, held: false, used: now, last: VecDeque::new(), before: VecDeque::new(), first_line: Vec::new(), voice: false, speech: Vec::new() };
        let session = Arc::new(Self { bell, body, brain, until: Mutex::new(now + life), direct: AtomicBool::new(direct), aloud: AtomicBool::new(false), view: Mutex::new(view), over, notify, ledger, me: OnceLock::new() });
        let _ = session.me.set(Arc::downgrade(&session));
        session.body.hud(&Hud::Idle);
        session
    }

    fn view(&self) -> MutexGuard<'_, View> { self.view.lock().unwrap_or_else(|e| e.into_inner()) }
    pub(super) fn control(&self) -> &Control { &self.bell.control }
    #[cfg(test)]
    pub(super) fn bell(&self) -> &Bell { &self.bell }
    pub(super) fn desk(&self) -> &dyn Desk { &*self.body }
    pub(super) fn until(&self) -> Instant { *self.until.lock().unwrap_or_else(|e| e.into_inner()) }
    pub(super) fn left(&self) -> Duration { self.until().saturating_duration_since(Instant::now()) }
    pub(super) fn live(&self) -> bool { self.control().stopped() != Some(Stop::Killed) && !self.left().is_zero() }
    /// Whether the user pressed the talk keys since the last time it was asked.
    pub(super) fn take_talk(&self) -> bool { self.bell.talk.swap(false, Ordering::SeqCst) }
    pub(super) fn take_speech(&self) -> Vec<String> { std::mem::take(&mut self.view().speech) }

    pub(super) fn mark(&self) -> Mark { self.mark_of(&self.view()) }
    fn mark_of(&self, v: &View) -> Mark {
        if v.asking { Mark::Asking } else if v.held || self.control().paused() { Mark::Held } else if v.busy.is_some() { Mark::Acting } else { Mark::Ready }
    }

    /// What the chat shows of the user's task. Its acts are the ones there were when the model was last asked for the next
    /// step: Aether's own terminal may be on the screen the hands look at, and a row that changed there while an act runs
    /// would pass for what that act did. What another agent does with the hands is for that agent to tell.
    pub(super) fn progress(&self) -> Option<Progress> {
        let v = self.view();
        matches!(v.busy, Some(Busy::Task { .. })).then(|| Progress { state: self.mark_of(&v), paused: self.control().paused(), trail: v.told.clone() })
    }

    /// The tasks that did something and ended since the last time it was asked.
    #[cfg(test)]
    pub(super) fn take_over(&self) -> Vec<Over> { std::mem::take(&mut *super::lock(&self.over)) }

    pub(super) fn working(&self) -> bool { self.view().busy.is_some() }
    /// Whether what the user says now is for the desktop.
    pub(super) fn listens(&self) -> bool { self.direct.load(Ordering::SeqCst) || self.working() }
    /// The same while an agent that wants to come in keeps the hands busy: then only what was said before it counts.
    pub(super) fn listens_to_user(&self) -> bool { self.direct.load(Ordering::SeqCst) }
    /// The same, when the user talks to it: only then does the microphone stay open. Typing never opens it.
    pub(super) fn listens_aloud(&self) -> bool { self.listens() && self.aloud.load(Ordering::SeqCst) }
    /// Whether it has a model of its own that looks at the screen.
    pub(super) fn sees(&self) -> bool { self.brain.is_some() }
    /// Asked to open again: it stays as it is, or for the time the user says now. With a model that sees, everything the user
    /// says from here on is for the desktop.
    pub(super) fn open_again(&self, time: Option<Duration>) -> String {
        if let Some(time) = time { *self.until.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now() + time; }
        let left = self.left().as_secs().div_ceil(60);
        let open = if time.is_some() { format!("Listo: quedan {left} min.") } else { format!("Ya está abierto: quedan {left} min.") };
        if !self.sees() { return format!("{open} Es para los agentes conectados: no hay un modelo con visión listo para mí (/computer motor)."); }
        self.direct.store(true, Ordering::SeqCst);
        format!("{open} Lo que escribas o digas aquí es para el escritorio hasta que escribas /computer off.")
    }
    pub(super) fn installed(&self, name: &str) -> bool { self.body.installed(name) }

    pub(super) fn status(&self) -> String {
        let v = self.view();
        let left = self.left().as_secs();
        let state = match (&v.busy, v.asking, v.held || self.control().paused()) {
            (_, true, _) => "espera tu respuesta",
            (_, _, true) => "en pausa",
            (Some(_), ..) => "trabajando",
            (None, ..) => "listo",
        };
        let mut lines = vec![
            format!("Control   {state} · quedan {}:{:02}", left / 60, left % 60),
            format!("Modelo    {}", self.brain.as_ref().map_or_else(|| "ninguno con visión: solo agentes conectados".into(), |b| b.name())),
        ];
        match &v.busy {
            Some(Busy::Task { goal }) => lines.push(format!("Tarea     «{}»", super::short(goal, 120))),
            Some(Busy::Agent(name)) => lines.push(format!("Agente    {name}")),
            None => {}
        }
        if !v.first_line.is_empty() {
            let mut times = v.first_line.clone();
            times.sort_unstable();
            lines.push(format!("Reacción  {:.1} s de mediana en {} pasos", f64::from(times[times.len() / 2]) / 1000.0, times.len()));
        }
        if !v.last.is_empty() { lines.push(format!("Últimas   {}", v.last.iter().cloned().collect::<Vec<_>>().join("\n          "))); }
        lines.push(format!("Detener   Esc Esc · cerrar: /computer off o {}", super::STOP_KEY));
        lines.join("\n")
    }

    /// Lives until the session has to end, and says why when it was not the user.
    pub(super) fn keep(&self) -> Option<&'static str> {
        loop {
            if self.control().wait_killed(BEAT) { return if self.body.alive() { None } else { Some("El control del escritorio se cerró por un fallo.") }; }
            if !self.body.alive() { return Some("El control del escritorio se cerró por un fallo."); }
            if self.left().is_zero() { return Some("Terminó el tiempo del control del escritorio."); }
            let v = self.view();
            // Without a model of its own it was opened for other agents, which take their time.
            let long = self.direct.load(Ordering::SeqCst) || !self.sees();
            if v.busy.is_none() && v.used.elapsed() >= if long { IDLE } else { AFTER_TASK } {
                // The user of a single task already knows that it ended.
                return long.then_some("Cerré el control del escritorio: llevaba 10 minutos sin usarse.");
            }
        }
    }

    /// Nothing moves after this, not even an act half done.
    pub(super) fn close(&self) {
        self.control().stop(Stop::Killed);
        self.body.hud(&Hud::Hidden);
        self.body.end();
    }

    /// Stops what is being done and keeps the session open. Another agent that was let in is out, also while its model only
    /// thinks: its next call has to be allowed again. False when there was nothing to stop.
    pub(super) fn halt(&self) -> bool {
        let guest = self.has_guest();
        self.bell.stops.fetch_add(1, Ordering::SeqCst);
        if !self.working() {
            // Whoever is let in next does not wait for a «sigue» nobody would think of.
            self.resume();
            return guest;
        }
        self.control().stop(Stop::Halted);
        self.body.abandon();
        true
    }

    pub(super) fn stops(&self) -> u64 { self.bell.stops.load(Ordering::SeqCst) }
    /// Whether another agent may still use the desktop without asking.
    pub(super) fn has_guest(&self) -> bool { self.view().guest == Some(self.stops()) }
    /// Whether the question on screen is about letting another agent in.
    pub(super) fn entering(&self) -> bool { self.view().entering }

    pub(super) fn pause(&self) { self.control().pause(); self.body.abandon(); }
    pub(super) fn resume(&self) { self.control().resume(); }

    /// What the user said: a correction of what is being done, or the next thing to do.
    pub(super) fn hear(&self, words: &str, voice: bool) {
        self.aloud.store(voice, Ordering::SeqCst);
        let mut v = self.view();
        v.used = Instant::now();
        v.voice = voice;
        if v.busy.is_some() {
            // Whoever speaks to a paused agent wants it to go on. Under the lock of the view: a task that ends right now either
            // finds these words or is over, and then they begin another.
            self.resume();
            self.control().say(words);
            drop(v);
            self.body.abandon();
            return;
        }
        self.begin(&mut v, words);
        drop(v);
        let Some(me) = self.me.get().and_then(Weak::upgrade) else { return };
        let goal = words.to_owned();
        let spawned = std::thread::Builder::new().name("aether-desktop-task".into()).spawn(move || me.work(goal));
        if spawned.is_err() {
            self.view().busy = None;
            self.say("No pude empezar: no se pudo abrir el hilo de trabajo.");
        }
    }

    /// Under the lock of the view, so that words said right now are never lost between two tasks.
    fn begin(&self, v: &mut View, goal: &str) {
        self.control().begin();
        self.body.arm();
        v.busy = Some(Busy::Task { goal: goal.to_owned() });
        (v.trail, v.told, v.began) = (Trail::default(), Trail::default(), Instant::now());
    }

    fn work(&self, mut goal: String) {
        loop {
            let said = outcome(self.run(&goal));
            let next = {
                let mut v = self.view();
                let how = said.as_deref().map(|s| super::short(s, BEFORE_CHARS)).filter(|s| !s.is_empty()).unwrap_or_else(|| "done".into());
                v.before.push_back((super::short(&goal, BEFORE_CHARS), how));
                if v.before.len() > BEFORE { v.before.pop_front(); }
                (v.asking, v.held) = (false, false);
                v.used = Instant::now();
                if v.trail.acts > 0 {
                    let over = Over { trail: std::mem::take(&mut v.trail), took: v.began.elapsed() };
                    super::lock(&self.over).push(over);
                }
                let words = self.control().take_words();
                if words.is_empty() || self.control().stopped().is_some() { v.busy = None; None } else {
                    let words = words.join("\n");
                    self.begin(&mut v, &words);
                    Some(words)
                }
            };
            if let Some(text) = said { self.say(&text); }
            match next { Some(words) => goal = words, None => break }
        }
        if self.live() { self.body.hud(&Hud::Idle); }
    }

    fn run(&self, goal: &str) -> End {
        let on_event = |event: Event| self.note(&event);
        // «baja», «abre spotify»: no model is faster than none.
        let hint = if let Some(acts) = aether_desktop::instant::plan(goal, &|name| self.body.installed(name)) {
            match self.at_once(&acts, &on_event) { Ok(end) => return end, Err(hint) => hint }
        } else { "" };
        let Some(brain) = &self.brain else {
            return End::Failed("no hay un modelo con visión listo. Míralos con /computer motor.".into());
        };
        let mut context = self.previous_tasks();
        context.push_str(hint);
        driver::run_with_context(goal, &context, &**brain, self.desk(), self.control(), &on_event, &self.limits(TASK))
    }

    pub(super) fn limits(&self, time: Duration) -> Limits {
        // Not beyond the task: the end of the session, which the user can move, stops everything by itself (`keep`).
        Limits { until: Instant::now() + time, acts: ACTS, requests: REQUESTS, review: REVIEW, answer: ANSWER }
    }

    fn previous_tasks(&self) -> String {
        self.view().before.iter().map(|(asked, how)| format!("- «{asked}» -> {how}\n")).collect()
    }

    /// Return context for a visual fallback, never a second chance to bypass a refusal.
    fn at_once(&self, acts: &[Act<Point>], on_event: &dyn Fn(Event)) -> Result<End, &'static str> {
        const UNCERTAIN: &str = "A direct shortcut for this goal was attempted. Its effect is unconfirmed; it may already be visible.";
        let view = self.desk().look(&Look { monitor: None, region: None, max_width: 160, max_height: 100, quality: 30 }).map_err(|_| "")?.view;
        for act in acts {
            if !self.control().wait_free(HANDS_OFF) {
                return Ok(self.control().stopped().map_or_else(|| End::Limit("Tienes tú el ratón: no hice nada.".into()), End::Stopped));
            }
            let what = aether_desktop::grammar::describe(act);
            on_event(Event::Acting { what: what.clone() });
            let done = self.desk().act(act, view.layout, false).map_err(|_| UNCERTAIN)?;
            on_event(Event::Acted { what, window: done.window, status: done.status.clone(), ms: done.ms });
            match done.status {
                Status::Done => {}
                Status::Stopped => return Ok(End::Stopped(self.control().stopped().unwrap_or(Stop::Halted))),
                Status::Refused(why) => return Ok(End::Failed(why)),
                Status::Review(_) => return Err("The shortcut was not sent: user review is required."),
                Status::Failed(_) | Status::Human => return Err(UNCERTAIN),
            }
        }
        // The screen already shows it: nothing to say.
        Ok(End::Done(String::new()))
    }

    /// Keeps what an event changes: the bar of the chat, the last acts, the audit, and what the user must hear about.
    pub(super) fn note(&self, event: &Event) {
        let mut said = None;
        {
            let mut v = self.view();
            v.used = Instant::now();
            match event {
                Event::Thinking => {
                    (v.asking, v.held) = (false, false);
                    v.told = v.trail.clone();
                }
                Event::Acting { .. } => (v.asking, v.held) = (false, false),
                Event::Acted { what, window, status, .. } => {
                    let done = *status == Status::Done;
                    v.trail.add(what, window, done);
                    v.last.push_front(format!("{}{}", super::short(what, 60), if done { "" } else { " (no se hizo)" }));
                    v.last.truncate(LAST);
                    self.audit(what, window, status);
                }
                Event::Say(text) => said = Some(text.clone()),
                Event::Ask(text) => { v.asking = true; said = Some(text.clone()); }
                Event::Review(what) => { v.asking = true; said = Some(format!("{what} Confirma con Ctrl+Alt+Enter o escribe «sí»; Esc lo descarta.")); }
                Event::Reviewed { what, approved } => { v.asking = false; self.audit_review(what, *approved); }
                Event::Held => v.held = true,
                Event::Freed => v.held = false,
                Event::Timing { first_line_ms: Some(ms), .. } => v.first_line.push(*ms),
                Event::Timing { .. } => {}
            }
        }
        if let Some(text) = said { self.say(&text); }
    }

    pub(super) fn say(&self, text: &str) {
        let text = text.trim();
        if text.is_empty() { return; }
        { let mut v = self.view(); if v.voice { v.speech.push(text.to_owned()); } }
        (self.notify)(text);
    }

    /// The kind of act and the program it landed on, never a title, a text or what was typed.
    fn audit(&self, what: &str, window: &str, status: &Status) {
        let verb = what.split_whitespace().next().unwrap_or_default();
        let app = window.split(" · ").next().unwrap_or_default();
        let status = match status { Status::Done => "ok", Status::Review(_) => "pending", Status::Refused(_) => "refused", _ => "failed" };
        self.record(serde_json::json!({"act": super::short(verb, 20), "app": super::short(app, 60)}), false, status);
    }
    fn audit_review(&self, what: &str, approved: bool) {
        let verb = what.split_whitespace().next().unwrap_or_default();
        self.record(serde_json::json!({"review": super::short(verb, 20)}), approved, if approved { "ok" } else { "rejected" });
    }
    pub(super) fn audit_agent(&self, name: &str, approved: bool) {
        self.record(serde_json::json!({"agent": super::short(name, 60)}), approved, if approved { "ok" } else { "rejected" });
    }
    fn record(&self, payload: serde_json::Value, approved: bool, status: &str) {
        let Some(ledger) = &self.ledger else { return };
        let _ = ledger.send(AuditEntry {
            id: uuid::Uuid::new_v4().to_string(), timestamp: crate::collector::now_ms(), action_kind: super::AUDIT_ACT.into(),
            target_session: None, payload: payload.to_string(), approved_by_user: approved, execution_status: status.into(),
        });
    }

    /// Lends the hands to another agent for one call, or says who has them.
    pub(super) fn lend(&self, name: &str) -> Result<Lent<'_>, String> {
        let mut v = self.view();
        match &v.busy {
            Some(Busy::Task { .. }) => return Err("Aether is using the desktop for the user right now. Try again when it finishes.".into()),
            Some(Busy::Agent(other)) => return Err(format!("{other} is using the desktop right now.")),
            None => {}
        }
        v.busy = Some(Busy::Agent(name.to_owned()));
        v.used = Instant::now();
        v.voice = false;
        Ok(Lent(self))
    }

    /// Asks whether another agent may come in. It may until the next stop of the user, whatever that one stops.
    pub(super) fn admit(&self, question: &str, limit: Duration) -> bool {
        let stops = self.stops();
        self.view().entering = true;
        let allowed = self.ask(question, limit) && self.stops() == stops;
        let mut v = self.view();
        v.entering = false;
        if allowed { v.guest = Some(stops); }
        allowed
    }

    /// Asks the user with the keys of the session. No answer is a no.
    pub(super) fn ask(&self, question: &str, limit: Duration) -> bool {
        self.view().asking = true;
        self.body.hud(&Hud::Review(question.to_owned()));
        self.say(&format!("¿{question}? Confirma con Ctrl+Alt+Enter o escribe «sí»; Esc lo descarta."));
        let decision = self.control().review(limit);
        self.view().asking = false;
        if self.live() { self.body.hud(&Hud::Idle); }
        decision == Decision::Approved
    }

    /// After a stop, for an agent that starts again with the user's permission.
    pub(super) fn rearm(&self) { self.control().begin(); self.body.arm(); }
}

/// The hands while another agent has them.
pub(super) struct Lent<'a>(&'a Session);
impl Drop for Lent<'_> {
    fn drop(&mut self) {
        let mut v = self.0.view();
        v.busy = None;
        v.used = Instant::now();
        drop(v);
        if self.0.live() { self.0.body.hud(&Hud::Idle); }
    }
}

/// What the user reads when a task ends.
fn outcome(end: End) -> Option<String> {
    match end {
        End::Done(text) | End::Limit(text) => Some(text),
        End::Failed(why) => Some(format!("No pude: {why}")),
        End::Stopped(Stop::Halted) => Some("Detenido.".into()),
        // Closing the session says it.
        End::Stopped(Stop::Killed) => None,
        End::Trouble(Trouble { message, .. }) => Some(format!("Me detuve: el modelo falló. {message}")),
    }
}
