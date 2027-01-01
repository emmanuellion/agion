//! What the local model has read of a conversation, kept on the disk: after a
//! restart, or a while without use, it goes on without reading it all again.
//! Off unless the settings say so.
//!
//! llama-server writes and reads its own state (`--slot-save-path`). A hybrid
//! model cannot step back in it, not even by a token: the state is first brought
//! to the exact text the next message will follow, see `Slot::settle`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::config::ServerConfig;
use crate::llm::ChatClient;
use crate::state::AppState;

/// Beyond, the conversations left the longest ago lose theirs.
const LIMIT: u64 = 10 * 1024 * 1024 * 1024;
/// Never written when the disk has less than this left.
const ROOM: u64 = 5 * 1024 * 1024 * 1024;
/// Someone waits for it: their message, or Agion closing.
const PATIENCE: Duration = Duration::from_secs(8);
/// Behind an answer that ended: nobody waits.
const SETTLING: Duration = Duration::from_secs(300);

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("kv")
}

/// Whether this server can keep its state: one slot, and no images, which
/// llama-server refuses to write.
pub fn wanted(cfg: &ServerConfig) -> bool {
    cfg.disk_cache && cfg.parallel == 1 && cfg.mmproj.trim().is_empty()
}

/// Names what a state depends on: it is never given to another model, nor to
/// the same one started otherwise.
pub fn stamp(cfg: &ServerConfig, model: &Path, binary: &Path) -> String {
    use sha2::{Digest, Sha256};
    let file = |path: &Path| {
        std::fs::metadata(path)
            .ok()
            .map(|metadata| (metadata.len(), metadata.modified().ok()))
    };
    let whole = format!(
        "{:?}",
        (
            model,
            file(model),
            file(binary),
            cfg.ctx,
            &cfg.kv_cache_type,
            cfg.flash_attn,
            &cfg.extra_args,
        )
    );
    let hash = Sha256::digest(whole.as_bytes());
    hash[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The conversation the server has in its memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    session: String,
    /// Length of the text it was brought to, once it is worth writing.
    settled: Option<u64>,
}

/// The only slot of a running llama-server.
#[derive(Clone)]
pub struct Slot {
    pub http: reqwest::Client,
    pub port: u16,
    pub key: Option<String>,
    pub dir: PathBuf,
    pub stamp: String,
}

impl Slot {
    async fn post(&self, path: &str, body: &Value, limit: Duration) -> Result<Value, String> {
        let mut request = self
            .http
            .post(format!("http://127.0.0.1:{}{path}", self.port))
            .timeout(limit)
            .json(body);
        if let Some(key) = &self.key {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.map_err(|e| e.to_string())?;
        let status = response.status();
        let answer: Value = response.json().await.map_err(|e| e.to_string())?;
        if status.is_success() {
            Ok(answer)
        } else {
            Err(format!("{status} {}", answer["error"]["message"]))
        }
    }

    fn name(&self, session: &str) -> String {
        format!("{session}.{}.kv", self.stamp)
    }

    /// Has the model read `request` as it will stand before the next message,
    /// and no further. Gives the number of tokens it then holds.
    async fn settle(&self, mut request: Value) -> Result<u64, String> {
        // What the template writes before the text of a message is the end of
        // what is already known of the next request.
        let mark = uuid::Uuid::new_v4().simple().to_string();
        request["messages"]
            .as_array_mut()
            .ok_or("requête sans messages")?
            .push(json!({"role": "user", "content": mark}));
        let written = self.post("/apply-template", &request, SETTLING).await?;
        let known = written["prompt"]
            .as_str()
            .and_then(|prompt| prompt.rsplit_once(&mark))
            .ok_or("gabarit sans le message ajouté")?
            .0;
        let read = self
            .post(
                "/completion",
                &json!({"prompt": known, "n_predict": 0, "cache_prompt": true}),
                SETTLING,
            )
            .await?;
        read["tokens_evaluated"]
            .as_u64()
            .ok_or("réponse sans tokens_evaluated".into())
    }

    /// Writes the state of the slot for `session`, if it still is the one of
    /// `settled` tokens: another request may have taken its place since.
    async fn save(&self, session: &str, settled: u64) -> Result<(), String> {
        if !named(session) {
            return Err("identifiant de conversation refusé".into());
        }
        if free(&self.dir).is_some_and(|free| free < ROOM) {
            return Err("moins de 5 Go libres sur le disque".into());
        }
        // Written aside: Agion may close, or the disk fill up, halfway.
        let part = format!("{session}.part");
        let saved = self
            .post("/slots/0?action=save", &json!({"filename": part}), PATIENCE)
            .await;
        let part = self.dir.join(part);
        let kept = match saved {
            Ok(answer) if answer["n_saved"].as_u64() == Some(settled) => {
                private(&part);
                forget_in(&self.dir, session, Some(&part));
                std::fs::rename(&part, self.dir.join(self.name(session))).map_err(|e| e.to_string())
            }
            Ok(_) => Err("le modèle a lu autre chose depuis".into()),
            Err(error) => Err(error),
        };
        if kept.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        trim(&self.dir, LIMIT);
        kept
    }

    /// Gives the model back what it had read of `session`. False when there is
    /// nothing, or nothing it can use: it then reads the conversation as usual.
    async fn restore(&self, session: &str) -> bool {
        let name = self.name(session);
        if !named(session) || !self.dir.join(&name).is_file() {
            return false;
        }
        let body = json!({"filename": name});
        let restored = self.post("/slots/0?action=restore", &body, PATIENCE).await;
        if let Err(error) = &restored {
            crate::note!("cache de la conversation {session} illisible : {error}");
            let _ = std::fs::remove_file(self.dir.join(&name));
        }
        restored.is_ok()
    }
}

/// An id that makes a file name and nothing else.
fn named(session: &str) -> bool {
    !session.is_empty()
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// It holds the text of the conversation: nobody else on this computer reads it.
fn private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Makes the folder llama-server writes in.
pub fn prepare(data_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    private(&dir);
    // Left by a server stopped while it wrote.
    for entry in std::fs::read_dir(&dir)?.flatten() {
        if entry.path().extension().is_some_and(|end| end == "part") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(dir)
}

/// Bytes the disk of `path` has left. None when the system does not say.
fn free(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let stat = rustix::fs::statvfs(path).ok()?;
        Some(stat.f_bavail.saturating_mul(stat.f_frsize))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // SAFETY: `wide` ends with a zero and `free` outlives the call; the
        // two other results are optional.
        let done = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (done != 0).then_some(free)
    }
}

/// Deletes the oldest files until the folder holds `limit` bytes at most.
fn trim(dir: &Path, limit: u64) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            Some((metadata.modified().ok()?, metadata.len(), entry.path()))
        })
        .collect();
    files.sort();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    for (_, size, path) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

/// Deletes the files of a conversation, except `but`.
fn forget_in(dir: &Path, session: &str, but: Option<&Path>) {
    let start = format!("{session}.");
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with(&start) && Some(path.as_path()) != but {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A conversation was deleted: its files go, and none is written again.
pub async fn forget(state: &AppState, session: &str) {
    let mut server = state.server.lock().await;
    if server
        .held
        .as_ref()
        .is_some_and(|held| held.session == session)
    {
        server.held = None;
    }
    forget_in(&dir(&state.paths.data_dir), session, None);
}

/// Writes down what `held` had read, unless nothing new was.
async fn store(slot: &Slot, held: Held) {
    if let Some(settled) = held.settled {
        if let Err(error) = slot.save(&held.session, settled).await {
            crate::note!(
                "conversation {} non gardée en cache : {error}",
                held.session
            );
        }
    }
}

/// The server is about to stop: writes down the conversation it holds.
pub async fn leave(state: &AppState) {
    let left = {
        let mut server = state.server.lock().await;
        server.slot(&state.http).zip(server.held.take())
    };
    if let Some((slot, held)) = left {
        store(&slot, held).await;
    }
}

/// `session` is about to ask the local model: gives it back what it had read of it.
pub async fn enter(state: &AppState, session: &str) {
    let (slot, before) = {
        let mut server = state.server.lock().await;
        let Some(slot) = server.slot(&state.http) else {
            return;
        };
        if server
            .held
            .as_ref()
            .is_some_and(|held| held.session == session)
        {
            return;
        }
        let entered = Held {
            session: session.to_string(),
            settled: None,
        };
        (slot, server.held.replace(entered))
    };
    if let Some(before) = before {
        store(&slot, before).await;
    }
    slot.restore(session).await;
}

/// The answer to `session` is over: prepares its state behind the scenes.
/// `reply` is that answer, as the next request will carry it.
pub async fn settle(state: &AppState, client: &ChatClient, session: &str, reply: Value) {
    let Some(mut request) = client.last_request() else {
        return;
    };
    let current = |held: &Option<Held>| held.as_ref().is_some_and(|held| held.session == session);
    let (slot, generation) = {
        let server = state.server.lock().await;
        match server.slot(&state.http) {
            Some(slot) if current(&server.held) => (slot, server.generation()),
            _ => return,
        }
    };
    if let Some(messages) = request["messages"].as_array_mut() {
        messages.push(reply);
    }
    match slot.settle(request).await {
        Ok(settled) => {
            let mut server = state.server.lock().await;
            if server.generation() == generation && current(&server.held) {
                if let Some(held) = &mut server.held {
                    held.settled = Some(settled);
                }
            }
        }
        Err(error) => crate::note!("cache de la conversation {session} non préparé : {error}"),
    }
}

#[cfg(test)]
mod tests;
