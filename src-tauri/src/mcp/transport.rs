//! Connections to MCP servers, over stdio or HTTP.

use super::*;

pub(super) struct Connection {
    /// Settings it was opened with: a change opens a new one.
    pub(super) signature: String,
    pub(super) link: Link,
    pub(super) next_id: u64,
    pub(super) tools: Option<Vec<McpTool>>,
    /// What the server said it offers when the connection opened; Null when
    /// it said nothing.
    pub(super) capabilities: Value,
}

pub(super) enum Link {
    Stdio(Process),
    Http(Http),
}

/// A server Agion started, spoken to over its standard streams.
pub(super) struct Process {
    pub(super) child: Child,
    pub(super) stdin: ChildStdin,
    pub(super) stdout: BufReader<ChildStdout>,
    pub(super) stderr: Arc<Mutex<String>>,
}

/// A server reached by its address (Streamable HTTP).
pub(super) struct Http {
    pub(super) client: reqwest::Client,
    pub(super) server: McpServer,
    /// Mcp-Session-Id given by the server at initialize.
    pub(super) session: Option<String>,
    /// Version agreed at initialize, sent back on every request.
    pub(super) protocol: Option<String>,
    /// The server forgot the session: open a new connection next time.
    pub(super) broken: bool,
}

impl Connection {
    pub(super) fn alive(&mut self) -> bool {
        match &mut self.link {
            Link::Stdio(process) => matches!(process.child.try_wait(), Ok(None)),
            Link::Http(http) => !http.broken,
        }
    }

    pub(super) fn pid(&self) -> Option<u32> {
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

pub(super) fn stderr_tail(process: &Process) -> String {
    let text = process.stderr.held();
    let count = text.chars().count();
    text.chars()
        .skip(count.saturating_sub(600))
        .collect::<String>()
        .trim()
        .to_string()
}

pub(super) fn server_command(server: &McpServer) -> tokio::process::Command {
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

pub(super) async fn open(server: &McpServer) -> Result<Connection, String> {
    let secrets = server
        .headers
        .values()
        .chain(server.env.values())
        .chain([&server.auth.token, &server.auth.client_secret]);
    if secrets
        .into_iter()
        .any(|value| crate::vault::is_closed(value))
    {
        return Err(crate::vault::LOCKED.into());
    }
    if server.is_http() {
        return open_http(server).await;
    }
    open_stdio(server).await
}

pub(super) async fn open_stdio(server: &McpServer) -> Result<Connection, String> {
    let command = server.command.trim();
    if command.is_empty() {
        return Err("commande du serveur vide".into());
    }
    let mut child = server_command(server)
        .spawn()
        .map_err(|e| format!("impossible de lancer « {command} » : {e}"))?;
    let stdin = child.stdin.take().ok_or("entrée du serveur indisponible")?;
    let stdout = BufReader::new(
        child
            .stdout
            .take()
            .ok_or("sortie du serveur indisponible")?,
    );
    let stderr = collect_stderr(&mut child);
    let mut conn = Connection {
        signature: signature(server),
        link: Link::Stdio(Process {
            child,
            stdin,
            stdout,
            stderr,
        }),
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
            return Err(if detail.is_empty() {
                error
            } else {
                format!("{error} : {detail}")
            });
        }
    }
    notify(&mut conn, "notifications/initialized").await?;
    Ok(conn)
}

/// The last few thousand characters the server wrote to its stderr.
pub(super) fn collect_stderr(child: &mut Child) -> Arc<Mutex<String>> {
    let stderr = Arc::new(Mutex::new(String::new()));
    if let Some(mut pipe) = child.stderr.take() {
        let sink = stderr.clone();
        tokio::spawn(async move {
            let mut buffer = [0u8; 2048];
            while let Ok(n) = pipe.read(&mut buffer).await {
                if n == 0 {
                    break;
                }
                keep_tail(&mut sink.held(), &String::from_utf8_lossy(&buffer[..n]));
            }
        });
    }
    stderr
}

/// Appends `more` to `text`, cut back to its last 4 000 bytes past 8 000.
pub(super) fn keep_tail(text: &mut String, more: &str) {
    text.push_str(more);
    if text.len() > 8_000 {
        let cut = text.len() - 4_000;
        let cut = (cut..text.len())
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(cut);
        text.drain(..cut);
    }
}

pub(super) fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL,
        "capabilities": {},
        "clientInfo": {"name": "agion", "version": env!("CARGO_PKG_VERSION")}
    })
}

pub(super) async fn open_http(server: &McpServer) -> Result<Connection, String> {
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
        link: Link::Http(Http {
            client,
            server: server.clone(),
            session: None,
            protocol: Some(MODERN.into()),
            broken: false,
        }),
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
    let Link::Http(http) = &mut conn.link else {
        unreachable!()
    };
    http.protocol = None;
    http.session = None;
    let message =
        json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": initialize_params()});
    let answer = tokio::time::timeout(
        START_TIMEOUT,
        http_exchange(http, &message, id, &mut conn.tools),
    )
    .await
    .map_err(|_| {
        format!(
            "pas de réponse à initialize après {} s",
            START_TIMEOUT.as_secs()
        )
    })??;
    match answer {
        Ok(result) => {
            http.protocol = Some(
                result["protocolVersion"]
                    .as_str()
                    .unwrap_or(PROTOCOL)
                    .to_string(),
            );
            conn.capabilities = result["capabilities"].clone();
            notify(&mut conn, "notifications/initialized").await?;
        }
        // Stateless servers (Google Workspace) answer without a session: carry on.
        Err(error) => crate::note!("MCP {} sans initialize : {error}", server.name),
    }
    Ok(conn)
}

/// Reply to a request the server sends us: only ping and roots are known.
/// A changed tool list makes the cached one stale.
pub(super) fn reply_to(message: &Value, tools: &mut Option<Vec<McpTool>>) -> Option<Value> {
    let asked = message.get("method").and_then(Value::as_str)?;
    if asked == "notifications/tools/list_changed" {
        *tools = None;
    }
    let their_id = message.get("id")?;
    Some(match asked {
        "ping" => json!({"jsonrpc": "2.0", "id": their_id, "result": {}}),
        "roots/list" => json!({"jsonrpc": "2.0", "id": their_id, "result": {"roots": []}}),
        _ => {
            json!({"jsonrpc": "2.0", "id": their_id, "error": {"code": -32601, "message": "non pris en charge par Agion"}})
        }
    })
}

/// The result of a response, or the error the server gave.
pub(super) fn outcome(message: &Value) -> Result<Value, String> {
    match message.get("error") {
        Some(error) => Err(error["message"]
            .as_str()
            .unwrap_or("erreur inconnue")
            .to_string()),
        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
    }
}

pub(super) async fn send(process: &mut Process, message: &Value) -> Result<(), String> {
    let mut line = message.to_string();
    line.push('\n');
    process
        .stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("le serveur ne répond plus : {e}"))?;
    process
        .stdin
        .flush()
        .await
        .map_err(|e| format!("le serveur ne répond plus : {e}"))
}

pub(super) async fn notify(conn: &mut Connection, method: &str) -> Result<(), String> {
    let message = json!({"jsonrpc": "2.0", "method": method});
    match &mut conn.link {
        Link::Stdio(process) => send(process, &message).await,
        Link::Http(http) => http_post(http, &message).await.map(|_| ()),
    }
}

/// Sends a request and waits for its answer. Requests from the server get a
/// minimal reply; logs and notifications are skipped.
pub(super) async fn request(
    conn: &mut Connection,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let id = conn.next_id;
    conn.next_id += 1;
    let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    let answer = match &mut conn.link {
        Link::Stdio(process) => {
            tokio::time::timeout(
                timeout,
                stdio_exchange(process, &message, id, &mut conn.tools),
            )
            .await
        }
        Link::Http(http) => {
            tokio::time::timeout(timeout, http_exchange(http, &message, id, &mut conn.tools)).await
        }
    };
    answer
        .map_err(|_| format!("pas de réponse à {method} après {} s", timeout.as_secs()))??
        .map_err(|error| format!("le serveur a refusé {method} : {error}"))
}

/// Outer error: the exchange failed. Inner: the server answered with an error.
pub(super) type Exchange = Result<Result<Value, String>, String>;

pub(super) async fn stdio_exchange(
    process: &mut Process,
    message: &Value,
    id: u64,
    tools: &mut Option<Vec<McpTool>>,
) -> Exchange {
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
pub(super) async fn http_post(
    http: &mut Http,
    message: &Value,
) -> Result<reqwest::Response, String> {
    let request = http_request(http, message).await?;
    let response = request
        .send()
        .await
        .map_err(|e| format!("serveur injoignable : {e}"))?;
    if let Some(session) = response
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
    {
        http.session = Some(session.to_string());
    }
    checked(http, response).await
}

/// The POST of `message`, with the server's headers, session, version and credentials.
pub(super) async fn http_request(
    http: &Http,
    message: &Value,
) -> Result<reqwest::RequestBuilder, String> {
    let server = &http.server;
    let mut request = http.client.post(server.url.trim()).header(
        reqwest::header::ACCEPT,
        "application/json, text/event-stream",
    );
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
pub(super) fn stamped(
    request: reqwest::RequestBuilder,
    message: &Value,
) -> reqwest::RequestBuilder {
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
    if let Some(name) = message["params"]["name"]
        .as_str()
        .filter(|_| method == "tools/call")
    {
        request = request.header("Mcp-Name", name);
    }
    request.json(&message)
}

/// The response if the server accepted the request, else why not. A 404 on a
/// session marks the link broken.
pub(super) async fn checked(
    http: &mut Http,
    response: reqwest::Response,
) -> Result<reqwest::Response, String> {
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

pub(super) fn auth_refused(server: &McpServer, status: reqwest::StatusCode) -> String {
    match server.auth.kind.as_str() {
        "oauth" => format!(
            "connexion requise ({status}) : clique sur « Se connecter » pour {} dans Réglages > Serveurs MCP",
            server.name
        ),
        "bearer" => format!("jeton refusé ({status}) : vérifie le jeton de {} dans les réglages", server.name),
        _ => format!("ce serveur demande une connexion ({status}) : choisis une authentification dans les réglages"),
    }
}

/// Sends a request over HTTP and reads its answer, as JSON or as a stream of
/// server-sent events.
pub(super) async fn http_exchange(
    http: &mut Http,
    message: &Value,
    id: u64,
    tools: &mut Option<Vec<McpTool>>,
) -> Exchange {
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
            let Some(message) =
                event_message(&String::from_utf8_lossy(&event).replace("\r\n", "\n"))
            else {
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
pub(super) fn event_end(buffer: &[u8]) -> Option<usize> {
    let lf = buffer
        .windows(2)
        .position(|w| w == b"\n\n")
        .map(|at| at + 2);
    let crlf = buffer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|at| at + 4);
    lf.into_iter().chain(crlf).min()
}

/// The answer to request `id` in a JSON body, alone or in a batch.
pub(super) async fn json_answer(response: reqwest::Response, id: u64) -> Exchange {
    let body: Value = response
        .json()
        .await
        .map_err(|e| format!("réponse illisible : {e}"))?;
    let found = match &body {
        Value::Array(items) => items
            .iter()
            .find(|item| item["id"].as_u64() == Some(id))
            .cloned(),
        other => Some(other.clone()),
    };
    Ok(outcome(&found.ok_or("réponse sans résultat")?))
}

/// The JSON message in the data lines of one server-sent event.
pub(super) fn event_message(event: &str) -> Option<Value> {
    let data: Vec<&str> = event
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|data| data.strip_prefix(' ').unwrap_or(data))
        .collect();
    serde_json::from_str::<Value>(&data.join("\n")).ok()
}

pub(super) fn kill(conn: &mut Connection) {
    if let Link::Stdio(process) = &mut conn.link {
        // npx and uvx start the real server as a child: stop the whole tree.
        if let Some(pid) = process.child.id() {
            crate::sandbox::kill_tree(pid);
        }
        let _ = process.child.start_kill();
    }
}

/// Ends a connection taken out of the table, by its PID when a call holds it.
pub(super) fn end((shared, pid): (Shared, Option<u32>)) {
    match shared.try_lock() {
        Ok(mut conn) => kill(&mut conn),
        Err(_) => {
            if let Some(pid) = pid {
                crate::sandbox::kill_tree(pid);
            }
        }
    }
}
