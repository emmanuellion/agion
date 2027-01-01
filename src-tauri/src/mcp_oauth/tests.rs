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
    let error = find_auth_server(&reqwest::Client::new(), &server)
        .await
        .unwrap_err();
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
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(serve(socket, origin.clone()));
        }
    });
    (base, task)
}

/// Status, content type, body and redirect of a fake answer.
type Reply = (&'static str, &'static str, String, Option<String>);

async fn serve(mut socket: tokio::net::TcpStream, origin: String) {
    let Some(text) = read_request(&mut socket).await else {
        return;
    };
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let Some((status, kind, reply, location)) = route(&origin, head, body) else {
        // A notification: nothing to answer. The socket closes after this, and the
        // client must hear it, or it sends its next request on a dead connection.
        let _ = socket
            .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return;
    };
    let location = location
        .map(|l| format!("Location: {l}\r\n"))
        .unwrap_or_default();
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
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            if raw.len() >= end + 4 + length {
                return Some(text);
            }
        }
    }
}

fn route(origin: &str, head: &str, body: &str) -> Option<Reply> {
    let target = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_string();
    let authorized = head
        .lines()
        .any(|l| l.eq_ignore_ascii_case("authorization: Bearer jeton-1"));
    Some(match target.split('?').next().unwrap() {
        "/.well-known/oauth-protected-resource/mcp" => (
            "200 OK",
            "application/json",
            json!({"resource": format!("{origin}/mcp"), "authorization_servers": [origin]})
                .to_string(),
            None,
        ),
        "/.well-known/oauth-authorization-server" => (
            "200 OK",
            "application/json",
            json!({
                "authorization_endpoint": format!("{origin}/authorize"),
                "token_endpoint": format!("{origin}/token"),
                "registration_endpoint": format!("{origin}/register")
            })
            .to_string(),
            None,
        ),
        "/register" => (
            "201 Created",
            "application/json",
            json!({"client_id": "agion-1"}).to_string(),
            None,
        ),
        "/authorize" => authorize(origin, &target),
        "/token" if body.contains("grant_type=refresh_token") => refreshed(body),
        "/token" => {
            assert!(body.contains("code_verifier="), "{body}");
            assert!(
                body.contains("client_id=agion-1") || body.contains("client_id=client-1"),
                "{body}"
            );
            (
                "200 OK",
                "application/json",
                json!({"access_token": "jeton-1", "refresh_token": "r-1", "expires_in": 3600})
                    .to_string(),
                None,
            )
        }
        "/mcp" if !authorized => ("401 Unauthorized", "text/plain", String::new(), None),
        "/mcp" => return mcp(body),
        _ => ("404 Not Found", "text/plain", String::new(), None),
    })
}

/// Checks the authorize request, then redirects at once to Agion.
fn authorize(origin: &str, target: &str) -> Reply {
    let query: HashMap<String, String> = Url::parse(&format!("{origin}{target}"))
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    assert_eq!(query["code_challenge_method"], "S256");
    match query["client_id"].as_str() {
        // Registered after discovery: a token for the resource found.
        "agion-1" => assert_eq!(query["resource"], format!("{origin}/mcp")),
        // Client and issuer given in the settings: no resource.
        "client-1" => assert!(!query.contains_key("resource")),
        other => panic!("client inconnu : {other}"),
    }
    let back = format!(
        "{}/?code=code-1&state={}",
        query["redirect_uri"], query["state"]
    );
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
    (
        "200 OK",
        "application/json",
        json!({"access_token": "jeton-2", "expires_in": 3600}).to_string(),
        None,
    )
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
    let event = format!(
        "event: message\ndata: {}\n\n",
        json!({"jsonrpc": "2.0", "id": message["id"], "result": result})
    );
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
        auth: McpAuth {
            kind: "oauth".into(),
            ..Default::default()
        },
        enabled: true,
        ..Default::default()
    };
    // Before signing in, the server refuses and says what to do.
    let refused = crate::mcp::list_tools(&server).await.unwrap_err();
    assert!(refused.contains("Se connecter"), "{refused}");
    // ...and a run does not offer its tools.
    let (tools, errors) = crate::mcp::discover(std::slice::from_ref(&server)).await;
    assert!(
        tools.is_empty() && errors[0].contains("connexion requise"),
        "{errors:?}"
    );

    let http = reqwest::Client::new();
    let signed_in = connect(&server, &http, browser).await.unwrap();
    assert!(signed_in.connected && signed_in.renewable);

    let (tools, errors) = crate::mcp::discover(std::slice::from_ref(&server)).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(tools[0].name, "mcp__oauth-test__whoami");
    let answer = crate::mcp::call(std::slice::from_ref(&server), &tools[0], &json!({}))
        .await
        .unwrap();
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
    let (gmail, agenda) = (
        google("gmail-test", "/mcp"),
        google("agenda-test", "/mcp?service=agenda"),
    );
    assert!(!status(&agenda).connected);

    let http = reqwest::Client::new();
    connect(&gmail, &http, browser).await.unwrap();
    // Signed in through Gmail only, Agenda is connected too, at its own address.
    assert!(status(&agenda).connected);
    let (tools, errors) = crate::mcp::discover(std::slice::from_ref(&agenda)).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(tools[0].name, "mcp__agenda-test__whoami");
    let answer = crate::mcp::call(std::slice::from_ref(&agenda), &tools[0], &json!({}))
        .await
        .unwrap();
    assert_eq!(answer["content"], "connecté");

    // Signing out of one signs out of all of them, even once renamed.
    disconnect(&McpServer {
        name: "gmail-renamed".into(),
        ..gmail.clone()
    })
    .unwrap();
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
        auth: McpAuth {
            kind: "oauth".into(),
            ..Default::default()
        },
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
    assert_eq!(
        access_token(&server, &http).await.unwrap().as_deref(),
        Some("jeton-2")
    );
    assert_eq!(tokens(&server).unwrap().access_token, "jeton-2");

    save(&server, expired("r-out")).unwrap();
    access_token(&server, &http).await.unwrap();
    assert!(
        !status(&server).connected,
        "le renouvellement a ressuscité les jetons"
    );
    service.abort();
}

#[test]
fn the_browser_opens_only_https_or_a_loopback_address() {
    let server = McpServer::default();
    let url = |endpoint: &str| {
        authorize_url(&server, endpoint, "c", "http://127.0.0.1:1", "s", "v", None)
    };
    for refused in [
        "search-ms:query=x",
        "file:///C:/x.exe",
        "http://example.com/authorize",
        "javascript:alert(1)",
    ] {
        let error = url(refused).unwrap_err();
        assert!(error.contains("refusée"), "{refused} : {error}");
    }
    for allowed in [
        "https://example.com/authorize",
        "http://localhost:8080/a",
        "http://127.0.0.1/a",
        "http://[::1]:9/a",
    ] {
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
