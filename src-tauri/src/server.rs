use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use tokio::process::{Child, Command};

use crate::config::{self, ServerConfig};
use crate::events::ServerStatus;
use crate::state::{AppPaths, AppState};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
/// Child consoles would flash over the GUI app.
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct ServerManager {
    paths: AppPaths,
    child: Option<Child>,
    status: ServerStatus,
    generation: u64,
    api_key: Option<String>,
    /// Last time the model was started or answering.
    last_used: Instant,
}

/// True when a running server stayed unused long enough to give its memory
/// back. `minutes` at 0 never unloads.
pub fn should_unload(minutes: u32, idle: Duration, state: &str, busy: bool) -> bool {
    minutes > 0
        && !busy
        && state == "running"
        && idle >= Duration::from_secs(u64::from(minutes) * 60)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildPoll {
    Running,
    Exited(Option<i32>),
    Stale,
}

impl ServerManager {
    pub fn new(paths: AppPaths) -> Self {
        Self {
            paths,
            child: None,
            status: ServerStatus::default(),
            generation: 0,
            api_key: None,
            last_used: Instant::now(),
        }
    }

    /// The model is answering, or about to: its idle time starts over.
    pub fn touch(&mut self) {
        self.last_used = Instant::now();
    }

    pub fn idle_for(&self) -> Duration {
        self.last_used.elapsed()
    }

    /// Stops the server to free its memory; the next message starts it again.
    pub fn unload(&mut self) {
        self.stop();
        self.status.unloaded = true;
    }

    pub fn status(&mut self) -> ServerStatus {
        // Une fois prêt, plus rien ne surveille le processus : sa mort se voit ici.
        if self.status.state == "running"
            && matches!(self.poll_child(self.generation), ChildPoll::Exited(_))
        {
            return self.finish(self.generation, Err("llama-server s'est arrêté".into()));
        }
        self.status.clone()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn api_key(&self) -> Option<String> {
        self.api_key.clone()
    }

    pub fn start(
        &mut self,
        app: &AppHandle,
        cfg: &ServerConfig,
        model_path: &str,
    ) -> Result<ServerStatus, String> {
        self.stop();

        let model = config::expand_tilde(model_path);
        if !model.is_file() {
            return Err(format!(
                "model introuvable : {}. Choisis un fichier .gguf dans les réglages.",
                model.display()
            ));
        }
        if model.extension().and_then(|e| e.to_str()) != Some("gguf") {
            return Err("le model doit être un fichier .gguf".into());
        }

        let binary = resolve_binary(app)?;
        let port = choose_port(cfg.port);
        std::fs::create_dir_all(&self.paths.logs_dir)
            .map_err(|e| format!("dossier de journaux : {e}"))?;
        let log_path = self.paths.logs_dir.join(format!(
            "server-{}-{port}.log",
            jiff::Zoned::now().strftime("%Y%m%d-%H%M%S")
        ));
        let log =
            std::fs::File::create(&log_path).map_err(|e| format!("journal de démarrage : {e}"))?;
        let log_err = log
            .try_clone()
            .map_err(|e| format!("journal de démarrage : {e}"))?;

        let token = format!("agion-{}", uuid::Uuid::new_v4().simple());
        let api_key = uuid::Uuid::new_v4().to_string();
        let mut cmd = Command::new(&binary);
        cmd.args(build_args(cfg, &model, port, &token, &api_key))
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err))
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd.spawn().map_err(|e| {
            format!(
                "impossible de lancer llama-server ({}): {e}",
                binary.display()
            )
        })?;
        let pid = child.id();
        self.generation += 1;
        self.child = Some(child);
        self.api_key = Some(api_key);

        self.status = ServerStatus {
            state: "starting".into(),
            port,
            model: Some(model.to_string_lossy().to_string()),
            pid,
            error: None,
            started_at: Some(crate::sessions::now_ms()),
            ctx: cfg.ctx,
            binary: Some(binary.to_string_lossy().to_string()),
            log_path: Some(log_path.to_string_lossy().to_string()),
            unloaded: false,
        };
        self.touch();

        // Lets the next launch clean up this process if the app crashes.
        let pid_file = self.paths.data_dir.join("server.json");
        let payload = json!({
            "pid": pid,
            "port": port,
            "token": token,
            "model": model.to_string_lossy(),
            "started_at": self.status.started_at,
        });
        let _ = std::fs::write(pid_file, payload.to_string());

        Ok(self.status.clone())
    }

    pub fn stop(&mut self) {
        self.generation += 1;
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _ = child.wait().await;
                });
            }
        }
        self.status.state = "stopped".into();
        self.status.pid = None;
        self.status.error = None;
        self.status.unloaded = false;
        self.api_key = None;
        let _ = std::fs::remove_file(self.paths.data_dir.join("server.json"));
    }

    pub fn poll_child(&mut self, generation: u64) -> ChildPoll {
        if generation != self.generation {
            return ChildPoll::Stale;
        }
        match &mut self.child {
            Some(child) => match child.try_wait() {
                Ok(None) => ChildPoll::Running,
                Ok(Some(status)) => ChildPoll::Exited(status.code()),
                Err(_) => ChildPoll::Exited(None),
            },
            None => ChildPoll::Stale,
        }
    }

    pub fn finish(&mut self, generation: u64, result: Result<(), String>) -> ServerStatus {
        if generation != self.generation {
            return self.status.clone();
        }
        match result {
            Ok(()) => {
                let alive = match &mut self.child {
                    Some(child) => matches!(child.try_wait(), Ok(None)),
                    None => false,
                };
                if alive {
                    self.status.state = "running".into();
                    self.status.error = None;
                } else {
                    self.status.state = "error".into();
                    self.status.error = Some("le processus llama-server s'est arrêté".into());
                }
            }
            Err(error) => {
                let tail = self
                    .status
                    .log_path
                    .as_deref()
                    .map(|p| log_tail(Path::new(p), 30))
                    .unwrap_or_default();
                let mut message = error;
                if !tail.trim().is_empty() {
                    message.push_str("\n\nDernières lignes du journal :\n");
                    message.push_str(&tail);
                }
                self.status.state = "error".into();
                self.status.error = Some(message);
                self.status.pid = None;
                self.api_key = None;
                let _ = std::fs::remove_file(self.paths.data_dir.join("server.json"));
                if let Some(mut child) = self.child.take() {
                    let _ = child.start_kill();
                }
            }
        }
        self.status.clone()
    }

    pub fn log_tail(&self, lines: usize) -> String {
        self.status
            .log_path
            .as_deref()
            .map(|p| log_tail(Path::new(p), lines))
            .unwrap_or_default()
    }
}

fn build_args(
    cfg: &ServerConfig,
    model: &Path,
    port: u16,
    alias: &str,
    api_key: &str,
) -> Vec<String> {
    let mut args = vec![
        "-m".to_string(),
        model.to_string_lossy().to_string(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "-c".into(),
        cfg.ctx.to_string(),
        "-np".into(),
        cfg.parallel.to_string(),
        "-ngl".into(),
        cfg.gpu_layers.to_string(),
        "--alias".into(),
        alias.to_string(),
        "--api-key".into(),
        api_key.to_string(),
    ];
    if cfg.threads > 0 {
        args.push("-t".into());
        args.push(cfg.threads.to_string());
    }
    if cfg.flash_attn {
        args.push("-fa".into());
        args.push("1".into());
    }
    if cfg.no_repack {
        args.push("-nr".into());
    }
    if cfg.kv_cache_type != "f16" {
        args.push("-ctk".into());
        args.push(cfg.kv_cache_type.clone());
        args.push("-ctv".into());
        args.push(cfg.kv_cache_type.clone());
    }
    if cfg.lazy_mode {
        args.push("--lazy-mode".into());
        args.push("on".into());
    }
    if !cfg.mmproj.trim().is_empty() {
        args.push("--mmproj".into());
        args.push(cfg.mmproj.trim().to_string());
    }
    for extra in &cfg.extra_args {
        if !extra.trim().is_empty() {
            args.push(extra.clone());
        }
    }
    args
}

fn choose_port(preferred: u16) -> u16 {
    for offset in 0..30u16 {
        let port = preferred.saturating_add(offset);
        if port < 1024 {
            continue;
        }
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    preferred
}

/// The llama-server of `AGION_LLAMA_SERVER`, or the one found by `find_sidecar`.
pub fn resolve_binary(app: &AppHandle) -> Result<PathBuf, String> {
    if let Ok(explicit) = std::env::var("AGION_LLAMA_SERVER") {
        let explicit = explicit.trim();
        if !explicit.is_empty() {
            let path = PathBuf::from(explicit);
            if path.is_file() {
                return Ok(path);
            }
            return Err(format!(
                "AGION_LLAMA_SERVER pointe vers un fichier introuvable : {}",
                path.display()
            ));
        }
    }

    find_sidecar(app, "llama-server").map_err(|dirs| {
        format!(
            "llama-server introuvable. Lance scripts/build-llama.sh (ou .ps1) pour l'empaqueter, ou définis AGION_LLAMA_SERVER. Emplacements essayés : {}",
            dirs.iter()
                .map(|d| d.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

/// Finds a bundled sidecar, a dev build, or one on PATH; else the folders tried.
/// An empty file is the placeholder of a build made without it.
pub fn find_sidecar(app: &AppHandle, base: &str) -> Result<PathBuf, Vec<PathBuf>> {
    let present = |path: &PathBuf| path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0);
    let triple = env!("AGION_TARGET");
    let exe_suffix = if cfg!(windows) { ".exe" } else { "" };
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()));
    let resource_dir = app.path().resource_dir().ok();
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cwd = std::env::current_dir().unwrap_or_else(|_| manifest_dir.clone());

    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        dirs.push(dir.clone());
        dirs.push(dir.join("bin")); // Windows/Tauri layouts
    }
    if let Some(resources) = resource_dir {
        dirs.push(resources.clone());
        dirs.push(resources.join("bin"));
    }
    dirs.push(manifest_dir.join("binaries"));
    dirs.push(cwd.join("src-tauri").join("binaries"));
    dirs.push(cwd.join("binaries"));

    let names = [
        format!("{base}{exe_suffix}"),
        format!("{base}-{triple}{exe_suffix}"),
    ];
    for dir in &dirs {
        for name in &names {
            let candidate = dir.join(name);
            if present(&candidate) {
                return Ok(candidate);
            }
        }
    }

    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in &names {
                let candidate = dir.join(name);
                if present(&candidate) {
                    return Ok(candidate);
                }
            }
        }
    }

    Err(dirs)
}

pub fn log_tail(path: &Path, lines: usize) -> String {
    let Ok(data) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let all: Vec<&str> = data.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

/// Polls /health until the server is ready, the process dies, or the timeout hits.
pub async fn monitor(
    app: AppHandle,
    state: AppState,
    generation: u64,
    port: u16,
    timeout_secs: u64,
    api_key: Option<String>,
) {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let health_url = format!("http://127.0.0.1:{port}/health");
    let result = loop {
        if Instant::now() > deadline {
            break Err(format!(
                "le serveur n'a pas répondu après {timeout_secs}s (model trop lourd ? Essaie --lazy-mode ou un context plus petit)"
            ));
        }
        let mut request = state.http.get(&health_url).timeout(Duration::from_secs(3));
        if let Some(key) = &api_key {
            request = request.bearer_auth(key);
        }
        let healthy = request
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        if healthy {
            break Ok(());
        }
        match state.server.lock().await.poll_child(generation) {
            ChildPoll::Exited(code) => {
                break Err(format!(
                    "llama-server s'est arrêté pendant le démarrage (code {:?})",
                    code
                ))
            }
            ChildPoll::Stale => return,
            ChildPoll::Running => {}
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    };

    let status = {
        let mut server = state.server.lock().await;
        server.finish(generation, result)
    };
    let _ = app.emit("agion://server", &status);
}

/// Unloads the local model once it has stayed unused for the time of the
/// settings. Runs for the life of the app.
pub async fn idle_watch(app: AppHandle, state: AppState) {
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let (minutes, local) = {
            let cfg = state.config.read().await;
            (
                cfg.server.idle_unload_minutes,
                // A sub-agent may be on it while the conversation uses an API.
                cfg.model.provider == crate::config::ModelProvider::Local || cfg.agent.subagents_enabled,
            )
        };
        // A run in progress on the local model keeps it loaded.
        let busy = local && !state.running.lock().await.is_empty();
        let unloaded = {
            let mut server = state.server.lock().await;
            if busy {
                server.touch();
            }
            let status = server.status();
            if should_unload(minutes, server.idle_for(), &status.state, busy) {
                server.unload();
                Some(server.status())
            } else {
                None
            }
        };
        if let Some(status) = unloaded {
            let _ = app.emit("agion://server", &status);
        }
    }
}

/// Kills a llama-server left behind by a crashed/force-quit previous run.
pub fn cleanup_stale_server(paths: &AppPaths) {
    let pid_file = paths.data_dir.join("server.json");
    let Ok(data) = std::fs::read(&pid_file) else {
        return;
    };
    let parsed: serde_json::Value = match serde_json::from_slice(&data) {
        Ok(value) => value,
        Err(_) => {
            let _ = std::fs::remove_file(pid_file);
            return;
        }
    };
    let pid = parsed["pid"].as_u64().unwrap_or(0) as u32;
    let token = parsed["token"].as_str().unwrap_or_default().to_string();
    if pid > 0 && !token.is_empty() {
        if let Some(command) = process_command_line(pid) {
            if command.contains("llama-server") && command.contains(&token) {
                eprintln!("agion: arrêt d'un serveur llama orphelin (pid {pid})");
                terminate_pid(pid);
            }
        }
    }
    let _ = std::fs::remove_file(pid_file);
}

fn process_command_line(pid: u32) -> Option<String> {
    #[cfg(unix)]
    {
        let output = std::process::Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "command="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).to_string())
    }
    #[cfg(windows)]
    {
        let script =
            format!("(Get-CimInstance Win32_Process -Filter \"ProcessId={pid}\").CommandLine");
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).to_string())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        None
    }
}

/// Only the unix `terminate_pid` polls it; Windows uses taskkill /F directly.
#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn terminate_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stderr(Stdio::null())
            .status();
        for _ in 0..10 {
            if !pid_alive(pid) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_unloaded_only_when_running_idle_and_asked_to() {
        let minutes = |n: u64| Duration::from_secs(n * 60);
        assert!(should_unload(15, minutes(15), "running", false));
        assert!(should_unload(15, minutes(40), "running", false));
        // Never, by default.
        assert!(!should_unload(0, minutes(600), "running", false));
        assert!(!should_unload(15, minutes(14), "running", false));
        // A run in progress keeps the model, whatever the clock says.
        assert!(!should_unload(15, minutes(40), "running", true));
        assert!(!should_unload(15, minutes(40), "starting", false));
        assert!(!should_unload(15, minutes(40), "stopped", false));
    }

    #[test]
    fn unloading_is_remembered_until_the_next_stop_or_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let mut server = ServerManager::new(AppPaths {
            data_dir: path.clone(),
            resource_dir: path.clone(),
            sessions_dir: path.clone(),
            logs_dir: path.clone(),
            models_dir: path.clone(),
            settings_file: path.join("settings.json"),
            audit_log: path.join("audit.jsonl"),
        });
        assert!(!server.status().unloaded);
        server.unload();
        let status = server.status();
        assert_eq!((status.state.as_str(), status.unloaded), ("stopped", true));
        // Stopped by hand: the next message must not start it behind the user's back.
        server.stop();
        assert!(!server.status().unloaded);
    }

    #[test]
    fn builds_expected_arguments() {
        let cfg = ServerConfig {
            ctx: 8192,
            parallel: 2,
            gpu_layers: 0,
            threads: 4,
            flash_attn: true,
            no_repack: true,
            kv_cache_type: "q8_0".into(),
            ..ServerConfig::default()
        };
        let args = build_args(
            &cfg,
            Path::new("/tmp/model.gguf"),
            18080,
            "agion-test",
            "secret-test",
        );
        assert_eq!(args[0], "-m");
        assert_eq!(args[1], "/tmp/model.gguf");
        assert!(args.contains(&"-fa".to_string()));
        assert!(args.contains(&"-nr".to_string()));
        assert!(args.contains(&"q8_0".to_string()));
        assert!(args.contains(&"4".to_string()));
        assert!(args.contains(&"agion-test".to_string()));
        assert!(args.contains(&"secret-test".to_string()));
    }

    #[test]
    fn finds_a_free_port() {
        let port = choose_port(18080);
        assert!(port >= 18080);
    }

    #[tokio::test]
    async fn a_dead_server_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut server = ServerManager::new(AppPaths::from_data_dir(dir.path().to_path_buf()));
        let (program, args) = if cfg!(windows) { ("cmd", ["/C", "exit 3"]) } else { ("sh", ["-c", "exit 3"]) };
        let mut child = Command::new(program).args(args).spawn().unwrap();
        child.wait().await.unwrap();
        server.child = Some(child);
        server.status.state = "running".into();

        let status = server.status();
        assert_eq!(status.state, "error");
        assert!(status.error.unwrap().starts_with("llama-server s'est arrêté"));
    }
}
