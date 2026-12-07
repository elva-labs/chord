use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde_json::Value;

use super::*;
use crate::events::Sink;
use crate::scratch::Scratch;

#[derive(Default)]
struct Told(Mutex<Vec<(String, Value)>>);

impl Sink for Told {
    fn emit(&self, event: &str, payload: Value) {
        self.0.lock().unwrap().push((event.to_string(), payload));
    }
}

impl Told {
    fn all(&self) -> Vec<(String, Value)> {
        self.0.lock().unwrap().clone()
    }
}

const ID: &str = "1a2b3c4d-5e6f-4081-9a2b-3c4d5e6f7a81";
const TOKEN: &str = "0b4c2a5e-77d1-4e39-9a51-6f3f0e2c1d10";

/// A line of the session log as `agy`'s hooks write it.
fn line(event: &str, more: &str) -> String {
    format!(r#"{{"conversationId":"{ID}","hookEventName":"{event}"{more}}}"#)
}

fn append(home: &Path, lines: &[String]) {
    use std::io::Write;
    let log = crate::hook::activity_path(home);
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

fn osc(message: &str) -> Vec<u8> {
    format!("\x1b]9;{message}\x07").into_bytes()
}

fn kinds(told: &Told) -> Vec<(String, bool)> {
    told.all()
        .into_iter()
        .filter(|(event, _)| event == crate::activity::SESSION_EVENT)
        .map(|(_, value)| {
            (
                value["kind"].as_str().unwrap().to_string(),
                value["cut"] == true,
            )
        })
        .collect()
}

fn watching(home: &Path, told: &Arc<Told>, session: Option<&str>, alive: Arc<AtomicBool>) -> Watch {
    watch(WatchCtx {
        sink: Arc::clone(told) as Arc<dyn Sink>,
        alive: Box::new(move || alive.load(Ordering::SeqCst)),
        home: home.to_path_buf(),
        pty_id: "pty-7".into(),
        token: Some(TOKEN.into()),
        session: session.map(str::to_string),
        folder: home.join("project"),
        config_dir: None,
        started: 0,
    })
}

#[test]
fn both_messages_are_read_across_reads_and_among_other_bytes() {
    let mut pending = Vec::new();
    let mut found = messages(
        &mut pending,
        b"plain \x1b]0;title\x07 \x1b]9;Antigravity CLI is re",
    );
    assert!(found.is_empty());
    found.extend(messages(
        &mut pending,
        b"ady for input\x07\x1b]8;;http://x\x07link",
    ));
    found.extend(messages(&mut pending, b"\x1b"));
    found.extend(messages(
        &mut pending,
        b"]9;Antigravity CLI needs tool confirmation\x1b\\ more",
    ));
    assert_eq!(found, [READY, NEEDS_CONFIRMATION]);
    assert!(pending.is_empty());
}

#[test]
fn a_permission_and_a_cancelled_turn_are_told_and_a_heard_end_is_not() {
    let home = Scratch::new("agy-pty");
    let told = Arc::new(Told::default());
    let mut output = watching(&home, &told, Some(ID), Arc::new(AtomicBool::new(false)));

    // A turn that ends through its hook: the message after it says nothing.
    append(&home, &[line("PreInvocation", r#","invocationNum":0"#)]);
    output(&osc(NEEDS_CONFIRMATION));
    append(
        &home,
        &[
            line("PreInvocation", r#","invocationNum":1"#),
            line("Stop", r#","terminationReason":"NO_TOOL_CALL""#),
        ],
    );
    output(&osc(READY));
    // A failed turn likewise.
    append(
        &home,
        &[
            line("PreInvocation", r#","invocationNum":0"#),
            line("Stop", r#","terminationReason":"ERROR""#),
        ],
    );
    output(&osc(READY));
    // A turn cut short leaves its prompt the last word.
    append(&home, &[line("PreInvocation", r#","invocationNum":0"#)]);
    output(&osc(READY));
    // Another conversation's lines are not this one's.
    append(
        &home,
        &[
            r#"{"conversationId":"other","hookEventName":"PreInvocation","invocationNum":0}"#
                .to_string(),
        ],
    );
    output(&osc(READY));
    assert_eq!(
        kinds(&told),
        [
            ("permission".to_string(), false),
            ("stop".to_string(), true)
        ]
    );
    assert_eq!(told.all()[1].1["sessionId"], ID);
}

#[test]
fn a_new_session_is_identified_once_by_its_token_s_file() {
    let home = Scratch::new("agy-pty-id");
    let file = id_path(&home, TOKEN);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "left-by-an-earlier-run\n").unwrap();
    let told = Arc::new(Told::default());
    let alive = Arc::new(AtomicBool::new(true));
    let mut output = watching(&home, &told, None, Arc::clone(&alive));
    assert!(!file.exists(), "an earlier run's file goes");

    // Nothing is told before the id is known.
    append(&home, &[line("PreInvocation", r#","invocationNum":0"#)]);
    output(&osc(NEEDS_CONFIRMATION));
    assert!(told.all().is_empty());

    std::fs::write(&file, ID).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert!(told.all().is_empty(), "a line not yet whole is not read");
    std::fs::write(&file, format!("{ID}\n")).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while told.all().is_empty() {
        assert!(Instant::now() < until, "the id was never told");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (event, payload) = &told.all()[0];
    assert_eq!(event, crate::api::SESSION_IDENTIFIED);
    assert_eq!(payload["ptyId"], "pty-7");
    assert_eq!(payload["sessionId"], ID);
    assert!(!file.exists());
    alive.store(false, Ordering::SeqCst);

    // Then the prompt read before it counts, and a cancel is told.
    output(&osc(READY));
    assert_eq!(kinds(&told), [("stop".to_string(), true)]);
}

#[test]
fn an_id_that_is_not_one_is_not_taken() {
    let home = Scratch::new("agy-pty-bad-id");
    let file = home.join("id");
    for bad in ["", "\n", "a b\n", "../x\n"] {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(read_id(&file), None, "{bad:?}");
    }
    std::fs::write(&file, format!("{ID}\n")).unwrap();
    assert_eq!(read_id(&file).as_deref(), Some(ID));
}

/// A file a session that ended before its watch read it left goes once it
/// is a day old, when a watch starts; a fresh one stays.
#[test]
fn a_watch_clears_the_ids_left_longer_than_a_day() {
    let home = Scratch::new("antigravity-stale-ids");
    let dir = ids_dir(&home);
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("left-behind");
    let fresh = dir.join("still-starting");
    std::fs::write(&old, format!("{ID}\n")).unwrap();
    std::fs::write(&fresh, format!("{ID}\n")).unwrap();
    let two_days = std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(two_days)
        .unwrap();

    let told = Arc::new(Told::default());
    let alive = Arc::new(AtomicBool::new(false));
    let _watch = watching(&home, &told, Some(ID), alive);
    assert!(!old.exists());
    assert!(fresh.exists());
}

#[test]
fn a_subagent_s_stop_leaves_the_root_turn_open_until_the_root_ends() {
    let home = Scratch::new("agy-pty-subagent");
    let told = Arc::new(Told::default());
    let mut output = watching(&home, &told, Some(ID), Arc::new(AtomicBool::new(false)));
    let sub = "9f8e7d6c-5b4a-4081-9a2b-3c4d5e6f7a81";

    // Main starts, subagent starts and stops, then the user cancels the main turn.
    append(
        &home,
        &[
            format!(
                r#"{{"conversationId":"{ID}","rootConversationId":"{ID}","hookEventName":"PreInvocation","invocationNum":0}}"#
            ),
            format!(
                r#"{{"conversationId":"{sub}","rootConversationId":"{ID}","hookEventName":"PreInvocation","invocationNum":0}}"#
            ),
            format!(
                r#"{{"conversationId":"{sub}","rootConversationId":"{ID}","hookEventName":"Stop","terminationReason":"NO_TOOL_CALL"}}"#
            ),
            format!(
                r#"{{"conversationId":"{ID}","rootConversationId":"{ID}","hookEventName":"PreInvocation","invocationNum":2}}"#
            ),
        ],
    );
    output(&osc(READY));
    assert_eq!(kinds(&told), [("stop".to_string(), true)]);
    assert_eq!(told.all()[0].1["sessionId"], ID);
}
