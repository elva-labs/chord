use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{api_as, Fake, BASE};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::envelope::{seal_record, RecordPlace};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::{AccountKeys, Record};
use crate::account_signin::http::{Failure, Request, Response};
use crate::account_store::keychain::MemoryKeychain;
use crate::account_sync::body::{Body, Entry, Stamp};
use crate::account_sync::run::{FIRST_BACKOFF_MS, FOCUS_EVERY_MS};
use crate::account_sync::state::Setup;
use crate::events::testing::Recorder;
use crate::plugins::{Declared, PluginInfo, State as PluginState};
use crate::scratch::Scratch;

pub(super) const T0: u64 = 1_764_316_800_000;

/// A clock the test moves.
pub(super) struct Clock(AtomicU64);

impl Clock {
    pub(super) fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Time for Clock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Waits for `holds`, failing the test after half a minute.
pub(super) fn until(what: &str, mut holds: impl FnMut() -> bool) {
    for _ in 0..3_000 {
        if holds() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("never {what}");
}

/// The fake account, reached over a line the test can take down.
struct Line {
    fake: Fake,
    down: Arc<AtomicBool>,
    /// A keychain whose changes start failing when a delete is sent,
    /// which then gets no answer.
    trap: Arc<Mutex<Option<MemoryKeychain>>>,
}

impl Http for Line {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        if self.down.load(Ordering::SeqCst) {
            return Err(Failure("the network is down".into()));
        }
        if request.method == crate::account_signin::http::Method::Delete {
            if let Some(keychain) = self.trap.lock().unwrap().take() {
                keychain.stop_after(Some(0));
                return Err(Failure("no answer".into()));
            }
        }
        self.fake.send(request)
    }
}

/// The overview with its number left out, to compare.
fn unnumbered(overview: Overview) -> Overview {
    Overview { seq: 0, ..overview }
}

/// What the overview says signed out once the keychain was read.
fn signed_out() -> Overview {
    Overview {
        machine_name: host_name().to_string(),
        ..Overview::signed_out(false)
    }
}

/// A machine signed in as device 2 over a fake account, with the service
/// connected to it.
pub(super) struct World {
    home: Scratch,
    keychain: MemoryKeychain,
    store: AccountStore,
    pub(super) server: Server,
    pub(super) fake: Fake,
    keys: EpochKeys,
    aspk: crate::account_crypto::wire::SigningPublicKey,
    settings: Arc<settings::Store>,
    sink: Arc<Recorder>,
    pub(super) clock: Arc<Clock>,
    pub(super) here: AccountHere,
    down: Arc<AtomicBool>,
    trap: Arc<Mutex<Option<MemoryKeychain>>>,
}

impl World {
    /// With the account's keys held when `keys` says so.
    pub(super) fn new(keys: bool) -> Self {
        let home = Scratch::new("account-here");
        let keychain = MemoryKeychain::default();
        let store = AccountStore::remembering_a_refusal(keychain.clone(), &crate::home::dir(&home));
        store.enter(&id(1)).unwrap();
        let key = AccountKey::generate();
        let aspk = key.derive(&id(1)).aspk();
        let epoch_keys = EpochKeys::first();
        let held = epoch_keys.clone();
        store
            .update(&id(1), |record| {
                if keys {
                    record.set_key(key);
                    record.set_chain(
                        ChainEnd {
                            epoch: 1,
                            aspk: aspk.clone(),
                        },
                        held,
                    )?;
                    record.set_device(id(2), DeviceKeys::generate());
                }
                record.set_tokens(tokens(2));
                record.set_profile(Profile {
                    login: Some("ada".into()),
                    picture: Some("https://example.com/ada.png".into()),
                    name: Some("Ada Lovelace".into()),
                });
                Ok(())
            })
            .unwrap();
        let fake = Fake::default();
        let server = Server::default();
        server.serve(&fake);
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::new(&home, sink.clone()));
        let clock = Arc::new(Clock(AtomicU64::new(T0)));
        let here =
            AccountHere::with_time(&home, settings.clone(), None, sink.clone(), clock.clone());
        let down = Arc::new(AtomicBool::new(false));
        let trap = Arc::new(Mutex::new(None));
        let line = Line {
            fake: fake.clone(),
            down: down.clone(),
            trap: trap.clone(),
        };
        here.connect(store.clone(), Arc::new(line), BASE).unwrap();
        World {
            home,
            keychain,
            store,
            server,
            fake,
            keys: epoch_keys,
            aspk,
            settings,
            sink,
            clock,
            here,
            down,
            trap,
        }
    }

    pub(super) fn offline(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }

    /// Has the account answer the keys this machine holds.
    pub(super) fn serve_keys(&self) {
        let record = self.store.load().unwrap().unwrap();
        let secrets = record.key().unwrap().derive(&id(1));
        self.server.state().keys = Some(AccountKeys {
            aspk: secrets.aspk(),
            keyring: keyring::seal(&secrets.kek, &id(1), record.epoch_keys().unwrap()),
            rotations: Vec::new(),
        });
    }

    /// Has the account answer the keys of `key`, which this machine
    /// does not hold.
    fn serve_keys_of(&self, key: &AccountKey) {
        let secrets = key.derive(&id(1));
        self.server.state().keys = Some(AccountKeys {
            aspk: secrets.aspk(),
            keyring: keyring::seal(&secrets.kek, &id(1), &EpochKeys::first()),
            rotations: Vec::new(),
        });
    }

    /// Lists this machine, device `n`, on the account with a certificate of
    /// the key it holds.
    pub(super) fn register(&self, n: u8) {
        let record = self.store.load().unwrap().unwrap();
        let secrets = record.key().unwrap().derive(&id(1));
        let device_keys = record.device_keys().unwrap();
        let certificate = crate::account_crypto::device::certify(
            &secrets.ask,
            &id(1),
            &id(n),
            &device_keys.dsk_public(),
            &device_keys.dxk_public(),
            100,
        );
        let label = crate::account_crypto::envelope::seal_label(
            record.epoch_keys().unwrap(),
            &id(1),
            &id(n),
            "Studio",
        );
        self.server.state().devices.insert(
            id(n),
            crate::account_crypto::wire::Device {
                id: id(n),
                certificate,
                platform: Platform::Macos,
                chord_version: "1.0.0".into(),
                label: crate::account_crypto::wire::Bytes::from(label),
                registered: 10,
                last_seen: 10,
                current: false,
                added_by: None,
                collects_messages: false,
                collects_parts: false,
            },
        );
    }

    /// Another machine, device `n`, signed in to the same account and
    /// holding none of its keys.
    fn beside(other: &World, n: u8) -> World {
        let home = Scratch::new("account-here");
        let keychain = MemoryKeychain::default();
        let store = AccountStore::new(keychain.clone(), &crate::home::dir(&home));
        store.enter(&id(1)).unwrap();
        store
            .update(&id(1), |record| {
                record.set_tokens(tokens(n));
                Ok(())
            })
            .unwrap();
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::new(&home, sink.clone()));
        let clock = Arc::new(Clock(AtomicU64::new(T0)));
        let here =
            AccountHere::with_time(&home, settings.clone(), None, sink.clone(), clock.clone());
        let down = Arc::new(AtomicBool::new(false));
        let trap = Arc::new(Mutex::new(None));
        let line = Line {
            fake: other.fake.clone(),
            down: down.clone(),
            trap: trap.clone(),
        };
        here.connect(store.clone(), Arc::new(line), BASE).unwrap();
        World {
            home,
            keychain,
            store,
            server: other.server.clone(),
            fake: other.fake.clone(),
            keys: other.keys.clone(),
            aspk: other.aspk.clone(),
            settings,
            sink,
            clock,
            here,
            down,
            trap,
        }
    }

    pub(super) fn running(&self) {
        self.here.inner().resume().unwrap();
        until("running", || self.here.overview().sync == SyncView::Running);
    }

    /// Claims the ask for the keys at `epoch` as the watch does, once no
    /// ask is under way, so that no ask of the watch's ends after the
    /// test's own and lays its answer over it. The test then asks with
    /// `fetch_keys` itself.
    fn ask_for_keys(&self, epoch: u32) {
        until("no ask for the keys under way", || {
            let mut slot = self.here.inner().slot();
            let free = slot.asked.is_none();
            if free {
                slot.asked = Some(epoch);
            }
            free
        });
    }

    fn engine(&self) -> Engine {
        Engine::new(
            &self.home,
            id(1),
            self.store.clone(),
            Arc::new(api_as(&self.fake, 2)),
            self.settings.clone(),
        )
    }

    fn state(&self) -> crate::account_sync::state::State {
        Clone::clone(&*Folder::new(&self.home, &id(1)).peek().unwrap())
    }

    /// A `look` record as device 3 wrote it, on the account.
    fn look_elsewhere(&self, palette: &str) {
        self.record_elsewhere("look", "main", &json!({ "palette": palette }));
    }

    /// The account's agent `title`, written on another machine, holding
    /// `description`.
    fn agent_elsewhere(&self, title: &str, description: &str) {
        let ids = crate::account_sync::items::Ids::new(&self.keys, &id(1)).unwrap();
        let record = ids.id(&crate::account_sync::kinds::AGENT, title);
        let item = json!({ "title": title, "description": description, "readsOnly": false });
        self.record_elsewhere("agent", &record, &item);
    }

    /// The account's record `kind` and `record`, written on another
    /// machine, holding the fields of `item`.
    fn record_elsewhere(&self, kind: &str, record: &str, item: &Value) {
        let mut body = Body::default();
        for (field, value) in item.as_object().unwrap() {
            body.fields.insert(
                field.clone(),
                Entry::new(value.clone(), Stamp::new(T0 - 1_000, 0), id(3)),
            );
        }
        let place = RecordPlace {
            account: &id(1),
            kind,
            id: record,
            version: 1,
            schema: 1,
        };
        let sealed = seal_record(&self.keys, &place, &body.to_json()).unwrap();
        self.server.state().put_raw(Record {
            kind: kind.into(),
            id: record.into(),
            version: 1,
            schema: 1,
            updated: 0,
            updated_by: id(3),
            chord_version: String::new(),
            size: sealed.len() as u64,
            deleted: false,
            body: Some(sealed.into()),
        });
    }

    fn emitted(&self) -> Vec<Value> {
        emitted_by(&self.sink)
    }
}

/// The overviews `sink` was told, in order.
fn emitted_by(sink: &Recorder) -> Vec<Value> {
    sink.events
        .lock()
        .unwrap()
        .iter()
        .filter(|(event, _)| event == ACCOUNT_CHANGED)
        .map(|(_, payload)| payload.clone())
        .collect()
}

fn plugin(name: &str, enabled: bool) -> PluginInfo {
    PluginInfo {
        declared: Declared::listed(name, ""),
        enabled,
        tells_allowed: false,
        state: PluginState::Off,
        detail: None,
        hello: None,
    }
}

fn source(id: &str, kind: &str, known: bool, plugins: Vec<PluginInfo>) -> SourceInfo {
    SourceInfo {
        id: id.into(),
        kind: kind.into(),
        location: format!("https://example.com/{id}.git"),
        reference: Some("main".into()),
        commit: Some("abc".into()),
        newer: None,
        error: None,
        known,
        plugins,
    }
}

#[test]
fn the_local_reads_and_lays_the_settings_and_the_style_sheet() {
    let home = Scratch::new("account-here-local");
    let settings = Arc::new(settings::Store::new(&home, Arc::new(Recorder::default())));
    let local = HereLocal::new(settings.clone(), None);
    assert!(!local.read().stored);
    local
        .update(&mut |_, _| Ok(json!({"palette": "rose"})))
        .unwrap();
    assert_eq!(settings.load().settings.palette, "rose");
    assert!(local.read().stored);
    local.set_style("body { color: red; }").unwrap();
    assert_eq!(local.style().unwrap(), "body { color: red; }");
    assert_eq!(settings.styles().css, "body { color: red; }");
    assert_eq!(local.plugins(), None, "no plugins to sync without a store");
    assert!(local.set_plugin("source/name", true).is_err());
}

#[test]
fn the_plugins_of_cloned_sources_sync_with_where_they_came_from() {
    let sources = vec![
        source(
            "mine-1",
            "git",
            false,
            vec![plugin("one", true), plugin("two", false)],
        ),
        source("known-tools", "git", true, vec![plugin("three", true)]),
        source("folder-2", "dir", false, vec![plugin("four", true)]),
    ];
    assert_eq!(
        installed(&sources),
        vec![
            Plugin {
                id: "mine-1/one".into(),
                on: true,
                location: Some("https://example.com/mine-1.git".into()),
                reference: Some("main".into()),
            },
            Plugin {
                id: "mine-1/two".into(),
                on: false,
                location: Some("https://example.com/mine-1.git".into()),
                reference: Some("main".into()),
            },
            Plugin {
                id: "known-tools/three".into(),
                on: true,
                location: None,
                reference: None,
            },
        ]
    );
}

#[test]
fn signed_out_is_all_the_overview_says_with_no_account() {
    let home = Scratch::new("account-here-out");
    let settings = Arc::new(settings::Store::new(&home, Arc::new(Recorder::default())));
    let here = AccountHere::new(&home, settings, None, Arc::new(Recorder::default()));
    here.connect(
        AccountStore::new(MemoryKeychain::default(), &crate::home::dir(&home)),
        Arc::new(Fake::default()),
        BASE,
    )
    .unwrap();
    here.inner().resume().unwrap();
    assert_eq!(here.standing(), Standing::SignedOut);
    let overview = here.overview();
    assert_eq!(unnumbered(overview.clone()), signed_out());
    assert_eq!(
        serde_json::to_value(&overview).unwrap(),
        json!({
            "seq": overview.seq, "loaded": true, "noKeychain": false, "unreadable": false,
            "signedIn": false, "signingIn": false, "login": null, "name": null,
            "picture": null, "machineName": host_name(), "keys": "unknown",
            "keysError": null, "signInRanOut": false, "sync": {"state": "off"},
            "lastSynced": null, "newerKinds": [], "styleTooLarge": false,
            "newKeysWanted": null, "keyUnshown": false, "joining": null,
            "pairingBlockedUntil": null, "requests": [], "answers": [],
            "phone": null,
            "waiting": [], "met": [], "kept": [], "offeredPlugins": [], "movedAway": [],
            "switches": {"look": true, "agentsAndPreferences": true},
            "signedOutEverywhere": null, "pages": "https://chord.elva.land/",
            "machinesRead": 0
        })
    );
}

#[test]
fn an_overview_parses_no_sync_state_that_did_not_change() {
    let world = World::new(true);
    world.running();
    let folder = Folder::new(&world.home, &id(1));
    let parsed = || crate::tally::reads_under(folder.path());
    until("the state is kept", || {
        folder.path().join("sync.json").exists()
    });
    // The runner may be writing still, so one look may come to parse it.
    until("an overview parses nothing", || {
        let before = parsed();
        world.here.overview();
        parsed() == before
    });
}

#[test]
fn a_machine_holding_the_keys_syncs_from_launch_and_is_heard_of() {
    let world = World::new(true);
    world.here.inner().watch();
    world.running();
    let overview = world.here.overview();
    assert!(overview.signed_in && !overview.sign_in_ran_out);
    assert_eq!(overview.login.as_deref(), Some("ada"));
    assert_eq!(overview.keys, KeysHere::Held);
    assert_eq!(overview.last_synced, Some(T0));
    assert_eq!(
        world.settings.listening(),
        1,
        "the runner hears the settings"
    );
    until("the running overview emitted", || {
        world
            .emitted()
            .iter()
            .any(|overview| overview["sync"]["state"] == "running")
    });
    assert_eq!(world.state().setup, Setup::Done);
}

#[test]
fn the_first_machine_makes_the_keys_and_holds_the_key_until_it_is_kept() {
    let world = World::new(false);
    world.here.inner().resume().unwrap();
    let overview = world.here.overview();
    assert_eq!(overview.keys, KeysHere::Held, "the account had none");
    assert!(overview.key_unshown);
    assert!(world.server.state().keys.is_some());
    assert!(world.here.inner().runner().is_some());
    let text = world.here.key_text().unwrap().unwrap();
    assert!(text.starts_with("CHORD-"));
    let overview = world.here.key_kept().unwrap();
    assert!(!overview.key_unshown);
    assert_eq!(
        *world.here.key_text().unwrap().unwrap(),
        *text,
        "it shows again"
    );
}

#[test]
fn a_machine_joins_with_the_account_key_typed() {
    let world = World::new(false);
    let key = AccountKey::generate();
    world.serve_keys_of(&key);
    world.here.inner().resume().unwrap();
    assert_eq!(world.here.overview().keys, KeysHere::NotHere);

    let refused = |typed: &str| match world.here.join_with_key(typed).unwrap() {
        KeyJoin::Refused { why } => why,
        KeyJoin::Joined { .. } => panic!("joined with {typed}"),
    };
    assert_eq!(refused("CHORD-1234"), KeyRefused::Shape);
    let text = key.to_text();
    let last = text.chars().last().unwrap();
    let swapped = if last == '0' { '1' } else { '0' };
    let mistyped = format!("{}{swapped}", &text[..text.len() - 1]);
    assert_eq!(refused(&mistyped), KeyRefused::Checksum);
    assert_eq!(
        refused(&AccountKey::generate().to_text()),
        KeyRefused::WrongKey
    );

    let KeyJoin::Joined { overview } = world.here.join_with_key(&text).unwrap() else {
        panic!("not joined");
    };
    assert_eq!(overview.keys, KeysHere::Held);
    assert!(!overview.key_unshown, "a key typed was kept already");
    assert!(world.here.inner().runner().is_some());
}

/// Advances both clocks past a pairing's wait until `holds`.
fn until_paired(what: &str, worlds: &[&World], holds: impl Fn() -> bool) {
    until(what, || {
        for world in worlds {
            world.clock.advance(PAIRS_EVERY_MS.max(FOCUS_EVERY_MS));
            world.here.focused();
            world.here.inner().poke();
        }
        holds()
    });
}

#[test]
fn a_machine_joins_through_a_pairing_another_approves() {
    let here = World::new(true);
    here.serve_keys();
    here.register(2);
    here.server.state().now = T0 / 1_000;
    here.here.inner().watch();
    here.running();
    let next = World::beside(&here, 3);
    next.here.inner().watch();
    next.here.inner().resume().unwrap();
    assert_eq!(next.here.overview().keys, KeysHere::NotHere);

    let overview = next.here.pair_start().unwrap();
    let joining = overview.joining.unwrap();
    assert_eq!(joining.status, JoiningStatus::Waiting);
    let code = joining.code.clone().unwrap();
    let code = serde_json::to_value(&code).unwrap();
    let code = code.as_str().unwrap().to_string();
    assert_eq!(code.len(), 7, "two groups of three");
    // The code's own Debug leaves it out; the rest of the overview's Debug
    // holds ids and times that may share a few characters with it by chance,
    // so only the whole code is looked for there.
    assert_eq!(format!("{:?}", joining.code), "Some(Code(..))");
    assert!(
        !format!("{joining:?}").contains(&code),
        "the code is not logged"
    );

    here.here.focused();
    until_paired("the request seen", &[&here], || {
        !here.here.overview().requests.is_empty()
    });
    let request = here.here.overview().requests[0].clone();
    assert_eq!(
        request.platform,
        platform_name(account_keys::this_platform())
    );
    here.here.approve_request(&request.pairing, &code).unwrap();
    assert!(here.here.overview().requests.is_empty());

    until_paired("joined", &[&here, &next], || {
        next.here.overview().keys == KeysHere::Held
    });
    assert!(next.here.overview().joining.is_none());
    until_paired("the approval ended", &[&here, &next], || {
        here.here.overview().answers[0].state == AnswerState::Joined
    });
    let overview = here.here.dismiss_answer(&request.pairing);
    assert!(overview.answers.is_empty());
}

#[test]
fn not_me_declines_the_pairing_on_both_machines() {
    let here = World::new(true);
    here.serve_keys();
    here.register(2);
    here.server.state().now = T0 / 1_000;
    here.here.inner().watch();
    here.running();
    let next = World::beside(&here, 3);
    next.here.inner().watch();
    next.here.inner().resume().unwrap();
    next.here.pair_start().unwrap();
    here.here.focused();
    until_paired("the request seen", &[&here], || {
        !here.here.overview().requests.is_empty()
    });
    let request = here.here.overview().requests[0].clone();
    let overview = here.here.not_me(&request.pairing).unwrap();
    assert_eq!(overview.answers[0].state, AnswerState::NotMe);
    assert!(
        !overview.answers[0].suggest_new_key,
        "it was never answered"
    );
    until_paired("declined", &[&next], || {
        next.here
            .overview()
            .joining
            .is_some_and(|joining| joining.status == JoiningStatus::Declined)
    });
    assert!(next.here.overview().joining.unwrap().code.is_none());
}

#[test]
fn a_new_key_is_made_for_the_machines_confirmed() {
    let world = World::new(true);
    world.serve_keys();
    world.register(2);
    world.running();
    let machines = world.here.new_key_plan().unwrap();
    assert_eq!(machines.len(), 1);
    assert!(machines[0].current && machines[0].left_out.is_none());
    let NewKeyMade::Made { overview } = world.here.new_key_make(&[]).unwrap() else {
        panic!("not made");
    };
    assert!(overview.key_unshown, "the new key waits to be shown");
    let record = world.store.load().unwrap().unwrap();
    assert_eq!(record.trusted().unwrap().epoch, 2);

    let plan = world.here.new_key_plan().unwrap();
    world.server.state().devices_version += 1;
    let NewKeyMade::Changed { machines } = world.here.new_key_make(&[]).unwrap() else {
        panic!("made over a changed list");
    };
    assert_eq!(machines, plan);
}

#[test]
fn signing_out_stops_the_sync_and_forgets_the_account() {
    let world = World::new(true);
    world.running();
    let SignOut::SignedOut { removed, .. } = world.here.sign_out().unwrap() else {
        panic!("signed out");
    };
    assert!(removed);
    assert!(world.here.inner().runner().is_none());
    assert_eq!(
        world.settings.listening(),
        0,
        "the runner stopped listening"
    );
    assert_eq!(unnumbered(world.here.overview()), signed_out());
    assert!(world.store.load().unwrap().is_none());
}

#[test]
fn signing_out_is_refused_while_the_key_is_only_here() {
    let world = World::new(true);
    world
        .store
        .update(&id(1), |record| {
            record.set_key_unshown(true);
            Ok(())
        })
        .unwrap();
    world.running();
    assert_eq!(world.here.sign_out().unwrap(), SignOut::KeyNotKept);
    assert!(world.here.inner().runner().is_some(), "still syncing");
    assert!(world.store.load().unwrap().is_some());
}

#[test]
fn the_sync_state_starts_over_when_the_accounts_keys_changed() {
    let world = World::new(true);
    let engine = world.engine();
    assert_eq!(
        engine.start(T0).unwrap(),
        crate::account_sync::Started::Ready
    );
    keys_of(&engine).unwrap();
    assert_eq!(
        world.state().setup,
        Setup::Done,
        "state with no mark is kept"
    );
    keys_of(&engine).unwrap();
    assert_eq!(world.state().setup, Setup::Done, "the same keys keep it");
    let mark = engine.folder().path().join(KEYS_FILE);
    let drawn = std::fs::read_to_string(&mark).unwrap();
    std::fs::write(&mark, "drawn-by-the-keys-before-a-reset").unwrap();
    keys_of(&engine).unwrap();
    assert_eq!(world.state().setup, Setup::Fresh, "set up again");
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), drawn);
}

#[test]
fn an_unverified_rotation_stops_sync_until_setup_with_the_current_key() {
    let world = World::new(true);
    world.running();
    let key = AccountKey::generate();
    let secrets = key.derive(&id(1));
    let next = world.keys.next();
    world.server.state().keys = Some(AccountKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, &id(1), &next),
        rotations: Vec::new(),
    });
    world.here.inner().fetch_keys(2);
    assert_eq!(world.here.overview().keys, KeysHere::Changed);
    assert!(world.here.inner().runner().is_none());
    assert!(world.store.load().unwrap().unwrap().needs_setup());
    assert_eq!(world.state().setup, Setup::Done);
    world.here.inner().resume().unwrap();
    assert_eq!(world.here.overview().keys, KeysHere::Changed);
    world.here.join_with_key(&key.to_text()).unwrap();
    assert_eq!(world.here.overview().keys, KeysHere::Held);
    assert!(world.here.inner().runner().is_some());
    assert_eq!(world.state().setup, Setup::Done);
}

#[test]
fn new_keys_are_asked_for_and_wake_the_runner_once_held() {
    let world = World::new(true);
    world.here.inner().watch();
    world.running();
    world
        .server
        .state()
        .push_raw(json!({"type": "keys", "feed": 1, "epoch": 2}));
    world.clock.advance(60_000);
    world.here.focused();
    // The ask ends without the keys and is let go in one hold of the slot,
    // and the watch may make it again after the runner's next pass, so
    // both are looked at together.
    until("the new keys asked for and the ask let go", || {
        let slot = world.here.inner().slot();
        slot.keys_wanted == Some(2) && slot.asked.is_none()
    });
    assert!(matches!(
        world.here.overview().sync,
        SyncView::Waiting {
            reason: Reason::NewKeys,
            ..
        }
    ));
    let asks = || {
        world
            .server
            .state()
            .calls
            .iter()
            .filter(|(_, path)| path == "account/keys")
            .count()
    };
    let asked = asks();
    assert!(asked > 0);
    world.clock.advance(60_000);
    world.here.focused();
    until("the new keys asked for again", || asks() > asked);
    world.ask_for_keys(2);
    let next = world.keys.next();
    world
        .store
        .update(&id(1), |record| {
            record.set_chain(
                ChainEnd {
                    epoch: 2,
                    aspk: world.aspk.clone(),
                },
                next,
            )
        })
        .unwrap();
    world.clock.advance(60_000);
    world.here.inner().fetch_keys(2);
    until("syncing under the new keys", || {
        world.here.overview().sync == SyncView::Running
    });
    assert_eq!(world.here.overview().new_keys_wanted, None);
}

#[test]
fn joining_an_account_that_differs_waits_for_the_choice() {
    let world = World::new(true);
    world.settings.set(&json!({"palette": "rose"})).unwrap();
    world.look_elsewhere("amber");
    world.here.inner().resume().unwrap();
    until("choosing", || {
        matches!(world.here.overview().sync, SyncView::Choosing { .. })
    });
    let SyncView::Choosing { kinds, clashes } = world.here.overview().sync else {
        unreachable!();
    };
    assert_eq!(kinds, vec!["look".to_string()]);
    assert!(clashes.is_empty());
    world.here.choose(Side::Account, &[]).unwrap();
    until("running", || {
        world.here.overview().sync == SyncView::Running
    });
    assert_eq!(world.settings.load().settings.palette, "amber");
}

#[test]
fn the_accounts_copy_kept_in_the_joining_dialog_is_not_asked_again() {
    for (keep, sent) in [("account", true), ("both", true), ("account", false)] {
        let world = World::new(true);
        world
            .settings
            .set(&json!({ "agents": [{ "title": "Scout", "description": "Mine." }] }))
            .unwrap();
        world.agent_elsewhere("Scout", "Theirs.");
        world.here.inner().resume().unwrap();
        until("choosing", || {
            matches!(world.here.overview().sync, SyncView::Choosing { .. })
        });
        let SyncView::Choosing { clashes, .. } = world.here.overview().sync else {
            unreachable!();
        };
        assert_eq!(clashes.len(), 1);
        let clash = &clashes[0];
        // The answer as the window sends it.
        let mut answer = json!({ "kind": clash.kind, "id": clash.id, "keep": keep });
        if sent {
            answer["account"] = Value::Object(clash.account.clone());
        }
        let kept: Vec<Kept> = serde_json::from_value(json!([answer])).unwrap();
        let overview = world.here.choose(Side::Account, &kept).unwrap();
        until("running", || {
            world.here.overview().sync == SyncView::Running
        });
        let scout = world
            .settings
            .load()
            .settings
            .agents
            .iter()
            .find(|agent| agent.title == "Scout")
            .map(|agent| agent.description.clone());
        if sent {
            assert!(overview.waiting.is_empty(), "{keep}");
            assert!(world.here.overview().waiting.is_empty(), "{keep}");
            assert_eq!(scout.as_deref(), Some("Theirs."), "{keep}");
        } else {
            assert_eq!(
                world.here.overview().waiting.len(),
                1,
                "not told what was shown"
            );
        }
    }
}

#[test]
fn a_switch_turned_off_shows_and_a_change_waiting_that_went_answers_the_overview() {
    let world = World::new(true);
    world.running();
    let overview = world.here.switch(SyncPart::Look, false).unwrap();
    assert_eq!(
        overview.switches,
        Switches {
            look: false,
            agents_and_preferences: true,
        }
    );
    let after = world.here.decline("agent", "gone", "digest").unwrap();
    assert!(after.waiting.is_empty());
    let after = world.here.approve("agent", "gone", "digest").unwrap();
    assert!(!after.applied, "nothing waited to be laid");
    assert!(after.overview.waiting.is_empty());
}

#[test]
fn a_style_sheet_too_large_to_sync_is_told() {
    let world = World::new(true);
    world.running();
    let large = format!(".a {{ content: \"{}\"; }}", "x".repeat(100 * 1024));
    world.settings.set_styles(&large).unwrap();
    until("the style sheet marked", || {
        // Time moves past each stamp's debounce.
        world.clock.advance(1_000);
        world.here.changed();
        world.here.overview().style_too_large
    });
}

#[test]
fn a_sign_in_that_ran_out_stops_the_sync_and_says_so() {
    let world = World::new(true);
    world.running();
    world.server.state().removed.insert(id(2));
    world.clock.advance(60_000);
    world.here.focused();
    world.here.inner().watch();
    until("stopped", || world.here.inner().runner().is_none());
    let overview = world.here.overview();
    assert_eq!(
        overview.sync,
        SyncView::Stopped {
            reason: Some(Reason::Removed),
            error: Some("this machine was removed from the account".into()),
        }
    );
    // The runner lets go of the settings on a thread of its own once it
    // is no longer held.
    until("the settings let go", || world.settings.listening() == 0);
}

#[test]
fn a_removal_another_call_heard_first_stops_the_sync_and_says_so() {
    let world = World::new(true);
    world.running();
    world.server.state().removed.insert(id(2));
    // The runner's read of the feed is answered only once the version
    // announcement has heard the refusal and dropped the session, so the
    // runner hears that the session changed under its call.
    let store = world.store.clone();
    world.server.hook(move |sent| {
        if sent.path().starts_with("/v1/changes") {
            for _ in 0..3_000 {
                if store
                    .load()
                    .unwrap()
                    .is_none_or(|record| record.tokens().is_none())
                {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    });
    world.clock.advance(60_000);
    world.here.focused();
    world.here.inner().watch();
    until("stopped", || world.here.inner().runner().is_none());
    assert_eq!(
        world.here.overview().sync,
        SyncView::Stopped {
            reason: Some(Reason::Removed),
            error: Some("this machine was removed from the account".into()),
        }
    );
    until("the settings let go", || world.settings.listening() == 0);
}

#[test]
fn every_overview_carries_a_higher_number_than_the_one_before() {
    let world = World::new(true);
    world.here.inner().watch();
    let first = world.here.overview().seq;
    world.running();
    let second = world.here.overview().seq;
    assert!(second > first);
    until("an overview emitted", || !world.emitted().is_empty());
    let emitted: Vec<u64> = world
        .emitted()
        .iter()
        .map(|overview| overview["seq"].as_u64().unwrap())
        .collect();
    assert!(emitted.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(world.here.overview().seq > *emitted.last().unwrap());
}

#[test]
fn the_overview_says_so_until_the_keychain_was_read() {
    let world = World::new(true);
    let before = world.here.overview();
    assert!(!before.loaded && !before.signed_in);
    assert_eq!(world.here.standing(), Standing::Unread);
    world.running();
    let after = world.here.overview();
    assert!(after.loaded && after.signed_in && !after.no_keychain);
    assert_eq!(world.here.standing(), Standing::SignedIn);
    assert_eq!(after.name.as_deref(), Some("Ada Lovelace"));
    assert_eq!(after.machine_name, host_name());
}

#[test]
fn a_machine_without_a_keychain_says_so() {
    let world = World::new(true);
    {
        let mut slot = world.here.inner().slot();
        slot.no_keychain = true;
        slot.loaded = true;
    }
    let overview = world.here.overview();
    assert!(overview.loaded && overview.no_keychain && !overview.signed_in);
    assert_eq!(world.here.standing(), Standing::NoKeychain);
}

#[test]
fn a_keychain_that_cannot_be_read_is_not_taken_for_signed_out() {
    let world = World::new(true);
    world
        .keychain
        .refuse(Some(crate::account_store::keychain::KeychainError::Locked(
            "locked".into(),
        )));
    assert!(world.here.inner().resume().is_err());
    world.here.inner().slot().loaded = true;
    let overview = world.here.overview();
    assert!(overview.loaded && overview.unreadable && !overview.signed_in);
    assert_eq!(world.here.standing(), Standing::Unreadable);
    world.keychain.refuse(None);
    world.here.inner().resume().unwrap();
    assert!(!world.here.overview().unreadable);
    assert_eq!(world.here.standing(), Standing::SignedIn);
}

/// After a refusal nothing the app does by itself has the system ask again.
/// Signing in does, and goes on with the sign-in the machine holds.
#[test]
fn a_refused_keychain_is_asked_again_only_when_the_user_signs_in() {
    use crate::account_store::keychain::KeychainError;
    let world = World::new(true);
    world
        .keychain
        .refuse(Some(KeychainError::Refused("no".into())));
    assert!(world.here.inner().resume().is_err());
    world.here.inner().slot().loaded = true;
    let asked = world.keychain.reads();
    world.here.focused();
    assert!(world.here.inner().resume().is_err());
    assert!(world.here.sign_in_client().unwrap().device().is_err());
    assert_eq!(world.keychain.reads(), asked);

    let refused = world.here.sign_in(|_| panic!("the browser opened"));
    assert!(refused.is_err());
    assert!(world.keychain.reads() > asked);
    assert!(!world.here.overview().signing_in);

    world.keychain.refuse(None);
    assert!(world.here.inner().resume().is_err());
    let overview = world
        .here
        .sign_in(|_| panic!("the browser opened"))
        .unwrap();
    assert!(overview.signed_in && !overview.signing_in);
    assert_eq!(world.here.standing(), Standing::SignedIn);
}

/// The system asks about each item, so the user can allow the first read
/// of a sign-in and refuse a later one. The window is told it ended.
#[test]
fn a_keychain_refused_partway_through_a_sign_in_ends_it_in_the_window() {
    use crate::account_store::keychain::KeychainError;
    let refusal = || Some(KeychainError::Refused("no".into()));
    let world = World::new(true);
    let before = world.keychain.reads();
    world.store.load().unwrap();
    let in_a_load = world.keychain.reads() - before;
    world.keychain.refuse(refusal());
    assert!(world.here.inner().resume().is_err());
    world.keychain.refuse(None);
    world.here.inner().watch();

    let first = world.keychain.reads() + 1;
    let (keychain, sink) = (world.keychain.clone(), world.sink.clone());
    world.keychain.on_read(move |read| {
        if read == first {
            until("the window says signing in", || {
                emitted_by(&sink)
                    .last()
                    .is_some_and(|overview| overview["signingIn"] == true)
            });
        } else if read == first + in_a_load {
            keychain.refuse(refusal());
        }
    });
    let refused = world.here.sign_in(|_| panic!("the browser opened"));
    assert!(refused.is_err());
    assert_eq!(world.keychain.reads(), first + in_a_load);
    until("the window says the sign-in ended", || {
        world.emitted().last().is_some_and(|overview| {
            overview["signingIn"] == false && overview["unreadable"] == true
        })
    });
}

#[test]
fn a_launch_offline_says_why_and_tries_again_on_focus() {
    let world = World::new(false);
    world.offline(true);
    assert!(world.here.inner().resume().is_err());
    let overview = world.here.overview();
    assert!(overview.signed_in);
    assert_eq!(overview.keys, KeysHere::Unknown);
    assert_eq!(overview.keys_error, Some(Reason::Offline));
    world.offline(false);
    world.here.focused();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        world.here.overview().keys,
        KeysHere::Unknown,
        "not tried again so soon"
    );
    world.clock.advance(FOCUS_EVERY_MS);
    world.here.focused();
    until("the keys settled", || {
        world.here.overview().keys == KeysHere::Held
    });
    assert_eq!(world.here.overview().keys_error, None);
}

#[test]
fn a_launch_offline_tries_again_after_a_wait() {
    let world = World::new(true);
    world.serve_keys();
    world
        .store
        .update(&id(1), |record| {
            record.set_tokens(tokens(3));
            Ok(())
        })
        .unwrap();
    world.offline(true);
    assert!(world.here.inner().resume().is_err());
    assert_eq!(world.here.overview().keys_error, Some(Reason::Offline));
    world.here.inner().watch();
    world.offline(false);
    world.clock.advance(FIRST_BACKOFF_MS);
    until("running", || {
        world.here.overview().sync == SyncView::Running
    });
    assert_eq!(world.here.overview().keys_error, None);
}

#[test]
fn signing_in_again_replaces_the_running_sync() {
    let world = World::new(true);
    world.serve_keys();
    world.running();
    let before = world.here.inner().runner().unwrap();
    let overview = world.here.inner().signed_in().unwrap();
    assert!(overview.signed_in);
    let after = world.here.inner().runner().expect("syncing again");
    assert!(!Arc::ptr_eq(&before, &after));
    assert!(matches!(before.status(), Status::Stopped(_)));
    assert_eq!(world.settings.listening(), 1, "only the new runner listens");
    until("running", || {
        world.here.overview().sync == SyncView::Running
    });
}

#[test]
fn a_sign_out_that_fails_syncs_on() {
    let world = World::new(true);
    world.running();
    *world.trap.lock().unwrap() = Some(world.keychain.clone());
    assert!(world.here.sign_out().is_err());
    world.keychain.stop_after(None);
    assert!(world.here.inner().runner().is_some(), "syncing again");
    until("running", || {
        // A pass made while the keychain failed waits out its backoff.
        world.clock.advance(1_000);
        world.here.focused();
        world.here.overview().sync == SyncView::Running
    });
    assert!(world.here.overview().signed_in);
    assert!(world.store.load().unwrap().is_some());
}

#[test]
fn this_machine_is_not_removed_from_the_account() {
    let world = World::new(true);
    assert!(world.here.remove_machine(&id(2).to_string()).is_err());
    assert!(world
        .server
        .state()
        .calls
        .iter()
        .all(|(method, _)| *method != crate::account_signin::http::Method::Delete));
}

#[test]
fn a_machine_removed_here_is_removed_with_a_signed_removal() {
    let world = World::new(true);
    world.register(2);
    world.register(3);
    let answer = world.here.remove_machine(&id(3).to_string()).unwrap();
    assert!(answer.signed);
    assert_eq!(answer.machines.len(), 1);
    let aspk = world.store.load().unwrap().unwrap();
    let aspk = aspk.trusted().unwrap().aspk.clone();
    let mut log = crate::account_crypto::removals::RemovalLog::default();
    let taken = log.take(&id(1), &[aspk], &world.server.state().removals);
    assert_eq!((taken.added, taken.refused), (1, None));
    assert!(log.removes(&id(3)));
}

#[test]
fn an_answer_not_given_here_is_not_taken_back() {
    let world = World::new(true);
    world.running();
    assert!(world.here.reopen("agent", "gone", "digest").is_err());
}

#[test]
fn a_choice_with_nothing_left_to_choose_sets_up_without_asking() {
    let world = World::new(true);
    world.settings.set(&json!({"palette": "rose"})).unwrap();
    world.look_elsewhere("amber");
    world.here.inner().resume().unwrap();
    until("choosing", || {
        matches!(world.here.overview().sync, SyncView::Choosing { .. })
    });
    world.settings.set(&json!({"palette": "amber"})).unwrap();
    until("running", || {
        world.here.overview().sync == SyncView::Running
    });
    assert_eq!(world.state().setup, Setup::Done);
}

/// A machine holding the keys and a machine beside it that started a
/// pairing, with the request seen on the first; and the code.
fn asking() -> (World, World, RequestView, String) {
    let here = World::new(true);
    here.serve_keys();
    here.register(2);
    here.server.state().now = T0 / 1_000;
    here.here.inner().watch();
    here.running();
    let next = World::beside(&here, 3);
    next.here.inner().watch();
    next.here.inner().resume().unwrap();
    let overview = next.here.pair_start().unwrap();
    let code = serde_json::to_value(overview.joining.unwrap().code.unwrap()).unwrap();
    let code = code.as_str().unwrap().to_string();
    here.here.focused();
    until_paired("the request seen", &[&here], || {
        !here.here.overview().requests.is_empty()
    });
    let request = here.here.overview().requests[0].clone();
    (here, next, request, code)
}

fn joining_status(world: &World) -> Option<JoiningStatus> {
    world.here.overview().joining.map(|joining| joining.status)
}

#[test]
fn a_code_typed_wrong_ends_the_pairing_as_a_mismatch_on_both_machines() {
    let (here, next, request, code) = asking();
    let wrong: String = code
        .chars()
        .map(|c| match c {
            '0' => '1',
            ' ' => ' ',
            _ => '0',
        })
        .collect();
    here.here.approve_request(&request.pairing, &wrong).unwrap();
    until_paired("the mismatch seen", &[&here, &next], || {
        joining_status(&next) == Some(JoiningStatus::Mismatch)
            && here.here.overview().answers[0].state == AnswerState::Mismatch
    });
    assert_eq!(next.here.overview().keys, KeysHere::NotHere);
    assert!(next.here.overview().joining.unwrap().code.is_none());
}

#[test]
fn a_pairing_nobody_answers_expires() {
    let (_here, next, _request, _code) = asking();
    next.clock
        .advance(crate::account_join::PAIRING_LIFETIME * 1_000 + PAIRS_EVERY_MS);
    until_paired("expired", &[&next], || {
        joining_status(&next) == Some(JoiningStatus::Expired)
    });
    assert!(next.here.overview().joining.unwrap().code.is_none());
}

#[test]
fn a_pairing_whose_reads_keep_failing_stops_with_the_error() {
    let (_here, next, _request, _code) = asking();
    // The server no longer knows the pairing, and says so at once.
    next.server.state().pairings.clear();
    until("stopped", || {
        next.clock.advance(PAIRS_EVERY_MS);
        next.here.inner().poke();
        joining_status(&next) == Some(JoiningStatus::Failed)
    });
    let joining = next.here.overview().joining.unwrap();
    assert!(joining.code.is_none());
    assert!(joining.error.is_some());
    // It is read no more.
    let calls = next.server.state().calls.len();
    for _ in 0..3 {
        next.clock.advance(PAIRS_EVERY_MS);
        next.here.inner().poke();
    }
    thread::sleep(Duration::from_millis(100));
    let pairing_reads = next.server.state().calls[calls..]
        .iter()
        .filter(|(_, path)| path.starts_with("pairings/"))
        .count();
    assert_eq!(pairing_reads, 0);
}

#[test]
fn a_pairing_that_cannot_register_after_the_seal_opened_goes_on_until_it_joins() {
    let (here, next, request, code) = asking();
    // Registering is applied and its answer lost, and the network then
    // stays down for more reads than end a pairing that is refused.
    let once = Arc::new(AtomicBool::new(false));
    let down = next.down.clone();
    let server = next.server.clone();
    next.server.hook(move |sent| {
        if sent.method == crate::account_signin::http::Method::Post
            && sent.path() == "/v1/devices"
            && !once.swap(true, Ordering::SeqCst)
        {
            server.state().lose.insert("devices".into());
            down.store(true, Ordering::SeqCst);
        }
    });
    here.here.approve_request(&request.pairing, &code).unwrap();
    until_paired("the seal opened", &[&here, &next], || {
        joining_status(&next) == Some(JoiningStatus::Joining)
    });
    for _ in 0..JOINING_TRIES + 2 {
        next.clock.advance(PAIRS_EVERY_MS);
        next.here.inner().poke();
        thread::sleep(Duration::from_millis(20));
    }
    let joining = next.here.overview().joining.unwrap();
    assert_eq!(joining.status, JoiningStatus::Joining);
    assert!(joining.code.is_none());

    next.down.store(false, Ordering::SeqCst);
    until_paired("joined", &[&here, &next], || {
        next.here.overview().keys == KeysHere::Held
    });
}

#[test]
fn pairings_that_did_not_join_block_a_fourth_for_the_hour() {
    let here = World::new(true);
    here.serve_keys();
    here.register(2);
    here.server.state().now = T0 / 1_000;
    let next = World::beside(&here, 3);
    next.here.inner().resume().unwrap();
    for _ in 0..3 {
        let overview = next.here.pair_start().unwrap();
        assert!(overview.joining.is_some());
        next.here.pair_cancel();
    }
    let overview = next.here.pair_start().unwrap();
    assert!(overview.joining.is_none(), "nothing started");
    assert!(overview.pairing_blocked_until.is_some());
}

#[test]
fn an_approval_whose_machine_does_not_verify_ends_unverified() {
    let (here, next, request, code) = asking();
    // The approver's line goes down as the joining machine registers, so it
    // reads the device list only once the certificate is forged.
    let approver = here.down.clone();
    next.server.hook(move |sent| {
        if sent.method == crate::account_signin::http::Method::Post && sent.path() == "/v1/devices"
        {
            approver.store(true, Ordering::SeqCst);
        }
    });
    here.here.approve_request(&request.pairing, &code).unwrap();
    until_paired("joined", &[&next], || {
        next.here.overview().keys == KeysHere::Held
    });
    // The server lists the machine that joined with a certificate the
    // account never signed.
    let record = next.store.load().unwrap().unwrap();
    let device_keys = record.device_keys().unwrap();
    let joiner = *record.device().unwrap();
    let stranger = AccountKey::generate().derive(&id(1));
    let forged = crate::account_crypto::device::certify(
        &stranger.ask,
        &id(1),
        &joiner,
        &device_keys.dsk_public(),
        &device_keys.dxk_public(),
        1,
    );
    drop(record);
    here.server
        .state()
        .devices
        .get_mut(&joiner)
        .unwrap()
        .certificate = forged;
    here.offline(false);
    until_paired("the approval ended", &[&here], || {
        here.here.overview().answers[0].state == AnswerState::Unverified
    });
}

#[test]
fn i_have_lost_my_key_sets_the_account_up_again_from_here() {
    let world = World::new(false);
    world.serve_keys_of(&AccountKey::generate());
    world.here.inner().resume().unwrap();
    assert_eq!(world.here.overview().keys, KeysHere::NotHere);

    let overview = world.here.reset_account().unwrap();
    assert_eq!(overview.keys, KeysHere::Held);
    assert!(overview.key_unshown, "the new key waits to be shown");
    let record = world.store.load().unwrap().unwrap();
    let aspk = record.key().unwrap().derive(&id(1)).aspk();
    assert_eq!(world.server.state().keys.as_ref().unwrap().aspk, aspk);
    assert_eq!(world.server.state().resets, 1);
}

#[test]
fn the_account_sleeps_until_a_full_wake_or_focus() {
    let world = World::new(true);
    world.running();

    assert!(world.here.sleeping(Duration::from_secs(5)));
    assert!(world.store.asleep());
    world.here.woke();
    assert!(!world.store.asleep());

    assert!(world.here.sleeping(Duration::from_secs(5)));
    world.here.focused();
    assert!(!world.store.asleep());

    assert!(world.here.ending(Duration::from_secs(5)));
    assert!(world.store.asleep());
}

#[test]
fn signing_out_everywhere_drops_the_sign_in_and_keeps_the_key() {
    let world = World::new(true);
    world.register(2);
    world.running();

    assert_eq!(
        world.here.sign_out_everywhere().unwrap(),
        Everywhere::SignedOut { cleared: true }
    );

    assert!(world.server.state().signed_out);
    let removed: Vec<_> = (world.server.state().removals.iter())
        .map(|statement| (statement.by, statement.removed))
        .collect();
    assert_eq!(removed, [(id(2), id(2))], "a signed removal of each");
    assert!(world.here.inner().runner().is_none(), "nothing syncs");
    let record = world.store.load().unwrap().unwrap();
    assert!(record.tokens().is_none() && record.device_keys().is_none());
    assert!(record.key().is_some(), "the account key stays");
    let overview = world.here.overview();
    assert!(overview.signed_in && overview.sign_in_ran_out);
    assert_eq!(
        overview.signed_out_everywhere,
        Some(EverywhereBy::ThisMachine)
    );
}

#[test]
fn a_sign_out_everywhere_whose_answer_was_lost_is_settled_by_reading_the_account() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world
        .server
        .state()
        .lose
        .insert("account/sign-out-everywhere".into());

    assert_eq!(
        world.here.sign_out_everywhere().unwrap(),
        Everywhere::SignedOut { cleared: true }
    );

    let calls = world.server.state().calls.clone();
    let asked = calls
        .iter()
        .filter(|(_, path)| path == "account/sign-out-everywhere")
        .count();
    assert_eq!(asked, 1, "not asked twice");
    assert!(calls.iter().any(|(_, path)| path == "account"));
    let record = world.store.load().unwrap().unwrap();
    assert!(record.tokens().is_none() && record.key().is_some());
}

#[test]
fn a_sign_out_everywhere_with_no_answer_changes_nothing_here() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.offline(true);

    assert_eq!(
        world.here.sign_out_everywhere().unwrap(),
        Everywhere::Unknown
    );

    assert!(world.here.inner().runner().is_some(), "still syncing");
    let record = world.store.load().unwrap().unwrap();
    assert!(record.tokens().is_some(), "still signed in");
    assert_eq!(world.here.overview().signed_out_everywhere, None);
}

#[test]
fn a_sign_out_everywhere_from_another_machine_is_said_as_such() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().signed_out = true;
    world.clock.advance(60_000);
    world.here.focused();
    world.here.inner().watch();
    until("stopped", || world.here.inner().runner().is_none());
    let overview = world.here.overview();
    assert_eq!(
        overview.signed_out_everywhere,
        Some(EverywhereBy::AnotherMachine)
    );
    assert!(overview.sign_in_ran_out);
    assert_eq!(world.here.signed_in_id(), None);
}

#[test]
fn deleting_the_account_signs_this_machine_out_and_clears_the_keychain() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.here.inner().fresh_for_test("ada");

    assert_eq!(
        world.here.inner().delete_now().unwrap(),
        Deleted::Deleted { cleared: true }
    );

    assert!(world.server.state().deleted);
    assert!(world.here.inner().runner().is_none());
    assert!(world.store.load().unwrap().is_none(), "nothing kept");
    assert_eq!(unnumbered(world.here.overview()), signed_out());
}

#[test]
fn a_deletion_whose_answer_was_lost_is_settled_by_reading_the_account() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.here.inner().fresh_for_test("ada");
    world.server.state().lose.insert("account".into());

    assert_eq!(
        world.here.inner().delete_now().unwrap(),
        Deleted::Deleted { cleared: true }
    );
    assert!(world.store.load().unwrap().is_none());
}

#[test]
fn a_deletion_with_no_answer_leaves_the_machine_signed_in_and_syncing() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.here.inner().fresh_for_test("ada");
    world.offline(true);

    assert_eq!(world.here.inner().delete_now().unwrap(), Deleted::Unknown);

    assert!(world.here.inner().runner().is_some());
    assert!(world.store.load().unwrap().unwrap().tokens().is_some());
}

#[test]
fn a_refused_deletion_goes_on_syncing() {
    let world = World::new(true);
    world.running();
    world.here.inner().fresh_for_test("ada");

    // Device 2 never registered here, so the account refuses it.
    assert!(world.here.inner().delete_now().is_err());

    assert!(!world.server.state().deleted);
    assert!(world.here.inner().runner().is_some());
}

/// Has the kept access token run out, so the next one is refreshed with
/// a refresh token the fake issuer reads as device 2's.
fn token_ran_out(world: &World) {
    world
        .store
        .update(&id(1), |record| {
            record.set_tokens(crate::account_store::Tokens::new(
                crate::account_api::fake::machine::access(2),
                crate::account_signin::now().saturating_sub(1),
                zeroize::Zeroizing::new(format!("refresh-{}", id(2))),
            ));
            Ok::<_, crate::account_store::Error>(())
        })
        .unwrap();
}

/// The position of the first call to `path`.
fn called_at(world: &World, path: &str) -> Option<usize> {
    world
        .server
        .state()
        .calls
        .iter()
        .position(|(_, called)| called == path)
}

#[test]
fn a_machine_removed_by_another_does_not_sign_out_everywhere() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().removed.insert(id(2));

    assert_eq!(
        world.here.sign_out_everywhere().unwrap(),
        Everywhere::Removed
    );

    assert!(
        !world.server.state().signed_out,
        "the others stay signed in"
    );
    let record = world.store.load().unwrap().unwrap();
    assert!(record.tokens().is_none(), "this machine is signed out");
    assert_eq!(world.here.overview().signed_out_everywhere, None);
}

#[test]
fn the_access_token_is_renewed_before_signing_out_everywhere() {
    let world = World::new(true);
    world.register(2);
    world.running();
    token_ran_out(&world);

    assert_eq!(
        world.here.sign_out_everywhere().unwrap(),
        Everywhere::SignedOut { cleared: true }
    );

    let renewed = called_at(&world, "/connect/token").expect("renewed");
    let asked = called_at(&world, "account/sign-out-everywhere").expect("asked");
    assert!(renewed < asked);
}

#[test]
fn an_offline_refresh_keeps_the_session_until_the_issuer_refuses_it() {
    let world = World::new(true);
    world.register(2);
    world.running();
    let client = world.here.sign_in_client().unwrap();
    let (wake, changed) = std::sync::mpsc::channel();
    client.store().on_session_change(move || {
        let _ = wake.send(());
    });
    token_ran_out(&world);
    world.offline(true);
    assert!(client.access_token().is_err());
    assert_eq!(world.here.signed_in_id(), Some(id(1)));
    assert!(changed.try_recv().is_err());
    world.server.state().issuer.refuse_refresh = true;
    world.offline(false);
    assert!(client.access_token().is_err());
    assert!(changed.try_recv().is_ok());
    assert_eq!(world.here.signed_in_id(), None);
}

#[test]
fn a_refresh_refused_before_asking_signs_nobody_out() {
    let world = World::new(true);
    world.register(2);
    world.running();
    token_ran_out(&world);
    world.server.state().issuer.refuse_refresh = true;

    assert!(world.here.sign_out_everywhere().is_err());

    assert_eq!(called_at(&world, "account/sign-out-everywhere"), None);
    assert!(!world.server.state().signed_out);
    assert_eq!(world.here.overview().signed_out_everywhere, None);
    assert_eq!(world.here.signed_in_id(), None);
}

#[test]
fn a_lost_answer_whose_read_is_a_refused_refresh_is_not_known() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world
        .server
        .state()
        .lose
        .insert("account/sign-out-everywhere".into());
    // The token runs out while the request is on its way, so the read
    // after it refreshes, and the issuer refuses the refresh.
    let store = world.store.clone();
    world.server.hook(move |sent| {
        if sent.path().ends_with("account/sign-out-everywhere") {
            store
                .update(&id(1), |record| {
                    record.set_tokens(crate::account_store::Tokens::new(
                        crate::account_api::fake::machine::access(2),
                        crate::account_signin::now().saturating_sub(1),
                        zeroize::Zeroizing::new(format!("refresh-{}", id(2))),
                    ));
                    Ok::<_, crate::account_store::Error>(())
                })
                .unwrap();
        }
    });

    assert_eq!(
        world.here.sign_out_everywhere().unwrap(),
        Everywhere::Unknown
    );
    assert_eq!(world.here.overview().signed_out_everywhere, None);
}

#[test]
fn a_sign_out_everywhere_whose_keychain_cannot_be_cleared_says_so() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.keychain.stop_after(Some(0));

    assert_eq!(
        world.here.sign_out_everywhere().unwrap(),
        Everywhere::SignedOut { cleared: false }
    );
    assert!(world.server.state().signed_out);
}

#[test]
fn a_deletion_whose_keychain_cannot_be_cleared_still_says_deleted() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.here.inner().fresh_for_test("ada");
    world.keychain.stop_after(Some(0));

    assert_eq!(
        world.here.inner().delete_now().unwrap(),
        Deleted::Deleted { cleared: false }
    );
    assert!(world.server.state().deleted);
}

#[test]
fn a_deletion_whose_read_finds_the_account_leaves_the_keychain_whole() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.here.inner().fresh_for_test("ada");
    // The delete is never sent, and gets no answer.
    *world.trap.lock().unwrap() = Some(MemoryKeychain::default());

    assert!(world.here.inner().delete_now().is_err());

    assert!(!world.server.state().deleted);
    let record = world.store.load().unwrap().unwrap();
    assert!(record.tokens().is_some() && record.key().is_some());
    assert!(world.here.inner().runner().is_some(), "still syncing");
}

/// Deletes as `typed`, playing the browser at the sign-in, which is
/// denied when `deny` says.
fn delete_as(world: &World, typed: &str, deny: bool) -> Result<Deleted, String> {
    let server = world.server.clone();
    world.here.delete_account(typed, move |link| {
        server.authorize(link, deny);
    })
}

fn pushed(world: &World) -> usize {
    world.server.state().issuer.pushed.len()
}

#[test]
fn deleting_signs_in_again_with_the_device_hint_then_deletes() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().issuer.auth_time = Some(T0 / 1_000);

    assert_eq!(
        delete_as(&world, "Ada", false).unwrap(),
        Deleted::Deleted { cleared: true }
    );

    let state = world.server.state();
    assert!(state.deleted);
    let form = &state.issuer.pushed[0];
    assert_eq!(form["max_age"], "0");
    assert!(form.contains_key("device_token"), "the device id is kept");
    drop(state);
    assert!(world.store.load().unwrap().is_none(), "nothing kept");
}

#[test]
fn a_sign_in_by_another_login_deletes_nothing_and_keeps_the_sign_in() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().issuer.login = Some("grace".into());

    assert_eq!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::OtherLogin {
            login: Some("grace".into())
        }
    );

    assert!(!world.server.state().deleted);
    let record = world.store.load().unwrap().unwrap();
    assert!(record.tokens().is_some() && record.key().is_some());
    // Nothing was kept to delete with, so the next try signs in again.
    world.server.state().issuer.login = None;
    assert!(matches!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::Deleted { .. }
    ));
    assert_eq!(pushed(&world), 2);
}

#[test]
fn a_sign_in_to_another_account_deletes_nothing() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().issuer.account = Some(id(3));

    assert_eq!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::OtherLogin { login: None }
    );

    assert!(!world.server.state().deleted);
    assert!(world.store.load().unwrap().unwrap().tokens().is_some());
}

#[test]
fn deleting_names_the_account_and_a_github_user_with_none_deletes_nothing() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().issuer.no_account = true;

    assert_eq!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::OtherLogin { login: None }
    );

    let state = world.server.state();
    assert!(!state.deleted);
    let account = world.store.load().unwrap().unwrap().id().to_string();
    assert_eq!(state.issuer.pushed[0]["only_account"], account);
    drop(state);
    let record = world.store.load().unwrap().unwrap();
    assert!(record.tokens().is_some() && record.key().is_some());
    assert!(world.here.inner().runner().is_some(), "still syncing");
}

#[test]
fn a_cancelled_sign_in_deletes_nothing() {
    let world = World::new(true);
    world.register(2);
    world.running();

    assert_eq!(delete_as(&world, "ada", true).unwrap(), Deleted::Cancelled);

    assert!(!world.server.state().deleted);
    assert!(world.store.load().unwrap().unwrap().tokens().is_some());
}

#[test]
fn a_sign_in_under_a_new_device_id_registers_again_then_deletes() {
    let world = World::new(true);
    world.register(2);
    world.serve_keys();
    world.running();
    world.server.state().issuer.device = Some(id(5));

    assert!(matches!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::Deleted { .. }
    ));
    assert!(world.server.state().deleted);
}

#[test]
fn a_sign_in_to_delete_is_used_again_for_nine_minutes() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().issuer.auth_time = Some(T0 / 1_000);
    *world.trap.lock().unwrap() = Some(MemoryKeychain::default());

    assert!(delete_as(&world, "ada", false).is_err());
    assert_eq!(pushed(&world), 1);

    world.clock.advance(FRESH_FOR_MS - 1_000);
    assert!(matches!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::Deleted { .. }
    ));
    assert_eq!(pushed(&world), 1, "no second sign-in");
}

#[test]
fn a_sign_in_to_delete_older_than_nine_minutes_is_made_again() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().issuer.auth_time = Some(T0 / 1_000);
    *world.trap.lock().unwrap() = Some(MemoryKeychain::default());

    assert!(delete_as(&world, "ada", false).is_err());
    world.clock.advance(FRESH_FOR_MS);
    world.server.state().issuer.auth_time = Some((T0 + FRESH_FOR_MS) / 1_000);

    assert!(matches!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::Deleted { .. }
    ));
    assert_eq!(pushed(&world), 2);
}

#[test]
fn a_deletion_refused_for_its_sign_in_age_forgets_the_sign_in() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().sign_in_required = true;

    assert!(delete_as(&world, "ada", false).is_err());
    world.server.state().sign_in_required = false;

    assert!(matches!(
        delete_as(&world, "ada", false).unwrap(),
        Deleted::Deleted { .. }
    ));
    assert_eq!(pushed(&world), 2, "signed in again");
}

#[test]
fn the_export_opens_every_record_into_one_zip() {
    let world = World::new(true);
    world.register(2);
    world.serve_keys();
    world.look_elsewhere("dusk");
    world.agent_elsewhere("Reviewer", "Reads the diff");
    world.here.inner().read().unwrap();
    let out = Scratch::new("account-export");
    let seen = Mutex::new(Vec::new());

    let exported = world
        .here
        .export(
            out.path(),
            "2026-12-05",
            |progress| seen.lock().unwrap().push(progress.stage),
            &Cancel::new(),
        )
        .unwrap()
        .expect("not cancelled");

    assert_eq!(exported.name, "chord-export-2026-12-05.zip");
    let file = std::fs::File::open(&exported.path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let mut read = |name: &str| -> Value {
        let mut entry = zip
            .by_name(&format!("chord-export-2026-12-05/{name}"))
            .unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    };
    assert_eq!(read("settings/look.json"), json!({ "palette": "dusk" }));
    let records = read("records.json");
    assert_eq!(records.as_array().unwrap().len(), 2);
    assert!(records
        .as_array()
        .unwrap()
        .iter()
        .all(|record| record["contents"] == "opened"));
    assert_eq!(read("machines.json")[0]["label"], "Studio");
    assert!(read("README.md")
        .as_str()
        .unwrap()
        .starts_with("# Your Chord account"));
    let names: Vec<String> = zip
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect();
    assert!(
        names.iter().any(|name| name.contains("settings/agent/")),
        "{names:?}"
    );
    assert!(seen.lock().unwrap().contains(&ExportStage::Writing));

    let again = world
        .here
        .export(out.path(), "2026-12-05", |_| {}, &Cancel::new())
        .unwrap()
        .unwrap();
    assert_eq!(again.name, "chord-export-2026-12-05-2.zip");
}

#[test]
fn a_cancelled_export_leaves_no_file() {
    let world = World::new(true);
    world.register(2);
    world.running();
    let out = Scratch::new("account-export");
    let cancel = Cancel::new();
    cancel.cancel();

    let exported = world
        .here
        .export(out.path(), "2026-12-05", |_| {}, &cancel)
        .unwrap();

    assert_eq!(exported, None);
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
}

/// The version the account holds for device 2.
fn held_version(world: &World) -> String {
    world.server.state().devices[&id(2)].chord_version.clone()
}

fn updates_sent(world: &World) -> usize {
    world
        .server
        .state()
        .calls
        .iter()
        .filter(|(method, path)| {
            *method == crate::account_signin::http::Method::Patch && path == "devices/me"
        })
        .count()
}

#[test]
fn the_running_version_is_sent_once_the_account_is_ready() {
    let world = World::new(true);
    world.serve_keys();
    world.register(2);
    assert_ne!(held_version(&world), account_api::CHORD_VERSION);
    world.here.inner().watch();
    world.running();
    until("the version sent", || {
        held_version(&world) == account_api::CHORD_VERSION
    });
    until("the check done", || world.here.inner().slot().version.done);
    assert_eq!(updates_sent(&world), 1);
}

#[test]
fn a_version_that_could_not_be_sent_waits_for_a_later_pass() {
    let world = World::new(true);
    world.serve_keys();
    world.register(2);
    world.offline(true);
    world.here.inner().watch();
    world.here.inner().resume().unwrap();
    until("the check failed", || {
        let slot = world.here.inner().slot();
        slot.version.failed_at.is_some() && !slot.version.checking
    });
    assert_ne!(held_version(&world), account_api::CHORD_VERSION);
    assert!(!world.here.inner().slot().version.done);
    world.offline(false);
    until("the version sent", || {
        world.clock.advance(FIRST_BACKOFF_MS);
        world.here.inner().poke();
        held_version(&world) == account_api::CHORD_VERSION
    });
    assert_eq!(updates_sent(&world), 1);
}

/// Lets the watch's own call to the account meet the refusal and drop the
/// session before the runner's next pass, which then finds no tokens.
fn refused_first_by_the_watch(world: &World) {
    world.here.inner().watch();
    until("the session dropped", || {
        world.store.load().unwrap().unwrap().tokens().is_none()
    });
    world.clock.advance(60_000);
    world.here.focused();
    until("stopped", || world.here.inner().runner().is_none());
}

#[test]
fn a_sign_out_everywhere_another_call_heard_first_is_said_as_such() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.server.state().signed_out = true;
    refused_first_by_the_watch(&world);
    let overview = world.here.overview();
    assert_eq!(
        overview.signed_out_everywhere,
        Some(EverywhereBy::AnotherMachine)
    );
    assert!(overview.sign_in_ran_out);
}

#[test]
fn a_removal_another_call_heard_first_is_said_as_such() {
    let world = World::new(true);
    world.running();
    world.server.state().removed.insert(id(2));
    refused_first_by_the_watch(&world);
    assert_eq!(
        world.here.overview().sync,
        SyncView::Stopped {
            reason: Some(Reason::Removed),
            error: Some("this machine was removed from the account".into()),
        }
    );
    assert_eq!(world.here.signed_in_id(), None);
}

#[test]
fn renaming_this_machine_gives_every_machine_its_new_name() {
    let world = World::new(true);
    world.register(2);
    world.register(3);
    let machines = world
        .here
        .rename_machine(None, "  Home MacBook  ")
        .unwrap()
        .expect("listed");
    let this = machines.iter().find(|machine| machine.current).unwrap();
    assert_eq!(this.label.as_deref(), Some("Home MacBook"));
    let other = machines.iter().find(|machine| !machine.current).unwrap();
    assert_eq!(other.label.as_deref(), Some("Studio"));
    assert_eq!(world.here.overview().machine_name, "Home MacBook");
    let record = world.store.load().unwrap().unwrap();
    let held = world.server.state().devices[&id(2)].label.clone();
    let read = crate::account_crypto::envelope::open_label(
        record.epoch_keys().unwrap(),
        &id(1),
        &id(2),
        &held.0,
    )
    .unwrap();
    assert_eq!(read, "Home MacBook");
}

#[test]
fn a_name_refused_here_is_never_sent() {
    let world = World::new(true);
    world.register(2);
    let long = "a".repeat(64);
    for name in ["", "   ", long.as_str(), "Home\nMacBook"] {
        assert!(world.here.rename_machine(None, name).is_err(), "{name:?}");
    }
    assert_eq!(updates_sent(&world), 0);
}

#[test]
fn a_name_is_refused_only_when_empty_too_long_or_with_a_control_character() {
    assert_eq!(name_refused(""), Some("a machine needs a name"));
    assert_eq!(name_refused(&"a".repeat(64)), Some("that name is too long"));
    assert_eq!(name_refused(&"a".repeat(63)), None);
    // Four bytes a character: fifteen fit, sixteen do not.
    assert_eq!(name_refused(&"🖥".repeat(15)), None);
    assert!(name_refused(&"🖥".repeat(16)).is_some());
    assert!(name_refused("a\tb").is_some());
    assert_eq!(name_refused("Anton's MacBook Pro"), None);
}

#[test]
fn another_machine_is_renamed_by_its_id() {
    let world = World::new(true);
    world.register(2);
    world.register(3);
    let machines = world
        .here
        .rename_machine(Some(&id(3).to_string()), " Home Mini ")
        .unwrap()
        .expect("listed");
    let other = machines.iter().find(|machine| !machine.current).unwrap();
    assert_eq!(other.label.as_deref(), Some("Home Mini"));
    let this = machines.iter().find(|machine| machine.current).unwrap();
    assert_ne!(this.label.as_deref(), Some("Home Mini"));
    assert_eq!(updates_sent(&world), 0, "this machine's label is left");
}

#[test]
fn a_machine_gone_from_the_account_is_not_renamed() {
    let world = World::new(true);
    world.register(2);
    assert_eq!(
        world
            .here
            .rename_machine(Some(&id(3).to_string()), "Studio"),
        Err("that machine is no longer in the account".to_string())
    );
    assert!(world
        .here
        .rename_machine(Some("not an id"), "Studio")
        .is_err());
}

#[test]
fn a_rename_on_the_feed_names_the_machines_again() {
    let world = World::new(true);
    world.register(2);
    world.register(3);
    world.here.inner().watch();
    world.running();
    let before = world.here.overview().machines_read;

    // Another machine renames this one.
    let record = world.store.load().unwrap().unwrap();
    let label = crate::account_crypto::envelope::seal_label(
        record.epoch_keys().unwrap(),
        &id(1),
        &id(2),
        "Renamed elsewhere",
    );
    {
        let mut state = world.server.state();
        state.devices.get_mut(&id(2)).unwrap().label =
            crate::account_crypto::wire::Bytes::from(label);
        let feed = state.feed.len() as u64 + 1;
        state.push_raw(json!({
            "type": "device", "feed": feed, "device_id": id(2), "removed": false
        }));
    }
    world.clock.advance(FOCUS_EVERY_MS);
    world.here.focused();
    until("the new name read", || {
        let overview = world.here.overview();
        overview.machine_name == "Renamed elsewhere" && overview.machines_read > before
    });
    until("the overview emitted", || {
        world
            .emitted()
            .iter()
            .any(|overview| overview["machineName"] == "Renamed elsewhere")
    });
}

#[test]
fn this_machines_label_that_no_key_opens_is_written_again() {
    let world = World::new(true);
    world.register(2);
    world.register(3);
    world.here.rename_machine(None, "Home MacBook").unwrap();
    world
        .server
        .state()
        .devices
        .get_mut(&id(2))
        .unwrap()
        .label
        .0[30] ^= 1;
    let machines = world.here.machines().unwrap();
    let this = machines.iter().find(|machine| machine.current).unwrap();
    assert_eq!(this.label.as_deref(), Some("Home MacBook"));
    let record = world.store.load().unwrap().unwrap();
    let held = world.server.state().devices[&id(2)].label.clone();
    let read = crate::account_crypto::envelope::open_label(
        record.epoch_keys().unwrap(),
        &id(1),
        &id(2),
        &held.0,
    );
    assert_eq!(read.unwrap(), "Home MacBook");
}

#[test]
fn a_chosen_name_is_kept_over_a_sign_out_for_the_next_registration() {
    let world = World::new(true);
    world.register(2);
    world.running();
    world.here.rename_machine(None, "Home MacBook").unwrap();
    let SignOut::SignedOut { .. } = world.here.sign_out().unwrap() else {
        panic!("signed out");
    };
    assert!(world.store.load().unwrap().is_none());
    world.here.inner().slot().this_label = None;
    assert_eq!(world.here.inner().machine_name(), host_name());

    let signed_in_to = |account: u8| {
        world.store.enter(&id(account)).unwrap();
        world
            .store
            .update(&id(account), |record| {
                record.set_tokens(tokens(2));
                Ok(())
            })
            .unwrap();
        world.here.inner().read().unwrap();
    };
    signed_in_to(7);
    assert_eq!(
        world.here.inner().machine_name(),
        host_name(),
        "another account does not take the name"
    );
    signed_in_to(1);
    assert_eq!(world.here.inner().machine_name(), "Home MacBook");
    assert_eq!(world.here.overview().machine_name, "Home MacBook");
}

#[test]
fn a_label_of_its_own_that_does_not_open_keeps_the_last_name_to_mend_with() {
    let world = World::new(true);
    world.register(2);
    world.register(3);
    world.here.rename_machine(None, "Home MacBook").unwrap();
    let folder = world.store.folder().to_path_buf();
    let _ = std::fs::remove_file(crate::kept_name::path(&folder, crate::kept_name::Of::App));
    world
        .server
        .state()
        .devices
        .get_mut(&id(2))
        .unwrap()
        .label
        .0[30] ^= 1;
    world.server.state().unreachable.insert("devices/me".into());
    let machines = world.here.machines().unwrap();
    let this = machines.iter().find(|machine| machine.current).unwrap();
    assert_eq!(this.label, None, "the mend did not reach the account");
    assert_eq!(world.here.overview().machine_name, "Home MacBook");

    world.server.state().unreachable.clear();
    let machines = world.here.machines().unwrap();
    let this = machines.iter().find(|machine| machine.current).unwrap();
    assert_eq!(this.label.as_deref(), Some("Home MacBook"));
}

#[test]
fn a_rename_whose_listing_after_fails_is_saved_and_known_here() {
    let world = World::new(true);
    world.register(2);
    world.register(3);
    world.server.state().unreachable.insert("devices".into());
    assert_eq!(world.here.rename_machine(None, "Home MacBook"), Ok(None));
    assert_eq!(world.here.overview().machine_name, "Home MacBook");
    assert_eq!(
        world
            .here
            .rename_machine(Some(&id(3).to_string()), "Home Mini"),
        Ok(None)
    );
    assert_eq!(
        world
            .here
            .inner()
            .slot()
            .labels
            .get(&id(3))
            .map(String::as_str),
        Some("Home Mini")
    );
    assert!(
        world.here.inner().slot().machines.wanted,
        "listed again later"
    );
}

#[test]
fn a_session_held_for_a_move_shows_signed_out_and_is_released_with_the_account() {
    let world = World::new(true);
    world.running();
    let mark = |token: &str| crate::held_moves::Mark {
        token: token.into(),
        claim: "claim".into(),
        target: id(9).to_string(),
        conversation: "held".into(),
        account: id(1).to_string(),
        source: id(2).to_string(),
        queue: vec![json!({"message": "next"})],
        left: None,
        deleted: false,
        extra: Default::default(),
    };
    // The account has no record of the first, and does not answer for the
    // second.
    crate::held_moves::save(&world.home, &mark("released")).unwrap();
    world.here.sign_out().unwrap();
    assert!(world.here.overview().moving.is_empty());
    assert_eq!(
        crate::held_moves::queued(&world.home, "released").unwrap()[0]["message"],
        "next"
    );
    crate::held_moves::save(&world.home, &mark("held")).unwrap();
    assert_eq!(world.here.overview().moving, ["held"]);
    world.here.inner().release_moves_of(&id(7));
    assert_eq!(world.here.overview().moving, ["held"]);
    world.here.inner().release_moves_of(&id(1));
    assert!(world.here.overview().moving.is_empty());
}
