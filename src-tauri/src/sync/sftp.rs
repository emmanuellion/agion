//! SFTP (version 3, the one of OpenSSH) over the input and output of a program:
//! `ssh -s host sftp`. Requests are sent without waiting for the answers of the
//! others, so that a distant server does not make each of them wait.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{StreamExt, TryStreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};

use super::store::{clean, Entry, Space, Store, StoreError, Stored, ARRIVING};
use crate::panics::Held;

/// What every server takes in one request.
const BLOCK: usize = 32 * 1024;
/// Requests of one file on their way at once.
const AT_ONCE: usize = 32;
/// An answer that takes longer does not come.
const LIMIT: Duration = Duration::from_secs(60);
/// The largest answer: a block, or a part of a folder.
const LARGEST: usize = 1024 * 1024;

const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const LSTAT: u8 = 7;
const FSTAT: u8 = 8;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const RENAME: u8 = 18;
const EXTENDED: u8 = 200;

const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;
const EXTENDED_REPLY: u8 = 201;

const EOF: u32 = 1;
const NO_SUCH_FILE: u32 = 2;
const DENIED: u32 = 3;

/// Flags of OPEN: to read, or to write a file that is new.
const TO_READ: u32 = 1;
const TO_WRITE: u32 = 2 | 8 | 32;

type Waiting = Arc<Mutex<Option<HashMap<u32, oneshot::Sender<(u8, Vec<u8>)>>>>>;

pub struct Sftp {
    root: String,
    next: AtomicU32,
    out: mpsc::Sender<Vec<u8>>,
    /// None once the connection is lost.
    waiting: Waiting,
    /// Ends with the store.
    _child: Option<Child>,
}

/// What the server said no with.
enum Failure {
    Code(u32, String),
    Store(StoreError),
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<Failure> for StoreError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Code(DENIED, _) => {
                Self::Refused("le serveur refuse l'accès à ce dossier".into())
            }
            Failure::Code(code, why) => Self::Other(format!("le serveur répond : {why} ({code})")),
            Failure::Store(error) => error,
        }
    }
}

type Answer<T> = Result<T, Failure>;

fn strange() -> Failure {
    Failure::Store(StoreError::Other("réponse illisible du serveur".into()))
}

fn lost() -> StoreError {
    StoreError::Offline("la connexion est coupée".into())
}

/// The fields of a request or an answer, in their order.
#[derive(Default)]
struct Fields(Vec<u8>);

impl Fields {
    fn number(mut self, value: u32) -> Self {
        self.0.extend(value.to_be_bytes());
        self
    }
    fn long(mut self, value: u64) -> Self {
        self.0.extend(value.to_be_bytes());
        self
    }
    fn bytes(mut self, value: &[u8]) -> Self {
        self.0.extend((value.len() as u32).to_be_bytes());
        self.0.extend(value);
        self
    }
}

struct Reading<'a>(&'a [u8]);

impl<'a> Reading<'a> {
    fn take(&mut self, count: usize) -> Answer<&'a [u8]> {
        if count > self.0.len() {
            return Err(strange());
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }
    fn number(&mut self) -> Answer<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn long(&mut self) -> Answer<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().expect("8")))
    }
    fn bytes(&mut self) -> Answer<&'a [u8]> {
        let count = self.number()? as usize;
        self.take(count)
    }
    fn attributes(&mut self) -> Answer<Attributes> {
        let flags = self.number()?;
        let mut found = Attributes::default();
        if flags & 1 != 0 {
            found.size = self.long()?;
        }
        if flags & 2 != 0 {
            self.take(8)?;
        }
        if flags & 4 != 0 {
            found.folder = self.number()? & 0o170000 == 0o040000;
        }
        if flags & 8 != 0 {
            self.number()?;
            found.modified = i64::from(self.number()?) * 1000;
        }
        if flags & 0x8000_0000 != 0 {
            for _ in 0..self.number()? {
                self.bytes()?;
                self.bytes()?;
            }
        }
        Ok(found)
    }
}

#[derive(Default)]
struct Attributes {
    size: u64,
    folder: bool,
    modified: i64,
}

fn packet(kind: u8, id: Option<u32>, fields: &Fields) -> Vec<u8> {
    let body = fields.0.len() + 1 + if id.is_some() { 4 } else { 0 };
    let mut packet = Vec::with_capacity(body + 4);
    packet.extend((body as u32).to_be_bytes());
    packet.push(kind);
    packet.extend(id.into_iter().flat_map(u32::to_be_bytes));
    packet.extend(&fields.0);
    packet
}

async fn receive(input: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let size = input.read_u32().await? as usize;
    if size == 0 || size > LARGEST {
        return Err(std::io::Error::other("taille inattendue"));
    }
    let mut body = vec![0; size];
    input.read_exact(&mut body).await?;
    Ok(body)
}

impl Sftp {
    /// Starts the program and agrees on the version. `root`: the folder of the
    /// store, as the server names it.
    pub async fn start(mut command: Command, root: &str) -> Stored<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| StoreError::Other(format!("ssh ne démarre pas : {error}")))?;
        let (input, output) = (
            child.stdin.take().expect("piped"),
            child.stdout.take().expect("piped"),
        );
        let mut errors = child.stderr.take().expect("piped");
        let said = tokio::spawn(async move {
            let mut said = Vec::new();
            let _ = (&mut errors).take(8_192).read_to_end(&mut said).await;
            // Read on, for a program that would wait for its output to be read.
            let _ = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
            String::from_utf8_lossy(&said).into_owned()
        });
        match tokio::time::timeout(LIMIT, Self::over(input, output, root)).await {
            Ok(Ok(mut store)) => {
                store._child = Some(child);
                Ok(store)
            }
            Ok(Err(_)) => {
                let _ = child.kill().await;
                let said = tokio::time::timeout(Duration::from_secs(1), said).await;
                Err(refusal(&said.ok().and_then(Result::ok).unwrap_or_default()))
            }
            Err(_) => Err(StoreError::Offline("aucune réponse".into())),
        }
    }

    async fn over(
        mut input: impl AsyncWrite + Unpin + Send + 'static,
        mut output: impl AsyncRead + Unpin + Send + 'static,
        root: &str,
    ) -> std::io::Result<Self> {
        input
            .write_all(&packet(1, None, &Fields::default().number(3)))
            .await?;
        input.flush().await?;
        if receive(&mut output).await?[0] != 2 {
            return Err(std::io::Error::other("version inattendue"));
        }
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (out, mut queue) = mpsc::channel::<Vec<u8>>(AT_ONCE);
        tokio::spawn(async move {
            while let Some(packet) = queue.recv().await {
                if input.write_all(&packet).await.is_err() || input.flush().await.is_err() {
                    break;
                }
            }
        });
        let answers = waiting.clone();
        tokio::spawn(async move {
            while let Ok(mut body) = receive(&mut output).await {
                if body.len() < 5 {
                    break;
                }
                let id = u32::from_be_bytes(body[1..5].try_into().expect("4"));
                let kind = body[0];
                body.drain(..5);
                let asked = answers.held().as_mut().and_then(|all| all.remove(&id));
                if let Some(asked) = asked {
                    let _ = asked.send((kind, body));
                }
            }
            // Those who wait learn it at once, and nobody waits after.
            *answers.held() = None;
        });
        Ok(Self {
            root: root.trim_end_matches('/').into(),
            next: AtomicU32::new(1),
            out,
            waiting,
            _child: None,
        })
    }

    async fn ask(&self, kind: u8, fields: Fields) -> Answer<(u8, Vec<u8>)> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tell, answer) = oneshot::channel();
        self.waiting
            .held()
            .as_mut()
            .ok_or_else(lost)?
            .insert(id, tell);
        let exchange = async {
            self.out
                .send(packet(kind, Some(id), &fields))
                .await
                .map_err(|_| lost())?;
            answer.await.map_err(|_| lost())
        };
        let (kind, body) = match tokio::time::timeout(LIMIT, exchange).await {
            Ok(answer) => answer?,
            Err(_) => {
                // Nothing sent on it is sure any more.
                *self.waiting.held() = None;
                return Err(StoreError::Offline("aucune réponse".into()).into());
            }
        };
        if kind != STATUS {
            return Ok((kind, body));
        }
        let mut fields = Reading(&body);
        match fields.number()? {
            0 => Ok((STATUS, Vec::new())),
            code => {
                let why = fields.bytes().map(String::from_utf8_lossy);
                Err(Failure::Code(code, why.unwrap_or_default().into_owned()))
            }
        }
    }

    async fn expect(&self, kind: u8, fields: Fields, wanted: u8) -> Answer<Vec<u8>> {
        match self.ask(kind, fields).await? {
            (kind, body) if kind == wanted => Ok(body),
            _ => Err(strange()),
        }
    }

    fn at(&self, path: &str) -> Stored<Vec<u8>> {
        Ok(format!("{}/{}", self.root, clean(path)?).into_bytes())
    }

    fn handle(body: &[u8]) -> Answer<Vec<u8>> {
        Ok(Reading(body).bytes()?.to_vec())
    }

    async fn open(&self, path: &[u8], flags: u32) -> Answer<Vec<u8>> {
        let fields = Fields::default().bytes(path).number(flags).number(0);
        Self::handle(&self.expect(OPEN, fields, HANDLE).await?)
    }

    async fn close(&self, handle: &[u8]) -> Answer<()> {
        self.expect(CLOSE, Fields::default().bytes(handle), STATUS)
            .await
            .map(drop)
    }

    async fn attributes(&self, kind: u8, of: &[u8]) -> Answer<Attributes> {
        let body = self
            .expect(kind, Fields::default().bytes(of), ATTRS)
            .await?;
        Reading(&body).attributes()
    }

    /// The folders that lead to this file.
    async fn make_way(&self, path: &str) -> Answer<()> {
        for (end, _) in path.match_indices('/') {
            let fields = Fields::default().bytes(&self.at(&path[..end])?).number(0);
            match self.ask(MKDIR, fields).await {
                // Already there, or its absence is told by what follows.
                Ok(_) | Err(Failure::Code(..)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    async fn fill(&self, handle: &[u8], data: &[u8]) -> Answer<()> {
        futures_util::stream::iter((0..data.len()).step_by(BLOCK))
            .map(|from: usize| {
                let block = &data[from..data.len().min(from + BLOCK)];
                let fields = Fields::default()
                    .bytes(handle)
                    .long(from as u64)
                    .bytes(block);
                self.expect(WRITE, fields, STATUS)
            })
            .buffer_unordered(AT_ONCE)
            .try_for_each(|_| async { Ok(()) })
            .await
    }

    /// The data, whole, in a file that does not have its name yet.
    async fn arrive(&self, data: &[u8]) -> Answer<Vec<u8>> {
        let name = format!("{ARRIVING}/{}", uuid::Uuid::new_v4());
        let path = self.at(&name)?;
        let handle = match self.open(&path, TO_WRITE).await {
            Err(Failure::Code(NO_SUCH_FILE, _)) => {
                self.make_way(&name).await?;
                self.open(&path, TO_WRITE).await?
            }
            opened => opened?,
        };
        let filled = self.fill(&handle, data).await;
        let closed = self.close(&handle).await;
        if let Err(error) = filled.and(closed) {
            let _ = self.ask(REMOVE, Fields::default().bytes(&path)).await;
            return Err(error);
        }
        Ok(path)
    }

    /// Gives its name to what has arrived, with one of the extensions of OpenSSH.
    async fn name(&self, how: &str, from: &[u8], path: &str) -> Answer<()> {
        let to = self.at(path)?;
        let fields = || {
            Fields::default()
                .bytes(how.as_bytes())
                .bytes(from)
                .bytes(&to)
        };
        match self.expect(EXTENDED, fields(), STATUS).await {
            Err(Failure::Code(NO_SUCH_FILE, _)) => {
                self.make_way(path).await?;
                self.expect(EXTENDED, fields(), STATUS).await.map(drop)
            }
            done => done.map(drop),
        }
    }

    async fn read_all(&self, path: &str) -> Answer<Vec<u8>> {
        let handle = self.open(&self.at(path)?, TO_READ).await?;
        let read = async {
            let size = self.attributes(FSTAT, &handle).await?.size as usize;
            let handle = &handle;
            let parts: Vec<Vec<u8>> = futures_util::stream::iter((0..size).step_by(BLOCK))
                .map(|start| async move {
                    let end = (start + BLOCK).min(size);
                    let mut part = Vec::with_capacity(end - start);
                    // A server may give less than asked.
                    while start + part.len() < end {
                        let fields = Fields::default()
                            .bytes(handle)
                            .long((start + part.len()) as u64)
                            .number((end - start - part.len()) as u32);
                        let body = self.expect(READ, fields, DATA).await?;
                        let given = Reading(&body).bytes()?;
                        if given.is_empty() {
                            return Err(strange());
                        }
                        part.extend(given);
                    }
                    Ok(part)
                })
                .buffered(AT_ONCE)
                .try_collect()
                .await?;
            Ok(parts.concat())
        }
        .await;
        let _ = self.close(&handle).await;
        read
    }

    async fn list_all(&self, path: &[u8]) -> Answer<Vec<Entry>> {
        let body = self
            .expect(OPENDIR, Fields::default().bytes(path), HANDLE)
            .await?;
        let handle = Self::handle(&body)?;
        let mut entries = Vec::new();
        let read = loop {
            let asked = Fields::default().bytes(&handle);
            let body = match self.expect(READDIR, asked, NAME).await {
                Ok(body) => body,
                Err(Failure::Code(EOF, _)) => break Ok(()),
                Err(error) => break Err(error),
            };
            let mut fields = Reading(&body);
            for _ in 0..fields.number()? {
                let name = String::from_utf8(fields.bytes()?.to_vec());
                fields.bytes()?;
                let found = fields.attributes()?;
                if let Some(name) = name.ok().filter(|name| clean(name).is_ok()) {
                    entries.push(Entry {
                        name,
                        folder: found.folder,
                        size: found.size,
                        modified: found.modified,
                    });
                }
            }
        };
        let _ = self.close(&handle).await;
        read.map(|()| entries)
    }

    async fn remove_all(&self, path: &str) -> Answer<()> {
        let at = self.at(path)?;
        let missing = |done: Answer<()>| match done {
            Err(Failure::Code(NO_SUCH_FILE, _)) => Ok(()),
            done => done,
        };
        let folder = match self.attributes(LSTAT, &at).await {
            Err(Failure::Code(NO_SUCH_FILE, _)) => return Ok(()),
            found => found?.folder,
        };
        let how = if folder {
            for entry in self.list_all(&at).await? {
                Box::pin(self.remove_all(&format!("{path}/{}", entry.name))).await?;
            }
            RMDIR
        } else {
            REMOVE
        };
        let fields = Fields::default().bytes(&at);
        missing(self.expect(how, fields, STATUS).await.map(drop))
    }
}

/// Why `ssh` ended, from what it wrote.
fn refusal(said: &str) -> StoreError {
    let last = said
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("aucune réponse")
        .trim();
    if said.contains("IDENTIFICATION HAS CHANGED") || said.contains("Host key verification failed")
    {
        StoreError::Refused("le serveur n'est plus celui que cet ordinateur connaît. S'il a été réinstallé, vérifie son empreinte, puis oublie l'ancienne".into())
    } else if said.contains("Permission denied") || said.contains("Too many authentication") {
        StoreError::Refused("le serveur ne connaît pas la clé de cet ordinateur".into())
    } else {
        StoreError::Offline(crate::redact::excerpt(last, 200))
    }
}

#[async_trait]
impl Store for Sftp {
    async fn read(&self, path: &str) -> Stored<Option<Vec<u8>>> {
        match self.read_all(path).await {
            Err(Failure::Code(NO_SUCH_FILE, _)) => Ok(None),
            read => Ok(Some(read?)),
        }
    }

    async fn write(&self, path: &str, data: &[u8]) -> Stored<()> {
        let arrived = self.arrive(data).await?;
        Ok(self
            .name("posix-rename@openssh.com", &arrived, path)
            .await?)
    }

    async fn create(&self, path: &str, data: &[u8]) -> Stored<bool> {
        let arrived = self.arrive(data).await?;
        let made = self.name("hardlink@openssh.com", &arrived, path).await;
        let _ = self.ask(REMOVE, Fields::default().bytes(&arrived)).await;
        match made {
            Ok(()) => Ok(true),
            // The same answer for any reason: look whether the name is taken.
            Err(Failure::Code(code, why)) => match self.attributes(LSTAT, &self.at(path)?).await {
                Ok(_) => Ok(false),
                Err(_) => Err(Failure::Code(code, why).into()),
            },
            Err(error) => Err(error.into()),
        }
    }

    async fn list(&self, path: &str) -> Stored<Vec<Entry>> {
        match self.list_all(&self.at(path)?).await {
            Err(Failure::Code(NO_SUCH_FILE, _)) => Ok(Vec::new()),
            listed => Ok(listed?),
        }
    }

    async fn rename(&self, from: &str, to: &str) -> Stored<bool> {
        self.make_way(to).await?;
        let fields = Fields::default()
            .bytes(&self.at(from)?)
            .bytes(&self.at(to)?);
        match self.expect(RENAME, fields, STATUS).await {
            Ok(_) => Ok(true),
            Err(Failure::Code(NO_SUCH_FILE, _)) => Ok(false),
            Err(Failure::Code(code, why)) => match self.attributes(LSTAT, &self.at(to)?).await {
                Ok(_) => Ok(false),
                Err(_) => Err(Failure::Code(code, why).into()),
            },
            Err(error) => Err(error.into()),
        }
    }

    async fn remove(&self, path: &str) -> Stored<()> {
        Ok(self.remove_all(path).await?)
    }

    async fn space(&self) -> Stored<Space> {
        let root = if self.root.is_empty() {
            "/"
        } else {
            &self.root
        };
        let fields = Fields::default()
            .bytes(b"statvfs@openssh.com")
            .bytes(root.as_bytes());
        let body = self.expect(EXTENDED, fields, EXTENDED_REPLY).await?;
        let mut fields = Reading(&body);
        let mut next = || fields.long().map_err(StoreError::from);
        let (_, unit, blocks, _, available) = (next()?, next()?, next()?, next()?, next()?);
        Ok(Space {
            total: blocks.saturating_mul(unit),
            free: available.saturating_mul(unit),
        })
    }

    async fn now(&self) -> Stored<i64> {
        let path = self.arrive(b"").await?;
        let found = self.attributes(LSTAT, &path).await;
        let _ = self.ask(REMOVE, Fields::default().bytes(&path)).await;
        Ok(found?.modified)
    }
}

#[cfg(all(test, unix))]
mod tests;
