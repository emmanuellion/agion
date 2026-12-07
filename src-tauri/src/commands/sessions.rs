//! Conversations and projects: listing, naming, filing, searching.

use tauri::State;

use crate::config::{self, Config, ModelProvider};
use crate::sessions::{self, Session, SessionSummary};
use crate::state::AppState;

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
    remove_session(state.inner(), &id).await
}

/// Forgets a conversation: its messages, its joined files, what it cost.
pub(super) async fn remove_session(state: &AppState, id: &str) -> Result<(), String> {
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

/// Applies `change` to a stored session and saves it.
pub(super) async fn edit_session(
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
pub(super) fn rename_project(cfg: &mut Config, index: usize, to: Option<String>) {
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
pub(super) async fn workspace_of(state: &AppState, session_id: Option<&str>) -> std::path::PathBuf {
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
pub(super) fn project_of(cfg: &Config, session: &Session) -> Option<config::ProjectConfig> {
    let name = session.collection.as_deref()?;
    cfg.projects.iter().find(|project| project.name == name).cloned()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_state as state;
    use crate::sessions::Message;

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
}
