use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::{str_arg, str_or, truncate_chars, u64_or, ToolContext};

const OFFICE_PACKAGES: &[&str] = &[
    "python-docx",
    "openpyxl",
    "python-pptx",
    "Pillow",
    "PyMuPDF==1.24.14",
    "mammoth",
];

fn venv_dir(ctx: &ToolContext) -> PathBuf {
    ctx.data_dir.join("python-env")
}

pub(crate) fn venv_python(ctx: &ToolContext) -> PathBuf {
    let venv = venv_dir(ctx);
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

fn venv_override(ctx: &ToolContext) -> PathBuf {
    ctx.data_dir.join("python-use-venv")
}

/// Python runtime shipped inside the application bundle.
pub(crate) fn bundled_python(ctx: &ToolContext) -> Option<PathBuf> {
    let root = ctx.resource_dir.join("python");
    if !root.join("AGION_PYTHON_READY").exists() {
        return None;
    }
    let python = if cfg!(windows) {
        root.join("python.exe")
    } else {
        root.join("bin").join("python3")
    };
    python.exists().then_some(python)
}

/// Interpreter used by run_python / inspect_artifact: bundled runtime first,
/// then a venv created from it (if the bundled packages are incomplete), then
/// the system Python as a development fallback.
pub(crate) async fn interpreter(
    ctx: &ToolContext,
) -> Result<(PathBuf, Vec<String>, String), String> {
    let venv = venv_python(ctx);
    if venv_override(ctx).exists() && venv.exists() {
        return Ok((venv, Vec::new(), "venv".to_string()));
    }
    if let Some(bundled) = bundled_python(ctx) {
        return Ok((bundled, Vec::new(), "bundled".to_string()));
    }
    if venv.exists() {
        return Ok((venv, Vec::new(), "venv".to_string()));
    }
    let (program, prefix) = base_python().await?;
    Ok((PathBuf::from(program), prefix, "system".to_string()))
}

#[cfg(windows)]
fn no_window(command: &mut tokio::process::Command) {
    command.creation_flags(0x0800_0000);
}

#[cfg(not(windows))]
fn no_window(_command: &mut tokio::process::Command) {}

async fn base_python() -> Result<(String, Vec<String>), String> {
    #[cfg(windows)]
    let candidates: Vec<(&str, Vec<String>)> =
        vec![("python", vec![]), ("py", vec!["-3".to_string()])];
    #[cfg(not(windows))]
    let candidates: Vec<(&str, Vec<String>)> = vec![("python3", vec![]), ("python", vec![])];

    for (program, prefix) in candidates {
        let mut command = tokio::process::Command::new(program);
        command.args(&prefix).arg("--version");
        command.stdin(Stdio::null()).kill_on_drop(true);
        no_window(&mut command);
        let result = tokio::time::timeout(Duration::from_secs(5), command.output()).await;
        if let Ok(Ok(output)) = result {
            if output.status.success() {
                return Ok((program.to_string(), prefix));
            }
        }
    }
    Err("Python 3 est introuvable. Installe Python 3.9 ou plus récent, puis relance l'app.".into())
}

async fn capture(
    mut command: tokio::process::Command,
    timeout_secs: u64,
) -> Result<(std::process::Output, u64), String> {
    no_window(&mut command);
    let started = Instant::now();
    match crate::sandbox::output_within(command, Duration::from_secs(timeout_secs)).await {
        Ok(None) => Err(format!("processus interrompu après {timeout_secs}s")),
        Err(error) => Err(format!("impossible de lancer le processus : {error}")),
        Ok(Some(output)) => Ok((output, started.elapsed().as_millis() as u64)),
    }
}

async fn run_import_check(python: &Path) -> Result<Value, String> {
    let code = r#"import docx, openpyxl, pptx, PIL
import fitz, mammoth
print(f"python-docx={getattr(docx, '__version__', '?')}")
print(f"openpyxl={openpyxl.__version__}")
print(f"python-pptx={pptx.__version__}")
print(f"Pillow={PIL.__version__}")
print(f"PyMuPDF={getattr(fitz, '__version__', '?')}")
print("mammoth=ok")"#;
    let mut command = tokio::process::Command::new(python);
    command.arg("-c").arg(code);
    let (output, _) = capture(command, 30).await?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }
    Ok(json!({
        "python": String::from_utf8_lossy(&output.stdout).trim(),
        "packages": OFFICE_PACKAGES,
    }))
}

async fn install_packages(python: &Path) -> Result<Value, String> {
    // Make sure pip exists in the virtualenv.
    let mut pip_check = tokio::process::Command::new(python);
    pip_check.args(["-m", "pip", "--version"]);
    let pip_ok = matches!(capture(pip_check, 30).await, Ok((output, _)) if output.status.success());
    if !pip_ok {
        let mut ensure = tokio::process::Command::new(python);
        ensure.args(["-m", "ensurepip", "--upgrade"]);
        let (output, _) = capture(ensure, 120).await?;
        if !output.status.success() {
            return Err(format!(
                "pip est absent du venv : {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }

    let mut command = tokio::process::Command::new(python);
    command.args([
        "-m",
        "pip",
        "install",
        "--disable-pip-version-check",
        "--no-input",
        "python-docx",
        "openpyxl",
        "python-pptx",
        "Pillow",
        "PyMuPDF==1.24.14",
        "mammoth",
    ]);
    let (output, duration_ms) = capture(command, 300).await?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(format!(
            "installation des paquets impossible : {}",
            truncate_chars(&format!("{stdout}\n{stderr}"), 4000).0
        ));
    }
    let (stdout, cut_out) = truncate_chars(&stdout, 8000);
    let (stderr, cut_err) = truncate_chars(&stderr, 4000);
    Ok(json!({
        "installed": OFFICE_PACKAGES,
        "stdout": stdout,
        "stderr": stderr,
        "truncated": cut_out || cut_err,
        "duration_ms": duration_ms,
    }))
}

pub async fn setup(ctx: &ToolContext) -> Result<Value, String> {
    if !ctx.python_enabled {
        return Err("l'exécution Python est désactivée dans les réglages".into());
    }

    let bundled = bundled_python(ctx);
    if bundled.is_some() && !venv_override(ctx).exists() {
        if let Some(bundled_python) = &bundled {
            if let Ok(info) = run_import_check(bundled_python).await {
                return Ok(json!({
                    "environment": "bundled",
                    "python": bundled_python,
                    "already_ready": true,
                    "versions": info["python"],
                    "hint": "Le runtime Python et les bibliothèques Office sont inclus dans l'app. Aucune installation supplémentaire n'est nécessaire.",
                }));
            }
            // The bundled packages are incomplete: prepare a writable venv.
            std::fs::write(venv_override(ctx), b"1")
                .map_err(|e| format!("préparation du venv impossible : {e}"))?;
        }
    }

    let venv = venv_dir(ctx);
    let python = venv_python(ctx);

    if !python.exists() {
        let (program, prefix) = if let Some(bundled_python) = &bundled {
            (bundled_python.clone(), Vec::new())
        } else {
            let (program, prefix) = base_python().await?;
            (PathBuf::from(program), prefix)
        };
        std::fs::create_dir_all(&ctx.data_dir)
            .map_err(|e| format!("création du dossier de données impossible : {e}"))?;
        let mut command = tokio::process::Command::new(program);
        command.args(&prefix).arg("-m").arg("venv").arg(&venv);
        let (output, _) = capture(command, 180).await?;
        if !output.status.success() {
            return Err(format!(
                "création du venv impossible : {}",
                truncate_chars(&String::from_utf8_lossy(&output.stderr), 4000).0
            ));
        }
    }

    if !python.exists() {
        return Err(format!(
            "le venv Python n'a pas été créé ({})",
            venv.display()
        ));
    }

    if let Ok(info) = run_import_check(&python).await {
        if bundled.is_some() {
            let _ = std::fs::write(venv_override(ctx), b"1");
        }
        return Ok(json!({
            "environment": "venv",
            "venv": venv,
            "python": python,
            "already_ready": true,
            "versions": info["python"],
        }));
    }

    let installed = install_packages(&python).await?;
    let verified = run_import_check(&python).await?;
    if bundled.is_some() {
        let _ = std::fs::write(venv_override(ctx), b"1");
    }
    Ok(json!({
        "environment": "venv",
        "venv": venv,
        "python": python,
        "already_ready": false,
        "install": installed,
        "versions": verified["python"],
        "hint": "Tu peux maintenant utiliser python-docx, openpyxl, python-pptx, Pillow, PyMuPDF et mammoth avec run_python.",
    }))
}

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.python_enabled {
        return Err("l'exécution Python est désactivée dans les réglages".into());
    }

    let code = str_arg(args, "code")?;
    if code.trim().is_empty() {
        return Err("script Python vide".into());
    }
    let purpose = str_or(args, "purpose", "Exécuter un script Python");
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier d'exécution n'existe pas".into());
    }
    let timeout_secs = u64_or(args, "timeout_secs", 120).clamp(1, 300);

    // Python can modify many files; snapshot the workspace for undo.
    if !ctx.data_dir.starts_with(&ctx.workspace) {
        ctx.backup(&[&ctx.workspace], "exécution Python");
    }

    let (program, prefix, environment) = interpreter(ctx).await?;

    let runs_dir = crate::sandbox::scratch_dir(&ctx.data_dir);
    std::fs::create_dir_all(&runs_dir)
        .map_err(|e| format!("création du dossier de scripts impossible : {e}"))?;
    let script = runs_dir.join(format!("run-{}.py", uuid::Uuid::new_v4()));
    std::fs::write(&script, code.as_bytes())
        .map_err(|e| format!("écriture du script impossible : {e}"))?;

    #[cfg(windows)]
    if ctx.sandbox_enabled && crate::sandbox::available() {
        let mut args = prefix.clone();
        args.push("-u".to_string());
        args.push(script.to_string_lossy().to_string());
        let cwd_path = cwd.path.clone();
        let workspace = ctx.workspace.clone();
        let data_dir = ctx.data_dir.clone();
        let pretty_cwd = ctx.guard.pretty(&cwd.path);
        let program_for_sandbox = program.clone();
        let envs = vec![
            (
                "AGION_WORKSPACE".to_string(),
                workspace.to_string_lossy().to_string(),
            ),
            ("PYTHONUNBUFFERED".to_string(), "1".to_string()),
            ("PYTHONIOENCODING".to_string(), "utf-8".to_string()),
            ("PYTHONUTF8".to_string(), "1".to_string()),
            ("MPLBACKEND".to_string(), "Agg".to_string()),
        ];
        let result = tokio::task::spawn_blocking(move || {
            crate::sandbox::run_windows(
                &program_for_sandbox,
                &args,
                &cwd_path,
                &workspace,
                &data_dir,
                timeout_secs,
                &envs,
            )
        })
        .await
        .map_err(|error| format!("tâche sandbox interrompue : {error}"))?;
        let _ = std::fs::remove_file(&script);
        let output = result?;
        let (stdout, cut_out) = truncate_chars(&String::from_utf8_lossy(&output.stdout), 20_000);
        let (stderr, cut_err) = truncate_chars(&String::from_utf8_lossy(&output.stderr), 20_000);
        return Ok(json!({
            "purpose": purpose,
            "cwd": pretty_cwd,
            "environment": environment,
            "python": program.to_string_lossy(),
            "exit_code": output.status.code(),
            "success": output.status.success(),
            "stdout": stdout,
            "stderr": stderr,
            "truncated": cut_out || cut_err,
            "duration_ms": output.duration_ms,
            "sandbox": output.backend
        }));
    }

    let mut command = crate::sandbox::python_command(
        &program,
        &prefix,
        &cwd.path,
        &ctx.data_dir,
        ctx.sandbox_enabled,
    );
    command
        .arg("-u")
        .arg(&script)
        .current_dir(&cwd.path)
        .env("AGION_WORKSPACE", &ctx.workspace)
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .env("MPLBACKEND", "Agg");

    let result = capture(command, timeout_secs).await;
    let _ = std::fs::remove_file(&script);
    let (output, duration_ms) = result?;

    let (stdout, cut_out) = truncate_chars(&String::from_utf8_lossy(&output.stdout), 20_000);
    let (stderr, cut_err) = truncate_chars(&String::from_utf8_lossy(&output.stderr), 20_000);

    Ok(json!({
        "purpose": purpose,
        "cwd": ctx.guard.pretty(&cwd.path),
        "environment": environment,
        "python": program.to_string_lossy(),
        "exit_code": output.status.code(),
        "success": output.status.success(),
        "stdout": stdout,
        "stderr": stderr,
        "truncated": cut_out || cut_err,
        "duration_ms": duration_ms,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ToolsConfig;
    use crate::security::PathGuard;

    fn ctx(dir: &Path) -> ToolContext {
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
    async fn runs_a_simple_script() {
        if base_python().await.is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("agion-python-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = run(
            &ctx(&dir),
            &json!({"code": "print(6 * 7)", "purpose": "test"}),
        )
        .await
        .unwrap();
        assert_eq!(out["exit_code"], 0);
        assert_eq!(out["stdout"].as_str().unwrap().trim(), "42");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    #[ignore = "requires network access to install the Office packages"]
    async fn installs_and_creates_office_files() {
        let dir = std::env::temp_dir().join(format!("agion-python-setup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = setup(&ctx(&dir)).await.expect("python setup");
        assert!(out["already_ready"].is_boolean());
        assert!(out["versions"].as_str().unwrap_or("").contains("openpyxl"));

        let script = r#"from docx import Document
from openpyxl import Workbook
from pptx import Presentation

Document().save("test.docx")
wb = Workbook()
wb.active["A1"] = "bonjour"
wb.save("test.xlsx")
Presentation().save("test.pptx")
print("office-ok")
"#;
        let generated = run(
            &ctx(&dir),
            &json!({"code": script, "purpose": "test office"}),
        )
        .await
        .unwrap();
        assert_eq!(generated["exit_code"], 0, "{}", generated["stderr"]);
        assert_eq!(generated["stdout"].as_str().unwrap().trim(), "office-ok");
        assert!(dir.join("test.docx").exists());
        assert!(dir.join("test.xlsx").exists());
        assert!(dir.join("test.pptx").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn uses_bundled_runtime_when_staged() {
        let resource = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        if !resource.join("python/AGION_PYTHON_READY").exists() {
            return;
        }
        if cfg!(target_os = "macos") && !resource.join("python/bin/python3").exists() {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("agion-python-bundled-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = ctx(&dir);
        c.resource_dir = resource;
        let (python, _, environment) = interpreter(&c).await.unwrap();
        assert_eq!(environment, "bundled");
        assert!(python.exists());
        let out = run(
            &c,
            &json!({"code": "import docx, openpyxl, pptx, fitz, mammoth; print('bundled-ok')"}),
        )
        .await
        .unwrap();
        assert_eq!(out["exit_code"], 0, "{}", out["stderr"]);
        assert_eq!(out["stdout"].as_str().unwrap().trim(), "bundled-ok");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn runs_python_inside_the_macos_sandbox() {
        if base_python().await.is_err() || !crate::sandbox::available() {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("agion-python-sandbox-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = ctx(&dir);
        c.sandbox_enabled = true;
        let out = run(&c, &json!({"code": "print('sandbox-ok')"}))
            .await
            .unwrap();
        assert_eq!(out["exit_code"], 0, "{}", out["stderr"]);
        assert_eq!(out["stdout"].as_str().unwrap().trim(), "sandbox-ok");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn refuses_when_disabled() {
        let dir = std::env::temp_dir().join(format!("agion-python-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = ctx(&dir);
        c.python_enabled = false;
        assert!(run(&c, &json!({"code": "print(1)"})).await.is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
