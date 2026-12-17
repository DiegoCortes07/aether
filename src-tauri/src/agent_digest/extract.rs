//! Pure extraction from retained records, never paths. Callers own reading/filtering/privacy.
//! Unsupported schemas emit nothing; unsupported fields remain unknown, never inferred.
use serde_json::Value;
use std::collections::VecDeque;

#[cfg(test)]
#[path = "opencode_tests.rs"]
mod opencode;
#[cfg(test)]
#[path = "agy_tests.rs"]
mod agy;

/// What `assistant::redact` leaves in place of a session UUID: the filtered reader masks the `sessionId` of every real
/// line, so a masked id means "identity not verifiable" (the reader already scoped the file to this session), never
/// "a foreign session". Any other id that differs is still a foreign line.
const MASKED_ID: &str = "[redacted]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source { Claude, Codex, Pi, OpenCode, Agy, Terminal, Unknown }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confidence { Unknown, Structured, TerminalPattern }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub source: Source,
    pub session_id: String,
    pub call_id: Option<String>,
    pub command: Option<String>,
    /// Exact signed JSON integer metadata only; never parsed from output text.
    pub exit_code: Option<i64>,
    pub errors: Vec<String>,
    pub traces: Vec<String>,
    pub files_modified: Vec<String>,
    pub confidence: Confidence,
}
struct Pending { id: String, command: Option<String>, file: Option<String> }

/// One source/session/actor stream per instance. Missing embedded identity means the
/// caller-selected stream; explicit contradictory identities are rejected.
pub struct Extractor {
    source: Source,
    session_id: String,
    actor: Option<String>,
    pending: VecDeque<Pending>,
}
impl Extractor {
    pub const MAX_PENDING_CALLS: usize = 128;
    pub fn new(source: Source, session_id: impl Into<String>) -> Self {
        Self { source, session_id: session_id.into(), actor: None, pending: VecDeque::new() }
    }
    pub fn for_actor(source: Source, session_id: impl Into<String>, actor: impl Into<String>) -> Self {
        Self { actor: Some(actor.into()), ..Self::new(source, session_id) }
    }
    fn empty(&self) -> Record {
        Record { source: self.source, session_id: self.session_id.clone(), call_id: None,
            command: None, exit_code: None, errors: vec![], traces: vec![],
            files_modified: vec![], confidence: Confidence::Unknown }
    }
    fn accepts(&self, raw: &Value) -> bool {
        for object in [raw, &raw["payload"]] {
            for key in ["sessionId", "session_id"] {
                if let Some(v) = object.get(key) {
                    if v.as_str() != Some(self.session_id.as_str()) && v.as_str() != Some(MASKED_ID) { return false; }
                }
            }
            for key in ["agentId", "actorId", "actor_id", "agent_id"] {
                if let Some(v) = object.get(key) {
                    if v.as_str().is_none() || v.as_str() != self.actor.as_deref() { return false; }
                }
            }
            // AGY's `source` is the step producer (MODEL/USER), not a harness discriminator.
            if let Some(v) = object.get("source").filter(|_| self.source != Source::Agy) {
                let name = match self.source { Source::Claude => "claude", Source::Codex => "codex", Source::Pi => "pi", Source::OpenCode => "opencode", Source::Agy => "agy", Source::Terminal => "terminal", Source::Unknown => "unknown" };
                if v.as_str() != Some(name) { return false; }
            }
        }
        true
    }
    fn remember(&mut self, pending: Pending) {
        if let Some(old) = self.pending.iter_mut().find(|p| p.id == pending.id) {
            // Ambiguous duplicate IDs must not overwrite the original with invented association.
            old.command = None;
            old.file = None;
            return;
        }
        if self.pending.len() == Self::MAX_PENDING_CALLS { self.pending.pop_front(); }
        self.pending.push_back(pending);
    }
    fn finish(&mut self, id: &str) -> (Record, Option<String>) {
        let pending = self.pending.iter().position(|p| p.id == id).and_then(|i| self.pending.remove(i));
        let mut record = self.empty();
        record.call_id = Some(id.into());
        record.confidence = Confidence::Structured;
        let mut file = None;
        if let Some(p) = pending { record.command = p.command; file = p.file; }
        (record, file)
    }
    /// Only explicit tool blocks are eligible, never conversation text. No recursion into
    /// progress/compaction: their stream identity and replay policy belong to future feeding.
    pub fn push(&mut self, raw: &Value) -> Vec<Record> {
        if !self.accepts(raw) { return vec![]; }
        match self.source {
            Source::Claude => self.claude(raw),
            Source::Codex => self.codex(raw),
            Source::Pi => self.pi(raw),
            Source::OpenCode => self.opencode(raw),
            Source::Agy => self.agy(raw),
            _ => vec![],
        }
    }
    fn claude(&mut self, raw: &Value) -> Vec<Record> {
        let Some(kind @ ("assistant" | "user")) = raw["type"].as_str() else { return vec![] };
        if raw["message"].get("role").is_some_and(|role| role.as_str() != Some(kind)) { return vec![]; }
        let Some(blocks) = raw["message"]["content"].as_array() else { return vec![] };
        let mut records = vec![];
        for block in blocks {
            match (kind, block["type"].as_str()) {
                ("assistant", Some("tool_use")) => {
                    let (Some(id), Some(tool)) = (identifier(&block["id"]), block["name"].as_str()) else { continue };
                    let input = &block["input"];
                    if !input.is_object() { continue; }
                    self.remember(Pending { id: id.into(),
                        command: (tool == "Bash").then(|| string(&input["command"])).flatten(),
                        file: matches!(tool, "Write" | "Edit").then(|| string(&input["file_path"])).flatten() });
                }
                ("user", Some("tool_result")) => {
                    let Some(id) = identifier(&block["tool_use_id"]) else { continue };
                    let (mut record, file) = self.finish(id);
                    let text = output_text(&block["content"]);
                    diagnostics(&text, &mut record);
                    if block["is_error"] == true && record.errors.is_empty() {
                        record.errors.extend(text.lines().filter(|s| !s.trim().is_empty()).map(str::to_owned));
                        if record.errors.is_empty() {
                            // Reports the explicit failure flag, not a quote from missing output.
                            record.errors.push("tool reported failure without diagnostic text".into());
                        }
                    }
                    if block["is_error"] == false {
                        record.files_modified.extend(file);
                    }
                    records.push(record);
                }
                _ => {}
            }
        }
        records
    }
    /// Pi (Gentle Shell) transcript records. Preserve exact signed integer job exit metadata;
    /// never infer an exit from output prose or coerce strings/objects into a code.
    /// Reasoning (`thinking`), assistant `text` and `image` blocks are never read.
    fn pi(&mut self, raw: &Value) -> Vec<Record> {
        if raw["type"].as_str() != Some("message") { return vec![] }
        let message = &raw["message"];
        let Some(role @ ("assistant" | "toolResult")) = message["role"].as_str() else { return vec![] };
        if role == "assistant" {
            for block in message["content"].as_array().into_iter().flatten() {
                if block["type"].as_str() != Some("toolCall") { continue; }
                let (Some(id), Some(tool)) = (identifier(&block["id"]), block["name"].as_str()) else { continue };
                let arguments = &block["arguments"];
                if !arguments.is_object() { continue; }
                self.remember(Pending { id: id.into(),
                    command: (tool == "bash").then(|| string(&arguments["command"])).flatten(),
                    file: matches!(tool, "edit" | "write").then(|| string(&arguments["path"])).flatten() });
            }
            return vec![];
        }
        let Some(id) = identifier(&message["toolCallId"]) else { return vec![] };
        let (mut record, file) = self.finish(id);
        record.exit_code = message["details"]["gentleJobs"]["exitCode"].as_i64();
        let text = output_text(&message["content"]);
        diagnostics(&text, &mut record);
        if message["isError"] == true && record.errors.is_empty() {
            record.errors.extend(text.lines().filter(|s| !s.trim().is_empty()).map(str::to_owned));
            if record.errors.is_empty() {
                record.errors.push("tool reported failure without diagnostic text".into());
            }
        }
        if message["isError"] == false {
            record.files_modified.extend(file);
        }
        vec![record]
    }
    /// AGY records are step observations, never adjacent tool-call/result associations.
    fn agy(&self, raw: &Value) -> Vec<Record> {
        let Some(step_index) = raw["step_index"].as_u64() else { return vec![]; };
        let Some(status @ ("ERROR" | "DONE")) = raw["status"].as_str() else { return vec![]; };
        let mut record = self.empty();
        record.confidence = Confidence::Structured;
        if status == "ERROR" {
            let text = output_text(&raw["content"]);
            record.errors.push(if text.trim().is_empty() {
                format!("step {step_index} reported an error without diagnostic text")
            } else { text });
        }
        vec![record]
    }
    /// Retained OpenCode tool parts contain input and outcome together; adjacency is not pairing.
    fn opencode(&self, raw: &Value) -> Vec<Record> {
        let mut records = Vec::new();
        for part in raw["content"].as_array().into_iter().flatten() {
            if part["type"] != "tool" { continue; }
            let state = &part["state"];
            let Some(status @ ("completed" | "error")) = state["status"].as_str() else { continue; };
            let id = if part.get("callID").is_some() { identifier(&part["callID"]) } else { identifier(&part["id"]) };
            let Some(id) = id else { continue; };
            let Some(tool) = part["tool"].as_str().or_else(|| part["name"].as_str()) else { continue; };
            let mut record = self.empty();
            record.call_id = Some(id.into());
            record.confidence = Confidence::Structured;
            if matches!(tool, "bash" | "shell") { record.command = string(&state["input"]["command"]); }
            if status == "completed" && matches!(tool, "edit" | "write") {
                record.files_modified.extend(string(&state["input"]["filePath"]).or_else(|| string(&state["input"]["path"])));
            }
            let output = state.get("output").or_else(|| state.get("content")).unwrap_or(&Value::Null);
            diagnostics(&output_text(output), &mut record);
            if status == "error" {
                let error = output_text(&state["error"]);
                if !error.trim().is_empty() { record.errors.push(error); }
                if record.errors.is_empty() { record.errors.push("tool reported failure without diagnostic text".into()); }
            }
            // No documented numeric exit metadata in this retained format; prose stays prose.
            records.push(record);
        }
        records
    }
    fn codex(&mut self, raw: &Value) -> Vec<Record> {
        let p = &raw["payload"];
        let Some(id) = identifier(&p["call_id"]) else { return vec![] };
        match (raw["type"].as_str(), p["type"].as_str()) {
            (Some("response_item"), Some("function_call")) => {
                let Some(name) = p["name"].as_str() else { return vec![] };
                let args = p["arguments"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
                let command = if matches!(name, "shell" | "exec_command") {
                    args.as_ref().and_then(|a| string(&a["command"]))
                } else { None };
                self.remember(Pending { id: id.into(), command, file: None });
                vec![]
            }
            (Some("response_item"), Some("custom_tool_call")) => {
                // Retained exec input is raw command text, not a JSON result envelope.
                let command = (p["name"] == "exec").then(|| string(&p["input"])).flatten();
                self.remember(Pending { id: id.into(), command, file: None });
                vec![]
            }
            (Some("event_msg"), Some("exec_command_end")) => {
                let (mut record, _) = self.finish(id);
                record.exit_code = p["exit_code"].as_i64();
                diagnostics(&output_text(&p["stdout"]), &mut record);
                diagnostics(&output_text(&p["stderr"]), &mut record);
                vec![record]
            }
            (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                let (mut record, _) = self.finish(id);
                diagnostics(&output_text(&p["output"]), &mut record);
                vec![record]
            }
            _ => vec![],
        }
    }
    /// Raw interactive output cannot establish command boundaries or numeric exits.
    pub fn terminal(&self, raw: &str) -> Record {
        let mut record = self.empty();
        if self.source == Source::Terminal {
            diagnostics(raw, &mut record);
            if !record.errors.is_empty() || !record.traces.is_empty() {
                record.confidence = Confidence::TerminalPattern;
            }
        }
        record
    }
}
fn identifier(v: &Value) -> Option<&str> { v.as_str().filter(|s| !s.is_empty()) }
fn string(v: &Value) -> Option<String> { identifier(v).map(str::to_owned) }
fn output_text(v: &Value) -> String {
    if let Some(text) = v.as_str() { return text.into(); }
    v.as_array().map(|parts| parts.iter().filter(|p| matches!(p["type"].as_str(), Some("text" | "input_text")))
        .filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}
// Qualified exception name, optionally followed by a structured error-code bracket.
// Validate the whole prefix so quotes and prose cannot masquerade as exception types.
fn exception_identifier(prefix: &str) -> bool {
    let name = if let Some((name, code)) = prefix.split_once('[') {
        let Some(code) = code.strip_suffix(']') else { return false };
        if code.is_empty() || !code.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
            return false;
        }
        name.trim_end()
    } else { prefix };
    let valid = name.split('.').all(|part| {
        let mut chars = part.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
    });
    valid && (name.ends_with("Error") || name.ends_with("Exception"))
}

/// Anchored diagnostic grammars, not a substring search for quoted 'error'. Preserve
/// original plain diagnostic lines (including whitespace). Only control-bearing output
/// uses the existing terminal cleaner; distill is deliberately not used: it rewrites lines.
/// This is not a universal language/stack parser; unknown output never implies success.
fn diagnostics(raw: &str, record: &mut Record) {
    let cleaned;
    let text = if raw.chars().any(|c| c.is_ascii_control() && !matches!(c, '\n' | '\t')) {
        cleaned = crate::terminal::protocol::strip_ansi(raw.as_bytes()).join("\n");
        cleaned.as_str()
    } else { raw };
    let mut in_frames = false;
    for line in text.lines() {
        let t = line.trim_start();
        let lower = t.to_ascii_lowercase();
        let error = lower.starts_with("error:") || lower.starts_with("error[")
            || lower.starts_with("npm err!") || lower.starts_with("npm error")
            || t.split_once(": ").is_some_and(|(kind, _)| exception_identifier(kind));
        if error { record.errors.push(line.into()); }
        let frame = t.starts_with("at ") && t.contains(':');
        if t == "Traceback (most recent call last):" || (frame && !in_frames) {
            record.traces.push(line.into());
        }
        in_frames = frame;
    }
}
