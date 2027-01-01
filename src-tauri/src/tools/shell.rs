use serde_json::{json, Value};
use std::time::{Duration, Instant};

use super::{consent, str_arg, str_or, u64_or, ToolContext};
use crate::context::cut_middle;

/// A batch reads `%` its own way: `git log --format="%H %s"` would lose its
/// format. Doubles every `%`, but for the variables that exist and what is
/// already written for a batch.
#[cfg(windows)]
fn batch_percents(command: &str) -> String {
    let lower = command.to_lowercase();
    let known = |name: &str| {
        let name = name.split(':').next().unwrap_or_default();
        !name.is_empty()
            && (std::env::var_os(name).is_some()
                || [
                    "cd",
                    "date",
                    "time",
                    "random",
                    "errorlevel",
                    "agion_workspace",
                ]
                .contains(&name.to_lowercase().as_str())
                || lower.contains("set ") && lower.contains(&format!("{}=", name.to_lowercase())))
    };
    let mut out = String::with_capacity(command.len() + 8);
    let mut rest = command;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        if let Some(after) = rest.strip_prefix('%') {
            out.push_str("%%");
            rest = after;
        } else if let Some((name, after)) = rest.split_once('%').filter(|(name, _)| known(name)) {
            out.push_str(&format!("%{name}%"));
            rest = after;
        } else {
            out.push_str("%%");
        }
    }
    out + rest
}

type Envs = Vec<(String, String)>;

/// What every command gets. Agion's Python comes last in PATH, so `python` works
/// on a computer without one, and Python writes accents the way we read them.
fn environment(ctx: &ToolContext, first: Option<std::path::PathBuf>) -> Result<Envs, String> {
    let python = ctx
        .python_enabled
        .then(|| super::python::own_folder(ctx))
        .flatten();
    #[cfg(windows)]
    if let Some(python) = &python {
        crate::sandbox::let_read(vec![python.clone()]);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        first
            .into_iter()
            .chain(std::env::split_paths(&path))
            .chain(python),
    )
    .map_err(|e| format!("PATH invalide : {e}"))?;
    let mut envs = vec![
        (
            "AGION_WORKSPACE".to_string(),
            ctx.workspace.to_string_lossy().to_string(),
        ),
        ("PATH".to_string(), path.to_string_lossy().to_string()),
        ("PYTHONIOENCODING".to_string(), "utf-8".to_string()),
        ("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string()),
    ];
    if let Some((name, socket)) = crate::passage::environment(&ctx.session) {
        envs.push((name.to_string(), socket.to_string_lossy().to_string()));
    }
    Ok(envs)
}

/// The command goes in a batch found through PATH; see the comment in `run_sandboxed`.
#[cfg(windows)]
fn sandbox_batch(
    ctx: &ToolContext,
    command: &str,
) -> Result<(String, std::path::PathBuf, Envs), String> {
    let scratch = crate::sandbox::scratch_dir(&ctx.data_dir);
    std::fs::create_dir_all(&scratch)
        .map_err(|e| format!("création du dossier de scripts impossible : {e}"))?;
    let name = format!("agion-shell-{}.cmd", uuid::Uuid::new_v4());
    let batch = scratch.join(&name);
    std::fs::write(
        &batch,
        format!(
            "@echo off\r\nchcp 65001 >nul\r\n{}\r\n",
            batch_percents(command)
        ),
    )
    .map_err(|e| format!("écriture du script impossible : {e}"))?;
    let envs = environment(ctx, Some(scratch))?;
    Ok((name, batch, envs))
}

/// Whether the commands of the agent go to bash: everywhere but on a Windows
/// without Git, or in its sandbox, where only cmd.exe starts.
pub fn speaks_bash(sandbox_enabled: bool) -> bool {
    #[cfg(windows)]
    return !(sandbox_enabled && crate::sandbox::available())
        && crate::sandbox::git_bash().is_some();
    #[cfg(not(windows))]
    {
        let _ = sandbox_enabled;
        true
    }
}

/// The process of a command out of the Windows sandbox. The hooks of the user
/// (`bash` false) keep the shell of their system.
fn process(
    ctx: &ToolContext,
    command: &str,
    cwd: &std::path::Path,
    bash: bool,
) -> tokio::process::Command {
    #[cfg(windows)]
    if let Some(program) = crate::sandbox::git_bash().filter(|_| bash) {
        return crate::sandbox::bash_command(program, command);
    }
    let writable = crate::sandbox::writable(cwd, &ctx.guard.workspace);
    // What the user did not have to approve is held tighter.
    let strict = bash && consent::judge(ctx, command, cwd).level <= consent::Level::Checks;
    crate::sandbox::shell_command(
        command,
        writable,
        &ctx.data_dir,
        ctx.sandbox_enabled,
        strict,
    )
}

/// Longest a command may hold a step.
const MAX_TIMEOUT_SECS: u64 = 300;
const INTERRUPTED: &str = "commande interrompue";
const RUN_IT_LONGER: &str = "Si elle a besoin de plus de temps, relance-la avec background: true, puis attends-la avec command_status et wait_secs.";

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.shell_enabled {
        return Err("l'exécution de commandes est désactivée dans les réglages".into());
    }
    let command = str_arg(args, "command")?;
    if command.trim().is_empty() {
        return Err("commande vide".into());
    }
    let cwd_raw = str_or(args, "cwd", ".");
    let cwd = ctx.guard.resolve(&cwd_raw)?;
    if !cwd.path.is_dir() {
        return Err("le dossier d'exécution n'existe pas".into());
    }
    // Longer than a step may last: it runs in the background instead of being
    // refused, or killed on the way.
    let long = u64_or(args, "timeout_secs", 60) > MAX_TIMEOUT_SECS;
    if long || args["background"].as_bool() == Some(true) {
        let wait = u64_or(args, "wait_secs", 3).clamp(0, 30);
        return jobs::start(
            ctx,
            &command,
            &cwd.path,
            wait,
            args["notify"].as_bool() == Some(true),
        )
        .await;
    }
    let timeout_secs = u64_or(args, "timeout_secs", 60).clamp(1, MAX_TIMEOUT_SECS);

    // A shell command can modify many files; snapshot the workspace so the
    // global undo can restore the whole operation (bounded by backup limits).
    let reads = consent::judge(ctx, &command, &cwd.path).level == consent::Level::Reads;
    let _watched = if reads {
        None
    } else {
        ctx.watch(crate::backup::SHELL)
    };

    execute(ctx, &command, &cwd.path, timeout_secs, true)
        .await
        .map_err(|error| {
            if error.starts_with(INTERRUPTED) {
                format!("{error}\n{RUN_IT_LONGER}")
            } else {
                error
            }
        })
}

/// Runs a command to its end, in the sandbox when it is on.
pub(super) async fn execute(
    ctx: &ToolContext,
    command: &str,
    cwd: &std::path::Path,
    timeout_secs: u64,
    bash: bool,
) -> Result<Value, String> {
    #[cfg(windows)]
    if ctx.sandbox_enabled && crate::sandbox::available() {
        return run_sandboxed(ctx, command, cwd, timeout_secs).await;
    }
    run_plain(ctx, command, cwd, timeout_secs, bash).await
}

/// `run` in the Windows AppContainer.
#[cfg(windows)]
async fn run_sandboxed(
    ctx: &ToolContext,
    command: &str,
    cwd: &std::path::Path,
    timeout_secs: u64,
) -> Result<Value, String> {
    let cwd_path = cwd.to_path_buf();
    let workspace = ctx.workspace.clone();
    let data_dir = ctx.data_dir.clone();
    let pretty_cwd = ctx.guard.pretty(cwd);
    // A batch launched directly, `cd` and `dir` are denied in an AppContainer
    // (cmd probes parent folders). So the command goes in a batch found through
    // PATH (no quoting, spaces in the profile are fine) and `call`ed from the
    // real cwd. Batch syntax applies: `for` needs %%i. chcp 65001
    // first, so the UTF-8 file and cmd's own output decode right.
    let (name, batch, envs) = sandbox_batch(ctx, command)?;
    let started = Instant::now();
    let output = tokio::task::spawn_blocking(move || {
        crate::sandbox::run_windows(
            std::path::Path::new("cmd.exe"),
            &["/D", "/C", "call", &name].map(String::from),
            &cwd_path,
            &workspace,
            &data_dir,
            Duration::from_secs(timeout_secs),
            &envs,
        )
    })
    .await;
    let _ = std::fs::remove_file(&batch);
    let output = output.map_err(|error| format!("tâche sandbox interrompue : {error}"))??;
    let Some(status) = output.status else {
        return Err(timed_out(
            INTERRUPTED,
            timeout_secs,
            &output.stdout,
            &output.stderr,
        ));
    };
    let (stdout, stderr, truncated) = decoded(&output.stdout, &output.stderr);
    Ok(json!({
        "command": command,
        "cwd": pretty_cwd,
        "exit_code": status.code(),
        "success": status.success(),
        "stdout": stdout,
        "stderr": stderr,
        "truncated": truncated,
        "duration_ms": started.elapsed().as_millis() as u64,
        "sandbox": "AppContainer"
    }))
}

/// `run` out of the Windows sandbox, within the timeout.
async fn run_plain(
    ctx: &ToolContext,
    command: &str,
    cwd: &std::path::Path,
    timeout_secs: u64,
    bash: bool,
) -> Result<Value, String> {
    let mut cmd = process(ctx, command, cwd, bash);
    cmd.current_dir(cwd)
        .env_remove("AGION_API_KEY")
        .envs(environment(ctx, None)?);

    #[cfg(windows)]
    {
        cmd.creation_flags(crate::server::CREATE_NO_WINDOW);
    }

    let started = Instant::now();
    let output = crate::sandbox::output_within(cmd, Duration::from_secs(timeout_secs)).await;
    let duration_ms = started.elapsed().as_millis() as u64;

    match output {
        Err(e) => Err(format!("impossible de lancer la commande : {e}")),
        Ok(out) => {
            let Some(status) = out.status else {
                return Err(timed_out(
                    INTERRUPTED,
                    timeout_secs,
                    &out.stdout,
                    &out.stderr,
                ));
            };
            let (stdout, stderr, truncated) = decoded(&out.stdout, &out.stderr);
            Ok(json!({
                "command": command,
                "cwd": ctx.guard.pretty(cwd),
                "exit_code": status.code(),
                "success": status.success(),
                "stdout": stdout,
                "stderr": stderr,
                "truncated": truncated,
                "duration_ms": duration_ms
            }))
        }
    }
}

/// stdout and stderr decoded and cut to 20 000 characters each, and whether
/// either was cut. The middle goes: failures and totals come last.
pub(super) fn decoded(stdout: &[u8], stderr: &[u8]) -> (String, String, bool) {
    const MAX: usize = 20_000;
    let stdout = crate::sandbox::decode_output(stdout);
    let stderr = crate::sandbox::decode_output(stderr);
    let cut = stdout.chars().count() > MAX || stderr.chars().count() > MAX;
    (cut_middle(&stdout, MAX), cut_middle(&stderr, MAX), cut)
}

/// Error of a command killed at its timeout, with what it had written: often
/// the only clue about what it was waiting for.
pub(super) fn timed_out(what: &str, secs: u64, stdout: &[u8], stderr: &[u8]) -> String {
    let (stdout, stderr, _) = decoded(stdout, stderr);
    let written = format!("{}\n{}", stdout.trim(), stderr.trim());
    match written.trim() {
        "" => format!("{what} après {secs}s, sans avoir rien écrit"),
        written => format!(
            "{what} après {secs}s. Sortie jusque-là :\n{}",
            cut_middle(written, 4_000)
        ),
    }
}

/// `command_status`: reads or stops a command started with background: true.
pub async fn status(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.shell_enabled {
        return Err("l'exécution de commandes est désactivée dans les réglages".into());
    }
    match args["job_id"].as_u64() {
        None => Ok(json!({ "jobs": jobs::list() })),
        Some(id) if args["action"].as_str() == Some("stop") => jobs::stop(id as u32),
        Some(id) => {
            let until = Instant::now() + Duration::from_secs(u64_or(args, "wait_secs", 0).min(300));
            while Instant::now() < until && jobs::is_running(id as u32) {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            jobs::output(id as u32)
        }
    }
}

pub mod jobs;

#[cfg(test)]
mod tests;
