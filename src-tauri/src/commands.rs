//! The commands the interface calls, one module per domain.

mod compare;
#[cfg(feature = "desktop")]
mod dialog;
mod files;
mod mcp;
mod meaning;
mod models;
mod passage;
mod pulls;
mod resume;
mod runs;
mod sessions;
mod settings;
mod storage;
mod sync;
mod terminal;
mod voice;
mod worktree;

pub use compare::*;
#[cfg(feature = "desktop")]
pub use dialog::*;
pub use files::*;
pub use mcp::*;
pub use meaning::*;
pub use models::*;
pub use passage::*;
pub use pulls::*;
pub use resume::*;
pub use runs::*;
pub use sessions::*;
pub use settings::*;
pub use storage::*;
pub use sync::*;
pub use terminal::*;
pub use voice::*;
pub use worktree::*;

/// An application state over a folder of the test, holding one conversation.
#[cfg(test)]
pub(crate) fn test_state(
    data_dir: std::path::PathBuf,
    session: &crate::sessions::Session,
) -> crate::state::AppState {
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::sync::{Mutex, RwLock};
    let paths = crate::state::AppPaths::from_data_dir(data_dir);
    crate::state::AppState {
        config: Arc::new(RwLock::new(crate::config::Config::default())),
        server: Arc::new(Mutex::new(crate::server::ServerManager::new(paths.clone()))),
        sessions: Arc::new(RwLock::new(HashMap::from([(
            session.id.clone(),
            session.clone(),
        )]))),
        approvals: Arc::new(Mutex::new(HashMap::new())),
        cancels: Arc::new(Mutex::new(HashMap::new())),
        running: Arc::new(Mutex::new(Default::default())),
        pending: Arc::default(),
        resumes: Arc::default(),
        seen: Arc::default(),
        paths,
        http: reqwest::Client::new(),
        sync: Arc::default(),
    }
}
