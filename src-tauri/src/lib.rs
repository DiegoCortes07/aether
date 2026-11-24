pub mod agent_digest;
pub mod agent_feed;
pub mod adapters;
pub mod aether;
pub mod away;
pub mod assistant;
pub mod assistant_agy;
pub mod assistant_claude;
pub mod assistant_codex;
pub mod assistant_deepseek;
pub mod assistant_opencode;
pub mod assistant_anthropic_api;
pub mod assistant_openai_api;
pub mod agy_session;
pub mod agy_watcher;
pub mod native_transcript;
pub mod session_timeline;
pub mod opencode_process;
pub mod opencode_transcript;
pub mod opencode_session;
pub mod opencode_watcher;
pub mod codex_usage;
pub mod deepseek_balance;
mod engram;
pub mod deepseek_usage;
pub mod offline;
pub mod observer;
pub mod file_diff;
pub mod codex_watcher;
pub mod agy_usage;
pub mod backfill;
pub mod opencode_usage;
pub mod claude_origin;
pub mod claude_oauth_usage;
pub mod collector;
pub mod console_link;
pub mod jarvis;
pub mod linefeed;
pub mod model;
pub mod monitor;
pub mod notify;
pub mod persistence;
pub mod pi_live;
pub mod pi_session;
pub mod pi_watcher;
pub mod pi_transcript;
pub mod store;
pub mod tailer;
pub mod terminal;
pub mod timeutil;
pub mod transcript;
pub mod tray;
mod tui;
pub mod usage;
pub mod verify;

use model::AgentEvent;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use store::EventStore;
use usage::{ClaudeStatusSink, ClaudeUsageStatus, PlanUsage, UsageSink, UsageStore};
use tauri::{Emitter, Manager};

const RING_CAPACITY: usize = 5000;

// Preserve the existing entry point for callers sharing the desktop event path.
pub use observer::event_sink;

use observer::runtime::NativeWorkers;

struct AppState {
    store: Arc<EventStore>,
    usage: Arc<UsageStore>,
    claude_usage_status: Arc<Mutex<ClaudeUsageStatus>>,
    opencode_usage: Arc<Mutex<opencode_usage::Report>>,
    /// DeepSeek spend read from the Gentle Shell session files (see `deepseek_usage`).
    deepseek_usage: Arc<deepseek_usage::Reader>,
    /// Remaining DeepSeek balance; the API key lives in the OS credential store and never reaches the UI.
    deepseek_balance: Arc<deepseek_balance::Service>,
    /// What AETHER's own model turns spent with DeepSeek (kept apart from the Gentle Shell sessions' spend).
    aether_spend: Arc<assistant_deepseek::SpendLog>,
    /// The collector address, or the fixed `observer::startup::OBSERVED_ELSEWHERE` text when another process owns capture.
    collector_addr: String,
    /// Retained listener owner; exit signals stop but never waits for active HTTP handlers. `None` when observed elsewhere.
    collector: Option<collector::Collector>,
    /// Owned readers signal on exit/drop, never join on the GUI or exit helper.
    readers: Option<[observer::ReaderWorker; 2]>,
    native: Mutex<Option<NativeWorkers>>,
    /// Capture ownership of the app-data root; released only after the native workers are joined.
    ownership: Mutex<Option<observer::ownership::Guard>>,
    /// False when another process owns capture; backfill then refuses (it would write through the live sink).
    owns_capture: bool,
    /// Fixed at setup: owner, client (another process captures) or unguarded (no ownership guard).
    observer_mode: observer::status_view::Mode,
    /// Fixed at setup: how startup reached the mode (launched, joined, fallback with its reason, disabled); `None` without a data root.
    observer_launch: Option<observer::status_view::Launch>,
    /// Client mode only: the observer's latest self-reported facts (`Status`), last known.
    #[cfg(windows)]
    observer_facts: Arc<Mutex<Option<observer::status_view::ObserverFacts>>>,
    /// Remembers the last `observer://status` view so an unchanged one is not emitted again.
    observer_dedupe: observer::status_view::Dedupe,
    /// Client mode only: the mirror of another process's observer; stopped early, joined off the UI thread on exit.
    #[cfg(windows)]
    mirror: Mutex<Option<observer::mirror::Client>>,
    /// Latest mirror report; read by `observer_view`.
    #[cfg(windows)]
    mirror_report: Arc<Mutex<Option<observer::mirror::Report>>>,
    /// Client mode only: the desktop's own Codex/AGY/OAuth usage producers (owner mode keeps them in `native`).
    #[cfg(windows)]
    usage_workers: Mutex<Option<observer::capture::UsageWorkers>>,
    /// Client mode only: merges the observer's newer usage snapshots; stopped early, joined off the UI thread on exit.
    #[cfg(windows)]
    usage_mirror: Mutex<Option<observer::mirror::UsageMirror>>,
    assistant: Arc<assistant::Assistant>,
    /// Session records and project memory across restarts; `None` when the database could not be opened.
    memory: Option<Arc<persistence::Memory>>,
    /// Open anomaly alerts, so a window that opens later can show what is already wrong.
    monitor: Arc<monitor::Monitor>,
    /// Studies monitor alerts on its own when the user allowed it; keeps the latest notes.
    jarvis: Arc<jarvis::Jarvis>,
    /// The conversation with AETHER (its own screen).
    aether: Arc<aether::Aether>,
    /// Native toasts for the alerts that need the user.
    notifier: Arc<notify::Notifier>,
    /// What happened since this run started, for the "while you were away" summary.
    away: Arc<away::AwayLog>,
    /// Notices the end of a turn and fixes the baseline of enabled projects (only the ones the user confirmed).
    verify: Arc<verify::Verify>,
    /// The projects the user enabled for verification, in memory (the `Enabled` predicate reads it without I/O).
    verify_config: Arc<verify::config::Config>,
    /// Runs one verification at a time; `None` without a local database, so nothing can ever run.
    verify_scheduler: Option<Arc<verify::scheduler::Scheduler>>,
    /// Connects to the persistent terminal host on first use; closing Radar only detaches.
    terminal: Arc<terminal::client::TerminalClient>,
    /// Kept so hosted sessions can ask for their earlier history (see `replay_hosted`).
    pi: Arc<pi_watcher::PiWatcher>,
    agy: Arc<agy_watcher::AgyWatcher>,
    /// The sink the live path uses (store + `agent-event`) and the transcript follower, for `backfill_session`.
    sink: collector::Sink,
    tailer: Arc<tailer::Tailer>,
}

/// Replayed history is pushed after the live events of the ring buffer: keep it to half of the
/// ring so loading a long session can never push every live event out.
const BACKFILL_EVENTS: usize = RING_CAPACITY / 2;

/// Radar session ids linked to hosted terminals (running or exited).
pub fn linked_session_ids(list: &[terminal::protocol::SessionInfo]) -> Vec<String> {
    list.iter().filter_map(|s| s.linked_session_id.clone()).filter(|id| !id.is_empty()).collect()
}

/// The hosted terminal linked to a Radar session id: a running one first, else the latest started.
pub fn hosted_id_for(list: &[terminal::protocol::SessionInfo], session_id: &str) -> Option<String> {
    if session_id.is_empty() {
        return None;
    }
    let linked = list.iter().filter(|s| s.linked_session_id.as_deref() == Some(session_id));
    linked
        .max_by_key(|s| (s.alive, s.started_ms))
        .map(|s| s.id.clone())
}

/// A hosted Gentle Shell or Antigravity session that kept running while Radar was closed has a
/// session file older than the watcher: ask the watcher to replay its earlier lines once.
fn replay_hosted(pi: &pi_watcher::PiWatcher, agy: &agy_watcher::AgyWatcher, list: &[terminal::protocol::SessionInfo]) {
    let ids = linked_session_ids(list);
    if !ids.is_empty() {
        pi.replay_history(ids.clone());
        agy.replay_history(ids);
    }
}

/// True when connected or when an existing host authenticates with the expected identity.
/// Never starts a host, so opening Radar does not create one by itself.
fn host_running(client: &terminal::client::TerminalClient, base: &std::path::Path) -> bool {
    if client.host_pid().is_some() {
        return true;
    }
    let Some(info) = terminal::protocol::read_host_info(&terminal::host_file(base)) else { return false };
    terminal::client::probe_host(&info)
}

#[tauri::command]
async fn term_host_running(state: tauri::State<'_, AppState>) -> Result<bool, ()> {
    let client = state.terminal.clone();
    tauri::async_runtime::spawn_blocking(move || host_running(&client, &terminal::base_dir()))
        .await
        .map_err(|_| ())
}

/// `term_list` plus the history replay for hosted sessions (T5). A separate name because every
/// `#[tauri::command]` exports a crate-wide macro named after it; the UI lists through this one.
#[tauri::command]
async fn term_sessions(state: tauri::State<'_, AppState>) -> Result<Vec<terminal::protocol::SessionInfo>, terminal::protocol::TermError> {
    let client = state.terminal.clone();
    let list = tauri::async_runtime::spawn_blocking(move || client.list())
        .await
        .map_err(|_| terminal::protocol::TermError::internal())??;
    replay_hosted(&state.pi, &state.agy, &list);
    Ok(list)
}

#[tauri::command]
async fn pi_session_list() -> Result<Vec<pi_transcript::Session>, String> {
    tauri::async_runtime::spawn_blocking(|| pi_transcript::TranscriptStore::default_roots().list()).await.map_err(|_| "session list failed".to_string())?
}

#[tauri::command]
async fn pi_session_read(session_id: String, cursor: Option<pi_transcript::Cursor>, page_chars: Option<usize>) -> Result<pi_transcript::Page, String> {
    tauri::async_runtime::spawn_blocking(move || pi_transcript::TranscriptStore::default_roots().read(&session_id, cursor, page_chars.unwrap_or(4000).clamp(1, 16384))).await.map_err(|_| "session read failed".to_string())?
}

#[tauri::command]
fn assistant_status(state: tauri::State<AppState>) -> assistant::Status {
    state.assistant.status()
}

#[tauri::command]
fn assistant_projects(state: tauri::State<AppState>) -> Vec<assistant::ProjectInfo> {
    state.assistant.projects()
}

#[tauri::command]
fn assistant_documents(project: String, state: tauri::State<AppState>) -> Result<Vec<assistant::DocInfo>, assistant::AssistantError> {
    state.assistant.documents(&project)
}

/// Shows the exact text a request would share. Never contacts the provider.
#[tauri::command]
fn assistant_preview(req: assistant::Request, state: tauri::State<AppState>) -> Result<assistant::Preview, assistant::AssistantError> {
    state.assistant.preview(&req)
}

/// The provider call blocks for seconds, so it runs off the async executor.
#[tauri::command]
async fn assistant_ask(req: assistant::Request, state: tauri::State<'_, AppState>) -> Result<assistant::Response, assistant::AssistantError> {
    let assistant = state.assistant.clone();
    tauri::async_runtime::spawn_blocking(move || assistant.ask(&req))
        .await
        .map_err(|_| assistant::AssistantError::new("provider", "The assistant stopped unexpectedly"))?
}

#[tauri::command]
fn assistant_cancel(state: tauri::State<AppState>) -> bool {
    state.assistant.cancel()
}

/// Loads the history of a Claude session that Radar was not watching (see `backfill`). Reads
/// files, so it runs off the async executor. Safe to call again: it only adds what is missing.
#[tauri::command]
async fn backfill_session(session_id: String, state: tauri::State<'_, AppState>) -> Result<backfill::Outcome, backfill::BackfillError> {
    observer::startup::require_owner(state.owns_capture)?;
    let (store, sink, tailer) = (state.store.clone(), state.sink.clone(), state.tailer.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let limits = backfill::Limits { events: BACKFILL_EVENTS.min(backfill::MAX_EVENTS), ..backfill::Limits::default() };
        backfill::run(&session_id, &tailer, &store, &sink, &limits)
    })
    .await
    .map_err(|_| backfill::BackfillError::internal())?
}

#[tauri::command]
fn get_recent(state: tauri::State<AppState>) -> Vec<AgentEvent> {
    state.store.snapshot()
}

/// Latest plan usage (5-hour and weekly windows) per agent that has reported any.
#[tauri::command]
fn get_usage(state: tauri::State<AppState>) -> Vec<PlanUsage> {
    state.usage.all()
}

/// Connection state is not quota: startup has no observation and no invented windows.
#[tauri::command]
fn get_claude_usage_status(state: tauri::State<AppState>) -> ClaudeUsageStatus {
    state.claude_usage_status.lock().unwrap().clone()
}

/// DeepSeek tokens and USD spent since `since_ms` (the UI passes its local midnight). Reads files, so it
/// runs off the main thread.
#[tauri::command(async)]
fn get_deepseek_usage(state: tauri::State<AppState>, since_ms: u64) -> deepseek_usage::Report {
    deepseek_usage::Report {
        spend: state.deepseek_usage.since(since_ms),
        aether: state.aether_spend.snapshot(since_ms),
        providers: state.aether_spend.usage_log().by_provider(since_ms),
    }
}

/// Which engine AETHER thinks with, whether it may fall back, and who answers right now.
#[tauri::command]
fn aether_engine_get(state: tauri::State<AppState>) -> assistant::engine::EngineInfo {
    state.assistant.engine_info()
}

/// Latest backend chat timing only; no prompt, response, credential or project content.
#[tauri::command]
fn aether_latency(state: tauri::State<AppState>) -> Option<aether::latency::TurnLatency> {
    state.aether.latency()
}

/// Chooses the engine ("auto", "deepseek" or "agy") and the fallback; the change is audited.
#[tauri::command]
fn aether_engine_set(state: tauri::State<AppState>, engine: String, fallback: bool) -> Result<assistant::engine::EngineInfo, String> {
    state.assistant.set_engine(&engine, fallback, deepseek_balance::now_ms())
}

/// Whether a DeepSeek API key is stored. The key itself is never sent to the window.
#[tauri::command]
fn deepseek_key_status(state: tauri::State<AppState>) -> bool {
    state.deepseek_balance.configured()
}

#[tauri::command]
fn deepseek_key_set(state: tauri::State<AppState>, key: String) -> Result<(), String> {
    state.deepseek_balance.set_key(&key)
}

#[tauri::command]
fn deepseek_key_clear(state: tauri::State<AppState>) -> Result<(), String> {
    state.deepseek_balance.clear_key()
}

/// Whether a direct API key (`anthropic` / `openai`) is stored in Windows Credential Manager or process env.
/// The key itself is never returned to the window.
#[tauri::command]
fn api_key_status(provider: String) -> Result<bool, String> {
    let engine = assistant::api::Engine::from_key_target(&provider).ok_or_else(|| "Proveedor desconocido".to_owned())?;
    let store = engine.os_key_store();
    let in_store = matches!(deepseek_balance::KeyStore::get(&store), Ok(Some(_)));
    let in_env = std::env::var(engine.key_env()).ok().is_some_and(|v| !v.trim().is_empty());
    Ok(in_store || in_env)
}

#[tauri::command]
fn api_key_set(provider: String, key: String) -> Result<(), String> {
    let engine = assistant::api::Engine::from_key_target(&provider).ok_or_else(|| "Proveedor desconocido".to_owned())?;
    let validated = deepseek_balance::validate_key(&key)?;
    let store = engine.os_key_store();
    deepseek_balance::KeyStore::set(&store, &validated)
}

#[tauri::command]
fn api_key_clear(provider: String) -> Result<(), String> {
    let engine = assistant::api::Engine::from_key_target(&provider).ok_or_else(|| "Proveedor desconocido".to_owned())?;
    let store = engine.os_key_store();
    deepseek_balance::KeyStore::clear(&store)
}

/// Remaining DeepSeek balance. `refresh` skips the short cache (a click, not the background poll).
#[tauri::command(async)]
fn get_deepseek_balance(state: tauri::State<AppState>, refresh: bool) -> deepseek_balance::Report {
    offline::guarded_balance(offline::enabled(), &state.deepseek_balance, deepseek_balance::now_ms(), refresh)
}

/// What one file of a session's project changed against git HEAD (read only; see `file_diff`).
#[tauri::command(async)]
fn file_diff(state: tauri::State<AppState>, project: String, path: String) -> Result<file_diff::FileDiff, String> {
    file_diff::allowed_project(&project, &observed_projects(&state))?;
    file_diff::diff(&aether::workspace::SystemRunner, &project, &path)
}

/// Opens a file of the project in VS Code at `line` (the path is checked to be inside the project).
#[tauri::command(async)]
fn open_in_editor(state: tauri::State<AppState>, project: String, path: String, line: Option<u32>) -> Result<(), String> {
    file_diff::allowed_project(&project, &observed_projects(&state))?;
    file_diff::open_in_editor(&project, &path, line)
}

/// The projects Radar has seen in agent events: the only folders the file commands accept from the window.
fn observed_projects(state: &AppState) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    state.store.snapshot().into_iter().filter_map(|e| e.project).filter(|p| seen.insert(p.clone())).collect()
}

#[tauri::command]
fn get_opencode_usage(state: tauri::State<AppState>) -> opencode_usage::Report {
    state.opencode_usage.lock().unwrap().clone()
}

/// The current observation coverage (`observer::status_view` documents the shape).
fn observer_view(state: &AppState) -> observer::status_view::ObserverView {
    use std::sync::PoisonError;
    #[cfg(windows)]
    if state.observer_mode == observer::status_view::Mode::Client {
        let mut report = *state.mirror_report.lock().unwrap_or_else(PoisonError::into_inner);
        // A thread that ended without its final report (the report callback itself panicked) is not live.
        let dead = state.mirror.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|client| client.is_finished());
        if let Some(report) = report.as_mut().filter(|r| dead && r.ended.is_none()) { report.ended = Some(observer::mirror::End::Panicked); }
        let merging = state.usage_mirror.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|merge| !merge.is_finished());
        let facts = state.observer_facts.lock().unwrap_or_else(PoisonError::into_inner).clone();
        return observer::status_view::ObserverView::client(report.as_ref(), merging, facts).with_launch(state.observer_launch);
    }
    observer::status_view::ObserverView::local(state.observer_mode).with_launch(state.observer_launch)
}

/// Emits `observer://status` when the view differs from the last one emitted. Called once per mirror
/// report and once per status fetch; does nothing before the state is managed.
fn publish_observer_status(handle: &tauri::AppHandle) {
    let Some(state) = handle.try_state::<AppState>() else { return };
    // Compute, compare and emit under the dedupe lock (order: dedupe, then slots; slot writers never publish while holding a slot).
    state.observer_dedupe.publish(
        || observer_view(&state),
        |view| { let _ = handle.emit(observer::status_view::STATUS_EVENT, view); },
    );
}

#[tauri::command]
fn observer_status(state: tauri::State<AppState>) -> observer::status_view::ObserverView {
    observer_view(&state)
}

/// The explicit, audited "Detener observador" action: asks the shared observer to stop (`observer::control`).
/// Client mode only (otherwise `not_client`, nothing happens); blocking IO runs off the UI thread. Errors are
/// fixed words. The mirror reports the observer unavailable on its next poll; nothing is faked here.
#[tauri::command]
async fn observer_stop(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        let worker = app.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            let state = worker.state::<AppState>();
            let label = worker.path().app_data_dir().ok()
                .and_then(|dir| observer::data_root::DataRoot::new(dir).ok())
                .map(|root| observer::cli::label(&root));
            observer::control::run(
                state.observer_mode, label.as_deref(), state.memory.as_deref(), collector::now_ms(),
                observer::control::COMMAND_TIMEOUT, observer::control::stop,
            )
        }).await.unwrap_or(Err("broken"));
        if result.is_ok() { publish_observer_status(&app); }
        return result.map_err(str::to_owned);
    }
    #[cfg(not(windows))]
    { let _ = app; Err("not_client".to_owned()) }
}

#[tauri::command]
fn clear_events(state: tauri::State<AppState>) {
    state.store.clear();
    // Answers were built from events that no longer exist; a stale one must not be served again.
    state.assistant.cancel();
    state.assistant.clear_cache();
}

/// What Radar remembers about one project (metadata only); `None` when nothing is stored or memory is off.
#[tauri::command]
fn memory_get_project(project_key: String, state: tauri::State<AppState>) -> Option<persistence::ProjectMemory> {
    state.memory.as_ref()?.project(&project_key)
}

/// The remembered projects, newest first, capped so the drawer never becomes a history browser.
/// Each entry is metadata: a summary built from session counts, agent names, touched paths and tool failures.
#[tauri::command]
fn memory_projects(state: tauri::State<AppState>) -> Vec<persistence::ProjectMemory> {
    state.memory.as_ref().map(|m| m.top_projects(5)).unwrap_or_default()
}

/// Forgets one project's derived summary; `false` when there was nothing stored under that key.
/// Session records and the AETHER conversation are separate data and are not touched.
#[tauri::command]
fn memory_forget_project(project: String, state: tauri::State<AppState>) -> Result<bool, String> {
    match &state.memory { Some(m) => m.forget_project(&project), None => Ok(false) }
}

/// Hides an agent (by session id) from every list until `unhide_agent`; nothing is deleted.
#[tauri::command]
fn hide_agent(session_id: String, state: tauri::State<AppState>) -> Result<(), String> {
    state.memory.as_ref().ok_or_else(|| "no local memory: the choice could not be remembered".to_owned())?.hide_agent(&session_id, collector::now_ms())
}

/// Shows a hidden agent again; `false` when it was not hidden.
#[tauri::command]
fn unhide_agent(session_id: String, state: tauri::State<AppState>) -> Result<bool, String> {
    state.memory.as_ref().ok_or_else(|| "no local memory".to_owned())?.unhide_agent(&session_id)
}

/// Forgets what Radar stored about an agent and keeps it hidden. Never touches another tool's files or a process.
#[tauri::command]
fn delete_agent(session_id: String, state: tauri::State<AppState>) -> Result<persistence::DeleteReport, String> {
    state.memory.as_ref().ok_or_else(|| "no local memory: the agent could not be deleted".to_owned())?.delete_agent(&session_id, collector::now_ms())
}

/// The agents the user hid or deleted, oldest first.
#[tauri::command]
fn list_hidden_agents(state: tauri::State<AppState>) -> Vec<persistence::HiddenAgent> {
    state.memory.as_ref().map(|m| m.hidden_agents()).unwrap_or_default()
}

/// Wipes everything stored in `radar_memory.db`. Answers built with that memory are dropped too.
#[tauri::command]
fn memory_clear(state: tauri::State<AppState>) -> Result<(), String> {
    state.assistant.cancel();
    state.assistant.clear_cache();
    match &state.memory { Some(m) => m.clear(), None => Ok(()) }
}

/// The terminal host as the assistant's supervised actions see it. A host that is not running is
/// reported as having no terminals, so merely proposing an action never starts one.
struct HostedTerminals(std::sync::Weak<terminal::client::TerminalClient>);

impl HostedTerminals {
    fn client(&self) -> Result<Arc<terminal::client::TerminalClient>, terminal::protocol::TermError> {
        self.0.upgrade().ok_or_else(terminal::protocol::TermError::internal)
    }
}

impl assistant::actions::Terminals for HostedTerminals {
    fn list(&self) -> Result<Vec<terminal::protocol::SessionInfo>, terminal::protocol::TermError> {
        let client = self.client()?;
        if !host_running(&client, &terminal::base_dir()) { return Ok(vec![]); }
        client.list()
    }
    fn programs(&self) -> Result<Vec<terminal::protocol::ProgramInfo>, terminal::protocol::TermError> { self.client()?.programs() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &terminal::protocol::ExpectedOwner) -> Result<(), terminal::protocol::TermError> {
        self.client()?.write_guarded(id, &terminal::base64::encode(bytes), owner)
    }
    fn kill(&self, id: &str) -> Result<(), terminal::protocol::TermError> { self.client()?.kill(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, terminal::protocol::TermError> { self.client()?.tail(id, lines) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, terminal::protocol::TermError> {
        self.client()?.spawn(program, cwd, Some(title), 120, 30).map(|s| s.id)
    }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &terminal::protocol::LaunchOptions) -> Result<String, terminal::protocol::TermError> {
        self.client()?.spawn_launch(program, cwd, Some(title), None, options, 120, 30).map(|s| s.id)
    }
}

/// "Autorizar": the only way a proposed action ever runs. The token and the proposal must match what Rust issued.
#[tauri::command]
async fn action_execute(token: String, proposal: assistant::actions::Proposal, confirmation: Option<String>, state: tauri::State<'_, AppState>) -> Result<assistant::actions::ActionOutcome, assistant::AssistantError> {
    let assistant = state.assistant.clone();
    tauri::async_runtime::spawn_blocking(move || assistant.execute_user_approved(&token, &proposal, confirmation.as_deref()))
        .await
        .map_err(|_| assistant::AssistantError::new("action_failed", "La acción se interrumpió inesperadamente"))?
}

/// "Rechazar": recorded in the audit log.
#[tauri::command]
fn action_reject(token: String, state: tauri::State<AppState>) {
    state.assistant.reject_action(&token);
}

/// What Jarvis may do on its own. Only the user can change this: it is a command of the window, never of the model.
#[tauri::command]
fn jarvis_settings_get(state: tauri::State<AppState>) -> persistence::AutonomySettings {
    state.memory.as_ref().map(|m| m.settings()).unwrap_or_default()
}

#[tauri::command]
fn jarvis_settings_set(settings: persistence::AutonomySettings, state: tauri::State<AppState>) -> Result<persistence::AutonomySettings, String> {
    let memory = state.memory.as_ref().ok_or_else(|| "No hay base de datos local: la autonomía no se puede activar".to_owned())?;
    memory.set_settings(&settings, collector::now_ms())?;
    Ok(memory.settings())
}

/// The verification opt-in of one project (`None` when the user never configured it).
#[tauri::command]
fn verify_config_get(project: String, state: tauri::State<AppState>) -> Result<Option<persistence::verify_config::VerifyConfig>, String> {
    let memory = state.memory.as_ref().ok_or_else(|| "No hay base de datos local.".to_owned())?;
    memory.verify_config_get(&project)
}

/// Every project configured for verification.
#[tauri::command]
fn verify_config_list(state: tauri::State<AppState>) -> Result<Vec<persistence::verify_config::VerifyConfig>, String> {
    let memory = state.memory.as_ref().ok_or_else(|| "No hay base de datos local.".to_owned())?;
    memory.verify_config_list()
}

/// Enables (with the complete check command the user confirmed) or disables verification for a project. Audited.
#[tauri::command]
async fn verify_config_set(project: String, command: String, enabled: bool, state: tauri::State<'_, AppState>) -> Result<persistence::verify_config::VerifyConfig, String> {
    let memory = state.memory.clone().ok_or_else(|| "No hay base de datos local: la verificación no se puede activar.".to_owned())?;
    let config = state.verify_config.clone();
    tauri::async_runtime::spawn_blocking(move || verify::runtime::set_config(&memory, &config, &project, &command, enabled, collector::now_ms()))
        .await
        .map_err(|_| "La configuración no se pudo guardar.".to_owned())?
}

/// Runs the verification of a project now ("Ejecutar de todos modos" when `force`). Only for an enabled project.
#[tauri::command]
fn verify_run_now(session_id: String, agent: String, project: String, force: bool, state: tauri::State<AppState>) -> Result<(), String> {
    let agent = verify::runtime::parse_agent(&agent).ok_or_else(|| "Agente desconocido.".to_owned())?;
    let scheduler = state.verify_scheduler.as_ref().ok_or_else(|| "La verificación no está disponible.".to_owned())?;
    scheduler.request(&session_id, agent, &project, force)
}

/// The latest receipts, newest first, optionally of one session or project.
#[tauri::command]
fn verify_receipts_list(session_id: Option<String>, project: Option<String>, limit: Option<usize>, state: tauri::State<AppState>) -> Result<Vec<persistence::verify_receipts::ReceiptRow>, String> {
    let memory = state.memory.as_ref().ok_or_else(|| "No hay base de datos local.".to_owned())?;
    let filter = persistence::verify_receipts::ReceiptFilter { session_id: session_id.as_deref(), project: project.as_deref() };
    memory.verify_receipts(filter, limit.unwrap_or(50))
}

/// The check running now (so a window that opens mid-check can show "verificando…").
#[tauri::command]
fn verify_running(state: tauri::State<AppState>) -> Option<serde_json::Value> {
    let (session_id, project) = state.verify_scheduler.as_ref()?.running_job()?;
    Some(serde_json::json!({ "sessionId": session_id, "project": project }))
}

/// The checks of a project that could be confirmed as they are (the user still has to confirm one).
#[tauri::command]
async fn verify_suggest(project: String) -> Result<Vec<verify::runtime::Suggestion>, String> {
    tauri::async_runtime::spawn_blocking(move || verify::runtime::suggest_commands(&project))
        .await
        .map_err(|_| "No se pudieron leer los comandos del proyecto.".to_owned())
}

/// Whether native notifications are on and how many may show per hour.
#[tauri::command]
fn notify_get(state: tauri::State<AppState>) -> persistence::NotifySettings {
    state.memory.as_ref().map(|m| m.notify_settings()).unwrap_or_default()
}

/// What happened since the window was last looked at (at most five rows, worst first, and what could not be seen).
#[tauri::command]
fn away_summary_get(state: tauri::State<AppState>) -> away::AwaySummary {
    away::current(state.memory.as_deref(), &state.away, collector::now_ms())
}

/// The user marked a row of the summary as having changed a decision (once per row, audited; see `persistence::ledger`).
#[tauri::command]
fn ledger_mark(state: tauri::State<AppState>, kind: String, reference: String) -> Result<persistence::ledger::Mark, String> {
    match &state.memory {
        Some(m) => m.ledger_mark(&kind, &reference, collector::now_ms()),
        None => Err("Ledger unavailable".to_string()),
    }
}

/// How many rows were marked. An error without a database: a count of zero would be a made-up number.
#[tauri::command]
fn ledger_count(state: tauri::State<AppState>) -> Result<u64, String> {
    state.memory.as_ref().map(|m| m.ledger_count()).ok_or_else(|| "Ledger unavailable".to_string())
}

/// The window has been looked at: the next summary starts from now. Only moves forward, never audited.
#[tauri::command]
fn away_seen(state: tauri::State<AppState>) {
    if let Some(m) = &state.memory { let _ = m.set_last_seen(collector::now_ms()); }
}

/// Which notices each agent can really give (what is wired for it), so the window can say what it will never tell you.
#[tauri::command]
fn notify_coverage() -> Vec<notify::Coverage> {
    notify::coverage()
}

/// Last-known observed digest streams, not capability or a claim of complete history.
#[tauri::command]
fn digest_coverage(state: tauri::State<AppState>) -> serde_json::Value {
    state.aether.digest_coverage()
}

/// Saves the notification choice (audited, per hour clamped to 1..60) and applies it right away.
#[tauri::command]
fn notify_set(settings: persistence::NotifySettings, state: tauri::State<AppState>) -> Result<persistence::NotifySettings, String> {
    let memory = state.memory.as_ref().ok_or_else(|| "No hay base de datos local: el ajuste no se puede guardar".to_owned())?;
    memory.set_notify_settings(&settings, collector::now_ms())?;
    let saved = memory.notify_settings();
    state.notifier.set_settings(saved);
    Ok(saved)
}

/// Whether closing the window keeps AETHER in the tray, and whether it starts with the user's session.
#[tauri::command]
fn residency_get(state: tauri::State<AppState>) -> persistence::ResidencySettings {
    state.memory.as_ref().map(|m| m.residency_settings()).unwrap_or_default()
}

/// Saves the residency choice (audited) and makes the login entry match it. The entry is only touched here,
/// when the user changes the setting, never at startup.
#[tauri::command]
fn residency_set(settings: persistence::ResidencySettings, app: tauri::AppHandle, state: tauri::State<AppState>) -> Result<persistence::ResidencySettings, String> {
    use tauri_plugin_autostart::ManagerExt;
    let memory = state.memory.as_ref().ok_or_else(|| "No hay base de datos local: el ajuste no se puede guardar".to_owned())?;
    let launcher = app.autolaunch();
    let registered = launcher.is_enabled().unwrap_or(false);
    let change = tray::autostart_change(registered, settings.autostart);
    match change {
        Some(tray::AutostartChange::Enable) => launcher.enable().map_err(|e| e.to_string())?,
        Some(tray::AutostartChange::Disable) => launcher.disable().map_err(|e| e.to_string())?,
        None => {}
    }
    if let Err(e) = memory.set_residency_settings(&settings, collector::now_ms()) {
        // Do not leave the login entry changed when the choice was not saved.
        match change {
            Some(tray::AutostartChange::Enable) => { let _ = launcher.disable(); }
            Some(tray::AutostartChange::Disable) => { let _ = launcher.enable(); }
            None => {}
        }
        return Err(e);
    }
    Ok(memory.residency_settings())
}

/// The newest audit entries (approved and rejected actions), for the user to review.
#[tauri::command]
fn action_audit(limit: Option<usize>, state: tauri::State<AppState>) -> Vec<persistence::AuditEntry> {
    state.memory.as_ref().map(|m| m.audit_list(limit.unwrap_or(50).min(500))).unwrap_or_default()
}

/// The user talks to AETHER. Blocking on the model, so off the async executor; progress goes out as events.
#[tauri::command]
async fn aether_say(text: String, voice: Option<bool>, session_id: Option<String>, state: tauri::State<'_, AppState>) -> Result<aether::TurnOutcome, assistant::AssistantError> {
    let aether = state.aether.clone();
    tauri::async_runtime::spawn_blocking(move || aether.say_scoped(&text, voice.unwrap_or(false), session_id.as_deref()))
        .await
        .map_err(|_| assistant::AssistantError::new("provider", "AETHER se interrumpió inesperadamente"))?
}

/// "Parar todo": cuts the current turn and switches the autonomy off.
#[tauri::command]
fn aether_stop(state: tauri::State<AppState>) {
    state.aether.stop_all();
}

/// "Cancelar": cuts this turn (or the open question) without touching autonomy and without asking anything.
#[tauri::command]
fn aether_cancel(state: tauri::State<AppState>) -> String {
    state.aether.cancel_turn()
}

#[tauri::command]
fn aether_history(state: tauri::State<AppState>) -> Vec<persistence::AetherTurn> {
    state.aether.history()
}

/// "Olvida lo que hablamos".
#[tauri::command]
fn aether_forget(state: tauri::State<AppState>) {
    state.aether.forget();
}

/// The notes Jarvis left about alerts, newest first, for a window that opens later.
#[tauri::command]
fn jarvis_notes(state: tauri::State<AppState>) -> Vec<jarvis::Note> {
    state.jarvis.notes()
}

#[tauri::command]
fn monitor_alerts(state: tauri::State<AppState>) -> Vec<monitor::Alert> {
    state.monitor.open_alerts()
}

#[tauri::command]
fn collector_address(state: tauri::State<AppState>) -> String {
    state.collector_addr.clone()
}

/// First argument that makes the packaged executable run the headless observer instead of the desktop.
pub const OBSERVER_FLAG: &str = "--observer";

/// Helper mode that stops the observer of a data root: `--observer-stop [--data-root <absolute path>]`.
pub const OBSERVER_STOP_FLAG: &str = "--observer-stop";

/// Entry of the headless observer (`aether-observer` binary and `agent-radar --observer`); returns its process exit code.
#[cfg(windows)]
pub fn run_observer(args: &[std::ffi::OsString]) -> i32 {
    observer::cli::main(args)
}

/// Helper-mode dispatch shared by `agent-radar` and `aether-tui`, which are both copied and respawned as helpers.
/// `args` is the full argv (program name first). Returns the exit code when argv[1] selects a helper
/// (`--terminal-host`, `--observer-stop`, then `--observer`; arguments after the flag are passed on unconverted), or `None`
/// to run the normal entry. Must run before any UI, terminal or Tauri work.
pub fn dispatch_helper(args: &[std::ffi::OsString]) -> Option<i32> {
    let first = args.get(1)?;
    // The terminal host is the same executable; it must never reach Tauri, windows or watchers.
    if first == terminal::HOST_FLAG {
        return Some(terminal::host::main());
    }
    // So is the stop helper. Checked before `--observer`: it is a different flag, not a prefix match.
    if first == OBSERVER_STOP_FLAG {
        #[cfg(windows)]
        return Some(tui::observer_stop(&args[2..]));
        #[cfg(not(windows))]
        {
            eprintln!("aether-tui: unsupported platform (Windows only)");
            return Some(1);
        }
    }
    // So is the headless observer: `--observer --data-root <root>`.
    if first == OBSERVER_FLAG {
        #[cfg(windows)]
        return Some(run_observer(&args[2..]));
        #[cfg(not(windows))]
        {
            eprintln!("aether-observer: unsupported platform (Windows only)");
            return Some(1);
        }
    }
    None
}

/// Entry of the standalone terminal client (`aether-tui` binary); returns its process exit code.
pub fn run_tui() -> i32 {
    tui::run()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // First, so a second launch is answered before anything else starts: it shows the window, or quits with --quit.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if tray::is_quit_request(&args) { app.exit(0); } else { tray::show_main(app); }
        }))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_notification::init())
        .on_window_event(|window, event| {
            if window.label() != tray::MAIN_WINDOW { return; }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let settings = app.try_state::<AppState>().and_then(|s| s.memory.as_ref().map(|m| m.residency_settings())).unwrap_or_default();
                let ready = app.try_state::<tray::TrayState>().map_or(false, |t| t.is_ready());
                if tray::close_policy(&settings, ready, tray::CloseOrigin::WindowClose) == tray::CloseAction::Hide {
                    api.prevent_close();
                    if let Some(page) = app.get_webview_window(tray::MAIN_WINDOW) { tray::hide_main(&page); }
                }
            }
        })
        .setup(|app| {
            // "--quit" as the first instance: there is nothing to stop, so leave before starting anything.
            if tray::is_quit_request(&std::env::args().collect::<Vec<_>>()) { std::process::exit(0); }
            let tray_state = tray::TrayState::default();
            tray_state.set_ready(tray::install(app.handle()));
            app.manage(tray_state);
            let offline = offline::enabled();
            if offline {
                eprintln!("AETHER_OFFLINE=1: balance, usage and CLI pollers are off");
            }
            let store = Arc::new(EventStore::new(RING_CAPACITY));
            let handle = app.handle().clone();
            // Local memory is best effort: without a usable database Radar runs exactly as before.
            let data_root = app.path().app_data_dir().ok().and_then(|dir| observer::data_root::DataRoot::new(dir).ok());
            // One capture owner per root, planned before Memory opens or anything captures (`observer::startup::plan`).
            // Unless AGENT_RADAR_OBSERVER=inprocess (today's behavior, no launch), the first client launches the detached
            // observer and every client mirrors it; if the launch fails this process captures itself (fallback owner).
            // The launch BLOCKS setup: typically ~250 ms; on failure up to the exe copy time + 10 s + one 0.5 s probe, so
            // the window can appear that late in the worst case. The launcher holds no guard while it runs. An IO error on
            // the lock keeps the previous unguarded behavior (reported, not hidden); a root held elsewhere starts no capture.
            let plan = match data_root.as_ref() {
                #[cfg(windows)]
                Some(root) => {
                    let opt_out = std::env::var("AGENT_RADAR_OBSERVER").is_ok_and(|value| value == "inprocess");
                    observer::startup::plan(root, observer::startup::launch_real, observer::startup::decide, opt_out)
                }
                #[cfg(not(windows))]
                Some(root) => observer::startup::plan_in_process(root, observer::startup::decide),
                None => observer::startup::Plan::no_root(),
            };
            let (observer_mode, observer_launch) = (plan.mode(), plan.launch);
            let (ownership, observed_elsewhere) = match plan.role {
                observer::startup::Role::Owner(guard) => (Some(guard), false),
                observer::startup::Role::Client => (None, true),
                observer::startup::Role::Unguarded(Some(e)) => { eprintln!("observer.lock: {e}; capturing without the ownership guard"); (None, false) }
                observer::startup::Role::Unguarded(None) => (None, false),
            };
            // Opening Memory creates no capture owner: the feed worker, its only observation writer, is not started when observed elsewhere.
            let memory = data_root.as_ref()
                .and_then(|root| persistence::Memory::open(&root.memory_path()).ok())
                .map(Arc::new);
            // One hidden-agents flag for every reader of the store: the desktop list, AETHER and the terminal mirror.
            if let Some(m) = &memory { m.attach_hidden(&store.hidden()); }
            let hidden_events = store.hidden();
            // Native toasts for the alerts that need the user, only while the window is out of view.
            let notifier = Arc::new(notify::Notifier::new(
                memory.as_ref().map(|m| m.notify_settings()).unwrap_or_default(),
                Arc::new(notify::TauriSurface::new(app.handle().clone(), memory.clone())),
            ));
            let tick_notifier = notifier.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                tick_notifier.tick_safely(collector::now_ms());
            });
            let away = Arc::new(away::AwayLog::new(collector::now_ms()));
            let receipts_handle = app.handle().clone();
            let state_handle = app.handle().clone();
            let alert_handle = app.handle().clone();
            let observer::state::State { verification: started, monitor, gentle_sessions, jarvis_slot, sink, mirrored } = observer::state::State::new(
                observer::state::Inputs { store: store.clone(), memory: memory.clone(), notifier: notifier.clone(), away: away.clone() },
                observer::state::Callbacks {
                    event: Arc::new(move |event| { if !hidden_events.hides(&event) { let _ = handle.emit("agent-event", event); } }),
                    alert: Arc::new(move |alert| { let _ = alert_handle.emit("radar://alert", alert); }),
                    receipt: Arc::new(move |row| { let _ = receipts_handle.emit("verify://receipt", row); }),
                    verification: Arc::new(move |event| { let _ = state_handle.emit("verify://state", verify::runtime::state_json(event)); }),
                },
                |events, on_receipt| verify::runtime::assemble(memory.clone(), events, verify::runtime::default_base(), on_receipt, std::time::Duration::from_secs(1)),
            );
            let verify = started.verify.clone();
            let verify_config = started.config.clone();
            let verify_scheduler = started.scheduler.clone();
            let ticker = monitor::Monitor::spawn_ticker_owned(&monitor, std::time::Duration::from_secs(15));
            // Prompt and reply text is always shown. The watchers still take the flag, which now never changes.
            let capture_text = Arc::new(AtomicBool::new(true));

            // Plan usage: Claude arrives through the collector, Codex is polled from its app-server.
            let usage = Arc::new(UsageStore::new());
            let usage_handle = app.handle().clone();
            let usage_sink: UsageSink = observer::state::State::usage_sink(usage.clone(), notifier.clone(), away.clone(), Arc::new(move |u: PlanUsage| {
                let _ = usage_handle.emit("usage-update", u);
            }));

            let opencode_usage = Arc::new(Mutex::new(opencode_usage::Report::default()));
            let oc_store = opencode_usage.clone();
            let oc_handle = app.handle().clone();

            let claude_usage_status = Arc::new(Mutex::new(ClaudeUsageStatus::default()));
            let status_store = claude_usage_status.clone();
            let status_handle = app.handle().clone();
            let status_sink: ClaudeStatusSink = Arc::new(move |status| {
                *status_store.lock().unwrap() = status.clone();
                let _ = status_handle.emit("claude-usage-status", status);
            });
            // Bind first: a setup failure must not leave polling/process workers behind.
            let live_handle = app.handle().clone();
            let live_sink: collector::LiveSink = Arc::new(move |frame| { let _ = live_handle.emit("pi-live-event", frame); });
            let gentle_live = gentle_sessions.clone();
            let origin = claude_origin::ClaudeOrigin::new(Arc::new(move |cwd: &str| gentle_live.is_live(cwd, collector::now_ms())), claude_origin::DEFAULT_HOLD_MS);
            let oauth_store = claude_usage_status.clone();
            let oauth_handle = app.handle().clone();
            // OAuth remains a second source, merged by the desktop adapter; owner and client mode share this callback.
            let oauth_callback: Arc<dyn Fn(usage::OauthStatus) + Send + Sync> = Arc::new(move |oauth| {
                let merged = {
                    let mut slot = oauth_store.lock().unwrap();
                    *slot = slot.with_oauth(oauth, collector::now_ms());
                    slot.clone()
                };
                let _ = oauth_handle.emit("claude-usage-status", merged);
            });
            let capture = if observed_elsewhere { None } else { Some(observer::capture::start(
                observer::capture::Inputs {
                    addr: collector::DEFAULT_ADDR.into(), offline,
                    roots: observer::capture::Roots {
                        claude: tailer::claude_projects_dir(), agy: agy_watcher::default_roots(),
                        codex: codex_watcher::default_roots(), pi: pi_watcher::default_roots(),
                    },
                    sink: sink.clone(), usage: usage_sink.clone(), capture_text: capture_text.clone(), origin,
                    memory: memory.clone(), ticker: Some(ticker),
                    #[cfg(test)] on_start: Arc::new(|| {}),
                },
                observer::capture::Callbacks {
                    status: status_sink, live: Some(live_sink),
                    opencode_usage: Arc::new(move |report| {
                        *oc_store.lock().unwrap() = report.clone();
                        let _ = oc_handle.emit("opencode-usage", report);
                    }),
                    oauth: oauth_callback.clone(),
                },
            ).map_err(|e| Box::<dyn std::error::Error>::from(e))?) };
            let (collector, tailer, pi, agy_for_state, feed, native, readers) = match capture {
                Some(observer::capture::Capture { collector, tailer, pi, native, readers }) => {
                    let (agy, feed) = (native.agy.clone(), native.feed.as_ref().map(|feed| feed.coverage_snapshot()));
                    (Some(collector), tailer, pi, agy, feed, Some(native), Some(readers))
                }
                None => {
                    let roots = (tailer::claude_projects_dir(), agy_watcher::default_roots(), pi_watcher::default_roots());
                    let observer::startup::Idle { tailer, pi, agy } = observer::startup::idle(sink.clone(), capture_text, roots.0, roots.1, roots.2);
                    (None, tailer, pi, agy, None, None, None)
                }
            };
            let addr = collector.as_ref().map_or_else(|| observer::startup::OBSERVED_ELSEWHERE.to_owned(), |c| c.local_addr().to_string());
            let primary = Arc::new(assistant_agy::AgyProvider::detect());
            // Off unless the user set AGENT_RADAR_ASSISTANT_FALLBACK=opencode and a model.
            let fallback = assistant_opencode::OpenCodeProvider::from_env().map(|p| Arc::new(p) as Arc<dyn assistant::Provider>);
            let limits = assistant::Limits::from_env();
            // DeepSeek's key remains owned by the balance client, read for each request.
            let deepseek_balance = Arc::new(deepseek_balance::Service::system());
            let aether_spend = Arc::new(assistant_deepseek::SpendLog::new());
            let key_reader = deepseek_balance.clone();
            let note_handle = app.handle().clone();
            let aether_handle = app.handle().clone();
            let quota_usage = usage.clone();
            let quota_status = claude_usage_status.clone();
            let quota_opencode = opencode_usage.clone();
            let backend = observer::backend::Backend::new(observer::backend::Inputs {
                store: store.clone(), primary, fallback, limits, memory: memory.clone(), monitor: monitor.clone(),
                key_reader: Arc::new(move || key_reader.stored_key()), spend: aether_spend.clone(),
                jarvis_slot, feed,
            }, observer::backend::Callbacks {
                note: Arc::new(move |note| { let _ = note_handle.emit("radar://jarvis", note); }),
                event: Arc::new(move |event| { let _ = aether_handle.emit("aether://event", event); }),
                quota: Arc::new(move || aether::quota::brief(
                    &quota_usage.all(),
                    &quota_status.lock().unwrap().clone(),
                    &quota_opencode.lock().unwrap(),
                    collector::now_ms(),
                )),
            });
            // Every session list from the host (spawn, exit, forget, reconnect) also replays the
            // history of hosted sessions, like the `term_list` command does.
            let to_ui = terminal::commands::tauri_sink(app.handle().clone());
            let pi_events = pi.clone();
            let agy_events = agy_for_state.clone();
            let terminal = Arc::new(terminal::client::TerminalClient::new(
                terminal::client::ClientConfig::for_app(),
                Arc::new(move |event: terminal::client::TermEvent| {
                    if let terminal::client::TermEvent::List(list) = &event {
                        replay_hosted(&pi_events, &agy_events, list);
                    }
                    to_ui(event);
                }),
            ));
            // Ask with "include its terminal": the last 200 lines of the hosted terminal linked to
            // the session, only from a host that already runs (never started for this).
            let tail_client = Arc::downgrade(&terminal);
            backend.wire_terminal(Some(Arc::new(move |sid: &str| {
                let client = tail_client.upgrade()?;
                if !host_running(&client, &terminal::base_dir()) {
                    return None;
                }
                let id = hosted_id_for(&client.list().ok()?, sid)?;
                let lines = client.tail(&id, 200).ok()?;
                if lines.is_empty() { None } else { Some(lines.join("\n")) }
            })), None);
            // Ties each agent started inside a console to its Radar session when exactly one session fits.
            // It only looks at a host that already runs and never starts one.
            let link_client = Arc::downgrade(&terminal);
            let link_store = store.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                let Some(client) = link_client.upgrade() else { break };
                if !host_running(&client, &terminal::base_dir()) {
                    continue;
                }
                let Ok(list) = client.list() else { continue };
                for (console, session) in terminal::protocol::session_links(&list, &link_store.snapshot()) {
                    let _ = client.link(&console, &session);
                }
            });
            backend.wire_terminal(None, Some(Arc::new(HostedTerminals(Arc::downgrade(&terminal)))));
            let observer::backend::Backend { assistant, jarvis, aether } = backend;
            // Client mode: another process owns capture, so show its events through the non-persisting fan-out.
            #[cfg(windows)]
            let mirror_report: Arc<Mutex<Option<observer::mirror::Report>>> = Arc::default();
            #[cfg(windows)]
            let observer_facts: Arc<Mutex<Option<observer::status_view::ObserverFacts>>> = Arc::default();
            #[cfg(windows)]
            let mirror = data_root.as_ref().filter(|_| observed_elsewhere).map(|root| {
                let (reset_handle, report_handle) = (app.handle().clone(), app.handle().clone());
                observer::startup::start_mirror(
                    root, mirrored, store.clone(), mirror_report.clone(),
                    // After `store.clear()`, before the events delivered again: the UI drops its list.
                    Arc::new(move || { let _ = reset_handle.emit(observer::status_view::EVENTS_RESET_EVENT, observer::status_view::EventsReset::observer_restarted()); }),
                    Arc::new(move || publish_observer_status(&report_handle)),
                )
            });
            // Client mode also runs the desktop's own usage producers (same `offline` gate) and merges the observer's newer usage.
            #[cfg(windows)]
            let client_root = data_root.as_ref().filter(|_| observed_elsewhere);
            #[cfg(windows)]
            let usage_workers = client_root.map(|_| observer::capture::start_usage(offline, usage_sink.clone(), oauth_callback.clone()));
            // Client mode status: the observer owns the status line half, the desktop's OAuth poller the `oauth` half (see `merge_observer_claude_status`).
            #[cfg(windows)]
            let observer_status_sink: ClaudeStatusSink = {
                let (store, handle) = (claude_usage_status.clone(), app.handle().clone());
                Arc::new(move |observed| {
                    let merged = {
                        let mut slot = store.lock().unwrap();
                        *slot = observer::startup::merge_observer_claude_status(&slot, observed);
                        slot.clone()
                    };
                    let _ = handle.emit("claude-usage-status", merged);
                })
            };
            #[cfg(windows)]
            let usage_mirror = client_root.map(|root| {
                let (facts_slot, facts_handle) = (observer_facts.clone(), app.handle().clone());
                let on_facts: observer::status_view::FactsSink = Arc::new(move |facts| {
                    *facts_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(facts);
                    publish_observer_status(&facts_handle);
                });
                observer::startup::start_usage_mirror(root, usage_sink, usage.clone(), observer_status_sink, on_facts)
            });
            app.manage(terminal::commands::TerminalState(terminal.clone()));
            app.manage(AppState {
                pi,
                agy: agy_for_state,
                terminal,
                assistant,
                memory,
                monitor,
                jarvis,
                aether,
                notifier,
                away,
                verify,
                verify_config,
                verify_scheduler,
                store,
                usage,
                claude_usage_status,
                opencode_usage,
                deepseek_usage: Arc::new(deepseek_usage::Reader::default_roots()),
                deepseek_balance,
                aether_spend,
                collector_addr: addr,
                collector,
                native: Mutex::new(native),
                ownership: Mutex::new(ownership),
                owns_capture: !observed_elsewhere,
                observer_mode,
                observer_launch,
                #[cfg(windows)]
                observer_facts,
                observer_dedupe: Default::default(),
                #[cfg(windows)]
                mirror: Mutex::new(mirror),
                #[cfg(windows)]
                mirror_report,
                #[cfg(windows)]
                usage_workers: Mutex::new(usage_workers),
                #[cfg(windows)]
                usage_mirror: Mutex::new(usage_mirror),
                sink,
                tailer,
                readers,
            });
            publish_observer_status(app.handle()); // one emit at setup; later ones only on change
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_recent,
            pi_session_list,
            pi_session_read,
            backfill_session,
            clear_events,
            get_usage,
            get_claude_usage_status,
            get_opencode_usage,
            observer_status,
            observer_stop,
            get_deepseek_usage,
            aether_engine_get,
            aether_latency,
            aether_engine_set,
            deepseek_key_status,
            deepseek_key_set,
            deepseek_key_clear,
            api_key_status,
            api_key_set,
            api_key_clear,
            get_deepseek_balance,
            file_diff,
            open_in_editor,
            collector_address,
            monitor_alerts,
            jarvis_notes,
            aether_say,
            aether_stop,
            aether_cancel,
            aether_history,
            aether_forget,
            action_execute,
            action_reject,
            action_audit,
            jarvis_settings_get,
            jarvis_settings_set,
            residency_get,
            residency_set,
            verify_config_get,
            verify_config_list,
            verify_config_set,
            verify_run_now,
            verify_receipts_list,
            verify_running,
            verify_suggest,
            notify_get,
            notify_set,
            notify_coverage,
            digest_coverage,
            away_summary_get,
            away_seen,
            ledger_mark,
            ledger_count,
            memory_get_project,
            memory_projects,
            memory_forget_project,
            memory_clear,
            assistant_status,
            assistant_projects,
            assistant_documents,
            assistant_preview,
            assistant_ask,
            assistant_cancel,
            terminal::commands::term_programs,
            term_host_running,
            term_sessions,
            terminal::commands::term_list,
            terminal::commands::term_spawn,
            terminal::commands::term_write,
            terminal::commands::term_resize,
            terminal::commands::term_kill,
            terminal::commands::term_forget,
            terminal::commands::term_attach,
            terminal::commands::term_detach,
            terminal::commands::term_tail
        ])
        .build(tauri::generate_context!())
        .expect("error while building Agent Radar")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                // Only the first request runs the shutdown; a repeat during the join must not end the process early.
                match tray::SHUTDOWN.request() {
                    tray::ShutdownStep::Wait => { api.prevent_exit(); return; }
                    tray::ShutdownStep::Exit => return,
                    tray::ShutdownStep::Begin => {}
                }
                // Signal before the existing helper-thread shutdown. Do not join here or
                // in that helper: a partial HTTP body or blocked sink must not hold exit.
                // AppState Drop also signals without blocking; this is not full observer shutdown.
                if let Some(collector) = &app.state::<AppState>().collector { collector.stop(); }
                for reader in app.state::<AppState>().readers.iter().flatten() { reader.stop(); }
                #[cfg(windows)]
                let mirror = app.state::<AppState>().mirror.lock().unwrap().take();
                #[cfg(windows)]
                if let Some(client) = &mirror { client.stop(); }
                #[cfg(not(windows))]
                let mirror: Option<()> = None;
                #[cfg(windows)]
                let usage_mirror = app.state::<AppState>().usage_mirror.lock().unwrap().take();
                #[cfg(windows)]
                if let Some(merge) = &usage_mirror { merge.stop(); }
                #[cfg(not(windows))]
                let usage_mirror: Option<()> = None;
                #[cfg(windows)]
                let usage_workers = app.state::<AppState>().usage_workers.lock().unwrap().take();
                #[cfg(windows)]
                if let Some(producers) = &usage_workers { producers.stop(); }
                #[cfg(not(windows))]
                let usage_workers: Option<()> = None;
                app.state::<AppState>().assistant.cancel();
                // Only disconnect: hosted terminals must outlive Radar.
                app.state::<AppState>().terminal.close();
                // The running check is aborted and its thread joined before the verifier itself stops.
                if let Some(scheduler) = &app.state::<AppState>().verify_scheduler { scheduler.stop(); }
                app.state::<AppState>().verify.stop();
                let ownership = app.state::<AppState>().ownership.lock().unwrap().take();
                let workers = app.state::<AppState>().native.lock().unwrap().take();
                if workers.is_some() || mirror.is_some() || usage_workers.is_some() || usage_mirror.is_some() {
                    api.prevent_exit();
                    let workers = workers.map(|w| { w.stop(); w });
                    let app = app.clone();
                    std::thread::spawn(move || {
                        if let Some(mut workers) = workers { workers.join(); }
                        // Client mode: the producers feed the merge's sink, so they end first.
                        #[cfg(windows)]
                        if let Some(producers) = usage_workers { producers.join(); }
                        #[cfg(windows)]
                        if let Some(merge) = usage_mirror {
                            if merge.join().is_err() { eprintln!("usage mirror ended by a panic"); }
                        }
                        #[cfg(windows)]
                        if let Some(client) = mirror {
                            // A callback panic ended the loop earlier; report it without the payload text.
                            if client.join().is_err() { eprintln!("mirror client ended by a panic"); }
                        }
                        drop(ownership);
                        tray::SHUTDOWN.finished();
                        app.exit(code.unwrap_or(0));
                    });
                } else {
                    tray::SHUTDOWN.finished();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_owner_stops_and_joins_retained_handles() {
        let sink: collector::Sink = Arc::new(|_| panic!("no synthetic activity"));
        let capture = Arc::new(AtomicBool::new(false));
        let agy = agy_watcher::AgyWatcher::new(sink.clone(), capture.clone(), vec![]);
        let opencode = opencode_watcher::OpenCodeWatcher::new(sink.clone(), capture.clone());
        let codex = codex_watcher::CodexWatcher::new(sink, capture, vec![]);
        opencode.stop(); // No real CLI invocation in this lifecycle check.
        let handles = vec![agy.spawn(), opencode.spawn(), codex.spawn()];
        let mut owner = NativeWorkers { agy, opencode, codex, feed: None, handles, oauth: None, codex_usage: None, ticker: None };
        owner.stop();
        std::thread::spawn(move || { owner.join(); assert!(owner.handles.is_empty()); }).join().unwrap();
    }

    fn hosted(id: &str, linked: Option<&str>, started_ms: u64, alive: bool) -> terminal::protocol::SessionInfo {
        terminal::protocol::SessionInfo {
            id: id.into(), program: "gentle-shell".into(), title: id.into(), cwd: "C:\\work".into(),
            linked_session_id: linked.map(str::to_string), started_ms, alive, exit_code: if alive { None } else { Some(0) }, idle_ms: None, agents: Vec::new(),
        }
    }

    #[test]
    fn hosted_id_prefers_a_running_session_then_the_latest_exited_one() {
        let list = vec![
            hosted("old", Some("s1"), 10, false),
            hosted("live", Some("s1"), 5, true),
            hosted("newer-exit", Some("s1"), 20, false),
            hosted("other", Some("s2"), 30, false),
            hosted("unlinked", None, 40, true),
        ];
        assert_eq!(hosted_id_for(&list, "s1").as_deref(), Some("live"));
        assert_eq!(hosted_id_for(&list[..1], "s1").as_deref(), Some("old"));
        let exited = vec![hosted("a", Some("s1"), 10, false), hosted("b", Some("s1"), 20, false)];
        assert_eq!(hosted_id_for(&exited, "s1").as_deref(), Some("b"));
        assert_eq!(hosted_id_for(&list, "s2").as_deref(), Some("other"));
        assert_eq!(hosted_id_for(&list, "nope"), None);
        assert_eq!(hosted_id_for(&list, ""), None, "an empty id never matches an unlinked session");
    }

    #[test]
    fn linked_ids_skip_unlinked_sessions() {
        let list = vec![hosted("a", Some("s1"), 1, true), hosted("b", None, 2, true), hosted("c", Some(""), 3, false), hosted("d", Some("s2"), 4, false)];
        assert_eq!(linked_session_ids(&list), vec!["s1".to_string(), "s2".to_string()]);
    }

    #[test]
    fn host_running_never_starts_a_host_and_needs_a_listening_port() {
        let dir = std::env::temp_dir().join(format!("radar-lib-host-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = terminal::client::ClientConfig { exe: dir.join("missing.exe"), base_dir: dir.clone(), host_env: vec![] };
        let client = terminal::client::TerminalClient::new(cfg, Arc::new(|_| {}));
        assert!(!host_running(&client, &dir), "no host.json: not running");

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let info = terminal::protocol::HostInfo { pid: 1, port, token: "t".into(), version: terminal::protocol::PROTOCOL_VERSION };
        terminal::protocol::write_host_info(&terminal::host_file(&dir), &info).unwrap();
        assert!(!host_running(&client, &dir), "an unrelated listener is not a host");
        drop(listener);
        assert!(!host_running(&client, &dir), "stale host.json (nothing listens): not running");
        assert!(!dir.join("bin").exists(), "no host copy was made: nothing was started");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
