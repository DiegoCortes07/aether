//! Scheduling pass for the agent feed: which streams to feed, in what order, and what the pass
//! could or could not see. Pure over its inputs: no thread, no sleeping, no hidden clock, and no
//! Memory lock held across a lister/reader call, `feed_pages` (which locks briefly per insert) or
//! `pause` (the caller owns any sleeping).
use super::{feed_pages, Coverage, PageReader, PartialLine};
use crate::persistence::agent_digest::AgentDigestPolicy;
use crate::persistence::Memory;
use serde_json::Value;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};

/// Re-exported so the scheduling tests can name a feed source without reaching into the extractor.
pub use crate::agent_digest::extract::Source;

/// Fixed text reported when a listing fails. A lister error string is never surfaced.
pub const LISTING_UNAVAILABLE: &str = "Agent feed listing unavailable";

/// `NativeTranscriptStore::list` rejects a limit outside 1..=50, so a pass never asks for more.
const MAX_LIST_LIMIT: usize = 50;

// Keep the usual page/time budget even for large JSONL tool results.
const MAX_PARTIAL_BYTES: usize = 512 * 1024;
const MAX_IN_FLIGHT_BYTES: usize = 8 * 1024 * 1024;
const MAX_IDLE_MS: u64 = 10 * 60 * 1_000;

/// One (source, session, actor) stream: the unit the feed advances and the unit coverage describes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamKey {
    pub source: Source,
    pub session_id: String,
    pub actor_id: Option<String>,
}

impl StreamKey {
    /// `Source` only derives Copy/PartialEq today, so streams get their own total order here:
    /// coverage must be reported in the same order on every run.
    fn rank(&self) -> u8 {
        match self.source {
            Source::Claude => 0,
            Source::Codex => 1,
            Source::Pi => 2,
            Source::OpenCode => 3,
            Source::Agy => 4,
            Source::Terminal => 5,
            Source::Unknown => 6,
        }
    }
}

impl Hash for StreamKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.rank().hash(state);
        self.session_id.hash(state);
        self.actor_id.hash(state);
    }
}

impl PartialOrd for StreamKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) }
}

impl Ord for StreamKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
            .then_with(|| self.session_id.cmp(&other.session_id))
            .then_with(|| self.actor_id.cmp(&other.actor_id))
    }
}

/// Listing of retained sessions for one source, same JSON shape as `NativeTranscriptStore::list`:
/// `state`, `sessions` (`source`/`id`/`updatedMs`, plus `actorId`/`parentSessionId` for subagents),
/// `next` (an opaque cursor or null) and `warnings`. Newest `updatedMs` first, at most 50 per call.
pub trait SessionLister {
    fn list(&self, source: Source, cursor: Option<Value>, limit: usize) -> Result<Value, String>;
}

/// The sanctioned filtered reader for one source. The returned reader outlives the call, and the
/// feed only ever sees `PageReader` output (never raw files).
pub trait ReaderFactory {
    fn reader(&self, source: Source) -> &dyn PageReader;
}

/// Per-pass bounds. `max_sessions` caps how many listed sessions one pass looks at (shared by all
/// sources); `max_pages` is the page budget handed to `feed_pages` for each stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickOptions {
    pub max_sessions: usize,
    pub max_pages: usize,
}
impl Default for TickOptions {
    fn default() -> Self { Self { max_sessions: 200, max_pages: 2 } }
}

/// What one pass did. Every counter is observed, never inferred from zero rows; coverage counts
/// are per stream, and `listing_error` carries a fixed text only.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TickReport {
    /// Sessions the lister returned (bounded by `max_sessions`).
    pub streams_listed: usize,
    /// Streams this pass actually fed.
    pub streams_fed: usize,
    /// Streams not fed because their `updatedMs` did not change since the last feed.
    pub streams_skipped_unchanged: usize,
    /// Streams not fed because they are older than the store retention window.
    pub streams_skipped_old: usize,
    /// Records the store accepted (stored now or already present).
    pub records_accepted: u64,
    /// Records the store refused; counted, never silently dropped and never fatal.
    pub records_rejected: u64,
    pub complete: usize,
    pub partial: usize,
    pub limited: usize,
    pub stalled: usize,
    pub unavailable: usize,
    /// Fixed text for a source whose listing failed.
    pub listing_error: Option<&'static str>,
    /// True when the shutdown flag was seen before the pass finished.
    pub stopped: bool,
}

/// In-memory scheduling state across passes. Nothing here is persisted: the store keeps evidence,
/// the feed cursor table keeps positions, and this keeps only what the decision needs.
#[derive(Debug, Default)]
pub struct Scheduler {
    /// After budget exhaustion, the next source gets first access on the next pass.
    next_source: usize,
    /// Last `updatedMs` fed per stream and the coverage that feed produced. Coverage decides
    /// whether an unchanged stream may be skipped: Partial still has data to read.
    marks: BTreeMap<StreamKey, (u64, Coverage)>,
    /// Last observed coverage per stream, for the later read-only status tool. Never text.
    coverage: BTreeMap<StreamKey, Coverage>,
    /// Bounded and transient. Only native readers validate the prefix we rely on here.
    pending: BTreeMap<StreamKey, PartialLine>,
}

/// A previous feed of this stream at this exact `updatedMs` may be skipped: it either reached end
/// of data or hit a condition that only a changed source can clear. `Partial` still owes records.
fn skip_eligible(last: Coverage) -> bool {
    matches!(last, Coverage::Complete | Coverage::Limited | Coverage::Stalled | Coverage::Unavailable(_))
}

impl Scheduler {
    pub fn new() -> Self { Self::default() }

    /// Coverage observed so far, sorted deterministically by stream key.
    pub fn coverage(&self) -> Vec<(StreamKey, Coverage)> {
        self.coverage.iter().map(|(key, seen)| (key.clone(), *seen)).collect()
    }

    /// One scheduling pass. Sources cycle through [Claude, Codex, Pi, OpenCode, Agy]. When one consumes the
    /// remaining budget, the next pass starts at its successor, so no source monopolizes ticks.
    /// Order of operations:
    ///
    /// 1. Return immediately with `stopped == true` when `stop` is already set — no lister call.
    /// 2. Page the lister with `limit = min(50, remaining)` until `opts.max_sessions` is reached or
    ///    `next` is null. `max_sessions` is one budget shared by all sources. A lister error is
    ///    reported as `listing_error` (fixed text) and the other source still runs.
    /// 3. Per row: `StreamKey{source, session_id, actor_id}` with a missing `actorId` (or null)
    ///    meaning the parent stream. `streams_listed` counts the rows accepted within the bound.
    /// 4. Skip `updatedMs < now_ms.saturating_sub(policy.retention_ms)` as `streams_skipped_old`
    ///    (the exact boundary is retained, like the store's own retention).
    /// 5. Skip as `streams_skipped_unchanged` when the stream's last fed `updatedMs` equals this
    ///    one *and* that feed is skip-eligible (see `skip_eligible`). A `Partial` stream is always
    ///    revisited; a changed `updatedMs` always refeeds.
    /// 6. Then feed the surviving streams in listing order. `stop` is checked before each one, and
    ///    `pause()` runs between two fed streams only — never before the first, never after the
    ///    last — with `stop` re-checked after it returns.
    /// 7. Feed through `feed_pages` with `readers.reader(source)` and `opts.max_pages` unchanged; no
    ///    lock is held here and no page is looped over without its own budget. Accepted/rejected
    ///    records, coverage counters, the mark and the coverage map are all updated from its
    ///    outcome — including `Unavailable`, which still records `updatedMs` so an unchanged broken
    ///    stream is not hammered.
    pub fn tick(
        &mut self, memory: &Memory, lister: &dyn SessionLister, readers: &dyn ReaderFactory,
        now_ms: u64, policy: AgentDigestPolicy, opts: &TickOptions, stop: &AtomicBool,
        pause: &dyn Fn(),
    ) -> TickReport {
        let mut report = TickReport::default();
        if stop.load(Ordering::SeqCst) { report.stopped = true; return report; }
        let cutoff = now_ms.saturating_sub(policy.retention_ms);
        self.pending.retain(|_, part| now_ms.saturating_sub(part.seen_ms) <= MAX_IDLE_MS);
        let mut in_flight: usize = self.pending.values().map(|part| part.text.len()).sum();
        // `budget` is the shared session allowance; it only shrinks, so the lister is never asked
        // for more than what is left.
        let mut budget = opts.max_sessions;
        let mut queue: Vec<(StreamKey, u64)> = Vec::new();
        let sources = [Source::Claude, Source::Codex, Source::Pi, Source::OpenCode, Source::Agy];
        let start = self.next_source;
        for step in 0..sources.len() {
            let index = (start + step) % sources.len();
            let source = sources[index];
            if stop.load(Ordering::SeqCst) { report.stopped = true; return report; }
            let mut cursor: Option<Value> = None;
            while budget > 0 {
                // Stopping between pages is allowed too: a long listing must not outlive shutdown.
                if stop.load(Ordering::SeqCst) { report.stopped = true; return report; }
                let limit = budget.min(MAX_LIST_LIMIT);
                let page = match lister.list(source, cursor.clone(), limit) {
                    Ok(page) => page,
                    Err(_) => { report.listing_error = Some(LISTING_UNAVAILABLE); break; }
                };
                let mut taken = 0usize;
                // A row without a usable id consumes allowance (it was returned) but is not listed
                // and never becomes a stream: an invented key would misattribute evidence.
                for row in page["sessions"].as_array().into_iter().flatten().take(limit) {
                    taken += 1;
                    budget -= 1;
                    if budget == 0 { self.next_source = (index + 1) % sources.len(); }
                    let Some(id) = row["id"].as_str().filter(|id| !id.is_empty()) else { continue };
                    report.streams_listed += 1;
                    // Missing `actorId` and `"actorId": null` are the same: the parent stream.
                    let actor = row["actorId"].as_str().filter(|actor| !actor.is_empty());
                    // A row with no `updatedMs` cannot be proven fresh, so it is treated as old
                    // rather than fed on a guess.
                    let updated = row["updatedMs"].as_u64().unwrap_or(0);
                    if updated < cutoff { report.streams_skipped_old += 1; continue; }
                    let key = StreamKey { source, session_id: id.to_owned(), actor_id: actor.map(str::to_owned) };
                    let unchanged = self.marks.get(&key)
                        .is_some_and(|(mark, last)| *mark == updated && skip_eligible(*last));
                    if unchanged { report.streams_skipped_unchanged += 1; continue; }
                    queue.push((key, updated));
                }
                // Follow `next` only while it is an object, the bound is not reached and the page
                // actually advanced; a lister that always returns the same empty page cannot spin.
                let next = page.get("next").filter(|next| next.is_object()).cloned();
                match next {
                    Some(next) if taken > 0 && budget > 0 => cursor = Some(next),
                    _ => break,
                }
            }
        }
        // Feed phase: the queue is owned here, so no Memory or lister borrow is alive while feeding.
        let mut fed_any = false;
        for (key, updated) in queue {
            if stop.load(Ordering::SeqCst) { report.stopped = true; break; }
            if fed_any {
                pause();
                if stop.load(Ordering::SeqCst) { report.stopped = true; break; }
            }
            let mut pending = self.pending.remove(&key);
            if let Some(part) = &pending { in_flight -= part.text.len(); }
            let carry_limit = match key.source {
                Source::Claude | Source::Codex | Source::Agy =>
                    MAX_PARTIAL_BYTES.min(MAX_IN_FLIGHT_BYTES.saturating_sub(in_flight)),
                _ => 0,
            };
            let outcome = feed_pages(
                memory, readers.reader(key.source), key.source, &key.session_id,
                key.actor_id.as_deref(), now_ms, policy, opts.max_pages, &mut pending, carry_limit,
            );
            if let Some(part) = pending {
                in_flight += part.text.len();
                self.pending.insert(key.clone(), part);
            }
            fed_any = true;
            report.streams_fed += 1;
            report.records_accepted += outcome.records_accepted;
            report.records_rejected += outcome.records_rejected;
            match outcome.coverage {
                Coverage::Complete => report.complete += 1,
                Coverage::Partial => report.partial += 1,
                Coverage::Limited => report.limited += 1,
                Coverage::Stalled => report.stalled += 1,
                Coverage::Unavailable(_) => report.unavailable += 1,
            }
            self.coverage.insert(key.clone(), outcome.coverage);
            self.marks.insert(key, (updated, outcome.coverage));
        }
        report
    }
}
