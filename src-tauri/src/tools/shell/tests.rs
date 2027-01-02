use super::*;

fn ctx() -> (std::path::PathBuf, ToolContext) {
    let dir = std::env::temp_dir().join(format!("agion-shell-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let c = ToolContext {
        shell_enabled: true,
        ..crate::tools::test_context(&dir)
    };
    (dir, c)
}

#[cfg(windows)]
#[test]
fn a_batch_keeps_the_percents_of_a_command_line() {
    let path = std::env::var_os("PATH")
        .map(|_| "%PATH% %path:~0,3%")
        .unwrap();
    for (written, expected) in [
        ("git log --format=\"%H %s\"", "git log --format=\"%%H %%s\""),
        (path, path),
        ("for %i in (*) do echo %i", "for %%i in (*) do echo %%i"),
        ("for %%i in (*) do echo %%i", "for %%i in (*) do echo %%i"),
        ("set NOM=a\necho %NOM% 100%", "set NOM=a\necho %NOM% 100%%"),
    ] {
        assert_eq!(batch_percents(written), expected);
    }
}

#[tokio::test]
async fn background_command_keeps_running_until_stopped() {
    let (_dir, c) = ctx();
    let long = if !speaks_bash(false) {
        r"%SystemRoot%\System32\PING.EXE -n 30 127.0.0.1"
    } else {
        "echo debut; sleep 30"
    };
    let started = run(
        &c,
        &json!({"command": long, "background": true, "wait_secs": 1}),
    )
    .await
    .unwrap();
    assert_eq!(started["running"], true, "{started}");
    let id = started["job_id"].as_u64().unwrap();
    let listed = status(&c, &json!({})).await.unwrap();
    assert!(listed["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|j| j["job_id"] == id));
    let stopped = status(&c, &json!({"job_id": id, "action": "stop"}))
        .await
        .unwrap();
    assert_eq!(stopped["stopped"], true);
    assert!(status(&c, &json!({"job_id": id})).await.is_err());
}

#[tokio::test]
async fn fetch_reaches_only_the_ports_of_background_commands() {
    let (_dir, c) = ctx();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0u8; 1024];
            let _ = socket.read(&mut buffer).await;
            let body = "<html><title>dev</title><body>Bonjour du serveur</body></html>";
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    let url = format!("http://localhost:{port}/");
    let refused = crate::tools::web::fetch(&c, &json!({"url": url}))
        .await
        .unwrap_err();
    assert!(refused.contains("adresse locale refusée"), "{refused}");

    // The output announces the address, as a dev server does; the command
    // text does not (^ and %s), so the port can only come from the output.
    let command = if !speaks_bash(false) {
        format!(
            r"echo Serveur pret sur http://127.0.0.1:^{port} && %SystemRoot%\System32\PING.EXE -n 30 127.0.0.1 >NUL"
        )
    } else {
        format!("printf 'Serveur pret sur http://127.0.0.1:%s\\n' {port} && sleep 30")
    };
    assert_eq!(jobs::announced_ports(&command).next(), None, "{command}");
    let started = run(
        &c,
        &json!({"command": command, "background": true, "wait_secs": 1}),
    )
    .await
    .unwrap();
    let id = started["job_id"].as_u64().unwrap();
    let page = crate::tools::web::fetch(&c, &json!({"url": url})).await;
    let other = crate::tools::web::fetch(&c, &json!({"url": "http://127.0.0.1:1/"})).await;
    status(&c, &json!({"job_id": id, "action": "stop"}))
        .await
        .unwrap();
    let page = page.unwrap();
    assert!(
        page["content"]
            .as_str()
            .unwrap()
            .contains("Bonjour du serveur"),
        "{page}"
    );
    assert!(other.unwrap_err().contains("adresse locale refusée"));
    // Once stopped, the port is closed again.
    assert!(crate::tools::web::fetch(&c, &json!({"url": url}))
        .await
        .is_err());
}

/// Writes the marker after 3 seconds, from a process below the shell.
fn late_marker() -> &'static str {
    if speaks_bash(false) {
        "(sleep 3; touch marker) & wait"
    } else {
        r#"cmd /C "%SystemRoot%\System32\PING.EXE -n 4 127.0.0.1 >NUL & echo x > marker""#
    }
}

#[tokio::test]
async fn stop_kills_what_outlives_the_shell() {
    let (dir, c) = ctx();
    let command = if !speaks_bash(false) {
        format!("start /b {}", late_marker())
    } else {
        "(sleep 3; touch marker) &".into()
    };
    let started = run(
        &c,
        &json!({"command": command, "background": true, "wait_secs": 1}),
    )
    .await
    .unwrap();
    assert_eq!(started["running"], false, "{started}");
    let id = started["job_id"].as_u64().unwrap();
    status(&c, &json!({"job_id": id, "action": "stop"}))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(
        !dir.join("marker").exists(),
        "un processus a survécu à stop"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ports_are_read_from_server_banners() {
    let found = |text: &str| {
        let mut ports: Vec<u16> = jobs::announced_ports(text).collect();
        ports.dedup();
        ports
    };
    assert_eq!(found("  ➜  Local:   http://localhost:5173/"), vec![5173]);
    assert_eq!(
        found("Serving HTTP on :: port 8000 (http://[::]:8000/)"),
        vec![8000]
    );
    assert_eq!(found("python -m http.server 8080"), vec![8080]);
    assert_eq!(found("npm run dev -- --port 3001"), vec![3001]);
    assert!(found("Transport layer ready").is_empty());
    assert!(found("Port 5173 is in use, trying another one...").is_empty());
    assert!(found("connecting to db port 5432").is_empty());
}

#[tokio::test]
async fn background_command_reports_its_exit() {
    let (_dir, c) = ctx();
    let started = run(
        &c,
        &json!({"command": "echo fini", "background": true, "wait_secs": 2}),
    )
    .await
    .unwrap();
    assert_eq!(started["running"], false);
    assert_eq!(started["exit_code"], 0);
    assert!(started["output"].as_str().unwrap().contains("fini"));
}

/// Quotes, `;`, pipes and accents reach bash as written, on Windows too.
#[tokio::test]
async fn bash_gets_the_command_as_written() {
    if !speaks_bash(false) {
        return;
    }
    let (dir, c) = ctx();
    let command =
        "for i in 1 2; do echo \"é $i\"; done | tail -1; printf '%s\\n' 'a \"b\" c'\nfalse";
    let out = run(&c, &json!({"command": command})).await.unwrap();
    assert_eq!(
        out["stdout"].as_str().unwrap().replace('\r', ""),
        "é 2\na \"b\" c\n",
        "{out}"
    );
    assert_eq!(out["exit_code"], 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn the_end_of_a_background_command_is_told_once() {
    let (dir, mut c) = ctx();
    c.session = uuid::Uuid::new_v4().to_string();
    let started = run(
        &c,
        &json!({"command": "echo fini", "background": true, "notify": true, "wait_secs": 0}),
    )
    .await
    .unwrap();
    // Read while it ran, its end is still to tell; read after, it is known.
    let known = started["running"] == false;
    let until = Instant::now() + Duration::from_secs(10);
    while jobs::is_running(started["job_id"].as_u64().unwrap() as u32) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(jobs::awaited(&c.session), !known);
    assert!(jobs::take_ended("une autre").is_empty());
    let told = jobs::take_ended(&c.session);
    assert_eq!(told.len(), usize::from(!known), "{told:?}");
    assert!(
        told.iter().all(|text| text.contains("terminée, code 0")),
        "{told:?}"
    );
    assert!(jobs::take_ended(&c.session).is_empty() && !jobs::awaited(&c.session));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn runs_echo() {
    let (dir, c) = ctx();
    let out = run(&c, &json!({"command": "echo bonjour"})).await.unwrap();
    assert_eq!(out["stdout"].as_str().unwrap().trim(), "bonjour");
    assert_eq!(out["exit_code"], 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn runs_in_the_workspace() {
    let (dir, c) = ctx();
    let pwd = match cfg!(windows) {
        true if speaks_bash(false) => "cmd //C cd",
        true => "cd",
        false => "pwd -P",
    };
    let out = run(&c, &json!({"command": pwd})).await.unwrap();
    let expected = crate::security::canonicalize(&dir).unwrap();
    assert_eq!(
        out["stdout"].as_str().unwrap().trim(),
        expected.to_string_lossy()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn timeout_kills_what_the_command_started() {
    let (dir, c) = ctx();
    let error = run(&c, &json!({"command": late_marker(), "timeout_secs": 1}))
        .await
        .unwrap_err();
    assert!(error.contains("interrompue"), "{error}");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(
        !dir.join("marker").exists(),
        "un processus a survécu au délai"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn stopping_the_run_kills_what_the_command_started() {
    let (dir, c) = ctx();
    // The run is dropped, as the Stop button does.
    let args = json!({"command": late_marker()});
    assert!(tokio::time::timeout(Duration::from_secs(1), run(&c, &args))
        .await
        .is_err());
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(
        !dir.join("marker").exists(),
        "un processus a survécu à l'arrêt"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Git Bash takes the Windows programs it runs out of the group that ends them, when it may.
#[cfg(windows)]
#[tokio::test]
async fn stopping_the_run_kills_what_git_bash_started() {
    if !std::path::Path::new(r"C:\Program Files\Git\bin\bash.exe").exists() {
        return;
    }
    let (dir, c) = ctx();
    let script = "echo x > started\ncmd //C '%SystemRoot%\\System32\\PING.EXE -n 5 127.0.0.1 >NUL & echo x > marker'\n";
    std::fs::write(dir.join("late.sh"), script).unwrap();
    let args = json!({"command": "bash late.sh"});
    let ended = tokio::time::timeout(Duration::from_secs(3), run(&c, &args)).await;
    assert!(ended.is_err(), "{ended:?}");
    assert!(
        dir.join("started").exists(),
        "bash n'a pas eu le temps de démarrer"
    );
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(
        !dir.join("marker").exists(),
        "un processus de bash a survécu à l'arrêt"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Longer than a step may last, it is started in the background, not refused.
#[tokio::test]
async fn a_very_long_timeout_goes_to_the_background() {
    let (dir, c) = ctx();
    let started = run(
        &c,
        &json!({"command": "echo fini", "timeout_secs": 900, "wait_secs": 0}),
    )
    .await
    .unwrap();
    assert!(started["job_id"].is_u64(), "{started}");
    // Windows refuses while the command still runs there.
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_timeout_keeps_what_the_command_wrote() {
    let (dir, c) = ctx();
    let command = if !speaks_bash(false) {
        r"echo avance& %SystemRoot%\System32\PING.EXE -n 6 127.0.0.1 >NUL"
    } else {
        "echo avance; sleep 5"
    };
    let error = run(&c, &json!({"command": command, "timeout_secs": 1}))
        .await
        .unwrap_err();
    assert!(
        error.contains("interrompue après 1s")
            && error.contains("avance")
            && error.contains("background: true"),
        "{error}"
    );
    assert!(timed_out("commande interrompue", 1, b"", b"\n").contains("sans avoir rien écrit"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_long_output_keeps_its_last_lines() {
    let long = format!("{}ERREUR FINALE", "ligne\n".repeat(10_000));
    let (stdout, _, cut) = decoded(long.as_bytes(), b"");
    assert!(cut && stdout.starts_with("ligne") && stdout.ends_with("ERREUR FINALE"));
}

#[tokio::test]
async fn captures_failure() {
    let (dir, c) = ctx();
    let out = run(&c, &json!({"command": "exit 3"})).await.unwrap();
    assert_eq!(out["exit_code"], 3);
    assert_eq!(out["success"], false);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn refuses_what_cannot_run_and_cuts_long_output() {
    let (dir, mut c) = ctx();
    assert_eq!(
        run(&c, &json!({"command": "  "})).await.unwrap_err(),
        "commande vide"
    );
    let error = run(&c, &json!({"command": "echo x", "cwd": "absent"}))
        .await
        .unwrap_err();
    assert_eq!(error, "le dossier d'exécution n'existe pas");
    let long = if !speaks_bash(false) {
        "for /L %i in (1,1,3000) do @echo 0123456789"
    } else {
        "seq 1 6000"
    };
    let out = run(&c, &json!({"command": long})).await.unwrap();
    assert_eq!(
        (out["truncated"].as_bool(), out["success"].as_bool()),
        (Some(true), Some(true))
    );
    assert!(out["stdout"].as_str().unwrap().chars().count() < 20_100);
    assert_eq!(out["command"], long);
    assert_eq!(
        out["cwd"],
        c.guard.pretty(&c.guard.resolve(".").unwrap().path)
    );
    assert!(
        out["duration_ms"].is_u64() && out.get("sandbox").is_none(),
        "{out}"
    );
    let short = run(&c, &json!({"command": "echo x"})).await.unwrap();
    assert_eq!(short["truncated"], false);
    c.shell_enabled = false;
    let error = run(&c, &json!({"command": "echo x"})).await.unwrap_err();
    assert_eq!(
        error,
        "l'exécution de commandes est désactivée dans les réglages"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
