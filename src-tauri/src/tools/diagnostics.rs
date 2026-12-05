use serde_json::{json, Value};

use super::{str_or, u64_or, ToolContext};

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    // One file: the language server, which needs no shell.
    if args
        .get("path")
        .and_then(Value::as_str)
        .is_some_and(|path| !path.trim().is_empty())
    {
        return crate::lsp::diagnostics(ctx, args).await;
    }
    if !ctx.shell_enabled {
        return Err("vérifier tout le projet demande les commandes shell. Donne path pour diagnostiquer un fichier avec le serveur de langage.".into());
    }
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier de diagnostic n'existe pas".into());
    }
    let command = if let Some(command) = args
        .get("command")
        .and_then(|value| value.as_str())
        .filter(|value| !value.trim().is_empty())
    {
        command.to_string()
    } else if cwd.path.join("Cargo.toml").exists() {
        "cargo check --message-format short".to_string()
    } else if cwd.path.join("tsconfig.json").exists() {
        "npx tsc --noEmit".to_string()
    } else if cwd.path.join("pyproject.toml").exists() {
        "python -m compileall -q .".to_string()
    } else if cwd.path.join("package.json").exists() {
        "npm run build --if-present".to_string()
    } else {
        return Err(
            "aucun projet détecté (Cargo.toml, tsconfig.json, pyproject.toml ou package.json). Fournis command."
                .into(),
        );
    };
    let timeout_secs = u64_or(args, "timeout_secs", 300).clamp(1, 300);
    let result = super::shell::run(
        ctx,
        &json!({
            "command": command,
            "cwd": cwd.path.to_string_lossy(),
            "timeout_secs": timeout_secs
        }),
    )
    .await?;
    Ok(json!({
        "detected_command": command,
        "result": result,
        "note": "Diagnostic de build, pas un serveur LSP."
    }))
}
