//! Local chat observations only. Never route a display update through the model or its tool results.
use super::{console_queue, Aether, ConsoleEvent, ConsoleMessage, AetherEvent};
use crate::assistant::clean;
use std::path::Path;

#[derive(PartialEq, Eq)]
pub(crate) enum Phase { Running, Watching(String), Prompt(String), Failed, Done }

pub(crate) struct Update {
    pub project: String,
    pub title: String,
    pub detail: String,
    pub phase: Phase,
}

pub(super) struct Feed {
    console: Option<console_queue::Sender>,
    project: String,
}

impl Aether {
    pub(super) fn merge_feed(&self, repo: &Path) -> Feed {
        Feed { console: self.console_events.lock().unwrap().clone(), project: repo.to_string_lossy().into_owned() }
    }

    // A tool-launched resolver is a mission, not the typed /resolve integrator. Observe its actual
    // settlement; successful launch is not evidence that files were resolved or a merge succeeded.
    pub(crate) fn resolution_end(&self, id: &str) -> Option<(String, bool)> {
        let missions = self.missions.lock().unwrap();
        let Some(m) = missions.iter().find(|m| m.request.id == id) else {
            return Some(("La misión de resolución ya no está disponible.".into(), true));
        };
        let why = m.settled.as_ref()?;
        Some((format!("Resolución «{}»: {}. Revisa la rama antes de integrar.", m.request.plan.slug, clean(why, 180)), m.failed.is_some()))
    }
}

impl Feed {
    pub(super) fn send(&self, title: &str, detail: &str, phase: Phase) {
        if let Some(tx) = &self.console {
            let _ = tx.send(ConsoleMessage::Merge(Update {
                project: self.project.clone(), title: clean(title, 100), detail: clean(detail, 320), phase,
            }));
        }
    }

    pub(super) fn finish<T>(&self, result: &Result<T, String>) {
        match result {
            Ok(_) => self.send("", "", Phase::Done),
            Err(why) => self.send("Requiere atención", why, Phase::Failed),
        }
    }

    // The TUI replaces its plain receiver. A background result must reach that console without
    // completing an unrelated streaming answer or clearing its pending approval.
    pub(super) fn summary(&self, text: &str) -> bool {
        self.console.as_ref().is_some_and(|tx| tx.send(ConsoleMessage::Event(ConsoleEvent {
            event: AetherEvent::IntegratorResult { text: text.to_owned() },
            emitted_at: std::time::Instant::now(), argument: None, call: None, duration_ms: None,
        })).is_ok())
    }
}
