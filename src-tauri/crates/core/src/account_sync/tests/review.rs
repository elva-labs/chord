//! What a review of named records, approval and plugins found, each held
//! to what it should do.

use serde_json::json;

use super::named::{
    agent, approve_all, plugin_id, team, team_names, theme, titles, workflow, workflow_names, TOOLS,
};
use super::world::{Machine, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_sync::engine::{Error, MOST_STYLE};
use crate::account_sync::items::Ids;
use crate::account_sync::kinds::Part;
use crate::account_sync::{Choice, Keep, Names, Plugin, Started};
use crate::settings::Settings;

fn two(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    (a, b)
}

fn hooks_everywhere(machine: &Machine) -> bool {
    machine.settings().hooks.everywhere
}

/// Changes the settings here and writes what that stamps, which may be
/// nothing when the record holds the value already.
fn here(machine: &Machine, change: serde_json::Value, now: u64) {
    machine.set(change);
    machine.engine.note_local(now).unwrap();
    machine.engine.flush(now + 5_000, true).unwrap();
}

fn hooks(on: bool) -> serde_json::Value {
    json!({ "hooks": { "everywhere": on, "overrides": {} } })
}

#[test]
fn an_approval_answers_nothing_after_a_change_here() {
    let world = World::new();
    let (a, b) = two(&world);
    b.send(hooks(false), T0 + 100);
    a.engine.pull(T0 + 6_000).unwrap();
    approve_all(&a, T0 + 6_100);
    assert!(!hooks_everywhere(&a));

    a.send(hooks(true), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    approve_all(&b, T0 + 13_100);
    b.send(hooks(false), T0 + 14_000);
    a.engine.pull(T0 + 20_000).unwrap();
    assert!(
        hooks_everywhere(&a),
        "the value approved before is asked about again"
    );
    assert_eq!(a.engine.waiting().unwrap().len(), 1);
}

#[test]
fn a_decline_answers_nothing_after_a_change_here() {
    let world = World::new();
    let (a, b) = two(&world);
    b.send(hooks(false), T0 + 100);
    a.engine.pull(T0 + 6_000).unwrap();
    let off = a.engine.waiting().unwrap().remove(0);
    a.engine.decline("hooks", &off.id, &off.digest).unwrap();

    here(&a, hooks(false), T0 + 7_000);
    here(&a, hooks(true), T0 + 8_000);
    b.engine.pull(T0 + 14_000).unwrap();
    approve_all(&b, T0 + 14_100);
    b.send(hooks(false), T0 + 15_000);
    a.engine.pull(T0 + 21_000).unwrap();
    assert!(hooks_everywhere(&a));
    assert_eq!(
        a.engine.waiting().unwrap().len(),
        1,
        "asked again, not dropped"
    );
}

#[test]
fn an_approved_removal_approves_no_later_one() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    b.send(json!({ "agents": [] }), T0 + 7_000);
    a.engine.pull(T0 + 13_000).unwrap();
    let removal = a.engine.waiting().unwrap().remove(0);
    assert!(removal.incoming.is_none());
    approve_all(&a, T0 + 13_100);
    assert!(titles(&a).is_empty());

    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 14_000);
    b.engine.pull(T0 + 20_000).unwrap();
    approve_all(&b, T0 + 20_100);
    b.send(json!({ "agents": [] }), T0 + 21_000);
    a.engine.pull(T0 + 27_000).unwrap();
    assert_eq!(titles(&a), ["Scout"], "the second removal waits");
    let second = a.engine.waiting().unwrap().remove(0);
    assert!(second.incoming.is_none());
    assert_ne!(second.digest, removal.digest);
}

#[test]
fn names_the_settings_tell_apart_draw_two_records() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "agents": [agent("Ärende", "Upper."), agent("ärende", "Lower.")] }),
        T0 + 100,
    );
    assert_eq!(a.settings().agents.len(), 2);
    assert_eq!(world.live("agent").len(), 2);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    let mut mine = titles(&b);
    mine.sort();
    assert_eq!(mine, ["Ärende", "ärende"]);
    assert_ne!(a.id_of("agent", "Ärende"), a.id_of("agent", "ärende"));
    assert_eq!(a.id_of("agent", "Scout"), a.id_of("agent", " SCOUT "));
}

#[test]
fn a_rename_that_meets_an_edit_elsewhere_keeps_the_edit_aside() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let mut edited = theme("Dusk");
    edited["dark"]["accent"] = json!("#112233");
    b.send(json!({ "themes": { "dusk": edited } }), T0 + 7_000);

    a.send(json!({ "themes": { "dawn": theme("Dusk") } }), T0 + 8_000);
    assert!(world
        .held_named("theme", &a.id_of("theme", "dusk"))
        .is_none());
    let aside = a.engine.folder().aside();
    let kept = &aside.last().expect("set aside")["values"]["theme"]["dusk"];
    assert_eq!(kept["dark"]["accent"], "#112233", "the edit made elsewhere");
}

#[test]
fn the_first_team_laid_keeps_the_teams_shown_before() {
    let world = World::new();
    let (a, b) = two(&world);
    let shown: Vec<String> = Settings::default()
        .teams_in_use(crate::adapter::test_registry())
        .into_iter()
        .map(|team| team.name)
        .collect();
    assert!(!shown.is_empty());
    assert!(b.settings().teams.is_none());
    a.send(json!({ "teams": [team("Pair", 2)] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    let teams = team_names(&b);
    assert!(teams.contains(&"Pair".to_string()));
    for name in &shown {
        assert!(teams.contains(name), "{name} is kept: {teams:?}");
    }
}

#[test]
fn keeping_both_renames_what_names_this_machines_copy() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.send(
        json!({
            "themes": { "dusk": theme("Dusk") },
            "agents": [agent("Scout", "Theirs.")],
            "workflows": { "list": [workflow("Quick", 2)] }
        }),
        T0 + 100,
    );
    let b = world.machine(3);
    b.set(json!({
        "themes": { "dusk": theme("Evening") },
        "palette": "dusk",
        "agents": [agent("Scout", "Mine.")],
        "teams": [{
            "name": "Crew",
            "lead": { "agent": "Scout" },
            "plan": "Scout",
            "build": "Scout",
            "members": [{ "agent": "Scout" }]
        }],
        "workflows": {
            "list": [workflow("Quick", 3)],
            "default": "Quick",
            "overrides": { "/work/site": "Quick" }
        }
    }));
    assert_eq!(b.settings().palette, "dusk", "set before joining");
    let started = b.engine.start(T0 + 6_000).unwrap();
    assert!(matches!(started, Started::Choose(_)));
    b.engine
        .choose(Choice::ThisMachine, &Names::new("Laptop"), T0 + 6_100)
        .unwrap();
    let settings = b.settings();
    assert_eq!(settings.palette, "dusk-laptop");
    let crew = settings.teams.as_ref().unwrap();
    assert_eq!(crew[0].members[0].agent, "Scout (Laptop)");
    assert_eq!(
        crew[0].lead.as_ref().unwrap().agent.as_deref(),
        Some("Scout (Laptop)")
    );
    assert_eq!(crew[0].plan.as_deref(), Some("Scout (Laptop)"));
    assert_eq!(crew[0].build.as_deref(), Some("Scout (Laptop)"));
    assert_eq!(
        settings.workflows.default.as_deref(),
        Some("Quick (Laptop)")
    );
    assert_eq!(
        settings.workflows.overrides["/work/site"].as_deref(),
        Some("Quick (Laptop)")
    );
}

#[test]
fn a_style_sheet_saved_while_a_record_is_laid_is_kept_and_sent() {
    let world = World::new();
    let (a, b) = two(&world);
    a.settings.set_styles(".a { color: red; }").unwrap();
    assert!(a.engine.note_local(T0 + 100).unwrap());
    a.engine.flush(T0 + 5_000, false).unwrap();
    *b.local.saved_meanwhile.lock().unwrap() = Some(".b { color: blue; }".into());
    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(
        b.settings.styles().css,
        ".b { color: blue; }",
        "not written over"
    );
    assert!(
        b.engine.note_local(T0 + 7_000).unwrap(),
        "stamped as a change"
    );
    b.engine.flush(T0 + 12_000, false).unwrap();
    a.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(a.settings.styles().css, ".b { color: blue; }");
}

#[test]
fn the_style_bound_is_one_the_user_can_be_told() {
    let world = World::new();
    let (a, _b) = two(&world);
    let css = format!(".a {{ content: \"{}\"; }}", "x".repeat(MOST_STYLE));
    a.settings.set_styles(&css).unwrap();
    assert!(a.engine.note_local(T0 + 100).unwrap());
    let error = a.engine.flush(T0 + 5_000, false).unwrap_err();
    assert_eq!(error, Error::StyleTooLarge);
    assert!(error.to_string().contains("96 KiB"), "{error}");
    let fits = format!(
        ".a {{ content: \"{}\"; }}",
        "\"".repeat(MOST_STYLE / 2 - 64)
    );
    a.settings.set_styles(&fits).unwrap();
    assert!(a.engine.note_local(T0 + 6_000).unwrap());
    a.engine.flush(T0 + 11_000, false).unwrap();
    assert_eq!(
        world.live("style").len(),
        1,
        "a sheet under the bound always fits"
    );
}

#[test]
fn a_change_here_drops_what_waited_for_the_thing() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "Theirs.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(b.engine.waiting().unwrap().len(), 1);
    b.send(json!({ "agents": [agent("Scout", "Mine.")] }), T0 + 7_000);
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(
        b.engine.folder().pending().is_empty(),
        "the file is gone too"
    );
}

#[test]
fn a_deletion_of_a_record_never_held_and_a_bad_id_are_passed_over() {
    let world = World::new();
    let (a, _b) = two(&world);
    let mut deleted = world.record("agent", "0123456789abcdef0123456789abcdef", 4, 3, &[]);
    deleted.deleted = true;
    deleted.body = None;
    world.server.state().put_raw(deleted);
    let mut bad = world.record("agent", "fedcba9876543210fedcba9876543210", 1, 3, &[]);
    bad.id = "..%2fescape".into();
    world.server.state().put_raw(bad);
    let pulled = a.engine.pull(T0 + 6_000).unwrap();
    assert!(a
        .state()
        .records
        .get("agent")
        .is_none_or(|mirrors| mirrors.is_empty()));
    assert_eq!(pulled.skipped.len(), 1, "{pulled:?}");
}

#[test]
fn a_workflow_renamed_elsewhere_keeps_the_default_here() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "workflows": { "list": [workflow("Quick", 2)] } }),
        T0 + 100,
    );
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    b.set(json!({ "workflows": { "list": [workflow("Quick", 2)], "default": "Quick" } }));
    b.engine.note_local(T0 + 6_200).unwrap();
    a.send(
        json!({ "workflows": { "list": [workflow("Speedy", 2)] } }),
        T0 + 7_000,
    );
    b.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(approve_all(&b, T0 + 13_100), 2);
    assert_eq!(workflow_names(&b), ["Speedy"]);
    assert_eq!(b.settings().workflows.default.as_deref(), Some("Speedy"));
}

#[test]
fn the_same_name_made_apart_is_reported() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    b.send(json!({ "themes": { "dusk": theme("Evening") } }), T0 + 200);
    let met = b.engine.met().unwrap();
    assert_eq!(met.len(), 1);
    assert_eq!(
        (met[0].kind.as_str(), met[0].name.as_str()),
        ("theme", "dusk")
    );
    b.engine.dismiss_met("theme", &met[0].id).unwrap();
    assert!(b.engine.met().unwrap().is_empty());
    assert!(
        a.engine.met().unwrap().is_empty(),
        "the first to write met nothing"
    );
}

#[test]
fn ids_are_drawn_only_with_epoch_one_and_last_through_rotation() {
    let first = EpochKeys::first();
    let second = first.next();
    let ids = Ids::new(&first, &id(1)).unwrap();
    let after = Ids::new(&second, &id(1)).unwrap();
    let theme = crate::account_sync::kinds::find("theme").unwrap();
    assert_eq!(ids.id(theme, "dusk"), after.id(theme, "dusk"));
    let without_first = EpochKeys::from_keys(vec![second.latest().clone()]).unwrap();
    assert!(Ids::new(&without_first, &id(1)).is_none());
}

fn plugins_on(machine: &Machine, list: Vec<Plugin>) {
    *machine.local.plugins.lock().unwrap() = Some(list);
}

fn lint(on: bool) -> Plugin {
    Plugin {
        id: plugin_id("lint"),
        on,
        location: Some(TOOLS.into()),
        reference: None,
    }
}

fn lint_on(machine: &Machine) -> bool {
    machine.local.plugins.lock().unwrap().as_ref().unwrap()[0].on
}

#[test]
fn no_way_in_turns_a_plugin_on_unapproved() {
    let world = World::new();
    let a = world.machine(2);
    plugins_on(&a, vec![lint(false)]);
    let a = a.started(T0);
    let b = world.machine(3);
    plugins_on(&b, vec![lint(false)]);
    let b = b.started(T0 + 1);
    let turn = |on: bool, now: u64| {
        a.local.plugins.lock().unwrap().as_mut().unwrap()[0].on = on;
        assert!(a.engine.note_local(now).unwrap());
        a.engine.flush(now + 5_000, false).unwrap();
    };

    turn(true, T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(!lint_on(&b), "the feed");
    assert_eq!(b.engine.waiting().unwrap()[0].kind, "plugins");

    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64 + 100;
        locked.save().unwrap();
    }
    b.engine.pull(T0 + 7_000).unwrap();
    assert!(!lint_on(&b), "a listing after the feed expired");

    b.engine
        .switch(Part::AgentsAndPreferences, false, T0 + 8_000)
        .unwrap();
    b.engine
        .switch(Part::AgentsAndPreferences, true, T0 + 9_000)
        .unwrap();
    assert!(!lint_on(&b), "a switch turned back on");

    b.engine.catch_up(T0 + 10_000).unwrap();
    assert!(!lint_on(&b), "catching up");

    let b = b.restarted(&world);
    assert_eq!(b.engine.waiting().unwrap().len(), 1, "across a restart");

    // B turns another plugin's state here while A's turn-on is not read:
    // its write meets A's in a conflict.
    turn(false, T0 + 11_000);
    turn(true, T0 + 17_000);
    b.local
        .plugins
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .push(Plugin {
            id: plugin_id("fmt"),
            on: true,
            location: Some(TOOLS.into()),
            reference: None,
        });
    assert!(b.engine.note_local(T0 + 23_000).unwrap());
    b.engine.flush(T0 + 28_000, true).unwrap();
    assert!(!lint_on(&b), "a conflict");

    let c = world.machine(4);
    plugins_on(&c, vec![lint(false)]);
    match c.engine.start(T0 + 30_000).unwrap() {
        Started::Choose(_) => c
            .engine
            .choose(Choice::Account, &Names::new("Desk"), T0 + 30_100)
            .unwrap(),
        Started::Ready => {}
    }
    assert!(!lint_on(&c), "joining");
    assert_eq!(c.engine.waiting().unwrap().len(), 1);
    approve_all(&c, T0 + 30_200);
    assert!(lint_on(&c));
}

#[test]
fn a_plugin_approval_is_pinned_and_answers_nothing_after_a_change_here() {
    let world = World::new();
    let a = world.machine(2);
    plugins_on(&a, vec![lint(false)]);
    let a = a.started(T0);
    let b = world.machine(3);
    plugins_on(&b, vec![lint(false)]);
    let b = b.started(T0 + 1);
    let set = |machine: &Machine, on: bool, now: u64| {
        machine.local.plugins.lock().unwrap().as_mut().unwrap()[0].on = on;
        machine.engine.note_local(now).unwrap();
        machine.engine.flush(now + 5_000, true).unwrap();
    };
    set(&a, true, T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let first = b.engine.waiting().unwrap().remove(0);
    b.engine
        .decline("plugins", &first.id, &first.digest)
        .unwrap();
    assert!(!lint_on(&b));

    set(&b, true, T0 + 7_000);
    set(&b, false, T0 + 8_000);
    set(&a, false, T0 + 14_000);
    set(&a, true, T0 + 15_000);
    b.engine.pull(T0 + 21_000).unwrap();
    assert!(!lint_on(&b));
    assert_eq!(
        b.engine.waiting().unwrap().len(),
        1,
        "asked again after a change here"
    );
}

#[test]
fn keeping_the_accounts_on_join_keeps_both_ways_for_named_kinds_alone() {
    // Keep::Both for the style sheet is the account's.
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.settings.set_styles(".a { color: red; }").unwrap();
    assert!(a.engine.note_local(T0 + 100).unwrap());
    a.engine.flush(T0 + 5_000, false).unwrap();
    let b = world.machine(3);
    b.settings.set_styles(".b { color: blue; }").unwrap();
    assert!(matches!(
        b.engine.start(T0 + 6_000).unwrap(),
        Started::Choose(_)
    ));
    let style = b.id_of("style", "user");
    b.engine
        .choose(
            Choice::Account,
            &Names::new("Laptop").with("style", &style, Keep::Both),
            T0 + 6_100,
        )
        .unwrap();
    assert_eq!(b.settings.styles().css, ".a { color: red; }");
}
