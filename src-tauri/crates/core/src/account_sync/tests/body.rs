use serde_json::{json, Value};

use crate::account_crypto::wire::Id;
use crate::account_sync::body::{Body, Entry, Stamp};
use crate::account_sync::clock::{Clock, MARGIN_MS};

fn id(n: u8) -> Id {
    Id::from([n; 16])
}

fn entry(value: Value, ms: u64, counter: u16, device: u8) -> Entry {
    Entry::new(value, Stamp::new(ms, counter), id(device))
}

#[test]
fn a_time_is_sixteen_digits_a_hyphen_and_four_hex_digits() {
    let stamp = Stamp::new(1_764_316_800_000, 3);
    assert_eq!(stamp.to_string(), "0001764316800000-0003");
    assert_eq!(Stamp::parse("0001764316800000-0003"), Some(stamp));
    assert_eq!(
        Stamp::parse("0001764316800000-00fF"),
        Some(Stamp::new(1_764_316_800_000, 255))
    );
    for bad in [
        "",
        "1764316800000-0003",
        "0001764316800000-003",
        "0001764316800000_0003",
        "000176431680000x-0003",
        "0001764316800000-00g3",
        "+001764316800000-0003",
        "0001764316800000-0003-1",
    ] {
        assert_eq!(Stamp::parse(bad), None, "{bad}");
    }
}

#[test]
fn the_next_time_carries_into_the_milliseconds_when_the_counter_is_full() {
    assert_eq!(Stamp::new(5, 7).next(), Stamp::new(5, 8));
    assert_eq!(Stamp::new(5, u16::MAX).next(), Stamp::new(6, 0));
}

#[test]
fn the_design_example_reads_and_writes_back_the_same() {
    let text = r#"{"fields": {"palette": {"v": "dusk", "t": "0001764316800000-0003", "d": "Q2hvcmQgZGV2aWNlIGlkMQ"}}}"#;
    let body = Body::read(text.as_bytes()).unwrap();
    let palette = &body.fields["palette"];
    assert_eq!(palette.value, json!("dusk"));
    assert_eq!(palette.stamp, Stamp::new(1_764_316_800_000, 3));
    assert_eq!(palette.device.to_string(), "Q2hvcmQgZGV2aWNlIGlkMQ");
    let back: Value = serde_json::from_slice(&body.to_json()).unwrap();
    let first: Value = serde_json::from_str(text).unwrap();
    assert_eq!(back, first);
}

#[test]
fn a_device_id_that_is_not_sixteen_bytes_leaves_the_entry_out() {
    // The design's own example names a device of 17 bytes.
    let text = r#"{"fields": {"palette": {"v": "dusk", "t": "0001764316800000-0003", "d": "Q2hvcmQgZGV2aWNlIGlkIDE"}}}"#;
    assert!(Body::read(text.as_bytes()).unwrap().fields.is_empty());
}

#[test]
fn what_a_newer_chord_wrote_is_kept_and_written_back() {
    let text = json!({
        "fields": {
            "palette": {"v": "dusk", "t": "0001764316800000-0003", "d": id(4).to_string(), "why": "picked"},
            "glow": {"v": {"on": true}, "t": "0001764316800000-0004", "d": id(4).to_string()}
        },
        "schemaNote": [1, 2]
    });
    let body = Body::from_value(&text).unwrap();
    assert_eq!(body.to_value(), text);
}

#[test]
fn an_entry_whose_time_or_device_does_not_parse_is_absent() {
    let text = json!({"fields": {
        "a": {"v": 1, "t": "yesterday", "d": id(4).to_string()},
        "b": {"v": 1, "t": "0001764316800000-0003", "d": "short"},
        "c": {"t": "0001764316800000-0003", "d": id(4).to_string()},
        "d": "not an entry",
        "e": {"v": null, "t": "0001764316800000-0003", "d": id(4).to_string()}
    }});
    let body = Body::from_value(&text).unwrap();
    assert_eq!(body.fields.keys().collect::<Vec<_>>(), vec!["e"]);
    assert_eq!(body.fields["e"].value, Value::Null);
}

#[test]
fn bytes_that_are_not_a_map_of_fields_are_not_a_body() {
    for bad in [&b"[]"[..], b"\"x\"", b"{\"fields\": 3}", b"not json", b""] {
        assert!(Body::read(bad).is_err());
    }
    assert!(Body::read(b"{}").unwrap().fields.is_empty());
}

#[test]
fn the_higher_time_wins_and_the_device_breaks_a_tie() {
    let mut ours = Body::default();
    ours.fields
        .insert("a".into(), entry(json!("ours"), 10, 0, 2));
    ours.fields
        .insert("b".into(), entry(json!("ours"), 10, 0, 2));
    ours.fields
        .insert("c".into(), entry(json!("ours"), 10, 0, 5));
    ours.fields
        .insert("d".into(), entry(json!("ours"), 10, 1, 2));
    let mut theirs = Body::default();
    theirs
        .fields
        .insert("a".into(), entry(json!("theirs"), 11, 0, 1));
    theirs
        .fields
        .insert("b".into(), entry(json!("theirs"), 10, 0, 3));
    theirs
        .fields
        .insert("c".into(), entry(json!("theirs"), 10, 0, 3));
    theirs
        .fields
        .insert("d".into(), entry(json!("theirs"), 10, 0, 9));
    theirs
        .fields
        .insert("e".into(), entry(json!("theirs"), 1, 0, 1));
    let taken = ours.merge(&theirs);
    assert_eq!(taken, vec!["a", "b", "e"]);
    let value = |name: &str| ours.fields[name].value.clone();
    assert_eq!(value("a"), json!("theirs"));
    assert_eq!(value("b"), json!("theirs"));
    assert_eq!(value("c"), json!("ours"));
    assert_eq!(value("d"), json!("ours"));
    assert_eq!(value("e"), json!("theirs"));
}

#[test]
fn merging_is_the_same_whichever_side_merges() {
    let mut one = Body::default();
    one.fields.insert("a".into(), entry(json!(1), 10, 0, 2));
    one.fields.insert("b".into(), entry(json!(1), 12, 0, 2));
    let mut two = Body::default();
    two.fields.insert("a".into(), entry(json!(2), 10, 0, 3));
    two.fields.insert("b".into(), entry(json!(2), 11, 0, 3));
    let mut left = one.clone();
    left.merge(&two);
    let mut right = two.clone();
    right.merge(&one);
    assert_eq!(left, right);
    assert!(left.merge(&two).is_empty(), "merging again takes nothing");
}

#[test]
fn the_clock_never_goes_backwards() {
    let mut clock = Clock::default();
    assert_eq!(clock.tick(1_000), Stamp::new(1_000, 0));
    assert_eq!(clock.tick(1_000), Stamp::new(1_000, 1));
    assert_eq!(
        clock.tick(900),
        Stamp::new(1_000, 2),
        "a wall clock set back"
    );
    assert_eq!(clock.tick(2_000), Stamp::new(2_000, 0));
    clock.observe(Stamp::new(5_000, 7), 4_000);
    assert_eq!(clock.tick(4_500), Stamp::new(5_000, 8));
    let kept: Clock = serde_json::from_value(serde_json::to_value(clock).unwrap()).unwrap();
    assert_eq!(kept, clock, "the clock is kept as its last time");
}

#[test]
fn a_time_beyond_the_margin_does_not_move_the_clock() {
    let now = 1_000_000;
    let mut clock = Clock::default();
    clock.tick(now);
    let far = Stamp::new(now + MARGIN_MS + 1, 0);
    clock.observe(far, now);
    assert_eq!(clock.last(), Stamp::new(now, 0));
    let near = Stamp::new(now + MARGIN_MS, 0);
    clock.observe(near, now);
    assert_eq!(clock.last(), near, "the margin's own edge is inside it");
}

#[test]
fn a_change_over_an_entry_beyond_the_margin_is_written_just_past_it() {
    let now = 1_000_000;
    let mut clock = Clock::default();
    clock.tick(now);
    let far = entry(json!("far"), now + MARGIN_MS + 5, u16::MAX, 9);
    let stamp = clock.stamp_over(Some(&far), now);
    assert_eq!(stamp, Stamp::new(now + MARGIN_MS + 6, 0));
    assert_eq!(clock.last(), Stamp::new(now, 0), "the clock stays");
    let near = entry(json!("near"), now + 50, 3, 9);
    assert_eq!(clock.stamp_over(Some(&near), now), Stamp::new(now + 50, 4));
    assert_eq!(clock.stamp_over(None, now), Stamp::new(now + 50, 5));
}

#[test]
fn the_highest_time_has_none_lower_after_it() {
    let top = Stamp::parse("9999999999999999-ffff").unwrap();
    assert_eq!(top.next(), top);
    let carry = Stamp::parse("9999999999999998-ffff").unwrap();
    assert_eq!(carry.next().to_string(), "9999999999999999-0000");
    let mut clock = Clock::default();
    let entry = Entry::new(json!("rose"), top, id(3));
    let over = clock.stamp_over(Some(&entry), 1_764_316_800_000);
    assert!(over >= top, "never lower than the entry it replaces");
}

#[test]
fn an_entry_that_does_not_read_is_kept_until_a_field_is_written_over_it() {
    let json = json!({"fields": {
        "palette": {"v": "rose", "t": "1764316800000.5", "d": "Q2hvcmQgZGV2aWNlIGlkIDE"},
        "look": {"v": "modern", "t": "0001764316800000-0000", "d": "AwMDAwMDAwMDAwMDAwMDAw"},
    }});
    let body = Body::from_value(&json).unwrap();
    assert!(
        !body.fields.contains_key("palette"),
        "absent from the merge"
    );
    assert_eq!(
        body.to_value()["fields"]["palette"],
        json["fields"]["palette"],
        "and written back as it came"
    );
    let mut older = Body::default();
    older
        .fields
        .insert("look".into(), entry(json!("terminal"), 1, 0, 2));
    older.merge(&body);
    assert_eq!(
        older.to_value()["fields"]["palette"],
        json["fields"]["palette"],
        "kept through a merge"
    );
    older.set("palette", entry(json!("amber"), 2, 0, 2));
    assert_eq!(older.to_value()["fields"]["palette"]["v"], json!("amber"));
    assert!(older.unread.is_empty());
    let mut kept = older.clone();
    kept.merge(&body);
    assert_eq!(
        kept.to_value()["fields"]["palette"]["v"],
        json!("amber"),
        "one that does not read takes no field that has an entry"
    );
}
