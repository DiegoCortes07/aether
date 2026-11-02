pub mod adapters;
pub mod collector;
pub mod model;
pub mod store;
pub mod tailer;
pub mod transcript;

use model::AgentEvent;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use store::EventStore;
use std::sync::Mutex;
use tauri::{Emitter, LogicalSize, Manager};

const RING_CAPACITY: usize = 5000;

struct AppState {
    store: Arc<EventStore>,
    collector_addr: String,
    capture_text: Arc<AtomicBool>,
    /// Window size to restore when leaving compact mode.
    full_size: Mutex<Option<(f64, f64)>>,
}

#[tauri::command]
fn get_recent(state: tauri::State<AppState>) -> Vec<AgentEvent> {
    state.store.snapshot()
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

const FULL_MIN: (f64, f64) = (760.0, 480.0);
const FULL_DEFAULT: (f64, f64) = (1180.0, 760.0);
const COMPACT_MIN: (f64, f64) = (340.0, 180.0);
const COMPACT_SIZE: (f64, f64) = (460.0, 250.0);

/// Compact mode: a small always-on-top window. Leaving it restores the previous size.
#[tauri::command]
fn set_compact(
    on: bool,
    window: tauri::WebviewWindow,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    let err = |e: tauri::Error| e.to_string();
    let mut full_size = state.full_size.lock().unwrap();
    if on {
        if full_size.is_none() {
            let scale = window.scale_factor().map_err(err)?;
            let size = window.inner_size().map_err(err)?.to_logical::<f64>(scale);
            *full_size = Some((size.width, size.height));
        }
        // Lower the minimum first, otherwise the larger minimum blocks the shrink.
        window
            .set_min_size(Some(LogicalSize::new(COMPACT_MIN.0, COMPACT_MIN.1)))
            .map_err(err)?;
        window
            .set_size(LogicalSize::new(COMPACT_SIZE.0, COMPACT_SIZE.1))
            .map_err(err)?;
        window.set_always_on_top(true).map_err(err)?;
    } else {
        window.set_always_on_top(false).map_err(err)?;
        window
            .set_min_size(Some(LogicalSize::new(FULL_MIN.0, FULL_MIN.1)))
            .map_err(err)?;
        let (w, h) = full_size.take().unwrap_or(FULL_DEFAULT);
        window.set_size(LogicalSize::new(w, h)).map_err(err)?;
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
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
            let addr = collector::start(collector::DEFAULT_ADDR, sink, tailer)
                .map_err(|e| Box::<dyn std::error::Error>::from(e))?;
            app.manage(AppState {
                store,
                collector_addr: addr.to_string(),
                capture_text,
                full_size: Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_recent,
            clear_events,
            set_capture_text,
            set_compact,
            collector_address
        ])
        .run(tauri::generate_context!())
        .expect("error while running Agent Radar");
}
