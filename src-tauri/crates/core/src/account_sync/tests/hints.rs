use serde_json::{json, Value};

use super::world::{Machine, World, T0};
use crate::account_sync::kinds::Part;
use crate::account_sync::{Choice, Names, Started};

fn shown(machine: &Machine) -> Vec<String> {
    machine.settings().hints_shown.into_iter().collect()
}

#[test]
fn what_was_shown_on_either_side_is_joined_at_sign_in() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"hintsShown": ["team"]}));
    let a = a.started(T0);
    let b = world.machine(3);
    b.set(json!({"hintsShown": ["browser"]}));
    let b = b.started(T0 + 10);
    assert_eq!(shown(&b), ["browser", "team"], "joined without a question");
    a.engine.pull(T0 + 20).unwrap();
    assert_eq!(shown(&a), ["browser", "team"]);
    let puts = world.puts();
    b.engine.pull(T0 + 30).unwrap();
    assert!(!a.engine.note_local(T0 + 40).unwrap());
    assert!(!b.engine.note_local(T0 + 40).unwrap());
    a.engine.flush(T0 + 9_000, true).unwrap();
    b.engine.flush(T0 + 9_000, true).unwrap();
    assert_eq!(world.puts(), puts, "nothing goes back and forth");
}

#[test]
fn an_untouched_machine_writes_no_record() {
    let world = World::new();
    let _a = world.machine(2).started(T0);
    assert!(world.live("hints").is_empty());
}

#[test]
fn the_switch_goes_to_every_machine_and_a_default_answers_for_nobody() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"hints": false}));
    let a = a.started(T0);
    let b = world.machine(3).started(T0 + 10);
    assert_eq!(b.settings().hints, Some(false));
    b.send(json!({"hints": true}), T0 + 100);
    a.engine.pull(T0 + 9_000).unwrap();
    assert_eq!(a.settings().hints, Some(true));
}

#[test]
fn off_on_either_side_stays_off_at_sign_in() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"hints": true, "hintsShown": ["team"]}));
    let a = a.started(T0);
    let b = world.machine(3);
    b.set(json!({"hints": false}));
    let b = b.started(T0 + 10);
    assert_eq!(b.settings().hints, Some(false));
    assert_eq!(shown(&b), ["team"]);
    a.engine.pull(T0 + 9_000).unwrap();
    assert_eq!(a.settings().hints, Some(false));
}

#[test]
fn both_shown_apart_at_the_same_time_stay() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 10);
    a.change(json!({"hintsShown": ["team"]}), T0 + 100);
    b.change(json!({"hintsShown": ["browser"]}), T0 + 100);
    a.engine.flush(T0 + 9_000, true).unwrap();
    b.engine.flush(T0 + 9_000, true).unwrap();
    a.engine.pull(T0 + 10_000).unwrap();
    b.engine.pull(T0 + 10_000).unwrap();
    assert_eq!(shown(&a), ["browser", "team"]);
    assert_eq!(shown(&b), ["browser", "team"]);
}

#[test]
fn a_choice_about_the_other_settings_leaves_the_hints_joined() {
    for choice in [Choice::Account, Choice::ThisMachine] {
        let world = World::new();
        let a = world.machine(2);
        a.set(json!({"palette": "amber", "hintsShown": ["team"]}));
        let a = a.started(T0);
        let b = world.machine(3);
        b.set(json!({"palette": "rose", "hintsShown": ["browser"]}));
        let Started::Choose(differences) = b.engine.start(T0 + 10).unwrap() else {
            panic!("the looks differ");
        };
        assert_eq!(differences.kinds, ["look"], "hints are never asked about");
        let names = Names::new("Laptop");
        b.engine.choose(choice, &names, T0 + 20).unwrap();
        assert_eq!(shown(&b), ["browser", "team"]);
        a.engine.pull(T0 + 9_000).unwrap();
        assert_eq!(shown(&a), ["browser", "team"]);
        for aside in b.engine.folder().aside() {
            assert!(aside["values"].get("hints").is_none());
        }
    }
}

#[test]
fn a_machine_that_lost_its_settings_takes_nothing_back() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.send(json!({"hintsShown": ["team", "browser"]}), T0 + 100);
    let held = |field: &str| {
        world
            .held("hints")
            .fields
            .get(field)
            .map(|e| e.value.clone())
    };
    assert_eq!(held("shown.team"), Some(Value::Bool(true)));
    std::fs::write(a.settings.path(), r#"{ "hintsShown": ["browser"] }"#).unwrap();
    a.engine.note_local(T0 + 20_000).unwrap();
    a.engine.flush(T0 + 30_000, true).unwrap();
    assert_eq!(held("shown.team"), Some(Value::Bool(true)));
}

#[test]
fn a_hint_of_a_newer_version_is_kept_and_an_odd_one_is_not() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"hintsShown": ["somethingNew"]}));
    let _a = a.started(T0);
    let b = world.machine(3).started(T0 + 10);
    assert_eq!(shown(&b), ["somethingNew"]);
    assert!(b
        .settings
        .set(&json!({"hintsShown": ["not a name"]}))
        .is_err());
}

#[test]
fn hints_sync_with_every_part_switched_off() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 10);
    for part in [Part::Look, Part::AgentsAndPreferences] {
        b.engine.switch(part, false, T0 + 20).unwrap();
    }
    a.send(json!({"hintsShown": ["team"], "hints": false}), T0 + 100);
    b.engine.pull(T0 + 9_000).unwrap();
    assert_eq!(shown(&b), ["team"]);
    assert_eq!(b.settings().hints, Some(false));
    b.send(json!({"hintsShown": ["browser"]}), T0 + 10_000);
    a.engine.pull(T0 + 20_000).unwrap();
    assert_eq!(shown(&a), ["browser", "team"]);
}

#[test]
fn an_old_settings_file_put_back_is_given_the_hints_again() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.send(json!({"hintsShown": ["team"], "hints": false}), T0 + 100);
    std::fs::write(a.settings.path(), "{}").unwrap();
    a.engine.note_local(T0 + 20_000).unwrap();
    assert_eq!(shown(&a), ["team"], "with no word from the account");
    assert_eq!(a.settings().hints, Some(false));
    // A switch turned since is the user's, and is not taken back.
    a.send(json!({"hints": true}), T0 + 30_000);
    a.engine.note_local(T0 + 40_000).unwrap();
    assert_eq!(a.settings().hints, Some(true));
}
