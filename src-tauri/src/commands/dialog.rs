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
