//! MCP client: the tools of the servers configured in Settings > Tools,
//! over the stdio transport (one JSON-RPC message per line).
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
    /// Command, arguments and environment it was started with.
    signature: String,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    tools: Option<Vec<McpTool>>,
    stderr: Arc<Mutex<String>>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // A start cut short by discover's timeout must not leave npx's child behind.
        if matches!(self.child.try_wait(), Ok(None)) {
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
    json!([server.command.trim(), server.args, server.env]).to_string()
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

fn stderr_tail(conn: &Connection) -> String {
    let text = conn.stderr.lock().unwrap();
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

async fn spawn(server: &McpServer) -> Result<Connection, String> {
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
        child,
        stdin,
        stdout,
        next_id: 1,
        tools: None,
        stderr,
    };
    let init = request(
        &mut conn,
        "initialize",
        json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "agion", "version": env!("CARGO_PKG_VERSION")}
        }),
        START_TIMEOUT,
    )
    .await;
    if let Err(error) = init {
        let detail = stderr_tail(&conn);
        kill(&mut conn);
        return Err(if detail.is_empty() { error } else { format!("{error} — {detail}") });
    }
    send(&mut conn, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await?;
    Ok(conn)
}

async fn send(conn: &mut Connection, message: &Value) -> Result<(), String> {
    let mut line = message.to_string();
    line.push('\n');
    conn.stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("le serveur ne répond plus : {e}"))?;
    conn.stdin.flush().await.map_err(|e| format!("le serveur ne répond plus : {e}"))
}

/// Sends a request and reads lines until its answer. Requests from the
/// server get a minimal reply; logs and notifications are skipped.
async fn request(
    conn: &mut Connection,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let id = conn.next_id;
    conn.next_id += 1;
    send(conn, &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
    let read = async {
        let mut line = String::new();
        loop {
            line.clear();
            let n = conn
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
            if let Some(asked) = message.get("method").and_then(Value::as_str) {
                if let Some(their_id) = message.get("id") {
                    let reply = match asked {
                        "ping" => json!({"jsonrpc": "2.0", "id": their_id, "result": {}}),
                        "roots/list" => json!({"jsonrpc": "2.0", "id": their_id, "result": {"roots": []}}),
                        _ => json!({"jsonrpc": "2.0", "id": their_id, "error": {"code": -32601, "message": "non pris en charge par Agion"}}),
                    };
                    send(conn, &reply).await?;
                }
                continue;
            }
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let text = error["message"].as_str().unwrap_or("erreur inconnue");
                return Err(format!("le serveur a refusé {method} : {text}"));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    };
    tokio::time::timeout(timeout, read)
        .await
        .map_err(|_| format!("pas de réponse à {method} après {} s", timeout.as_secs()))?
}

fn kill(conn: &mut Connection) {
    // npx and uvx start the real server as a child: stop the whole tree.
    if let Some(pid) = conn.child.id() {
        crate::sandbox::kill_tree(pid);
    }
    let _ = conn.child.start_kill();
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
        let alive = matches!(conn.child.try_wait(), Ok(None));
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
    let conn = spawn(server).await?;
    let pid = conn.child.id();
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
            env: Default::default(),
            enabled: true,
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
        let mut server = McpServer { name: "s".into(), command: "x".into(), args: vec![], env: Default::default(), enabled: true };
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
            if matches!(conn.child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(exited, "le serveur occupé a survécu à stop");
    }
}
