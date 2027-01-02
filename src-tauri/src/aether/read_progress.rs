//! One model turn's completed transcript pages and local file reads.
use super::{Aether, Call};
use crate::assistant::lookups::local::{self, FileStamp};
use crate::pi_transcript::Cursor;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Soft per-turn ceiling on read-only `git`/`git_status` calls (resets after any mutating tool) to stop
/// runaway 27-46x git fan-out loops on status/recall turns while leaving plenty of room for normal inspection.
const MAX_GIT_READS_PER_TURN: usize = 12;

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
    /// Completed read-only `git`, `git_status`, `search`, and `list_dir` calls (exact normalized args).
    /// Cleared whenever any non-read-only tool executes.
    snapshots: HashSet<String>,
    /// Completed read-only `git`/`git_status` calls since the last mutating action in this turn.
    git_reads: usize,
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

fn norm_folder(raw: &str) -> String {
    raw.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Normalized key for repeatable local read-only snapshots (`git`, `git_status`, `search`, `list_dir`).
/// `git_status` with `fetch: true` is intentionally excluded because it queries the network.
fn snapshot_key(call: &Call) -> Option<String> {
    match call.tool.as_str() {
        "git" => Some(format!(
            "git|{}|{}",
            norm_folder(&call.text("folder")),
            call.args.get("args").map(Value::to_string).unwrap_or_default()
        )),
        "git_status" => {
            if call.args.get("fetch").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let include_prs = call.args.get("includePrs").and_then(Value::as_bool).unwrap_or(false);
            Some(format!("git_status|{}|{include_prs}", norm_folder(&call.text("folder"))))
        }
        "search" => Some(format!(
            "search|{}|{}|{}|{}",
            norm_folder(&call.text("folder")),
            call.text("path").trim().replace('\\', "/"),
            call.text("pattern").trim().to_lowercase(),
            call.text("after").trim(),
        )),
        "list_dir" => Some(format!(
            "list_dir|{}|{}|{}",
            norm_folder(&call.text("folder")),
            call.text("path").trim().replace('\\', "/"),
            call.args.get("skip").and_then(Value::as_u64).unwrap_or(0),
        )),
        _ => None,
    }
}

fn is_local_git_read(call: &Call) -> bool {
    call.tool == "git"
        || (call.tool == "git_status" && call.args.get("fetch").and_then(Value::as_bool) != Some(true))
}

impl ReadProgress {
    pub(super) fn already_read(&self, call: &Call) -> bool {
        if let Some(key) = ranged_key(call) { return self.ranged.contains(&key); }
        if is_local_git_read(call) && self.git_reads >= MAX_GIT_READS_PER_TURN {
            return true;
        }
        if let Some(key) = snapshot_key(call) {
            if self.snapshots.contains(&key) { return true; }
        }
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
        // A non-read action can change plain file contents or git/search state, even if it fails after making some changes.
        if !super::READ_ONLY_TOOLS.contains(&call.tool.as_str()) && !super::research::is_web_tool(&call.tool)
            && !encoded.starts_with("refused: ") {
            self.plain.clear();
            self.snapshots.clear();
            self.git_reads = 0;
        }
        if let Some(key) = snapshot_key(call) {
            let refused = encoded.starts_with("refused: ") || encoded.starts_with("failed: ");
            let ok = if refused {
                false
            } else if is_local_git_read(call) {
                match serde_json::from_str::<Value>(encoded) {
                    Ok(v) => v["state"] != "unavailable" && v["exitCode"].as_i64().is_none_or(|c| c == 0),
                    Err(_) => encoded.contains("[fresh RAM cache"),
                }
            } else {
                !encoded.contains("\nrefused: ")
            };
            if ok {
                let inserted = self.snapshots.insert(key);
                if inserted && is_local_git_read(call) {
                    self.git_reads += 1;
                }
            }
            return;
        }
        let Some(page) = Page::from_call(call) else { return };
        let Ok(result) = serde_json::from_str::<Value>(encoded) else { return };
        if (result["content"].is_string() || result["rows"].is_array()) && result["state"] != "unavailable" {
            self.pages.push(page);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn duplicate_git_search_and_list_dir_reads_are_deduped_and_capped_until_mutation() {
        let mut progress = ReadProgress::default();
        let search = Call { tool: "search".into(), args: json!({"folder": "C:\\repo\\", "pattern": "AuthToken"}) };
        let search_same = Call { tool: "search".into(), args: json!({"folder": "c:/repo", "pattern": "authtoken"}) };
        assert!(!progress.already_read(&search));
        progress.record(&search, "src/auth.rs:10: AuthToken");
        assert!(progress.already_read(&search_same));

        let dir = Call { tool: "list_dir".into(), args: json!({"folder": "C:/repo", "path": "src"}) };
        progress.record(&dir, "main.rs\nlib.rs");
        assert!(progress.already_read(&dir));

        let gs = Call { tool: "git_status".into(), args: json!({"folder": "C:/repo"}) };
        progress.record(&gs, r#"{"origin":"local:git","state":"available"}"#);
        assert!(progress.already_read(&gs));
        // Explicit fetch:true is never blocked by the local dedup cache.
        let gs_fetch = Call { tool: "git_status".into(), args: json!({"folder": "C:/repo", "fetch": true}) };
        assert!(!progress.already_read(&gs_fetch));

        // Distinct git calls cap at MAX_GIT_READS_PER_TURN to stop 27-46x git loops.
        for i in 1..MAX_GIT_READS_PER_TURN {
            let call = Call { tool: "git".into(), args: json!({"folder": "C:/repo", "args": ["show", format!("c{i}")]}) };
            assert!(!progress.already_read(&call), "call {i} should still run");
            progress.record(&call, r#"{"origin":"local:git","state":"available","exitCode":0}"#);
        }
        let over_cap = Call { tool: "git".into(), args: json!({"folder": "C:/repo", "args": ["log", "-n", "1"]}) };
        assert!(progress.already_read(&over_cap), "git fan-out past cap must be braked");

        // A mutating call clears snapshot dedup and resets the per-turn git cap.
        progress.record(&Call { tool: "edit_file".into(), args: json!({"folder": "C:/repo", "path": "a.rs"}) }, "ok");
        assert!(!progress.already_read(&search_same));
        assert!(!progress.already_read(&over_cap));
    }
}
