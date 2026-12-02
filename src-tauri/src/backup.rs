use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
    entries: Vec<Entry>,
}

fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

fn dir_size(path: &Path) -> u64 {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata.is_file() {
        return metadata.len();
    }
    if !metadata.is_dir() {
        return 0;
    }
    let mut total = 0;
    if let Ok(read) = std::fs::read_dir(path) {
        for entry in read.flatten() {
            total += dir_size(&entry.path());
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

fn prune(data_dir: &Path) {
    let root = backups_dir(data_dir);
    let Ok(read) = std::fs::read_dir(&root) else {
        return;
    };
    let mut dirs: Vec<(u64, PathBuf)> = read
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| (dir_size(&entry.path()), entry.path()))
        .collect();
    dirs.sort_by_key(|(size, _)| *size);
    let mut total: u64 = dirs.iter().map(|(size, _)| *size).sum();
    for (size, path) in dirs {
        if total <= MAX_BACKUPS_BYTES {
            break;
        }
        if std::fs::remove_dir_all(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

/// Create a restorable snapshot of `path` before a mutation. Returns false when
/// the path is too large to snapshot (the operation may still proceed).
pub fn snapshot(data_dir: &Path, path: &Path, label: &str) -> std::io::Result<bool> {
    let metadata = std::fs::symlink_metadata(path).ok();
    if metadata
        .as_ref()
        .map(|_| dir_size(path) > MAX_BACKUP_BYTES)
        .unwrap_or(false)
    {
        return Ok(false);
    }

    let id = uuid::Uuid::new_v4().to_string();
    let root = backups_dir(data_dir).join(&id);
    let data = root.join("data");
    std::fs::create_dir_all(&data)?;

    let mut entries = Vec::new();
    let existed = metadata.is_some();
    let is_dir = metadata.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let backup = if let Some(metadata) = &metadata {
        if metadata.is_dir() {
            let target = data.join("path");
            copy_dir(path, &target)?;
            Some(target)
        } else if metadata.is_file() {
            let target = data.join("path");
            std::fs::copy(path, &target)?;
            Some(target)
        } else {
            None
        }
    } else {
        None
    };
    entries.push(Entry {
        original: path.to_path_buf(),
        backup,
        existed,
        is_dir,
    });

    let manifest = Manifest {
        id,
        label: label.to_string(),
        created_at: crate::sessions::now_ms(),
        restored: false,
        entries,
    };
    std::fs::write(
        root.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?,
    )?;
    prune(data_dir);
    Ok(true)
}

/// Undo the most recent non-restored snapshot.
pub fn undo_last(data_dir: &Path) -> Result<String, String> {
    let root = backups_dir(data_dir);
    let mut manifests: Vec<Manifest> = std::fs::read_dir(&root)
        .map_err(|_| "aucune sauvegarde disponible".to_string())?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path().join("manifest.json");
            let data = std::fs::read(&path).ok()?;
            serde_json::from_slice::<Manifest>(&data).ok()
        })
        .filter(|manifest| !manifest.restored)
        .collect();
    manifests.sort_by_key(|manifest| manifest.created_at);

    let Some(mut manifest) = manifests.pop() else {
        return Err("aucune modification à annuler".into());
    };

    for entry in manifest.entries.iter().rev() {
        if entry.existed {
            let Some(backup) = &entry.backup else {
                return Err("cette modification n'a pas de sauvegarde restaurable".into());
            };
            if entry.original.exists() {
                if entry.is_dir {
                    std::fs::remove_dir_all(&entry.original)
                } else {
                    std::fs::remove_file(&entry.original)
                }
                .map_err(|e| format!("suppression avant restauration impossible : {e}"))?;
            }
            if entry.is_dir {
                copy_dir(backup, &entry.original)
                    .map_err(|e| format!("restauration du dossier impossible : {e}"))?;
            } else {
                if let Some(parent) = entry.original.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("recréation du dossier impossible : {e}"))?;
                }
                std::fs::copy(backup, &entry.original)
                    .map_err(|e| format!("restauration du fichier impossible : {e}"))?;
            }
        } else if entry.original.exists() {
            if entry.is_dir {
                std::fs::remove_dir_all(&entry.original)
            } else {
                std::fs::remove_file(&entry.original)
            }
            .map_err(|e| format!("suppression de la création impossible : {e}"))?;
        }
    }

    manifest.restored = true;
    let manifest_path = root.join(&manifest.id).join("manifest.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("marquage de la sauvegarde impossible : {e}"))?;
    Ok(format!(
        "Dernière modification annulée : {}",
        manifest.label
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_a_modified_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let file = dir.path().join("notes.txt");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(&file, "avant").unwrap();
        snapshot(&data, &file, "modifier notes").unwrap();
        std::fs::write(&file, "après").unwrap();
        undo_last(&data).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "avant");
    }

    #[test]
    fn removes_a_created_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let file = dir.path().join("new.txt");
        std::fs::create_dir_all(&data).unwrap();
        snapshot(&data, &file, "créer new").unwrap();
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
        snapshot(&data, &folder, "supprimer projet").unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        undo_last(&data).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("sous/file.txt")).unwrap(),
            "donnée"
        );
    }
}
