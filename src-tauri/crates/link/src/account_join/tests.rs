use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::{Gate, Server};
use crate::account_api::fake::{Fake, BASE};
use crate::account_crypto::device::{certify, verify_certificate, DeviceKeys};
use crate::account_crypto::envelope::seal_label;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::pairing::{PairingCode, PairingIds};
use crate::account_crypto::wire::{Bytes, Device};
use crate::account_signin::http::Method;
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
    home: Scratch,
    chain: MemoryKeychain,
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
            home,
            chain,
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
                        aspk: keyed.keys.aspk.clone(),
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
                added_by: None,
                collects_messages: false,
                collects_parts: false,
            },
        );
        machine
    }

    fn record(&self) -> Account {
        self.store.account(&account()).unwrap().unwrap()
    }

    /// The same keychain through a new store and sign-in, as after a
    /// restart or in another process.
    fn restarted(&self, fake: &Fake) -> Client {
        let store = AccountStore::new(self.chain.clone(), self.home.path());
        Client::new(BASE, fake.clone(), store).unwrap()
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
                    aspk: earlier.keys.aspk.clone(),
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
        &seen.xwing,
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
    // The ids it shows hold digits of their own, so a part of the code
    // could turn up by chance; the whole code never does.
    let shown = format!("{joining:?}");
    let code = joining.code();
    assert!(!shown.contains(code.as_str()) && !shown.contains(&code.replace(' ', "")));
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
    api.decline_pairing(declined.pairing(), &Default::default())
        .unwrap();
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
fn an_answer_missing_a_part_ends_in_mismatch_and_says_so() {
    type DropPart = fn(&mut crate::account_crypto::wire::Pairing);
    let parts: [(&str, DropPart); 4] = [
        ("approver", |pairing| pairing.approver_device_id = None),
        ("msg_b", |pairing| pairing.msg_b = None),
        ("enc", |pairing| pairing.enc = None),
        ("sealed", |pairing| pairing.sealed = None),
    ];
    for (part, drop_it) in parts {
        let (fake, server, keyed) = world();
        let holder = Machine::holder(2, &fake, &server, &keyed);
        let joiner = Machine::joiner(5, &fake);
        let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
        answer_with(&holder, joining.pairing(), &joining.code());
        server.state().tamper = Some(Box::new(drop_it));
        assert_eq!(
            poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
            Ok(Status::Mismatch),
            "{part}"
        );
        assert_nothing_kept(&joiner);
        let path = format!("pairings/{}/finish", joining.pairing());
        assert!(
            server
                .state()
                .calls
                .iter()
                .any(|(method, called)| *method == Method::Post && called.ends_with(&path)),
            "{part}"
        );
        assert_eq!(
            server.state().pairings[joining.pairing()].state,
            PairingState::Mismatch,
            "{part}"
        );
    }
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
        pairing.sealed = answered.sealed;
    }));
    assert_eq!(
        poll_pairing(&first.client, &mut mine, NAME, Platform::Macos, NOW),
        Ok(Status::Mismatch)
    );
    assert_nothing_kept(&first);

    // A pairing that names another joiner, or is another pairing.
    for (n, tamper) in [10, 11].into_iter().zip([
        Box::new(|pairing: &mut crate::account_crypto::wire::Pairing| {
            pairing.joiner_device_id = id(9)
        }) as Box<dyn FnMut(&mut _) + Send>,
        Box::new(|pairing: &mut crate::account_crypto::wire::Pairing| pairing.id = id(9)),
    ]) {
        let first = Machine::joiner(n, &fake);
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
    let first = Machine::joiner(12, &fake);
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

/// Starts a pairing as `joiner` and lets it run out.
fn fail_one(joiner: &Machine, keyed: &Keyed, now: u64) {
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, now).unwrap();
    assert_eq!(
        poll_pairing(
            &joiner.client,
            &mut joining,
            NAME,
            Platform::Macos,
            now + 600
        ),
        Ok(Status::Expired)
    );
}

fn pairings_posted(server: &Server) -> usize {
    server
        .state()
        .calls
        .iter()
        .filter(|(method, path)| *method == Method::Post && path == "pairings")
        .count()
}

#[test]
fn three_failed_pairings_in_an_hour_leave_only_typing_until_it_passes() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    // A mismatch, a decline after which the machine signs in again, and an
    // expiry.
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    answer_with(&holder, joining.pairing(), &other_code(&joining.code()));
    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Mismatch)
    );
    let mut joining =
        start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW + 100).unwrap();
    let (_, api, _) = holder.client.account_snapshot().unwrap();
    api.decline_pairing(joining.pairing(), &Default::default())
        .unwrap();
    assert_eq!(
        poll_pairing(
            &joiner.client,
            &mut joining,
            NAME,
            Platform::Macos,
            NOW + 100
        ),
        Ok(Status::Declined)
    );
    assert!(
        joiner.record().tokens().is_none(),
        "the session was dropped"
    );
    joiner
        .store
        .update(&account(), |r| {
            r.set_tokens(tokens(6));
            Ok(())
        })
        .unwrap();
    assert_eq!(pairing_blocked_until(&joiner.client, NOW + 200), Ok(None));
    fail_one(&joiner, &keyed, NOW + 200);

    let until = NOW + 3600;
    assert_eq!(
        pairing_blocked_until(&joiner.client, NOW + 900),
        Ok(Some(until))
    );
    let posted = pairings_posted(&server);
    assert_eq!(
        start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW + 900).unwrap_err(),
        Error::TooManyPairings { until }
    );
    assert_eq!(pairings_posted(&server), posted);
    // Typing the key is still offered.
    join_with_key(
        &joiner.client,
        &keyed.key.to_text(),
        &keyed.keys,
        NAME,
        Platform::Macos,
    )
    .unwrap();
    assert_eq!(
        pairing_blocked_until(&joiner.client, until - 1),
        Ok(Some(until))
    );
    assert_eq!(pairing_blocked_until(&joiner.client, until), Ok(None));
}

#[test]
fn the_count_goes_with_a_wipe_and_not_with_a_joined_pairing() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    fail_one(&joiner, &keyed, NOW);
    fail_one(&joiner, &keyed, NOW);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    assert_eq!(
        pairing_blocked_until(&joiner.client, NOW),
        Ok(Some(NOW + 3600))
    );
    answer_with(&holder, joining.pairing(), &joining.code());
    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Joined)
    );
    assert_eq!(pairing_blocked_until(&joiner.client, NOW), Ok(None));

    joiner.store.wipe().unwrap();
    joiner.store.enter(&account()).unwrap();
    assert!(joiner.record().started_pairings().is_empty());
}

#[test]
fn a_refused_start_is_not_counted_and_a_lost_one_is() {
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    fake.answer(
        429,
        &serde_json::json!({"error": "rate_limited", "retry_after": 60}),
    );
    assert!(matches!(
        start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW),
        Err(Error::Api(account_api::Error::RateLimited { .. }))
    ));
    assert!(joiner.record().started_pairings().is_empty());
    server.state().lose.insert("pairings".into());
    assert!(start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).is_err());
    assert!(!joiner.record().started_pairings().is_empty());
}

#[test]
fn a_restart_after_the_seal_opened_finishes_the_join() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    answer_with(&holder, joining.pairing(), &joining.code());
    // The registration's answer is lost, and the process stops.
    server.state().lose.insert("devices".into());
    assert!(poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW).is_err());
    let pairing = *joining.pairing();
    drop(joining);
    assert_eq!(joiner.record().started_pairings().opened(), vec![pairing]);
    assert_eq!(pairing_blocked_until(&joiner.client, NOW), Ok(None));

    let client = joiner.restarted(&fake);
    assert_eq!(finish_opened(&client, NAME, Platform::Macos), Ok(true));
    assert_joined(&joiner, &server, &keyed);
    assert_eq!(
        server.state().pairings[&pairing].state,
        PairingState::Joined
    );
    assert!(joiner.record().started_pairings().is_empty());
    assert_eq!(finish_opened(&client, NAME, Platform::Macos), Ok(false));
}

#[test]
fn two_starts_at_once_cannot_both_pass_the_count() {
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    fail_one(&joiner, &keyed, NOW);
    fail_one(&joiner, &keyed, NOW);
    let (posted, first_posted) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let released = std::sync::Mutex::new(released);
    server.hook(move |sent| {
        if sent.method == Method::Post && sent.path() == "/v1/pairings" {
            posted.send(()).unwrap();
            released.lock().unwrap().recv().unwrap();
        }
    });
    std::thread::scope(|scope| {
        let first_client = joiner.restarted(&fake);
        let keys = keyed.keys.clone();
        let first = scope
            .spawn(move || start_pairing(&first_client, &keys, Platform::Macos, NOW).map(|_| ()));
        // The first start has passed the count and is on the wire.
        first_posted.recv().unwrap();
        let second = start_pairing(&joiner.restarted(&fake), &keyed.keys, Platform::Macos, NOW);
        assert_eq!(
            second.unwrap_err(),
            Error::TooManyPairings { until: NOW + 3600 }
        );
        release.send(()).unwrap();
        first.join().unwrap().unwrap();
    });
    assert_eq!(pairings_posted(&server), 3);
}

/// The pairing as the approving machine reads it.
fn seen_by(holder: &Machine, pairing: &Id) -> crate::account_crypto::wire::Pairing {
    let (_, api, _) = holder.client.account_snapshot().unwrap();
    api.pairing(pairing).unwrap()
}

#[test]
fn a_whole_pairing_between_two_machines_joins_and_the_approver_verifies_it() {
    use approve::{approve, outcome, Outcome, Request};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();

    let seen = seen_by(&holder, joining.pairing());
    let request = Request::of(&seen).unwrap();
    assert_eq!(request.joiner, id(5));
    assert_eq!(request.platform, Platform::Macos);
    assert_eq!(request.chord_version, CHORD_VERSION);
    assert_eq!(request.created, NOW);
    approve(&holder.client, &seen, &joining.code(), NOW).unwrap();
    assert_eq!(
        outcome(&holder.client, joining.pairing()),
        Ok(Outcome::Waiting)
    );

    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Joined)
    );
    assert_joined(&joiner, &server, &keyed);
    assert_eq!(
        outcome(&holder.client, joining.pairing()),
        Ok(Outcome::Joined)
    );
    assert!(holder.record().approvals().get(joining.pairing()).is_none());
    // An account certificate is not proof of the joiner's signing key.
    assert!(!holder.record().known.contains_key(&id(5)));
    assert_eq!(
        outcome(&holder.client, joining.pairing()),
        Err(Error::NotApproved)
    );
}

#[test]
fn a_wrong_code_ends_in_mismatch_on_both_sides() {
    use approve::{approve, outcome, Outcome};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());
    approve(&holder.client, &seen, &other_code(&joining.code()), NOW).unwrap();
    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Mismatch)
    );
    assert_nothing_kept(&joiner);
    assert_eq!(
        outcome(&holder.client, joining.pairing()),
        Ok(Outcome::Mismatch)
    );
}

#[test]
fn a_join_the_server_claims_without_a_certificate_is_not_believed() {
    use approve::{approve, outcome, Outcome};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());
    approve(&holder.client, &seen, &joining.code(), NOW).unwrap();
    server
        .state()
        .pairings
        .get_mut(joining.pairing())
        .unwrap()
        .state = PairingState::Joined;
    assert_eq!(
        outcome(&holder.client, joining.pairing()),
        Ok(Outcome::Unverified)
    );
    // A device listed under the joiner's id, certified by another account key.
    let other = Keyed::new();
    let mut device = server.state().devices[&id(2)].clone();
    device.id = id(5);
    let keys = DeviceKeys::generate();
    device.certificate = certify(
        &other.key.derive(&account()).ask,
        &account(),
        &id(5),
        &keys.dsk_public(),
        &keys.dxk_public(),
        10,
    );
    server.state().devices.insert(id(5), device);
    assert_eq!(
        outcome(&holder.client, joining.pairing()),
        Ok(Outcome::Unverified)
    );
    assert!(holder.record().approvals().get(joining.pairing()).is_some());
}

#[test]
fn not_me_before_the_answer_removes_the_joiner_and_suggests_no_new_key() {
    use approve::{approve, not_me};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());
    let declined = not_me(&holder.client, &seen).unwrap();
    assert!(!declined.suggest_new_key);
    assert!(holder.record().removed().contains(&id(5)));
    // The decline carries a removal of it that the other devices verify.
    let mut log = crate::account_crypto::removals::RemovalLog::default();
    let aspk = holder.record().trusted().unwrap().aspk.clone();
    let taken = log.take(&account(), &[aspk], &server.state().removals);
    assert_eq!((taken.added, taken.refused), (1, None));
    assert!(log.removes(&id(5)));
    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Declined)
    );
    assert_nothing_kept(&joiner);

    // The same device starting again is not answered.
    let mut again = seen.clone();
    again.id = id(30);
    let posted = server.state().calls.len();
    assert_eq!(
        approve(&holder.client, &again, "123456", NOW),
        Err(Error::Removed)
    );
    assert_eq!(server.state().calls.len(), posted);
}

#[test]
fn not_me_after_the_answer_suggests_a_new_key() {
    use approve::{approve, not_me};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let other = Machine::holder(3, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());
    approve(&holder.client, &seen, &joining.code(), NOW).unwrap();
    // Not me on this machine, and on one that saw the pairing still pending.
    assert!(not_me(&holder.client, &seen).unwrap().suggest_new_key);
    assert!(not_me(&other.client, &seen).unwrap().suggest_new_key);
    assert!(holder.record().removed().contains(&id(5)));
    assert_eq!(
        poll_pairing(&joiner.client, &mut joining, NAME, Platform::Macos, NOW),
        Ok(Status::Declined)
    );
}

#[test]
fn what_the_server_says_of_a_pairing_is_checked_before_approving() {
    use approve::{approve, Request};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());

    let mut long = seen.clone();
    long.chord_version = "9".repeat(65);
    assert!(Request::of(&long).is_none());
    let mut answered = seen.clone();
    answered.state = PairingState::Answered;
    assert!(Request::of(&answered).is_none());

    for msg_a in [
        vec![],
        vec![b'B'; 33],
        vec![b'A'; 33],
        seen.msg_a.0[..32].to_vec(),
    ] {
        let mut bad = seen.clone();
        bad.msg_a = Bytes::from(msg_a);
        assert!(matches!(
            approve(&holder.client, &bad, &joining.code(), NOW),
            Err(Error::Api(account_api::Error::Invalid(_)))
        ));
    }
    assert_eq!(
        approve(&holder.client, &seen, "12345", NOW),
        Err(Error::BadCode)
    );
    let mut over = seen.clone();
    over.expires = NOW;
    assert_eq!(
        approve(&holder.client, &over, &joining.code(), NOW),
        Err(Error::Api(account_api::Error::PairingClosed))
    );
    assert!(holder.record().approvals().is_empty());
    assert_eq!(
        server.state().pairings[joining.pairing()].state,
        PairingState::Pending
    );
}

/// Every request but reads of the pairing and the device list.
fn writes(server: &Server) -> Vec<(Method, String)> {
    server
        .state()
        .calls
        .iter()
        .filter(|(method, _)| *method != Method::Get)
        .cloned()
        .collect()
}

#[test]
fn a_pairing_naming_a_machine_in_the_account_is_neither_approved_nor_declined() {
    use approve::{approve, not_me};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    Machine::holder(3, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());
    let before = writes(&server);
    // This machine, and another listed with a certificate that verifies.
    for known in [2, 3] {
        let mut forged = seen.clone();
        forged.joiner_device_id = id(known);
        assert_eq!(
            approve(&holder.client, &forged, &joining.code(), NOW),
            Err(Error::KnownJoiner)
        );
        assert_eq!(not_me(&holder.client, &forged), Err(Error::KnownJoiner));
    }
    let record = holder.record();
    assert!(!record.removed().contains(&id(2)) && !record.removed().contains(&id(3)));
    assert!(record.approvals().is_empty());
    assert_eq!(writes(&server), before);
    assert!(server.state().devices.contains_key(&id(3)));
    assert_eq!(
        server.state().pairings[joining.pairing()].state,
        PairingState::Pending
    );
}

#[test]
fn not_me_on_a_pairing_naming_the_device_the_record_holds_sends_nothing() {
    use approve::not_me;
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let mut forged = seen_by(&holder, joining.pairing());
    // Signed in again as device 8, with device 2 not yet replaced.
    holder
        .store
        .update(&account(), |r| {
            r.set_tokens(tokens(8));
            Ok(())
        })
        .unwrap();
    forged.joiner_device_id = id(2);
    let calls = server.state().calls.len();
    assert_eq!(not_me(&holder.client, &forged), Err(Error::KnownJoiner));
    assert_eq!(server.state().calls.len(), calls);
    assert!(!holder.record().removed().contains(&id(2)));
}

#[test]
fn a_pairing_is_answered_once_whatever_the_server_says_of_it() {
    use approve::{approve, outcome, Outcome};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());
    approve(&holder.client, &seen, &other_code(&joining.code()), NOW).unwrap();
    // Shown again as pending, with a new first message.
    let (_, _, start) = crate::account_crypto::pairing::Joiner::start(PairingIds {
        account: account(),
        pairing: *joining.pairing(),
        joiner: id(5),
    });
    let mut again = seen.clone();
    again.msg_a = Bytes::from(start.msg_a);
    again.xwing = start.xwing;
    let answers = || {
        server
            .state()
            .calls
            .iter()
            .filter(|(_, path)| path.ends_with("/answer"))
            .count()
    };
    assert_eq!(
        approve(&holder.client, &again, &joining.code(), NOW),
        Err(Error::AlreadyAnswered)
    );
    server
        .state()
        .pairings
        .get_mut(joining.pairing())
        .unwrap()
        .state = PairingState::Mismatch;
    assert_eq!(
        outcome(&holder.client, joining.pairing()),
        Ok(Outcome::Mismatch)
    );
    assert_eq!(
        approve(&holder.client, &again, &joining.code(), NOW),
        Err(Error::AlreadyAnswered)
    );
    assert_eq!(answers(), 1);
}

fn api_of(machine: &Machine, fake: &Fake) -> crate::account_api::Api {
    crate::account_api::Api::of_sign_in(std::sync::Arc::new(machine.client.clone()), fake.clone())
        .unwrap()
}

fn this_device(n: u8) -> crate::account_keys::ThisDevice<'static> {
    crate::account_keys::ThisDevice {
        id: id(n),
        name: NAME,
        platform: Platform::Macos,
    }
}

#[test]
fn a_lost_key_resets_the_account_and_sets_it_up_again() {
    use crate::account_keys::{reset, Error as KeysError};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    assert_eq!(
        reset(&api_of(&holder, &fake), &holder.client, &this_device(2)),
        Err(KeysError::KeyHeld)
    );
    assert_eq!(server.state().resets, 0);

    let joiner = Machine::joiner(5, &fake);
    let listed = server.state().devices[&id(2)].clone();
    server.state().devices.insert(id(5), listed);
    let answer = reset(&api_of(&joiner, &fake), &joiner.client, &this_device(5));
    assert_eq!(answer, Ok(Keys::Made));
    let state = server.state();
    assert_eq!(state.resets, 1);
    let keys = state.keys.as_ref().unwrap();
    assert_ne!(keys.aspk, keyed.keys.aspk);
    assert!(state.removed.contains(&id(2)));
    // The resetting machine keeps its token, and sets the account up.
    assert!(!state.removed.contains(&id(5)));
    assert!(state.devices.contains_key(&id(5)));
    let record = joiner.record();
    assert_eq!(record.key().unwrap().derive(&account()).aspk(), keys.aspk);
    assert!(record.key_unshown());
}

#[test]
fn a_key_taken_while_a_reset_waits_is_kept_and_the_reset_refused() {
    use crate::account_keys::{reset, Error as KeysError};
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let gate = Gate::on(&server, |sent| {
        sent.method == Method::Post && sent.path() == "/v1/devices"
    });
    std::thread::scope(|scope| {
        let text = keyed.key.to_text();
        let keys = keyed.keys.clone();
        let client = joiner.restarted(&fake);
        let joined =
            scope.spawn(move || join_with_key(&client, &text, &keys, NAME, Platform::Macos));
        // The key is kept, and the registration holds the lock.
        gate.reached();
        let other = joiner.restarted(&fake);
        let resetting = scope.spawn(move || {
            let api = crate::account_api::Api::of_sign_in(
                std::sync::Arc::new(other.clone()),
                fake.clone(),
            )
            .unwrap();
            reset(&api, &other, &this_device(5))
        });
        gate.release();
        assert_eq!(joined.join().unwrap(), Ok(()));
        assert_eq!(resetting.join().unwrap(), Err(KeysError::KeyHeld));
    });
    assert_eq!(server.state().resets, 0);
    assert_joined(&joiner, &server, &keyed);
}

#[test]
fn a_key_typed_while_a_reset_makes_keys_is_refused_and_the_keys_kept() {
    use crate::account_keys::reset;
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let gate = Gate::on(&server, |sent| {
        sent.method == Method::Put && sent.path() == "/v1/account/keys"
    });
    std::thread::scope(|scope| {
        let client = joiner.restarted(&fake);
        let api = api_of(&joiner, &fake);
        let resetting = scope.spawn(move || reset(&api, &client, &this_device(5)));
        // The account is reset, and the new keys are pending and on the
        // wire.
        gate.reached();
        let pending_before = joiner.record().pending_keys().is_some();
        let text = keyed.key.to_text();
        let client = joiner.restarted(&fake);
        let typed = join_with_key(&client, &text, &keyed.keys, NAME, Platform::Macos);
        let record = joiner.record();
        gate.release();
        let reset = resetting.join().unwrap();
        assert!(pending_before);
        assert_eq!(typed, Err(Error::KeysPending));
        assert!(record.pending_keys().is_some());
        assert!(record.key().is_none());
        assert_eq!(reset, Ok(Keys::Made));
    });
    let record = joiner.record();
    let state = server.state();
    assert_eq!(state.resets, 1);
    let made = state.keys.as_ref().unwrap();
    assert_eq!(record.key().unwrap().derive(&account()).aspk(), made.aspk);
    assert!(record.pending_keys().is_none());
    assert!(state.devices.contains_key(&id(5)));
}

#[test]
fn a_key_typed_after_a_reset_and_before_keys_are_made_finds_the_account_gone() {
    use crate::account_keys::reset;
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let gate = Gate::on(&server, |sent| {
        sent.method == Method::Get && sent.path().starts_with("/v1/account/keys")
    });
    std::thread::scope(|scope| {
        let client = joiner.restarted(&fake);
        let api = api_of(&joiner, &fake);
        let resetting = scope.spawn(move || reset(&api, &client, &this_device(5)));
        // The account is reset, and the reset asks for its keys before
        // making any.
        gate.reached();
        let pending_before = joiner.record().pending_keys().is_some();
        let text = keyed.key.to_text();
        let client = joiner.restarted(&fake);
        let typed = join_with_key(&client, &text, &keyed.keys, NAME, Platform::Macos);
        gate.release();
        let reset = resetting.join().unwrap();
        assert!(!pending_before);
        // The key is kept, judged against the keys as they were read, and
        // registering under the deleted keys fails.
        assert!(typed.is_err(), "{typed:?}");
        // The record holds a key the account no longer does, which the
        // user is asked about before new keys are made.
        assert_eq!(reset, Ok(Keys::Gone));
    });
    let record = joiner.record();
    let state = server.state();
    assert_eq!(state.resets, 1);
    assert!(state.keys.is_none());
    assert!(!state.devices.contains_key(&id(5)));
    assert_eq!(
        record.key().unwrap().derive(&account()).aspk(),
        keyed.keys.aspk
    );
    assert!(record.pending_keys().is_none());
}

#[test]
fn a_key_typed_while_a_reset_runs_never_leaves_the_account_keys_held_nowhere() {
    use crate::account_keys::reset;
    let (fake, server, keyed) = world();
    let joiner = Machine::joiner(5, &fake);
    let gate = Gate::on(&server, |sent| {
        sent.method == Method::Post && sent.path() == "/v1/account/reset"
    });
    std::thread::scope(|scope| {
        let client = joiner.restarted(&fake);
        let api = api_of(&joiner, &fake);
        let resetting = scope.spawn(move || reset(&api, &client, &this_device(5)));
        // The reset holds the lock and is on the wire.
        gate.reached();
        let text = keyed.key.to_text();
        let keys = keyed.keys.clone();
        let client = joiner.restarted(&fake);
        let typed =
            scope.spawn(move || join_with_key(&client, &text, &keys, NAME, Platform::Macos));
        gate.release();
        let reset = resetting.join().unwrap();
        let typed = typed.join().unwrap();
        // Whichever takes the lock first after the reset, the deleted
        // keys never leave this machine registered under them.
        assert!(typed.is_err(), "{typed:?}");
        assert!(
            matches!(reset, Ok(Keys::Made) | Ok(Keys::Gone)),
            "{reset:?}"
        );
    });
    let record = joiner.record();
    let state = server.state();
    assert_eq!(state.resets, 1);
    // Keys the account holds have their account key on this machine.
    if let Some(held) = &state.keys {
        let derives = |key: &crate::account_crypto::key::AccountKey| {
            key.derive(&account()).aspk() == held.aspk
        };
        assert!(
            record.key().is_some_and(derives)
                || record.pending_keys().is_some_and(|p| derives(&p.key)),
            "the account's keys are held nowhere"
        );
    } else {
        assert!(!state.devices.contains_key(&id(5)));
    }
}

#[test]
fn a_machine_that_finds_its_account_reset_sets_it_up_again_once_confirmed() {
    use crate::account_keys::{ask, retire, set_up_again};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let mut removed = crate::account_crypto::rotation::RemovedDevices::default();
    removed.insert(id(8));
    holder
        .store
        .update(&account(), |r| {
            r.remember_removed(&removed);
            r.started_pairings_mut().start(id(40), NOW);
            Ok(())
        })
        .unwrap();
    server.state().keys = None;
    let api = api_of(&holder, &fake);
    assert_eq!(ask(&api, &holder.store, &account()), Ok(Keys::Gone));
    let confirmed = holder.record().trusted().unwrap().clone();
    assert_eq!(
        set_up_again(&api, &holder.store, &account(), &this_device(2), &confirmed),
        Ok(Keys::Made)
    );
    let record = holder.record();
    let made = server.state().keys.clone().unwrap();
    assert_eq!(record.key().unwrap().derive(&account()).aspk(), made.aspk);
    assert_eq!(record.trusted().unwrap().aspk, made.aspk);
    assert_eq!(record.highest_seen(), 1);
    // What retiring keeps in place, and the keys it set aside.
    assert!(record.removed().contains(&id(8)));
    assert!(record.tokens().is_some());
    assert!(!record.started_pairings().is_empty());
    let [retired] = record.retired() else {
        panic!("one set of keys retired");
    };
    assert_eq!(
        retired.key.as_ref().unwrap().as_bytes(),
        keyed.key.as_bytes()
    );
    assert_eq!(retired.trusted, confirmed);
    assert_eq!(retired.highest_seen, 1);
    assert_eq!(retired.epoch_keys.as_ref().unwrap().latest().epoch(), 1);

    // A confirmation for the old keys no longer retires anything.
    assert!(retire(&holder.store, &account(), &confirmed).is_err());
    assert_eq!(holder.record().trusted().unwrap().aspk, made.aspk);
    assert_eq!(holder.record().retired().len(), 1);
}

#[test]
fn a_machine_that_finds_other_keys_joins_them_once_confirmed() {
    use crate::account_keys::{ask, join_instead};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let other = Keyed::new();
    server.state().keys = Some(other.keys.clone());
    let api = api_of(&holder, &fake);
    let Ok(Keys::NotHeld(keys)) = ask(&api, &holder.store, &account()) else {
        panic!("the keys are not held");
    };
    let text = other.key.to_text();
    assert_eq!(
        join_with_key(&holder.client, &text, &keys, NAME, Platform::Macos),
        Err(Error::Reset)
    );
    let confirmed = holder.record().trusted().unwrap().clone();
    let Ok(Keys::NotHeld(keys)) = join_instead(&api, &holder.store, &account(), &confirmed) else {
        panic!("the keys are still there to join");
    };
    assert!(holder.record().key().is_none());
    join_with_key(&holder.client, &text, &keys, NAME, Platform::Macos).unwrap();
    assert_joined(&holder, &server, &other);
}

#[test]
fn two_confirmed_set_ups_at_once_keep_one_new_key() {
    use crate::account_keys::set_up_again;
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    server.state().keys = None;
    let confirmed = holder.record().trusted().unwrap().clone();
    let (put, first_put) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(Some((put, released)));
    server.hook(move |sent| {
        if sent.method == Method::Put {
            let taken = gate.lock().unwrap().take();
            if let Some((put, released)) = taken {
                put.send(()).unwrap();
                released.recv().unwrap();
            }
        }
    });
    let answers = std::thread::scope(|scope| {
        let first_client = holder.restarted(&fake);
        let first_store = first_client.store().clone();
        let first_api =
            crate::account_api::Api::of_sign_in(std::sync::Arc::new(first_client), fake.clone())
                .unwrap();
        let first_confirmed = confirmed.clone();
        let first = scope.spawn(move || {
            set_up_again(
                &first_api,
                &first_store,
                &account(),
                &this_device(2),
                &first_confirmed,
            )
        });
        // The first run has forgotten the old keys and is sending new ones.
        first_put.recv().unwrap();
        let second_client = holder.restarted(&fake);
        let second = set_up_again(
            &api_of(&holder, &fake),
            second_client.store(),
            &account(),
            &this_device(2),
            &confirmed,
        );
        release.send(()).unwrap();
        [first.join().unwrap(), second]
    });
    assert!(answers.contains(&Ok(Keys::Made)), "{answers:?}");
    for answer in &answers {
        assert!(matches!(answer, Ok(Keys::Made | Keys::Held)), "{answers:?}");
    }
    let made = server.state().keys.clone().unwrap();
    let record = holder.record();
    assert_eq!(record.key().unwrap().derive(&account()).aspk(), made.aspk);
    assert!(record.pending_keys().is_none());
}

#[test]
fn a_poll_and_a_restarted_finish_at_once_both_end_joined() {
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let mut joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let pairing = *joining.pairing();
    answer_with(&holder, &pairing, &joining.code());
    let finish = format!("/v1/pairings/{pairing}/finish");
    let gate = Gate::on(&server, move |sent| sent.path() == finish);
    std::thread::scope(|scope| {
        let client = &joiner.client;
        let first =
            scope.spawn(move || poll_pairing(client, &mut joining, NAME, Platform::Macos, NOW));
        // The key is kept and registered, and telling the server is held.
        gate.reached();
        let other = joiner.restarted(&fake);
        assert_eq!(finish_opened(&other, NAME, Platform::Macos), Ok(true));
        gate.release();
        assert_eq!(first.join().unwrap(), Ok(Status::Joined));
    });
    assert_joined(&joiner, &server, &keyed);
    assert_eq!(
        server.state().pairings[&pairing].state,
        PairingState::Joined
    );
    assert!(joiner.record().started_pairings().is_empty());
}

#[test]
fn not_me_while_an_approval_reads_the_devices_stops_the_answer() {
    use approve::{approve, not_me};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let seen = seen_by(&holder, joining.pairing());
    let gate = Gate::on(&server, |sent| {
        sent.method == Method::Get && sent.path() == "/v1/devices"
    });
    std::thread::scope(|scope| {
        let client = holder.restarted(&fake);
        let (pairing, code) = (seen.clone(), joining.code());
        let approving = scope.spawn(move || approve(&client, &pairing, &code, NOW));
        // The approval has checked the record and is reading the devices.
        gate.reached();
        let declined = not_me(&holder.restarted(&fake), &seen).unwrap();
        assert!(!declined.suggest_new_key);
        gate.release();
        assert_eq!(approving.join().unwrap(), Err(Error::Removed));
    });
    assert!(holder.record().approvals().is_empty());
    assert_eq!(
        server.state().pairings[joining.pairing()].state,
        PairingState::Declined
    );
    assert!(!writes(&server)
        .iter()
        .any(|(_, path)| path.ends_with("/answer")));
}

#[test]
fn an_outcome_read_while_the_record_changes_is_read_again() {
    use approve::{approve, outcome, Outcome};
    let (fake, server, keyed) = world();
    let holder = Machine::holder(2, &fake, &server, &keyed);
    let joiner = Machine::joiner(5, &fake);
    let joining = start_pairing(&joiner.client, &keyed.keys, Platform::Macos, NOW).unwrap();
    let pairing = *joining.pairing();
    let seen = seen_by(&holder, &pairing);
    approve(&holder.client, &seen, &other_code(&joining.code()), NOW).unwrap();
    server.state().pairings.get_mut(&pairing).unwrap().state = PairingState::Mismatch;
    let path = format!("/v1/pairings/{pairing}");
    let gate = Gate::on(&server, move |sent| sent.path() == path);
    let reads = || {
        server
            .state()
            .calls
            .iter()
            .filter(|(method, path)| *method == Method::Get && path.ends_with(&pairing.to_string()))
            .count()
    };
    let before = reads();
    std::thread::scope(|scope| {
        let client = holder.restarted(&fake);
        let reading = scope.spawn(move || outcome(&client, &pairing));
        gate.reached();
        let mut removed = crate::account_crypto::rotation::RemovedDevices::default();
        removed.insert(id(9));
        holder
            .store
            .update(&account(), |r| {
                r.remember_removed(&removed);
                Ok(())
            })
            .unwrap();
        gate.release();
        assert_eq!(reading.join().unwrap(), Ok(Outcome::Mismatch));
    });
    assert_eq!(reads() - before, 2);
    assert!(holder.record().approvals().get(&pairing).is_none());
    assert!(holder.record().removed().contains(&id(9)));
}
