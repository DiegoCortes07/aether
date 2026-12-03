//! UI-independent store/callback composition and cooperative worker ownership.
//!
//! Sink constructors start no work. `ReaderWorker` owns only its reader thread;
//! `runtime` aggregates native worker ownership. The standalone observer (`headless`) is the observation owner.

pub(crate) mod runtime;
pub(crate) mod backend;
pub(crate) mod capture;
// No production caller since the desktop app was removed: kept as the one composition of verification, toasts, the
// monitor and the away log over the live sink, to be wired into the observer (see odd/tasks/eliminar-ui-escritorio.md).
#[allow(dead_code)]
pub(crate) mod state;
pub(crate) mod data_root;
pub(crate) mod ownership;
// The marked modules are compiled and tested on Unix, but their one consumer (the TUI's observer session, `tui::observer`)
// is Windows-only until Phase 4 of the Linux port, so they are dead code there for now.
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
pub(crate) mod exe_copy;
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
pub(crate) mod startup;
pub(crate) mod protocol;
pub(crate) mod api;
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
pub(crate) mod feed_wire;
pub mod build_id;
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
pub(crate) mod mirror;
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
pub(crate) mod status_view;
#[cfg(windows)]
pub(crate) mod windows_security;
#[cfg(windows)]
pub(crate) mod windows_pipe;
#[cfg(unix)]
pub(crate) mod unix_socket;
pub(crate) mod ipc;
pub(crate) mod server;
pub(crate) mod cli;
pub(crate) mod headless;
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
mod launch;
#[cfg_attr(not(windows), allow(dead_code, unused_imports))]
pub(crate) mod control;

use crate::collector::Sink;
use crate::store::EventStore;
use crate::usage::{UsageSink, UsageStore};
use std::sync::Arc;

/// Store each event before synchronously delivering it unchanged to the adapter.
/// Collector and native watchers share this path and the same bounded store.
pub fn event_sink(store: Arc<EventStore>, emit: Sink) -> Sink {
    Arc::new(move |event| {
        store.push(event.clone());
        emit(event);
    })
}

/// Replace the agent's latest usage before synchronously delivering the input.
/// Arrival order and missing-data semantics remain those of `UsageStore`.
pub fn usage_sink(store: Arc<UsageStore>, emit: UsageSink) -> UsageSink {
    Arc::new(move |usage| {
        store.set(usage.clone());
        emit(usage);
    })
}

/// An owned cooperative transcript reader, not ownership of the observed agent.
/// Drop signals without waiting. Use consuming `join` to finish current work;
/// a scan or synchronous callback can delay it indefinitely.
pub struct ReaderWorker {
    stopped: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ReaderWorker {
    pub(crate) fn spawn(
        interval: std::time::Duration,
        wait_first: bool,
        mut poll: impl FnMut() + Send + 'static,
    ) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        let stopped = Arc::new(AtomicBool::new(false));
        let signal = stopped.clone();
        let thread = std::thread::spawn(move || {
            let mut wait = wait_first;
            while !signal.load(Ordering::Acquire) {
                if wait {
                    std::thread::park_timeout(interval);
                    if signal.load(Ordering::Acquire) { break; }
                }
                poll();
                wait = true;
            }
        });
        Self { stopped, thread: Some(thread) }
    }

    /// Idempotent; no waiting for a scan or callback. Unpark's retained token
    /// closes the race between checking the flag and entering the idle wait.
    pub fn stop(&self) {
        self.stopped.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = &self.thread { thread.thread().unpark(); }
    }

    /// Signal stop, then wait for the current operation. Propagate worker panic.
    pub fn join(mut self) -> std::thread::Result<()> {
        self.stop();
        self.thread.take().unwrap().join()
    }

    /// Only legacy fire-and-forget entry points deliberately relinquish ownership.
    pub(crate) fn detach(mut self) {
        self.thread.take();
    }
}

impl Drop for ReaderWorker {
    fn drop(&mut self) {
        if self.thread.is_some() { self.stop(); }
    }
}

#[cfg(test)]
mod tests;
