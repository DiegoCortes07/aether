//! Conversion of verified OpenCode v2 context records to the shared event model.
use crate::measure::{opencode_call, Measured};
use crate::model::{Agent, AgentEvent, Kind, Status, Tokens};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const MAX_MESSAGES: usize = 8192;
pub fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}
#[derive(Default)]
pub struct Session {
    seen: HashMap<String, bool>,
    /// Assistant message IDs whose `Kind::Message` text was already emitted (e.g. on `time.streamed` before `time.completed`).
    emitted_message: HashSet<String>,
    tools: HashMap<String, bool>,
    /// Radar's own assistant run (its prompt starts with the inference marker): never shown.
    own_inference: bool,
}
impl Session {
    pub fn is_own_inference(&self) -> bool {
        self.own_inference
    }

    pub fn apply(&mut self, id: &str, records: &[Value], baseline: bool, capture: bool, now: u64) -> Vec<AgentEvent> {
        let mut out = Vec::new();
        if !valid_id(id) || self.own_inference { return out; }
        for v in records.iter().take(MAX_MESSAGES) {
            let Some(message) = v["id"].as_str().filter(|s| valid_id(s)) else { continue; };
            let kind = v["type"].as_str().or_else(|| v["role"].as_str()).unwrap_or("");
            if !matches!(kind, "user" | "assistant" | "idle") { continue; }
            if kind == "user" && is_own_inference_user(v) {
                self.own_inference = true;
                return Vec::new();
            }
            if kind == "assistant" {
                for part in v["content"].as_array().into_iter().flatten().filter(|p| p["type"] == "tool").take(MAX_MESSAGES) {
                    let Some(tool_id) = part["id"].as_str().or_else(|| part["callID"].as_str()).filter(|s| valid_id(s)) else { continue; };
                    let key = format!("{message}:{tool_id}");
                    let terminal = match part["state"]["status"].as_str() {
                        Some("completed") => Some(Status::Ok), Some("error") => Some(Status::Error), _ => None,
                    };
                    let prior = self.tools.get(&key).copied();
                    if prior == Some(true) || (prior.is_none() && self.tools.len() >= MAX_MESSAGES) { continue; }
                    self.tools.insert(key.clone(), terminal.is_some());
                    if baseline { continue; }
                    let make = |kind, status, suffix: &str| {
                        let mut e = AgentEvent::new(Agent::Opencode, format!("opencode:{id}"), v["time"]["created"].as_u64().unwrap_or(now), kind);
                        e.id = format!("opencode:{id}:{key}:{suffix}");
                        e.call_id = Some(tool_id.to_owned()); e.status = Some(status);
                        e.tool = part["name"].as_str().or_else(|| part["tool"].as_str()).map(|s| truncate(s, 160));
                        e.source = Some("OpenCode CLI".into()); e
                    };
                    if prior.is_none() {
                        let mut e = make(Kind::ToolStart, Status::Pending, "start");
                        // Its own time, or its message's when the record has none: AETHER may read an old one when it opens.
                        let told = part["time"]["created"].as_u64().or(part["state"]["time"]["start"].as_u64()).or(v["time"]["completed"].as_u64());
                        e.measured = Measured::seen_at(told.unwrap_or(now));
                        e.call_ts = Some(told.unwrap_or(now));
                        if capture {
                            let input = &part["state"]["input"];
                            let text = ["command", "path", "filePath", "description", "pattern", "content", "oldString", "newString"].iter()
                                .filter_map(|k| input[*k].as_str()).collect::<Vec<_>>().join("\n");
                            if !text.is_empty() { e.text = Some(truncate(&text, 4000)); }
                        }
                        out.push(e);
                    }
                    if let Some(status) = terminal {
                        let mut e = make(Kind::ToolEnd, status, "end");
                        let told = part["time"]["completed"].as_u64().or(part["state"]["time"]["end"].as_u64()).or(v["time"]["completed"].as_u64());
                        e.call_ts = Some(told.unwrap_or(now));
                        if capture {
                            let mut text: String = part["state"]["content"].as_array().into_iter().flatten()
                                .filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str())
                                .flat_map(str::chars).take(4001).collect();
                            if text.is_empty() {
                                if let Some(output) = part["state"]["output"].as_str() {
                                    text = output.chars().take(4001).collect();
                                } else if status == Status::Error {
                                    if let Some(err) = part["state"]["error"].as_str() {
                                        text = err.chars().take(4001).collect();
                                    }
                                }
                            }
                            if !text.is_empty() { e.text = Some(truncate(&text, 4000)); }
                        }
                        out.push(e);
                    }
                }
            }
            let completed = kind != "assistant" || v["time"]["completed"].as_u64().is_some();
            let streamed = kind == "assistant" && v["time"]["streamed"].as_u64().is_some();
            if self.seen.get(message) == Some(&true) { continue; }
            if !self.seen.contains_key(message) && self.seen.len() >= MAX_MESSAGES { continue; }
            self.seen.insert(message.to_owned(), completed);
            if baseline {
                if kind == "assistant" && (completed || streamed) && self.emitted_message.len() < MAX_MESSAGES {
                    self.emitted_message.insert(message.to_owned());
                }
                continue;
            }
            if !completed && !streamed { continue; }
            let ts = v["time"]["created"].as_u64().unwrap_or(now);
            let event = |kind, suffix| {
                let mut e = AgentEvent::new(Agent::Opencode, format!("opencode:{id}"), ts, kind);
                e.id = format!("opencode:{id}:{message}:{suffix}");
                e.source = Some("OpenCode CLI".into()); e.status = Some(Status::Ok); e
            };
            if kind == "user" {
                let mut e = event(Kind::Prompt, "prompt");
                if capture { e.text = user_text(v).map(|s| truncate(&s, 4000)); }
                out.push(e);
            } else if kind == "idle" {
                let mut e = event(Kind::TurnEnd, "idle");
                match v["outcome"].as_str() {
                    Some("aborted" | "cancelled" | "interrupted") => {
                        e.detail = Some(crate::model::TURN_ABORTED.into());
                    }
                    Some("failed" | "error") => {
                        e.status = Some(Status::Error);
                    }
                    _ => {}
                }
                out.push(e);
            } else {
                let model = v["model"]["id"].as_str().map(|m| {
                    let p = v["model"]["providerID"].as_str().unwrap_or("unknown");
                    truncate(&format!("{p}/{m}"), 160)
                });
                // The variant is OpenCode preset name (e.g. "high"); report it as such, not as proven effort.
                let effort = v["model"]["variant"].as_str().filter(|s| !s.is_empty()).map(|s| truncate(&format!("variant {s}"), 60));
                if completed {
                    let mut call = event(Kind::ModelCall, "call");
                    call.model = model.clone();
                    call.effort = effort.clone();
                    let tokens = Tokens { input: v["tokens"]["input"].as_u64(), output: v["tokens"]["output"].as_u64(), cached: v["tokens"]["cache"]["read"].as_u64() };
                    if tokens != Tokens::default() { call.tokens = Some(tokens); }
                    let done = v["time"]["completed"].as_u64().unwrap_or(now);
                    call.measured = Measured::seen_at(done);
                    if let Some(m) = call.measured.as_mut() { m.calls.extend(opencode_call(v, &call.id, done)); }
                    out.push(call);
                }
                // Read only verified text parts; never serialize reasoning/state/system/tool content.
                // Once `time.streamed` or `time.completed` is present, text parts are final even while tools keep running.
                if !self.emitted_message.contains(message) {
                    let text: String = v["content"].as_array().into_iter().flatten()
                        .filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str())
                        .flat_map(str::chars).take(4001).collect();
                    // A step without text (usually a tool-only step) has nothing to show;
                    // a placeholder per step would fill Thread with "text written" noise.
                    if !text.is_empty() && self.emitted_message.len() < MAX_MESSAGES {
                        self.emitted_message.insert(message.to_owned());
                        let mut msg = event(Kind::Message, "response");
                        msg.model = model;
                        msg.effort = effort;
                        msg.asks = crate::model::asks_user(&text);
                        let whole: String = v["content"].as_array().into_iter().flatten()
                            .filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect();
                        msg.measured = Measured::answer(&whole);
                        if let Some(m) = msg.measured.as_mut() { m.at = v["time"]["streamed"].as_u64().or(v["time"]["completed"].as_u64()); }
                        if capture { msg.text = Some(truncate(&text, 4000)); }
                        else { msg.detail = Some(format!("{} characters", text.chars().count())); }
                        out.push(msg);
                    }
                }
            }
        }
        out
    }
}
// Character-safe bounded text helper, matching pi_session's private truncate.
fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() }
    else { format!("{}…", s.chars().take(max - 1).collect::<String>()) }
}

fn user_text(v: &Value) -> Option<String> {
    if let Some(s) = v["text"].as_str().filter(|s| !s.is_empty()) {
        return Some(s.to_owned());
    }
    let parts: String = v["content"].as_array().into_iter().flatten()
        .filter(|p| p["type"].as_str().is_none_or(|t| t == "text" || t == "input_text"))
        .filter_map(|p| p["text"].as_str())
        .flat_map(str::chars).take(4001).collect();
    (!parts.is_empty()).then_some(parts)
}

fn is_own_inference_user(v: &Value) -> bool {
    if v["text"].as_str().is_some_and(crate::assistant::starts_with_inference_marker) {
        return true;
    }
    v["content"].as_array().into_iter().flatten().any(|p| {
        p["type"].as_str().is_none_or(|t| t == "text" || t == "input_text")
            && p["text"].as_str().is_some_and(crate::assistant::starts_with_inference_marker)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Agent, Tokens};
    use serde_json::json;
    pub fn records() -> Vec<Value> { vec![
        json!({"id":"msg1","type":"user","time":{"created":1},"text":"synthetic prompt"}),
        json!({"id":"msg2","type":"assistant","time":{"created":2,"completed":4},"model":{"id":"model","providerID":"provider"},"content":[{"type":"reasoning","text":"SECRET"},{"type":"text","text":"synthetic reply"}],"tokens":{"input":1,"output":2,"cache":{"read":0}}}),
        json!({"id":"msg3","type":"idle","time":{"created":5}}),
        json!({"id":"msg4","type":"system","text":"SECRET"})
    ] }
    #[test]
    fn a_tool_is_timed_by_its_own_record_and_not_by_when_it_was_read() {
        let of = |kind: Kind, time: Value, part: Value| {
            let r = [json!({"id":"m","type":"assistant","time":time,"content":[part]})];
            let event = Session::default().apply("s", &r, false, true, 900).into_iter().find(|e| e.kind == kind).unwrap();
            assert_eq!(event.ts, 1, "the order of the events is still the one of their messages");
            if kind == Kind::ToolStart { assert_eq!(event.measured.as_deref().unwrap().at, event.call_ts); }
            // The process that shows it is not the one that read it.
            serde_json::from_str::<AgentEvent>(&serde_json::to_string(&event).unwrap()).unwrap().call_ts
        };
        let at = |time: Value, part: Value| of(Kind::ToolStart, time, part);
        let part = |time: Value, state: Value| json!({"id":"t","type":"tool","name":"shell","time":time,"state":state});
        assert_eq!(at(json!({"created":1,"completed":40}), part(json!({"created":12,"ran":13}), json!({"status":"completed"}))), Some(12));
        assert_eq!(at(json!({"created":1,"completed":40}), part(Value::Null, json!({"status":"completed","time":{"start":14}}))), Some(14));
        assert_eq!(at(json!({"created":1,"completed":40}), part(Value::Null, json!({"status":"completed"}))), Some(40), "never later than its message");
        assert_eq!(at(json!({"created":1}), part(Value::Null, json!({"status":"running"}))), Some(900));
        let end = |time: Value, part: Value| of(Kind::ToolEnd, time, part);
        assert_eq!(end(json!({"created":1,"completed":40}), part(json!({"created":12,"completed":30}), json!({"status":"completed"}))), Some(30));
        assert_eq!(end(json!({"created":1,"completed":40}), part(Value::Null, json!({"status":"error","time":{"start":14,"end":31}}))), Some(31));
        assert_eq!(end(json!({"created":1,"completed":40}), part(Value::Null, json!({"status":"completed"}))), Some(40));
        assert_eq!(end(json!({"created":1}), part(Value::Null, json!({"status":"completed"}))), Some(900));
    }
    #[test]
    fn a_reply_is_measured_when_it_was_done_not_when_it_was_asked_for() {
        let events = Session::default().apply("s", &records(), false, true, 9);
        let of = |kind: Kind| events.iter().find(|e| e.kind == kind).unwrap();
        let (call, message) = (of(Kind::ModelCall), of(Kind::Message));
        assert_eq!((call.ts, call.measured.as_deref().unwrap().at, message.measured.as_deref().unwrap().at), (2, Some(4), Some(4)));
        assert_eq!(call.measured.as_deref().unwrap().calls[0].usage.input, Some(1));
        assert_eq!(message.measured.as_deref().unwrap().answer.unwrap().words, 2);
        assert_eq!(of(Kind::Prompt).measured, None);
    }

    #[test]
    fn tool_pending_terminal_baseline_and_capture() {
        for capture in [false, true] {
            let mut s = Session::default();
            let mut r = json!({"id":"m","type":"assistant","content":[{"type":"reasoning","text":"SECRET"},{"type":"tool","id":"t1","name":"read","state":{"status":"pending","input":{"path":"sample.txt","private":"SECRET"}}}]} );
            let start = s.apply("s", &[r.clone()], false, capture, 1);
            assert_eq!(start.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ToolStart]);
            assert_eq!(start[0].status, Some(Status::Pending));
            assert_eq!(start[0].call_id.as_deref(), Some("t1"));
            assert_eq!(start[0].text.as_deref(), capture.then_some("sample.txt"));
            assert!(s.apply("s", &[r.clone()], false, capture, 2).is_empty());
            r["content"][1]["state"]["status"] = json!("completed");
            r["content"][1]["state"]["content"] = json!([{"type":"text","text":"result"},{"type":"image","text":"SECRET"}]);
            let end = s.apply("s", &[r.clone()], false, capture, 3);
            assert_eq!(end.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ToolEnd]);
            assert_eq!(end[0].status, Some(Status::Ok));
            assert_eq!(end[0].text.as_deref(), capture.then_some("result"));
            assert!(!serde_json::to_string(&end).unwrap().contains("SECRET"));
            assert!(s.apply("s", &[r.clone()], false, capture, 4).is_empty());
            let mut baseline = Session::default();
            assert!(baseline.apply("s", &[r.clone()], true, capture, 1).is_empty());
            assert!(baseline.apply("s", &[r.clone()], false, capture, 2).is_empty());
            r["content"][1]["id"] = json!("t2");
            r["content"][1]["state"]["status"] = json!("error");
            let err = baseline.apply("s", &[r], false, capture, 3);
            assert_eq!(err.iter().map(|e| (e.kind,e.status)).collect::<Vec<_>>(), vec![(Kind::ToolStart,Some(Status::Pending)),(Kind::ToolEnd,Some(Status::Error))]);
        }
    }
    #[test]
    fn native_records_privacy_ids_tokens_and_dedup() {
        for capture in [false, true] {
            let mut s = Session::default();
            let e = s.apply("ses_example", &records(), false, capture, 9);
            assert_eq!(e.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::Prompt, Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
            assert_eq!(e[0].text.as_deref(), capture.then_some("synthetic prompt"));
            assert_eq!(e[2].text.as_deref(), capture.then_some("synthetic reply"));
            assert_eq!(e[1].tokens, Some(Tokens { input:Some(1), output:Some(2), cached:Some(0) }));
            assert_eq!(e[1].model.as_deref(), Some("provider/model"));
            assert!(e.iter().all(|e| e.agent == Agent::Opencode && e.session_id == "opencode:ses_example"));
            assert!(!serde_json::to_string(&e).unwrap().contains("SECRET"));
            assert!(s.apply("ses_example", &records(), false, true, 10).is_empty());
            let mut fresh = Session::default();
            assert_eq!(fresh.apply("ses_example", &records(), false, capture, 9)[0].id, e[0].id);
        }
    }
    #[test]
    fn variant_is_labelled_as_variant_and_absent_when_not_reported() {
        let mut r = records();
        let plain = Session::default().apply("s", &r, false, false, 9);
        assert!(plain.iter().all(|e| e.effort.is_none()));
        r[1]["model"]["variant"] = json!("high");
        let e = Session::default().apply("s", &r, false, false, 9);
        assert_eq!(e[1].effort.as_deref(), Some("variant high"));
        assert_eq!(e[2].effort.as_deref(), Some("variant high"));
    }
    #[test]
    fn preserves_completed_baseline_ignores_unknown_and_saturates_without_replay() {
        let mut s = Session::default();
        assert!(s.apply("s", &records(), true, true, 1).is_empty());
        assert!(s.apply("s", &records(), false, true, 2).is_empty());
        let unknown = vec![json!({"id":"m","type":"tool","text":"SECRET"}), json!({"id":"bad/path","type":"user","text":"SECRET"})];
        assert!(s.apply("s", &unknown, false, true, 3).is_empty());
        assert!(s.apply("bad/path", &records(), false, true, 3).is_empty());
        let mut s = Session::default();
        let many = (0..MAX_MESSAGES).map(|i| json!({"id":format!("m{i}"),"type":"user"})).collect::<Vec<_>>();
        assert!(s.apply("s", &many, true, false, 1).is_empty());
        assert!(s.apply("s", &[json!({"id":"overflow","type":"user"})], false, false, 2).is_empty());
        assert!(s.apply("s", &many, false, false, 3).is_empty());
    }
    #[test]
    fn assistant_step_without_text_only_reports_the_call() {
        let r = vec![json!({"id":"m","type":"assistant","time":{"created":1,"completed":2},
            "model":{"id":"model","providerID":"provider"},
            "content":[{"type":"reasoning","text":"SECRET"},{"type":"tool","name":"shell"}]})];
        for capture in [false, true] {
            let e = Session::default().apply("s", &r, false, capture, 9);
            assert_eq!(e.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ModelCall]);
            assert!(!serde_json::to_string(&e).unwrap().contains("SECRET"));
        }
    }
    #[test]
    fn baseline_partial_transition_and_unicode_bound() {
        let mut s = Session::default();
        let mut r = records();
        r[1]["time"].as_object_mut().unwrap().remove("completed");
        assert!(s.apply("s", &r, true, true, 1).is_empty());
        assert!(s.apply("s", &r, false, true, 2).is_empty());
        r[1]["time"]["completed"] = json!(5);
        r[1]["content"][1]["text"] = json!("é".repeat(8000));
        let e = s.apply("s", &r, false, true, 6);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].kind, Kind::ModelCall);
        assert_eq!(e[1].text.as_ref().unwrap().chars().count(), 4000);
        assert!(s.apply("s", &r, false, true, 7).is_empty());
    }
    #[test]
    fn streamed_message_emits_before_completed_without_duplicating_on_completion() {
        let mut s = Session::default();
        let mut msg = json!({
            "id": "m1", "type": "assistant",
            "time": {"created": 10, "firstToken": 11, "streamed": 12},
            "model": {"id": "deepseek-v4.1-flash", "providerID": "opencode-go", "variant": "max"},
            "content": [
                {"type": "reasoning", "text": "PRIVATE_THOUGHT"},
                {"type": "text", "text": "Corriendo pruebas ahora."},
                {"type": "tool", "id": "call_1", "name": "shell", "state": {"status": "running", "input": {"command": "node scripts/verify.mjs quick"}}}
            ]
        });
        let mid = s.apply("ses_1", &[msg.clone()], false, true, 15);
        assert_eq!(mid.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ToolStart, Kind::Message]);
        assert_eq!(mid[0].tool.as_deref(), Some("shell"));
        assert_eq!(mid[0].text.as_deref(), Some("node scripts/verify.mjs quick"));
        assert_eq!(mid[1].text.as_deref(), Some("Corriendo pruebas ahora."));
        assert!(!serde_json::to_string(&mid).unwrap().contains("PRIVATE_THOUGHT"));
        // Tool finishes and message completes: emits ToolEnd and ModelCall, never a duplicate Message.
        msg["time"]["completed"] = json!(20);
        msg["tokens"] = json!({"input": 100, "output": 20, "cache": {"read": 50}});
        msg["content"][2]["state"]["status"] = json!("completed");
        msg["content"][2]["state"]["content"] = json!([{"type": "text", "text": "ok"}]);
        let done = s.apply("ses_1", &[msg.clone()], false, true, 21);
        assert_eq!(done.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ToolEnd, Kind::ModelCall]);
        assert!(s.apply("ses_1", &[msg], false, true, 22).is_empty());
    }
    #[test]
    fn idle_outcome_maps_aborted_and_failed() {
        let mut s = Session::default();
        let evs = s.apply("ses_1", &[
            json!({"id": "i1", "type": "idle", "time": {"created": 1}, "outcome": "aborted"}),
            json!({"id": "i2", "type": "idle", "time": {"created": 2}, "outcome": "failed"}),
            json!({"id": "i3", "type": "idle", "time": {"created": 3}, "outcome": "succeeded"}),
        ], false, true, 5);
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[0].detail.as_deref(), Some(crate::model::TURN_ABORTED));
        assert_eq!(evs[1].status, Some(Status::Error));
        assert_eq!(evs[2].status, Some(Status::Ok));
        assert!(evs[2].detail.is_none());
    }
}

#[cfg(test)]
mod own_inference_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn radars_own_assistant_sessions_emit_nothing_in_any_pass() {
        let mark = crate::assistant::INFERENCE_MARKER;
        for capture in [true, false] {
            let mut own = Session::default();
            let user = json!({"id":"msg_1","type":"user","text":format!("{mark}\nsummarise"),"time":{"created":1}});
            let idle = json!({"id":"msg_2","type":"idle","time":{"created":2}});
            assert!(own.apply("ses_own", &[user.clone()], true, capture, 1).is_empty(), "even during the baseline pass");
            assert!(own.apply("ses_own", &[user, idle.clone()], false, capture, 2).is_empty());
            assert!(own.apply("ses_own", &[json!({"id":"msg_3","type":"idle","time":{"created":3}})], false, capture, 3).is_empty(), "later records of that session stay hidden");
            let mut normal = Session::default();
            let chat = json!({"id":"msg_1","type":"user","text":format!("what is {mark}?"),"time":{"created":1}});
            assert_eq!(normal.apply("ses_user", &[chat, idle], false, capture, 2).len(), 2);
        }
    }
}
