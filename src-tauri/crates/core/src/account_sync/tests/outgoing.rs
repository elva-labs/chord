use serde_json::json;

use super::world::{palette, value_of, World, T0};
use crate::account_sync::engine::DEBOUNCE_MS;

#[test]
fn the_first_machine_sends_every_synced_field_and_nothing_local() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber", "chime": true}));
    let a = a.started(T0);
    for kind in ["look", "key-chords", "prefs"] {
        assert_eq!(world.version(kind), 1, "{kind}");
    }
    let look = world.held("look");
    assert_eq!(value_of(&look, "palette"), json!("amber"));
    assert_eq!(
        look.fields.keys().collect::<Vec<_>>().len(),
        8,
        "the look's eight fields"
    );
    let prefs = world.held("prefs");
    assert_eq!(value_of(&prefs, "chime"), json!(true));
    assert_eq!(value_of(&prefs, "ownCompactAt"), json!(null));
    for local in [
        "lastChosen",
        "accounts",
        "hooks",
        "workflows",
        "agents",
        "themes",
    ] {
        for kind in ["look", "key-chords", "prefs"] {
            assert!(!world.held(kind).fields.contains_key(local), "{local}");
        }
    }
    assert!(a
        .state()
        .records
        .values()
        .flat_map(|ids| ids.values())
        .all(|mirror| mirror.pending.is_empty()));
}

#[test]
fn a_change_is_written_once_the_debounce_has_passed() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let before = world.puts();
    a.change(json!({"palette": "rose"}), T0 + 1_000);
    assert_eq!(
        a.engine.next_write().unwrap(),
        Some(T0 + 1_000 + DEBOUNCE_MS)
    );
    assert!(a.engine.flush(T0 + 2_500, false).unwrap().is_empty());
    assert_eq!(world.puts(), before);
    a.change(json!({"look": "terminal"}), T0 + 2_000);
    assert!(
        a.engine.flush(T0 + 3_500, false).unwrap().is_empty(),
        "a change restarts it"
    );
    assert_eq!(a.engine.flush(T0 + 4_000, false).unwrap(), vec!["look"]);
    assert_eq!(world.puts(), before + 1, "one write for both changes");
    let look = world.held("look");
    assert_eq!(value_of(&look, "palette"), json!("rose"));
    assert_eq!(value_of(&look, "look"), json!("terminal"));
    assert_eq!(a.engine.next_write().unwrap(), None);
    assert!(!a.engine.note_local(T0 + 5_000).unwrap(), "nothing new");
}

#[test]
fn two_machines_editing_different_fields_both_end_with_both_edits() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 10);
    a.change(json!({"palette": "amber"}), T0 + 100);
    b.change(json!({"look": "terminal"}), T0 + 100);
    a.engine.flush(T0 + 5_000, false).unwrap();
    let puts = world.puts();
    b.engine.flush(T0 + 5_000, false).unwrap();
    assert_eq!(world.puts(), puts + 2, "a 409 and the write again");
    assert_eq!(palette(&b), "amber", "the conflict's record was applied");
    a.engine.pull(T0 + 6_000).unwrap();
    for machine in [&a, &b] {
        assert_eq!(palette(machine), "amber");
        assert_eq!(machine.settings().look, "terminal");
    }
    let look = world.held("look");
    assert_eq!(value_of(&look, "palette"), json!("amber"));
    assert_eq!(value_of(&look, "look"), json!("terminal"));
}

#[test]
fn the_same_field_takes_the_later_time() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0);
    b.change(json!({"palette": "rose"}), T0 + 200);
    a.change(json!({"palette": "amber"}), T0 + 100);
    b.engine.flush(T0 + 5_000, false).unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(
        palette(&a),
        "rose",
        "the earlier change lost on its own machine"
    );
    assert_eq!(palette(&b), "rose");
    assert_eq!(value_of(&world.held("look"), "palette"), json!("rose"));
}

#[test]
fn the_device_id_breaks_a_tie() {
    for a_first in [true, false] {
        let world = World::new();
        let a = world.machine(2).started(T0);
        let b = world.machine(3).started(T0);
        // Both clocks stand at the same time, so both changes get it.
        let clock = a.state().clock;
        for machine in [&a, &b] {
            let mut locked = machine.engine.folder().lock().unwrap();
            locked.state.clock = clock;
            locked.save().unwrap();
        }
        a.change(json!({"palette": "amber"}), T0);
        b.change(json!({"palette": "rose"}), T0);
        let (first, second) = if a_first { (&a, &b) } else { (&b, &a) };
        first.engine.flush(T0 + 5_000, false).unwrap();
        second.engine.flush(T0 + 5_000, false).unwrap();
        first.engine.pull(T0 + 6_000).unwrap();
        assert_eq!(palette(&a), "rose", "device 3 wins, a first: {a_first}");
        assert_eq!(palette(&b), "rose");
    }
}

#[test]
fn a_conflict_merges_the_current_record_and_writes_on_its_version() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0);
    a.change(json!({"chime": true}), T0 + 100);
    a.engine.flush(T0 + 5_000, false).unwrap();
    let version = world.version("prefs");
    b.change(json!({"wordWrap": true}), T0 + 200);
    let sent_before = world.fake.sent().len();
    assert_eq!(b.engine.flush(T0 + 5_000, false).unwrap(), vec!["prefs"]);
    let puts: Vec<_> = world.fake.sent()[sent_before..]
        .iter()
        .filter(|sent| sent.path().starts_with("/v1/records/prefs"))
        .map(|sent| sent.json()["if_version"].as_u64().unwrap())
        .collect();
    assert_eq!(
        puts,
        vec![version - 1, version],
        "named the version it replaced"
    );
    assert!(b.settings().chime, "the conflict's record was applied");
    let prefs = world.held("prefs");
    assert_eq!(value_of(&prefs, "chime"), json!(true));
    assert_eq!(value_of(&prefs, "wordWrap"), json!(true));
}

#[test]
fn a_write_whose_answer_was_lost_is_found_written_after_a_restart() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.change(json!({"palette": "mono"}), T0 + 100);
    world
        .server
        .state()
        .lose
        .insert("records/look/main".to_string());
    assert!(a.engine.flush(T0 + 5_000, false).is_err(), "no answer");
    assert!(a
        .state()
        .mirror("look", "main")
        .unwrap()
        .pending
        .contains("palette"));
    let version = world.version("look");
    let puts = world.puts();
    let restarted = world.engine(&a.home, &a.store, &a.settings, a.device);
    assert!(restarted.flush(T0 + 9_000, false).unwrap().is_empty());
    assert_eq!(
        world.puts(),
        puts + 1,
        "the 409 showed it written, nothing more"
    );
    assert_eq!(world.version("look"), version);
    let state = a.state();
    let mirror = state.mirror("look", "main").unwrap();
    assert!(mirror.pending.is_empty());
    assert_eq!(mirror.version, version);
}

#[test]
fn a_write_that_never_arrived_is_sent_again_after_a_restart() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.change(json!({"palette": "mono"}), T0 + 100);
    world.fake.fail();
    assert!(a.engine.flush(T0 + 5_000, false).is_err());
    let restarted = world.engine(&a.home, &a.store, &a.settings, a.device);
    assert_eq!(restarted.flush(T0 + 9_000, false).unwrap(), vec!["look"]);
    assert_eq!(value_of(&world.held("look"), "palette"), json!("mono"));
}

#[test]
fn a_record_that_keeps_changing_is_written_a_bounded_number_of_times() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.change(json!({"palette": "mono"}), T0 + 100);
    // A server that answers every write with a conflict and an older record.
    let stale = world.record("look", "main", 1, 3, &[]);
    for _ in 0..10 {
        world.fake.answer(
            409,
            &json!({"error": "version_conflict", "message": "", "current": stale}),
        );
    }
    let puts_before = world.fake.sent().len();
    let error = a.engine.flush(T0 + 5_000, false).unwrap_err();
    assert_eq!(error, crate::account_sync::Error::KeepsChanging("look"));
    assert_eq!(
        world.fake.sent().len() - puts_before,
        crate::account_sync::engine::ATTEMPTS as usize
    );
}

#[test]
fn a_record_held_at_a_newer_schema_holds_up_neither_the_others_nor_the_feed() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0);
    // A newer build writes the look at schema 2.
    let version = world.version("look") + 1;
    let mut newer = world.record("look", "main", version, 4, &[]);
    newer.schema = 2;
    world.server.state().put_raw(newer);
    b.change(
        json!({"keys": {"review": {"key": "g", "shift": false, "alt": false}}}),
        T0 + 50,
    );
    b.engine.flush(T0 + 5_000, false).unwrap();
    a.change(json!({"palette": "rose", "chime": true}), T0 + 100);
    assert_eq!(
        a.engine.flush(T0 + 5_000, false).unwrap_err(),
        crate::account_sync::Error::SchemaNewer("look")
    );
    assert_eq!(
        value_of(&world.held("prefs"), "chime"),
        json!(true),
        "the record after it was written"
    );
    a.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(
        a.settings().keys,
        b.settings().keys,
        "and the feed was read"
    );
    assert_eq!(a.engine.newer_kinds().unwrap(), vec!["look"]);
    assert_eq!(a.engine.next_write().unwrap(), None, "the look waits");
    let puts = world.puts();
    a.change_unstamped(json!({"look": "terminal"}));
    assert!(!a.engine.note_local(T0 + 7_000).unwrap(), "not stamped");
    assert!(a.engine.flush(T0 + 9_000, true).unwrap().is_empty());
    assert_eq!(world.puts(), puts, "nor written");
}

#[test]
fn a_version_kept_above_the_accounts_mends_itself_on_the_next_write() {
    for furthest in [false, true] {
        let world = World::new();
        let a = world.machine(2).started(T0);
        let account = world.version("look");
        {
            let mut locked = a.engine.folder().lock().unwrap();
            locked.state.mirror_mut("look", "main").version =
                if furthest { u64::MAX } else { account + 1_000 };
            locked.save().unwrap();
        }
        a.change(json!({"palette": "rose"}), T0 + 100);
        assert_eq!(a.engine.flush(T0 + 5_000, false).unwrap(), vec!["look"]);
        assert_eq!(world.version("look"), account + 1);
        assert_eq!(a.state().records["look"]["main"].version, account + 1);
        assert_eq!(value_of(&world.held("look"), "palette"), json!("rose"));
    }
}
