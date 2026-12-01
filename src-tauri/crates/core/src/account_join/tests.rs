use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{Fake, BASE};
use crate::account_crypto::device::{certify, verify_certificate, DeviceKeys};
use crate::account_crypto::envelope::seal_label;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::pairing::{PairingCode, PairingIds};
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

/// Answers a pairing as `holder` with `code`, through the crypto alone.
fn answer_with(holder: &Machine, pairing: &Id, code: &str) -> account_api::Error {
    let (record, api, this) = holder.client.account_snapshot().unwrap();
    let seen = api.pairing(pairing).unwrap();
    let ids = PairingIds {
        account: account(),
        pairing: *pairing,
        joiner: seen.joiner_device_id,
    };
    let code = PairingCode::parse(code).unwrap();
    let answer = crate::account_crypto::pairing::approve(
        record.key().unwrap(),
        &ids,
        &this,
        &code,
        seen.msg_a.as_slice(),
    )
    .unwrap();
    match api.answer_pairing(pairing, &answer) {
        Ok(_) => account_api::Error::NotFound,
        Err(error) => error,
    }
}

fn other_code(code: &str) -> String {
    let digits: String = code.chars().filter(char::is_ascii_digit).collect();
    let first = digits.as_bytes()[0];
    let swapped = if first == b'9' {
        '0'
    } else {
        (first + 1) as char
    };
    format!("{swapped}{}", &digits[1..])
}

const NOW: u64 = 1_000;

#[test]
fn a_pairing_answered_with_the_right_code_joins() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    assert!(!format!("{joining:?}").contains(&joining.code()[..3]));
    let poll = |joining: &mut Joining| {
        poll_pairing(&joiner.client, joining, NAME, Platform::Macos, NOW + 5)
    };
    assert_eq!(poll(&mut joining), Ok(Status::Waiting));
    answer_with(&holder, joining.pairing(), &joining.code());
    assert_eq!(poll(&mut joining), Ok(Status::Joined));
    assert_joined(&joiner, &server, &keyed);
    assert_eq!(
        server.state().pairings[joining.pairing()].state,
        PairingState::Joined
    );
    assert_eq!(poll(&mut joining), Err(Error::PairingOver));
}

#[test]
fn a_wrong_code_ends_in_mismatch_and_keeps_nothing() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    answer_with(&holder, joining.pairing(), &other_code(&joining.code()));
    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Mismatch)
    );
    assert_nothing_kept(&joiner);
    assert_eq!(
        server.state().pairings[joining.pairing()].state,
        PairingState::Mismatch
    );
}

#[test]
fn a_decline_and_an_expiry_are_ends_of_their_own() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut declined = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let (_, api, _) = holder.client.account_snapshot().unwrap();
    api.decline_pairing(declined.pairing()).unwrap();
    assert_eq!(
        poll_pairing(&joiner.client, &mut declined, NAME, Platform::Macos, NOW),
        Ok(Status::Declined)
    );

    let joiner = Machine::joiner(6, &fake);
    let mut expired = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    server.state().now = NOW + 601;
    assert_eq!(
        poll_pairing(&joiner.client, &mut expired, NAME, Platform::Macos, NOW + 5),
        Ok(Status::Expired)
    );
    let mut local = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let calls = server.state().calls.len();
    assert_eq!(
        poll_pairing(&joiner.client, &mut local, NAME, Platform::Macos, NOW + 600),
        Ok(Status::Expired)
    );
    assert_eq!(server.state().calls.len(), calls);
    assert_nothing_kept(&joiner);
}

#[test]
fn a_server_that_swaps_the_messages_gets_a_mismatch() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    answer_with(&holder, joining.pairing(), &joining.code());
    server.state().tamper = Some(Box::new(|pairing| {
        pairing.msg_b = Some(pairing.msg_a.clone());
    }));
    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Mismatch)
    );
    assert_nothing_kept(&joiner);
}

#[test]
fn an_answer_for_another_pairing_or_device_is_not_taken() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let first = Machine::joiner(5, &fake);
    let second = Machine::joiner(6, &fake);
    let mut mine = start_pairing(&first.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let theirs = start_pairing(&second.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    answer_with(&holder, theirs.pairing(), &theirs.code());
    let answered = server.state().pairings[theirs.pairing()].clone();

    // The other pairing's answer, moved onto this one.
    server.state().tamper = Some(Box::new(move |pairing| {
        pairing.state = PairingState::Answered;
        pairing.approver_device_id = answered.approver_device_id;
        pairing.msg_b = answered.msg_b.clone();
        pairing.sealed = answered.sealed.clone();
    }));
    assert_eq!(
        poll_pairing(&first.client, &mut mine, NAME, Platform::Macos, NOW),
        Ok(Status::Mismatch)
    );
    assert_nothing_kept(&first);

    // A pairing that names another joiner, or is another pairing.
    for tamper in [
        Box::new(|pairing: &mut crate::account_crypto::wire::Pairing| {
            pairing.joiner_device_id = id(9)
        }) as Box<dyn FnMut(&mut _) + Send>,
        Box::new(|pairing: &mut crate::account_crypto::wire::Pairing| pairing.id = id(9)),
    ] {
        let mut joining = start_pairing(&first.client, &keyed.keys, Platform::Macos, NOW).unwrap();
        server.state().tamper = None;
        answer_with(&holder, joining.pairing(), &joining.code());
        server.state().tamper = Some(tamper);
        assert!(matches!(
            poll_pairing(&first.client, &mut joining, NAME, Platform::Macos, NOW),
            Err(Error::Api(account_api::Error::Invalid(_)))
        ));
        assert_nothing_kept(&first);
    }

    // An answer that says it came from another approver.
    let mut joining = start_pairing(&first.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    server.state().tamper = None;
    answer_with(&holder, joining.pairing(), &joining.code());
    server.state().tamper = Some(Box::new(|pairing| {
        pairing.approver_device_id = Some(id(9));
    }));
    assert_eq!(
        poll_pairing(&first.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Mismatch)
    );
    assert_nothing_kept(&first);
}
