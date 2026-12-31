//! The MCP bridge (odd/tasks/aether-mcp-native.md T1): the MCP server runs inside the engine that owns the turn, and
//! `aether-tui --mcp-bridge --pipe <label> --token-file <private-path>` relays the CLI's stdio to it over the observer's local IPC.
//!
//! Wire protocol over a handshaken, peer-user-checked `Session`:
//!
//! | client -> engine | engine -> client |
//! |---|---|
//! | `Auth { token }` (first frame) | `AuthOk`, or the connection is dropped with nothing echoed |
//! | `Line { text }` (one JSON-RPC line from stdin) | `Lines { lines }` (what `mcp_rpc::handle` returned, one per string) |
//! | `Batch { texts }` (several of those lines) | one `Lines` per text, in order: each answer keeps a frame of its own, so several large results never add up to more than a frame holds |
//! | `Submit { texts, wait_ms }` (read-only `tools/call` lines) | `Ready { count, in_flight }` followed by `count` separate `Lines` frames as calls complete, without blocking behind slower siblings |
//! | `Poll { wait_ms }` (check/wait for in-flight completions) | `Ready { count, in_flight }` followed by `count` separate `Lines` frames |
//!
//! The IPC authenticates the peer user only; the per-turn token is what ties a connection to this bridge. The engine
//! side serves up to [`MAX_CONCURRENT_RELAYS`] connections concurrently on tracked worker threads (warm multi-thread
//! providers such as `codex app-server` spawn one stdio relay per live thread against a single persistent bridge);
//! additional clients wait until a slot frees up. Each connection is independently peer-user-checked and authenticated
//! against the 256-bit secret within [`AUTH_WINDOW`]. The host call never needs the engine's turn lock: it only gets
//! an `Arc<dyn ToolHost + Send + Sync>`.
use super::mcp_rpc::{self, ToolHost};
use crate::observer::ipc::{self, IpcStream, LocalIpcEndpoint};
use crate::observer::protocol::Session;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Helper-mode flag of `aether-tui`.
pub const FLAG: &str = "--mcp-bridge";

/// Accept deadline of the engine side: bounded so an idle read notices `stop` quickly even without `wake`.
const POLL: Duration = Duration::from_millis(50);
/// Pause after a failed accept, so a persistent error cannot become a busy loop.
const PACE: Duration = Duration::from_millis(10);
const RESET_ATTEMPTS: u32 = 3;
/// A connection that has not authenticated within this long is dropped, so it cannot hold a relay slot.
const AUTH_WINDOW: Duration = Duration::from_secs(5);
/// Maximum simultaneous relay connections served by one bridge endpoint at a time.
pub(crate) const MAX_CONCURRENT_RELAYS: usize = 8;
/// Connect and IO deadline of the client side.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest the client waits for the engine to answer one line (a tool call can run for a while).
const CALL_PATIENCE: Duration = Duration::from_secs(30 * 60);
/// The JSON-RPC error code and text of an engine that cannot be reached. Carries no label and no token.
const UNAVAILABLE_CODE: i64 = -32000;
const UNAVAILABLE_TEXT: &str = "AETHER no está disponible";
/// Maximum read-only requests coalesced into a single parallel batch or held concurrently in flight.
const MAX_RELAY_BATCH: usize = 16;
/// Stdin reader buffer capacity on the stdio relay so a multi-call burst lands in one OS read.
const STDIN_BUF_CAPACITY: usize = 64 * 1024;
/// Brief completion wait on `Submit` so fast solitary read-only calls finish in one round-trip
/// without stalling staggered sibling calls arriving on stdin.
const SUBMIT_WAIT_MS: u32 = 2;
/// Poll slice while read-only calls are in flight and stdin remains open for staggered calls.
const POLL_WAIT_MS: u32 = 5;
/// Poll slice while draining in-flight read-only calls at a mutating/control barrier or stdin EOF.
const BARRIER_WAIT_MS: u32 = 50;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum ClientMsg {
    Auth { token: String },
    Line { text: String },
    Batch { texts: Vec<String> },
    Submit { texts: Vec<String>, wait_ms: u32 },
    Poll { wait_ms: u32 },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum ServerMsg {
    AuthOk,
    Lines { lines: Vec<String> },
    Ready { count: usize, in_flight: usize },
}

/// Zero-copy for unescaped names, with no DOM for potentially large tool arguments.
#[derive(Deserialize)]
struct ReadOnlyParams<'a> {
    #[serde(borrow)]
    name: Cow<'a, str>,
}

#[derive(Deserialize)]
struct ReadOnlyProbe<'a> {
    id: Option<serde::de::IgnoredAny>,
    #[serde(borrow)]
    method: Cow<'a, str>,
    #[serde(borrow, deserialize_with = "object_params")]
    params: ReadOnlyParams<'a>,
}

// A derived struct also accepts positional arrays. Require a map just like the RPC dispatcher.
fn object_params<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ReadOnlyParams<'de>, D::Error> {
    struct Object;
    impl<'de> serde::de::Visitor<'de> for Object {
        type Value = ReadOnlyParams<'de>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("an object") }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
            ReadOnlyParams::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object)
}

/// True only for JSON-RPC `tools/call` requests targeting a read-only AETHER tool, which are safe to run in parallel.
fn is_parallel_read_only(message: &Value) -> bool {
    message.get("id").is_some_and(|id| !id.is_null())
        && message["method"].as_str() == Some("tools/call")
        && message["params"]["name"].as_str().is_some_and(|name| super::READ_ONLY_TOOLS.contains(&name))
}

fn is_parallel_read_only_line(text: &str) -> bool {
    text.trim_start().starts_with('{') && serde_json::from_str::<ReadOnlyProbe<'_>>(text).is_ok_and(|probe| {
        probe.id.is_some()
            && probe.method == "tools/call"
            && super::READ_ONLY_TOOLS.contains(&probe.params.name.as_ref())
    })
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

/// An owner-private short-lived handoff. The opaque path may appear in a CLI config; the secret never does.
pub(crate) struct SecretFile { path: PathBuf }
impl SecretFile {
    pub(crate) fn create(token: &str) -> io::Result<Self> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid bridge token"));
        }
        let path = private_temp_root()?.join(format!("aether-mcp-token-{}", uuid::Uuid::new_v4().simple()));
        let mut file = create_private_file(&path)?;
        if let Err(error) = file.write_all(token.as_bytes()) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path { &self.path }
}
impl Drop for SecretFile {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.path); }
}

/// Ignores relative temporary roots and, on Windows, UNC or mapped/network drives.
pub(crate) fn private_temp_root() -> io::Result<PathBuf> {
    let configured = std::env::temp_dir();
    if !configured.is_absolute() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "temporary root is not absolute")); }
    let configured_text = configured.to_string_lossy();
    if configured_text.starts_with("\\\\") || configured_text.starts_with("//") {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "network temporary root refused"));
    }
    #[cfg(unix)]
    let root = std::fs::canonicalize(configured)?;
    #[cfg(windows)]
    let root = configured;
    #[cfg(windows)]
    {
        use std::path::Component;
        use std::os::windows::ffi::OsStrExt;
        let drive_root = match root.components().next() {
            Some(Component::Prefix(prefix)) => PathBuf::from(format!("{}\\", prefix.as_os_str().to_string_lossy())),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "temporary root has no local drive")),
        };
        #[link(name = "kernel32")]
        unsafe extern "system" { fn GetDriveTypeW(root: *const u16) -> u32; }
        let wide: Vec<u16> = drive_root.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { GetDriveTypeW(wide.as_ptr()) } != 3 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "non-local temporary root refused"));
        }
    }
    Ok(root)
}

pub(crate) fn valid_token_file_path(path: &Path) -> bool {
    let Ok(root) = private_temp_root() else { return false };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else { return false };
    let nonce = name.strip_prefix("aether-mcp-token-").unwrap_or("");
    path.parent() == Some(root.as_path()) && nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

#[cfg(windows)]
fn create_private_file(path: &Path) -> io::Result<std::fs::File> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, RawHandle};
    #[repr(C)]
    struct SecurityAttributes { length: u32, descriptor: *mut c_void, inherit: i32 }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut c_void,
            create: u32, flags: u32, template: *mut c_void) -> *mut c_void;
    }
    let descriptor = crate::observer::windows_security::PrivatePipeDescriptor::current_user()?;
    let mut security = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor: descriptor.as_ptr() as *mut c_void, inherit: 0 };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // Exact FILE_WRITE_DATA plus the same query/sync rights allowed by PrivatePipeDescriptor.
    let handle = unsafe { CreateFileW(path.as_ptr(), 0x0012_0082, 0, (&mut security as *mut SecurityAttributes).cast(), 1, 0x0000_0100, std::ptr::null_mut()) };
    if handle as isize == -1 { return Err(io::Error::last_os_error()); }
    Ok(unsafe { std::fs::File::from_raw_handle(handle as RawHandle) })
}

#[cfg(windows)]
fn open_private_file_for_read(path: &Path) -> io::Result<std::fs::File> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut c_void,
            create: u32, flags: u32, template: *mut c_void) -> *mut c_void;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE.
    // Permit simultaneous readers and owner cleanup. Never follow a file reparse point.
    let handle = unsafe { CreateFileW(wide.as_ptr(), 0x0012_0081, 5, std::ptr::null_mut(), 3, 0x0020_0000, std::ptr::null_mut()) };
    if handle as isize == -1 { return Err(io::Error::last_os_error()); }
    let file = unsafe { std::fs::File::from_raw_handle(handle as RawHandle) };
    use std::os::windows::fs::MetadataExt;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "invalid token file"));
    }
    Ok(file)
}

#[cfg(unix)]
fn open_private_file_for_read(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.nlink() != 1 || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "invalid token file"));
    }
    Ok(file)
}

/// Reads the handoff without removing it; its owner controls the lifetime. Malformed or missing files fail closed.
pub(crate) fn read_token_file(path: &Path) -> io::Result<String> {
    if !valid_token_file_path(path) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid bridge token handoff path"));
    }
    let mut bytes = Vec::new();
    open_private_file_for_read(path)?.take(65).read_to_end(&mut bytes)?;
    if bytes.len() != 64 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid bridge token handoff"));
    }
    String::from_utf8(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid bridge token handoff"))
}

/// The `--mcp-config` JSON that makes a CLI spawn the bridge. Its arguments contain only the path to the private handoff.
pub(crate) fn mcp_config(exe: &Path, label: &str, token_file: &Path) -> Value {
    json!({"mcpServers": {mcp_rpc::SERVER_NAME: {
        "command": exe.to_string_lossy(),
        "args": [FLAG, "--pipe", label, "--token-file", token_file.to_string_lossy()],
    }}})
}

/// Combined shutdown signal checked by server connection loops: honors both the caller's `stop`
/// flag and a bridge-local shutdown flag set if the accept loop exits abnormally, so joining
/// connection threads can never hang even without mutating the caller's atomic.
#[derive(Clone)]
struct StopSignal {
    external: Arc<AtomicBool>,
    internal: Option<Arc<AtomicBool>>,
}

impl StopSignal {
    fn external_only(external: Arc<AtomicBool>) -> Self {
        Self { external, internal: None }
    }

    fn with_internal(external: Arc<AtomicBool>, internal: Arc<AtomicBool>) -> Self {
        Self { external, internal: Some(internal) }
    }

    fn is_set(&self) -> bool {
        self.external.load(Ordering::SeqCst)
            || self.internal.as_ref().is_some_and(|flag| flag.load(Ordering::SeqCst))
    }
}

/// A stream whose idle reads outlive the IPC's own deadline. The endpoint's deadline (short, so `stop` is noticed)
/// would otherwise end a session while the model thinks; a timed-out read has transferred nothing, so it is retried
/// until `stop`, the patience, or (before authentication) the auth window runs out.
struct Patient {
    inner: IpcStream,
    stop: StopSignal,
    authed: Arc<AtomicBool>,
    patience: Duration,
    started: Instant,
}
impl Read for Patient {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let call = Instant::now();
        loop {
            // Checked before every read, not only after a timed-out one: a peer that trickles a byte at a time never
            // times out, and would otherwise hold its relay slot (and `stop`) for as long as it likes.
            if self.stop.is_set() || (!self.authed.load(Ordering::SeqCst) && self.started.elapsed() >= AUTH_WINDOW) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match self.inner.read(out) {
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                    let unauthenticated_too_long = !self.authed.load(Ordering::SeqCst) && self.started.elapsed() >= AUTH_WINDOW;
                    if self.stop.is_set() || unauthenticated_too_long || call.elapsed() >= self.patience { return Err(e); }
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
pub(crate) struct Reach {
    step: AtomicU8,
    active_authenticated: AtomicUsize,
}
impl Reach {
    const CONNECTED: u8 = 1;
    const AUTHENTICATED: u8 = 2;
    fn mark(&self, step: u8) { self.step.fetch_max(step, Ordering::SeqCst); }
    fn enter_authenticated(&self) -> AuthLease<'_> {
        self.mark(Self::AUTHENTICATED);
        self.active_authenticated.fetch_add(1, Ordering::AcqRel);
        AuthLease(self)
    }
    /// Some process opened the turn's endpoint.
    pub(crate) fn connected(&self) -> bool { self.step.load(Ordering::SeqCst) >= Self::CONNECTED }
    /// That process also proved it holds the turn's token.
    pub(crate) fn authenticated(&self) -> bool { self.step.load(Ordering::SeqCst) >= Self::AUTHENTICATED }
    /// Number of currently live authenticated relay connections on this bridge.
    #[cfg(test)]
    pub(crate) fn active_authenticated(&self) -> usize { self.active_authenticated.load(Ordering::Acquire) }
}

struct AuthLease<'a>(&'a Reach);
impl Drop for AuthLease<'_> {
    fn drop(&mut self) {
        self.0.active_authenticated.fetch_sub(1, Ordering::AcqRel);
    }
}

/// [`serve_watched`] for a caller that does not ask how far the relay got.
#[cfg(test)]
pub(crate) fn serve(label: &str, token: &str, host: Arc<dyn ToolHost + Send + Sync>, stop: Arc<AtomicBool>) -> io::Result<std::thread::JoinHandle<()>> {
    serve_watched(label, token, host, stop, Arc::default())
}

fn reap_finished(workers: &mut Vec<std::thread::JoinHandle<()>>) {
    let mut i = 0;
    while i < workers.len() {
        if workers[i].is_finished() {
            let handle = workers.swap_remove(i);
            let _ = handle.join();
        } else {
            i += 1;
        }
    }
}

/// Binds `label` now (a bind error is the caller's) and serves the bridge on a thread until `stop` is set. Up to
/// [`MAX_CONCURRENT_RELAYS`] connections are served concurrently on tracked `"aether-mcp-conn"` threads, each
/// independently peer-user-checked and authenticated against `token`; a connection that fails authentication is
/// dropped without touching `host`. The label is released and every connection thread is joined before the serve
/// thread exits (promptly when [`wake`] follows setting `stop`). `reach` keeps the furthest step.
pub(crate) fn serve_watched(label: &str, token: &str, host: Arc<dyn ToolHost + Send + Sync>, stop: Arc<AtomicBool>, reach: Arc<Reach>) -> io::Result<std::thread::JoinHandle<()>> {
    if token.is_empty() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "the bridge needs a token")); }
    let mut endpoint = ipc::bind(label, None)?;
    let token = Arc::new(token.to_owned());
    std::thread::Builder::new().name("aether-mcp-bridge".into()).spawn(move || {
        let local_stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicUsize::new(0));
        let mut workers: Vec<std::thread::JoinHandle<()>> = Vec::new();
        while !stop.load(Ordering::SeqCst) {
            reap_finished(&mut workers);
            if active.load(Ordering::Acquire) >= MAX_CONCURRENT_RELAYS {
                std::thread::sleep(PACE);
                continue;
            }
            match endpoint.accept_concurrent(POLL) {
                Ok(stream) => {
                    if stop.load(Ordering::SeqCst) { break; }
                    reach.mark(Reach::CONNECTED);
                    active.fetch_add(1, Ordering::AcqRel);
                    let token_conn = Arc::clone(&token);
                    let host_conn = Arc::clone(&host);
                    let stop_conn = StopSignal::with_internal(Arc::clone(&stop), Arc::clone(&local_stop));
                    let reach_conn = Arc::clone(&reach);
                    let active_conn = Arc::clone(&active);
                    match std::thread::Builder::new().name("aether-mcp-conn".into()).spawn(move || {
                        struct ActiveGuard(Arc<AtomicUsize>);
                        impl Drop for ActiveGuard {
                            fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); }
                        }
                        let _guard = ActiveGuard(active_conn);
                        converse(stream, &token_conn, &host_conn, &stop_conn, &reach_conn);
                    }) {
                        Ok(handle) => workers.push(handle),
                        Err(_) => {
                            active.fetch_sub(1, Ordering::AcqRel);
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {}
                Err(_) => {
                    if stop.load(Ordering::SeqCst) || reset(&mut endpoint).is_err() { break; }
                    std::thread::sleep(PACE);
                }
            }
        }
        local_stop.store(true, Ordering::SeqCst);
        drop(endpoint);
        for handle in workers {
            let _ = handle.join();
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

fn list_changed_notification() -> Value {
    json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})
}

fn is_tools_call_request(message: &Value) -> bool {
    message.get("id").is_some() && message["method"].as_str() == Some("tools/call")
}

/// Checks `take_list_changed` after a `tools/call` completes so a plan/catalog flip caused during execution
/// is piggybacked on the response without requiring an extra `ping` round-trip.
fn dispatch_rpc(host: &dyn ToolHost, message: &Value) -> Result<Vec<String>, ()> {
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mcp_rpc::handle(host, message)));
    let Ok(mut out) = handled else { return Err(()) };
    if is_tools_call_request(message) && host.take_list_changed() {
        let already = out.iter().any(|m| m.get("method").and_then(Value::as_str) == Some("notifications/tools/list_changed"));
        if !already {
            out.insert(0, list_changed_notification());
        }
    }
    Ok(out.iter().map(Value::to_string).collect())
}

fn handle_one(host: &dyn ToolHost, text: &str) -> Result<Vec<String>, ()> {
    match serde_json::from_str::<Value>(text) {
        Ok(message) => dispatch_rpc(host, &message),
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
                    let mut chunk_groups = Vec::with_capacity(results.len());
                    for res in results { chunk_groups.push(res?); }
                    if host.take_list_changed() {
                        if let Some(last) = chunk_groups.last_mut() {
                            last.insert(0, list_changed_notification().to_string());
                        }
                    }
                    groups.extend(chunk_groups);
                }
                i = end;
                continue;
            }
        }
        match &parsed[i] {
            Some(message) => groups.push(dispatch_rpc(host, message)?),
            None => groups.push(Vec::new()),
        }
        i += 1;
    }
    Ok(groups)
}

struct PoolState {
    queue: VecDeque<Value>,
    busy: usize,
    closed: bool,
}

/// Per-connection bounded worker pool for concurrent read-only `tools/call` execution.
/// Workers spawn lazily up to `MAX_RELAY_BATCH` and stay warm for the connection; dropping the
/// pool signals idle workers to exit and discards queued unstarted work without blocking bridge
/// teardown on a cancelled host call.
struct ReadOnlyPool {
    host: Arc<dyn ToolHost + Send + Sync>,
    shared: Arc<(Mutex<PoolState>, Condvar)>,
    workers: usize,
    done_tx: mpsc::Sender<Result<Vec<String>, ()>>,
    done_rx: mpsc::Receiver<Result<Vec<String>, ()>>,
    in_flight: usize,
    ready: Vec<Vec<String>>,
}

impl ReadOnlyPool {
    fn new(host: Arc<dyn ToolHost + Send + Sync>) -> Self {
        let (done_tx, done_rx) = mpsc::channel();
        let shared = Arc::new((
            Mutex::new(PoolState { queue: VecDeque::new(), busy: 0, closed: false }),
            Condvar::new(),
        ));
        Self { host, shared, workers: 0, done_tx, done_rx, in_flight: 0, ready: Vec::new() }
    }

    fn in_flight(&self) -> usize {
        self.in_flight
    }

    fn drain_ready(&mut self, out: &mut Vec<Vec<String>>) -> Result<(), ()> {
        loop {
            match self.done_rx.try_recv() {
                Ok(res) => {
                    self.in_flight -= 1;
                    out.push(res?);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(mpsc::TryRecvError::Disconnected) => return Err(()),
            }
        }
    }

    fn drain_all(&mut self, stop: &StopSignal) -> Result<(), ()> {
        while self.in_flight > 0 {
            if stop.is_set() { return Err(()); }
            match self.done_rx.recv_timeout(POLL) {
                Ok(res) => {
                    self.in_flight -= 1;
                    self.ready.push(res?);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(()),
            }
        }
        Ok(())
    }

    fn submit_texts(&mut self, texts: &[String], stop: &StopSignal) -> Result<(), ()> {
        for text in texts {
            if stop.is_set() { return Err(()); }
            match serde_json::from_str::<Value>(text) {
                Ok(message) if is_parallel_read_only(&message) => {
                    self.enqueue_read_only(message, stop)?;
                }
                Ok(message) => {
                    // Defense-in-depth barrier: never let a mutating or control RPC
                    // overlap in-flight read-only calls, even if sent inside `Submit`.
                    self.drain_all(stop)?;
                    self.ready.push(dispatch_rpc(self.host.as_ref(), &message)?);
                }
                Err(_) => {
                    self.ready.push(Vec::new());
                }
            }
        }
        Ok(())
    }

    fn enqueue_read_only(&mut self, message: Value, stop: &StopSignal) -> Result<(), ()> {
        while self.in_flight >= MAX_RELAY_BATCH {
            if stop.is_set() { return Err(()); }
            match self.done_rx.recv_timeout(POLL) {
                Ok(res) => {
                    self.in_flight -= 1;
                    self.ready.push(res?);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(()),
            }
        }
        let need_worker = {
            let mut state = self.shared.0.lock().unwrap();
            state.queue.push_back(message);
            if state.busy + state.queue.len() > self.workers && self.workers < MAX_RELAY_BATCH {
                self.workers += 1;
                true
            } else {
                false
            }
        };
        if need_worker {
            let host = Arc::clone(&self.host);
            let shared = Arc::clone(&self.shared);
            let done_tx = self.done_tx.clone();
            if std::thread::Builder::new()
                .name("aether-mcp-worker".into())
                .spawn(move || read_only_worker(host, shared, done_tx))
                .is_err()
            {
                self.workers -= 1;
                if self.workers == 0 {
                    let inline = self.shared.0.lock().unwrap().queue.pop_front();
                    if let Some(msg) = inline {
                        self.ready.push(dispatch_rpc(self.host.as_ref(), &msg)?);
                    }
                    return Ok(());
                }
            }
        }
        self.shared.1.notify_one();
        self.in_flight += 1;
        Ok(())
    }

    /// Returns all currently completed response groups; if none are ready yet and calls remain in
    /// flight, waits up to `wait.min(POLL)` for the first completion and drains any co-finishing ones.
    fn collect(&mut self, wait: Duration, stop: &StopSignal) -> Result<Vec<Vec<String>>, ()> {
        let mut out = std::mem::take(&mut self.ready);
        self.drain_ready(&mut out)?;
        if out.is_empty() && self.in_flight > 0 && !wait.is_zero() && !stop.is_set() {
            match self.done_rx.recv_timeout(wait.min(POLL)) {
                Ok(res) => {
                    self.in_flight -= 1;
                    out.push(res?);
                    self.drain_ready(&mut out)?;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(()),
            }
        }
        Ok(out)
    }
}

impl Drop for ReadOnlyPool {
    fn drop(&mut self) {
        let mut state = self.shared.0.lock().unwrap();
        state.queue.clear();
        state.closed = true;
        self.shared.1.notify_all();
    }
}

fn read_only_worker(
    host: Arc<dyn ToolHost + Send + Sync>,
    shared: Arc<(Mutex<PoolState>, Condvar)>,
    done_tx: mpsc::Sender<Result<Vec<String>, ()>>,
) {
    let (lock, cv) = &*shared;
    loop {
        let message = {
            let mut state = lock.lock().unwrap();
            loop {
                if state.closed { return; }
                if let Some(msg) = state.queue.pop_front() {
                    state.busy += 1;
                    break msg;
                }
                state = cv.wait(state).unwrap();
            }
        };
        let result = dispatch_rpc(host.as_ref(), &message);
        {
            let mut state = lock.lock().unwrap();
            state.busy -= 1;
        }
        if done_tx.send(result).is_err() { return; }
    }
}

fn write_ready(session: &mut Session<Patient>, groups: Vec<Vec<String>>, in_flight: usize) -> io::Result<()> {
    session.write(&ServerMsg::Ready { count: groups.len(), in_flight })?;
    for lines in groups {
        session.write(&ServerMsg::Lines { lines })?;
    }
    Ok(())
}

/// One connection, from handshake to the end of the stream. Every failure just ends it.
fn converse(stream: IpcStream, token: &str, host: &Arc<dyn ToolHost + Send + Sync>, stop: &StopSignal, reach: &Reach) {
    let authed = Arc::new(AtomicBool::new(false));
    let patient = Patient { inner: stream, stop: stop.clone(), authed: authed.clone(), patience: Duration::from_secs(24 * 3600), started: Instant::now() };
    let Ok(mut session) = Session::accept(patient, |p: &Patient| p.inner.verify_peer_user()) else { return };
    match session.read::<ClientMsg>() {
        Ok(ClientMsg::Auth { token: given }) if constant_time_eq(given.as_bytes(), token.as_bytes()) => {}
        _ => return, // wrong token or a line before auth: nothing is echoed and the host is never called
    }
    authed.store(true, Ordering::SeqCst);
    let _auth_lease = reach.enter_authenticated();
    if session.write(&ServerMsg::AuthOk).is_err() { return; }
    let mut pool = ReadOnlyPool::new(Arc::clone(host));
    while !stop.is_set() {
        match session.read::<ClientMsg>() {
            Ok(ClientMsg::Line { text }) => {
                if pool.in_flight() > 0 { return; }
                let Ok(lines) = handle_one(host.as_ref(), &text) else { return };
                if session.write(&ServerMsg::Lines { lines }).is_err() { return; }
            }
            Ok(ClientMsg::Batch { texts }) => {
                if pool.in_flight() > 0 { return; }
                let Ok(groups) = handle_batch(host.as_ref(), &texts) else { return };
                for lines in groups {
                    if session.write(&ServerMsg::Lines { lines }).is_err() { return; }
                }
            }
            Ok(ClientMsg::Submit { texts, wait_ms }) => {
                if pool.submit_texts(&texts, stop).is_err() { return; }
                let Ok(groups) = pool.collect(Duration::from_millis(u64::from(wait_ms)), stop) else { return };
                if write_ready(&mut session, groups, pool.in_flight()).is_err() { return; }
            }
            Ok(ClientMsg::Poll { wait_ms }) => {
                let Ok(groups) = pool.collect(Duration::from_millis(u64::from(wait_ms)), stop) else { return };
                if write_ready(&mut session, groups, pool.in_flight()).is_err() { return; }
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
            stop: StopSignal::external_only(Arc::new(AtomicBool::new(false))),
            authed: Arc::new(AtomicBool::new(true)),
            patience: CALL_PATIENCE,
            started: Instant::now(),
        };
        let mut session = Session::connect(patient, |p: &Patient| p.inner.verify_peer_user())?;
        session.write(&ClientMsg::Auth { token: token.to_owned() })?;
        match session.read::<ServerMsg>()? {
            ServerMsg::AuthOk => Ok(Self { session }),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
        }
    }

    /// Sends one stdin line and returns the lines the engine wants written to stdout.
    pub(crate) fn exchange(&mut self, line: &str) -> io::Result<Vec<String>> {
        self.session.write(&ClientMsg::Line { text: line.to_owned() })?;
        match self.session.read::<ServerMsg>()? {
            ServerMsg::Lines { lines } => Ok(lines),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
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
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
        }).collect()
    }

    /// Submits read-only `tools/call` lines for concurrent execution without waiting for all of
    /// them to finish. Splits oversized submissions so no single IPC frame approaches `MAX_FRAME`.
    pub(crate) fn submit(&mut self, lines: &[String], wait_ms: u32) -> io::Result<(Vec<Vec<String>>, usize)> {
        if lines.is_empty() { return Ok((Vec::new(), 0)); }
        let mut completed = Vec::new();
        let mut in_flight = 0;
        let mut chunk: Vec<String> = Vec::new();
        let mut chunk_bytes: usize = 0;
        let max_chunk_bytes = mcp_rpc::MAX_FRAME / 2;
        for (idx, line) in lines.iter().enumerate() {
            let cost = line.len() * 2 + 8;
            if !chunk.is_empty() && chunk_bytes + cost > max_chunk_bytes {
                let (groups, remaining) = self.submit_chunk(std::mem::take(&mut chunk), 0)?;
                completed.extend(groups);
                in_flight = remaining;
                chunk_bytes = 0;
            }
            chunk.push(line.clone());
            chunk_bytes += cost;
            if idx + 1 == lines.len() {
                let (groups, remaining) = self.submit_chunk(std::mem::take(&mut chunk), wait_ms)?;
                completed.extend(groups);
                in_flight = remaining;
            }
        }
        Ok((completed, in_flight))
    }

    fn submit_chunk(&mut self, texts: Vec<String>, wait_ms: u32) -> io::Result<(Vec<Vec<String>>, usize)> {
        self.session.write(&ClientMsg::Submit { texts, wait_ms })?;
        self.read_ready()
    }

    /// Waits up to `wait_ms` for at least one in-flight read-only call on the engine to finish,
    /// returning all completed response groups plus the remaining in-flight count.
    pub(crate) fn poll(&mut self, wait_ms: u32) -> io::Result<(Vec<Vec<String>>, usize)> {
        self.session.write(&ClientMsg::Poll { wait_ms })?;
        self.read_ready()
    }

    fn read_ready(&mut self) -> io::Result<(Vec<Vec<String>>, usize)> {
        match self.session.read::<ServerMsg>()? {
            ServerMsg::Ready { count, in_flight } => {
                let mut groups = Vec::with_capacity(count);
                for _ in 0..count {
                    match self.session.read::<ServerMsg>()? {
                        ServerMsg::Lines { lines } => groups.push(lines),
                        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
                    }
                }
                Ok((groups, in_flight))
            }
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected bridge reply")),
        }
    }
}

/// Exactly `--pipe <label> --token-file <private-path>`, each once, in either order.
fn parse_args(args: &[OsString]) -> Option<(String, PathBuf)> {
    let (mut pipe, mut token_file) = (None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let slot = match flag.to_str()? {
            "--pipe" => &mut pipe,
            "--token-file" => &mut token_file,
            _ => return None,
        };
        if slot.is_some() { return None; }
        let value = it.next()?;
        *slot = Some(PathBuf::from(value.as_os_str()));
    }
    let pipe = pipe?;
    let label = pipe.to_str()?;
    if label.is_empty() || label.len() > 128 || !label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
        return None;
    }
    Some((label.to_owned(), token_file?))
}

/// Entry of `aether-tui --mcp-bridge ...`: relays stdin/stdout to the engine. Exit code: 0 on stdin EOF, 1 when the
/// engine is unavailable or a line is too long, 2 for bad arguments (the message never names the values).
pub fn main(args: &[OsString]) -> i32 {
    let Some((label, token_path)) = parse_args(args) else {
        eprintln!("aether-mcp-bridge: uso: {FLAG} --pipe <nombre> --token-file <ruta privada>");
        return 2;
    };
    let token = match read_token_file(&token_path) {
        Ok(token) => token,
        Err(_) => {
            eprintln!("aether-mcp-bridge: no se pudo consumir el secreto privado del turno");
            return 2;
        }
    };
    let stdout = io::stdout();
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let spawned = std::thread::Builder::new().name("aether-mcp-stdin".into()).spawn(move || {
        let mut reader = io::BufReader::with_capacity(STDIN_BUF_CAPACITY, io::stdin());
        loop {
            let burst = read_stdin_burst(&mut reader);
            let done = burst.last().is_some_and(|item| matches!(item, Ok(None) | Err(_)));
            if tx.send(burst).is_err() || done { break; }
        }
    });
    if spawned.is_ok() {
        relay_bursts(rx, stdout.lock(), || Client::connect(&label, &token, CONNECT_TIMEOUT))
    } else {
        relay(io::stdin().lock(), stdout.lock(), || Client::connect(&label, &token, CONNECT_TIMEOUT))
    }
}

/// Reads one blocking line from `reader`, then immediately drains any additional complete `\n`-terminated lines
/// already sitting in `reader`'s internal buffer (up to `MAX_RELAY_BATCH`) with zero extra OS reads or sleeps.
fn read_stdin_burst<R: Read>(reader: &mut io::BufReader<R>) -> Vec<io::Result<Option<String>>> {
    let first = read_line(reader);
    let mut burst = vec![first];
    if matches!(burst[0], Ok(None) | Err(_)) {
        return burst;
    }
    while burst.len() < MAX_RELAY_BATCH {
        match try_read_buffered_line(reader) {
            Some(Ok(line)) => burst.push(Ok(Some(line))),
            Some(Err(err)) => {
                burst.push(Err(err));
                break;
            }
            None => break,
        }
    }
    burst
}

/// Extracts the next complete, non-blank `\n`-terminated line already present in `reader`'s internal buffer
/// without performing any underlying OS read. Returns `None` if no complete non-blank line is buffered yet.
fn try_read_buffered_line<R: Read>(reader: &mut io::BufReader<R>) -> Option<io::Result<String>> {
    loop {
        let buf = reader.buffer();
        let pos = buf.iter().position(|&b| b == b'\n')?;
        let raw_len = pos + 1;
        let mut line_len = pos;
        if line_len > 0 && buf[line_len - 1] == b'\r' { line_len -= 1; }
        if line_len > mcp_rpc::MAX_FRAME {
            reader.consume(raw_len);
            return Some(Err(io::Error::new(io::ErrorKind::InvalidData, "line too long")));
        }
        let bytes = buf[..line_len].to_vec();
        reader.consume(raw_len);
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => return Some(Err(io::Error::new(io::ErrorKind::InvalidData, "line is not UTF-8"))),
        };
        if !text.trim().is_empty() { return Some(Ok(text)); }
    }
}

fn request_id(line: &str) -> Option<Value> {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|m| m.get("id").filter(|id| !id.is_null()).cloned())
}

fn mark_response_written(in_flight_ids: &mut Vec<Value>, line: &str) {
    if let Ok(value) = serde_json::from_str::<Value>(line) {
        if value.get("method").is_none() {
            if let Some(id) = value.get("id") {
                if let Some(pos) = in_flight_ids.iter().position(|pending| pending == id) {
                    in_flight_ids.remove(pos);
                }
            }
        }
    }
}

fn write_unavailable(output: &mut impl Write, ids: &[Value]) {
    for id in ids {
        let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": UNAVAILABLE_CODE, "message": UNAVAILABLE_TEXT}});
        let _ = writeln!(output, "{error}");
    }
    let _ = output.flush();
}

fn write_groups(
    output: &mut impl Write, groups: Vec<Vec<String>>, in_flight_ids: &mut Vec<Value>,
) -> io::Result<()> {
    let mut wrote = false;
    for lines in groups {
        for text in lines {
            writeln!(output, "{text}")?;
            mark_response_written(in_flight_ids, &text);
            wrote = true;
        }
    }
    if wrote { output.flush()?; }
    Ok(())
}

fn ensure_client<'a, F: FnOnce() -> io::Result<Client>>(
    client: &'a mut Option<Client>, connect: &mut Option<F>,
) -> io::Result<&'a mut Client> {
    if client.is_none() {
        let fresh = match connect.take() {
            Some(f) => f()?,
            None => return Err(io::Error::from(io::ErrorKind::NotConnected)),
        };
        *client = Some(fresh);
    }
    Ok(client.as_mut().expect("client initialized"))
}

fn poll_once(
    client: &mut Option<Client>,
    wait_ms: u32,
    output: &mut impl Write,
    in_flight_ids: &mut Vec<Value>,
    server_in_flight: &mut usize,
) -> Result<(), ()> {
    let Some(active) = client.as_mut() else {
        write_unavailable(output, in_flight_ids);
        return Err(());
    };
    match active.poll(wait_ms) {
        Ok((groups, remaining)) => {
            if write_groups(output, groups, in_flight_ids).is_err() { return Err(()); }
            *server_in_flight = remaining;
            if *server_in_flight == 0 { in_flight_ids.clear(); }
            Ok(())
        }
        Err(_) => {
            write_unavailable(output, in_flight_ids);
            Err(())
        }
    }
}

/// Relays stdin bursts to the engine: read-only `tools/call` lines are submitted asynchronously
/// and stream responses back as soon as each call completes (eliminating staggered-write
/// serialization and head-of-line blocking), while any mutating or control RPC strictly drains
/// all in-flight read-only calls first and executes serially.
fn relay_bursts(
    rx: mpsc::Receiver<Vec<io::Result<Option<String>>>>,
    mut output: impl Write,
    connect: impl FnOnce() -> io::Result<Client>,
) -> i32 {
    enum Front { Eof, Err, ReadOnly, Serial }

    let mut connect = Some(connect);
    let mut client: Option<Client> = None;
    let mut pending: VecDeque<io::Result<Option<String>>> = VecDeque::new();
    let mut in_flight_ids: Vec<Value> = Vec::new();
    let mut server_in_flight: usize = 0;
    let mut eof_seen = false;
    loop {
        if !eof_seen {
            if pending.is_empty() && server_in_flight == 0 {
                match rx.recv() {
                    Ok(burst) => pending.extend(burst),
                    Err(_) => return 0,
                }
            } else {
                loop {
                    match rx.try_recv() {
                        Ok(burst) => pending.extend(burst),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            eof_seen = true;
                            break;
                        }
                    }
                }
            }
        }

        if pending.is_empty() {
            if server_in_flight == 0 {
                if eof_seen { return 0; }
                continue;
            }
            let wait_ms = if eof_seen { BARRIER_WAIT_MS } else { POLL_WAIT_MS };
            if poll_once(&mut client, wait_ms, &mut output, &mut in_flight_ids, &mut server_in_flight).is_err() {
                return 1;
            }
            continue;
        }

        let front = match pending.front() {
            Some(Ok(None)) => Front::Eof,
            Some(Err(_)) => Front::Err,
            Some(Ok(Some(line))) if is_parallel_read_only_line(line) => Front::ReadOnly,
            Some(Ok(Some(_))) => Front::Serial,
            None => continue,
        };

        match front {
            Front::Eof => {
                pending.pop_front();
                eof_seen = true;
            }
            Front::Err => {
                pending.pop_front();
                return 1;
            }
            Front::ReadOnly => {
                if server_in_flight >= MAX_RELAY_BATCH {
                    if poll_once(&mut client, POLL_WAIT_MS, &mut output, &mut in_flight_ids, &mut server_in_flight).is_err() {
                        return 1;
                    }
                    continue;
                }
                let capacity = MAX_RELAY_BATCH - server_in_flight;
                let mut batch = Vec::new();
                while batch.len() < capacity {
                    if pending.is_empty() && !eof_seen {
                        match rx.try_recv() {
                            Ok(burst) => pending.extend(burst),
                            Err(mpsc::TryRecvError::Empty) => break,
                            Err(mpsc::TryRecvError::Disconnected) => {
                                eof_seen = true;
                                break;
                            }
                        }
                    }
                    let can_batch = matches!(pending.front(), Some(Ok(Some(more))) if is_parallel_read_only_line(more));
                    if can_batch {
                        if let Some(Ok(Some(more))) = pending.pop_front() {
                            batch.push(more);
                        }
                    } else {
                        break;
                    }
                }
                for item in &batch {
                    if let Some(id) = request_id(item) {
                        in_flight_ids.push(id);
                    }
                }
                let active = match ensure_client(&mut client, &mut connect) {
                    Ok(active) => active,
                    Err(_) => {
                        write_unavailable(&mut output, &in_flight_ids);
                        return 1;
                    }
                };
                match active.submit(&batch, SUBMIT_WAIT_MS) {
                    Ok((groups, remaining)) => {
                        if write_groups(&mut output, groups, &mut in_flight_ids).is_err() { return 1; }
                        server_in_flight = remaining;
                        if server_in_flight == 0 { in_flight_ids.clear(); }
                    }
                    Err(_) => {
                        write_unavailable(&mut output, &in_flight_ids);
                        return 1;
                    }
                }
            }
            Front::Serial => {
                while server_in_flight > 0 {
                    if poll_once(&mut client, BARRIER_WAIT_MS, &mut output, &mut in_flight_ids, &mut server_in_flight).is_err() {
                        return 1;
                    }
                }
                let Some(Ok(Some(line))) = pending.pop_front() else { continue };
                let active = match ensure_client(&mut client, &mut connect) {
                    Ok(active) => active,
                    Err(_) => {
                        if let Some(id) = request_id(&line) {
                            write_unavailable(&mut output, &[id]);
                        }
                        return 1;
                    }
                };
                match active.exchange(&line) {
                    Ok(lines) => {
                        for text in lines {
                            if writeln!(output, "{text}").is_err() { return 1; }
                        }
                        if output.flush().is_err() { return 1; }
                    }
                    Err(_) => {
                        if let Some(id) = request_id(&line) {
                            write_unavailable(&mut output, &[id]);
                        }
                        return 1;
                    }
                }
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
#[cfg(test)]
pub(super) mod perf;
