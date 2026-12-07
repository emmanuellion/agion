//! Files of the workspace: previews, joined files, the history of the agent's changes.

use base64::Engine as _;
use tauri::State;

use crate::local_path::PathInfo;
use crate::state::AppState;
use super::sessions::workspace_of;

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
    let allow_outside = state.config.read().await.agent.allow_outside_workspace;
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    // The same limit as the agent's: the panel reads what the agent could read.
    let resolved = crate::security::PathGuard::new(&workspace, allow_outside).resolve(&path)?;
    tokio::task::spawn_blocking(move || crate::local_path::preview(&resolved.path))
        .await
        .map_err(|e| format!("lecture interrompue : {e}"))?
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
    let root = state.paths.data_dir.join("previews");
    let canonical_root =
        std::fs::canonicalize(&root).map_err(|_| "dossier d'aperçus introuvable".to_string())?;
    let canonical = std::fs::canonicalize(&path).map_err(|_| "aperçu introuvable".to_string())?;
    if !canonical.starts_with(&canonical_root) {
        return Err("aperçu hors du dossier autorisé".into());
    }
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
    pub children: Vec<TreeEntry>,
}

fn build_tree(
    guard: &crate::security::PathGuard,
    path: &std::path::Path,
    depth: u32,
    remaining: &mut usize,
) -> Vec<TreeEntry> {
    if depth == 0 || *remaining == 0 {
        return Vec::new();
    }
    let Ok(read) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in read.flatten() {
        if *remaining == 0 {
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || matches!(
                name.as_str(),
                "node_modules" | "target" | "release" | "vendor" | "dist"
            )
        {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        *remaining -= 1;
        let child_path = entry.path();
        entries.push(TreeEntry {
            name,
            path: guard.pretty(&child_path),
            is_dir: metadata.is_dir(),
            children: if metadata.is_dir() {
                build_tree(guard, &child_path, depth - 1, remaining)
            } else {
                Vec::new()
            },
        });
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    entries
}

#[tauri::command]
pub async fn workspace_tree(
    state: State<'_, AppState>,
    path: Option<String>,
    depth: Option<u32>,
    session_id: Option<String>,
) -> Result<Vec<TreeEntry>, String> {
    let cfg = state.config.read().await.clone();
    let workspace = workspace_of(state.inner(), session_id.as_deref()).await;
    let guard = crate::security::PathGuard::new(&workspace, cfg.agent.allow_outside_workspace);
    let root = match path {
        Some(path) if !path.trim().is_empty() => guard.resolve(&path)?.path,
        _ => workspace,
    };
    if !root.is_dir() {
        return Err("le dossier demandé n'existe pas".into());
    }
    let mut remaining = 500usize;
    Ok(build_tree(
        &guard,
        &root,
        depth.unwrap_or(2).clamp(1, 4),
        &mut remaining,
    ))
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
