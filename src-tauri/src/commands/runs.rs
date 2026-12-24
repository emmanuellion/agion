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
use crate::calls::CallLog;
use crate::config::{self, Config, ModelProvider};
use crate::context::Writer;
use crate::events::{AgentEvent, ServerStatus};
use crate::llm::{ChatClient, LlmError, Meter};
use crate::schedule::{self, LastRun, RunState};
use crate::sessions::{self, Message, Session, SessionModel};
use crate::state::AppState;
use crate::tools::ApprovalRequest;
use super::models::start_server;
use super::sessions::{edit_session, folder_of, new_session, project_of, remove_session};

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
    async fn wait(&self, request: ApprovalRequest, choices: &[crate::mcp::Choice]) -> Option<String> {
        let (tx, mut rx) = oneshot::channel::<Option<String>>();
        self.state
            .approvals
            .lock()
            .await
            .insert(request.call_id.clone(), tx);
        crate::phone::asked(&request, choices);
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
        crate::phone::answered(&request.call_id);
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
        self.wait(request, &[]).await.is_some()
    }

    async fn choose(&self, request: ApprovalRequest, choices: &[crate::mcp::Choice]) -> Option<String> {
        self.wait(request, choices).await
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

    async fn goal(&self, session: &Session) -> Option<String> {
        let stored = self.state.sessions.read().await;
        stored.get(&session.id).map_or_else(|| session.goal.clone(), |stored| stored.goal.clone())
    }

    async fn goal_reached(&self, session_id: &str) {
        let cleared = edit_session(&self.state, session_id, |session| {
            session.goal = None;
            Ok(())
        })
        .await;
        if let Err(error) = cleared {
            eprintln!("agion: {error}");
        }
        self.emit(AgentEvent::Goal { session_id: session_id.into(), goal: None });
    }

    async fn mcp_servers(&self) -> Result<Vec<config::McpServer>, String> {
        let mut cfg = self.state.config.read().await.clone();
        crate::plugins::apply(&mut cfg, &self.state.paths.data_dir);
        Ok(cfg.tools.mcp_servers)
    }

    async fn save_mcp_servers(&self, servers: Vec<config::McpServer>) -> Result<(), String> {
        let mut cfg = self.state.config.read().await.clone();
        cfg.tools.mcp_servers = servers;
        self.state.update_config(cfg).await?;
        // The interface holds its own copy of the settings: it reads them again.
        let _ = self.app.emit("agion://config", ());
        Ok(())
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
        session.color = current.color.clone();
        session.goal = current.goal.clone();
    }
    stored.insert(session.id.clone(), session.clone());
    // Saved under the lock: disk writes keep the order of the edits.
    sessions::save(&state.paths.sessions_dir, &session).await
}

/// Whether one more conversation can start generating right now: a place is
/// free, and the local model is not still loading.
pub(crate) async fn can_start_run(state: &AppState) -> bool {
    // A scheduled task starts a conversation of its own, on the model of the settings.
    let (limit, local) = {
        let cfg = state.config.read().await;
        let local = cfg.model.provider == ModelProvider::Local;
        (run_limit(&cfg, local).0, local)
    };
    if local && state.server.lock().await.status().state == "starting" {
        return false;
    }
    let same = same_kind(state, local).await;
    state.running.lock().await.intersection(&same).count() < limit
}

/// Conversations whose model runs on this computer, or those that use a service.
async fn same_kind(state: &AppState, local: bool) -> std::collections::HashSet<String> {
    let default = state.config.read().await.model.provider == ModelProvider::Local;
    let sessions = state.sessions.read().await;
    let kind = |session: &&Session| session.choice.as_ref().map_or(default, SessionModel::is_local) == local;
    sessions.values().filter(kind).map(|session| session.id.clone()).collect()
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
    say(&app, state.inner(), session_id, content, attachments.unwrap_or_default()).await
}

/// Gives a message to a conversation: to its run when it works (true), or in a new one.
pub(crate) async fn say(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    content: String,
    mut attachments: Vec<crate::attachments::Attachment>,
) -> Result<bool, String> {
    let content = content.trim().to_string();
    if !attachments.is_empty() {
        let dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
        attachments = crate::attachments::validate(&dir, attachments)?;
    }
    if content.is_empty() && attachments.is_empty() {
        return Err("message vide".into());
    }
    if content.chars().count() > 100_000 {
        return Err("message trop long (100 000 caractères maximum)".into());
    }
    let guard = {
        let restricted = state.config.read().await.agent.restrict_to_workspace;
        let workspace = super::sessions::workspace_of(state, Some(&session_id)).await;
        crate::security::PathGuard::new(&workspace, !restricted)
    };
    // Written while the conversation generates: its run takes the message at
    // its next step. The check and the queue share the lock a run ends under.
    {
        let running = state.running.lock().await;
        if running.contains(&session_id) {
            let mut message = Message::user(content);
            message.join(&attachments, &guard);
            let mut pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.entry(session_id).or_default().push(message);
            return Ok(true);
        }
    }
    start_run(app, state, session_id, Some(content), attachments, None).await.map(|()| false)
}

/// Conversations generating now: the interface reads them again after the
/// window was reloaded, so their runs are shown as still going.
#[tauri::command]
pub async fn running_sessions(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.running.lock().await.iter().cloned().collect())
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
    // Started by hand: the resume planned for a usage limit is no longer needed.
    state.resumes.lock().await.remove(&session_id);
    {
        let own = state.sessions.read().await.get(&session_id).and_then(|session| session.choice.clone());
        let (limit, local) = {
            let cfg = state.config.read().await;
            let local = own.map_or(cfg.model.provider == ModelProvider::Local, |own| own.is_local());
            (run_limit(&cfg, local), local)
        };
        let same = same_kind(state, local).await;
        reserve_run(&mut *state.running.lock().await, &same, &session_id, limit)?;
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

/// How many conversations may generate at once on this kind of model, and why not more.
fn run_limit(cfg: &Config, local: bool) -> (usize, &'static str) {
    match local {
        false => (
            MAX_API_RUNS,
            "Quatre conversations génèrent déjà. Attends la fin de l'une d'elles.",
        ),
        true => (
            cfg.server.parallel.max(1) as usize,
            "Le model local répond déjà à une autre conversation. Attends la fin, ou augmente « Requêtes en parallèle » dans les réglages du serveur.",
        ),
    }
}

/// Takes a place for the run of a conversation, unless it already has one
/// or every place is taken by those of the `same` kind.
fn reserve_run(
    running: &mut std::collections::HashSet<String>,
    same: &std::collections::HashSet<String>,
    session_id: &str,
    (limit, full): (usize, &'static str),
) -> Result<(), String> {
    if running.contains(session_id) {
        return Err("Cette conversation génère déjà une réponse. Arrête-la ou attends la fin.".into());
    }
    if running.intersection(same).count() >= limit {
        return Err(full.into());
    }
    running.insert(session_id.to_string());
    Ok(())
}

/// Settings of one run: those of the app, on the conversation's own model, in
/// the folder and with the instructions of its project. `approval` replaces the
/// approval mode for this run alone: the settings keep theirs.
fn run_config(cfg: &Config, session: &Session, approval: Option<config::ApprovalMode>) -> Result<Config, String> {
    let mut cfg = cfg.clone();
    if let Some(choice) = &session.choice {
        choice.apply(&mut cfg)?;
    }
    if let Some(workspace) = folder_of(&cfg, session) {
        cfg.agent.workspace = workspace;
    }
    cfg.run_project = project_of(&cfg, session);
    cfg.run_chat = session.chat;
    if let Some(mode) = approval {
        cfg.agent.approval_mode = mode;
    }
    Ok(cfg)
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
    // `/plan` at the start of a message: this run only is in plan mode.
    let (content, plan) = match content {
        Some(text) => {
            let (text, plan) = crate::skills::plan_command(&text);
            (Some(text), plan)
        }
        None => (None, false),
    };
    // `/goal <objectif>` fixes the goal of the conversation, `/goal off` clears it.
    let (content, goal) = match content {
        Some(text) => match crate::skills::goal_command(&text) {
            Some(crate::skills::GoalCommand::Set(goal)) => {
                (Some(format!("Objectif de la conversation : {goal}")), Some(Some(goal)))
            }
            Some(crate::skills::GoalCommand::Clear) => {
                (Some("L'objectif de la conversation est effacé.".to_string()), Some(None))
            }
            None => (Some(text), None),
        },
        None => (None, None),
    };
    let mut cfg = {
        let settings = state.config.read().await;
        session.settle_model(&settings);
        run_config(&settings, &session, task.and_then(|task| task.approval))?
    };
    if plan {
        cfg.agent.plan_mode = true;
    }
    if let Some(goal) = goal {
        session.goal = goal;
    }
    // Joined files live outside the workspace: the agent may read them anyway.
    let attachments_dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
    cfg.agent
        .extra_allowed_paths
        .push(attachments_dir.to_string_lossy().to_string());

    for message in crate::plugins::apply(&mut cfg, &state.paths.data_dir) {
        let _ = app.emit("agion://agent", AgentEvent::Warning { session_id: session_id.clone(), message });
    }

    fit_local_context(&mut cfg, &state.http).await;
    // Claude Code talks to its service by itself.
    let client = match claude_code(&cfg) {
        true => None,
        false => Some(chat_client(app, state, &cfg, &session_id).await?),
    };

    let added = content.is_some();
    record_message(&mut session, content)?;
    if added {
        if let Some(first) = attachments.first() {
            session.maybe_set_title(&first.name);
        }
        if let Some(message) = session.messages.last_mut() {
            let workspace = config::expand_tilde(&cfg.agent.workspace);
            message.join(&attachments, &crate::security::PathGuard::new(&workspace, !cfg.agent.restrict_to_workspace));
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
            choice: session.choice.clone(),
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
    let windows = crate::commands::models::parse_models(&value).context_windows;
    if let Some(&served) = windows.get(&profile.model) {
        if served >= 2_048 && served < profile.context_window as u64 {
            profile.context_window = served as u32;
        }
    }
}

/// Whether the model in use is one of Claude Code, which then holds the conversation.
fn claude_code(cfg: &Config) -> bool {
    cfg.model.provider == ModelProvider::Api && cfg.model.active().is_some_and(config::ApiProfile::is_claude_code)
}

/// Client for the provider of the settings: the local server or the API.
async fn chat_client(
    app: &AppHandle,
    state: &AppState,
    cfg: &Config,
    session_id: &str,
) -> Result<ChatClient, String> {
    let client = match cfg.model.provider {
        ModelProvider::Local => local_client(app, state, session_id).await?,
        ModelProvider::Api => {
            let profile = cfg.model.active().ok_or("Aucun profil API n'est choisi dans les réglages.")?;
            ChatClient::for_profile(profile, state.http.clone(), &state.paths.data_dir, session_id)?
        }
    };
    Ok(client.with_log(CallLog::new(cfg, &state.paths.data_dir, session_id, "main")))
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
                text: "Recharge le model local".into(),
            },
        );
        start_server(app, state).await?;
        wait_until_running(state).await?;
        (status, api_key) = read().await;
    }
    check_server_ready(&status)?;
    state.server.lock().await.touch();
    // Counted under "local": the sidebar shows what the day consumed, the model installed here too.
    let client = ChatClient::new(status.port, state.http.clone())
        .with_api_key(api_key)
        .with_meter(Meter {
            data_dir: state.paths.data_dir.clone(),
            profile: "local".into(),
            session: Some(session_id.to_string()),
        });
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
            "starting" => return Err("Le model local met trop de temps à charger.".into()),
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
        "starting" => Err("Le model local est encore en train de charger.".into()),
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
            if let Some(claude) = &mut session.claude {
                claude.seen = claude.seen.min(session.messages.len());
            }
        }
    }
    session.touch();
    Ok(())
}

async fn spawn_run(
    app: &AppHandle,
    state: &AppState,
    cfg: Config,
    client: Option<ChatClient>,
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
        let (data, resources) = (&state_clone.paths.data_dir, &state_clone.paths.resource_dir);
        let outcome = match &client {
            Some(client) => run_agent(&host, client, &cfg, &mut session, data, resources).await,
            None => crate::agent::claude_code::run(&host, &cfg, &mut session, &state_clone.http, data, resources).await,
        };
        host.file_end(&outcome);
        let mut resume_at: Option<i64> = None;
        let other = match &outcome {
            Err(error) if !unattended && is_used_up(error) => cfg.takes_over().cloned(),
            _ => None,
        };
        if let Some(other) = other {
            host.log_end("limit", None, None, None);
            release_run(&state_clone, &cancel_id).await;
            switch_model(&app_clone, &state_clone, cancel_id, other);
            return;
        }
        if let Err(error) = &outcome {
            let message = match error {
                AgentError::Cancelled => "Génération annulée.".to_string(),
                AgentError::Unanswered(summary) => format!(
                    "Sans réponse de ta part en cinq minutes, le travail s'est arrêté à cette étape : {summary}. Relance pour la reprendre."
                ),
                AgentError::Llm(LlmError::Limit { until, .. }) => {
                    let end = limit_end(*until);
                    resume_at = Some(end);
                    format!(
                        "{}. Tu peux changer de model et cliquer sur Relancer sans attendre.",
                        crate::agent::resumes_at(end)
                    )
                }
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
        release_run(&state_clone, &cancel_id).await;
        if let Some(end) = resume_at {
            plan_resume(&app_clone, &state_clone, &cancel_id, end);
        }
    });
}

/// The plan, the quota or the credit of the model is used up.
fn is_used_up(error: &AgentError) -> bool {
    matches!(error, AgentError::Llm(LlmError::Limit { .. } | LlmError::Api { status: 402 | 429, .. }))
}

/// Gives a conversation to the model `other`, which goes on from its last
/// step. In its own task: a run cannot await the one that follows it.
fn switch_model(app: &AppHandle, state: &AppState, session_id: String, other: sessions::SessionModel) {
    let (app, state) = (app.clone(), state.clone());
    tauri::async_runtime::spawn(async move {
        let name = other.model.clone();
        let chosen = edit_session(&state, &session_id, |session| {
            session.choice = Some(other);
            Ok(())
        })
        .await;
        let started = match chosen {
            Ok(_) => start_run(&app, &state, session_id.clone(), None, Vec::new(), None).await.map(|_| ()),
            Err(error) => Err(error),
        };
        let event = match started {
            Ok(()) => AgentEvent::Warning {
                session_id,
                message: format!("Limite d'usage atteinte : {name} prend la suite dans cette conversation."),
            },
            Err(error) => AgentEvent::Error {
                session_id,
                message: format!("Limite d'usage atteinte, et le model de secours n'a pas pu prendre la suite : {error}"),
                cancelled: false,
            },
        };
        let _ = app.emit("agion://agent", event);
    });
}

/// Between two tries when the limit does not say when it ends.
const LIMIT_RETRY: i64 = 600;

/// When the account is free again, in epoch seconds: a little after the time
/// the service gives, since its clock is not this one.
fn limit_end(until: Option<i64>) -> i64 {
    let now = sessions::now_ms() / 1000;
    until.map(|until| until + 20).filter(|end| *end > now).unwrap_or(now + LIMIT_RETRY)
}

/// Plans the automatic resume of a conversation stopped by a usage limit, at
/// `end` (epoch seconds). A run started before, by hand or by another plan,
/// cancels it.
fn plan_resume(app: &AppHandle, state: &AppState, session_id: &str, end: i64) {
    let id = sessions::now_ms() as u64;
    let (app, state, session) = (app.clone(), state.clone(), session_id.to_string());
    tauri::async_runtime::spawn(async move {
        state.resumes.lock().await.insert(session.clone(), id);
        loop {
            let now = sessions::now_ms() / 1000;
            if now >= end {
                break;
            }
            tokio::time::sleep(Duration::from_secs((end - now).min(30) as u64)).await;
        }
        // Cancelled by a run started since, or replaced by a newer plan.
        if state.resumes.lock().await.get(&session).copied() != Some(id) {
            return;
        }
        state.resumes.lock().await.remove(&session);
        // Answered since, or generating now: nothing to resume.
        let waiting = {
            let sessions = state.sessions.read().await;
            sessions.get(&session).is_some_and(|session| {
                session.messages.last().is_some_and(|message| {
                    message.role != "assistant" || message.tool_calls.iter().flatten().next().is_some()
                })
            })
        };
        if !waiting {
            return;
        }
        if let Err(error) = start_run(&app, &state, session.clone(), None, Vec::new(), None).await {
            eprintln!("agion: reprise automatique impossible : {error}");
        }
    });
}

/// Gives back the place of a conversation that stopped generating.
async fn release_run(state: &AppState, session_id: &str) {
    state.cancels.lock().await.remove(session_id);
    // Under the lock send_message queues under: nothing can be queued for
    // a run that is gone. What it never took is dropped, and the interface
    // puts it back in the composer.
    let mut running = state.running.lock().await;
    running.remove(session_id);
    state
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(session_id);
}

/// Takes the summary just written. Claude Code keeps a whole conversation of its
/// own, which it would go on with: it starts a new one from the summary.
fn keep_summary(stored: &mut Session, written: Session, claude_code: bool) {
    stored.compacted_summary = written.compacted_summary;
    stored.summary_through = written.summary_through;
    stored.shortened_through = written.shortened_through;
    if claude_code && stored.compacted_summary.is_some() {
        stored.claude = None;
    }
}

/// Summarises a conversation with `model`, which is about to take it over. The
/// settings are left alone: the interface switches once this has worked.
#[tauri::command]
pub async fn compact_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    model: config::ModelConfig,
    focus: Option<String>,
) -> Result<crate::context::Compacted, String> {
    let state = state.inner();
    let mut cfg = state.config.read().await.clone();
    cfg.model = model;
    let local = cfg.model.provider == ModelProvider::Local;
    let same = same_kind(state, local).await;
    reserve_run(&mut *state.running.lock().await, &same, &session_id, run_limit(&cfg, local))?;
    let cancel = Arc::new(AtomicBool::new(false));
    state.cancels.lock().await.insert(session_id.clone(), cancel.clone());
    let compacted = async {
        let mut session = state
            .sessions
            .read()
            .await
            .get(&session_id)
            .cloned()
            .ok_or_else(|| "session introuvable".to_string())?;
        if let Some(choice) = &session.choice {
            cfg.agent.reasoning_effort = choice.effort.clone();
        }
        // A local model just picked is still loading.
        let loading = state.server.lock().await.status().state == "starting";
        if cfg.model.provider == ModelProvider::Local && loading {
            tokio::select! {
                ready = wait_until_running(state) => ready?,
                _ = crate::llm::cancelled(&cancel) => return Err("Résumé annulé.".into()),
            }
        }
        fit_local_context(&mut cfg, &state.http).await;
        let client;
        let writer = match cfg.model.active().filter(|_| claude_code(&cfg)) {
            Some(profile) => Writer::ClaudeCode(&profile.model),
            None => {
                client = chat_client(&app, state, &cfg, &session_id).await?;
                Writer::Client(&client)
            }
        };
        let compacted = crate::context::compact_with(writer, &cfg, &mut session, &cancel, focus.as_deref())
            .await
            .map_err(|error| format!("La conversation n'a pas pu être résumée : {error}"))?;
        // Only the summary: the name or the project may have changed meanwhile.
        edit_session(state, &session_id, |stored| {
            keep_summary(stored, session, claude_code(&cfg));
            Ok(())
        })
        .await?;
        Ok(compacted)
    }
    .await;
    release_run(state, &session_id).await;
    compacted
}

#[tauri::command]
pub async fn cancel_run(state: State<'_, AppState>, session_id: String) -> Result<(), String> {
    stop_run(state.inner(), &session_id).await
}

pub(crate) async fn stop_run(state: &AppState, session_id: &str) -> Result<(), String> {
    let cancels = state.cancels.lock().await;
    match cancels.get(session_id) {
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
    answer_approval(state.inner(), &call_id, allow, choice).await
}

pub(crate) async fn answer_approval(state: &AppState, call_id: &str, allow: bool, choice: Option<String>) -> Result<(), String> {
    let sender = state.approvals.lock().await.remove(call_id);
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
        let ids = |list: &str| list.split(' ').map(String::from).collect::<std::collections::HashSet<_>>();
        let (local, api) = (ids("a b"), ids("c d e f g"));
        // A local model has one slot unless its server was given more.
        assert_eq!(run_limit(&cfg, true).0, 1);
        reserve_run(&mut running, &local, "a", run_limit(&cfg, true)).unwrap();
        let full = reserve_run(&mut running, &local, "b", run_limit(&cfg, true)).unwrap_err();
        assert!(full.contains("Requêtes en parallèle"), "{full}");
        cfg.server.parallel = 2;
        reserve_run(&mut running, &local, "b", run_limit(&cfg, true)).unwrap();

        // Those on a service have their own places.
        assert_eq!(run_limit(&cfg, false).0, MAX_API_RUNS);
        for id in ["c", "d", "e", "f"] {
            reserve_run(&mut running, &api, id, run_limit(&cfg, false)).unwrap();
        }
        // One run per conversation, whatever room is left.
        let twice = reserve_run(&mut running, &api, "c", run_limit(&cfg, false)).unwrap_err();
        assert!(twice.contains("génère déjà"), "{twice}");
        assert!(reserve_run(&mut running, &api, "g", run_limit(&cfg, false)).is_err());
        running.remove("c");
        reserve_run(&mut running, &api, "g", run_limit(&cfg, false)).unwrap();
    }

    #[test]
    fn a_conversation_keeps_its_model_and_effort_whatever_the_settings_become() {
        let profile = |id: &str, model: &str, window: u32| config::ApiProfile {
            id: id.into(),
            model: model.into(),
            context_window: window,
            ..Default::default()
        };
        let mut cfg = Config { model_path: Some("/m/petit.gguf".into()), ..Default::default() };
        cfg.model.provider = ModelProvider::Api;
        cfg.model.profiles = vec![profile("x", "grand", 200_000), profile("y", "autre", 32_000)];
        cfg.model.active_profile = "x".into();
        cfg.agent.reasoning_effort = "max".into();
        let mut session = Session::new(None);
        // Before its first message it follows the settings.
        assert_eq!(run_config(&cfg, &session, None).unwrap().agent.reasoning_effort, "max");
        session.settle_model(&cfg);

        // Another model and effort are picked everywhere else.
        cfg.model.active_profile = "y".into();
        cfg.model.profiles[0].model = "minuscule".into();
        cfg.model.profiles[0].context_window = 8_000;
        cfg.agent.reasoning_effort = "low".into();
        session.settle_model(&cfg);
        let run = run_config(&cfg, &session, None).unwrap();
        let active = run.model.active().unwrap();
        assert_eq!((active.id.as_str(), active.model.as_str(), active.context_window), ("x", "grand", 200_000));
        assert_eq!(run.agent.reasoning_effort, "max");
        // What it was read from is left alone.
        assert_eq!(cfg.model.profiles[0].model, "minuscule");

        // Never another model instead: its connection is gone, its file is not loaded.
        cfg.model.profiles.remove(0);
        assert!(run_config(&cfg, &session, None).unwrap_err().contains("n'existe plus"));
        session.choice = Some(SessionModel { profile: "local".into(), model: "/m/gros.gguf".into(), ..Default::default() });
        assert!(run_config(&cfg, &session, None).unwrap_err().contains("« gros »"));
        cfg.model_path = Some("/m/gros.gguf".into());
        assert_eq!(run_config(&cfg, &session, None).unwrap().model.provider, ModelProvider::Local);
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
            stored.color = Some("#2f855a".into());
            stored.title = "Renommée".into();
            Ok(())
        })
        .await
        .unwrap();

        copy.messages.push(Message::user("Bonjour"));
        save_run_copy(&state, &copy).await.unwrap();
        let stored = state.sessions.read().await[&session.id].clone();
        assert!(stored.pinned, "the run's save dropped the pin");
        assert_eq!(stored.color.as_deref(), Some("#2f855a"), "the run's save dropped the colour");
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
    fn a_usage_limit_resumes_when_the_account_is_free_again() {
        let now = sessions::now_ms() / 1000;
        // The service says when: a little after, since its clock is not this one.
        assert_eq!(limit_end(Some(now + 3600)), now + 3620);
        // It says nothing, or a time already past: try again in ten minutes.
        assert_eq!(limit_end(None), now + LIMIT_RETRY);
        assert_eq!(limit_end(Some(now - 100)), now + LIMIT_RETRY);
    }

    #[test]
    fn claude_code_goes_on_from_the_summary_and_not_from_its_own_copy() {
        let claude = Some(sessions::ClaudeSession { id: "a".into(), seen: 9, folder: String::new(), tokens: 0 });
        let mut stored = Session { claude, ..Session::new(None) };
        // Too short to be summarised: its own copy is still the best.
        keep_summary(&mut stored, Session::new(None), true);
        assert!(stored.claude.is_some());
        let written = Session { compacted_summary: Some("Le début.".into()), summary_through: 6, ..Session::new(None) };
        keep_summary(&mut stored, written.clone(), false);
        assert!(stored.claude.is_some());
        keep_summary(&mut stored, written, true);
        assert!(stored.claude.is_none());
        assert_eq!(stored.summary_through, 6);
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
        assert_eq!(run_config(&cfg, &session, None).unwrap().agent.approval_mode, ApprovalMode::AutoSafe);
        // Its own mode, for this run alone: the settings keep theirs.
        let run = run_config(&cfg, &session, Some(ApprovalMode::AutoAll)).unwrap();
        assert_eq!(run.agent.approval_mode, ApprovalMode::AutoAll);
        assert_eq!(cfg.agent.approval_mode, ApprovalMode::AutoSafe);
        // Stricter than the settings works the same way.
        cfg.agent.approval_mode = ApprovalMode::AutoAll;
        let run = run_config(&cfg, &session, Some(ApprovalMode::AutoSafe)).unwrap();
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
        let run = run_config(&cfg, &session, None).unwrap();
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
            "Le model local est encore en train de charger."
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
