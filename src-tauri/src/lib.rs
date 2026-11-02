pub mod adapters;
pub mod agy_session;
pub mod agy_watcher;
pub mod opencode_process;
pub mod opencode_session;
pub mod opencode_watcher;
pub mod codex_usage;
pub mod opencode_usage;
pub mod collector;
pub mod linefeed;
pub mod model;
pub mod pi_session;
pub mod pi_watcher;
pub mod store;
pub mod tailer;
pub mod timeutil;
pub mod transcript;
pub mod usage;

use model::AgentEvent;
use std::sync::atomic::{AtomicBool, Ordering};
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
    handles: Vec<std::thread::JoinHandle<()>>,
}
impl NativeWorkers {
    fn stop(&self) {
        self.agy.stop();
        self.opencode.stop();
        opencode_usage::stop();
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
    capture_text: Arc<AtomicBool>,
    native: Mutex<Option<NativeWorkers>>,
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
}

/// Turns assistant message text on or off. Off by default; text is filtered here in Rust, so it
/// never reaches the UI while disabled.
#[tauri::command]
fn set_capture_text(on: bool, state: tauri::State<AppState>) {
    state.capture_text.store(on, Ordering::Relaxed);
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
            let capture_text = Arc::new(AtomicBool::new(false));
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
            let mut native = NativeWorkers { agy, opencode, handles: Vec::new() };
            native.handles.push(native.agy.spawn());
            native.handles.push(native.opencode.spawn());
            native.handles.push(opencode_usage::spawn(Arc::new(move |report| {
                *oc_store.lock().unwrap() = report.clone();
                let _ = oc_handle.emit("opencode-usage", report);
            })));
            tailer.spawn();
            pi_watcher::PiWatcher::new(sink, capture_text.clone(), pi_watcher::default_roots()).spawn();
            codex_usage::spawn(usage_sink);
            app.manage(AppState {
                store,
                usage,
                claude_usage_status,
                opencode_usage,
                collector_addr: addr.to_string(),
                capture_text,
                native: Mutex::new(Some(native)),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_recent,
            clear_events,
            set_capture_text,
            set_compact,
            fit_glass,
            get_usage,
            get_claude_usage_status,
            get_opencode_usage,
            collector_address
        ])
        .build(tauri::generate_context!())
        .expect("error while building Agent Radar")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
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
        let opencode = opencode_watcher::OpenCodeWatcher::new(sink, capture);
        opencode.stop(); // No real CLI invocation in this lifecycle check.
        let handles = vec![agy.spawn(), opencode.spawn()];
        let mut owner = NativeWorkers { agy, opencode, handles };
        owner.stop();
        std::thread::spawn(move || { owner.join(); assert!(owner.handles.is_empty()); }).join().unwrap();
    }

    #[test]
    fn glass_height_is_clamped() {
        assert_eq!(clamp_glass_height(10.0), GLASS_MIN_HEIGHT);
        assert_eq!(clamp_glass_height(300.0), 300.0);
        assert_eq!(clamp_glass_height(5000.0), GLASS_MAX_HEIGHT);
    }

    #[test]
    fn glass_height_survives_non_finite_input() {
        assert_eq!(clamp_glass_height(f64::NAN), GLASS_MIN_HEIGHT);
        assert_eq!(clamp_glass_height(f64::INFINITY), GLASS_MIN_HEIGHT);
    }
}
