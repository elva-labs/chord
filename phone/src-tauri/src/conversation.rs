//! What the page asks of the conversation it follows.
//!
//! The page follows one session at a time, by its machine and token, and
//! asks the machine only of that session. It names a method and what is
//! its own to give, such as the text of a message; the session's run, its
//! token and where its history is kept come from the session's row as the
//! machine told it, never from the page. So the page reads no other
//! conversation and acts on no other session, and every method is one of
//! the phone's.
//!
//! A session that runs no process is started again from its conversation
//! with `sessions_held_resume`, one start at a time: the watch refuses a
//! second while the first is under way, and the machine refuses one for a
//! session that runs.

use serde_json::{json, Map, Value};

use crate::edge::Failure;
use crate::sessions::held::HeldRow;
use crate::sessions::machine::Machine;
use crate::sessions::watch::{Followed, Watch};

/// The methods on the session's run, and what of the page's they take.
const ON_THE_RUN: &[(&str, &[&str])] = &[
    ("integrated_snapshot", &[]),
    ("integrated_send", &["message", "text", "images"]),
    ("integrated_send_now", &[]),
    ("integrated_withdraw", &["message"]),
    ("integrated_configure", &["model", "effort"]),
];

/// What the page is told when it asks for a run the session does not have.
pub const NOT_RUNNING: &str = "The session is not running.";

/// What the page is told when its session's machine is not open.
pub const AWAY: &str = "The machine is not reachable.";

/// The params of `method` for the session followed, from the page's
/// `given`, the session's `row` and the run followed.
pub fn shape(
    method: &str,
    given: &Value,
    followed: &Followed,
    row: Option<&HeldRow>,
) -> Result<Value, Failure> {
    let taken = |keys: &[&str]| -> Map<String, Value> {
        keys.iter()
            .filter_map(|key| Some((key.to_string(), given.get(*key)?.clone())))
            .collect()
    };
    if let Some((_, keys)) = ON_THE_RUN.iter().find(|(name, _)| *name == method) {
        let run = followed
            .run
            .as_deref()
            .ok_or_else(|| Failure::new(NOT_RUNNING))?;
        let mut params = taken(keys);
        params.insert("id".into(), json!(run));
        return Ok(Value::Object(params));
    }
    let row = row.ok_or_else(|| Failure::new(AWAY))?;
    match method {
        "integrated_history" | "history_images" => {
            let conversation = row
                .conversation
                .as_deref()
                .ok_or_else(|| Failure::new("The session has no conversation to read."))?;
            let mut params = json!({
                "agent": row.harness,
                "project": row.project,
                "cwd": row.cwd,
                "session": conversation,
                "account": row.harness_account,
            });
            if method == "integrated_history" {
                params["imagesApart"] = json!(true);
            } else {
                let refs = given["refs"]
                    .as_array()
                    .filter(|refs| refs.iter().all(Value::is_string))
                    .ok_or_else(|| Failure::new("No images were asked for."))?;
                params["refs"] = Value::Array(refs.clone());
            }
            Ok(params)
        }
        "sessions_held_read" => {
            let turn = given["turn"].as_u64();
            Ok(json!({ "token": row.token, "turn": turn }))
        }
        "sessions_held_resume" => Ok(json!({ "token": row.token })),
        _ => Err(Failure::new(format!("The phone does not ask {method}."))),
    }
}

/// Asks `machine` `method` of the session `watch` follows.
pub fn call(
    watch: &Watch,
    machine: Option<&Machine>,
    method: &str,
    given: &Value,
) -> Result<Value, Failure> {
    let followed = watch
        .followed()
        .ok_or_else(|| Failure::new("No conversation is open."))?;
    let machine = machine.ok_or_else(|| Failure::new(AWAY))?;
    let rows = machine.rows().unwrap_or_default();
    let row = rows.iter().find(|row| row.token == followed.token);
    let params = shape(method, given, &followed, row)?;
    if method != "sessions_held_resume" {
        return machine.call(method, params).map_err(Failure::new);
    }
    if row.is_some_and(|row| row.run.is_some()) || followed.run.is_some() {
        return Err(Failure::new("The session runs already."));
    }
    if !watch.resuming(&followed.machine, &followed.token) {
        return Err(Failure::new("The session is being started already."));
    }
    let started = machine.call(method, params);
    let run = started
        .as_ref()
        .ok()
        .and_then(|started| started["id"].as_str());
    watch.resumed(run);
    started.map_err(Failure::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::machine::tests::{hello_ok, FarEnd};
    use crate::sessions::machine::{unheard, Said};
    use std::sync::{Arc, Mutex};

    fn row(run: Option<&str>) -> HeldRow {
        serde_json::from_value(json!({
            "token": "t-1", "project": "/work/chord", "harness": "claude",
            "conversation": "c-1", "harnessAccount": "Work", "cwd": "/work/chord/app",
            "run": run,
        }))
        .unwrap()
    }

    fn followed(run: Option<&str>) -> Followed {
        Followed {
            machine: "studio".into(),
            token: "t-1".into(),
            run: run.map(str::to_string),
        }
    }

    #[test]
    fn a_method_on_the_run_takes_the_followed_run_and_only_what_is_the_page_s() {
        let given = json!({ "id": "int-9", "message": "m-1", "text": "hi", "images": [], "answering": ["q"] });
        assert_eq!(
            shape(
                "integrated_send",
                &given,
                &followed(Some("int-1")),
                Some(&row(Some("int-1")))
            ),
            Ok(json!({ "id": "int-1", "message": "m-1", "text": "hi", "images": [] }))
        );
        assert_eq!(
            shape(
                "integrated_configure",
                &json!({ "model": "opus", "mode": "bypassPermissions" }),
                &followed(Some("int-1")),
                None
            ),
            Ok(json!({ "id": "int-1", "model": "opus" }))
        );
        assert_eq!(
            shape("integrated_snapshot", &json!({}), &followed(None), None),
            Err(Failure::new(NOT_RUNNING))
        );
    }

    #[test]
    fn the_history_is_read_where_the_row_says_it_is_kept() {
        let given = json!({ "project": "/etc", "session": "someone-else's", "refs": ["i-1"] });
        assert_eq!(
            shape("history_images", &given, &followed(None), Some(&row(None))),
            Ok(json!({
                "agent": "claude", "project": "/work/chord", "cwd": "/work/chord/app",
                "session": "c-1", "account": "Work", "refs": ["i-1"],
            }))
        );
        assert_eq!(
            shape(
                "integrated_history",
                &given,
                &followed(None),
                Some(&row(None))
            )
            .unwrap()["imagesApart"],
            true
        );
        assert!(shape(
            "history_images",
            &json!({ "refs": [1] }),
            &followed(None),
            Some(&row(None))
        )
        .is_err());
    }

    #[test]
    fn no_other_method_is_asked() {
        for method in [
            "integrated_start",
            "pty_write",
            "read_file",
            "sessions_held",
            "hello",
        ] {
            assert!(shape(
                method,
                &json!({}),
                &followed(Some("int-1")),
                Some(&row(Some("int-1")))
            )
            .is_err());
        }
    }

    /// A machine whose row of `t-1` runs `run`, which starts it again as
    /// `int-2`, and the methods it was asked.
    fn machine(run: Option<&'static str>) -> (Arc<Machine>, FarEnd) {
        let (carried, far) = FarEnd::start(Box::new(move |method, _| match method {
            "hello" => hello_ok(),
            "sessions_held" => Ok(
                json!({ "rows": [{ "token": "t-1", "project": "/p", "harness": "claude", "conversation": "c-1", "run": run }] }),
            ),
            "sessions_held_resume" => Ok(json!({ "id": "int-2" })),
            "integrated_send" => Ok(Value::Null),
            _ => Err("no".into()),
        }));
        let machine = Machine::open(carried, "Pixel 9", Arc::new(|_| {}), unheard()).unwrap();
        (machine, far)
    }

    #[test]
    fn a_session_that_runs_nothing_is_started_again_once_and_its_run_followed() {
        let (machine, far) = machine(None);
        let watch = Watch::default();
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&told);
        watch.emit_with(Arc::new(move |item| {
            into.lock().unwrap().push(item.clone())
        }));
        watch.follow("studio", "t-1", None);
        assert_eq!(
            call(
                &watch,
                Some(&machine),
                "integrated_send",
                &json!({ "text": "hi" })
            ),
            Err(Failure::new(NOT_RUNNING))
        );
        let started = call(&watch, Some(&machine), "sessions_held_resume", &json!({})).unwrap();
        assert_eq!(started["id"], "int-2");
        assert_eq!(watch.followed().unwrap().run.as_deref(), Some("int-2"));
        assert_eq!(
            call(&watch, Some(&machine), "sessions_held_resume", &json!({})),
            Err(Failure::new("The session runs already."))
        );
        call(
            &watch,
            Some(&machine),
            "integrated_send",
            &json!({ "message": "m", "text": "hi" }),
        )
        .unwrap();
        assert_eq!(
            far.calls.lock().unwrap()[2..],
            ["sessions_held_resume", "integrated_send"]
        );
        assert_eq!(far.params.lock().unwrap()[2], json!({ "token": "t-1" }));
        assert_eq!(far.params.lock().unwrap()[3]["id"], "int-2");
        watch.heard(
            "studio",
            Said::Event(json!({ "id": "int-2", "type": "ready" })),
        );
        assert_eq!(told.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_session_its_row_says_runs_is_not_started_again() {
        let (machine, far) = machine(Some("int-1"));
        let watch = Watch::default();
        watch.follow("studio", "t-1", None);
        assert_eq!(
            call(&watch, Some(&machine), "sessions_held_resume", &json!({})),
            Err(Failure::new("The session runs already."))
        );
        assert!(!far
            .calls
            .lock()
            .unwrap()
            .contains(&"sessions_held_resume".to_string()));
    }

    #[test]
    fn nothing_is_asked_with_no_conversation_open_or_the_machine_away() {
        let (machine, _far) = machine(None);
        let watch = Watch::default();
        assert!(call(&watch, Some(&machine), "integrated_snapshot", &json!({})).is_err());
        watch.follow("studio", "t-1", Some("int-1".into()));
        assert_eq!(
            call(&watch, None, "integrated_snapshot", &json!({})),
            Err(Failure::new(AWAY))
        );
    }
}
