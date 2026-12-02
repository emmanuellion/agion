use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use super::{str_arg, str_or, truncate_chars, u64_or, ToolContext};

#[allow(unused_assignments)]
fn find_chrome() -> Option<PathBuf> {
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

fn target_url(ctx: &ToolContext, raw: &str) -> Result<String, String> {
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
    let chrome = find_chrome().ok_or_else(|| {
        "Chrome/Edge/Chromium introuvable. Installe un navigateur Chromium pour utiliser browse.".to_string()
    })?;
    let url = target_url(ctx, &raw)?;
    if url.starts_with("http://") || url.starts_with("https://") {
        let parsed = url::Url::parse(&url).map_err(|e| format!("URL invalide : {e}"))?;
        crate::tools::web::check_egress(ctx, &parsed)?;
    }
    let width = u64_or(args, "width", 1280).clamp(320, 3840);
    let height = u64_or(args, "height", 900).clamp(240, 2160);
    let run_dir = ctx
        .data_dir
        .join("previews")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&run_dir).map_err(|e| format!("dossier aperçu impossible : {e}"))?;
    let profile = run_dir.join("profile");
    let mut command = tokio::process::Command::new(&chrome);
    command
        .arg("--headless")
        .arg("--disable-gpu")
        .arg("--no-sandbox")
        .arg("--hide-scrollbars")
        .arg("--disable-extensions")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--window-size={width},{height}"))
        .arg("--virtual-time-budget=3000")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if action == "screenshot" {
        let screenshot = run_dir.join("screenshot.png");
        command.arg(format!("--screenshot={}", screenshot.display()));
        command.arg(&url);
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
        command.arg("--dump-dom").arg(&url);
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

    #[test]
    fn local_url_is_file_scheme() {
        let ctx_dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            guard: crate::security::PathGuard::new(ctx_dir.path(), false),
            workspace: ctx_dir.path().to_path_buf(),
            data_dir: ctx_dir.path().to_path_buf(),
            resource_dir: ctx_dir.path().to_path_buf(),
            tools: crate::config::ToolsConfig::default(),
            shell_enabled: false,
            python_enabled: false,
            sandbox_enabled: false,
            http: reqwest::Client::new(),
        };
        std::fs::write(ctx_dir.path().join("page.html"), "<h1>x</h1>").unwrap();
        let url = target_url(&ctx, "page.html").unwrap();
        assert!(url.starts_with("file://"));
    }
}
