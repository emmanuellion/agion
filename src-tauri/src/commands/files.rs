//! Files of the workspace: previews, joined files, the history of the agent's changes.

use base64::Engine as _;
use tauri::State;

use super::sessions::workspace_of;
use crate::local_path::PathInfo;
use crate::state::AppState;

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

/// A file of the conversation's folder, read for the side panel.
#[tauri::command]
pub async fn preview_file(
    state: State<'_, AppState>,
    path: String,
    session_id: Option<String>,
) -> Result<crate::local_path::FilePreview, String> {
    let allow_outside = !state.config.read().await.agent.restrict_to_workspace;
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    // The same limit as the agent's: the panel reads what the agent could read.
    let file = match crate::tools::image::kept(&state.paths.data_dir, &path) {
        Some(file) => file,
        None => {
            crate::security::PathGuard::new(&workspace, allow_outside)
                .resolve(&path)?
                .path
        }
    };
    tokio::task::spawn_blocking(move || crate::local_path::preview(&file))
        .await
        .map_err(|e| format!("lecture interrompue : {e}"))?
}

/// Changes when the file does; None once it is gone. Asked often by the side
/// panel, which reads the file again only then.
#[tauri::command]
pub async fn file_stamp(
    state: State<'_, AppState>,
    path: String,
    session_id: Option<String>,
) -> Result<Option<String>, String> {
    let allow_outside = !state.config.read().await.agent.restrict_to_workspace;
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    let file = match crate::tools::image::kept(&state.paths.data_dir, &path) {
        Some(file) => file,
        None => {
            crate::security::PathGuard::new(&workspace, allow_outside)
                .resolve(&path)?
                .path
        }
    };
    let Ok(meta) = std::fs::metadata(&file) else {
        return Ok(None);
    };
    Ok(Some(format!("{:?} {}", meta.modified().ok(), meta.len())))
}

/// Text of a file before the conversation changed it, empty when it created
/// it; None when it did not touch it or when it cannot be compared.
#[tauri::command]
pub async fn file_before(
    state: State<'_, AppState>,
    path: String,
    session_id: String,
) -> Result<Option<String>, String> {
    let allow_outside = !state.config.read().await.agent.restrict_to_workspace;
    let workspace = workspace_of(state.inner(), Some(&session_id)).await;
    let resolved = crate::security::PathGuard::new(&workspace, allow_outside).resolve(&path)?;
    let data_dir = state.paths.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        match crate::backup::before(&data_dir, &session_id, &resolved.path, 0)? {
            crate::backup::Before::Missing => Some(String::new()),
            crate::backup::Before::Saved(saved) => crate::local_path::preview(&saved)
                .ok()
                .filter(|file| matches!(file.kind, "text" | "markdown") && !file.truncated)
                .map(|file| file.content),
        }
    })
    .await
    .map_err(|e| format!("lecture interrompue : {e}"))
}

#[derive(serde::Serialize)]
pub struct GitState {
    pub branch: String,
    /// Files not committed yet; None when they were not counted.
    pub changed: Option<usize>,
}

/// Branch of the conversation's folder, for the composer. None outside a repository.
#[tauri::command]
pub async fn git_state(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Option<GitState>, String> {
    // `git status` can run filters named in the repository's own settings, which
    // a sandboxed agent can write: they would then run out of its sandbox.
    let count = !state.config.read().await.agent.sandbox_enabled;
    let workspace = workspace_of(state.inner(), Some(&session_id)).await;
    Ok(read_git(&workspace, count).await)
}

async fn read_git(folder: &std::path::Path, count: bool) -> Option<GitState> {
    let branch = git(folder, &["branch", "--show-current"]).await?;
    let changed = if count {
        git(folder, &["status", "--porcelain"]).await
    } else {
        None
    };
    Some(GitState {
        branch: match branch.trim() {
            "" => "HEAD".into(),
            name => name.into(),
        },
        changed: changed.map(|files| files.lines().count()),
    })
}

/// What a read-only git command prints, None when it fails.
async fn git(folder: &std::path::Path, args: &[&str]) -> Option<String> {
    let args = [&["-c", "core.fsmonitor=false"], args].concat();
    program("git", folder, &args, None, 10).await.ok()
}

/// What a program (git, gh) prints. It never asks anything: there is no one to answer.
pub(super) async fn program(
    name: &str,
    folder: &std::path::Path,
    args: &[&str],
    input: Option<&str>,
    seconds: u64,
) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    let mut command = tokio::process::Command::new(name);
    command
        .args(args)
        .current_dir(folder)
        // Never in the way of a commit the agent makes meanwhile.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(if input.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    let run = async {
        let mut child = command.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("{name} est introuvable sur cet ordinateur"),
            _ => format!("{name} n'a pas pu démarrer : {e}"),
        })?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            // A program that ended early says why in its own output.
            let _ = stdin.write_all(text.as_bytes()).await;
        }
        child
            .wait_with_output()
            .await
            .map_err(|e| format!("{name} : {e}"))
    };
    let output = tokio::time::timeout(std::time::Duration::from_secs(seconds), run)
        .await
        .map_err(|_| format!("{name} n'a pas répondu en {seconds} s"))??;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let said = said.trim().trim_start_matches("fatal: ");
    Err(if said.is_empty() {
        format!("{name} a échoué")
    } else {
        crate::tools::truncate_chars(said, 600).0
    })
}

/// Files of the conversation's folder for the `@` menu of the message box.
#[tauri::command]
pub async fn find_files(
    state: State<'_, AppState>,
    session_id: String,
    query: String,
) -> Result<Vec<String>, String> {
    let workspace = workspace_of(state.inner(), Some(&session_id)).await;
    tokio::task::spawn_blocking(move || crate::mentions::search(&workspace, &query))
        .await
        .map_err(|e| format!("recherche interrompue : {e}"))
}

#[derive(serde::Serialize)]
pub struct ChangedFile {
    pub path: String,
    pub at: i64,
}

/// Files the agent changed in a conversation, the last one first, named as in
/// the tree.
#[tauri::command]
pub async fn changed_files(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<ChangedFile>, String> {
    let workspace = workspace_of(state.inner(), Some(&session_id)).await;
    let data_dir = state.paths.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let guard = crate::security::PathGuard::new(&workspace, true);
        let mut seen = std::collections::HashSet::new();
        crate::backup::changed_since(&data_dir, &session_id, 0)
            .into_iter()
            .filter(|(_, path)| seen.insert(path.clone()) && path.is_file())
            .map(|(at, path)| ChangedFile {
                path: guard.pretty(&path),
                at,
            })
            .collect()
    })
    .await
    .map_err(|e| format!("lecture interrompue : {e}"))
}

/// Address of a page to show live: a file of this computer, or a
/// site the agent runs on this computer.
#[tauri::command]
pub async fn live_page(
    state: State<'_, AppState>,
    page: String,
    session_id: Option<String>,
) -> Result<String, String> {
    if !page.starts_with("http") {
        let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
        let allow_outside = !state.config.read().await.agent.restrict_to_workspace;
        return crate::live_page::address(&workspace, &page, allow_outside).await;
    }
    let url = url::Url::parse(&page).map_err(|_| "adresse invalide".to_string())?;
    // Only a server of the agent: a conversation can quote any address.
    let port = crate::tools::web::agent_server_port(&url);
    match port.and_then(|port| crate::tools::shell::jobs::local_ports().get(&port).copied()) {
        Some(false) => Ok(url.to_string()),
        Some(true) => Err("Ce site tourne dans le bac à sable, qui l'isole du réseau : Agion ne peut pas l'afficher. Le réglage est dans Réglages, Dossiers et autorisations, Isolation.".into()),
        None => Err("Ce site ne tourne plus, ou n'a pas été lancé par Agion. Demande à l'agent de le relancer.".into()),
    }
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
    let canonical =
        crate::tools::image::kept(&state.paths.data_dir, &path).ok_or("aperçu introuvable")?;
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
        "bmp" => "image/bmp",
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
}

/// Rows a folder of the tree shows at most.
// shortcut: the rest of a larger folder is left out; read it by pages if one is needed.
const TREE_ROWS: usize = 2000;

/// One folder of the workspace, the root without `path`: the tree reads each
/// folder when it opens.
#[tauri::command]
pub async fn workspace_tree(
    state: State<'_, AppState>,
    path: Option<String>,
    session_id: Option<String>,
) -> Result<Vec<TreeEntry>, String> {
    let allow_outside = !state.config.read().await.agent.restrict_to_workspace;
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    tokio::task::spawn_blocking(move || {
        let guard = crate::security::PathGuard::new(&workspace, allow_outside);
        let root = guard
            .resolve(&path.unwrap_or_else(|| workspace.to_string_lossy().to_string()))?
            .path;
        let read = std::fs::read_dir(&root).map_err(|e| format!("dossier illisible : {e}"))?;
        let mut entries: Vec<TreeEntry> = read
            .flatten()
            .filter(|entry| entry.file_name() != ".git")
            .take(TREE_ROWS)
            .map(|entry| TreeEntry {
                name: entry.file_name().to_string_lossy().to_string(),
                path: guard.pretty(&entry.path()),
                is_dir: entry.file_type().is_ok_and(|kind| kind.is_dir()),
            })
            .collect();
        entries.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase()));
        Ok(entries)
    })
    .await
    .map_err(|e| format!("lecture interrompue : {e}"))?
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_folder_says_its_branch_and_what_is_not_committed() {
        let dir = tempfile::tempdir().unwrap();
        // The temporary folder can itself be in a repository on some computers.
        git(dir.path(), &["init", "--quiet", "--initial-branch=essai"])
            .await
            .unwrap();
        std::fs::write(dir.path().join("a.txt"), "a").unwrap();
        let state = read_git(dir.path(), true).await.unwrap();
        assert_eq!((state.branch.as_str(), state.changed), ("essai", Some(1)));
        assert_eq!(read_git(dir.path(), false).await.unwrap().changed, None);
        assert!(read_git(&dir.path().join("absent"), true).await.is_none());
    }
}
