//! The page the agent is writing, shown in Agion while it works: a small web
//! server on this computer, one per workspace.
//!
//! Not a Tauri protocol: Tauri takes its own protocols for the application
//! itself, and would let the page call Agion's commands.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use url::Url;

use crate::security::PathGuard;

/// What a page is made of. Anything else of the workspace is not served: the
/// page may load scripts from the web, which could read it.
const TYPES: &[(&str, &str)] = &[
    ("html", "text/html; charset=utf-8"),
    ("htm", "text/html; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("json", "application/json"),
    ("webmanifest", "application/manifest+json"),
    ("wasm", "application/wasm"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("ico", "image/x-icon"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
];

/// Reloaded from inside, the page keeps its scroll position and does not flash.
const RELOAD: &str = "<script>addEventListener('message',e=>{if(e.source===parent&&e.data==='agion-reload')location.reload()})</script>";

fn type_of(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    TYPES
        .iter()
        .find(|(known, _)| *known == extension)
        .map(|(_, mime)| *mime)
}

/// Address of a page, its server started if needed. One from elsewhere is served
/// with its own folder.
pub async fn address(workspace: &Path, page: &str, allow_outside: bool) -> Result<String, String> {
    let file = PathGuard::new(workspace, allow_outside).resolve(page)?.path;
    if !file.is_file() || !type_of(&file).is_some_and(|mime| mime.starts_with("text/html")) {
        return Err("cette page n'existe plus".into());
    }
    let mut root = crate::security::canonicalize(workspace)
        .map_err(|e| format!("dossier introuvable : {e}"))?;
    if !file.starts_with(&root) {
        root = file.parent().ok_or("dossier introuvable")?.to_path_buf();
    }
    let inside = file
        .strip_prefix(&root)
        .map_err(|_| "dossier introuvable")?;
    let port = server(&root).await?;
    let mut url = Url::parse(&format!("http://127.0.0.1:{port}/")).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "adresse invalide")?
        .extend(
            inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy()),
        );
    Ok(url.to_string())
}

/// On a server the user forwards a port by hand: the first ones are always the same.
async fn listener() -> std::io::Result<TcpListener> {
    #[cfg(not(feature = "desktop"))]
    for port in 18792..18800 {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
            return Ok(listener);
        }
    }
    TcpListener::bind("127.0.0.1:0").await
}

async fn server(root: &Path) -> Result<u16, String> {
    static PORTS: OnceLock<Mutex<HashMap<PathBuf, u16>>> = OnceLock::new();
    let mut ports = PORTS.get_or_init(Default::default).lock().await;
    if let Some(port) = ports.get(root) {
        return Ok(*port);
    }
    let failed = |e: std::io::Error| format!("l'aperçu n'a pas pu démarrer : {e}");
    let listener = listener().await.map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let folder = root.to_path_buf();
    tokio::spawn(async move {
        loop {
            // A refused connection is no reason to stop serving the others.
            let Ok((socket, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let folder = folder.clone();
            tokio::spawn(async move {
                let _ =
                    tokio::time::timeout(Duration::from_secs(30), answer(socket, &folder, port))
                        .await;
            });
        }
    });
    ports.insert(root.to_path_buf(), port);
    Ok(port)
}

// shortcut: no byte ranges, a video plays but cannot be sought; answer Range if that matters.
async fn answer(mut socket: TcpStream, root: &Path, port: u16) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut buffer = [0u8; 4096];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < 32 * 1024 {
        match socket.read(&mut buffer).await? {
            0 => break,
            n => head.extend_from_slice(&buffer[..n]),
        }
    }
    let request = String::from_utf8_lossy(&head);
    let header = |name: &str| {
        request.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    let mut first = request
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace();
    let (method, target) = (
        first.next().unwrap_or_default(),
        first.next().unwrap_or("/"),
    );

    // Another name for this address is a website of the web trying to read the workspace.
    let (status, mime, body) = if header("host") != Some(&format!("127.0.0.1:{port}")) {
        ("403 Forbidden", "text/plain", Vec::new())
    } else if !matches!(method, "GET" | "HEAD") {
        ("405 Method Not Allowed", "text/plain", Vec::new())
    } else {
        match find(root, target, header("referer")) {
            Some((file, mime)) => {
                let mut body = tokio::fs::read(file).await?;
                if mime.starts_with("text/html") {
                    body.extend_from_slice(RELOAD.as_bytes());
                }
                ("200 OK", mime, body)
            }
            // Shown in the frame, and able to come back with the page.
            None => {
                let body = format!("<!doctype html><title>Page introuvable</title><p>Cette page n'existe plus.</p>{RELOAD}");
                ("404 Not Found", TYPES[0].1, body.into_bytes())
            }
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\nConnection: close\r\n\r\n",
        body.len()
    );
    socket.write_all(head.as_bytes()).await?;
    if method != "HEAD" {
        socket.write_all(&body).await?;
    }
    socket.shutdown().await
}

/// The file behind a request. « /style.css » asked by site/index.html is looked
/// for in the workspace, then in site: only its author knows which one is the root.
fn find(root: &Path, target: &str, referer: Option<&str>) -> Option<(PathBuf, &'static str)> {
    let base = Url::from_directory_path(root).ok()?;
    let path = target.split(['?', '#']).next()?.trim_start_matches('/');
    let mut folders = vec![String::new()];
    if let Some(from) = referer.and_then(|value| Url::parse(value).ok()) {
        let mut folder = from.path().trim_start_matches('/');
        while let Some((parent, _)) = folder.rsplit_once('/') {
            folders.push(format!("{parent}/"));
            folder = parent;
        }
    }
    let guard = PathGuard::new(root, false);
    folders.iter().find_map(|folder| {
        // The address decodes the %20, the guard follows the links and refuses what leaves the folder.
        let file = base
            .join(&format!("./{folder}{path}"))
            .ok()?
            .to_file_path()
            .ok()?;
        let mut file = guard.resolve(file.to_str()?).ok()?.path;
        if file.is_dir() {
            file.push("index.html");
        }
        let inside = file
            .strip_prefix(crate::security::canonicalize(root).ok()?)
            .ok()?;
        let hidden = inside
            .components()
            .any(|part| part.as_os_str().to_string_lossy().starts_with('.'));
        let mime = type_of(&file)?;
        (!hidden && file.is_file()).then_some((file, mime))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(port: u16, host: &str, path: &str, referer: &str) -> String {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nReferer: {referer}\r\n\r\n");
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        socket.read_to_string(&mut reply).await.unwrap();
        reply
    }

    #[tokio::test]
    async fn serves_a_page_and_its_files_but_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir_all(work.join("mon site/css")).unwrap();
        for (name, text) in [
            ("work/mon site/index.html", "<h1>Bonjour</h1>"),
            ("work/mon site/css/a.css", "h1{}"),
            ("work/mon site/.env", "CLE=1"),
            ("work/mon site/cle.pem", "secret"),
            ("work/.git.json", "{}"),
            ("dehors.html", "dehors"),
        ] {
            std::fs::write(dir.path().join(name), text).unwrap();
        }

        let url = Url::parse(&address(&work, "mon site/index.html", false).await.unwrap()).unwrap();
        assert_eq!(url.path(), "/mon%20site/index.html");
        let port = url.port().unwrap();
        let host = format!("127.0.0.1:{port}");
        let page = get(port, &host, url.path(), "").await;
        assert!(
            page.starts_with("HTTP/1.1 200")
                && page.contains("Bonjour")
                && page.contains("agion-reload")
        );
        assert!(get(port, &host, "/mon%20site/", "")
            .await
            .contains("Bonjour"));
        // From the root of the site, which is not the one of the workspace.
        assert!(get(port, &host, "/css/a.css?v=2", url.as_str())
            .await
            .ends_with("h1{}"));
        assert!(get(port, &host, "/css/a.css", "")
            .await
            .starts_with("HTTP/1.1 404"));

        for refused in [
            "/mon%20site/.env",
            "/mon%20site/cle.pem",
            "/.git.json",
            "/../dehors.html",
            "/..%2fdehors.html",
            "/..%5cdehors.html",
        ] {
            assert!(
                get(port, &host, refused, "")
                    .await
                    .starts_with("HTTP/1.1 404"),
                "{refused}"
            );
        }
        assert!(get(port, "site.example", url.path(), "")
            .await
            .starts_with("HTTP/1.1 403"));
        assert!(address(&work, "../dehors.html", false).await.is_err());
        assert!(address(&work, "../dehors.html", true)
            .await
            .unwrap()
            .ends_with("/dehors.html"));
        // The same folder keeps its address.
        assert_eq!(
            address(&work, "mon site/index.html", false).await.unwrap(),
            url.to_string()
        );
    }
}
