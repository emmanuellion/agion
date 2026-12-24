use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Labels of the operations that save the whole workspace.
pub const SHELL: &str = "exécution shell";
pub const PYTHON: &str = "exécution Python";

const MAX_BACKUP_BYTES: u64 = 50 * 1024 * 1024;
const MAX_BACKUPS_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    original: PathBuf,
    backup: Option<PathBuf>,
    existed: bool,
    is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    id: String,
    label: String,
    created_at: i64,
    #[serde(default)]
    restored: bool,
    /// Conversation it was made for. Empty in the older ones.
    #[serde(default)]
    session: String,
    entries: Vec<Entry>,
}

/// The time in milliseconds, never twice the same in this process: undo sorts
/// on it, and two snapshots of the same millisecond would come back in the
/// order of the folder listing, not the order they were taken in.
fn next_stamp() -> i64 {
    static LAST: std::sync::Mutex<i64> = std::sync::Mutex::new(0);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *last = crate::sessions::now_ms().max(*last + 1);
    *last
}

fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

/// Size of `path`, counted only until it passes `limit`: past it the caller
/// only needs to know it is too large (a workspace may hold node_modules).
fn dir_size(path: &Path, limit: u64) -> u64 {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata.is_file() {
        return metadata.len();
    }
    if !metadata.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    if let Ok(read) = std::fs::read_dir(path) {
        for entry in read.flatten() {
            total = total.saturating_add(dir_size(&entry.path(), limit.saturating_sub(total)));
            if total > limit {
                break;
            }
        }
    }
    total
}

fn copy_dir(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let target = destination.join(entry.file_name());
        let metadata = std::fs::symlink_metadata(&source_path)?;
        if metadata.is_dir() {
            copy_dir(&source_path, &target)?;
        } else if metadata.is_file() {
            std::fs::copy(&source_path, &target)?;
        }
    }
    Ok(())
}

/// Deletes backups until the folder fits in `limit` bytes: already restored
/// ones first, then the oldest. The newest is the one an undo needs.
fn prune(data_dir: &Path, limit: u64) {
    let Ok(read) = std::fs::read_dir(backups_dir(data_dir)) else {
        return;
    };
    // Without its manifest yet, a recent one is being written by another agent.
    let in_progress = |path: &Path| {
        let age = std::fs::metadata(path).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
        !path.join("manifest.json").exists() && age.map_or(true, |age| age.as_secs() < 600)
    };
    let mut backups: Vec<(bool, i64, u64, PathBuf)> = read
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && !in_progress(path))
        .map(|path| {
            let manifest = read_manifest(&path);
            let restored = manifest.as_ref().map_or(true, |manifest| manifest.restored);
            let created_at = manifest.map_or(0, |manifest| manifest.created_at);
            (!restored, created_at, dir_size(&path, u64::MAX), path)
        })
        .collect();
    backups.sort_by_key(|(pending, created_at, _, _)| (*pending, *created_at));
    let mut total: u64 = backups.iter().map(|(_, _, size, _)| size).sum();
    for (_, _, size, path) in backups {
        if total <= limit {
            break;
        }
        if std::fs::remove_dir_all(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).ok()?).ok()
}

/// Records the state of `paths` before one operation, so a single undo puts
/// them all back. Paths too large or impossible to copy are recorded without
/// content: undo then reports the operation as not undoable instead of
/// skipping it and reverting an older one.
pub fn snapshot(data_dir: &Path, session: &str, paths: &[&Path], label: &str) -> std::io::Result<()> {
    let too_large = paths.iter().fold(0u64, |total, path| {
        total.saturating_add(dir_size(path, MAX_BACKUP_BYTES.saturating_sub(total)))
    }) > MAX_BACKUP_BYTES;
    let id = uuid::Uuid::new_v4().to_string();
    let root = backups_dir(data_dir).join(&id);
    std::fs::create_dir_all(&root)?;

    let mut entries = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let metadata = std::fs::symlink_metadata(path).ok();
        let target = root.join(format!("data-{index}"));
        let backup = match &metadata {
            Some(metadata) if !too_large && metadata.is_dir() => {
                copy_dir(path, &target).ok().map(|_| target)
            }
            Some(metadata) if !too_large && metadata.is_file() => {
                std::fs::copy(path, &target).ok().map(|_| target)
            }
            _ => None,
        };
        entries.push(Entry {
            original: path.to_path_buf(),
            backup,
            existed: metadata.is_some(),
            is_dir: metadata.as_ref().is_some_and(|metadata| metadata.is_dir()),
        });
    }

    let manifest = Manifest {
        id,
        label: label.to_string(),
        created_at: next_stamp(),
        restored: false,
        session: session.to_string(),
        entries,
    };
    std::fs::write(
        root.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?,
    )?;
    prune(data_dir, MAX_BACKUPS_BYTES);
    Ok(())
}

/// Undo the most recent operation not undone yet.
pub fn undo_last(data_dir: &Path) -> Result<String, String> {
    let root = backups_dir(data_dir);
    let mut manifests: Vec<Manifest> = std::fs::read_dir(&root)
        .map_err(|_| "aucune sauvegarde disponible".to_string())?
        .flatten()
        .filter_map(|entry| read_manifest(&entry.path()))
        .filter(|manifest| !manifest.restored)
        .collect();
    manifests.sort_by_key(|manifest| manifest.created_at);
    let Some(mut manifest) = manifests.pop() else {
        return Err("aucune modification à annuler".into());
    };
    restore(&root, &mut manifest)
}

/// Undo one operation of the history, whatever came after it.
pub fn undo(data_dir: &Path, id: &str) -> Result<String, String> {
    // The id names a folder: nothing but the ids this module creates.
    if uuid::Uuid::parse_str(id).is_err() {
        return Err("modification introuvable".into());
    }
    let root = backups_dir(data_dir);
    let mut manifest =
        read_manifest(&root.join(id)).ok_or_else(|| "modification introuvable".to_string())?;
    if manifest.restored {
        return Err("cette modification est déjà annulée".into());
    }
    restore(&root, &mut manifest)
}

/// One operation of the history, as the interface lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackupInfo {
    pub id: String,
    pub label: String,
    pub created_at: i64,
    /// Already undone.
    pub restored: bool,
    pub session: String,
    /// A command: the whole workspace was saved, not only what it changed.
    pub command: bool,
    /// False when its files were too large to save: nothing to go back to.
    pub undoable: bool,
    pub paths: Vec<String>,
    /// Later operations, not undone, on the same files: undoing this one
    /// writes over what they did.
    pub later: Vec<String>,
}

/// Every operation still on disk, the most recent first.
pub fn list(data_dir: &Path) -> Vec<BackupInfo> {
    let Ok(read) = std::fs::read_dir(backups_dir(data_dir)) else {
        return Vec::new();
    };
    let mut manifests: Vec<Manifest> = read
        .flatten()
        .filter_map(|entry| read_manifest(&entry.path()))
        .collect();
    manifests.sort_by_key(|manifest| std::cmp::Reverse(manifest.created_at));
    let touches = |a: &Manifest, b: &Manifest| {
        a.entries.iter().any(|x| {
            b.entries
                .iter()
                .any(|y| x.original.starts_with(&y.original) || y.original.starts_with(&x.original))
        })
    };
    manifests
        .iter()
        .map(|manifest| BackupInfo {
            id: manifest.id.clone(),
            label: manifest.label.clone(),
            created_at: manifest.created_at,
            restored: manifest.restored,
            session: manifest.session.clone(),
            command: matches!(manifest.label.as_str(), SHELL | PYTHON),
            undoable: !manifest
                .entries
                .iter()
                .any(|entry| entry.existed && entry.backup.is_none()),
            paths: manifest
                .entries
                .iter()
                .map(|entry| entry.original.to_string_lossy().to_string())
                .collect(),
            later: manifests
                .iter()
                .filter(|other| {
                    !other.restored
                        && !manifest.restored
                        && other.created_at > manifest.created_at
                        && touches(manifest, other)
                })
                .map(|other| other.label.clone())
                .collect(),
        })
        .collect()
}

/// Files changed for a conversation since `since`, the last changed first.
/// The commands are left out: what they changed is not known.
pub fn changed_since(data_dir: &Path, session: &str, since: i64) -> Vec<(i64, PathBuf)> {
    let Ok(read) = std::fs::read_dir(backups_dir(data_dir)) else { return Vec::new() };
    let mut manifests: Vec<Manifest> = read
        .flatten()
        .filter_map(|entry| read_manifest(&entry.path()))
        .filter(|manifest| manifest.session == session && manifest.created_at >= since && !manifest.restored)
        .filter(|manifest| !matches!(manifest.label.as_str(), SHELL | PYTHON))
        .collect();
    manifests.sort_by_key(|manifest| std::cmp::Reverse(manifest.created_at));
    manifests
        .into_iter()
        .flat_map(|manifest| manifest.entries.into_iter().map(move |entry| (manifest.created_at, entry.original)))
        .collect()
}

/// How `path` was before a conversation first touched it.
#[derive(Debug, PartialEq)]
pub enum Before {
    Missing,
    /// Where its content was saved.
    Saved(PathBuf),
}

/// The oldest state of `path` saved for a conversation since `since`, None when it kept
/// none. A command saved the whole folder: the file is looked for inside.
pub fn before(data_dir: &Path, session: &str, path: &Path, since: i64) -> Option<Before> {
    let mut manifests: Vec<Manifest> = std::fs::read_dir(backups_dir(data_dir))
        .ok()?
        .flatten()
        .filter_map(|entry| read_manifest(&entry.path()))
        .filter(|manifest| manifest.session == session && manifest.created_at >= since)
        .collect();
    manifests.sort_by_key(|manifest| manifest.created_at);
    manifests.iter().flat_map(|manifest| &manifest.entries).find_map(|entry| {
        let inside = path.strip_prefix(&entry.original).ok()?;
        if !entry.existed {
            return Some(Before::Missing);
        }
        let saved = entry.backup.as_ref()?;
        // Joining an empty path would add a separator, which no file accepts.
        let saved = if inside.as_os_str().is_empty() { saved.clone() } else { saved.join(inside) };
        Some(if saved.is_file() { Before::Saved(saved) } else { Before::Missing })
    })
}

/// Puts back what `manifest` saved, then marks it as undone.
fn restore(root: &Path, manifest: &mut Manifest) -> Result<String, String> {
    let mark_restored = |manifest: &mut Manifest| -> Result<(), String> {
        manifest.restored = true;
        std::fs::write(
            root.join(&manifest.id).join("manifest.json"),
            serde_json::to_vec_pretty(&*manifest).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("marquage de la sauvegarde impossible : {e}"))
    };

    if manifest
        .entries
        .iter()
        .any(|entry| entry.existed && entry.backup.is_none())
    {
        // Consumed either way: a failed undo must not block the earlier ones.
        // (A restore that fails below stays pending: its backup is kept for a retry.)
        mark_restored(manifest)?;
        return Err(format!(
            "« {} » n'a pas pu être sauvegardé (trop de données ou fichier illisible) : cette modification ne peut pas être annulée. Le prochain essai annulera la précédente.",
            manifest.label
        ));
    }

    for entry in manifest.entries.iter().rev() {
        // A file now stands where a folder was, or the reverse: copying over
        // it would fail, so it goes first.
        if let Ok(metadata) = std::fs::symlink_metadata(&entry.original) {
            if entry.backup.is_some() && metadata.is_dir() != entry.is_dir {
                let removal = if metadata.is_dir() {
                    std::fs::remove_dir_all(&entry.original)
                } else {
                    std::fs::remove_file(&entry.original)
                };
                removal.map_err(|e| format!("remplacement de « {} » impossible : {e}", entry.original.display()))?;
            }
        }
        match (&entry.backup, entry.original.exists()) {
            // Created by the operation: remove it (an entry that existed
            // without a backup returned above).
            (None, true) => {
                let removal = if std::fs::symlink_metadata(&entry.original)
                    .is_ok_and(|metadata| metadata.is_dir())
                {
                    std::fs::remove_dir_all(&entry.original)
                } else {
                    std::fs::remove_file(&entry.original)
                };
                removal.map_err(|e| format!("suppression de la création impossible : {e}"))?;
            }
            (None, _) => {}
            // A folder is restored over what is there now: files added since
            // the snapshot are kept, never deleted.
            (Some(backup), _) if entry.is_dir => copy_dir(backup, &entry.original)
                .map_err(|e| format!("restauration du dossier impossible : {e}"))?,
            (Some(backup), _) => {
                if let Some(parent) = entry.original.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("recréation du dossier impossible : {e}"))?;
                }
                std::fs::copy(backup, &entry.original)
                    .map_err(|e| format!("restauration du fichier impossible : {e}"))?;
            }
        }
    }
    mark_restored(manifest)?;
    Ok(format!(
        "Dernière modification annulée : {}",
        manifest.label
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_compared_with_its_state_before_the_conversation() {
        let data = tempfile::tempdir().unwrap();
        let ws = tempfile::tempdir().unwrap();
        let (a, b) = (ws.path().join("a.txt"), ws.path().join("b.txt"));
        std::fs::write(&a, "un").unwrap();
        // Another conversation came first: its state is not the one to compare with.
        super::snapshot(data.path(), "autre", &[&a], "écriture de fichier").unwrap();
        std::fs::write(&a, "deux").unwrap();
        super::snapshot(data.path(), "s", &[ws.path()], SHELL).unwrap();
        std::fs::write(&a, "trois").unwrap();
        super::snapshot(data.path(), "s", &[&a], "écriture de fichier").unwrap();
        super::snapshot(data.path(), "s", &[&b], "écriture de fichier").unwrap();

        let Some(Before::Saved(saved)) = before(data.path(), "s", &a, 0) else { panic!("a.txt") };
        assert_eq!(std::fs::read_to_string(saved).unwrap(), "deux");
        assert_eq!(before(data.path(), "s", &b, 0), Some(Before::Missing));
        assert_eq!(before(data.path(), "rien", &a, 0), None);
        let changed: Vec<_> = changed_since(data.path(), "s", 0).into_iter().map(|(_, path)| path).collect();
        assert_eq!(changed, [b, a]);
    }

    fn snapshot(data_dir: &Path, paths: &[&Path], label: &str) -> std::io::Result<()> {
        super::snapshot(data_dir, "conversation", paths, label)
    }

    #[test]
    fn restores_a_modified_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let file = dir.path().join("notes.txt");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(&file, "avant").unwrap();
        snapshot(&data, &[&file], "modifier notes").unwrap();
        std::fs::write(&file, "après").unwrap();
        undo_last(&data).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "avant");
    }

    #[test]
    fn an_operation_knows_its_conversation_and_whether_it_is_a_command() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        snapshot(&data, &[&dir.path().join("a.txt")], "écriture de fichier").unwrap();
        snapshot(&data, &[&dir.path().join("work")], SHELL).unwrap();
        let listed: Vec<_> = list(&data).into_iter().map(|entry| (entry.session, entry.command)).collect();
        assert_eq!(listed, [("conversation".to_string(), true), ("conversation".to_string(), false)]);
    }

    #[test]
    fn removes_a_created_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let file = dir.path().join("new.txt");
        std::fs::create_dir_all(&data).unwrap();
        snapshot(&data, &[&file], "créer new").unwrap();
        std::fs::write(&file, "nouveau").unwrap();
        undo_last(&data).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn restores_a_deleted_directory() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let folder = dir.path().join("projet");
        std::fs::create_dir_all(folder.join("sous")).unwrap();
        std::fs::write(folder.join("sous/file.txt"), "donnée").unwrap();
        snapshot(&data, &[&folder], "supprimer projet").unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        undo_last(&data).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("sous/file.txt")).unwrap(),
            "donnée"
        );
    }

    #[test]
    fn restoring_a_folder_keeps_files_added_since() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let workspace = dir.path().join("espace");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("a.txt"), "avant").unwrap();
        snapshot(&data, &[&workspace], "exécution Python").unwrap();
        std::fs::write(workspace.join("a.txt"), "après").unwrap();
        std::fs::write(workspace.join("mien.txt"), "à garder").unwrap();
        undo_last(&data).unwrap();
        assert_eq!(
            std::fs::read_to_string(workspace.join("a.txt")).unwrap(),
            "avant"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join("mien.txt")).unwrap(),
            "à garder"
        );
    }

    #[test]
    fn the_history_lists_every_operation_and_undoes_the_chosen_one() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let notes = dir.path().join("notes.txt");
        let other = dir.path().join("autre.txt");
        std::fs::write(&notes, "v0").unwrap();
        std::fs::write(&other, "a0").unwrap();
        snapshot(&data, &[&notes], "premier").unwrap();
        std::fs::write(&notes, "v1").unwrap();
        snapshot(&data, &[&other], "ailleurs").unwrap();
        std::fs::write(&other, "a1").unwrap();
        snapshot(&data, &[&notes], "second").unwrap();
        std::fs::write(&notes, "v2").unwrap();

        let history = list(&data);
        let labels: Vec<&str> = history.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["second", "ailleurs", "premier"]);
        assert!(history.iter().all(|item| item.undoable && !item.restored));
        // "second" came later on the same file: undoing "premier" writes over it.
        assert_eq!(history[2].later, ["second"]);
        assert!(history[1].later.is_empty() && history[0].later.is_empty());
        assert!(history[2].paths[0].ends_with("notes.txt"));

        // The middle one, alone: the other file goes back, notes are left as they are.
        let message = undo(&data, &history[1].id).unwrap();
        assert!(message.ends_with("ailleurs"), "{message}");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "a0");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "v2");
        assert!(list(&data)[1].restored);
        assert!(undo(&data, &history[1].id).unwrap_err().contains("déjà annulée"));

        // The oldest, over the later one.
        undo(&data, &history[2].id).unwrap();
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "v0");
        assert!(undo(&data, "../ailleurs").is_err());
        assert!(undo(&data, &uuid::Uuid::new_v4().to_string()).is_err());
    }

    #[test]
    fn snapshots_in_the_same_millisecond_are_undone_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, "v0").unwrap();
        // Far more snapshots than a millisecond can keep apart.
        for step in 1..=30 {
            snapshot(&data, &[&file], &format!("étape {step}")).unwrap();
            std::fs::write(&file, format!("v{step}")).unwrap();
        }
        for step in (1..=30).rev() {
            let message = undo_last(&data).unwrap();
            assert!(message.ends_with(&format!(" : étape {step}")), "{message}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("v{}", step - 1));
        }
    }

    #[test]
    fn an_operation_too_large_to_save_is_reported_then_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let small = dir.path().join("petit.txt");
        let large = dir.path().join("gros.bin");
        std::fs::write(&small, "avant").unwrap();
        snapshot(&data, &[&small], "modifier petit").unwrap();
        std::fs::write(&small, "après").unwrap();
        let file = std::fs::File::create(&large).unwrap();
        file.set_len(MAX_BACKUP_BYTES + 1).unwrap();
        snapshot(&data, &[&large], "écrire gros").unwrap();

        let error = undo_last(&data).unwrap_err();
        assert!(error.contains("écrire gros"), "{error}");
        assert_eq!(std::fs::read_to_string(&small).unwrap(), "après");
        undo_last(&data).unwrap();
        assert_eq!(std::fs::read_to_string(&small).unwrap(), "avant");
    }

    /// Un fichier verrouillé ne se copie pas : l'opération reste enregistrée,
    /// sinon l'annulation suivante défait la précédente.
    #[cfg(windows)]
    #[test]
    fn a_file_that_cannot_be_copied_is_reported_then_skipped() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let small = dir.path().join("petit.txt");
        let locked = dir.path().join("verrou.txt");
        std::fs::write(&small, "avant").unwrap();
        snapshot(&data, &[&small], "modifier petit").unwrap();
        std::fs::write(&small, "après").unwrap();
        std::fs::write(&locked, "x").unwrap();
        let _lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&locked).unwrap();
        snapshot(&data, &[&locked], "écrire verrou").unwrap();

        let error = undo_last(&data).unwrap_err();
        assert!(error.contains("écrire verrou"), "{error}");
        assert_eq!(std::fs::read_to_string(&small).unwrap(), "après");
    }

    #[test]
    fn size_stops_counting_past_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c", "d"] {
            std::fs::write(dir.path().join(name), [0u8; 10]).unwrap();
        }
        assert_eq!(dir_size(dir.path(), u64::MAX), 40);
        let partial = dir_size(dir.path(), 15);
        assert!(partial > 15 && partial < 40, "{partial}");
    }

    #[test]
    fn a_move_is_undone_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let source = dir.path().join("a.txt");
        let destination = dir.path().join("b.txt");
        std::fs::write(&source, "contenu").unwrap();
        snapshot(&data, &[&source, &destination], "déplacement").unwrap();
        std::fs::rename(&source, &destination).unwrap();
        undo_last(&data).unwrap();
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "contenu");
        assert!(!destination.exists());
    }

    #[test]
    fn undo_restores_a_folder_replaced_by_a_file_and_the_reverse() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let folder = dir.path().join("d");
        let file = dir.path().join("a.txt");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("x.txt"), "dedans").unwrap();
        std::fs::write(&file, "texte").unwrap();
        snapshot(&data, &[&folder, &file], "remplacement").unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::write(&folder, "fichier").unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        undo_last(&data).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("x.txt")).unwrap(), "dedans");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "texte");
        assert!(undo_last(&data).is_err());
    }

    #[test]
    fn pruning_removes_restored_then_oldest_backups() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let file = dir.path().join("f.txt");
        for content in ["un", "deux", "trois"] {
            std::fs::write(&file, content.repeat(1000)).unwrap();
            snapshot(&data, &[&file], content).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Room for one backup only: the newest must survive.
        prune(&data, 6000);
        std::fs::write(&file, "x").unwrap();
        assert_eq!(
            undo_last(&data).unwrap(),
            "Dernière modification annulée : trois"
        );
        assert!(undo_last(&data).is_err());
    }
}
