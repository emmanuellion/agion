use std::path::Path;

/// Whether an OS sandbox can be used on this platform.
pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        Path::new("/usr/bin/sandbox-exec").exists()
    }
    #[cfg(target_os = "windows")]
    {
        true
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        false
    }
}

#[cfg(target_os = "macos")]
fn quote(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Seatbelt profile: read everywhere, write only in the workspace, app data and
/// temporary directories. Network is denied for sandboxed Python/shell.
#[cfg(target_os = "macos")]
pub fn profile(workspace: &Path, data_dir: &Path) -> String {
    let mut writable: Vec<String> = vec![
        quote(workspace),
        quote(data_dir),
        "/private/tmp".to_string(),
        "/tmp".to_string(),
        "/dev/null".to_string(),
        "/dev/stdout".to_string(),
        "/dev/stderr".to_string(),
    ];
    if let Some(home) = dirs::home_dir() {
        writable.push(quote(&home.join("Library/Caches")));
    }
    let allow = writable
        .iter()
        .map(|path| format!("(subpath \"{path}\")"))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "(version 1)\n(allow default)\n(deny network*)\n(deny file-write*)\n(allow file-write* {allow})\n"
    )
}

#[cfg(target_os = "macos")]
pub fn python_command(
    program: &Path,
    prefix: &[String],
    workspace: &Path,
    data_dir: &Path,
    enabled: bool,
) -> tokio::process::Command {
    if enabled && available() {
        let mut command = tokio::process::Command::new("/usr/bin/sandbox-exec");
        command
            .arg("-p")
            .arg(profile(workspace, data_dir))
            .arg("--")
            .arg(program)
            .args(prefix);
        command
    } else {
        let mut command = tokio::process::Command::new(program);
        command.args(prefix);
        command
    }
}

#[cfg(not(target_os = "macos"))]
pub fn python_command(
    program: &Path,
    prefix: &[String],
    _workspace: &Path,
    _data_dir: &Path,
    _enabled: bool,
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.args(prefix);
    command
}

#[cfg(target_os = "macos")]
pub fn shell_command(
    command: &str,
    workspace: &Path,
    data_dir: &Path,
    enabled: bool,
) -> tokio::process::Command {
    if enabled && available() {
        let mut cmd = tokio::process::Command::new("/usr/bin/sandbox-exec");
        cmd.arg("-p")
            .arg(profile(workspace, data_dir))
            .arg("--")
            .arg("/bin/sh")
            .arg("-c")
            .arg(command);
        cmd
    } else {
        let mut cmd = tokio::process::Command::new("/bin/sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

#[cfg(not(target_os = "macos"))]
pub fn shell_command(
    command: &str,
    _workspace: &Path,
    _data_dir: &Path,
    _enabled: bool,
) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut cmd = tokio::process::Command::new("cmd");
        cmd.arg("/C").arg(command);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_capability_is_explicit() {
        #[cfg(target_os = "macos")]
        assert!(available());
        #[cfg(not(target_os = "macos"))]
        assert!(!available());
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn real_windows_sandbox_runs_echo() {
        let dir = tempfile::tempdir().unwrap();
        let output = run_windows(
            Path::new("cmd.exe"),
            &["/C".to_string(), "echo sandbox-ok".to_string()],
            dir.path(),
            dir.path(),
            dir.path(),
            30,
            &[],
        )
        .expect("sandbox Windows");
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("sandbox-ok"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn profile_allows_workspace_and_denies_network() {
        let text = profile(
            Path::new("/tmp/agion-workspace"),
            Path::new("/tmp/agion-data"),
        );
        assert!(text.contains("/tmp/agion-workspace"));
        assert!(text.contains("/tmp/agion-data"));
        assert!(text.contains("(deny network*)"));
        assert!(text.contains("(deny file-write*)"));
    }
}

#[cfg(target_os = "windows")]
pub struct WindowsOutput {
    pub status: std::process::ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub backend: String,
    pub duration_ms: u64,
}

/// AppContainer / Windows Sandbox execution. The crate fails closed when no
/// backend is available; the caller receives an explicit error instead of
/// silently running unsandboxed.
#[cfg(target_os = "windows")]
pub fn run_windows(
    program: &Path,
    args: &[String],
    cwd: &Path,
    workspace: &Path,
    data_dir: &Path,
    timeout_secs: u64,
    envs: &[(String, String)],
) -> Result<WindowsOutput, String> {
    use sandboxrs_windows::{Sandbox, Stdio};
    use std::time::Duration;

    // Resolve bare command names (cmd.exe, python.exe) to absolute paths; the
    // AppContainer policy builder rejects empty parent paths.
    let program = if program.is_absolute() {
        program.to_path_buf()
    } else {
        std::env::var_os("PATH")
            .and_then(|paths| {
                std::env::split_paths(&paths)
                    .flat_map(|dir| {
                        let direct = dir.join(program);
                        let exe = dir.join(format!("{}.exe", program.to_string_lossy()));
                        [direct, exe]
                    })
                    .find(|candidate| candidate.is_file())
            })
            .ok_or_else(|| format!("programme introuvable dans PATH : {}", program.display()))?
    };
    let program_root = program
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(workspace);
    let mut builder = Sandbox::builder(workspace)
        .read_write(workspace)
        .read_write(data_dir)
        .read_write(cwd)
        .read_write(std::env::temp_dir())
        .read_only(program_root)
        .timeout(Duration::from_secs(timeout_secs.clamp(1, 300)))
        .max_memory(2 * 1024 * 1024 * 1024)
        .max_processes(32)
        .identity("agion");
    if let Some(resource_dir) = program.parent().and_then(|path| path.parent()) {
        if !resource_dir.as_os_str().is_empty() {
            builder = builder.read_only(resource_dir);
        }
    }
    let sandbox = builder.build().map_err(|error| {
        format!("sandbox Windows indisponible ({error}). Désactive le sandbox ou utilise un système compatible.")
    })?;
    let mut command = sandbox.command(&program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }
    let output = command
        .output()
        .map_err(|error| format!("exécution sandbox Windows impossible : {error}"))?;
    Ok(WindowsOutput {
        status: output.status,
        stdout: output.stdout,
        stderr: output.stderr,
        backend: output.backend.label().to_string(),
        duration_ms: output.duration.as_millis() as u64,
    })
}
