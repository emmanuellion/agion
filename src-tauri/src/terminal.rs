//! Terminals the user opens beside a conversation, one each, in its folder.
//! They are the user's own: nothing of the agent's sandbox or approvals applies.

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard, OnceLock};

struct Terminal {
    /// Tells it from a later one of the same conversation.
    serial: u64,
    master: Box<dyn MasterPty + Send>,
    /// Keys wait here: a program that does not read them must not block the app.
    keys: mpsc::Sender<Vec<u8>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

fn terminals() -> MutexGuard<'static, HashMap<String, Terminal>> {
    static TERMINALS: OnceLock<Mutex<HashMap<String, Terminal>>> = OnceLock::new();
    TERMINALS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(2),
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The user's shell: theirs on macOS and Linux, PowerShell on Windows.
fn shell() -> CommandBuilder {
    if !cfg!(windows) {
        let mut command = CommandBuilder::new_default_prog();
        command.env("TERM", "xterm-256color");
        return command;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let recent = std::env::split_paths(&path).any(|folder| folder.join("pwsh.exe").is_file());
    let mut command = CommandBuilder::new(if recent { "pwsh.exe" } else { "powershell.exe" });
    command.arg("-NoLogo");
    command
}

/// Starts the terminal of a conversation, in place of the one it had.
/// `output` receives what it writes, then an empty block once it has ended.
pub fn open(
    id: &str,
    folder: &Path,
    cols: u16,
    rows: u16,
    output: impl Fn(Vec<u8>) + Send + 'static,
) -> Result<(), String> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    if !folder.is_dir() {
        return Err(format!(
            "Le dossier « {} » n'existe plus.",
            folder.display()
        ));
    }
    close(id);
    let failed = |error: anyhow::Error| format!("Le terminal n'a pas démarré : {error}");
    let pair = native_pty_system()
        .openpty(size(cols, rows))
        .map_err(failed)?;
    let mut reader = pair.master.try_clone_reader().map_err(failed)?;
    let mut writer = pair.master.take_writer().map_err(failed)?;
    let mut command = shell();
    command.cwd(folder);
    command.env_remove("AGION_API_KEY");
    let mut child = pair.slave.spawn_command(command).map_err(failed)?;
    // Kept open, it would hide the end of the shell from the reader.
    drop(pair.slave);

    let (keys, typed) = mpsc::channel::<Vec<u8>>();
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let terminal = Terminal {
        serial,
        master: pair.master,
        keys,
        killer: child.clone_killer(),
    };
    terminals().insert(id.to_string(), terminal);

    std::thread::spawn(move || {
        while let Ok(bytes) = typed.recv() {
            if writer
                .write_all(&bytes)
                .and_then(|()| writer.flush())
                .is_err()
            {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        let mut buffer = [0u8; 16 * 1024];
        while let Ok(count @ 1..) = reader.read(&mut buffer) {
            output(buffer[..count].to_vec());
        }
        output(Vec::new());
    });
    let id = id.to_string();
    std::thread::spawn(move || {
        let _ = child.wait();
        // Windows ends the output only once the terminal itself is dropped,
        // outside the lock: it may wait for the reader.
        let mut open = terminals();
        let ended = if open.get(&id).is_some_and(|own| own.serial == serial) {
            open.remove(&id)
        } else {
            None
        };
        drop(open);
        drop(ended);
    });
    Ok(())
}

pub fn write(id: &str, text: String) {
    if let Some(terminal) = terminals().get(id) {
        let _ = terminal.keys.send(text.into_bytes());
    }
}

pub fn resize(id: &str, cols: u16, rows: u16) {
    if let Some(terminal) = terminals().get(id) {
        let _ = terminal.master.resize(size(cols, rows));
    }
}

/// Ends the terminal of a conversation and what runs in it.
pub fn close(id: &str) {
    let closed = terminals().remove(id);
    if let Some(mut terminal) = closed {
        let _ = terminal.killer.kill();
    }
}

pub fn stop_all() {
    let all: Vec<Terminal> = terminals().drain().map(|(_, terminal)| terminal).collect();
    for mut terminal in all {
        let _ = terminal.killer.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_terminal_runs_in_the_folder_of_its_conversation_and_ends() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("repere-agion.txt"), "").unwrap();
        let (sender, output) = mpsc::channel();
        open("essai", folder.path(), 120, 30, move |bytes| {
            drop(sender.send(bytes))
        })
        .unwrap();
        // Windows asks where the cursor is before it shows anything; the interface answers.
        if cfg!(windows) {
            write("essai", "\x1b[1;1R".into());
        }
        resize("essai", 100, 20);
        write("essai", "ls\r".into());

        let (mut seen, limit) = (Vec::new(), Instant::now() + Duration::from_secs(60));
        let mut left = false;
        loop {
            let wait = limit.saturating_duration_since(Instant::now());
            let bytes = output
                .recv_timeout(wait)
                .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&seen)));
            if bytes.is_empty() {
                break;
            }
            seen.extend(bytes);
            if !left && String::from_utf8_lossy(&seen).contains("repere-agion.txt") {
                left = true;
                write("essai", "exit\r".into());
            }
        }
        assert!(left, "{}", String::from_utf8_lossy(&seen));
        // A Mac ends the output a moment before the shell itself is gone.
        while terminals().contains_key("essai") {
            assert!(Instant::now() < limit, "the ended terminal is still listed");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(open("essai", &folder.path().join("absent"), 80, 24, |_| ()).is_err());
    }
}
