//! Dictation: the microphone's voice becomes text with Whisper large-v3,
//! loaded by the first dictation and freed after a while without any. The heavy
//! lifting happens in a worker that speaks newline-delimited JSON.
//!
//! On Windows it is a Python script (faster-whisper / CTranslate2 on the GPU),
//! and the installation of Swarm is reused when Agion has none of its own. On
//! macOS it is a program bundled with Agion (whisper.cpp, on the graphics chip),
//! whose model is downloaded from the settings.

use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
#[cfg(target_os = "macos")]
use std::sync::OnceLock;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::download::ModelFile;
use crate::panics::Held;
use crate::state::AppState;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(not(target_os = "macos"))]
pub const MODEL_ID: &str = "faster-whisper-large-v3";
#[cfg(not(target_os = "macos"))]
pub const MODEL_TITLE: &str = "Whisper large-v3";
#[cfg(target_os = "macos")]
pub const MODEL_TITLE: &str = "Whisper large-v3 turbo";
/// The model of macOS, by OpenAI, MIT, converted by the authors of whisper.cpp.
/// None where the engine is installed by hand.
const DOWNLOAD: Option<ModelFile> = if cfg!(target_os = "macos") {
    Some(ModelFile {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        size: 574_041_195,
    })
} else {
    None
};
#[cfg(not(target_os = "macos"))]
const WORKER_SCRIPT: &str = include_str!("../worker/whisper_worker.py");
const SAMPLE_RATE: usize = 16_000;
/// Audio read again for the live text: beyond, only the end is transcribed.
const LIVE_SECONDS: usize = 20;
/// The model loads in a few seconds; a worker silent for longer is given up.
const LOAD_PATIENCE: Duration = Duration::from_secs(180);
const ANSWER_PATIENCE: Duration = Duration::from_secs(120);
/// Without a dictation for this long, the model gives its memory back.
const REST_AFTER: Duration = Duration::from_secs(10 * 60);
const REST_CHECK: Duration = Duration::from_secs(60);
const MISSING: &str = if cfg!(target_os = "macos") {
    "Le model de la dictée n'est pas encore téléchargé : va dans Réglages, « Voix »."
} else {
    "Whisper n'est pas installé sur cet ordinateur."
};

/// What the settings page shows of the engine.
#[derive(Clone, Debug, Default, Serialize)]
pub struct VoiceStatus {
    /// off | missing | downloading | idle | loading | ready | error
    /// `idle`: installed, and loaded by the next dictation.
    pub state: String,
    pub model: String,
    pub device: Option<String>,
    pub compute_type: Option<String>,
    pub error: Option<String>,
    /// Where the engine comes from: "Agion" or "Swarm".
    pub source: Option<String>,
    /// Size of the model Agion can download, in bytes; none where it cannot.
    pub size: Option<u64>,
    /// Bytes received, while downloading.
    pub done: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct VoiceResult {
    pub text: String,
    pub language: String,
    pub elapsed_ms: u64,
}

impl VoiceStatus {
    fn new(state: &str) -> Self {
        Self {
            state: state.into(),
            model: MODEL_TITLE.into(),
            size: DOWNLOAD.map(|file| file.size),
            ..Default::default()
        }
    }
}

struct Install {
    /// Python on Windows, the engine itself on macOS.
    program: PathBuf,
    model: PathBuf,
    source: &'static str,
}

#[cfg(not(target_os = "macos"))]
fn model_files_ok(dir: &Path) -> bool {
    [
        "model.bin",
        "config.json",
        "tokenizer.json",
        "preprocessor_config.json",
    ]
    .iter()
    .all(|name| {
        fs::metadata(dir.join(name))
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    })
}

fn model_file(data_dir: &Path) -> PathBuf {
    data_dir.join("voice").join("whisper-large-v3-turbo-q5.bin")
}

/// The engine bundled with Agion, found at startup.
#[cfg(target_os = "macos")]
static PROGRAM: OnceLock<Option<PathBuf>> = OnceLock::new();

#[cfg(target_os = "macos")]
pub fn use_program(path: Option<PathBuf>) {
    let _ = PROGRAM.set(path);
}

#[cfg(target_os = "macos")]
fn find_install(data_dir: &Path) -> Option<Install> {
    let model = model_file(data_dir);
    // Without the program, the start fails and says so.
    let program = PROGRAM
        .get()
        .cloned()
        .flatten()
        .unwrap_or_else(|| "whisper-worker".into());
    DOWNLOAD
        .is_some_and(|file| file.is_at(&model))
        .then_some(Install {
            program,
            model,
            source: "Agion",
        })
}

#[cfg(target_os = "macos")]
fn worker_command(install: &Install, _data_dir: &Path) -> Result<Command, String> {
    let mut command = Command::new(&install.program);
    command.arg("--model").arg(&install.model);
    Ok(command)
}

/// The Python runtime and the model: Agion's own first, then Swarm's.
#[cfg(not(target_os = "macos"))]
fn find_install(data_dir: &Path) -> Option<Install> {
    let mut candidates: Vec<(PathBuf, PathBuf, &'static str)> = vec![(
        data_dir
            .join("whisper-venv")
            .join("Scripts")
            .join("python.exe"),
        data_dir.join("models").join(MODEL_ID),
        "Agion",
    )];
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let swarm = local.join("Swarm");
        candidates.push((
            swarm
                .join("whisper-venv")
                .join("Scripts")
                .join("python.exe"),
            swarm.join("models").join(MODEL_ID),
            "Swarm",
        ));
    }
    candidates.into_iter().find_map(|(program, model, source)| {
        (program.is_file() && model_files_ok(&model)).then_some(Install {
            program,
            model,
            source,
        })
    })
}

#[cfg(not(target_os = "macos"))]
fn worker_command(install: &Install, data_dir: &Path) -> Result<Command, String> {
    let script = ensure_script(data_dir)?;
    let mut command = Command::new(&install.program);
    command
        .arg("-u")
        .arg(&script)
        .arg("--model-dir")
        .arg(&install.model)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1");
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    Ok(command)
}

/// Writes the embedded worker next to the data, so the Python side always
/// matches this build.
#[cfg(not(target_os = "macos"))]
fn ensure_script(data_dir: &Path) -> Result<PathBuf, String> {
    let path = data_dir.join("worker").join("whisper_worker.py");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Dossier worker : {e}"))?;
    }
    let up_to_date = fs::read_to_string(&path)
        .map(|existing| existing == WORKER_SCRIPT)
        .unwrap_or(false);
    if !up_to_date {
        fs::write(&path, WORKER_SCRIPT).map_err(|e| format!("Écriture du worker Whisper : {e}"))?;
    }
    Ok(path)
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    device: String,
    compute_type: String,
}

impl Worker {
    fn spawn(install: &Install, data_dir: &Path) -> Result<Self, String> {
        let mut command = worker_command(install, data_dir)?;
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| format!("Démarrage du moteur Whisper : {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or("Flux stdin Whisper indisponible")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("Flux stdout Whisper indisponible")?;
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut worker = Self {
            child,
            stdin,
            lines,
            device: "cuda".into(),
            compute_type: "float16".into(),
        };
        let line = worker
            .next(LOAD_PATIENCE)
            .map_err(|e| format!("Lecture du démarrage Whisper : {e}"))?;
        let value: Value = serde_json::from_str(&line)
            .map_err(|_| format!("Réponse Whisper illisible : {line}"))?;
        match value.get("type").and_then(Value::as_str) {
            Some("ready") => {
                worker.device = value
                    .get("device")
                    .and_then(Value::as_str)
                    .unwrap_or("cuda")
                    .to_string();
                worker.compute_type = value
                    .get("compute_type")
                    .and_then(Value::as_str)
                    .unwrap_or("float16")
                    .to_string();
                Ok(worker)
            }
            Some("fatal") => Err(value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("échec du chargement du modèle")
                .to_string()),
            _ => Err(format!("Réponse Whisper inattendue : {line}")),
        }
    }

    fn next(&self, patience: Duration) -> Result<String, String> {
        match self.lines.recv_timeout(patience) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => Err("le moteur Whisper ne répond plus".into()),
            Err(RecvTimeoutError::Disconnected) => Err("le moteur Whisper s'est arrêté".into()),
        }
    }

    /// Transcribes 16 kHz mono samples. Blocks until the worker replies.
    fn transcribe(
        &mut self,
        session: u64,
        seq: u64,
        last: bool,
        language: &str,
        beam: u32,
        samples: &[f32],
    ) -> Result<VoiceResult, String> {
        let mut raw = Vec::with_capacity(samples.len() * 4);
        for sample in samples {
            raw.extend_from_slice(&sample.to_le_bytes());
        }
        let request = json!({
            "cmd": "transcribe",
            "session": session,
            "seq": seq,
            "final": last,
            "language": language,
            "beam_size": beam,
            "samples": base64::engine::general_purpose::STANDARD.encode(raw),
        });
        writeln!(self.stdin, "{request}")
            .and_then(|()| self.stdin.flush())
            .map_err(|e| format!("Écriture vers Whisper : {e}"))?;
        loop {
            let line = self.next(ANSWER_PATIENCE)?;
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match value.get("type").and_then(Value::as_str) {
                Some("result") => {
                    if value.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                        return Ok(VoiceResult {
                            text: value
                                .get("text")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            language: value
                                .get("language")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            elapsed_ms: value
                                .get("elapsed_ms")
                                .and_then(Value::as_u64)
                                .unwrap_or(0),
                        });
                    }
                    return Err(value
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("Erreur de transcription Whisper")
                        .to_string());
                }
                Some("fatal") => {
                    return Err(value
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Erreur fatale Whisper")
                        .to_string());
                }
                _ => continue,
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "{{\"cmd\":\"quit\"}}");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Engine {
    worker: Option<Worker>,
    /// Audio of the dictation in progress, 16 kHz mono.
    audio: Vec<f32>,
    session: u64,
    seq: u64,
    /// When the worker last served.
    used: Option<Instant>,
}

static ENGINE: Mutex<Engine> = Mutex::new(Engine {
    worker: None,
    audio: Vec::new(),
    session: 0,
    seq: 0,
    used: None,
});

fn engine() -> MutexGuard<'static, Engine> {
    ENGINE.held()
}

/// Apart from the engine, which is held while it loads or listens: what it is
/// doing can be asked at any time.
static STATUS: Mutex<Option<VoiceStatus>> = Mutex::new(None);

fn report(status: VoiceStatus) {
    *STATUS.held() = Some(status);
}

fn fail(error: &str, source: Option<&str>) {
    report(VoiceStatus {
        error: Some(error.into()),
        source: source.map(str::to_string),
        ..VoiceStatus::new("error")
    });
}

pub fn status() -> VoiceStatus {
    STATUS
        .held()
        .clone()
        .unwrap_or_else(|| VoiceStatus::new("off"))
}

/// One download at a time.
static WORK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Asks the download under way to stop.
static STOP: AtomicBool = AtomicBool::new(false);

/// Downloads the model. The next dictation loads it.
pub async fn install(state: AppState) {
    let Some(file) = DOWNLOAD else { return };
    let Ok(_work) = WORK.try_lock() else { return };
    let dir = state.paths.data_dir.clone();
    let progress = |done| {
        report(VoiceStatus {
            done,
            ..VoiceStatus::new("downloading")
        })
    };
    progress(0);
    if let Err(error) = file.fetch(&model_file(&dir), &STOP, progress).await {
        // Still missing: the settings offer the download again.
        report(VoiceStatus {
            error: Some(error),
            ..VoiceStatus::new("missing")
        });
        return;
    }
    // Turned off during the download.
    if !state.config.read().await.ui.voice {
        report(VoiceStatus::new("off"));
        return;
    }
    let _ = tokio::task::spawn_blocking(move || look(&dir)).await;
}

/// Whether Agion downloaded the model itself, and so can delete it.
pub fn removable() -> bool {
    DOWNLOAD.is_some()
}

/// Removes the downloaded model, or gives its download up.
pub async fn remove(data_dir: &Path) -> Result<(), String> {
    if DOWNLOAD.is_none() {
        return Ok(());
    }
    STOP.store(true, Ordering::Relaxed);
    let _work = WORK.lock().await;
    STOP.store(false, Ordering::Relaxed);
    let _ = tokio::task::spawn_blocking(stop).await;
    let removed = fs::remove_file(model_file(data_dir));
    report(VoiceStatus::new("missing"));
    match removed {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("suppression : {error}"))
        }
        _ => Ok(()),
    }
}

fn ensure_worker(engine: &mut Engine, data_dir: &Path) -> Result<(), String> {
    engine.used = Some(Instant::now());
    if engine.worker.is_some() {
        return Ok(());
    }
    let Some(install) = find_install(data_dir) else {
        // A download under way says more than « missing ».
        if status().state != "downloading" {
            report(VoiceStatus::new("missing"));
        }
        return Err(MISSING.into());
    };
    let source = Some(install.source.to_string());
    report(VoiceStatus {
        source: source.clone(),
        ..VoiceStatus::new("loading")
    });
    match Worker::spawn(&install, data_dir) {
        Ok(worker) => {
            report(VoiceStatus {
                device: Some(worker.device.clone()),
                compute_type: Some(worker.compute_type.clone()),
                source,
                ..VoiceStatus::new("ready")
            });
            engine.worker = Some(worker);
            engine.used = Some(Instant::now());
            Ok(())
        }
        Err(error) => {
            fail(&error, Some(install.source));
            Err(error)
        }
    }
}

/// Says whether the engine is there, without loading it. Called at startup and
/// when the user turns dictation back on.
pub fn look(data_dir: &Path) -> VoiceStatus {
    let engine = engine();
    if engine.worker.is_none() && status().state != "downloading" {
        report(match find_install(data_dir) {
            Some(install) => idle(Some(install.source.into())),
            None => VoiceStatus::new("missing"),
        });
    }
    status()
}

fn idle(source: Option<String>) -> VoiceStatus {
    VoiceStatus {
        source,
        ..VoiceStatus::new("idle")
    }
}

/// Frees the model when no dictation used it for a while. Runs as long as Agion.
pub async fn watch() {
    loop {
        tokio::time::sleep(REST_CHECK).await;
        let _ = tokio::task::spawn_blocking(|| rest(REST_AFTER)).await;
    }
}

fn rest(after: Duration) {
    // Held while it loads or listens: it is not at rest.
    let Ok(mut engine) = ENGINE.try_lock() else {
        return;
    };
    if engine.worker.is_some() && engine.used.is_none_or(|used| used.elapsed() >= after) {
        engine.worker = None;
        report(idle(status().source));
    }
}

/// Loads the model, as soon as the user takes the microphone: it is ready, or
/// nearly, when they stop talking.
pub fn start(data_dir: &Path) -> VoiceStatus {
    let mut engine = engine();
    let _ = ensure_worker(&mut engine, data_dir);
    status()
}

/// Gives the GPU memory back: the worker is killed.
pub fn stop() {
    let mut engine = engine();
    engine.worker = None;
    engine.audio.clear();
    if status().state != "downloading" {
        report(VoiceStatus::new("off"));
    }
}

/// Adds a chunk of audio (base64 f32le, 16 kHz mono) to the dictation of
/// `session`. `last` transcribes all of it and ends the dictation; otherwise
/// only the end is read again, for the live text.
pub fn transcribe(
    data_dir: &Path,
    session: u64,
    chunk: &str,
    language: &str,
    last: bool,
) -> Result<VoiceResult, String> {
    let samples = decode(chunk)?;
    let mut engine = engine();
    if engine.session != session {
        engine.session = session;
        engine.audio.clear();
    }
    engine.audio.extend_from_slice(&samples);
    if engine.audio.is_empty() {
        return Ok(VoiceResult {
            text: String::new(),
            language: String::new(),
            elapsed_ms: 0,
        });
    }
    ensure_worker(&mut engine, data_dir)?;
    engine.seq += 1;
    let seq = engine.seq;
    let language = if language.is_empty() { "fr" } else { language };
    let (audio, beam) = if last {
        (std::mem::take(&mut engine.audio), 5)
    } else {
        let keep = LIVE_SECONDS * SAMPLE_RATE;
        let start = engine.audio.len().saturating_sub(keep);
        (engine.audio[start..].to_vec(), 1)
    };
    let worker = engine.worker.as_mut().expect("worker just ensured");
    let outcome = worker.transcribe(session, seq, last, language, beam, &audio);
    engine.used = Some(Instant::now());
    if let Err(error) = &outcome {
        // A worker that failed or went silent is replaced on the next try.
        engine.worker = None;
        fail(error, None);
    }
    outcome
}

/// Drops the audio of a dictation the user gave up on.
pub fn cancel(session: u64) {
    let mut engine = engine();
    if engine.session == session {
        engine.audio.clear();
    }
}

fn decode(chunk: &str) -> Result<Vec<f32>, String> {
    if chunk.is_empty() {
        return Ok(Vec::new());
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(chunk)
        .map_err(|e| format!("Audio illisible : {e}"))?;
    if raw.len() % 4 != 0 {
        return Err("Audio illisible : taille inattendue".into());
    }
    Ok(raw
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_goes_through_base64_as_float_samples() {
        let samples = [0.0f32, 0.5, -0.25, 1.0];
        let mut raw = Vec::new();
        for sample in samples {
            raw.extend_from_slice(&sample.to_le_bytes());
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(raw);
        assert_eq!(decode(&encoded).unwrap(), samples);
        assert!(decode("").unwrap().is_empty());
        assert!(decode("AAAA").is_err() || decode("AAAA").unwrap().len() == 1);
        assert!(decode("!!!").is_err());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn agions_own_install_wins_over_swarms() {
        let dir = tempfile::tempdir().unwrap();
        let python = dir
            .path()
            .join("whisper-venv")
            .join("Scripts")
            .join("python.exe");
        let model = dir.path().join("models").join(MODEL_ID);
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        fs::create_dir_all(&model).unwrap();
        fs::write(&python, "").unwrap();
        for name in [
            "model.bin",
            "config.json",
            "tokenizer.json",
            "preprocessor_config.json",
        ] {
            fs::write(model.join(name), "x").unwrap();
        }
        let found = find_install(dir.path()).unwrap();
        assert_eq!(found.source, "Agion");
        assert_eq!(found.program, python);
        // A model without its files is not an install.
        fs::remove_file(model.join("model.bin")).unwrap();
        assert!(find_install(dir.path()).map(|i| i.source) != Some("Agion"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_embedded_worker_is_the_one_that_speaks_whisper() {
        assert!(WORKER_SCRIPT.contains("WhisperModel") && WORKER_SCRIPT.contains("faster_whisper"));
    }

    /// `AGION_WHISPER_MODEL=… cargo test --lib -- --ignored the_engine_of_macos`,
    /// after scripts/build-whisper.sh. The voice of the system speaks.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn the_engine_of_macos_writes_what_it_hears() {
        let dir = tempfile::tempdir().unwrap();
        let missing = start(dir.path());
        assert_eq!(missing.state, "missing");
        assert!(missing.size.is_some());

        use_program(Some(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("binaries")
                .join(format!("whisper-worker-{}", env!("AGION_TARGET"))),
        ));
        fs::create_dir_all(model_file(dir.path()).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(
            std::env::var("AGION_WHISPER_MODEL").unwrap(),
            model_file(dir.path()),
        )
        .unwrap();
        // Found, and not loaded before a dictation asks for it.
        assert_eq!(look(dir.path()).state, "idle");
        assert!(engine().worker.is_none());
        let began = Instant::now();
        let ready = start(dir.path());
        assert_eq!(ready.state, "ready", "{:?}", ready.error);
        println!("chargé en {:?}", began.elapsed());

        let sound = dir.path().join("voice.wav");
        let said = Command::new("say")
            .args(["--data-format=LEF32@16000", "-o"])
            .arg(&sound)
            .arg("one two three")
            .status()
            .unwrap();
        assert!(said.success());
        let bytes = fs::read(&sound).unwrap();
        let data = bytes.windows(4).position(|part| part == b"data").unwrap() + 8;
        let samples = base64::engine::general_purpose::STANDARD
            .encode(&bytes[data..data + (bytes.len() - data) / 4 * 4]);
        assert!(!transcribe(dir.path(), 7, &samples, "auto", false)
            .unwrap()
            .text
            .is_empty());
        let heard = transcribe(dir.path(), 7, "", "auto", true).unwrap();
        assert!(
            !heard.text.is_empty() && !heard.language.is_empty(),
            "{heard:?}"
        );
        println!("{heard:?}");

        // Just used: it stays. Unused for long: it goes, and comes back alone.
        rest(REST_AFTER);
        assert_eq!(status().state, "ready");
        rest(Duration::ZERO);
        assert_eq!(
            (status().state.as_str(), status().source.as_deref()),
            ("idle", Some("Agion"))
        );
        assert!(engine().worker.is_none());
        assert!(!transcribe(dir.path(), 8, &samples, "auto", true)
            .unwrap()
            .text
            .is_empty());

        stop();
        assert_eq!(status().state, "off");
    }
}
