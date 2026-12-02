use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::sync::{oneshot, Mutex, RwLock};

use crate::config::{self, Config};
use crate::server::ServerManager;
use crate::sessions::{self, Session};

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
    pub approvals: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    pub cancels: Arc<Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>>,
    /// Session id of the one generation allowed at a time.
    pub running: Arc<Mutex<Option<String>>>,
    pub paths: AppPaths,
    pub http: reqwest::Client,
}

impl AppState {
    pub fn new(app: &AppHandle) -> Self {
        let paths = AppPaths::from_app(app);
        let _ = paths.ensure();

        // A previous run may have been force-quit, leaving llama-server alive.
        crate::server::cleanup_stale_server(&paths);

        let mut cfg = config::load(&paths.settings_file);
        cfg.normalize();
        // A distribution zip keeps the .gguf next to the installer. Import it
        // (hard link when possible) so the app is self-contained after first run.
        if let Some(imported) = config::auto_import_model(&paths.models_dir, &mut cfg) {
            eprintln!(
                "agion: modèle importé automatiquement : {}",
                imported.display()
            );
        }
        if !cfg.agent.workspace.trim().is_empty() {
            let workspace = config::expand_tilde(&cfg.agent.workspace);
            let _ = std::fs::create_dir_all(&workspace);
            cfg.agent.workspace = workspace.to_string_lossy().to_string();
        }
        if let Err(error) = config::save(&paths.settings_file, &cfg) {
            eprintln!("agion: impossible d'enregistrer la configuration : {error}");
        }

        let loaded = sessions::load_all_sync(&paths.sessions_dir);
        let mut map = HashMap::new();
        for session in loaded {
            map.insert(session.id.clone(), session);
        }

        let http = reqwest::Client::builder()
            .user_agent(format!("Agion/{}", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(900))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let server = ServerManager::new(paths.clone());

        Self {
            config: Arc::new(RwLock::new(cfg)),
            server: Arc::new(Mutex::new(server)),
            sessions: Arc::new(RwLock::new(map)),
            approvals: Arc::new(Mutex::new(HashMap::new())),
            cancels: Arc::new(Mutex::new(HashMap::new())),
            running: Arc::new(Mutex::new(None)),
            paths,
            http,
        }
    }

    pub async fn update_config(&self, mut cfg: Config) -> Result<Config, String> {
        cfg.normalize();
        let workspace = config::expand_tilde(&cfg.agent.workspace);
        std::fs::create_dir_all(&workspace)
            .map_err(|e| format!("impossible de créer l'espace de travail : {e}"))?;
        cfg.agent.workspace = workspace.to_string_lossy().to_string();
        config::save(&self.paths.settings_file, &cfg)
            .map_err(|e| format!("impossible d'enregistrer la configuration : {e}"))?;
        *self.config.write().await = cfg.clone();
        Ok(cfg)
    }

    pub async fn shutdown(&self) {
        self.server.lock().await.stop();
    }
}
