//! The connection to the server: the key of this computer, and SFTP over the
//! `ssh` of the system. Nothing of the SSH settings of the user is read: neither
//! their keys nor their agent can serve here, and this key opens nothing else.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::process::Command;

use super::sftp::Sftp;
use super::store::{Store, StoreError, Stored};
use crate::config::SyncConfig;

/// Holds the key and what is known of the server.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("sync")
}

/// A file that only the user can read, removed with this value.
struct Lent(PathBuf);

impl Drop for Lent {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(data)
}

/// Removes the copies of the key that a brutal end left. At startup only.
pub fn sweep(data_dir: &Path) {
    for entry in std::fs::read_dir(folder(data_dir))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("lent-") || name.starts_with("new-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn program(name: &str) -> Command {
    let mut command = Command::new(name);
    command.env_remove("SSH_AUTH_SOCK").kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    command
}

/// The public key of this computer, made the first time. The private one is
/// kept closed by `vault`.
pub async fn public_key(data_dir: &Path, device: &str) -> Result<String, String> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let folder = folder(data_dir);
    let (closed, public) = (folder.join("key"), folder.join("key.pub"));
    let failed =
        |error: std::io::Error| format!("la clé de cet ordinateur ne se crée pas : {error}");
    if closed.is_file() {
        return std::fs::read_to_string(&public)
            .map(|line| line.trim().to_string())
            .map_err(|error| format!("la clé de cet ordinateur ne se lit pas : {error}"));
    }
    std::fs::create_dir_all(&folder).map_err(failed)?;
    // Its name on the server: one word.
    let name: String = device
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    let name = match name.trim_matches('-') {
        "" => "ordinateur",
        name => name,
    };
    let new = folder.join(format!("new-{}", uuid::Uuid::new_v4()));
    let (new_private, new_public) = (Lent(new.clone()), Lent(new.with_extension("pub")));
    let made = program("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C"])
        .arg(format!("agion-{name}"))
        .arg("-f")
        .arg(&new)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(failed)?;
    if !made.status.success() {
        return Err("la clé de cet ordinateur ne se crée pas : ssh-keygen a échoué".into());
    }
    let secret = std::fs::read_to_string(&new_private.0).map_err(failed)?;
    let line = std::fs::read_to_string(&new_public.0).map_err(failed)?;
    std::fs::write(&public, &line).map_err(failed)?;
    private(&closed, crate::vault::close(&secret).as_bytes()).map_err(failed)?;
    Ok(line.trim().into())
}

/// What ssh takes as a name, and nothing it could read as an option.
fn named(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:".contains(c))
}

fn known(data_dir: &Path) -> PathBuf {
    folder(data_dir).join("known_hosts")
}

pub async fn connect(data_dir: &Path, cfg: &SyncConfig) -> Stored<Arc<dyn Store>> {
    if !named(&cfg.host) || !named(&cfg.user) {
        return Err(StoreError::Other(
            "L'adresse ou l'utilisateur du serveur n'est pas valable.".into(),
        ));
    }
    if !cfg.folder.starts_with('/') || cfg.folder.contains(char::is_control) {
        return Err(StoreError::Other(
            "Le répertoire du serveur commence par « / ».".into(),
        ));
    }
    public_key(data_dir, &cfg.device)
        .await
        .map_err(StoreError::Other)?;
    let folder = folder(data_dir);
    let unread = |error: std::io::Error| {
        StoreError::Other(format!("la clé de cet ordinateur ne se lit pas : {error}"))
    };
    let secret = std::fs::read_to_string(folder.join("key")).map_err(unread)?;
    let secret = crate::vault::reveal(&secret);
    if crate::vault::is_closed(&secret) {
        return Err(StoreError::Other(crate::vault::LOCKED.into()));
    }
    // Only for the time of the connection: ssh reads it at the start.
    let lent = Lent(folder.join(format!("lent-{}", uuid::Uuid::new_v4())));
    private(&lent.0, secret.as_bytes()).map_err(unread)?;

    let mut command = program("ssh");
    command.args(["-F", if cfg!(windows) { "NUL" } else { "/dev/null" }]);
    command.arg("-i").arg(&lent.0);
    for option in [
        "IdentitiesOnly=yes",
        "IdentityAgent=none",
        "BatchMode=yes",
        "PreferredAuthentications=publickey",
        // The first time, its identity is kept and shown; it must not change after.
        "StrictHostKeyChecking=accept-new",
        "GlobalKnownHostsFile=/dev/null",
        "ConnectTimeout=10",
        "ServerAliveInterval=15",
        "ServerAliveCountMax=2",
        "ClearAllForwardings=yes",
        "ForwardAgent=no",
        "PermitLocalCommand=no",
        "ControlPath=none",
        "RequestTTY=no",
        "Compression=yes",
        "LogLevel=ERROR",
    ] {
        command.args(["-o", option]);
    }
    command
        .arg("-o")
        .arg(format!(
            "UserKnownHostsFile=\"{}\"",
            known(data_dir).display()
        ))
        .args(["-p", &cfg.port.to_string(), "-l", &cfg.user, "-s", "--"])
        .args([&cfg.host, "sftp"]);
    Ok(Arc::new(Sftp::start(command, &cfg.folder).await?))
}

/// The server as `known_hosts` names it.
fn host_name(cfg: &SyncConfig) -> String {
    match cfg.port {
        22 => cfg.host.clone(),
        port => format!("[{}]:{port}", cfg.host),
    }
}

/// Drops the identity known for this server.
pub async fn forget(data_dir: &Path, cfg: &SyncConfig) {
    let _ = program("ssh-keygen")
        .args(["-R", &host_name(cfg), "-f"])
        .arg(known(data_dir))
        .output()
        .await;
}

/// The fingerprint of the server, once it was reached.
pub async fn fingerprint(data_dir: &Path, cfg: &SyncConfig) -> Option<String> {
    let name = host_name(cfg);
    let output = program("ssh-keygen")
        .args(["-l", "-F", &name, "-f"])
        .arg(known(data_dir))
        .output()
        .await
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .find(|word| word.starts_with("SHA256:"))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    #[test]
    fn copies_of_the_key_left_behind_go_and_the_key_stays() {
        let data = tempfile::tempdir().unwrap();
        let folder = super::folder(data.path());
        std::fs::create_dir(&folder).unwrap();
        for name in [
            "lent-a",
            "new-b",
            "new-b.pub",
            "key",
            "key.pub",
            "state.json",
        ] {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        super::sweep(data.path());
        let mut left: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["key", "key.pub", "state.json"]);
    }
}
