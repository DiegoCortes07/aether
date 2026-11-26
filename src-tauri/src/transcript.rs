//! Parser for Claude Code transcript lines (`~/.claude/projects/**/<session>.jsonl`).
//!
//! Observed on Claude Code 2.1.316 (structure only):
//! - an `api-request` line is written when a model call starts (`params.model`, `querySource`);
//! - an `assistant` message is split into one line per content block (`thinking`, `text`,
//!   `tool_use`), each written when that block completes.
//!
//! `api-request` is an internal line and may change between versions, so it is best-effort.

use crate::model::{normalize_agent_id, reasoning_pulse, Agent, AgentEvent, Kind, Status};
use serde_json::Value;

const MAX_TEXT_CHARS: usize = 4000;

/// Who wrote a transcript file when the file itself says so (a sub-agent file under
/// `<session>/subagents/agent-<id>.jsonl`).
#[derive(Debug, Clone, PartialEq)]
pub struct ActorHint {
    pub id: String,
    pub label: String,
}

pub fn parse_line(line: &str, now_ms: u64, capture_text: bool) -> Vec<AgentEvent> {
    parse_line_with(line, now_ms, capture_text, None)
}

/// The sub-agent a line belongs to: the file's hint, else the line's own `isSidechain`/`agentId`,
/// else a `querySource` such as `agent:builtin:Explore`.
pub(crate) fn actor_of(v: &Value, hint: Option<&ActorHint>) -> Option<(Option<String>, String)> {
    let from_query = v
        .get("querySource")
        .and_then(Value::as_str)
        .and_then(|q| q.strip_prefix("agent:"))
        .map(|q| q.rsplit(':').next().unwrap_or(q).to_owned());
    let own_id = v.get("agentId").and_then(Value::as_str).map(normalize_agent_id);
    let sidechain = v.get("isSidechain").and_then(Value::as_bool) == Some(true);
    if let Some(h) = hint {
        let label = from_query.unwrap_or_else(|| h.label.clone());
        return Some((Some(h.id.clone()), label));
    }
    if sidechain || own_id.is_some() || from_query.is_some() {
        let label = from_query
            .or_else(|| v.get("attributionAgent").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| "subagent".to_owned());
        return Some((own_id, label));
    }
    None
}

pub fn parse_line_with(line: &str, now_ms: u64, capture_text: bool, hint: Option<&ActorHint>) -> Vec<AgentEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let Some(session) = v.get("sessionId").and_then(Value::as_str) else {
        return Vec::new();
    };
    let project = v.get("cwd").and_then(Value::as_str).map(str::to_owned);
    let actor = actor_of(&v, hint);
    let new_event = |kind: Kind| {
        let mut ev = AgentEvent::new(Agent::Claude, session, now_ms, kind);
        ev.project = project.clone();
        if let Some((id, label)) = &actor {
            ev.actor_id = id.clone();
            ev.actor = Some(label.clone());
        }
        ev
    };

    match v.get("type").and_then(Value::as_str) {
        Some("api-request") => {
            let mut ev = new_event(Kind::ModelCall);
            ev.status = Some(Status::Pending);
            ev.model = v
                .pointer("/params/model")
                .and_then(Value::as_str)
                .map(str::to_owned);
            vec![ev]
        }
        Some("assistant") => {
            let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) else {
                return Vec::new();
            };
            // The live pulse: only the plain `thinking` field of the LAST non-empty thinking block, and only with
            // capture on. `redacted_thinking` and `signature` are opaque and never read.
            let pulse = capture_text
                .then(|| {
                    blocks
                        .iter()
                        .filter(|b| b.get("type").and_then(Value::as_str) == Some("thinking"))
                        .filter_map(|b| b.get("thinking").and_then(Value::as_str))
                        .filter_map(reasoning_pulse)
                        .last()
                })
                .flatten()
                .map(|text| {
                    let mut ev = new_event(Kind::Reasoning);
                    ev.text = Some(text);
                    ev
                });
            pulse
                .into_iter()
                .chain(blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .map(|text| {
                    let mut ev = new_event(Kind::Message);
                    ev.model = v
                        .pointer("/message/model")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    if capture_text {
                        ev.text = Some(truncate(text));
                    } else {
                        ev.detail = Some(format!("{} characters", text.chars().count()));
                    }
                    ev
                }))
                .collect()
        }
        _ => Vec::new(),
    }
}

fn truncate(s: &str) -> String {
    if s.chars().count() <= MAX_TEXT_CHARS {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(MAX_TEXT_CHARS - 1).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(v: serde_json::Value) -> String {
        v.to_string()
    }

    #[test]
    fn api_request_becomes_a_pending_model_call_with_model() {
        let l = line(json!({"type":"api-request","sessionId":"s1","cwd":"C:/p",
            "querySource":"repl_main_thread","params":{"model":"claude-sonnet-5-5"}}));
        let evs = parse_line(&l, 100, false);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, Kind::ModelCall);
        assert_eq!(evs[0].status, Some(Status::Pending));
        assert_eq!(evs[0].model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(evs[0].session_id, "s1");
        assert_eq!(evs[0].ts, 100);
    }

    #[test]
    fn text_block_is_hidden_unless_capture_is_on() {
        let l = line(json!({"type":"assistant","sessionId":"s1","message":{"model":"m",
            "content":[{"type":"text","text":"hello secret world"}]}}));
        let off = parse_line(&l, 1, false);
        assert_eq!(off.len(), 1);
        assert_eq!(off[0].kind, Kind::Message);
        assert_eq!(off[0].text, None);
        assert_eq!(off[0].detail.as_deref(), Some("18 characters"));
        assert!(!serde_json::to_string(&off[0]).unwrap().contains("secret"));

        let on = parse_line(&l, 1, true);
        assert_eq!(on[0].text.as_deref(), Some("hello secret world"));
    }

    #[test]
    fn thinking_and_tool_use_blocks_emit_nothing_unless_capture_shows_the_pulse() {
        let l = line(json!({"type":"assistant","sessionId":"s1","message":{
            "content":[{"type":"thinking","thinking":"private"},
                       {"type":"tool_use","id":"t","name":"Bash","input":{}}]}}));
        assert!(parse_line(&l, 1, false).is_empty());
        // Capture on: the thinking block is the live pulse; the tool_use block still emits nothing.
        let on = parse_line(&l, 1, true);
        assert_eq!(on.len(), 1);
        assert_eq!((on[0].kind, on[0].text.as_deref()), (Kind::Reasoning, Some("private")));
    }

    #[test]
    fn reasoning_pulse_needs_capture_is_masked_bounded_and_the_last_block_wins() {
        let secret = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
        let l = line(json!({"type":"assistant","sessionId":"s1","cwd":"C:/p","message":{"model":"m","content":[
            {"type":"thinking","thinking":"first idea","signature":"SIGNATURE-OPAQUE-1"},
            {"type":"redacted_thinking","data":"REDACTED-OPAQUE-2"},
            {"type":"thinking","thinking":format!("**Plan** use {secret} {}", "largo ".repeat(100)),"signature":"SIGNATURE-OPAQUE-3"},
            {"type":"thinking","thinking":"  "}]}}));
        assert!(parse_line(&l, 1, false).is_empty(), "capture off: no reasoning event");
        let on = parse_line(&l, 1, true);
        assert_eq!(on.len(), 1, "one pulse per record");
        let text = on[0].text.clone().unwrap();
        assert_eq!((on[0].kind, on[0].project.as_deref(), on[0].model.as_deref()), (Kind::Reasoning, Some("C:/p"), None));
        assert!(text.starts_with("Plan use ") && !text.contains("**") && text.chars().count() <= 240, "{text}");
        assert!(!text.contains("first idea"));
        let wire = serde_json::to_string(&on).unwrap();
        for forbidden in ["AbCdEf0123456789", "SIGNATURE-OPAQUE", "REDACTED-OPAQUE"] {
            assert!(!wire.contains(forbidden), "{forbidden} leaked: {wire}");
        }
    }

    #[test]
    fn reasoning_pulse_follows_the_subagent_actor() {
        let l = line(json!({"type":"assistant","sessionId":"s1","isSidechain":true,"agentId":"ab12",
            "message":{"content":[{"type":"thinking","thinking":"hm"}]}}));
        let e = &parse_line(&l, 1, true)[0];
        assert_eq!((e.kind, e.actor_id.as_deref()), (Kind::Reasoning, Some("ab12")));
    }

    #[test]
    fn multiple_text_blocks_emit_one_message_each() {
        let l = line(json!({"type":"assistant","sessionId":"s1","message":{
            "content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}}));
        assert_eq!(parse_line(&l, 1, true).len(), 2);
    }

    #[test]
    fn long_text_is_truncated() {
        let l = line(json!({"type":"assistant","sessionId":"s1","message":{
            "content":[{"type":"text","text":"y".repeat(10_000)}]}}));
        let t = parse_line(&l, 1, true)[0].text.clone().unwrap();
        assert!(t.chars().count() <= 4000);
    }

    #[test]
    fn sidechain_lines_are_marked_with_their_subagent() {
        let l = line(json!({"type":"assistant","sessionId":"s1","isSidechain":true,"agentId":"a97c72fd",
            "attributionAgent":"general-purpose","message":{"content":[{"type":"text","text":"x"}]}}));
        let e = &parse_line(&l, 1, true)[0];
        assert_eq!(e.actor.as_deref(), Some("general-purpose"));
        assert_eq!(e.actor_id.as_deref(), Some("a97c72fd"));
        assert_eq!(e.tool, None);
    }

    #[test]
    fn main_thread_lines_have_no_actor() {
        let req = line(json!({"type":"api-request","sessionId":"s1","querySource":"repl_main_thread","params":{"model":"claude-opus-5-5"}}));
        let e = &parse_line(&req, 1, false)[0];
        assert_eq!((e.actor.clone(), e.actor_id.clone()), (None, None));
    }

    #[test]
    fn a_subagent_api_request_gets_its_kind_from_the_query_source() {
        let req = line(json!({"type":"api-request","sessionId":"s1","querySource":"agent:builtin:Explore","params":{"model":"claude-sonnet-5-5"}}));
        let e = &parse_line(&req, 1, false)[0];
        assert_eq!(e.actor.as_deref(), Some("Explore"));
        assert_eq!(e.model.as_deref(), Some("claude-sonnet-5-5"));
    }

    #[test]
    fn a_file_hint_attributes_every_line_of_that_file() {
        let hint = ActorHint { id: "ab12".into(), label: "subagent".into() };
        let req = line(json!({"type":"api-request","sessionId":"s1","params":{"model":"claude-sonnet-5-5"}}));
        let txt = line(json!({"type":"assistant","sessionId":"s1","message":{"content":[{"type":"text","text":"hi"}]}}));
        for l in [&req, &txt] {
            let e = &parse_line_with(l, 1, true, Some(&hint))[0];
            assert_eq!(e.actor_id.as_deref(), Some("ab12"));
            assert_eq!(e.actor.as_deref(), Some("subagent"));
        }
        // ...but a more specific kind from the line wins over the generic label
        let typed = line(json!({"type":"api-request","sessionId":"s1","querySource":"agent:builtin:Plan","params":{}}));
        assert_eq!(parse_line_with(&typed, 1, false, Some(&hint))[0].actor.as_deref(), Some("Plan"));
    }

    #[test]
    fn other_line_types_and_garbage_are_ignored() {
        for l in [
            line(json!({"type":"user","sessionId":"s","message":{"content":"hi"}})),
            line(json!({"type":"system","sessionId":"s"})),
            line(json!({"type":"ai-title"})),
            "not json".to_string(),
            "".to_string(),
        ] {
            assert!(parse_line(&l, 1, true).is_empty(), "{l}");
        }
    }
}
