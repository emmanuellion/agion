use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

use super::{opt_str, str_arg, u64_or, ToolContext};

const TIMEOUT: Duration = Duration::from_secs(60);

/// Text extraction for PDF and Office files, through the bundled Python.
pub async fn read(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let resolved = ctx.guard.resolve(&str_arg(args, "path")?)?;
    let shown = ctx.guard.pretty(&resolved.path);
    if !resolved.path.is_file() {
        return Err(format!("« {shown} » n'est pas un fichier"));
    }
    let request = json!({
        "path": resolved.path.to_string_lossy(),
        "pages": opt_str(args, "pages"),
        "max_chars": u64_or(args, "max_chars", 12_000).clamp(500, 50_000),
    });

    let (python, prefix, _) = super::python::interpreter(ctx).await?;
    let mut command = tokio::process::Command::new(&python);
    command
        .args(&prefix)
        .arg("-c")
        .arg(include_str!("read_document.py"))
        .arg(request.to_string())
        // Avec -c, Python importe d'abord depuis son dossier courant : pas celui de l'app.
        .current_dir(&ctx.data_dir)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1");
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);

    let output = tokio::time::timeout(TIMEOUT, command.output())
        .await
        .map_err(|_| "lecture du document interrompue après 60 s".to_string())?
        .map_err(|e| format!("impossible de lancer Python : {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut parsed: Value = stdout
        .lines()
        .last()
        .and_then(|line| serde_json::from_str(line).ok())
        .ok_or_else(|| {
            let stderr = String::from_utf8_lossy(&output.stderr);
            format!(
                "lecture du document impossible : {}",
                super::truncate_chars(stderr.trim(), 600).0
            )
        })?;
    if let Some(error) = parsed["error"].as_str() {
        return Err(format!("lecture de « {shown} » impossible : {error}"));
    }
    parsed["path"] = json!(shown);
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_unknown_formats_and_missing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = crate::tools::test_context(tmp.path());
        ctx.python_enabled = true;
        assert!(read(&ctx, &json!({"path": "absent.pdf"})).await.is_err());

        if super::super::python::interpreter(&ctx).await.is_err() {
            return;
        }
        std::fs::write(tmp.path().join("notes.bin"), b"x").unwrap();
        let error = read(&ctx, &json!({"path": "notes.bin"})).await.unwrap_err();
        assert!(error.contains("non pris en charge"), "{error}");
    }
}
