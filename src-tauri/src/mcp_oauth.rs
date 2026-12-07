//! OAuth sign-in for http MCP servers: authorization code with PKCE and a
//! loopback redirect (RFC 8252). The authorization server is given in the
//! settings or found from the server's metadata (RFC 9728, RFC 8414); without
//! a client id, Agion registers itself (RFC 7591). Tokens are kept in
//! mcp-tokens.json, apart from the settings, and refreshed when they expire.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;

use crate::config::McpServer;

const FILE: &str = "mcp-tokens.json";
/// How long the browser has to come back.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Unix time, in seconds.
    pub expires_at: Option<i64>,
    pub scope: Option<String>,
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    /// Resource indicator (RFC 8707) sent at sign-in, sent again on refresh.
    pub resource: Option<String>,
    /// Server address the tokens were given for.
    pub url: String,
    /// Servers signed in through these tokens.
    pub servers: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub connected: bool,
    /// Can renew itself without a new sign-in.
    pub renewable: bool,
}

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Where the tokens live: the app data folder, set once at start-up.
pub fn init(data_dir: &Path) {
    let _ = DATA_DIR.set(data_dir.to_path_buf());
}

fn store() -> Result<PathBuf, String> {
    DATA_DIR
        .get()
        .map(|dir| dir.join(FILE))
        .ok_or_else(|| "dossier de l'application inconnu".into())
}

/// Serializes the read-modify-write of the token file.
fn file_lock() -> &'static Mutex<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    &LOCK
}

fn load() -> HashMap<String, Tokens> {
    store()
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn update(change: impl FnOnce(&mut HashMap<String, Tokens>)) -> Result<(), String> {
    let _guard = file_lock().lock().unwrap();
    let path = store()?;
    let mut all = load();
    change(&mut all);
    let data = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&tmp, data).map_err(|e| format!("enregistrement des jetons : {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("enregistrement des jetons : {e}")
    })
}

/// Servers with the same authorization server and client share one sign-in
/// (Gmail, Drive and Agenda with one Google client); others have their own.
fn shared_key(server: &McpServer) -> Option<String> {
    let (issuer, client) = (server.auth.issuer.trim(), server.auth.client_id.trim());
    (!issuer.is_empty() && !client.is_empty()).then(|| format!("{issuer}|{client}"))
}

fn store_key(server: &McpServer) -> String {
    shared_key(server).unwrap_or_else(|| server.name.clone())
}

/// Tokens of a server: shared ones for its client, its own ones if they were
/// given for its current address.
pub fn tokens(server: &McpServer) -> Option<Tokens> {
    let shared = shared_key(server).is_some();
    load()
        .remove(&store_key(server))
        .filter(|tokens| (shared || tokens.url == server.url.trim()) && !tokens.access_token.is_empty())
}

pub fn status(server: &McpServer) -> Status {
    match tokens(server) {
        Some(tokens) => Status { connected: true, renewable: tokens.refresh_token.is_some() },
        None => Status { connected: false, renewable: false },
    }
}

/// Signs `server` out, with every server sharing its sign-in.
pub fn disconnect(server: &McpServer) -> Result<(), String> {
    // By key too: a renamed server is no longer in the servers list.
    let key = store_key(server);
    update(|all| {
        all.retain(|stored, tokens| *stored != key && !tokens.servers.contains(&server.name));
    })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Access token for a request, renewed when it expires within a minute.
/// None: never signed in, the server decides whether it needs one.
pub async fn access_token(server: &McpServer, http: &reqwest::Client) -> Result<Option<String>, String> {
    let Some(mut tokens) = tokens(server) else {
        return Ok(None);
    };
    let fresh = tokens.expires_at.map_or(true, |at| at > now() + 60);
    let Some(refresh) = tokens.refresh_token.clone().filter(|_| !fresh) else {
        // Expired with nothing to renew it: the server will ask to sign in again.
        return Ok(Some(tokens.access_token));
    };
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh.clone()),
        ("client_id", tokens.client_id.clone()),
    ];
    form.extend(tokens.client_secret.clone().map(|secret| ("client_secret", secret)));
    form.extend(tokens.resource.clone().map(|resource| ("resource", resource)));
    let answer = post_form(http, &tokens.token_endpoint, &form)
        .await
        .map_err(|e| format!("renouvellement de la connexion à {} impossible ({e}) : reconnecte-toi", server.name))?;
    apply(&mut tokens, &answer)?;
    let (key, saved) = (store_key(server), tokens.clone());
    update(|all| {
        // A sign-out or a new sign-in during the call wins over this refresh.
        if all.get(&key).and_then(|old| old.refresh_token.as_ref()) == Some(&refresh) {
            all.insert(key, saved);
        }
    })?;
    Ok(Some(tokens.access_token))
}

fn apply(tokens: &mut Tokens, answer: &Value) -> Result<(), String> {
    tokens.access_token = answer["access_token"]
        .as_str()
        .ok_or("réponse sans access_token")?
        .to_string();
    // Servers that rotate refresh tokens send a new one; others keep the old one.
    if let Some(refresh) = answer["refresh_token"].as_str() {
        tokens.refresh_token = Some(refresh.to_string());
    }
    tokens.expires_at = answer["expires_in"].as_i64().map(|secs| now() + secs);
    if let Some(scope) = answer["scope"].as_str() {
        tokens.scope = Some(scope.to_string());
    }
    Ok(())
}

async fn post_form(http: &reqwest::Client, endpoint: &str, form: &[(&str, String)]) -> Result<Value, String> {
    let response = http
        .post(endpoint)
        .header(reqwest::header::ACCEPT, "application/json")
        .form(form)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("serveur d'autorisation injoignable : {e}"))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if let Some(error) = body["error"].as_str() {
        let detail = body["error_description"].as_str().unwrap_or("");
        return Err(format!("{error} {detail}").trim().to_string());
    }
    if !status.is_success() {
        return Err(format!("le serveur d'autorisation a répondu {status}"));
    }
    Ok(body)
}

async fn get_json(http: &reqwest::Client, url: &str) -> Result<Value, String> {
    let response = http
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(response.status().to_string());
    }
    response.json().await.map_err(|e| e.to_string())
}

/// Metadata addresses of `base`: the well-known segment goes before the
/// path (RFC 8414, RFC 9728), then at the root.
fn well_known(base: &Url, suffix: &str) -> Vec<String> {
    let origin = base.origin().ascii_serialization();
    let path = base.path().trim_end_matches('/');
    let mut urls = Vec::new();
    if !path.is_empty() {
        urls.push(format!("{origin}/.well-known/{suffix}{path}"));
    }
    urls.push(format!("{origin}/.well-known/{suffix}"));
    if suffix == "openid-configuration" && !path.is_empty() {
        urls.push(format!("{origin}{path}/.well-known/{suffix}"));
    }
    urls
}

#[derive(Debug)]
struct AuthServer {
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
}

/// The authorization server of `server`, and the resource to ask a token for.
async fn find_auth_server(http: &reqwest::Client, server: &McpServer) -> Result<(AuthServer, Option<String>), String> {
    let (issuer, resource) = if !server.auth.issuer.trim().is_empty() {
        (server.auth.issuer.trim().to_string(), None)
    } else {
        let url = Url::parse(server.url.trim()).map_err(|e| format!("adresse invalide : {e}"))?;
        let mut found = None;
        for candidate in well_known(&url, "oauth-protected-resource") {
            if let Ok(meta) = get_json(http, &candidate).await {
                if let Some(issuer) = meta["authorization_servers"][0].as_str() {
                    let resource = meta["resource"].as_str().unwrap_or(server.url.trim()).to_string();
                    found = Some((issuer.to_string(), Some(resource)));
                    break;
                }
            }
        }
        // Servers of the 2025-03 specification: the server is its own issuer.
        found.unwrap_or_else(|| (url.origin().ascii_serialization(), None))
    };
    let issuer_url = Url::parse(&issuer).map_err(|e| format!("serveur d'autorisation invalide : {e}"))?;
    let candidates = well_known(&issuer_url, "oauth-authorization-server")
        .into_iter()
        .chain(well_known(&issuer_url, "openid-configuration"));
    for candidate in candidates {
        let Ok(meta) = get_json(http, &candidate).await else {
            continue;
        };
        if let (Some(authorize), Some(token)) = (
            meta["authorization_endpoint"].as_str(),
            meta["token_endpoint"].as_str(),
        ) {
            // Agion y envoie le code, le vérificateur PKCE et le secret client.
            secure_endpoint(token, "du jeton")?;
            let registration = meta["registration_endpoint"].as_str();
            if let Some(registration) = registration {
                secure_endpoint(registration, "d'enregistrement")?;
            }
            return Ok((
                AuthServer {
                    authorization_endpoint: authorize.to_string(),
                    token_endpoint: token.to_string(),
                    registration_endpoint: registration.map(str::to_string),
                },
                resource,
            ));
        }
    }
    Err(format!("aucune configuration OAuth trouvée pour {issuer}"))
}

/// Registers Agion with the authorization server (RFC 7591).
async fn register(http: &reqwest::Client, endpoint: &str, redirect: &str) -> Result<(String, Option<String>), String> {
    let response = http
        .post(endpoint)
        .json(&json!({
            "client_name": "Agion",
            "redirect_uris": [redirect],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none"
        }))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("enregistrement du client impossible : {e}"))?;
    let body: Value = response.json().await.unwrap_or(Value::Null);
    let id = body["client_id"]
        .as_str()
        .ok_or_else(|| format!("enregistrement du client refusé : {}", body["error"].as_str().unwrap_or("réponse invalide")))?;
    Ok((id.to_string(), body["client_secret"].as_str().map(str::to_string)))
}

fn random() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

async fn answer_browser(socket: &mut tokio::net::TcpStream, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Agion</title><p style=\"font:16px system-ui;margin:3em\">{}</p>",
        escape_html(text)
    );
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(reply.as_bytes()).await;
}

/// Waits for the browser to come back to the loopback address with the code.
async fn wait_for_code(listener: &tokio::net::TcpListener, state: &str) -> Result<String, String> {
    loop {
        let (mut socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let mut buffer = vec![0u8; 8192];
        let n = socket.read(&mut buffer).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buffer[..n]).to_string();
        let target = request.lines().next().and_then(|line| line.split_whitespace().nth(1)).unwrap_or("/");
        let params: HashMap<String, String> = Url::parse(&format!("http://127.0.0.1{target}"))
            .map(|url| url.query_pairs().into_owned().collect())
            .unwrap_or_default();
        // The browser also asks for /favicon.ico.
        if !params.contains_key("code") && !params.contains_key("error") {
            let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            continue;
        }
        if params.get("state").map(String::as_str) != Some(state) {
            answer_browser(&mut socket, "Réponse de connexion invalide. Recommence depuis Agion.").await;
            return Err("réponse de connexion invalide (state)".into());
        }
        if let Some(error) = params.get("error") {
            let detail = params.get("error_description").cloned().unwrap_or_default();
            answer_browser(&mut socket, &format!("Connexion refusée : {error} {detail}")).await;
            return Err(format!("connexion refusée par le service : {error} {detail}").trim().to_string());
        }
        answer_browser(&mut socket, "Connexion réussie. Tu peux fermer cet onglet et revenir dans Agion.").await;
        return Ok(params["code"].clone());
    }
}

/// Signs in to `server`: opens the browser with `open_browser` and waits for
/// the code, then keeps the tokens.
pub async fn connect(
    server: &McpServer,
    http: &reqwest::Client,
    open_browser: impl FnOnce(&str) -> Result<(), String>,
) -> Result<Status, String> {
    if !server.is_http() || server.auth.kind != "oauth" {
        return Err("ce serveur n'utilise pas de connexion OAuth".into());
    }
    let (auth_server, resource) = find_auth_server(http, server).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("port local indisponible : {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let (client_id, client_secret) = client_for(http, server, &auth_server, &redirect).await?;
    let verifier = random();
    let state = random();
    let url = authorize_url(server, &auth_server.authorization_endpoint, &client_id, &redirect, &state, &verifier, resource.as_deref())?;
    open_browser(url.as_str())?;
    let code = tokio::time::timeout(SIGN_IN_TIMEOUT, wait_for_code(&listener, &state))
        .await
        .map_err(|_| "connexion abandonnée : le navigateur n'est pas revenu en 5 minutes".to_string())??;
    let mut tokens = Tokens {
        token_endpoint: auth_server.token_endpoint,
        client_id,
        client_secret,
        resource,
        url: server.url.trim().to_string(),
        ..Default::default()
    };
    exchange_code(http, &mut tokens, code, redirect, verifier).await?;
    save(server, tokens)?;
    // The open connection still carries the old credentials.
    crate::mcp::stop(&server.name);
    Ok(status(server))
}

/// The client id and secret given in the settings, or registered when none is given.
async fn client_for(
    http: &reqwest::Client,
    server: &McpServer,
    auth_server: &AuthServer,
    redirect: &str,
) -> Result<(String, Option<String>), String> {
    if !server.auth.client_id.trim().is_empty() {
        let secret = server.auth.client_secret.trim();
        return Ok((server.auth.client_id.trim().to_string(), (!secret.is_empty()).then(|| secret.to_string())));
    }
    let endpoint = auth_server.registration_endpoint.as_deref().ok_or(
        "ce service n'attribue pas d'identifiant automatiquement : renseigne l'ID client OAuth (et son secret)",
    )?;
    register(http, endpoint, redirect).await
}

/// The authorization address the browser opens: PKCE S256, scopes, and the
/// resource only when one was discovered.
fn authorize_url(
    server: &McpServer,
    endpoint: &str,
    client_id: &str,
    redirect: &str,
    state: &str,
    verifier: &str,
    resource: Option<&str>,
) -> Result<Url, String> {
    // The system opens it: another scheme could launch a program.
    let mut url = secure_endpoint(endpoint, "d'autorisation")?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect)
            .append_pair("state", state)
            .append_pair("code_challenge", &challenge(verifier))
            .append_pair("code_challenge_method", "S256");
        let scopes: Vec<&str> = server.auth.scopes.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if !scopes.is_empty() {
            query.append_pair("scope", &scopes.join(" "));
        }
        if let Some(resource) = resource {
            query.append_pair("resource", resource);
        }
        // Google gives a refresh token only for offline access, and again only with consent.
        if url_host(endpoint) == "accounts.google.com" {
            query.append_pair("access_type", "offline").append_pair("prompt", "consent");
        }
    }
    Ok(url)
}

/// `endpoint` lu, seulement en https ou sur cette machine.
fn secure_endpoint(endpoint: &str, what: &str) -> Result<Url, String> {
    let url = Url::parse(endpoint).map_err(|e| format!("adresse {what} invalide : {e}"))?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err(format!("adresse {what} refusée : {endpoint} n'est pas en https"));
    }
    Ok(url)
}

/// Trades the code for tokens at the token endpoint of `tokens`.
async fn exchange_code(
    http: &reqwest::Client,
    tokens: &mut Tokens,
    code: String,
    redirect: String,
    verifier: String,
) -> Result<(), String> {
    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", redirect),
        ("client_id", tokens.client_id.clone()),
        ("code_verifier", verifier),
    ];
    form.extend(tokens.client_secret.clone().map(|secret| ("client_secret", secret)));
    form.extend(tokens.resource.clone().map(|resource| ("resource", resource)));
    let answer = post_form(http, &tokens.token_endpoint, &form)
        .await
        .map_err(|e| format!("échange du code refusé : {e}"))?;
    apply(tokens, &answer)
}

/// Keeps the tokens under the key `server` shares, adding it to their servers.
fn save(server: &McpServer, mut tokens: Tokens) -> Result<(), String> {
    let key = store_key(server);
    update(|all| {
        tokens.servers = all.get(&key).map(|old| old.servers.clone()).unwrap_or_default();
        if !tokens.servers.contains(&server.name) {
            tokens.servers.push(server.name.clone());
        }
        all.insert(key, tokens);
    })
}

fn url_host(url: &str) -> String {
    Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::McpAuth;

    #[test]
    fn metadata_addresses_follow_the_rfcs() {
        let url = Url::parse("https://mcp.example.com/v2/mcp").unwrap();
        assert_eq!(
            well_known(&url, "oauth-protected-resource"),
            [
                "https://mcp.example.com/.well-known/oauth-protected-resource/v2/mcp",
                "https://mcp.example.com/.well-known/oauth-protected-resource"
            ]
        );
        let google = Url::parse("https://accounts.google.com").unwrap();
        assert_eq!(
            well_known(&google, "openid-configuration"),
            ["https://accounts.google.com/.well-known/openid-configuration"]
        );
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    /// L'adresse du jeton reçoit le code et le secret : https, comme la page d'autorisation.
    #[tokio::test]
    async fn metadata_endpoints_must_be_https() {
        assert!(secure_endpoint("https://auth.example.com/token", "du jeton").is_ok());
        assert!(secure_endpoint("http://127.0.0.1:9/token", "du jeton").is_ok());
        assert!(secure_endpoint("http://auth.example.com/token", "du jeton").is_err());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let meta = json!({
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": "http://auth.example.com/token"
        })
        .to_string();
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let _ = read_request(&mut socket).await;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{meta}",
                    meta.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        let mut server = McpServer::default();
        server.auth.issuer = issuer;
        let error = find_auth_server(&reqwest::Client::new(), &server).await.unwrap_err();
        assert!(error.contains("auth.example.com"), "{error}");
        task.abort();
    }

    /// A small authorization server and MCP server in one: metadata,
    /// registration, an authorize page that redirects at once, a token
    /// endpoint, and tools that need the token.
    async fn fake_service() -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let origin = base.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { return };
                tokio::spawn(serve(socket, origin.clone()));
            }
        });
        (base, task)
    }

    /// Status, content type, body and redirect of a fake answer.
    type Reply = (&'static str, &'static str, String, Option<String>);

    async fn serve(mut socket: tokio::net::TcpStream, origin: String) {
        let Some(text) = read_request(&mut socket).await else { return };
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let Some((status, kind, reply, location)) = route(&origin, head, body) else {
            // A notification: nothing to answer. The socket closes after this, and the
            // client must hear it, or it sends its next request on a dead connection.
            let _ = socket
                .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            return;
        };
        let location = location.map(|l| format!("Location: {l}\r\n")).unwrap_or_default();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
    }

    /// The whole request, once its body has come in; None if the client left.
    async fn read_request(socket: &mut tokio::net::TcpStream) -> Option<String> {
        let mut raw = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            if n == 0 {
                return None;
            }
            raw.extend_from_slice(&buffer[..n]);
            let text = String::from_utf8_lossy(&raw).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let length = text[..end]
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                    .unwrap_or(0);
                if raw.len() >= end + 4 + length {
                    return Some(text);
                }
            }
        }
    }

    fn route(origin: &str, head: &str, body: &str) -> Option<Reply> {
        let target = head.lines().next().unwrap().split_whitespace().nth(1).unwrap().to_string();
        let authorized = head.lines().any(|l| l.eq_ignore_ascii_case("authorization: Bearer jeton-1"));
        Some(match target.split('?').next().unwrap() {
            "/.well-known/oauth-protected-resource/mcp" => (
                "200 OK", "application/json",
                json!({"resource": format!("{origin}/mcp"), "authorization_servers": [origin]}).to_string(), None,
            ),
            "/.well-known/oauth-authorization-server" => (
                "200 OK", "application/json",
                json!({
                    "authorization_endpoint": format!("{origin}/authorize"),
                    "token_endpoint": format!("{origin}/token"),
                    "registration_endpoint": format!("{origin}/register")
                }).to_string(), None,
            ),
            "/register" => ("201 Created", "application/json", json!({"client_id": "agion-1"}).to_string(), None),
            "/authorize" => authorize(origin, &target),
            "/token" if body.contains("grant_type=refresh_token") => refreshed(body),
            "/token" => {
                assert!(body.contains("code_verifier="), "{body}");
                assert!(body.contains("client_id=agion-1") || body.contains("client_id=client-1"), "{body}");
                ("200 OK", "application/json", json!({"access_token": "jeton-1", "refresh_token": "r-1", "expires_in": 3600}).to_string(), None)
            }
            "/mcp" if !authorized => ("401 Unauthorized", "text/plain", String::new(), None),
            "/mcp" => return mcp(body),
            _ => ("404 Not Found", "text/plain", String::new(), None),
        })
    }

    /// Checks the authorize request, then redirects at once to Agion.
    fn authorize(origin: &str, target: &str) -> Reply {
        let query: HashMap<String, String> = Url::parse(&format!("{origin}{target}")).unwrap().query_pairs().into_owned().collect();
        assert_eq!(query["code_challenge_method"], "S256");
        match query["client_id"].as_str() {
            // Registered after discovery: a token for the resource found.
            "agion-1" => assert_eq!(query["resource"], format!("{origin}/mcp")),
            // Client and issuer given in the settings: no resource.
            "client-1" => assert!(!query.contains_key("resource")),
            other => panic!("client inconnu : {other}"),
        }
        let back = format!("{}/?code=code-1&state={}", query["redirect_uri"], query["state"]);
        ("302 Found", "text/plain", String::new(), Some(back))
    }

    /// A refresh; "r-out" stands for a sign-out while the call is under way.
    fn refreshed(body: &str) -> Reply {
        if body.contains("refresh_token=r-out") {
            update(|all| {
                all.remove("refresh-test");
            })
            .unwrap();
        }
        ("200 OK", "application/json", json!({"access_token": "jeton-2", "expires_in": 3600}).to_string(), None)
    }

    /// The MCP answer to `body`; None for a notification.
    fn mcp(body: &str) -> Option<Reply> {
        let message: Value = serde_json::from_str(body).unwrap();
        let result = match message["method"].as_str().unwrap() {
            "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
            "tools/list" => json!({"tools": [{"name": "whoami", "inputSchema": {"type": "object"}}]}),
            "tools/call" => json!({"content": [{"type": "text", "text": "connecté"}]}),
            _ => return None,
        };
        // As a stream of events, the way many servers answer.
        let event = format!("event: message\ndata: {}\n\n", json!({"jsonrpc": "2.0", "id": message["id"], "result": result}));
        Some(("200 OK", "text/event-stream", event, None))
    }

    /// One store for every test: `init` keeps the first folder it is given.
    fn init_store() {
        static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
        init(DIR.get_or_init(|| tempfile::tempdir().unwrap()).path());
    }

    /// A "browser" that follows the authorize redirect back to Agion.
    fn browser(url: &str) -> Result<(), String> {
        let url = url.to_string();
        tokio::spawn(async move {
            let _ = reqwest::get(url).await;
        });
        Ok(())
    }

    #[tokio::test]
    async fn signs_in_then_calls_a_tool_that_needs_the_token() {
        init_store();
        let (base, service) = fake_service().await;
        let server = McpServer {
            name: "oauth-test".into(),
            transport: "http".into(),
            url: format!("{base}/mcp"),
            auth: McpAuth { kind: "oauth".into(), ..Default::default() },
            enabled: true,
            ..Default::default()
        };
        // Before signing in, the server refuses and says what to do.
        let refused = crate::mcp::list_tools(&server).await.unwrap_err();
        assert!(refused.contains("Se connecter"), "{refused}");
        // ...and a run does not offer its tools.
        let (tools, errors) = crate::mcp::discover(std::slice::from_ref(&server)).await;
        assert!(tools.is_empty() && errors[0].contains("connexion requise"), "{errors:?}");

        let http = reqwest::Client::new();
        let signed_in = connect(&server, &http, browser).await.unwrap();
        assert!(signed_in.connected && signed_in.renewable);

        let (tools, errors) = crate::mcp::discover(std::slice::from_ref(&server)).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(tools[0].name, "mcp__oauth-test__whoami");
        let answer = crate::mcp::call(std::slice::from_ref(&server), &tools[0], &json!({})).await.unwrap();
        assert_eq!(answer["content"], "connecté");

        disconnect(&server).unwrap();
        assert!(!status(&server).connected);
        crate::mcp::stop("oauth-test");
        service.abort();
    }

    #[tokio::test]
    async fn one_sign_in_serves_every_google_service() {
        init_store();
        let (base, service) = fake_service().await;
        let google = |name: &str, path: &str| McpServer {
            name: name.into(),
            transport: "http".into(),
            url: format!("{base}{path}"),
            auth: McpAuth {
                kind: "oauth".into(),
                issuer: base.clone(),
                client_id: "client-1".into(),
                ..Default::default()
            },
            enabled: true,
            ..Default::default()
        };
        let (gmail, agenda) = (google("gmail-test", "/mcp"), google("agenda-test", "/mcp?service=agenda"));
        assert!(!status(&agenda).connected);

        let http = reqwest::Client::new();
        connect(&gmail, &http, browser).await.unwrap();
        // Signed in through Gmail only, Agenda is connected too, at its own address.
        assert!(status(&agenda).connected);
        let (tools, errors) = crate::mcp::discover(std::slice::from_ref(&agenda)).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(tools[0].name, "mcp__agenda-test__whoami");
        let answer = crate::mcp::call(std::slice::from_ref(&agenda), &tools[0], &json!({})).await.unwrap();
        assert_eq!(answer["content"], "connecté");

        // Signing out of one signs out of all of them, even once renamed.
        disconnect(&McpServer { name: "gmail-renamed".into(), ..gmail.clone() }).unwrap();
        assert!(!status(&gmail).connected && !status(&agenda).connected);
        crate::mcp::stop("agenda-test");
        service.abort();
    }

    #[tokio::test]
    async fn an_expired_token_is_renewed_unless_signed_out_meanwhile() {
        init_store();
        let (base, service) = fake_service().await;
        let server = McpServer {
            name: "refresh-test".into(),
            transport: "http".into(),
            url: format!("{base}/mcp"),
            auth: McpAuth { kind: "oauth".into(), ..Default::default() },
            ..Default::default()
        };
        let expired = |refresh: &str| Tokens {
            access_token: "jeton-0".into(),
            refresh_token: Some(refresh.into()),
            expires_at: Some(now() - 10),
            token_endpoint: format!("{base}/token"),
            client_id: "agion-1".into(),
            url: server.url.clone(),
            ..Default::default()
        };
        let http = reqwest::Client::new();
        save(&server, expired("r-1")).unwrap();
        assert_eq!(access_token(&server, &http).await.unwrap().as_deref(), Some("jeton-2"));
        assert_eq!(tokens(&server).unwrap().access_token, "jeton-2");

        save(&server, expired("r-out")).unwrap();
        access_token(&server, &http).await.unwrap();
        assert!(!status(&server).connected, "le renouvellement a ressuscité les jetons");
        service.abort();
    }

    #[test]
    fn the_browser_opens_only_https_or_a_loopback_address() {
        let server = McpServer::default();
        let url = |endpoint: &str| authorize_url(&server, endpoint, "c", "http://127.0.0.1:1", "s", "v", None);
        for refused in ["search-ms:query=x", "file:///C:/x.exe", "http://example.com/authorize", "javascript:alert(1)"] {
            let error = url(refused).unwrap_err();
            assert!(error.contains("refusée"), "{refused} : {error}");
        }
        for allowed in ["https://example.com/authorize", "http://localhost:8080/a", "http://127.0.0.1/a", "http://[::1]:9/a"] {
            assert!(url(allowed).is_ok(), "{allowed}");
        }
    }

    #[test]
    fn a_fixed_token_and_an_expired_one_are_told_apart() {
        let mut tokens = Tokens::default();
        apply(&mut tokens, &json!({"access_token": "a", "expires_in": 10})).unwrap();
        assert!(tokens.expires_at.unwrap() <= now() + 10);
        assert!(apply(&mut tokens, &json!({"error": "x"})).is_err());
        // A refresh without a new refresh token keeps the old one.
        tokens.refresh_token = Some("r".into());
        apply(&mut tokens, &json!({"access_token": "b"})).unwrap();
        assert_eq!(tokens.refresh_token.as_deref(), Some("r"));
        assert_eq!(tokens.expires_at, None);
    }
}
