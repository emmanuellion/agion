use super::*;

#[test]
fn only_the_whole_secret_opens() {
    assert!(same("abc", "abc"));
    for (given, secret) in [("", ""), ("ab", "abc"), ("abd", "abc"), ("abcd", "abc")] {
        assert!(!same(given, secret), "{given} {secret}");
    }
}

#[test]
fn the_command_line_is_read() {
    let read = |line: &str| options(line.split_whitespace().map(String::from).collect());
    let found = read("adresse --port 9000 --donnees /srv/agion")
        .ok()
        .unwrap();
    assert_eq!((found.command.as_str(), found.port), ("adresse", 9000));
    assert!(found.data_dir.unwrap().ends_with("srv/agion"));
    assert_eq!(read("").ok().unwrap().port, PORT);
    for wrong in [
        "--port",
        "--port 0",
        "--port x",
        "--listen 0.0.0.0",
        "autre",
    ] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn the_access_key_is_made_once_and_can_be_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    let key = access_key(&dir).unwrap();
    assert_eq!(key.len(), 64);
    assert_eq!(access_key(&dir).unwrap(), key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(key_file(&dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_ne!(new_key(&dir).unwrap(), key);
    assert_ne!(access_key(&dir).unwrap(), key);
    // An empty file is no key: nobody gets in with nothing.
    std::fs::write(key_file(&dir), "").unwrap();
    assert_eq!(access_key(&dir).unwrap().len(), 64);
}

#[test]
fn a_browser_gets_what_it_missed_or_is_told_to_begin_again() {
    let events = Events::default();
    for text in ["a", "b", "c"] {
        events.push(&format!("\"event\":\"{text}\""));
    }
    let (lines, last) = events.after(1).unwrap();
    assert_eq!(last, 3);
    assert_eq!(
        lines.concat(),
        b"{\"n\":2,\"event\":\"b\"}\n{\"n\":3,\"event\":\"c\"}\n"
    );
    assert_eq!(events.after(3).unwrap().0.len(), 0);
    assert!(events.after(4).is_none());

    let big = format!("\"event\":\"{}\"", "x".repeat(KEPT_BYTES / 2));
    events.push(&big);
    events.push(&big);
    assert!(events.after(1).is_none());
    assert_eq!(events.after(4).unwrap().0.len(), 1);
}

#[test]
fn a_file_sent_stays_in_its_folder() {
    assert_eq!(file_name("../../etc/passwd"), "passwd");
    assert_eq!(file_name("C:\\a\\photo é.png"), "photo é.png");
    assert_eq!(file_name(".."), "fichier");
    assert_eq!(file_name("a/"), "fichier");
    let long = file_name(&"é".repeat(300));
    assert!(long.len() <= 200 && long.starts_with('é'));
}

#[test]
fn only_the_end_of_a_sign_in_is_opened() {
    assert!(returned(" http://127.0.0.1:4000/callback?code=a&state=b ").is_ok());
    assert!(returned("http://127.0.0.1:4000/callback?error=no&state=b").is_ok());
    for wrong in [
        "http://127.0.0.1:18080/v1/models",
        "http://192.168.0.1/?code=a&state=b",
        "https://127.0.0.1/?code=a&state=b",
        "http://127.0.0.1@evil.example/?code=a&state=b",
        "",
    ] {
        assert!(returned(wrong).is_err(), "{wrong}");
    }
}

#[tokio::test]
async fn a_folder_lists_its_folders_and_the_files_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["b", "A", ".cache"] {
        std::fs::create_dir(tmp.path().join(name)).unwrap();
    }
    for name in ["model.GGUF", "notes.txt"] {
        std::fs::write(tmp.path().join(name), "").unwrap();
    }
    let path = tmp.path().to_string_lossy().to_string();
    let found = list_folder(Some(path.clone()), Some(vec!["gguf".into()]))
        .await
        .unwrap();
    assert_eq!(found.folders, ["A", "b"]);
    assert_eq!(found.files, ["model.GGUF"]);
    assert!(list_folder(Some(path), None)
        .await
        .unwrap()
        .files
        .is_empty());
    assert!(list_folder(Some("/not/here".into()), None).await.is_err());
}
