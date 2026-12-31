//! Spike (odd/tasks/aether-mcp-spike.md T1, S2): AETHER's read-only tools served as a local stdio MCP server, so a
//! `claude --tools "" --mcp-config aether.json --strict-mcp-config` session calls them natively instead of writing them
//! in the JSON envelope. `aether-tui --mcp-serve --root <folder>`.
//!
//! - Every call goes through the engine's own `dispatch_call`, the gate the envelope loop uses, with read-only access on: a
//!   tool outside `READ_ONLY_TOOLS` is refused before it is even dispatched, and read-only access refuses it again inside.
//! - The engine is built as the live evaluation builds it (`eval_live`): an in-process observer over the real agent
//!   stores, an in-memory AETHER memory whose only root is `--root`, no model calls.
//! - `AETHER_MCP_LOG=<file>` appends one JSON line per event (`ready`, `call`) for the benchmark.
//!
//! One JSON-RPC message per line on stdin/stdout (the MCP stdio transport); logs never go to stdout. The protocol is
//! `mcp_rpc`, the tool list is `native_tools`; this file is the stdio loop and the lazily built engine.
use std::cell::RefCell;
use std::ffi::OsString;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::mcp_rpc::{self, ToolHost, MAX_FRAME};
use super::protocol::Call;
use super::{context, native_tools, workspace, Aether, AetherEvent, ToolOutcome, READ_ONLY_TOOLS};
use crate::assistant::{Assistant, Limits};
use crate::monitor::Monitor;
use crate::observer::capture::Roots;
use crate::observer::data_root::DataRoot;
use crate::observer::headless::{Config, Headless};
use crate::persistence::{AutonomySettings, Memory};

pub const FLAG: &str = "--mcp-serve";

/// Chat- and UI-scoped tools have no active conversation or TUI in standalone `--mcp-serve`.
const CHAT_ONLY_TOOLS: &[&str] = &[
    super::purpose::TOOL,
    super::purpose::RECORD_TOOL,
    super::visible_context::TOOL,
    super::chat_history::TOOL,
    "conversation_recall",
];

fn standalone_tools() -> Vec<Value> {
    native_tools::tools()
        .into_iter()
        .filter(|t| t["name"].as_str().is_none_or(|name| !CHAT_ONLY_TOOLS.contains(&name)))
        .collect()
}

type Built = Result<(Arc<Aether>, Headless, PathBuf), String>;

/// The spike's tools: the engine is built on the first call, while the client initializes.
struct Spike {
    born: Instant,
    log: Option<PathBuf>,
    ready_rx: mpsc::Receiver<Built>,
    engine: RefCell<Option<Built>>,
}

impl Spike {
    fn ready(&self) {
        let mut engine = self.engine.borrow_mut();
        if engine.is_none() {
            let built = self.ready_rx.recv().unwrap_or_else(|_| Err("el motor no arrancó".into()));
            let events = built.as_ref().ok().map(|(aether, _, _)| aether.assistant.events().len());
            note(&self.log, json!({"event": "ready", "ms": self.born.elapsed().as_millis() as u64, "events": events, "error": built.as_ref().err()}));
            *engine = Some(built);
        }
    }
}

impl ToolHost for Spike {
    fn tools(&self) -> Vec<Value> { standalone_tools() }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        self.ready();
        let started = Instant::now();
        let (text, is_error) = match self.engine.borrow().as_ref() {
            Some(Ok((aether, _, _))) => call(aether, name, args),
            Some(Err(why)) => (format!("AETHER no pudo arrancar su observador: {why}"), true),
            None => ("AETHER no está listo".into(), true),
        };
        note(&self.log, json!({"event": "call", "tool": name, "ms": started.elapsed().as_millis() as u64, "bytes": text.len(), "error": is_error}));
        (text, is_error)
    }
}

/// `--mcp-serve --root <folder>`: serves until stdin closes. Returns the process exit code.
pub fn main(args: &[OsString]) -> i32 {
    let root = match args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)) {
        Some(root) => PathBuf::from(root),
        None => std::env::current_dir().unwrap_or_default(),
    };
    let root = std::path::absolute(&root).unwrap_or(root);
    // The engine starts while the client initializes; a call waits for it.
    let (ready_tx, ready_rx) = mpsc::channel();
    let build_root = root.clone();
    std::thread::spawn(move || { let _ = ready_tx.send(build(&build_root)); });
    let host = Spike { born: Instant::now(), log: std::env::var_os("AETHER_MCP_LOG").map(PathBuf::from), ready_rx, engine: RefCell::new(None) };

    let stdin = std::io::stdin();
    let mut input = std::io::BufReader::new(stdin.lock());
    let mut stdout = std::io::stdout();
    let mut line = Vec::new();
    'serve: loop {
        line.clear();
        match (&mut input).take(MAX_FRAME as u64 + 1).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if line.len() > MAX_FRAME => break,
            Ok(_) => {}
        }
        let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
        for response in mcp_rpc::handle(&host, &message) {
            if writeln!(stdout, "{response}").and_then(|()| stdout.flush()).is_err() { break 'serve; }
        }
    }
    if let Some(Ok((_, headless, scratch))) = host.engine.into_inner() {
        headless.stop();
        let _ = std::fs::remove_dir_all(scratch);
    }
    0
}

/// One tool call through the engine's own gate. Only read-only tools are served; read-only access is on as a second guard.
fn call(aether: &Aether, name: &str, args: Value) -> (String, bool) {
    if CHAT_ONLY_TOOLS.contains(&name) {
        return (format!("{name}: esta herramienta solo está disponible dentro de una conversación de Aether"), true);
    }
    if !READ_ONLY_TOOLS.contains(&name) {
        return (format!("{name}: este servidor solo sirve herramientas de lectura"), true);
    }
    match aether.dispatch_call(&Call { tool: name.to_owned(), args }, "", None, None, context::TOOL_RESULT_BYTES.saturating_sub(128), None) {
        ToolOutcome::Result(text) => (text, false),
        ToolOutcome::Ask(text) => (format!("la herramienta pidió una confirmación que este servidor no puede dar: {text}"), true),
    }
}

/// The engine as `eval_live` builds it: the real agent stores, an in-memory AETHER memory rooted at `root`, read-only access on.
fn build(root: &Path) -> Built {
    let scratch = std::env::temp_dir().join(format!("aether-mcp-{}", uuid::Uuid::new_v4()));
    let dir = |name: &str| -> Result<PathBuf, String> {
        let path = scratch.join(name);
        std::fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    };
    let data_root = DataRoot::new(dir("data")?).map_err(|_| "la carpeta de datos debe ser absoluta".to_owned())?;
    let headless = Headless::start(&data_root, Config {
        addr: "127.0.0.1:0".into(),
        roots: Roots { claude: crate::tailer::claude_projects_dir(), agy: crate::agy_watcher::default_roots(), codex: vec![dir("codex")?], pi: crate::pi_watcher::default_roots() },
        capture_text: true,
        usage_pollers: false,
        opencode: false,
    })?;
    let memory = Arc::new(Memory::open_in_memory()?);
    memory.set_settings(&AutonomySettings::default(), 1).map_err(|e| e.to_string())?;
    memory.aether_add_root(&root.to_string_lossy(), 1).map_err(|e| e.to_string())?;
    let assistant = Arc::new(Assistant::new(headless.events_arc(), Arc::new(crate::assistant_claude::ClaudeProvider::detect()), None, Limits::from_env()));
    assistant.set_memory(memory);
    let aether = Aether::for_host(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_: &AetherEvent| {}), Arc::new(workspace::SystemRunner), Duration::from_secs(60), super::HostAccess::Inspector);
    Ok((aether, headless, scratch))
}

fn note(log: &Option<PathBuf>, row: Value) {
    let Some(path) = log else { return };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{row}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::EventStore;

    #[test]
    fn standalone_mcp_serve_excludes_and_refuses_chat_only_and_mutating_tools() {
        let names: Vec<String> = standalone_tools()
            .into_iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect();
        for excluded in ["purpose_read", "purpose_record", "ui_read", "chat_history", "conversation_recall"] {
            assert!(!names.iter().any(|n| n == excluded), "{excluded} must not be advertised in standalone --mcp-serve");
        }
        assert!(names.iter().any(|n| n == "read_file") && names.iter().any(|n| n == "git_status"));

        struct Dummy;
        impl crate::assistant::Provider for Dummy {
            fn name(&self) -> &'static str { "claude" }
            fn model(&self) -> String { "dummy".into() }
            fn readiness(&self) -> Result<(), String> { Ok(()) }
            fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
                unreachable!()
            }
        }
        let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(8)), Arc::new(Dummy), None, Limits::default()));
        let aether = Aether::for_host(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_: &AetherEvent| {}), Arc::new(workspace::SystemRunner), Duration::from_secs(1), super::super::HostAccess::Inspector);
        assert!(aether.read_only_host());
        for excluded in ["purpose_read", "purpose_record", "ui_read", "chat_history", "conversation_recall"] {
            let (msg, err) = call(&aether, excluded, json!({}));
            assert!(err && msg.contains("conversación de Aether"), "{excluded}: {msg}");
        }
        let (msg, err) = call(&aether, "create_project", json!({"name": "demo"}));
        assert!(err && msg.contains("solo sirve herramientas de lectura"), "{msg}");
    }
}
