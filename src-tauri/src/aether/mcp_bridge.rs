//! The MCP bridge (odd/tasks/aether-mcp-native.md T1): the MCP server runs inside the engine that owns the turn, and
//! `aether-tui --mcp-bridge --pipe <label> --token <token>` relays the CLI's stdio to it over the observer's local IPC.
//!
//! Wire protocol over a handshaken, peer-user-checked `Session`, strictly lock-step (every reply is read before the next request):
//!
//! | client -> engine | engine -> client |
//! |---|---|
//! | `Auth { token }` (first frame) | `AuthOk`, or the connection is dropped with nothing echoed |
//! | `Line { text }` (one JSON-RPC line from stdin) | `Lines { lines }` (what `mcp_rpc::handle` returned, one per string) |
//! | `Batch { texts }` (several of those lines) | one `Lines` per text, in order: each answer keeps a frame of its own, so several large results never add up to more than a frame holds |
//!
//! The IPC authenticates the peer user only; the per-turn token is what ties a connection to this turn. The engine
//! side serves one connection at a time: a second client waits for the first to leave (Windows: `WaitNamedPipe` up to
//! its connect deadline; Unix: the socket backlog) and is served afterwards. The host call never needs the engine's
//! turn lock: it only gets an `Arc<dyn ToolHost + Send + Sync>`.
use super::mcp_rpc::{self, ToolHost};
use crate::observer::ipc::{self, IpcStream, LocalIpcEndpoint};
use crate::observer::protocol::Session;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Helper-mode flag of `aether-tui`.
pub const FLAG: &str = "--mcp-bridge";

/// Accept deadline of the engine side: bounded so an idle read notices `stop` quickly even without `wake`.
const POLL: Duration = Duration::from_millis(50);
/// Pause after a failed accept, so a persistent error cannot become a busy loop.
const PACE: Duration = Duration::from_millis(10);
const RESET_ATTEMPTS: u32 = 3;
/// A connection that has not authenticated within this long is dropped, so it cannot hold the single slot.
const AUTH_WINDOW: Duration = Duration::from_secs(5);
/// Connect and IO deadline of the client side.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest the client waits for the engine to answer one line (a tool call can run for a while).
const CALL_PATIENCE: Duration = Duration::from_secs(30 * 60);
/// The JSON-RPC error code and text of an engine that cannot be reached. Carries no label and no token.
const UNAVAILABLE_CODE: i64 = -32000;
const UNAVAILABLE_TEXT: &str = "AETHER no está disponible";
/// Maximum read-only requests coalesced into a single parallel batch on the stdio relay.
const MAX_RELAY_BATCH: usize = 16;
/// Brief coalesce window on the stdio relay so back-to-back parallel read-only tool calls batch together.
const RELAY_COALESCE: Duration = Duration::from_millis(3);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum ClientMsg { Auth { token: String }, Line { text: String }, Batch { texts: Vec<String> } }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum ServerMsg { AuthOk, Lines { lines: Vec<String> } }

/// True only for JSON-RPC `tools/call` requests targeting a read-only AETHER tool, which are safe to run in parallel.
fn is_parallel_read_only(message: &Value) -> bool {
    message.get("id").is_some_and(|id| !id.is_null())
        && message["method"].as_str() == Some("tools/call")
        && message["params"]["name"].as_str().is_some_and(|name| super::READ_ONLY_TOOLS.contains(&name))
}

fn is_parallel_read_only_line(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_ok_and(|message| is_parallel_read_only(&message))
}

/// Equality of two byte strings whose running time does not depend on where they first differ.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    std::hint::black_box(diff) == 0
}

/// A per-turn secret: 256 bits from two random UUIDs, as 64 hex digits.
pub(crate) fn new_token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// A short endpoint label (`aether-mcp-<12 hex>`): Unix socket paths are length-limited.
pub(crate) fn new_label() -> String {
    format!("aether-mcp-{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// The `--mcp-config` JSON that makes the CLI spawn the bridge. The token travels only in the argument vector.
pub(crate) fn mcp_config(exe: &Path, label: &str, token: &str) -> Value {
    json!({"mcpServers": {mcp_rpc::SERVER_NAME: {
        "command": exe.to_string_lossy(),
        "args": [FLAG, "--pipe", label, "--token", token],
    }}})
}

/// A stream whose idle reads outlive the IPC's own deadline. The endpoint's deadline (short, so `stop` is noticed)
/// would otherwise end a session while the model thinks; a timed-out read has transferred nothing, so it is retried
/// until `stop`, the patience, or (before authentication) the auth window runs out.
struct Patient {
    inner: IpcStream,
    stop: Arc<AtomicBool>,
    authed: Arc<AtomicBool>,
    patience: Duration,
    started: Instant,
}
impl Read for Patient {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let call = Instant::now();
        loop {
            // Checked before every read, not only after a timed-out one: a peer that trickles a byte at a time never
            // times out, and would otherwise hold the single slot (and `stop`) for as long as it likes.
            if self.stop.load(Ordering::SeqCst) || (!self.authed.load(Ordering::SeqCst) && self.started.elapsed() >= AUTH_WINDOW) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match self.inner.read(out) {
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                    let unauthenticated_too_long = !self.authed.load(Ordering::SeqCst) && self.started.elapsed() >= AUTH_WINDOW;
                    if self.stop.load(Ordering::SeqCst) || unauthenticated_too_long || call.elapsed() >= self.patience { return Err(e); }
                }
                other => return other,
            }
        }
    }
}
impl Write for Patient {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> { self.inner.write(data) }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

/// How far the relay process got with the engine: what tells a relay that never ran from one that ran and was refused.
#[derive(Default)]
pub(crate) struct Reach(AtomicU8);
impl Reach {
    const CONNECTED: u8 = 1;
    const AUTHENTICATED: u8 = 2;
    fn mark(&self, step: u8) { self.0.fetch_max(step, Ordering::SeqCst); }
    /// Some process opened the turn's endpoint.
    pub(crate) fn connected(&self) -> bool { self.0.load(Ordering::SeqCst) >= Self::CONNECTED }
    /// That process also proved it holds the turn's token.
    pub(crate) fn authenticated(&self) -> bool { self.0.load(Ordering::SeqCst) >= Self::AUTHENTICATED }
}

/// [`serve_watched`] for a caller that does not ask how far the relay got.
#[cfg(test)]
pub(crate) fn serve(label: &str, token: &str, host: Arc<dyn ToolHost + Send + Sync>, stop: Arc<AtomicBool>) -> io::Result<std::thread::JoinHandle<()>> {
    serve_watched(label, token, host, stop, Arc::default())
}

/// Binds `label` now (a bind error is the caller's) and serves the bridge on a thread until `stop` is set. One
/// connection at a time; a connection that fails authentication is dropped without touching `host`. The label is
/// released when the thread ends (immediately when [`wake`] follows setting `stop`). `reach` keeps the furthest step.
pub(crate) fn serve_watched(label: &str, token: &str, host: Arc<dyn ToolHost + Send + Sync>, stop: Arc<AtomicBool>, reach: Arc<Reach>) -> io::Result<std::thread::JoinHandle<()>> {
    if token.is_empty() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "the bridge needs a token")); }
    let mut endpoint = ipc::bind(label, None)?;
    let token = token.to_owned();
    std::thread::Builder::new().name("aether-mcp-bridge".into()).spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            match endpoint.accept(POLL) {
                Ok(stream) => {
                    if stop.load(Ordering::SeqCst) { break; }
                    reach.mark(Reach::CONNECTED);
                    converse(stream, &token, &*host, &stop, &reach);
                    if stop.load(Ordering::SeqCst) || reset(&mut endpoint).is_err() { break; }
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {}
                Err(_) => {
                    if stop.load(Ordering::SeqCst) || reset(&mut endpoint).is_err() { break; }
                    std::thread::sleep(PACE);
                }
            }
        }
    })
}

/// Wakes a bridge thread blocked in `accept(POLL)` after `stop` has been set so `join()` does not wait out `POLL`.
/// Best-effort: if the server already exited or is unwinding a connection, the short connect returns harmlessly.
pub(crate) fn wake(label: &str) {
    let _ = IpcStream::connect(label, Duration::from_millis(10));
}

fn reset(endpoint: &mut LocalIpcEndpoint) -> io::Result<()> {
    let mut result = endpoint.reset();
    for _ in 1..RESET_ATTEMPTS {
        if result.is_ok() { break; }
        std::thread::sleep(PACE);
        result = endpoint.reset();
    }
    result
}

fn handle_one(host: &dyn ToolHost, text: &str) -> Result<Vec<String>, ()> {
    match serde_json::from_str::<Value>(text) {
        Ok(message) => {
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mcp_rpc::handle(host, &message)));
            let Ok(out) = handled else { return Err(()) };
            Ok(out.iter().map(Value::to_string).collect())
        }
        Err(_) => Ok(Vec::new()), // not JSON: ignored
    }
}

/// Runs contiguous read-only `tools/call` items concurrently via `std::thread::scope` while preserving exact response
/// order and keeping every non-read-only or control request strictly serialized.
fn handle_batch(host: &(dyn ToolHost + Send + Sync), texts: &[String]) -> Result<Vec<Vec<String>>, ()> {
    let parsed: Vec<Option<Value>> = texts.iter().map(|t| serde_json::from_str::<Value>(t).ok()).collect();
    let mut groups: Vec<Vec<String>> = Vec::with_capacity(texts.len());
    let mut i = 0;
    while i < parsed.len() {
        if parsed[i].as_ref().is_some_and(is_parallel_read_only) {
            let mut end = i + 1;
            while end < parsed.len() && parsed[end].as_ref().is_some_and(is_parallel_read_only) {
                end += 1;
            }
            if end - i >= 2 {
                for chunk in parsed[i..end].chunks(MAX_RELAY_BATCH) {
                    let results: Vec<Result<Vec<String>, ()>> = std::thread::scope(|scope| {
                        let handles: Vec<_> = chunk.iter().map(|item| {
                            let message = item.as_ref().expect("checked parallel read-only message");
                            scope.spawn(move || {
                                let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mcp_rpc::handle(host, message)));
                                let Ok(out) = handled else { return Err(()) };
                                Ok(out.iter().map(Value::to_string).collect())
                            })
                        }).collect();
                        handles.into_iter().map(|h| h.join().unwrap_or(Err(()))).collect()
                    });
                    for res in results { groups.push(res?); }
                }
                i = end;
                continue;
            }
        }
        match &parsed[i] {
            Some(message) => {
                let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mcp_rpc::handle(host, message)));
                let Ok(out) = handled else { return Err(()) };
                groups.push(out.iter().map(Value::to_string).collect());
            }
            None => groups.push(Vec::new()),
        }
        i += 1;
    }
    Ok(groups)
}

/// One connection, from handshake to the end of the stream. Every failure just ends it.
fn converse(stream: IpcStream, token: &str, host: &(dyn ToolHost + Send + Sync), stop: &Arc<AtomicBool>, reach: &Reach) {
    let authed = Arc::new(AtomicBool::new(false));
    let patient = Patient { inner: stream, stop: stop.clone(), authed: authed.clone(), patience: Duration::from_secs(24 * 3600), started: Instant::now() };
    let Ok(mut session) = Session::accept(patient, |p: &Patient| p.inner.verify_peer_user()) else { return };
    match session.read::<ClientMsg>() {
        Ok(ClientMsg::Auth { token: given }) if constant_time_eq(given.as_bytes(), token.as_bytes()) => {}
        _ => return, // wrong token or a line before auth: nothing is echoed and the host is never called
    }
    authed.store(true, Ordering::SeqCst);
    reach.mark(Reach::AUTHENTICATED);
    if session.write(&ServerMsg::AuthOk).is_err() { return; }
    while !stop.load(Ordering::SeqCst) {
        match session.read::<ClientMsg>() {
            Ok(ClientMsg::Line { text }) => {
                let Ok(lines) = handle_one(host, &text) else { return };
                if session.write(&ServerMsg::Lines { lines }).is_err() { return; }
            }
            Ok(ClientMsg::Batch { texts }) => {
                let Ok(groups) = handle_batch(host, &texts) else { return };
                for lines in groups {
                    if session.write(&ServerMsg::Lines { lines }).is_err() { return; }
                }
            }
            _ => return,
        }
    }
}

/// The client end of one authenticated bridge connection.
pub(crate) struct Client { session: Session<Patient> }
impl Client {
    pub(crate) fn connect(label: &str, token: &str, timeout: Duration) -> io::Result<Self> {
        let patient = Patient {
            inner: IpcStream::connect(label, timeout)?,
            stop: Arc::new(AtomicBool::new(false)),
            authed: Arc::new(AtomicBool::new(true)),
            patience: CALL_PATIENCE,
            started: Instant::now(),
        };
        let mut session = Session::connect(patient, |p: &Patient| p.inner.verify_peer_user())?;
        session.write(&ClientMsg::Auth { token: token.to_owned() })?;
        match session.read::<ServerMsg>()? {
            ServerMsg::AuthOk => Ok(Self { session }),
            ServerMsg::Lines { .. } => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
        }
    }

    /// Sends one stdin line and returns the lines the engine wants written to stdout.
    pub(crate) fn exchange(&mut self, line: &str) -> io::Result<Vec<String>> {
        self.session.write(&ClientMsg::Line { text: line.to_owned() })?;
        match self.session.read::<ServerMsg>()? {
            ServerMsg::Lines { lines } => Ok(lines),
            ServerMsg::AuthOk => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
        }
    }

    /// Sends a batch of lines and returns one reply group per input line, in order.
    /// Contiguous read-only `tools/call` lines execute concurrently on the engine side.
    pub(crate) fn exchange_batch(&mut self, lines: &[String]) -> io::Result<Vec<Vec<String>>> {
        if lines.is_empty() { return Ok(Vec::new()); }
        // Escaped, a line can take twice its bytes in the frame. What would not fit together goes one by one.
        if lines.len() == 1 || lines.iter().map(|line| line.len() * 2 + 8).sum::<usize>() > mcp_rpc::MAX_FRAME / 2 {
            return lines.iter().map(|line| self.exchange(line)).collect();
        }
        self.session.write(&ClientMsg::Batch { texts: lines.to_vec() })?;
        lines.iter().map(|_| match self.session.read::<ServerMsg>()? {
            ServerMsg::Lines { lines } => Ok(lines),
            ServerMsg::AuthOk => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
        }).collect()
    }
}

/// Exactly `--pipe <label> --token <token>`, each once, in either order.
fn parse_args(args: &[OsString]) -> Option<(String, String)> {
    let (mut pipe, mut token) = (None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let slot = match flag.to_str()? {
            "--pipe" => &mut pipe,
            "--token" => &mut token,
            _ => return None,
        };
        if slot.is_some() { return None; }
        *slot = Some(it.next()?.to_str()?.to_owned());
    }
    Some((pipe?, token?))
}

/// Entry of `aether-tui --mcp-bridge ...`: relays stdin/stdout to the engine. Exit code: 0 on stdin EOF, 1 when the
/// engine is unavailable or a line is too long, 2 for bad arguments (the message never names the values).
pub fn main(args: &[OsString]) -> i32 {
    let Some((label, token)) = parse_args(args) else {
        eprintln!("aether-mcp-bridge: uso: {FLAG} --pipe <nombre> --token <token>");
        return 2;
    };
    let stdout = io::stdout();
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let spawned = std::thread::Builder::new().name("aether-mcp-stdin".into()).spawn(move || {
        let mut reader = io::BufReader::new(io::stdin());
        loop {
            let next = read_line(&mut reader);
            let done = matches!(&next, Ok(None) | Err(_));
            if tx.send(next).is_err() || done { break; }
        }
    });
    if spawned.is_ok() {
        relay_channel(rx, stdout.lock(), || Client::connect(&label, &token, CONNECT_TIMEOUT))
    } else {
        relay(io::stdin().lock(), stdout.lock(), || Client::connect(&label, &token, CONNECT_TIMEOUT))
    }
}

/// Relays lines from `rx` to the engine, coalescing already-buffered read-only `tools/call` lines into one parallel
/// batch without adding any wait for single requests.
fn relay_channel(
    rx: std::sync::mpsc::Receiver<io::Result<Option<String>>>,
    mut output: impl Write,
    connect: impl FnOnce() -> io::Result<Client>,
) -> i32 {
    let mut connect = Some(connect);
    let mut client: Option<Client> = None;
    let mut queued: Option<io::Result<Option<String>>> = None;
    loop {
        let next = match queued.take() {
            Some(item) => item,
            None => match rx.recv() {
                Ok(item) => item,
                Err(_) => return 0,
            },
        };
        let line = match next {
            Ok(Some(line)) => line,
            Ok(None) => return 0,
            Err(_) => return 1,
        };
        let mut batch = vec![line];
        if is_parallel_read_only_line(&batch[0]) {
            let deadline = Instant::now() + RELAY_COALESCE;
            while batch.len() < MAX_RELAY_BATCH {
                let polled = match rx.try_recv() {
                    Ok(item) => Ok(item),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        let left = deadline.saturating_duration_since(Instant::now());
                        if left.is_zero() { Err(()) } else { rx.recv_timeout(left).map_err(|_| ()) }
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(()),
                };
                match polled {
                    Ok(Ok(Some(more))) if is_parallel_read_only_line(&more) => batch.push(more),
                    Ok(other) => { queued = Some(other); break; }
                    Err(()) => break,
                }
            }
        }
        let exchanged = match &mut client {
            Some(client) => client.exchange_batch(&batch),
            None => match connect.take() {
                Some(connect) => connect().and_then(|fresh| client.insert(fresh).exchange_batch(&batch)),
                None => Err(io::Error::from(io::ErrorKind::NotConnected)),
            },
        };
        match exchanged {
            Ok(groups) => {
                for lines in groups {
                    for text in lines {
                        if writeln!(output, "{text}").is_err() { return 1; }
                    }
                }
                if output.flush().is_err() { return 1; }
            }
            Err(_) => {
                for item in &batch {
                    if let Some(id) = serde_json::from_str::<Value>(item).ok().and_then(|m| m.get("id").filter(|id| !id.is_null()).cloned()) {
                        let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": UNAVAILABLE_CODE, "message": UNAVAILABLE_TEXT}});
                        let _ = writeln!(output, "{error}");
                    }
                }
                let _ = output.flush();
                return 1;
            }
        }
    }
}

/// The relay itself: one line in, the engine's lines out, in order. The engine is connected on the first line, so an
/// unreachable engine can answer the request that is waiting.
fn relay(mut input: impl BufRead, mut output: impl Write, connect: impl FnOnce() -> io::Result<Client>) -> i32 {
    let mut connect = Some(connect);
    let mut client: Option<Client> = None;
    loop {
        let line = match read_line(&mut input) {
            Ok(Some(line)) => line,
            Ok(None) => return 0,
            Err(_) => return 1,
        };
        let exchanged = match &mut client {
            Some(client) => client.exchange(&line),
            None => match connect.take() {
                Some(connect) => connect().and_then(|fresh| client.insert(fresh).exchange(&line)),
                None => Err(io::Error::from(io::ErrorKind::NotConnected)),
            },
        };
        match exchanged {
            Ok(lines) => {
                for text in lines {
                    if writeln!(output, "{text}").is_err() { return 1; }
                }
                if output.flush().is_err() { return 1; }
            }
            Err(_) => {
                if let Some(id) = serde_json::from_str::<Value>(&line).ok().and_then(|m| m.get("id").filter(|id| !id.is_null()).cloned()) {
                    let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": UNAVAILABLE_CODE, "message": UNAVAILABLE_TEXT}});
                    let _ = writeln!(output, "{error}").and_then(|_| output.flush());
                }
                return 1;
            }
        }
    }
}

/// The next non-blank line, `None` at EOF; a line longer than `MAX_FRAME` (or not UTF-8) is an error that ends the relay.
fn read_line(input: &mut impl BufRead) -> io::Result<Option<String>> {
    loop {
        let mut raw = Vec::new();
        let read = input.by_ref().take(mcp_rpc::MAX_FRAME as u64 + 1).read_until(b'\n', &mut raw)?;
        if read == 0 { return Ok(None); }
        if raw.last() == Some(&b'\n') { raw.pop(); }
        if raw.last() == Some(&b'\r') { raw.pop(); }
        if raw.len() > mcp_rpc::MAX_FRAME { return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long")); }
        let text = String::from_utf8(raw).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "line is not UTF-8"))?;
        if !text.trim().is_empty() { return Ok(Some(text)); }
    }
}

#[cfg(test)]
mod tests;
