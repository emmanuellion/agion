use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::oneshot;

use crate::agent::{run_agent, AgentError, AgentHost};
use crate::audit;
use crate::config::{self, Config, ModelCandidate, ModelProvider};
use crate::events::{AgentEvent, ServerStatus};
use crate::llm::ChatClient;
use crate::local_path::PathInfo;
use crate::server;
use crate::sessions::{self, Message, Session, SessionSummary};
use crate::state::AppState;
use crate::tools::{ApprovalRequest, ToolInfo, ToolRegistry};
use base64::Engine as _;

struct TauriHost {
    app: AppHandle,
    state: AppState,
    cancel: Arc<AtomicBool>,
    /// Conversation of the run, to hand it what the user writes meanwhile.
    session_id: String,
}

impl TauriHost {
    fn new(app: AppHandle, state: AppState, cancel: Arc<AtomicBool>, session_id: String) -> Self {
        Self { app, state, cancel, session_id }
    }

    /// Waits for the dialog's answer: the value of the choice picked (empty
    /// for a plain approval), None for a refusal, a cancel or a timeout.
    async fn wait(&self, request: ApprovalRequest) -> Option<String> {
        let (tx, mut rx) = oneshot::channel::<Option<String>>();
        self.state
            .approvals
            .lock()
            .await
            .insert(request.call_id.clone(), tx);
        let started = Instant::now();
        let answer = loop {
            if self.cancel.load(Ordering::Relaxed) {
                break None;
            }
            if started.elapsed() > Duration::from_secs(300) {
                break None;
            }
            tokio::select! {
                result = &mut rx => break result.unwrap_or(None),
                _ = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
        };
        self.state.approvals.lock().await.remove(&request.call_id);
        answer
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
                "summary": crate::redact::secrets(summary),
                "output": crate::redact::excerpt(output, 1500)
            });
            let path = self.state.paths.audit_log.clone();
            tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
        }
        if let AgentEvent::ApprovalResolved {
            session_id,
            allowed,
            choice,
            ..
        } = &event
        {
            let entry = json!({
                "ts": sessions::now_ms(),
                "kind": "approval",
                "session_id": session_id,
                "allowed": allowed,
                "choice": choice
            });
            let path = self.state.paths.audit_log.clone();
            tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
        }
        let _ = self.app.emit("agion://agent", &event);
    }

    async fn approve(&self, request: ApprovalRequest) -> bool {
        self.wait(request).await.is_some()
    }

    async fn choose(&self, request: ApprovalRequest, _choices: &[crate::mcp::Choice]) -> Option<String> {
        self.wait(request).await
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn cancel_token(&self) -> &AtomicBool {
        self.cancel.as_ref()
    }

    fn take_messages(&self) -> Vec<Message> {
        self.state
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.session_id)
            .unwrap_or_default()
    }

    async fn persist(&self, session: &Session) {
        if let Err(error) = save_run_copy(&self.state, session).await {
            eprintln!("agion: sauvegarde de session impossible : {error}");
            self.emit(AgentEvent::Warning {
                session_id: session.id.clone(),
                message: format!("Impossible d'enregistrer la conversation : {error}"),
            });
        }
    }
}

/// Stores the copy a run holds of its conversation.
async fn save_run_copy(state: &AppState, session: &Session) -> std::io::Result<()> {
    let mut session = session.clone();
    let mut stored = state.sessions.write().await;
    // What the user changed during the run wins over the run's own copy:
    // the name, the collection, the pin.
    if let Some(current) = stored.get(&session.id) {
        session.title = current.title.clone();
        session.collection = current.collection.clone();
        session.pinned = current.pinned;
    }
    stored.insert(session.id.clone(), session.clone());
    // Saved under the lock: disk writes keep the order of the edits.
    sessions::save(&state.paths.sessions_dir, &session).await
}

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> Result<Config, String> {
    Ok(state.config.read().await.clone())
}

#[derive(serde::Serialize)]
pub struct ApiProbe {
    pub models: Vec<String>,
    /// Context window per model, for the services that publish it.
    pub context_windows: std::collections::HashMap<String, u64>,
    pub latency_ms: u64,
}

/// Starts an MCP server from the settings form and lists its tools.
#[tauri::command]
pub async fn mcp_list_tools(
    server: crate::config::McpServer,
) -> Result<Vec<crate::mcp::McpTool>, String> {
    crate::mcp::list_tools(&server).await
}

/// What the prompt menu of the composer shows: the prompts found, and why a
/// server gave none.
#[derive(serde::Serialize)]
pub struct McpPrompts {
    pub prompts: Vec<crate::mcp::McpPrompt>,
    pub errors: Vec<String>,
}

/// Prompts offered by the MCP servers of the settings. Starts the ones not
/// running yet.
#[tauri::command]
pub async fn mcp_list_prompts(state: State<'_, AppState>) -> Result<McpPrompts, String> {
    let servers = state.config.read().await.tools.mcp_servers.clone();
    let (prompts, errors) = crate::mcp::list_prompts(&servers).await;
    Ok(McpPrompts { prompts, errors })
}

/// The text of one prompt, written by its server from the arguments given.
/// Resources of the MCP servers, and why a server gave none.
#[derive(serde::Serialize)]
pub struct McpResources {
    pub resources: Vec<crate::mcp::McpResource>,
    pub errors: Vec<String>,
}

/// Resources the user can join to a message.
#[tauri::command]
pub async fn mcp_list_resources(state: State<'_, AppState>) -> Result<McpResources, String> {
    let servers = state.config.read().await.tools.mcp_servers.clone();
    let (resources, errors) = crate::mcp::list_user_resources(&servers).await;
    Ok(McpResources { resources, errors })
}

/// A resource as a file: its name and its content in base64, which the
/// interface joins to the message like a pasted file.
#[derive(serde::Serialize)]
pub struct ResourceFile {
    pub name: String,
    pub data: String,
}

#[tauri::command]
pub async fn mcp_read_resource(
    state: State<'_, AppState>,
    server: String,
    uri: String,
    title: String,
) -> Result<ResourceFile, String> {
    let servers = state.config.read().await.tools.mcp_servers.clone();
    let (name, bytes) = crate::mcp::fetch_resource(&servers, &server, &uri, &title).await?;
    Ok(ResourceFile {
        name,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

#[tauri::command]
pub async fn mcp_get_prompt(
    state: State<'_, AppState>,
    server: String,
    name: String,
    arguments: std::collections::BTreeMap<String, String>,
) -> Result<String, String> {
    let servers = state.config.read().await.tools.mcp_servers.clone();
    crate::mcp::get_prompt(&servers, &server, &name, &arguments).await
}

/// Signs in to an http MCP server: the browser opens on its sign-in page.
#[tauri::command]
pub async fn mcp_connect(
    state: State<'_, AppState>,
    server: crate::config::McpServer,
) -> Result<crate::mcp_oauth::Status, String> {
    crate::mcp_oauth::connect(&server, &state.http, |url| {
        open::that(url).map_err(|e| format!("navigateur impossible à ouvrir : {e}"))
    })
    .await
}

#[tauri::command]
pub async fn mcp_disconnect(server: crate::config::McpServer) -> Result<(), String> {
    crate::mcp_oauth::disconnect(&server)?;
    crate::mcp::stop(&server.name);
    Ok(())
}

/// Sign-in state of each server, by name.
#[tauri::command]
pub async fn mcp_auth_status(
    servers: Vec<crate::config::McpServer>,
) -> Result<std::collections::HashMap<String, crate::mcp_oauth::Status>, String> {
    Ok(servers
        .iter()
        .map(|server| (server.name.clone(), crate::mcp_oauth::status(server)))
        .collect())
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
    let (models, context_windows) = parse_models(&value);
    Ok(ApiProbe {
        models,
        context_windows,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

/// Model ids of a /models answer, with the context window of those that
/// publish it.
fn parse_models(value: &Value) -> (Vec<String>, std::collections::HashMap<String, u64>) {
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

/// Every tool the app ships, with the capability each one needs.
#[tauri::command]
pub async fn list_tools() -> Result<Vec<ToolInfo>, String> {
    Ok(ToolRegistry::catalog())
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

#[tauri::command]
pub async fn list_sessions(state: State<'_, AppState>) -> Result<Vec<SessionSummary>, String> {
    let sessions = state.sessions.read().await;
    let mut summaries: Vec<SessionSummary> = sessions.values().map(|s| s.summary()).collect();
    summaries.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    Ok(summaries)
}

#[tauri::command]
pub async fn create_session(state: State<'_, AppState>) -> Result<Session, String> {
    new_session(state.inner(), None, None).await
}

/// A new, empty conversation, stored. `title` names it at once; otherwise
/// its first message will. `collection` files it under a project.
async fn new_session(
    state: &AppState,
    title: Option<&str>,
    collection: Option<&str>,
) -> Result<Session, String> {
    let cfg = state.config.read().await.clone();
    let model = match cfg.model.provider {
        ModelProvider::Api => cfg.model.active().map(|profile| profile.model.clone()),
        ModelProvider::Local => cfg.model_path.as_deref().and_then(|p| {
            std::path::Path::new(p)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
        }),
    };
    let mut session = Session::new(model);
    if let Some(title) = title {
        session.title = title.to_string();
    }
    session.collection = collection.map(str::to_string);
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
    if state.running.lock().await.contains(&id) {
        return Err("impossible de supprimer une conversation en cours de génération".into());
    }
    remove_session(state.inner(), &id).await
}

/// Forgets a conversation: its messages, its joined files, what it cost.
async fn remove_session(state: &AppState, id: &str) -> Result<(), String> {
    state.sessions.write().await.remove(id);
    sessions::delete(&state.paths.sessions_dir, id)
        .await
        .map_err(|e| format!("suppression : {e}"))?;
    if let Ok(dir) = crate::attachments::dir(&state.paths.data_dir, id) {
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
    crate::usage::forget_session(&state.paths.data_dir, id);
    Ok(())
}

/// Whether one more conversation can start generating right now: a place is
/// free, and the local model is not still loading.
pub(crate) async fn can_start_run(state: &AppState) -> bool {
    let (limit, local) = {
        let cfg = state.config.read().await;
        (run_limit(&cfg).0, cfg.model.provider == ModelProvider::Local)
    };
    if local && state.server.lock().await.status().state == "starting" {
        return false;
    }
    state.running.lock().await.len() < limit
}

/// The conversation a scheduled task starts in: named after it, and filed
/// under its project, whose folder and instructions then apply.
async fn task_session(
    state: &AppState,
    task: &crate::config::ScheduledTask,
) -> Result<Session, String> {
    let name = Some(task.name.trim()).filter(|name| !name.is_empty());
    // Dissolved since the task was saved: the task runs outside any project.
    let known = {
        let cfg = state.config.read().await;
        cfg.projects.iter().any(|project| project.name == task.project)
    };
    let project = known.then_some(task.project.as_str());
    new_session(state, Some(name.unwrap_or("Tâche planifiée")), project).await
}

/// Starts a scheduled task: a new conversation named after it, its request
/// as the first message. Gives the conversation's id.
pub(crate) async fn run_task(
    app: &AppHandle,
    state: &AppState,
    task: &crate::config::ScheduledTask,
) -> Result<String, String> {
    let id = task_session(state, task).await?.id;
    let prompt = Some(task.prompt.trim().to_string());
    let started = start_run(app, state, id.clone(), prompt, Vec::new(), task.approval).await;
    if let Err(error) = started {
        // Nothing was said in it: an empty conversation would only puzzle.
        let _ = remove_session(state, &id).await;
        return Err(error);
    }
    Ok(id)
}

/// Last start of each scheduled task, by task id.
#[tauri::command]
pub async fn get_task_runs(state: State<'_, AppState>) -> Result<crate::schedule::Runs, String> {
    Ok(crate::schedule::load(&state.paths.data_dir))
}

/// Starts a scheduled task now, as the settings form has it, saved or not.
#[tauri::command]
pub async fn run_task_now(
    app: AppHandle,
    state: State<'_, AppState>,
    task: crate::config::ScheduledTask,
) -> Result<String, String> {
    if task.prompt.trim().is_empty() {
        return Err("Écris d'abord la demande de la tâche.".into());
    }
    let outcome = run_task(&app, state.inner(), &task).await;
    let run = crate::schedule::LastRun::new(sessions::now_ms(), &outcome);
    if let Err(error) = crate::schedule::record(&state.paths.data_dir, &task.id, run, None) {
        eprintln!("agion: {error}");
    }
    outcome
}

/// Applies `change` to a stored session and saves it.
async fn edit_session(
    state: &AppState,
    id: &str,
    change: impl FnOnce(&mut Session) -> Result<(), String>,
) -> Result<Session, String> {
    // Held across the save: a run's persist cannot slip in between and be
    // overwritten by this older copy, and disk writes stay in order.
    let mut stored = state.sessions.write().await;
    let mut session = stored
        .get(id)
        .cloned()
        .ok_or_else(|| "session introuvable".to_string())?;
    change(&mut session)?;
    sessions::save(&state.paths.sessions_dir, &session)
        .await
        .map_err(|e| format!("enregistrement : {e}"))?;
    stored.insert(id.to_string(), session.clone());
    Ok(session)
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
    edit_session(state.inner(), &id, |session| {
        session.title = crate::tools::truncate_chars(title, 80).0;
        session.touch();
        Ok(())
    })
    .await
}

/// Sets the folder the agent works in for one conversation. None or an
/// empty path goes back to the workspace of the settings.
#[tauri::command]
pub async fn set_session_workspace(
    state: State<'_, AppState>,
    id: String,
    workspace: Option<String>,
) -> Result<Session, String> {
    if state.running.lock().await.contains(&id) {
        return Err("impossible de changer de dossier pendant une génération".into());
    }
    let workspace = workspace
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty());
    if let Some(path) = &workspace {
        if !crate::config::expand_tilde(path).is_dir() {
            return Err(format!("le dossier « {path} » n'existe pas"));
        }
    }
    edit_session(state.inner(), &id, |session| {
        session.workspace = workspace;
        Ok(())
    })
    .await
}

fn collection_name(name: Option<String>) -> Option<String> {
    name.map(|name| crate::tools::truncate_chars(name.trim(), 60).0)
        .filter(|name| !name.is_empty())
}

/// Files a conversation under a collection, or takes it out with None.
#[tauri::command]
pub async fn set_session_collection(
    state: State<'_, AppState>,
    id: String,
    collection: Option<String>,
) -> Result<Session, String> {
    let collection = collection_name(collection);
    edit_session(state.inner(), &id, |session| {
        session.collection = collection;
        Ok(())
    })
    .await
}

/// Pins a conversation to the top of the list, or lets it go back to its date.
#[tauri::command]
pub async fn set_session_pinned(
    state: State<'_, AppState>,
    id: String,
    pinned: bool,
) -> Result<Session, String> {
    edit_session(state.inner(), &id, |session| {
        session.pinned = pinned;
        Ok(())
    })
    .await
}

/// Renames a collection in every conversation it holds. None dissolves it:
/// the conversations stay, outside any collection.
#[tauri::command]
pub async fn rename_collection(
    state: State<'_, AppState>,
    from: String,
    to: Option<String>,
) -> Result<(), String> {
    let to = collection_name(to);
    let ids: Vec<String> = state
        .sessions
        .read()
        .await
        .values()
        .filter(|session| session.collection.as_deref() == Some(from.as_str()))
        .map(|session| session.id.clone())
        .collect();
    for id in ids {
        let to = to.clone();
        edit_session(state.inner(), &id, |session| {
            session.collection = to;
            Ok(())
        })
        .await?;
    }
    // The project settings follow the name; a dissolved collection drops them.
    let mut cfg = state.config.read().await.clone();
    if let Some(index) = cfg.projects.iter().position(|project| project.name == from) {
        rename_project(&mut cfg, index, to);
        state.update_config(cfg).await?;
    }
    Ok(())
}

/// Gives the project at `index` its new name, or removes it with None. The
/// scheduled tasks that start in it follow the name, or leave the project.
fn rename_project(cfg: &mut Config, index: usize, to: Option<String>) {
    let from = cfg.projects[index].name.clone();
    for task in cfg.scheduled_tasks.iter_mut().filter(|task| task.project == from) {
        task.project = to.clone().unwrap_or_default();
    }
    match to {
        Some(to) => cfg.projects[index].name = to,
        None => {
            cfg.projects.remove(index);
        }
    }
}

/// Folder the agent works in for a conversation: its own, or the settings'.
async fn workspace_of(state: &AppState, session_id: Option<&str>) -> std::path::PathBuf {
    let session = match session_id {
        Some(id) => state.sessions.read().await.get(id).cloned(),
        None => None,
    };
    let cfg = state.config.read().await;
    let project = session.as_ref().and_then(|session| project_of(&cfg, session));
    let path = session
        .and_then(|session| session.workspace)
        .or_else(|| project.map(|project| project.workspace).filter(|path| !path.is_empty()))
        .unwrap_or_else(|| cfg.agent.workspace.clone());
    crate::config::expand_tilde(&path)
}

/// Settings of the project a conversation is filed under, if it has some.
fn project_of(cfg: &Config, session: &Session) -> Option<config::ProjectConfig> {
    let name = session.collection.as_deref()?;
    cfg.projects.iter().find(|project| project.name == name).cloned()
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    content: String,
    attachments: Option<Vec<crate::attachments::Attachment>>,
) -> Result<bool, String> {
    let content = content.trim().to_string();
    let attachments = match attachments.filter(|list| !list.is_empty()) {
        Some(list) => {
            let dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
            crate::attachments::validate(&dir, list)?
        }
        None => Vec::new(),
    };
    if content.is_empty() && attachments.is_empty() {
        return Err("message vide".into());
    }
    if content.chars().count() > 100_000 {
        return Err("message trop long (100 000 caractères maximum)".into());
    }
    // Written while the conversation generates: its run takes the message at
    // its next step. The check and the queue share the lock a run ends under.
    {
        let running = state.running.lock().await;
        if running.contains(&session_id) {
            let mut message = Message::user(content);
            if !attachments.is_empty() {
                message.meta = Some(json!({ "attachments": attachments }));
            }
            let mut pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.entry(session_id).or_default().push(message);
            return Ok(true);
        }
    }
    start_run(&app, state.inner(), session_id, Some(content), attachments, None)
        .await
        .map(|()| false)
}

/// Drops everything after the last user message and answers it again.
#[tauri::command]
pub async fn regenerate(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), String> {
    start_run(&app, state.inner(), session_id, None, Vec::new(), None).await
}

/// Starts a run on a session. With `content` it appends a user message,
/// without it the last user message is answered again. `approval` is the
/// mode a scheduled task asks for its own run; None follows the settings.
async fn start_run(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    content: Option<String>,
    attachments: Vec<crate::attachments::Attachment>,
    approval: Option<config::ApprovalMode>,
) -> Result<(), String> {
    {
        let limit = run_limit(&*state.config.read().await);
        let mut running = state.running.lock().await;
        reserve_run(&mut running, &session_id, limit)?;
    }
    let result =
        prepare_and_spawn(app, state, session_id.clone(), content, attachments, approval).await;
    if result.is_err() {
        state.running.lock().await.remove(&session_id);
    }
    result
}

/// Conversations an API answers at once. A local model has the slots of its
/// server: one unless the settings say more.
const MAX_API_RUNS: usize = 4;

/// How many conversations may generate at once, and why not more.
fn run_limit(cfg: &Config) -> (usize, &'static str) {
    match cfg.model.provider {
        ModelProvider::Api => (
            MAX_API_RUNS,
            "Quatre conversations génèrent déjà. Attends la fin de l'une d'elles.",
        ),
        ModelProvider::Local => (
            cfg.server.parallel.max(1) as usize,
            "Le modèle local répond déjà à une autre conversation. Attends la fin, ou augmente « Requêtes en parallèle » dans les réglages du serveur.",
        ),
    }
}

/// Takes a place for the run of a conversation, unless it already has one
/// or every place is taken.
fn reserve_run(
    running: &mut std::collections::HashSet<String>,
    session_id: &str,
    (limit, full): (usize, &'static str),
) -> Result<(), String> {
    if running.contains(session_id) {
        return Err("Cette conversation génère déjà une réponse. Arrête-la ou attends la fin.".into());
    }
    if running.len() >= limit {
        return Err(full.into());
    }
    running.insert(session_id.to_string());
    Ok(())
}

/// Settings of one run: those of the app, in the folder and with the
/// instructions of the conversation's project. `approval` replaces the
/// approval mode for this run alone: the settings keep theirs.
fn run_config(cfg: &Config, session: &Session, approval: Option<config::ApprovalMode>) -> Config {
    let mut cfg = cfg.clone();
    // Folder: the conversation's own, else its project's, else the settings'.
    let project = project_of(&cfg, session);
    if let Some(workspace) = session.workspace.clone().or_else(|| {
        project
            .as_ref()
            .map(|project| project.workspace.clone())
            .filter(|path| !path.is_empty())
    }) {
        cfg.agent.workspace = workspace;
    }
    cfg.run_project = project;
    if let Some(mode) = approval {
        cfg.agent.approval_mode = mode;
    }
    cfg
}

async fn prepare_and_spawn(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    content: Option<String>,
    attachments: Vec<crate::attachments::Attachment>,
    approval: Option<config::ApprovalMode>,
) -> Result<(), String> {
    let mut session = {
        let sessions = state.sessions.read().await;
        sessions
            .get(&session_id)
            .cloned()
            .ok_or_else(|| "session introuvable".to_string())?
    };
    let mut cfg = run_config(&*state.config.read().await, &session, approval);
    // Joined files live outside the workspace: the agent may read them anyway.
    let attachments_dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
    cfg.agent
        .extra_allowed_paths
        .push(attachments_dir.to_string_lossy().to_string());

    let client = chat_client(app, state, &cfg, &session_id).await?;

    let added = content.is_some();
    record_message(&mut session, content)?;
    if added && !attachments.is_empty() {
        if let Some(first) = attachments.first() {
            session.maybe_set_title(&first.name);
        }
        if let Some(message) = session.messages.last_mut() {
            message.meta = Some(json!({ "attachments": attachments }));
        }
    }
    // Memory changes only once the disk has the message: a failed save
    // leaves nothing behind, so resending the draft does not duplicate it.
    edit_session(state, &session_id, |stored| {
        *stored = session.clone();
        Ok(())
    })
    .await?;
    let _ = app.emit(
        "agion://agent",
        AgentEvent::RunStarted {
            session_id: session_id.clone(),
            messages: session.messages.clone(),
        },
    );

    spawn_run(app, state, cfg, client, session).await;
    Ok(())
}

/// Client for the provider of the settings: the local server or the API.
async fn chat_client(
    app: &AppHandle,
    state: &AppState,
    cfg: &Config,
    session_id: &str,
) -> Result<ChatClient, String> {
    match cfg.model.provider {
        ModelProvider::Local => local_client(app, state, session_id).await,
        ModelProvider::Api => {
            api_client(cfg, state.http.clone(), &state.paths.data_dir, session_id)
        }
    }
}

async fn local_client(
    app: &AppHandle,
    state: &AppState,
    session_id: &str,
) -> Result<ChatClient, String> {
    let read = || async {
        let mut server = state.server.lock().await;
        (server.status(), server.api_key())
    };
    let (mut status, mut api_key) = read().await;
    // Unloaded after a while without use: this message loads the model again.
    if status.state == "stopped" && status.unloaded {
        let _ = app.emit(
            "agion://agent",
            AgentEvent::Activity {
                session_id: session_id.to_string(),
                text: "Recharge le modèle local".into(),
            },
        );
        start_server(app, state).await?;
        wait_until_running(state).await?;
        (status, api_key) = read().await;
    }
    check_server_ready(&status)?;
    state.server.lock().await.touch();
    let client = ChatClient::new(status.port, state.http.clone()).with_api_key(api_key);
    if !client.health().await {
        return Err("Le serveur local ne répond pas. Redémarre-le.".into());
    }
    Ok(client)
}

/// Waits for a server that was just started: ready, failed, or out of time.
async fn wait_until_running(state: &AppState) -> Result<(), String> {
    let timeout = state.config.read().await.server.startup_timeout_secs;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout);
    loop {
        let status = state.server.lock().await.status();
        match status.state.as_str() {
            "running" => return Ok(()),
            "starting" if std::time::Instant::now() < deadline => {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }
            "starting" => return Err("Le modèle local met trop de temps à charger.".into()),
            _ => {
                return Err(status
                    .error
                    .unwrap_or_else(|| "Le serveur local s'est arrêté pendant le chargement.".into()))
            }
        }
    }
}

fn check_server_ready(status: &ServerStatus) -> Result<(), String> {
    match status.state.as_str() {
        "running" => Ok(()),
        "starting" => Err("Le modèle local est encore en train de charger.".into()),
        _ => Err("Le serveur local est arrêté. Démarre-le pour envoyer un message.".into()),
    }
}

fn api_client(
    cfg: &Config,
    http: reqwest::Client,
    data_dir: &std::path::Path,
    session_id: &str,
) -> Result<ChatClient, String> {
    let profile = cfg
        .model
        .active()
        .filter(|profile| !profile.base_url.is_empty() && !profile.model.is_empty())
        .ok_or("Le profil API est incomplet : renseigne l'URL et le modèle dans les réglages.")?;
    let api_key = if profile.api_key.is_empty() {
        std::env::var("AGION_API_KEY").ok()
    } else {
        Some(profile.api_key.clone())
    };
    Ok(ChatClient::from_url(profile.base_url.clone(), http)
        .with_api_key(api_key)
        .with_model(Some(profile.model.clone()))
        .with_meter(crate::llm::Meter {
            data_dir: data_dir.to_path_buf(),
            profile: profile.id.clone(),
            session: Some(session_id.to_string()),
        }))
}

/// Appends the user message, or with None drops everything after the last
/// user message so it is answered again.
fn record_message(session: &mut Session, content: Option<String>) -> Result<(), String> {
    match content {
        Some(content) => {
            session.maybe_set_title(&content);
            session.messages.push(Message::user(content));
        }
        None => {
            let last_user = session
                .messages
                .iter()
                .rposition(|message| message.role == "user")
                .ok_or("aucun message à relancer")?;
            session.messages.truncate(last_user + 1);
        }
    }
    session.touch();
    Ok(())
}

async fn spawn_run(
    app: &AppHandle,
    state: &AppState,
    cfg: Config,
    client: ChatClient,
    mut session: Session,
) {
    let session_id = session.id.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    state
        .cancels
        .lock()
        .await
        .insert(session_id.clone(), cancel.clone());
    let host = TauriHost::new(app.clone(), state.clone(), cancel, session_id.clone());

    let app_clone = app.clone();
    let state_clone = state.clone();
    let cancel_id = session_id;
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
                    cancelled: matches!(error, AgentError::Cancelled),
                },
            );
        }
        state_clone.cancels.lock().await.remove(&cancel_id);
        // Under the lock send_message queues under: nothing can be queued for
        // a run that is gone. What it never took is dropped, and the interface
        // puts it back in the composer.
        let mut running = state_clone.running.lock().await;
        running.remove(&cancel_id);
        state_clone
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&cancel_id);
    });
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
    choice: Option<String>,
) -> Result<(), String> {
    let sender = state.approvals.lock().await.remove(&call_id);
    match sender {
        Some(sender) => sender
            .send(allow.then(|| choice.unwrap_or_default()))
            .map_err(|_| "la demande a expiré".to_string()),
        None => Err("demande d'approbation introuvable ou déjà traitée".into()),
    }
}

#[tauri::command]
pub async fn local_path_info(
    state: State<'_, AppState>,
    path: String,
    session_id: Option<String>,
) -> Result<PathInfo, String> {
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    crate::local_path::info(&path, &workspace)
}

#[tauri::command]
pub async fn open_local_path(
    state: State<'_, AppState>,
    path: String,
    force: Option<bool>,
    session_id: Option<String>,
) -> Result<(), String> {
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    crate::local_path::open(&path, &workspace, force.unwrap_or(false))
}

/// A conversation whose messages contain the searched words.
#[derive(serde::Serialize)]
pub struct SearchHit {
    id: String,
    snippet: String,
}

/// Searches the words of every conversation, the newest first.
#[tauri::command]
pub async fn search_sessions(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchHit>, String> {
    const MAX_HITS: usize = 50;
    let needle = query.trim().to_lowercase();
    if needle.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let sessions = state.sessions.read().await;
    let mut found: Vec<(&Session, String)> = sessions
        .values()
        .filter_map(|session| session.find_text(&needle).map(|snippet| (session, snippet)))
        .collect();
    found.sort_by_key(|(session, _)| std::cmp::Reverse(session.updated_at));
    Ok(found
        .into_iter()
        .take(MAX_HITS)
        .map(|(session, snippet)| SearchHit {
            id: session.id.clone(),
            snippet,
        })
        .collect())
}

#[tauri::command]
pub async fn list_memories(state: State<'_, AppState>) -> Result<Vec<crate::memory::MemoryEntry>, String> {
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

/// A file of the conversation's folder, read for the side panel.
#[tauri::command]
pub async fn preview_file(
    state: State<'_, AppState>,
    path: String,
    session_id: Option<String>,
) -> Result<crate::local_path::FilePreview, String> {
    let allow_outside = state.config.read().await.agent.allow_outside_workspace;
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    // The same limit as the agent's: the panel reads what the agent could read.
    let resolved = crate::security::PathGuard::new(&workspace, allow_outside).resolve(&path)?;
    tokio::task::spawn_blocking(move || crate::local_path::preview(&resolved.path))
        .await
        .map_err(|e| format!("lecture interrompue : {e}"))?
}

/// Copies files chosen or dropped by the user next to the conversation.
#[tauri::command]
pub async fn add_attachments(
    state: State<'_, AppState>,
    session_id: String,
    paths: Vec<String>,
) -> Result<Vec<crate::attachments::Attachment>, String> {
    let dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
    tokio::task::spawn_blocking(move || {
        paths
            .iter()
            .map(|path| crate::attachments::add_file(&dir, std::path::Path::new(path)))
            .collect()
    })
    .await
    .map_err(|e| format!("copie interrompue : {e}"))?
}

/// Saves pasted content, a screenshot for example, given in base64.
#[tauri::command]
pub async fn add_attachment_data(
    state: State<'_, AppState>,
    session_id: String,
    name: String,
    data: String,
) -> Result<crate::attachments::Attachment, String> {
    let dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|_| "contenu collé illisible".to_string())?;
    crate::attachments::add_data(&dir, &name, &bytes)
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
    session_id: Option<String>,
) -> Result<Vec<TreeEntry>, String> {
    let cfg = state.config.read().await.clone();
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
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

/// Every file operation that can still be undone, the most recent first.
#[tauri::command]
pub async fn list_backups(
    state: State<'_, AppState>,
) -> Result<Vec<crate::backup::BackupInfo>, String> {
    Ok(crate::backup::list(&state.paths.data_dir))
}

/// Undoes one operation of the history, whatever came after it.
#[tauri::command]
pub async fn undo_backup(state: State<'_, AppState>, id: String) -> Result<String, String> {
    crate::backup::undo(&state.paths.data_dir, &id)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tokio::sync::{Mutex, RwLock};

    fn state(data_dir: std::path::PathBuf, session: &Session) -> AppState {
        let paths = crate::state::AppPaths::from_data_dir(data_dir);
        AppState {
            config: Arc::new(RwLock::new(Config::default())),
            server: Arc::new(Mutex::new(crate::server::ServerManager::new(paths.clone()))),
            sessions: Arc::new(RwLock::new(HashMap::from([(session.id.clone(), session.clone())]))),
            approvals: Arc::new(Mutex::new(HashMap::new())),
            cancels: Arc::new(Mutex::new(HashMap::new())),
            running: Arc::new(Mutex::new(Default::default())),
            pending: Arc::default(),
            paths,
            http: reqwest::Client::new(),
        }
    }

    #[test]
    fn several_conversations_run_at_once_up_to_the_limit_of_the_provider() {
        let mut cfg = Config::default();
        let mut running = std::collections::HashSet::new();
        // A local model has one slot unless its server was given more.
        assert_eq!(run_limit(&cfg).0, 1);
        reserve_run(&mut running, "a", run_limit(&cfg)).unwrap();
        let full = reserve_run(&mut running, "b", run_limit(&cfg)).unwrap_err();
        assert!(full.contains("Requêtes en parallèle"), "{full}");
        cfg.server.parallel = 2;
        reserve_run(&mut running, "b", run_limit(&cfg)).unwrap();

        cfg.model.provider = ModelProvider::Api;
        assert_eq!(run_limit(&cfg).0, MAX_API_RUNS);
        // One run per conversation, whatever room is left.
        let twice = reserve_run(&mut running, "a", run_limit(&cfg)).unwrap_err();
        assert!(twice.contains("génère déjà"), "{twice}");
        reserve_run(&mut running, "c", run_limit(&cfg)).unwrap();
        reserve_run(&mut running, "d", run_limit(&cfg)).unwrap();
        assert!(reserve_run(&mut running, "e", run_limit(&cfg)).is_err());
        running.remove("a");
        reserve_run(&mut running, "e", run_limit(&cfg)).unwrap();
    }

    #[tokio::test]
    async fn a_failed_save_leaves_the_session_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new(None);
        // A file where the sessions folder should be: every save fails.
        std::fs::write(dir.path().join("sessions"), b"").unwrap();
        let state = state(dir.path().to_path_buf(), &session);
        let added = edit_session(&state, &session.id, |stored| {
            stored.messages.push(Message::user("Bonjour"));
            Ok(())
        })
        .await;
        assert!(added.is_err());
        assert!(state.sessions.read().await[&session.id].messages.is_empty());

        std::fs::remove_file(dir.path().join("sessions")).unwrap();
        edit_session(&state, &session.id, |stored| {
            stored.messages.push(Message::user("Bonjour"));
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(state.sessions.read().await[&session.id].messages.len(), 1);
        assert!(dir.path().join("sessions").join(format!("{}.json", session.id)).exists());
    }

    #[tokio::test]
    async fn a_pin_set_during_a_run_survives_its_saves() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new(None);
        let state = state(dir.path().to_path_buf(), &session);
        // The run holds the conversation as it was when it started.
        let mut copy = session.clone();
        edit_session(&state, &session.id, |stored| {
            stored.pinned = true;
            stored.title = "Renommée".into();
            Ok(())
        })
        .await
        .unwrap();

        copy.messages.push(Message::user("Bonjour"));
        save_run_copy(&state, &copy).await.unwrap();
        let stored = state.sessions.read().await[&session.id].clone();
        assert!(stored.pinned, "the run's save dropped the pin");
        assert_eq!((stored.title.as_str(), stored.messages.len()), ("Renommée", 1));
        let on_disk = sessions::load_all_sync(&state.paths.sessions_dir);
        assert!(on_disk.iter().any(|saved| saved.id == session.id && saved.pinned));

        // Unpinned meanwhile: the run does not pin it again either.
        copy.pinned = true;
        edit_session(&state, &session.id, |stored| {
            stored.pinned = false;
            Ok(())
        })
        .await
        .unwrap();
        save_run_copy(&state, &copy).await.unwrap();
        assert!(!state.sessions.read().await[&session.id].pinned);
    }

    #[test]
    fn a_task_runs_with_its_own_approval_mode() {
        use crate::config::{ApprovalMode, ScheduledTask};
        let mut cfg = Config::default();
        let mut session = Session::new(None);
        assert_eq!(cfg.agent.approval_mode, ApprovalMode::AutoSafe);
        // A message of the user, or a task that follows the settings.
        assert_eq!(run_config(&cfg, &session, None).agent.approval_mode, ApprovalMode::AutoSafe);
        // Its own mode, for this run alone: the settings keep theirs.
        let run = run_config(&cfg, &session, Some(ApprovalMode::AutoAll));
        assert_eq!(run.agent.approval_mode, ApprovalMode::AutoAll);
        assert_eq!(cfg.agent.approval_mode, ApprovalMode::AutoSafe);
        // Stricter than the settings works the same way.
        cfg.agent.approval_mode = ApprovalMode::AutoAll;
        let run = run_config(&cfg, &session, Some(ApprovalMode::AutoSafe));
        assert_eq!(run.agent.approval_mode, ApprovalMode::AutoSafe);

        // The mode is saved with the task; a task written before has none.
        let task: ScheduledTask = serde_json::from_str(r#"{"approval":"auto_all"}"#).unwrap();
        assert_eq!(task.approval, Some(ApprovalMode::AutoAll));
        let old: ScheduledTask = serde_json::from_str(r#"{"prompt":"Résume"}"#).unwrap();
        assert_eq!(old.approval, None);

        // The run still works in the folder of the conversation's project.
        cfg.projects.push(config::ProjectConfig {
            name: "Veille".into(),
            workspace: "/veille".into(),
            instructions: "Sois bref.".into(),
        });
        session.collection = Some("Veille".into());
        let run = run_config(&cfg, &session, None);
        assert_eq!(run.agent.workspace, "/veille");
        assert_eq!(run.run_project.map(|project| project.instructions).as_deref(), Some("Sois bref."));
    }

    #[tokio::test]
    async fn a_task_starts_in_its_project() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path().to_path_buf(), &Session::new(None));
        let folder = dir.path().join("veille");
        {
            let mut cfg = state.config.write().await;
            cfg.projects.push(config::ProjectConfig {
                name: "Veille".into(),
                workspace: folder.to_string_lossy().to_string(),
                ..Default::default()
            });
        }
        let task = |project: &str| crate::config::ScheduledTask {
            name: "Veille du matin".into(),
            project: project.into(),
            ..Default::default()
        };

        let session = task_session(&state, &task("Veille")).await.unwrap();
        assert_eq!(session.title, "Veille du matin");
        assert_eq!(session.collection.as_deref(), Some("Veille"));
        // Filed under the project: its folder is the one the agent works in.
        assert_eq!(workspace_of(&state, Some(&session.id)).await, folder);
        let saved = sessions::load_all_sync(&state.paths.sessions_dir);
        assert!(saved.iter().any(|stored| stored.id == session.id && stored.collection.is_some()));

        // No project, or one dissolved since: the folder of the settings.
        for project in ["", "Dissous"] {
            let session = task_session(&state, &task(project)).await.unwrap();
            assert_eq!(session.collection, None, "{project}");
        }

        // A renamed project takes its tasks along; a dissolved one lets them go.
        let mut cfg = state.config.read().await.clone();
        cfg.scheduled_tasks = vec![task("Veille"), task("")];
        rename_project(&mut cfg, 0, Some("Lectures".into()));
        assert_eq!(cfg.projects[0].name, "Lectures");
        assert_eq!(cfg.scheduled_tasks[0].project, "Lectures");
        assert_eq!(cfg.scheduled_tasks[1].project, "");
        rename_project(&mut cfg, 0, None);
        assert!(cfg.projects.is_empty());
        assert_eq!(cfg.scheduled_tasks[0].project, "");
    }

    #[test]
    fn a_new_message_is_appended_and_names_the_session() {
        let mut session = Session::new(None);
        record_message(&mut session, Some("Bonjour".into())).unwrap();
        assert_eq!(session.title, "Bonjour");
        assert_eq!(session.messages.len(), 1);
        assert_eq!(session.messages[0].role, "user");
    }

    #[test]
    fn regenerating_drops_what_follows_the_last_user_message() {
        let mut session = Session::new(None);
        session.messages.push(Message::user("un"));
        session.messages.push(Message::assistant(Some("a".into()), None, Vec::new()));
        session.messages.push(Message::user("deux"));
        session.messages.push(Message::assistant(Some("b".into()), None, Vec::new()));
        record_message(&mut session, None).unwrap();
        assert_eq!(session.messages.len(), 3);
        assert_eq!(session.messages[2].content.as_deref(), Some("deux"));

        let mut empty = Session::new(None);
        assert_eq!(
            record_message(&mut empty, None).unwrap_err(),
            "aucun message à relancer"
        );
    }

    #[test]
    fn only_a_running_server_is_ready() {
        let mut status = ServerStatus {
            state: "running".into(),
            ..Default::default()
        };
        assert!(check_server_ready(&status).is_ok());
        status.state = "starting".into();
        assert_eq!(
            check_server_ready(&status).unwrap_err(),
            "Le modèle local est encore en train de charger."
        );
        for state in ["stopped", "error"] {
            status.state = state.into();
            assert_eq!(
                check_server_ready(&status).unwrap_err(),
                "Le serveur local est arrêté. Démarre-le pour envoyer un message."
            );
        }
    }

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
