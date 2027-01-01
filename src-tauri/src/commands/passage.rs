//! Opens and closes the passage to the server.

use tauri::State;

use crate::passage::Status;
use crate::state::AppState;
use crate::AppHandle;

#[tauri::command]
pub async fn get_passage(_state: State<'_, AppState>) -> Result<Status, String> {
    Err("pas encore".into())
}

#[tauri::command]
pub async fn open_passage(
    _app: AppHandle,
    _state: State<'_, AppState>,
    _session_id: String,
    _minutes: u32,
    _passphrase: String,
) -> Result<Status, String> {
    Err("pas encore".into())
}

#[tauri::command]
pub async fn close_passage(_app: AppHandle, _state: State<'_, AppState>) -> Result<Status, String> {
    Err("pas encore".into())
}
