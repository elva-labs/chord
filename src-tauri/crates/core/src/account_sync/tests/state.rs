use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::account_crypto::wire::Id;
use crate::account_sync::body::Stamp;
use crate::account_sync::state::{Error, Folder, Setup, State};
use crate::scratch::Scratch;

const FROZEN: &str = include_str!("../../../fixtures/account-sync/sync-v1.json");
const FROZEN_PROJECTS: &str = include_str!("../../../fixtures/account-sync/sync-v1-projects.json");
const NEWER: &str = include_str!("../../../fixtures/account-sync/sync-newer.json");

fn id(n: u8) -> Id {
    Id::from([n; 16])
}

#[test]
fn the_first_form_of_the_state_reads_as_it_was_written() {
    let state = State::read(FROZEN).unwrap();
    assert_eq!(state.setup, Setup::Done);
    assert_eq!(state.feed, 42);
    assert_eq!(state.clock.last(), Stamp::new(1_764_316_800_000, 3));
    assert!(state.switches.look);
    assert!(!state.switches.agents_and_preferences);
    let look = state.mirror("look", "main").unwrap();
    assert_eq!(look.version, 7);
    assert_eq!(look.body.fields["palette"].value, json!("amber"));
    assert_eq!(look.body.fields["palette"].device, id(4));
    assert_eq!(look.seen["palette"], json!("amber"));
    assert!(look.pending.contains("palette"));
    assert_eq!(look.changed_at, 1_764_316_800_000);
    let written: Value = serde_json::from_str(&state.text()).unwrap();
    let frozen: Value = serde_json::from_str(FROZEN).unwrap();
    assert_eq!(written, frozen, "it is written back as it was");
}

#[test]
fn what_a_newer_build_added_is_read_past_and_kept() {
    let state = State::read(NEWER).unwrap();
    assert!(!state.switches.look);
    assert!(state.mirror("theme", "Q2hvcmQgZGV2aWNlIGlkMQ").is_some());
    let written: Value = serde_json::from_str(&state.text()).unwrap();
    let newer: Value = serde_json::from_str(NEWER).unwrap();
    assert_eq!(written, newer);
}

#[test]
fn frozen_sessions_off_and_project_mirror_round_trip_through_current_and_previous_readers() {
    use serde::{Deserialize, Serialize};
    use serde_json::Map;
    use std::collections::BTreeMap;

    // Shape of the previous build's Switches before `sessions` existed:
    // unknown switches land in `rest` via `#[serde(flatten)]`.
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PreviousSwitches {
        look: bool,
        agents_and_preferences: bool,
        #[serde(flatten)]
        rest: Map<String, Value>,
    }
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PreviousState {
        format: u32,
        switches: PreviousSwitches,
        records: BTreeMap<String, BTreeMap<String, Value>>,
        #[serde(flatten)]
        rest: Map<String, Value>,
    }

    // Current reader reads the frozen fixture cleanly and writes it back identically.
    let current = State::read(FROZEN_PROJECTS).unwrap();
    assert!(!current.switches.sessions);
    let mirror = current
        .mirror("project", "e5d71e283c793e024d82383efb394988")
        .unwrap();
    assert_eq!(mirror.version, 2);
    assert_eq!(
        mirror.body.fields["identity"].value,
        json!({ "remote": "github.com/elva-labs/chord" })
    );
    assert_eq!(mirror.body.fields["sync"].value, json!(true));
    let written: Value = serde_json::from_str(&current.text()).unwrap();
    let frozen: Value = serde_json::from_str(FROZEN_PROJECTS).unwrap();
    assert_eq!(written, frozen);

    // Previous build's reader preserves `switches.sessions: false` and the
    // populated `project` mirror verbatim across read -> save -> current read.
    let older: PreviousState = serde_json::from_str(FROZEN_PROJECTS).unwrap();
    assert_eq!(older.switches.rest.get("sessions"), Some(&json!(false)));
    assert!(older.records["project"].contains_key("e5d71e283c793e024d82383efb394988"));
    let older_saved = serde_json::to_string_pretty(&older).unwrap();
    let back = State::read(&older_saved).unwrap();
    assert_eq!(back, current);
}

#[test]
fn a_state_of_a_newer_form_or_a_damaged_one_is_not_used() {
    assert_eq!(
        State::read(r#"{"format": 2, "feed": "anything"}"#),
        Err(Error::Newer(2))
    );
    for bad in [
        "",
        "[]",
        "{}",
        r#"{"format": 1, "feed": "x"}"#,
        "{\"format\": 1",
    ] {
        assert_eq!(State::read(bad), Err(Error::Corrupt), "{bad}");
    }
}

#[test]
fn a_switch_missing_from_the_file_is_on() {
    let state = State::read(r#"{"format": 1, "switches": {}}"#).unwrap();
    assert!(state.switches.look && state.switches.agents_and_preferences);
    assert_eq!(state.setup, Setup::Fresh);
    assert_eq!(State::read(r#"{"format": 1}"#).unwrap(), State::default());
}

#[test]
fn each_account_has_a_folder_of_its_own_under_the_apps_folder() {
    let home = Scratch::new("sync-state-folder");
    let folder = Folder::new(&home, &id(1));
    assert_eq!(
        folder.path(),
        home.join(".chord")
            .join("account")
            .join("01010101010101010101010101010101")
    );
    assert_ne!(Folder::new(&home, &id(2)).path(), folder.path());
}

#[test]
fn a_saved_state_is_read_back_and_nothing_is_left_beside_it() {
    let home = Scratch::new("sync-state-save");
    let folder = Folder::new(&home, &id(1));
    let mut locked = folder.lock().unwrap();
    assert_eq!(*locked.state, State::default());
    locked.state.feed = 5;
    locked.state.mirror_mut("prefs", "main").version = 3;
    locked.save().unwrap();
    drop(locked);
    let state = folder.peek().unwrap();
    assert_eq!(state.feed, 5);
    assert_eq!(state.mirror("prefs", "main").unwrap().version, 3);
    let mut names: Vec<String> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["sync.json", "sync.lock"]);
}

#[test]
fn a_second_holder_of_the_lock_waits_and_reads_the_first_ones_change() {
    let home = Scratch::new("sync-state-lock");
    let folder = Folder::new(&home, &id(1));
    let mut first = folder.lock().unwrap();
    let (asked, waiting) = mpsc::channel();
    let second = {
        let folder = folder.clone();
        std::thread::spawn(move || {
            asked.send(()).unwrap();
            let mut locked = folder.lock().unwrap();
            locked.state.feed += 1;
            locked.save().unwrap();
        })
    };
    waiting.recv().unwrap();
    first.state.feed += 10;
    first.save().unwrap();
    drop(first);
    second.join().unwrap();
    assert_eq!(folder.peek().unwrap().feed, 11);
}

/// How often the state in `folder` was parsed so far.
pub(super) fn parsed(folder: &Folder) -> u64 {
    crate::tally::reads_under(&folder.path().join("sync.json"))
}

/// Waits until looking at the state parses nothing: on a system that gives
/// a file no number, one just written is not told from the next.
pub(super) fn known(folder: &Folder) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let before = parsed(folder);
        folder.peek().unwrap();
        if parsed(folder) == before {
            return;
        }
        assert!(Instant::now() < deadline, "every look parses the state");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_state_that_did_not_change_is_parsed_once() {
    let home = Scratch::new("sync-state-parsed");
    let folder = Folder::new(&home, &id(1));
    folder.lock().unwrap().save().unwrap();
    known(&folder);
    let before = parsed(&folder);
    for _ in 0..50 {
        folder.peek().unwrap();
        folder.clone().peek().unwrap();
        folder.lock().unwrap();
    }
    assert_eq!(parsed(&folder), before);
}

#[test]
fn a_state_another_process_wrote_is_read_again() {
    let home = Scratch::new("sync-state-elsewhere");
    let folder = Folder::new(&home, &id(1));
    // It shares nothing with the first, as an engine in another process.
    let elsewhere = Folder::new(&home, &id(1));
    for feed in 1..=9 {
        let mut locked = elsewhere.lock().unwrap();
        locked.state.feed = feed;
        locked.save().unwrap();
        drop(locked);
        assert_eq!(folder.peek().unwrap().feed, feed);
        assert_eq!(folder.lock().unwrap().state.feed, feed);
    }
    std::fs::remove_file(folder.path().join("sync.json")).unwrap();
    assert_eq!(*folder.peek().unwrap(), State::default());
}

#[test]
fn a_change_that_was_not_saved_is_seen_by_no_one_else() {
    let home = Scratch::new("sync-state-unsaved");
    let folder = Folder::new(&home, &id(1));
    let mut locked = folder.lock().unwrap();
    locked.state.feed = 5;
    locked.save().unwrap();
    locked.state.feed = 6;
    assert_eq!(folder.peek().unwrap().feed, 5);
    drop(locked);
    assert_eq!(folder.peek().unwrap().feed, 5);
    assert_eq!(folder.lock().unwrap().state.feed, 5);
}

#[test]
fn what_was_set_aside_is_kept_in_order() {
    let home = Scratch::new("sync-state-aside");
    let folder = Folder::new(&home, &id(1));
    folder
        .lock()
        .unwrap()
        .set_aside(1, json!({"look": {"palette": "rose"}}))
        .unwrap();
    folder
        .lock()
        .unwrap()
        .set_aside(2, json!({"prefs": {"chime": true}}))
        .unwrap();
    let aside = folder.aside();
    assert_eq!(aside.len(), 2);
    assert_eq!(aside[0]["values"]["look"]["palette"], "rose");
    assert_eq!(aside[1]["at"], 2);
}
