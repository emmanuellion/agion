use super::*;

fn user(text: &str) -> Message {
    Message::user(text)
}

fn called(id: &str, content: &str) -> [Message; 2] {
    let call = crate::sessions::ToolCall::new(id.into(), "read_file".into(), "{}".into());
    [
        Message::assistant(None, None, vec![call]),
        Message::tool(id.into(), "read_file".into(), content.into()),
    ]
}

#[test]
fn a_long_turn_is_split_between_two_calls() {
    let mut history = vec![user("lis tout")];
    for id in ["a", "b", "c", "d"] {
        history.extend(called(id, &"x".repeat(900)));
    }
    // Two groups of about 400 tokens fit.
    let split = split_point(&history, 0, 900, false);
    assert_eq!((split, history[split].role.as_str()), (5, "assistant"));
    // The last group stays, whatever its size.
    assert_eq!(split_point(&history, 0, 10, false), 7);
    // What is already summarised is left alone.
    assert_eq!(split_point(&history, 5, 100_000, false), 5);
}

#[test]
fn the_first_request_and_the_context_survive_the_summary() {
    let mut session = Session::new(None);
    let mut first = user("OBJECTIF");
    first.set_context(Some("# Contexte actuel\n- Date : 2026-12-18"));
    session.messages = vec![first, Message::assistant(Some("ok".into()), None, vec![]), user("suite")];
    session.compacted_summary = Some("fait".into());
    session.summary_through = 2;
    let sent = with_carried(carried(&session, 30_000).as_deref(), &session.messages[2..]);
    assert_eq!(sent.len(), 1);
    let text = sent[0].content.as_deref().unwrap();
    for part in ["2026-12-18", "- OBJECTIF", "fait", "suite"] {
        assert!(text.contains(part), "{text}");
    }
}

/// Répond toujours la même chose à chaque requête, comme un modèle factice.
async fn fake_model(status: &'static str, reply: &'static str) -> ChatClient {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut buffer = vec![0u8; 65536];
            loop {
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    if read == 0 { break; }
                    continue;
                };
                let length = head
                    .to_lowercase()
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                    .unwrap_or(0);
                if body.len() >= length || read == 0 {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    ChatClient::from_url(format!("http://{address}"), reqwest::Client::new())
}

/// Dix tours d'environ 400 tokens chacun.
fn long_session() -> Session {
    let mut session = Session::new(None);
    for index in 0..10 {
        session.messages.push(user(&format!("u{index} {}", "x".repeat(600))));
        session.messages.push(Message::assistant(Some("a".repeat(600)), None, vec![]));
    }
    session
}

/// Twelve commands whose output is long, the way an agent works.
fn long_results() -> Session {
    let mut session = Session::new(None);
    session.messages.push(user("Lance les tests"));
    for index in 0..12 {
        let output = format!("début {index}\n{}\nfin {index}", "ligne\n".repeat(2_400));
        let result = json!({"ok": true, "result": {"exit_code": 0, "stdout": output}}).to_string();
        session.messages.extend(called(&format!("c{index}"), &result));
    }
    session
}

#[tokio::test]
async fn old_results_are_shortened_before_anything_is_summarised() {
    // A summary would be refused: none may be asked.
    let client = fake_model("500 Internal Server Error", "{}").await;
    let folder = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let mut session = long_results();
    let cfg = Config::default();
    macro_rules! prepare {
        ($folder:expr) => {
            prepare(&client, &cfg, &mut session, "s", &[], 200_000, false, None, Path::new(""), $folder, &cancel).await
        };
    }
    assert!(!prepare!(None).shortened, "nowhere to keep them");
    let prepared = prepare!(Some(folder.path()));
    assert!(prepared.shortened && prepared.summarized_messages == 0);
    let (old, last) = (&prepared.messages[3], prepared.messages.last().unwrap());
    let old = old["content"].as_str().unwrap().to_string();
    assert!(old.contains("début 0") && old.contains("fin 0") && old.len() < 1_200, "{old}");
    let path = old.rsplit("read_file : ").next().unwrap();
    assert!(std::fs::read_to_string(path).unwrap().contains(&"ligne\n".repeat(2_400)));
    assert!(last["content"].as_str().unwrap().len() > 14_000);
    assert!(session.messages[2].content.as_ref().unwrap().len() > 14_000, "the conversation keeps them");

    // Nothing moves at the next steps: the cache of the service holds.
    let again = prepare!(Some(folder.path()));
    assert!(!again.shortened);
    assert_eq!(again.messages, prepared.messages);

    // Its copy is gone: whole again rather than lost.
    std::fs::remove_file(path).unwrap();
    assert!(prepare!(Some(folder.path())).messages[3]["content"].as_str().unwrap().len() > 14_000);

    // An earlier message was edited: what comes next is not old.
    session.messages.truncate(3);
    prepare!(Some(folder.path()));
    assert_eq!(session.shortened_through, 3);
}

#[tokio::test]
async fn old_results_are_shortened_sooner_once_the_cache_has_expired() {
    let client = fake_model("500 Internal Server Error", "{}").await;
    let cancel = AtomicBool::new(false);
    let profile = |model: &str, base_url: &str| {
        let mut cfg = Config::default();
        cfg.model.provider = crate::config::ModelProvider::Api;
        cfg.model.active_profile = "p".into();
        cfg.model.profiles = vec![crate::config::ApiProfile {
            id: "p".into(),
            model: model.into(),
            base_url: base_url.into(),
            ..Default::default()
        }];
        cfg
    };
    let remote = "https://example.com/v1";
    for (model, base_url, idle, expected) in [
        ("gpt", remote, 59, false),
        ("gpt", remote, 61, true),
        ("claude-x", remote, 6, true),
        ("deepseek-x", remote, 61, false),
        ("deepseek-x", remote, 25 * 60, true),
        ("gpt", "http://127.0.0.1:1/v1", 25 * 60, false),
    ] {
        let folder = tempfile::tempdir().unwrap();
        // Too little to free while the cache holds.
        let mut session = long_results();
        session.messages.truncate(17);
        for message in &mut session.messages {
            message.created_at -= idle * 60_000;
        }
        session.messages.push(user("Continue"));
        let cfg = profile(model, base_url);
        let prepared = prepare(&client, &cfg, &mut session, "s", &[], 200_000, false, None, Path::new(""), Some(folder.path()), &cancel).await;
        assert_eq!(prepared.shortened, expected, "{model} {base_url} {idle}");
        assert_eq!(prepared.summarized_messages, 0);
    }
}

#[tokio::test]
async fn compaction_frees_enough_for_many_steps() {
    let client = fake_model("200 OK", r#"{"choices":[{"message":{"content":"résumé"}}]}"#).await;
    let mut session = long_session();
    let cancel = AtomicBool::new(false);
    let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, std::path::Path::new(""), None, &cancel).await;
    assert_eq!(session.compacted_summary.as_deref(), Some("résumé"));
    assert_eq!(prepared.summarized_messages, session.summary_through);
    // Well under the threshold: the next steps do not compact again.
    assert!(prepared.tokens < 3000 * COMPACT_RATIO / 100 * 3 / 4, "{}", prepared.tokens);
    let system = prepared.messages[0]["content"].as_str().unwrap();
    assert_eq!(system, "s", "the system prompt must not change");
    assert!(prepared.messages[1]["content"].as_str().unwrap().contains("u0"));
}

#[tokio::test]
async fn a_failed_summary_is_replaced_by_the_list_of_calls() {
    let client = fake_model("200 OK", r#"{"choices":[{"message":{"content":""}}]}"#).await;
    let mut session = long_session();
    session.messages.splice(1..1, called("a", "contenu"));
    let cancel = AtomicBool::new(false);
    let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, std::path::Path::new(""), None, &cancel).await;
    assert!(prepared.summarized_messages > 0);
    assert!(session.compacted_summary.as_deref().unwrap().contains("- read_file"));
}

/// Cut by the token limit: the unfinished line goes, the calls complete it.
#[tokio::test]
async fn a_summary_cut_by_the_limit_is_completed() {
    let client = fake_model("200 OK", r#"{"choices":[{"finish_reason":"length","message":{"content":"Objectif : tout lire.\nProchaine étape : écr"}}]}"#).await;
    let mut session = long_session();
    session.messages.splice(1..1, called("a", "contenu"));
    let cancel = AtomicBool::new(false);
    prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, std::path::Path::new(""), None, &cancel).await;
    let summary = session.compacted_summary.unwrap();
    assert!(summary.starts_with("Objectif : tout lire.\n"), "{summary}");
    assert!(summary.contains("- read_file") && !summary.contains("écr\n"), "{summary}");
    // A whole one is kept as it is.
    assert_eq!(checked(("court".into(), false), &[], 8_000), "court");
}

#[tokio::test]
async fn a_compaction_asked_by_the_user_keeps_only_the_latest_exchanges() {
    let client = fake_model("200 OK", r#"{"choices":[{"message":{"content":"résumé"}}]}"#).await;
    let cancel = AtomicBool::new(false);
    // Short enough: nothing is asked, nothing changes.
    let mut session = long_session();
    let done = compact(&client, &Config::default(), &mut session, &cancel).await.unwrap();
    assert_eq!((done.summarized_messages, done.before, session.summary_through), (0, done.after, 0));

    for index in 0..5 {
        session.messages.extend(called(&index.to_string(), &"x".repeat(30_000)));
    }
    // The answer alone would fit: the call before it is kept all the same.
    session.messages.push(Message::assistant(Some("coupé".into()), None, vec![]));
    let length = session.messages.len();
    let done = compact(&client, &Config::default(), &mut session, &cancel).await.unwrap();
    assert_eq!((done.summarized_messages, session.summary_through), (length - 3, length - 3));
    assert_eq!(session.compacted_summary.as_deref(), Some("résumé"));
    assert!(done.after < done.before / 3, "{done:?}");
    // "Relancer" drops that answer, and the summary still holds.
    session.messages.pop();
    forget_stale_summary(&mut session);
    assert!(session.compacted_summary.is_some());
    // Asked again at once: nothing left to summarise.
    let again = compact(&client, &Config::default(), &mut session, &cancel).await.unwrap();
    assert_eq!(again.summarized_messages, 0);
}

/// The model picked does not answer: the conversation is left as it was.
#[tokio::test]
async fn a_refused_compaction_changes_nothing() {
    let client = fake_model("402 Payment Required", "Insufficient Balance").await;
    let mut session = long_session();
    session.messages.extend(called("a", &"x".repeat(30_000)));
    let cancel = AtomicBool::new(false);
    let error = compact(&client, &Config::default(), &mut session, &cancel).await.unwrap_err();
    assert!(error.to_string().contains("402"), "{error}");
    assert_eq!((session.summary_through, session.compacted_summary), (0, None));
}

/// Asking again an early message leaves a summary that covers more than the history.
#[tokio::test]
async fn a_summary_longer_than_the_history_is_forgotten() {
    let client = fake_model("200 OK", "{}").await;
    let mut session = long_session();
    session.compacted_summary = Some("vieux".into());
    session.summary_through = 6;
    session.messages.truncate(3);
    let cancel = AtomicBool::new(false);
    let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 30_000, false, None, std::path::Path::new(""), None, &cancel).await;
    assert_eq!((session.summary_through, prepared.messages.len()), (0, 4));
}

#[test]
fn transcript_contains_tool_names() {
    let mut tool = Message::tool("1".into(), "read_file".into(), "contenu".into());
    tool.name = Some("read_file".into());
    let text = transcript(None, &[tool], 1000);
    assert!(text.contains("OUTIL (read_file)"));
}

/// A value at the end of a result must reach the summary.
#[test]
fn the_transcript_cuts_only_the_longest_messages_and_keeps_their_end() {
    assert_eq!(fair_share(&[10, 20, 30], 100), usize::MAX);
    assert_eq!(fair_share(&[10, 500, 600], 210), 100);
    let result = |text: String| Message::tool("1".into(), "read_file".into(), text);
    let messages = [result(format!("{} montant : 40", "x".repeat(1_300))), result("montant : 77".into())];
    let whole = transcript(None, &messages, 5_000);
    assert!(whole.contains("montant : 40") && !whole.contains("[…]"), "{whole}");
    let cut = transcript(None, &messages, 600);
    assert!(cut.contains("montant : 40") && cut.contains("montant : 77") && cut.contains("[…]"), "{cut}");
}

#[test]
fn viewed_images_are_reserved_up_to_six() {
    let image = |id: &str| Message::tool(id.into(), "view_image".into(), r#"{"ok":true,"result":{"image_id":"x.png"}}"#.into());
    let failed = Message::tool("f".into(), "view_image".into(), r#"{"ok":false,"error":"introuvable"}"#.into());
    let mut history = vec![user("u"), image("1"), failed];
    assert_eq!(image_reserve(&history), crate::tools::image::IMAGE_TOKENS);
    history.extend((0..8).map(|index| image(&index.to_string())));
    assert_eq!(image_reserve(&history), 6 * crate::tools::image::IMAGE_TOKENS);
}
