//! Dictation: the microphone's voice becomes text with Whisper large-v3,
//! loaded once and kept ready while Agion runs. The heavy lifting happens in
//! a Python worker (faster-whisper / CTranslate2 on the GPU) that speaks
//! newline-delimited JSON. The installation of Swarm is reused when Agion
//! has none of its own.

use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const MODEL_ID: &str = "faster-whisper-large-v3";
pub const MODEL_TITLE: &str = "Whisper large-v3";
const WORKER_SCRIPT: &str = include_str!("../worker/whisper_worker.py");
const SAMPLE_RATE: usize = 16_000;
/// Audio read again for the live text: beyond, only the end is transcribed.
const LIVE_SECONDS: usize = 20;
/// The model loads in a few seconds; a worker silent for longer is given up.
const LOAD_PATIENCE: Duration = Duration::from_secs(180);
const ANSWER_PATIENCE: Duration = Duration::from_secs(120);
const MISSING: &str = "Whisper n'est pas installé sur cet ordinateur.";

/// What the settings page shows of the engine.
#[derive(Clone, Debug, Default, Serialize)]
pub struct VoiceStatus {
    /// off | missing | loading | ready | error
    pub state: String,
    pub model: String,
    pub device: Option<String>,
    pub compute_type: Option<String>,
    pub error: Option<String>,
    /// Where the engine comes from: "Agion" or "Swarm".
    pub source: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VoiceResult {
    pub text: String,
    pub language: String,
    pub elapsed_ms: u64,
}

struct Install {
    python: PathBuf,
    model: PathBuf,
    source: &'static str,
}

fn model_files_ok(dir: &Path) -> bool {
    ["model.bin", "config.json", "tokenizer.json", "preprocessor_config.json"]
        .iter()
        .all(|name| fs::metadata(dir.join(name)).map(|m| m.len() > 0).unwrap_or(false))
}

/// The Python runtime and the model: Agion's own first, then Swarm's.
fn find_install(data_dir: &Path) -> Option<Install> {
    let mut candidates: Vec<(PathBuf, PathBuf, &'static str)> = vec![(
        data_dir.join("whisper-venv").join("Scripts").join("python.exe"),
        data_dir.join("models").join(MODEL_ID),
        "Agion",
    )];
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let swarm = local.join("Swarm");
        candidates.push((
            swarm.join("whisper-venv").join("Scripts").join("python.exe"),
            swarm.join("models").join(MODEL_ID),
            "Swarm",
        ));
    }
    candidates.into_iter().find_map(|(python, model, source)| {
        (python.is_file() && model_files_ok(&model)).then_some(Install { python, model, source })
    })
}

/// Writes the embedded worker next to the data, so the Python side always
/// matches this build.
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
        let script = ensure_script(data_dir)?;
        let mut command = Command::new(&install.python);
        command
            .arg("-u")
            .arg(&script)
            .arg("--model-dir")
            .arg(&install.model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUNBUFFERED", "1");
        #[cfg(windows)]
        command.creation_flags(crate::server::CREATE_NO_WINDOW);
        let mut child = command
            .spawn()
            .map_err(|e| format!("Démarrage du moteur Whisper : {e}"))?;
        let stdin = child.stdin.take().ok_or("Flux stdin Whisper indisponible")?;
        let stdout = child.stdout.take().ok_or("Flux stdout Whisper indisponible")?;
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
                            elapsed_ms: value.get("elapsed_ms").and_then(Value::as_u64).unwrap_or(0),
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
    status: VoiceStatus,
    /// Audio of the dictation in progress, 16 kHz mono.
    audio: Vec<f32>,
    session: u64,
    seq: u64,
}

fn engine() -> MutexGuard<'static, Engine> {
    static ENGINE: OnceLock<Mutex<Engine>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            Mutex::new(Engine {
                worker: None,
                status: VoiceStatus {
                    state: "off".into(),
                    model: MODEL_TITLE.into(),
                    ..Default::default()
                },
                audio: Vec::new(),
                session: 0,
                seq: 0,
            })
        })
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn status() -> VoiceStatus {
    engine().status.clone()
}

fn ensure_worker(engine: &mut Engine, data_dir: &Path) -> Result<(), String> {
    if engine.worker.is_some() {
        return Ok(());
    }
    let Some(install) = find_install(data_dir) else {
        engine.status = VoiceStatus {
            state: "missing".into(),
            model: MODEL_TITLE.into(),
            error: Some(MISSING.into()),
            ..Default::default()
        };
        return Err(MISSING.into());
    };
    engine.status = VoiceStatus {
        state: "loading".into(),
        model: MODEL_TITLE.into(),
        source: Some(install.source.into()),
        ..Default::default()
    };
    match Worker::spawn(&install, data_dir) {
        Ok(worker) => {
            engine.status = VoiceStatus {
                state: "ready".into(),
                model: MODEL_TITLE.into(),
                device: Some(worker.device.clone()),
                compute_type: Some(worker.compute_type.clone()),
                source: Some(install.source.into()),
                error: None,
            };
            engine.worker = Some(worker);
            Ok(())
        }
        Err(error) => {
            engine.status = VoiceStatus {
                state: "error".into(),
                model: MODEL_TITLE.into(),
                source: Some(install.source.into()),
                error: Some(error.clone()),
                ..Default::default()
            };
            Err(error)
        }
    }
}

/// Loads the model and keeps it ready. Called at startup and when the user
/// turns dictation back on.
pub fn start(data_dir: &Path) -> VoiceStatus {
    let mut engine = engine();
    let _ = ensure_worker(&mut engine, data_dir);
    engine.status.clone()
}

/// Gives the GPU memory back: the worker is killed.
pub fn stop() {
    let mut engine = engine();
    engine.worker = None;
    engine.audio.clear();
    engine.status = VoiceStatus {
        state: "off".into(),
        model: MODEL_TITLE.into(),
        ..Default::default()
    };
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
    if let Err(error) = &outcome {
        // A worker that failed or went silent is replaced on the next try.
        engine.worker = None;
        engine.status = VoiceStatus {
            state: "error".into(),
            model: MODEL_TITLE.into(),
            error: Some(error.clone()),
            ..Default::default()
        };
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

    #[test]
    fn agions_own_install_wins_over_swarms() {
        let dir = tempfile::tempdir().unwrap();
        let python = dir.path().join("whisper-venv").join("Scripts").join("python.exe");
        let model = dir.path().join("models").join(MODEL_ID);
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        fs::create_dir_all(&model).unwrap();
        fs::write(&python, "").unwrap();
        for name in ["model.bin", "config.json", "tokenizer.json", "preprocessor_config.json"] {
            fs::write(model.join(name), "x").unwrap();
        }
        let found = find_install(dir.path()).unwrap();
        assert_eq!(found.source, "Agion");
        assert_eq!(found.python, python);
        // A model without its files is not an install.
        fs::remove_file(model.join("model.bin")).unwrap();
        assert!(find_install(dir.path()).map(|i| i.source) != Some("Agion"));
    }

    #[test]
    fn the_embedded_worker_is_the_one_that_speaks_whisper() {
        assert!(WORKER_SCRIPT.contains("WhisperModel") && WORKER_SCRIPT.contains("faster_whisper"));
    }
}
