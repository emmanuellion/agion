//! MCP client: the tools of the servers configured in Settings > Tools,
//! over stdio (one JSON-RPC message per line) or Streamable HTTP.
//!
//! A server starts on first use and stays up until Agion exits or its
//! settings change. Its tools are offered as `mcp__<server>__<tool>`.

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};

use crate::config::McpServer;

const PROTOCOL: &str = "2025-06-18";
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
}

/// Tools offered to the model for one run.
pub type Tools = Arc<Vec<McpTool>>;

pub fn is_mcp(name: &str) -> bool {
    name.starts_with(PREFIX)
}

struct Connection {
    /// Settings it was opened with: a change opens a new one.
    signature: String,
    link: Link,
    next_id: u64,
    tools: Option<Vec<McpTool>>,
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

/// Each connection with its PID, kept outside the lock: a call in progress
/// holds the lock, and stop must still be able to end the server.
fn connections() -> &'static Mutex<HashMap<String, (Shared, Option<u32>)>> {
    static TABLE: OnceLock<Mutex<HashMap<String, (Shared, Option<u32>)>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

fn signature(server: &McpServer) -> String {
    let auth = &server.auth;
    json!([
        server.transport, server.command.trim(), server.args, server.env, server.url.trim(),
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

/// Finds `npx` as `npx.cmd` on Windows, where spawning needs the extension.
fn resolve_program(program: &str) -> PathBuf {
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
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    // Own process group, so kill_tree also ends what npx or uvx started.
    #[cfg(unix)]
    cmd.process_group(0);
    cmd
}

async fn open(server: &McpServer) -> Result<Connection, String> {
    if server.is_http() {
        return open_http(server).await;
    }
    let command = server.command.trim();
    if command.is_empty() {
        return Err("commande du serveur vide".into());
    }
    let mut child = server_command(server)
        .spawn()
        .map_err(|e| format!("impossible de lancer « {command} » : {e}"))?;
    let stdin = child.stdin.take().ok_or("entrée du serveur indisponible")?;
    let stdout = BufReader::new(child.stdout.take().ok_or("sortie du serveur indisponible")?);
    let stderr = Arc::new(Mutex::new(String::new()));
    if let Some(mut pipe) = child.stderr.take() {
        let sink = stderr.clone();
        tokio::spawn(async move {
            let mut buffer = [0u8; 2048];
            while let Ok(n) = pipe.read(&mut buffer).await {
                if n == 0 {
                    break;
                }
                let mut text = sink.lock().unwrap();
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                if text.len() > 8_000 {
                    let cut = text.len() - 4_000;
                    let cut = (cut..text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(cut);
                    text.drain(..cut);
                }
            }
        });
    }
    let mut conn = Connection {
        signature: signature(server),
        link: Link::Stdio(Process { child, stdin, stdout, stderr }),
        next_id: 1,
        tools: None,
    };
    if let Err(error) = request(&mut conn, "initialize", initialize_params(), START_TIMEOUT).await {
        let detail = match &conn.link {
            Link::Stdio(process) => stderr_tail(process),
            Link::Http(_) => String::new(),
        };
        kill(&mut conn);
        return Err(if detail.is_empty() { error } else { format!("{error} — {detail}") });
    }
    notify(&mut conn, "notifications/initialized").await?;
    Ok(conn)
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
        link: Link::Http(Http { client, server: server.clone(), session: None, protocol: None, broken: false }),
        next_id: 1,
        tools: None,
    };
    let id = conn.next_id;
    conn.next_id += 1;
    let Link::Http(http) = &mut conn.link else { unreachable!() };
    let message = json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": initialize_params()});
    let answer = tokio::time::timeout(START_TIMEOUT, http_exchange(http, &message, id))
        .await
        .map_err(|_| format!("pas de réponse à initialize après {} s", START_TIMEOUT.as_secs()))??;
    match answer {
        Ok(result) => {
            http.protocol = Some(result["protocolVersion"].as_str().unwrap_or(PROTOCOL).to_string());
            notify(&mut conn, "notifications/initialized").await?;
        }
        // Stateless servers (Google Workspace) answer without a session: carry on.
        Err(error) => eprintln!("agion: MCP {} sans initialize : {error}", server.name),
    }
    Ok(conn)
}

/// Reply to a request the server sends us: only ping and roots are known.
fn reply_to(message: &Value) -> Option<Value> {
    let asked = message.get("method").and_then(Value::as_str)?;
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
        Link::Stdio(process) => tokio::time::timeout(timeout, stdio_exchange(process, &message, id)).await,
        Link::Http(http) => tokio::time::timeout(timeout, http_exchange(http, &message, id)).await,
    };
    answer
        .map_err(|_| format!("pas de réponse à {method} après {} s", timeout.as_secs()))??
        .map_err(|error| format!("le serveur a refusé {method} : {error}"))
}

/// Outer error: the exchange failed. Inner: the server answered with an error.
type Exchange = Result<Result<Value, String>, String>;

async fn stdio_exchange(process: &mut Process, message: &Value, id: u64) -> Exchange {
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
            if let Some(reply) = reply_to(&message) {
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
    let server = &http.server;
    let mut request = http
        .client
        .post(server.url.trim())
        .header(reqwest::header::ACCEPT, "application/json, text/event-stream")
        .json(message);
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
    let response = request.send().await.map_err(|e| format!("serveur injoignable : {e}"))?;
    if let Some(session) = response.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        http.session = Some(session.to_string());
    }
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(match server.auth.kind.as_str() {
            "oauth" => format!(
                "connexion requise ({status}) : clique sur « Se connecter » pour {} dans Réglages > Outils > Serveurs MCP",
                server.name
            ),
            "bearer" => format!("jeton refusé ({status}) : vérifie le jeton de {} dans les réglages", server.name),
            _ => format!("ce serveur demande une connexion ({status}) : choisis une authentification dans les réglages"),
        });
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

/// Sends a request over HTTP and reads its answer, as JSON or as a stream of
/// server-sent events.
async fn http_exchange(http: &mut Http, message: &Value, id: u64) -> Exchange {
    let response = http_post(http, message).await?;
    let is_stream = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/event-stream"));
    if !is_stream {
        let body: Value = response.json().await.map_err(|e| format!("réponse illisible : {e}"))?;
        let found = match &body {
            Value::Array(items) => items.iter().find(|item| item["id"].as_u64() == Some(id)).cloned(),
            other => Some(other.clone()),
        };
        return Ok(outcome(&found.ok_or("réponse sans résultat")?));
    }
    let mut stream = response.bytes_stream();
    let mut buffer = String::new();
    while let Some(chunk) = futures_util::StreamExt::next(&mut stream).await {
        let chunk = chunk.map_err(|e| format!("flux interrompu : {e}"))?;
        buffer.push_str(&String::from_utf8_lossy(&chunk).replace("\r\n", "\n"));
        while let Some(end) = buffer.find("\n\n") {
            let event: String = buffer.drain(..end + 2).collect();
            let data: Vec<&str> = event
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|data| data.strip_prefix(' ').unwrap_or(data))
                .collect();
            let Ok(message) = serde_json::from_str::<Value>(&data.join("\n")) else {
                continue;
            };
            if message.get("method").is_some() {
                if let Some(reply) = reply_to(&message) {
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

/// Tools of one server (listed once per connection).
pub async fn list_tools(server: &McpServer) -> Result<Vec<McpTool>, String> {
    let mut conn = connection(server).await?;
    if let Some(tools) = &conn.tools {
        return Ok(tools.clone());
    }
    let mut tools = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..20 {
        let params = match &cursor {
            Some(cursor) => json!({"cursor": cursor}),
            None => json!({}),
        };
        let page = request(&mut conn, "tools/list", params, LIST_TIMEOUT).await?;
        for tool in page["tools"].as_array().into_iter().flatten() {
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
            });
        }
        cursor = page["nextCursor"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    conn.tools = Some(tools.clone());
    failures().lock().unwrap().remove(&server.name);
    Ok(tools)
}

/// Last discover failure of each server: its signature, when, and why.
fn failures() -> &'static Mutex<HashMap<String, (String, std::time::Instant, String)>> {
    static TABLE: OnceLock<Mutex<HashMap<String, (String, std::time::Instant, String)>>> = OnceLock::new();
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

/// Runs a tool and returns its text, or its structured content.
pub async fn call(servers: &[McpServer], tool: &McpTool, args: &Value) -> Result<Value, String> {
    let server = servers
        .iter()
        .find(|server| server.name == tool.server)
        .ok_or_else(|| format!("serveur MCP « {} » absent des réglages", tool.server))?;
    let mut conn = connection(server).await?;
    let arguments = if args.is_object() { args.clone() } else { json!({}) };
    let result = request(
        &mut conn,
        "tools/call",
        json!({"name": tool.tool, "arguments": arguments}),
        CALL_TIMEOUT,
    )
    .await?;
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
    let text = parts.join("\n");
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

/// Stops one server. Its pipes close, which also ends the reads a tokio
/// runtime would otherwise wait for when it shuts down.
pub fn stop(name: &str) {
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
}
