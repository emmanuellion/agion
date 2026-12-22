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
mod tests {
    use super::*;

    fn at(text: &str, zone: &TimeZone) -> i64 {
        let local: jiff::civil::DateTime = text.parse().unwrap();
        local.to_zoned(zone.clone()).unwrap().timestamp().as_millisecond()
    }

    fn task(time: &str, days: &[u8]) -> ScheduledTask {
        ScheduledTask {
            id: "t".into(),
            prompt: "Résume mes notes".into(),
            time: time.into(),
            days: days.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn a_daily_task_starts_at_its_time_and_once_for_all_it_missed() {
        let utc = TimeZone::UTC;
        // Created on Monday 7 December 2026 at 08:00.
        let daily = ScheduledTask { since: at("2026-12-07T08:00", &utc), ..task("09:00", &[1, 2, 3, 4, 5, 6, 7]) };
        assert_eq!(next_due(&daily, daily.since, &utc), Some(at("2026-12-07T09:00", &utc)));
        assert!(!is_due(&daily, None, at("2026-12-07T08:59:59", &utc), &utc));
        assert!(is_due(&daily, None, at("2026-12-07T09:00", &utc), &utc));

        // Started: nothing more until the next day.
        let started = at("2026-12-07T09:00:20", &utc);
        assert!(!is_due(&daily, Some(started), at("2026-12-08T08:59", &utc), &utc));
        assert!(is_due(&daily, Some(started), at("2026-12-08T09:00", &utc), &utc));

        // Agion closed for three days: one start, then the usual time.
        let back = at("2026-12-10T15:00", &utc);
        assert!(is_due(&daily, Some(started), back, &utc));
        assert!(!is_due(&daily, Some(back), at("2026-12-11T08:59", &utc), &utc));
        assert!(is_due(&daily, Some(back), at("2026-12-11T09:00", &utc), &utc));

        // A time created after today's: nothing is owed for today.
        let late = ScheduledTask { since: at("2026-12-07T10:00", &utc), ..daily.clone() };
        assert!(!is_due(&late, None, at("2026-12-07T23:00", &utc), &utc));
        // A start older than the last change of its times does not count.
        assert!(!is_due(&late, Some(at("2026-12-01T09:00", &utc)), at("2026-12-07T23:00", &utc), &utc));
    }

    #[test]
    fn a_task_starts_only_on_its_days() {
        let utc = TimeZone::UTC;
        let some = task("18:30", &[1, 5]);
        // Monday evening, after its time: Friday next.
        assert_eq!(next_due(&some, at("2026-12-07T19:00", &utc), &utc), Some(at("2026-12-11T18:30", &utc)));
        // Friday at its very time: Monday next.
        assert_eq!(next_due(&some, at("2026-12-11T18:30", &utc), &utc), Some(at("2026-12-14T18:30", &utc)));
        // One day a week, asked the same day after its time: a week later.
        let weekly = task("06:00", &[1]);
        assert_eq!(next_due(&weekly, at("2026-12-07T06:00", &utc), &utc), Some(at("2026-12-14T06:00", &utc)));
        assert_eq!(next_due(&task("pas une heure", &[1]), 0, &utc), None);
    }

    #[test]
    fn times_are_the_ones_of_the_clock_on_the_wall() {
        let paris = TimeZone::get("Europe/Paris").unwrap();
        let morning = task("09:00", &[]);
        // Winter: 09:00 in Paris is 08:00 UTC.
        let due = next_due(&morning, at("2026-12-07T00:00", &paris), &paris).unwrap();
        assert_eq!(due, at("2026-12-07T08:00", &TimeZone::UTC));
        // The night the clocks jump from 02:00 to 03:00, 02:30 does not exist: taken after the jump.
        let night = task("02:30", &[]);
        let due = next_due(&night, at("2027-03-27T12:00", &paris), &paris).unwrap();
        assert_eq!(due, at("2027-03-28T03:30", &paris));
        assert_eq!(due, at("2027-03-28T01:30", &TimeZone::UTC));
    }

    #[test]
    fn an_interval_counts_from_the_last_start() {
        let utc = TimeZone::UTC;
        let every = ScheduledTask {
            repeat: "hours".into(),
            hours: 6,
            since: at("2026-12-07T08:00", &utc),
            ..task("09:00", &[1])
        };
        assert!(!is_due(&every, None, at("2026-12-07T13:59", &utc), &utc));
        assert!(is_due(&every, None, at("2026-12-07T14:00", &utc), &utc));
        let started = at("2026-12-07T14:00:10", &utc);
        assert!(!is_due(&every, Some(started), at("2026-12-07T20:00", &utc), &utc));
        assert!(is_due(&every, Some(started), at("2026-12-07T20:00:10", &utc), &utc));
    }

    #[test]
    fn a_task_switched_off_or_without_a_request_never_starts() {
        let utc = TimeZone::UTC;
        let now = at("2026-12-09T12:00", &utc);
        let owed = ScheduledTask { since: at("2026-12-07T08:00", &utc), ..task("09:00", &[]) };
        assert!(is_due(&owed, None, now, &utc));
        assert!(!is_due(&ScheduledTask { enabled: false, ..owed.clone() }, None, now, &utc));
        assert!(!is_due(&ScheduledTask { prompt: "  ".into(), ..owed }, None, now, &utc));
    }

    #[test]
    fn saving_the_settings_keeps_what_is_owed_unless_the_times_change() {
        let known = ScheduledTask { since: 100, ..task("09:00", &[1, 2]) };
        let with = |change: fn(&mut ScheduledTask)| {
            // What the interface sends back is not trusted.
            let mut edited = ScheduledTask { since: 5, ..known.clone() };
            change(&mut edited);
            let mut new = vec![edited];
            rebase(std::slice::from_ref(&known), &mut new, 900);
            new[0].since
        };
        assert_eq!(with(|_| {}), 100);
        assert_eq!(with(|task| task.prompt = "Autre demande".into()), 100);
        assert_eq!(with(|task| task.enabled = false), 100);
        assert_eq!(with(|task| task.time = "10:00".into()), 900);
        assert_eq!(with(|task| task.days = vec![1]), 900);
        assert_eq!(with(|task| task.repeat = "hours".into()), 900);
        assert_eq!(with(|task| task.id = "nouvelle".into()), 900);

        // Switched back on: its past times are not caught up.
        let off = ScheduledTask { enabled: false, ..known.clone() };
        let mut new = vec![known.clone()];
        rebase(&[off], &mut new, 900);
        assert_eq!(new[0].since, 900);
    }

    #[test]
    fn starts_are_filed_and_the_ones_of_deleted_tasks_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_empty());
        let ok = LastRun::new(10, &Ok("session".into()));
        let failed = LastRun::new(20, &Err("pas de clé".into()));
        record(dir.path(), "a", ok.clone(), None).unwrap();
        record(dir.path(), "b", failed.clone(), None).unwrap();
        assert_eq!(load(dir.path()), Runs::from([("a".into(), ok), ("b".into(), failed.clone())]));
        assert_eq!((failed.session_id, failed.error.as_deref()), (None, Some("pas de clé")));

        // "a" was deleted from the settings.
        let kept = ScheduledTask { id: "b".into(), ..Default::default() };
        record(dir.path(), "b", LastRun::new(30, &Ok("s2".into())), Some(&[kept])).unwrap();
        let runs = load(dir.path());
        assert_eq!(runs.keys().collect::<Vec<_>>(), ["b"]);
        assert_eq!(runs["b"].at, 30);
        // Filed again once over, as the watch does: the end stays.
        finish(dir.path(), "s2", RunState::Failed, Some("crédit épuisé".into())).unwrap();
        record(dir.path(), "b", LastRun::new(31, &Ok("s2".into())), None).unwrap();
        let state = || load(dir.path())["b"].state;
        assert_eq!((state(), load(dir.path())["b"].error.as_deref()), (RunState::Failed, Some("crédit épuisé")));
        // Taken up again and finished; what is asked there next is not the task's.
        finish(dir.path(), "autre", RunState::Done, None).unwrap();
        assert_eq!(state(), RunState::Failed);
        finish(dir.path(), "s2", RunState::Done, None).unwrap();
        finish(dir.path(), "s2", RunState::Failed, Some("plus tard".into())).unwrap();
        assert_eq!((state(), load(dir.path())["b"].error.as_deref()), (RunState::Done, None));
        // A file of an earlier version says nothing of the end.
        std::fs::write(dir.path().join(FILE), r#"{"b":{"at":1,"session_id":"s","error":null}}"#).unwrap();
        assert_eq!(state(), RunState::Unknown);
        // A damaged file is no history, and the next start writes a sound one.
        std::fs::write(dir.path().join(FILE), "{").unwrap();
        assert!(load(dir.path()).is_empty());
    }
    #[test]
    fn the_app_stays_alive_only_while_a_task_can_start() {
        let mut cfg =
            crate::config::Config { scheduled_tasks: vec![morning("a")], ..Default::default() };
        // Off unless asked for: closing the window quits, as it always did.
        assert!(!stays_alive(&cfg));
        cfg.ui.keep_running = true;
        assert!(stays_alive(&cfg));

        // Nothing to wait for: no reason to stay.
        cfg.scheduled_tasks[0].enabled = false;
        assert!(!stays_alive(&cfg));
        cfg.scheduled_tasks[0] = ScheduledTask { prompt: "  ".into(), ..morning("a") };
        assert!(!stays_alive(&cfg));
        cfg.scheduled_tasks.clear();
        assert!(!stays_alive(&cfg));
    }

    /// The app as a check sees it: places free or not, starts that work or not.
    #[derive(Default)]
    struct Fake {
        full: std::sync::atomic::AtomicBool,
        fails: bool,
        running: std::sync::atomic::AtomicBool,
        started: Mutex<Vec<String>>,
        failures: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl Launcher for Fake {
        async fn can_start(&self) -> bool {
            !self.full.load(std::sync::atomic::Ordering::Relaxed)
        }

        async fn is_running(&self, _: &str) -> bool {
            self.running.load(std::sync::atomic::Ordering::Relaxed)
        }

        async fn start(&self, task: &ScheduledTask) -> Result<String, String> {
            self.started.lock().unwrap().push(task.id.clone());
            if self.fails {
                return Err("Le serveur local est arrêté.".into());
            }
            Ok(format!("conversation de {}", task.id))
        }

        fn failed(&self, task: &ScheduledTask, error: &str) {
            self.failures.lock().unwrap().push(format!("{} : {error}", task.name));
        }
    }

    #[tokio::test]
    async fn a_task_still_running_waits_for_its_own_end() {
        let dir = tempfile::tempdir().unwrap();
        let (app, utc, mut started) = (Fake::default(), TimeZone::UTC, BTreeMap::new());
        let tasks = [morning("a")];
        check(&app, dir.path(), &tasks, &mut started, at("2026-12-07T09:00", &utc), &utc).await;
        app.running.store(true, std::sync::atomic::Ordering::Relaxed);
        check(&app, dir.path(), &tasks, &mut started, at("2026-12-08T09:00", &utc), &utc).await;
        assert_eq!(app.starts(), ["a"]);
        app.running.store(false, std::sync::atomic::Ordering::Relaxed);
        check(&app, dir.path(), &tasks, &mut started, at("2026-12-08T09:10", &utc), &utc).await;
        assert_eq!(app.starts(), ["a", "a"]);
    }

    impl Fake {
        fn starts(&self) -> Vec<String> {
            self.started.lock().unwrap().clone()
        }
    }

    /// A task of every day at 09:00, created on Monday 7 December 2026 at 08:00.
    fn morning(id: &str) -> ScheduledTask {
        let since = at("2026-12-07T08:00", &TimeZone::UTC);
        ScheduledTask { id: id.into(), name: format!("Tâche {id}"), since, ..task("09:00", &[1, 2, 3, 4, 5, 6, 7]) }
    }

    #[tokio::test]
    async fn the_loop_starts_a_due_task_once_and_files_it() {
        let (dir, utc) = (tempfile::tempdir().unwrap(), TimeZone::UTC);
        let app = Fake::default();
        let tasks = [morning("a"), ScheduledTask { enabled: false, ..morning("off") }];
        let mut started = BTreeMap::new();

        check(&app, dir.path(), &tasks, &mut started, at("2026-12-07T08:59", &utc), &utc).await;
        assert!(app.starts().is_empty());

        let nine = at("2026-12-07T09:00", &utc);
        check(&app, dir.path(), &tasks, &mut started, nine, &utc).await;
        assert_eq!(app.starts(), ["a"]);
        let filed = load(dir.path());
        assert_eq!(filed["a"], LastRun { at: nine, session_id: Some("conversation de a".into()), state: RunState::Running, error: None });
        assert!(!filed.contains_key("off"));

        // The next checks of the day find it paid; a new session too, from the file.
        check(&app, dir.path(), &tasks, &mut started, nine + 30_000, &utc).await;
        check(&app, dir.path(), &tasks, &mut BTreeMap::new(), at("2026-12-07T23:00", &utc), &utc).await;
        assert_eq!(app.starts(), ["a"]);
        check(&app, dir.path(), &tasks, &mut started, at("2026-12-08T09:00", &utc), &utc).await;
        assert_eq!(app.starts(), ["a", "a"]);
        assert!(app.failures.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_loop_keeps_tasks_owed_while_no_place_is_free() {
        let (dir, utc) = (tempfile::tempdir().unwrap(), TimeZone::UTC);
        let app = Fake::default();
        app.full.store(true, std::sync::atomic::Ordering::Relaxed);
        let tasks = [morning("a"), morning("b")];
        let mut started = BTreeMap::new();
        let nine = at("2026-12-07T09:00", &utc);

        check(&app, dir.path(), &tasks, &mut started, nine, &utc).await;
        // Nothing started, and nothing filed as started or failed.
        assert!(app.starts().is_empty());
        assert!(load(dir.path()).is_empty() && started.is_empty());
        assert!(app.failures.lock().unwrap().is_empty());

        app.full.store(false, std::sync::atomic::Ordering::Relaxed);
        check(&app, dir.path(), &tasks, &mut started, nine + 30_000, &utc).await;
        assert_eq!(app.starts(), ["a", "b"]);
    }

    #[tokio::test]
    async fn the_loop_files_and_reports_a_failed_start() {
        let (dir, utc) = (tempfile::tempdir().unwrap(), TimeZone::UTC);
        let app = Fake { fails: true, ..Default::default() };
        let tasks = [morning("a")];
        let mut started = BTreeMap::new();
        let nine = at("2026-12-07T09:00", &utc);

        check(&app, dir.path(), &tasks, &mut started, nine, &utc).await;
        let filed = &load(dir.path())["a"];
        assert_eq!((filed.session_id.as_deref(), filed.error.as_deref()), (None, Some("Le serveur local est arrêté.")));
        assert_eq!(*app.failures.lock().unwrap(), ["Tâche a : Le serveur local est arrêté."]);
        // This time is spent: the task is tried again at its next one, not every 30 seconds.
        check(&app, dir.path(), &tasks, &mut started, nine + 30_000, &utc).await;
        assert_eq!(app.starts(), ["a"]);
        check(&app, dir.path(), &tasks, &mut started, at("2026-12-08T09:00", &utc), &utc).await;
        assert_eq!(app.starts(), ["a", "a"]);
    }

    #[tokio::test]
    async fn the_loop_never_starts_twice_when_its_file_cannot_be_written() {
        let (dir, utc) = (tempfile::tempdir().unwrap(), TimeZone::UTC);
        // A folder where the file is written first: every record fails.
        std::fs::create_dir(dir.path().join(format!("{FILE}.tmp"))).unwrap();
        let app = Fake::default();
        let tasks = [morning("a")];
        let mut started = BTreeMap::new();
        let nine = at("2026-12-07T09:00", &utc);

        check(&app, dir.path(), &tasks, &mut started, nine, &utc).await;
        assert!(load(dir.path()).is_empty());
        check(&app, dir.path(), &tasks, &mut started, nine + 30_000, &utc).await;
        check(&app, dir.path(), &tasks, &mut started, nine + 60_000, &utc).await;
        assert_eq!(app.starts(), ["a"]);
    }
}
