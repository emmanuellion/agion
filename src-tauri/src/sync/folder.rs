//! A `Store` in a folder of this computer: the tests, and a server reached
//! without SSH.

use std::path::{Path, PathBuf};

use async_trait::async_trait;

use super::store::{clean, Entry, Space, Store, StoreError, Stored, ARRIVING};

pub struct FolderStore {
    root: PathBuf,
}

fn other(error: std::io::Error) -> StoreError {
    StoreError::Other(error.to_string())
}

fn millis(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as i64)
}

impl FolderStore {
    pub fn new(root: &Path) -> Self {
        Self { root: root.into() }
    }

    fn at(&self, path: &str) -> Stored<PathBuf> {
        Ok(self.root.join(clean(path)?))
    }

    /// The bytes in a file nobody reads yet, next to its place once moved.
    fn arrive(&self, path: &str, data: &[u8]) -> Stored<(PathBuf, PathBuf)> {
        let to = self.at(path)?;
        let from = self
            .root
            .join(ARRIVING)
            .join(uuid::Uuid::new_v4().to_string());
        for folder in [to.parent(), from.parent()].into_iter().flatten() {
            std::fs::create_dir_all(folder).map_err(other)?;
        }
        std::fs::write(&from, data).map_err(other)?;
        Ok((from, to))
    }
}

#[async_trait]
impl Store for FolderStore {
    async fn read(&self, path: &str) -> Stored<Option<Vec<u8>>> {
        match std::fs::read(self.at(path)?) {
            Ok(data) => Ok(Some(data)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(other(error)),
        }
    }

    async fn write(&self, path: &str, data: &[u8]) -> Stored<()> {
        let (from, to) = self.arrive(path, data)?;
        std::fs::rename(from, to).map_err(other)
    }

    async fn create(&self, path: &str, data: &[u8]) -> Stored<bool> {
        let (from, to) = self.arrive(path, data)?;
        let made = std::fs::hard_link(&from, to);
        let _ = std::fs::remove_file(from);
        match made {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(other(error)),
        }
    }

    async fn list(&self, path: &str) -> Stored<Vec<Entry>> {
        let read = match std::fs::read_dir(self.at(path)?) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(other(error)),
        };
        // One removed meanwhile is no longer there to list.
        Ok(read
            .flatten()
            .filter_map(|entry| {
                let metadata = entry.metadata().ok()?;
                Some(Entry {
                    name: entry.file_name().into_string().ok()?,
                    folder: metadata.is_dir(),
                    size: metadata.len(),
                    modified: millis(&metadata),
                })
            })
            .collect())
    }

    async fn rename(&self, from: &str, to: &str) -> Stored<bool> {
        let (from, to) = (self.at(from)?, self.at(to)?);
        if !from.exists() || to.exists() {
            return Ok(false);
        }
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder).map_err(other)?;
        }
        match std::fs::rename(from, to) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(other(error)),
        }
    }

    async fn remove(&self, path: &str) -> Stored<()> {
        let path = self.at(path)?;
        let done = match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
            Ok(_) => std::fs::remove_file(path),
            Err(error) => Err(error),
        };
        match done {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(other(error)),
            _ => Ok(()),
        }
    }

    async fn space(&self) -> Stored<Space> {
        #[cfg(unix)]
        {
            let stat = rustix::fs::statvfs(&self.root)
                .map_err(|error| StoreError::Other(error.to_string()))?;
            return Ok(Space {
                total: stat.f_blocks * stat.f_frsize,
                free: stat.f_bavail * stat.f_frsize,
            });
        }
        #[cfg(not(unix))]
        Ok(Space::default())
    }

    async fn now(&self) -> Stored<i64> {
        Ok(crate::sessions::now_ms())
    }
}
