pub mod adapters;
pub mod codex_usage;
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
use std::sync::Arc;
use store::EventStore;
use usage::{PlanUsage, UsageSink, UsageStore};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

const RING_CAPACITY: usize = 5000;

const GLASS_LABEL: &str = "glass";
const GLASS_WIDTH: f64 = 440.0;
const GLASS_START_HEIGHT: f64 = 90.0;
const GLASS_MIN_HEIGHT: f64 = 60.0;
const GLASS_MAX_HEIGHT: f64 = 720.0;
const GLASS_MARGIN: f64 = 24.0;

struct AppState {
    store: Arc<EventStore>,
    usage: Arc<UsageStore>,
    collector_addr: String,
    capture_text: Arc<AtomicBool>,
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
            let sink_store = store.clone();
            let sink: collector::Sink = Arc::new(move |event: AgentEvent| {
                sink_store.push(event.clone());
                let _ = handle.emit("agent-event", event);
            });
            let capture_text = Arc::new(AtomicBool::new(false));
            let tailer = tailer::Tailer::new(
                sink.clone(),
                capture_text.clone(),
                tailer::claude_projects_dir(),
            );
            tailer.spawn();
            // Gentle Shell sessions: no hooks there, so the session folders are watched instead.
            pi_watcher::PiWatcher::new(sink.clone(), capture_text.clone(), pi_watcher::default_roots()).spawn();

            // Plan usage: Claude arrives through the collector, Codex is polled from its app-server.
            let usage = Arc::new(UsageStore::new());
            let usage_handle = app.handle().clone();
            let usage_store = usage.clone();
            let usage_sink: UsageSink = Arc::new(move |u: PlanUsage| {
                usage_store.set(u.clone());
                let _ = usage_handle.emit("usage-update", u);
            });
            codex_usage::spawn(usage_sink.clone());

            let addr = collector::start(collector::DEFAULT_ADDR, sink, tailer, usage_sink)
                .map_err(|e| Box::<dyn std::error::Error>::from(e))?;
            app.manage(AppState {
                store,
                usage,
                collector_addr: addr.to_string(),
                capture_text,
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
            collector_address
        ])
        .build(tauri::generate_context!())
        .expect("error while building Agent Radar")
        .run(|_app, event| {
            // Do not leave a codex app-server behind.
            if let tauri::RunEvent::Exit = event {
                codex_usage::stop();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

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
