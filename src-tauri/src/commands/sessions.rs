//! Conversations and projects: listing, naming, filing, searching.

use tauri::State;

use crate::agent::claude_code::{import, others};
use crate::config::Program;
use crate::config::{self, Config, ModelProvider};
use crate::sessions::{self, Session, SessionSummary};
use crate::state::AppState;

#[tauri::command]
pub async fn list_sessions(state: State<'_, AppState>) -> Result<Vec<SessionSummary>, String> {
    let sessions = state.sessions.read().await;
    let mut summaries: Vec<SessionSummary> = sessions
        .values()
        .filter(|s| !s.is_blank())
        .map(|s| s.summary())
        .collect();
    summaries.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    Ok(summaries)
}

#[tauri::command]
pub async fn create_session(
    state: State<'_, AppState>,
    chat: Option<bool>,
) -> Result<Session, String> {
    let session = new_session(state.inner(), None, None).await?;
    if chat != Some(true) {
        return Ok(session);
    }
    edit_session(state.inner(), &session.id, |session| {
        session.chat = true;
        Ok(())
    })
    .await
}

/// A new, empty conversation, written to disk once it holds something. `title` names it at once; otherwise
/// its first message will. `collection` files it under a project.
pub(super) async fn new_session(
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
    // Its git copy goes with it, unless it holds work that is nowhere else.
    if state
        .sessions
        .read()
        .await
        .get(&id)
        .is_some_and(|session| session.worktree.is_some())
    {
        super::worktree::leave(state.inner(), &id).await?;
    }
    remove_session(state.inner(), &id).await
}

/// Forgets a conversation: its messages, its joined files, what it cost.
pub(super) async fn remove_session(state: &AppState, id: &str) -> Result<(), String> {
    let workspace = state.config.read().await.agent.workspace.clone();
    let removed = state.sessions.write().await.remove(id);
    let project = removed.map(|session| session.project(&workspace));
    crate::terminal::close(id);
    sessions::delete(&state.paths.sessions_dir, id)
        .await
        .map_err(|e| format!("suppression : {e}"))?;
    if let Ok(dir) = crate::attachments::dir(&state.paths.data_dir, id) {
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
    crate::usage::forget_session(&state.paths.data_dir, id, project);
    crate::meaning::forget(&state.paths.data_dir, id);
    crate::kv::forget(state, id).await;
    Ok(())
}

/// A second conversation that goes on from the same point. With `before`, it
/// holds only what came before this message of the user.
#[tauri::command]
pub async fn duplicate_session(
    state: State<'_, AppState>,
    id: String,
    before: Option<String>,
) -> Result<Session, String> {
    if state.running.lock().await.contains(&id) {
        return Err("Cette conversation travaille : attends la fin pour la dupliquer.".into());
    }
    duplicate(state.inner(), &id, before.as_deref()).await
}

async fn duplicate(state: &AppState, id: &str, before: Option<&str>) -> Result<Session, String> {
    let mut copy = state
        .sessions
        .read()
        .await
        .get(id)
        .cloned()
        .ok_or("session introuvable")?;
    if let Some(message) = before {
        rewind(&mut copy, message)?;
    }
    copy.id = uuid::Uuid::new_v4().to_string();
    copy.title = format!(
        "{} (copie)",
        crate::tools::truncate_chars(copy.title.trim_end_matches(" (copie)"), 70).0
    );
    copy.created_at = crate::sessions::now_ms();
    copy.updated_at = copy.created_at;
    copy.usage = Default::default();
    copy.pinned = false;
    copy.keep_warm = false;
    copy.warmed_at = None;
    copy.draft = None;
    // Claude Code writes in its own copy: two conversations cannot share it.
    copy.claude = None;
    copy.comparison = None;
    if let Some(worktree) = copy.worktree.take() {
        copy.workspace = worktree.origin;
    }
    // Its joined files too: they go with the conversation they are in.
    let (from, to) = (
        crate::attachments::dir(&state.paths.data_dir, id)?,
        crate::attachments::dir(&state.paths.data_dir, &copy.id)?,
    );
    if from.is_dir() {
        std::fs::create_dir_all(&to).map_err(|e| format!("copie des pièces jointes : {e}"))?;
        for file in std::fs::read_dir(&from)
            .map_err(|e| format!("copie des pièces jointes : {e}"))?
            .flatten()
        {
            if file.file_type().is_ok_and(|kind| kind.is_file()) {
                std::fs::copy(file.path(), to.join(file.file_name()))
                    .map_err(|e| format!("copie des pièces jointes : {e}"))?;
            }
        }
        for message in &mut copy.messages {
            let mut files = message.attachments();
            for file in &mut files {
                if let Ok(name) = std::path::Path::new(&file.path).strip_prefix(&from) {
                    file.path = to.join(name).to_string_lossy().to_string();
                }
            }
            if let (false, Some(meta)) = (files.is_empty(), &mut message.meta) {
                meta["attachments"] = serde_json::json!(files);
            }
        }
    }
    sessions::save(&state.paths.sessions_dir, &copy)
        .await
        .map_err(|e| format!("création de la session : {e}"))?;
    state
        .sessions
        .write()
        .await
        .insert(copy.id.clone(), copy.clone());
    Ok(copy)
}

/// The conversations of the agents of this computer, for the user to pick one.
#[tauri::command]
pub async fn list_agent_sessions(state: State<'_, AppState>) -> Result<Vec<import::Found>, String> {
    let held = state
        .sessions
        .read()
        .await
        .values()
        .filter_map(|session| session.claude.as_ref())
        .map(|kept| kept.id.clone())
        .collect();
    let (claude, mut found) = tokio::join!(
        tokio::task::spawn_blocking(import::list),
        others::sessions(&held)
    );
    found.extend(claude.map_err(|e| e.to_string())?);
    found.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    Ok(found)
}

/// Goes on in Agion with a conversation of an agent, which stays as it is.
#[tauri::command]
pub async fn import_agent_session(
    state: State<'_, AppState>,
    program: Program,
    id: String,
    config_dir: String,
) -> Result<Session, String> {
    let cfg = state.config.read().await.clone();
    let (data, resources) = (
        state.paths.data_dir.clone(),
        state.paths.resource_dir.clone(),
    );
    let session = if program == Program::ClaudeCode {
        tokio::task::spawn_blocking(move || import::read(&cfg, &id, &config_dir, &data, &resources))
            .await
            .map_err(|e| e.to_string())??
    } else {
        others::read(program, &cfg, &id, &config_dir, &data, &resources).await?
    };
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

/// Applies `change` to a stored session and saves it.
pub(crate) async fn edit_session(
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

/// Goes back to just before this message of the user: it and all that followed go.
#[tauri::command]
pub async fn rewind_session(
    state: State<'_, AppState>,
    id: String,
    message_id: String,
) -> Result<Session, String> {
    if state.running.lock().await.contains(&id) {
        return Err("Cette conversation travaille : arrête-la d'abord.".into());
    }
    // A run waiting for a usage limit would start again on what was removed.
    state.resumes.lock().await.remove(&id);
    edit_session(state.inner(), &id, |session| rewind(session, &message_id)).await
}

fn rewind(session: &mut Session, message_id: &str) -> Result<(), String> {
    let at = session
        .messages
        .iter()
        .position(|message| message.id == message_id && message.role == "user")
        .ok_or("message introuvable")?;
    session.messages.truncate(at);
    if session.summary_through > at {
        session.compacted_summary = None;
        session.summary_through = 0;
    }
    session.shortened_through = session.shortened_through.min(at);
    // Claude Code keeps the conversation on its side: one that saw more starts afresh.
    if session
        .claude
        .as_ref()
        .is_some_and(|claude| claude.seen > at)
    {
        session.claude = None;
    }
    session.draft = None;
    session.touch();
    Ok(())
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
        if session.worktree.is_some() {
            return Err(
                "Cette conversation a sa copie git : quitte-la avant de changer de dossier.".into(),
            );
        }
        session.workspace = workspace;
        Ok(())
    })
    .await
}

/// Gives one conversation its own model and effort. The others keep theirs,
/// and so do the settings.
#[tauri::command]
pub async fn set_session_model(
    state: State<'_, AppState>,
    id: String,
    choice: sessions::SessionModel,
) -> Result<Session, String> {
    if state.running.lock().await.contains(&id) {
        return Err("impossible de changer de model pendant une génération".into());
    }
    if !config::EFFORTS.contains(&choice.effort.as_str()) {
        return Err(format!("effort inconnu : {}", choice.effort));
    }
    edit_session(state.inner(), &id, |session| {
        session.choice = Some(choice);
        Ok(())
    })
    .await
}

/// Fixes the goal of a conversation, or clears it with None.
#[tauri::command]
pub async fn set_session_goal(
    state: State<'_, AppState>,
    id: String,
    goal: Option<String>,
) -> Result<Session, String> {
    let goal = goal
        .map(|goal| goal.trim().to_string())
        .filter(|goal| !goal.is_empty());
    edit_session(state.inner(), &id, |session| {
        session.goal = goal;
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

/// Keeps a conversation in the cache of its service during the pauses, or not.
#[tauri::command]
pub async fn set_session_keep_warm(
    state: State<'_, AppState>,
    id: String,
    keep_warm: bool,
) -> Result<Session, String> {
    edit_session(state.inner(), &id, |session| {
        session.keep_warm = keep_warm;
        Ok(())
    })
    .await
}

/// A colour the interface can put in a style as it is: "#rrggbb", nothing else.
fn is_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Colours a conversation in the list, or takes its colour off with None.
#[tauri::command]
pub async fn set_session_color(
    state: State<'_, AppState>,
    id: String,
    color: Option<String>,
) -> Result<Session, String> {
    if color.as_deref().is_some_and(|color| !is_color(color)) {
        return Err("couleur invalide".into());
    }
    edit_session(state.inner(), &id, |session| {
        session.color = color;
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
pub(super) fn rename_project(cfg: &mut Config, index: usize, to: Option<String>) {
    let from = cfg.projects[index].name.clone();
    for task in cfg
        .scheduled_tasks
        .iter_mut()
        .filter(|task| task.project == from)
    {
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
pub(super) async fn workspace_of(state: &AppState, session_id: Option<&str>) -> std::path::PathBuf {
    let session = match session_id {
        Some(id) => state.sessions.read().await.get(id).cloned(),
        None => None,
    };
    let cfg = state.config.read().await;
    let path = session.and_then(|session| folder_of(&cfg, &session));
    crate::config::expand_tilde(path.as_ref().unwrap_or(&cfg.agent.workspace))
}

/// Folder of a conversation: its own, else its project's, None for the settings'.
/// A free talk starts from the user's own, except when the agent is held in its
/// folder: the sandbox or the restricted mode would open everything there.
pub(crate) fn folder_of(cfg: &Config, session: &Session) -> Option<String> {
    if session.chat {
        let held = cfg.agent.sandbox_enabled || cfg.agent.restrict_to_workspace;
        return dirs::home_dir()
            .filter(|_| !held)
            .map(|home| home.to_string_lossy().to_string());
    }
    let project = || {
        project_of(cfg, session)
            .map(|project| project.workspace)
            .filter(|path| !path.is_empty())
    };
    session.workspace.clone().or_else(project)
}

/// Settings of the project a conversation is filed under, if it has some.
pub(super) fn project_of(cfg: &Config, session: &Session) -> Option<config::ProjectConfig> {
    let name = session.collection.as_deref()?;
    cfg.projects
        .iter()
        .find(|project| project.name == name)
        .cloned()
}

/// A conversation whose messages contain the searched words.
#[derive(serde::Serialize)]
pub struct SearchHit {
    pub(super) id: String,
    pub(super) snippet: String,
}

/// Searches the words of every conversation, the newest first.
#[tauri::command]
pub async fn search_sessions(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchHit>, String> {
    const MAX_HITS: usize = 50;
    let needle = crate::memory::fold(query.trim());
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

#[cfg(test)]
mod tests;
