use serde_json::json;

use super::*;
use crate::account_api::fake::machine::id;
use crate::account_crypto::envelope::{seal_record, seal_tombstone};
use crate::account_crypto::wire::Bytes;
use crate::account_phone::tests::{paired_phone, rotate, Desk, Phone};
use crate::account_sync::body::Entry;

/// An account with a desktop that writes records and a phone that reads
/// them.
struct Bench {
    desk: Desk,
    phone: Phone,
    client: Client,
    device: Id,
    reader: Reader,
}

impl Bench {
    fn new() -> Self {
        let (desk, phone, client, device) = paired_phone();
        let reader = Reader::new(client.clone());
        Bench {
            desk,
            phone,
            client,
            device,
            reader,
        }
    }

    /// A reader of the same folder, as after a restart.
    fn restarted(&self) -> Reader {
        Reader::new(self.client.clone())
    }

    /// A record holding `fields`, all written at `at`, sealed by the
    /// desktop under its newest key.
    fn sealed(&self, kind: &str, id_: &str, version: u64, at: u64, fields: Value) -> Record {
        let mut body = Body::default();
        for (field, value) in fields.as_object().unwrap() {
            body.set(field, Entry::new(value.clone(), Stamp::new(at, 0), id(2)));
        }
        self.sealed_bytes(kind, id_, version, &body.to_json())
    }

    fn sealed_bytes(&self, kind: &str, id_: &str, version: u64, json: &[u8]) -> Record {
        let record = self.desk.world.record();
        let place = RecordPlace {
            account: &id(1),
            kind,
            id: id_,
            version,
            schema: SCHEMA,
        };
        let body = seal_record(record.epoch_keys().unwrap(), &place, json).unwrap();
        Record {
            kind: kind.into(),
            id: id_.into(),
            version,
            schema: SCHEMA,
            updated: 1,
            updated_by: id(2),
            chord_version: String::new(),
            size: body.len() as u64,
            deleted: false,
            body: Some(Bytes(body)),
        }
    }

    fn deleted(&self, kind: &str, id_: &str, version: u64) -> Record {
        let record = self.desk.world.record();
        let place = RecordPlace {
            account: &id(1),
            kind,
            id: id_,
            version,
            schema: SCHEMA,
        };
        let body = seal_tombstone(record.epoch_keys().unwrap(), &place, b"{}").unwrap();
        Record {
            deleted: true,
            size: 0,
            body: Some(Bytes(body)),
            ..self.sealed_bytes(kind, id_, version, b"")
        }
    }

    fn put(&self, record: Record) {
        self.desk.server.state().put_raw(record);
    }

    fn put_project(&self, id: &str, version: u64, at: u64, remote: &str, sync: bool) {
        self.put(self.sealed(
            PROJECT,
            id,
            version,
            at,
            json!({"identity": {"remote": remote}, "sync": sync}),
        ));
    }

    fn put_session(&self, token: &str, version: u64, project: &str, last_turn: u64) {
        self.put(self.sealed(
            SESSION,
            token,
            version,
            last_turn,
            session(token, project, last_turn),
        ));
    }

    fn put_look(&self, version: u64, palette: &str) {
        self.put(self.sealed(LOOK, MAIN, version, version, json!({"palette": palette})));
    }

    /// How many listings and reads of the feed were asked for.
    fn asked(&self) -> (usize, usize) {
        let state = self.desk.server.state();
        let changes = state
            .calls
            .iter()
            .filter(|(_, path)| path.ends_with("changes"))
            .count();
        (state.listed.len(), changes)
    }

    fn file(&self) -> PathBuf {
        self.phone.store.folder().join("records.json")
    }
}

fn session(token: &str, project: &str, last_turn: u64) -> Value {
    json!({
        "token": token, "project": project, "home": id(2).to_string(),
        "title": format!("About {token}"), "last_turn": last_turn,
    })
}

fn tokens(synced: &Synced) -> Vec<&str> {
    synced
        .sessions
        .iter()
        .map(|one| one.token.as_str())
        .collect()
}

fn palette(reader: &Reader) -> Value {
    reader.read().unwrap().look.unwrap()["palette"].clone()
}

#[test]
fn the_first_refresh_lists_what_the_account_holds() {
    let bench = Bench::new();
    assert_eq!(bench.reader.read().unwrap(), Synced::default());
    bench.put(bench.sealed(
        PROJECT,
        "p1",
        1,
        1,
        json!({
            "identity": {"remote": "github.com/elva/chord", "subpath": "apps/web"},
            "name": " Web ", "sync": true, "never": ["*.env"],
        }),
    ));
    bench.put_project("p2", 1, 1, "github.com/elva/api", false);
    bench.put_session("older", 1, "p1", 10);
    bench.put_session("newer", 1, "p1", 20);
    bench.put_session("quiet", 1, "p2", 30);
    bench.put_session("lost", 1, "p9", 40);
    bench.put(bench.sealed(
        LOOK,
        MAIN,
        1,
        1,
        json!({"palette": "dusk", "cards": null, "later": 3}),
    ));
    bench.put(bench.sealed(
        THEME,
        "t1",
        1,
        1,
        json!({"name": "tide", "dark": {"bg": "#000"}}),
    ));
    bench.put(bench.sealed(THEME, "t2", 1, 1, json!({"name": "ember"})));
    bench.put(bench.sealed("agent", "a1", 1, 1, json!({"title": "Reviewer"})));

    let refreshed = bench.reader.refresh().unwrap();
    assert_eq!(
        refreshed,
        Refreshed {
            records: true,
            devices: true
        }
    );
    for reader in [&bench.reader, &bench.restarted()] {
        let synced = reader.read().unwrap();
        assert_eq!(
            synced.projects,
            [
                Project {
                    id: "p1".into(),
                    name: "Web".into(),
                    remote: "github.com/elva/chord".into(),
                    subpath: Some("apps/web".into()),
                    sync: true,
                },
                Project {
                    id: "p2".into(),
                    name: "api".into(),
                    remote: "github.com/elva/api".into(),
                    subpath: None,
                    sync: false,
                },
            ]
        );
        assert_eq!(tokens(&synced), ["newer", "older"]);
        let look = synced.look.as_ref().unwrap();
        assert_eq!(
            Value::from(look.clone()),
            json!({"palette": "dusk", "later": 3})
        );
        let names: Vec<_> = synced
            .themes
            .iter()
            .map(|theme| theme.name.as_str())
            .collect();
        assert_eq!(names, ["ember", "tide"]);
        assert_eq!(synced.themes[1].fields["dark"], json!({"bg": "#000"}));
        assert_eq!(synced.skipped, []);
    }
    let kinds: Vec<_> = bench.desk.server.state().listed.clone();
    assert_eq!(kinds, KINDS.map(|kind| Some(kind.to_string())));
}

#[test]
fn later_refreshes_read_only_what_changed() {
    let bench = Bench::new();
    bench.put_look(1, "dusk");
    bench.put_project("p", 1, 1, "github.com/elva/chord", true);
    bench.put_session("s", 1, "p", 1);
    bench.reader.refresh().unwrap();
    assert_eq!(bench.asked(), (4, 0));
    assert_eq!(bench.reader.refresh().unwrap(), Refreshed::default());

    bench.desk.server.state().page = 1;
    bench.put_look(2, "dawn");
    bench.put(bench.deleted(SESSION, "s", 2));
    bench.put_session("new", 1, "p", 5);
    // After a restart it goes on from the position in the file.
    let reader = bench.restarted();
    let refreshed = reader.refresh().unwrap();
    assert!(refreshed.records && !refreshed.devices);
    assert_eq!(bench.asked(), (4, 4));
    assert_eq!(palette(&reader), "dawn");
    assert_eq!(tokens(&reader.read().unwrap()), ["new"]);
    let deleted = Version {
        version: 2,
        deleted: true,
    };
    assert_eq!(reader.version(SESSION, "s").unwrap(), Some(deleted));
    let none = Version {
        version: 0,
        deleted: false,
    };
    assert_eq!(reader.version(SESSION, "never").unwrap(), Some(none));
    assert_eq!(reader.version("agent", "a").unwrap(), None);
}

#[test]
fn a_changed_device_is_told() {
    let bench = Bench::new();
    bench.reader.refresh().unwrap();
    bench.desk.server.state().push_raw(json!({
        "type": "device", "feed": 1, "device_id": id(2), "removed": false
    }));
    bench
        .desk
        .server
        .state()
        .push_raw(json!({"type": "of-later", "feed": 2}));
    let refreshed = bench.reader.refresh().unwrap();
    assert!(refreshed.devices && !refreshed.records);
}

#[test]
fn a_position_that_moved_alone_is_gone_on_from_after_a_restart() {
    let bench = Bench::new();
    bench.put_look(1, "dusk");
    bench.reader.refresh().unwrap();
    let position = || -> Value {
        let kept: Value = serde_json::from_slice(&fs::read(bench.file()).unwrap()).unwrap();
        kept["feed"].clone()
    };
    let listed = position();
    bench.desk.server.state().push_raw(json!({
        "type": "device", "feed": 1, "device_id": id(2), "removed": false
    }));
    let refreshed = bench.reader.refresh().unwrap();
    assert!(refreshed.devices && !refreshed.records);
    assert!(position().as_u64() > listed.as_u64());

    let reader = bench.restarted();
    assert_eq!(palette(&reader), "dusk");
    // The change is not read a second time, and nothing is listed again.
    assert_eq!(reader.refresh().unwrap(), Refreshed::default());
    assert_eq!(bench.asked().0, KINDS.len());

    // With nothing new the file is left as it is.
    fs::remove_file(bench.file()).unwrap();
    reader.refresh().unwrap();
    assert!(!bench.file().exists());
}

#[test]
fn an_expired_position_lists_again_and_drops_what_is_gone() {
    let bench = Bench::new();
    bench.put_look(3, "dusk");
    bench.put(bench.sealed(THEME, "t", 1, 1, json!({"name": "tide"})));
    bench.reader.refresh().unwrap();
    {
        let mut state = bench.desk.server.state();
        state.feed.clear();
        state.records.clear();
    }
    // An older version than the one held is not taken.
    bench.put_look(2, "noon");
    assert!(bench.reader.refresh().unwrap().records);
    assert_eq!(bench.asked().0, 8);
    assert_eq!(palette(&bench.reader), "dusk");
    assert_eq!(bench.reader.read().unwrap().themes, []);
    // It goes on from the new position, after a restart too.
    bench.put_look(4, "dawn");
    let reader = bench.restarted();
    reader.refresh().unwrap();
    assert_eq!(bench.asked().0, 8);
    assert_eq!(palette(&reader), "dawn");
}

#[test]
fn a_listing_without_an_end_drops_nothing() {
    let bench = Bench::new();
    bench.put(bench.sealed(THEME, "t", 1, 1, json!({"name": "tide"})));
    bench.put_look(1, "dusk");
    bench.reader.refresh().unwrap();
    {
        let mut state = bench.desk.server.state();
        state.feed.clear();
        state.records.clear();
        state.unending.insert(THEME.into());
    }
    bench.reader.refresh().unwrap();
    let synced = bench.reader.read().unwrap();
    assert_eq!(synced.themes.len(), 1);
    assert_eq!(synced.look, None);
}

#[test]
fn an_older_version_on_the_feed_is_not_taken() {
    let bench = Bench::new();
    bench.put_look(1, "dusk");
    bench.reader.refresh().unwrap();
    bench.put(bench.deleted(LOOK, MAIN, 2));
    bench.reader.refresh().unwrap();
    bench.put_look(1, "dusk");
    assert!(!bench.reader.refresh().unwrap().records);
    assert_eq!(bench.reader.read().unwrap().look, None);
}

#[test]
fn a_record_that_cannot_be_used_is_named_and_the_rest_are_read() {
    let bench = Bench::new();
    bench.put_look(1, "dusk");
    bench.put(Record {
        schema: 2,
        ..bench.sealed(THEME, "a-newer", 1, 1, json!({"name": "tide"}))
    });
    // Sealed for another place: the server swapped two records.
    bench.put(Record {
        id: "b-moved".into(),
        ..bench.sealed(THEME, "t", 1, 1, json!({"name": "tide"}))
    });
    bench.put(bench.sealed_bytes(THEME, "c-text", 1, b"[]"));
    bench.put(bench.sealed(THEME, "d-unnamed", 1, 1, json!({"dark": {}})));
    bench.put(bench.sealed(PROJECT, "e", 1, 1, json!({"sync": true})));
    bench.reader.refresh().unwrap();
    let synced = bench.reader.read().unwrap();
    assert_eq!(palette(&bench.reader), "dusk");
    assert!(synced.themes.is_empty() && synced.projects.is_empty());
    let skipped: Vec<_> = synced
        .skipped
        .iter()
        .map(|one| (one.id.as_str(), one.why))
        .collect();
    assert_eq!(
        skipped,
        [
            ("e", Why::Malformed),
            ("a-newer", Why::NewerSchema),
            ("b-moved", Why::Sealed),
            ("c-text", Why::Malformed),
            ("d-unnamed", Why::Malformed),
        ]
    );
}

#[test]
fn several_records_of_one_project_are_read_as_one() {
    let bench = Bench::new();
    let remote = "github.com/elva/chord";
    // The record made first has the later id and was switched on last.
    bench.put_project("z-first", 1, 10, remote, false);
    bench.put_project("a-second", 1, 20, remote, false);
    let mut body = Body::default();
    body.set(
        "identity",
        Entry::new(json!({"remote": remote}), Stamp::new(10, 0), id(2)),
    );
    body.set("sync", Entry::new(json!(true), Stamp::new(30, 0), id(2)));
    bench.put(bench.sealed_bytes(PROJECT, "z-first", 2, &body.to_json()));
    bench.put_session("one", 1, "z-first", 1);
    bench.put_session("two", 1, "a-second", 2);
    bench.reader.refresh().unwrap();
    let synced = bench.reader.read().unwrap();
    assert_eq!(synced.projects.len(), 1);
    assert_eq!(synced.projects[0].id, "z-first");
    assert!(synced.projects[0].sync);
    assert_eq!(tokens(&synced), ["two", "one"]);
    assert!(synced.sessions.iter().all(|one| one.project == "z-first"));
}

#[test]
fn a_new_account_key_is_taken_up_before_what_it_seals() {
    // The feed names the new key, or only a record tells of it.
    for named in [true, false] {
        let bench = Bench::new();
        bench.put_look(1, "dusk");
        bench.put(bench.sealed(THEME, "t", 1, 1, json!({"name": "tide"})));
        bench.reader.refresh().unwrap();
        rotate(&bench.desk, &[]);
        if !named {
            bench.desk.server.state().feed.pop();
        }
        bench.put_look(2, "dawn");
        assert!(bench.reader.refresh().unwrap().records);
        assert_eq!(palette(&bench.reader), "dawn");
        let synced = bench.reader.read().unwrap();
        assert_eq!(synced.themes.len(), 1, "the older epoch still opens");
        assert_eq!(synced.skipped, []);
    }
}

#[test]
fn a_first_refresh_after_a_new_key_opens_both_epochs() {
    let bench = Bench::new();
    crate::account_phone::keys::take_up(&bench.client).unwrap();
    bench.put(bench.sealed(THEME, "t", 1, 1, json!({"name": "tide"})));
    rotate(&bench.desk, &[]);
    bench.put_look(1, "dawn");
    bench.reader.refresh().unwrap();
    assert_eq!(palette(&bench.reader), "dawn");
    assert_eq!(bench.reader.read().unwrap().themes.len(), 1);
}

#[test]
fn an_epoch_the_account_does_not_give_is_not_moved_past() {
    let bench = Bench::new();
    bench.reader.refresh().unwrap();
    bench
        .desk
        .server
        .state()
        .push_raw(json!({"type": "keys", "feed": 1, "epoch": 7}));
    bench.put_look(1, "dusk");
    for _ in 0..2 {
        assert_eq!(bench.reader.refresh(), Err(Error::UnknownEpoch(7)));
        assert_eq!(bench.reader.read().unwrap().look, None);
    }
    bench.desk.server.state().feed.remove(0);
    let mut state = bench.desk.server.state();
    state.push_raw(json!({"type": "account", "feed": 2}));
    drop(state);
    bench.reader.refresh().unwrap();
    assert_eq!(palette(&bench.reader), "dusk");
}

#[test]
fn a_phone_left_out_of_a_new_key_deletes_its_records() {
    let bench = Bench::new();
    bench.put_look(1, "dusk");
    bench.reader.refresh().unwrap();
    assert!(bench.file().exists());
    rotate(&bench.desk, &[bench.device]);
    let removed = Error::Keys(keys::Error::Removed);
    assert_eq!(bench.reader.refresh(), Err(removed.clone()));
    assert!(!bench.file().exists());
    assert_eq!(bench.reader.read(), Err(removed));
}

#[test]
fn an_account_out_of_reach_leaves_what_is_held() {
    let bench = Bench::new();
    bench.put_look(1, "dusk");
    bench.reader.refresh().unwrap();
    bench.desk.server.state().offline = true;
    bench.put_look(2, "dawn");
    assert!(matches!(bench.reader.refresh(), Err(Error::Api(_))));
    assert_eq!(palette(&bench.reader), "dusk");
    assert_eq!(palette(&bench.restarted()), "dusk");
    bench.desk.server.state().offline = false;
    bench.reader.refresh().unwrap();
    assert_eq!(palette(&bench.reader), "dawn");
}

#[test]
fn the_file_holds_the_records_sealed_and_one_that_does_not_read_is_listed_again() {
    let bench = Bench::new();
    bench.put_look(1, "a-palette-to-look-for");
    bench.put(bench.deleted(THEME, "t", 4));
    bench.reader.refresh().unwrap();
    let text = fs::read_to_string(bench.file()).unwrap();
    assert!(!text.contains("a-palette-to-look-for") && !text.contains("palette"));
    let kept: Value = serde_json::from_str(&text).unwrap();
    let held = bench.desk.server.state().records.clone();
    assert_eq!(kept["records"], json!(held.values().collect::<Vec<_>>()));

    let with = |field: &str, value: Value| {
        let mut other = kept.clone();
        other[field] = value;
        other.to_string()
    };
    for text in [
        "not json".into(),
        with("format", json!(FORMAT + 1)),
        with("account", json!(id(9))),
    ] {
        fs::write(bench.file(), text).unwrap();
        let reader = bench.restarted();
        assert_eq!(reader.read().unwrap(), Synced::default());
        reader.refresh().unwrap();
        assert!(reader.read().unwrap().look.is_some());
    }
}

#[test]
fn forgetting_lists_again_and_signing_out_deletes_the_records_and_the_keys() {
    let bench = Bench::new();
    bench.put_look(1, "dusk");
    bench.reader.refresh().unwrap();
    bench.reader.forget().unwrap();
    assert!(!bench.file().exists());
    assert_eq!(bench.reader.read().unwrap(), Synced::default());
    bench.reader.refresh().unwrap();
    assert_eq!(palette(&bench.reader), "dusk");

    assert!(bench.reader.sign_out().unwrap().removed);
    assert!(!bench.file().exists());
    assert!(bench.desk.server.state().removed.contains(&bench.device));
    let gone = Error::Keys(keys::Error::NotPaired);
    assert_eq!(bench.reader.read(), Err(gone.clone()));
    assert_eq!(bench.reader.refresh(), Err(gone));
}
