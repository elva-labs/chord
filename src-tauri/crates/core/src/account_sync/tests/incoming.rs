use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::world::{palette, stamp, value_of, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_signin::http::Method;
use crate::account_sync::body::Stamp;
use crate::account_sync::clock::MARGIN_MS;
use crate::account_sync::{Skipped, Why};

/// The look record at the next version, written by device 3 with `fields`.
fn next_look(world: &World, fields: &[(&str, serde_json::Value, Stamp)]) {
    let version = world.version("look") + 1;
    let record = world.record("look", "main", version, 3, fields);
    world.server.state().put_raw(record);
}

#[test]
fn a_record_from_another_machine_is_applied_and_announced() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    next_look(&world, &[("palette", json!("indigo"), stamp(T0 + 50))]);
    let pulled = a.engine.pull(T0 + 100).unwrap();
    assert_eq!(pulled.applied, vec!["look"]);
    assert!(pulled.skipped.is_empty());
    assert_eq!(palette(&a), "indigo");
    let state = a.state();
    assert_eq!(state.feed, world.server.state().feed.len() as u64);
    assert_eq!(
        state.mirror("look", "main").unwrap().version,
        world.version("look")
    );
    assert!(
        !a.engine.note_local(T0 + 200).unwrap(),
        "an applied value is no local change"
    );
}

#[test]
fn a_record_that_does_not_open_is_skipped_and_reported_and_the_position_moves() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let version = world.version("look") + 1;
    let mut record = world.record(
        "look",
        "main",
        version,
        3,
        &[("palette", json!("rose"), stamp(T0 + 1))],
    );
    let mut bytes = record.body.take().unwrap().0;
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    record.body = Some(bytes.into());
    world.server.state().put_raw(record);
    let pulled = a.engine.pull(T0 + 100).unwrap();
    assert_eq!(
        pulled.skipped,
        vec![Skipped {
            kind: "look".into(),
            id: "main".into(),
            version,
            why: Why::DoesNotOpen
        }]
    );
    assert_eq!(palette(&a), "teal");
    assert_eq!(a.state().feed, world.server.state().feed.len() as u64);
}

#[test]
fn a_record_moved_to_another_kind_or_id_or_version_does_not_open() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let version = world.version("prefs") + 1;
    // Sealed as a look record and served as prefs.
    let mut moved = world.record(
        "look",
        "main",
        version,
        3,
        &[("chime", json!(true), stamp(T0 + 1))],
    );
    moved.kind = "prefs".into();
    world.server.state().put_raw(moved);
    // Sealed for another version than it is served at.
    let mut replayed = world.record(
        "look",
        "main",
        1,
        3,
        &[("palette", json!("rose"), stamp(T0 + 1))],
    );
    replayed.version = world.version("look") + 1;
    world.server.state().put_raw(replayed);
    let pulled = a.engine.pull(T0 + 100).unwrap();
    let why: Vec<_> = pulled
        .skipped
        .iter()
        .map(|s| (s.kind.as_str(), s.why))
        .collect();
    assert_eq!(
        why,
        vec![("prefs", Why::DoesNotOpen), ("look", Why::DoesNotOpen)]
    );
    assert!(!a.settings().chime);
    assert_eq!(palette(&a), "teal");
}

#[test]
fn untrusted_records_are_skipped_without_touching_the_settings() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let before = std::fs::read_to_string(a.settings.path()).ok();
    let look = world.version("look");
    let prefs = world.version("prefs");
    let chords = world.version("key-chords");
    let put = |record| world.server.state().put_raw(record);
    // Another id for a single kind.
    put(world.record(
        "look",
        "other",
        1,
        3,
        &[("palette", json!("rose"), stamp(T0 + 1))],
    ));
    // An older version than the one kept.
    put(world.record(
        "look",
        "main",
        look - 1,
        3,
        &[("palette", json!("rose"), stamp(T0 + 9))],
    ));
    // A newer schema.
    let mut newer = world.record("prefs", "main", prefs + 1, 3, &[]);
    newer.schema = 2;
    put(newer);
    // Over the size limit.
    let mut json = vec![b' '; 300 * 1024];
    json.extend_from_slice(b"{}");
    put(world.sealed("key-chords", "main", chords + 1, 3, &json));
    // Not a body.
    put(world.sealed("look", "main", look + 5, 3, b"[1, 2]"));
    let pulled = a.engine.pull(T0 + 100).unwrap();
    let mut why: Vec<_> = pulled
        .skipped
        .iter()
        .map(|s| (s.kind.clone(), s.why))
        .collect();
    why.sort_by_key(|(kind, why)| (kind.clone(), format!("{why:?}")));
    assert_eq!(
        why,
        vec![
            ("key-chords".to_string(), Why::TooLarge),
            ("look".to_string(), Why::NotABody),
            ("look".to_string(), Why::WrongId),
            ("prefs".to_string(), Why::NewerSchema),
        ],
        "the older version is overtaken in the feed by the one after it"
    );
    assert_eq!(std::fs::read_to_string(a.settings.path()).ok(), before);
    assert_eq!(a.state().feed, world.server.state().feed.len() as u64);
}

#[test]
fn a_version_that_goes_backwards_is_skipped() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let look = world.version("look");
    let older = world.record(
        "look",
        "main",
        look - 1,
        3,
        &[("palette", json!("rose"), stamp(T0 + 9))],
    );
    world
        .server
        .state()
        .records
        .insert(("look".into(), "main".into()), older);
    world
        .server
        .state()
        .feed
        .push(crate::account_api::fake::server::FeedItem::Record(
            "look".into(),
            "main".into(),
        ));
    let pulled = a.engine.pull(T0 + 100).unwrap();
    assert_eq!(pulled.skipped.len(), 1);
    assert_eq!(pulled.skipped[0].why, Why::Older);
    assert_eq!(palette(&a), "teal");
}

#[test]
fn a_field_of_the_wrong_type_is_kept_and_not_applied() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    next_look(
        &world,
        &[
            ("palette", json!(42), stamp(T0 + 10)),
            ("look", json!("terminal"), stamp(T0 + 10)),
            ("appearance", json!("sepia"), stamp(T0 + 10)),
        ],
    );
    let pulled = a.engine.pull(T0 + 100).unwrap();
    assert_eq!(pulled.applied, vec!["look"]);
    let settings = a.settings();
    assert_eq!(settings.palette, "teal");
    assert_eq!(settings.appearance, "system");
    assert_eq!(
        settings.look, "terminal",
        "the fields that read are applied"
    );
    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(a.settings.path()).unwrap()).unwrap();
    assert_eq!(file["palette"], "teal");
    assert!(
        !a.engine.note_local(T0 + 200).unwrap(),
        "no local change is made of it"
    );
    a.change(json!({"interfaceFont": "inter"}), T0 + 300);
    a.engine.flush(T0 + 5_000, false).unwrap();
    let look = world.held("look");
    assert_eq!(
        value_of(&look, "palette"),
        json!(42),
        "the newer machine's value stays"
    );
    assert_eq!(value_of(&look, "appearance"), json!("sepia"));
    assert_eq!(value_of(&look, "interfaceFont"), json!("inter"));
}

#[test]
fn a_removed_field_takes_its_default() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"chime": true, "ownCompactAt": 200000}));
    let a = a.started(T0);
    let version = world.version("prefs") + 1;
    let record = world.record(
        "prefs",
        "main",
        version,
        3,
        &[
            ("chime", json!(null), stamp(T0 + 10)),
            ("ownCompactAt", json!(null), stamp(T0 + 10)),
        ],
    );
    world.server.state().put_raw(record);
    a.engine.pull(T0 + 100).unwrap();
    assert!(!a.settings().chime);
    assert_eq!(a.settings().own_compact_at, None);
}

#[test]
fn an_unknown_field_is_kept_through_an_older_machines_write() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let version = world.version("look") + 1;
    let body = json!({
        "fields": {
            "palette": {"v": "amber", "t": stamp(T0 + 10).to_string(), "d": id(3).to_string()},
            "glow": {"v": {"strength": 3}, "t": stamp(T0 + 10).to_string(), "d": id(3).to_string(), "note": "x"}
        },
        "layout": "wide"
    });
    let record = world.sealed("look", "main", version, 3, body.to_string().as_bytes());
    world.server.state().put_raw(record);
    a.engine.pull(T0 + 100).unwrap();
    assert_eq!(palette(&a), "amber");
    a.change(json!({"palette": "rose"}), T0 + 200);
    a.engine.flush(T0 + 5_000, false).unwrap();
    let look = world.held("look");
    assert_eq!(value_of(&look, "palette"), json!("rose"));
    assert_eq!(look.fields["glow"].value, json!({"strength": 3}));
    assert_eq!(look.fields["glow"].rest["note"], json!("x"));
    assert_eq!(look.fields["glow"].stamp, stamp(T0 + 10));
    assert_eq!(look.rest["layout"], json!("wide"));
}

#[test]
fn unknown_kinds_and_change_types_are_passed_over_and_the_position_moves() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    {
        let mut state = world.server.state();
        state.push_raw(json!({"type": "telepathy", "feed": 99, "mind": "read"}));
        let mut unknown = world.sealed("phone", "QUFBQUFBQUFBQUFBQUFBQQ", 1, 3, b"not even sealed");
        unknown.body = Some(b"garbage".to_vec().into());
        state.put_raw(unknown);
        state.push_raw(json!({"type": "keys", "feed": 101, "epoch": 1}));
        state.push_raw(json!({"type": "device", "feed": 102, "device_id": id(7), "removed": true}));
    }
    next_look(&world, &[("palette", json!("amber"), stamp(T0 + 10))]);
    let pulled = a.engine.pull(T0 + 100).unwrap();
    assert!(pulled.skipped.is_empty(), "{:?}", pulled.skipped);
    assert_eq!(pulled.applied, vec!["look"]);
    assert_eq!(palette(&a), "amber");
    assert_eq!(a.state().feed, world.server.state().feed.len() as u64);
}

#[test]
fn the_feed_is_read_a_page_at_a_time_and_the_position_kept_after_each() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    world.server.state().page = 2;
    for (n, colour) in ["amber", "rose", "mono", "indigo"].iter().enumerate() {
        world
            .server
            .state()
            .push_raw(json!({"type": "account", "feed": n}));
        next_look(
            &world,
            &[("palette", json!(colour), stamp(T0 + 10 + n as u64))],
        );
    }
    a.engine.pull(T0 + 100).unwrap();
    assert_eq!(palette(&a), "indigo");
    assert_eq!(a.state().feed, world.server.state().feed.len() as u64);
}

#[test]
fn a_position_is_not_kept_past_what_could_not_be_applied() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let feed = a.state().feed;
    next_look(&world, &[("palette", json!("amber"), stamp(T0 + 10))]);
    std::fs::write(a.settings.path(), "{ cut short").unwrap();
    assert!(a.engine.pull(T0 + 100).is_err());
    assert_eq!(a.state().feed, feed);
    std::fs::write(a.settings.path(), "{}").unwrap();
    a.engine.pull(T0 + 200).unwrap();
    assert_eq!(palette(&a), "amber");
}

#[test]
fn a_time_beyond_the_margin_wins_only_until_the_field_is_next_changed() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let far = Stamp::new(T0 + 100 + MARGIN_MS + 60_000, 4);
    next_look(&world, &[("palette", json!("rose"), far)]);
    a.engine.pull(T0 + 100).unwrap();
    assert_eq!(palette(&a), "rose", "merged by the ordinary rule");
    assert!(a.state().clock.last() < far, "the clock did not move to it");
    a.change(json!({"palette": "amber", "look": "terminal"}), T0 + 200);
    let look = &a.state().records["look"]["main"].body;
    assert_eq!(look.fields["palette"].stamp, far.next(), "just past it");
    assert!(
        look.fields["look"].stamp < far,
        "the other field is not carried along"
    );
    a.engine.flush(T0 + 5_000, false).unwrap();
    assert_eq!(value_of(&world.held("look"), "palette"), json!("amber"));
}

#[test]
fn a_local_change_racing_an_incoming_one_is_not_lost() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    next_look(
        &world,
        &[
            ("palette", json!("amber"), stamp(T0 + 10)),
            ("look", json!("terminal"), stamp(T0 + 10)),
        ],
    );
    let (at_gate, wait_at_gate) = mpsc::channel::<()>();
    let (open, gate) = mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let at_gate = Arc::new(Mutex::new(at_gate));
    let armed = Arc::new(AtomicBool::new(true));
    {
        let (gate, at_gate, armed) = (gate.clone(), at_gate.clone(), armed.clone());
        world.server.hook(move |sent| {
            if sent.path().starts_with("/v1/changes") && armed.swap(false, Ordering::SeqCst) {
                at_gate.lock().unwrap().send(()).unwrap();
                gate.lock().unwrap().recv().unwrap();
            }
        });
    }
    let pulling = {
        let engine = world.engine(&a.home, &a.store, &a.settings, a.device);
        std::thread::spawn(move || engine.pull(T0 + 1_000))
    };
    wait_at_gate.recv().unwrap();
    // The user changes the palette while the feed is being read.
    a.set(json!({"palette": "rose"}));
    open.send(()).unwrap();
    pulling.join().unwrap().unwrap();
    assert_eq!(palette(&a), "rose", "the change made here stands");
    assert_eq!(
        a.settings().look,
        "terminal",
        "the incoming field is applied"
    );
    assert!(a.state().records["look"]["main"]
        .pending
        .contains("palette"));
    a.engine.flush(T0 + 5_000, false).unwrap();
    assert_eq!(value_of(&world.held("look"), "palette"), json!("rose"));
}

#[test]
fn two_engines_on_one_account_in_one_process_lose_no_write() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let second = world.engine(&a.home, &a.store, &a.settings, a.device);
    let (at_gate, wait_at_gate) = mpsc::channel::<()>();
    let (open, gate) = mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let at_gate = Arc::new(Mutex::new(at_gate));
    let armed = Arc::new(AtomicBool::new(true));
    {
        let (gate, at_gate, armed) = (gate.clone(), at_gate.clone(), armed.clone());
        world.server.hook(move |sent| {
            if sent.method == Method::Put && armed.swap(false, Ordering::SeqCst) {
                at_gate.lock().unwrap().send(()).unwrap();
                gate.lock().unwrap().recv().unwrap();
            }
        });
    }
    a.change(json!({"palette": "amber"}), T0 + 100);
    let first = {
        let engine = world.engine(&a.home, &a.store, &a.settings, a.device);
        std::thread::spawn(move || engine.flush(T0 + 5_000, false))
    };
    wait_at_gate.recv().unwrap();
    // While the first write waits, the second engine stamps and writes
    // another field of the same record.
    a.set(json!({"look": "terminal"}));
    assert!(second.note_local(T0 + 4_000).unwrap());
    assert_eq!(second.flush(T0 + 7_000, false).unwrap(), vec!["look"]);
    open.send(()).unwrap();
    first.join().unwrap().unwrap();
    let look = world.held("look");
    assert_eq!(value_of(&look, "palette"), json!("amber"));
    assert_eq!(value_of(&look, "look"), json!("terminal"));
    let state = a.state();
    assert!(state.records["look"]["main"].pending.is_empty());
    assert_eq!(state.records["look"]["main"].version, world.version("look"));
}

#[test]
fn a_feed_that_says_this_machine_was_removed_stops_the_reading() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    world
        .server
        .state()
        .push_raw(json!({"type": "device", "feed": 1, "device_id": id(2), "removed": true}));
    assert_eq!(
        a.engine.pull(T0 + 100),
        Err(crate::account_sync::Error::Removed)
    );
}

#[test]
fn listing_again_after_the_feed_expired_takes_nothing_in_for_a_part_switched_off() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.engine
        .switch(crate::account_sync::kinds::Part::Look, false, T0 + 1)
        .unwrap();
    next_look(&world, &[("palette", json!("rose"), stamp(T0 + 50))]);
    {
        let mut locked = a.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64 + 100;
        locked.save().unwrap();
    }
    let pulled = a.engine.pull(T0 + 100).unwrap();
    assert!(pulled.applied.is_empty(), "{:?}", pulled.applied);
    assert_eq!(palette(&a), "teal");
    assert_eq!(
        a.state().feed,
        world.server.state().feed.len() as u64,
        "the position is the listing's"
    );
}

#[test]
fn a_feed_that_expired_counts_as_a_device_change() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let before = a.engine.device_changes();
    {
        let mut locked = a.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64 + 100;
        locked.save().unwrap();
    }
    a.engine.pull(T0 + 100).unwrap();
    assert_eq!(a.engine.device_changes(), before + 1);
    a.engine.pull(T0 + 200).unwrap();
    assert_eq!(
        a.engine.device_changes(),
        before + 1,
        "a feed read in full is none"
    );
}

#[test]
fn a_read_of_the_feed_says_whether_messages_wait_for_this_machine() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.local.mail.lock().unwrap().clear();
    a.engine.pull(T0 + 100).unwrap();
    world.server.state().mailbox.told = true;
    a.engine.pull(T0 + 200).unwrap();
    assert_eq!(*a.local.mail.lock().unwrap(), [false, true]);
}

#[test]
fn a_record_under_keys_this_machine_lacks_waits_for_them() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let feed = a.state().feed;
    world.rotate();
    next_look(&world, &[("palette", json!("rose"), stamp(T0 + 50))]);
    assert_eq!(
        a.engine.pull(T0 + 100).unwrap_err(),
        crate::account_sync::Error::NewKeys(2)
    );
    assert_eq!(a.state().feed, feed, "the position does not move past it");
    assert_eq!(palette(&a), "teal");
    world.learn(&a);
    a.engine.pull(T0 + 200).unwrap();
    assert_eq!(palette(&a), "rose", "read once the keys are held");
    assert_eq!(a.state().feed, world.server.state().feed.len() as u64);
}

#[test]
fn new_keys_on_the_feed_stop_reading_and_writing_until_they_are_held() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let feed = a.state().feed;
    world.rotate();
    world
        .server
        .state()
        .push_raw(json!({"type": "keys", "feed": 1, "epoch": 2}));
    assert_eq!(
        a.engine.pull(T0 + 100).unwrap_err(),
        crate::account_sync::Error::NewKeys(2)
    );
    assert_eq!(a.state().feed, feed);
    let puts = world.puts();
    a.change(json!({"palette": "rose"}), T0 + 200);
    assert_eq!(
        a.engine.flush(T0 + 5_000, false).unwrap_err(),
        crate::account_sync::Error::NewKeys(2),
        "not sealed under the old keys"
    );
    assert_eq!(world.puts(), puts);
    world.learn(&a);
    a.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(a.state().feed, world.server.state().feed.len() as u64);
    assert_eq!(a.engine.flush(T0 + 7_000, false).unwrap(), vec!["look"]);
    assert_eq!(value_of(&world.held("look"), "palette"), json!("rose"));
}

#[test]
fn a_missing_settings_file_sends_nothing_after_a_restart() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber", "chime": true}));
    let a = a.started(T0);
    let puts = world.puts();
    std::fs::remove_file(a.settings.path()).unwrap();
    let settings = Arc::new(crate::settings::Store::new(
        &a.home,
        Arc::new(crate::events::testing::Recorder::default()),
    ));
    let restarted = world.engine(&a.home, &a.store, &settings, a.device);
    assert!(
        !restarted.note_local(T0 + 1_000).unwrap(),
        "nothing stamped"
    );
    assert!(restarted.flush(T0 + 9_000, true).unwrap().is_empty());
    assert_eq!(world.puts(), puts, "the defaults are not sent");
    assert_eq!(value_of(&world.held("look"), "palette"), json!("amber"));
    next_look(&world, &[("look", json!("terminal"), stamp(T0 + 2_000))]);
    let feed = restarted.folder().peek().unwrap().feed;
    assert!(
        restarted.pull(T0 + 3_000).is_err(),
        "a record is not laid over the defaults"
    );
    assert!(!a.settings.path().exists());
    assert_eq!(restarted.folder().peek().unwrap().feed, feed);
    assert!(restarted.flush(T0 + 9_000, true).unwrap().is_empty());
    assert_eq!(world.puts(), puts);
    std::fs::write(a.settings.path(), r#"{"palette": "amber", "chime": true}"#).unwrap();
    restarted.pull(T0 + 10_000).unwrap();
    assert_eq!(settings.load().settings.look, "terminal");
    assert!(!restarted.note_local(T0 + 11_000).unwrap());
    assert_eq!(value_of(&world.held("prefs"), "chime"), json!(true));
}

#[test]
fn a_deleted_record_on_the_feed_does_not_move_the_version() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let kept = a.state().records["look"]["main"].version;
    let mut deleted = world.record("look", "main", u64::MAX, 3, &[]);
    deleted.deleted = true;
    deleted.body = None;
    world.server.state().put_raw(deleted);
    a.engine.pull(T0 + 100).unwrap();
    assert_eq!(a.state().records["look"]["main"].version, kept);
}

#[test]
fn an_update_takes_a_value_and_a_record_the_older_build_left_alone() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    // As an older build leaves it: a winning value it did not take, with
    // the value it kept as the one seen.
    {
        let mut locked = a.engine.folder().lock().unwrap();
        let mirror = locked.state.mirror_mut("look", "main");
        let entry = mirror.body.fields.get_mut("palette").unwrap();
        entry.value = json!("mono");
        entry.stamp = stamp(T0 + 10);
        mirror.seen.insert("palette".into(), json!("teal"));
        locked.save().unwrap();
    }
    // And a prefs record it passed over for its schema, with the position
    // moved past it.
    let version = world.version("prefs") + 1;
    world.server.state().put_raw(world.record(
        "prefs",
        "main",
        version,
        3,
        &[("chime", json!(true), stamp(T0 + 20))],
    ));
    {
        let mut locked = a.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64;
        locked.state.mirror_mut("prefs", "main").passed_schema = 1;
        locked.save().unwrap();
    }
    a.engine.pull(T0 + 100).unwrap();
    assert!(!a.settings().chime, "the feed does not hold it again");
    let pulled = a.engine.catch_up(T0 + 200).unwrap();
    assert_eq!(pulled.applied, vec!["look", "prefs"]);
    assert_eq!(palette(&a), "mono");
    assert!(a.settings().chime);
    let state = a.state();
    assert_eq!(state.records["prefs"]["main"].version, version);
    assert_eq!(state.records["prefs"]["main"].passed_schema, 0);
    assert_eq!(state.feed, world.server.state().feed.len() as u64);
    assert!(!a.engine.note_local(T0 + 300).unwrap());
}

#[test]
fn with_four_machines_a_second_pull_sees_a_version_pushed_just_before() {
    let world = World::new();
    let machines: Vec<_> = (2..=5)
        .map(|device| world.machine(device).started(T0 + u64::from(device)))
        .collect();
    let (a, b, c) = (&machines[0], &machines[1], &machines[2]);
    a.send(json!({"palette": "rose"}), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(palette(b), "rose");
    c.engine.pull(T0 + 6_100).unwrap();
    c.send(json!({"palette": "amber"}), T0 + 7_000);
    let pulled = b.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(pulled.applied, vec!["look"]);
    assert_eq!(palette(b), "amber");
    assert_eq!(
        b.state().mirror("look", "main").unwrap().version,
        world.version("look")
    );
}
