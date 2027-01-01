//! The small models Agion downloads for itself, on the user's request: search by
//! meaning, dictation. Each file is pinned by its address and its fingerprint.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

pub struct ModelFile {
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

impl ModelFile {
    pub fn is_at(&self, path: &Path) -> bool {
        path.metadata().is_ok_and(|file| file.len() == self.size)
    }

    /// Downloads the file to `target`, which only appears once complete and
    /// checked. `stop` gives up; `progress` gets the bytes received so far.
    pub async fn fetch(
        &self,
        target: &Path,
        stop: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<(), String> {
        if self.is_at(target) {
            return Ok(());
        }
        let partial = target.with_extension("part");
        let received = self
            .receive(&partial, stop, progress)
            .await
            .and_then(|()| std::fs::rename(&partial, target).map_err(|error| error.to_string()));
        received.map_err(|error| {
            let _ = std::fs::remove_file(&partial);
            format!("Téléchargement interrompu : {error}. Réessaie.")
        })
    }

    async fn receive(
        &self,
        partial: &Path,
        stop: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<(), String> {
        // Unlike the client of the app, this one follows the site to its files.
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .get(self.url)
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|error| error.to_string())?;
        if let Some(folder) = partial.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        let mut file = tokio::fs::File::create(partial)
            .await
            .map_err(|error| error.to_string())?;
        let mut stream = response.bytes_stream();
        let mut digest = Sha256::new();
        let mut done = 0u64;
        while let Some(bytes) = stream.next().await {
            let bytes = bytes.map_err(|error| error.to_string())?;
            if stop.load(Ordering::Relaxed) {
                return Err("annulé".into());
            }
            done += bytes.len() as u64;
            if done > self.size {
                break;
            }
            digest.update(&bytes);
            file.write_all(&bytes)
                .await
                .map_err(|error| error.to_string())?;
            progress(done);
        }
        file.flush().await.map_err(|error| error.to_string())?;
        let found: String = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if found != self.sha256 {
            return Err("le fichier reçu n'est pas celui attendu".into());
        }
        Ok(())
    }
}
