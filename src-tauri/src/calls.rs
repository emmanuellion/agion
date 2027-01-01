//! One line per request to a model, in `calls/YYYY-MM.jsonl`: what was used,
//! when, by which conversation and in which folder. For the tools that follow
//! the consumption of several agents. Counts and names only, never a message, an
//! error text or a key.
// shortcut: months are never deleted (about 400 bytes a call), prune them if the folder grows too large.

use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::config::{Config, ModelProvider};
use crate::sessions::{now_ms, Usage};

/// What is the same for every call of a client.
#[derive(Debug)]
pub struct CallLog {
    data_dir: PathBuf,
    session: String,
    workspace: String,
    /// "main", or "subagent".
    origin: &'static str,
    provider: String,
    model: String,
    /// It runs on this computer: a call costs nothing.
    local: bool,
}

pub struct Call<'a> {
    /// None: the service refused it, or it does not apply to this model.
    pub effort: Option<&'a str>,
    /// Asked by Agion itself, to summarize the conversation.
    pub auxiliary: bool,
    pub duration: Duration,
    /// Wait for the first piece of the answer. None: it came whole, or never.
    pub first_token: Option<Duration>,
    /// What it used, or the kind of failure.
    pub outcome: Result<Usage, String>,
}

impl CallLog {
    /// `session` is the conversation of the user, for a sub-agent too.
    pub fn new(cfg: &Config, data_dir: &Path, session: &str, origin: &'static str) -> Self {
        let profile = cfg
            .model
            .active()
            .filter(|_| cfg.model.provider == ModelProvider::Api);
        let (provider, model) = match profile {
            Some(profile) => (profile.name.clone(), profile.model.clone()),
            None => {
                let file = cfg
                    .model_path
                    .as_deref()
                    .and_then(|path| Path::new(path).file_stem());
                (
                    "local".into(),
                    file.map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
            }
        };
        Self {
            data_dir: data_dir.to_path_buf(),
            session: session.to_string(),
            workspace: cfg.agent.workspace.clone(),
            origin,
            provider,
            model,
            local: cfg.local_model(),
        }
    }

    /// A failure to write never stops the answer.
    pub fn record(&self, call: Call) {
        let mut line = json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "ts": now_ms(),
            "session": self.session,
            "workspace": self.workspace,
            "origin": if call.auxiliary { "auxiliary" } else { self.origin },
            "provider": self.provider,
            "model": self.model,
            "local": self.local,
            "effort": call.effort,
            "duration_ms": call.duration.as_millis() as u64,
            "first_token_ms": call.first_token.map(|wait| wait.as_millis() as u64),
        });
        match call.outcome {
            Ok(usage) => {
                let cached = usage.cached_tokens + usage.cache_write_tokens;
                line["input"] = usage.prompt_tokens.saturating_sub(cached).into();
                line["cache_read"] = usage.cached_tokens.into();
                line["cache_write"] = usage.cache_write_tokens.into();
                line["output"] = usage.completion_tokens.into();
            }
            Err(kind) => line["error"] = kind.into(),
        }
        let _ = self.append(&format!("{line}\n"));
    }

    fn append(&self, line: &str) -> std::io::Result<()> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = self.data_dir.join("calls");
        std::fs::create_dir_all(&dir)?;
        let month = jiff::Zoned::now().strftime("%Y-%m.jsonl").to_string();
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(month))?
            .write_all(line.as_bytes())
    }
}
