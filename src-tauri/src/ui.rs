//! Veille de l'interface : quand la WebView cesse de répondre (plantage,
//! mémoire épuisée, pilote graphique), la fenêtre est rechargée. Les runs,
//! eux, vivent ici : ils continuent pendant ce temps, et l'interface les
//! retrouve en se reconnectant à l'état du backend.

use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::AppHandle;
use tauri::Manager;

use crate::state::AppState;

/// Without news for this long, the webview is reloaded.
const SILENCE_MS: u64 = 15_000;
/// How often the watch looks.
const EVERY: Duration = Duration::from_secs(5);

/// Watches the interface: a webview that crashed or was killed stops calling
/// `ui_seen`. The window is then reloaded, and the interface reads the state
/// back from here: the runs kept going.
pub async fn watch(app: AppHandle, state: AppState) {
    loop {
        tokio::time::sleep(EVERY).await;
        let Some(window) = app.get_webview_window("main") else {
            continue;
        };
        // Hidden in the tray, the webview slows its timers: not a crash.
        if !window.is_visible().unwrap_or(true) {
            state
                .seen
                .store(crate::sessions::now_ms() as u64, Ordering::Relaxed);
            continue;
        }
        let now = crate::sessions::now_ms() as u64;
        let seen = state.seen.load(Ordering::Relaxed);
        if now.saturating_sub(seen) > SILENCE_MS {
            crate::note!("l'interface ne répond plus, rechargement de la fenêtre");
            // Set before reloading: a webview that cannot come back is not
            // reloaded in a loop every five seconds.
            state.seen.store(now, Ordering::Relaxed);
            let _ = window.reload();
        }
    }
}
