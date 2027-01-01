//! Where the conversations of every computer meet: a folder, near or far.
//! Paths are relative, with `/`; the folders on the way are made when needed.

use async_trait::async_trait;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// No network, or the server does not answer: try again later.
    #[error("serveur injoignable : {0}")]
    Offline(String),
    /// The server answers and says no: key, rights, changed identity.
    #[error("accès refusé : {0}")]
    Refused(String),
    #[error("{0}")]
    Other(String),
}

pub type Stored<T> = Result<T, StoreError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// By the clock of the server, in milliseconds.
    pub modified: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    pub free: u64,
}

/// Where a file is written before it takes its name. What stays there is of a
/// writing that was cut.
pub const ARRIVING: &str = "arriving";

/// A path that stays in the store, or an error: some come from files that
/// another computer wrote.
pub fn clean(path: &str) -> Stored<&str> {
    let inside = path.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part.contains(['\\', ':'])
            && !part.contains(char::is_control)
    });
    if inside {
        Ok(path)
    } else {
        Err(StoreError::Other(format!("nom refusé : {path:?}")))
    }
}

/// Several calls may be waiting at once: each implementation allows it.
#[async_trait]
pub trait Store: Send + Sync {
    /// The whole file, None when it does not exist.
    async fn read(&self, path: &str) -> Stored<Option<Vec<u8>>>;
    /// Writes or replaces a file. A reader sees the old one or the new one,
    /// never a part.
    async fn write(&self, path: &str, data: &[u8]) -> Stored<()>;
    /// As `write`, only when nothing bears that name: false, and nothing
    /// changed, otherwise. Of two calls at once, one alone gets true.
    async fn create(&self, path: &str, data: &[u8]) -> Stored<bool>;
    /// What a folder holds, without the files being written. Empty when it
    /// does not exist.
    async fn list(&self, path: &str) -> Stored<Vec<Entry>>;
    /// Moves a file or a folder. False when `from` does not exist or `to` does.
    async fn rename(&self, from: &str, to: &str) -> Stored<bool>;
    /// Removes a file, or a folder and all it holds. Nothing there is fine.
    async fn remove(&self, path: &str) -> Stored<()>;
    async fn space(&self) -> Stored<Space>;
    /// The clock of the server, in milliseconds: those of the computers differ.
    async fn now(&self) -> Stored<i64>;
}
