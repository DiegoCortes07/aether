//! Usage merge for client mode: one slow thread that asks the observer for its usage snapshots
//! (`Query::Usage`, read-only) and feeds the host's normal usage sink with the entries that are
//! strictly newer than what the local store holds for the same agent. An unchanged entry is
//! never fed twice (no repeated alerts), and a fresher local entry (the host's own Codex,
//! AGY or OAuth producers) is never overwritten by an older observer one; the newest wins.
//!
//! The observer's Claude status rides on the same `Usage` response. It is handed to `on_status` the
//! first time one arrives and again only when it differs (by value) from the last one delivered; a
//! response without one calls nothing and keeps the last delivered value for the comparison.
//!
//! After a usage query the observer answered, the same round asks `Query::Status` once and hands its
//! `capture_enabled` and optional `write_failures` to `on_facts` (every success; the host dedupes). A
//! failed fetch calls nothing, so the host keeps the last known facts.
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
use crate::agent_feed::{schedule::StreamKey, Coverage};
use crate::observer::api::Response;
use crate::observer::feed_wire::from_wire;
use crate::observer::status_view::{FactsSink, ObserverFacts};
use crate::usage::{AgyStatusSink, AgyUsageStatus, ClaudeStatusSink, ClaudeUsageStatus, PlanUsage, UsageSink, UsageStore};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Callback receiving the observer's feed coverage (replace, never merge).
pub(crate) type FeedSink = Arc<dyn Fn(Vec<(StreamKey, Coverage)>) + Send + Sync>;

/// Wait between usage queries. Usage moves in minutes, so this is far slower than the event poll.
pub(crate) const USAGE_INTERVAL: Duration = Duration::from_secs(10);

pub(crate) struct UsageMirror {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl UsageMirror {
    /// Starts merging the observer at `label` into `sink`; `store` is the store `sink` writes to.
    /// `on_status` receives the observer's Claude status when it changes; `on_facts` the facts of every
    /// successful `Status` fetch.
    #[cfg(test)]
    pub(crate) fn start(label: String, sink: UsageSink, store: Arc<UsageStore>, on_status: ClaudeStatusSink, on_facts: FactsSink) -> Self {
        Self::start_every(label, sink, store, on_status, on_facts, USAGE_INTERVAL)
    }

    /// `start` plus the observer's feed coverage: every `Status` answer that carries one is handed to `on_feed`
    /// (already bounded and sanitized, never holding a lock of the caller); an answer without it calls nothing.
    /// `on_agy` receives the observer's Antigravity reading status when it changes.
    pub(crate) fn start_with_feed(label: String, sink: UsageSink, store: Arc<UsageStore>, on_status: ClaudeStatusSink, on_agy: AgyStatusSink, on_facts: FactsSink, on_feed: FeedSink) -> Self {
        Self::spawn(label, sink, store, on_status, on_agy, on_facts, Some(on_feed), USAGE_INTERVAL)
    }

    #[cfg(test)]
    fn start_every(label: String, sink: UsageSink, store: Arc<UsageStore>, on_status: ClaudeStatusSink, on_facts: FactsSink, interval: Duration) -> Self {
        Self::spawn(label, sink, store, on_status, Arc::new(|_| {}), on_facts, None, interval)
    }

    fn spawn(label: String, sink: UsageSink, store: Arc<UsageStore>, on_status: ClaudeStatusSink, on_agy: AgyStatusSink, on_facts: FactsSink, on_feed: Option<FeedSink>, interval: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || run(&label, &flag, &sink, &store, &on_status, &on_agy, &on_facts, on_feed.as_ref(), interval));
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

fn run(label: &str, stop: &AtomicBool, sink: &UsageSink, store: &UsageStore, on_status: &ClaudeStatusSink, on_agy: &AgyStatusSink, on_facts: &FactsSink, on_feed: Option<&FeedSink>, interval: Duration) {
    let mut delivered: Option<ClaudeUsageStatus> = None;
    let mut delivered_agy: Option<AgyUsageStatus> = None;
    while !stop.load(Ordering::SeqCst) {
        let reply = query(label, Query::Usage, POLL_TIMEOUT);
        let reachable = reply.is_ok();
        if let Ok(Response::Usage { usage, claude_status, agy_status }) = reply {
            if let Some(status) = claude_status.filter(|s| delivered.as_ref() != Some(s)) {
                delivered = Some(status.clone());
                on_status(status);
            }
            if let Some(status) = agy_status.filter(|s| delivered_agy != Some(*s)) {
                delivered_agy = Some(status);
                on_agy(status);
            }
            for entry in usage {
                if stop.load(Ordering::SeqCst) { break; }
                if is_newer(&entry, store) { sink(entry); } // a panic here ends the thread; `join` reports it
            }
        }
        // Same cadence, one more short exchange, and only when the observer just answered: an absent or
        // busy observer is already reported by the event mirror, and the last facts stay as they were.
        if reachable && !stop.load(Ordering::SeqCst) {
            if let Ok(Response::Status { capture_enabled, write_failures, build, feed, .. }) = query(label, Query::Status, POLL_TIMEOUT) {
                if let (Some(on_feed), Some(feed)) = (on_feed, feed) { on_feed(from_wire(&feed)); }
                on_facts(ObserverFacts { capture_enabled, write_failures, build });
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
