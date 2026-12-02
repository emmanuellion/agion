use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::oneshot;

use crate::agent::{run_agent, AgentError, AgentHost};
use crate::audit;
use crate::config::{self, Config, ModelCandidate, ModelInfo, ModelProvider};
use crate::events::{AgentEvent, ServerStatus};
use crate::llm::LlamaClient;
use crate::local_path::PathInfo;
use crate::server;
use crate::sessions::{self, Message, Session, SessionSummary};
use crate::state::AppState;
use crate::tools::ApprovalRequest;
use base64::Engine as _;

struct TauriHost {
    app: AppHandle,
    state: AppState,
    cancel: Arc<AtomicBool>,
}

impl TauriHost {
    fn new(app: AppHandle, state: AppState, cancel: Arc<AtomicBool>) -> Self {
        Self { app, state, cancel }
    }
}

#[async_trait]
impl AgentHost for TauriHost {
    fn emit(&self, event: AgentEvent) {
        if let AgentEvent::ToolFinished {
            name,
            ok,
            duration_ms,
            output,
            summary,
            session_id,
            ..
        } = &event
        {
            let entry = json!({
                "ts": sessions::now_ms(),
                "kind": "tool",
                "session_id": session_id,
                "tool": name,
                "ok": ok,
                "duration_ms": duration_ms,
                "summary": summary,
                "output": crate::redact::secrets(&crate::tools::truncate_chars(output, 1500).0)
            });
            let path = self.state.paths.audit_log.clone();
            tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
        }
        if let AgentEvent::ApprovalResolved {
            session_id,
            allowed,
            ..
        } = &event
        {
            let entry = json!({
                "ts": sessions::now_ms(),
                "kind": "approval",
                "session_id": session_id,
                "allowed": allowed
            });
            let path = self.state.paths.audit_log.clone();
            tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
        }
        let _ = self.app.emit("agion://agent", &event);
    }

    async fn approve(&self, request: ApprovalRequest) -> bool {
        let (tx, mut rx) = oneshot::channel::<bool>();
        self.state
            .approvals
            .lock()
            .await
            .insert(request.call_id.clone(), tx);
        let started = Instant::now();
        let allowed = loop {
            if self.cancel.load(Ordering::Relaxed) {
                break false;
            }
            if started.elapsed() > Duration::from_secs(300) {
                break false;
            }
            tokio::select! {
                result = &mut rx => break result.unwrap_or(false),
                _ = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
        };
        self.state.approvals.lock().await.remove(&request.call_id);
        allowed
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn cancel_token(&self) -> &AtomicBool {
        self.cancel.as_ref()
    }

    async fn persist(&self, session: &Session) {
        self.state
            .sessions
            .write()
            .await
            .insert(session.id.clone(), session.clone());
        if let Err(error) = sessions::save(&self.state.paths.sessions_dir, session).await {
            eprintln!("agion: sauvegarde de session impossible : {error}");
        }
    }
}

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> Result<Config, String> {
    Ok(state.config.read().await.clone())
}

#[derive(serde::Serialize)]
pub struct ApiProbe {
    pub models: Vec<String>,
    pub latency_ms: u64,
}

#[tauri::command]
pub async fn test_api_connection(
    state: State<'_, AppState>,
    base_url: String,
    api_key: String,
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
    let mut request = state
        .http
        .get(&endpoint)
        .timeout(std::time::Duration::from_secs(20))
        .header("Accept", "application/json");
    if !key.is_empty() {
        request = request.bearer_auth(&key);
    }
    let response = request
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
    let mut models = Vec::new();
    for list in ["data", "models"] {
        if let Some(items) = value.get(list).and_then(|value| value.as_array()) {
            for item in items {
                let id = item
                    .get("id")
                    .or_else(|| item.get("name"))
                    .and_then(|value| value.as_str());
                if let Some(id) = id {
                    if !models.iter().any(|existing| existing == id) {
                        models.push(id.to_string());
                    }
                }
            }
        }
    }
    Ok(ApiProbe {
        models,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

#[tauri::command]
pub async fn list_skills(state: State<'_, AppState>) -> Result<Vec<crate::skills::Skill>, String> {
    Ok(crate::skills::list(&state.paths.data_dir))
}

#[tauri::command]
pub async fn save_skill(
    state: State<'_, AppState>,
    skill: crate::skills::Skill,
) -> Result<crate::skills::Skill, String> {
    crate::skills::save(&state.paths.data_dir, skill)
}

#[tauri::command]
pub async fn delete_skill(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::skills::delete(&state.paths.data_dir, &id)
}

#[tauri::command]
pub async fn save_config(
    _app: AppHandle,
    state: State<'_, AppState>,
    config: Config,
) -> Result<Config, String> {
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
pub async fn model_info(path: String) -> Result<ModelInfo, String> {
    Ok(config::model_info(&path))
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

#[tauri::command]
pub async fn list_sessions(state: State<'_, AppState>) -> Result<Vec<SessionSummary>, String> {
    let sessions = state.sessions.read().await;
    let mut summaries: Vec<SessionSummary> = sessions.values().map(|s| s.summary()).collect();
    summaries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(summaries)
}

#[tauri::command]
pub async fn create_session(state: State<'_, AppState>) -> Result<Session, String> {
    let cfg = state.config.read().await.clone();
    let model = cfg.model_path.as_deref().and_then(|p| {
        std::path::Path::new(p)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
    });
    let session = Session::new(model);
    sessions::save(&state.paths.sessions_dir, &session)
        .await
        .map_err(|e| format!("création de la session : {e}"))?;
    state
        .sessions
        .write()
        .await
        .insert(session.id.clone(), session.clone());
    Ok(session)
}

#[tauri::command]
pub async fn get_session(state: State<'_, AppState>, id: String) -> Result<Session, String> {
    state
        .sessions
        .read()
        .await
        .get(&id)
        .cloned()
        .ok_or_else(|| "session introuvable".to_string())
}

#[tauri::command]
pub async fn delete_session(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if state.running.lock().await.as_deref() == Some(id.as_str()) {
        return Err("impossible de supprimer une conversation en cours de génération".into());
    }
    state.sessions.write().await.remove(&id);
    sessions::delete(&state.paths.sessions_dir, &id)
        .await
        .map_err(|e| format!("suppression : {e}"))
}

#[tauri::command]
pub async fn rename_session(
    state: State<'_, AppState>,
    id: String,
    title: String,
) -> Result<Session, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("titre vide".into());
    }
    let mut session = {
        let sessions = state.sessions.read().await;
        sessions
            .get(&id)
            .cloned()
            .ok_or_else(|| "session introuvable".to_string())?
    };
    session.title = crate::tools::truncate_chars(title, 80).0;
    session.touch();
    sessions::save(&state.paths.sessions_dir, &session)
        .await
        .map_err(|e| format!("enregistrement : {e}"))?;
    state.sessions.write().await.insert(id, session.clone());
    Ok(session)
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    content: String,
) -> Result<(), String> {
    let content = content.trim().to_string();
    if content.is_empty() {
        return Err("message vide".into());
    }
    if content.chars().count() > 100_000 {
        return Err("message trop long (100 000 caractères maximum)".into());
    }

    {
        let mut running = state.running.lock().await;
        if running.is_some() {
            return Err("Une génération est déjà en cours. Arrête-la ou attends la fin.".into());
        }
        *running = Some(session_id.clone());
    }

    let result = prepare_and_spawn(&app, state.inner(), session_id.clone(), content).await;
    if let Err(error) = &result {
        let mut running = state.running.lock().await;
        if running.as_deref() == Some(session_id.as_str()) {
            *running = None;
        }
        eprintln!("agion: envoi impossible : {error}");
    }
    result
}

async fn prepare_and_spawn(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    content: String,
) -> Result<(), String> {
    let mut session = {
        let sessions = state.sessions.read().await;
        sessions
            .get(&session_id)
            .cloned()
            .ok_or_else(|| "session introuvable".to_string())?
    };
    let cfg = state.config.read().await.clone();

    let client = match cfg.model.provider {
        ModelProvider::Local => {
            let (status, api_key) = {
                let server = state.server.lock().await;
                (server.status(), server.api_key())
            };
            if status.state != "running" {
                if status.state == "starting" {
                    return Err("Le serveur est encore en cours de démarrage…".into());
                }
                return Err("Le serveur llama n'est pas démarré. Clique sur « Démarrer ».".into());
            }
            let client = LlamaClient::new(status.port, state.http.clone())
                .with_api_key(api_key)
                .with_local(true);
            if !client.health().await {
                return Err(
                    "Le serveur llama ne répond pas. Redémarre-le depuis les réglages.".into(),
                );
            }
            client
        }
        ModelProvider::Api => {
            if cfg.model.api_base_url.trim().is_empty() {
                return Err("Renseigne l'URL de l'API dans Réglages → Modèle & serveur.".into());
            }
            if cfg.model.api_model.trim().is_empty() {
                return Err(
                    "Renseigne le nom du modèle API dans Réglages → Modèle & serveur.".into(),
                );
            }
            let api_key = if cfg.model.api_key.trim().is_empty() {
                std::env::var("AGION_API_KEY").ok()
            } else {
                Some(cfg.model.api_key.clone())
            };
            LlamaClient::from_url(cfg.model.api_base_url.clone(), state.http.clone())
                .with_api_key(api_key)
                .with_model(Some(cfg.model.api_model.clone()))
        }
    };

    session.maybe_set_title(&content);
    session.messages.push(Message::user(content));
    session.touch();
    state
        .sessions
        .write()
        .await
        .insert(session_id.clone(), session.clone());
    sessions::save(&state.paths.sessions_dir, &session)
        .await
        .map_err(|e| format!("sauvegarde de la session : {e}"))?;

    if let Some(last) = session.messages.last() {
        let _ = app.emit(
            "agion://agent",
            AgentEvent::Message {
                session_id: session_id.clone(),
                message: last.clone(),
            },
        );
    }

    let cancel = Arc::new(AtomicBool::new(false));
    state
        .cancels
        .lock()
        .await
        .insert(session_id.clone(), cancel.clone());
    let host = TauriHost::new(app.clone(), state.clone(), cancel);

    let app_clone = app.clone();
    let state_clone = state.clone();
    let cancel_id = session_id.clone();
    tauri::async_runtime::spawn(async move {
        let outcome = run_agent(
            &host,
            &client,
            &cfg,
            &mut session,
            &state_clone.paths.data_dir,
            &state_clone.paths.resource_dir,
        )
        .await;
        if let Err(error) = &outcome {
            let message = match error {
                AgentError::Cancelled => "Génération annulée.".to_string(),
                AgentError::Llm(e) => format!("{e}"),
            };
            let _ = app_clone.emit(
                "agion://agent",
                AgentEvent::Error {
                    session_id: cancel_id.clone(),
                    message,
                },
            );
        }
        state_clone.cancels.lock().await.remove(&cancel_id);
        let mut running = state_clone.running.lock().await;
        if running.as_deref() == Some(cancel_id.as_str()) {
            *running = None;
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn cancel_run(state: State<'_, AppState>, session_id: String) -> Result<(), String> {
    let cancels = state.cancels.lock().await;
    match cancels.get(&session_id) {
        Some(flag) => {
            flag.store(true, Ordering::SeqCst);
            Ok(())
        }
        None => Err("aucune génération en cours pour cette conversation".into()),
    }
}

#[tauri::command]
pub async fn resolve_approval(
    state: State<'_, AppState>,
    call_id: String,
    allow: bool,
) -> Result<(), String> {
    let sender = state.approvals.lock().await.remove(&call_id);
    match sender {
        Some(sender) => sender
            .send(allow)
            .map_err(|_| "la demande a expiré".to_string()),
        None => Err("demande d'approbation introuvable ou déjà traitée".into()),
    }
}

#[tauri::command]
pub async fn local_path_info(state: State<'_, AppState>, path: String) -> Result<PathInfo, String> {
    let workspace = crate::config::expand_tilde(&state.config.read().await.agent.workspace);
    crate::local_path::info(&path, &workspace)
}

#[tauri::command]
pub async fn open_local_path(
    state: State<'_, AppState>,
    path: String,
    force: Option<bool>,
) -> Result<(), String> {
    let workspace = crate::config::expand_tilde(&state.config.read().await.agent.workspace);
    crate::local_path::open(&path, &workspace, force.unwrap_or(false))
}

#[tauri::command]
pub async fn read_preview(state: State<'_, AppState>, path: String) -> Result<String, String> {
    let root = state.paths.data_dir.join("previews");
    let canonical_root =
        std::fs::canonicalize(&root).map_err(|_| "dossier d'aperçus introuvable".to_string())?;
    let canonical = std::fs::canonicalize(&path).map_err(|_| "aperçu introuvable".to_string())?;
    if !canonical.starts_with(&canonical_root) {
        return Err("aperçu hors du dossier autorisé".into());
    }
    let metadata =
        std::fs::metadata(&canonical).map_err(|e| format!("aperçu inaccessible : {e}"))?;
    if metadata.len() > 12 * 1024 * 1024 {
        return Err("aperçu trop volumineux (12 Mo maximum)".into());
    }
    let bytes =
        std::fs::read(&canonical).map_err(|e| format!("lecture de l'aperçu impossible : {e}"))?;
    let mime = match canonical
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/png",
    };
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[derive(serde::Serialize)]
pub struct TreeEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub children: Vec<TreeEntry>,
}

fn build_tree(
    guard: &crate::security::PathGuard,
    path: &std::path::Path,
    depth: u32,
    remaining: &mut usize,
) -> Vec<TreeEntry> {
    if depth == 0 || *remaining == 0 {
        return Vec::new();
    }
    let Ok(read) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in read.flatten() {
        if *remaining == 0 {
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || matches!(
                name.as_str(),
                "node_modules" | "target" | "release" | "vendor" | "dist"
            )
        {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        *remaining -= 1;
        let child_path = entry.path();
        entries.push(TreeEntry {
            name,
            path: guard.pretty(&child_path),
            is_dir: metadata.is_dir(),
            children: if metadata.is_dir() {
                build_tree(guard, &child_path, depth - 1, remaining)
            } else {
                Vec::new()
            },
        });
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    entries
}

#[tauri::command]
pub async fn workspace_tree(
    state: State<'_, AppState>,
    path: Option<String>,
    depth: Option<u32>,
) -> Result<Vec<TreeEntry>, String> {
    let cfg = state.config.read().await.clone();
    let workspace = crate::config::expand_tilde(&cfg.agent.workspace);
    let guard = crate::security::PathGuard::new(&workspace, cfg.agent.allow_outside_workspace);
    let root = match path {
        Some(path) if !path.trim().is_empty() => guard.resolve(&path)?.path,
        _ => workspace,
    };
    if !root.is_dir() {
        return Err("le dossier demandé n'existe pas".into());
    }
    let mut remaining = 500usize;
    Ok(build_tree(
        &guard,
        &root,
        depth.unwrap_or(2).clamp(1, 4),
        &mut remaining,
    ))
}

#[tauri::command]
pub async fn undo_last(state: State<'_, AppState>) -> Result<String, String> {
    crate::backup::undo_last(&state.paths.data_dir)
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

#[tauri::command]
pub async fn export_session(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let session = state
        .sessions
        .read()
        .await
        .get(&id)
        .cloned()
        .ok_or_else(|| "session introuvable".to_string())?;
    serde_json::to_string_pretty(&session).map_err(|e| e.to_string())
}
