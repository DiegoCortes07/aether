//! The terminal host: `agent-radar.exe --terminal-host`.
//!
//! A windowless process that owns every ConPTY session so they survive closing Radar.
//! It listens on `127.0.0.1:<random>`, accepts only clients that present the token
//! from `host.json`, and exits once it has had no running session and no client for
//! the idle timeout. Protocol and security model: `docs/terminal-host.md`.

use super::base64;
use super::console;
use super::mirror::Mirror;
use super::protocol::{
    self, ExpectedOwner, HostInfo, ProgramInfo, Ring, SessionInfo, TermError, MAX_EXITED_SESSIONS, MAX_FRAME,
    OUTPUT_CHUNK, OUTPUT_INTERVAL_MS, PROTOCOL_VERSION, SCROLLBACK_BYTES,
};
use super::sys::{self, InstanceLock, Job};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_IDLE_MS: u64 = 60_000;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const PROGRAMS_CACHE_TTL: Duration = Duration::from_secs(5);
/// High-priority control/RPC frames queued per client before it is considered stuck and dropped.
const RPC_QUEUE: usize = 256;
/// Best-effort PTY output frames queued per client; oldest output is dropped on flood so RPC replies never stall.
const OUTPUT_QUEUE: usize = 256;
/// Authenticated connections served at once (Radar normally holds one).
const MAX_CLIENTS: usize = 32;
const DSR_REQUEST: &[u8] = b"\x1b[6n";
const DSR_REPLY: &[u8] = b"\x1b[1;1R";
/// Bytes of output within which ConPTY's start-up cursor query is expected.
const STARTUP_WINDOW: usize = 4096;
pub(crate) const NORMAL_PRIORITY_ENV: &str = "AETHER_AGENT_NORMAL_PRIORITY";
pub(crate) const DISABLE_SHIM_ENV: &str = "AETHER_DISABLE_BUILD_SHIM";
pub(crate) const ORIGINAL_BIN_ENV: &str = "AETHER_TERMINAL_ORIGINAL_BIN";
#[cfg(unix)]
pub(crate) const DETACHED_PRIORITY_FLAG: &str = "--priority-set-by-launcher";

/// What `hello` answers: who the host is, its protocol, the build of what it runs (`HOST_BUILD_ID`) and the optional
/// launch capabilities it applies (`HOST_FEATURES`).
fn hello_result() -> Value {
    json!({ "pid": std::process::id(), "version": PROTOCOL_VERSION, "build": super::HOST_BUILD_ID, "features": protocol::HOST_FEATURES })
}

/// Entry point of `--terminal-host`. Returns the process exit code.
pub fn main() -> i32 {
    let base = super::base_dir();
    if std::fs::create_dir_all(&base).is_err() {
        return 2;
    }
    let lock = match InstanceLock::acquire(&lock_name(&base)) {
        Ok(Some(lock)) => lock,
        Ok(None) => return 0, // another host already serves this directory
        Err(_) => return 2,
    };
    let idle = std::env::var(super::ENV_IDLE_MS)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_millis(DEFAULT_IDLE_MS));
    #[cfg(windows)]
    if let Err(error) = sys::set_pty_host_priority(env_lookup(NORMAL_PRIORITY_ENV).as_deref() == Some("1")) {
        eprintln!("Could not set terminal host priority: {error}");
    }
    // A directly invoked host has no detached-launch pre_exec hook. Apply the same policy here, once.
    #[cfg(unix)]
    if env_lookup(NORMAL_PRIORITY_ENV).as_deref() != Some("1")
        && !std::env::args_os().nth(2).is_some_and(|arg| arg == DETACHED_PRIORITY_FLAG)
    {
        sys::lower_pty_host_priority();
    }
    let shim_path = install_build_shims(&base);
    let code = match serve(&base, idle, shim_path) {
        Ok(()) => 0,
        Err(_) => 2,
    };
    drop(lock);
    code
}

/// The base directory as the lock name sees it: case-insensitive on Windows, exact on Unix where case matters.
fn lock_key(base: &Path) -> String {
    let text = base.to_string_lossy();
    if cfg!(windows) { text.to_lowercase() } else { text.into_owned() }
}

/// Mutex name derived from the base directory, so test hosts never collide with the real one.
pub fn lock_name(base: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in lock_key(base).bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("Local\\agent-radar-terminal-host-{hash:016x}")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn configure_pty_command(mut cmd: CommandBuilder, cwd: &Path, program: &str) -> CommandBuilder {
    cmd.cwd(cwd);
    // OpenCode mini reads PWD even on Windows. Inheriting the host's value would create its
    // session in the host's project instead of the validated launch directory.
    if program == protocol::PROGRAM_OPENCODE { cmd.env("PWD", cwd); }
    if program != protocol::PROGRAM_CLOUD {
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
    }
    // A host started with credentials in its environment must not pass them to PTY children.
    cmd.env_remove("ANTHROPIC_API_KEY");
    cmd.env_remove("OPENAI_API_KEY");
    cmd.env_remove("TAVILY_API_KEY");
    cmd.env_remove("TAVILY_API_KEY_FILE");
    // The persistent host may have been started from a credentialed shell. Do not pass
    // common cloud, source-control, or model-provider credentials to interactive PTYs.
    // Keep the environment otherwise inherited: CLI-specific home/config and proxy values
    // are functional settings, not part of a broad environment allowlist.
    for key in [
        "GITHUB_TOKEN", "GH_TOKEN", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN",
        "GOOGLE_API_KEY", "GOOGLE_APPLICATION_CREDENTIALS", "AZURE_CLIENT_SECRET", "HF_TOKEN",
        "HUGGINGFACE_HUB_TOKEN",
    ] {
        cmd.env_remove(key);
    }
    cmd.env_remove(ORIGINAL_BIN_ENV);
    cmd
}

fn apply_shared_cargo_target(cmd: &mut CommandBuilder, cwd: &Path, enabled: bool) {
    const KEY: &str = "CARGO_TARGET_DIR";
    // Check the actual child environment, including a value inherited by the persistent host.
    // sccache is configured separately (for example, Cargo's build.rustc-wrapper).
    let prefer_sccache = cmd.get_env("AETHER_CARGO_CACHE_MODE") == Some(std::ffi::OsStr::new("sccache"));
    if enabled && !prefer_sccache && cmd.get_env(KEY).is_none() {
        if let Some(target) = super::worktree_target::for_checkout(cwd) {
            cmd.env(KEY, target);
        }
    }
}

fn worktrees_companion() -> Option<PathBuf> {
    let bin = std::env::var_os(ORIGINAL_BIN_ENV).map(PathBuf::from).filter(|dir| dir.is_absolute())
        .or_else(|| std::env::current_exe().ok()?.parent().map(Path::to_path_buf))?;
    let companion = bin.join(crate::platform_paths::exe("aether-worktrees"));
    // Missing companion is supported for standalone installs. Never search the checkout or PATH for it.
    if !std::fs::symlink_metadata(&companion).is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    Some(companion)
}

fn install_build_shims(base: &Path) -> Option<PathBuf> {
    if env_lookup(DISABLE_SHIM_ENV).as_deref() == Some("1") {
        return None;
    }
    match aether_worktrees::shim::install(&worktrees_companion()?, base) {
        Ok(path) => Some(path),
        Err(error) => {
            eprintln!("Could not install terminal build shims: {error}");
            None
        }
    }
}

fn apply_resource_environment(cmd: &mut CommandBuilder, shim_path: Option<&Path>, launch_id: &str) {
    if let Some(shim) = shim_path {
        // Use the terminal's existing identity, never titles, prompts or command lines.
        cmd.env("AETHER_AGENT_ID", launch_id);
        if cmd.get_env("AETHER_WORKTREES_BIN").is_none() {
            if let Some(companion) = worktrees_companion() {
                cmd.env("AETHER_WORKTREES_BIN", companion);
            }
        }
        let path = cmd.get_env("PATH").into_iter().flat_map(std::env::split_paths);
        if let Ok(path) = std::env::join_paths(std::iter::once(shim.to_owned()).chain(path.filter(|p| p != shim))) {
            cmd.env("PATH", path);
        }
    }
}

fn serve(base: &Path, idle: Duration, shim_path: Option<PathBuf>) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let mut secret = [0u8; 32];
    sys::random_bytes(&mut secret)?;
    let token = protocol::to_hex(&secret);
    let info_path = super::host_file(base);
    protocol::write_host_info(&info_path, &HostInfo { pid: std::process::id(), port, token: token.clone(), version: PROTOCOL_VERSION })?;

    let host = Arc::new(Host {
        token,
        info_path,
        shim_path,
        trust_writes: true,
        sessions: Mutex::new(Vec::new()),
        clients: Mutex::new(HashMap::new()),
        next_client: AtomicU64::new(1),
        lifecycle: Mutex::new(Lifecycle { idle_since: Some(Instant::now()), exiting: false }),
        programs_cache: Mutex::new(None),
    });

    let flusher = host.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(OUTPUT_INTERVAL_MS));
        flusher.flush_all();
    });
    let watcher = host.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(100));
        watcher.check_idle(idle);
    });

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let host = host.clone();
        std::thread::spawn(move || host.handle_connection(stream));
    }
    Ok(())
}

struct Lifecycle {
    /// When the host last became idle (no running session and no client).
    idle_since: Option<Instant>,
    exiting: bool,
}

struct ClientQueueState {
    control: VecDeque<Arc<str>>,
    output: VecDeque<Arc<str>>,
    closed: bool,
}

/// Decouples high-priority control/RPC frames (`rid` replies, `hello`, `snapshot`, `exit`, `sessions`)
/// from noisy PTY `ev: output` broadcasts. `pop` always drains `control` ahead of `output`, and an
/// output burst drops the oldest queued output frame instead of stalling RPC replies or disconnecting.
struct ClientQueue {
    state: Mutex<ClientQueueState>,
    wake: Condvar,
}

impl ClientQueue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ClientQueueState {
                control: VecDeque::new(),
                output: VecDeque::new(),
                closed: false,
            }),
            wake: Condvar::new(),
        })
    }

    fn push_control(&self, line: Arc<str>) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.closed || st.control.len() >= RPC_QUEUE {
            st.closed = true;
            self.wake.notify_all();
            return false;
        }
        st.control.push_back(line);
        self.wake.notify_one();
        true
    }

    fn push_output(&self, line: Arc<str>) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.closed {
            return false;
        }
        if st.output.len() >= OUTPUT_QUEUE {
            st.output.pop_front();
        }
        st.output.push_back(line);
        self.wake.notify_one();
        true
    }

    fn pop(&self) -> Option<Arc<str>> {
        let mut st = self.state.lock().unwrap();
        loop {
            if let Some(line) = st.control.pop_front() {
                return Some(line);
            }
            if st.closed {
                return None;
            }
            if let Some(line) = st.output.pop_front() {
                return Some(line);
            }
            st = self.wake.wait(st).unwrap();
        }
    }

    fn close(&self) {
        let mut st = self.state.lock().unwrap();
        st.closed = true;
        st.output.clear();
        self.wake.notify_all();
    }
}

struct Client {
    queue: Arc<ClientQueue>,
    stream: TcpStream,
}

struct SessionState {
    alive: bool,
    exit_code: Option<i64>,
    /// When the program last wrote output (host clock, ms).
    last_output_ms: u64,
    /// Agents started from this console and the unfinished window-title sequence between reads (`shell` only).
    runs: Vec<console::AgentRun>,
    title_carry: Vec<u8>,
    ring: Ring,
    /// The screen those bytes draw, kept with or without clients; it makes a late attach exact once the ring has wrapped.
    mirror: Mirror,
    /// Output read but not yet sent to attached clients.
    pending: Vec<u8>,
    /// When output was last sent (or dropped, with no client): what follows a quiet moment goes out at once (`send_now`).
    sent: Instant,
    attached: HashSet<u64>,
    /// Last bytes of the previous chunk, to spot a cursor query split across reads.
    dsr_carry: Vec<u8>,
    /// ConPTY's start-up cursor query was answered (or the start-up window passed).
    startup_done: bool,
    startup_seen: usize,
    profile_confirmed: bool,
    /// A trust dialog was seen and the host is answering it (only once per launch).
    trust_answer_in_flight: bool,
    trust_answered: bool,
    trust_checked_ms: u64,
}

struct Session {
    id: String,
    program: String,
    title: String,
    cwd: String,
    linked_session_id: Option<String>,
    started_ms: u64,
    profile_binding: Option<super::gentle_extension::ProfileBinding>,
    state: Mutex<SessionState>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    job: Option<Job>,
    /// The program's process id, which on Unix is also its process group: the way to kill it when no job holds it.
    #[cfg_attr(windows, allow(dead_code))]
    pid: Option<u32>,
}

impl Session {
    fn info(&self) -> SessionInfo {
        let st = self.state.lock().unwrap();
        self.info_locked(&st)
    }

    fn info_locked(&self, st: &SessionState) -> SessionInfo {
        SessionInfo {
            id: self.id.clone(),
            program: self.program.clone(),
            title: self.title.clone(),
            cwd: self.cwd.clone(),
            linked_session_id: if self.program == console::PROGRAM_SHELL { console::linked_session(&st.runs) }
                else { self.linked_session_id.clone().or_else(|| console::linked_session(&st.runs)) },
            started_ms: self.started_ms,
            alive: st.alive,
            exit_code: st.exit_code,
            idle_ms: (st.last_output_ms != 0).then(|| now_ms().saturating_sub(st.last_output_ms)),
            agents: if self.program == console::PROGRAM_SHELL { st.runs.clone() }
                else if self.linked_session_id.is_none() && console::linked_session(&st.runs).is_none() {
                    protocol::native_launch_run(&self.id, &self.program, &self.cwd, self.started_ms).into_iter().collect()
                } else { Vec::new() },
        }
    }

    fn write_input(&self, data: &[u8], owner: Option<&ExpectedOwner>) -> Result<(), TermError> {
        // Keep this lock through the write: output markers update runs under the same lock.
        let mut state = if let Some(owner) = owner {
            let st = self.state.lock().unwrap();
            let matches = protocol::accepts_owner(&self.info_locked(&st), owner);
            if !matches { return Err(TermError::not_found()); }
            Some(st)
        } else { None };
        let write = || {
            let mut writer = self.writer.lock().unwrap();
            let w = writer.as_mut().ok_or_else(TermError::exited)?;
            w.write_all(data).and_then(|_| w.flush()).map_err(|_| TermError::io())
        };
        if let Some(st) = state.as_mut() {
            super::gentle_extension::guarded_profile_input(self.profile_binding.as_ref(), &mut st.profile_confirmed, now_ms(), write)
        } else { write() }
    }
}

impl Session {
    /// Writes `data` only while the screen the host keeps is exactly `screen` (the rows `screen` returns): the check
    /// and the write happen under the session's lock, which the output reader takes to draw, so nothing the program
    /// prints can come between them. Anything else, or a session that ended, is refused and nothing is written.
    fn write_if_screen(&self, data: &[u8], screen: &[String]) -> Result<(), TermError> {
        if self.program == protocol::PROGRAM_CLOUD {
            return Err(TermError::not_found());
        }
        let state = self.state.lock().unwrap();
        if !state.alive {
            return Err(TermError::exited());
        }
        if state.mirror.rows() != screen {
            return Err(TermError::screen_changed());
        }
        let mut writer = self.writer.lock().unwrap();
        let w = writer.as_mut().ok_or_else(TermError::exited)?;
        let written = w.write_all(data).and_then(|_| w.flush()).map_err(|_| TermError::io());
        drop(state);
        written
    }
}

struct ProgramsCacheEntry {
    at: Instant,
    env_key: Vec<Option<String>>,
    programs: Vec<ProgramInfo>,
}

struct Host {
    token: String,
    info_path: PathBuf,
    shim_path: Option<PathBuf>,
    /// Whether a launch may write a CLI's own trust state before starting it (`false` in unit fixtures).
    trust_writes: bool,
    sessions: Mutex<Vec<Arc<Session>>>,
    clients: Mutex<HashMap<u64, Client>>,
    next_client: AtomicU64,
    lifecycle: Mutex<Lifecycle>,
    programs_cache: Mutex<Option<ProgramsCacheEntry>>,
}

fn event_line(value: &Value) -> Arc<str> {
    Arc::from(value.to_string())
}

impl Host {
    // ---- clients -------------------------------------------------------------------------

    /// Queues one high-priority control/RPC line for a client. A client whose control queue is full
    /// is cut off rather than letting it stall every session; its reader thread then cleans up.
    fn send(&self, client: u64, line: &Arc<str>) {
        let mut clients = self.clients.lock().unwrap();
        let Some(c) = clients.get(&client) else { return };
        if !c.queue.push_control(line.clone()) {
            let _ = c.stream.shutdown(Shutdown::Both);
            clients.remove(&client);
        }
    }

    /// Queues one PTY `ev: output` frame on the droppable low-priority lane so heavy output never
    /// head-of-line blocks RPC replies or disconnects the client stream.
    fn send_output(&self, client: u64, line: &Arc<str>) {
        let mut clients = self.clients.lock().unwrap();
        let Some(c) = clients.get(&client) else { return };
        if !c.queue.push_output(line.clone()) {
            let _ = c.stream.shutdown(Shutdown::Both);
            clients.remove(&client);
        }
    }

    fn broadcast(&self, line: &Arc<str>) {
        let ids: Vec<u64> = self.clients.lock().unwrap().keys().copied().collect();
        for id in ids {
            self.send(id, line);
        }
    }

    fn broadcast_sessions(&self) {
        let list = self.list();
        self.broadcast(&event_line(&json!({ "ev": "sessions", "sessions": list })));
    }

    fn handle_connection(self: Arc<Self>, stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let Ok(read_half) = stream.try_clone() else { return };
        let mut reader = BufReader::new(read_half);
        // The very first frame must be a hello with the right token, quickly.
        let _ = stream.set_read_timeout(Some(HELLO_TIMEOUT));
        let Some(hello) = accept_hello(&mut reader, &self.token) else {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        };
        let _ = stream.set_read_timeout(None);

        let id = self.next_client.fetch_add(1, Ordering::SeqCst);
        let queue = ClientQueue::new();
        let Ok(mut write_half) = stream.try_clone() else { return };
        let Ok(control) = stream.try_clone() else { return };
        {
            let mut life = self.lifecycle.lock().unwrap();
            let mut clients = self.clients.lock().unwrap();
            if life.exiting || clients.len() >= MAX_CLIENTS {
                let _ = stream.shutdown(Shutdown::Both);
                return;
            }
            clients.insert(id, Client { queue: queue.clone(), stream: control });
            life.idle_since = None;
        }
        std::thread::spawn(move || {
            while let Some(line) = queue.pop() {
                if write_half.write_all(line.as_bytes()).and_then(|_| write_half.write_all(b"\n")).is_err() {
                    queue.close();
                    let _ = write_half.shutdown(Shutdown::Both);
                    break;
                }
            }
        });
        let rid = hello.get("rid").cloned().unwrap_or(Value::Null);
        self.send(id, &event_line(&json!({ "rid": rid, "ok": true, "result": hello_result() })));

        loop {
            let frame = match protocol::read_frame(&mut reader, MAX_FRAME) {
                Ok(Some(frame)) => frame,
                _ => break, // end of stream, I/O error or oversize frame: drop the client
            };
            let Ok(request) = serde_json::from_slice::<Value>(&frame) else { break };
            if !request.is_object() {
                break;
            }
            let rid = request.get("rid").cloned().unwrap_or(Value::Null);
            let reply = match self.handle_request(id, &request) {
                Ok(result) => json!({ "rid": rid, "ok": true, "result": result }),
                Err(err) => json!({ "rid": rid, "ok": false, "error": err }),
            };
            self.send(id, &event_line(&reply));
            if request.get("op").and_then(Value::as_str) == Some("shutdown") && reply["ok"] == true {
                self.exit_soon();
            }
        }
        self.drop_client(id);
        let _ = stream.shutdown(Shutdown::Both);
    }

    fn drop_client(&self, id: u64) {
        let removed = self.clients.lock().unwrap().remove(&id);
        if let Some(c) = removed {
            c.queue.close();
        }
        for s in self.sessions.lock().unwrap().iter() {
            s.state.lock().unwrap().attached.remove(&id);
        }
    }

    // ---- lifetime ------------------------------------------------------------------------

    fn live_sessions(&self) -> usize {
        self.sessions.lock().unwrap().iter().filter(|s| s.state.lock().unwrap().alive).count()
    }

    fn check_idle(&self, idle: Duration) {
        // Decided under the lifecycle lock so a client cannot slip in between check and exit.
        let mut life = self.lifecycle.lock().unwrap();
        let busy = self.live_sessions() > 0 || !self.clients.lock().unwrap().is_empty();
        if busy {
            life.idle_since = None;
            return;
        }
        let since = *life.idle_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= idle {
            life.exiting = true;
            drop(life);
            self.exit_now();
        }
    }

    fn remove_host_file(&self) {
        if protocol::read_host_info(&self.info_path).map_or(false, |i| i.pid == std::process::id()) {
            let _ = std::fs::remove_file(&self.info_path);
        }
    }

    fn exit_now(&self) -> ! {
        self.remove_host_file();
        std::process::exit(0);
    }

    /// Lets the queued `shutdown` reply reach the client before the process ends.
    fn exit_soon(self: &Arc<Self>) {
        self.lifecycle.lock().unwrap().exiting = true;
        self.remove_host_file();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            std::process::exit(0);
        });
    }

    // ---- requests ------------------------------------------------------------------------

    fn find(&self, request: &Value) -> Result<Arc<Session>, TermError> {
        let id = request.get("id").and_then(Value::as_str).ok_or_else(TermError::bad_request)?;
        self.sessions.lock().unwrap().iter().find(|s| s.id == id).cloned().ok_or_else(TermError::not_found)
    }

    fn list(&self) -> Vec<SessionInfo> {
        self.sessions.lock().unwrap().iter().map(|s| s.info()).collect()
    }

    fn cached_programs(&self) -> Vec<ProgramInfo> {
        let env_key = ["PATH", "PATHEXT", "HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)"]
            .into_iter()
            .map(env_lookup)
            .collect::<Vec<_>>();
        let now = Instant::now();
        {
            let guard = self.programs_cache.lock().unwrap();
            if let Some(entry) = guard.as_ref() {
                if entry.env_key == env_key && now.saturating_duration_since(entry.at) < PROGRAMS_CACHE_TTL {
                    return entry.programs.clone();
                }
            }
        }
        let fresh = protocol::programs(&env_lookup);
        *self.programs_cache.lock().unwrap() = Some(ProgramsCacheEntry {
            at: now,
            env_key,
            programs: fresh.clone(),
        });
        fresh
    }

    fn handle_request(self: &Arc<Self>, client: u64, request: &Value) -> Result<Value, TermError> {
        let op = request.get("op").and_then(Value::as_str).ok_or_else(TermError::bad_request)?;
        match op {
            "hello" => Ok(hello_result()),
            "programs" => {
                let programs = self.cached_programs();
                Ok(json!(programs))
            }
            "list" => Ok(json!(self.list())),
            "spawn" => self.spawn(request, false),
            "spawn_launch" => self.spawn(request, true),
            "write" | "write_guarded" => {
                let session = self.find(request)?;
                let owner: Option<ExpectedOwner> = if op == "write_guarded" {
                    Some(serde_json::from_value(request.get("expectedOwner").cloned().ok_or_else(TermError::bad_request)?)
                        .map_err(|_| TermError::bad_request())?)
                } else { None };
                let data = request
                    .get("data")
                    .and_then(Value::as_str)
                    .and_then(base64::decode)
                    .ok_or_else(TermError::bad_request)?;
                session.write_input(&data, owner.as_ref())?;
                Ok(Value::Null)
            }
            // The Bandeja's answer (bandeja S5): written only while the screen is exactly the rows the caller saw.
            "write_if_screen" => {
                let session = self.find(request)?;
                let data = request
                    .get("data")
                    .and_then(Value::as_str)
                    .and_then(base64::decode)
                    .ok_or_else(TermError::bad_request)?;
                let screen: Vec<String> = serde_json::from_value(request.get("screen").cloned().ok_or_else(TermError::bad_request)?)
                    .map_err(|_| TermError::bad_request())?;
                session.write_if_screen(&data, &screen)?;
                Ok(Value::Null)
            }
            "link" => {
                let session = self.find(request)?;
                let sid = request.get("sessionId").and_then(Value::as_str).ok_or_else(TermError::bad_request)?;
                // Serialize links with the session registry: a feed identity can belong to only one host.
                let sessions = self.sessions.lock().unwrap();
                if sessions.iter().any(|s| s.id != session.id && {
                    let info = s.info();
                    info.linked_session_id.as_deref() == Some(sid) || info.agents.iter().any(|r| r.session_id.as_deref() == Some(sid))
                }) { return Err(TermError::not_found()); }
                let mut state = session.state.lock().unwrap();
                let linked = state.alive && console::link_run(&mut state.runs, sid);
                drop(state);
                drop(sessions);
                if !linked {
                    return Err(TermError::not_found());
                }
                self.broadcast_sessions();
                Ok(Value::Null)
            }
            "resize" => {
                let session = self.find(request)?;
                let (cols, rows) = size_of(request).ok_or_else(TermError::bad_request)?;
                // Under the state lock, so output after the new size is parsed at the new size, as the program draws it.
                let mut st = session.state.lock().unwrap();
                let master = session.master.lock().unwrap();
                let master = master.as_ref().ok_or_else(TermError::exited)?;
                master
                    .resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
                    .map_err(|_| TermError::io())?;
                st.mirror.resize(cols, rows);
                Ok(Value::Null)
            }
            "kill" => {
                let session = self.find(request)?;
                if !session.state.lock().unwrap().alive {
                    return Err(TermError::exited());
                }
                let killed = session.job.as_ref().map_or(false, |job| job.terminate(1).is_ok());
                // No job (it could not be made): SIGKILL the program's own group, since the killer only sends SIGHUP.
                #[cfg(unix)]
                let killed = killed || session.pid.is_some_and(|pid| sys::kill_group(pid).is_ok());
                if !killed {
                    session.killer.lock().unwrap().kill().map_err(|_| TermError::io())?;
                }
                Ok(Value::Null)
            }
            "attach" => {
                let session = self.find(request)?;
                let mut st = session.state.lock().unwrap();
                // Deliver what earlier clients have not seen yet, then the full scrollback
                // to the new one: nobody gets a byte twice or misses one.
                self.flush_locked(&session.id, &mut st);
                // Old cursor queries are history, not questions: a terminal replaying the
                // snapshot must not answer them into the program's input.
                let replay = st.mirror.replay(&st.ring.contents(), |bytes| protocol::remove_all(bytes, DSR_REQUEST));
                let snapshot = event_line(&json!({ "ev": "snapshot", "id": session.id, "data": base64::encode(&replay) }));
                self.send(client, &snapshot);
                st.attached.insert(client);
                Ok(Value::Null)
            }
            "detach" => {
                let session = self.find(request)?;
                session.state.lock().unwrap().attached.remove(&client);
                Ok(Value::Null)
            }
            "tail" => {
                let session = self.find(request)?;
                let lines = request.get("lines").and_then(Value::as_u64).unwrap_or(50) as usize;
                // Copy at most TAIL_SCAN_BYTES + 1 so `tail_lines` detects truncation and aligns to UTF-8/newline boundaries.
                let data = session.state.lock().unwrap().ring.tail_bytes(protocol::TAIL_SCAN_BYTES + 1);
                Ok(json!({ "lines": protocol::tail_lines(&data, lines) }))
            }
            "screen" => {
                let session = self.find(request)?;
                let rows = session.state.lock().unwrap().mirror.rows();
                Ok(json!({ "lines": rows }))
            }
            "forget" => {
                let session = self.find(request)?;
                if session.state.lock().unwrap().alive {
                    return Err(TermError::alive());
                }
                self.sessions.lock().unwrap().retain(|s| s.id != session.id);
                self.broadcast_sessions();
                Ok(Value::Null)
            }
            "shutdown" => {
                let mut life = self.lifecycle.lock().unwrap();
                if life.exiting || self.live_sessions() > 0 {
                    return Err(TermError::busy());
                }
                life.exiting = true;
                Ok(Value::Null)
            }
            _ => Err(TermError::bad_request()),
        }
    }

    /// `chosen` is true for `spawn_launch`, the only operation that reads the model and effort of the request.
    fn spawn(self: &Arc<Self>, request: &Value, chosen: bool) -> Result<Value, TermError> {
        let program_id = request.get("program").and_then(Value::as_str).ok_or_else(TermError::bad_request)?;
        let cwd_text = request.get("cwd").and_then(Value::as_str).ok_or_else(TermError::bad_request)?;
        // Only Compute's plain spawn envelope; no choice of agent, environment or command.
        if program_id == protocol::PROGRAM_CLOUD {
            let fields = request.as_object().ok_or_else(TermError::bad_request)?;
            if chosen || fields.keys().any(|key| !matches!(key.as_str(),
                "rid" | "op" | "program" | "resume" | "cwd" | "title" | "cols" | "rows"
            )) {
                return Err(TermError::launch_unsupported());
            }
        }
        // `resume` is the only caller text that can reach the program's argv; resolve_program_resume validates it.
        let resume = match request.get("resume") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str().ok_or_else(TermError::bad_request)?),
        };
        let options = if chosen { protocol::LaunchOptions::from_request(request)? } else { protocol::LaunchOptions::default() };
        let program = protocol::resolve_program_launch(program_id, resume, &options, &env_lookup)?;
        if let Some(web) = &options.mission_web {
            web.0.prepare(program_id).map_err(|_| TermError::spawn_failed())?;
        }
        self.spawn_resolved(request, chosen, program_id, cwd_text, program)
    }

    fn spawn_resolved(self: &Arc<Self>, request: &Value, chosen: bool, program_id: &str, cwd_text: &str, program: protocol::ResolvedProgram) -> Result<Value, TermError> {
        #[cfg(windows)]
        let is_remote_drive: &dyn Fn(char) -> bool = &sys::is_remote_drive;
        #[cfg(unix)]
        let is_remote_drive: &dyn Fn(&Path) -> bool = &sys::is_remote_path;
        let cwd = protocol::validate_cwd(cwd_text, is_remote_drive)?;
        // Record the launch folder as trusted in the CLI's own state before starting it, so its first-run folder-trust
        // question is never shown. Best effort: an unreadable or changed user file is left untouched.
        if program_id != protocol::PROGRAM_CLOUD && self.trust_writes && env_lookup(super::trust::ENV_DISABLE_WRITES).as_deref() != Some("1") {
            let _ = super::trust::ensure_trusted(program_id, &cwd, &env_lookup);
        }
        // A launch with a profile or a model needs its extension and one-shot handoff on disk before Gentle Shell starts; a
        // failure refuses the launch instead of starting a session that would ignore the profile or run on another model.
        let launch_id = uuid::Uuid::new_v4().to_string();
        let profile_binding = if let Some(handoff) = &program.handoff {
            super::gentle_extension::ensure_extension(&env_lookup)?;
            Some(super::gentle_extension::ProfileBinding::prepare(&env_lookup, &launch_id, handoff, now_ms())?)
        } else { None };
        let dimension = |name: &str, default| -> Result<u16, TermError> {
            match request.get(name) {
                None => Ok(default),
                Some(value) => value.as_u64().filter(|v| (2..=1000).contains(v)).map(|v| v as u16).ok_or_else(TermError::bad_request),
            }
        };
        let (cols, rows) = (dimension("cols", 120)?, dimension("rows", 30)?);
        let title: String = request
            .get("title")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(program_id)
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();

        // The console's startup files (Bash and Zsh) must exist before the shell reads them; a failure refuses the launch.
        if program_id == console::PROGRAM_SHELL {
            console::ensure_shell_files(&env_lookup).map_err(|_| TermError::spawn_failed())?;
        }
        let mut cmd = configure_pty_command(CommandBuilder::from_argv(program.argv.clone()), &cwd, program_id);
        for (key, value) in &program.env {
            cmd.env(key, value);
        }
        if program_id != protocol::PROGRAM_CLOUD {
            apply_shared_cargo_target(&mut cmd, &cwd, chosen && request.get("sharedCargoTarget").and_then(Value::as_bool) == Some(true));
            apply_resource_environment(&mut cmd, self.shim_path.as_deref(), &launch_id);
        }

        // Serialize shutdown acceptance with the entire spawn transaction.
        let mut life = self.lifecycle.lock().unwrap();
        if life.exiting {
            return Err(TermError::busy());
        }
        let mut sessions = self.sessions.lock().unwrap();
        // A second UI (or the automatic view) may have won the race. Only the
        // current-build spawn request can claim a view; list + spawn is not atomic.
        if program_id == protocol::PROGRAM_CLOUD && program.linked_session_id.is_some() {
            let mut live = sessions.iter().filter(|s| s.linked_session_id == program.linked_session_id
                && s.state.lock().unwrap().alive);
            if let Some(s) = live.next() {
                if s.program != program_id || s.cwd != cwd_text || live.next().is_some() {
                    return Err(TermError::bad_request());
                }
                return Ok(json!({ "id": s.id, "linkedSessionId": s.linked_session_id }));
            }
        }
        let pair = portable_pty::native_pty_system()
            .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .map_err(|_| TermError::spawn_failed())?;
        // Capture before the child can emit its first hook: fast-start telemetry must not predate its host.
        let started_ms = now_ms();
        let mut child = pair.slave.spawn_command(cmd).map_err(|_| TermError::spawn_failed())?;
        drop(pair.slave);
        // Right after start, so everything the program launches is in the same job.
        let job = Job::new().ok().filter(|job| sys::pty_ref(&*child).map_or(false, |h| job.assign(h).is_ok()));
        let killer = child.clone_killer();
        let pid = child.process_id();
        let (reader, writer) = match (pair.master.try_clone_reader(), pair.master.take_writer()) {
            (Ok(r), Ok(w)) => (r, w),
            _ => {
                #[cfg(unix)]
                {
                    // SIGHUP alone (portable-pty's `kill`) can be ignored, and nobody would reap the child.
                    sys::kill_and_reap(&mut *child);
                }
                #[cfg(windows)]
                let _ = child.kill();
                return Err(TermError::spawn_failed());
            }
        };

        let native_run = program.linked_session_id.is_none().then(|| protocol::native_launch_run(
            &launch_id, program_id, &cwd.to_string_lossy(), started_ms,
        )).flatten().map(|mut run| { run.session_id = None; run });
        let session = Arc::new(Session {
            id: launch_id,
            program: program_id.to_string(),
            title,
            cwd: cwd.to_string_lossy().to_string(),
            linked_session_id: program.linked_session_id.clone(),
            started_ms,
            profile_binding,
            state: Mutex::new(SessionState {
                alive: true,
                exit_code: None,
                last_output_ms: 0,
                runs: native_run.into_iter().collect(),
                title_carry: Vec::new(),
                ring: Ring::new(SCROLLBACK_BYTES),
                mirror: Mirror::new(cols, rows, SCROLLBACK_BYTES),
                pending: Vec::new(),
                sent: Instant::now(),
                attached: HashSet::new(),
                dsr_carry: Vec::new(),
                startup_done: false,
                startup_seen: 0,
                profile_confirmed: false,
                trust_answer_in_flight: false,
                trust_answered: false,
                trust_checked_ms: 0,
            }),
            writer: Mutex::new(Some(writer)),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(killer),
            job,
            pid,
        });
        sessions.push(session.clone());
        prune_exited(&mut sessions);
        drop(sessions);
        life.idle_since = None;
        drop(life);

        let host = self.clone();
        let s = session.clone();
        let reader_thread = std::thread::spawn(move || host.pump_output(&s, reader));
        // A spawn reply for OpenCode means the PTY child survived startup, not merely that the OS
        // created it. Keep the output pump running (including ConPTY's cursor handshake), and hold
        // neither the session list nor the lifecycle lock during the bounded observation.
        let is_opencode = program_id == protocol::PROGRAM_OPENCODE;
        let startup = if is_opencode { observe_opencode_start(&mut *child, &session) } else { Ok(None) };
        let early_code = startup.as_ref().ok().copied().flatten();
        let (diagnostic_tx, diagnostic_rx) = sync_channel(1);
        let host = self.clone();
        let s = session.clone();
        std::thread::spawn(move || {
            let code = early_code.or_else(|| wait_for_exit(&mut *child));
            if is_opencode {
                host.finish_opencode(&s, code, reader_thread, early_code.map(|_| diagnostic_tx));
            } else {
                host.finish(&s, code, reader_thread);
            }
        });

        match startup {
            Ok(Some(code)) => {
                // The exit is already known. A slow or blocked drain must never turn it into
                // success or make the spawn request wait for PTY teardown.
                let lines = diagnostic_rx.recv_timeout(Duration::from_millis(250)).unwrap_or_default();
                return Err(TermError::new("launch_exited", &opencode_exit_message(Some(code), opencode_known_error(&lines))));
            }
            Err(_) => return Err(TermError::new("launch_unverified", "No pude comprobar si el proceso de OpenCode seguía activo")),
            Ok(None) => {}
        }
        self.broadcast_sessions();
        Ok(json!({ "id": session.id, "linkedSessionId": program.linked_session_id }))
    }

    // ---- output --------------------------------------------------------------------------

    fn pump_output(&self, session: &Arc<Session>, mut reader: Box<dyn Read + Send>) {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = match retry_pty_io(|| reader.read(&mut buf)) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let mut chunk = buf[..n].to_vec();
            let mut answer_dsr = false;
            let mut list_changed = false;
            let mut trust_reply = None;
            {
                let mut st = session.state.lock().unwrap();
                if !st.startup_done {
                    // ConPTY's own start-up cursor query (PSEUDOCONSOLE_INHERIT_CURSOR) blocks
                    // the console until answered. It is not the program's, so the host always
                    // answers it and no client ever sees it (nobody answers twice).
                    if let Some(pos) = chunk.windows(DSR_REQUEST.len()).position(|w| w == DSR_REQUEST) {
                        chunk.drain(pos..pos + DSR_REQUEST.len());
                        st.startup_done = true;
                        answer_dsr = true;
                    } else {
                        st.startup_seen += chunk.len();
                        st.startup_done = st.startup_seen > STARTUP_WINDOW;
                    }
                }
                if !answer_dsr && st.attached.is_empty() {
                    let mut probe = std::mem::take(&mut st.dsr_carry);
                    probe.extend_from_slice(&chunk);
                    answer_dsr = probe.windows(DSR_REQUEST.len()).any(|w| w == DSR_REQUEST);
                    let keep = probe.len().min(DSR_REQUEST.len() - 1);
                    st.dsr_carry = probe[probe.len() - keep..].to_vec();
                } else {
                    st.dsr_carry.clear();
                }
                let now = now_ms();
                st.last_output_ms = now;
                if session.program == console::PROGRAM_SHELL {
                    for marker in console::scan_markers(&mut st.title_carry, &chunk) {
                        console::apply_marker(&mut st.runs, marker, now);
                        list_changed = true;
                    }
                }
                st.ring.push(&chunk);
                st.mirror.feed(&chunk);
                if !st.trust_answer_in_flight && !st.trust_answered
                    && now.saturating_sub(session.started_ms) <= super::trust::STARTUP_WINDOW_MS
                    && now.saturating_sub(st.trust_checked_ms) >= 100
                {
                    st.trust_checked_ms = now;
                    if let Some(reply) = super::trust::prompt_reply(&session.program, &st.mirror.rows()) {
                        st.trust_answer_in_flight = true;
                        trust_reply = Some(reply);
                    }
                }
                st.pending.extend_from_slice(&chunk);
                if send_now(st.pending.len(), st.sent.elapsed()) {
                    self.flush_locked(&session.id, &mut st);
                }
            }
            if list_changed {
                self.broadcast_sessions();
            }
            if let Some(reply) = trust_reply {
                let session = session.clone();
                std::thread::spawn(move || answer_trust(&session, reply));
            }
            if answer_dsr {
                // Nobody else will answer: the start-up query, or no client is attached.
                let _ = session.write_input(DSR_REPLY, None);
            }
        }
    }

    fn flush_locked(&self, id: &str, st: &mut SessionState) {
        if st.pending.is_empty() {
            return;
        }
        let data = std::mem::take(&mut st.pending);
        st.sent = Instant::now();
        if st.attached.is_empty() {
            return;
        }
        for piece in data.chunks(OUTPUT_CHUNK) {
            let line = event_line(&json!({ "ev": "output", "id": id, "data": base64::encode(piece) }));
            for &client in &st.attached {
                self.send_output(client, &line);
            }
        }
    }

    fn flush_all(&self) {
        let sessions: Vec<Arc<Session>> = self.sessions.lock().unwrap().clone();
        for s in sessions {
            let mut st = s.state.lock().unwrap();
            self.flush_locked(&s.id, &mut st);
        }
    }

    fn finish_opencode(&self, session: &Arc<Session>, code: Option<i64>, reader: std::thread::JoinHandle<()>, diagnostic: Option<SyncSender<Vec<String>>>) {
        {
            let mut st = session.state.lock().unwrap();
            st.alive = false;
            st.exit_code = code;
        }
        // Guarded task writes now reject the dead process. Give the reader a bounded chance to
        // collect the final diagnostic before closing the console or publishing the exit event.
        let deadline = Instant::now() + Duration::from_millis(150);
        while !reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let diagnostic = {
            let mut st = session.state.lock().unwrap();
            self.flush_locked(&session.id, &mut st);
            diagnostic.map(|tx| (tx, st.ring.tail_bytes(protocol::TAIL_SCAN_BYTES + 1)))
        };
        if let Some((tx, output)) = diagnostic {
            let _ = tx.send(protocol::tail_lines(&output, 24));
        }
        prune_exited(&mut self.sessions.lock().unwrap());
        self.broadcast(&event_line(&json!({ "ev": "exit", "id": session.id, "code": code })));
        self.broadcast_sessions();

        if let Some(job) = &session.job {
            let _ = job.terminate(code.unwrap_or(1) as u32);
        }
        // Keep the reader draining while closing ConPTY, and do not join an output reader
        // that another process might still be keeping open. No session lock covers teardown.
        let writer = session.writer.lock().unwrap().take();
        let master = session.master.lock().unwrap().take();
        drop(writer);
        drop(master);
    }

    /// Runs once the program exited: closes the pseudo console so the reader drains and
    /// ends, keeps the scrollback, and tells every client.
    fn finish(&self, session: &Arc<Session>, code: Option<i64>, reader: std::thread::JoinHandle<()>) {
        // Give the last output a moment to arrive before the console goes away.
        std::thread::sleep(Duration::from_millis(150));
        session.writer.lock().unwrap().take();
        session.master.lock().unwrap().take();
        let _ = reader.join();
        if let Some(job) = &session.job {
            let _ = job.terminate(code.unwrap_or(1) as u32); // anything the program left behind
        }
        {
            let mut st = session.state.lock().unwrap();
            self.flush_locked(&session.id, &mut st);
            st.alive = false;
            st.exit_code = code;
        }
        prune_exited(&mut self.sessions.lock().unwrap());
        self.broadcast(&event_line(&json!({ "ev": "exit", "id": session.id, "code": code })));
        self.broadcast_sessions();
    }
}

/// Answers a folder-trust dialog the host saw on the launch screen. The trusting option is chosen from the screen
/// (Claude often has "No, exit" selected, so Down goes first) and Enter is sent only while the dialog is still there
/// and its trusting option is selected: an arrow that did not register never turns Enter into "No, exit".
fn answer_trust(session: &Arc<Session>, reply: super::trust::Reply) {
    if !reply.plain_enter() {
        let mut keys = Vec::new();
        for _ in 0..reply.up { keys.extend_from_slice(b"\x1b[A"); }
        for _ in 0..reply.down { keys.extend_from_slice(b"\x1b[B"); }
        if session.write_input(&keys, None).is_ok() {
            let deadline = Instant::now() + Duration::from_millis(900);
            let mut confirmed = false;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() { break; }
                std::thread::sleep(left.min(Duration::from_millis(40)));
                let after = {
                    let st = session.state.lock().unwrap();
                    if !st.alive { break; }
                    super::trust::prompt_reply(&session.program, &st.mirror.rows())
                };
                // A look this soon can fall in the middle of a repaint, with no option marked yet: it says nothing, and
                // the next look decides. Enter still goes only to a dialog that shows its trusting option selected.
                if after.is_some_and(|plain| plain.plain_enter()) { confirmed = true; break; }
            }
            if confirmed {
                let _ = session.write_input(b"\r", None);
            }
        }
    } else {
        let _ = session.write_input(b"\r", None);
    }
    let mut st = session.state.lock().unwrap();
    st.trust_answer_in_flight = false;
    st.trust_answered = true;
}

/// Only for blocking reads and exit observation, never for writes: input may already have arrived.
fn retry_pty_io<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    loop {
        match op() {
            Err(e) if matches!(e.kind(), Interrupted | TimedOut | WouldBlock) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

/// Finishing tears down the PTY and the Windows job. Never do that on a transient
/// wait failure, or when a subsequent status query still sees a running child.
fn wait_for_exit(child: &mut dyn portable_pty::Child) -> Option<i64> {
    loop {
        if let Ok(status) = retry_pty_io(|| child.wait()) {
            return Some(status.exit_code() as i64);
        }
        match retry_pty_io(|| child.try_wait()) {
            Ok(None) => std::thread::sleep(Duration::from_millis(250)),
            Ok(Some(status)) => return Some(status.exit_code() as i64),
            Err(_) => return None,
        }
    }
}

fn looks_like_opencode_error(lines: &[String]) -> bool {
    if opencode_known_error(lines).is_some() {
        return true;
    }
    protocol::strip_ansi(lines.join("\n").as_bytes()).iter().any(|line| {
        let trimmed = line.trim();
        trimmed.starts_with("Error:")
            || trimmed.starts_with("error:")
            || trimmed.starts_with("Usage:")
            || trimmed.starts_with("Unrecognized flag:")
            || trimmed.starts_with("FATAL")
            || trimmed.starts_with("panic:")
    })
}

fn observe_opencode_start(child: &mut dyn portable_pty::Child, session: &Arc<Session>) -> std::io::Result<Option<i64>> {
    // The Windows npm shim can take over half a second just to report a rejected flag or port error before exiting,
    // while ConPTY emits initial ANSI setup/title sequences even when the shim is silent. Keep the full 2 s window
    // while no visible non-error text has appeared (or while error lines are present), and return early only once
    // genuine visible healthy PTY output stays alive past a short settle window.
    const HEALTHY_SETTLE: Duration = Duration::from_millis(200);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut healthy_since: Option<Instant> = None;
    loop {
        if let Some(status) = child.try_wait()? { return Ok(Some(status.exit_code() as i64)); }
        let now = Instant::now();
        let data = {
            let st = session.state.lock().unwrap();
            if st.last_output_ms != 0 { st.ring.tail_bytes(4096) } else { Vec::new() }
        };
        if !data.is_empty() {
            let visible: Vec<String> = protocol::strip_ansi(&data)
                .into_iter()
                .map(|line| line.trim().to_owned())
                .filter(|line| !line.is_empty())
                .collect();
            if visible.is_empty() {
                // Pure ConPTY/ANSI control sequences without visible program text never prove startup succeeded.
                healthy_since = None;
            } else {
                let tail = protocol::tail_lines(&data, 16);
                if looks_like_opencode_error(&visible) || looks_like_opencode_error(&tail) {
                    healthy_since = None;
                } else if let Some(since) = healthy_since {
                    if now.saturating_duration_since(since) >= HEALTHY_SETTLE {
                        if let Some(status) = child.try_wait()? { return Ok(Some(status.exit_code() as i64)); }
                        return Ok(None);
                    }
                } else {
                    healthy_since = Some(now);
                }
            }
        }
        let left = deadline.saturating_duration_since(now);
        if left.is_zero() { return Ok(None); }
        std::thread::sleep(left.min(Duration::from_millis(20)));
    }
}

/// PTY output is only evidence for a fixed diagnostic. Never put the original line, echoed
/// prompt, flag value, provider error body, etc. into an RPC error or a saved conversation.
pub(crate) fn opencode_known_error(tail: &[String]) -> Option<&'static str> {
    const MODEL_FLAG: &str = "Unrecognized flag: --model in command opencode";
    protocol::strip_ansi(tail.join("\n").as_bytes()).iter().rev().find_map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("Error: ").unwrap_or(line);
        if line.strip_prefix(MODEL_FLAG).is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(char::is_whitespace)) {
            return Some(MODEL_FLAG);
        }
        if line.starts_with("Managed service port ") && line.contains("is already in use by another process") {
            return Some("el puerto del servicio de OpenCode está en uso");
        }
        ["Invalid configuration", "Model not found"].into_iter().find(|label| {
            line.strip_prefix(*label).is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(':'))
        })
    })
}

pub(crate) fn opencode_exit_message(code: Option<i64>, known: Option<&'static str>) -> String {
    let message = code.map_or_else(|| "El proceso terminó (sin código de salida)".to_owned(),
        |code| format!("El proceso terminó con código {code}"));
    match known {
        Some(detail) => format!("{message}: {detail}"),
        None => format!("{message}. Revisa su terminal para ver el detalle."),
    }
}

/// Reads the first frame of a connection and accepts it only if it is `hello` carrying
/// `token`. Anything else (wrong token, another op, bad JSON, oversize, end of stream)
/// returns `None` and the caller closes the socket without a reply.
pub fn accept_hello(reader: &mut impl std::io::BufRead, token: &str) -> Option<Value> {
    let frame = protocol::read_frame(reader, MAX_FRAME).ok()??;
    let hello: Value = serde_json::from_slice(&frame).ok()?;
    let presented = hello.get("token").and_then(Value::as_str)?;
    let ok = hello.get("op").and_then(Value::as_str) == Some("hello")
        && protocol::constant_time_eq(presented.as_bytes(), token.as_bytes());
    ok.then_some(hello)
}

/// Whether output just read goes to the clients now rather than with the flusher's next pass (`OUTPUT_INTERVAL_MS`):
/// after a quiet interval (a key's echo, a prompt) it is sent as it is read, so typing never waits for the flusher;
/// while it keeps coming (a burst) it is gathered, at most one send per interval besides the flusher's, and a full
/// `OUTPUT_CHUNK` goes at once.
fn send_now(pending: usize, since_sent: Duration) -> bool {
    pending >= OUTPUT_CHUNK || since_sent >= Duration::from_millis(OUTPUT_INTERVAL_MS)
}

fn size_of(request: &Value) -> Option<(u16, u16)> {
    let cols = request.get("cols")?.as_u64()?;
    let rows = request.get("rows")?.as_u64()?;
    let ok = |v: u64| (2..=1000).contains(&v);
    (ok(cols) && ok(rows)).then_some((cols as u16, rows as u16))
}

/// Keeps at most `MAX_EXITED_SESSIONS` exited sessions, dropping the oldest first.
fn prune_exited(sessions: &mut Vec<Arc<Session>>) {
    let mut exited = sessions.iter().filter(|s| !s.state.lock().unwrap().alive).count();
    sessions.retain(|s| {
        if exited > MAX_EXITED_SESSIONS && !s.state.lock().unwrap().alive {
            exited -= 1;
            return false;
        }
        true
    });
}

#[cfg(test)]
#[path = "host/echo_measure.rs"]
mod echo_measure;

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn transient_pty_errors_are_neither_exit_nor_end_of_output() {
        use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock, BrokenPipe};
        let mut waits = [Err(Interrupted.into()), Err(TimedOut.into()), Ok(0i64)].into_iter();
        assert_eq!(retry_pty_io(|| waits.next().unwrap()).unwrap(), 0);
        let mut reads = [Err(WouldBlock.into()), Ok(8usize), Ok(0)].into_iter();
        assert_eq!(retry_pty_io(|| reads.next().unwrap()).unwrap(), 8);
        assert_eq!(retry_pty_io(|| reads.next().unwrap()).unwrap(), 0);
        let mut broken = [Err::<usize, _>(BrokenPipe.into())].into_iter();
        assert_eq!(retry_pty_io(|| broken.next().unwrap()).unwrap_err().kind(), BrokenPipe);
    }

    fn fixture_host() -> Arc<Host> {
        Arc::new(Host {
            token: String::new(), info_path: PathBuf::new(), shim_path: None, trust_writes: false,
            sessions: Mutex::new(Vec::new()), clients: Mutex::new(HashMap::new()),
            next_client: AtomicU64::new(1), lifecycle: Mutex::new(Lifecycle { idle_since: None, exiting: false }),
            programs_cache: Mutex::new(None),
        })
    }

    #[test]
    fn cloud_refuses_extra_fields_even_on_plain_spawn() {
        let host = fixture_host();
        for op in ["spawn", "spawn_launch"] {
            for key in ["model", "sharedCargoTarget", "missionWeb", "env", "argv", "agent"] {
                let mut request = json!({
                    "op": op, "program": "cloud", "resume": "0123456789abcdef0123456789abcdef", "cwd": "",
                });
                request[key] = json!(true);
                assert_eq!(host.handle_request(0, &request).unwrap_err(), TermError::launch_unsupported());
            }
        }
        assert!(host.sessions.lock().unwrap().is_empty());
    }

    fn launch_fixture(program: &str, unix: &str, windows: &str) -> (Arc<Host>, Result<Value, TermError>) {
        let host = fixture_host();
        let argv = if cfg!(windows) { vec!["cmd.exe", "/d", "/c", windows] } else { vec!["/bin/sh", "-c", unix] };
        let resolved = protocol::ResolvedProgram {
            argv: argv.into_iter().map(Into::into).collect(), env: vec![], linked_session_id: None, handoff: None,
        };
        let cwd = std::env::current_dir().unwrap();
        let result = host.spawn_resolved(&json!({}), false, program, cwd.to_str().unwrap(), resolved);
        (host, result)
    }

    #[test]
    fn early_launch_exit_returns_child_code_and_pty_error_instead_of_id() {
        let (_, result) = launch_fixture("opencode", "echo 'Unrecognized flag: --model in command opencode' >&2; exit 1", "echo Unrecognized flag: --model in command opencode 1>&2 & exit /b 1");
        assert_eq!(result.unwrap_err(), TermError::new("launch_exited", "El proceso terminó con código 1: Unrecognized flag: --model in command opencode"));
    }

    #[test]
    fn early_launch_exit_in_a_cli_shim_returns_the_service_error() {
        let (_, result) = launch_fixture("opencode",
            "sleep 1; echo 'Error: Managed service port 28894 on 127.0.0.1 is already in use by another process.' >&2; exit 1",
            "ping -n 2 127.0.0.1 >nul & echo Error: Managed service port 28894 on 127.0.0.1 is already in use by another process. 1>&2 & exit /b 1");
        assert_eq!(result.unwrap_err(), TermError::new("launch_exited", "El proceso terminó con código 1: el puerto del servicio de OpenCode está en uso"));
    }

    #[test]
    fn early_launch_exit_sanitizes_diagnostic_before_reporting_it() {
        let lines = vec!["\x1b[31mError: token=not-for-display\x1b[0m".into(), "Usage: opencode [options]".into()];
        assert_eq!(opencode_exit_message(Some(1), opencode_known_error(&lines)), "El proceso terminó con código 1. Revisa su terminal para ver el detalle.");
        let known = vec!["\x1b[31mError: Unrecognized flag: --model in command opencode 'private model'\x1b[0m".into()];
        assert_eq!(opencode_exit_message(Some(1), opencode_known_error(&known)), "El proceso terminó con código 1: Unrecognized flag: --model in command opencode");
        assert_eq!(opencode_known_error(&["Error: Invalid configuration: '/private/path'".into()]), Some("Invalid configuration"));
        assert_eq!(opencode_known_error(&["Help: Model not found: an example".into()]), None);
    }

    #[test]
    fn remote_tabs_spawn_only_once_per_live_run_under_the_host_lock() {
        let host = fixture_host();
        let cwd = std::env::current_dir().unwrap();
        let link = format!("cloud-{}", "a".repeat(32));
        let open = |cwd: &Path| {
            let argv = if cfg!(windows) { vec!["cmd.exe", "/d", "/c", "set /p line="] } else { vec!["/bin/sh", "-c", "read line"] };
            let program = protocol::ResolvedProgram {
                argv: argv.into_iter().map(Into::into).collect(), env: vec![],
                linked_session_id: Some(link.clone()), handoff: None,
            };
            host.spawn_resolved(&json!({}), false, "cloud", cwd.to_str().unwrap(), program)
        };
        let first = open(&cwd).unwrap();
        let again = open(&cwd);
        let wrong = open(cwd.parent().unwrap());
        let sessions: Vec<_> = host.sessions.lock().unwrap().iter().map(|s| s.id.clone()).collect();
        for id in &sessions { host.handle_request(0, &json!({"op":"kill","id":id})).unwrap(); }
        assert_eq!(again.unwrap(), first);
        assert_eq!(first["linkedSessionId"], link);
        assert_eq!(wrong.unwrap_err(), TermError::bad_request());
        assert_eq!(sessions.len(), 1);
    }

    #[test]
    fn cloud_rejects_screen_answers_but_keeps_keyboard_input() {
        let (host, result) = launch_fixture("cloud", "read line", "set /p line=");
        let id = result.unwrap()["id"].clone();
        let screen = host.handle_request(0, &json!({"op": "screen", "id": id})).unwrap();
        let answer = json!({
            "op": "write_if_screen", "id": id, "screen": screen["lines"], "data": base64::encode(b"x"),
        });
        let err = host.handle_request(0, &answer).unwrap_err();
        assert_eq!(err, TermError::not_found());
        host.handle_request(0, &json!({"op": "write", "id": id, "data": base64::encode(b"y")})).unwrap();
        host.handle_request(0, &json!({"op": "kill", "id": id})).unwrap();
    }

    #[test]
    fn early_launch_exit_allows_a_live_opencode() {
        let (host, result) = launch_fixture("opencode", "read line", "set /p line=");
        let value = result.unwrap();
        let id = value["id"].as_str().unwrap();
        let current = host.find(&json!({"id": id})).unwrap().info();
        assert!(current.alive);
        assert_eq!(current.exit_code, None);
        host.handle_request(0, &json!({"op": "kill", "id": id})).unwrap();
    }

    #[test]
    fn early_launch_exit_returns_fast_once_opencode_produces_healthy_output() {
        let started = Instant::now();
        let (host, result) = launch_fixture("opencode", "echo 'opencode ready'; read line", "echo opencode ready & set /p line=");
        let elapsed = started.elapsed();
        let value = result.unwrap();
        let id = value["id"].as_str().unwrap();
        assert!(elapsed < Duration::from_millis(1400), "healthy OpenCode output should return early instead of waiting 2s (took {elapsed:?})");
        host.handle_request(0, &json!({"op": "kill", "id": id})).unwrap();
    }

    #[test]
    fn programs_rpc_reuses_short_ttl_cache_within_window() {
        let host = fixture_host();
        let first = host.handle_request(0, &json!({"op": "programs"})).unwrap();
        assert!(host.programs_cache.lock().unwrap().is_some());
        let second = host.handle_request(0, &json!({"op": "programs"})).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn early_launch_exit_preserves_other_programs_spawn_acknowledgement() {
        let (_, result) = launch_fixture("claude", "exit 1", "exit /b 1");
        assert!(result.unwrap()["id"].is_string());
    }

    #[test]
    fn cloud_keeps_environment_scrubbing_without_pty_overrides() {
        let mut cmd = CommandBuilder::from_argv(vec!["fixture".into()]);
        cmd.env("TERM", "original");
        cmd.env("COLORTERM", "original");
        cmd.env("GH_TOKEN", "fixture");
        let cmd = configure_pty_command(cmd, Path::new("worktree"), "cloud");
        assert_eq!(cmd.get_env("TERM"), Some(OsStr::new("original")));
        assert_eq!(cmd.get_env("COLORTERM"), Some(OsStr::new("original")));
        assert!(cmd.get_env("GH_TOKEN").is_none());
    }

    #[test]
    fn opencode_pwd_is_the_validated_terminal_folder_not_the_hosts_folder() {
        for (program, expected) in [("opencode", "worktree"), ("claude", "host"), ("codex", "host"), ("agy", "host"), ("gentle-shell", "host")] {
            let mut cmd = CommandBuilder::from_argv(vec!["fixture".into()]);
            cmd.env("PWD", "host");
            let cmd = configure_pty_command(cmd, Path::new("worktree"), program);
            assert_eq!(cmd.get_env("PWD"), Some(OsStr::new(expected)), "{program}");
        }
    }

    fn assert_pty_removes_keys(anthropic: &str, openai: &str) {
        let mut cmd = CommandBuilder::from_argv(vec!["fixture.exe".into()]);
        cmd.env(anthropic, "synthetic");
        cmd.env(openai, "synthetic");
        cmd.env("TAVILY_API_KEY", "synthetic");
        cmd.env("TAVILY_API_KEY_FILE", "synthetic");
        for key in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "TAVILY_API_KEY", "TAVILY_API_KEY_FILE"] {
            assert!(cmd.get_env(key) == Some(OsStr::new("synthetic")), "fixture missing {key}");
        }
        let cmd = configure_pty_command(cmd, Path::new("fixture-dir"), "opencode");
        for key in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "TAVILY_API_KEY", "TAVILY_API_KEY_FILE", anthropic, openai] {
            assert!(cmd.get_env(key).is_none(), "{key} present");
        }
    }

    #[test]
    fn pty_command_excludes_direct_provider_keys() {
        assert_pty_removes_keys("ANTHROPIC_API_KEY", "OPENAI_API_KEY");
    }

    #[cfg(windows)]
    #[test]
    fn pty_command_excludes_mixed_case_direct_provider_keys_on_windows() {
        assert_pty_removes_keys("Anthropic_Api_Key", "openai_API_KEY");
    }

    #[test]
    fn pty_command_keeps_other_environment_and_terminal_overrides() {
        let mut cmd = CommandBuilder::from_argv(vec!["fixture.exe".into()]);
        cmd.env("AETHER_TEST_PTY_SENTINEL", "keep");
        cmd.env("ANTHROPIC_API_KEY_FILE", "keep");
        cmd.env("CLAUDE_CONFIG_DIR", "claude-home");
        cmd.env("CODEX_HOME", "codex-home");
        cmd.env("HTTPS_PROXY", "http://proxy.invalid:8080");
        cmd.env("TERM", "old-term");
        cmd.env("COLORTERM", "old-color");
        let cmd = configure_pty_command(cmd, Path::new("fixture-dir"), "claude");
        for (key, expected) in [
            ("AETHER_TEST_PTY_SENTINEL", "keep"),
            ("ANTHROPIC_API_KEY_FILE", "keep"),
            ("CLAUDE_CONFIG_DIR", "claude-home"),
            ("CODEX_HOME", "codex-home"),
            ("HTTPS_PROXY", "http://proxy.invalid:8080"),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
        ] {
            assert!(cmd.get_env(key) == Some(OsStr::new(expected)), "unexpected {key}");
        }
    }

    #[test]
    fn pty_command_removes_common_cloud_and_provider_credentials() {
        let mut cmd = CommandBuilder::from_argv(vec!["fixture.exe".into()]);
        let secrets = [
            "GITHUB_TOKEN", "GH_TOKEN", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN",
            "GOOGLE_API_KEY", "GOOGLE_APPLICATION_CREDENTIALS", "AZURE_CLIENT_SECRET", "HF_TOKEN",
            "HUGGINGFACE_HUB_TOKEN",
        ];
        for key in secrets { cmd.env(key, "synthetic-secret"); }
        let cmd = configure_pty_command(cmd, Path::new("fixture-dir"), "codex");
        for key in secrets { assert!(cmd.get_env(key).is_none(), "{key} present"); }
    }

    #[test]
    fn coordinator_identity_follows_an_opted_in_terminal_and_preserves_the_binary_override() {
        let mut cmd = CommandBuilder::from_argv(vec!["fixture.exe".into()]);
        cmd.env_remove("AETHER_AGENT_ID");
        cmd.env("AETHER_WORKTREES_BIN", "explicit");
        apply_resource_environment(&mut cmd, None, "disabled");
        assert!(cmd.get_env("AETHER_AGENT_ID").is_none());
        apply_resource_environment(&mut cmd, Some(Path::new("shims")), "agent-a");
        assert_eq!(cmd.get_env("AETHER_AGENT_ID"), Some(OsStr::new("agent-a")));
        assert_eq!(cmd.get_env("AETHER_WORKTREES_BIN"), Some(OsStr::new("explicit")));
    }

    #[test]
    fn mission_pty_defaults_to_one_cargo_target_per_repository() {
        struct Temp(std::path::PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
        }
        let temp = Temp(std::env::temp_dir().join(format!("mission-cargo-{}", uuid::Uuid::new_v4())));
        let repo = temp.0.join("repo");
        let git = repo.join(".git");
        std::fs::create_dir_all(&git).unwrap();
        let expected = temp.0.canonicalize().unwrap().join("repo.aether-target");
        let key = "CARGO_TARGET_DIR";
        for name in ["one", "two"] {
            let wt = temp.0.join(name);
            let admin = git.join("worktrees").join(name);
            std::fs::create_dir_all(wt.join("src-tauri")).unwrap();
            std::fs::create_dir_all(&admin).unwrap();
            std::fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
            std::fs::write(admin.join("gitdir"), format!("{}\n", wt.join(".git").display())).unwrap();
            std::fs::write(admin.join("commondir"), "../..\n").unwrap();
            let mut cmd = CommandBuilder::from_argv(vec!["fixture.exe".into()]);
            cmd.env_remove(key);
            apply_shared_cargo_target(&mut cmd, &wt, false);
            assert_eq!(cmd.get_env(key), None, "ordinary spawn is unchanged");
            apply_shared_cargo_target(&mut cmd, &wt.join("src-tauri"), true);
            assert_eq!(cmd.get_env(key), Some(expected.as_os_str()));
            for existing in ["chosen-target", ""] {
                cmd.env(key, existing);
                apply_shared_cargo_target(&mut cmd, &wt, true);
                assert_eq!(cmd.get_env(key), Some(OsStr::new(existing)));
            }
        }
        assert!(!expected.exists(), "launch configuration does not create the target folder");
    }

    #[cfg(unix)]
    #[test]
    fn lock_name_depends_on_the_directory_and_on_its_case() {
        let a = lock_name(Path::new("/home/x/.local/state/aether/terminal-host"));
        let b = lock_name(Path::new("/home/X/.local/state/aether/terminal-host"));
        let c = lock_name(Path::new("/tmp/other"));
        assert_eq!(a, lock_name(Path::new("/home/x/.local/state/aether/terminal-host")));
        assert_ne!(a, b, "two folders that differ only in case are two folders on Unix");
        assert_ne!(a, c);
        assert!(a.starts_with("Local\\agent-radar-terminal-host-"));
    }

    #[cfg(windows)]
    #[test]
    fn lock_name_depends_on_the_directory_but_not_its_case() {
        let a = lock_name(Path::new("C:\\Users\\x\\AppData\\Local\\agent-radar\\terminal-host"));
        let b = lock_name(Path::new("c:\\users\\X\\appdata\\local\\agent-radar\\terminal-host"));
        let c = lock_name(Path::new("C:\\Temp\\other"));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with("Local\\agent-radar-terminal-host-"));
    }

    #[test]
    fn hello_needs_the_exact_token_as_the_first_frame() {
        let token = "ab".repeat(32);
        let accept = |input: Vec<u8>| accept_hello(&mut std::io::Cursor::new(input), &token);
        let hello = |t: &str| format!("{{\"rid\":1,\"op\":\"hello\",\"token\":\"{t}\"}}\n").into_bytes();

        assert!(accept(hello(&token)).is_some());
        assert!(accept(hello(&"ab".repeat(31))).is_none(), "wrong token");
        assert!(accept(hello(&format!("{token}00"))).is_none(), "longer token");
        assert!(accept(hello("")).is_none(), "empty token");
        assert!(accept(format!("{{\"rid\":1,\"op\":\"list\",\"token\":\"{token}\"}}\n").into_bytes()).is_none(), "not a hello");
        assert!(accept(b"{\"rid\":1,\"op\":\"hello\"}\n".to_vec()).is_none(), "missing token");
        assert!(accept(b"not json\n".to_vec()).is_none(), "bad json");
        assert!(accept(Vec::new()).is_none(), "end of stream");
        let mut huge = hello(&token);
        huge.splice(0..0, std::iter::repeat(b' ').take(MAX_FRAME));
        assert!(accept(huge).is_none(), "oversize frame");
    }

    #[test]
    fn sizes_must_be_sane() {
        assert_eq!(size_of(&json!({"cols": 80, "rows": 24})), Some((80, 24)));
        assert_eq!(size_of(&json!({"cols": 0, "rows": 24})), None);
        assert_eq!(size_of(&json!({"cols": 80, "rows": 70000})), None);
        assert_eq!(size_of(&json!({"cols": "80", "rows": 24})), None);
        assert_eq!(size_of(&json!({"rows": 24})), None);
    }

    #[test]
    fn output_after_a_quiet_interval_is_sent_at_once_and_a_burst_waits_for_the_flusher_unless_a_chunk_is_full() {
        let interval = Duration::from_millis(OUTPUT_INTERVAL_MS);
        // A key's echo after the session was quiet: sent as it is read.
        assert!(send_now(1, interval));
        assert!(send_now(1, Duration::from_secs(5)));
        // More output right after a send: gathered for the flusher's next pass.
        assert!(!send_now(1, Duration::ZERO));
        assert!(!send_now(OUTPUT_CHUNK - 1, interval - Duration::from_millis(1)));
        // A full chunk never waits.
        assert!(send_now(OUTPUT_CHUNK, Duration::ZERO));
    }

    #[test]
    fn rpc_control_frames_bypass_output_flood_and_overflow_drops_oldest_output_without_closing() {
        let q = ClientQueue::new();
        // Flood far beyond OUTPUT_QUEUE; queue stays open and retains the newest OUTPUT_QUEUE frames.
        for i in 0..(OUTPUT_QUEUE + 50) {
            assert!(q.push_output(Arc::from(format!("out-{i}"))));
        }
        // Enqueue two RPC control replies after the output flood.
        assert!(q.push_control(Arc::from("rpc-1")));
        assert!(q.push_control(Arc::from("rpc-2")));

        // Control replies must drain BEFORE any queued output frame (zero head-of-line blocking).
        assert_eq!(q.pop().as_deref(), Some("rpc-1"));
        assert_eq!(q.pop().as_deref(), Some("rpc-2"));

        // Remaining output frames start at 50 (oldest 50 dropped) and preserve newest order.
        assert_eq!(q.pop().as_deref(), Some("out-50"));
        for _ in 1..(OUTPUT_QUEUE - 1) {
            assert!(q.pop().is_some());
        }
        assert_eq!(q.pop().as_deref(), Some(format!("out-{}", OUTPUT_QUEUE + 49).as_str()));

        // A genuinely stuck control queue still closes and returns false so dead clients are evicted.
        for i in 0..RPC_QUEUE {
            assert!(q.push_control(Arc::from(format!("ctrl-{i}"))));
        }
        assert!(!q.push_control(Arc::from("ctrl-overflow")));
        assert!(!q.push_output(Arc::from("after-close")));
    }
}
