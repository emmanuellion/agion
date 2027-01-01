use super::*;
use crate::commands::sessions::{rename_project, workspace_of};
use crate::commands::test_state as state;

#[test]
fn several_conversations_run_at_once_up_to_the_limit_of_the_provider() {
    let mut cfg = Config::default();
    let mut running = std::collections::HashSet::new();
    let ids = |list: &str| {
        list.split(' ')
            .map(String::from)
            .collect::<std::collections::HashSet<_>>()
    };
    let (local, api) = (ids("a b"), ids("c d e f g"));
    // A local model has one slot unless its server was given more.
    assert_eq!(run_limit(&cfg, true).0, 1);
    reserve_run(&mut running, &local, "a", run_limit(&cfg, true)).unwrap();
    let full = reserve_run(&mut running, &local, "b", run_limit(&cfg, true)).unwrap_err();
    assert!(full.contains("Requêtes en parallèle"), "{full}");
    cfg.server.parallel = 2;
    reserve_run(&mut running, &local, "b", run_limit(&cfg, true)).unwrap();

    // Those on a service have their own places.
    assert_eq!(run_limit(&cfg, false).0, MAX_API_RUNS);
    for id in ["c", "d", "e", "f"] {
        reserve_run(&mut running, &api, id, run_limit(&cfg, false)).unwrap();
    }
    // One run per conversation, whatever room is left.
    let twice = reserve_run(&mut running, &api, "c", run_limit(&cfg, false)).unwrap_err();
    assert!(twice.contains("génère déjà"), "{twice}");
    assert!(reserve_run(&mut running, &api, "g", run_limit(&cfg, false)).is_err());
    running.remove("c");
    reserve_run(&mut running, &api, "g", run_limit(&cfg, false)).unwrap();
}

#[test]
fn a_conversation_keeps_its_model_and_effort_whatever_the_settings_become() {
    let profile = |id: &str, model: &str, window: u32| config::ApiProfile {
        id: id.into(),
        model: model.into(),
        context_window: window,
        ..Default::default()
    };
    let mut cfg = Config {
        model_path: Some("/m/petit.gguf".into()),
        ..Default::default()
    };
    cfg.model.provider = ModelProvider::Api;
    cfg.model.profiles = vec![
        profile("x", "grand", 200_000),
        profile("y", "autre", 32_000),
    ];
    cfg.model.active_profile = "x".into();
    cfg.agent.reasoning_effort = "max".into();
    let mut session = Session::new(None);
    // Before its first message it follows the settings.
    assert_eq!(
        run_config(&cfg, &session, None)
            .unwrap()
            .agent
            .reasoning_effort,
        "max"
    );
    session.settle_model(&cfg);

    // Another model and effort are picked everywhere else.
    cfg.model.active_profile = "y".into();
    cfg.model.profiles[0].model = "minuscule".into();
    cfg.model.profiles[0].context_window = 8_000;
    cfg.agent.reasoning_effort = "low".into();
    session.settle_model(&cfg);
    let run = run_config(&cfg, &session, None).unwrap();
    let active = run.model.active().unwrap();
    assert_eq!(
        (
            active.id.as_str(),
            active.model.as_str(),
            active.context_window
        ),
        ("x", "grand", 200_000)
    );
    assert_eq!(run.agent.reasoning_effort, "max");
    // What it was read from is left alone.
    assert_eq!(cfg.model.profiles[0].model, "minuscule");

    // Never another model instead: its connection is gone, its file is not loaded.
    cfg.model.profiles.remove(0);
    assert!(run_config(&cfg, &session, None)
        .unwrap_err()
        .contains("n'existe plus"));
    session.choice = Some(SessionModel {
        profile: "local".into(),
        model: "/m/gros.gguf".into(),
        ..Default::default()
    });
    assert!(run_config(&cfg, &session, None)
        .unwrap_err()
        .contains("« gros »"));
    cfg.model_path = Some("/m/gros.gguf".into());
    assert_eq!(
        run_config(&cfg, &session, None).unwrap().model.provider,
        ModelProvider::Local
    );
}

#[tokio::test]
async fn a_pin_set_during_a_run_survives_its_saves() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new(None);
    let state = state(dir.path().to_path_buf(), &session);
    // The run holds the conversation as it was when it started.
    let mut copy = session.clone();
    edit_session(&state, &session.id, |stored| {
        stored.pinned = true;
        stored.color = Some("#2f855a".into());
        stored.title = "Renommée".into();
        stored.keep_warm = true;
        Ok(())
    })
    .await
    .unwrap();

    copy.messages.push(Message::user("Bonjour"));
    save_run_copy(&state, &copy).await.unwrap();
    let stored = state.sessions.read().await[&session.id].clone();
    assert!(stored.pinned, "the run's save dropped the pin");
    assert!(stored.keep_warm, "the run's save dropped the kept cache");
    assert_eq!(
        stored.color.as_deref(),
        Some("#2f855a"),
        "the run's save dropped the colour"
    );
    assert_eq!(
        (stored.title.as_str(), stored.messages.len()),
        ("Renommée", 1)
    );
    let on_disk = sessions::load_all_sync(&state.paths.sessions_dir);
    assert!(on_disk
        .iter()
        .any(|saved| saved.id == session.id && saved.pinned));

    // Unpinned meanwhile: the run does not pin it again either.
    copy.pinned = true;
    edit_session(&state, &session.id, |stored| {
        stored.pinned = false;
        Ok(())
    })
    .await
    .unwrap();
    save_run_copy(&state, &copy).await.unwrap();
    assert!(!state.sessions.read().await[&session.id].pinned);
}

#[test]
fn a_usage_limit_resumes_when_the_account_is_free_again() {
    let now = sessions::now_ms() / 1000;
    // The service says when: a little after, since its clock is not this one.
    assert_eq!(limit_end(Some(now + 3600)), now + 3620);
    // It says nothing, or a time already past: try again in ten minutes.
    assert_eq!(limit_end(None), now + LIMIT_RETRY);
    assert_eq!(limit_end(Some(now - 100)), now + LIMIT_RETRY);
}

#[test]
fn claude_code_goes_on_from_the_summary_and_not_from_its_own_copy() {
    let claude = Some(sessions::ClaudeSession {
        id: "a".into(),
        agent: String::new(),
        seen: 9,
        folder: String::new(),
        tokens: 0,
        fork: false,
    });
    let mut stored = Session {
        claude,
        ..Session::new(None)
    };
    // Too short to be summarised: its own copy is still the best.
    keep_summary(&mut stored, Session::new(None), true);
    assert!(stored.claude.is_some());
    let written = Session {
        compacted_summary: Some("Le début.".into()),
        summary_through: 6,
        ..Session::new(None)
    };
    keep_summary(&mut stored, written.clone(), false);
    assert!(stored.claude.is_some());
    keep_summary(&mut stored, written, true);
    assert!(stored.claude.is_none());
    assert_eq!(stored.summary_through, 6);
}

#[test]
fn the_log_says_why_a_run_ended() {
    let usage = sessions::Usage {
        prompt_tokens: 10,
        cached_tokens: 8,
        ..Default::default()
    };
    let entry = run_entry("s", "step_limit", Some(10), Some(usage), None);
    assert_eq!(
        (entry["kind"].as_str(), entry["stop"].as_str()),
        (Some("run"), Some("step_limit"))
    );
    assert_eq!(
        (entry["steps"].as_u64(), entry["cached_tokens"].as_u64()),
        (Some(10), Some(8))
    );
    assert_eq!(
        run_entry("s", "error", None, None, Some("panne"))["error"],
        "panne"
    );
}

#[test]
fn a_task_runs_with_its_own_approval_mode() {
    use crate::config::{ApprovalMode, ScheduledTask};
    let mut cfg = Config::default();
    let mut session = Session::new(None);
    assert_eq!(cfg.agent.approval_mode, ApprovalMode::AutoSafe);
    // A message of the user, or a task that follows the settings.
    assert_eq!(
        run_config(&cfg, &session, None)
            .unwrap()
            .agent
            .approval_mode,
        ApprovalMode::AutoSafe
    );
    // Its own mode, for this run alone: the settings keep theirs.
    let run = run_config(&cfg, &session, Some(ApprovalMode::AutoAll)).unwrap();
    assert_eq!(run.agent.approval_mode, ApprovalMode::AutoAll);
    assert_eq!(cfg.agent.approval_mode, ApprovalMode::AutoSafe);
    // Stricter than the settings works the same way.
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    let run = run_config(&cfg, &session, Some(ApprovalMode::AutoSafe)).unwrap();
    assert_eq!(run.agent.approval_mode, ApprovalMode::AutoSafe);

    // The mode is saved with the task; a task written before has none.
    let task: ScheduledTask = serde_json::from_str(r#"{"approval":"auto_all"}"#).unwrap();
    assert_eq!(task.approval, Some(ApprovalMode::AutoAll));
    let old: ScheduledTask = serde_json::from_str(r#"{"prompt":"Résume"}"#).unwrap();
    assert_eq!(old.approval, None);

    // The run still works in the folder of the conversation's project.
    cfg.projects.push(config::ProjectConfig {
        name: "Veille".into(),
        workspace: "/veille".into(),
        instructions: "Sois bref.".into(),
    });
    session.collection = Some("Veille".into());
    let run = run_config(&cfg, &session, None).unwrap();
    assert_eq!(run.agent.workspace, "/veille");
    assert_eq!(
        run.run_project
            .map(|project| project.instructions)
            .as_deref(),
        Some("Sois bref.")
    );
}

#[tokio::test]
async fn a_task_starts_in_its_project() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(dir.path().to_path_buf(), &Session::new(None));
    let folder = dir.path().join("veille");
    {
        let mut cfg = state.config.write().await;
        cfg.projects.push(config::ProjectConfig {
            name: "Veille".into(),
            workspace: folder.to_string_lossy().to_string(),
            ..Default::default()
        });
    }
    let task = |project: &str| crate::config::ScheduledTask {
        name: "Veille du matin".into(),
        project: project.into(),
        ..Default::default()
    };

    let session = task_session(&state, &task("Veille")).await.unwrap();
    assert_eq!(session.title, "Veille du matin");
    assert_eq!(session.collection.as_deref(), Some("Veille"));
    // Filed under the project: its folder is the one the agent works in.
    assert_eq!(workspace_of(&state, Some(&session.id)).await, folder);
    let saved = sessions::load_all_sync(&state.paths.sessions_dir);
    assert!(saved
        .iter()
        .any(|stored| stored.id == session.id && stored.collection.is_some()));

    // No project, or one dissolved since: the folder of the settings.
    for project in ["", "Dissous"] {
        let session = task_session(&state, &task(project)).await.unwrap();
        assert_eq!(session.collection, None, "{project}");
    }

    // On its own model, whatever the settings use; one that is gone is an error, and leaves nothing.
    let choice = {
        let mut cfg = state.config.write().await;
        cfg.model.provider = ModelProvider::Local;
        cfg.model.profiles = vec![config::ApiProfile {
            id: "service".into(),
            ..Default::default()
        }];
        SessionModel {
            profile: "service".into(),
            model: "petit".into(),
            effort: "low".into(),
            ..Default::default()
        }
    };
    let mut own = task("");
    own.choice = Some(choice.clone());
    let session = task_session(&state, &own).await.unwrap();
    assert_eq!(session.choice, Some(choice));
    let run = run_config(&state.config.read().await.clone(), &session, None).unwrap();
    assert_eq!(run.model.provider, ModelProvider::Api);
    assert_eq!(run.model.active().unwrap().model, "petit");
    assert_eq!(run.agent.reasoning_effort, "low");
    let before = state.sessions.read().await.len();
    own.choice.as_mut().unwrap().profile = "retirée".into();
    let error = task_session(&state, &own).await.unwrap_err();
    assert!(error.contains("petit"), "{error}");
    assert_eq!(state.sessions.read().await.len(), before);

    // A renamed project takes its tasks along; a dissolved one lets them go.
    let mut cfg = state.config.read().await.clone();
    cfg.scheduled_tasks = vec![task("Veille"), task("")];
    rename_project(&mut cfg, 0, Some("Lectures".into()));
    assert_eq!(cfg.projects[0].name, "Lectures");
    assert_eq!(cfg.scheduled_tasks[0].project, "Lectures");
    assert_eq!(cfg.scheduled_tasks[1].project, "");
    rename_project(&mut cfg, 0, None);
    assert!(cfg.projects.is_empty());
    assert_eq!(cfg.scheduled_tasks[0].project, "");
}

#[test]
fn a_new_message_is_appended_and_names_the_session() {
    let mut session = Session::new(None);
    record_message(&mut session, Some("Bonjour".into())).unwrap();
    assert_eq!(session.title, "Bonjour");
    assert_eq!(session.messages.len(), 1);
    assert_eq!(session.messages[0].role, "user");
}

#[test]
fn regenerating_drops_what_follows_the_last_user_message() {
    let mut session = Session::new(None);
    session.messages.push(Message::user("un"));
    session
        .messages
        .push(Message::assistant(Some("a".into()), None, Vec::new()));
    session.messages.push(Message::user("deux"));
    session
        .messages
        .push(Message::assistant(Some("b".into()), None, Vec::new()));
    record_message(&mut session, None).unwrap();
    assert_eq!(session.messages.len(), 3);
    assert_eq!(session.messages[2].content.as_deref(), Some("deux"));

    let mut empty = Session::new(None);
    assert_eq!(
        record_message(&mut empty, None).unwrap_err(),
        "aucun message à relancer"
    );
}

/// "Relancer" after a run that broke off once its mail was sent.
#[test]
fn relaunching_keeps_the_steps_already_done() {
    let call = |id: &str| -> crate::sessions::ToolCall {
        serde_json::from_value(json!({"id": id, "type": "function", "function": {"name": "run_command", "arguments": "{}"}})).unwrap()
    };
    let mut session = Session::new(None);
    session.messages.push(Message::user("Envoie le rapport"));
    session
        .messages
        .push(Message::assistant(None, None, vec![call("c1")]));
    session.messages.push(Message::tool(
        "c1".into(),
        "run_command".into(),
        "envoyé".into(),
    ));
    session.messages.push(Message::assistant(
        Some("Le rapport est".into()),
        None,
        Vec::new(),
    ));
    record_message(&mut session, None).unwrap();
    let roles: Vec<&str> = session
        .messages
        .iter()
        .map(|message| message.role.as_str())
        .collect();
    assert_eq!(roles, ["user", "assistant", "tool"], "only the answer goes");

    // Killed during a call: the call stays, for the model to check its effect.
    session
        .messages
        .push(Message::assistant(None, None, vec![call("c2")]));
    record_message(&mut session, None).unwrap();
    assert_eq!(session.messages.len(), 4);
}

#[test]
fn a_task_is_told_how_its_run_ended() {
    assert_eq!(run_end(&Ok(()), None), (RunState::Done, None));
    assert_eq!(
        run_end(&Ok(()), Some("limite atteinte".into())),
        (RunState::Failed, Some("limite atteinte".into()))
    );
    let blocked = Err(AgentError::Unanswered("Écrire a.txt".into()));
    assert_eq!(
        run_end(&blocked, None),
        (RunState::Blocked, Some("Écrire a.txt".into()))
    );
    assert_eq!(
        run_end(&Err(AgentError::Cancelled), None).0,
        RunState::Failed
    );

    // Still filed as running, but nothing runs: Agion was killed meanwhile.
    let run = |id: &str| LastRun::new(1, &Ok(id.to_string()));
    let runs = schedule::Runs::from([("a".into(), run("vivante")), ("b".into(), run("tuée"))]);
    let shown = interrupted(
        runs,
        &std::collections::HashSet::from(["vivante".to_string()]),
    );
    assert_eq!(
        (shown["a"].state, shown["b"].state),
        (RunState::Running, RunState::Failed)
    );
    assert!(shown["b"].error.is_some());
}

#[test]
fn only_a_running_server_is_ready() {
    let mut status = ServerStatus {
        state: "running".into(),
        ..Default::default()
    };
    assert!(check_server_ready(&status).is_ok());
    status.state = "starting".into();
    assert_eq!(
        check_server_ready(&status).unwrap_err(),
        "Le model local est encore en train de charger."
    );
    for state in ["stopped", "error"] {
        status.state = state.into();
        assert_eq!(
            check_server_ready(&status).unwrap_err(),
            "Le serveur local est arrêté. Démarre-le pour envoyer un message."
        );
    }
}

#[tokio::test]
async fn a_message_that_waits_can_be_taken_back_until_the_run_reads_it() {
    let dir = std::env::temp_dir().join(format!("agion-withdraw-{}", uuid::Uuid::new_v4()));
    let session = Session::new(None);
    let state = crate::commands::test_state(dir.clone(), &session);
    let (first, second) = (Message::user("Un"), Message::user("Deux"));
    let id = first.id.clone();
    state
        .pending
        .lock()
        .unwrap()
        .insert(session.id.clone(), vec![first, second]);
    assert!(withdraw(&state, &session.id, &id));
    assert!(!withdraw(&state, &session.id, &id));
    assert!(!withdraw(&state, "ailleurs", &id));
    let left = state.pending.lock().unwrap()[&session.id].len();
    assert_eq!(left, 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_project_this_computer_does_not_have_is_said_before_sending() {
    let here = tempfile::tempdir().unwrap();
    let mut session = Session::new(None);
    assert!(folder_is_here(&session).is_ok());
    session.workspace = Some(here.path().to_string_lossy().to_string());
    assert!(folder_is_here(&session).is_ok());
    session.workspace = Some(here.path().join("absent").to_string_lossy().to_string());
    assert!(folder_is_here(&session).unwrap_err().contains("absent"));
    session.chat = true;
    assert!(folder_is_here(&session).is_ok());
}
