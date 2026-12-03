//! One operator-approved local visual test at a time. The worker owns all input; spectators only read snapshots.

mod document;
mod engine;
mod headed;
mod pty;
#[cfg(test)]
mod tests;
pub(crate) mod web;

use crate::persistence::{LiveStepOutcome, Memory};
use engine::Outcome;
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write as _,
    sync::{Arc, Mutex, MutexGuard},
    thread,
};

const MAX_STEPS: usize = 20;
const MAX_LABEL: usize = 100;
const MAX_VALUE: usize = 256;
const MAX_URL: usize = 512;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Target {
    Tui,
    Web,
    Browser,
    Document,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Expect,
    Press,
    HtmlContains,
    Goto,
    Click,
    Fill,
    ExpectText,
    Screenshot,
    Interact,
    Review,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Expect => "expect",
            Self::Press => "press",
            Self::HtmlContains => "html_contains",
            Self::Goto => "goto",
            Self::Click => "click",
            Self::Fill => "fill",
            Self::ExpectText => "expect_text",
            Self::Screenshot => "screenshot",
            Self::Interact => "interact",
            Self::Review => "review",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    label: String,
    action: Action,
    value: String,
    #[serde(
        default,
        deserialize_with = "present_url",
        skip_serializing_if = "Option::is_none"
    )]
    selector: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    target: Target,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    objective: Option<String>,
    #[serde(
        default,
        deserialize_with = "present_url",
        skip_serializing_if = "Option::is_none"
    )]
    path: Option<String>,
    // Only the proposal can create this capability. Neither model JSON nor SQLite can restore it.
    #[serde(skip)]
    document: Option<document::Binding>,
    #[serde(
        default,
        deserialize_with = "present_url",
        skip_serializing_if = "Option::is_none"
    )]
    url: Option<String>,
    steps: Vec<Step>,
}

fn present_url<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    String::deserialize(de).map(Some)
}

fn safe_char(c: char) -> bool {
    !c.is_control()
        && !matches!(
            c,
            '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
        )
}

fn valid_text(value: &str, max_bytes: usize) -> bool {
    value.len() <= max_bytes && !value.trim().is_empty() && value.chars().all(safe_char)
}

impl Plan {
    pub(crate) fn bind_document(&mut self, roots: &[String]) -> Result<(), String> {
        self.validate()?;
        if let Some(path) = &self.path {
            self.document = Some(document::bind(path, roots)?);
        }
        Ok(())
    }

    pub(crate) fn recheck_document(&self, roots: &[String]) -> Result<(), String> {
        if matches!(self.target, Target::Document) {
            self.document
                .as_ref()
                .ok_or("Vuelve a proponer el documento para esta sesión.")?
                .revalidate(roots)?;
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.objective.as_ref().is_some_and(|s| !valid_text(s, 256)) {
            return Err("El objetivo debe tener entre 1 y 256 bytes de texto visible.".into());
        }
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return Err(format!("A live test needs 1–{MAX_STEPS} steps."));
        }
        if self.path.is_some() != matches!(self.target, Target::Document) {
            return Err("Solo el objetivo document admite y requiere una ruta.".into());
        }
        match self.target {
            Target::Document => {
                if self.url.is_some() || !valid_text(self.path.as_deref().unwrap_or_default(), 1000)
                {
                    return Err("Usa una ruta de documento local completa, sin URL.".into());
                }
            }
            Target::Tui if self.url.is_some() => {
                return Err("A TUI test cannot specify a URL.".into())
            }
            Target::Web | Target::Browser => {
                let url = self
                    .url
                    .as_deref()
                    .filter(|url| valid_text(url, MAX_URL))
                    .ok_or("A web test needs a valid local URL.")?;
                if matches!(self.target, Target::Browser) {
                    headed::validate_goto(url, url)?;
                } else {
                    web::validate_url(url)?;
                }
            }
            Target::Tui => {}
        }
        for (index, step) in self.steps.iter().enumerate() {
            let n = index + 1;
            if !valid_text(&step.label, MAX_LABEL) || !valid_text(&step.value, MAX_VALUE) {
                return Err(format!("Live test step {n} needs a label and value within the text limits, with no control characters."));
            }
            if step.selector.is_some() != matches!(step.action, Action::Fill)
                || step
                    .selector
                    .as_ref()
                    .is_some_and(|s| !valid_text(s, MAX_VALUE))
            {
                return Err(format!(
                    "El paso {n} solo admite selector (obligatorio) para fill."
                ));
            }
            match (self.target, step.action) {
                (Target::Browser, Action::Goto) => {
                    headed::validate_goto(self.url.as_deref().unwrap_or_default(), &step.value)?
                }
                (Target::Browser, Action::Click | Action::Fill | Action::ExpectText) => {}
                (Target::Document, Action::Review) if step.value == "local" => {}
                (Target::Browser, Action::Screenshot) if step.value == "local" => {}
                (Target::Browser, Action::Interact)
                    if step
                        .value
                        .parse::<u8>()
                        .is_ok_and(|s| (1..=60).contains(&s) && s.to_string() == step.value) => {}
                (Target::Tui, Action::Expect) | (Target::Web, Action::HtmlContains) => {}
                (Target::Tui, Action::Press) if pty::key(&step.value).is_some() => {}
                (Target::Tui, Action::Press) => {
                    return Err(format!("Live test step {n} uses an unsupported key."));
                }
                _ => {
                    return Err(format!(
                        "Live test step {n} uses an action unsupported by the target."
                    ))
                }
            }
        }
        Ok(())
    }

    pub(crate) fn description(&self) -> String {
        let mut text = match self.target {
            Target::Tui => "Isolated Aether TUI (tui)".into(),
            Target::Browser => format!(
                "Navegador visible (Playwright): abrir {}",
                self.url.as_deref().unwrap_or_default()
            ),
            Target::Document => format!(
                "Documento local (solo lectura): {} · /live open lo abre en su aplicación",
                self.path.as_deref().unwrap_or_default()
            ),
            Target::Web => format!(
                "Local web (web): {}",
                self.url.as_deref().unwrap_or_default()
            ),
        };
        if let Some(objective) = &self.objective {
            let _ = write!(text, "\nObjetivo: {objective}");
        }
        for (index, step) in self.steps.iter().enumerate() {
            let _ = write!(
                text,
                "\n{}. {:?} — {} {:?}",
                index + 1,
                step.label,
                step.action.name(),
                step.value
            );
            if let Some(selector) = &step.selector {
                let _ = write!(text, " · selector {selector:?}");
            }
        }
        text
    }
}

#[derive(Clone)]
pub(crate) struct Snapshot {
    /// Bounded metadata for status clients. Does not contain the URL, assertion values, or PTY output.
    pub summary: String,
    pub screen: String,
    pub url: Option<String>,
}

struct Run {
    plan: Plan,
    states: Vec<Outcome>,
    id: i64,
    owner: std::sync::Weak<Memory>,
    notes: Vec<String>,
    journal_error: bool,
    running: bool,
    screen: Option<Arc<pty::Screen>>,
}

impl Run {
    fn new(plan: Plan) -> Self {
        Self {
            states: vec![Outcome::Pending; plan.steps.len()],
            id: 0,
            owner: Default::default(),
            notes: Vec::new(),
            journal_error: false,
            running: true,
            screen: matches!(plan.target, Target::Tui).then(|| Arc::new(pty::Screen::new())),
            plan,
        }
    }

    fn summary(&self) -> String {
        let mut text = format!(
            "{}\n",
            match self.plan.target {
                Target::Tui => "Isolated Aether TUI",
                Target::Web => "Local web",
                Target::Browser => "Navegador visible",
                Target::Document => "Documento local · /live open",
            }
        );
        if self.running {
            let current = self
                .states
                .iter()
                .position(|state| matches!(state, Outcome::Pending | Outcome::Running))
                .map_or(self.states.len(), |i| i + 1);
            let _ = write!(text, "Current: {current}/{}", self.states.len());
        } else {
            let _ = write!(
                text,
                "Finished: {} passed, {} keys sent, {} failed",
                self.states
                    .iter()
                    .filter(|state| matches!(state, Outcome::Passed | Outcome::Captured(_)))
                    .count(),
                self.states
                    .iter()
                    .filter(|state| **state == Outcome::KeySent)
                    .count(),
                self.states
                    .iter()
                    .filter(|state| matches!(state, Outcome::Failed(_)))
                    .count(),
            );
        }
        if self.id > 0 {
            let _ = write!(text, " · #{}", self.id);
        }
        if self.journal_error {
            text.push_str("\nAviso: no se pudo guardar toda la bitácora.");
        }
        for note in self.notes.iter().rev() {
            let _ = write!(text, "\n{note}");
        }
        for (index, (step, state)) in self.plan.steps.iter().zip(&self.states).enumerate() {
            let _ = write!(
                text,
                "\n{}. [{state}] {} — {}",
                index + 1,
                step.label,
                step.action.name()
            );
        }
        text
    }
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);
static NOTES_CHANGED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn note_version() -> u64 {
    NOTES_CHANGED.load(std::sync::atomic::Ordering::Acquire)
}

fn slot() -> MutexGuard<'static, Option<Run>> {
    RUN.lock().unwrap_or_else(|locked| locked.into_inner())
}

pub(crate) fn current_id() -> Option<i64> {
    slot().as_ref().map(|run| run.id)
}

/// Freeze the exact current preview when the operator types /live open; never restore an opener from history.
pub(crate) fn preview_opener() -> Option<impl FnOnce(Vec<String>) -> Result<String, String>> {
    let (binding, url) = {
        let guard = slot();
        let run = guard.as_ref()?;
        (
            run.plan.document.clone(),
            run.plan
                .url
                .clone()
                .filter(|_| matches!(run.plan.target, Target::Web)),
        )
    };
    if binding.is_none() && url.is_none() {
        return None;
    }
    Some(move |roots: Vec<String>| {
        if let Some(binding) = binding {
            binding.open(&roots)?;
            Ok("Apertura del documento solicitada a la aplicación predeterminada.".into())
        } else {
            web::open(url.as_deref().ok_or("Sin vista web aprobada.")?)?;
            Ok("Apertura de la página local solicitada al navegador.".into())
        }
    })
}

/// Caller has already resolved an exact run; never redirect its note to a replacement run.
pub(crate) fn record_note(memory: &Memory, id: i64, text: &str) -> Result<String, String> {
    let note = memory.live_run_note(id, text)?;
    NOTES_CHANGED.fetch_add(1, std::sync::atomic::Ordering::Release);
    let step = note
        .step
        .map_or(String::new(), |i| format!(" · paso {}", i + 1));
    let line = format!("Nota{step}: {}", note.text);
    if let Some(run) = slot()
        .as_mut()
        .filter(|r| r.id == id && std::ptr::eq(r.owner.as_ptr(), memory))
    {
        run.notes.push(line);
    }
    Ok(format!("Nota guardada en la prueba #{id}{step}."))
}

// The live view uses only the in-memory frame; chat reads the durable journal.

pub(crate) fn snapshot() -> Option<Snapshot> {
    let (summary, screen, url) = {
        let slot = slot();
        let run = slot.as_ref()?;
        (
            run.summary(),
            run.screen.clone(),
            run.plan
                .url
                .clone()
                .filter(|_| matches!(run.plan.target, Target::Web)),
        )
    };
    Some(Snapshot {
        summary,
        screen: screen.map_or_else(String::new, |s| s.text()),
        url,
    })
}

pub(crate) fn start(plan: Plan, memory: Arc<Memory>) -> Result<(), String> {
    static START: Mutex<()> = Mutex::new(());
    plan.validate()?;
    // Serialize starters, never hold the spectator's lock across SQLite or target I/O.
    let _start = START.lock().unwrap_or_else(|e| e.into_inner());
    if slot().as_ref().is_some_and(|run| run.running) {
        return Err("A live test is already running.".into());
    }
    let target = match plan.target {
        Target::Tui => "tui",
        Target::Web => "web",
        Target::Browser => "browser",
        Target::Document => plan.path.as_deref().ok_or("Falta la ruta aprobada.")?,
    };
    let labels = plan
        .steps
        .iter()
        .map(|s| (s.label.as_str(), s.action.name()))
        .collect::<Vec<_>>();
    let id = memory.live_run_start(
        plan.objective.as_deref().unwrap_or(&plan.steps[0].label),
        target,
        &labels,
    )?;
    let mut run = Run::new(plan.clone());
    run.id = id;
    run.owner = Arc::downgrade(&memory);
    let worker_memory = memory.clone();
    let screen = run.screen.clone();
    let previous = slot().replace(run);
    let spawned = thread::Builder::new()
        .name("aether-live-test".into())
        .spawn(move || {
            // A setup or adapter crash must not leave the process-wide run slot permanently busy.
            let db = worker_memory.clone();
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                execute(plan, screen, &db, id)
            }));
            let finish_failed = worker_memory.live_run_finish(id).is_err();
            let mut slot = self::slot();
            if let Some(run) = slot.as_mut() {
                for state in &mut run.states {
                    if matches!(state, Outcome::Pending | Outcome::Running) {
                        *state = Outcome::Failed("test worker stopped unexpectedly".into());
                    }
                }
                run.running = false;
                run.journal_error |= finish_failed;
            }
        });
    if spawned.is_err() {
        *slot() = previous;
        memory.live_run_finish(id)?;
        return Err("Could not start the live test worker.".into());
    }
    Ok(())
}

fn execute(plan: Plan, screen: Option<Arc<pty::Screen>>, memory: &Memory, id: i64) {
    let mut tui = screen.map(|screen| pty::Target::open(screen).and_then(pty::Target::ready));
    let url = plan.url.as_deref();
    let mut browser = matches!(plan.target, Target::Browser).then(|| {
        let data = memory
            .live_data_dir()
            .ok_or("No se encontró la carpeta local de Aether. Ofrece el modo HTTP básico.")?;
        headed::Browser::open(url.unwrap_or_default(), &data)
    });

    let storage_ok = std::cell::Cell::new(true);
    engine::run(
        &plan.steps,
        |step| {
            if !storage_ok.get() {
                return Outcome::Failed(
                    "La bitácora no está disponible; acción no ejecutada.".into(),
                );
            }
            let outcome = match step.action {
                Action::Goto
                | Action::Click
                | Action::Fill
                | Action::ExpectText
                | Action::Screenshot
                | Action::Interact => match browser.as_mut() {
                    Some(Ok(b)) => b
                        .step(step.action.name(), &step.value, step.selector.as_deref())
                        .map(|()| {
                            if matches!(step.action, Action::Screenshot) {
                                if let Some(name) = b.last_capture_name() {
                                    return Outcome::Captured(name.into());
                                }
                            }
                            Outcome::Passed
                        }),
                    Some(Err(why)) => Err(why.clone()),
                    None => Err("Navegador no disponible.".into()),
                },
                // Proposal and written approval validated the bound file; this step never opens or parses it.
                Action::Review => Ok(Outcome::Passed),
                Action::HtmlContains => {
                    web::check_text(url.unwrap_or_default(), &step.value).map(|()| Outcome::Passed)
                }
                Action::Expect | Action::Press => match &mut tui {
                    Some(Ok(tui)) => match step.action {
                        Action::Expect => tui.expect(&step.value).map(|()| Outcome::Passed),
                        Action::Press => tui.press(&step.value).map(|()| Outcome::KeySent),
                        _ => unreachable!(),
                    }
                    .map_err(str::to_owned),
                    Some(Err(reason)) => Err((*reason).to_owned()),
                    None => Err("isolated TUI unavailable".into()),
                },
            };
            outcome.unwrap_or_else(|reason| {
                // Adapters supply diagnostic reasons, not response or screen content.
                let bounded = reason.chars().filter(|&c| safe_char(c)).take(256).collect();
                Outcome::Failed(bounded)
            })
        },
        |index, state| {
            let outcome = match &state {
                Outcome::Running => LiveStepOutcome::Running,
                Outcome::Passed => LiveStepOutcome::Passed,
                Outcome::Captured(name) => LiveStepOutcome::Captured(name),
                Outcome::KeySent => LiveStepOutcome::KeySent,
                Outcome::Failed(reason) => LiveStepOutcome::Failed(reason),
                Outcome::Pending => return,
            };
            let failed = memory.live_run_step(id, index, outcome).is_err();
            if failed {
                storage_ok.set(false);
            }
            let mut slot = slot();
            if let Some(run) = slot.as_mut() {
                run.states[index] = state;
                run.journal_error |= failed;
            }
        },
    );
    // Dropping the target tears down the PTY and child before the run may be replaced.
}

/// How far the live run has got (bandeja-riel-orbita S13): the steps it finished of all of them. «Riel · Órbita» shows it
/// as a row of the rail and a lit stretch of the orbit while the run goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    pub done: usize,
    pub total: usize,
}

impl Progress {
    /// The progress of a run whose steps are at `states`: `None` once it stopped running, or with no step.
    fn of(states: &[Outcome], running: bool) -> Option<Self> {
        let done = states.iter().filter(|state| !matches!(state, Outcome::Pending | Outcome::Running)).count();
        (running && !states.is_empty()).then_some(Self { done, total: states.len() })
    }
}

/// The progress of the run in course, `None` with none running. One short lock, no I/O.
pub(crate) fn progress() -> Option<Progress> {
    slot().as_ref().and_then(|run| Progress::of(&run.states, run.running))
}
