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
use crate::panics::Held;

mod transport;
use transport::*;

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
        server.transport,
        server.command.trim(),
        server.args,
        server.env,
        server.cwd,
        server.url.trim(),
        server.headers,
        auth.kind,
        auth.token,
        auth.client_id,
        auth.client_secret,
        auth.scopes,
        auth.issuer
    ])
    .to_string()
}

/// Model-safe name: letters, digits, _ and -, 64 characters at most.
fn exposed_name(server: &str, tool: &str) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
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
    let names = if cfg!(windows) {
        vec![format!("{program}.exe")]
    } else {
        vec![program.to_string()]
    };
    std::env::var_os("PATH").is_some_and(|dirs| {
        std::env::split_paths(&dirs).any(|dir| names.iter().any(|name| dir.join(name).is_file()))
    })
}

/// Finds `npx` as `npx.cmd` on Windows, where spawning needs the extension.
/// `python` is missing from macOS, which has only `python3`: a server written
/// for it runs with the Python shipped with Agion, or else with `python3`.
pub(crate) fn resolve_program(program: &str) -> PathBuf {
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
                    let candidate =
                        dir.join(format!("{program}{}", extension.to_ascii_lowercase()));
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
    }
    path
}

/// The running connection of a server, started or restarted when needed,
/// returned locked so stop and discover cannot end it under the caller.
async fn connection(server: &McpServer) -> Result<Guard, String> {
    let existing = connections()
        .held()
        .get(&server.name)
        .map(|(shared, _)| shared.clone());
    if let Some(shared) = existing {
        let mut conn = shared.clone().lock_owned().await;
        let alive = conn.alive();
        // Still in the table: stop or discover did not end it while we waited.
        let listed = connections()
            .held()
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
    connections()
        .held()
        .insert(server.name.clone(), (shared, pid));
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
        Err(_)
            if !offers(&conn, "tools")
                && (offers(&conn, "resources") || offers(&conn, "prompts")) =>
        {
            Vec::new()
        }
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
    failures().held().remove(&server.name);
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
    let templates = pages(conn, "resources/templates/list", "resourceTemplates")
        .await
        .unwrap_or_default();
    let resources: Vec<Value> = resources
        .iter()
        .map(|entry| brief(entry, &["uri", "name", "description", "mimeType"]))
        .collect();
    let templates: Vec<Value> = templates
        .iter()
        .map(|entry| brief(entry, &["uriTemplate", "name", "description", "mimeType"]))
        .collect();
    Ok(json!({"resources": resources, "templates": templates}))
}

/// The text of one resource. Binary content is named, not shown.
async fn read_resource(conn: &mut Connection, args: &Value) -> Result<Value, String> {
    let uri = args["uri"]
        .as_str()
        .map(str::trim)
        .filter(|uri| !uri.is_empty())
        .ok_or("uri manquante")?;
    let result = request(conn, "resources/read", json!({"uri": uri}), CALL_TIMEOUT).await?;
    let parts: Vec<String> = result["contents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|part| match part["text"].as_str() {
            Some(text) => text.to_string(),
            None => format!(
                "[contenu binaire {} non affiché]",
                part["mimeType"].as_str().unwrap_or("inconnu")
            ),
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
            description: text(&prompt["description"])
                .chars()
                .take(MAX_DESCRIPTION)
                .collect(),
            arguments: prompt["arguments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|argument| {
                    Some(PromptArgument {
                        name: argument["name"]
                            .as_str()
                            .filter(|name| !name.is_empty())?
                            .to_string(),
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
    servers
        .iter()
        .filter(|server| server.enabled && !server.name.trim().is_empty())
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
            description: text(&resource["description"])
                .chars()
                .take(MAX_DESCRIPTION)
                .collect(),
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
    let result = request(
        &mut conn,
        "resources/read",
        json!({"uri": uri}),
        CALL_TIMEOUT,
    )
    .await?;
    let parts: Vec<&Value> = result["contents"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let mime = |part: &Value| part["mimeType"].as_str().unwrap_or_default().to_string();
    if let Some(first) = parts.iter().find(|part| part["text"].is_string()) {
        let texts: Vec<&str> = parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect();
        // A text without a type is still a text.
        let kind = Some(mime(first))
            .filter(|kind| !kind.is_empty())
            .unwrap_or("text/plain".into());
        return Ok((
            resource_file_name(title, &kind),
            texts.join("\n\n").into_bytes(),
        ));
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
    let texts = result["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| {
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
                "serveur MCP « {} » ignoré : connexion requise dans Réglages > Serveurs MCP",
                server.name
            ));
        }
    }
    let signature = signature(server);
    if let Some((_, _, error)) = failures()
        .held()
        .get(&server.name)
        .filter(|(known, when, _)| *known == signature && when.elapsed() < RETRY_AFTER)
    {
        return Err(format!(
            "serveur MCP « {} » ignoré : échec récent ({error})",
            server.name
        ));
    }
    let error = match tokio::time::timeout(DISCOVER_TIMEOUT, list_tools(server)).await {
        Ok(Ok(tools)) => return Ok(tools),
        Ok(Err(error)) => error,
        Err(_) => {
            // Cut short while listing, the connection stays in the table: end it,
            // unless another run's call holds it (then the server is not at fault).
            let mut table = connections().held();
            if table
                .get(&server.name)
                .is_some_and(|(shared, _)| shared.try_lock().is_err())
            {
                return Err(format!(
                    "serveur MCP « {} » occupé par un autre appel",
                    server.name
                ));
            }
            let entry = table.remove(&server.name);
            drop(table);
            entry.into_iter().for_each(end);
            format!("pas de réponse après {} s", DISCOVER_TIMEOUT.as_secs())
        }
    };
    failures().held().insert(
        server.name.clone(),
        (signature, std::time::Instant::now(), error.clone()),
    );
    Err(format!(
        "serveur MCP « {} » indisponible : {error}",
        server.name
    ))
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
        let mut table = connections().held();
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
    let results =
        futures_util::future::join_all(enabled.iter().map(|server| discover_one(server))).await;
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
    call_asking(servers, tool, args, &|_: String,
                                       _: Vec<Choice>|
     -> BoxFuture<
        'static,
        Option<String>,
    > { Box::pin(async { None }) })
    .await
}

/// `call`, with `ask` answering the questions of the server (input_required).
pub async fn call_asking(
    servers: &[McpServer],
    tool: &McpTool,
    args: &Value,
    ask: &Ask<'_>,
) -> Result<Value, String> {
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
    let arguments = if args.is_object() {
        args.clone()
    } else {
        json!({})
    };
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
        return Err(format!(
            "l'outil MCP a posé plus de {MAX_ROUNDS} questions : abandon"
        ));
    }
    tool_output(result)
}

/// The user's answers to the questions of an input_required result.
async fn answers(questions: &Value, ask: &Ask<'_>) -> Result<Value, String> {
    let mut answers = serde_json::Map::new();
    for (key, question) in questions.as_object().into_iter().flatten() {
        let (field, choices) = choices(question)
            .ok_or("l'outil MCP pose une question qu'Agion ne sait pas afficher")?;
        let message = question["params"]["message"]
            .as_str()
            .unwrap_or("Le serveur demande ton accord.");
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
    if question["method"] != "elicitation/create"
        || params["mode"].as_str().is_some_and(|mode| mode != "form")
    {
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
            let label = schema["enumNames"][index]
                .as_str()
                .unwrap_or(&value)
                .to_string();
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
        return Err(if text.is_empty() {
            "l'outil MCP a échoué".into()
        } else {
            text
        });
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
                    .unwrap_or_else(|| {
                        format!(
                            "[ressource {}]",
                            item["resource"]["uri"].as_str().unwrap_or("?")
                        )
                    }),
            ),
            Some("resource_link") => {
                parts.push(format!("[lien {}]", item["uri"].as_str().unwrap_or("?")))
            }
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
    failures().held().clear();
    let removed = connections().held().remove(name);
    if let Some(entry) = removed {
        end(entry);
    }
}

/// Called when Agion exits: no MCP server outlives it.
pub fn stop_all() {
    let table: Vec<_> = connections()
        .held()
        .drain()
        .map(|(_, entry)| entry)
        .collect();
    table.into_iter().for_each(end);
}

#[cfg(test)]
pub(crate) mod tests;
