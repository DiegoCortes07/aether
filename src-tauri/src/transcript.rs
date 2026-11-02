//! Parser for Claude Code transcript lines (`~/.claude/projects/**/<session>.jsonl`).
//!
//! Observed on Claude Code 2.1.316 (structure only):
//! - an `api-request` line is written when a model call starts (`params.model`, `querySource`);
//! - an `assistant` message is split into one line per content block (`thinking`, `text`,
//!   `tool_use`), each written when that block completes.
//!
//! `api-request` is an internal line and may change between versions, so it is best-effort.

use crate::model::{Agent, AgentEvent, Kind, Status};
use serde_json::Value;

const MAX_TEXT_CHARS: usize = 4000;

pub fn parse_line(line: &str, now_ms: u64, capture_text: bool) -> Vec<AgentEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let Some(session) = v.get("sessionId").and_then(Value::as_str) else {
        return Vec::new();
    };
    let project = v.get("cwd").and_then(Value::as_str).map(str::to_owned);
    let new_event = |kind: Kind| {
        let mut ev = AgentEvent::new(Agent::Claude, session, now_ms, kind);
        ev.project = project.clone();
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
            let sidechain = v.get("isSidechain").and_then(Value::as_bool) == Some(true);
            let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) else {
                return Vec::new();
            };
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .map(|text| {
                    let mut ev = new_event(Kind::Message);
                    ev.model = v
                        .pointer("/message/model")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    if sidechain {
                        ev.tool = Some("subagent".to_owned());
                    }
                    if capture_text {
                        ev.text = Some(truncate(text));
                    } else {
                        ev.detail = Some(format!("{} characters", text.chars().count()));
                    }
                    ev
                })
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
    fn thinking_and_tool_use_blocks_emit_nothing() {
        let l = line(json!({"type":"assistant","sessionId":"s1","message":{
            "content":[{"type":"thinking","thinking":"private"},
                       {"type":"tool_use","id":"t","name":"Bash","input":{}}]}}));
        assert!(parse_line(&l, 1, true).is_empty());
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
    fn sidechain_lines_are_marked_as_subagent() {
        let l = line(json!({"type":"assistant","sessionId":"s1","isSidechain":true,
            "message":{"content":[{"type":"text","text":"x"}]}}));
        assert_eq!(parse_line(&l, 1, true)[0].tool.as_deref(), Some("subagent"));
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
