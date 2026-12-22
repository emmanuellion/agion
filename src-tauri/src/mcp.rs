//! MCP client: the tools of the servers configured in Settings > Tools,
//! over stdio (one JSON-RPC message per line) or Streamable HTTP.
//!
//! A server starts on first use and stays up until Agion exits or its
//! settings change. Its tools are offered as `mcp__<server>__<tool>`. Its
//! resources are read through two tools Agion adds, and its prompts are
//! offered to the user in the composer.

use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};

use crate::config::McpServer;

const PROTOCOL: &str = "2025-06-18";
/// Version without initialize, tried first on http servers: Google's full tools need it.
const MODERN: &str = "2026-07-28";
/// Questions a server may ask in one tool call before Agion gives up.
const MAX_ROUNDS: usize = 3;
/// First start may download the server (npx, uvx).
const START_TIMEOUT: Duration = Duration::from_secs(90);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
/// Bound of one server in discover, which every run waits for; "Tester" keeps
/// START_TIMEOUT for a first download.
const DISCOVER_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 20 });
/// A server that failed in discover is skipped this long, unless its settings change.
const RETRY_AFTER: Duration = Duration::from_secs(300);
const PREFIX: &str = "mcp__";
const MAX_DESCRIPTION: usize = 1_000;

/// One tool of one server, as the model sees it.
#[derive(Debug, Clone, Serialize)]
pub struct McpTool {
    pub server: String,
    /// Name on the server.
    pub tool: String,
    /// Name given to the model: mcp__<server>__<tool>.
    pub name: String,
    pub description: String,
    #[serde(skip)]
    pub schema: Value,
    /// The server says the tool changes nothing (annotations.readOnlyHint).
    pub read_only: bool,
    #[serde(skip)]
    pub kind: Kind,
}

/// What a call of the tool does on its server.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Kind {
    /// One of the server's own tools.
    #[default]
    Tool,
    /// Added by Agion for a server with resources, which are not tools there.
    ListResources,
    ReadResource,
}

/// A message a server writes for the user, from a few arguments.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpPrompt {
    pub server: String,
    /// Name on the server.
    pub name: String,
    /// Name shown to the user.
    pub title: String,
    pub description: String,
    pub arguments: Vec<PromptArgument>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PromptArgument {
    pub name: String,
    pub description: String,
    pub required: bool,
}

/// Tools offered to the model for one run.
pub type Tools = Arc<Vec<McpTool>>;

/// One answer a server offers to its question: the value sent back and its label.
#[derive(Debug, Clone, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// Shows the user a question a server asks during a call, with the answers it
/// offers; gives back the value picked, None for a refusal.
pub type Ask<'a> = dyn Fn(String, Vec<Choice>) -> BoxFuture<'a, Option<String>> + Send + Sync + 'a;

pub fn is_mcp(name: &str) -> bool {
    name.starts_with(PREFIX)
}

struct Connection {
    /// Settings it was opened with: a change opens a new one.
    signature: String,
    link: Link,
    next_id: u64,
    tools: Option<Vec<McpTool>>,
    /// What the server said it offers when the connection opened; Null when
    /// it said nothing.
    capabilities: Value,
}

enum Link {
    Stdio(Process),
    Http(Http),
}

/// A server Agion started, spoken to over its standard streams.
struct Process {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr: Arc<Mutex<String>>,
}

/// A server reached by its address (Streamable HTTP).
struct Http {
    client: reqwest::Client,
    server: McpServer,
    /// Mcp-Session-Id given by the server at initialize.
    session: Option<String>,
    /// Version agreed at initialize, sent back on every request.
    protocol: Option<String>,
    /// The server forgot the session: open a new connection next time.
    broken: bool,
}

impl Connection {
    fn alive(&mut self) -> bool {
        match &mut self.link {
            Link::Stdio(process) => matches!(process.child.try_wait(), Ok(None)),
            Link::Http(http) => !http.broken,
        }
    }

    fn pid(&self) -> Option<u32> {
        match &self.link {
            Link::Stdio(process) => process.child.id(),
            Link::Http(_) => None,
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // A start cut short by discover's timeout must not leave npx's child behind.
        if matches!(self.link, Link::Stdio(_)) && self.alive() {
            kill(self);
        }
    }
}

type Shared = Arc<tokio::sync::Mutex<Connection>>;
type Guard = tokio::sync::OwnedMutexGuard<Connection>;
type Connections = Mutex<HashMap<String, (Shared, Option<u32>)>>;
type Failures = Mutex<HashMap<String, (String, std::time::Instant, String)>>;

/// Each connection with its PID, kept outside the lock: a call in progress
/// holds the lock, and stop must still be able to end the server.
fn connections() -> &'static Connections {
    static TABLE: OnceLock<Connections> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

fn signature(server: &McpServer) -> String {
    let auth = &server.auth;
    json!([
        server.transport, server.command.trim(), server.args, server.env, server.cwd, server.url.trim(),
        server.headers, auth.kind, auth.token, auth.client_id, auth.client_secret, auth.scopes, auth.issuer
    ])
    .to_string()
}

/// Model-safe name: letters, digits, _ and -, 64 characters at most.
fn exposed_name(server: &str, tool: &str) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
            .collect()
    };
    let name = format!("{PREFIX}{}__{}", clean(server), clean(tool));
    name.chars().take(64).collect()
}

/// Interpreter shipped with Agion, for servers started with `python`.
static PYTHON: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Tells where the shipped Python is, once at startup.
pub fn use_python(path: Option<PathBuf>) {
    if let Some(path) = path {
        let _ = PYTHON.set(path);
    }
}

fn on_path(program: &str) -> bool {
    let names = if cfg!(windows) { vec![format!("{program}.exe")] } else { vec![program.to_string()] };
    std::env::var_os("PATH").is_some_and(|dirs| {
        std::env::split_paths(&dirs).any(|dir| names.iter().any(|name| dir.join(name).is_file()))
    })
}

/// Finds `npx` as `npx.cmd` on Windows, where spawning needs the extension.
/// `python` is missing from macOS, which has only `python3`: a server written
/// for it runs with the Python shipped with Agion, or else with `python3`.
fn resolve_program(program: &str) -> PathBuf {
    if matches!(program, "python" | "python3") && !on_path(program) {
        if let Some(python) = PYTHON.get() {
            return python.clone();
        }
        if program == "python" && on_path("python3") {
            return PathBuf::from("python3");
        }
    }
    let path = PathBuf::from(program);
    if cfg!(windows) && path.extension().is_none() && path.components().count() == 1 {
        let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        if let Some(dirs) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&dirs) {
                for extension in extensions.split(';').filter(|e| !e.is_empty()) {
                    let candidate = dir.join(format!("{program}{}", extension.to_ascii_lowercase()));
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
    }
    path
}

fn stderr_tail(process: &Process) -> String {
    let text = process.stderr.lock().unwrap();
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(600)).collect::<String>().trim().to_string()
}

fn server_command(server: &McpServer) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(resolve_program(server.command.trim()));
    // Agion's fallback API key stays out, unless the server's settings name it.
    cmd.args(&server.args)
        .env_remove("AGION_API_KEY")
        .envs(&server.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !server.cwd.is_empty() {
        cmd.current_dir(&server.cwd);
    }
    #[cfg(windows)]
    cmd.creation_flags(crate::server::CREATE_NO_WINDOW);
    // Own process group, so kill_tree also ends what npx or uvx started.
    #[cfg(unix)]
    cmd.process_group(0);
    cmd
}

async fn open(server: &McpServer) -> Result<Connection, String> {
    if server.is_http() {
        return open_http(server).await;
    }
    open_stdio(server).await
}

async fn open_stdio(server: &McpServer) -> Result<Connection, String> {
    let command = server.command.trim();
    if command.is_empty() {
        return Err("commande du serveur vide".into());
    }
    let mut child = server_command(server)
        .spawn()
        .map_err(|e| format!("impossible de lancer « {command} » : {e}"))?;
    let stdin = child.stdin.take().ok_or("entrée du serveur indisponible")?;
    let stdout = BufReader::new(child.stdout.take().ok_or("sortie du serveur indisponible")?);
    let stderr = collect_stderr(&mut child);
    let mut conn = Connection {
        signature: signature(server),
        link: Link::Stdio(Process { child, stdin, stdout, stderr }),
        next_id: 1,
        tools: None,
        capabilities: Value::Null,
    };
    match request(&mut conn, "initialize", initialize_params(), START_TIMEOUT).await {
        Ok(result) => conn.capabilities = result["capabilities"].clone(),
        Err(error) => {
            let detail = match &conn.link {
                Link::Stdio(process) => stderr_tail(process),
                Link::Http(_) => String::new(),
            };
            kill(&mut conn);
            return Err(if detail.is_empty() { error } else { format!("{error} — {detail}") });
        }
    }
    notify(&mut conn, "notifications/initialized").await?;
    Ok(conn)
}

/// The last few thousand characters the server wrote to its stderr.
fn collect_stderr(child: &mut Child) -> Arc<Mutex<String>> {
    let stderr = Arc::new(Mutex::new(String::new()));
    if let Some(mut pipe) = child.stderr.take() {
        let sink = stderr.clone();
        tokio::spawn(async move {
            let mut buffer = [0u8; 2048];
            while let Ok(n) = pipe.read(&mut buffer).await {
                if n == 0 {
                    break;
                }
                keep_tail(&mut sink.lock().unwrap(), &String::from_utf8_lossy(&buffer[..n]));
            }
        });
    }
    stderr
}

/// Appends `more` to `text`, cut back to its last 4 000 bytes past 8 000.
fn keep_tail(text: &mut String, more: &str) {
    text.push_str(more);
    if text.len() > 8_000 {
        let cut = text.len() - 4_000;
        let cut = (cut..text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(cut);
        text.drain(..cut);
    }
}

fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL,
        "capabilities": {},
        "clientInfo": {"name": "agion", "version": env!("CARGO_PKG_VERSION")}
    })
}

async fn open_http(server: &McpServer) -> Result<Connection, String> {
    let url = server.url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("adresse du serveur invalide : elle doit commencer par https://".into());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("client HTTP : {e}"))?;
    let mut conn = Connection {
        signature: signature(server),
        link: Link::Http(Http { client, server: server.clone(), session: None, protocol: Some(MODERN.into()), broken: false }),
        next_id: 1,
        tools: None,
        capabilities: Value::Null,
    };
    // A server of the 2026-07-28 version answers server/discover; older ones refuse it.
    if let Ok(found) = request(&mut conn, "server/discover", json!({}), LIST_TIMEOUT).await {
        conn.capabilities = found["capabilities"].clone();
        return Ok(conn);
    }
    let id = conn.next_id;
    conn.next_id += 1;
    let Link::Http(http) = &mut conn.link else { unreachable!() };
    http.protocol = None;
    http.session = None;
    let message = json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": initialize_params()});
    let answer = tokio::time::timeout(START_TIMEOUT, http_exchange(http, &message, id, &mut conn.tools))
        .await
        .map_err(|_| format!("pas de réponse à initialize après {} s", START_TIMEOUT.as_secs()))??;
    match answer {
        Ok(result) => {
            http.protocol = Some(result["protocolVersion"].as_str().unwrap_or(PROTOCOL).to_string());
            conn.capabilities = result["capabilities"].clone();
            notify(&mut conn, "notifications/initialized").await?;
        }
        // Stateless servers (Google Workspace) answer without a session: carry on.
        Err(error) => eprintln!("agion: MCP {} sans initialize : {error}", server.name),
    }
    Ok(conn)
}

/// Reply to a request the server sends us: only ping and roots are known.
/// A changed tool list makes the cached one stale.
fn reply_to(message: &Value, tools: &mut Option<Vec<McpTool>>) -> Option<Value> {
    let asked = message.get("method").and_then(Value::as_str)?;
    if asked == "notifications/tools/list_changed" {
        *tools = None;
    }
    let their_id = message.get("id")?;
    Some(match asked {
        "ping" => json!({"jsonrpc": "2.0", "id": their_id, "result": {}}),
        "roots/list" => json!({"jsonrpc": "2.0", "id": their_id, "result": {"roots": []}}),
        _ => json!({"jsonrpc": "2.0", "id": their_id, "error": {"code": -32601, "message": "non pris en charge par Agion"}}),
    })
}

/// The result of a response, or the error the server gave.
fn outcome(message: &Value) -> Result<Value, String> {
    match message.get("error") {
        Some(error) => Err(error["message"].as_str().unwrap_or("erreur inconnue").to_string()),
        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
    }
}

async fn send(process: &mut Process, message: &Value) -> Result<(), String> {
    let mut line = message.to_string();
    line.push('\n');
    process
        .stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("le serveur ne répond plus : {e}"))?;
    process.stdin.flush().await.map_err(|e| format!("le serveur ne répond plus : {e}"))
}

async fn notify(conn: &mut Connection, method: &str) -> Result<(), String> {
    let message = json!({"jsonrpc": "2.0", "method": method});
    match &mut conn.link {
        Link::Stdio(process) => send(process, &message).await,
        Link::Http(http) => http_post(http, &message).await.map(|_| ()),
    }
}

/// Sends a request and waits for its answer. Requests from the server get a
/// minimal reply; logs and notifications are skipped.
async fn request(
    conn: &mut Connection,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let id = conn.next_id;
    conn.next_id += 1;
    let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    let answer = match &mut conn.link {
        Link::Stdio(process) => tokio::time::timeout(timeout, stdio_exchange(process, &message, id, &mut conn.tools)).await,
        Link::Http(http) => tokio::time::timeout(timeout, http_exchange(http, &message, id, &mut conn.tools)).await,
    };
    answer
        .map_err(|_| format!("pas de réponse à {method} après {} s", timeout.as_secs()))??
        .map_err(|error| format!("le serveur a refusé {method} : {error}"))
}

/// Outer error: the exchange failed. Inner: the server answered with an error.
type Exchange = Result<Result<Value, String>, String>;

async fn stdio_exchange(process: &mut Process, message: &Value, id: u64, tools: &mut Option<Vec<McpTool>>) -> Exchange {
    send(process, message).await?;
    let mut line = String::new();
    loop {
        line.clear();
        let n = process
            .stdout
            .read_line(&mut line)
            .await
            .map_err(|e| format!("lecture impossible : {e}"))?;
        if n == 0 {
            return Err("le serveur s'est arrêté".to_string());
        }
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if message.get("method").is_some() {
            if let Some(reply) = reply_to(&message, tools) {
                send(process, &reply).await?;
            }
            continue;
        }
        if message.get("id").and_then(Value::as_u64) == Some(id) {
            return Ok(outcome(&message));
        }
    }
}

/// One POST to an http server, with its session, version and credentials.
async fn http_post(http: &mut Http, message: &Value) -> Result<reqwest::Response, String> {
    let request = http_request(http, message).await?;
    let response = request.send().await.map_err(|e| format!("serveur injoignable : {e}"))?;
    if let Some(session) = response.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        http.session = Some(session.to_string());
    }
    checked(http, response).await
}

/// The POST of `message`, with the server's headers, session, version and credentials.
async fn http_request(http: &Http, message: &Value) -> Result<reqwest::RequestBuilder, String> {
    let server = &http.server;
    let mut request = http
        .client
        .post(server.url.trim())
        .header(reqwest::header::ACCEPT, "application/json, text/event-stream");
    request = if http.protocol.as_deref() == Some(MODERN) {
        stamped(request, message)
    } else {
        request.json(message)
    };
    for (name, value) in &server.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    if let Some(session) = &http.session {
        request = request.header("Mcp-Session-Id", session);
    }
    if let Some(protocol) = &http.protocol {
        request = request.header("MCP-Protocol-Version", protocol);
    }
    match server.auth.kind.as_str() {
        "bearer" if !server.auth.token.trim().is_empty() => {
            request = request.bearer_auth(server.auth.token.trim());
        }
        "oauth" => {
            if let Some(token) = crate::mcp_oauth::access_token(server, &http.client).await? {
                request = request.bearer_auth(token);
            }
        }
        _ => {}
    }
    Ok(request)
}

/// A request of the 2026-07-28 version: without initialize, each one carries
/// the version, client and capabilities, and names its method in the headers.
fn stamped(request: reqwest::RequestBuilder, message: &Value) -> reqwest::RequestBuilder {
    let Some(method) = message["method"].as_str() else {
        return request.json(message);
    };
    let mut message = message.clone();
    message["params"]["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientInfo": {"name": "agion", "version": env!("CARGO_PKG_VERSION")},
        "io.modelcontextprotocol/clientCapabilities": {"elicitation": {"form": {}}}
    });
    let mut request = request.header("Mcp-Method", method);
    if let Some(name) = message["params"]["name"].as_str().filter(|_| method == "tools/call") {
        request = request.header("Mcp-Name", name);
    }
    request.json(&message)
}

/// The response if the server accepted the request, else why not. A 404 on a
/// session marks the link broken.
async fn checked(http: &mut Http, response: reqwest::Response) -> Result<reqwest::Response, String> {
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(auth_refused(&http.server, status));
    }
    if status == reqwest::StatusCode::NOT_FOUND && http.session.is_some() {
        http.broken = true;
        return Err("session MCP expirée : elle sera rouverte au prochain appel".into());
    }
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let body: String = body.chars().take(300).collect();
        return Err(format!("le serveur a répondu {status} : {}", body.trim()));
    }
    Ok(response)
}

fn auth_refused(server: &McpServer, status: reqwest::StatusCode) -> String {
    match server.auth.kind.as_str() {
        "oauth" => format!(
            "connexion requise ({status}) : clique sur « Se connecter » pour {} dans Réglages > Outils > Serveurs MCP",
            server.name
        ),
        "bearer" => format!("jeton refusé ({status}) : vérifie le jeton de {} dans les réglages", server.name),
        _ => format!("ce serveur demande une connexion ({status}) : choisis une authentification dans les réglages"),
    }
}

/// Sends a request over HTTP and reads its answer, as JSON or as a stream of
/// server-sent events.
async fn http_exchange(http: &mut Http, message: &Value, id: u64, tools: &mut Option<Vec<McpTool>>) -> Exchange {
    let response = http_post(http, message).await?;
    let is_stream = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/event-stream"));
    if !is_stream {
        return json_answer(response, id).await;
    }
    let mut stream = response.bytes_stream();
    // Bytes: a chunk can end inside a character or between \r and \n.
    let mut buffer: Vec<u8> = Vec::new();
    while let Some(chunk) = futures_util::StreamExt::next(&mut stream).await {
        buffer.extend_from_slice(&chunk.map_err(|e| format!("flux interrompu : {e}"))?);
        while let Some(end) = event_end(&buffer) {
            let event: Vec<u8> = buffer.drain(..end).collect();
            let Some(message) = event_message(&String::from_utf8_lossy(&event).replace("\r\n", "\n")) else {
                continue;
            };
            if message.get("method").is_some() {
                if let Some(reply) = reply_to(&message, tools) {
                    http_post(http, &reply).await?;
                }
                continue;
            }
            if message.get("id").and_then(Value::as_u64) == Some(id) {
                return Ok(outcome(&message));
            }
        }
    }
    Err("le flux s'est terminé sans réponse".into())
}

/// Length of the first complete event in `buffer`, up to its blank line.
fn event_end(buffer: &[u8]) -> Option<usize> {
    let lf = buffer.windows(2).position(|w| w == b"\n\n").map(|at| at + 2);
    let crlf = buffer.windows(4).position(|w| w == b"\r\n\r\n").map(|at| at + 4);
    lf.into_iter().chain(crlf).min()
}

/// The answer to request `id` in a JSON body, alone or in a batch.
async fn json_answer(response: reqwest::Response, id: u64) -> Exchange {
    let body: Value = response.json().await.map_err(|e| format!("réponse illisible : {e}"))?;
    let found = match &body {
        Value::Array(items) => items.iter().find(|item| item["id"].as_u64() == Some(id)).cloned(),
        other => Some(other.clone()),
    };
    Ok(outcome(&found.ok_or("réponse sans résultat")?))
}

/// The JSON message in the data lines of one server-sent event.
fn event_message(event: &str) -> Option<Value> {
    let data: Vec<&str> = event
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|data| data.strip_prefix(' ').unwrap_or(data))
        .collect();
    serde_json::from_str::<Value>(&data.join("\n")).ok()
}

fn kill(conn: &mut Connection) {
    if let Link::Stdio(process) = &mut conn.link {
        // npx and uvx start the real server as a child: stop the whole tree.
        if let Some(pid) = process.child.id() {
            crate::sandbox::kill_tree(pid);
        }
        let _ = process.child.start_kill();
    }
}

/// Ends a connection taken out of the table, by its PID when a call holds it.
fn end((shared, pid): (Shared, Option<u32>)) {
    match shared.try_lock() {
        Ok(mut conn) => kill(&mut conn),
        Err(_) => {
            if let Some(pid) = pid {
                crate::sandbox::kill_tree(pid);
            }
        }
    }
}

/// The running connection of a server, started or restarted when needed,
/// returned locked so stop and discover cannot end it under the caller.
async fn connection(server: &McpServer) -> Result<Guard, String> {
    let existing = connections().lock().unwrap().get(&server.name).map(|(shared, _)| shared.clone());
    if let Some(shared) = existing {
        let mut conn = shared.clone().lock_owned().await;
        let alive = conn.alive();
        // Still in the table: stop or discover did not end it while we waited.
        let listed = connections()
            .lock()
            .unwrap()
            .get(&server.name)
            .is_some_and(|(current, _)| Arc::ptr_eq(current, &shared));
        if alive && listed && conn.signature == signature(server) {
            return Ok(conn);
        }
        kill(&mut conn);
    }
    let conn = open(server).await?;
    let pid = conn.pid();
    let shared = Arc::new(tokio::sync::Mutex::new(conn));
    let guard = shared.clone().lock_owned().await;
    connections().lock().unwrap().insert(server.name.clone(), (shared, pid));
    Ok(guard)
}

/// Whether the server said it offers `what` (resources, prompts). One that
/// said nothing at all is not asked: it would cost every run a refusal.
fn offers(conn: &Connection, what: &str) -> bool {
    conn.capabilities.get(what).is_some()
}

/// Every entry of a list a server gives page by page; `key` names the array
/// of each page.
async fn pages(conn: &mut Connection, method: &str, key: &str) -> Result<Vec<Value>, String> {
    let mut entries = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..20 {
        let params = match &cursor {
            Some(cursor) => json!({"cursor": cursor}),
            None => json!({}),
        };
        let mut page = request(conn, method, params, LIST_TIMEOUT).await?;
        if let Some(found) = page[key].as_array_mut() {
            entries.append(found);
        }
        cursor = page["nextCursor"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    Ok(entries)
}

/// Tools of one server, listed once per connection and again after the
/// server says they changed.
pub async fn list_tools(server: &McpServer) -> Result<Vec<McpTool>, String> {
    let mut conn = connection(server).await?;
    if let Some(tools) = &conn.tools {
        return Ok(tools.clone());
    }
    let listed = match pages(&mut conn, "tools/list", "tools").await {
        Ok(listed) => listed,
        // A server of resources or prompts alone has no tool to list, and said so.
        Err(_) if !offers(&conn, "tools") && (offers(&conn, "resources") || offers(&conn, "prompts")) => Vec::new(),
        Err(error) => return Err(error),
    };
    let mut tools = Vec::new();
    for tool in &listed {
        let Some(name) = tool["name"].as_str() else {
            continue;
        };
        let mut schema = tool["inputSchema"].clone();
        if !schema.is_object() {
            schema = json!({});
        }
        schema["type"] = json!("object");
        if !schema["properties"].is_object() {
            schema["properties"] = json!({});
        }
        let description: String = tool["description"]
            .as_str()
            .unwrap_or(name)
            .chars()
            .take(MAX_DESCRIPTION)
            .collect();
        tools.push(McpTool {
            server: server.name.clone(),
            tool: name.to_string(),
            name: exposed_name(&server.name, name),
            description,
            schema,
            read_only: tool["annotations"]["readOnlyHint"].as_bool() == Some(true),
            kind: Kind::Tool,
        });
    }
    if offers(&conn, "resources") {
        for extra in resource_tools(&server.name) {
            // A tool of the server with the same name keeps it.
            if !tools.iter().any(|known| known.name == extra.name) {
                tools.push(extra);
            }
        }
    }
    conn.tools = Some(tools.clone());
    failures().lock().unwrap().remove(&server.name);
    Ok(tools)
}

/// The two tools Agion adds for a server with resources: the model lists
/// them, then reads the one it needs.
fn resource_tools(server: &str) -> [McpTool; 2] {
    let tool = |kind, tool: &str, description: &str, schema: Value| McpTool {
        server: server.to_string(),
        tool: tool.to_string(),
        name: exposed_name(server, tool),
        description: description.to_string(),
        schema,
        read_only: true,
        kind,
    };
    [
        tool(
            Kind::ListResources,
            "list_resources",
            "Liste les ressources que ce serveur met à disposition (documents, fiches, fichiers) avec leur uri, et les modèles d'uri de celles qu'il construit à la demande.",
            json!({"type": "object", "properties": {}}),
        ),
        tool(
            Kind::ReadResource,
            "read_resource",
            "Lit une ressource de ce serveur par son uri, prise dans list_resources ou construite à partir d'un de ses modèles.",
            json!({
                "type": "object",
                "properties": {"uri": {"type": "string", "description": "uri exacte de la ressource"}},
                "required": ["uri"]
            }),
        ),
    ]
}

/// The fields of a listed entry the model needs, without the absent ones.
fn brief(entry: &Value, fields: &[&str]) -> Value {
    let kept = fields.iter().filter_map(|field| {
        let text = entry[*field].as_str().filter(|text| !text.is_empty())?;
        Some((field.to_string(), json!(text)))
    });
    Value::Object(kept.collect())
}

/// Resources of a server, and the uri templates of the ones it builds on demand.
async fn list_resources(conn: &mut Connection) -> Result<Value, String> {
    let resources = pages(conn, "resources/list", "resources").await?;
    // Templates are optional: a server without any refuses the method.
    let templates = pages(conn, "resources/templates/list", "resourceTemplates").await.unwrap_or_default();
    let resources: Vec<Value> =
        resources.iter().map(|entry| brief(entry, &["uri", "name", "description", "mimeType"])).collect();
    let templates: Vec<Value> =
        templates.iter().map(|entry| brief(entry, &["uriTemplate", "name", "description", "mimeType"])).collect();
    Ok(json!({"resources": resources, "templates": templates}))
}

/// The text of one resource. Binary content is named, not shown.
async fn read_resource(conn: &mut Connection, args: &Value) -> Result<Value, String> {
    let uri = args["uri"].as_str().map(str::trim).filter(|uri| !uri.is_empty()).ok_or("uri manquante")?;
    let result = request(conn, "resources/read", json!({"uri": uri}), CALL_TIMEOUT).await?;
    let parts: Vec<String> = result["contents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|part| match part["text"].as_str() {
            Some(text) => text.to_string(),
            None => format!("[contenu binaire {} non affiché]", part["mimeType"].as_str().unwrap_or("inconnu")),
        })
        .collect();
    Ok(json!({"uri": uri, "content": parts.join("\n")}))
}

/// Prompts of one server, behind the same gate as its tools: signed in, not
/// just failed, started within discover's bound.
async fn prompts_of(server: &McpServer) -> Result<Vec<McpPrompt>, String> {
    discover_one(server).await?;
    let mut conn = connection(server).await?;
    if !offers(&conn, "prompts") {
        return Ok(Vec::new());
    }
    let listed = pages(&mut conn, "prompts/list", "prompts")
        .await
        .map_err(|error| format!("serveur MCP « {} » : {error}", server.name))?;
    let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_string();
    let prompts = listed.iter().filter_map(|prompt| {
        let name = prompt["name"].as_str().filter(|name| !name.is_empty())?;
        let title = Some(text(&prompt["title"])).filter(|title| !title.is_empty());
        Some(McpPrompt {
            server: server.name.clone(),
            name: name.to_string(),
            title: title.unwrap_or_else(|| name.to_string()),
            description: text(&prompt["description"]).chars().take(MAX_DESCRIPTION).collect(),
            arguments: prompt["arguments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|argument| {
                    Some(PromptArgument {
                        name: argument["name"].as_str().filter(|name| !name.is_empty())?.to_string(),
                        description: text(&argument["description"]),
                        required: argument["required"].as_bool() == Some(true),
                    })
                })
                .collect(),
        })
    });
    Ok(prompts.collect())
}

/// What every server gave, and the errors of the servers that failed.
fn gather<T>(results: Vec<Result<Vec<T>, String>>) -> (Vec<T>, Vec<String>) {
    let mut found = Vec::new();
    let mut errors = Vec::new();
    for result in results {
        match result {
            Ok(items) => found.extend(items),
            Err(error) => errors.push(error),
        }
    }
    (found, errors)
}

fn enabled(servers: &[McpServer]) -> impl Iterator<Item = &McpServer> {
    servers.iter().filter(|server| server.enabled && !server.name.trim().is_empty())
}

/// The server of that name, if the settings have it switched on.
fn enabled_server<'a>(servers: &'a [McpServer], name: &str) -> Result<&'a McpServer, String> {
    servers
        .iter()
        .find(|known| known.enabled && known.name == name)
        .ok_or_else(|| format!("serveur MCP « {name} » absent des réglages"))
}

/// Prompts of every enabled server. A server that fails is left out and
/// named in the returned errors, like its tools.
pub async fn list_prompts(servers: &[McpServer]) -> (Vec<McpPrompt>, Vec<String>) {
    gather(futures_util::future::join_all(enabled(servers).map(prompts_of)).await)
}

/// A resource a server offers, as the user picks it to join it to a message.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpResource {
    pub server: String,
    pub uri: String,
    /// Shown in the list: its title, else its name, else its uri.
    pub title: String,
    pub description: String,
}

/// Resources of one server, behind the same gate as its tools and prompts.
async fn resources_of(server: &McpServer) -> Result<Vec<McpResource>, String> {
    discover_one(server).await?;
    let mut conn = connection(server).await?;
    if !offers(&conn, "resources") {
        return Ok(Vec::new());
    }
    let listed = pages(&mut conn, "resources/list", "resources")
        .await
        .map_err(|error| format!("serveur MCP « {} » : {error}", server.name))?;
    let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_string();
    let resources = listed.iter().filter_map(|resource| {
        let uri = resource["uri"].as_str().filter(|uri| !uri.is_empty())?;
        let title = [text(&resource["title"]), text(&resource["name"])]
            .into_iter()
            .find(|title| !title.is_empty());
        Some(McpResource {
            server: server.name.clone(),
            uri: uri.to_string(),
            title: title.unwrap_or_else(|| uri.to_string()),
            description: text(&resource["description"]).chars().take(MAX_DESCRIPTION).collect(),
        })
    });
    Ok(resources.collect())
}

/// Resources of every enabled server, for the user to pick from. The ones a
/// server builds on demand from a template need an uri only the model writes:
/// they stay with its tools.
pub async fn list_user_resources(servers: &[McpServer]) -> (Vec<McpResource>, Vec<String>) {
    gather(futures_util::future::join_all(enabled(servers).map(resources_of)).await)
}

/// A resource read for the user, as a file to join to a message: its name
/// and its bytes. Text parts are joined; without text, the first binary part
/// is taken as it is.
pub async fn fetch_resource(
    servers: &[McpServer],
    server: &str,
    uri: &str,
    title: &str,
) -> Result<(String, Vec<u8>), String> {
    use base64::Engine as _;
    let server = enabled_server(servers, server)?;
    let mut conn = connection(server).await?;
    let result = request(&mut conn, "resources/read", json!({"uri": uri}), CALL_TIMEOUT).await?;
    let parts: Vec<&Value> = result["contents"].as_array().into_iter().flatten().collect();
    let mime = |part: &Value| part["mimeType"].as_str().unwrap_or_default().to_string();
    if let Some(first) = parts.iter().find(|part| part["text"].is_string()) {
        let texts: Vec<&str> = parts.iter().filter_map(|part| part["text"].as_str()).collect();
        // A text without a type is still a text.
        let kind = Some(mime(first)).filter(|kind| !kind.is_empty()).unwrap_or("text/plain".into());
        return Ok((resource_file_name(title, &kind), texts.join("\n\n").into_bytes()));
    }
    let Some(binary) = parts.iter().find(|part| part["blob"].is_string()) else {
        return Err("cette ressource est vide".into());
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(binary["blob"].as_str().unwrap_or_default().trim())
        .map_err(|_| "contenu de la ressource illisible".to_string())?;
    Ok((resource_file_name(title, &mime(binary)), bytes))
}

/// A file name for a resource: its title, with the extension of its type
/// when it has none, so that the agent knows how to read the file.
fn resource_file_name(title: &str, mime: &str) -> String {
    let name = title.trim();
    let named = std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.chars().all(|c| c.is_ascii_alphabetic()));
    if named {
        return name.to_string();
    }
    let extension = match mime.split(';').next().unwrap_or_default().trim() {
        "text/markdown" => "md",
        "text/html" => "html",
        "text/csv" => "csv",
        "application/json" => "json",
        "application/pdf" => "pdf",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        other if other.starts_with("text/") => "txt",
        _ => "bin",
    };
    format!("{name}.{extension}")
}

/// The text of a prompt, written by its server from the user's arguments.
pub async fn get_prompt(
    servers: &[McpServer],
    server: &str,
    name: &str,
    arguments: &BTreeMap<String, String>,
) -> Result<String, String> {
    let server = enabled_server(servers, server)?;
    let mut conn = connection(server).await?;
    let params = json!({"name": name, "arguments": arguments});
    let result = request(&mut conn, "prompts/get", params, LIST_TIMEOUT).await?;
    let text = prompt_text(&result);
    if text.is_empty() {
        return Err("ce prompt ne contient aucun texte".into());
    }
    Ok(text)
}

/// The messages of a prompt as one text. The user reads it in the composer
/// and sends it under their own name, so the roles are not kept.
fn prompt_text(result: &Value) -> String {
    let texts = result["messages"].as_array().into_iter().flatten().filter_map(|message| {
        let content = &message["content"];
        let text = match content["type"].as_str() {
            Some("text") => content["text"].as_str(),
            Some("resource") => content["resource"]["text"].as_str(),
            _ => None,
        };
        text.map(str::trim).filter(|text| !text.is_empty())
    });
    texts.collect::<Vec<_>>().join("\n\n")
}

/// Last discover failure of each server: its signature, when, and why.
fn failures() -> &'static Failures {
    static TABLE: OnceLock<Failures> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

/// list_tools within DISCOVER_TIMEOUT, skipping a server that just failed:
/// otherwise a hung server would cost every run the full wait.
async fn discover_one(server: &McpServer) -> Result<Vec<McpTool>, String> {
    // Not signed in: its tools would cost context and fail when called.
    if server.is_http() {
        let missing = match server.auth.kind.as_str() {
            "oauth" => crate::mcp_oauth::tokens(server).is_none(),
            "bearer" => server.auth.token.trim().is_empty(),
            _ => false,
        };
        if missing {
            return Err(format!(
                "serveur MCP « {} » ignoré : connexion requise dans Réglages > Outils > Serveurs MCP",
                server.name
            ));
        }
    }
    let signature = signature(server);
    if let Some((_, _, error)) = failures()
        .lock()
        .unwrap()
        .get(&server.name)
        .filter(|(known, when, _)| *known == signature && when.elapsed() < RETRY_AFTER)
    {
        return Err(format!("serveur MCP « {} » ignoré : échec récent ({error})", server.name));
    }
    let error = match tokio::time::timeout(DISCOVER_TIMEOUT, list_tools(server)).await {
        Ok(Ok(tools)) => return Ok(tools),
        Ok(Err(error)) => error,
        Err(_) => {
            // Cut short while listing, the connection stays in the table: end it,
            // unless another run's call holds it (then the server is not at fault).
            let mut table = connections().lock().unwrap();
            if table.get(&server.name).is_some_and(|(shared, _)| shared.try_lock().is_err()) {
                return Err(format!("serveur MCP « {} » occupé par un autre appel", server.name));
            }
            let entry = table.remove(&server.name);
            drop(table);
            entry.into_iter().for_each(end);
            format!("pas de réponse après {} s", DISCOVER_TIMEOUT.as_secs())
        }
    };
    failures()
        .lock()
        .unwrap()
        .insert(server.name.clone(), (signature, std::time::Instant::now(), error.clone()));
    Err(format!("serveur MCP « {} » indisponible : {error}", server.name))
}

/// Tools of every enabled server. A server that fails is left out and named
/// in the returned errors.
pub async fn discover(servers: &[McpServer]) -> (Tools, Vec<String>) {
    let enabled: Vec<&McpServer> = servers
        .iter()
        .filter(|server| server.enabled && !server.name.trim().is_empty())
        .collect();
    // Servers removed or disabled in the settings stop here. One busy with a
    // call is left for the next discover.
    let dropped: Vec<(Shared, Option<u32>)> = {
        let mut table = connections().lock().unwrap();
        let names: Vec<String> = table
            .iter()
            .filter(|(name, (shared, _))| {
                !enabled.iter().any(|server| &server.name == *name) && shared.try_lock().is_ok()
            })
            .map(|(name, _)| name.clone())
            .collect();
        names.iter().filter_map(|name| table.remove(name)).collect()
    };
    dropped.into_iter().for_each(end);
    let results = futures_util::future::join_all(enabled.iter().map(|server| discover_one(server))).await;
    let mut tools: Vec<McpTool> = Vec::new();
    let mut errors = Vec::new();
    for result in results {
        match result {
            Ok(found) => {
                for tool in found {
                    if !tools.iter().any(|known| known.name == tool.name) {
                        tools.push(tool);
                    }
                }
            }
            Err(error) => errors.push(error),
        }
    }
    (Arc::new(tools), errors)
}

/// Runs a tool and returns its text, or its structured content. A question
/// the server asks on the way gets a refusal: nobody is there to answer.
#[cfg(test)]
pub async fn call(servers: &[McpServer], tool: &McpTool, args: &Value) -> Result<Value, String> {
    call_asking(servers, tool, args, &|_: String, _: Vec<Choice>| -> BoxFuture<'static, Option<String>> {
        Box::pin(async { None })
    })
    .await
}

/// `call`, with `ask` answering the questions of the server (input_required).
pub async fn call_asking(servers: &[McpServer], tool: &McpTool, args: &Value, ask: &Ask<'_>) -> Result<Value, String> {
    let server = servers
        .iter()
        .find(|server| server.name == tool.server)
        .ok_or_else(|| format!("serveur MCP « {} » absent des réglages", tool.server))?;
    let mut conn = connection(server).await?;
    match tool.kind {
        Kind::Tool => {}
        Kind::ListResources => return list_resources(&mut conn).await,
        Kind::ReadResource => return read_resource(&mut conn, args).await,
    }
    let arguments = if args.is_object() { args.clone() } else { json!({}) };
    let first = json!({"name": tool.tool, "arguments": arguments});
    let mut result = request(&mut conn, "tools/call", first.clone(), CALL_TIMEOUT).await?;
    for _ in 0..MAX_ROUNDS {
        if result["resultType"] != "input_required" {
            break;
        }
        // Same call again, with a new id, the answers and the state echoed verbatim.
        let mut retry = first.clone();
        retry["inputResponses"] = answers(&result["inputRequests"], ask).await?;
        if let Some(state) = result.get("requestState") {
            retry["requestState"] = state.clone();
        }
        result = request(&mut conn, "tools/call", retry, CALL_TIMEOUT).await?;
    }
    if result["resultType"] == "input_required" {
        return Err(format!("l'outil MCP a posé plus de {MAX_ROUNDS} questions : abandon"));
    }
    tool_output(result)
}

/// The user's answers to the questions of an input_required result.
async fn answers(questions: &Value, ask: &Ask<'_>) -> Result<Value, String> {
    let mut answers = serde_json::Map::new();
    for (key, question) in questions.as_object().into_iter().flatten() {
        let (field, choices) =
            choices(question).ok_or("l'outil MCP pose une question qu'Agion ne sait pas afficher")?;
        let message = question["params"]["message"].as_str().unwrap_or("Le serveur demande ton accord.");
        // Only a value the server offered goes back to it.
        let answer = match ask(message.to_string(), choices.clone()).await {
            Some(value) if choices.iter().any(|choice| choice.value == value) => {
                json!({"action": "accept", "content": {field: value}})
            }
            _ => json!({"action": "decline"}),
        };
        answers.insert(key.clone(), answer);
    }
    Ok(Value::Object(answers))
}

/// A form with a single list of choices (Google's approval_choice): its field
/// and its choices, each with its label.
fn choices(question: &Value) -> Option<(String, Vec<Choice>)> {
    let params = &question["params"];
    if question["method"] != "elicitation/create" || params["mode"].as_str().is_some_and(|mode| mode != "form") {
        return None;
    }
    let properties = params["requestedSchema"]["properties"].as_object()?;
    let (field, schema) = properties.iter().next().filter(|_| properties.len() == 1)?;
    let choices = schema["enum"]
        .as_array()?
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let value = value.as_str()?.to_string();
            let label = schema["enumNames"][index].as_str().unwrap_or(&value).to_string();
            Some(Choice { value, label })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((field.clone(), choices)).filter(|(_, choices)| !choices.is_empty())
}

/// What a plain approval answers to a server: "allow once" when offered.
pub fn allow_once(choices: &[Choice]) -> Option<String> {
    let once = choices.iter().find(|choice| choice.value == "ALLOW_ONCE");
    once.or(choices.first()).map(|choice| choice.value.clone())
}

/// What a tool result gives the model: its error, text or structured content.
fn tool_output(result: Value) -> Result<Value, String> {
    let text = content_text(&result);
    if result["isError"].as_bool() == Some(true) {
        return Err(if text.is_empty() { "l'outil MCP a échoué".into() } else { text });
    }
    if text.is_empty() {
        if let Some(structured) = result.get("structuredContent").filter(|v| !v.is_null()) {
            return Ok(structured.clone());
        }
    }
    Ok(json!({"content": text}))
}

/// The content of a tool result as text, one line per part.
fn content_text(result: &Value) -> String {
    let mut parts = Vec::new();
    for item in result["content"].as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("text") => parts.push(item["text"].as_str().unwrap_or_default().to_string()),
            Some("resource") => parts.push(
                item["resource"]["text"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("[ressource {}]", item["resource"]["uri"].as_str().unwrap_or("?"))),
            ),
            Some("resource_link") => parts.push(format!("[lien {}]", item["uri"].as_str().unwrap_or("?"))),
            Some(other) => parts.push(format!("[contenu {other} non affiché]")),
            None => {}
        }
    }
    parts.join("\n")
}

/// Stops one server. Its pipes close, which also ends the reads a tokio
/// runtime would otherwise wait for when it shuts down.
pub fn stop(name: &str) {
    // Sign-in and sign-out call this: old failures no longer hold, shared sign-ins included.
    failures().lock().unwrap().clear();
    let removed = connections().lock().unwrap().remove(name);
    if let Some(entry) = removed {
        end(entry);
    }
}

/// Called when Agion exits: no MCP server outlives it.
pub fn stop_all() {
    let table: Vec<_> = connections().lock().unwrap().drain().map(|(_, entry)| entry).collect();
    table.into_iter().for_each(end);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn names_are_safe_for_the_model() {
        assert_eq!(exposed_name("git hub", "create.issue"), "mcp__git_hub__create_issue");
        assert!(exposed_name("s", &"x".repeat(100)).len() <= 64);
        assert!(is_mcp("mcp__a__b"));
        assert!(!is_mcp("read_file"));
    }

    /// A tiny MCP server written in Python: lists one tool and answers a call.
    const FAKE_SERVER: &str = r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    method = msg["method"]
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": [
            {"name": "add", "description": "Additionne a et b", "inputSchema": {"type": "object", "properties": {"a": {"type": "number"}, "b": {"type": "number"}}, "required": ["a", "b"]}, "annotations": {"readOnlyHint": True}},
            {"name": "fail", "description": "Echoue", "inputSchema": {"type": "object"}}
        ]}
    elif method == "tools/call":
        args = msg["params"]["arguments"]
        if msg["params"]["name"] == "fail":
            result = {"content": [{"type": "text", "text": "rate"}], "isError": True}
        else:
            print("log parasite sur stdout", flush=True)
            result = {"content": [{"type": "text", "text": str(args["a"] + args["b"])}]}
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": "?"}}), flush=True)
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
"#;

    #[test]
    fn a_missing_python_falls_back_to_one_that_exists() {
        if !on_path("python") && on_path("python3") {
            assert_ne!(resolve_program("python"), PathBuf::from("python"));
        }
        // Windows adds the extension and the folder of any other program.
        if !cfg!(windows) {
            assert_eq!(resolve_program("node"), PathBuf::from("node"));
        }
    }

    pub(crate) fn fake_server(dir: &std::path::Path, name: &str) -> Option<McpServer> {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let found = std::process::Command::new(python).arg("--version").output().is_ok_and(|o| o.status.success());
        if !found {
            // In CI a skipped test would pass unseen.
            assert!(std::env::var_os("CI").is_none(), "python absent : tests MCP impossibles en CI");
            eprintln!("python absent : test MCP ignoré");
            return None;
        }
        let script = dir.join("fake_mcp.py");
        std::fs::write(&script, FAKE_SERVER).unwrap();
        Some(McpServer {
            name: name.into(),
            command: python.into(),
            args: vec!["-u".into(), script.to_string_lossy().to_string()],
            enabled: true,
            ..Default::default()
        })
    }

    /// A server without any tool: resources (two pages, one template) and prompts.
    const FAKE_DOCS: &str = r##"
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    method, params = msg["method"], msg.get("params", {})
    error = None
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"resources": {}, "prompts": {}}, "serverInfo": {"name": "docs", "version": "1"}}
    elif method == "resources/list":
        if "cursor" in params:
            result = {"resources": [{"uri": "doc://guide", "name": "Guide", "description": "Le guide", "mimeType": "text/markdown"}]}
        else:
            result = {"resources": [{"uri": "doc://logo", "name": "Logo"}], "nextCursor": "p2"}
    elif method == "resources/templates/list":
        result = {"resourceTemplates": [{"uriTemplate": "doc://page/{n}", "name": "Page"}]}
    elif method == "resources/read":
        uri = params["uri"]
        if uri == "doc://guide":
            result = {"contents": [{"uri": uri, "mimeType": "text/markdown", "text": "# Guide"}]}
        elif uri == "doc://logo":
            result = {"contents": [{"uri": uri, "mimeType": "image/png", "blob": "AAAA"}]}
        else:
            error = "ressource inconnue"
    elif method == "prompts/list":
        result = {"prompts": [
            {"name": "resume", "title": "Resumer", "description": "Resume un texte", "arguments": [{"name": "texte", "description": "Le texte", "required": True}, {"name": "ton"}]},
            {"name": "vide"}
        ]}
    elif method == "prompts/get":
        if params["name"] == "resume":
            result = {"messages": [
                {"role": "user", "content": {"type": "text", "text": "Resume : " + params["arguments"]["texte"]}},
                {"role": "user", "content": {"type": "resource", "resource": {"uri": "doc://guide", "text": "# Guide"}}},
                {"role": "user", "content": {"type": "image", "data": "AAAA", "mimeType": "image/png"}}
            ]}
        else:
            result = {"messages": []}
    else:
        error = "methode inconnue : " + method
    if error:
        print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": error}}), flush=True)
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
"##;

    fn docs_server(dir: &std::path::Path, name: &str) -> Option<McpServer> {
        let mut server = fake_server(dir, name)?;
        let script = dir.join("fake_docs.py");
        std::fs::write(&script, FAKE_DOCS).unwrap();
        server.args = vec!["-u".into(), script.to_string_lossy().to_string()];
        Some(server)
    }

    #[tokio::test]
    async fn a_server_with_resources_gets_tools_to_list_and_read_them() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = docs_server(dir.path(), "docs-res") else {
            return;
        };
        let servers = std::slice::from_ref(&server);
        // No tool of its own, which is not a failure: only the two Agion adds.
        let (tools, errors) = discover(servers).await;
        assert!(errors.is_empty(), "{errors:?}");
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, ["mcp__docs-res__list_resources", "mcp__docs-res__read_resource"]);
        assert!(tools.iter().all(|tool| tool.read_only));

        let listed = call(servers, &tools[0], &json!({})).await.unwrap();
        assert_eq!(
            listed,
            json!({
                "resources": [
                    {"uri": "doc://logo", "name": "Logo"},
                    {"uri": "doc://guide", "name": "Guide", "description": "Le guide", "mimeType": "text/markdown"}
                ],
                "templates": [{"uriTemplate": "doc://page/{n}", "name": "Page"}]
            })
        );
        let read = call(servers, &tools[1], &json!({"uri": " doc://guide "})).await.unwrap();
        assert_eq!(read, json!({"uri": "doc://guide", "content": "# Guide"}));
        let binary = call(servers, &tools[1], &json!({"uri": "doc://logo"})).await.unwrap();
        assert_eq!(binary["content"], "[contenu binaire image/png non affiché]");
        assert_eq!(call(servers, &tools[1], &json!({})).await.unwrap_err(), "uri manquante");
        let unknown = call(servers, &tools[1], &json!({"uri": "doc://rien"})).await.unwrap_err();
        assert!(unknown.contains("ressource inconnue"), "{unknown}");
        stop("docs-res");
    }

    #[tokio::test]
    async fn prompts_are_listed_for_the_user_and_written_by_their_server() {
        let dir = tempfile::tempdir().unwrap();
        let (Some(docs), Some(calc)) = (docs_server(dir.path(), "docs-prompts"), fake_server(dir.path(), "calc-prompts"))
        else {
            return;
        };
        // The second server offers tools only: it is not asked for prompts.
        let servers = [docs, calc, McpServer { name: "off".into(), command: "agion-no-such-program".into(), ..Default::default() }];
        let (prompts, errors) = list_prompts(&servers).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(prompts.len(), 2);
        assert_eq!(
            prompts[0],
            McpPrompt {
                server: "docs-prompts".into(),
                name: "resume".into(),
                title: "Resumer".into(),
                description: "Resume un texte".into(),
                arguments: vec![
                    PromptArgument { name: "texte".into(), description: "Le texte".into(), required: true },
                    PromptArgument { name: "ton".into(), description: String::new(), required: false },
                ],
            }
        );
        // Without a title, the name is shown.
        assert_eq!((prompts[1].title.as_str(), prompts[1].arguments.len()), ("vide", 0));

        // Text and embedded resource are kept, the image is left out.
        let arguments = BTreeMap::from([("texte".to_string(), "abc".to_string())]);
        let text = get_prompt(&servers, "docs-prompts", "resume", &arguments).await.unwrap();
        assert_eq!(text, "Resume : abc\n\n# Guide");
        let empty = get_prompt(&servers, "docs-prompts", "vide", &BTreeMap::new()).await.unwrap_err();
        assert!(empty.contains("aucun texte"), "{empty}");
        assert!(get_prompt(&servers, "off", "resume", &arguments).await.unwrap_err().contains("absent"));
        stop("docs-prompts");
        stop("calc-prompts");

        let broken = McpServer { name: "absent-prompts".into(), command: "agion-no-such-program".into(), enabled: true, ..Default::default() };
        let (none, errors) = list_prompts(&[broken]).await;
        assert!(none.is_empty());
        assert!(errors[0].contains("absent-prompts"), "{errors:?}");
    }

    #[tokio::test]
    async fn resources_are_listed_for_the_user_and_read_as_files() {
        let dir = tempfile::tempdir().unwrap();
        let (Some(docs), Some(calc)) = (docs_server(dir.path(), "docs-files"), fake_server(dir.path(), "calc-files"))
        else {
            return;
        };
        // The second server offers tools only: it is not asked for resources.
        let servers = [docs, calc, McpServer { name: "off".into(), command: "agion-no-such-program".into(), ..Default::default() }];
        let (resources, errors) = list_user_resources(&servers).await;
        assert!(errors.is_empty(), "{errors:?}");
        // Both pages, in the server's order; the templates stay with the model's tools.
        assert_eq!(
            resources,
            [
                McpResource { server: "docs-files".into(), uri: "doc://logo".into(), title: "Logo".into(), description: String::new() },
                McpResource { server: "docs-files".into(), uri: "doc://guide".into(), title: "Guide".into(), description: "Le guide".into() },
            ]
        );

        // A text becomes a file of its type; a binary one keeps its bytes.
        let (name, bytes) = fetch_resource(&servers, "docs-files", "doc://guide", "Guide").await.unwrap();
        assert_eq!((name.as_str(), bytes.as_slice()), ("Guide.md", "# Guide".as_bytes()));
        let (name, bytes) = fetch_resource(&servers, "docs-files", "doc://logo", "Logo").await.unwrap();
        assert_eq!((name.as_str(), bytes.as_slice()), ("Logo.png", &[0u8, 0, 0][..]));
        let unknown = fetch_resource(&servers, "docs-files", "doc://rien", "Rien").await.unwrap_err();
        assert!(unknown.contains("ressource inconnue"), "{unknown}");
        assert!(fetch_resource(&servers, "off", "doc://guide", "Guide").await.unwrap_err().contains("absent"));
        stop("docs-files");
        stop("calc-files");

        let broken = McpServer { name: "absent-files".into(), command: "agion-no-such-program".into(), enabled: true, ..Default::default() };
        let (none, errors) = list_user_resources(&[broken]).await;
        assert!(none.is_empty());
        assert!(errors[0].contains("absent-files"), "{errors:?}");
    }

    #[test]
    fn a_resource_is_named_like_a_file_of_its_type() {
        // A name that already says its type keeps it.
        assert_eq!(resource_file_name("notes.txt", "text/markdown"), "notes.txt");
        assert_eq!(resource_file_name(" Guide ", "text/markdown; charset=utf-8"), "Guide.md");
        // A version number is not an extension.
        assert_eq!(resource_file_name("Guide v1.2", "application/pdf"), "Guide v1.2.pdf");
        assert_eq!(resource_file_name("journal", "text/x-log"), "journal.txt");
        assert_eq!(resource_file_name("archive", "application/zip"), "archive.bin");
        assert_eq!(resource_file_name("photo", ""), "photo.bin");
    }

    #[tokio::test]
    async fn lists_and_calls_the_tools_of_a_stdio_server() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = fake_server(dir.path(), "calc-test") else {
            return;
        };
        let (tools, errors) = discover(std::slice::from_ref(&server)).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(tools.len(), 2);
        let add = &tools[0];
        assert_eq!(add.name, "mcp__calc-test__add");
        assert!(add.read_only);
        assert!(!tools[1].read_only);
        let sum = call(std::slice::from_ref(&server), add, &json!({"a": 2, "b": 3})).await.unwrap();
        assert_eq!(sum["content"], "5");
        let failed = call(std::slice::from_ref(&server), &tools[1], &json!({})).await.unwrap_err();
        assert_eq!(failed, "rate");
        stop("calc-test");

        // Left out of the settings: discover stops it.
        let (_, _) = discover(std::slice::from_ref(&server)).await;
        let (_, _) = discover(&[McpServer { enabled: false, ..server.clone() }]).await;
        assert!(!connections().lock().unwrap().contains_key("calc-test"));

        let broken = McpServer { name: "absent".into(), command: "agion-no-such-program".into(), enabled: true, ..server.clone() };
        let (none, errors) = discover(&[broken]).await;
        assert!(none.is_empty());
        assert!(errors[0].contains("absent"), "{errors:?}");
    }

    #[test]
    fn servers_do_not_inherit_the_api_key() {
        let key = |server: &McpServer| {
            server_command(server)
                .as_std()
                .get_envs()
                .find(|(name, _)| *name == "AGION_API_KEY")
                .map(|(_, value)| value.map(|v| v.to_string_lossy().to_string()))
        };
        let mut server = McpServer { name: "s".into(), command: "x".into(), enabled: true, ..Default::default() };
        assert_eq!(key(&server), Some(None), "la clé doit être retirée");
        server.env.insert("AGION_API_KEY".into(), "k".into());
        assert_eq!(key(&server), Some(Some("k".into())));
    }

    #[tokio::test]
    async fn a_hung_server_costs_one_short_wait_then_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mut server) = fake_server(dir.path(), "calc-hung") else {
            return;
        };
        // Never answers initialize.
        server.args = vec!["-c".into(), "import time; time.sleep(60)".into()];
        let started = std::time::Instant::now();
        let (_, errors) = discover(std::slice::from_ref(&server)).await;
        assert!(started.elapsed() < DISCOVER_TIMEOUT + Duration::from_secs(5));
        assert!(errors[0].contains("indisponible"), "{errors:?}");

        let started = std::time::Instant::now();
        let (_, errors) = discover(std::slice::from_ref(&server)).await;
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(errors[0].contains("ignoré : échec récent"), "{errors:?}");

        // New settings: tried again.
        server.args.push("x".into());
        let (_, errors) = discover(std::slice::from_ref(&server)).await;
        assert!(errors[0].contains("indisponible"), "{errors:?}");
    }

    #[tokio::test]
    async fn stop_ends_a_server_busy_with_a_call() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = fake_server(dir.path(), "calc-busy") else {
            return;
        };
        // The guard stands for a call in progress.
        let mut conn = connection(&server).await.unwrap();
        stop("calc-busy");
        let mut exited = false;
        for _ in 0..50 {
            if !conn.alive() {
                exited = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(exited, "le serveur occupé a survécu à stop");
    }

    /// One raw HTTP answer that closes the connection.
    fn answer(status: &str, headers: &str, body: &str) -> String {
        format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    /// The whole request on `socket`, once its body has come in.
    async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
        let mut raw = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            raw.extend_from_slice(&buffer[..n]);
            let text = String::from_utf8_lossy(&raw).to_string();
            let complete = text.find("\r\n\r\n").is_some_and(|end| {
                let length = text[..end]
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
                    .unwrap_or(0);
                raw.len() >= end + 4 + length
            });
            if n == 0 || complete {
                return text;
            }
        }
    }

    /// An http server answering its requests, in order, with `replies`; gives
    /// its address and the requests it got.
    async fn scripted_server(replies: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
        scripted_chunks(replies.into_iter().map(|reply| vec![reply.into_bytes()]).collect()).await
    }

    /// `scripted_server`, each reply sent in pieces a moment apart.
    async fn scripted_chunks(replies: Vec<Vec<Vec<u8>>>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        tokio::spawn(async move {
            for reply in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let request = read_request(&mut socket).await;
                seen.lock().unwrap().push(request.to_ascii_lowercase());
                socket.set_nodelay(true).unwrap();
                for piece in reply {
                    socket.write_all(&piece).await.unwrap();
                    socket.flush().await.unwrap();
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                let _ = socket.shutdown().await;
            }
        });
        (url, requests)
    }

    #[tokio::test]
    async fn http_post_sends_session_version_and_credentials_and_maps_errors() {
        let replies = vec![
            answer("200 OK", "Mcp-Session-Id: s1\r\n", ""),
            answer("401 Unauthorized", "", ""),
            answer("403 Forbidden", "", ""),
            answer("401 Unauthorized", "", ""),
            answer("404 Not Found", "", ""),
            answer("404 Not Found", "", "  absent  "),
            answer("500 Internal Server Error", "", &format!(" {} ", "e".repeat(400))),
        ];
        let (url, requests) = scripted_server(replies).await;
        let mut server = McpServer { name: "srv".into(), transport: "http".into(), url, ..Default::default() };
        server.headers.insert("X-A".into(), "1".into());
        server.auth.kind = "bearer".into();
        server.auth.token = " t ".into();
        let mut http = Http { client: reqwest::Client::new(), server, session: None, protocol: Some("p".into()), broken: false };
        let message = json!({"jsonrpc": "2.0", "method": "x"});
        http_post(&mut http, &message).await.unwrap();
        assert_eq!(http.session.as_deref(), Some("s1"));
        let error = http_post(&mut http, &message).await.unwrap_err();
        assert_eq!(error, "jeton refusé (401 Unauthorized) : vérifie le jeton de srv dans les réglages");
        http.server.auth.kind = "none".into();
        let error = http_post(&mut http, &message).await.unwrap_err();
        assert_eq!(error, "ce serveur demande une connexion (403 Forbidden) : choisis une authentification dans les réglages");
        http.server.auth.kind = "oauth".into();
        let error = http_post(&mut http, &message).await.unwrap_err();
        assert_eq!(error, "connexion requise (401 Unauthorized) : clique sur « Se connecter » pour srv dans Réglages > Outils > Serveurs MCP");
        let error = http_post(&mut http, &message).await.unwrap_err();
        assert_eq!(error, "session MCP expirée : elle sera rouverte au prochain appel");
        assert!(http.broken);
        http.session = None;
        let error = http_post(&mut http, &message).await.unwrap_err();
        assert_eq!(error, "le serveur a répondu 404 Not Found : absent");
        let error = http_post(&mut http, &message).await.unwrap_err();
        assert_eq!(error, format!("le serveur a répondu 500 Internal Server Error : {}", "e".repeat(299)));

        let requests = requests.lock().unwrap();
        let first = &requests[0];
        for line in ["authorization: bearer t\r\n", "x-a: 1\r\n", "mcp-protocol-version: p\r\n", "accept: application/json, text/event-stream\r\n"] {
            assert!(first.contains(line), "{line} absent de {first}");
        }
        assert!(!first.contains("mcp-session-id"), "{first}");
        assert!(requests[1].contains("mcp-session-id: s1\r\n"), "{}", requests[1]);
        assert!(requests[2..4].iter().all(|r| !r.contains("authorization")), "{requests:?}");
        assert!(!requests[5].contains("mcp-session-id"), "{}", requests[5]);
    }

    #[tokio::test]
    async fn an_http_server_answers_in_json_or_as_a_stream() {
        let event = "application/json\r\n";
        let stream = "data: {\"jsonrpc\": \"2.0\", \"id\": 9, \"method\": \"ping\"}\r\n\r\ndata: pas du json\n\n\
event: message\ndata: {\"jsonrpc\": \"2.0\", \"id\": 3,\ndata:\"result\": {\"content\": [{\"type\": \"text\", \"text\": \"a\"}, \
{\"type\": \"resource\", \"resource\": {\"text\": \"r\"}}, {\"type\": \"resource\", \"resource\": {\"uri\": \"u\"}}, \
{\"type\": \"resource_link\", \"uri\": \"l\"}, {\"type\": \"image\"}, {\"x\": 1}]}}\n\n";
        let replies = vec![
            // An older server refuses the 2026-07-28 probe.
            answer("400 Bad Request", "", ""),
            answer("200 OK", &format!("Content-Type: {event}Mcp-Session-Id: s2\r\n"), r#"{"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-03-26"}}"#),
            answer("202 Accepted", "", ""),
            answer("200 OK", "Content-Type: text/event-stream\r\n", stream),
            answer("202 Accepted", "", ""),
            answer("200 OK", &format!("Content-Type: {event}"), r#"[{"id": 99}, {"jsonrpc": "2.0", "id": 4, "result": {"content": [], "structuredContent": {"k": 1}}}]"#),
            answer("200 OK", &format!("Content-Type: {event}"), r#"{"jsonrpc": "2.0", "id": 4, "result": {"content": [], "isError": true}}"#),
            answer("200 OK", &format!("Content-Type: {event}"), r#"{"jsonrpc": "2.0", "id": 5, "error": {"message": "non"}}"#),
        ];
        let (url, requests) = scripted_server(replies).await;
        let server = McpServer { name: "http-test".into(), transport: "http".into(), url, enabled: true, ..Default::default() };
        let tool = McpTool {
            server: server.name.clone(),
            tool: "t".into(),
            name: exposed_name(&server.name, "t"),
            description: String::new(),
            schema: json!({}),
            read_only: false,
            kind: Kind::Tool,
        };
        let servers = std::slice::from_ref(&server);
        let text = call(servers, &tool, &json!(null)).await.unwrap();
        assert_eq!(text, json!({"content": "a\nr\n[ressource u]\n[lien l]\n[contenu image non affiché]"}));
        assert_eq!(call(servers, &tool, &json!({})).await.unwrap(), json!({"k": 1}));
        assert_eq!(call(servers, &tool, &json!({})).await.unwrap_err(), "l'outil MCP a échoué");
        assert_eq!(call(servers, &tool, &json!({})).await.unwrap_err(), "le serveur a refusé tools/call : non");
        stop("http-test");

        let requests = requests.lock().unwrap();
        assert!(requests[0].contains("mcp-protocol-version: 2026-07-28\r\n"), "{}", requests[0]);
        assert!(requests[2].contains("notifications/initialized"), "{}", requests[2]);
        assert!(requests[3].contains("\"arguments\":{}"), "{}", requests[3]);
        assert!(requests[4].contains("\"id\":9") && requests[4].contains("\"result\":{}"), "{}", requests[4]);
        for request in &requests[2..] {
            assert!(request.contains("mcp-session-id: s2\r\n") && request.contains("mcp-protocol-version: 2025-03-26\r\n"), "{request}");
        }
    }

    #[tokio::test]
    async fn a_stream_split_inside_a_character_or_a_line_end_is_read_whole() {
        let json = "Content-Type: application/json\r\n";
        let event = "data: {\"jsonrpc\": \"2.0\", \"id\": 3, \"result\": {\"content\": [{\"type\": \"text\", \"text\": \"é\"}]}}\r\n\r\n";
        let whole = answer("200 OK", "Content-Type: text/event-stream\r\n", event).into_bytes();
        // Cut between the two bytes of "é", then between the last \r and \n.
        let accent = whole.iter().position(|&b| b == 0xC3).unwrap() + 1;
        let last_lf = whole.len() - 1;
        let pieces = vec![whole[..accent].to_vec(), whole[accent..last_lf].to_vec(), whole[last_lf..].to_vec()];
        let replies = vec![
            vec![answer("400 Bad Request", "", "").into_bytes()],
            vec![answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-06-18"}}"#).into_bytes()],
            vec![answer("202 Accepted", "", "").into_bytes()],
            pieces,
        ];
        let (url, _) = scripted_chunks(replies).await;
        let server = McpServer { name: "split-test".into(), transport: "http".into(), url, enabled: true, ..Default::default() };
        let tool = McpTool {
            server: server.name.clone(),
            tool: "t".into(),
            name: exposed_name(&server.name, "t"),
            description: String::new(),
            schema: json!({}),
            read_only: false,
            kind: Kind::Tool,
        };
        let text = call(std::slice::from_ref(&server), &tool, &json!({})).await.unwrap();
        stop("split-test");
        assert_eq!(text["content"], "é");
    }

    #[test]
    fn stop_forgets_past_failures() {
        failures()
            .lock()
            .unwrap()
            .insert("stop-test".into(), (String::new(), std::time::Instant::now(), "x".into()));
        stop("stop-test");
        assert!(!failures().lock().unwrap().contains_key("stop-test"));
    }

    #[tokio::test]
    async fn a_list_change_reloads_the_tools() {
        let json = "Content-Type: application/json\r\n";
        let changed = "data: {\"jsonrpc\": \"2.0\", \"method\": \"notifications/tools/list_changed\"}\n\n\
data: {\"jsonrpc\": \"2.0\", \"id\": 4, \"result\": {\"content\": [{\"type\": \"text\", \"text\": \"ok\"}]}}\n\n";
        let replies = vec![
            answer("400 Bad Request", "", ""),
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-06-18"}}"#),
            answer("202 Accepted", "", ""),
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 2, "result": {"tools": [{"name": "a"}]}}"#),
            answer("200 OK", "Content-Type: text/event-stream\r\n", changed),
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 4, "result": {"tools": [{"name": "a"}, {"name": "b"}]}}"#),
        ];
        let (url, requests) = scripted_server(replies).await;
        let server = McpServer { name: "list-change-test".into(), transport: "http".into(), url, enabled: true, ..Default::default() };
        let first = list_tools(&server).await.unwrap();
        assert_eq!(first.len(), 1);
        // Cached: no new request.
        assert_eq!(list_tools(&server).await.unwrap().len(), 1);
        assert_eq!(requests.lock().unwrap().len(), 4);
        let answer = call(std::slice::from_ref(&server), &first[0], &json!({})).await.unwrap();
        assert_eq!(answer["content"], "ok");
        let again = list_tools(&server).await.unwrap();
        assert_eq!(again.iter().map(|tool| tool.tool.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        stop("list-change-test");
    }

    #[tokio::test]
    async fn input_required_asks_the_user() {
        let json = "Content-Type: application/json\r\n";
        let question = r#"{"jsonrpc": "2.0", "id": 2, "result": {"resultType": "input_required", "requestState": "st-1", "inputRequests": {"approval_choice": {"method": "elicitation/create", "params": {"mode": "form", "message": "Envoyer le message ?", "requestedSchema": {"type": "object", "properties": {"approval_choice": {"type": "string", "enum": ["DENY_ONCE", "ALLOW_ONCE", "ALLOW_TOOL_ALWAYS"], "enumNames": ["Refuser", "Autoriser une fois", "Toujours autoriser"]}}}}}}}}"#;
        let replies = vec![
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 1, "result": {"supportedVersions": ["2026-07-28"]}}"#),
            answer("200 OK", json, question),
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 3, "result": {"content": [{"type": "text", "text": "envoyé"}]}}"#),
            answer("200 OK", json, question),
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 5, "result": {"content": [{"type": "text", "text": "refusé"}], "isError": true}}"#),
        ];
        let (url, requests) = scripted_server(replies).await;
        let server = McpServer { name: "input-test".into(), transport: "http".into(), url, enabled: true, ..Default::default() };
        let tool = McpTool {
            server: server.name.clone(),
            tool: "send".into(),
            name: exposed_name(&server.name, "send"),
            description: String::new(),
            schema: json!({}),
            read_only: false,
            kind: Kind::Tool,
        };
        let servers = std::slice::from_ref(&server);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let ask = move |question: String, choices: Vec<Choice>| -> BoxFuture<'static, Option<String>> {
            seen.lock().unwrap().push(question);
            let pick = allow_once(&choices);
            Box::pin(async move { pick })
        };
        let sent = call_asking(servers, &tool, &json!({"to": "a"}), &ask).await.unwrap();
        assert_eq!(sent["content"], "envoyé");
        assert_eq!(*asked.lock().unwrap(), ["Envoyer le message ?"]);
        // Nobody to ask: the server is told no.
        assert_eq!(call(servers, &tool, &json!({})).await.unwrap_err(), "refusé");
        stop("input-test");

        let requests = requests.lock().unwrap();
        assert!(requests[0].contains("\"method\":\"server/discover\""), "{}", requests[0]);
        for request in requests.iter() {
            assert!(request.contains("mcp-protocol-version: 2026-07-28\r\n") && !request.contains("mcp-session-id"), "{request}");
            assert!(request.contains("\"io.modelcontextprotocol/clientcapabilities\":{\"elicitation\":{\"form\":{}}}"), "{request}");
        }
        let retry = &requests[2];
        for part in [
            "mcp-method: tools/call\r\n",
            "mcp-name: send\r\n",
            "\"id\":3",
            "\"requeststate\":\"st-1\"",
            "\"arguments\":{\"to\":\"a\"}",
            "\"inputresponses\":{\"approval_choice\":{\"action\":\"accept\",\"content\":{\"approval_choice\":\"allow_once\"}}}",
        ] {
            assert!(retry.contains(part), "{part} absent de {retry}");
        }
        assert!(requests[4].contains("\"inputresponses\":{\"approval_choice\":{\"action\":\"decline\"}}"), "{}", requests[4]);
    }

    #[tokio::test]
    async fn the_user_picks_a_server_choice() {
        let json = "Content-Type: application/json\r\n";
        let question = r#"{"jsonrpc": "2.0", "id": 2, "result": {"resultType": "input_required", "inputRequests": {"approval_choice": {"method": "elicitation/create", "params": {"mode": "form", "message": "Envoyer le message ?", "requestedSchema": {"type": "object", "properties": {"approval_choice": {"type": "string", "enum": ["DENY_ONCE", "ALLOW_ONCE", "ALLOW_TOOL_ALWAYS"], "enumNames": ["Refuser", "Autoriser une fois", "Toujours autoriser"]}}}}}}}}"#;
        let replies = vec![
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 1, "result": {"supportedVersions": ["2026-07-28"]}}"#),
            answer("200 OK", json, question),
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 3, "result": {"content": [{"type": "text", "text": "envoyé"}]}}"#),
            answer("200 OK", json, question),
            answer("200 OK", json, r#"{"jsonrpc": "2.0", "id": 5, "result": {"content": [{"type": "text", "text": "refusé"}], "isError": true}}"#),
        ];
        let (url, requests) = scripted_server(replies).await;
        let server = McpServer { name: "choice-test".into(), transport: "http".into(), url, enabled: true, ..Default::default() };
        let tool = McpTool {
            server: server.name.clone(),
            tool: "send".into(),
            name: exposed_name(&server.name, "send"),
            description: String::new(),
            schema: json!({}),
            read_only: false,
            kind: Kind::Tool,
        };
        let servers = std::slice::from_ref(&server);
        let offered = Arc::new(Mutex::new(Vec::new()));
        let seen = offered.clone();
        // Taken from the end: the second pick is a value the server never offered.
        let picks = Mutex::new(vec!["PAS_PROPOSE", "ALLOW_TOOL_ALWAYS"]);
        let ask = move |message: String, choices: Vec<Choice>| -> BoxFuture<'static, Option<String>> {
            let labels: Vec<String> = choices.iter().map(|choice| choice.label.clone()).collect();
            seen.lock().unwrap().push((message, labels));
            let pick = picks.lock().unwrap().pop().map(str::to_string);
            Box::pin(async move { pick })
        };
        let sent = call_asking(servers, &tool, &json!({}), &ask).await.unwrap();
        assert_eq!(sent["content"], "envoyé");
        assert_eq!(call_asking(servers, &tool, &json!({}), &ask).await.unwrap_err(), "refusé");
        stop("choice-test");

        let offered = offered.lock().unwrap();
        assert_eq!(offered[0].0, "Envoyer le message ?");
        assert_eq!(offered[0].1, ["Refuser", "Autoriser une fois", "Toujours autoriser"]);
        let requests = requests.lock().unwrap();
        let picked = "\"inputresponses\":{\"approval_choice\":{\"action\":\"accept\",\"content\":{\"approval_choice\":\"allow_tool_always\"}}}";
        assert!(requests[2].contains(picked), "{}", requests[2]);
        assert!(requests[4].contains("\"inputresponses\":{\"approval_choice\":{\"action\":\"decline\"}}"), "{}", requests[4]);
    }

    #[tokio::test]
    async fn a_stdio_server_that_fails_to_start_shows_its_stderr() {
        assert_eq!(open(&McpServer { command: "  ".into(), ..Default::default() }).await.err().unwrap(), "commande du serveur vide");
        let dir = tempfile::tempdir().unwrap();
        let Some(mut server) = fake_server(dir.path(), "calc-stderr") else {
            return;
        };
        server.args = vec!["-c".into(), "import sys, time; sys.stderr.write('oups'); sys.stderr.flush(); time.sleep(1)".into()];
        assert_eq!(open(&server).await.err().unwrap(), "le serveur s'est arrêté — oups");
    }
}
