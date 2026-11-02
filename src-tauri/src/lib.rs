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
use tauri::{Emitter, Manager};

const RING_CAPACITY: usize = 5000;

struct AppState {
    store: Arc<EventStore>,
    collector_addr: String,
    capture_text: Arc<AtomicBool>,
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
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_recent,
            clear_events,
            set_capture_text,
            collector_address
        ])
        .run(tauri::generate_context!())
        .expect("error while running Agent Radar");
}
