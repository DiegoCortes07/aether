//! Claude Code with native tool calls over the MCP bridge (odd/tasks/aether-mcp-native.md T6, S1/S5/S8).
//!
//! `claude` is started in stream-json mode with AETHER's bridge as its only MCP server and no built-in tool: the model calls
//! AETHER's tools itself and every call reaches `Aether::dispatch_call` through `mcp_bridge` (S8). There is NO `--max-turns` in
//! this CLI (L8): the runner counts the model's turns in the stream and stops the CLI past the limit, and the wall clock is the
//! idle timeout. `--safe-mode` stays off (it turns MCP servers off); `--restricted`, `--strict-mcp-config` and
//! `--allowedTools mcp__aether` carry the isolation, and anything that is not an AETHER tool fails closed.
//!
//! The stream is read by `Stream`, a pure state machine fed line by line; the process code only moves bytes.
use crate::aether::mcp_rpc::SERVER_NAME;
use crate::aether::native_turn::{NativeAnswer, NativeRequest, NativeRunner, NativeSession, BRIDGE_STATUS};
use crate::aether::turn_progress::MessageCalls;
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
use std::sync::Arc;
use std::time::Duration;
#[cfg(test)]
use std::sync::Mutex;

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
        Self {
            max_turns, requested: requested.to_owned(), checked: false, turns: HashSet::new(), anonymous: 0,
            current_msg_id: None, current_text: String::new(), current_tools: Vec::new(),
            pending_native: HashMap::new(), approved_native: HashMap::new(), pending_aether: HashSet::new(), control_requests: HashSet::new(),
            last_text_only: String::new(), preserved_text: String::new(), message: Arc::default(),
            #[cfg(test)]
            seen: Vec::new(),
        }
    }

    fn prefix() -> String { format!("mcp__{SERVER_NAME}__") }

    /// One line of the CLI's stdout. Unknown events, and lines that are not JSON, are ignored.
    #[cfg(test)]
    pub(crate) fn feed(&mut self, raw: &[u8]) -> Event { self.feed_chat(raw, None) }

    fn feed_chat(&mut self, raw: &[u8], session: Option<&NativeSession>) -> Event {
        let mut raw = raw;
        while let [rest @ .., b'\n' | b'\r'] = raw { raw = rest; }
        if raw.len() > MAX_LINE { return Event::Fail(provider("Claude Code envió una línea demasiado larga")); }
        let Ok(value) = serde_json::from_slice::<Value>(raw) else { return Event::Ignore };
        if let Some(session) = session.filter(|session| session.console.is_none()) {
            if value["type"] == "result" || (value["type"] == "system" && value["subtype"] == "init") {
                if let Some(id) = value["session_id"].as_str().filter(|id| strict_session_uuid(id)) {
                    session.observe(id);
                }
            }
        }
        #[cfg(test)]
        self.seen.push(format!("{}/{}", value["type"].as_str().unwrap_or("?"), value["subtype"].as_str().or(value["event"]["type"].as_str()).unwrap_or("")));
        match value["type"].as_str() {
            Some("system") if value["subtype"] == "init" => self.init(&value, session.is_some_and(|s| s.console.is_some())),
            Some("control_request") => {
                if let Some(access) = session.and_then(|s| s.console.as_ref()) { access.mark_used(); }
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
                let console = session.and_then(|s| s.console.as_ref());
                if let Some(access) = console {
                    if has_native_tool_use(&value["message"]) { access.mark_used(); }
                }
                self.assistant(&value["message"], console.is_some())
            }
            Some("user") => self.user(&value, session.is_some_and(|s| s.console.is_some())),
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
                    if self.pending_aether.contains(id) || self.pending_native.contains_key(id) || self.approved_native.contains_key(id)
                        || !aether_ids.insert(id.to_owned()) { return Event::Fail(tool_use()); }
                }
                continue;
            }
            if !console || !native_tool(name) { return Event::Fail(tool_use()); }
            let Some(id) = block["id"].as_str().filter(|id| valid_control_id(id)) else { return Event::Fail(tool_use()) };
            if self.pending_native.contains_key(id) || self.approved_native.contains_key(id) || self.pending_aether.contains(id) {
                return Event::Fail(tool_use());
            }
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

    fn user(&mut self, message: &Value, console: bool) -> Event {
        if !console { return Event::Ignore; }
        let Some(blocks) = message["message"]["content"].as_array() else { return Event::Ignore };
        let mut results = Vec::new();
        for block in blocks.iter().filter(|block| block["type"] == "tool_result") {
            let Some(id) = block["tool_use_id"].as_str().filter(|id| valid_control_id(id)) else { return Event::Fail(tool_use()) };
            if self.approved_native.remove(id).is_some() {
                results.push((id.to_owned(), block["is_error"].as_bool()));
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
        // Any denial, of any shape, means a tool outside the allowed ones was asked for.
        if !matches!(&result["permission_denials"], Value::Null) && result["permission_denials"].as_array().is_none_or(|d| !d.is_empty()) {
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

fn authorize_native_permission(
    access: &crate::aether::native_console::Access,
    request: &NativePermission,
    cancel: &AtomicBool,
) -> Result<(), AssistantError> {
    let root = access.folder();
    if !root.is_absolute() { return Err(tool_use()); }
    let root = std::fs::canonicalize(root).map_err(|_| tool_use())?;
    match request.tool.as_str() {
        "Bash" => {
            let input = request.input.as_object().ok_or_else(tool_use)?;
            if input.keys().any(|key| !matches!(key.as_str(), "command" | "cwd" | "description" | "timeout" | "run_in_background")) {
                return Err(tool_use());
            }
            if input.get("description").is_some_and(|value| !value.is_string())
                || input.get("timeout").is_some_and(|value| !value.is_u64())
                || input.get("run_in_background").is_some_and(|value| value != false) {
                return Err(tool_use());
            }
            let command = input.get("command").and_then(Value::as_str)
                .filter(|command| !command.trim().is_empty() && command.chars().count() <= 8_192).ok_or_else(tool_use)?;
            let cwd = match input.get("cwd") {
                Some(value) => scoped_existing_path(&root, value.as_str().ok_or_else(tool_use)?).ok_or_else(tool_use)?,
                // canonicalize can return a verbatim drive path on Windows.
                // An omitted working directory is the already verified root,
                // not an untrusted UNC path supplied by the model.
                None => root.clone(),
            };
            if !same_canonical_path(&cwd, &root) { return Err(tool_use()); }
            access.approve("Bash", command, access.folder(), cancel).map_err(|_| permission_refused())
        }
        "Read" => {
            let input = request.input.as_object().ok_or_else(tool_use)?;
            if input.keys().any(|key| !matches!(key.as_str(), "file_path" | "offset" | "limit"))
                || input.get("offset").is_some_and(|value| !value.is_u64())
                || input.get("limit").is_some_and(|value| !value.is_u64()) {
                return Err(tool_use());
            }
            let path = input.get("file_path").and_then(Value::as_str).filter(|path| !path.is_empty()).ok_or_else(tool_use)?;
            let path = scoped_existing_path(&root, path).ok_or_else(tool_use)?;
            let label = format!("Read {}", path.to_string_lossy());
            access.approve("Read", &label, access.folder(), cancel).map_err(|_| permission_refused())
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

fn permission_refused() -> AssistantError {
    AssistantError::new("permission_denied", "La consola nativa de Claude no fue autorizada en esta conversación")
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

/// `text` as a file in `workspace` named by its content, so another build with other rules writes another file instead of
/// racing on the same name (`assistant_claude::system_rules` does the same for the one-shot provider).
fn shared_file(workspace: &Path, text: &str) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hash);
    let file = workspace.join(format!("aether-native-rules-{:016x}.txt", hash.finish()));
    if std::fs::read(&file).ok().as_deref() != Some(text.as_bytes()) {
        let tmp = workspace.join(format!(".aether-native-rules-{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, text).ok()?;
        if std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
            // Another run wrote it first: fine when its bytes are the text.
            if std::fs::read(&file).ok().as_deref() != Some(text.as_bytes()) { return None; }
        }
    }
    Some(file)
}

/// Runs `claude` for native turns: the same CLI, folder, model and effort as `ClaudeProvider`.
pub(crate) struct ClaudeNativeRunner {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    effort: Option<String>,
    /// What the last run's stream showed, by type (the live test reports it).
    #[cfg(test)]
    pub(crate) trace: Mutex<Vec<String>>,
}

impl ClaudeNativeRunner {
    pub(crate) fn new(program: PathBuf, prefix: Vec<OsString>, workspace: PathBuf, model: String, effort: Option<String>) -> Self {
        Self {
            program, prefix, workspace, model, effort,
            #[cfg(test)]
            trace: Mutex::new(Vec::new()),
        }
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
        self.command_with_console(model, effort, config, system, persistent, resume, None)
    }

    fn command_with_console(
        &self, model: &str, effort: Option<&str>, config: &Path, system: &Path, persistent: bool,
        resume: Option<&str>, console: Option<&crate::aether::native_console::Access>,
    ) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.prefix);
        let mut index = 0;
        while index < ARGS.len() {
            match ARGS[index] {
                "--tools" => {
                    cmd.arg("--tools").arg(if console.is_some() { "Bash,Read" } else { "" });
                    index += 2;
                }
                "--permission-mode" => {
                    cmd.arg("--permission-mode").arg(if console.is_some() { "manual" } else { "dontAsk" });
                    index += 2;
                }
                "--permission-prompts" => {
                    cmd.arg("--permission-prompts").arg(if console.is_some() { "host" } else { "none" });
                    index += 2;
                }
                arg => {
                    if !persistent || console.is_some() || arg != "--no-session-persistence" { cmd.arg(arg); }
                    index += 1;
                }
            }
        }
        if console.is_some() {
            // Route one-shot asks through the same process's stdin/stdout control channel; never persist this setting.
            cmd.args(["--permission-prompt-tool", "stdio", "--settings", r#"{"permissions":{"ask":["Bash","Read"]}}"#]);
        }
        if let Some(session) = resume { cmd.args(["--resume", session]); }
        cmd.arg("--mcp-config").arg(config).args(["--model", model]);
        if let Some(effort) = effort { cmd.args(["--effort", effort]); }
        let cwd = console.map_or(self.workspace.as_path(), |access| access.folder());
        cmd.arg("--system-prompt-file").arg(system).current_dir(cwd);
        crate::assistant_claude::isolate_chat(&mut cmd);
        cmd
    }

    fn run_turn(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: Option<&NativeSession>) -> Result<NativeAnswer, AssistantError> {
        if cancel.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "cancelado")); }
        let model = req.model.unwrap_or(&self.model);
        if !valid_model(model) { return Err(provider("El modelo pedido para Claude Code no es válido")); }
        let console = session.and_then(|session| session.console.as_deref());
        let resume = session.filter(|session| session.console.is_none()).and_then(|session| session.resume.as_deref());
        if resume.is_some_and(|id| !strict_session_uuid(id)) {
            return Err(provider("El identificador de sesión de Claude Code no es un UUID válido"));
        }
        // The effort stays only while the model accepts it: an unvalidated token never reaches the command line.
        let effort = req.effort.or(self.effort.as_deref()).and_then(|e| crate::assistant::models::find_effort("claude", model, e));
        if req.prompt.len() > MAX_INPUT { return Err(AssistantError::new("oversize", "El contexto supera el límite de entrada")); }
        // The turn's images ride in the same message, before the text (aether-documents-and-images S4).
        let content = crate::aether::images::anthropic_blocks(req.prompt, req.images);
        let message = serde_json::json!({"type": "user", "message": {"role": "user", "content": content}});
        std::fs::create_dir_all(&self.workspace).map_err(|_| provider("Radar no pudo preparar su carpeta del asistente para Claude Code"))?;
        crate::sweep::in_background("aether-claude-sweep", &self.workspace, STALE_CONFIG, |workspace| sweep_stale_configs(workspace, STALE_CONFIG));
        let system = shared_file(&self.workspace, req.system).ok_or_else(|| provider("Radar no pudo preparar las reglas para Claude Code"))?;
        // Dropped after the child (declared first): the config, which holds the turn's token, outlives the process by nothing.
        let config = TempFile::create(&self.workspace.join(format!("aether-mcp-{}.json", uuid::Uuid::new_v4())), req.mcp_config.to_string().as_bytes())
            .map_err(|_| provider("Radar no pudo preparar la configuración de herramientas para Claude Code"))?;
        if let Some(access) = console {
            if !access.folder().is_absolute() || !access.folder().is_dir() {
                return Err(provider("La carpeta de consola autorizada ya no está disponible"));
            }
        }
        let command = match session {
            Some(_) => self.command_with_console(model, effort, config.path(), &system, true, resume, console),
            None => self.command(model, effort, config.path(), &system),
        };
        let mut child = PersistentChild::spawn(command).map_err(|failure| match failure {
            Failure::Unsupported => AssistantError::new("unsupported", "El asistente necesita compatibilidad con objetos de trabajo de Windows, que no está disponible aquí"),
            _ => provider("No se pudo iniciar Claude Code"),
        })?;
        // One user message; stdin stays open until the result (the CLI waits for more input), then dropping the child ends it.
        child.write_line(message.to_string().as_bytes()).map_err(|_| disconnected("Claude Code terminó con un error"))?;
        let mut stream = Stream::new(req.max_turns, model);
        stream.message = req.idle.message.clone();
        let result = Self::drive(&mut child, &mut stream, req, cancel, on_text, session);
        #[cfg(test)]
        { *self.trace.lock().unwrap_or_else(|e| e.into_inner()) = std::mem::take(&mut stream.seen); }
        drop(child);
        result
    }

    /// Reads the CLI's stdout until the answer, a failure, cancellation, or an idle timeout.
    fn drive(child: &mut PersistentChild, stream: &mut Stream, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: Option<&NativeSession>) -> Result<NativeAnswer, AssistantError> {
        let mut command_traces: HashMap<String, crate::aether::activity::Trace> = HashMap::new();
        loop {
            if cancel.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "cancelado")); }
            let left = req.idle.remaining();
            if left.is_zero() { return Err(AssistantError::new("timeout", "Claude Code no terminó a tiempo")); }
            match child.recv_line(left.min(POLL)) {
                Ok(line) => {
                    let before = stream.turns.len() + stream.anonymous as usize;
                    match stream.feed_chat(&line, session) {
                        Event::Ignore => {}
                        Event::Progress => {
                            req.idle.pulse();
                            let round = stream.turns.len() + stream.anonymous as usize;
                            if round > before { (req.on_step)(round as u32); }
                        }
                        Event::Text(text) => { req.idle.pulse(); on_text(&text); }
                        Event::Permission(permission) => {
                            let Some(access) = session.and_then(|session| session.console.as_ref()) else { return Err(tool_use()) };
                            authorize_native_permission(access, &permission, cancel)?;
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
                                let Some(trace) = command_traces.remove(&id) else { continue };
                                let outcome = match is_error {
                                    Some(false) => Outcome::Succeeded,
                                    Some(true) => Outcome::Failed,
                                    None => Outcome::Unknown,
                                };
                                trace.finish(outcome, "PC");
                            }
                        }
                        Event::Done(answer) => return Ok(answer),
                        Event::Fail(error) => return Err(error),
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(disconnected("Claude Code terminó sin dar un resultado")),
            }
        }
    }
}

impl NativeRunner for ClaudeNativeRunner {
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.run_turn(req, cancel, on_text, None)
    }

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        self.run_turn(req, cancel, on_text, Some(session))
    }
}

fn strict_session_uuid(value: &str) -> bool {
    value.len() == 36 && uuid::Uuid::parse_str(value).is_ok_and(|parsed| parsed.hyphenated().to_string() == value)
}

#[cfg(test)]
mod tests;
