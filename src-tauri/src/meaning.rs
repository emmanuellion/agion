//! Search by meaning: a small embeddings model turns every passage of the
//! conversations into a vector, and a search finds the closest ones. All of it
//! stays on this computer: the model runs in its own llama-server, started when
//! needed and stopped soon after.
//!
//! The index holds vectors and fingerprints, never the text itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::AppHandle;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::process::{Child, Command};

use crate::download::ModelFile;
use crate::panics::Held;
use crate::sessions::Session;
use crate::state::AppState;

/// Granite Embedding 107M Multilingual, by IBM, Apache 2.0. Pinned: another
/// file would make vectors that cannot be compared with the ones on the disk.
const MODEL: ModelFile = ModelFile {
    url: "https://huggingface.co/bartowski/granite-embedding-107m-multilingual-GGUF/resolve/52fed1c818636b7cb8c4e4e3ae73189efeb78081/granite-embedding-107m-multilingual-Q8_0.gguf",
    sha256: "15691dfe830257f569a1e3521977351d16eac18e48e414908dc98ed9b8455e07",
    size: 121_020_096,
};
const DIMS: usize = 384;

/// The model reads 512 tokens at once: a passage stays under, code included.
const PIECE_CHARS: usize = 700;
/// What is left of a passage the model still found too long.
const SHORT_CHARS: usize = 250;
// shortcut: the start of a very long message and the end of a very long conversation are enough to find them; raise these if passages are missed.
const PIECES_PER_MESSAGE: usize = 6;
const PIECES_PER_SESSION: usize = 400;
const BATCH: usize = 16;
/// Below, a passage has nothing to do with the search. Above, it may still not:
/// the score of this model does not tell, only the order does.
const FLOOR: f32 = 0.4;
/// The memory is given back after this long without a search.
const IDLE: Duration = Duration::from_secs(5 * 60);

/// One passage: its fingerprint, and its vector brought to whole numbers.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    hash: [u8; 8],
    vector: Vec<i8>,
}

struct Entry {
    updated_at: i64,
    pieces: Vec<Piece>,
}

/// The vectors of every conversation, one file each.
struct Index {
    dir: PathBuf,
    entries: HashMap<String, Entry>,
}

impl Index {
    fn load(dir: PathBuf) -> Self {
        let mut entries = HashMap::new();
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = file.path();
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::to_string);
            let entry = std::fs::read(&path).ok().and_then(|bytes| decode(&bytes));
            if let (Some(id), Some(entry)) = (id, entry) {
                entries.insert(id, entry);
            }
        }
        Self { dir, entries }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.bin"))
    }

    fn put(&mut self, id: &str, entry: Entry) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.path(id), encode(&entry))?;
        self.entries.insert(id.to_string(), entry);
        Ok(())
    }

    fn forget(&mut self, id: &str) {
        self.entries.remove(id);
        let _ = std::fs::remove_file(self.path(id));
    }

    /// The conversations closest to `query`, best first, each with its best passage.
    fn closest(&self, query: &[f32], limit: usize) -> Vec<(String, [u8; 8])> {
        let query = shrink(query);
        let mut found: Vec<(f32, &String, [u8; 8])> = self
            .entries
            .iter()
            .filter_map(|(id, entry)| {
                entry
                    .pieces
                    .iter()
                    .map(|piece| (likeness(&query, &piece.vector), id, piece.hash))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
            })
            .filter(|(score, ..)| *score >= FLOOR)
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found
            .into_iter()
            .take(limit)
            .map(|(_, id, hash)| (id.clone(), hash))
            .collect()
    }
}

fn encode(entry: &Entry) -> Vec<u8> {
    let mut bytes = entry.updated_at.to_le_bytes().to_vec();
    for piece in &entry.pieces {
        bytes.extend(piece.hash);
        bytes.extend(piece.vector.iter().map(|value| *value as u8));
    }
    bytes
}

/// None for a file cut short: the conversation is read again.
fn decode(bytes: &[u8]) -> Option<Entry> {
    let (updated_at, rest) = bytes.split_first_chunk::<8>()?;
    if rest.len() % (8 + DIMS) != 0 {
        return None;
    }
    let pieces = rest
        .chunks_exact(8 + DIMS)
        .filter_map(|piece| {
            let (hash, vector) = piece.split_first_chunk::<8>()?;
            Some(Piece {
                hash: *hash,
                vector: vector.iter().map(|value| *value as i8).collect(),
            })
        })
        .collect();
    Some(Entry {
        updated_at: i64::from_le_bytes(*updated_at),
        pieces,
    })
}

/// Four times smaller. The length is lost, and `likeness` does not look at it.
fn shrink(vector: &[f32]) -> Vec<i8> {
    let most = vector
        .iter()
        .fold(0f32, |most, value| most.max(value.abs()));
    if most == 0.0 {
        return vec![0; vector.len()];
    }
    vector
        .iter()
        .map(|value| (value / most * 127.0).round() as i8)
        .collect()
}

/// Cosine of the angle between two vectors: 1 for the same direction.
fn likeness(a: &[i8], b: &[i8]) -> f32 {
    let (mut dot, mut left, mut right) = (0i32, 0i32, 0i32);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (i32::from(*x), i32::from(*y));
        dot += x * y;
        left += x * x;
        right += y * y;
    }
    if left == 0 || right == 0 {
        return 0.0;
    }
    dot as f32 / ((left as f32).sqrt() * (right as f32).sqrt())
}

fn fingerprint(text: &str) -> [u8; 8] {
    let digest = Sha256::digest(text.as_bytes());
    std::array::from_fn(|at| digest[at])
}

/// A text cut between words, in passages the model can read.
fn split(text: &str) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut length = 0;
    for word in text.split_whitespace() {
        let word: String = word.chars().take(PIECE_CHARS).collect();
        let size = word.chars().count();
        if length > 0 && length + 1 + size > PIECE_CHARS {
            pieces.push(std::mem::take(&mut current));
            length = 0;
            if pieces.len() == PIECES_PER_MESSAGE {
                return pieces;
            }
        }
        if length > 0 {
            current.push(' ');
            length += 1;
        }
        current.push_str(&word);
        length += size;
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    pieces
}

/// What was said on both sides, the latest passages kept.
fn passages(session: &Session) -> Vec<String> {
    let mut pieces: Vec<String> = session
        .messages
        .iter()
        .filter(|message| message.role == "user" || message.role == "assistant")
        .filter_map(|message| message.content.as_deref())
        .flat_map(split)
        .collect();
    pieces.drain(..pieces.len().saturating_sub(PIECES_PER_SESSION));
    pieces
}

/// The passage as the list shows it.
fn excerpt(text: &str) -> String {
    let (cut, longer) = crate::tools::truncate_chars(text, 120);
    if longer {
        format!("{}…", cut.trim_end())
    } else {
        cut
    }
}

struct Engine {
    child: Child,
    port: u16,
    key: String,
    last_used: Instant,
}

/// The server of the embeddings model, while it runs. Held during a request.
static ENGINE: tokio::sync::Mutex<Option<Engine>> = tokio::sync::Mutex::const_new(None);
static INDEX: std::sync::Mutex<Option<Index>> = std::sync::Mutex::new(None);
/// One download or one reading of the conversations at a time.
static WORK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Asks the work under way to stop: the model is being removed.
static STOP: AtomicBool = AtomicBool::new(false);
static PROGRESS: std::sync::Mutex<Progress> = std::sync::Mutex::new(Progress {
    state: "",
    done: 0,
    total: 0,
    error: None,
});

struct Progress {
    state: &'static str,
    done: u64,
    total: u64,
    error: Option<String>,
}

/// What the settings show.
#[derive(Debug, Serialize)]
pub struct MeaningStatus {
    /// absent | downloading | reading | ready
    pub state: &'static str,
    /// Bytes while downloading, conversations while reading.
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    /// Size of the download, in bytes.
    pub size: u64,
}

fn report(state: &'static str, done: u64, total: u64) {
    let mut progress = PROGRESS.held();
    (progress.state, progress.done, progress.total) = (state, done, total);
}

fn settle(result: &Result<(), String>) {
    *PROGRESS.held() = Progress {
        state: "",
        done: 0,
        total: 0,
        error: result.as_ref().err().cloned(),
    };
}

fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("search")
}

fn model_file(data_dir: &Path) -> PathBuf {
    folder(data_dir).join("granite-embedding-107m-q8.gguf")
}

pub fn installed(data_dir: &Path) -> bool {
    MODEL.is_at(&model_file(data_dir))
}

pub fn status(data_dir: &Path) -> MeaningStatus {
    let progress = PROGRESS.held();
    let state = match progress.state {
        "" if installed(data_dir) => "ready",
        "" => "absent",
        busy => busy,
    };
    MeaningStatus {
        state,
        done: progress.done,
        total: progress.total,
        error: progress.error.clone(),
        size: MODEL.size,
    }
}

/// Runs `action` on the index, read from the disk the first time.
fn with_index<T>(data_dir: &Path, action: impl FnOnce(&mut Index) -> T) -> T {
    let mut index = INDEX.held();
    action(index.get_or_insert_with(|| Index::load(folder(data_dir).join("index"))))
}

/// Downloads the model, then reads the conversations.
pub async fn install(app: AppHandle, state: AppState) {
    {
        let Ok(_work) = WORK.try_lock() else { return };
        report("downloading", 0, MODEL.size);
        let result = download(&state.paths.data_dir).await;
        settle(&result);
        if result.is_err() {
            return;
        }
    }
    refresh(app, state).await;
}

async fn download(data_dir: &Path) -> Result<(), String> {
    MODEL
        .fetch(&model_file(data_dir), &STOP, |done| {
            report("downloading", done, MODEL.size)
        })
        .await
}

/// Removes the model and everything it computed.
pub async fn remove(data_dir: &Path) -> Result<(), String> {
    STOP.store(true, Ordering::Relaxed);
    let _work = WORK.lock().await;
    STOP.store(false, Ordering::Relaxed);
    stop().await;
    *INDEX.held() = None;
    settle(&Ok(()));
    match std::fs::remove_dir_all(folder(data_dir)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("suppression : {error}"))
        }
        _ => Ok(()),
    }
}

/// Forgets a deleted conversation.
pub fn forget(data_dir: &Path, id: &str) {
    if installed(data_dir) {
        with_index(data_dir, |index| index.forget(id));
    }
}

/// Reads the conversations that changed since the last time. Does nothing
/// without the model, or when a reading is already under way.
pub async fn refresh(app: AppHandle, state: AppState) {
    if !installed(&state.paths.data_dir) {
        return;
    }
    let Ok(_work) = WORK.try_lock() else { return };
    let result = match crate::server::resolve_binary(&app) {
        Ok(binary) => read_changed(&binary, &state).await,
        Err(error) => Err(error),
    };
    settle(&result);
}

async fn read_changed(binary: &Path, state: &AppState) -> Result<(), String> {
    let data_dir = &state.paths.data_dir;
    let dates: HashMap<String, i64> = state
        .sessions
        .read()
        .await
        .values()
        .map(|session| (session.id.clone(), session.updated_at))
        .collect();
    let changed: Vec<String> = with_index(data_dir, |index| {
        let gone: Vec<String> = index
            .entries
            .keys()
            .filter(|id| !dates.contains_key(*id))
            .cloned()
            .collect();
        for id in gone {
            index.forget(&id);
        }
        dates
            .iter()
            .filter(|(id, date)| {
                index
                    .entries
                    .get(*id)
                    .is_none_or(|entry| entry.updated_at != **date)
            })
            .map(|(id, _)| id.clone())
            .collect()
    });

    for (at, id) in changed.iter().enumerate() {
        if STOP.load(Ordering::Relaxed) {
            return Ok(());
        }
        report("reading", at as u64, changed.len() as u64);
        let read = state
            .sessions
            .read()
            .await
            .get(id)
            .map(|session| (session.updated_at, passages(session)));
        let Some((updated_at, texts)) = read else {
            continue;
        };
        let mut known: HashMap<[u8; 8], Vec<i8>> = with_index(data_dir, |index| {
            index
                .entries
                .get(id)
                .map(|entry| {
                    entry
                        .pieces
                        .iter()
                        .map(|piece| (piece.hash, piece.vector.clone()))
                        .collect()
                })
                .unwrap_or_default()
        });
        let missing: Vec<&String> = texts
            .iter()
            .filter(|text| !known.contains_key(&fingerprint(text)))
            .collect();
        for batch in missing.chunks(BATCH) {
            let vectors = embed(binary, state, batch).await?;
            known.extend(
                batch
                    .iter()
                    .zip(vectors)
                    .map(|(text, vector)| (fingerprint(text), shrink(&vector))),
            );
        }
        let pieces = texts
            .iter()
            .filter_map(|text| {
                let hash = fingerprint(text);
                Some(Piece {
                    hash,
                    vector: known.get(&hash)?.clone(),
                })
            })
            .collect();
        // Deleted while it was read: it must leave nothing behind.
        let sessions = state.sessions.read().await;
        if sessions.contains_key(id) {
            with_index(data_dir, |index| {
                index.put(id, Entry { updated_at, pieces })
            })
            .map_err(|error| format!("Index de recherche : {error}"))?;
        }
    }
    Ok(())
}

/// The conversations whose words are closest in meaning to `query`: their id
/// and the passage found. None of them without the model.
pub async fn search(
    app: &AppHandle,
    state: &AppState,
    query: &str,
    limit: usize,
) -> Result<Vec<(String, String)>, String> {
    if !installed(&state.paths.data_dir) {
        return Ok(Vec::new());
    }
    closest(&crate::server::resolve_binary(app)?, state, query, limit).await
}

async fn closest(
    binary: &Path,
    state: &AppState,
    query: &str,
    limit: usize,
) -> Result<Vec<(String, String)>, String> {
    let query: String = query.chars().take(PIECE_CHARS).collect();
    let vector = embed(binary, state, &[&query])
        .await?
        .pop()
        .unwrap_or_default();
    let found = with_index(&state.paths.data_dir, |index| index.closest(&vector, limit));
    let sessions = state.sessions.read().await;
    Ok(found
        .into_iter()
        .filter_map(|(id, hash)| {
            let text = passages(sessions.get(&id)?)
                .into_iter()
                .find(|text| fingerprint(text) == hash)?;
            Some((id, excerpt(&text)))
        })
        .collect())
}

/// The vectors of `texts`, in the same order. A passage the model refuses gets
/// one of zeros, close to nothing.
async fn embed(
    binary: &Path,
    state: &AppState,
    texts: &[&String],
) -> Result<Vec<Vec<f32>>, String> {
    let mut slot = ENGINE.lock().await;
    let alive = slot
        .as_mut()
        .is_some_and(|engine| matches!(engine.child.try_wait(), Ok(None)));
    if !alive {
        *slot = None;
        *slot = Some(start(binary, state).await?);
    }
    let engine = slot.as_mut().ok_or("model de recherche arrêté")?;
    engine.last_used = Instant::now();
    let all: Vec<&str> = texts.iter().map(|text| text.as_str()).collect();
    if let Some(vectors) = ask(&state.http, engine, &all).await? {
        return Ok(vectors);
    }
    let mut vectors = Vec::with_capacity(texts.len());
    for text in all {
        let short: String = text.chars().take(SHORT_CHARS).collect();
        let alone = ask(&state.http, engine, &[&short]).await?;
        vectors.push(
            alone
                .and_then(|mut found| found.pop())
                .unwrap_or_else(|| vec![0.0; DIMS]),
        );
    }
    Ok(vectors)
}

/// None when the server refused the texts, too long for the model.
async fn ask(
    http: &reqwest::Client,
    engine: &Engine,
    texts: &[&str],
) -> Result<Option<Vec<Vec<f32>>>, String> {
    #[derive(serde::Deserialize)]
    struct Answer {
        data: Vec<Vector>,
    }
    #[derive(serde::Deserialize)]
    struct Vector {
        index: usize,
        embedding: Vec<f32>,
    }
    let silent = |error: reqwest::Error| format!("Le model de recherche ne répond pas : {error}");
    let response = http
        .post(format!("http://127.0.0.1:{}/v1/embeddings", engine.port))
        .bearer_auth(&engine.key)
        .timeout(Duration::from_secs(60))
        .json(&serde_json::json!({ "input": texts }))
        .send()
        .await
        .map_err(silent)?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let mut data = response.json::<Answer>().await.map_err(silent)?.data;
    data.sort_by_key(|vector| vector.index);
    if data.len() != texts.len() || data.iter().any(|vector| vector.embedding.len() != DIMS) {
        return Err("Le model de recherche a donné une réponse inattendue.".into());
    }
    Ok(Some(
        data.into_iter().map(|vector| vector.embedding).collect(),
    ))
}

/// Starts the server and waits until it answers.
async fn start(binary: &Path, state: &AppState) -> Result<Engine, String> {
    let paths = &state.paths;
    let port = crate::server::choose_port(18_170);
    let key = uuid::Uuid::new_v4().to_string();
    let token = format!("agion-{}", uuid::Uuid::new_v4().simple());
    let log_path = paths.logs_dir.join("search.log");
    let log = std::fs::File::create(&log_path)
        .map_err(|error| format!("journal de la recherche : {error}"))?;
    let log_err = log
        .try_clone()
        .map_err(|error| format!("journal de la recherche : {error}"))?;
    let mut command = Command::new(binary);
    command
        .arg("-m")
        .arg(model_file(&paths.data_dir))
        .args([
            "--embeddings",
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ])
        // Four texts at once of 512 tokens, on the processor: fast enough, and the
        // graphics card stays to the model of the conversation.
        .args([
            "-c", "2048", "-b", "512", "-ub", "512", "-np", "4", "-ngl", "0",
        ])
        .args(["--alias", &token, "--api-key", &key])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Impossible de lancer le model de recherche : {error}"))?;
    let pid = child.id();
    crate::server::note_process(&paths.data_dir, crate::server::SEARCH_PID_FILE, pid, &token);

    let started = Instant::now();
    loop {
        if !matches!(child.try_wait(), Ok(None)) || started.elapsed() > Duration::from_secs(60) {
            let tail = crate::server::log_tail(&log_path, 5);
            return Err(format!("Le model de recherche n'a pas démarré.\n{tail}"));
        }
        let health = state
            .http
            .get(format!("http://127.0.0.1:{port}/health"))
            .timeout(Duration::from_secs(2))
            .send()
            .await;
        if health.is_ok_and(|response| response.status().is_success()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tauri::async_runtime::spawn(stop_when_idle(pid));
    Ok(Engine {
        child,
        port,
        key,
        last_used: Instant::now(),
    })
}

/// Stops the server `pid` once nobody uses it any more.
async fn stop_when_idle(pid: Option<u32>) {
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let mut slot = ENGINE.lock().await;
        match slot.as_ref() {
            Some(engine) if engine.child.id() == pid => {
                if engine.last_used.elapsed() >= IDLE {
                    if let Some(mut engine) = slot.take() {
                        let _ = engine.child.kill().await;
                    }
                    return;
                }
            }
            _ => return,
        }
    }
}

/// Stops the server, if it runs.
pub async fn stop() {
    // A start that hangs must not keep Agion from closing.
    if let Ok(mut slot) = tokio::time::timeout(Duration::from_secs(3), ENGINE.lock()).await {
        if let Some(mut engine) = slot.take() {
            let _ = engine.child.kill().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(at: usize) -> Vec<f32> {
        (0..DIMS)
            .map(|i| if i == at { 0.5 } else { 0.001 })
            .collect()
    }

    fn entry(updated_at: i64, texts: &[(&str, usize)]) -> Entry {
        let pieces = texts
            .iter()
            .map(|(text, at)| Piece {
                hash: fingerprint(text),
                vector: shrink(&axis(*at)),
            })
            .collect();
        Entry { updated_at, pieces }
    }

    #[test]
    fn finds_the_closest_conversation_and_its_passage() {
        let dir = tempfile::tempdir().unwrap();
        let mut index = Index::load(dir.path().join("index"));
        index
            .put("voyage", entry(1, &[("valise", 3), ("passeport", 7)]))
            .unwrap();
        index.put("cuisine", entry(2, &[("tarte", 9)])).unwrap();

        assert_eq!(
            index.closest(&axis(7), 5),
            vec![("voyage".to_string(), fingerprint("passeport"))]
        );
        assert!(index.closest(&axis(200), 5).is_empty());
        assert!(index.closest(&vec![0.0; DIMS], 5).is_empty());

        // The same after a restart, and a deleted conversation leaves no file.
        let mut index = Index::load(dir.path().join("index"));
        assert_eq!(index.entries["voyage"].updated_at, 1);
        assert_eq!(index.closest(&axis(9), 5)[0].0, "cuisine");
        index.forget("cuisine");
        assert!(index.closest(&axis(9), 5).is_empty());
        assert_eq!(
            std::fs::read_dir(dir.path().join("index")).unwrap().count(),
            1
        );
    }

    /// `AGION_LLAMA_SERVER=… cargo test --lib -- --ignored real_model`
    #[tokio::test]
    #[ignore = "requires network access and llama-server"]
    async fn a_real_model_finds_other_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut trip = Session::new(None);
        let say = |role: &str, text: &str| {
            let mut message = crate::sessions::Message::user(text);
            message.role = role.into();
            message
        };
        trip.messages = vec![
            say(
                "user",
                "Comment renouveler mon passeport avant le voyage au Japon ?",
            ),
            say("assistant", &"字".repeat(4000)),
        ];
        let state = crate::commands::test_state(dir.path().to_path_buf(), &trip);
        state.paths.ensure().unwrap();
        let mut slow = Session::new(None);
        slow.messages = vec![say(
            "user",
            "La requête SQL est lente, faut-il un index sur client_id ?",
        )];
        state
            .sessions
            .write()
            .await
            .insert(slow.id.clone(), slow.clone());
        download(dir.path()).await.unwrap();
        assert!(installed(dir.path()));
        let binary = PathBuf::from(std::env::var("AGION_LLAMA_SERVER").unwrap());

        read_changed(&binary, &state).await.unwrap();
        let found = closest(&binary, &state, "papiers pour partir à l'étranger", 5)
            .await
            .unwrap();
        assert_eq!(found[0].0, trip.id);
        assert!(found[0].1.contains("passeport"), "{found:?}");
        assert_eq!(
            closest(&binary, &state, "base de données qui rame", 5)
                .await
                .unwrap()[0]
                .0,
            slow.id
        );

        remove(dir.path()).await.unwrap();
        assert!(!folder(dir.path()).exists());
        assert!(ENGINE.lock().await.is_none());
    }

    #[test]
    fn a_damaged_file_is_left_aside() {
        let whole = encode(&entry(5, &[("a", 1), ("b", 2)]));
        assert_eq!(decode(&whole).unwrap().pieces.len(), 2);
        assert!(decode(&whole[..whole.len() - 1]).is_none());
        assert!(decode(&[1, 2]).is_none());
    }

    #[test]
    fn cuts_texts_between_words() {
        assert!(split("  \n ").is_empty());
        assert_eq!(split("bonjour\n\n  toi"), vec!["bonjour toi"]);
        let long = "été ".repeat(500);
        let pieces = split(&long);
        assert_eq!(pieces.len(), 3);
        assert!(pieces
            .iter()
            .all(|piece| piece.chars().count() <= PIECE_CHARS && piece.ends_with("été")));
        assert_eq!(split(&"é".repeat(5000)), vec!["é".repeat(PIECE_CHARS)]);
        assert_eq!(split(&"mot ".repeat(9000)).len(), PIECES_PER_MESSAGE);
    }

    #[test]
    fn a_smaller_vector_keeps_its_direction() {
        let vector: Vec<f32> = (0..DIMS)
            .map(|i| ((i * 37 % 101) as f32 - 50.0) / 900.0)
            .collect();
        let half: Vec<f32> = vector.iter().map(|value| value / 2.0).collect();
        assert!(likeness(&shrink(&vector), &shrink(&half)) > 0.999);
        assert_eq!(likeness(&shrink(&[0.0; 4]), &[1, 2, 3, 4]), 0.0);
    }
}
