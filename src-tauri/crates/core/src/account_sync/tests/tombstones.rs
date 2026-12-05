//! Deletions: a machine removes its copy of a thing only for a sealed
//! tombstone later than every time it holds for the record. Anything else
//! marks the record gone and keeps the copy, for the user to remove here
//! too or write back.

use serde_json::json;

use super::named::{agent, approve_all, theme, titles};
use super::world::{Machine, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_crypto::envelope::{open_tombstone, seal_record, seal_tombstone, RecordPlace};
use crate::account_crypto::wire::{Record, WriteResult};
use crate::account_sync::body::Stamp;
use crate::account_sync::engine::Why;

/// Seals a tombstone body for a theme id and version.
type Seal = fn(&World, &str, u64, Stamp) -> Vec<u8>;

fn two(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    (a, b)
}

/// The deleted form of `record` one version on, holding `body`.
fn deleted(record: &Record, version: u64, schema: u32, body: Option<Vec<u8>>) -> Record {
    Record {
        version,
        schema,
        size: 0,
        deleted: true,
        body: body.map(Into::into),
        ..record.clone()
    }
}

/// A tombstone holding `t`, sealed for the place given.
fn tombstone(world: &World, kind: &str, record_id: &str, version: u64, t: Stamp) -> Vec<u8> {
    let place = RecordPlace {
        account: &id(1),
        kind,
        id: record_id,
        version,
        schema: 1,
    };
    let json = serde_json::to_vec(&json!({ "t": t.to_string() })).unwrap();
    seal_tombstone(&world.epoch_keys(), &place, &json).unwrap()
}

/// The time a deleted record's tombstone holds.
fn time_of(world: &World, record: &Record) -> Stamp {
    let place = RecordPlace {
        account: &id(1),
        kind: &record.kind,
        id: &record.id,
        version: record.version,
        schema: record.schema,
    };
    let envelope = record.body.as_ref().expect("a tombstone");
    let json = open_tombstone(&world.epoch_keys(), &place, envelope.as_slice()).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
    Stamp::parse(value["t"].as_str().unwrap()).unwrap()
}

/// A theme called dusk made on `a` and taken in on `b`, with its id.
fn dusk_on_both(a: &Machine, b: &Machine) -> String {
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.settings().themes.contains_key("dusk"));
    a.id_of("theme", "dusk")
}

fn kept_ids(machine: &Machine) -> Vec<String> {
    machine
        .engine
        .kept()
        .unwrap()
        .into_iter()
        .map(|kept| kept.id)
        .collect()
}

#[test]
fn a_deletion_is_written_as_a_tombstone_later_than_every_time_of_the_copy() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    // Another machine's label, at a time outside this machine's margin.
    let record = world.named("theme", &dusk).unwrap();
    let mut body = world.held_named("theme", &dusk).unwrap();
    let ahead = Stamp::new(T0 + 3_600_000, 7);
    body.fields.get_mut("label").unwrap().stamp = ahead;
    let ahead_record = world.sealed("theme", &dusk, record.version + 1, 4, &body.to_json());
    world.server.state().put_raw(ahead_record);
    a.engine.pull(T0 + 6_500).unwrap();

    a.send(json!({ "themes": {} }), T0 + 7_000);
    let gone = world.named("theme", &dusk).unwrap();
    assert!(gone.deleted);
    assert_eq!(gone.schema, 1);
    assert_eq!(gone.version, record.version + 2);
    let t = time_of(&world, &gone);
    assert!(t > ahead, "{t} is later than {ahead}");
    let mirror = a.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(mirror.gone && !mirror.kept);
    assert!(mirror.body.fields.is_empty());

    b.engine.pull(T0 + 13_000).unwrap();
    assert!(
        b.settings().themes.is_empty(),
        "removed for a sealed deletion"
    );
    assert!(b.engine.kept().unwrap().is_empty());
    let a = a.restarted(&world);
    a.send(json!({ "themes": { "dusk": theme("Again") } }), T0 + 14_000);
    assert!(world
        .held_named("theme", &dusk)
        .unwrap()
        .fields
        .values()
        .all(|entry| entry.stamp > t));
}

#[test]
fn a_deletion_without_a_tombstone_keeps_the_theme_and_style_sheet_here() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    a.settings.set_styles(".a { color: red; }").unwrap();
    a.engine.note_local(T0 + 6_100).unwrap();
    a.engine.flush(T0 + 6_100, true).unwrap();
    b.engine.pull(T0 + 6_200).unwrap();
    assert_eq!(b.settings.styles().css, ".a { color: red; }");
    let style = a.id_of("style", "user");
    for record_id in [&dusk, &style] {
        let kind = if record_id == &dusk { "theme" } else { "style" };
        let record = world.named(kind, record_id).unwrap();
        let forged = deleted(&record, record.version + 1, 1, None);
        world.server.state().put_raw(forged);
    }

    let pulled = b.engine.pull(T0 + 7_000).unwrap();
    assert!(pulled.skipped.is_empty(), "{:?}", pulled.skipped);
    assert!(b.settings().themes.contains_key("dusk"), "kept here");
    assert_eq!(b.settings.styles().css, ".a { color: red; }", "kept here");
    let mut kept = kept_ids(&b);
    kept.sort();
    let mut both = vec![dusk.clone(), style.clone()];
    both.sort();
    assert_eq!(kept, both);
    let names: Vec<String> = b
        .engine
        .kept()
        .unwrap()
        .into_iter()
        .map(|k| k.name)
        .collect();
    assert!(names.contains(&"dusk".to_string()) && names.contains(&"user".to_string()));
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(mirror.gone && mirror.kept);
    assert!(!mirror.body.fields.is_empty(), "the copy is kept whole");

    let b = b.restarted(&world);
    b.engine.catch_up(T0 + 8_000).unwrap();
    assert!(
        b.settings().themes.contains_key("dusk"),
        "catching up keeps it"
    );
    assert_eq!(b.settings.styles().css, ".a { color: red; }");
    assert_eq!(kept_ids(&b).len(), 2);
}

#[test]
fn a_tombstone_bound_to_another_place_does_not_open_and_keeps_the_copy() {
    let t = Stamp::new(T0 + 20_000, 0);
    let cases: [(&str, Seal); 4] = [
        ("another version", |world, dusk, version, t| {
            tombstone(world, "theme", dusk, version + 1, t)
        }),
        ("another id", |world, _, version, t| {
            tombstone(
                world,
                "theme",
                "0123456789abcdef0123456789abcdef",
                version,
                t,
            )
        }),
        ("another kind", |world, dusk, version, t| {
            tombstone(world, "agent", dusk, version, t)
        }),
        ("a record's body", |world, dusk, version, t| {
            let place = RecordPlace {
                account: &id(1),
                kind: "theme",
                id: dusk,
                version,
                schema: 1,
            };
            let json = serde_json::to_vec(&json!({ "t": t.to_string() })).unwrap();
            seal_record(&world.epoch_keys(), &place, &json).unwrap()
        }),
    ];
    for (case, seal) in cases {
        let world = World::new();
        let (a, b) = two(&world);
        let dusk = dusk_on_both(&a, &b);
        let record = world.named("theme", &dusk).unwrap();
        let version = record.version + 1;
        let body = seal(&world, &dusk, version, t);
        world
            .server
            .state()
            .put_raw(deleted(&record, version, 1, Some(body)));
        let pulled = b.engine.pull(T0 + 30_000).unwrap();
        assert!(
            b.settings().themes.contains_key("dusk"),
            "{case}: kept here"
        );
        assert_eq!(kept_ids(&b), std::slice::from_ref(&dusk), "{case}");
        let whys: Vec<Why> = pulled.skipped.iter().map(|s| s.why).collect();
        assert_eq!(whys, [Why::DoesNotOpen], "{case}");
    }
}

#[test]
fn an_agent_deleted_with_a_tombstone_waits_and_one_without_neither_waits_nor_goes() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "agents": [agent("Scout", "Looks around.")] }),
        T0 + 100,
    );
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    assert_eq!(titles(&b), ["Scout"]);

    a.send(json!({ "agents": [] }), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].incoming.is_none(), "the removal waits");
    assert_eq!(titles(&b), ["Scout"]);

    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "agents": [agent("Guide", "Shows the way.")] }),
        T0 + 100,
    );
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    let guide = a.id_of("agent", "Guide");
    let record = world.named("agent", &guide).unwrap();
    world
        .server
        .state()
        .put_raw(deleted(&record, record.version + 1, 1, None));
    b.engine.pull(T0 + 7_000).unwrap();
    assert!(b.engine.waiting().unwrap().is_empty(), "nothing waits");
    assert_eq!(titles(&b), ["Guide"], "nothing goes");
    assert_eq!(kept_ids(&b), [guide]);
}

/// `b` keeps dusk after a deletion without a tombstone; answers the
/// version the account's record is deleted at.
fn kept_dusk(world: &World, a: &Machine, b: &Machine) -> (String, u64) {
    let dusk = dusk_on_both(a, b);
    let record = world.named("theme", &dusk).unwrap();
    let version = record.version + 1;
    world
        .server
        .state()
        .put_raw(deleted(&record, version, 1, None));
    b.engine.pull(T0 + 7_000).unwrap();
    assert_eq!(kept_ids(b), std::slice::from_ref(&dusk));
    (dusk, version)
}

#[test]
fn writing_a_kept_copy_back_makes_the_record_live_again() {
    let world = World::new();
    let (a, b) = two(&world);
    let (dusk, version) = kept_dusk(&world, &a, &b);
    let before = b.state().mirror("theme", &dusk).cloned().unwrap();

    b.engine.write_back("theme", &dusk, T0 + 8_000).unwrap();
    assert!(b.engine.kept().unwrap().is_empty(), "no longer listed");
    b.engine.flush(T0 + 8_000, true).unwrap();
    let record = world.named("theme", &dusk).unwrap();
    assert!(!record.deleted);
    assert_eq!(record.version, version + 1);
    let held = world.held_named("theme", &dusk).unwrap();
    for (field, entry) in &before.body.fields {
        let written = &held.fields[field];
        assert_eq!(written.value, entry.value, "{field}");
        assert!(written.stamp > entry.stamp, "{field} at a new time");
    }
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(!mirror.gone && !mirror.kept && mirror.pending.is_empty());
    assert!(b.state().kept.is_empty());
}

#[test]
fn removing_a_kept_copy_here_too_sends_nothing() {
    let world = World::new();
    let (a, b) = two(&world);
    let (dusk, version) = kept_dusk(&world, &a, &b);
    let puts = world.puts();

    b.engine.remove_kept("theme", &dusk, T0 + 8_000).unwrap();
    assert!(!b.settings().themes.contains_key("dusk"));
    assert!(b.engine.kept().unwrap().is_empty());
    b.engine.flush(T0 + 8_000, true).unwrap();
    assert_eq!(world.puts(), puts, "nothing sent");
    let record = world.named("theme", &dusk).unwrap();
    assert!(record.deleted && record.body.is_none());
    assert_eq!(record.version, version);
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(mirror.gone && !mirror.kept && !mirror.deleting);
    assert_eq!(
        b.engine.remove_kept("theme", &dusk, T0 + 9_000),
        Err(crate::account_sync::Error::NotKept)
    );
}

#[test]
fn an_old_tombstone_served_again_after_the_thing_was_made_again_is_not_acted_on() {
    let world = World::new();
    let (a, _b) = two(&world);
    a.send(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 100);
    a.send(json!({ "themes": {} }), T0 + 7_000);
    let dusk = a.id_of("theme", "dusk");
    let old = world.named("theme", &dusk).unwrap();
    assert!(old.deleted && old.body.is_some());

    a.send(
        json!({ "themes": { "dusk": theme("Dusk again") } }),
        T0 + 14_000,
    );
    assert!(!world.named("theme", &dusk).unwrap().deleted);
    // The server forgets the record, so the next write is answered that
    // it is not there and the thing is written as new, at version 1.
    world
        .server
        .state()
        .records
        .remove(&("theme".to_string(), dusk.clone()));
    a.send(
        json!({ "themes": { "dusk": theme("Dusk later") } }),
        T0 + 21_000,
    );
    assert_eq!(world.named("theme", &dusk).unwrap().version, 1);
    assert_eq!(a.state().mirror("theme", &dusk).unwrap().version, 1);

    // It then serves the old tombstone at the version it is bound to.
    world.server.state().put_raw(old);
    let pulled = a.engine.pull(T0 + 30_000).unwrap();
    assert_eq!(a.settings().themes["dusk"].label, "Dusk later", "kept here");
    assert_eq!(kept_ids(&a), std::slice::from_ref(&dusk));
    let whys: Vec<Why> = pulled.skipped.iter().map(|s| s.why).collect();
    assert_eq!(whys, [Why::OlderTombstone]);
}

#[test]
fn the_tombstone_a_written_back_copy_overrode_is_not_acted_on_when_served_again() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    let record = world.named("theme", &dusk).unwrap();
    a.send(json!({ "themes": {} }), T0 + 7_000);
    let sealed = world.named("theme", &dusk).unwrap();
    // The server hands b the deletion without its tombstone.
    let mut bare = sealed.clone();
    bare.body = None;
    world.server.state().put_raw(bare);
    b.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(kept_ids(&b), std::slice::from_ref(&dusk));
    b.engine.write_back("theme", &dusk, T0 + 14_000).unwrap();
    b.engine.flush(T0 + 14_000, true).unwrap();
    assert!(!world.named("theme", &dusk).unwrap().deleted);

    // Brought back below the deletion's version, as a server can, and
    // served the tombstone the write overrode.
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.mirror_mut("theme", &dusk).version = record.version;
        locked.save().unwrap();
    }
    world.server.state().put_raw(sealed);
    let pulled = b.engine.pull(T0 + 20_000).unwrap();
    assert!(b.settings().themes.contains_key("dusk"), "kept here");
    assert_eq!(kept_ids(&b), [dusk]);
    let whys: Vec<Why> = pulled.skipped.iter().map(|s| s.why).collect();
    assert_eq!(whys, [Why::OlderTombstone]);
}

#[test]
fn a_body_at_the_kept_version_says_the_record_is_live() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    let record = world.named("theme", &dusk).unwrap();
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
    b.engine.pull(T0 + 7_000).unwrap();
    assert_eq!(
        kept_ids(&b),
        std::slice::from_ref(&dusk),
        "left out of a whole listing"
    );
    let kept = b.state().mirror("theme", &dusk).unwrap().version;
    assert_eq!(kept, record.version);

    world.server.state().put_raw(record);
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.feed = 0;
        locked.save().unwrap();
    }
    b.engine.pull(T0 + 8_000).unwrap();
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(!mirror.gone && !mirror.kept);
    assert!(b.engine.kept().unwrap().is_empty());
    assert!(b.state().kept.is_empty());

    b.send(json!({ "themes": {} }), T0 + 9_000);
    let gone = world.named("theme", &dusk).unwrap();
    assert!(gone.deleted && gone.body.is_some(), "a sealed deletion");
}

#[test]
fn a_removal_met_by_a_deletion_without_a_tombstone_or_none_is_not_kept() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    let record = world.named("theme", &dusk).unwrap();
    world
        .server
        .state()
        .put_raw(deleted(&record, record.version + 1, 1, None));
    b.send(json!({ "themes": {} }), T0 + 7_000);
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(mirror.gone && !mirror.kept && !mirror.deleting);
    assert!(b.state().kept.is_empty());
    assert!(b.engine.kept().unwrap().is_empty());

    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    world
        .server
        .state()
        .records
        .remove(&("theme".to_string(), dusk.clone()));
    b.send(json!({ "themes": {} }), T0 + 7_000);
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert!(mirror.gone && !mirror.kept && !mirror.deleting);
    assert!(b.state().kept.is_empty());
}

#[test]
fn a_deletion_answered_with_the_version_it_named_laid_nothing() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    let version = world.named("theme", &dusk).unwrap().version;
    world.fake.answer(200, &WriteResult { version, feed: 99 });
    b.send(json!({ "themes": {} }), T0 + 7_000);
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert_eq!(mirror.version, version);
    assert!(mirror.gone && !mirror.deleting && !mirror.kept);
    assert!(!mirror.body.fields.is_empty(), "the copy last read is kept");
}

#[test]
fn a_deletion_at_a_newer_schema_is_decided_before_the_schema() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    let record = world.named("theme", &dusk).unwrap();
    let version = record.version + 1;
    // Sealed as a tombstone is, with schema 1, and stored as schema 2.
    let body = tombstone(&world, "theme", &dusk, version, Stamp::new(T0 + 20_000, 0));
    world
        .server
        .state()
        .put_raw(deleted(&record, version, 2, Some(body)));
    let pulled = b.engine.pull(T0 + 30_000).unwrap();
    let mirror = b.state().mirror("theme", &dusk).cloned().unwrap();
    assert_eq!(mirror.passed_schema, 0, "not passed over for its schema");
    assert!(mirror.gone && mirror.kept);
    assert!(b.settings().themes.contains_key("dusk"));
    let whys: Vec<Why> = pulled.skipped.iter().map(|s| s.why).collect();
    assert_eq!(whys, [Why::DoesNotOpen]);
}

#[test]
fn records_found_gone_before_deletions_were_checked_keep_what_is_still_here() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    b.send(
        json!({ "themes": { "dusk": theme("Dusk"), "dawn": theme("Dawn") } }),
        T0 + 7_000,
    );
    let dawn = b.id_of("theme", "dawn");
    b.change(json!({ "themes": { "dusk": theme("Dusk") } }), T0 + 8_000);
    b.engine.flush(T0 + 8_000, true).unwrap();
    // As a build before this one left them: gone, nothing kept, and
    // never looked at.
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.mirror_mut("theme", &dusk).gone = true;
        locked.state.deletions_checked = false;
        locked.save().unwrap();
    }
    assert!(b.state().mirror("theme", &dawn).unwrap().gone);

    b.engine.catch_up(T0 + 9_000).unwrap();
    assert!(b.settings().themes.contains_key("dusk"), "not removed");
    assert_eq!(kept_ids(&b), std::slice::from_ref(&dusk));
    assert!(b.state().mirror("theme", &dawn).unwrap().kept);
    assert!(b.state().deletions_checked);

    b.engine.catch_up(T0 + 10_000).unwrap();
    assert!(b.settings().themes.contains_key("dusk"));
}

#[test]
fn an_unavailable_style_is_kept_after_an_unsealed_delete_or_migration() {
    for migrate in [false, true] {
        let world = World::new();
        let (a, b) = two(&world);
        let css = ".a { color: red; }";
        a.settings.set_styles(css).unwrap();
        a.engine.note_local(T0 + 100).unwrap();
        a.engine.flush(T0 + 100, true).unwrap();
        b.engine.pull(T0 + 6_000).unwrap();
        let style = a.id_of("style", "user");
        std::fs::write(
            crate::styles::styles_path(&b.home),
            ".a { background: url(https://example.test/a); }",
        )
        .unwrap();
        assert!(b.settings.styles().problem.is_some());
        if migrate {
            let mut locked = b.engine.folder().lock().unwrap();
            locked.state.mirror_mut("style", &style).gone = true;
            locked.state.deletions_checked = false;
            locked.save().unwrap();
            drop(locked);
            b.engine.catch_up(T0 + 7_000).unwrap();
        } else {
            let record = world.named("style", &style).unwrap();
            world
                .server
                .state()
                .put_raw(deleted(&record, record.version + 1, 1, None));
            b.engine.pull(T0 + 7_000).unwrap();
        }
        assert!(b.state().mirror("style", &style).unwrap().kept);
        b.settings.set_styles(css).unwrap();
        let b = b.restarted(&world);
        b.engine.catch_up(T0 + 8_000).unwrap();
        assert_eq!(b.settings.styles().css, css);
        assert_eq!(kept_ids(&b), [style]);
    }
}

#[test]
fn writing_back_uses_the_local_agent_even_when_the_mirror_is_empty_or_unapproved() {
    for empty in [true, false] {
        let world = World::new();
        let (a, b) = two(&world);
        a.send(
            json!({ "agents": [agent("Scout", "Approved here.")] }),
            T0 + 100,
        );
        b.engine.pull(T0 + 6_000).unwrap();
        approve_all(&b, T0 + 6_100);
        let scout = a.id_of("agent", "Scout");
        if !empty {
            a.send(
                json!({ "agents": [agent("Scout", "Unapproved elsewhere.")] }),
                T0 + 7_000,
            );
            b.engine.pull(T0 + 13_000).unwrap();
            assert_eq!(b.engine.waiting().unwrap().len(), 1);
        }
        let record = world.named("agent", &scout).unwrap();
        world
            .server
            .state()
            .put_raw(deleted(&record, record.version + 1, 1, None));
        b.engine.pull(T0 + 20_000).unwrap();
        if empty {
            let mut locked = b.engine.folder().lock().unwrap();
            let mirror = locked.state.mirror_mut("agent", &scout);
            mirror.body = Default::default();
            mirror.kept = false;
            locked.state.deletions_checked = false;
            locked.save().unwrap();
            drop(locked);
            b.engine.catch_up(T0 + 21_000).unwrap();
        }
        b.engine.write_back("agent", &scout, T0 + 22_000).unwrap();
        b.engine.flush(T0 + 22_000, true).unwrap();
        assert!(!world.named("agent", &scout).unwrap().deleted);
        let body = world.held_named("agent", &scout).unwrap();
        assert_eq!(body.fields["description"].value, json!("Approved here."));
        b.engine.catch_up(T0 + 23_000).unwrap();
        assert!(kept_ids(&b).is_empty());
    }
}

#[test]
fn recreation_is_stamped_past_a_tombstone_outside_the_clock_margin() {
    let world = World::new();
    let (a, b) = two(&world);
    let dusk = dusk_on_both(&a, &b);
    let record = world.named("theme", &dusk).unwrap();
    let t = Stamp::new(T0 + 3_600_000, 7);
    let sealed = tombstone(&world, "theme", &dusk, record.version + 1, t);
    let gone = deleted(&record, record.version + 1, 1, Some(sealed));
    world.server.state().put_raw(gone.clone());
    b.engine.pull(T0 + 7_000).unwrap();
    assert!(b.settings().themes.is_empty());
    let b = b.restarted(&world);
    b.send(json!({ "themes": { "dusk": theme("Again") } }), T0 + 8_000);
    let body = world.held_named("theme", &dusk).unwrap();
    assert!(body.fields.values().all(|entry| entry.stamp > t));
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.mirror_mut("theme", &dusk).version = record.version;
        locked.save().unwrap();
    }
    world.server.state().put_raw(gone);
    b.engine.pull(T0 + 14_000).unwrap();
    assert_eq!(b.settings().themes["dusk"].label, "Again");
}
