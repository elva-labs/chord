//! What the page asks of the conversation it follows.
//!
//! The page follows one session at a time, by its machine and token, and
//! names that session with every call. A call that names another is
//! refused, except a message and the start it needs to a session the page
//! followed before or whose destination the phone’s own list names, taking
//! that message back, and the snapshot and history used to check delivery:
//! a message goes to the session it was written to, also
//! once the page has left it. Besides the session, the page names a method
//! and what is its own to give, such as the text of a message; the
//! session's run and where its history is kept come from the session's row
//! as the machine told it, never from the page. So the page reads no other
//! conversation, and every method is one of the phone's.
//!
//! Nothing is asked over a connection before its rows have said which run
//! each session has: a machine that restarted names its runs anew, and the
//! run a session had before may be another's.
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
    ("integrated_stop_command", &["command"]),
    (
        "integrated_send",
        &[
            "message",
            "text",
            "userRequest",
            "images",
            "written",
            "signed",
            "after",
        ],
    ),
    ("integrated_send_now", &[]),
    ("integrated_withdraw", &["message", "signed"]),
    ("integrated_configure", &["model", "effort", "mode"]),
    ("integrated_compact", &[]),
    (
        "integrated_answer",
        &["request", "choice", "message", "mark", "answer", "signed"],
    ),
    (
        "integrated_reply",
        &["request", "answers", "mark", "answer", "signed"],
    ),
    ("integrated_interrupt", &[]),
];

/// The methods that act on what the page shows of one run, which name that
/// run: an answer to a request, and a stop. A run the session went on to
/// since may ask under the same name, and has a turn of its own.
const OF_THE_RUN_SHOWN: &[&str] = &[
    "integrated_answer",
    "integrated_reply",
    "integrated_interrupt",
    "integrated_stop_command",
];

/// What the page is told when it names a run the session left.
pub const ANOTHER_RUN: &str = "The session has started again since.";

/// What the page is told when it asks for a run the session does not have.
pub const NOT_RUNNING: &str = "The session is not running.";

/// What the page is told when its session's machine is not open.
pub const AWAY: &str = "The machine is not reachable.";

/// What the page is told when it asks of a session it does not follow.
pub const NOT_OPEN: &str = "That conversation is not open.";

/// What the page is told when the machine's Chord passes over the account
/// a history is kept under: it would look in the wrong folder.
pub const UPDATE: &str = "The Chord there is too old to say what was said before in a session that runs under an account of its own. Update it there.";

/// Delivery methods admitted by a prior follow, restored words, or the
/// phone’s own sessions list, without taking the visible follow.
const WRITES: &[&str] = &[
    "integrated_send",
    "sessions_held_resume",
    "integrated_snapshot",
    "integrated_history",
    "integrated_taken",
    "integrated_withdraw",
];

/// Moves when a message was written by `correction`, what the phone's clock
/// is behind the account's, in seconds.
pub fn by_the_accounts_clock(mut given: Value, correction: i64) -> Value {
    if let Some(at) = given["written"].as_u64() {
        given["written"] = json!(at.saturating_add_signed(correction.saturating_mul(1000)));
    }
    given
}

/// What a machine answers of a run it does not have.
const NO_RUN: &str = "no such session";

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
        let run = match followed.run.as_deref() {
            Some(run) => run,
            // A message may wait at the machine for the session's next run.
            None if method == "integrated_withdraw" => "",
            None => return Err(Failure::new(NOT_RUNNING)),
        };
        if OF_THE_RUN_SHOWN.contains(&method) && given["run"].as_str() != Some(run) {
            return Err(Failure::new(ANOTHER_RUN));
        }
        let mut params = taken(keys);
        params.insert("id".into(), json!(run));
        // One the machine never saw is taken back too, of this session.
        if method == "integrated_withdraw" && params.contains_key("signed") {
            params.insert("token".into(), json!(followed.token));
        }
        return Ok(Value::Object(params));
    }
    // Asked also of a machine the session has left, or has just come to.
    if method == "integrated_taken" {
        let messages = given["messages"]
            .as_array()
            .filter(|messages| messages.iter().all(Value::is_string))
            .ok_or_else(|| Failure::new("No messages were asked about."))?;
        return Ok(json!({ "token": followed.token, "messages": messages }));
    }
    let row = row.ok_or_else(|| Failure::new("That session is no longer on the machine."))?;
    match method {
        "phone_command_offers" => Ok(json!({"token": row.token})),
        "phone_command_run" => Ok(json!({
            "token": row.token, "id": given["id"].as_str(),
            "offer": given["offer"].as_str(), "folder": given["folder"].as_str()
        })),
        "phone_approvals" | "phone_approvals_waive" | "phone_approvals_allow_round" => {
            let keys: &[&str] = match method {
                "phone_approvals" => &[],
                "phone_approvals_waive" => &["gate", "seen", "reason"],
                _ => &["gate", "seen"],
            };
            let mut params = taken(keys);
            params.insert("token".into(), json!(row.token));
            Ok(Value::Object(params))
        }
        "phone_browser" => {
            let mut params = taken(&[
                "id", "visit", "width", "height", "dy", "x", "y", "offset", "stop",
            ]);
            params.insert("token".into(), json!(row.token));
            Ok(Value::Object(params))
        }
        "phone_presentations" | "phone_presented_file" => {
            let mut params = if method == "phone_presentations" {
                taken(&["history"])
            } else {
                taken(&[
                    "id",
                    "index",
                    "path",
                    "offset",
                    "knownDigest",
                    "preview",
                    "smallParts",
                    "snapshot",
                ])
            };
            params.insert("token".into(), json!(row.token));
            Ok(Value::Object(params))
        }
        "history_images" if given.get("picture").is_some() => {
            let mut params = taken(&["picture", "offset", "full", "scope"]);
            params.insert("token".into(), json!(row.token));
            Ok(Value::Object(params))
        }
        "integrated_history" | "history_images" => {
            let mut params = if row.history_by_token {
                json!({"heldToken":row.token})
            } else {
                let conversation = row
                    .conversation
                    .as_deref()
                    .ok_or_else(|| Failure::new("The session has no conversation to read."))?;
                json!({
                    "agent": row.harness,
                    "project": row.project,
                    "cwd": row.cwd,
                    "session": conversation,
                    "account": row.harness_account,
                })
            };
            if method == "integrated_history" {
                params["imagesApart"] = json!(true);
                if row.history_by_token {
                    params["can"] = json!([
                        chord_link::protocol::PHONE_PRESENTATIONS,
                        "historyContinuations"
                    ]);
                }
                if let Some(part) = given.get("part") {
                    params["part"] = part.clone();
                }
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

/// The session a call of the page's is of: the machine it is on, by its
/// device, and its token.
#[derive(Debug, Clone, Copy)]
pub struct Of<'a> {
    pub device: &'a str,
    pub token: &'a str,
}

/// Refuses what was given of another life of the daemon, whose run ids
/// begin anew. One too old to say which life it is in refuses nothing.
fn check_instance(instance: Option<&str>, given: &Value) -> Result<(), Failure> {
    if instance.is_some() && given["instance"].as_str() != instance {
        return Err(Failure::new(ANOTHER_RUN));
    }
    Ok(())
}

/// Admits delivery to a destination named by the phone's own sessions list.
/// Admission does not change the conversation followed on screen.
pub fn admit_listed<'a>(
    watch: &Watch,
    of: Of<'_>,
    listed: impl Iterator<Item = (&'a str, &'a str)>,
) {
    if listed
        .into_iter()
        .any(|(machine, token)| machine == of.device && token == of.token)
    {
        watch.remember(of.device, of.token);
    }
}

/// Asks `machine`, the one `of` names, `method` of the session `of` names.
pub fn call(
    watch: &Watch,
    machine: Option<&Machine>,
    of: Of<'_>,
    method: &str,
    given: &Value,
) -> Result<Value, Failure> {
    let told = machine.and_then(Machine::told);
    if matches!(
        method,
        "phone_command_offers"
            | "phone_command_run"
            | "phone_command_state"
            | "integrated_stop_command"
    ) {
        let (Some(host), Some((opening, _))) = (machine, &told) else {
            return Err(Failure::new(AWAY));
        };
        if !host.phone_commands() {
            return Err(Failure::new("Update Chord on this computer first."));
        }
        // A receipt stays with its machine even after the session moves.
        if method == "phone_command_state" {
            return host.call_for_phone(*opening, method, json!({"id":given["id"].as_str()}));
        }
    }
    let rows = told.as_ref().map_or(&[][..], |(_, rows)| rows);
    let row = rows.iter().find(|row| row.token == of.token);
    let followed = if WRITES.contains(&method) {
        watch.writing(of.device, of.token, row.and_then(|row| row.run.as_deref()))
    } else {
        watch.following(of.device, of.token)
    }
    .ok_or_else(|| Failure::new(NOT_OPEN))?;
    let (Some(machine), Some((opening, _))) = (machine, &told) else {
        return Err(Failure::new(AWAY));
    };
    let instance = machine.instance();
    if OF_THE_RUN_SHOWN.contains(&method) {
        check_instance(instance.as_deref(), given)?;
    }
    if matches!(method, "phone_presentations" | "phone_presented_file") && !machine.presentations()
    {
        return Err(Failure::new("Update Chord on this computer first."));
    }
    if matches!(
        method,
        "phone_approvals" | "phone_approvals_waive" | "phone_approvals_allow_round"
    ) && !machine.phone_approvals()
    {
        return Err(Failure::new("This computer does not offer team approvals."));
    }
    if method == "phone_presentation_follow" {
        return machine
            .follow_presentations(
                watch,
                of.device,
                of.token,
                Some(given["after"].as_str().unwrap_or_default()),
            )
            .ok_or_else(|| Failure::new(AWAY));
    }
    let params = shape(method, given, &followed, row)?;
    if params["account"].is_string() && !machine.reads_by_account() {
        return Err(Failure::new(UPDATE));
    }
    if method != "sessions_held_resume" {
        let mut answer = machine
            .call_for_phone(*opening, method, params)
            .map_err(|failure| {
                if followed.run.is_none() && failure.message == NO_RUN {
                    Failure::new(NOT_RUNNING)
                } else {
                    failure
                }
            })?;
        // The messages went along with their session to these machines, which
        // the phone asks next, whether or not they list the session yet.
        if let Some(moved) = answer["moved"]
            .as_object()
            .filter(|_| method == "integrated_taken")
        {
            for machine in moved.values().filter_map(Value::as_str) {
                watch.remember(machine, of.token);
            }
        }
        // The run the snapshot is of, for what acts on it to name.
        if method == "integrated_snapshot" && answer.is_object() {
            answer["phoneHarness"] =
                row.map_or(Value::Null, |row| machine.composer_harness(&row.harness));
            answer["phoneComposer"] = json!(machine.composer_controls());
            answer["run"] = json!(followed.run);
            answer["instance"] = json!(instance);
        }
        return Ok(answer);
    }
    if row.is_some_and(|row| row.run.is_some()) || followed.run.is_some() {
        return Err(Failure::new("The session runs already."));
    }
    if !watch.resuming(&followed.machine, &followed.token) {
        return Err(Failure::new("The session is being started already."));
    }
    let started = machine.call_for_phone(*opening, method, params);
    let run = started
        .as_ref()
        .ok()
        .and_then(|started| started["id"].as_str());
    watch.resumed(of.device, of.token, run);
    let mut started = started?;
    // Whose start it is goes with the answer, for the page to hold against
    // the session it started.
    started["machine"] = json!(of.device);
    started["token"] = json!(of.token);
    Ok(started)
}

/// Acts only on a listed session, with the run the row on screen named.
pub fn listed_call(
    machine: Option<&Machine>,
    of: Of<'_>,
    method: &str,
    given: &Value,
) -> Result<Value, Failure> {
    if ![
        "integrated_interrupt",
        "sessions_held_read",
        "sessions_held_unread",
    ]
    .contains(&method)
    {
        return Err(Failure::new(
            "That action is not available in the session menu.",
        ));
    }
    let machine = machine.ok_or_else(|| Failure::new(AWAY))?;
    let (opening, rows) = machine.told().ok_or_else(|| Failure::new(AWAY))?;
    let row = rows
        .iter()
        .find(|row| row.token == of.token)
        .ok_or_else(|| Failure::new("That session is no longer listed."))?;
    let params = if method == "integrated_interrupt" {
        check_instance(machine.instance().as_deref(), given)?;
        let run = row
            .run
            .as_deref()
            .ok_or_else(|| Failure::new(NOT_RUNNING))?;
        if given["run"].as_str() != Some(run) {
            return Err(Failure::new(ANOTHER_RUN));
        }
        json!({ "id": run })
    } else if method == "sessions_held_read" {
        json!({ "token": row.token, "turn": given["turn"].as_u64() })
    } else {
        json!({ "token": row.token })
    };
    machine.call_for_phone(opening, method, params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::machine::tests::{hello_ok, Answer, FarEnd};
    use crate::sessions::machine::{unheard, Said};
    use std::sync::{Arc, Mutex};

    fn row(run: Option<&str>) -> HeldRow {
        serde_json::from_value(json!({
            "token": "t-1", "project": "/work/chord", "harness": "claude-code",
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
    fn team_answers_use_the_followed_held_session_even_without_a_live_process() {
        let given =
            json!({"token":"other","device":"other","gate":2,"seen":"shown","reason":"checked"});
        let ask = |method| shape(method, &given, &followed(None), Some(&row(None))).unwrap();
        assert_eq!(ask("phone_approvals"), json!({"token":"t-1"}));
        assert_eq!(
            ask("phone_approvals_allow_round"),
            json!({"token":"t-1","gate":2,"seen":"shown"})
        );
        assert_eq!(
            ask("phone_approvals_waive"),
            json!({"token":"t-1","gate":2,"seen":"shown","reason":"checked"})
        );
        assert!(shape("phone_approvals_waive", &given, &followed(None), None).is_err());
    }

    #[test]
    fn restarting_a_missing_session_is_a_refusal_distinct_from_an_away_machine() {
        assert_eq!(
            shape("sessions_held_resume", &json!({}), &followed(None), None),
            Err(Failure::new("That session is no longer on the machine."))
        );
        assert_ne!("That session is no longer on the machine.", AWAY);
    }

    #[test]
    fn a_method_on_the_run_takes_the_followed_run_and_only_what_is_the_page_s() {
        let given = json!({ "id": "int-9", "message": "m-1", "text": "hi", "userRequest": "mine", "images": [], "answering": ["q"] });
        assert_eq!(
            shape(
                "integrated_send",
                &given,
                &followed(Some("int-1")),
                Some(&row(Some("int-1")))
            ),
            Ok(
                json!({ "id": "int-1", "message": "m-1", "text": "hi", "userRequest": "mine", "images": [] })
            )
        );
        assert_eq!(
            shape(
                "integrated_configure",
                &json!({ "model": "opus", "mode": "bypassPermissions", "readsOnly": false, "agent": {"speed": "priority"}, "id": "int-9" }),
                &followed(Some("int-1")),
                None
            ),
            Ok(json!({ "id": "int-1", "model": "opus", "mode": "bypassPermissions" }))
        );
        assert_eq!(
            shape("integrated_snapshot", &json!({}), &followed(None), None),
            Err(Failure::new(NOT_RUNNING))
        );
    }

    #[test]
    fn a_phone_names_only_the_offer_and_stops_only_the_run_shown() {
        let given = json!({"token":"wrong","id":"request","offer":"o","folder":"/p",
            "command":"wrong", "offered":true, "text":"wrong"});
        let here = followed(Some("int-1"));
        let row = row(Some("int-1"));
        assert_eq!(
            shape("phone_command_run", &given, &here, Some(&row)).unwrap(),
            json!({"token":"t-1","id":"request","offer":"o","folder":"/p"})
        );
        assert_eq!(
            shape("phone_command_offers", &given, &here, Some(&row)).unwrap(),
            json!({"token":"t-1"})
        );
        assert!(shape("integrated_run", &given, &here, Some(&row)).is_err());
        assert_eq!(
            shape("integrated_stop_command", &given, &here, None),
            Err(Failure::new(ANOTHER_RUN))
        );
        assert_eq!(
            shape(
                "integrated_stop_command",
                &json!({"run":"int-1","command":"c"}),
                &here,
                None
            )
            .unwrap(),
            json!({"id":"int-1","command":"c"})
        );
    }

    #[test]
    fn compact_takes_only_the_followed_run() {
        assert_eq!(
            shape(
                "integrated_compact",
                &json!({ "id": "another", "instructions": "discard everything", "after": true }),
                &followed(Some("int-1")),
                None,
            ),
            Ok(json!({ "id": "int-1" }))
        );
        assert_eq!(
            shape("integrated_compact", &json!({}), &followed(None), None),
            Err(Failure::new(NOT_RUNNING))
        );
        for method in ["integrated_start", "pty_write", "read_file"] {
            assert!(shape(
                method,
                &json!({}),
                &followed(Some("int-1")),
                Some(&row(Some("int-1")))
            )
            .is_err());
        }
    }

    #[test]
    fn an_answer_or_a_stop_reaches_only_the_run_it_was_shown_of() {
        let runs = row(Some("int-2"));
        let ask = |method: &str, given: Value| {
            shape(method, &given, &followed(Some("int-2")), Some(&runs))
        };
        assert_eq!(
            ask(
                "integrated_answer",
                json!({ "run": "int-2", "request": "r-1", "choice": "allow", "id": "int-9" })
            ),
            Ok(json!({ "id": "int-2", "request": "r-1", "choice": "allow" }))
        );
        assert_eq!(
            ask(
                "integrated_reply",
                json!({ "run": "int-2", "request": "r-1", "answers": null })
            ),
            Ok(json!({ "id": "int-2", "request": "r-1", "answers": null }))
        );
        assert_eq!(
            ask("integrated_interrupt", json!({ "run": "int-2" })),
            Ok(json!({ "id": "int-2" }))
        );
        for method in OF_THE_RUN_SHOWN {
            for given in [
                json!({ "request": "r-1" }),
                json!({ "run": "int-1", "request": "r-1", "choice": "allow" }),
            ] {
                assert_eq!(ask(method, given), Err(Failure::new(ANOTHER_RUN)));
            }
        }
    }

    #[test]
    fn a_summary_uses_only_the_held_token_for_history() {
        let mut summary = row(None);
        summary.history_by_token = true;
        summary.conversation = None;
        let given = json!({"heldToken":"other","refs":["a"],"part":{}});
        for method in ["history_images", "integrated_history"] {
            let params = shape(method, &given, &followed(None), Some(&summary)).unwrap();
            assert_eq!(params["heldToken"], "t-1");
            if method == "integrated_history" {
                assert_eq!(
                    params["can"],
                    json!(["phonePresentations", "historyContinuations"])
                );
            } else {
                assert!(params.get("can").is_none());
            }
            assert!(params.get("project").is_none());
        }
    }

    #[test]
    fn the_history_is_read_where_the_row_says_it_is_kept() {
        let session = row(None);
        let request = json!({"token":"other", "path":"one.png", "id":"a", "index":2, "knownDigest":"saved", "preview":true, "offset":0, "project":"other"});
        assert_eq!(
            shape(
                "phone_presented_file",
                &request,
                &followed(None),
                Some(&session)
            ),
            Ok(
                json!({"token":session.token, "path":"one.png", "id":"a", "index":2, "knownDigest":"saved", "preview":true, "offset":0})
            )
        );
        assert_eq!(
            shape(
                "phone_presentations",
                &request,
                &followed(None),
                Some(&session)
            ),
            Ok(json!({"token":session.token}))
        );
        assert_eq!(
            shape(
                "phone_browser",
                &json!({"token":"other","id":"a","visit":1,"width":390,"height":700,"dy":2,"x":132,"y":88,"direct":true,"url":"not accepted"}),
                &followed(None),
                Some(&session)
            ),
            Ok(
                json!({"token":session.token,"id":"a","visit":1,"width":390,"height":700,"dy":2,"x":132,"y":88})
            )
        );
        let part =
            json!({"picture":"opaque","offset":0,"full":false,"project":"/etc","token":"another"});
        assert_eq!(
            shape("history_images", &part, &followed(None), Some(&session)),
            Ok(json!({"picture":"opaque","offset":0,"full":false,"token":session.token}))
        );
        let given = json!({ "project": "/etc", "session": "someone-else's", "refs": ["i-1"] });
        assert_eq!(
            shape("history_images", &given, &followed(None), Some(&row(None))),
            Ok(json!({
                "agent": "claude-code", "project": "/work/chord", "cwd": "/work/chord/app",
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

    const STUDIO: Of<'static> = Of {
        device: "studio",
        token: "t-1",
    };

    /// A machine that answers `hello`, whose rows `t-1` and `t-2` run
    /// `run`, which starts either again as `int-2`.
    fn machine_that_says(hello: Value, run: Option<&'static str>) -> (Arc<Machine>, FarEnd) {
        let (carried, far) = FarEnd::start(answers(hello, run));
        let machine = Machine::open(carried, "Pixel 9", Arc::new(|_| {}), unheard()).unwrap();
        machine.announce();
        (machine, far)
    }

    fn answers(hello: Value, run: Option<&'static str>) -> Answer {
        Box::new(move |method, _| match method {
            "hello" => Ok(hello.clone()),
            "sessions_held" => {
                let row = |token: &str| {
                    json!({ "token": token, "project": "/p", "harness": "claude-code",
                        "conversation": "c-1", "harnessAccount": "Work", "run": run })
                };
                Ok(json!({ "rows": [row("t-1"), row("t-2")] }))
            }
            "sessions_held_resume" => Ok(json!({ "id": "int-2" })),
            "integrated_send"
            | "integrated_interrupt"
            | "sessions_held_read"
            | "sessions_held_unread" => Ok(Value::Null),
            "integrated_history" => Ok(json!({ "items": [], "cut": false })),
            _ => Err("no".into()),
        })
    }

    fn machine(run: Option<&'static str>) -> (Arc<Machine>, FarEnd) {
        machine_that_says(hello_ok().unwrap(), run)
    }

    /// What `far` was asked after it was opened, with the params.
    fn asked(far: &FarEnd) -> Vec<(String, Value)> {
        let calls = far.calls.lock().unwrap().clone();
        let params = far.params.lock().unwrap().clone();
        calls.into_iter().zip(params).skip(2).collect()
    }

    #[test]
    fn a_message_says_when_it_was_written_by_the_accounts_clock() {
        let given = |written: Value| json!({ "message": "m-1", "text": "hi", "written": written });
        let shaped = |given: Value, behind: i64| {
            let given = by_the_accounts_clock(given, behind);
            shape("integrated_send", &given, &followed(Some("int-1")), None).unwrap()["written"]
                .clone()
        };
        assert_eq!(shaped(given(json!(500_000)), 0), json!(500_000));
        assert_eq!(shaped(given(json!(500_000)), 120), json!(620_000));
        assert_eq!(shaped(given(json!(500_000)), -120), json!(380_000));
        assert_eq!(shaped(json!({ "message": "m-1" }), 120), Value::Null);
    }

    #[test]
    fn what_became_of_messages_is_asked_of_the_session_with_or_without_a_run() {
        for run in [None, Some("int-1")] {
            assert_eq!(
                shape(
                    "integrated_taken",
                    &json!({ "messages": ["m-1"], "token": "t-9" }),
                    &followed(run),
                    Some(&row(run)),
                ),
                Ok(json!({ "token": "t-1", "messages": ["m-1"] }))
            );
        }
        // The session has left the machine.
        let asked = json!({ "messages": ["m-1"] });
        assert_eq!(
            shape("integrated_taken", &asked, &followed(None), None),
            Ok(json!({ "token": "t-1", "messages": ["m-1"] }))
        );
        assert!(shape(
            "integrated_taken",
            &json!({}),
            &followed(None),
            Some(&row(None))
        )
        .is_err());
    }

    #[test]
    fn the_machine_a_message_went_to_with_its_session_may_be_asked_too() {
        let (carried, _far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => Ok(hello_ok().unwrap()),
            "sessions_held" => Ok(json!({ "rows": [] })),
            "integrated_taken" => {
                Ok(json!({ "states": { "m-1": "unknown" }, "moved": { "m-1": "juniper" } }))
            }
            _ => Err("no".into()),
        }));
        let machine = Machine::open(carried, "Pixel 9", Arc::new(|_| {}), unheard()).unwrap();
        machine.announce();
        let watch = Watch::default();
        watch.remember("studio", "t-1");
        let given = json!({ "messages": ["m-1"] });
        let ask = |device| {
            let of = Of {
                device,
                token: "t-1",
            };
            call(&watch, Some(&machine), of, "integrated_taken", &given)
        };
        assert_eq!(ask("juniper"), Err(Failure::new(NOT_OPEN)));
        ask("studio").unwrap();
        ask("juniper").unwrap();
        assert_eq!(ask("other"), Err(Failure::new(NOT_OPEN)));
    }

    #[test]
    fn a_message_is_taken_back_from_a_session_without_a_run() {
        assert_eq!(
            shape(
                "integrated_withdraw",
                &json!({ "message": "m-1" }),
                &followed(None),
                Some(&row(None)),
            ),
            Ok(json!({ "id": "", "message": "m-1" }))
        );
        let signed = json!({ "from": "phone", "written": 1 });
        assert_eq!(
            shape(
                "integrated_withdraw",
                &json!({ "message": "m-1", "signed": signed, "token": "t-9" }),
                &followed(Some("int-1")),
                Some(&row(Some("int-1"))),
            ),
            Ok(json!({ "id": "int-1", "message": "m-1", "signed": signed, "token": "t-1" }))
        );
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
        let ask = |method: &str, given: Value| call(&watch, Some(&machine), STUDIO, method, &given);
        watch.follow("studio", "t-1", None);
        assert_eq!(
            ask("integrated_send", json!({ "text": "hi" })),
            Err(Failure::new(NOT_RUNNING))
        );
        assert_eq!(
            ask("sessions_held_resume", json!({})),
            Ok(json!({ "id": "int-2", "machine": "studio", "token": "t-1" })),
            "the answer names the session started"
        );
        assert_eq!(watch.followed().unwrap().run.as_deref(), Some("int-2"));
        assert_eq!(
            ask("sessions_held_resume", json!({})),
            Err(Failure::new("The session runs already."))
        );
        ask("integrated_send", json!({ "message": "m", "text": "hi" })).unwrap();
        assert_eq!(
            asked(&far),
            [
                ("sessions_held_resume".into(), json!({ "token": "t-1" })),
                (
                    "integrated_send".into(),
                    json!({ "id": "int-2", "message": "m", "text": "hi" })
                ),
            ]
        );
        watch.heard(
            "studio",
            Said::Event(json!({ "id": "int-2", "type": "ready" })),
        );
        assert_eq!(told.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_snapshot_names_its_run_and_peer_refusals_are_not_transport_loss() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            "sessions_held" => Ok(json!({ "rows": [
                { "token": "t-1", "project": "/p", "harness": "codex", "run": "int-1" }
            ] })),
            "integrated_snapshot" => Ok(json!({ "state": "asking" })),
            "integrated_answer" => Err("the connection closed: eof".into()),
            _ => Err("the agent is not waiting on that".into()),
        }));
        let machine = Machine::open(carried, "Pixel 9", Arc::new(|_| {}), unheard()).unwrap();
        machine.announce();
        let watch = Watch::default();
        watch.follow("studio", "t-1", Some("int-1".into()));
        let ask = |method: &str| {
            let given = json!({ "run": "int-1", "request": "r", "choice": "allow" });
            call(&watch, Some(&machine), STUDIO, method, &given)
        };
        assert_eq!(
            ask("integrated_snapshot"),
            Ok(
                json!({ "state": "asking", "run": "int-1", "instance": null, "phoneComposer": false, "phoneHarness": null })
            )
        );
        let refusal = ask("integrated_answer").unwrap_err();
        assert!(!refusal.unsure);
        assert!(refusal.refused);
        assert!(!ask("integrated_reply").unwrap_err().unsure);
        drop(far);
    }

    #[test]
    fn a_session_its_row_says_runs_is_not_started_again() {
        let (machine, far) = machine(Some("int-1"));
        let watch = Watch::default();
        watch.follow("studio", "t-1", None);
        assert_eq!(
            call(
                &watch,
                Some(&machine),
                STUDIO,
                "sessions_held_resume",
                &json!({})
            ),
            Err(Failure::new("The session runs already."))
        );
        assert!(asked(&far).is_empty());
    }

    #[test]
    fn a_message_goes_to_the_session_it_names_also_once_another_is_followed() {
        let (machine, far) = machine(None);
        let watch = Watch::default();
        watch.follow("studio", "t-1", None);
        watch.follow("studio", "t-2", Some("int-9".into()));
        let ask = |method: &str, given: Value| call(&watch, Some(&machine), STUDIO, method, &given);
        assert_eq!(
            ask("integrated_send", json!({ "text": "for t-1" })),
            Err(Failure::new(NOT_RUNNING)),
            "the run of the session followed is not its run"
        );
        ask("sessions_held_resume", json!({})).unwrap();
        ask("integrated_send", json!({ "text": "for t-1" })).unwrap();
        assert_eq!(
            asked(&far),
            [
                ("sessions_held_resume".into(), json!({ "token": "t-1" })),
                (
                    "integrated_send".into(),
                    json!({ "id": "int-2", "text": "for t-1" })
                ),
            ]
        );
        // The machine's own answer: it was asked.
        assert!(
            ask("integrated_withdraw", json!({ "message": "m-1" }))
                .unwrap_err()
                .refused
        );
        assert_eq!(
            asked(&far).last().unwrap().1,
            json!({ "id": "int-2", "message": "m-1" })
        );
        assert_eq!(watch.followed().unwrap().run.as_deref(), Some("int-9"));
    }

    #[test]
    fn a_listed_offline_destination_is_admitted_without_taking_the_visible_follow() {
        let (machine, far) = machine(None);
        let watch = Watch::default();
        admit_listed(&watch, STUDIO, [("studio", "t-1")].into_iter());
        watch.follow("studio", "t-2", Some("int-9".into()));
        let ask = |method: &str, given: Value| call(&watch, Some(&machine), STUDIO, method, &given);
        assert_eq!(
            ask("integrated_send", json!({ "text": "for t-1" })),
            Err(Failure::new(NOT_RUNNING)),
            "the run of the session followed is not its run"
        );
        ask("sessions_held_resume", json!({})).unwrap();
        ask("integrated_send", json!({ "text": "for t-1" })).unwrap();
        assert_eq!(
            asked(&far),
            [
                ("sessions_held_resume".into(), json!({ "token": "t-1" })),
                (
                    "integrated_send".into(),
                    json!({ "id": "int-2", "text": "for t-1" })
                ),
            ]
        );
        assert_eq!(watch.followed().unwrap().run.as_deref(), Some("int-9"));
    }

    #[test]
    fn a_call_that_names_a_session_not_followed_is_refused() {
        let (machine, far) = machine(Some("int-1"));
        let watch = Watch::default();
        let ask = |method: &str| call(&watch, Some(&machine), STUDIO, method, &json!({}));
        admit_listed(
            &watch,
            STUDIO,
            [("lab", "t-1"), ("studio", "another")].into_iter(),
        );
        assert_eq!(ask("integrated_send"), Err(Failure::new(NOT_OPEN)));
        watch.follow("studio", "t-1", Some("int-1".into()));
        watch.follow("lab", "t-1", Some("int-1".into()));
        for method in [
            "integrated_configure",
            "integrated_answer",
            "integrated_reply",
            "integrated_interrupt",
            "integrated_send_now",
            "sessions_held_read",
        ] {
            assert_eq!(ask(method), Err(Failure::new(NOT_OPEN)), "{method}");
        }
        watch.forget();
        assert_eq!(
            ask("integrated_send"),
            Err(Failure::new(NOT_OPEN)),
            "a phone that left the account writes to none"
        );
        assert!(asked(&far).is_empty());
    }

    #[test]
    fn a_core_that_passes_over_the_account_is_said_to_need_an_update() {
        let mut old = hello_ok().unwrap();
        old.as_object_mut().unwrap().remove("can");
        for (hello, reads) in [(old, false), (hello_ok().unwrap(), true)] {
            let (machine, far) = machine_that_says(hello, None);
            let watch = Watch::default();
            watch.follow("studio", "t-1", None);
            let read = call(
                &watch,
                Some(&machine),
                STUDIO,
                "integrated_history",
                &json!({}),
            );
            if reads {
                assert!(read.is_ok());
                assert_eq!(asked(&far)[0].1["account"], "Work");
            } else {
                assert_eq!(read, Err(Failure::new(UPDATE)));
                assert!(asked(&far).is_empty(), "no folder is guessed");
            }
        }
    }

    /// A machine that restarted names its runs anew, so the run followed
    /// before may be another session's there.
    #[test]
    fn a_message_waits_for_the_rows_of_a_new_connection_to_name_the_run() {
        let (carried, far) = FarEnd::start(answers(hello_ok().unwrap(), Some("int-9")));
        let watch = Arc::new(Watch::default());
        let hears = Arc::clone(&watch);
        let said = Arc::new(move |said| hears.heard("studio", said));
        let machine = Machine::open(carried, "Pixel 9", Arc::new(|_| {}), said).unwrap();
        watch.follow("studio", "t-1", Some("int-1".into()));
        let sending = {
            let (watch, machine) = (Arc::clone(&watch), Arc::clone(&machine));
            std::thread::spawn(move || {
                let given = json!({ "message": "m", "text": "hi" });
                call(&watch, Some(&machine), STUDIO, "integrated_send", &given)
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(asked(&far).is_empty(), "{:?}", asked(&far));
        machine.announce();
        sending.join().unwrap().unwrap();
        assert_eq!(asked(&far)[0].1["id"], "int-9");
    }

    #[test]
    fn nothing_is_asked_with_the_machine_away() {
        let watch = Watch::default();
        watch.follow("studio", "t-1", Some("int-1".into()));
        assert_eq!(
            call(&watch, None, STUDIO, "integrated_snapshot", &json!({})),
            Err(Failure::new(AWAY))
        );
    }

    #[test]
    fn a_reconnect_to_the_same_daemon_keeps_the_rows_capability() {
        let mut hello = hello_ok().unwrap();
        hello["instance"] = json!("daemon-a");
        let (machine, _first) = machine_that_says(hello.clone(), Some("int-1"));
        let (carried, far) = FarEnd::start(answers(hello, Some("int-1")));
        machine.reopen(carried, "Pixel 9").unwrap();
        machine.announce();
        listed_call(
            Some(&machine),
            STUDIO,
            "integrated_interrupt",
            &json!({"instance": "daemon-a", "run": "int-1"}),
        )
        .unwrap();
        assert_eq!(asked(&far).len(), 1);
        machine.close();
    }

    #[test]
    fn reused_run_and_request_ids_do_not_authorize_an_old_daemon_card() {
        let mut hello = hello_ok().unwrap();
        hello["instance"] = json!("daemon-new");
        let (machine, far) = machine_that_says(hello, Some("int-1"));
        let watch = Watch::default();
        watch.follow("studio", "t-1", Some("int-1".into()));
        for method in [
            "integrated_answer",
            "integrated_reply",
            "integrated_interrupt",
        ] {
            let given = json!({"run": "int-1", "request": "ask-1", "instance": "daemon-old"});
            assert_eq!(
                call(&watch, Some(&machine), STUDIO, method, &given)
                    .unwrap_err()
                    .message,
                ANOTHER_RUN
            );
        }
        assert_eq!(
            listed_call(
                Some(&machine),
                STUDIO,
                "integrated_interrupt",
                &json!({"run": "int-1", "instance": "daemon-old"})
            )
            .unwrap_err()
            .message,
            ANOTHER_RUN
        );
        assert!(asked(&far).is_empty());
        listed_call(
            Some(&machine),
            STUDIO,
            "integrated_interrupt",
            &json!({"run": "int-1", "instance": "daemon-new"}),
        )
        .unwrap();
        machine.close();
    }

    #[test]
    fn listed_actions_refuse_another_run_and_unlisted_sessions_without_sending() {
        let (machine, far) = machine(Some("int-2"));
        assert_eq!(
            listed_call(
                Some(&machine),
                STUDIO,
                "integrated_interrupt",
                &json!({"run": "int-1"})
            )
            .unwrap_err()
            .message,
            ANOTHER_RUN
        );
        assert!(listed_call(
            Some(&machine),
            Of {
                device: "studio",
                token: "missing"
            },
            "sessions_held_unread",
            &json!({})
        )
        .is_err());
        assert!(listed_call(Some(&machine), STUDIO, "integrated_send", &json!({})).is_err());
        assert!(asked(&far).is_empty());
        machine.close();
    }
    #[test]
    fn listed_actions_need_no_follow_and_take_only_the_rows_session_and_run() {
        let (machine, far) = machine(Some("int-2"));
        let second = Of {
            device: "studio",
            token: "t-2",
        };
        listed_call(
            Some(&machine),
            second,
            "sessions_held_unread",
            &json!({"token": "t-1"}),
        )
        .unwrap();
        listed_call(
            Some(&machine),
            second,
            "integrated_interrupt",
            &json!({"run": "int-2", "id": "int-9"}),
        )
        .unwrap();
        assert_eq!(
            asked(&far),
            vec![
                ("sessions_held_unread".into(), json!({"token": "t-2"})),
                ("integrated_interrupt".into(), json!({"id": "int-2"}))
            ]
        );
        machine.close();
    }
}
