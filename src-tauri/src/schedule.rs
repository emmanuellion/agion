//! Scheduled tasks: requests the agent runs by itself, each in a new
//! conversation, at the times set in the settings.
//!
//! They start only while Agion is open. A task missed meanwhile starts once
//! when Agion is back, however many times it was owed.

use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::config::ScheduledTask;

/// How often the tasks are checked: a task starts at most this late.
const TICK: Duration = Duration::from_secs(30);
const FILE: &str = "schedule.json";
/// One writer at a time: the watch and "Lancer maintenant" both file starts.
static LOCK: Mutex<()> = Mutex::new(());

/// Where the last start of a task stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Filed by a version that did not follow the runs to their end.
    #[default]
    Unknown,
    Running,
    Done,
    /// Stopped at a request for approval nobody answered.
    Blocked,
    Failed,
}

/// How the last start of a task went.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastRun {
    pub at: i64,
    /// Conversation it started.
    pub session_id: Option<String>,
    pub state: RunState,
    /// Why it could not start, or did not finish.
    pub error: Option<String>,
}

impl LastRun {
    pub fn new(at: i64, outcome: &Result<String, String>) -> Self {
        Self {
            at,
            session_id: outcome.as_ref().ok().cloned(),
            state: if outcome.is_ok() { RunState::Running } else { RunState::Failed },
            error: outcome.as_ref().err().cloned(),
        }
    }
}

/// Last start of each task, by task id.
pub type Runs = BTreeMap<String, LastRun>;

/// An unreadable file is no history: nothing is caught up twice for it,
/// since `since` still bounds what each task is owed.
pub fn load(data_dir: &Path) -> Runs {
    std::fs::read(data_dir.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Files the last start of a task. With `known`, the tasks that no longer
/// exist are forgotten. A run already filed is left as it is: it may be over.
pub fn record(data_dir: &Path, id: &str, run: LastRun, known: Option<&[ScheduledTask]>) -> Result<(), String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut runs = load(data_dir);
    let filed = runs.get(id).is_some_and(|filed| filed.session_id.is_some() && filed.session_id == run.session_id);
    if !filed {
        runs.insert(id.to_string(), run);
    }
    if let Some(known) = known {
        runs.retain(|id, _| known.iter().any(|task| task.id == *id));
    }
    save(data_dir, &runs)
}

/// Files how the run of a conversation ended, if a task started it. Once done,
/// what the user goes on to ask there is no longer the task's.
pub fn finish(data_dir: &Path, session_id: &str, state: RunState, error: Option<String>) -> Result<(), String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut runs = load(data_dir);
    let filed = runs.values_mut().find(|run| run.session_id.as_deref() == Some(session_id));
    let Some(run) = filed.filter(|run| run.state != RunState::Done) else {
        return Ok(());
    };
    (run.state, run.error) = (state, error);
    save(data_dir, &runs)
}

fn save(data_dir: &Path, runs: &Runs) -> Result<(), String> {
    let path = data_dir.join(FILE);
    let tmp = data_dir.join(format!("{FILE}.tmp"));
    serde_json::to_vec_pretty(runs)
        .map_err(std::io::Error::other)
        .and_then(|bytes| std::fs::write(&tmp, bytes))
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("enregistrement des tâches planifiées impossible : {e}"))
}

/// "08:30" as a time of day.
pub fn parse_time(text: &str) -> Option<jiff::civil::Time> {
    let (hour, minute) = text.trim().split_once(':')?;
    jiff::civil::Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
}

/// The first moment after `after` (ms) the task is due, in `zone`.
pub fn next_due(task: &ScheduledTask, after: i64, zone: &TimeZone) -> Option<i64> {
    if task.repeat == "hours" {
        return Some(after + i64::from(task.hours.max(1)) * 3_600_000);
    }
    let time = parse_time(&task.time)?;
    let mut date = jiff::Timestamp::from_millisecond(after).ok()?.to_zoned(zone.clone()).date();
    // Eight days reach a task of one day a week, whatever the day `after` is.
    for _ in 0..8 {
        let weekday = date.weekday().to_monday_one_offset() as u8;
        if task.days.is_empty() || task.days.contains(&weekday) {
            // An hour the clocks skip that day is taken after the change.
            let at = date.to_datetime(time).to_zoned(zone.clone()).ok()?.timestamp().as_millisecond();
            if at > after {
                return Some(at);
            }
        }
        date = date.tomorrow().ok()?;
    }
    None
}

/// Whether the task is owed a start now. One start pays for every time
/// missed since `last`: nothing is run twice to catch up.
pub fn is_due(task: &ScheduledTask, last: Option<i64>, now: i64, zone: &TimeZone) -> bool {
    if !task.enabled || task.prompt.trim().is_empty() {
        return false;
    }
    let from = last.unwrap_or(i64::MIN).max(task.since);
    next_due(task, from, zone).is_some_and(|at| at <= now)
}

/// What each task is owed carries over a save of the settings, unless its
/// times changed or it was switched back on: then it counts from now, and
/// nothing is caught up. The `since` the interface sends is never trusted.
pub fn rebase(old: &[ScheduledTask], new: &mut [ScheduledTask], now: i64) {
    for task in new {
        let kept = old.iter().find(|known| known.id == task.id).filter(|known| {
            (known.enabled || !task.enabled)
                && (&known.repeat, &known.time, &known.days, known.hours)
                    == (&task.repeat, &task.time, &task.days, task.hours)
        });
        task.since = kept.map_or(now, |known| known.since);
    }
}

/// Whether Agion goes on without its window: the user asked for it, and a
/// task waits for its time. Without such a task, closing the window quits.
pub fn stays_alive(cfg: &crate::config::Config) -> bool {
    cfg.ui.keep_running
        && cfg.scheduled_tasks.iter().any(|task| task.enabled && !task.prompt.trim().is_empty())
}

/// What a check asks of the app. Behind a trait: the rules of a check are
/// tested without a window.
#[async_trait::async_trait]
trait Launcher {
    /// Whether one more conversation can start generating right now.
    async fn can_start(&self) -> bool;
    /// Whether this conversation is still generating.
    async fn is_running(&self, session_id: &str) -> bool;
    /// Starts the task. Gives the id of its conversation.
    async fn start(&self, task: &ScheduledTask) -> Result<String, String>;
    /// A start that failed has no conversation to say it in.
    fn failed(&self, task: &ScheduledTask, error: &str);
}

struct AppLauncher {
    app: tauri::AppHandle,
    state: crate::state::AppState,
}

#[async_trait::async_trait]
impl Launcher for AppLauncher {
    async fn can_start(&self) -> bool {
        crate::commands::can_start_run(&self.state).await
    }

    async fn is_running(&self, session_id: &str) -> bool {
        self.state.running.lock().await.contains(session_id)
    }

    async fn start(&self, task: &ScheduledTask) -> Result<String, String> {
        crate::commands::run_task(&self.app, &self.state, task).await
    }

    fn failed(&self, task: &ScheduledTask, error: &str) {
        let _ = self.app.emit("agion://task", json!({"name": task.name, "error": error}));
        // Nobody sees that message in a window put away.
        let seen = self.app.get_webview_window("main").is_some_and(|window| {
            window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
        });
        if !seen {
            let title = if task.name.trim().is_empty() { "Tâche planifiée" } else { task.name.trim() };
            let note = self.app.notification().builder().title(title).body(format!("N'a pas pu démarrer : {error}"));
            let _ = note.show();
        }
    }
}

/// One check: starts every task that is due at `now`. `started` holds the
/// starts of this session, should the file refuse to be written: never twice
/// for the same time.
async fn check(
    launcher: &impl Launcher,
    data_dir: &Path,
    tasks: &[ScheduledTask],
    started: &mut BTreeMap<String, i64>,
    now: i64,
    zone: &TimeZone,
) {
    let runs = load(data_dir);
    for task in tasks {
        let last = runs.get(&task.id).map(|run| run.at).max(started.get(&task.id).copied());
        if !is_due(task, last, now, zone) {
            continue;
        }
        // Still at the previous time: it starts again once that one is over.
        if let Some(session) = runs.get(&task.id).and_then(|run| run.session_id.as_deref()) {
            if launcher.is_running(session).await {
                continue;
            }
        }
        // Every place is taken, or the local model still loads: the task
        // stays owed and is tried again at the next check.
        if !launcher.can_start().await {
            break;
        }
        let outcome = launcher.start(task).await;
        started.insert(task.id.clone(), now);
        if let Err(error) = &outcome {
            launcher.failed(task, error);
        }
        let run = LastRun::new(now, &outcome);
        if let Err(error) = record(data_dir, &task.id, run, Some(tasks)) {
            eprintln!("agion: {error}");
        }
    }
}

/// Starts the tasks that are due, for as long as Agion runs.
pub async fn watch(app: tauri::AppHandle, state: crate::state::AppState) {
    let launcher = AppLauncher { app, state };
    let mut started: BTreeMap<String, i64> = BTreeMap::new();
    loop {
        // Sleeping first leaves the local model the time to start at launch.
        tokio::time::sleep(TICK).await;
        let tasks = launcher.state.config.read().await.scheduled_tasks.clone();
        if !tasks.iter().any(|task| task.enabled) {
            continue;
        }
        let data_dir = &launcher.state.paths.data_dir;
        let (now, zone) = (crate::sessions::now_ms(), TimeZone::system());
        check(&launcher, data_dir, &tasks, &mut started, now, &zone).await;
    }
}

#[cfg(test)]
mod tests;
