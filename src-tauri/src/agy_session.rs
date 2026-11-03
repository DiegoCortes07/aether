//! Native Antigravity CLI transcript records; never interpret GENERIC as a response.
use crate::model::{Agent, AgentEvent, Kind, Status, Tokens};
use crate::timeutil::parse_iso_ms;
use serde_json::Value;
use std::collections::BTreeSet;

pub struct AgyParser {
    session: String,
    seen: BTreeSet<u64>,
    floor: Option<u64>,
    /// Set once the conversation turns out to be Radar's own assistant run: nothing more is emitted.
    own_inference: bool,
}
impl AgyParser {
    pub fn new(conversation: &str) -> Self {
        Self { session: format!("agy:{conversation}"), seen: BTreeSet::new(), floor: None, own_inference: false }
    }
    pub fn parse_line(&mut self, line: &str, now: u64, capture: bool) -> Vec<AgentEvent> {
        if line.len() > 1024 * 1024 || self.own_inference { return vec![]; }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![]; };
        let Some(step) = v["step_index"].as_u64() else { return vec![]; };
        let error = v["status"] == "ERROR";
        let user = v["source"] == "USER_EXPLICIT" && v["type"] == "USER_INPUT";
        // Radar's assistant starts its prompt with a marker; its sessions must not summarise themselves.
        if user && v["content"].as_str().is_some_and(|s| user_request(s).trim_start().starts_with(crate::assistant::INFERENCE_MARKER)) {
            self.own_inference = true;
            return vec![];
        }
        let response = v["source"] == "MODEL" && v["type"] == "PLANNER_RESPONSE";
        if (!error && (v["status"] != "DONE" || (!user && !response)))
            || self.floor.is_some_and(|f| step <= f) || !self.seen.insert(step) { return vec![]; }
        if self.seen.len() > 8192 { self.floor = self.seen.pop_first(); }
        let ts = v["created_at"].as_str().and_then(parse_iso_ms).unwrap_or(now);
        let event = |kind, suffix: &str| {
            let mut e = AgentEvent::new(Agent::Agy, &self.session, ts, kind);
            e.id = format!("{}:{step}:{suffix}", self.session);
            e.source = Some("Antigravity CLI".into());
            e.status = Some(if error { Status::Error } else { Status::Ok });
            e
        };
        if error {
            let mut e = event(Kind::Error, "error");
            e.detail = Some("Native transcript record reported ERROR".into());
            return vec![e];
        }
        let mut out = Vec::new();
        if response {
            let mut call = event(Kind::ModelCall, "call");
            let tokens = Tokens { input: v["input_tokens"].as_u64(), output: v["output_tokens"].as_u64(), cached: v["cache_read_tokens"].as_u64() };
            if tokens != Tokens::default() { call.tokens = Some(tokens); }
            out.push(call);
        }
        if user || v["content"].is_string() {
            let mut e = event(if user { Kind::Prompt } else { Kind::Message }, "content");
            if capture {
                e.text = v["content"].as_str()
                    .map(|s| cap(if user { user_request(s) } else { s }, 4000));
            }
            out.push(e);
        }
        if response {
            for (i, tool) in v["tool_calls"].as_array().into_iter().flatten().take(100).enumerate() {
                let Some(name) = tool["name"].as_str() else { continue; };
                // Message is deliberately not ToolStart: no verified completion/correlation exists.
                let mut e = event(Kind::Message, &format!("request-{i}"));
                e.tool = Some(cap(name, 80));
                e.detail = Some(format!("Tool request: {} (completion unavailable)", cap(name, 80)));
                out.push(e);
            }
            // A response that asks for no tools is the answer: the turn is over.
            if v["tool_calls"].as_array().map_or(true, |t| t.is_empty()) {
                out.push(event(Kind::TurnEnd, "end"));
            }
        }
        out
    }
}

/// Unwrap only the native prompt envelope, not arbitrary HTML or assistant output.
fn user_request(text: &str) -> &str {
    let Some(body) = text.trim().strip_prefix("<USER_REQUEST>") else { return text; };
    let Some((request, suffix)) = body.rsplit_once("</USER_REQUEST>") else { return text; };
    if is_native_metadata(suffix) {
        request.trim()
    } else {
        text
    }
}

/// The blocks the CLI appends after the request. They vary (time, settings changes, ...),
/// so consume any run of them instead of accepting only the first shape.
fn is_native_metadata(mut suffix: &str) -> bool {
    const TAGS: [&str; 2] = ["ADDITIONAL_METADATA", "USER_SETTINGS_CHANGE"];
    loop {
        suffix = suffix.trim_start();
        if suffix.is_empty() { return true; }
        let mut matched = false;
        for tag in TAGS {
            let open = format!("<{tag}>");
            let close = format!("</{tag}>");
            if let Some(rest) = suffix.strip_prefix(&open) {
                if let Some((_, after)) = rest.split_once(&close) {
                    suffix = after;
                    matched = true;
                    break;
                }
            }
        }
        if !matched { return false; }
    }
}

// Same character-safe cap as pi_session; its helper is private to that module.
fn cap(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() }
    else { format!("{}…", s.chars().take(max - 1).collect::<String>()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const USER: &str = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-11-02T03:00:00Z","content":"synthetic prompt"}"#;
    pub const RESPONSE: &str = r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","input_tokens":1,"cache_read_tokens":0,"output_tokens":2,"content":"synthetic response","thinking":"SECRET_THINKING","tool_calls":[{"name":"run_command","args":{"CommandLine":"SECRET_ARGS"}}]}"#;
    #[test]
    fn agy_prompt_displays_user_request_without_native_metadata() {
        let envelope = "<USER_REQUEST>\ngimena te amo, no quieres ser mi novia?\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-11-02T09:44:45-03:00.\n</ADDITIONAL_METADATA>";
        let record = |text: &str| serde_json::json!({"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":text}).to_string();
        let visible = AgyParser::new("wrapped").parse_line(&record(envelope), 1, true);
        assert_eq!(visible[0].text.as_deref(), Some("gimena te amo, no quieres ser mi novia?"));
        // Settings changes arrive as a second trailing block; both must stay hidden.
        let with_settings = "<USER_REQUEST>\nfix the layout\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-11-02T11:50:08-03:00.\n</ADDITIONAL_METADATA>\n<USER_SETTINGS_CHANGE>\nThe user changed setting `Model Selection` from A to B.\n</USER_SETTINGS_CHANGE>";
        let shown = AgyParser::new("settings").parse_line(&record(with_settings), 1, true);
        assert_eq!(shown[0].text.as_deref(), Some("fix the layout"));
        let hidden = AgyParser::new("hidden").parse_line(&record(envelope), 1, false);
        assert!(hidden[0].text.is_none());
        for plain in ["ordinary prompt", "Explain <div>hello</div>", "<USER_REQUEST>unfinished",
            "<USER_REQUEST>kept</USER_REQUEST> trailing prose"] {
            let events = AgyParser::new("plain").parse_line(&record(plain), 1, true);
            assert_eq!(events[0].text.as_deref(), Some(plain));
        }
    }

    #[test]
    fn agy_parser_requests_responses_privacy_and_dedup() {
        for capture in [false, true] {
            let mut p = AgyParser::new("conversation");
            let prompt = p.parse_line(USER, 99, capture);
            assert_eq!(prompt.len(), 1);
            assert_eq!(prompt[0].kind, Kind::Prompt);
            assert_eq!(prompt[0].text.as_deref(), capture.then_some("synthetic prompt"));
            let response = p.parse_line(RESPONSE, 100, capture);
            assert_eq!(response.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ModelCall, Kind::Message, Kind::Message]);
            assert_eq!(response[0].tokens, Some(Tokens { input: Some(1), output: Some(2), cached: Some(0) }));
            assert_eq!(response[1].text.as_deref(), capture.then_some("synthetic response"));
            assert_eq!(response[2].detail.as_deref(), Some("Tool request: run_command (completion unavailable)"));
            for e in prompt.iter().chain(response.iter()) {
                assert_eq!(e.agent, Agent::Agy);
                assert_eq!(e.source.as_deref(), Some("Antigravity CLI"));
                assert_eq!(e.session_id, "agy:conversation");
                assert!(e.model.is_none() && e.call_id.is_none());
                let json = serde_json::to_string(e).unwrap();
                assert!(!json.contains("SECRET"));
                if !capture { assert!(e.text.is_none()); }
            }
            assert!(p.parse_line(RESPONSE, 101, capture).is_empty());
            let mut fresh = AgyParser::new("conversation");
            assert_eq!(fresh.parse_line(RESPONSE, 100, capture)[1].id, response[1].id);
        }
    }
    #[test]
    fn radars_own_assistant_conversations_produce_no_events_at_all() {
        let mark = crate::assistant::INFERENCE_MARKER;
        let record = |step: u64, text: &str| serde_json::json!({"step_index":step,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":text}).to_string();
        for capture in [true, false] {
            let mut own = AgyParser::new("radar-own");
            // The CLI may wrap the prompt in its request envelope; the marker is still recognised.
            let wrapped = format!("<USER_REQUEST>\n{mark}\nsummarise this\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nnow\n</ADDITIONAL_METADATA>");
            assert!(own.parse_line(&record(0, &wrapped), 1, capture).is_empty());
            assert!(own.parse_line(RESPONSE, 2, capture).is_empty(), "the rest of that conversation stays hidden");
            let answer = r#"{"step_index":5,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"{}"}"#;
            assert!(own.parse_line(answer, 3, capture).is_empty());
            let mut plain = AgyParser::new("user-chat");
            assert_eq!(plain.parse_line(&record(0, &format!("please explain {mark} to me")), 1, capture).len(), 1, "only a prompt that starts with the marker is Radar's own");
            assert_eq!(plain.parse_line(RESPONSE, 2, capture).len(), 3);
        }
    }
    #[test]
    fn agy_final_answer_ends_the_turn_but_a_tool_request_does_not() {
        let final_answer = r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"all done"}"#;
        let kinds = |line: &str| AgyParser::new("t").parse_line(line, 1, true).iter().map(|e| e.kind).collect::<Vec<_>>();
        assert_eq!(kinds(final_answer), vec![Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
        assert!(!kinds(RESPONSE).contains(&Kind::TurnEnd), "a response that asks for tools is not the end of the turn");
        assert!(!kinds(USER).contains(&Kind::TurnEnd));
    }
    #[test]
    fn agy_parser_rejects_unverified_records_caps_text_and_reports_errors() {
        let mut p = AgyParser::new("x");
        for line in ["garbage", r#"{"step_index":0,"type":"GENERIC","source":"MODEL","status":"DONE","content":"private"}"#, r#"{"step_index":1,"type":"SYSTEM_MESSAGE","source":"SYSTEM","status":"DONE","content":"private"}"#, r#"{"step_index":2,"type":"PLANNER_RESPONSE","source":"MODEL","status":"RUNNING"}"#] {
            assert!(p.parse_line(line, 1, true).is_empty());
        }
        let error = p.parse_line(r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"ERROR","content":"private"}"#, 1, true);
        assert_eq!(error.len(), 1);
        assert_eq!(error[0].kind, Kind::Error);
        assert!(error[0].text.is_none());
        let line = serde_json::json!({"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"é".repeat(5000)}).to_string();
        assert!(p.parse_line(&line, 1, true)[1].text.as_ref().unwrap().chars().count() <= 4001);
        assert!(p.parse_line(&"x".repeat(1024 * 1024 + 1), 1, true).is_empty());
    }
}
