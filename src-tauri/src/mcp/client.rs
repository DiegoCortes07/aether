//! One MCP server over stdio: JSON-RPC 2.0, one message per line. The child lives in a `Job` created before it is
//! spawned, so it (and what it starts) dies with the client on every way out.
use std::{
    io::{BufRead, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    time::{Duration, Instant},
};

use serde_json::{json, Value};

use super::{config::ServerConfig, McpError, Result};
use crate::terminal::sys::{child_ref, Job};

/// Largest message accepted from, or sent to, a server.
pub const MAX_FRAME: usize = 1024 * 1024;
const MAX_PAGES: usize = 20;
const MAX_TOOLS: usize = 500;
const MAX_TOOL_NAME: usize = 128;
const MAX_DESCRIPTION: usize = 200;
/// The handshake and every page of `tools/list` together may take this many timeouts, and never more than the cap.
const STARTUP_TIMEOUTS: u32 = 2;
const MAX_STARTUP: Duration = Duration::from_secs(120);
const PROTOCOL_VERSION: &str = "2025-06-18";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_SUSPENDED: u32 = 0x0000_0004;
#[cfg(windows)]
#[link(name = "ntdll")]
extern "system" {
    fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolInfo {
    pub name: String,
    /// Cut to a short line; the schema below is what the model reads on demand.
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
}

enum Frame {
    Line(Vec<u8>),
    Oversize,
    Closed,
}

pub struct Client {
    job: Job,
    child: Child,
    writer: Option<SyncSender<Vec<u8>>>,
    frames: Receiver<Frame>,
    next_id: u64,
    timeout: Duration,
    failed: bool,
    /// While starting: the moment the whole handshake and listing must be over, however many requests it takes.
    startup_deadline: Option<Instant>,
    pub(super) tools: Vec<ToolInfo>,
}

/// Reads one bounded line at a time; a line over the limit ends the stream with `Oversize`.
fn read_frames(stdout: impl Read, tx: SyncSender<Frame>) {
    let mut reader = std::io::BufReader::new(stdout);
    loop {
        let mut line = Vec::new();
        let read = (&mut reader).take(MAX_FRAME as u64 + 1).read_until(b'\n', &mut line);
        let frame = match read {
            Ok(0) | Err(_) => Frame::Closed,
            Ok(_) if line.len() > MAX_FRAME => Frame::Oversize,
            Ok(_) => {
                while matches!(line.last(), Some(b'\n' | b'\r')) { line.pop(); }
                if line.is_empty() { continue; }
                Frame::Line(line)
            }
        };
        let last = !matches!(frame, Frame::Line(_));
        if tx.send(frame).is_err() || last { break; }
    }
}

impl Client {
    /// Spawns contained, handshakes and lists the tools. Any failure leaves nothing running.
    /// `vars` is the whole environment of the child: nothing else is inherited.
    pub fn start(config: &ServerConfig, vars: Vec<(String, String)>) -> Result<Client> {
        let mut command = Command::new(&config.command);
        Command::env_clear(&mut command);
        Command::envs(&mut command, vars);
        command.args(&config.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(cwd) = &config.cwd {
            if !cwd.is_dir() { return Err(McpError::new("`cwd` no es una carpeta")); }
            command.current_dir(cwd);
        }
        let job = Job::new().map_err(|e| McpError::new(format!("no se pudo crear el contenedor de procesos ({}): no se inicia", e.kind())))?;
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW | CREATE_SUSPENDED);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|e| McpError::new(format!("no se pudo iniciar el servidor ({})", e.kind())))?;
        if let Err(e) = job.assign(child_ref(&child)) {
            // Windows: still suspended and never resumed. Unix: leads its own group, killed whole.
            let _ = child.kill();
            let _ = child.wait();
            return Err(McpError::new(format!("no se pudo meter el servidor en el contenedor ({}): no se inicia", e.kind())));
        }
        #[cfg(windows)]
        if unsafe { NtResumeProcess(std::os::windows::io::AsRawHandle::as_raw_handle(&child)) } < 0 {
            let _ = job.terminate(1);
            let _ = child.wait();
            return Err(McpError::new("no se pudo reanudar el servidor"));
        }
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            let _ = job.terminate(1);
            let _ = child.wait();
            return Err(McpError::new("no se pudieron abrir los canales del servidor"));
        };
        // stderr is drained and discarded: it can hold private diagnostics and must never fill the pipe.
        std::thread::spawn(move || { let _ = std::io::copy(&mut stderr, &mut std::io::sink()); });
        let (frames_tx, frames) = mpsc::sync_channel(64);
        std::thread::spawn(move || read_frames(stdout, frames_tx));
        // Writes happen off-thread so a server that never reads cannot block the caller past its timeout.
        let (writer, queue) = mpsc::sync_channel::<Vec<u8>>(8);
        std::thread::spawn(move || {
            while let Ok(bytes) = queue.recv() {
                if stdin.write_all(&bytes).and_then(|_| stdin.flush()).is_err() { break; }
            }
        });
        let mut client = Client { job, child, writer: Some(writer), frames, next_id: 1, timeout: config.timeout(), failed: false, startup_deadline: None, tools: Vec::new() };
        client.startup_deadline = Some(Instant::now() + (client.timeout * STARTUP_TIMEOUTS).min(MAX_STARTUP));
        client.handshake()?;
        client.tools = client.list_tools()?;
        client.startup_deadline = None;
        Ok(client)
    }

    pub fn pid(&self) -> u32 { self.child.id() }

    pub fn is_alive(&mut self) -> bool {
        !self.failed && matches!(self.child.try_wait(), Ok(None))
    }

    fn fail<T>(&mut self, message: impl Into<String>) -> Result<T> {
        self.failed = true;
        let _ = self.job.terminate(1);
        Err(McpError::new(message))
    }

    fn send(&mut self, message: &Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(message).map_err(|_| McpError::new("mensaje no serializable"))?;
        if bytes.len() >= MAX_FRAME { return Err(McpError::new("el mensaje excede el tamaño máximo")); }
        bytes.push(b'\n');
        let sent = self.writer.as_ref().map(|w| w.try_send(bytes).is_ok()).unwrap_or(false);
        if sent { Ok(()) } else { self.fail("no se pudo escribir al servidor") }
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        if self.failed { return Err(McpError::new("el servidor está caído")); }
        if crate::tool_time::cancelled() { return Err(McpError::new("llamada cancelada")); }
        let timeout = crate::tool_time::remaining(self.timeout);
        if timeout.is_zero() { return Err(McpError::new(format!("`{method}` excedió el tiempo límite"))); }
        let own = Instant::now() + timeout;
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let (deadline, starting) = match self.startup_deadline { Some(startup) if startup < own => (startup, true), _ => (own, false) };
        let expired = if starting { format!("el arranque excedió el tiempo límite (`{method}`)") } else { format!("`{method}` excedió el tiempo límite") };
        loop {
            // Checked first: a server that never stops sending keeps `recv_timeout` returning frames, even with no time left.
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() { return self.fail(expired); }
            if crate::tool_time::cancelled() { return self.fail("llamada cancelada"); }
            let wait = crate::tool_time::poll(left);
            let line = match self.frames.recv_timeout(wait) {
                Ok(Frame::Line(line)) => line,
                Ok(Frame::Oversize) => return self.fail("el servidor envió un mensaje demasiado grande"),
                Ok(Frame::Closed) | Err(RecvTimeoutError::Disconnected) => return self.fail("el servidor terminó"),
                Err(RecvTimeoutError::Timeout) if wait < left => continue,
                Err(RecvTimeoutError::Timeout) => return self.fail(expired),
            };
            let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                return self.fail("el servidor envió una línea que no es JSON");
            };
            let Some(object) = message.as_object() else { return self.fail("el servidor envió un mensaje inválido") };
            if object.contains_key("method") {
                // A request from the server: this client offers nothing, so say so. Notifications are ignored.
                if let Some(request_id) = object.get("id") {
                    let reply = json!({"jsonrpc": "2.0", "id": request_id, "error": {"code": -32601, "message": "method not found"}});
                    self.send(&reply)?;
                }
                continue;
            }
            if object.get("id") != Some(&json!(id)) { continue; }
            if let Some(error) = object.get("error") {
                let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
                let text: String = error.get("message").and_then(Value::as_str).unwrap_or("").chars().take(300).collect();
                return Err(McpError::new(format!("error del servidor ({code}): {text}")));
            }
            return match object.get("result") {
                Some(result) => Ok(result.clone()),
                None => self.fail("respuesta sin `result` ni `error`"),
            };
        }
    }

    fn handshake(&mut self) -> Result<()> {
        let params = json!({"protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": {"name": "aether", "version": env!("CARGO_PKG_VERSION")}});
        let result = self.request("initialize", params)?;
        if !result.get("protocolVersion").is_some_and(Value::is_string) {
            return self.fail("`initialize` sin `protocolVersion`");
        }
        self.notify("notifications/initialized", json!({}))
    }

    fn list_tools(&mut self) -> Result<Vec<ToolInfo>> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let params = cursor.as_ref().map(|c| json!({"cursor": c})).unwrap_or_else(|| json!({}));
            let page = self.request("tools/list", params)?;
            let Some(list) = page.get("tools").and_then(Value::as_array) else { return self.fail("`tools/list` sin `tools`") };
            for tool in list {
                let name = tool.get("name").and_then(Value::as_str).unwrap_or("");
                // A name that cannot be shown or called safely is left out; the rest of the server still works.
                if !super::valid_tool_name(name) || name.len() > MAX_TOOL_NAME { continue; }
                if tools.len() >= MAX_TOOLS { return self.fail("el servidor listó demasiadas herramientas"); }
                tools.push(ToolInfo {
                    name: name.to_string(),
                    description: super::sanitize(tool.get("description").and_then(Value::as_str).unwrap_or(""), MAX_DESCRIPTION),
                    input_schema: tool.get("inputSchema").cloned().unwrap_or(Value::Null),
                    annotations: tool.get("annotations").cloned().unwrap_or(Value::Null),
                });
            }
            match page.get("nextCursor").and_then(Value::as_str) {
                Some(next) if !next.is_empty() && next.len() <= 1024 => cursor = Some(next.to_string()),
                _ => return Ok(tools),
            }
        }
        self.fail("`tools/list` pagina sin fin")
    }

    /// The raw `tools/call` result (`content`, `isError`, ...). A server-side error comes back as `Err`.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Result<Value> {
        let arguments = match arguments {
            Value::Null => json!({}),
            Value::Object(_) => arguments,
            _ => return Err(McpError::new("`arguments` debe ser un objeto")),
        };
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.writer = None;
        let _ = self.job.terminate(1);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
