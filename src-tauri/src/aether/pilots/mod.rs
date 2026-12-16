//! Local protocol experiments, deliberately not selectable as a live provider.
//! Only deterministic fixture code can be launched. Never accept a user command,
//! account, workspace, environment override or real bridge in this harness.
use super::lease::{Key, Slot};
use crate::assistant::usage::Usage;
use crate::opencode_process::PersistentChild;
use serde_json::{json, Value};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod codex;
mod agy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    LocalHandoff, // Before any prompt; use the existing per-turn runner.
    Uncertain,    // A prompt may have reached the child. Reconcile, do not retry.
    Busy,
}

type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, Default)]
struct Sample {
    text: String,
    warm: bool,
    setup: Option<u64>,
    resume: Option<u64>,
    first: Option<u64>,
    total: u64,
    input: Option<u64>,
    cached: Option<u64>,
    output: Option<u64>,
}

#[derive(Default)]
struct Pilot {
    slot: Arc<Slot<Peer>>,
}

struct Peer {
    used_sessions: Vec<String>,
    totals: Usage,
    child: PersistentChild,
    session: String,
    next_id: u64,
}

fn key() -> Key {
    Key { chat: "local".into(), provider: "codex-fixture".into(), scope: 1 }
}

// Each peer owns a child; dropping the lease on error closes its process tree.
// Limit all reads, not just text: a stream of unrelated control frames must end.
struct Exchange {
    start: Instant,
    deadline: Instant,
    remaining: usize,
    failure: Failure,
    sample: Sample,
}

impl Exchange {
    fn new() -> Self {
        let start = Instant::now();
        Self { start, deadline: start + Duration::from_secs(5), remaining: 128,
            failure: Failure::LocalHandoff, sample: Sample::default() }
    }

    fn us(&self) -> u64 { self.start.elapsed().as_micros() as u64 }

    fn dispatch(&mut self) {
        self.failure = Failure::Uncertain;
        self.deadline = Instant::now() + Duration::from_secs(2);
    }

    fn text(&mut self, delta: &str) -> Result<()> {
        if self.sample.text.len() + delta.len() > 8192 { return Err(self.failure); }
        let now = self.us();
        if !delta.trim().is_empty() { self.sample.first.get_or_insert(now); }
        self.sample.text.push_str(delta);
        Ok(())
    }

    fn finish(mut self) -> Result<Sample> {
        if self.sample.first.is_none() { return Err(self.failure); }
        self.sample.total = self.us();
        Ok(self.sample)
    }
}

impl Peer {
    fn spawn(script: &'static str) -> Result<Self> {
        let node = std::env::var_os("PATH")
            .and_then(|paths| std::env::split_paths(&paths).find_map(|dir| {
                let candidate = dir.join(if cfg!(windows) { "node.exe" } else { "node" });
                candidate.is_file().then_some(candidate)
            }))
            .unwrap_or_else(|| std::path::PathBuf::from("node"));
        let mut command = Command::new(node);
        command.env_clear().args(["-e", script]);
        // Windows needs SystemRoot to load system libraries. No provider home.
        if let Some(root) = std::env::var_os("SystemRoot") { command.env("SystemRoot", root); }
        let child = PersistentChild::spawn(command).map_err(|_| Failure::LocalHandoff)?;
        Ok(Self { child, used_sessions: Vec::new(), totals: Usage::default(), session: String::new(), next_id: 0 })
    }

    fn send(&mut self, mut message: Value, x: &Exchange) -> Result<()> {
        message["jsonrpc"] = json!("2.0");
        let bytes = message.to_string();
        if bytes.len() > 4096 { return Err(x.failure); }
        self.child.write_line(bytes.as_bytes()).map_err(|_| x.failure)
    }

    fn request(&mut self, method: &str, params: Value, x: &Exchange) -> Result<u64> {
        self.next_id = self.next_id.checked_add(1).ok_or(x.failure)?;
        self.send(json!({"id":self.next_id,"method":method,"params":params}), x)?;
        Ok(self.next_id)
    }

    fn read(&self, x: &mut Exchange) -> Result<Value> {
        x.remaining = x.remaining.checked_sub(1).ok_or(x.failure)?;
        let left = x.deadline.checked_duration_since(Instant::now()).ok_or(x.failure)?;
        let bytes = self.child.recv_line(left).map_err(|_| x.failure)?;
        if bytes.len() > 32_768 { return Err(x.failure); }
        serde_json::from_slice(&bytes).map_err(|_| x.failure)
    }

    fn rpc(&mut self, method: &str, params: Value, x: &mut Exchange) -> Result<Value> {
        let id = self.request(method, params, x)?;
        loop {
            let msg = self.read(x)?;
            // Replay during load, including old tool calls, has no dispatch path.
            if msg.get("method").is_none() && msg["id"] == id {
                return msg.get("result").cloned().ok_or(x.failure);
            }
        }
    }
}
