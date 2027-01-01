//! The « Stockage » page: what Agion takes on the disk, and the journal of errors.

use std::path::Path;
use std::time::Duration;

use crate::AppHandle;
use tauri::{Emitter, State};

use crate::state::AppState;
use crate::storage::{self, Storage};

#[tauri::command]
pub async fn get_storage(state: State<'_, AppState>) -> Result<Storage, String> {
    measure(state.inner()).await
}

async fn measure(state: &AppState) -> Result<Storage, String> {
    let current = state.config.read().await.model_path.clone();
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || storage::measure(&paths, current.as_deref().map(Path::new)))
        .await
        .map_err(|e| format!("calcul interrompu : {e}"))
}

/// Empties one part of the page, and measures again.
#[tauri::command]
pub async fn empty_storage(state: State<'_, AppState>, part: String) -> Result<Storage, String> {
    empty(state.inner(), &part).await?;
    measure(state.inner()).await
}

async fn empty(state: &AppState, part: &str) -> Result<(), String> {
    let data_dir = state.paths.data_dir.clone();
    let working = state.running.lock().await.clone();
    match part {
        "voice" => crate::voice::remove(&data_dir).await,
        "search" => crate::meaning::remove(&data_dir).await,
        "browser" => crate::tools::browser_session::forget(&data_dir).await,
        "backups" => tokio::task::spawn_blocking(move || crate::backup::clear(&data_dir, &working))
            .await
            .map_err(|e| format!("suppression interrompue : {e}"))?,
        // Never read by a conversation at work: the server has it in memory.
        "kv" => {
            tokio::task::spawn_blocking(move || storage::empty(&crate::kv::dir(&data_dir), false))
                .await
                .map_err(|e| format!("suppression interrompue : {e}"))?
        }
        "pictures" => tokio::task::spawn_blocking(move || {
            storage::empty(&data_dir.join("images"), !working.is_empty())?;
            storage::empty(&data_dir.join("previews"), !working.is_empty())
        })
        .await
        .map_err(|e| format!("suppression interrompue : {e}"))?,
        _ => Err("Cette partie ne se vide pas d'ici.".into()),
    }
}

/// Deletes a local model of Agion's folder. The one of the settings is left
/// out of them, and its server stopped.
#[tauri::command]
pub async fn delete_model(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<Storage, String> {
    let file = storage::own_model(&state.paths.models_dir, &path)?;
    let uses = |model: Option<&str>| {
        model.is_some_and(|model| storage::same_file(Path::new(model), &file))
    };
    let served = {
        let mut server = state.server.lock().await;
        let served = uses(server.status().model.as_deref());
        if served {
            server.stop();
        }
        served.then(|| server.status())
    };
    if let Some(status) = served {
        let _ = app.emit("agion://server", &status);
    }
    let current = uses(state.config.read().await.model_path.as_deref());

    // On Windows the file is held until the stopped server is really gone.
    let mut tries = 0;
    while let Err(error) = tokio::fs::remove_file(&file).await {
        tries += 1;
        if tries > 20 {
            return Err(format!("suppression : {error}"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if current {
        let mut config = state.config.read().await.clone();
        config.model_path = None;
        state.update_config(config).await?;
        // The interface holds its own copy of the settings: it reads them again.
        let _ = app.emit("agion://config", ());
    }
    measure(state.inner()).await
}

/// Uninstalls Agion on a Mac, then quits. A script does it once the app is
/// closed: an app does not remove itself while it runs. Windows has its own
/// uninstaller.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn uninstall(app: AppHandle, everything: bool, english: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let program =
            std::env::current_exe().map_err(|e| format!("application introuvable : {e}"))?;
        let bundle = bundle_of(&program).ok_or(
            "Agion n'est pas installé : il tourne depuis les sources ou son image disque.",
        )?;
        // Given as an argument, not as a file: nothing is left behind.
        let mut script = Command::new("/bin/sh");
        script.args([
            "-c",
            include_str!("../../../scripts/uninstall-macos.sh"),
            "agion",
            "--oui",
        ]);
        script.arg("--app").arg(bundle);
        script.arg("--attendre").arg(std::process::id().to_string());
        script.args(["--fenetre", if english { "en" } else { "fr" }]);
        if everything {
            script.arg("--tout");
        }
        // Its own group: it outlives the app.
        script.process_group(0).current_dir("/");
        script
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        script
            .spawn()
            .map_err(|e| format!("désinstallation impossible : {e}"))?;
        app.exit(0);
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, everything, english);
        Err("Agion se désinstalle depuis les réglages du système.".into())
    }
}

/// The installed .app holding this program. None from the sources, from a disk
/// image, or from the read-only copy macOS opens an app never moved from.
#[cfg(all(feature = "desktop", target_os = "macos"))]
fn bundle_of(program: &Path) -> Option<&Path> {
    let bundle = program.ancestors().nth(3)?;
    let lent = bundle.starts_with("/Volumes")
        || bundle
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation");
    (bundle.extension()? == "app" && !lent).then_some(bundle)
}

/// An error of the window, for the journal: the interface has no file of its own.
#[tauri::command]
pub async fn log_error(text: String) {
    crate::note!("Erreur dans la fenêtre : {text}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Session;

    #[cfg(all(feature = "desktop", target_os = "macos"))]
    #[test]
    fn only_an_installed_app_is_uninstalled() {
        let of = |path: &str| {
            bundle_of(Path::new(path)).map(|found| found.to_string_lossy().to_string())
        };
        assert_eq!(
            of("/Applications/Agion.app/Contents/MacOS/agion").as_deref(),
            Some("/Applications/Agion.app")
        );
        assert_eq!(of("/Users/moi/agion/src-tauri/target/debug/agion"), None);
        assert_eq!(of("/Volumes/Agion/Agion.app/Contents/MacOS/agion"), None);
        assert_eq!(
            of("/private/var/folders/x/AppTranslocation/y/d/Agion.app/Contents/MacOS/agion"),
            None
        );
    }

    #[tokio::test]
    async fn emptying_the_copies_keeps_those_of_a_conversation_at_work() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new(None);
        let state = crate::commands::test_state(dir.path().to_path_buf(), &session);
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "un").unwrap();
        for owner in ["travaille", "finie"] {
            crate::backup::snapshot(dir.path(), owner, &[&file], "écriture de fichier").unwrap();
        }
        state.running.lock().await.insert("travaille".into());
        empty(&state, "backups").await.unwrap();
        let left: Vec<_> = crate::backup::list(dir.path())
            .into_iter()
            .map(|backup| backup.session)
            .collect();
        assert_eq!(left, ["travaille"]);
        assert!(empty(&state, "conversations").await.is_err());
        assert!(empty(&state, "../..").await.is_err());
    }
}
