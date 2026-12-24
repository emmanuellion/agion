use serde_json::{json, Value};
use std::time::{Duration, Instant};

use super::{str_arg, str_or, u64_or, ToolContext};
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
                || ["cd", "date", "time", "random", "errorlevel", "agion_workspace"].contains(&name.to_lowercase().as_str())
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
    let python = ctx.python_enabled.then(|| super::python::own_folder(ctx)).flatten();
    #[cfg(windows)]
    if let Some(python) = &python {
        crate::sandbox::let_read(vec![python.clone()]);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(first.into_iter().chain(std::env::split_paths(&path)).chain(python))
        .map_err(|e| format!("PATH invalide : {e}"))?;
    Ok(vec![
        ("AGION_WORKSPACE".to_string(), ctx.workspace.to_string_lossy().to_string()),
        ("PATH".to_string(), path.to_string_lossy().to_string()),
        ("PYTHONIOENCODING".to_string(), "utf-8".to_string()),
        ("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string()),
    ])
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
    std::fs::write(&batch, format!("@echo off\r\nchcp 65001 >nul\r\n{}\r\n", batch_percents(command)))
        .map_err(|e| format!("écriture du script impossible : {e}"))?;
    let envs = environment(ctx, Some(scratch))?;
    Ok((name, batch, envs))
}

/// Whether the commands of the agent go to bash: everywhere but on a Windows
/// without Git, or in its sandbox, where only cmd.exe starts.
pub fn speaks_bash(sandbox_enabled: bool) -> bool {
    #[cfg(windows)]
    return !(sandbox_enabled && crate::sandbox::available()) && crate::sandbox::git_bash().is_some();
    #[cfg(not(windows))]
    {
        let _ = sandbox_enabled;
        true
    }
}

/// The process of a command out of the Windows sandbox. The hooks of the user
/// (`bash` false) keep the shell of their system.
fn process(ctx: &ToolContext, command: &str, cwd: &std::path::Path, bash: bool) -> tokio::process::Command {
    #[cfg(windows)]
    if let Some(program) = crate::sandbox::git_bash().filter(|_| bash) {
        return crate::sandbox::bash_command(program, command);
    }
    let _ = bash;
    let writable = crate::sandbox::writable(cwd, &ctx.guard.workspace);
    crate::sandbox::shell_command(command, writable, &ctx.data_dir, ctx.sandbox_enabled)
}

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
    if args["background"].as_bool() == Some(true) {
        let wait = u64_or(args, "wait_secs", 3).clamp(0, 30);
        return jobs::start(ctx, &command, &cwd.path, wait, args["notify"].as_bool() == Some(true)).await;
    }
    let timeout_secs = u64_or(args, "timeout_secs", 60).clamp(1, 300);

    // A shell command can modify many files; snapshot the workspace so the
    // global undo can restore the whole operation (bounded by backup limits).
    if !ctx.data_dir.starts_with(&ctx.workspace) {
        ctx.backup(&[&ctx.workspace], crate::backup::SHELL);
    }

    execute(ctx, &command, &cwd.path, timeout_secs, true).await
}

/// Runs a command to its end, in the sandbox when it is on.
pub(super) async fn execute(ctx: &ToolContext, command: &str, cwd: &std::path::Path, timeout_secs: u64, bash: bool) -> Result<Value, String> {
    #[cfg(windows)]
    if ctx.sandbox_enabled && crate::sandbox::available() {
        return run_sandboxed(ctx, command, cwd, timeout_secs).await;
    }
    run_plain(ctx, command, cwd, timeout_secs, bash).await
}

/// `run` in the Windows AppContainer.
#[cfg(windows)]
async fn run_sandboxed(ctx: &ToolContext, command: &str, cwd: &std::path::Path, timeout_secs: u64) -> Result<Value, String> {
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
        return Err(timed_out("commande interrompue", timeout_secs, &output.stdout, &output.stderr));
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
async fn run_plain(ctx: &ToolContext, command: &str, cwd: &std::path::Path, timeout_secs: u64, bash: bool) -> Result<Value, String> {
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
                return Err(timed_out("commande interrompue", timeout_secs, &out.stdout, &out.stderr));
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
        written => format!("{what} après {secs}s. Sortie jusque-là :\n{}", cut_middle(written, 4_000)),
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

/// Commands left running (dev servers, watchers), their output kept for later
/// reads. Every job is stopped when Agion exits.
pub mod jobs {
    use serde_json::{json, Value};
    use std::collections::{HashMap, HashSet};
    use std::io::Read;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use super::super::ToolContext;
    use crate::sandbox::Tree;

    /// Output kept per job: the latest characters, enough for logs and errors.
    const KEEP: usize = 20_000;
    const MAX_RUNNING: usize = 6;
    /// Finished jobs kept for command_status; older ones are dropped.
    const KEEP_FINISHED: usize = 20;

    enum Handle {
        Plain(std::process::Child, Tree),
        #[cfg(windows)]
        Sandboxed(crate::appcontainer::Child),
    }

    struct Job {
        command: String,
        started: Instant,
        output: Arc<Mutex<String>>,
        /// Ports announced by the command line or the output.
        ports: Arc<Mutex<HashSet<u16>>>,
        handle: Handle,
        /// Runs in the OS sandbox (AppContainer, Seatbelt), which cannot serve the network.
        sandboxed: bool,
        exit_code: Option<i32>,
        /// Batch file to delete once the job is over.
        script: Option<std::path::PathBuf>,
        /// Conversation it was started for.
        session: String,
        /// The agent asked to be woken when it ends.
        notify: bool,
        /// The agent has read its end.
        told: bool,
    }

    fn table() -> &'static Mutex<HashMap<u32, Job>> {
        static JOBS: OnceLock<Mutex<HashMap<u32, Job>>> = OnceLock::new();
        JOBS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Ports a text announces: « http://localhost:5173 », « --port 3000 »,
    /// « http.server 8080 ». Not a bare « port 5173 »: Vite prints it for a
    /// port in use, logs for a database.
    pub(super) fn announced_ports(text: &str) -> impl Iterator<Item = u16> + '_ {
        static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
        PATTERN
            .get_or_init(|| {
                regex::Regex::new(
                    r"(?i)(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):(\d{2,5})|--port[=\s]+(\d{2,5})|http\.server\s+(\d{2,5})",
                )
                .unwrap()
            })
            .captures_iter(text)
            .filter_map(|caps| caps.iter().skip(1).flatten().next()?.as_str().parse().ok())
    }

    /// Ports of the running background commands, each with whether its
    /// command runs in the Windows sandbox. Only these local addresses are
    /// open to fetch_url and browse.
    // shortcut: ports are read from the text, not from the socket table; switch
    // to GetExtendedTcpTable if a server never prints its address.
    pub fn local_ports() -> HashMap<u16, bool> {
        let mut jobs = table().lock().unwrap();
        let mut ports = HashMap::new();
        for job in jobs.values_mut() {
            if running(job) {
                for port in job.ports.lock().unwrap().iter() {
                    ports.insert(*port, job.sandboxed);
                }
            }
        }
        ports
    }

    fn pump(
        mut reader: impl Read + Send + 'static,
        output: Arc<Mutex<String>>,
        ports: Arc<Mutex<HashSet<u16>>>,
    ) {
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                let mut out = output.lock().unwrap();
                let text = String::from_utf8_lossy(&buffer[..n]);
                out.push_str(&text);
                // Re-read a little before the chunk: an address may straddle two reads.
                let from = out.len().saturating_sub(text.len() + 64);
                let from = (from..out.len()).find(|&i| out.is_char_boundary(i)).unwrap_or(from);
                ports.lock().unwrap().extend(announced_ports(&out[from..]));
                if out.len() > KEEP * 2 {
                    let cut = out.len() - KEEP;
                    let cut = (cut..out.len()).find(|&i| out.is_char_boundary(i)).unwrap_or(cut);
                    out.drain(..cut);
                }
            }
        });
    }

    /// Records the exit code of a finished job; true while it runs.
    fn running(job: &mut Job) -> bool {
        if job.exit_code.is_some() {
            return false;
        }
        let status = match &mut job.handle {
            Handle::Plain(child, _) => child.try_wait().ok().flatten(),
            #[cfg(windows)]
            Handle::Sandboxed(child) => child.wait(Duration::ZERO).ok().flatten(),
        };
        match status {
            Some(status) => {
                job.exit_code = Some(status.code().unwrap_or(-1));
                if let Some(script) = job.script.take() {
                    let _ = std::fs::remove_file(script);
                }
                false
            }
            None => true,
        }
    }

    /// The end of the output: that is where errors and server addresses are.
    fn tail(text: &str, max: usize) -> (String, bool) {
        let count = text.chars().count();
        if count <= max {
            return (text.to_string(), false);
        }
        (text.chars().skip(count - max).collect(), true)
    }

    fn describe(id: u32, job: &mut Job, with_output: bool) -> Value {
        let is_running = running(job);
        let mut value = json!({
            "job_id": id,
            "command": job.command,
            "running": is_running,
            "exit_code": job.exit_code,
            "seconds": job.started.elapsed().as_secs(),
        });
        if with_output {
            job.told |= !is_running;
            let (text, cut) = tail(&job.output.lock().unwrap(), KEEP);
            value["output"] = json!(text);
            value["truncated"] = json!(cut);
        }
        value
    }

    pub async fn start(
        ctx: &ToolContext,
        command: &str,
        cwd: &std::path::Path,
        wait_secs: u64,
        notify: bool,
    ) -> Result<Value, String> {
        {
            let mut jobs = table().lock().unwrap();
            prune(&mut jobs, KEEP_FINISHED);
            if jobs.values_mut().map(running).filter(|alive| *alive).count() >= MAX_RUNNING {
                return Err(format!(
                    "déjà {MAX_RUNNING} commandes en arrière-plan : arrête-en une avec command_status"
                ));
            }
        }
        let output = Arc::new(Mutex::new(String::new()));
        let ports = Arc::new(Mutex::new(announced_ports(command).collect::<HashSet<u16>>()));
        let (handle, script) = spawn(ctx, command, cwd, &output, &ports)?;
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        table().lock().unwrap().insert(
            id,
            Job {
                command: command.to_string(),
                started: Instant::now(),
                output,
                ports,
                handle,
                sandboxed: ctx.sandbox_enabled && crate::sandbox::available(),
                exit_code: None,
                script,
                session: ctx.session.clone(),
                notify,
                told: false,
            },
        );
        // Long enough for a server to print its address or fail at start-up.
        tokio::time::sleep(Duration::from_secs(wait_secs)).await;
        let mut jobs = table().lock().unwrap();
        let job = jobs.get_mut(&id).ok_or("commande introuvable")?;
        let mut value = describe(id, job, true);
        value["note"] = json!(match (value["running"] == true, notify) {
            (false, _) => "La commande est déjà terminée.",
            (true, true) => "La commande continue en arrière-plan. Tu recevras sa sortie dès qu'elle se termine : fais autre chose, ou termine ta réponse. N'attends pas avec sleep.",
            (true, false) => "La commande continue en arrière-plan. Lis sa sortie, attends-la (wait_secs) ou arrête-la avec command_status et ce job_id.",
        });
        Ok(value)
    }

    fn spawn(
        ctx: &ToolContext,
        command: &str,
        cwd: &std::path::Path,
        output: &Arc<Mutex<String>>,
        ports: &Arc<Mutex<HashSet<u16>>>,
    ) -> Result<(Handle, Option<std::path::PathBuf>), String> {
        #[cfg(windows)]
        if ctx.sandbox_enabled && crate::sandbox::available() {
            let (name, batch, envs) = super::sandbox_batch(ctx, command)?;
            let mut child = crate::sandbox::spawn_windows(
                std::path::Path::new("cmd.exe"),
                &["/D", "/C", "call", &name].map(String::from),
                cwd,
                &ctx.workspace,
                &ctx.data_dir,
                &envs,
            )
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&batch);
            })?;
            if let Some(out) = child.stdout.take() {
                pump(out, output.clone(), ports.clone());
            }
            if let Some(err) = child.stderr.take() {
                pump(err, output.clone(), ports.clone());
            }
            return Ok((Handle::Sandboxed(child), Some(batch)));
        }
        let mut cmd = super::process(ctx, command, cwd, true);
        let std_cmd = cmd.as_std_mut();
        std_cmd
            .current_dir(cwd)
            .env_remove("AGION_API_KEY")
            .envs(super::environment(ctx, None)?)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            std_cmd.creation_flags(crate::server::CREATE_NO_WINDOW);
        }
        // Own process group, so stop can kill what sh started.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(std_cmd, 0);
        let mut child = std_cmd
            .spawn()
            .map_err(|e| format!("impossible de lancer la commande : {e}"))?;
        if let Some(out) = child.stdout.take() {
            pump(out, output.clone(), ports.clone());
        }
        if let Some(err) = child.stderr.take() {
            pump(err, output.clone(), ports.clone());
        }
        Ok((plain(child), None))
    }

    fn plain(child: std::process::Child) -> Handle {
        #[cfg(windows)]
        let tree = Tree::of(child.id(), std::os::windows::io::AsRawHandle::as_raw_handle(&child));
        #[cfg(not(windows))]
        let tree = Tree::of(child.id());
        Handle::Plain(child, tree)
    }

    pub fn output(id: u32) -> Result<Value, String> {
        let mut jobs = table().lock().unwrap();
        let job = jobs.get_mut(&id).ok_or_else(|| format!("aucune commande avec le job_id {id}"))?;
        Ok(describe(id, job, true))
    }

    pub fn is_running(id: u32) -> bool {
        table().lock().unwrap().get_mut(&id).is_some_and(running)
    }

    /// What to tell the agent of the commands of a conversation that ended
    /// since it last looked. Each one is told once.
    pub fn take_ended(session: &str) -> Vec<String> {
        let mut jobs = table().lock().unwrap();
        let mut ended: Vec<(&u32, &mut Job)> =
            jobs.iter_mut().filter(|(_, job)| !job.told && job.session == session).filter_map(|(id, job)| (!running(job)).then_some((id, job))).collect();
        ended.sort_by_key(|(id, _)| **id);
        ended
            .into_iter()
            .map(|(id, job)| {
                job.told = true;
                let (output, cut) = tail(&job.output.lock().unwrap(), 4_000);
                format!(
                    "(Agion) La commande en arrière-plan {id} est terminée, code {}.\n{}\n\n{}{}",
                    job.exit_code.unwrap_or(-1),
                    super::super::truncate_chars(&job.command, 300).0,
                    if cut { "Fin de sa sortie :\n" } else { "" },
                    if output.trim().is_empty() { "Elle n'a rien écrit." } else { output.trim() },
                )
            })
            .collect()
    }

    /// Whether the agent waits for a command of this conversation.
    pub fn awaited(session: &str) -> bool {
        table().lock().unwrap().values().any(|job| job.notify && !job.told && job.session == session)
    }

    fn kill(job: &mut Job) {
        match &mut job.handle {
            Handle::Plain(child, tree) => {
                // cmd /C starts the real program as a child: stop the tree.
                // Safe after the shell exited: on Windows the job still holds
                // what it left; on Unix the group id stays reserved while a
                // member lives.
                tree.kill();
                let _ = child.kill();
                let _ = child.wait();
            }
            #[cfg(windows)]
            Handle::Sandboxed(child) => child.kill(),
        }
        if let Some(script) = job.script.take() {
            let _ = std::fs::remove_file(script);
        }
    }

    /// Drops the finished jobs beyond the `keep` most recent ones.
    fn prune(jobs: &mut HashMap<u32, Job>, keep: usize) {
        let mut finished: Vec<u32> = jobs.iter_mut().filter_map(|(id, job)| (!running(job)).then_some(*id)).collect();
        finished.sort_unstable();
        for id in &finished[..finished.len().saturating_sub(keep)] {
            if let Some(mut job) = jobs.remove(id) {
                // As stop does: what the shell left behind goes too.
                kill(&mut job);
            }
        }
    }

    pub fn stop(id: u32) -> Result<Value, String> {
        let mut jobs = table().lock().unwrap();
        let mut job = jobs.remove(&id).ok_or_else(|| format!("aucune commande avec le job_id {id}"))?;
        let was_running = running(&mut job);
        // Even once the shell is gone: `server &` or `start /b` outlive it.
        kill(&mut job);
        let (last, _) = tail(&job.output.lock().unwrap(), 2_000);
        Ok(json!({ "job_id": id, "stopped": was_running, "exit_code": job.exit_code, "last_output": last }))
    }

    pub fn list() -> Vec<Value> {
        let mut jobs = table().lock().unwrap();
        let mut ids: Vec<u32> = jobs.keys().copied().collect();
        ids.sort();
        ids.into_iter()
            .filter_map(|id| jobs.get_mut(&id).map(|job| describe(id, job, false)))
            .collect()
    }

    /// Called when Agion exits: no background command outlives it.
    pub fn stop_all() {
        let mut jobs = table().lock().unwrap();
        for (_, mut job) in jobs.drain() {
            kill(&mut job);
        }
    }

    #[test]
    fn prune_keeps_the_recent_finished_jobs() {
        let job = |exit_code| {
            let mut command = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" });
            if cfg!(windows) {
                command.args(["/C", "exit"]);
            }
            Job {
                command: String::new(),
                started: Instant::now(),
                output: Default::default(),
                ports: Default::default(),
                handle: plain(command.spawn().unwrap()),
                sandboxed: false,
                exit_code,
                script: None,
                session: String::new(),
                notify: false,
                told: false,
            }
        };
        // A set exit code marks a finished job.
        let mut jobs = HashMap::from([(1, job(Some(0))), (2, job(Some(1))), (3, job(Some(0))), (4, job(Some(0)))]);
        prune(&mut jobs, 2);
        let mut left: Vec<u32> = jobs.keys().copied().collect();
        left.sort_unstable();
        assert_eq!(left, [3, 4]);
    }

    #[test]
    fn ports_of_sandboxed_jobs_are_flagged_on_every_os() {
        let mut wait = std::process::Command::new(if cfg!(windows) { "ping" } else { "sleep" });
        if cfg!(windows) {
            wait.args(["-n", "30", "127.0.0.1"]);
        } else {
            wait.arg("30");
        }
        let child = wait.stdout(std::process::Stdio::null()).spawn().unwrap();
        let port = 47_913;
        table().lock().unwrap().insert(
            u32::MAX,
            Job {
                command: String::new(),
                started: Instant::now(),
                output: Default::default(),
                ports: Arc::new(Mutex::new(HashSet::from([port]))),
                handle: plain(child),
                sandboxed: true,
                exit_code: None,
                script: None,
                session: String::new(),
                notify: false,
                told: false,
            },
        );
        let flagged = local_ports().get(&port).copied();
        stop(u32::MAX).unwrap();
        assert_eq!(flagged, Some(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> (std::path::PathBuf, ToolContext) {
        let dir = std::env::temp_dir().join(format!("agion-shell-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = ToolContext { shell_enabled: true, ..crate::tools::test_context(&dir) };
        (dir, c)
    }

    #[cfg(windows)]
    #[test]
    fn a_batch_keeps_the_percents_of_a_command_line() {
        let path = std::env::var_os("PATH").map(|_| "%PATH% %path:~0,3%").unwrap();
        for (written, expected) in [
            ("git log --format=\"%H %s\"", "git log --format=\"%%H %%s\""),
            (path, path),
            ("for %i in (*) do echo %i", "for %%i in (*) do echo %%i"),
            ("for %%i in (*) do echo %%i", "for %%i in (*) do echo %%i"),
            ("set NOM=a\necho %NOM% 100%", "set NOM=a\necho %NOM% 100%%"),
        ] {
            assert_eq!(batch_percents(written), expected);
        }
    }

    #[tokio::test]
    async fn background_command_keeps_running_until_stopped() {
        let (_dir, c) = ctx();
        let long = if !speaks_bash(false) { r"%SystemRoot%\System32\PING.EXE -n 30 127.0.0.1" } else { "echo debut; sleep 30" };
        let started = run(&c, &json!({"command": long, "background": true, "wait_secs": 1}))
            .await
            .unwrap();
        assert_eq!(started["running"], true, "{started}");
        let id = started["job_id"].as_u64().unwrap();
        let listed = status(&c, &json!({})).await.unwrap();
        assert!(listed["jobs"].as_array().unwrap().iter().any(|j| j["job_id"] == id));
        let stopped = status(&c, &json!({"job_id": id, "action": "stop"})).await.unwrap();
        assert_eq!(stopped["stopped"], true);
        assert!(status(&c, &json!({"job_id": id})).await.is_err());
    }

    #[tokio::test]
    async fn fetch_reaches_only_the_ports_of_background_commands() {
        let (_dir, c) = ctx();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = [0u8; 1024];
                let _ = socket.read(&mut buffer).await;
                let body = "<html><title>dev</title><body>Bonjour du serveur</body></html>";
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        let url = format!("http://localhost:{port}/");
        let refused = crate::tools::web::fetch(&c, &json!({"url": url})).await.unwrap_err();
        assert!(refused.contains("adresse locale refusée"), "{refused}");

        // The output announces the address, as a dev server does; the command
        // text does not (^ and %s), so the port can only come from the output.
        let command = if !speaks_bash(false) {
            format!(r"echo Serveur pret sur http://127.0.0.1:^{port} && %SystemRoot%\System32\PING.EXE -n 30 127.0.0.1 >NUL")
        } else {
            format!("printf 'Serveur pret sur http://127.0.0.1:%s\\n' {port} && sleep 30")
        };
        assert_eq!(jobs::announced_ports(&command).next(), None, "{command}");
        let started = run(&c, &json!({"command": command, "background": true, "wait_secs": 1}))
            .await
            .unwrap();
        let id = started["job_id"].as_u64().unwrap();
        let page = crate::tools::web::fetch(&c, &json!({"url": url})).await;
        let other = crate::tools::web::fetch(&c, &json!({"url": "http://127.0.0.1:1/"})).await;
        status(&c, &json!({"job_id": id, "action": "stop"})).await.unwrap();
        let page = page.unwrap();
        assert!(page["content"].as_str().unwrap().contains("Bonjour du serveur"), "{page}");
        assert!(other.unwrap_err().contains("adresse locale refusée"));
        // Once stopped, the port is closed again.
        assert!(crate::tools::web::fetch(&c, &json!({"url": url})).await.is_err());
    }

    /// Writes the marker after 3 seconds, from a process below the shell.
    fn late_marker() -> &'static str {
        if speaks_bash(false) {
            "(sleep 3; touch marker) & wait"
        } else {
            r#"cmd /C "%SystemRoot%\System32\PING.EXE -n 4 127.0.0.1 >NUL & echo x > marker""#
        }
    }

    #[tokio::test]
    async fn stop_kills_what_outlives_the_shell() {
        let (dir, c) = ctx();
        let command = if !speaks_bash(false) { format!("start /b {}", late_marker()) } else { "(sleep 3; touch marker) &".into() };
        let started = run(&c, &json!({"command": command, "background": true, "wait_secs": 1}))
            .await
            .unwrap();
        assert_eq!(started["running"], false, "{started}");
        let id = started["job_id"].as_u64().unwrap();
        status(&c, &json!({"job_id": id, "action": "stop"})).await.unwrap();
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!dir.join("marker").exists(), "un processus a survécu à stop");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ports_are_read_from_server_banners() {
        let found = |text: &str| {
            let mut ports: Vec<u16> = jobs::announced_ports(text).collect();
            ports.dedup();
            ports
        };
        assert_eq!(found("  ➜  Local:   http://localhost:5173/"), vec![5173]);
        assert_eq!(found("Serving HTTP on :: port 8000 (http://[::]:8000/)"), vec![8000]);
        assert_eq!(found("python -m http.server 8080"), vec![8080]);
        assert_eq!(found("npm run dev -- --port 3001"), vec![3001]);
        assert!(found("Transport layer ready").is_empty());
        assert!(found("Port 5173 is in use, trying another one...").is_empty());
        assert!(found("connecting to db port 5432").is_empty());
    }

    #[tokio::test]
    async fn background_command_reports_its_exit() {
        let (_dir, c) = ctx();
        let started = run(&c, &json!({"command": "echo fini", "background": true, "wait_secs": 2}))
            .await
            .unwrap();
        assert_eq!(started["running"], false);
        assert_eq!(started["exit_code"], 0);
        assert!(started["output"].as_str().unwrap().contains("fini"));
    }

    /// Quotes, `;`, pipes and accents reach bash as written, on Windows too.
    #[tokio::test]
    async fn bash_gets_the_command_as_written() {
        if !speaks_bash(false) {
            return;
        }
        let (dir, c) = ctx();
        let command = "for i in 1 2; do echo \"é $i\"; done | tail -1; printf '%s\\n' 'a \"b\" c'\nfalse";
        let out = run(&c, &json!({"command": command})).await.unwrap();
        assert_eq!(out["stdout"].as_str().unwrap().replace('\r', ""), "é 2\na \"b\" c\n", "{out}");
        assert_eq!(out["exit_code"], 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn the_end_of_a_background_command_is_told_once() {
        let (dir, mut c) = ctx();
        c.session = uuid::Uuid::new_v4().to_string();
        let started = run(&c, &json!({"command": "echo fini", "background": true, "notify": true, "wait_secs": 0})).await.unwrap();
        // Read while it ran, its end is still to tell; read after, it is known.
        let known = started["running"] == false;
        let until = Instant::now() + Duration::from_secs(10);
        while jobs::is_running(started["job_id"].as_u64().unwrap() as u32) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(jobs::awaited(&c.session), !known);
        assert!(jobs::take_ended("une autre").is_empty());
        let told = jobs::take_ended(&c.session);
        assert_eq!(told.len(), usize::from(!known), "{told:?}");
        assert!(told.iter().all(|text| text.contains("terminée, code 0")), "{told:?}");
        assert!(jobs::take_ended(&c.session).is_empty() && !jobs::awaited(&c.session));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn runs_echo() {
        let (dir, c) = ctx();
        let out = run(&c, &json!({"command": "echo bonjour"})).await.unwrap();
        assert_eq!(out["stdout"].as_str().unwrap().trim(), "bonjour");
        assert_eq!(out["exit_code"], 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn runs_in_the_workspace() {
        let (dir, c) = ctx();
        let pwd = match cfg!(windows) {
            true if speaks_bash(false) => "cmd //C cd",
            true => "cd",
            false => "pwd -P",
        };
        let out = run(&c, &json!({"command": pwd})).await.unwrap();
        let expected = crate::security::canonicalize(&dir).unwrap();
        assert_eq!(out["stdout"].as_str().unwrap().trim(), expected.to_string_lossy());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn timeout_kills_what_the_command_started() {
        let (dir, c) = ctx();
        let error = run(&c, &json!({"command": late_marker(), "timeout_secs": 1}))
            .await
            .unwrap_err();
        assert!(error.contains("interrompue"), "{error}");
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(!dir.join("marker").exists(), "un processus a survécu au délai");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn stopping_the_run_kills_what_the_command_started() {
        let (dir, c) = ctx();
        // The run is dropped, as the Stop button does.
        let args = json!({"command": late_marker()});
        assert!(tokio::time::timeout(Duration::from_secs(1), run(&c, &args)).await.is_err());
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!dir.join("marker").exists(), "un processus a survécu à l'arrêt");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Git Bash takes the Windows programs it runs out of the group that ends them, when it may.
    #[cfg(windows)]
    #[tokio::test]
    async fn stopping_the_run_kills_what_git_bash_started() {
        if !std::path::Path::new(r"C:\Program Files\Git\bin\bash.exe").exists() {
            return;
        }
        let (dir, c) = ctx();
        let script = "echo x > started\ncmd //C '%SystemRoot%\\System32\\PING.EXE -n 5 127.0.0.1 >NUL & echo x > marker'\n";
        std::fs::write(dir.join("late.sh"), script).unwrap();
        let args = json!({"command": "bash late.sh"});
        let ended = tokio::time::timeout(Duration::from_secs(3), run(&c, &args)).await;
        assert!(ended.is_err(), "{ended:?}");
        assert!(dir.join("started").exists(), "bash n'a pas eu le temps de démarrer");
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!dir.join("marker").exists(), "un processus de bash a survécu à l'arrêt");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_timeout_keeps_what_the_command_wrote() {
        let (dir, c) = ctx();
        let command = if !speaks_bash(false) {
            r"echo avance& %SystemRoot%\System32\PING.EXE -n 6 127.0.0.1 >NUL"
        } else {
            "echo avance; sleep 5"
        };
        let error = run(&c, &json!({"command": command, "timeout_secs": 1})).await.unwrap_err();
        assert!(error.contains("interrompue après 1s") && error.contains("avance"), "{error}");
        assert!(timed_out("commande interrompue", 1, b"", b"\n").contains("sans avoir rien écrit"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_long_output_keeps_its_last_lines() {
        let long = format!("{}ERREUR FINALE", "ligne\n".repeat(10_000));
        let (stdout, _, cut) = decoded(long.as_bytes(), b"");
        assert!(cut && stdout.starts_with("ligne") && stdout.ends_with("ERREUR FINALE"));
    }

    #[tokio::test]
    async fn captures_failure() {
        let (dir, c) = ctx();
        let out = run(&c, &json!({"command": "exit 3"})).await.unwrap();
        assert_eq!(out["exit_code"], 3);
        assert_eq!(out["success"], false);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn refuses_what_cannot_run_and_cuts_long_output() {
        let (dir, mut c) = ctx();
        assert_eq!(run(&c, &json!({"command": "  "})).await.unwrap_err(), "commande vide");
        let error = run(&c, &json!({"command": "echo x", "cwd": "absent"})).await.unwrap_err();
        assert_eq!(error, "le dossier d'exécution n'existe pas");
        let long = if !speaks_bash(false) { "for /L %i in (1,1,3000) do @echo 0123456789" } else { "seq 1 6000" };
        let out = run(&c, &json!({"command": long})).await.unwrap();
        assert_eq!((out["truncated"].as_bool(), out["success"].as_bool()), (Some(true), Some(true)));
        assert!(out["stdout"].as_str().unwrap().chars().count() < 20_100);
        assert_eq!(out["command"], long);
        assert_eq!(out["cwd"], c.guard.pretty(&c.guard.resolve(".").unwrap().path));
        assert!(out["duration_ms"].is_u64() && out.get("sandbox").is_none(), "{out}");
        let short = run(&c, &json!({"command": "echo x"})).await.unwrap();
        assert_eq!(short["truncated"], false);
        c.shell_enabled = false;
        let error = run(&c, &json!({"command": "echo x"})).await.unwrap_err();
        assert_eq!(error, "l'exécution de commandes est désactivée dans les réglages");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
