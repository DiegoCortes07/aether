//! Usage merge for client mode: one slow thread that asks the observer for its usage snapshots
//! (`Query::Usage`, read-only) and feeds the host's normal usage sink with the entries that are
//! strictly newer than what the local store holds for the same agent. An unchanged entry is
//! never fed twice (no repeated alerts), and a fresher local entry (the desktop's own Codex,
//! AGY or OAuth producers) is never overwritten by an older observer one; the newest wins.
//!
//! The observer's Claude status rides on the same `Usage` response. It is handed to `on_status` the
//! first time one arrives and again only when it differs (by value) from the last one delivered; a
//! response without one calls nothing and keeps the last delivered value for the comparison.
//!
//! Pacing: the first query runs immediately, then one every `USAGE_INTERVAL`. A failed query
//! (observer absent, busy, refused) is skipped silently until the next round: the event
//! mirror's `Report` already surfaces the connection state, and usage keeps its last value.
//! Waits are sliced (`SLICE`) so `stop` is noticed promptly.
//!
//! Stop bound: `stop` only sets a flag and never blocks. `join` returns within one query in
//! flight (at most `3 * POLL_TIMEOUT`, see the transport docs) plus one `SLICE`, plus one sink
//! call (the flag is also checked between entries).
//!
//! A panic in the sink ends the loop for good and is surfaced by `join` returning `Err` (and by
//! `is_finished`). Like the repo's workers, dropping the `UsageMirror` signals the thread but
//! does not join it.
use super::client::{POLL_TIMEOUT, SLICE};
use super::transport::{query, Query};
use crate::observer::api::Response;
use crate::usage::{ClaudeStatusSink, ClaudeUsageStatus, PlanUsage, UsageSink, UsageStore};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Wait between usage queries. Usage moves in minutes, so this is far slower than the event poll.
pub(crate) const USAGE_INTERVAL: Duration = Duration::from_secs(10);

pub(crate) struct UsageMirror {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl UsageMirror {
    /// Starts merging the observer at `label` into `sink`; `store` is the store `sink` writes to.
    /// `on_status` receives the observer's Claude status when it changes.
    pub(crate) fn start(label: String, sink: UsageSink, store: Arc<UsageStore>, on_status: ClaudeStatusSink) -> Self {
        Self::start_every(label, sink, store, on_status, USAGE_INTERVAL)
    }

    fn start_every(label: String, sink: UsageSink, store: Arc<UsageStore>, on_status: ClaudeStatusSink, interval: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || run(&label, &flag, &sink, &store, &on_status, interval));
        Self { stop, thread: Some(thread) }
    }

    /// Asks the thread to finish; never blocks.
    pub(crate) fn stop(&self) { self.stop.store(true, Ordering::SeqCst); }

    /// True once the thread has ended (stopped, or died of a panic); never blocks.
    pub(crate) fn is_finished(&self) -> bool { self.thread.as_ref().is_none_or(|t| t.is_finished()) }

    /// Signals stop and waits for the thread (bounded, see the module docs). `Err` carries the
    /// panic of a sink call that ended the loop earlier.
    pub(crate) fn join(mut self) -> thread::Result<()> {
        self.stop();
        self.thread.take().map_or(Ok(()), |t| t.join())
    }
}

impl Drop for UsageMirror {
    fn drop(&mut self) { self.stop(); }
}

fn run(label: &str, stop: &AtomicBool, sink: &UsageSink, store: &UsageStore, on_status: &ClaudeStatusSink, interval: Duration) {
    let mut delivered: Option<ClaudeUsageStatus> = None;
    while !stop.load(Ordering::SeqCst) {
        if let Ok(Response::Usage { usage, claude_status }) = query(label, Query::Usage, POLL_TIMEOUT) {
            if let Some(status) = claude_status.filter(|s| delivered.as_ref() != Some(s)) {
                delivered = Some(status.clone());
                on_status(status);
            }
            for entry in usage {
                if stop.load(Ordering::SeqCst) { break; }
                if is_newer(&entry, store) { sink(entry); } // a panic here ends the thread; `join` reports it
            }
        }
        pause(stop, interval);
    }
}

/// No local entry for the agent, or the observer's is strictly newer.
fn is_newer(entry: &PlanUsage, store: &UsageStore) -> bool {
    store.all().iter().find(|local| local.agent == entry.agent).is_none_or(|local| entry.updated_ms > local.updated_ms)
}

fn pause(stop: &AtomicBool, total: Duration) {
    let end = Instant::now() + total;
    while !stop.load(Ordering::SeqCst) {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() { return; }
        thread::sleep(left.min(SLICE));
    }
}

#[cfg(test)]
mod tests;
