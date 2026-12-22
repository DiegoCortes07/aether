//! Native Antigravity CLI transcript records; never interpret GENERIC as a response.
use crate::measure::{agy_call, Measured};
use crate::model::{Agent, AgentEvent, Kind, Status, Tokens};
use crate::timeutil::parse_iso_ms;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// How the pi Antigravity bridge opens the conversation that backs a pi session: its first request carries the pi
/// session's system prompt. That conversation is the pi session's engine, observed through the pi session itself.
pub const PI_BRIDGE_MARKER: &str = "[The following is the system prompt of the pi session that spawned this conversation";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgySubagentMeta {
    pub child_conversation: String,
    pub parent_session_id: String,
    pub actor: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub project: Option<String>,
    /// The spawn request prompt, bounded; emitted only through a sink that did not strip it (capture on).
    pub brief: Option<String>,
}

#[derive(Clone, Debug)]
struct PendingSpawn {
    actor: String,
    model: Option<String>,
    effort: Option<String>,
    prompt: Option<String>,
}

pub struct AgyParser {
    conversation: String,
    session: String,
    seen: BTreeSet<u64>,
    floor: Option<u64>,
    /// Set once the conversation turns out to be Radar's own assistant run or a pi-bridge mirror: nothing more is emitted.
    hidden: bool,
    parent_session_id: Option<String>,
    actor: Option<String>,
    actor_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    project: Option<String>,
    pending_spawns: Vec<PendingSpawn>,
    spawned: HashMap<String, AgySubagentMeta>,
    meta_attached: bool,
}

impl AgyParser {
    pub fn new(conversation: &str) -> Self {
        Self {
            conversation: conversation.to_owned(),
            session: format!("agy:{conversation}"),
            seen: BTreeSet::new(),
            floor: None,
            hidden: false,
            parent_session_id: None,
            actor: None,
            actor_id: None,
            model: None,
            effort: None,
            project: None,
            pending_spawns: Vec::new(),
            spawned: HashMap::new(),
            meta_attached: false,
        }
    }

    pub fn set_defaults(&mut self, project: Option<&str>, model_spec: Option<&str>) {
        if project.is_some_and(crate::assistant::is_assistant_workspace) {
            self.hidden = true;
            return;
        }
        if self.project.is_none() {
            if let Some(p) = project.map(str::trim).filter(|p| !p.is_empty() && !p.chars().any(char::is_control)) {
                self.project = Some(p.to_owned());
            }
        }
        if self.model.is_none() {
            if let Some((m, eff)) = model_spec.and_then(split_model_and_effort) {
                self.model = Some(m);
                self.effort = eff;
            }
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session
    }

    pub fn parent_session_id(&self) -> Option<&str> {
        self.parent_session_id.as_deref()
    }

    pub fn is_subagent(&self) -> bool {
        self.parent_session_id.is_some() || self.actor.is_some()
    }

    pub fn spawned(&self) -> &HashMap<String, AgySubagentMeta> {
        &self.spawned
    }

    /// True once this conversation emits nothing (Radar's own inference, or a pi-bridge mirror).
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// The watcher learned from the pi bridge's session map that this conversation backs a pi session.
    pub fn hide(&mut self) {
        self.hidden = true;
    }

    pub fn attach_meta(&mut self, meta: &AgySubagentMeta, now: u64) -> Option<AgentEvent> {
        if self.hidden
            || self.conversation.is_empty()
            || meta.parent_session_id == self.session
        {
            return None;
        }
        let changed = !self.meta_attached
            || self.parent_session_id.as_deref() != Some(meta.parent_session_id.as_str())
            || self.actor.as_deref() != Some(meta.actor.as_str())
            || (self.model.is_none() && meta.model.is_some());
        self.parent_session_id = Some(meta.parent_session_id.clone());
        self.actor = Some(meta.actor.clone());
        self.actor_id = Some(self.conversation.clone());
        if self.model.is_none() {
            self.model = meta.model.clone();
            self.effort = meta.effort.clone();
        }
        if self.project.is_none() {
            self.project = meta.project.clone();
        }
        if !changed {
            return None;
        }
        self.meta_attached = true;
        let mut e = AgentEvent::new(Agent::Agy, &self.session, now, Kind::SessionStart);
        e.id = format!("{}:meta", self.session);
        e.source = Some("Antigravity CLI".into());
        e.status = Some(Status::Ok);
        self.enrich(&mut e);
        e.text = meta.brief.clone();
        Some(e)
    }

    fn enrich(&self, e: &mut AgentEvent) {
        e.parent_session_id = self.parent_session_id.clone();
        e.actor = self.actor.clone();
        e.actor_id = self.actor_id.clone();
        if e.model.is_none() {
            e.model = self.model.clone();
        }
        if e.effort.is_none() {
            e.effort = self.effort.clone();
        }
        if e.project.is_none() {
            e.project = self.project.clone();
        }
    }

    pub fn parse_line(&mut self, line: &str, now: u64, capture: bool) -> Vec<AgentEvent> {
        if line.len() > 1024 * 1024 || self.hidden { return vec![]; }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![]; };
        let Some(step) = v["step_index"].as_u64() else { return vec![]; };
        let error = v["status"] == "ERROR";
        let done = v["status"] == "DONE";

        let generic = v["source"] == "MODEL" && v["type"] == "GENERIC";
        // Do not register stale or duplicate creation records before the normal dedupe guard.
        if done && generic && !self.seen.contains(&step) && !self.floor.is_some_and(|f| step <= f) {
            if let Some(content) = v["content"].as_str() {
                if let Some((child_id, project)) = parse_created_subagent(content) {
                    if child_id != self.conversation && !self.seen.contains(&step) {
                        let pending = if !self.pending_spawns.is_empty() {
                            Some(self.pending_spawns.remove(0))
                        } else {
                            None
                        };
                        if self.project.is_none() && project.is_some() {
                            self.project = project.clone();
                        }
                        if self.spawned.len() < 64 {
                            let (model, effort) = match pending.as_ref().and_then(|p| p.model.clone()) {
                                Some(m) => (Some(m), pending.as_ref().and_then(|p| p.effort.clone())),
                                None => (self.model.clone(), self.effort.clone()),
                            };
                            self.spawned.insert(
                                child_id.clone(),
                                AgySubagentMeta {
                                    child_conversation: child_id,
                                    parent_session_id: self.session.clone(),
                                    actor: pending.as_ref().map(|p| p.actor.clone()).unwrap_or_else(|| "subagent".to_owned()),
                                    model,
                                    effort,
                                    project: project.or_else(|| self.project.clone()),
                                    brief: pending.as_ref().and_then(|p| p.prompt.clone()),
                                },
                            );
                        }
                    }
                }
            }
        }

        // Subagent conversations start at step 0 with a SYSTEM_MESSAGE carrying `sender=<parent-uuid>`.
        let subagent_prompt = if done && v["source"] == "SYSTEM" && v["type"] == "SYSTEM_MESSAGE" {
            v["content"].as_str().and_then(parse_subagent_prompt).filter(|(sender, _)| {
                *sender != self.conversation
                    && (step == 0 || self.parent_session_id.as_deref() == Some(&format!("agy:{sender}")))
            })
        } else {
            None
        };

        let user = (v["source"] == "USER_EXPLICIT" && v["type"] == "USER_INPUT") || subagent_prompt.is_some();
        if let Some((sender, prompt_body)) = subagent_prompt {
            if crate::assistant::starts_with_inference_marker(prompt_body) {
                self.hidden = true;
                return vec![];
            }
            if self.parent_session_id.is_none() {
                self.parent_session_id = Some(format!("agy:{sender}"));
            }
            if self.actor.is_none() {
                self.actor = Some("subagent".to_owned());
            }
            if self.actor_id.is_none() {
                self.actor_id = Some(self.conversation.clone());
            }
        } else if user {
            if let Some(s) = v["content"].as_str() {
                if crate::assistant::starts_with_inference_marker(user_request(s)) {
                    // Radar's assistant starts its prompt with a marker; its sessions must not summarise themselves.
                    self.hidden = true;
                    return vec![];
                }
                if is_pi_bridge_request(s) {
                    // The pi session already shows this work, with its parent, role and project.
                    self.hidden = true;
                    return vec![];
                }
                if let Some((m, eff)) = parse_model_selection(s) {
                    self.model = Some(m);
                    self.effort = eff;
                }
            }
        }
        let response = v["source"] == "MODEL" && v["type"] == "PLANNER_RESPONSE";
        // A cancelled turn: AGY marks the planner's response, or the tool step it had started, CANCELED and writes
        // nothing else until the next prompt.
        let cancelled = v["status"] == "CANCELED" && (response || generic);
        if (!error && !cancelled && (!done || (!user && !response && !generic)))
            || self.floor.is_some_and(|f| step <= f) || !self.seen.insert(step) { return vec![]; }
        if self.seen.len() > 8192 { self.floor = self.seen.pop_first(); }
        let ts = v["created_at"].as_str().and_then(parse_iso_ms).unwrap_or(now);

        // A cancelled response launched nothing: its sub-agent calls are not pending.
        if response && !cancelled {
            for tool in v["tool_calls"].as_array().into_iter().flatten().take(100) {
                let Some(name) = tool["name"].as_str() else { continue; };
                if name == "invoke_subagent" || name.ends_with(":invoke_subagent") {
                    let role = clean_arg(&tool["args"]["Role"]);
                    let type_name = clean_arg(&tool["args"]["TypeName"]);
                    let raw_model = clean_arg(&tool["args"]["Model"])
                        .filter(|m| !m.eq_ignore_ascii_case("inherit"));
                    let (model, effort) = match raw_model.as_deref().and_then(split_model_and_effort) {
                        Some((m, eff)) => (Some(m), eff),
                        None => (None, None),
                    };
                    let actor = role.or(type_name).unwrap_or_else(|| "subagent".to_owned());
                    // Held in memory only (bounded); it never leaves the parser with capture off: `withhold_capture` strips the
                    // metadata event's text in every watcher sink, exactly like every other captured body.
                    let prompt = unquote_arg_str(&tool["args"]["Prompt"]).map(|p| cap(p.trim(), 300)).filter(|p| !p.is_empty());
                    if self.pending_spawns.len() < 64 {
                        self.pending_spawns.push(PendingSpawn { actor, model, effort, prompt });
                    }
                }
            }
        }

        let make_event = |parser: &Self, kind, suffix: &str| {
            let mut e = AgentEvent::new(Agent::Agy, &parser.session, ts, kind);
            e.id = format!("{}:{step}:{suffix}", parser.session);
            e.source = Some("Antigravity CLI".into());
            e.status = Some(if error { Status::Error } else { Status::Ok });
            parser.enrich(&mut e);
            e
        };
        if cancelled {
            // Like the other parsers' aborted turns: interrupted, not at rest and not still working. Its body is not kept.
            let mut e = make_event(self, Kind::TurnEnd, "cancelled");
            e.detail = Some(crate::model::TURN_ABORTED.into());
            return vec![e];
        }
        if error {
            let mut e = make_event(self, Kind::Error, "error");
            e.detail = Some(if generic { "GENERIC ERROR; tool correlation unknown" } else { "Native transcript record reported ERROR" }.into());
            if generic && capture { e.text = v["content"].as_str().map(|s| cap(s, 4000)); }
            return vec![e];
        }
        if generic {
            let mut e = make_event(self, Kind::Observation, "observation");
            e.detail = Some("GENERIC DONE; tool correlation unknown".into());
            if capture { e.text = v["content"].as_str().map(|s| cap(s, 4000)); }
            return vec![e];
        }
        let mut out = Vec::new();
        if response {
            let mut call = make_event(self, Kind::ModelCall, "call");
            let tokens = Tokens { input: v["input_tokens"].as_u64(), output: v["output_tokens"].as_u64(), cached: v["cache_read_tokens"].as_u64() };
            if tokens != Tokens::default() { call.tokens = Some(tokens); }
            call.measured = Measured::call(agy_call(&v, &call.id, ts));
            out.push(call);
        }
        if user || v["content"].is_string() {
            let mut e = make_event(self, if user { Kind::Prompt } else { Kind::Message }, "content");
            e.asks = !user && v["content"].as_str().is_some_and(crate::model::asks_user);
            if !user { e.measured = v["content"].as_str().and_then(Measured::answer); }
            if capture {
                if let Some((_, prompt_body)) = subagent_prompt {
                    e.text = Some(cap(prompt_body, 4000));
                } else {
                    e.text = v["content"].as_str()
                        .map(|s| cap(if user { user_request(s) } else { s }, 4000));
                }
            }
            out.push(e);
            if subagent_prompt.is_some() {
                let mut pending = make_event(self, Kind::ModelCall, "pending");
                pending.status = Some(Status::Pending);
                out.push(pending);
            }
        }
        if response {
            for (i, tool) in v["tool_calls"].as_array().into_iter().flatten().take(100).enumerate() {
                let Some(name) = tool["name"].as_str() else { continue; };
                // Message is deliberately not ToolStart: no verified completion/correlation exists.
                let mut e = make_event(self, Kind::Message, &format!("request-{i}"));
                e.tool = Some(cap(name, 80));
                e.detail = Some(describe_agy_tool_call(name, &tool["args"], capture));
                out.push(e);
            }
            // A response that asks for no tools is the answer: the turn is over.
            if v["tool_calls"].as_array().map_or(true, |t| t.is_empty()) {
                out.push(make_event(self, Kind::TurnEnd, "end"));
            }
        }
        out
    }
}

fn unquote_arg_str(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    if s.starts_with('"') && s.ends_with('"') {
        if let Ok(parsed) = serde_json::from_str::<String>(s) {
            return Some(parsed);
        }
    }
    Some(s.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(s).to_owned())
}

fn line_count(s: &str) -> usize {
    if s.is_empty() { 0 } else { s.lines().count().max(1) }
}

fn agy_diff_stat(args: &Value) -> Option<String> {
    if let (Some(target), Some(replacement)) = (unquote_arg_str(&args["Target"]), unquote_arg_str(&args["Replacement"])) {
        return Some(format!("+{}/-{}", line_count(&replacement), line_count(&target)));
    }
    if let Some(chunks) = args["ReplacementChunks"].as_array() {
        let mut added = 0usize;
        let mut removed = 0usize;
        for c in chunks.iter().take(50) {
            if let Some(r) = unquote_arg_str(&c["ReplacementContent"]) { added += line_count(&r); }
            if let Some(t) = unquote_arg_str(&c["TargetContent"]) { removed += line_count(&t); }
        }
        if added > 0 || removed > 0 {
            return Some(format!("+{added}/-{removed}"));
        }
    }
    if let Some(content) = unquote_arg_str(&args["Content"]) {
        return Some(format!("+{}", line_count(&content)));
    }
    None
}

/// Strips what a capture-off sink must not see from an event parsed while capture was on:
/// the body text and the tool path folded into a tool request's detail.
pub fn withhold_capture(e: &mut AgentEvent) {
    e.text = None;
    if e.kind == Kind::Message && e.id.contains(":request-") {
        if let Some(name) = e.tool.as_deref() {
            e.detail = Some(describe_agy_tool_call(name, &Value::Null, false));
        }
    }
}

fn describe_agy_tool_call(name: &str, args: &Value, capture: bool) -> String {
    if capture {
        let raw_path = ["Path", "TargetFile", "AbsolutePath", "file_path", "path", "SearchPath", "DirectoryPath"]
            .iter()
            .find_map(|k| unquote_arg_str(&args[*k]));
        if let Some(raw) = raw_path {
            let cleaned = clean_file_uri(raw.lines().next().unwrap_or("").trim());
            if !cleaned.is_empty() && !cleaned.chars().any(char::is_control) {
                let p = cap(&cleaned, 140);
                if let Some(delta) = agy_diff_stat(args) {
                    return format!("{p} ({delta})");
                }
                return p;
            }
        }
    }
    format!("Tool request: {} (completion unavailable)", cap(name, 80))
}

pub fn split_model_and_effort(raw: &str) -> Option<(String, Option<String>)> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 80 || s.chars().any(char::is_control) {
        return None;
    }
    if let Some((base, rest)) = s.rsplit_once(" (") {
        if let Some(eff) = rest.strip_suffix(')') {
            let eff_low = eff.trim().to_ascii_lowercase();
            if matches!(eff_low.as_str(), "low" | "medium" | "high" | "xhigh" | "max") {
                let model = base.trim();
                if !model.is_empty() {
                    return Some((model.to_owned(), Some(eff_low)));
                }
            }
        }
    }
    Some((s.to_owned(), None))
}

fn parse_model_selection(text: &str) -> Option<(String, Option<String>)> {
    let (_, inner) = text.rsplit_once("<USER_SETTINGS_CHANGE>")?;
    let (block, _) = inner.split_once("</USER_SETTINGS_CHANGE>")?;
    let (_, after_key) = block.rsplit_once("`Model Selection`")?;
    let (_, after_to) = after_key.split_once(" to ")?;
    let line = after_to.lines().next()?.trim();
    let raw = line
        .split_once(". ")
        .map(|(head, _)| head)
        .unwrap_or_else(|| line.strip_suffix('.').unwrap_or(line))
        .trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
        return None;
    }
    split_model_and_effort(raw)
}

pub(crate) fn safe_conv_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 160 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn clean_arg(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    let unquoted = s.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(s).trim();
    if unquoted.is_empty() || unquoted.len() > 80 || unquoted.chars().any(char::is_control) {
        None
    } else {
        Some(unquoted.to_owned())
    }
}

fn clean_file_uri(uri: &str) -> String {
    let t = uri.trim();
    t.strip_prefix("file:///")
        .or_else(|| t.strip_prefix("file://"))
        .unwrap_or(t)
        .to_owned()
}

fn parse_created_subagent(text: &str) -> Option<(String, Option<String>)> {
    let (_, after) = text.split_once("Created the following subagent:")?;
    let start = after.find('{')?;
    let end = after.rfind('}')?;
    if end <= start {
        return None;
    }
    let v: Value = serde_json::from_str(&after[start..=end]).ok()?;
    let id = v["conversationId"].as_str()?.trim();
    if !safe_conv_id(id) {
        return None;
    }
    let project = v["workspaceUris"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .map(clean_file_uri)
        .filter(|s| !s.is_empty());
    Some((id.to_owned(), project))
}

fn parse_subagent_prompt(text: &str) -> Option<(&str, &str)> {
    let (_, inner) = text.rsplit_once("<SYSTEM_MESSAGE>")?;
    let (block, _) = inner.rsplit_once("</SYSTEM_MESSAGE>")?;
    let msg = block.trim().strip_prefix("[Message]")?.trim_start();
    let (_, after_sender) = msg.split_once("sender=")?;
    let (sender, rest) = after_sender.split_once(char::is_whitespace)?;
    if !safe_conv_id(sender) {
        return None;
    }
    let (_, content) = rest.split_once("content=")?;
    let body = content.trim();
    if body.is_empty() {
        return None;
    }
    Some((sender, body))
}

/// A request that opens with the bridge's system prompt, wrapped in the CLI envelope or not (whatever blocks follow it).
fn is_pi_bridge_request(text: &str) -> bool {
    let head = text.trim_start();
    head.strip_prefix("<USER_REQUEST>").unwrap_or(head).trim_start().starts_with(PI_BRIDGE_MARKER)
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

/// Whether one AGY JSONL transcript record carries Radar's own-inference prompt marker.
pub(crate) fn is_own_inference_line(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return false };
    let Some(content) = v["content"].as_str() else { return false };
    if v["source"] == "USER_EXPLICIT" && v["type"] == "USER_INPUT" {
        return crate::assistant::starts_with_inference_marker(user_request(content));
    }
    if v["source"] == "SYSTEM" && v["type"] == "SYSTEM_MESSAGE" {
        if let Some((_, prompt_body)) = parse_subagent_prompt(content) {
            return crate::assistant::starts_with_inference_marker(prompt_body);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const USER: &str = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-11-02T03:00:00Z","content":"synthetic prompt"}"#;
    pub const RESPONSE: &str = r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","input_tokens":1,"cache_read_tokens":0,"output_tokens":2,"content":"synthetic response","thinking":"SECRET_THINKING","tool_calls":[{"name":"run_command","args":{"CommandLine":"SECRET_ARGS"}}]}"#;
    #[test]
    fn agy_generic_observation_body_and_error_capture() {
        for capture in [false, true] {
            let mut p = AgyParser::new("synthetic");
            let record = |step, status, body: &str| serde_json::json!({"step_index":step,"source":"MODEL","type":"GENERIC","status":status,"content":body,"thinking":"SECRET"}).to_string();
            assert!(p.parse_line(&record(1, "RUNNING", "partial"), 1, capture).is_empty());
            assert!(p.parse_line(&record(1, "UNKNOWN", "partial"), 1, capture).is_empty());
            let done = p.parse_line(&record(1, "DONE", "<synthetic>"), 2, capture);
            assert_eq!(done.len(), 1);
            assert_eq!(serde_json::to_value(&done[0]).unwrap()["kind"], "observation");
            assert_eq!(done[0].text.as_deref(), capture.then_some("<synthetic>"));
            assert!(done[0].tool.is_none() && done[0].call_id.is_none() && done[0].tokens.is_none());
            assert!(p.parse_line(&record(1, "DONE", "again"), 3, capture).is_empty());
            let error = p.parse_line(&record(2, "ERROR", "failure body"), 4, capture);
            assert_eq!(error.len(), 1);
            assert_eq!(error[0].kind, Kind::Error);
            assert_eq!(error[0].text.as_deref(), capture.then_some("failure body"));
            assert!(!serde_json::to_string(&error).unwrap().contains("SECRET"));
        }
    }

    #[test]
    fn agy_generic_error_preserves_error_kind_and_captured_body() {
        let line = r#"{"step_index":1,"source":"MODEL","type":"GENERIC","status":"ERROR","content":"synthetic error"}"#;
        for capture in [false, true] {
            let events = AgyParser::new("error").parse_line(line, 1, capture);
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].kind, Kind::Error);
            assert_eq!(events[0].text.as_deref(), capture.then_some("synthetic error"));
            assert!(events[0].tool.is_none() && events[0].call_id.is_none());
        }
    }

    #[test]
    fn agy_generic_limits_pending_final_and_floor() {
        let record = |step, status, content: &str| serde_json::json!({"step_index":step,"source":"MODEL","type":"GENERIC","status":status,"content":content}).to_string();
        let mut p = AgyParser::new("limits");
        for status in ["RUNNING", "UNKNOWN"] { assert!(p.parse_line(&record(1, status, "partial"), 1, true).is_empty()); }
        let long = "🦀".repeat(4001);
        let done = p.parse_line(&record(1, "DONE", &long), 2, true);
        assert_eq!(done[0].text.as_ref().unwrap().chars().count(), 4000);
        assert!(done[0].text.as_ref().unwrap().ends_with('…'));
        assert!(p.parse_line(&record(2, "RUNNING", "partial"), 3, true).is_empty());
        let error = p.parse_line(&record(2, "ERROR", &long), 4, true);
        assert_eq!(error[0].kind, Kind::Error);
        assert_eq!(error[0].text.as_ref().unwrap().chars().count(), 4000);
        assert!(p.parse_line(&record(2, "DONE", "late"), 5, true).is_empty());
        for step in 3..=8194 { assert_eq!(p.parse_line(&record(step, "DONE", "x"), 6, true).len(), 1); }
        assert!(p.parse_line(&record(1, "DONE", "stale"), 7, true).is_empty());
        assert!(p.parse_line(&record(2, "ERROR", "stale"), 7, true).is_empty());
        assert!(p.parse_line(&record(3, "DONE", "duplicate"), 7, true).is_empty());
        assert_eq!(p.parse_line(&record(8195, "DONE", "new"), 8, true).len(), 1);
    }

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
        let ws = crate::assistant_agy::default_workspace().to_string_lossy().into_owned();
        let mut by_ws = AgyParser::new("radar-ws");
        by_ws.set_defaults(Some(&ws), None);
        assert!(by_ws.is_hidden());
        assert!(by_ws.parse_line(&record(0, "hello"), 1, true).is_empty());
        assert!(is_own_inference_line(&record(0, &format!("<USER_REQUEST>\n{mark}\nhi\n</USER_REQUEST>"))));
        assert!(!is_own_inference_line(&record(0, &format!("explain {mark}"))));
    }
    /// The pi Antigravity bridge backs every pi session that runs a Gemini model with one native conversation. That
    /// conversation is the pi session's engine, not another agent: the pi session is the record of that work.
    #[test]
    fn pi_bridge_mirror_conversations_produce_no_events_at_all() {
        let record = |step: u64, text: &str| serde_json::json!({"step_index":step,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":text}).to_string();
        let request = "[The following is the system prompt of the pi session that spawned this conversation: operating instructions plus project context (AGENTS.md files). Apply it for this whole conversation.]\n\nYou are a coding assistant running inside pi, a coding agent harness.\n[END SYSTEM PROMPT]\n\n---\n\nhola, puedes enviar un subagente explorador para simplemente probar?";
        let enveloped = format!("<USER_REQUEST>\n{request}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-11-22T18:36:27-03:00.\n</ADDITIONAL_METADATA>\n<USER_SETTINGS_CHANGE>\nThe user changed setting `Model Selection` from None to Gemini 4 Neon (High).\n</USER_SETTINGS_CHANGE>");
        let notice = "<USER_REQUEST>\nAntigravity background task watcher: no writer observed on task-44, task-39 for a while\n</USER_REQUEST>";
        let meta = AgySubagentMeta { child_conversation: "mirror".into(), parent_session_id: "agy:other".into(), actor: "Explorer".into(), model: None, effort: None, project: None, brief: None };
        for capture in [true, false] {
            for first in [enveloped.as_str(), request] {
                let mut mirror = AgyParser::new("mirror");
                assert!(mirror.parse_line(&record(0, first), 1, capture).is_empty(), "the bridge's system prompt is not the user's message");
                assert!(mirror.is_hidden());
                assert!(mirror.parse_line(RESPONSE, 2, capture).is_empty(), "the rest of the mirror stays hidden");
                assert!(mirror.parse_line(&record(5, notice), 3, capture).is_empty(), "bridge notices stay hidden too");
                assert!(mirror.attach_meta(&meta, 4).is_none());
            }
            // The watcher can also learn it from the bridge's own session map (no marker when the bridge sends no system prompt).
            let mut mapped = AgyParser::new("mapped");
            mapped.hide();
            assert!(mapped.parse_line(&record(0, "synthetic"), 1, capture).is_empty());
            assert!(mapped.parse_line(RESPONSE, 2, capture).is_empty());
            // A user who quotes the marker is still the user.
            let mut plain = AgyParser::new("user-chat");
            assert_eq!(plain.parse_line(&record(0, &format!("por qué veo esto: {request}")), 1, capture).len(), 1);
            assert!(!plain.is_hidden());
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
    /// QA finding 6: AGY records a cancelled turn as a `CANCELED` step (the planner's own response, or the tool step it
    /// had started, seen in real transcripts), and writes nothing else until the next prompt. That step ends the turn as
    /// interrupted, so Radar stops saying «trabajando»; a model call after a cancelled tool step is work again.
    #[test]
    fn agy_cancelled_step_ends_the_turn_as_interrupted_not_working() {
        let cancelled_answer = r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"CANCELED","created_at":"2026-11-02T03:00:01Z","input_tokens":1,"cache_read_tokens":0,"output_tokens":0,"thinking":"SECRET_THINKING"}"#;
        let cancelled_tool = r#"{"step_index":2,"source":"MODEL","type":"GENERIC","status":"CANCELED","created_at":"2026-11-02T03:00:02Z","content":"SECRET_OUTPUT"}"#;
        let state = |lines: &[&str]| {
            let mut p = AgyParser::new("cancel");
            let events: Vec<_> = lines.iter().enumerate().flat_map(|(i, l)| p.parse_line(l, 10 + i as u64, true)).collect();
            (crate::assistant::session_rows(&events)[0].state, events)
        };
        let (s, events) = state(&[USER, cancelled_answer]);
        assert_eq!(s, "interrupted", "{events:?}");
        let end = events.iter().find(|e| e.kind == Kind::TurnEnd).unwrap();
        assert_eq!(end.detail.as_deref(), Some(crate::model::TURN_ABORTED));
        assert!(end.text.is_none(), "a cancelled step's body is never captured");
        let (s, events) = state(&[USER, RESPONSE, cancelled_tool]);
        assert_eq!(s, "interrupted", "{events:?}");
        assert!(events.iter().all(|e| e.text.as_deref() != Some("SECRET_OUTPUT")));
        let resumed = r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","input_tokens":1,"cache_read_tokens":0,"output_tokens":2,"tool_calls":[{"name":"run_command","args":{}}]}"#;
        assert_eq!(state(&[USER, RESPONSE, cancelled_tool, resumed]).0, "working", "work after the cancelled step is working again");
        assert_eq!(state(&[USER, cancelled_answer, USER.replace("\"step_index\":0", "\"step_index\":4").as_str()]).0, "working");
        // The same step twice is one event, like every other record.
        let mut p = AgyParser::new("dup");
        assert_eq!(p.parse_line(cancelled_answer, 1, true).len(), 1);
        assert!(p.parse_line(cancelled_answer, 2, true).is_empty());
    }

    #[test]
    fn agy_parser_rejects_unverified_records_caps_text_and_reports_errors() {
        let mut p = AgyParser::new("x");
        for line in ["garbage", r#"{"step_index":1,"type":"SYSTEM_MESSAGE","source":"SYSTEM","status":"DONE","content":"private"}"#, r#"{"step_index":2,"type":"PLANNER_RESPONSE","source":"MODEL","status":"RUNNING"}"#] {
            assert!(p.parse_line(line, 1, true).is_empty());
        }
        let error = p.parse_line(r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"ERROR","content":"private"}"#, 1, true);
        assert_eq!(error.len(), 1);
        assert_eq!(error[0].kind, Kind::Error);
        assert_eq!(error[0].text.as_deref(), Some("private"));
        let line = serde_json::json!({"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"é".repeat(5000)}).to_string();
        assert!(p.parse_line(&line, 1, true)[1].text.as_ref().unwrap().chars().count() <= 4001);
        assert!(p.parse_line(&"x".repeat(1024 * 1024 + 1), 1, true).is_empty());
    }

    #[test]
    fn agy_subagent_links_to_parent_from_step_zero_and_adopts_parent_invoke_metadata() {
        let mut parent = AgyParser::new("parent-uuid");
        let _ = parent.parse_line(USER, 10, true);
        let invoke = serde_json::json!({
            "step_index": 1,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "content": "Launching explorer",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": {
                    "Model": "\"flash\"",
                    "Prompt": "\"Find files\"",
                    "Role": "\"Codebase Researcher\"",
                    "TypeName": "\"research\""
                }
            }]
        }).to_string();
        let _ = parent.parse_line(&invoke, 11, true);
        let created = serde_json::json!({
            "step_index": 2,
            "source": "MODEL",
            "type": "GENERIC",
            "status": "DONE",
            "content": "Created At: 2026-11-02T23:49:35-03:00\nCompleted At: 2026-11-02T23:49:37-03:00\nCreated the following subagent:\n{\n  \"conversationId\":  \"child-uuid\",\n  \"logAbsoluteUri\":  \"file:///C:/Users/dev/.gemini/antigravity-cli/brain/child-uuid/.system_generated/logs/transcript.jsonl\",\n  \"workspaceUris\":  [\n    \"file:///C:/Users/dev/agent-radar\"\n  ]\n}\nThe subagent will send you a message when it has completed its task."
        }).to_string();
        let creation = parent.parse_line(&created, 12, true);
        assert_eq!(creation.len(), 1);
        assert_eq!(creation[0].kind, Kind::Observation);
        assert!(parent.parse_line(&created, 13, true).is_empty());
        let meta = parent.spawned().get("child-uuid").expect("parent recorded spawned subagent metadata");
        assert_eq!(meta.parent_session_id, "agy:parent-uuid");
        assert_eq!(meta.actor, "Codebase Researcher");
        assert_eq!(meta.model.as_deref(), Some("flash"));
        assert_eq!(meta.project.as_deref(), Some("C:/Users/dev/agent-radar"));

        // Child starts with step_index 0 SYSTEM_MESSAGE carrying sender=parent-uuid.
        let mut child = AgyParser::new("child-uuid");
        let step0 = serde_json::json!({
            "step_index": 0,
            "source": "SYSTEM",
            "type": "SYSTEM_MESSAGE",
            "status": "DONE",
            "created_at": "2026-11-03T02:49:37Z",
            "content": "The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-11-03T02:49:37Z sender=parent-uuid priority=MESSAGE_PRIORITY_HIGH content=Find files in repo\n</SYSTEM_MESSAGE>"
        }).to_string();
        let evs = child.parse_line(&step0, 20, true);
        assert_eq!(evs.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::Prompt, Kind::ModelCall]);
        assert_eq!(evs[0].parent_session_id.as_deref(), Some("agy:parent-uuid"));
        assert_eq!(evs[0].actor.as_deref(), Some("subagent"));
        assert_eq!(evs[0].actor_id.as_deref(), Some("child-uuid"));
        assert_eq!(evs[0].text.as_deref(), Some("Find files in repo"));
        assert_eq!(evs[1].status, Some(Status::Pending));

        // Attaching parent metadata upgrades role/model/project and emits one SessionStart update.
        let update = child.attach_meta(meta, 21).expect("metadata update event");
        assert_eq!(update.kind, Kind::SessionStart);
        assert_eq!(update.parent_session_id.as_deref(), Some("agy:parent-uuid"));
        assert_eq!(update.actor.as_deref(), Some("Codebase Researcher"));
        assert_eq!(update.actor_id.as_deref(), Some("child-uuid"));
        assert_eq!(update.model.as_deref(), Some("flash"));
        assert_eq!(update.project.as_deref(), Some("C:/Users/dev/agent-radar"));
        assert_eq!(update.text.as_deref(), Some("Find files"), "the spawn brief rides on the metadata update (capture on)");
    }

    #[test]
    fn agy_spawn_brief_follows_the_child_only_when_capture_is_on() {
        let long_prompt = format!("Revisa el parser api_key=sk-secret1234567890 {}", "y".repeat(500));
        for capture in [true, false] {
            let mut parent = AgyParser::new("parent-uuid");
            let invoke = serde_json::json!({
                "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Launching",
                "tool_calls": [{"name": "invoke_subagent", "args": {"Prompt": format!("\"{long_prompt}\""), "Role": "\"Reviewer\""}}]
            }).to_string();
            let _ = parent.parse_line(&invoke, 11, capture);
            let created = serde_json::json!({
                "step_index": 2, "source": "MODEL", "type": "GENERIC", "status": "DONE",
                "content": "Created the following subagent:\n{\n  \"conversationId\": \"child-uuid\"\n}\n"
            }).to_string();
            let _ = parent.parse_line(&created, 12, capture);
            let meta = parent.spawned().get("child-uuid").expect("spawned").clone();
            let mut child = AgyParser::new("child-uuid");
            let update = child.attach_meta(&meta, 21).expect("metadata update event");
            if capture {
                let brief = update.text.clone().expect("brief attached to the child");
                assert!(brief.starts_with("Revisa el parser"), "{brief}");
                assert!(brief.chars().count() <= 300, "bounded");
            } else {
                assert!(meta.brief.is_some(), "held in memory so a later capture-on sink can show it");
            }
            // The sink-side guard strips it again when capture is switched off after parsing.
            let mut stripped = update.clone();
            withhold_capture(&mut stripped);
            assert!(stripped.text.is_none());
        }
    }

    #[test]
    fn agy_parser_extracts_model_effort_from_user_settings_and_defaults() {
        let mut p = AgyParser::new("conv-model");
        p.set_defaults(Some("C:\\Users\\dev\\agent-radar"), Some("Claude Sonnet 4.6 (Medium)"));
        let step0 = serde_json::json!({
            "step_index": 0,
            "source": "USER_EXPLICIT",
            "type": "USER_INPUT",
            "status": "DONE",
            "content": "<USER_REQUEST>\nhola\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-11-02T23:49:15-03:00.\n</ADDITIONAL_METADATA>\n<USER_SETTINGS_CHANGE>\nThe user changed setting `Model Selection` from None to Gemini 4 Argon (High). No need to comment on this change if the user doesn't ask about it.\n</USER_SETTINGS_CHANGE>"
        }).to_string();
        let evs = p.parse_line(&step0, 10, true);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].project.as_deref(), Some("C:\\Users\\dev\\agent-radar"));
        assert_eq!(evs[0].model.as_deref(), Some("Gemini 4 Argon"));
        assert_eq!(evs[0].effort.as_deref(), Some("high"));

        // Subsequent model response carries the active model and effort, and `inherit` subagent inherits them.
        let resp = serde_json::json!({
            "step_index": 1,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "content": "Delegating",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": {
                    "Model": "\"inherit\"",
                    "Role": "\"Writer\"",
                    "TypeName": "\"self\""
                }
            }]
        }).to_string();
        let r_evs = p.parse_line(&resp, 11, true);
        assert_eq!(r_evs[0].model.as_deref(), Some("Gemini 4 Argon"));
        assert_eq!(r_evs[0].effort.as_deref(), Some("high"));

        let created = serde_json::json!({
            "step_index": 2,
            "source": "MODEL",
            "type": "GENERIC",
            "status": "DONE",
            "content": "Created the following subagent:\n{\n  \"conversationId\": \"child-inherit\"\n}\n"
        }).to_string();
        let _ = p.parse_line(&created, 12, true);
        let meta = p.spawned().get("child-inherit").expect("inherited subagent");
        assert_eq!(meta.model.as_deref(), Some("Gemini 4 Argon"));
        assert_eq!(meta.effort.as_deref(), Some("high"));
        assert_eq!(meta.project.as_deref(), Some("C:\\Users\\dev\\agent-radar"));
    }

    #[test]
    fn agy_parser_extracts_file_paths_and_diff_stats_from_file_tools_when_capture_is_on() {
        let mut p = AgyParser::new("conv-files");
        let resp = serde_json::json!({
            "step_index": 1,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "content": "Updating files",
            "tool_calls": [
                {
                    "name": "read_file",
                    "args": { "Path": "\"C:\\\\Users\\\\dev\\\\agent-radar\\\\src-tauri\\\\src\\\\lib.rs\"" }
                },
                {
                    "name": "edit_file",
                    "args": {
                        "Path": "\"C:\\\\Users\\\\dev\\\\agent-radar\\\\ui\\\\app.js\"",
                        "Target": "\"old1\\nold2\"",
                        "Replacement": "\"new1\\nnew2\\nnew3\""
                    }
                },
                {
                    "name": "write_file",
                    "args": {
                        "Path": "\"C:\\\\Users\\\\dev\\\\agent-radar\\\\README.md\"",
                        "Content": "\"# Title\\nBody\\n\""
                    }
                }
            ]
        }).to_string();
        let evs = p.parse_line(&resp, 10, true);
        let details: Vec<_> = evs.iter().filter(|e| e.tool.is_some()).map(|e| (e.tool.as_deref(), e.detail.as_deref())).collect();
        assert_eq!(details, vec![
            (Some("read_file"), Some("C:\\Users\\dev\\agent-radar\\src-tauri\\src\\lib.rs")),
            (Some("edit_file"), Some("C:\\Users\\dev\\agent-radar\\ui\\app.js (+3/-2)")),
            (Some("write_file"), Some("C:\\Users\\dev\\agent-radar\\README.md (+2)")),
        ]);
    }
}

#[cfg(test)]
mod attention_tests {
    use super::*;

    #[test]
    fn an_agy_final_answer_that_asks_is_marked_and_the_users_own_question_is_not() {
        let asks = r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Encontré dos opciones.\n¿Cuál prefieres?\n1. A\n2. B"}"#;
        for capture in [false, true] {
            let evs = AgyParser::new("t").parse_line(asks, 1, capture);
            assert!(evs.iter().any(|e| e.kind == Kind::Message && e.asks), "capture {capture}");
        }
        let user = r#"{"step_index":4,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"¿qué hiciste?"}"#;
        assert!(AgyParser::new("t").parse_line(user, 1, true).iter().all(|e| !e.asks));
    }
}
