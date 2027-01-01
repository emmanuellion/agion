use super::*;

#[test]
fn a_model_is_unloaded_only_when_running_idle_and_asked_to() {
    let minutes = |n: u64| Duration::from_secs(n * 60);
    assert!(should_unload(15, minutes(15), "running", false));
    assert!(should_unload(15, minutes(40), "running", false));
    // Never, by default.
    assert!(!should_unload(0, minutes(600), "running", false));
    assert!(!should_unload(15, minutes(14), "running", false));
    // A run in progress keeps the model, whatever the clock says.
    assert!(!should_unload(15, minutes(40), "running", true));
    assert!(!should_unload(15, minutes(40), "starting", false));
    assert!(!should_unload(15, minutes(40), "stopped", false));
}

#[test]
fn unloading_is_remembered_until_the_next_stop_or_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let mut server = ServerManager::new(AppPaths {
        data_dir: path.clone(),
        resource_dir: path.clone(),
        sessions_dir: path.clone(),
        logs_dir: path.clone(),
        models_dir: path.clone(),
        settings_file: path.join("settings.json"),
        audit_log: path.join("audit.jsonl"),
    });
    assert!(!server.status().unloaded);
    server.unload();
    let status = server.status();
    assert_eq!((status.state.as_str(), status.unloaded), ("stopped", true));
    // Stopped by hand: the next message must not start it behind the user's back.
    server.stop();
    assert!(!server.status().unloaded);
}

#[test]
fn builds_expected_arguments() {
    let cfg = ServerConfig {
        ctx: 8192,
        parallel: 2,
        gpu_layers: 0,
        threads: 4,
        flash_attn: true,
        no_repack: true,
        kv_cache_type: "q8_0".into(),
        ..ServerConfig::default()
    };
    let args = build_args(
        &cfg,
        Path::new("/tmp/model.gguf"),
        18080,
        "agion-test",
        "secret-test",
    );
    assert_eq!(args[0], "-m");
    assert_eq!(args[1], "/tmp/model.gguf");
    assert!(args.contains(&"-fa".to_string()));
    assert!(args.contains(&"-nr".to_string()));
    assert!(args.contains(&"q8_0".to_string()));
    assert!(args.contains(&"4".to_string()));
    assert!(args.contains(&"agion-test".to_string()));
    assert!(args.contains(&"secret-test".to_string()));
}

#[test]
fn finds_a_free_port() {
    let port = choose_port(18080);
    assert!(port >= 18080);
}

#[tokio::test]
async fn a_dead_server_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = ServerManager::new(AppPaths::from_data_dir(dir.path().to_path_buf()));
    let (program, args) = if cfg!(windows) {
        ("cmd", ["/C", "exit 3"])
    } else {
        ("sh", ["-c", "exit 3"])
    };
    let mut child = Command::new(program).args(args).spawn().unwrap();
    child.wait().await.unwrap();
    server.child = Some(child);
    server.status.state = "running".into();

    let status = server.status();
    assert_eq!(status.state, "error");
    assert!(status
        .error
        .unwrap()
        .starts_with("llama-server s'est arrêté"));
}
