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

/// A command and everything it started. On Unix it must lead its own process
/// group, as for `kill_tree`.
pub struct Tree {
    pid: u32,
    #[cfg(windows)]
    group: Option<crate::appcontainer::Group>,
}

impl Tree {
    /// To call right after the start: what the command started before is missed.
    #[cfg(windows)]
    pub fn of(pid: u32, process: std::os::windows::io::RawHandle) -> Tree {
        Tree { pid, group: crate::appcontainer::Group::of(process).ok() }
    }

    #[cfg(not(windows))]
    pub fn of(pid: u32) -> Tree {
        Tree { pid }
    }

    pub fn kill(&self) {
        #[cfg(windows)]
        if let Some(group) = &self.group {
            return group.kill();
        }
        kill_tree(self.pid);
    }
}

/// Kills its tree when dropped before the end: at the timeout, or when the
/// user stops the run, which drops the future.
pub(crate) struct Unfinished(Option<Tree>);

impl Unfinished {
    /// To declare after the child, so that it drops first: taskkill /T needs the parent alive.
    pub(crate) fn of(child: &tokio::process::Child) -> Unfinished {
        #[cfg(windows)]
        return Unfinished(child.id().zip(child.raw_handle()).map(|(pid, process)| Tree::of(pid, process)));
        #[cfg(not(windows))]
        Unfinished(child.id().map(Tree::of))
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(tree) = &self.0 {
            tree.kill();
        }
    }
}

/// What a command wrote, and how it ended.
pub struct Captured {
    /// None: killed at the timeout, with everything it started.
    pub status: Option<std::process::ExitStatus>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Appends all a pipe gives to `buffer`: what was read stays there if the
/// caller gives up before the end.
async fn drain(pipe: Option<impl tokio::io::AsyncRead + Unpin>, buffer: &mut Vec<u8>) -> std::io::Result<()> {
    use tokio::io::AsyncReadExt;
    if let Some(mut pipe) = pipe {
        while pipe.read_buf(buffer).await? > 0 {}
    }
    Ok(())
}

/// Runs a command to the end, or until `timeout`.
pub async fn output_within(
    mut command: tokio::process::Command,
    timeout: std::time::Duration,
) -> std::io::Result<Captured> {
    use std::process::Stdio;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn()?;
    let mut unfinished = Unfinished::of(&child);
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let ended = tokio::time::timeout(timeout, async {
        tokio::try_join!(child.wait(), drain(out, &mut stdout), drain(err, &mut stderr))
    })
    .await;
    let status = match ended {
        Ok(ended) => {
            let status = ended?.0;
            unfinished.0 = None;
            Some(status)
        }
        Err(_) => None,
    };
    Ok(Captured { status, stdout, stderr })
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

/// The folder a program run from `cwd` may write in: the whole workspace when
/// it is there, since a commit or a build writes above its own folder.
pub fn writable<'a>(cwd: &'a Path, workspace: &'a Path) -> &'a Path {
    if cwd.starts_with(workspace) { workspace } else { cwd }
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
///
/// `strict` for what nobody approved: it cannot ask another program to act in
/// its place, nor leave code for git to run later.
#[cfg(target_os = "macos")]
pub fn profile(workspace: &Path, data_dir: &Path, strict: bool) -> String {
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
    // $TMPDIR, under /var/folders: mktemp, compilers and `<<EOF` write there.
    if let Ok(tmp) = crate::security::canonicalize(std::env::temp_dir()) {
        writable.push(quote(&tmp));
    }
    let allow = writable
        .iter()
        .map(|path| format!("(subpath \"{path}\")"))
        .collect::<Vec<_>>()
        .join(" ");
    let more = if strict {
        let git = quote(&workspace.join(".git"));
        format!(
            "(deny lsopen)\n(deny appleevent-send)\n(deny job-creation)\n(deny user-preference-write)\n(deny file-write* (subpath \"{git}/hooks\") (literal \"{git}/config\"))\n"
        )
    } else {
        String::new()
    };
    format!(
        "(version 1)\n(allow default)\n(deny network*)\n(deny file-write*)\n(allow file-write* {allow})\n{more}"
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
            .arg(profile(workspace, data_dir, false))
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
    strict: bool,
) -> tokio::process::Command {
    if enabled && available() {
        let mut cmd = tokio::process::Command::new("/usr/bin/sandbox-exec");
        cmd.arg("-p")
            .arg(profile(workspace, data_dir, strict))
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
    _strict: bool,
) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut cmd = tokio::process::Command::new("cmd");
        // Raw: Rust's quoting turns `"` into `\"`, which cmd.exe keeps as is.
        // /S with quotes around it all: else cmd drops the first and last of
        // the command, and `"C:\Program Files\x.exe" "a b"` is not found.
        cmd.args(["/S", "/C"]).raw_arg(format!("\"{command}\""));
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

/// The bash of Git for Windows, for the commands of the agent. Not the bash.exe
/// of System32: that one is WSL, another system with other paths.
#[cfg(windows)]
pub fn git_bash() -> Option<&'static Path> {
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let path = std::env::var_os("PATH").unwrap_or_default();
            // Git\cmd\git.exe or Git\bin\git.exe: Git is two levels up.
            let beside = std::env::split_paths(&path)
                .filter(|dir| dir.join("git.exe").is_file())
                .filter_map(|dir| dir.parent().map(Path::to_path_buf));
            let usual = [("ProgramFiles", "Git"), ("LOCALAPPDATA", "Programs/Git")]
                .into_iter()
                .filter_map(|(root, git)| Some(PathBuf::from(std::env::var_os(root)?).join(git)));
            beside.chain(usual).map(|git| git.join("bin").join("bash.exe")).find(|bash| bash.is_file())
        })
        .as_deref()
}

/// Bash gets the command through the environment: on a Windows command line,
/// its quotes and its length would not survive.
#[cfg(windows)]
pub fn bash_command(bash: &Path, command: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(bash);
    cmd.args(["-c", "agion_run=$AGION_COMMAND; unset AGION_COMMAND; eval \"$agion_run\""]).env("AGION_COMMAND", command);
    // Accents: without a locale, bash and its tools read bytes.
    if std::env::var_os("LANG").is_none() && std::env::var_os("LC_ALL").is_none() {
        cmd.env("LANG", "C.UTF-8");
    }
    cmd
}

/// Runs a program in the AppContainer, to the end or until `timeout`. Fails
/// when Windows refuses it: never falls back to an ordinary process.
#[cfg(target_os = "windows")]
pub fn run_windows(
    program: &Path,
    args: &[String],
    cwd: &Path,
    workspace: &Path,
    data_dir: &Path,
    timeout: std::time::Duration,
    envs: &[(String, String)],
) -> Result<Captured, String> {
    use std::io::Read;
    let mut child = spawn_windows(program, args, cwd, workspace, data_dir, envs)?;
    let read = |pipe: Option<std::fs::File>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.map(|mut pipe| pipe.read_to_end(&mut bytes));
            bytes
        })
    };
    let (stdout, stderr) = (read(child.stdout.take()), read(child.stderr.take()));
    let status = child.wait(timeout).map_err(|error| format!("attente du sandbox Windows : {error}"))?;
    // What the program left running would keep the pipes open.
    child.kill();
    Ok(Captured { status, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
}

/// Starts a process in the AppContainer without waiting for it. It may write in
/// the workspace, the cwd and the scratch folder, and read its own program.
#[cfg(target_os = "windows")]
pub fn spawn_windows(
    program: &Path,
    args: &[String],
    cwd: &Path,
    workspace: &Path,
    data_dir: &Path,
    envs: &[(String, String)],
) -> Result<crate::appcontainer::Child, String> {
    use crate::appcontainer::{grant, spawn, Sid, MODIFY};
    let program = if program.is_absolute() {
        program.to_path_buf()
    } else {
        std::env::var_os("PATH")
            .and_then(|paths| {
                std::env::split_paths(&paths)
                    .flat_map(|dir| [dir.join(program), dir.join(format!("{}.exe", program.to_string_lossy()))])
                    .find(|candidate| candidate.is_file())
            })
            .ok_or_else(|| format!("programme introuvable dans PATH : {}", program.display()))?
    };
    let scratch = scratch_dir(data_dir);
    std::fs::create_dir_all(&scratch).map_err(|error| format!("dossier temporaire du sandbox impossible : {error}"))?;

    // One capability per workspace: code run in one cannot open another.
    let canonical = |path: &Path| crate::security::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let (workspace, cwd) = (canonical(workspace), canonical(cwd));
    let here = Sid::capability(&format!("agion.workspace.{}", workspace.display()));
    let shared = Sid::capability("agion.shared");
    let mut writable = vec![(&workspace, &here), (&scratch, &shared)];
    if !cwd.starts_with(&workspace) {
        writable.push((&cwd, &here));
    }
    for (folder, sid) in writable {
        grant(folder, sid, MODIFY).map_err(|error| format!("sandbox Windows : accès à {} impossible ({error})", folder.display()))?;
    }
    if !program.starts_with(&scratch) {
        let_read(program_folders(&program));
    }
    // The scripts of the plugins and skills, to run without being able to change them.
    for folder in ["plugins", "skills"].map(|name| data_dir.join(name)).into_iter().filter(|folder| folder.is_dir()) {
        let_read(vec![folder]);
    }

    let mut all = vec![("TEMP".to_string(), scratch.to_string_lossy().into_owned()), ("TMP".to_string(), scratch.to_string_lossy().into_owned())];
    all.extend_from_slice(envs);
    spawn(&program, args, &cwd, &all, &[here.clone(), shared.clone()])
        .map_err(|error| format!("sandbox Windows indisponible ({error}). Désactive le sandbox ou utilise un système compatible."))
}

/// Lets sandboxed programs read these folders. Once per session: what is
/// installed there later inherits the rights.
#[cfg(windows)]
pub fn let_read(folders: Vec<PathBuf>) {
    use crate::appcontainer::{grant, Sid, READ};
    static DONE: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
    for folder in folders {
        if !done.contains(&folder) {
            // Refused in Program Files, where every AppContainer reads already.
            let _ = grant(&folder, &Sid::capability("agion.shared"), READ);
            done.push(folder);
        }
    }
}

/// What a program needs to read to start: its folder and, for a Python
/// environment, the whole environment and the Python it was made from.
#[cfg(target_os = "windows")]
fn program_folders(program: &Path) -> Vec<PathBuf> {
    let Some(folder) = program.parent() else { return Vec::new() };
    let system = std::env::var_os("SystemRoot").map(PathBuf::from);
    if system.is_some_and(|system| folder.starts_with(system)) {
        return Vec::new();
    }
    let environment = folder.parent().and_then(|root| Some((root, std::fs::read_to_string(root.join("pyvenv.cfg")).ok()?)));
    match environment {
        Some((root, settings)) => {
            let home = settings.lines().filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim() == "home");
            std::iter::once(root.to_path_buf()).chain(home.map(|(_, home)| PathBuf::from(home.trim()))).collect()
        }
        None => vec![folder.to_path_buf()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_capability_is_explicit() {
        // Windows reports true, and spawn_windows fails when it cannot be used.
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
        let output = shell_command(r#"echo "a b""#, &dir, &dir, false, false)
            .output()
            .await
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), r#""a b""#);
        // Starting with a quote too, as the path of a program does.
        let quoted = r#""%SystemRoot%\System32\cmd.exe" /C echo "c d""#;
        let output = shell_command(quoted, &dir, &dir, false, false).output().await.unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), r#""c d""#);
    }

    // The real AppContainer runs live in tests/windows_sandbox.rs.

    #[cfg(target_os = "macos")]
    #[test]
    fn profile_allows_workspace_and_denies_network() {
        let text = profile(Path::new("/tmp/agion-workspace"), Path::new("/tmp/agion-data"), false);
        assert!(text.contains("/tmp/agion-workspace"));
        assert!(text.contains("(subpath \"/tmp/agion-data/python-runs\")"));
        assert!(!text.contains("(subpath \"/tmp/agion-data\")"));
        let tmp = crate::security::canonicalize(std::env::temp_dir()).unwrap();
        assert!(text.contains(&quote(&tmp)));
        assert!(text.contains("(deny network*)"));
        assert!(text.contains("(deny file-write*)"));
        assert!(!text.contains(".git/hooks"));
    }

    /// What nobody approved: it may write in the project, and nothing it
    /// leaves there or asks of another program runs outside of the sandbox.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_strict_profile_keeps_a_command_from_reaching_out() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = crate::security::canonicalize(tmp.path()).unwrap();
        std::fs::create_dir_all(folder.join(".git/hooks")).unwrap();
        let run = |command: &'static str| {
            let folder = folder.clone();
            async move { shell_command(command, &folder, &folder, true, true).current_dir(&folder).output().await.unwrap().status.success() }
        };
        assert!(run("echo x > a.txt && cat a.txt").await);
        assert!(!run("echo x > .git/hooks/pre-commit").await);
        assert!(!run("echo x > .git/config").await);
        assert!(!run("mv .git/hooks .git/other").await);
        assert!(!run("defaults write com.agion.test x 1").await);
        assert!(!run("open -g -a Finder").await);
    }
}
