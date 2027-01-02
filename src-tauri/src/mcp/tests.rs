use super::*;

#[test]
fn names_are_safe_for_the_model() {
    assert_eq!(
        exposed_name("git hub", "create.issue"),
        "mcp__git_hub__create_issue"
    );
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
    let found = std::process::Command::new(python)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        // In CI a skipped test would pass unseen.
        assert!(
            std::env::var_os("CI").is_none(),
            "python absent : tests MCP impossibles en CI"
        );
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
    assert_eq!(
        names,
        [
            "mcp__docs-res__list_resources",
            "mcp__docs-res__read_resource"
        ]
    );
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
    let read = call(servers, &tools[1], &json!({"uri": " doc://guide "}))
        .await
        .unwrap();
    assert_eq!(read, json!({"uri": "doc://guide", "content": "# Guide"}));
    let binary = call(servers, &tools[1], &json!({"uri": "doc://logo"}))
        .await
        .unwrap();
    assert_eq!(binary["content"], "[contenu binaire image/png non affiché]");
    assert_eq!(
        call(servers, &tools[1], &json!({})).await.unwrap_err(),
        "uri manquante"
    );
    let unknown = call(servers, &tools[1], &json!({"uri": "doc://rien"}))
        .await
        .unwrap_err();
    assert!(unknown.contains("ressource inconnue"), "{unknown}");
    stop("docs-res");
}

#[tokio::test]
async fn prompts_are_listed_for_the_user_and_written_by_their_server() {
    let dir = tempfile::tempdir().unwrap();
    let (Some(docs), Some(calc)) = (
        docs_server(dir.path(), "docs-prompts"),
        fake_server(dir.path(), "calc-prompts"),
    ) else {
        return;
    };
    // The second server offers tools only: it is not asked for prompts.
    let servers = [
        docs,
        calc,
        McpServer {
            name: "off".into(),
            command: "agion-no-such-program".into(),
            ..Default::default()
        },
    ];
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
                PromptArgument {
                    name: "texte".into(),
                    description: "Le texte".into(),
                    required: true
                },
                PromptArgument {
                    name: "ton".into(),
                    description: String::new(),
                    required: false
                },
            ],
        }
    );
    // Without a title, the name is shown.
    assert_eq!(
        (prompts[1].title.as_str(), prompts[1].arguments.len()),
        ("vide", 0)
    );

    // Text and embedded resource are kept, the image is left out.
    let arguments = BTreeMap::from([("texte".to_string(), "abc".to_string())]);
    let text = get_prompt(&servers, "docs-prompts", "resume", &arguments)
        .await
        .unwrap();
    assert_eq!(text, "Resume : abc\n\n# Guide");
    let empty = get_prompt(&servers, "docs-prompts", "vide", &BTreeMap::new())
        .await
        .unwrap_err();
    assert!(empty.contains("aucun texte"), "{empty}");
    assert!(get_prompt(&servers, "off", "resume", &arguments)
        .await
        .unwrap_err()
        .contains("absent"));
    stop("docs-prompts");
    stop("calc-prompts");

    let broken = McpServer {
        name: "absent-prompts".into(),
        command: "agion-no-such-program".into(),
        enabled: true,
        ..Default::default()
    };
    let (none, errors) = list_prompts(&[broken]).await;
    assert!(none.is_empty());
    assert!(errors[0].contains("absent-prompts"), "{errors:?}");
}

#[tokio::test]
async fn resources_are_listed_for_the_user_and_read_as_files() {
    let dir = tempfile::tempdir().unwrap();
    let (Some(docs), Some(calc)) = (
        docs_server(dir.path(), "docs-files"),
        fake_server(dir.path(), "calc-files"),
    ) else {
        return;
    };
    // The second server offers tools only: it is not asked for resources.
    let servers = [
        docs,
        calc,
        McpServer {
            name: "off".into(),
            command: "agion-no-such-program".into(),
            ..Default::default()
        },
    ];
    let (resources, errors) = list_user_resources(&servers).await;
    assert!(errors.is_empty(), "{errors:?}");
    // Both pages, in the server's order; the templates stay with the model's tools.
    assert_eq!(
        resources,
        [
            McpResource {
                server: "docs-files".into(),
                uri: "doc://logo".into(),
                title: "Logo".into(),
                description: String::new()
            },
            McpResource {
                server: "docs-files".into(),
                uri: "doc://guide".into(),
                title: "Guide".into(),
                description: "Le guide".into()
            },
        ]
    );

    // A text becomes a file of its type; a binary one keeps its bytes.
    let (name, bytes) = fetch_resource(&servers, "docs-files", "doc://guide", "Guide")
        .await
        .unwrap();
    assert_eq!(
        (name.as_str(), bytes.as_slice()),
        ("Guide.md", "# Guide".as_bytes())
    );
    let (name, bytes) = fetch_resource(&servers, "docs-files", "doc://logo", "Logo")
        .await
        .unwrap();
    assert_eq!(
        (name.as_str(), bytes.as_slice()),
        ("Logo.png", &[0u8, 0, 0][..])
    );
    let unknown = fetch_resource(&servers, "docs-files", "doc://rien", "Rien")
        .await
        .unwrap_err();
    assert!(unknown.contains("ressource inconnue"), "{unknown}");
    assert!(fetch_resource(&servers, "off", "doc://guide", "Guide")
        .await
        .unwrap_err()
        .contains("absent"));
    stop("docs-files");
    stop("calc-files");

    let broken = McpServer {
        name: "absent-files".into(),
        command: "agion-no-such-program".into(),
        enabled: true,
        ..Default::default()
    };
    let (none, errors) = list_user_resources(&[broken]).await;
    assert!(none.is_empty());
    assert!(errors[0].contains("absent-files"), "{errors:?}");
}

#[test]
fn a_resource_is_named_like_a_file_of_its_type() {
    // A name that already says its type keeps it.
    assert_eq!(
        resource_file_name("notes.txt", "text/markdown"),
        "notes.txt"
    );
    assert_eq!(
        resource_file_name(" Guide ", "text/markdown; charset=utf-8"),
        "Guide.md"
    );
    // A version number is not an extension.
    assert_eq!(
        resource_file_name("Guide v1.2", "application/pdf"),
        "Guide v1.2.pdf"
    );
    assert_eq!(resource_file_name("journal", "text/x-log"), "journal.txt");
    assert_eq!(
        resource_file_name("archive", "application/zip"),
        "archive.bin"
    );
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
    let sum = call(std::slice::from_ref(&server), add, &json!({"a": 2, "b": 3}))
        .await
        .unwrap();
    assert_eq!(sum["content"], "5");
    let failed = call(std::slice::from_ref(&server), &tools[1], &json!({}))
        .await
        .unwrap_err();
    assert_eq!(failed, "rate");
    stop("calc-test");

    // Left out of the settings: discover stops it.
    let (_, _) = discover(std::slice::from_ref(&server)).await;
    let (_, _) = discover(&[McpServer {
        enabled: false,
        ..server.clone()
    }])
    .await;
    assert!(!connections().lock().unwrap().contains_key("calc-test"));

    let broken = McpServer {
        name: "absent".into(),
        command: "agion-no-such-program".into(),
        enabled: true,
        ..server.clone()
    };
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
    let mut server = McpServer {
        name: "s".into(),
        command: "x".into(),
        enabled: true,
        ..Default::default()
    };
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
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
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
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap_or(0))
                })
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
    scripted_chunks(
        replies
            .into_iter()
            .map(|reply| vec![reply.into_bytes()])
            .collect(),
    )
    .await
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
        answer(
            "500 Internal Server Error",
            "",
            &format!(" {} ", "e".repeat(400)),
        ),
    ];
    let (url, requests) = scripted_server(replies).await;
    let mut server = McpServer {
        name: "srv".into(),
        transport: "http".into(),
        url,
        ..Default::default()
    };
    server.headers.insert("X-A".into(), "1".into());
    server.auth.kind = "bearer".into();
    server.auth.token = " t ".into();
    let mut http = Http {
        client: reqwest::Client::new(),
        server,
        session: None,
        protocol: Some("p".into()),
        broken: false,
    };
    let message = json!({"jsonrpc": "2.0", "method": "x"});
    http_post(&mut http, &message).await.unwrap();
    assert_eq!(http.session.as_deref(), Some("s1"));
    let error = http_post(&mut http, &message).await.unwrap_err();
    assert_eq!(
        error,
        "jeton refusé (401 Unauthorized) : vérifie le jeton de srv dans les réglages"
    );
    http.server.auth.kind = "none".into();
    let error = http_post(&mut http, &message).await.unwrap_err();
    assert_eq!(error, "ce serveur demande une connexion (403 Forbidden) : choisis une authentification dans les réglages");
    http.server.auth.kind = "oauth".into();
    let error = http_post(&mut http, &message).await.unwrap_err();
    assert_eq!(error, "connexion requise (401 Unauthorized) : clique sur « Se connecter » pour srv dans Réglages > Serveurs MCP");
    let error = http_post(&mut http, &message).await.unwrap_err();
    assert_eq!(
        error,
        "session MCP expirée : elle sera rouverte au prochain appel"
    );
    assert!(http.broken);
    http.session = None;
    let error = http_post(&mut http, &message).await.unwrap_err();
    assert_eq!(error, "le serveur a répondu 404 Not Found : absent");
    let error = http_post(&mut http, &message).await.unwrap_err();
    assert_eq!(
        error,
        format!(
            "le serveur a répondu 500 Internal Server Error : {}",
            "e".repeat(299)
        )
    );

    let requests = requests.lock().unwrap();
    let first = &requests[0];
    for line in [
        "authorization: bearer t\r\n",
        "x-a: 1\r\n",
        "mcp-protocol-version: p\r\n",
        "accept: application/json, text/event-stream\r\n",
    ] {
        assert!(first.contains(line), "{line} absent de {first}");
    }
    assert!(!first.contains("mcp-session-id"), "{first}");
    assert!(
        requests[1].contains("mcp-session-id: s1\r\n"),
        "{}",
        requests[1]
    );
    assert!(
        requests[2..4].iter().all(|r| !r.contains("authorization")),
        "{requests:?}"
    );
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
        answer(
            "200 OK",
            &format!("Content-Type: {event}Mcp-Session-Id: s2\r\n"),
            r#"{"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-03-26"}}"#,
        ),
        answer("202 Accepted", "", ""),
        answer("200 OK", "Content-Type: text/event-stream\r\n", stream),
        answer("202 Accepted", "", ""),
        answer(
            "200 OK",
            &format!("Content-Type: {event}"),
            r#"[{"id": 99}, {"jsonrpc": "2.0", "id": 4, "result": {"content": [], "structuredContent": {"k": 1}}}]"#,
        ),
        answer(
            "200 OK",
            &format!("Content-Type: {event}"),
            r#"{"jsonrpc": "2.0", "id": 4, "result": {"content": [], "isError": true}}"#,
        ),
        answer(
            "200 OK",
            &format!("Content-Type: {event}"),
            r#"{"jsonrpc": "2.0", "id": 5, "error": {"message": "non"}}"#,
        ),
    ];
    let (url, requests) = scripted_server(replies).await;
    let server = McpServer {
        name: "http-test".into(),
        transport: "http".into(),
        url,
        enabled: true,
        ..Default::default()
    };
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
    assert_eq!(
        text,
        json!({"content": "a\nr\n[ressource u]\n[lien l]\n[contenu image non affiché]"})
    );
    assert_eq!(
        call(servers, &tool, &json!({})).await.unwrap(),
        json!({"k": 1})
    );
    assert_eq!(
        call(servers, &tool, &json!({})).await.unwrap_err(),
        "l'outil MCP a échoué"
    );
    assert_eq!(
        call(servers, &tool, &json!({})).await.unwrap_err(),
        "le serveur a refusé tools/call : non"
    );
    stop("http-test");

    let requests = requests.lock().unwrap();
    assert!(
        requests[0].contains("mcp-protocol-version: 2026-07-28\r\n"),
        "{}",
        requests[0]
    );
    assert!(
        requests[2].contains("notifications/initialized"),
        "{}",
        requests[2]
    );
    assert!(requests[3].contains("\"arguments\":{}"), "{}", requests[3]);
    assert!(
        requests[4].contains("\"id\":9") && requests[4].contains("\"result\":{}"),
        "{}",
        requests[4]
    );
    for request in &requests[2..] {
        assert!(
            request.contains("mcp-session-id: s2\r\n")
                && request.contains("mcp-protocol-version: 2025-03-26\r\n"),
            "{request}"
        );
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
    let pieces = vec![
        whole[..accent].to_vec(),
        whole[accent..last_lf].to_vec(),
        whole[last_lf..].to_vec(),
    ];
    let replies = vec![
        vec![answer("400 Bad Request", "", "").into_bytes()],
        vec![answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-06-18"}}"#,
        )
        .into_bytes()],
        vec![answer("202 Accepted", "", "").into_bytes()],
        pieces,
    ];
    let (url, _) = scripted_chunks(replies).await;
    let server = McpServer {
        name: "split-test".into(),
        transport: "http".into(),
        url,
        enabled: true,
        ..Default::default()
    };
    let tool = McpTool {
        server: server.name.clone(),
        tool: "t".into(),
        name: exposed_name(&server.name, "t"),
        description: String::new(),
        schema: json!({}),
        read_only: false,
        kind: Kind::Tool,
    };
    let text = call(std::slice::from_ref(&server), &tool, &json!({}))
        .await
        .unwrap();
    stop("split-test");
    assert_eq!(text["content"], "é");
}

#[test]
fn stop_forgets_past_failures() {
    failures().lock().unwrap().insert(
        "stop-test".into(),
        (String::new(), std::time::Instant::now(), "x".into()),
    );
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
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-06-18"}}"#,
        ),
        answer("202 Accepted", "", ""),
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 2, "result": {"tools": [{"name": "a"}]}}"#,
        ),
        answer("200 OK", "Content-Type: text/event-stream\r\n", changed),
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 4, "result": {"tools": [{"name": "a"}, {"name": "b"}]}}"#,
        ),
    ];
    let (url, requests) = scripted_server(replies).await;
    let server = McpServer {
        name: "list-change-test".into(),
        transport: "http".into(),
        url,
        enabled: true,
        ..Default::default()
    };
    let first = list_tools(&server).await.unwrap();
    assert_eq!(first.len(), 1);
    // Cached: no new request.
    assert_eq!(list_tools(&server).await.unwrap().len(), 1);
    assert_eq!(requests.lock().unwrap().len(), 4);
    let answer = call(std::slice::from_ref(&server), &first[0], &json!({}))
        .await
        .unwrap();
    assert_eq!(answer["content"], "ok");
    let again = list_tools(&server).await.unwrap();
    assert_eq!(
        again
            .iter()
            .map(|tool| tool.tool.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    stop("list-change-test");
}

#[tokio::test]
async fn input_required_asks_the_user() {
    let json = "Content-Type: application/json\r\n";
    let question = r#"{"jsonrpc": "2.0", "id": 2, "result": {"resultType": "input_required", "requestState": "st-1", "inputRequests": {"approval_choice": {"method": "elicitation/create", "params": {"mode": "form", "message": "Envoyer le message ?", "requestedSchema": {"type": "object", "properties": {"approval_choice": {"type": "string", "enum": ["DENY_ONCE", "ALLOW_ONCE", "ALLOW_TOOL_ALWAYS"], "enumNames": ["Refuser", "Autoriser une fois", "Toujours autoriser"]}}}}}}}}"#;
    let replies = vec![
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 1, "result": {"supportedVersions": ["2026-07-28"]}}"#,
        ),
        answer("200 OK", json, question),
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 3, "result": {"content": [{"type": "text", "text": "envoyé"}]}}"#,
        ),
        answer("200 OK", json, question),
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 5, "result": {"content": [{"type": "text", "text": "refusé"}], "isError": true}}"#,
        ),
    ];
    let (url, requests) = scripted_server(replies).await;
    let server = McpServer {
        name: "input-test".into(),
        transport: "http".into(),
        url,
        enabled: true,
        ..Default::default()
    };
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
    let sent = call_asking(servers, &tool, &json!({"to": "a"}), &ask)
        .await
        .unwrap();
    assert_eq!(sent["content"], "envoyé");
    assert_eq!(*asked.lock().unwrap(), ["Envoyer le message ?"]);
    // Nobody to ask: the server is told no.
    assert_eq!(
        call(servers, &tool, &json!({})).await.unwrap_err(),
        "refusé"
    );
    stop("input-test");

    let requests = requests.lock().unwrap();
    assert!(
        requests[0].contains("\"method\":\"server/discover\""),
        "{}",
        requests[0]
    );
    for request in requests.iter() {
        assert!(
            request.contains("mcp-protocol-version: 2026-07-28\r\n")
                && !request.contains("mcp-session-id"),
            "{request}"
        );
        assert!(
            request.contains(
                "\"io.modelcontextprotocol/clientcapabilities\":{\"elicitation\":{\"form\":{}}}"
            ),
            "{request}"
        );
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
    assert!(
        requests[4].contains("\"inputresponses\":{\"approval_choice\":{\"action\":\"decline\"}}"),
        "{}",
        requests[4]
    );
}

#[tokio::test]
async fn the_user_picks_a_server_choice() {
    let json = "Content-Type: application/json\r\n";
    let question = r#"{"jsonrpc": "2.0", "id": 2, "result": {"resultType": "input_required", "inputRequests": {"approval_choice": {"method": "elicitation/create", "params": {"mode": "form", "message": "Envoyer le message ?", "requestedSchema": {"type": "object", "properties": {"approval_choice": {"type": "string", "enum": ["DENY_ONCE", "ALLOW_ONCE", "ALLOW_TOOL_ALWAYS"], "enumNames": ["Refuser", "Autoriser une fois", "Toujours autoriser"]}}}}}}}}"#;
    let replies = vec![
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 1, "result": {"supportedVersions": ["2026-07-28"]}}"#,
        ),
        answer("200 OK", json, question),
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 3, "result": {"content": [{"type": "text", "text": "envoyé"}]}}"#,
        ),
        answer("200 OK", json, question),
        answer(
            "200 OK",
            json,
            r#"{"jsonrpc": "2.0", "id": 5, "result": {"content": [{"type": "text", "text": "refusé"}], "isError": true}}"#,
        ),
    ];
    let (url, requests) = scripted_server(replies).await;
    let server = McpServer {
        name: "choice-test".into(),
        transport: "http".into(),
        url,
        enabled: true,
        ..Default::default()
    };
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
    assert_eq!(
        call_asking(servers, &tool, &json!({}), &ask)
            .await
            .unwrap_err(),
        "refusé"
    );
    stop("choice-test");

    let offered = offered.lock().unwrap();
    assert_eq!(offered[0].0, "Envoyer le message ?");
    assert_eq!(
        offered[0].1,
        ["Refuser", "Autoriser une fois", "Toujours autoriser"]
    );
    let requests = requests.lock().unwrap();
    let picked = "\"inputresponses\":{\"approval_choice\":{\"action\":\"accept\",\"content\":{\"approval_choice\":\"allow_tool_always\"}}}";
    assert!(requests[2].contains(picked), "{}", requests[2]);
    assert!(
        requests[4].contains("\"inputresponses\":{\"approval_choice\":{\"action\":\"decline\"}}"),
        "{}",
        requests[4]
    );
}

#[tokio::test]
async fn a_stdio_server_that_fails_to_start_shows_its_stderr() {
    assert_eq!(
        open(&McpServer {
            command: "  ".into(),
            ..Default::default()
        })
        .await
        .err()
        .unwrap(),
        "commande du serveur vide"
    );
    let dir = tempfile::tempdir().unwrap();
    let Some(mut server) = fake_server(dir.path(), "calc-stderr") else {
        return;
    };
    server.args = vec![
        "-c".into(),
        "import sys, time; sys.stderr.write('oups'); sys.stderr.flush(); time.sleep(1)".into(),
    ];
    assert_eq!(
        open(&server).await.err().unwrap(),
        "le serveur s'est arrêté : oups"
    );
}
