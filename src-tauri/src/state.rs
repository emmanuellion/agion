use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::AppHandle;
use tauri::Manager;
use tokio::sync::{oneshot, Mutex, RwLock};

use crate::config::{self, Config};
use crate::server::ServerManager;
use crate::sessions::{self, Message, Session};

/// Previews are shown in old conversations: keep them a month.
const PREVIEW_DAYS: u64 = 30;
const KEPT_LOGS: usize = 10;

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub resource_dir: PathBuf,
    pub sessions_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub models_dir: PathBuf,
    pub settings_file: PathBuf,
    pub audit_log: PathBuf,
}

impl AppPaths {
    pub fn from_app(app: &AppHandle) -> Self {
        #[cfg(feature = "server")]
        let data_dir = crate::remote::data_dir();
        #[cfg(not(feature = "server"))]
        let data_dir = app.path().app_data_dir().unwrap_or_else(|_| {
            dirs::data_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("agion")
        });
        let mut paths = Self::from_data_dir(data_dir);
        paths.resource_dir = app
            .path()
            .resource_dir()
            .unwrap_or_else(|_| paths.data_dir.clone());
        crate::mcp::use_python(crate::tools::python::bundled_in(&paths.resource_dir));
        paths
    }

    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        let resource_dir = data_dir.join("resources");
        Self {
            sessions_dir: data_dir.join("sessions"),
            logs_dir: data_dir.join("logs"),
            models_dir: data_dir.join("models"),
            settings_file: data_dir.join("config.json"),
            audit_log: data_dir.join("audit.jsonl"),
            data_dir,
            resource_dir,
        }
    }

    /// Keeps the data folder from growing forever: previews older than
    /// `PREVIEW_DAYS` and all but the latest `KEPT_LOGS` server logs go.
    pub fn remove_old_files(&self) {
        let cutoff = std::time::SystemTime::now() - Duration::from_secs(PREVIEW_DAYS * 24 * 3600);
        if let Ok(read) = std::fs::read_dir(self.data_dir.join("previews")) {
            for entry in read.flatten() {
                let old = entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .is_ok_and(|modified| modified < cutoff);
                if old {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        let Ok(read) = std::fs::read_dir(&self.logs_dir) else {
            return;
        };
        // Names carry the start time, so sorting by name sorts by age.
        let mut logs: Vec<PathBuf> = read
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("server-") && name.ends_with(".log"))
            })
            .collect();
        logs.sort();
        for path in logs.iter().rev().skip(KEPT_LOGS) {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.sessions_dir)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        std::fs::create_dir_all(&self.models_dir)?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<RwLock<Config>>,
    pub server: Arc<Mutex<ServerManager>>,
    pub sessions: Arc<RwLock<HashMap<String, Session>>>,
    /// Pending approvals: the value of the choice picked, None for a refusal.
    pub approvals: Arc<Mutex<HashMap<String, oneshot::Sender<Option<String>>>>>,
    pub cancels: Arc<Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>>,
    /// Conversations generating now: one run each, several at once.
    pub running: Arc<Mutex<HashSet<String>>>,
    /// What the user wrote to a conversation while it generates, handed to
    /// its run between two steps.
    pub pending: Arc<std::sync::Mutex<HashMap<String, Vec<Message>>>>,
    /// Conversations waiting for the end of a usage limit: the id of the
    /// resume planned for each. A run started before cancels it.
    pub resumes: Arc<Mutex<HashMap<String, u64>>>,
    /// When the interface last said it was alive (ms). The watch reloads the
    /// window when it stops answering.
    pub seen: Arc<std::sync::atomic::AtomicU64>,
    pub paths: AppPaths,
    pub http: reqwest::Client,
    pub sync: Arc<crate::sync::Syncer>,
}

impl AppState {
    pub fn new(app: &AppHandle) -> Self {
        let paths = AppPaths::from_app(app);
        let _ = paths.ensure();
        crate::journal::open(&paths.logs_dir);
        crate::vault::open(&paths.data_dir);
        crate::mcp_oauth::init(&paths.data_dir);
        paths.remove_old_files();

        // A previous run may have been force-quit, leaving llama-server alive.
        crate::server::cleanup_stale_server(&paths);

        let (mut cfg, safe_to_save) = config::load(&paths.settings_file);
        // A distribution zip keeps the .gguf next to the installer. Import it
        // (hard link when possible) so the app is self-contained after first run.
        if let Some(imported) = config::auto_import_model(&paths.models_dir, &mut cfg) {
            crate::note!("modèle importé automatiquement : {}", imported.display());
        }
        if !cfg.agent.workspace.trim().is_empty() {
            let workspace = config::expand_tilde(&cfg.agent.workspace);
            let _ = std::fs::create_dir_all(&workspace);
            cfg.agent.workspace = workspace.to_string_lossy().to_string();
        }
        if !safe_to_save {
            crate::note!("configuration illisible, réglages par défaut sans écraser le fichier");
        } else if let Err(error) = config::save(&paths.settings_file, &cfg) {
            crate::note!("impossible d'enregistrer la configuration : {error}");
        }

        let loaded = sessions::load_all_sync(&paths.sessions_dir);
        let mut map = HashMap::new();
        for mut session in loaded {
            let waited = sessions::take_pending(&paths.sessions_dir, &mut session);
            // Written before each conversation kept its own model.
            let unset = session.choice.is_none() && !session.messages.is_empty();
            if unset {
                session.settle_model(&cfg);
            }
            if waited || unset {
                match tauri::async_runtime::block_on(sessions::save(&paths.sessions_dir, &session))
                {
                    Ok(()) => sessions::drop_pending(&paths.sessions_dir, &session.id, |_| true),
                    Err(error) => {
                        crate::note!("conversation {} non enregistrée : {error}", session.id)
                    }
                }
            }
            map.insert(session.id.clone(), session);
        }

        let http = reqwest::Client::builder()
            .user_agent(format!("Agion/{}", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(900))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let server = ServerManager::new(paths.clone());
        let sync = crate::sync::Syncer::default();
        sync.open(&paths.data_dir);

        Self {
            config: Arc::new(RwLock::new(cfg)),
            server: Arc::new(Mutex::new(server)),
            sessions: Arc::new(RwLock::new(map)),
            approvals: Arc::new(Mutex::new(HashMap::new())),
            cancels: Arc::new(Mutex::new(HashMap::new())),
            running: Arc::new(Mutex::new(HashSet::new())),
            pending: Arc::default(),
            resumes: Arc::default(),
            seen: Arc::new(std::sync::atomic::AtomicU64::new(sessions::now_ms() as u64)),
            paths,
            http,
            sync: Arc::new(sync),
        }
    }

    /// What the synchronisation works on.
    pub fn local(&self) -> crate::sync::Local {
        crate::sync::Local {
            config: self.config.clone(),
            sessions: self.sessions.clone(),
            running: self.running.clone(),
            data_dir: self.paths.data_dir.clone(),
            sessions_dir: self.paths.sessions_dir.clone(),
        }
    }

    pub async fn update_config(&self, mut cfg: Config) -> Result<Config, String> {
        let (voice_was, sync_was) = {
            let cfg = self.config.read().await;
            (cfg.ui.voice, cfg.sync.clone())
        };
        cfg.normalize();
        crate::schedule::rebase(
            &self.config.read().await.scheduled_tasks,
            &mut cfg.scheduled_tasks,
            sessions::now_ms(),
        );
        let workspace = config::expand_tilde(&cfg.agent.workspace);
        std::fs::create_dir_all(&workspace)
            .map_err(|e| format!("impossible de créer l'espace de travail : {e}"))?;
        cfg.agent.workspace = workspace.to_string_lossy().to_string();
        config::save(&self.paths.settings_file, &cfg)
            .map_err(|e| format!("impossible d'enregistrer la configuration : {e}"))?;
        *self.config.write().await = cfg.clone();
        if cfg.sync != sync_was {
            self.sync.wake();
        }
        // The dictation engine only runs while the setting is on.
        if cfg.ui.voice && !voice_was {
            let dir = self.paths.data_dir.clone();
            tauri::async_runtime::spawn_blocking(move || {
                crate::voice::look(&dir);
            });
        } else if !cfg.ui.voice && voice_was {
            crate::voice::stop();
        }
        Ok(cfg)
    }

    pub async fn shutdown(&self) {
        // An answer cut short leaves nothing to keep, and would be waited for.
        if self.running.lock().await.is_empty() {
            crate::kv::leave(self).await;
        }
        self.server.lock().await.stop();
        crate::meaning::stop().await;
        crate::voice::stop();
    }
}

// Setting a folder's date needs a directory handle, which Windows refuses here.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn removes_old_previews_and_extra_logs() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_dir(dir.path().to_path_buf());
        paths.ensure().unwrap();
        let previews = dir.path().join("previews");
        for name in ["ancien", "recent"] {
            std::fs::create_dir_all(previews.join(name)).unwrap();
        }
        let old = std::time::SystemTime::now() - Duration::from_secs(40 * 24 * 3600);
        std::fs::File::open(previews.join("ancien"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        for day in 10..25 {
            std::fs::write(
                paths
                    .logs_dir
                    .join(format!("server-202612{day}-000000-1.log")),
                "",
            )
            .unwrap();
        }

        paths.remove_old_files();

        assert!(!previews.join("ancien").exists());
        assert!(previews.join("recent").exists());
        let logs = std::fs::read_dir(&paths.logs_dir).unwrap().count();
        assert_eq!(logs, KEPT_LOGS);
        assert!(paths.logs_dir.join("server-20261224-000000-1.log").exists());
    }
}
