use serde_json::json;

use super::*;
use crate::account_api::fake::machine::id;
use crate::account_crypto::envelope::{seal_record, seal_tombstone};
use crate::account_crypto::wire::Bytes;
use crate::account_phone::tests::{paired_phone, rotate, Desk, Phone};
use crate::account_sync::body::Entry;

/// An account with a desktop that writes records and a phone that reads
/// them.
pub(crate) struct Bench {
    pub(crate) desk: Desk,
    pub(crate) phone: Phone,
    pub(crate) client: Client,
    pub(crate) device: Id,
    pub(crate) reader: Reader,
}

impl Bench {
    pub(crate) fn new() -> Self {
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
    pub(crate) fn sealed(
        &self,
        kind: &str,
        id_: &str,
        version: u64,
        at: u64,
        fields: Value,
    ) -> Record {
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

    pub(crate) fn deleted(&self, kind: &str, id_: &str, version: u64) -> Record {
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

    pub(crate) fn put(&self, record: Record) {
        self.desk.server.state().put_raw(record);
    }

    /// The ids the desktop draws.
    fn ids(&self) -> Ids {
        let record = self.desk.world.record();
        let (keys, key) = (record.epoch_keys().unwrap(), record.key().unwrap());
        Ids::with_account_key(keys, key, record.id()).unwrap()
    }

    fn project_id(&self, remote: &str) -> String {
        self.ids()
            .project_id(&ProjectIdentity::new(remote, None).unwrap())
    }

    /// Puts a project's record under the id the desktop draws now, and
    /// answers it.
    pub(crate) fn put_project(&self, version: u64, at: u64, remote: &str, sync: bool) -> String {
        let id = self.project_id(remote);
        self.put(self.sealed(
            PROJECT,
            &id,
            version,
            at,
            json!({"identity": {"remote": remote}, "sync": sync}),
        ));
        id
    }

    pub(crate) fn put_session(&self, token: &str, version: u64, project: &str, last_turn: u64) {
        self.put(self.sealed(
            SESSION,
            &self.ids().id(SESSION, token),
            version,
            last_turn,
            session(token, project, last_turn),
        ));
    }

    fn put_theme(&self, name: &str) {
        self.put(self.sealed(
            THEME,
            &self.ids().id(THEME, name),
            1,
            1,
            json!({"name": name, "dark": {"bg": "#000"}}),
        ));
    }

    pub(crate) fn put_look(&self, version: u64, palette: &str) {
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
    let web = ProjectIdentity::new("github.com/elva/chord", Some("apps/web".into())).unwrap();
    let web = bench.ids().project_id(&web);
    bench.put(bench.sealed(
        PROJECT,
        &web,
        1,
        1,
        json!({
            "identity": {"remote": "github.com/elva/chord", "subpath": "apps/web"},
            "name": " Web ", "sync": true, "never": ["*.env"],
        }),
    ));
    let api = bench.put_project(1, 1, "github.com/elva/api", false);
    bench.put_session("older", 1, &web, 10);
    bench.put_session("newer", 1, &web, 20);
    bench.put_session("quiet", 1, &api, 30);
    bench.put_session("lost", 1, &bench.project_id("github.com/elva/lost"), 40);
    bench.put(bench.sealed(
        LOOK,
        MAIN,
        1,
        1,
        json!({"palette": "dusk", "cards": null, "later": 3}),
    ));
    bench.put_theme("tide");
    bench.put_theme("ember");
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
                    id: web.clone(),
                    ids: vec![web.clone()],
                    name: "Web".into(),
                    remote: "github.com/elva/chord".into(),
                    subpath: Some("apps/web".into()),
                    sync: true,
                },
                Project {
                    id: api.clone(),
                    ids: vec![api.clone()],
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
    let project = bench.put_project(1, 1, "github.com/elva/chord", true);
    bench.put_session("s", 1, &project, 1);
    let s_id = bench.ids().id(SESSION, "s");
    bench.reader.refresh().unwrap();
    assert_eq!(bench.asked(), (4, 0));
    assert_eq!(bench.reader.refresh().unwrap(), Refreshed::default());

    bench.desk.server.state().page = 1;
    bench.put_look(2, "dawn");
    bench.put(bench.deleted(SESSION, &s_id, 2));
    bench.put_session("new", 1, &project, 5);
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
    let none = Version {
        version: 0,
        deleted: false,
    };
    let asked = [(SESSION, s_id.as_str()), (SESSION, "never"), ("agent", "a")];
    assert_eq!(
        reader.versions(&asked).unwrap(),
        [Some(deleted), Some(none), None]
    );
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
    bench.put_theme("tide");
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
    bench.put_theme("tide");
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
    // Made under the first account key, and switched on last.
    let first = bench.put_project(1, 10, remote, false);
    rotate(&bench.desk, &[]);
    let second = bench.put_project(1, 20, remote, false);
    assert_ne!(first, second);
    let mut body = Body::default();
    body.set(
        "identity",
        Entry::new(json!({"remote": remote}), Stamp::new(10, 0), id(2)),
    );
    body.set("sync", Entry::new(json!(true), Stamp::new(30, 0), id(2)));
    bench.put(bench.sealed_bytes(PROJECT, &first, 2, &body.to_json()));
    bench.put_session("one", 1, &first, 1);
    bench.put_session("two", 1, &second, 2);
    bench.reader.refresh().unwrap();
    let synced = bench.reader.read().unwrap();
    assert_eq!(synced.projects.len(), 1);
    let project = &synced.projects[0];
    assert_eq!(project.id, first);
    let mut ids = vec![first.clone(), second.clone()];
    ids.sort();
    assert_eq!(project.ids, ids);
    assert!(project.sync);
    assert_eq!(tokens(&synced), ["two", "one"]);
    assert!(synced.sessions.iter().all(|one| one.project == first));

    // One of them deleted: what names it is of the project all the same.
    bench.put(bench.deleted(PROJECT, &second, 2));
    bench.put(bench.sealed_bytes(PROJECT, &first, 3, &body.to_json()));
    bench.reader.refresh().unwrap();
    let synced = bench.reader.read().unwrap();
    assert_eq!(synced.projects[0].ids, [first.clone(), second]);
    assert_eq!(tokens(&synced), ["two", "one"]);
}

#[test]
fn a_record_under_an_id_not_drawn_from_what_it_is_of_is_left_out() {
    let bench = Bench::new();
    let remote = "github.com/elva/chord";
    let project = bench.put_project(1, 1, remote, true);
    bench.put_session("real", 1, &project, 1);
    bench.put_theme("tide");
    let other = "0123456789abcdef0123456789abcdef";
    let identity = json!({"identity": {"remote": remote}});
    bench.put(bench.sealed(PROJECT, other, 1, 1, identity.clone()));
    bench.put(bench.sealed(SESSION, "real", 1, 1, session("real", &project, 9)));
    bench.put(bench.sealed(THEME, other, 1, 1, json!({"name": "tide"})));
    bench.reader.refresh().unwrap();
    let skipped = |synced: &Synced| -> Vec<(String, String, Why)> {
        let one = |one: &Skipped| (one.kind.clone(), one.id.clone(), one.why);
        synced.skipped.iter().map(one).collect()
    };
    let synced = bench.reader.read().unwrap();
    assert_eq!(synced.projects.len(), 1);
    assert_eq!(synced.projects[0].ids, [project.as_str()]);
    assert_eq!((synced.sessions.len(), synced.themes.len()), (1, 1));
    let left_out = |kind: &str, id: &str| (kind.to_string(), id.to_string(), Why::Malformed);
    assert_eq!(
        skipped(&synced),
        [
            left_out(PROJECT, other),
            left_out(SESSION, "real"),
            left_out(THEME, other),
        ]
    );

    // Once the account has had a new key an earlier one may have drawn the
    // project's id, when it is well formed.
    rotate(&bench.desk, &[]);
    bench.put(bench.sealed(PROJECT, "short", 1, 1, identity));
    bench.reader.refresh().unwrap();
    let synced = bench.reader.read().unwrap();
    assert_eq!(synced.projects[0].ids.len(), 2);
    assert_eq!(
        skipped(&synced),
        [
            left_out(PROJECT, "short"),
            left_out(SESSION, "real"),
            left_out(THEME, other),
        ]
    );
}

#[test]
fn an_identity_is_read_by_the_desktop_s_rule() {
    let bench = Bench::new();
    rotate(&bench.desk, &[]);
    for (n, identity) in [
        json!({"remote": ""}),
        json!({"remote": "https://github.com/elva/chord"}),
        json!({"remote": "github.com/Elva/Chord"}),
        json!({"remote": "someone:secret@example.com/repo"}),
        json!({"remote": "github.com/elva/chord", "subpath": "../up"}),
        json!({"remote": "github.com/elva/chord", "later": 1}),
        json!("github.com/elva/chord"),
    ]
    .into_iter()
    .enumerate()
    {
        let fields = json!({"identity": identity, "sync": true});
        bench.put(bench.sealed(PROJECT, &format!("{n:032x}"), 1, 1, fields));
    }
    bench.reader.refresh().unwrap();
    let synced = bench.reader.read().unwrap();
    assert_eq!(synced.projects, []);
    assert_eq!(synced.skipped.len(), 7);
    assert!(synced.skipped.iter().all(|one| one.why == Why::Malformed));
}

#[test]
fn a_new_account_key_is_taken_up_before_what_it_seals() {
    // The feed names the new key, or only a record tells of it.
    for named in [true, false] {
        let bench = Bench::new();
        bench.put_look(1, "dusk");
        bench.put_theme("tide");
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
    bench.put_theme("tide");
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

#[test]
fn cached_read_distinguishes_missing_unreadable_and_valid_empty_records() {
    let bench = Bench::new();
    assert_eq!(bench.reader.read_cached().unwrap(), None);
    assert_eq!(bench.reader.read().unwrap(), Synced::default());
    fs::write(&bench.reader.path, b"not json").unwrap();
    assert_eq!(bench.restarted().read_cached().unwrap(), None);
    assert_eq!(bench.restarted().read().unwrap(), Synced::default());
    fs::remove_file(&bench.reader.path).unwrap();
    bench.reader.refresh().unwrap();
    assert_eq!(
        bench.restarted().read_cached().unwrap(),
        Some(Synced::default())
    );
}
