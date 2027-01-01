//! Runs of the agent: starting one, feeding it, stopping it, and the scheduled tasks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::AppHandle;
use async_trait::async_trait;
use serde_json::json;
use tauri::{Emitter, State};
use tokio::sync::oneshot;

use super::models::start_server;
use super::sessions::{edit_session, folder_of, new_session, project_of, remove_session};
use crate::agent::{run_agent, AgentError, AgentHost, ASK_USER};
use crate::audit;
use crate::calls::CallLog;
use crate::config::{self, Config, ModelProvider};
use crate::context::Writer;
use crate::events::{AgentEvent, ServerStatus};
use crate::llm::{ChatClient, LlmError, Meter};
use crate::panics::caught;
use crate::schedule::{self, LastRun, RunState};
use crate::sessions::{self, Joined, Message, Quote, Session, SessionModel};
use crate::state::AppState;
use crate::tools::ApprovalRequest;

mod host;
mod start;
use host::*;
use start::*;
pub(super) use start::{held_apart, run_config, start_run};

/// Where a run leaves its task, and why. `failure` is what the agent said of a
/// run that ended without a real answer.
fn run_end(
    outcome: &Result<(), AgentError>,
    failure: Option<String>,
) -> (RunState, Option<String>) {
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

/// Whether one more conversation can start generating right now: a place is
/// free, and the local model is not still loading.
pub(crate) async fn can_start_run(state: &AppState, task: &crate::config::ScheduledTask) -> bool {
    // A scheduled task starts a conversation of its own, on its model or the one of the settings.
    let (limit, local) = {
        let cfg = state.config.read().await;
        let local = match &task.choice {
            Some(own) => own.is_local(),
            None => cfg.model.provider == ModelProvider::Local,
        };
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
    let kind = |session: &&Session| {
        session
            .choice
            .as_ref()
            .map_or(default, SessionModel::is_local)
            == local
    };
    sessions
        .values()
        .filter(kind)
        .map(|session| session.id.clone())
        .collect()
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
        if let Some(own) = &task.choice {
            // Never another model instead: it could cost more, or send elsewhere.
            own.apply(&mut cfg.clone()).map_err(|_| {
                format!(
                    "Le model de cette tâche, « {} », n'est plus disponible. Choisis-en un autre dans Réglages, Tâches planifiées.",
                    own.model.rsplit(['/', '\\']).next().unwrap_or(&own.model)
                )
            })?;
        }
        cfg.projects
            .iter()
            .any(|project| project.name == task.project)
    };
    let project = known.then_some(task.project.as_str());
    let session = new_session(state, Some(name.unwrap_or("Tâche planifiée")), project).await?;
    if task.choice.is_none() {
        return Ok(session);
    }
    let id = session.id;
    super::sessions::edit_session(state, &id, |stored| {
        stored.choice = task.choice.clone();
        Ok(())
    })
    .await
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
        crate::note!("{error}");
    }
    let started = start_run(
        app,
        state,
        id.clone(),
        prompt,
        Joined::default(),
        Some(task),
    )
    .await;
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
fn interrupted(
    mut runs: schedule::Runs,
    running: &std::collections::HashSet<String>,
) -> schedule::Runs {
    for run in runs
        .values_mut()
        .filter(|run| run.state == RunState::Running)
    {
        if !run
            .session_id
            .as_ref()
            .is_some_and(|id| running.contains(id))
        {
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
        crate::note!("{error}");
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
    quotes: Option<Vec<Quote>>,
) -> Result<Option<String>, String> {
    say(
        &app,
        state.inner(),
        session_id,
        content,
        Joined {
            attachments: attachments.unwrap_or_default(),
            quotes: quotes.unwrap_or_default(),
        },
    )
    .await
}

/// Takes back a message its run did not read yet. False when it is too late.
#[tauri::command]
pub async fn withdraw_message(
    state: State<'_, AppState>,
    session_id: String,
    message_id: String,
) -> Result<bool, String> {
    Ok(withdraw(state.inner(), &session_id, &message_id))
}

fn withdraw(state: &AppState, session_id: &str, message_id: &str) -> bool {
    let mut pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
    let Some(waiting) = pending.get_mut(session_id) else {
        return false;
    };
    let before = waiting.len();
    waiting.retain(|message| message.id != message_id);
    let withdrawn = waiting.len() < before;
    if withdrawn {
        sessions::drop_pending(&state.paths.sessions_dir, session_id, |message| {
            message.id == message_id
        });
    }
    withdrawn
}

/// Gives a message to a conversation: to its run when it works, which gives
/// the id of the message that waits, or in a new one.
pub(crate) async fn say(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    content: String,
    mut with: Joined,
) -> Result<Option<String>, String> {
    let content = content.trim().to_string();
    if !with.attachments.is_empty() {
        let dir = crate::attachments::dir(&state.paths.data_dir, &session_id)?;
        with.attachments = crate::attachments::validate(&dir, with.attachments)?;
    }
    if content.is_empty() && with.attachments.is_empty() {
        return Err("message vide".into());
    }
    let quoted = with.quotes.iter().map(|quote| quote.text.chars().count());
    if content.chars().count() + quoted.sum::<usize>() > 100_000 {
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
            message.join(&with, &guard);
            let id = message.id.clone();
            // On disk first: Agion may close before its run reads it.
            sessions::add_pending(&state.paths.sessions_dir, &session_id, &message)
                .map_err(|e| format!("enregistrement : {e}"))?;
            let mut pending = state.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.entry(session_id).or_default().push(message);
            return Ok(Some(id));
        }
    }
    start_run(app, state, session_id, Some(content), with, None)
        .await
        .map(|()| None)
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
        runs.get(&task.id).is_some_and(|run| {
            run.state != RunState::Done && run.session_id.as_deref() == Some(&session_id)
        })
    });
    start_run(
        &app,
        state.inner(),
        session_id,
        None,
        Joined::default(),
        task,
    )
    .await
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
    let host = TauriHost::new(
        app.clone(),
        state.clone(),
        cancel,
        session_id.clone(),
        unattended,
    );

    let app_clone = app.clone();
    let state_clone = state.clone();
    let cancel_id = session_id;
    tauri::async_runtime::spawn(async move {
        let (data, resources) = (&state_clone.paths.data_dir, &state_clone.paths.resource_dir);
        crate::warm::resumed(data, &session);
        let work = async {
            match &client {
                Some(client) => run_agent(&host, client, &cfg, &mut session, data, resources).await,
                None => {
                    crate::agent::claude_code::run(
                        &host,
                        &cfg,
                        &mut session,
                        &state_clone.http,
                        data,
                        resources,
                    )
                    .await
                }
            }
        };
        // Without this, the conversation would look at work until the next launch.
        let outcome = caught(work).await.unwrap_or(Err(AgentError::Broken));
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
                    "Sans réponse de ta part en une heure, la tâche s'est arrêtée à cette étape : {summary}. Relance pour la reprendre."
                ),
                AgentError::Llm(LlmError::Limit { until, .. }) => {
                    let end = limit_end(*until);
                    resume_at = Some(end);
                    format!(
                        "{}. Tu peux changer de model et cliquer sur Relancer sans attendre.",
                        crate::agent::resumes_at(end)
                    )
                }
                AgentError::Limit(_) | AgentError::Broken => error.to_string(),
                AgentError::Llm(e) => format!("{e}"),
            };
            let stop = match error {
                AgentError::Cancelled => "cancelled",
                AgentError::Unanswered(_) => "unanswered",
                AgentError::Limit(_) => "limit",
                AgentError::Llm(_) | AgentError::Broken => "error",
            };
            host.log_end(stop, None, None, Some(&message));
            if stop == "error" {
                crate::note!("conversation {cancel_id} arrêtée : {message}");
            }
            let _ = app_clone.emit(
                "agion://agent",
                AgentEvent::Error {
                    session_id: cancel_id.clone(),
                    message,
                    cancelled: matches!(error, AgentError::Cancelled),
                },
            );
        }
        let reply = session
            .messages
            .last()
            .filter(|last| outcome.is_ok() && last.role == "assistant" && last.tool_calls.is_none())
            .map(|last| last.to_api(cfg.preserve_reasoning()));
        if matches!(&outcome, Ok(()) | Err(AgentError::Cancelled)) {
            crate::warm::remember(&state_clone, &cancel_id, client.as_ref(), &cfg).await;
        }
        release_run(&state_clone, &cancel_id).await;
        if let (Some(client), Some(reply)) = (&client, reply) {
            crate::kv::settle(&state_clone, client, &cancel_id, reply).await;
        }
        if let Some(end) = resume_at {
            plan_resume(&app_clone, &state_clone, &cancel_id, end);
        }
    });
}

/// The plan, the quota or the credit of the model is used up.
fn is_used_up(error: &AgentError) -> bool {
    matches!(
        error,
        AgentError::Llm(
            LlmError::Limit { .. }
                | LlmError::Api {
                    status: 402 | 429,
                    ..
                }
        )
    )
}

/// Gives a conversation to the model `other`, which goes on from its last
/// step. In its own task: a run cannot await the one that follows it.
fn switch_model(
    app: &AppHandle,
    state: &AppState,
    session_id: String,
    other: sessions::SessionModel,
) {
    let (app, state) = (app.clone(), state.clone());
    tauri::async_runtime::spawn(async move {
        let name = other.model.clone();
        let chosen = edit_session(&state, &session_id, |session| {
            session.choice = Some(other);
            Ok(())
        })
        .await;
        let started = match chosen {
            Ok(_) => start_run(
                &app,
                &state,
                session_id.clone(),
                None,
                Joined::default(),
                None,
            )
            .await
            .map(|_| ()),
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
    until
        .map(|until| until + 20)
        .filter(|end| *end > now)
        .unwrap_or(now + LIMIT_RETRY)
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
                    message.role != "assistant"
                        || message.tool_calls.iter().flatten().next().is_some()
                })
            })
        };
        if !waiting {
            return;
        }
        if let Err(error) =
            start_run(&app, &state, session.clone(), None, Joined::default(), None).await
        {
            crate::note!("reprise automatique impossible : {error}");
        }
    });
}

/// Gives back the place of a conversation that stopped generating.
async fn release_run(state: &AppState, session_id: &str) {
    // Nothing more is added for now: the conversation goes back to one file.
    {
        let stored = state.sessions.write().await;
        if let Some(session) = stored.get(session_id) {
            if let Err(error) = sessions::settle(&state.paths.sessions_dir, session).await {
                crate::note!("conversation {session_id} non regroupée : {error}");
            }
        }
    }
    crate::peers::left(session_id);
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
    sessions::drop_pending(&state.paths.sessions_dir, session_id, |_| true);
    drop(running);
    let sync = &state.sync;
    sync.continued_here(&state.paths.data_dir, session_id);
    sync.after_run(&state.local(), session_id);
}

/// Takes the summary just written. An agent of this computer keeps a whole
/// conversation of its own, which it would go on with: it starts a new one from
/// the summary.
fn keep_summary(stored: &mut Session, written: Session, held: bool) {
    stored.compacted_summary = written.compacted_summary;
    stored.summary_through = written.summary_through;
    stored.shortened_through = written.shortened_through;
    if held && stored.compacted_summary.is_some() {
        stored.claude = None;
    }
}

/// Shortens a conversation `model` is about to take over: it summarises it, unless
/// the user prefers the record Agion makes alone. The settings are left alone: the
/// interface switches once this has worked.
#[tauri::command]
pub async fn compact_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    model: config::ModelConfig,
    focus: Option<String>,
    without_model: Option<bool>,
) -> Result<crate::context::Compacted, String> {
    let state = state.inner();
    let mut cfg = state.config.read().await.clone();
    if let Some(alone) = without_model {
        cfg.agent.compact_without_model = alone;
    }
    cfg.model = model;
    let local = cfg.model.provider == ModelProvider::Local;
    let same = same_kind(state, local).await;
    reserve_run(
        &mut *state.running.lock().await,
        &same,
        &session_id,
        run_limit(&cfg, local),
    )?;
    let cancel = Arc::new(AtomicBool::new(false));
    state
        .cancels
        .lock()
        .await
        .insert(session_id.clone(), cancel.clone());
    let work = async {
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
        let alone = cfg.agent.compact_without_model;
        // A local model just picked is still loading.
        let loading = state.server.lock().await.status().state == "starting";
        if cfg.model.provider == ModelProvider::Local && loading && !alone {
            tokio::select! {
                ready = wait_until_running(state) => ready?,
                _ = crate::llm::cancelled(&cancel) => return Err("Résumé annulé.".into()),
            }
        }
        fit_local_context(&mut cfg, &state.http).await;
        let client;
        let writer = match cfg.model.active().filter(|_| held_apart(&cfg)) {
            _ if alone => None,
            Some(profile) => Some(Writer::Program(profile)),
            None => {
                client = chat_client(&app, state, &cfg, &session_id).await?;
                Some(Writer::Client(&client))
            }
        };
        let compacted =
            crate::context::compact_with(writer, &cfg, &mut session, &cancel, focus.as_deref())
                .await
                .map_err(|error| format!("La conversation n'a pas pu être résumée : {error}"))?;
        // Only the summary: the name or the project may have changed meanwhile.
        edit_session(state, &session_id, |stored| {
            keep_summary(stored, session, held_apart(&cfg));
            Ok(())
        })
        .await?;
        Ok(compacted)
    };
    let compacted = caught(work).await.unwrap_or_else(|| {
        Err("Erreur interne d'Agion pendant le résumé. La conversation n'a pas changé.".into())
    });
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

pub(crate) async fn answer_approval(
    state: &AppState,
    call_id: &str,
    allow: bool,
    choice: Option<String>,
) -> Result<(), String> {
    let sender = state.approvals.lock().await.remove(call_id);
    match sender {
        Some(sender) => sender
            .send(allow.then(|| choice.unwrap_or_default()))
            .map_err(|_| "la demande a expiré".to_string()),
        None => Err("demande d'approbation introuvable ou déjà traitée".into()),
    }
}

#[cfg(test)]
mod tests;
