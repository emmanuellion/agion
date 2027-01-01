//! Search by meaning: its model, and the search itself.

use crate::AppHandle;
use tauri::State;

use super::sessions::SearchHit;
use crate::meaning::{self, MeaningStatus};
use crate::state::AppState;

#[tauri::command]
pub async fn meaning_status(state: State<'_, AppState>) -> Result<MeaningStatus, String> {
    Ok(meaning::status(&state.paths.data_dir))
}

/// Downloads the model and reads the conversations, in the background:
/// `meaning_status` tells how far it is.
#[tauri::command]
pub async fn meaning_install(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    tauri::async_runtime::spawn(meaning::install(app, state.inner().clone()));
    Ok(())
}

/// Removes the model and its index. Also stops a download.
#[tauri::command]
pub async fn meaning_remove(state: State<'_, AppState>) -> Result<(), String> {
    meaning::remove(&state.paths.data_dir).await
}

/// The conversations closest in meaning, best first. What was written since the
/// last search is read just after, for the next one.
#[tauri::command]
pub async fn search_by_meaning(
    app: AppHandle,
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchHit>, String> {
    const MAX_HITS: usize = 6;
    let query = query.trim();
    if query.chars().count() < 3 {
        return Ok(Vec::new());
    }
    let found = meaning::search(&app, state.inner(), query, MAX_HITS).await?;
    tauri::async_runtime::spawn(meaning::refresh(app, state.inner().clone()));
    Ok(found
        .into_iter()
        .map(|(id, snippet)| SearchHit { id, snippet })
        .collect())
}
