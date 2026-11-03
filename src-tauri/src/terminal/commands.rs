//! Tauri commands for embedded terminals (`term_*`). Each runs off the async executor
//! because the first call may have to start the host, and spawning waits for ConPTY.

use super::client::{EventSink, Spawned, TerminalClient};
use super::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

/// Managed Tauri state; the same client is also kept in Radar's `AppState`.
pub struct TerminalState(pub Arc<TerminalClient>);

/// Forwards host events to the webview as `term-output`, `term-exit` and `term-list`.
pub fn tauri_sink(app: AppHandle) -> EventSink {
    Arc::new(move |event| {
        let _ = app.emit(event.name(), event.payload());
    })
}

async fn blocking<T, F>(state: &State<'_, TerminalState>, f: F) -> Result<T, TermError>
where
    T: Send + 'static,
    F: FnOnce(&TerminalClient) -> Result<T, TermError> + Send + 'static,
{
    let client = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || f(&client))
        .await
        .map_err(|_| TermError::internal())?
}

#[tauri::command]
pub async fn term_programs(state: State<'_, TerminalState>) -> Result<Vec<ProgramInfo>, TermError> {
    blocking(&state, |c| c.programs()).await
}

#[tauri::command]
pub async fn term_list(state: State<'_, TerminalState>) -> Result<Vec<SessionInfo>, TermError> {
    blocking(&state, |c| c.list()).await
}

#[tauri::command]
pub async fn term_spawn(
    program: String,
    cwd: String,
    title: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
    resume: Option<String>,
    state: State<'_, TerminalState>,
) -> Result<Spawned, TermError> {
    blocking(&state, move |c| {
        c.spawn_resume(&program, &cwd, title.as_deref(), resume.as_deref(), cols.unwrap_or(120), rows.unwrap_or(30))
    })
    .await
}

#[tauri::command]
pub async fn term_write(id: String, data: String, expected_owner: Option<ExpectedOwner>, state: State<'_, TerminalState>) -> Result<(), TermError> {
    blocking(&state, move |c| match expected_owner {
        Some(owner) => c.write_guarded(&id, &data, &owner),
        None => c.write(&id, &data),
    }).await
}

#[tauri::command]
pub async fn term_resize(id: String, cols: u16, rows: u16, state: State<'_, TerminalState>) -> Result<(), TermError> {
    blocking(&state, move |c| c.resize(&id, cols, rows)).await
}

#[tauri::command]
pub async fn term_kill(id: String, state: State<'_, TerminalState>) -> Result<(), TermError> {
    blocking(&state, move |c| c.kill(&id)).await
}

#[tauri::command]
pub async fn term_forget(id: String, state: State<'_, TerminalState>) -> Result<(), TermError> {
    blocking(&state, move |c| c.forget(&id)).await
}

#[tauri::command]
pub async fn term_attach(id: String, state: State<'_, TerminalState>) -> Result<(), TermError> {
    blocking(&state, move |c| c.attach(&id)).await
}

#[tauri::command]
pub async fn term_detach(id: String, state: State<'_, TerminalState>) -> Result<(), TermError> {
    blocking(&state, move |c| c.detach(&id)).await
}

#[tauri::command]
pub async fn term_tail(id: String, lines: Option<usize>, state: State<'_, TerminalState>) -> Result<Vec<String>, TermError> {
    blocking(&state, move |c| c.tail(&id, lines.unwrap_or(50))).await
}
