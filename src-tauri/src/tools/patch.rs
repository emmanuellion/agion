use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

use super::{str_arg, str_or, ToolContext};

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let patch = str_arg(args, "patch")?;
    if patch.trim().is_empty() {
        return Err("patch vide".into());
    }
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier du patch n'existe pas".into());
    }
    if !ctx.data_dir.starts_with(&ctx.workspace) {
        ctx.backup(&[&ctx.workspace], "application de patch");
    }
    let dir = ctx.data_dir.join("patches");
    std::fs::create_dir_all(&dir).map_err(|e| format!("dossier de patch impossible : {e}"))?;
    let file = dir.join(format!("{}.patch", uuid::Uuid::new_v4()));
    std::fs::write(&file, patch.as_bytes())
        .map_err(|e| format!("écriture du patch impossible : {e}"))?;

    let check = git_apply(&cwd.path, &file, true).await;
    if let Err(error) = &check {
        let _ = std::fs::remove_file(&file);
        return Err(format!("le patch ne s'applique pas : {error}"));
    }
    let result = git_apply(&cwd.path, &file, false).await;
    let _ = std::fs::remove_file(&file);
    let stdout = result?;
    Ok(json!({
        "cwd": ctx.guard.pretty(&cwd.path),
        "result": stdout,
        "undo_available": true
    }))
}

async fn git_apply(
    cwd: &std::path::Path,
    file: &std::path::Path,
    check: bool,
) -> Result<String, String> {
    let mut command = tokio::process::Command::new("git");
    command
        .arg("-C")
        .arg(cwd)
        .arg("apply")
        .arg("--whitespace=nowarn");
    if check {
        command.arg("--check");
    }
    command.arg(file).stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = tokio::time::timeout(Duration::from_secs(60), command.output())
        .await
        .map_err(|_| "git apply a dépassé le délai".to_string())?
        .map_err(|e| format!("git introuvable : {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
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
    async fn applies_a_simple_patch_when_git_exists() {
        let dir = std::env::temp_dir().join(format!("agion-patch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "ancien\n").unwrap();
        let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-ancien\n+nouveau\n";
        if tokio::process::Command::new("git")
            .arg("--version")
            .output()
            .await
            .is_err()
        {
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }
        run(&ctx(&dir), &json!({"patch": patch, "cwd": "."}))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "nouveau\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
