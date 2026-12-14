//! Cached, read-only view of the global verification coordinator.
//!
//! Sampling and activity persistence live on one process-wide worker. Rendering only clones
//! the latest snapshot and never touches the filesystem or coordinator locks.

use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, OnceLock, RwLock,
};
use std::time::Duration;

const SAMPLE_EVERY: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct Snapshot {
    pub profile: Option<String>,
    pub capacity: Option<u64>,
    pub jobs: Option<u64>,
    pub cpu: Option<u64>,
    pub available_mb: Option<u64>,
    pub disk_free_mb: Option<u64>,
    pub active: bool,
    pub queue: Vec<QueueItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct QueueItem {
    pub agent: String,
    pub kind: String,
    pub state: String,
    pub wait_ms: Option<u64>,
}

impl Snapshot {
    pub(in crate::tui) fn parse(value: Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::default();
        };
        let number = |name: &str| object.get(name).and_then(Value::as_u64);
        let profile = object
            .get("profile")
            .and_then(Value::as_str)
            .map(safe_profile);
        let queue = object
            .get("queue")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let object = row.as_object()?;
                let agent = object
                    .get("agent")
                    .and_then(Value::as_str)
                    .and_then(safe_agent)?;
                let kind = match object.get("kind").and_then(Value::as_str) {
                    Some("heavy") => "pesada",
                    Some("light") => "ligera",
                    _ => "trabajo",
                }
                .to_owned();
                let state = match object.get("state").and_then(Value::as_str) {
                    Some("running") => "ejecutando",
                    Some("waiting") => "en espera",
                    _ => "estado no disponible",
                }
                .to_owned();
                Some(QueueItem {
                    agent,
                    kind,
                    state,
                    wait_ms: object.get("waitMs").and_then(Value::as_u64),
                })
            })
            .collect::<Vec<_>>();
        Self {
            profile,
            capacity: number("capacity"),
            jobs: Some(queue.iter().filter(|job| job.state == "ejecutando").count() as u64),
            cpu: number("cpu"),
            available_mb: object.get("availableMb").and_then(Value::as_u64),
            disk_free_mb: object.get("diskFreeMb").and_then(Value::as_u64),
            // "active" on the wire is recent user input, not queue visibility.
            active: !queue.is_empty(),
            queue,
        }
    }
}

fn safe_profile(text: &str) -> String {
    match text {
        "Silencioso" | "Equilibrado" | "Rendimiento" | "Nocturno" | "Personalizado" => {
            text.to_owned()
        }
        _ => "Personalizado".to_owned(),
    }
}

fn safe_agent(text: &str) -> Option<String> {
    // Names are labels only: never let a path or credential-shaped field reach the terminal.
    if text.chars().any(|c| matches!(c, '/' | '\\' | ':')) || text.len() > 48 {
        return None;
    }
    let lowercase = text.to_ascii_lowercase();
    if ["sk-", "token", "secret", "password", "bearer", "api_key"]
        .iter()
        .any(|marker| lowercase.contains(marker))
    {
        return None;
    }
    let clean: String = text
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(16)
        .collect();
    (!clean.is_empty()).then_some(clean)
}

struct Worker {
    latest: RwLock<Arc<Snapshot>>,
    activity_pending: AtomicBool,
    changed: AtomicBool,
}

static WORKER: OnceLock<Arc<Worker>> = OnceLock::new();

// Clicks and selection must use the same geometry as the last drawn frame,
// even when the sampler finishes between a draw and a mouse event.
thread_local! {
    static FRAME: std::cell::RefCell<Arc<Snapshot>> = Default::default();
}

/// Only a live interactive session may observe the machine's queue.
pub(super) fn start() {
    WORKER.get_or_init(|| {
        let worker = Arc::new(Worker {
            latest: RwLock::default(),
            activity_pending: AtomicBool::new(false),
            changed: AtomicBool::new(false),
        });
        let sampler = Arc::clone(&worker);
        let _ = std::thread::Builder::new()
            .name("aether-coordinator-view".into())
            .spawn(move || loop {
                let sample = aether_worktrees::semaphore::coordinator::snapshot()
                    .map(Snapshot::parse)
                    .unwrap_or_default();
                if let Ok(mut cached) = sampler.latest.write() {
                    if (cached.active || sample.active) && **cached != sample {
                        *cached = Arc::new(sample);
                        sampler.changed.store(true, Ordering::Release);
                    }
                }
                if sampler.activity_pending.swap(false, Ordering::AcqRel) {
                    aether_worktrees::semaphore::coordinator::mark_activity();
                }
                std::thread::sleep(SAMPLE_EVERY);
            });
        worker
    });
}

pub(super) fn changed() -> bool {
    WORKER
        .get()
        .is_some_and(|worker| worker.changed.load(Ordering::Acquire))
}

pub(super) fn begin_frame() {
    if let Some(worker) = WORKER.get() {
        if worker.changed.swap(false, Ordering::AcqRel) {
            if let Ok(snapshot) = worker.latest.read() {
                FRAME.set(Arc::clone(&snapshot));
            }
        }
    }
}

pub(super) fn latest() -> Arc<Snapshot> {
    FRAME.with_borrow(Arc::clone)
}

/// Signal actual keyboard, paste, or deliberate pointer input without doing I/O on the TUI thread.
pub(in crate::tui) fn user_activity() {
    if let Some(worker) = WORKER.get() {
        worker.activity_pending.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_frames_and_synthetic_input_never_start_a_host_sampler() {
        user_activity();
        begin_frame();
        assert_eq!(*latest(), Snapshot::default());
        assert!(WORKER.get().is_none());
    }

    #[test]
    fn a_visible_queue_reserves_chat_rows_only_in_the_classic_right_column() {
        use crate::tui::{
            chat_pane,
            layout::{self, Screen},
        };
        use ratatui::layout::Rect;
        let area = Rect::new(0, 0, 120, 40);
        let Screen::Panels(p) = layout::layout_for(area, false) else {
            panic!("classic layout")
        };
        let attached = layout::attached(area, 1, false).unwrap().panels();
        let current = Snapshot::parse(serde_json::json!({"queue":[
            {"agent":"alpha", "kind":"light", "state":"waiting"}
        ]}));
        let previous = FRAME.replace(Arc::new(current));
        let chat = chat_pane(&p);
        assert_eq!(chat.y, p.aether.y + 6);
        assert_eq!(chat.bottom(), p.aether.bottom());
        assert_eq!(chat_pane(&attached), attached.aether);
        FRAME.set(previous);
        assert_eq!(chat_pane(&p), p.aether);
    }
}
