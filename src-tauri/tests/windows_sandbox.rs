//! Real AppContainer runs of the shell and run_python tools.
#![cfg(windows)]

use agion_lib::config::ToolsConfig;
use agion_lib::security::PathGuard;
use agion_lib::tools::{python, shell, ToolContext};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn ctx(workspace: &Path, data_dir: &Path, resource_dir: PathBuf) -> ToolContext {
    ToolContext {
        guard: PathGuard::new(workspace, false),
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        resource_dir,
        tools: ToolsConfig::default(),
        shell_enabled: true,
        python_enabled: true,
        computer_enabled: false,
        hooks: Vec::new(),
        sandbox_enabled: true,
        subagents: false,
        vision: false,
        output_cap: 16_000,
        skills: Vec::new(),
        user: true,
        session: String::new(),
        mcp: Default::default(),
        ledger: Default::default(),
    }
}

async fn sh(c: &ToolContext, command: &str) -> Value {
    shell::run(c, &json!({ "command": command }))
        .await
        .expect("shell sandbox")
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_in_the_sandbox() {
    let workspace = tempfile::Builder::new()
        .prefix("agion ws é")
        .tempdir()
        .unwrap();
    let data = tempfile::tempdir().unwrap();
    let resources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
    let c = ctx(workspace.path(), data.path(), resources.clone());

    let out = sh(&c, "echo sandbox-ok & echo \"quoted arg\"").await;
    assert_eq!(out["exit_code"], 0, "{out}");
    assert!(
        out["stdout"].as_str().unwrap().contains("sandbox-ok"),
        "{out}"
    );
    assert!(
        out["stdout"].as_str().unwrap().contains("\"quoted arg\""),
        "{out}"
    );
    assert!(out["sandbox"].is_string(), "{out}");
    println!("shell echo: ok ({})", out["sandbox"]);

    // `%` as on a command line, and Agion's own Python when there is no other.
    let out = sh(&c, "for %i in (un) do @echo 100% %i").await;
    assert_eq!(out["stdout"].as_str().unwrap().trim(), "100% un", "{out}");
    if resources.join("python/AGION_PYTHON_READY").exists() {
        std::fs::write(
            workspace.path().join("module_du_projet.py"),
            "print('importé')",
        )
        .unwrap();
        let out = sh(&c, "python -c \"import module_du_projet\"").await;
        assert!(out["stdout"].as_str().unwrap().contains("importé"), "{out}");
        let out = python::run(&c, &json!({ "code": "import module_du_projet" }))
            .await
            .unwrap();
        assert!(out["stdout"].as_str().unwrap().contains("importé"), "{out}");
        println!("project modules: ok");
    }

    // The command runs from a batch file: %% there, and no network for ping.
    let slow = "echo avance& for /L %%i in (1,0,2) do @rem";
    let error = shell::run(&c, &json!({ "command": slow, "timeout_secs": 1 }))
        .await
        .unwrap_err();
    assert!(
        error.contains("interrompue après 1s") && error.contains("avance"),
        "{error}"
    );
    println!("shell timeout: ok");

    let out = sh(&c, "cd").await;
    let expected = agion_lib::security::canonicalize(workspace.path()).unwrap();
    assert_eq!(
        out["stdout"].as_str().unwrap().trim(),
        expected.to_string_lossy(),
        "{out}"
    );
    println!("shell cwd: ok");

    let out = sh(&c, "exit /b 3").await;
    assert_eq!(out["exit_code"], 3, "{out}");
    println!("shell exit code: ok");

    // Workspace is writable; the user profile and the rest of data_dir are not.
    let out = sh(&c, "echo x> inside.txt").await;
    assert!(
        out["success"] == true && workspace.path().join("inside.txt").exists(),
        "{out}"
    );
    let outside = dirs::home_dir()
        .unwrap()
        .join(format!("agion-sandbox-escape-{}.txt", std::process::id()));
    let config = data.path().join("config.json");
    std::fs::write(&config, "{}").unwrap();
    let out = sh(
        &c,
        &format!(
            "echo x> \"{}\" & echo x> \"{}\"",
            outside.display(),
            config.display()
        ),
    )
    .await;
    let escaped = outside.exists();
    let _ = std::fs::remove_file(&outside);
    assert!(!escaped, "write in the user profile was allowed: {out}");
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        "{}",
        "data_dir write was allowed: {out}"
    );
    println!("outside writes: denied");

    // What another workspace was granted stays closed here.
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("note.txt"), "PRIVE").unwrap();
    let there = ctx(other.path(), data.path(), resources.clone());
    assert!(sh(&there, "type note.txt").await["stdout"]
        .as_str()
        .unwrap()
        .contains("PRIVE"));
    let out = sh(
        &c,
        &format!(
            "type \"{0}\" & echo x> \"{0}\"",
            other.path().join("note.txt").display()
        ),
    )
    .await;
    assert!(!out.to_string().contains("PRIVE"), "{out}");
    assert_eq!(
        std::fs::read_to_string(other.path().join("note.txt")).unwrap(),
        "PRIVE"
    );
    println!("other workspace: closed");

    // Bundled Python (staged by scripts/stage-python.mjs) inside the sandbox.
    if resources.join("python/AGION_PYTHON_READY").exists() {
        let out = python::run(
            &c,
            &json!({ "code": "import docx, openpyxl, pptx, fitz, mammoth, tempfile\n\
                from docx import Document\n\
                Document().save('t.docx')\n\
                tempfile.TemporaryFile().close()\n\
                print('python-ok é')" }),
        )
        .await
        .expect("python sandbox");
        assert_eq!(out["exit_code"], 0, "{out}");
        assert_eq!(
            out["stdout"].as_str().unwrap().trim(),
            "python-ok é",
            "{out}"
        );
        assert!(workspace.path().join("t.docx").exists());
        println!("bundled python: ok ({})", out["environment"]);

        // The environment python_setup makes, once it exists.
        let venv = data.path().join("python-env");
        let made = std::process::Command::new(resources.join("python/python.exe"))
            .args(["-m", "venv", "--without-pip"])
            .arg(&venv)
            .status()
            .unwrap();
        assert!(made.success());
        let in_venv = ctx(workspace.path(), data.path(), data.path().to_path_buf());
        let out = python::run(
            &in_venv,
            &json!({ "code": "import sys; print(sys.prefix)" }),
        )
        .await
        .expect("venv sandbox");
        assert_eq!(out["environment"], "venv", "{out}");
        assert!(
            out["stdout"].as_str().unwrap().contains("python-env"),
            "{out}"
        );
        println!("python environment: ok");

        // No internetClient capability: outbound connections must fail.
        let out = python::run(
            &c,
            &json!({ "code": "import socket\n\
                try:\n    socket.create_connection(('1.1.1.1', 443), timeout=5).close(); print('net-open')\n\
                except OSError as e:\n    print('net-blocked', e)" }),
        )
        .await
        .expect("python sandbox");
        assert!(
            out["stdout"].as_str().unwrap().starts_with("net-blocked"),
            "{out}"
        );
        println!("network: blocked");

        // Can a server inside the AppContainer be reached from outside?
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(
            workspace.path().join("index.html"),
            "<h1>depuis le bac</h1>",
        )
        .unwrap();
        let mut child = agion_lib::sandbox::spawn_windows(
            &resources.join("python").join("python.exe"),
            &[
                "-m".into(),
                "http.server".into(),
                port.to_string(),
                "--bind".into(),
                "127.0.0.1".into(),
            ],
            workspace.path(),
            workspace.path(),
            data.path(),
            &[],
        )
        .expect("sandboxed server");
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        let reached = std::net::TcpStream::connect_timeout(
            &format!("127.0.0.1:{port}").parse().unwrap(),
            std::time::Duration::from_secs(3),
        );
        let alive = child.wait(std::time::Duration::ZERO).unwrap().is_none();
        child.kill();
        let mut err = String::new();
        if let Some(mut pipe) = child.stderr.take() {
            use std::io::Read;
            let _ = pipe.read_to_string(&mut err);
        }
        assert!(alive, "the sandboxed server stopped: {err}");
        // web::check_target relies on this: say so if Windows ever opens it.
        println!(
            "sandboxed server: {}",
            if reached.is_ok() {
                "REACHABLE (update check_target)"
            } else {
                "isolated from loopback"
            }
        );
    } else {
        println!("bundled python: skipped (run node scripts/stage-python.mjs)");
    }
}
