//! One model turn's completed transcript pages and local file reads.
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
pub(super) struct ReadProgress {
    pages: Vec<Page>,
    ranged: Vec<String>,
    plain: Vec<String>,
}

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
        if let Some(key) = ranged_key(call) { return self.ranged.contains(&key); }
        if call.tool == "read_file" { return self.plain.contains(&call.args.to_string()); }
        Page::from_call(call).is_some_and(|page| self.pages.contains(&page))
    }

    /// Validation errors and unavailable reads are retryable unless the cursor itself is invalid.
    pub(super) fn record(&mut self, call: &Call, encoded: &str) {
        if let Some(key) = ranged_key(call) {
            // A page, or a refusal that retrying cannot change (a stale or invalid cursor); other refusals are retryable.
            let result = serde_json::from_str::<Value>(encoded).unwrap_or(Value::Null);
            let settled = result["state"] == "ok" || matches!(result["reason"].as_str(), Some("stale_cursor" | "invalid_cursor"));
            if settled && !self.ranged.contains(&key) { self.ranged.push(key); }
            return;
        }
        if call.tool == "read_file" {
            // The local lookup puts its refusal inside the heading, while a dispatch guard refuses without a heading.
            // If file content itself looks like a refusal, leave the read retryable rather than cache a possible failure.
            if encoded.strip_prefix("### lookup 1 (read_file ").and_then(|result| result.split_once(")\n"))
                .is_some_and(|(_, body)| !body.starts_with("refused: ")) {
                let key = call.args.to_string();
                if !self.plain.contains(&key) { self.plain.push(key); }
            }
            return;
        }
        // A non-read action can change plain file contents, even if it fails after making some changes.
        if !super::READ_ONLY_TOOLS.contains(&call.tool.as_str()) && !super::research::is_web_tool(&call.tool)
            && !encoded.starts_with("refused: ") {
            self.plain.clear();
        }
        let Some(page) = Page::from_call(call) else { return };
        let Ok(result) = serde_json::from_str::<Value>(encoded) else { return };
        if (result["content"].is_string() || result["rows"].is_array()) && result["state"] != "unavailable" {
            self.pages.push(page);
        }
    }
}
