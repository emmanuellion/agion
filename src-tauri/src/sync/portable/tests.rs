use super::*;
use crate::config::ApiProfile;
use crate::sessions::{ClaudeSession, ToolCall, Worktree};

const HOME: &str = "/Users/un";
const DATA: &str = "/Users/un/Library/Application Support/com.agion.app";
const WINDOWS: &str = r"C:\Users\Un Autre\AppData\Roaming\com.agion.app";

fn said(session: &Session) -> Vec<String> {
    session
        .messages
        .iter()
        .map(|message| serde_json::to_string(message).unwrap())
        .collect()
}

fn session(texts: &[String]) -> Session {
    let mut session = Session::new(None);
    session.title = "Essai".into();
    for text in texts {
        session.messages.push(Message::user(text.clone()));
        session.messages.push(Message::assistant(
            Some(text.clone()),
            Some(text.clone()),
            vec![ToolCall::new(
                "1".into(),
                "read_file".into(),
                json!({"path": text, "deep": json!({"again": text}).to_string()}).to_string(),
            )],
        ));
        session.messages.push(
            Message::tool(
                "1".into(),
                "read_file".into(),
                json!({"result": text}).to_string(),
            )
            .with_meta(json!({"args": {"path": text}})),
        );
    }
    session
}

fn there_and_back(texts: &[String], here: &str, there: &str) {
    let cfg = Config::default();
    let (here, there) = (Path::new(here), Path::new(there));
    let one = session(texts);
    let sent = pack(&one, here, &cfg).unwrap();
    let two = unpack(&sent.session, &sent.messages, None, there, &cfg).unwrap();
    let back = pack(&two, there, &cfg).unwrap();
    let three = unpack(&back.session, &back.messages, Some(&one), here, &cfg).unwrap();
    assert_eq!(relation(&one, &three), Relation::Same);
    assert_eq!(said(&three), said(&one));
    assert_eq!(back.messages, sent.messages);
    assert_eq!(pack(&three, here, &cfg).unwrap().print, sent.print);
}

#[test]
fn paths_follow_and_the_rest_does_not_change() {
    let texts: Vec<String> = [
        "Bonjour é ü 漢字 \u{1F600}\n\t\"cité\" \\ fin",
        "{agion-data:0}/images/x.png et {agion-data:x} {agion-data:",
        "voir {D}/images/a.png, {D}/config.json et {D}.bak",
        "![a]({D}/attachments/1/mon fichier (2).pdf) {D}{D}/images/b",
        "file:///{L}/previews/x/y.png",
    ]
    .into_iter()
    .map(|text| {
        text.replace("{D}", DATA)
            .replace("{L}", &DATA.replace(' ', "%20"))
    })
    .collect();
    there_and_back(&texts[..4], DATA, "/home/deux/.local/share/com.agion.app");
    there_and_back(&texts, DATA, "/Users/trois é/a b/com.agion.app");

    let sent = pack(&session(&texts), Path::new(DATA), &Config::default()).unwrap();
    let all = String::from_utf8(sent.messages.concat()).unwrap();
    assert!(!all.contains(&format!("{DATA}/images")));
    assert!(
        all.contains(&format!("{DATA}/config.json")),
        "only its files"
    );
}

#[test]
fn from_windows_the_paths_open_here() {
    if cfg!(windows) {
        return;
    }
    let path = format!(r"{WINDOWS}\images\a b.png");
    let one = session(&[path, format!("suite {WINDOWS}\\images\\c.png\nligne")]);
    let cfg = Config::default();
    let sent = pack(&one, Path::new(WINDOWS), &cfg).unwrap();
    let two = unpack(&sent.session, &sent.messages, None, Path::new(DATA), &cfg).unwrap();
    let wanted = format!("{DATA}/images/a b.png");
    assert_eq!(two.messages[0].content.as_deref(), Some(wanted.as_str()));
    let call = &two.messages[1].tool_calls.as_ref().unwrap()[0];
    let args: Value = serde_json::from_str(&call.function.arguments).unwrap();
    assert_eq!(args["path"], json!(wanted));
    let deep: Value = serde_json::from_str(args["deep"].as_str().unwrap()).unwrap();
    assert_eq!(deep["again"], json!(wanted));
    assert_eq!(
        two.messages[3].content.as_deref(),
        Some(format!("suite {DATA}/images/c.png\nligne").as_str())
    );
}

#[test]
fn from_here_the_paths_open_on_windows() {
    let one = session(&[format!("{DATA}/images/a b.png")]);
    let cfg = Config::default();
    let sent = pack(&one, Path::new(DATA), &cfg).unwrap();
    let two = unpack(
        &sent.session,
        &sent.messages,
        None,
        Path::new(WINDOWS),
        &cfg,
    )
    .unwrap();
    let call = &two.messages[1].tool_calls.as_ref().unwrap()[0];
    let args: Value = serde_json::from_str(&call.function.arguments).unwrap();
    let wanted = format!("{}/images/a b.png", WINDOWS.replace('\\', "/"));
    assert_eq!(args["path"], json!(wanted));
    let back = pack(&two, Path::new(WINDOWS), &cfg).unwrap();
    assert_eq!(back.messages, sent.messages);
    // And what Windows wrote itself comes back to it as it was.
    let own = session(&[format!("{WINDOWS}\\images\\a.png")]);
    let sent = pack(&own, Path::new(WINDOWS), &cfg).unwrap();
    let again = unpack(
        &sent.session,
        &sent.messages,
        None,
        Path::new(WINDOWS),
        &cfg,
    )
    .unwrap();
    assert_eq!(said(&again), said(&own));
    let here = unpack(&sent.session, &sent.messages, None, Path::new(DATA), &cfg).unwrap();
    assert_eq!(relation(&here, &here), Relation::Same);
}

#[test]
fn any_text_comes_back() {
    // Pieces that could be mistaken for one another, put together at random.
    let windows = WINDOWS.replace('\\', "\\\\");
    let pieces = [
        DATA,
        "/images/",
        "/attachments/",
        "\\",
        "\"",
        "{agion-data:",
        "0}",
        "x}",
        "l}",
        "}",
        "\n",
        "é",
        " ",
        "%20",
        WINDOWS,
        &windows,
        "previews",
        "/",
        "\u{1F600}",
        "a.png",
        "\u{0}",
    ];
    let mut seed = 42u64;
    let mut next = |below: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    for _ in 0..400 {
        let texts: Vec<String> = (0..3)
            .map(|_| (0..next(12)).map(|_| pieces[next(pieces.len())]).collect())
            .collect();
        there_and_back(&texts, DATA, "/home/deux é/a b/com.agion.app");
    }
}

#[test]
fn one_more_message_changes_the_last_part_only() {
    let texts: Vec<String> = (0..300)
        .map(|n| format!("{n} {}", "a".repeat(900)))
        .collect();
    let mut one = session(&texts);
    let cfg = Config::default();
    let before = pack(&one, Path::new(DATA), &cfg).unwrap().messages;
    assert!(before.len() > 3);
    for _ in 0..25 {
        one.messages
            .extend((0..10).map(|_| Message::user("encore")));
        let after = pack(&one, Path::new(DATA), &cfg).unwrap().messages;
        assert_eq!(after[..before.len() - 1], before[..before.len() - 1]);
    }
}

fn profile(id: &str, url: &str, model: &str) -> ApiProfile {
    ApiProfile {
        id: id.into(),
        name: format!("Connexion {id}"),
        base_url: url.into(),
        model: model.into(),
        api_key: "sk-secret-très-secret".into(),
        ..ApiProfile::default()
    }
}

#[test]
fn what_belongs_to_a_computer_stays_there() {
    let (mut here, mut there) = (Config::default(), Config::default());
    here.model.profiles = vec![profile("un", "https://a/v1", "m")];
    there.model.profiles = vec![
        profile("x", "https://b/v1", "m"),
        profile("deux", "https://a/v1", "m"),
    ];
    let mut one = session(&["a".into(), "b".into()]);
    one.workspace = Some(format!("{HOME}/wt/copie"));
    one.worktree = Some(Worktree {
        repo: format!("{HOME}/git/projet"),
        path: format!("{HOME}/wt/copie"),
        branch: "b".into(),
        origin: Some(format!("{HOME}/git/projet")),
    });
    one.claude = Some(ClaudeSession {
        id: "local".into(),
        agent: String::new(),
        seen: 2,
        folder: HOME.into(),
        tokens: 0,
        fork: false,
    });
    one.keep_warm = true;
    one.draft = Some("brouillon".into());
    one.choice = Some(SessionModel {
        profile: "un".into(),
        model: "m".into(),
        ..SessionModel::default()
    });
    let sent = pack_from(&one, Path::new(DATA), &here, Some(Path::new(HOME))).unwrap();
    let text = sent.session.to_string();
    for hidden in ["sk-secret", "brouillon", "wt/copie", "\"local\"", HOME] {
        assert!(!text.contains(hidden), "{hidden}");
    }
    let elsewhere = Some(Path::new("/home/deux"));
    let mut two = unpack_to(
        &sent.session,
        &sent.messages,
        None,
        Path::new("/d"),
        &there,
        elsewhere,
    )
    .unwrap();
    let project = Path::new("/home/deux").join("git").join("projet");
    assert_eq!(two.workspace.as_deref(), project.to_str());
    assert_eq!(two.choice.as_ref().unwrap().profile, "deux");
    assert!(two.claude.is_none() && !two.keep_warm && two.worktree.is_none());

    // And back, longer: this computer finds its own again.
    two.messages.push(Message::user("c"));
    let back = pack_from(&two, Path::new("/d"), &there, elsewhere).unwrap();
    let again = unpack_to(
        &back.session,
        &back.messages,
        Some(&one),
        Path::new(DATA),
        &here,
        Some(Path::new(HOME)),
    )
    .unwrap();
    assert_eq!(again.choice, one.choice);
    assert_eq!(again.workspace, one.workspace);
    assert_eq!(again.worktree, one.worktree);
    assert!(again.keep_warm);
    assert_eq!(again.claude.as_ref().map(|kept| kept.seen), Some(2));
    assert_eq!(relation(&again, &one), Relation::Ahead);
    assert_eq!(relation(&one, &again), Relation::Behind);

    // Of another past, the session of the agent is not its own any more.
    one.messages[0].content = Some("autre".into());
    let again = unpack_to(
        &back.session,
        &back.messages,
        Some(&one),
        Path::new(DATA),
        &here,
        None,
    )
    .unwrap();
    assert!(again.claude.is_none());
    assert_eq!(relation(&again, &one), Relation::Apart);
}

#[test]
fn a_newer_or_broken_one_is_refused() {
    let cfg = Config::default();
    let sent = pack(&session(&["a".into()]), Path::new(DATA), &cfg).unwrap();
    let read = |session: &Value, messages: &[Vec<u8>]| {
        unpack(session, messages, None, Path::new(DATA), &cfg)
    };
    let mut newer = sent.session.clone();
    newer["format"] = json!(2);
    assert!(read(&newer, &sent.messages)
        .unwrap_err()
        .contains("plus récente"));
    let mut outside = sent.session.clone();
    outside["id"] = json!("../../x");
    assert!(read(&outside, &sent.messages).is_err());
    let cut = sent.messages[0][..sent.messages[0].len() - 9].to_vec();
    assert!(read(&sent.session, &[cut]).is_err());
}

#[test]
fn files_come_with_it_and_nothing_else() {
    let folder = tempfile::tempdir().unwrap();
    let data = folder.path();
    let put = |name: &str| {
        let path = data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, name).unwrap();
    };
    let mut one = session(&[]);
    let own = format!("attachments/{}/note (1).txt", one.id);
    for name in [
        own.as_str(),
        "attachments/autre/x",
        "images/a.png",
        "images/b.png",
        "previews/p/c d.html",
        "config.json",
        "images/seul.png",
    ] {
        put(name);
    }
    let at = |name: &str| data.join(name).to_string_lossy().into_owned();
    one.messages.push(Message::user(format!(
        "![x]({}) et {} {} {} {}",
        at("images/a.png"),
        at("images/b.png"),
        at("images/absent.png"),
        at("images/../config.json"),
        at("config.json")
    )));
    one.messages.push(Message::tool(
        "1".into(),
        "t".into(),
        json!({"path": at("previews/p/c d.html")}).to_string(),
    ));
    let names: Vec<String> = pack(&one, data, &Config::default())
        .unwrap()
        .files
        .into_iter()
        .map(|file| file.name)
        .collect();
    assert_eq!(
        names,
        [
            own.as_str(),
            "images/a.png",
            "images/b.png",
            "previews/p/c d.html"
        ]
    );
    for name in names {
        assert!(safe_name(&name, &one.id));
    }
    for name in [
        "config.json",
        "images/../config.json",
        "images/a/b.png",
        "/images/a",
        "images/",
        "images/.a",
        "attachments/autre/x",
        "images/a\\b",
        "images/a:b",
        "images/nul.png",
        "sessions/a.json",
        "images/a\n",
    ] {
        assert!(!safe_name(name, &one.id), "{name}");
    }
}

/// `AGION_SESSIONS_TEST=<folder of sessions>`: real ones, read only. Shows numbers.
#[test]
#[ignore]
fn real_conversations_come_back() {
    let folder = std::env::var("AGION_SESSIONS_TEST").unwrap();
    let data = std::env::var("AGION_DATA_TEST").unwrap();
    let cfg = Config::default();
    for one in crate::sessions::load_all_sync(Path::new(&folder)) {
        let started = std::time::Instant::now();
        let sent = pack(&one, Path::new(&data), &cfg).unwrap();
        let packed = started.elapsed();
        let there = Path::new("/home/autre/com.agion.app");
        let two = unpack(&sent.session, &sent.messages, None, there, &cfg).unwrap();
        let back = pack(&two, there, &cfg).unwrap();
        let three = unpack(
            &back.session,
            &back.messages,
            Some(&one),
            Path::new(&data),
            &cfg,
        )
        .unwrap();
        assert_eq!(said(&three), said(&one));
        assert_eq!(back.messages, sent.messages);
        println!(
            "{} messages, {} Ko, {} parties, {} fichiers, {packed:?}",
            one.messages.len(),
            sent.messages.iter().map(Vec::len).sum::<usize>() / 1024,
            sent.messages.len(),
            sent.files.len()
        );
    }
}
