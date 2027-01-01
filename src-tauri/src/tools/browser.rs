use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use super::{str_arg, str_or, truncate_chars, u64_or, ToolContext};

/// Whether browse can work here.
pub fn available() -> bool {
    find_chrome().is_some()
}

#[allow(unused_assignments)]
pub(super) fn find_chrome() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        candidates = vec![
            PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
            PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"),
        ];
    }
    #[cfg(windows)]
    {
        for root in [
            std::env::var_os("PROGRAMFILES"),
            std::env::var_os("PROGRAMFILES(X86)"),
            std::env::var_os("LOCALAPPDATA"),
        ]
        .into_iter()
        .flatten()
        {
            candidates
                .push(PathBuf::from(root.clone()).join("Google/Chrome/Application/chrome.exe"));
            candidates.push(PathBuf::from(root).join("Microsoft/Edge/Application/msedge.exe"));
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        for name in [
            "google-chrome",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ] {
            if let Ok(path) = which(name) {
                candidates.push(path);
            }
        }
    }
    candidates.into_iter().find(|path| path.exists())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn which(name: &str) -> Result<PathBuf, ()> {
    std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join(name))
                .find(|path| path.exists())
        })
        .ok_or(())
}

pub(super) fn target_url(ctx: &ToolContext, raw: &str) -> Result<String, String> {
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Ok(raw.to_string());
    }
    let path = ctx.guard.resolve(raw)?;
    if !path.path.exists() {
        return Err("fichier local introuvable".into());
    }
    url::Url::from_file_path(&path.path)
        .map(|url| url.to_string())
        .map_err(|_| "chemin local invalide".into())
}

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "url")?;
    let action = str_or(args, "action", "screenshot").to_ascii_lowercase();
    if !matches!(action.as_str(), "screenshot" | "dom") {
        return Err("action navigateur inconnue (screenshot ou dom)".into());
    }
    let mut url = target_url(ctx, &raw)?;
    if url.starts_with("http://") || url.starts_with("https://") {
        let parsed = url::Url::parse(&url).map_err(|e| format!("URL invalide : {e}"))?;
        // Same rule as fetch_url: no local or private network address, except
        // a server the agent started in the background. Chrome gets the end of
        // the redirect chain, so it never follows a 302 to the local network.
        // shortcut: JS or meta-refresh navigation inside the page is not checked; block Chrome's network (proxy) if that matters.
        url = crate::tools::web::follow_redirects(ctx, parsed, "text/html,*/*;q=0.8")
            .await?
            .1
            .to_string();
    }
    let chrome = find_chrome().ok_or_else(|| {
        "Chrome/Edge/Chromium introuvable. Installe un navigateur Chromium pour utiliser browse.".to_string()
    })?;
    let width = u64_or(args, "width", 1280).clamp(320, 3840);
    let height = u64_or(args, "height", 900).clamp(240, 2160);
    let run_dir = ctx
        .data_dir
        .join("previews")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&run_dir).map_err(|e| format!("dossier aperçu impossible : {e}"))?;
    let profile = run_dir.join("profile");
    let result = capture(
        command_for(&chrome, &profile, width, height),
        &run_dir,
        &action,
        &url,
    )
    .await;
    // A Chrome profile weighs tens of megabytes and serves only this call.
    // A DOM dump leaves nothing worth keeping in the folder.
    let _ = std::fs::remove_dir_all(if action == "dom" { &run_dir } else { &profile });
    result
}

fn command_for(
    chrome: &std::path::Path,
    profile: &std::path::Path,
    width: u64,
    height: u64,
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(chrome);
    command
        .arg("--headless")
        .arg("--mute-audio")
        .arg("--disable-gpu")
        .arg("--hide-scrollbars")
        .arg("--disable-extensions")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--window-size={width},{height}"))
        .arg("--virtual-time-budget=3000")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    command
}

async fn capture(
    mut command: tokio::process::Command,
    run_dir: &std::path::Path,
    action: &str,
    url: &str,
) -> Result<Value, String> {
    if action == "screenshot" {
        let screenshot = run_dir.join("screenshot.png");
        command.arg(format!("--screenshot={}", screenshot.display()));
        command.arg(url);
        let output = tokio::time::timeout(Duration::from_secs(60), command.output())
            .await
            .map_err(|_| "navigateur interrompu après 60s".to_string())?
            .map_err(|e| format!("navigateur impossible à lancer : {e}"))?;
        if !screenshot.exists() {
            return Err(format!(
                "le navigateur n'a pas produit de capture : {}",
                truncate_chars(&String::from_utf8_lossy(&output.stderr), 800).0
            ));
        }
        Ok(json!({
            "url": url,
            "action": "screenshot",
            "previews": [{"path": screenshot.to_string_lossy(), "label": "Capture navigateur"}]
        }))
    } else {
        command.arg("--dump-dom").arg(url);
        let output = tokio::time::timeout(Duration::from_secs(60), command.output())
            .await
            .map_err(|_| "navigateur interrompu après 60s".to_string())?
            .map_err(|e| format!("navigateur impossible à lancer : {e}"))?;
        let (dom, cut) = truncate_chars(&String::from_utf8_lossy(&output.stdout), 20_000);
        Ok(json!({
            "url": url,
            "action": "dom",
            "dom": dom,
            "truncated": cut
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn refuses_private_network_addresses() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::tools::test_context(dir.path());
        for url in [
            "http://127.0.0.1:8080/",
            "http://192.168.1.1/admin",
            "http://localhost/",
        ] {
            let error = run(&ctx, &json!({"url": url, "action": "dom"}))
                .await
                .unwrap_err();
            assert!(!error.contains("introuvable"), "{url} : {error}");
        }
    }

    #[tokio::test]
    async fn refuses_a_redirect_to_the_local_network() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            shell_enabled: true,
            ..crate::tools::test_context(dir.path())
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let _ = socket.read(&mut [0u8; 1024]).await;
                let reply = "HTTP/1.1 302 Found\r\nLocation: http://192.168.1.1/admin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        // A background job announcing the port opens it, as for a dev server.
        let command = if !crate::tools::shell::speaks_bash(false) {
            format!(
                r"echo http://127.0.0.1:^{port} && %SystemRoot%\System32\PING.EXE -n 30 127.0.0.1 >NUL"
            )
        } else {
            format!("printf 'http://127.0.0.1:%s\\n' {port} && sleep 30")
        };
        let job = crate::tools::shell::run(
            &ctx,
            &json!({"command": command, "background": true, "wait_secs": 1}),
        )
        .await
        .unwrap();
        let url = format!("http://127.0.0.1:{port}/");
        let error = run(&ctx, &json!({"url": url, "action": "dom"}))
            .await
            .unwrap_err();
        crate::tools::shell::status(&ctx, &json!({"job_id": job["job_id"], "action": "stop"}))
            .await
            .unwrap();
        assert!(error.contains("192.168.1.1"), "{error}");
    }

    #[test]
    fn local_url_is_file_scheme() {
        let ctx_dir = tempfile::tempdir().unwrap();
        let ctx = crate::tools::test_context(ctx_dir.path());
        std::fs::write(ctx_dir.path().join("page.html"), "<h1>x</h1>").unwrap();
        let url = target_url(&ctx, "page.html").unwrap();
        assert!(url.starts_with("file://"));
    }

    #[test]
    fn only_the_restricted_mode_refuses_local_files_elsewhere() {
        let workspace = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let page = elsewhere.path().join("page.html");
        std::fs::write(&page, "<h1>x</h1>").unwrap();
        let mut ctx = crate::tools::test_context(workspace.path());
        assert!(target_url(&ctx, &page.to_string_lossy()).is_err());
        ctx.guard = crate::security::PathGuard::new(workspace.path(), true);
        assert!(target_url(&ctx, &page.to_string_lossy()).is_ok());
    }
}
