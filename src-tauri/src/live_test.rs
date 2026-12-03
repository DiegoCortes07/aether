//! One operator-approved local visual test at a time. The worker owns all input; spectators only read snapshots.

mod engine;
mod pty;
#[cfg(test)]
mod tests;
pub(crate) mod web;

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
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Expect,
    Press,
    HtmlContains,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Expect => "expect",
            Self::Press => "press",
            Self::HtmlContains => "html_contains",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    label: String,
    action: Action,
    value: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    target: Target,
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
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return Err(format!("A live test needs 1–{MAX_STEPS} steps."));
        }
        match self.target {
            Target::Tui if self.url.is_some() => {
                return Err("A TUI test cannot specify a URL.".into())
            }
            Target::Web => {
                let url = self
                    .url
                    .as_deref()
                    .filter(|url| valid_text(url, MAX_URL))
                    .ok_or("A web test needs a valid local URL.")?;
                web::validate_url(url)?;
            }
            Target::Tui => {}
        }
        for (index, step) in self.steps.iter().enumerate() {
            let n = index + 1;
            if !valid_text(&step.label, MAX_LABEL) || !valid_text(&step.value, MAX_VALUE) {
                return Err(format!("Live test step {n} needs a label and value within the text limits, with no control characters."));
            }
            match (self.target, step.action) {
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
            Target::Web => format!(
                "Local web (web): {}",
                self.url.as_deref().unwrap_or_default()
            ),
        };
        for (index, step) in self.steps.iter().enumerate() {
            let _ = write!(
                text,
                "\n{}. {:?} — {} {:?}",
                index + 1,
                step.label,
                step.action.name(),
                step.value
            );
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
    running: bool,
    screen: Option<Arc<pty::Screen>>,
}

impl Run {
    fn new(plan: Plan) -> Self {
        Self {
            states: vec![Outcome::Pending; plan.steps.len()],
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
                    .filter(|state| **state == Outcome::Passed)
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

fn slot() -> MutexGuard<'static, Option<Run>> {
    RUN.lock().unwrap_or_else(|locked| locked.into_inner())
}

/// Metadata-only status; chat never reads or copies the terminal buffer.
pub(crate) fn status_summary() -> Option<String> {
    slot().as_ref().map(Run::summary)
}

pub(crate) fn snapshot() -> Option<Snapshot> {
    let (summary, screen, url) = {
        let slot = slot();
        let run = slot.as_ref()?;
        (run.summary(), run.screen.clone(), run.plan.url.clone())
    };
    Some(Snapshot {
        summary,
        screen: screen.map_or_else(String::new, |s| s.text()),
        url,
    })
}

pub(crate) fn start(plan: Plan) -> Result<(), String> {
    plan.validate()?;
    let mut slot = slot();
    if slot.as_ref().is_some_and(|run| run.running) {
        return Err("A live test is already running.".into());
    }
    let run = Run::new(plan.clone());
    let screen = run.screen.clone();
    let previous = slot.replace(run);
    let spawned = thread::Builder::new()
        .name("aether-live-test".into())
        .spawn(move || {
            // A setup or adapter crash must not leave the process-wide run slot permanently busy.
            let _ = std::panic::catch_unwind(move || execute(plan, screen));
            let mut slot = self::slot();
            if let Some(run) = slot.as_mut() {
                for state in &mut run.states {
                    if matches!(state, Outcome::Pending | Outcome::Running) {
                        *state = Outcome::Failed("test worker stopped unexpectedly".into());
                    }
                }
                run.running = false;
            }
        });
    if spawned.is_err() {
        *slot = previous;
        return Err("Could not start the live test worker.".into());
    }
    Ok(())
}

fn execute(plan: Plan, screen: Option<Arc<pty::Screen>>) {
    let mut tui = screen.map(|screen| pty::Target::open(screen).and_then(pty::Target::ready));
    let url = plan.url.as_deref();

    engine::run(
        &plan.steps,
        |step| {
            let outcome = match step.action {
                Action::HtmlContains => {
                    web::check_text(url.unwrap_or_default(), &step.value).map(|()| Outcome::Passed)
                }
                Action::Expect | Action::Press => match &mut tui {
                    Some(Ok(tui)) => match step.action {
                        Action::Expect => tui.expect(&step.value).map(|()| Outcome::Passed),
                        Action::Press => tui.press(&step.value).map(|()| Outcome::KeySent),
                        Action::HtmlContains => unreachable!(),
                    }
                    .map_err(str::to_owned),
                    Some(Err(reason)) => Err((*reason).to_owned()),
                    None => Err("isolated TUI unavailable".into()),
                },
            };
            outcome.unwrap_or_else(|reason| {
                // Adapters supply diagnostic reasons, not response or screen content.
                let bounded = reason.chars().filter(|&c| safe_char(c)).take(100).collect();
                Outcome::Failed(bounded)
            })
        },
        |index, state| {
            let mut slot = slot();
            if let Some(run) = slot.as_mut() {
                run.states[index] = state;
            }
        },
    );
    // Dropping the target tears down the PTY and child before the run may be replaced.
}
