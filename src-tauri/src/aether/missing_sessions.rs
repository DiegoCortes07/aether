//! The sessions of one turn that no store knew (odd/tasks/aether-haiku-latency-live-detection.md S2).
//!
//! `session_read` already asks every store for an id the asked one does not have (`session_tool_routed`), so a
//! "session not found" is the answer of all of them. A model that gets it tends to ask again for the same id, with
//! another view or another source: every try costs a whole model step and answers the same. The turn remembers the id
//! and does not run the read again; `think` tells the model why, and ends the tool steps when a reply holds nothing else.
use super::{read_progress::bare_session_id, Call};
use serde_json::Value;

#[derive(Default)]
pub(super) struct MissingSessions(Vec<String>);

/// The id as one spelling: a store prefix (`claude:`), case and spaces do not make it another session.
fn key(call: &Call) -> Option<String> {
    // A machine of the user is another place: what this PC does not have may be there.
    if call.tool != "session_read" || !call.text("machine").is_empty() { return None; }
    let id = bare_session_id(&call.text("sessionId")).trim().to_lowercase();
    (!id.is_empty()).then_some(id)
}

/// What a read of an id that no store has answers (the envelope loop and the native host say the same): it points to the
/// session finder, not to paging the whole list. `id` is already cleaned by the caller.
pub(super) fn not_run(id: &str) -> String {
    format!("session_read -> not run: no store has session `{id}` in this PC (session not found earlier this turn, every store was asked). Do not ask for it again: search for it with session_list {{\"query\":\"<words from the question>\"}} (filters: query, folder, sinceHoursAgo) instead of paging the list, look in a machine of the user with \"machine\", or answer with what you have.")
}

impl MissingSessions {
    /// The id `call` reads, when no store had it earlier in this turn.
    pub(super) fn blocked(&self, call: &Call) -> Option<String> {
        key(call).filter(|id| self.0.contains(id))
    }

    /// Remembers an id every store answered "session not found" for. Any other answer (a page, an unavailable store, a
    /// refused argument) is not about the id and stays retryable.
    pub(super) fn record(&mut self, call: &Call, text: &str) {
        let Some(id) = key(call) else { return };
        let missing = serde_json::from_str::<Value>(text).is_ok_and(|v| v["error"] == "session not found");
        if missing && !self.0.contains(&id) { self.0.push(id); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(id: &str, source: &str) -> Call {
        Call { tool: "session_read".into(), args: serde_json::json!({"source": source, "sessionId": id, "view": "index"}) }
    }

    #[test]
    fn a_session_no_store_knew_is_blocked_whatever_the_source_prefix_view_or_case() {
        let mut missing = MissingSessions::default();
        assert_eq!(missing.blocked(&read("live-1", "pi")), None);
        missing.record(&read("live-1", "pi"), r#"{"error":"session not found"}"#);
        assert_eq!(missing.blocked(&read("live-1", "claude")).as_deref(), Some("live-1"));
        assert_eq!(missing.blocked(&read("claude:LIVE-1 ", "claude")).as_deref(), Some("live-1"));
        let tail = Call { tool: "session_read".into(), args: serde_json::json!({"source": "pi", "sessionId": "live-1", "tail": true}) };
        assert!(missing.blocked(&tail).is_some());
        assert_eq!(missing.blocked(&read("live-2", "pi")), None, "another id is still read");
        let far = Call { tool: "session_read".into(), args: serde_json::json!({"machine": "lab", "sessionId": "live-1"}) };
        assert_eq!(missing.blocked(&far), None, "a machine of the user may have it");
    }

    #[test]
    fn only_a_not_found_answer_settles_an_id() {
        let mut missing = MissingSessions::default();
        for text in [r#"{"state":"unavailable","reason":"store_unavailable"}"#, r#"{"error":"unsupported source argument: tail"}"#, r#"{"state":"ok","content":"x"}"#, "refused: id", "not json"] {
            missing.record(&read("s1", "pi"), text);
        }
        assert_eq!(missing.blocked(&read("s1", "pi")), None);
        let list = Call { tool: "session_list".into(), args: serde_json::json!({"sessionId": "s1"}) };
        missing.record(&list, r#"{"error":"session not found"}"#);
        assert_eq!(missing.blocked(&read("s1", "pi")), None, "only session_read reads one session");
        assert_eq!(missing.blocked(&list), None);
    }
}
