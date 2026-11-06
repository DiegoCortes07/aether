//! The impartial verifier: when a root session finishes a turn in a project the user enabled, it gets a verdict with a
//! receipt, without launching agents or worktrees. This module is the first stage: noticing the end of a turn and fixing
//! the baseline of the work tree at the start of it. Nothing here runs git for a project that is not enabled.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crate::model::AgentEvent;

pub mod allowlist;
pub mod baseline;
pub mod config;
pub mod exec;
pub mod git;
pub mod integrity;
pub mod runtime;
pub mod scheduler;
pub mod snapshot;
pub mod trigger;
pub mod worker;

pub use baseline::{Baseline, Entry};
pub use git::{GitOutput, GitReader, SystemGit};
pub use trigger::{Fire, Request, Trigger, DEBOUNCE_MS};

/// Sessions whose baseline is kept; the oldest goes first.
pub const MAX_BASELINES: usize = 64;
/// Baseline requests waiting for the worker; a burst beyond this is dropped, never waited for.
pub const QUEUE: usize = 8;

/// Whether a project (as the events name it) has a check the user confirmed. Nothing is verified without it.
pub type Enabled = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// A lock that survives a panic of whoever held it: these locks sit on the path of every event of every harness, and
/// each guarded value is left consistent (the panics that can happen run before anything is changed).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) }

/// The most recent baselines, by session; the oldest goes first.
#[derive(Default)]
struct Baselines {
    by_session: HashMap<String, (u64, Baseline)>,
    seq: u64,
}

impl Baselines {
    fn put(&mut self, session_id: String, baseline: Baseline) {
        self.seq += 1;
        if !self.by_session.contains_key(&session_id) && self.by_session.len() >= MAX_BASELINES {
            if let Some(oldest) = self.by_session.iter().min_by_key(|(_, (seq, _))| *seq).map(|(k, _)| k.clone()) {
                self.by_session.remove(&oldest);
            }
        }
        self.by_session.insert(session_id, (self.seq, baseline));
    }
}

pub struct Verify {
    trigger: Mutex<Trigger>,
    baselines: Arc<Mutex<Baselines>>,
    queue: Mutex<Option<SyncSender<Request>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    /// Set by `stop`: the capture in progress gives up and the requests still queued are dropped.
    stopped: Arc<AtomicBool>,
}

impl Verify {
    pub fn new(enabled: Enabled, git: Arc<dyn GitReader>) -> Verify {
        let baselines = Arc::new(Mutex::new(Baselines::default()));
        let (tx, rx) = sync_channel::<Request>(QUEUE);
        let store = baselines.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let worker = std::thread::spawn(move || {
            // Ends when the sender is dropped by `stop`. A panic in the reader costs that one baseline, not the worker.
            while let Ok(request) = rx.recv() {
                if flag.load(Ordering::SeqCst) {
                    continue; // stopping: drain the queue without running it
                }
                let dir = PathBuf::from(&request.project);
                let captured = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| baseline::capture(&*git, &dir, &flag)));
                if let Ok(baseline) = captured {
                    lock(&store).put(request.session_id, baseline);
                }
            }
        });
        Verify { trigger: Mutex::new(Trigger::new(enabled)), baselines, queue: Mutex::new(Some(tx)), worker: Mutex::new(Some(worker)), stopped }
    }

    /// Feeds one live event. Cheap and never waits for git: a baseline request goes to the worker, or is dropped when
    /// the worker is behind.
    pub fn on_event(&self, e: &AgentEvent, now_ms: u64) {
        let request = lock(&self.trigger).on_event(e, now_ms);
        if let Some(request) = request {
            if let Some(tx) = lock(&self.queue).as_ref() {
                let _ = tx.try_send(request);
            }
        }
    }

    /// The turns that ended, were not resumed and are due for verification.
    pub fn due(&self, now_ms: u64) -> Vec<Fire> { lock(&self.trigger).due(now_ms) }

    /// The baseline fixed at the start of the session's last turn, if there is one.
    pub fn baseline(&self, session_id: &str) -> Option<Baseline> {
        lock(&self.baselines).by_session.get(session_id).map(|(_, b)| b.clone())
    }

    /// Stops the worker and waits for it. Safe to call twice.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        lock(&self.queue).take();
        if let Some(handle) = lock(&self.worker).take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Verify {
    fn drop(&mut self) { self.stop(); }
}

#[cfg(test)]
mod allowlist_tests;
#[cfg(test)]
mod baseline_tests;
#[cfg(test)]
mod config_tests;
#[cfg(test)]
mod exec_tests;
#[cfg(test)]
mod integrity_tests;
#[cfg(test)]
mod runtime_tests;
#[cfg(test)]
mod scheduler_tests;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod trigger_tests;
#[cfg(test)]
mod worker_tests;
