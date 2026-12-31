//! OpenCode with native tool calls over the MCP bridge, as an ACP agent (`opencode acp`).
//!
//! Adapter behavior verified on OpenCode 2.5.1 (see `docs/aether-native-tools.md`):
//! - A private config folder per turn (`OPENCODE_CONFIG_DIR`) takes the place of the user's global one: their MCP servers,
//!   plugins, skills, agents and `AGENTS.md` do not load, and nothing of theirs is written. `OPENCODE_CONFIG_PROJECT_DISABLE`
//!   leaves the working folder's config out, and no other `OPENCODE_*` variable is inherited (they can carry config).
//! - Only the providers the user defined in that global config are carried over, in a file of their own: the model they chose
//!   may be one of them.
//! - Its rules deny every tool but `aether_*` and every MCP server but `aether`, globally and on the turn's own agent.
//! - The relay goes as the session's MCP server (`mcpServers`), so the turn's token is never written to disk. OpenCode waits
//!   for that server before it opens the session, but opens it all the same when the server fails, and the model would then
//!   answer without tools. The prompt is held until the host has served `tools/list`.
//! - OpenCode answers with another model when it does not know the configured one: mode and model are set on the session and
//!   must come back confirmed.
//!
//! What OpenCode reports is read by `Turn`, a pure state machine. Without a chat grant every tool that is not AETHER's
//! ends the turn. With eligible chat access, `shell` still needs its correlated one-use ACP permission and an exact selected-folder scope.
use crate::aether::images;
use crate::aether::mcp_rpc::SERVER_NAME;
use crate::aether::native_console::Access;
use crate::aether::native_turn::{is_presentation_tool, merge_presentation_answer, NativeAnswer, NativeRequest, NativeRunner, NativeSession, BRIDGE_STATUS};
use crate::assistant::{overflow, usage::Usage, valid_model, AssistantError};
use crate::assistant_codex_native::CALLS_PER_TURN;
use crate::assistant_opencode::NO_MODEL;
use crate::opencode_process::{Failure, PersistentChild};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) const AGENT_NAME: &str = "radar-native";
/// How often the run looks at the cancel flag and the clock while OpenCode works.
const POLL: Duration = Duration::from_millis(25);
/// How long an idle warm `opencode acp` worker stays alive before being reaped.
const WARM_IDLE_LIMIT: Duration = Duration::from_secs(60);
/// Maximum sessions handled by a single warm `opencode acp` worker before recycling.
const WARM_MAX_SESSIONS: usize = 16;
/// How long an open session may take to show that the host served `tools/list` (normally it already did).
const LISTING_GRACE: Duration = Duration::from_secs(5);
/// How long a non-pooled teardown waits for OpenCode to delete a session nobody will continue.
const FORGET_WITHIN: Duration = Duration::from_millis(100);
/// The per-turn config folders, inside Radar's own folder for OpenCode.
const CONFIG_PREFIX: &str = "aether-native-";
/// No run lasts this long: an older config folder is the leftover of a killed app.
const STALE_CONFIG: Duration = Duration::from_secs(10 * 60);
/// The direct-API keys no inference CLI inherits (the envelope provider removes the same ones).
pub(crate) const SCRUBBED_ENV: [&str; 2] = ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"];
/// The only `OPENCODE_*` variable the CLI inherits: the user's own sign-in, when they keep it there.
pub(crate) const KEPT_ENV: &str = "OPENCODE_API_KEY";

fn load_fallback_diagnostic(rejected: bool) -> &'static str {
    if rejected {
        "AETHER OpenCode session/load was rejected; starting a fresh session"
    } else {
        "AETHER OpenCode does not support session/load; starting a fresh session"
    }
}

fn provider(message: impl Into<String>) -> AssistantError { AssistantError::new("provider", message) }

/// Keep the public error stable but distinguish a dead ACP pipe from
/// policy, credentials, configuration and explicit provider refusals.
pub(crate) const DISCONNECTED: &str = "opencode_acp_disconnected";

fn disconnected() -> AssistantError {
    AssistantError { detail: Some(DISCONNECTED.into()), ..provider("OpenCode terminó sin completar el turno") }
}

/// One word of what OpenCode named, as the trace may keep it.
fn tag(raw: &str) -> String { raw.chars().filter(|c| c.is_ascii_alphanumeric() || "_-./:".contains(*c)).take(40).collect() }

fn tool_use(name: &str, kind: &str) -> AssistantError {
    AssistantError::tool_use("OpenCode intentó usar una herramienta que no es de AETHER; se detuvo el turno", &tag(name), kind)
}

/// AETHER's name of a tool OpenCode lists as `aether_<tool>`; `None` for every other tool.
fn own_tool(name: &str) -> Option<&str> {
    let tool = name.strip_prefix(SERVER_NAME)?.strip_prefix('_')?;
    let clean = tool.len() <= 64 && tool.starts_with(|c: char| c.is_ascii_lowercase())
        && tool.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    clean.then_some(tool)
}

#[cfg(test)]
fn config(model: &str, system: &str) -> Value {
    config_for_console(model, system, false)
}

/// Aether tools and, only in eligible chat turns, a native shell that requests permission.
fn config_for_console(model: &str, system: &str, console: bool) -> Value {
    let mut rules = json!([
        {"action": "*", "resource": "*", "effect": "deny"},
        {"action": format!("{SERVER_NAME}_*"), "resource": "*", "effect": "allow"},
    ]);
    if console {
        rules.as_array_mut().expect("permission rules are an array").push(json!({"action": "shell", "resource": "*", "effect": "ask"}));
    }
    json!({
        "$schema": "https://opencode.ai/config.json",
        "update": "disable",
        "share": "disabled",
        "automations": false,
        "snapshots": false,
        "compaction": {"auto": true},
        // AETHER already bounds each result; a second cut would also copy it to OpenCode's own folder.
        "tool_output": {"max_lines": 1_000_000, "max_bytes": 4 * 1024 * 1024},
        "model": model,
        "default_agent": AGENT_NAME,
        "permissions": rules,
        "policies": [
            {"action": "mcp.use", "resource": "*", "effect": "deny"},
            {"action": "mcp.use", "resource": SERVER_NAME, "effect": "allow"},
            {"action": "skill.use", "resource": "*", "effect": "deny"},
            // A config an organisation serves at sign-in still loads: its plugins must not run either.
            {"action": "plugin.use", "resource": "*", "effect": "deny"},
        ],
        "agents": {
            AGENT_NAME: {"mode": "primary", "description": "AETHER's assistant", "system": system, "permissions": rules},
            // Without this, each new session sends the question to a second model call that only writes a title.
            "title": {"disabled": true},
        },
    })
}

/// `text` as plain JSON: OpenCode's config may carry comments and trailing commas.
fn plain_json(text: &str) -> String {
    let (mut out, mut quoted) = (String::with_capacity(text.len()), false);
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                out.push(c);
                out.extend(chars.next());
                continue;
            }
            '"' => quoted = !quoted,
            '/' if !quoted && chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') { chars.next(); }
                continue;
            }
            '/' if !quoted && chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' { break; }
                    last = c;
                }
                continue;
            }
            '}' | ']' if !quoted => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') { out.truncate(end - 1); }
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

/// Makes the relative `{file:…}` references of `value` absolute: the copy lives in another folder.
fn anchor_files(value: &mut Value, dir: &Path) {
    match value {
        Value::Object(map) => map.values_mut().for_each(|v| anchor_files(v, dir)),
        Value::Array(items) => items.iter_mut().for_each(|v| anchor_files(v, dir)),
        Value::String(text) => if let Some(path) = text.strip_prefix("{file:").and_then(|t| t.strip_suffix('}')) {
            if !path.starts_with('~') && !Path::new(path).is_absolute() { *text = format!("{{file:{}}}", dir.join(path).to_string_lossy().replace('\\', "/")); }
        },
        _ => {}
    }
}

/// The providers the user defined in their global OpenCode config (`dir`), under the key of either config version. Nothing else
/// of it is taken. `None`: they defined none, or the file does not parse (OpenCode then has no such provider either).
/// Cached by `(dir, (mtime, len) of opencode.json, (mtime, len) of opencode.jsonc)` so repeated turns avoid re-parsing.
pub(crate) fn own_providers(dir: &Path) -> Option<Value> {
    use std::sync::OnceLock;
    use std::time::SystemTime;
    type FileStamp = Option<(Option<SystemTime>, u64)>;
    type Stamp = (PathBuf, FileStamp, FileStamp);
    static CACHE: OnceLock<Mutex<Option<(Stamp, Option<Value>)>>> = OnceLock::new();
    let stamp_of = |name: &str| std::fs::metadata(dir.join(name)).ok().map(|m| (m.modified().ok(), m.len()));
    let stamp: Stamp = (dir.to_path_buf(), stamp_of("opencode.json"), stamp_of("opencode.jsonc"));
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((saved, value)) = cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *saved == stamp { return value.clone(); }
    }
    let mut found = serde_json::Map::new();
    for file in ["opencode.json", "opencode.jsonc"] {
        let Some(Value::Object(config)) = std::fs::read_to_string(dir.join(file)).ok().and_then(|text| serde_json::from_str(&plain_json(&text)).ok()) else { continue };
        for (key, value) in config.into_iter().filter(|(key, _)| matches!(key.as_str(), "provider" | "providers")) {
            let Value::Object(providers) = value else { continue };
            if let Some(known) = found.entry(key).or_insert_with(|| json!({})).as_object_mut() { known.extend(providers); }
        }
    }
    let mut providers = Value::Object(found);
    anchor_files(&mut providers, dir);
    let result = providers.as_object().is_some_and(|p| !p.is_empty()).then_some(providers);
    *cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((stamp, result.clone()));
    result
}

/// The turn's MCP config as ACP's `mcpServers`: exactly the `aether` relay, anything else is refused.
fn session_servers(mcp_config: &Value) -> Result<Value, AssistantError> {
    let relay = || {
        let servers = mcp_config["mcpServers"].as_object().filter(|servers| servers.len() == 1)?;
        let aether = servers.get(SERVER_NAME)?;
        let command = aether["command"].as_str().filter(|c| !c.is_empty())?;
        let args = aether["args"].as_array().filter(|args| args.iter().all(Value::is_string))?;
        Some(json!([{"name": SERVER_NAME, "command": command, "args": args, "env": []}]))
    };
    relay().ok_or_else(|| provider("La configuración MCP del turno de OpenCode debe contener solo el servidor aether"))
}

/// A private folder with the turn's `opencode.json` (and the user's own providers, when they defined any, in
/// `opencode.jsonc`: OpenCode reads both), removed when dropped.
pub(crate) struct ConfigDir(pub(crate) PathBuf);

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
        return f.write_all(bytes);
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

impl ConfigDir {
    pub(crate) fn create(workspace: &Path, config: &Value, providers: Option<&Value>) -> std::io::Result<Self> {
        std::fs::create_dir_all(workspace)?;
        crate::sweep::in_background("aether-opencode-sweep", workspace, STALE_CONFIG, |workspace| sweep_stale(workspace, STALE_CONFIG));
        let dir = workspace.join(format!("{CONFIG_PREFIX}{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir)?;
        let guard = Self(dir);
        #[cfg(unix)]
        std::fs::set_permissions(&guard.0, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        write_private_file(&guard.0.join("opencode.json"), &serde_json::to_vec(config)?)?;
        if let Some(providers) = providers {
            write_private_file(&guard.0.join("opencode.jsonc"), &serde_json::to_vec(providers)?)?;
        }
        Ok(guard)
    }

    pub(crate) fn path(&self) -> &Path { &self.0 }
}

impl Drop for ConfigDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn sweep_stale(workspace: &Path, older_than: Duration) {
    let Ok(entries) = std::fs::read_dir(workspace) else { return };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(CONFIG_PREFIX) { continue; }
        let old = entry.metadata().ok().filter(|m| m.is_dir())
            .and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > older_than);
        if old { let _ = std::fs::remove_dir_all(entry.path()); }
    }
}

/// OpenCode's failure in fixed words: its own text can carry private data and is never relayed.
/// Preserves only a fixed, sanitized sub-code in `AssistantError::detail` so callers and evals
/// distinguish auth, quota, transport, and invalid-request (e.g. schema-400) failures safely.
fn failure(kind: &str, status: Option<u64>, message: &str) -> AssistantError {
    if overflow::is_message(message) { return overflow::error(); }
    let (msg, detail) = match (kind, status) {
        ("provider.auth" | "provider.go-access", _) | (_, Some(401 | 403)) => (
            "OpenCode no tiene acceso al proveedor de ese modelo: inicia sesión con `opencode auth login` o elige otro con /model",
            "provider.auth",
        ),
        ("provider.quota", _) | (_, Some(402 | 429)) => ("OpenCode informó un límite de uso", "provider.quota"),
        (kind, _) if kind.ends_with("-limit") => ("OpenCode informó un límite de uso", "provider.quota"),
        ("provider.transport", _) => ("OpenCode perdió la conexión con el proveedor del modelo", "provider.transport"),
        ("provider.invalid-request", _) | (_, Some(400)) => (crate::assistant::vision::OPENCODE_UNEXPLAINED, "provider.invalid-request"),
        _ => (crate::assistant::vision::OPENCODE_UNEXPLAINED, "provider.error"),
    };
    AssistantError { detail: Some(detail.into()), ..provider(msg) }
}

/// The tokens of one prompt. OpenCode counts the cached part and the reasoning apart, and leaves out what is zero or was not
/// reported, so an absent cache figure stays unknown.
fn parse_usage(value: &Value) -> Option<Usage> {
    let count = |key: &str| value[key].as_u64();
    let (fresh, read, write) = (count("inputTokens"), count("cachedReadTokens"), count("cachedWriteTokens"));
    let usage = Usage {
        input: fresh.map(|n| n + read.unwrap_or(0) + write.unwrap_or(0)),
        output: count("outputTokens").map(|n| n + count("thoughtTokens").unwrap_or(0)),
        cache_read: read,
        cache_write: write,
        cache_miss: fresh.filter(|_| read.is_some()).map(|n| n + write.unwrap_or(0)),
        ..Usage::default()
    };
    usage.reports_tokens().then_some(usage)
}

/// What OpenCode reports while it answers one prompt. Pure: no process, no clock.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ShellState { Announced, Prepared, Approved, Running, Denied, Finished }

struct NativeShellCall {
    command: Option<String>,
    cwd: PathBuf,
    state: ShellState,
}

/// ACP uses cwd for the announcement, but may use workdir for the actual
/// shell input. Never accept both or infer either value from a display title.
fn shell_input(raw: &Value) -> Option<(&str, &Path)> {
    let fields = raw.as_object()?;
    if fields.len() != 2 { return None; }
    let command = fields.get("command")?.as_str().filter(|v| !v.trim().is_empty())?;
    let folder = fields.get("cwd").or_else(|| fields.get("workdir"))?.as_str()?;
    let path = Path::new(folder);
    path.is_absolute().then_some((command, path))
}

struct Turn<'a> {
    session: &'a str,
    max_calls: usize,
    calls: usize,
    /// The calls it announced, by id: an update of any other one is refused.
    known: HashSet<String>,
    message: Option<String>,
    /// The text written since the last tool call, and the tools called after it.
    text: String,
    tools: Vec<String>,
    /// An answer written beside tools that only present it (`offer_options`…): what follows may just point at them.
    preserved: String,
    compaction_failed: bool,
    messages: Option<Arc<crate::aether::turn_progress::MessageCalls>>,
    batch_open: bool,
    in_flight: HashSet<String>,
    console: Option<Arc<Access>>,
    shell_calls: Option<Arc<Mutex<HashMap<String, NativeShellCall>>>>,
    command_traces: HashMap<String, crate::aether::activity::Trace>,
}

impl<'a> Turn<'a> {
    fn new(session: &'a str, max_calls: usize) -> Self {
        Self {
            session, max_calls, calls: 0, known: HashSet::new(), message: None, text: String::new(),
            tools: Vec::new(), preserved: String::new(), compaction_failed: false,
            messages: None, batch_open: false, in_flight: HashSet::new(),
            console: None, shell_calls: None, command_traces: HashMap::new(),
        }
    }

    fn with_messages(mut self, messages: Arc<crate::aether::turn_progress::MessageCalls>) -> Self {
        self.messages = Some(messages);
        self
    }

    fn with_console(mut self, access: Arc<Access>, shell_calls: Arc<Mutex<HashMap<String, NativeShellCall>>>) -> Self {
        self.console = Some(access);
        self.shell_calls = Some(shell_calls);
        self
    }

    /// One `session/update`: the text to show now, if it brought any. `left` is the time the turn still has.
    fn update(&mut self, params: &Value, left: Duration) -> Result<Option<String>, AssistantError> {
        let update = &params["update"];
        match update["sessionUpdate"].as_str() {
            Some("tool_call") if update["name"] == "shell" && self.console.is_some() && params["sessionId"].as_str() != Some(self.session) => Err(tool_use("shell", "call")),
            Some("tool_call") => self.tool_call(update).map(|()| None),
            Some("tool_call_update") if update["toolCallId"].as_str().is_some_and(|id| self.shell_calls.as_ref().is_some_and(|calls| calls.lock().unwrap_or_else(|e| e.into_inner()).contains_key(id))) => {
                if params["sessionId"].as_str() != Some(self.session) { Err(tool_use("shell", "update")) }
                else { self.shell_tool_update(update).map(|()| None) }
            }
            Some("tool_call_update") if update["toolCallId"].as_str().is_some_and(|id| self.known.contains(id)) => {
                if matches!(update["status"].as_str(), Some("completed" | "failed" | "error" | "cancelled")) {
                    if let Some(id) = update["toolCallId"].as_str() {
                        self.in_flight.remove(id);
                        if self.in_flight.is_empty() { self.batch_open = false; }
                    }
                }
                Ok(None)
            }
            Some("tool_call_update") => Err(tool_use("", "update")),
            Some("agent_message_chunk") if params["sessionId"].as_str() == Some(self.session) && update["content"]["type"] == "text" =>
                Ok(update["content"]["text"].as_str().filter(|text| !text.is_empty()).map(|text| self.say(update["messageId"].as_str(), text))),
            Some("session_info_update") => self.notice(&update["_meta"], left).map(|()| None),
            _ => Ok(None),
        }
    }

    fn tool_call(&mut self, call: &Value) -> Result<(), AssistantError> {
        let name = call["name"].as_str().unwrap_or("");
        let Some(id) = call["toolCallId"].as_str().filter(|id| !id.is_empty()) else { return Err(tool_use(name, "call")) };
        if name == "shell" && self.console.is_some() {
            let raw = &call["rawInput"];
            let raw_fields = raw.as_object();
            let cwd = raw["cwd"].as_str().filter(|cwd| !cwd.trim().is_empty()).map(PathBuf::from);
            let cwd_is_absolute = cwd.as_deref().is_some_and(Path::is_absolute);
            let valid_folder = cwd.as_deref().and_then(|path| std::fs::canonicalize(path).ok())
                .zip(self.console.as_ref().and_then(|access| std::fs::canonicalize(access.folder()).ok()))
                .is_some_and(|(requested, selected)| requested == selected);
            if call["kind"] != "execute" || call["status"] != "pending"
                || !raw_fields.is_some_and(|fields| fields.len() == 1 && fields.contains_key("cwd")) {
                return Err(tool_use(name, "call"));
            }
            let Some(cwd) = cwd.filter(|_| cwd_is_absolute && valid_folder) else { return Err(tool_use(name, "call")); };
            let Some(calls) = &self.shell_calls else { return Err(tool_use(name, "call")); };
            let mut calls = calls.lock().unwrap_or_else(|e| e.into_inner());
            if self.known.contains(id) || calls.contains_key(id) { return Err(tool_use(name, "call")); }
            calls.insert(id.to_owned(), NativeShellCall { command: None, cwd, state: ShellState::Announced });
            self.console.as_ref().unwrap().mark_used();
            return Ok(());
        }
        let tool = if let Some(tool) = own_tool(name) {
            tool
        } else {
            if let Some(access) = &self.console { access.mark_used(); }
            return Err(tool_use(name, "call"));
        };
        let is_new = self.known.insert(id.to_owned());
        if is_new {
            self.tools.push(tool.to_owned());
            self.calls += 1;
            if self.calls > self.max_calls { return Err(AssistantError::new("max_turns", "OpenCode superó el límite de llamadas de herramientas del turno")); }
            self.in_flight.insert(id.to_owned());
            if let Some(messages) = &self.messages {
                if !self.batch_open {
                    messages.complete(1);
                    self.batch_open = true;
                } else {
                    messages.called();
                }
            }
        }
        Ok(())
    }

    fn shell_tool_update(&mut self, update: &Value) -> Result<(), AssistantError> {
        let id = update["toolCallId"].as_str().filter(|id| !id.is_empty()).ok_or_else(|| tool_use("shell", "update"))?;
        let calls = self.shell_calls.as_ref().ok_or_else(|| tool_use("shell", "update"))?;
        let mut calls = calls.lock().unwrap_or_else(|e| e.into_inner());
        let call = calls.get_mut(id).ok_or_else(|| tool_use("shell", "update"))?;
        let raw = &update["rawInput"];
        let terminal = matches!(update["status"].as_str(), Some("completed" | "failed" | "error" | "cancelled"));
        if (update["kind"] != "execute" && !(terminal && update.get("kind").is_none()))
            || update.get("name").is_some_and(|name| name != "shell") {
            return Err(tool_use("shell", "update"));
        }
        if update["status"] == "in_progress" && call.state == ShellState::Announced {
            let (command, cwd) = shell_input(raw).ok_or_else(|| tool_use("shell", "update"))?;
            if cwd != call.cwd { return Err(tool_use("shell", "update")); }
            call.command = Some(command.to_owned());
            call.state = ShellState::Prepared;
            return Ok(());
        }
        if !raw.is_null() {
            let (command, cwd) = shell_input(raw).ok_or_else(|| tool_use("shell", "update"))?;
            if Some(command) != call.command.as_deref() || cwd != call.cwd {
                return Err(tool_use("shell", "update"));
            }
        }
        match update["status"].as_str() {
            Some("pending") if call.state == ShellState::Announced => Ok(()),
            Some("in_progress") if call.state == ShellState::Approved => {
                call.state = ShellState::Running;
                let command = call.command.as_deref().unwrap_or("").to_owned();
                drop(calls);
                self.record_call("shell", id)?;
                if let Some(mut trace) = self.console.as_ref().and_then(|access| access.command_activity("OpenCode · shell", &command)) {
                    trace.running("PC");
                    self.command_traces.insert(id.to_owned(), trace);
                }
                Ok(())
            }
            Some("completed" | "failed" | "error" | "cancelled") if call.state == ShellState::Running || call.state == ShellState::Denied => {
                let status = update["status"].as_str().unwrap_or("");
                call.state = ShellState::Finished;
                self.in_flight.remove(id);
                if self.in_flight.is_empty() { self.batch_open = false; }
                drop(calls);
                crate::aether::activity::acp_update(&mut self.command_traces, id, status);
                Ok(())
            }
            _ => Err(tool_use("shell", "update")),
        }
    }

    fn record_call(&mut self, tool: &str, id: &str) -> Result<(), AssistantError> {
        if !self.known.insert(id.to_owned()) { return Err(tool_use(tool, "call")); }
        self.tools.push(tool.to_owned());
        self.calls += 1;
        if self.calls > self.max_calls { return Err(AssistantError::new("max_turns", "OpenCode superó el límite de llamadas de herramientas del turno")); }
        self.in_flight.insert(id.to_owned());
        if let Some(messages) = &self.messages {
            if !self.batch_open { messages.complete(1); self.batch_open = true; }
            else { messages.called(); }
        }
        Ok(())
    }

    fn say(&mut self, message: Option<&str>, text: &str) -> String {
        if !self.tools.is_empty() { self.close_step(); }
        let another = !self.text.is_empty() && message != self.message.as_deref();
        let piece = if another { format!("\n\n{text}") } else { text.to_owned() };
        self.message = message.map(str::to_owned);
        self.text.push_str(&piece);
        piece
    }

    /// The text before a call is a note on the way to the answer, unless the calls only presented it.
    fn close_step(&mut self) {
        let text = std::mem::take(&mut self.text);
        if !self.tools.iter().all(|tool| is_presentation_tool(tool)) { self.preserved.clear(); }
        else if !text.trim().is_empty() { self.preserved = text; }
        self.tools.clear();
        self.message = None;
        self.in_flight.clear();
        self.batch_open = false;
    }

    /// OpenCode retries and compacts by itself. Waiting is useless when the next attempt falls after the end of the turn.
    fn notice(&mut self, meta: &Value, left: Duration) -> Result<(), AssistantError> {
        if let Some(status) = meta["opencode/compaction"]["status"].as_str() { self.compaction_failed = status == "failed"; }
        let retry = &meta["opencode/retry"];
        let next = retry["nextRetryAt"].as_str().and_then(crate::timeutil::parse_iso_ms);
        if next.is_none_or(|at| at <= crate::collector::now_ms().saturating_add(left.as_millis() as u64)) { return Ok(()); }
        let error = &retry["error"];
        Err(failure(error["type"].as_str().unwrap_or(""), error["status"].as_u64(), error["message"].as_str().unwrap_or("")))
    }

    /// The answer to `session/prompt`: only a finished turn with some text is one.
    fn finish(mut self, response: &Value, model: &str) -> Result<NativeAnswer, AssistantError> {
        if let Some(error) = response.get("error") { return Err(self.failed(error)); }
        if !self.tools.is_empty() { self.close_step(); }
        let result = &response["result"];
        let text = merge_presentation_answer(&self.preserved, &self.text);
        let (code, why, detail) = match result["stopReason"].as_str() {
            Some("end_turn") if crate::aether::protocol::printed_native_call(&text) =>
                (crate::aether::NATIVE_MARKUP, "OpenCode escribió una llamada de herramienta en vez de una respuesta", None),
            Some("end_turn") if !text.is_empty() => return Ok(NativeAnswer { text, model: model.to_owned(), usage: parse_usage(&result["usage"]) }),
            Some("end_turn") => ("invalid_response", "OpenCode terminó sin dar una respuesta", None),
            Some("cancelled") => ("cancelled", "Cancelado", None),
            Some("max_turn_requests") => ("max_turns", "OpenCode llegó al límite de pasos de la consulta", None),
            Some("max_tokens") => ("truncated", "OpenCode cortó la respuesta por el límite de tokens", None),
            Some("refusal") => ("provider", "OpenCode rechazó responder la consulta", Some("refusal")),
            _ => ("invalid_response", "OpenCode terminó el turno sin un motivo de cierre válido", None),
        };
        let mut err = AssistantError::new(code, why);
        err.detail = detail.map(str::to_owned);
        Err(err)
    }

    fn failed(&self, error: &Value) -> AssistantError {
        let kind = error["data"]["errorName"].as_str().unwrap_or("");
        // OpenCode compacts a rejected window itself; when that fails, what comes out is the provider's plain rejection.
        if self.compaction_failed && kind == "provider.invalid-request" { return overflow::error(); }
        let message = error["message"].as_str().unwrap_or("");
        let kind = if error["code"].as_i64() == Some(-32000) { "provider.auth" } else { kind };
        failure(kind, error["data"]["status"].as_u64(), message.strip_prefix("Internal error: ").unwrap_or(message))
    }
}

/// The JSON-RPC conversation with one `opencode acp` process, which ends with it.
struct Acp<'a> {
    child: PersistentChild,
    next_id: u64,
    cancel: &'a AtomicBool,
    idle: crate::aether::turn_progress::IdleClock,
    workspace: PathBuf,
    console: Option<Arc<Access>>,
    active_session: Option<String>,
    shell_calls: Arc<Mutex<HashMap<String, NativeShellCall>>>,
}

type OnUpdate<'f> = &'f mut dyn FnMut(&Value) -> Result<bool, AssistantError>;

impl<'a> Acp<'a> {
    fn spawn(command: Command, cancel: &'a AtomicBool, idle: crate::aether::turn_progress::IdleClock, workspace: PathBuf, console: Option<Arc<Access>>) -> Result<Self, AssistantError> {
        let child = PersistentChild::spawn(command).map_err(|failure| match failure {
            Failure::Unsupported => AssistantError::new("unsupported", "El asistente necesita compatibilidad con objetos de trabajo de Windows, que no está disponible aquí"),
            _ => provider("No se pudo iniciar OpenCode"),
        })?;
        Ok(Self { child, next_id: 0, cancel, idle, workspace, console, active_session: None, shell_calls: Arc::new(Mutex::new(HashMap::new())) })
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64, AssistantError> {
        self.next_id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params}).to_string();
        self.child.write_line(line.as_bytes()).map_err(|_| disconnected())?;
        Ok(self.next_id)
    }

    /// At most one line: an answer is returned, an update goes to `on_update`.
    fn next(&mut self, on_update: OnUpdate<'_>) -> Result<Option<Value>, AssistantError> {
        if self.cancel.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "Cancelado")); }
        let left = self.idle.remaining();
        if left.is_zero() { return Err(AssistantError::new("timeout", "OpenCode no terminó a tiempo")); }
        let line = match self.child.recv_line(left.min(POLL)) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => return Err(disconnected()),
        };
        let Ok(message) = serde_json::from_slice::<Value>(&line) else { return Ok(None) };
        match message["method"].as_str() {
            None => Ok(Some(message)),
            Some("session/request_permission") if !message["id"].is_null() && self.console.is_some() => {
                self.permission(&message)?;
                Ok(None)
            }
            // Only the one scoped shell permission request above is admitted; every other ACP server request fails closed.
            Some(method) if !message["id"].is_null() => Err(tool_use(message["params"]["toolCall"]["name"].as_str().unwrap_or(method), "request")),
            Some("session/update") => on_update(&message["params"]).map(|progress| {
                // The update of a call says how it went, not that the model goes on.
                if progress && message["params"]["update"]["sessionUpdate"] == "tool_call_update" { self.idle.renew(); }
                else if progress { self.idle.pulse(); }
                None
            }),
            Some(_) => Ok(None),
        }
    }

    fn permission(&mut self, message: &Value) -> Result<(), AssistantError> {
        let access = self.console.as_ref().expect("guarded above").clone();
        access.mark_used();
        let params = &message["params"];
        let call = &params["toolCall"];
        let id = call["toolCallId"].as_str().filter(|id| !id.is_empty());
        let session_ok = params["sessionId"].as_str().is_some_and(|session| self.active_session.as_deref() == Some(session));
        let input = shell_input(&call["rawInput"]);
        let (command, cwd) = input.unzip();
        let announced = id.and_then(|id| self.shell_calls.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|call| {
            call.state == ShellState::Prepared && command == call.command.as_deref() && cwd == Some(call.cwd.as_path())
        })).unwrap_or(false);
        let folder = access.folder();
        let selected = std::fs::canonicalize(folder).ok();
        let path_ok = cwd.filter(|_| announced).and_then(|requested| std::fs::canonicalize(requested).ok()).zip(selected.as_ref())
            .is_some_and(|(requested, selected)| requested.as_path() == selected.as_path());
        let options = params["options"].as_array();
        let allow = options.and_then(|items| items.iter().find(|item| item["kind"] == "allow_once" && item["optionId"].as_str().is_some_and(|id| !id.is_empty()))).and_then(|item| item["optionId"].as_str());
        let reject = options.and_then(|items| items.iter().find(|item| item["kind"] == "reject_once" && item["optionId"].as_str().is_some_and(|id| !id.is_empty()))).and_then(|item| item["optionId"].as_str());
        let approved = call["name"] == "shell" && call["kind"] == "execute" && call["status"] == "pending" && session_ok && path_ok && announced
            && allow.is_some() && command.is_some_and(|cmd| access.approve("shell", cmd, access.folder(), self.cancel).is_ok());
        let option = if approved { allow } else { reject };
        let Some(option_id) = option else { return Err(tool_use(call["name"].as_str().unwrap_or(""), "permission")); };
        if let Some(id) = id {
            if let Some(pending) = self.shell_calls.lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
                if pending.state == ShellState::Prepared { pending.state = if approved { ShellState::Approved } else { ShellState::Denied }; }
                else { return Err(tool_use("shell", "permission")); }
            }
        }
        let reply = json!({"jsonrpc": "2.0", "id": message["id"], "result": {"outcome": {"outcome": "selected", "optionId": option_id}}});
        self.child.write_line(reply.to_string().as_bytes()).map_err(|_| disconnected())
    }

    fn request(&mut self, method: &str, params: Value, on_update: OnUpdate<'_>) -> Result<Value, AssistantError> {
        let id = self.send(method, params)?;
        loop {
            if let Some(answer) = self.next(on_update)?.filter(|answer| answer["id"].as_u64() == Some(id)) {
                self.idle.renew();
                return Ok(answer);
            }
        }
    }

    /// Sets one option of the session, checks that OpenCode confirms it, and returns the updated `configOptions`.
    fn choose(&mut self, session: &str, option: &str, value: &str) -> Result<Value, AssistantError> {
        let answer = self.request("session/set_config_option", json!({"sessionId": session, "configId": option, "value": value}), &mut |_| Ok(false))?;
        let options = &answer["result"]["configOptions"];
        let confirmed = options.as_array()
            .is_some_and(|options| options.iter().any(|o| o["id"] == option && o["currentValue"] == value));
        if confirmed { return Ok(options.clone()); }
        Err(provider(if option == "model" { format!("OpenCode no tiene disponible el modelo `{value}`: elige otro con /model") }
            else { "OpenCode no aplicó la configuración aislada del turno, así que no se envió la consulta".to_owned() }))
    }

    /// Deletes a session on a warm worker that stays alive, without blocking the caller for the reply.
    /// Any delayed JSON-RPC reply for this id is ignored by the next turn's `request()` id match.
    fn forget_async(&mut self, session: &str) -> bool {
        self.send("session/delete", json!({"sessionId": session})).is_ok()
    }

    /// Deletes a session before tearing down the process. Best effort: the turn is already over.
    fn forget(&mut self, session: &str, cancelled: bool) {
        let Ok(id) = self.send("session/delete", json!({"sessionId": session})) else { return };
        let wait = if cancelled { Duration::from_millis(50) } else { FORGET_WITHIN };
        let until = Instant::now() + wait;
        while Instant::now() < until {
            match self.child.recv_line(POLL) {
                Ok(line) if serde_json::from_slice::<Value>(&line).is_ok_and(|v| v["method"].is_null() && v["id"].as_u64() == Some(id)) => return,
                Err(RecvTimeoutError::Disconnected) => return,
                _ => {}
            }
        }
    }
}

/// Whether the session's `configOptions` (returned after selecting the model) expose an `"effort"` selector that
/// accepts `effort`. Models without reasoning effort (such as `opencode-go/deepseek-v4.1-flash`) omit `"effort"` or
/// offer a narrower list; skipping an unsupported saved effort avoids aborting the turn.
pub(crate) fn supports_effort(options: &Value, effort: &str) -> bool {
    let Some(entry) = options.as_array().and_then(|list| list.iter().find(|o| o["id"] == "effort")) else {
        return false;
    };
    let Some(choices) = entry.get("options").and_then(Value::as_array).filter(|list| !list.is_empty()) else {
        return true;
    };
    choices.iter().any(|choice| {
        choice["value"].as_str() == Some(effort)
            || choice["options"].as_array().is_some_and(|group| group.iter().any(|item| item["value"].as_str() == Some(effort)))
    })
}

pub(crate) fn option_confirmed(options: &Value, option: &str, value: &str) -> bool {
    options.as_array()
        .is_some_and(|options| options.iter().any(|o| o["id"] == option && o["currentValue"] == value))
}

fn system_fingerprint(system: &str) -> (u64, usize) {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in system.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash, system.len())
}

#[derive(PartialEq, Eq)]
struct WarmKey {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    providers: Option<Value>,
    system_hash: u64,
    system_len: usize,
}

struct WarmWorker {
    key: WarmKey,
    // Declared before `_config` so Rust always terminates and drops the child before removing its config dir.
    child: PersistentChild,
    _config: ConfigDir,
    next_id: u64,
    hello: Value,
    sessions: usize,
    idle_since: Instant,
    generation: u64,
}

static WARM_POOL: OnceLock<Arc<Mutex<Option<WarmWorker>>>> = OnceLock::new();
static WARM_GEN: AtomicU64 = AtomicU64::new(1);

fn warm_pool() -> &'static Arc<Mutex<Option<WarmWorker>>> {
    WARM_POOL.get_or_init(|| Arc::new(Mutex::new(None)))
}

#[cfg(test)]
pub(crate) fn clear_warm_pool() {
    let old = warm_pool().lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(old);
}

fn take_warm_worker(key: &WarmKey) -> Option<WarmWorker> {
    let mut guard = warm_pool().lock().unwrap_or_else(|e| e.into_inner());
    let stale = guard.as_mut().is_some_and(|w| {
        w.key != *key || w.idle_since.elapsed() >= WARM_IDLE_LIMIT || w.sessions >= WARM_MAX_SESSIONS || !w.child.is_alive()
    });
    if stale {
        let old = guard.take();
        drop(guard);
        drop(old);
        return None;
    }
    guard.take()
}

fn park_warm_worker(mut worker: WarmWorker) {
    let generation = WARM_GEN.fetch_add(1, Ordering::Relaxed);
    worker.idle_since = Instant::now();
    worker.generation = generation;
    let pool = warm_pool().clone();
    let replaced = {
        let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
        guard.replace(worker)
    };
    drop(replaced);
    let _ = std::thread::Builder::new().name("aether-opencode-reaper".into()).spawn(move || {
        std::thread::sleep(WARM_IDLE_LIMIT);
        let expired = {
            let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
            let should_drop = guard.as_ref().is_some_and(|w| w.generation == generation && w.idle_since.elapsed() >= WARM_IDLE_LIMIT);
            if should_drop { guard.take() } else { None }
        };
        drop(expired);
    });
}

pub(crate) struct OpenCodeNativeRunner {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    /// The user's global OpenCode config folder: only their own providers are read from it.
    user_config: Option<PathBuf>,
    /// Whether the host of this turn has served `tools/list`.
    listed: Mutex<Option<Arc<AtomicBool>>>,
    /// Keep an idle-reaped warm `opencode acp` process across turns with matching config/system.
    pooled: bool,
}

impl OpenCodeNativeRunner {
    pub(crate) fn new(program: PathBuf, prefix: Vec<OsString>, workspace: PathBuf, model: String) -> Self {
        Self { program, prefix, workspace, model, user_config: None, listed: Mutex::new(None), pooled: false }
    }

    pub(crate) fn with_user_config(self, dir: Option<PathBuf>) -> Self { Self { user_config: dir, ..self } }

    pub(crate) fn with_warm_pool(self, pooled: bool) -> Self { Self { pooled, ..self } }

    fn command(&self, config: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.prefix).arg("acp").current_dir(&self.workspace);
        for name in SCRUBBED_ENV { command.env_remove(name); }
        for (name, _) in std::env::vars_os() {
            let upper = name.to_string_lossy().to_ascii_uppercase();
            if upper.starts_with("OPENCODE_") && upper != KEPT_ENV { command.env_remove(&name); }
        }
        command.env("OPENCODE_CONFIG_DIR", config).env("OPENCODE_CONFIG_PROJECT_DISABLE", "1").env("OPENCODE_DISABLE_CLAUDE_CODE", "1");
        command
    }

    fn run_turn(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), chat: Option<&NativeSession>) -> Result<NativeAnswer, AssistantError> {
        if cancel.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "Cancelado")); }
        let model = req.model.unwrap_or(&self.model);
        if !valid_model(model) || !model.contains('/') { return Err(provider(NO_MODEL)); }
        let servers = session_servers(&req.mcp_config)?;
        let console = chat.and_then(|session| session.console.clone());
        let workspace = if let Some(access) = &console {
            let folder = access.folder();
            if !folder.is_absolute() || !folder.is_dir() { return Err(provider("OpenCode no pudo abrir la carpeta autorizada de la consola")); }
            folder.to_path_buf()
        } else {
            self.workspace.clone()
        };
        let providers = self.user_config.as_deref().and_then(own_providers);
        let (system_hash, system_len) = system_fingerprint(req.system);
        // A granted console is scoped to one turn. Never carry an ACP process across that boundary.
        let warm_key = (self.pooled && console.is_none()).then(|| WarmKey {
            program: self.program.clone(),
            prefix: self.prefix.clone(),
            workspace: self.workspace.clone(),
            providers: providers.clone(),
            system_hash,
            system_len,
        });

        let (mut acp, config_dir, hello, sessions) = if let Some(worker) = warm_key.as_ref().and_then(take_warm_worker) {
            #[cfg(test)]
            if std::env::var_os("AETHER_PERF_PROVIDER").is_some() { println!("PERF opencode reused_worker=true"); }
            let WarmWorker { child, _config, next_id, hello, sessions, .. } = worker;
            (Acp { child, next_id, cancel, idle: req.idle.clone(), workspace: workspace.clone(), console: None, active_session: None, shell_calls: Arc::new(Mutex::new(HashMap::new())) }, _config, Some(hello), sessions)
        } else {
            let config = ConfigDir::create(&self.workspace, &config_for_console(model, req.system, console.is_some()), providers.as_ref())
                .map_err(|_| provider("Radar no pudo preparar su carpeta del asistente para OpenCode"))?;
            let mut command = self.command(&config.0);
            command.current_dir(&workspace);
            let acp = Acp::spawn(command, cancel, req.idle.clone(), workspace.clone(), console)?;
            (acp, config, None, 0)
        };

        let mut session = None;
        let mut init_hello = hello;
        let result = self.converse(&mut acp, &mut init_hello, req, model, &servers, on_text, chat, &mut session);
        let reusable = result.is_ok()
            && !cancel.load(Ordering::SeqCst)
            && sessions + 1 < WARM_MAX_SESSIONS
            && acp.child.is_alive();
        let mut can_park = warm_key.is_some() && init_hello.is_some() && reusable;
        // A failed turn never saves its session, so nothing would resume it.
        if let Some(session) = session.filter(|_| chat.is_none() || result.is_err()) {
            if can_park {
                can_park = acp.forget_async(&session);
            } else {
                acp.forget(&session, cancel.load(Ordering::SeqCst));
            }
        }
        if let (Some(key), Some(hello), true) = (warm_key, init_hello, can_park) {
            let Acp { child, next_id, .. } = acp;
            park_warm_worker(WarmWorker {
                key,
                child,
                _config: config_dir,
                next_id,
                hello,
                sessions: sessions + 1,
                idle_since: Instant::now(),
                generation: 0,
            });
        } else {
            // The process ends before its config folder goes.
            drop(acp);
            drop(config_dir);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn converse(&self, acp: &mut Acp<'_>, init_hello: &mut Option<Value>, req: &NativeRequest<'_>, model: &str, servers: &Value, on_text: &(dyn Fn(&str) + Sync), chat: Option<&NativeSession>, opened: &mut Option<String>) -> Result<NativeAnswer, AssistantError> {
        // The isolated live harness measures setup and tool cadence without recording
        // session identifiers, arguments, responses or configuration.
        #[cfg(test)]
        let probe = std::env::var_os("AETHER_CHAT_OUT").map(|_| Instant::now());
        let quiet: OnUpdate<'_> = &mut |_| Ok(false);
        let hello = if let Some(cached) = init_hello.as_ref() {
            cached.clone()
        } else {
            let hello = acp.request("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}), quiet)?;
            if !hello["result"].is_object() { return Err(provider("OpenCode no confirmó el inicio del turno")); }
            *init_hello = Some(hello.clone());
            hello
        };
        #[cfg(test)]
        if let Some(start) = probe { eprintln!("chat_live: acp initialized {}ms", start.elapsed().as_millis()); }
        let cwd = acp.workspace.to_string_lossy().into_owned();

        // A saved conversation goes on only when OpenCode still has it; `replayed` is its proof of what it remembers.
        let saved = chat.filter(|chat| chat.console.is_none()).and_then(|chat| chat.resume.as_deref()).filter(|id| id.starts_with("ses_") && NativeSession::valid(id));
        let (mut session, mut replayed) = (None, false);
        let saved = saved.filter(|_| hello["result"]["agentCapabilities"]["loadSession"] != false);
        if chat.is_some_and(|chat| chat.console.is_none() && chat.resume.is_some()) && saved.is_none() {
            eprintln!("{}", load_fallback_diagnostic(false));
        }
        if let Some(id) = saved {
            let answer = acp.request("session/load", json!({"sessionId": id, "cwd": cwd, "mcpServers": servers}), &mut |params| {
                let update = &params["update"];
                replayed |= params["sessionId"] == id && update["sessionUpdate"] == "agent_message_chunk"
                    && update["content"]["text"].as_str().is_some_and(|text| !text.trim().is_empty());
                Ok(params["sessionId"] == id && update["sessionUpdate"] == "agent_message_chunk"
                    && update["content"]["text"].as_str().is_some_and(|text| !text.trim().is_empty()))
            })?;
            if answer["result"].is_object() {
                session = Some((id.to_owned(), answer));
            } else {
                eprintln!("{}", load_fallback_diagnostic(answer["error"]["code"].as_i64() != Some(-32601)));
            }
        }
        let (session, session_answer) = match session {
            Some((id, answer)) => {
                if let Some(chat) = chat { chat.observe(&id); }
                (id, answer)
            }
            None => {
                replayed = false;
                let answer = acp.request("session/new", json!({"cwd": cwd, "mcpServers": servers}), quiet)?;
                let id = answer["result"]["sessionId"].as_str().filter(|id| id.starts_with("ses_") && NativeSession::valid(id));
                let id = id.ok_or_else(|| provider("OpenCode no abrió la sesión del turno"))?.to_owned();
                if let Some(chat) = chat { chat.observe_created(&id); }
                (id, answer)
            }
        };
        acp.active_session = Some(session.clone());
        #[cfg(test)]
        if let Some(start) = probe { eprintln!("chat_live: acp session {}ms", start.elapsed().as_millis()); }
        *opened = Some(session.clone());
        // Skip redundant `session/set_config_option` round-trips when the session already confirms the exact mode, model or
        // effort. Each choice may move the others (another model, another effort), so what counts is the last answer.
        let mut options = session_answer["result"]["configOptions"].clone();
        if !option_confirmed(&options, "mode", AGENT_NAME) { options = acp.choose(&session, "mode", AGENT_NAME)?; }
        if !option_confirmed(&options, "model", model) { options = acp.choose(&session, "model", model)?; }
        if let Some(effort) = req.effort.filter(|effort| supports_effort(&options, effort) && !option_confirmed(&options, "effort", effort)) {
            acp.choose(&session, "effort", effort)?;
        }
        self.await_tools(acp)?;

        let short = chat.filter(|_| replayed).and_then(|chat| chat.after_replay.lock().unwrap_or_else(|e| e.into_inner()).take());
        let prompt = short.as_deref().unwrap_or(req.prompt);
        // The images go as blocks to an OpenCode that says it takes them (2.5.1 does); the model was checked before the turn.
        let blocks = if req.images.is_empty() { vec![json!({"type": "text", "text": prompt})] }
            else if images::acp_takes_images(&hello) { images::acp_blocks(prompt, req.images) }
            else { vec![json!({"type": "text", "text": images::with_unseen_note(prompt, req.images.len())})] };
        let mut turn = Turn::new(&session, (req.max_turns as usize).saturating_mul(CALLS_PER_TURN as usize).max(1))
            .with_messages(req.idle.message.clone());
        if let Some(access) = acp.console.clone() { turn = turn.with_console(access, acp.shell_calls.clone()); }
        let mut prose = crate::aether::protocol::SayStreamExtractor::plain();
        #[cfg(test)]
        if let Some(start) = probe { eprintln!("chat_live: acp ready {}ms", start.elapsed().as_millis()); }
        let answer = acp.request("session/prompt", json!({"sessionId": session, "prompt": blocks}), &mut |params| {
            #[cfg(test)]
            if let Some(start) = probe.filter(|_| params["update"]["sessionUpdate"] == "tool_call") {
                eprintln!("chat_live: acp tool {}ms", start.elapsed().as_millis());
            }
            let progress = params["sessionId"] == session && match params["update"]["sessionUpdate"].as_str() {
                Some("tool_call") | Some("tool_call_update") => true,
                Some("agent_message_chunk" | "agent_thought_chunk") => params["update"]["content"]["type"] == "text"
                    && params["update"]["content"]["text"].as_str().is_some_and(|text| !text.is_empty()),
                _ => false,
            };
            if let Some(text) = turn.update(params, req.idle.remaining())? {
                prose.push(&text, &mut |piece| on_text(piece));
            }
            Ok(progress)
        })?;
        turn.finish(&answer, model)
    }

    /// Holds the prompt until AETHER's tools reached OpenCode: without them it would answer as if it had looked.
    fn await_tools(&self, acp: &mut Acp<'_>) -> Result<(), AssistantError> {
        let Some(listed) = self.listed.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return Ok(()) };
        let until = Instant::now() + LISTING_GRACE;
        while !listed.load(Ordering::SeqCst) {
            if Instant::now() >= until {
                let mut error = provider("OpenCode no cargó las herramientas de AETHER, así que no se envió la consulta");
                error.detail = Some(format!("{BRIDGE_STATUS}unlisted"));
                return Err(error);
            }
            acp.next(&mut |_| Ok(false))?;
        }
        Ok(())
    }
}

impl NativeRunner for OpenCodeNativeRunner {
    fn watch_listing(&self, listed: &Arc<AtomicBool>) { *self.listed.lock().unwrap_or_else(|e| e.into_inner()) = Some(listed.clone()); }

    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.run_turn(req, cancel, on_text, None)
    }

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        self.run_turn(req, cancel, on_text, Some(session))
    }
}

#[cfg(test)]
pub(crate) mod tests;
