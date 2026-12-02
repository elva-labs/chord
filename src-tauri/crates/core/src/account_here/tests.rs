use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{api_as, Fake, BASE};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::envelope::{seal_record, RecordPlace};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::Record;
use crate::account_store::keychain::MemoryKeychain;
use crate::account_sync::body::{Body, Entry, Stamp};
use crate::account_sync::state::Setup;
use crate::events::testing::Recorder;
use crate::plugins::{Declared, PluginInfo, State as PluginState};
use crate::scratch::Scratch;

const T0: u64 = 1_764_316_800_000;

/// A clock the test moves.
struct Clock(AtomicU64);

impl Clock {
    fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Time for Clock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Waits for `holds`, failing the test after half a minute.
fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..3_000 {
        if holds() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("never {what}");
}

/// A machine signed in as device 2 over a fake account, with the service
/// connected to it.
struct World {
    home: Scratch,
    store: AccountStore,
    server: Server,
    fake: Fake,
    keys: EpochKeys,
    aspk: crate::account_crypto::wire::Key,
    settings: Arc<settings::Store>,
    sink: Arc<Recorder>,
    clock: Arc<Clock>,
    here: AccountHere,
}

impl World {
    /// With the account's keys held when `keys` says so.
    fn new(keys: bool) -> Self {
        let home = Scratch::new("account-here");
        let store = AccountStore::new(MemoryKeychain::default(), &home);
        store.enter(&id(1)).unwrap();
        let key = AccountKey::generate();
        let aspk = key.derive(&id(1)).aspk();
        let epoch_keys = EpochKeys::first();
        let held = epoch_keys.clone();
        store
            .update(&id(1), |record| {
                if keys {
                    record.set_key(key);
                    record.set_chain(ChainEnd { epoch: 1, aspk }, held)?;
                    record.set_device(id(2), DeviceKeys::generate());
                }
                record.set_tokens(tokens(2));
                record.set_profile(Profile {
                    login: Some("ada".into()),
                    picture: Some("https://example.com/ada.png".into()),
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
        here.connect(store.clone(), Arc::new(fake.clone()), BASE)
            .unwrap();
        World {
            home,
            store,
            server,
            fake,
            keys: epoch_keys,
            aspk,
            settings,
            sink,
            clock,
            here,
        }
    }

    fn running(&self) {
        self.here.inner().resume().unwrap();
        until("running", || self.here.overview().sync == SyncView::Running);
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
        Folder::new(&self.home, &id(1)).peek().unwrap()
    }

    /// A `look` record as device 3 wrote it, on the account.
    fn look_elsewhere(&self, palette: &str) {
        let mut body = Body::default();
        body.fields.insert(
            "palette".into(),
            Entry::new(json!(palette), Stamp::new(T0 - 1_000, 0), id(3)),
        );
        let place = RecordPlace {
            account: &id(1),
            kind: "look",
            id: "main",
            version: 1,
            schema: 1,
        };
        let sealed = seal_record(&self.keys, &place, &body.to_json()).unwrap();
        self.server.state().put_raw(Record {
            kind: "look".into(),
            id: "main".into(),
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
        self.sink
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == ACCOUNT_CHANGED)
            .map(|(_, payload)| payload.clone())
            .collect()
    }
}

fn plugin(name: &str, enabled: bool) -> PluginInfo {
    PluginInfo {
        declared: Declared::listed(name, ""),
        enabled,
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
        AccountStore::new(MemoryKeychain::default(), &home),
        Arc::new(Fake::default()),
        BASE,
    )
    .unwrap();
    here.inner().resume().unwrap();
    let overview = here.overview();
    assert_eq!(overview, Overview::signed_out(false));
    assert_eq!(
        serde_json::to_value(&overview).unwrap(),
        json!({
            "signedIn": false, "signingIn": false, "login": null, "picture": null,
            "keys": "unknown", "signInRanOut": false, "sync": {"state": "off"},
            "lastSynced": null, "newerKinds": [], "styleTooLarge": false,
            "newKeysWanted": null, "waiting": [], "met": [], "offeredPlugins": [],
            "switches": {"look": true, "agentsAndPreferences": true}
        })
    );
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
fn a_machine_without_the_keys_is_not_set_up_here() {
    let world = World::new(false);
    world.here.inner().resume().unwrap();
    let overview = world.here.overview();
    assert_eq!(overview.keys, KeysHere::None, "the account has none yet");
    assert_eq!(overview.sync, SyncView::Off);
    assert!(world.here.inner().runner().is_none());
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
    assert_eq!(world.here.overview(), Overview::signed_out(false));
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
    until("the new keys asked for", || {
        world.here.overview().new_keys_wanted == Some(2)
    });
    assert!(matches!(
        world.here.overview().sync,
        SyncView::Waiting {
            reason: Reason::NewKeys,
            ..
        }
    ));
    assert!(world
        .server
        .state()
        .calls
        .iter()
        .any(|(_, path)| path == "account/keys"));
    let next = world.keys.next();
    world
        .store
        .update(&id(1), |record| {
            record.set_chain(
                ChainEnd {
                    epoch: 2,
                    aspk: world.aspk,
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
fn a_switch_turned_off_shows_and_a_change_waiting_that_went_answers_the_overview() {
    let world = World::new(true);
    world.running();
    let overview = world.here.switch(SyncPart::Look, false).unwrap();
    assert_eq!(
        overview.switches,
        Switches {
            look: false,
            agents_and_preferences: true
        }
    );
    let after = world.here.decline("agent", "gone", "digest").unwrap();
    assert!(after.waiting.is_empty());
    let after = world.here.approve("agent", "gone", "digest").unwrap();
    assert!(after.waiting.is_empty());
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
    assert_eq!(world.settings.listening(), 0);
}
