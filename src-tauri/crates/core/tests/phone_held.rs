//! Exercise the desktop dispatcher and the phone's actual snapshot and event reader together.
#[path = "../../../../phone/src-tauri/src/sessions/held.rs"]
mod phone;

use chord_core::{api::Core, events::Sink, protocol::dispatch, scratch::Scratch};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Updates(Mutex<Vec<Value>>);

impl Sink for Updates {
    fn emit(&self, name: &str, payload: Value) {
        if name == phone::SESSIONS_HELD {
            self.0.lock().unwrap().push(payload);
        }
    }
}

#[test]
fn reading_a_finished_child_keeps_it_addressable_on_the_phone_until_it_leaves() {
    let home = Scratch::new("held-phone");
    let updates = Arc::new(Updates::default());
    let core = Core::in_home(updates.clone(), home.path().to_path_buf());
    let ask = |method, params| dispatch(&core, method, params, |_| unreachable!()).unwrap();
    core.sessions_held_here(vec![serde_json::from_value(json!({
        "token":"kid", "project":"/work", "starter":"away", "unread":true,
        "harness":"claude-code", "conversation":"history", "lastTurn":42,
        "harnessAccount":"Work", "cwd":"/work/tree", "running":false
    }))
    .unwrap()]);
    let snapshot = || phone::answered(&ask("sessions_held", Value::Null));
    let mut held = snapshot();
    assert!(held[0].unread);
    updates.0.lock().unwrap().clear();
    ask("sessions_held_read", json!({"token":"kid", "turn":42}));
    core.tell_sessions_held();
    for event in updates.0.lock().unwrap().drain(..) {
        assert_eq!(event["gone"], json!([]));
        assert_eq!(event["rows"][0]["seenTurn"], 42);
        phone::Changes::read(&event).apply(&mut held);
    }
    // A notification arriving after the read starts with a fresh snapshot.
    assert_eq!(held, snapshot());
    let kid = held.iter().find(|row| row.token == "kid").unwrap();
    assert!(!kid.unread);
    assert_eq!(kid.starter.as_deref(), Some("away"));
    assert_eq!(kid.conversation.as_deref(), Some("history"));
    assert_eq!(kid.harness_account.as_deref(), Some("Work"));
    assert_eq!(kid.cwd.as_deref(), Some("/work/tree"));
    core.sessions_held_here(vec![]);
    for event in updates.0.lock().unwrap().drain(..) {
        phone::Changes::read(&event).apply(&mut held);
    }
    assert!(held.is_empty());
}
