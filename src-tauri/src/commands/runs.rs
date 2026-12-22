//! Runs of the agent: starting one, feeding it, stopping it, and the scheduled tasks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::oneshot;

use crate::agent::{run_agent, AgentError, AgentHost, ASK_USER};
use crate::audit;
use crate::config::{self, Config, ModelProvider};
use crate::events::{AgentEvent, ServerStatus};
use crate::llm::ChatClient;
use crate::schedule::{self, LastRun, RunState};
use crate::sessions::{self, Message, Session};
use crate::state::AppState;
use crate::tools::ApprovalRequest;
use super::models::start_server;
use super::sessions::{edit_session, new_session, project_of, remove_session};

struct TauriHost {
    app: AppHandle,
    state: AppState,
    cancel: Arc<AtomicBool>,
    /// Conversation of the run, to hand it what the user writes meanwhile.
    session_id: String,
    /// Started by a scheduled task.
    unattended: bool,
    /// The last request for approval got no answer.
    unanswered: AtomicBool,
    /// Why the run ended without a real answer, when it did.
    failure: std::sync::Mutex<Option<String>>,
}

impl TauriHost {
    fn new(app: AppHandle, state: AppState, cancel: Arc<AtomicBool>, session_id: String, unattended: bool) -> Self {
        Self { app, state, cancel, session_id, unattended, unanswered: AtomicBool::new(false), failure: Default::default() }
    }

    /// Files how the run ended, if a scheduled task started it.
    fn file_end(&self, outcome: &Result<(), AgentError>) {
        let failure = self.failure.lock().unwrap_or_else(|e| e.into_inner()).take();
        let (state, error) = run_end(outcome, failure);
        if let Err(error) = schedule::finish(&self.state.paths.data_dir, &self.session_id, state, error) {
            eprintln!("agion: {error}");
        }
    }

    /// Keeps in the log why a run ended: without it, a stop cannot be explained later.
    fn log_end(&self, stop: &str, steps: Option<u32>, usage: Option<sessions::Usage>, error: Option<&str>) {
        let entry = run_entry(&self.session_id, stop, steps, usage, error);
        let path = self.state.paths.audit_log.clone();
        tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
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
                // A question has its own way on without an answer.
                self.unanswered.store(request.name != ASK_USER, Ordering::Relaxed);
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

/// Where a run leaves its task, and why. `failure` is what the agent said of a
/// run that ended without a real answer.
fn run_end(outcome: &Result<(), AgentError>, failure: Option<String>) -> (RunState, Option<String>) {
    match outcome {
        Ok(()) if failure.is_none() => (RunState::Done, None),
        Ok(()) => (RunState::Failed, failure),
        Err(AgentError::Unanswered(summary)) => (RunState::Blocked, Some(summary.clone())),
        Err(error) => (RunState::Failed, Some(error.to_string())),
    }
}

/// Line of the audit log for the end of a run.
fn run_entry(
    session_id: &str,
    stop: &str,
    steps: Option<u32>,
    usage: Option<sessions::Usage>,
    error: Option<&str>,
) -> serde_json::Value {
    json!({
        "ts": sessions::now_ms(),
        "kind": "run",
        "session_id": session_id,
        "stop": stop,
        "steps": steps,
        "prompt_tokens": usage.map(|usage| usage.prompt_tokens),
        "cached_tokens": usage.map(|usage| usage.cached_tokens),
        "completion_tokens": usage.map(|usage| usage.completion_tokens),
        "error": error.map(|error| crate::redact::excerpt(error, 300)),
    })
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
        if let AgentEvent::RunFinished { stop, steps, usage, .. } = &event {
            self.log_end(stop, Some(*steps), Some(*usage), None);
        }
        if let AgentEvent::Error { message, .. } = &event {
            *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(message.clone());
        }
        let _ = self.app.emit("agion://agent", &event);
    }

    async fn approve(&self, request: ApprovalRequest) -> bool {
        self.wait(request).await.is_some()
    }

    async fn choose(&self, request: ApprovalRequest, _choices: &[crate::mcp::Choice]) -> Option<String> {
        self.wait(request).await
    }

    async fn always_allowed(&self, rule: &config::AllowRule) -> bool {
        self.state.config.read().await.agent.always_allow.iter().any(|known| known.covers(rule))
    }

    async fn local_client(&self) -> Result<ChatClient, String> {
        local_client(&self.app, &self.state, &self.session_id).await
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

    fn unanswered(&self) -> bool {
        self.unanswered.load(Ordering::Relaxed)
    }

    fn unattended(&self) -> bool {
        self.unattended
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
    // Filed before it starts: a run may be over before this function is.
    let run = LastRun::new(sessions::now_ms(), &Ok(id.clone()));
    if let Err(error) = schedule::record(&state.paths.data_dir, &task.id, run, None) {
        eprintln!("agion: {error}");
    }
    let started = start_run(app, state, id.clone(), prompt, Vec::new(), Some(task)).await;
    if let Err(error) = started {
        // Nothing was said in it: an empty conversation would only puzzle.
        let _ = remove_session(state, &id).await;
        return Err(error);
    }
    Ok(id)
}

/// Last start of each scheduled task, by task id.
#[tauri::command]
pub async fn get_task_runs(state: State<'_, AppState>) -> Result<schedule::Runs, String> {
    let running = state.running.lock().await;
    Ok(interrupted(schedule::load(&state.paths.data_dir), &running))
}

/// Agion was closed or killed during a run: nothing is left to file its end.
fn interrupted(mut runs: schedule::Runs, running: &std::collections::HashSet<String>) -> schedule::Runs {
    for run in runs.values_mut().filter(|run| run.state == RunState::Running) {
        if !run.session_id.as_ref().is_some_and(|id| running.contains(id)) {
            run.state = RunState::Failed;
            run.error = Some("Agion s'est arrêté avant la fin.".into());
        }
    }
    runs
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
    let run = LastRun::new(sessions::now_ms(), &outcome);
    if let Err(error) = schedule::record(&state.paths.data_dir, &task.id, run, None) {
        eprintln!("agion: {error}");
    }
    outcome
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

/// Answers the last user message again, or goes on with a run that broke off.
/// A task's own run keeps the approval mode of its task.
#[tauri::command]
pub async fn regenerate(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), String> {
    let runs = schedule::load(&state.paths.data_dir);
    let tasks = state.config.read().await.scheduled_tasks.clone();
    let task = tasks.iter().find(|task| {
        runs.get(&task.id)
            .is_some_and(|run| run.state != RunState::Done && run.session_id.as_deref() == Some(&session_id))
    });
    start_run(&app, state.inner(), session_id, None, Vec::new(), task).await
}

/// Starts a run on a session. With `content` it appends a user message,
/// without it the last user message is answered again. `task` is the scheduled
/// task it runs for, whose approval mode it takes.
async fn start_run(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    content: Option<String>,
    attachments: Vec<crate::attachments::Attachment>,
    task: Option<&config::ScheduledTask>,
) -> Result<(), String> {
    {
        let limit = run_limit(&*state.config.read().await);
        let mut running = state.running.lock().await;
        reserve_run(&mut running, &session_id, limit)?;
    }
    let result =
        prepare_and_spawn(app, state, session_id.clone(), content, attachments, task).await;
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
    task: Option<&config::ScheduledTask>,
) -> Result<(), String> {
    let mut session = {
        let sessions = state.sessions.read().await;
        sessions
            .get(&session_id)
            .cloned()
            .ok_or_else(|| "session introuvable".to_string())?
    };
    let mut cfg = run_config(&*state.config.read().await, &session, task.and_then(|task| task.approval));
    // Joined files live outside the workspace: the agent may read them anyway.
    let attachments_dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
    cfg.agent
        .extra_allowed_paths
        .push(attachments_dir.to_string_lossy().to_string());

    for message in crate::plugins::apply(&mut cfg, &state.paths.data_dir) {
        let _ = app.emit("agion://agent", AgentEvent::Warning { session_id: session_id.clone(), message });
    }

    fit_local_context(&mut cfg, &state.http).await;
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

    spawn_run(app, state, cfg, client, session, task.is_some()).await;
    Ok(())
}

/// A local server knows its own context size (`--ctx`): a larger window in the
/// profile would let the history overflow it. Takes the smaller of the two.
async fn fit_local_context(cfg: &mut Config, http: &reqwest::Client) {
    let Some(profile) = cfg
        .model
        .profiles
        .iter_mut()
        .find(|profile| profile.id == cfg.model.active_profile)
        .filter(|profile| cfg.model.provider == ModelProvider::Api && profile.is_local())
    else {
        return;
    };
    let request = http
        .get(format!("{}/models", profile.base_url))
        .timeout(std::time::Duration::from_secs(3));
    let Ok(response) = request.send().await else { return };
    let Ok(value) = response.json::<serde_json::Value>().await else { return };
    let (_, windows) = crate::commands::models::parse_models(&value);
    if let Some(&served) = windows.get(&profile.model) {
        if served >= 2_048 && served < profile.context_window as u64 {
            profile.context_window = served as u32;
        }
    }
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
            let profile = cfg.model.active().ok_or("Aucun profil API n'est choisi dans les réglages.")?;
            ChatClient::for_profile(profile, state.http.clone(), &state.paths.data_dir, session_id)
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

/// Appends the user message, or with None drops the answer to the last one so
/// it is written again. The steps before that answer stay: a mail sent or a
/// command run must not be done twice.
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
            let steps = session.messages[last_user..]
                .iter()
                .rposition(|message| message.role != "assistant" || message.tool_calls.iter().flatten().next().is_some())
                .unwrap_or(0);
            session.messages.truncate(last_user + steps + 1);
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
    unattended: bool,
) {
    let session_id = session.id.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    state
        .cancels
        .lock()
        .await
        .insert(session_id.clone(), cancel.clone());
    let host = TauriHost::new(app.clone(), state.clone(), cancel, session_id.clone(), unattended);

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
        host.file_end(&outcome);
        if let Err(error) = &outcome {
            let message = match error {
                AgentError::Cancelled => "Génération annulée.".to_string(),
                AgentError::Unanswered(summary) => format!(
                    "Sans réponse de ta part en cinq minutes, le travail s'est arrêté à cette étape : {summary}. Relance pour la reprendre."
                ),
                AgentError::Llm(e) => format!("{e}"),
            };
            let stop = match error {
                AgentError::Cancelled => "cancelled",
                AgentError::Unanswered(_) => "unanswered",
                AgentError::Llm(_) => "error",
            };
            host.log_end(stop, None, None, Some(&message));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_state as state;
    use crate::commands::sessions::{rename_project, workspace_of};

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
    fn the_log_says_why_a_run_ended() {
        let usage = sessions::Usage { prompt_tokens: 10, cached_tokens: 8, ..Default::default() };
        let entry = run_entry("s", "step_limit", Some(10), Some(usage), None);
        assert_eq!((entry["kind"].as_str(), entry["stop"].as_str()), (Some("run"), Some("step_limit")));
        assert_eq!((entry["steps"].as_u64(), entry["cached_tokens"].as_u64()), (Some(10), Some(8)));
        assert_eq!(run_entry("s", "error", None, None, Some("panne"))["error"], "panne");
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

    /// "Relancer" after a run that broke off once its mail was sent.
    #[test]
    fn relaunching_keeps_the_steps_already_done() {
        let call = |id: &str| -> crate::sessions::ToolCall {
            serde_json::from_value(json!({"id": id, "type": "function", "function": {"name": "run_command", "arguments": "{}"}})).unwrap()
        };
        let mut session = Session::new(None);
        session.messages.push(Message::user("Envoie le rapport"));
        session.messages.push(Message::assistant(None, None, vec![call("c1")]));
        session.messages.push(Message::tool("c1".into(), "run_command".into(), "envoyé".into()));
        session.messages.push(Message::assistant(Some("Le rapport est".into()), None, Vec::new()));
        record_message(&mut session, None).unwrap();
        let roles: Vec<&str> = session.messages.iter().map(|message| message.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "tool"], "only the answer goes");

        // Killed during a call: the call stays, for the model to check its effect.
        session.messages.push(Message::assistant(None, None, vec![call("c2")]));
        record_message(&mut session, None).unwrap();
        assert_eq!(session.messages.len(), 4);
    }

    #[test]
    fn a_task_is_told_how_its_run_ended() {
        assert_eq!(run_end(&Ok(()), None), (RunState::Done, None));
        assert_eq!(run_end(&Ok(()), Some("limite atteinte".into())), (RunState::Failed, Some("limite atteinte".into())));
        let blocked = Err(AgentError::Unanswered("Écrire a.txt".into()));
        assert_eq!(run_end(&blocked, None), (RunState::Blocked, Some("Écrire a.txt".into())));
        assert_eq!(run_end(&Err(AgentError::Cancelled), None).0, RunState::Failed);

        // Still filed as running, but nothing runs: Agion was killed meanwhile.
        let run = |id: &str| LastRun::new(1, &Ok(id.to_string()));
        let runs = schedule::Runs::from([("a".into(), run("vivante")), ("b".into(), run("tuée"))]);
        let shown = interrupted(runs, &std::collections::HashSet::from(["vivante".to_string()]));
        assert_eq!((shown["a"].state, shown["b"].state), (RunState::Running, RunState::Failed));
        assert!(shown["b"].error.is_some());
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
}
