//! The reading brake of one turn (odd/tasks/aether-mcp-native.md T16, S15): a session read page after page costs a whole
//! model step per page and rarely answers anything; its index and its search do. The turn lets a session's first
//! `PAGES_PER_SESSION` plain pages run; after that the call is not run and the model is told the better path. The
//! envelope loop and the native host count with this one type and say it with this one sentence.
use super::{read_progress::bare_session_id, Aether, Call};
use serde_json::Value;

/// Plain pages of one session a turn may read before the index or a search is the only way left.
pub(super) const PAGES_PER_SESSION: usize = 3;
/// The remaining-calls note shows only when this many or fewer are left: a longer countdown would cost every prompt.
pub(super) const NOTE_WHEN_LEFT: usize = 3;

#[derive(PartialEq)]
struct Reader {
    source: String,
    session_id: String,
    actor_id: Value,
}

#[derive(Default)]
pub(super) struct PageBrake(Vec<Reader>);

/// Who a plain page belongs to, or `None` when the call is not one: the index and a search are the recommended path and
/// never count (their repeats are `ReadProgress`'s), nor does any other tool.
fn reader(call: &Call) -> Option<Reader> {
    if call.tool != "session_read" || call.args["view"] == "index" { return None; }
    if call.args["query"].as_str().is_some_and(|query| !query.trim().is_empty()) { return None; }
    Some(Reader {
        source: Aether::asked_source(call).ok()?.to_owned(),
        session_id: bare_session_id(&call.text("sessionId")).trim().to_lowercase(),
        actor_id: call.args["actorId"].clone(),
    }).filter(|reader| !reader.session_id.is_empty())
}

/// What a skipped page answers (the envelope loop and the native host say the same). `id` is already cleaned by the caller.
pub(super) fn not_run(id: &str) -> String {
    format!("session_read -> not run: {PAGES_PER_SESSION} pages of session {id} were already read this turn; use \"view\":\"index\" with \"kinds\", or \"query\", or answer with what you have.")
}

/// The short line that closes a step's results when the turn is about to run out (`left` calls or steps remain), `None`
/// before that. `unit` is what the budget counts.
pub(super) fn left_note(left: usize, unit: &str) -> Option<String> {
    (left <= NOTE_WHEN_LEFT).then(|| match left {
        0 => format!("[AETHER: no {unit} left this turn: answer with what you have.]"),
        1 => format!("[AETHER: 1 {} left this turn: answer with what you have unless one more read is essential.]", unit.trim_end_matches('s')),
        n => format!("[AETHER: {n} {unit} left this turn: answer with what you have unless one more read is essential.]"),
    })
}

impl PageBrake {
    /// The id `call` reads, when the turn already read `PAGES_PER_SESSION` plain pages of that session.
    pub(super) fn blocked(&self, call: &Call) -> Option<String> {
        let reader = reader(call)?;
        (self.0.iter().filter(|seen| **seen == reader).count() >= PAGES_PER_SESSION).then_some(reader.session_id)
    }

    /// Counts a plain page only once it came back (a refusal, a missing session and an unavailable store are retryable and
    /// cost the model nothing it could have used): the same test `ReadProgress` applies.
    pub(super) fn record(&mut self, call: &Call, encoded: &str) {
        let Some(reader) = reader(call) else { return };
        let Ok(result) = serde_json::from_str::<Value>(encoded) else { return };
        if (result["content"].is_string() || result["rows"].is_array()) && result["state"] != "unavailable" { self.0.push(reader); }
    }
}
