//! Incremental feeding of the agent-evidence store from a page reader. The core is synchronous and
//! pure over its inputs: no thread, no sleeping, no hidden clock, and no Memory lock is held
//! across a reader call or between pages (each insert/cursor write locks briefly).
//! `worker` adds the one background thread that calls the pure pass on a timer; nothing else does.
use crate::agent_digest::extract::{Extractor, Source};
use crate::native_transcript::NativeTranscriptStore;
use crate::persistence::agent_digest::{AgentDigestInput, AgentDigestPolicy, SourcePointer, INVALID_INPUT};
use crate::persistence::agent_feed::FeedCursor;
use crate::persistence::Memory;
use serde_json::Value;

// Both are public because their types appear in public signatures (`WorkerConfig::options`,
// `FeedWorker::coverage`) and lib.rs wires `worker::spawn` through the shutdown path.
pub mod pi;
pub mod opencode;
#[cfg(test)]
mod agy;
pub mod schedule;
pub mod worker;

/// Characters requested per page (the reader's own maximum).
pub const PAGE_CHARS: usize = 16_384;
pub const READER_UNAVAILABLE: &str = "Agent feed source unavailable";
pub const STORE_UNAVAILABLE: &str = "Agent feed store unavailable";
pub const UNSUPPORTED_SOURCE: &str = "Agent feed source not supported";

/// Same JSON shape as `NativeTranscriptStore::read`: `state`, `content`, `next` (cursor or null),
/// `eof` and `warnings`. A reader error string is never surfaced; only fixed texts are.
pub trait PageReader {
    fn read(&self, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, page_chars: usize) -> Result<Value, String>;
}

/// Thin adapter over the sanctioned filtered reader for Claude, Codex or AGY. Pi/OpenCode have their own readers.
pub struct NativeReader<'a> {
    pub store: &'a NativeTranscriptStore,
    pub source: Source,
}
impl PageReader for NativeReader<'_> {
    fn read(&self, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, page_chars: usize) -> Result<Value, String> {
        let name = match self.source {
            Source::Claude => "claude",
            Source::Codex => "codex",
            Source::Agy => "agy",
            // Pi has its own reader (`pi::PiSource`); the native store does not know it.
            Source::Pi | Source::OpenCode | Source::Terminal | Source::Unknown => return Err(UNSUPPORTED_SOURCE.into()),
        };
        let page = self.store.read(name, session_id, actor_id, cursor.clone(), page_chars)?;
        let Some(aligned) = misaligned_prefix(&page) else { return Ok(page) };
        // The store cuts pages at character offsets, so its `next` cursor rarely sits on a line
        // boundary. Re-reading the same cursor with the line-aligned length yields a page whose
        // `next` is aligned. Cost: one extra O(file) scan per misaligned page. Any doubt (error,
        // different content or state) keeps the original page, which feed_once already handles.
        match self.store.read(name, session_id, actor_id, cursor, aligned.chars) {
            Ok(again) if again["state"] == "available" && again["eof"] == false && again["next"].is_object()
                && again["content"].as_str() == Some(aligned.text) => Ok(again),
            _ => Ok(page),
        }
    }
}

struct Aligned<'a> { text: &'a str, chars: usize }

/// The newline-terminated prefix of a non-final page that ends mid-line, with its length in
/// CHARACTERS (the reader paginates by chars, never bytes). `None` when no realignment applies:
/// not available, EOF, already aligned, or no newline at all (a record longer than the page).
fn misaligned_prefix(page: &Value) -> Option<Aligned<'_>> {
    if page["state"] != "available" || page["eof"] != false { return None; }
    let content = page["content"].as_str()?;
    if content.ends_with('\n') { return None; }
    // '\n' is one byte, so `last + 1` is a char boundary and the slice cannot split a character.
    let last = content.rfind('\n')?;
    let text = &content[..=last];
    Some(Aligned { text, chars: text.chars().count() })
}

/// What the run could and could not see. Never inferred from zero counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// The reader reached end of data and every complete line was handled.
    Complete,
    /// More data remains; another pass can progress without a change to the file.
    Partial,
    /// The reader reported a limited state (e.g. retained file over its read limit).
    Limited,
    /// The page budget ran out inside one record that never completed: no progress possible.
    Stalled,
    /// Reader or store failure, or an unsupported source; fixed text only.
    Unavailable(&'static str),
}

/// Counts are for this call only; lines before a stored cursor are not recounted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedOutcome {
    /// Records the store accepted: newly stored or already present (first-write-wins).
    pub records_accepted: u64,
    /// Records the store refused (e.g. a credential-shaped id); counted, never silently dropped.
    pub records_rejected: u64,
    /// Complete filtered lines processed, including malformed ones and re-read lines.
    pub lines_seen: u64,
    pub pages_read: usize,
    pub reached_eof: bool,
    pub coverage: Coverage,
}

fn extractor(source: Source, session_id: &str, actor_id: Option<&str>) -> Extractor {
    match actor_id {
        Some(actor) => Extractor::for_actor(source, session_id, actor),
        None => Extractor::new(source, session_id),
    }
}

/// The reader's wording for a cursor that no longer matches the retained content.
fn stale_cursor(error: &str) -> bool { matches!(error, "invalid or stale cursor" | "invalid read cursor") }

const MAX_PARTIAL_BYTES: usize = 512 * 1024;

// Only the scheduler can keep an unfinished filtered record across passes.
// It must never reach SQLite, status, logs, or a different stream.
struct PartialLine {
    cursor: Value,
    line: u64,
    text: Box<str>,
    seen_ms: u64,
}

impl std::fmt::Debug for PartialLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PartialLine(..)")
    }
}

/// Feed one stream until end of data or `max_pages` pages. Supported sources include OpenCode.
///
/// Line math: the stored `next_line` is the number of filtered lines before the stored reader
/// cursor, so the first complete line after resuming has index `next_line`. Each complete line
/// advances the index by one (malformed ones included), which keeps it equal to the line's
/// position in the reader's filtered text. The cursor is only written when a page ends on a
/// newline with no carried partial line, so `next_line` always matches the written cursor.
/// The reader's EOF page has no next cursor: the stored one stays at the last aligned page start
/// and a rerun re-reads that page, which first-write-wins makes a no-op.
pub fn feed_once(
    memory: &Memory, reader: &dyn PageReader, source: Source, session_id: &str, actor_id: Option<&str>,
    now_ms: u64, policy: AgentDigestPolicy, max_pages: usize,
) -> FeedOutcome {
    feed_pages(memory, reader, source, session_id, actor_id, now_ms, policy, max_pages, &mut None, None)
}

fn feed_pages(
    memory: &Memory, reader: &dyn PageReader, source: Source, session_id: &str, actor_id: Option<&str>,
    now_ms: u64, policy: AgentDigestPolicy, max_pages: usize,
    pending: &mut Option<PartialLine>, available: Option<usize>,
) -> FeedOutcome {
    let mut out = FeedOutcome { records_accepted: 0, records_rejected: 0, lines_seen: 0, pages_read: 0,
        reached_eof: false, coverage: Coverage::Partial };
    if !matches!(source, Source::Claude | Source::Codex | Source::Pi | Source::OpenCode | Source::Agy) {
        out.coverage = Coverage::Unavailable(UNSUPPORTED_SOURCE);
        return out;
    }
    // An unparseable stored cursor is treated as no cursor: a fresh read is idempotent.
    let (mut cursor, mut line) = match memory.agent_feed_cursor_get(source, session_id, actor_id) {
        Err(_) => { out.coverage = Coverage::Unavailable(STORE_UNAVAILABLE); return out; }
        Ok(None) => (None, 0),
        Ok(Some(stored)) => match serde_json::from_str::<Value>(&stored.reader_cursor) {
            Ok(v) if v.is_object() => (Some(v), stored.next_line),
            _ => (None, 0),
        },
    };
    let mut parser = extractor(source, session_id, actor_id);
    // Partial trailing line of the previous page: in memory only, never persisted.
    let mut carry = String::new();
    if let Some(part) = pending.take() {
        // A native cursor validates the entire prefix before we can join any
        // new bytes. A rewrite takes the same reset path as a stale disk cursor.
        cursor = Some(part.cursor);
        line = part.line;
        carry = part.text.into_string();
    }
    let mut advanced = false;
    let mut reset = false;
    loop {
        if out.pages_read >= max_pages {
            if !carry.is_empty() {
                match (cursor, available) {
                    (Some(cursor), Some(space)) if carry.len() <= MAX_PARTIAL_BYTES => {
                        // If other streams fill the budget, drop this fragment and
                        // retry from the aligned cursor next tick, without a file edit.
                        if carry.len() <= space {
                            *pending = Some(PartialLine { cursor, line, text: carry.into_boxed_str(), seen_ms: now_ms });
                        }
                    }
                    _ if !advanced => out.coverage = Coverage::Stalled,
                    _ => {}
                }
            }
            return out;
        }
        // No Memory lock is held here: the reader may be slow.
        let page = match reader.read(session_id, actor_id, cursor.clone(), PAGE_CHARS) {
            Ok(page) => page,
            Err(error) if cursor.is_some() && !reset && stale_cursor(&error) => {
                reset = true;
                cursor = None;
                line = 0;
                carry.clear();
                advanced = false;
                parser = extractor(source, session_id, actor_id);
                continue;
            }
            Err(_) => { out.coverage = Coverage::Unavailable(READER_UNAVAILABLE); return out; }
        };
        match page["state"].as_str() {
            Some("limited") => { out.coverage = Coverage::Limited; return out; }
            Some("available" | "empty") => {}
            _ => { out.coverage = Coverage::Unavailable(READER_UNAVAILABLE); return out; }
        }
        let next = page["next"].clone();
        let (Some(content), Some(eof)) = (page["content"].as_str(), page["eof"].as_bool()) else {
            out.coverage = Coverage::Unavailable(READER_UNAVAILABLE);
            return out;
        };
        // A page that is neither the last nor resumable could loop forever.
        if !eof && !next.is_object() {
            out.coverage = Coverage::Unavailable(READER_UNAVAILABLE);
            return out;
        }
        out.pages_read += 1;
        carry.push_str(content);
        if let Some(end) = carry.rfind('\n') {
            let tail = carry.split_off(end + 1);
            let complete = std::mem::replace(&mut carry, tail);
            for text in complete.split_terminator('\n') {
                if let Ok(raw) = serde_json::from_str::<Value>(text) {
                    for (index, record) in parser.push(&raw).into_iter().enumerate() {
                        // A line can carry several results (parallel tool calls). Each needs its own
                        // key: a shared one would let first-write-wins swallow evidence while the
                        // outcome still counted it as accepted.
                        let Some(sequence) = record_sequence(line, index) else {
                            out.records_rejected += 1;
                            continue;
                        };
                        let input = AgentDigestInput {
                            pointer: SourcePointer { source, session_id: session_id.to_owned(),
                                actor_id: actor_id.map(str::to_owned), call_id: record.call_id.clone(), sequence },
                            timestamp_ms: now_ms,
                            record,
                        };
                        // Each insert takes the lock briefly; nothing is held between records.
                        match memory.agent_store_insert(&input, now_ms, policy) {
                            Ok(()) => out.records_accepted += 1,
                            Err(error) if error == INVALID_INPUT => out.records_rejected += 1,
                            Err(_) => { out.coverage = Coverage::Unavailable(STORE_UNAVAILABLE); return out; }
                        }
                    }
                }
                line += 1;
                out.lines_seen += 1;
            }
        }
        if eof {
            out.reached_eof = true;
            out.coverage = Coverage::Complete;
            return out;
        }
        if carry.is_empty() {
            let aligned = FeedCursor { next_line: line, reader_cursor: next.to_string(), updated_at: now_ms };
            if memory.agent_feed_cursor_set(source, session_id, actor_id, &aligned).is_err() {
                out.coverage = Coverage::Unavailable(STORE_UNAVAILABLE);
                return out;
            }
            advanced = true;
        }
        cursor = Some(next);
    }
}

/// Records past the first on one line live in a range no line index can reach.
const EXTRA_BASE: u64 = 1 << 40;
const MAX_RECORDS_PER_LINE: u64 = 256;

/// The first record of a line keeps the line index as its sequence; the others get a distinct,
/// deterministic key so a re-read maps each result to the same row. `None` means the line carried
/// more results than the key space allows (counted as rejected, never silently dropped).
fn record_sequence(line: u64, index: usize) -> Option<u64> {
    let index = u64::try_from(index).ok()?;
    if index == 0 { return Some(line); }
    if index >= MAX_RECORDS_PER_LINE { return None; }
    EXTRA_BASE.checked_add(line.checked_mul(MAX_RECORDS_PER_LINE)?)?.checked_add(index)
}

#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod worker_tests;
