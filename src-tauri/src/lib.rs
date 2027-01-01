pub mod agent;
#[cfg(windows)]
pub mod appcontainer;
pub mod attachments;
pub mod audit;
pub mod backup;
pub mod calls;
pub mod commands;
pub mod config;
pub mod context;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
mod discord;
pub mod download;
pub mod events;
pub mod grammar;
pub mod journal;
pub mod kv;
pub mod live_page;
pub mod llm;
pub mod local_path;
pub mod lsp;
pub mod mcp;
pub mod mcp_oauth;
pub mod meaning;
pub mod memory;
pub mod mentions;
#[cfg(all(target_os = "macos", feature = "desktop"))]
mod notices;
pub mod panics;
pub mod passage;
pub mod peers;
pub mod plugins;
#[cfg(feature = "desktop")]
pub mod quit;
pub mod redact;
#[cfg(feature = "server")]
pub mod remote;
pub mod sandbox;
pub mod schedule;
pub mod security;
pub mod server;
pub mod sessions;
pub mod skills;
pub mod starter;
pub mod state;
pub mod storage;
pub mod sync;
mod terminal;
pub mod tools;
#[cfg(feature = "desktop")]
pub mod ui;
#[cfg(feature = "desktop")]
pub mod update;
pub mod usage;
pub mod vault;
pub mod voice;
pub mod warm;

use tauri::{Emitter, Manager};

use crate::events::ServerStatus;
use crate::state::AppState;

#[cfg(feature = "desktop")]
pub use desktop::run;

#[cfg(all(feature = "desktop", feature = "server"))]
compile_error!("the server is built without the window: --no-default-features --features server");
#[cfg(not(any(feature = "desktop", feature = "server")))]
compile_error!("choose the app (feature `desktop`) or the server (feature `server`)");

/// What Tauri runs on: the window of the system, or nothing at all on a server.
#[cfg(feature = "desktop")]
pub type Runtime = tauri::Wry;
#[cfg(all(feature = "server", not(feature = "desktop")))]
pub type Runtime = tauri::test::MockRuntime;
pub type AppHandle = tauri::AppHandle<Runtime>;

/// Ends every program Agion started.
pub(crate) async fn stop_processes(state: &AppState) {
    crate::tools::shell::jobs::stop_all();
    crate::mcp::stop_all();
    crate::lsp::stop_all();
    crate::terminal::stop_all();
    crate::passage::close();
    crate::voice::stop();
    crate::tools::browser_session::stop();
    state.shutdown().await;
    journal::close();
}

/// Opened from the Finder, an app gets the PATH of the system alone, without
/// Homebrew: node, uvx, cargo and the language servers would not be found.
// shortcut: the usual folders only; ask the user's shell for its PATH if nvm or another manager is missed.
#[cfg(all(feature = "desktop", target_os = "macos"))]
fn complete_path() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let known: Vec<_> = std::env::split_paths(&path).collect();
    let mut folders = vec![
        std::path::PathBuf::from("/opt/homebrew/bin"),
        "/usr/local/bin".into(),
    ];
    if let Some(home) = dirs::home_dir() {
        folders.extend([home.join(".cargo/bin"), home.join(".local/bin")]);
    }
    folders.retain(|folder| !known.contains(folder));
    if let Ok(path) = std::env::join_paths(folders.into_iter().chain(known)) {
        std::env::set_var("PATH", path);
    }
}

/// What works on its own for the life of Agion, with or without a window.
fn start_work(handle: &AppHandle) {
    // Whisper takes 800 MB: only looked for here, loaded by the first
    // dictation, and freed after a while without any.
    #[cfg(target_os = "macos")]
    crate::voice::use_program(crate::server::find_sidecar(handle, "whisper-worker").ok());
    let voice_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let state = voice_handle.state::<AppState>();
        let on = state.config.read().await.ui.voice;
        if on {
            let dir = state.paths.data_dir.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                crate::voice::look(&dir);
            })
            .await;
        }
        panics::watched(crate::voice::watch).await;
    });

    let auto_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let state = auto_handle.state::<AppState>().inner().clone();
        let cfg = state.config.read().await.clone();
        if cfg.server.auto_start && cfg.model_path.is_some() {
            if let Err(error) = commands::start_server(&auto_handle, &state).await {
                let _ = auto_handle.emit(
                    "agion://server",
                    ServerStatus {
                        state: "error".into(),
                        error: Some(error),
                        ..ServerStatus::default()
                    },
                );
            }
        }
    });

    let sync_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let state = sync_handle.state::<AppState>().inner().clone();
        panics::watched(|| {
            let (handle, state) = (sync_handle.clone(), state.clone());
            async move {
                let told = move |event| {
                    let _ = match event {
                        sync::Event::Status(status) => handle.emit("agion://sync", status),
                        sync::Event::Sessions(ids) => handle.emit("agion://sessions", ids),
                    };
                };
                state.sync.watch(&state.local(), told).await;
            }
        })
        .await;
    });

    let idle_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let state = idle_handle.state::<AppState>().inner().clone();
        panics::watched(|| server::idle_watch(idle_handle.clone(), state.clone())).await;
    });

    let tasks_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let state = tasks_handle.state::<AppState>().inner().clone();
        panics::watched(|| schedule::watch(tasks_handle.clone(), state.clone())).await;
    });

    let warm_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let state = warm_handle.state::<AppState>().inner().clone();
        panics::watched(|| warm::watch(warm_handle.clone(), state.clone())).await;
    });

    // What was said since the last time, once the start is over.
    let meaning_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        let state = meaning_handle.state::<AppState>().inner().clone();
        meaning::refresh(meaning_handle, state).await;
    });
}

/// The commands the interface can call.
fn commands() -> impl Fn(tauri::ipc::Invoke<Runtime>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        #[cfg(feature = "desktop")]
        desktop::show_window,
        #[cfg(feature = "desktop")]
        desktop::notify_user,
        #[cfg(feature = "desktop")]
        quit::answer_quit,
        #[cfg(feature = "desktop")]
        update::update_ready,
        #[cfg(feature = "desktop")]
        update::install_update,
        commands::get_config,
        #[cfg(feature = "desktop")]
        commands::pick_folder,
        #[cfg(feature = "desktop")]
        commands::pick_file,
        #[cfg(feature = "desktop")]
        commands::save_copy,
        commands::save_config,
        commands::duplicate_session,
        commands::list_agent_sessions,
        commands::import_agent_session,
        commands::start_worktree,
        commands::leave_worktree,
        commands::start_comparison,
        commands::get_comparison,
        commands::end_comparison,
        commands::can_compare_changes,
        commands::find_files,
        commands::list_pulls,
        commands::read_pull,
        commands::create_pull,
        commands::review_pull,
        commands::get_app_info,
        commands::list_models,
        commands::import_model,
        commands::starter_model,
        commands::install_starter_model,
        commands::cancel_starter_model,
        commands::server_status,
        commands::server_logs,
        commands::server_start,
        commands::server_stop,
        commands::server_restart,
        commands::list_sessions,
        commands::create_session,
        commands::get_session,
        commands::delete_session,
        commands::rename_session,
        commands::rewind_session,
        commands::set_session_workspace,
        commands::set_session_model,
        commands::set_session_goal,
        commands::ui_seen,
        commands::running_sessions,
        commands::set_session_collection,
        commands::set_session_pinned,
        commands::set_session_keep_warm,
        commands::set_session_color,
        commands::rename_collection,
        commands::send_message,
        commands::withdraw_message,
        commands::regenerate,
        commands::compact_session,
        commands::resume_advice,
        commands::resume_decided,
        commands::get_passage,
        commands::open_passage,
        commands::close_passage,
        commands::sync_status,
        commands::sync_key,
        commands::sync_test,
        commands::sync_now,
        commands::sync_room,
        commands::sync_forget,
        commands::sync_restore,
        commands::list_tools,
        commands::cancel_run,
        commands::resolve_approval,
        commands::get_audit_tail,
        commands::get_storage,
        commands::empty_storage,
        #[cfg(feature = "desktop")]
        commands::uninstall,
        commands::delete_model,
        commands::log_error,
        commands::local_path_info,
        commands::open_local_path,
        commands::read_preview,
        commands::undo_last,
        commands::list_backups,
        commands::undo_backup,
        commands::get_task_runs,
        commands::run_task_now,
        commands::workspace_tree,
        commands::file_stamp,
        commands::file_before,
        commands::changed_files,
        commands::git_state,
        commands::terminal_open,
        commands::terminal_write,
        commands::terminal_resize,
        commands::terminal_close,
        commands::agent_commands,
        commands::stop_agent_command,
        commands::voice_status,
        commands::meaning_status,
        commands::meaning_install,
        commands::meaning_remove,
        commands::search_by_meaning,
        commands::voice_start,
        commands::voice_install,
        commands::voice_remove,
        commands::voice_transcribe,
        commands::voice_cancel,
        commands::test_api_connection,
        commands::test_api_model,
        commands::agent_accounts,
        commands::agent_status,
        commands::mcp_list_tools,
        commands::mcp_list_prompts,
        commands::mcp_get_prompt,
        commands::mcp_list_resources,
        commands::mcp_read_resource,
        commands::mcp_connect,
        commands::mcp_disconnect,
        commands::mcp_auth_status,
        commands::list_skills,
        commands::save_skill,
        commands::delete_skill,
        commands::list_other_skills,
        commands::import_skill,
        commands::list_plugins,
        commands::install_plugin,
        commands::delete_plugin,
        commands::search_sessions,
        commands::get_api_usage,
        commands::get_usage_report,
        commands::set_credit_reference,
        commands::clear_credit_reference,
        commands::set_model_price,
        commands::get_session_cost,
        commands::set_credit_alert,
        commands::fetch_api_credit,
        commands::list_memories,
        commands::read_memory,
        commands::save_memory,
        commands::delete_memory,
        commands::preview_file,
        commands::live_page,
        commands::add_attachments,
        commands::add_attachment_data,
        #[cfg(feature = "server")]
        remote::list_folder,
        #[cfg(feature = "server")]
        remote::finish_sign_in
    ]
}

#[cfg(test)]
mod eval_tasks {
    #[test]
    fn evaluation_task_set_is_complete_and_unique() {
        let raw = include_str!("../../evals/tasks.json");
        let value: serde_json::Value = serde_json::from_str(raw).unwrap();
        let tasks = value["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 43);
        let mut ids = std::collections::HashSet::new();
        for task in tasks {
            let id = task["id"].as_str().unwrap();
            assert!(ids.insert(id.to_string()), "id dupliqué: {id}");
            assert!(task["prompt"].as_str().is_some());
            assert!(task["expected_tools"].is_array());
            assert!(task["must_include"].is_array());
            assert!(task["must_not"].is_array());
        }
    }
}
