//! What the « Serveur » page asks of the synchronisation.

use serde::Serialize;
use tauri::State;

use crate::config::SyncConfig;
use crate::state::AppState;
use crate::sync::{Room, Status};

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

#[tauri::command]
pub async fn sync_status(state: State<'_, AppState>) -> Result<Status, String> {
    Ok(state.sync.status())
}

/// The public key of this computer, to give to the server.
#[tauri::command]
pub async fn sync_key(state: State<'_, AppState>) -> Result<String, String> {
    let name = crate::sync::device_name(&state.config.read().await.sync);
    crate::sync::link::public_key(&state.paths.data_dir, &name).await
}

#[tauri::command]
pub async fn sync_test(state: State<'_, AppState>, settings: SyncConfig) -> Result<Test, String> {
    let data_dir = &state.paths.data_dir;
    let tried = crate::sync::try_out(data_dir, &settings).await;
    let fingerprint = crate::sync::link::fingerprint(data_dir, &settings).await;
    Ok(match tried {
        Ok(space) => Test {
            ok: true,
            error: None,
            fingerprint,
            free: space.free,
            total: space.total,
        },
        Err(error) => Test {
            error: Some(error.to_string()),
            fingerprint,
            ..Test::default()
        },
    })
}

/// The server was installed again: its next identity is taken as the right one.
#[tauri::command]
pub async fn sync_forget(state: State<'_, AppState>, settings: SyncConfig) -> Result<(), String> {
    crate::sync::link::forget(&state.paths.data_dir, &settings).await;
    Ok(())
}

/// Sends and receives what changed, without waiting for the next time.
#[tauri::command]
pub async fn sync_now(state: State<'_, AppState>) -> Result<Status, String> {
    Ok(state.sync.now(&state.local()).await)
}

#[tauri::command]
pub async fn sync_room(state: State<'_, AppState>) -> Result<Room, String> {
    let room = state.sync.room(&state.local()).await;
    room.map_err(|error| error.to_string())
}

/// Takes a conversation out of the trash of the server.
#[tauri::command]
pub async fn sync_restore(state: State<'_, AppState>, id: String) -> Result<Room, String> {
    let local = state.local();
    state.sync.restore(&local, &id).await?;
    state.sync.now(&local).await;
    sync_room(state).await
}
