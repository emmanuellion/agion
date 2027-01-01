//! Opens and closes the passage to the server.

use tauri::{Emitter, Manager, State};

use crate::passage::{self, Status};
use crate::state::AppState;
use crate::AppHandle;

async fn status(state: &AppState) -> Result<Status, String> {
    let key = state.config.read().await.passage.key.clone();
    tokio::task::spawn_blocking(move || Status {
        open: passage::opened(),
        key: passage::key_state(&crate::config::expand_tilde(&key)),
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_passage(state: State<'_, AppState>) -> Result<Status, String> {
    status(&state).await
}

#[tauri::command]
pub async fn open_passage(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    minutes: u32,
    passphrase: String,
) -> Result<Status, String> {
    if !state.sessions.read().await.contains_key(&session_id) {
        return Err("Cette conversation n'existe plus.".into());
    }
    let key = state.config.read().await.passage.key.clone();
    let id = session_id.clone();
    let open = tokio::task::spawn_blocking(move || {
        let key = crate::config::expand_tilde(&key);
        passage::open(&key, &id, minutes, &passphrase)
    })
    .await
    .map_err(|error| error.to_string())??;
    // Removed while the key was being loaded.
    if !state.sessions.read().await.contains_key(&session_id) {
        let _ = tokio::task::spawn_blocking(passage::close).await;
        return Err("Cette conversation n'existe plus.".into());
    }
    let told = tell(&app, &state).await?;
    tauri::async_runtime::spawn(async move {
        // By the clock of the wall, looked at often: the computer may have slept.
        while passage::opened().as_ref() == Some(&open) {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        let state = app.state::<AppState>().inner().clone();
        let _ = tell(&app, &state).await;
    });
    Ok(told)
}

#[tauri::command]
pub async fn close_passage(app: AppHandle, state: State<'_, AppState>) -> Result<Status, String> {
    let _ = tokio::task::spawn_blocking(passage::close).await;
    tell(&app, &state).await
}

async fn tell(app: &AppHandle, state: &AppState) -> Result<Status, String> {
    let status = status(state).await?;
    let _ = app.emit("agion://passage", &status);
    Ok(status)
}
