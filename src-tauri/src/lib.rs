pub mod agent;
pub mod attachments;
pub mod audit;
pub mod backup;
pub mod commands;
pub mod config;
pub mod context;
pub mod events;
pub mod grammar;
pub mod llm;
pub mod local_path;
pub mod lsp;
pub mod mcp;
pub mod mcp_oauth;
pub mod memory;
pub mod redact;
pub mod sandbox;
pub mod schedule;
pub mod security;
pub mod server;
pub mod sessions;
pub mod skills;
pub mod state;
pub mod tools;
pub mod usage;

use tauri::{Emitter, Manager};

use crate::events::ServerStatus;
use crate::state::AppState;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::new(&handle);
            app.manage(state);

            // Graceful shutdown for SIGTERM / Ctrl+C (force-quit is handled by
            // the stale-server cleanup on the next launch).
            let signal_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                #[cfg(unix)]
                {
                    let mut terminate =
                        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                            .expect("signal handler");
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {},
                        _ = terminate.recv() => {},
                    }
                }
                #[cfg(not(unix))]
                {
                    let _ = tokio::signal::ctrl_c().await;
                }
                let state = signal_handle.state::<AppState>().inner().clone();
                state.shutdown().await;
                signal_handle.exit(0);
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

            let idle_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = idle_handle.state::<AppState>().inner().clone();
                server::idle_watch(idle_handle, state).await;
            });

            let tasks_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = tasks_handle.state::<AppState>().inner().clone();
                schedule::watch(tasks_handle, state).await;
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                let app = window.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    app.state::<AppState>().shutdown().await;
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::get_app_info,
            commands::list_models,
            commands::import_model,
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
            commands::set_session_workspace,
            commands::set_session_collection,
            commands::set_session_pinned,
            commands::rename_collection,
            commands::send_message,
            commands::regenerate,
            commands::list_tools,
            commands::cancel_run,
            commands::resolve_approval,
            commands::get_audit_tail,
            commands::local_path_info,
            commands::open_local_path,
            commands::read_preview,
            commands::undo_last,
            commands::list_backups,
            commands::undo_backup,
            commands::get_task_runs,
            commands::run_task_now,
            commands::workspace_tree,
            commands::test_api_connection,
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
            commands::search_sessions,
            commands::get_api_usage,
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
            commands::add_attachments,
            commands::add_attachment_data
        ])
        .build(tauri::generate_context!())
        .expect("erreur au démarrage d'Agion")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => {
                crate::tools::shell::jobs::stop_all();
                crate::mcp::stop_all();
                let state = app.state::<AppState>().inner().clone();
                tauri::async_runtime::block_on(async move {
                    state.shutdown().await;
                });
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            _ => {}
        });
}

#[cfg(test)]
mod eval_tasks {
    #[test]
    fn evaluation_task_set_is_complete_and_unique() {
        let raw = include_str!("../../evals/tasks.json");
        let value: serde_json::Value = serde_json::from_str(raw).unwrap();
        let tasks = value["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 37);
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
