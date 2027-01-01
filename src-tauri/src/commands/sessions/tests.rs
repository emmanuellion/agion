use super::*;
use crate::commands::test_state as state;
use crate::sessions::Message;

#[test]
fn only_a_plain_hex_colour_is_kept() {
    assert!(is_color("#2f855A"));
    for text in ["", "red", "#fff", "2f855a", "#2f855g", "#2f855a;x", "#éééé"] {
        assert!(!is_color(text), "{text}");
    }
}

#[test]
fn a_free_talk_starts_from_home_unless_the_agent_is_held_in_its_folder() {
    let mut cfg = Config::default();
    let mut session = Session::new(None);
    assert_eq!(folder_of(&cfg, &session), None);
    session.chat = true;
    let home = dirs::home_dir().map(|home| home.to_string_lossy().to_string());
    cfg.agent.sandbox_enabled = false;
    cfg.agent.restrict_to_workspace = false;
    assert_eq!(folder_of(&cfg, &session), home);
    cfg.agent.restrict_to_workspace = true;
    assert_eq!(folder_of(&cfg, &session), None);
    cfg.agent.restrict_to_workspace = false;
    cfg.agent.sandbox_enabled = true;
    assert_eq!(folder_of(&cfg, &session), None);
}

#[test]
fn going_back_removes_the_message_and_all_that_knew_it() {
    let mut session = Session::new(None);
    for text in ["un", "deux", "trois"] {
        session.messages.push(Message::user(text));
        session
            .messages
            .push(Message::assistant(Some(text.into()), None, Vec::new()));
    }
    session.compacted_summary = Some("un".into());
    session.summary_through = 2;
    session.shortened_through = 6;
    session.claude = Some(crate::sessions::ClaudeSession {
        id: "c".into(),
        agent: String::new(),
        seen: 6,
        folder: String::new(),
        tokens: 9,
        fork: false,
    });
    let ids: Vec<String> = session
        .messages
        .iter()
        .map(|message| message.id.clone())
        .collect();

    assert!(
        rewind(&mut session, &ids[3]).is_err(),
        "only a message of the user"
    );
    rewind(&mut session, &ids[2]).unwrap();
    assert_eq!((session.messages.len(), session.shortened_through), (2, 2));
    assert!(session.claude.is_none());
    assert!(
        session.compacted_summary.is_some(),
        "the summary only covers what stays"
    );
    rewind(&mut session, &ids[0]).unwrap();
    assert!(
        session.messages.is_empty()
            && session.compacted_summary.is_none()
            && session.summary_through == 0
    );
}

#[tokio::test]
async fn a_copy_stands_on_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(None);
    session.title = "Devis".into();
    session.pinned = true;
    let joined = crate::attachments::dir(dir.path(), &session.id).unwrap();
    let file = crate::attachments::add_data(&joined, "a.txt", b"x").unwrap();
    session
        .messages
        .push(Message::user("un").with_meta(serde_json::json!({"attachments": [file]})));
    session
        .messages
        .push(Message::assistant(Some("ok".into()), None, Vec::new()));
    session.messages.push(Message::user("deux"));
    let last = session.messages[2].id.clone();
    let state = state(dir.path().to_path_buf(), &session);

    let whole = duplicate(&state, &session.id, None).await.unwrap();
    assert_eq!(
        (whole.messages.len(), whole.title.as_str(), whole.pinned),
        (3, "Devis (copie)", false)
    );
    remove_session(&state, &session.id).await.unwrap();
    assert!(
        std::path::Path::new(&whole.messages[0].attachments()[0].path).is_file(),
        "it has its own files"
    );
    let part = duplicate(&state, &whole.id, Some(&last)).await.unwrap();
    assert_eq!(
        (part.messages.len(), part.title.as_str()),
        (2, "Devis (copie)")
    );
    assert!(part.id != whole.id && state.sessions.read().await.len() == 2);
}

#[tokio::test]
async fn a_failed_save_leaves_the_session_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new(None);
    // A file where the sessions folder should be: every save fails.
    std::fs::write(dir.path().join("sessions"), b"").unwrap();
    let state = state(dir.path().to_path_buf(), &session);
    let added = edit_session(&state, &session.id, |stored| {
        stored.messages.push(Message::user("Bonjour"));
        Ok(())
    })
    .await;
    assert!(added.is_err());
    assert!(state.sessions.read().await[&session.id].messages.is_empty());

    std::fs::remove_file(dir.path().join("sessions")).unwrap();
    edit_session(&state, &session.id, |stored| {
        stored.messages.push(Message::user("Bonjour"));
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(state.sessions.read().await[&session.id].messages.len(), 1);
    assert!(dir
        .path()
        .join("sessions")
        .join(format!("{}.json", session.id))
        .exists());
}
