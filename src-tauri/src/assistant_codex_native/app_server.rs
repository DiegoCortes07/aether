//! Persistent warm `codex app-server --stdio` worker pool for native Codex turns.
//!
//! Keeps up to [`MAX_WARM_SLOTS`] long-lived `codex app-server --stdio` processes warm in a
//! keyed LRU pool, each paired with a private isolated `CODEX_HOME` (`StagedCodexHome`), a
//! single [`PersistentBridge`] (`TurnSlot`) and a fail-closed [`ConsoleSlot`]:
//!
//! - **Same-thread fast path**: threads created or resumed inside a live worker stay resident
//!   in `live_threads`, so Turn 2+ skips process spawn, MCP bridge spawn, rollout disk load,
//!   `thread/start`, and `thread/resume` — sending `turn/start` directly.
//! - **Real-time token streaming**: forwards `item/agentMessage/delta` directly to `on_text`
//!   while deduplicating against `item/completed` (`agentMessage`).
//! - **Strict fail-closed isolation**: `StagedCodexHome` copies only read-only auth/cache files
//!   and writes an Aether-only `config.toml` (never user `config.toml`, `AGENTS.md`, `.rules`,
//!   `hooks`, `plugins`, `skills`, or foreign MCP servers). Every item and server request is
//!   checked against a default-deny allowlist; `item/fileChange/requestApproval` is always
//!   declined, and `item/commandExecution/requestApproval` is mediated strictly through the
//!   turn's RAII [`ConsoleSlot`] guard (which resets to `None` between turns and on unwind).
//! - **Clean eviction**: any cancel, timeout, protocol violation, `tool_use`, error, or EOF
//!   sends best-effort `turn/interrupt` and drops/kills the worker instead of re-parking it.
use super::{
    bridge, metering, provider, same_local_folder, strict_uuid, tool_use, CALLS_PER_TURN, MAX_LINE,
    POLL, STARTUP_TIMEOUT_SECS,
};
use crate::aether::mcp_rpc::{ToolHost, SERVER_NAME};
use crate::aether::native_turn::{
    is_presentation_tool, merge_presentation_answer, NativeAnswer, NativeRequest, NativeSession,
};
use crate::aether::warm_slot::{
    bridge_exe_from_config, tools_signature, ConsoleSlot, PersistentBridge, WARM_IDLE_LIMIT,
    WARM_MAX_SESSIONS,
};
use crate::assistant::usage::Usage;
use crate::assistant::AssistantError;
use crate::assistant_codex::{
    provider_error, DEFAULT_MODEL, DISABLED_FEATURES, EXTRA_DISABLED_FEATURES, SCRUBBED_ENV,
};
use crate::opencode_process::{Failure, PersistentChild};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// Maximum concurrent warm `codex app-server` workers kept in the keyed LRU pool
/// (e.g. normal chat, scoped observation catalog, and console-resumable chat).
const MAX_WARM_SLOTS: usize = 3;
/// Prefix for private staged `CODEX_HOME` directories under the system temp dir.
const STAGED_PREFIX: &str = "aether-codex-home-";
/// Stale staged `CODEX_HOME` directories older than this are swept opportunistically.
const STALE_AGE: Duration = Duration::from_secs(600);
/// Generous MCP tool timeout for warm workers (Aether's per-turn `IdleClock` enforces real deadlines).
const WARM_TOOL_TIMEOUT_SECS: u64 = 600;
/// Maximum wait for background prewarm `initialize` before giving up silently.
const PREWARM_INIT_TIMEOUT: Duration = Duration::from_secs(20);
/// Bounded wait after sending `turn/interrupt` on a clean `ToolOutcome::Ask` stop so the
/// warm `app-server` finishes emitting `turn/completed` before re-parking.
const ASKED_DRAIN_CAP: Duration = Duration::from_millis(800);
/// Read-only files copied verbatim from the user's `CODEX_HOME` (never `config.toml`, `AGENTS.md`, hooks, or rules).
const AUTH_AND_CACHE_FILES: &[&str] = &[
    "auth.json",
    "models_cache.json",
    "installation_id",
    "version.json",
];

type FileStamp = Option<(Option<SystemTime>, u64)>;

/// Outcome of attempting a pooled `codex app-server` turn.
/// `FallbackToExec` is returned ONLY before any thread or turn has been dispatched.
pub(super) enum AppServerOutcome {
    Done(NativeAnswer),
    FallbackToExec,
    Error(AssistantError),
}

pub(super) struct RunConfig<'a> {
    pub program: &'a Path,
    pub prefix: &'a [OsString],
    pub workspace: &'a Path,
    pub model: &'a str,
    pub effort: Option<&'a str>,
    pub input: &'a str,
    pub images: &'a [PathBuf],
    pub codex_home_source: Option<&'a Path>,
    pub counters: &'a Arc<metering::Counters>,
    pub turn_host: Arc<dyn ToolHost + Send + Sync>,
    pub listed: Option<&'a Arc<AtomicBool>>,
    #[cfg(test)]
    pub trace: &'a Mutex<Vec<String>>,
}

/// Encodes `text` as a TOML basic string with full escaping of quotes, backslashes, and control characters.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        return f.write_all(bytes);
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

/// Removes a staged `CODEX_HOME`, strictly unlinking any legacy `sessions` junction/symlink first
/// so `remove_dir_all` can never traverse into a source `sessions` directory.
fn remove_staged_dir(path: &Path) {
    let sessions = path.join("sessions");
    if let Ok(meta) = sessions.symlink_metadata() {
        if meta.file_type().is_symlink() || meta.is_dir() {
            let _ = std::fs::remove_dir(&sessions).or_else(|_| std::fs::remove_file(&sessions));
        }
        if sessions.symlink_metadata().is_ok() {
            // If `sessions` is still a reparse point/symlink we failed to unlink, do not risk traversing it.
            let is_link = sessions
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_symlink());
            #[cfg(windows)]
            let is_reparse = {
                use std::os::windows::fs::MetadataExt;
                sessions
                    .symlink_metadata()
                    .is_ok_and(|m| (m.file_attributes() & 0x0400) != 0)
            };
            #[cfg(not(windows))]
            let is_reparse = false;
            if is_link || is_reparse {
                return;
            }
        }
    }
    let _ = std::fs::remove_dir_all(path);
}

fn sweep_stale_dirs(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(STAGED_PREFIX) {
            continue;
        }
        let stale = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age >= STALE_AGE);
        if stale {
            remove_staged_dir(&entry.path());
        }
    }
}

/// Generates an isolated Aether-only `config.toml` for `codex app-server`.
fn render_config_toml(
    bridge_exe: &Path,
    bridge_label: &str,
    token_path: &Path,
    console_enabled: bool,
    tool_timeout_secs: u64,
) -> String {
    let approval_policy = if console_enabled {
        "on-request"
    } else {
        "never"
    };
    let mut cfg = String::with_capacity(2048);
    cfg.push_str("sandbox_mode = \"read-only\"\n");
    cfg.push_str(&format!("approval_policy = \"{approval_policy}\"\n"));
    cfg.push_str("web_search = \"disabled\"\n");
    cfg.push_str("model_reasoning_summary = \"none\"\n");
    cfg.push_str("check_for_update_on_startup = false\n");
    cfg.push_str("project_doc_max_bytes = 0\n\n");
    cfg.push_str("[analytics]\nenabled = false\n\n");
    #[cfg(windows)]
    if console_enabled {
        cfg.push_str("[windows]\nsandbox = \"unelevated\"\n\n");
    }
    cfg.push_str("[features]\nmemories = false\n");
    for feature in DISABLED_FEATURES {
        let enabled = console_enabled && feature == "shell_tool";
        cfg.push_str(&format!("{feature} = {enabled}\n"));
    }
    for feature in EXTRA_DISABLED_FEATURES {
        cfg.push_str(&format!("{feature} = false\n"));
    }
    cfg.push_str(&format!("\n[mcp_servers.{SERVER_NAME}]\n"));
    cfg.push_str(&format!(
        "command = {}\n",
        toml_string(&bridge_exe.to_string_lossy())
    ));
    cfg.push_str(&format!(
        "args = [\"--mcp-bridge\", \"--pipe\", {}, \"--token-file\", {}]\n",
        toml_string(bridge_label),
        toml_string(&token_path.to_string_lossy()),
    ));
    cfg.push_str(&format!("startup_timeout_sec = {STARTUP_TIMEOUT_SECS}\n"));
    cfg.push_str(&format!("tool_timeout_sec = {tool_timeout_secs}\n"));
    cfg.push_str("default_tools_approval_mode = \"approve\"\n");
    cfg
}

/// Private RAII `CODEX_HOME` staged for one warm `codex app-server` worker.
pub(super) struct StagedCodexHome {
    path: PathBuf,
}

impl StagedCodexHome {
    pub(super) fn create(
        codex_home_source: Option<&Path>,
        bridge_exe: &Path,
        bridge_label: &str,
        token_path: &Path,
        console_enabled: bool,
        tool_timeout_secs: u64,
    ) -> Result<Self, AssistantError> {
        let base = std::env::temp_dir();
        crate::sweep::in_background("aether-codex-sweep", &base, STALE_AGE, sweep_stale_dirs);
        let path = base.join(format!("{STAGED_PREFIX}{}", uuid::Uuid::new_v4()));
        let sessions_dir = path.join("sessions");
        std::fs::create_dir_all(&sessions_dir)
            .map_err(|_| provider("No pude crear el directorio temporal aislado para Codex"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
            let _ = std::fs::set_permissions(&sessions_dir, std::fs::Permissions::from_mode(0o700));
        }
        let staged = Self { path };

        let toml = render_config_toml(
            bridge_exe,
            bridge_label,
            token_path,
            console_enabled,
            tool_timeout_secs,
        );
        write_private_file(&staged.path.join("config.toml"), toml.as_bytes()).map_err(|_| {
            provider("No pude escribir la configuración temporal de Codex")
        })?;

        // Copy only read-only auth/cache files. Keep `sessions/` empty on startup so
        // `codex app-server` does not backfill hundreds of historical JSONL rollouts during `initialize`
        // (150ms vs 24–30s!). Cross-worker resumes stage only the single requested rollout on demand.
        if let Some(src) = codex_home_source.filter(|p| p.is_dir()) {
            for file in AUTH_AND_CACHE_FILES {
                let from = src.join(file);
                if from.is_file() {
                    if let Ok(bytes) = std::fs::read(&from) {
                        let _ = write_private_file(&staged.path.join(file), &bytes);
                    }
                }
            }
        }
        Ok(staged)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// On-demand single-file rollout staging for cross-worker `thread/resume`.
    /// Searches `codex_home_source/sessions` newest-date-first (`YYYY/MM/DD/rollout-*-<uuid>.jsonl`,
    /// bounded scan, never following symlinks, strictly confined under `sessions/`) and copies ONLY
    /// that single rollout into the matching relative path under `self.path/sessions/`.
    pub(super) fn stage_resume_rollout(
        &self,
        codex_home_source: Option<&Path>,
        resume_uuid: &str,
    ) -> bool {
        const MAX_DIRS: usize = 512;
        const MAX_FILES: usize = 8192;

        let Some(resume_uuid) = strict_uuid(resume_uuid) else {
            return false;
        };
        let Some(src_home) = codex_home_source else {
            return false;
        };
        let sessions_src = src_home.join("sessions");
        let Ok(root) = sessions_src.canonicalize() else {
            return false;
        };
        if !root.is_dir() {
            return false;
        }

        let suffix = format!("-{resume_uuid}.jsonl");
        let exact_alt = format!("{resume_uuid}.jsonl");
        let mut stack = vec![root.clone()];
        let mut dirs_visited = 0usize;
        let mut files_checked = 0usize;

        while let Some(dir) = stack.pop() {
            if dirs_visited >= MAX_DIRS || files_checked >= MAX_FILES {
                break;
            }
            dirs_visited += 1;
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut subdirs = Vec::new();
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if ft.is_dir() {
                    subdirs.push(path);
                } else if ft.is_file() {
                    files_checked += 1;
                    if files_checked > MAX_FILES {
                        break;
                    }
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    let matches_name = (name.starts_with("rollout-") && name.ends_with(&suffix))
                        || name == exact_alt;
                    if !matches_name {
                        continue;
                    }
                    let Ok(canonical) = path.canonicalize() else {
                        continue;
                    };
                    if !canonical.starts_with(&root) {
                        continue;
                    }
                    let Ok(rel) = canonical.strip_prefix(&root) else {
                        continue;
                    };
                    if !rel
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                    {
                        continue;
                    }
                    let dest = self.path.join("sessions").join(rel);
                    if dest.is_file() {
                        return true;
                    }
                    if let Some(parent) = dest.parent() {
                        if std::fs::create_dir_all(parent).is_err() {
                            return false;
                        }
                    }
                    let Ok(bytes) = std::fs::read(&canonical) else {
                        return false;
                    };
                    return write_private_file(&dest, &bytes).is_ok();
                }
            }
            // Sort ascending before pushing onto the LIFO stack so newest `YYYY/MM/DD` pops first.
            subdirs.sort();
            stack.extend(subdirs);
        }
        false
    }

    /// Touches the staged folder mtime so active warm workers are never swept as stale.
    fn renew(&self) {
        let mark = self.path.join("in-use");
        let _ = std::fs::write(&mark, b"").and_then(|()| std::fs::remove_file(&mark));
    }
}

impl Drop for StagedCodexHome {
    fn drop(&mut self) {
        remove_staged_dir(&self.path);
    }
}

fn default_codex_home_source() -> Option<PathBuf> {
    let host = crate::assistant::availability::Host::current();
    host.codex_home
        .or_else(|| host.home.map(|h| h.join(".codex")))
}

fn codex_auth_stamp(source: Option<&Path>) -> FileStamp {
    let dir = source?;
    std::fs::metadata(dir.join("auth.json"))
        .ok()
        .map(|m| (m.modified().ok(), m.len()))
}

#[derive(Clone, PartialEq, Eq)]
struct CodexWarmKey {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    /// `Some(folder)` for console-resumable turns bound to that exact folder; `None` for non-console turns.
    /// Guarantees console workers and ordinary workers never share a process.
    console_folder: Option<PathBuf>,
    codex_home_source: Option<PathBuf>,
    auth_stamp: FileStamp,
    bridge_exe: PathBuf,
}

struct AppServerRpc {
    child: PersistentChild,
    next_id: u64,
    /// Active thread IDs resident in this `app-server`'s RAM (same-thread fast path),
    /// mapped to the last explicit reasoning effort sent on that thread so a later turn
    /// omitting `effort` (e.g. a `deep` turn after a routine `low` turn) restores the default.
    live_threads: HashMap<String, Option<String>>,
}

impl AppServerRpc {
    fn send_request(&mut self, method: &str, params: Value) -> Result<u64, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = serde_json::to_vec(&json!({
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|_| Failure::Io)?;
        self.child.write_line(&payload)?;
        Ok(id)
    }

    fn send_raw(&mut self, value: &Value) -> Result<(), Failure> {
        let payload = serde_json::to_vec(value).map_err(|_| Failure::Io)?;
        self.child.write_line(&payload)
    }

    fn interrupt(&mut self, thread_id: &str, turn_id: &str) {
        let _ = self.send_request(
            "turn/interrupt",
            json!({
                "threadId": thread_id,
                "turnId": turn_id,
            }),
        );
    }
}

struct CodexWarmWorker {
    key: CodexWarmKey,
    // Drop order is critical: kill `rpc` (which kills `codex app-server` and its MCP bridge relay)
    // BEFORE stopping `bridge` and BEFORE removing `staged`.
    rpc: AppServerRpc,
    bridge: PersistentBridge,
    console_slot: Arc<ConsoleSlot>,
    staged: StagedCodexHome,
    /// Tool catalog signature listed by Codex on this worker; empty while freshly prewarmed.
    tools_sig: Vec<u8>,
    /// True while a prewarmed worker has not yet connected to the MCP bridge.
    prewarmed: bool,
    sessions: usize,
    idle_since: Instant,
}

struct CodexWarmPool {
    slots: Mutex<Vec<CodexWarmWorker>>,
    wake: Condvar,
    reaper_started: AtomicBool,
}

static CODEX_WARM_POOL: OnceLock<CodexWarmPool> = OnceLock::new();
#[cfg(not(test))]
static CODEX_PREWARM_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

fn codex_warm_pool() -> &'static CodexWarmPool {
    CODEX_WARM_POOL.get_or_init(|| CodexWarmPool {
        slots: Mutex::new(Vec::new()),
        wake: Condvar::new(),
        reaper_started: AtomicBool::new(false),
    })
}

#[cfg(test)]
pub(crate) fn clear_warm_pool() {
    let old: Vec<CodexWarmWorker> = {
        let mut guard = codex_warm_pool()
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    drop(old);
}

fn worker_still_usable(w: &mut CodexWarmWorker) -> bool {
    w.idle_since.elapsed() < WARM_IDLE_LIMIT
        && w.sessions < WARM_MAX_SESSIONS
        && w.rpc.child.is_alive()
        && w.bridge.slot().in_flight() == 0
        && w.console_slot.current().is_none()
}

fn ensure_reaper_started(pool: &'static CodexWarmPool) {
    if pool
        .reaper_started
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    if std::thread::Builder::new()
        .name("aether-codex-reaper".into())
        .spawn(move || loop {
            let expired: Vec<CodexWarmWorker> = {
                let mut guard = pool.slots.lock().unwrap_or_else(|e| e.into_inner());
                let mut dead = Vec::new();
                let mut next_wait: Option<Duration> = None;
                let mut i = 0;
                while i < guard.len() {
                    let elapsed = guard[i].idle_since.elapsed();
                    if elapsed >= WARM_IDLE_LIMIT || !guard[i].rpc.child.is_alive() {
                        dead.push(guard.remove(i));
                    } else {
                        let rem = WARM_IDLE_LIMIT.saturating_sub(elapsed);
                        next_wait = Some(next_wait.map_or(rem, |cur| cur.min(rem)));
                        i += 1;
                    }
                }
                if dead.is_empty() {
                    match next_wait {
                        Some(wait) => {
                            drop(pool.wake.wait_timeout(guard, wait));
                        }
                        None => {
                            drop(pool.wake.wait(guard));
                        }
                    }
                }
                dead
            };
            drop(expired);
        })
        .is_err()
    {
        pool.reaper_started.store(false, Ordering::Release);
    }
}

/// Wraps a turn's `ToolHost` so a reused warm worker whose tool catalog drifted emits
/// MCP `notifications/tools/list_changed` on the next bridge RPC instead of cold-restarting
/// the live `codex app-server` process.
struct CatalogAwareHost {
    inner: Arc<dyn ToolHost + Send + Sync>,
    notify_list_changed: AtomicBool,
}

impl CatalogAwareHost {
    fn new(inner: Arc<dyn ToolHost + Send + Sync>, notify: bool) -> Arc<Self> {
        Arc::new(Self {
            inner,
            notify_list_changed: AtomicBool::new(notify),
        })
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

    fn call_rich(&self, name: &str, args: Value) -> crate::aether::mcp_rpc::ToolResult {
        self.inner.call_rich(name, args)
    }

    fn take_list_changed(&self) -> bool {
        let local = self.notify_list_changed.swap(false, Ordering::AcqRel);
        let inner = self.inner.take_list_changed();
        local || inner
    }
}

struct TakenWorker {
    worker: CodexWarmWorker,
    already_listed: bool,
    catalog_drifted: bool,
}

fn take_warm_worker(
    key: &CodexWarmKey,
    resume_id: Option<&str>,
    current_sig: &[u8],
) -> Option<TakenWorker> {
    let pool = codex_warm_pool();
    let (taken, evicted) = {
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

        // Priority 1: warm already-listed worker with `resume_id` resident in RAM and exact catalog match.
        let mut pick: Option<(usize, bool, bool)> = None;
        if let Some(tid) = resume_id {
            if let Some(idx) = guard.iter().rposition(|w| {
                w.key == *key
                    && !w.prewarmed
                    && w.rpc.live_threads.contains_key(tid)
                    && w.bridge.slot().listed_ever()
                    && w.bridge.reach().authenticated()
                    && !current_sig.is_empty()
                    && w.tools_sig == current_sig
            }) {
                pick = Some((idx, true, false));
            }
        }

        // Priority 2: warm already-listed worker with `resume_id` resident in RAM despite minor
        // tool-catalog drift (refreshed in place via `notifications/tools/list_changed`).
        if pick.is_none() {
            if let Some(tid) = resume_id {
                if let Some(idx) = guard.iter().rposition(|w| {
                    w.key == *key
                        && !w.prewarmed
                        && w.rpc.live_threads.contains_key(tid)
                        && w.bridge.slot().listed_ever()
                        && w.bridge.reach().authenticated()
                }) {
                    let drifted = current_sig.is_empty() || guard[idx].tools_sig != current_sig;
                    pick = Some((idx, true, drifted));
                }
            }
        }

        // Priority 3: any warm already-listed worker matching `key` and exact `current_sig`.
        if pick.is_none() {
            if let Some(idx) = guard.iter().rposition(|w| {
                w.key == *key
                    && !w.prewarmed
                    && w.bridge.slot().listed_ever()
                    && w.bridge.reach().authenticated()
                    && !current_sig.is_empty()
                    && w.tools_sig == current_sig
            }) {
                pick = Some((idx, true, false));
            }
        }

        // Priority 4: any warm already-listed worker matching `key` (refresh catalog via `list_changed`).
        if pick.is_none() {
            if let Some(idx) = guard.iter().rposition(|w| {
                w.key == *key
                    && !w.prewarmed
                    && w.bridge.slot().listed_ever()
                    && w.bridge.reach().authenticated()
            }) {
                let drifted = current_sig.is_empty() || guard[idx].tools_sig != current_sig;
                pick = Some((idx, true, drifted));
            }
        }

        // Priority 5: pristine prewarmed worker that has NOT yet connected to the MCP bridge.
        if pick.is_none() {
            if let Some(idx) = guard.iter().rposition(|w| {
                w.key == *key
                    && w.prewarmed
                    && !w.bridge.slot().listed_ever()
                    && !w.bridge.reach().authenticated()
            }) {
                pick = Some((idx, false, false));
            }
        }

        let taken = pick.map(|(idx, already_listed, catalog_drifted)| TakenWorker {
            worker: guard.remove(idx),
            already_listed,
            catalog_drifted,
        });
        (taken, evicted)
    };
    drop(evicted);
    taken
}

fn park_warm_worker(mut worker: CodexWarmWorker) {
    worker.idle_since = Instant::now();
    let pool = codex_warm_pool();
    let evicted = {
        let mut guard = pool.slots.lock().unwrap_or_else(|e| e.into_inner());
        let mut evicted = Vec::new();
        // Replace an existing slot with identical key + tool catalog signature to avoid duplicates.
        let mut i = 0;
        while i < guard.len() {
            if guard[i].key == worker.key && guard[i].tools_sig == worker.tools_sig {
                evicted.push(guard.remove(i));
            } else {
                i += 1;
            }
        }
        while guard.len() >= MAX_WARM_SLOTS {
            evicted.push(guard.remove(0));
        }
        guard.push(worker);
        evicted
    };
    drop(evicted);
    ensure_reaper_started(pool);
    pool.wake.notify_all();
}

fn spawn_app_server_process(
    program: &Path,
    prefix: &[OsString],
    workspace: &Path,
    staged: &StagedCodexHome,
) -> Result<PersistentChild, Failure> {
    let mut cmd = Command::new(program);
    cmd.args(prefix).args(["app-server", "--stdio"]);
    cmd.current_dir(workspace);
    cmd.env("CODEX_HOME", staged.path());
    for var in SCRUBBED_ENV {
        cmd.env_remove(var);
    }
    PersistentChild::spawn(cmd)
}

fn strip_eol(mut raw: &[u8]) -> &[u8] {
    while let [rest @ .., b'\n' | b'\r'] = raw {
        raw = rest;
    }
    raw
}

fn rpc_error(err: &Value) -> AssistantError {
    if crate::assistant::overflow::is_error(err) {
        return crate::assistant::overflow::error();
    }
    provider_error(err["message"].as_str().unwrap_or(""))
}

fn parse_app_server_usage(value: &Value) -> Option<Usage> {
    let fields = value.as_object()?;
    let count = |key| fields.get(key).and_then(Value::as_u64);
    Some(
        Usage {
            input: count("inputTokens"),
            output: count("outputTokens"),
            cache_read: count("cachedInputTokens"),
            ..Usage::default()
        }
        .with_derived_miss(),
    )
}

fn is_harmless_lifecycle_notification(method: &str) -> bool {
    matches!(
        method,
        "turn/started"
            | "turn/moderationMetadata"
            | "thread/started"
            | "thread/status/changed"
            | "thread/readState/changed"
            | "thread/closed"
            | "thread/compacted"
            | "thread/name/updated"
            | "thread/settings/updated"
            | "thread/environment/connected"
            | "thread/environment/disconnected"
            | "mcpServer/startupStatus/updated"
            | "mcpServer/event/stream/notification"
            | "serverRequest/resolved"
            | "remoteControl/status/changed"
            | "configWarning"
            | "warning"
            | "guardianWarning"
            | "deprecationNotice"
            | "model/rerouted"
            | "model/verification"
            | "model/safetyBuffering/updated"
            | "modelProvider/authRecoveryStarted"
            | "modelProvider/authRecoveryCompleted"
            | "account/rateLimits/updated"
            | "account/updated"
            | "account/gatewayOAuth/changed"
            | "account/login/completed"
            | "app/list/updated"
            | "skills/changed"
            | "windows/worldWritableWarning"
            | "windowsSandbox/setupCompleted"
    )
}

/// Completes the `initialize` -> `initialized` handshake on a freshly spawned `app-server`.
fn initialize_worker(
    rpc: &mut AppServerRpc,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(), AppServerOutcome> {
    let init_id = rpc
        .send_request(
            "initialize",
            json!({
                "clientInfo": {
                    "name": "aether",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        )
        .map_err(|_| AppServerOutcome::FallbackToExec)?;

    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(AppServerOutcome::Error(AssistantError::new(
                "cancelled",
                "cancelado",
            )));
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return Err(AppServerOutcome::FallbackToExec);
        };
        if left.is_zero() {
            return Err(AppServerOutcome::FallbackToExec);
        }
        match rpc.child.recv_line(left.min(POLL)) {
            Ok(raw) => {
                let raw = strip_eol(&raw);
                if raw.len() > MAX_LINE {
                    return Err(AppServerOutcome::FallbackToExec);
                }
                let Ok(msg) = serde_json::from_slice::<Value>(raw) else {
                    continue;
                };
                if msg.get("id").and_then(Value::as_u64) == Some(init_id)
                    && msg.get("method").is_none()
                {
                    if msg.get("error").is_some() || msg.get("result").is_none() {
                        return Err(AppServerOutcome::FallbackToExec);
                    }
                    rpc.send_raw(&json!({ "method": "initialized" }))
                        .map_err(|_| AppServerOutcome::FallbackToExec)?;
                    return Ok(());
                }
                // Any server request during `initialize` is unexpected -> fall back cleanly.
                if msg.get("id").is_some() && msg.get("method").is_some() {
                    let _ = rpc.send_raw(&json!({
                        "id": msg["id"],
                        "error": { "code": -32601, "message": "declined" }
                    }));
                    return Err(AppServerOutcome::FallbackToExec);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(AppServerOutcome::FallbackToExec),
        }
    }
}

/// Waits for the JSON-RPC response matching `expected_id` for `thread/start`, `thread/resume`, or `turn/start`.
fn wait_rpc_response(
    rpc: &mut AppServerRpc,
    expected_id: u64,
    req: &NativeRequest<'_>,
    cancel: &AtomicBool,
    errored: &mut bool,
    mut buffered_turn_events: Option<&mut Vec<Value>>,
) -> Result<Value, AssistantError> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(AssistantError::new("cancelled", "cancelado"));
        }
        let left = req.idle.remaining();
        if left.is_zero() {
            return Err(AssistantError::new("timeout", "Codex no terminó a tiempo"));
        }
        match rpc.child.recv_line(left.min(POLL)) {
            Ok(raw) => {
                let raw = strip_eol(&raw);
                if raw.len() > MAX_LINE {
                    return Err(provider("Codex envió una línea demasiado larga"));
                }
                let Ok(msg) = serde_json::from_slice::<Value>(raw) else {
                    continue;
                };
                if msg.get("id").and_then(Value::as_u64) == Some(expected_id)
                    && msg.get("method").is_none()
                {
                    return Ok(msg);
                }
                if msg.get("id").is_some() && msg.get("method").is_some() {
                    let _ = rpc.send_raw(&json!({
                        "id": msg["id"],
                        "error": { "code": -32601, "message": "declined" }
                    }));
                    return Err(tool_use());
                }
                if let Some(method) = msg.get("method").and_then(Value::as_str) {
                    if method == "error" {
                        *errored = true;
                    } else if is_harmless_lifecycle_notification(method)
                        || method == "thread/tokenUsage/updated"
                    {
                        req.idle.pulse();
                    } else if let Some(buf) = buffered_turn_events.as_deref_mut() {
                        // Buffer any turn notifications that raced ahead of the `turn/start` response.
                        buf.push(msg);
                    } else {
                        return Err(tool_use());
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(provider("Codex terminó sin completar el turno"));
            }
        }
    }
}

struct TurnState {
    max_calls: u64,
    requested: String,
    calls: HashSet<String>,
    streamed_by_item: HashMap<String, String>,
    last_streamed_item: Option<String>,
    emitted: bool,
    answer: Option<String>,
    preserved_text: String,
    non_presentation_after_msg: bool,
    errored: bool,
    open_code_frames: HashSet<String>,
    code_frame_ids: HashSet<String>,
    wrapped_mcp: bool,
    native_commands: HashSet<String>,
    native_command_count: u64,
    thread_totals: Option<Usage>,
    turn_completed: bool,
    #[cfg(test)]
    seen: Vec<String>,
}

impl TurnState {
    fn new(max_turns: u32, requested: &str, errored: bool) -> Self {
        Self {
            max_calls: u64::from(max_turns).saturating_mul(CALLS_PER_TURN),
            requested: requested.to_owned(),
            calls: HashSet::new(),
            streamed_by_item: HashMap::new(),
            last_streamed_item: None,
            emitted: false,
            answer: None,
            preserved_text: String::new(),
            non_presentation_after_msg: false,
            errored,
            open_code_frames: HashSet::new(),
            code_frame_ids: HashSet::new(),
            wrapped_mcp: false,
            native_commands: HashSet::new(),
            native_command_count: 0,
            thread_totals: None,
            turn_completed: false,
            #[cfg(test)]
            seen: Vec::new(),
        }
    }

    fn emit_delta(
        &mut self,
        item_id: &str,
        delta: &str,
        on_text: &(dyn Fn(&str) + Sync),
        clock: &mut metering::Clock,
    ) {
        if delta.is_empty() {
            return;
        }
        let before = self
            .streamed_by_item
            .entry(item_id.to_owned())
            .or_default();
        let sep = if before.is_empty() && self.emitted {
            "\n\n"
        } else {
            ""
        };
        before.push_str(delta);
        self.emitted = true;
        self.last_streamed_item = Some(item_id.to_owned());
        let piece = if sep.is_empty() {
            delta.to_owned()
        } else {
            format!("{sep}{delta}")
        };
        clock.text(&piece);
        on_text(&piece);
    }

    fn handle_agent_message_completed(
        &mut self,
        item: &Value,
        on_text: &(dyn Fn(&str) + Sync),
        clock: &mut metering::Clock,
    ) {
        let text = item["text"].as_str().unwrap_or("");
        let item_id = item["id"].as_str().unwrap_or("").to_owned();
        let before = self.streamed_by_item.entry(item_id).or_default();
        self.non_presentation_after_msg = false;
        if !text.is_empty() {
            self.answer = Some(text.to_owned());
        } else if !before.is_empty() {
            self.answer = Some(before.clone());
        } else {
            self.answer = Some(String::new());
        }
        if let Some(new) = text.strip_prefix(before.as_str()).filter(|s| !s.is_empty()) {
            let sep = if before.is_empty() && self.emitted {
                "\n\n"
            } else {
                ""
            };
            *before = text.to_owned();
            self.emitted = true;
            let piece = if sep.is_empty() {
                new.to_owned()
            } else {
                format!("{sep}{new}")
            };
            clock.text(&piece);
            on_text(&piece);
        }
    }

    fn handle_mcp_call(&mut self, item: &Value) -> Result<(), AssistantError> {
        let wrapped = !self.open_code_frames.is_empty();
        let (Some(SERVER_NAME), Some(id)) = (item["server"].as_str(), item["id"].as_str()) else {
            return Err(tool_use());
        };
        if self.code_frame_ids.contains(id) || (wrapped && id.trim().is_empty()) {
            return Err(tool_use());
        }
        self.calls.insert(id.to_owned());
        if self.calls.len() as u64 > self.max_calls {
            return Err(AssistantError::new(
                "max_turns",
                "Codex llegó al límite de pasos de la consulta",
            ));
        }
        let tool = item["tool"].as_str().unwrap_or("");
        if is_presentation_tool(tool) {
            if !self.non_presentation_after_msg {
                if let Some(prev) = self
                    .answer
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    self.preserved_text = prev.to_owned();
                }
            }
        } else {
            self.non_presentation_after_msg = true;
            self.preserved_text.clear();
            self.last_streamed_item = None;
        }
        if wrapped {
            self.wrapped_mcp = true;
        }
        Ok(())
    }

    fn handle_command_execution(
        &mut self,
        phase: &str,
        item: &Value,
        console_slot: &ConsoleSlot,
    ) -> Result<(), AssistantError> {
        let Some(access) = console_slot.current() else {
            return Err(tool_use());
        };
        if phase == "item/started" {
            access.mark_used();
        }
        let Some(id) = item["id"]
            .as_str()
            .filter(|id| !id.trim().is_empty() && id.len() <= 256)
        else {
            return Err(tool_use());
        };
        match phase {
            "item/started" => {
                if self.native_commands.len() >= 16 || self.native_commands.contains(id) {
                    return Err(tool_use());
                }
                if self.native_command_count >= self.max_calls {
                    return Err(AssistantError::new(
                        "max_turns",
                        "Codex llegó al límite de pasos de la consulta",
                    ));
                }
                self.native_command_count += 1;
                self.native_commands.insert(id.to_owned());
                if !item["command"]
                    .as_str()
                    .is_some_and(|c| !c.trim().is_empty() && c.len() <= 32 * 1024)
                    || item
                        .get("cwd")
                        .filter(|v| !v.is_null())
                        .is_some_and(|v| {
                            !v.as_str()
                                .is_some_and(|cwd| !cwd.is_empty() && same_local_folder(cwd, access.folder()))
                        })
                {
                    return Err(tool_use());
                }
                Ok(())
            }
            "item/completed" => {
                access.closed(id);
                if !self.native_commands.remove(id) {
                    return Err(tool_use());
                }
                if item
                    .get("cwd")
                    .filter(|v| !v.is_null())
                    .is_some_and(|v| {
                        !v.as_str()
                            .is_some_and(|cwd| !cwd.is_empty() && same_local_folder(cwd, access.folder()))
                    })
                {
                    return Err(tool_use());
                }
                if item["command"]
                    .as_str()
                    .is_some_and(|c| c.is_empty() || c.len() > 32 * 1024)
                {
                    return Err(tool_use());
                }
                Ok(())
            }
            _ => Err(tool_use()),
        }
    }

    fn handle_code_frame(&mut self, phase: &str, item: &Value) -> Result<(), AssistantError> {
        const MAX_OPEN: usize = 16;
        const MAX_FRAMES: usize = 64;
        let Some(id) = item["id"]
            .as_str()
            .filter(|id| !id.trim().is_empty() && id.len() <= 256)
        else {
            return Err(tool_use());
        };
        if item.as_object().is_none_or(|o| o.len() != 3) || self.calls.contains(id) {
            return Err(tool_use());
        }
        match phase {
            "item/started"
                if self.open_code_frames.len() < MAX_OPEN
                    && self.code_frame_ids.len() < MAX_FRAMES
                    && self.code_frame_ids.insert(id.to_owned()) =>
            {
                self.open_code_frames.insert(id.to_owned());
                Ok(())
            }
            "item/completed" if self.open_code_frames.remove(id) => Ok(()),
            _ => Err(tool_use()),
        }
    }

    fn handle_item(
        &mut self,
        phase: &str,
        item: &Value,
        console_slot: &ConsoleSlot,
        on_text: &(dyn Fn(&str) + Sync),
        clock: &mut metering::Clock,
    ) -> Result<(), AssistantError> {
        match item["type"].as_str() {
            Some("userMessage" | "hookPrompt" | "reasoning" | "contextCompaction") => Ok(()),
            Some("error") => {
                self.errored = true;
                Ok(())
            }
            Some("agentMessage") => {
                if phase == "item/completed" {
                    self.handle_agent_message_completed(item, on_text, clock);
                }
                Ok(())
            }
            Some("mcpToolCall") => self.handle_mcp_call(item),
            Some("commandExecution") => self.handle_command_execution(phase, item, console_slot),
            Some("toolCall") if item["tool"] == "exec" => self.handle_code_frame(phase, item),
            _ => Err(tool_use()),
        }
    }

    fn finish_completed(&self) -> Result<NativeAnswer, AssistantError> {
        if !self.open_code_frames.is_empty()
            || !self.native_commands.is_empty()
            || (!self.code_frame_ids.is_empty() && !self.wrapped_mcp)
        {
            return Err(tool_use());
        }
        let fallback_streamed = self
            .last_streamed_item
            .as_deref()
            .and_then(|id| self.streamed_by_item.get(id))
            .map(String::as_str)
            .unwrap_or("");
        let raw = self.answer.as_deref().unwrap_or(fallback_streamed).trim();
        let text = merge_presentation_answer(&self.preserved_text, raw);
        if text.is_empty() {
            return Err(if self.errored {
                provider("Codex informó un error")
            } else {
                AssistantError::new("invalid_response", "Codex terminó sin dar una respuesta")
            });
        }
        Ok(NativeAnswer {
            text,
            model: self.requested.clone(),
            usage: self.thread_totals,
        })
    }
}

/// Handles a single JSON-RPC message during an active `turn/start` stream.
/// Returns `Ok(Some(answer))` when `turn/completed` succeeds, `Ok(None)` to keep streaming,
/// or `Err(err)` to interrupt and fail the turn.
fn process_turn_message(
    rpc: &mut AppServerRpc,
    console_slot: &ConsoleSlot,
    msg: &Value,
    thread_id: &str,
    turn_id: &str,
    state: &mut TurnState,
    req: &NativeRequest<'_>,
    cancel: &AtomicBool,
    on_text: &(dyn Fn(&str) + Sync),
    clock: &mut metering::Clock,
) -> Result<Option<NativeAnswer>, AssistantError> {
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // Ignore responses to `turn/interrupt` or other unsolicited response frames without a method.
        return Ok(None);
    };
    let params = &msg["params"];

    #[cfg(test)]
    {
        let mut shape = method.to_owned();
        if let Some(kind) = params["item"]["type"].as_str() {
            shape = format!("{shape}/{kind}");
        }
        if params["item"]["type"] == "mcpToolCall" {
            shape = format!("{shape}/{}", params["item"]["server"].as_str().unwrap_or("?"));
        }
        state.seen.push(shape);
    }

    // Server Requests (`id` AND `method` both present): ALWAYS fail-closed unless explicitly approved.
    if let Some(req_id) = msg.get("id") {
        let req_thread = params.get("threadId").and_then(Value::as_str);
        let req_turn = params.get("turnId").and_then(Value::as_str);
        let scope_ok = req_thread.is_none_or(|t| t == thread_id)
            && req_turn.is_none_or(|t| t == turn_id);

        match method {
            "item/commandExecution/requestApproval" => {
                if !scope_ok {
                    let _ = rpc.send_raw(&json!({
                        "id": req_id,
                        "result": { "decision": "decline" }
                    }));
                    return Ok(None);
                }
                let Some(access) = console_slot.current() else {
                    let _ = rpc.send_raw(&json!({
                        "id": req_id,
                        "result": { "decision": "decline" }
                    }));
                    return Err(tool_use());
                };
                access.mark_used();
                let cmd_ok = params["command"]
                    .as_str()
                    .filter(|c| !c.trim().is_empty() && c.len() <= 32 * 1024);
                let cwd_ok = params
                    .get("cwd")
                    .filter(|v| !v.is_null())
                    .is_none_or(|v| {
                        v.as_str()
                            .is_some_and(|cwd| !cwd.is_empty() && same_local_folder(cwd, access.folder()))
                    });
                let Some(cmd) = cmd_ok.filter(|_| cwd_ok) else {
                    let _ = rpc.send_raw(&json!({
                        "id": req_id,
                        "result": { "decision": "decline" }
                    }));
                    return Err(tool_use());
                };
                let decision = match console_slot.approve("Codex", cmd, access.folder(), cancel) {
                    Ok(()) => {
                        if let Some(id) = params["itemId"].as_str() {
                            access.opened(id);
                        }
                        "accept"
                    }
                    Err(_) => "decline",
                };
                req.idle.pulse();
                rpc.send_raw(&json!({
                    "id": req_id,
                    "result": { "decision": decision }
                }))
                .map_err(|_| provider("Codex terminó sin completar el turno"))?;
                return Ok(None);
            }
            "item/fileChange/requestApproval" => {
                let _ = rpc.send_raw(&json!({
                    "id": req_id,
                    "result": { "decision": "decline" }
                }));
                return Err(tool_use());
            }
            _ => {
                let _ = rpc.send_raw(&json!({
                    "id": req_id,
                    "error": { "code": -32601, "message": "declined" }
                }));
                return Err(tool_use());
            }
        }
    }

    // Notifications: filter out stale notifications for other threads.
    if let Some(ev_thread) = params.get("threadId").and_then(Value::as_str) {
        if ev_thread != thread_id {
            return Ok(None);
        }
    }

    if method == "turn/completed" {
        if params["turn"]["id"].as_str() != Some(turn_id) {
            return Ok(None);
        }
        return match params["turn"]["status"].as_str() {
            Some("completed") => {
                if !state.errored {
                    state.turn_completed = true;
                }
                state.finish_completed().map(Some)
            }
            Some("interrupted") => {
                if !state.errored {
                    state.turn_completed = true;
                }
                Err(if cancel.load(Ordering::SeqCst) {
                    AssistantError::new("cancelled", "cancelado")
                } else {
                    provider("Codex interrumpió el turno")
                })
            }
            Some("failed") => Err(rpc_error(&params["turn"]["error"])),
            _ => Err(provider("Codex terminó sin completar el turno")),
        };
    }

    if let Some(ev_turn) = params.get("turnId").and_then(Value::as_str) {
        if ev_turn != turn_id {
            return Ok(None);
        }
    }

    match method {
        "item/agentMessage/delta" => {
            if let Some(delta) = params["delta"].as_str() {
                let item_id = params["itemId"].as_str().unwrap_or("");
                req.idle.pulse();
                state.emit_delta(item_id, delta, on_text, clock);
            }
            Ok(None)
        }
        "item/started" | "item/completed" => {
            req.idle.pulse();
            state.handle_item(method, &params["item"], console_slot, on_text, clock)?;
            Ok(None)
        }
        "thread/tokenUsage/updated" => {
            if let Some(usage) = parse_app_server_usage(&params["tokenUsage"]["total"]) {
                state.thread_totals = Some(usage);
            }
            Ok(None)
        }
        "item/reasoning/textDelta"
        | "item/reasoning/summaryTextDelta"
        | "item/reasoning/summaryPartAdded"
        | "item/mcpToolCall/progress" => {
            req.idle.pulse();
            Ok(None)
        }
        "item/commandExecution/outputDelta" | "item/commandExecution/terminalInteraction" => {
            if console_slot.current().is_none() {
                return Err(tool_use());
            }
            req.idle.pulse();
            Ok(None)
        }
        "error" => {
            state.errored = true;
            Ok(None)
        }
        other if is_harmless_lifecycle_notification(other) => Ok(None),
        _ => Err(tool_use()),
    }
}

/// Briefly drains notifications after `turn/interrupt` on a clean `ToolOutcome::Ask` stop so
/// the `app-server` stdio stream is back at a synchronized turn boundary before re-parking.
/// Fails closed (returns `false`, evicting the worker) on timeout, disconnect, Esc, or server request.
fn drain_interrupted_turn(
    rpc: &mut AppServerRpc,
    thread_id: &str,
    turn_id: &str,
    req: &NativeRequest<'_>,
) -> bool {
    let deadline = Instant::now() + ASKED_DRAIN_CAP;
    loop {
        if !req.idle.is_asked_stop() {
            return false;
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        if left.is_zero() {
            return false;
        }
        match rpc.child.recv_line(left.min(POLL)) {
            Ok(raw) => {
                let raw = strip_eol(&raw);
                if raw.len() > MAX_LINE {
                    return false;
                }
                let Ok(msg) = serde_json::from_slice::<Value>(raw) else {
                    continue;
                };
                // Fail closed if the server asks for any approval/action during drain.
                if let (Some(req_id), Some(method)) = (msg.get("id"), msg.get("method").and_then(Value::as_str)) {
                    let reply = if matches!(method, "item/commandExecution/requestApproval" | "item/fileChange/requestApproval") {
                        json!({ "id": req_id, "result": { "decision": "decline" } })
                    } else {
                        json!({ "id": req_id, "error": { "code": -32601, "message": "declined" } })
                    };
                    let _ = rpc.send_raw(&reply);
                    return false;
                }
                if msg.get("method").and_then(Value::as_str) == Some("turn/completed") {
                    let params = &msg["params"];
                    let thread_ok = params.get("threadId").and_then(Value::as_str).is_none_or(|t| t == thread_id);
                    if thread_ok && params["turn"]["id"].as_str() == Some(turn_id) {
                        return matches!(params["turn"]["status"].as_str(), Some("interrupted" | "completed"));
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Runs one turn on a warm or freshly spawned `codex app-server --stdio` worker.
pub(super) fn run_pooled(
    cfg: RunConfig<'_>,
    req: &NativeRequest<'_>,
    cancel: &AtomicBool,
    on_text: &(dyn Fn(&str) + Sync),
    session: Option<&NativeSession>,
    clock: &mut metering::Clock,
) -> AppServerOutcome {
    if cancel.load(Ordering::SeqCst) {
        return AppServerOutcome::Error(AssistantError::new("cancelled", "cancelado"));
    }
    // Validate the turn's MCP config before touching the pool or spawning anything.
    if bridge(&req.mcp_config).is_none() {
        return AppServerOutcome::Error(provider(
            "Radar no pudo preparar las herramientas de AETHER para Codex",
        ));
    }
    let Some(bridge_exe) = bridge_exe_from_config(&req.mcp_config) else {
        return AppServerOutcome::FallbackToExec;
    };

    let console = session.and_then(|s| s.console.as_ref());
    let console_resumable = session.is_some_and(|s| s.console_resumable);
    // Strict non-resumable console turns keep the ephemeral `codex exec` path.
    if console.is_some() && !console_resumable {
        return AppServerOutcome::FallbackToExec;
    }

    let resume = match session.and_then(|s| s.resume.as_deref()) {
        Some(id) => match strict_uuid(id) {
            Some(valid) => Some(valid),
            None => {
                return AppServerOutcome::Error(provider(
                    "No se pudo reanudar la sesión guardada de Codex",
                ));
            }
        },
        None => None,
    };

    let workspace = console.map_or(cfg.workspace, |access| access.folder());
    let approval_policy = if console.is_some() {
        "on-request"
    } else {
        "never"
    };
    let ephemeral = session.is_none();

    let source = cfg
        .codex_home_source
        .map(Path::to_path_buf)
        .or_else(default_codex_home_source);
    let key = CodexWarmKey {
        program: cfg.program.to_path_buf(),
        prefix: cfg.prefix.to_vec(),
        workspace: workspace.to_path_buf(),
        console_folder: console.map(|a| a.folder().to_path_buf()),
        codex_home_source: source.clone(),
        auth_stamp: codex_auth_stamp(source.as_deref()),
        bridge_exe: bridge_exe.clone(),
    };

    // Snapshot `listed` before calling `turn_host.tools()` (which marks `TurnTools::listed = true`).
    // Restore it unless we actually reuse a worker whose persistent bridge already listed the exact
    // same tool catalog (`already_listed == true`).
    let prev_listed = cfg.listed.map(|f| f.load(Ordering::SeqCst));
    let current_sig = tools_signature(&cfg.turn_host.tools());

    let (mut worker, reused_worker, already_listed, catalog_drifted) =
        match take_warm_worker(&key, resume.as_deref(), &current_sig) {
            Some(taken) => {
                if taken.already_listed {
                    if let Some(flag) = cfg.listed {
                        flag.store(true, Ordering::SeqCst);
                    }
                } else if let (Some(flag), Some(prev)) = (cfg.listed, prev_listed) {
                    flag.store(prev, Ordering::SeqCst);
                }
                taken.worker.staged.renew();
                (taken.worker, true, taken.already_listed, taken.catalog_drifted)
            }
            None => {
                if let (Some(flag), Some(prev)) = (cfg.listed, prev_listed) {
                    flag.store(prev, Ordering::SeqCst);
                }
                let bridge_srv = match PersistentBridge::start() {
                    Ok(b) => b,
                    Err(_) => {
                        return AppServerOutcome::Error(provider(
                            "No se pudo abrir el puente MCP persistente para Codex",
                        ));
                    }
                };
                let tool_timeout = req.idle.limit().as_secs().max(WARM_TOOL_TIMEOUT_SECS);
                let staged = match StagedCodexHome::create(
                    source.as_deref(),
                    &bridge_exe,
                    bridge_srv.label(),
                    bridge_srv.token_path(),
                    console.is_some(),
                    tool_timeout,
                ) {
                    Ok(s) => s,
                    Err(e) => return AppServerOutcome::Error(e),
                };
                let child = match spawn_app_server_process(cfg.program, cfg.prefix, workspace, &staged) {
                    Ok(c) => c,
                    Err(Failure::Unsupported) => {
                        return AppServerOutcome::Error(AssistantError::new(
                            "unsupported",
                            "El asistente necesita compatibilidad con objetos de trabajo de Windows, que no está disponible aquí",
                        ));
                    }
                    Err(_) => return AppServerOutcome::FallbackToExec,
                };
                let mut fresh = CodexWarmWorker {
                    key,
                    rpc: AppServerRpc {
                        child,
                        next_id: 1,
                        live_threads: HashMap::new(),
                    },
                    bridge: bridge_srv,
                    console_slot: Arc::new(ConsoleSlot::new()),
                    staged,
                    tools_sig: Vec::new(),
                    prewarmed: false,
                    sessions: 0,
                    idle_since: Instant::now(),
                };
                // Attach turn host during initialize in case a Codex version eagerly calls `tools/list`.
                let init_deadline = Instant::now()
                    + req
                        .idle
                        .remaining()
                        .min(Duration::from_secs(STARTUP_TIMEOUT_SECS));
                let init_result = {
                    let _arm = fresh.bridge.attach(cfg.turn_host.clone());
                    initialize_worker(&mut fresh.rpc, cancel, init_deadline)
                };
                if let Err(outcome) = init_result {
                    drop(fresh);
                    if req.idle.remaining().is_zero() {
                        return AppServerOutcome::Error(AssistantError::new(
                            "timeout",
                            "Codex no terminó a tiempo",
                        ));
                    }
                    return outcome;
                }
                (fresh, false, false, false)
            }
        };

    if std::env::var_os("AETHER_PERF_PROVIDER").is_some() {
        println!("PERF codex reused_worker={reused_worker}");
    }

    let previous = session
        .and_then(|s| cfg.counters.take(resume.as_deref()?, s.meter_scope, cfg.model));

    // Attach this turn's `ToolHost` and `ConsoleSlot` via RAII guards that always reset to `None`
    // before the worker can ever be parked (including during panic unwind).
    let attached_host: Arc<dyn ToolHost + Send + Sync> = if catalog_drifted {
        CatalogAwareHost::new(cfg.turn_host, true)
    } else {
        cfg.turn_host
    };
    let mut asked_drained = false;
    let outcome: Result<NativeAnswer, AssistantError> = {
        let _turn_guard = worker.bridge.attach(attached_host);
        let _console_guard = worker.console_slot.attach(console.cloned());
        let rpc = &mut worker.rpc;
        let console_slot = &worker.console_slot;
        let staged = &worker.staged;

        (|| -> Result<NativeAnswer, AssistantError> {
            let mut buffered_events = Vec::new();
            let mut errored = false;

            let thread_id: String = match resume.as_deref() {
                Some(id) if rpc.live_threads.contains_key(id) => {
                    // Same-thread fast path: skip both `thread/start` and `thread/resume`.
                    if let Some(s) = session {
                        s.observe(id);
                    }
                    clock.sent();
                    clock.acknowledged();
                    id.to_owned()
                }
                Some(id) => {
                    staged.stage_resume_rollout(source.as_deref(), id);
                    let mut params = json!({
                        "threadId": id,
                        "excludeTurns": true,
                        "cwd": workspace.to_string_lossy(),
                        "sandbox": "read-only",
                        "approvalPolicy": approval_policy,
                    });
                    if cfg.model != DEFAULT_MODEL {
                        params["model"] = json!(cfg.model);
                    }
                    if let Some(effort) = cfg.effort {
                        params["config"] = json!({ "model_reasoning_effort": effort });
                    }
                    clock.sent();
                    let req_id = rpc
                        .send_request("thread/resume", params)
                        .map_err(|_| provider("Codex terminó con un error"))?;
                    let resp =
                        wait_rpc_response(rpc, req_id, req, cancel, &mut errored, None)?;
                    if let Some(err) = resp.get("error") {
                        return Err(rpc_error(err));
                    }
                    let returned = resp["result"]["thread"]["id"]
                        .as_str()
                        .and_then(strict_uuid);
                    if returned.as_deref() != Some(id) {
                        return Err(provider(
                            "No se pudo reanudar la sesión guardada de Codex",
                        ));
                    }
                    if let Some(s) = session {
                        s.observe(id);
                    }
                    clock.acknowledged();
                    rpc.live_threads.insert(id.to_owned(), cfg.effort.map(str::to_owned));
                    id.to_owned()
                }
                None => {
                    let mut params = json!({
                        "cwd": workspace.to_string_lossy(),
                        "sandbox": "read-only",
                        "approvalPolicy": approval_policy,
                        "ephemeral": ephemeral,
                    });
                    if cfg.model != DEFAULT_MODEL {
                        params["model"] = json!(cfg.model);
                    }
                    if let Some(effort) = cfg.effort {
                        params["config"] = json!({ "model_reasoning_effort": effort });
                    }
                    let req_id = rpc
                        .send_request("thread/start", params)
                        .map_err(|_| provider("Codex terminó con un error"))?;
                    let resp =
                        wait_rpc_response(rpc, req_id, req, cancel, &mut errored, None)?;
                    if let Some(err) = resp.get("error") {
                        return Err(rpc_error(err));
                    }
                    let Some(tid) = resp["result"]["thread"]["id"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                    else {
                        return Err(provider("Codex no devolvió un threadId válido"));
                    };
                    if let Some(s) = session {
                        if let Some(uuid) = strict_uuid(tid) {
                            s.observe(&uuid);
                        }
                    }
                    if !ephemeral {
                        rpc.live_threads.insert(tid.to_owned(), cfg.effort.map(str::to_owned));
                    }
                    clock.sent();
                    tid.to_owned()
                }
            };

            let mut input_items = vec![json!({ "type": "text", "text": cfg.input })];
            for path in cfg.images {
                input_items.push(json!({
                    "type": "localImage",
                    "path": path.to_string_lossy(),
                }));
            }
            let mut turn_params = json!({
                "threadId": thread_id,
                "input": input_items,
                "cwd": workspace.to_string_lossy(),
                "approvalPolicy": approval_policy,
                "sandboxPolicy": { "type": "readOnly" },
                "summary": "none",
            });
            if cfg.model != DEFAULT_MODEL {
                turn_params["model"] = json!(cfg.model);
            }
            let had_prev_effort = rpc
                .live_threads
                .get(&thread_id)
                .is_some_and(Option::is_some);
            let effective_turn_effort = match cfg.effort {
                Some(effort) => Some(effort),
                None if had_prev_effort => {
                    // `turn/start`'s `effort` persists on subsequent turns of the same thread;
                    // when a later turn omits `effort` (e.g. a `deep` turn after a routine `low` turn),
                    // explicitly restore the model's default effort instead of staying stuck at `low`.
                    // Match `engine.rs::routine_turn_effort`: models with empty `efforts_for` (such as
                    // `gpt-6.3-astra` or newly discovered `models_cache.json` entries) fall back to
                    // `"medium"`, while models with declared effort lists keep strict validation.
                    crate::assistant::models::default_effort("openai", cfg.model)
                        .or_else(|| crate::assistant::models::find_effort("openai", cfg.model, "medium"))
                        .or_else(|| crate::assistant::models::efforts_for("openai", cfg.model).is_empty().then_some("medium"))
                }
                None => None,
            };
            if let Some(effort) = effective_turn_effort {
                turn_params["effort"] = json!(effort);
            }
            if let Some(slot) = rpc.live_threads.get_mut(&thread_id) {
                match cfg.effort {
                    Some(effort) => *slot = Some(effort.to_owned()),
                    None if effective_turn_effort.is_some() => *slot = None,
                    None => {}
                }
            }

            let turn_req_id = rpc
                .send_request("turn/start", turn_params)
                .map_err(|_| provider("Codex terminó con un error"))?;
            let turn_resp = wait_rpc_response(
                rpc,
                turn_req_id,
                req,
                cancel,
                &mut errored,
                Some(&mut buffered_events),
            )?;
            if let Some(err) = turn_resp.get("error") {
                return Err(rpc_error(err));
            }
            let Some(turn_id) = turn_resp["result"]["turn"]["id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
            else {
                return Err(provider("Codex no devolvió un turnId válido"));
            };

            let mut state = TurnState::new(req.max_turns, cfg.model, errored);
            let mut turn_outcome: Option<Result<NativeAnswer, AssistantError>> = None;

            for msg in buffered_events {
                match process_turn_message(
                    rpc,
                    console_slot,
                    &msg,
                    &thread_id,
                    &turn_id,
                    &mut state,
                    req,
                    cancel,
                    on_text,
                    clock,
                ) {
                    Ok(Some(ans)) => {
                        turn_outcome = Some(Ok(ans));
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        rpc.interrupt(&thread_id, &turn_id);
                        turn_outcome = Some(Err(err));
                        break;
                    }
                }
            }

            let final_result = match turn_outcome {
                Some(res) => {
                    if matches!(&res, Err(e) if e.code == "cancelled")
                        && !state.errored
                        && state.turn_completed
                        && cancel.load(Ordering::SeqCst)
                        && req.idle.is_asked_stop()
                        && state.native_commands.is_empty()
                    {
                        asked_drained = true;
                        req.idle.mark_asked_drained();
                    }
                    res
                }
                None => loop {
                    if cancel.load(Ordering::SeqCst) {
                        rpc.interrupt(&thread_id, &turn_id);
                        if !state.errored && req.idle.is_asked_stop() && state.native_commands.is_empty() {
                            asked_drained = drain_interrupted_turn(rpc, &thread_id, &turn_id, req);
                            if asked_drained {
                                req.idle.mark_asked_drained();
                            }
                        }
                        break Err(AssistantError::new("cancelled", "cancelado"));
                    }
                    let left = req.idle.remaining();
                    if left.is_zero() {
                        rpc.interrupt(&thread_id, &turn_id);
                        break Err(AssistantError::new("timeout", "Codex no terminó a tiempo"));
                    }
                    match rpc.child.recv_line(left.min(POLL)) {
                        Ok(raw) => {
                            let raw = strip_eol(&raw);
                            if raw.len() > MAX_LINE {
                                rpc.interrupt(&thread_id, &turn_id);
                                break Err(provider("Codex envió una línea demasiado larga"));
                            }
                            let Ok(msg) = serde_json::from_slice::<Value>(raw) else {
                                continue;
                            };
                            match process_turn_message(
                                rpc,
                                console_slot,
                                &msg,
                                &thread_id,
                                &turn_id,
                                &mut state,
                                req,
                                cancel,
                                on_text,
                                clock,
                            ) {
                                Ok(Some(ans)) => break Ok(ans),
                                Ok(None) => {}
                                Err(err) => {
                                    if err.code == "cancelled"
                                        && !state.errored
                                        && state.turn_completed
                                        && cancel.load(Ordering::SeqCst)
                                        && req.idle.is_asked_stop()
                                        && state.native_commands.is_empty()
                                    {
                                        asked_drained = true;
                                        req.idle.mark_asked_drained();
                                    } else {
                                        rpc.interrupt(&thread_id, &turn_id);
                                    }
                                    break Err(err);
                                }
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => {
                            break Err(provider("Codex terminó sin completar el turno"));
                        }
                    }
                },
            };

            // Unsubscribe non-resumable ephemeral threads (e.g. scoped observations / run_native)
            // so their per-thread MCP bridge relays do not accumulate on the warm app-server.
            if ephemeral && ((final_result.is_ok() && !cancel.load(Ordering::SeqCst)) || (asked_drained && req.idle.is_asked_stop())) {
                let _ = rpc.send_request("thread/unsubscribe", json!({ "threadId": thread_id }));
            }

            #[cfg(test)]
            {
                *cfg.trace.lock().unwrap_or_else(|e| e.into_inner()) =
                    std::mem::take(&mut state.seen);
            }
            final_result
        })()
    };

    // Guards have dropped: both `TurnSlot` and `ConsoleSlot` are now guaranteed `None`.
    let listed_sig = worker.bridge.slot().known_tools_sig();
    if !listed_sig.is_empty() {
        worker.tools_sig = listed_sig;
    } else if already_listed && !current_sig.is_empty() {
        worker.tools_sig = current_sig;
    }
    worker.prewarmed = false;

    let graceful_ask = cancel.load(Ordering::SeqCst) && asked_drained && req.idle.is_asked_stop();
    let reusable = (outcome.is_ok() || graceful_ask)
        && (!cancel.load(Ordering::SeqCst) || graceful_ask)
        && worker.sessions + 1 < WARM_MAX_SESSIONS
        && worker.rpc.child.is_alive()
        && worker.bridge.slot().in_flight() == 0
        && worker.bridge.slot().listed_ever()
        && worker.bridge.reach().authenticated()
        && worker.console_slot.current().is_none()
        && !worker.tools_sig.is_empty();

    if reusable {
        worker.sessions += 1;
        park_warm_worker(worker);
    } else {
        drop(worker);
    }

    match outcome {
        Ok(mut answer) => {
            let mut totals = answer.usage.map(metering::checked);
            if let Some(s) = session {
                if let (Some(id), Some(snapshot)) = (s.observed(), totals) {
                    cfg.counters.remember(id, s.meter_scope, cfg.model, snapshot);
                } else if resume.is_some() {
                    totals = None;
                }
            }
            let inferred = if resume.is_none() {
                totals
            } else {
                totals
                    .zip(previous)
                    .map(|(now, old)| metering::difference(now, old))
            };
            answer.usage = metering::prefer_turn(None, inferred);
            AppServerOutcome::Done(answer)
        }
        Err(e) => AppServerOutcome::Error(e),
    }
}

/// Synchronously prewarms one non-console `codex app-server --stdio` worker (`initialize`/`initialized` only,
/// zero `thread/start`, zero `turn/start`, zero API quota consumption).
#[allow(dead_code)]
pub(super) fn prewarm_codex_worker_sync(
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    bridge_exe: PathBuf,
    codex_home_source: Option<PathBuf>,
) -> bool {
    if std::fs::create_dir_all(&workspace).is_err() {
        return false;
    }
    let source = codex_home_source.or_else(default_codex_home_source);
    let key = CodexWarmKey {
        program: program.clone(),
        prefix: prefix.clone(),
        workspace: workspace.clone(),
        console_folder: None,
        codex_home_source: source.clone(),
        auth_stamp: codex_auth_stamp(source.as_deref()),
        bridge_exe: bridge_exe.clone(),
    };
    {
        let mut guard = codex_warm_pool()
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard
            .iter_mut()
            .any(|w| w.key == key && worker_still_usable(w))
        {
            return true;
        }
    }
    let Ok(bridge_srv) = PersistentBridge::start() else {
        return false;
    };
    let Ok(staged) = StagedCodexHome::create(
        source.as_deref(),
        &bridge_exe,
        bridge_srv.label(),
        bridge_srv.token_path(),
        false,
        WARM_TOOL_TIMEOUT_SECS,
    ) else {
        return false;
    };
    let Ok(child) = spawn_app_server_process(&program, &prefix, &workspace, &staged) else {
        return false;
    };
    let mut worker = CodexWarmWorker {
        key,
        rpc: AppServerRpc {
            child,
            next_id: 1,
            live_threads: HashMap::new(),
        },
        bridge: bridge_srv,
        console_slot: Arc::new(ConsoleSlot::new()),
        staged,
        tools_sig: Vec::new(),
        prewarmed: true,
        sessions: 0,
        idle_since: Instant::now(),
    };
    let cancel = AtomicBool::new(false);
    if initialize_worker(&mut worker.rpc, &cancel, Instant::now() + PREWARM_INIT_TIMEOUT).is_err() {
        return false;
    }
    if !worker.rpc.child.is_alive() || worker.bridge.reach().authenticated() {
        // Do not park a worker that already connected to the bridge while no turn host was attached.
        return false;
    }
    park_warm_worker(worker);
    true
}

/// Non-blocking background prewarm for the default Codex `app-server` worker.
/// Runs `initialize`/`initialized` only (zero API quota). Strict no-op under `#[cfg(test)]`.
#[allow(dead_code)]
pub(crate) fn prewarm_codex_worker(bridge_exe: PathBuf) {
    #[cfg(test)]
    {
        let _ = bridge_exe;
    }
    #[cfg(not(test))]
    {
        let host = crate::assistant::availability::Host::current();
        if crate::assistant::availability::openai(&host)
            != crate::assistant::availability::Availability::Ready
        {
            return;
        }
        let program = crate::assistant::availability::locate("codex", &host)
            .map(crate::assistant_codex::resolve_native_codex)
            .unwrap_or_else(|| PathBuf::from("codex"));
        let workspace = crate::assistant::provider_workspace("codex");
        if CODEX_PREWARM_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        struct PrewarmGuard;
        impl Drop for PrewarmGuard {
            fn drop(&mut self) {
                CODEX_PREWARM_IN_FLIGHT.store(false, Ordering::Release);
            }
        }
        let guard = PrewarmGuard;
        let _ = std::thread::Builder::new()
            .name("aether-codex-prewarm".into())
            .spawn(move || {
                let _guard = guard;
                let _ = prewarm_codex_worker_sync(program, Vec::new(), workspace, bridge_exe, None);
            });
    }
}
