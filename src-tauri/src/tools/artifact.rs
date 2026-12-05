use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

use super::{str_arg, u64_or, ToolContext};

pub async fn inspect(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.python_enabled {
        return Err("l'inspection des livrables nécessite l'exécution Python".into());
    }

    let raw = str_arg(args, "path")?;
    let resolved = ctx.guard.resolve(&raw)?;
    if !resolved.path.is_file() {
        return Err(format!(
            "« {} » n'est pas un fichier",
            ctx.guard.pretty(&resolved.path)
        ));
    }
    let max_pages = u64_or(args, "max_pages", 4).clamp(1, 10);

    let (python, _, _) = super::python::interpreter(ctx).await?;

    let preview_root = ctx.data_dir.join("previews");
    let out_dir = preview_root.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| format!("création du dossier d'aperçus impossible : {e}"))?;
    let script = out_dir.join("artifact_check.py");
    std::fs::write(&script, include_str!("artifact_check.py"))
        .map_err(|e| format!("écriture du script d'inspection impossible : {e}"))?;

    let payload = json!({
        "path": resolved.path.to_string_lossy(),
        "out_dir": out_dir.to_string_lossy(),
        "max_pages": max_pages,
    });

    let mut command = tokio::process::Command::new(&python);
    command
        .arg("-u")
        .arg(&script)
        .arg(payload.to_string())
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .env("MPLBACKEND", "Agg");
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(150), command.output()).await;
    let _ = std::fs::remove_file(&script);

    let output = match output {
        Err(_) => return Err("inspection interrompue après 150s".into()),
        Ok(Err(error)) => return Err(format!("impossible de lancer l'inspection : {error}")),
        Ok(Ok(output)) => output,
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let Some(json_line) = stdout
        .lines()
        .rev()
        .find(|line| line.starts_with("AGION_JSON:"))
    else {
        return Err(format!(
            "l'inspection n'a rien renvoyé. {}",
            stderr.trim().chars().take(1000).collect::<String>()
        ));
    };
    let parsed: Value = serde_json::from_str(json_line.trim_start_matches("AGION_JSON:"))
        .map_err(|e| format!("réponse d'inspection invalide : {e}"))?;

    if let Some(error) = parsed.get("error").and_then(|v| v.as_str()) {
        return Err(format!("inspection impossible : {error}"));
    }
    if !output.status.success() && parsed.get("checks").is_none() {
        return Err(format!(
            "l'inspection a échoué : {}",
            stderr.trim().chars().take(1000).collect::<String>()
        ));
    }

    Ok(parsed)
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
            python_enabled: true,
            sandbox_enabled: false,
            subagents: false,
            vision: false,
            mcp: Default::default(),
            http: reqwest::Client::new(),
        }
    }

    #[tokio::test]
    #[ignore = "requires python_setup and network access"]
    async fn inspects_a_generated_docx() {
        let dir = std::env::temp_dir().join(format!("agion-artifact-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = ctx(&dir);
        super::super::python::setup(&c).await.expect("python setup");
        let script = r#"from docx import Document
doc = Document()
doc.add_heading("Rapport", level=1)
doc.add_paragraph("Bonjour")
doc.save("rapport.docx")
"#;
        super::super::python::run(&c, &json!({"code": script, "purpose": "créer docx"}))
            .await
            .expect("create docx");

        let result = inspect(&c, &json!({"path": "rapport.docx"}))
            .await
            .expect("inspect");
        println!("artifact result: {result}");
        assert!(result["checks"].as_array().unwrap().len() >= 3);
        assert_eq!(result["kind"], "docx");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
