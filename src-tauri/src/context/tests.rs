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
    session.messages = vec![
        first,
        Message::assistant(Some("ok".into()), None, vec![]),
        user("suite"),
    ];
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
                    if read == 0 {
                        break;
                    }
                    continue;
                };
                let length = head
                    .to_lowercase()
                    .lines()
                    .find_map(|line| {
                        line.strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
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
        session
            .messages
            .push(user(&format!("u{index} {}", "x".repeat(600))));
        session
            .messages
            .push(Message::assistant(Some("a".repeat(600)), None, vec![]));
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
        session
            .messages
            .extend(called(&format!("c{index}"), &result));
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
            prepare(
                &client,
                &cfg,
                &mut session,
                "s",
                &[],
                200_000,
                false,
                None,
                Path::new(""),
                $folder,
                &cancel,
            )
            .await
        };
    }
    assert!(!prepare!(None).shortened, "nowhere to keep them");
    let prepared = prepare!(Some(folder.path()));
    assert!(prepared.shortened && prepared.summarized_messages == 0);
    let (old, last) = (&prepared.messages[3], prepared.messages.last().unwrap());
    let old = old["content"].as_str().unwrap().to_string();
    assert!(
        old.contains("début 0") && old.contains("fin 0") && old.len() < 1_200,
        "{old}"
    );
    let path = old.rsplit("read_file : ").next().unwrap();
    assert!(std::fs::read_to_string(path)
        .unwrap()
        .contains(&"ligne\n".repeat(2_400)));
    assert!(last["content"].as_str().unwrap().len() > 14_000);
    assert!(
        session.messages[2].content.as_ref().unwrap().len() > 14_000,
        "the conversation keeps them"
    );

    // Nothing moves at the next steps: the cache of the service holds.
    let again = prepare!(Some(folder.path()));
    assert!(!again.shortened);
    assert_eq!(again.messages, prepared.messages);

    // Its copy is gone: whole again rather than lost.
    std::fs::remove_file(path).unwrap();
    assert!(
        prepare!(Some(folder.path())).messages[3]["content"]
            .as_str()
            .unwrap()
            .len()
            > 14_000
    );

    // An earlier message was edited: what comes next is not old.
    session.messages.truncate(3);
    prepare!(Some(folder.path()));
    assert_eq!(session.shortened_through, 3);
}

/// One call to `name` and its result.
fn done(id: &str, name: &str, args: Value, result: Value) -> [Message; 2] {
    let call = crate::sessions::ToolCall::new(id.into(), name.into(), args.to_string());
    [
        Message::assistant(None, None, vec![call]),
        Message::tool(
            id.into(),
            name.into(),
            json!({"ok": true, "result": result}).to_string(),
        ),
    ]
}

fn read(id: &str, path: &str, (start, end): (u64, u64)) -> [Message; 2] {
    let content = format!("{path} {}", "ligne\n".repeat(400));
    done(
        id,
        "read_file",
        json!({"path": path}),
        json!({"path": path, "content": content, "start_line": start, "end_line": end}),
    )
}

#[tokio::test]
async fn the_long_texts_of_old_calls_are_shortened_with_their_results() {
    let client = fake_model("500 Internal Server Error", "{}").await;
    let folder = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let cfg = Config::default();
    let mut session = Session::new(None);
    session.messages.push(user("Écris les pages"));
    let page = |index: usize| format!("page {index}\n{}fin {index}", "\"texte\"\n".repeat(2_000));
    for index in 0..12 {
        let path = format!("{index}.html");
        let args = json!({"path": path, "content": page(index)});
        session.messages.extend(done(
            &index.to_string(),
            "write_file",
            args,
            json!({"path": path, "bytes": 1}),
        ));
    }
    // The texts of a list of edits, and those of a tool called through use_tool.
    let edits =
        json!({"path": "0.html", "edits": [{"old_string": page(0), "new_string": "court"}]});
    let edits = json!({"name": "edit_file", "arguments": edits});
    let edited = done(
        "e",
        "edit_file",
        edits,
        json!({"path": "0.html", "replacements": 1}),
    );
    session.messages.splice(3..3, edited);
    macro_rules! prepare {
        () => {
            prepare(
                &client,
                &cfg,
                &mut session,
                "s",
                &[],
                200_000,
                false,
                None,
                Path::new(""),
                Some(folder.path()),
                &cancel,
            )
            .await
        };
    }
    let prepared = prepare!();
    assert!(prepared.shortened && prepared.summarized_messages == 0);
    let sent = |index: usize| -> Value {
        let text = prepared.messages[index]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap();
        serde_json::from_str(text).expect("still JSON")
    };
    assert_eq!(sent(2)["path"], "0.html");
    let text = sent(2)["content"].as_str().unwrap().to_string();
    assert!(
        text.starts_with("page 0") && text.chars().count() < 800,
        "{text}"
    );
    let path = text
        .rsplit("en entier dans ")
        .next()
        .unwrap()
        .trim_end_matches(']');
    assert!(
        std::fs::read_to_string(path).unwrap().contains(&page(0)),
        "readable as it was written"
    );
    let edit = &sent(4)["arguments"]["edits"][0];
    assert!(
        edit["old_string"].as_str().unwrap().len() < 1_000 && edit["new_string"] == "court",
        "{edit}"
    );
    let last =
        &prepared.messages[prepared.messages.len() - 2]["tool_calls"][0]["function"]["arguments"];
    assert!(
        last.as_str().unwrap().contains("fin 11"),
        "the latest call stays whole"
    );
    assert!(
        session.messages[1].tool_calls.as_ref().unwrap()[0]
            .function
            .arguments
            .contains("fin 0"),
        "the conversation keeps it"
    );

    // Written back as it is, that text is refused rather than put in a file.
    assert!(crate::sessions::holds_cut_text(&sent(2)) && crate::sessions::holds_cut_text(&sent(4)));
    assert!(!crate::sessions::holds_cut_text(
        &json!({"content": page(0), "edits": [{"new_string": "… [{length} caractères en tout, coupé par Agion : {rest}]"}]})
    ));

    let again = prepare!();
    assert!(!again.shortened);
    assert_eq!(again.messages, prepared.messages);
    // Its copy is gone: whole again rather than lost.
    std::fs::remove_file(path).unwrap();
    assert!(
        prepare!().messages[2]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap()
            .contains("fin 0")
    );
}

#[test]
fn a_read_goes_once_its_file_changed_or_was_read_again() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = Session::new(None);
    session.messages.push(user("Corrige"));
    let failed = Message::tool(
        "f".into(),
        "edit_file".into(),
        json!({"ok": false, "error": "absent"}).to_string(),
    );
    for (index, group) in [
        read("changed", "a.rs", (1, 50)),
        read("partly", "b.rs", (1, 50)),
        read("again", "c.rs", (10, 20)),
        read("same", "d.rs", (1, 50)),
        done(
            "w",
            "write_file",
            json!({"path": "a.rs"}),
            json!({"path": "a.rs"}),
        ),
        read("b", "b.rs", (40, 90)),
        read("c", "c.rs", (1, 50)),
        [Message::assistant(None, None, vec![]), failed],
        done(
            "p",
            "apply_patch",
            json!({"patch": "…"}),
            json!({"cwd": ".", "files": ["e.rs", "f.rs"]}),
        ),
        read("late", "e.rs", (1, 50)),
        done(
            "d",
            "edit_file",
            json!({"path": "d.rs"}),
            json!({"path": "d.rs"}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(session.messages.len(), 1 + 2 * index);
        session.messages.extend(group);
    }
    let sent = |through: usize| -> Vec<(usize, String)> {
        let mut gone: Vec<_> = cuts(&session, through, folder.path())
            .into_iter()
            .filter(|(_, cut)| cut.copy.is_none())
            .map(|(index, cut)| (index, cut.message.content.unwrap()))
            .collect();
        gone.sort();
        gone
    };
    let all = sent(session.messages.len());
    let indices: Vec<usize> = all.iter().map(|(index, _)| *index).collect();
    // a.rs written, c.rs read again in whole, d.rs edited. Not b.rs, read again
    // in part only, nor e.rs, read after its change.
    assert_eq!(indices, [2, 6, 8], "{all:?}");
    assert!(
        all[0].1.contains("a.rs") && all[0].1.contains("a changé"),
        "{all:?}"
    );
    assert!(all[1].1.contains("relues plus bas"), "{all:?}");
    // What comes after the last pass does not count: the cache would be lost.
    assert_eq!(sent(9), []);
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
        let prepared = prepare(
            &client,
            &cfg,
            &mut session,
            "s",
            &[],
            200_000,
            false,
            None,
            Path::new(""),
            Some(folder.path()),
            &cancel,
        )
        .await;
        assert_eq!(prepared.shortened, expected, "{model} {base_url} {idle}");
        assert_eq!(prepared.summarized_messages, 0);
    }
}

#[tokio::test]
async fn compaction_frees_enough_for_many_steps() {
    let client = fake_model(
        "200 OK",
        r#"{"choices":[{"message":{"content":"résumé"}}]}"#,
    )
    .await;
    let mut session = long_session();
    let cancel = AtomicBool::new(false);
    let prepared = prepare(
        &client,
        &Config::default(),
        &mut session,
        "s",
        &[],
        3000,
        false,
        None,
        std::path::Path::new(""),
        None,
        &cancel,
    )
    .await;
    assert_eq!(session.compacted_summary.as_deref(), Some("résumé"));
    assert_eq!(prepared.summarized_messages, session.summary_through);
    // Well under the threshold: the next steps do not compact again.
    assert!(
        prepared.tokens < 3000 * COMPACT_RATIO / 100 * 3 / 4,
        "{}",
        prepared.tokens
    );
    let system = prepared.messages[0]["content"].as_str().unwrap();
    assert_eq!(system, "s", "the system prompt must not change");
    assert!(prepared.messages[1]["content"]
        .as_str()
        .unwrap()
        .contains("u0"));
}

#[tokio::test]
async fn a_failed_summary_is_replaced_by_the_list_of_calls() {
    let client = fake_model("200 OK", r#"{"choices":[{"message":{"content":""}}]}"#).await;
    let mut session = long_session();
    session.messages.splice(1..1, called("a", "contenu"));
    let cancel = AtomicBool::new(false);
    let prepared = prepare(
        &client,
        &Config::default(),
        &mut session,
        "s",
        &[],
        3000,
        false,
        None,
        std::path::Path::new(""),
        None,
        &cancel,
    )
    .await;
    assert!(prepared.summarized_messages > 0);
    assert!(session
        .compacted_summary
        .as_deref()
        .unwrap()
        .contains("- read_file"));
}

#[tokio::test]
async fn a_conversation_is_compacted_without_a_model_when_asked() {
    // Any request would fail: none may be made.
    let client = fake_model("500 Internal Server Error", "{}").await;
    let cancel = AtomicBool::new(false);
    let mut cfg = Config::default();
    cfg.agent.compact_without_model = true;
    let mut session = Session::new(None);
    session.messages.push(user("OBJECTIF : corrige le panier"));
    session.messages.extend(read("r", "lu.rs", (1, 400)));
    session.messages.extend(read("r2", "panier.rs", (1, 400)));
    session.messages.extend(done(
        "w",
        "edit_file",
        json!({}),
        json!({"path": "panier.rs"}),
    ));
    let [call, output] = done(
        "t",
        "run_command",
        json!({}),
        json!({"exit_code": 101, "stdout": "raté"}),
    );
    session.messages.extend([
        call,
        output.with_meta(json!({"summary": "Exécuter « cargo test »"})),
    ]);
    let steps = json!({"items": [{"text": "Corriger", "status": "done"}, {"text": "Tester", "status": "in_progress"}]});
    let [call, plan] = done("p", "update_plan", json!({}), steps);
    session.messages.extend([
        call,
        plan.with_meta(json!({"tool": "update_plan", "is_error": false})),
    ]);
    session.messages.push(Message::tool(
        "f".into(),
        "fetch_url".into(),
        json!({"ok": false, "error": "page absente"}).to_string(),
    ));
    session.messages.push(Message::assistant(
        Some("Le total oublie la remise.".into()),
        None,
        vec![],
    ));
    for index in 0..4 {
        session.messages.push(user(&format!("suite {index}")));
        session
            .messages
            .extend(called(&index.to_string(), &"x".repeat(12_000)));
    }
    let whole = session.clone();

    let done = compact_with(None, &cfg, &mut session, &cancel, Some("remise de 12,5 %"))
        .await
        .unwrap();
    assert!(
        done.summarized_messages > 0 && done.after < done.before,
        "{done:?}"
    );
    let written = session.compacted_summary.clone().unwrap();
    for part in [
        "À garder en priorité : remise de 12,5 %",
        "Fichiers modifiés :\npanier.rs",
        "Fichiers lus :\nlu.rs",
        "- run_command : Exécuter « cargo test » → code 101",
        "- fetch_url → échec : page absente",
        "2. [en cours] Tester",
        "Le total oublie la remise.",
    ] {
        assert!(written.contains(part), "{part} : {written}");
    }
    assert!(carried(&session, 30_000)
        .unwrap()
        .contains("OBJECTIF : corrige le panier"));

    // Again later: one record of the whole, and what had to be kept stays.
    for index in 0..4 {
        session
            .messages
            .extend(called(&format!("n{index}"), &"x".repeat(12_000)));
    }
    compact(&client, &cfg, &mut session, &cancel).await.unwrap();
    let again = session.compacted_summary.unwrap();
    assert_eq!(again.matches(RECORD).count(), 1, "{again}");
    assert!(
        again.contains("remise de 12,5 %") && again.contains("panier.rs"),
        "{again}"
    );

    // The same when the context is full in the middle of a run.
    let mut session = whole;
    let prepared = prepare(
        &client,
        &cfg,
        &mut session,
        "s",
        &[],
        12_000,
        false,
        None,
        Path::new(""),
        None,
        &cancel,
    )
    .await;
    assert!(prepared.summarized_messages > 0);
    assert!(session.compacted_summary.unwrap().contains(RECORD));
}

/// Cut by the token limit: the unfinished line goes, the calls complete it.
#[tokio::test]
async fn a_summary_cut_by_the_limit_is_completed() {
    let client = fake_model("200 OK", r#"{"choices":[{"finish_reason":"length","message":{"content":"Objectif : tout lire.\nProchaine étape : écr"}}]}"#).await;
    let mut session = long_session();
    session.messages.splice(1..1, called("a", "contenu"));
    let cancel = AtomicBool::new(false);
    prepare(
        &client,
        &Config::default(),
        &mut session,
        "s",
        &[],
        3000,
        false,
        None,
        std::path::Path::new(""),
        None,
        &cancel,
    )
    .await;
    let summary = session.compacted_summary.unwrap();
    assert!(summary.starts_with("Objectif : tout lire.\n"), "{summary}");
    assert!(
        summary.contains("- read_file") && !summary.contains("écr\n"),
        "{summary}"
    );
    // A whole one is kept as it is.
    assert_eq!(checked(("court".into(), false), &[], 8_000), "court");
}

#[tokio::test]
async fn a_compaction_asked_by_the_user_keeps_only_the_latest_exchanges() {
    let client = fake_model(
        "200 OK",
        r#"{"choices":[{"message":{"content":"résumé"}}]}"#,
    )
    .await;
    let cancel = AtomicBool::new(false);
    // Short enough: nothing is asked, nothing changes.
    let mut session = long_session();
    let done = compact(&client, &Config::default(), &mut session, &cancel)
        .await
        .unwrap();
    assert_eq!(
        (
            done.summarized_messages,
            done.before,
            session.summary_through
        ),
        (0, done.after, 0)
    );

    for index in 0..5 {
        session
            .messages
            .extend(called(&index.to_string(), &"x".repeat(30_000)));
    }
    // The answer alone would fit: the call before it is kept all the same.
    session
        .messages
        .push(Message::assistant(Some("coupé".into()), None, vec![]));
    let length = session.messages.len();
    let done = compact(&client, &Config::default(), &mut session, &cancel)
        .await
        .unwrap();
    assert_eq!(
        (done.summarized_messages, session.summary_through),
        (length - 3, length - 3)
    );
    assert_eq!(session.compacted_summary.as_deref(), Some("résumé"));
    assert!(done.after < done.before / 3, "{done:?}");
    // "Relancer" drops that answer, and the summary still holds.
    session.messages.pop();
    forget_stale_summary(&mut session);
    assert!(session.compacted_summary.is_some());
    // Asked again at once: nothing left to summarise.
    let again = compact(&client, &Config::default(), &mut session, &cancel)
        .await
        .unwrap();
    assert_eq!(again.summarized_messages, 0);
}

/// The model picked does not answer: the conversation is left as it was.
#[tokio::test]
async fn a_refused_compaction_changes_nothing() {
    let client = fake_model("402 Payment Required", "Insufficient Balance").await;
    let mut session = long_session();
    session.messages.extend(called("a", &"x".repeat(30_000)));
    let cancel = AtomicBool::new(false);
    let error = compact(&client, &Config::default(), &mut session, &cancel)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("402"), "{error}");
    assert_eq!(
        (session.summary_through, session.compacted_summary),
        (0, None)
    );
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
    let prepared = prepare(
        &client,
        &Config::default(),
        &mut session,
        "s",
        &[],
        30_000,
        false,
        None,
        std::path::Path::new(""),
        None,
        &cancel,
    )
    .await;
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
    let messages = [
        result(format!("{} montant : 40", "x".repeat(1_300))),
        result("montant : 77".into()),
    ];
    let whole = transcript(None, &messages, 5_000);
    assert!(
        whole.contains("montant : 40") && !whole.contains("[…]"),
        "{whole}"
    );
    let cut = transcript(None, &messages, 600);
    assert!(
        cut.contains("montant : 40") && cut.contains("montant : 77") && cut.contains("[…]"),
        "{cut}"
    );
}

#[test]
fn viewed_images_are_reserved_up_to_six() {
    let image = |id: &str| {
        Message::tool(
            id.into(),
            "view_image".into(),
            r#"{"ok":true,"result":{"image_id":"x.png"}}"#.into(),
        )
    };
    let failed = Message::tool(
        "f".into(),
        "view_image".into(),
        r#"{"ok":false,"error":"introuvable"}"#.into(),
    );
    let mut history = vec![user("u"), image("1"), failed];
    assert_eq!(image_reserve(&history), crate::tools::image::IMAGE_TOKENS);
    history.extend((0..8).map(|index| image(&index.to_string())));
    assert_eq!(
        image_reserve(&history),
        6 * crate::tools::image::IMAGE_TOKENS
    );
}
