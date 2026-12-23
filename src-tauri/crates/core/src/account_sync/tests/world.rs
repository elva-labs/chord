//! Machines signed in to one account over one fake server.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{api_as, Fake};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::envelope::{seal_record, RecordPlace};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::Record;
use crate::account_store::{keychain::MemoryKeychain, AccountStore};
use crate::account_sync::body::{Body, Entry, Stamp};
use crate::account_sync::state::State;
use crate::account_sync::{Engine, Local, Plugin};
use crate::events::testing::Recorder;
use crate::scratch::Scratch;
use crate::settings::{self, Settings};

/// A moment to start every test's time from, in milliseconds.
pub(super) const T0: u64 = 1_764_316_800_000;

pub(super) struct World {
    pub fake: Fake,
    pub server: Server,
    key: [u8; 16],
    keys: Mutex<EpochKeys>,
}

pub(super) struct Machine {
    pub device: u8,
    pub home: Scratch,
    pub store: AccountStore,
    pub settings: Arc<settings::Store>,
    pub local: Arc<TestLocal>,
    pub engine: Engine,
}

/// A machine's settings store, with plugins installed when a test gives
/// it some.
pub(super) struct TestLocal {
    pub settings: Arc<settings::Store>,
    pub plugins: Mutex<Option<Vec<Plugin>>>,
    /// A style sheet the user saves while the next change is laid, after
    /// the engine read the sheet and before it lays one.
    pub saved_meanwhile: Mutex<Option<String>>,
    /// Whether the next settings change fails, as when the file cannot be
    /// written.
    pub refuse_next: Mutex<bool>,
    /// The home whose harness manifests sync, when a test gives one.
    pub harnesses: Mutex<Option<std::path::PathBuf>>,
    /// What each read of the feed said of messages.
    pub mail: Mutex<Vec<bool>>,
}

impl Local for TestLocal {
    fn feed_read(&self, mail: bool) {
        self.mail.lock().unwrap().push(mail);
    }

    fn registry(&self) -> std::sync::Arc<crate::adapter::Registry> {
        self.settings.registry()
    }
    fn read(&self) -> settings::Stored {
        self.settings.load()
    }

    fn update(
        &self,
        change: &mut dyn FnMut(&Settings, bool) -> Result<Value, String>,
    ) -> Result<Settings, String> {
        if std::mem::take(&mut *self.refuse_next.lock().unwrap()) {
            return Err("the settings file cannot be written".into());
        }
        if let Some(css) = self.saved_meanwhile.lock().unwrap().take() {
            self.settings.set_styles(&css)?;
        }
        self.settings.update(change)
    }

    fn style(&self) -> Result<String, String> {
        Local::style(&*self.settings)
    }

    fn set_style(&self, css: &str) -> Result<(), String> {
        Local::set_style(&*self.settings, css)
    }

    fn plugins(&self) -> Option<Vec<Plugin>> {
        self.plugins.lock().unwrap().clone()
    }

    fn set_plugin(&self, id: &str, on: bool) -> Result<(), String> {
        let mut plugins = self.plugins.lock().unwrap();
        let plugin = plugins
            .iter_mut()
            .flatten()
            .find(|plugin| plugin.id == id)
            .ok_or("no such plugin")?;
        plugin.on = on;
        Ok(())
    }

    fn harnesses(&self) -> Option<crate::account_sync::items::Harnesses> {
        let home = self.harnesses.lock().unwrap().clone()?;
        crate::manifest_sync::read(&home)
    }

    fn set_harness(&self, id: &str, text: Option<&str>, was: Option<&str>) -> Result<(), String> {
        let home = self.harnesses.lock().unwrap().clone().ok_or("not synced")?;
        crate::manifest_sync::write(&home, id, text, was)
    }
}

impl World {
    pub fn new() -> Self {
        let fake = Fake::default();
        let server = Server::default();
        server.serve(&fake);
        let key = *AccountKey::generate().as_bytes();
        World {
            fake,
            server,
            key,
            keys: Mutex::new(EpochKeys::first()),
        }
    }

    /// The account's epoch keys; records are sealed under the latest.
    pub fn epoch_keys(&self) -> EpochKeys {
        self.keys.lock().unwrap().clone()
    }

    /// Computes the keyed project record id over an unchecked raw remote string
    /// (for testing rejection of invalid/credential-bearing incoming records
    /// whose id still matches the account key's HMAC).
    pub fn raw_project_id(&self, raw_remote: &str) -> String {
        use hmac::{Hmac, KeyInit, Mac};
        use sha2::Sha256;

        let mut prk = [0u8; 32];
        hkdf::Hkdf::<Sha256>::new(Some(id(1).as_bytes()), &self.key)
            .expand(b"chord project id v1", &mut prk)
            .unwrap();
        let mut hash_input = Vec::with_capacity(5 + raw_remote.len());
        hash_input.extend_from_slice(&(raw_remote.len() as u32).to_be_bytes());
        hash_input.extend_from_slice(raw_remote.as_bytes());
        hash_input.push(0);
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&prk).unwrap();
        mac.update(&hash_input);
        let digest = mac.finalize().into_bytes();
        digest[..16].iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Gives the account the keys of a new epoch, as a rotation does,
    /// which no machine holds until it [`learns`](Self::learn) them.
    pub fn rotate(&self) {
        let mut keys = self.keys.lock().unwrap();
        *keys = keys.next();
    }

    /// Gives `machine` the account's keys as they are now.
    pub fn learn(&self, machine: &Machine) {
        let mut key_bytes = self.key;
        let key = AccountKey::from_bytes(&mut key_bytes);
        let aspk = key.derive(&id(1)).aspk();
        let keys = self.epoch_keys();
        let epoch = keys.latest().epoch();
        machine
            .store
            .update(&id(1), |record| {
                record.set_chain(ChainEnd { epoch, aspk }, keys)
            })
            .unwrap();
    }

    /// A machine signed in as device `device`, with the account's keys.
    pub fn machine(&self, device: u8) -> Machine {
        self.machine_with_keychain(device, MemoryKeychain::default())
    }

    pub fn machine_with_keychain(&self, device: u8, keychain: MemoryKeychain) -> Machine {
        let home = Scratch::new(&format!("account-sync-{device}"));
        let store = AccountStore::new(keychain, &crate::home::dir(&home));
        store.enter(&id(1)).unwrap();
        let mut key_bytes = self.key;
        let key = AccountKey::from_bytes(&mut key_bytes);
        let aspk = key.derive(&id(1)).aspk();
        let keys = self.epoch_keys();
        let epoch = keys.latest().epoch();
        store
            .update(&id(1), |record| {
                record.set_key(key);
                record.set_chain(ChainEnd { epoch, aspk }, keys)?;
                record.set_device(id(device), DeviceKeys::generate());
                record.set_tokens(tokens(device));
                Ok(())
            })
            .unwrap();
        let settings = Arc::new(settings::Store::new(&home, Arc::new(Recorder::default())));
        let local = Arc::new(TestLocal {
            settings: settings.clone(),
            plugins: Mutex::new(None),
            saved_meanwhile: Mutex::new(None),
            refuse_next: Mutex::new(false),
            harnesses: Mutex::new(None),
            mail: Mutex::default(),
        });
        let engine = self.engine_over(&home, &store, local.clone(), device);
        Machine {
            device,
            home,
            store,
            settings,
            local,
            engine,
        }
    }

    /// Another engine over the same machine, as after a restart or beside
    /// the first in one process.
    pub fn engine(
        &self,
        home: &Scratch,
        store: &AccountStore,
        settings: &Arc<settings::Store>,
        device: u8,
    ) -> Engine {
        Engine::new(
            home,
            id(1),
            store.clone(),
            Arc::new(api_as(&self.fake, device)),
            settings.clone(),
        )
    }

    /// An engine over a machine's own local, as after a restart.
    pub fn engine_over(
        &self,
        home: &Scratch,
        store: &AccountStore,
        local: Arc<TestLocal>,
        device: u8,
    ) -> Engine {
        Engine::new(
            home,
            id(1),
            store.clone(),
            Arc::new(api_as(&self.fake, device)),
            local,
        )
    }

    /// The record of `kind` and `record_id` the server holds, if any.
    pub fn named(&self, kind: &str, record_id: &str) -> Option<Record> {
        self.server
            .state()
            .records
            .get(&(kind.to_string(), record_id.to_string()))
            .cloned()
    }

    /// The fields of the live record of `kind` and `record_id`, opened.
    pub fn held_named(&self, kind: &str, record_id: &str) -> Option<Body> {
        let record = self.named(kind, record_id)?;
        let body = record.body.filter(|_| !record.deleted)?;
        let place = RecordPlace {
            account: &id(1),
            kind,
            id: record_id,
            version: record.version,
            schema: record.schema,
        };
        let json = crate::account_crypto::envelope::open_record(
            &self.epoch_keys(),
            &place,
            body.as_slice(),
        )
        .unwrap();
        Some(Body::read(&json).unwrap())
    }

    /// The live records of `kind` the server holds, by id.
    pub fn live(&self, kind: &str) -> Vec<String> {
        self.server
            .state()
            .records
            .values()
            .filter(|record| record.kind == kind && !record.deleted)
            .map(|record| record.id.clone())
            .collect()
    }

    /// A record as a machine at `device` would write it, sealed for its
    /// place, with `fields` as `(name, value, time)`.
    pub fn record(
        &self,
        kind: &str,
        record_id: &str,
        version: u64,
        device: u8,
        fields: &[(&str, Value, Stamp)],
    ) -> Record {
        let mut body = Body::default();
        for (name, value, stamp) in fields {
            body.fields.insert(
                name.to_string(),
                Entry::new(value.clone(), *stamp, id(device)),
            );
        }
        self.sealed(kind, record_id, version, device, &body.to_json())
    }

    /// A record holding `json`, sealed for its place.
    pub fn sealed(
        &self,
        kind: &str,
        record_id: &str,
        version: u64,
        device: u8,
        json: &[u8],
    ) -> Record {
        let place = RecordPlace {
            account: &id(1),
            kind,
            id: record_id,
            version,
            schema: 1,
        };
        let body = seal_record(&self.epoch_keys(), &place, json).unwrap();
        Record {
            kind: kind.into(),
            id: record_id.into(),
            version,
            schema: 1,
            updated: 0,
            updated_by: id(device),
            chord_version: String::new(),
            size: body.len() as u64,
            deleted: false,
            body: Some(body.into()),
        }
    }

    /// The fields of the record the server holds, opened.
    pub fn held(&self, kind: &str) -> Body {
        let record = self.server.state().records[&(kind.to_string(), "main".to_string())].clone();
        let place = RecordPlace {
            account: &id(1),
            kind,
            id: "main",
            version: record.version,
            schema: record.schema,
        };
        let json = crate::account_crypto::envelope::open_record(
            &self.epoch_keys(),
            &place,
            record.body.unwrap().as_slice(),
        )
        .unwrap();
        Body::read(&json).unwrap()
    }

    pub fn version(&self, kind: &str) -> u64 {
        self.server
            .state()
            .records
            .get(&(kind.to_string(), "main".to_string()))
            .map_or(0, |record| record.version)
    }

    /// How many writes of records the server has had.
    pub fn puts(&self) -> usize {
        self.server
            .state()
            .calls
            .iter()
            .filter(|(method, path)| {
                *method == crate::account_signin::http::Method::Put && path.starts_with("records/")
            })
            .count()
    }
}

impl Machine {
    /// The same machine with a new engine, as after a restart.
    pub fn restarted(self, world: &World) -> Self {
        let engine = world.engine_over(&self.home, &self.store, self.local.clone(), self.device);
        Machine { engine, ..self }
    }

    /// The record id of the thing of `kind` called `name`.
    pub fn id_of(&self, kind: &str, name: &str) -> String {
        self.engine.record_id(kind, name).unwrap().unwrap()
    }

    /// Changes the settings, stamps and writes the change.
    pub fn send(&self, change: Value, now: u64) {
        self.change(change, now);
        self.engine.flush(now + 5_000, false).unwrap();
    }

    pub fn settings(&self) -> Settings {
        self.settings.load().settings
    }

    pub fn set(&self, change: Value) {
        self.settings.set(&change).unwrap();
    }

    /// Changes a setting without telling the engine.
    pub fn change_unstamped(&self, change: Value) {
        self.set(change);
    }

    /// Changes a setting and stamps it.
    pub fn change(&self, change: Value, now: u64) {
        self.set(change);
        assert!(self.engine.note_local(now).unwrap(), "a change was stamped");
    }

    pub fn state(&self) -> State {
        State::clone(&self.engine.folder().peek().unwrap())
    }

    /// Sets the machine up as the first or as one whose values match.
    pub fn started(self, now: u64) -> Self {
        assert_eq!(
            self.engine.start(now).unwrap(),
            crate::account_sync::Started::Ready
        );
        self
    }
}

pub(super) fn palette(machine: &Machine) -> String {
    machine.settings().palette
}

pub(super) fn stamp(ms: u64) -> Stamp {
    Stamp::new(ms, 0)
}

pub(super) fn value_of(body: &Body, field: &str) -> Value {
    body.fields
        .get(field)
        .map_or(json!("absent"), |entry| entry.value.clone())
}
