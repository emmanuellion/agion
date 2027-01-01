//! The tools of Agion, served to an agent that only takes a server by its
//! address: on this computer alone, for one run, behind a secret path.

use tokio::net::{TcpListener, TcpStream};

use super::*;

const MAX_BODY: usize = 4 * 1024 * 1024;
/// A mission is long: a sign of life keeps the agent waiting for it.
const ALIVE: Duration = Duration::from_secs(10);

/// Serves until it is dropped.
pub(in super::super) struct Lent {
    pub(in super::super) url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Lent {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(in super::super) async fn serve() -> std::io::Result<(Lent, mpsc::UnboundedReceiver<Called>)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let path = format!("/{}", uuid::Uuid::new_v4().simple());
    let url = format!("http://{}{path}", listener.local_addr()?);
    let (calls, called) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        // Dropped with the task: no request outlives the run.
        let mut open = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                socket = listener.accept() => {
                    if let Ok((socket, _)) = socket {
                        open.spawn(answer(socket, path.clone(), calls.clone()));
                    }
                }
                Some(_) = open.join_next() => {}
            }
        }
    });
    Ok((Lent { url, task }, called))
}

async fn close(
    socket: &mut (impl AsyncWrite + Unpin),
    status: &str,
    kind: &str,
    body: &str,
) -> std::io::Result<()> {
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    socket.write_all((head + body).as_bytes()).await?;
    socket.flush().await
}

async fn answer(
    socket: TcpStream,
    path: String,
    calls: mpsc::UnboundedSender<Called>,
) -> std::io::Result<()> {
    let mut socket = BufReader::new(socket);
    let wrong = || std::io::Error::other("requête invalide");
    let read = async {
        let mut head = String::new();
        loop {
            let before = head.len();
            (&mut socket).take(65_536).read_line(&mut head).await?;
            if head.len() > 65_536 || head.len() == before {
                return Err(wrong());
            }
            if head[before..].trim().is_empty() {
                break;
            }
        }
        let length = |line: &str| {
            line.split_once(':')
                .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        };
        let length = head.lines().find_map(length).unwrap_or(0);
        if length > MAX_BODY {
            return Err(wrong());
        }
        let mut body = vec![0; length];
        socket.read_exact(&mut body).await?;
        Ok((head, body))
    };
    let (head, body) = tokio::time::timeout(Duration::from_secs(20), read)
        .await
        .map_err(|_| wrong())??;
    let mut first = head.split_whitespace();
    let (method, target) = (
        first.next().unwrap_or_default(),
        first.next().unwrap_or_default(),
    );
    // A page of the browser may not call it either.
    let page = head
        .lines()
        .any(|line| line.to_ascii_lowercase().starts_with("origin:"));
    if target != path || page {
        return close(&mut socket, "404 Not Found", "text/plain", "").await;
    }
    let message = match method {
        "POST" => serde_json::from_slice::<Value>(&body).ok(),
        "DELETE" => return close(&mut socket, "200 OK", "text/plain", "").await,
        _ => return close(&mut socket, "405 Method Not Allowed", "text/plain", "").await,
    };
    let Some(message) = message else {
        return close(&mut socket, "400 Bad Request", "text/plain", "").await;
    };
    if message.get("id").is_none() || message.get("method").is_none() {
        return close(&mut socket, "202 Accepted", "text/plain", "").await;
    }
    let (reply, mut answer) = oneshot::channel();
    let (slow, token) = (
        message["method"] == "tools/call",
        message["params"]["_meta"]["progressToken"].clone(),
    );
    let _ = calls.send((message, reply));
    if !slow {
        return match answer.await {
            Ok(answer) => {
                close(
                    &mut socket,
                    "200 OK",
                    "application/json",
                    &answer.to_string(),
                )
                .await
            }
            Err(_) => close(&mut socket, "503 Service Unavailable", "text/plain", "").await,
        };
    }
    socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n").await?;
    let mut waited = 0;
    loop {
        let told = match tokio::time::timeout(ALIVE, &mut answer).await {
            Ok(Ok(answer)) => {
                socket
                    .write_all(format!("event: message\ndata: {answer}\n\n").as_bytes())
                    .await?;
                return socket.flush().await;
            }
            Ok(Err(_)) => return Ok(()),
            Err(_) if token.is_null() => ": en cours\n\n".to_string(),
            Err(_) => {
                waited += 1;
                format!(
                    "event: message\ndata: {}\n\n",
                    json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": token, "progress": waited}})
                )
            }
        };
        socket.write_all(told.as_bytes()).await?;
        socket.flush().await?;
    }
}
