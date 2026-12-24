//! Conversations and projects: listing, naming, filing, searching.

use tauri::State;

use crate::config::{self, Config, ModelProvider};
use crate::sessions::{self, Session, SessionSummary};
use crate::state::AppState;

#[tauri::command]
pub async fn list_sessions(state: State<'_, AppState>) -> Result<Vec<SessionSummary>, String> {
    let sessions = state.sessions.read().await;
    let mut summaries: Vec<SessionSummary> = sessions.values().filter(|s| !s.is_blank()).map(|s| s.summary()).collect();
    summaries.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    Ok(summaries)
}

#[tauri::command]
pub async fn create_session(state: State<'_, AppState>, chat: Option<bool>) -> Result<Session, String> {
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
    if state.sessions.read().await.get(&id).is_some_and(|session| session.worktree.is_some()) {
        super::worktree::leave(state.inner(), &id).await?;
    }
    remove_session(state.inner(), &id).await
}

/// Forgets a conversation: its messages, its joined files, what it cost.
pub(super) async fn remove_session(state: &AppState, id: &str) -> Result<(), String> {
    state.sessions.write().await.remove(id);
    crate::terminal::close(id);
    sessions::delete(&state.paths.sessions_dir, id)
        .await
        .map_err(|e| format!("suppression : {e}"))?;
    if let Ok(dir) = crate::attachments::dir(&state.paths.data_dir, id) {
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
    crate::usage::forget_session(&state.paths.data_dir, id);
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
    let mut copy = state.sessions.read().await.get(id).cloned().ok_or("session introuvable")?;
    if let Some(message) = before {
        rewind(&mut copy, message)?;
    }
    copy.id = uuid::Uuid::new_v4().to_string();
    copy.title = format!("{} (copie)", crate::tools::truncate_chars(copy.title.trim_end_matches(" (copie)"), 70).0);
    copy.created_at = crate::sessions::now_ms();
    copy.updated_at = copy.created_at;
    copy.usage = Default::default();
    copy.pinned = false;
    copy.draft = None;
    // Claude Code writes in its own copy: two conversations cannot share it.
    copy.claude = None;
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
        for file in std::fs::read_dir(&from).map_err(|e| format!("copie des pièces jointes : {e}"))?.flatten() {
            if file.file_type().is_ok_and(|kind| kind.is_file()) {
                std::fs::copy(file.path(), to.join(file.file_name())).map_err(|e| format!("copie des pièces jointes : {e}"))?;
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
    sessions::save(&state.paths.sessions_dir, &copy).await.map_err(|e| format!("création de la session : {e}"))?;
    state.sessions.write().await.insert(copy.id.clone(), copy.clone());
    Ok(copy)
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

/// Goes back to just before this message of the user: it and all that followed go.
#[tauri::command]
pub async fn rewind_session(state: State<'_, AppState>, id: String, message_id: String) -> Result<Session, String> {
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
    if session.claude.as_ref().is_some_and(|claude| claude.seen > at) {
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
            return Err("Cette conversation a sa copie git : quitte-la avant de changer de dossier.".into());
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
    let goal = goal.map(|goal| goal.trim().to_string()).filter(|goal| !goal.is_empty());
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

/// A colour the interface can put in a style as it is: "#rrggbb", nothing else.
fn is_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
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
    let path = session.and_then(|session| folder_of(&cfg, &session));
    crate::config::expand_tilde(path.as_ref().unwrap_or(&cfg.agent.workspace))
}

/// Folder of a conversation: its own, else its project's, None for the settings'.
/// A free talk starts from the user's own, except when the agent is held in its
/// folder: the sandbox or the restricted mode would open everything there.
pub(super) fn folder_of(cfg: &Config, session: &Session) -> Option<String> {
    if session.chat {
        let held = cfg.agent.sandbox_enabled || cfg.agent.restrict_to_workspace;
        return dirs::home_dir().filter(|_| !held).map(|home| home.to_string_lossy().to_string());
    }
    let project = || project_of(cfg, session).map(|project| project.workspace).filter(|path| !path.is_empty());
    session.workspace.clone().or_else(project)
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

    #[test]
    fn only_a_plain_hex_colour_is_kept() {
        assert!(is_color("#2f855A"));
        for text in ["", "red", "#fff", "2f855a", "#2f855g", "#2f855a;x", "#éééé"] {
            assert!(!is_color(text), "{text}");
        }
    }

    #[test]
    fn a_free_talk_starts_from_home_unless_the_agent_is_held_in_its_folder() {
        let mut cfg = Config::default();
        let mut session = Session::new(None);
        assert_eq!(folder_of(&cfg, &session), None);
        session.chat = true;
        let home = dirs::home_dir().map(|home| home.to_string_lossy().to_string());
        cfg.agent.sandbox_enabled = false;
        cfg.agent.restrict_to_workspace = false;
        assert_eq!(folder_of(&cfg, &session), home);
        cfg.agent.restrict_to_workspace = true;
        assert_eq!(folder_of(&cfg, &session), None);
        cfg.agent.restrict_to_workspace = false;
        cfg.agent.sandbox_enabled = true;
        assert_eq!(folder_of(&cfg, &session), None);
    }

    #[test]
    fn going_back_removes_the_message_and_all_that_knew_it() {
        let mut session = Session::new(None);
        for text in ["un", "deux", "trois"] {
            session.messages.push(Message::user(text));
            session.messages.push(Message::assistant(Some(text.into()), None, Vec::new()));
        }
        session.compacted_summary = Some("un".into());
        session.summary_through = 2;
        session.shortened_through = 6;
        session.claude = Some(crate::sessions::ClaudeSession { id: "c".into(), seen: 6, folder: String::new(), tokens: 9 });
        let ids: Vec<String> = session.messages.iter().map(|message| message.id.clone()).collect();

        assert!(rewind(&mut session, &ids[3]).is_err(), "only a message of the user");
        rewind(&mut session, &ids[2]).unwrap();
        assert_eq!((session.messages.len(), session.shortened_through), (2, 2));
        assert!(session.claude.is_none());
        assert!(session.compacted_summary.is_some(), "the summary only covers what stays");
        rewind(&mut session, &ids[0]).unwrap();
        assert!(session.messages.is_empty() && session.compacted_summary.is_none() && session.summary_through == 0);
    }

    #[tokio::test]
    async fn a_copy_stands_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        session.title = "Devis".into();
        session.pinned = true;
        let joined = crate::attachments::dir(dir.path(), &session.id).unwrap();
        let file = crate::attachments::add_data(&joined, "a.txt", b"x").unwrap();
        session.messages.push(Message::user("un").with_meta(serde_json::json!({"attachments": [file]})));
        session.messages.push(Message::assistant(Some("ok".into()), None, Vec::new()));
        session.messages.push(Message::user("deux"));
        let last = session.messages[2].id.clone();
        let state = state(dir.path().to_path_buf(), &session);

        let whole = duplicate(&state, &session.id, None).await.unwrap();
        assert_eq!((whole.messages.len(), whole.title.as_str(), whole.pinned), (3, "Devis (copie)", false));
        remove_session(&state, &session.id).await.unwrap();
        assert!(std::path::Path::new(&whole.messages[0].attachments()[0].path).is_file(), "it has its own files");
        let part = duplicate(&state, &whole.id, Some(&last)).await.unwrap();
        assert_eq!((part.messages.len(), part.title.as_str()), (2, "Devis (copie)"));
        assert!(part.id != whole.id && state.sessions.read().await.len() == 2);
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
}
