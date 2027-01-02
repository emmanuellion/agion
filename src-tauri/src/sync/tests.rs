use std::time::Instant;

use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use proptest::prelude::*;

use super::folder::FolderStore;
use super::store::Space;
use super::*;
use crate::sessions::Message;

/// A server that stops answering after some calls. The last one may have been
/// done, its answer lost: what a cut looks like.
struct Flaky {
    inner: FolderStore,
    left: AtomicUsize,
    lost: bool,
}

impl Flaky {
    fn cut(&self) -> Option<bool> {
        let before = self
            .left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                Some(left.saturating_sub(1))
            })
            .unwrap();
        // Some(true): done all the same.
        match before {
            0 => Some(false),
            1 => Some(self.lost),
            _ => None,
        }
    }
}

macro_rules! through {
    ($self:ident, $call:expr) => {{
        match $self.cut() {
            None => $call.await,
            Some(done) => {
                if done {
                    let _ = $call.await;
                }
                Err(StoreError::Offline("coupure".into()))
            }
        }
    }};
}

#[async_trait]
impl Store for Flaky {
    async fn read(&self, path: &str) -> Stored<Option<Vec<u8>>> {
        through!(self, self.inner.read(path))
    }
    async fn write(&self, path: &str, data: &[u8]) -> Stored<()> {
        through!(self, self.inner.write(path, data))
    }
    async fn create(&self, path: &str, data: &[u8]) -> Stored<bool> {
        through!(self, self.inner.create(path, data))
    }
    async fn list(&self, path: &str) -> Stored<Vec<Entry>> {
        through!(self, self.inner.list(path))
    }
    async fn rename(&self, from: &str, to: &str) -> Stored<bool> {
        through!(self, self.inner.rename(from, to))
    }
    async fn remove(&self, path: &str) -> Stored<()> {
        through!(self, self.inner.remove(path))
    }
    async fn space(&self) -> Stored<Space> {
        self.inner.space().await
    }
    async fn now(&self) -> Stored<i64> {
        self.inner.now().await
    }
}

struct Computer {
    local: Local,
    sync: Arc<Syncer>,
    server: PathBuf,
    _folder: tempfile::TempDir,
}

impl Computer {
    async fn new(name: &str, server: &Path) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut cfg = Config::default();
        cfg.sync.enabled = true;
        cfg.sync.device = name.into();
        let data_dir = folder.path().join(name);
        let computer = Self {
            local: Local {
                config: Arc::new(RwLock::new(cfg)),
                sessions: Arc::default(),
                running: Arc::default(),
                sessions_dir: data_dir.join("sessions"),
                data_dir,
            },
            sync: Arc::default(),
            server: server.into(),
            _folder: folder,
        };
        computer.plug(usize::MAX, false).await;
        computer
    }

    async fn plug(&self, left: usize, lost: bool) {
        let cfg = self.local.config.read().await.sync.clone();
        let store = Flaky {
            inner: FolderStore::new(&self.server),
            left: AtomicUsize::new(left),
            lost,
        };
        *self.sync.link.lock().await = Some(Link {
            cfg,
            store: Arc::new(store),
            ahead: 0,
        });
    }

    async fn sync(&self) -> Status {
        self.plug(usize::MAX, false).await;
        self.sync.now(&self.local).await
    }

    /// Closed all at once, then opened again from its files.
    async fn restart(&mut self) {
        let mut stored = HashMap::new();
        for session in sessions::load_all_sync(&self.local.sessions_dir) {
            stored.insert(session.id.clone(), session);
        }
        self.local.sessions = Arc::new(RwLock::new(stored));
        self.local.running = Arc::default();
        self.sync = Arc::default();
        self.sync.open(&self.local.data_dir);
        self.plug(usize::MAX, false).await;
    }

    async fn create(&self, title: &str) -> String {
        let mut session = Session::new(None);
        session.title = title.into();
        let id = session.id.clone();
        self.local
            .sessions
            .write()
            .await
            .insert(id.clone(), session);
        id
    }

    async fn say(&self, id: &str, text: &str) {
        let mut stored = self.local.sessions.write().await;
        let session = stored.get_mut(id).unwrap();
        session.messages.push(Message::user(text));
        session.updated_at += 1;
        sessions::save(&self.local.sessions_dir, session)
            .await
            .unwrap();
    }

    async fn remove(&self, id: &str) {
        self.local.sessions.write().await.remove(id);
        sessions::delete(&self.local.sessions_dir, id)
            .await
            .unwrap();
        self.sync.removed(&self.local.data_dir, true, id);
    }

    /// By conversation, what was said.
    async fn said(&self) -> BTreeMap<String, Vec<String>> {
        let stored = self.local.sessions.read().await;
        stored
            .values()
            .map(|session| (session.id.clone(), texts(session)))
            .collect()
    }

    async fn of(&self, id: &str) -> Vec<String> {
        self.said().await.remove(id).unwrap_or_default()
    }
}

fn texts(session: &Session) -> Vec<String> {
    let texts = session.messages.iter().filter_map(|m| m.content.clone());
    texts.collect()
}

async fn two() -> (tempfile::TempDir, Computer, Computer) {
    let server = tempfile::tempdir().unwrap();
    let one = Computer::new("Un", server.path()).await;
    let two = Computer::new("Deux", server.path()).await;
    (server, one, two)
}

fn settled(status: &Status) {
    assert_eq!(
        (status.phase, status.waiting, &status.error),
        (Phase::Idle, 0, &None)
    );
}

#[tokio::test]
async fn ten_times_there_and_back() {
    let (_server, one, two) = two().await;
    let id = one.create("Essai").await;
    for n in 0..10 {
        one.say(&id, &format!("un {n}")).await;
        settled(&one.sync().await);
        settled(&two.sync().await);
        assert_eq!(two.sync.from_device(&id).as_deref(), Some("Un"));
        two.say(&id, &format!("deux {n}")).await;
        settled(&two.sync().await);
        settled(&one.sync().await);
        assert_eq!(one.said().await, two.said().await);
    }
    assert_eq!(one.of(&id).await.len(), 20);
    let same = |computer: &Computer| {
        let sessions = computer.local.sessions.clone();
        let id = id.clone();
        async move { serde_json::to_string(&sessions.read().await[&id].messages).unwrap() }
    };
    assert_eq!(same(&one).await, same(&two).await);
    // Nothing more to do, nothing more is written.
    let before = one
        .sync
        .registry(&one.local.data_dir, |registry| registry.known.clone());
    one.sync().await;
    one.sync().await;
    let after = one
        .sync
        .registry(&one.local.data_dir, |registry| registry.known.clone());
    assert_eq!(before, after);
}

#[tokio::test]
async fn joined_files_follow() {
    let (_server, one, two) = two().await;
    let id = one.create("Essai").await;
    let name = format!("attachments/{id}/a b.txt");
    let (here, there) = (
        one.local.data_dir.join(&name),
        two.local.data_dir.join(&name),
    );
    write_whole(&here, b"contenu").unwrap();
    one.say(&id, &format!("voir {}", here.display())).await;
    settled(&one.sync().await);
    settled(&two.sync().await);
    assert_eq!(std::fs::read(&there).unwrap(), b"contenu");
    assert_eq!(two.of(&id).await, [format!("voir {}", there.display())]);
}

#[tokio::test]
async fn two_that_go_on_apart_are_both_kept() {
    let (_server, one, two) = two().await;
    let id = one.create("Essai").await;
    one.say(&id, "début").await;
    one.sync().await;
    two.sync().await;
    one.say(&id, "de un").await;
    two.say(&id, "de deux").await;
    tokio::join!(one.sync(), two.sync());
    for _ in 0..3 {
        one.sync().await;
        two.sync().await;
    }
    let said = one.said().await;
    assert_eq!(said, two.said().await);
    assert_eq!(said.len(), 2);
    let mut ends: Vec<_> = said.values().map(|texts| texts.join(",")).collect();
    ends.sort();
    assert_eq!(ends, ["début,de deux", "début,de un"]);
    let stored = one.local.sessions.read().await;
    assert!(stored
        .values()
        .any(|session| session.title.contains("(version de ")));
}

#[tokio::test]
async fn a_removal_goes_through_the_trash() {
    let (_server, one, two) = two().await;
    let id = one.create("Essai").await;
    one.say(&id, "début").await;
    one.sync().await;
    two.sync().await;
    one.remove(&id).await;
    settled(&one.sync().await);
    settled(&two.sync().await);
    assert!(one.said().await.is_empty() && two.said().await.is_empty());
    let room = one.sync.room(&one.local).await.unwrap();
    assert_eq!((room.sessions.len(), room.trash.len()), (0, 1));
    assert_eq!(room.trash[0].title, "Essai");

    for wrong in ["x", "../x~1", &format!("{id}~1/../..")] {
        assert!(one.sync.restore(&one.local, wrong).await.is_err());
    }
    one.sync
        .restore(&one.local, &room.trash[0].id)
        .await
        .unwrap();
    settled(&one.sync().await);
    settled(&two.sync().await);
    assert_eq!(one.of(&id).await, ["début"]);
    assert_eq!(two.of(&id).await, ["début"]);

    // Said elsewhere after the removal: it comes back to both.
    two.say(&id, "encore").await;
    one.remove(&id).await;
    one.sync().await;
    two.sync().await;
    one.sync().await;
    assert_eq!(one.of(&id).await, ["début", "encore"]);
}

#[tokio::test]
async fn one_writes_at_a_time() {
    let (_server, one, two) = two().await;
    let id = one.create("Essai").await;
    one.say(&id, "début").await;
    one.sync().await;
    two.sync().await;
    let begin = |computer: &Computer| {
        let (sync, local, id) = (computer.sync.clone(), computer.local.clone(), id.clone());
        async move {
            local.running.lock().await.insert(id.clone());
            let begun = sync.before_run(&local, &id, true).await;
            if begun.is_err() {
                local.running.lock().await.remove(&id);
            }
            begun
        }
    };
    begin(&one).await.unwrap();
    assert!(begin(&two).await.unwrap_err().contains("travaille sur Un"));
    one.say(&id, "de un").await;
    assert_eq!(one.sync().await.waiting, 1, "not while it works");
    one.local.running.lock().await.remove(&id);
    one.sync.after_run(&one.local, &id);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // The other one sees what came before its message goes.
    assert!(begin(&two).await.unwrap_err().contains("a continué sur Un"));
    assert_eq!(two.of(&id).await, ["début", "de un"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    begin(&two).await.unwrap();

    // Without the server, the message goes.
    one.plug(0, false).await;
    begin(&one).await.unwrap();
}

#[tokio::test]
async fn a_lock_left_behind_is_taken_back() {
    let (_server, one, two) = two().await;
    let id = one.create("Essai").await;
    let link = one.sync.link(&one.local).await.unwrap();
    let take = |computer: &Computer| {
        let (sync, local, link, id) = (
            computer.sync.clone(),
            computer.local.clone(),
            link.clone(),
            id.clone(),
        );
        async move {
            let (device, name) = sync.me(&local).await;
            sync.acquire(&link, (&device, &name), &id).await.unwrap()
        }
    };
    let first = take(&one).await.unwrap();
    assert_eq!(take(&two).await, Err("Un".into()));
    let second = take(&one).await.unwrap();
    assert_ne!(first, second, "the same computer takes it back");
    let old = Lock {
        device: "x".into(),
        name: "x".into(),
        until: sessions::now_ms() - 1,
        token: "x".into(),
    };
    let path = format!("{}/lock", folder_of(&id));
    for left in [serde_json::to_vec(&old).unwrap(), b"cut".to_vec()] {
        link.store.write(&path, &left).await.unwrap();
        let (a, b) = tokio::join!(take(&one), take(&two));
        assert!(a.is_ok() != b.is_ok(), "one alone: {a:?} {b:?}");
    }
}

#[tokio::test]
async fn what_is_damaged_changes_nothing_here() {
    let (server, one, two) = two().await;
    let id = one.create("Essai").await;
    one.say(&id, "début").await;
    one.sync().await;
    two.sync().await;
    one.say(&id, "suite").await;
    one.sync().await;
    let data = server.path().join(format!("sessions/{id}/data"));
    for file in std::fs::read_dir(&data).unwrap().flatten() {
        std::fs::write(file.path(), b"abime").unwrap();
    }
    let status = two.sync().await;
    assert_eq!(status.phase, Phase::Error);
    assert!(status.error.unwrap().contains("abîmée"));
    assert_eq!(two.of(&id).await, ["début"]);

    // A revision that would write elsewhere is refused.
    let folder = server.path().join(format!("sessions/{id}"));
    let entries = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|entry| entry.path());
    let head = entries
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("head.")
        })
        .max()
        .unwrap();
    let mut read: Value = serde_json::from_slice(&std::fs::read(&head).unwrap()).unwrap();
    read["messages"] = serde_json::json!([]);
    read["files"] = serde_json::json!([{"name": "../../x", "sha": "a", "size": 1}]);
    std::fs::write(&head, read.to_string()).unwrap();
    assert!(two.sync().await.error.unwrap().contains("refusé"));
    read["files"] = serde_json::json!([]);
    read["format"] = serde_json::json!(9);
    std::fs::write(&head, read.to_string()).unwrap();
    assert!(two.sync().await.error.unwrap().contains("plus récente"));
    assert_eq!(two.of(&id).await, ["début"]);
}

#[tokio::test]
async fn old_revisions_go_and_the_last_one_stays_whole() {
    let (server, one, two) = two().await;
    let id = one.create("Essai").await;
    for n in 0..45 {
        one.say(&id, &format!("{n}")).await;
        one.sync().await;
        // As if an hour had passed.
        let data = server.path().join(format!("sessions/{id}/data"));
        for file in std::fs::read_dir(&data).unwrap().flatten() {
            let old = std::time::SystemTime::now() - Duration::from_secs(4000);
            let file = std::fs::File::options()
                .write(true)
                .open(file.path())
                .unwrap();
            file.set_modified(old).unwrap();
        }
    }
    let folder = server.path().join(format!("sessions/{id}"));
    let heads = std::fs::read_dir(&folder).unwrap().count() - 2;
    assert!((KEPT..KEPT + 10).contains(&heads), "{heads}");
    assert!(std::fs::read_dir(folder.join("data")).unwrap().count() <= heads);
    settled(&two.sync().await);
    assert_eq!(two.of(&id).await.len(), 45);
}

#[tokio::test]
async fn off_nothing_is_kept_nor_sent() {
    let (server, one, _two) = two().await;
    one.local.config.write().await.sync.enabled = false;
    let id = one.create("Essai").await;
    one.say(&id, "a").await;
    assert_eq!(one.sync().await, Status::default());
    one.sync.before_run(&one.local, &id, true).await.unwrap();
    one.sync.removed(&one.local.data_dir, false, &id);
    assert!(!link::folder(&one.local.data_dir).exists());
    assert_eq!(std::fs::read_dir(server.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_lock_still_held_is_not_asked_again() {
    let (_server, one, two) = two().await;
    let id = one.create("Essai").await;
    one.say(&id, "début").await;
    one.sync().await;
    two.sync().await;
    one.local.running.lock().await.insert(id.clone());
    one.sync.before_run(&one.local, &id, true).await.unwrap();
    assert!(one.sync.held.held()[&id].seen);

    // The link gives nothing any more: only what is held answers.
    let turn = one.sync.turn(&id);
    let busy = turn.lock().await;
    let begun = Instant::now();
    one.sync.before_run(&one.local, &id, true).await.unwrap();
    assert!(begun.elapsed() < Duration::from_millis(500));

    // Too old, as after a sleep, or taken without a look: it asks.
    for (age, seen) in [(LOCK_RENEWED, true), (-LOCK_RENEWED, true), (0, false)] {
        let held = Held {
            renewed: sessions::now_ms() - age,
            ..Held::new("x".into(), seen)
        };
        one.sync.held.held().insert(id.clone(), held);
        let asked = one.sync.before_run(&one.local, &id, true);
        assert!(tokio::time::timeout(Duration::from_millis(200), asked)
            .await
            .is_err());
    }
    drop(busy);

    // Given back at the end: the other one may write.
    one.sync.before_run(&one.local, &id, true).await.unwrap();
    one.local.running.lock().await.remove(&id);
    one.sync.after_run(&one.local, &id);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(one.sync.held.held().is_empty());
    two.local.running.lock().await.insert(id.clone());
    two.sync.before_run(&two.local, &id, true).await.unwrap();
}

#[derive(Debug, Clone)]
enum Act {
    New(usize),
    Say(usize, usize),
    Sync(usize),
    Both(usize, usize),
    Cut(usize, usize, bool),
    Restart(usize),
    Remove(usize, usize),
}

fn act() -> impl Strategy<Value = Act> {
    let who = 0..3usize;
    prop_oneof![
        1 => who.clone().prop_map(Act::New),
        6 => (who.clone(), 0..4usize).prop_map(|(who, which)| Act::Say(who, which)),
        4 => who.clone().prop_map(Act::Sync),
        3 => (who.clone(), 1..3usize).prop_map(|(who, next)| Act::Both(who, (who + next) % 3)),
        3 => (who.clone(), 0..25usize, any::<bool>()).prop_map(|(who, left, lost)| Act::Cut(who, left, lost)),
        1 => who.clone().prop_map(Act::Restart),
        1 => (who, 0..4usize).prop_map(|(who, which)| Act::Remove(who, which)),
    ]
}

/// Everything under a folder, as text.
fn all_text(folder: &Path, text: &mut String) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.path().is_dir() {
            true => all_text(&entry.path(), text),
            false => text.push_str(&String::from_utf8_lossy(
                &std::fs::read(entry.path()).unwrap(),
            )),
        }
    }
}

async fn play(acts: Vec<Act>) {
    let server = tempfile::tempdir().unwrap();
    let mut computers = Vec::new();
    for name in ["Un", "Deux", "Trois"] {
        computers.push(Computer::new(name, server.path()).await);
    }
    computers[0].create("Première").await;
    // What the user removed knowingly may be gone.
    let (mut said, mut removed) = (Vec::new(), HashSet::new());
    for (n, act) in acts.into_iter().enumerate() {
        let pick = |all: BTreeMap<String, Vec<String>>, which: usize| all.into_iter().nth(which);
        match act {
            Act::New(who) => {
                computers[who].create(&format!("C{n}")).await;
            }
            Act::Say(who, which) => {
                if let Some((id, _)) = pick(computers[who].said().await, which) {
                    let text = format!("<{n}>");
                    computers[who].say(&id, &text).await;
                    said.push(text);
                }
            }
            Act::Sync(who) => {
                computers[who].sync().await;
            }
            Act::Both(who, next) => {
                tokio::join!(computers[who].sync(), computers[next].sync());
            }
            Act::Cut(who, left, lost) => {
                computers[who].plug(left, lost).await;
                computers[who].sync.now(&computers[who].local).await;
            }
            Act::Restart(who) => computers[who].restart().await,
            Act::Remove(who, which) => {
                if let Some((id, texts)) = pick(computers[who].said().await, which) {
                    removed.extend(texts);
                    computers[who].remove(&id).await;
                }
            }
        }
    }
    for _ in 0..6 {
        // Those of a sending that was cut expire by themselves: here, at once.
        for entry in std::fs::read_dir(server.path().join("sessions"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let _ = std::fs::remove_file(entry.path().join("lock"));
        }
        for computer in &computers {
            computer.sync().await;
        }
    }
    let mut all = Vec::new();
    for computer in &computers {
        settled(&computer.sync.status());
        let mut kept = computer.said().await;
        kept.retain(|_, texts| !texts.is_empty());
        all.push(kept);
    }
    assert_eq!(all[0], all[1]);
    assert_eq!(all[0], all[2]);
    let mut trash = String::new();
    all_text(&server.path().join("trash"), &mut trash);
    for text in &said {
        let here = all[0].values().any(|texts| texts.contains(text));
        assert!(
            here || removed.contains(text) || trash.contains(text),
            "{text} lost"
        );
    }
    for texts in all[0].values() {
        let once: BTreeSet<_> = texts.iter().collect();
        assert_eq!(once.len(), texts.len(), "said twice: {texts:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("AGION_SYNC_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(40),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]
    #[test]
    fn nothing_is_lost_whatever_happens(acts in proptest::collection::vec(act(), 1..40)) {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
            .block_on(play(acts));
    }
}
