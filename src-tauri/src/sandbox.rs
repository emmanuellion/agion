use std::path::Path;

/// Whether an OS sandbox can be used on this platform.
pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        Path::new("/usr/bin/sandbox-exec").exists()
    }
    #[cfg(not(target_os = "macos"))]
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
