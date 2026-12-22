//! Parser for Claude Code transcript lines (`~/.claude/projects/**/<session>.jsonl`).
//!
//! Observed on Claude Code 2.1.316 (structure only):
//! - an `api-request` line is written when a model call starts (`params.model`, `querySource`);
//! - an `assistant` message is split into one line per content block (`thinking`, `text`,
//!   `tool_use`), each written when that block completes.
//!
//! `api-request` is an internal line and may change between versions, so it is best-effort.

use crate::measure::{claude_call, CallUsage, Measured};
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

/// The model calls of one transcript file that no event has carried yet. A line that only holds a tool call may give no event
/// (a hook reports the tool), so its usage waits for the next event of the same file.
#[derive(Default)]
pub struct PendingCalls(Vec<CallUsage>);

impl PendingCalls {
    /// More calls than this without an event are not a session anybody follows; the oldest go.
    const MAX: usize = 64;

    /// Reads the usage and the time of `line`, and hands what is waiting to the first of its `events`.
    pub fn ride(&mut self, line: &str, events: &mut [AgentEvent]) {
        let answered = line.contains("\"assistant\"") && line.contains("\"usage\"");
        if !answered && events.is_empty() { return; }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        if let Some(call) = claude_call(&v) {
            // The lines of one message repeat its usage: the last one read is the complete one.
            self.0.retain(|c| c.key != call.key);
            if self.0.len() >= Self::MAX { self.0.remove(0); }
            self.0.push(call);
        }
        // An event carries the time its line was READ; the line says when it was written.
        if let Some(at) = v.get("timestamp").and_then(Value::as_str).and_then(crate::timeutil::parse_iso_ms) {
            for event in events.iter_mut() { event.measured.get_or_insert_default().at = Some(at); }
        }
        let marked = |name: &str| v.get(name).and_then(Value::as_bool) == Some(true);
        if marked("isCompactSummary") {
            for event in events.iter_mut() { event.measured.get_or_insert_default().continues = true; }
        }
        if marked("isApiErrorMessage") {
            for event in events.iter_mut() { event.measured.get_or_insert_default().failed = true; }
        }
        if let (Some(first), false) = (events.first_mut(), self.0.is_empty()) {
            first.measured.get_or_insert_default().calls.append(&mut self.0);
        }
    }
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
                    ev.asks = crate::model::asks_user(text);
                    // A notice Claude Code writes itself (`<synthetic>`) is not an answer.
                    if !ev.model.as_deref().is_some_and(|m| m.starts_with('<')) { ev.measured = Measured::answer(text); }
                    if capture_text {
                        ev.text = Some(truncate(text));
                    } else {
                        ev.detail = Some(format!("{} characters", text.chars().count()));
                    }
                    ev
                }))
                .collect()
        }
        // The user stopped the turn (Esc): Claude Code fires no `Stop` for it, the transcript says it. The turn is over
        // without finishing its task. A sub-agent's own file is not the session's turn.
        Some("user") if actor.is_none() && interrupted(v.pointer("/message/content")) => {
            let mut ev = new_event(Kind::TurnEnd);
            ev.detail = Some(crate::model::TURN_ABORTED.into());
            vec![ev]
        }
        _ => Vec::new(),
    }
}

/// Claude Code's own marker of a turn the user interrupted, as the first text of a user line.
const INTERRUPTED: &str = "[Request interrupted by user";

fn interrupted(content: Option<&Value>) -> bool {
    let first = match content {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Array(items)) => items.iter().find(|b| b.get("type").and_then(Value::as_str) == Some("text")).and_then(|b| b.get("text").and_then(Value::as_str)),
        _ => None,
    };
    first.is_some_and(|t| t.trim_start().starts_with(INTERRUPTED))
}

/// Tool names by `tool_use_id`, so a result line (which only names the id) ends the tool it belongs to. Bounded.
#[derive(Default)]
pub struct ToolNames(std::collections::HashMap<String, String>);
const MAX_TOOL_NAMES: usize = 1000;
impl ToolNames {
    fn note(&mut self, id: &str, name: &str) {
        if self.0.len() >= MAX_TOOL_NAMES { self.0.clear(); }
        self.0.insert(id.to_owned(), name.to_owned());
    }
    fn take(&mut self, id: &str) -> Option<String> { self.0.remove(id) }
}

/// The events of a session no hook reports (a `claude -p` started without hooks, odd/tasks/aether-haiku-latency-live-detection.md
/// S4): what `parse_line_with` gives, plus what hooks would have said, read from the transcript itself: the user's
/// prompt and every tool call and result. Each one is shaped by the hook adapter from the payload the hook would have
/// carried, so a hook-less session reads exactly like a hooked one. Lines of a session with hooks never come here: its
/// hooks already say all of this.
pub fn hookless_events(line: &str, now_ms: u64, capture_text: bool, hint: Option<&ActorHint>, adapter: &crate::adapters::claude::ClaudeAdapter, names: &mut ToolNames) -> Vec<AgentEvent> {
    let mut out = parse_line_with(line, now_ms, capture_text, hint);
    let Ok(v) = serde_json::from_str::<Value>(line) else { return out };
    let Some(session) = v.get("sessionId").and_then(Value::as_str) else { return out };
    let cwd = v.get("cwd").cloned().unwrap_or(Value::Null);
    let actor = actor_of(&v, hint);
    let mut hook = |name: &str, extra: serde_json::Map<String, Value>| {
        let mut payload = serde_json::json!({"hook_event_name": name, "session_id": session, "cwd": cwd});
        payload.as_object_mut().unwrap().extend(extra);
        if let Some(mut ev) = adapter.normalize_with(&payload, now_ms, capture_text) {
            if let Some((id, label)) = &actor {
                ev.actor_id = id.clone();
                ev.actor = Some(label.clone());
            }
            out.push(ev);
        }
    };
    let blocks = v.pointer("/message/content");
    match v.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            for block in blocks.and_then(Value::as_array).into_iter().flatten().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")) {
                let (Some(id), Some(tool)) = (block.get("id").and_then(Value::as_str), block.get("name").and_then(Value::as_str)) else { continue };
                names.note(id, tool);
                let mut extra = serde_json::Map::new();
                extra.insert("tool_name".into(), tool.into());
                extra.insert("tool_use_id".into(), id.into());
                extra.insert("tool_input".into(), block.get("input").cloned().unwrap_or(Value::Null));
                if let Some(model) = v.pointer("/message/model") { extra.insert("model".into(), model.clone()); }
                hook("PreToolUse", extra);
            }
        }
        Some("user") if v.get("isMeta").and_then(Value::as_bool) != Some(true) => {
            if let Some(results) = blocks.and_then(Value::as_array).filter(|b| b.iter().any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))) {
                for block in results.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")) {
                    let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else { continue };
                    let failed = block.get("is_error").and_then(Value::as_bool) == Some(true);
                    let content = block.get("content").cloned().unwrap_or(Value::Null);
                    let mut extra = serde_json::Map::new();
                    extra.insert("tool_use_id".into(), id.into());
                    if let Some(tool) = names.take(id) { extra.insert("tool_name".into(), tool.into()); }
                    extra.insert(if failed { "error" } else { "tool_response" }.into(), content);
                    hook(if failed { "PostToolUseFailure" } else { "PostToolUse" }, extra);
                }
            } else {
                // The prompt the user typed (a string, or text blocks); command and reminder plumbing is not a prompt, nor
                // the task a sub-agent's own file starts with (no hook reports that one either).
                if actor.is_some() { return out; }
                let text = match blocks {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(items)) => items.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
                    _ => String::new(),
                };
                if !text.trim().is_empty() && !text.trim_start().starts_with('<') && !text.trim_start().starts_with(INTERRUPTED) {
                    let mut extra = serde_json::Map::new();
                    extra.insert("prompt".into(), text.into());
                    hook("UserPromptSubmit", extra);
                }
            }
        }
        // Claude Code writes this when its turn stops, hooks or not: the session's `Stop`. A sub-agent's own file has
        // no turn of the session to end.
        Some("system") if v.get("subtype").and_then(Value::as_str) == Some("stop_hook_summary") && actor.is_none() => {
            hook("Stop", serde_json::Map::new());
        }
        _ => {}
    }
    out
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
    fn the_notice_of_a_failed_answer_is_not_measured_as_one() {
        let notice = |failed: bool| {
            let l = line(json!({"type":"assistant","sessionId":"s1","isApiErrorMessage":failed,"message":{"id":"m","model":"<synthetic>","content":[{"type":"text","text":"Aviso del programa"}]}}));
            let mut evs = parse_line(&l, 1, true);
            PendingCalls::default().ride(&l, &mut evs);
            evs[0].measured.as_deref().is_some_and(|m| m.failed && m.answer.is_none())
        };
        assert_eq!((notice(true), notice(false)), (true, false));
    }
    #[test]
    fn the_usage_of_a_line_without_events_rides_on_the_next_event_once_per_message() {
        let said = |id: &str, block: serde_json::Value, output: u64| line(json!({"type":"assistant","sessionId":"s1","message":{
            "id":id,"model":"claude-opus-5-5","usage":{"input_tokens":1,"cache_read_input_tokens":9,"output_tokens":output},"content":[block]}}));
        let tool = json!({"type":"tool_use","id":"t","name":"Bash","input":{}});
        let mut pending = PendingCalls::default();
        for l in [said("m1", tool.clone(), 5), said("m1", tool, 8)] {
            let mut evs = parse_line(&l, 1, true);
            assert!(evs.is_empty());
            pending.ride(&l, &mut evs);
        }
        let l = said("m2", json!({"type":"text","text":"Listo, señor."}), 3);
        let mut evs = parse_line(&l, 1, true);
        pending.ride(&l, &mut evs);
        let measured = evs[0].measured.as_deref().unwrap();
        assert_eq!(measured.calls.iter().map(|c| (c.key.as_str(), c.usage.input, c.usage.output)).collect::<Vec<_>>(),
            [("m1", Some(10), Some(8)), ("m2", Some(10), Some(3))]);
        assert_eq!(measured.answer.unwrap().words, 2);
        assert!(!serde_json::to_string(&evs).unwrap().contains("measured"), "it never leaves the process");
        let mut later = vec![AgentEvent::new(Agent::Claude, "s1", 2, Kind::Message)];
        pending.ride("{}", &mut later);
        assert_eq!(later[0].measured, None, "handed over once");
        let mut summary = vec![AgentEvent::new(Agent::Claude, "s1", 3, Kind::Prompt)];
        pending.ride(r#"{"type":"user","isCompactSummary":true,"timestamp":"2026-11-02T03:00:00.000Z"}"#, &mut summary);
        let measured = summary[0].measured.as_deref().unwrap();
        assert_eq!((measured.continues, measured.at), (true, Some(1_793_588_400_000)), "a compaction, at the time its line was written");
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

#[cfg(test)]
mod attention_tests {
    //! odd/tasks/subagents-and-attention-states.md S2, S3.
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_that_ends_asking_is_marked_with_capture_on_or_off() {
        let l = json!({"type":"assistant","sessionId":"s1","message":{"model":"m","content":[{"type":"text","text":"Listo el parser.\n¿Quieres que lo publique?"}]}}).to_string();
        for capture in [false, true] {
            let evs = parse_line(&l, 1, capture);
            assert_eq!((evs.len(), evs[0].kind, evs[0].asks), (1, Kind::Message, true), "capture {capture}");
        }
        let plain = json!({"type":"assistant","sessionId":"s1","message":{"content":[{"type":"text","text":"Listo."}]}}).to_string();
        assert!(!parse_line(&plain, 1, false)[0].asks);
    }

    #[test]
    fn a_turn_the_user_interrupted_ends_interrupted_and_is_never_a_prompt() {
        let adapter = crate::adapters::claude::ClaudeAdapter::new();
        for content in [json!("[Request interrupted by user]"), json!([{"type":"text","text":"[Request interrupted by user for tool use]"}])] {
            let l = json!({"type":"user","sessionId":"s1","cwd":"C:/p","message":{"role":"user","content":content}}).to_string();
            for evs in [parse_line(&l, 7, false), hookless_events(&l, 7, true, None, &adapter, &mut ToolNames::default())] {
                assert_eq!(evs.len(), 1, "{evs:?}");
                assert_eq!((evs[0].kind, evs[0].detail.as_deref(), evs[0].session_id.as_str()), (Kind::TurnEnd, Some(crate::model::TURN_ABORTED), "s1"));
            }
        }
        // A sub-agent's own file is not the session's turn; an ordinary prompt is still a prompt.
        let sub = json!({"type":"user","sessionId":"s1","isSidechain":true,"agentId":"a1","message":{"content":"[Request interrupted by user]"}}).to_string();
        assert!(parse_line(&sub, 7, false).is_empty());
        let prompt = json!({"type":"user","sessionId":"s1","message":{"content":"arregla el test"}}).to_string();
        let evs = hookless_events(&prompt, 7, true, None, &adapter, &mut ToolNames::default());
        assert_eq!(evs.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::Prompt]);
    }
}
