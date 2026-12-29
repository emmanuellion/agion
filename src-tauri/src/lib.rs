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
pub mod download;
pub mod events;
pub mod grammar;
pub mod llm;
pub mod live_page;
pub mod local_path;
pub mod lsp;
pub mod mcp;
pub mod mcp_oauth;
pub mod meaning;
pub mod memory;
pub mod mentions;
pub mod peers;
pub mod phone;
pub mod plugins;
pub mod redact;
pub mod sandbox;
pub mod schedule;
pub mod security;
pub mod server;
pub mod sessions;
pub mod skills;
pub mod state;
mod terminal;
pub mod tools;
pub mod ui;
pub mod update;
pub mod usage;
pub mod vault;
pub mod voice;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::events::ServerStatus;
use crate::state::AppState;

/// Given to Agion when the session opens it: with a scheduled task to wait
/// for, it starts without its window.
const BACKGROUND_ARG: &str = "--background";
/// Id of the icon Agion leaves in the menu bar or the notification area
/// while it runs without its window.
const TRAY: &str = "background";

/// Hides the window and leaves an icon behind: the way back to the window,
/// and the way out.
fn go_to_background(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    if app.tray_by_id(TRAY).is_some() {
        return;
    }
    let build = || -> tauri::Result<()> {
        let open = MenuItem::with_id(app, "open", "Ouvrir Agion", true, None::<&str>)?;
        let quit = MenuItem::with_id(app, "quit", "Quitter Agion", true, None::<&str>)?;
        let mut tray = TrayIconBuilder::with_id(TRAY)
            .tooltip("Agion : des tâches planifiées attendent leur heure")
            .menu(&Menu::with_items(app, &[&open, &quit])?)
            .on_menu_event(|app, event| match event.id.as_ref() {
                "open" => come_back(app),
                "quit" => app.exit(0),
                _ => {}
            })
            .on_tray_icon_event(|tray, event| {
                // Outside macOS a click on the icon opens the app; there, it opens the menu.
                let clicked = matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                );
                if clicked && !cfg!(target_os = "macos") {
                    come_back(tray.app_handle());
                }
            });
        if let Some(icon) = app.default_window_icon() {
            tray = tray.icon(icon.clone());
        }
        tray.build(app).map(|_| ())
    };
    // Without the icon, opening Agion again still brings the window back.
    if let Err(error) = build() {
        eprintln!("agion: icône d'arrière-plan impossible : {error}");
    }
}

/// Shows the window again: the icon of the background has no use any more.
fn come_back(app: &AppHandle) {
    let handle = app.clone();
    // A second launch calls this from another thread, and the system takes
    // its icon back on the main one only: anywhere else, Agion crashes.
    let _ = app.run_on_main_thread(move || {
        let _ = handle.remove_tray_by_id(TRAY);
        if let Some(window) = handle.get_webview_window("main") {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    });
}

/// Brings the window back from the interface: a click on a notification must
/// show a window that was put away, which giving it the focus does not do.
#[tauri::command]
fn show_window(app: AppHandle) {
    come_back(&app);
}

/// Whether Agion goes on without its window, by the settings of this moment.
fn stays_alive(state: &AppState) -> bool {
    tauri::async_runtime::block_on(async { schedule::stays_alive(&*state.config.read().await) })
}

/// Ends every program Agion started.
pub(crate) async fn stop_processes(state: &AppState) {
    crate::tools::shell::jobs::stop_all();
    crate::mcp::stop_all();
    crate::lsp::stop_all();
    crate::terminal::stop_all();
    crate::voice::stop();
    crate::tools::browser_session::stop();
    state.shutdown().await;
}

/// Opened from the Finder, an app gets the PATH of the system alone, without
/// Homebrew: node, uvx, cargo and the language servers would not be found.
// shortcut: the usual folders only; ask the user's shell for its PATH if nvm or another manager is missed.
#[cfg(target_os = "macos")]
fn complete_path() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let known: Vec<_> = std::env::split_paths(&path).collect();
    let mut folders = vec![std::path::PathBuf::from("/opt/homebrew/bin"), "/usr/local/bin".into()];
    if let Some(home) = dirs::home_dir() {
        folders.extend([home.join(".cargo/bin"), home.join(".local/bin")]);
    }
    folders.retain(|folder| !known.contains(folder));
    if let Ok(path) = std::env::join_paths(folders.into_iter().chain(known)) {
        std::env::set_var("PATH", path);
    }
}

pub fn run() {
    // First: nothing else runs yet that could read the environment.
    #[cfg(target_os = "macos")]
    complete_path();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| come_back(app)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::Builder::new().arg(BACKGROUND_ARG).build())
        // The microphone is Agion's own dictation; nothing else is granted.
        .on_permission_request(|_, kind| match kind {
            tauri::webview::PermissionKind::Microphone => tauri::webview::PermissionResponse::Allow,
            _ => tauri::webview::PermissionResponse::Default,
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::new(&handle);
            // Opened with the session while a task waits for its time: no window to put away.
            if std::env::args().any(|arg| arg == BACKGROUND_ARG) && stays_alive(&state) {
                go_to_background(&handle);
            }
            let phone = state.config.blocking_read().phone.enabled;
            app.manage(state);
            phone::start(&handle, phone);
            app.manage(update::Ready::default());

            // Whisper is loaded in the background so the first dictation is
            // answered at once. It stays loaded until Agion closes.
            #[cfg(target_os = "macos")]
            crate::voice::use_program(crate::server::find_sidecar(&handle, "whisper-worker").ok());
            let voice_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = voice_handle.state::<AppState>();
                let on = state.config.read().await.ui.voice;
                if on {
                    let dir = state.paths.data_dir.clone();
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        crate::voice::start(&dir);
                    })
                    .await;
                }
            });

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

            // What was said since the last time, once the start is over.
            let meaning_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                let state = meaning_handle.state::<AppState>().inner().clone();
                meaning::refresh(meaning_handle, state).await;
            });

            let update_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = update_handle.state::<AppState>().inner().clone();
                update::watch(update_handle, state).await;
            });

            let watch_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = watch_handle.state::<AppState>().inner().clone();
                ui::watch(watch_handle, state).await;
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle().clone();
                // Asked for in the settings, and a task waits for its time:
                // the window goes, Agion stays.
                if stays_alive(app.state::<AppState>().inner()) {
                    api.prevent_close();
                    go_to_background(&app);
                    return;
                }
                tauri::async_runtime::spawn(async move {
                    app.state::<AppState>().shutdown().await;
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            show_window,
            update::update_ready,
            update::install_update,
            commands::get_config,
            commands::pick_folder,
            commands::pick_file,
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
            phone::phone_status,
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
            commands::rewind_session,
            commands::set_session_workspace,
            commands::set_session_model,
            commands::set_session_goal,
            commands::ui_seen,
            commands::running_sessions,
            commands::set_session_collection,
            commands::set_session_pinned,
            commands::set_session_color,
            commands::rename_collection,
            commands::send_message,
            commands::regenerate,
            commands::compact_session,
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
            commands::add_attachment_data
        ])
        .build(tauri::generate_context!())
        .expect("erreur au démarrage d'Agion")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => {
                let state = app.state::<AppState>().inner().clone();
                tauri::async_runtime::block_on(stop_processes(&state));
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => come_back(app),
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
