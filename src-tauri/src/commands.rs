//! The commands the interface calls, one module per domain.

mod files;
mod mcp;
mod models;
mod runs;
mod sessions;
mod settings;

pub use files::*;
pub use mcp::*;
pub use models::*;
pub use runs::*;
pub use sessions::*;
pub use settings::*;

/// An application state over a folder of the test, holding one conversation.
#[cfg(test)]
fn test_state(data_dir: std::path::PathBuf, session: &crate::sessions::Session) -> crate::state::AppState {
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::sync::{Mutex, RwLock};
    let paths = crate::state::AppPaths::from_data_dir(data_dir);
    crate::state::AppState {
        config: Arc::new(RwLock::new(crate::config::Config::default())),
        server: Arc::new(Mutex::new(crate::server::ServerManager::new(paths.clone()))),
        sessions: Arc::new(RwLock::new(HashMap::from([(session.id.clone(), session.clone())]))),
        approvals: Arc::new(Mutex::new(HashMap::new())),
        cancels: Arc::new(Mutex::new(HashMap::new())),
        running: Arc::new(Mutex::new(Default::default())),
        pending: Arc::default(),
        paths,
        http: reqwest::Client::new(),
    }
}
