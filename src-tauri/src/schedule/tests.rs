use super::*;

fn at(text: &str, zone: &TimeZone) -> i64 {
    let local: jiff::civil::DateTime = text.parse().unwrap();
    local
        .to_zoned(zone.clone())
        .unwrap()
        .timestamp()
        .as_millisecond()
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
    let daily = ScheduledTask {
        since: at("2026-12-07T08:00", &utc),
        ..task("09:00", &[1, 2, 3, 4, 5, 6, 7])
    };
    assert_eq!(
        next_due(&daily, daily.since, &utc),
        Some(at("2026-12-07T09:00", &utc))
    );
    assert!(!is_due(&daily, None, at("2026-12-07T08:59:59", &utc), &utc));
    assert!(is_due(&daily, None, at("2026-12-07T09:00", &utc), &utc));

    // Started: nothing more until the next day.
    let started = at("2026-12-07T09:00:20", &utc);
    assert!(!is_due(
        &daily,
        Some(started),
        at("2026-12-08T08:59", &utc),
        &utc
    ));
    assert!(is_due(
        &daily,
        Some(started),
        at("2026-12-08T09:00", &utc),
        &utc
    ));

    // Agion closed for three days: one start, then the usual time.
    let back = at("2026-12-10T15:00", &utc);
    assert!(is_due(&daily, Some(started), back, &utc));
    assert!(!is_due(
        &daily,
        Some(back),
        at("2026-12-11T08:59", &utc),
        &utc
    ));
    assert!(is_due(
        &daily,
        Some(back),
        at("2026-12-11T09:00", &utc),
        &utc
    ));

    // A time created after today's: nothing is owed for today.
    let late = ScheduledTask {
        since: at("2026-12-07T10:00", &utc),
        ..daily.clone()
    };
    assert!(!is_due(&late, None, at("2026-12-07T23:00", &utc), &utc));
    // A start older than the last change of its times does not count.
    assert!(!is_due(
        &late,
        Some(at("2026-12-01T09:00", &utc)),
        at("2026-12-07T23:00", &utc),
        &utc
    ));
}

#[test]
fn a_task_starts_only_on_its_days() {
    let utc = TimeZone::UTC;
    let some = task("18:30", &[1, 5]);
    // Monday evening, after its time: Friday next.
    assert_eq!(
        next_due(&some, at("2026-12-07T19:00", &utc), &utc),
        Some(at("2026-12-11T18:30", &utc))
    );
    // Friday at its very time: Monday next.
    assert_eq!(
        next_due(&some, at("2026-12-11T18:30", &utc), &utc),
        Some(at("2026-12-14T18:30", &utc))
    );
    // One day a week, asked the same day after its time: a week later.
    let weekly = task("06:00", &[1]);
    assert_eq!(
        next_due(&weekly, at("2026-12-07T06:00", &utc), &utc),
        Some(at("2026-12-14T06:00", &utc))
    );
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
    assert!(!is_due(
        &every,
        Some(started),
        at("2026-12-07T20:00", &utc),
        &utc
    ));
    assert!(is_due(
        &every,
        Some(started),
        at("2026-12-07T20:00:10", &utc),
        &utc
    ));
}

#[test]
fn a_task_switched_off_or_without_a_request_never_starts() {
    let utc = TimeZone::UTC;
    let now = at("2026-12-09T12:00", &utc);
    let owed = ScheduledTask {
        since: at("2026-12-07T08:00", &utc),
        ..task("09:00", &[])
    };
    assert!(is_due(&owed, None, now, &utc));
    assert!(!is_due(
        &ScheduledTask {
            enabled: false,
            ..owed.clone()
        },
        None,
        now,
        &utc
    ));
    assert!(!is_due(
        &ScheduledTask {
            prompt: "  ".into(),
            ..owed
        },
        None,
        now,
        &utc
    ));
}

#[test]
fn saving_the_settings_keeps_what_is_owed_unless_the_times_change() {
    let known = ScheduledTask {
        since: 100,
        ..task("09:00", &[1, 2])
    };
    let with = |change: fn(&mut ScheduledTask)| {
        // What the interface sends back is not trusted.
        let mut edited = ScheduledTask {
            since: 5,
            ..known.clone()
        };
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
    let off = ScheduledTask {
        enabled: false,
        ..known.clone()
    };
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
    assert_eq!(
        load(dir.path()),
        Runs::from([("a".into(), ok), ("b".into(), failed.clone())])
    );
    assert_eq!(
        (failed.session_id, failed.error.as_deref()),
        (None, Some("pas de clé"))
    );

    // "a" was deleted from the settings.
    let kept = ScheduledTask {
        id: "b".into(),
        ..Default::default()
    };
    record(
        dir.path(),
        "b",
        LastRun::new(30, &Ok("s2".into())),
        Some(&[kept]),
    )
    .unwrap();
    let runs = load(dir.path());
    assert_eq!(runs.keys().collect::<Vec<_>>(), ["b"]);
    assert_eq!(runs["b"].at, 30);
    // Filed again once over, as the watch does: the end stays.
    finish(
        dir.path(),
        "s2",
        RunState::Failed,
        Some("crédit épuisé".into()),
    )
    .unwrap();
    record(dir.path(), "b", LastRun::new(31, &Ok("s2".into())), None).unwrap();
    let state = || load(dir.path())["b"].state;
    assert_eq!(
        (state(), load(dir.path())["b"].error.as_deref()),
        (RunState::Failed, Some("crédit épuisé"))
    );
    // Taken up again and finished; what is asked there next is not the task's.
    finish(dir.path(), "autre", RunState::Done, None).unwrap();
    assert_eq!(state(), RunState::Failed);
    finish(dir.path(), "s2", RunState::Done, None).unwrap();
    finish(dir.path(), "s2", RunState::Failed, Some("plus tard".into())).unwrap();
    assert_eq!(
        (state(), load(dir.path())["b"].error.as_deref()),
        (RunState::Done, None)
    );
    // A file of an earlier version says nothing of the end.
    std::fs::write(
        dir.path().join(FILE),
        r#"{"b":{"at":1,"session_id":"s","error":null}}"#,
    )
    .unwrap();
    assert_eq!(state(), RunState::Unknown);
    // A damaged file is no history, and the next start writes a sound one.
    std::fs::write(dir.path().join(FILE), "{").unwrap();
    assert!(load(dir.path()).is_empty());
}
#[test]
fn the_app_stays_alive_only_while_a_task_can_start() {
    let mut cfg = crate::config::Config {
        scheduled_tasks: vec![morning("a")],
        ..Default::default()
    };
    // Off unless asked for: closing the window quits, as it always did.
    assert!(!stays_alive(&cfg));
    cfg.ui.keep_running = true;
    assert!(stays_alive(&cfg));

    // Nothing to wait for: no reason to stay.
    cfg.scheduled_tasks[0].enabled = false;
    assert!(!stays_alive(&cfg));
    cfg.scheduled_tasks[0] = ScheduledTask {
        prompt: "  ".into(),
        ..morning("a")
    };
    assert!(!stays_alive(&cfg));
    cfg.scheduled_tasks.clear();
    assert!(!stays_alive(&cfg));

    // A phone can send a request at any time.
    cfg.phone.enabled = true;
    assert!(stays_alive(&cfg));
    cfg.ui.keep_running = false;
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
    async fn can_start(&self, _: &ScheduledTask) -> bool {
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
        self.failures
            .lock()
            .unwrap()
            .push(format!("{} : {error}", task.name));
    }
}

#[tokio::test]
async fn a_task_still_running_waits_for_its_own_end() {
    let dir = tempfile::tempdir().unwrap();
    let (app, utc, mut started) = (Fake::default(), TimeZone::UTC, BTreeMap::new());
    let tasks = [morning("a")];
    check(
        &app,
        dir.path(),
        &tasks,
        &mut started,
        at("2026-12-07T09:00", &utc),
        &utc,
    )
    .await;
    app.running
        .store(true, std::sync::atomic::Ordering::Relaxed);
    check(
        &app,
        dir.path(),
        &tasks,
        &mut started,
        at("2026-12-08T09:00", &utc),
        &utc,
    )
    .await;
    assert_eq!(app.starts(), ["a"]);
    app.running
        .store(false, std::sync::atomic::Ordering::Relaxed);
    check(
        &app,
        dir.path(),
        &tasks,
        &mut started,
        at("2026-12-08T09:10", &utc),
        &utc,
    )
    .await;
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
    ScheduledTask {
        id: id.into(),
        name: format!("Tâche {id}"),
        since,
        ..task("09:00", &[1, 2, 3, 4, 5, 6, 7])
    }
}

#[tokio::test]
async fn the_loop_starts_a_due_task_once_and_files_it() {
    let (dir, utc) = (tempfile::tempdir().unwrap(), TimeZone::UTC);
    let app = Fake::default();
    let tasks = [
        morning("a"),
        ScheduledTask {
            enabled: false,
            ..morning("off")
        },
    ];
    let mut started = BTreeMap::new();

    check(
        &app,
        dir.path(),
        &tasks,
        &mut started,
        at("2026-12-07T08:59", &utc),
        &utc,
    )
    .await;
    assert!(app.starts().is_empty());

    let nine = at("2026-12-07T09:00", &utc);
    check(&app, dir.path(), &tasks, &mut started, nine, &utc).await;
    assert_eq!(app.starts(), ["a"]);
    let filed = load(dir.path());
    assert_eq!(
        filed["a"],
        LastRun {
            at: nine,
            session_id: Some("conversation de a".into()),
            state: RunState::Running,
            error: None
        }
    );
    assert!(!filed.contains_key("off"));

    // The next checks of the day find it paid; a new session too, from the file.
    check(&app, dir.path(), &tasks, &mut started, nine + 30_000, &utc).await;
    check(
        &app,
        dir.path(),
        &tasks,
        &mut BTreeMap::new(),
        at("2026-12-07T23:00", &utc),
        &utc,
    )
    .await;
    assert_eq!(app.starts(), ["a"]);
    check(
        &app,
        dir.path(),
        &tasks,
        &mut started,
        at("2026-12-08T09:00", &utc),
        &utc,
    )
    .await;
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
    let app = Fake {
        fails: true,
        ..Default::default()
    };
    let tasks = [morning("a")];
    let mut started = BTreeMap::new();
    let nine = at("2026-12-07T09:00", &utc);

    check(&app, dir.path(), &tasks, &mut started, nine, &utc).await;
    let filed = &load(dir.path())["a"];
    assert_eq!(
        (filed.session_id.as_deref(), filed.error.as_deref()),
        (None, Some("Le serveur local est arrêté."))
    );
    assert_eq!(
        *app.failures.lock().unwrap(),
        ["Tâche a : Le serveur local est arrêté."]
    );
    // This time is spent: the task is tried again at its next one, not every 30 seconds.
    check(&app, dir.path(), &tasks, &mut started, nine + 30_000, &utc).await;
    assert_eq!(app.starts(), ["a"]);
    check(
        &app,
        dir.path(),
        &tasks,
        &mut started,
        at("2026-12-08T09:00", &utc),
        &utc,
    )
    .await;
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

#[tokio::test]
async fn a_dropped_file_waits_for_a_free_place_and_starts_its_task_once() {
    let (dir, drop) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let app = Fake::default();
    let mut triggers = triggers::Triggers::default();
    let tasks = [ScheduledTask {
        repeat: "file".into(),
        folder: drop.path().display().to_string(),
        ..task("09:00", &[])
    }];
    let full = |yes| app.full.store(yes, std::sync::atomic::Ordering::Relaxed);
    check_events(&app, dir.path(), &tasks, &mut triggers, 0).await;
    std::fs::write(drop.path().join("facture.pdf"), "a").unwrap();
    full(true);
    for now in 1..4 {
        check_events(&app, dir.path(), &tasks, &mut triggers, now).await;
    }
    assert!(app.starts().is_empty());
    full(false);
    for now in 4..8 {
        check_events(&app, dir.path(), &tasks, &mut triggers, now).await;
    }
    assert_eq!(app.starts(), ["t"]);
    // Its time of day means nothing here.
    assert_eq!(next_due(&tasks[0], 0, &TimeZone::UTC), None);
}

#[tokio::test]
async fn a_start_that_fails_keeps_the_file_for_later() {
    let (dir, drop) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let app = Fake {
        fails: true,
        ..Default::default()
    };
    let mut triggers = triggers::Triggers::default();
    let tasks = [ScheduledTask {
        repeat: "file".into(),
        folder: drop.path().display().to_string(),
        ..task("09:00", &[])
    }];
    check_events(&app, dir.path(), &tasks, &mut triggers, 0).await;
    std::fs::write(drop.path().join("facture.pdf"), "a").unwrap();
    for now in 1..6 {
        check_events(&app, dir.path(), &tasks, &mut triggers, now).await;
    }
    assert_eq!(app.starts().len(), 1);
    check_events(
        &app,
        dir.path(),
        &tasks,
        &mut triggers,
        triggers::RETRY + 10,
    )
    .await;
    assert_eq!(app.starts().len(), 2);
}
