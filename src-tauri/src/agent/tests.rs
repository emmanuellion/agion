#[test]
fn automatic_output_limit_follows_the_window() {
    use super::output_limit;
    assert_eq!(output_limit(0, 1_000_000, false), 128_000);
    assert_eq!(output_limit(0, 80_000, false), 10_240);
    assert_eq!(output_limit(0, 16_384, false), 4_096);
    assert_eq!(output_limit(0, 80_000, true), 20_000);
    assert_eq!(output_limit(0, 8_192, true), 2_048);
    assert_eq!(output_limit(30_000, 80_000, false), 20_000);
    assert_eq!(output_limit(4_096, 1_000_000, true), 4_096);
}

#[test]
fn tokens_per_second_needs_usage_and_time() {
    use super::tokens_per_second;
    use std::time::Duration;
    assert_eq!(tokens_per_second(100, Duration::from_secs(4)), Some(25.0));
    assert_eq!(tokens_per_second(0, Duration::from_secs(4)), None);
    assert_eq!(tokens_per_second(100, Duration::ZERO), None);
}

use super::*;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub(super) struct TestHost {
    pub(super) events: Mutex<Vec<AgentEvent>>,
    allow: bool,
    pub(super) cancel: AtomicBool,
    /// Presses Stop while an approval is pending.
    cancel_on_ask: bool,
    /// Valeur choisie parmi celles d'un serveur, proposée ou non.
    pick: Option<&'static str>,
    /// What was answered « Toujours autoriser ».
    rules: Vec<AllowRule>,
    /// What the user writes during the run: one batch per call of take_messages.
    pub(super) inbox: Mutex<std::collections::VecDeque<Vec<Message>>>,
    /// Skills switched on since the run started.
    pub(super) skills: Vec<String>,
}

impl TestHost {
    pub(super) fn new(allow: bool) -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            allow,
            cancel: AtomicBool::new(false),
            cancel_on_ask: false,
            pick: None,
            rules: Vec::new(),
            inbox: Mutex::new(Default::default()),
            skills: Vec::new(),
        }
    }
}

#[async_trait]
impl AgentHost for TestHost {
    fn emit(&self, event: AgentEvent) {
        self.events.lock().unwrap().push(event);
    }

    async fn approve(&self, _request: ApprovalRequest) -> bool {
        if self.cancel_on_ask {
            self.cancel.store(true, Ordering::Relaxed);
        }
        self.allow
    }

    async fn choose(&self, request: ApprovalRequest, choices: &[Choice]) -> Option<String> {
        match self.pick {
            Some(pick) => Some(pick.to_string()),
            None if self.approve(request).await => crate::mcp::allow_once(choices),
            None => None,
        }
    }

    async fn always_allowed(&self, rule: &AllowRule) -> bool {
        self.rules.iter().any(|known| known.covers(rule))
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn cancel_token(&self) -> &AtomicBool {
        &self.cancel
    }

    async fn persist(&self, _session: &Session) {}

    fn take_messages(&self) -> Vec<Message> {
        self.inbox.lock().unwrap().pop_front().unwrap_or_default()
    }

    async fn skills(&self) -> Vec<String> {
        self.skills.clone()
    }
}

/// Streams one tool call, as an OpenAI-compatible server would.
fn tool_call(name: &str, args: Value) -> String {
    let delta = json!({"choices": [{"delta": {"tool_calls": [{
        "index": 0,
        "id": "call_0",
        "type": "function",
        "function": {"name": name, "arguments": args.to_string()}
    }]}}]});
    format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]")
}

/// Streams several tool calls in one turn.
fn tool_calls(calls: &[(&str, Value)]) -> String {
    let calls: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(index, (name, args))| {
            json!({
                "index": index,
                "id": format!("call_{index}"),
                "type": "function",
                "function": {"name": name, "arguments": args.to_string()}
            })
        })
        .collect();
    let delta = json!({"choices": [{"delta": {"tool_calls": calls}}]});
    format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]")
}

fn answer(text: &str) -> String {
    let delta = json!({"choices": [{"delta": {"content": text}}]});
    format!("data: {delta}\n\ndata: [DONE]")
}

/// Serves the given SSE bodies, one per request, on a local port.
async fn mock_model(bodies: Vec<String>) -> (ChatClient, tokio::task::JoinHandle<()>) {
    let (client, server, _) = recording_model(bodies).await;
    (client, server)
}

/// Same, and keeps the body of every request the agent sent.
async fn recording_model(
    bodies: Vec<String>,
) -> (
    ChatClient,
    tokio::task::JoinHandle<()>,
    std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = requests.clone();
    let server = tokio::spawn(async move {
        for body in bodies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = vec![0u8; 8192];
            loop {
                let read = socket.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..end]).to_lowercase();
                let length = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if request.len() >= end + 4 + length {
                    let body = &request[end + 4..end + 4 + length];
                    seen.lock()
                        .unwrap()
                        .push(serde_json::from_slice(body).unwrap_or(Value::Null));
                    break;
                }
            }
            // « 429 {…} »: a refusal instead of an answer.
            let (status, body) = match body.split_once(' ') {
                Some((status, body)) if status.parse::<u16>().is_ok() => (status, body),
                _ => ("200", body.as_str()),
            };
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            // The agent hangs up when it cuts an answer.
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    let client = ChatClient::from_url(format!("http://{address}"), reqwest::Client::new());
    (client, server, requests)
}

fn config(workspace: &Path) -> Config {
    let mut cfg = Config::default();
    cfg.agent.workspace = workspace.to_string_lossy().to_string();
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.python_enabled = false;
    cfg.server.ctx = 64_000;
    cfg
}

fn tool_outputs(session: &Session) -> Vec<String> {
    session
        .messages
        .iter()
        .filter(|message| message.role == "tool")
        .filter_map(|message| message.content.clone())
        .collect()
}

#[tokio::test]
async fn a_quota_that_says_when_it_comes_back_is_waited_for() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = ChatClient::from_url(
        format!("http://{}", listener.local_addr().unwrap()),
        reqwest::Client::new(),
    );
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut vec![0u8; 262_144]).await;
            let _ = socket
                .write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 3600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Bonjour"));
    let host = TestHost::new(true);
    let run = run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path());
    let waiting = || {
        host.events.lock().unwrap().iter().any(|event| matches!(event, AgentEvent::Activity { text, .. } if text.contains("reprise automatique")))
    };
    let stop = async {
        while !waiting() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        host.cancel.store(true, Ordering::Relaxed);
    };
    let (outcome, ()) =
        tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(run, stop) })
            .await
            .unwrap();
    server.abort();
    assert!(matches!(outcome, Err(AgentError::Cancelled)));
}

#[tokio::test]
async fn the_agent_can_compact_its_own_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) = recording_model(vec![
        tool_call("compact", json!({"focus": "garder les chemins"})),
        // The summary is asked without streaming: a plain JSON answer.
        json!({"choices": [{"message": {"content": "Résumé : le travail est fait à moitié."}}]})
            .to_string(),
        answer("fini"),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("x".repeat(30_000)));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.abort();
    // The long message is summarised; the history keeps it, the requests no longer carry it.
    assert_eq!(session.summary_through, 1);
    assert!(session
        .compacted_summary
        .as_deref()
        .unwrap()
        .contains("à moitié"));
    let outputs = tool_outputs(&session);
    assert!(
        outputs.iter().any(|out| out.contains("\"compacted\":true")),
        "{outputs:?}"
    );
    let seen = requests.lock().unwrap();
    // The summary request carried what the agent asked to keep.
    assert!(seen
        .iter()
        .any(|body| body.to_string().contains("garder les chemins")));
    // The user's request stays word for word, cut to 2 000 characters; the rest is the summary.
    let last = seen.last().unwrap().to_string();
    assert!(!last.contains(&"x".repeat(5_000)));
    assert!(last.contains("à moitié"));
}

#[tokio::test]
async fn a_message_written_during_the_run_reaches_the_model_at_the_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) = recording_model(vec![
        tool_call("list_dir", json!({"path": "."})),
        answer("fini"),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Liste"));
    let host = TestHost::new(true);
    // Nothing at the first step; the message is there once the tool has run.
    *host.inbox.lock().unwrap() = [vec![], vec![Message::user("Et trie par date")]].into();
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.abort();

    let roles: Vec<&str> = session.messages.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "tool", "user", "assistant"]);
    // The second request ends with the new message, after the result of the tool.
    let requests = requests.lock().unwrap();
    let sent = requests[1]["messages"].as_array().unwrap();
    assert_eq!(sent.last().unwrap()["content"], "Et trie par date");
    assert_eq!(sent[sent.len() - 2]["role"], "tool");
    // The interface learns about it like any other message.
    let shown = host.events.lock().unwrap().iter().any(|event| {
        matches!(event, AgentEvent::Message { message, .. } if message.content.as_deref() == Some("Et trie par date"))
    });
    assert!(shown);
}

#[tokio::test]
async fn a_skill_made_during_the_run_is_called_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let skill = crate::skills::Skill {
        id: String::new(),
        name: "build-and-replace".into(),
        description: String::new(),
        instructions: "Compile puis remplace.".into(),
        builtin: false,
    };
    let id = crate::skills::save(dir.path(), skill).unwrap().id;
    let (client, server, requests) = recording_model(vec![answer("un"), answer("deux")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Premier"));
    let mut host = TestHost::new(true);
    host.skills = vec![id];
    let typed = "/build-and-replace vite";
    *host.inbox.lock().unwrap() = [vec![], vec![Message::user(typed)]].into();
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.abort();

    let requests = requests.lock().unwrap();
    let sent = requests[1]["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
    assert!(
        sent.contains("Compile puis remplace.") && sent.contains("Demande : vite"),
        "{sent}"
    );
    // The conversation keeps what was typed.
    assert_eq!(session.messages[2].content.as_deref(), Some(typed));
}

#[tokio::test]
async fn a_message_written_during_the_answer_is_answered_in_the_same_run() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) = recording_model(vec![answer("un"), answer("deux")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Premier"));
    let host = TestHost::new(true);
    *host.inbox.lock().unwrap() = [vec![], vec![Message::user("Second")]].into();
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.abort();

    let said: Vec<_> = session
        .messages
        .iter()
        .filter_map(|m| m.content.as_deref())
        .collect();
    assert_eq!(said, ["Premier", "un", "Second", "deux"]);
    assert_eq!(requests.lock().unwrap().len(), 2);
    let finished = host
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| matches!(event, AgentEvent::RunFinished { .. }))
        .count();
    assert_eq!(finished, 1);
}

#[tokio::test]
async fn a_sub_agent_leaves_the_user_messages_to_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let client = ChatClient::from_url("http://127.0.0.1:9".into(), reqwest::Client::new());
    let host = TestHost::new(true);
    *host.inbox.lock().unwrap() = [vec![Message::user("Pour le parent")]].into();
    let mut session = Session::new(None);
    let mut sub = Run::new(
        &host,
        &client,
        &cfg,
        dir.path(),
        dir.path(),
        Mode::SubAgent,
        Default::default(),
    );
    assert!(!sub.take_user_messages(&mut session).await);
    let mut parent = Run::new(
        &host,
        &client,
        &cfg,
        dir.path(),
        dir.path(),
        Mode::Normal,
        Default::default(),
    );
    assert!(parent.take_user_messages(&mut session).await);
    assert_eq!(
        session.messages[0].content.as_deref(),
        Some("Pour le parent")
    );
}

#[tokio::test]
async fn calls_of_a_metered_client_are_counted_for_its_connection() {
    let dir = tempfile::tempdir().unwrap();
    let counted = r#"data: {"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":8,"total_tokens":128,"prompt_cache_hit_tokens":100}}"#;
    let (client, server) = mock_model(vec![
        tool_call("list_dir", json!({"path": "."})),
        format!(
            "data: {}\n\n{counted}\n\ndata: [DONE]",
            json!({"choices": [{"delta": {"content": "fini"}}]})
        ),
    ])
    .await;
    let client = client
        .with_model(Some("flash".into()))
        .with_meter(crate::llm::Meter {
            data_dir: dir.path().to_path_buf(),
            profile: "p1".into(),
            session: Some("s1".into()),
        });
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Liste"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.abort();

    // Two calls to the model: the tool call, sent without a count, then the answer.
    let usage = crate::usage::summary(dir.path(), "p1");
    assert_eq!(usage.models[0].model, "flash");
    assert_eq!(
        usage.models[0].total,
        crate::usage::Counters {
            requests: 2,
            input: 20,
            cached: 100,
            output: 8
        }
    );
    assert!(crate::usage::session_cost(dir.path(), "s1").counted);
}

fn limit(scope: &str, alert: f64, stop: f64) -> crate::config::SpendLimit {
    crate::config::SpendLimit {
        scope: scope.into(),
        unit: "tokens".into(),
        alert,
        stop,
    }
}

fn counted(body: String, tokens: u64) -> String {
    let usage = json!({"choices": [], "usage": {"prompt_tokens": tokens, "completion_tokens": 0, "total_tokens": tokens}});
    body.replace("data: [DONE]", &format!("data: {usage}\n\ndata: [DONE]"))
}

fn warnings(host: &TestHost) -> Vec<String> {
    let events = host.events.lock().unwrap();
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::Warning { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_limit_warns_then_ends_the_run_and_refuses_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) = recording_model(vec![
        counted(tool_call("list_dir", json!({"path": "."})), 60),
        counted(tool_call("list_dir", json!({"path": "..", "depth": 1})), 60),
        counted(answer("voilà"), 60),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.limits = vec![limit("conversation", 50.0, 100.0)];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Liste"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    let told = warnings(&host);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].starts_with("Alerte : cette conversation a utilisé 60 tokens sur 50"));
    assert!(told[1].starts_with("Limite atteinte"));
    assert!(requests.lock().unwrap()[2]
        .to_string()
        .contains("Dernière étape"));
    assert!(host.events.lock().unwrap().iter().any(|event| matches!(
        event,
        AgentEvent::RunFinished {
            stop: "limit",
            steps: 3,
            ..
        }
    )));
    server.abort();

    session.messages.push(Message::user("Encore"));
    let refused = run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path()).await;
    assert!(matches!(refused, Err(AgentError::Limit(_))));
}

#[tokio::test]
async fn the_limit_of_a_sub_agent_leaves_its_parent_at_work() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![
        tool_call("delegate", json!({"task": "cherche"})),
        counted(tool_call("list_dir", json!({"path": "."})), 90),
        answer("trouvé en partie"),
        counted(answer("fini"), 10),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.limits = vec![limit("subagent", 0.0, 80.0)];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Cherche"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.abort();
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("fini")
    );
    assert!(warnings(&host)
        .iter()
        .any(|told| told.contains("un subagent a utilisé 90 tokens")));
}

#[tokio::test]
async fn each_call_is_written_down_sub_agents_and_failures_included() {
    let dir = tempfile::tempdir().unwrap();
    let counted = r#"data: {"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":8,"total_tokens":128,"prompt_cache_hit_tokens":100}}"#;
    let answer = |text: &str| {
        format!(
            "data: {}\n\n{counted}\n\ndata: [DONE]",
            json!({"choices": [{"delta": {"content": text}}]})
        )
    };
    let (client, server) = mock_model(vec![
        tool_call("delegate", json!({"task": "cherche", "effort": "low"})),
        answer("SECRET trouvé"),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.subagents_enabled = true;
    cfg.agent.reasoning_effort = "high".into();
    cfg.model.provider = ModelProvider::Api;
    cfg.model.active_profile = "p".into();
    cfg.model.profiles = vec![crate::config::ApiProfile {
        id: "p".into(),
        name: "Service".into(),
        base_url: "https://service.example/v1".into(),
        model: "flash".into(),
        context_window: 64_000,
        ..Default::default()
    }];
    let client = client.with_log(CallLog::new(&cfg, dir.path(), "conv", "main"));
    let mut session = Session::new(None);
    session.id = "conv".into();
    session.messages.push(Message::user("SECRET"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.abort();
    // Nobody listens there.
    let gone = ChatClient::from_url("http://127.0.0.1:9".into(), reqwest::Client::new())
        .with_log(CallLog::new(&cfg, dir.path(), "conv", "main"));
    let params = ChatParams {
        temperature: 0.0,
        top_p: 1.0,
        max_tokens: 1,
        reasoning_effort: "high".into(),
        grammar: None,
    };
    assert!(gone.complete(&[], &[], &params).await.is_err());

    let file = std::fs::read_dir(dir.path().join("calls"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let text = std::fs::read_to_string(file).unwrap();
    assert!(!text.contains("SECRET"));
    let lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let seen: Vec<_> = lines
        .iter()
        .map(|line| {
            (
                line["origin"].as_str().unwrap(),
                line["effort"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("main", "high"),
            ("subagent", "low"),
            ("main", "high"),
            ("auxiliary", "high")
        ]
    );
    assert!(lines.iter().all(|line| line["session"] == "conv"
        && line["model"] == "flash"
        && line["provider"] == "Service"));
    assert!(lines
        .iter()
        .all(|line| line["workspace"] == cfg.agent.workspace.as_str() && line["local"] == false));
    assert_eq!(
        (
            &lines[1]["input"],
            &lines[1]["cache_read"],
            &lines[1]["output"]
        ),
        (&json!(20), &json!(100), &json!(8))
    );
    assert!(lines[1]["first_token_ms"].is_u64());
    assert_eq!(lines[3]["error"], "connection");
}

/// Le journal reçoit le choix fait, et seulement s'il a été proposé.
#[tokio::test]
async fn an_approval_logs_only_an_offered_choice() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let client = ChatClient::from_url("http://127.0.0.1:9".into(), reqwest::Client::new());
    let choices = vec![
        Choice {
            value: "DENY_ONCE".into(),
            label: "Refuser".into(),
        },
        Choice {
            value: "ALLOW_ONCE".into(),
            label: "Autoriser une fois".into(),
        },
    ];
    for (pick, expected) in [("DENY_ONCE", Some("DENY_ONCE")), ("PAS_PROPOSE", None)] {
        let mut host = TestHost::new(true);
        host.pick = Some(pick);
        let run = Run::new(
            &host,
            &client,
            &cfg,
            dir.path(),
            dir.path(),
            Mode::Normal,
            Default::default(),
        );
        let request = ApprovalRequest {
            session_id: "s".into(),
            call_id: "c".into(),
            name: "mcp__agenda__envoyer".into(),
            args: json!({}),
            risk: Risk::Write,
            summary: "Envoyer".into(),
            reason: "Le serveur demande ton accord.".into(),
            always: None,
        };
        let answer = run.ask(request, choices.clone()).await;
        assert_eq!(answer.as_deref(), expected);
        let events = host.events.lock().unwrap();
        let resolved = events.iter().find_map(|event| match event {
            AgentEvent::ApprovalResolved {
                allowed, choice, ..
            } => Some((*allowed, choice.clone())),
            _ => None,
        });
        assert_eq!(
            resolved,
            Some((expected.is_some(), expected.map(str::to_string)))
        );
    }
}

#[test]
fn approval_policy_respects_risk() {
    let call = |why: Option<&str>| crate::tools::Assessment {
        risk: Risk::Read,
        summary: String::new(),
        invalid: None,
        why: why.map(str::to_string),
    };
    for (mode, alone, with_a_reason) in [
        (ApprovalMode::AlwaysAsk, true, true),
        (ApprovalMode::AutoSafe, false, true),
        (ApprovalMode::AutoAll, false, false),
    ] {
        assert_eq!(should_ask(mode, &call(None)), alone, "{mode:?}");
        assert_eq!(
            should_ask(mode, &call(Some("elle supprime"))),
            with_a_reason,
            "{mode:?}"
        );
    }
}

#[test]
fn parses_tool_arguments() {
    assert_eq!(parse_tool_args("").unwrap(), json!({}));
    assert_eq!(parse_tool_args("{\"a\":1}").unwrap()["a"], 1);
    assert!(parse_tool_args("{oops").is_err());
}

#[test]
fn envelope_becomes_a_call_or_an_answer() {
    let mut turn = AssistantTurn {
        content: Some(r#"{"tool": "read_file", "arguments": {"path": "a.txt"}}"#.into()),
        ..Default::default()
    };
    apply_envelope(&mut turn, 3).unwrap();
    assert_eq!(turn.content, None);
    assert_eq!(turn.tool_calls[0].id, "s3_json_0");
    assert_eq!(turn.tool_calls[0].function.name, "read_file");
    assert_eq!(
        parse_tool_args(&turn.tool_calls[0].function.arguments).unwrap()["path"],
        "a.txt"
    );

    let mut turn = AssistantTurn {
        content: Some(r#"{"answer": "fini"}"#.into()),
        ..Default::default()
    };
    apply_envelope(&mut turn, 1).unwrap();
    assert_eq!(turn.content.as_deref(), Some("fini"));
    assert!(turn.tool_calls.is_empty());

    let mut turn = AssistantTurn {
        content: Some("du texte libre".into()),
        ..Default::default()
    };
    assert!(matches!(
        apply_envelope(&mut turn, 1),
        Err(AgentError::Llm(LlmError::Parse(_)))
    ));
}

#[test]
fn repeat_policy_caches_reads_and_counts_writes() {
    let mut seen = HashMap::new();
    seen.insert("read|{}".to_string(), ToolResult::error("x"));
    let mut mutations = HashMap::new();
    mutations.insert("write|{}".to_string(), MAX_REPEATS);
    let policy = |signature, cacheable, mutates| {
        repeat_policy(&seen, &mutations, signature, cacheable, mutates)
    };
    assert!(matches!(policy("read|{}", true, false), Repeat::Cached(_)));
    assert!(matches!(policy("read|{}", false, false), Repeat::Fresh));
    assert!(matches!(
        policy("write|{}", true, true),
        Repeat::Refused(MAX_REPEATS)
    ));
    assert!(matches!(policy("write|{}", true, false), Repeat::Fresh));
    assert!(matches!(policy("other|{}", true, true), Repeat::Fresh));
    let noted = with_repeat_note(&seen["read|{}"]);
    assert!(noted.is_error);
    assert!(noted.content.contains("Appel identique"));
}

/// The fake MCP server needs Python: skipped locally without it, an error in CI.
fn mcp_server(dir: &Path, name: &str) -> Option<crate::config::McpServer> {
    let server = crate::mcp::tests::fake_server(dir, name);
    assert!(
        server.is_some() || std::env::var_os("CI").is_none(),
        "Python requis en CI pour les tests MCP"
    );
    server
}

/// Installed, enabled, then used by the loop: its skill and its server.
#[tokio::test]
async fn a_plugin_serves_its_skill_and_its_tools() {
    let dir = tempfile::tempdir().unwrap();
    let Some(mcp) = mcp_server(dir.path(), "calc") else {
        return;
    };
    let source = dir.path().join("source");
    std::fs::create_dir_all(source.join("skills/somme")).unwrap();
    std::fs::write(
        source.join("skills/somme/SKILL.md"),
        "---\nname: somme\ndescription: Additionner\n---\nUtilise add.",
    )
    .unwrap();
    let servers =
        json!({"mcpServers": {"calc": {"command": mcp.command, "args": mcp.args, "env": mcp.env}}});
    std::fs::write(source.join(".mcp.json"), servers.to_string()).unwrap();
    std::fs::create_dir(source.join(".claude-plugin")).unwrap();
    std::fs::write(
        source.join(".claude-plugin/plugin.json"),
        r#"{"name": "maths"}"#,
    )
    .unwrap();
    crate::plugins::install(dir.path(), &source.display().to_string())
        .await
        .unwrap();

    let (client, server, requests) = recording_model(vec![
        tool_call("load_skill", json!({"name": "maths:somme"})),
        tool_call("mcp__maths-calc__add", json!({"a": 2, "b": 3})),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.plugins = vec![crate::plugins::PluginSettings {
        name: "maths".into(),
        enabled: true,
        ..Default::default()
    }];
    assert!(crate::plugins::apply(&mut cfg, dir.path()).is_empty());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Additionne"));
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    crate::mcp::stop("maths-calc");

    let outputs = tool_outputs(&session);
    assert!(outputs[0].contains("Utilise add."), "{}", outputs[0]);
    assert!(outputs[1].contains('5'), "{}", outputs[1]);
    assert!(requests.lock().unwrap()[0]["messages"][0]
        .to_string()
        .contains("maths:somme : Additionner"));
}

/// outline, edit_file with edits and an MCP tool, driven by the loop as a
/// model would call them.
#[tokio::test]
async fn new_tools_run_through_the_agent_loop() {
    let dir = tempfile::tempdir().unwrap();
    let Some(mcp) = mcp_server(dir.path(), "calc-agent") else {
        return;
    };
    std::fs::write(
        dir.path().join("a.rs"),
        "fn main() {\n    let x = 1;\n    let y = 2;\n}\n",
    )
    .unwrap();
    let (client, server, requests) = recording_model(vec![
        tool_call("outline", json!({"path": "a.rs"})),
        tool_call(
            "edit_file",
            json!({"path": "a.rs", "edits": [
                {"old_string": "x = 1", "new_string": "x = 10"},
                {"old_string": "y = 2", "new_string": "y = 20"}
            ]}),
        ),
        tool_call("mcp__calc-agent__add", json!({"a": 2, "b": 3})),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.tools.mcp_servers = vec![mcp];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Travaille"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    crate::mcp::stop("calc-agent");

    let outputs = tool_outputs(&session);
    assert!(outputs[0].contains("1: fn main()"), "{}", outputs[0]);
    assert!(outputs[1].contains("\"replacements\":2"), "{}", outputs[1]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.rs")).unwrap(),
        "fn main() {\n    let x = 10;\n    let y = 20;\n}\n"
    );
    assert!(outputs[2].contains("\"content\":\"5\""), "{}", outputs[2]);

    let requests = requests.lock().unwrap();
    let offered = requests[0]["tools"].to_string();
    for name in ["outline", "mcp__calc-agent__add", "mcp__calc-agent__fail"] {
        assert!(offered.contains(name), "{name} absent de {offered}");
    }
}

/// view_image with a vision model, no MCP or Python needed.
#[tokio::test]
async fn viewed_image_travels_with_the_next_request() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("logo.png"), b"\x89PNG fake").unwrap();
    let (client, server, requests) = recording_model(vec![
        tool_call("view_image", json!({"path": "logo.png"})),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.server.mmproj = "mmproj.gguf".into();
    let mut session = Session::new(None);
    session.messages.push(Message::user("Regarde"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    assert!(outputs[0].contains("image_id"), "{}", outputs[0]);

    let requests = requests.lock().unwrap();
    assert!(requests[0]["tools"].to_string().contains("\"view_image\""));
    // The image travels with the request that follows view_image.
    let last = requests.last().unwrap()["messages"].as_array().unwrap();
    let image = last.last().unwrap();
    assert_eq!(image["role"], "user");
    assert!(image["content"][1]["image_url"]["url"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png;base64,"));
    assert!(!requests[0].to_string().contains("image_url"));
}

#[tokio::test]
async fn plan_mode_allows_only_read_only_mcp_tools() {
    let dir = tempfile::tempdir().unwrap();
    let Some(mcp) = mcp_server(dir.path(), "calc-plan") else {
        return;
    };
    let (client, server) = mock_model(vec![
        tool_call("mcp__calc-plan__fail", json!({})),
        tool_call("mcp__calc-plan__add", json!({"a": 1, "b": 1})),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.tools.mcp_servers = vec![mcp];
    cfg.agent.plan_mode = true;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Prévois"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    crate::mcp::stop("calc-plan");
    let outputs = tool_outputs(&session);
    assert!(outputs[0].contains("mode plan"), "{}", outputs[0]);
    assert!(outputs[1].contains("\"content\":\"2\""), "{}", outputs[1]);
    // Without a vision model, view_image is not offered.
    assert!(
        !ToolRegistry::definitions(&ToolContext::from_config(&cfg, dir.path(), dir.path()))
            .iter()
            .any(|tool| tool["function"]["name"] == "view_image")
    );
}

#[tokio::test]
async fn runs_a_tool_then_answers() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "bonjour").unwrap();
    let (client, server) = mock_model(vec![
        tool_call("read_file", json!({"path": "notes.txt"})),
        answer("Le contenu est bon."),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis notes.txt"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert!(tool_outputs(&session)[0].contains("bonjour"));
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("Le contenu est bon.")
    );
}

#[tokio::test]
async fn a_rare_tool_gives_its_manual_then_runs() {
    let dir = tempfile::tempdir().unwrap();
    let host = TestHost::new(true);
    let mut session = Session::new(None);
    session.messages.push(Message::user("Crée deux dossiers"));
    let use_tool = |args: Value| tool_call("use_tool", args);
    let (client, server, requests) = recording_model(vec![
        use_tool(json!({"name": "make_dir"})),
        use_tool(json!({"name": "make_dir", "arguments": {"path": "a"}})),
        // Straight to the tool: accepted, and a mistake brings the manual.
        tool_call("make_dir", json!({"path": "b"})),
        use_tool(json!({"name": "make_dir", "arguments": {"chemin": "c"}})),
        use_tool(json!({"name": "inconnu"})),
        answer("Fait."),
    ])
    .await;
    run_agent(
        &host,
        &client,
        &config(dir.path()),
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();

    let outputs = tool_outputs(&session);
    assert!(
        outputs[0].contains("\"arguments\"") && outputs[0].contains("path"),
        "{}",
        outputs[0]
    );
    assert!(dir.path().join("a").is_dir() && dir.path().join("b").is_dir());
    assert!(outputs[3].contains("Mode d'emploi"), "{}", outputs[3]);
    assert!(
        outputs[4].contains("n'est pas dans la liste"),
        "{}",
        outputs[4]
    );
    // The user sees, and approves, the real tool.
    let tools: Vec<Value> = session
        .messages
        .iter()
        .filter(|m| m.role == "tool")
        .filter_map(|m| m.meta.as_ref())
        .map(|meta| meta["tool"].clone())
        .collect();
    assert_eq!(tools[1], "make_dir");
    // The list never changes, and each result carries the name its call had.
    let requests = requests.lock().unwrap();
    assert!(requests
        .iter()
        .all(|request| request["tools"] == requests[0]["tools"]));
    assert!(!requests[0]["tools"]
        .to_string()
        .contains("\"name\":\"make_dir\""));
    let results: Vec<&Value> = requests[5]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| &m["name"])
        .collect();
    assert_eq!(
        results,
        ["use_tool", "use_tool", "make_dir", "use_tool", "use_tool"]
    );
}

#[tokio::test]
async fn a_manual_asked_for_again_and_again_ends_the_tools() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(None);
    session.messages.push(Message::user("Annule"));
    let ask = || tool_call("use_tool", json!({"name": "undo_last"}));
    let (client, server, requests) = recording_model(vec![
        ask(),
        ask(),
        ask(),
        ask(),
        ask(),
        answer("Rien à annuler."),
    ])
    .await;
    run_agent(
        &TestHost::new(true),
        &client,
        &config(dir.path()),
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    let requests = requests.lock().unwrap();
    assert!(!told_to_answer(&requests[4]) && told_to_answer(&requests[5]));
}

#[tokio::test]
async fn a_write_invalidates_cached_reads() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "avant").unwrap();
    let read = || tool_call("read_file", json!({"path": "a.txt"}));
    let (client, server) = mock_model(vec![
        read(),
        tool_call("write_file", json!({"path": "a.txt", "content": "après"})),
        read(),
        answer("fait"),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Remplace le contenu"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    assert!(outputs[0].contains("avant"));
    assert!(outputs[2].contains("après"), "{}", outputs[2]);
    assert!(!outputs[2].contains("déjà fait"));
}

/// Stop while the first of two calls waits for approval: both calls
/// still get a result, so the next request stays valid.
#[tokio::test]
async fn cancelling_mid_turn_answers_every_call() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![tool_calls(&[
        ("write_file", json!({"path": "a.txt", "content": "x"})),
        ("write_file", json!({"path": "b.txt", "content": "y"})),
    ])])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AlwaysAsk;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris deux fichiers"));
    let mut host = TestHost::new(true);
    host.cancel_on_ask = true;
    let outcome = run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path()).await;
    server.await.unwrap();
    assert!(matches!(outcome, Err(AgentError::Cancelled)));
    let calls = session.messages[1].tool_calls.clone().unwrap();
    assert_eq!(calls.len(), 2);
    let results: Vec<&Message> = session.messages[2..].iter().collect();
    assert_eq!(results.len(), 2);
    for (call, result) in calls.iter().zip(results) {
        assert_eq!(result.tool_call_id.as_deref(), Some(call.id.as_str()));
        assert!(result.content.as_deref().unwrap().contains("annulé"));
    }
    assert!(!dir.path().join("a.txt").exists());
}

/// write a, write b, write a... is progress, not a loop.
#[tokio::test]
async fn alternating_writes_are_not_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let a = || tool_call("write_file", json!({"path": "a.txt", "content": "x"}));
    let b = || tool_call("write_file", json!({"path": "b.txt", "content": "y"}));
    let (client, server) = mock_model(vec![a(), b(), a(), b(), a(), answer("fait")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    assert_eq!(outputs.len(), 5);
    assert!(
        outputs.iter().all(|o| !o.contains("déjà été exécuté")),
        "{outputs:?}"
    );
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("fait")
    );
}

/// The same write three times in a row is still refused.
#[tokio::test]
async fn back_to_back_identical_writes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let a = || tool_call("write_file", json!({"path": "a.txt", "content": "x"}));
    let (client, server) = mock_model(vec![a(), a(), a(), answer("fait")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert!(tool_outputs(&session)[2].contains("déjà été exécuté"));
}

/// Polling a background command is never answered from the cache.
#[tokio::test]
async fn command_status_is_never_cached() {
    let dir = tempfile::tempdir().unwrap();
    let poll = || tool_call("command_status", json!({}));
    let (client, server) = mock_model(vec![poll(), poll(), poll(), answer("fini")]).await;
    let mut cfg = config(dir.path());
    cfg.agent.shell_enabled = true;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Suis la commande"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    assert_eq!(outputs.len(), 3);
    assert!(
        outputs.iter().all(|o| !o.contains("déjà fait")),
        "{outputs:?}"
    );
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("fini")
    );
}

#[tokio::test]
async fn plan_mode_refuses_writes() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![
        tool_call("write_file", json!({"path": "a.txt", "content": "x"})),
        answer("Voici le plan."),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.plan_mode = true;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Crée a.txt"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert!(tool_outputs(&session)[0].contains("mode plan"));
    assert!(!dir.path().join("a.txt").exists());
}

#[tokio::test]
async fn delegate_returns_the_sub_agent_answer() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![
        tool_call("delegate", json!({"task": "Compte les fichiers"})),
        answer("Il y a 42 fichiers."),
        answer("Le sous-agent en compte 42."),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session
        .messages
        .push(Message::user("Combien de fichiers ?"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert!(tool_outputs(&session)[0].contains("Il y a 42 fichiers."));
    // The sub-agent conversation stays out of the parent session.
    assert_eq!(session.messages.len(), 4);
}

/// An empty answer is asked again once, then said.
#[tokio::test]
async fn an_empty_answer_is_never_silent() {
    for second in ["Me voilà.", ""] {
        let dir = tempfile::tempdir().unwrap();
        // It only thinks: a wholly empty reply is already an error.
        let thought = format!(
            "data: {}\n\ndata: [DONE]",
            json!({"choices": [{"delta": {"reasoning_content": "Hmm", "content": second}}]})
        );
        let (client, server) = mock_model(vec![
            if second.is_empty() {
                thought.clone()
            } else {
                thought.replace(second, "")
            },
            thought,
        ])
        .await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Allo ?"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let told = host
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, AgentEvent::Error { .. }));
        assert_eq!(told, second.is_empty());
    }
}

/// Sub-agents asked together work together. Each tells what it does under
/// its own call, and its actions stay with its result.
#[tokio::test]
async fn sub_agents_asked_together_work_side_by_side() {
    for (online, write) in [(true, false), (true, true), (false, false)] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "texte").unwrap();
        let read = || tool_call("read_file", json!({"path": "a.txt"}));
        let done = || answer("Vu.");
        let missions = tool_calls(&[
            ("delegate", json!({"task": "Un", "write": write})),
            ("delegate", json!({"task": "Deux", "write": write})),
        ]);
        // One after the other, each reads then concludes; together, both read first.
        let bodies = if online {
            [read(), read(), done(), done()]
        } else {
            [read(), done(), read(), done()]
        };
        let bodies = std::iter::once(missions)
            .chain(bodies)
            .chain([answer("fini")])
            .collect();
        let (client, server) = mock_model(bodies).await;
        let mut cfg = config(dir.path());
        if online {
            cfg.model.provider = ModelProvider::Api;
            cfg.model.active_profile = "p".into();
            cfg.model.profiles = vec![crate::config::ApiProfile {
                id: "p".into(),
                base_url: "https://service.example/v1".into(),
                model: "flash".into(),
                context_window: 64_000,
                ..Default::default()
            }];
        }
        let mut session = Session::new(None);
        session.messages.push(Message::user("Délègue"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.abort();

        let events = host.events.lock().unwrap();
        let mut started = HashSet::new();
        let mut together = 0;
        for event in events.iter() {
            match event {
                AgentEvent::SubAgent { call_id, .. } => {
                    started.insert(call_id.clone());
                    together = together.max(started.len());
                }
                AgentEvent::SubAgentEnded {
                    call_id,
                    ok,
                    answer,
                    ..
                } => {
                    assert!(*ok && answer == "Vu.");
                    assert!(started.remove(call_id));
                }
                _ => {}
            }
        }
        assert_eq!(together, if online { 2 } else { 1 });
        let results: Vec<_> = session
            .messages
            .iter()
            .filter(|message| message.role == "tool")
            .collect();
        assert_eq!(results.len(), 2);
        for result in results {
            let steps = &result.meta.as_ref().unwrap()["agent"]["steps"];
            assert_eq!(steps.as_array().unwrap().len(), 1);
            assert_eq!(
                (&steps[0]["risk"], &steps[0]["is_error"]),
                (&json!("read"), &json!(false))
            );
            assert!(!result.content.as_deref().unwrap().contains("steps"));
        }
    }
}

/// Reads asked together start together, and their results keep the order
/// of the calls; the write in the middle runs alone, at its place.
#[tokio::test]
async fn independent_reads_run_at_the_same_time() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.txt"] {
        std::fs::write(dir.path().join(name), format!("texte de {name}")).unwrap();
    }
    let (client, server) = mock_model(vec![
        tool_calls(&[
            ("read_file", json!({"path": "a.txt"})),
            ("read_file", json!({"path": "b.txt"})),
            ("read_file", json!({"path": "a.txt"})),
            ("write_file", json!({"path": "a.txt", "content": "nouveau"})),
            ("read_file", json!({"path": "a.txt"})),
            ("read_file", json!({"path": "absent.txt"})),
        ]),
        answer("fini"),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    for (output, expected) in outputs.iter().zip([
        "texte de a",
        "texte de b",
        "texte de a",
        "a.txt",
        "nouveau",
        "error",
    ]) {
        assert!(output.contains(expected), "{expected} : {output}");
    }
    assert_eq!(outputs.len(), 6);
    let events = host.events.lock().unwrap();
    let order: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolStarted { .. } => Some('('),
            AgentEvent::ToolFinished { .. } => Some(')'),
            _ => None,
        })
        .collect();
    // The third read is answered by the first, without starting.
    assert_eq!(order, "(()))()(())");
}

/// Here a sub-agent writes, so that the rules are seen to reach it too.
#[tokio::test]
async fn an_always_allowed_tool_no_longer_asks() {
    for (mode, asked) in [(ApprovalMode::AutoSafe, 0), (ApprovalMode::AlwaysAsk, 2)] {
        let dir = tempfile::tempdir().unwrap();
        let (client, server) = mock_model(vec![
            tool_call("delegate", json!({"task": "Écris a.txt", "write": true})),
            tool_call("write_file", json!({"path": "a.txt", "content": "x"})),
            answer("Écrit."),
            answer("fini"),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.agent.approval_mode = mode;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Délègue"));
        let mut host = TestHost::new(true);
        host.rules = vec![AllowRule {
            tool: "write_file".into(),
            ..Default::default()
        }];
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert!(dir.path().join("a.txt").exists());
        let events = host.events.lock().unwrap();
        let offers: Vec<bool> = events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::ApprovalRequest { always, .. } => Some(always.is_some()),
                _ => None,
            })
            .collect();
        assert_eq!(offers, vec![false; asked]);
    }
}

#[tokio::test]
async fn a_failing_hook_reaches_the_model_after_the_change_and_at_the_end() {
    use crate::config::{Hook, HookWhen};
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![
        tool_call("write_file", json!({"path": "a.txt", "content": "x"})),
        answer("fini"),
        answer("rien à voir"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.sandbox_enabled = false;
    let hook = |command: &str, when| Hook {
        command: command.into(),
        files: vec!["*.txt".into()],
        when,
    };
    cfg.agent.hooks = vec![
        hook("echo mauvais style && exit 2", HookWhen::Edit),
        hook("echo test rouge && exit 1", HookWhen::End),
    ];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris a.txt"));
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    let said = |index: usize| session.messages[index].content.clone().unwrap();
    assert!(said(2).contains("mauvais style"), "{}", said(2));
    assert_eq!(session.messages[4].role, "user");
    assert!(said(4).contains("test rouge"), "{}", said(4));
    assert_eq!(
        (said(5).as_str(), session.messages.len()),
        ("rien à voir", 6)
    );
}

#[tokio::test]
async fn a_hook_before_an_action_blocks_it_and_the_model_knows_why() {
    use crate::config::{Hook, HookWhen};
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![
        tool_call("write_file", json!({"path": "a.txt", "content": "x"})),
        answer("compris"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.sandbox_enabled = false;
    cfg.agent.hooks = vec![Hook {
        command: "echo fichier interdit && exit 2".into(),
        files: Vec::new(),
        when: HookWhen::Before,
    }];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris a.txt"));
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    let told = session.messages[2].content.as_deref().unwrap();
    assert!(told.contains("fichier interdit"), "{told}");
    assert!(!dir.path().join("a.txt").exists());
}

#[tokio::test]
async fn a_check_the_answer_claims_and_the_journal_does_not_show_is_asked_once() {
    let dir = tempfile::tempdir().unwrap();
    let run = |checked: bool, last: &'static str| {
        let path = dir.path().to_path_buf();
        async move {
            let mut bodies = vec![
                tool_call("write_file", json!({"path": "a.ts", "content": "x"})),
                answer("Les tests passent."),
            ];
            bodies.extend(checked.then(|| answer(last)));
            let (client, server) = mock_model(bodies).await;
            let mut cfg = config(&path);
            cfg.agent.check_claims = checked;
            let mut session = Session::new(None);
            session.messages.push(Message::user("Écris a.ts"));
            let host = TestHost::new(true);
            run_agent(&host, &client, &cfg, &mut session, &path, &path)
                .await
                .unwrap();
            server.await.unwrap();
            // Shown again with what it rests on, under the same id.
            let shown = host.events.lock().unwrap().iter().filter(|event| matches!(event, AgentEvent::Message { message, .. } if message.id == session.messages[3].id)).count();
            (session, shown)
        }
    };
    let state = |message: &Message| {
        message
            .meta
            .as_ref()
            .map(|meta| meta["proofs"][0]["state"].clone())
    };
    let (session, shown) = run(true, "Je n'ai pas lancé les tests.").await;
    assert_eq!((session.messages.len(), shown), (6, 2));
    assert_eq!(state(&session.messages[3]), Some(json!("missing")));
    assert!(session.messages[4]
        .content
        .as_deref()
        .unwrap()
        .contains("(« Les tests passent. »)"));
    assert_eq!(state(&session.messages[5]), None);
    // Said again: it ends, and the user sees it.
    let (session, _) = run(true, "Les tests passent.").await;
    assert_eq!(
        (session.messages.len(), state(&session.messages[5])),
        (6, Some(json!("missing")))
    );
    // Turned off, nothing is said of it.
    let (session, _) = run(false, "").await;
    assert_eq!(
        (session.messages.len(), state(&session.messages[3])),
        (4, None)
    );
}

/// After a long piece of work, what the answer leaves out is sent back once.
#[tokio::test]
async fn a_long_answer_is_read_again_next_to_the_request() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "contenu").unwrap();
    let whole = |text: &str| json!({"choices": [{"message": {"content": text}}]}).to_string();
    // Steps, what the check says, whether the agent is sent back.
    for (steps, said, back) in [
        (6, Some("- la limite : aucune valeur"), true),
        (6, Some("RAS"), false),
        (5, None, false),
    ] {
        let mut bodies: Vec<String> = (1..=steps)
            .map(|limit| tool_call("read_file", json!({"path": "a.txt", "limit": limit})))
            .collect();
        bodies.push(answer("première"));
        bodies.extend(said.map(whole));
        bodies.extend(back.then(|| answer("complète")));
        let (client, server, requests) = recording_model(bodies).await;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Quelle limite ?"));
        run_agent(
            &TestHost::new(true),
            &client,
            &config(dir.path()),
            &mut session,
            dir.path(),
            dir.path(),
        )
        .await
        .unwrap();
        server.await.unwrap();
        let last = session.messages.last().unwrap().content.as_deref();
        assert_eq!(last, Some(if back { "complète" } else { "première" }));
        let requests = requests.lock().unwrap();
        if said.is_some() {
            let check = requests[steps + 1]["messages"].to_string();
            assert!(check.contains("Quelle limite ?") && check.contains("première"));
            assert!(!offers_tools(&requests[steps + 1]));
        }
        assert_eq!(
            requests
                .last()
                .unwrap()
                .to_string()
                .contains("aucune valeur"),
            back
        );
    }
}

#[tokio::test]
async fn the_goal_keeps_the_agent_at_work_until_it_says_it_is_reached() {
    let dir = tempfile::tempdir().unwrap();
    let run = |bodies: Vec<String>| {
        let path = dir.path().to_path_buf();
        async move {
            let (client, server) = mock_model(bodies).await;
            let mut session = Session::new(None);
            session.goal = Some("les tests passent".into());
            session.messages.push(Message::user("Vas-y"));
            let host = TestHost::new(true);
            run_agent(&host, &client, &config(&path), &mut session, &path, &path)
                .await
                .unwrap();
            server.await.unwrap();
            let warned = host
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| matches!(event, AgentEvent::Warning { .. }))
                .count();
            (session, warned)
        }
    };
    let (session, warned) = run(vec![
        answer("Je commence."),
        answer("Vérifié.\nObjectif atteint"),
    ])
    .await;
    assert!(session.messages[2]
        .content
        .as_deref()
        .unwrap()
        .contains("les tests passent"));
    assert_eq!((session.goal, warned), (None, 0));
    // Words without acts end it, and the goal stays.
    let (session, warned) = run(["a", "b", "c", "d"].map(answer).to_vec()).await;
    assert_eq!((session.goal.is_some(), warned), (true, 1));
    let (session, warned) = run(vec![answer("Objectif bloqué : il manque la clé")]).await;
    assert_eq!((session.messages.len(), warned), (2, 1));
}

#[tokio::test]
async fn a_background_command_wakes_the_agent_that_asked_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![
        tool_call(
            "run_command",
            json!({"command": "sleep 5; echo coucou", "background": true, "notify": true}),
        ),
        answer("J'attends."),
        answer("Fini."),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.shell_enabled = true;
    cfg.agent.sandbox_enabled = false;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lance"));
    let host = TestHost::new(true);
    let run = run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path());
    let ended = tokio::time::timeout(Duration::from_secs(20), run).await;
    assert!(ended.is_ok(), "{:#?}", session.messages);
    server.abort();
    let told = session
        .messages
        .iter()
        .filter(|message| message.role == "user")
        .nth(1)
        .unwrap();
    assert!(
        told.content.as_deref().unwrap().contains("coucou"),
        "{told:?}"
    );
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("Fini.")
    );
}

#[tokio::test]
async fn a_background_sub_agent_of_the_user_reports_when_it_ends() {
    let dir = tempfile::tempdir().unwrap();
    // The order of the two requests in between is free: both get the same words.
    let (client, server, requests) = recording_model(vec![
        tool_call(
            "delegate",
            json!({"task": "Relis", "agent": "Relecteur", "background": true, "write": true}),
        ),
        answer("même texte"),
        answer("même texte"),
        answer("Fini."),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.subagents_enabled = true;
    cfg.agent.custom_agents = vec![crate::config::CustomAgent {
        name: "Relecteur".into(),
        description: "relire".into(),
        prompt: "Tu es sévère.".into(),
        effort: "low".into(),
        ..Default::default()
    }];
    cfg.model.provider = ModelProvider::Api;
    cfg.model.profiles = vec![crate::config::ApiProfile {
        id: "p".into(),
        base_url: "https://service.invalid/v1".into(),
        model: "m".into(),
        context_window: 64_000,
        ..Default::default()
    }];
    cfg.model.active_profile = "p".into();
    let host = TestHost::new(true);
    let mut session = Session::new(None);
    session.messages.push(Message::user("Fais relire"));
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let call = &session.messages[2];
    assert!(call.content.as_deref().unwrap().contains("arrière-plan"));
    let meta = call.meta.as_ref().unwrap();
    // The rights are those of the settings, whatever the call says.
    assert_eq!(
        (&meta["args"]["write"], &meta["agent"]["effort"]),
        (&json!(false), &json!("low"))
    );
    let told = session
        .messages
        .iter()
        .filter(|message| message.role == "user")
        .nth(1)
        .unwrap();
    assert!(
        told.content.as_deref().unwrap().contains("a terminé"),
        "{told:?}"
    );
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("Fini.")
    );
    assert!(requests
        .lock()
        .unwrap()
        .iter()
        .any(|request| request["messages"].to_string().contains("Tu es sévère.")));
}

async fn ask_user_answers(host: TestHost) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![
        tool_call(
            "ask_user",
            json!({"question": "Quel format ?", "options": ["Word", "PDF"]}),
        ),
        tool_call(
            "ask_user",
            json!({"question": "Seul ?", "options": ["Oui"]}),
        ),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    // The question is not itself submitted for approval.
    cfg.agent.approval_mode = ApprovalMode::AlwaysAsk;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Exporte"));
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let asked = host
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| matches!(event, AgentEvent::ApprovalRequest { .. }))
        .count();
    assert_eq!(asked, 1);
    tool_outputs(&session)
}

#[tokio::test]
async fn a_question_gets_the_answer_clicked_or_written() {
    for pick in ["PDF", "Plutôt du Markdown"] {
        let outputs = ask_user_answers(TestHost {
            pick: Some(pick),
            ..TestHost::new(true)
        })
        .await;
        assert!(
            outputs[0].contains(&format!("\"answer\":\"{pick}\"")),
            "{}",
            outputs[0]
        );
        assert!(outputs[1].contains("options"), "{}", outputs[1]);
    }
    let outputs = ask_user_answers(TestHost::new(false)).await;
    assert!(outputs[0].contains("n'a pas répondu"), "{}", outputs[0]);
}

/// A sub-agent allowed to write shows its approvals in the conversation
/// of its parent, and the parent sees the files it changed.
#[tokio::test]
async fn a_sub_agent_writes_with_the_approval_of_the_user() {
    for (allow, write) in [(true, true), (false, true), (true, false)] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "avant").unwrap();
        let (client, server) = mock_model(vec![
            tool_call("read_file", json!({"path": "a.txt"})),
            tool_call("delegate", json!({"task": "Écris a.txt", "write": write})),
            tool_call("write_file", json!({"path": "a.txt", "content": "après"})),
            answer("Mission finie."),
            tool_call("read_file", json!({"path": "a.txt"})),
            answer("fini"),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.agent.approval_mode = ApprovalMode::AutoSafe;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Délègue"));
        let host = TestHost::new(allow);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let written = allow && write;
        let outputs = tool_outputs(&session);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap() == "après",
            written
        );
        assert_eq!(
            outputs[1].contains("\"changes\""),
            written,
            "{}",
            outputs[1]
        );
        // Read again after the change, not served from before it.
        assert!(
            outputs[2].contains(if written { "après" } else { "avant" }),
            "{}",
            outputs[2]
        );
        let asked: Vec<String> = host
            .events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                AgentEvent::ApprovalRequest { session_id, .. } => Some(session_id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            asked,
            if write {
                vec![session.id.clone()]
            } else {
                vec![]
            }
        );
    }
}

#[tokio::test]
async fn a_sub_agent_may_use_the_mcp_servers() {
    let dir = tempfile::tempdir().unwrap();
    let Some(mcp) = mcp_server(dir.path(), "calc-sub") else {
        return;
    };
    let (client, server, requests) = recording_model(vec![
        tool_call("delegate", json!({"task": "Additionne"})),
        tool_call("mcp__calc-sub__add", json!({"a": 20, "b": 22})),
        answer("Cela fait 42."),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.tools.mcp_servers = vec![mcp];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Délègue"));
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    crate::mcp::stop("calc-sub");
    let requests = requests.lock().unwrap();
    assert!(
        requests[2]["messages"].to_string().contains("42"),
        "{}",
        requests[2]["messages"]
    );
    // It has nobody to question, and no sub-agent of its own.
    let offered = requests[1]["tools"].to_string();
    assert!(
        offered.contains("calc-sub")
            && !offered.contains("\"ask_user\"")
            && !offered.contains("\"delegate\"")
    );
}

/// The model learns at once that its change broke the file.
#[tokio::test]
async fn a_change_that_breaks_a_file_says_so() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.json"), "{\"a\": 1}").unwrap();
    let (client, server) = mock_model(vec![
        tool_call(
            "edit_file",
            json!({"path": "a.json", "old_string": "1}", "new_string": "1,}"}),
        ),
        tool_call(
            "edit_file",
            json!({"path": "a.json", "old_string": "1,}", "new_string": "2}"}),
        ),
        answer("fini"),
    ])
    .await;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Modifie"));
    run_agent(
        &TestHost::new(true),
        &client,
        &config(dir.path()),
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    assert!(
        outputs[0].contains("JSON invalide") && outputs[0].contains("\"ok\":true"),
        "{}",
        outputs[0]
    );
    assert!(!outputs[1].contains("problems"), "{}", outputs[1]);
}

#[tokio::test]
async fn the_model_chooses_the_model_and_the_effort_of_its_sub_agent() {
    let dir = tempfile::tempdir().unwrap();
    let catalogue = json!({"data": [{"id": "petit", "context_length": 64_000}, {"id": "grand"}]});
    let (other, other_server, other_requests) =
        recording_model(vec![catalogue.to_string(), answer("Trouvé.")]).await;
    let mission = |model: &str| {
        tool_call(
            "delegate",
            json!({"task": "Cherche", "model": model, "effort": "low"}),
        )
    };
    let (client, server, requests) =
        recording_model(vec![mission("inconnu"), mission("petit"), answer("fini")]).await;

    let mut cfg = config(dir.path());
    let profile = |id: &str, url: &str, model: &str| crate::config::ApiProfile {
        id: id.into(),
        name: id.to_uppercase(),
        base_url: url.into(),
        model: model.into(),
        context_window: 100_000,
        ..Default::default()
    };
    cfg.model.provider = ModelProvider::Api;
    cfg.model.active_profile = "a".into();
    cfg.model.profiles = vec![
        profile("a", "", "actuel"),
        profile("b", &other.base_url, "grand"),
    ];
    cfg.agent.reasoning_effort = "high".into();
    let mut session = Session::new(None);
    session.messages.push(Message::user("Délègue"));
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    other_server.await.unwrap();

    let requests = requests.lock().unwrap();
    let tools = requests[0]["tools"].as_array().unwrap();
    let delegate = tools
        .iter()
        .find(|tool| tool["function"]["name"] == "delegate")
        .unwrap();
    let offered = &delegate["function"]["parameters"]["properties"]["model"];
    assert_eq!(offered["enum"], json!(["petit", "grand"]));
    assert!(
        offered["description"]
            .as_str()
            .unwrap()
            .contains("Sans model : actuel"),
        "{offered}"
    );
    assert_eq!(requests[0]["reasoning_effort"], "high");

    let sent = &other_requests.lock().unwrap()[1];
    assert_eq!(
        (&sent["model"], &sent["reasoning_effort"]),
        (&json!("petit"), &json!("low"))
    );
    let outputs = tool_outputs(&session);
    assert!(
        outputs[0].contains("petit"),
        "the refusal lists the models: {}",
        outputs[0]
    );
    assert!(outputs[1].contains("Trouvé."), "{}", outputs[1]);
    // Counted on the connection it went through, for this conversation.
    let counted = std::fs::read_to_string(dir.path().join("usage.json")).unwrap();
    let counted: Value = serde_json::from_str(&counted).unwrap();
    assert_eq!(
        counted["sessions"][&session.id]["b"]["petit"]["requests"], 1,
        "{counted}"
    );
}

/// A plan runs out in the middle of a mission: the same model goes on through
/// the other service, and the next mission does not try the first one again.
#[tokio::test]
async fn a_used_up_service_hands_its_mission_to_the_other_one() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "contenu lu\n").unwrap();
    let catalogue = |ids: &[&str]| {
        let data: Vec<Value> = ids.iter().map(|id| json!({"id": id})).collect();
        json!({"data": data}).to_string()
    };
    let (first, first_server, first_requests) = recording_model(vec![
        catalogue(&["maker/petit", "maker/seul"]),
        tool_call("read_file", json!({"path": "a.txt"})),
        "429 weekly usage limit, resets at 2999-01-05T22:07:13.075Z.".into(),
        "402 Your balance is empty".into(),
    ])
    .await;
    let (second, second_server, second_requests) = recording_model(vec![
        catalogue(&["petit"]),
        answer("Lu ailleurs."),
        answer("Encore ailleurs."),
    ])
    .await;
    let mission =
        |task: &str, model: &str| tool_call("delegate", json!({"task": task, "model": model}));
    let (client, server, _) = recording_model(vec![
        mission("Lis", "maker/petit"),
        mission("Relis", "maker/petit"),
        mission("Lis", "maker/seul"),
        answer("fini"),
    ])
    .await;
    let profile = |id: &str, url: &str, model: &str| crate::config::ApiProfile {
        id: id.into(),
        name: id.to_uppercase(),
        base_url: url.into(),
        model: model.into(),
        context_window: 100_000,
        ..Default::default()
    };
    let mut cfg = config(dir.path());
    cfg.model.provider = ModelProvider::Api;
    cfg.model.active_profile = "a".into();
    cfg.model.profiles = vec![
        profile("a", "", "actuel"),
        profile("b", &first.base_url, "maker/petit"),
        profile("c", &second.base_url, "petit"),
    ];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Délègue"));
    let host = TestHost::new(true);
    tokio::time::timeout(
        Duration::from_secs(20),
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path()),
    )
    .await
    .expect("no wait for a plan that is over")
    .unwrap();
    for server in [server, first_server, second_server] {
        server.abort();
    }

    let outputs = tool_outputs(&session);
    assert!(
        outputs[0].contains("Lu ailleurs.") && outputs[0].contains("épuisé chez B, retour le"),
        "{}",
        outputs[0]
    );
    assert!(outputs[1].contains("Encore ailleurs."), "{}", outputs[1]);
    assert!(
        outputs[2].contains("\"ok\":false")
            && outputs[2].contains("Modèles encore disponibles : petit."),
        "{}",
        outputs[2]
    );
    assert_eq!(first_requests.lock().unwrap().len(), 4);
    // What the first one had read is not read again.
    assert!(second_requests.lock().unwrap()[1]["messages"]
        .to_string()
        .contains("contenu lu"));
}

/// The user keeps the model of the conversation from the sub-agents.
#[tokio::test]
async fn an_excluded_model_never_runs_a_sub_agent() {
    let dir = tempfile::tempdir().unwrap();
    let (other, other_server, other_requests) =
        recording_model(vec![json!({"data": []}).to_string(), answer("Trouvé.")]).await;
    let mission = |args: Value| tool_call("delegate", args);
    let (client, server, requests) = recording_model(vec![
        mission(json!({"task": "Cherche"})),
        mission(json!({"task": "Cherche", "model": "cher"})),
        mission(json!({"task": "Cherche", "model": "petit"})),
        answer("fini"),
    ])
    .await;
    let mut cfg = config(dir.path());
    let profile = |id: &str, url: &str, model: &str| crate::config::ApiProfile {
        id: id.into(),
        name: id.to_uppercase(),
        base_url: url.into(),
        model: model.into(),
        context_window: 100_000,
        ..Default::default()
    };
    cfg.model.provider = ModelProvider::Api;
    cfg.model.active_profile = "a".into();
    cfg.model.profiles = vec![
        profile("a", "http://a.invalid/v1", "cher"),
        profile("b", &other.base_url, "petit"),
    ];
    let exclude = |profile: &str, model: &str| crate::config::SubagentModel {
        profile: profile.into(),
        model: model.into(),
        allowed: false,
    };
    cfg.agent.subagent_models = vec![exclude("a", "cher")];
    let mut session = Session::new(None);
    session.messages.push(Message::user("Délègue"));
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    other_server.await.unwrap();

    let outputs = tool_outputs(&session);
    assert!(
        outputs[0].contains("\"ok\":false") && outputs[1].contains("\"ok\":false"),
        "{outputs:?}"
    );
    assert!(outputs[2].contains("Trouvé."), "{}", outputs[2]);
    assert_eq!(
        requests.lock().unwrap().len(),
        4,
        "no sub-agent ran on the excluded model"
    );
    assert_eq!(other_requests.lock().unwrap()[1]["model"], "petit");

    // Nothing left to run them on: the tool is not offered.
    cfg.agent.subagent_models.push(exclude("b", "petit"));
    let (client, server, requests) = recording_model(vec![answer("seul")]).await;
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert!(!requests.lock().unwrap()[0]["tools"]
        .to_string()
        .contains("\"delegate\""));
}

/// With the bundled model, whose own count is 100, a sub-agent still
/// stops after SUBAGENT_STEPS.
#[tokio::test]
async fn a_sub_agent_keeps_its_step_cap_with_the_bundled_model() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "x\n").unwrap();
    let mut bodies = vec![tool_call("delegate", json!({"task": "Lis a.txt"}))];
    bodies.extend(
        (0..SUBAGENT_STEPS)
            .map(|i| tool_call("read_file", json!({"path": "a.txt", "limit": i + 1}))),
    );
    bodies.push(answer("Le sous-agent a lu."));
    let (client, server, requests) = recording_model(bodies).await;
    let cfg = config(dir.path());
    assert_eq!(cfg.max_steps(), crate::config::LOCAL_STEPS);
    let mut session = Session::new(None);
    session.messages.push(Message::user("Délègue"));
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), SUBAGENT_STEPS as usize + 2);
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("Le sous-agent a lu.")
    );
}

/// Streams some text and one tool call in the same turn.
fn say_and_call(text: &str, name: &str, args: Value) -> String {
    let say = json!({"choices": [{"delta": {"content": text}}]});
    format!("data: {say}\n\n{}", tool_call(name, args))
}

/// Streams an answer cut at the token limit.
fn cut_answer(text: &str) -> String {
    let delta = json!({"choices": [{"delta": {"content": text}}]});
    format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"length\"}}]}}\n\ndata: [DONE]")
}

fn errors(host: &TestHost) -> Vec<String> {
    host.events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            AgentEvent::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn told_to_answer(request: &Value) -> bool {
    let last = request["messages"].as_array().unwrap().last().unwrap();
    last["content"].as_str().unwrap().contains(ANSWER_NOW)
}

fn offers_tools(request: &Value) -> bool {
    request["tools"]
        .as_array()
        .is_some_and(|tools| !tools.is_empty())
}

/// The same text twice: the calls of the second turn are dropped and the
/// run ends on that text, without an error.
#[tokio::test]
async fn the_same_answer_twice_ends_the_run() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "a").unwrap();
    std::fs::write(dir.path().join("b.txt"), "b").unwrap();
    let (client, server, requests) = recording_model(vec![
        say_and_call("Je  lis.", "read_file", json!({"path": "a.txt"})),
        say_and_call("Je lis.", "read_file", json!({"path": "b.txt"})),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(tool_outputs(&session).len(), 1);
    let last = session.messages.last().unwrap();
    assert_eq!(last.role, "assistant");
    assert_eq!(last.content.as_deref(), Some("Je lis."));
    assert!(last
        .tool_calls
        .as_ref()
        .is_none_or(|calls| calls.is_empty()));
    assert!(errors(&host).is_empty(), "{:?}", errors(&host));
    assert_eq!(requests.lock().unwrap().len(), 2);
}

/// An answer cut at the token limit with nothing to run is reported.
#[tokio::test]
async fn a_cut_answer_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server) = mock_model(vec![cut_answer("Voici le déb")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let errors = errors(&host);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("coupée à la limite"), "{}", errors[0]);
    assert!(!errors[0].contains("pendant la réflexion"), "{}", errors[0]);
    let finished = host.events.lock().unwrap().iter().any(|event| {
        matches!(
            event,
            AgentEvent::RunFinished {
                steps: 1,
                prefill_estimated: true,
                ..
            }
        )
    });
    assert!(finished);
}

/// Streams reasoning only, cut at the token limit.
fn cut_reasoning(text: &str) -> String {
    let delta = json!({"choices": [{"delta": {"reasoning_content": text}}]});
    format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"length\"}}]}}\n\ndata: [DONE]")
}

/// Cut while thinking: asked once more with a note that is sent, not stored.
#[tokio::test]
async fn a_cut_in_the_reasoning_is_relaunched_once() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) = recording_model(vec![
        cut_reasoning("Je planifie tout le site…"),
        answer("fini"),
    ])
    .await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Fais un site"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let last = requests[1]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["role"], "user");
    assert!(last["content"]
        .as_str()
        .unwrap()
        .contains("coupée pendant ta réflexion"));
    assert!(session.messages.iter().all(|m| !m
        .content
        .as_deref()
        .unwrap_or("")
        .contains("(Agion)")));
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("fini")
    );
    assert!(errors(&host).is_empty(), "{:?}", errors(&host));
}

/// Thinks in circles and never says it is done: only a cut ends it.
fn circles() -> String {
    let turn = "Attends, essayons encore la même idée, sans rien changer. ".repeat(200);
    let delta = json!({"choices": [{"delta": {"reasoning_content": turn}}]});
    format!("data: {delta}\n\n").repeat(40)
}

/// Thinking in circles: stopped before its end, asked again with less effort,
/// without sending the loop back.
#[tokio::test]
async fn thinking_in_circles_is_cut_and_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let round = circles();
    let (client, server, requests) =
        recording_model(vec![round.clone(), round, answer("fini")]).await;
    let mut cfg = config(dir.path());
    cfg.agent.reasoning_effort = "high".into();
    let mut session = Session::new(None);
    session.messages.push(Message::user("Fais un site"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0]["reasoning_effort"], "high");
    for request in &requests[1..] {
        assert_eq!(request["reasoning_effort"], "low");
        let last = request["messages"].as_array().unwrap().last().unwrap();
        assert!(last["content"]
            .as_str()
            .unwrap()
            .contains("tournait en rond"));
    }
    assert!(session
        .messages
        .iter()
        .all(|m| m.reasoning_content.as_deref().unwrap_or("").len() < 7000));
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("fini")
    );
    assert!(errors(&host).is_empty(), "{:?}", errors(&host));
}

/// The same line without end in the arguments of a call: nothing is run.
#[tokio::test]
async fn a_call_written_in_circles_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let call = |args: &str| json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "a", "function": {"name": "write_file", "arguments": args}}]}}]});
    let part = "0".repeat(10_000);
    let start = call("{\"path\": \"a.txt\", \"content\": \"");
    let round = format!("data: {start}\n\n") + &format!("data: {}\n\n", call(&part)).repeat(20);
    let (client, server, requests) = recording_model(vec![round, answer("fini")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let sent = requests.lock().unwrap()[1].to_string();
    assert!(sent.contains("tournait en rond"));
    assert!(!sent.contains("00000000"));
    assert!(tool_outputs(&session).is_empty());
    assert!(!dir.path().join("a.txt").exists());
    assert!(errors(&host).is_empty(), "{:?}", errors(&host));
}

/// Three times in a row: reported, not asked again forever.
#[tokio::test]
async fn thinking_always_in_circles_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) = recording_model(vec![circles(); 3]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Fais un site"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 3);
    let errors = errors(&host);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("tournait en rond"), "{}", errors[0]);
}

/// Two cuts in a row: reported, not relaunched forever.
#[tokio::test]
async fn a_second_cut_in_the_reasoning_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) =
        recording_model(vec![cut_reasoning("plan"), cut_reasoning("plan encore")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Fais un site"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    let errors = errors(&host);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("même après une relance"),
        "{}",
        errors[0]
    );
}

/// Arguments cut by the token limit get a hint, not the JSON error.
#[tokio::test]
async fn cut_arguments_explain_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let delta = json!({"choices": [{"delta": {"tool_calls": [{
        "index": 0, "id": "call_0", "type": "function",
        "function": {"name": "write_file", "arguments": "{\"path\": \"a.txt\", \"content\": \"x"}
    }]}}]});
    let cut = format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"length\"}}]}}\n\ndata: [DONE]");
    let (client, server) = mock_model(vec![cut, answer("fini")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Écris"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    assert!(outputs[0].contains("limite de tokens"), "{}", outputs[0]);
    assert!(!dir.path().join("a.txt").exists());
}

/// Calls made on the last step are dropped and the silent end reported.
#[tokio::test]
async fn calls_on_the_last_step_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) =
        recording_model(vec![tool_call("read_file", json!({"path": "a.txt"}))]).await;
    let mut cfg = config(dir.path());
    cfg.agent.max_steps = 1;
    cfg.server.max_steps = 1;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    assert!(tool_outputs(&session).is_empty());
    let request = requests.lock().unwrap()[0].clone();
    assert!(offers_tools(&request) && told_to_answer(&request));
    let errors = errors(&host);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("Limite de 1 étapes atteinte"),
        "{}",
        errors[0]
    );
}

/// An identical read is served from the cache with a note; after
/// MAX_REPEATED_STEPS of them the model must answer without tools.
#[tokio::test]
async fn repeated_reads_come_from_the_cache_then_stop_the_tools() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "contenu").unwrap();
    let read = || tool_call("read_file", json!({"path": "a.txt"}));
    let (client, server, requests) =
        recording_model(vec![read(), read(), read(), read(), read(), answer("fini")]).await;
    let cfg = config(dir.path());
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let outputs = tool_outputs(&session);
    assert_eq!(outputs.len(), 5);
    assert!(!outputs[0].contains("Appel identique"));
    for output in &outputs[1..] {
        assert!(output.contains("Appel identique"), "{output}");
        assert!(output.contains("contenu"), "{output}");
    }
    let requests = requests.lock().unwrap();
    // Told to change course from the first repeat, with its tools still there.
    let told = |request: &Value| request.to_string().contains("Tu tournes en rond");
    assert!(!told(&requests[1]));
    for request in &requests[2..5] {
        assert!(told(request) && offers_tools(request) && !told_to_answer(request));
    }
    assert!(offers_tools(&requests[5]) && told_to_answer(&requests[5]));
    assert!(!told(&requests[5]));
    assert_eq!(
        session.messages.last().unwrap().content.as_deref(),
        Some("fini")
    );
}

/// Repeats with something new in between never take the tools away.
#[tokio::test]
async fn scattered_repeats_keep_the_tools() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "contenu").unwrap();
    let read = |limit: u32| tool_call("read_file", json!({"path": "a.txt", "limit": limit}));
    let mut bodies = vec![read(1)];
    bodies.extend((2..8).flat_map(|limit| [read(1), read(limit)]));
    bodies.push(answer("fini"));
    let (client, server, requests) = recording_model(bodies).await;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis"));
    run_agent(
        &TestHost::new(true),
        &client,
        &config(dir.path()),
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert!(!requests.lock().unwrap().iter().any(told_to_answer));
}

/// A command whose output moves on is run again; one that gives the same
/// thing is refused, without taking the tools away at once.
#[cfg(unix)]
#[tokio::test]
async fn only_a_command_that_changes_nothing_is_refused() {
    for (command, refused) in [("echo x >> log; wc -l < log", false), ("echo pareil", true)] {
        let dir = tempfile::tempdir().unwrap();
        let mut bodies: Vec<String> = (0..4)
            .map(|_| tool_call("run_command", json!({"command": command})))
            .collect();
        bodies.push(answer("fini"));
        let (client, server, requests) = recording_model(bodies).await;
        let mut cfg = config(dir.path());
        cfg.agent.shell_enabled = true;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Lance"));
        run_agent(
            &TestHost::new(true),
            &client,
            &cfg,
            &mut session,
            dir.path(),
            dir.path(),
        )
        .await
        .unwrap();
        server.await.unwrap();
        let outputs = tool_outputs(&session);
        assert_eq!(
            outputs[3].contains("déjà été exécuté"),
            refused,
            "{outputs:?}"
        );
        assert!(!requests.lock().unwrap().iter().any(told_to_answer));
    }
}

#[test]
fn a_command_that_waits_is_told_from_one_that_loops() {
    let ran =
        |ms: u64| json!({"ok": true, "result": {"stdout": "a", "duration_ms": ms}}).to_string();
    assert_eq!(steady_output(&ran(3)), steady_output(&ran(40)));
    assert!(!steady_output(&ran(40)).1 && steady_output(&ran(5_000)).1);
}

/// Only the latest images are sent: looking at an older one again is no repeat.
#[test]
fn an_image_out_of_the_context_can_be_looked_at_again() {
    let viewed = |n: usize| {
        let mut message = Message::user("");
        message.role = "tool".into();
        message.name = Some("view_image".into());
        message.meta = Some(json!({"args": {"path": format!("{n}.png")}, "is_error": false}));
        message
    };
    let kept = crate::tools::image::KEEP_IMAGES;
    let messages: Vec<Message> = (0..=kept).map(viewed).collect();
    assert!(!still_shown(&messages, &json!({"path": "0.png"})));
    assert!(still_shown(&messages, &json!({"path": "1.png"})));
}

/// A sub-agent cannot ask for approval: its calls that need one are denied.
#[tokio::test]
async fn a_sub_agent_is_denied_what_needs_approval() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "xyzzy").unwrap();
    let (client, server, requests) = recording_model(vec![
        tool_call("delegate", json!({"task": "Lis a.txt"})),
        tool_call("read_file", json!({"path": "a.txt"})),
        answer("Refusé."),
        answer("Le sous-agent n'a pas pu lire."),
    ])
    .await;
    let mut cfg = config(dir.path());
    cfg.agent.approval_mode = ApprovalMode::AlwaysAsk;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Délègue"));
    let host = TestHost::new(true);
    run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .unwrap();
    server.await.unwrap();
    let requests = requests.lock().unwrap();
    let sub = requests[2]["messages"].to_string();
    assert!(sub.contains("ne peut pas faire cet appel"), "{sub}");
    assert!(!sub.contains("xyzzy"), "{sub}");
    assert!(tool_outputs(&session)[0].contains("Refusé."));
}

/// End-to-end test against a live llama-server (le modèle local).
/// Run with: AGION_TEST_SERVER=http://127.0.0.1:18080 cargo test -- --ignored
#[tokio::test]
#[ignore]
async fn live_agent_reads_a_file() {
    let base =
        std::env::var("AGION_TEST_SERVER").unwrap_or_else(|_| "http://127.0.0.1:18080".to_string());
    let dir = std::env::temp_dir().join(format!("agion-live-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "Le code secret est 4242.\n").unwrap();

    let mut cfg = Config::default();
    cfg.agent.workspace = dir.to_string_lossy().to_string();
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.max_steps = 4;
    cfg.server.max_steps = 4;
    cfg.agent.max_tokens = 512;
    cfg.agent.temperature = 0.0;
    cfg.agent.reasoning_effort = "none".into();
    cfg.server.ctx = 8192;

    let mut session = Session::new(Some("test".into()));
    session.messages.push(Message::user(
        "Lis le fichier notes.txt avec read_file et dis-moi quel code secret il contient. Réponds en une phrase.",
    ));
    let host = TestHost::new(true);
    let api_key = std::env::var("AGION_TEST_API_KEY").ok();
    let client = ChatClient::from_url(base, reqwest::Client::new()).with_api_key(api_key);
    run_agent(&host, &client, &cfg, &mut session, &dir, &dir)
        .await
        .expect("agent run");

    for message in &session.messages {
        eprintln!(
            "MSG {} tc={:?} content={:?}",
            message.role,
            message.tool_calls.as_ref().map(|c| c
                .iter()
                .map(|x| x.function.name.clone())
                .collect::<Vec<_>>()),
            message
                .content
                .as_deref()
                .unwrap_or("")
                .chars()
                .take(300)
                .collect::<String>()
        );
    }
    let events = host.events.lock().unwrap();
    let used_tool = events.iter().any(|e| {
        matches!(
            e,
            AgentEvent::Message { message, .. } if message.role == "tool"
                && message.content.as_deref().unwrap_or("").contains("4242")
        )
    });
    assert!(used_tool, "l'agent n'a pas lu le fichier via un outil");
    let steps = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::RunFinished { steps, .. } => Some(*steps),
            _ => None,
        })
        .unwrap_or(0);
    assert!(steps <= 4, "boucle d'outils détectée : {steps} étapes");
    let answered = events.iter().any(|e| {
        matches!(
            e,
            AgentEvent::Message { message, .. } if message.role == "assistant"
                && message.content.as_deref().unwrap_or("").contains("4242")
        )
    });
    assert!(answered, "l'agent n'a pas répondu avec le code");
    std::fs::remove_dir_all(dir).unwrap();
}

/// One call to a tool, after some thinking.
fn thought_call(thought: &str, name: &str, args: Value) -> String {
    let delta = json!({"choices": [{"delta": {"reasoning_content": thought}}]});
    format!("data: {delta}\n\n{}", tool_call(name, args))
}

/// A connection as config.json holds it, with what the user set of its reasoning.
fn connection(url: &str, model: &str, set: Value) -> crate::config::ApiProfile {
    let mut saved =
        json!({"id": "c", "base_url": url, "model": model, "context_window": 1_000_000});
    saved
        .as_object_mut()
        .unwrap()
        .extend(set.as_object().unwrap().clone());
    serde_json::from_value(saved).unwrap()
}

/// The reasoning of each answer the model reads again, in the last request.
fn reread(requests: &std::sync::Mutex<Vec<Value>>) -> Vec<Option<String>> {
    let requests = requests.lock().unwrap();
    let messages = requests.last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .clone();
    let answers = messages
        .iter()
        .filter(|message| message["role"] == "assistant");
    answers
        .map(|message| message["reasoning_content"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn a_deepseek_model_reads_its_reasoning_again_unless_the_user_said_no() {
    let (direct, reseller, here) = (
        "https://api.deepseek.com",
        "https://api.commandcode.ai/provider/v1",
        "http://127.0.0.1:8000/v1",
    );
    let (never, saved_before) = (json!({}), json!({"keep_reasoning": false}));
    let (on, off) = (
        json!({"keep_reasoning": true}),
        json!({"keep_reasoning": false, "drop_reasoning": true}),
    );
    let cases = [
        (direct, "deepseek-flash", &never, false, true),
        (direct, "deepseek-flash", &saved_before, false, true),
        (direct, "deepseek-flash", &on, false, true),
        (direct, "deepseek-flash", &off, false, false),
        (
            reseller,
            "deepseek/deepseek-v4.1-flash",
            &never,
            false,
            true,
        ),
        (
            reseller,
            "deepseek/deepseek-v4.1-flash",
            &saved_before,
            false,
            true,
        ),
        (reseller, "deepseek/deepseek-v4.1-flash", &on, false, true),
        (reseller, "deepseek/deepseek-v4.1-flash", &off, false, false),
        // The switch of the Agent tab does not win over a "no" said here.
        (reseller, "deepseek/deepseek-v4.1-flash", &off, true, false),
        (reseller, "z-ai/glm-5.3-flash", &saved_before, false, false),
        (reseller, "z-ai/glm-5.3-flash", &saved_before, true, true),
        (reseller, "z-ai/glm-5.3-flash", &on, false, true),
        (reseller, "z-ai/glm-5.3-flash", &off, false, false),
        (here, "deepseek-r1", &never, false, false),
        (here, "deepseek-r1", &saved_before, true, false),
        (here, "deepseek-r1", &on, false, true),
        (here, "deepseek-r1", &off, false, false),
    ];
    for (url, model, set, everywhere, wanted) in cases {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "contenu").unwrap();
        let (client, server, requests) = recording_model(vec![
            thought_call("je pense", "read_file", json!({"path": "a.txt"})),
            answer("fini"),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.model.provider = crate::config::ModelProvider::Api;
        cfg.model.profiles = vec![connection(url, model, set.clone())];
        cfg.model.active_profile = "c".into();
        cfg.agent.preserve_reasoning = everywhere;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Lis a.txt"));
        run_agent(
            &TestHost::new(true),
            &client,
            &cfg,
            &mut session,
            dir.path(),
            dir.path(),
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(
            reread(&requests),
            [wanted.then(|| "je pense".to_string())],
            "{url} {model} {set} {everywhere}"
        );
    }
}

/// Stopped, saved, opened again, with old results long enough to be shortened.
#[tokio::test]
async fn the_reasoning_survives_a_stop_and_shortened_results() {
    let dir = tempfile::tempdir().unwrap();
    let (client, server, requests) = recording_model(vec![answer("fini")]).await;
    let mut cfg = config(dir.path());
    cfg.model.provider = crate::config::ModelProvider::Api;
    cfg.model.profiles = vec![connection(
        "https://api.commandcode.ai/provider/v1",
        "deepseek/deepseek-v4.1-flash",
        json!({"keep_reasoning": false}),
    )];
    cfg.model.active_profile = "c".into();
    cfg.agent.context_limit = 0;
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis tout"));
    for step in 0..3 {
        let id = format!("call_{step}");
        let call: crate::sessions::ToolCall =
            serde_json::from_value(json!({"id": id, "type": "function", "function": {"name": "read_file", "arguments": "{\"path\":\"a.txt\"}"}})).unwrap();
        session.messages.push(Message::assistant(
            None,
            Some(format!("pensée {step}")),
            vec![call],
        ));
        session.messages.push(Message::tool(
            id,
            "read_file".into(),
            format!("{{\"ok\":true,\"result\":\"{}\"}}", "mot ".repeat(40_000)),
        ));
    }
    let mut session: Session =
        serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
    run_agent(
        &TestHost::new(true),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert!(session.shortened_through > 0);
    assert_eq!(
        reread(&requests),
        [0, 1, 2].map(|step| Some(format!("pensée {step}")))
    );
}
