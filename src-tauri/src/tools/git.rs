use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

use super::{str_or, truncate_chars, u64_or, ToolContext};

const GIT_TIMEOUT: Duration = Duration::from_secs(25);

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let action = str_or(args, "action", "status").to_ascii_lowercase();
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier git n'existe pas".into());
    }
    let mut command = tokio::process::Command::new("git");
    command.arg("-C").arg(&cwd.path);
    match action.as_str() {
        "status" => {
            command.args(["status", "--short", "--branch"]);
        }
        "diff" => {
            command.args(["diff", "--stat", "--no-ext-diff"]);
            let max_lines = u64_or(args, "max_lines", 200).clamp(1, 1000);
            command.arg(format!("--unified={max_lines}"));
        }
        "log" => {
            command.args(["log", "--oneline", "--decorate", "-n"]);
            command.arg(u64_or(args, "limit", 20).clamp(1, 100).to_string());
        }
        other => return Err(format!("action git inconnue : {other} (status, diff, log)")),
    }
    command
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(GIT_TIMEOUT, command.output())
        .await
        .map_err(|_| "git a dépassé le délai".to_string())?
        .map_err(|e| format!("git introuvable ou impossible à lancer : {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(format!(
            "git {} a échoué : {}",
            action,
            truncate_chars(stderr.trim(), 2000).0
        ));
    }
    let (stdout, cut) = truncate_chars(&stdout, 20_000);
    Ok(json!({
        "action": action,
        "cwd": ctx.guard.pretty(&cwd.path),
        "output": stdout,
        "truncated": cut,
        "branch_hint": action == "status"
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ToolsConfig;
    use crate::security::PathGuard;

    fn ctx(dir: &std::path::Path) -> ToolContext {
        ToolContext {
            guard: PathGuard::new(dir, false),
            workspace: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            resource_dir: dir.to_path_buf(),
            tools: ToolsConfig::default(),
            shell_enabled: false,
            python_enabled: false,
            sandbox_enabled: false,
            http: reqwest::Client::new(),
        }
    }

    #[tokio::test]
    async fn reports_git_status_when_available() {
        let dir = std::env::temp_dir().join(format!("agion-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let init = tokio::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .await;
        if init.map(|status| !status.success()).unwrap_or(true) {
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }
        let out = run(&ctx(&dir), &json!({"action": "status"})).await.unwrap();
        assert!(out["output"].as_str().unwrap().contains("##"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
