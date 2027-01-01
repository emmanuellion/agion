//! Conversations shared between the computers of the user, through a folder of
//! their server. The server only keeps files: nothing of Agion runs there. See
//! docs/SYNCHRO.md.
//!
//! What protects the messages is not the lock, which only spares conflicts: a
//! revision is created, never replaced. Of two computers that write the same
//! one, the second learns it, compares, and keeps both versions if needed.

pub mod folder;
pub mod link;
pub mod portable;
mod sftp;
pub mod store;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Mutex, RwLock};

use crate::config::{Config, SyncConfig};
use crate::panics::Held as _;
use crate::sessions::{self, Session};
use portable::{Joined, Packed, Relation};
use store::{Entry, Store, StoreError, Stored, ARRIVING};

const SESSIONS: &str = "sessions";
const TRASH: &str = "trash";
/// Of the files of a revision. A newer one is refused.
const FORMAT: u32 = 1;
/// Revisions kept of each conversation.
const KEPT: usize = 20;
/// Files that go at once.
const AT_ONCE: usize = 4;
const DAY: i64 = 24 * 3600 * 1000;
const TRASH_KEPT: i64 = 30 * DAY;
/// What nothing names any more may be of a sending under way: left this long.
const LOOSE_KEPT: i64 = 3600 * 1000;
/// A lock not renewed for this long is free.
const LOCK_LASTS: i64 = 120_000;
const LOCK_RENEWED: i64 = 40_000;
const EVERY: Duration = Duration::from_secs(20);
/// What a message may wait for the server before it goes anyway.
const CHECK: Duration = Duration::from_secs(3);
const FETCH: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Off,
    Idle,
    Working,
    /// Agion works as usual, and sends when the server answers again.
    Offline,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub phase: Phase,
    /// When everything was last the same on both sides, in milliseconds.
    pub last: Option<i64>,
    pub error: Option<String>,
    /// Conversations that wait to be sent.
    pub waiting: usize,
}

/// What the interface is told.
pub enum Event {
    Status(Status),
    /// Conversations received, removed or copied.
    Sessions(Vec<String>),
}

/// The part of the app the synchronisation works on.
#[derive(Clone)]
pub struct Local {
    pub config: Arc<RwLock<Config>>,
    pub sessions: Arc<RwLock<HashMap<String, Session>>>,
    pub running: Arc<Mutex<HashSet<String>>>,
    pub data_dir: PathBuf,
    pub sessions_dir: PathBuf,
}

/// One revision of a conversation, as the server keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Head {
    format: u32,
    rev: u64,
    device: String,
    device_name: String,
    at: i64,
    title: String,
    size: u64,
    session: Value,
    messages: Vec<String>,
    files: Vec<Blob>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Blob {
    name: String,
    sha: String,
    size: u64,
}

impl Head {
    fn blobs(&self) -> BTreeSet<&str> {
        let files = self.files.iter().map(|file| file.sha.as_str());
        let messages = self.messages.iter().map(String::as_str);
        messages.chain(files).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Lock {
    device: String,
    name: String,
    until: i64,
    token: String,
}

/// What both sides held when they were last the same.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Known {
    rev: u64,
    print: String,
}

/// Written at each change: what this computer remembers between two launches.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Registry {
    device: String,
    known: BTreeMap<String, Known>,
    /// Removed here, and the last revision known then.
    deleted: BTreeMap<String, u64>,
    /// The other computer a conversation comes from, until it goes on here.
    from: BTreeMap<String, String>,
}

/// A folder of the server as it was last seen, to leave alone what is settled.
#[derive(Clone, Copy, PartialEq)]
struct Seen {
    modified: i64,
    /// Dates are in seconds: another writing may still bear this one.
    fresh: bool,
}

type Notify = Box<dyn Fn(Event) + Send + Sync>;

/// What the app holds of the synchronisation.
#[derive(Default)]
pub struct Syncer {
    registry: std::sync::Mutex<Option<Registry>>,
    status: std::sync::Mutex<Status>,
    notify: std::sync::Mutex<Option<Notify>>,
    /// The connection, the settings it was made with, and how far the clock of
    /// the server is from this one.
    link: Mutex<Option<Link>>,
    /// One round at a time.
    round: Mutex<HashMap<String, Seen>>,
    /// One work at a time on each conversation.
    turns: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The locks of the conversations that work here.
    held: std::sync::Mutex<HashMap<String, Held>>,
    /// By conversation: its look, and the print it had.
    prints: std::sync::Mutex<HashMap<String, (String, String)>>,
    /// SHA-256 of files: they do not change, and some are large.
    shas: std::sync::Mutex<HashMap<FileLook, String>>,
    wake: tokio::sync::Notify,
}

/// A lock this computer has.
#[derive(Clone)]
struct Held {
    token: String,
    /// By the clock: an `Instant` stands still while the computer sleeps.
    renewed: i64,
    /// Nothing newer was on the server once it was taken.
    seen: bool,
}

impl Held {
    fn new(token: String, seen: bool) -> Self {
        let renewed = sessions::now_ms();
        Self {
            token,
            renewed,
            seen,
        }
    }

    fn fresh(&self) -> bool {
        (0..LOCK_RENEWED).contains(&(sessions::now_ms() - self.renewed))
    }
}

/// A file as it was: its path, size and date.
type FileLook = (PathBuf, u64, Option<std::time::SystemTime>);

#[derive(Clone)]
struct Link {
    cfg: SyncConfig,
    store: Arc<dyn Store>,
    ahead: i64,
}

/// What a conversation does when its turn comes.
#[derive(Debug, PartialEq, Eq)]
enum Done {
    /// The same on both sides.
    Settled,
    /// It works here, or another computer has it: later.
    Later,
}

fn other(error: impl std::fmt::Display) -> StoreError {
    StoreError::Other(error.to_string())
}

fn folder_of(id: &str) -> String {
    format!("{SESSIONS}/{id}")
}

fn head_path(folder: &str, rev: u64) -> String {
    format!("{folder}/head.{rev:010}")
}

fn blob_path(id: &str, sha: &str) -> String {
    format!("{SESSIONS}/{id}/data/{sha}")
}

/// `<id>~<ms>`, as a conversation is named in the trash.
fn trashed(name: &str) -> Option<(&str, i64)> {
    let (id, at) = name.split_once('~')?;
    is_id(id).then_some((id, at.parse().ok()?))
}

/// Names a file and a folder here: nothing else than what Agion makes.
fn is_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|read| read.to_string() == id)
}

fn write_whole(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let tmp = path.with_file_name(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let written = std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

async fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Stored<T> {
    tokio::task::spawn_blocking(work).await.map_err(other)
}

/// The revisions of a folder, the oldest first.
async fn revisions(store: &dyn Store, folder: &str) -> Stored<Vec<u64>> {
    let mut revs: Vec<u64> = store
        .list(folder)
        .await?
        .iter()
        .filter_map(|entry| entry.name.strip_prefix("head.")?.parse().ok())
        .collect();
    revs.sort_unstable();
    Ok(revs)
}

async fn read_head(store: &dyn Store, folder: &str, rev: u64) -> Stored<Head> {
    let data = store
        .read(&head_path(folder, rev))
        .await?
        .ok_or_else(|| other("révision disparue du serveur"))?;
    let head: Head = serde_json::from_slice(&data)
        .map_err(|error| other(format!("révision illisible sur le serveur : {error}")))?;
    if head.format > FORMAT {
        return Err(other("Cette conversation vient d'une version plus récente d'Agion. Mets Agion à jour sur cet ordinateur."));
    }
    Ok(head)
}

impl Syncer {
    // ----- What this computer remembers -----

    fn registry<T>(&self, data_dir: &Path, work: impl FnOnce(&mut Registry) -> T) -> T {
        let path = link::folder(data_dir).join("state.json");
        let mut held = self.registry.held();
        let registry = held.get_or_insert_with(|| {
            let mut read: Registry = std::fs::read(&path)
                .ok()
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default();
            if read.device.is_empty() {
                read.device = uuid::Uuid::new_v4().to_string();
            }
            read
        });
        let before = serde_json::to_vec(registry).unwrap_or_default();
        let result = work(registry);
        let after = serde_json::to_vec(registry).unwrap_or_default();
        if before != after || !path.exists() {
            if let Err(error) = write_whole(&path, &after) {
                crate::note!("synchronisation : état non enregistré : {error}");
            }
        }
        result
    }

    /// Learnt at startup: the interface asks before anything else is read.
    pub fn open(&self, data_dir: &Path) {
        link::sweep(data_dir);
        if link::folder(data_dir).join("state.json").is_file() {
            self.registry(data_dir, |_| ());
        }
    }

    pub fn status(&self) -> Status {
        self.status.held().clone()
    }

    fn tell(&self, change: impl FnOnce(&mut Status)) {
        let now = {
            let mut status = self.status.held();
            let before = status.clone();
            change(&mut status);
            if *status == before {
                return;
            }
            status.clone()
        };
        if let Some(notify) = &*self.notify.held() {
            notify(Event::Status(now));
        }
    }

    fn changed(&self, ids: Vec<String>) {
        if let Some(notify) = &*self.notify.held() {
            notify(Event::Sessions(ids));
        }
    }

    /// The computer a conversation was last written on, when it is another one
    /// and nothing was said here since.
    pub fn from_device(&self, id: &str) -> Option<String> {
        self.registry.held().as_ref()?.from.get(id).cloned()
    }

    pub fn continued_here(&self, data_dir: &Path, id: &str) {
        if self.from_device(id).is_some() {
            self.registry(data_dir, |registry| registry.from.remove(id));
        }
    }

    /// The user removed it here: the server puts it in its trash.
    pub fn removed(&self, data_dir: &Path, enabled: bool, id: &str) {
        let known = self
            .registry
            .held()
            .as_ref()
            .is_some_and(|registry| registry.known.contains_key(id));
        if !enabled && !known {
            return;
        }
        self.registry(data_dir, |registry| {
            let rev = registry.known.remove(id).map_or(0, |known| known.rev);
            registry.from.remove(id);
            registry.deleted.insert(id.into(), rev);
        });
        self.wake.notify_one();
    }

    fn turn(&self, id: &str) -> Arc<Mutex<()>> {
        self.turns.held().entry(id.into()).or_default().clone()
    }

    // ----- The connection -----

    async fn link(&self, local: &Local) -> Stored<Link> {
        let cfg = local.config.read().await.sync.clone();
        let mut held = self.link.lock().await;
        if let Some(link) = held.as_ref().filter(|link| link.cfg == cfg) {
            return Ok(link.clone());
        }
        *held = None;
        let store = link::connect(&local.data_dir, &cfg).await?;
        let ahead = store.now().await? - sessions::now_ms();
        let link = Link { cfg, store, ahead };
        *held = Some(link.clone());
        Ok(link)
    }

    /// The connection only if it is there: a message does not wait for it.
    async fn open_link(&self, local: &Local) -> Option<Link> {
        let cfg = local.config.read().await.sync.clone();
        let held = self.link.lock().await;
        held.clone().filter(|link| link.cfg == cfg)
    }

    async fn unlink(&self) {
        *self.link.lock().await = None;
    }

    // ----- The lock -----

    /// The token of the lock, or the name of the computer that has it.
    async fn acquire(
        &self,
        link: &Link,
        me: (&str, &str),
        id: &str,
    ) -> Stored<Result<String, String>> {
        let path = format!("{}/lock", folder_of(id));
        let store = &link.store;
        for _ in 0..4 {
            let now = sessions::now_ms() + link.ahead;
            let token = uuid::Uuid::new_v4().to_string();
            let mine = Lock {
                device: me.0.into(),
                name: me.1.into(),
                until: now + LOCK_LASTS,
                token: token.clone(),
            };
            let data = serde_json::to_vec(&mine).map_err(other)?;
            if store.create(&path, &data).await? {
                return Ok(Ok(token));
            }
            let Some(there) = store.read(&path).await? else {
                continue;
            };
            let seen = serde_json::from_slice::<Lock>(&there).ok();
            if let Some(seen) = &seen {
                if seen.device != me.0 && seen.until > now {
                    return Ok(Err(seen.name.clone()));
                }
            }
            // Free, but another may take it now: it is set aside, then looked at.
            let aside = format!("{ARRIVING}/{}", uuid::Uuid::new_v4());
            if !store.rename(&path, &aside).await? {
                continue;
            }
            if store
                .read(&aside)
                .await?
                .is_some_and(|moved| moved != there)
            {
                // A new one: given back, unless a third one came. Its holder
                // then learns it at the next renewal.
                store.rename(&aside, &path).await?;
            } else {
                store.remove(&aside).await?;
            }
        }
        Ok(Err("un autre ordinateur".into()))
    }

    async fn release(&self, link: &Link, id: &str, token: &str) -> Stored<()> {
        let path = format!("{}/lock", folder_of(id));
        let mine = |data: Vec<u8>| {
            serde_json::from_slice::<Lock>(&data).is_ok_and(|lock| lock.token == token)
        };
        if link.store.read(&path).await?.is_some_and(mine) {
            link.store.remove(&path).await?;
        }
        Ok(())
    }

    /// Keeps the locks of the conversations that work here, and takes those
    /// that could not be taken at their start.
    async fn keep_locks(&self, local: &Local) -> Stored<()> {
        let Some(link) = self.open_link(local).await else {
            return Ok(());
        };
        let (device, name) = self.me(local).await;
        let running = local.running.lock().await.clone();
        for id in running {
            let held = self.held.held().get(&id).cloned();
            match held {
                Some(held) if held.fresh() => {}
                Some(Held { token, .. }) => {
                    let path = format!("{}/lock", folder_of(&id));
                    let there = link.store.read(&path).await?;
                    let lock = there.and_then(|data| serde_json::from_slice::<Lock>(&data).ok());
                    let Some(mut lock) = lock.filter(|lock| lock.token == token) else {
                        self.held.held().remove(&id);
                        continue;
                    };
                    lock.until = sessions::now_ms() + link.ahead + LOCK_LASTS;
                    let data = serde_json::to_vec(&lock).map_err(other)?;
                    link.store.write(&path, &data).await?;
                    if let Some(held) = self.held.held().get_mut(&id) {
                        held.renewed = sessions::now_ms();
                    }
                }
                None => {
                    // At work on its end: it has its own lock.
                    let turn = self.turn(&id);
                    let Ok(_turn) = turn.try_lock() else {
                        continue;
                    };
                    if !local.running.lock().await.contains(&id) {
                        continue;
                    }
                    if let Ok(token) = self.acquire(&link, (&device, &name), &id).await? {
                        self.held.held().insert(id, Held::new(token, false));
                    }
                }
            }
        }
        Ok(())
    }

    async fn me(&self, local: &Local) -> (String, String) {
        let name = device_name(&local.config.read().await.sync);
        let device = self.registry(&local.data_dir, |registry| registry.device.clone());
        (device, name)
    }

    // ----- Sending and receiving -----

    /// The print of a conversation as it is here, and what goes with it when it
    /// has to be computed.
    async fn print(
        &self,
        local: &Local,
        session: &Arc<Session>,
    ) -> Stored<(String, Option<Packed>)> {
        let look = {
            let session = session.clone();
            apart(move || portable::look(&session)).await?
        };
        let known = self.prints.held().get(&session.id).cloned();
        if let Some((_, print)) = known.filter(|(known, _)| *known == look) {
            return Ok((print, None));
        }
        let packed = self.pack(local, session).await?;
        self.prints
            .held()
            .insert(session.id.clone(), (look, packed.print.clone()));
        Ok((packed.print.clone(), Some(packed)))
    }

    async fn pack(&self, local: &Local, session: &Arc<Session>) -> Stored<Packed> {
        let cfg = local.config.read().await.clone();
        let (session, data_dir) = (session.clone(), local.data_dir.clone());
        apart(move || portable::pack(&session, &data_dir, &cfg))
            .await?
            .map_err(other)
    }

    /// What names a file of the conversation on the server.
    async fn blob(&self, file: &Joined) -> Stored<Blob> {
        let metadata = tokio::fs::metadata(&file.path).await.map_err(other)?;
        let key = (file.path.clone(), metadata.len(), metadata.modified().ok());
        let known = self.shas.held().get(&key).cloned();
        let sha = match known {
            Some(sha) => sha,
            None => {
                let data = tokio::fs::read(&file.path).await.map_err(other)?;
                let sha = apart(move || portable::sha(&data)).await?;
                self.shas.held().insert(key, sha.clone());
                sha
            }
        };
        Ok(Blob {
            name: file.name.clone(),
            sha,
            size: metadata.len(),
        })
    }

    /// Sends a conversation as this revision. False: another computer has just
    /// written it.
    async fn send(
        &self,
        local: &Local,
        link: &Link,
        session: &Arc<Session>,
        packed: Option<Packed>,
        rev: u64,
    ) -> Stored<bool> {
        self.tell(|status| status.phase = Phase::Working);
        let id = session.id.as_str();
        let packed = match packed {
            Some(packed) => packed,
            None => self.pack(local, session).await?,
        };
        let mut files = Vec::new();
        let mut from: HashMap<String, Joined> = HashMap::new();
        for file in packed.files {
            match self.blob(&file).await {
                Ok(blob) => {
                    from.insert(blob.sha.clone(), file);
                    files.push(blob);
                }
                // There, but unreadable: sent without it, it would never follow.
                Err(error) if file.path.exists() => {
                    return Err(other(format!("« {} » ne se lit pas : {error}", file.name)));
                }
                // Gone since: as if it had not been there.
                Err(_) => {}
            }
        }
        let parts: HashMap<String, Vec<u8>> = {
            let messages = packed.messages.clone();
            apart(move || {
                messages
                    .into_iter()
                    .map(|part| (portable::sha(&part), part))
                    .collect()
            })
            .await?
        };
        let order = {
            let messages = packed.messages;
            apart(move || messages.iter().map(|part| portable::sha(part)).collect()).await?
        };
        let (device, device_name) = self.me(local).await;
        let size = parts.values().map(|part| part.len() as u64).sum::<u64>()
            + files.iter().map(|file| file.size).sum::<u64>();
        let head = Head {
            format: FORMAT,
            rev,
            device,
            device_name,
            at: sessions::now_ms() + link.ahead,
            title: session.title.clone(),
            size,
            session: packed.session,
            messages: order,
            files,
        };
        let data = serde_json::to_vec(&head).map_err(other)?;
        self.upload(link, id, &head, &parts, &from).await?;
        if !link
            .store
            .create(&head_path(&folder_of(id), rev), &data)
            .await?
        {
            // The answer to a first try may have been lost: then it is this one.
            let there = link.store.read(&head_path(&folder_of(id), rev)).await?;
            if there.as_deref() != Some(&data) {
                return Ok(false);
            }
        }
        // Another computer may have cleaned between the two: now they are named.
        self.upload(link, id, &head, &parts, &from).await?;
        self.registry(&local.data_dir, |registry| {
            // Removed here meanwhile: this revision goes to the trash too.
            match registry.deleted.get_mut(id) {
                Some(last) => *last = rev,
                None => {
                    registry.known.insert(
                        id.into(),
                        Known {
                            rev,
                            print: packed.print,
                        },
                    );
                }
            }
        });
        Ok(true)
    }

    /// Sends what the server does not have yet.
    async fn upload(
        &self,
        link: &Link,
        id: &str,
        head: &Head,
        parts: &HashMap<String, Vec<u8>>,
        files: &HashMap<String, Joined>,
    ) -> Stored<()> {
        let there: HashSet<String> = link
            .store
            .list(&format!("{}/data", folder_of(id)))
            .await?
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        let missing: Vec<String> = head
            .blobs()
            .into_iter()
            .filter(|sha| !there.contains(*sha))
            .map(str::to_string)
            .collect();
        futures_util::stream::iter(missing)
            .map(|sha: String| async move {
                let path = blob_path(id, &sha);
                if let Some(part) = parts.get(&sha) {
                    return link.store.write(&path, part).await;
                }
                let file = files.get(&sha).ok_or_else(|| other("fichier disparu"))?;
                let data = Arc::new(tokio::fs::read(&file.path).await.map_err(other)?);
                let read = data.clone();
                if apart(move || portable::sha(&read)).await? != sha {
                    return Err(other("un fichier joint change pendant l'envoi"));
                }
                link.store.write(&path, &data).await
            })
            .buffer_unordered(AT_ONCE)
            .try_for_each(|()| async { Ok(()) })
            .await
    }

    /// Old revisions, and what nothing names any more. Under the lock.
    async fn tidy(&self, link: &Link, id: &str) -> Stored<()> {
        let folder = folder_of(id);
        let revs = revisions(&*link.store, &folder).await?;
        let (old, kept) = revs.split_at(revs.len().saturating_sub(KEPT));
        for rev in old {
            link.store.remove(&head_path(&folder, *rev)).await?;
        }
        let mut named = HashSet::new();
        for rev in kept {
            // One that is not read: nothing is known of what it names.
            let Ok(head) = read_head(&*link.store, &folder, *rev).await else {
                return Ok(());
            };
            named.extend(head.blobs().into_iter().map(str::to_string));
        }
        let now = sessions::now_ms() + link.ahead;
        for blob in link.store.list(&format!("{folder}/data")).await? {
            if !named.contains(&blob.name) && now - blob.modified > LOOSE_KEPT {
                link.store
                    .remove(&format!("{folder}/data/{}", blob.name))
                    .await?;
            }
        }
        Ok(())
    }

    /// The conversation of a revision, as it would be here.
    async fn fetch(
        &self,
        local: &Local,
        link: &Link,
        id: &str,
        head: &Head,
        here: Option<&Arc<Session>>,
    ) -> Stored<Session> {
        self.tell(|status| status.phase = Phase::Working);
        if head.session["id"].as_str() != Some(id) {
            return Err(other(
                "révision illisible sur le serveur : autre conversation",
            ));
        }
        let messages: Vec<Vec<u8>> = futures_util::stream::iter(head.messages.clone())
            .map(|sha: String| async move { self.download(link, id, &sha).await })
            .buffered(AT_ONCE)
            .try_collect()
            .await?;
        let cfg = local.config.read().await.clone();
        let (session, here) = (head.session.clone(), here.cloned());
        let data_dir = local.data_dir.clone();
        apart(move || portable::unpack(&session, &messages, here.as_deref(), &data_dir, &cfg))
            .await?
            .map_err(other)
    }

    async fn download(&self, link: &Link, id: &str, sha: &str) -> Stored<Vec<u8>> {
        if sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(other("révision illisible sur le serveur"));
        }
        let data = link.store.read(&blob_path(id, sha)).await?;
        let data = Arc::new(data.ok_or_else(|| other("conversation incomplète sur le serveur"))?);
        let read = data.clone();
        if apart(move || portable::sha(&read)).await? != sha {
            return Err(other("conversation abîmée sur le serveur"));
        }
        Ok(Arc::unwrap_or_clone(data))
    }

    /// The files of a revision that are not here yet.
    async fn fetch_files(&self, local: &Local, link: &Link, id: &str, head: &Head) -> Stored<()> {
        futures_util::stream::iter(head.files.clone())
            .map(|file: Blob| async move {
                if !portable::safe_name(&file.name, id) {
                    return Err(other(format!("fichier refusé : {:?}", file.name)));
                }
                let path = local.data_dir.join(&file.name);
                if path.exists() {
                    // Pictures and previews never change under one name.
                    if !file.name.starts_with("attachments/") {
                        return Ok(());
                    }
                    let here = Joined {
                        name: file.name.clone(),
                        path: path.clone(),
                    };
                    if self.blob(&here).await?.sha == file.sha {
                        return Ok(());
                    }
                }
                let data = self.download(link, id, &file.sha).await?;
                apart(move || write_whole(&path, &data))
                    .await?
                    .map_err(|error| other(format!("fichier reçu non enregistré : {error}")))
            })
            .buffer_unordered(AT_ONCE)
            .try_for_each(|()| async { Ok(()) })
            .await
    }

    /// Puts a received conversation in the app, and the `copy` of the one it
    /// replaces, unless the one here has changed since `before` was read.
    #[allow(clippy::too_many_arguments)]
    async fn receive(
        &self,
        local: &Local,
        link: &Link,
        head: &Head,
        session: Session,
        before: Option<&Arc<Session>>,
        copy: Option<Session>,
        reserved: bool,
    ) -> Stored<Done> {
        let id = session.id.clone();
        let mut ids = vec![id.clone()];
        self.fetch_files(local, link, &id, head).await?;
        let session = Arc::new(session);
        let packed = self.pack(local, &session).await?;
        let (me, _) = self.me(local).await;
        {
            let running = local.running.lock().await;
            if running.contains(&id) && !reserved {
                return Ok(Done::Later);
            }
            let mut stored = local.sessions.write().await;
            let same = match (stored.get(&id), before) {
                (None, None) => true,
                (Some(now), Some(before)) => portable::look(now) == portable::look(before),
                _ => false,
            };
            let gone = self.registry(&local.data_dir, |registry| {
                registry.deleted.contains_key(&id)
            });
            if !same || gone {
                return Ok(Done::Later);
            }
            // First: whatever happens next, the version of this computer is kept.
            if let Some(copy) = copy {
                sessions::save(&local.sessions_dir, &copy)
                    .await
                    .map_err(|error| other(format!("copie non enregistrée : {error}")))?;
                ids.push(copy.id.clone());
                stored.insert(copy.id.clone(), copy);
            }
            sessions::save(&local.sessions_dir, &session)
                .await
                .map_err(|error| other(format!("conversation reçue non enregistrée : {error}")))?;
            stored.insert(id.clone(), (*session).clone());
            self.registry(&local.data_dir, |registry| {
                registry.known.insert(
                    id.clone(),
                    Known {
                        rev: head.rev,
                        print: packed.print.clone(),
                    },
                );
                if head.device != me {
                    registry.from.insert(id.clone(), head.device_name.clone());
                }
            });
        }
        self.changed(ids);
        Ok(Done::Settled)
    }

    /// The version of this computer as another conversation.
    async fn copy_of(&self, local: &Local, session: &Arc<Session>) -> Stored<Session> {
        let (_, name) = self.me(local).await;
        let (from, data_dir) = (session.clone(), local.data_dir.clone());
        apart(move || {
            let mut copy = (*from).clone();
            copy.become_copy(&data_dir, &format!(" (version de {name})"))?;
            Ok::<_, String>(copy)
        })
        .await?
        .map_err(other)
    }

    // ----- One conversation -----

    /// Makes one conversation the same on both sides. `reserved`: its run is
    /// about to start, and waits for this.
    async fn settle(&self, local: &Local, link: &Link, id: &str, reserved: bool) -> Stored<Done> {
        let turn = self.turn(id);
        let _turn = turn.lock().await;
        self.settle_in_turn(local, link, id, reserved).await
    }

    async fn settle_in_turn(
        &self,
        local: &Local,
        link: &Link,
        id: &str,
        reserved: bool,
    ) -> Stored<Done> {
        if local.running.lock().await.contains(id) && !reserved {
            return Ok(Done::Later);
        }
        let here = local.sessions.read().await.get(id).cloned().map(Arc::new);
        if here.as_ref().is_some_and(|here| here.is_blank()) {
            return Ok(Done::Settled);
        }
        let store = &*link.store;
        let folder = folder_of(id);
        let last = revisions(store, &folder).await?.last().copied();
        let (known, deleted) = self.registry(&local.data_dir, |registry| {
            (
                registry.known.get(id).cloned(),
                registry.deleted.get(id).copied(),
            )
        });

        let Some(here) = here else {
            let forget = || {
                self.registry(&local.data_dir, |registry| {
                    registry.known.remove(id);
                    registry.deleted.remove(id);
                    registry.from.remove(id);
                });
            };
            let Some(last) = last else {
                forget();
                return Ok(Done::Settled);
            };
            let head = read_head(store, &folder, last).await?;
            if let Some(rev) = deleted {
                let (me, _) = self.me(local).await;
                if last <= rev || head.device == me {
                    return self.throw(local, link, id, last, forget).await;
                }
                // It went on elsewhere since: it comes back.
                forget();
            }
            let session = self.fetch(local, link, id, &head, None).await?;
            return self
                .receive(local, link, &head, session, None, None, reserved)
                .await;
        };

        // Removed here, then back by a restoration of the files.
        if deleted.is_some() {
            self.registry(&local.data_dir, |registry| registry.deleted.remove(id));
        }
        let (print, packed) = self.print(local, &here).await?;
        let unchanged = known.as_ref().is_some_and(|known| known.print == print);
        let Some(last) = last else {
            if let (true, Some(known)) = (unchanged, &known) {
                if self.in_trash(store, id, known.rev).await? {
                    return self.take_away(local, id, &here, reserved).await;
                }
            }
            let past = known.map_or(0, |known| known.rev);
            let rev = self.first_revision(link, id, past).await?;
            return self.send_locked(local, link, &here, packed, rev).await;
        };
        match &known {
            Some(known) if known.rev == last && unchanged => return Ok(Done::Settled),
            Some(known) if known.rev == last => {
                return self.send_locked(local, link, &here, packed, last + 1).await;
            }
            _ => {}
        }
        let head = read_head(store, &folder, last).await?;
        let there = self.fetch(local, link, id, &head, Some(&here)).await?;
        // What was sent from here led to what is there. Fewer on the server than
        // known: put back from a backup, nothing is sure.
        let followed = unchanged && known.as_ref().is_some_and(|known| known.rev < last);
        let relation = match followed {
            true => Relation::Behind,
            false => portable::relation(&here, &there),
        };
        // Two computers went on apart: the version of this one becomes another
        // conversation, and the one of the server takes its place.
        let copy = match relation {
            Relation::Ahead => {
                let rev = last.max(known.map_or(0, |known| known.rev)) + 1;
                return self.send_locked(local, link, &here, packed, rev).await;
            }
            Relation::Apart => Some(self.copy_of(local, &here).await?),
            Relation::Same | Relation::Behind => None,
        };
        let copied = copy.as_ref().map(|copy| copy.id.clone());
        let done = self
            .receive(local, link, &head, there, Some(&here), copy, reserved)
            .await;
        if let (Some(id), true) = (copied, done != Ok(Done::Settled)) {
            // Not applied: done again the next time.
            if !local.sessions.read().await.contains_key(&id) {
                if let Ok(folder) = crate::attachments::dir(&local.data_dir, &id) {
                    let _ = tokio::fs::remove_dir_all(folder).await;
                }
            }
        }
        done
    }

    /// The number a conversation starts from on the server. Never one it had
    /// before going to the trash: a computer that was away would take the new
    /// revision for the one it knows. Two computers get the same one, and only
    /// one of them can then create it.
    async fn first_revision(&self, link: &Link, id: &str, past: u64) -> Stored<u64> {
        let now = sessions::now_ms() + link.ahead;
        let mut first = past.max(u64::try_from(now / 1000).unwrap_or(0));
        for entry in link.store.list(TRASH).await? {
            if trashed(&entry.name).is_some_and(|(of, _)| of == id) {
                let folder = format!("{TRASH}/{}", entry.name);
                let revs = revisions(&*link.store, &folder).await?;
                first = first.max(revs.last().copied().unwrap_or(0));
            }
        }
        let path = format!("{}/first", folder_of(id));
        let text = (first + 1).to_string();
        if link.store.create(&path, text.as_bytes()).await? {
            return Ok(first + 1);
        }
        let there = link.store.read(&path).await?.unwrap_or_default();
        String::from_utf8_lossy(&there)
            .trim()
            .parse()
            .map_err(|_| other("conversation illisible sur le serveur"))
    }

    async fn send_locked(
        &self,
        local: &Local,
        link: &Link,
        session: &Arc<Session>,
        packed: Option<Packed>,
        rev: u64,
    ) -> Stored<Done> {
        let id = session.id.as_str();
        let held = self.held.held().contains_key(id);
        let token = match held {
            true => None,
            false => {
                let (device, name) = self.me(local).await;
                match self.acquire(link, (&device, &name), id).await? {
                    Ok(token) => Some(token),
                    Err(_) => return Ok(Done::Later),
                }
            }
        };
        let sent = self.send(local, link, session, packed, rev).await;
        if sent == Ok(true) && rev % 10 == 0 {
            if let Err(error) = self.tidy(link, id).await {
                crate::note!("synchronisation : rangement : {error}");
            }
        }
        if let Some(token) = token {
            self.release(link, id, &token).await?;
        }
        Ok(match sent? {
            true => Done::Settled,
            false => Done::Later,
        })
    }

    /// To the trash of the server, where it stays 30 days.
    async fn throw(
        &self,
        local: &Local,
        link: &Link,
        id: &str,
        last: u64,
        forget: impl FnOnce(),
    ) -> Stored<Done> {
        let (device, name) = self.me(local).await;
        let Ok(token) = self.acquire(link, (&device, &name), id).await? else {
            return Ok(Done::Later);
        };
        // Written before the lock was taken: looked at again the next time.
        let folder = folder_of(id);
        if revisions(&*link.store, &folder).await?.last() != Some(&last) {
            self.release(link, id, &token).await?;
            return Ok(Done::Later);
        }
        let at = sessions::now_ms() + link.ahead;
        link.store
            .rename(&folder, &format!("{TRASH}/{id}~{at}"))
            .await?;
        forget();
        Ok(Done::Settled)
    }

    /// Whether the trash holds all that is known of it.
    async fn in_trash(&self, store: &dyn Store, id: &str, rev: u64) -> Stored<bool> {
        for entry in store.list(TRASH).await? {
            if trashed(&entry.name).is_some_and(|(of, _)| of == id) {
                let revs = revisions(store, &format!("{TRASH}/{}", entry.name)).await?;
                if revs.last().is_some_and(|last| *last >= rev) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Removed on another computer, and not changed here.
    async fn take_away(
        &self,
        local: &Local,
        id: &str,
        before: &Arc<Session>,
        reserved: bool,
    ) -> Stored<Done> {
        // It is being answered: what is said now brings it back.
        if reserved {
            return Ok(Done::Later);
        }
        {
            let running = local.running.lock().await;
            let mut stored = local.sessions.write().await;
            let same = stored
                .get(id)
                .is_some_and(|now| portable::look(now) == portable::look(before));
            if running.contains(id) || !same {
                return Ok(Done::Later);
            }
            sessions::delete(&local.sessions_dir, id)
                .await
                .map_err(|error| other(format!("suppression : {error}")))?;
            stored.remove(id);
        }
        if let Ok(folder) = crate::attachments::dir(&local.data_dir, id) {
            let _ = tokio::fs::remove_dir_all(folder).await;
        }
        self.registry(&local.data_dir, |registry| {
            registry.known.remove(id);
            registry.from.remove(id);
        });
        self.changed(vec![id.into()]);
        Ok(Done::Settled)
    }

    // ----- All of them -----

    /// One look at everything. What is settled on both sides costs one list.
    async fn go_round(&self, local: &Local) -> Stored<()> {
        let mut seen = self.round.lock().await;
        let link = self.link(local).await?;
        let listed = sessions::now_ms() + link.ahead;
        let there: HashMap<String, i64> = link
            .store
            .list(SESSIONS)
            .await?
            .into_iter()
            .filter(|entry| entry.folder && is_id(&entry.name))
            .map(|entry| (entry.name, entry.modified))
            .collect();
        let here: Vec<String> = local.sessions.read().await.keys().cloned().collect();
        let (known, marks) = self.registry(&local.data_dir, |registry| {
            let marks: Vec<String> = registry.deleted.keys().cloned().collect();
            (registry.known.clone(), marks)
        });
        let ids: BTreeSet<String> = here
            .into_iter()
            .chain(there.keys().cloned())
            .chain(marks)
            .filter(|id| is_id(id))
            .collect();
        let (mut waiting, mut first) = (0, None);
        for id in ids {
            let modified = there.get(&id).copied();
            let last = seen.get(&id).copied();
            let quiet = last.is_some_and(|last| !last.fresh && Some(last.modified) == modified);
            if quiet && self.as_known(local, &id, known.get(&id)).await? {
                continue;
            }
            match self.settle(local, &link, &id, false).await {
                Ok(Done::Settled) => {
                    if let Some(modified) = modified {
                        let fresh = listed - modified < 5_000;
                        seen.insert(id, Seen { modified, fresh });
                    }
                }
                Ok(Done::Later) => waiting += 1,
                Err(error @ (StoreError::Offline(_) | StoreError::Refused(_))) => {
                    return Err(error)
                }
                // That one alone: the others go on.
                Err(error) => {
                    crate::note!("synchronisation de {id} : {error}");
                    waiting += 1;
                    first.get_or_insert(error);
                }
            }
        }
        self.empty_trash(&link).await?;
        self.tell(|status| {
            status.waiting = waiting;
            status.error = first.as_ref().map(ToString::to_string);
            status.phase = match first {
                Some(_) => Phase::Error,
                None => Phase::Idle,
            };
            if waiting == 0 {
                status.last = Some(sessions::now_ms());
            }
        });
        Ok(())
    }

    /// Whether the conversation here is the one the server was given.
    async fn as_known(&self, local: &Local, id: &str, known: Option<&Known>) -> Stored<bool> {
        let (Some(known), Some(here)) = (
            known,
            local.sessions.read().await.get(id).map(portable::look),
        ) else {
            return Ok(false);
        };
        let prints = self.prints.held();
        Ok(prints
            .get(id)
            .is_some_and(|(look, print)| *look == here && *print == known.print))
    }

    async fn empty_trash(&self, link: &Link) -> Stored<()> {
        let now = sessions::now_ms() + link.ahead;
        for entry in link.store.list(TRASH).await? {
            if trashed(&entry.name).is_some_and(|(_, at)| now - at > TRASH_KEPT) {
                link.store
                    .remove(&format!("{TRASH}/{}", entry.name))
                    .await?;
            }
        }
        for entry in link.store.list(ARRIVING).await? {
            if now - entry.modified > DAY {
                link.store
                    .remove(&format!("{ARRIVING}/{}", entry.name))
                    .await?;
            }
        }
        Ok(())
    }

    /// A round now, its outcome in the status.
    pub async fn now(&self, local: &Local) -> Status {
        if !local.config.read().await.sync.enabled {
            self.unlink().await;
            self.tell(|status| *status = Status::default());
            return self.status();
        }
        let held = self.open_link(local).await.is_some();
        let mut round = self.go_round(local).await;
        // A connection left open may have died since (sleep, another network).
        if held && matches!(round, Err(StoreError::Offline(_))) {
            self.unlink().await;
            round = self.go_round(local).await;
        }
        if let Err(error) = round {
            if !matches!(error, StoreError::Other(_)) {
                self.unlink().await;
            }
            self.tell(|status| {
                status.phase = match error {
                    StoreError::Offline(_) => Phase::Offline,
                    _ => Phase::Error,
                };
                status.error = Some(error.to_string());
            });
        }
        self.status()
    }

    /// For as long as Agion is open.
    pub async fn watch(&self, local: &Local, notify: impl Fn(Event) + Send + Sync + 'static) {
        *self.notify.held() = Some(Box::new(notify));
        let rounds = async {
            loop {
                self.now(local).await;
                tokio::select! {
                    _ = tokio::time::sleep(EVERY) => {}
                    _ = self.wake.notified() => {}
                }
            }
        };
        // Apart: a long sending must not let a lock expire.
        let locks = async {
            loop {
                tokio::time::sleep(EVERY).await;
                if let Err(error) = self.keep_locks(local).await {
                    crate::note!("synchronisation : verrous : {error}");
                }
            }
        };
        tokio::join!(rounds, locks);
    }

    /// What is saved applies at once.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    // ----- Around a run -----

    /// Before a message goes: takes the lock, and the version of another
    /// computer when there is one. An error stops the message; a server that
    /// does not answer does not. `read`: someone reads the conversation, and
    /// must see what came before they answer it.
    pub async fn before_run(
        self: &Arc<Self>,
        local: &Local,
        id: &str,
        read: bool,
    ) -> Result<(), String> {
        if !local.config.read().await.sync.enabled {
            return Ok(());
        }
        // Still its own since the message before: nobody else could write.
        let own = |held: &Held| held.seen && held.fresh();
        if self.held.held().get(id).is_some_and(own) {
            return Ok(());
        }
        let check = async {
            let link = self.open_link(local).await?;
            let turn = self.turn(id);
            let _turn = turn.lock().await;
            let (device, name) = self.me(local).await;
            let folder = folder_of(id);
            let (taken, revs) = tokio::join!(
                self.acquire(&link, (&device, &name), id),
                revisions(&*link.store, &folder),
            );
            let taken = taken.ok()?;
            let known = self.registry(&local.data_dir, |registry| {
                registry.known.get(id).map(|known| known.rev)
            });
            let newer = revs.as_ref().ok().map(|revs| revs.last().copied() > known);
            if let Ok(token) = &taken {
                let held = Held::new(token.clone(), newer == Some(false));
                self.held.held().insert(id.into(), held);
            }
            Some((link, taken, newer?))
        };
        let Ok(Some((link, taken, newer))) = tokio::time::timeout(CHECK, check).await else {
            return Ok(());
        };
        if let Err(name) = taken {
            return Err(format!("Cette conversation travaille sur {name}. Attends la fin là-bas, ou duplique-la pour continuer ici."));
        }
        if !newer {
            return Ok(());
        }
        let count = |local: Local, id: String| async move {
            let sessions = local.sessions.read().await;
            sessions
                .get(&id)
                .map_or(0, |session| session.messages.len())
        };
        let before = count(local.clone(), id.into()).await;
        // On its own: what is half received must not stop where the wait does.
        let (own, near, of) = (self.clone(), local.clone(), id.to_string());
        let work = tokio::spawn(async move { own.settle(&near, &link, &of, true).await });
        let received = matches!(
            tokio::time::timeout(FETCH, work).await,
            Ok(Ok(Ok(Done::Settled)))
        );
        if received && read && count(local.clone(), id.into()).await != before {
            self.after_run(local, id);
            let from = self
                .from_device(id)
                .unwrap_or_else(|| "un autre ordinateur".into());
            return Err(format!("Cette conversation a continué sur {from}. Ses nouveaux messages viennent d'arriver : lis-les, puis renvoie le tien."));
        }
        Ok(())
    }

    /// The run is over: what it wrote goes, then the lock.
    pub fn after_run(self: &Arc<Self>, local: &Local, id: &str) {
        let (own, local, id) = (self.clone(), local.clone(), id.to_string());
        tokio::spawn(async move {
            if !local.config.read().await.sync.enabled {
                return;
            }
            let Some(link) = own.open_link(&local).await else {
                own.wake();
                return;
            };
            let settled = own.settle(&local, &link, &id, false).await;
            // Another message is already being answered: it keeps the lock.
            let turn = own.turn(&id);
            let _turn = turn.lock().await;
            let held = {
                // Both at once: a message that starts now must not count on it.
                let running = local.running.lock().await;
                if running.contains(&id) {
                    return;
                }
                own.held.held().remove(&id)
            };
            if let Some(Held { token, .. }) = held {
                if let Err(error) = own.release(&link, &id, &token).await {
                    crate::note!("synchronisation : verrou : {error}");
                }
            }
            if settled != Ok(Done::Settled) {
                own.wake();
            }
        });
    }

    // ----- What the page « Serveur » shows -----

    pub async fn room(&self, local: &Local) -> Stored<Room> {
        let link = self.link(local).await?;
        let store = &*link.store;
        let (space, live, trash) =
            futures_util::try_join!(store.space(), store.list(SESSIONS), store.list(TRASH))?;
        let weigh = |place: &'static str, entries: Vec<Entry>| async move {
            futures_util::stream::iter(entries.into_iter().filter(|entry| entry.folder))
                .map(|entry: Entry| async move {
                    let folder = format!("{place}/{}", entry.name);
                    let data = format!("{folder}/data");
                    let (heads, blobs) =
                        futures_util::try_join!(store.list(&folder), store.list(&data))?;
                    let files = heads.iter().chain(&blobs).filter(|file| !file.folder);
                    let size = files.map(|file| file.size).sum();
                    let last = heads
                        .iter()
                        .filter_map(|entry| entry.name.strip_prefix("head.")?.parse().ok())
                        .max();
                    let head = match last {
                        Some(last) => read_head(store, &folder, last).await.ok(),
                        None => None,
                    };
                    let (title, device, at) = head
                        .map(|head| (head.title, head.device_name, head.at))
                        .unwrap_or_default();
                    Ok::<_, StoreError>(Kept {
                        at: trashed(&entry.name).map_or(at, |(_, at)| at),
                        id: entry.name,
                        title,
                        size,
                        device,
                    })
                })
                .buffer_unordered(8)
                .try_collect::<Vec<Kept>>()
                .await
        };
        let (mut sessions, mut trash) =
            futures_util::try_join!(weigh(SESSIONS, live), weigh(TRASH, trash))?;
        sessions.sort_by_key(|kept| std::cmp::Reverse(kept.size));
        trash.sort_by_key(|kept| std::cmp::Reverse(kept.at));
        Ok(Room {
            used: sessions.iter().chain(&trash).map(|kept| kept.size).sum(),
            free: space.free,
            total: space.total,
            sessions,
            trash,
        })
    }

    /// Out of the trash, by its name there.
    pub async fn restore(&self, local: &Local, name: &str) -> Result<(), String> {
        let (id, _) = trashed(name).ok_or("conversation introuvable dans la corbeille")?;
        let link = self.link(local).await.map_err(|error| error.to_string())?;
        let folder = folder_of(id);
        let moved = link
            .store
            .rename(&format!("{TRASH}/{name}"), &folder)
            .await
            .map_err(|error| error.to_string())?;
        if !moved {
            return Err(
                "Cette conversation n'est plus dans la corbeille, ou elle existe déjà.".into(),
            );
        }
        let _ = link.store.remove(&format!("{folder}/lock")).await;
        self.registry(&local.data_dir, |registry| {
            registry.known.remove(id);
            registry.deleted.remove(id);
        });
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Kept {
    /// For a conversation in the trash: what `restore` takes.
    pub id: String,
    pub title: String,
    pub size: u64,
    /// The computer that wrote it last.
    pub device: String,
    /// Written, or removed when in the trash. In milliseconds.
    pub at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Room {
    pub used: u64,
    pub free: u64,
    pub total: u64,
    /// The largest first.
    pub sessions: Vec<Kept>,
    pub trash: Vec<Kept>,
}

/// What the other computers call this one.
pub fn device_name(cfg: &SyncConfig) -> String {
    let named = cfg.device.trim();
    if !named.is_empty() {
        return named.into();
    }
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    match host.trim_end_matches(".local").trim() {
        "" => "ordinateur".into(),
        host => host.into(),
    }
}

/// A connection with settings that may not be saved yet: writes, reads and
/// removes a file. The room of the server comes back.
pub async fn try_out(data_dir: &Path, cfg: &SyncConfig) -> Stored<store::Space> {
    let store = link::connect(data_dir, cfg).await?;
    let path = format!("{ARRIVING}/{}", uuid::Uuid::new_v4());
    store.write(&path, b"essai").await?;
    let read = store.read(&path).await?;
    store.remove(&path).await?;
    if read.as_deref() != Some(b"essai") {
        return Err(other("le serveur ne rend pas ce qui lui est confié"));
    }
    store.space().await
}

#[cfg(test)]
mod tests;
