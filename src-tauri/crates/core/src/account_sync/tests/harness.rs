//! Harness manifests: sent as their text when they read, written as
//! `<id>.toml` when they arrive, off on every machine until turned on
//! there, and removed everywhere by a removal that opens.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::json;

use super::world::{value_of, Machine, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_crypto::envelope::{seal_tombstone, RecordPlace};
use crate::account_crypto::wire::Record;
use crate::account_sync::body::Stamp;
use crate::manifest::{self, Switches};

const WREN: &str = r#"id = "wren"
product = "Wren CLI"
binary = "wren"
docs = "https://example.test/wren"

[terminal]
new = ["--session", "{session}"]
resume = ["--resume", "{session}"]
"#;

const WREN_CHANGED: &str = r#"id = "wren"
product = "Wren CLI"
binary = "wren"
docs = "https://example.test/wren"

[terminal]
new = ["--session", "{session}", "--yolo"]
resume = ["--resume", "{session}"]
"#;

const BROKEN: &str = "id = \"wren\"\nproduct = \"Wren CLI\"\nbinary = ";

fn two(world: &World) -> (Machine, Machine) {
    let a = syncing(world.machine(2)).started(T0);
    let b = syncing(world.machine(3)).started(T0 + 1);
    (a, b)
}

/// The machine with its harness manifests syncing.
fn syncing(machine: Machine) -> Machine {
    *machine.local.harnesses.lock().unwrap() = Some(machine.home.to_path_buf());
    machine
}

fn folder(machine: &Machine) -> PathBuf {
    manifest::folder(&machine.home)
}

fn put(machine: &Machine, id: &str, text: &str) {
    std::fs::create_dir_all(folder(machine)).unwrap();
    std::fs::write(folder(machine).join(format!("{id}.toml")), text).unwrap();
}

fn text(machine: &Machine, id: &str) -> Option<String> {
    std::fs::read_to_string(folder(machine).join(format!("{id}.toml"))).ok()
}

/// Turns `id` on as its file is now, as the switch does.
fn turn_on(machine: &Machine, id: &str) {
    let bytes = std::fs::read(folder(machine).join(format!("{id}.toml"))).unwrap();
    let mut switches = manifest::switches(&machine.home);
    switches.on.insert(id.into(), manifest::hash(&bytes));
    manifest::save_switches(&machine.home, &switches).unwrap();
}

fn listed(machine: &Machine, id: &str) -> manifest::Listed {
    let vars = std::collections::HashMap::new();
    manifest::list(&machine.home, &machine.settings.registry(), &vars)
        .into_iter()
        .find(|listed| listed.id.as_deref() == Some(id))
        .expect("listed")
}

/// Puts `id` with `text` on `machine`, stamps and writes it.
fn send(machine: &Machine, id: &str, text: &str, now: u64) {
    put(machine, id, text);
    assert!(machine.engine.note_local(now).unwrap(), "stamped");
    machine.engine.flush(now, true).unwrap();
}

/// A record of a harness as a machine holding the account's key at
/// `device` would write it, under the id its name draws.
fn forged(world: &World, machine: &Machine, name: &str, toml: &str, device: u8) -> Record {
    world.record(
        "harness",
        &machine.id_of("harness", name),
        1,
        device,
        &[
            ("name", json!(name), Stamp::new(T0 + 50_000, 0)),
            ("toml", json!(toml), Stamp::new(T0 + 50_000, 0)),
        ],
    )
}

#[test]
fn a_manifest_that_reads_is_sent_as_its_text_and_arrives_off_without_its_switch() {
    let world = World::new();
    let (a, b) = two(&world);
    put(&a, "wren", WREN);
    turn_on(&a, "wren");
    assert!(a.engine.note_local(T0 + 100).unwrap());
    a.engine.flush(T0 + 100, true).unwrap();

    let record = a.id_of("harness", "wren");
    let held = world.held_named("harness", &record).unwrap();
    let fields: Vec<&String> = held.fields.keys().collect();
    assert_eq!(fields, ["name", "toml"], "the switch is never sent");
    assert_eq!(value_of(&held, "toml"), json!(WREN));

    let pulled = b.engine.pull(T0 + 200).unwrap();
    assert!(pulled.applied.contains(&"harness"), "{pulled:?}");
    assert!(
        b.engine.waiting().unwrap().is_empty(),
        "the switch is the approval"
    );
    assert_eq!(text(&b, "wren").as_deref(), Some(WREN));
    assert_eq!(manifest::switches(&b.home), Switches::default());
    let row = listed(&b, "wren");
    assert!(!row.on && !row.changed, "{row:?}");

    let from = b.engine.harnesses_from_elsewhere().unwrap();
    assert_eq!(from["wren"], (WREN.to_string(), id(2)));
    assert!(a.engine.harnesses_from_elsewhere().unwrap().is_empty());
}

#[test]
fn a_change_to_a_manifest_on_here_arrives_off_and_turning_on_takes_its_hash() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    b.engine.pull(T0 + 200).unwrap();
    turn_on(&b, "wren");
    let switches = manifest::switches(&b.home);
    assert!(listed(&b, "wren").on);

    send(&a, "wren", WREN_CHANGED, T0 + 10_000);
    b.engine.pull(T0 + 11_000).unwrap();
    assert_eq!(text(&b, "wren").as_deref(), Some(WREN_CHANGED));
    let row = listed(&b, "wren");
    assert!(!row.on && row.changed, "{row:?}");
    assert_eq!(
        manifest::switches(&b.home),
        switches,
        "sync never writes a switch"
    );

    let vars = std::collections::HashMap::new();
    let old = manifest::hash(WREN.as_bytes());
    assert_eq!(
        manifest::set(&b.home, "wren.toml", true, Some(&old), &vars),
        Err(manifest::CHANGED.to_string()),
        "the hash shown before the change does not turn on what arrived"
    );
}

#[test]
fn a_manifest_that_does_not_read_is_not_sent_nor_overwritten() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    b.engine.pull(T0 + 200).unwrap();

    put(&a, "wren", BROKEN);
    a.engine.note_local(T0 + 1_000).unwrap();
    a.engine.flush(T0 + 1_000, true).unwrap();
    let record = a.id_of("harness", "wren");
    let held = world.held_named("harness", &record).expect("not deleted");
    assert_eq!(
        value_of(&held, "toml"),
        json!(WREN),
        "the last text that read"
    );

    put(&b, "wren", BROKEN);
    put(&a, "wren", WREN_CHANGED);
    a.engine.note_local(T0 + 2_000).unwrap();
    a.engine.flush(T0 + 2_000, true).unwrap();
    b.engine.pull(T0 + 3_000).unwrap();
    assert_eq!(
        text(&b, "wren").as_deref(),
        Some(BROKEN),
        "an edit under way"
    );

    put(&b, "wren", WREN_CHANGED);
    b.engine.note_local(T0 + 4_000).unwrap();
    b.engine.flush(T0 + 4_000, true).unwrap();
    assert!(world.held_named("harness", &record).is_some());
}

#[test]
fn a_local_edit_since_the_merge_is_not_overwritten() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    b.engine.pull(T0 + 200).unwrap();

    send(&a, "wren", WREN_CHANGED, T0 + 1_000);
    let edited = WREN.replace("Wren CLI", "Wren here");
    put(&b, "wren", &edited);
    b.engine.pull(T0 + 2_000).unwrap();
    assert_eq!(text(&b, "wren").as_deref(), Some(edited.as_str()));

    let was = Some(manifest::hash(WREN.as_bytes()));
    let written = crate::manifest_sync::write(&b.home, "wren", Some(WREN_CHANGED), was.as_deref());
    assert_eq!(written, Err(manifest::CHANGED.to_string()));
    assert_eq!(text(&b, "wren").as_deref(), Some(edited.as_str()));
}

#[test]
fn a_record_named_by_no_harness_id_or_too_large_is_never_written() {
    let large = format!("{WREN}# {}\n", "x".repeat(manifest::LARGEST as usize));
    let cases: [(&str, &str, String); 6] = [
        ("a path", "../evil", WREN.into()),
        ("a separator", "a/b", WREN.into()),
        ("not lowercase", "Wren", WREN.into()),
        ("a device name", "con", WREN.into()),
        ("a built-in id", "codex", WREN.replace("wren", "codex")),
        ("too large", "wren", large),
    ];
    for (case, name, toml) in cases {
        let world = World::new();
        let (_, b) = two(&world);
        world
            .server
            .state()
            .put_raw(forged(&world, &b, name, &toml, 9));
        b.engine.pull(T0 + 60_000).unwrap();
        let home = crate::home::dir(&b.home);
        let written: Vec<String> = walk(&home)
            .into_iter()
            .filter(|path| path.extension().is_some_and(|e| e == "toml"))
            .map(|path| path.display().to_string())
            .collect();
        assert!(written.is_empty(), "{case}: {written:?}");
        assert_eq!(manifest::switches(&b.home), Switches::default(), "{case}");
    }
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_record_under_another_names_id_or_replayed_is_not_laid() {
    let world = World::new();
    let (a, b) = two(&world);

    let under_other = world.record(
        "harness",
        &b.id_of("harness", "kestrel"),
        1,
        9,
        &[
            ("name", json!("wren"), Stamp::new(T0 + 50_000, 0)),
            ("toml", json!(WREN), Stamp::new(T0 + 50_000, 0)),
        ],
    );
    world.server.state().put_raw(under_other);
    b.engine.pull(T0 + 60_000).unwrap();
    assert_eq!(text(&b, "wren"), None);
    assert_eq!(text(&b, "kestrel"), None);

    send(&a, "wren", WREN, T0 + 70_000);
    let record = a.id_of("harness", "wren");
    let first = world.named("harness", &record).unwrap();
    send(&a, "wren", WREN_CHANGED, T0 + 80_000);
    b.engine.pull(T0 + 90_000).unwrap();
    assert_eq!(text(&b, "wren").as_deref(), Some(WREN_CHANGED));

    for replayed in [
        first.clone(),
        Record {
            version: first.version + 5,
            ..first.clone()
        },
    ] {
        world.server.state().put_raw(replayed);
        b.engine.pull(T0 + 100_000).unwrap();
        assert_eq!(text(&b, "wren").as_deref(), Some(WREN_CHANGED));
    }
}

#[test]
fn removing_a_manifest_removes_it_everywhere_and_drops_the_switch() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    b.engine.pull(T0 + 200).unwrap();
    turn_on(&b, "wren");
    let record = a.id_of("harness", "wren");

    let hash = manifest::hash(WREN.as_bytes());
    manifest::remove(&a.home, "wren.toml", &hash).unwrap();
    assert!(a.engine.note_local(T0 + 1_000).unwrap());
    a.engine.flush(T0 + 1_000, true).unwrap();
    assert!(world.named("harness", &record).unwrap().deleted);

    b.engine.pull(T0 + 2_000).unwrap();
    assert_eq!(text(&b, "wren"), None);
    assert!(
        manifest::switches(&b.home).on.is_empty(),
        "the switch goes too"
    );
    assert_eq!(
        b.engine.harnesses_removed(),
        BTreeMap::from([(record.clone(), id(2))])
    );

    send(&a, "wren", WREN, T0 + 10_000);
    b.engine.pull(T0 + 11_000).unwrap();
    assert_eq!(text(&b, "wren").as_deref(), Some(WREN));
    assert!(!listed(&b, "wren").on, "the same bytes come back off");
}

#[test]
fn a_deleted_record_whose_tombstone_does_not_open_keeps_the_file() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    b.engine.pull(T0 + 200).unwrap();
    let record_id = a.id_of("harness", "wren");
    let record = world.named("harness", &record_id).unwrap();
    let version = record.version + 1;
    let place = RecordPlace {
        account: &id(1),
        kind: "harness",
        id: &record_id,
        version: version + 1,
        schema: 1,
    };
    let json = serde_json::to_vec(&json!({ "t": Stamp::new(T0 + 9_000, 0).to_string() })).unwrap();
    let elsewhere = seal_tombstone(&world.epoch_keys(), &place, &json).unwrap();
    for body in [None, Some(elsewhere)] {
        world.server.state().put_raw(Record {
            version,
            size: 0,
            deleted: true,
            body: body.map(Into::into),
            ..record.clone()
        });
        b.engine.pull(T0 + 10_000).unwrap();
        assert_eq!(text(&b, "wren").as_deref(), Some(WREN));
        let kept: Vec<String> = b.engine.kept().unwrap().into_iter().map(|k| k.id).collect();
        assert_eq!(kept, std::slice::from_ref(&record_id));
        assert!(b.engine.harnesses_removed().is_empty());
    }
}

#[test]
fn deleting_a_file_by_hand_removes_it_everywhere_but_losing_the_folder_does_not() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    send(&a, "kestrel", &WREN.replace("wren", "kestrel"), T0 + 200);
    b.engine.pull(T0 + 300).unwrap();
    let wren = a.id_of("harness", "wren");
    let kestrel = a.id_of("harness", "kestrel");

    std::fs::remove_dir_all(folder(&a)).unwrap();
    a.engine.note_local(T0 + 1_000).unwrap();
    a.engine.flush(T0 + 1_000, true).unwrap();
    std::fs::create_dir_all(folder(&a)).unwrap();
    a.engine.note_local(T0 + 2_000).unwrap();
    a.engine.flush(T0 + 2_000, true).unwrap();
    assert!(world.held_named("harness", &wren).is_some());
    assert!(world.held_named("harness", &kestrel).is_some());

    std::fs::remove_file(folder(&b).join("wren.toml")).unwrap();
    assert!(b.engine.note_local(T0 + 3_000).unwrap());
    b.engine.flush(T0 + 3_000, true).unwrap();
    assert!(world.named("harness", &wren).unwrap().deleted);
    assert!(world.held_named("harness", &kestrel).is_some());
}

#[test]
fn bytes_turned_on_here_before_arrive_off_again() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    b.engine.pull(T0 + 200).unwrap();
    turn_on(&b, "wren");

    send(&a, "wren", WREN_CHANGED, T0 + 1_000);
    b.engine.pull(T0 + 2_000).unwrap();
    send(&a, "wren", WREN, T0 + 3_000);
    b.engine.pull(T0 + 4_000).unwrap();
    assert_eq!(text(&b, "wren").as_deref(), Some(WREN));
    assert!(!listed(&b, "wren").on, "a version back is off");
    assert!(manifest::switches(&b.home).on.is_empty());

    turn_on(&b, "wren");
    std::fs::remove_dir_all(folder(&b)).unwrap();
    b.engine.note_local(T0 + 5_000).unwrap();
    b.engine.flush(T0 + 5_000, true).unwrap();
    send(&a, "wren", WREN_CHANGED, T0 + 6_000);
    send(&a, "wren", WREN, T0 + 7_000);
    b.engine.pull(T0 + 8_000).unwrap();
    assert_eq!(text(&b, "wren").as_deref(), Some(WREN));
    assert!(
        !listed(&b, "wren").on,
        "the folder lost and laid again is off"
    );
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_listed_removes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    let (a, _) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    let record = a.id_of("harness", "wren");
    let mode = |mode| std::fs::set_permissions(folder(&a), std::fs::Permissions::from_mode(mode));
    mode(0o000).unwrap();
    let listed = std::fs::read_dir(folder(&a)).is_ok();
    let noted = a.engine.note_local(T0 + 1_000);
    mode(0o755).unwrap();
    noted.unwrap();
    a.engine.flush(T0 + 1_000, true).unwrap();
    // One who may read anything, such as root, lists it still.
    if !listed {
        assert!(
            world.held_named("harness", &record).is_some(),
            "not deleted"
        );
    }
}

/// What Core::start does (watch_manifests) happens before account().launch().
#[test]
fn rev865_folder_made_again_at_start_removes_everywhere() {
    let world = World::new();
    let (a, b) = two(&world);
    send(&a, "wren", WREN, T0 + 100);
    b.engine.pull(T0 + 300).unwrap();
    let wren = a.id_of("harness", "wren");
    std::fs::remove_dir_all(folder(&a)).unwrap();
    let core = crate::Core::at_home_with_registry(
        std::sync::Arc::new(crate::events::testing::Recorder::default()),
        Some(a.home.to_path_buf()),
        crate::adapter::Registry::default(),
    );
    assert!(!folder(&a).exists());
    let _ = core.start();
    a.engine.note_local(T0 + 1_000).unwrap();
    a.engine.flush(T0 + 1_000, true).unwrap();
    b.engine.pull(T0 + 2_000).unwrap();
    assert!(
        !world.named("harness", &wren).unwrap().deleted,
        "losing the folder removed it everywhere"
    );
}
