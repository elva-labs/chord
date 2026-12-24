use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::show::{key_kept, key_to_show};
use super::*;
use crate::account_api::fake::{self, Fake, Scripted, Sent, Tokens};
use crate::account_crypto::device::verify_certificate;
use crate::account_crypto::envelope::open_label;
use crate::account_crypto::wire::{Device, ErrorBody, ErrorCode};
use crate::account_signin::http::{Failure, Method};
use crate::account_store::keychain::MemoryKeychain;

const ACCOUNT: Id = crate::account_crypto::wire::Fixed([1; 16]);
const NAME: &str = "Mac mini";

fn this_device(id: u8) -> ThisDevice<'static> {
    ThisDevice {
        id: Id::from([id; 16]),
        name: NAME,
        platform: Platform::Macos,
    }
}

/// What the account holds, and how the next key request goes.
#[derive(Default)]
struct Account {
    keys: Option<AccountKeys>,
    registered: Vec<RegisterDevice>,
    /// No answer to reads.
    down: bool,
    /// The next `PUT /v1/account/keys` never arrives.
    drop_next_put: bool,
    /// The next `PUT /v1/account/keys` is applied and its answer lost.
    lose_next_answer: bool,
    /// Keys another machine puts first, just before the next request.
    rival_first: Option<AccountKeys>,
    /// Runs when a request to put keys arrives.
    on_put: Option<Box<dyn FnMut() + Send>>,
    /// The device id the answer to a request names, in place of the one
    /// registered.
    answer_device: Option<Id>,
}

fn json(status: u16, body: &impl serde::Serialize) -> Scripted {
    Ok((status, serde_json::to_vec(body).unwrap()))
}

fn unreachable() -> Scripted {
    Err(Failure("connection reset".into()))
}

impl Account {
    fn answer(&mut self, sent: &Sent) -> Scripted {
        match (sent.method, sent.path()) {
            (Method::Get, "/v1/account/keys") if self.down => unreachable(),
            (Method::Get, "/v1/account/keys") => match &self.keys {
                Some(keys) => json(200, keys),
                None => json(404, &ErrorBody::new(ErrorCode::NoKeys, "")),
            },
            (Method::Put, "/v1/account/keys") => {
                if let Some(on_put) = &mut self.on_put {
                    on_put();
                }
                if std::mem::take(&mut self.drop_next_put) {
                    return unreachable();
                }
                if let Some(rival) = self.rival_first.take() {
                    self.keys = Some(rival);
                }
                if self.keys.is_some() {
                    return json(409, &ErrorBody::new(ErrorCode::KeysExist, ""));
                }
                let create: CreateKeys =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                self.keys = Some(AccountKeys {
                    aspk: create.aspk,
                    keyring: create.keyring,
                    rotations: Vec::new(),
                });
                let registration = create.device;
                self.registered.push(registration.clone());
                if std::mem::take(&mut self.lose_next_answer) {
                    return unreachable();
                }
                json(
                    201,
                    &Device {
                        id: self
                            .answer_device
                            .unwrap_or(registration.certificate.device_id),
                        certificate: registration.certificate,
                        platform: registration.platform,
                        chord_version: registration.chord_version,
                        label: registration.label,
                        registered: 0,
                        last_seen: 0,
                        current: true,
                        added_by: None,
                        collects_messages: false,
                        collects_parts: false,
                    },
                )
            }
            _ => json(404, &ErrorBody::new(ErrorCode::NotFound, "")),
        }
    }
}

/// A home directory for one test, removed when it ends.
struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One machine, its keychain and the account's server.
struct World {
    home: Home,
    keychain: MemoryKeychain,
    store: AccountStore,
    server: Arc<Mutex<Account>>,
    fake: Fake,
    api: Api,
}

impl World {
    fn new() -> Self {
        Self::with_limit(usize::MAX)
    }

    fn with_limit(limit: usize) -> Self {
        let home = Home(std::env::temp_dir().join(format!("chord-keys-{}", uuid::Uuid::new_v4())));
        let keychain = MemoryKeychain::with_limit(limit);
        let store = AccountStore::new(keychain.clone(), &home.0);
        store.enter(&ACCOUNT).unwrap();
        let server = Arc::new(Mutex::new(Account::default()));
        let fake = Fake::default();
        let serving = server.clone();
        fake.serve(move |sent| serving.lock().unwrap().answer(sent));
        let api = fake::api(&fake, &Tokens::default());
        World {
            home,
            keychain,
            store,
            server,
            fake,
            api,
        }
    }

    /// A store over the same keychain, as after a restart.
    fn restart(&mut self) {
        self.store = AccountStore::new(self.keychain.clone(), &self.home.0);
    }

    fn server(&self) -> std::sync::MutexGuard<'_, Account> {
        self.server.lock().unwrap()
    }

    fn set_up(&self) -> Result<Keys, Error> {
        set_up(&self.api, &self.store, &ACCOUNT, &this_device(7))
    }

    fn ask(&self) -> Result<Keys, Error> {
        ask(&self.api, &self.store, &ACCOUNT)
    }

    fn record(&self) -> crate::account_store::Account {
        self.store.account(&ACCOUNT).unwrap().unwrap()
    }

    fn pending_key(&self) -> [u8; 16] {
        *self
            .record()
            .pending_keys()
            .expect("pending keys")
            .key
            .as_bytes()
    }

    /// The requests sent, as method and path.
    fn calls(&self) -> Vec<(Method, String)> {
        self.fake
            .sent()
            .iter()
            .map(|sent| (sent.method, sent.path().to_string()))
            .collect()
    }

    fn call_count(&self) -> usize {
        self.fake.sent().len()
    }

    /// Whether any keychain item holds these bytes.
    fn keychain_holds(&self, bytes: &[u8]) -> bool {
        self.keychain
            .items()
            .values()
            .any(|value| value.windows(bytes.len()).any(|w| w == bytes))
    }
}

fn get() -> (Method, String) {
    (Method::Get, "/v1/account/keys".into())
}

fn put() -> (Method, String) {
    (Method::Put, "/v1/account/keys".into())
}

/// Keys another machine made for the account.
fn rival_keys() -> AccountKeys {
    let key = AccountKey::generate();
    let secrets = key.derive(&ACCOUNT);
    AccountKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, &ACCOUNT, &EpochKeys::first()),
        rotations: Vec::new(),
    }
}

fn aspk_of(key: &[u8; 16]) -> crate::account_crypto::wire::SigningPublicKey {
    AccountKey::from_bytes(&mut key.clone())
        .derive(&ACCOUNT)
        .aspk()
}

#[test]
fn the_first_machine_makes_the_keys_and_keeps_them() {
    for limit in [usize::MAX, 128] {
        let world = World::with_limit(limit);
        assert_eq!(world.set_up().unwrap(), Keys::Made);
        assert_eq!(world.calls(), [get(), put()]);

        let record = world.record();
        let key = record.key().expect("the account key is kept");
        let secrets = key.derive(&ACCOUNT);
        let server = world.server();
        let held = server.keys.as_ref().unwrap();
        assert_eq!(held.aspk, secrets.aspk());

        // The keyring the account holds opens to the epoch key kept here.
        let opened = keyring::open(&secrets.kek, &ACCOUNT, &held.keyring, 0).unwrap();
        assert_eq!(opened.latest().epoch(), 1);
        let kept = record.epoch_keys().unwrap();
        assert_eq!(kept.latest().as_bytes(), opened.latest().as_bytes());
        assert_eq!(
            record.trusted(),
            Some(&ChainEnd {
                epoch: 1,
                aspk: secrets.aspk()
            })
        );
        assert_eq!(record.highest_seen(), 1);

        // The device registered is this one, with the keys kept here.
        let device = this_device(7).id;
        assert_eq!(record.device(), Some(&device));
        let registration = &server.registered[0];
        let certificate = &registration.certificate;
        verify_certificate(&held.aspk, &ACCOUNT, &device, certificate).unwrap();
        let device_keys = record.device_keys().unwrap();
        assert_eq!(certificate.dsk, device_keys.dsk_public());
        assert_eq!(certificate.dxk, device_keys.dxk_public());
        assert_eq!(registration.platform, Platform::Macos);
        assert_eq!(registration.chord_version, CHORD_VERSION);
        let label = open_label(kept, &ACCOUNT, &device, registration.label.as_slice()).unwrap();
        assert_eq!(label, NAME);

        assert!(record.pending_keys().is_none());
        assert!(record.key_unshown());
    }
}

#[test]
fn asking_tells_the_answers_apart() {
    let world = World::new();
    assert_eq!(world.ask().unwrap(), Keys::None);
    world.set_up().unwrap();
    assert_eq!(world.ask().unwrap(), Keys::Held);
    assert_eq!(world.set_up().unwrap(), Keys::Held);
    assert_eq!(world.calls().iter().filter(|c| **c == put()).count(), 1);

    let other = World::new();
    let rival = rival_keys();
    other.server().keys = Some(rival.clone());
    assert_eq!(other.ask().unwrap(), Keys::NotHeld(Box::new(rival.clone())));
    assert_eq!(other.set_up().unwrap(), Keys::NotHeld(Box::new(rival)));
    assert!(!other.calls().contains(&put()));
    assert!(other.record().key().is_none());
}

#[test]
fn a_machine_that_held_a_key_and_finds_none_is_told_apart() {
    let world = World::new();
    world.set_up().unwrap();
    world.server().keys = None;
    let before = world.call_count();
    assert_eq!(world.ask().unwrap(), Keys::Gone);
    assert_eq!(world.set_up().unwrap(), Keys::Gone);
    assert!(!world.calls()[before..].contains(&put()));
}

#[test]
fn keys_another_machine_put_first_leave_nothing_here() {
    for limit in [usize::MAX, 128] {
        let world = World::with_limit(limit);
        let rival = rival_keys();
        let made = Arc::new(Mutex::new(None));
        {
            let mut server = world.server();
            server.rival_first = Some(rival.clone());
            let (store, made) = (world.store.clone(), made.clone());
            server.on_put = Some(Box::new(move || {
                let record = store.account(&ACCOUNT).unwrap().unwrap();
                *made.lock().unwrap() = Some(*record.pending_keys().unwrap().key.as_bytes());
            }));
        }
        assert_eq!(world.set_up().unwrap(), Keys::NotHeld(Box::new(rival)));
        assert_eq!(world.calls(), [get(), put(), get()]);

        let made = made
            .lock()
            .unwrap()
            .expect("the keys were pending when sent");
        let record = world.record();
        assert!(record.key().is_none());
        assert!(record.pending_keys().is_none());
        assert!(record.device_keys().is_none());
        assert!(record.epoch_keys().is_none());
        assert!(!record.key_unshown());
        assert!(!world.keychain_holds(&made));
        assert_eq!(key_to_show(&world.store, &ACCOUNT).unwrap(), None);
    }
}

#[test]
fn a_crash_before_the_request_sends_the_same_keys_at_the_next_run() {
    let mut world = World::new();
    // The keys are saved and the process stops before anything is sent.
    prepare(&world.store, &ACCOUNT, &this_device(7))
        .unwrap()
        .unwrap();
    let made = world.pending_key();
    assert!(world.server().keys.is_none());

    world.restart();
    assert_eq!(world.set_up().unwrap(), Keys::Made);
    assert_eq!(world.record().key().unwrap().as_bytes(), &made);
    assert_eq!(world.server().keys.as_ref().unwrap().aspk, aspk_of(&made));
}

#[test]
fn a_request_that_never_arrived_is_sent_again() {
    let mut world = World::new();
    world.server().drop_next_put = true;
    let error = world.set_up().unwrap_err();
    assert!(
        matches!(error, Error::Api(api::Error::Unreachable(_))),
        "{error:?}"
    );
    let made = world.pending_key();
    assert!(world.server().keys.is_none());
    assert!(world.record().key().is_none());

    world.restart();
    assert_eq!(world.set_up().unwrap(), Keys::Made);
    assert_eq!(world.calls(), [get(), put(), get(), put()]);
    assert_eq!(world.record().key().unwrap().as_bytes(), &made);
}

#[test]
fn a_request_applied_with_its_answer_lost_is_taken_as_made() {
    let mut world = World::new();
    world.server().lose_next_answer = true;
    assert!(world.set_up().is_err());

    // The account holds keys, and their account key is in the keychain.
    let made = world.pending_key();
    assert_eq!(world.server().keys.as_ref().unwrap().aspk, aspk_of(&made));
    assert!(world.record().key().is_none());
    assert_eq!(key_to_show(&world.store, &ACCOUNT).unwrap(), None);

    // A retry whose read fails changes nothing.
    world.server().down = true;
    world.restart();
    assert!(world.set_up().is_err());
    assert_eq!(world.pending_key(), made);

    world.server().down = false;
    assert_eq!(world.set_up().unwrap(), Keys::Made);
    assert_eq!(world.calls().iter().filter(|c| **c == put()).count(), 1);
    let record = world.record();
    assert_eq!(record.key().unwrap().as_bytes(), &made);
    assert_eq!(record.device(), Some(&this_device(7).id));
    assert!(record.pending_keys().is_none());
    assert!(key_to_show(&world.store, &ACCOUNT).unwrap().is_some());
}

#[test]
fn an_answer_the_keychain_could_not_keep_is_settled_by_the_next_run() {
    let mut world = World::new();
    let keychain = world.keychain.clone();
    world.server().on_put = Some(Box::new(move || keychain.stop_after(Some(0))));
    let error = world.set_up().unwrap_err();
    assert!(matches!(error, Error::Store(_)), "{error:?}");
    world.keychain.stop_after(None);
    world.server().on_put = None;
    let made = world.pending_key();

    world.restart();
    assert_eq!(world.set_up().unwrap(), Keys::Made);
    assert_eq!(world.calls(), [get(), put(), get()]);
    assert_eq!(world.record().key().unwrap().as_bytes(), &made);
}

#[test]
fn a_keychain_that_fails_before_the_request_sends_nothing() {
    let world = World::new();
    world.keychain.stop_after(Some(0));
    let error = world.set_up().unwrap_err();
    assert!(matches!(error, Error::Store(_)), "{error:?}");
    assert_eq!(world.calls(), [get()]);
    assert!(world.server().keys.is_none());
}

#[test]
fn a_retry_under_a_new_device_id_registers_that_one() {
    let mut world = World::new();
    world.server().drop_next_put = true;
    assert!(world.set_up().is_err());
    let made = world.pending_key();

    world.restart();
    let again = set_up(&world.api, &world.store, &ACCOUNT, &this_device(8)).unwrap();
    assert_eq!(again, Keys::Made);
    let record = world.record();
    assert_eq!(record.key().unwrap().as_bytes(), &made);
    assert_eq!(record.device(), Some(&this_device(8).id));
    let server = world.server();
    let certificate = &server.registered[0].certificate;
    assert_eq!(certificate.device_id, this_device(8).id);
}

#[test]
fn two_runs_on_one_machine_send_the_same_keys() {
    let world = World::new();
    let first = prepare(&world.store, &ACCOUNT, &this_device(7))
        .unwrap()
        .unwrap();
    let second = prepare(&world.store, &ACCOUNT, &this_device(7))
        .unwrap()
        .unwrap();
    assert_eq!(first.aspk, second.aspk);
    assert_eq!(first.device.certificate.dsk, second.device.certificate.dsk);
}

#[test]
fn the_key_is_shown_until_the_user_says_it_is_kept() {
    let mut world = World::new();
    world.set_up().unwrap();
    let key = *world.record().key().unwrap().as_bytes();

    let shown = key_to_show(&world.store, &ACCOUNT).unwrap().unwrap();
    assert!(shown.starts_with("CHORD-"));
    assert_eq!(AccountKey::parse(&shown).unwrap().as_bytes(), &key);
    // Asked again, and after a restart, it is still there to show.
    let again = || key_to_show(&world.store, &ACCOUNT).unwrap().unwrap();
    assert_eq!(*again(), *shown);
    world.restart();
    assert_eq!(
        *key_to_show(&world.store, &ACCOUNT).unwrap().unwrap(),
        *shown
    );

    key_kept(&world.store, &ACCOUNT).unwrap();
    assert_eq!(key_to_show(&world.store, &ACCOUNT).unwrap(), None);
    world.restart();
    assert_eq!(key_to_show(&world.store, &ACCOUNT).unwrap(), None);
    key_kept(&world.store, &ACCOUNT).unwrap();
    assert_eq!(world.record().key().unwrap().as_bytes(), &key);
}

#[test]
fn a_key_kept_before_the_mark_existed_is_not_handed_out() {
    let world = World::new();
    world
        .store
        .update(&ACCOUNT, |record| {
            record.set_key(AccountKey::generate());
            Ok(())
        })
        .unwrap();
    assert_eq!(key_to_show(&world.store, &ACCOUNT).unwrap(), None);
}

#[test]
fn errors_say_nothing_of_the_keys() {
    let world = World::new();
    world.server().lose_next_answer = true;
    let error = world.set_up().unwrap_err();
    let made = world.pending_key();
    let text = AccountKey::from_bytes(&mut made.clone()).to_text();
    let shown = format!("{error} {error:?} {:?}", world.record());
    assert!(!shown.contains(&text[6..10]));
    let listed = made
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    assert!(!shown.contains(&listed));
}

#[test]
fn keys_made_under_one_device_id_and_settled_under_another_name_the_first() {
    let mut world = World::new();
    world.server().lose_next_answer = true;
    assert!(world.set_up().is_err());

    // The machine signs in again, and its tokens carry another device id.
    world.restart();
    let again = set_up(&world.api, &world.store, &ACCOUNT, &this_device(8)).unwrap();
    assert_eq!(again, Keys::Made);
    assert_eq!(world.record().device(), Some(&this_device(7).id));
    assert_eq!(world.server().registered.len(), 1);
    assert_eq!(
        world.server().registered[0].certificate.device_id,
        this_device(7).id
    );
}

#[test]
fn the_answer_names_the_device_kept() {
    let world = World::new();
    // Another run, under another device id, saves the pending keys again
    // while this run's request is on its way.
    let store = world.store.clone();
    world.server().on_put = Some(Box::new(move || {
        prepare(&store, &ACCOUNT, &this_device(9)).unwrap().unwrap();
    }));
    assert_eq!(world.set_up().unwrap(), Keys::Made);
    assert_eq!(world.record().device(), Some(&this_device(7).id));
}

#[test]
fn an_answer_for_another_device_is_refused() {
    let world = World::new();
    world.server().answer_device = Some(this_device(9).id);
    let error = world.set_up().unwrap_err();
    assert!(
        matches!(error, Error::Api(api::Error::Invalid(_))),
        "{error:?}"
    );
    // The keys stay pending, and the next run settles them.
    assert!(world.record().pending_keys().is_some());
    world.server().answer_device = None;
    assert_eq!(world.set_up().unwrap(), Keys::Made);
}

#[test]
fn two_set_ups_at_once_send_one_set_of_keys() {
    for _ in 0..8 {
        let world = World::new();
        let answers = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..2)
                .map(|_| {
                    let store = AccountStore::new(world.keychain.clone(), &world.home.0);
                    let api = fake::api(&world.fake, &Tokens::default());
                    scope.spawn(move || set_up(&api, &store, &ACCOUNT, &this_device(7)).unwrap())
                })
                .collect();
            runs.into_iter()
                .map(|run| run.join().unwrap())
                .collect::<Vec<_>>()
        });
        for answer in &answers {
            assert!(matches!(answer, Keys::Made | Keys::Held), "{answers:?}");
        }
        assert!(answers.contains(&Keys::Made), "{answers:?}");
        let server = world.server();
        assert_eq!(server.registered.len(), 1);
        let record = world.record();
        let key = record.key().unwrap();
        assert_eq!(
            key.derive(&ACCOUNT).aspk(),
            server.keys.as_ref().unwrap().aspk
        );
        assert!(record.pending_keys().is_none());
        assert!(record.key_unshown());
    }
}

#[test]
fn a_device_s_debug_leaves_out_its_name() {
    let shown = format!("{:?}", this_device(7));
    assert!(!shown.contains(NAME), "{shown}");
}
