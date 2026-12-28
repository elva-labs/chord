//! Where the core's news goes.
//!
//! The core does not know whether a window or a socket is listening. Events
//! that mean something changed (a session ended, the tree moved, a hook
//! fired) go through a [`Sink`]; a pty's bytes go straight to the [`Output`]
//! its spawner handed over, since that is a stream and not news.

use std::sync::Arc;

pub use chord_link::protocol::Output;

/// The connection that made a gesture and the time its reply expires.
/// A named desktop can reclaim a missed reply after reconnecting.
#[derive(Clone)]
pub struct PluginOrigin {
    pub connection: crate::hub::ClientId,
    pub client: String,
    pub until: std::time::Instant,
}

/// Named events with a JSON payload, the shape the window listens to.
pub trait Sink: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: serde_json::Value);

    /// The hub needs to distinguish quiet during a requested hangup from a turn end.
    fn pty_stop_flag(&self, _id: &str, _flag: &Arc<std::sync::atomic::AtomicBool>) {}

    /// A reply to a gesture goes back over its own connection. A window
    /// listening directly to the core takes only its own replies.
    fn plugin_reply(&self, origin: Option<&PluginOrigin>, event: &str, payload: serde_json::Value) {
        if origin.is_none() {
            self.emit(event, payload);
        }
    }

    /// The window takes the full event. A hub can also serve a phone's view.
    fn held(
        &self,
        changes: &crate::sessions_held::Changes,
        _phone: &crate::sessions_held::Changes,
    ) {
        self.emit(
            crate::sessions_held::SESSIONS_HELD,
            serde_json::json!(changes),
        );
    }
}

/// Events to two sinks, each hearing all of them: on a desktop that lets
/// other machines open it, the window and the hub those machines hear the
/// core from.
pub struct Both {
    pub first: Arc<dyn Sink>,
    pub second: Arc<dyn Sink>,
}

impl Sink for Both {
    fn pty_stop_flag(&self, id: &str, flag: &Arc<std::sync::atomic::AtomicBool>) {
        self.first.pty_stop_flag(id, flag);
        self.second.pty_stop_flag(id, flag);
    }

    fn plugin_reply(&self, origin: Option<&PluginOrigin>, event: &str, payload: serde_json::Value) {
        self.first.plugin_reply(origin, event, payload.clone());
        self.second.plugin_reply(origin, event, payload);
    }

    fn held(&self, changes: &crate::sessions_held::Changes, phone: &crate::sessions_held::Changes) {
        self.first.held(changes, phone);
        self.second.held(changes, phone);
    }

    fn emit(&self, event: &str, payload: serde_json::Value) {
        self.first.emit(event, payload.clone());
        self.second.emit(event, payload);
    }
}

/// Serializes and emits, dropping a payload that will not serialize: none
/// of them can, and an event is not worth a panic.
pub fn emit<T: serde::Serialize>(sink: &Arc<dyn Sink>, event: &str, payload: &T) {
    if let Ok(value) = serde_json::to_value(payload) {
        sink.emit(event, value);
    }
}

/// Whether `event` tells of its machine itself, as its settings, its look
/// and its Chord account are: a window follows these from the machine it
/// runs on only, and drops them when a machine it reaches says them.
pub fn of_its_machine(event: &str) -> bool {
    if [
        crate::settings::SETTINGS_CHANGED,
        crate::settings::SETTINGS_MISSING,
        crate::styles::USER_STYLES_CHANGED,
        "phone_project_opened",
    ]
    .contains(&event)
    {
        return true;
    }
    // A build with no account of its own (the musl daemon) has no
    // account event to drop.
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    if event == crate::account_here::ACCOUNT_CHANGED {
        return true;
    }
    false
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::cell::Cell;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// Where a test's waits for a session's events have got to. A wait
    /// looks only at events told after the one the last wait matched, so it
    /// cannot take an event that came before what the test did since, or
    /// miss a state that came and went before it looked.
    #[derive(Default)]
    pub struct Waits {
        /// How many of the events the waits have gone past.
        past: Cell<usize>,
    }

    impl Waits {
        /// Waits for an event past the last match, and hands back every
        /// event from the start up to and with it.
        pub fn until(
            &self,
            events: impl Fn() -> Vec<serde_json::Value>,
            what: impl Fn(&serde_json::Value) -> bool,
        ) -> Vec<serde_json::Value> {
            self.within(&events, what, Duration::from_secs(120))
                .unwrap_or_else(|| panic!("never came; the session said {:#?}", events()))
        }

        /// The same, for no longer than `patience`: None where the event
        /// did not come by then.
        pub fn within(
            &self,
            events: impl Fn() -> Vec<serde_json::Value>,
            what: impl Fn(&serde_json::Value) -> bool,
            patience: Duration,
        ) -> Option<Vec<serde_json::Value>> {
            let deadline = Instant::now() + patience;
            loop {
                let events = events();
                let from = self.past.get();
                if let Some(at) = events[from..].iter().position(&what) {
                    let at = from + at;
                    self.past.set(at + 1);
                    return Some(events[..=at].to_vec());
                }
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Keeps what was emitted, for tests to look at.
    #[derive(Default)]
    pub struct Recorder {
        pub events: Mutex<Vec<(String, serde_json::Value)>>,
    }

    impl Sink for Recorder {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events
                .lock()
                .expect("recorder lock")
                .push((event.to_string(), payload));
        }
    }

    #[test]
    fn both_sinks_hear_every_event() {
        let (window, hub) = (Arc::new(Recorder::default()), Arc::new(Recorder::default()));
        let both = Both {
            first: window.clone(),
            second: hub.clone(),
        };
        both.emit("session_ended", serde_json::json!({ "id": "p-1" }));
        for heard in [&window, &hub] {
            let events = heard.events.lock().unwrap();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].0, "session_ended");
            assert_eq!(events[0].1["id"], "p-1");
        }
    }

    #[test]
    fn a_machines_own_settings_look_and_account_stay_on_it() {
        for event in [
            "settings_changed",
            "settings_missing",
            "user_styles_changed",
            "account_changed",
            "phone_project_opened",
        ] {
            assert!(of_its_machine(event), "{event}");
        }
        for event in ["session_ended", "git_changed", "integrated_event"] {
            assert!(!of_its_machine(event), "{event}");
        }
    }
}
