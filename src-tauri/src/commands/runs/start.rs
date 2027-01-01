//! Prepares a run: its place, its settings, its model.

use super::*;

/// Starts a run on a session. With `content` it appends a user message,
/// without it the last user message is answered again. `task` is the scheduled
/// task it runs for, whose approval mode it takes.
pub(in crate::commands) async fn start_run(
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
        let own = state
            .sessions
            .read()
            .await
            .get(&session_id)
            .and_then(|session| session.choice.clone());
        let (limit, local) = {
            let cfg = state.config.read().await;
            let local = own.map_or(cfg.model.provider == ModelProvider::Local, |own| {
                own.is_local()
            });
            (run_limit(&cfg, local), local)
        };
        let same = same_kind(state, local).await;
        reserve_run(&mut *state.running.lock().await, &same, &session_id, limit)?;
    }
    let local = state.local();
    let result = async {
        // Nobody reads what came before a scheduled task, or a resume by itself.
        let read = task.is_none() && content.is_some();
        state.sync.before_run(&local, &session_id, read).await?;
        prepare_and_spawn(app, state, session_id.clone(), content, attachments, task).await
    }
    .await;
    if result.is_err() {
        state.running.lock().await.remove(&session_id);
        state.sync.after_run(&local, &session_id);
    }
    result
}

/// Conversations an API answers at once. A local model has the slots of its
/// server: one unless the settings say more.
pub(super) const MAX_API_RUNS: usize = 4;

/// How many conversations may generate at once on this kind of model, and why not more.
pub(super) fn run_limit(cfg: &Config, local: bool) -> (usize, &'static str) {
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
pub(super) fn reserve_run(
    running: &mut std::collections::HashSet<String>,
    same: &std::collections::HashSet<String>,
    session_id: &str,
    (limit, full): (usize, &'static str),
) -> Result<(), String> {
    if running.contains(session_id) {
        return Err(
            "Cette conversation génère déjà une réponse. Arrête-la ou attends la fin.".into(),
        );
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
pub(in crate::commands) fn run_config(
    cfg: &Config,
    session: &Session,
    approval: Option<config::ApprovalMode>,
) -> Result<Config, String> {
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

/// A conversation of another computer may name a project this one does not have.
pub(super) fn folder_is_here(session: &Session) -> Result<(), String> {
    match &session.workspace {
        Some(path) if !session.chat && !config::expand_tilde(path).is_dir() => Err(format!(
            "Le dossier « {path} » n'existe pas sur cet ordinateur. Choisis celui du projet en haut de la conversation."
        )),
        _ => Ok(()),
    }
}

pub(super) async fn prepare_and_spawn(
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
            Some(crate::skills::GoalCommand::Set(goal)) => (
                Some(format!("Objectif de la conversation : {goal}")),
                Some(Some(goal)),
            ),
            Some(crate::skills::GoalCommand::Clear) => (
                Some("L'objectif de la conversation est effacé.".to_string()),
                Some(None),
            ),
            None => (Some(text), None),
        },
        None => (None, None),
    };
    let mut cfg = {
        let settings = state.config.read().await;
        session.settle_model(&settings);
        run_config(&settings, &session, task.and_then(|task| task.approval))?
    };
    folder_is_here(&session)?;
    if plan {
        cfg.agent.plan_mode = true;
    }
    // Compared answers: every model works in the same folder, so none writes.
    let asked = session
        .messages
        .iter()
        .filter(|message| message.role == "user")
        .count()
        + usize::from(content.is_some());
    if asked == 1
        && session
            .comparison
            .as_ref()
            .is_some_and(|own| own.base.is_none())
    {
        cfg.agent.plan_mode = true;
        cfg.run_question = true;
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
        let _ = app.emit(
            "agion://agent",
            AgentEvent::Warning {
                session_id: session_id.clone(),
                message,
            },
        );
    }

    fit_local_context(&mut cfg, &state.http).await;
    // An agent of this computer talks to its service by itself.
    let client = match held_apart(&cfg) {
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
            message.join(
                &attachments,
                &crate::security::PathGuard::new(&workspace, !cfg.agent.restrict_to_workspace),
            );
            crate::skills::note_call(message, &state.paths.data_dir, &cfg.agent.enabled_skills);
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
pub(super) async fn fit_local_context(cfg: &mut Config, http: &reqwest::Client) {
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
    let Ok(response) = request.send().await else {
        return;
    };
    let Ok(value) = response.json::<serde_json::Value>().await else {
        return;
    };
    let windows = crate::commands::models::parse_models(&value).context_windows;
    if let Some(&served) = windows.get(&profile.model) {
        if served >= 2_048 && served < profile.context_window as u64 {
            profile.context_window = served as u32;
        }
    }
}

/// Whether the model in use is one of an agent of this computer, which then
/// holds the conversation.
pub(in crate::commands) fn held_apart(cfg: &Config) -> bool {
    cfg.model.provider == ModelProvider::Api
        && cfg
            .model
            .active()
            .is_some_and(|profile| profile.program().is_some())
}

/// Client for the provider of the settings: the local server or the API.
pub(super) async fn chat_client(
    app: &AppHandle,
    state: &AppState,
    cfg: &Config,
    session_id: &str,
) -> Result<ChatClient, String> {
    let client = match cfg.model.provider {
        ModelProvider::Local => {
            let client = local_client(app, state, session_id).await?;
            crate::kv::enter(state, session_id).await;
            client
        }
        ModelProvider::Api => {
            let profile = cfg
                .model
                .active()
                .ok_or("Aucun profil API n'est choisi dans les réglages.")?;
            ChatClient::for_profile(
                profile,
                state.http.clone(),
                &state.paths.data_dir,
                session_id,
            )?
        }
    };
    Ok(client.with_log(CallLog::new(cfg, &state.paths.data_dir, session_id, "main")))
}

pub(super) async fn local_client(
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
pub(super) async fn wait_until_running(state: &AppState) -> Result<(), String> {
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
                return Err(status.error.unwrap_or_else(|| {
                    "Le serveur local s'est arrêté pendant le chargement.".into()
                }))
            }
        }
    }
}

pub(super) fn check_server_ready(status: &ServerStatus) -> Result<(), String> {
    match status.state.as_str() {
        "running" => Ok(()),
        "starting" => Err("Le model local est encore en train de charger.".into()),
        _ => Err("Le serveur local est arrêté. Démarre-le pour envoyer un message.".into()),
    }
}

/// Appends the user message, or with None drops the answer to the last one so
/// it is written again. The steps before that answer stay: a mail sent or a
/// command run must not be done twice.
pub(super) fn record_message(session: &mut Session, content: Option<String>) -> Result<(), String> {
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
                .rposition(|message| {
                    message.role != "assistant"
                        || message.tool_calls.iter().flatten().next().is_some()
                })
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
