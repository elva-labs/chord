use serde_json::json;

use super::world::{palette, stamp, value_of, World, T0};
use crate::account_sync::kinds::Part;
use crate::account_sync::state::Setup;
use crate::account_sync::{Choice, Differences, Names, Started};

#[test]
fn a_machine_whose_values_differ_waits_for_the_users_choice() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber", "chime": true}));
    let _a = a.started(T0);
    let b = world.machine(3);
    b.set(json!({"palette": "rose"}));
    assert_eq!(
        b.engine.start(T0 + 10).unwrap(),
        Started::Choose(kinds(&["look", "prefs"]))
    );
    assert_eq!(b.state().setup, Setup::Choosing);
    assert_eq!(b.engine.differing().unwrap(), kinds(&["look", "prefs"]));
    let puts = world.puts();
    b.change_unstamped(json!({"look": "terminal"}));
    assert!(
        !b.engine.note_local(T0 + 20).unwrap(),
        "nothing is stamped meanwhile"
    );
    assert!(b.engine.flush(T0 + 9_000, true).unwrap().is_empty());
    assert!(b.engine.pull(T0 + 9_000).unwrap().applied.is_empty());
    assert_eq!(world.puts(), puts);
    assert_eq!(palette(&b), "rose");
}

#[test]
fn using_the_accounts_takes_its_records_and_sets_this_machines_aside() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber", "chime": true}));
    let a = a.started(T0);
    let b = world.machine(3);
    b.set(json!({"palette": "rose", "wordWrap": true}));
    assert!(matches!(
        b.engine.start(T0 + 10).unwrap(),
        Started::Choose(_)
    ));
    b.engine
        .choose(Choice::Account, &Names::new("Laptop"), T0 + 20)
        .unwrap();
    let settings = b.settings();
    assert_eq!(settings.palette, "amber");
    assert!(settings.chime);
    assert!(
        !settings.word_wrap,
        "every field the account holds is taken"
    );
    let aside = b.engine.folder().aside();
    assert_eq!(aside.len(), 1);
    assert_eq!(aside[0]["values"]["look"]["palette"], "rose");
    assert_eq!(aside[0]["values"]["prefs"]["wordWrap"], true);
    assert_eq!(b.state().setup, Setup::Done);
    assert_eq!(value_of(&world.held("look"), "palette"), json!("amber"));
    b.change(json!({"look": "terminal"}), T0 + 100);
    b.engine.flush(T0 + 5_000, false).unwrap();
    a.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(a.settings().look, "terminal", "synced from then on");
}

#[test]
fn keeping_this_machines_writes_every_field_over_the_accounts() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber", "chime": true}));
    let a = a.started(T0);
    // A newer Chord wrote a field this build does not know.
    let version = world.version("look") + 1;
    let mut held = world.held("look");
    held.fields.insert(
        "glow".into(),
        crate::account_sync::body::Entry::new(
            json!(3),
            stamp(T0 + 5),
            crate::account_api::fake::machine::id(4),
        ),
    );
    let record = world.sealed("look", "main", version, 4, &held.to_json());
    world.server.state().put_raw(record);
    a.engine.pull(T0 + 6).unwrap();
    // Device 3's clock runs behind device 2's.
    let b = world.machine(3);
    b.set(json!({"palette": "rose"}));
    assert!(matches!(
        b.engine.start(T0 - 60_000).unwrap(),
        Started::Choose(_)
    ));
    b.engine
        .choose(Choice::ThisMachine, &Names::new("Laptop"), T0 - 60_000)
        .unwrap();
    assert_eq!(palette(&b), "rose");
    assert!(!b.settings().chime);
    let look = world.held("look");
    assert_eq!(value_of(&look, "palette"), json!("rose"));
    assert_eq!(
        value_of(&look, "glow"),
        json!(3),
        "a field this build does not know stays"
    );
    assert_eq!(value_of(&world.held("prefs"), "chime"), json!(false));
    a.engine.pull(T0 + 100).unwrap();
    assert_eq!(palette(&a), "rose", "its values win on the other machines");
    assert!(!a.settings().chime);
}

#[test]
fn a_machine_whose_values_match_the_accounts_starts_without_asking() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber"}));
    let _a = a.started(T0);
    let b = world.machine(3);
    b.set(json!({"palette": "amber"}));
    let puts = world.puts();
    let b = b.started(T0 + 10);
    assert_eq!(world.puts(), puts, "nothing to send");
    assert_eq!(
        b.state().records["look"]["main"].version,
        world.version("look")
    );
}

/// Writes a machine's first settings file, as its window does on a new
/// install.
fn first_run(machine: &super::world::Machine) {
    let held = serde_json::to_value(crate::settings::Settings::default()).unwrap();
    machine.settings.hand_over(&held).unwrap();
    assert!(!machine.settings().integrated.is_empty());
}

#[test]
fn a_new_install_takes_the_accounts_settings_without_asking() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber", "integrated": []}));
    let a = a.started(T0);
    let b = world.machine(3);
    first_run(&b);
    assert_eq!(b.engine.start(T0 + 10).unwrap(), Started::Ready);
    assert_eq!(palette(&b), "amber");
    assert!(b.settings().integrated.is_empty(), "the account's terminal");
    assert_eq!(b.state().setup, Setup::Done);
    let aside = b.engine.folder().aside();
    assert_eq!(aside.len(), 1);
    assert_eq!(aside[0]["values"]["look"]["palette"], "teal");
    assert_eq!(value_of(&world.held("prefs"), "integrated"), json!([]));
    a.engine.pull(T0 + 20).unwrap();
    assert!(a.settings().integrated.is_empty());
}

#[test]
fn a_new_install_where_a_setting_was_changed_is_asked() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"integrated": []}));
    let _a = a.started(T0);
    let b = world.machine(3);
    first_run(&b);
    b.change_unstamped(json!({"wordWrap": true}));
    assert_eq!(
        b.engine.start(T0 + 10).unwrap(),
        Started::Choose(kinds(&["prefs"]))
    );
    assert!(!b.settings().integrated.is_empty());
}

#[test]
fn a_new_install_with_a_style_sheet_of_its_own_is_asked() {
    let world = World::new();
    let a = world.machine(2);
    a.settings.set_styles("a { color: red }").unwrap();
    let _a = a.started(T0);
    let b = world.machine(3);
    first_run(&b);
    b.settings.set_styles("a { color: blue }").unwrap();
    assert!(b.settings.untouched());
    assert!(matches!(
        b.engine.start(T0 + 10).unwrap(),
        Started::Choose(_)
    ));
}

#[test]
fn a_switch_off_neither_sends_nor_applies_and_the_feed_moves_past() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0);
    a.engine.switch(Part::Look, false, T0 + 1).unwrap();
    assert!(!a.engine.switched_on(Part::Look).unwrap());
    assert!(a.engine.switched_on(Part::AgentsAndPreferences).unwrap());
    b.change(json!({"palette": "rose", "chime": true}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    let pulled = a.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(pulled.applied, vec!["prefs"]);
    assert_eq!(palette(&a), "teal", "not applied");
    assert!(a.settings().chime, "the other part is");
    assert_eq!(a.state().feed, world.server.state().feed.len() as u64);
    let puts = world.puts();
    a.change_unstamped(json!({"look": "terminal"}));
    assert!(!a.engine.note_local(T0 + 7_000).unwrap(), "not stamped");
    assert!(a.engine.flush(T0 + 9_000, true).unwrap().is_empty());
    assert_eq!(world.puts(), puts, "not sent");
}

#[test]
fn turning_a_switch_on_lists_its_kinds_and_keeps_what_changed_here() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0);
    a.engine.switch(Part::Look, false, T0 + 1).unwrap();
    b.change(json!({"palette": "rose"}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    a.engine.pull(T0 + 6_000).unwrap();
    a.change_unstamped(json!({"look": "terminal"}));
    b.change(
        json!({"look": "modern", "interfaceFont": "inter"}),
        T0 + 6_500,
    );
    b.engine.flush(T0 + 9_000, false).unwrap();
    let feed = a.state().feed;
    let pulled = a.engine.switch(Part::Look, true, T0 + 10_000).unwrap();
    assert_eq!(pulled.applied, vec!["look"]);
    let settings = a.settings();
    assert_eq!(settings.palette, "rose", "the account's change while off");
    assert_eq!(settings.interface_font, "inter");
    assert_eq!(
        settings.look, "terminal",
        "the change made here while off wins"
    );
    assert_eq!(a.state().feed, feed, "the feed goes on from where it was");
    a.engine.flush(T0 + 13_000, false).unwrap();
    b.engine.pull(T0 + 14_000).unwrap();
    assert_eq!(b.settings().look, "terminal");
}

#[test]
fn starting_over_after_a_reset_sets_up_with_the_account_again() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber"}));
    let a = a.started(T0);
    a.engine
        .switch(Part::AgentsAndPreferences, false, T0 + 1)
        .unwrap();
    let clock = a.state().clock;
    // The account is reset: its records start again, and another machine
    // sets them up first.
    {
        let mut server = world.server.state();
        server.records.clear();
        server.feed.clear();
    }
    let b = world.machine(3);
    b.set(json!({"palette": "rose"}));
    let _b = b.started(T0 + 10);
    a.engine.start_over().unwrap();
    let state = a.state();
    assert_eq!(state.setup, Setup::Fresh);
    assert!(state.records.is_empty());
    assert_eq!(state.feed, 0);
    assert_eq!(state.clock, clock, "the clock never goes back");
    assert!(!state.switches.agents_and_preferences, "the switches stay");
    assert_eq!(
        a.engine.start(T0 + 20).unwrap(),
        Started::Choose(kinds(&["look"])),
        "the user is asked again"
    );
    a.engine
        .choose(Choice::Account, &Names::new("Laptop"), T0 + 30)
        .unwrap();
    assert_eq!(palette(&a), "rose");
    assert_eq!(
        a.state().records["look"]["main"].version,
        world.version("look")
    );
}

#[test]
fn choosing_when_nothing_waits_for_a_choice_is_refused() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let before = a.state();
    for choice in [Choice::Account, Choice::ThisMachine] {
        assert_eq!(
            a.engine
                .choose(choice, &Names::new("Laptop"), T0 + 10)
                .unwrap_err(),
            crate::account_sync::Error::NotChoosing
        );
    }
    assert_eq!(a.state(), before);
    assert!(a.engine.folder().aside().is_empty());
}

fn kinds(kinds: &[&'static str]) -> Differences {
    Differences {
        kinds: kinds.to_vec(),
        names: Vec::new(),
    }
}
