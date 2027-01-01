//! A git copy of the project for one conversation: several can then change the
//! same project without stepping on each other.

use std::path::Path;

use tauri::State;

use super::files::program;
use super::sessions::{edit_session, workspace_of};
use crate::sessions::{Session, Worktree};
use crate::state::AppState;

pub(super) async fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    // The hooks of the repository are not run by a click in Agion.
    let mut all = vec![
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.longpaths=true",
    ];
    all.extend(args);
    program("git", folder, &all, None, 180).await
}

/// Gives a conversation its own copy of the project, on a new branch.
#[tauri::command]
pub async fn start_worktree(state: State<'_, AppState>, id: String) -> Result<Session, String> {
    start(state.inner(), &id, false).await
}

/// `throwaway`: a copy the user does not commit in, which the sandbox allows.
pub(super) async fn start(state: &AppState, id: &str, throwaway: bool) -> Result<Session, String> {
    if state.running.lock().await.contains(id) {
        return Err("Cette conversation travaille : attends la fin.".into());
    }
    if !throwaway && state.config.read().await.agent.sandbox_enabled {
        return Err("Une copie git ne marche pas avec le sandbox : l'agent ne pourrait pas y faire de commit.".into());
    }
    let own = state
        .sessions
        .read()
        .await
        .get(id)
        .cloned()
        .ok_or("session introuvable")?;
    if own.worktree.is_some() {
        return Err("Cette conversation a déjà sa copie.".into());
    }
    let folder = workspace_of(state, Some(id)).await;
    let root = git(&folder, &["rev-parse", "--show-toplevel"])
        .await
        .map_err(|_| "Ce dossier n'est pas un dépôt git.")?;
    let root = Path::new(root.trim()).to_path_buf();
    git(&root, &["rev-parse", "--verify", "HEAD"])
        .await
        .map_err(|_| "Ce dépôt n'a encore aucun commit.")?;
    // The conversation may work in a subfolder of the repository.
    let inside = git(&folder, &["rev-parse", "--show-prefix"]).await?;

    let short: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(8)
        .collect();
    let branch = format!("agion/{short}");
    let name = root
        .file_name()
        .map_or("projet".into(), |name| name.to_string_lossy().to_string());
    let path = state
        .paths
        .data_dir
        .join("worktrees")
        .join(&short)
        .join(name);
    let shown = path.to_string_lossy().to_string();
    git(&root, &["worktree", "add", "-b", &branch, &shown, "HEAD"]).await?;

    let work = path.join(inside.trim());
    // A folder git does not follow is not in the copy.
    let work = if work.is_dir() { work } else { path };
    let worktree = Worktree {
        repo: root.to_string_lossy().to_string(),
        path: shown.clone(),
        branch: branch.clone(),
        origin: own.workspace.clone(),
    };
    let done = edit_session(state, id, |session| {
        session.workspace = Some(work.to_string_lossy().to_string());
        session.worktree = Some(worktree);
        Ok(())
    })
    .await;
    if done.is_err() {
        let _ = git(&root, &["worktree", "remove", &shown]).await;
        let _ = git(&root, &["branch", "-D", &branch]).await;
    }
    done
}

/// Goes back to the folder of the project. The branch stays, with its commits.
#[tauri::command]
pub async fn leave_worktree(state: State<'_, AppState>, id: String) -> Result<Session, String> {
    if state.running.lock().await.contains(&id) {
        return Err("Cette conversation travaille : attends la fin.".into());
    }
    leave(state.inner(), &id).await
}

pub(super) async fn leave(state: &AppState, id: &str) -> Result<Session, String> {
    let own = state
        .sessions
        .read()
        .await
        .get(id)
        .cloned()
        .ok_or("session introuvable")?;
    let Some(worktree) = own.worktree else {
        return Err("Cette conversation n'a pas de copie.".into());
    };
    // Windows does not remove the folder a terminal is in.
    crate::terminal::close(id);
    if Path::new(&worktree.path).exists() {
        let repo = Path::new(&worktree.repo);
        if repo.exists() {
            let left = git(Path::new(&worktree.path), &["status", "--porcelain"]).await?;
            if !left.trim().is_empty() {
                return Err(format!(
                    "La copie git de cette conversation a {} fichier(s) sans commit. Fais un commit sur « {} », ou annule ces changements, puis recommence.",
                    left.lines().count(),
                    worktree.branch
                ));
            }
            git(repo, &["worktree", "remove", &worktree.path]).await?;
        }
    }
    if let Some(parent) = Path::new(&worktree.path).parent() {
        // Only when empty.
        let _ = std::fs::remove_dir(parent);
    }
    edit_session(state, id, |session| {
        session.workspace = worktree.origin;
        session.worktree = None;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_copy_never_loses_what_was_not_committed() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("projet");
        std::fs::create_dir_all(repo.join("app")).unwrap();
        std::fs::write(repo.join("app/a.txt"), "un").unwrap();
        for args in [
            &["init", "-q"][..],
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
        let mut session = Session::new(None);
        let origin = Some(repo.join("app").to_string_lossy().to_string());
        session.workspace = origin.clone();
        let state = crate::commands::test_state(dir.path().join("data"), &session);
        state.config.write().await.agent.sandbox_enabled = false;

        let copy = start(&state, &session.id, false).await.unwrap();
        let work = copy.workspace.clone().unwrap();
        let tree = copy.worktree.clone().unwrap();
        assert!(
            Path::new(&work).ends_with("projet/app") && Path::new(&work).join("a.txt").is_file()
        );
        assert_eq!(
            copy.summary().workspace,
            origin,
            "the list shows the project, not its copy"
        );
        assert!(start(&state, &session.id, false).await.is_err());

        std::fs::write(Path::new(&work).join("b.txt"), "deux").unwrap();
        let refused = leave(&state, &session.id).await.unwrap_err();
        assert!(refused.contains("1 fichier"), "{refused}");
        assert!(Path::new(&work).join("b.txt").is_file());

        std::fs::remove_file(Path::new(&work).join("b.txt")).unwrap();
        let back = leave(&state, &session.id).await.unwrap();
        assert_eq!((back.workspace, back.worktree.is_none()), (origin, true));
        assert!(!Path::new(&tree.path).exists());
        assert!(
            git(&repo, &["rev-parse", "--verify", &tree.branch])
                .await
                .is_ok(),
            "the branch stays"
        );
    }
}
