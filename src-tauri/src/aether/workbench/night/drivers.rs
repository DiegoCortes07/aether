//! One non-PTY turn. The caller journals the attempt BEFORE entry and checks the
//! commit and delivery AFTER return. A Job owns processes, not filesystem access.
//! Only allow review on providers with a tool-free CLI configuration.
use super::Executor;
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path, process::Command};
use uuid::Uuid;
mod gentle;
mod process;
#[cfg(test)]
mod tests;
const INVALID: &str = "Respuesta incompleta o identidad de sesión incorrecta";
const BLOCK: &str = "Bloqueado: falta permiso o quedan tareas activas";
trait Wire {
    fn send(&mut self, line: String) -> Result<(), String>;
    fn recv(&mut self) -> Result<Value, String>;
    fn cancel_with(&mut self, _frame: Value) {}
}
fn safe(s: &str) -> bool {
    s.len() <= 256
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-/".contains(&b))
        && !s.contains("..")
}
fn failure(v: &Value) -> String {
    // A permission request takes priority over incidental references to quota.
    // Preserve just its question, never a full provider/tool payload.
    if let Some(q) = [
        "/question",
        "/request/question",
        "/params/question",
        "/params/toolCall/title",
        "/title",
    ]
    .iter()
    .find_map(|p| v.pointer(p)?.as_str())
    .filter(|q| !q.trim().is_empty())
    {
        let question = crate::assistant::redact(q)
            .chars()
            .filter(|ch| !ch.is_control())
            .take(512)
            .collect::<String>();
        return format!("{BLOCK}. Pregunta: {question}");
    }
    let kind = v["type"]
        .as_str()
        .or_else(|| v["method"].as_str())
        .unwrap_or_default();
    if matches!(
        kind,
        "control_request"
            | "PermissionRequest"
            | "ui_prompt_start"
            | "approval.requested"
            | "request_permission"
            | "session/request_permission"
            | "extension_ui_request"
    ) {
        return BLOCK.into();
    }
    let msg = v.to_string().to_ascii_lowercase();
    if [
        "quota",
        "rate limit",
        "rate_limit",
        "usage limit",
        "429",
        "resource_exhausted",
    ]
    .iter()
    .any(|k| msg.contains(k))
    {
        return "Proveedor: cuota agotada o límite de solicitudes".into();
    }
    let is_error_frame = matches!(kind, "error" | "turn.failed") || !v["error"].is_null();
    if is_error_frame {
        if [
            "502",
            "503",
            "timeout",
            "timed out",
            "connection reset",
            "broken pipe",
            "temporar",
        ]
        .iter()
        .any(|k| msg.contains(k))
        {
            return "Error transitorio de infraestructura (timeout/503)".into();
        }
        if [
            "service unavailable",
            "api error",
            "overloaded",
            "provider",
        ]
        .iter()
        .any(|k| msg.contains(k))
        {
            return "Proveedor no disponible: api error".into();
        }
    }
    BLOCK.into()
}
fn answer(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        Err(INVALID.into())
    } else {
        Ok(text.trim().into())
    }
}
fn args(
    e: &Executor,
    read_only: bool,
    resume: Option<&str>,
    id: &str,
) -> Result<Vec<String>, String> {
    let p = e.program.as_str();
    if e.model.iter().chain(&e.profile).any(|s| !safe(s))
        || resume.is_some_and(|s| {
            !safe(s) || s.contains('/') || (p != "agy" && Uuid::parse_str(s).is_err())
        })
    {
        return Err(INVALID.into());
    }
    if e.profile.is_some() && p != "gentle-shell" {
        return Err("Solo Gentle Shell admite perfil de sesión".into());
    }
    if read_only && !matches!(p, "codex" | "claude") {
        return Err("Revisión sin herramientas: usa Claude o Codex".into());
    }
    let mut a = match p {
        "claude" => vec![
            "-p",
            "--verbose",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            if resume.is_some() {
                "--resume"
            } else {
                "--session-id"
            },
            id,
        ],
        "codex" => vec![
            "exec",
            "--json",
            "--sandbox",
            if read_only {
                "read-only"
            } else {
                "workspace-write"
            },
        ],
        "agy" => vec!["acp"],
        "gentle-shell" => vec!["--isolated", "--mode", "rpc", "--", "--session-id", id],
        _ => return Err("Ejecutor no autorizado".into()),
    };
    if read_only && p == "claude" {
        a.extend([
            "--tools",
            "",
            "--strict-mcp-config",
            "--setting-sources",
            "",
            "--disable-slash-commands",
        ])
    }
    if read_only && p == "codex" {
        a.extend([
            "--ignore-user-config",
            "--ignore-rules",
            "-c",
            "features.memories=false",
            "-c",
            "web_search=disabled",
        ]);
        for feature in crate::assistant_codex::DISABLED_FEATURES {
            a.extend(["--disable", feature])
        }
    }
    if matches!(p, "claude" | "codex") {
        if let Some(m) = &e.model {
            a.extend(["--model", m])
        }
    }
    if p == "codex" {
        if let Some(s) = resume {
            a.extend(["resume", s])
        }
        a.push("-")
    }
    Ok(a.into_iter().map(str::to_owned).collect())
}
fn review_args(
    e: &Executor,
    read_only: bool,
    resume: Option<&str>,
    id: &str,
    images: Option<&[String; 2]>,
) -> Result<Vec<String>, String> {
    let mut flags = args(e, read_only, resume, id)?;
    if let Some(pair) = images {
        if !read_only
            || e.program != "codex"
            || resume.is_some()
            || flags.pop().as_deref() != Some("-")
        {
            return Err(INVALID.into());
        }
        for path in pair {
            flags.push("--image".into());
            flags.push(path.clone());
        }
        flags.extend(["--".to_string(), "-".to_string()]);
    }
    Ok(flags)
}

fn worker_environment(cmd: &mut Command, cwd: &Path) {
    use crate::verify::exec;
    // Only platform/runtime locations, never inherited provider tokens,
    // credential sockets, Git redirects, shell initializers or NODE_OPTIONS.
    cmd.env_clear();
    for &name in exec::ENV_ALLOW.iter().chain(
        [
            "HOME",
            "LANG",
            "LC_ALL",
            "TMP",
            "TEMP",
            "TMPDIR",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
        ]
        .iter(),
    ) {
        if let Some(value) = std::env::var_os(name) {
            if exec::same_name(name, "PATH") {
                let paths = std::env::split_paths(&value)
                    .filter(|p| p.is_absolute() && !p.starts_with(cwd));
                cmd.env(name, std::env::join_paths(paths).unwrap_or_default());
            } else {
                cmd.env(name, value);
            }
        }
    }
    cmd.envs(super::policy::GIT_ENV.iter().copied())
        .env("NoDefaultCurrentDirectoryInExePath", "1");
}

/// `on_identity(version, session_id)` must persist synchronously. No fallback to a
/// fresh session when a provider refuses continuation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    executor: &Executor,
    cwd: &Path,
    brief: &str,
    resume: Option<&str>,
    images: Option<&[String; 2]>,
    read_only: bool,
    deadline: u64,
    stop: &dyn Fn() -> bool,
    on_identity: &mut dyn FnMut(&str, &str) -> Result<(), String>,
) -> Result<String, String> {
    let fresh = Uuid::new_v4().to_string();
    let id = resume.unwrap_or(&fresh);
    let p = executor.program.as_str();
    let flags = review_args(executor, read_only, resume, id, images)?;
    let resolved = crate::terminal::protocol::resolve_program(p, &|k| std::env::var(k).ok())
        .map_err(|_| format!("No se encontró {p}"))?;
    // Retain only the trusted executable/shim, never the terminal's interactive arguments.
    let prefix = if resolved.argv.get(1).is_some_and(|a| a == "/d") {
        4
    } else {
        1
    };
    let command = || -> Result<Command, String> {
        let mut cmd = Command::new(&resolved.argv[0]);
        cmd.args(&resolved.argv[1..prefix]).current_dir(cwd);
        worker_environment(&mut cmd, cwd);
        if p == "gentle-shell" {
            let home = std::env::var_os("GENTLE_SHELL_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| std::env::home_dir().map(|h| h.join(".gentle-shell/agent")))
                .filter(|h| h.is_absolute())
                .ok_or("Falta GENTLE_SHELL_HOME")?;
            cmd.env("GENTLE_SHELL_HOME", home)
                .env("GENTLE_SHELL_INTERACTIVE_HOST", "1");
        }
        Ok(cmd)
    };
    let version = process::version(command()?.arg("--version"), deadline, stop)?;
    let seeded = matches!(p, "claude" | "gentle-shell");
    if seeded {
        on_identity(&version, id)?
    }
    let mut io = process::Session::start(
        command()?.args(flags),
        deadline,
        stop,
        matches!(p, "codex" | "claude"),
    )?;
    let result = turn(&mut io, executor, cwd, brief, resume, id, &mut |actual| {
        if seeded {
            Ok(())
        } else {
            on_identity(&version, actual)
        }
    })?;
    io.finish()?;
    Ok(result)
}
fn turn(
    w: &mut dyn Wire,
    e: &Executor,
    cwd: &Path,
    brief: &str,
    resume: Option<&str>,
    id: &str,
    identity: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<String, String> {
    match e.program.as_str() {
        "agy" => return acp(w, e, cwd, brief, resume, identity),
        "gentle-shell" => return gentle::run(w, e, brief, id, resume.is_some(), identity),
        "claude" => {
            identity(id)?;
            w.send(json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":brief}]}}).to_string())?;
            loop {
                let v = w.recv()?;
                if !v["session_id"].is_null() && v["session_id"] != id {
                    return Err(INVALID.into());
                }
                match v["type"].as_str() {
                    Some("control_request" | "PermissionRequest" | "ui_prompt_start" | "error") => {
                        return Err(failure(&v))
                    }
                    Some("result") => {
                        if v["session_id"] != id
                            || v["subtype"] != "success"
                            || v["is_error"] != false
                            || v["permission_denials"] != json!([])
                        {
                            return Err(failure(&v));
                        }
                        return answer(v["result"].as_str().ok_or(INVALID)?);
                    }
                    _ => {}
                }
            }
        }
        "codex" => w.send(brief.into())?,
        _ => return Err(INVALID.into()),
    }
    let mut thread = None;
    let mut text = String::new();
    let mut active = HashSet::new();
    loop {
        let v = w.recv()?;
        if let Some(s) = v["thread_id"].as_str() {
            if thread.as_deref().is_some_and(|t: &str| t != s) {
                return Err(INVALID.into());
            }
        }
        match v["type"].as_str() {
            Some("thread.started") => {
                let s = v["thread_id"].as_str().ok_or(INVALID)?;
                if thread.is_some() || Uuid::parse_str(s).is_err() || resume.is_some_and(|r| r != s)
                {
                    return Err(INVALID.into());
                }
                identity(s)?;
                thread = Some(s.to_owned())
            }
            Some(
                "error" | "turn.failed" | "approval.requested" | "ui_prompt_start"
                | "request_permission",
            ) => return Err(failure(&v)),
            Some("item.started" | "item.completed") => {
                if thread.is_none() {
                    return Err(INVALID.into());
                }
                let item = &v["item"];
                if item["type"] == "error" || item["status"] == "denied" {
                    return Err(failure(item));
                }
                if v["type"] == "item.started" {
                    active.insert(item["id"].as_str().ok_or(INVALID)?.to_owned());
                } else {
                    active.remove(item["id"].as_str().unwrap_or_default());
                    if item["type"] == "agent_message" {
                        text = item["text"].as_str().ok_or(INVALID)?.into()
                    }
                }
            }
            Some("turn.completed") => {
                if thread.is_none() || !active.is_empty() {
                    return Err(BLOCK.into());
                }
                return answer(&text);
            }
            Some("turn.started" | "item.updated") => {}
            _ => return Err(INVALID.into()),
        }
    }
}
fn acp(
    w: &mut dyn Wire,
    e: &Executor,
    cwd: &Path,
    brief: &str,
    resume: Option<&str>,
    identity: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<String, String> {
    let mut text = String::new();
    let mut tools = HashSet::new();
    let mut request =
        |w: &mut dyn Wire, id: u8, method: &str, params: Value| -> Result<Value, String> {
            w.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string())?;
            loop {
                let v = w.recv()?;
                if !v["error"].is_null()
                    || v["method"] == "session/request_permission"
                    || (!v["method"].is_null() && !v["id"].is_null())
                {
                    return Err(failure(&v));
                }
                if v["id"] == id && v.get("result").is_some() {
                    return Ok(v["result"].clone());
                }
                if v["method"] != "session/update"
                    || v["params"]["sessionId"] != params["sessionId"]
                {
                    return Err(INVALID.into());
                }
                if id != 3 {
                    continue;
                }
                let u = &v["params"]["update"];
                match u["sessionUpdate"].as_str() {
                    Some("agent_message_chunk") if u["content"]["type"] == "text" => {
                        text.push_str(u["content"]["text"].as_str().ok_or(INVALID)?);
                        if text.len() > 2_097_152 {
                            return Err(INVALID.into());
                        }
                    }
                    Some("tool_call" | "tool_call_update") => {
                        let key = u["toolCallId"].as_str().ok_or(INVALID)?;
                        match u["status"].as_str() {
                            Some("completed") => {
                                tools.remove(key);
                            }
                            Some("failed") => return Err(BLOCK.into()),
                            _ => {
                                tools.insert(key.to_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }
        };
    let init = request(
        w,
        1,
        "initialize",
        json!({"protocolVersion":1,"clientCapabilities":{}}),
    )?;
    if init["protocolVersion"] != 1 {
        return Err(INVALID.into());
    }
    let mut params = json!({"cwd":cwd,"mcpServers":[]});
    let method = if let Some(r) = resume {
        if init["agentCapabilities"]["loadSession"] != true {
            return Err(INVALID.into());
        }
        params["sessionId"] = json!(r);
        "session/load"
    } else {
        "session/new"
    };
    let session = request(w, 2, method, params)?;
    if !session.is_object()
        || (session.get("sessionId").is_some() && !session["sessionId"].is_string())
    {
        return Err(INVALID.into());
    }
    let sid = session["sessionId"]
        .as_str()
        .or(resume)
        .filter(|s| safe(s) && !s.contains('/') && resume.is_none_or(|r| r == *s))
        .ok_or(INVALID)?;
    identity(sid)?;
    w.cancel_with(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":sid}}));
    if let Some(model) = &e.model {
        request(
            w,
            4,
            "session/set_model",
            json!({"sessionId":sid,"modelId":model}),
        )?;
    }
    let result = request(
        w,
        3,
        "session/prompt",
        json!({"sessionId":sid,"prompt":[{"type":"text","text":brief}]}),
    )?;
    if result["stopReason"] != "end_turn" || !tools.is_empty() {
        return Err(failure(&result));
    }
    answer(&text)
}
