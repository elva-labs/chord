use serde_json::json;

use super::*;
use crate::account_records::tests::Bench;

const HINT: &str = "phoneNotifications";

fn shown(id: &str) -> Change {
    Change {
        shown: Some(id.into()),
        ..Change::default()
    }
}

fn switch(on: bool) -> Change {
    Change {
        on: Some(on),
        ..Change::default()
    }
}

fn hints(on: Option<bool>, shown: &[&str]) -> Hints {
    Hints {
        on,
        shown: shown.iter().map(|id| id.to_string()).collect(),
    }
}

fn file(bench: &Bench) -> PathBuf {
    path(&bench.client)
}

fn version(bench: &Bench) -> u64 {
    let state = bench.desk.server.state();
    state
        .records
        .get(&(HINTS.to_string(), MAIN.to_string()))
        .map_or(0, |record| record.version)
}

#[test]
fn nothing_is_known_before_the_records_were_read() {
    let bench = Bench::new();
    assert_eq!(read(&bench.reader).unwrap(), None);
    bench.reader.refresh().unwrap();
    assert_eq!(read(&bench.reader).unwrap(), Some(Hints::default()));
}

#[test]
fn a_record_of_a_later_chord_is_neither_read_nor_written() {
    let bench = Bench::new();
    let mut record = bench.sealed(HINTS, MAIN, 1, 1, json!({"on": true}));
    record.schema = SCHEMA + 1;
    bench.put(record);
    bench.reader.refresh().unwrap();
    assert_eq!(read(&bench.reader).unwrap(), None);
    change(&bench.reader, &shown(HINT)).unwrap();
    send(&bench.reader).unwrap();
    assert_eq!(version(&bench), 1);
}

#[test]
fn a_hint_shown_stands_at_once_and_reaches_the_account_later() {
    let bench = Bench::new();
    bench.put(bench.sealed(HINTS, MAIN, 1, 1, json!({"shown.team": true})));
    bench.reader.refresh().unwrap();
    change(&bench.reader, &shown(HINT)).unwrap();
    let both = Some(hints(None, &[HINT, "team"]));
    assert_eq!(read(&bench.reader).unwrap(), both);
    assert!(!fs::read_to_string(file(&bench)).unwrap().contains(HINT));

    // A restart with no network keeps it, and the next try sends it.
    let reader = Reader::new(bench.client.clone());
    assert_eq!(read(&reader).unwrap(), both);
    send(&reader).unwrap();
    assert_eq!(version(&bench), 2);

    // Sent but not read back: it still stands, and is not written twice.
    assert_eq!(read(&reader).unwrap(), both);
    send(&reader).unwrap();
    assert_eq!(version(&bench), 2);

    reader.refresh().unwrap();
    send(&reader).unwrap();
    assert_eq!(read(&reader).unwrap(), both);
    assert!(!file(&bench).exists());
    assert_eq!(version(&bench), 2);
}

#[test]
fn the_later_switch_wins_and_what_was_shown_elsewhere_stays() {
    let bench = Bench::new();
    bench.reader.refresh().unwrap();
    change(&bench.reader, &switch(false)).unwrap();
    // A computer wrote the record meanwhile, long before this phone's clock.
    bench.put(bench.sealed(
        HINTS,
        MAIN,
        1,
        1,
        json!({"on": true, "shown.browser": true}),
    ));
    send(&bench.reader).unwrap();
    bench.reader.refresh().unwrap();
    assert_eq!(
        read(&bench.reader).unwrap(),
        Some(hints(Some(false), &["browser"]))
    );

    // One written after the phone's own is the one that stands.
    let later = (bench.client.phone_now() + 60) * 1000;
    change(&bench.reader, &switch(true)).unwrap();
    bench.put(bench.sealed(HINTS, MAIN, 3, later, json!({"on": false})));
    bench.reader.refresh().unwrap();
    assert_eq!(read(&bench.reader).unwrap().unwrap().on, Some(false));
    send(&bench.reader).unwrap();
    assert_eq!(version(&bench), 3);
    assert!(!file(&bench).exists());
}

#[test]
fn a_hint_already_known_as_shown_is_not_written_again() {
    let bench = Bench::new();
    bench.put(bench.sealed(HINTS, MAIN, 1, 1, json!({"shown.phoneNotifications": true})));
    bench.reader.refresh().unwrap();
    change(&bench.reader, &shown(HINT)).unwrap();
    assert!(!file(&bench).exists());
    assert!(change(&bench.reader, &shown("not an id")).is_err());
}
