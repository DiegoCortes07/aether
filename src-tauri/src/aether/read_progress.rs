//! One model turn's completed transcript reads. Page size changes the budget, not the starting page.
use super::{Aether, Call};
use crate::pi_transcript::Cursor;
use serde_json::Value;

pub(super) fn bare_session_id(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

pub(super) fn pi_cursor(call: &Call) -> Result<Option<Cursor>, String> {
    match call.args.get("cursor") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|_| "invalid cursor".into()),
    }
}

#[derive(PartialEq)]
struct Page {
    source: String,
    session_id: String,
    actor_id: Value,
    cursor: Value,
    tail: bool,
    /// What a navigable reading asked for (`view`, `at`, `query`, `fromTs`, `toTs`): the index, a search and a later
    /// entry of one session are different reads.
    navigation: Vec<Value>,
}

#[derive(Default)]
pub(super) struct ReadProgress(Vec<Page>, Vec<String>);

impl Page {
    fn from_call(call: &Call) -> Option<Self> {
        if call.tool != "session_read" { return None; }
        let source = Aether::asked_source(call).ok()?;
        let tail = match call.args.get("tail") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(tail)) => *tail,
            _ => return None,
        };
        let cursor = if source == "pi" {
            serde_json::json!(pi_cursor(call).ok()?)
        } else {
            call.args["cursor"].clone()
        };
        Some(Self {
            source: source.into(),
            session_id: bare_session_id(&call.text("sessionId")).trim().into(),
            actor_id: call.args["actorId"].clone(),
            cursor,
            tail,
            navigation: ["view", "at", "atChar", "query", "fromTs", "toTs", "kinds"].iter().map(|key| call.args[*key].clone()).collect(),
        })
    }
}

/// A ranged/cursor `read_file` call, by its exact arguments: asking again gets the same answer, so it is no progress.
fn ranged_key(call: &Call) -> Option<String> {
    (call.tool == "read_file" && crate::assistant::lookups::local::is_ranged(&call.args)).then(|| call.args.to_string())
}

impl ReadProgress {
    pub(super) fn already_read(&self, call: &Call) -> bool {
        ranged_key(call).is_some_and(|key| self.1.contains(&key)) || Page::from_call(call).is_some_and(|page| self.0.contains(&page))
    }

    /// Only a returned page establishes progress. Validation errors and unavailable stores are retryable.
    pub(super) fn record(&mut self, call: &Call, encoded: &str) {
        if let Some(key) = ranged_key(call) {
            // A page, or a refusal that retrying cannot change (a stale or invalid cursor); other refusals are retryable.
            let result = serde_json::from_str::<Value>(encoded).unwrap_or(Value::Null);
            let settled = result["state"] == "ok" || matches!(result["reason"].as_str(), Some("stale_cursor" | "invalid_cursor"));
            if settled && !self.1.contains(&key) { self.1.push(key); }
            return;
        }
        let Some(page) = Page::from_call(call) else { return };
        let Ok(result) = serde_json::from_str::<Value>(encoded) else { return };
        if (result["content"].is_string() || result["rows"].is_array()) && result["state"] != "unavailable" {
            self.0.push(page);
        }
    }
}
