//! System notifications of macOS, sent and listened to directly. The plugin looks
//! twice a second whether each one is still on screen, for as long as nobody
//! dismisses it; here the system says when one is clicked, and nothing runs before.

// Deprecated, but what the plugin uses too: its successor asks for a permission first.
#![allow(deprecated)]

use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread};
use objc2_foundation::{
    ns_string, NSDictionary, NSString, NSUserNotification, NSUserNotificationActivationType,
    NSUserNotificationCenter, NSUserNotificationCenterDelegate,
};

type Opened = Box<dyn Fn(Option<String>) + Send + Sync>;
/// Set only once the system gave its notification centre.
static OPENED: OnceLock<Opened> = OnceLock::new();

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one holds nothing.
    #[unsafe(super(NSObject))]
    #[name = "AgionNotices"]
    struct Notices;

    unsafe impl NSObjectProtocol for Notices {}

    unsafe impl NSUserNotificationCenterDelegate for Notices {
        #[unsafe(method(userNotificationCenter:didActivateNotification:))]
        fn activated(&self, center: &NSUserNotificationCenter, notice: &NSUserNotification) {
            // Without a type, it only went away.
            let clicked = notice.activationType() != NSUserNotificationActivationType::None;
            if let (true, Some(opened)) = (clicked, OPENED.get()) {
                opened(session_of(notice));
            }
            center.removeDeliveredNotification(notice);
        }
    }
);

fn center() -> Option<Retained<NSUserNotificationCenter>> {
    let class = AnyClass::get(c"NSUserNotificationCenter")?;
    // SAFETY: a plain getter. It answers nil to a program that is not in an app
    // bundle (`tauri dev`), which the generated binding does not expect.
    unsafe { msg_send![class, defaultUserNotificationCenter] }
}

fn notice(title: &str, body: &str, session: Option<&str>) -> Retained<NSUserNotification> {
    let notice = NSUserNotification::new();
    notice.setTitle(Some(&NSString::from_str(title)));
    notice.setInformativeText(Some(&NSString::from_str(body)));
    notice.setHasActionButton(false);
    if let Some(session) = session {
        let session: Retained<AnyObject> = NSString::from_str(session).into();
        let info = NSDictionary::from_retained_objects(&[ns_string!("session")], &[session]);
        // SAFETY: strings only, which the system can keep.
        unsafe { notice.setUserInfo(Some(&info)) };
    }
    notice
}

fn session_of(notice: &NSUserNotification) -> Option<String> {
    let session = notice.userInfo()?.objectForKey(ns_string!("session"))?;
    Some(session.downcast_ref::<NSString>()?.to_string())
}

/// To call once, on the main thread. `opened` receives the conversation of each
/// notification clicked.
pub fn watch(opened: impl Fn(Option<String>) + Send + Sync + 'static) {
    let Some(center) = center() else { return };
    if OPENED.set(Box::new(opened)).is_err() {
        return;
    }
    // SAFETY: the plain initialiser of NSObject.
    let delegate: Retained<Notices> = unsafe { msg_send![Notices::alloc(), init] };
    // SAFETY: the centre does not hold its delegate: this one is never freed.
    unsafe { center.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    std::mem::forget(delegate);
}

/// Whether notifications can go this way. Otherwise the plugin sends them.
pub fn ready() -> bool {
    OPENED.get().is_some()
}

/// To call on the main thread.
pub fn send(title: &str, body: &str, session: Option<&str>) {
    if let Some(center) = center() {
        center.deliverNotification(&notice(title, body, session));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_carries_its_conversation() {
        let sent = notice("Site perso", "Réponse prête.", Some("a-1"));
        assert_eq!(sent.title().unwrap().to_string(), "Site perso");
        assert_eq!(
            sent.informativeText().unwrap().to_string(),
            "Réponse prête."
        );
        assert_eq!(session_of(&sent).as_deref(), Some("a-1"));
        assert_eq!(session_of(&notice("Agion", "Texte", None)), None);
    }
}
