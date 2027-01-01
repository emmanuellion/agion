//! The terminal of a conversation.

use tauri::ipc::{Channel, Response};
use tauri::State;

use super::sessions::workspace_of;
use crate::state::AppState;

/// Opens it in the folder of the conversation. An empty block says it has ended.
#[tauri::command]
pub async fn terminal_open(
    state: State<'_, AppState>,
    session_id: String,
    cols: u16,
    rows: u16,
    output: Channel<Response>,
) -> Result<(), String> {
    let folder = workspace_of(state.inner(), Some(&session_id)).await;
    tokio::task::spawn_blocking(move || {
        crate::terminal::open(&session_id, &folder, cols, rows, move |bytes| {
            drop(output.send(Response::new(bytes)))
        })
    })
    .await
    .map_err(|e| format!("terminal interrompu : {e}"))?
}

#[tauri::command]
pub async fn terminal_write(session_id: String, text: String) {
    crate::terminal::write(&session_id, text);
}

#[tauri::command]
pub async fn terminal_resize(session_id: String, cols: u16, rows: u16) {
    crate::terminal::resize(&session_id, cols, rows);
}

#[tauri::command]
pub async fn terminal_close(session_id: String) {
    crate::terminal::close(&session_id);
}

/// What the agent left running for a conversation, with its output.
#[tauri::command]
pub async fn agent_commands(session_id: String) -> Vec<serde_json::Value> {
    crate::tools::shell::jobs::of_session(&session_id)
}

#[tauri::command]
pub async fn stop_agent_command(job_id: u32) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::tools::shell::jobs::stop(job_id).map(drop))
        .await
        .map_err(|e| format!("arrêt interrompu : {e}"))?
}
