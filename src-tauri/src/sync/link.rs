//! The connection to the server: the key of this computer, and SFTP over the `ssh` of the system.

use std::path::Path;
use std::sync::Arc;

use super::store::{Store, StoreError, Stored};
use crate::config::SyncConfig;

/// The public key of this computer, made the first time. The private one is
/// kept closed by `vault`.
pub async fn public_key(_data_dir: &Path, _device: &str) -> Result<String, String> {
    Err("pas encore".into())
}

pub async fn connect(_data_dir: &Path, _cfg: &SyncConfig) -> Stored<Arc<dyn Store>> {
    Err(StoreError::Other("pas encore".into()))
}

/// The fingerprint of the server, once it was reached.
pub async fn fingerprint(_data_dir: &Path, _cfg: &SyncConfig) -> Option<String> {
    None
}
