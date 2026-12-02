use serde_json::{json, Value};
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::{str_arg, str_or, u64_or, ToolContext};

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.shell_enabled {
        return Err("l'exécution de commandes est désactivée dans les réglages".into());
    }
    let command = str_arg(args, "command")?;
    if command.trim().is_empty() {
        return Err("commande vide".into());
    }
    let cwd_raw = str_or(args, "cwd", ".");
    let cwd = ctx.guard.resolve(&cwd_raw)?;
    if !cwd.path.is_dir() {
        return Err("le dossier d'exécution n'existe pas".into());
    }
    let timeout_secs = u64_or(args, "timeout_secs", 60).clamp(1, 300);

    // A shell command can modify many files; snapshot the workspace so the
    // global undo can restore the whole operation (bounded by backup limits).
    if !ctx.data_dir.starts_with(&ctx.workspace) {
        ctx.backup(&[&ctx.workspace], "exécution shell");
    }

    #[cfg(windows)]
    if ctx.sandbox_enabled && crate::sandbox::available() {
        let command_for_sandbox = command.clone();
        let cwd_path = cwd.path.clone();
        let workspace = ctx.workspace.clone();
        let data_dir = ctx.data_dir.clone();
        let pretty_cwd = ctx.guard.pretty(&cwd.path);
        let output = tokio::task::spawn_blocking(move || {
            crate::sandbox::run_windows(
                std::path::Path::new("cmd.exe"),
                &["/C".to_string(), command_for_sandbox],
                &cwd_path,
                &workspace,
                &data_dir,
                timeout_secs,
                &[(
                    "AGION_WORKSPACE".to_string(),
                    workspace.to_string_lossy().to_string(),
                )],
            )
        })
        .await
        .map_err(|error| format!("tâche sandbox interrompue : {error}"))??;
        let (stdout, cut_out) =
            super::truncate_chars(&String::from_utf8_lossy(&output.stdout), 20_000);
        let (stderr, cut_err) =
            super::truncate_chars(&String::from_utf8_lossy(&output.stderr), 20_000);
        return Ok(json!({
            "command": command,
            "cwd": pretty_cwd,
            "exit_code": output.status.code(),
            "success": output.status.success(),
            "stdout": stdout,
            "stderr": stderr,
            "truncated": cut_out || cut_err,
            "duration_ms": output.duration_ms,
            "sandbox": output.backend
        }));
    }

    let mut cmd =
        crate::sandbox::shell_command(&command, &cwd.path, &ctx.data_dir, ctx.sandbox_enabled);

    cmd.current_dir(&cwd.path)
        .env("AGION_WORKSPACE", &ctx.workspace)
        .stdin(Stdio::null())
        .kill_on_drop(true);

    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let started = Instant::now();
    let output = tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output()).await;
    let duration_ms = started.elapsed().as_millis() as u64;

    match output {
        Err(_) => Err(format!(
            "commande interrompue après {timeout_secs}s (elle a peut-être continué en arrière-plan)"
        )),
        Ok(Err(e)) => Err(format!("impossible de lancer la commande : {e}")),
        Ok(Ok(out)) => {
            let (stdout, cut_out) =
                super::truncate_chars(&String::from_utf8_lossy(&out.stdout), 20_000);
            let (stderr, cut_err) =
                super::truncate_chars(&String::from_utf8_lossy(&out.stderr), 20_000);
            Ok(json!({
                "command": command,
                "cwd": ctx.guard.pretty(&cwd.path),
                "exit_code": out.status.code(),
                "success": out.status.success(),
                "stdout": stdout,
                "stderr": stderr,
                "truncated": cut_out || cut_err,
                "duration_ms": duration_ms
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ToolsConfig;
    use crate::security::PathGuard;

    fn ctx() -> (std::path::PathBuf, ToolContext) {
        let dir = std::env::temp_dir().join(format!("agion-shell-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = ToolContext {
            guard: PathGuard::new(&dir, false),
            workspace: dir.clone(),
            data_dir: dir.clone(),
            resource_dir: dir.clone(),
            tools: ToolsConfig::default(),
            shell_enabled: true,
            python_enabled: false,
            sandbox_enabled: false,
            subagents: false,
            http: reqwest::Client::new(),
        };
        (dir, c)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_echo() {
        let (dir, c) = ctx();
        let out = run(&c, &json!({"command": "echo bonjour"})).await.unwrap();
        assert_eq!(out["stdout"].as_str().unwrap().trim(), "bonjour");
        assert_eq!(out["exit_code"], 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn captures_failure() {
        let (dir, c) = ctx();
        let out = run(&c, &json!({"command": "exit 3"})).await.unwrap();
        assert_eq!(out["exit_code"], 3);
        assert_eq!(out["success"], false);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
