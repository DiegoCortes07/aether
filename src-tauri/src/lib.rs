pub mod adapters;
pub mod assistant;
pub mod assistant_agy;
pub mod assistant_opencode;
pub mod agy_session;
pub mod agy_watcher;
pub mod opencode_process;
pub mod opencode_session;
pub mod opencode_watcher;
pub mod codex_usage;
pub mod codex_watcher;
pub mod agy_usage;
pub mod backfill;
pub mod opencode_usage;
pub mod collector;
pub mod console_link;
pub mod linefeed;
pub mod model;
pub mod pi_session;
pub mod pi_watcher;
pub mod store;
pub mod tailer;
pub mod terminal;
pub mod timeutil;
pub mod transcript;
pub mod usage;

use model::AgentEvent;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use store::EventStore;
use usage::{ClaudeStatusSink, ClaudeUsageStatus, PlanUsage, UsageSink, UsageStore};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

const RING_CAPACITY: usize = 5000;

const GLASS_LABEL: &str = "glass";
const GLASS_WIDTH: f64 = 440.0;
const GLASS_START_HEIGHT: f64 = 90.0;
const GLASS_MIN_HEIGHT: f64 = 60.0;
const GLASS_MAX_HEIGHT: f64 = 720.0;
const GLASS_MARGIN: f64 = 24.0;

/// The single storage/emission path shared by collector and native watchers.
pub fn event_sink(store: Arc<EventStore>, emit: collector::Sink) -> collector::Sink {
    Arc::new(move |event| {
        store.push(event.clone());
        emit(event);
    })
}

struct NativeWorkers {
    agy: Arc<agy_watcher::AgyWatcher>,
    opencode: Arc<opencode_watcher::OpenCodeWatcher>,
    codex: Arc<codex_watcher::CodexWatcher>,
    handles: Vec<std::thread::JoinHandle<()>>,
}
impl NativeWorkers {
    fn stop(&self) {
        self.agy.stop();
        self.opencode.stop();
        self.codex.stop();
        opencode_usage::stop();
        agy_usage::stop();
    }
    fn join(&mut self) {
        for handle in self.handles.drain(..) { let _ = handle.join(); }
    }
}
impl Drop for NativeWorkers {
    fn drop(&mut self) {
        self.stop();
        let handles = std::mem::take(&mut self.handles);
        if !handles.is_empty() {
            // Also covers setup/build unwinding without blocking the UI thread.
            std::thread::spawn(move || { for h in handles { let _ = h.join(); } });
        }
    }
}

struct AppState {
    store: Arc<EventStore>,
    usage: Arc<UsageStore>,
    claude_usage_status: Arc<Mutex<ClaudeUsageStatus>>,
    opencode_usage: Arc<Mutex<opencode_usage::Report>>,
    collector_addr: String,
    native: Mutex<Option<NativeWorkers>>,
    assistant: Arc<assistant::Assistant>,
    /// Connects to the persistent terminal host on first use; closing Radar only detaches.
    terminal: Arc<terminal::client::TerminalClient>,
    /// Kept so hosted sessions can ask for their earlier history (see `replay_hosted`).
    pi: Arc<pi_watcher::PiWatcher>,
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

/// A hosted Gentle Shell session that kept running while Radar was closed has a session file
/// older than the Pi watcher: ask the watcher to replay its earlier lines once.
fn replay_hosted(pi: &pi_watcher::PiWatcher, list: &[terminal::protocol::SessionInfo]) {
    let ids = linked_session_ids(list);
    if !ids.is_empty() {
        pi.replay_history(ids);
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
    replay_hosted(&state.pi, &list);
    Ok(list)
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

#[tauri::command]
fn get_opencode_usage(state: tauri::State<AppState>) -> opencode_usage::Report {
    state.opencode_usage.lock().unwrap().clone()
}

#[tauri::command]
fn clear_events(state: tauri::State<AppState>) {
    state.store.clear();
    // Answers were built from events that no longer exist; a stale one must not be served again.
    state.assistant.cancel();
    state.assistant.clear_cache();
}

#[tauri::command]
fn collector_address(state: tauri::State<AppState>) -> String {
    state.collector_addr.clone()
}

/// Keeps a requested glass-window height inside sane bounds (and survives NaN/infinity).
pub fn clamp_glass_height(height: f64) -> f64 {
    if !height.is_finite() {
        return GLASS_MIN_HEIGHT;
    }
    height.clamp(GLASS_MIN_HEIGHT, GLASS_MAX_HEIGHT)
}

/// Opens (or shows) the floating panel: a small transparent, always-on-top window in the
/// top-right corner of the primary monitor. Windows only blurs rectangular windows, so the
/// "glass" look is a translucent surface drawn by the page, not a native blur.
fn open_glass(app: &AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(GLASS_LABEL) {
        w.show().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let (x, y) = match app.primary_monitor().ok().flatten() {
        Some(m) => {
            let scale = m.scale_factor();
            let pos = m.position();
            let size = m.size();
            (
                pos.x as f64 / scale + size.width as f64 / scale - GLASS_WIDTH - GLASS_MARGIN,
                pos.y as f64 / scale + GLASS_MARGIN,
            )
        }
        None => (GLASS_MARGIN, GLASS_MARGIN),
    };
    WebviewWindowBuilder::new(app, GLASS_LABEL, WebviewUrl::App("index.html".into()))
        .title("Agent Radar")
        .inner_size(GLASS_WIDTH, GLASS_START_HEIGHT)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .resizable(false)
        .shadow(false)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Brings the main window back and tells the UI the floating panel is gone.
fn restore_main(app: &AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
    let _ = app.emit("glass-closed", ());
}

/// Glass mode on: open the floating panel and hide the main window.
/// Glass mode off: close the panel; the window-event handler restores the main window.
/// Async on purpose: creating a window from a synchronous command can deadlock on Windows.
#[tauri::command]
async fn set_compact(on: bool, app: AppHandle) -> Result<(), String> {
    if on {
        open_glass(&app)?; // only hide the main window once the panel exists
        if let Some(main) = app.get_webview_window("main") {
            main.hide().map_err(|e| e.to_string())?;
        }
    } else if let Some(glass) = app.get_webview_window(GLASS_LABEL) {
        glass.close().map_err(|e| e.to_string())?;
    } else {
        restore_main(&app);
    }
    Ok(())
}

/// The floating panel reports its content height so the window grows and shrinks with it.
#[tauri::command]
fn fit_glass(height: f64, window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != GLASS_LABEL {
        return Ok(());
    }
    window
        .set_size(LogicalSize::new(GLASS_WIDTH, clamp_glass_height(height)))
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .on_window_event(|window, event| {
            // However the panel goes away (button, Alt+F4, taskbar), never leave the app with no window.
            if window.label() == GLASS_LABEL && matches!(event, tauri::WindowEvent::Destroyed) {
                restore_main(window.app_handle());
            }
        })
        .setup(|app| {
            let store = Arc::new(EventStore::new(RING_CAPACITY));
            let handle = app.handle().clone();
            let sink = event_sink(store.clone(), Arc::new(move |event| {
                let _ = handle.emit("agent-event", event);
            }));
            // Prompt and reply text is always shown. The watchers still take the flag, which now never changes.
            let capture_text = Arc::new(AtomicBool::new(true));
            let tailer = tailer::Tailer::new(
                sink.clone(),
                capture_text.clone(),
                tailer::claude_projects_dir(),
            );

            // Plan usage: Claude arrives through the collector, Codex is polled from its app-server.
            let usage = Arc::new(UsageStore::new());
            let usage_handle = app.handle().clone();
            let usage_store = usage.clone();
            let usage_sink: UsageSink = Arc::new(move |u: PlanUsage| {
                usage_store.set(u.clone());
                let _ = usage_handle.emit("usage-update", u);
            });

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
            let addr = collector::start_with_status(collector::DEFAULT_ADDR, sink.clone(), tailer.clone(), usage_sink.clone(), status_sink)
                .map_err(|e| Box::<dyn std::error::Error>::from(e))?;
            let agy = agy_watcher::AgyWatcher::new(sink.clone(), capture_text.clone(), agy_watcher::default_roots());
            let opencode = opencode_watcher::OpenCodeWatcher::new(sink.clone(), capture_text.clone());
            let codex = codex_watcher::CodexWatcher::new(sink.clone(), capture_text.clone(), codex_watcher::default_roots());
            let mut native = NativeWorkers { agy, opencode, codex, handles: Vec::new() };
            native.handles.push(native.agy.spawn());
            native.handles.push(native.opencode.spawn());
            native.handles.push(native.codex.spawn());
            if opencode_usage::ENABLED {
                native.handles.push(opencode_usage::spawn(Arc::new(move |report| {
                    *oc_store.lock().unwrap() = report.clone();
                    let _ = oc_handle.emit("opencode-usage", report);
                })));
            }
            native.handles.push(agy_usage::spawn(usage_sink.clone()));
            tailer.spawn();
            let pi = pi_watcher::PiWatcher::new(sink.clone(), capture_text.clone(), pi_watcher::default_roots());
            pi.spawn();
            codex_usage::spawn(usage_sink);
            let assistant = Arc::new(assistant::Assistant::new(
                store.clone(),
                Arc::new(assistant_agy::AgyProvider::detect()),
                // Off unless the user set AGENT_RADAR_ASSISTANT_FALLBACK=opencode and a model.
                assistant_opencode::OpenCodeProvider::from_env().map(|p| Arc::new(p) as Arc<dyn assistant::Provider>),
                assistant::Limits::from_env(),
            ));
            // Every session list from the host (spawn, exit, forget, reconnect) also replays the
            // history of hosted sessions, like the `term_list` command does.
            let to_ui = terminal::commands::tauri_sink(app.handle().clone());
            let pi_events = pi.clone();
            let terminal = Arc::new(terminal::client::TerminalClient::new(
                terminal::client::ClientConfig::for_app(),
                Arc::new(move |event: terminal::client::TermEvent| {
                    if let terminal::client::TermEvent::List(list) = &event {
                        replay_hosted(&pi_events, list);
                    }
                    to_ui(event);
                }),
            ));
            // Ask with "include its terminal": the last 200 lines of the hosted terminal linked to
            // the session, only from a host that already runs (never started for this).
            let tail_client = Arc::downgrade(&terminal);
            assistant.set_terminal_tail(Arc::new(move |sid: &str| {
                let client = tail_client.upgrade()?;
                if !host_running(&client, &terminal::base_dir()) {
                    return None;
                }
                let id = hosted_id_for(&client.list().ok()?, sid)?;
                let lines = client.tail(&id, 200).ok()?;
                if lines.is_empty() { None } else { Some(lines.join("\n")) }
            }));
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
                for (console, session) in console_link::console_links(&list, &link_store.snapshot()) {
                    let _ = client.link(&console, &session);
                }
            });
            app.manage(terminal::commands::TerminalState(terminal.clone()));
            app.manage(AppState {
                pi,
                terminal,
                assistant,
                store,
                usage,
                claude_usage_status,
                opencode_usage,
                collector_addr: addr.to_string(),
                native: Mutex::new(Some(native)),
                sink,
                tailer,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_recent,
            backfill_session,
            clear_events,
            set_compact,
            fit_glass,
            get_usage,
            get_claude_usage_status,
            get_opencode_usage,
            collector_address,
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
                app.state::<AppState>().assistant.cancel();
                // Only disconnect: hosted terminals must outlive Radar.
                app.state::<AppState>().terminal.close();
                if let Some(mut workers) = app.state::<AppState>().native.lock().unwrap().take() {
                    api.prevent_exit();
                    workers.stop();
                    let app = app.clone();
                    std::thread::spawn(move || {
                        workers.join();
                        codex_usage::stop();
                        app.exit(code.unwrap_or(0));
                    });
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
        let mut owner = NativeWorkers { agy, opencode, codex, handles };
        owner.stop();
        std::thread::spawn(move || { owner.join(); assert!(owner.handles.is_empty()); }).join().unwrap();
    }

    #[test]
    fn glass_height_is_clamped() {
        assert_eq!(clamp_glass_height(10.0), GLASS_MIN_HEIGHT);
        assert_eq!(clamp_glass_height(300.0), 300.0);
        assert_eq!(clamp_glass_height(5000.0), GLASS_MAX_HEIGHT);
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
        let info = terminal::protocol::HostInfo { pid: 1, port, token: "t".into(), version: 1 };
        terminal::protocol::write_host_info(&terminal::host_file(&dir), &info).unwrap();
        assert!(!host_running(&client, &dir), "an unrelated listener is not a host");
        drop(listener);
        assert!(!host_running(&client, &dir), "stale host.json (nothing listens): not running");
        assert!(!dir.join("bin").exists(), "no host copy was made: nothing was started");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn glass_height_survives_non_finite_input() {
        assert_eq!(clamp_glass_height(f64::NAN), GLASS_MIN_HEIGHT);
        assert_eq!(clamp_glass_height(f64::INFINITY), GLASS_MIN_HEIGHT);
    }
}
