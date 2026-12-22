//! The local model and its server, the API connections, their usage and credit.

use std::collections::BTreeMap;

use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

use crate::config::{self, Config, ModelCandidate};
use crate::events::ServerStatus;
use crate::server;
use crate::state::AppState;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ApiProbe {
    pub models: Vec<String>,
    /// Context window per model, for the services that publish it.
    pub context_windows: std::collections::HashMap<String, u64>,
    pub latency_ms: u64,
}

#[tauri::command]
pub async fn test_api_connection(
    state: State<'_, AppState>,
    base_url: String,
    api_key: String,
    headers: BTreeMap<String, String>,
) -> Result<ApiProbe, String> {
    fetch_models(&state.http, &base_url, &api_key, &headers, std::time::Duration::from_secs(20)).await
}

/// The models a service publishes on /models.
pub(crate) async fn fetch_models(
    http: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    headers: &BTreeMap<String, String>,
    timeout: std::time::Duration,
) -> Result<ApiProbe, String> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("URL de base vide".into());
    }
    let key = if api_key.trim().is_empty() {
        std::env::var("AGION_API_KEY").unwrap_or_default()
    } else {
        api_key.trim().to_string()
    };
    let endpoint = format!("{base}/models");
    let started = std::time::Instant::now();
    // No conversation here: any stable text does.
    let headers = crate::llm::connection_headers(headers, &key, "models")?;
    let response = http
        .get(&endpoint)
        .timeout(timeout)
        .header("Accept", "application/json")
        .headers(headers)
        .send()
        .await
        .map_err(|error| format!("connexion impossible : {error}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "l'API a répondu {status} sur /models : {}",
            body.chars().take(300).collect::<String>()
        ));
    }
    let value: Value = serde_json::from_str(&body)
        .map_err(|error| format!("réponse /models invalide : {error}"))?;
    let (models, context_windows) = parse_models(&value);
    Ok(ApiProbe {
        models,
        context_windows,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

/// Model ids of a /models answer, with the context window of those that
/// publish it.
pub(crate) fn parse_models(value: &Value) -> (Vec<String>, std::collections::HashMap<String, u64>) {
    let mut models = Vec::new();
    let mut context_windows = std::collections::HashMap::new();
    let items = ["data", "models"]
        .iter()
        .filter_map(|list| value.get(*list).and_then(|value| value.as_array()))
        .flatten();
    for item in items {
        let id = item
            .get("id")
            .or_else(|| item.get("name"))
            .and_then(|value| value.as_str());
        let Some(id) = id else { continue };
        if !models.iter().any(|existing| existing == id) {
            models.push(id.to_string());
        }
        let window = ["context_window", "context_length"]
            .iter()
            .find_map(|key| item.get(*key).and_then(|value| value.as_u64()));
        if let Some(window) = window {
            context_windows.insert(id.to_string(), window);
        }
    }
    (models, context_windows)
}

#[tauri::command]
pub async fn list_models(state: State<'_, AppState>) -> Result<Vec<ModelCandidate>, String> {
    let cfg = state.config.read().await.clone();
    let extra = vec![state.paths.models_dir.clone()];
    let mut models = config::discover_models(&extra);

    if let Some(configured) = cfg.model_path.as_deref() {
        let info = config::model_info(configured);
        if info.exists && !models.iter().any(|m| m.path == info.path) {
            models.insert(
                0,
                ModelCandidate {
                    path: info.path,
                    name: info.name,
                    size: info.size,
                    source: "Modèle actuel".into(),
                },
            );
        }
    }
    Ok(models)
}

#[tauri::command]
pub async fn import_model(state: State<'_, AppState>, path: String) -> Result<Config, String> {
    let source = config::expand_tilde(&path);
    let models_dir = state.paths.models_dir.clone();
    let destination =
        tauri::async_runtime::spawn_blocking(move || config::import_model(&models_dir, &source))
            .await
            .map_err(|e| format!("import interrompu : {e}"))??;

    let mut cfg = state.config.read().await.clone();
    cfg.model_path = Some(destination.to_string_lossy().to_string());
    config::apply_model_defaults(&mut cfg, &destination);
    state.update_config(cfg).await
}

#[tauri::command]
pub async fn server_status(state: State<'_, AppState>) -> Result<ServerStatus, String> {
    Ok(state.server.lock().await.status())
}

#[tauri::command]
pub async fn server_logs(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<String, String> {
    let server = state.server.lock().await;
    Ok(server.log_tail(limit.unwrap_or(200).clamp(1, 2000)))
}

#[tauri::command]
pub async fn server_start(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ServerStatus, String> {
    start_server(&app, state.inner()).await
}

pub async fn start_server(app: &AppHandle, state: &AppState) -> Result<ServerStatus, String> {
    let cfg = state.config.read().await.clone();
    let Some(model) = cfg.model_path.clone() else {
        return Err(
            "Aucun modèle sélectionné. Ouvre les réglages et choisis un fichier .gguf.".into(),
        );
    };

    let (status, generation, api_key) = {
        let mut server = state.server.lock().await;
        let status = server.start(app, &cfg.server, &model)?;
        (status, server.generation(), server.api_key())
    };
    let _ = app.emit("agion://server", &status);

    let app_handle = app.clone();
    let state_clone = state.clone();
    let port = status.port;
    let timeout = cfg.server.startup_timeout_secs;
    tauri::async_runtime::spawn(async move {
        server::monitor(app_handle, state_clone, generation, port, timeout, api_key).await;
    });

    Ok(status)
}

#[tauri::command]
pub async fn server_stop(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ServerStatus, String> {
    let status = {
        let mut server = state.server.lock().await;
        server.stop();
        server.status()
    };
    let _ = app.emit("agion://server", &status);
    Ok(status)
}

#[tauri::command]
pub async fn server_restart(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ServerStatus, String> {
    {
        let mut server = state.server.lock().await;
        server.stop();
    }
    start_server(&app, state.inner()).await
}

/// What an API connection consumed, by model and period.
#[tauri::command]
pub async fn get_api_usage(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<crate::usage::Summary, String> {
    Ok(crate::usage::summary(&state.paths.data_dir, &profile_id))
}

/// Remembers the balance the user reads at the service right now.
#[tauri::command]
pub async fn set_credit_reference(
    state: State<'_, AppState>,
    profile_id: String,
    amount: f64,
    currency: String,
    spent: Option<f64>,
) -> Result<crate::usage::Summary, String> {
    crate::usage::set_reference(&state.paths.data_dir, &profile_id, amount, &currency, spent)
}

#[tauri::command]
pub async fn clear_credit_reference(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<crate::usage::Summary, String> {
    crate::usage::clear_reference(&state.paths.data_dir, &profile_id)
}

/// Price of a model per million tokens; None forgets it.
#[tauri::command]
pub async fn set_model_price(
    state: State<'_, AppState>,
    profile_id: String,
    model: String,
    price: Option<crate::usage::Price>,
    currency: Option<String>,
) -> Result<crate::usage::Summary, String> {
    crate::usage::set_price(
        &state.paths.data_dir,
        &profile_id,
        &model,
        price,
        currency.as_deref(),
    )
}

/// Credit under which the user is warned; None goes back to the default.
#[tauri::command]
pub async fn set_credit_alert(
    state: State<'_, AppState>,
    profile_id: String,
    amount: Option<f64>,
) -> Result<crate::usage::Summary, String> {
    crate::usage::set_alert(&state.paths.data_dir, &profile_id, amount)
}

/// What a conversation cost, at the prices set for its connections.
#[tauri::command]
pub async fn get_session_cost(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<crate::usage::SessionCost, String> {
    Ok(crate::usage::session_cost(&state.paths.data_dir, &session_id))
}

/// What the service says is left on the account; None when it does not tell.
#[tauri::command]
pub async fn fetch_api_credit(
    state: State<'_, AppState>,
    base_url: String,
    api_key: String,
) -> Result<Option<crate::usage::Credit>, String> {
    let key = if api_key.trim().is_empty() {
        std::env::var("AGION_API_KEY").unwrap_or_default()
    } else {
        api_key.trim().to_string()
    };
    crate::usage::fetch_credit(&state.http, &base_url, &key).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn models_are_read_from_data_and_models_lists() {
        let value = json!({
            "data": [{"id": "a", "context_window": 8192}, {"name": "b"}, {"id": "a"}],
            "models": [{"name": "c", "context_length": 4096}, {"id": "b"}, {}]
        });
        let (models, windows) = parse_models(&value);
        assert_eq!(models, ["a", "b", "c"]);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows["a"], 8192);
        assert_eq!(windows["c"], 4096);
        assert!(parse_models(&json!({})).0.is_empty());
    }
}
