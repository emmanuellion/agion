//! Agion on the phone: a small page served on the home network, off by
//! default. It shows the conversations, sends a message, stops a run and
//! answers the requests for approval.
//!
//! Everything asks for a secret, given once by the QR code of the settings.
// shortcut: plain HTTP, so the network must be trusted; serve it through a
// tunnel (Tailscale…) to follow Agion from outside.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::AppHandle;
use serde_json::{json, Value};
use tauri::{Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::state::AppState;
use crate::tools::ApprovalRequest;

/// Same port each time, so the page kept on the phone still works.
const PORT: u16 = 18790;
/// Messages shown, and the length of each.
const MESSAGES: usize = 40;
const CHARS: usize = 20_000;
const MAX_BODY: usize = 512 * 1024;

static APP: OnceLock<AppHandle> = OnceLock::new();
/// Requests waiting for an answer, by call: what the page shows of them.
static WAITING: Mutex<Option<HashMap<String, Value>>> = Mutex::new(None);
static SERVER: Mutex<Server> = Mutex::new(Server {
    task: None,
    error: None,
});

struct Server {
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    error: Option<String>,
}

fn waiting<T>(with: impl FnOnce(&mut HashMap<String, Value>) -> T) -> T {
    with(
        WAITING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_default(),
    )
}

/// A request for approval begins to wait.
pub fn asked(request: &ApprovalRequest, choices: &[crate::mcp::Choice]) {
    let options: Vec<Value> = choices
        .iter()
        .map(|choice| json!({"value": choice.value, "label": choice.label}))
        .collect();
    let shown = json!({
        "call_id": request.call_id,
        "session_id": request.session_id,
        "summary": crate::redact::secrets(&request.summary),
        "reason": request.reason,
        "detail": crate::redact::secrets(&detail(&request.args)),
        "question": request.name == crate::agent::ASK_USER,
        "choices": options,
    });
    waiting(|all| all.insert(request.call_id.clone(), shown));
}

pub fn answered(call_id: &str) {
    waiting(|all| all.remove(call_id));
}

/// What the action holds: whoever approves from afar must see the whole command.
fn detail(args: &Value) -> String {
    let lines: Vec<String> = args
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| {
            format!(
                "{name} : {}",
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_string)
            )
        })
        .collect();
    crate::tools::truncate_chars(&lines.join("\n"), 4_000).0
}

/// Keeps the application at hand, and serves when the settings say so.
pub fn start(app: &AppHandle, enabled: bool) {
    let _ = APP.set(app.clone());
    sync(enabled);
}

/// Follows the setting: called each time the settings are saved.
pub fn sync(enabled: bool) {
    let Some(app) = APP.get() else { return };
    let mut server = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    if !enabled {
        if let Some(task) = server.task.take() {
            task.abort();
        }
        server.error = None;
        return;
    }
    if server.task.is_some() {
        return;
    }
    let app = app.clone();
    server.error = None;
    server.task = Some(tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind(("0.0.0.0", PORT)).await {
            Ok(listener) => listener,
            Err(error) => {
                let mut server = SERVER.lock().unwrap_or_else(|e| e.into_inner());
                server.error = Some(format!("Le port {PORT} est déjà pris : {error}"));
                server.task = None;
                return;
            }
        };
        // A whole network can call: only so many at once.
        let places = std::sync::Arc::new(tokio::sync::Semaphore::new(32));
        loop {
            let Ok(place) = places.clone().acquire_owned().await else {
                return;
            };
            let Ok((socket, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(20), serve(socket, &app)).await;
                drop(place);
            });
        }
    }));
}

/// The address to open on the phone and its QR code, for the settings.
#[tauri::command]
pub async fn phone_status(state: State<'_, AppState>) -> Result<Value, String> {
    let phone = state.config.read().await.phone.clone();
    if !phone.enabled {
        return Ok(Value::Null);
    }
    let error = SERVER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .error
        .clone();
    let ip = local_ip().ok_or("Cet ordinateur n'est sur aucun réseau.")?;
    // After the #: a browser never sends it, so it stays out of every log.
    let url = format!("http://{ip}:{PORT}/#{}", phone.token);
    Ok(json!({"url": url, "qr": qr(&url)?, "error": error}))
}

/// Address of this computer on its network. Nothing is sent: the system only
/// says which of its addresses it would use.
fn local_ip() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    socket
        .local_addr()
        .ok()
        .map(|address| address.ip())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

/// Rows of the QR code, "1" for a dark square.
fn qr(text: &str) -> Result<Vec<String>, String> {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium)
        .map_err(|e| format!("QR code : {e}"))?;
    let row = |y| {
        (0..code.size())
            .map(|x| if code.get_module(x, y) { '1' } else { '0' })
            .collect()
    };
    Ok((0..code.size()).map(row).collect())
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    token: String,
    body: Value,
}

async fn read(socket: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    let end = loop {
        if let Some(at) = data.windows(4).position(|end| end == b"\r\n\r\n") {
            break at + 4;
        }
        if data.len() > 32 * 1024 {
            return Ok(None);
        }
        match socket.read(&mut buffer).await? {
            0 => return Ok(None),
            n => data.extend_from_slice(&buffer[..n]),
        }
    };
    let head = String::from_utf8_lossy(&data[..end]).to_string();
    let header = |name: &str| {
        head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name)
                .then(|| value.trim().to_string())
        })
    };
    let length = header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_BODY {
        return Ok(None);
    }
    while data.len() < end + length {
        match socket.read(&mut buffer).await? {
            0 => return Ok(None),
            n => data.extend_from_slice(&buffer[..n]),
        }
    }
    let mut first = head.split_whitespace();
    let (method, target) = (
        first.next().unwrap_or_default(),
        first.next().unwrap_or("/"),
    );
    let Ok(url) = url::Url::parse(&format!("http://agion{target}")) else {
        return Ok(None);
    };
    Ok(Some(Request {
        method: method.to_string(),
        path: url.path().to_string(),
        query: url.query_pairs().into_owned().collect(),
        token: header("x-agion-token").unwrap_or_default(),
        body: serde_json::from_slice(&data[end..end + length]).unwrap_or(Value::Null),
    }))
}

/// Compared whole whatever differs: the time taken tells nothing of the secret.
pub(crate) fn same(given: &str, secret: &str) -> bool {
    !secret.is_empty()
        && given.len() == secret.len()
        && given
            .bytes()
            .zip(secret.bytes())
            .fold(0, |all, (a, b)| all | (a ^ b))
            == 0
}

async fn serve(mut socket: TcpStream, app: &AppHandle) -> std::io::Result<()> {
    let Some(request) = read(&mut socket).await? else {
        return Ok(());
    };
    let state = app.state::<AppState>().inner().clone();
    let page = request.method == "GET" && request.path == "/";
    let (status, mime, body) = if page {
        (
            "200 OK",
            "text/html; charset=utf-8",
            include_str!("phone.html").to_string(),
        )
    } else {
        let phone = state.config.read().await.phone.clone();
        let answer = match phone.enabled && same(&request.token, &phone.token) {
            true => answer(app, &state, &request)
                .await
                .map_err(|error| ("400 Bad Request", error)),
            false => Err((
                "401 Unauthorized",
                "Ce lien n'est plus valable : scanne de nouveau le QR code.".to_string(),
            )),
        };
        match answer {
            Ok(value) => ("200 OK", "application/json", value.to_string()),
            Err((status, error)) => (
                status,
                "application/json",
                json!({"error": error}).to_string(),
            ),
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    socket.write_all(head.as_bytes()).await?;
    socket.write_all(body.as_bytes()).await?;
    socket.shutdown().await
}

async fn answer(app: &AppHandle, state: &AppState, request: &Request) -> Result<Value, String> {
    let given = |name: &str| request.body[name].as_str().unwrap_or_default().to_string();
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/sessions") => Ok(list(state).await),
        ("GET", "/api/session") => {
            read_session(state, request.query.get("id").map_or("", String::as_str)).await
        }
        ("POST", "/api/send") => {
            crate::commands::say(app, state, given("id"), given("text"), Vec::new()).await?;
            Ok(json!({}))
        }
        ("POST", "/api/stop") => crate::commands::stop_run(state, &given("id"))
            .await
            .map(|()| json!({})),
        ("POST", "/api/answer") => {
            let allow = request.body["allow"].as_bool().ok_or("réponse manquante")?;
            let choice = request.body["choice"].as_str().map(str::to_string);
            crate::commands::answer_approval(state, &given("call_id"), allow, choice)
                .await
                .map(|()| json!({}))
        }
        _ => Err("adresse inconnue".into()),
    }
}

async fn list(state: &AppState) -> Value {
    let running = state.running.lock().await.clone();
    let asking: Vec<String> = waiting(|all| {
        all.values()
            .filter_map(|one| one["session_id"].as_str().map(str::to_string))
            .collect()
    });
    let sessions = state.sessions.read().await;
    let mut all: Vec<_> = sessions
        .values()
        .filter(|session| !session.is_blank())
        .collect();
    all.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    let rows = all.into_iter().take(100).map(|session| {
        json!({
            "id": session.id,
            "title": session.title,
            "updated_at": session.updated_at,
            "running": running.contains(&session.id),
            "waiting": asking.contains(&session.id),
        })
    });
    json!(rows.collect::<Vec<_>>())
}

async fn read_session(state: &AppState, id: &str) -> Result<Value, String> {
    let running = state.running.lock().await.contains(id);
    let asked: Vec<Value> = waiting(|all| {
        all.values()
            .filter(|one| one["session_id"] == id)
            .cloned()
            .collect()
    });
    let sessions = state.sessions.read().await;
    let session = sessions
        .get(id)
        .ok_or("Cette conversation n'existe plus.")?;
    let shown = |message: &crate::sessions::Message| {
        let text = match message.role.as_str() {
            "user" | "assistant" => message.content.clone().unwrap_or_default(),
            // Of an action, what it did: its result is for the model.
            "tool" => message
                .meta
                .as_ref()
                .and_then(|meta| meta["summary"].as_str())
                .or(message.name.as_deref())?
                .to_string(),
            _ => return None,
        };
        let text = crate::tools::truncate_chars(&text, CHARS).0;
        (!text.trim().is_empty())
            .then(|| json!({"id": message.id, "role": message.role, "text": text}))
    };
    let mut messages: Vec<Value> = session
        .messages
        .iter()
        .rev()
        .filter_map(shown)
        .take(MESSAGES)
        .collect();
    messages.reverse();
    Ok(
        json!({"title": session.title, "running": running, "draft": session.draft, "messages": messages, "asked": asked}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_secret_opens() {
        assert!(same("abc", "abc"));
        for (given, secret) in [("", ""), ("ab", "abc"), ("abd", "abc"), ("abcd", "abc")] {
            assert!(!same(given, secret), "{given} {secret}");
        }
    }

    #[test]
    fn the_address_fits_in_a_qr_code() {
        let rows = qr(&format!("http://192.168.1.10:{PORT}/#{}", "a".repeat(64))).unwrap();
        assert!(rows.len() > 20 && rows.iter().all(|row| row.len() == rows.len()));
        assert!(rows[0].starts_with("1111111"));
    }

    #[tokio::test]
    async fn a_request_is_read_in_pieces() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (mut socket, _) = listener.accept().await.unwrap();
        let sending = tokio::spawn(async move {
            client.write_all(b"POST /api/send?id=a%20b HTTP/1.1\r\nX-Agion-Token: s\r\nContent-Length: 11\r\n\r\n{\"id\"").await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            client.write_all(b":\"x\"} ").await.unwrap();
            client
        });
        let request = read(&mut socket).await.unwrap().unwrap();
        assert_eq!(
            (
                request.path.as_str(),
                request.token.as_str(),
                request.query["id"].as_str()
            ),
            ("/api/send", "s", "a b")
        );
        assert_eq!(request.body["id"], "x");
        drop(sending.await);
    }

    #[tokio::test]
    async fn the_page_shows_what_waits_for_an_answer() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::sessions::Session::new(None);
        session
            .messages
            .push(crate::sessions::Message::user("Range mes fichiers"));
        let state = crate::commands::test_state(dir.path().to_path_buf(), &session);
        let request = ApprovalRequest {
            session_id: session.id.clone(),
            call_id: "appel-telephone".into(),
            name: "run_command".into(),
            args: json!({"command": "git push"}),
            risk: crate::tools::Risk::Shell,
            summary: "Exécuter".into(),
            reason: String::new(),
            always: None,
        };
        asked(&request, &[]);
        let shown = read_session(&state, &session.id).await.unwrap();
        assert_eq!(shown["asked"][0]["detail"], "command : git push");
        assert_eq!(list(&state).await[0]["waiting"], true);
        answered("appel-telephone");
        assert_eq!(
            read_session(&state, &session.id).await.unwrap()["asked"],
            json!([])
        );
        assert!(read_session(&state, "autre").await.is_err());
    }
}
