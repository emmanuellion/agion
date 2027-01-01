use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Labels of the operations that save the whole workspace.
pub const SHELL: &str = "exécution shell";
pub const PYTHON: &str = "exécution Python";

const MAX_BACKUP_BYTES: u64 = 50 * 1024 * 1024;
const MAX_BACKUPS_BYTES: u64 = 512 * 1024 * 1024;
/// Longest look for what a command changed, and the most files kept of it.
const LOOK: std::time::Duration = std::time::Duration::from_secs(1);
const MAX_CHANGED: usize = 1_000;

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
    /// Files a command changed, known once it ended. None: not known.
    #[serde(default)]
    changed: Option<Vec<PathBuf>>,
    /// Bytes this backup takes on disk, written once at its creation. None in
    /// the older ones: `prune` then counts them itself. Without it every
    /// snapshot walks every backup again, which a command pays for each time.
    #[serde(default)]
    bytes: Option<u64>,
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
    let mut backups: Vec<(bool, i64, u64, PathBuf)> = read
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && !in_progress(path))
        .map(|path| {
            let manifest = read_manifest(&path);
            let restored = manifest.as_ref().is_none_or(|manifest| manifest.restored);
            let created_at = manifest.as_ref().map_or(0, |manifest| manifest.created_at);
            let size = manifest
                .and_then(|manifest| manifest.bytes)
                .unwrap_or_else(|| dir_size(&path, u64::MAX));
            (!restored, created_at, size, path)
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

/// Deletes the copies of every conversation, except those at work: their
/// commands and their review still need them.
pub fn clear(data_dir: &Path, working: &std::collections::HashSet<String>) -> Result<(), String> {
    let mut failure = None;
    for entry in std::fs::read_dir(backups_dir(data_dir))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        let kept = match read_manifest(&path) {
            Some(manifest) => working.contains(&manifest.session),
            None => in_progress(&path),
        };
        if kept || !path.is_dir() {
            continue;
        }
        if let Err(error) = std::fs::remove_dir_all(&path) {
            failure = Some(format!("suppression : {error}"));
        }
    }
    failure.map_or(Ok(()), Err)
}

/// Without its manifest yet, a recent one is being written by another agent.
fn in_progress(path: &Path) -> bool {
    let age = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.elapsed().ok());
    !path.join("manifest.json").exists() && age.is_none_or(|age| age.as_secs() < 600)
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).ok()?).ok()
}

/// Records the state of `paths` before one operation, so a single undo puts
/// them all back. Paths too large or impossible to copy are recorded without
/// content: undo then reports the operation as not undoable instead of
/// skipping it and reverting an older one.
pub fn snapshot(
    data_dir: &Path,
    session: &str,
    paths: &[&Path],
    label: &str,
) -> std::io::Result<String> {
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
        id: id.clone(),
        label: label.to_string(),
        created_at: next_stamp(),
        restored: false,
        session: session.to_string(),
        entries,
        changed: None,
        // The copies are all there; the manifest itself is counted as nothing,
        // being far below what the limit is about.
        bytes: Some(dir_size(&root, u64::MAX)),
    };
    std::fs::write(
        root.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?,
    )?;
    prune(data_dir, MAX_BACKUPS_BYTES);
    Ok(id)
}

/// A command at work: when this is dropped, however the command ended, what it
/// changed in the workspace is written with the copy made before it.
pub struct Watched {
    dir: PathBuf,
}

/// Saves `workspace` before a command and watches what the command changes.
pub fn watch(
    data_dir: &Path,
    session: &str,
    workspace: &Path,
    label: &str,
) -> std::io::Result<Watched> {
    let id = snapshot(data_dir, session, &[workspace], label)?;
    Ok(Watched {
        dir: backups_dir(data_dir).join(id),
    })
}

impl Drop for Watched {
    fn drop(&mut self) {
        let Some(mut manifest) = read_manifest(&self.dir) else {
            return;
        };
        manifest.changed = manifest
            .entries
            .first()
            .and_then(|entry| changes(entry, manifest.created_at));
        if manifest.changed.is_none() {
            return;
        }
        let written = serde_json::to_vec_pretty(&manifest)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(self.dir.join("manifest.json"), text));
        if let Err(error) = written {
            crate::note!("changements d'une commande non enregistrés : {error}");
        }
    }
}

/// Files of a saved folder that are no longer as they were: created, changed or
/// deleted. Generated folders (node_modules, target...) are left out. None when
/// it cannot be known in time.
// shortcut: what someone else changes in the folder while the command runs is counted too; follow the process if that matters.
fn changes(entry: &Entry, since: i64) -> Option<Vec<PathBuf>> {
    let saved = entry.backup.as_deref();
    // Too large to be saved: the dates tell, but not in the personal folder, too wide to look through.
    if saved.is_none() && dirs::home_dir().is_some_and(|home| home == entry.original) {
        return None;
    }
    let until = std::time::Instant::now() + LOOK;
    let mut late = false;
    let mut found = Vec::new();
    crate::tools::files::walk_entries(&entry.original, usize::MAX, |item| {
        late = std::time::Instant::now() > until;
        if item.file_type().is_file() {
            let path = item.path();
            let changed = match (saved, path.strip_prefix(&entry.original)) {
                (Some(saved), Ok(inside)) => {
                    let copy = saved.join(inside);
                    !untouched(&copy, path) && !same(&copy, path)
                }
                _ => modified_since(path, since),
            };
            if changed {
                found.push(path.to_path_buf());
            }
        }
        !late && found.len() < MAX_CHANGED
    });
    if let Some(saved) = saved {
        crate::tools::files::walk_entries(saved, usize::MAX, |item| {
            late = late || std::time::Instant::now() > until;
            if let Ok(inside) = item.path().strip_prefix(saved) {
                let path = entry.original.join(inside);
                if item.file_type().is_file() && !path.exists() {
                    found.push(path);
                }
            }
            !late && found.len() < MAX_CHANGED
        });
    }
    (!late).then_some(found)
}

/// `path` is no newer than the copy taken of it and still weighs the same:
/// reading both files whole would only confirm they match. The size is looked
/// at as well, as a command may write content and put an older date back on it.
///
/// The copy's own date is what it is compared to, not the time the snapshot was
/// recorded under: that one is pushed forward to stay unique, so it can sit
/// slightly ahead of the clock the files are dated by.
///
/// Linux dates files by a clock that moves every few milliseconds: there, the
/// same date may hide a change made right after the copy. On macOS a copy keeps
/// the date of its file.
fn untouched(saved: &Path, path: &Path) -> bool {
    let Ok((saved, path)) =
        std::fs::metadata(saved).and_then(|a| Ok((a, std::fs::metadata(path)?)))
    else {
        return false;
    };
    let (Ok(copied), Ok(written)) = (saved.modified(), path.modified()) else {
        return false;
    };
    let earlier = if cfg!(target_os = "linux") {
        written < copied
    } else {
        written <= copied
    };
    saved.len() == path.len() && earlier
}

fn same(a: &Path, b: &Path) -> bool {
    let size = |path: &Path| std::fs::metadata(path).ok().map(|metadata| metadata.len());
    size(a) == size(b) && matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

fn modified_since(path: &Path, since: i64) -> bool {
    let modified = std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok();
    modified
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .is_some_and(|at| at.as_millis() as i64 >= since)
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
    /// For a command, the folder: undoing it puts all of it back.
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
/// A command counts for the files it changed, or for none when they are not known.
pub fn changed_since(data_dir: &Path, session: &str, since: i64) -> Vec<(i64, PathBuf)> {
    let Ok(read) = std::fs::read_dir(backups_dir(data_dir)) else {
        return Vec::new();
    };
    let mut manifests: Vec<Manifest> = read
        .flatten()
        .filter_map(|entry| read_manifest(&entry.path()))
        .filter(|manifest| {
            manifest.session == session && manifest.created_at >= since && !manifest.restored
        })
        .filter(|manifest| {
            manifest.changed.is_some() || !matches!(manifest.label.as_str(), SHELL | PYTHON)
        })
        .collect();
    manifests.sort_by_key(|manifest| std::cmp::Reverse(manifest.created_at));
    manifests
        .into_iter()
        .flat_map(|manifest| {
            let paths = manifest.changed.unwrap_or_else(|| {
                manifest
                    .entries
                    .into_iter()
                    .map(|entry| entry.original)
                    .collect()
            });
            paths
                .into_iter()
                .map(move |path| (manifest.created_at, path))
        })
        .collect()
}

/// What one operation changed.
pub struct Change {
    pub session: String,
    /// Seen in the folder once a command ended: someone else may have done it.
    pub command: bool,
    pub paths: Vec<PathBuf>,
}

/// What every conversation changed since `since`, the last first.
pub fn recent(data_dir: &Path, since: i64) -> Vec<Change> {
    let Ok(read) = std::fs::read_dir(backups_dir(data_dir)) else {
        return Vec::new();
    };
    let mut manifests: Vec<Manifest> = read
        .flatten()
        .filter_map(|entry| read_manifest(&entry.path()))
        .filter(|manifest| {
            !manifest.session.is_empty() && manifest.created_at >= since && !manifest.restored
        })
        .collect();
    manifests.sort_by_key(|manifest| std::cmp::Reverse(manifest.created_at));
    manifests
        .into_iter()
        .map(|manifest| {
            let command = matches!(manifest.label.as_str(), SHELL | PYTHON);
            let own = || {
                manifest
                    .entries
                    .iter()
                    .map(|entry| entry.original.clone())
                    .collect()
            };
            let paths = if command {
                manifest.changed.unwrap_or_default()
            } else {
                own()
            };
            Change {
                session: manifest.session,
                command,
                paths,
            }
        })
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
    manifests
        .iter()
        .flat_map(|manifest| &manifest.entries)
        .find_map(|entry| {
            let inside = path.strip_prefix(&entry.original).ok()?;
            if !entry.existed {
                return Some(Before::Missing);
            }
            let saved = entry.backup.as_ref()?;
            // Joining an empty path would add a separator, which no file accepts.
            let saved = if inside.as_os_str().is_empty() {
                saved.clone()
            } else {
                saved.join(inside)
            };
            Some(if saved.is_file() {
                Before::Saved(saved)
            } else {
                Before::Missing
            })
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
                removal.map_err(|e| {
                    format!(
                        "remplacement de « {} » impossible : {e}",
                        entry.original.display()
                    )
                })?;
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
mod tests;
