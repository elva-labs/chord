//! Named records: themes, the style sheet, agents, teams and workflows,
//! created, renamed and deleted on one machine and met on another.

use serde_json::{json, Value};

use super::world::{value_of, Machine, World, T0};
use crate::account_sync::engine::Error;
use crate::account_sync::{Choice, Keep, Names, Plugin};

pub(super) fn theme(label: &str) -> Value {
    json!({
        "label": label,
        "light": { "accent": "#7a4a8c" },
        "dark": { "accent": "#c39ad4" },
        "shape": { "radius": "10px" }
    })
}

pub(super) fn agent(title: &str, description: &str) -> Value {
    json!({ "title": title, "description": description, "model": null, "effort": null })
}

pub(super) fn team(name: &str, count: u32) -> Value {
    json!({ "name": name, "members": [{ "agent": "Developer", "count": count }] })
}

pub(super) fn workflow(name: &str, parallel: u32) -> Value {
    json!({
        "name": name,
        "orchestrator": { "agent": "claude-code", "model": "opus" },
        "steps": [{ "kind": "work", "name": "Build", "models": [], "parallel": parallel }]
    })
}

/// Approves everything that waits on `machine`, and answers how many.
pub(super) fn approve_all(machine: &Machine, now: u64) -> usize {
    let waiting = machine.engine.waiting().unwrap();
    for one in &waiting {
        machine
            .engine
            .approve(one.kind, &one.id, &one.digest, now)
            .unwrap();
    }
    waiting.len()
}

pub(super) fn titles(machine: &Machine) -> Vec<String> {
    machine
        .settings()
        .agents
        .iter()
        .map(|agent| agent.title.clone())
        .collect()
}

pub(super) fn workflow_names(machine: &Machine) -> Vec<String> {
    machine
        .settings()
        .workflows
        .list
        .iter()
        .map(|workflow| workflow.name.clone())
        .collect()
}

pub(super) fn team_names(machine: &Machine) -> Vec<String> {
    machine
        .settings()
        .teams
        .unwrap_or_default()
        .iter()
        .map(|team| team.name.clone())
        .collect()
}

fn two(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    (a, b)
}

#[test]
fn a_theme_and_the_style_sheet_made_on_one_machine_reach_the_other() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "themes": { "dusk": theme("Dusk") }, "palette": "dusk" }),
        T0 + 100,
    );
    a.settings.set_styles(".pane { color: red; }").unwrap();
    assert!(a.engine.note_local(T0 + 200).unwrap());
    a.engine.flush(T0 + 5_000, false).unwrap();
    let dusk = a.id_of("theme", "dusk");
    assert_eq!(
        value_of(&world.held_named("theme", &dusk).unwrap(), "label"),
        json!("Dusk")
    );
    assert_eq!(world.live("style").len(), 1);
    let pulled = b.engine.pull(T0 + 6_000).unwrap();
    for kind in ["theme", "style", "look"] {
        assert!(pulled.applied.contains(&kind), "{kind}: {pulled:?}");
    }
    assert_eq!(b.settings().themes["dusk"].label, "Dusk");
    assert_eq!(b.settings().palette, "dusk", "the palette finds its theme");
    assert_eq!(b.settings.styles().css, ".pane { color: red; }");
    assert!(b.engine.waiting().unwrap().is_empty(), "neither waits");
}

#[test]
fn renaming_and_deleting_a_theme_and_the_style_sheet_follow() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    a.settings.set_styles(".a { color: red; }").unwrap();
    a.engine.note_local(T0 + 200).unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.settings().themes.contains_key("dusk"));

    a.send(json!({ "themes": { "night": theme("Dusk") } }), T0 + 7_000);
    a.settings.set_styles("").unwrap();
    a.engine.note_local(T0 + 7_100).unwrap();
    a.engine.flush(T0 + 12_000, false).unwrap();
    let dusk = a.id_of("theme", "dusk");
    let night = a.id_of("theme", "night");
    assert!(
        world.named("theme", &dusk).unwrap().deleted,
        "the old name's record"
    );
    assert!(world.held_named("theme", &night).is_some());
    assert!(world.live("style").is_empty());

    b.engine.pull(T0 + 13_000).unwrap();
    let themes: Vec<String> = b.settings().themes.keys().cloned().collect();
    assert_eq!(themes, ["night"]);
    assert_eq!(b.settings.styles().css, "");
    assert!(
        !b.engine.note_local(T0 + 14_000).unwrap(),
        "nothing to send back"
    );
}

#[test]
fn each_kind_that_waits_is_created_renamed_and_deleted_across_machines() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({
            "agents": [agent("Scout", "Looks around.")],
            "teams": [team("Pair", 2)],
            "workflows": { "list": [workflow("Quick", 2)], "default": "Quick" },
        }),
        T0 + 100,
    );
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(titles(&b).is_empty(), "nothing is applied before approval");
    assert_eq!(
        approve_all(&b, T0 + 6_100),
        3 + 2,
        "with the shipped workflows' removal"
    );
    assert_eq!(titles(&b), ["Scout"]);
    assert!(team_names(&b).contains(&"Pair".to_string()));
    assert_eq!(workflow_names(&b), ["Quick"]);
    assert_eq!(
        b.settings().workflows.default,
        None,
        "the default stays on the machine"
    );

    a.send(
        json!({
            "agents": [agent("Seeker", "Looks around.")],
            "teams": [team("Trio", 3)],
            "workflows": { "list": [workflow("Slow", 1)], "default": "Slow" },
        }),
        T0 + 7_000,
    );
    b.engine.pull(T0 + 13_000).unwrap();
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(
        waiting.len(),
        6,
        "a removal and a new name each: {waiting:?}"
    );
    assert!(waiting
        .iter()
        .any(|one| one.name.as_deref() == Some("Scout") && one.incoming.is_none()));
    assert_eq!(titles(&b), ["Scout"]);
    approve_all(&b, T0 + 13_100);
    assert_eq!(titles(&b), ["Seeker"]);
    let teams = team_names(&b);
    assert!(teams.contains(&"Trio".to_string()) && !teams.contains(&"Pair".to_string()));
    assert_eq!(workflow_names(&b), ["Slow"]);

    a.send(
        json!({ "agents": [], "teams": [], "workflows": { "list": [] } }),
        T0 + 14_000,
    );
    b.engine.pull(T0 + 20_000).unwrap();
    assert_eq!(titles(&b), ["Seeker"], "a removal waits too");
    approve_all(&b, T0 + 20_100);
    assert!(titles(&b).is_empty());
    assert!(!team_names(&b).contains(&"Trio".to_string()));
    assert!(workflow_names(&b).is_empty());
    assert!(world.live("agent").is_empty());
}

#[test]
fn the_same_name_made_on_two_machines_is_one_record() {
    let world = World::new();
    let (a, b) = two(&world);
    a.change(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    b.change(json!({ "themes": { "dusk": theme("Evening") } }), T0 + 200);
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.flush(T0 + 5_000, false).unwrap();
    a.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(world.live("theme").len(), 1, "one record for the name");
    let dusk = a.id_of("theme", "dusk");
    assert_eq!(dusk, b.id_of("theme", "dusk"));
    assert_eq!(world.named("theme", &dusk).unwrap().version, 2);
    assert_eq!(
        a.settings().themes["dusk"].label,
        "Evening",
        "the later wins"
    );
    assert_eq!(b.settings().themes["dusk"].label, "Evening");
}

#[test]
fn a_thing_changed_here_while_deleted_elsewhere_is_written_again() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    a.send(json!({ "themes": {} }), T0 + 7_000);
    b.change(
        json!({ "themes": { "dusk": theme("Late dusk") } }),
        T0 + 7_500,
    );
    b.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(b.settings().themes["dusk"].label, "Late dusk", "kept here");
    b.engine.flush(T0 + 13_000, true).unwrap();
    let dusk = a.id_of("theme", "dusk");
    let held = world.held_named("theme", &dusk).expect("written again");
    assert_eq!(value_of(&held, "label"), json!("Late dusk"));
    assert_eq!(value_of(&held, "light"), json!({ "accent": "#7a4a8c" }));
    a.engine.pull(T0 + 14_000).unwrap();
    assert_eq!(a.settings().themes["dusk"].label, "Late dusk");
}

#[test]
fn a_listing_after_the_feed_expired_finds_what_was_deleted_elsewhere() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    a.send(json!({ "themes": {} }), T0 + 7_000);
    let dusk = a.id_of("theme", "dusk");
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64 + 100;
        locked.save().unwrap();
    }
    b.engine.pull(T0 + 13_000).unwrap();
    assert!(
        b.settings().themes.is_empty(),
        "its sealed deletion is listed"
    );
    assert!(b.state().mirror("theme", &dusk).unwrap().gone);
    assert!(b.engine.kept().unwrap().is_empty());
}

#[test]
fn a_record_a_whole_listing_leaves_out_is_kept_here() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let dusk = a.id_of("theme", "dusk");
    world
        .server
        .state()
        .records
        .remove(&("theme".to_string(), dusk.clone()));
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64 + 100;
        locked.save().unwrap();
    }
    b.engine.pull(T0 + 13_000).unwrap();
    assert!(b.settings().themes.contains_key("dusk"), "kept here");
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(mirror.gone && mirror.kept);
    let kept = b.engine.kept().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].id.as_str(), kept[0].name.as_str()),
        (dusk.as_str(), "dusk")
    );
}

#[test]
fn fields_a_newer_chord_adds_are_kept_and_laid_where_the_settings_keep_them() {
    let world = World::new();
    let (a, b) = two(&world);
    let mut scout = agent("Scout", "Looks around.");
    scout["colour"] = json!("teal");
    let mut quick = workflow("Quick", 2);
    a.send(
        json!({ "agents": [scout], "workflows": { "list": [quick.clone()] } }),
        T0 + 100,
    );
    let id = a.id_of("workflow", "Quick");
    {
        // A newer Chord adds a field to the workflow, which this build's
        // workflows do not hold.
        let version = world.named("workflow", &id).unwrap().version;
        let mut body = world.held_named("workflow", &id).unwrap();
        body.set(
            "retries",
            crate::account_sync::body::Entry::new(
                json!(3),
                super::world::stamp(T0 + 200),
                crate::account_api::fake::machine::id(4),
            ),
        );
        let record = world.sealed("workflow", &id, version + 1, 4, &body.to_json());
        world.server.state().put_raw(record);
    }
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    assert_eq!(b.settings().agents[0].later["colour"], json!("teal"));
    assert_eq!(workflow_names(&b), ["Quick"]);

    quick["steps"][0]["parallel"] = json!(4);
    b.send(json!({ "workflows": { "list": [quick] } }), T0 + 7_000);
    let held = world.held_named("workflow", &id).unwrap();
    assert_eq!(
        value_of(&held, "retries"),
        json!(3),
        "kept through the write"
    );
    assert_eq!(value_of(&held, "steps")[0]["parallel"], json!(4));
    let mut scout = agent("Scout", "Looks further.");
    scout["colour"] = json!("teal");
    b.send(json!({ "agents": [scout] }), T0 + 8_000);
    let held = world
        .held_named("agent", &b.id_of("agent", "scout"))
        .unwrap();
    assert_eq!(value_of(&held, "colour"), json!("teal"));
    assert_eq!(value_of(&held, "description"), json!("Looks further."));
}

#[test]
fn shipped_agents_and_project_choices_stay_on_the_machine() {
    let world = World::new();
    let (a, _b) = two(&world);
    a.send(
        json!({
            "agents": [
                { "shipped": "Reviewer", "title": "Reviewer", "description": "Mine." },
                agent("Scout", "Looks around."),
            ],
            "hooks": { "everywhere": true, "overrides": { "/work/app": false } },
            "workflows": { "list": [workflow("Quick", 2)], "default": "Quick", "overrides": { "/work/app": null } },
        }),
        T0 + 100,
    );
    assert_eq!(world.live("agent").len(), 1);
    let hooks = world.held("hooks");
    assert_eq!(hooks.fields.keys().collect::<Vec<_>>(), ["everywhere"]);
    let held = world
        .held_named("workflow", &a.id_of("workflow", "Quick"))
        .unwrap();
    for local in ["default", "overrides"] {
        assert!(!held.fields.contains_key(local), "{local}");
    }
}

#[test]
fn a_style_sheet_over_the_bound_stays_here_and_holds_up_nothing() {
    let world = World::new();
    let (a, _b) = two(&world);
    let css = format!(".a {{ content: \"{}\"; }}", "x".repeat(255 * 1024));
    a.settings.set_styles(&css).unwrap();
    a.change(json!({ "chime": true }), T0 + 100);
    assert_eq!(
        a.engine.flush(T0 + 5_000, false).unwrap_err(),
        Error::StyleTooLarge
    );
    assert_eq!(world.held("prefs").fields["chime"].value, json!(true));
    assert!(world.live("style").is_empty());
    assert_eq!(a.engine.next_write().unwrap(), None, "not tried again");
    assert!(a.engine.flush(T0 + 6_000, true).unwrap().is_empty());
    a.settings.set_styles(".a { color: red; }").unwrap();
    assert!(a.engine.note_local(T0 + 7_000).unwrap());
    a.engine.flush(T0 + 12_000, false).unwrap();
    assert_eq!(world.live("style").len(), 1, "a sheet that fits is sent");
}

#[test]
fn a_plugin_on_elsewhere_is_offered_and_one_here_follows() {
    let world = World::new();
    let plugin = |name: &str, on: bool| Plugin {
        id: plugin_id(name),
        on,
        location: Some(TOOLS.into()),
        reference: None,
    };
    let a = world.machine(2);
    *a.local.plugins.lock().unwrap() = Some(vec![plugin("lint", true), plugin("fmt", false)]);
    let a = a.started(T0);
    let b = world.machine(3);
    *b.local.plugins.lock().unwrap() = Some(vec![plugin("fmt", false)]);
    let b = b.started(T0 + 1);
    let offered = b.engine.offered_plugins().unwrap();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].id, plugin_id("lint"));
    assert_eq!(
        offered[0].location.as_deref(),
        Some("https://example.com/tools.git")
    );
    assert!(
        !b.local
            .plugins
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .iter()
            .any(|p| p.id == plugin_id("lint")),
        "offered, never installed"
    );

    a.local.plugins.lock().unwrap().as_mut().unwrap()[1].on = true;
    assert!(a.engine.note_local(T0 + 100).unwrap());
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    let on_here = |b: &Machine| b.local.plugins.lock().unwrap().as_ref().unwrap()[0].on;
    assert!(!on_here(&b), "turning one on waits");
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].kind, "plugins");
    assert_eq!(waiting[0].changed, [plugin_id("fmt")]);
    approve_all(&b, T0 + 6_100);
    assert!(on_here(&b), "turned on once approved");

    a.local.plugins.lock().unwrap().as_mut().unwrap()[1].on = false;
    assert!(a.engine.note_local(T0 + 6_200).unwrap());
    a.engine.flush(T0 + 6_300, true).unwrap();
    b.engine.pull(T0 + 6_400).unwrap();
    assert!(!on_here(&b), "turning one off needs no approval");
    assert!(b.engine.waiting().unwrap().is_empty());

    b.local.plugins.lock().unwrap().as_mut().unwrap().clear();
    assert!(
        b.engine.note_local(T0 + 7_000).unwrap(),
        "a removal is written"
    );
    b.engine.flush(T0 + 12_000, false).unwrap();
    let offered: Vec<String> = b
        .engine
        .offered_plugins()
        .unwrap()
        .into_iter()
        .map(|plugin| plugin.id)
        .collect();
    assert_eq!(
        offered,
        [plugin_id("lint")],
        "the one removed here is not offered back"
    );
    let before = a.local.plugins.lock().unwrap().clone();
    a.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(
        *a.local.plugins.lock().unwrap(),
        before,
        "a removal elsewhere changes nothing here"
    );
}

pub(super) const TOOLS: &str = "https://example.com/tools.git";

pub(super) fn plugin_id(name: &str) -> String {
    format!("{}/{name}", crate::plugins::source_id(TOOLS))
}

#[test]
fn a_plugin_from_an_untrusted_place_is_offered_by_id_alone() {
    let world = World::new();
    let a = world.machine(2);
    let source = crate::plugins::source_id(TOOLS);
    let places = [
        ("local/one", "/Users/someone/plugins"),
        ("file/two", "file:///tmp/plugins"),
        ("dash/three", "https://-oProxyCommand=x/tools.git"),
        (&*format!("{source}/four"), "https://example.com/other.git"),
        (&*format!("{source}/five"), TOOLS),
    ];
    *a.local.plugins.lock().unwrap() = Some(
        places
            .iter()
            .map(|(id, location)| Plugin {
                id: id.to_string(),
                on: true,
                location: Some(location.to_string()),
                reference: Some("main".into()),
            })
            .collect(),
    );
    let _a = a.started(T0);
    let b = world.machine(3);
    *b.local.plugins.lock().unwrap() = Some(Vec::new());
    let b = b.started(T0 + 1);
    let offered = b.engine.offered_plugins().unwrap();
    assert_eq!(offered.len(), 5);
    for plugin in &offered {
        let trusted = plugin.id.ends_with("/five");
        assert_eq!(plugin.location.is_some(), trusted, "{plugin:?}");
        assert_eq!(plugin.reference.is_some(), trusted, "{plugin:?}");
    }
}

/// A starts with a theme and an agent, and B, before joining, holds the
/// same names with other content, the same agent as A's, and one of its
/// own.
fn holding_named_things(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    a.send(
        json!({
            "themes": { "dusk": theme("Dusk") },
            "agents": [agent("Scout", "Theirs."), agent("Twin", "Alike.")]
        }),
        T0 + 100,
    );
    let b = world.machine(3);
    b.set(json!({
        "themes": { "dusk": theme("Evening") },
        "agents": [agent("Scout", "Mine."), agent("Twin", "Alike."), agent("Solo", "Only here.")]
    }));
    (a, b)
}

fn clashes(b: &Machine) -> Vec<(&'static str, String)> {
    match b.engine.start(T0 + 6_000).unwrap() {
        crate::account_sync::Started::Choose(differences) => {
            assert!(differences.kinds.is_empty(), "{differences:?}");
            differences
                .names
                .iter()
                .map(|clash| (clash.kind, clash.name.clone()))
                .collect()
        }
        started => panic!("{started:?}"),
    }
}

/// Answers for every clash on `b`, each keeping `keep` of a name drawn
/// from the clash, with the account's copy as the dialog shows it.
fn answered(b: &Machine, keep: Keep) -> Names {
    b.engine
        .differing()
        .unwrap()
        .names
        .into_iter()
        .fold(Names::new("Laptop"), |names, clash| {
            names
                .with(clash.kind, &clash.id, keep)
                .shown(clash.kind, &clash.id, clash.account)
        })
}

/// What `machine` holds as Scout's description, when it holds a Scout.
fn scout(machine: &Machine) -> Option<String> {
    machine
        .settings()
        .agents
        .iter()
        .find(|agent| agent.title == "Scout")
        .map(|agent| agent.description.clone())
}

/// Passes the sync back and forth so each machine reads what the other
/// sent, and answers what waits on `b` after.
fn settle(a: &Machine, b: &Machine, now: u64) -> Vec<Option<String>> {
    b.engine.pull(now).unwrap();
    a.engine.pull(now + 1_000).unwrap();
    b.engine.pull(now + 2_000).unwrap();
    b.engine
        .waiting()
        .unwrap()
        .into_iter()
        .map(|waiting| waiting.name)
        .collect()
}

#[test]
fn joining_reports_each_name_both_sides_hold_differently() {
    let world = World::new();
    let (_a, b) = holding_named_things(&world);
    let mut found = clashes(&b);
    found.sort();
    assert_eq!(
        found,
        [
            ("agent", "Scout".to_string()),
            ("theme", "dusk".to_string())
        ]
    );
}

#[test]
fn keeping_both_names_this_machines_after_the_machine() {
    let world = World::new();
    let (a, b) = holding_named_things(&world);
    clashes(&b);
    b.engine
        .choose(Choice::Account, &answered(&b, Keep::Both), T0 + 6_100)
        .unwrap();
    let themes = b.settings().themes;
    assert_eq!(themes["dusk"].label, "Dusk", "the account's keeps the name");
    assert_eq!(themes["dusk-laptop"].label, "Evening (Laptop)");
    let mut mine = titles(&b);
    mine.sort();
    assert_eq!(mine, ["Scout", "Scout (Laptop)", "Solo", "Twin"]);
    assert_eq!(
        scout(&b).as_deref(),
        Some("Theirs."),
        "the choice approved it"
    );
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(
        settle(&a, &b, T0 + 7_000).is_empty(),
        "nothing is asked again"
    );

    assert_eq!(a.settings().themes["dusk-laptop"].label, "Evening (Laptop)");
    let mut names: Vec<String> = a
        .engine
        .waiting()
        .unwrap()
        .into_iter()
        .filter_map(|waiting| waiting.name)
        .collect();
    names.sort();
    assert_eq!(names, ["Scout (Laptop)", "Solo"]);
    assert_eq!(titles(&a), ["Scout", "Twin"], "nothing laid unapproved");
}

#[test]
fn keeping_both_on_a_machine_with_a_long_name_still_renames_and_settles() {
    let world = World::new();
    let (a, b) = holding_named_things(&world);
    clashes(&b);
    let long = "Build Runner Virtual Machine of the Night Shift";
    assert!(long.chars().count() > crate::agents::LONGEST_TITLE);
    let names =
        b.engine
            .differing()
            .unwrap()
            .names
            .into_iter()
            .fold(Names::new(long), |names, clash| {
                names.with(clash.kind, &clash.id, Keep::Both).shown(
                    clash.kind,
                    &clash.id,
                    clash.account,
                )
            });
    b.engine
        .choose(Choice::Account, &names, T0 + 6_100)
        .unwrap();
    let mut mine = titles(&b);
    mine.sort();
    assert_eq!(
        mine,
        ["Scout", "Scout (Build Runner Virtual Mac)", "Solo", "Twin"]
    );
    assert!(b
        .settings()
        .themes
        .contains_key("dusk-build-runner-virtual-mac"));
    assert_eq!(scout(&b).as_deref(), Some("Theirs."));
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(
        settle(&a, &b, T0 + 7_000).is_empty(),
        "nothing is asked again"
    );
}

#[test]
fn keeping_the_accounts_sets_this_machines_aside() {
    let world = World::new();
    let (a, b) = holding_named_things(&world);
    clashes(&b);
    b.engine
        .choose(Choice::Account, &answered(&b, Keep::Account), T0 + 6_100)
        .unwrap();
    assert_eq!(b.settings().themes["dusk"].label, "Dusk");
    assert_eq!(b.settings().themes.len(), 1);
    let aside = b.engine.folder().aside();
    assert_eq!(aside[0]["values"]["theme"]["dusk"]["label"], "Evening");
    assert_eq!(aside[0]["values"]["agent"]["Scout"]["description"], "Mine.");
    assert_eq!(
        scout(&b).as_deref(),
        Some("Theirs."),
        "the choice approved it"
    );
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(
        settle(&a, &b, T0 + 7_000).is_empty(),
        "nothing is asked again"
    );
    assert_eq!(a.settings().themes["dusk"].label, "Dusk");
    let waiting = a.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].name.as_deref(), Some("Solo"));
}

#[test]
fn keeping_this_machines_writes_it_over_the_accounts() {
    let world = World::new();
    let (a, b) = holding_named_things(&world);
    clashes(&b);
    b.engine
        .choose(
            Choice::Account,
            &answered(&b, Keep::ThisMachine),
            T0 + 6_100,
        )
        .unwrap();
    assert_eq!(b.settings().themes["dusk"].label, "Evening");
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(
        settle(&a, &b, T0 + 7_000).is_empty(),
        "nothing is asked again"
    );
    assert_eq!(scout(&b).as_deref(), Some("Mine."));
    assert_eq!(a.settings().themes["dusk"].label, "Evening");
    let scout = a
        .engine
        .waiting()
        .unwrap()
        .into_iter()
        .find(|waiting| waiting.name.as_deref() == Some("Scout"))
        .expect("B's Scout waits on A");
    assert_eq!(scout.incoming.unwrap()["description"], json!("Mine."));
    assert_eq!(
        a.settings()
            .agents
            .iter()
            .find(|agent| agent.title == "Scout")
            .unwrap()
            .description,
        "Theirs."
    );
}

#[test]
fn a_clash_settled_on_joining_asks_again_once_it_changes() {
    let world = World::new();
    let (a, b) = holding_named_things(&world);
    clashes(&b);
    b.engine
        .choose(Choice::Account, &answered(&b, Keep::Account), T0 + 6_100)
        .unwrap();
    assert!(settle(&a, &b, T0 + 7_000).is_empty());
    a.change(
        json!({ "agents": [agent("Scout", "Changed."), agent("Twin", "Alike.")] }),
        T0 + 10_000,
    );
    a.engine.flush(T0 + 10_000, true).unwrap();
    b.engine.pull(T0 + 11_000).unwrap();
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1, "the approval held that copy alone");
    assert_eq!(
        waiting[0].incoming.as_ref().unwrap()["description"],
        "Changed."
    );
    assert_eq!(scout(&b).as_deref(), Some("Theirs."));
}

#[test]
fn the_accounts_copy_waits_when_it_is_not_what_was_shown() {
    for (keep, shown) in [
        (Keep::Account, false),
        (Keep::Both, false),
        (Keep::Account, true),
    ] {
        let world = World::new();
        let (a, b) = holding_named_things(&world);
        clashes(&b);
        let names = if shown {
            // Shown the account's Scout before A changed it.
            let names = answered(&b, keep);
            a.change(
                json!({ "agents": [agent("Scout", "Changed."), agent("Twin", "Alike.")] }),
                T0 + 6_050,
            );
            a.engine.flush(T0 + 6_050, true).unwrap();
            names
        } else {
            let mut names = answered(&b, keep);
            names.shown.clear();
            names
        };
        b.engine
            .choose(Choice::Account, &names, T0 + 6_100)
            .unwrap();
        let waiting = b.engine.waiting().unwrap();
        assert_eq!(waiting.len(), 1, "{keep:?} shown {shown}");
        assert_eq!(waiting[0].name.as_deref(), Some("Scout"));
        assert_ne!(scout(&b).as_deref(), Some("Changed."));
    }
}

/// A starts with `theirs`, and B, before joining, holds `mine`.
fn joining_with(world: &World, theirs: Value, mine: Value) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    a.send(theirs, T0 + 100);
    let b = world.machine(3);
    b.set(mine);
    (a, b)
}

/// Joins B keeping `keep` of every clash, which must be one of `kind`.
fn join_keeping(b: &Machine, kind: &str, keep: Keep) {
    let found = clashes(b);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, kind);
    b.engine
        .choose(Choice::Account, &answered(b, keep), T0 + 6_100)
        .unwrap();
}

/// Build and review as it ships, as the settings file holds it.
fn build_and_review() -> Value {
    serde_json::to_value(&crate::workflow::Workflows::default().list).unwrap()
}

/// The shipped workflows, with Build and review changed by `change`.
fn shipped_with(change: impl Fn(&mut Value)) -> Value {
    let mut list = build_and_review();
    change(&mut list[0]);
    json!({ "workflows": { "list": list } })
}

/// What B holds as Build and review's orchestrator model.
fn orchestrator(b: &Machine) -> String {
    b.settings()
        .workflows
        .list
        .iter()
        .find(|workflow| workflow.name == crate::workflow::DEFAULT_NAME)
        .map(|workflow| workflow.orchestrator.model.clone())
        .unwrap_or_default()
}

#[test]
fn a_shipped_workflow_settled_on_joining_is_not_asked_again() {
    for keep in [Keep::Account, Keep::Both, Keep::ThisMachine] {
        let world = World::new();
        let theirs = shipped_with(|workflow| workflow["orchestrator"]["model"] = json!("opus"));
        let (a, b) = joining_with(&world, theirs, json!({}));
        join_keeping(&b, "workflow", keep);
        assert!(b.engine.waiting().unwrap().is_empty(), "{keep:?}");
        assert!(settle(&a, &b, T0 + 7_000).is_empty(), "{keep:?}");
        let expected = if keep == Keep::ThisMachine {
            "fable"
        } else {
            "opus"
        };
        assert_eq!(orchestrator(&b), expected, "{keep:?}");
        if keep == Keep::Both {
            let mut names = workflow_names(&b);
            names.sort();
            assert_eq!(
                names,
                ["Build and review", "Build and review (Laptop)", "Direct"]
            );
        }
    }
}

#[test]
fn a_workflow_whose_difference_the_dialog_leaves_out_waits() {
    for keep in [Keep::Account, Keep::Both] {
        let world = World::new();
        let theirs = shipped_with(|workflow| {
            workflow["orchestrator"]["model"] = json!("opus");
            workflow["steps"][1]["reviewerApproves"] = json!(false);
        });
        let (_a, b) = joining_with(&world, theirs, json!({}));
        join_keeping(&b, "workflow", keep);
        let waiting = b.engine.waiting().unwrap();
        assert_eq!(waiting.len(), 1, "{keep:?}");
        assert_eq!(waiting[0].name.as_deref(), Some("Build and review"));
        assert_ne!(orchestrator(&b), "opus", "{keep:?}");
    }
}

#[test]
fn a_team_settled_on_joining_is_not_asked_again() {
    let crew =
        |agent: &str| json!({ "teams": [{ "name": "Crew", "members": [{ "agent": agent }] }] });
    for keep in [Keep::Account, Keep::Both, Keep::ThisMachine] {
        let world = World::new();
        let (a, b) = joining_with(&world, crew("Reviewer"), crew("Developer"));
        join_keeping(&b, "team", keep);
        assert!(b.engine.waiting().unwrap().is_empty(), "{keep:?}");
        assert!(settle(&a, &b, T0 + 7_000).is_empty(), "{keep:?}");
        let teams = b.settings().teams.unwrap_or_default();
        let crew = teams.iter().find(|team| team.name == "Crew").unwrap();
        let expected = if keep == Keep::ThisMachine {
            "Developer"
        } else {
            "Reviewer"
        };
        assert_eq!(crew.members[0].agent, expected, "{keep:?}");
    }
}

#[test]
fn a_team_whose_difference_the_dialog_leaves_out_waits() {
    for keep in [Keep::Account, Keep::Both] {
        let world = World::new();
        let (_a, b) = joining_with(
            &world,
            json!({ "teams": [team("Crew", 2)] }),
            json!({ "teams": [team("Crew", 1)] }),
        );
        join_keeping(&b, "team", keep);
        let waiting = b.engine.waiting().unwrap();
        assert_eq!(waiting.len(), 1, "{keep:?}");
        assert_eq!(waiting[0].name.as_deref(), Some("Crew"));
    }
}

#[test]
fn an_agent_whose_difference_the_dialog_cuts_or_leaves_out_waits() {
    let long = |last: &str| {
        let mut lines: Vec<String> = (1..8).map(|n| format!("Line {n}.")).collect();
        lines.push(last.to_string());
        lines.join("\n")
    };
    let mut reads_only = agent("Scout", "Mine.");
    reads_only["readsOnly"] = json!(true);
    let cases = [
        (
            agent("Scout", "Theirs."),
            reads_only,
            "a fact the lines leave out",
        ),
        (
            agent("Scout", &long("Theirs.")),
            agent("Scout", &long("Mine.")),
            "a line past the cut",
        ),
    ];
    for (theirs, mine, case) in cases {
        for keep in [Keep::Account, Keep::Both] {
            let world = World::new();
            let (_a, b) = joining_with(
                &world,
                json!({ "agents": [theirs.clone()] }),
                json!({ "agents": [mine.clone()] }),
            );
            join_keeping(&b, "agent", keep);
            let waiting = b.engine.waiting().unwrap();
            assert_eq!(waiting.len(), 1, "{case}, {keep:?}");
            assert_eq!(waiting[0].name.as_deref(), Some("Scout"));
        }
    }
}

#[test]
fn keeping_both_when_this_machines_copy_cannot_be_renamed_leaves_the_accounts_waiting() {
    let world = World::new();
    let (_a, b) = holding_named_things(&world);
    clashes(&b);
    // Every name the machine's name gives this machine's Scout is taken.
    let mut taken = vec![agent("Scout", "Mine.")];
    for copy in 1..=9 {
        let mark = if copy == 1 {
            "Laptop".to_string()
        } else {
            format!("Laptop {copy}")
        };
        taken.push(agent(&format!("Scout ({mark})"), "Taken."));
    }
    b.set(json!({ "agents": taken }));
    let names = answered(&b, Keep::Both);
    b.engine
        .choose(Choice::Account, &names, T0 + 6_100)
        .unwrap();
    assert_eq!(scout(&b).as_deref(), Some("Mine."), "this machine's stays");
    let waiting = b.engine.waiting().unwrap();
    assert!(
        waiting
            .iter()
            .any(|waiting| waiting.name.as_deref() == Some("Scout")),
        "{waiting:?}"
    );
}

#[test]
fn a_choice_that_failed_after_approving_can_keep_this_machines_instead() {
    let world = World::new();
    let (a, b) = holding_named_things(&world);
    clashes(&b);
    *b.local.refuse_next.lock().unwrap() = true;
    assert!(b
        .engine
        .choose(Choice::Account, &answered(&b, Keep::Account), T0 + 6_100)
        .is_err());
    assert_eq!(scout(&b).as_deref(), Some("Mine."));
    b.engine
        .choose(
            Choice::Account,
            &answered(&b, Keep::ThisMachine),
            T0 + 6_200,
        )
        .unwrap();
    assert_eq!(scout(&b).as_deref(), Some("Mine."));
    assert!(settle(&a, &b, T0 + 7_000).is_empty());
    assert_eq!(scout(&b).as_deref(), Some("Mine."));
    assert_eq!(
        scout(&a).as_deref(),
        Some("Theirs."),
        "B's Scout waits on A"
    );
}

/// A team as a version before builders wrote it: delegating, so no
/// `startOnly`, or with the lead building, `startOnly: false`.
fn earlier_team(name: &str, lead_builds: bool) -> Value {
    let mut team = json!({
        "name": name,
        "members": [{ "agent": "Developer" }, { "agent": "Reviewer" }],
        "gates": [{ "who": "Reviewer", "when": "change" }]
    });
    if lead_builds {
        team["startOnly"] = json!(false);
    }
    team
}

/// Puts the team record `team` on the server as device `device` wrote it.
fn put_team(world: &World, machine: &Machine, team: &Value, device: u8) -> String {
    let name = team["name"].as_str().unwrap();
    let record_id = machine.id_of("team", name);
    let fields: Vec<(&str, Value, super::super::body::Stamp)> = team
        .as_object()
        .unwrap()
        .iter()
        .map(|(field, value)| (field.as_str(), value.clone(), super::world::stamp(T0 + 50)))
        .collect();
    let version = world.named("team", &record_id).map_or(1, |r| r.version + 1);
    world
        .server
        .state()
        .put_raw(world.record("team", &record_id, version, device, &fields));
    record_id
}

fn team_named(machine: &Machine, name: &str) -> crate::team::Team {
    machine
        .settings()
        .teams
        .unwrap_or_default()
        .into_iter()
        .find(|team| team.name == name)
        .unwrap()
}

#[test]
fn a_team_an_earlier_version_wrote_is_laid_as_it_worked_there() {
    let world = World::new();
    let (_a, b) = two(&world);
    put_team(&world, &b, &earlier_team("Crew", false), 4);
    put_team(&world, &b, &earlier_team("Solo", true), 4);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    // A delegating team gives the change to its first member that may
    // change files; one where the lead built still has the lead build.
    assert_eq!(team_named(&b, "Crew").build.as_deref(), Some("Developer"));
    assert_eq!(team_named(&b, "Solo").build, None);
    assert!(
        !b.engine.note_local(T0 + 7_000).unwrap(),
        "nothing to write back"
    );
}

#[test]
fn a_team_whose_lead_builds_is_written_so_an_earlier_version_lets_it() {
    let world = World::new();
    let (a, _b) = two(&world);
    a.send(
        json!({ "teams": [
            { "name": "Solo", "members": [{ "agent": "Tester" }], "gates": [] },
            { "name": "Pair", "build": "Tester", "members": [{ "agent": "Tester" }], "gates": [] }
        ] }),
        T0 + 100,
    );
    let solo = world.held_named("team", &a.id_of("team", "Solo")).unwrap();
    assert_eq!(value_of(&solo, "startOnly"), json!(false));
    assert!(!solo.fields.contains_key("build"));
    let pair = world.held_named("team", &a.id_of("team", "Pair")).unwrap();
    assert_eq!(value_of(&pair, "build"), json!("Tester"));
    assert!(!pair.fields.contains_key("startOnly"));
}

#[test]
fn an_upgrade_alone_writes_no_team() {
    let world = World::new();
    let b = world.machine(3).started(T0);
    let old = earlier_team("Crew", false);
    // The account and this machine's file hold the team as the version
    // before wrote it, and the mirror has it as last seen then.
    let record_id = put_team(&world, &b, &old, 3);
    std::fs::write(
        crate::settings::settings_path(&b.home),
        json!({ "teams": [old.clone()] }).to_string(),
    )
    .unwrap();
    let puts = world.puts();
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64;
        let mirror = locked.state.mirror_mut("team", &record_id);
        mirror.version = world.named("team", &record_id).unwrap().version;
        mirror.body = world.held_named("team", &record_id).unwrap();
        mirror.seen = old
            .as_object()
            .unwrap()
            .iter()
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect();
        locked.save().unwrap();
    }
    assert_eq!(team_named(&b, "Crew").build.as_deref(), Some("Developer"));
    assert!(
        !b.engine.note_local(T0 + 1_000).unwrap(),
        "nothing is stamped"
    );
    b.engine.flush(T0 + 6_000, false).unwrap();
    assert_eq!(world.puts(), puts, "nothing is written");
    assert!(b.engine.waiting().unwrap().is_empty());
}

#[test]
fn a_team_unchanged_since_an_earlier_version_meets_no_clash_on_joining() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    put_team(&world, &a, &earlier_team("Crew", false), 4);
    let b = world.machine(3);
    b.set(json!({ "teams": [{
        "name": "Crew",
        "build": "Developer",
        "members": [{ "agent": "Developer" }, { "agent": "Reviewer" }],
        "gates": [{ "who": "Reviewer", "when": "change" }]
    }] }));
    if let crate::account_sync::Started::Choose(differences) = b.engine.start(T0 + 6_000).unwrap() {
        assert!(differences.names.is_empty(), "{differences:?}");
    }
}

#[test]
fn a_team_whose_builder_alone_differs_is_shown_whole_on_joining() {
    let crew = |build: &str| {
        json!({ "teams": [{
            "name": "Crew",
            "build": build,
            "members": [{ "agent": "Developer" }, { "agent": "Tester" }]
        }] })
    };
    let world = World::new();
    let (_a, b) = joining_with(&world, crew("Developer"), crew("Tester"));
    join_keeping(&b, "team", Keep::Account);
    assert!(b.engine.waiting().unwrap().is_empty());
    assert_eq!(team_named(&b, "Crew").build.as_deref(), Some("Developer"));
}
