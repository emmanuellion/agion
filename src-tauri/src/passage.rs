//! The passage to the user's server: closed, unless the user opens it for one
//! conversation and a limited time.
//!
//! The key of the server is protected by a passphrase. Opening loads it, for
//! that time, in an `ssh-agent` of its own, and the commands of the chosen
//! conversation alone learn where it is. Without the passphrase, which Agion
//! never keeps, nobody can use the key: neither the agent of Agion, nor the
//! programs the sandbox does not hold, Claude Code and Codex.

use std::path::PathBuf;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Open {
    pub session_id: String,
    /// When it closes, in milliseconds.
    pub until: i64,
}

/// Who could use the key without the passage.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct KeyState {
    pub found: bool,
    /// Protected by a passphrase.
    pub encrypted: bool,
    /// Held by the agent of the computer, which gives it to every program.
    pub in_agent: bool,
    /// Its passphrase is in the keychain of macOS.
    pub in_keychain: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub open: Option<Open>,
    pub key: KeyState,
}

/// The longest it stays open, in minutes.
pub const LONGEST: u32 = 480;

/// What ssh reads to find the agent that holds the keys.
const SOCKET: &str = "SSH_AUTH_SOCK";

pub use system::{close, key_state, open, opened};

/// What a command of this conversation gets in its environment.
pub fn environment(session_id: &str) -> Option<(&'static str, PathBuf)> {
    system::socket(session_id).map(|socket| (SOCKET, socket))
}

/// Gives the passage to a program started for this conversation.
pub fn lend(command: &mut tokio::process::Command, session_id: &str) {
    if let Some((name, socket)) = environment(session_id) {
        command.env(name, socket);
    }
}

#[cfg(unix)]
mod system {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use super::{KeyState, Open, LONGEST, SOCKET};
    use crate::panics::Held;
    use crate::sessions::now_ms;

    /// The agent that holds the key. Dropped, it ends and forgets it.
    struct Agent {
        /// Waits on its input, then ends the agent: so the key goes with Agion
        /// even when Agion is killed.
        keeper: Child,
        folder: PathBuf,
    }

    /// Ends the agent when the input closes, and when it is asked to end.
    const KEEPER: &str = r#"ssh-agent -D -a "$1/agent" >/dev/null 2>&1 &
agent=$!
trap 'kill "$agent" 2>/dev/null; rm -rf "$1"; exit 0' EXIT TERM INT HUP
read -r _
"#;

    static NOW: Mutex<Option<(Open, Agent)>> = Mutex::new(None);
    /// Times it was closed: an opening under way then does not end open.
    static CLOSED: AtomicU64 = AtomicU64::new(0);

    impl Agent {
        fn start() -> Result<Self, String> {
            let failed = |error: std::io::Error| format!("ssh-agent ne démarre pas : {error}");
            // Short: the path of a socket is limited to about 100 characters.
            let folder = Path::new("/tmp").join(format!("agion-{}", uuid::Uuid::new_v4().simple()));
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&folder)
                .map_err(failed)?;
            let keeper = Command::new("/bin/sh")
                .args(["-c", KEEPER, "agion-passage"])
                .arg(&folder)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| {
                    let _ = std::fs::remove_dir(&folder);
                    failed(error)
                })?;
            let agent = Self { keeper, folder };
            let started = Instant::now();
            while !agent.socket().exists() {
                if started.elapsed() > Duration::from_secs(5) {
                    return Err("ssh-agent ne démarre pas.".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(agent)
        }

        fn socket(&self) -> PathBuf {
            self.folder.join("agent")
        }

        /// Loads the key, which the agent forgets by itself after `seconds`.
        fn load(&self, key: &Path, seconds: u64, passphrase: &str) -> Result<(), String> {
            // ssh-add has no terminal to ask in: it asks this, which gives what it is given.
            let ask = self.folder.join("ask");
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o700)
                .open(&ask)
                .and_then(|mut file| file.write_all(b"#!/bin/sh\nexec cat\n"))
                .map_err(|error| format!("la clé ne se charge pas : {error}"))?;
            let mut command = Command::new("ssh-add");
            command
                .args(["-q", "-t", &seconds.to_string()])
                .arg(key)
                .env(SOCKET, self.socket())
                .env("SSH_ASKPASS", &ask)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("DISPLAY", ":0");
            let given = format!("{passphrase}\n");
            let done = within(command, given.as_bytes(), Duration::from_secs(20));
            let _ = std::fs::remove_file(&ask);
            match done {
                Some((true, _)) => Ok(()),
                Some((false, _)) => {
                    Err("La clé ne s'ouvre pas. Vérifie la phrase de passe.".into())
                }
                None => Err("ssh-add ne répond pas.".into()),
            }
        }
    }

    impl Drop for Agent {
        fn drop(&mut self) {
            drop(self.keeper.stdin.take());
            let started = Instant::now();
            while !matches!(self.keeper.try_wait(), Ok(Some(_))) {
                if started.elapsed() > Duration::from_secs(2) {
                    let _ = self.keeper.kill();
                    let _ = self.keeper.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// Whether the command succeeded, and what it wrote. None past `limit`.
    fn within(mut command: Command, input: &[u8], limit: Duration) -> Option<(bool, String)> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        // A few bytes: they fit in the pipe, read or not.
        let _ = child.stdin.take().map(|mut pipe| pipe.write_all(input));
        let started = Instant::now();
        while child.try_wait().ok()?.is_none() {
            if started.elapsed() > limit {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().ok()?;
        Some((
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        ))
    }

    /// The passage open now. Past its time, it closes here.
    pub fn opened() -> Option<Open> {
        let mut now = NOW.held();
        if now.as_ref().is_some_and(|(open, _)| open.until <= now_ms()) {
            *now = None;
        }
        now.as_ref().map(|(open, _)| open.clone())
    }

    pub fn socket(session_id: &str) -> Option<PathBuf> {
        let mut now = NOW.held();
        if now.as_ref().is_some_and(|(open, _)| open.until <= now_ms()) {
            *now = None;
        }
        now.as_ref()
            .filter(|(open, _)| open.session_id == session_id)
            .map(|(_, agent)| agent.socket())
    }

    /// Opens it for this conversation, in place of any other. Blocks.
    pub fn open(
        key: &Path,
        session_id: &str,
        minutes: u32,
        passphrase: &str,
    ) -> Result<Open, String> {
        if !(1..=LONGEST).contains(&minutes) {
            return Err(format!("La durée va de 1 à {LONGEST} minutes."));
        }
        let closed = CLOSED.load(Ordering::SeqCst);
        let state = key_state(key);
        if !state.found {
            return Err(format!("La clé {} n'existe pas.", key.display()));
        }
        if !state.encrypted {
            return Err("Cette clé n'a pas de phrase de passe : elle est utilisable sans le pont. Protège-la d'abord.".into());
        }
        if passphrase.is_empty() {
            return Err("Écris la phrase de passe de la clé.".into());
        }
        let seconds = u64::from(minutes) * 60;
        let agent = Agent::start()?;
        agent.load(key, seconds, passphrase)?;
        let open = Open {
            session_id: session_id.into(),
            until: now_ms() + seconds as i64 * 1000,
        };
        let mut now = NOW.held();
        if CLOSED.load(Ordering::SeqCst) != closed {
            return Err("Le pont a été fermé pendant son ouverture.".into());
        }
        *now = Some((open.clone(), agent));
        Ok(open)
    }

    /// The agent ends, and the key with it. False when nothing was open.
    pub fn close() -> bool {
        let mut now = NOW.held();
        CLOSED.fetch_add(1, Ordering::SeqCst);
        now.take().is_some()
    }

    /// Blocks for up to a few seconds.
    pub fn key_state(key: &Path) -> KeyState {
        const LIMIT: Duration = Duration::from_secs(3);
        if !key.is_file() {
            return KeyState::default();
        }
        let ask = |program: &str, args: &[&str]| {
            let mut command = Command::new(program);
            command
                .args(args)
                .arg(key)
                .env("SSH_ASKPASS_REQUIRE", "never");
            within(command, b"", LIMIT)
        };
        let mut agent = Command::new("ssh-add");
        agent.arg("-l");
        let held = within(agent, b"", LIMIT)
            .filter(|(answered, _)| *answered)
            .map(|(_, list)| list)
            .unwrap_or_default();
        KeyState {
            found: true,
            // Its public half comes out of an empty passphrase only without one.
            encrypted: matches!(ask("ssh-keygen", &["-y", "-P", "", "-f"]), Some((false, _))),
            in_agent: ask("ssh-keygen", &["-l", "-f"])
                .and_then(|(_, line)| line.split(' ').nth(1).map(str::to_string))
                .is_some_and(|print| held.contains(&print)),
            // Whether it is there, without asking for it: macOS shows nothing.
            in_keychain: cfg!(target_os = "macos")
                && matches!(
                    ask(
                        "security",
                        &["find-generic-password", "-s", "OpenSSH", "-a"]
                    ),
                    Some((true, _))
                ),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn key(folder: &Path, passphrase: &str) -> PathBuf {
            let key = folder.join("cle");
            let made = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-a", "1", "-N", passphrase, "-f"])
                .arg(&key)
                .status()
                .unwrap();
            assert!(made.success());
            key
        }

        fn held(socket: &Path) -> String {
            let mut command = Command::new("ssh-add");
            command.arg("-l").env(SOCKET, socket);
            within(command, b"", Duration::from_secs(5)).unwrap().1
        }

        // One test: the passage is one for the whole program.
        #[test]
        fn opens_for_one_conversation_and_a_time() {
            let folder = tempfile::tempdir().unwrap();
            let key = key(folder.path(), "une phrase à moi");
            let state = key_state(&key);
            assert!(state.found && state.encrypted && !state.in_agent && !state.in_keychain);
            assert_eq!(super::super::environment("a"), None);

            assert!(open(&key, "a", 0, "une phrase à moi").is_err());
            assert!(open(&key, "a", LONGEST + 1, "une phrase à moi").is_err());
            assert!(open(&key, "a", 5, "").is_err());
            assert!(open(&key, "a", 5, "une autre").is_err());
            assert_eq!(opened(), None);

            open(&key, "a", 5, "une phrase à moi").unwrap();
            let (name, socket) = super::super::environment("a").unwrap();
            assert_eq!(name, "SSH_AUTH_SOCK");
            assert!(held(&socket).contains("ED25519"));
            assert_eq!(super::super::environment("b"), None);
            let mode = std::os::unix::fs::PermissionsExt::mode(
                &std::fs::metadata(socket.parent().unwrap())
                    .unwrap()
                    .permissions(),
            );
            assert_eq!(mode & 0o777, 0o700);

            // Opened for another one, it closes for the first.
            open(&key, "b", 5, "une phrase à moi").unwrap();
            assert_eq!(super::super::environment("a"), None);
            assert!(!socket.exists());

            let (_, socket) = super::super::environment("b").unwrap();
            NOW.held().as_mut().unwrap().0.until = now_ms() - 1;
            assert_eq!(super::super::environment("b"), None);
            assert!(!socket.exists() && held(&socket).is_empty());

            open(&key, "a", 5, "une phrase à moi").unwrap();
            let (_, socket) = super::super::environment("a").unwrap();
            assert!(close() && !close());
            assert!(!socket.parent().unwrap().exists());

            // Closed while it opens: it does not end open.
            let opening = std::thread::spawn(move || open(&key, "a", 5, "une phrase à moi"));
            while !opening.is_finished() {
                close();
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(opening.join().unwrap().is_err());
            assert_eq!(opened(), None);
        }

        #[test]
        fn a_key_without_passphrase_is_told() {
            let folder = tempfile::tempdir().unwrap();
            let state = key_state(&key(folder.path(), ""));
            assert!(state.found && !state.encrypted);
            assert_eq!(key_state(&folder.path().join("rien")), KeyState::default());
        }

        #[test]
        fn the_agent_ends_with_agion() {
            let folder = tempfile::tempdir().unwrap();
            let key = key(folder.path(), "phrase");
            let mut agent = Agent::start().unwrap();
            agent.load(&key, 1, "phrase").unwrap();
            assert!(held(&agent.socket()).contains("ED25519"));
            std::thread::sleep(Duration::from_millis(2_100));
            assert!(!held(&agent.socket()).contains("ED25519"), "expired alone");
            // As when Agion is killed: the system closes its side.
            drop(agent.keeper.stdin.take());
            let started = Instant::now();
            while agent.folder.exists() {
                assert!(started.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

#[cfg(not(unix))]
mod system {
    use std::path::{Path, PathBuf};

    use super::{KeyState, Open};

    pub fn opened() -> Option<Open> {
        None
    }

    pub fn socket(_session_id: &str) -> Option<PathBuf> {
        None
    }

    pub fn open(
        _key: &Path,
        _session_id: &str,
        _minutes: u32,
        _passphrase: &str,
    ) -> Result<Open, String> {
        Err("Le pont marche sur macOS et Linux seulement.".into())
    }

    pub fn close() -> bool {
        false
    }

    pub fn key_state(key: &Path) -> KeyState {
        KeyState {
            found: key.is_file(),
            ..KeyState::default()
        }
    }
}
