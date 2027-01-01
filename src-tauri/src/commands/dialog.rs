//! The native file and folder pickers.
//!
//! The dialog plugin opens them from the main thread through a channel; here
//! they run on their own thread, and a dialog that cannot open comes back as
//! an error the interface can show, instead of a click that answers nothing.

use std::path::PathBuf;

/// Runs the picker on its own thread and waits for its answer.
async fn on_its_thread<T: Send + 'static>(
    pick: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(pick());
    });
    rx.await
        .map_err(|error| format!("le sélecteur de fichiers s'est arrêté : {error}"))
}

/// Opens the folder picker and returns the chosen folder, or None when the
/// user closed it. The dialog is not attached to the window: a parent the
/// system refuses would make it fail without a word.
#[tauri::command]
pub async fn pick_folder() -> Result<Option<String>, String> {
    let picked = on_its_thread(|| rfd::FileDialog::new().pick_folder()).await?;
    Ok(picked.map(|path| path.to_string_lossy().to_string()))
}

/// Copies a file of a conversation where the user says. Gives the path of the
/// copy, or None when the user closed the dialog.
#[tauri::command]
pub async fn save_copy(
    state: tauri::State<'_, crate::state::AppState>,
    path: String,
    session_id: Option<String>,
) -> Result<Option<String>, String> {
    let from = super::files::readable(state.inner(), &path, session_id.as_deref()).await?;
    let name = from
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    on_its_thread(move || {
        let Some(to) = rfd::FileDialog::new().set_file_name(name).save_file() else {
            return Ok(None);
        };
        copy_to(&from, &to)?;
        Ok(Some(to.to_string_lossy().to_string()))
    })
    .await?
}

fn copy_to(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    // Copied onto itself, a file is emptied.
    if let (Ok(from), Ok(to)) = (from.canonicalize(), to.canonicalize()) {
        if from == to {
            return Ok(());
        }
    }
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|error| format!("enregistrement impossible : {error}"))
}

/// Opens the file picker. `extensions` narrows it to a few kinds of files
/// (empty: all of them), `multiple` lets the user pick several at once.
#[tauri::command]
pub async fn pick_file(
    extensions: Option<Vec<String>>,
    multiple: Option<bool>,
) -> Result<Vec<String>, String> {
    let picked = on_its_thread(move || {
        let mut dialog = rfd::FileDialog::new();
        if let Some(extensions) = extensions.as_deref().filter(|list| !list.is_empty()) {
            let names: Vec<&str> = extensions.iter().map(String::as_str).collect();
            dialog = dialog.add_filter("Fichiers", &names);
        }
        let picked: Vec<PathBuf> = if multiple.unwrap_or(false) {
            dialog.pick_files().unwrap_or_default()
        } else {
            dialog.pick_file().into_iter().collect()
        };
        picked
    })
    .await?;
    Ok(picked
        .into_iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::copy_to;

    #[test]
    fn a_copy_replaces_a_file_but_never_empties_its_own() {
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("a.png"), root.path().join("b.png"));
        std::fs::write(&from, b"image").unwrap();
        std::fs::write(&to, b"une autre").unwrap();
        copy_to(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"image");
        copy_to(&from, &from).unwrap();
        assert_eq!(std::fs::read(&from).unwrap(), b"image");
        assert!(copy_to(&from, &root.path().join("absent/c.png")).is_err());
    }
}
