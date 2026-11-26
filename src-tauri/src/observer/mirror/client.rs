//! Background mirror client: one thread that polls the observer through `transport::poll_once`
//! and performs the effects of each `Outcome` through injected callbacks. It is read-only (the
//! transport has no stop path) and owns no store; the host supplies `deliver` and `clear`.
//!
//! Pacing: a full page (or the first store reset in a row) is followed by an immediate poll so a backlog
//! drains at pipe speed; a second consecutive reset waits like any other page; otherwise the thread waits `INTERVAL` when healthy or `Mirror::retry_delay_ms`
//! after a failure. Waits are sliced (`SLICE`) so `stop` is noticed promptly.
//!
//! Stop bound: `stop` only sets a flag and never blocks. After it, `join` returns within one
//! poll in flight (at most `3 * POLL_TIMEOUT`, see the transport docs) plus one `SLICE`, plus one
//! callback: the stop flag is also checked between the events of a page.
//!
//! A panic in `deliver`, `clear` or `report` ends the loop for good (the cursor already advanced, so
//! polling on would skip events). It is surfaced by `is_finished` and by `join` returning `Err`, and a
//! best-effort final `Report` with `ended: Some(End::Panicked)` is published unless `report` itself
//! panicked. A normal stop publishes a final report with `End::Stopped`.
//!
//! Like the repo's workers, dropping the `Client` signals the thread but does not join it; call
//! `join` explicitly when the bound must be waited for.
use super::transport::{poll_once, PollResult};
use super::{Counters, Mirror, Status, PAGE_LIMIT};
use crate::collector::{self, Sink};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Per-poll transport timeout `T`; one poll takes at most `3T` = 1.5 s.
pub(crate) const POLL_TIMEOUT: Duration = Duration::from_millis(500);
/// Wait between healthy polls once the backlog is drained.
pub(crate) const INTERVAL: Duration = Duration::from_millis(1000);
/// Longest uninterrupted sleep; bounds how late the stop flag is noticed while waiting.
pub(crate) const SLICE: Duration = Duration::from_millis(50);

/// Why the loop ended; never set on a report from a running client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End { Stopped, Panicked }

/// Snapshot of the mirror after one poll (or the final one), for the host's status surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Report {
    /// `Some` only on the final report; `status` then describes the last poll, not a live link.
    pub ended: Option<End>,
    pub status: Status,
    pub counters: Counters,
    pub last_ok_at_ms: Option<u64>,
    pub consecutive_failures: u32,
}

pub(crate) type ClearFn = Arc<dyn Fn() + Send + Sync>;
pub(crate) type ReportFn = Arc<dyn Fn(&Report) + Send + Sync>;

pub(crate) struct Client {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    /// Starts polling the observer at `label`. `clear` empties the local store (called before the
    /// events of the same outcome), `deliver` receives each mirrored event in order, `report` runs
    /// after every poll.
    pub(crate) fn start(label: String, deliver: Sink, clear: ClearFn, report: ReportFn) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || run(&label, &flag, &deliver, &clear, &report));
        Self { stop, thread: Some(thread) }
    }

    /// Asks the thread to finish; never blocks.
    pub(crate) fn stop(&self) { self.stop.store(true, Ordering::SeqCst); }

    /// True once the thread has ended (stopped, or died of a panic); never blocks.
    #[cfg(test)]
    pub(crate) fn is_finished(&self) -> bool { self.thread.as_ref().is_none_or(|t| t.is_finished()) }

    /// Signals stop and waits for the thread (bounded, see the module docs). `Err` carries the panic
    /// of a callback that ended the loop earlier.
    pub(crate) fn join(mut self) -> thread::Result<()> {
        self.stop();
        self.thread.take().map_or(Ok(()), |t| t.join())
    }
}

impl Drop for Client {
    fn drop(&mut self) { self.stop(); }
}

fn run(label: &str, stop: &AtomicBool, deliver: &Sink, clear: &ClearFn, report: &ReportFn) {
    let mut mirror = Mirror::new();
    let snapshot = |mirror: &Mirror, ended| Report {
        ended, status: mirror.status(), counters: mirror.counters(),
        last_ok_at_ms: mirror.last_ok_at_ms(), consecutive_failures: mirror.consecutive_failures(),
    };
    let mut after_reset = false; // a second reset in a row waits, so a hostile observer cannot spin us
    let looped = catch_unwind(AssertUnwindSafe(|| {
        while !stop.load(Ordering::SeqCst) {
            let drain = match poll_once(label, &mut mirror, POLL_TIMEOUT, collector::now_ms()) {
                PollResult::Applied(outcome) => {
                    let reset = outcome.clear_store;
                    let drain = (reset && !after_reset) || outcome.events.len() == PAGE_LIMIT as usize;
                    after_reset = reset;
                    if outcome.clear_store { clear(); }
                    for sequenced in outcome.events {
                        if stop.load(Ordering::SeqCst) { break; }
                        deliver(sequenced.event);
                    }
                    drain
                }
                PollResult::Failed(_) => { after_reset = false; false }
            };
            report(&snapshot(&mirror, None));
            if !drain {
                let wait = match mirror.retry_delay_ms() { 0 => INTERVAL, ms => Duration::from_millis(ms) };
                pause(stop, wait);
            }
        }
    }));
    let ended = if looped.is_ok() { End::Stopped } else { End::Panicked };
    // Best effort: if `report` was what panicked it may panic again; the panic still reaches `join`.
    let _ = catch_unwind(AssertUnwindSafe(|| report(&snapshot(&mirror, Some(ended)))));
    if let Err(payload) = looped { resume_unwind(payload); }
}


fn pause(stop: &AtomicBool, total: Duration) {
    let end = std::time::Instant::now() + total;
    while !stop.load(Ordering::SeqCst) {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { return; }
        thread::sleep(left.min(SLICE));
    }
}

#[cfg(test)]
mod tests;
