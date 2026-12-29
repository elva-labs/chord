//! The system's notifications.
//!
//! The window names each notification it sends. On macOS, run from the
//! app's bundle, the name goes with the notification: one sent again under
//! the same name takes the place of the one before, a click on one brings
//! the window forward and tells the window its name, and the window takes
//! one away by its name once what it said is over. A notification never
//! shows as a banner while the window is the one in front, and those an
//! earlier run left are taken away at launch, since no question of that
//! run is still open. The app connects to the notification centre at
//! launch only then, and otherwise with its first notification, which is
//! when macOS asks a new user whether to allow them. Elsewhere, and in a
//! build run outside a bundle, a notification goes through the
//! notification plugin and is left as the system leaves it.

use tauri::AppHandle;

/// Readies the notifications at launch: on macOS, run from the bundle,
/// those an earlier run left in the system's list are taken away, and the
/// app hears a click on one from then on.
pub fn install(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    if mac::bundled() {
        mac::callback(|| mac::install(app));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// Shows a notification under the window's name for it.
#[tauri::command]
pub fn notice_show(app: AppHandle, id: String, title: String, body: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if mac::bundled() {
        let handle = app.clone();
        return app
            .run_on_main_thread(move || mac::callback(|| mac::show(&handle, &id, &title, &body)))
            .map_err(|error| error.to_string());
    }
    let _ = id;
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|error| error.to_string())
}

/// Takes the notification of that name away from the system's list, where
/// the system lets the app do so.
#[tauri::command]
pub fn notice_clear(app: AppHandle, id: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if mac::bundled() {
        return app
            .run_on_main_thread(move || mac::callback(|| mac::clear(&id)))
            .map_err(|error| error.to_string());
    }
    let _ = (app, id);
    Ok(())
}

/// The notification centre of AppKit, which takes a notification's name as
/// its identifier and tells a delegate of a click. It needs the app's own
/// bundle; a build run outside one has none.
#[cfg(target_os = "macos")]
#[allow(deprecated)]
mod mac {
    use std::cell::OnceCell;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::OnceLock;

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{
        define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
    };
    use objc2_app_kit::NSWindow;
    use objc2_foundation::{
        NSArray, NSBundle, NSObject, NSObjectProtocol, NSString, NSUserDefaults,
        NSUserNotification, NSUserNotificationCenter, NSUserNotificationCenterDelegate,
    };
    use tauri::{AppHandle, Emitter};

    /// The event that tells the window which notification was clicked.
    const CLICKED: &str = "notice_clicked";

    /// Neither the main loop nor an Objective-C delegate can unwind through
    /// its caller. A failed presentation decision leaves the banner hidden.
    pub(super) fn callback<T: Default>(action: impl FnOnce() -> T) -> T {
        catch_unwind(AssertUnwindSafe(action)).unwrap_or_default()
    }

    define_class!(
        /// Hears a click on one of the app's notifications, and says
        /// whether one is shown as a banner.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "WorkbenchNoticeDelegate"]
        #[ivars = AppHandle]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl NSUserNotificationCenterDelegate for Delegate {
            #[unsafe(method(userNotificationCenter:didActivateNotification:))]
            fn did_activate(
                &self,
                centre: Option<&NSUserNotificationCenter>,
                notification: Option<&NSUserNotification>,
            ) {
                callback(|| {
                    let Some(notification) = notification else {
                        return;
                    };
                    if let Some(centre) = centre {
                        centre.removeDeliveredNotification(notification);
                    }
                    let app = self.ivars();
                    if crate::ending::under_way(app) {
                        return;
                    }
                    if let Some(window) = crate::welcome::main_window(app) {
                        let _ = window.unminimize();
                        let _ = window.show();
                        let _ = window.set_focus();
                    }
                    if let Some(id) = notification.identifier() {
                        let _ = app.emit_to("main", CLICKED, id.to_string());
                    }
                });
            }

            /// A banner only while the window is not the one in front: not
            /// key, or put away in the Dock or hidden. In front, the
            /// window already says what the notification would.
            #[unsafe(method(userNotificationCenter:shouldPresentNotification:))]
            fn should_present(
                &self,
                _centre: Option<&NSUserNotificationCenter>,
                _notification: Option<&NSUserNotification>,
            ) -> bool {
                callback(|| !in_front(self.ivars()))
            }
        }
    );

    thread_local! {
        /// The delegate, kept for as long as the app runs: the centre holds
        /// it unretained.
        static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
    }

    /// Whether the app runs from its bundle, decided once: the notification
    /// plugin, used outside one, makes the bundle seem to be another app's.
    pub fn bundled() -> bool {
        static BUNDLED: OnceLock<bool> = OnceLock::new();
        *BUNDLED
            .get_or_init(|| !tauri::is_dev() && NSBundle::mainBundle().bundleIdentifier().is_some())
    }

    /// Whether the main window is the one the user is in: key, shown and
    /// not in the Dock.
    fn in_front(app: &AppHandle) -> bool {
        let Some(window) = crate::welcome::main_window(app) else {
            return false;
        };
        let Ok(ptr) = window.ns_window() else {
            return false;
        };
        // Tauri lends the window to this main-thread callback.
        let Some(ns_window) = (unsafe { ptr.cast::<NSWindow>().as_ref() }) else {
            return false;
        };
        ns_window.isKeyWindow() && ns_window.isVisible() && !ns_window.isMiniaturized()
    }

    /// The app's own default that says a run of it delivered a
    /// notification the system may still list.
    const DELIVERED: &str = "WorkbenchNoticesDelivered";

    fn delivered() -> bool {
        NSUserDefaults::standardUserDefaults().boolForKey(&NSString::from_str(DELIVERED))
    }

    fn mark_delivered(delivered: bool) {
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str(DELIVERED);
        if delivered {
            defaults.setBool_forKey(true, &key);
        } else {
            defaults.removeObjectForKey(&key);
        }
    }

    /// Only a run after one that delivered connects at launch: connecting
    /// is what has macOS ask a new user, which belongs with the first
    /// notification.
    pub fn install(app: &AppHandle) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if !delivered() {
            return;
        }
        if let Some(centre) = centre(app, mtm) {
            centre.removeAllDeliveredNotifications();
            mark_delivered(false);
        }
    }

    /// Both the centre and its list can be nil. The generated bindings
    /// require non-null objects for both selectors.
    fn default_centre() -> Option<Retained<NSUserNotificationCenter>> {
        unsafe {
            msg_send![
                NSUserNotificationCenter::class(),
                defaultUserNotificationCenter
            ]
        }
    }

    fn centre(
        app: &AppHandle,
        mtm: MainThreadMarker,
    ) -> Option<Retained<NSUserNotificationCenter>> {
        let centre = default_centre()?;
        DELEGATE
            .try_with(|kept| {
                if kept.get().is_none() {
                    let delegate: Option<Retained<Delegate>> = unsafe {
                        msg_send![super(Delegate::alloc(mtm).set_ivars(app.clone())), init]
                    };
                    kept.set(delegate?).ok()?;
                    // The centre borrows the delegate for the life of the app.
                    let delegate: &Delegate = kept.get()?;
                    unsafe { centre.setDelegate(Some(ProtocolObject::from_ref(delegate))) };
                }
                Some(centre)
            })
            .ok()?
    }

    fn remove(centre: &NSUserNotificationCenter, id: &str) {
        let list: Option<Retained<NSArray<NSUserNotification>>> =
            unsafe { msg_send![centre, deliveredNotifications] };
        remove_matching(list, id, |item| centre.removeDeliveredNotification(item));
    }

    fn remove_matching(
        list: Option<Retained<NSArray<NSUserNotification>>>,
        id: &str,
        mut remove: impl FnMut(&NSUserNotification),
    ) {
        let Some(list) = list else { return };
        let id = NSString::from_str(id);
        // Take a snapshot before removals can change the centre's list.
        for delivered in list.to_vec() {
            if delivered
                .identifier()
                .is_some_and(|named| named.isEqualToString(&id))
            {
                remove(&delivered);
            }
        }
    }

    fn notification(id: &str, title: &str, body: &str) -> Option<Retained<NSUserNotification>> {
        let notification: Option<Retained<NSUserNotification>> =
            unsafe { msg_send![NSUserNotification::class(), new] };
        let notification = notification?;
        notification.setIdentifier(Some(&NSString::from_str(id)));
        notification.setTitle(Some(&NSString::from_str(title)));
        notification.setInformativeText(Some(&NSString::from_str(body)));
        Some(notification)
    }

    pub fn show(app: &AppHandle, id: &str, title: &str, body: &str) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(centre) = centre(app, mtm) else {
            return;
        };
        let Some(notification) = notification(id, title, body) else {
            return;
        };
        remove(&centre, id);
        centre.deliverNotification(&notification);
        mark_delivered(true);
    }

    pub fn clear(id: &str) {
        if let Some(centre) = default_centre() {
            remove(&centre, id);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_missing_or_empty_list_has_nothing_to_remove() {
            for list in [None, Some(NSArray::new())] {
                remove_matching(list, "session", |_| panic!("unexpected removal"));
            }
        }

        #[test]
        fn a_notification_keeps_its_identifier_title_and_body_before_delivery() {
            let item = notification("session", "Project", "Ready").unwrap();
            assert_eq!(item.identifier().unwrap().to_string(), "session");
            assert_eq!(item.title().unwrap().to_string(), "Project");
            assert_eq!(item.informativeText().unwrap().to_string(), "Ready");
        }

        #[test]
        fn only_notifications_with_the_requested_identifier_are_removed() {
            let first = notification("session", "Project", "First").unwrap();
            let second = notification("session", "Project", "Second").unwrap();
            let other = notification("session-2", "Project", "Other").unwrap();
            let unnamed = NSUserNotification::new();
            let list = NSArray::from_slice(&[&*first, &*unnamed, &*other, &*second]);
            let mut removed = Vec::new();
            remove_matching(Some(list), "session", |item| {
                removed.push(std::ptr::from_ref(item));
            });
            assert_eq!(
                removed,
                [Retained::as_ptr(&first), Retained::as_ptr(&second)]
            );
        }

        #[test]
        fn a_panicking_callback_does_not_unwind_into_the_main_loop() {
            assert!(callback(|| true));
            assert!(!callback(|| -> bool { panic!("presentation failed") }));
            callback::<()>(|| panic!("activation failed"));
        }
    }
}
