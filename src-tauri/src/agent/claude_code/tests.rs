use super::super::tests::TestHost;
use super::*;

fn talk<'a>(host: &'a TestHost, cfg: &'a Config, dir: &Path) -> Talk<'a, 'a> {
    let mut tools = ToolContext::from_config(cfg, &dir.join("data"), dir);
    tools.session = "s".into();
    Talk {
        host,
        crew: None,
        unread: Vec::new(),
        from: 0,
        answered: false,
        limited: None,
        cfg,
        who: Program::ClaudeCode,
        tools,
        turn: Turn::default(),
        started: Default::default(),
        commands: Default::default(),
        agents: Default::default(),
        steps: 0,
        context: 0,
        limits: None,
        live: Default::default(),
    }
}

/// Plays `lines` as Claude Code's output; gives the conversation and what Agion sent.
async fn play(
    host: &TestHost,
    cfg: &Config,
    dir: &Path,
    lines: &[Value],
) -> (Session, Result<Usage, AgentError>, Vec<Value>) {
    let mut session = Session::new(None);
    session.messages.push(Message::user("Fais une page"));
    let output = std::iter::once(&read("r1"))
        .chain(lines)
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let mut sent = Vec::new();
    let mut talk = talk(host, cfg, dir);
    let outcome = talk
        .hold(
            &mut session,
            "r1",
            "Fais une page",
            &mut sent,
            output.as_bytes(),
        )
        .await;
    talk.close(&mut session, outcome.is_err()).await;
    let sent = String::from_utf8(sent)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (session, outcome, sent)
}

fn settings(dir: &Path) -> Config {
    let mut cfg = Config::default();
    cfg.agent.workspace = dir.join("work").to_string_lossy().into();
    std::fs::create_dir_all(dir.join("work")).unwrap();
    cfg
}

fn call(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "assistant", "message": {"model": "claude", "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}, "parent_tool_use_id": null})
}

fn asked(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "control_request", "request_id": id, "request": {"subtype": "can_use_tool", "tool_name": name, "input": input}})
}

fn result(id: &str, text: &str, details: Value) -> Value {
    json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": text}]}, "parent_tool_use_id": null, "tool_use_result": details})
}

/// Claude Code took the message `id`.
fn read(id: &str) -> Value {
    json!({"type": "user", "uuid": id, "isReplay": true, "message": {"content": []}, "parent_tool_use_id": null})
}

fn text(text: &str) -> Value {
    json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}, "parent_tool_use_id": null})
}

/// As it does after a background task was cut: seen with version 2.1.357.
#[tokio::test]
async fn a_result_that_answers_something_else_does_not_end_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = settings(dir.path());
    let host = TestHost::new(true);
    let empty = json!({"type": "result", "subtype": "success", "is_error": false, "result": "", "origin": {"kind": "task-notification"}, "usage": {}});
    let play = |lines: Vec<Value>| {
        let (host, cfg, dir) = (&host, &cfg, dir.path());
        async move {
            let mut session = Session::new(None);
            session.messages.push(Message::user("Combien ?"));
            let output = lines
                .iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>();
            let mut talk = talk(host, cfg, dir);
            let outcome = talk
                .hold(
                    &mut session,
                    "r1",
                    "Combien ?",
                    &mut Vec::new(),
                    output.as_bytes(),
                )
                .await;
            talk.close(&mut session, outcome.is_err()).await;
            (session, outcome)
        }
    };
    let init = json!({"type": "system", "subtype": "init", "session_id": "abc"});
    let (session, outcome) = play(vec![
        init.clone(),
        empty.clone(),
        init.clone(),
        read("r1"),
        text("Deux."),
        end(),
    ])
    .await;
    outcome.unwrap();
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("Deux.")
    );
    assert_eq!(session.claude.unwrap().seen, 2);

    // Closed before it read the message: said, and the message goes again next time.
    let (session, outcome) = play(vec![init.clone(), empty.clone()]).await;
    assert!(outcome.is_err());
    assert!(request_text(&session, true, "", Path::new(""), &[]).contains("Combien ?"));
    // Read, and nothing answered: said too.
    let (_, outcome) = play(vec![init, read("r1"), empty]).await;
    assert!(outcome
        .unwrap_err()
        .to_string()
        .contains("sans rien répondre"));
}

#[tokio::test]
async fn what_the_user_writes_meanwhile_is_read_at_the_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = settings(dir.path());
    let host = TestHost::new(true);
    host.inbox
        .lock()
        .unwrap()
        .push_back(vec![Message::user("Et en bleu")]);
    let mut session = Session::new(None);
    session.messages.push(Message::user("Fais une page"));
    let (input, theirs) = tokio::io::duplex(64_000);
    let (ours, mut output) = tokio::io::duplex(64_000);
    let program = async move {
        let mut lines = BufReader::new(theirs).lines();
        let mut late = Value::Null;
        for _ in 0..3 {
            late = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        }
        assert_eq!(late["message"]["content"][0]["text"], "Et en bleu");
        // The first answer ends before it reads the second message.
        for line in [
            read("r1"),
            text("Fait."),
            end(),
            read(late["uuid"].as_str().unwrap()),
            text("En bleu."),
            end(),
        ] {
            output
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        }
    };
    let mut talk = talk(&host, &cfg, dir.path());
    let (outcome, ()) = tokio::join!(
        talk.hold(
            &mut session,
            "r1",
            "Fais une page",
            input,
            BufReader::new(ours)
        ),
        program
    );
    outcome.unwrap();
    let said: Vec<_> = session
        .messages
        .iter()
        .filter_map(|message| message.content.as_deref())
        .collect();
    assert_eq!(said, ["Fais une page", "Fait.", "Et en bleu", "En bleu."]);
}

#[tokio::test]
async fn its_sub_agents_run_only_on_the_models_the_user_allows() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    let profile = |id: &str, url: &str, model: &str| crate::config::ApiProfile {
        id: id.into(),
        name: id.into(),
        base_url: url.into(),
        model: model.into(),
        context_window: 200_000,
        ..Default::default()
    };
    cfg.model.provider = crate::config::ModelProvider::Api;
    cfg.model.active_profile = "claude".into();
    // Nothing answers there: a mission that starts fails at once.
    cfg.model.profiles = vec![
        profile("claude", "claude-code:", "opus"),
        profile("p", "http://127.0.0.1:9/v1", "petit"),
    ];
    cfg.model.profiles[1].base_url = "http://service.invalid/v1".into();
    let host = TestHost::new(true);
    let client = ChatClient::from_url(String::new(), reqwest::Client::new());
    let crew = Crew::new(&host, &client, &cfg, "s", dir.path(), dir.path())
        .await
        .unwrap();
    let args = run_args(&cfg, None, Some(&crew)).join(" ");
    assert!(args.contains("--autocompact=300000"), "{args}");
    assert!(
        args.contains("Agent,Task,Workflow") && args.contains("ces modèles : petit."),
        "{args}"
    );
    let schema = tool_server(
        Some(&crew),
        false,
        &[],
        &json!({"id": 1, "method": "tools/list"}),
    )["result"]["tools"][0]["inputSchema"]
        .clone();
    assert_eq!(schema["properties"]["model"]["enum"], json!(["petit"]));
    for asked in [json!({"task": "x"}), json!({"task": "x", "model": "opus"})] {
        let answer = crew
            .mission("s", &json!({"id": 2, "params": {"arguments": asked}}))
            .await;
        assert_eq!(answer["result"]["isError"], true);
    }
    assert!(host.events.lock().unwrap().is_empty(), "no mission started");

    drop(crew);
    cfg.agent.subagents_enabled = false;
    assert!(Crew::new(&host, &client, &cfg, "s", dir.path(), dir.path())
        .await
        .is_none());
}

/// The service answers only once it has the requests of both.
#[tokio::test]
async fn missions_that_write_do_not_wait_for_each_other() {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut waiting = Vec::new();
        while waiting.len() < 2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = [0u8; 4];
            socket.read_exact(&mut head).await.unwrap();
            // The list of models is asked first: no answer, the one of the settings stands.
            if &head == b"POST" {
                waiting.push(socket);
            }
        }
        for mut socket in waiting {
            tokio::spawn(async move {
                let body =
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Fait.\"}}]}\n\ndata: [DONE]\n\n";
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                socket
                    .write_all(format!("{head}{body}").as_bytes())
                    .await
                    .unwrap();
                socket.shutdown().await.unwrap();
                let _ = socket.read_to_end(&mut Vec::new()).await;
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    let profile = |id: &str, url: String, model: &str| crate::config::ApiProfile {
        id: id.into(),
        name: id.into(),
        base_url: url,
        model: model.into(),
        context_window: 200_000,
        ..Default::default()
    };
    cfg.model.provider = crate::config::ModelProvider::Api;
    cfg.model.active_profile = "claude".into();
    let service = format!("http://service.test:{}/v1", address.port());
    cfg.model.profiles = vec![
        profile("claude", "claude-code:".into(), "opus"),
        profile("p", service, "petit"),
    ];
    let host = TestHost::new(true);
    let http = reqwest::Client::builder()
        .no_proxy()
        .resolve("service.test", address)
        .build()
        .unwrap();
    let client = ChatClient::from_url(String::new(), http);
    let crew = Crew::new(&host, &client, &cfg, "s", dir.path(), dir.path())
        .await
        .unwrap();
    let ask = |id: u8| json!({"id": id, "params": {"arguments": {"task": format!("Icône {id}"), "model": "petit", "write": true}}});
    let (first, second) = (ask(1), ask(2));
    let both = async { tokio::join!(crew.mission("s", &first), crew.mission("s", &second)) };
    let (first, second) = tokio::time::timeout(Duration::from_secs(20), both)
        .await
        .expect("one waits for the other");
    for answer in [first, second] {
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }
}

/// Without any sub-agent, and with the sandbox on, which does not hold Claude Code.
#[tokio::test]
async fn a_site_it_starts_is_known_to_agion_and_outlives_the_answer() {
    use crate::tools::shell::jobs;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.shell_enabled = true;
    cfg.agent.sandbox_enabled = true;
    let args = run_args(&cfg, None, None).join(" ");
    assert!(
        args.contains("--mcp-config") && args.contains(LAUNCH_THERE),
        "{args}"
    );
    let names = |launches| {
        tool_server(
            None,
            launches,
            &[],
            &json!({"id": 1, "method": "tools/list"}),
        )["result"]["tools"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!((names(true), names(false)), (4, 2));

    // Read by cmd as by Git Bash: both run the two commands.
    let command = if cfg!(windows) {
        "echo http://localhost:48731/& ping -n 60 127.0.0.1"
    } else {
        "echo http://localhost:48731/; sleep 60"
    };
    let input = json!({"command": command, "wait_secs": 1});
    let tools = ToolContext::from_config(&cfg, &dir.path().join("data"), dir.path());
    let started = site(
        &tools,
        &json!({"id": 1, "params": {"name": LAUNCH, "arguments": input}}),
    )
    .await;
    let told = started["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(started["result"]["isError"], false, "{told}");

    let host = TestHost::new(false);
    let (session, outcome, sent) = play(
        &host,
        &cfg,
        dir.path(),
        &[
            call("1", LAUNCH_THERE, input.clone()),
            asked("r", LAUNCH_THERE, input),
            result("1", told, json!({})),
            text("Il tourne."),
            end(),
        ],
    )
    .await;
    outcome.unwrap();
    assert_eq!(sent[0]["request"]["sdkMcpServers"], json!([SERVER]));
    assert!(sent
        .iter()
        .any(|line| line["response"]["response"]["behavior"] == "allow"));
    // What the interface reads to show the page.
    let shown = session
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .unwrap();
    assert!(
        shown
            .content
            .as_deref()
            .unwrap()
            .contains("\"running\":true"),
        "{shown:?}"
    );
    assert_eq!(jobs::local_ports().get(&48731), Some(&false));
    assert!(jobs::of_session("autre").is_empty());

    let job = serde_json::from_str::<Value>(told).unwrap()["job_id"].clone();
    let stop = json!({"id": 2, "params": {"name": FOLLOW, "arguments": {"job_id": job, "action": "stop"}}});
    assert_eq!(site(&tools, &stop).await["result"]["isError"], false);
    assert!(!jobs::is_running(job.as_u64().unwrap() as u32));

    cfg.agent.plan_mode = true;
    assert!(!launches(&cfg));
}

#[tokio::test]
async fn it_asks_agion_about_the_other_conversations() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    let host = TestHost::new(false);
    let ask = json!({"type": "control_request", "request_id": "m", "request": {"subtype": "mcp_message", "server_name": SERVER,
        "message": {"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": peers::SEE, "arguments": {}}}}});
    // It ends only once answered, as Claude Code does.
    let (mut program, output) = tokio::io::duplex(4096);
    let (input, answers) = tokio::io::duplex(1 << 16);
    let mut session = Session::new(None);
    let mut talk = talk(&host, &cfg, dir.path());
    let plays = async {
        for line in [read("r1"), asked("r", SEE_THERE, json!({})), ask] {
            program
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        }
        let (mut answers, mut sent) = (
            tokio::io::BufReader::new(answers).lines(),
            Vec::<Value>::new(),
        );
        while sent
            .last()
            .is_none_or(|line| line["response"]["response"]["mcp_response"].is_null())
        {
            sent.push(serde_json::from_str(&answers.next_line().await.unwrap().unwrap()).unwrap());
        }
        program
            .write_all(format!("{}\n", end()).as_bytes())
            .await
            .unwrap();
        sent
    };
    let held = talk.hold(
        &mut session,
        "r1",
        "Qui travaille ?",
        input,
        tokio::io::BufReader::new(output),
    );
    let (outcome, sent) =
        tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(held, plays) })
            .await
            .expect("no answer");
    outcome.unwrap();
    // Without a question to the user: it only reads.
    assert!(
        sent.iter()
            .any(|line| line["response"]["response"]["behavior"] == "allow"),
        "{sent:?}"
    );
    // This host has none, and says so itself: the call did not go to the sites.
    let answer = sent
        .iter()
        .map(|line| &line["response"]["response"]["mcp_response"])
        .find(|answer| answer["id"] == 7)
        .unwrap();
    assert!(
        answer["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("autres conversations"),
        "{answer}"
    );

    let told = |cfg: &Config| {
        run_args(cfg, None, None)
            .join(" ")
            .contains(peers::RULE.trim())
    };
    assert!(told(&cfg));
    cfg.tools.disabled = vec![peers::SEE.into(), peers::TELL.into()];
    assert!(!told(&cfg));
    assert_eq!(
        tool_server(
            None,
            false,
            &cfg.tools.disabled,
            &json!({"id": 1, "method": "tools/list"})
        )["result"]["tools"],
        json!([])
    );
}

fn end() -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "result": "Fini.", "usage": {"input_tokens": 2, "cache_read_input_tokens": 10, "output_tokens": 5}})
}

#[tokio::test]
async fn a_call_is_announced_while_its_arguments_are_written() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = settings(dir.path());
    let host = TestHost::new(false);
    let start = |block: Value| json!({"type": "stream_event", "event": {"type": "content_block_start", "content_block": block}, "parent_tool_use_id": null});
    let (_, outcome, _) = play(
        &host,
        &cfg,
        dir.path(),
        &[
            start(json!({"type": "text", "text": ""})),
            start(json!({"type": "tool_use", "id": "1", "name": "Write", "input": {}})),
            end(),
        ],
    )
    .await;
    outcome.unwrap();
    let events = host.events.lock().unwrap();
    let told: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::Delta { kind, text, .. } if *kind == "tool_call" => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(told, ["write_file"]);
}

#[tokio::test]
async fn a_file_is_saved_before_it_changes_and_shown_as_agions_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    let file = dir.path().join("work").join("index.html");
    std::fs::write(&file, "avant").unwrap();
    let input = json!({"file_path": file, "content": "après"});
    let host = TestHost::new(false);
    let (session, outcome, sent) = play(&host, &cfg, dir.path(), &[
        json!({"type": "system", "subtype": "init", "session_id": "abc"}),
        call("1", "Write", input.clone()),
        // Read before the first one has its result, as it does with calls made together.
        asked("r", "Write", input.clone()),
        call("2", "Read", json!({"file_path": file})),
        result("1", "ok", json!({"type": "update"})),
        result("2", "avant", json!({})),
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Fini."}]}, "parent_tool_use_id": null}),
        end(),
    ]).await;
    outcome.unwrap();
    // The first two lines are the greeting and the request.
    assert_eq!(
        sent[2]["response"]["response"],
        json!({"behavior": "allow", "updatedInput": input})
    );
    let saved = crate::backup::list(&dir.path().join("data"));
    assert_eq!(
        (saved.len(), saved[0].session.as_str(), saved[0].command),
        (1, "s", false)
    );

    let shape: Vec<&str> = session
        .messages
        .iter()
        .map(|message| message.role.as_str())
        .collect();
    assert_eq!(
        shape,
        [
            "user",
            "assistant",
            "tool",
            "assistant",
            "tool",
            "assistant"
        ]
    );
    let write = &session.messages[2];
    assert_eq!(write.name.as_deref(), Some("write_file"));
    let content: Value = serde_json::from_str(write.content.as_deref().unwrap()).unwrap();
    assert_eq!(
        content,
        json!({"ok": true, "result": {"path": "index.html", "created": false}})
    );
    let claude = session.claude.unwrap();
    assert_eq!((claude.id.as_str(), claude.seen), ("abc", 6));
    assert_eq!(session.usage.prompt_tokens, 12);
}

#[tokio::test]
async fn a_command_of_claude_code_is_watched_until_its_result() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.sandbox_enabled = false;
    let input = json!({"command": "echo a"});
    let mut request = asked("r", "Bash", input.clone());
    request["request"]["tool_use_id"] = json!("1");
    let (_, outcome, _) = play(&TestHost::new(false), &cfg, dir.path(), &[
        call("1", "Bash", input),
        request,
        result("1", "a", json!({})),
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Fini."}]}, "parent_tool_use_id": null}),
        end(),
    ]).await;
    outcome.unwrap();
    let saved = crate::backup::list(&dir.path().join("data"));
    assert!(saved.len() == 1 && saved[0].command, "{saved:?}");
    let manifest = std::fs::read(
        dir.path()
            .join("data/backups")
            .join(&saved[0].id)
            .join("manifest.json"),
    )
    .unwrap();
    // Known, and nothing: null would mean it was not looked for.
    assert_eq!(
        serde_json::from_slice::<Value>(&manifest).unwrap()["changed"],
        json!([])
    );
}

#[tokio::test]
async fn the_users_hooks_run_for_claude_code_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.sandbox_enabled = false;
    let hook = |command: &str, when| Hook {
        command: command.into(),
        files: Vec::new(),
        when,
    };
    cfg.agent.hooks = vec![
        hook("echo mauvais style && exit 2", HookWhen::Edit),
        hook("echo test rouge && exit 1", HookWhen::End),
        hook("echo interdit && exit 2", HookWhen::Before),
    ];
    let file = dir.path().join("work").join("a.rs");
    let input = json!({"file_path": file, "content": "x"});
    let callback = |id: &str, name: &str| json!({"type": "control_request", "request_id": id, "request": {"subtype": "hook_callback", "callback_id": name, "input": {"tool_name": "Write", "tool_input": input}}});
    let host = TestHost::new(true);
    let mut session = Session::new(None);
    let (theirs, input_side) = tokio::io::duplex(64_000);
    let (ours, mut output) = tokio::io::duplex(64_000);
    let program = async {
        let mut lines = BufReader::new(input_side).lines();
        let mut next = async || {
            serde_json::from_str::<Value>(&lines.next_line().await.unwrap().unwrap()).unwrap()
        };
        let hello = next().await;
        assert_eq!(
            hello["request"]["hooks"]["Stop"][0]["hookCallbackIds"],
            json!(["end"])
        );
        assert_eq!(
            hello["request"]["hooks"]["PreToolUse"][0]["hookCallbackIds"],
            json!([ON_ACT])
        );
        next().await;
        let mut answers = Vec::new();
        for line in [
            read("r1"),
            call("1", "Write", input.clone()),
            asked("p", "Write", input.clone()),
            callback("e", ON_EDIT),
            callback("s", ON_END),
            callback("b", ON_ACT),
        ] {
            output
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            if line["type"] == "control_request" {
                answers.push(next().await["response"]["response"].clone());
            }
        }
        for line in [text("Corrigé."), end()] {
            output
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        }
        answers
    };
    let mut talk = talk(&host, &cfg, dir.path());
    let (outcome, answers) = tokio::join!(
        talk.hold(&mut session, "r1", "Écris", theirs, BufReader::new(ours)),
        program
    );
    outcome.unwrap();
    assert!(answers[1]["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .contains("mauvais style"));
    assert_eq!(answers[2]["decision"], "block");
    let act = &answers[3]["hookSpecificOutput"];
    assert_eq!(act["permissionDecision"], "deny");
    assert!(act["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .contains("interdit"));
    assert!(answers[2]["reason"]
        .as_str()
        .unwrap()
        .contains("test rouge"));
    assert!(session.messages.iter().any(|message| message.role == "user"
        && message.content.as_deref().unwrap().contains("test rouge")));
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("Corrigé.")
    );
}

#[tokio::test]
async fn a_check_it_claims_without_a_run_is_asked_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.agent.check_claims = true;
    let host = TestHost::new(true);
    let mut session = Session::new(None);
    let (theirs, input_side) = tokio::io::duplex(64_000);
    let (ours, mut output) = tokio::io::duplex(64_000);
    let program = async {
        let mut lines = BufReader::new(input_side).lines();
        let mut next = async || {
            serde_json::from_str::<Value>(&lines.next_line().await.unwrap().unwrap()).unwrap()
        };
        next().await;
        next().await;
        let stop = |id: &str| json!({"type": "control_request", "request_id": id, "request": {"subtype": "hook_callback", "callback_id": ON_END, "input": {}}});
        let mut answers = Vec::new();
        for line in [
            read("r1"),
            call("1", "Bash", json!({"command": "ls"})),
            result("1", "a.ts", json!({"stdout": "a.ts", "stderr": ""})),
            text("Les tests passent."),
            stop("s1"),
            text("Les tests passent, vraiment."),
            stop("s2"),
        ] {
            output
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            if line["type"] == "control_request" {
                answers.push(next().await["response"]["response"].clone());
            }
        }
        output
            .write_all(format!("{}\n", end()).as_bytes())
            .await
            .unwrap();
        answers
    };
    let mut talk = talk(&host, &cfg, dir.path());
    let (outcome, answers) = tokio::join!(
        talk.hold(&mut session, "r1", "Vas-y", theirs, BufReader::new(ours)),
        program
    );
    outcome.unwrap();
    assert_eq!(
        (&answers[0]["decision"], &answers[1]),
        (&json!("block"), &json!({}))
    );
    assert!(answers[0]["reason"]
        .as_str()
        .unwrap()
        .contains("aucune commande de ce type"));
    let last = session
        .messages
        .iter()
        .rfind(|message| message.role == "assistant")
        .unwrap();
    assert_eq!(
        (
            last.content.as_deref(),
            &last.meta.as_ref().unwrap()["proofs"][0]["state"]
        ),
        (Some("Les tests passent, vraiment."), &json!("missing"))
    );
}

#[tokio::test]
async fn the_users_rules_hold_for_claude_code() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = settings(dir.path());
    let command = json!({"command": "npm run build"});
    let decided = |cfg: Config, name: &'static str, input: Value, allow| {
        let dir = dir.path().to_path_buf();
        async move {
            let host = TestHost::new(allow);
            let (_, _, sent) = play(&host, &cfg, &dir, &[asked("r", name, input), end()]).await;
            let shown = host
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| matches!(event, AgentEvent::ApprovalRequest { .. }))
                .count();
            (
                sent[2]["response"]["response"]["behavior"]
                    .as_str()
                    .unwrap()
                    .to_string(),
                shown,
            )
        }
    };
    let set = |change: &dyn Fn(&mut Config)| {
        let mut cfg = cfg.clone();
        change(&mut cfg);
        cfg
    };
    let is = |(behavior, shown): (String, usize), expected: (&str, usize)| {
        assert_eq!((behavior.as_str(), shown), expected)
    };
    // Agion's sandbox does not hold it: without its own, the checks of the project ask.
    for sandbox in [true, false] {
        let cfg =
            set(&|cfg| (cfg.agent.sandbox_enabled, cfg.agent.sandbox_agents) = (sandbox, false));
        is(
            decided(cfg.clone(), "Bash", command.clone(), true).await,
            ("allow", 1),
        );
        is(
            decided(cfg, "Bash", command.clone(), false).await,
            ("deny", 1),
        );
    }
    let auto = set(&|cfg| {
        (cfg.agent.approval_mode, cfg.agent.sandbox_enabled) = (ApprovalMode::AutoAll, false)
    });
    is(
        decided(auto.clone(), "Bash", command.clone(), false).await,
        ("allow", 0),
    );
    // The sandbox does not hold it, but « Sans validation » keeps its word.
    let unheld = set(&|cfg| {
        (cfg.agent.approval_mode, cfg.agent.sandbox_enabled) = (ApprovalMode::AutoAll, true)
    });
    is(
        decided(unheld, "Bash", command.clone(), false).await,
        ("allow", 0),
    );
    // Outside the folder, only the restricted mode refuses; in plan mode: no question.
    let outside = json!({"file_path": dir.path().join("ailleurs.txt"), "content": ""});
    is(
        decided(auto.clone(), "Write", outside.clone(), false).await,
        ("allow", 0),
    );
    let mut restricted = auto;
    restricted.agent.restrict_to_workspace = true;
    is(
        decided(restricted, "Write", outside, true).await,
        ("deny", 0),
    );
    let plan = set(&|cfg| cfg.agent.plan_mode = true);
    is(decided(plan, "Bash", command, true).await, ("deny", 0));
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn its_own_sandbox_lets_the_checks_go_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    std::fs::write(
        dir.path().join("work").join("package.json"),
        r#"{"scripts": {"test": "vitest"}}"#,
    )
    .unwrap();
    let given = |cfg: &Config| -> Value {
        let settings = run_args(cfg, None, None)
            .into_iter()
            .find_map(|arg| arg.strip_prefix("--settings=").map(String::from))
            .unwrap();
        serde_json::from_str::<Value>(&settings).unwrap()["sandbox"].clone()
    };
    // On from the start, until the user turns it off.
    cfg.agent.sandbox_agents = false;
    assert_eq!(given(&cfg), Value::Null);
    cfg.agent.sandbox_agents = true;
    assert_eq!(
        (
            &given(&cfg)["enabled"],
            &given(&cfg)["allowUnsandboxedCommands"]
        ),
        (&json!(true), &json!(true))
    );

    let shown = |cfg: Config, name: &'static str, input: Value| {
        let dir = dir.path().to_path_buf();
        async move {
            let host = TestHost::new(true);
            let _ = play(&host, &cfg, &dir, &[asked("r", name, input), end()]).await;
            let events = host.events.lock().unwrap();
            events.iter().find_map(|event| match event {
                AgentEvent::ApprovalRequest { reason, always, .. } => {
                    Some((reason.clone(), always.is_some()))
                }
                _ => None,
            })
        }
    };
    assert_eq!(
        shown(cfg.clone(), "Bash", json!({"command": "npm test"})).await,
        None
    );
    // Outside: each time, whatever was allowed.
    let (why, always) = shown(
        cfg.clone(),
        "Bash",
        json!({"command": "npm test", LEAVES: true}),
    )
    .await
    .unwrap();
    assert!(
        why.contains("sort du sandbox de Claude Code") && !always,
        "{why}"
    );
    let (why, _) = shown(
        cfg.clone(),
        "SandboxNetworkAccess",
        json!({"host": "example.com"}),
    )
    .await
    .unwrap();
    assert!(why.contains("example.com"), "{why}");
    assert!(shown(
        cfg.clone(),
        "Bash",
        json!({"command": "npm install left-pad"})
    )
    .await
    .is_some());

    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    assert_eq!(given(&cfg)["allowUnsandboxedCommands"], false);
}

#[tokio::test]
async fn its_sub_agents_are_followed_and_what_they_did_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = settings(dir.path());
    let host = TestHost::new(true);
    let under = |mut line: Value| {
        line["parent_tool_use_id"] = json!("1");
        line
    };
    let (session, outcome, _) = play(
        &host,
        &cfg,
        dir.path(),
        &[
            call(
                "1",
                "Task",
                json!({"description": "Chercher", "prompt": "Cherche a"}),
            ),
            under(call("2", "Grep", json!({"pattern": "a"}))),
            under(result("2", "rien", json!({}))),
            result("1", "Rien trouvé", json!({})),
            end(),
        ],
    )
    .await;
    outcome.unwrap();
    let told = host
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| matches!(event, AgentEvent::SubAgent { call_id, .. } if call_id == "1"))
        .count();
    assert_eq!(told, 2);
    // Its own calls stay out of the conversation.
    assert_eq!(
        session
            .messages
            .iter()
            .filter(|message| message.role == "tool")
            .count(),
        1
    );
    let meta = session
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .unwrap()
        .meta
        .as_ref()
        .unwrap();
    assert_eq!(meta["agent"]["steps"].as_array().unwrap().len(), 1);
    assert_eq!(meta["agent"]["steps"][0]["risk"], "read");
}

#[tokio::test]
async fn a_work_that_breaks_off_leaves_a_whole_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = settings(dir.path());
    let host = TestHost::new(true);
    let (session, outcome, _) = play(&host, &cfg, dir.path(), &[
        call("1", "Bash", json!({"command": "echo a"})),
        json!({"type": "result", "subtype": "success", "is_error": true, "result": "Limite atteinte"}),
    ]).await;
    assert_eq!(
        outcome.unwrap_err().to_string(),
        "Claude Code : Limite atteinte"
    );
    let last = session.messages.last().unwrap();
    assert_eq!(
        (last.role.as_str(), last.tool_call_id.as_deref()),
        ("tool", Some("1"))
    );
}

#[tokio::test]
async fn a_limit_of_the_account_says_when_to_try_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.model.active_profile = "perso".into();
    let host = TestHost::new(true);
    let text = "You've hit your 5-hour limit · resets 7:30pm (Europe/Paris)";
    let (session, outcome, _) = play(&host, &cfg, dir.path(), &[
        json!({"type": "system", "subtype": "init", "session_id": "abc"}),
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1_798_050_600, "rateLimitType": "five_hour"}}),
        json!({"type": "result", "subtype": "success", "is_error": true, "result": text}),
    ]).await;
    assert!(matches!(
        outcome,
        Err(AgentError::Llm(LlmError::Limit {
            until: Some(1_798_050_600),
            ..
        }))
    ));
    // `/usage` shows it, for this account only.
    let known = |profile| crate::usage::summary(&dir.path().join("data"), profile).windows;
    assert_eq!(known("perso")["five_hour"].resets_at, Some(1_798_050_600));
    assert!(known("pro").is_empty());
    // Read already: the next try asks to go on, not the same thing twice.
    assert!(request_text(&session, true, "", Path::new(""), &[]).starts_with("Reprends"));
    assert!(!is_limit("You've hit your monthly spend limit") && !is_limit("context limit"));
}

#[tokio::test]
async fn an_answer_counts_in_the_day_of_its_account() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.model.provider = crate::config::ModelProvider::Api;
    cfg.model.active_profile = "perso".into();
    cfg.model.profiles = vec![ApiProfile {
        id: "perso".into(),
        base_url: "claude-code:".into(),
        model: "opus".into(),
        ..Default::default()
    }];
    let (session, outcome, _) = play(&TestHost::new(true), &cfg, dir.path(), &[end()]).await;
    outcome.unwrap();
    let data = dir.path().join("data");
    let known = crate::usage::summary(&data, "perso");
    assert_eq!(known.models[0].model, "opus");
    assert_eq!(
        known.models[0].today,
        crate::usage::Counters {
            requests: 1,
            input: 2,
            cached: 10,
            output: 5
        }
    );
    // The conversation keeps its own count, which the ledger would replace.
    assert_eq!(session.usage.total_tokens, 17);
    assert!(!crate::usage::session_cost(&data, &session.id).counted);
    let report = crate::usage::report(&data, |id| (id == session.id).then(|| "agion".into()));
    assert_eq!(report.lines[0].project.as_deref(), Some("agion"));
}

#[test]
fn it_reads_only_what_it_missed() {
    let mut session = Session::new(None);
    session.messages = vec![
        Message::user("Bonjour"),
        Message::assistant(Some("Salut".into()), None, Vec::new()),
        Message::user("Continue"),
    ];
    let first = request_text(&session, false, "Sois bref", Path::new(""), &[]);
    assert!(
        first.contains("Sois bref")
            && first.contains("Assistant : Salut")
            && first.ends_with("Continue"),
        "{first}"
    );
    session.claude = Some(ClaudeSession {
        id: "a".into(),
        agent: String::new(),
        seen: 2,
        folder: String::new(),
        tokens: 0,
        fork: false,
    });
    assert_eq!(
        request_text(&session, true, "Sois bref", Path::new(""), &[]),
        "Continue"
    );
    // Several messages in a row are all to answer.
    session.messages.push(Message::user("Et vite"));
    assert_eq!(
        request_text(&session, true, "", Path::new(""), &[]),
        "Continue\n\nEt vite"
    );
    session.claude.as_mut().unwrap().seen = 4;
    assert!(request_text(&session, true, "", Path::new(""), &[]).starts_with("Reprends"));
}

#[test]
fn it_goes_on_with_what_another_model_left_in_the_middle() {
    let action = |summary: &str, failed: bool| {
        Message::tool("c".into(), "run_command".into(), "{}".into())
            .with_meta(json!({"summary": summary, "is_error": failed}))
    };
    let mut session = Session::new(None);
    session.messages = vec![
        Message::user("Crée a et b"),
        Message::assistant(Some("Je commence.".into()), None, Vec::new()),
        action("Créer a", false),
        action("Créer b", true),
    ];
    // New to it: the request, then what was done since.
    let first = request_text(&session, false, "", Path::new(""), &[]);
    assert!(
        first
            .starts_with("Crée a et b\n\n# Déjà fait pour cette demande\nAssistant : Je commence."),
        "{first}"
    );
    assert!(
        first.contains("(action faite : Créer a)") && first.contains("(action échouée : Créer b)"),
        "{first}"
    );
    // It knew the request and left before the last action.
    session.claude = Some(ClaudeSession {
        id: "a".into(),
        agent: String::new(),
        seen: 3,
        folder: String::new(),
        tokens: 0,
        fork: false,
    });
    let back = request_text(&session, true, "", Path::new(""), &[]);
    assert!(
        back.starts_with("Reprends") && back.contains("Créer b") && !back.contains("Créer a"),
        "{back}"
    );
    // Already in the summary: not told twice.
    session.claude = None;
    (session.compacted_summary, session.summary_through) = (Some("a est créé".into()), 3);
    let short = request_text(&session, false, "", Path::new(""), &[]);
    assert!(
        short.contains("Résumé du début : a est créé")
            && !short.contains("Créer a)")
            && short.contains("Créer b"),
        "{short}"
    );
    // A record made without a model does not repeat what was asked.
    assert!(short.contains("mot pour mot :\n- Crée a et b"), "{short}");
}

#[test]
fn the_account_is_told_without_its_owner() {
    let status = read_status(
        &json!({"loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max", "email": "a@b.c"}),
    );
    assert_eq!(
        (status.signed_in, status.account.as_str()),
        (true, "abonnement Max")
    );
    assert!(!read_status(&json!({"loggedIn": false})).signed_in);
}

#[test]
fn each_account_runs_in_its_folder() {
    let named = |config_dir: &str| {
        let command = command(Path::new("claude"), &[], config_dir);
        let found = command
            .as_std()
            .get_envs()
            .find(|(name, _)| *name == "CLAUDE_CONFIG_DIR");
        found.expect("set or removed").1.map(PathBuf::from)
    };
    let home = dirs::home_dir().unwrap();
    // Named, the default folder would look signed out.
    assert_eq!((named(""), named("~/.claude/")), (None, None));
    assert_eq!(named("~/.claude-perso/"), Some(home.join(".claude-perso")));
}

#[test]
fn it_says_it_is_agion_and_starts_each_command_in_the_same_folder() {
    let command = command(Path::new("claude"), &[], "");
    let set = |wanted: &str| {
        command
            .as_std()
            .get_envs()
            .find(|(name, _)| *name == wanted)
            .and_then(|(_, value)| value)
    };
    assert_eq!(set("OTEL_SERVICE_NAME"), Some("agion".as_ref()));
    assert_eq!(
        set("CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR"),
        Some("1".as_ref())
    );
}

/// It rides on every request of the agent: what Agion adds must stay small.
#[test]
fn what_agion_adds_to_an_agent_stays_small() {
    let mut cfg = Config::default();
    cfg.agent.shell_enabled = true;
    let listed = tool_server(None, true, &[], &json!({"id": 1, "method": "tools/list"}))["result"]
        ["tools"]
        .to_string();
    let (told, tools) = (
        rules(&cfg, None, true).chars().count(),
        listed.chars().count(),
    );
    assert!(told + tools < 5_000, "consignes {told}, outils {tools}");
}

#[test]
fn the_folders_of_accounts_are_found() {
    let home = tempfile::tempdir().unwrap();
    let account = |name: &str| {
        // Part by part: Windows keeps a « / » as it was written.
        let folder = name
            .split('/')
            .fold(home.path().to_path_buf(), |folder, part| folder.join(part));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".claude.json"), "{}").unwrap();
        folder.to_string_lossy().to_string()
    };
    account(".claude");
    let (perso, config, elsewhere) = (
        account(".claude-perso"),
        account(".config/claude-pro"),
        account("ailleurs"),
    );
    // Of another program: nothing of Claude Code in it.
    std::fs::create_dir(home.path().join(".claude-autre")).unwrap();
    assert_eq!(folders(home.path(), None), ["", &perso, &config]);
    assert_eq!(
        folders(home.path(), Some(PathBuf::from(&elsewhere))),
        ["", &elsewhere, &perso, &config]
    );
    assert_eq!(
        folders(home.path(), Some(PathBuf::from(&perso))),
        ["", &perso, &config]
    );
}

#[test]
fn a_question_apart_gives_its_answer_or_why_it_failed() {
    let read = |value: Value| read_apart(value.to_string().as_bytes(), b"");
    assert_eq!(
        read(json!({"is_error": false, "result": " Résumé. "})).unwrap(),
        "Résumé."
    );
    let refused = read(json!({"is_error": true, "result": "You've hit your limit"})).unwrap_err();
    assert!(matches!(refused, LlmError::Program(_, why) if why.contains("limit")));
    // It answered nothing: the list of calls stands for the summary.
    assert!(matches!(
        read(json!({"is_error": false})),
        Err(LlmError::Parse(_))
    ));
    assert!(
        matches!(read_apart(b"", b"unknown option"), Err(LlmError::Program(_, why)) if why == "unknown option")
    );
}

#[test]
fn the_accounts_own_model_comes_first() {
    let list = json!([
        {"value": "default", "resolvedModel": "claude-sonnet-5-6"},
        {"value": "opus", "resolvedModel": "claude-opus-5-6"},
        {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6"},
    ]);
    assert_eq!(read_models(&list), ["sonnet", "opus"]);
    assert!(read_models(&Value::Null).is_empty());
}

#[test]
fn a_session_of_claude_code_is_read_as_it_ended() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let work = work.to_string_lossy().to_string();
    let filed: String = work
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let account = dir.path().join("account");
    let project = account.join("projects").join(filed);
    std::fs::create_dir_all(&project).unwrap();
    let row = |kind: &str, id: &str, parent: Value, message: Value| json!({"type": kind, "uuid": id, "parentUuid": parent, "cwd": work, "entrypoint": "cli", "timestamp": "2026-03-04T10:00:00.000Z", "message": message});
    let says = |answer: &str, block: Value| json!({"id": answer, "content": [block], "usage": {"input_tokens": 7}});
    let user = |content: Value| json!({"role": "user", "content": content});
    let tool = |id: &str, command: &str| json!({"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}});
    let given = |id: &str, failed: bool| {
        user(
            json!([{"type": "tool_result", "tool_use_id": id, "content": "sortie", "is_error": failed}]),
        )
    };
    let mut compact = row("user", "s", Value::Null, user(json!("Résumé du début")));
    compact["logicalParentUuid"] = json!("a0");
    compact["isCompactSummary"] = json!(true);
    let mut hidden = row("user", "m", json!("s"), user(json!("caché")));
    hidden["isMeta"] = json!(true);
    let rows = [
        row("user", "u0", Value::Null, user(json!("Avant"))),
        row(
            "assistant",
            "a0",
            json!("u0"),
            says("r0", json!({"type": "text", "text": "Fait"})),
        ),
        compact,
        hidden,
        row("user", "old", json!("m"), user(json!("Demande remplacée"))),
        row(
            "user",
            "u1",
            json!("m"),
            user(json!(
                "<command-name>/revue</command-name><command-args>tout</command-args>"
            )),
        ),
        // Two calls of one answer: the result of the first is on a branch of its own.
        row("assistant", "a1", json!("u1"), says("r1", tool("t1", "ls"))),
        row(
            "assistant",
            "a2",
            json!("a1"),
            says("r1", tool("t2", "false")),
        ),
        row("user", "x1", json!("a1"), given("t1", false)),
        row("user", "x2", json!("a2"), given("t2", true)),
        row(
            "assistant",
            "a3",
            json!("x2"),
            says("r2", tool("t3", "sleep 9")),
        ),
        json!({"type": "ai-title", "aiTitle": "Revue du projet"}),
    ];
    let path = project.join("5e551015.jsonl");
    let write = |rows: &[Value], end: &str| {
        std::fs::write(
            &path,
            rows.iter()
                .map(|row| format!("{row}\n"))
                .collect::<String>()
                + end,
        )
        .unwrap();
    };
    write(&rows, "{\"type\":\"us");
    let account = account.to_string_lossy().to_string();
    let mut cfg = Config::default();
    cfg.model.profiles = vec![ApiProfile {
        id: "p".into(),
        base_url: "claude-code:".into(),
        model: "opus".into(),
        config_dir: account.clone(),
        ..Default::default()
    }];

    let found = import::in_account(&account);
    assert_eq!(
        (
            found.len(),
            found[0].title.as_str(),
            found[0].folder.as_str()
        ),
        (1, "Revue du projet", work.as_str())
    );
    let read = || import::read_file(&cfg, &path, &account, dir.path(), dir.path());
    let session = read().unwrap();
    let told: Vec<_> = session
        .messages
        .iter()
        .map(|m| (m.role.as_str(), m.content.as_deref().unwrap_or_default()))
        .collect();
    assert_eq!(
        told[..3],
        [
            ("user", "Avant"),
            ("assistant", "Fait"),
            ("user", "/revue tout")
        ]
    );
    let failed: Vec<_> = session
        .messages
        .iter()
        .filter_map(|m| {
            Some((
                m.tool_call_id.as_deref()?,
                m.meta.as_ref()?["is_error"] == true,
            ))
        })
        .collect();
    // The last one was cut: it still has its answer, which other models want.
    assert_eq!(failed, [("t1", false), ("t2", true), ("t3", true)]);
    assert_eq!(session.messages[3].tool_calls.as_ref().unwrap().len(), 2);
    assert_eq!(
        (
            session.compacted_summary.as_deref(),
            session.summary_through
        ),
        (Some("Résumé du début"), 2)
    );
    assert_eq!(
        (session.title.as_str(), session.workspace.as_deref()),
        ("Revue du projet", Some(work.as_str()))
    );
    assert_eq!(session.choice.as_ref().unwrap().profile, "p");
    let claude = session.claude.as_ref().unwrap();
    assert_eq!(
        (claude.id.as_str(), claude.seen, claude.tokens),
        ("5e551015", session.messages.len(), 7)
    );
    let args = run_args(&cfg, Some(claude), None);
    assert!(args.contains(&"--resume=5e551015".into()) && args.contains(&"--fork-session".into()));

    // What does not hold together is refused, not half shown.
    write(&rows[4..], "");
    assert!(read().unwrap_err().contains("Rien n'a été importé"));
    write(&rows, "abîmé\n{}\n");
    assert!(read().is_err());
}

#[test]
fn a_limit_stops_claude_code_and_keeps_its_count() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = settings(dir.path());
    cfg.limits = vec![crate::config::SpendLimit {
        scope: "conversation".into(),
        unit: "tokens".into(),
        alert: 0.0,
        stop: 100.0,
    }];
    let host = TestHost::new(true);
    let mut session = Session::new(None);
    let data = dir.path().join("data");
    let limits = crate::agent::limits::Watch::new(&host, &cfg, &data, &session, "s", false);
    let mut talk = talk(&host, &cfg, dir.path());
    talk.limits = Some(&limits);
    talk.blocks(
        &json!({"id": "m1", "usage": {"input_tokens": 60, "output_tokens": 1}, "content": []}),
    );
    assert!(talk.check_limits(&mut session).is_ok());
    // The same answer told again is not counted twice.
    talk.blocks(
        &json!({"id": "m1", "usage": {"input_tokens": 60, "output_tokens": 9}, "content": []}),
    );
    assert!(talk.check_limits(&mut session).is_ok());
    talk.blocks(
        &json!({"id": "m2", "usage": {"input_tokens": 40, "output_tokens": 1}, "content": []}),
    );
    assert!(matches!(
        talk.check_limits(&mut session),
        Err(AgentError::Limit(_))
    ));
    assert_eq!(session.usage.total_tokens, 110);
}

#[test]
fn a_skill_is_called_by_its_name() {
    let (name, args) = translated("Skill", &json!({ "skill": "frontend-anti-tells" }));
    assert_eq!(name, "load_skill");
    assert_eq!(args["name"], "frontend-anti-tells");
}

#[tokio::test]
async fn an_image_it_reads_is_kept_to_be_shown() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = settings(dir.path());
    let host = TestHost::new(true);
    let mut talk = talk(&host, &cfg, dir.path());
    let mut session = Session::new(None);
    let asked = ToolCall::new(
        "c1".into(),
        "read_file".into(),
        r#"{"path":"a.png"}"#.into(),
    );
    session
        .messages
        .push(Message::assistant(None, None, vec![asked]));
    let image = json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "cG5n"}}]);
    let event = json!({"message": {"content": [{"type": "tool_result", "tool_use_id": "c1", "content": image}]}});
    talk.results(&mut session, &event).await;
    let told: Value =
        serde_json::from_str(session.messages[1].content.as_deref().unwrap()).unwrap();
    let path = told["result"]["previews"][0]["path"].as_str().unwrap();
    let kept = crate::tools::image::kept(&talk.tools.data_dir, path).unwrap();
    assert_eq!(std::fs::read(kept).unwrap(), b"png");
}

#[cfg(unix)]
#[tokio::test]
async fn a_ping_reads_the_conversation_again_on_a_copy_and_does_nothing_else() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (program, data) = (dir.path().join("claude"), dir.path().join("data"));
    let asked = |id: &str, request: Value| json!({"type": "control_request", "request_id": id, "request": request});
    let lines = [
        asked(
            "list",
            json!({"subtype": "mcp_message", "message": {"id": 1, "method": "tools/list"}}),
        ),
        asked(
            "call",
            json!({"subtype": "mcp_message", "message": {"id": 2, "method": "tools/call", "params": {"name": LAUNCH, "arguments": {"command": "touch made"}}}}),
        ),
        asked(
            "tool",
            json!({"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "touch made"}}),
        ),
        json!({"type": "result", "is_error": false, "result": "ok", "usage": {"input_tokens": 3, "cache_read_input_tokens": 900, "cache_creation_input_tokens": 40, "output_tokens": 1}}),
    ];
    // Writes down its options and what it reads, then answers.
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > args\nhead -n 2 > heard\ncat <<'END'\n{}\n{}\n{}\nEND\nhead -n 3 >> heard\ncat <<'END'\n{}\nEND\n",
        lines[0], lines[1], lines[2], lines[3]
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut cfg = Config::default();
    cfg.agent.workspace = dir.path().to_string_lossy().into();
    cfg.agent.shell_enabled = true;
    let claude = ClaudeSession {
        id: "abc".into(),
        agent: String::new(),
        seen: 2,
        folder: cfg.agent.workspace.clone(),
        tokens: 943,
        fork: false,
    };
    let usage = ping::read_with(
        &program,
        &cfg,
        &claude,
        "s",
        &reqwest::Client::new(),
        &data,
        dir.path(),
    )
    .await
    .unwrap();
    assert_eq!((usage.prompt_tokens, usage.cached_tokens), (943, 900));

    let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
    // The options of a run, in the same order: another one could lose the cache.
    let run = run_args(&cfg, Some(&claude), None);
    let given: Vec<&str> = args.lines().collect();
    assert!(
        run.iter().all(|arg| given.contains(&arg.as_str())),
        "{args}"
    );
    for option in ["--resume=abc", "--fork-session", "--no-session-persistence"] {
        assert!(given.contains(&option), "{option}");
    }
    let heard = std::fs::read_to_string(dir.path().join("heard")).unwrap();
    let heard: Vec<Value> = heard
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let answer = |at: usize| &heard[at]["response"]["response"];
    assert_eq!(heard[1]["type"], "user");
    assert_eq!(
        answer(2)["mcp_response"]["result"],
        tool_server(
            None,
            true,
            &cfg.tools.disabled,
            &json!({"method": "tools/list"})
        )["result"]
    );
    assert_eq!(answer(3)["mcp_response"]["result"]["isError"], true);
    assert_eq!(answer(4)["behavior"], "deny");
    assert!(!dir.path().join("made").exists());
}
