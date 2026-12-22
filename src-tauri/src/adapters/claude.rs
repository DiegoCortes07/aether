//! Claude Code adapter: turns hook payloads (POSTed by `type: "http"` hooks) into `AgentEvent`s.

use crate::model::{normalize_agent_id, Agent, AgentEvent, Kind, Status};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;

const MAX_DETAIL_CHARS: usize = 160;
const MAX_PROMPT_CHARS: usize = 4000;
/// Safety valve so unmatched PreToolUse events can never grow the map without bound.
const MAX_PENDING_STARTS: usize = 1000;
/// `tool_input` keys that make a useful one-line description, in priority order.
const DETAIL_KEYS: [&str; 7] = ["command", "file_path", "path", "pattern", "url", "query", "notebook_path"];

#[derive(Default)]
pub struct ClaudeAdapter {
    /// tool_use_id -> start timestamp, used to compute tool durations.
    starts: Mutex<HashMap<String, u64>>,
}

impl ClaudeAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Same as [`normalize_with`](Self::normalize_with) with prompt text switched off.
    pub fn normalize(&self, payload: &Value, now_ms: u64) -> Option<AgentEvent> {
        self.normalize_with(payload, now_ms, false)
    }

    /// `capture_text` keeps the prompt text; the app always passes true (there is no user switch).
    pub fn normalize_with(&self, payload: &Value, now_ms: u64, capture_text: bool) -> Option<AgentEvent> {
        let name = payload.get("hook_event_name")?.as_str()?;
        let session = payload.get("session_id")?.as_str()?;
        let kind = match name {
            "SessionStart" => Kind::SessionStart,
            "SessionEnd" => Kind::SessionEnd,
            "UserPromptSubmit" => Kind::Prompt,
            "PreToolUse" => Kind::ToolStart,
            "PostToolUse" | "PostToolUseFailure" => Kind::ToolEnd,
            "PermissionRequest" => Kind::PermissionRequest,
            "SubagentStart" => Kind::SubagentStart,
            "SubagentStop" => Kind::SubagentEnd,
            "Stop" => Kind::TurnEnd,
            "StopFailure" => Kind::Error,
            _ => return None,
        };

        let tool_use_id = str_field(payload, "tool_use_id");
        let mut ev = AgentEvent::new(Agent::Claude, session, now_ms, kind);
        // Hooks that fire inside a sub-agent carry its id and kind. SubagentStart/Stop are about the
        // sub-agent from the parent's point of view, so they stay on the parent's side.
        if !matches!(kind, Kind::SubagentStart | Kind::SubagentEnd) {
            if let Some(id) = str_field(payload, "agent_id") {
                ev.actor_id = Some(normalize_agent_id(&id));
                ev.actor = Some(str_field(payload, "agent_type").unwrap_or_else(|| "subagent".to_owned()));
            }
        }
        ev.project = str_field(payload, "cwd");
        ev.model = str_field(payload, "model");
        // Documented as `effort.level` (low/medium/high/xhigh/max); absent when the model has none.
        ev.effort = payload
            .pointer("/effort/level")
            .and_then(Value::as_str)
            .filter(|l| !l.is_empty())
            .map(|l| l.chars().take(20).collect());

        if kind == Kind::PermissionRequest { ev.confidence = Some(crate::model::Confidence::Native); }
        match kind {
            Kind::ToolStart | Kind::ToolEnd | Kind::PermissionRequest => {
                ev.tool = str_field(payload, "tool_name");
                if capture_text {
                    ev.detail = payload.get("tool_input").and_then(describe_input);
                    ev.text = match name {
                        "PreToolUse" => payload.get("tool_input"),
                        "PostToolUse" => payload.get("tool_response"),
                        "PostToolUseFailure" => payload.get("error"),
                        _ => None,
                    }.and_then(summarize_payload);
                }
                ev.call_id = tool_use_id.clone();
            }
            Kind::SubagentStart | Kind::SubagentEnd => {
                ev.tool = str_field(payload, "agent_type");
                ev.call_id = str_field(payload, "agent_id");
            }
            Kind::Prompt if capture_text => {
                ev.text = payload.get("prompt").and_then(Value::as_str).map(clean_prompt);
            }
            // The answer the turn stopped on, when the hook carries it: whether it ends asking the user.
            Kind::TurnEnd => {
                let last = payload.get("last_assistant_message").and_then(Value::as_str);
                ev.asks = last.is_some_and(crate::model::asks_user);
                ev.measured = last.and_then(crate::measure::Measured::answer);
            }
            _ => {}
        }

        match name {
            "PreToolUse" => {
                ev.status = Some(Status::Pending);
                if let Some(id) = tool_use_id {
                    let mut starts = self.starts.lock().unwrap();
                    if starts.len() >= MAX_PENDING_STARTS {
                        starts.clear();
                    }
                    starts.insert(id, now_ms);
                }
            }
            "PostToolUse" | "PostToolUseFailure" => {
                ev.status = Some(if name == "PostToolUse" {
                    Status::Ok
                } else {
                    Status::Error
                });
                if let Some(id) = tool_use_id {
                    let started = self.starts.lock().unwrap().remove(&id);
                    ev.duration_ms = started.map(|s| now_ms.saturating_sub(s));
                }
            }
            "StopFailure" => ev.status = Some(Status::Error),
            _ => {}
        }
        Some(ev)
    }
}

// Drop opaque provider blocks and keys rather than turning them into conversation text.
fn safe_payload(value: &Value) -> Option<Value> {
    match value {
        Value::Object(map) => {
            if matches!(map.get("type").and_then(Value::as_str), Some("thinking" | "redacted_thinking" | "image" | "image_url")) {
                return None;
            }
            Some(Value::Object(map.iter().filter_map(|(key, value)| {
                if matches!(key.as_str(), "thinking" | "signature" | "image" | "image_url") {
                    None
                } else {
                    safe_payload(value).map(|v| (key.clone(), v))
                }
            }).collect()))
        }
        Value::Array(items) => Some(Value::Array(items.iter().filter_map(safe_payload).collect())),
        _ => Some(value.clone()),
    }
}

fn summarize_payload(value: &Value) -> Option<String> {
    let safe = safe_payload(value)?;
    let text = match safe {
        Value::String(s) => s,
        Value::Null => return None,
        other => serde_json::to_string(&other).ok()?,
    };
    Some(text.chars().take(MAX_PROMPT_CHARS).collect())
}

fn str_field(payload: &Value, key: &str) -> Option<String> {
    payload.get(key)?.as_str().map(str::to_owned)
}

/// One-line, length-capped description of a tool call. Never reads prompt text.
pub(crate) fn describe_input(input: &Value) -> Option<String> {
    let raw = DETAIL_KEYS
        .iter()
        .find_map(|k| input.get(*k)?.as_str())?;
    let base = truncate(raw);
    if input.get("command").is_none() {
        if let Some(delta) = diff_stat_input(input) {
            return Some(truncate(&format!("{base} ({delta})")));
        }
    }
    Some(base)
}

fn line_count(s: &str) -> usize {
    if s.is_empty() { 0 } else { s.lines().count().max(1) }
}

fn diff_stat_input(input: &Value) -> Option<String> {
    if let (Some(old), Some(new)) = (
        input.get("old_string").and_then(Value::as_str),
        input.get("new_string").and_then(Value::as_str),
    ) {
        return Some(format!("+{}/-{}", line_count(new), line_count(old)));
    }
    if let Some(edits) = input.get("edits").and_then(Value::as_array) {
        let mut added = 0usize;
        let mut removed = 0usize;
        for e in edits.iter().take(50) {
            if let Some(n) = e.get("new_string").and_then(Value::as_str) {
                added += line_count(n);
            }
            if let Some(o) = e.get("old_string").and_then(Value::as_str) {
                removed += line_count(o);
            }
        }
        if added > 0 || removed > 0 {
            return Some(format!("+{added}/-{removed}"));
        }
    }
    if let Some(content) = input.get("content").and_then(Value::as_str) {
        return Some(format!("+{}", line_count(content)));
    }
    None
}

/// Drops the `<pasted_content ...>` marker lines Claude Code wraps around pasted text and caps the length.
pub(crate) fn clean_prompt(s: &str) -> String {
    let cleaned: Vec<&str> = s
        .lines()
        .filter(|l| {
            let t = l.trim();
            !(t.starts_with("<pasted_content") || t.starts_with("</pasted_content"))
        })
        .collect();
    let joined = cleaned.join("\n");
    let joined = joined.trim();
    if joined.chars().count() <= MAX_PROMPT_CHARS {
        joined.to_owned()
    } else {
        let cut: String = joined.chars().take(MAX_PROMPT_CHARS - 1).collect();
        format!("{cut}…")
    }
}

fn truncate(s: &str) -> String {
    let s = s.lines().next().unwrap_or("");
    if s.chars().count() <= MAX_DETAIL_CHARS {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(MAX_DETAIL_CHARS - 1).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Agent, Status};
    use serde_json::json;

    fn base(event: &str) -> Value {
        json!({
            "session_id": "sess-1",
            "cwd": "C:\\Users\\dev\\agent-radar",
            "hook_event_name": event,
        })
    }

    fn with(event: &str, extra: Value) -> Value {
        let mut v = base(event);
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        v
    }

    #[test]
    fn synthetic_arguments_are_captured() {
        let e = ClaudeAdapter::new().normalize_with(&with("PreToolUse", json!({"tool_input":{"query":"synthetic argument"}})), 1, true).unwrap();
        assert!(e.text.unwrap_or_default().contains("synthetic argument"));
    }

    #[test]
    fn synthetic_ordinary_input_fields_are_preserved() {
        let input = json!({"data":{"city":"Lima"}, "model":"chair", "provider":"carpenter", "headers":["Title"]});
        let e = ClaudeAdapter::new().normalize_with(&with("PreToolUse", json!({"tool_input":input})), 1, true).unwrap();
        assert_eq!(serde_json::from_str::<Value>(e.text.as_deref().unwrap()).unwrap(), input);
    }

    #[test]
    fn synthetic_ordinary_response_data_is_preserved() {
        let response = json!({"data":"ordinary result"});
        let e = ClaudeAdapter::new().normalize_with(&with("PostToolUse", json!({"tool_response":response})), 1, true).unwrap();
        assert_eq!(serde_json::from_str::<Value>(e.text.as_deref().unwrap()).unwrap(), response);
    }

    #[test]
    fn synthetic_results_are_captured() {
        for result in [json!("synthetic result"), json!({"output":"synthetic result"}), json!(["synthetic result"])] {
            let e = ClaudeAdapter::new().normalize_with(&with("PostToolUse", json!({"tool_response": result})), 1, true).unwrap();
            assert!(e.text.unwrap_or_default().contains("synthetic result"));
        }
    }

    #[test]
    fn synthetic_failure_is_captured() {
        let e = ClaudeAdapter::new().normalize_with(&with("PostToolUseFailure", json!({"error":"synthetic failure"})), 1, true).unwrap();
        assert!(e.text.unwrap_or_default().contains("synthetic failure"));
    }

    #[test]
    fn synthetic_notebook_path_is_described() {
        let e = ClaudeAdapter::new().normalize_with(&with("PreToolUse", json!({"tool_name":"NotebookEdit", "tool_input":{"notebook_path":"example.ipynb"}})), 1, true).unwrap();
        assert_eq!(e.detail.as_deref(), Some("example.ipynb"));
    }

    #[test]
    fn capture_off_suppresses_tool_content_but_keeps_metadata() {
        let a = ClaudeAdapter::new();
        for name in ["PreToolUse", "PostToolUse", "PostToolUseFailure", "PermissionRequest"] {
            let e = a.normalize_with(&with(name, json!({"tool_name":"Edit", "tool_use_id":"id", "agent_id":"agent-child", "tool_input":{"file_path":"private-path", "content":"private-input"}, "tool_response":"private-result", "error":"private-error"})), 10, false).unwrap();
            assert_eq!(e.text, None);
            assert_eq!(e.detail, None);
            assert_eq!(e.call_id.as_deref(), Some("id"));
            assert_eq!(e.actor_id.as_deref(), Some("child"));
            assert!(!serde_json::to_string(&e).unwrap().contains("private-"));
        }
    }

    #[test]
    fn synthetic_payloads_are_unicode_bounded_and_opaque_blocks_omitted() {
        let a = ClaudeAdapter::new();
        let p = with("PostToolUse", json!({"tool_response":[{"type":"thinking","thinking":"hidden-thought"}, {"type":"image","data":"hidden-image"}, {"type":"text","text":"é".repeat(5000),"signature":"hidden-signature"}]}));
        let text = a.normalize_with(&p, 1, true).unwrap().text.unwrap();
        assert_eq!(text.chars().count(), 4000);
        assert!(!text.contains("hidden-"));
        let p = with("PreToolUse", json!({"tool_input":{"command":"echo ok", "signature":"hidden-signature"}}));
        let text = a.normalize_with(&p, 1, true).unwrap().text.unwrap();
        assert!(text.contains("echo ok"));
        assert!(!text.contains("hidden-signature"));
    }

    #[test]
    fn pre_tool_use_becomes_tool_start_with_command_detail() {
        let a = ClaudeAdapter::new();
        let p = with(
            "PreToolUse",
            json!({"tool_name": "Bash", "tool_use_id": "t1",
                   "tool_input": {"command": "cargo test", "description": "run tests"}}),
        );
        let e = a.normalize_with(&p, 1000, true).expect("event");
        assert_eq!(e.agent, Agent::Claude);
        assert_eq!(e.kind, Kind::ToolStart);
        assert_eq!(e.session_id, "sess-1");
        assert_eq!(e.tool.as_deref(), Some("Bash"));
        assert_eq!(e.detail.as_deref(), Some("cargo test"));
        assert_eq!(e.project.as_deref(), Some("C:\\Users\\dev\\agent-radar"));
        assert_eq!(e.ts, 1000);
        assert_eq!(e.status, Some(Status::Pending));
    }

    #[test]
    fn post_tool_use_reports_duration_from_matching_start() {
        let a = ClaudeAdapter::new();
        a.normalize(
            &with("PreToolUse", json!({"tool_name": "Read", "tool_use_id": "t9",
                "tool_input": {"file_path": "src/main.rs"}})),
            1000,
        );
        let e = a
            .normalize_with(
                &with("PostToolUse", json!({"tool_name": "Read", "tool_use_id": "t9",
                    "tool_input": {"file_path": "src/main.rs"}})),
                1750, true,
            )
            .expect("event");
        assert_eq!(e.kind, Kind::ToolEnd);
        assert_eq!(e.status, Some(Status::Ok));
        assert_eq!(e.duration_ms, Some(750));
        assert_eq!(e.detail.as_deref(), Some("src/main.rs"));
    }

    #[test]
    fn tool_events_carry_call_id_to_pair_start_and_end() {
        let a = ClaudeAdapter::new();
        let start = a
            .normalize(&with("PreToolUse", json!({"tool_name": "Bash", "tool_use_id": "abc"})), 1)
            .unwrap();
        let end = a
            .normalize(&with("PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "abc"})), 2)
            .unwrap();
        assert_eq!(start.call_id.as_deref(), Some("abc"));
        assert_eq!(end.call_id, start.call_id);
        let sub = a
            .normalize(&with("SubagentStart", json!({"agent_id": "ag1", "agent_type": "Explore"})), 3)
            .unwrap();
        assert_eq!(sub.call_id.as_deref(), Some("ag1"));
    }

    #[test]
    fn post_tool_use_failure_is_an_error_tool_end() {
        let a = ClaudeAdapter::new();
        let e = a
            .normalize(
                &with("PostToolUseFailure", json!({"tool_name": "Bash", "tool_use_id": "x"})),
                10,
            )
            .expect("event");
        assert_eq!(e.kind, Kind::ToolEnd);
        assert_eq!(e.status, Some(Status::Error));
        assert_eq!(e.duration_ms, None);
    }

    #[test]
    fn user_prompt_never_stores_prompt_text() {
        let a = ClaudeAdapter::new();
        let e = a
            .normalize(
                &with("UserPromptSubmit", json!({"prompt": "my secret prompt text"})),
                5,
            )
            .expect("event");
        assert_eq!(e.kind, Kind::Prompt);
        assert_eq!(e.detail, None);
        let serialized = serde_json::to_string(&e).unwrap();
        assert!(!serialized.contains("secret"));
    }

    #[test]
    fn prompt_text_is_kept_only_when_the_text_switch_is_on() {
        let a = ClaudeAdapter::new();
        let p = with("UserPromptSubmit", json!({"prompt": "fix the failing test"}));
        let off = a.normalize_with(&p, 1, false).unwrap();
        assert_eq!(off.text, None);
        assert!(!serde_json::to_string(&off).unwrap().contains("failing"));
        let on = a.normalize_with(&p, 1, true).unwrap();
        assert_eq!(on.text.as_deref(), Some("fix the failing test"));
    }

    #[test]
    fn prompt_text_drops_paste_markers_and_is_capped() {
        let a = ClaudeAdapter::new();
        let p = with("UserPromptSubmit", json!({"prompt": "look at this\n<pasted_content id=\"1\">\nerror: boom\n</pasted_content id=\"1\">"}));
        let t = a.normalize_with(&p, 1, true).unwrap().text.unwrap();
        assert_eq!(t, "look at this\nerror: boom");
        let big = with("UserPromptSubmit", json!({"prompt": "w".repeat(10_000)}));
        assert!(a.normalize_with(&big, 1, true).unwrap().text.unwrap().chars().count() <= 4000);
    }

    #[test]
    fn hooks_inside_a_subagent_carry_its_kind_and_id() {
        let a = ClaudeAdapter::new();
        let inside = with("PreToolUse", json!({"tool_name": "Bash", "tool_use_id": "t", "agent_id": "agent-abc123", "agent_type": "Explore"}));
        let e = a.normalize(&inside, 1).unwrap();
        assert_eq!(e.actor.as_deref(), Some("Explore"));
        assert_eq!(e.actor_id.as_deref(), Some("abc123"));
        // the orchestrator's own tool calls have neither
        let main = a.normalize(&with("PreToolUse", json!({"tool_name": "Bash", "tool_use_id": "u"})), 1).unwrap();
        assert_eq!((main.actor, main.actor_id), (None, None));
        // a missing agent_type still marks it as a sub-agent
        let bare = a.normalize(&with("PostToolUse", json!({"tool_name": "Read", "tool_use_id": "v", "agent_id": "zz"})), 1).unwrap();
        assert_eq!(bare.actor.as_deref(), Some("subagent"));
    }

    #[test]
    fn subagent_start_and_stop_stay_on_the_parents_side() {
        let a = ClaudeAdapter::new();
        for name in ["SubagentStart", "SubagentStop"] {
            let e = a.normalize(&with(name, json!({"agent_id": "agent-abc123", "agent_type": "Explore"})), 1).unwrap();
            assert_eq!((e.actor.clone(), e.actor_id.clone()), (None, None), "{name}");
            assert_eq!(e.tool.as_deref(), Some("Explore"));
        }
    }

    #[test]
    fn lifecycle_events_map_to_kinds() {
        let a = ClaudeAdapter::new();
        let cases = [
            ("SessionStart", Kind::SessionStart),
            ("SessionEnd", Kind::SessionEnd),
            ("SubagentStart", Kind::SubagentStart),
            ("SubagentStop", Kind::SubagentEnd),
            ("PermissionRequest", Kind::PermissionRequest),
            ("Stop", Kind::TurnEnd),
            ("StopFailure", Kind::Error),
        ];
        for (name, kind) in cases {
            let e = a.normalize(&base(name), 1).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(e.kind, kind, "{name}");
        }
    }

    #[test]
    fn only_the_permission_hook_is_marked_native() {
        let a = ClaudeAdapter::new();
        let ask = a.normalize(&base("PermissionRequest"), 1).unwrap();
        assert_eq!(ask.confidence, Some(crate::model::Confidence::Native));
        assert_eq!(a.normalize(&base("Stop"), 1).unwrap().confidence, None);
    }

    #[test]
    fn subagent_events_carry_agent_type_as_tool() {
        let a = ClaudeAdapter::new();
        let e = a
            .normalize(&with("SubagentStart", json!({"agent_type": "Explore"})), 1)
            .unwrap();
        assert_eq!(e.tool.as_deref(), Some("Explore"));
    }

    #[test]
    fn session_start_carries_model_when_present() {
        let a = ClaudeAdapter::new();
        let e = a
            .normalize(&with("SessionStart", json!({"model": "claude-sonnet-5-5"})), 1)
            .unwrap();
        assert_eq!(e.model.as_deref(), Some("claude-sonnet-5-5"));
    }

    #[test]
    fn effort_level_is_read_from_the_hook_payload_only_when_present() {
        let a = ClaudeAdapter::new();
        let with_effort = with("PreToolUse", json!({"tool_name": "Read", "tool_use_id": "e1",
            "effort": {"level": "xhigh"}}));
        assert_eq!(a.normalize(&with_effort, 1).unwrap().effort.as_deref(), Some("xhigh"));
        let without = with("PreToolUse", json!({"tool_name": "Read", "tool_use_id": "e2"}));
        assert_eq!(a.normalize(&without, 2).unwrap().effort, None);
        let junk = with("PreToolUse", json!({"tool_name": "Read", "tool_use_id": "e3", "effort": "high"}));
        assert_eq!(a.normalize(&junk, 3).unwrap().effort, None, "only the documented effort.level shape counts");
    }

    #[test]
    fn unknown_or_malformed_payloads_are_ignored() {
        let a = ClaudeAdapter::new();
        assert!(a.normalize(&base("ConfigChange"), 1).is_none());
        assert!(a.normalize(&json!({"hello": "world"}), 1).is_none());
        assert!(a.normalize(&json!("nope"), 1).is_none());
    }

    #[test]
    fn long_commands_are_truncated() {
        let a = ClaudeAdapter::new();
        let long = "x".repeat(500);
        let e = a
            .normalize_with(
                &with("PreToolUse", json!({"tool_name": "Bash", "tool_use_id": "l",
                    "tool_input": {"command": long}})),
                1, true,
            )
            .unwrap();
        assert!(e.detail.unwrap().chars().count() <= 160);
    }
}

#[cfg(test)]
mod attention_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_stop_whose_last_answer_asks_says_so_and_one_without_it_does_not() {
        let stop = |extra: Value| {
            let mut v = json!({"session_id":"s","cwd":"C:/p","hook_event_name":"Stop"});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            ClaudeAdapter::new().normalize_with(&v, 1, false).unwrap()
        };
        assert!(stop(json!({"last_assistant_message":"Hecho. ¿Sigo con la fase 2?"})).asks);
        assert!(!stop(json!({"last_assistant_message":"Hecho."})).asks);
        assert!(!stop(json!({})).asks);
    }
}
