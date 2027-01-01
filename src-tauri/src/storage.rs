//! What Agion takes on the disk: how much, what for, and how to give it back.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::state::AppPaths;

/// Files a conversation at work may still need are left alone this long.
const RECENT: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StoredModel {
    pub path: String,
    pub name: String,
    pub size: u64,
    /// The local model of the settings.
    pub current: bool,
    /// The same file is also elsewhere on the disk: deleting it here frees nothing.
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StoredPart {
    pub id: &'static str,
    pub size: u64,
    pub can_empty: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Storage {
    pub total: u64,
    pub models: Vec<StoredModel>,
    /// Those that hold something, the largest first.
    pub parts: Vec<StoredPart>,
    pub journal: String,
}

/// What a file or folder of the data folder is for.
fn part_of(name: &str) -> &'static str {
    match name {
        "sessions" | "attachments" => "conversations",
        "worktrees" => "worktrees",
        "voice" => "voice",
        "search" => "search",
        "images" | "previews" => "pictures",
        "backups" => "backups",
        "browser-profile" => "browser",
        "kv" => "kv",
        _ => "other",
    }
}

fn can_empty(id: &str) -> bool {
    match id {
        "voice" => crate::voice::removable(),
        "search" | "pictures" | "backups" | "browser" | "kv" => true,
        _ => false,
    }
}

/// Size of the files under `path`, without following links.
fn size(path: &Path) -> u64 {
    walkdir::WalkDir::new(path)
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| entry.metadata().ok())
        .map(|metadata| metadata.len())
        .sum()
}

fn shared(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.nlink() > 1
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

/// Whether two paths lead to the same file.
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn models(dir: &Path, current: Option<&Path>) -> Vec<StoredModel> {
    let mut found: Vec<StoredModel> = walkdir::WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file())
        // .DS_Store and the like.
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            Some(StoredModel {
                path: entry.path().to_string_lossy().to_string(),
                name: entry.file_name().to_string_lossy().to_string(),
                size: metadata.len(),
                current: current.is_some_and(|current| same_file(current, entry.path())),
                shared: shared(&metadata),
            })
        })
        .collect();
    found.sort_by_key(|model| std::cmp::Reverse(model.size));
    found
}

pub fn measure(paths: &AppPaths, current: Option<&Path>) -> Storage {
    let models = models(&paths.models_dir, current);
    let mut parts: Vec<StoredPart> = Vec::new();
    for entry in std::fs::read_dir(&paths.data_dir)
        .into_iter()
        .flatten()
        .flatten()
    {
        if entry.path() == paths.models_dir {
            continue;
        }
        let id = part_of(&entry.file_name().to_string_lossy());
        let size = size(&entry.path());
        match parts.iter_mut().find(|part| part.id == id) {
            Some(part) => part.size += size,
            None => parts.push(StoredPart {
                id,
                size,
                can_empty: can_empty(id),
            }),
        }
    }
    parts.retain(|part| part.size > 0);
    parts.sort_by_key(|part| std::cmp::Reverse(part.size));
    Storage {
        total: models
            .iter()
            .map(|model| model.size)
            .chain(parts.iter().map(|part| part.size))
            .sum(),
        models,
        parts,
        journal: crate::journal::file(&paths.logs_dir)
            .to_string_lossy()
            .to_string(),
    }
}

/// The file of a model, only if it is in Agion's own folder: the page never
/// deletes a file of the user's.
pub fn own_model(models_dir: &Path, path: &str) -> Result<PathBuf, String> {
    let refused = || "Ce model n'est pas dans le dossier d'Agion.".to_string();
    let path = Path::new(path);
    // The folder is resolved, not the file: a link is deleted, never what it leads to.
    let (folder, name) = (
        path.parent().ok_or_else(refused)?,
        path.file_name().ok_or_else(refused)?,
    );
    let folder = std::fs::canonicalize(folder).map_err(|_| refused())?;
    let own = std::fs::canonicalize(models_dir).map_err(|_| refused())?;
    let file = folder.join(name);
    let is_file = std::fs::symlink_metadata(&file).is_ok_and(|metadata| !metadata.is_dir());
    (folder.starts_with(own) && is_file)
        .then_some(file)
        .ok_or_else(refused)
}

/// Empties a folder. While a conversation works, what was made in the last
/// hour stays: it may be about to be read.
pub fn empty(dir: &Path, working: bool) -> Result<(), String> {
    let mut failure = None;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let age = metadata.modified().ok().and_then(|at| at.elapsed().ok());
        if working && age.is_none_or(|age| age < RECENT) {
            continue;
        }
        let path = entry.path();
        let done = if metadata.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(error) = done {
            failure = Some(format!("suppression : {error}"));
        }
    }
    failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(path: PathBuf, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
    }

    #[test]
    fn every_byte_is_counted_once_and_under_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(dir.path().to_path_buf());
        let at = |name: &str| dir.path().join(name);
        put(at("models/petit.gguf"), 10);
        put(at("models/grand.gguf"), 1000);
        put(at("models/.DS_Store"), 5);
        put(at("sessions/a.json"), 100);
        put(at("attachments/a/photo.png"), 200);
        put(at("previews/x/capture.png"), 40);
        put(at("images/y.png"), 2);
        put(at("backups/z/data-0"), 50);
        put(at("config.json"), 7);
        put(at("logs/agion.log"), 3);
        std::fs::create_dir_all(at("worktrees")).unwrap();

        let found = measure(&paths, Some(&at("models/grand.gguf")));
        let names: Vec<_> = found
            .models
            .iter()
            .map(|model| (model.name.as_str(), model.current, model.shared))
            .collect();
        assert_eq!(
            names,
            [("grand.gguf", true, false), ("petit.gguf", false, false)]
        );
        let parts: Vec<_> = found
            .parts
            .iter()
            .map(|part| (part.id, part.size, part.can_empty))
            .collect();
        assert_eq!(
            parts,
            [
                ("conversations", 300, false),
                ("backups", 50, true),
                ("pictures", 42, true),
                ("other", 10, false)
            ]
        );
        assert_eq!(found.total, 1010 + 300 + 50 + 42 + 10);
    }

    #[cfg(unix)]
    #[test]
    fn a_model_that_is_also_elsewhere_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(dir.path().join("data"));
        put(dir.path().join("Downloads/m.gguf"), 10);
        std::fs::create_dir_all(&paths.models_dir).unwrap();
        std::fs::hard_link(
            dir.path().join("Downloads/m.gguf"),
            paths.models_dir.join("m.gguf"),
        )
        .unwrap();
        assert!(measure(&paths, None).models[0].shared);
    }

    #[test]
    fn only_a_model_of_agion_can_be_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models");
        put(models.join("m.gguf"), 1);
        put(dir.path().join("config.json"), 1);
        let ask = |path: PathBuf| own_model(&models, &path.to_string_lossy());
        assert!(ask(models.join("m.gguf")).is_ok());
        assert!(ask(models.join("../config.json")).is_err());
        assert!(ask(dir.path().join("config.json")).is_err());
        assert!(ask(models.clone()).is_err());
        assert!(ask(models.join("absent.gguf")).is_err());
        assert!(own_model(&models, "m.gguf").is_err());
    }

    #[test]
    fn what_a_conversation_at_work_just_made_stays() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path().join("a/capture.png"), 1);
        put(dir.path().join("b.png"), 1);
        empty(dir.path(), true).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        empty(dir.path(), false).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        empty(&dir.path().join("absent"), false).unwrap();
    }
}
