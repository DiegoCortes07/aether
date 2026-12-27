//! The feed coverage as it travels in `Response::Status.feed`: fixed words, bounded, sanitized.
//! The observer owns the only feed worker; this is how a client (the terminal) learns what it last saw.
//! Read-only: nothing here reads a source or touches a cursor, and no reason text from a failed stream
//! crosses the wire, only its status word.
use crate::agent_feed::{schedule::{Source, StreamKey}, worker::CoverageSnapshot, Coverage};
use serde::{Deserialize, Serialize};
use std::sync::PoisonError;

/// Most streams one `Status` carries (the frame budget never decides this).
pub(crate) const MAX_STREAMS: usize = 256;
/// Longest session or actor id, in characters, after sanitizing.
pub(crate) const MAX_ID_CHARS: usize = 128;
/// Fixed text a client gives a stream the observer reported as unavailable.
pub(crate) const UNAVAILABLE_TEXT: &str = "Agent feed unavailable (reported by the observer)";

const SOURCES: [(Source, &str); 5] = [
    (Source::Claude, "claude"), (Source::Codex, "codex"), (Source::Pi, "pi"),
    (Source::OpenCode, "opencode"), (Source::Agy, "agy"),
];
const STATUSES: [&str; 5] = ["complete", "partial", "limited", "stalled", "unavailable"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FeedStream {
    pub source: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    pub status: String,
}

fn clean(id: &str) -> String {
    id.chars().filter(|c| !c.is_control()).take(MAX_ID_CHARS).collect()
}

fn status_word(coverage: &Coverage) -> &'static str {
    match coverage {
        Coverage::Complete => STATUSES[0], Coverage::Partial => STATUSES[1], Coverage::Limited => STATUSES[2],
        Coverage::Stalled => STATUSES[3], Coverage::Unavailable(_) => STATUSES[4],
    }
}

// Scheduler order groups streams by source. Allocate one slot per source per
// round, redistributing unused slots, then keep each source's original order.
fn quotas(snapshot: &[(StreamKey, Coverage)]) -> [usize; SOURCES.len()] {
    if snapshot.len() <= MAX_STREAMS { return [MAX_STREAMS; SOURCES.len()]; }
    let mut counts = [0; SOURCES.len()];
    for (key, _) in snapshot {
        if let Some(i) = SOURCES.iter().position(|(source, _)| *source == key.source) {
            counts[i] += 1;
        }
    }
    let mut slots = [0; SOURCES.len()];
    let mut remaining = MAX_STREAMS;
    while remaining > 0 {
        let before = remaining;
        for (slot, count) in slots.iter_mut().zip(counts) {
            if *slot < count && remaining > 0 {
                *slot += 1;
                remaining -= 1;
            }
        }
        if remaining == before { break; }
    }
    slots
}

/// At most `MAX_STREAMS` streams of the five known sources, ids sanitized.
pub(crate) fn to_wire(snapshot: &[(StreamKey, Coverage)]) -> Vec<FeedStream> {
    let mut slots = quotas(snapshot);
    snapshot.iter().filter_map(|(key, coverage)| {
        let i = SOURCES.iter().position(|(source, _)| *source == key.source)?;
        if slots[i] == 0 { return None; }
        slots[i] -= 1;
        Some(FeedStream {
            source: SOURCES[i].1.to_owned(), session: clean(&key.session_id),
            actor: key.actor_id.as_deref().map(clean), status: status_word(coverage).to_owned(),
        })
    }).take(MAX_STREAMS).collect()
}

/// What the peer sent, back as the snapshot AETHER reads. An unknown source or status is skipped, never
/// guessed; the count is bounded again here because the peer is not trusted.
pub(crate) fn from_wire(streams: &[FeedStream]) -> Vec<(StreamKey, Coverage)> {
    streams.iter().filter_map(|s| {
        let (source, _) = SOURCES.iter().find(|(_, name)| *name == s.source)?;
        let coverage = match STATUSES.iter().position(|w| *w == s.status)? {
            0 => Coverage::Complete, 1 => Coverage::Partial, 2 => Coverage::Limited,
            3 => Coverage::Stalled, _ => Coverage::Unavailable(UNAVAILABLE_TEXT),
        };
        Some((StreamKey { source: *source, session_id: clean(&s.session), actor_id: s.actor.as_deref().map(clean) }, coverage))
    }).take(MAX_STREAMS).collect()
}

/// Copies the shared snapshot under its lock and releases it before anything is serialized or sent.
pub(crate) fn read(snapshot: &CoverageSnapshot) -> Vec<FeedStream> {
    let copy = snapshot.lock().unwrap_or_else(PoisonError::into_inner).clone();
    to_wire(&copy)
}

#[cfg(test)]
mod tests;
