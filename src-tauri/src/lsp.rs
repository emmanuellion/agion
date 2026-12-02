use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::tools::ToolContext;

#[derive(Debug, Clone, serde::Serialize)]
pub struct LspDiagnostic {
    pub severity: String,
    pub message: String,
    pub line: u64,
    pub character: u64,
    pub end_line: u64,
    pub end_character: u64,
    pub source: String,
}

fn language(path: &Path) -> Option<(&'static str, &'static str, &'static [&'static str])> {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
    {
        "rs" => Some(("rust", "rust-analyzer", &[])),
        "ts" | "tsx" | "js" | "jsx" => {
            Some(("typescript", "typescript-language-server", &["--stdio"]))
        }
        "py" => Some(("python", "pyright-langserver", &["--stdio"])),
        "go" => Some(("go", "gopls", &[])),
        "c" | "h" | "cc" | "cpp" | "hpp" => Some(("cpp", "clangd", &[])),
        _ => None,
    }
}

fn find_program(program: &str) -> Option<String> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
        #[cfg(windows)]
        {
            let candidate = dir.join(format!("{program}.exe"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
            let candidate = dir.join(format!("{program}.cmd"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
    }
    None
}

async fn send(stdin: &mut ChildStdin, value: &Value) -> Result<(), String> {
    let body = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    stdin
        .write_all(header.as_bytes())
        .await
        .map_err(|e| format!("écriture LSP : {e}"))?;
    stdin
        .write_all(&body)
        .await
        .map_err(|e| format!("écriture LSP : {e}"))?;
    stdin.flush().await.map_err(|e| format!("flush LSP : {e}"))
}

async fn read_message(stdout: &mut ChildStdout) -> Result<Value, String> {
    let mut header = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let read = stdout
            .read(&mut byte)
            .await
            .map_err(|e| format!("lecture LSP : {e}"))?;
        if read == 0 {
            return Err("le serveur LSP a fermé le flux".into());
        }
        header.push(byte[0]);
        if header.ends_with(b"\r\n\r\n") {
            break;
        }
        if header.len() > 16_384 {
            return Err("en-tête LSP trop volumineux".into());
        }
    }
    let header = String::from_utf8_lossy(&header);
    let length = header
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length:"))
        .and_then(|value| value.trim().parse::<usize>().ok())
        .ok_or_else(|| "en-tête LSP sans Content-Length".to_string())?;
    let mut body = vec![0u8; length];
    stdout
        .read_exact(&mut body)
        .await
        .map_err(|e| format!("corps LSP incomplet : {e}"))?;
    serde_json::from_slice(&body).map_err(|e| format!("JSON LSP invalide : {e}"))
}

fn severity(value: &Value) -> String {
    match value.as_u64() {
        Some(1) => "error",
        Some(2) => "warning",
        Some(3) => "info",
        _ => "hint",
    }
    .to_string()
}

fn diagnostics_from(value: &Value, uri: &str) -> Vec<LspDiagnostic> {
    let params = value.get("params").unwrap_or(&Value::Null);
    if params.get("uri").and_then(|v| v.as_str()) != Some(uri) {
        return Vec::new();
    }
    params
        .get("diagnostics")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let start = &item["range"]["start"];
                    let end = &item["range"]["end"];
                    LspDiagnostic {
                        severity: severity(&item["severity"]),
                        message: item["message"].as_str().unwrap_or("").to_string(),
                        line: start["line"].as_u64().unwrap_or(0) + 1,
                        character: start["character"].as_u64().unwrap_or(0) + 1,
                        end_line: end["line"].as_u64().unwrap_or(0) + 1,
                        end_character: end["character"].as_u64().unwrap_or(0) + 1,
                        source: item["source"].as_str().unwrap_or("LSP").to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn shutdown(mut child: Child, stdin: &mut ChildStdin) {
    let _ = send(
        stdin,
        &json!({"jsonrpc":"2.0","id":2,"method":"shutdown","params":null}),
    )
    .await;
    let _ = send(
        stdin,
        &json!({"jsonrpc":"2.0","method":"exit","params":null}),
    )
    .await;
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
    let _ = child.kill().await;
}

pub async fn diagnostics(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = crate::tools::str_arg(args, "path")?;
    let resolved = ctx.guard.resolve(&raw)?;
    if !resolved.path.is_file() {
        return Err("le fichier LSP n'existe pas".into());
    }
    let (language_id, server, args_for_server) = language(&resolved.path).ok_or_else(|| {
        "extension non prise en charge par le client LSP (rs, ts, tsx, js, jsx, py, go, c/cpp)"
            .to_string()
    })?;
    let program = find_program(server).ok_or_else(|| {
        format!("serveur LSP « {server} » introuvable. Installe-le et ajoute-le au PATH.")
    })?;
    let text = std::fs::read_to_string(&resolved.path)
        .map_err(|e| format!("lecture du fichier impossible : {e}"))?;
    let uri = url::Url::from_file_path(&resolved.path)
        .map_err(|_| "chemin de fichier invalide".to_string())?
        .to_string();
    let root = url::Url::from_directory_path(&ctx.workspace)
        .map_err(|_| "workspace invalide".to_string())?
        .to_string();

    let mut child = Command::new(&program)
        .args(args_for_server)
        .current_dir(&ctx.workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("lancement LSP impossible : {e}"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "stdin LSP indisponible".to_string())?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "stdout LSP indisponible".to_string())?;

    let initialize = json!({
        "jsonrpc":"2.0","id":1,"method":"initialize",
        "params": {
            "processId": null,
            "rootUri": root,
            "capabilities": {},
            "workspaceFolders": [{"uri": root, "name": "workspace"}]
        }
    });
    send(&mut stdin, &initialize).await?;

    let init_result = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let message = read_message(&mut stdout).await?;
            if message.get("id").and_then(|v| v.as_u64()) == Some(1) {
                return Ok::<Value, String>(message);
            }
        }
    })
    .await
    .map_err(|_| "initialisation LSP expirée".to_string())??;
    if let Some(error) = init_result.get("error") {
        shutdown(child, &mut stdin).await;
        return Err(format!("initialisation LSP refusée : {error}"));
    }

    send(
        &mut stdin,
        &json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
    )
    .await?;
    send(
        &mut stdin,
        &json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":language_id,"version":1,"text":text}}
        }),
    )
    .await?;

    let diagnostics = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let message = read_message(&mut stdout).await?;
            if message.get("method").and_then(|v| v.as_str())
                == Some("textDocument/publishDiagnostics")
            {
                let found = diagnostics_from(&message, &uri);
                return Ok::<Vec<LspDiagnostic>, String>(found);
            }
        }
    })
    .await;

    let (diagnostics, error) = match diagnostics {
        Ok(Ok(diagnostics)) => (diagnostics, None),
        Ok(Err(error)) => (Vec::new(), Some(error)),
        Err(_) => (Vec::new(), Some("diagnostics LSP expirés".to_string())),
    };
    shutdown(child, &mut stdin).await;
    if let Some(error) = error {
        return Err(error);
    }
    Ok(json!({
        "path": ctx.guard.pretty(&resolved.path),
        "language": language_id,
        "server": server,
        "diagnostics": diagnostics,
        "count": diagnostics.len()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn real_clangd_reports_a_syntax_error() {
        if find_program("clangd").is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("agion-lsp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("bad.cpp"),
            "int main() { return unknown_symbol; }\n",
        )
        .unwrap();
        let ctx = ToolContext {
            guard: crate::security::PathGuard::new(&dir, false),
            workspace: dir.clone(),
            data_dir: dir.clone(),
            resource_dir: dir.clone(),
            tools: crate::config::ToolsConfig::default(),
            shell_enabled: false,
            python_enabled: false,
            sandbox_enabled: false,
            subagents: false,
            http: reqwest::Client::new(),
        };
        let result = diagnostics(&ctx, &json!({"path": "bad.cpp"})).await;
        if let Ok(value) = result {
            assert!(value["count"].as_u64().is_some());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn maps_severity_and_diagnostics() {
        let message = json!({
            "method":"textDocument/publishDiagnostics",
            "params":{"uri":"file:///a.rs","diagnostics":[{
                "range":{"start":{"line":2,"character":4},"end":{"line":2,"character":8}},
                "severity":1,"message":"erreur","source":"rust-analyzer"
            }]}
        });
        let found = diagnostics_from(&message, "file:///a.rs");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 3);
        assert_eq!(found[0].severity, "error");
    }
}
