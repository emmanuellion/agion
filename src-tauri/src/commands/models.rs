//! The local model and its server, the API connections, their usage and credit.

use std::collections::{BTreeMap, HashMap};

use crate::AppHandle;
use serde_json::Value;
use tauri::{Emitter, State};

use crate::agent::claude_code::others;
use crate::config::{self, Config, ModelCandidate};
use crate::events::ServerStatus;
use crate::server;
use crate::state::AppState;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ApiProbe {
    pub models: Vec<String>,
    /// Context window per model, for the services that publish it.
    pub context_windows: HashMap<String, u64>,
    /// Those published as reading no images.
    pub text_only: Vec<String>,
    /// Those served on /messages and not on /chat/completions.
    pub messages_only: Vec<String>,
    /// Those served on /responses only.
    pub responses_only: Vec<String>,
    /// Those Agion cannot talk to: a format of their own, or no conversation.
    pub left_out: Vec<String>,
    /// Levels of effort per model, where they are known; none for a model that
    /// does not think.
    pub efforts: HashMap<String, Vec<String>>,
    pub latency_ms: u64,
}

#[tauri::command]
pub async fn test_api_connection(
    state: State<'_, AppState>,
    base_url: String,
    api_key: String,
    headers: BTreeMap<String, String>,
    config_dir: Option<String>,
    refresh: Option<bool>,
) -> Result<ApiProbe, String> {
    if refresh == Some(true) {
        crate::agent::forget_models();
    }
    if let Some(program) = config::Program::of(&base_url) {
        return others::models_of(program, &config_dir.unwrap_or_default()).await;
    }
    let mut probe = fetch_models(
        &state.http,
        &base_url,
        &api_key,
        &headers,
        std::time::Duration::from_secs(20),
    )
    .await?;
    if !config::is_loopback(base_url.trim())
        && probe
            .models
            .iter()
            .any(|model| !probe.efforts.contains_key(model))
    {
        if let Some(known) = public_efforts(&state.http).await {
            fill_efforts(&mut probe, &known);
        }
    }
    Ok(probe)
}

/// Has the model of a connection answer one word: many services publish their list
/// to anyone, so reading it says nothing of the key. Gives the time it took, in ms.
#[tauri::command]
pub async fn test_api_model(
    state: State<'_, AppState>,
    profile: config::ApiProfile,
) -> Result<u64, String> {
    let client = crate::llm::ChatClient::for_profile(
        &profile,
        state.http.clone(),
        &state.paths.data_dir,
        "test",
    )?;
    let started = std::time::Instant::now();
    tokio::time::timeout(std::time::Duration::from_secs(60), client.ping())
        .await
        .map_err(|_| "le model n'a pas répondu en 60 secondes".to_string())?
        .map_err(|error| error.to_string())?;
    Ok(started.elapsed().as_millis() as u64)
}

/// Public list of nearly every model, with their levels of effort. Read for the
/// services that do not publish theirs; nothing of the user is sent.
const CATALOGUE: &str = "https://openrouter.ai/api/v1";

/// Levels of effort by name of model, asked once.
async fn public_efforts(http: &reqwest::Client) -> Option<HashMap<String, Vec<String>>> {
    static KNOWN: tokio::sync::OnceCell<HashMap<String, Vec<String>>> =
        tokio::sync::OnceCell::const_new();
    let ask = || async {
        let probe = fetch_public(http).await?;
        let mut known = HashMap::new();
        for id in &probe.models {
            let Some(levels) = probe.efforts.get(id) else {
                continue;
            };
            for name in names(id) {
                known.entry(name).or_insert_with(|| levels.clone());
            }
        }
        Ok::<_, String>(known)
    };
    KNOWN.get_or_try_init(ask).await.ok().cloned()
}

/// Without any key: not even the one fetch_models reads from the environment.
async fn fetch_public(http: &reqwest::Client) -> Result<ApiProbe, String> {
    let request = http
        .get(format!("{CATALOGUE}/models"))
        .timeout(std::time::Duration::from_secs(10));
    let response = request.send().await.map_err(|error| error.to_string())?;
    let value: Value = response.json().await.map_err(|error| error.to_string())?;
    Ok(parse_models(&value))
}

/// How a model may be called from one service to the next, the exact name first:
/// `anthropic/claude-opus-5.6`, `claude-opus-5-6`, with or without its date.
fn names(id: &str) -> Vec<String> {
    let name = id
        .rsplit('/')
        .next()
        .unwrap_or(id)
        .to_lowercase()
        .replace('.', "-");
    let undated = name
        .rsplit_once('-')
        .filter(|(_, end)| end.len() >= 4 && end.bytes().all(|b| b.is_ascii_digit()));
    let undated = undated.map(|(start, _)| start.to_string());
    std::iter::once(name).chain(undated).collect()
}

fn fill_efforts(probe: &mut ApiProbe, known: &HashMap<String, Vec<String>>) {
    for model in &probe.models {
        if probe.efforts.contains_key(model) {
            continue;
        }
        if let Some(levels) = names(model).iter().find_map(|name| known.get(name)) {
            probe.efforts.insert(model.clone(), levels.clone());
        }
    }
}

/// Levels a service publishes for a model, from the least. None when it does not say.
fn efforts(item: &Value) -> Option<Vec<String>> {
    if let Some(levels) = item
        .pointer("/reasoning/supported_efforts")
        .or_else(|| item.pointer("/capabilities/reasoning/effort"))
        .and_then(Value::as_array)
    {
        return Some(known_efforts(levels));
    }
    // It lists what the model takes, and no reasoning: there is nothing to set.
    let takes = item.get("supported_parameters")?.as_array()?;
    (!takes
        .iter()
        .any(|name| name.as_str().is_some_and(|name| name.contains("reasoning"))))
    .then(Vec::new)
}

/// The levels Agion can ask for among those, from the least.
pub(crate) fn known_efforts(levels: &[Value]) -> Vec<String> {
    config::EFFORTS
        .iter()
        .filter(|level| levels.iter().any(|known| known == **level))
        .map(|level| level.to_string())
        .collect()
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
        .headers(headers.clone())
        .send()
        .await
        .map_err(|error| format!("connexion impossible : {error}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        if crate::llm::lacks_key(status.as_u16(), &body, &headers) {
            return Err(
                "Il manque l'API key de ce service : colle-la dans « API key », puis réessaie."
                    .into(),
            );
        }
        return Err(format!(
            "l'API a répondu {status} sur /models : {}",
            body.chars().take(300).collect::<String>()
        ));
    }
    let value: Value = serde_json::from_str(&body)
        .map_err(|error| format!("réponse /models invalide : {error}"))?;
    Ok(ApiProbe {
        latency_ms: started.elapsed().as_millis() as u64,
        ..parse_models(&value)
    })
}

/// Models of a /models answer, with what each service publishes about them.
pub(crate) fn parse_models(value: &Value) -> ApiProbe {
    let mut probe = ApiProbe::default();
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
        let listed = |key: &str| item.get(key).and_then(|value| value.as_array());
        let routes = listed("supported_endpoints").or_else(|| listed("endpoints"));
        // OpenCode names them instead: `"api": {"chat-completions": {…}}`.
        let named = item.get("api").and_then(|value| value.as_object());
        let served = |route: &str| match (routes, named) {
            (Some(all), _) => all
                .iter()
                .filter_map(|path| path.as_str())
                .any(|path| path.ends_with(route)),
            (None, Some(named)) => named.contains_key(&route[1..].replace('/', "-")),
            (None, None) => true,
        };
        let chat = served("/chat/completions");
        let messages = served("/messages");
        if [&probe.models, &probe.left_out]
            .iter()
            .any(|list| list.iter().any(|known| known == id))
        {
            continue;
        }
        // None of them: batches, decisions, or a format of its maker.
        if !chat && !messages && !served("/responses") {
            probe.left_out.push(id.to_string());
            continue;
        }
        probe.models.push(id.to_string());
        if !chat {
            let only = if messages {
                &mut probe.messages_only
            } else {
                &mut probe.responses_only
            };
            only.push(id.to_string());
        }
        let inputs = item
            .pointer("/architecture/input_modalities")
            .or_else(|| item.pointer("/modalities/input"))
            .and_then(|value| value.as_array());
        // « image », or « image/png ».
        let image = |input: &Value| input.as_str().is_some_and(|name| name.starts_with("image"));
        if inputs.is_some_and(|inputs| !inputs.iter().any(image)) {
            probe.text_only.push(id.to_string());
        }
        let window = ["context_window", "context_length"]
            .iter()
            .find_map(|key| item.get(*key).and_then(|value| value.as_u64()))
            .or_else(|| item.pointer("/limit/context")?.as_u64())
            // Hugging Face: by host behind the model, any of which may answer.
            .or_else(|| {
                listed("providers")?
                    .iter()
                    .filter_map(|host| host.get("context_length")?.as_u64())
                    .min()
            });
        if let Some(window) = window {
            probe.context_windows.insert(id.to_string(), window);
        }
        if let Some(levels) = efforts(item) {
            probe.efforts.insert(id.to_string(), levels);
        }
    }
    probe
}

/// The agents of this computer that can be proposed, with their accounts.
#[tauri::command]
pub async fn agent_accounts() -> Result<Vec<others::Agent>, String> {
    Ok(others::agents().await)
}

#[tauri::command]
pub async fn agent_status(
    program: config::Program,
    config_dir: String,
) -> Result<Option<crate::agent::claude_code::Status>, String> {
    others::status_of(program, &config_dir).await
}

/// `everywhere` also reads the folders macOS protects: only when the user asks.
#[tauri::command]
pub async fn list_models(
    everywhere: bool,
    state: State<'_, AppState>,
) -> Result<Vec<ModelCandidate>, String> {
    let cfg = state.config.read().await.clone();
    let extra = vec![state.paths.models_dir.clone()];
    let mut models = config::discover_models(&extra, everywhere);

    if let Some(configured) = cfg.model_path.as_deref() {
        let info = config::model_info(configured);
        if info.exists && !models.iter().any(|m| m.path == info.path) {
            models.insert(
                0,
                ModelCandidate {
                    path: info.path,
                    name: info.name,
                    size: info.size,
                    source: "Model actuel".into(),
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

/// The local model offered to who has none.
#[tauri::command]
pub async fn starter_model() -> Result<crate::starter::Offer, String> {
    tauri::async_runtime::spawn_blocking(crate::starter::offer)
        .await
        .map_err(|e| e.to_string())
}

/// Downloads it and gives its path. `agion://starter` tells the bytes received.
#[tauri::command]
pub async fn install_starter_model(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let told = std::sync::atomic::AtomicU64::new(0);
    let path = crate::starter::install(&state.paths.models_dir, |done| {
        // Every 10 MB: each piece received would flood the window.
        if done >= told.load(std::sync::atomic::Ordering::Relaxed) + 10_000_000 {
            told.store(done, std::sync::atomic::Ordering::Relaxed);
            let _ = app.emit("agion://starter", done);
        }
    })
    .await?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn cancel_starter_model() {
    crate::starter::cancel();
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
            "Aucun model sélectionné. Ouvre les réglages et choisis un fichier .gguf.".into(),
        );
    };

    crate::kv::leave(state).await;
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
    crate::kv::leave(state.inner()).await;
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
    crate::kv::leave(state.inner()).await;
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

/// What every connection consumed lately, by day, project and model.
#[tauri::command]
pub async fn get_usage_report(state: State<'_, AppState>) -> Result<crate::usage::Report, String> {
    let workspace = state.config.read().await.agent.workspace.clone();
    let sessions = state.sessions.read().await;
    Ok(crate::usage::report(&state.paths.data_dir, |id| {
        Some(sessions.get(id)?.project(&workspace))
    }))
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
    Ok(crate::usage::session_cost(
        &state.paths.data_dir,
        &session_id,
    ))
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
        let ApiProbe {
            models,
            context_windows: windows,
            ..
        } = parse_models(&value);
        assert_eq!(models, ["a", "b", "c"]);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows["a"], 8192);
        assert_eq!(windows["c"], 4096);
        assert!(parse_models(&json!({})).models.is_empty());
    }

    #[test]
    fn a_model_has_its_own_levels_of_effort_whoever_serves_it() {
        let public = parse_models(&json!({"data": [
            {"id": "anthropic/claude-opus-5.6", "reasoning": {"supported_efforts": ["max", "xhigh", "high", "medium", "low"]}},
            {"id": "deepseek/deepseek-v4.1-flash-1214", "reasoning": {"supported_efforts": ["max", "high", "low", "none", "inconnu"]}},
            {"id": "bref/bavard", "supported_parameters": ["temperature"]},
            {"id": "flou/penseur", "supported_parameters": ["reasoning"], "reasoning": {"mandatory": false}},
        ]}));
        assert_eq!(
            public.efforts["anthropic/claude-opus-5.6"],
            ["low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(
            public.efforts["deepseek/deepseek-v4.1-flash-1214"],
            ["none", "low", "high", "max"]
        );
        assert!(public.efforts["bref/bavard"].is_empty());
        // It thinks, without saying how much it can.
        assert!(!public.efforts.contains_key("flou/penseur"));

        let known: HashMap<_, _> = public
            .models
            .iter()
            .filter_map(|id| Some((names(id), public.efforts.get(id)?.clone())))
            .flat_map(|(names, levels)| names.into_iter().map(move |name| (name, levels.clone())))
            .collect();
        let mut probe = parse_models(&json!({"data": [
            {"id": "claude-opus-5-6"}, {"id": "deepseek/deepseek-v4.1-flash"}, {"id": "maison"},
            {"id": "bavard", "reasoning": {"supported_efforts": ["high"]}},
        ]}));
        fill_efforts(&mut probe, &known);
        assert_eq!(probe.efforts["claude-opus-5-6"].len(), 5);
        assert_eq!(probe.efforts["deepseek/deepseek-v4.1-flash"][0], "none");
        assert!(!probe.efforts.contains_key("maison"));
        // What the service itself says wins.
        assert_eq!(probe.efforts["bavard"], ["high"]);
    }

    #[test]
    fn a_provider_says_which_models_read_no_images_and_how_they_are_served() {
        let probe = parse_models(&json!({"data": [
            {"id": "claude", "supported_endpoints": ["/messages"]},
            {"id": "claude:batch", "endpoints": ["/api/v1/batches"]},
            {"id": "flash", "supported_endpoints": ["/chat/completions", "/responses"]},
            {"id": "voit", "endpoints": ["/api/v1/chat/completions"], "architecture": {"input_modalities": ["text", "image"]}},
            {"id": "lit", "architecture": {"input_modalities": ["text"]}},
            {"id": "hf", "providers": [{"context_length": 262144}, {"context_length": 131072}, {}]},
        ]}));
        assert_eq!(probe.models, ["claude", "flash", "voit", "lit", "hf"]);
        assert_eq!(probe.messages_only, ["claude"]);
        // Unpublished is not a no.
        assert_eq!(probe.text_only, ["lit"]);
        assert_eq!(probe.context_windows["hf"], 131_072);

        // OpenCode, which names the formats instead of their addresses.
        let probe = parse_models(&json!({"data": [
            {"id": "flash", "api": {"chat-completions": {}}, "limit": {"context": 1_000_000},
             "modalities": {"input": ["text", "image/png"]}, "capabilities": {"reasoning": {"effort": ["low", "high"]}}},
            {"id": "qwen", "api": {"messages": {}}, "modalities": {"input": ["text"]}},
            {"id": "muse", "api": {"responses": {}}},
            {"id": "juge", "api": {"systemone": {}}},
        ]}));
        assert_eq!(probe.models, ["flash", "qwen", "muse"]);
        assert_eq!(probe.responses_only, ["muse"]);
        assert_eq!(probe.left_out, ["juge"]);
        assert_eq!(probe.messages_only, ["qwen"]);
        assert_eq!(probe.text_only, ["qwen"]);
        assert_eq!(probe.context_windows["flash"], 1_000_000);
        assert_eq!(probe.efforts["flash"], ["low", "high"]);
    }
}
