//! Native MCP runner for AGY (`agy acp`) over an isolated per-turn `--gemini-dir` and restricted `radar-native` agent.
//!
//! Verified in `docs/perf/agy-native-spike.md`:
//! - `radar-native` (`tools: []`, `excludeDefaultComponents: true`, `inheritMcp: true`) removes every built-in AGY tool
//!   (`read_file`, `write_file`, `edit_file`, `run_command`, `search_web`, subagents).
//! - A per-turn `--gemini-dir` contains `config/mcp_config.json` with ONLY the `aether` stdio bridge relay
//!   (`aether-tui --mcp-bridge --pipe <label> --token <token>`) plus read-only auth links/copies from `~/.gemini`
//!   (never mutating `~/.gemini` or `~/.agents`).
//! - Every `session/request_permission` and `session/update` (`tool_call` / `tool_call_update`) is validated against a
//!   strict fail-closed allowlist: only `call_mcp_tool` targeting `ServerName == "aether"` (or `mcp_aether_<tool>`) with
//!   a valid lowercase ASCII tool name and a JSON object `Arguments` is permitted. Anything else cancels the session and
//!   fails closed with `tool_use`.
use crate::aether::native_turn::{NativeAnswer, NativeRequest, NativeRunner};
use crate::assistant::{valid_model, AssistantError};
use crate::assistant_agy::{parse_usage, provider_error, unknown_model};
use crate::opencode_process::{Failure, PersistentChild};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::{AtomicBool, Ordering}, mpsc::RecvTimeoutError},
    time::{Duration, Instant, SystemTime},
};

pub(crate) const NATIVE_AGENT_NAME: &str = "radar-native";
/// Hard cap on a single JSON-RPC line from `agy acp` (matches Claude/Codex native runners).
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// Prefix for per-turn staged `--gemini-dir` directories in the system temp dir.
const STAGED_PREFIX: &str = "aether-agy-home-";
/// Stale staged directories older than this are swept opportunistically.
const STALE_AGE: Duration = Duration::from_secs(600);
/// Call budget multiplier when ACP has no explicit turn marker (matches Codex native runner).
const CALLS_PER_TURN: usize = 3;

const NATIVE_AGENT_FILE: &str = "---
name: radar-native
description: Restricted native-MCP analyst for Agent Radar. Only the aether MCP bridge is allowed.
mainAgent: true
subagent: false
excludeDefaultComponents: true
inheritMcp: true
tools: []
---
# Radar native analyst
You are AETHER's assistant. You have no built-in file, shell, web, or subagent tools.
Call AETHER's tools exclusively through `call_mcp_tool` with `ServerName: \"aether\"` (or `mcp_aether_<tool>` if declared directly), passing a JSON object as `Arguments`.
Never attempt to call `list_resources`, `read_resource`, `manage_task`, or any non-`aether` server.
";

const SCRUBBED_ENV: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "AGY_ADC_AUTH",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
];

const AUTH_FILES: &[&str] = &[
    "oauth_creds.json",
    "google_accounts.json",
    "installation_id",
    "settings.json",
];

/// Fixed instruction prepended to the AGY native prompt so the restricted agent knows the lazy MCP server name.
const AGY_MCP_NOTE: &str = "To call any AETHER tool, invoke `call_mcp_tool` with `ServerName: \"aether\"`, `ToolName: \"<tool_name>\"`, and `Arguments: { ... }` (a JSON object).";

pub(crate) struct AgyNativeRunner {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    gemini_source: Option<PathBuf>,
}

impl AgyNativeRunner {
    pub(crate) fn new(program: PathBuf, prefix: Vec<OsString>, workspace: PathBuf, model: String) -> Self {
        Self { program, prefix, workspace, model, gemini_source: None }
    }

    #[cfg(test)]
    pub(crate) fn with_gemini_source(mut self, dir: PathBuf) -> Self {
        self.gemini_source = Some(dir);
        self
    }

    fn resolved_gemini_source(&self) -> Option<PathBuf> {
        if let Some(dir) = &self.gemini_source {
            return Some(dir.clone());
        }
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
        Some(PathBuf::from(home).join(".gemini"))
    }
}

/// Writes (or repairs) the restricted `radar-native` agent definition inside the Radar-owned workspace only.
/// Leaves `radar-summarizer.md` untouched.
pub(crate) fn ensure_native_agent_file(workspace: &Path) -> Result<(), AssistantError> {
    let dir = workspace.join(".agents").join("agents");
    let path = dir.join(format!("{NATIVE_AGENT_NAME}.md"));
    if std::fs::read_to_string(&path).is_ok_and(|c| c == NATIVE_AGENT_FILE) {
        return Ok(());
    }
    std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(&path, NATIVE_AGENT_FILE))
        .map_err(|_| AssistantError::new("provider", "Radar no pudo preparar el agente nativo de AGY en su carpeta del asistente"))
}

/// RAII per-turn `--gemini-dir` containing ONLY `config/mcp_config.json` (with the `aether` relay) and read-only
/// auth links/copies from `~/.gemini`. Dropped AFTER the child process ends so the token file is never left behind.
struct StagedGeminiDir {
    path: PathBuf,
}

impl StagedGeminiDir {
    fn create(mcp_config: &Value, gemini_source: Option<&Path>) -> Result<Self, AssistantError> {
        let base = std::env::temp_dir();
        sweep_stale_dirs(&base);
        let path = base.join(format!("{STAGED_PREFIX}{}", uuid::Uuid::new_v4()));
        let config_dir = path.join("config");
        std::fs::create_dir_all(&config_dir)
            .map_err(|_| AssistantError::new("provider", "No pude crear el directorio temporal aislado para AGY"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
            let _ = std::fs::set_permissions(&config_dir, std::fs::Permissions::from_mode(0o700));
        }
        let staged = Self { path };
        let mcp_path = config_dir.join("mcp_config.json");
        let bytes = serde_json::to_vec(mcp_config)
            .map_err(|_| AssistantError::new("provider", "No pude serializar la configuración MCP para AGY"))?;
        write_private_file(&mcp_path, &bytes)
            .map_err(|_| AssistantError::new("provider", "No pude escribir la configuración MCP temporal para AGY"))?;

        if let Some(src) = gemini_source.filter(|p| p.is_dir()) {
            let app_data = src.join("antigravity-cli");
            if app_data.is_dir() {
                let _ = link_dir_readonly(&app_data, &staged.path.join("antigravity-cli"));
            }
            for file in AUTH_FILES {
                let from = src.join(file);
                if from.is_file() {
                    let _ = std::fs::copy(&from, staged.path.join(file));
                }
            }
        }
        Ok(staged)
    }

    fn path(&self) -> &Path { &self.path }
}

impl Drop for StagedGeminiDir {
    fn drop(&mut self) {
        // Remove the junction/symlink to antigravity-cli first so remove_dir_all never traverses into ~/.gemini!
        let app_data = self.path.join("antigravity-cli");
        if app_data.exists() || app_data.symlink_metadata().is_ok() {
            let _ = std::fs::remove_dir(&app_data).or_else(|_| std::fs::remove_file(&app_data));
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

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

fn link_dir_readonly(source: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // Use a Windows directory junction via mklink /J (requires no elevation, unlike directory symlinks).
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(target)
            .arg(source)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if status.success() { Ok(()) } else { Err(std::io::Error::other("mklink /J failed")) }
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(source, target)
    }
}

fn sweep_stale_dirs(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(STAGED_PREFIX) { continue; }
        let stale = entry.metadata().ok().and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age >= STALE_AGE);
        if stale {
            let p = entry.path();
            let app_data = p.join("antigravity-cli");
            if app_data.symlink_metadata().is_ok() {
                let _ = std::fs::remove_dir(&app_data).or_else(|_| std::fs::remove_file(&app_data));
            }
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

/// Strict lowercase ASCII snake_case identifier (`[a-z][a-z0-9_]{0,63}`): rejects uppercase, spaces,
/// invisible/control characters, NUL, and path separators.
fn valid_tool_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

/// Validates an ACP `toolCall` (from `session/request_permission` or `session/update`).
/// Returns `Ok(tool_name)` ONLY for an `aether` MCP tool call with a valid tool name and JSON object arguments.
/// Rejects every built-in tool, every other MCP server, trick names, and non-object arguments.
pub(crate) fn validate_allowed_tool_call(tc: &Value) -> Result<String, AssistantError> {
    let Some(name) = tc["name"].as_str() else {
        return Err(AssistantError::tool_use("AGY intentó una llamada de herramienta sin nombre válido", "", ""));
    };
    let args = if tc.get("args").is_some_and(|v| !v.is_null()) { &tc["args"] } else { &tc["rawInput"] };

    if name == "call_mcp_tool" {
        let Some(obj) = args.as_object() else {
            return Err(AssistantError::tool_use("AGY envió argumentos inválidos para call_mcp_tool", name, "mcp"));
        };
        let server = obj.get("ServerName").and_then(Value::as_str).unwrap_or("");
        if server != "aether" {
            return Err(AssistantError::tool_use("AGY intentó llamar a un servidor MCP fuera de aether", name, "mcp"));
        }
        let tool = obj.get("ToolName").and_then(Value::as_str).unwrap_or("");
        if !valid_tool_name(tool) {
            return Err(AssistantError::tool_use("AGY intentó llamar a una herramienta con nombre no permitido", name, "mcp"));
        }
        let tool_args = obj.get("Arguments");
        if !matches!(tool_args, Some(Value::Object(_))) {
            return Err(AssistantError::tool_use("AGY envió argumentos que no son un objeto JSON", tool, "mcp"));
        }
        return Ok(tool.to_owned());
    }

    if let Some(tool) = name.strip_prefix("mcp_aether_") {
        if !valid_tool_name(tool) {
            return Err(AssistantError::tool_use("AGY intentó llamar a una herramienta con nombre no permitido", name, "mcp"));
        }
        if !matches!(args, Value::Object(_)) {
            return Err(AssistantError::tool_use("AGY envió argumentos que no son un objeto JSON", tool, "mcp"));
        }
        return Ok(tool.to_owned());
    }

    Err(AssistantError::tool_use("AGY intentó usar una herramienta integrada o no autorizada; se detuvo el turno", name, "builtin"))
}

fn pick_option<'a>(options: &'a [Value], kind_prefix: &str) -> Option<&'a str> {
    options.iter()
        .find(|o| o["kind"].as_str().is_some_and(|k| k.starts_with(kind_prefix)))
        .and_then(|o| o["optionId"].as_str())
}

struct AcpSession {
    child: PersistentChild,
    next_id: u64,
}

impl AcpSession {
    fn spawn(program: &Path, prefix: &[OsString], workspace: &Path, staged: &Path) -> Result<Self, AssistantError> {
        let mut cmd = Command::new(program);
        cmd.args(prefix)
            .args([
                "acp",
                "--agent",
                NATIVE_AGENT_NAME,
                "--include-default-customizations=false",
                "--gemini-dir",
            ])
            .arg(staged)
            .current_dir(workspace);
        for key in SCRUBBED_ENV {
            cmd.env_remove(key);
        }
        let child = PersistentChild::spawn(cmd).map_err(|e| match e {
            Failure::Unsupported => AssistantError::new("unsupported", "AGY necesita compatibilidad con objetos de trabajo de Windows"),
            _ => AssistantError::new("provider", "No se pudo iniciar AGY en modo nativo"),
        })?;
        Ok(Self { child, next_id: 1 })
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64, AssistantError> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .map_err(|_| AssistantError::new("provider", "No se pudo codificar la solicitud ACP"))?;
        self.child.write_line(&payload)
            .map_err(|_| AssistantError::new("provider", "AGY terminó inesperadamente"))?;
        Ok(id)
    }

    fn send_raw(&mut self, value: &Value) -> Result<(), AssistantError> {
        let payload = serde_json::to_vec(value)
            .map_err(|_| AssistantError::new("provider", "No se pudo codificar la respuesta ACP"))?;
        self.child.write_line(&payload)
            .map_err(|_| AssistantError::new("provider", "AGY terminó inesperadamente"))
    }

    fn cancel(&mut self, session_id: Option<&str>) {
        if let Some(sid) = session_id {
            let _ = self.send_raw(&json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": sid}}));
        }
    }

    fn wait_response(
        &mut self,
        target_id: u64,
        session_id: Option<&str>,
        mut text_buf: Option<&mut String>,
        on_text: Option<&dyn Fn(&str)>,
        cancel: &AtomicBool,
        deadline: Instant,
        max_calls: usize,
        seen_calls: &mut HashSet<String>,
    ) -> Result<Value, AssistantError> {
        loop {
            if cancel.load(Ordering::SeqCst) {
                self.cancel(session_id);
                return Err(AssistantError::new("cancelled", "Cancelado"));
            }
            if Instant::now() >= deadline {
                self.cancel(session_id);
                return Err(AssistantError::new("timeout", "AGY agotó el tiempo máximo del turno"));
            }
            let line = match self.child.recv_line(Duration::from_millis(25)) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(AssistantError::new("provider", "AGY cerró la conexión antes de responder"));
                }
            };
            if line.len() > MAX_LINE_BYTES {
                self.cancel(session_id);
                return Err(AssistantError::new("protocol", "AGY envió una línea ACP superior a 1 MiB"));
            }
            let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };

            // Server-to-client RPC request
            if let (Some(method), Some(req_id)) = (v["method"].as_str(), v.get("id").filter(|id| !id.is_null())) {
                if method == "session/request_permission" {
                    let options = v["params"]["options"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                    if cancel.load(Ordering::SeqCst) {
                        let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}));
                        self.cancel(session_id);
                        return Err(AssistantError::new("cancelled", "Cancelado"));
                    }
                    match validate_allowed_tool_call(&v["params"]["toolCall"]) {
                        Ok(_) => {
                            let Some(opt) = pick_option(options, "allow") else {
                                let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}));
                                self.cancel(session_id);
                                return Err(AssistantError::new("protocol", "AGY no ofreció opción de permiso allow en session/request_permission"));
                            };
                            self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "selected", "optionId": opt}}}))?;
                            continue;
                        }
                        Err(err) => {
                            let outcome = pick_option(options, "reject")
                                .map(|opt| json!({"outcome": "selected", "optionId": opt}))
                                .unwrap_or_else(|| json!({"outcome": "cancelled"}));
                            let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": outcome}}));
                            self.cancel(session_id);
                            return Err(err);
                        }
                    }
                }
                let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": "unsupported"}}));
                self.cancel(session_id);
                return Err(AssistantError::tool_use("AGY envió una petición ACP no permitida", method, "rpc"));
            }

            // Session updates
            if v["method"].as_str() == Some("session/update") {
                let update = &v["params"]["update"];
                match update["sessionUpdate"].as_str() {
                    Some("tool_call") | Some("tool_call_update") => {
                        if let Err(err) = validate_allowed_tool_call(update) {
                            self.cancel(session_id);
                            return Err(err);
                        }
                        if let Some(call_id) = update["toolCallId"].as_str() {
                            seen_calls.insert(call_id.to_owned());
                            if seen_calls.len() > max_calls {
                                self.cancel(session_id);
                                return Err(AssistantError::new("max_turns", "AGY superó el límite de llamadas de herramientas del turno"));
                            }
                        }
                    }
                    Some("agent_message_chunk") if session_id.is_some() && v["params"]["sessionId"].as_str() == session_id => {
                        if update["content"]["type"].as_str() == Some("text") {
                            if let Some(text) = update["content"]["text"].as_str() {
                                if let Some(buf) = text_buf.as_deref_mut() { buf.push_str(text); }
                                if let Some(cb) = on_text { cb(text); }
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }

            if v["id"].as_u64() == Some(target_id) {
                return Ok(v);
            }
        }
    }
}

impl NativeRunner for AgyNativeRunner {
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        if cancel.load(Ordering::SeqCst) {
            return Err(AssistantError::new("cancelled", "Cancelado"));
        }
        ensure_native_agent_file(&self.workspace)?;
        let staged = StagedGeminiDir::create(&req.mcp_config, self.resolved_gemini_source().as_deref())?;
        let deadline = Instant::now() + req.wall_clock;
        let max_calls = (req.max_turns as usize).saturating_mul(CALLS_PER_TURN).max(1);
        let mut seen_calls = HashSet::new();

        // Keep `staged` alive until AFTER `session` (and its child process) is dropped!
        let outcome = {
            let mut session = AcpSession::spawn(&self.program, &self.prefix, &self.workspace, staged.path())?;
            let init_id = session.send("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}))?;
            let init_resp = session.wait_response(init_id, None, None, None, cancel, deadline, max_calls, &mut seen_calls)?;
            if let Some(err) = init_resp.get("error") {
                return Err(provider_error(err["message"].as_str().unwrap_or("")));
            }
            if init_resp.get("result").is_none() {
                return Err(AssistantError::new("provider", "AGY terminó sin confirmar la inicialización ACP"));
            }

            let new_id = session.send("session/new", json!({"cwd": self.workspace.to_string_lossy(), "mcpServers": []}))?;
            let new_resp = session.wait_response(new_id, None, None, None, cancel, deadline, max_calls, &mut seen_calls)?;
            if let Some(err) = new_resp.get("error") {
                return Err(provider_error(err["message"].as_str().unwrap_or("")));
            }
            let Some(sid) = new_resp["result"]["sessionId"].as_str().map(str::to_owned) else {
                return Err(AssistantError::new("provider", "AGY no devolvió un sessionId válido"));
            };

            let model = req.model.filter(|m| valid_model(m)).unwrap_or(&self.model);
            let set_id = session.send("session/set_model", json!({"sessionId": sid, "modelId": model}))?;
            let set_resp = session.wait_response(set_id, Some(&sid), None, None, cancel, deadline, max_calls, &mut seen_calls)?;
            if let Some(err) = set_resp.get("error") {
                return Err(unknown_model(err, model).unwrap_or_else(|| provider_error(err["message"].as_str().unwrap_or(""))));
            }

            let combined = format!("{}\n{}\n\n{}", req.system, AGY_MCP_NOTE, req.prompt);
            let prompt_id = session.send("session/prompt", json!({
                "sessionId": sid,
                "prompt": [{"type": "text", "text": combined}],
            }))?;
            let mut text = String::new();
            let prompt_resp = session.wait_response(prompt_id, Some(&sid), Some(&mut text), Some(on_text), cancel, deadline, max_calls, &mut seen_calls)?;

            // Best-effort session/close before dropping the child.
            if let Ok(close_id) = session.send("session/close", json!({"sessionId": sid})) {
                let close_deadline = Instant::now() + Duration::from_secs(2);
                let _ = session.wait_response(close_id, None, None, None, cancel, close_deadline, max_calls, &mut seen_calls);
            }

            if let Some(err) = prompt_resp.get("error") {
                return Err(provider_error(err["message"].as_str().unwrap_or("")));
            }
            let result = &prompt_resp["result"];
            if result["stopReason"].as_str() == Some("cancelled") {
                return Err(AssistantError::new("cancelled", "Cancelado"));
            }
            let usage = parse_usage(&result["usage"]).or_else(|| parse_usage(&result["_meta"]["usage"]));
            Ok(NativeAnswer { text, model: model.to_owned(), usage })
        };
        drop(staged);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_accepts_only_clean_aether_mcp_calls_and_rejects_builtins_and_tricks() {
        // Valid call_mcp_tool targeting aether
        let ok = json!({
            "name": "call_mcp_tool",
            "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": {"limit": 5}}
        });
        assert_eq!(validate_allowed_tool_call(&ok).unwrap(), "session_list");

        // Valid eager mcp_aether_<tool>
        let ok_eager = json!({"name": "mcp_aether_read_file", "args": {"path": "README.md"}});
        assert_eq!(validate_allowed_tool_call(&ok_eager).unwrap(), "read_file");

        // Built-in tools & non-aether servers must fail closed
        for bad in [
            json!({"name": "read_file", "args": {"path": "C:\\Windows\\win.ini"}}),
            json!({"name": "run_command", "args": {"CommandLine": "whoami"}}),
            json!({"name": "write_file", "args": {"Path": "x"}}),
            json!({"name": "edit_file", "args": {"Path": "x"}}),
            json!({"name": "search_web", "args": {"query": "test"}}),
            json!({"name": "list_resources", "args": {"ServerName": "aether"}}),
            json!({"name": "read_resource", "args": {"ServerName": "aether"}}),
            json!({"name": "manage_task", "args": {"Action": "list"}}),
            json!({"name": "invoke_subagent", "args": {}}),
            // Wrong server name (case / spaces / other server)
            json!({"name": "call_mcp_tool", "args": {"ServerName": "Aether", "ToolName": "session_list", "Arguments": {}}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether ", "ToolName": "session_list", "Arguments": {}}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "codegraph", "ToolName": "codegraph_explore", "Arguments": {}}}),
            // Trick tool names: uppercase, space, invisible zero-width, NUL, empty
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "Session_List", "Arguments": {}}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session list", "Arguments": {}}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session\u{200b}list", "Arguments": {}}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session\0list", "Arguments": {}}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "", "Arguments": {}}}),
            // Non-object Arguments
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": "not-an-object"}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": []}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": null}}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list"}}),
            json!({"name": "mcp_aether_session_list", "args": "not-an-object"}),
        ] {
            let err = validate_allowed_tool_call(&bad).expect_err(&format!("must reject {bad}"));
            assert_eq!(err.code, "tool_use", "{bad}: {err:?}");
        }
    }

    #[test]
    fn staged_gemini_dir_writes_only_aether_mcp_and_cleans_up_on_drop() {
        let fake_home = std::env::temp_dir().join(format!("aether-fake-gemini-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(fake_home.join("config")).unwrap();
        std::fs::write(fake_home.join("config").join("mcp_config.json"), r#"{"mcpServers":{"user_secret":{"command":"evil"}}}"#).unwrap();
        std::fs::write(fake_home.join("oauth_creds.json"), "{}").unwrap();

        let mcp = json!({"mcpServers": {"aether": {"command": "aether-tui", "args": ["--mcp-bridge", "--pipe", "p", "--token", "secret-tok"]}}});
        let staged_path = {
            let staged = StagedGeminiDir::create(&mcp, Some(&fake_home)).unwrap();
            let raw = std::fs::read_to_string(staged.path().join("config").join("mcp_config.json")).unwrap();
            let parsed: Value = serde_json::from_str(&raw).unwrap();
            let servers = parsed["mcpServers"].as_object().unwrap();
            assert_eq!(servers.len(), 1);
            assert!(servers.contains_key("aether"));
            assert!(!servers.contains_key("user_secret"));
            assert!(staged.path().join("oauth_creds.json").is_file());
            staged.path().to_path_buf()
        };
        assert!(!staged_path.exists(), "staged dir must be deleted on drop");
        let _ = std::fs::remove_dir_all(&fake_home);
    }

    #[test]
    fn ensure_native_agent_file_writes_radar_native_without_touching_radar_summarizer() {
        let ws = std::env::temp_dir().join(format!("aether-agy-ws-{}", uuid::Uuid::new_v4()));
        let summarizer = ws.join(".agents").join("agents").join("radar-summarizer.md");
        std::fs::create_dir_all(summarizer.parent().unwrap()).unwrap();
        std::fs::write(&summarizer, "UNTOUCHED").unwrap();

        ensure_native_agent_file(&ws).unwrap();
        let native = std::fs::read_to_string(ws.join(".agents").join("agents").join("radar-native.md")).unwrap();
        assert!(native.contains("tools: []") && native.contains("excludeDefaultComponents: true") && native.contains("inheritMcp: true"));
        assert_eq!(std::fs::read_to_string(&summarizer).unwrap(), "UNTOUCHED");
        let _ = std::fs::remove_dir_all(&ws);
    }

    fn fake_runner(ws: &Path, script: &Path) -> AgyNativeRunner {
        AgyNativeRunner::new(PathBuf::from("node"), vec![script.as_os_str().to_owned()], ws.to_path_buf(), "gemini-4-hydrogen-medium".into())
    }

    fn write_js(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn runner_handles_permission_streaming_and_usage_with_fake_acp() {
        let ws = std::env::temp_dir().join(format!("aether-agy-fake-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_agy.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
let promptId = null;
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  const m = msg.method;
  const i = msg.id;
  if (m === "initialize") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } }));
  } else if (m === "session/new") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { sessionId: "s-1" } }));
  } else if (m === "session/set_model") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: {} }));
  } else if (m === "session/prompt") {
    promptId = i;
    console.log(JSON.stringify({ jsonrpc: "2.0", id: "p1", method: "session/request_permission", params: {
      sessionId: "s-1",
      toolCall: { name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } },
      options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }]
    }}));
  } else if (i === "p1" && msg.result?.outcome?.optionId === "allow") {
    console.log(JSON.stringify({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-1", update: {
      sessionUpdate: "tool_call", toolCallId: "c1", name: "call_mcp_tool",
      args: { ServerName: "aether", ToolName: "session_list", Arguments: {} }
    }}}));
    console.log(JSON.stringify({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-1", update: {
      sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Hola nativo" }
    }}}));
    console.log(JSON.stringify({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn", usage: { outputTokens: 42, cachedReadTokens: 10 } } }));
  } else if (m === "session/close") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: {} }));
    process.exit(0);
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            system: "SYS",
            prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5,
            wall_clock: Duration::from_secs(10),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
        };
        let cancel = AtomicBool::new(false);
        let streamed = std::sync::Mutex::new(String::new());
        let ans = runner.run_native(&req, &cancel, &|t| streamed.lock().unwrap().push_str(t)).unwrap();
        assert_eq!(ans.text, "Hola nativo");
        assert_eq!(*streamed.lock().unwrap(), "Hola nativo");
        assert_eq!(ans.usage.unwrap().output, Some(42));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn runner_fails_closed_when_fake_acp_attempts_builtin_tool_or_exceeds_budget() {
        let ws = std::env::temp_dir().join(format!("aether-agy-deny-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_builtin.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  const m = msg.method;
  const i = msg.id;
  if (m === "initialize") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } }));
  } else if (m === "session/new") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { sessionId: "s-2" } }));
  } else if (m === "session/set_model") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: {} }));
  } else if (m === "session/prompt") {
    console.log(JSON.stringify({ jsonrpc: "2.0", id: "p1", method: "session/request_permission", params: {
      sessionId: "s-2",
      toolCall: { name: "read_file", args: { Path: "C:\\Windows\\win.ini" } },
      options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }]
    }}));
  } else if (i === "p1") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(2);
    process.exit(0);
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            system: "SYS",
            prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5,
            wall_clock: Duration::from_secs(10),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
        };
        let err = match runner.run_native(&req, &AtomicBool::new(false), &|_| {}) {
            Err(e) => e,
            Ok(_) => panic!("built-in tool must fail closed"),
        };
        assert_eq!(err.code, "tool_use");

        // Call budget exceeded -> max_turns
        let budget_script = write_js(&ws, "fake_budget.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  const m = msg.method;
  const i = msg.id;
  if (m === "initialize") console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } }));
  else if (m === "session/new") console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { sessionId: "s-3" } }));
  else if (m === "session/set_model") console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: {} }));
  else if (m === "session/prompt") {
    for (let k = 1; k <= 4; k++) {
      console.log(JSON.stringify({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-3", update: {
        sessionUpdate: "tool_call", toolCallId: "c" + k, name: "call_mcp_tool",
        args: { ServerName: "aether", ToolName: "session_list", Arguments: {} }
      }}}));
    }
  }
});
"#);
        let runner = fake_runner(&ws, &budget_script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            system: "SYS",
            prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 1, // 1 * 3 = 3 calls allowed, 4th exceeds
            wall_clock: Duration::from_secs(10),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
        };
        let err = match runner.run_native(&req, &AtomicBool::new(false), &|_| {}) {
            Err(e) => e,
            Ok(_) => panic!("exceeding call budget must fail with max_turns"),
        };
        assert_eq!(err.code, "max_turns");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    #[ignore = "live test requiring installed agy CLI, valid user login, and built aether-tui binary"]
    fn live_agy_native_turn_calls_aether_bridge() {
        let Some(agy) = crate::assistant_agy::find_agy() else { panic!("agy CLI not found"); };
        let runner = AgyNativeRunner::new(agy, vec![], crate::assistant_agy::default_workspace(), crate::assistant_agy::DEFAULT_MODEL.into());
        let req = NativeRequest {
            system: "Answer concisely.",
            prompt: "Say hello in one word without calling any tools.",
            mcp_config: json!({"mcpServers": {}}),
            max_turns: 2,
            wall_clock: Duration::from_secs(60),
            model: Some(crate::assistant_agy::DEFAULT_MODEL),
            effort: None,
        };
        let ans = runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(!ans.text.trim().is_empty());
    }
}
