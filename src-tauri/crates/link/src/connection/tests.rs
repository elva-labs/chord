// The connection over streams in the test's own process, whose far end
// answers as each test says.

use std::io::{PipeReader, PipeWriter};

use super::*;

/// How long anything here may take before a test gives up on it.
const PATIENCE: Duration = Duration::from_secs(60);

fn kept(seen: &Arc<Mutex<Vec<u8>>>) -> Output {
    let seen = Arc::clone(seen);
    Box::new(move |bytes| {
        seen.lock().unwrap().extend_from_slice(bytes);
        true
    })
}

#[test]
fn bytes_that_come_first_wait_for_the_output() {
    let mut outputs = Outputs::default();
    outputs.deliver("pty-1", b"hel", None, None);
    outputs.deliver("pty-1", b"lo", None, None);
    let seen = Arc::new(Mutex::new(Vec::new()));
    outputs.attach("pty-1", kept(&seen), None);
    outputs.deliver("pty-1", b"!", None, None);
    assert_eq!(seen.lock().unwrap().as_slice(), b"hello!");
}

#[test]
fn an_output_that_declines_is_dropped() {
    let mut outputs = Outputs::default();
    outputs.attach("pty-1", Box::new(|_| false), None);
    outputs.deliver("pty-1", b"x", None, None);
    assert!(outputs.attached.is_empty());
    // From here the bytes wait again rather than vanish.
    outputs.deliver("pty-1", b"y", None, None);
    assert_eq!(outputs.early["pty-1"], b"y");
}

#[test]
fn bytes_sent_again_from_an_earlier_offset_are_had_once() {
    let mut outputs = Outputs::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    outputs.attach("pty-1", kept(&seen), None);
    outputs.deliver("pty-1", b"hello", Some(0), None);
    // A reattach that starts inside what was had sends the rest only.
    outputs.deliver("pty-1", b"llo world", Some(2), None);
    outputs.deliver("pty-1", b"world", Some(6), None);
    outputs.deliver("pty-1", b"!", Some(11), None);
    assert_eq!(seen.lock().unwrap().as_slice(), b"hello world!");
    assert_eq!(outputs.next["pty-1"], 12);
}

#[test]
fn a_pty_taken_up_again_is_sent_from_the_start_past_bytes_still_on_their_way() {
    let mut outputs = Outputs::default();
    let old = Arc::new(Mutex::new(Vec::new()));
    outputs.attach("pty-1", kept(&old), None);
    outputs.deliver("pty-1", b"one-2\n", Some(0), None);
    let new = Arc::new(Mutex::new(Vec::new()));
    outputs.rewind("pty-1", kept(&new), None);
    // Sent live before the far end took the attach.
    outputs.deliver("pty-1", b"$ ", Some(6), None);
    outputs.deliver("pty-1", b"one-2\n$ ", Some(0), None);
    outputs.deliver("pty-1", b"two", Some(8), None);
    assert_eq!(new.lock().unwrap().as_slice(), b"one-2\n$ two");
}

#[test]
fn a_pty_taken_up_again_past_what_the_far_end_holds_starts_at_the_jump() {
    let mut outputs = Outputs::default();
    let new = Arc::new(Mutex::new(Vec::new()));
    outputs.rewind("pty-1", kept(&new), None);
    outputs.deliver("pty-1", b"stale", Some(700), None);
    outputs.deliver("pty-1", b"kept", Some(500), Some(""));
    assert_eq!(new.lock().unwrap().as_slice(), b"kept");
    assert_eq!(outputs.next["pty-1"], 504);
}

#[test]
fn bytes_that_jump_reset_the_terminal_with_their_modes_first() {
    let mut outputs = Outputs::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let resets = Arc::new(Mutex::new(Vec::<String>::new()));
    let reset: OnReset = Box::new({
        let resets = Arc::clone(&resets);
        let seen = Arc::clone(&seen);
        move |modes| {
            resets.lock().unwrap().push(modes.to_string());
            seen.lock().unwrap().clear();
        }
    });
    outputs.attach("pty-1", kept(&seen), Some(reset));
    outputs.deliver("pty-1", b"old", Some(0), None);
    outputs.deliver("pty-1", b"new", Some(500), Some("\x1b[?2004h"));
    assert_eq!(*resets.lock().unwrap(), ["\x1b[?2004h"]);
    assert_eq!(seen.lock().unwrap().as_slice(), b"new");
    assert_eq!(outputs.next["pty-1"], 503);
}

#[test]
fn a_jump_before_anyone_attached_resets_once_they_do() {
    let mut outputs = Outputs::default();
    outputs.deliver("pty-1", b"lost", Some(0), None);
    outputs.deliver("pty-1", b"kept", Some(90), Some(""));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let resets = Arc::new(Mutex::new(0));
    outputs.attach(
        "pty-1",
        kept(&seen),
        Some(Box::new({
            let resets = Arc::clone(&resets);
            move |_| *resets.lock().unwrap() += 1
        })),
    );
    assert_eq!(*resets.lock().unwrap(), 1);
    assert_eq!(seen.lock().unwrap().as_slice(), b"kept");
}

#[test]
fn notification_support_belongs_to_one_opening() {
    let (connection, events) = connection();
    for supported in [true, false] {
        let (carried, mut far) = stream("");
        connection.reopen_carried(carried);
        assert!(!connection.accepts_notification_reports());
        let reply = if supported {
            json!({"can":["notifications"]})
        } else {
            json!({})
        };
        let (answer, _) = meanwhile(
            || connection.hello(json!({}), PATIENCE),
            || far.answers(reply),
        );
        answer.unwrap();
        assert_eq!(connection.accepts_notification_reports(), supported);
        far.goes();
        assert_eq!(next(&events).0, CLOSED);
    }
}

#[test]
fn taking_sessions_in_belongs_to_one_opening() {
    let mut place = Place::default();
    place.settle(&json!({ "can": ["sessionTransfer", "sessionHold", "sessionTakeIn"] }));
    assert!(place.session_hold && place.session_take_in);
    place.settle(&json!({ "can": ["sessionHold", "sessionTakeIn"] }));
    assert!(!place.session_hold && !place.session_take_in);
}

#[test]
fn a_hello_answer_sets_where_the_next_resumes_from() {
    let mut place = Place::default();
    assert_eq!(place.resume(), None);
    place.settle(&json!({ "instance": "abc", "seq": 7, "resumed": false }));
    place.seq = place.seq.max(9);
    assert_eq!(place.resume(), Some(json!({ "instance": "abc", "seq": 9 })));
    // A far end that names no instance ends its sessions with the
    // connection, and nothing is resumed from it.
    place.settle(&json!({ "protocol": 1, "version": "x" }));
    assert_eq!(place.resume(), None);
}

/// The far end of one opening: the lines this end sends it, and where its
/// own go until the opening is ended.
struct Far {
    asked: BufReader<PipeReader>,
    says: Arc<Mutex<Option<PipeWriter>>>,
}

impl Far {
    /// The next request sent here.
    fn asked(&mut self) -> Value {
        let mut line = String::new();
        self.asked.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn says(&self, line: Value) {
        let mut says = self.says.lock().unwrap();
        writeln!(says.as_mut().expect("an opening not ended"), "{line}").unwrap();
    }

    /// Takes the next request and answers it with `result`.
    fn answers(&mut self, result: Value) -> Value {
        let asked = self.asked();
        self.says(json!({ "id": asked["id"], "result": result }));
        asked
    }

    /// The stream goes away.
    fn goes(self) {
        self.says.lock().unwrap().take();
    }
}

/// A stream that is up, which says `why` of its end, and its far end.
fn stream(why: &'static str) -> (Carried, Far) {
    let (reader, says) = std::io::pipe().unwrap();
    let (asked, writer) = std::io::pipe().unwrap();
    let says = Arc::new(Mutex::new(Some(says)));
    let carried = Carried {
        reader: Box::new(reader),
        writer: Box::new(writer),
        end: Box::new({
            let says = Arc::clone(&says);
            move || drop(says.lock().unwrap().take())
        }),
        said: Arc::new(move || why.to_string()),
    };
    let asked = BufReader::new(asked);
    (carried, Far { asked, says })
}

type Events = mpsc::Receiver<(String, Value)>;

/// A connection with nothing opened yet, and what it tells its owner.
fn connection() -> (Arc<Connection>, Events) {
    let (tell, events) = mpsc::channel();
    let connection = Connection::unopened(Box::new(move |event, payload| {
        let _ = tell.send((event.to_string(), payload));
    }));
    (connection, events)
}

fn next(events: &Events) -> (String, Value) {
    events.recv_timeout(PATIENCE).expect("an event")
}

/// Runs `call` while the far end does `far`, and hands back what each came
/// to.
fn meanwhile<A, B: Send>(call: impl FnOnce() -> A, far: impl FnOnce() -> B + Send) -> (A, B) {
    std::thread::scope(|scope| {
        let far = scope.spawn(far);
        (call(), far.join().unwrap())
    })
}

#[test]
fn a_connection_never_opened_is_not_connected() {
    let (connection, _events) = connection();
    assert!(!connection.is_alive());
    let error = connection.call("ping", Value::Null).unwrap_err();
    assert_eq!(error, "not connected");
}

#[test]
fn answers_reach_the_call_that_asked_in_any_order() {
    let (connection, _events) = connection();
    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    std::thread::scope(|scope| {
        let calls = ["a", "b"].map(|name| {
            let connection = &connection;
            (
                name,
                scope.spawn(move || connection.call(name, Value::Null)),
            )
        });
        let asked = [far.asked(), far.asked()];
        for request in asked.iter().rev() {
            far.says(json!({ "id": request["id"], "result": request["method"] }));
        }
        for (name, call) in calls {
            assert_eq!(call.join().unwrap().unwrap(), name);
        }
    });
}

#[test]
fn a_call_left_waiting_as_the_stream_ends_hears_why() {
    let (connection, events) = connection();
    let (carried, mut far) = stream("the machine went away");
    connection.reopen_carried(carried);
    let (answer, ()) = meanwhile(
        || connection.call("ping", Value::Null),
        move || {
            far.asked();
            far.goes();
        },
    );
    let why = "the connection closed: the machine went away";
    assert_eq!(answer.unwrap_err(), why);
    assert_eq!(next(&events), (CLOSED.to_string(), json!(why)));
}

#[test]
fn opens_again_after_its_stream_goes_and_tells_the_owner_once_each_time() {
    let (connection, events) = connection();
    for pong in [1, 2] {
        let (carried, mut far) = stream("");
        connection.reopen_carried(carried);
        assert_eq!(connection.opening(), pong);
        let (answer, _) = meanwhile(
            || connection.call("ping", Value::Null),
            move || {
                far.answers(json!({ "pong": pong }));
                far.goes();
            },
        );
        assert_eq!(answer.unwrap()["pong"], pong);
        assert_eq!(next(&events).0, CLOSED);
        assert!(!connection.is_alive());
    }
    // Every reader holds the connection, so the events end with the last.
    drop(connection);
    assert_eq!(events.iter().count(), 0);
}

#[test]
fn closing_an_opening_leaves_the_one_that_replaced_it() {
    let (connection, _events) = connection();
    let (carried, _first) = stream("");
    connection.reopen_carried(carried);
    let first = connection.opening();
    let (carried, _second) = stream("");
    connection.reopen_carried(carried);
    connection.close_opening(first);
    assert!(connection.is_alive());
    connection.close_opening(connection.opening());
    assert!(!connection.is_alive());
}

#[test]
fn screen_reports_require_support_on_each_opening() {
    let (connection, _events) = connection();
    connection.on_screen(Some(vec!["run".into()]));
    for supported in [true, false, true] {
        let (carried, mut far) = stream("");
        connection.reopen_carried(carried);
        let (answer, _) = meanwhile(
            || connection.hello(json!({"can":["onScreen"]}), PATIENCE),
            || {
                far.answers(if supported {
                    json!({"can":["onScreen"]})
                } else {
                    json!({})
                })
            },
        );
        answer.unwrap();
        let (answer, asked) = meanwhile(
            || connection.call("barrier", Value::Null),
            || {
                let mut methods = Vec::new();
                loop {
                    let request = far.answers(Value::Null);
                    if request["method"] == "barrier" {
                        break;
                    }
                    methods.push(request["params"].clone());
                }
                methods
            },
        );
        answer.unwrap();
        if supported {
            assert_eq!(asked, [json!({"onScreen":["run"]})]);
        } else {
            assert!(asked.is_empty());
        }
    }
    connection.close();
}

#[test]
fn the_hello_after_a_drop_names_where_it_was_and_the_rest_is_heard() {
    let (connection, events) = connection();
    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    let (answer, asked) = meanwhile(
        || connection.hello(json!({ "client": "c" }), PATIENCE),
        || {
            let asked = far.answers(json!({ "instance": "i1", "seq": 4, "resumed": false }));
            far.says(json!({ "event": "tick", "payload": {}, "seq": 5 }));
            asked
        },
    );
    answer.unwrap();
    assert_eq!(asked["method"], "hello");
    assert_eq!(asked["params"], json!({ "client": "c" }));
    assert_eq!(next(&events).0, "tick");
    assert!(connection.keeps_sessions());
    far.goes();
    assert_eq!(next(&events).0, CLOSED);

    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    let (answer, asked) = meanwhile(
        || connection.hello(json!({ "client": "c" }), PATIENCE),
        || {
            let asked = far.answers(json!({ "instance": "i1", "seq": 5, "resumed": true }));
            far.says(json!({ "event": "missed", "payload": {}, "seq": 6 }));
            asked
        },
    );
    assert_eq!(answer.unwrap()["resumed"], true);
    assert_eq!(
        asked["params"]["resume"],
        json!({ "instance": "i1", "seq": 5 })
    );
    assert_eq!(next(&events).0, "missed");
    connection.close();
}

#[test]
fn a_pty_is_asked_for_from_its_next_byte_after_a_drop_and_one_gone_is_let_go_of() {
    let (connection, events) = connection();
    let (carried, far) = stream("");
    connection.reopen_carried(carried);
    let seen = Arc::new(Mutex::new(Vec::new()));
    connection.attach_output("pty-1", kept(&seen));
    connection.attach_output("pty-2", Box::new(|_| true));
    connection.attach_output("pty-3", Box::new(|_| true));
    let bytes = |id: &str, bytes: &[u8], offset: u64| {
        let mut line = serde_json::to_value(Message::output(id, bytes)).unwrap();
        line["payload"]["offset"] = json!(offset);
        line
    };
    far.says(bytes("pty-1", b"hel", 0));
    far.says(json!({ "event": SESSION_ENDED, "payload": { "id": "pty-3" } }));
    assert_eq!(next(&events).0, SESSION_ENDED);
    assert_eq!(connection.terminals(), ["pty-1", "pty-2"]);
    far.goes();
    assert_eq!(next(&events).0, CLOSED);

    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    let (gone, asked) = meanwhile(
        || connection.reattach_terminals(None),
        || {
            let first = far.asked();
            far.says(bytes("pty-1", b"lo", 3));
            far.says(json!({ "id": first["id"], "result": {} }));
            let second = far.asked();
            far.says(json!({ "id": second["id"], "error": "no such session pty-2" }));
            [first, second]
        },
    );
    assert_eq!(asked[0]["method"], "pty_attach");
    assert_eq!(asked[0]["params"], json!({ "id": "pty-1", "from": 3 }));
    assert_eq!(asked[1]["params"], json!({ "id": "pty-2", "from": 0 }));
    assert_eq!(gone, ["pty-2"]);
    assert_eq!(connection.terminals(), ["pty-1"]);
    assert_eq!(seen.lock().unwrap().as_slice(), b"hello");
    connection.close();
}

#[test]
fn the_clients_a_hello_answer_lists_are_told_ahead_of_the_events_after_it() {
    let (connection, events) = connection();
    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    let (answer, _) = meanwhile(
        || connection.hello(json!({}), PATIENCE),
        || {
            far.answers(json!({
                "instance": "i1",
                "seq": 4,
                "clients": [{ "client": "c-s", "label": "studio", "since": 1 }],
            }));
            far.says(json!({ "event": "tick", "payload": {}, "seq": 5 }));
        },
    );
    answer.unwrap();
    let (event, payload) = next(&events);
    assert_eq!(event, CLIENTS);
    assert_eq!(payload["clients"][0]["label"], "studio");
    assert_eq!(next(&events).0, "tick");
    connection.close();
}

#[test]
fn what_a_hello_answer_says_of_the_daemon_is_kept_accepted_or_refused() {
    let (connection, _events) = connection();
    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    assert!(connection.about().is_none());
    let (answer, ()) = meanwhile(
        || connection.hello(json!({}), PATIENCE),
        || {
            let asked = far.asked();
            far.says(json!({
                "id": asked["id"],
                "error": "too old",
                "about": { "waiting": "0.9.4", "running": { "integrated": 2, "ptys": 1 } },
            }));
        },
    );
    assert_eq!(answer.unwrap_err(), "too old");
    let about = connection.about().unwrap();
    assert_eq!(about["waiting"], "0.9.4");
    assert_eq!(about["running"]["integrated"], 2);

    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    assert!(connection.about().is_none());
    let (answer, _) = meanwhile(
        || connection.hello(json!({}), PATIENCE),
        || far.answers(json!({ "protocol": 1 })),
    );
    answer.unwrap();
    assert!(connection.about().is_none());
    connection.close();
}

#[test]
fn a_streams_last_words_are_waited_for_only_once_it_is_over() {
    let (connection, events) = connection();
    let (
        Carried {
            reader,
            writer,
            end,
            ..
        },
        far,
    ) = stream("");
    connection.reopen_over(
        reader,
        writer,
        end,
        Arc::new(|over| if over { "over" } else { "up" }.to_string()),
    );
    let error = connection
        .call_within("ping", Value::Null, Duration::from_millis(10))
        .unwrap_err();
    assert_eq!(error, "no answer to ping in time: up");
    far.goes();
    assert_eq!(
        next(&events),
        (CLOSED.to_string(), json!("the connection closed: over"))
    );
}

#[test]
fn an_answer_after_its_call_gave_up_is_ignored_and_the_next_call_gets_its_own() {
    let (connection, _events) = connection();
    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    let error = connection
        .call_within("slow", Value::Null, Duration::from_millis(10))
        .unwrap_err();
    assert_eq!(error, "no answer to slow in time");
    let late = far.asked();
    assert_eq!(late["method"], "slow");

    // The late answer arrives while the next call is waiting for its own.
    let (answer, asked) = meanwhile(
        || connection.call("ping", Value::Null),
        || {
            let asked = far.asked();
            far.says(json!({ "id": late["id"], "result": "late" }));
            far.says(json!({ "id": asked["id"], "result": "pong" }));
            asked
        },
    );
    assert_eq!(asked["method"], "ping");
    assert_eq!(answer.unwrap(), "pong");
    assert!(connection.is_alive());
    connection.close();
}

#[test]
fn a_closed_stream_leaves_a_sent_answer_unsettled() {
    let (connection, _events) = connection();
    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    let (answer, _) = meanwhile(
        || connection.call_within("integrated_reply", json!({}), PATIENCE),
        || {
            far.asked();
            far.goes();
        },
    );
    assert!(unanswered(&answer.unwrap_err()));
}

#[test]
fn a_timeout_leaves_a_sent_answer_unsettled() {
    let (connection, _events) = connection();
    let (carried, mut far) = stream("");
    connection.reopen_carried(carried);
    let error = connection
        .call_within("integrated_reply", json!({}), Duration::ZERO)
        .unwrap_err();
    assert_eq!(far.asked()["method"], "integrated_reply");
    assert!(unanswered(&error));
    connection.close();
}

#[test]
fn a_peer_refusal_is_distinct_from_an_unanswered_call() {
    let (connection, _events) = connection();
    assert!(connection.call_answer("project_info", Value::Null).is_err());
    let (carried, mut far) = stream("gone");
    connection.reopen_carried(carried);
    let (answer, ()) = meanwhile(
        || connection.call_answer("project_info", Value::Null),
        move || {
            let asked = far.asked();
            far.says(json!({ "id": asked["id"], "error": "not connected" }));
        },
    );
    assert_eq!(answer.unwrap().unwrap_err(), "not connected");
}

#[test]
fn cloning_follows_the_latest_greeting() {
    let mut place = Place::default();
    assert!(!place.clone_repository);
    place.settle(&json!({"can":["cloneRepository"]}));
    assert!(place.clone_repository);
    place.settle(&json!({"can":[]}));
    assert!(!place.clone_repository);
}
