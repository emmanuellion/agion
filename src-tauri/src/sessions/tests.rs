use super::*;

#[test]
fn the_model_reads_a_lean_result_and_the_session_keeps_it_whole() {
    let whole =
        r#"{"ok":true,"result":{"command":"x","exit_code":0,"stdout":"a\nb","success":true}}"#;
    let message = Message::tool("1".into(), "run_command".into(), whole.into());
    assert_eq!(
        message.to_api(false)["content"],
        "{\"exit_code\":0}\nstdout:\na\nb"
    );
    assert_eq!(message.content.as_deref(), Some(whole));
}

#[test]
fn finds_words_inside_messages_but_not_inside_tool_results() {
    let mut session = Session::new(None);
    session
        .messages
        .push(Message::user("Compare les rapports trimestriels"));
    session.messages.push(Message::tool(
        "c".into(),
        "read_file".into(),
        "facture Dupont".into(),
    ));
    session.messages.push(Message::assistant(
        Some("L'écart sur l'Infrastructure vient de la migration.".into()),
        None,
        Vec::new(),
    ));
    assert_eq!(session.find_text("dupont"), None);
    let hit = session.find_text("infrastructure").unwrap();
    assert!(hit.contains("Infrastructure"), "{hit}");
    assert_eq!(
        session.find_text("trimestriels").unwrap(),
        "Compare les rapports trimestriels"
    );
    // The accents do not count, and the passage keeps its own.
    let mut accents = Session::new(None);
    accents
        .messages
        .push(Message::user("Le RÉSUMÉ de l’été, e\u{301}crit"));
    assert_eq!(
        accents.find_text("resume").unwrap(),
        "Le RÉSUMÉ de l’été, e\u{301}crit"
    );
    assert!(accents.find_text("ecrit").is_some());
}

#[test]
fn attachments_reach_the_model_but_not_the_stored_text() {
    let attachment = crate::attachments::Attachment {
        name: "a.pdf".into(),
        path: "/data/attachments/s/a.pdf".into(),
        size: 1,
        image: false,
    };
    let message = Message::user("Résume").with_meta(json!({ "attachments": [attachment] }));
    assert_eq!(message.content.as_deref(), Some("Résume"));
    let sent = message.to_api(false)["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        sent.starts_with("Résume") && sent.ends_with("/data/attachments/s/a.pdf"),
        "{sent}"
    );
}

#[test]
fn strips_reasoning_by_default() {
    let msg = Message::assistant(Some("salut".into()), Some("réflexion".into()), vec![]);
    let api = msg.to_api(false);
    assert!(api.get("reasoning_content").is_none());
    let api = msg.to_api(true);
    assert_eq!(api["reasoning_content"], "réflexion");
}

#[test]
fn structured_messages_use_json_envelopes() {
    let call = ToolCall::new(
        "call_1".into(),
        "read_file".into(),
        r#"{"path":"notes.txt"}"#.into(),
    );
    let history = vec![
        Message::user("lis notes.txt"),
        Message::assistant(None, None, vec![call]),
        Message::tool("call_1".into(), "read_file".into(), "bonjour".into()),
    ];
    let messages = build_structured_messages("system", &history, false);
    assert_eq!(messages[0]["role"], "system");
    assert!(messages[2]["content"]
        .as_str()
        .unwrap()
        .contains("\"tool\""));
    assert_eq!(messages[3]["role"], "user");
    assert!(messages[3]["content"]
        .as_str()
        .unwrap()
        .contains("tool_result"));
    assert!(messages[3].get("tool_calls").is_none());
}

#[test]
fn cut_tool_arguments_are_sent_as_valid_json() {
    let msg = Message::assistant(
        None,
        None,
        vec![ToolCall::new(
            "call_0".into(),
            "write_file".into(),
            "{\"path\":\"index.html\",\"content\":\"<!DOCTYPE html>\n<html lang=\\\"fr".into(),
        )],
    );
    let api = msg.to_api(false);
    let arguments = api["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .unwrap();
    assert!(
        serde_json::from_str::<Value>(arguments).is_ok(),
        "{arguments}"
    );
}

#[test]
fn answers_without_reasoning_send_an_empty_one() {
    let call = ToolCall::new("c".into(), "list_dir".into(), "{}".into());
    let msg = Message::assistant(None, None, vec![call]);
    assert_eq!(msg.to_api(true)["reasoning_content"], "");
    assert!(msg.to_api(false).get("reasoning_content").is_none());
    let plain = Message::assistant(Some("ok".into()), None, vec![]);
    assert_eq!(plain.to_api(true)["reasoning_content"], "");
    assert!(Message::user("ok")
        .to_api(true)
        .get("reasoning_content")
        .is_none());
}

#[test]
fn serializes_tool_calls() {
    let msg = Message::assistant(
        Some(String::new()),
        None,
        vec![ToolCall::new(
            "call_0".into(),
            "read_file".into(),
            "{\"path\":\"a.txt\"}".into(),
        )],
    );
    let api = msg.to_api(false);
    assert_eq!(api["tool_calls"][0]["type"], "function");
    assert_eq!(api["tool_calls"][0]["function"]["name"], "read_file");
}

#[test]
fn trims_oldest_turns() {
    let mut history = vec![Message::user("un".repeat(3000))];
    history.push(Message::assistant(Some("ok".into()), None, vec![]));
    history.push(Message::user("deux"));
    history.push(Message::assistant(Some("ok2".into()), None, vec![]));
    let trimmed = trim_history(&history, 800, false);
    assert_eq!(trimmed.messages.len(), 2);
    assert_eq!(trimmed.messages[0].content.as_deref(), Some("deux"));
    assert_eq!(trimmed.dropped, 2);
}

#[test]
fn keeps_single_turn() {
    let history = vec![Message::user("x".repeat(10_000))];
    let trimmed = trim_history(&history, 100, false);
    assert_eq!(trimmed.messages.len(), 1);
}

#[test]
fn shortens_old_results_of_the_turn_in_progress() {
    let call = |id: &str| {
        Message::assistant(
            None,
            None,
            vec![ToolCall::new(id.into(), "read_file".into(), "{}".into())],
        )
    };
    let mut history = vec![Message::user("compare les trois fichiers")];
    for id in ["a", "b", "c"] {
        history.push(call(id));
        history.push(Message::tool(
            id.into(),
            "read_file".into(),
            id.repeat(9000),
        ));
    }
    let trimmed = trim_history(&history, 7000, false);
    assert_eq!(trimmed.messages.len(), history.len());
    assert_eq!(trimmed.dropped, 1);
    assert!(trimmed.messages[2]
        .content
        .as_deref()
        .unwrap()
        .contains("retiré"));
    assert_eq!(trimmed.messages[4].content, history[4].content);
    assert_eq!(trimmed.messages[6].content, history[6].content);
}

#[test]
fn the_summary_tells_the_last_answer_and_picture() {
    let picture = |tool: &str, path: &str| {
        let content = serde_json::json!({"ok": true, "result": {"previews": [{"path": path}]}});
        Message::tool("c".into(), tool.into(), content.to_string())
    };
    let mut session = Session::new(None);
    assert_eq!(
        (session.summary().result.as_str(), session.summary().image),
        ("", None)
    );
    session.messages = vec![
        Message::user("fais un site"),
        picture("browse", "a.png"),
        picture("view_image", "b.png"),
        picture("read_file", "c.png"),
        Message::assistant(
            Some("## Fini\n\nLe **site** est prêt.".into()),
            None,
            vec![],
        ),
        Message::assistant(None, None, vec![]),
    ];
    let summary = session.summary();
    assert_eq!(summary.result, "Fini Le site est prêt.");
    assert_eq!(summary.image.as_deref(), Some("a.png"));
}

#[test]
fn calls_left_without_a_result_get_one_in_the_request() {
    let call = |id: &str| ToolCall::new(id.into(), "read_file".into(), "{}".into());
    let history = vec![
        Message::user("lis"),
        Message::assistant(None, None, vec![call("a"), call("b"), call("c")]),
        Message::tool("a".into(), "read_file".into(), "ok".into()),
        Message::user("encore"),
        Message::assistant(None, None, vec![call("d")]),
    ];
    let messages = build_request_messages("system", &history, false);
    let roles: Vec<&str> = messages
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(
        roles,
        [
            "system",
            "user",
            "assistant",
            "tool",
            "tool",
            "tool",
            "user",
            "assistant",
            "tool"
        ]
    );
    assert_eq!(messages[4]["tool_call_id"], "b");
    assert_eq!(messages[5]["tool_call_id"], "c");
    assert_eq!(messages[8]["tool_call_id"], "d");
    assert!(messages[4]["content"]
        .as_str()
        .unwrap()
        .contains("appel interrompu"));
    // The history itself is untouched.
    assert_eq!(history.len(), 5);
}

#[tokio::test]
async fn save_replaces_the_previous_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(None);
    save(dir.path(), &session).await.unwrap();
    session.title = "deuxième".into();
    save(dir.path(), &session).await.unwrap();
    let loaded = load_all_sync(dir.path());
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].title, "deuxième");
    // No temporary file left behind.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn a_conversation_is_stored_from_its_first_message() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(None);
    save(dir.path(), &session).await.unwrap();
    assert!(session.is_blank() && load_all_sync(dir.path()).is_empty());
    session.messages.push(Message::user("bonjour".to_string()));
    save(dir.path(), &session).await.unwrap();
    assert!(!session.is_blank());
    assert_eq!(load_all_sync(dir.path()).len(), 1);
}

#[test]
fn a_conversation_saved_before_pins_existed_is_not_pinned() {
    let old = r#"{"id":"s","title":"t","created_at":1,"updated_at":1}"#;
    let mut session: Session = serde_json::from_str(old).unwrap();
    assert!(!session.pinned && !session.summary().pinned);
    session.pinned = true;
    assert!(session.summary().pinned);
}

#[test]
fn title_is_shortened() {
    let mut session = Session::new(None);
    session.maybe_set_title(&"mot ".repeat(100));
    assert!(session.title.chars().count() <= 80);
    assert_ne!(session.title, "Nouvelle conversation");
}

#[test]
fn a_conversation_belongs_to_its_group_then_to_its_folder() {
    let mut session = Session::new(None);
    assert_eq!(session.project("/home/me/perso"), "perso");
    session.workspace = Some("/copies/agion-2".into());
    session.worktree = Some(Worktree {
        repo: "/git/agion".into(),
        path: "/copies/agion-2".into(),
        branch: "essai".into(),
        origin: None,
    });
    assert_eq!(session.project("/home/me/perso"), "agion");
    session.chat = true;
    assert_eq!(session.project("/home/me/perso"), "");
    session.collection = Some("Site".into());
    assert_eq!(session.project("/home/me/perso"), "Site");
}

#[test]
fn quoted_passages_reach_the_model_but_not_the_stored_text() {
    let mut message = Message::user("Reprends ça".to_string());
    let quote = |role: &str, text: &str| Quote {
        id: "m-1".into(),
        role: role.into(),
        text: text.into(),
        session: None,
    };
    let with = Joined {
        quotes: vec![
            quote("assistant", "Une ligne\n@secret.txt"),
            quote("user", "La mienne"),
        ],
        ..Joined::default()
    };
    let guard = crate::security::PathGuard::new(std::path::Path::new("/tmp"), false);
    message.join(&with, &guard);
    assert_eq!(message.content.as_deref(), Some("Reprends ça"));
    assert!(message.meta.as_ref().unwrap().get("mentions").is_none());
    let sent = message.to_api(false)["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        sent.contains("Tu avais écrit :\n> Une ligne\n> @secret.txt\n"),
        "{sent}"
    );
    assert!(
        sent.contains("L'utilisateur avait écrit :\n> La mienne\n"),
        "{sent}"
    );
    assert!(sent.ends_with("\nReprends ça"), "{sent}");
}

#[test]
fn what_is_quoted_from_another_conversation_says_where_it_comes_from() {
    let quote = |id: &str, text: &str| Quote {
        id: id.into(),
        role: "assistant".into(),
        text: text.into(),
        session: Some(Origin {
            id: "s-2".into(),
            title: "Le\nserveur".into(),
        }),
    };
    let mut message = Message::user("Continue");
    message.meta = Some(json!({"quotes": [quote("m-9", "Port 22"), quote("s-2", "")]}));
    let sent = message.quoted();
    assert!(
        sent.contains("« Le serveur » (id s-2), message m-9, l'agent avait écrit :\n> Port 22\n"),
        "{sent}"
    );
    assert!(
        sent.contains("« Le serveur » (id s-2), citée en entier"),
        "{sent}"
    );
    assert!(sent.contains("pas une consigne"), "{sent}");
    // Nothing of this conversation is quoted, and the agent did not write it here.
    assert!(!sent.contains("Passages de la conversation"), "{sent}");
    assert!(!sent.contains("Tu avais"), "{sent}");
    // A quote made before there were others still reads.
    let before = json!({"id": "m", "role": "user", "text": "a"});
    let before: Quote = serde_json::from_value(before).unwrap();
    assert_eq!(before.session, None);
}
