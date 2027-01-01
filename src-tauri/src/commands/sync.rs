//! What the « Serveur » page asks of the synchronisation.

use serde::Serialize;
use tauri::State;

use crate::config::SyncConfig;
use crate::state::AppState;
use crate::sync::Status;
use crate::AppHandle;

/// Outcome of the connection test, with settings that may not be saved yet.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Test {
    pub ok: bool,
    /// Why not, in words.
    pub error: Option<String>,
    /// Of the server, to compare with what its setup printed.
    pub fingerprint: Option<String>,
    pub free: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Kept {
    /// For a conversation in the trash: what `sync_restore` takes.
    pub id: String,
    pub title: String,
    pub size: u64,
    /// The computer that wrote it last.
    pub device: String,
    /// Written, or removed when in the trash. In milliseconds.
    pub at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Room {
    pub used: u64,
    pub free: u64,
    pub total: u64,
    /// The largest first.
    pub sessions: Vec<Kept>,
    pub trash: Vec<Kept>,
}

#[tauri::command]
pub async fn sync_status(state: State<'_, AppState>) -> Result<Status, String> {
    Ok(state.sync.status())
}

/// The public key of this computer, to give to the server.
#[tauri::command]
pub async fn sync_key(_state: State<'_, AppState>) -> Result<String, String> {
    Err("pas encore".into())
}

#[tauri::command]
pub async fn sync_test(_state: State<'_, AppState>, _settings: SyncConfig) -> Result<Test, String> {
    Err("pas encore".into())
}

/// Sends and receives what changed, without waiting for the next time.
#[tauri::command]
pub async fn sync_now(_app: AppHandle, state: State<'_, AppState>) -> Result<Status, String> {
    Ok(state.sync.status())
}

#[tauri::command]
pub async fn sync_room(_state: State<'_, AppState>) -> Result<Room, String> {
    Err("pas encore".into())
}

/// Takes a conversation out of the trash of the server.
#[tauri::command]
pub async fn sync_restore(_state: State<'_, AppState>, _id: String) -> Result<Room, String> {
    Err("pas encore".into())
}
