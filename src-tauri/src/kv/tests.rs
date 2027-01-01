use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn slot(dir: &Path, port: u16) -> Slot {
    Slot {
        http: reqwest::Client::new(),
        port,
        key: None,
        dir: dir.to_path_buf(),
        stamp: "abc".into(),
    }
}

/// A server that writes the file it is asked for, then says it holds `tokens`.
async fn fake_server(dir: PathBuf, tokens: u64) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut asked = Vec::new();
            let mut buffer = [0; 4096];
            while !asked.ends_with(b"}") {
                let read = stream.read(&mut buffer).await.unwrap();
                asked.extend_from_slice(&buffer[..read]);
            }
            let asked = String::from_utf8(asked).unwrap();
            let body: Value =
                serde_json::from_str(asked.split_once("\r\n\r\n").unwrap().1).unwrap();
            std::fs::write(dir.join(body["filename"].as_str().unwrap()), "state").unwrap();
            let answer = json!({ "n_saved": tokens }).to_string();
            let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close";
            let whole = format!("{head}\r\ncontent-length: {}\r\n\r\n{answer}", answer.len());
            stream.write_all(whole.as_bytes()).await.unwrap();
        }
    });
    port
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn it_is_off_by_default_and_needs_one_slot_without_images() {
    let mut cfg = ServerConfig::default();
    assert!(!wanted(&cfg));
    cfg.disk_cache = true;
    assert!(wanted(&cfg));
    cfg.parallel = 2;
    assert!(!wanted(&cfg));
    cfg.parallel = 1;
    cfg.mmproj = "/m/mmproj.gguf".into();
    assert!(!wanted(&cfg));
}

#[test]
fn another_model_or_other_options_have_another_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("a.gguf");
    std::fs::write(&model, "one").unwrap();
    let cfg = ServerConfig::default();
    let first = stamp(&cfg, &model, &model);
    assert_eq!(first, stamp(&cfg, &model, &model));
    let mut other = cfg.clone();
    other.kv_cache_type = "q8_0".into();
    assert_ne!(first, stamp(&other, &model, &model));
    std::fs::write(&model, "another").unwrap();
    assert_ne!(first, stamp(&cfg, &model, &model));
}

#[tokio::test]
async fn a_state_replaces_the_older_ones_of_its_conversation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("s1.old.kv"), "x").unwrap();
    std::fs::write(dir.path().join("s2.old.kv"), "x").unwrap();
    let port = fake_server(dir.path().to_path_buf(), 42).await;
    slot(dir.path(), port).save("s1", 42).await.unwrap();
    assert_eq!(files(dir.path()), ["s1.abc.kv", "s2.old.kv"]);
}

#[tokio::test]
async fn the_state_of_another_request_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("s1.abc.kv"), "good").unwrap();
    let port = fake_server(dir.path().to_path_buf(), 7).await;
    assert!(slot(dir.path(), port).save("s1", 42).await.is_err());
    // The older one still holds the start of the conversation.
    assert_eq!(files(dir.path()), ["s1.abc.kv"]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("s1.abc.kv")).unwrap(),
        "good"
    );
    // Never a path.
    assert!(slot(dir.path(), port).save("../s1", 7).await.is_err());
}

#[tokio::test]
async fn nothing_is_restored_from_a_missing_file_or_server() {
    let dir = tempfile::tempdir().unwrap();
    let slot = slot(dir.path(), 9);
    assert!(!slot.restore("s1").await);
    std::fs::write(dir.path().join("s1.abc.kv"), "x").unwrap();
    assert!(!slot.restore("s1").await);
}

#[test]
fn the_oldest_go_first_and_a_conversation_takes_its_files_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let day = Duration::from_secs(24 * 3600);
    for (name, age) in [("a.1.kv", 3), ("b.1.kv", 1), ("c.1.kv", 2)] {
        let path = dir.path().join(name);
        std::fs::write(&path, [0; 10]).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - day * age)
            .unwrap();
    }
    trim(dir.path(), 20);
    assert_eq!(files(dir.path()), ["b.1.kv", "c.1.kv"]);
    forget_in(dir.path(), "b", None);
    assert_eq!(files(dir.path()), ["c.1.kv"]);
    assert!(free(dir.path()).is_some_and(|free| free > 0));
}

/// Two real servers in a row: `AGION_TEST_MODEL=/x.gguf cargo test --lib kv:: -- --ignored --nocapture`,
/// with `AGION_TEST_ARGS` for their options.
#[tokio::test]
#[ignore = "needs llama-server and a model"]
async fn a_restarted_server_goes_on_from_the_disk() {
    let model = std::env::var("AGION_TEST_MODEL").unwrap();
    let options = std::env::var("AGION_TEST_ARGS").unwrap_or_default();
    let binary = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(format!("llama-server-{}", env!("AGION_TARGET")));
    let dir = tempfile::tempdir().unwrap();
    let start = || async {
        let port = crate::server::choose_port(18950);
        let child = tokio::process::Command::new(&binary)
            .args(["-m", &model, "-c", "16384", "-np", "1", "-fa", "1"])
            .args(options.split_whitespace())
            .args(["--port", &port.to_string(), "--slot-save-path"])
            .arg(dir.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let client = ChatClient::new(port, reqwest::Client::new());
        while !client.health().await {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        (child, client, slot(dir.path(), port))
    };
    let params = crate::llm::ChatParams {
        temperature: 0.0,
        top_p: 1.0,
        max_tokens: 12,
        reasoning_effort: "low".into(),
        grammar: None,
    };
    let tools = [json!({"type": "function", "function": {
        "name": "read_file", "description": "Lit un fichier",
        "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}}})];
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let long: String = (0..150)
        .map(|n| format!("Ligne {n} : le bac {} contient {} pièces.\n", n * 7, n * 13))
        .collect();
    let mut messages = vec![
        json!({"role": "system", "content": "Tu réponds en un mot."}),
        json!({"role": "user", "content": format!("{long}\nRéponds ok.")}),
    ];

    let (mut child, client, first) = start().await;
    let turn = client
        .stream_chat(&messages, &tools, &params, &cancel, &mut |_, _| {})
        .await
        .unwrap();
    println!("à froid : {:?}", turn.timings);
    client.keep_request(&messages, &tools, &params);
    let reply = json!({"role": "assistant", "content": turn.content.unwrap_or_default()});
    messages.push(reply.clone());
    let mut request = client.last_request().unwrap();
    request["messages"].as_array_mut().unwrap().push(reply);
    let settled = first.settle(request).await.unwrap();
    first.save("s1", settled).await.unwrap();
    child.kill().await.unwrap();

    let (_child, client, second) = start().await;
    assert!(second.restore("s1").await);
    messages.push(json!({"role": "user", "content": "Encore une fois."}));
    let turn = client
        .stream_chat(&messages, &tools, &params, &cancel, &mut |_, _| {})
        .await
        .unwrap();
    let timings = turn.timings.unwrap();
    println!("depuis le disque : {timings:?}");
    assert_eq!(timings.cache_n, settled);
    assert!(timings.prompt_n < 60);
}
