use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::account_api::fake::clock::FakeClock;
use crate::account_api::fake::machine::id;
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{Fake, BASE};
use crate::account_crypto::device::{certify, verify_certificate, DeviceKeys};
use crate::account_crypto::envelope::seal_label;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::{AccountKeys, Bytes, Device};
use crate::account_join::approve::approve;
use crate::account_store::keychain::MemoryKeychain;
use crate::scratch::Scratch;

const NAME: &str = "build-box";

/// What the person sees and types, as a test scripts it. Clones share it.
#[derive(Clone, Default)]
struct Scripted {
    said: Arc<Mutex<Vec<String>>>,
    answers: Arc<Mutex<VecDeque<bool>>>,
    secrets: Arc<Mutex<VecDeque<String>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Scripted {
    fn answering(answers: &[bool]) -> Self {
        let scripted = Self::default();
        scripted.answers.lock().unwrap().extend(answers);
        scripted
    }

    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    /// The six-digit pairing code it was shown, once it has been.
    fn pairing_code(&self) -> Option<String> {
        self.said().iter().rev().find_map(|line| {
            let line = line.trim();
            let digits = line.replace(' ', "");
            (line.len() == 7 && digits.len() == 6 && digits.chars().all(|c| c.is_ascii_digit()))
                .then(|| line.to_string())
        })
    }
}

impl Terminal for Scripted {
    fn say(&mut self, line: &str) {
        self.said.lock().unwrap().push(line.to_string());
    }

    fn confirm(&mut self, question: &str) -> bool {
        self.asked.lock().unwrap().push(question.to_string());
        self.answers.lock().unwrap().pop_front().unwrap_or(false)
    }

    fn secret(&mut self, prompt: &str) -> Result<Zeroizing<String>, Error> {
        self.asked.lock().unwrap().push(prompt.to_string());
        let secret = self.secrets.lock().unwrap().pop_front();
        secret
            .map(Zeroizing::new)
            .ok_or_else(|| Error::Terminal("nothing more to read".into()))
    }
}

/// The account on the server, its key, and a machine of it that holds the
/// key and is registered as device 2.
struct World {
    _homes: Vec<Scratch>,
    fake: Fake,
    server: Server,
    key: AccountKey,
    keychain: MemoryKeychain,
    store: AccountStore,
    client: Client,
    holder: Client,
    clock: FakeClock,
}

fn world(with_keys: bool) -> World {
    let fake = Fake::default();
    let server = Server::default();
    server.serve(&fake);
    server.state().now = 1_000;
    let account = id(1);
    let key = AccountKey::generate();
    let secrets = key.derive(&account);
    let epochs = EpochKeys::first();
    let keys = AccountKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, &account, &epochs),
        rotations: Vec::new(),
    };

    let holder_home = Scratch::new("remote-signin-holder");
    let holder_store = AccountStore::new(
        MemoryKeychain::default(),
        &crate::home::dir(holder_home.path()),
    );
    holder_store.enter(&account).unwrap();
    let device_keys = DeviceKeys::generate();
    let certificate = certify(
        &secrets.ask,
        &account,
        &id(2),
        &device_keys.dsk_public(),
        &device_keys.dxk_public(),
        10,
    );
    holder_store
        .update(&account, |r| {
            r.set_key(AccountKey::from_bytes(&mut key.as_bytes().clone()));
            r.set_chain(
                ChainEnd {
                    epoch: 1,
                    aspk: keys.aspk.clone(),
                },
                keyring::open(&secrets.kek, &account, &keys.keyring, 0).unwrap(),
            )?;
            r.set_device(id(2), device_keys);
            r.set_tokens(crate::account_api::fake::machine::tokens(2));
            Ok(())
        })
        .unwrap();
    if with_keys {
        let mut state = server.state();
        state.keys = Some(keys);
        state.devices.insert(
            id(2),
            Device {
                id: id(2),
                certificate,
                platform: Platform::Linux,
                chord_version: "1.0.0".into(),
                label: Bytes::from(seal_label(&epochs, &account, &id(2), "holder")),
                registered: 10,
                last_seen: 10,
                current: false,
                added_by: None,
                collects_messages: false,
                collects_parts: false,
            },
        );
    }
    let holder = Client::new(BASE, fake.clone(), holder_store).unwrap();

    let home = Scratch::new("remote-signin");
    let keychain = MemoryKeychain::default();
    let store = AccountStore::new(keychain.clone(), &crate::home::dir(home.path()));
    let client = Client::remote(BASE, fake.clone(), store.clone()).unwrap();
    World {
        _homes: vec![holder_home, home],
        fake,
        server,
        key,
        keychain,
        store,
        client,
        holder,
        clock: FakeClock::from_system(),
    }
}

impl World {
    fn sign_in(&self, terminal: &Scripted, options: Options) -> Result<Outcome, Error> {
        sign_in(
            &self.client,
            &self.clock,
            &Cancel::new(),
            &mut terminal.clone(),
            options,
            &|_| NAME.to_string(),
        )
    }

    /// Asserts this machine holds the account's key and is registered as
    /// device 9 under the name and platform.
    fn assert_registered(&self) {
        let record = self.store.load().unwrap().expect("in the account");
        assert_eq!(record.key().unwrap().as_bytes(), self.key.as_bytes());
        assert_eq!(record.device(), Some(&id(9)));
        let state = self.server.state();
        let device = state.devices.get(&id(9)).expect("registered");
        let keys = state.keys.as_ref().unwrap();
        verify_certificate(&keys.aspk, &id(1), &id(9), &device.certificate).unwrap();
        assert_eq!(device.platform, account_keys::this_platform());
        let label = crate::account_crypto::envelope::open_label(
            record.epoch_keys().unwrap(),
            &id(1),
            &id(9),
            device.label.as_slice(),
        )
        .unwrap();
        assert_eq!(label.as_str(), NAME);
    }

    fn revoked(&self) -> usize {
        self.fake
            .sent()
            .iter()
            .filter(|sent| sent.path() == "/connect/revoke")
            .count()
    }
}

#[test]
fn a_confirmed_sign_in_pairs_and_ends_registered() {
    let w = world(true);
    let terminal = Scripted::answering(&[true]);
    // The person types the code on the holder once it is shown.
    let (holder, server, shown) = (w.holder.clone(), w.server.clone(), terminal.clone());
    let approved = Arc::new(Mutex::new(false));
    let marked = approved.clone();
    w.clock.on_wait(move |_| {
        let Some(code) = shown.pairing_code() else {
            return;
        };
        if std::mem::replace(&mut *marked.lock().unwrap(), true) {
            return;
        }
        let (pairing, now) = {
            let state = server.state();
            (state.pairings.values().next().cloned().unwrap(), state.now)
        };
        approve(&holder, &pairing, &code, now).unwrap();
    });

    let outcome = w.sign_in(&terminal, Options::default()).unwrap();

    assert_eq!(
        outcome,
        Outcome::Registered {
            account: id(1),
            device: id(9),
            login: Some("ada".into()),
        }
    );
    assert!(*approved.lock().unwrap());
    w.assert_registered();
    let said = terminal.said();
    assert!(said
        .iter()
        .any(|line| line.trim() == format!("{BASE}/machine")));
    assert!(said.iter().any(|line| line.trim() == "BCDF-GHJK"));
    assert!(said
        .iter()
        .any(|line| line.contains("10 minutes") && line.contains("opened yourself")));
    assert!(said
        .iter()
        .any(|line| line.contains("type this code in Chord")));
    assert_eq!(
        terminal.asked.lock().unwrap().as_slice(),
        ["Signed in to the Chord account of GitHub user ada. Is that you? [y/N]"]
    );
    // Five seconds for the device code, then three between pairing reads.
    let waits: Vec<_> = w.clock.waits().iter().map(Duration::as_secs).collect();
    assert_eq!(waits[0], 5);
    assert!(waits.len() >= 2 && waits[1..].iter().all(|wait| *wait == 3));
}

#[test]
fn a_confirmed_sign_in_with_a_typed_key_ends_registered() {
    let w = world(true);
    let terminal = Scripted::answering(&[true]);
    terminal.secrets.lock().unwrap().extend([
        AccountKey::generate().to_text().to_string(),
        w.key.to_text().to_string(),
    ]);

    let outcome = w.sign_in(&terminal, Options { key: true }).unwrap();

    assert!(matches!(outcome, Outcome::Registered { .. }));
    w.assert_registered();
    assert!(w.server.state().pairings.is_empty(), "no pairing started");
    let said = terminal.said();
    assert!(said.iter().any(|line| line.contains("Try again")));
    let asked = terminal.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 3, "{asked:?}");
}

#[test]
fn a_paused_remote_can_finish_setup_without_another_browser_login() {
    let w = world(true);
    let terminal = Scripted::answering(&[true]);
    terminal
        .secrets
        .lock()
        .unwrap()
        .push_back(w.key.to_text().to_string());
    w.sign_in(&terminal, Options { key: true }).unwrap();
    let next = AccountKey::generate();
    let secrets = next.derive(&id(1));
    let epochs = w
        .store
        .load()
        .unwrap()
        .unwrap()
        .epoch_keys()
        .unwrap()
        .next();
    w.server.state().keys = Some(AccountKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, &id(1), &epochs),
        rotations: Vec::new(),
    });
    let (_, api, _) = w.client.account_snapshot().unwrap();
    assert!(matches!(
        account_keys::ask(&api, &w.store, &id(1)),
        Ok(Keys::NotHeld(_))
    ));
    assert!(status(&w.client)
        .unwrap()
        .unwrap()
        .to_string()
        .contains("chord-remote sign-in"));
    let terminal = Scripted::answering(&[]);
    terminal
        .secrets
        .lock()
        .unwrap()
        .push_back(next.to_text().to_string());
    w.sign_in(&terminal, Options { key: true }).unwrap();
    assert!(!status(&w.client).unwrap().unwrap().needs_setup);
    assert_eq!(w.store.load().unwrap().unwrap().trusted().unwrap().epoch, 2);
}

#[test]
fn a_key_typed_wrong_every_time_stops_the_sign_in() {
    let w = world(true);
    let terminal = Scripted::answering(&[true]);
    terminal.secrets.lock().unwrap().extend([
        "not a key".to_string(),
        "still not".into(),
        "nor this".into(),
    ]);

    assert_eq!(
        w.sign_in(&terminal, Options { key: true }),
        Err(Error::WrongKey)
    );
    assert!(!w.server.state().devices.contains_key(&id(9)));
}

#[test]
fn a_sign_in_the_person_does_not_confirm_signs_out_and_keeps_nothing() {
    let w = world(true);
    w.server.state().issuer.login = Some("mallory".into());
    let terminal = Scripted::answering(&[false]);

    let outcome = w.sign_in(&terminal, Options::default()).unwrap();

    assert!(matches!(outcome, Outcome::NotConfirmed(out) if out.revoked));
    assert!(w.store.load().unwrap().is_none());
    assert!(w.store.accounts().unwrap().is_empty());
    assert_eq!(w.revoked(), 1);
    let calls = w.server.state().calls.clone();
    assert!(
        !calls.iter().any(|(_, path)| path == "account/keys"),
        "{calls:?}"
    );
    assert_eq!(
        terminal.asked.lock().unwrap().as_slice(),
        ["Signed in to the Chord account of GitHub user mallory. Is that you? [y/N]"]
    );
}

#[test]
fn an_account_without_keys_signs_out_and_says_to_set_it_up_on_a_computer() {
    let w = world(false);
    let terminal = Scripted::answering(&[true]);

    let outcome = w.sign_in(&terminal, Options::default()).unwrap();

    assert!(matches!(outcome, Outcome::NoKeys(_)));
    assert!(w.store.load().unwrap().is_none());
    assert_eq!(w.revoked(), 1);
    let state = w.server.state();
    assert!(state.keys.is_none(), "no keys made");
    assert!(state.devices.is_empty());
    drop(state);
    assert!(terminal
        .said()
        .iter()
        .any(|line| line.contains("Set it up in Chord on a computer first")));
}

#[test]
fn an_account_reset_since_this_machine_held_its_key_says_it_was_reset() {
    let w = world(false);
    // The key this machine held before the account was reset elsewhere.
    w.store.enter(&id(1)).unwrap();
    w.store
        .update(&id(1), |r| {
            r.set_key(AccountKey::from_bytes(&mut w.key.as_bytes().clone()));
            Ok(())
        })
        .unwrap();
    let terminal = Scripted::answering(&[true]);

    let _ = w.sign_in(&terminal, Options::default());

    let said = terminal.said();
    assert!(
        said.iter()
            .any(|line| line.contains("This account was reset")),
        "{said:?}"
    );
    assert!(
        !said
            .iter()
            .any(|line| line.contains("has not been set up yet")),
        "{said:?}"
    );
}

#[test]
fn status_reads_the_store_and_sign_out_wipes_it() {
    let w = world(true);
    assert_eq!(status(&w.client).unwrap(), None);
    let terminal = Scripted::answering(&[true]);
    terminal
        .secrets
        .lock()
        .unwrap()
        .push_back(w.key.to_text().to_string());
    w.sign_in(&terminal, Options { key: true }).unwrap();

    let sent = w.fake.sent().len();
    let status = status(&w.client).unwrap().expect("in the account");
    assert_eq!(w.fake.sent().len(), sent, "no request for the status");
    assert_eq!(
        status,
        Status {
            account: id(1),
            device: Some(id(9)),
            login: Some("ada".into()),
            signed_in: true,
            registered: true,
            needs_setup: false,
        }
    );
    assert!(status.to_string().contains("signed in and registered"));

    let out = sign_out(&w.client).unwrap();
    assert!(out.removed && out.revoked);
    assert!(describe_sign_out(&out).starts_with("Signed out."));
    assert!(w.store.load().unwrap().is_none());
    assert!(w.server.state().removed.contains(&id(9)));
}

impl World {
    /// Signs this machine in with the account's key typed.
    fn signed_in(&self) {
        let terminal = Scripted::answering(&[true]);
        terminal
            .secrets
            .lock()
            .unwrap()
            .push_back(self.key.to_text().to_string());
        self.sign_in(&terminal, Options { key: true }).unwrap();
    }
}

#[test]
fn a_name_another_machine_gave_is_kept_over_a_sign_out_for_the_next_sign_in_to_the_account() {
    let w = world(true);
    let folder = w.store.folder().to_path_buf();
    assert_eq!(name_to_register(&folder, &id(1)), host_name());
    w.signed_in();
    account_devices::rename(&w.holder, Some(&id(9)), "Build box in the attic").unwrap();

    let out = sign_out_keeping_name(&w.client, w.fake.clone(), &folder).unwrap();
    assert!(out.removed && out.revoked);

    assert!(w.store.load().unwrap().is_none());
    assert_eq!(name_to_register(&folder, &id(1)), "Build box in the attic");
    assert_eq!(
        name_to_register(&folder, &id(5)),
        host_name(),
        "another account's sign-in does not take it"
    );
    assert_eq!(
        crate::kept_name::read(&folder, crate::kept_name::Of::App, &id(1)),
        None,
        "the app's own name is apart"
    );
}

#[test]
fn a_name_another_machine_gave_is_kept_when_the_host_lists_the_devices() {
    let w = world(true);
    let folder = w.store.folder().to_path_buf();
    w.signed_in();
    account_devices::rename(&w.holder, Some(&id(9)), "Build box in the attic").unwrap();

    let host = NamingAccount::new(w.client.clone(), folder.clone());
    host.devices().unwrap();

    assert_eq!(name_to_register(&folder, &id(1)), "Build box in the attic");
}

#[test]
fn naming_the_machine_preserves_its_local_access_watch() {
    let w = world(true);
    w.signed_in();
    let host = NamingAccount::new(w.client.clone(), w.store.folder().to_owned());
    let mut authority = chord_link::relay_client::Authority::default();
    authority.watch(&host, &host.identity().unwrap(), || {});
    w.store.wipe().unwrap();
    assert!(matches!(
        authority.apply_local(&mut Default::default()),
        Err(Unready::SignedOut)
    ));
}

#[test]
fn a_failed_local_read_is_not_an_empty_removal_list() {
    let w = world(true);
    w.signed_in();
    let host = NamingAccount::new(w.client.clone(), w.store.folder().to_owned());
    let me = host.identity().unwrap();
    w.keychain.refuse(Some(
        chord_link::account_store::keychain::KeychainError::Failed("unavailable".into()),
    ));
    assert!(matches!(host.local_removals(&me), Err(Unready::Failed(_))));
}

#[test]
fn a_machine_removed_elsewhere_still_signs_out_as_removed() {
    let w = world(true);
    let folder = w.store.folder().to_path_buf();
    w.signed_in();
    w.server.state().removed.insert(id(9));

    let out = sign_out_keeping_name(&w.client, w.fake.clone(), &folder).unwrap();

    assert!(out.removed, "{}", describe_sign_out(&out));
    assert!(out.revoked, "{}", describe_sign_out(&out));
    assert!(w.store.load().unwrap().is_none());
}

#[test]
fn reading_the_name_offline_leaves_the_sign_out_as_it_was() {
    let w = world(true);
    let folder = w.store.folder().to_path_buf();
    w.signed_in();
    w.server.state().offline = true;

    let out = sign_out_keeping_name(&w.client, w.fake.clone(), &folder).unwrap();

    assert!(!out.removed && !out.revoked);
    assert!(w.store.load().unwrap().is_none());
    assert_eq!(name_to_register(&folder, &id(1)), NAME);
}

#[test]
fn a_bounded_read_past_its_time_is_not_sent() {
    let fake = Fake::default();
    let bounded = Bounded {
        http: fake.clone(),
        until: std::time::Instant::now(),
    };
    assert!(bounded.send(&Request::get(BASE)).is_err());
    assert!(fake.sent().is_empty());
}

#[test]
fn the_daemons_store_is_kept_in_the_apps_folder() {
    let home = Scratch::new("remote-store-folder");
    let client = client(home.path()).unwrap();
    assert_eq!(client.store().folder(), crate::home::dir(home.path()));
    assert!(crate::account_store::remote_folder(&crate::home::dir(home.path())).is_dir());
}

#[test]
fn errors_read_as_sentences() {
    assert_eq!(
        Error::SignIn(signin::Error::Declined).to_string(),
        "The sign-in was declined in the browser."
    );
    assert_eq!(Error::from(signin::Error::Cancelled), Error::Cancelled);
}

#[test]
fn a_machine_signed_in_already_is_not_signed_in_again() {
    let w = world(true);
    let terminal = Scripted::answering(&[true]);
    terminal
        .secrets
        .lock()
        .unwrap()
        .push_back(w.key.to_text().to_string());
    assert!(matches!(
        w.sign_in(&terminal, Options { key: true }),
        Ok(Outcome::Registered { .. })
    ));

    let again = Scripted::answering(&[false]);
    assert_eq!(
        w.sign_in(&again, Options::default()),
        Err(Error::SignedInAlready)
    );
    assert!(again.asked.lock().unwrap().is_empty(), "nothing was asked");
    w.assert_registered();
}
