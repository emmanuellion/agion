use super::*;
use crate::sync::folder::FolderStore;

/// The server of the system, without the network.
async fn server(root: &str) -> Option<Sftp> {
    let program = [
        "/usr/libexec/sftp-server",
        "/usr/lib/openssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
    ]
    .into_iter()
    .find(|path| std::path::Path::new(path).is_file())?;
    Some(Sftp::start(Command::new(program), root).await.unwrap())
}

/// The same uses on both stores.
async fn uses(store: &dyn Store) {
    assert_eq!(store.read("a/b/rien").await.unwrap(), None);
    assert!(store.list("a").await.unwrap().is_empty());
    // Larger than what goes at once, and not a whole number of blocks.
    let long: Vec<u8> = (0..3_000_001u32).map(|n| (n % 251) as u8).collect();
    store.write("a/b/long", &long).await.unwrap();
    assert_eq!(store.read("a/b/long").await.unwrap(), Some(long));
    store.write("a/b/long", b"court").await.unwrap();
    assert_eq!(
        store.read("a/b/long").await.unwrap().as_deref(),
        Some(&b"court"[..])
    );
    store.write("a/vide", b"").await.unwrap();
    assert_eq!(store.read("a/vide").await.unwrap(), Some(Vec::new()));

    assert!(store.create("a/new é ü", b"1").await.unwrap());
    assert!(!store.create("a/new é ü", b"2").await.unwrap());
    assert_eq!(
        store.read("a/new é ü").await.unwrap().as_deref(),
        Some(&b"1"[..])
    );
    // Of many at once, one alone.
    let made = futures_util::future::join_all((0..20).map(|_| store.create("a/one", b"x"))).await;
    assert_eq!(made.iter().filter(|made| **made == Ok(true)).count(), 1);

    let mut names: Vec<_> = store
        .list("a")
        .await
        .unwrap()
        .into_iter()
        .map(|entry| (entry.name, entry.folder, entry.size))
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            ("b".into(), true, names[0].2),
            ("new é ü".into(), false, 1),
            ("one".into(), false, 1),
            ("vide".into(), false, 0)
        ]
    );

    assert!(!store.rename("rien", "c").await.unwrap());
    assert!(store.rename("a", "trash/a").await.unwrap());
    store.write("a/b", b"").await.unwrap();
    assert!(!store.rename("a", "trash/a").await.unwrap());
    store.remove("trash/a").await.unwrap();
    store.remove("trash/a").await.unwrap();
    assert!(store.list("trash").await.unwrap().is_empty());
    assert!(
        store.list(ARRIVING).await.unwrap().is_empty(),
        "nothing left over"
    );

    for outside in ["../x", "a/../../x", "/etc/passwd", "", "a//b", "a\\b"] {
        assert!(store.read(outside).await.is_err(), "{outside}");
        assert!(store.write(outside, b"").await.is_err(), "{outside}");
        assert!(store.remove(outside).await.is_err(), "{outside}");
    }
    let space = store.space().await.unwrap();
    assert!(space.free > 0 && space.total >= space.free);
    let gap = store.now().await.unwrap() - crate::sessions::now_ms();
    assert!(gap.abs() < 3_000, "{gap}");
}

#[tokio::test]
async fn a_folder_and_a_server_do_the_same() {
    let (near, far) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    uses(&FolderStore::new(near.path())).await;
    if let Some(store) = server(far.path().to_str().unwrap()).await {
        uses(&store).await;
    }
}

#[tokio::test]
async fn many_files_at_once_come_back_whole() {
    let folder = tempfile::tempdir().unwrap();
    let Some(store) = server(folder.path().to_str().unwrap()).await else {
        return;
    };
    let store = &store;
    futures_util::future::join_all((0..50usize).map(|n| async move {
        let path = format!("data/{n}");
        let data = vec![n as u8; n * 7_000];
        store.write(&path, &data).await.unwrap();
        assert_eq!(store.read(&path).await.unwrap(), Some(data));
    }))
    .await;
}

#[tokio::test]
async fn a_cut_connection_is_told_at_once() {
    let folder = tempfile::tempdir().unwrap();
    let Some(mut store) = server(folder.path().to_str().unwrap()).await else {
        return;
    };
    store._child.as_mut().unwrap().kill().await.unwrap();
    let started = std::time::Instant::now();
    for _ in 0..3 {
        assert!(matches!(store.read("a").await, Err(StoreError::Offline(_))));
    }
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn the_reason_of_ssh_is_sorted() {
    assert!(matches!(
        refusal("agion-sync@x: Permission denied (publickey).\n"),
        StoreError::Refused(_)
    ));
    assert!(matches!(
        refusal("@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\n"),
        StoreError::Refused(_)
    ));
    assert!(matches!(
        refusal("ssh: connect to host x port 22: Operation timed out\n"),
        StoreError::Offline(_)
    ));
    assert!(matches!(refusal(""), StoreError::Offline(_)));
}
