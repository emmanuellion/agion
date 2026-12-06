use std::path::{Path, PathBuf};

/// Scratch folder for run_python scripts and sandboxed Windows shell batches.
/// On Windows it is also the sandbox's TEMP and its only writable spot in data_dir.
pub fn scratch_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("python-runs")
}

/// Text of a command's output. cmd writes in the OEM code page (437, 850…)
/// when `chcp 65001` is refused, as in an AppContainer on Windows Server:
/// output that is not UTF-8 is then decoded from that code page.
pub fn decode_output(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => {
            #[cfg(windows)]
            if let Some(text) = decode_oem(bytes) {
                return text;
            }
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

#[cfg(windows)]
fn decode_oem(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
    let len = i32::try_from(bytes.len()).ok()?;
    // SAFETY: the input pointer and length come from a live slice; the first
    // call only measures, the second writes at most `size` u16 into `wide`.
    let size = unsafe {
        MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0)
    };
    if size <= 0 {
        return None;
    }
    let mut wide = vec![0u16; size as usize];
    let written = unsafe {
        MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), size)
    };
    (written > 0).then(|| String::from_utf16_lossy(&wide[..written as usize]))
}

/// Kills a process and everything it started: cmd, sh, sandbox-exec and npx
/// run the real program as a child. On Unix, `pid` must lead its own process
/// group (spawned with `process_group(0)`).
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(crate::server::CREATE_NO_WINDOW)
            .output();
    }
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .output();
    }
}

/// Runs a command to the end and returns its output, or None once `timeout`
/// is over: the command is then killed with everything it started.
pub async fn output_within(
    mut command: tokio::process::Command,
    timeout: std::time::Duration,
) -> std::io::Result<Option<std::process::Output>> {
    use std::process::Stdio;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let child = command.spawn()?;
    let pid = child.id();
    let wait = child.wait_with_output();
    tokio::pin!(wait);
    match tokio::time::timeout(timeout, &mut wait).await {
        Ok(output) => output.map(Some),
        // Before the child is dropped: taskkill /T needs the parent alive.
        Err(_) => {
            if let Some(pid) = pid {
                kill_tree(pid);
            }
            Ok(None)
        }
    }
}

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

/// Seatbelt profile: read everywhere, write only in the workspace, the scratch
/// folder and temporary directories. Network is denied for sandboxed Python/shell.
/// The rest of data_dir (config.json, python-env, sessions) stays read-only:
/// sandboxed code must not rewrite the settings; python_setup runs unsandboxed.
#[cfg(target_os = "macos")]
pub fn profile(workspace: &Path, data_dir: &Path) -> String {
    let mut writable: Vec<String> = vec![
        quote(workspace),
        quote(&scratch_dir(data_dir)),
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
        // Raw: Rust's quoting turns `"` into `\"`, which cmd.exe keeps as is.
        cmd.arg("/C").raw_arg(command);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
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
    use sandboxrs_windows::Stdio;
    let (sandbox, program, scratch) = windows_sandbox(program, cwd, workspace, data_dir, timeout_secs)?;
    let mut command = sandbox.command(&program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("TEMP", &scratch)
        .env("TMP", &scratch);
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


/// The AppContainer policy shared by foreground and background runs: the
/// workspace, the cwd and a scratch folder writable, the program's folder
/// readable. Returns the sandbox, the resolved program and the scratch folder.
#[cfg(target_os = "windows")]
fn windows_sandbox(
    program: &Path,
    cwd: &Path,
    workspace: &Path,
    data_dir: &Path,
    timeout_secs: u64,
) -> Result<(sandboxrs_windows::Sandbox, PathBuf, PathBuf), String> {
    use sandboxrs_windows::Sandbox;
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
    // Grants are ACEs set recursively on every file and left behind, so keep
    // them narrow: no %TEMP% or whole data_dir (config, sessions, backups).
    // shortcut: chaque run laisse une ACE d'un SID AppContainer neuf sur chaque
    // fichier accordé ; le crate ne réutilise jamais une identité et ne retire
    // pas ses grants, et n'expose pas le SID. À reprendre quand sandboxrs-windows
    // retirera ses ACE au Drop (ou offrira une identité stable).
    let scratch = scratch_dir(data_dir);
    std::fs::create_dir_all(&scratch)
        .map_err(|error| format!("dossier temporaire du sandbox impossible : {error}"))?;
    // AppContainers can already read %SystemRoot%; granting there is denied
    // (or, elevated, would rewrite system ACLs).
    let system_root = std::env::var_os("SystemRoot").map(PathBuf::from);
    let grantable = |path: &Path| {
        !path.as_os_str().is_empty()
            && !system_root.as_ref().is_some_and(|root| path.starts_with(root))
    };
    let mut builder = Sandbox::builder(workspace)
        .read_write(workspace)
        .read_write(&scratch)
        .timeout(Duration::from_secs(timeout_secs.clamp(1, 300)))
        .max_memory(2 * 1024 * 1024 * 1024)
        .max_processes(32)
        .identity("agion");
    // Un cwd dans l'espace de travail est déjà couvert : un second grant
    // reparcourrait son arbre et doublerait les ACE.
    let canonical = |path: &Path| crate::security::canonicalize(path).ok();
    let cwd_inside = canonical(cwd)
        .zip(canonical(workspace))
        .is_some_and(|(cwd, workspace)| cwd.starts_with(workspace));
    if !cwd_inside {
        builder = builder.read_write(cwd);
    }
    // Program folder and its parent (the bundled python/ and the resource dir);
    // a batch in scratch is already covered and must not open data_dir.
    if !program.starts_with(&scratch) {
        for dir in program.ancestors().skip(1).take(2) {
            if grantable(dir) {
                builder = builder.read_only(dir);
            }
        }
    }
    let sandbox = builder.build().map_err(|error| {
        format!("sandbox Windows indisponible ({error}). Désactive le sandbox ou utilise un système compatible.")
    })?;
    Ok((sandbox, program, scratch))
}

/// Starts a sandboxed process without waiting for it. Its job object kills
/// the whole tree when the child is dropped or Agion exits.
#[cfg(target_os = "windows")]
pub fn spawn_windows(
    program: &Path,
    args: &[String],
    cwd: &Path,
    workspace: &Path,
    data_dir: &Path,
    envs: &[(String, String)],
) -> Result<sandboxrs_windows::SandboxChild, String> {
    use sandboxrs_windows::Stdio;
    let (sandbox, program, scratch) = windows_sandbox(program, cwd, workspace, data_dir, 300)?;
    let mut command = sandbox.command(&program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("TEMP", &scratch)
        .env("TMP", &scratch);
    for (key, value) in envs {
        command.env(key, value);
    }
    command
        .spawn()
        .map_err(|error| format!("lancement sandbox Windows impossible : {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_capability_is_explicit() {
        // Windows reports true and fails closed in run_windows when no backend works.
        assert_eq!(
            available(),
            cfg!(any(target_os = "macos", target_os = "windows"))
        );
    }

    #[test]
    fn output_that_is_not_utf8_is_read_in_the_oem_code_page() {
        assert_eq!(super::decode_output("café".as_bytes()), "café");
        // « é » is 0x82 in the OEM code pages of English and French Windows.
        #[cfg(windows)]
        if matches!(unsafe { windows_sys::Win32::Globalization::GetOEMCP() }, 437 | 850) {
            assert_eq!(super::decode_output(&[b'c', b'a', b'f', 0x82]), "café");
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn cmd_keeps_the_quotes_of_the_command() {
        let dir = std::env::temp_dir();
        let output = shell_command(r#"echo "a b""#, &dir, &dir, false)
            .output()
            .await
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), r#""a b""#);
    }

    // The real AppContainer run lives in tests/windows_sandbox.rs: its probe
    // relaunches the current executable, which libtest's harness cannot answer.

    #[cfg(target_os = "macos")]
    #[test]
    fn profile_allows_workspace_and_denies_network() {
        let text = profile(
            Path::new("/tmp/agion-workspace"),
            Path::new("/tmp/agion-data"),
        );
        assert!(text.contains("/tmp/agion-workspace"));
        assert!(text.contains("(subpath \"/tmp/agion-data/python-runs\")"));
        assert!(!text.contains("(subpath \"/tmp/agion-data\")"));
        assert!(text.contains("(deny network*)"));
        assert!(text.contains("(deny file-write*)"));
    }
}
