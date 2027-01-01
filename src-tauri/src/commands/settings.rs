//! Settings, skills, memory and the audit log, as the interface reads and saves them.

use crate::AppHandle;
use serde_json::{json, Value};
use tauri::{Emitter, State};

use crate::audit;
use crate::config::{self, Config};
use crate::server;
use crate::state::AppState;
use crate::tools::{ToolInfo, ToolRegistry};

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> Result<Config, String> {
    Ok(state.config.read().await.clone())
}

/// Every tool the app ships, with the capability each one needs.
#[tauri::command]
pub async fn list_tools() -> Result<Vec<ToolInfo>, String> {
    Ok(ToolRegistry::catalog())
}

/// The interface is alive: called every second by the window. The watch
/// reloads the webview when it stops answering.
#[tauri::command]
pub async fn ui_seen(state: State<'_, AppState>) -> Result<(), String> {
    state.seen.store(
        crate::sessions::now_ms() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
    Ok(())
}

#[tauri::command]
pub async fn list_skills(state: State<'_, AppState>) -> Result<Vec<crate::skills::Skill>, String> {
    Ok(crate::skills::list(&state.paths.data_dir))
}

/// Saves a skill. A new one, sent without an id, is switched on at once.
#[tauri::command]
pub async fn save_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    skill: crate::skills::Skill,
) -> Result<crate::skills::Skill, String> {
    let new = skill.id.is_empty();
    let skill = crate::skills::save(&state.paths.data_dir, skill)?;
    if new {
        switch_on(&app, &state, &skill.id).await?;
    }
    Ok(skill)
}

async fn switch_on(app: &AppHandle, state: &AppState, id: &str) -> Result<(), String> {
    let mut config = state.config.read().await.clone();
    if !config.agent.enabled_skills.iter().any(|known| known == id) {
        config.agent.enabled_skills.push(id.into());
        state.update_config(config).await?;
        // The interface holds its own copy of the settings: it reads them again.
        let _ = app.emit("agion://config", ());
    }
    Ok(())
}

#[tauri::command]
pub async fn delete_skill(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::skills::delete(&state.paths.data_dir, &id)
}

/// The skills the other agents of this computer have.
#[tauri::command]
pub async fn list_other_skills(
    state: State<'_, AppState>,
) -> Result<Vec<crate::skills::import::Source>, String> {
    let data_dir = state.paths.data_dir.clone();
    tokio::task::spawn_blocking(move || crate::skills::import::sources(&data_dir))
        .await
        .map_err(|e| e.to_string())
}

/// Copies a skill of another agent, switched on at once: it was picked to be used.
#[tauri::command]
pub async fn import_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<crate::skills::Skill, String> {
    let data_dir = state.paths.data_dir.clone();
    let skill =
        tokio::task::spawn_blocking(move || crate::skills::import::import(&data_dir, &path))
            .await
            .map_err(|e| e.to_string())??;
    switch_on(&app, &state, &skill.id).await?;
    Ok(skill)
}

#[tauri::command]
pub async fn list_plugins(
    state: State<'_, AppState>,
) -> Result<Vec<crate::plugins::Plugin>, String> {
    Ok(crate::plugins::list(&state.paths.data_dir))
}

/// Installs a plugin from a folder or a repository, or updates it.
#[tauri::command]
pub async fn install_plugin(
    state: State<'_, AppState>,
    source: String,
) -> Result<crate::plugins::Installed, String> {
    crate::plugins::install(&state.paths.data_dir, &source).await
}

#[tauri::command]
pub async fn delete_plugin(state: State<'_, AppState>, name: String) -> Result<(), String> {
    // Forgotten first: a later plugin of that name must start switched off.
    let mut config = state.config.read().await.clone();
    config.plugins.retain(|plugin| plugin.name != name);
    state.update_config(config).await?;
    crate::plugins::remove(&state.paths.data_dir, &name)
}

#[tauri::command]
pub async fn save_config(state: State<'_, AppState>, config: Config) -> Result<Config, String> {
    state.update_config(config).await
}

#[tauri::command]
pub async fn get_app_info(app: AppHandle, state: State<'_, AppState>) -> Result<Value, String> {
    let cfg = state.config.read().await.clone();
    let binary = server::resolve_binary(&app).ok();
    let model = cfg
        .model_path
        .as_deref()
        .map(config::model_info)
        .map(|info| json!(info));
    let session_count = state.sessions.read().await.len();
    let server_status = state.server.lock().await.status();
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "data_dir": state.paths.data_dir,
        "workspace": cfg.agent.workspace,
        "settings_file": state.paths.settings_file,
        "sessions_dir": state.paths.sessions_dir,
        "logs_dir": state.paths.logs_dir,
        "models_dir": state.paths.models_dir,
        "audit_log": state.paths.audit_log,
        "model_path": cfg.model_path,
        "model": model,
        "server_binary": binary.map(|p| p.to_string_lossy().to_string()),
        "session_count": session_count,
        "server": server_status
    }))
}

#[tauri::command]
pub async fn list_memories(
    state: State<'_, AppState>,
) -> Result<Vec<crate::memory::MemoryEntry>, String> {
    Ok(crate::memory::entries(&state.paths.data_dir))
}

#[tauri::command]
pub async fn read_memory(state: State<'_, AppState>, name: String) -> Result<String, String> {
    crate::memory::read(&state.paths.data_dir, &name)
}

/// Creates or replaces a memory, with the limits the agent has.
#[tauri::command]
pub async fn save_memory(
    state: State<'_, AppState>,
    name: String,
    content: String,
) -> Result<crate::memory::MemoryEntry, String> {
    crate::memory::remember(&state.paths.data_dir, &name, &content)
}

#[tauri::command]
pub async fn delete_memory(state: State<'_, AppState>, name: String) -> Result<(), String> {
    crate::memory::forget(&state.paths.data_dir, &name).map(|_| ())
}

#[tauri::command]
pub async fn get_audit_tail(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<String, String> {
    Ok(audit::tail(
        &state.paths.audit_log,
        limit.unwrap_or(100).clamp(1, 1000),
    ))
}
