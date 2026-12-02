use serde_json::{json, Value};

use super::{str_or, u64_or, ToolContext};

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.shell_enabled {
        return Err("l'exécution de tests nécessite les commandes shell".into());
    }
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier de test n'existe pas".into());
    }
    let command = if let Some(command) = args
        .get("command")
        .and_then(|value| value.as_str())
        .filter(|value| !value.trim().is_empty())
    {
        command.to_string()
    } else if cwd.path.join("package.json").exists() {
        "npm test".to_string()
    } else if cwd.path.join("Cargo.toml").exists() {
        "cargo test".to_string()
    } else if cwd.path.join("pyproject.toml").exists()
        || cwd.path.join("pytest.ini").exists()
        || cwd.path.join("setup.cfg").exists()
    {
        "python -m pytest".to_string()
    } else {
        return Err(
            "aucun runner détecté (package.json, Cargo.toml ou configuration pytest). Fournis command."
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
        "result": result
    }))
}
