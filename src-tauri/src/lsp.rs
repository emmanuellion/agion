//! Language servers: started on the first need, then kept, because loading a
//! project takes far longer than answering.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};

use crate::tools::ToolContext;

/// A server that answers nothing for this long is stopped: some take gigabytes.
const IDLE: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, serde::Serialize)]
pub struct LspDiagnostic {
    pub severity: String,
    pub message: String,
    pub line: u64,
    pub character: u64,
    pub end_line: u64,
    pub end_character: u64,
    pub source: String,
}

fn language(path: &Path) -> Option<(&'static str, &'static str, &'static [&'static str])> {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
    {
        "rs" => Some(("rust", "rust-analyzer", &[])),
        "ts" | "tsx" | "js" | "jsx" => {
            Some(("typescript", "typescript-language-server", &["--stdio"]))
        }
        "py" => Some(("python", "pyright-langserver", &["--stdio"])),
        "go" => Some(("go", "gopls", &[])),
        "c" | "h" | "cc" | "cpp" | "hpp" => Some(("cpp", "clangd", &[])),
        _ => None,
    }
}

fn find_program(program: &str) -> Option<String> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        // On Windows npm puts an extensionless sh shim next to the .cmd; it
        // is not executable there.
        #[cfg(not(windows))]
        {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
        #[cfg(windows)]
        {
            let candidate = dir.join(format!("{program}.exe"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
            let candidate = dir.join(format!("{program}.cmd"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
    }
    None
}

async fn read_message(stdout: &mut ChildStdout) -> Result<Value, String> {
    let mut header = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let read = stdout
            .read(&mut byte)
            .await
            .map_err(|e| format!("lecture LSP : {e}"))?;
        if read == 0 {
            return Err("le serveur LSP a fermé le flux".into());
        }
        header.push(byte[0]);
        if header.ends_with(b"\r\n\r\n") {
            break;
        }
        if header.len() > 16_384 {
            return Err("en-tête LSP trop volumineux".into());
        }
    }
    let header = String::from_utf8_lossy(&header);
    let length = header
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length:"))
        .and_then(|value| value.trim().parse::<usize>().ok())
        .ok_or_else(|| "en-tête LSP sans Content-Length".to_string())?;
    let mut body = vec![0u8; length];
    stdout
        .read_exact(&mut body)
        .await
        .map_err(|e| format!("corps LSP incomplet : {e}"))?;
    serde_json::from_slice(&body).map_err(|e| format!("JSON LSP invalide : {e}"))
}

fn severity(value: &Value) -> String {
    match value.as_u64() {
        Some(1) => "error",
        Some(2) => "warning",
        Some(3) => "info",
        _ => "hint",
    }
    .to_string()
}

/// One key per file, however the server writes its URI (rust-analyzer sends
/// `file:///c:/` for `file:///C:/`).
fn file_key(uri: &str) -> String {
    let path = url::Url::parse(uri).ok().and_then(|url| url.to_file_path().ok());
    match path {
        Some(path) if cfg!(windows) => path.to_string_lossy().to_lowercase(),
        Some(path) => path.to_string_lossy().to_string(),
        None => uri.to_string(),
    }
}

fn parse_diagnostics(items: &Value) -> Vec<LspDiagnostic> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let (start, end) = (&item["range"]["start"], &item["range"]["end"]);
            LspDiagnostic {
                severity: severity(&item["severity"]),
                message: item["message"].as_str().unwrap_or("").to_string(),
                line: start["line"].as_u64().unwrap_or(0) + 1,
                character: start["character"].as_u64().unwrap_or(0) + 1,
                end_line: end["line"].as_u64().unwrap_or(0) + 1,
                end_character: end["character"].as_u64().unwrap_or(0) + 1,
                source: item["source"].as_str().unwrap_or("LSP").to_string(),
            }
        })
        .collect()
}

struct State {
    pending: HashMap<u64, oneshot::Sender<Result<Value, String>>>,
    /// Latest diagnostics of each file, and how many times they came.
    published: HashMap<String, (u64, Vec<LspDiagnostic>)>,
    /// Work the server announced and has not finished (indexing).
    busy: HashSet<String>,
    /// It announced or published something at least once.
    active: bool,
    last_activity: Instant,
    closed: bool,
}

pub struct Server {
    pub name: &'static str,
    to_server: mpsc::UnboundedSender<Value>,
    state: Arc<Mutex<State>>,
    next_id: std::sync::atomic::AtomicU64,
    /// Files the server was given: version and text it knows.
    open: tokio::sync::Mutex<HashMap<PathBuf, (i64, String)>>,
    last_used: Mutex<Instant>,
    /// Killed when the server is dropped.
    _child: Child,
}

type Key = (PathBuf, &'static str);

fn table() -> &'static Mutex<HashMap<Key, Arc<Server>>> {
    static SERVERS: OnceLock<Mutex<HashMap<Key, Arc<Server>>>> = OnceLock::new();
    SERVERS.get_or_init(Default::default)
}

fn running(key: &Key) -> Option<Arc<Server>> {
    let mut servers = table().lock().unwrap();
    if servers.get(key).is_some_and(|server| server.state.lock().unwrap().closed) {
        servers.remove(key);
    }
    servers.get(key).cloned()
}

/// Whether a server already looks after this file.
pub fn is_running(ctx: &ToolContext, path: &Path) -> bool {
    language(path).is_some_and(|(_, server, _)| running(&(ctx.workspace.clone(), server)).is_some())
}

/// Whether this file has a language server on this computer.
pub fn is_installed(path: &Path) -> bool {
    language(path).is_some_and(|(_, server, _)| find_program(server).is_some())
}

/// Stops every server, when the app closes.
pub fn stop_all() {
    table().lock().unwrap().clear();
}

/// The server of this file, started when it is not running yet.
pub async fn server_for(ctx: &ToolContext, path: &Path) -> Result<Arc<Server>, String> {
    let (_, name, args) = language(path).ok_or_else(|| {
        "extension non prise en charge par le client LSP (rs, ts, tsx, js, jsx, py, go, c/cpp)".to_string()
    })?;
    let key = (ctx.workspace.clone(), name);
    // Two calls at once must not start two servers.
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = STARTING.lock().await;
    if let Some(server) = running(&key) {
        *server.last_used.lock().unwrap() = Instant::now();
        return Ok(server);
    }
    let program = find_program(name)
        .ok_or_else(|| format!("serveur LSP « {name} » introuvable. Installe-le et ajoute-le au PATH."))?;
    let server = Arc::new(Server::start(ctx, name, &program, args).await?);
    table().lock().unwrap().insert(key.clone(), server.clone());
    let weak = Arc::downgrade(&server);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let Some(server) = weak.upgrade() else { return };
            if server.last_used.lock().unwrap().elapsed() > IDLE {
                table().lock().unwrap().remove(&key);
                return;
            }
        }
    });
    Ok(server)
}

impl Server {
    async fn start(ctx: &ToolContext, name: &'static str, program: &str, args: &[&str]) -> Result<Self, String> {
        let root = url::Url::from_directory_path(&ctx.workspace)
            .map_err(|_| "workspace invalide".to_string())?
            .to_string();
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(&ctx.workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(crate::server::CREATE_NO_WINDOW);
        let mut child = command.spawn().map_err(|e| format!("lancement LSP impossible : {e}"))?;
        let mut stdin = child.stdin.take().ok_or("stdin LSP indisponible")?;
        let mut stdout = child.stdout.take().ok_or("stdout LSP indisponible")?;

        // Reading and writing live in their own tasks: a call given up halfway
        // never leaves half a message behind.
        let (to_server, mut outbox) = mpsc::unbounded_channel::<Value>();
        tokio::spawn(async move {
            while let Some(message) = outbox.recv().await {
                let body = message.to_string();
                let framed = format!("Content-Length: {}\r\n\r\n{body}", body.len());
                if stdin.write_all(framed.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    return;
                }
            }
        });
        let state = Arc::new(Mutex::new(State {
            pending: HashMap::new(),
            published: HashMap::new(),
            busy: HashSet::new(),
            active: false,
            last_activity: Instant::now(),
            closed: false,
        }));
        let (shared, replies) = (state.clone(), to_server.downgrade());
        tokio::spawn(async move {
            while let Ok(message) = read_message(&mut stdout).await {
                if let Some(reply) = shared.lock().unwrap().receive(message) {
                    let Some(outbox) = replies.upgrade() else { break };
                    let _ = outbox.send(reply);
                }
            }
            let mut state = shared.lock().unwrap();
            state.closed = true;
            // Dropping the senders wakes whoever waits.
            state.pending.clear();
        });

        let server = Self {
            name,
            to_server,
            state,
            next_id: 1.into(),
            open: Default::default(),
            last_used: Mutex::new(Instant::now()),
            _child: child,
        };
        let initialize = json!({
            // The server leaves when Agion does, even if Agion crashes.
            "processId": std::process::id(),
            "rootUri": root,
            "capabilities": {
                "window": {"workDoneProgress": true},
                "workspace": {"configuration": true, "workspaceEdit": {"documentChanges": true}},
                "textDocument": {
                    "publishDiagnostics": {},
                    "synchronization": {"didSave": true},
                    "definition": {},
                    "references": {},
                    "rename": {}
                }
            },
            "workspaceFolders": [{"uri": root, "name": "workspace"}]
        });
        server
            .request("initialize", initialize, Duration::from_secs(20))
            .await
            .map_err(|e| format!("le serveur de langage {name} ne démarre pas : {e}"))?;
        server.notify("initialized", json!({}));
        server.state.lock().unwrap().last_activity = Instant::now();
        Ok(server)
    }

    fn notify(&self, method: &str, params: Value) {
        let _ = self.to_server.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    pub async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        *self.last_used.lock().unwrap() = Instant::now();
        let id = self.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut state = self.state.lock().unwrap();
            if state.closed {
                return Err("le serveur s'est arrêté".into());
            }
            state.pending.insert(id, tx);
        }
        let _ = self.to_server.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err("le serveur s'est arrêté".into()),
            Err(_) => {
                self.state.lock().unwrap().pending.remove(&id);
                Err(format!("pas de réponse à {method} en {} s", timeout.as_secs()))
            }
        }
    }

    /// Gives the server the current text of `path` and of the files it already
    /// knows. Returns the file's URI and whether its text is new to the server.
    pub async fn sync(&self, path: &Path) -> Result<(String, bool), String> {
        let read = |path: &Path| std::fs::read_to_string(path).map_err(|e| format!("lecture du fichier impossible : {e}"));
        let uri = |path: &Path| {
            url::Url::from_file_path(path).map(|url| url.to_string()).map_err(|_| "chemin de fichier invalide".to_string())
        };
        let text = read(path)?;
        let mut open = self.open.lock().await;
        let mut changed = false;
        if !open.contains_key(path) {
            let language_id = language(path).map_or("plaintext", |(id, _, _)| id);
            self.notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri(path)?, "languageId": language_id, "version": 1, "text": text}}),
            );
            open.insert(path.to_path_buf(), (1, text));
            changed = true;
        }
        let mut gone = Vec::new();
        for (file, (version, known)) in open.iter_mut() {
            let Ok(text) = read(file) else {
                self.notify("textDocument/didClose", json!({"textDocument": {"uri": uri(file)?}}));
                gone.push(file.clone());
                continue;
            };
            if text == *known {
                continue;
            }
            *version += 1;
            self.notify(
                "textDocument/didChange",
                json!({"textDocument": {"uri": uri(file)?, "version": version}, "contentChanges": [{"text": text}]}),
            );
            self.notify("textDocument/didSave", json!({"textDocument": {"uri": uri(file)?}}));
            *known = text;
            changed |= file == path;
        }
        for file in gone {
            open.remove(&file);
        }
        Ok((uri(path)?, changed))
    }

    /// Waits until the server has nothing more to say, `limit` at most.
    /// Returns false when it is still busy.
    pub async fn settle(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            {
                let state = self.state.lock().unwrap();
                // Before its first word, a server gets longer to start its work.
                let quiet = Duration::from_millis(if state.active { 400 } else { 1_500 });
                if state.closed || (state.busy.is_empty() && state.last_activity.elapsed() > quiet) {
                    return true;
                }
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// The diagnostics of a file for its current text.
    pub async fn check(&self, path: &Path, limit: Duration) -> Result<Vec<LspDiagnostic>, String> {
        let deadline = Instant::now() + limit;
        let left = || deadline.saturating_duration_since(Instant::now());
        let count = |uri: &str| self.state.lock().unwrap().published.get(&file_key(uri)).map_or(0, |(count, _)| *count);
        let before = url::Url::from_file_path(path).map(|uri| count(uri.as_str())).unwrap_or(0);
        let (uri, changed) = self.sync(path).await?;
        let wanted = if changed { before + 1 } else { 1 };
        while count(&uri) < wanted {
            if self.state.lock().unwrap().closed {
                return Err("le serveur s'est arrêté".into());
            }
            if left().is_zero() {
                return Err("diagnostics LSP expirés".into());
            }
            tokio::time::sleep(POLL).await;
        }
        // The first answer is often partial: syntax now, types later.
        self.settle(left()).await;
        let state = self.state.lock().unwrap();
        Ok(state.published.get(&file_key(&uri)).map(|(_, found)| found.clone()).unwrap_or_default())
    }
}

impl State {
    /// Takes in a message; returns what the server expects back, if anything.
    fn receive(&mut self, message: Value) -> Option<Value> {
        let params = &message["params"];
        match (message["method"].as_str(), message.get("id")) {
            (Some(method), Some(id)) => {
                let result = match method {
                    // One answer per section asked: no setting of our own.
                    "workspace/configuration" => {
                        json!(vec![Value::Null; params["items"].as_array().map_or(0, Vec::len)])
                    }
                    "workspace/applyEdit" => json!({"applied": false}),
                    _ => Value::Null,
                };
                return Some(json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
            (Some("textDocument/publishDiagnostics"), None) => {
                let entry = self.published.entry(file_key(params["uri"].as_str().unwrap_or_default())).or_default();
                entry.0 += 1;
                entry.1 = parse_diagnostics(&params["diagnostics"]);
                self.active = true;
                self.last_activity = Instant::now();
            }
            (Some("$/progress"), None) => {
                let token = params["token"].to_string();
                if params["value"]["kind"] == "end" {
                    self.busy.remove(&token);
                } else {
                    self.busy.insert(token);
                }
                self.active = true;
                self.last_activity = Instant::now();
            }
            (None, Some(id)) => {
                if let Some(waiting) = id.as_u64().and_then(|id| self.pending.remove(&id)) {
                    let _ = waiting.send(match message.get("error") {
                        Some(error) => Err(error["message"].as_str().unwrap_or("erreur LSP").to_string()),
                        None => Ok(message["result"].clone()),
                    });
                }
            }
            _ => {}
        }
        None
    }
}

pub async fn diagnostics(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = crate::tools::str_arg(args, "path")?;
    let resolved = ctx.guard.resolve(&raw)?;
    if !resolved.path.is_file() {
        return Err("le fichier LSP n'existe pas".into());
    }
    let server = server_for(ctx, &resolved.path).await?;
    let found = server.check(&resolved.path, Duration::from_secs(45)).await?;
    Ok(json!({
        "path": ctx.guard.pretty(&resolved.path),
        "server": server.name,
        "count": found.len(),
        "diagnostics": found
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            pending: HashMap::new(),
            published: HashMap::new(),
            busy: HashSet::new(),
            active: false,
            last_activity: Instant::now(),
            closed: false,
        }
    }

    #[tokio::test]
    async fn a_real_server_follows_the_edits_of_a_file() {
        // Whichever is installed; none is required to run the tests.
        let cases = [
            ("pyright-langserver", "a.py", "x: int = 'texte'\n", "x: int = 1\n"),
            ("typescript-language-server", "a.ts", "const x: number = 'texte';\n", "const x: number = 1;\n"),
            ("clangd", "a.cpp", "int main() { return inconnu; }\n", "int main() { return 0; }\n"),
        ];
        for (program, file, bad, good) in cases {
            if find_program(program).is_none() {
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let ctx = crate::tools::test_context(&crate::security::canonicalize(dir.path()).unwrap());
            let path = ctx.workspace.join(file);
            std::fs::write(&path, bad).unwrap();
            let args = json!({"path": file});
            let errors = |found: Value| {
                found["diagnostics"].as_array().unwrap().iter().filter(|item| item["severity"] == "error").count()
            };
            assert!(!is_running(&ctx, &path));
            assert_eq!(errors(diagnostics(&ctx, &args).await.unwrap()), 1, "{program}");
            assert!(is_running(&ctx, &path));
            std::fs::write(&path, good).unwrap();
            assert_eq!(errors(diagnostics(&ctx, &args).await.unwrap()), 0, "{program}");
            table().lock().unwrap().remove(&(ctx.workspace.clone(), program));
        }
    }

    #[test]
    fn keeps_the_diagnostics_of_each_file() {
        let (sent, asked, other) = if cfg!(windows) {
            ("file:///c:/p/a.rs", "file:///C:/p/a.rs", "file:///C:/p/b.rs")
        } else {
            ("file:///p/a.rs", "file:///p/a.rs", "file:///p/b.rs")
        };
        let mut state = state();
        state.receive(json!({
            "method": "textDocument/publishDiagnostics",
            "params": {"uri": sent, "diagnostics": [{
                "range": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 8}},
                "severity": 1, "message": "erreur", "source": "rust-analyzer"
            }]}
        }));
        let (count, found) = &state.published[&file_key(asked)];
        assert_eq!((*count, found.len(), found[0].line), (1, 1, 3));
        assert_eq!(found[0].severity, "error");
        assert!(!state.published.contains_key(&file_key(other)));
    }

    /// A server that asks and gets nothing back stops working.
    #[test]
    fn answers_what_the_server_asks() {
        let mut state = state();
        let reply = state
            .receive(json!({"id": 7, "method": "workspace/configuration", "params": {"items": [{}, {}]}}))
            .unwrap();
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["result"], json!([null, null]));
        let progress = |kind: &str| json!({"method": "$/progress", "params": {"token": 1, "value": {"kind": kind}}});
        assert!(state.receive(progress("begin")).is_none());
        assert_eq!(state.busy.len(), 1);
        state.receive(progress("end"));
        assert!(state.busy.is_empty());
    }
}
