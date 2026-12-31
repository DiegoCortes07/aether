//! Shared turn-bound slots and persistent MCP bridge lifecycle for warm CLI workers.
//!
//! Warm provider processes (Claude Code, Codex, AGY, OpenCode) keep a single long-lived
//! `mcp_bridge` endpoint and child process alive across turns while strictly isolating
//! per-turn tool hosts and per-turn native console grants:
//!
//! - [`TurnSlot`] fails closed whenever no turn is attached (`active == None`), drops its
//!   read lock before invoking the active [`ToolHost`] so parallel read-only tool calls
//!   never serialize on the slot lock, and clears automatically on guard drop (including
//!   panic unwind).
//! - [`ConsoleSlot`] holds the active turn's [`native_console::Access`] with the same
//!   fail-closed and panic-safe RAII contract, so a previous turn's directory grant can
//!   never leak into the next turn or an idle warm worker.
//! - [`PersistentBridge`] owns one `mcp_bridge` server thread, its private [`SecretFile`],
//!   a shared [`TurnSlot`], and clean shutdown on [`Drop`].
use super::mcp_bridge::{self, Reach, SecretFile};
use super::mcp_rpc::{self, ToolHost, ToolResult};
use super::native_console::Access;
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long an idle warm CLI worker stays alive before being reaped.
pub(crate) const WARM_IDLE_LIMIT: Duration = Duration::from_secs(300);
/// Maximum turns/sessions served by one warm CLI worker before recycling.
pub(crate) const WARM_MAX_SESSIONS: usize = 32;

const INACTIVE_TURN_ERROR: &str = "no active AETHER turn";
const INACTIVE_CONSOLE_ERROR: &str = "Este permiso ya no es válido. No se autorizó nada.";

/// Extracts the `aether-tui` bridge executable path from a turn's `mcp_config` JSON.
pub(crate) fn bridge_exe_from_config(mcp_config: &Value) -> Option<PathBuf> {
    let aether = mcp_config.get("mcpServers")?.get(mcp_rpc::SERVER_NAME)?;
    let command = aether.get("command")?.as_str().filter(|c| !c.is_empty())?;
    let args = aether.get("args")?.as_array()?;
    let is_bridge = args.first().and_then(Value::as_str) == Some(mcp_bridge::FLAG);
    is_bridge.then(|| PathBuf::from(command))
}

/// Deterministic byte signature of a tool catalog for warm worker schema-change detection.
pub(crate) fn tools_signature(tools: &[Value]) -> Vec<u8> {
    serde_json::to_vec(tools).unwrap_or_default()
}

/// Turn-gated [`ToolHost`] backing a warm worker's persistent `mcp_bridge`.
/// Fails closed whenever no turn is attached and drops its read lock before
/// dispatching into the active host so parallel read-only calls never serialize.
pub(crate) struct TurnSlot {
    active: RwLock<Option<Arc<dyn ToolHost + Send + Sync>>>,
    listed_ever: AtomicBool,
    tools_sig: Mutex<Vec<u8>>,
    in_flight: AtomicU64,
}

impl Default for TurnSlot {
    fn default() -> Self { Self::new() }
}

impl TurnSlot {
    pub(crate) fn new() -> Self {
        Self {
            active: RwLock::new(None),
            listed_ever: AtomicBool::new(false),
            tools_sig: Mutex::new(Vec::new()),
            in_flight: AtomicU64::new(0),
        }
    }

    /// Attaches `host` for the lifetime of the returned guard. Dropping the guard
    /// (including during panic unwind) clears the slot back to `None`.
    pub(crate) fn attach(&self, host: Arc<dyn ToolHost + Send + Sync>) -> TurnSlotGuard<'_> {
        *self.active.write().unwrap_or_else(|e| e.into_inner()) = Some(host);
        TurnSlotGuard { slot: self }
    }

    /// Explicitly detaches any active host.
    pub(crate) fn clear(&self) {
        *self.active.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(crate) fn is_attached(&self) -> bool {
        self.active.read().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    pub(crate) fn listed_ever(&self) -> bool {
        self.listed_ever.load(Ordering::Acquire)
    }

    pub(crate) fn known_tools_sig(&self) -> Vec<u8> {
        self.tools_sig.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn in_flight(&self) -> u64 {
        self.in_flight.load(Ordering::Acquire)
    }

    fn active_host(&self) -> Option<(Arc<dyn ToolHost + Send + Sync>, TurnDispatch<'_>)> {
        let active = self.active.read().unwrap_or_else(|e| e.into_inner());
        let host = active.as_ref()?.clone();
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        Some((host, TurnDispatch(self)))
    }
}

struct TurnDispatch<'a>(&'a TurnSlot);
impl Drop for TurnDispatch<'_> {
    fn drop(&mut self) { self.0.in_flight.fetch_sub(1, Ordering::AcqRel); }
}

/// RAII guard that detaches a [`TurnSlot`] on drop (including panic unwind).
pub(crate) struct TurnSlotGuard<'a> {
    slot: &'a TurnSlot,
}

impl Drop for TurnSlotGuard<'_> {
    fn drop(&mut self) {
        self.slot.clear();
    }
}

impl ToolHost for TurnSlot {
    fn tools(&self) -> Vec<Value> {
        let Some((host, _dispatch)) = self.active_host() else { return Vec::new(); };
        let list = host.tools();
        if !list.is_empty() {
            *self.tools_sig.lock().unwrap_or_else(|e| e.into_inner()) = tools_signature(&list);
            self.listed_ever.store(true, Ordering::Release);
        }
        list
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        let Some((host, _dispatch)) = self.active_host() else {
            return (INACTIVE_TURN_ERROR.to_owned(), true);
        };
        host.call(name, args)
    }

    fn call_rich(&self, name: &str, args: Value) -> ToolResult {
        let Some((host, _dispatch)) = self.active_host() else {
            return ToolResult { text: INACTIVE_TURN_ERROR.to_owned(), is_error: true, images: Vec::new() };
        };
        host.call_rich(name, args)
    }

    fn take_list_changed(&self) -> bool {
        self.active_host().is_some_and(|(host, _dispatch)| host.take_list_changed())
    }
}

/// Turn-gated native console grant slot for warm CLI workers.
/// Fails closed when unattached and clears automatically on guard drop (including panic unwind).
pub(crate) struct ConsoleSlot {
    active: RwLock<Option<Arc<Access>>>,
}

impl Default for ConsoleSlot {
    fn default() -> Self { Self::new() }
}

impl ConsoleSlot {
    pub(crate) fn new() -> Self {
        Self { active: RwLock::new(None) }
    }

    /// Attaches an optional turn console grant for the lifetime of the returned guard.
    /// Dropping the guard always resets the slot to `None`.
    pub(crate) fn attach(&self, access: Option<Arc<Access>>) -> ConsoleSlotGuard<'_> {
        *self.active.write().unwrap_or_else(|e| e.into_inner()) = access;
        ConsoleSlotGuard { slot: self }
    }

    pub(crate) fn clear(&self) {
        *self.active.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(crate) fn current(&self) -> Option<Arc<Access>> {
        self.active.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Fail-closed synchronous console command approval. Drops the slot read lock
    /// before blocking on user confirmation.
    pub(crate) fn approve(&self, tool: &str, exact_command: &str, cwd: &Path, cancel: &AtomicBool) -> Result<(), String> {
        let Some(access) = self.current() else { return Err(INACTIVE_CONSOLE_ERROR.to_owned()); };
        access.approve(tool, exact_command, cwd, cancel)
    }

    /// Fail-closed observed provider-read check. Drops the slot read lock before calling into `Access`.
    pub(crate) fn observed_provider_read(&self, command: &str, cancel: &AtomicBool) -> bool {
        let Some(access) = self.current() else { return false; };
        access.observed_provider_read(command, cancel)
    }
}

/// RAII guard that detaches a [`ConsoleSlot`] on drop (including panic unwind).
pub(crate) struct ConsoleSlotGuard<'a> {
    slot: &'a ConsoleSlot,
}

impl Drop for ConsoleSlotGuard<'_> {
    fn drop(&mut self) {
        self.slot.clear();
    }
}

/// Long-lived local `mcp_bridge` endpoint bound to a [`TurnSlot`] for warm CLI workers.
/// Serves bounded concurrent authenticated relay connections (e.g. per-thread relays spawned by
/// `codex app-server`) against the same turn-gated [`TurnSlot`], and joins all connection threads
/// cleanly on [`Drop`].
pub(crate) struct PersistentBridge {
    label: String,
    secret: SecretFile,
    slot: Arc<TurnSlot>,
    stop: Arc<AtomicBool>,
    reach: Arc<Reach>,
    thread: Option<JoinHandle<()>>,
}

impl PersistentBridge {
    /// Binds a new private bridge endpoint, writes its owner-private token handoff file,
    /// and starts serving requests through a fresh [`TurnSlot`].
    pub(crate) fn start() -> io::Result<Self> {
        let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
        let secret = SecretFile::create(&token)?;
        let slot = Arc::new(TurnSlot::new());
        let stop = Arc::new(AtomicBool::new(false));
        let reach = Arc::new(Reach::default());
        let thread = mcp_bridge::serve_watched(&label, &token, slot.clone(), stop.clone(), reach.clone())?;
        Ok(Self { label, secret, slot, stop, reach, thread: Some(thread) })
    }

    pub(crate) fn label(&self) -> &str { &self.label }

    pub(crate) fn token_path(&self) -> &Path { self.secret.path() }

    pub(crate) fn mcp_config(&self, bridge_exe: &Path) -> Value {
        mcp_bridge::mcp_config(bridge_exe, &self.label, self.secret.path())
    }

    pub(crate) fn slot(&self) -> &Arc<TurnSlot> { &self.slot }

    pub(crate) fn reach(&self) -> &Arc<Reach> { &self.reach }

    pub(crate) fn attach(&self, host: Arc<dyn ToolHost + Send + Sync>) -> TurnSlotGuard<'_> {
        self.slot.attach(host)
    }
}

impl Drop for PersistentBridge {
    fn drop(&mut self) {
        self.slot.clear();
        self.stop.store(true, Ordering::SeqCst);
        mcp_bridge::wake(&self.label);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Barrier;

    struct StubHost {
        tag: &'static str,
        changed: AtomicBool,
        barrier: Option<Arc<Barrier>>,
    }

    impl StubHost {
        fn new(tag: &'static str) -> Arc<Self> {
            Arc::new(Self { tag, changed: AtomicBool::new(false), barrier: None })
        }
    }

    impl ToolHost for StubHost {
        fn tools(&self) -> Vec<Value> {
            vec![json!({"name": self.tag, "description": "stub", "inputSchema": {"type": "object"}})]
        }

        fn call(&self, name: &str, _args: Value) -> (String, bool) {
            if let Some(barrier) = &self.barrier {
                barrier.wait();
            }
            (format!("{}:{name}", self.tag), false)
        }

        fn take_list_changed(&self) -> bool {
            self.changed.swap(false, Ordering::SeqCst)
        }
    }

    #[test]
    fn turn_slot_fails_closed_between_turns_and_clears_on_panic() {
        let slot = TurnSlot::new();
        assert!(!slot.is_attached());
        assert!(slot.tools().is_empty());
        assert_eq!(slot.call("list_projects", json!({})), (INACTIVE_TURN_ERROR.to_owned(), true));
        assert!(slot.call_rich("list_projects", json!({})).is_error);
        assert!(!slot.take_list_changed());

        let first = StubHost::new("turn1");
        {
            let _guard = slot.attach(first);
            assert!(slot.is_attached());
            assert_eq!(slot.tools().len(), 1);
            assert!(slot.listed_ever());
            assert!(!slot.known_tools_sig().is_empty());
            assert_eq!(slot.call("ping", json!({})), ("turn1:ping".to_owned(), false));
        }
        assert!(!slot.is_attached());
        assert_eq!(slot.call("ping", json!({})).1, true);

        let second = StubHost::new("turn2");
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = slot.attach(second);
            assert_eq!(slot.call("ping", json!({})), ("turn2:ping".to_owned(), false));
            panic!("simulated turn panic");
        }));
        assert!(panicked.is_err());
        assert!(!slot.is_attached());
        assert_eq!(slot.in_flight(), 0);
        assert_eq!(slot.call("ping", json!({})), (INACTIVE_TURN_ERROR.to_owned(), true));
    }

    #[test]
    fn turn_slot_allows_parallel_calls_without_holding_slot_lock() {
        let slot = Arc::new(TurnSlot::new());
        let barrier = Arc::new(Barrier::new(2));
        let host = Arc::new(StubHost { tag: "par", changed: AtomicBool::new(false), barrier: Some(barrier) });
        let _guard = slot.attach(host);
        std::thread::scope(|s| {
            let a = s.spawn(|| slot.call("a", json!({})));
            let b = s.spawn(|| slot.call("b", json!({})));
            assert_eq!(a.join().unwrap(), ("par:a".to_owned(), false));
            assert_eq!(b.join().unwrap(), ("par:b".to_owned(), false));
        });
        assert_eq!(slot.in_flight(), 0);
    }

    #[test]
    fn console_slot_fails_closed_between_turns_and_clears_on_panic() {
        let slot = ConsoleSlot::new();
        let cancel = AtomicBool::new(false);
        let dir = PathBuf::from("C:/workspace/repo");
        assert!(slot.current().is_none());
        assert!(slot.approve("Bash", "git status", &dir, &cancel).is_err());
        assert!(!slot.observed_provider_read("git status", &cancel));

        let access = Access::fixture(dir.clone(), true);
        {
            let _guard = slot.attach(Some(access));
            assert!(slot.approve("Bash", "git status", &dir, &cancel).is_ok());
        }
        assert!(slot.current().is_none());
        assert!(slot.approve("Bash", "git status", &dir, &cancel).is_err());

        let access = Access::fixture(dir.clone(), true);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = slot.attach(Some(access));
            assert!(slot.current().is_some());
            panic!("simulated console panic");
        }));
        assert!(panicked.is_err());
        assert!(slot.current().is_none());
        assert!(slot.approve("Bash", "git status", &dir, &cancel).is_err());
    }

    #[test]
    fn persistent_bridge_swaps_hosts_across_turns_and_cleans_up_on_drop() {
        let bridge = PersistentBridge::start().expect("bridge starts");
        let token_path = bridge.token_path().to_path_buf();
        assert!(token_path.is_file());
        let cfg = bridge.mcp_config(Path::new("aether-tui"));
        assert_eq!(bridge_exe_from_config(&cfg), Some(PathBuf::from("aether-tui")));
        let token = mcp_bridge::read_token_file(&token_path).expect("token readable");
        let mut client = mcp_bridge::Client::connect(bridge.label(), &token, Duration::from_secs(2)).expect("connect");

        let rpc = |client: &mut mcp_bridge::Client, id: u64, method: &str, params: Value| -> Value {
            let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
            let lines = client.exchange(&req).expect("exchange");
            serde_json::from_str(&lines[0]).expect("json reply")
        };

        // Unattached turn fails closed.
        let closed = rpc(&mut client, 1, "tools/call", json!({"name": "ping", "arguments": {}}));
        assert_eq!(closed["result"]["isError"], json!(true));

        // Turn 1 host.
        {
            let _g1 = bridge.attach(StubHost::new("first"));
            let list = rpc(&mut client, 2, "tools/list", json!({}));
            assert_eq!(list["result"]["tools"][0]["name"], json!("first"));
            let call = rpc(&mut client, 3, "tools/call", json!({"name": "ping", "arguments": {}}));
            assert_eq!(call["result"]["content"][0]["text"], json!("first:ping"));
        }

        // Between turns fails closed again.
        let between = rpc(&mut client, 4, "tools/call", json!({"name": "ping", "arguments": {}}));
        assert_eq!(between["result"]["isError"], json!(true));

        // Turn 2 host over the same live bridge connection.
        {
            let _g2 = bridge.attach(StubHost::new("second"));
            let call = rpc(&mut client, 5, "tools/call", json!({"name": "pong", "arguments": {}}));
            assert_eq!(call["result"]["content"][0]["text"], json!("second:pong"));
        }

        drop(client);
        drop(bridge);
        assert!(!token_path.exists(), "SecretFile must be removed when PersistentBridge drops");
    }

    #[test]
    fn persistent_bridge_serves_concurrent_relays_and_tears_down_cleanly_while_idle() {
        use std::sync::mpsc;
        use std::time::Instant;

        let bridge = PersistentBridge::start().expect("bridge starts");
        let token_path = bridge.token_path().to_path_buf();
        let token = mcp_bridge::read_token_file(&token_path).expect("token readable");
        let reach = bridge.reach().clone();

        let rpc = |client: &mut mcp_bridge::Client, id: u64, method: &str, params: Value| -> Value {
            let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
            let lines = client.exchange(&req).expect("exchange");
            serde_json::from_str(&lines[0]).expect("json reply")
        };

        // Connection #1 authenticates on Turn 1 and stays open idle (simulating a warm Codex thread).
        let mut first = mcp_bridge::Client::connect(bridge.label(), &token, Duration::from_secs(2))
            .expect("first relay connects");
        {
            let _g1 = bridge.attach(StubHost::new("thread1"));
            let init = rpc(&mut first, 1, "initialize", json!({"protocolVersion": "2024-11-05"}));
            assert!(init.get("result").is_some(), "initialize must succeed: {init}");
            let call = rpc(&mut first, 2, "tools/call", json!({"name": "ping", "arguments": {}}));
            assert_eq!(call["result"]["content"][0]["text"], json!("thread1:ping"));
        }
        assert!(reach.authenticated());
        assert_eq!(reach.active_authenticated(), 1);

        // Connection #2 connects concurrently on Turn 2 while Connection #1 remains open and idle.
        let mut second = {
            let _g2 = bridge.attach(StubHost::new("thread2"));
            let started = Instant::now();
            let mut second = mcp_bridge::Client::connect(bridge.label(), &token, Duration::from_millis(500))
                .expect("second relay must connect concurrently without blocking on idle Connection #1");
            let rpc_started = Instant::now();
            let init = rpc(&mut second, 10, "initialize", json!({"protocolVersion": "2024-11-05"}));
            assert!(init.get("result").is_some(), "second initialize must succeed: {init}");
            let list = rpc(&mut second, 11, "tools/list", json!({}));
            assert_eq!(list["result"]["tools"][0]["name"], json!("thread2"));
            let call = rpc(&mut second, 12, "tools/call", json!({"name": "status", "arguments": {}}));
            assert_eq!(call["result"]["content"][0]["text"], json!("thread2:status"));
            assert!(
                rpc_started.elapsed() < Duration::from_millis(100),
                "concurrent initialize+tools/list+tools/call took {:?} (total {:?})",
                rpc_started.elapsed(),
                started.elapsed(),
            );
            assert!(
                started.elapsed() < Duration::from_secs(1),
                "concurrent connect+RPCs stalled for {:?}",
                started.elapsed(),
            );
            assert_eq!(reach.active_authenticated(), 2);

            // Connection #1 remains live and undisturbed, now observing Turn 2's host.
            let c1_call = rpc(&mut first, 3, "tools/call", json!({"name": "still_alive", "arguments": {}}));
            assert_eq!(c1_call["result"]["content"][0]["text"], json!("thread2:still_alive"));
            second
        };

        // Drop PersistentBridge while BOTH authenticated relays are still open and idle:
        // must stop the listener and join every connection thread promptly without hanging.
        let (done_tx, done_rx) = mpsc::channel();
        let drop_started = Instant::now();
        std::thread::spawn(move || {
            drop(bridge);
            let _ = done_tx.send(());
        });
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("PersistentBridge::drop must join all idle concurrent relay threads promptly");
        assert!(drop_started.elapsed() < Duration::from_secs(2));
        assert!(reach.authenticated(), "Reach::authenticated remains monotonic");
        assert_eq!(reach.active_authenticated(), 0, "all connection threads must have exited before drop returned");
        assert!(!token_path.exists(), "SecretFile must be removed when PersistentBridge drops");

        // Both closed client handles now fail closed on any further exchange.
        assert!(first.exchange(&json!({"jsonrpc": "2.0", "id": 99, "method": "ping", "params": {}}).to_string()).is_err());
        assert!(second.exchange(&json!({"jsonrpc": "2.0", "id": 100, "method": "ping", "params": {}}).to_string()).is_err());
    }
}
