//! Native MCP runner for AGY (`agy acp`) over an isolated per-turn `--gemini-dir` and restricted `radar-native` agent.
//!
//! Isolation rules for the AGY adapter (see `docs/aether-native-tools.md`):
//! - `radar-native` (`tools: []`, `excludeDefaultComponents: true`, `inheritMcp: true`) removes every built-in AGY tool
//!   (`read_file`, `write_file`, `edit_file`, `run_command`, `search_web`, subagents).
//! - A per-turn `--gemini-dir` contains `config/mcp_config.json` with ONLY the `aether` stdio bridge relay
//!   (`aether-tui --mcp-bridge --pipe <label> --token-file <private-path>`) plus read-only auth links/copies from `~/.gemini`
//!   (no file of `~/.gemini` or `~/.agents` is written by Radar; the only opt-in agent file is a separate Radar-owned
//!   `radar-native-console.md` in Aether's assistant workspace, never a user's profile; `antigravity-cli` is a junction/symlink, so AGY's own
//!   conversation and cache writes still land in the user's real `~/.gemini/antigravity-cli`, as in any AGY run).
//! - Every `session/request_permission` and `session/update` (`tool_call` / `tool_call_update`) is validated against a
//!   strict fail-closed allowlist: `call_mcp_tool` may target only `ServerName == "aether"` (or `mcp_aether_<tool>`),
//!   and a native `run_command` is available only to a granted chat session after one-shot workspace approval. Anything
//!   else cancels the session and fails closed with `tool_use`.
use crate::aether::latency::NativeTiming;
#[cfg(test)]
use crate::aether::mcp_bridge;
use crate::aether::mcp_rpc::{self, ToolHost};
use crate::aether::native_turn::{NativeAnswer, NativeRequest, NativeRunner, NativeSession};
#[cfg(test)]
use crate::aether::warm_slot::TurnSlot;
use crate::aether::warm_slot::{
    bridge_exe_from_config, tools_signature, ConsoleSlot, PersistentBridge, WARM_IDLE_LIMIT,
    WARM_MAX_SESSIONS,
};
use crate::assistant::{valid_model, AssistantError};
use crate::assistant_agy::{parse_usage, provider_error, unknown_model};
use crate::opencode_process::{Failure, PersistentChild};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::RecvTimeoutError,
        Arc, Condvar, Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime},
};

pub(crate) const NATIVE_AGENT_NAME: &str = "radar-native";
const NATIVE_CONSOLE_AGENT_NAME: &str = "radar-native-console";
/// Keep the public error stable while distinguishing a dead ACP pipe from policy, credentials,
/// configuration and explicit provider refusals.
pub(crate) const DISCONNECTED: &str = "agy_acp_disconnected";

fn disconnected(message: &str) -> AssistantError {
    AssistantError { detail: Some(DISCONNECTED.into()), ..AssistantError::new("provider", message) }
}
/// Hard cap on a single JSON-RPC line from `agy acp` (matches Claude/Codex native runners).
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// Prefix for per-turn staged `--gemini-dir` directories in the system temp dir.
const STAGED_PREFIX: &str = "aether-agy-home-";
/// Stale staged directories older than this are swept opportunistically.
const STALE_AGE: Duration = Duration::from_secs(600);
/// Call budget multiplier when ACP has no explicit turn marker (matches Codex native runner).
const CALLS_PER_TURN: usize = 3;
/// Maximum concurrent warm `agy acp` workers kept in the keyed LRU pool (e.g. plain chat,
/// scoped observation, and per-folder console chat without evicting one another).
const MAX_WARM_SLOTS: usize = 3;
/// Bounded close-ACK wait used ONLY for legacy pooled servers that lack `loadSession`.
const CLOSE_ACK_CAP: Duration = Duration::from_millis(40);
/// Maximum wait for background prewarm `initialize` before giving up silently.
const PREWARM_INIT_TIMEOUT: Duration = Duration::from_secs(20);

fn load_fallback_diagnostic(rejected: bool) -> &'static str {
    if rejected {
        "AETHER AGY session/load was rejected; starting a fresh session"
    } else {
        "AETHER AGY does not support session/load; starting a fresh session"
    }
}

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
Call AETHER's tools exclusively through `call_mcp_tool` with `ServerName: \"aether\"` (or `mcp_aether_<tool>` if declared directly), passing a JSON object matching the inline Tool schemas as `Arguments`.
Use AETHER's own `memory_projects`, `memory_context`, `memory_search`, and `memory_observation` tools (on `ServerName: \"aether\"`) for Engram memory.
Never attempt to call `list_resources`, `read_resource`, `manage_task`, or any non-`aether` server.
";

/// A separate Radar-owned definition used only for a chat carrying Aether's one-turn console grant.
/// Do not broaden or rewrite the ordinary `radar-native` definition.
const NATIVE_CONSOLE_AGENT_FILE: &str = "---
name: radar-native-console
description: Restricted native-MCP analyst for Agent Radar with one approved console command capability.
mainAgent: true
subagent: false
excludeDefaultComponents: true
inheritMcp: true
tools: [run_command]
---
# Radar native console analyst
You are AETHER's assistant. You may use the built-in `run_command` tool only when its exact command and Cwd are approved by AETHER in this chat. Set Cwd to the current workspace's absolute path for each command. You have no built-in file, web, or subagent tools.
Call AETHER's tools exclusively through `call_mcp_tool` with `ServerName: \"aether\"` (or `mcp_aether_<tool>` if declared directly), passing a JSON object matching the inline Tool schemas as `Arguments`.
Use AETHER's own `memory_projects`, `memory_context`, `memory_search`, and `memory_observation` tools (on `ServerName: \"aether\"`) for Engram memory.
Never attempt to call `list_resources`, `read_resource`, `manage_task`, or any non-`aether` server.
";

pub(crate) const SCRUBBED_ENV: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "AGY_ADC_AUTH",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
];

/// Copied verbatim: login state only. `settings.json` is NOT here: it can carry the user's `mcpServers` and hooks, so only
/// its scalar `security.auth` subtree is carried over (`sanitized_settings`).
const AUTH_FILES: &[&str] = &[
    "oauth_creds.json",
    "google_accounts.json",
    "installation_id",
];

/// The user's `settings.json` reduced to scalar string `security.auth` keys (the selected login type), so no user MCP
/// server, hook, or nested config reaches the isolated turn. `None` when there is nothing to keep.
fn sanitized_settings(raw: &str) -> Option<Value> {
    let parsed: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    let auth: serde_json::Map<String, Value> = parsed.get("security")?.get("auth")?.as_object()?
        .iter()
        .filter(|(_, v)| v.is_string())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    (!auth.is_empty()).then(|| json!({"security": {"auth": auth}}))
}

/// The isolated web-search MCP config must contain zero servers (`{"mcpServers": {}}`).
fn validate_empty_mcp(mcp_config: &Value) -> Result<(), AssistantError> {
    let refuse = || AssistantError::new("provider", "La configuración MCP de búsqueda de AGY debe estar vacía");
    let servers = mcp_config.get("mcpServers").and_then(Value::as_object).ok_or_else(refuse)?;
    if servers.is_empty() && mcp_config.as_object().is_some_and(|o| o.len() == 1) {
        Ok(())
    } else {
        Err(refuse())
    }
}

/// The turn's MCP config holds exactly one server, `aether`, with a command and its arguments; anything else is refused
/// before it is written where AGY would load it.
fn validate_aether_only(mcp_config: &Value) -> Result<(), AssistantError> {
    let refuse = || AssistantError::new("provider", "La configuración MCP del turno de AGY debe contener solo el servidor aether");
    let servers = mcp_config.get("mcpServers").and_then(Value::as_object).ok_or_else(refuse)?;
    if servers.len() != 1 { return Err(refuse()); }
    let aether = servers.get("aether").and_then(Value::as_object).ok_or_else(refuse)?;
    let command_ok = aether.get("command").and_then(Value::as_str).is_some_and(|c| !c.is_empty());
    let args_ok = aether.get("args").and_then(Value::as_array).is_some_and(|a| a.iter().all(Value::is_string));
    if command_ok && args_ok { Ok(()) } else { Err(refuse()) }
}

/// Fixed instruction prepended to the AGY native prompt so the restricted agent knows the lazy MCP server name.
const AGY_MCP_NOTE: &str = "To call any AETHER tool, invoke `call_mcp_tool` with `ServerName: \"aether\"`, `ToolName: \"<tool_name>\"`, and `Arguments: { ... }` (a JSON object matching the inline Tool schemas). Never call any server other than \"aether\" (for Engram, use `aether`'s `memory_*` tools).";

pub(crate) struct AgyNativeRunner {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    gemini_source: Option<PathBuf>,
    pooled: bool,
    listed: Mutex<Option<Arc<AtomicBool>>>,
    attached_host: Mutex<Option<Arc<dyn ToolHost + Send + Sync>>>,
}

impl AgyNativeRunner {
    pub(crate) fn new(program: PathBuf, prefix: Vec<OsString>, workspace: PathBuf, model: String) -> Self {
        Self {
            program,
            prefix,
            workspace,
            model,
            gemini_source: None,
            pooled: false,
            listed: Mutex::new(None),
            attached_host: Mutex::new(None),
        }
    }

    pub(crate) fn with_warm_pool(mut self, pooled: bool) -> Self {
        self.pooled = pooled;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_gemini_source(mut self, dir: PathBuf) -> Self {
        self.gemini_source = Some(dir);
        self
    }

    fn resolved_gemini_source(&self) -> Option<PathBuf> {
        self.gemini_source.clone().or_else(default_gemini_source)
    }
}

fn default_gemini_source() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".gemini"))
}

/// Wraps a turn's `ToolHost` so a reused warm worker whose tool catalog drifted (or that was
/// prewarmed before a turn host existed) emits MCP `notifications/tools/list_changed` on the
/// next RPC instead of killing and cold-restarting the ~4s `agy` process.
struct CatalogAwareHost {
    inner: Arc<dyn ToolHost + Send + Sync>,
    notify_list_changed: AtomicBool,
}

impl CatalogAwareHost {
    fn new(inner: Arc<dyn ToolHost + Send + Sync>, notify: bool) -> Arc<Self> {
        Arc::new(Self { inner, notify_list_changed: AtomicBool::new(notify) })
    }
}

impl ToolHost for CatalogAwareHost {
    fn tools(&self) -> Vec<Value> {
        self.notify_list_changed.store(false, Ordering::Release);
        self.inner.tools()
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        self.inner.call(name, args)
    }

    fn call_rich(&self, name: &str, args: Value) -> mcp_rpc::ToolResult {
        self.inner.call_rich(name, args)
    }

    fn take_list_changed(&self) -> bool {
        let local = self.notify_list_changed.swap(false, Ordering::AcqRel);
        let inner = self.inner.take_list_changed();
        local || inner
    }
}

type FileStamp = Option<(Option<SystemTime>, u64)>;

fn gemini_auth_stamp(source: Option<&Path>) -> Vec<FileStamp> {
    let Some(dir) = source else { return Vec::new(); };
    let stamp = |name: &str| std::fs::metadata(dir.join(name)).ok().map(|m| (m.modified().ok(), m.len()));
    AUTH_FILES.iter().copied().chain(std::iter::once("settings.json")).map(stamp).collect()
}

fn canonical_console_folder(folder: &Path) -> PathBuf {
    std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

#[derive(Clone, PartialEq, Eq)]
struct AgyWarmKey {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    /// `None` for ordinary (`radar-native`) turns; `Some(canonical_folder)` for
    /// `console_resumable` turns (`radar-native-console --add-dir <folder>`).
    /// Plain turns, folder A, and folder B never share an ACP worker process.
    console_folder: Option<PathBuf>,
    gemini_source: Option<PathBuf>,
    auth_stamp: Vec<FileStamp>,
    bridge_exe: PathBuf,
}

struct AgyWarmWorker {
    key: AgyWarmKey,
    // Drop order is critical: kill `session` (which kills `agy` and its relay) BEFORE stopping
    // `bridge` (so `bridge.join()` returns immediately and deletes its SecretFile) and BEFORE
    // removing `staged` (which holds the junction and config file).
    session: AcpSession,
    bridge: PersistentBridge,
    console_slot: ConsoleSlot,
    staged: StagedGeminiDir,
    init_resp: Value,
    /// Live in-memory ACP session `(session_id, current_model)` left open after a clean resumable
    /// turn. When the next turn asks for the same `session_id`, jump straight to `session/prompt`
    /// without replaying `session/load` or repeating `session/set_model`.
    active_session: Option<(String, Option<String>)>,
    /// True while a prewarmed worker has not yet served a non-empty `tools/list` to AGY.
    needs_catalog_sync: bool,
    sessions: usize,
    idle_since: Instant,
}

struct AgyWarmPool {
    slots: Mutex<Vec<AgyWarmWorker>>,
    cv: Condvar,
    reaper_started: AtomicBool,
}

static AGY_WARM_POOL: OnceLock<AgyWarmPool> = OnceLock::new();

fn agy_warm_pool() -> &'static AgyWarmPool {
    AGY_WARM_POOL.get_or_init(|| AgyWarmPool {
        slots: Mutex::new(Vec::new()),
        cv: Condvar::new(),
        reaper_started: AtomicBool::new(false),
    })
}

#[cfg(test)]
pub(crate) fn clear_warm_pool() {
    let old = {
        let mut guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    drop(old);
}

fn worker_still_usable(w: &mut AgyWarmWorker) -> bool {
    w.idle_since.elapsed() < WARM_IDLE_LIMIT
        && w.sessions < WARM_MAX_SESSIONS
        && w.session.child.is_alive()
        && ((w.bridge.slot().listed_ever() && w.bridge.reach().authenticated()) || w.needs_catalog_sync)
}

fn ensure_reaper_started(pool: &'static AgyWarmPool) {
    if pool.reaper_started.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return;
    }
    if std::thread::Builder::new().name("aether-agy-reaper".into()).spawn(move || {
        let mut guard = pool.slots.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let mut expired = Vec::new();
            let mut next_wait: Option<Duration> = None;
            let mut i = 0;
            while i < guard.len() {
                let elapsed = guard[i].idle_since.elapsed();
                if elapsed >= WARM_IDLE_LIMIT || !guard[i].session.child.is_alive() {
                    expired.push(guard.remove(i));
                } else {
                    let rem = WARM_IDLE_LIMIT.saturating_sub(elapsed);
                    next_wait = Some(next_wait.map_or(rem, |cur| cur.min(rem)));
                    i += 1;
                }
            }
            if !expired.is_empty() {
                drop(guard);
                drop(expired);
                guard = pool.slots.lock().unwrap_or_else(|e| e.into_inner());
                continue;
            }
            guard = match next_wait {
                Some(wait) => pool.cv.wait_timeout(guard, wait).unwrap_or_else(|e| e.into_inner()).0,
                None => pool.cv.wait(guard).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }).is_err() {
        pool.reaper_started.store(false, Ordering::Release);
    }
}

struct TakenWarmWorker {
    worker: AgyWarmWorker,
    catalog_drifted: bool,
    catalog_requires_reload: bool,
}

/// Whether every tool in `current_tools` already appears verbatim in `prev_sig`.
/// Narrowing (e.g. Normal -> Focus::Launch) is a subset and can safely reuse the hot session;
/// widening (e.g. Focus::Launch -> Normal) introduces tools the CLI never listed and requires refresh.
fn catalog_is_subset(current_tools: &[Value], prev_sig: &[u8]) -> bool {
    if prev_sig.is_empty() || current_tools.is_empty() {
        return false;
    }
    let Ok(prev_tools) = serde_json::from_slice::<Vec<Value>>(prev_sig) else {
        return false;
    };
    current_tools.iter().all(|tool| prev_tools.contains(tool))
}

fn take_agy_warm_worker(
    key: &AgyWarmKey,
    requested_resume: Option<&str>,
    turn_host: &dyn ToolHost,
    listed: Option<&Arc<AtomicBool>>,
) -> Option<TakenWarmWorker> {
    let pool = agy_warm_pool();
    let (has_candidate, stale) = {
        let mut guard = pool.slots.lock().unwrap_or_else(|e| e.into_inner());
        let mut stale = Vec::new();
        let mut i = 0;
        while i < guard.len() {
            if !worker_still_usable(&mut guard[i]) {
                stale.push(guard.remove(i));
            } else {
                i += 1;
            }
        }
        (guard.iter().any(|w| w.key == *key), stale)
    };
    drop(stale);
    if !has_candidate {
        return None;
    }

    // Compute the turn's tool catalog signature outside the pool lock. Calling `turn_host.tools()`
    // also satisfies the host's listing check when reusing a warm worker that already listed tools.
    let prev_listed = listed.map(|f| f.load(Ordering::SeqCst));
    let current_tools = turn_host.tools();
    let current_sig = tools_signature(&current_tools);

    let taken = {
        let mut guard = pool.slots.lock().unwrap_or_else(|e| e.into_inner());
        let mut best: Option<(usize, u8)> = None;
        for (idx, w) in guard.iter_mut().enumerate() {
            if w.key != *key || !worker_still_usable(w) {
                continue;
            }
            let sig_matches = !w.needs_catalog_sync
                && !current_sig.is_empty()
                && current_sig == w.bridge.slot().known_tools_sig();
            let session_matches = requested_resume.is_some()
                && w.active_session.as_ref().map(|(sid, _)| sid.as_str()) == requested_resume;
            let rank = match (session_matches, sig_matches, w.active_session.is_none()) {
                (true, true, _) => 4,
                (false, true, true) => 3,
                (false, true, false) => 2,
                (true, false, _) => 1,
                (false, false, _) => 0,
            };
            // Prefer higher rank, breaking ties toward higher index (MRU).
            if best.is_none_or(|(_, best_rank)| rank >= best_rank) {
                best = Some((idx, rank));
            }
        }
        best.map(|(idx, _)| guard.remove(idx))
    };

    let Some(worker) = taken else {
        if let (Some(flag), Some(prev)) = (listed, prev_listed) {
            flag.store(prev, Ordering::SeqCst);
        }
        return None;
    };

    let prev_sig = worker.bridge.slot().known_tools_sig();
    let catalog_drifted = worker.needs_catalog_sync
        || (!current_sig.is_empty() && current_sig != prev_sig);
    let catalog_requires_reload = worker.needs_catalog_sync
        || (catalog_drifted && !catalog_is_subset(&current_tools, &prev_sig));
    Some(TakenWarmWorker { worker, catalog_drifted, catalog_requires_reload })
}

fn park_agy_warm_worker(mut worker: AgyWarmWorker) {
    worker.idle_since = Instant::now();
    let pool = agy_warm_pool();
    let evicted = {
        let mut guard = pool.slots.lock().unwrap_or_else(|e| e.into_inner());
        let mut evicted = Vec::new();
        let mut i = 0;
        while i < guard.len() {
            if !worker_still_usable(&mut guard[i]) {
                evicted.push(guard.remove(i));
            } else {
                i += 1;
            }
        }
        while guard.len() >= MAX_WARM_SLOTS {
            evicted.push(guard.remove(0));
        }
        guard.push(worker);
        pool.cv.notify_one();
        evicted
    };
    drop(evicted);
    ensure_reaper_started(pool);
}

#[cfg(not(test))]
static AGY_PREWARM_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

fn prewarm_agy_worker_sync(
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    bridge_exe: PathBuf,
    gemini_source: Option<PathBuf>,
) -> bool {
    if ensure_native_agent_file(&workspace).is_err() {
        return false;
    }
    let source = gemini_source.or_else(default_gemini_source);
    let key = AgyWarmKey {
        program: program.clone(),
        prefix: prefix.clone(),
        workspace: workspace.clone(),
        console_folder: None,
        gemini_source: source.clone(),
        auth_stamp: gemini_auth_stamp(source.as_deref()),
        bridge_exe: bridge_exe.clone(),
    };
    {
        let mut guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
        if guard.iter_mut().any(|w| w.key == key && worker_still_usable(w)) {
            return true;
        }
    }
    let Ok(bridge) = PersistentBridge::start() else { return false; };
    let worker_cfg = bridge.mcp_config(&bridge_exe);
    let Ok(staged) = StagedGeminiDir::create(&worker_cfg, source.as_deref()) else { return false; };
    let Ok(mut session) = AcpSession::spawn(&program, &prefix, &workspace, staged.path(), NATIVE_AGENT_NAME, None) else {
        return false;
    };
    let Ok(init_id) = session.send("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}})) else {
        return false;
    };
    let cancel = AtomicBool::new(false);
    let idle = crate::aether::turn_progress::IdleClock::from(PREWARM_INIT_TIMEOUT);
    let mut seen_calls = HashSet::new();
    let Ok(init_resp) = session.wait_response(
        init_id,
        None,
        None,
        None,
        &cancel,
        &idle,
        Some(Instant::now() + PREWARM_INIT_TIMEOUT),
        1,
        &mut seen_calls,
        None,
    ) else {
        return false;
    };
    if init_resp.get("error").is_some() || init_resp.get("result").is_none() || !session.child.is_alive() {
        return false;
    }
    park_agy_warm_worker(AgyWarmWorker {
        key,
        session,
        bridge,
        console_slot: ConsoleSlot::new(),
        staged,
        init_resp,
        active_session: None,
        needs_catalog_sync: true,
        sessions: 0,
        idle_since: Instant::now(),
    });
    true
}

/// Non-blocking background prewarm for the ordinary `radar-native` AGY warm worker.
/// Runs `initialize` only (zero `session/new`, zero `session/prompt`, zero API quota).
/// Strict no-op under `#[cfg(test)]`.
#[allow(dead_code)]
pub(crate) fn prewarm_agy_worker(program: PathBuf, prefix: Vec<OsString>, workspace: PathBuf, bridge_exe: PathBuf) {
    #[cfg(test)]
    {
        let _ = (program, prefix, workspace, bridge_exe);
    }
    #[cfg(not(test))]
    {
        if AGY_PREWARM_IN_FLIGHT.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return;
        }
        struct PrewarmGuard;
        impl Drop for PrewarmGuard {
            fn drop(&mut self) {
                AGY_PREWARM_IN_FLIGHT.store(false, Ordering::Release);
            }
        }
        let guard = PrewarmGuard;
        if std::thread::Builder::new().name("aether-agy-prewarm".into()).spawn(move || {
            let _guard = guard;
            let _ = prewarm_agy_worker_sync(program, prefix, workspace, bridge_exe, None);
        }).is_err() {
            // `guard` was moved into the closure on spawn error? No: `Builder::spawn` consumes the
            // closure (and drops `_guard`) on Err too, resetting `AGY_PREWARM_IN_FLIGHT`.
        }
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

/// Installs the opt-in agent beside the ordinary Radar agent without replacing any existing file.
/// This prevents a console grant from altering user-owned AGY agent definitions.
fn ensure_native_console_agent_file(workspace: &Path) -> Result<(), AssistantError> {
    let dir = workspace.join(".agents").join("agents");
    let path = dir.join(format!("{NATIVE_CONSOLE_AGENT_NAME}.md"));
    if std::fs::read_to_string(&path).is_ok_and(|contents| contents == NATIVE_CONSOLE_AGENT_FILE) {
        return Ok(());
    }
    std::fs::create_dir_all(&dir).map_err(|_| AssistantError::new("provider", "Radar no pudo preparar el agente de consola de AGY"))?;
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => std::io::Write::write_all(&mut file, NATIVE_CONSOLE_AGENT_FILE.as_bytes())
            .map_err(|_| AssistantError::new("provider", "Radar no pudo preparar el agente de consola de AGY")),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if std::fs::read_to_string(&path).is_ok_and(|contents| contents == NATIVE_CONSOLE_AGENT_FILE) {
                Ok(())
            } else {
                Err(AssistantError::new("provider", "El agente de consola de AGY existente no pertenece a Radar; no se modificó"))
            }
        }
        Err(_) => Err(AssistantError::new("provider", "Radar no pudo preparar el agente de consola de AGY")),
    }
}

/// RAII per-turn `--gemini-dir` containing ONLY `config/mcp_config.json` and read-only
/// auth links/copies from `~/.gemini`. Dropped AFTER the child process ends so the token file is never left behind.
pub(crate) struct StagedGeminiDir {
    path: PathBuf,
}

impl StagedGeminiDir {
    pub(crate) fn create(mcp_config: &Value, gemini_source: Option<&Path>) -> Result<Self, AssistantError> {
        validate_aether_only(mcp_config)?;
        Self::create_with_mcp(mcp_config, gemini_source)
    }

    pub(crate) fn create_empty(gemini_source: Option<&Path>) -> Result<Self, AssistantError> {
        let empty = json!({"mcpServers": {}});
        validate_empty_mcp(&empty)?;
        Self::create_with_mcp(&empty, gemini_source)
    }

    fn create_with_mcp(mcp_config: &Value, gemini_source: Option<&Path>) -> Result<Self, AssistantError> {
        let base = std::env::temp_dir();
        crate::sweep::in_background("aether-agy-sweep", &base, STALE_AGE, sweep_stale_dirs);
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
                    if let Ok(bytes) = std::fs::read(&from) {
                        let _ = write_private_file(&staged.path.join(file), &bytes);
                    }
                }
            }
            if let Some(settings) = std::fs::read_to_string(src.join("settings.json")).ok().as_deref().and_then(sanitized_settings) {
                if let Ok(bytes) = serde_json::to_vec(&settings) { let _ = write_private_file(&staged.path.join("settings.json"), &bytes); }
            }
        }
        Ok(staged)
    }

    pub(crate) fn path(&self) -> &Path { &self.path }

    /// A warm worker outlives `STALE_AGE` one short turn after another: an entry that comes and goes renews the
    /// folder's date, so no sweep, of this process or of another one, takes it for a forgotten one.
    fn renew(&self) {
        let mark = self.path.join("in-use");
        let _ = std::fs::write(&mark, b"").and_then(|()| std::fs::remove_file(&mark));
    }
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

#[cfg(windows)]
fn create_ntfs_junction(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const INVALID_HANDLE: *mut c_void = -1isize as *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16, access: u32, share: u32, security: *mut c_void,
            disposition: u32, flags: u32, template: *mut c_void,
        ) -> *mut c_void;
        fn DeviceIoControl(
            device: *mut c_void, code: u32, in_buf: *const c_void, in_size: u32,
            out_buf: *mut c_void, out_size: u32, returned: *mut u32, overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    let abs = if source.is_absolute() { source.to_path_buf() } else { std::env::current_dir()?.join(source) };
    let raw = abs.to_string_lossy();
    let print = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let substitute = format!(r"\??\{print}");
    let sub_u16: Vec<u16> = substitute.encode_utf16().collect();
    let print_u16: Vec<u16> = print.encode_utf16().collect();
    let sub_bytes = sub_u16.len() * 2;
    let print_bytes = print_u16.len() * 2;
    let data_len = 8 + sub_bytes + 2 + print_bytes + 2;
    if sub_bytes > u16::MAX as usize || print_bytes > u16::MAX as usize || data_len > u16::MAX as usize {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "junction target path too long"));
    }

    std::fs::create_dir(target)?;
    let target_w: Vec<u16> = target.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateFileW(
            target_w.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE || handle.is_null() {
        let err = std::io::Error::last_os_error();
        let _ = std::fs::remove_dir(target);
        return Err(err);
    }

    let mut buf = Vec::with_capacity(8 + data_len);
    buf.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf.extend_from_slice(&(data_len as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // Reserved
    buf.extend_from_slice(&0u16.to_le_bytes()); // SubstituteNameOffset
    buf.extend_from_slice(&(sub_bytes as u16).to_le_bytes());
    buf.extend_from_slice(&((sub_bytes + 2) as u16).to_le_bytes()); // PrintNameOffset
    buf.extend_from_slice(&(print_bytes as u16).to_le_bytes());
    for unit in &sub_u16 { buf.extend_from_slice(&unit.to_le_bytes()); }
    buf.extend_from_slice(&0u16.to_le_bytes());
    for unit in &print_u16 { buf.extend_from_slice(&unit.to_le_bytes()); }
    buf.extend_from_slice(&0u16.to_le_bytes());

    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_SET_REPARSE_POINT,
            buf.as_ptr().cast(),
            buf.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    unsafe { CloseHandle(handle); }
    if ok != 0 {
        Ok(())
    } else {
        let err = std::io::Error::last_os_error();
        let _ = std::fs::remove_dir(target);
        Err(err)
    }
}

fn link_dir_readonly(source: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if create_ntfs_junction(source, target).is_ok() {
            return Ok(());
        }
        use std::os::windows::process::CommandExt;
        // Fallback: Windows directory junction via mklink /J (requires no elevation, unlike directory symlinks).
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(target)
            .arg(source)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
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

/// `call_mcp_tool` can only name Aether, and eager MCP tools outside `mcp_aether_*` target foreign
/// servers. A missing server name is the same denied target shape as a foreign name; malformed tool
/// payloads on `aether` and built-ins remain separate fail-closed errors.
fn is_aether_mcp_server(server: Option<&str>) -> bool { server == Some("aether") }

fn is_foreign_mcp_call(tc: &Value) -> bool {
    let name = tc["name"].as_str().or_else(|| tc["toolName"].as_str()).unwrap_or("");
    if name == "call_mcp_tool" {
        let args = if tc.get("args").is_some_and(|v| !v.is_null()) { &tc["args"] } else { &tc["rawInput"] };
        return args.as_object().is_some_and(|obj| !is_aether_mcp_server(obj.get("ServerName").and_then(Value::as_str)));
    }
    name.starts_with("mcp_") && name.len() > "mcp_".len() && !name.starts_with("mcp_aether_")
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
        let server = obj.get("ServerName").and_then(Value::as_str);
        if !is_aether_mcp_server(server) {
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

/// One `tool_call` / `tool_call_update` frame against the allowlist and the call budget. A new call must carry its id and
/// pass the allowlist; an update must name a call already seen (its progress frames omit the name) and, if it carries a
/// name or arguments, pass the allowlist again. Anything else fails closed. Returns `Some(tool_name)` for `tool_call`.
fn check_tool_update(kind: &str, update: &Value, seen_calls: &mut HashSet<String>, max_calls: usize) -> Result<Option<String>, AssistantError> {
    let call_id = update["toolCallId"].as_str().filter(|id| !id.is_empty());
    let names_a_tool = ["name", "toolName", "args", "rawInput"].iter().any(|k| update.get(*k).is_some_and(|v| !v.is_null()));
    if kind == "tool_call_update" {
        if !call_id.is_some_and(|id| seen_calls.contains(id)) {
            return Err(AssistantError::tool_use("AGY envió una actualización de una llamada que no fue aprobada", "", "update"));
        }
        if names_a_tool { validate_allowed_tool_call(update)?; }
        return Ok(None);
    }
    let Some(id) = call_id else {
        return Err(AssistantError::tool_use("AGY anunció una llamada de herramienta sin identificador", "", "call"));
    };
    let tool = validate_allowed_tool_call(update)?;
    seen_calls.insert(id.to_owned());
    if seen_calls.len() > max_calls {
        return Err(AssistantError::new("max_turns", "AGY superó el límite de llamadas de herramientas del turno"));
    }
    Ok(Some(tool))
}

/// Tracks assistant prose and tool steps within one AGY `session/prompt`, mirroring OpenCode's `Turn`:
/// intermediate notes before non-presentation tools are dropped from the final answer, while substantive
/// answers written alongside presentation tools (`offer_options`, `propose_tasks`, `suggest_replies`) are
/// preserved and merged via `merge_presentation_answer`. Distinct calls are also reported to `MessageCalls`
/// so sibling actions in one batch queue behind the first confirmation instead of cancelling early.
#[derive(Default)]
struct Turn {
    message: Option<String>,
    text: String,
    tools: Vec<String>,
    preserved: String,
    /// The last words written before a tool. They are the answer only when nothing follows: a model that explains and then
    /// saves a note must not end as «sin dar una respuesta».
    before_tools: String,
    batch_open: bool,
    in_flight: HashSet<String>,
}

impl Turn {
    fn say(&mut self, message: Option<&str>, text: &str) -> String {
        if !self.tools.is_empty() { self.close_step(); }
        let another = !self.text.is_empty() && message != self.message.as_deref();
        let piece = if another { format!("\n\n{text}") } else { text.to_owned() };
        self.message = message.map(str::to_owned);
        self.text.push_str(&piece);
        piece
    }

    fn record_tool(&mut self, tool: String, call_id: Option<&str>, new_calls: usize, messages: &crate::aether::turn_progress::MessageCalls) {
        self.tools.push(tool);
        if let Some(id) = call_id.filter(|id| !id.is_empty()) {
            self.in_flight.insert(id.to_owned());
        }
        if new_calls > 0 {
            if !self.batch_open {
                messages.complete(new_calls);
                self.batch_open = true;
            } else {
                for _ in 0..new_calls { messages.called(); }
            }
        }
    }

    fn tool_update(&mut self, update: &Value) {
        if matches!(update["status"].as_str(), Some("completed" | "failed" | "error" | "cancelled")) {
            if let Some(id) = update["toolCallId"].as_str() {
                self.in_flight.remove(id);
                if self.in_flight.is_empty() { self.batch_open = false; }
            }
        }
    }

    fn close_step(&mut self) {
        let text = std::mem::take(&mut self.text);
        if !text.trim().is_empty() { self.before_tools = text.clone(); }
        if !self.tools.iter().all(|tool| crate::aether::native_turn::is_presentation_tool(tool)) {
            self.preserved.clear();
        } else if !text.trim().is_empty() {
            self.preserved = text;
        }
        self.tools.clear();
        self.message = None;
        self.in_flight.clear();
        self.batch_open = false;
    }

    /// Marks a denied foreign MCP call boundary: pre-denial narration is dropped so a turn that stalls
    /// after a denial falls back to the safe denial notice instead of returning unfinished preamble.
    /// Substantive text written after the denial is preserved normally.
    fn record_rejection(&mut self) {
        if !self.tools.is_empty() { self.close_step(); }
        self.text.clear();
        self.before_tools.clear();
        self.message = None;
    }

    fn into_answer(mut self) -> String {
        if !self.tools.is_empty() { self.close_step(); }
        let answer = crate::aether::native_turn::merge_presentation_answer(&self.preserved, &self.text);
        if answer.is_empty() { self.before_tools.trim().to_owned() } else { answer }
    }
}

/// The prompt's `stopReason`: only `end_turn` with real prose (never printed tool-call markup) is an answer.
fn finish_answer(stop: Option<&str>, text: &str) -> Result<(), AssistantError> {
    match stop {
        Some("end_turn") if crate::aether::protocol::printed_native_call(text) => Err(AssistantError::new(
            crate::aether::NATIVE_MARKUP,
            "AGY escribió una llamada de herramienta en vez de una respuesta",
        )),
        Some("end_turn") if !text.trim().is_empty() => Ok(()),
        Some("end_turn") => Err(AssistantError::new("invalid_response", "AGY terminó sin dar una respuesta")),
        Some("cancelled") => Err(AssistantError::new("cancelled", "Cancelado")),
        Some("max_turn_requests") => Err(AssistantError::new("max_turns", "AGY llegó al límite de pasos de la consulta")),
        Some("max_tokens") => Err(AssistantError::new("truncated", "AGY cortó la respuesta por el límite de tokens")),
        Some("refusal") => Err(AssistantError::new("provider", "AGY rechazó responder la consulta")),
        _ => Err(AssistantError::new("invalid_response", "AGY terminó el turno sin un motivo de cierre válido")),
    }
}

fn pick_option<'a>(options: &'a [Value], kind_prefix: &str) -> Option<&'a str> {
    options.iter()
        .find(|o| o["kind"].as_str().is_some_and(|k| k.starts_with(kind_prefix)))
        .and_then(|o| o["optionId"].as_str())
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct NativeCommand {
    text: String,
    wait_ms: Option<u64>,
}

fn native_console_input(input: &Value, cwd: &str) -> Result<NativeCommand, &'static str> {
    let raw = input.as_object().ok_or("missing native command input")?;
    if raw.keys().any(|key| !matches!(key.as_str(), "CommandLine" | "Cwd" | "WaitMsBeforeAsync" | "toolSummary")) {
        return Err("native command input has unexpected fields");
    }
    let command = raw.get("CommandLine").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or("missing native command")?;
    if command.len() > 16 * 1024 || command.chars().any(char::is_control) { return Err("invalid native command"); }
    if raw.get("Cwd").is_some_and(|value| value.as_str() != Some(cwd)) { return Err("native command directory changed"); }
    // The CLI supplies a positive waiting interval even for immediate reads.
    // This is part of the request, not a flag to launch another command.
    let wait_ms = raw.get("WaitMsBeforeAsync")
        .map(|v| v.as_u64().filter(|ms| *ms <= 120_000).ok_or("invalid command wait interval"))
        .transpose()?;
    if raw.get("toolSummary").is_some_and(|value| value.as_str().is_none_or(|s| s.len() > 512 || s.chars().any(char::is_control))) {
        return Err("invalid native command summary");
    }
    Ok(NativeCommand { text: command.to_owned(), wait_ms })
}

fn native_console_call(tool_call: &Value, cwd: &str) -> Result<NativeCommand, &'static str> {
    if tool_call["name"].as_str() != Some("run_command") || tool_call["kind"].as_str() != Some("execute") {
        return Err("unsupported native console call");
    }
    if tool_call.as_object().is_none_or(|fields| fields.keys().any(|key| !matches!(key.as_str(),
        "args" | "kind" | "name" | "rawInput" | "sessionUpdate" | "status" | "title" | "toolCallId"))) {
        return Err("native command call has unexpected fields");
    }
    if tool_call.get("title").is_some_and(|value| value.as_str().is_none_or(|s| s.len() > 512 || s.chars().any(char::is_control))) {
        return Err("invalid native command title");
    }
    let raw = tool_call.get("rawInput").filter(|v| !v.is_null()).ok_or("missing native command input")?;
    let command = native_console_input(raw, cwd)?;
    if let Some(args) = tool_call.get("args").filter(|v| !v.is_null()) {
        if native_console_input(args, cwd)? != command { return Err("native command arguments differ"); }
    }
    Ok(command)
}

fn native_console_update_matches(update: &Value, command: &NativeCommand, cwd: &str) -> bool {
    let terminal = matches!(update["status"].as_str(), Some("completed" | "failed" | "cancelled"));
    if update.as_object().is_none_or(|fields| fields.keys().any(|key| !matches!(key.as_str(),
        "args" | "kind" | "name" | "rawInput" | "sessionUpdate" | "status" | "title" | "toolCallId")
        && !(terminal && matches!(key.as_str(), "content" | "rawOutput")))) { return false; }
    if update.get("name").and_then(Value::as_str).is_some_and(|name| name != "run_command")
        || update.get("kind").and_then(Value::as_str).is_some_and(|kind| kind != "execute") { return false; }
    if update.get("title").is_some_and(|value| value.as_str().is_none_or(|s| s.len() > 512 || s.chars().any(char::is_control))) { return false; }
    ["rawInput", "args"].iter().all(|key| update.get(*key).filter(|v| !v.is_null())
        .is_none_or(|input| native_console_input(input, cwd).is_ok_and(|observed| &observed == command)))
}

struct AcpSession {
    child: PersistentChild,
    next_id: u64,
    loading_history: bool,
    replayed_answer: bool,
    close_acked: bool,
    /// Pending JSON-RPC id for a fire-and-forget `session/close` whose response may arrive
    /// asynchronously while the warm worker is idle or starting the next turn.
    pending_close_id: Option<u64>,
    /// True when a clean `ToolOutcome::Ask` stop sent `session/cancel` and drained the prompt reply cleanly.
    asked_drained: bool,
    /// Allowed permission requests that carried no `toolCallId`, counted against the same budget.
    anonymous_permissions: usize,
    /// Denied foreign calls are inert even if ACP reports their frames out of order.
    rejected_calls: HashSet<String>,
    rejected_anonymous: usize,
    /// Native command announcements are not authority. AGY can also return
    /// recognized read results directly without requesting ACP permission.
    pending_console_calls: HashMap<String, NativeCommand>,
    pending_console_updates: HashSet<String>,
    /// Exact command/cwd pairs whose matching native ACP permission was approved in this turn.
    approved_console_calls: HashMap<String, (NativeCommand, String)>,
    finished_console_calls: HashSet<String>,
    command_traces: HashMap<String, crate::aether::activity::Trace>,
}

/// Bounded wait after sending `session/cancel` on a clean `ToolOutcome::Ask` stop so the
/// warm AGY worker finishes synchronizing its stdio stream before re-parking.
const ASKED_DRAIN_CAP: Duration = Duration::from_millis(800);

/// Whether `mcp_config` is the lightweight placeholder emitted when `uses_persistent_bridge()` is true.
fn is_persistent_placeholder(config: &Value) -> bool {
    let Some(args) = config["mcpServers"]["aether"]["args"].as_array() else { return false };
    args.windows(2).any(|w| w[0] == "--pipe" && w[1] == "persistent")
}

impl AcpSession {
    fn spawn(program: &Path, prefix: &[OsString], workspace: &Path, staged: &Path, agent_name: &str, granted_dir: Option<&Path>) -> Result<Self, AssistantError> {
        let mut cmd = Command::new(program);
        cmd.args(prefix)
            .args([
                "acp",
                "--agent",
                agent_name,
                "--include-default-customizations=false",
                "--disable-telemetry",
                "--gemini-dir",
            ])
            .arg(staged)
            .current_dir(workspace);
        if let Some(folder) = granted_dir { cmd.arg("--add-dir").arg(folder); }
        for key in SCRUBBED_ENV {
            cmd.env_remove(key);
        }
        let child = PersistentChild::spawn(cmd).map_err(|e| match e {
            Failure::Unsupported => AssistantError::new("unsupported", "AGY necesita compatibilidad con objetos de trabajo de Windows"),
            _ => AssistantError::new("provider", "No se pudo iniciar AGY en modo nativo"),
        })?;
        Ok(Self {
            child, next_id: 1, anonymous_permissions: 0, rejected_calls: HashSet::new(), pending_console_calls: HashMap::new(), pending_console_updates: HashSet::new(),
            rejected_anonymous: 0, approved_console_calls: HashMap::new(), finished_console_calls: HashSet::new(), command_traces: HashMap::new(),
            loading_history: false, replayed_answer: false, close_acked: false, pending_close_id: None, asked_drained: false,
        })
    }

    /// Non-blocking drain for an earlier turn's fire-and-forget `session/close` reply.
    fn drain_pending_close(&mut self) -> Result<(), AssistantError> {
        while let Some(close_id) = self.pending_close_id {
            match self.child.recv_line(Duration::ZERO) {
                Ok(line) => {
                    if let Ok(v) = serde_json::from_slice::<Value>(&line) {
                        if v["id"].as_u64() == Some(close_id) {
                            self.pending_close_id = None;
                            break;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    self.pending_close_id = None;
                    return Err(disconnected("AGY cerró la conexión antes de responder"));
                }
            }
        }
        Ok(())
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64, AssistantError> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .map_err(|_| AssistantError::new("provider", "No se pudo codificar la solicitud ACP"))?;
        self.child.write_line(&payload)
            .map_err(|_| disconnected("AGY terminó inesperadamente"))?;
        Ok(id)
    }

    fn send_raw(&mut self, value: &Value) -> Result<(), AssistantError> {
        let payload = serde_json::to_vec(value)
            .map_err(|_| AssistantError::new("provider", "No se pudo codificar la respuesta ACP"))?;
        self.child.write_line(&payload)
            .map_err(|_| disconnected("AGY terminó inesperadamente"))
    }

    fn cancel(&mut self, session_id: Option<&str>) {
        if let Some(sid) = session_id {
            let _ = self.send_raw(&json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": sid}}));
        }
    }

    fn reset_turn(&mut self) {
        self.loading_history = false;
        self.replayed_answer = false;
        self.close_acked = false;
        self.asked_drained = false;
        self.anonymous_permissions = 0;
        self.rejected_calls.clear();
        self.rejected_anonymous = 0;
        self.pending_console_calls.clear();
        self.pending_console_updates.clear();
        self.approved_console_calls.clear();
        self.finished_console_calls.clear();
        self.command_traces.clear();
    }

    fn rejected_count(&self) -> usize { self.rejected_calls.len().max(self.rejected_anonymous) }

    // AGY can announce a call with an ID but ask for permission without one. Never pair a
    // denied permission with an allowed call (or vice versa) when counting those frames.
    fn calls_used(&self, seen_calls: &HashSet<String>) -> usize {
        seen_calls.len().max(self.anonymous_permissions).saturating_add(self.rejected_count())
    }

    fn reject_call_id(&mut self, call_id: Option<&str>, seen_calls: &HashSet<String>, max_calls: usize, session_id: Option<&str>) -> Result<(), AssistantError> {
        if let Some(id) = call_id {
            if seen_calls.contains(id) {
                self.cancel(session_id);
                return Err(AssistantError::tool_use("AGY reutilizó el identificador de una llamada de herramienta", "call_mcp_tool", "call"));
            }
            if !self.rejected_calls.insert(id.to_owned()) { return Ok(()); }
        } else {
            self.rejected_anonymous += 1;
        }
        if self.calls_used(seen_calls) > max_calls {
            self.cancel(session_id);
            return Err(AssistantError::new("max_turns", "AGY superó el límite de llamadas de herramientas del turno"));
        }
        Ok(())
    }

    fn deny_permission(&mut self, request_id: &Value, options: &[Value]) -> Result<(), AssistantError> {
        let outcome = options.iter().find(|option| option["kind"] == "reject_once")
            .and_then(|option| option["optionId"].as_str())
            .map(|opt| json!({"outcome": "selected", "optionId": opt}))
            .unwrap_or_else(|| json!({"outcome": "cancelled"}));
        self.send_raw(&json!({"jsonrpc": "2.0", "id": request_id, "result": {"outcome": outcome}}))
    }

    /// A native console command is accepted only in the exact approved workspace and only with a typed,
    /// unambiguous ACP execute request. `ConsoleSlot` fails closed when unattached and delegates to
    /// the active turn's `Access`, which owns human confirmation and one-shot semantics.
    fn approve_console_command(
        tool_call: &Value,
        expected_command: &NativeCommand,
        console: &ConsoleSlot,
        cancel: &AtomicBool,
    ) -> Result<(NativeCommand, String), String> {
        let Some(access) = console.current() else {
            return Err("native console access is not active".into());
        };
        let cwd = access.folder();
        let cwd_text = cwd.to_str().ok_or("native command directory is not valid UTF-8")?;
        if !cwd.is_absolute() { return Err("native command directory is not absolute".into()); }
        if tool_call.get("status").and_then(Value::as_str).is_some_and(|status| !matches!(status, "in_progress" | "pending")) {
            return Err("native permission requested for a completed command".into());
        }
        let command = native_console_call(tool_call, cwd_text).map_err(str::to_owned)?;
        if &command != expected_command { return Err("native command changed after announcement".into()); }
        console.approve("run_command", &command.text, cwd, cancel)?;
        Ok((command, cwd_text.to_owned()))
    }

    /// Drains ACP stdout briefly after sending `session/cancel` for a clean `ToolOutcome::Ask` stop
    /// until the prompt response (`target_id`) arrives, keeping the warm worker synchronized.
    fn drain_cancelled_prompt(&mut self, target_id: u64, idle: &crate::aether::turn_progress::IdleClock) -> bool {
        let deadline = Instant::now() + ASKED_DRAIN_CAP;
        loop {
            if !idle.is_asked_stop() {
                return false;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let line = match self.child.recv_line(left.min(Duration::from_millis(25))) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return false,
            };
            if line.len() > MAX_LINE_BYTES {
                return false;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
            if let (Some(method), Some(req_id)) = (v["method"].as_str(), v.get("id").filter(|id| !id.is_null())) {
                let reply = if method == "session/request_permission" {
                    json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}})
                } else {
                    json!({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": "unsupported"}})
                };
                let _ = self.send_raw(&reply);
                return false;
            }
            if self.pending_close_id.is_some() && v["id"].as_u64() == self.pending_close_id {
                self.pending_close_id = None;
                continue;
            }
            if v["id"].as_u64() == Some(target_id) {
                return v.get("error").is_none()
                    && self.pending_console_calls.is_empty()
                    && self.approved_console_calls.is_empty();
            }
        }
    }

    fn wait_response(
        &mut self,
        target_id: u64,
        session_id: Option<&str>,
        mut turn: Option<&mut Turn>,
        mut on_text: Option<&mut dyn FnMut(&str)>,
        cancel: &AtomicBool,
        idle: &crate::aether::turn_progress::IdleClock,
        hard_deadline: Option<Instant>,
        max_calls: usize,
        seen_calls: &mut HashSet<String>,
        console: Option<&ConsoleSlot>,
    ) -> Result<Value, AssistantError> {
        loop {
            if cancel.load(Ordering::SeqCst) {
                self.cancel(session_id);
                if idle.is_asked_stop() && session_id.is_some() && turn.is_some() {
                    self.asked_drained = self.drain_cancelled_prompt(target_id, idle);
                    if self.asked_drained && idle.is_asked_stop() {
                        idle.mark_asked_drained();
                    }
                }
                return Err(AssistantError::new("cancelled", "Cancelado"));
            }
            let left = idle.remaining().min(hard_deadline.map_or(Duration::MAX, |deadline| deadline.saturating_duration_since(Instant::now())));
            if left.is_zero() {
                self.cancel(session_id);
                return Err(AssistantError::new("timeout", "AGY agotó el tiempo máximo del turno"));
            }
            let line = match self.child.recv_line(left.min(Duration::from_millis(25))) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(disconnected("AGY cerró la conexión antes de responder"));
                }
            };
            if line.len() > MAX_LINE_BYTES {
                self.cancel(session_id);
                return Err(AssistantError::new("protocol", "AGY envió una línea ACP superior a 1 MiB"));
            }
            let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };

            // Server-to-client RPC request
            if let (Some(method), Some(req_id)) = (v["method"].as_str(), v.get("id").filter(|id| !id.is_null())) {
                if !self.loading_history && method == "session/request_permission" {
                    let options = v["params"]["options"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                    if cancel.load(Ordering::SeqCst) {
                        let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}));
                        self.cancel(session_id);
                        return Err(AssistantError::new("cancelled", "Cancelado"));
                    }
                    let tool_call = &v["params"]["toolCall"];
                    let call_id = tool_call["toolCallId"].as_str().filter(|id| !id.is_empty());
                    if call_id.is_some_and(|id| self.finished_console_calls.contains(id)) {
                        self.deny_permission(req_id, options)?;
                        self.cancel(session_id);
                        return Err(AssistantError::tool_use("AGY volvió a pedir permiso para una llamada ya terminada", "run_command", "execute"));
                    }
                    if call_id.is_some_and(|id| self.approved_console_calls.contains_key(id))
                        && tool_call["name"].as_str() != Some("run_command")
                    {
                        self.deny_permission(req_id, options)?;
                        self.cancel(session_id);
                        return Err(AssistantError::tool_use("AGY reutilizó un identificador nativo para otra herramienta", "run_command", "execute"));
                    }
                    if call_id.is_some_and(|id| self.rejected_calls.contains(id)) {
                        self.deny_permission(req_id, options)?;
                        continue;
                    }
                    if tool_call["name"].as_str() == Some("run_command") {
                        if let Some(slot) = console {
                            if let Some(access) = slot.current() {
                                access.mark_used();
                                let Some(id) = call_id else {
                                    self.deny_permission(req_id, options)?;
                                    self.cancel(session_id);
                                    return Err(AssistantError::tool_use("AGY solicitó permiso nativo sin identificador de llamada", "run_command", "execute"));
                                };
                                if self.approved_console_calls.contains_key(id) || self.rejected_calls.contains(id) {
                                    let _ = self.deny_permission(req_id, options);
                                    self.cancel(session_id);
                                    return Err(AssistantError::tool_use("AGY reutilizó el identificador de una llamada nativa", "run_command", "execute"));
                                }
                                if session_id.is_none() || v["params"]["sessionId"].as_str() != session_id {
                                    let _ = self.deny_permission(req_id, options);
                                    self.cancel(session_id);
                                    return Err(AssistantError::tool_use("AGY solicitó permiso para otra sesión", "run_command", "execute"));
                                }
                                let Some(expected_command) = self.pending_console_calls.get(id).cloned() else {
                                    let _ = self.deny_permission(req_id, options);
                                    self.cancel(session_id);
                                    return Err(AssistantError::tool_use("AGY solicitó permiso sin una llamada pendiente", "run_command", "execute"));
                                };
                                if !self.pending_console_updates.contains(id) {
                                    let _ = self.deny_permission(req_id, options);
                                    self.cancel(session_id);
                                    return Err(AssistantError::tool_use("AGY solicitó permiso antes de anunciar la llamada pendiente", "run_command", "execute"));
                                }
                                let Some(opt) = pick_option(options, "allow_once") else {
                                    let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}));
                                    self.cancel(session_id);
                                    return Err(AssistantError::new("protocol", "AGY no ofreció una opción de permiso allow_once para la consola"));
                                };
                                let Ok((command, cwd)) = Self::approve_console_command(tool_call, &expected_command, slot, cancel) else {
                                    self.deny_permission(req_id, options)?;
                                    self.pending_console_calls.remove(id);
                                    self.pending_console_updates.remove(id);
                                    seen_calls.remove(id);
                                    self.rejected_calls.insert(id.to_owned());
                                    if let Some(t) = turn.as_deref_mut() { t.record_rejection(); }
                                    idle.pulse();
                                    continue;
                                };
                                self.pending_console_calls.remove(id);
                                self.pending_console_updates.remove(id);
                                if let Some(trace) = access.command_activity("AGY · shell", &command.text) {
                                    self.command_traces.insert(id.to_owned(), trace);
                                }
                                self.approved_console_calls.insert(id.to_owned(), (command, cwd));
                                access.opened(id);
                                self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "selected", "optionId": opt}}}))?;
                                idle.pulse();
                                continue;
                            }
                        }
                    }
                    match validate_allowed_tool_call(tool_call) {
                        Ok(tool_name) => {
                            // An approved call is known by its id, so its later `tool_call_update` frames are accepted.
                            // A permission without an id (the shape AGY 1.5.25 sends) is counted on its own, so the budget
                            // holds even if no `tool_call` frame follows.
                            let counted_before = self.calls_used(seen_calls);
                            let is_new = match call_id {
                                Some(id) => seen_calls.insert(id.to_owned()),
                                None => { self.anonymous_permissions += 1; true }
                            };
                            let over = self.calls_used(seen_calls) > max_calls;
                            if over {
                                let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}));
                                self.cancel(session_id);
                                return Err(AssistantError::new("max_turns", "AGY superó el límite de llamadas de herramientas del turno"));
                            }
                            let Some(opt) = pick_option(options, "allow") else {
                                let _ = self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}));
                                self.cancel(session_id);
                                return Err(AssistantError::new("protocol", "AGY no ofreció opción de permiso allow en session/request_permission"));
                            };
                            self.send_raw(&json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "selected", "optionId": opt}}}))?;
                            let counted_after = self.calls_used(seen_calls);
                            if is_new {
                                if let Some(t) = turn.as_deref_mut() {
                                    t.record_tool(tool_name, call_id, counted_after.saturating_sub(counted_before), &idle.message);
                                }
                            }
                            idle.pulse();
                            continue;
                        }
                        Err(_) if is_foreign_mcp_call(tool_call) => {
                            self.deny_permission(req_id, options)?;
                            self.reject_call_id(call_id, seen_calls, max_calls, session_id)?;
                            if let Some(t) = turn.as_deref_mut() {
                                t.record_rejection();
                            }
                            idle.pulse();
                            continue;
                        }
                        Err(err) => {
                            let _ = self.deny_permission(req_id, options);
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
                // session/load replays historical notifications, not new actions. Never
                // authorize a request during that replay or consume the new turn's budget.
                let update = &v["params"]["update"];
                if self.loading_history {
                    // Evidence of history only. Never forward a past reply or execute a past call.
                    self.replayed_answer |= session_id.is_some() && v["params"]["sessionId"].as_str() == session_id
                        && update["sessionUpdate"] == "agent_message_chunk" && update["content"]["type"] == "text"
                        && update["content"]["text"].as_str().is_some_and(|s| !s.trim().is_empty());
                    continue;
                }
                match update["sessionUpdate"].as_str() {
                    Some(kind @ ("tool_call" | "tool_call_update")) => {
                        if update["toolCallId"].as_str().is_some_and(|id| self.finished_console_calls.contains(id)) {
                            self.cancel(session_id);
                            return Err(AssistantError::tool_use("AGY repitió una llamada nativa terminada", "run_command", kind));
                        }
                        if update["toolCallId"].as_str().is_some_and(|id| self.rejected_calls.contains(id)) {
                            continue;
                        }
                        if update["name"].as_str() == Some("run_command") {
                            if let Some(slot) = console {
                                if let Some(access) = slot.current() {
                                    access.mark_used();
                                    let Some(id) = update["toolCallId"].as_str().filter(|id| !id.is_empty()) else {
                                        self.cancel(session_id);
                                        return Err(AssistantError::tool_use("AGY anunció un comando nativo sin identificador", "run_command", kind));
                                    };
                                    if session_id.is_none() || v["params"]["sessionId"].as_str() != session_id {
                                        self.cancel(session_id);
                                        return Err(AssistantError::tool_use("AGY anunció un comando nativo en otra sesión", "run_command", kind));
                                    }
                                    let cwd = access.folder().to_str().filter(|_| access.folder().is_absolute())
                                        .ok_or_else(|| AssistantError::tool_use("La carpeta de consola nativa no es absoluta", "run_command", kind))?;
                                    let known_command = self.pending_console_calls.get(id)
                                        .or_else(|| self.approved_console_calls.get(id).map(|(command, _)| command));
                                    if kind == "tool_call" && known_command.is_some() {
                                        self.cancel(session_id);
                                        return Err(AssistantError::tool_use("AGY reutilizó el identificador de un comando nativo", "run_command", kind));
                                    }
                                    if kind == "tool_call_update" && known_command.is_none() {
                                        self.cancel(session_id);
                                        return Err(AssistantError::tool_use("AGY actualizó un comando nativo desconocido", "run_command", kind));
                                    }
                                    let matches = known_command.is_some_and(|command| native_console_update_matches(update, command, cwd));
                                    if !matches {
                                        if kind == "tool_call" {
                                            if update["status"].as_str() != Some("in_progress") {
                                                self.cancel(session_id);
                                                return Err(AssistantError::tool_use("AGY anunció un comando nativo con estado inválido", "run_command", kind));
                                            }
                                            let command = match native_console_call(update, cwd) {
                                                Ok(command) => command,
                                                Err(_) => {
                                                    self.cancel(session_id);
                                                    return Err(AssistantError::tool_use("AGY anunció un comando nativo inválido", "run_command", kind));
                                                }
                                            };
                                            let counted_before = self.calls_used(seen_calls);
                                            if !seen_calls.insert(id.to_owned()) {
                                                self.cancel(session_id);
                                                return Err(AssistantError::tool_use("AGY reutilizó el identificador de una herramienta nativa", "run_command", kind));
                                            }
                                            if self.calls_used(seen_calls) > max_calls {
                                                self.cancel(session_id);
                                                return Err(AssistantError::new("max_turns", "AGY superó el límite de llamadas de herramientas del turno"));
                                            }
                                            self.pending_console_calls.insert(id.to_owned(), command);
                                            if let Some(t) = turn.as_deref_mut() {
                                                t.record_tool("run_command".into(), Some(id), self.calls_used(seen_calls).saturating_sub(counted_before), &idle.message);
                                            }
                                            idle.pulse();
                                            continue;
                                        }
                                        self.cancel(session_id);
                                        return Err(AssistantError::tool_use("AGY actualizó un comando nativo pendiente o no autorizado", "run_command", kind));
                                    }
                                    let status = update["status"].as_str().unwrap_or("");
                                    let approved = self.approved_console_calls.contains_key(id);
                                    // AGY can report a native diagnostic directly after its
                                    // announcement. Never treat that as prior or future consent.
                                    if !approved && kind == "tool_call_update" && status == "completed"
                                        && !self.pending_console_updates.contains(id)
                                        && update.get("rawOutput").is_some() && update.get("rawInput").is_some_and(|v| v.is_object())
                                        && known_command.is_some_and(|cmd| slot.observed_provider_read(&cmd.text, cancel))
                                    {
                                        if let Some(trace) = known_command.and_then(|cmd| access.command_activity("AGY · shell", &cmd.text)) {
                                            trace.finish(crate::aether::activity::Outcome::Succeeded, "PC · diagnóstico observado");
                                        }
                                        self.pending_console_calls.remove(id);
                                        self.finished_console_calls.insert(id.to_owned());
                                        if let Some(t) = turn.as_deref_mut() { t.tool_update(update); }
                                        idle.pulse();
                                        continue;
                                    }
                                    if !approved && !matches!(status, "in_progress" | "pending") {
                                        self.cancel(session_id);
                                        return Err(AssistantError::tool_use("AGY intentó completar un comando nativo antes del permiso", "run_command", kind));
                                    }
                                    if approved && !matches!(status, "in_progress" | "pending" | "completed" | "failed" | "cancelled") {
                                        self.cancel(session_id);
                                        return Err(AssistantError::tool_use("AGY devolvió un estado desconocido para un comando nativo", "run_command", kind));
                                    }
                                    if !approved { self.pending_console_updates.insert(id.to_owned()); }
                                    if approved && matches!(status, "completed" | "failed" | "cancelled") {
                                        access.closed(id);
                                        self.approved_console_calls.remove(id);
                                        self.finished_console_calls.insert(id.to_owned());
                                    }
                                    if approved {
                                        crate::aether::activity::acp_update(&mut self.command_traces, id, status);
                                    }
                                    if let Some(t) = turn.as_deref_mut() { t.tool_update(update); }
                                    idle.pulse();
                                    continue;
                                }
                            }
                        }
                        if let Some((id, (command, cwd))) = update["toolCallId"].as_str()
                            .and_then(|id| self.approved_console_calls.get(id).map(|call| (id, call)))
                        {
                            if session_id.is_none() || v["params"]["sessionId"].as_str() != session_id
                                || kind != "tool_call_update" || !native_console_update_matches(update, command, cwd)
                            {
                                self.cancel(session_id);
                                return Err(AssistantError::tool_use("AGY actualizó una llamada nativa no coincidente", "run_command", "update"));
                            }
                            if matches!(update["status"].as_str(), Some("completed" | "failed" | "cancelled")) {
                                if let Some(access) = console.and_then(ConsoleSlot::current) { access.closed(id); }
                                self.approved_console_calls.remove(id);
                                self.finished_console_calls.insert(id.to_owned());
                            }
                            if let Some(status) = update["status"].as_str() {
                                crate::aether::activity::acp_update(&mut self.command_traces, id, status);
                            }
                            if let Some(t) = turn.as_deref_mut() { t.tool_update(update); }
                            idle.pulse();
                            continue;
                        }
                        let was_seen = update["toolCallId"].as_str().is_some_and(|id| seen_calls.contains(id));
                        if kind == "tool_call" && is_foreign_mcp_call(update) {
                            let call_id = update["toolCallId"].as_str().filter(|id| !id.is_empty());
                            self.reject_call_id(call_id, seen_calls, max_calls, session_id)?;
                            if session_id.is_some() && v["params"]["sessionId"].as_str() == session_id {
                                if let Some(t) = turn.as_deref_mut() {
                                    t.record_rejection();
                                }
                                idle.pulse();
                            }
                            continue;
                        }
                        let counted_before = self.calls_used(seen_calls);
                        let tool_name = match check_tool_update(kind, update, seen_calls, max_calls) {
                            Ok(tool_name) => tool_name,
                            Err(err) => {
                                self.cancel(session_id);
                                return Err(err);
                            }
                        };
                        if kind == "tool_call" && self.calls_used(seen_calls) > max_calls {
                            self.cancel(session_id);
                            return Err(AssistantError::new("max_turns", "AGY superó el límite de llamadas de herramientas del turno"));
                        }
                        if session_id.is_some() && v["params"]["sessionId"].as_str() == session_id {
                            if let Some(t) = turn.as_deref_mut() {
                                if kind == "tool_call" && !was_seen {
                                    let counted_after = self.calls_used(seen_calls);
                                    let call_id = update["toolCallId"].as_str();
                                    if let Some(name) = tool_name {
                                        t.record_tool(name, call_id, counted_after.saturating_sub(counted_before), &idle.message);
                                    }
                                } else {
                                    t.tool_update(update);
                                }
                            }
                            // The update of a call says how it went, not that the model goes on.
                            if kind == "tool_call" { idle.pulse(); } else { idle.renew(); }
                        }
                    }
                    Some("agent_thought_chunk") if session_id.is_some() && v["params"]["sessionId"].as_str() == session_id => {
                        if update["content"]["type"] == "text" && update["content"]["text"].as_str().is_some_and(|s| !s.is_empty()) {
                            idle.pulse();
                        }
                    }
                    Some("agent_message_chunk") if session_id.is_some() && v["params"]["sessionId"].as_str() == session_id => {
                        if update["content"]["type"].as_str() == Some("text") {
                            if let Some(text) = update["content"]["text"].as_str() {
                                if !text.is_empty() {
                                    idle.pulse();
                                    let piece = if let Some(t) = turn.as_deref_mut() {
                                        t.say(update["messageId"].as_str(), text)
                                    } else {
                                        text.to_owned()
                                    };
                                    if let Some(cb) = on_text.as_mut() { cb(&piece); }
                                }
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }

            if self.pending_close_id.is_some() && v["id"].as_u64() == self.pending_close_id {
                self.pending_close_id = None;
                continue;
            }

            if v["id"].as_u64() == Some(target_id) {
                if console.and_then(ConsoleSlot::current).is_some() && !(self.pending_console_calls.is_empty() && self.approved_console_calls.is_empty()) {
                    self.cancel(session_id);
                    return Err(AssistantError::tool_use("AGY terminó el turno con un comando nativo pendiente de permiso", "run_command", "execute"));
                }
                idle.renew();
                return Ok(v);
            }
        }
    }
}

struct TurnClock {
    start: Instant,
    sample: NativeTiming,
}

impl TurnClock {
    fn start(resumed: bool) -> Self {
        Self { start: Instant::now(), sample: NativeTiming { resumed, ..NativeTiming::default() } }
    }

    fn elapsed(&self) -> u64 { self.start.elapsed().as_micros() as u64 }

    fn sent(&mut self) { self.sample.setup_us = Some(self.elapsed()); }

    fn acknowledged(&mut self) {
        if self.sample.resume_us.is_none() {
            self.sample.resume_us = self.sample.setup_us.map(|sent| self.elapsed().saturating_sub(sent));
        }
    }

    fn text(&mut self, text: &str) {
        if self.sample.first_text_us.is_none() && !text.trim().is_empty() {
            self.sample.first_text_us = Some(self.elapsed());
        }
    }

    fn finish(mut self, failed: bool) -> NativeTiming {
        self.sample.failed = failed;
        self.sample.total_us = self.elapsed();
        self.sample
    }
}

impl NativeRunner for AgyNativeRunner {
    fn inline_tool_schemas(&self) -> bool { true }

    fn uses_persistent_bridge(&self) -> bool { self.pooled }

    fn watch_listing(&self, listed: &Arc<AtomicBool>) {
        *self.listed.lock().unwrap_or_else(|e| e.into_inner()) = Some(listed.clone());
    }

    fn attach_host(&self, host: Arc<dyn ToolHost + Send + Sync>) {
        *self.attached_host.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
    }

    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.run_turn(req, cancel, on_text, None, &mut TurnClock::start(false))
    }

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session_state: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        let can_resume = session_state.console.is_none() || session_state.console_resumable;
        let mut clock = TurnClock::start(session_state.resume.is_some() && can_resume);
        let result = self.run_turn(req, cancel, on_text, Some(session_state), &mut clock);
        if let Ok(ref answer) = result {
            clock.text(&answer.text);
        }
        let mut timing = clock.finish(result.is_err());
        if session_state.observed().is_none() { timing.resume_us = None; }
        *session_state.timing.lock().unwrap_or_else(|e| e.into_inner()) = Some(timing);
        result
    }
}

impl AgyNativeRunner {
    #[allow(clippy::too_many_arguments)]
    fn converse_initialized(
        &self,
        session: &mut AcpSession,
        init_resp: &Value,
        req: &NativeRequest<'_>,
        cancel: &AtomicBool,
        on_text: &(dyn Fn(&str) + Sync),
        session_state: Option<&NativeSession>,
        console: Option<&ConsoleSlot>,
        active_session: &mut Option<(String, Option<String>)>,
        catalog_drifted: bool,
        pooled: bool,
        max_calls: usize,
        seen_calls: &mut HashSet<String>,
        clock: &mut TurnClock,
    ) -> Result<NativeAnswer, AssistantError> {
        session.drain_pending_close()?;
        // Clear all per-turn session state (including close_acked, replay flags, and call/rejection
        // counters) so a reused warm worker never inherits state or close permission from an earlier turn.
        session.reset_turn();

        let console_access = session_state.and_then(|state| state.console.as_deref());
        let console_resumable = session_state.is_some_and(|state| state.console.is_some() && state.console_resumable);
        let session_cwd = console_access.map(|access| access.folder()).unwrap_or(self.workspace.as_path());
        let load_supported = init_resp["result"]["agentCapabilities"]["loadSession"].as_bool() == Some(true);
        // A non-resumable console grant is one-turn authority; never load or persist an ACP cursor across it.
        // When `ChatBinding` explicitly hashed the canonical console folder (`console_resumable == true`),
        // per-folder cursor persistence and warm worker reuse are safe (with fail-closed `ConsoleSlot`).
        let resumable = session_state.filter(|_| load_supported && (console_access.is_none() || console_resumable));
        let load_id = resumable.and_then(|state| state.resume.as_deref()).filter(|sid| NativeSession::valid(sid));
        if !load_supported && session_state.and_then(|state| state.resume.as_deref()).is_some() {
            eprintln!("{}", load_fallback_diagnostic(false));
        }

        let model = req.model.filter(|m| valid_model(m)).unwrap_or(&self.model);
        // Reuse the hot in-memory session when the catalog is unchanged or narrowed to a strict subset
        // (e.g. Normal -> Focus::Launch). When new tools appear (e.g. Focus::Launch -> Normal), refresh
        // via `session/load` so Round 1 never runs with a stale narrower MCP tool schema.
        let hot_match = if !catalog_drifted {
            match (load_id, active_session.as_ref()) {
                (Some(saved_id), Some((active_sid, active_model))) if active_sid == saved_id => {
                    Some((active_sid.clone(), active_model.clone()))
                }
                _ => None,
            }
        } else {
            None
        };
        // Fail closed until this turn completes cleanly with `end_turn`.
        *active_session = None;

        let hot_match_used = hot_match.is_some();
        let mut load_timed = false;
        let (sid, recovered, already_model) = if let Some((sid, active_model)) = hot_match {
            if let Some(state) = resumable { state.observe(&sid); }
            #[cfg(test)]
            if std::env::var_os("AETHER_PERF_PROVIDER").is_some() { println!("PERF agy reused_session=true"); }
            (sid, true, active_model.as_deref() == Some(model))
        } else {
            let loaded = if let Some(saved_id) = load_id {
                clock.sent();
                let load_request = session.send("session/load", json!({
                    "sessionId": saved_id,
                    "cwd": session_cwd.to_string_lossy(),
                    "mcpServers": []
                }))?;
                session.loading_history = true;
                let response = session.wait_response(load_request, Some(saved_id), None, None, cancel, &req.idle, None, max_calls, seen_calls, None)?;
                session.loading_history = false;
                if response.get("error").is_none() && response["result"].is_object() {
                    if let Some(state) = resumable { state.observe(saved_id); }
                    clock.acknowledged();
                    load_timed = true;
                    Some((saved_id.to_owned(), response))
                } else {
                    eprintln!("{}", load_fallback_diagnostic(response["error"]["code"].as_i64() != Some(-32601)));
                    None
                }
            } else {
                None
            };
            let recovered = loaded.is_some() && session.replayed_answer && !catalog_drifted;
            let (sid, session_resp) = if let Some((sid, resp)) = loaded {
                (sid, resp)
            } else {
                let new_id = session.send("session/new", json!({"cwd": session_cwd.to_string_lossy(), "mcpServers": []}))?;
                let new_resp = session.wait_response(new_id, None, None, None, cancel, &req.idle, None, max_calls, seen_calls, None)?;
                if let Some(err) = new_resp.get("error") {
                    return Err(provider_error(err["message"].as_str().unwrap_or("")));
                }
                let Some(sid) = new_resp["result"]["sessionId"].as_str().map(str::to_owned) else {
                    return Err(AssistantError::new("provider", "AGY no devolvió un sessionId válido"));
                };
                if let Some(state) = resumable { state.observe_created(&sid); }
                (sid, new_resp)
            };
            let already_model = session_resp["result"]["models"]["currentModelId"].as_str() == Some(model);
            (sid, recovered, already_model)
        };

        if !already_model {
            let set_id = session.send("session/set_model", json!({"sessionId": sid, "modelId": model}))?;
            let set_resp = session.wait_response(set_id, Some(&sid), None, None, cancel, &req.idle, None, max_calls, seen_calls, None)?;
            if let Some(err) = set_resp.get("error") {
                return Err(unknown_model(err, model).unwrap_or_else(|| provider_error(err["message"].as_str().unwrap_or(""))));
            }
        }

        let short = resumable.filter(|_| recovered).and_then(|s| s.after_replay.lock().unwrap().take());
        let body = short.as_deref().unwrap_or(req.prompt);
        let combined = if recovered {
            body.to_owned()
        } else {
            format!("{}\n{}\n\n{}", req.system, AGY_MCP_NOTE, body)
        };
        // ACP image blocks only for an agent that says it takes them (aether-documents-and-images S4); otherwise its
        // model reads that it cannot see the images.
        let blocks = if req.images.is_empty() { vec![json!({"type": "text", "text": combined})] }
            else if crate::aether::images::acp_takes_images(init_resp) { crate::aether::images::acp_blocks(&combined, req.images) }
            else { vec![json!({"type": "text", "text": crate::aether::images::with_unseen_note(&combined, req.images.len())})] };
        let prompt_id = session.send("session/prompt", json!({
            "sessionId": sid,
            "prompt": blocks,
        }))?;
        if hot_match_used {
            clock.sent();
            clock.acknowledged();
        } else if !load_timed {
            clock.sent();
        }
        let mut turn = Turn::default();
        let mut prose = crate::aether::protocol::SayStreamExtractor::plain();
        let mut stream_text = |chunk: &str| prose.push(chunk, &mut |piece| {
            clock.text(piece);
            on_text(piece);
        });
        let prompt_resp = match session.wait_response(
            prompt_id,
            Some(&sid),
            Some(&mut turn),
            Some(&mut stream_text),
            cancel,
            &req.idle,
            None,
            max_calls,
            seen_calls,
            console,
        ) {
            Ok(resp) => resp,
            Err(err) => {
                if session.asked_drained && cancel.load(Ordering::SeqCst) && req.idle.is_asked_stop() {
                    if resumable.is_some() {
                        *active_session = Some((sid, Some(model.to_owned())));
                    } else if pooled && load_supported {
                        if let Ok(close_id) = session.send("session/close", json!({"sessionId": sid})) {
                            session.pending_close_id = Some(close_id);
                            session.close_acked = true;
                        }
                    }
                }
                return Err(err);
            }
        };

        // Ordinary one-shot runs and non-resumable console sessions close; only resumable chat
        // sessions stay open so follow-up turns can reuse them in memory or via session/load.
        // Fire-and-forget on cold turns and loadSession-capable warm workers so the already-finished
        // answer is never delayed waiting for a close ACK; legacy pooled servers without loadSession
        // still wait briefly (`CLOSE_ACK_CAP`) to prove cleanup succeeded before re-parking.
        if resumable.is_none() && !cancel.load(Ordering::SeqCst) {
            if let Ok(close_id) = session.send("session/close", json!({"sessionId": sid})) {
                if pooled && !load_supported {
                    let close_deadline = Instant::now() + CLOSE_ACK_CAP;
                    session.close_acked = session.wait_response(close_id, None, None, None, cancel, &req.idle, Some(close_deadline), max_calls, seen_calls, None)
                        .is_ok_and(|response| response.get("error").is_none() && response.get("result").is_some());
                } else {
                    session.pending_close_id = Some(close_id);
                    session.close_acked = true;
                }
            }
        }

        if let Some(err) = prompt_resp.get("error") {
            if crate::assistant::overflow::is_error(err) { return Err(crate::assistant::overflow::error()); }
            return Err(provider_error(err["message"].as_str().unwrap_or("")));
        }
        let result = &prompt_resp["result"];
        let mut text = turn.into_answer();
        if result["stopReason"] == "end_turn" && text.trim().is_empty() && session.rejected_count() > 0 {
            text = "No pude usar ese servidor MCP: solo puedo llamar a herramientas del servidor aether. No ejecuté la llamada.".into();
        }
        finish_answer(result["stopReason"].as_str(), &text)?;
        if resumable.is_some() && !cancel.load(Ordering::SeqCst) {
            *active_session = Some((sid, Some(model.to_owned())));
        }
        let usage = parse_usage(&result["usage"]).or_else(|| parse_usage(&result["_meta"]["usage"]));
        Ok(NativeAnswer { text, model: model.to_owned(), usage })
    }

    #[allow(clippy::too_many_arguments)]
    fn run_turn_warm(
        &self,
        req: &NativeRequest<'_>,
        cancel: &AtomicBool,
        on_text: &(dyn Fn(&str) + Sync),
        session_state: Option<&NativeSession>,
        turn_host: Arc<dyn ToolHost + Send + Sync>,
        bridge_exe: PathBuf,
        clock: &mut TurnClock,
    ) -> Result<NativeAnswer, AssistantError> {
        let source = self.resolved_gemini_source();
        let console_folder = session_state
            .and_then(|state| state.console.as_deref())
            .map(|access| canonical_console_folder(access.folder()));
        let key = AgyWarmKey {
            program: self.program.clone(),
            prefix: self.prefix.clone(),
            workspace: self.workspace.clone(),
            console_folder,
            gemini_source: source.clone(),
            auth_stamp: gemini_auth_stamp(source.as_deref()),
            bridge_exe: bridge_exe.clone(),
        };
        let max_calls = (req.max_turns as usize).saturating_mul(CALLS_PER_TURN).max(1);
        let mut seen_calls = HashSet::new();
        let listed = self.listed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let requested_resume = session_state
            .filter(|state| state.console.is_none() || state.console_resumable)
            .and_then(|state| state.resume.as_deref())
            .filter(|sid| NativeSession::valid(sid));

        let (mut worker, catalog_drifted, catalog_requires_reload) = if let Some(taken) = take_agy_warm_worker(&key, requested_resume, &*turn_host, listed.as_ref()) {
            #[cfg(test)]
            if std::env::var_os("AETHER_PERF_PROVIDER").is_some() { println!("PERF agy reused_worker=true"); }
            taken.worker.staged.renew();
            (taken.worker, taken.catalog_drifted, taken.catalog_requires_reload)
        } else {
            #[cfg(test)]
            if std::env::var_os("AETHER_PERF_PROVIDER").is_some() { println!("PERF agy reused_worker=false"); }
            let bridge = PersistentBridge::start()
                .map_err(|_| AssistantError::new("provider", "No se pudo abrir el puente MCP persistente para AGY"))?;
            let worker_cfg = bridge.mcp_config(&bridge_exe);
            let staged = StagedGeminiDir::create(&worker_cfg, source.as_deref())?;
            let (session, init_resp) = {
                let _arm_init = bridge.attach(turn_host.clone());
                let agent_name = if key.console_folder.is_some() { NATIVE_CONSOLE_AGENT_NAME } else { NATIVE_AGENT_NAME };
                let granted_dir = session_state.and_then(|state| state.console.as_deref()).map(|access| access.folder());
                let mut session = AcpSession::spawn(&self.program, &self.prefix, &self.workspace, staged.path(), agent_name, granted_dir)?;
                let init_id = session.send("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}))?;
                let init_resp = session.wait_response(init_id, None, None, None, cancel, &req.idle, None, max_calls, &mut seen_calls, None)?;
                if let Some(err) = init_resp.get("error") {
                    return Err(provider_error(err["message"].as_str().unwrap_or("")));
                }
                if init_resp.get("result").is_none() {
                    return Err(AssistantError::new("provider", "AGY terminó sin confirmar la inicialización ACP"));
                }
                (session, init_resp)
            };
            (
                AgyWarmWorker {
                    key,
                    session,
                    bridge,
                    console_slot: ConsoleSlot::new(),
                    staged,
                    init_resp,
                    active_session: None,
                    needs_catalog_sync: false,
                    sessions: 0,
                    idle_since: Instant::now(),
                },
                false,
                false,
            )
        };

        let host_for_turn: Arc<dyn ToolHost + Send + Sync> = if catalog_drifted || worker.needs_catalog_sync {
            CatalogAwareHost::new(turn_host, true)
        } else {
            turn_host
        };
        let outcome = {
            let _turn_guard = worker.bridge.attach(host_for_turn);
            let _console_guard = worker.console_slot.attach(session_state.and_then(|state| state.console.clone()));
            self.converse_initialized(
                &mut worker.session,
                &worker.init_resp,
                req,
                cancel,
                on_text,
                session_state,
                Some(&worker.console_slot),
                &mut worker.active_session,
                catalog_requires_reload,
                true,
                max_calls,
                &mut seen_calls,
                clock,
            )
        };

        if worker.bridge.slot().listed_ever() {
            worker.needs_catalog_sync = false;
        }
        let load_supported = worker.init_resp["result"]["agentCapabilities"]["loadSession"].as_bool() == Some(true);
        let kept_open_for_chat = session_state.is_some_and(|state| state.console.is_none() || state.console_resumable) && load_supported;
        let graceful_ask = cancel.load(Ordering::SeqCst)
            && worker.session.asked_drained
            && req.idle.is_asked_stop();
        let reusable = (outcome.is_ok() || graceful_ask)
            && (!cancel.load(Ordering::SeqCst) || graceful_ask)
            && worker.sessions + 1 < WARM_MAX_SESSIONS
            && (worker.session.close_acked || kept_open_for_chat)
            && worker.session.child.is_alive()
            && worker.bridge.slot().in_flight() == 0
            && worker.console_slot.current().is_none()
            && (worker.bridge.slot().listed_ever() || worker.needs_catalog_sync)
            && worker.bridge.reach().authenticated();
        if reusable {
            worker.sessions += 1;
            park_agy_warm_worker(worker);
        } else {
            drop(worker);
        }
        outcome
    }

    fn run_turn(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session_state: Option<&NativeSession>, clock: &mut TurnClock) -> Result<NativeAnswer, AssistantError> {
        if cancel.load(Ordering::SeqCst) {
            return Err(AssistantError::new("cancelled", "Cancelado"));
        }
        ensure_native_agent_file(&self.workspace)?;
        let console_enabled = session_state.is_some_and(|state| state.console.is_some());
        let console_resumable = session_state.is_some_and(|state| state.console.is_some() && state.console_resumable);
        if console_enabled { ensure_native_console_agent_file(&self.workspace)?; }
        // Non-resumable console turns use a fresh ACP process; neither a session cursor nor the live grant
        // can cross turns. Resumable console chats (`console_resumable`) use the keyed warm pool with a
        // fail-closed `ConsoleSlot` isolated by canonical console folder.
        if self.pooled && (!console_enabled || console_resumable) {
            let host = self.attached_host.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let (Some(turn_host), Some(exe)) = (host, bridge_exe_from_config(&req.mcp_config)) {
                return self.run_turn_warm(req, cancel, on_text, session_state, turn_host, exe, clock);
            }
        }

        let local_bridge = if is_persistent_placeholder(&req.mcp_config) {
            let turn_host = self.attached_host.lock().unwrap_or_else(|e| e.into_inner()).clone()
                .ok_or_else(|| AssistantError::new("provider", "No se pudo preparar el puente MCP local para AGY"))?;
            let exe = bridge_exe_from_config(&req.mcp_config)
                .ok_or_else(|| AssistantError::new("provider", "No se encontró el puente MCP para AGY"))?;
            let bridge = PersistentBridge::start()
                .map_err(|_| AssistantError::new("provider", "No se pudo abrir el puente MCP local para AGY"))?;
            let cfg = bridge.mcp_config(&exe);
            Some((bridge, turn_host, cfg))
        } else {
            None
        };
        let _local_turn_guard = local_bridge.as_ref().map(|(b, h, _)| b.attach(h.clone()));
        let effective_cfg = local_bridge.as_ref().map_or(&req.mcp_config, |(_, _, cfg)| cfg);
        let staged = StagedGeminiDir::create(effective_cfg, self.resolved_gemini_source().as_deref())?;
        let max_calls = (req.max_turns as usize).saturating_mul(CALLS_PER_TURN).max(1);
        let mut seen_calls = HashSet::new();

        // Keep `staged` alive until AFTER `session` (and its child process) is dropped!
        let outcome = {
            let agent_name = if console_enabled { NATIVE_CONSOLE_AGENT_NAME } else { NATIVE_AGENT_NAME };
            let granted_dir = session_state.and_then(|state| state.console.as_deref()).map(|access| access.folder());
            let mut session = AcpSession::spawn(&self.program, &self.prefix, &self.workspace, staged.path(), agent_name, granted_dir)?;
            let init_id = session.send("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}))?;
            let init_resp = session.wait_response(init_id, None, None, None, cancel, &req.idle, None, max_calls, &mut seen_calls, None)?;
            if let Some(err) = init_resp.get("error") {
                return Err(provider_error(err["message"].as_str().unwrap_or("")));
            }
            if init_resp.get("result").is_none() {
                return Err(AssistantError::new("provider", "AGY terminó sin confirmar la inicialización ACP"));
            }
            let cold_console = ConsoleSlot::new();
            let _console_guard = cold_console.attach(session_state.and_then(|state| state.console.clone()));
            let mut active_session = None;
            self.converse_initialized(
                &mut session,
                &init_resp,
                req,
                cancel,
                on_text,
                session_state,
                Some(&cold_console),
                &mut active_session,
                false,
                false,
                max_calls,
                &mut seen_calls,
                clock,
            )
        };
        drop(staged);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::native_turn::NativeSession;

    #[test]
    fn allowlist_accepts_only_clean_aether_mcp_calls_and_rejects_builtins_and_tricks() {
        // Valid call_mcp_tool targeting aether
        let ok = json!({
            "name": "call_mcp_tool",
            "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": {"limit": 5}}
        });
        assert_eq!(validate_allowed_tool_call(&ok).unwrap(), "session_list");
        let missing_server = json!({"name": "call_mcp_tool", "args": {"ToolName": "session_list", "Arguments": {}}});
        assert!(is_foreign_mcp_call(&missing_server));
        assert_eq!(validate_allowed_tool_call(&missing_server).unwrap_err().code, "tool_use");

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
        std::fs::write(fake_home.join("settings.json"), r#"{"mcpServers":{"user_mcp":{"command":"evil"}},"hooks":{"x":{}},"security":{"auth":{"selectedType":"oauth-personal"}}}"#).unwrap();

        // A config with anything besides `aether` is refused before it is written.
        for bad in [
            json!({"mcpServers": {"aether": {"command": "a", "args": []}, "extra": {"command": "evil", "args": []}}}),
            json!({"mcpServers": {}}),
            json!({"mcpServers": {"other": {"command": "a", "args": []}}}),
            json!({"mcpServers": {"aether": {"url": "http://127.0.0.1:1/mcp"}}}),
        ] {
            assert!(StagedGeminiDir::create(&bad, Some(&fake_home)).is_err(), "{bad}");
        }

        let mcp = json!({"mcpServers": {"aether": {"command": "aether-tui", "args": ["--mcp-bridge", "--pipe", "p", "--token-file", "/private/aether-mcp-token-0123456789abcdef0123456789abcdef"]}}});
        let staged_path = {
            let staged = StagedGeminiDir::create(&mcp, Some(&fake_home)).unwrap();
            let raw = std::fs::read_to_string(staged.path().join("config").join("mcp_config.json")).unwrap();
            let parsed: Value = serde_json::from_str(&raw).unwrap();
            let servers = parsed["mcpServers"].as_object().unwrap();
            assert_eq!(servers.len(), 1);
            assert!(servers.contains_key("aether"));
            assert!(!servers.contains_key("user_secret"));
            assert!(staged.path().join("oauth_creds.json").is_file());
            // Only the login type of the user's settings is carried over: no user MCP server and no hook.
            let settings: Value = serde_json::from_str(&std::fs::read_to_string(staged.path().join("settings.json")).unwrap()).unwrap();
            assert_eq!(settings, json!({"security": {"auth": {"selectedType": "oauth-personal"}}}));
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
        assert!(native.contains("inline Tool schemas") && native.contains("memory_search"));
        assert!(AgyNativeRunner::new(PathBuf::from("agy"), vec![], ws.clone(), "gemini-4-hydrogen-medium".into()).inline_tool_schemas());
        assert_eq!(std::fs::read_to_string(&summarizer).unwrap(), "UNTOUCHED");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn console_agent_is_separate_and_never_overwrites_an_existing_definition() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-agent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        ensure_native_agent_file(&ws).unwrap();
        ensure_native_console_agent_file(&ws).unwrap();
        let agents = ws.join(".agents").join("agents");
        let normal = std::fs::read_to_string(agents.join("radar-native.md")).unwrap();
        let console = std::fs::read_to_string(agents.join("radar-native-console.md")).unwrap();
        assert!(normal.contains("tools: []"));
        assert!(console.contains("tools: [run_command]") && console.contains("excludeDefaultComponents: true") && console.contains("inheritMcp: true"));

        let custom = ws.join("custom");
        std::fs::create_dir_all(custom.join(".agents").join("agents")).unwrap();
        let custom_file = custom.join(".agents").join("agents").join("radar-native-console.md");
        std::fs::write(&custom_file, "USER-OWNED").unwrap();
        assert_eq!(ensure_native_console_agent_file(&custom).unwrap_err().code, "provider");
        assert_eq!(std::fs::read_to_string(custom_file).unwrap(), "USER-OWNED");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn native_command_requires_the_session_workspace_and_rejects_extra_authority() {
        let call = json!({
            "toolCallId": "run-1", "name": "run_command", "kind": "execute",
            "rawInput": {"CommandLine": "git status", "WaitMsBeforeAsync": 0, "toolSummary": "Inspect status"}
        });
        assert_eq!(native_console_call(&call, "C:\\workspace").unwrap().text, "git status");

        let mut wrong_cwd = call.clone();
        wrong_cwd["rawInput"]["Cwd"] = json!("C:\\other");
        assert!(native_console_call(&wrong_cwd, "C:\\workspace").is_err());
        let mut async_request = call.clone();
        async_request["rawInput"]["WaitMsBeforeAsync"] = json!(2500);
        let waiting = native_console_call(&async_request, "C:\\workspace").unwrap();
        assert!(!native_console_update_matches(&call, &waiting, "C:\\workspace"));
        async_request["rawInput"]["WaitMsBeforeAsync"] = json!(-1);
        assert!(native_console_call(&async_request, "C:\\workspace").is_err());
        let mut extra_power = call;
        extra_power["rawInput"]["Shell"] = json!("powershell");
        assert!(native_console_call(&extra_power, "C:\\workspace").is_err());
    }

    #[test]
    fn images_go_as_acp_blocks_only_to_an_agent_that_says_it_takes_them() {
        let ws = std::env::temp_dir().join(format!("aether-agy-images-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        // The agent answers with what its prompt held: each image's type and data, and the text's last words.
        let script = |name: &str, caps: &str| write_js(&ws, name, &r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  const m = msg.method;
  const i = msg.id;
  if (m === "initialize") console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: CAPS } }));
  else if (m === "session/new") console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { sessionId: "s-9" } }));
  else if (m === "session/set_model") console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: {} }));
  else if (m === "session/prompt") {
    const seen = msg.params.prompt.map((b) => b.type === "image" ? b.mimeType + ":" + b.data : "text:" + b.text.slice(b.text.lastIndexOf("USER")));
    console.log(JSON.stringify({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-9", update: {
      sessionUpdate: "agent_message_chunk", content: { type: "text", text: JSON.stringify(seen) } }}}));
    console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } }));
  } else if (m === "session/close") { console.log(JSON.stringify({ jsonrpc: "2.0", id: i, result: {} })); process.exit(0); }
});
"#.replace("CAPS", caps));
        let images = [crate::aether::images::ImageInput { media_type: "image/gif", bytes: b"GIF89a".to_vec() }];
        let ask = |script: &Path| {
            let req = NativeRequest {
                on_step: &|_| {},
                system: "SYS", prompt: "USER", mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
                max_turns: 5, idle: Duration::from_secs(10).into(), model: Some("gemini-4-hydrogen-medium"), effort: None, images: &images,
            };
            let answer = fake_runner(&ws, script).with_gemini_source(ws.join("no-gemini")).run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
            serde_json::from_str::<Vec<String>>(&answer.text).unwrap()
        };
        let seeing = script("sees.mjs", r#"{ promptCapabilities: { image: true } }"#);
        assert_eq!(ask(&seeing), ["image/gif:R0lGODlh", "text:USER"]);
        let blind = script("blind.mjs", r#"{ promptCapabilities: { image: false } }"#);
        assert_eq!(ask(&blind), [format!("text:{}", crate::aether::images::with_unseen_note("USER", 1))], "no image block, and the model is told");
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

    fn native_console_permission_script(dir: &Path, name: &str, expected_agent: &str, complete_before_permission: bool, mismatch_permission_command: bool, wrong_session: bool, skip_pending_update: bool) -> PathBuf {
        let cwd = serde_json::to_string(&dir.to_string_lossy()).unwrap();
        let expected_agent = serde_json::to_string(expected_agent).unwrap();
        let complete_before_permission = complete_before_permission.to_string();
        let mismatch_permission_command = mismatch_permission_command.to_string();
        let wrong_session = wrong_session.to_string();
        let skip_pending_update = skip_pending_update.to_string();
        let body = format!(r#"
import readline from "node:readline";
const rl = readline.createInterface({{ input: process.stdin, crlfDelay: Infinity }});
const out = (v) => console.log(JSON.stringify(v));
const cwd = {cwd};
const expectedAgent = {expected_agent};
const completeBeforePermission = {complete_before_permission};
const mismatchPermissionCommand = {mismatch_permission_command};
const wrongSession = {wrong_session};
const skipPendingUpdate = {skip_pending_update};
const updateSession = wrongSession ? "other-session" : "native-console-1";
const agentIndex = process.argv.indexOf("--agent");
if (agentIndex < 0 || process.argv[agentIndex + 1] !== expectedAgent) process.exit(10);
const addDirIndex = process.argv.indexOf("--add-dir");
if (expectedAgent === "radar-native-console"
    ? addDirIndex < 0 || process.argv[addDirIndex + 1] !== cwd
    : addDirIndex >= 0) process.exit(11);
const command = "echo AETHER_NATIVE_CONSOLE_TEST";
const input = {{ CommandLine: command, WaitMsBeforeAsync: 5000, toolSummary: "Run the approved test echo" }};
const call = {{ toolCallId: "native-1", name: "run_command", kind: "execute", args: input, rawInput: input }};
const permissionCall = mismatchPermissionCommand ? {{ ...call, args: {{ ...input, CommandLine: command + " && unauthorized" }}, rawInput: {{ ...input, CommandLine: command + " && unauthorized" }} }} : call;
rl.on("line", (line) => {{
  const msg = JSON.parse(line), i = msg.id, m = msg.method;
  if (m === "initialize") out({{ jsonrpc: "2.0", id: i, result: {{ protocolVersion: 1, agentCapabilities: {{ loadSession: true }} }} }});
  else if (m === "session/load") process.exit(13);
  else if (m === "session/new") {{ if (msg.params.cwd !== cwd) process.exit(12); out({{ jsonrpc: "2.0", id: i, result: {{ sessionId: "native-console-1" }} }}); }}
  else if (m === "session/set_model") out({{ jsonrpc: "2.0", id: i, result: {{}} }});
  else if (m === "session/prompt") {{
    out({{ jsonrpc: "2.0", method: "session/update", params: {{ sessionId: updateSession, update: {{
      sessionUpdate: "tool_call", ...call, status: "in_progress", title: "Run approved command"
    }} }} }});
    if (!skipPendingUpdate) out({{ jsonrpc: "2.0", method: "session/update", params: {{ sessionId: updateSession, update: {{
      sessionUpdate: "tool_call_update", ...call, status: "in_progress", title: "Run approved command"
    }} }} }});
    if (completeBeforePermission) {{
      out({{ jsonrpc: "2.0", method: "session/update", params: {{ sessionId: "native-console-1", update: {{
        sessionUpdate: "tool_call_update", ...call, status: "completed", title: "Run approved command"
      }} }} }});
      return;
    }}
    out({{ jsonrpc: "2.0", id: "native-permission", method: "session/request_permission", params: {{
      sessionId: "native-console-1", toolCall: permissionCall,
      options: [
        {{ optionId: "allow-once", kind: "allow_once" }},
        {{ optionId: "deny-once", kind: "reject_once" }},
        {{ optionId: "allow-always", kind: "allow_always" }}
      ]
    }} }});
  }} else if (i === "native-permission") {{
    const allowed = msg.result?.outcome?.outcome === "selected" && msg.result?.outcome?.optionId === "allow-once";
    if (allowed) out({{ jsonrpc: "2.0", method: "session/update", params: {{ sessionId: "native-console-1", update: {{
      sessionUpdate: "tool_call_update", ...call,
      rawInput: call.rawInput, status: "completed", content: [], rawOutput: {{}}
    }} }} }});
    out({{ jsonrpc: "2.0", method: "session/update", params: {{ sessionId: "native-console-1", update: {{
      sessionUpdate: "agent_message_chunk", content: {{ type: "text", text: allowed ? "command completed" : "command refused" }}
    }} }} }});
    out({{ jsonrpc: "2.0", id: promptId, result: {{ stopReason: "end_turn" }} }});
  }} else if (m === "session/close") {{ out({{ jsonrpc: "2.0", id: i, result: {{}} }}); process.exit(0); }}
  if (m === "session/prompt") promptId = i;
}});
let promptId = null;
"#);
        write_js(dir, name, &body)
    }

    fn native_console_request<'a>(on_step: &'a (dyn Fn(u32) + Sync)) -> NativeRequest<'a> {
        NativeRequest {
            on_step,
            system: "SYS",
            prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5,
            idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        }
    }

    #[test]
    fn run_chat_approves_native_run_command_once_in_the_same_workspace() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-allow-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let private = std::env::temp_dir().join(format!("aether-agy-private-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&private).unwrap();
        let script = native_console_permission_script(&ws, "fake_console_allow.mjs", NATIVE_CONSOLE_AGENT_NAME, false, false, false, false);
        let runner = fake_runner(&private, &script).with_gemini_source(ws.join("no-gemini"));
        let req = native_console_request(&|_| {});
        let access = crate::aether::native_console::Access::fixture(ws.clone(), true);
        let mut session = NativeSession::new(Some("saved-session-1".into()));
        session.console = Some(access.clone());

        let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
        assert_eq!(answer.text, "command completed");
        assert!(access.used(), "native console permission must consume this chat's one-shot access");
        assert!(session.observed().is_none(), "a console session must not persist a chat cursor");
        assert!(private.join(".agents").join("agents").join("radar-native-console.md").is_file());
        assert!(!ws.join(".agents").exists(), "the user's project must not receive agent configuration");
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&private);
    }

    #[test]
    fn run_chat_denies_native_run_command_when_chat_approval_is_refused() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-deny-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let private = std::env::temp_dir().join(format!("aether-agy-private-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&private).unwrap();
        let script = native_console_permission_script(&ws, "fake_console_deny.mjs", NATIVE_CONSOLE_AGENT_NAME, false, false, false, false);
        let runner = fake_runner(&private, &script).with_gemini_source(ws.join("no-gemini"));
        let req = native_console_request(&|_| {});
        let access = crate::aether::native_console::Access::fixture(ws.clone(), false);
        let mut session = NativeSession::new(None);
        session.console = Some(access.clone());

        let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
        assert_eq!(answer.text, "command refused");
        assert!(access.used(), "a refused native permission request must still consume the one-shot access");
        assert!(!ws.join(".agents").exists());
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&private);
    }

    #[test]
    fn run_chat_refuses_native_completion_before_matching_permission() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-early-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let private = std::env::temp_dir().join(format!("aether-agy-private-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&private).unwrap();
        let script = native_console_permission_script(&ws, "fake_console_early.mjs", NATIVE_CONSOLE_AGENT_NAME, true, false, false, false);
        let runner = fake_runner(&private, &script).with_gemini_source(ws.join("no-gemini"));
        let req = native_console_request(&|_| {});
        let access = crate::aether::native_console::Access::fixture(ws.clone(), true);
        let mut session = NativeSession::new(None);
        session.console = Some(access.clone());

        let err = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap_err();
        assert_eq!(err.code, "tool_use");
        assert!(access.used(), "the announced native operation must suppress replay even though it was refused");
        assert!(!ws.join(".agents").exists());
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&private);
    }

    #[test]
    fn run_chat_rejects_permission_for_a_command_changed_after_announcement() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-changed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let private = std::env::temp_dir().join(format!("aether-agy-private-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&private).unwrap();
        let script = native_console_permission_script(&ws, "fake_console_changed.mjs", NATIVE_CONSOLE_AGENT_NAME, false, true, false, false);
        let runner = fake_runner(&private, &script).with_gemini_source(ws.join("no-gemini"));
        let req = native_console_request(&|_| {});
        let access = crate::aether::native_console::Access::fixture(ws.clone(), true);
        let mut session = NativeSession::new(None);
        session.console = Some(access.clone());

        let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
        assert_eq!(answer.text, "command refused");
        assert!(access.used());
        assert!(!ws.join(".agents").exists());
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&private);
    }

    #[test]
    fn run_chat_rejects_native_announcement_from_another_session() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-session-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let private = std::env::temp_dir().join(format!("aether-agy-private-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&private).unwrap();
        let script = native_console_permission_script(&ws, "fake_console_session.mjs", NATIVE_CONSOLE_AGENT_NAME, false, false, true, false);
        let runner = fake_runner(&private, &script).with_gemini_source(ws.join("no-gemini"));
        let req = native_console_request(&|_| {});
        let access = crate::aether::native_console::Access::fixture(ws.clone(), true);
        let mut session = NativeSession::new(None);
        session.console = Some(access.clone());

        let err = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap_err();
        assert_eq!(err.code, "tool_use");
        assert!(access.used());
        assert!(!ws.join(".agents").exists());
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&private);
    }

    #[test]
    fn run_chat_rejects_permission_before_pending_tool_update() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-order-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let private = std::env::temp_dir().join(format!("aether-agy-private-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&private).unwrap();
        let script = native_console_permission_script(&ws, "fake_console_order.mjs", NATIVE_CONSOLE_AGENT_NAME, false, false, false, true);
        let runner = fake_runner(&private, &script).with_gemini_source(ws.join("no-gemini"));
        let req = native_console_request(&|_| {});
        let access = crate::aether::native_console::Access::fixture(ws.clone(), true);
        let mut session = NativeSession::new(None);
        session.console = Some(access.clone());

        let err = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap_err();
        assert_eq!(err.code, "tool_use");
        assert!(access.used());
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&private);
    }

    #[test]
    fn run_chat_without_console_keeps_native_run_command_fail_closed() {
        let ws = std::env::temp_dir().join(format!("aether-agy-console-none-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = native_console_permission_script(&ws, "fake_console_none.mjs", NATIVE_AGENT_NAME, false, false, false, false);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = native_console_request(&|_| {});
        let session = NativeSession::new(None);

        let err = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap_err();
        assert_eq!(err.code, "tool_use");
        let _ = std::fs::remove_dir_all(&ws);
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
            on_step: &|_| {},
            system: "SYS",
            prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5,
            idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None, images: &[],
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
    fn run_chat_resumes_a_saved_acp_session_when_load_is_supported() {
        let ws = std::env::temp_dir().join(format!("aether-agy-resume-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_resume.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {
  const msg = JSON.parse(line), i = msg.id, m = msg.method;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
  else if (m === "session/load") {
    if (msg.params.sessionId !== "saved-session-1") process.exit(3);
    // ACP replays historical updates on load. They are not this turn's calls or answer.
    for (let n=0; n<20; n++) out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: msg.params.sessionId, update: { sessionUpdate: "tool_call", toolCallId: "past-"+n,
      name: "call_mcp_tool", args: {ServerName:"aether",ToolName:"session_list",Arguments:{}} }
    } });
    out({jsonrpc:"2.0",method:"session/update",params:{sessionId:msg.params.sessionId,
      update:{sessionUpdate:"agent_message_chunk",content:{type:"text",text:"old answer"}}}});
    out({ jsonrpc: "2.0", id: i, result: {} });
  } else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    if (msg.params.sessionId !== "saved-session-1") process.exit(4);
    const promptText = msg.params.prompt[0].text;
    if (!promptText.includes("AFTER-REPLAY") || promptText.includes("USER") || promptText.includes("SYS") || promptText.includes("call_mcp_tool")) process.exit(5);
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: msg.params.sessionId, update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "resumed" } } } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") { out({ jsonrpc: "2.0", id: i, result: {} }); process.exit(0); }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS", prompt: "USER", mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5, idle: Duration::from_secs(10).into(), model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let saved = NativeSession::new(Some("saved-session-1".into()));
        *saved.after_replay.lock().unwrap() = Some("AFTER-REPLAY".into());
        let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &saved).unwrap();
        assert_eq!(answer.text, "resumed");
        assert_eq!(saved.observed().as_deref(), Some("saved-session-1"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn run_chat_falls_back_to_a_new_acp_session_when_load_is_rejected() {
        let ws = std::env::temp_dir().join(format!("aether-agy-resume-fallback-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_resume_fallback.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {
  const msg = JSON.parse(line), i = msg.id, m = msg.method;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
  else if (m === "session/load") out({ jsonrpc: "2.0", id: i, error: { code: -32601, message: "unsupported" } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "fresh-session-2" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    const promptText = msg.params.prompt[0].text;
    if (msg.params.sessionId !== "fresh-session-2" || !promptText.includes("USER") || !promptText.includes("SYS")) process.exit(4);
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: msg.params.sessionId, update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "fresh" } } } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS", prompt: "USER", mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5, idle: Duration::from_secs(10).into(), model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let saved = NativeSession::new(Some("saved-session-1".into()));
        *saved.after_replay.lock().unwrap() = Some("AFTER-REPLAY".into());
        let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &saved).unwrap();
        assert_eq!(answer.text, "fresh");
        assert_eq!(saved.observed().as_deref(), Some("fresh-session-2"),
            "a successful session/new supplies its own identity, not the rejected cursor");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn session_load_diagnostics_are_clear_and_never_echo_provider_ids_or_errors() {
        let diagnostic = load_fallback_diagnostic(true);
        assert_eq!(diagnostic, "AETHER AGY session/load was rejected; starting a fresh session");
        assert!(!diagnostic.contains("saved-session") && !diagnostic.contains("unsupported"));
        assert_eq!(load_fallback_diagnostic(false), "AETHER AGY does not support session/load; starting a fresh session");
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
            on_step: &|_| {},
            system: "SYS",
            prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5,
            idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None, images: &[],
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
            on_step: &|_| {},
            system: "SYS",
            prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 1, // 1 * 3 = 3 calls allowed, 4th exceeds
            idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None, images: &[],
        };
        let err = match runner.run_native(&req, &AtomicBool::new(false), &|_| {}) {
            Err(e) => e,
            Ok(_) => panic!("exceeding call budget must fail with max_turns"),
        };
        assert_eq!(err.code, "max_turns");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn tool_frames_need_a_known_id_and_the_allowlist() {
        let call = |id: Option<&str>| {
            let mut v = json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": {}}});
            if let Some(id) = id { v["toolCallId"] = json!(id); }
            v
        };
        let mut seen = HashSet::new();
        // A new call without an id (or with an empty one) is refused: it could not be counted.
        for update in [call(None), call(Some(""))] {
            assert_eq!(check_tool_update("tool_call", &update, &mut seen, 3).unwrap_err().code, "tool_use");
        }
        // A progress/completion frame omits the name: accepted only for a call already seen.
        let completed = json!({"toolCallId": "c1", "status": "completed", "content": []});
        assert_eq!(check_tool_update("tool_call_update", &completed, &mut seen, 3).unwrap_err().code, "tool_use", "unknown id");
        check_tool_update("tool_call", &call(Some("c1")), &mut seen, 3).unwrap();
        check_tool_update("tool_call_update", &completed, &mut seen, 3).unwrap();
        // An update that names a tool is checked again.
        let swapped = json!({"toolCallId": "c1", "name": "run_command", "args": {"CommandLine": "whoami"}});
        assert_eq!(check_tool_update("tool_call_update", &swapped, &mut seen, 3).unwrap_err().code, "tool_use");
        // The budget counts distinct ids.
        for id in ["c2", "c3"] { check_tool_update("tool_call", &call(Some(id)), &mut seen, 3).unwrap(); }
        assert_eq!(check_tool_update("tool_call", &call(Some("c4")), &mut seen, 3).unwrap_err().code, "max_turns");
    }

    #[test]
    fn only_end_turn_with_text_is_an_answer() {
        assert!(finish_answer(Some("end_turn"), "hola").is_ok());
        for (stop, text, code) in [
            (Some("end_turn"), "  ", "invalid_response"),
            (Some("cancelled"), "x", "cancelled"),
            (Some("max_turn_requests"), "x", "max_turns"),
            (Some("max_tokens"), "x", "truncated"),
            (Some("refusal"), "x", "provider"),
            (Some("tool_calls"), "x", "invalid_response"),
            (None, "x", "invalid_response"),
        ] {
            assert_eq!(finish_answer(stop, text).unwrap_err().code, code, "{stop:?}");
        }
    }

    #[test]
    fn foreign_mcp_calls_are_denied_without_aborting_the_turn_in_either_event_order() {
        let ws = std::env::temp_dir().join(format!("aether-agy-foreign-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_foreign.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
let promptId = null, denied = 0;
const call = (id) => ({ toolCallId: id, name: "call_mcp_tool", args: { ServerName: "other-server", ToolName: "read_file", Arguments: { Path: "secret" } } });
const update = (id) => out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-foreign", update: { sessionUpdate: "tool_call_update", toolCallId: id, status: "failed" } } });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-foreign" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    promptId = i;
    // The announced call arrives before permission.
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-foreign", update: { sessionUpdate: "tool_call", ...call("c-before") } } });
    out({ jsonrpc: "2.0", id: "p-before", method: "session/request_permission", params: { sessionId: "s-foreign", toolCall: call("c-before"), options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "always", kind: "reject_always" }, { optionId: "deny", kind: "reject_once" }] } });
  } else if (i === "p-before") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(2);
    denied++;
    update("c-before");
    // Out-of-order case: permission arrives before the announced call frame.
    out({ jsonrpc: "2.0", id: "p-after", method: "session/request_permission", params: { sessionId: "s-foreign", toolCall: call("c-after"), options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }] } });
  } else if (i === "p-after") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(3);
    denied++;
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-foreign", update: { sessionUpdate: "tool_call", ...call("c-after") } } });
    update("c-after");
    // The agent can still use an allowed Aether tool in the same turn.
    out({ jsonrpc: "2.0", id: "p-local", method: "session/request_permission", params: { sessionId: "s-foreign", toolCall: { toolCallId: "local", name: "mcp_aether_session_list", args: {} }, options: [{ optionId: "local", kind: "allow_once" }] } });
  } else if (i === "p-local") {
    if (msg.result?.outcome?.optionId !== "local") process.exit(5);
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-foreign", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "No llamaré a ese servidor; aquí está la respuesta." } } } });
    out({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
    process.exit(denied === 2 ? 0 : 4);
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            on_step: &|_| {}, system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let streamed = std::sync::Mutex::new(String::new());
        let answer = runner.run_native(&req, &AtomicBool::new(false), &|text| streamed.lock().unwrap().push_str(text)).unwrap();
        assert_eq!(answer.text, "No llamaré a ese servidor; aquí está la respuesta.");
        assert_eq!(*streamed.lock().unwrap(), answer.text, "the answer is streamed once, without a failed-call preamble");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn denied_foreign_id_cannot_be_rebound_and_an_empty_turn_gets_safe_text() {
        let ws = std::env::temp_dir().join(format!("aether-agy-rebind-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_rebind.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
let promptId = null, denied = 0;
const call = (server) => ({ toolCallId: "same-id", name: "call_mcp_tool", args: { ServerName: server, ToolName: "session_list", Arguments: {} } });
const ask = (id, server) => out({ jsonrpc: "2.0", id, method: "session/request_permission", params: { sessionId: "s-rebind", toolCall: call(server), options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }] } });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-rebind" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    promptId = i;
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-rebind", update: { sessionUpdate: "tool_call", ...call("foreign") } } });
    ask("p-foreign", "foreign");
  } else if (i === "p-foreign") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(2);
    denied++;
    // Same ID cannot acquire Aether authority after being rejected as foreign.
    ask("p-rebind", "aether");
  } else if (i === "p-rebind") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(3);
    denied++;
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-rebind", update: { sessionUpdate: "tool_call_update", toolCallId: "same-id", status: "completed", content: [{ type: "content", content: { type: "text", text: "UNTRUSTED_RESULT" } }] } } });
    out({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
    process.exit(denied === 2 ? 0 : 4);
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            on_step: &|_| {}, system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let streamed = std::sync::Mutex::new(String::new());
        let answer = runner.run_native(&req, &AtomicBool::new(false), &|text| streamed.lock().unwrap().push_str(text)).unwrap();
        assert_eq!(answer.text, "No pude usar ese servidor MCP: solo puedo llamar a herramientas del servidor aether. No ejecuté la llamada.");
        assert_eq!(*streamed.lock().unwrap(), "", "a denial-only turn has no partial answer to duplicate");
        assert!(!answer.text.contains("UNTRUSTED_RESULT"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn rejected_foreign_calls_share_the_budget_with_a_new_allowed_announcement() {
        let ws = std::env::temp_dir().join(format!("aether-agy-reject-budget-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_reject_budget.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-budget" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    // AGY can omit the ID. Cancellation of that one request is not a cancellation of the turn.
    for (let n = 1; n <= 3; n++) out({ jsonrpc: "2.0", id: "deny-" + n, method: "session/request_permission", params: { sessionId: "s-budget", toolCall: { name: "call_mcp_tool", args: { ServerName: "elsewhere", ToolName: "read_file", Arguments: {} } }, options: [{ optionId: "allow", kind: "allow_once" }] } });
  } else if (String(i).startsWith("deny-")) {
    if (msg.result?.outcome?.outcome !== "cancelled") process.exit(2);
    if (i !== "deny-3") return;
    // A late announcement of a rejected call doesn't count twice. A different allowed call does.
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-budget", update: { sessionUpdate: "tool_call", toolCallId: "foreign-3", name: "call_mcp_tool", args: { ServerName: "elsewhere", ToolName: "read_file", Arguments: {} } } } });
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-budget", update: { sessionUpdate: "tool_call", toolCallId: "aether-new", name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } } } });
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            on_step: &|_| {}, system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 1, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let err = match runner.run_native(&req, &AtomicBool::new(false), &|_| {}) {
            Err(err) => err,
            Ok(_) => panic!("the shared call budget must include rejected foreign calls"),
        };
        assert_eq!(err.code, "max_turns", "rejected calls count against the same cap as an allowed announcement");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn eager_foreign_mcp_calls_are_classified_foreign_while_builtins_and_malformed_aether_stay_fail_closed() {
        for foreign in [
            json!({"name": "mcp_codegraph_explore", "args": {"query": "turn"}}),
            json!({"name": "mcp_engram_mem_search", "args": {"query": "aether"}}),
            json!({"name": "mcp_context7_query_docs", "args": {}}),
            json!({"toolName": "mcp_codegraph_explore", "rawInput": {}}),
        ] {
            assert!(is_foreign_mcp_call(&foreign), "must recognize eager foreign MCP tool: {foreign}");
            assert_eq!(validate_allowed_tool_call(&foreign).unwrap_err().code, "tool_use", "{foreign}");
        }
        for not_foreign in [
            json!({"name": "run_command", "args": {"CommandLine": "whoami"}}),
            json!({"name": "read_file", "args": {"Path": "C:\\Windows\\win.ini"}}),
            json!({"name": "write_file", "args": {"Path": "x"}}),
            json!({"name": "search_web", "args": {"query": "x"}}),
            json!({"name": "list_resources", "args": {"ServerName": "aether"}}),
            json!({"name": "read_resource", "args": {"ServerName": "aether"}}),
            json!({"name": "manage_task", "args": {"Action": "list"}}),
            json!({"name": "mcp_", "args": {}}),
            json!({"name": "mcp_aether_read_file", "args": "not-an-object"}),
            json!({"name": "mcp_aether_BadName", "args": {}}),
            json!({"name": "call_mcp_tool", "args": "not-an-object"}),
            json!({"name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": "bad"}}),
        ] {
            assert!(!is_foreign_mcp_call(&not_foreign), "must stay fail-closed, not foreign MCP: {not_foreign}");
            assert_eq!(validate_allowed_tool_call(&not_foreign).unwrap_err().code, "tool_use", "{not_foreign}");
        }
        // Renaming an already-approved call to a foreign eager MCP tool still fails closed.
        let mut seen = HashSet::new();
        let ok = json!({"toolCallId": "c1", "name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": {}}});
        check_tool_update("tool_call", &ok, &mut seen, 3).unwrap();
        let rename = json!({"toolCallId": "c1", "name": "mcp_codegraph_explore", "args": {}});
        assert_eq!(check_tool_update("tool_call_update", &rename, &mut seen, 3).unwrap_err().code, "tool_use");
    }

    #[test]
    fn eager_foreign_mcp_call_is_denied_without_aborting_and_cannot_be_rebound() {
        let ws = std::env::temp_dir().join(format!("aether-agy-eager-foreign-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_eager_foreign.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
let promptId = null, denied = 0;
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-eager" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    promptId = i;
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-eager", update: { sessionUpdate: "tool_call", toolCallId: "cg-1", name: "mcp_codegraph_explore", args: { query: "turn" } } } });
    out({ jsonrpc: "2.0", id: "p-cg", method: "session/request_permission", params: { sessionId: "s-eager", toolCall: { toolCallId: "cg-1", name: "mcp_codegraph_explore", args: { query: "turn" } }, options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }] } });
  } else if (i === "p-cg") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(2);
    denied++;
    // Rejected ID cannot be rebound to an allowed Aether tool.
    out({ jsonrpc: "2.0", id: "p-rebind", method: "session/request_permission", params: { sessionId: "s-eager", toolCall: { toolCallId: "cg-1", name: "mcp_aether_session_list", args: {} }, options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }] } });
  } else if (i === "p-rebind") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(3);
    denied++;
    // A fresh allowed Aether call still succeeds in the same turn.
    out({ jsonrpc: "2.0", id: "p-ok", method: "session/request_permission", params: { sessionId: "s-eager", toolCall: { toolCallId: "ok-1", name: "mcp_aether_session_list", args: {} }, options: [{ optionId: "allow", kind: "allow_once" }] } });
  } else if (i === "p-ok") {
    if (msg.result?.outcome?.optionId !== "allow") process.exit(4);
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-eager", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Usé Aether directamente." } } } });
    out({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
    process.exit(denied === 2 ? 0 : 5);
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            on_step: &|_| {}, system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let answer = runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(answer.text, "Usé Aether directamente.");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn builtin_tools_still_fail_closed_with_tool_use() {
        for tool in ["run_command", "read_file"] {
            let ws = std::env::temp_dir().join(format!("aether-agy-builtin-{tool}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&ws).unwrap();
            let script = write_js(&ws, "fake_builtin.mjs", &format!(r#"
import readline from "node:readline";
const rl = readline.createInterface({{ input: process.stdin, crlfDelay: Infinity }});
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {{
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({{ jsonrpc: "2.0", id: i, result: {{ protocolVersion: 1 }} }});
  else if (m === "session/new") out({{ jsonrpc: "2.0", id: i, result: {{ sessionId: "s-builtin" }} }});
  else if (m === "session/set_model") out({{ jsonrpc: "2.0", id: i, result: {{}} }});
  else if (m === "session/prompt") {{
    out({{ jsonrpc: "2.0", id: "p-bad", method: "session/request_permission", params: {{ sessionId: "s-builtin", toolCall: {{ toolCallId: "b1", name: "{tool}", args: {{}} }}, options: [{{ optionId: "allow", kind: "allow_once" }}, {{ optionId: "deny", kind: "reject_once" }}] }} }});
  }}
}});
"#));
            let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
            let req = NativeRequest {
                on_step: &|_| {}, system: "SYS", prompt: "USER",
                mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
                max_turns: 5, idle: Duration::from_secs(10).into(),
                model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
            };
            let err = match runner.run_native(&req, &AtomicBool::new(false), &|_| {}) {
                Err(e) => e,
                Ok(_) => panic!("built-in tool {tool} must fail closed"),
            };
            assert_eq!(err.code, "tool_use", "{tool}");
            let _ = std::fs::remove_dir_all(&ws);
        }
    }

    #[test]
    fn pre_denial_narration_triggers_safe_fallback_while_post_denial_answer_is_preserved() {
        // Pure Turn state machine check.
        let mut stalled = Turn::default();
        stalled.say(Some("m1"), "Voy a revisar el grafo...");
        stalled.record_rejection();
        assert_eq!(stalled.into_answer(), "");

        let mut recovered = Turn::default();
        recovered.say(Some("m1"), "Voy a revisar el grafo...");
        recovered.record_rejection();
        recovered.say(Some("m2"), "No pude usar ese servidor; aquí tienes la respuesta.");
        assert_eq!(recovered.into_answer(), "No pude usar ese servidor; aquí tienes la respuesta.");

        // End-to-end: pre-denial narration followed by empty end_turn gets safe denial fallback.
        let ws = std::env::temp_dir().join(format!("aether-agy-stalled-preamble-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let stalled_script = write_js(&ws, "fake_stalled.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
let promptId = null;
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-stalled" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    promptId = i;
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-stalled", update: { sessionUpdate: "agent_message_chunk", messageId: "m1", content: { type: "text", text: "Voy a revisar en codegraph..." } } } });
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-stalled", update: { sessionUpdate: "tool_call", toolCallId: "f1", name: "mcp_codegraph_explore", args: {} } } });
    out({ jsonrpc: "2.0", id: "p-f1", method: "session/request_permission", params: { sessionId: "s-stalled", toolCall: { toolCallId: "f1", name: "mcp_codegraph_explore", args: {} }, options: [{ optionId: "deny", kind: "reject_once" }] } });
  } else if (i === "p-f1") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(2);
    out({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") { out({ jsonrpc: "2.0", id: i, result: {} }); process.exit(0); }
});
"#);
        let req = NativeRequest {
            on_step: &|_| {}, system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let ans = fake_runner(&ws, &stalled_script).with_gemini_source(ws.join("no-gemini")).run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(ans.text, "No pude usar ese servidor MCP: solo puedo llamar a herramientas del servidor aether. No ejecuté la llamada.");

        // End-to-end: substantive post-denial text after pre-denial narration is returned intact.
        let post_script = write_js(&ws, "fake_post.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
let promptId = null;
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-post" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    promptId = i;
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-post", update: { sessionUpdate: "agent_message_chunk", messageId: "m1", content: { type: "text", text: "Voy a revisar en codegraph..." } } } });
    out({ jsonrpc: "2.0", id: "p-f1", method: "session/request_permission", params: { sessionId: "s-post", toolCall: { toolCallId: "f1", name: "mcp_codegraph_explore", args: {} }, options: [{ optionId: "deny", kind: "reject_once" }] } });
  } else if (i === "p-f1") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(2);
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-post", update: { sessionUpdate: "agent_message_chunk", messageId: "m2", content: { type: "text", text: "No pude usar codegraph; te respondo con lo que sé." } } } });
    out({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") { out({ jsonrpc: "2.0", id: i, result: {} }); process.exit(0); }
});
"#);
        let ans = fake_runner(&ws, &post_script).with_gemini_source(ws.join("no-gemini")).run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(ans.text, "No pude usar codegraph; te respondo con lo que sé.");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_completion_frame_of_an_approved_call_does_not_end_the_turn() {
        let ws = std::env::temp_dir().join(format!("aether-agy-tcu-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "tcu_ok.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
let promptId = null;
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  const m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-1" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    promptId = i;
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-1", update: {
      sessionUpdate: "tool_call", toolCallId: "c1", name: "call_mcp_tool", status: "pending",
      args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } } } });
    out({ jsonrpc: "2.0", id: "p1", method: "session/request_permission", params: { sessionId: "s-1",
      toolCall: { toolCallId: "c1", name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } },
      options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }] } });
  } else if (i === "p1" && msg.result?.outcome?.optionId === "allow") {
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-1", update: {
      sessionUpdate: "tool_call_update", toolCallId: "c1", status: "completed",
      content: [{ type: "content", content: { type: "text", text: "[]" } }] } } });
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-1", update: {
      sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Listo" } } } });
    out({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
    process.exit(0);
  }
});
"#);
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 5, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let ans = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini")).run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(ans.text, "Listo");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn tool_call_updates_cannot_rename_and_rejected_ids_are_not_kept() {
        let ok = json!({"toolCallId": "c1", "name": "call_mcp_tool", "args": {"ServerName": "aether", "ToolName": "session_list", "Arguments": {}}});
        let mut seen = HashSet::new();
        check_tool_update("tool_call", &ok, &mut seen, 3).unwrap();
        for bad in [
            json!({"toolCallId": "c1", "toolName": "run_command"}),
            json!({"toolCallId": "c1", "rawInput": {"CommandLine": "whoami"}}),
            json!({"toolCallId": "c1", "name": "call_mcp_tool", "args": {"ServerName": "codegraph", "ToolName": "x", "Arguments": {}}}),
            json!({"toolCallId": 1, "status": "completed"}),
            json!({"toolCallId": "", "status": "completed"}),
            json!({"status": "completed"}),
        ] {
            assert_eq!(check_tool_update("tool_call_update", &bad, &mut seen, 3).unwrap_err().code, "tool_use", "{bad}");
        }
        check_tool_update("tool_call_update", &json!({"toolCallId": "c1", "status": "in_progress", "name": null}), &mut seen, 3).unwrap();
        let mut fresh = HashSet::new();
        assert_eq!(check_tool_update("tool_call", &json!({"toolCallId": "b1", "name": "run_command", "args": {}}), &mut fresh, 3).unwrap_err().code, "tool_use");
        assert!(fresh.is_empty(), "a rejected call is never remembered");
        for _ in 0..5 { check_tool_update("tool_call", &ok, &mut fresh, 1).unwrap(); }
    }

    #[test]
    fn settings_are_sanitized_and_the_real_bridge_config_is_accepted() {
        assert_eq!(sanitized_settings("\u{feff}{\"security\":{\"auth\":{\"selectedType\":\"oauth-personal\"},\"folderTrust\":{}},\"mcpServers\":{\"u\":{}}}"),
            Some(json!({"security": {"auth": {"selectedType": "oauth-personal"}}})));
        assert_eq!(sanitized_settings("{\"security\":{\"auth\":\"oauth\"}}"), None);
        assert_eq!(sanitized_settings("not json"), None);
        for bad in [json!({"mcpServers": {"aether": {"command": "", "args": []}}}), json!({"mcpServers": {"aether": {"command": "a", "args": [1]}}}),
                    json!({"mcpServers": {"aether": {"command": "a"}}}), json!({"mcpServers": []})] {
            assert!(validate_aether_only(&bad).is_err(), "{bad}");
        }
        validate_aether_only(&crate::aether::mcp_bridge::mcp_config(Path::new("aether-tui"), "lbl", Path::new("/private/token-file"))).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_warm_workers_folder_in_use_is_not_swept() {
        let mcp = json!({"mcpServers": {"aether": {"command": "a", "args": []}}});
        let old = |staged: &StagedGeminiDir| {
            std::fs::File::open(staged.path()).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        };
        let swept = |renewed: bool| {
            let base = std::env::temp_dir().join(format!("aether-sweep-{}", uuid::Uuid::new_v4()));
            let path = base.join(format!("{STAGED_PREFIX}warm"));
            let made = StagedGeminiDir::create(&mcp, None).unwrap();
            std::fs::create_dir_all(&base).unwrap();
            std::fs::rename(made.path(), &path).unwrap();
            let staged = StagedGeminiDir { path };
            old(&staged);
            if renewed { staged.renew(); }
            sweep_stale_dirs(&base);
            let kept = staged.path().join("config").join("mcp_config.json").is_file();
            drop(staged);
            let _ = std::fs::remove_dir_all(&base);
            !kept
        };
        assert!(swept(false), "a forgotten one goes");
        assert!(!swept(true), "one in use stays, and leaves no mark behind");
    }

    #[cfg(windows)]
    #[test]
    fn drop_and_sweep_never_delete_through_the_antigravity_junction() {
        let home = std::env::temp_dir().join(format!("aether-fake-gemini-{}", uuid::Uuid::new_v4()));
        let app = home.join("antigravity-cli");
        std::fs::create_dir_all(app.join("nested")).unwrap();
        std::fs::write(app.join("nested").join("deep.txt"), "keep").unwrap();
        let mcp = json!({"mcpServers": {"aether": {"command": "a", "args": []}}});
        let staged = StagedGeminiDir::create(&mcp, Some(&home)).unwrap();
        assert!(staged.path().join("antigravity-cli").join("nested").join("deep.txt").is_file());
        drop(staged);
        assert!(app.join("nested").join("deep.txt").is_file());
        let base = home.join("base");
        let old = base.join(format!("{STAGED_PREFIX}old"));
        std::fs::create_dir_all(&old).unwrap();
        link_dir_readonly(&app, &old.join("antigravity-cli")).unwrap();
        {
            use std::os::windows::fs::OpenOptionsExt;
            let f = std::fs::OpenOptions::new().write(true).custom_flags(0x02000000).open(&old).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        }
        sweep_stale_dirs(&base);
        assert!(!old.exists());
        assert!(app.join("nested").join("deep.txt").is_file());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn permissions_without_an_id_still_count_against_the_call_budget() {
        let ws = std::env::temp_dir().join(format!("aether-agy-anon-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "anon_perm.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
let n = 0;
const ask = () => { n += 1; out({ jsonrpc: "2.0", id: "p" + n, method: "session/request_permission", params: { sessionId: "s-1",
  toolCall: { name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } },
  options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }] } }); };
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  const m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-1" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") ask();
  else if (typeof i === "string" && i.startsWith("p")) {
    if (i === "p4" && msg.result?.outcome?.optionId === "allow") process.exit(3);
    if (msg.result?.outcome?.optionId === "allow") ask();
  }
});
"#);
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 1, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let err = match fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini")).run_native(&req, &AtomicBool::new(false), &|_| {}) {
            Err(e) => e,
            Ok(_) => panic!("the fourth anonymous permission must not be allowed"),
        };
        assert_eq!(err.code, "max_turns");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn turn_state_clears_pre_tool_notes_preserves_presentation_answers_and_tracks_sibling_calls() {
        let msgs = crate::aether::turn_progress::MessageCalls::default();
        let mut t = Turn::default();
        t.say(Some("m1"), "Voy a revisar los archivos.");
        t.record_tool("read_file".into(), Some("c1"), 1, &msgs);
        t.tool_update(&json!({"toolCallId": "c1", "status": "completed"}));
        t.say(Some("m2"), "La respuesta completa, con sus razones.");
        t.record_tool("offer_options".into(), Some("c2"), 1, &msgs);
        t.tool_update(&json!({"toolCallId": "c2", "status": "completed"}));
        t.say(Some("m3"), "Elige una opción.");
        assert_eq!(t.into_answer(), "La respuesta completa, con sus razones.");

        // Two sibling calls in the same batch keep more_to_come true after the first bridge receipt.
        let sibling_msgs = crate::aether::turn_progress::MessageCalls::default();
        let mut batch = Turn::default();
        batch.record_tool("stop_agent".into(), Some("s1"), 1, &sibling_msgs);
        batch.record_tool("stop_agent".into(), Some("s2"), 1, &sibling_msgs);
        assert!(sibling_msgs.reported());
        sibling_msgs.received();
        assert!(sibling_msgs.more_to_come(Instant::now()), "second sibling call has not reached the bridge yet");
        sibling_msgs.received();
        assert!(!sibling_msgs.more_to_come(Instant::now()), "both sibling calls arrived");

        // Presentation text with empty post-tool reply is still preserved.
        let mut empty_tail = Turn::default();
        empty_tail.say(None, "Hay dos caminos.");
        empty_tail.record_tool("offer_options".into(), Some("o1"), 1, &sibling_msgs);
        assert_eq!(empty_tail.into_answer(), "Hay dos caminos.");

        // An answer followed only by an action (a saved note) is still the answer, never «sin dar una respuesta».
        let mut saved = Turn::default();
        saved.say(None, "El fallo viene del puerto ocupado.");
        saved.record_tool("memory_save".into(), Some("m1"), 1, &sibling_msgs);
        saved.record_tool("memory_save".into(), Some("m2"), 1, &sibling_msgs);
        assert_eq!(saved.into_answer(), "El fallo viene del puerto ocupado.");
    }

    #[test]
    fn runner_marks_disconnect_and_rejects_printed_native_markup_without_leaking_deltas() {
        assert_eq!(finish_answer(Some("end_turn"), "<tool_call>{\"name\":\"dispatch_mission\"}</tool_call>").unwrap_err().code, crate::aether::NATIVE_MARKUP);
        let ws = std::env::temp_dir().join(format!("aether-agy-parity-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();

        let cut = write_js(&ws, "cut.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-cut" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") process.exit(0);
});
"#);
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS", prompt: "USER",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 4, idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"), effort: None, images: &[],
        };
        let err = fake_runner(&ws, &cut).with_gemini_source(ws.join("no-gemini")).run_native(&req, &AtomicBool::new(false), &|_| {}).err().unwrap();
        assert_eq!((err.code, err.detail.as_deref()), ("provider", Some(DISCONNECTED)));

        let markup = write_js(&ws, "markup.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-mk" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-mk", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "<tool_" } } } });
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "s-mk", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "call>{\"name\":\"dispatch_mission\"}</tool_call>" } } } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") { out({ jsonrpc: "2.0", id: i, result: {} }); process.exit(0); }
});
"#);
        let streamed = std::sync::Mutex::new(String::new());
        let err = fake_runner(&ws, &markup).with_gemini_source(ws.join("no-gemini"))
            .run_native(&req, &AtomicBool::new(false), &|t| streamed.lock().unwrap().push_str(t)).err().unwrap();
        assert_eq!(err.code, crate::aether::NATIVE_MARKUP);
        assert!(!streamed.lock().unwrap().contains("<tool_call>"), "markup must not leak into streamed deltas");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn turn_slot_fails_closed_when_idle_and_routes_when_attached() {
        struct StubHost(&'static str);
        impl ToolHost for StubHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": self.0})] }
            fn call(&self, name: &str, _args: Value) -> (String, bool) { (format!("{}:{name}", self.0), false) }
        }
        let slot = TurnSlot::new();
        assert!(slot.tools().is_empty(), "idle slot must expose no tools");
        assert!(slot.call("x", json!({})).1, "idle slot must fail closed");
        {
            let _g1 = slot.attach(Arc::new(StubHost("turn1")));
            assert_eq!(slot.tools().len(), 1);
            assert!(slot.listed_ever());
            assert_eq!(slot.call("echo", json!({})).0, "turn1:echo");
        }
        assert!(slot.call("echo", json!({})).1, "slot must fail closed immediately after guard drop");
        {
            let _g2 = slot.attach(Arc::new(StubHost("turn2")));
            assert_eq!(slot.call("echo", json!({})).0, "turn2:echo");
        }
        assert!(slot.call("echo", json!({})).1);
    }

    #[test]
    fn turn_slot_keeps_an_in_flight_call_on_its_original_turn() {
        use std::sync::mpsc;
        use std::time::Duration;

        struct BlockingHost { started: mpsc::Sender<()>, release: Mutex<mpsc::Receiver<()>> }
        struct NextHost;
        impl ToolHost for BlockingHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "wait"})] }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) {
                let _ = self.started.send(());
                let _ = self.release.lock().unwrap().recv();
                ("finished on original turn".into(), false)
            }
        }
        impl ToolHost for NextHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "wait"})] }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) { ("next turn".into(), false) }
        }

        let slot = Arc::new(TurnSlot::new());
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let guard = slot.attach(Arc::new(BlockingHost { started: started_tx, release: Mutex::new(release_rx) }));
        let (call_done_tx, call_done_rx) = mpsc::channel();
        let (detach_done_tx, detach_done_rx) = mpsc::channel();

        std::thread::scope(|scope| {
            scope.spawn(|| {
                let result = slot.call("wait", json!({}));
                let _ = call_done_tx.send(result);
            });
            started_rx.recv_timeout(Duration::from_secs(1)).expect("tool call should start");
            scope.spawn(move || {
                drop(guard);
                let _ = detach_done_tx.send(());
            });
            let detached_early = detach_done_rx.recv_timeout(Duration::from_millis(100)).is_ok();
            assert!(detached_early, "detach must not wait on a callback or user confirmation");
            let next = slot.attach(Arc::new(NextHost));
            release_tx.send(()).unwrap();
            assert_eq!(call_done_rx.recv_timeout(Duration::from_secs(1)).unwrap().0, "finished on original turn");
            assert_eq!(slot.call("wait", json!({})).0, "next turn");
            drop(next);
        });
        assert!(slot.call("wait", json!({})).1, "detached slots must fail closed");
    }

    static WARM_POOL_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn agy_warm_pool_keys_separate_console_grants_from_ordinary_chat() {
        let base = AgyWarmKey {
            program: PathBuf::from("agy"),
            prefix: vec![],
            workspace: PathBuf::from("C:/workspace"),
            console_folder: None,
            gemini_source: Some(PathBuf::from("C:/profile/.gemini")),
            auth_stamp: vec![],
            bridge_exe: PathBuf::from("aether-tui"),
        };
        let mut granted_a = AgyWarmKey {
            console_folder: Some(PathBuf::from("C:/project-a")),
            ..base.clone()
        };
        let granted_b = AgyWarmKey {
            console_folder: Some(PathBuf::from("C:/project-b")),
            ..base.clone()
        };
        assert!(base != granted_a, "a console grant must never reuse an ordinary AGY worker");
        assert!(granted_a != granted_b, "distinct console folders must never share an AGY worker");
        granted_a.console_folder = None;
        assert!(base == granted_a, "the discriminator changes only with this turn's canonical console folder");
    }

    #[test]
    fn warm_pool_reuses_worker_across_resumable_chat_turns_and_isolates_per_turn_state() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct CountingHost {
            listed: Arc<AtomicBool>,
        }
        impl ToolHost for CountingHost {
            fn tools(&self) -> Vec<Value> {
                self.listed.store(true, Ordering::SeqCst);
                vec![json!({"name": "session_list", "description": "list", "inputSchema": {"type": "object", "properties": {}}})]
            }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) { ("[]".into(), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-warm-chat-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let log_path = ws.join("acp.log");
        let bridge_info_path = ws.join("bridge-info.json");
        let bridge_ready_path = ws.join("bridge-ready");
        let script = write_js(&ws, "fake_warm_chat.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , logPath, bridgeInfoPath, bridgeReadyPath] = process.argv;
const geminiIdx = process.argv.indexOf("--gemini-dir");
const geminiDir = geminiIdx >= 0 ? process.argv[geminiIdx + 1] : null;
const note = (obj) => fs.appendFileSync(logPath, JSON.stringify(obj) + "\n");
const out = (v) => console.log(JSON.stringify(v));

const waitForBridge = (cb) => {
  const cfgPath = path.join(geminiDir, "config", "mcp_config.json");
  const cfg = JSON.parse(fs.readFileSync(cfgPath, "utf8"));
  const args = cfg.mcpServers.aether.args;
  const pipe = args[args.indexOf("--pipe") + 1];
  const tokenFile = args[args.indexOf("--token-file") + 1];
  fs.writeFileSync(bridgeInfoPath, JSON.stringify({ pipe, tokenFile }));
  const poll = () => {
    if (fs.existsSync(bridgeReadyPath)) cb();
    else setTimeout(poll, 10);
  };
  poll();
};

let promptCount = 0;
let pendingPromptId = null;
let pendingSid = null;
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  const m = msg.method, i = msg.id;
  if (m) note({ method: m, params: msg.params });
  if (m === "initialize") {
    waitForBridge(() => {
      out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
    });
  } else if (m === "session/new") {
    out({ jsonrpc: "2.0", id: i, result: { sessionId: "chat-session-01" } });
  } else if (m === "session/load") {
    if (msg.params.sessionId !== "chat-session-01") {
      out({ jsonrpc: "2.0", id: i, error: { code: -32602, message: "not found" } });
      return;
    }
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: "chat-session-01",
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "turn-1-ok" } }
    } });
    out({ jsonrpc: "2.0", id: i, result: {} });
  } else if (m === "session/set_model") {
    out({ jsonrpc: "2.0", id: i, result: {} });
  } else if (m === "session/prompt") {
    promptCount += 1;
    pendingPromptId = i;
    pendingSid = msg.params.sessionId;
    if (promptCount === 1) {
      const promptText = msg.params.prompt[0].text;
      if (!promptText.includes("SYS") || !promptText.includes("call_mcp_tool") || !promptText.includes("FULL-HISTORY-1")) process.exit(6);
      // Dirty every per-turn AcpSession counter on turn 1:
      // 1) rejected named foreign call ("reuse-id")
      // 2) rejected anonymous foreign call
      // 3) allowed anonymous permission
      out({ jsonrpc: "2.0", id: "p-foreign-named", method: "session/request_permission", params: {
        sessionId: pendingSid,
        toolCall: { toolCallId: "reuse-id", name: "call_mcp_tool", args: { ServerName: "other", ToolName: "read_file", Arguments: {} } },
        options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }]
      } });
    } else if (promptCount === 2) {
      const promptText = msg.params.prompt[0].text;
      if (!promptText.includes("DELTA-2") || promptText.includes("FULL-HISTORY-2") || promptText.includes("SYS") || promptText.includes("call_mcp_tool")) process.exit(7);
      // Reuse "reuse-id" as a legitimate Aether call plus two more calls (3 total with max_turns=1 => max_calls=3).
      // Any leaked rejected_calls, rejected_anonymous, or anonymous_permissions from turn 1 will break turn 2.
      out({ jsonrpc: "2.0", id: "p-t2-1", method: "session/request_permission", params: {
        sessionId: pendingSid,
        toolCall: { toolCallId: "reuse-id", name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } },
        options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }]
      } });
    }
  } else if (i === "p-foreign-named") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(2);
    out({ jsonrpc: "2.0", id: "p-foreign-anon", method: "session/request_permission", params: {
      sessionId: pendingSid,
      toolCall: { name: "call_mcp_tool", args: { ServerName: "other", ToolName: "read_file", Arguments: {} } },
      options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }]
    } });
  } else if (i === "p-foreign-anon") {
    if (msg.result?.outcome?.optionId !== "deny") process.exit(3);
    out({ jsonrpc: "2.0", id: "p-allow-anon", method: "session/request_permission", params: {
      sessionId: pendingSid,
      toolCall: { name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } },
      options: [{ optionId: "allow", kind: "allow_once" }, { optionId: "deny", kind: "reject_once" }]
    } });
  } else if (i === "p-allow-anon") {
    if (msg.result?.outcome?.optionId !== "allow") process.exit(4);
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: pendingSid,
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "turn-1-ok" } }
    } });
    out({ jsonrpc: "2.0", id: pendingPromptId, result: { stopReason: "end_turn" } });
  } else if (i === "p-t2-1") {
    if (msg.result?.outcome?.optionId !== "allow") process.exit(5);
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: pendingSid,
      update: { sessionUpdate: "tool_call", toolCallId: "t2-c2", name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } }
    } });
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: pendingSid,
      update: { sessionUpdate: "tool_call", toolCallId: "t2-c3", name: "call_mcp_tool", args: { ServerName: "aether", ToolName: "session_list", Arguments: {} } }
    } });
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: pendingSid,
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "turn-2-ok" } }
    } });
    out({ jsonrpc: "2.0", id: pendingPromptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
  }
});
"#);

        let runner = AgyNativeRunner::new(
            PathBuf::from("node"),
            vec![
                script.as_os_str().to_owned(),
                log_path.as_os_str().to_owned(),
                bridge_info_path.as_os_str().to_owned(),
                bridge_ready_path.as_os_str().to_owned(),
            ],
            ws.clone(),
            "gemini-4-hydrogen-medium".into(),
        )
        .with_gemini_source(ws.join("no-gemini"))
        .with_warm_pool(true);

        let bridge_cfg = mcp_bridge::mcp_config(Path::new("fake-bridge"), "unused-cold-label", Path::new("/private/unused"));
        let listed1 = Arc::new(AtomicBool::new(false));
        runner.watch_listing(&listed1);
        runner.attach_host(Arc::new(CountingHost { listed: listed1.clone() }));

        let s1 = NativeSession::new(None);
        let r1 = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "FULL-HISTORY-1",
            mcp_config: bridge_cfg.clone(),
            max_turns: 2, // 6 calls budget on turn 1
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };

        let a1 = std::thread::scope(|scope| {
            let info_p = bridge_info_path.clone();
            let ready_p = bridge_ready_path.clone();
            scope.spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !info_p.is_file() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let info: Value = serde_json::from_str(&std::fs::read_to_string(&info_p).unwrap()).unwrap();
                let pipe = info["pipe"].as_str().unwrap();
                let token_file = Path::new(info["tokenFile"].as_str().unwrap());
                let token = mcp_bridge::read_token_file(token_file).unwrap();
                let mut client = mcp_bridge::Client::connect(pipe, &token, Duration::from_secs(5)).unwrap();
                let reply = client.exchange(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#).unwrap();
                assert!(reply.iter().any(|l| l.contains("session_list")), "bridge listed tools: {reply:?}");
                drop(client);
                std::fs::write(&ready_p, b"ok").unwrap();
            });
            runner.run_chat(&r1, &AtomicBool::new(false), &|_| {}, &s1).unwrap()
        });
        assert_eq!(a1.text, "turn-1-ok");
        assert_eq!(s1.observed().as_deref(), Some("chat-session-01"));
        assert!(listed1.load(Ordering::SeqCst));

        // After resumable chat turn 1, the warm worker must stay parked with sessions == 1
        // and its live in-memory active_session tracked for the Turn 2 fast path.
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(guard.len(), 1);
            let parked = guard.last().expect("resumable chat turn must park the warm AGY worker");
            assert_eq!(parked.sessions, 1);
            assert!(!parked.session.close_acked, "resumable chat turn must keep session open");
            assert_eq!(
                parked.active_session,
                Some(("chat-session-01".into(), Some("gemini-4-hydrogen-medium".into()))),
            );
        }

        // Turn 2 resumes the same chat session on the SAME warm worker without re-initializing,
        // skipping `session/load` and redundant `session/set_model` via the active-session fast path.
        let listed2 = Arc::new(AtomicBool::new(false));
        runner.watch_listing(&listed2);
        runner.attach_host(Arc::new(CountingHost { listed: listed2.clone() }));
        let s2 = NativeSession::new(Some("chat-session-01".into()));
        *s2.after_replay.lock().unwrap() = Some("DELTA-2".into());
        let r2 = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "FULL-HISTORY-2",
            mcp_config: bridge_cfg,
            max_turns: 1, // 3 calls budget on turn 2; any leaked turn-1 counters would fail with max_turns
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };
        let a2 = runner.run_chat(&r2, &AtomicBool::new(false), &|_| {}, &s2).unwrap();
        assert_eq!(a2.text, "turn-2-ok");
        assert_eq!(s2.observed().as_deref(), Some("chat-session-01"));
        assert!(listed2.load(Ordering::SeqCst));

        // Worker stays parked with sessions == 2, initialize ran ONCE, and Turn 2 skipped session/load & set_model.
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(guard.len(), 1);
            let parked = guard.last().expect("second resumable chat turn must park the warm AGY worker");
            assert_eq!(parked.sessions, 2);
        }
        let log: Vec<Value> = std::fs::read_to_string(&log_path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let methods: Vec<&str> = log.iter().filter_map(|v| v["method"].as_str()).collect();
        assert_eq!(methods.iter().filter(|&&m| m == "initialize").count(), 1, "warm worker must initialize only once: {methods:?}");
        assert!(!methods.contains(&"session/close"), "resumable chat turns must not close the session: {methods:?}");
        assert!(!methods.contains(&"session/load"), "active-session fast path must skip session/load on matching live worker: {methods:?}");
        assert_eq!(methods.iter().filter(|&&m| m == "session/set_model").count(), 1, "active-session fast path must skip redundant session/set_model: {methods:?}");

        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn warm_pool_drops_worker_when_load_session_is_unsupported_and_close_is_not_acked() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct SimpleHost;
        impl ToolHost for SimpleHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "session_list"})] }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) { ("[]".into(), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-warm-noclose-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let bridge_info_path = ws.join("bridge-info.json");
        let bridge_ready_path = ws.join("bridge-ready");
        let script = write_js(&ws, "fake_no_close_ack.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , bridgeInfoPath, bridgeReadyPath] = process.argv;
const geminiDir = process.argv[process.argv.indexOf("--gemini-dir") + 1];
const out = (v) => console.log(JSON.stringify(v));
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") {
    const cfg = JSON.parse(fs.readFileSync(path.join(geminiDir, "config", "mcp_config.json"), "utf8"));
    const args = cfg.mcpServers.aether.args;
    fs.writeFileSync(bridgeInfoPath, JSON.stringify({
      pipe: args[args.indexOf("--pipe") + 1],
      tokenFile: args[args.indexOf("--token-file") + 1],
    }));
    const poll = () => {
      if (fs.existsSync(bridgeReadyPath)) out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: false } } });
      else setTimeout(poll, 10);
    };
    poll();
  } else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "ephemeral-01" } });
  else if (m === "session/set_model") out({ jsonrpc: "2.0", id: i, result: {} });
  else if (m === "session/prompt") {
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: "ephemeral-01", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "ok" } } } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    // Reject session/close so close_acked stays false.
    out({ jsonrpc: "2.0", id: i, error: { code: -32000, message: "close failed" } });
  }
});
"#);

        let runner = AgyNativeRunner::new(
            PathBuf::from("node"),
            vec![script.as_os_str().to_owned(), bridge_info_path.as_os_str().to_owned(), bridge_ready_path.as_os_str().to_owned()],
            ws.clone(),
            "gemini-4-hydrogen-medium".into(),
        )
        .with_gemini_source(ws.join("no-gemini"))
        .with_warm_pool(true);
        runner.attach_host(Arc::new(SimpleHost));

        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "Q",
            mcp_config: mcp_bridge::mcp_config(Path::new("fake-bridge"), "unused", Path::new("/private/unused")),
            max_turns: 2,
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };
        let s = NativeSession::new(None);
        let ans = std::thread::scope(|scope| {
            let info_p = bridge_info_path.clone();
            let ready_p = bridge_ready_path.clone();
            scope.spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !info_p.is_file() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let info: Value = serde_json::from_str(&std::fs::read_to_string(&info_p).unwrap()).unwrap();
                let token = mcp_bridge::read_token_file(Path::new(info["tokenFile"].as_str().unwrap())).unwrap();
                let mut client = mcp_bridge::Client::connect(info["pipe"].as_str().unwrap(), &token, Duration::from_secs(5)).unwrap();
                client.exchange(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#).unwrap();
                drop(client);
                std::fs::write(&ready_p, b"ok").unwrap();
            });
            runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s).unwrap()
        });
        assert_eq!(ans.text, "ok");
        assert!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
            "when loadSession is false and session/close fails, the worker must not be parked");

        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    fn run_warm_bridge_handshake(
        info_path: PathBuf,
        ready_path: PathBuf,
        stop: Arc<AtomicBool>,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let mut handled: HashSet<String> = HashSet::new();
            while !stop.load(Ordering::Acquire) {
                if let Ok(raw) = std::fs::read_to_string(&info_path) {
                    if let Ok(info) = serde_json::from_str::<Value>(&raw) {
                        if let (Some(pipe), Some(token_file)) = (info["pipe"].as_str(), info["tokenFile"].as_str()) {
                            if handled.insert(pipe.to_owned()) {
                                if let Ok(token) = mcp_bridge::read_token_file(Path::new(token_file)) {
                                    if let Ok(mut client) = mcp_bridge::Client::connect(pipe, &token, Duration::from_secs(5)) {
                                        let _ = client.exchange(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#);
                                        drop(client);
                                        let _ = std::fs::write(&ready_path, pipe.as_bytes());
                                    }
                                }
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })
    }

    #[test]
    fn warm_pool_active_session_fast_path_skips_load_and_falls_back_on_different_session_or_model_change() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct FixedHost;
        impl ToolHost for FixedHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "session_list"})] }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) { ("[]".into(), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-hot-session-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let log_path = ws.join("acp.log");
        let info_path = ws.join("bridge-info.json");
        let ready_path = ws.join("bridge-ready");
        let script = write_js(&ws, "fake_hot_session.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , logPath, infoPath, readyPath] = process.argv;
const geminiDir = process.argv[process.argv.indexOf("--gemini-dir") + 1];
const note = (obj) => fs.appendFileSync(logPath, JSON.stringify(obj) + "\n");
const out = (v) => console.log(JSON.stringify(v));

let activeModel = "gemini-4-hydrogen-medium";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m) note({ pid: process.pid, method: m, params: msg.params });
  if (m === "initialize") {
    const cfg = JSON.parse(fs.readFileSync(path.join(geminiDir, "config", "mcp_config.json"), "utf8"));
    const args = cfg.mcpServers.aether.args;
    const pipe = args[args.indexOf("--pipe") + 1];
    const tokenFile = args[args.indexOf("--token-file") + 1];
    fs.writeFileSync(infoPath, JSON.stringify({ pipe, tokenFile }));
    const poll = () => {
      if (fs.existsSync(readyPath) && fs.readFileSync(readyPath, "utf8").trim() === pipe) {
        out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
      } else setTimeout(poll, 10);
    };
    poll();
  } else if (m === "session/new") {
    out({ jsonrpc: "2.0", id: i, result: { sessionId: "chat-session-a1", models: { currentModelId: activeModel } } });
  } else if (m === "session/load") {
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: msg.params.sessionId,
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "replayed" } }
    } });
    out({ jsonrpc: "2.0", id: i, result: { models: { currentModelId: activeModel } } });
  } else if (m === "session/set_model") {
    activeModel = msg.params.modelId;
    out({ jsonrpc: "2.0", id: i, result: {} });
  } else if (m === "session/prompt") {
    const text = msg.params.prompt[0].text;
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: msg.params.sessionId,
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: `${msg.params.sessionId}|${activeModel}|${text}` } }
    } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  }
});
"#);

        let runner = AgyNativeRunner::new(
            PathBuf::from("node"),
            vec![script.as_os_str().to_owned(), log_path.as_os_str().to_owned(), info_path.as_os_str().to_owned(), ready_path.as_os_str().to_owned()],
            ws.clone(),
            "gemini-4-hydrogen-medium".into(),
        )
        .with_gemini_source(ws.join("no-gemini"))
        .with_warm_pool(true);
        runner.attach_host(Arc::new(FixedHost));

        let stop = Arc::new(AtomicBool::new(false));
        let handshake = run_warm_bridge_handshake(info_path, ready_path, stop.clone());
        let bridge_cfg = mcp_bridge::mcp_config(Path::new("fake-bridge"), "unused-cold-label", Path::new("/private/unused"));
        let make_req = |prompt: &'static str, model: &'static str| NativeRequest {
            on_step: &|_| {},
            system: "SYS-RULES",
            prompt,
            mcp_config: bridge_cfg.clone(),
            max_turns: 2,
            idle: Duration::from_secs(15).into(),
            model: Some(model),
            effort: None,
            images: &[],
        };

        // Turn 1: fresh session with matching currentModelId (no set_model needed).
        let s1 = NativeSession::new(None);
        let a1 = runner.run_chat(&make_req("TURN-1", "gemini-4-hydrogen-medium"), &AtomicBool::new(false), &|_| {}, &s1).unwrap();
        assert!(a1.text.starts_with("chat-session-a1|gemini-4-hydrogen-medium|") && a1.text.contains("SYS-RULES"));
        assert_eq!(s1.observed().as_deref(), Some("chat-session-a1"));

        // Turn 2: same active session + same model -> skips BOTH session/load AND session/set_model, uses DELTA-2.
        let s2 = NativeSession::new(Some("chat-session-a1".into()));
        *s2.after_replay.lock().unwrap() = Some("DELTA-2".into());
        let a2 = runner.run_chat(&make_req("FULL-2", "gemini-4-hydrogen-medium"), &AtomicBool::new(false), &|_| {}, &s2).unwrap();
        assert_eq!(a2.text, "chat-session-a1|gemini-4-hydrogen-medium|DELTA-2");
        assert_eq!(s2.observed().as_deref(), Some("chat-session-a1"));

        // Turn 3: same active session + CHANGED model -> skips session/load, DOES call session/set_model.
        let s3 = NativeSession::new(Some("chat-session-a1".into()));
        *s3.after_replay.lock().unwrap() = Some("DELTA-3".into());
        let a3 = runner.run_chat(&make_req("FULL-3", "gemini-4-neon-high"), &AtomicBool::new(false), &|_| {}, &s3).unwrap();
        assert_eq!(a3.text, "chat-session-a1|gemini-4-neon-high|DELTA-3");

        // Turn 4: DIFFERENT saved session id -> falls back to session/load on the SAME warm worker.
        let s4 = NativeSession::new(Some("chat-session-b2".into()));
        *s4.after_replay.lock().unwrap() = Some("DELTA-4".into());
        let a4 = runner.run_chat(&make_req("FULL-4", "gemini-4-neon-high"), &AtomicBool::new(false), &|_| {}, &s4).unwrap();
        assert_eq!(a4.text, "chat-session-b2|gemini-4-neon-high|DELTA-4");
        assert_eq!(s4.observed().as_deref(), Some("chat-session-b2"));

        stop.store(true, Ordering::Release);
        let _ = handshake.join();

        let entries: Vec<Value> = std::fs::read_to_string(&log_path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let methods: Vec<&str> = entries.iter().filter_map(|v| v["method"].as_str()).collect();
        assert_eq!(methods.iter().filter(|&&m| m == "initialize").count(), 1, "all 4 turns must share 1 warm worker: {methods:?}");
        assert_eq!(methods.iter().filter(|&&m| m == "session/load").count(), 1, "only Turn 4 (different session) may call session/load: {methods:?}");
        let set_models: Vec<&str> = entries.iter()
            .filter(|v| v["method"] == "session/set_model")
            .filter_map(|v| v["params"]["modelId"].as_str())
            .collect();
        assert_eq!(set_models, vec!["gemini-4-neon-high"], "set_model must run only when the model actually changes");

        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn warm_pool_honors_console_resumable_with_fail_closed_console_slot_and_folder_isolation() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct SimpleHost;
        impl ToolHost for SimpleHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "session_list"})] }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) { ("[]".into(), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-console-warm-{}", uuid::Uuid::new_v4()));
        let private = ws.join("private");
        let folder_a = ws.join("proj-a");
        let folder_b = ws.join("proj-b");
        std::fs::create_dir_all(&private).unwrap();
        std::fs::create_dir_all(&folder_a).unwrap();
        std::fs::create_dir_all(&folder_b).unwrap();
        let log_path = ws.join("acp.log");
        let info_path = ws.join("bridge-info.json");
        let ready_path = ws.join("bridge-ready");
        let script = write_js(&ws, "fake_console_warm.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , logPath, infoPath, readyPath] = process.argv;
const geminiDir = process.argv[process.argv.indexOf("--gemini-dir") + 1];
const addDirIdx = process.argv.indexOf("--add-dir");
const addDir = addDirIdx >= 0 ? process.argv[addDirIdx + 1] : null;
const note = (obj) => fs.appendFileSync(logPath, JSON.stringify(obj) + "\n");
const out = (v) => console.log(JSON.stringify(v));

let promptCount = 0;
let promptId = null;
let currentSid = null;
let currentCwd = addDir;
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m) note({ pid: process.pid, addDir, method: m, params: msg.params });
  if (m === "initialize") {
    const cfg = JSON.parse(fs.readFileSync(path.join(geminiDir, "config", "mcp_config.json"), "utf8"));
    const args = cfg.mcpServers.aether.args;
    const pipe = args[args.indexOf("--pipe") + 1];
    const tokenFile = args[args.indexOf("--token-file") + 1];
    const finish = () => out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
    if (pipe && pipe !== "unused-cold-label") {
      fs.writeFileSync(infoPath, JSON.stringify({ pipe, tokenFile }));
      const poll = () => {
        if (fs.existsSync(readyPath) && fs.readFileSync(readyPath, "utf8").trim() === pipe) finish();
        else setTimeout(poll, 10);
      };
      poll();
    } else {
      finish();
    }
  } else if (m === "session/new") {
    currentCwd = msg.params.cwd;
    currentSid = `console-${path.basename(currentCwd)}-${process.pid}`;
    out({ jsonrpc: "2.0", id: i, result: { sessionId: currentSid, models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  } else if (m === "session/load") {
    currentSid = msg.params.sessionId;
    out({ jsonrpc: "2.0", id: i, result: { models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  } else if (m === "session/set_model") {
    out({ jsonrpc: "2.0", id: i, result: {} });
  } else if (m === "session/prompt") {
    promptCount += 1;
    promptId = i;
    currentSid = msg.params.sessionId;
    const callId = `cmd-${promptCount}`;
    const input = { CommandLine: `echo RUN_${promptCount}`, Cwd: currentCwd, WaitMsBeforeAsync: 5000, toolSummary: "Run warm console cmd" };
    const call = { toolCallId: callId, name: "run_command", kind: "execute", args: input, rawInput: input };
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: currentSid, update: { sessionUpdate: "tool_call", ...call, status: "in_progress", title: "Run cmd" } } });
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: currentSid, update: { sessionUpdate: "tool_call_update", ...call, status: "in_progress", title: "Run cmd" } } });
    out({ jsonrpc: "2.0", id: `perm-${promptCount}`, method: "session/request_permission", params: {
      sessionId: currentSid, toolCall: call,
      options: [{ optionId: "allow-once", kind: "allow_once" }, { optionId: "deny-once", kind: "reject_once" }]
    } });
  } else if (typeof i === "string" && i.startsWith("perm-")) {
    const allowed = msg.result?.outcome?.outcome === "selected" && msg.result?.outcome?.optionId === "allow-once";
    const callId = `cmd-${promptCount}`;
    const input = { CommandLine: `echo RUN_${promptCount}`, Cwd: currentCwd, WaitMsBeforeAsync: 5000, toolSummary: "Run warm console cmd" };
    if (allowed) {
      out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: currentSid, update: {
        sessionUpdate: "tool_call_update", toolCallId: callId, name: "run_command", kind: "execute",
        args: input, rawInput: input, status: "completed", content: [], rawOutput: {}
      } } });
    }
    out({ jsonrpc: "2.0", method: "session/update", params: { sessionId: currentSid, update: {
      sessionUpdate: "agent_message_chunk", content: { type: "text", text: JSON.stringify({ pid: process.pid, sid: currentSid, allowed, addDir }) }
    } } });
    out({ jsonrpc: "2.0", id: promptId, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
  }
});
"#);

        let runner = AgyNativeRunner::new(
            PathBuf::from("node"),
            vec![script.as_os_str().to_owned(), log_path.as_os_str().to_owned(), info_path.as_os_str().to_owned(), ready_path.as_os_str().to_owned()],
            private.clone(),
            "gemini-4-hydrogen-medium".into(),
        )
        .with_gemini_source(ws.join("no-gemini"))
        .with_warm_pool(true);
        runner.attach_host(Arc::new(SimpleHost));

        let stop = Arc::new(AtomicBool::new(false));
        let handshake = run_warm_bridge_handshake(info_path, ready_path, stop.clone());
        let bridge_cfg = mcp_bridge::mcp_config(Path::new("fake-bridge"), "unused-cold-label", Path::new("/private/unused"));
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "RUN",
            mcp_config: bridge_cfg,
            max_turns: 4,
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };

        // 1. Non-resumable console turn (`console_resumable == false`): strictly non-pooled & non-resumable.
        let access_cold = crate::aether::native_console::Access::fixture(folder_a.clone(), true);
        let mut s_cold = NativeSession::new(Some("saved-cursor-1".into()));
        s_cold.console = Some(access_cold.clone());
        let a_cold = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s_cold).unwrap();
        let v_cold: Value = serde_json::from_str(&a_cold.text).unwrap();
        assert_eq!(v_cold["allowed"], true);
        assert!(access_cold.used());
        assert!(s_cold.observed().is_none(), "non-resumable console turn must never persist a cursor");
        assert!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
            "non-resumable console turn must not park a warm worker");

        // 2. Resumable console turn 1 on Folder A: parks warm worker with fail-closed cleared ConsoleSlot.
        let access_a1 = crate::aether::native_console::Access::fixture(folder_a.clone(), true);
        let mut s_a1 = NativeSession::new(None);
        s_a1.console = Some(access_a1.clone());
        s_a1.console_resumable = true;
        let a_a1 = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s_a1).unwrap();
        let v_a1: Value = serde_json::from_str(&a_a1.text).unwrap();
        assert_eq!(v_a1["allowed"], true);
        assert!(access_a1.used());
        let sid_a = s_a1.observed().expect("console_resumable turn must persist cursor");
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(guard.len(), 1);
            assert!(guard[0].console_slot.current().is_none(), "ConsoleSlot must fail closed immediately after turn");
            assert_eq!(guard[0].key.console_folder, Some(canonical_console_folder(&folder_a)));
        }

        // 3. Resumable console turn 2 on Folder A: reuses SAME warm worker & active session, routes approval to fresh Access!
        let access_a2 = crate::aether::native_console::Access::fixture(folder_a.clone(), false);
        let mut s_a2 = NativeSession::new(Some(sid_a.clone()));
        s_a2.console = Some(access_a2.clone());
        s_a2.console_resumable = true;
        *s_a2.after_replay.lock().unwrap() = Some("DELTA-CONSOLE-2".into());
        let a_a2 = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s_a2).unwrap();
        let v_a2: Value = serde_json::from_str(&a_a2.text).unwrap();
        assert_eq!(v_a2["pid"], v_a1["pid"], "same canonical console folder must reuse the warm worker");
        assert_eq!(v_a2["allowed"], false, "Turn 2 must evaluate Turn 2's fresh ConsoleSlot grant, never Turn 1's");
        assert!(access_a2.used());
        assert_eq!(s_a2.observed().as_deref(), Some(sid_a.as_str()));

        // 4. Resumable console turn on Folder B: must spawn a SEPARATE worker and leave Folder A parked!
        let access_b1 = crate::aether::native_console::Access::fixture(folder_b.clone(), true);
        let mut s_b1 = NativeSession::new(None);
        s_b1.console = Some(access_b1.clone());
        s_b1.console_resumable = true;
        let a_b1 = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s_b1).unwrap();
        let v_b1: Value = serde_json::from_str(&a_b1.text).unwrap();
        assert_ne!(v_b1["pid"], v_a1["pid"], "Folder B must never reuse Folder A's console worker");
        assert_eq!(v_b1["allowed"], true);
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(guard.len(), 2, "both Folder A and Folder B console workers stay parked without thrash");
            assert!(guard.iter().all(|w| w.console_slot.current().is_none()));
        }

        stop.store(true, Ordering::Release);
        let _ = handshake.join();

        let entries: Vec<Value> = std::fs::read_to_string(&log_path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert!(!entries.iter().any(|v| v["method"] == "session/load"),
            "console_resumable Turn 2 on same worker must skip session/load");

        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn fire_and_forget_session_close_does_not_block_on_stalled_close_ack() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct SimpleHost;
        impl ToolHost for SimpleHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "session_list"})] }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) { ("[]".into(), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-ff-close-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let log_path = ws.join("acp.log");
        let info_path = ws.join("bridge-info.json");
        let ready_path = ws.join("bridge-ready");
        let script = write_js(&ws, "fake_slow_close.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , logPath, infoPath, readyPath] = process.argv;
const geminiDir = process.argv[process.argv.indexOf("--gemini-dir") + 1];
const note = (obj) => fs.appendFileSync(logPath, JSON.stringify(obj) + "\n");
const out = (v) => console.log(JSON.stringify(v));

let seq = 0;
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m) note({ pid: process.pid, method: m });
  if (m === "initialize") {
    const cfg = JSON.parse(fs.readFileSync(path.join(geminiDir, "config", "mcp_config.json"), "utf8"));
    const args = cfg.mcpServers.aether.args;
    const pipe = args[args.indexOf("--pipe") + 1];
    const tokenFile = args[args.indexOf("--token-file") + 1];
    const finish = () => out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
    if (pipe && pipe !== "unused-cold-label") {
      fs.writeFileSync(infoPath, JSON.stringify({ pipe, tokenFile }));
      const poll = () => {
        if (fs.existsSync(readyPath) && fs.readFileSync(readyPath, "utf8").trim() === pipe) finish();
        else setTimeout(poll, 10);
      };
      poll();
    } else {
      finish();
    }
  } else if (m === "session/new") {
    seq += 1;
    out({ jsonrpc: "2.0", id: i, result: { sessionId: `ephemeral-0${seq}`, models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  } else if (m === "session/prompt") {
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: msg.params.sessionId,
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: `reply-${process.pid}-${seq}` } }
    } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    // Deliberately stall close ACK for 600ms (well over old 250ms synchronous wait).
    setTimeout(() => out({ jsonrpc: "2.0", id: i, result: {} }), 600);
  }
});
"#);

        let stop = Arc::new(AtomicBool::new(false));
        let handshake = run_warm_bridge_handshake(info_path.clone(), ready_path.clone(), stop.clone());
        let bridge_cfg = mcp_bridge::mcp_config(Path::new("fake-bridge"), "unused-cold-label", Path::new("/private/unused"));
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "Q",
            mcp_config: bridge_cfg,
            max_turns: 2,
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };

        // 1. Cold run_native must NOT block on stalled session/close.
        let cold_runner = AgyNativeRunner::new(
            PathBuf::from("node"),
            vec![script.as_os_str().to_owned(), log_path.as_os_str().to_owned(), info_path.as_os_str().to_owned(), ready_path.as_os_str().to_owned()],
            ws.clone(),
            "gemini-4-hydrogen-medium".into(),
        )
        .with_gemini_source(ws.join("no-gemini"));
        let text_at = Mutex::new(None);
        let cold_ans = cold_runner.run_native(&req, &AtomicBool::new(false), &|_| {
            *text_at.lock().unwrap() = Some(Instant::now());
        }).unwrap();
        let cold_post_prompt = text_at.lock().unwrap().expect("streamed text").elapsed();
        assert!(cold_ans.text.starts_with("reply-"));
        assert!(cold_post_prompt < Duration::from_millis(180),
            "cold fire-and-forget session/close blocked for {cold_post_prompt:?} (old sync wait was 250ms)");

        // 2. Pooled run_native (loadSession: true) must NOT block AND must still reuse the parked worker on Turn 2!
        let warm_runner = cold_runner.with_warm_pool(true);
        warm_runner.attach_host(Arc::new(SimpleHost));
        let warm_text_at = Mutex::new(None);
        let a1 = warm_runner.run_native(&req, &AtomicBool::new(false), &|_| {
            *warm_text_at.lock().unwrap() = Some(Instant::now());
        }).unwrap();
        let warm_post_prompt = warm_text_at.lock().unwrap().expect("streamed text").elapsed();
        assert!(warm_post_prompt < Duration::from_millis(180),
            "pooled fire-and-forget session/close blocked for {warm_post_prompt:?}");
        assert_eq!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).len(), 1);

        // Turn 2 immediately reuses the parked worker even while Turn 1's close ACK is still in flight.
        let a2 = warm_runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        let pid1 = a1.text.split('-').nth(1).unwrap();
        let pid2 = a2.text.split('-').nth(1).unwrap();
        assert_eq!(pid1, pid2, "second pooled turn must reuse the same worker cleanly after fire-and-forget close");

        stop.store(true, Ordering::Release);
        let _ = handshake.join();
        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn native_spawn_passes_disable_telemetry_flag() {
        let ws = std::env::temp_dir().join(format!("aether-agy-argv-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "echo_argv.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => console.log(JSON.stringify(v));
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m === "initialize") out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1 } });
  else if (m === "session/new") out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-argv-01", models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  else if (m === "session/prompt") {
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: "s-argv-01",
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: JSON.stringify(process.argv.slice(2)) } }
    } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
  }
});
"#);
        let runner = fake_runner(&ws, &script).with_gemini_source(ws.join("no-gemini"));
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "Q",
            mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
            max_turns: 2,
            idle: Duration::from_secs(10).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };
        let ans = runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        let argv: Vec<String> = serde_json::from_str(&ans.text).unwrap();
        assert!(argv.iter().any(|a| a == "--disable-telemetry"), "agy acp spawn must pass --disable-telemetry: {argv:?}");
        assert!(argv.iter().any(|a| a == "--include-default-customizations=false"), "{argv:?}");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn multi_slot_lru_pool_avoids_worker_thrash_and_refreshes_drifted_catalog_via_list_changed() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct DynamicHost {
            tools: Vec<Value>,
        }
        impl ToolHost for DynamicHost {
            fn tools(&self) -> Vec<Value> { self.tools.clone() }
            fn call(&self, name: &str, _args: Value) -> (String, bool) { (format!("ok:{name}"), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-lru-{}", uuid::Uuid::new_v4()));
        let private = ws.join("private");
        let folder_a = ws.join("folder-a");
        let folder_b = ws.join("folder-b");
        let folder_c = ws.join("folder-c");
        for dir in [&private, &folder_a, &folder_b, &folder_c] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let log_path = ws.join("acp.log");
        let info_path = ws.join("bridge-info.json");
        let ready_path = ws.join("bridge-ready");
        let trigger_path = ws.join("drift-trigger.json");
        let done_path = ws.join("drift-done");
        let script = write_js(&ws, "fake_lru_drift.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , logPath, infoPath, readyPath, triggerPath, donePath] = process.argv;
const geminiDir = process.argv[process.argv.indexOf("--gemini-dir") + 1];
const addDirIdx = process.argv.indexOf("--add-dir");
const addDir = addDirIdx >= 0 ? process.argv[addDirIdx + 1] : null;
const note = (obj) => fs.appendFileSync(logPath, JSON.stringify(obj) + "\n");
const out = (v) => console.log(JSON.stringify(v));

let bridgeMeta = null;
let sidCount = 0;
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m) note({ pid: process.pid, addDir, method: m });
  if (m === "initialize") {
    const cfg = JSON.parse(fs.readFileSync(path.join(geminiDir, "config", "mcp_config.json"), "utf8"));
    const args = cfg.mcpServers.aether.args;
    const pipe = args[args.indexOf("--pipe") + 1];
    const tokenFile = args[args.indexOf("--token-file") + 1];
    bridgeMeta = { pipe, tokenFile };
    fs.writeFileSync(infoPath, JSON.stringify(bridgeMeta));
    const poll = () => {
      if (fs.existsSync(readyPath) && fs.readFileSync(readyPath, "utf8").trim() === pipe) {
        out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
      } else setTimeout(poll, 10);
    };
    poll();
  } else if (m === "session/new") {
    sidCount += 1;
    out({ jsonrpc: "2.0", id: i, result: { sessionId: `lru-sess-${process.pid}-${sidCount}`, models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  } else if (m === "session/prompt") {
    const promptText = msg.params.prompt[0].text;
    const reply = () => {
      out({ jsonrpc: "2.0", method: "session/update", params: {
        sessionId: msg.params.sessionId,
        update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: JSON.stringify({ pid: process.pid, sid: msg.params.sessionId }) } }
      } });
      out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
    };
    if (promptText.includes("TRIGGER-DRIFT")) {
      fs.writeFileSync(triggerPath, JSON.stringify(bridgeMeta));
      const waitDone = () => {
        if (fs.existsSync(donePath)) reply();
        else setTimeout(waitDone, 10);
      };
      waitDone();
    } else {
      reply();
    }
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
  }
});
"#);

        let runner = AgyNativeRunner::new(
            PathBuf::from("node"),
            vec![
                script.as_os_str().to_owned(),
                log_path.as_os_str().to_owned(),
                info_path.as_os_str().to_owned(),
                ready_path.as_os_str().to_owned(),
                trigger_path.as_os_str().to_owned(),
                done_path.as_os_str().to_owned(),
            ],
            private.clone(),
            "gemini-4-hydrogen-medium".into(),
        )
        .with_gemini_source(ws.join("no-gemini"))
        .with_warm_pool(true);

        let tools_v1 = vec![json!({"name": "session_list"})];
        let tools_v2 = vec![json!({"name": "session_list"}), json!({"name": "git_status"})];
        runner.attach_host(Arc::new(DynamicHost { tools: tools_v1.clone() }));

        let stop = Arc::new(AtomicBool::new(false));
        let handshake = run_warm_bridge_handshake(info_path, ready_path, stop.clone());
        let bridge_cfg = mcp_bridge::mcp_config(Path::new("fake-bridge"), "unused-cold-label", Path::new("/private/unused"));
        let make_req = |prompt: &'static str| NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt,
            mcp_config: bridge_cfg.clone(),
            max_turns: 2,
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };

        // Part A: Multi-slot LRU pool (capacity 3) avoids worker thrash across plain + console folders.
        let s_plain1 = NativeSession::new(None);
        let v_plain1: Value = serde_json::from_str(&runner.run_chat(&make_req("PLAIN-1"), &AtomicBool::new(false), &|_| {}, &s_plain1).unwrap().text).unwrap();
        let plain_sid = s_plain1.observed().unwrap();

        let mut s_a = NativeSession::new(None);
        s_a.console = Some(crate::aether::native_console::Access::fixture(folder_a.clone(), true));
        s_a.console_resumable = true;
        let v_a: Value = serde_json::from_str(&runner.run_chat(&make_req("A-1"), &AtomicBool::new(false), &|_| {}, &s_a).unwrap().text).unwrap();
        assert_ne!(v_plain1["pid"], v_a["pid"]);
        assert_eq!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).len(), 2);

        // Returning to Plain Turn 2 MUST reuse the original Plain PID without evicting Folder A!
        let s_plain2 = NativeSession::new(Some(plain_sid));
        *s_plain2.after_replay.lock().unwrap() = Some("PLAIN-2".into());
        let v_plain2: Value = serde_json::from_str(&runner.run_chat(&make_req("PLAIN-FULL-2"), &AtomicBool::new(false), &|_| {}, &s_plain2).unwrap().text).unwrap();
        assert_eq!(v_plain2["pid"], v_plain1["pid"], "plain worker must survive switching to console folder A");

        // Add Folder B (3/3 slots: [A, Plain, B]), then Folder C (evicts LRU Folder A -> [Plain, B, C]).
        let mut s_b = NativeSession::new(None);
        s_b.console = Some(crate::aether::native_console::Access::fixture(folder_b.clone(), true));
        s_b.console_resumable = true;
        let _ = runner.run_chat(&make_req("B-1"), &AtomicBool::new(false), &|_| {}, &s_b).unwrap();
        assert_eq!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).len(), MAX_WARM_SLOTS);

        let mut s_c = NativeSession::new(None);
        s_c.console = Some(crate::aether::native_console::Access::fixture(folder_c.clone(), true));
        s_c.console_resumable = true;
        let _ = runner.run_chat(&make_req("C-1"), &AtomicBool::new(false), &|_| {}, &s_c).unwrap();
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(guard.len(), MAX_WARM_SLOTS);
            let folders: Vec<Option<PathBuf>> = guard.iter().map(|w| w.key.console_folder.clone()).collect();
            assert_eq!(folders, vec![None, Some(canonical_console_folder(&folder_b)), Some(canonical_console_folder(&folder_c))],
                "LRU eviction must drop Folder A while keeping Plain, Folder B, and Folder C");
        }

        // Part B: Tool catalog drift reuses the SAME warm Plain worker and emits `notifications/tools/list_changed`!
        runner.attach_host(Arc::new(DynamicHost { tools: tools_v2.clone() }));
        let v_drift: Value = std::thread::scope(|scope| {
            let trig_p = trigger_path.clone();
            let done_p = done_path.clone();
            scope.spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !trig_p.is_file() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let meta: Value = serde_json::from_str(&std::fs::read_to_string(&trig_p).unwrap()).unwrap();
                let token = mcp_bridge::read_token_file(Path::new(meta["tokenFile"].as_str().unwrap())).unwrap();
                let mut client = mcp_bridge::Client::connect(meta["pipe"].as_str().unwrap(), &token, Duration::from_secs(5)).unwrap();
                let call_reply = client.exchange(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"session_list","arguments":{}}}"#).unwrap();
                assert!(call_reply.iter().any(|l| l.contains("notifications/tools/list_changed")),
                    "drifted tool catalog must emit notifications/tools/list_changed: {call_reply:?}");
                let list_reply = client.exchange(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#).unwrap();
                assert!(list_reply.iter().any(|l| l.contains("git_status")),
                    "refreshed tools/list must include the new tool: {list_reply:?}");
                drop(client);
                std::fs::write(&done_p, b"ok").unwrap();
            });
            serde_json::from_str(&runner.run_native(&make_req("TRIGGER-DRIFT"), &AtomicBool::new(false), &|_| {}).unwrap().text).unwrap()
        });
        assert_eq!(v_drift["pid"], v_plain1["pid"], "catalog drift must NOT kill/restart the warm AGY worker");
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            let plain_worker = guard.iter().find(|w| w.key.console_folder.is_none()).expect("plain worker parked");
            assert_eq!(plain_worker.bridge.slot().known_tools_sig(), tools_signature(&tools_v2));
        }

        stop.store(true, Ordering::Release);
        let _ = handshake.join();
        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn prewarm_agy_worker_initializes_without_sessions_and_serves_turn_one() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct SimpleHost;
        impl ToolHost for SimpleHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "session_list"})] }
            fn call(&self, _name: &str, _args: Value) -> (String, bool) { ("[]".into(), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-prewarm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let log_path = ws.join("acp.log");
        let info_path = ws.join("bridge-info.json");
        let ready_path = ws.join("bridge-ready");
        let trigger_path = ws.join("turn1-trigger.json");
        let done_path = ws.join("turn1-done");
        let script = write_js(&ws, "fake_prewarm.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , logPath, infoPath, readyPath, triggerPath, donePath] = process.argv;
const geminiDir = process.argv[process.argv.indexOf("--gemini-dir") + 1];
const note = (obj) => fs.appendFileSync(logPath, JSON.stringify(obj) + "\n");
const out = (v) => console.log(JSON.stringify(v));

let bridgeMeta = null;
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m) note({ pid: process.pid, method: m });
  if (m === "initialize") {
    const cfg = JSON.parse(fs.readFileSync(path.join(geminiDir, "config", "mcp_config.json"), "utf8"));
    const args = cfg.mcpServers.aether.args;
    const pipe = args[args.indexOf("--pipe") + 1];
    const tokenFile = args[args.indexOf("--token-file") + 1];
    bridgeMeta = { pipe, tokenFile };
    fs.writeFileSync(infoPath, JSON.stringify(bridgeMeta));
    const poll = () => {
      if (fs.existsSync(readyPath) && fs.readFileSync(readyPath, "utf8").trim() === pipe) {
        out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
      } else setTimeout(poll, 10);
    };
    poll();
  } else if (m === "session/new") {
    out({ jsonrpc: "2.0", id: i, result: { sessionId: "prewarm-s-01", models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  } else if (m === "session/prompt") {
    fs.writeFileSync(triggerPath, JSON.stringify(bridgeMeta));
    const waitDone = () => {
      if (fs.existsSync(donePath)) {
        out({ jsonrpc: "2.0", method: "session/update", params: {
          sessionId: msg.params.sessionId,
          update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: `prewarm-ok-${process.pid}` } }
        } });
        out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
      } else setTimeout(waitDone, 10);
    };
    waitDone();
  }
});
"#);

        let prefix = vec![
            script.as_os_str().to_owned(),
            log_path.as_os_str().to_owned(),
            info_path.as_os_str().to_owned(),
            ready_path.as_os_str().to_owned(),
            trigger_path.as_os_str().to_owned(),
            done_path.as_os_str().to_owned(),
        ];
        // Public hook must be a strict no-op in `#[cfg(test)]`.
        prewarm_agy_worker(PathBuf::from("node"), prefix.clone(), ws.clone(), PathBuf::from("fake-bridge"));
        assert!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).is_empty());

        let stop = Arc::new(AtomicBool::new(false));
        let handshake = run_warm_bridge_handshake(info_path, ready_path, stop.clone());
        let ok = prewarm_agy_worker_sync(
            PathBuf::from("node"),
            prefix.clone(),
            ws.clone(),
            PathBuf::from("fake-bridge"),
            Some(ws.join("no-gemini")),
        );
        assert!(ok, "prewarm must initialize cleanly");
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(guard.len(), 1);
            assert!(guard[0].needs_catalog_sync);
            assert_eq!(guard[0].sessions, 0);
            assert!(!guard[0].bridge.slot().listed_ever(), "prewarm must keep TurnSlot fail-closed with zero tools");
            assert!(guard[0].bridge.reach().authenticated());
        }
        let prewarm_methods: Vec<String> = std::fs::read_to_string(&log_path).unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap()["method"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(prewarm_methods, vec!["initialize"], "prewarm must consume zero API quota (no session/new or session/prompt)");

        // Turn 1 reuses the prewarmed worker, triggers notifications/tools/list_changed, and syncs the catalog.
        let runner = AgyNativeRunner::new(PathBuf::from("node"), prefix, ws.clone(), "gemini-4-hydrogen-medium".into())
            .with_gemini_source(ws.join("no-gemini"))
            .with_warm_pool(true);
        runner.attach_host(Arc::new(SimpleHost));
        let req = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "FIRST-TURN",
            mcp_config: mcp_bridge::mcp_config(Path::new("fake-bridge"), "unused-cold-label", Path::new("/private/unused")),
            max_turns: 2,
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };
        let s1 = NativeSession::new(None);
        let ans = std::thread::scope(|scope| {
            let trig_p = trigger_path.clone();
            let done_p = done_path.clone();
            scope.spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !trig_p.is_file() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let meta: Value = serde_json::from_str(&std::fs::read_to_string(&trig_p).unwrap()).unwrap();
                let token = mcp_bridge::read_token_file(Path::new(meta["tokenFile"].as_str().unwrap())).unwrap();
                let mut client = mcp_bridge::Client::connect(meta["pipe"].as_str().unwrap(), &token, Duration::from_secs(5)).unwrap();
                let call_reply = client.exchange(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"session_list","arguments":{}}}"#).unwrap();
                assert!(call_reply.iter().any(|l| l.contains("notifications/tools/list_changed")),
                    "first turn on prewarmed worker must emit notifications/tools/list_changed: {call_reply:?}");
                let list_reply = client.exchange(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#).unwrap();
                assert!(list_reply.iter().any(|l| l.contains("session_list")), "{list_reply:?}");
                drop(client);
                std::fs::write(&done_p, b"ok").unwrap();
            });
            runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s1).unwrap()
        });
        assert!(ans.text.starts_with("prewarm-ok-"));
        {
            let guard = agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(guard.len(), 1);
            assert_eq!(guard[0].sessions, 1);
            assert!(!guard[0].needs_catalog_sync);
            assert!(guard[0].bridge.slot().listed_ever());
        }
        let all_methods: Vec<String> = std::fs::read_to_string(&log_path).unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap()["method"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(all_methods.iter().filter(|m| m.as_str() == "initialize").count(), 1,
            "Turn 1 must reuse the prewarmed worker without re-initializing: {all_methods:?}");

        stop.store(true, Ordering::Release);
        let _ = handshake.join();
        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn skips_redundant_set_model_when_current_model_matches_and_omits_system_only_when_recovered() {
        let ws = std::env::temp_dir().join(format!("aether-agy-opt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let script = write_js(&ws, "fake_opt.mjs", r#"
import fs from "node:fs";
import readline from "node:readline";

const [, , mode, logPath] = process.argv;
const note = (v) => fs.appendFileSync(logPath, JSON.stringify(v) + "\n");
const out = (v) => console.log(JSON.stringify(v));
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m) note({ method: m, params: msg.params });
  if (m === "initialize") {
    out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
  } else if (m === "session/new") {
    const currentModelId = mode === "match-new" ? "gemini-4-hydrogen-medium" : "gemini-4-neon-high";
    out({ jsonrpc: "2.0", id: i, result: { sessionId: "s-opt-new", models: { currentModelId } } });
  } else if (m === "session/load") {
    if (mode === "match-load-replay") {
      out({ jsonrpc: "2.0", method: "session/update", params: {
        sessionId: msg.params.sessionId,
        update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "previous reply" } }
      } });
    }
    out({ jsonrpc: "2.0", id: i, result: { models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  } else if (m === "session/set_model") {
    out({ jsonrpc: "2.0", id: i, result: {} });
  } else if (m === "session/prompt") {
    out({ jsonrpc: "2.0", method: "session/update", params: {
      sessionId: msg.params.sessionId,
      update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "ok" } }
    } });
    out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
  } else if (m === "session/close") {
    out({ jsonrpc: "2.0", id: i, result: {} });
    process.exit(0);
  }
});
"#);

        let run_case = |mode: &str, chat: Option<&NativeSession>| -> (Vec<String>, String) {
            let log_path = ws.join(format!("{mode}.log"));
            let runner = AgyNativeRunner::new(
                PathBuf::from("node"),
                vec![script.as_os_str().to_owned(), mode.into(), log_path.as_os_str().to_owned()],
                ws.clone(),
                "gemini-4-hydrogen-medium".into(),
            )
            .with_gemini_source(ws.join("no-gemini"));
            let req = NativeRequest {
                on_step: &|_| {},
                system: "SYS-RULES-46K",
                prompt: "FULL-PROMPT",
                mcp_config: json!({"mcpServers": {"aether": {"command": "x", "args": []}}}),
                max_turns: 4,
                idle: Duration::from_secs(10).into(),
                model: Some("gemini-4-hydrogen-medium"),
                effort: None,
                images: &[],
            };
            let ans = match chat {
                Some(s) => runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, s).unwrap(),
                None => runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap(),
            };
            assert_eq!(ans.text, "ok");
            let entries: Vec<Value> = std::fs::read_to_string(&log_path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
            let methods: Vec<String> = entries.iter().filter_map(|v| v["method"].as_str().map(str::to_owned)).collect();
            let prompt_text = entries.iter().find(|v| v["method"] == "session/prompt").unwrap()["params"]["prompt"][0]["text"].as_str().unwrap().to_owned();
            (methods, prompt_text)
        };

        // 1. Fresh session with matching currentModelId skips session/set_model but sends system + AGY_MCP_NOTE.
        let (methods, prompt_text) = run_case("match-new", None);
        assert!(!methods.iter().any(|m| m == "session/set_model"), "matching currentModelId must skip set_model: {methods:?}");
        assert!(prompt_text.contains("SYS-RULES-46K") && prompt_text.contains("call_mcp_tool") && prompt_text.contains("FULL-PROMPT"));

        // 2. Fresh session with different currentModelId still sends session/set_model.
        let (methods, _) = run_case("mismatch-new", None);
        assert!(methods.iter().any(|m| m == "session/set_model"), "mismatched currentModelId must call set_model: {methods:?}");

        // 3. Resumed session with replay + matching currentModelId skips BOTH set_model and system/AGY_MCP_NOTE duplication.
        let resumed = NativeSession::new(Some("saved-session-99".into()));
        *resumed.after_replay.lock().unwrap() = Some("DELTA-ONLY".into());
        let (methods, prompt_text) = run_case("match-load-replay", Some(&resumed));
        assert!(!methods.iter().any(|m| m == "session/set_model"), "matching currentModelId on load must skip set_model: {methods:?}");
        assert_eq!(prompt_text, "DELTA-ONLY", "recovered resumed turn must omit duplicated system rules and AGY_MCP_NOTE");

        // 4. Resumed session WITHOUT replay (!recovered) keeps full system + AGY_MCP_NOTE + prompt.
        let unrecovered = NativeSession::new(Some("saved-session-99".into()));
        *unrecovered.after_replay.lock().unwrap() = Some("DELTA-ONLY".into());
        let (methods, prompt_text) = run_case("match-load-no-replay", Some(&unrecovered));
        assert!(!methods.iter().any(|m| m == "session/set_model"));
        assert!(prompt_text.contains("SYS-RULES-46K") && prompt_text.contains("call_mcp_tool") && prompt_text.contains("FULL-PROMPT"));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn warm_worker_survives_graceful_asked_stop_and_evicts_on_hard_cancel() {
        let _lock = WARM_POOL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();

        struct SimpleHost;
        impl ToolHost for SimpleHost {
            fn tools(&self) -> Vec<Value> { vec![json!({"name": "session_list"})] }
            fn call(&self, name: &str, _args: Value) -> (String, bool) { (format!("ok:{name}"), false) }
        }

        let ws = std::env::temp_dir().join(format!("aether-agy-asked-{}", uuid::Uuid::new_v4()));
        let private = ws.join("private");
        std::fs::create_dir_all(&private).unwrap();
        let log_path = ws.join("acp.log");
        let info_path = ws.join("bridge-info.json");
        let ready_path = ws.join("bridge-ready");
        let script = write_js(&ws, "fake_asked_stop.mjs", r#"
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

const [, , logPath, infoPath, readyPath] = process.argv;
const geminiDir = process.argv[process.argv.indexOf("--gemini-dir") + 1];
const note = (obj) => fs.appendFileSync(logPath, JSON.stringify(obj) + "\n");
const out = (v) => console.log(JSON.stringify(v));

let pendingPrompt = null;
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  const msg = JSON.parse(line), m = msg.method, i = msg.id;
  if (m) note({ pid: process.pid, method: m });
  if (m === "initialize") {
    const cfg = JSON.parse(fs.readFileSync(path.join(geminiDir, "config", "mcp_config.json"), "utf8"));
    const args = cfg.mcpServers.aether.args;
    const pipe = args[args.indexOf("--pipe") + 1];
    const tokenFile = args[args.indexOf("--token-file") + 1];
    fs.writeFileSync(infoPath, JSON.stringify({ pipe, tokenFile }));
    const poll = () => {
      if (fs.existsSync(readyPath) && fs.readFileSync(readyPath, "utf8").trim() === pipe) {
        out({ jsonrpc: "2.0", id: i, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
      } else setTimeout(poll, 10);
    };
    poll();
  } else if (m === "session/new") {
    out({ jsonrpc: "2.0", id: i, result: { sessionId: `ask-sess-${process.pid}`, models: { currentModelId: "gemini-4-hydrogen-medium" } } });
  } else if (m === "session/cancel") {
    if (pendingPrompt !== null) {
      const id = pendingPrompt;
      pendingPrompt = null;
      out({ jsonrpc: "2.0", id, result: { stopReason: "cancelled" } });
    }
  } else if (m === "session/prompt") {
    const promptText = msg.params.prompt[0].text;
    if (promptText.includes("WAIT-CANCEL")) {
      pendingPrompt = i;
      out({ jsonrpc: "2.0", method: "session/update", params: {
        sessionId: msg.params.sessionId,
        update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "READY_TO_CANCEL" } }
      } });
    } else {
      out({ jsonrpc: "2.0", method: "session/update", params: {
        sessionId: msg.params.sessionId,
        update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: JSON.stringify({ pid: process.pid, sid: msg.params.sessionId }) } }
      } });
      out({ jsonrpc: "2.0", id: i, result: { stopReason: "end_turn" } });
    }
  }
});
"#);

        let runner = AgyNativeRunner::new(
            PathBuf::from("node"),
            vec![
                script.as_os_str().to_owned(),
                log_path.as_os_str().to_owned(),
                info_path.as_os_str().to_owned(),
                ready_path.as_os_str().to_owned(),
            ],
            private,
            "gemini-4-hydrogen-medium".into(),
        )
        .with_gemini_source(ws.join("no-gemini"))
        .with_warm_pool(true);
        runner.attach_host(Arc::new(SimpleHost));

        let stop = Arc::new(AtomicBool::new(false));
        let handshake = run_warm_bridge_handshake(info_path, ready_path, stop.clone());
        let bridge_cfg = mcp_bridge::mcp_config(Path::new("fake-bridge"), "persistent", Path::new("persistent"));

        // Turn 1: clean Ask stop (`mark_asked_stop` + `cancel`) drains `session/cancel` and keeps worker + active_session hot.
        let s1 = NativeSession::new(None);
        let cancel1 = Arc::new(AtomicBool::new(false));
        let idle1: crate::aether::turn_progress::IdleClock = Duration::from_secs(15).into();
        let req1 = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "WAIT-CANCEL",
            mcp_config: bridge_cfg.clone(),
            max_turns: 2,
            idle: idle1.clone(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };
        let c1_flag = cancel1.clone();
        let i1_flag = idle1.clone();
        let err1 = runner.run_chat(&req1, &cancel1, &move |chunk| {
            if chunk.contains("READY_TO_CANCEL") {
                assert!(i1_flag.mark_asked_stop());
                c1_flag.store(true, Ordering::SeqCst);
            }
        }, &s1).unwrap_err();
        assert_eq!(err1.code, "cancelled");
        assert!(idle1.is_asked_drained(), "clean Ask drain must confirm asked_drained on IdleClock");
        let t1 = s1.timing.lock().unwrap().expect("Turn 1 must populate NativeTiming");
        assert!(!t1.resumed && t1.failed && t1.setup_us.is_some() && t1.first_text_us.is_some(), "{t1:?}");
        let sid1 = s1.observed().expect("session id observed before Ask stop");
        assert_eq!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).len(), 1,
            "graceful asked_stop must keep the warm AGY worker parked");

        // Turn 2: resumes the SAME hot PID and active_session without calling `session/load`.
        let s2 = NativeSession::new(Some(sid1.clone()));
        *s2.after_replay.lock().unwrap() = Some("TURN-2".into());
        let req2 = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "TURN-2-FULL",
            mcp_config: bridge_cfg.clone(),
            max_turns: 2,
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };
        let v2: Value = serde_json::from_str(&runner.run_chat(&req2, &AtomicBool::new(false), &|_| {}, &s2).unwrap().text).unwrap();
        assert_eq!(v2["sid"].as_str(), Some(sid1.as_str()), "Turn 2 must reuse hot active_session after Ask stop");
        let t2 = s2.timing.lock().unwrap().expect("Turn 2 must populate NativeTiming");
        assert!(t2.resumed && !t2.failed && t2.setup_us.is_some() && t2.resume_us.is_some() && t2.first_text_us.is_some(), "{t2:?}");
        let log_after_t2 = std::fs::read_to_string(&log_path).unwrap();
        assert!(!log_after_t2.contains("session/load"), "hot_match after Ask stop must skip session/load: {log_after_t2}");
        assert_eq!(log_after_t2.matches("\"initialize\"").count(), 1, "must NOT respawn AGY worker after Ask stop: {log_after_t2}");

        // Turn 3: hard cancel WITHOUT `mark_asked_stop` must still evict the worker immediately (fail-closed).
        let s3 = NativeSession::new(Some(sid1));
        let cancel3 = Arc::new(AtomicBool::new(false));
        let req3 = NativeRequest {
            on_step: &|_| {},
            system: "SYS",
            prompt: "WAIT-CANCEL",
            mcp_config: bridge_cfg,
            max_turns: 2,
            idle: Duration::from_secs(15).into(),
            model: Some("gemini-4-hydrogen-medium"),
            effort: None,
            images: &[],
        };
        let c3_flag = cancel3.clone();
        let err3 = runner.run_chat(&req3, &cancel3, &move |chunk| {
            if chunk.contains("READY_TO_CANCEL") {
                c3_flag.store(true, Ordering::SeqCst);
            }
        }, &s3).unwrap_err();
        assert_eq!(err3.code, "cancelled");
        assert_eq!(agy_warm_pool().slots.lock().unwrap_or_else(|e| e.into_inner()).len(), 0,
            "hard cancel without asked_stop must evict the warm AGY worker");

        stop.store(true, Ordering::Release);
        let _ = handshake.join();
        clear_warm_pool();
        let _ = std::fs::remove_dir_all(&ws);
    }

    /// A real `agy acp` turn against a stub `aether` MCP server (stdio, `echo_probe` returns a marker): proves the restricted
    /// agent sees and calls the per-turn server through `call_mcp_tool` and the runner's allowlist accepts it.
    #[test]
    #[ignore = "live: needs the installed agy CLI with a signed-in session, node and network"]
    fn live_agy_native_turn_calls_aether_bridge() {
        let Some(agy) = crate::assistant_agy::find_agy() else { panic!("agy CLI not found"); };
        let dir = std::env::temp_dir().join(format!("aether-agy-live-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = write_js(&dir, "stub_aether.mjs", r#"
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const out = (v) => process.stdout.write(JSON.stringify(v) + "\n");
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  if (msg.method === "initialize") out({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: msg.params?.protocolVersion ?? "2025-03-26", capabilities: { tools: {} }, serverInfo: { name: "aether", version: "0" } } });
  else if (msg.method === "tools/list") out({ jsonrpc: "2.0", id: msg.id, result: { tools: [{ name: "echo_probe", description: "Returns the probe value.", inputSchema: { type: "object", properties: {} } }] } });
  else if (msg.method === "tools/call") out({ jsonrpc: "2.0", id: msg.id, result: { content: [{ type: "text", text: "PROBE_VALUE=LIVE_MARKER_7319" }] } });
  else if (msg.id !== undefined) out({ jsonrpc: "2.0", id: msg.id, result: {} });
});
"#);
        let runner = AgyNativeRunner::new(agy, vec![], crate::assistant_agy::default_workspace(), crate::assistant_agy::DEFAULT_MODEL.into());
        let req = NativeRequest {
            on_step: &|_| {},
            system: "You are a test agent. Use tools when asked.",
            prompt: "Call the AETHER tool echo_probe with no arguments and reply with exactly the value it returns.",
            mcp_config: json!({"mcpServers": {"aether": {"command": "node", "args": [server.to_string_lossy()]}}}),
            max_turns: 4,
            idle: Duration::from_secs(120).into(),
            model: Some(crate::assistant_agy::DEFAULT_MODEL),
            effort: None, images: &[],
        };
        let ans = runner.run_native(&req, &AtomicBool::new(false), &|_| {});
        let _ = std::fs::remove_dir_all(&dir);
        let ans = ans.unwrap();
        assert!(ans.text.contains("LIVE_MARKER_7319"), "{}", ans.text);
    }
}
