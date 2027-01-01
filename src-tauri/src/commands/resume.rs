//! A heavy conversation that comes from another computer: what going on with it costs.

use serde::Serialize;
use tauri::State;

use crate::state::AppState;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Advice {
    /// Name of the computer it comes from.
    pub device: String,
    /// Tokens of the first request with the whole conversation.
    pub tokens: usize,
    /// The same once Agion has shortened it alone.
    pub shortened: usize,
    /// What the summary by the model costs, in the currency of its connection.
    /// None when its price is not known.
    pub cost: Option<f64>,
    pub currency: String,
    /// Tokens the model reads and writes for this summary.
    pub summary_tokens: usize,
}

/// None: nothing to ask, the message can go.
#[tauri::command]
pub async fn resume_advice(
    _state: State<'_, AppState>,
    _session_id: String,
) -> Result<Option<Advice>, String> {
    Ok(None)
}

/// The user has chosen: this conversation is not asked about again until it
/// comes back from another computer.
#[tauri::command]
pub async fn resume_decided(state: State<'_, AppState>, session_id: String) -> Result<(), String> {
    state.sync.continued_here(&session_id);
    Ok(())
}
