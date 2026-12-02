use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

use super::{bool_or, str_or, truncate_chars, u64_or, ToolContext};

const GIT_TIMEOUT: Duration = Duration::from_secs(25);

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let action = str_or(args, "action", "status").to_ascii_lowercase();
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier git n'existe pas".into());
    }
    let mut command = tokio::process::Command::new("git");
    // A repository's own config can name programs git runs on status or diff.
    // Reading must never execute anything.
    command
        .arg("-C")
        .arg(&cwd.path)
        .args(["-c", "core.fsmonitor=false"]);
    match action.as_str() {
        "status" => {
            command.args(["status", "--short", "--branch"]);
        }
        "diff" => {
            command.args([
                "diff",
                "--stat",
                "--patch",
                "--no-ext-diff",
                "--no-textconv",
            ]);
            if bool_or(args, "staged", false) {
                command.arg("--staged");
            }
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
        "truncated": cut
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
            subagents: false,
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

    #[tokio::test]
    async fn never_runs_programs_named_by_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let ran = dir.path().join("ran");
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .status()
                .is_ok_and(|status| status.success())
        };
        if !git(&["init", "-q"]) {
            return;
        }
        let hook = format!("touch {}", ran.display());
        git(&["config", "core.fsmonitor", &hook]);
        std::fs::write(dir.path().join(".gitattributes"), "*.txt diff=evil\n").unwrap();
        git(&["config", "diff.evil.textconv", &hook]);
        std::fs::write(dir.path().join("a.txt"), "un").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "core.fsmonitor=false",
            "-c",
            "user.email=a@b.c",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "x",
        ]);
        std::fs::write(dir.path().join("a.txt"), "deux").unwrap();
        let _ = std::fs::remove_file(&ran);

        let ctx = crate::tools::test_context(dir.path());
        run(&ctx, &json!({"action": "status"})).await.unwrap();
        run(&ctx, &json!({"action": "diff"})).await.unwrap();
        assert!(!ran.exists(), "git a exécuté un programme du dépôt");
    }
}
