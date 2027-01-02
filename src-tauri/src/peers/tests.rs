use super::*;

fn git(dir: &Path, name: &str) -> PathBuf {
    let repo = dir.join(name);
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join("src")).unwrap();
    repo.canonicalize().unwrap()
}

fn conversation(title: &str, folder: &Path, request: &str) -> Session {
    let mut session = Session::new(None);
    session.title = title.into();
    session.workspace = Some(folder.to_string_lossy().to_string());
    session.messages.push(Message::user(request));
    session
}

async fn state(dir: &Path, sessions: &[&Session]) -> AppState {
    let state = crate::commands::test_state(dir.join("data"), sessions[0]);
    for session in sessions {
        state
            .sessions
            .write()
            .await
            .insert(session.id.clone(), (*session).clone());
        state.running.lock().await.insert(session.id.clone());
    }
    state
}

fn write(state: &AppState, session: &Session, file: &Path) {
    crate::backup::snapshot(
        &state.paths.data_dir,
        &session.id,
        &[file],
        "écriture de fichier",
    )
    .unwrap();
    touched(&session.id, &[file]);
}

fn queued(state: &AppState, session: &Session) -> Vec<String> {
    let messages = state
        .pending
        .lock()
        .unwrap()
        .remove(&session.id)
        .unwrap_or_default();
    messages
        .into_iter()
        .filter_map(|message| message.content)
        .collect()
}

static GO: AtomicBool = AtomicBool::new(false);

#[tokio::test]
async fn a_conversation_sees_those_of_its_project_even_started_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let (agion, captation, other) = (
        git(dir.path(), "agion"),
        git(dir.path(), "captation"),
        git(dir.path(), "autre"),
    );
    let me = conversation("Moi", &agion.join("src"), "Analyse");
    // Its folder is another project, but it changes files of this one.
    let guest = conversation("Ça", &captation, "Importe les skills");
    let stranger = conversation("Ailleurs", &other, "Rien à voir");
    let state = state(dir.path(), &[&me, &guest, &stranger]).await;
    let seen = see(&state, &me.id, &json!({})).await.unwrap();
    assert_eq!(seen["conversations"], json!([]), "{seen}");

    write(&state, &guest, &agion.join("src").join("skills.rs"));
    let seen = see(&state, &me.id, &json!({})).await.unwrap();
    let list = seen["conversations"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{seen}");
    assert_eq!(
        (&list[0]["title"], &list[0]["state"], &list[0]["request"]),
        (
            &json!("Ça"),
            &json!("running"),
            &json!("Importe les skills")
        )
    );
    assert!(list[0]["files_changed"][0]
        .as_str()
        .unwrap()
        .ends_with("skills.rs"));

    let whole = see(&state, &me.id, &json!({"id": guest.id})).await.unwrap();
    assert_eq!(whole["lines"], json!([{"user": "Importe les skills"}]));
    assert!(see(&state, &me.id, &json!({"id": stranger.id}))
        .await
        .is_err());
    assert!(tell(
        &state,
        &me.id,
        &json!({"id": stranger.id, "message": "Salut"}),
        &GO
    )
    .await
    .is_err());
}

#[tokio::test]
async fn a_message_reaches_the_other_one_and_its_answer_ends_the_wait() {
    let dir = tempfile::tempdir().unwrap();
    let repo = git(dir.path(), "projet");
    let (a, b) = (
        conversation("A", &repo, "Un"),
        conversation("B", &repo, "Deux"),
    );
    let state = state(dir.path(), &[&a, &b]).await;
    let (ask, answer) = (
        json!({"id": b.id, "message": "Qui prend api.ts ?", "wait_secs": 30}),
        json!({"id": a.id, "message": "Moi."}),
    );
    let (asked, answered) = tokio::join!(tell(&state, &a.id, &ask, &GO), async {
        while !state.pending.lock().unwrap().contains_key(&b.id) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tell(&state, &b.id, &answer, &GO).await
    });
    assert_eq!(asked.unwrap()["answered"], true);
    answered.unwrap();
    let read = queued(&state, &b);
    assert!(
        read[0].starts_with("(Agion) Message de la conversation « A »")
            && read[0].contains("Qui prend api.ts ?"),
        "{read:?}"
    );
    assert!(read[0].contains("pas de l'utilisateur"));
    assert!(queued(&state, &a)[0].contains("Moi."));

    // Not forever, and not to one that stopped.
    let more = json!({"id": b.id, "message": "Merci"});
    for _ in 1..MAX_SENT {
        tell(&state, &a.id, &more, &GO).await.unwrap();
    }
    assert!(tell(&state, &a.id, &more, &GO)
        .await
        .unwrap_err()
        .contains("déjà"));
    state.running.lock().await.remove(&a.id);
    assert!(tell(&state, &b.id, &answer, &GO)
        .await
        .unwrap_err()
        .contains("ne travaille plus"));
    left(&a.id);
    left(&b.id);
}

#[tokio::test]
async fn a_file_two_conversations_change_is_told_once_to_the_second() {
    let dir = tempfile::tempdir().unwrap();
    let repo = git(dir.path(), "projet");
    let (a, b) = (
        conversation("A", &repo, "Un"),
        conversation("B", &repo, "Deux"),
    );
    let state = state(dir.path(), &[&a, &b]).await;
    let file = repo.join("src").join("api.ts");
    write(&state, &a, &file);
    write(&state, &a, &file);
    assert!(notice(&state, &a.id).is_none());
    write(&state, &b, &file);
    let told = notice(&state, &b.id).unwrap().content.unwrap();
    assert!(
        told.starts_with("(Agion) ") && told.contains("api.ts : « A »"),
        "{told}"
    );
    write(&state, &b, &file);
    assert!(notice(&state, &b.id).is_none());
    // The first one learns it when it comes back to the file.
    write(&state, &a, &file);
    assert!(notice(&state, &a.id)
        .unwrap()
        .content
        .unwrap()
        .contains("« B »"));

    left(&a.id);
    write(&state, &b, &file);
    assert!(notice(&state, &b.id).is_none());
    left(&b.id);
}

#[test]
fn what_another_writes_during_a_command_is_not_counted_for_it() {
    let change = |session: &str, command, path: &str| crate::backup::Change {
        session: session.into(),
        command,
        paths: vec![path.into()],
    };
    let files = files_by_session(vec![
        change("a", true, "/p/b.rs"),
        change("a", true, "/p/a.lock"),
        change("b", false, "/p/b.rs"),
    ]);
    assert_eq!(files["a"], [PathBuf::from("/p/a.lock")]);
    assert_eq!(files["b"], [PathBuf::from("/p/b.rs")]);
}

#[tokio::test]
async fn a_conversation_the_user_quotes_is_read_whatever_its_project_and_age() {
    let dir = tempfile::tempdir().unwrap();
    let (agion, other) = (git(dir.path(), "agion"), git(dir.path(), "autre"));
    let mut me = conversation("Moi", &agion, "Reprends ce qu'on avait dit");
    let mut old = conversation("Ancienne", &other, "ligne 1");
    for at in 2..=40 {
        old.messages.push(Message::user(format!("ligne {at}")));
    }
    old.messages[19].content = Some("x".repeat(5_000));
    old.updated_at = 0;
    let secret = conversation("Autre", &other, "Jamais citée");
    me.messages[0].meta = Some(json!({"quotes": [
        {"id": old.id, "role": "user", "text": "", "session": {"id": old.id, "title": "Ancienne"}},
        {"id": "m", "role": "user", "text": "a", "session": {"id": "partie", "title": "Partie"}},
    ]}));
    let state = state(dir.path(), &[&me, &old, &secret]).await;
    state.running.lock().await.clear();

    let end = see(&state, &me.id, &json!({"id": old.id})).await.unwrap();
    assert_eq!(end["first_line"], 29, "{end}");
    assert_eq!(end["lines"][11], json!({"user": "ligne 40"}));
    let start = json!({"id": old.id, "from": 1});
    let start = see(&state, &me.id, &start).await.unwrap();
    assert_eq!(start["lines"][0], json!({"user": "ligne 1"}));
    // Around a message, which is given longer than the others.
    let around = json!({"id": old.id, "message": old.messages[19].id});
    let around = see(&state, &me.id, &around).await.unwrap();
    assert_eq!(around["first_line"], 14);
    assert_eq!(around["lines"][6]["user"].as_str().unwrap().len(), 5_000);

    for (id, why) in [(secret.id.as_str(), UNKNOWN), ("partie", "supprimée")] {
        let refused = see(&state, &me.id, &json!({"id": id})).await.unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
    // Quoted is not at work with: nothing is sent there.
    let hello = json!({"id": old.id, "message": "Salut"});
    assert!(tell(&state, &me.id, &hello, &GO).await.is_err());
}
