//! Agion on a server: the same commands and the same interface as the app,
//! with a browser in place of the window.
//!
//! It listens on 127.0.0.1 alone, never on the network: the browser comes
//! through an SSH tunnel or a private network (docs/SERVEUR.md). Whoever holds
//! the access key can do all that Agion can, its terminal included, so every
//! request but the page itself asks for it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody};
use tauri::webview::InvokeRequest;
use tauri::{Emitter, Listener, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::state::AppState;
use crate::AppHandle;

const PORT: u16 = 18791;
const KEY_HEADER: &str = "x-agion-key";
/// Asks the interface to show a sign-in page: there is no browser here.
const SIGN_IN: &str = "agion://sign-in";
const EVENTS: [&str; 9] = [
    "agion://agent",
    "agion://config",
    "agion://passage",
    "agion://server",
    "agion://sessions",
    "agion://starter",
    "agion://sync",
    "agion://task",
    SIGN_IN,
];
/// The arguments of a command: the files pasted in a message are in them.
const MAX_ARGUMENTS: usize = 128 * 1024 * 1024;
const MAX_UPLOAD: u64 = 2 * 1024 * 1024 * 1024;
/// A file sent by the browser is copied where it is used at once.
const UPLOAD_KEPT: Duration = Duration::from_secs(24 * 3600);
/// What a browser away for a moment finds again.
const KEPT_BYTES: usize = 16 * 1024 * 1024;
/// Shorter than what proxies and tunnels allow a silent connection.
const HEARTBEAT: Duration = Duration::from_secs(15);

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The data folder asked for on the command line, or the usual one.
pub fn data_dir() -> PathBuf {
    DATA_DIR
        .get()
        .cloned()
        .or_else(|| dirs::data_dir().map(|dir| dir.join("com.agion.app")))
        .unwrap_or_else(|| PathBuf::from("agion-data"))
}

const HELP: &str = "\
agion-server [commande] [options]

  (sans commande)   lance Agion et sert son interface sur 127.0.0.1
  adresse           affiche l'adresse à ouvrir, avec la clé d'accès
  nouvelle-cle      change la clé d'accès : les navigateurs déjà reliés la redemandent
  python            prépare Python pour Word, Excel, PowerPoint et PDF
  version           affiche la version

  --port <n>        port local, 18791 par défaut
  --donnees <dir>   dossier des réglages et des conversations";

struct Options {
    command: String,
    port: u16,
    data_dir: Option<PathBuf>,
}

fn options(args: Vec<String>) -> Result<Options, String> {
    let mut found = Options {
        command: String::new(),
        port: PORT,
        data_dir: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} attend une valeur"));
        match arg.as_str() {
            "--port" => {
                found.port = value()?
                    .parse()
                    .ok()
                    .filter(|port| *port > 0)
                    .ok_or("--port attend un nombre entre 1 et 65535")?
            }
            "--donnees" => {
                let dir = std::path::absolute(value()?).map_err(|e| e.to_string())?;
                found.data_dir = Some(dir)
            }
            "-h" | "--help" | "aide" => found.command = "aide".into(),
            "--version" => found.command = "version".into(),
            "adresse" | "nouvelle-cle" | "python" | "version" if found.command.is_empty() => {
                found.command = arg
            }
            _ => return Err(format!("argument inconnu : {arg}\n\n{HELP}")),
        }
    }
    Ok(found)
}

/// The program of the server. Gives its exit code.
pub fn main(args: Vec<String>) -> i32 {
    let done = options(args).and_then(|options| {
        if let Some(dir) = options.data_dir {
            let _ = DATA_DIR.set(dir);
        }
        let dir = data_dir();
        match options.command.as_str() {
            "aide" => println!("{HELP}"),
            "version" => println!("Agion {}", env!("CARGO_PKG_VERSION")),
            "adresse" => println!("{}", address(options.port, &access_key(&dir)?)),
            "nouvelle-cle" => {
                let key = new_key(&dir)?;
                println!("{}", address(options.port, &key));
            }
            "python" => prepare_python(&dir)?,
            _ => serve(options.port)?,
        }
        Ok(())
    });
    match done {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

/// The desktop app ships its Python; a server makes it once, at the install,
/// so that the first document of a task does not fail for want of a library.
fn prepare_python(dir: &Path) -> Result<(), String> {
    let mut cfg = crate::config::Config::default();
    cfg.agent.python_enabled = true;
    let ctx = crate::tools::ToolContext::from_config(&cfg, dir, dir);
    let ready = tauri::async_runtime::block_on(crate::tools::python::setup(&ctx))?;
    println!(
        "{}",
        ready["versions"].as_str().unwrap_or("Python est prêt")
    );
    Ok(())
}

/// After the #: a browser never sends it, so it stays out of every log.
fn address(port: u16, key: &str) -> String {
    format!("http://127.0.0.1:{port}/#{key}")
}

fn key_file(dir: &Path) -> PathBuf {
    dir.join("access.key")
}

/// Read at each request: a new key counts at once, without a restart.
fn access_key(dir: &Path) -> Result<String, String> {
    match std::fs::read_to_string(key_file(dir)) {
        Ok(key) if key.trim().len() >= 32 => Ok(key.trim().to_string()),
        Ok(_) => new_key(dir),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => new_key(dir),
        Err(error) => Err(format!(
            "la clé d'accès ne se lit pas ({}) : {error}. Lance la commande avec l'utilisateur d'Agion.",
            key_file(dir).display()
        )),
    }
}

fn new_key(dir: &Path) -> Result<String, String> {
    use std::io::Write;
    let key = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("access.key.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut file = std::fs::OpenOptions::new();
        file.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
        file.open(&tmp)?.write_all(key.as_bytes())?;
        std::fs::rename(&tmp, key_file(dir))
    };
    write().map_err(|e| format!("la clé d'accès ne s'enregistre pas : {e}"))?;
    Ok(key)
}

fn serve(port: u16) -> Result<(), String> {
    // First of all: a second Agion on the same data must stop here, before it
    // takes the model of the first one for a leftover.
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
        format!("le port {port} n'est pas libre, Agion tourne peut-être déjà : {e}")
    })?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    access_key(&data_dir())?;
    remove_old_uploads(&data_dir());

    let events = Arc::new(Events::default());
    let channel_events = events.clone();
    let app = tauri::test::mock_builder()
        // What a command sends little by little, like the text of a terminal.
        .channel_interceptor(move |_, channel, index, body| {
            let message = match body {
                InvokeResponseBody::Json(text) => format!("\"json\":{text}"),
                InvokeResponseBody::Raw(bytes) => {
                    use base64::Engine;
                    let text = base64::engine::general_purpose::STANDARD.encode(bytes);
                    format!("\"bytes\":\"{text}\"")
                }
            };
            channel_events.push(&format!(
                "\"channel\":{},\"index\":{index},{message}",
                channel.0
            ));
            true
        })
        .invoke_handler(crate::commands())
        .setup(move |app| {
            let handle = app.handle().clone();
            app.manage(AppState::new(&handle));
            for name in EVENTS {
                let events = events.clone();
                handle.listen_any(name, move |event| {
                    events.push(&format!(
                        "\"event\":\"{name}\",\"payload\":{}",
                        event.payload()
                    ));
                });
            }
            stop_with_the_system(&handle);
            crate::start_work(&handle);
            let router = router(Server {
                app: handle,
                events,
            });
            tauri::async_runtime::spawn(async move {
                let served = async {
                    axum::serve(tokio::net::TcpListener::from_std(listener)?, router).await
                };
                if let Err(error) = served.await {
                    eprintln!("l'interface n'est plus servie : {error}");
                }
                // Without its interface Agion is of no use: the system starts it again.
                std::process::exit(1);
            });
            // Not the key: what a service prints stays in the journal of the system.
            println!(
                "Agion est prêt sur 127.0.0.1:{port}. L'adresse à ouvrir : agion-server adresse"
            );
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|e| format!("démarrage impossible : {e}"))?;
    app.run(|_, _| {});
    Ok(())
}

/// SIGTERM or Ctrl+C: every program Agion started ends with it.
fn stop_with_the_system(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let mut terminate = signal(SignalKind::terminate()).expect("signal handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
        let state = app.state::<AppState>().inner().clone();
        crate::stop_processes(&state).await;
        std::process::exit(0);
    });
}

/// What the browsers are told, each line once and in order.
struct Events {
    /// Of this start: a browser that followed another one begins again.
    start: String,
    kept: Mutex<Kept>,
    news: tokio::sync::watch::Sender<u64>,
}

#[derive(Default)]
struct Kept {
    lines: VecDeque<(u64, Bytes)>,
    bytes: usize,
    last: u64,
}

impl Default for Events {
    fn default() -> Self {
        Events {
            start: uuid::Uuid::new_v4().to_string(),
            kept: Mutex::default(),
            news: tokio::sync::watch::Sender::new(0),
        }
    }
}

impl Events {
    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, fields: &str) {
        let mut kept = self.kept();
        kept.last += 1;
        let number = kept.last;
        let line = Bytes::from(format!("{{\"n\":{number},{fields}}}\n"));
        kept.bytes += line.len();
        kept.lines.push_back((number, line));
        while kept.bytes > KEPT_BYTES && kept.lines.len() > 1 {
            if let Some((_, old)) = kept.lines.pop_front() {
                kept.bytes -= old.len();
            }
        }
        drop(kept);
        self.news.send_replace(number);
    }

    /// The lines after `seen`, and the number of the last one. None: some are gone.
    fn after(&self, seen: u64) -> Option<(Vec<Bytes>, u64)> {
        let kept = self.kept();
        let first = kept.lines.front().map_or(kept.last + 1, |(n, _)| *n);
        if seen > kept.last || seen + 1 < first {
            return None;
        }
        let skipped = (seen + 1 - first) as usize;
        let lines = kept.lines.iter().skip(skipped);
        Some((lines.map(|(_, line)| line.clone()).collect(), kept.last))
    }
}

#[derive(Clone)]
struct Server {
    app: AppHandle,
    events: Arc<Events>,
}

fn router(server: Server) -> axum::Router {
    axum::Router::new()
        .route("/api/invoke/{command}", post(invoke))
        .route("/api/events", get(follow))
        .route("/api/file", get(download))
        .route("/api/upload", post(upload))
        .layer(DefaultBodyLimit::max(MAX_ARGUMENTS))
        // Before anything of the request is read.
        .route_layer(axum::middleware::from_fn(guard))
        .fallback(page)
        .with_state(server)
}

async fn guard(request: Request, next: Next) -> Response {
    let given = request
        .headers()
        .get(KEY_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    match access_key(&data_dir()) {
        Ok(key) if same(given, &key) => {
            let mut answer = next.run(request).await;
            let headers = answer.headers_mut();
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            answer
        }
        Ok(_) => refused(StatusCode::UNAUTHORIZED, "Clé d'accès refusée."),
        Err(error) => refused(StatusCode::INTERNAL_SERVER_ERROR, &error),
    }
}

/// Compared whole whatever differs: the time taken tells nothing of the secret.
fn same(given: &str, secret: &str) -> bool {
    !secret.is_empty()
        && given.len() == secret.len()
        && given
            .bytes()
            .zip(secret.bytes())
            .fold(0, |all, (a, b)| all | (a ^ b))
            == 0
}

/// Errors are said as the commands say theirs: a JSON value.
fn refused(status: StatusCode, error: &str) -> Response {
    (status, axum::Json(json!(error))).into_response()
}

/// The interface. It holds nothing secret: its scripts ask for the rest.
async fn page(State(server): State<Server>, uri: Uri) -> Response {
    let path = uri.path();
    let Some(asset) = server.app.asset_resolver().get(path.to_string()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Tauri gives the page for an address it does not know.
    let is_page = asset.mime_type.starts_with("text/html");
    if is_page && !matches!(path, "/" | "/index.html") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let policy = asset
        .csp_header
        .unwrap_or_else(|| "default-src 'self'".into())
        .replace("connect-src ", "connect-src 'self' ");
    let cache = if path.starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, asset.mime_type),
            (header::CACHE_CONTROL, cache.into()),
            (
                header::CONTENT_SECURITY_POLICY,
                format!("{policy}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (header::REFERRER_POLICY, "no-referrer".into()),
        ],
        asset.bytes,
    )
        .into_response()
}

/// Runs a command as the window would.
async fn invoke(
    State(server): State<Server>,
    UrlPath(command): UrlPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Those of the plugins act on a window, or on the system.
    if command.contains([':', '|']) {
        return refused(StatusCode::NOT_FOUND, "Commande inconnue.");
    }
    let raw = headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|kind| kind == "application/octet-stream");
    let body = if raw {
        InvokeBody::Raw(body.to_vec())
    } else {
        match serde_json::from_slice(&body) {
            Ok(value) => InvokeBody::Json(value),
            Err(error) => return refused(StatusCode::BAD_REQUEST, &error.to_string()),
        }
    };
    let Some(webview) = server.app.get_webview_window("main") else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, "Agion démarre encore.");
    };
    let origin = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    let request = InvokeRequest {
        cmd: command,
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: origin.parse().expect("origin"),
        body,
        headers: HeaderMap::new(),
        invoke_key: tauri::test::INVOKE_KEY.into(),
    };
    let (tell, answer) = tokio::sync::oneshot::channel();
    let webview: &tauri::Webview<crate::Runtime> = webview.as_ref();
    webview.clone().on_message(
        request,
        Box::new(move |_, _, response, _, _| drop(tell.send(response))),
    );
    match answer.await {
        Ok(InvokeResponse::Ok(InvokeResponseBody::Json(text))) => {
            ([(header::CONTENT_TYPE, "application/json")], text).into_response()
        }
        Ok(InvokeResponse::Ok(InvokeResponseBody::Raw(bytes))) => {
            ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
        }
        Ok(InvokeResponse::Err(error)) => {
            (StatusCode::BAD_REQUEST, axum::Json(error.0)).into_response()
        }
        // The command panicked: panics.rs wrote why in the journal.
        Err(_) => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            "La commande s'est arrêtée sur une erreur.",
        ),
    }
}

#[derive(Deserialize)]
struct Place {
    start: Option<String>,
    seen: Option<u64>,
}

/// What happens, one JSON line at a time, for as long as the browser listens.
async fn follow(State(server): State<Server>, Query(place): Query<Place>) -> Response {
    let events = server.events;
    let news = events.news.subscribe();
    let seen = match place.seen {
        // Too long away, or Agion started again: the page must load again.
        Some(seen)
            if place.start.as_ref() != Some(&events.start) || events.after(seen).is_none() =>
        {
            return refused(StatusCode::GONE, "Agion a redémarré.");
        }
        Some(seen) => seen,
        None => events.kept().last,
    };
    let hello = Bytes::from(json!({"start": events.start, "n": seen}).to_string() + "\n");
    let rest = futures_util::stream::unfold(seen, move |mut seen| {
        let events = events.clone();
        let mut news = news.clone();
        async move {
            let wait = news.wait_for(|last| *last > seen);
            let block = match tokio::time::timeout(HEARTBEAT, wait).await {
                Ok(_) => {
                    // Too slow to keep up: it ends here, and the browser loads again.
                    let (lines, last) = events.after(seen)?;
                    seen = last;
                    Bytes::from(lines.concat())
                }
                Err(_) => Bytes::from_static(b"\n"),
            };
            Some((block, seen))
        }
    });
    let lines = futures_util::stream::once(async { hello }).chain(rest);
    let lines = lines.map(Ok::<_, std::convert::Infallible>);
    (
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            // For a proxy that would keep the lines to send them together.
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Body::from_stream(lines),
    )
        .into_response()
}

#[derive(Deserialize)]
struct Wanted {
    path: PathBuf,
}

/// A file of the server, for the browser to keep.
async fn download(Query(wanted): Query<Wanted>) -> Response {
    let open = async {
        let file = tokio::fs::File::open(&wanted.path).await?;
        let meta = file.metadata().await?;
        Ok::<_, std::io::Error>((file, meta))
    };
    let (file, meta) = match open.await {
        Ok(found) => found,
        Err(error) => {
            return refused(
                StatusCode::NOT_FOUND,
                &format!("Chemin inaccessible : {error}"),
            )
        }
    };
    if !meta.is_file() {
        return refused(StatusCode::BAD_REQUEST, "Ce n'est pas un fichier.");
    }
    let blocks = futures_util::stream::unfold(file, |mut file| async move {
        let mut block = Vec::with_capacity(64 * 1024);
        match file.read_buf(&mut block).await {
            Ok(0) => None,
            Ok(_) => Some((Ok(Bytes::from(block)), file)),
            Err(error) => Some((Err(error), file)),
        }
    });
    (
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CONTENT_LENGTH, meta.len().to_string()),
        ],
        Body::from_stream(blocks),
    )
        .into_response()
}

fn uploads(data_dir: &Path) -> PathBuf {
    data_dir.join("uploads")
}

fn remove_old_uploads(data_dir: &Path) {
    let folders = std::fs::read_dir(uploads(data_dir));
    for folder in folders.into_iter().flatten().flatten() {
        let old = folder
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > UPLOAD_KEPT));
        if old {
            let _ = std::fs::remove_dir_all(folder.path());
        }
    }
}

/// The last part of a name given by the browser: never a way out of its folder.
fn file_name(name: &str) -> String {
    let name: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    // In bytes, as the disk counts, with room for the characters of the end.
    let cut = (0..=200)
        .rev()
        .find(|at| *at >= name.len() || name.is_char_boundary(*at));
    match name[..cut.unwrap_or(0).min(name.len())].trim() {
        "" | "." | ".." => "fichier".into(),
        name => name.into(),
    }
}

#[derive(Deserialize)]
struct Sent {
    name: String,
}

/// A file of the computer of the user: gives its path here.
async fn upload(Query(sent): Query<Sent>, request: Request) -> Response {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = data_dir();
    // A server runs for months: cleaned here too, not at its start only.
    if NEXT.fetch_add(1, Ordering::Relaxed) % 16 == 15 {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || remove_old_uploads(&dir));
    }
    let folder = uploads(&dir).join(uuid::Uuid::new_v4().to_string());
    let path = folder.join(file_name(&sent.name));
    let write = async {
        tokio::fs::create_dir_all(&folder).await?;
        let mut file = tokio::fs::File::create(&path).await?;
        let mut body = request.into_body().into_data_stream();
        let mut size = 0;
        while let Some(block) = body.next().await {
            let block = block.map_err(std::io::Error::other)?;
            size += block.len() as u64;
            if size > MAX_UPLOAD {
                return Err(std::io::Error::other("il dépasse 2 Go"));
            }
            file.write_all(&block).await?;
        }
        file.flush().await
    };
    match write.await {
        Ok(()) => axum::Json(json!(path)).into_response(),
        Err(error) => {
            let _ = tokio::fs::remove_dir_all(&folder).await;
            refused(
                StatusCode::BAD_REQUEST,
                &format!("Le fichier n'a pas pu être envoyé : {error}"),
            )
        }
    }
}

#[derive(Serialize)]
pub struct Folder {
    path: PathBuf,
    parent: Option<PathBuf>,
    folders: Vec<String>,
    files: Vec<String>,
}

/// What a folder of the server holds, to choose in it from the browser: its
/// folders, and its files that end in one of `extensions`.
#[tauri::command]
pub async fn list_folder(
    path: Option<String>,
    extensions: Option<Vec<String>>,
) -> Result<Folder, String> {
    let extensions = extensions.unwrap_or_default();
    let asked = path.filter(|path| !path.trim().is_empty());
    let path = match asked {
        Some(path) => crate::config::expand_tilde(path.trim()),
        None => dirs::home_dir().unwrap_or_else(|| "/".into()),
    };
    tokio::task::spawn_blocking(move || {
        let path = crate::security::canonicalize(&path)
            .map_err(|e| format!("Dossier inaccessible : {e}"))?;
        let entries =
            std::fs::read_dir(&path).map_err(|e| format!("Dossier inaccessible : {e}"))?;
        let (mut folders, mut files) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let entry = entry.path();
            if entry.is_dir() {
                folders.push(name);
            } else if entry.extension().is_some_and(|kind| {
                extensions
                    .iter()
                    .any(|known| kind.eq_ignore_ascii_case(known))
            }) {
                files.push(name);
            }
        }
        folders.sort_by_key(|name| name.to_lowercase());
        files.sort_by_key(|name| name.to_lowercase());
        Ok(Folder {
            parent: path.parent().map(Path::to_path_buf),
            path,
            folders,
            files,
        })
    })
    .await
    .map_err(|e| format!("lecture interrompue : {e}"))?
}

/// Asks the browser of the user to open a sign-in page.
pub fn show_sign_in(app: &AppHandle, url: &str) -> Result<(), String> {
    app.emit(SIGN_IN, url).map_err(|e| e.to_string())
}

/// The sign-in ends on an address of this computer, that the browser of the
/// user cannot reach from theirs: they paste it, and it is opened from here.
#[tauri::command]
pub async fn finish_sign_in(state: tauri::State<'_, AppState>, url: String) -> Result<(), String> {
    let url = returned(&url)?;
    let answer = state.http.get(url).send().await;
    answer
        .map(drop)
        .map_err(|_| "Agion n'attend plus cette connexion : recommence-la.".into())
}

fn returned(url: &str) -> Result<url::Url, String> {
    url::Url::parse(url.trim())
        .ok()
        .filter(|url| {
            let answers = |name: &str| url.query_pairs().any(|(key, _)| key == name);
            url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1")
                && answers("state")
                && (answers("code") || answers("error"))
        })
        .ok_or(
            "Colle l'adresse entière de la dernière page : elle commence par http://127.0.0.1"
                .into(),
        )
}

#[cfg(test)]
mod tests;
