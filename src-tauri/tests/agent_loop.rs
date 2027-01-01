//! The agent loop seen from outside: a fake OpenAI-compatible server, the public
//! `run_agent`, nothing else. Each test comes from a defect found by the audit of
//! the agent loop, 2026-12-18.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agion_lib::agent::{run_agent, AgentError, AgentHost};
use agion_lib::config::{ApiProfile, ApprovalMode, Config};
use agion_lib::events::AgentEvent;
use agion_lib::llm::ChatClient;
use agion_lib::sessions::{self, Message, Session};
use agion_lib::tools::ApprovalRequest;
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

enum Reply {
    /// A complete stream.
    Sse(String),
    /// The connection breaks in the middle of the body.
    Cut(String),
    /// The server closes cleanly, without finish_reason nor [DONE].
    Closed(String),
    /// Text, then silence: the app is closed meanwhile.
    Stall(String),
    Json(Value),
    Status(u16, &'static str),
}

type Requests = Arc<Mutex<Vec<Value>>>;

async fn serve(reply: impl Fn(usize, &Value) -> Reply + Send + 'static) -> (ChatClient, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests: Requests = Arc::default();
    let seen = requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut raw = Vec::new();
            let mut buffer = vec![0u8; 65_536];
            let body: Value = loop {
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                if read == 0 {
                    break Value::Null;
                }
                raw.extend_from_slice(&buffer[..read]);
                let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let head = String::from_utf8_lossy(&raw[..end]).to_lowercase();
                let length: usize = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse().ok())
                    .unwrap_or(0);
                if raw.len() >= end + 4 + length {
                    break serde_json::from_slice(&raw[end + 4..end + 4 + length])
                        .unwrap_or(Value::Null);
                }
            };
            if body.is_null() {
                continue;
            }
            let index = {
                let mut seen = seen.lock().unwrap();
                seen.push(body.clone());
                seen.len() - 1
            };
            let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n";
            let answer = match reply(index, &body) {
                Reply::Sse(text) => format!("{sse}Content-Length: {}\r\n\r\n{text}", text.len()),
                Reply::Cut(text) => {
                    format!("{sse}Content-Length: {}\r\n\r\n{text}", text.len() + 5_000)
                }
                Reply::Closed(text) | Reply::Stall(text) if text.is_empty() => format!("{sse}\r\n"),
                Reply::Closed(text) => format!("{sse}\r\n{text}"),
                Reply::Stall(text) => {
                    let _ = socket
                        .write_all(format!("{sse}\r\n{text}").as_bytes())
                        .await;
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    continue;
                }
                Reply::Json(value) => {
                    let text = value.to_string();
                    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len())
                }
                Reply::Status(code, text) => format!(
                    "HTTP/1.1 {code} X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
                    text.len()
                ),
            };
            let _ = socket.write_all(answer.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (
        ChatClient::from_url(format!("http://{address}"), reqwest::Client::new()),
        requests,
    )
}

fn delta(value: Value) -> String {
    format!("data: {}\n\n", json!({"choices": [{"delta": value}]}))
}
fn end(reason: &str) -> String {
    format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices": [{"delta": {}, "finish_reason": reason}]})
    )
}
fn text(content: &str) -> Reply {
    Reply::Sse(delta(json!({"content": content})) + &end("stop"))
}
fn call_with(name: &str, arguments: &str, reason: &str) -> Reply {
    Reply::Sse(
        delta(
            json!({"tool_calls": [{"index": 0, "id": "call_0", "type": "function",
            "function": {"name": name, "arguments": arguments}}]}),
        ) + &end(reason),
    )
}
fn call(name: &str, arguments: Value) -> Reply {
    call_with(name, &arguments.to_string(), "tool_calls")
}

/// Several calls in one step.
fn calls(asked: &[(&str, Value)]) -> Reply {
    let calls: Vec<Value> = asked
        .iter()
        .enumerate()
        .map(|(index, (name, arguments))| {
            json!({"index": index, "id": format!("c{index}"), "type": "function", "function": {"name": name, "arguments": arguments.to_string()}})
        })
        .collect();
    Reply::Sse(delta(json!({"tool_calls": calls})) + &end("tool_calls"))
}

#[derive(Default)]
struct Host {
    events: Mutex<Vec<AgentEvent>>,
    cancel: AtomicBool,
    store: Option<PathBuf>,
    /// Nobody answers the requests for approval.
    absent: bool,
    unanswered: AtomicBool,
    unattended: bool,
}

#[async_trait]
impl AgentHost for Host {
    fn emit(&self, event: AgentEvent) {
        self.events.lock().unwrap().push(event);
    }
    async fn approve(&self, _: ApprovalRequest) -> bool {
        self.unanswered.store(self.absent, Ordering::Relaxed);
        !self.absent
    }
    fn unanswered(&self) -> bool {
        self.unanswered.load(Ordering::Relaxed)
    }
    fn unattended(&self) -> bool {
        self.unattended
    }
    fn is_cancelled(&self) -> bool {
        false
    }
    fn cancel_token(&self) -> &AtomicBool {
        &self.cancel
    }
    async fn persist(&self, session: &Session) {
        if let Some(dir) = &self.store {
            sessions::save(dir, session).await.unwrap();
        }
    }
}

impl Host {
    /// Everything that tells the user the run did not end normally.
    fn notices(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Error { message, .. } | AgentEvent::Warning { message, .. } => {
                    Some(message.clone())
                }
                _ => None,
            })
            .collect()
    }
}

struct Outcome {
    host: Host,
    session: Session,
    requests: Vec<Value>,
    result: Result<(), AgentError>,
    _dir: tempfile::TempDir,
}

fn config(workspace: &Path, steps: u32, window: u32) -> Config {
    let mut cfg = Config::default();
    cfg.agent.workspace = workspace.to_string_lossy().to_string();
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.shell_enabled = true;
    cfg.agent.python_enabled = false;
    cfg.agent.max_steps = steps;
    cfg.server.max_steps = steps;
    cfg.agent.max_tokens = 0;
    cfg.server.ctx = window;
    cfg
}

async fn run_with(
    steps: u32,
    window: u32,
    history: Vec<Message>,
    reply: impl Fn(usize, &Value) -> Reply + Send + 'static,
) -> Outcome {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "x\n").unwrap();
    std::fs::write(
        dir.path().join("big.txt"),
        "une ligne de soixante-dix caractères pour remplir le contexte ......\n".repeat(2_000),
    )
    .unwrap();
    let (client, requests) = serve(reply).await;
    let cfg = config(dir.path(), steps, window);
    let mut session = Session::new(None);
    session.messages = history;
    let host = Host::default();
    let result = run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
        .await
        .map(|_| ());
    let requests = requests.lock().unwrap().clone();
    Outcome {
        host,
        session,
        requests,
        result,
        _dir: dir,
    }
}

fn ask(text: &str) -> Vec<Message> {
    vec![Message::user(text)]
}

/// Prompt in the order the chat templates render it: system, tools, messages.
fn rendered(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap();
    let mut out = format!(
        "{}\n{}\n",
        messages[0]["content"].as_str().unwrap(),
        request["tools"]
    );
    for message in &messages[1..] {
        out.push_str(&message.to_string());
        out.push('\n');
    }
    out
}

/// Share of the previous prompt found again at the start of the next one,
/// and the place where they part.
fn prefix(before: &Value, after: &Value) -> (f64, String) {
    let (a, b) = (rendered(before), rendered(after));
    let common = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let system = before["messages"][0]["content"].as_str().unwrap().len();
    let tools = system + before["tools"].to_string().len();
    let place = match common {
        n if n >= a.len() => "rien (ajout en fin)".to_string(),
        n if n <= system => format!("système, octet {n}"),
        n if n <= tools => format!("outils, octet {}", n - system),
        n => format!("messages, octet {}", n - tools),
    };
    (common as f64 * 100.0 / a.len() as f64, place)
}

fn print_prefixes(title: &str, requests: &[Value]) -> Vec<f64> {
    // For evals/cache_llama.py: the exact requests, to send to a real server.
    if let Ok(dir) = std::env::var("AGION_AUDIT_DUMP") {
        std::fs::write(
            Path::new(&dir).join(format!("{title}.json")),
            json!(requests).to_string(),
        )
        .unwrap();
    }
    println!("\n== {title} : préfixe commun avec la requête précédente");
    requests
        .windows(2)
        .enumerate()
        .map(|(index, pair)| {
            let (share, place) = prefix(&pair[0], &pair[1]);
            println!(
                "   {:>2} -> {:>2} : {share:5.1} %  rupture : {place}",
                index + 1,
                index + 2
            );
            share
        })
        .collect()
}

/// A model that obeys: it answers once told that the tools are over.
fn told_to_answer(body: &Value) -> bool {
    body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .is_some_and(|m| m["content"].to_string().contains("n'appelle plus d'outil"))
}

fn big(tag: &str, chars: usize) -> String {
    format!("{tag} {}", "lorem ipsum ".repeat(chars / 12))
}

/// Streaming requests only: summaries are asked without streaming.
fn turns(requests: &[Value]) -> Vec<Value> {
    requests
        .iter()
        .filter(|r| r["stream"] == json!(true))
        .cloned()
        .collect()
}

/// Real stop: on the last step the model wrote its call as
/// text, and the run ended as if it were an answer.
#[tokio::test]
async fn a_tool_call_written_as_text_is_reported() {
    let raw = r#"[TOOL_CALLS]edit_file[ARGS]{"path": "a.txt", "old_str": "x", "new_str": "y"}"#;
    let out = run_with(
        2,
        64_000,
        ask("Remplace x par y"),
        move |index, _| match index {
            0 => call("read_file", json!({"path": "a.txt"})),
            _ => text(raw),
        },
    )
    .await;
    assert!(out.result.is_ok());
    assert!(
        !out.host.notices().is_empty(),
        "run terminé sans erreur ni avertissement ; dernier message : {:?}",
        out.session.messages.last().unwrap().content
    );
}

/// Real failure: some servers turn arguments cut by the token
/// limit into `{}`. The JSON parses, but the model must still learn the cause.
#[tokio::test]
async fn empty_arguments_after_a_cut_explain_the_cause() {
    let out = run_with(5, 64_000, ask("Écris le CSS"), |index, _| match index {
        0 => call_with("write_file", "{}", "length"),
        _ => text("ok"),
    })
    .await;
    let result = out
        .session
        .messages
        .iter()
        .find(|m| m.role == "tool")
        .unwrap()
        .content
        .clone()
        .unwrap();
    assert!(
        result.contains("coupée"),
        "le modèle reçoit seulement : {result}"
    );
}

/// Calls refused for their arguments count as repeats too.
#[tokio::test]
async fn identical_invalid_calls_stop_early() {
    let out = run_with(40, 64_000, ask("Écris le CSS"), |_, _| {
        call("write_file", json!({}))
    })
    .await;
    assert!(
        out.requests.len() <= 6,
        "{} requêtes pour le même appel refusé",
        out.requests.len()
    );
}

#[tokio::test]
async fn a_stream_broken_after_the_first_token_is_retried() {
    let out = run_with(5, 64_000, ask("Bonjour"), |index, _| match index {
        0 => Reply::Cut(delta(json!({"content": "Je commence"}))),
        _ => text("Je commence, et je finis."),
    })
    .await;
    assert!(
        out.result.is_ok(),
        "{:?} ; requêtes : {} ; texte reçu conservé : {}",
        out.result,
        out.requests.len(),
        out.session.messages.len() > 1
    );
}

/// A server that dies closes the socket: no finish_reason, no [DONE].
#[tokio::test]
async fn a_stream_closed_without_end_is_not_an_answer() {
    let out = run_with(5, 64_000, ask("Bonjour"), |index, _| match index {
        0 => Reply::Closed(delta(json!({"content": "Je vais modifier le fich"}))),
        _ => text("Terminé."),
    })
    .await;
    assert!(
        out.requests.len() > 1 || !out.host.notices().is_empty() || out.result.is_err(),
        "réponse coupée acceptée comme finale : {:?}",
        out.session.messages.last().unwrap().content
    );
}

#[tokio::test]
async fn an_overload_of_a_few_seconds_is_survived() {
    for status in [429u16, 503] {
        let started = Instant::now();
        let out = run_with(5, 64_000, ask("Bonjour"), move |index, _| match index {
            0..=2 => Reply::Status(status, "busy"),
            _ => text("ok"),
        })
        .await;
        assert!(
            out.result.is_ok(),
            "{status} : abandon après {:.1} s, {:?}",
            started.elapsed().as_secs_f32(),
            out.result
        );
    }
}

#[tokio::test]
async fn a_context_overflow_is_compacted_and_sent_again() {
    let history = (0..6)
        .flat_map(|i| {
            [
                Message::user(big(&format!("demande {i}"), 3_000)),
                Message::assistant(Some(big("réponse", 3_000)), None, vec![]),
            ]
        })
        .chain(ask("Continue"))
        .collect();
    let out = run_with(5, 64_000, history, |index, body| match index {
        0 => Reply::Status(400, r#"{"error":{"message":"maximum context length exceeded","code":"context_length_exceeded"}}"#),
        _ if body["stream"] == json!(false) => Reply::Json(json!({"choices": [{"message": {"content": "résumé"}}]})),
        _ => text("ok"),
    })
    .await;
    assert!(
        out.result.is_ok(),
        "{:?} après {} requête",
        out.result,
        out.requests.len()
    );
}

/// Few user messages, but long work: the first request must survive.
#[tokio::test]
async fn a_long_session_with_few_user_messages_keeps_its_goal() {
    let mut history = vec![Message::user(
        "OBJECTIF : site en français, sans dépendance externe",
    )];
    for i in 0..2 {
        history.push(Message::assistant(
            Some(big("travail", 24_000)),
            None,
            vec![],
        ));
        history.push(Message::user(format!("suite {i}")));
    }
    let out = run_with(5, 16_000, history, |_, body| {
        if body["stream"] == json!(false) {
            Reply::Json(json!({"choices": [{"message": {"content": "OBJECTIF résumé"}}]}))
        } else {
            text("ok")
        }
    })
    .await;
    let summaries = out.requests.len() - turns(&out.requests).len();
    let sent = turns(&out.requests)[0]["messages"].to_string();
    assert!(
        sent.contains("OBJECTIF"),
        "demande d'origine absente de la requête, {summaries} résumé demandé"
    );
}

/// A reasoning model may spend all the tokens of the summary thinking.
#[tokio::test]
async fn a_failed_summary_is_not_asked_at_every_step() {
    let history = (0..6)
        .flat_map(|i| {
            [
                Message::user(big(&format!("demande {i}"), 5_000)),
                Message::assistant(Some("ok".into()), None, vec![]),
            ]
        })
        .chain(ask("Lis a.txt"))
        .collect();
    let out = run_with(12, 16_000, history, |index, body| {
        if body["stream"] == json!(false) {
            Reply::Json(json!({"choices": [{"message": {"content": "", "reasoning_content": "je réfléchis"}, "finish_reason": "length"}]}))
        } else if index < 14 {
            call("read_file", json!({"path": "a.txt", "limit": index + 1}))
        } else {
            text("fini")
        }
    })
    .await;
    let summaries = out.requests.len() - turns(&out.requests).len();
    assert!(
        summaries <= 2,
        "{summaries} résumés ratés pour {} étapes",
        turns(&out.requests).len()
    );
}

#[tokio::test]
async fn written_files_stay_within_the_window_in_a_long_turn() {
    let window = 16_000;
    let out = run_with(
        14,
        window,
        ask("Écris douze fichiers"),
        |index, _| match index {
            0..=11 => call(
                "write_file",
                json!({"path": format!("f{index}.txt"), "content": big("f", 6_000)}),
            ),
            _ => text("fini"),
        },
    )
    .await;
    let chars = turns(&out.requests)
        .iter()
        .map(|r| rendered(r).len())
        .max()
        .unwrap();
    // Four characters a token is generous: the real count is higher.
    assert!(
        chars / 4 < window as usize,
        "requête de {chars} caractères, au moins {} tokens, pour une fenêtre de {window}",
        chars / 4
    );
}

#[tokio::test]
async fn the_last_step_keeps_the_prompt_prefix() {
    let out = run_with(6, 64_000, ask("Lis a.txt"), |index, body| {
        if !told_to_answer(body) {
            call("read_file", json!({"path": "a.txt", "limit": index + 1}))
        } else {
            text("fini")
        }
    })
    .await;
    let shares = print_prefixes("étape finale sans outils", &out.requests);
    assert!(
        *shares.last().unwrap() > 90.0,
        "préfixe gardé à la dernière étape : {:.1} %",
        shares.last().unwrap()
    );
}

#[tokio::test]
async fn a_full_context_rarely_moves_the_prefix() {
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let out = run_with(60, 16_000, ask("Lis beaucoup"), move |_, body| {
        if body["stream"] == json!(false) {
            return Reply::Json(json!({"choices": [{"message": {"content": "lectures faites"}}]}));
        }
        match reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            index @ 0..=54 => call(
                "read_file",
                json!({"path": "big.txt", "offset": index * 20 + 1, "limit": 20}),
            ),
            _ => text("fini"),
        }
    })
    .await;
    let calls = out
        .session
        .messages
        .iter()
        .filter(|m| m.role == "tool" && m.content.as_deref().unwrap().starts_with(r#"{"ok":true"#))
        .count();
    assert_eq!(calls, 55, "le scénario doit réussir ses 55 lectures");
    let summaries = out.requests.len() - turns(&out.requests).len();
    let shares = print_prefixes("un seul message, 55 appels d'outils", &turns(&out.requests));
    let broken = shares.iter().filter(|share| **share < 90.0).count();
    println!(
        "   appels : {calls}, résumés : {summaries}, requêtes au préfixe cassé : {broken}/{}",
        shares.len()
    );
    assert!(
        broken * 4 < shares.len(),
        "{broken} requêtes sur {} repartent d'un préfixe cassé, {summaries} résumé",
        shares.len()
    );
}

#[tokio::test]
async fn the_same_error_with_changing_arguments_stops_early() {
    let out = run_with(40, 64_000, ask("Lis b.txt"), |index, body| {
        if !told_to_answer(body) {
            call("read_file", json!({"path": "b.txt", "limit": index + 1}))
        } else {
            text("stop")
        }
    })
    .await;
    assert!(
        out.requests.len() <= 12,
        "{} requêtes pour la même erreur",
        out.requests.len()
    );
}

#[tokio::test]
async fn a_write_cycle_stops_early() {
    let out = run_with(40, 64_000, ask("Corrige a.txt"), |index, body| {
        let (old, new) = if index % 2 == 0 {
            ("x", "y")
        } else {
            ("y", "x")
        };
        if !told_to_answer(body) {
            call(
                "edit_file",
                json!({"path": "a.txt", "old_string": old, "new_string": new}),
            )
        } else {
            text("stop")
        }
    })
    .await;
    assert!(out
        .session
        .messages
        .iter()
        .filter(|m| m.role == "tool")
        .take(4)
        .all(|m| m.content.as_deref().unwrap().contains(r#""ok":true"#)));
    assert!(
        // Each write four times, four steps of refusals, the answer.
        out.requests.len() <= 13,
        "{} requêtes pour un aller-retour x/y",
        out.requests.len()
    );
}

#[tokio::test]
async fn a_remembered_fact_keeps_the_prefix_of_the_next_message() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = serve(|index, _| match index {
        0 => call(
            "remember",
            json!({"name": "langue", "content": "Rapports en français"}),
        ),
        _ => text("ok"),
    })
    .await;
    let cfg = config(dir.path(), 5, 64_000);
    let mut session = Session::new(None);
    for message in ["Retiens ma langue", "Merci"] {
        session.messages.push(Message::user(message));
        run_agent(
            &Host::default(),
            &client,
            &cfg,
            &mut session,
            dir.path(),
            dir.path(),
        )
        .await
        .unwrap();
    }
    let shares = print_prefixes(
        "mémoire écrite puis nouveau message",
        &requests.lock().unwrap(),
    );
    assert!(
        *shares.last().unwrap() > 90.0,
        "préfixe gardé au message suivant : {:.1} %",
        shares.last().unwrap()
    );
}

/// The files of the folder come with the first message only: a new file must not
/// send the list again, the conversation already tells it.
#[tokio::test]
async fn the_files_are_listed_with_the_first_message_only() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("premier.py"), "x").unwrap();
    let (client, requests) = serve(|_, _| text("ok")).await;
    let cfg = config(dir.path(), 5, 64_000);
    let mut session = Session::new(None);
    for message in ["Bonjour", "Merci"] {
        session.messages.push(Message::user(message));
        run_agent(
            &Host::default(),
            &client,
            &cfg,
            &mut session,
            dir.path(),
            dir.path(),
        )
        .await
        .unwrap();
        std::fs::write(dir.path().join("second.py"), "x").unwrap();
    }
    let requests = requests.lock().unwrap();
    let sent = requests.last().unwrap()["messages"].to_string();
    assert_eq!(sent.matches("premier.py").count(), 1, "{sent}");
    assert!(!sent.contains("second.py"), "{sent}");
}

/// The summary is asked at the end of the conversation the server has in cache:
/// same system prompt, same tools, same effort, same messages.
#[tokio::test]
async fn a_summary_is_asked_at_the_end_of_the_conversation() {
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let out = run_with(30, 16_000, ask("Lis beaucoup"), move |_, body| {
        if body["stream"] == json!(false) {
            return Reply::Json(json!({"choices": [{"message": {"content": "lectures faites"}}]}));
        }
        match reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            index @ 0..=20 => call(
                "read_file",
                json!({"path": "big.txt", "offset": index * 20 + 1, "limit": 20}),
            ),
            _ => text("fini"),
        }
    })
    .await;
    let asked: Vec<usize> = (0..out.requests.len())
        .filter(|&i| out.requests[i]["stream"] == json!(false))
        // The check of the answer is a request apart, not a summary.
        .filter(|&i| {
            !out.requests[i]["messages"][0]
                .to_string()
                .contains("Tu contrôles la réponse")
        })
        .collect();
    assert!(!asked.is_empty());
    for index in asked {
        let (before, summary) = (&out.requests[index - 1], &out.requests[index]);
        let (share, place) = prefix(before, summary);
        assert!(share >= 99.9, "{share:.1} % gardés, rupture : {place}");
        assert_eq!(before["reasoning_effort"], summary["reasoning_effort"]);
        assert!(summary.get("stream_options").is_none());
    }
}

/// Templates such as Mistral's render the tools after the system prompt: a
/// summary written there would make the server read them again.
#[tokio::test]
async fn a_summary_stays_out_of_the_system_prompt() {
    let history = |turns: usize| -> Vec<Message> {
        (0..turns)
            .flat_map(|i| {
                [
                    Message::user(big(&format!("demande {i}"), 5_000)),
                    Message::assistant(Some("ok".into()), None, vec![]),
                ]
            })
            .chain(ask("Merci"))
            .collect()
    };
    let reply = |_: usize, body: &Value| {
        if body["stream"] == json!(false) {
            Reply::Json(json!({"choices": [{"message": {"content": "résumé"}}]}))
        } else {
            text("ok")
        }
    };
    let before = run_with(1, 64_000, history(6), reply).await;
    let after = run_with(1, 16_000, history(6), reply).await;
    assert_eq!(after.requests.len(), 2, "un résumé puis la réponse");
    let system = |request: &Value| {
        request["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Résumé des échanges")
    };
    assert!(!system(&before.requests[0]));
    assert!(
        !system(&after.requests[1]),
        "le résumé est dans le message système, avant les outils"
    );
}

#[tokio::test]
async fn browse_is_not_offered_without_a_browser() {
    let out = run_with(3, 64_000, ask("Regarde la page"), |index, _| match index {
        0 => call("browse", json!({"url": "https://example.com"})),
        _ => text("ok"),
    })
    .await;
    let offered = out.requests[0]["tools"]
        .to_string()
        .contains(r#""name":"browse""#);
    let result = out
        .session
        .messages
        .iter()
        .find(|m| m.role == "tool")
        .unwrap()
        .content
        .clone()
        .unwrap();
    assert!(
        !(offered && result.contains("introuvable")),
        "outil proposé mais inutilisable : {result}"
    );
}

#[tokio::test]
async fn closing_the_app_keeps_the_text_being_written() {
    let (stored, _) = close_mid_stream().await;
    let all = serde_json::to_string(&stored.messages).unwrap();
    assert!(
        all.contains("Je rédige"),
        "texte reçu absent de la session rouverte ({} messages)",
        stored.messages.len()
    );
}

async fn close_mid_stream() -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "x\n").unwrap();
    let store = dir.path().join("sessions");
    let (client, _) = serve(|index, _| match index {
        0 => call("read_file", json!({"path": "a.txt"})),
        _ => Reply::Stall(delta(json!({"content": "Je rédige la longue réponse"}))),
    })
    .await;
    let cfg = config(dir.path(), 5, 64_000);
    let mut session = Session::new(None);
    session.messages.push(Message::user("Lis a.txt"));
    let host = Host {
        store: Some(store.clone()),
        ..Host::default()
    };
    let run = run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path());
    assert!(tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .is_err());
    // As the app does when it opens again.
    (sessions::load_all_sync(&store).remove(0), dir)
}

#[tokio::test]
async fn the_prefix_only_grows_inside_a_turn() {
    let out = run_with(20, 64_000, ask("Lis"), |index, _| match index {
        0..=7 => call("read_file", json!({"path": "a.txt", "limit": index + 1})),
        _ => text("fini"),
    })
    .await;
    let shares = print_prefixes("tour normal", &turns(&out.requests));
    assert!(shares.iter().all(|share| *share >= 99.9), "{shares:?}");
}

#[tokio::test]
async fn cut_json_arguments_explain_the_limit() {
    let out = run_with(5, 64_000, ask("Écris"), |index, _| match index {
        0 => call_with("write_file", r#"{"path":"b.txt","content":"abc"#, "length"),
        _ => text("ok"),
    })
    .await;
    assert!(out
        .session
        .messages
        .iter()
        .any(|m| m.role == "tool" && m.content.as_deref().unwrap().contains("coupée")));
}

#[tokio::test]
async fn a_short_overload_is_retried() {
    let out = run_with(5, 64_000, ask("Bonjour"), |index, _| match index {
        0 => Reply::Status(503, "busy"),
        _ => text("ok"),
    })
    .await;
    assert!(out.result.is_ok());
}

#[tokio::test]
async fn identical_reads_stop_quickly() {
    let out = run_with(40, 64_000, ask("Lis"), |_, body| {
        if !told_to_answer(body) {
            call("read_file", json!({"path": "a.txt"}))
        } else {
            text("fini")
        }
    })
    .await;
    // One read, four steps of repeats, the answer.
    assert_eq!(out.requests.len(), 6);
}

/// Several commands taking turns loop as surely as one alone, in one step or in
/// two; an answer that changes is progress.
#[tokio::test]
async fn commands_taking_turns_stop_unless_their_answers_change() {
    let run = |command: &str| ("run_command", json!({"command": command}));
    let together = run_with(40, 64_000, ask("Compare"), move |_, body| {
        if told_to_answer(body) {
            text("fini")
        } else {
            calls(&[run("echo un"), run("echo deux")])
        }
    })
    .await;
    // Three steps that run, four of refusals at most, the answer.
    assert!(together.requests.len() <= 8, "{}", together.requests.len());

    let in_turn = run_with(40, 64_000, ask("Compare"), move |index, body| {
        if told_to_answer(body) {
            text("fini")
        } else {
            calls(&[run(["echo un", "echo deux"][index % 2])])
        }
    })
    .await;
    assert!(in_turn.requests.len() <= 10, "{}", in_turn.requests.len());

    let moving = run_with(40, 64_000, ask("Suis"), move |index, body| {
        assert!(!told_to_answer(body), "step {index}");
        if index == 12 {
            text("fini")
        } else {
            calls(&[run("echo x >> suivi; wc -l < suivi"), run("echo fixe")])
        }
    })
    .await;
    assert_eq!(turns(&moving.requests).len(), 13);
}

#[tokio::test]
async fn a_session_closed_mid_run_reopens_with_its_finished_steps() {
    let (stored, _dir) = close_mid_stream().await;
    assert_eq!(
        stored
            .messages
            .iter()
            .map(|m| m.role.as_str())
            .collect::<Vec<_>>(),
        ["user", "assistant", "tool", "assistant"]
    );
}

/// Results the compaction took out of the context can be read again: a loop is
/// reading what the model still has.
#[tokio::test]
async fn files_read_again_after_a_compaction_do_not_end_the_run() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..30 {
        std::fs::write(
            dir.path().join(format!("f{i}.txt")),
            "mot utile ".repeat(400),
        )
        .unwrap();
    }
    let compacted = Arc::new(Mutex::new(None::<usize>));
    let flag = compacted.clone();
    let (client, _requests) = serve(move |index, body| {
        let mut at = flag.lock().unwrap();
        if body["stream"] == json!(false) {
            *at = Some(index);
            return Reply::Json(json!({"choices": [{"message": {"content": "Fichiers lus."}, "finish_reason": "stop"}]}));
        }
        match at.map(|at| index - at) {
            None => call("read_file", json!({"path": format!("f{index}.txt")})),
            Some(1) => call("read_file", json!({"path": "f0.txt"})),
            Some(2) => call("read_file", json!({"path": "f1.txt"})),
            Some(3) => call("write_file", json!({"path": "resultat.txt", "content": "fini"})),
            Some(_) => text("fin"),
        }
    })
    .await;
    let mut session = Session::new(None);
    session.messages = ask("Lis les fichiers puis écris resultat.txt");
    let cfg = config(dir.path(), 60, 16_384);
    run_agent(
        &Host::default(),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    assert!(compacted.lock().unwrap().is_some());
    assert!(dir.path().join("resultat.txt").exists());
}

#[tokio::test]
async fn a_failed_read_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("sortie.log");
    let (client, _requests) = serve(move |index, _| {
        if index == 1 {
            std::fs::write(&log, "PRET").unwrap();
        }
        if index < 2 {
            call("read_file", json!({"path": "sortie.log"}))
        } else {
            text("fin")
        }
    })
    .await;
    let mut session = Session::new(None);
    session.messages = ask("Attends sortie.log");
    let cfg = config(dir.path(), 20, 200_000);
    run_agent(
        &Host::default(),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    let last = session.messages.iter().rfind(|m| m.role == "tool").unwrap();
    assert!(
        last.content.as_deref().unwrap().contains("PRET"),
        "{last:?}"
    );
}

/// A scheduled task on a computer that wakes up: the network is back 12 seconds
/// later, when a run somebody watches has long given up.
#[tokio::test]
async fn a_run_nobody_watches_waits_for_the_network() {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(12)).await;
        let listener = TcpListener::bind(address).await.unwrap();
        while let Ok((mut socket, _)) = listener.accept().await {
            let _ = socket.read(&mut vec![0u8; 65_536]).await;
            let body = delta(json!({"content": "fait"})) + &end("stop");
            let head =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n";
            let _ = socket
                .write_all(format!("{head}Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
                .await;
            let _ = socket.shutdown().await;
        }
    });
    let run = |unattended: bool| async move {
        let dir = tempfile::tempdir().unwrap();
        let client = ChatClient::from_url(format!("http://{address}"), reqwest::Client::new());
        let mut session = Session::new(None);
        session.messages = ask("Résume");
        let host = Host {
            unattended,
            ..Host::default()
        };
        run_agent(
            &host,
            &client,
            &config(dir.path(), 5, 64_000),
            &mut session,
            dir.path(),
            dir.path(),
        )
        .await
    };
    let (watched, alone) = tokio::join!(run(false), run(true));
    assert!(watched.is_err(), "somebody waits: said at once");
    assert!(alone.is_ok(), "{alone:?}");
}

/// Nobody there to approve: the run stops at that step, does not call it a
/// refusal, and goes on from there once the user is back.
#[tokio::test]
async fn an_approval_without_an_answer_stops_the_run_until_it_is_taken_up_again() {
    let dir = tempfile::tempdir().unwrap();
    let write = || call("write_file", json!({"path": "resume.md", "content": "x"}));
    let (client, requests) =
        serve(move |index, _| if index < 2 { write() } else { text("écrit") }).await;
    let mut cfg = config(dir.path(), 5, 64_000);
    cfg.agent.approval_mode = ApprovalMode::AutoSafe;
    let mut session = Session::new(None);
    session.messages = ask("Écris resume.md");

    let away = Host {
        absent: true,
        ..Host::default()
    };
    let result = run_agent(&away, &client, &cfg, &mut session, dir.path(), dir.path()).await;
    assert!(
        matches!(&result, Err(AgentError::Unanswered(summary)) if summary.contains("resume.md")),
        "{result:?}"
    );
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "the model is not asked to go on without the user"
    );
    let told = session.messages.last().unwrap().content.clone().unwrap();
    assert!(
        told.contains("personne n'a répondu") && !told.contains("refusé"),
        "{told}"
    );
    assert_eq!(
        session
            .messages
            .iter()
            .filter(|message| message.role == "tool")
            .count(),
        1,
        "one result per call"
    );
    assert!(!dir.path().join("resume.md").exists());

    run_agent(
        &Host::default(),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();
    assert!(dir.path().join("resume.md").exists());
}

#[tokio::test]
async fn an_approval_a_sub_agent_waits_for_in_vain_stops_the_run_too() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = serve(|index, _| match index {
        0 => call(
            "delegate",
            json!({"task": "Écris resume.md", "write": true}),
        ),
        1 => call("write_file", json!({"path": "resume.md", "content": "x"})),
        _ => text("fini"),
    })
    .await;
    let mut cfg = config(dir.path(), 5, 64_000);
    cfg.agent.approval_mode = ApprovalMode::AutoSafe;
    cfg.agent.subagents_enabled = true;
    let mut session = Session::new(None);
    session.messages = ask("Fais écrire resume.md");
    let away = Host {
        absent: true,
        ..Host::default()
    };
    let result = run_agent(&away, &client, &cfg, &mut session, dir.path(), dir.path()).await;
    assert!(
        matches!(result, Err(AgentError::Unanswered(_))),
        "{result:?}"
    );
    assert_eq!(requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn the_reviewer_reads_the_changes_once_and_the_agent_hears_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "avant\n").unwrap();
    let (reviewer, reviews) = serve(|_, _| {
        let message = json!({"role": "assistant", "content": "a.txt : la deuxième ligne manque."});
        Reply::Json(json!({"choices": [{"message": message, "finish_reason": "stop"}]}))
    })
    .await;
    let (client, requests) = serve(|index, _| match index {
        0 => call("write_file", json!({"path": "a.txt", "content": "après\n"})),
        1 => text("Fini."),
        _ => text("Vu, rien à corriger."),
    })
    .await;
    let mut cfg = config(dir.path(), 10, 64_000);
    cfg.model.profiles.push(ApiProfile {
        id: "avis".into(),
        base_url: reviewer.base_url.clone(),
        model: "relecteur".into(),
        ..Default::default()
    });
    cfg.agent.reviewer = Some(sessions::SessionModel {
        profile: "avis".into(),
        model: "relecteur".into(),
        context_window: 64_000,
        ..sessions::SessionModel::of(&cfg)
    });
    let mut session = Session::new(None);
    session.messages = ask("Écris deux lignes dans a.txt");
    run_agent(
        &Host::default(),
        &client,
        &cfg,
        &mut session,
        dir.path(),
        dir.path(),
    )
    .await
    .unwrap();

    let reviews = reviews.lock().unwrap().clone();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["model"], "relecteur");
    let read = reviews[0]["messages"].to_string();
    for part in ["Écris deux lignes", "avant", "après"] {
        assert!(read.contains(part), "{part} : {read}");
    }
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 3);
    assert!(requests[2]["messages"]
        .to_string()
        .contains("la deuxième ligne manque"));
}

/// A plan written once and never touched again: after a few steps the model
/// is reminded of it, with what the user still sees on screen.
#[tokio::test]
async fn a_plan_left_untouched_is_reminded_to_the_model() {
    let plan = json!({"items": [
        {"text": "Lire", "status": "in_progress"},
        {"text": "Écrire", "status": "pending"}
    ]});
    let outcome = run_with(
        12,
        100_000,
        ask("fais le travail"),
        move |index, _| match index {
            0 => call("update_plan", plan.clone()),
            index if index < 8 => call("search_text", json!({"query": format!("mot{index}")})),
            _ => text("fini"),
        },
    )
    .await;
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    let requests = turns(&outcome.requests);
    let last = |request: &Value| {
        request["messages"].as_array().unwrap().last().unwrap()["content"].to_string()
    };
    // Fresh for the first steps: no reminder yet.
    assert!(
        !last(&requests[1]).contains("n'a pas été mis à jour"),
        "{}",
        last(&requests[1])
    );
    assert!(
        !last(&requests[4]).contains("n'a pas été mis à jour"),
        "{}",
        last(&requests[4])
    );
    // Then the reminder comes, with the plan as the user sees it.
    let note = last(&requests[5]);
    assert!(
        note.contains("1. [en cours] Lire") && note.contains("2. [à faire] Écrire"),
        "{note}"
    );
    assert!(note.contains("update_plan"), "{note}");
}
