use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{Fake, BASE};
use crate::account_crypto::device::{certify, verify_certificate, DeviceKeys};
use crate::account_crypto::envelope::seal_label;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::wire::{Bytes, Device};
use crate::account_store::keychain::MemoryKeychain;
use crate::scratch::Scratch;

const NAME: &str = "Studio iMac";

fn account() -> Id {
    id(1)
}

/// The account on the server: its key and the keys as the server holds
/// them.
struct Keyed {
    key: AccountKey,
    keys: AccountKeys,
    epochs: EpochKeys,
}

impl Keyed {
    fn new() -> Self {
        let key = AccountKey::generate();
        let secrets = key.derive(&account());
        let epochs = EpochKeys::first();
        let keys = AccountKeys {
            aspk: secrets.aspk(),
            keyring: keyring::seal(&secrets.kek, &account(), &epochs),
            rotations: Vec::new(),
        };
        Keyed { key, keys, epochs }
    }

    fn copy_key(&self) -> AccountKey {
        AccountKey::from_bytes(&mut self.key.as_bytes().clone())
    }
}

/// One machine: its keychain, store and sign-in, signed in as device `n`.
struct Machine {
    _home: Scratch,
    store: AccountStore,
    client: Client,
    n: u8,
}

impl Machine {
    /// A machine signed in as device `n` that holds no key.
    fn joiner(n: u8, fake: &Fake) -> Self {
        let home = Scratch::new("account-join");
        let chain = MemoryKeychain::default();
        let store = AccountStore::new(chain.clone(), home.path());
        store.enter(&account()).unwrap();
        store
            .update(&account(), |r| {
                r.set_tokens(tokens(n));
                Ok(())
            })
            .unwrap();
        let client = Client::new(BASE, fake.clone(), store.clone()).unwrap();
        Machine {
            _home: home,
            store,
            client,
            n,
        }
    }

    /// A machine registered as device `n` that holds the account's key.
    fn holder(n: u8, fake: &Fake, server: &Server, keyed: &Keyed) -> Self {
        let machine = Self::joiner(n, fake);
        let device_keys = DeviceKeys::generate();
        let secrets = keyed.key.derive(&account());
        let certificate = certify(
            &secrets.ask,
            &account(),
            &id(n),
            &device_keys.dsk_public(),
            &device_keys.dxk_public(),
            10,
        );
        machine
            .store
            .update(&account(), |r| {
                r.set_key(keyed.copy_key());
                let epochs = keyring::open(&secrets.kek, &account(), &keyed.keys.keyring, 0)
                    .expect("the keyring opens");
                r.set_chain(
                    ChainEnd {
                        epoch: 1,
                        aspk: keyed.keys.aspk,
                    },
                    epochs,
                )?;
                r.set_device(id(n), device_keys);
                Ok(())
            })
            .unwrap();
        server.state().devices.insert(
            id(n),
            Device {
                id: id(n),
                certificate,
                platform: Platform::Linux,
                chord_version: "1.0.0".into(),
                label: Bytes::from(seal_label(&keyed.epochs, &account(), &id(n), "holder")),
                registered: 10,
                last_seen: 10,
                current: false,
            },
        );
        machine
    }

    fn record(&self) -> Account {
        self.store.account(&account()).unwrap().unwrap()
    }
}

/// A fake transport serving one account with keys.
fn world() -> (Fake, Server, Keyed) {
    let fake = Fake::default();
    let server = Server::default();
    server.serve(&fake);
    let keyed = Keyed::new();
    server.state().keys = Some(keyed.keys.clone());
    server.state().now = 1_000;
    (fake, server, keyed)
}

/// Asserts the machine holds the account's key and is registered with a
/// certificate that verifies.
fn assert_joined(machine: &Machine, server: &Server, keyed: &Keyed) {
    let record = machine.record();
    assert_eq!(record.key().unwrap().as_bytes(), keyed.key.as_bytes());
    assert_eq!(record.trusted().unwrap().aspk, keyed.keys.aspk);
    assert_eq!(record.highest_seen(), 1);
    assert_eq!(record.device(), Some(&id(machine.n)));
    assert!(!record.key_unshown());
    let state = server.state();
    let device = state.devices.get(&id(machine.n)).expect("registered");
    verify_certificate(
        &keyed.keys.aspk,
        &account(),
        &id(machine.n),
        &device.certificate,
    )
    .unwrap();
    assert_eq!(
        device.certificate.dsk,
        record.device_keys().unwrap().dsk_public()
    );
}

fn assert_nothing_kept(machine: &Machine) {
    let record = machine.record();
    assert!(record.key().is_none());
    assert!(record.trusted().is_none());
    assert!(record.epoch_keys().is_none());
    assert_eq!(record.highest_seen(), 0);
    assert!(record.device().is_none());
}

#[test]
fn the_right_key_joins_and_registers() {
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let typed = keyed.key.to_text().to_lowercase().replace('-', " ");
    join_with_key(&joiner.client, &typed, &keyed.keys, NAME, Platform::Macos).unwrap();
    assert_joined(&joiner, &server, &keyed);
}

#[test]
fn a_wrong_key_is_told_apart_and_nothing_is_kept() {
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let other = AccountKey::generate().to_text();
    assert_eq!(
        join_with_key(&joiner.client, &other, &keyed.keys, NAME, Platform::Macos),
        Err(Error::WrongKey)
    );
    assert_nothing_kept(&joiner);
    assert!(server.state().calls.is_empty());
}

#[test]
fn a_malformed_or_mistyped_key_is_told_apart_and_nothing_is_sent() {
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let short = join_with_key(
        &joiner.client,
        "CHORD-7K2M",
        &keyed.keys,
        NAME,
        Platform::Macos,
    );
    assert!(matches!(
        short,
        Err(Error::Malformed(KeyTextError::Length { .. }))
    ));
    let mut text = keyed.key.to_text().to_string();
    let last = text.pop().unwrap();
    text.push(if last == '0' { '1' } else { '0' });
    assert_eq!(
        join_with_key(&joiner.client, &text, &keyed.keys, NAME, Platform::Macos),
        Err(Error::Malformed(KeyTextError::Checksum))
    );
    assert_nothing_kept(&joiner);
    assert!(server.state().calls.is_empty());
}

#[test]
fn a_network_failure_keeps_the_checked_key_and_a_second_call_registers() {
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    fake.fail();
    let text = keyed.key.to_text();
    let failed = join_with_key(&joiner.client, &text, &keyed.keys, NAME, Platform::Macos);
    assert!(matches!(
        failed,
        Err(Error::Api(account_api::Error::Unreachable(_)))
    ));
    assert_eq!(
        joiner.record().key().unwrap().as_bytes(),
        keyed.key.as_bytes()
    );
    assert!(!server.state().devices.contains_key(&id(5)));
    join_with_key(&joiner.client, &text, &keyed.keys, NAME, Platform::Macos).unwrap();
    assert_joined(&joiner, &server, &keyed);
}

#[test]
fn a_wrong_key_is_refused_on_a_machine_that_already_holds_the_right_one() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let other = AccountKey::generate().to_text();
    assert_eq!(
        join_with_key(&holder.client, &other, &keyed.keys, NAME, Platform::Macos),
        Err(Error::WrongKey)
    );
    assert_eq!(
        holder.record().key().unwrap().as_bytes(),
        keyed.key.as_bytes()
    );
}

#[test]
fn a_key_for_an_aspk_that_does_not_follow_from_the_trusted_one_is_refused() {
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let earlier = Keyed::new();
    joiner
        .store
        .update(&account(), |r| {
            r.set_chain(
                ChainEnd {
                    epoch: 1,
                    aspk: earlier.keys.aspk,
                },
                EpochKeys::first(),
            )
        })
        .unwrap();
    let text = keyed.key.to_text();
    assert_eq!(
        join_with_key(&joiner.client, &text, &keyed.keys, NAME, Platform::Macos),
        Err(Error::Reset)
    );
    let record = joiner.record();
    assert!(record.key().is_none());
    assert_eq!(record.trusted().unwrap().aspk, earlier.keys.aspk);
    assert!(server.state().calls.is_empty());
}

#[test]
fn errors_say_nothing_of_the_key() {
    let keyed = Keyed::new();
    let text = keyed.key.to_text();
    for error in [
        Error::WrongKey,
        Error::Reset,
        Error::Malformed(KeyTextError::Checksum),
    ] {
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains(&text[6..10]), "{shown}");
    }
}
