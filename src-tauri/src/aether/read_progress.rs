//! One model turn's completed transcript pages and local file reads.
use super::{Aether, Call};
use crate::assistant::lookups::local::{self, FileStamp};
use crate::pi_transcript::Cursor;
use serde_json::Value;
use std::collections::HashMap;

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
    plain: HashMap<String, (FileStamp, u64)>,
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
        Page::from_call(call).is_some_and(|page| self.pages.contains(&page))
    }

    pub(super) fn plain_candidate(&self, call: &Call) -> bool {
        call.tool == "read_file" && !local::is_ranged(&call.args) && self.plain.contains_key(&call.args.to_string())
    }

    pub(super) fn revalidate_plain(call: &Call, aether: &Aether) -> Option<FileStamp> {
        local::validated_stamp(&call.text("folder"), &call.text("path"), &aether.known_projects())
    }

    /// A changed or unknown file is dispatched normally; only an unchanged read reuses its outcome fingerprint.
    pub(super) fn unchanged_plain(&mut self, call: &Call, current: Option<&FileStamp>) -> Option<u64> {
        let key = call.args.to_string();
        let (previous, outcome) = self.plain.get(&key)?;
        if current == Some(previous) { return Some(*outcome); }
        self.plain.remove(&key);
        None
    }

    pub(super) fn record_plain(&mut self, call: &Call, stamp: Option<FileStamp>, text: &str) {
        if let Some(stamp) = stamp {
            self.plain.insert(call.args.to_string(), (stamp, super::turn_progress::outcome_fingerprint(text, false)));
        } else if self.plain_candidate(call) {
            self.plain.remove(&call.args.to_string());
        }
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
