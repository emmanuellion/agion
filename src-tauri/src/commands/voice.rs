use tauri::State;

use crate::state::AppState;
use crate::voice::{self, VoiceResult, VoiceStatus};

/// State of the dictation engine: off, missing, downloading, loading, ready or failed.
#[tauri::command]
pub async fn voice_status() -> VoiceStatus {
    voice::status()
}

/// Loads the model now, without waiting for a first dictation.
#[tauri::command]
pub async fn voice_start(state: State<'_, AppState>) -> Result<VoiceStatus, String> {
    let dir = state.paths.data_dir.clone();
    tokio::task::spawn_blocking(move || voice::start(&dir))
        .await
        .map_err(|e| format!("démarrage du moteur Whisper interrompu : {e}"))
}

/// Downloads the model of the dictation then loads it, in the background:
/// `voice_status` tells how far it is.
#[tauri::command]
pub async fn voice_install(state: State<'_, AppState>) -> Result<(), String> {
    tauri::async_runtime::spawn(voice::install(state.inner().clone()));
    Ok(())
}

/// Removes the downloaded model. Also stops a download.
#[tauri::command]
pub async fn voice_remove(state: State<'_, AppState>) -> Result<(), String> {
    voice::remove(&state.paths.data_dir).await
}

/// Adds a chunk of recorded audio (base64 f32le, 16 kHz mono) to the dictation
/// of `session`. `last` transcribes all of it and ends the dictation.
#[tauri::command]
pub async fn voice_transcribe(
    state: State<'_, AppState>,
    session: u64,
    chunk: String,
    language: String,
    last: bool,
) -> Result<VoiceResult, String> {
    let dir = state.paths.data_dir.clone();
    tokio::task::spawn_blocking(move || voice::transcribe(&dir, session, &chunk, &language, last))
        .await
        .map_err(|e| format!("transcription interrompue : {e}"))?
}

/// Drops the audio of a dictation the user gave up on.
#[tauri::command]
pub async fn voice_cancel(session: u64) {
    voice::cancel(session);
}
