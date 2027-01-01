use serde_json::{json, Value};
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

    let mut parsed =
        super::python::own_script(ctx, include_str!("read_document.py"), &request, TIMEOUT)
            .await
            .map_err(|error| format!("lecture de « {shown} » impossible : {error}"))?;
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
