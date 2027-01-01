//! Agion as an activity on the Discord profile, when the user asks for it. It
//! goes through the local socket of the Discord app: Agion itself sends
//! nothing on the network. Closing the connection erases the activity.

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::config::UiConfig;
use crate::state::AppState;

/// How often what is shown is compared with what Agion does. Discord takes
/// five changes in twenty seconds.
const TICK: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 5_000 });
/// Between two looks for Discord, which may be closed.
const RETRY: Duration = Duration::from_secs(20);
/// A frame of Discord is a short JSON: past this, it is not Discord.
const MAX_FRAME: usize = 64 * 1024;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

trait Pipe: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Pipe for T {}

/// What the profile shows, and the Discord application it is shown under.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    app: String,
    text: String,
}

/// Why a connection ended.
#[derive(Debug, PartialEq)]
enum End {
    /// Discord was closed, or the setting was turned off.
    Gone,
    /// Discord refuses this application: asking again would change nothing.
    Refused(String),
}

/// Follows the settings and the work for the life of Agion.
pub async fn watch(state: AppState) {
    let since = crate::sessions::now_ms();
    let mut refused: Option<String> = None;
    loop {
        let Some(shown) = wanted(&state).await else {
            refused = None;
            tokio::time::sleep(TICK).await;
            continue;
        };
        if refused.as_ref() == Some(&shown.app) {
            tokio::time::sleep(TICK).await;
            continue;
        }
        if let Some(pipe) = connect().await {
            if let End::Refused(why) = show(pipe, &shown.app, since, || wanted(&state)).await {
                crate::note!("Discord refuse l'application {} : {why}", shown.app);
                refused = Some(shown.app);
                continue;
            }
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// None when nothing must be seen.
async fn wanted(state: &AppState) -> Option<Shown> {
    let (ui, workspace) = {
        let config = state.config.read().await;
        if !config.ui.discord || config.ui.discord_app.is_empty() {
            return None;
        }
        (config.ui.clone(), config.agent.workspace.clone())
    };
    let running = state.running.lock().await.clone();
    let project = if ui.discord_project && !running.is_empty() {
        let sessions = state.sessions.read().await;
        running
            .iter()
            .filter_map(|id| sessions.get(id))
            .filter(|session| !session.chat)
            .filter_map(|session| {
                // The copy of a worktree has a name of its own: the project is its repository.
                let folder = match &session.worktree {
                    Some(copy) => &copy.repo,
                    None => session.workspace.as_ref().unwrap_or(&workspace),
                };
                Some(Path::new(folder).file_name()?.to_string_lossy().to_string())
            })
            .min()
    } else {
        None
    };
    Some(Shown {
        text: text(&ui, english(&ui.language), !running.is_empty(), project),
        app: ui.discord_app,
    })
}

fn english(setting: &str) -> bool {
    match setting {
        "en" => true,
        "system" => sys_locale::get_locale().is_some_and(|locale| !locale.starts_with("fr")),
        _ => false,
    }
}

/// Empty: the name of Agion alone.
fn text(ui: &UiConfig, english: bool, working: bool, project: Option<String>) -> String {
    if !ui.discord_status {
        return String::new();
    }
    let text = match (working, project, english) {
        (true, Some(name), false) => format!("L'agent travaille sur {name}"),
        (true, Some(name), true) => format!("The agent is working on {name}"),
        (true, None, false) => "L'agent travaille".into(),
        (true, None, true) => "The agent is working".into(),
        (false, _, false) => "En pause".into(),
        (false, _, true) => "Idle".into(),
    };
    // The longest text Discord takes.
    text.chars().take(128).collect()
}

/// Shows what `wanted` gives until it gives nothing, or another application.
async fn show<F: std::future::Future<Output = Option<Shown>>>(
    mut pipe: Box<dyn Pipe>,
    app: &str,
    since: i64,
    wanted: impl Fn() -> F,
) -> End {
    let hello = json!({"v": 1, "client_id": app});
    if write(&mut pipe, HANDSHAKE, &hello).await.is_err() {
        return End::Gone;
    }
    let (mut ready, mut last) = (false, None);
    let mut received = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        // Reading is also how the end of Discord is seen.
        match tokio::time::timeout(TICK, pipe.read(&mut chunk)).await {
            Ok(Ok(0)) | Ok(Err(_)) => return End::Gone,
            Ok(Ok(length)) => received.extend_from_slice(&chunk[..length]),
            Err(_) => {}
        }
        loop {
            let (op, body) = match take(&mut received) {
                Ok(Some(frame)) => frame,
                Ok(None) => break,
                Err(()) => return End::Gone,
            };
            match op {
                FRAME if body["evt"] == "READY" => ready = true,
                FRAME if body["evt"] == "ERROR" => {
                    crate::note!("Discord : {}", body["data"]["message"]);
                }
                PING if write(&mut pipe, PONG, &body).await.is_err() => return End::Gone,
                // 4000: this application does not exist.
                CLOSE if body["code"] == 4000 => {
                    return End::Refused(body["message"].as_str().unwrap_or_default().into())
                }
                CLOSE => return End::Gone,
                _ => {}
            }
        }
        let now = match wanted().await {
            Some(shown) if shown.app == app => shown.text,
            _ => return End::Gone,
        };
        if ready && last.as_ref() != Some(&now) {
            if write(&mut pipe, FRAME, &activity(&now, since))
                .await
                .is_err()
            {
                return End::Gone;
            }
            last = Some(now);
        }
    }
}

fn activity(text: &str, since: i64) -> Value {
    let mut activity = json!({"timestamps": {"start": since}});
    if !text.is_empty() {
        activity["details"] = text.into();
    }
    json!({
        "cmd": "SET_ACTIVITY",
        "args": {"pid": std::process::id(), "activity": activity},
        "nonce": uuid::Uuid::new_v4().to_string(),
    })
}

/// A frame: its kind, its length, then its JSON.
async fn write(pipe: &mut Box<dyn Pipe>, op: u32, body: &Value) -> std::io::Result<()> {
    let body = body.to_string();
    let mut frame = op.to_le_bytes().to_vec();
    frame.extend((body.len() as u32).to_le_bytes());
    frame.extend(body.as_bytes());
    pipe.write_all(&frame).await
}

/// Takes the first whole frame out of what was received. An error: not Discord.
fn take(received: &mut Vec<u8>) -> Result<Option<(u32, Value)>, ()> {
    let Some(head) = received.first_chunk::<8>() else {
        return Ok(None);
    };
    let number =
        |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (op, length) = (number(0), number(4) as usize);
    if length > MAX_FRAME {
        return Err(());
    }
    if received.len() < 8 + length {
        return Ok(None);
    }
    let body = serde_json::from_slice(&received[8..8 + length]).map_err(|_| ())?;
    received.drain(..8 + length);
    Ok(Some((op, body)))
}

/// The first Discord that answers: several may be open (stable, PTB, Canary).
#[cfg(unix)]
async fn connect() -> Option<Box<dyn Pipe>> {
    let folder = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .find_map(std::env::var_os)
        .map_or_else(|| "/tmp".into(), std::path::PathBuf::from);
    // The two others: Discord installed by Flatpak or by Snap.
    for inside in ["", "app/com.discordapp.Discord", "snap.discord"] {
        for n in 0..10 {
            let path = folder.join(inside).join(format!("discord-ipc-{n}"));
            if let Ok(pipe) = tokio::net::UnixStream::connect(path).await {
                return Some(Box::new(pipe));
            }
        }
    }
    None
}

#[cfg(windows)]
async fn connect() -> Option<Box<dyn Pipe>> {
    (0..10).find_map(|n| {
        let pipe = tokio::net::windows::named_pipe::ClientOptions::new()
            .open(format!(r"\\.\pipe\discord-ipc-{n}"))
            .ok()?;
        Some(Box::new(pipe) as Box<dyn Pipe>)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn ui(status: bool) -> UiConfig {
        UiConfig {
            discord_status: status,
            ..UiConfig::default()
        }
    }

    #[test]
    fn nothing_is_seen_until_the_user_asks() {
        let ui = UiConfig::default();
        assert!(!ui.discord && !ui.discord_project);
    }

    #[test]
    fn the_text_says_only_what_is_allowed() {
        let project = || Some("agion".to_string());
        assert_eq!(text(&ui(false), false, true, project()), "");
        assert_eq!(text(&ui(true), false, true, None), "L'agent travaille");
        assert_eq!(
            text(&ui(true), true, true, project()),
            "The agent is working on agion"
        );
        assert_eq!(text(&ui(true), false, false, None), "En pause");
        let long = text(&ui(true), false, true, Some("é".repeat(300)));
        assert_eq!(long.chars().count(), 128);
    }

    async fn frame(pipe: &mut Box<dyn Pipe>, received: &mut Vec<u8>) -> Option<(u32, Value)> {
        loop {
            if let Some(frame) = take(received).unwrap() {
                return Some(frame);
            }
            let mut chunk = [0u8; 7];
            match pipe.read(&mut chunk).await.unwrap() {
                0 => return None,
                length => received.extend_from_slice(&chunk[..length]),
            }
        }
    }

    #[tokio::test]
    async fn the_activity_follows_the_work_then_goes() {
        let (ours, theirs) = tokio::io::duplex(4096);
        let shown = |text: &str| {
            Some(Shown {
                app: "42".into(),
                text: text.into(),
            })
        };
        let now = Arc::new(Mutex::new(shown("un")));
        let asked = now.clone();
        let client = tokio::spawn(async move {
            show(Box::new(ours), "42", 7, || {
                let shown = asked.lock().unwrap().clone();
                async move { shown }
            })
            .await
        });
        let (mut discord, mut received): (Box<dyn Pipe>, _) = (Box::new(theirs), Vec::new());
        let (op, hello) = frame(&mut discord, &mut received).await.unwrap();
        assert_eq!((op, &hello["client_id"]), (HANDSHAKE, &json!("42")));
        write(&mut discord, FRAME, &json!({"evt": "READY"}))
            .await
            .unwrap();
        let (_, first) = frame(&mut discord, &mut received).await.unwrap();
        assert_eq!(first["args"]["activity"]["details"], "un");
        assert_eq!(first["args"]["activity"]["timestamps"]["start"], 7);
        write(&mut discord, PING, &json!({"n": 1})).await.unwrap();
        let pong = frame(&mut discord, &mut received).await.unwrap();
        assert_eq!(pong, (PONG, json!({"n": 1})));
        *now.lock().unwrap() = shown("deux");
        let (_, second) = frame(&mut discord, &mut received).await.unwrap();
        assert_eq!(second["args"]["activity"]["details"], "deux");
        // Turned off: the connection closes, and Discord erases the activity.
        *now.lock().unwrap() = None;
        assert!(frame(&mut discord, &mut received).await.is_none());
        assert_eq!(client.await.unwrap(), End::Gone);
    }

    /// With Discord open: `cargo test real_discord -- --ignored`. Shows nothing.
    #[tokio::test]
    #[ignore]
    async fn a_real_discord_refuses_an_unknown_application() {
        let pipe = connect().await.expect("Discord fermé");
        let end = show(pipe, "1", 0, || async {
            Some(Shown {
                app: "1".into(),
                text: String::new(),
            })
        });
        let end = tokio::time::timeout(Duration::from_secs(15), end).await;
        assert!(matches!(end, Ok(End::Refused(_))), "{end:?}");
    }
}
