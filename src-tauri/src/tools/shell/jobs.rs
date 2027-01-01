//! Commands left running (dev servers, watchers), their output kept for later
//! reads. Every job is stopped when Agion exits.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::super::ToolContext;
use crate::panics::Held;
use crate::sandbox::Tree;

/// Output kept per job: the latest characters, enough for logs and errors.
const KEEP: usize = 20_000;
/// The tests share one table.
const MAX_RUNNING: usize = if cfg!(test) { 100 } else { 6 };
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
    let mut jobs = table().held();
    let mut ports = HashMap::new();
    for job in jobs.values_mut() {
        if running(job) {
            for port in job.ports.held().iter() {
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
            let mut out = output.held();
            let text = String::from_utf8_lossy(&buffer[..n]);
            out.push_str(&text);
            // Re-read a little before the chunk: an address may straddle two reads.
            let from = out.len().saturating_sub(text.len() + 64);
            let from = (from..out.len())
                .find(|&i| out.is_char_boundary(i))
                .unwrap_or(from);
            ports.held().extend(announced_ports(&out[from..]));
            if out.len() > KEEP * 2 {
                let cut = out.len() - KEEP;
                let cut = (cut..out.len())
                    .find(|&i| out.is_char_boundary(i))
                    .unwrap_or(cut);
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
        let (text, cut) = tail(&job.output.held(), KEEP);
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
        let mut jobs = table().held();
        prune(&mut jobs, KEEP_FINISHED);
        if jobs
            .values_mut()
            .map(running)
            .filter(|alive| *alive)
            .count()
            >= MAX_RUNNING
        {
            return Err(format!(
                "déjà {MAX_RUNNING} commandes en arrière-plan : arrête-en une avec command_status"
            ));
        }
    }
    let output = Arc::new(Mutex::new(String::new()));
    let ports = Arc::new(Mutex::new(
        announced_ports(command).collect::<HashSet<u16>>(),
    ));
    let (handle, script) = spawn(ctx, command, cwd, &output, &ports)?;
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    table().held().insert(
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
    let mut jobs = table().held();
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
        // Else Python keeps the address of its server to itself.
        .env("PYTHONUNBUFFERED", "1")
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
    let tree = Tree::of(
        child.id(),
        std::os::windows::io::AsRawHandle::as_raw_handle(&child),
    );
    #[cfg(not(windows))]
    let tree = Tree::of(child.id());
    Handle::Plain(child, tree)
}

pub fn output(id: u32) -> Result<Value, String> {
    let mut jobs = table().held();
    let job = jobs
        .get_mut(&id)
        .ok_or_else(|| format!("aucune commande avec le job_id {id}"))?;
    Ok(describe(id, job, true))
}

pub fn is_running(id: u32) -> bool {
    table().held().get_mut(&id).is_some_and(running)
}

/// What to tell the agent of the commands of a conversation that ended
/// since it last looked. Each one is told once.
pub fn take_ended(session: &str) -> Vec<String> {
    let mut jobs = table().held();
    let mut ended: Vec<(&u32, &mut Job)> = jobs
        .iter_mut()
        .filter(|(_, job)| !job.told && job.session == session)
        .filter_map(|(id, job)| (!running(job)).then_some((id, job)))
        .collect();
    ended.sort_by_key(|(id, _)| **id);
    ended
        .into_iter()
        .map(|(id, job)| {
            job.told = true;
            let (output, cut) = tail(&job.output.held(), 4_000);
            format!(
                "(Agion) La commande en arrière-plan {id} est terminée, code {}.\n{}\n\n{}{}",
                job.exit_code.unwrap_or(-1),
                super::super::truncate_chars(&job.command, 300).0,
                if cut { "Fin de sa sortie :\n" } else { "" },
                if output.trim().is_empty() {
                    "Elle n'a rien écrit."
                } else {
                    output.trim()
                },
            )
        })
        .collect()
}

/// Whether the agent waits for a command of this conversation.
pub fn awaited(session: &str) -> bool {
    table()
        .held()
        .values()
        .any(|job| job.notify && !job.told && job.session == session)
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
    let mut finished: Vec<u32> = jobs
        .iter_mut()
        .filter_map(|(id, job)| (!running(job)).then_some(*id))
        .collect();
    finished.sort_unstable();
    for id in &finished[..finished.len().saturating_sub(keep)] {
        if let Some(mut job) = jobs.remove(id) {
            // As stop does: what the shell left behind goes too.
            kill(&mut job);
        }
    }
}

pub fn stop(id: u32) -> Result<Value, String> {
    let mut jobs = table().held();
    let mut job = jobs
        .remove(&id)
        .ok_or_else(|| format!("aucune commande avec le job_id {id}"))?;
    let was_running = running(&mut job);
    // Even once the shell is gone: `server &` or `start /b` outlive it.
    kill(&mut job);
    let (last, _) = tail(&job.output.held(), 2_000);
    Ok(
        json!({ "job_id": id, "stopped": was_running, "exit_code": job.exit_code, "last_output": last }),
    )
}

pub fn list() -> Vec<Value> {
    let mut jobs = table().held();
    let mut ids: Vec<u32> = jobs.keys().copied().collect();
    ids.sort();
    ids.into_iter()
        .filter_map(|id| jobs.get_mut(&id).map(|job| describe(id, job, false)))
        .collect()
}

/// The commands of a conversation with their output, for the user: the agent
/// is still told of their end.
pub fn of_session(session: &str) -> Vec<Value> {
    let mut jobs = table().held();
    let mut own: Vec<(&u32, &mut Job)> = jobs
        .iter_mut()
        .filter(|(_, job)| job.session == session)
        .collect();
    own.sort_by_key(|(id, _)| **id);
    own.into_iter()
        .map(|(id, job)| {
            let mut value = describe(*id, job, false);
            value["output"] = json!(tail(&job.output.held(), KEEP).0);
            value
        })
        .collect()
}

/// Called when Agion exits: no background command outlives it.
pub fn stop_all() {
    let mut jobs = table().held();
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
    let mut jobs = HashMap::from([
        (1, job(Some(0))),
        (2, job(Some(1))),
        (3, job(Some(0))),
        (4, job(Some(0))),
    ]);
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
    table().held().insert(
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
