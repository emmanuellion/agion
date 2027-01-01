//! The same request given to several models, to put their work side by side.
//! Each one gets a conversation, and its own git copy when it changes files.

use std::path::Path;

use crate::AppHandle;
use tauri::State;

use super::runs::start_run;
use super::sessions::{edit_session, folder_of, new_session, remove_session};
use super::worktree::{self, git};
use crate::sessions::{now_ms, Comparison, Session, SessionModel};
use crate::state::AppState;
use crate::usage::SessionCost;

/// Conversations an API answers at once: see `runs::start::MAX_API_RUNS`.
const MAX_MODELS: usize = 4;
/// Characters of a diff worth sending to the window.
const DIFF_CHARS: usize = 200_000;
/// The options of the user's git must not change what we read back.
const DIFF: [&str; 7] = [
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "diff",
    "--no-ext-diff",
    "--no-textconv",
];

#[derive(serde::Serialize)]
pub struct Started {
    id: String,
    /// The models that could not start, and why.
    errors: Vec<String>,
}

/// Gives `prompt` to each model. `write`: each one works in its own copy of the
/// project; otherwise they only read and answer.
#[tauri::command]
pub async fn start_comparison(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: Option<String>,
    prompt: String,
    models: Vec<SessionModel>,
    write: bool,
) -> Result<Started, String> {
    let state = state.inner();
    let prompt = prompt.trim();
    let sessions = prepare(state, session_id.as_deref(), prompt, models, write).await?;
    let id = sessions
        .first()
        .and_then(|session| session.comparison.as_ref())
        .map(|own| own.id.clone())
        .unwrap_or_default();
    let mut errors = Vec::new();
    let count = sessions.len();
    for session in sessions {
        if let Err(error) = start_run(
            &app,
            state,
            session.id.clone(),
            Some(prompt.to_string()),
            crate::sessions::Joined::default(),
            None,
        )
        .await
        {
            errors.push(format!("{} : {error}", name_of(&session)));
            let _ = discard(state, &session).await;
        }
    }
    if errors.len() == count {
        return Err(errors.join("\n"));
    }
    Ok(Started { id, errors })
}

/// The name the user knows a model by: a local one is a path.
fn name_of(session: &Session) -> String {
    let Some(choice) = &session.choice else {
        return String::new();
    };
    match choice.is_local() {
        true => Path::new(&choice.model)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        false => choice.model.clone(),
    }
}

/// The conversations of a comparison, ready to run. All of them or none.
async fn prepare(
    state: &AppState,
    source: Option<&str>,
    prompt: &str,
    models: Vec<SessionModel>,
    write: bool,
) -> Result<Vec<Session>, String> {
    if prompt.is_empty() {
        return Err("Écris la demande à envoyer.".into());
    }
    if !(2..=MAX_MODELS).contains(&models.len()) {
        return Err(format!("Choisis de 2 à {MAX_MODELS} models."));
    }
    let source = match source {
        Some(id) => state.sessions.read().await.get(id).cloned(),
        None => None,
    };
    let id = uuid::Uuid::new_v4().to_string();
    let mut made: Vec<Session> = Vec::new();
    for model in models {
        let one = prepare_one(state, source.as_ref(), &id, prompt, model, write).await;
        match one {
            Ok(session) => made.push(session),
            Err(error) => {
                for session in &made {
                    let _ = discard(state, session).await;
                }
                return Err(error);
            }
        }
    }
    Ok(made)
}

async fn prepare_one(
    state: &AppState,
    source: Option<&Session>,
    comparison: &str,
    prompt: &str,
    model: SessionModel,
    write: bool,
) -> Result<Session, String> {
    let collection = source.and_then(|source| source.collection.clone());
    let mut session = new_session(state, None, collection.as_deref()).await?;
    session.choice = Some(model);
    let subject = crate::tools::truncate_chars(prompt.lines().next().unwrap_or_default(), 60).0;
    let title = format!("{} : {subject}", name_of(&session));
    let choice = session.choice.clone();
    let id = session.id.clone();
    let session = edit_session(state, &id, |session| {
        session.title = title;
        session.choice = choice;
        // The project itself, not the copy the first conversation may work in.
        if let Some(source) = source {
            session.workspace = source
                .worktree
                .as_ref()
                .map_or_else(|| source.workspace.clone(), |tree| tree.origin.clone());
            session.chat = source.chat && !write;
        }
        session.comparison = Some(Comparison {
            id: comparison.to_string(),
            base: None,
        });
        Ok(())
    })
    .await?;
    if !write {
        return Ok(session);
    }
    let copied = async {
        let session = worktree::start(state, &id, true).await?;
        let copy = session
            .worktree
            .as_ref()
            .map(|tree| tree.path.clone())
            .unwrap_or_default();
        let base = git(Path::new(&copy), &["rev-parse", "HEAD"])
            .await?
            .trim()
            .to_string();
        edit_session(state, &id, |session| {
            if let Some(own) = &mut session.comparison {
                own.base = Some(base);
            }
            Ok(())
        })
        .await
    };
    match copied.await {
        Ok(session) => Ok(session),
        Err(error) => {
            let session = state.sessions.read().await.get(&id).cloned();
            if let Some(session) = session {
                let _ = discard(state, &session).await;
            }
            Err(error)
        }
    }
}

#[derive(serde::Serialize)]
pub struct Compared {
    session_id: String,
    choice: Option<SessionModel>,
    running: bool,
    answer: String,
    /// From the request to the last thing written; until now while it works.
    duration_ms: i64,
    cost: SessionCost,
    /// What it changed in its copy. None without a copy, or while it works.
    diff: Option<String>,
    cut: bool,
    /// Why the changes could not be read.
    error: Option<String>,
}

#[derive(serde::Serialize)]
pub struct ComparisonView {
    prompt: String,
    /// Whether each model works in its own copy of the project.
    copies: bool,
    entries: Vec<Compared>,
}

/// Where each model of a comparison stands.
#[tauri::command]
pub async fn get_comparison(
    state: State<'_, AppState>,
    id: String,
) -> Result<ComparisonView, String> {
    view(state.inner(), &id).await
}

async fn view(state: &AppState, id: &str) -> Result<ComparisonView, String> {
    let sessions = members(state, id).await;
    if sessions.is_empty() {
        return Err("Cette comparaison n'existe plus.".into());
    }
    let running = state.running.lock().await.clone();
    let mut entries = Vec::new();
    for session in &sessions {
        let running = running.contains(&session.id);
        let (answer, duration_ms) = outcome(session, running);
        let (mut diff, mut cut, mut error) = (None, false, None);
        if let (false, Some(text)) = (running, changes(session).await) {
            match text {
                Ok(text) => {
                    cut = text.chars().nth(DIFF_CHARS).is_some();
                    diff = Some(text.chars().take(DIFF_CHARS).collect());
                }
                Err(cause) => error = Some(cause),
            }
        }
        entries.push(Compared {
            session_id: session.id.clone(),
            choice: session.choice.clone(),
            running,
            answer,
            duration_ms,
            cost: crate::usage::session_cost(&state.paths.data_dir, &session.id),
            diff,
            cut,
            error,
        });
    }
    let prompt = sessions[0]
        .messages
        .iter()
        .find(|message| message.role == "user")
        .and_then(|message| message.content.clone());
    Ok(ComparisonView {
        prompt: prompt.unwrap_or_default(),
        copies: sessions.iter().any(|session| session.worktree.is_some()),
        entries,
    })
}

/// The conversations of a comparison, in the order they were asked.
async fn members(state: &AppState, id: &str) -> Vec<Session> {
    let mut found: Vec<Session> = state
        .sessions
        .read()
        .await
        .values()
        .filter(|session| session.comparison.as_ref().is_some_and(|own| own.id == id))
        .cloned()
        .collect();
    found.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
    found
}

/// The answer to the compared request and the time it took. What the user asked
/// afterwards in one of the conversations is not part of it.
fn outcome(session: &Session, running: bool) -> (String, i64) {
    let mut asked = session
        .messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == "user")
        .map(|(index, _)| index);
    let Some(first) = asked.next() else {
        return Default::default();
    };
    let next = asked.next();
    let turn = &session.messages[first + 1..next.unwrap_or(session.messages.len())];
    let answer = turn
        .iter()
        .rev()
        .filter(|message| message.role == "assistant")
        .find_map(|message| {
            message
                .content
                .clone()
                .filter(|text| !text.trim().is_empty())
        })
        .unwrap_or_default();
    let start = session.messages[first].created_at;
    let end = match running && next.is_none() {
        true => now_ms(),
        false => turn.last().map_or(start, |message| message.created_at),
    };
    (answer, (end - start).max(0))
}

/// Everything a model changed since the comparison started, its commits
/// included. None when it has no copy.
async fn changes(session: &Session) -> Option<Result<String, String>> {
    let copy = session.worktree.as_ref()?.path.clone();
    let base = session.comparison.as_ref()?.base.clone()?;
    Some(
        async {
            let copy = Path::new(&copy);
            // The new files too: git diff leaves out those it does not follow.
            git(copy, &["add", "-N", "."]).await?;
            let mut args = DIFF.to_vec();
            args.push(&base);
            git(copy, &args).await
        }
        .await,
    )
}

/// Ends a comparison. The changes of the kept conversation go to the folder of
/// the project, without a commit, and the others are deleted with their copies.
/// Without `keep`, all of them are deleted.
#[tauri::command]
pub async fn end_comparison(
    state: State<'_, AppState>,
    id: String,
    keep: Option<String>,
) -> Result<(), String> {
    end(state.inner(), &id, keep.as_deref()).await
}

async fn end(state: &AppState, id: &str, keep: Option<&str>) -> Result<(), String> {
    let sessions = members(state, id).await;
    {
        let running = state.running.lock().await;
        if sessions.iter().any(|session| running.contains(&session.id)) {
            return Err(
                "Un model travaille encore : attends la fin, ou arrête-le dans sa conversation."
                    .into(),
            );
        }
    }
    if let Some(keep) = keep {
        let kept = sessions
            .iter()
            .find(|session| session.id == keep)
            .ok_or("Cette conversation n'est plus dans la comparaison.")?;
        bring_back(state, kept).await?;
    }
    let mut left = Vec::new();
    for session in sessions
        .iter()
        .filter(|session| Some(session.id.as_str()) != keep)
    {
        if let Err(error) = discard(state, session).await {
            left.push(format!("{} : {error}", name_of(session)));
        }
    }
    if left.is_empty() {
        return Ok(());
    }
    let kept = if keep.is_some() {
        "Les changements choisis sont dans ton projet. "
    } else {
        ""
    };
    Err(format!(
        "{kept}Une copie n'a pas pu être supprimée, sa conversation reste dans la liste. {}",
        left.join("\n")
    ))
}

/// Puts the work of a copy in the folder of the project. Git applies all of it
/// or nothing: on a refusal the copy is untouched.
async fn bring_back(state: &AppState, session: &Session) -> Result<(), String> {
    let base = session.comparison.as_ref().and_then(|own| own.base.clone());
    if let (Some(tree), Some(base)) = (&session.worktree, base) {
        let copy = Path::new(&tree.path);
        git(copy, &["add", "-N", "."]).await?;
        // Through a file: the text of a diff is not always UTF-8.
        let patch = state
            .paths
            .data_dir
            .join(format!("comparaison-{}.patch", session.id));
        let output = format!("--output={}", patch.display());
        let mut args = DIFF.to_vec();
        args.extend(["--binary", &output, &base]);
        let applied = async {
            git(copy, &args).await?;
            if std::fs::metadata(&patch).map_err(|e| format!("lecture des changements : {e}"))?.len() == 0 {
                return Ok(());
            }
            git(Path::new(&tree.repo), &["apply", "--whitespace=nowarn", &patch.to_string_lossy()]).await.map(drop).map_err(|error| {
                format!("Les changements ne s'appliquent pas à ton dossier, qui a changé depuis : rien n'a été modifié. {error}")
            })
        }
        .await;
        let _ = std::fs::remove_file(&patch);
        applied?;
    }
    crate::terminal::close(&session.id);
    edit_session(state, &session.id, |own| {
        if let Some(tree) = own.worktree.take() {
            own.workspace = tree.origin;
        }
        own.comparison = None;
        Ok(())
    })
    .await?;
    // Its work is in the project by now: a folder left over is only space.
    let _ = remove_copy(session).await;
    Ok(())
}

/// Deletes a conversation of a comparison, with its copy and its branch.
async fn discard(state: &AppState, session: &Session) -> Result<(), String> {
    // Windows does not remove the folder a terminal is in.
    crate::terminal::close(&session.id);
    remove_copy(session).await?;
    remove_session(state, &session.id).await
}

async fn remove_copy(session: &Session) -> Result<(), String> {
    let Some(tree) = &session.worktree else {
        return Ok(());
    };
    let repo = Path::new(&tree.repo);
    if Path::new(&tree.path).exists() {
        git(repo, &["worktree", "remove", "--force", &tree.path]).await?;
    }
    // Deleted by hand, the copy or the branch may already be gone.
    let _ = git(repo, &["worktree", "prune"]).await;
    let _ = git(repo, &["branch", "-D", &tree.branch]).await;
    if let Some(parent) = Path::new(&tree.path).parent() {
        // Only when empty.
        let _ = std::fs::remove_dir(parent);
    }
    Ok(())
}

/// Whether the folder of a conversation can be copied for each model.
#[tauri::command]
pub async fn can_compare_changes(
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Result<bool, String> {
    let folder = {
        let cfg = state.config.read().await;
        let sessions = state.sessions.read().await;
        let own = session_id.as_deref().and_then(|id| sessions.get(id));
        if own.is_some_and(|session| session.chat) {
            return Ok(false);
        }
        let folder = own
            .and_then(|session| folder_of(&cfg, session))
            .unwrap_or_else(|| cfg.agent.workspace.clone());
        crate::config::expand_tilde(&folder)
    };
    Ok(folder.is_dir()
        && git(&folder, &["rev-parse", "--verify", "HEAD"])
            .await
            .is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Message;

    fn model(name: &str) -> SessionModel {
        SessionModel {
            profile: "api".into(),
            model: name.into(),
            ..Default::default()
        }
    }

    async fn project(dir: &Path) -> (std::path::PathBuf, AppState, Session) {
        let repo = dir.join("projet");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("a.txt"), "un\n").unwrap();
        for args in [
            &["init", "-q"][..],
            // Git for Windows rewrites line endings unless the project says otherwise.
            &["config", "core.autocrlf", "false"],
            &["add", "."],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "un",
            ],
        ] {
            git(&repo, args).await.unwrap();
        }
        let mut source = Session::new(None);
        source.workspace = Some(repo.to_string_lossy().to_string());
        let state = crate::commands::test_state(dir.join("data"), &source);
        std::fs::create_dir_all(&state.paths.sessions_dir).unwrap();
        (repo, state, source)
    }

    #[tokio::test]
    async fn the_kept_changes_reach_the_project_and_the_others_go() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, state, source) = project(dir.path()).await;
        let made = prepare(
            &state,
            Some(&source.id),
            "Traduis",
            vec![model("a"), model("b")],
            true,
        )
        .await
        .unwrap();
        let id = made[0].comparison.clone().unwrap().id;
        let copies: Vec<_> = made
            .iter()
            .map(|session| session.worktree.clone().unwrap())
            .collect();
        assert_ne!(copies[0].path, copies[1].path);

        // A text that is not UTF-8, a new file, and a commit of its own.
        std::fs::write(Path::new(&copies[0].path).join("a.txt"), b"\xe9t\xe9\n").unwrap();
        std::fs::write(Path::new(&copies[0].path).join("neuf.txt"), "neuf\n").unwrap();
        git(Path::new(&copies[0].path), &["add", "a.txt"])
            .await
            .unwrap();
        git(
            Path::new(&copies[0].path),
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "deux",
            ],
        )
        .await
        .unwrap();
        std::fs::write(Path::new(&copies[1].path).join("a.txt"), "autre\n").unwrap();

        let shown = view(&state, &id).await.unwrap();
        assert!(shown.copies && shown.entries.len() == 2);
        let first = shown
            .entries
            .iter()
            .find(|entry| entry.session_id == made[0].id)
            .unwrap();
        assert!(
            first.diff.as_ref().unwrap().contains("b/neuf.txt")
                && first.diff.as_ref().unwrap().contains("b/a.txt")
        );

        // Nothing is lost when the project changed in the same place.
        std::fs::write(repo.join("a.txt"), "à moi\n").unwrap();
        assert!(end(&state, &id, Some(&made[0].id))
            .await
            .unwrap_err()
            .contains("rien n'a été modifié"));
        assert_eq!(
            std::fs::read_to_string(repo.join("a.txt")).unwrap(),
            "à moi\n"
        );
        assert!(!repo.join("neuf.txt").exists() && Path::new(&copies[1].path).exists());

        std::fs::write(repo.join("a.txt"), "un\n").unwrap();
        state.running.lock().await.insert(made[1].id.clone());
        assert!(
            end(&state, &id, Some(&made[0].id)).await.is_err(),
            "one still works"
        );
        state.running.lock().await.clear();
        end(&state, &id, Some(&made[0].id)).await.unwrap();
        assert_eq!(std::fs::read(repo.join("a.txt")).unwrap(), b"\xe9t\xe9\n");
        assert!(repo.join("neuf.txt").is_file());
        let sessions = state.sessions.read().await;
        assert!(!sessions.contains_key(&made[1].id));
        let kept = &sessions[&made[0].id];
        assert!(kept.worktree.is_none() && kept.comparison.is_none());
        assert_eq!(kept.workspace, source.workspace);
        assert!(copies.iter().all(|copy| !Path::new(&copy.path).exists()));
        assert!(git(&repo, &["branch", "--list", "agion/*"])
            .await
            .unwrap()
            .trim()
            .is_empty());
    }

    #[tokio::test]
    async fn a_project_without_git_leaves_no_conversation_behind() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = Session::new(None);
        source.workspace = Some(dir.path().to_string_lossy().to_string());
        let state = crate::commands::test_state(dir.path().join("data"), &source);
        std::fs::create_dir_all(&state.paths.sessions_dir).unwrap();
        assert!(prepare(
            &state,
            Some(&source.id),
            "Traduis",
            vec![model("a"), model("b")],
            true
        )
        .await
        .is_err());
        assert_eq!(state.sessions.read().await.len(), 1);
        assert!(
            prepare(&state, Some(&source.id), "Traduis", vec![model("a")], false)
                .await
                .is_err()
        );
        let made = prepare(
            &state,
            Some(&source.id),
            "Traduis",
            vec![model("a"), model("b")],
            false,
        )
        .await
        .unwrap();
        assert!(made
            .iter()
            .all(|session| session.worktree.is_none() && session.workspace == source.workspace));
    }

    #[test]
    fn a_later_message_is_not_part_of_the_answer() {
        let mut session = Session::new(None);
        for (role, text, at) in [
            ("user", "q", 1_000),
            ("assistant", "r", 4_000),
            ("user", "encore", 9_000),
            ("assistant", "s", 12_000),
        ] {
            let mut message = Message::user(text);
            message.role = role.into();
            message.created_at = at;
            session.messages.push(message);
        }
        assert_eq!(outcome(&session, false), ("r".to_string(), 3_000));
        assert_eq!(outcome(&session, true), ("r".to_string(), 3_000));
    }
}
