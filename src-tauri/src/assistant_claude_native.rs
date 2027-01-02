//! Claude Code with native tool calls over the MCP bridge (odd/tasks/aether-mcp-native.md T6, S1/S5/S8).
//!
//! `claude` is started in stream-json mode with AETHER's bridge as its only MCP server and no built-in tool: the model calls
//! AETHER's tools itself and every call reaches `Aether::dispatch_call` through `mcp_bridge` (S8). There is NO `--max-turns` in
//! this CLI (L8): the runner counts the model's turns in the stream and stops the CLI past the limit, and the wall clock is the
//! idle timeout. `--safe-mode` stays off (it turns MCP servers off); `--restricted`, `--strict-mcp-config` and
//! `--allowedTools mcp__aether` carry the isolation, and anything that is not an AETHER tool fails closed.
//!
//! The stream is read by `Stream`, a pure state machine fed line by line; the process code only moves bytes.
use crate::aether::latency::NativeTiming;
use crate::aether::mcp_rpc::{ToolHost, ToolResult, SERVER_NAME};
use crate::aether::native_turn::{NativeAnswer, NativeRequest, NativeRunner, NativeSession, BRIDGE_STATUS};
use crate::aether::turn_progress::MessageCalls;
use crate::aether::warm_slot::{
    bridge_exe_from_config, tools_signature, ConsoleSlot, PersistentBridge, WARM_IDLE_LIMIT, WARM_MAX_SESSIONS,
};
use crate::assistant::{valid_model, AssistantError};
use crate::assistant_claude::{parse_usage, provider_error, TOOL_USE};
use crate::opencode_process::{Failure, PersistentChild, MAX_INPUT};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A stream line longer than this is a protocol error, not something to keep reading.
pub(crate) const MAX_LINE: usize = 1 << 20;
/// How often the run looks at the cancel flag and the clock while the model works.
const POLL: Duration = Duration::from_millis(25);

/// Every flag but `--mcp-config`, `--model`, `--effort` and `--system-prompt-file`, in order. See `claude --help` (2.1.337) and
/// the one-shot provider's `ARGS`: the differences are the stream-json input and output, and no `--safe-mode`.
const ARGS: [&str; 20] = [
    "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
    "--tools", "",
    "--restricted", "--strict-mcp-config",
    "--allowedTools", "mcp__aether",
    "--disable-slash-commands", "--no-session-persistence", "--no-chrome",
    "--permission-mode", "dontAsk", "--permission-prompts", "none",
];

/// Tagged in `AssistantError::detail` when the Claude Code CLI process disconnects mid-turn
/// (broken pipe on stdin write or EOF on stdout before a result), so `native_turn` can retry or stop cleanly.
pub(crate) const DISCONNECTED: &str = "claude_cli_disconnected";

fn tool_use() -> AssistantError { AssistantError::new("tool_use", TOOL_USE) }
fn provider(message: &'static str) -> AssistantError { AssistantError::new("provider", message) }
fn disconnected(message: &'static str) -> AssistantError {
    AssistantError { detail: Some(DISCONNECTED.into()), ..provider(message) }
}

/// The CLI started without AETHER's tools. `status` is what its `init` says of the `aether` server (`None`: not listed): the
/// CLI gives no reason, so the status is kept in `detail` and the engine adds what it knows of its own bridge.
fn unconnected(status: Option<&str>) -> AssistantError {
    let word: String = status.unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(24).collect();
    let why = match (status, word.as_str()) {
        (None, _) => "no incluyó el servidor «aether» en su lista".to_owned(),
        (_, "failed") => "el servidor del puente falló al arrancar o al conectar (estado «failed»)".to_owned(),
        (_, "pending") => "el servidor del puente seguía conectando cuando empezó el turno (estado «pending»)".to_owned(),
        (_, "") => "no dio el estado del servidor del puente".to_owned(),
        (_, other) => format!("el servidor del puente quedó en estado «{other}»"),
    };
    let mut error = AssistantError::new("provider", format!("Claude Code no pudo conectar las herramientas de AETHER: {why}"));
    error.detail = Some(format!("{BRIDGE_STATUS}{}", if status.is_none() { "absent" } else if word.is_empty() { "unknown" } else { &word }));
    error
}

/// What one stream line means for the run.
pub(crate) enum Event {
    Ignore,
    Progress,
    /// A piece of the model's text, as it is written.
    Text(String),
    /// A native tool request which the Aether chat must authorize before Claude continues.
    Permission(NativePermission),
    NativeResults(Vec<(String, Option<bool>)>),
    /// The run's final answer.
    Done(NativeAnswer),
    /// The run must stop now (the CLI is killed by the caller) with this error.
    Fail(AssistantError),
}

pub(crate) struct NativePermission {
    request_id: String,
    tool_use_id: String,
    tool: String,
    input: Value,
}

#[derive(Clone, PartialEq)]
struct NativeCall {
    tool: String,
    input: Value,
}

/// The state of one run's stream. Pure: no process, no clock.
pub(crate) struct Stream {
    max_turns: u32,
    requested: String,
    /// `system/init` listed the `aether` server as connected and only tools allowed for this chat.
    checked: bool,
    /// The API messages that called a tool (one model turn each), by id.
    turns: HashSet<String>,
    /// Tool-calling messages that carry no id: each one counts.
    anonymous: u32,
    /// Current assistant message being assembled across split stream-json lines (same `message.id`).
    current_msg_id: Option<String>,
    current_text: String,
    current_tools: Vec<String>,
    /// Native tool declarations must precede a matching host `can_use_tool` request.
    pending_native: HashMap<String, NativeCall>,
    /// Native result blocks are accepted only after the exact pending call was approved.
    approved_native: HashMap<String, NativeCall>,
    /// Native calls the host refused, by id, and whether their error result came. Only these may be in the CLI's own list of
    /// denials. A warm process may list those of its earlier turns too, so its worker keeps them (`ClaudeWarmWorker`).
    denied_native: HashMap<String, bool>,
    /// Aether tool result ids, so console-mode result frames can distinguish them from unapproved native calls.
    pending_aether: HashSet<String>,
    /// Host request ids are one-shot and may not be replayed within a turn.
    control_requests: HashSet<String>,
    /// Most recent text-only assistant message (no tools), carried into an immediately following
    /// presentation-only message (`offer_options`/`propose_tasks`) and cleared on any real tool call.
    last_text_only: String,
    /// Substantive text emitted alongside presentation-only tools (`offer_options`, `propose_tasks`),
    /// preserved if the post-tool follow-up only points at the options.
    preserved_text: String,
    /// Where the turn learns that a message starts, calls a tool and ends: the CLI runs a call while it still writes the rest.
    message: Arc<MessageCalls>,
    /// What came by, by type (tests report it; no text is kept).
    #[cfg(test)]
    pub(crate) seen: Vec<String>,
}

impl Stream {
    pub(crate) fn new(max_turns: u32, requested: &str) -> Self {
        Self::with_checked(max_turns, requested, false)
    }

    fn new_reused(max_turns: u32, requested: &str) -> Self {
        Self::with_checked(max_turns, requested, true)
    }

    fn with_checked(max_turns: u32, requested: &str, checked: bool) -> Self {
        Self {
            max_turns, requested: requested.to_owned(), checked, turns: HashSet::new(), anonymous: 0,
            current_msg_id: None, current_text: String::new(), current_tools: Vec::new(),
            pending_native: HashMap::new(), approved_native: HashMap::new(), denied_native: HashMap::new(), pending_aether: HashSet::new(), control_requests: HashSet::new(),
            last_text_only: String::new(), preserved_text: String::new(), message: Arc::default(),
            #[cfg(test)]
            seen: Vec::new(),
        }
    }

    fn prefix() -> String { format!("mcp__{SERVER_NAME}__") }

    /// One line of the CLI's stdout. Unknown events, and lines that are not JSON, are ignored.
    #[cfg(test)]
    pub(crate) fn feed(&mut self, raw: &[u8]) -> Event { self.feed_chat(raw, None) }

    #[cfg(test)]
    fn feed_chat(&mut self, raw: &[u8], session: Option<&NativeSession>) -> Event {
        let slot = ConsoleSlot::new();
        let _guard = slot.attach(session.and_then(|s| s.console.clone()));
        self.feed_chat_with_console(raw, session, &slot)
    }

    fn feed_chat_with_console(&mut self, raw: &[u8], session: Option<&NativeSession>, console_slot: &ConsoleSlot) -> Event {
        let mut raw = raw;
        while let [rest @ .., b'\n' | b'\r'] = raw { raw = rest; }
        if raw.len() > MAX_LINE { return Event::Fail(provider("Claude Code envió una línea demasiado larga")); }
        let Ok(value) = serde_json::from_slice::<Value>(raw) else { return Event::Ignore };
        if let Some(session) = session.filter(|session| session.console.is_none() || session.console_resumable) {
            if value["type"] == "result" || (value["type"] == "system" && value["subtype"] == "init") {
                if let Some(id) = value["session_id"].as_str().filter(|id| strict_session_uuid(id)) {
                    session.observe(id);
                }
            }
        }
        let console = console_slot.current();
        #[cfg(test)]
        self.seen.push(format!("{}/{}", value["type"].as_str().unwrap_or("?"), value["subtype"].as_str().or(value["event"]["type"].as_str()).unwrap_or("")));
        match value["type"].as_str() {
            Some("system") if value["subtype"] == "init" => self.init(&value, console.is_some()),
            Some("control_request") => {
                if let Some(access) = &console { access.mark_used(); }
                if !self.checked { return Event::Fail(tool_use()); }
                let Ok(permission) = parse_native_permission(&value) else { return Event::Fail(tool_use()) };
                let Some(declared) = self.pending_native.remove(&permission.tool_use_id) else { return Event::Fail(tool_use()) };
                if declared.tool != permission.tool || declared.input != permission.input
                    || !self.control_requests.insert(permission.request_id.clone()) {
                    return Event::Fail(tool_use());
                }
                Event::Permission(permission)
            }
            Some("error") => {
                let message = value["error"]["message"].as_str().or(value["error"].as_str())
                    .or(value["message"].as_str()).or(value["error_description"].as_str()).unwrap_or("");
                let kind = value["error"]["type"].as_str().unwrap_or("");
                Event::Fail(transport_error(&format!("{kind} {message}")))
            }
            Some("stream_event") => { self.note_message(&value["event"]); match (value["event"]["type"].as_str(), value["event"]["delta"]["type"].as_str(), value["event"]["delta"]["text"].as_str()) {
                (Some("content_block_delta"), Some("text_delta"), Some(text)) if !text.is_empty() => Event::Text(text.to_owned()),
                (Some("content_block_delta"), Some("input_json_delta"), _)
                    if value["event"]["delta"]["partial_json"].as_str().is_some_and(|s| !s.is_empty()) => Event::Progress,
                (Some("content_block_delta"), Some("thinking_delta"), _)
                    if value["event"]["delta"]["thinking"].as_str().is_some_and(|s| !s.is_empty()) => Event::Progress,
                _ => Event::Ignore,
            } },
            Some("assistant") => {
                if let Some(access) = &console {
                    if has_native_tool_use(&value["message"]) { access.mark_used(); }
                }
                self.assistant(&value["message"], console.is_some())
            }
            Some("user") => self.user(&value, console.is_some()),
            Some("result") => self.result(&value),
            _ => Event::Ignore,
        }
    }

    /// Reports the message being written, never its content.
    fn note_message(&self, event: &Value) {
        let block = &event["content_block"];
        match event["type"].as_str() {
            Some("message_start") => self.message.began(),
            Some("message_stop") => self.message.ended(),
            Some("message_delta") if event["delta"]["stop_reason"].as_str().is_some_and(|s| !s.is_empty()) => self.message.ended(),
            Some("content_block_start") if block["type"] == "tool_use" && block["name"].as_str().is_some_and(|n| n.starts_with(&Self::prefix())) => self.message.called(),
            Some("ping") => {}
            _ => self.message.heard(),
        }
    }

    fn init(&mut self, init: &Value, console: bool) -> Event {
        self.checked = false;
        // What the live probe reports, kept before any check so a run that fails closed still shows what the CLI listed.
        #[cfg(test)]
        self.seen.push(format!("init: {}", serde_json::json!({"mcp_servers": init["mcp_servers"], "tools": init["tools"], "plugins": init["plugins"], "skills": init["skills"], "slash_commands": init["slash_commands"]})));
        let aether = init["mcp_servers"].as_array().and_then(|servers| servers.iter().find(|s| s["name"] == SERVER_NAME));
        let status = aether.map(|s| s["status"].as_str().unwrap_or(""));
        if status != Some("connected") { return Event::Fail(unconnected(status)); }
        // A list that cannot be read cannot be trusted; native tools require this chat's explicit console capability.
        let prefix = Self::prefix();
        let Some(tools) = init["tools"].as_array() else { return Event::Fail(tool_use()) };
        if !tools.iter().all(|t| t.as_str().is_some_and(|name| name.starts_with(&prefix) || (console && native_tool(name)))) {
            return Event::Fail(tool_use());
        }
        // Nothing may extend the model beyond AETHER's tools: a skill, a slash command or a plugin that is not built into the CLI
        // (the runner's flags leave 4 built-in plugins, 0 skills and 0 slash commands in 2.1.337). An absent field is fine.
        let listed = |field: &str| match &init[field] { Value::Null => false, Value::Array(items) => !items.is_empty(), _ => true };
        if listed("skills") || listed("slash_commands") { return Event::Fail(tool_use()); }
        match &init["plugins"] {
            Value::Null => {}
            Value::Array(plugins) => if plugins.iter().any(|p| p["path"].as_str() != Some("builtin")) { return Event::Fail(tool_use()); },
            _ => return Event::Fail(tool_use()),
        }
        self.checked = true;
        Event::Ignore
    }

    fn flush_current_message(&mut self) {
        let text = self.current_text.trim().to_owned();
        if self.current_tools.is_empty() {
            if !text.is_empty() {
                self.last_text_only = text;
            }
        } else if self.current_tools.iter().all(|name| crate::aether::native_turn::is_presentation_tool(name)) {
            let candidate = if !text.is_empty() { text } else { std::mem::take(&mut self.last_text_only) };
            if !candidate.is_empty() {
                self.preserved_text = candidate;
            }
        } else {
            self.preserved_text.clear();
            self.last_text_only.clear();
        }
        self.current_msg_id = None;
        self.current_text.clear();
        self.current_tools.clear();
    }

    fn assistant(&mut self, message: &Value, console: bool) -> Event {
        let prefix = Self::prefix();
        let blocks: Vec<&Value> = message["content"].as_array().into_iter().flatten().collect();
        // The same blocks the one-shot `assistant_claude::parse_output` refuses: a tool result or a server-side tool is not ours.
        if blocks.iter().any(|b| matches!(b["type"].as_str(), Some("tool_result" | "server_tool_use"))) { return Event::Fail(tool_use()); }
        let msg_id = message["id"].as_str().map(str::to_owned);
        let calls: Vec<&&Value> = blocks.iter().filter(|b| b["type"] == "tool_use").collect();
        // Anonymous (`id: null`) text line immediately followed by an anonymous `tool_use` line stays paired via `last_text_only`.
        let same_message = msg_id.is_some() && msg_id == self.current_msg_id;
        if !same_message {
            self.flush_current_message();
            self.current_msg_id = msg_id;
        }
        for block in &blocks {
            if block["type"] == "text" {
                if let Some(t) = block["text"].as_str() {
                    if !self.current_text.is_empty() && !t.is_empty() { self.current_text.push('\n'); }
                    self.current_text.push_str(t);
                }
            }
        }
        if calls.is_empty() {
            if message["stop_reason"].as_str().is_some_and(|s| !s.is_empty()) {
                self.message.ended();
            }
            return Event::Ignore;
        }
        let mut native_calls = Vec::new();
        let mut aether_ids = HashSet::new();
        for block in &calls {
            let Some(name) = block["name"].as_str() else { return Event::Fail(tool_use()) };
            if name.starts_with(&prefix) {
                if console {
                    let Some(id) = block["id"].as_str().filter(|id| valid_control_id(id)) else { return Event::Fail(tool_use()) };
                    if self.known_call(id)
                        || !aether_ids.insert(id.to_owned()) { return Event::Fail(tool_use()); }
                }
                continue;
            }
            if !console || !native_tool(name) { return Event::Fail(tool_use()); }
            let Some(id) = block["id"].as_str().filter(|id| valid_control_id(id)) else { return Event::Fail(tool_use()) };
            if self.known_call(id) { return Event::Fail(tool_use()); }
            if !block["input"].is_object() { return Event::Fail(tool_use()); }
            native_calls.push((id.to_owned(), NativeCall { tool: name.to_owned(), input: block["input"].clone() }));
        }
        if console {
            for id in aether_ids { self.pending_aether.insert(id); }
            for (id, call) in native_calls { self.pending_native.insert(id, call); }
        }
        if message["stop_reason"].as_str().is_some_and(|s| !s.is_empty()) {
            self.message.ended();
        }
        for b in &calls {
            if let Some(name) = b["name"].as_str() {
                self.current_tools.push(name.to_owned());
            }
        }
        // The CLI may write one API message as several lines (one per content block): the message id makes them one turn.
        let fresh = match message["id"].as_str() {
            Some(id) => self.turns.insert(id.to_owned()),
            None => { self.anonymous += 1; true },
        };
        if self.turns.len() as u64 + u64::from(self.anonymous) > u64::from(self.max_turns) {
            return Event::Fail(AssistantError::new("max_turns", "Claude Code llegó al límite de pasos de la consulta"));
        }
        if fresh { Event::Progress } else { Event::Ignore }
    }

    fn known_call(&self, id: &str) -> bool {
        self.pending_aether.contains(id) || self.pending_native.contains_key(id) || self.approved_native.contains_key(id) || self.denied_native.contains_key(id)
    }

    fn user(&mut self, message: &Value, console: bool) -> Event {
        if !console { return Event::Ignore; }
        let Some(blocks) = message["message"]["content"].as_array() else { return Event::Ignore };
        let mut results = Vec::new();
        for block in blocks.iter().filter(|block| block["type"] == "tool_result") {
            let Some(id) = block["tool_use_id"].as_str().filter(|id| valid_control_id(id)) else { return Event::Fail(tool_use()) };
            if self.approved_native.remove(id).is_some() {
                results.push((id.to_owned(), block["is_error"].as_bool()));
            } else if let Some(told) = self.denied_native.get_mut(id) {
                // What the host refused can only come back once, and as an error.
                if std::mem::replace(told, true) || block["is_error"] != true { return Event::Fail(tool_use()); }
            } else if !self.pending_aether.remove(id) {
                return Event::Fail(tool_use());
            }
        }
        if results.is_empty() { Event::Ignore } else { Event::NativeResults(results) }
    }

    fn result(&mut self, result: &Value) -> Event {
        self.flush_current_message();
        // Provider diagnostics can carry private text: only the fixed wording of `provider_error` ever leaves.
        if result["is_error"].as_bool() != Some(false) || result["subtype"].as_str() != Some("success") {
            if crate::assistant::overflow::is_error(&result["error"]) { return Event::Fail(crate::assistant::overflow::error()); }
            let diagnostic = result["result"].as_str().filter(|s| !s.is_empty())
                .or_else(|| result["errors"].as_array()?.first()?.as_str())
                .or_else(|| result["error"]["message"].as_str()).unwrap_or("");
            return Event::Fail(transport_error(diagnostic));
        }
        // A denial the host did not give, of any shape, means a tool outside the allowed ones was asked for.
        let ours = |denial: &Value| denial["tool_use_id"].as_str().is_some_and(|id| self.denied_native.contains_key(id));
        if !matches!(&result["permission_denials"], Value::Null) && result["permission_denials"].as_array().is_none_or(|d| !d.iter().all(ours)) {
            return Event::Fail(tool_use());
        }
        if !self.pending_native.is_empty() || !self.approved_native.is_empty() {
            return Event::Fail(tool_use());
        }
        if !self.checked { return Event::Fail(AssistantError::new("unsupported", "Claude Code no confirmó sus herramientas, así que no se aceptó la respuesta")); }
        // Only a single entry names the model unambiguously (the usage can list auxiliary models); else the one asked for.
        let model = match result["modelUsage"].as_object() {
            Some(m) if m.len() == 1 => m.keys().next().cloned().unwrap_or_else(|| self.requested.clone()),
            _ => self.requested.clone(),
        };
        let raw = result["result"].as_str().unwrap_or("").trim();
        let text = crate::aether::native_turn::merge_presentation_answer(&self.preserved_text, raw);
        Event::Done(NativeAnswer { text, model, usage: parse_usage(&result["usage"]) })
    }
}

fn native_tool(name: &str) -> bool { matches!(name, "Bash" | "Read") }

fn has_native_tool_use(message: &Value) -> bool {
    message["content"].as_array().is_some_and(|blocks| blocks.iter().any(|block|
        block["type"] == "tool_use" && block["name"].as_str().is_some_and(native_tool)))
}

fn parse_native_permission(value: &Value) -> Result<NativePermission, ()> {
    let id = value["request_id"].as_str().filter(|id| valid_control_id(id)).ok_or(())?;
    let request = &value["request"];
    if request["subtype"] != "can_use_tool" { return Err(()); }
    let tool = request["tool_name"].as_str().filter(|name| native_tool(name)).ok_or(())?;
    let tool_use_id = request["tool_use_id"].as_str().filter(|id| valid_control_id(id)).ok_or(())?;
    if !request["input"].is_object() { return Err(()); }
    Ok(NativePermission { request_id: id.to_owned(), tool_use_id: tool_use_id.to_owned(), tool: tool.to_owned(), input: request["input"].clone() })
}

fn valid_control_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 160 && id.bytes().all(|byte| byte.is_ascii_graphic())
}

/// What the host answers to a well-formed request for its terminal.
enum Verdict {
    Allow,
    /// With the reason as the model reads it: it can correct the call or go on with the rest.
    Deny(String),
}

impl From<Result<(), String>> for Verdict {
    fn from(answer: Result<(), String>) -> Self { answer.map_or_else(Self::Deny, |()| Self::Allow) }
}

/// An error ends the run: the request is malformed, or there is nothing granted to check it against.
fn authorize_native_permission(
    access: &crate::aether::native_console::Access,
    request: &NativePermission,
    cancel: &AtomicBool,
) -> Result<Verdict, AssistantError> {
    use crate::aether::refusal::Because;
    let outside = || Ok(Verdict::Deny(Because::Access.says(&format!("fuera de la carpeta de este turno ({}) o no existe. Usa las herramientas de Aether para otras carpetas", access.folder().display()))));
    let root = access.folder();
    if !root.is_absolute() { return Err(tool_use()); }
    let root = std::fs::canonicalize(root).map_err(|_| tool_use())?;
    match request.tool.as_str() {
        "Bash" => {
            let input = request.input.as_object().ok_or_else(tool_use)?;
            if input.get("description").is_some_and(|value| !value.is_string())
                || input.get("timeout").is_some_and(|value| !value.is_u64())
                || input.get("run_in_background").is_some_and(|value| !value.is_boolean()) {
                return Err(tool_use());
            }
            let command = input.get("command").and_then(Value::as_str)
                .filter(|command| !command.trim().is_empty() && command.chars().count() <= 8_192).ok_or_else(tool_use)?;
            if let Some(key) = input.keys().find(|key| !matches!(key.as_str(), "command" | "cwd" | "description" | "timeout" | "run_in_background")) {
                return Ok(Verdict::Deny(Because::Arguments.says(&format!("esta terminal no acepta el argumento «{}». Repite el comando sin él", key.chars().take(40).collect::<String>()))));
            }
            if input.get("run_in_background") == Some(&Value::Bool(true)) {
                return Ok(Verdict::Deny(Because::Arguments.says("esta terminal no deja procesos en segundo plano. Usa project_process para un servidor, run_operation para algo largo, o repite el comando sin run_in_background")));
            }
            let cwd = match input.get("cwd") {
                Some(value) => match scoped_existing_path(&root, value.as_str().ok_or_else(tool_use)?) { Some(path) => path, None => return outside() },
                // canonicalize can return a verbatim drive path on Windows.
                // An omitted working directory is the already verified root,
                // not an untrusted UNC path supplied by the model.
                None => root.clone(),
            };
            if !same_canonical_path(&cwd, &root) { return outside(); }
            Ok(access.approve("Bash", command, access.folder(), cancel).into())
        }
        "Read" => {
            let input = request.input.as_object().ok_or_else(tool_use)?;
            if input.get("offset").is_some_and(|value| !value.is_u64())
                || input.get("limit").is_some_and(|value| !value.is_u64()) {
                return Err(tool_use());
            }
            let path = input.get("file_path").and_then(Value::as_str).filter(|path| !path.is_empty()).ok_or_else(tool_use)?;
            if let Some(key) = input.keys().find(|key| !matches!(key.as_str(), "file_path" | "offset" | "limit")) {
                return Ok(Verdict::Deny(Because::Arguments.says(&format!("esta lectura no acepta el argumento «{}». Repítela sin él", key.chars().take(40).collect::<String>()))));
            }
            let Some(path) = scoped_existing_path(&root, path) else { return outside() };
            let label = format!("Read {}", path.to_string_lossy());
            Ok(access.approve("Read", &label, access.folder(), cancel).into())
        }
        _ => Err(tool_use()),
    }
}

fn scoped_existing_path(root: &Path, path: &str) -> Option<PathBuf> {
    let input = Path::new(path);
    if input.components().any(|part| matches!(part, std::path::Component::ParentDir)) { return None; }
    // canonicalize() returns \\?\C:\... on Windows. Recognize only that local
    // drive form for the network checks; keep the original path for both
    // containment checks and the filesystem call.
    #[cfg(windows)]
    let path = match input.components().next() {
        Some(std::path::Component::Prefix(p)) if input.is_absolute()
            && matches!(p.kind(), std::path::Prefix::VerbatimDisk(_)) => path.strip_prefix(r"\\?\")?,
        _ => path,
    };
    if path.replace('\\', "/").starts_with("//") { return None; }
    #[cfg(windows)]
    if path.as_bytes().get(1) == Some(&b':') && crate::terminal::sys::is_remote_drive(path.as_bytes()[0] as char) { return None; }
    let candidate = if input.is_absolute() {
        if !path_within(root, input) { return None; }
        input.to_path_buf()
    } else {
        root.join(input)
    };
    let actual = std::fs::canonicalize(candidate).ok()?;
    path_within(root, &actual).then_some(actual)
}

fn canonical_path_text(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        let local = text.strip_prefix(r"\\?\").filter(|s| s.as_bytes().get(1) == Some(&b':')).unwrap_or(&text);
        local.replace('/', "\\").to_lowercase()
    }
    #[cfg(not(windows))]
    { text.into_owned() }
}

fn same_canonical_path(left: &Path, right: &Path) -> bool {
    canonical_path_text(left) == canonical_path_text(right)
}

fn path_within(root: &Path, candidate: &Path) -> bool {
    let root = canonical_path_text(root);
    let candidate = canonical_path_text(candidate);
    if candidate == root { return true; }
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let prefix = if root.ends_with(sep) { root } else { format!("{root}{sep}") };
    candidate.starts_with(&prefix)
}

/// Recognize only clear transport failures from Claude's CLI frames. Authentication and quota errors stay provider errors,
/// while arbitrary diagnostics are reduced to fixed text and never reach the UI.
fn transport_error(raw: &str) -> AssistantError {
    let text = raw.to_ascii_lowercase();
    let auth_or_quota = ["authentication", "unauthorized", "invalid api key", "oauth", "login", "log in", "logged in", "sign in",
        "quota", "usage limit", "rate limit", "rate_limit", "too many", "401", "403", "429", "overloaded"]
        .iter().any(|needle| text.contains(needle));
    let transport = !auth_or_quota && [
        "econnreset", "connection reset", "connection refused", "connection error", "connection lost", "connection closed",
        "socket hang up", "socket error", "network error", "network connection", "fetch failed", "failed to fetch",
        "timed out while connecting", "connect timeout", "econnrefused", "unable to connect to api", "api_connection_error",
    ].iter().any(|needle| text.contains(needle));
    if transport { AssistantError::new("network", "Claude Code perdió la conexión") } else { provider_error(raw) }
}

/// A file made for one run: created exclusively (never over a file that exists), private to the user where the platform has
/// modes, and removed when dropped, also while a panic unwinds. It can hold the turn's bridge token: never logged.
pub(crate) struct TempFile(PathBuf);

impl TempFile {
    pub(crate) fn create(path: &Path, bytes: &[u8]) -> std::io::Result<Self> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path)?;
        let guard = Self(path.to_path_buf());
        file.write_all(bytes)?;
        file.flush()?;
        Ok(guard)
    }

    pub(crate) fn path(&self) -> &Path { &self.0 }

    /// The images of one run as files of `dir`, for a CLI that takes them by path: written from the checked bytes, never the
    /// user's own path, which may hold a character the CLI splits on or have changed since.
    pub(crate) fn of_images(dir: &Path, images: &[crate::aether::images::ImageInput]) -> std::io::Result<Vec<Self>> {
        images.iter().map(|image| Self::create(&dir.join(format!("aether-image-{}.{}", uuid::Uuid::new_v4(), image.extension())), &image.bytes)).collect()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
}

/// How old a config file the runner left must be before the next run removes it: no run lasts more than a few minutes, so an
/// older one is the leftover of a killed app (it holds a dead turn's token).
const STALE_CONFIG: Duration = Duration::from_secs(10 * 60);

/// Removes `aether-mcp-*.json` files in `workspace` last modified more than `older_than` ago. Nothing else is touched and a
/// file that cannot be removed is left alone.
fn sweep_stale_configs(workspace: &Path, older_than: Duration) {
    let Ok(entries) = std::fs::read_dir(workspace) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !(name.starts_with("aether-mcp-") && name.ends_with(".json")) { continue; }
        let old = entry.metadata().ok().filter(|m| m.is_file())
            .and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > older_than);
        if old { let _ = std::fs::remove_file(entry.path()); }
    }
}

/// Deterministic 64-bit FNV-1a digest for rule-file and warm-worker key fingerprints.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// `text` as a file in `workspace` named by its content, so another build with other rules writes another file instead of
/// racing on the same name (`assistant_claude::system_rules` does the same for the one-shot provider).
/// Uses an in-memory `(path, hash, len)` + `stat` cache to avoid re-reading 43+ KB from disk on every turn.
fn shared_file(workspace: &Path, text: &str) -> Option<PathBuf> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (u64, usize)>>> = OnceLock::new();
    const MAX_CACHE_ENTRIES: usize = 64;

    let digest = fnv1a_64(text.as_bytes());
    let file = workspace.join(format!("aether-native-rules-{digest:016x}.txt"));
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if cache.lock().unwrap_or_else(|e| e.into_inner()).get(&file) == Some(&(digest, text.len()))
        && std::fs::metadata(&file).ok().is_some_and(|m| m.is_file() && m.len() == text.len() as u64)
    {
        return Some(file);
    }
    if std::fs::read(&file).ok().as_deref() != Some(text.as_bytes()) {
        let tmp = workspace.join(format!(".aether-native-rules-{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, text).ok()?;
        if std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
            // Another run wrote it first: fine when its bytes are the text.
            if std::fs::read(&file).ok().as_deref() != Some(text.as_bytes()) { return None; }
        }
    }
    let mut entries = cache.lock().unwrap_or_else(|e| e.into_inner());
    if entries.len() >= MAX_CACHE_ENTRIES && !entries.contains_key(&file) {
        entries.clear();
    }
    entries.insert(file.clone(), (digest, text.len()));
    Some(file)
}

/// Small 2-slot LRU pool for live multi-turn `claude -p --input-format stream-json` workers.
const CLAUDE_WARM_SLOTS: usize = 2;
/// Bounded drain window after interrupting a Claude Code stream-json turn on `ToolOutcome::Ask`.
const ASKED_DRAIN_CAP: Duration = Duration::from_millis(800);

/// Whether `mcp_config` is the lightweight placeholder emitted when `uses_persistent_bridge()` is true.
fn is_persistent_placeholder(config: &Value) -> bool {
    let Some(args) = config["mcpServers"]["aether"]["args"].as_array() else { return false };
    args.windows(2).any(|w| w[0] == "--pipe" && w[1] == "persistent")
}

#[derive(Clone, PartialEq, Eq)]
struct ClaudeWarmKey {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    bridge_exe: PathBuf,
    model: String,
    effort: Option<String>,
    system_hash: u64,
    persistent: bool,
    /// Canonical console folder when `console.is_some() && console_resumable`; `None` for plain turns.
    console_folder: Option<String>,
}

struct ClaudeWarmWorker {
    key: ClaudeWarmKey,
    // Drop order is critical: kill `child` (closing stdin and terminating the job/process group,
    // which also stops Claude's `aether-tui --mcp-bridge` relay child) BEFORE removing `_config`
    // and BEFORE stopping `bridge` (which joins the bridge server thread and deletes SecretFile).
    child: PersistentChild,
    _config: TempFile,
    bridge: PersistentBridge,
    console_slot: Arc<ConsoleSlot>,
    active_session_id: Option<String>,
    /// What the host refused this process in its earlier turns (`Stream::denied_native`).
    denied_native: HashMap<String, bool>,
    init_verified: bool,
    turns: usize,
    idle_since: Instant,
}

struct WarmPoolState {
    workers: Vec<ClaudeWarmWorker>,
    reaper_started: bool,
}

struct WarmPool {
    state: Mutex<WarmPoolState>,
    cv: Condvar,
}

static CLAUDE_WARM_POOL: OnceLock<Arc<WarmPool>> = OnceLock::new();

fn claude_warm_pool() -> &'static Arc<WarmPool> {
    CLAUDE_WARM_POOL.get_or_init(|| Arc::new(WarmPool {
        state: Mutex::new(WarmPoolState { workers: Vec::new(), reaper_started: false }),
        cv: Condvar::new(),
    }))
}

#[cfg(test)]
pub(crate) fn clear_warm_pool() {
    let pool = claude_warm_pool();
    let drained: Vec<ClaudeWarmWorker> = {
        let mut guard = pool.state.lock().unwrap_or_else(|e| e.into_inner());
        let drained = std::mem::take(&mut guard.workers);
        pool.cv.notify_all();
        drained
    };
    drop(drained);
}

/// Wraps a turn's `ToolHost` so a reused warm `claude` worker whose active tool catalog
/// drifted emits MCP `notifications/tools/list_changed` on the live `PersistentBridge`
/// instead of evicting and cold-restarting the worker.
struct CatalogAwareHost {
    inner: Arc<dyn ToolHost + Send + Sync>,
    notify_list_changed: AtomicBool,
}

impl CatalogAwareHost {
    fn new(inner: Arc<dyn ToolHost + Send + Sync>, notify: bool) -> Arc<Self> {
        Arc::new(Self { inner, notify_list_changed: AtomicBool::new(notify) })
    }
}

impl ToolHost for CatalogAwareHost {
    fn tools(&self) -> Vec<Value> {
        self.notify_list_changed.store(false, Ordering::Release);
        self.inner.tools()
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        self.inner.call(name, args)
    }

    fn call_rich(&self, name: &str, args: Value) -> ToolResult {
        self.inner.call_rich(name, args)
    }

    fn take_list_changed(&self) -> bool {
        let local = self.notify_list_changed.swap(false, Ordering::AcqRel);
        let inner = self.inner.take_list_changed();
        local || inner
    }
}

enum WarmHit {
    Standby(ClaudeWarmWorker),
    Active {
        worker: ClaudeWarmWorker,
        prev_listed: Option<bool>,
        catalog_drifted: bool,
    },
}

/// Drains any harmless idle keepalive frames (`rate_limit_event` / blank lines) buffered on a
/// parked worker's stdout. Returns `false` if the child disconnected or emitted unexpected output.
fn drain_idle_stdout(child: &PersistentChild) -> bool {
    for _ in 0..8 {
        match child.recv_line(Duration::ZERO) {
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
            Ok(line) => {
                let trimmed = line.trim_ascii();
                if trimmed.is_empty() { continue; }
                let harmless = serde_json::from_slice::<Value>(trimmed)
                    .ok()
                    .and_then(|v| v["type"].as_str().map(|t| t == "rate_limit_event"))
                    .unwrap_or(false);
                if !harmless { return false; }
            }
        }
    }
    false
}

fn take_claude_warm_worker(
    key: &ClaudeWarmKey,
    resume: Option<&str>,
    turn_host: &dyn ToolHost,
    listed: Option<&Arc<AtomicBool>>,
) -> Option<WarmHit> {
    let pool = claude_warm_pool();
    let (candidate, evicted) = {
        let mut guard = pool.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut evicted = Vec::new();
        let mut i = 0;
        while i < guard.workers.len() {
            let stale_same_session = resume.is_some_and(|expected_sid| {
                guard.workers[i].active_session_id.as_deref() == Some(expected_sid)
                    && !(guard.workers[i].key == *key
                        && guard.workers[i].init_verified
                        && guard.workers[i].turns < WARM_MAX_SESSIONS
                        && guard.workers[i].bridge.slot().listed_ever()
                        && guard.workers[i].bridge.reach().authenticated())
            });
            if guard.workers[i].idle_since.elapsed() >= WARM_IDLE_LIMIT
                || !guard.workers[i].child.is_alive()
                || stale_same_session
            {
                evicted.push(guard.workers.remove(i));
            } else {
                i += 1;
            }
        }
        let pos = match resume {
            None => guard.workers.iter().rposition(|w| {
                w.key == *key
                    && w.active_session_id.is_none()
                    && w.turns == 0
                    && !w.init_verified
                    // Never reuse a standby worker that already authenticated and received an empty tool list.
                    && (!w.bridge.reach().authenticated() || w.bridge.slot().listed_ever())
            }),
            Some(expected_sid) => guard.workers.iter().rposition(|w| {
                w.key == *key
                    && w.active_session_id.as_deref() == Some(expected_sid)
                    && w.init_verified
                    && w.turns < WARM_MAX_SESSIONS
                    && w.bridge.slot().listed_ever()
                    && w.bridge.reach().authenticated()
            }),
        };
        let picked = pos.map(|idx| guard.workers.remove(idx));
        (picked, evicted)
    };
    drop(evicted);
    let worker = candidate?;
    if !drain_idle_stdout(&worker.child) {
        drop(worker);
        return None;
    }
    if resume.is_none() {
        // Double-check after lock release: if the standby process connected eagerly before Turn 1
        // attached its host and received an empty tool list, evict instead of running with 0 tools.
        if worker.bridge.reach().authenticated() && !worker.bridge.slot().listed_ever() {
            drop(worker);
            return None;
        }
        return Some(WarmHit::Standby(worker));
    }
    // Check the active tool catalog against what Claude already listed on this warm worker
    // (also marks the new turn's `TurnTools::listed` flag so 0-tool follow-up replies pass validation).
    // On minor catalog drift (e.g. a per-turn tool toggle), keep the live worker and notify Claude
    // via MCP `notifications/tools/list_changed` so it refreshes `tools/list` in place.
    let prev_listed = listed.map(|f| f.load(Ordering::SeqCst));
    let current_sig = tools_signature(&turn_host.tools());
    if !current_sig.is_empty() {
        let known_sig = worker.bridge.slot().known_tools_sig();
        let catalog_drifted = !known_sig.is_empty() && current_sig != known_sig;
        return Some(WarmHit::Active { worker, prev_listed, catalog_drifted });
    }
    if let (Some(flag), Some(prev)) = (listed, prev_listed) {
        flag.store(prev, Ordering::SeqCst);
    }
    drop(worker);
    None
}

fn park_claude_warm_worker(mut worker: ClaudeWarmWorker) {
    worker.idle_since = Instant::now();
    let pool = claude_warm_pool().clone();
    let evicted = {
        let mut guard = pool.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut evicted = Vec::new();
        let mut i = 0;
        while i < guard.workers.len() {
            let duplicate = match &worker.active_session_id {
                Some(sid) => guard.workers[i].active_session_id.as_deref() == Some(sid.as_str()),
                None => guard.workers[i].active_session_id.is_none() && guard.workers[i].key == worker.key,
            };
            if duplicate
                || guard.workers[i].idle_since.elapsed() >= WARM_IDLE_LIMIT
                || !guard.workers[i].child.is_alive()
            {
                evicted.push(guard.workers.remove(i));
            } else {
                i += 1;
            }
        }
        guard.workers.push(worker);
        while guard.workers.len() > CLAUDE_WARM_SLOTS {
            evicted.push(guard.workers.remove(0));
        }
        if !guard.reaper_started {
            guard.reaper_started = true;
            let reaper_pool = pool.clone();
            let _ = std::thread::Builder::new().name("aether-claude-reaper".into()).spawn(move || {
                loop {
                    let mut expired = Vec::new();
                    {
                        let mut g = reaper_pool.state.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            let mut idx = 0;
                            while idx < g.workers.len() {
                                if g.workers[idx].idle_since.elapsed() >= WARM_IDLE_LIMIT || !g.workers[idx].child.is_alive() {
                                    expired.push(g.workers.remove(idx));
                                } else {
                                    idx += 1;
                                }
                            }
                            if !expired.is_empty() { break; }
                            if let Some(wait) = g.workers.iter()
                                .map(|w| WARM_IDLE_LIMIT.saturating_sub(w.idle_since.elapsed()))
                                .min()
                            {
                                let (next, _) = reaper_pool.cv
                                    .wait_timeout(g, wait.max(Duration::from_millis(50)))
                                    .unwrap_or_else(|e| e.into_inner());
                                g = next;
                            } else {
                                g = reaper_pool.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                            }
                        }
                    }
                    drop(expired);
                }
            });
        }
        pool.cv.notify_one();
        evicted
    };
    drop(evicted);
}

fn has_standby_worker(key: &ClaudeWarmKey) -> bool {
    let pool = claude_warm_pool();
    let mut guard = pool.state.lock().unwrap_or_else(|e| e.into_inner());
    guard.workers.iter_mut().any(|w| {
        w.key == *key
            && w.active_session_id.is_none()
            && w.turns == 0
            && w.idle_since.elapsed() < WARM_IDLE_LIMIT
            && w.child.is_alive()
    })
}

/// Non-blocking standby pre-warm hook for Claude Code stream-json native turns.
/// Spawns a standby `PersistentBridge` + `claude` process without writing anything to stdin
/// (strictly zero API requests/quota). Always a no-op under `#[cfg(test)]`.
#[allow(dead_code)]
pub(crate) fn prewarm_claude_worker(
    bridge_exe: PathBuf,
    model: String,
    effort: Option<String>,
    system: String,
) {
    #[cfg(test)]
    {
        let _ = (bridge_exe, model, effort, system);
    }
    #[cfg(not(test))]
    {
        static IN_FLIGHT: AtomicBool = AtomicBool::new(false);
        struct ResetFlag(&'static AtomicBool);
        impl Drop for ResetFlag {
            fn drop(&mut self) { self.0.store(false, Ordering::Release); }
        }

        if !valid_model(&model) || !bridge_exe.is_file() { return; }
        let host = crate::assistant::availability::Host::current();
        if crate::assistant::availability::claude(&host) != crate::assistant::availability::Availability::Ready {
            return;
        }
        let runner = crate::assistant_claude::ClaudeProvider::detect_with(&host).native_runner();
        let effort = effort.as_deref()
            .and_then(|e| crate::assistant::models::find_effort("claude", &model, e))
            .map(str::to_owned);
        let key = ClaudeWarmKey {
            program: runner.program.clone(),
            prefix: runner.prefix.clone(),
            workspace: runner.workspace.clone(),
            bridge_exe: bridge_exe.clone(),
            model: model.clone(),
            effort: effort.clone(),
            system_hash: fnv1a_64(system.as_bytes()),
            persistent: true,
            console_folder: None,
        };
        if has_standby_worker(&key) { return; }
        if IN_FLIGHT.swap(true, Ordering::AcqRel) { return; }
        if std::thread::Builder::new().name("aether-claude-prewarm".into()).spawn(move || {
            let _reset = ResetFlag(&IN_FLIGHT);
            let _ = runner.prewarm_standby(&bridge_exe, &model, effort.as_deref(), &system);
        }).is_err() {
            IN_FLIGHT.store(false, Ordering::Release);
        }
    }
}

/// Runs `claude` for native turns: the same CLI, folder, model and effort as `ClaudeProvider`.
pub(crate) struct ClaudeNativeRunner {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    effort: Option<String>,
    pooled: bool,
    listed: Mutex<Option<Arc<AtomicBool>>>,
    attached_host: Mutex<Option<Arc<dyn ToolHost + Send + Sync>>>,
    /// What the last run's stream showed, by type (the live test reports it).
    #[cfg(test)]
    pub(crate) trace: Mutex<Vec<String>>,
}

impl ClaudeNativeRunner {
    pub(crate) fn new(program: PathBuf, prefix: Vec<OsString>, workspace: PathBuf, model: String, effort: Option<String>) -> Self {
        Self {
            program,
            prefix,
            workspace,
            model,
            effort,
            pooled: false,
            listed: Mutex::new(None),
            attached_host: Mutex::new(None),
            #[cfg(test)]
            trace: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn with_warm_pool(mut self, pooled: bool) -> Self {
        self.pooled = pooled;
        self
    }

    #[cfg(test)]
    fn with(program: &str, prefix: &[&Path], workspace: &Path, model: &str) -> Self {
        Self::new(program.into(), prefix.iter().map(|p| p.as_os_str().to_owned()).collect(), workspace.to_path_buf(), model.into(), None)
    }

    /// The whole command line of one run. `--mcp-config` and `--system-prompt-file` take FILES (inline JSON breaks on
    /// Windows quoting, and the config holds the token).
    fn command(&self, model: &str, effort: Option<&str>, config: &Path, system: &Path) -> Command {
        self.command_with_session(model, effort, config, system, false, None)
    }

    fn command_with_session(&self, model: &str, effort: Option<&str>, config: &Path, system: &Path, persistent: bool, resume: Option<&str>) -> Command {
        self.command_with_console(model, effort, config, system, persistent, resume, None, false)
    }

    fn command_with_console(
        &self,
        model: &str,
        effort: Option<&str>,
        config: &Path,
        system: &Path,
        persistent: bool,
        resume: Option<&str>,
        console_folder: Option<&Path>,
        console_resumable: bool,
    ) -> Command {
        let has_console = console_folder.is_some();
        let persist_session = persistent && (!has_console || console_resumable);
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.prefix);
        let mut index = 0;
        while index < ARGS.len() {
            match ARGS[index] {
                "--tools" => {
                    cmd.arg("--tools").arg(if has_console { "Bash,Read" } else { "" });
                    index += 2;
                }
                "--permission-mode" => {
                    cmd.arg("--permission-mode").arg(if has_console { "manual" } else { "dontAsk" });
                    index += 2;
                }
                "--permission-prompts" => {
                    cmd.arg("--permission-prompts").arg(if has_console { "host" } else { "none" });
                    index += 2;
                }
                arg => {
                    if !persist_session || arg != "--no-session-persistence" { cmd.arg(arg); }
                    index += 1;
                }
            }
        }
        if has_console {
            // Route one-shot asks through the same process's stdin/stdout control channel; never persist this setting.
            cmd.args(["--permission-prompt-tool", "stdio", "--settings", r#"{"permissions":{"ask":["Bash","Read"]}}"#]);
        }
        if let Some(session) = resume { cmd.args(["--resume", session]); }
        cmd.arg("--mcp-config").arg(config).args(["--model", model]);
        if let Some(effort) = effort { cmd.args(["--effort", effort]); }
        let cwd = console_folder.unwrap_or(self.workspace.as_path());
        cmd.arg("--system-prompt-file").arg(system).current_dir(cwd);
        crate::assistant_claude::isolate_chat(&mut cmd);
        cmd
    }

    /// Spawns a fresh warm `claude` process wired to a new `PersistentBridge` + fail-closed `ConsoleSlot`.
    fn spawn_warm_worker(
        &self,
        key: ClaudeWarmKey,
        model: &str,
        effort: Option<&str>,
        resume: Option<&str>,
        console_folder: Option<&Path>,
        console_resumable: bool,
        system_path: &Path,
    ) -> Result<ClaudeWarmWorker, AssistantError> {
        let bridge = PersistentBridge::start()
            .map_err(|_| provider("Radar no pudo preparar el puente persistente de herramientas para Claude Code"))?;
        let mcp_json = bridge.mcp_config(&key.bridge_exe);
        let config = TempFile::create(
            &self.workspace.join(format!("aether-mcp-{}.json", uuid::Uuid::new_v4())),
            mcp_json.to_string().as_bytes(),
        ).map_err(|_| provider("Radar no pudo preparar la configuración de herramientas para Claude Code"))?;
        let command = self.command_with_console(
            model,
            effort,
            config.path(),
            system_path,
            key.persistent,
            resume,
            console_folder,
            console_resumable,
        );
        let child = PersistentChild::spawn(command).map_err(|failure| match failure {
            Failure::Unsupported => AssistantError::new("unsupported", "El asistente necesita compatibilidad con objetos de trabajo de Windows, que no está disponible aquí"),
            _ => provider("No se pudo iniciar Claude Code"),
        })?;
        Ok(ClaudeWarmWorker {
            key,
            child,
            _config: config,
            bridge,
            console_slot: Arc::new(ConsoleSlot::new()),
            active_session_id: resume.map(str::to_owned),
            denied_native: HashMap::new(),
            init_verified: false,
            turns: 0,
            idle_since: Instant::now(),
        })
    }

    /// Spawns and parks a zero-turn standby worker (nothing written to stdin -> zero API quota).
    fn prewarm_standby(
        &self,
        bridge_exe: &Path,
        model: &str,
        effort: Option<&str>,
        system: &str,
    ) -> Result<bool, AssistantError> {
        if !valid_model(model) { return Err(provider("El modelo pedido para Claude Code no es válido")); }
        std::fs::create_dir_all(&self.workspace)
            .map_err(|_| provider("Radar no pudo preparar su carpeta del asistente para Claude Code"))?;
        let system_path = shared_file(&self.workspace, system)
            .ok_or_else(|| provider("Radar no pudo preparar las reglas para Claude Code"))?;
        let key = ClaudeWarmKey {
            program: self.program.clone(),
            prefix: self.prefix.clone(),
            workspace: self.workspace.clone(),
            bridge_exe: bridge_exe.to_path_buf(),
            model: model.to_owned(),
            effort: effort.map(str::to_owned),
            system_hash: fnv1a_64(system.as_bytes()),
            persistent: true,
            console_folder: None,
        };
        if has_standby_worker(&key) { return Ok(false); }
        let worker = self.spawn_warm_worker(key, model, effort, None, None, false, &system_path)?;
        park_claude_warm_worker(worker);
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_on_warm_worker(
        &self,
        worker: &mut ClaudeWarmWorker,
        active_reuse: bool,
        req: &NativeRequest<'_>,
        cancel: &AtomicBool,
        on_text: &(dyn Fn(&str) + Sync),
        session: Option<&NativeSession>,
        model: &str,
        message_line: &str,
        turn_host: Arc<dyn ToolHost + Send + Sync>,
        console_access: Option<Arc<crate::aether::native_console::Access>>,
        received_any: &mut bool,
        asked_drained: &mut bool,
        clock: &mut TurnClock,
    ) -> Result<NativeAnswer, AssistantError> {
        let _turn_guard = worker.bridge.attach(turn_host);
        let _console_guard = worker.console_slot.attach(console_access);
        worker.child.write_line(message_line.as_bytes())
            .map_err(|_| disconnected("Claude Code terminó con un error"))?;
        clock.sent();
        if active_reuse {
            clock.acknowledged();
        }
        let mut stream = if active_reuse {
            Stream::new_reused(req.max_turns, model)
        } else {
            Stream::new(req.max_turns, model)
        };
        stream.message = req.idle.message.clone();
        stream.denied_native = std::mem::take(&mut worker.denied_native);
        let result = Self::drive_with_console(
            &mut worker.child,
            &mut stream,
            req,
            cancel,
            on_text,
            session,
            &worker.console_slot,
            received_any,
            asked_drained,
            clock,
        );
        #[cfg(test)]
        { *self.trace.lock().unwrap_or_else(|e| e.into_inner()) = std::mem::take(&mut stream.seen); }
        worker.denied_native = std::mem::take(&mut stream.denied_native);
        if result.is_ok() || *asked_drained {
            if active_reuse {
                if let Some(sid) = worker.active_session_id.as_deref() {
                    if let Some(s) = session.filter(|s| s.console.is_none() || s.console_resumable) {
                        s.observe(sid);
                    }
                }
            }
            worker.init_verified = stream.checked;
            worker.turns += 1;
            if let Some(id) = session.and_then(|s| s.observed()).filter(|id| strict_session_uuid(id)) {
                worker.active_session_id = Some(id);
            }
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn run_pooled_turn(
        &self,
        req: &NativeRequest<'_>,
        cancel: &AtomicBool,
        on_text: &(dyn Fn(&str) + Sync),
        session: &NativeSession,
        model: &str,
        effort: Option<&str>,
        resume: Option<&str>,
        console_access: Option<Arc<crate::aether::native_console::Access>>,
        canonical_console_folder: Option<PathBuf>,
        system_path: &Path,
        message_line: &str,
        bridge_exe: &Path,
        turn_host: Arc<dyn ToolHost + Send + Sync>,
        listed: Option<Arc<AtomicBool>>,
        clock: &mut TurnClock,
    ) -> Result<NativeAnswer, AssistantError> {
        let key = ClaudeWarmKey {
            program: self.program.clone(),
            prefix: self.prefix.clone(),
            workspace: self.workspace.clone(),
            bridge_exe: bridge_exe.to_path_buf(),
            model: model.to_owned(),
            effort: effort.map(str::to_owned),
            system_hash: fnv1a_64(req.system.as_bytes()),
            persistent: true,
            console_folder: canonical_console_folder.as_deref().map(canonical_path_text),
        };

        if let Some(hit) = take_claude_warm_worker(&key, resume, turn_host.as_ref(), listed.as_ref()) {
            let (mut worker, active_reuse, prev_listed, catalog_drifted) = match hit {
                WarmHit::Standby(worker) => (worker, false, None, false),
                WarmHit::Active { worker, prev_listed, catalog_drifted } => {
                    (worker, true, prev_listed, catalog_drifted)
                }
            };
            let slot_host: Arc<dyn ToolHost + Send + Sync> = if catalog_drifted {
                CatalogAwareHost::new(turn_host.clone(), true)
            } else {
                turn_host.clone()
            };
            let mut received_any = false;
            let mut asked_drained = false;
            let outcome = self.execute_on_warm_worker(
                &mut worker,
                active_reuse,
                req,
                cancel,
                on_text,
                Some(session),
                model,
                message_line,
                slot_host,
                console_access.clone(),
                &mut received_any,
                &mut asked_drained,
                clock,
            );
            match outcome {
                Ok(answer) => {
                    if std::env::var_os("AETHER_PERF_PROVIDER").is_some() {
                        println!("PERF claude reused_worker=true");
                    }
                    if let Some(flag) = &listed {
                        if worker.bridge.slot().listed_ever() {
                            flag.store(true, Ordering::SeqCst);
                        }
                    }
                    let keep = worker.init_verified
                        && worker.active_session_id.is_some()
                        && worker.turns < WARM_MAX_SESSIONS
                        && !cancel.load(Ordering::SeqCst)
                        && worker.bridge.slot().in_flight() == 0
                        && worker.child.is_alive();
                    if keep {
                        park_claude_warm_worker(worker);
                    } else {
                        drop(worker);
                    }
                    return Ok(answer);
                }
                Err(err)
                    if err.detail.as_deref() == Some(DISCONNECTED)
                        && !received_any
                        && !cancel.load(Ordering::SeqCst)
                        && worker.bridge.slot().in_flight() == 0 =>
                {
                    // Parked worker exited before emitting any frame (e.g. idle exit or 1-turn script).
                    // Drop it cleanly and transparently respawn once on the cold path.
                    drop(worker);
                    clock.reset_attempt();
                    if let (Some(flag), Some(prev)) = (&listed, prev_listed) {
                        flag.store(prev, Ordering::SeqCst);
                    }
                }
                Err(err) => {
                    if let Some(flag) = &listed {
                        if worker.bridge.slot().listed_ever() {
                            flag.store(true, Ordering::SeqCst);
                        }
                    }
                    let graceful_ask = asked_drained && cancel.load(Ordering::SeqCst) && req.idle.is_asked_stop();
                    let keep = graceful_ask
                        && worker.init_verified
                        && worker.active_session_id.is_some()
                        && worker.turns < WARM_MAX_SESSIONS
                        && worker.bridge.slot().in_flight() == 0
                        && worker.child.is_alive();
                    if keep {
                        park_claude_warm_worker(worker);
                    } else {
                        drop(worker);
                    }
                    return Err(err);
                }
            }
        }

        if std::env::var_os("AETHER_PERF_PROVIDER").is_some() {
            println!("PERF claude reused_worker=false");
        }
        let mut worker = self.spawn_warm_worker(
            key,
            model,
            effort,
            resume,
            console_access.as_deref().map(|a| a.folder()),
            session.console_resumable,
            system_path,
        )?;
        let mut received_any = false;
        let mut asked_drained = false;
        let outcome = self.execute_on_warm_worker(
            &mut worker,
            false,
            req,
            cancel,
            on_text,
            Some(session),
            model,
            message_line,
            turn_host,
            console_access,
            &mut received_any,
            &mut asked_drained,
            clock,
        );
        match outcome {
            Ok(answer) => {
                let keep = worker.init_verified
                    && worker.active_session_id.is_some()
                    && worker.turns < WARM_MAX_SESSIONS
                    && !cancel.load(Ordering::SeqCst)
                    && worker.bridge.slot().in_flight() == 0
                    && worker.child.is_alive();
                if keep {
                    park_claude_warm_worker(worker);
                } else {
                    drop(worker);
                }
                Ok(answer)
            }
            Err(err) => {
                let graceful_ask = asked_drained && cancel.load(Ordering::SeqCst) && req.idle.is_asked_stop();
                let keep = graceful_ask
                    && worker.init_verified
                    && worker.active_session_id.is_some()
                    && worker.turns < WARM_MAX_SESSIONS
                    && worker.bridge.slot().in_flight() == 0
                    && worker.child.is_alive();
                if keep {
                    park_claude_warm_worker(worker);
                } else {
                    drop(worker);
                }
                Err(err)
            }
        }
    }

    fn run_turn(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: Option<&NativeSession>, clock: &mut TurnClock) -> Result<NativeAnswer, AssistantError> {
        let turn_host = self.attached_host.lock().unwrap_or_else(|e| e.into_inner()).take();
        let listed = self.listed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if cancel.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "cancelado")); }
        let model = req.model.unwrap_or(&self.model);
        if !valid_model(model) { return Err(provider("El modelo pedido para Claude Code no es válido")); }
        let console_arc = session.and_then(|session| session.console.clone());
        let console_resumable = session.is_some_and(|session| session.console_resumable);
        let resume = session
            .filter(|session| session.console.is_none() || session.console_resumable)
            .and_then(|session| session.resume.as_deref());
        if resume.is_some_and(|id| !strict_session_uuid(id)) {
            return Err(provider("El identificador de sesión de Claude Code no es un UUID válido"));
        }
        // The effort stays only while the model accepts it: an unvalidated token never reaches the command line.
        let effort = req.effort.or(self.effort.as_deref()).and_then(|e| crate::assistant::models::find_effort("claude", model, e));
        if req.prompt.len() > MAX_INPUT { return Err(AssistantError::new("oversize", "El contexto supera el límite de entrada")); }
        // The turn's images ride in the same message, before the text (aether-documents-and-images S4).
        let content = crate::aether::images::anthropic_blocks(req.prompt, req.images);
        let message = serde_json::json!({"type": "user", "message": {"role": "user", "content": content}});
        let message_line = message.to_string();
        std::fs::create_dir_all(&self.workspace).map_err(|_| provider("Radar no pudo preparar su carpeta del asistente para Claude Code"))?;
        crate::sweep::in_background("aether-claude-sweep", &self.workspace, STALE_CONFIG, |workspace| sweep_stale_configs(workspace, STALE_CONFIG));
        let system = shared_file(&self.workspace, req.system).ok_or_else(|| provider("Radar no pudo preparar las reglas para Claude Code"))?;
        let canonical_console_folder = if let Some(access) = &console_arc {
            if !access.folder().is_absolute() || !access.folder().is_dir() {
                return Err(provider("La carpeta de consola autorizada ya no está disponible"));
            }
            Some(std::fs::canonicalize(access.folder()).unwrap_or_else(|_| access.folder().to_path_buf()))
        } else {
            None
        };

        let mut cold_host = None;
        if self.pooled {
            if let (Some(host), Some(bridge_exe)) = (turn_host, bridge_exe_from_config(&req.mcp_config)) {
                if let Some(chat_session) = session.filter(|s| s.console.is_none() || s.console_resumable) {
                    return self.run_pooled_turn(
                        req,
                        cancel,
                        on_text,
                        chat_session,
                        model,
                        effort,
                        resume,
                        console_arc,
                        canonical_console_folder,
                        &system,
                        &message_line,
                        &bridge_exe,
                        host,
                        listed,
                        clock,
                    );
                } else if session.is_none() {
                    // Never reuse an already-used Claude worker across unrelated `session: None` turns,
                    // but allow claiming a fresh zero-turn standby pre-warmed worker and drop it after the turn.
                    let standby_key = ClaudeWarmKey {
                        program: self.program.clone(),
                        prefix: self.prefix.clone(),
                        workspace: self.workspace.clone(),
                        bridge_exe: bridge_exe.clone(),
                        model: model.to_owned(),
                        effort: effort.map(str::to_owned),
                        system_hash: fnv1a_64(req.system.as_bytes()),
                        persistent: true,
                        console_folder: None,
                    };
                    if let Some(WarmHit::Standby(mut worker)) =
                        take_claude_warm_worker(&standby_key, None, host.as_ref(), listed.as_ref())
                    {
                        let mut received_any = false;
                        let mut asked_drained = false;
                        let outcome = self.execute_on_warm_worker(
                            &mut worker,
                            false,
                            req,
                            cancel,
                            on_text,
                            None,
                            model,
                            &message_line,
                            host.clone(),
                            None,
                            &mut received_any,
                            &mut asked_drained,
                            clock,
                        );
                        match outcome {
                            Ok(answer) => {
                                if std::env::var_os("AETHER_PERF_PROVIDER").is_some() {
                                    println!("PERF claude reused_worker=true");
                                }
                                if let Some(flag) = &listed {
                                    if worker.bridge.slot().listed_ever() {
                                        flag.store(true, Ordering::SeqCst);
                                    }
                                }
                                drop(worker);
                                return Ok(answer);
                            }
                            Err(err)
                                if err.detail.as_deref() == Some(DISCONNECTED)
                                    && !received_any
                                    && !cancel.load(Ordering::SeqCst)
                                    && worker.bridge.slot().in_flight() == 0 =>
                            {
                                drop(worker);
                                clock.reset_attempt();
                            }
                            Err(err) => {
                                drop(worker);
                                return Err(err);
                            }
                        }
                    }
                    cold_host = Some((host, bridge_exe));
                } else {
                    cold_host = Some((host, bridge_exe));
                }
            }
            if std::env::var_os("AETHER_PERF_PROVIDER").is_some() {
                println!("PERF claude reused_worker=false");
            }
        }

        // If `uses_persistent_bridge()` omitted a per-turn bridge and we fell back to a cold one-shot
        // child (e.g. `session: None` with no standby, or non-resumable console), host it on a local
        // `PersistentBridge` declared first so it outlives both `config` and `child`.
        let local_bridge = if is_persistent_placeholder(&req.mcp_config) {
            let (host, bridge_exe) = cold_host.ok_or_else(|| provider("Radar no pudo preparar el puente MCP para Claude Code"))?;
            let bridge = PersistentBridge::start().map_err(|_| provider("Radar no pudo abrir el puente MCP para Claude Code"))?;
            let cfg_json = bridge.mcp_config(&bridge_exe).to_string();
            Some((bridge, host, cfg_json))
        } else {
            None
        };
        let _local_turn_guard = local_bridge.as_ref().map(|(b, h, _)| b.attach(h.clone()));
        let fallback_config_json = local_bridge.is_none().then(|| req.mcp_config.to_string());
        let config_bytes = match &local_bridge {
            Some((_, _, cfg)) => cfg.as_bytes(),
            None => fallback_config_json.as_deref().unwrap_or_default().as_bytes(),
        };
        // Dropped after the child (declared first): the config, which holds the turn's token, outlives the process by nothing.
        let config = TempFile::create(&self.workspace.join(format!("aether-mcp-{}.json", uuid::Uuid::new_v4())), config_bytes)
            .map_err(|_| provider("Radar no pudo preparar la configuración de herramientas para Claude Code"))?;
        let command = match session {
            Some(_) => self.command_with_console(
                model,
                effort,
                config.path(),
                &system,
                true,
                resume,
                console_arc.as_deref().map(|a| a.folder()),
                console_resumable,
            ),
            None => self.command(model, effort, config.path(), &system),
        };
        let mut child = PersistentChild::spawn(command).map_err(|failure| match failure {
            Failure::Unsupported => AssistantError::new("unsupported", "El asistente necesita compatibilidad con objetos de trabajo de Windows, que no está disponible aquí"),
            _ => provider("No se pudo iniciar Claude Code"),
        })?;
        let console_slot = ConsoleSlot::new();
        let _console_guard = console_slot.attach(console_arc);
        // One user message; stdin stays open until the result (the CLI waits for more input), then dropping the child ends it.
        child.write_line(message_line.as_bytes()).map_err(|_| disconnected("Claude Code terminó con un error"))?;
        clock.sent();
        let mut stream = Stream::new(req.max_turns, model);
        stream.message = req.idle.message.clone();
        let mut received_any = false;
        let mut asked_drained = false;
        let result = Self::drive_with_console(&mut child, &mut stream, req, cancel, on_text, session, &console_slot, &mut received_any, &mut asked_drained, clock);
        #[cfg(test)]
        { *self.trace.lock().unwrap_or_else(|e| e.into_inner()) = std::mem::take(&mut stream.seen); }
        drop(child);
        if let (Some(flag), Some((bridge, _, _))) = (&listed, &local_bridge) {
            if bridge.slot().listed_ever() {
                flag.store(true, Ordering::SeqCst);
            }
        }
        result
    }

    /// Reads the CLI's stdout until the answer, a failure, cancellation, or an idle timeout.
    #[allow(clippy::too_many_arguments)]
    fn drive_with_console(
        child: &mut PersistentChild,
        stream: &mut Stream,
        req: &NativeRequest<'_>,
        cancel: &AtomicBool,
        on_text: &(dyn Fn(&str) + Sync),
        session: Option<&NativeSession>,
        console_slot: &ConsoleSlot,
        received_any: &mut bool,
        asked_drained: &mut bool,
        clock: &mut TurnClock,
    ) -> Result<NativeAnswer, AssistantError> {
        let mut command_traces: HashMap<String, crate::aether::activity::Trace> = HashMap::new();
        let mut asked_drain_deadline: Option<Instant> = None;
        loop {
            if let Some(deadline) = asked_drain_deadline {
                if !req.idle.is_asked_stop() {
                    return Err(AssistantError::new("cancelled", "cancelado"));
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(AssistantError::new("cancelled", "cancelado"));
                }
                match child.recv_line(left.min(POLL)) {
                    Ok(line) => {
                        *received_any = true;
                        let mut trimmed = line.as_slice();
                        while let [rest @ .., b'\n' | b'\r'] = trimmed { trimmed = rest; }
                        if trimmed.len() > MAX_LINE {
                            return Err(AssistantError::new("cancelled", "cancelado"));
                        }
                        let Ok(value) = serde_json::from_slice::<Value>(trimmed) else { continue };
                        if let Some(s) = session.filter(|s| s.console.is_none() || s.console_resumable) {
                            if value["type"] == "result" || (value["type"] == "system" && value["subtype"] == "init") {
                                if let Some(id) = value["session_id"].as_str().filter(|id| strict_session_uuid(id)) {
                                    s.observe(id);
                                }
                            }
                        }
                        match value["type"].as_str() {
                            Some("control_request") => return Err(AssistantError::new("cancelled", "cancelado")),
                            Some("result") => {
                                if stream.checked && stream.pending_native.is_empty() && stream.approved_native.is_empty() && req.idle.is_asked_stop() {
                                    *asked_drained = true;
                                    req.idle.mark_asked_drained();
                                }
                                return Err(AssistantError::new("cancelled", "cancelado"));
                            }
                            Some("user") => {
                                let _ = stream.user(&value, console_slot.current().is_some());
                            }
                            _ => {}
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return Err(AssistantError::new("cancelled", "cancelado")),
                }
                continue;
            }
            if cancel.load(Ordering::SeqCst) {
                if req.idle.is_asked_stop() && stream.checked && stream.pending_native.is_empty() && stream.approved_native.is_empty() {
                    let interrupt = serde_json::json!({
                        "type": "control_request",
                        "request_id": "aether-ask-interrupt",
                        "request": { "subtype": "interrupt" }
                    });
                    if child.write_line(interrupt.to_string().as_bytes()).is_ok() {
                        asked_drain_deadline = Some(Instant::now() + ASKED_DRAIN_CAP);
                        continue;
                    }
                }
                return Err(AssistantError::new("cancelled", "cancelado"));
            }
            let left = req.idle.remaining();
            if left.is_zero() { return Err(AssistantError::new("timeout", "Claude Code no terminó a tiempo")); }
            match child.recv_line(left.min(POLL)) {
                Ok(line) => {
                    *received_any = true;
                    let before = stream.turns.len() + stream.anonymous as usize;
                    let event = stream.feed_chat_with_console(&line, session, console_slot);
                    if let Some(s) = session {
                        if s.resume.is_some() && s.observed() == s.resume {
                            clock.acknowledged();
                        }
                    }
                    match event {
                        Event::Ignore => {}
                        Event::Progress => {
                            req.idle.pulse();
                            let round = stream.turns.len() + stream.anonymous as usize;
                            if round > before { (req.on_step)(round as u32); }
                        }
                        Event::Text(text) => { req.idle.pulse(); clock.text(&text); on_text(&text); }
                        Event::Permission(permission) => {
                            let Some(access) = console_slot.current() else { return Err(tool_use()) };
                            if let Verdict::Deny(why) = authorize_native_permission(&access, &permission, cancel)? {
                                // Claude carries the reason itself, so it is not said again with a result of Aether.
                                access.take_refusal();
                                stream.denied_native.insert(permission.tool_use_id, false);
                                let response = serde_json::json!({
                                    "type": "control_response",
                                    "response": {
                                        "subtype": "success",
                                        "request_id": permission.request_id,
                                        "response": {"behavior": "deny", "message": format!("refused: {why}")}
                                    }
                                });
                                child.write_line(response.to_string().as_bytes())
                                    .map_err(|_| disconnected("Claude Code terminó al recibir la respuesta de consola"))?;
                                req.idle.pulse();
                                continue;
                            }
                            let call = NativeCall { tool: permission.tool.clone(), input: permission.input.clone() };
                            if stream.approved_native.insert(permission.tool_use_id.clone(), call).is_some() { return Err(tool_use()); }
                            let response = serde_json::json!({
                                "type": "control_response",
                                "response": {
                                    "subtype": "success",
                                    "request_id": permission.request_id,
                                    "response": {"behavior": "allow", "updatedInput": permission.input}
                                }
                            });
                            child.write_line(response.to_string().as_bytes())
                                .map_err(|_| disconnected("Claude Code terminó al recibir la autorización de consola"))?;
                            access.opened(&permission.tool_use_id);
                            let trace = match permission.tool.as_str() {
                                "Bash" => permission.input["command"].as_str().and_then(|cmd| access.command_activity("Claude Code · shell", cmd)),
                                "Read" => permission.input["file_path"].as_str().and_then(|path| access.read_activity(path)),
                                _ => None,
                            };
                            if let Some(trace) = trace {
                                command_traces.insert(permission.tool_use_id, trace);
                            }
                            req.idle.pulse();
                        }
                        Event::NativeResults(results) => {
                            // A result can close several approved calls. Claude
                            // does not give us their individual start times.
                            use crate::aether::activity::Outcome;
                            for (id, is_error) in results {
                                if let Some(access) = console_slot.current() { access.closed(&id); }
                                let Some(trace) = command_traces.remove(&id) else { continue };
                                let outcome = match is_error {
                                    Some(false) => Outcome::Succeeded,
                                    Some(true) => Outcome::Failed,
                                    None => Outcome::Unknown,
                                };
                                trace.finish(outcome, "PC");
                            }
                            req.idle.pulse();
                        }
                        Event::Done(answer) => { clock.text(&answer.text); return Ok(answer); }
                        Event::Fail(error) => return Err(error),
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(disconnected("Claude Code terminó sin dar un resultado")),
            }
        }
    }
}

struct TurnClock {
    start: Instant,
    sample: NativeTiming,
}

impl TurnClock {
    fn start(resumed: bool) -> Self {
        Self { start: Instant::now(), sample: NativeTiming { resumed, ..NativeTiming::default() } }
    }

    fn elapsed(&self) -> u64 { self.start.elapsed().as_micros() as u64 }

    fn sent(&mut self) { self.sample.setup_us = Some(self.elapsed()); }

    fn reset_attempt(&mut self) {
        self.sample.setup_us = None;
        self.sample.resume_us = None;
        self.sample.first_text_us = None;
    }

    fn acknowledged(&mut self) {
        if self.sample.resume_us.is_none() {
            self.sample.resume_us = self.sample.setup_us.map(|sent| self.elapsed().saturating_sub(sent));
        }
    }

    fn text(&mut self, text: &str) {
        if self.sample.first_text_us.is_none() && !text.trim().is_empty() {
            self.sample.first_text_us = Some(self.elapsed());
        }
    }

    fn finish(mut self, failed: bool) -> NativeTiming {
        self.sample.failed = failed;
        self.sample.total_us = self.elapsed();
        self.sample
    }
}

impl NativeRunner for ClaudeNativeRunner {
    fn uses_persistent_bridge(&self) -> bool { self.pooled }

    fn watch_listing(&self, listed: &Arc<AtomicBool>) {
        *self.listed.lock().unwrap_or_else(|e| e.into_inner()) = Some(listed.clone());
    }

    fn attach_host(&self, host: Arc<dyn ToolHost + Send + Sync>) {
        *self.attached_host.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
    }

    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.run_turn(req, cancel, on_text, None, &mut TurnClock::start(false))
    }

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        let can_resume = session.console.is_none() || session.console_resumable;
        let mut clock = TurnClock::start(session.resume.is_some() && can_resume);
        let result = self.run_turn(req, cancel, on_text, Some(session), &mut clock);
        if let Ok(ref answer) = result {
            clock.text(&answer.text);
        }
        let mut timing = clock.finish(result.is_err());
        if session.observed().is_none() { timing.resume_us = None; }
        *session.timing.lock().unwrap_or_else(|e| e.into_inner()) = Some(timing);
        result
    }
}

fn strict_session_uuid(value: &str) -> bool {
    value.len() == 36 && uuid::Uuid::parse_str(value).is_ok_and(|parsed| parsed.hyphenated().to_string() == value)
}

#[cfg(test)]
mod tests;
