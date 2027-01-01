//! Agion with its window: the app of a computer.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;
use tauri_plugin_notification::NotificationExt;

use tauri_plugin_window_state::StateFlags;

use crate::state::AppState;
use crate::{panics, phone, quit, schedule, stop_processes, ui, update, AppHandle};

/// Given to Agion when the session opens it: with a scheduled task or
/// a phone to wait for, it starts without its window.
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
                "quit" if quit::may_quit(app) => {
                    app.exit(0);
                }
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
        crate::note!("icône d'arrière-plan impossible : {error}");
    }
}

/// Shows the window again: the icon of the background has no use any more.
pub(crate) fn come_back(app: &AppHandle) {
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
pub fn show_window(app: AppHandle) {
    come_back(&app);
}

/// Sends a system notification. A click on it opens `session`.
pub(crate) fn notify(app: &AppHandle, title: &str, body: &str, session: Option<&str>) {
    #[cfg(target_os = "macos")]
    if crate::notices::ready() {
        let [title, body] = [title, body].map(str::to_string);
        let session = session.map(str::to_string);
        let _ = app.run_on_main_thread(move || {
            crate::notices::send(&title, &body, session.as_deref());
        });
        return;
    }
    let mut notice = app.notification().builder().title(title).body(body);
    if let Some(session) = session {
        notice = notice.extra("session", session);
    }
    let _ = notice.show();
}

/// The same, from the interface.
#[tauri::command]
pub fn notify_user(app: AppHandle, title: String, body: String, session: String) {
    notify(&app, &title, &body, Some(&session));
}

/// Whether Agion goes on without its window, by the settings of this moment.
fn stays_alive(state: &AppState) -> bool {
    tauri::async_runtime::block_on(async { schedule::stays_alive(&*state.config.read().await) })
}

pub fn run() {
    // First: nothing else runs yet that could read the environment.
    #[cfg(target_os = "macos")]
    crate::complete_path();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            come_back(app)
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(BACKGROUND_ARG)
                .build(),
        )
        // Not whether it is shown: Agion can start without its window.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        // The microphone is Agion's own dictation; nothing else is granted.
        .on_permission_request(|_, kind| match kind {
            tauri::webview::PermissionKind::Microphone => tauri::webview::PermissionResponse::Allow,
            _ => tauri::webview::PermissionResponse::Default,
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::new(&handle);
            // Opened with the session while a task or a phone may ask for work: no window to put away.
            if std::env::args().any(|arg| arg == BACKGROUND_ARG) && stays_alive(&state) {
                go_to_background(&handle);
            }
            let phone = state.config.blocking_read().phone.enabled;
            app.manage(state);
            phone::start(&handle, phone);
            app.manage(update::Ready::default());
            app.manage(quit::Quit::default());
            #[cfg(target_os = "macos")]
            {
                quit::macos::watch(&handle);
                let clicked = handle.clone();
                crate::notices::watch(move |session| {
                    come_back(&clicked);
                    if let Some(session) = session {
                        let _ = tauri::Emitter::emit(&clicked, "agion://open", session);
                    }
                });
            }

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

            crate::start_work(&handle);

            let discord_state = handle.state::<AppState>().inner().clone();
            tauri::async_runtime::spawn(async move {
                panics::watched(|| crate::discord::watch(discord_state.clone())).await;
            });

            let update_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = update_handle.state::<AppState>().inner().clone();
                panics::watched(|| update::watch(update_handle.clone(), state.clone())).await;
            });

            let watch_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = watch_handle.state::<AppState>().inner().clone();
                panics::watched(|| ui::watch(watch_handle.clone(), state.clone())).await;
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle().clone();
                // Asked for in the settings, and a task or a phone may ask
                // for work: the window goes, Agion stays.
                if stays_alive(app.state::<AppState>().inner()) {
                    api.prevent_close();
                    go_to_background(&app);
                    return;
                }
                if !quit::may_quit(&app) {
                    api.prevent_close();
                    return;
                }
                tauri::async_runtime::spawn(async move {
                    app.state::<AppState>().shutdown().await;
                });
            }
        })
        .invoke_handler(crate::commands())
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
