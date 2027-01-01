//! New versions of Agion: looked for on the releases page of the project,
//! downloaded without a word, installed when the user says so.

use std::sync::Mutex;
use std::time::Duration;

use crate::AppHandle;
use tauri::{Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::state::AppState;

/// Leaves the launch its place on the disk and the network.
const FIRST_CHECK: Duration = Duration::from_secs(15);
const EVERY: Duration = Duration::from_secs(6 * 3600);

/// The version waiting for the user, its signature already checked.
// shortcut: the installer (about 50 MB) waits in memory, write it to disk and check it again if it grows
#[derive(Default)]
pub struct Ready(Mutex<Option<(Update, Vec<u8>)>>);

impl Ready {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(Update, Vec<u8>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn version(&self) -> Option<String> {
        self.lock()
            .as_ref()
            .map(|(update, _)| update.version.clone())
    }
}

/// Looks for a new version for the life of the app, as long as the settings
/// allow it. A build made to develop Agion never replaces itself.
pub async fn watch(app: AppHandle, state: AppState) {
    if cfg!(debug_assertions) {
        return;
    }
    tokio::time::sleep(FIRST_CHECK).await;
    loop {
        if state.config.read().await.ui.auto_update {
            // Offline, or a release still being published: the next check will do.
            if let Err(error) = download(&app).await {
                crate::note!("recherche de mise à jour impossible : {error}");
            }
        }
        tokio::time::sleep(EVERY).await;
    }
}

async fn download(app: &AppHandle) -> tauri_plugin_updater::Result<()> {
    let Some(update) = app.updater()?.check().await? else {
        return Ok(());
    };
    let ready = app.state::<Ready>();
    if ready.version().as_ref() == Some(&update.version) {
        return Ok(());
    }
    // Refuses a file that the key of the project did not sign.
    let bytes = update.download(|_, _| {}, || {}).await?;
    let version = update.version.clone();
    *ready.lock() = Some((update, bytes));
    let _ = app.emit("agion://update", version);
    Ok(())
}

/// The version ready to install, for a window opened after it was announced.
#[tauri::command]
pub fn update_ready(ready: State<'_, Ready>) -> Option<String> {
    ready.version()
}

/// Installs the version that waits and opens Agion again.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    ready: State<'_, Ready>,
) -> Result<(), String> {
    // Held to the end: no conversation starts while Agion is being replaced.
    let running = state.running.lock().await;
    if !running.is_empty() {
        return Err("Une réponse est en cours. Attends sa fin, ou arrête-la, pour installer la mise à jour.".into());
    }
    let (update, bytes) = ready
        .lock()
        .clone()
        .ok_or("Aucune mise à jour à installer.")?;
    // Windows cannot replace a program that runs, and the installer ends
    // Agion without its usual way out. Elsewhere the restart does it.
    #[cfg(windows)]
    crate::stop_processes(state.inner()).await;
    update
        .install(bytes)
        .map_err(|error| format!("La mise à jour n'a pas pu s'installer : {error}"))?;
    // Reached on macOS only: on Windows the installer opens Agion again.
    app.restart();
}
