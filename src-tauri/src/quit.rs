//! Quitting while conversations are at work: Agion asks first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::AppHandle;
use tauri::{Emitter, Manager};

use crate::state::AppState;

/// Asked again after this long, the question still open: Agion quits. It is
/// the way out of an interface that does not answer; sooner, it is a key held.
const INSIST: Duration = Duration::from_secs(1);
/// Checks in a row, one per second, that must find nobody at work: a run that
/// ends can start another one, and gives its unread messages to the composer.
const QUIET: u32 = 3;

#[derive(Default)]
pub struct Quit {
    /// Since when the question is on screen.
    asked: Mutex<Option<Instant>>,
    /// Quit once every conversation is done.
    waiting: AtomicBool,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Now,
    WhenDone,
    Cancel,
}

/// Whether Agion can quit at once. Otherwise the question has to be on screen.
fn decide(running: usize, asked: &mut Option<Instant>, now: Instant) -> bool {
    running == 0 || now.duration_since(*asked.get_or_insert(now)) > INSIST
}

/// Whether Agion can quit at once. If conversations are at work, shows the
/// window with the question and answers no.
pub fn may_quit(app: &AppHandle) -> bool {
    // Never waits, this is the main thread. Held for long, an update is being
    // installed, which only starts with nobody at work.
    let state = app.state::<AppState>();
    let count = (0..10).find_map(|_| match state.running.try_lock() {
        Ok(running) => Some(running.len()),
        Err(_) => {
            std::thread::sleep(Duration::from_millis(10));
            None
        }
    });
    let count = count.unwrap_or(0);
    let quit = app.state::<Quit>();
    let mut asked = quit.asked.lock().unwrap_or_else(|e| e.into_inner());
    if decide(count, &mut asked, Instant::now()) {
        return true;
    }
    crate::desktop::come_back(app);
    let _ = app.emit("agion://quit", count);
    false
}

/// What was answered to the question.
#[tauri::command]
pub fn answer_quit(app: AppHandle, answer: Answer) {
    let quit = app.state::<Quit>();
    *quit.asked.lock().unwrap_or_else(|e| e.into_inner()) = None;
    match answer {
        Answer::Now => app.exit(0),
        Answer::Cancel => quit.waiting.store(false, Ordering::SeqCst),
        Answer::WhenDone => {
            if !quit.waiting.swap(true, Ordering::SeqCst) {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { quit_when_done(app).await });
            }
        }
    }
}

async fn quit_when_done(app: AppHandle) {
    let mut quiet = 0;
    while quiet < QUIET {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if !app.state::<Quit>().waiting.load(Ordering::SeqCst) {
            return;
        }
        let idle = app.state::<AppState>().running.lock().await.is_empty();
        quiet = if idle { quiet + 1 } else { 0 };
    }
    app.exit(0);
}

/// Cmd+Q, the menu and the Dock all end in `terminate:`, which asks the
/// delegate of the app first. The one of tao does not answer: this adds it.
#[cfg(target_os = "macos")]
pub mod macos {
    use std::sync::OnceLock;

    use crate::AppHandle;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{class, ffi, msg_send, sel};

    static APP: OnceLock<AppHandle> = OnceLock::new();

    /// NSTerminateCancel and NSTerminateNow.
    const CANCEL: usize = 0;
    const NOW: usize = 1;
    /// `why?`: the reason the system gives when it is the one asking to quit.
    const REASON: u32 = u32::from_be_bytes(*b"why?");
    /// `quia`: every app is quit, without a logout or a shutdown.
    const QUIT_ALL: u32 = u32::from_be_bytes(*b"quia");

    /// To call once, on the main thread.
    pub fn watch(app: &AppHandle) {
        if APP.set(app.clone()).is_err() {
            return;
        }
        // SAFETY: on the main thread, with the app of tao running. The method
        // has the signature its type string gives: NSUInteger (id, SEL, id).
        unsafe {
            let shared: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![shared, delegate];
            let Some(object) = delegate.as_ref() else {
                return;
            };
            let method: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize =
                should_terminate;
            let added = ffi::class_addMethod(
                object.class() as *const AnyClass as *mut AnyClass,
                sel!(applicationShouldTerminate:),
                std::mem::transmute::<
                    extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize,
                    Imp,
                >(method),
                c"Q@:@".as_ptr(),
            );
            if !added.as_bool() {
                crate::note!("confirmation avant de quitter indisponible");
                return;
            }
            // The app notes what its delegate answers to when it is given.
            let _: () = msg_send![shared, setDelegate: delegate];
        }
    }

    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        // A logout or a shutdown is never held back.
        if by_the_system() || APP.get().is_none_or(super::may_quit) {
            NOW
        } else {
            CANCEL
        }
    }

    fn by_the_system() -> bool {
        // SAFETY: plain getters, on the main thread; each may answer nil,
        // and a message to nil answers zero.
        unsafe {
            let manager: *mut AnyObject =
                msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
            let event: *mut AnyObject = msg_send![manager, currentAppleEvent];
            if event.is_null() {
                return false;
            }
            let reason: *mut AnyObject = msg_send![event, attributeDescriptorForKeyword: REASON];
            if reason.is_null() {
                return false;
            }
            let code: u32 = msg_send![reason, typeCodeValue];
            code != QUIT_ALL
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quits_at_once_only_when_nobody_works_or_when_asked_again() {
        let start = Instant::now();
        let mut asked = None;
        assert!(decide(0, &mut asked, start));
        assert_eq!(asked, None, "no question was shown");

        assert!(!decide(2, &mut asked, start));
        // Cmd+Q held down is not a second request.
        assert!(!decide(2, &mut asked, start + Duration::from_millis(400)));
        assert!(decide(2, &mut asked, start + Duration::from_secs(2)));

        // Answered: the next request asks again.
        asked = None;
        assert!(!decide(1, &mut asked, start + Duration::from_secs(60)));
    }
}
