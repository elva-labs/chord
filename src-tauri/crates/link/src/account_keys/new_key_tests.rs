use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{Fake, BASE};
use crate::account_crypto::device::{certify, verify_certificate, DeviceKeys};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::removals::{sign_removal, statement_hash, RemovalLog};
use crate::account_crypto::wire::{
    Device, DeviceCertificate, Platform, RemovalHead, RemovalStatement,
};
use crate::account_keys::{ask, Keys};
use crate::account_store::keychain::MemoryKeychain;
use crate::relay_client::{host_removals_path, removals_path, save_removals, KeptRemovals};
use crate::scratch::Scratch;

fn account() -> Id {
    id(1)
}

struct Keyed {
    key: AccountKey,
    keys: AccountKeys,
    epochs: EpochKeys,
}

fn world() -> (Fake, Server, Keyed) {
    let fake = Fake::default();
    let server = Server::default();
    server.serve(&fake);
    let key = AccountKey::generate();
    let secrets = key.derive(&account());
    let epochs = EpochKeys::first();
    let keys = AccountKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, &account(), &epochs),
        rotations: Vec::new(),
    };
    server.state().keys = Some(keys.clone());
    server.state().now = 1_000;
    (fake, server, Keyed { key, keys, epochs })
}

/// A machine registered as device `n`, named `name`, holding the key.
struct Machine {
    _home: Scratch,
    keychain: MemoryKeychain,
    store: AccountStore,
    client: Client,
}

impl Machine {
    fn holder(n: u8, name: &str, fake: &Fake, server: &Server, keyed: &Keyed) -> Self {
        let home = Scratch::new("account-new-key");
        let keychain = MemoryKeychain::default();
        let store = AccountStore::new(keychain.clone(), home.path());
        store.enter(&account()).unwrap();
        let device_keys = DeviceKeys::generate();
        let secrets = keyed.key.derive(&account());
        let certificate = certify(
            &secrets.ask,
            &account(),
            &id(n),
            &device_keys.dsk_public(),
            &device_keys.dxk_public(),
            100 + u64::from(n),
        );
        store
            .update(&account(), |r| {
                r.set_tokens(tokens(n));
                r.set_key(AccountKey::from_bytes(&mut keyed.key.as_bytes().clone()));
                r.set_chain(
                    ChainEnd {
                        epoch: 1,
                        aspk: keyed.keys.aspk.clone(),
                    },
                    keyed.epochs.clone(),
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
                platform: Platform::Macos,
                chord_version: "1.0.0".into(),
                label: Bytes::from(seal_label(&keyed.epochs, &account(), &id(n), name)),
                registered: 10,
                last_seen: 10,
                current: false,
                added_by: None,
                collects_messages: false,
                collects_parts: false,
            },
        );
        let client = Client::new(BASE, fake.clone(), store.clone()).unwrap();
        Machine {
            _home: home,
            keychain,
            store,
            client,
        }
    }

    fn record(&self) -> crate::account_store::Account {
        self.store.account(&account()).unwrap().unwrap()
    }

    fn api(&self, fake: &Fake) -> Api {
        Api::of_sign_in(std::sync::Arc::new(self.client.clone()), fake.clone()).unwrap()
    }
}

/// Runs `during` while no rotation reaches the server.
fn lost(server: &Server, during: impl FnOnce()) {
    let path = "account/keys/rotate".to_string();
    server.state().unreachable.insert(path.clone());
    during();
    server.state().unreachable.remove(&path);
}

fn names(plan: &Plan) -> Vec<(String, Option<LeftOut>)> {
    plan.machines
        .iter()
        .map(|machine| {
            let name = machine
                .label
                .as_ref()
                .map_or("?".to_string(), |l| l.to_string());
            (name, machine.left_out)
        })
        .collect()
}

#[test]
fn the_plan_names_each_machine_and_why_one_is_left_out() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Old", &fake, &server, &keyed);
    here.store
        .update(&account(), |r| {
            let mut removed = RemovedDevices::default();
            removed.insert(id(4));
            r.remember_removed(&removed);
            Ok(())
        })
        .unwrap();
    // A device the server added, with a certificate the account never signed.
    let stranger = Machine::holder(5, "Stranger", &fake, &server, &keyed);
    let other = AccountKey::generate().derive(&account());
    server.state().devices.get_mut(&id(5)).unwrap().certificate = certify(
        &other.ask,
        &account(),
        &id(5),
        &stranger.record().device_keys().unwrap().dsk_public(),
        &stranger.record().device_keys().unwrap().dxk_public(),
        1,
    );

    let plan = plan(&here.client).unwrap();
    assert_eq!(
        names(&plan),
        vec![
            ("Studio".into(), None),
            ("Mini".into(), None),
            ("Old".into(), Some(LeftOut::Removed)),
            ("Stranger".into(), Some(LeftOut::Certificate)),
        ]
    );
    let studio = &plan.machines[0];
    assert!(studio.current);
    assert_eq!(studio.added, 102);
}

#[test]
fn a_new_key_is_kept_here_and_taken_up_on_the_other_machines() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&mini.client).unwrap();
    let air = Machine::holder(4, "Air", &fake, &server, &keyed);

    let plan = plan(&here.client).unwrap();
    make(&here.client, &plan, &[id(4)], 2_000).unwrap();

    let record = here.record();
    let key = record.key().unwrap();
    assert_ne!(key.as_bytes(), keyed.key.as_bytes());
    let aspk = key.derive(&account()).aspk();
    assert_eq!(server.state().keys.as_ref().unwrap().aspk, aspk);
    assert_eq!(record.trusted().unwrap().epoch, 2);
    assert_eq!(record.epoch_keys().unwrap().latest().epoch(), 2);
    assert!(record.key_unshown(), "the new key waits to be shown");
    assert!(record.removed().contains(&id(4)));
    assert!(server.state().removed.contains(&id(4)));
    assert!(!server.state().devices.contains_key(&id(4)));

    // The machine kept takes it up the next time it asks for the keys.
    let taken = ask(&mini.api(&fake), &mini.store, &account()).unwrap();
    assert_eq!(taken, Keys::Held);
    let mini_record = mini.record();
    assert_eq!(mini_record.key().unwrap().as_bytes(), key.as_bytes());
    assert_eq!(mini_record.trusted().unwrap().aspk, aspk);
    assert_eq!(mini_record.epoch_keys().unwrap().latest().epoch(), 2);
    assert!(!mini_record.key_unshown());
    // Its certificate is the new key's, and its label was written again
    // under the new epoch.
    let state = server.state();
    let device = &state.devices[&id(3)];
    verify_certificate(&aspk, &account(), &id(3), &device.certificate).unwrap();
    let label = device.label.as_slice();
    assert!(open_label(&EpochKeys::first(), &account(), &id(3), label).is_err());
    let label = open_label(mini_record.epoch_keys().unwrap(), &account(), &id(3), label);
    assert_eq!(label.unwrap(), "Mini");
    drop(state);

    // The machine taken out is removed.
    let left = ask(&air.api(&fake), &air.store, &account());
    assert!(matches!(left, Err(Error::Api(_))), "{left:?}");
}

#[test]
fn a_machine_left_out_reads_as_removed_when_the_server_still_answers_it() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let air = Machine::holder(4, "Air", &fake, &server, &keyed);
    account_devices::list(&air.client).unwrap();
    let plan = plan(&here.client).unwrap();
    // A key sealed for the first epoch, as a later rotation that left the
    // machine out leaves it.
    make(&here.client, &plan, &[], 2_000).unwrap();
    let plan = plan_again(&here);
    make(&here.client, &plan, &[id(4)], 3_000).unwrap();
    let mut state = server.state();
    state.removed.remove(&id(4));
    drop(state);
    let left = ask(&air.api(&fake), &air.store, &account());
    assert_eq!(left, Err(Error::Api(api::Error::DeviceRemoved)));
    assert_eq!(air.record().trusted().unwrap().epoch, 1);
}

fn plan_again(machine: &Machine) -> Plan {
    plan(&machine.client).unwrap()
}

#[test]
fn a_list_that_changed_meanwhile_keeps_nothing() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    Machine::holder(3, "Mini", &fake, &server, &keyed);
    server.state().devices_version += 1;
    assert_eq!(
        make(&here.client, &plan, &[], 2_000),
        Err(Error::Api(api::Error::DevicesChanged))
    );
    let record = here.record();
    assert_eq!(record.key().unwrap().as_bytes(), keyed.key.as_bytes());
    assert_eq!(record.trusted().unwrap().epoch, 1);
    assert!(!record.key_unshown());
}

#[test]
fn this_machine_is_never_taken_out() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    make(&here.client, &plan, &[id(2)], 2_000).unwrap();
    assert!(server.state().devices.contains_key(&id(2)));
    assert_eq!(here.record().trusted().unwrap().epoch, 2);
}

#[test]
fn the_key_shows_again_after_it_was_kept() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    assert_eq!(
        crate::account_keys::show::key_to_show(&here.store, &account()).unwrap(),
        None
    );
    let text = crate::account_keys::show::key_text(&here.store, &account())
        .unwrap()
        .unwrap();
    assert_eq!(*text, *keyed.key.to_text());
}

/// The machine as a fresh run of Chord finds it, on the same keychain.
fn restarted(machine: &Machine, fake: &Fake) -> Client {
    Client::new(BASE, fake.clone(), machine.store.clone()).unwrap()
}

fn assert_new_key_taken(machine: &Machine, server: &Server, keyed: &Keyed) {
    let record = machine.record();
    let key = record.key().unwrap();
    assert_ne!(key.as_bytes(), keyed.key.as_bytes());
    let aspk = key.derive(&account()).aspk();
    assert_eq!(server.state().keys.as_ref().unwrap().aspk, aspk);
    assert_eq!(record.trusted().unwrap().epoch, 2);
    assert_eq!(record.epoch_keys().unwrap().latest().epoch(), 2);
    assert!(record.pending_rotation().is_none());
    assert!(record.key_unshown(), "the new key waits to be shown");
    assert_eq!(record.rewrite(), Some(2));
}

#[test]
fn a_new_key_whose_answer_is_lost_is_taken_on_the_next_read() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&mini.client).unwrap();
    let plan = plan(&here.client).unwrap();
    server.state().lose.insert("account/keys/rotate".into());

    let made = make(&here.client, &plan, &[], 2_000);
    assert!(
        matches!(made, Err(Error::Api(api::Error::Unreachable(_)))),
        "{made:?}"
    );
    // The account took the new key; this machine holds it, pending.
    let record = here.record();
    assert_eq!(record.trusted().unwrap().epoch, 1);
    assert!(record.pending_rotation().is_some());
    assert!(record.key_only_here());
    drop(record);

    assert_eq!(
        ask(&here.api(&fake), &here.store, &account()),
        Ok(Keys::Held)
    );
    assert_new_key_taken(&here, &server, &keyed);
    // The other machine takes it up, and this one was not removed.
    assert_eq!(
        ask(&mini.api(&fake), &mini.store, &account()),
        Ok(Keys::Held)
    );
    assert_eq!(
        mini.record().key().unwrap().as_bytes(),
        here.record().key().unwrap().as_bytes()
    );
}

#[test]
fn a_new_key_the_account_took_survives_a_failed_save_and_a_restart() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    // The keychain takes nothing from the moment the request is sent, as
    // when Chord stops between the server's commit and the save.
    let keychain = here.keychain.clone();
    server.hook(move |sent| {
        if sent.path().ends_with("/account/keys/rotate") {
            keychain.stop_after(Some(0));
        }
    });
    assert!(make(&here.client, &plan, &[], 2_000).is_err());
    assert_eq!(server.state().keys.as_ref().unwrap().keyring.latest, 2);
    here.keychain.stop_after(None);

    let client = restarted(&here, &fake);
    let api = Api::of_sign_in(std::sync::Arc::new(client), fake.clone()).unwrap();
    assert_eq!(ask(&api, &here.store, &account()), Ok(Keys::Held));
    assert_new_key_taken(&here, &server, &keyed);
}

#[test]
fn a_new_key_never_sent_is_sent_again_on_the_next_read() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    // The rotation never arrives.
    lost(&server, || {
        assert!(make(&here.client, &plan, &[], 2_000).is_err());
    });
    assert_eq!(server.state().keys.as_ref().unwrap().keyring.latest, 1);
    assert!(here.record().pending_rotation().is_some());

    assert_eq!(
        ask(&here.api(&fake), &here.store, &account()),
        Ok(Keys::Held)
    );
    assert_new_key_taken(&here, &server, &keyed);
}

#[test]
fn a_pending_new_key_another_machine_beat_is_dropped() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    let ours = plan(&here.client).unwrap();
    let theirs = plan(&mini.client).unwrap();
    lost(&server, || {
        assert!(make(&here.client, &ours, &[], 2_000).is_err());
    });
    make(&mini.client, &theirs, &[], 2_100).unwrap();

    // The pending key is sent again, refused, and dropped; the key the
    // other machine made is taken up.
    assert_eq!(
        ask(&here.api(&fake), &here.store, &account()),
        Ok(Keys::Held)
    );
    let record = here.record();
    assert!(record.pending_rotation().is_none());
    assert_eq!(
        record.key().unwrap().as_bytes(),
        mini.record().key().unwrap().as_bytes()
    );
    assert_eq!(record.rewrite(), None);
}

#[test]
fn a_pending_new_key_that_left_out_the_machines_confirmed_is_the_one_made() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let _air = Machine::holder(4, "Air", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    server.state().lose.insert("account/keys/rotate".into());
    assert!(make(&here.client, &plan, &[id(4)], 2_000).is_err());

    make(&here.client, &plan, &[id(4)], 3_000).unwrap();
    assert_new_key_taken(&here, &server, &keyed);
    assert!(here.record().removed().contains(&id(4)));
}

#[test]
fn a_pending_new_key_that_left_out_other_machines_asks_for_the_plan_again() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let _mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    let _air = Machine::holder(4, "Air", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    server.state().lose.insert("account/keys/rotate".into());
    assert!(make(&here.client, &plan, &[id(4)], 2_000).is_err());

    // The user takes Mini out instead; the key that leaves Air out lands.
    assert_eq!(
        make(&here.client, &plan, &[id(3)], 3_000),
        Err(Error::MadeBefore)
    );
    assert_new_key_taken(&here, &server, &keyed);
    let record = here.record();
    assert!(record.removed().contains(&id(4)));
    assert!(!record.removed().contains(&id(3)));
    drop(record);

    // Planned again, Mini still holds the key, and a key that leaves it
    // out can be made.
    let plan = plan_again(&here);
    let mini = plan.machines.iter().find(|m| m.id == id(3)).unwrap();
    assert_eq!(mini.left_out, None);
    make(&here.client, &plan, &[id(3)], 4_000).unwrap();
    assert_eq!(here.record().trusted().unwrap().epoch, 3);
    assert!(here.record().removed().contains(&id(3)));
    assert!(server.state().removed.contains(&id(3)));
}

#[test]
fn a_pending_new_key_the_account_never_took_is_dropped_for_the_plan_confirmed() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let _mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    let _air = Machine::holder(4, "Air", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    // The rotation leaving Air out never arrives, and a machine joins.
    lost(&server, || {
        assert!(make(&here.client, &plan, &[id(4)], 2_000).is_err());
    });
    assert!(here.record().pending_rotation().is_some());
    let _book = Machine::holder(5, "Book", &fake, &server, &keyed);
    server.state().devices_version += 1;

    // The pending key is refused and dropped; the one made leaves Mini out.
    let plan = plan_again(&here);
    make(&here.client, &plan, &[id(3)], 3_000).unwrap();
    let record = here.record();
    assert!(record.pending_rotation().is_none());
    assert_eq!(record.trusted().unwrap().epoch, 2);
    assert!(record.removed().contains(&id(3)));
    assert!(!record.removed().contains(&id(4)));
    let aspk = record.key().unwrap().derive(&account()).aspk();
    drop(record);
    let state = server.state();
    assert_eq!(state.keys.as_ref().unwrap().aspk, aspk);
    assert!(state.removed.contains(&id(3)));
    assert!(!state.removed.contains(&id(4)));
}

#[test]
fn a_pending_new_key_comes_back_after_a_restart() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    server.state().lose.insert("account/keys/rotate".into());
    assert!(make(&here.client, &plan, &[], 2_000).is_err());
    let copy = AccountStore::new(here.keychain.copy(), here._home.path());
    let pending = copy.account(&account()).unwrap().unwrap();
    let pending = pending.pending_rotation().unwrap();
    assert_eq!(pending.epoch_key.epoch(), 2);
    assert!(serde_json::from_slice::<RotateKeys>(&pending.request).is_ok());
}

#[test]
fn a_new_key_whose_chain_does_not_verify_is_not_taken_up() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&mini.client).unwrap();
    let plan = plan(&here.client).unwrap();
    make(&here.client, &plan, &[], 2_000).unwrap();
    // The statement is not signed by the key the machine trusts.
    let mut state = server.state();
    let statement = &mut state.keys.as_mut().unwrap().rotations[0];
    statement.created += 1;
    drop(state);

    let asked = ask(&mini.api(&fake), &mini.store, &account()).unwrap();
    assert!(matches!(asked, Keys::NotHeld(_)), "{asked:?}");
    let record = mini.record();
    assert_eq!(record.key().unwrap().as_bytes(), keyed.key.as_bytes());
    assert_eq!(record.trusted().unwrap().epoch, 1);
}

#[test]
fn a_sealed_key_that_does_not_derive_the_new_aspk_is_refused() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&mini.client).unwrap();
    let plan = plan(&here.client).unwrap();
    make(&here.client, &plan, &[], 2_000).unwrap();
    // Another key, sealed to the machine as a rotation seals one.
    let dxk = mini.record().device_keys().unwrap().dxk_public();
    let other = AccountKey::generate();
    let sealed = rotation::seal_key_to(&other, &account(), &id(3), &dxk, 2).unwrap();
    server.state().sealed.insert(id(3), sealed);

    assert!(matches!(
        ask(&mini.api(&fake), &mini.store, &account()),
        Ok(Keys::NotHeld(_))
    ));
    assert!(mini.record().needs_setup());
    let record = mini.record();
    assert_eq!(record.key().unwrap().as_bytes(), keyed.key.as_bytes());
    assert_eq!(record.trusted().unwrap().epoch, 1);
}

/// Runs `then` once, the moment the rotation request reaches the server
/// and before it is answered.
fn on_rotate(server: &Server, then: impl Fn() + Send + Sync + 'static) {
    let once = std::sync::atomic::AtomicBool::new(false);
    server.hook(move |sent| {
        if sent.path().ends_with("/account/keys/rotate")
            && !once.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            then();
        }
    });
}

#[test]
fn a_read_while_a_new_key_is_made_leaves_the_sending_to_make() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    let api = here.api(&fake);
    let store = here.store.clone();
    let read = std::sync::Arc::new(Mutex::new(None));
    let seen = read.clone();
    on_rotate(&server, move || {
        *seen.lock().unwrap() = Some(ask(&api, &store, &account()));
    });

    make(&here.client, &plan, &[], 2_000).unwrap();
    assert_eq!(*read.lock().unwrap(), Some(Ok(Keys::Held)));
    assert_new_key_taken(&here, &server, &keyed);
}

#[test]
fn a_new_key_sent_twice_at_once_is_made_for_both() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    // Another process sends the same pending rotation beside this one's,
    // and its request is the one applied.
    let api = here.api(&fake);
    let store = here.store.clone();
    let beside = std::sync::Arc::new(Mutex::new(None));
    let seen = beside.clone();
    on_rotate(&server, move || {
        *seen.lock().unwrap() = Some(send_pending(&api, &store, &account()));
    });

    make(&here.client, &plan, &[], 2_000).unwrap();
    assert_eq!(*beside.lock().unwrap(), Some(Ok(Settled::Made)));
    assert_new_key_taken(&here, &server, &keyed);
}

#[test]
fn a_new_key_past_the_hourly_limit_stays_pending_until_the_next_hour() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let _mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    for made in 0..5 {
        make(&here.client, &plan_again(&here), &[], 2_000 + made).unwrap();
    }
    assert_eq!(here.record().trusted().unwrap().epoch, 6);

    // The sixth in the hour is refused with when to try again, and kept.
    let refused = make(&here.client, &plan_again(&here), &[], 2_100);
    assert_eq!(
        refused,
        Err(Error::Api(api::Error::RateLimited {
            retry_after: Some(std::time::Duration::from_secs(3_600 - 1_000)),
        }))
    );
    let record = here.record();
    assert_eq!(record.pending_rotation().unwrap().epoch_key.epoch(), 7);
    assert_eq!(record.trusted().unwrap().epoch, 6);
    drop(record);

    // Sent again at a read in the same hour, it is refused again and
    // still kept, with the keys it replaces held meanwhile.
    assert_eq!(
        ask(&here.api(&fake), &here.store, &account()),
        Ok(Keys::Held)
    );
    assert!(here.record().pending_rotation().is_some());
    let sent = |server: &Server| {
        server
            .state()
            .calls
            .iter()
            .filter(|(_, path)| path.ends_with("account/keys/rotate"))
            .count()
    };
    assert_eq!(sent(&server), 7);
    assert_eq!(server.state().keys.as_ref().unwrap().keyring.latest, 6);

    // In the next hour it lands.
    server.state().now = 3_600;
    assert_eq!(
        ask(&here.api(&fake), &here.store, &account()),
        Ok(Keys::Held)
    );
    let record = here.record();
    assert!(record.pending_rotation().is_none());
    assert_eq!(record.trusted().unwrap().epoch, 7);
    assert_eq!(server.state().keys.as_ref().unwrap().keyring.latest, 7);
}

#[test]
fn a_new_key_certifying_more_machines_than_the_account_has_is_refused() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let _mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    // Mini is gone from the account by the time the key is sent, with the
    // devices version as the plan read it.
    server.state().devices.remove(&id(3));
    assert_eq!(
        make(&here.client, &plan, &[], 2_000),
        Err(Error::Api(api::Error::DevicesChanged))
    );
    assert_eq!(here.record().trusted().unwrap().epoch, 1);
}

#[test]
fn a_new_key_from_an_epoch_the_account_left_is_refused_as_changed() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    server.state().keys.as_mut().unwrap().keyring.latest = 2;
    assert_eq!(
        make(&here.client, &plan, &[], 2_000),
        Err(Error::Api(api::Error::DevicesChanged))
    );
    assert_eq!(here.record().trusted().unwrap().epoch, 1);
}

/// `by` removes `removed` after `head`, as the API answers it.
fn removal(
    by: &Machine,
    certificate: &DeviceCertificate,
    removed: Id,
    head: &RemovalHead,
) -> RemovalStatement {
    let record = by.record();
    let keys = record.device_keys().unwrap();
    let by = certificate.device_id;
    let mut statement = sign_removal(keys, &account(), head, &removed, &by, 1_000);
    statement.by_certificate = Some(certificate.clone());
    statement
}

fn head_of(statement: &RemovalStatement) -> RemovalHead {
    statement.head(statement_hash(&account(), statement))
}

fn certificate(server: &Server, n: u8) -> DeviceCertificate {
    server.state().devices[&id(n)].certificate.clone()
}

/// Keeps `log` and `wanted` at `path`, as the relay's client or a host does
/// for the machine registered as device `n`.
fn keep(
    path: &std::path::Path,
    machine: &Machine,
    n: u8,
    log: &[RemovalStatement],
    wanted: &[(Id, RemovalHead)],
) {
    let aspk = machine.record().trusted().unwrap().aspk.clone();
    let mut held = RemovalLog::default();
    let taken = held.take(&account(), std::slice::from_ref(&aspk), log);
    assert_eq!(taken.added, log.len());
    let kept = KeptRemovals {
        log: held,
        device: id(n),
        aspks: vec![aspk],
        wanted: wanted.iter().copied().collect(),
    };
    save_removals(path, &account(), &kept).unwrap();
}

#[test]
fn a_device_with_a_signed_removal_made_elsewhere_is_left_out() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Air", &fake, &server, &keyed);
    Machine::holder(5, "Old", &fake, &server, &keyed);
    // A device certified under a key this machine never knew made the first.
    let other = AccountKey::generate().derive(&account());
    let record = mini.record();
    let keys = record.device_keys().unwrap();
    let unknown = certify(
        &other.ask,
        &account(),
        &id(3),
        &keys.dsk_public(),
        &keys.dxk_public(),
        1,
    );
    let first = removal(&mini, &unknown, id(5), &RemovalHead::EMPTY);
    let second = removal(&mini, &certificate(&server, 3), id(4), &head_of(&first));
    server.state().removals = vec![first, second];

    // The server goes on listing both.
    let plan = plan(&here.client).unwrap();
    assert_eq!(
        names(&plan),
        vec![
            ("Studio".into(), None),
            ("Mini".into(), None),
            ("Air".into(), Some(LeftOut::Removed)),
            ("Old".into(), Some(LeftOut::Removed)),
        ]
    );
    let unverified: Vec<bool> = plan.machines.iter().map(|m| m.unverified).collect();
    assert_eq!(unverified, [false, false, false, true]);
    make(&here.client, &plan, &[], 2_000).unwrap();
    let state = server.state();
    assert!(state.sealed.contains_key(&id(3)));
    assert!(!state.sealed.contains_key(&id(4)) && !state.sealed.contains_key(&id(5)));
    drop(state);
    assert!(here.record().removed().contains(&id(4)));
}

#[test]
fn a_removal_kept_on_this_machine_is_held_though_the_server_leaves_it_out() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Air", &fake, &server, &keyed);
    let statement = removal(&mini, &certificate(&server, 3), id(4), &RemovalHead::EMPTY);
    for path in [
        removals_path(here.store.folder()),
        host_removals_path(here.store.folder()),
    ] {
        keep(&path, &here, 2, std::slice::from_ref(&statement), &[]);
        let plan = plan_again(&here);
        assert_eq!(plan.machines[2].left_out, Some(LeftOut::Removed));
        // Kept for the device this machine was before it signed in again.
        keep(&path, &here, 9, std::slice::from_ref(&statement), &[]);
        assert_eq!(plan_again(&here).machines[2].left_out, None);
    }
}

#[test]
fn a_removal_kept_before_a_new_key_stands_after_it() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Air", &fake, &server, &keyed);
    let statement = removal(&mini, &certificate(&server, 3), id(4), &RemovalHead::EMPTY);
    let path = removals_path(here.store.folder());
    keep(&path, &here, 2, std::slice::from_ref(&statement), &[]);
    account_devices::list(&here.client).unwrap();
    // Another machine, which the removal never reached, makes a new key.
    let theirs = plan_again(&mini);
    make(&mini.client, &theirs, &[], 2_000).unwrap();
    assert_eq!(
        ask(&here.api(&fake), &here.store, &account()),
        Ok(Keys::Held)
    );
    assert_eq!(here.record().trusted().unwrap().epoch, 2);
    let plan = plan_again(&here);
    assert_eq!(plan.machines[2].left_out, Some(LeftOut::Removed));
}

#[test]
fn no_new_key_is_made_while_a_removal_is_withheld() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Air", &fake, &server, &keyed);
    let statement = removal(&mini, &certificate(&server, 3), id(4), &RemovalHead::EMPTY);
    let before = plan(&here.client).unwrap();

    // Mini said it holds a removal the server does not give.
    let path = host_removals_path(here.store.folder());
    keep(&path, &here, 2, &[], &[(id(3), head_of(&statement))]);
    assert_eq!(plan(&here.client).map(|_| ()), Err(Error::RemovalWithheld));
    assert_eq!(
        make(&here.client, &before, &[], 2_000),
        Err(Error::RemovalWithheld)
    );
    assert!(here.record().pending_rotation().is_none());
    assert_eq!(server.state().keys.as_ref().unwrap().keyring.latest, 1);

    // Given, it names a machine of the plan, which is made again.
    server.state().removals = vec![statement.clone()];
    assert_eq!(
        make(&here.client, &before, &[], 2_000),
        Err(Error::Api(api::Error::DevicesChanged))
    );
    let after = plan_again(&here);
    assert_eq!(after.machines[2].left_out, Some(LeftOut::Removed));
    make(&here.client, &after, &[], 2_000).unwrap();

    // A head counts only from a device that may still be opened.
    keep(&path, &here, 2, &[], &[(id(4), head_of(&statement))]);
    server.state().removals.clear();
    plan(&here.client).unwrap();
}

#[test]
fn a_pending_new_key_is_not_sent_again_while_a_removal_is_withheld() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    let plan = plan(&here.client).unwrap();
    lost(&server, || {
        assert!(make(&here.client, &plan, &[], 2_000).is_err());
    });
    let statement = removal(&mini, &certificate(&server, 3), id(4), &RemovalHead::EMPTY);
    let path = removals_path(here.store.folder());
    keep(&path, &here, 2, &[], &[(id(3), head_of(&statement))]);
    let api = here.api(&fake);
    assert_eq!(ask(&api, &here.store, &account()), Ok(Keys::Held));
    assert_eq!(server.state().keys.as_ref().unwrap().keyring.latest, 1);
    assert!(here.record().pending_rotation().is_some());

    server.state().removals = vec![statement];
    assert_eq!(ask(&api, &here.store, &account()), Ok(Keys::Held));
    assert_new_key_taken(&here, &server, &keyed);
}

/// A removal of `removed` the server made up, by a device certified under a
/// key the account never had.
fn forged(removed: Id) -> RemovalStatement {
    let keys = DeviceKeys::generate();
    let other = AccountKey::generate().derive(&account());
    let (dsk, dxk) = (keys.dsk_public(), keys.dxk_public());
    let certificate = certify(&other.ask, &account(), &id(9), &dsk, &dxk, 1);
    let head = RemovalHead::EMPTY;
    let mut statement = sign_removal(&keys, &account(), &head, &removed, &id(9), 1_000);
    statement.by_certificate = Some(certificate);
    statement
}

#[test]
fn a_pending_new_key_for_a_machine_removed_since_is_never_sent_again() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Air", &fake, &server, &keyed);
    let before = plan(&here.client).unwrap();
    let pend = || {
        lost(&server, || {
            assert!(make(&here.client, &before, &[], 2_000).is_err());
        });
        assert!(here.record().pending_rotation().is_some());
    };
    let latest = || server.state().keys.as_ref().unwrap().keyring.latest;
    let statement = removal(&mini, &certificate(&server, 3), id(4), &RemovalHead::EMPTY);

    // The server goes on listing Air, at the devices version the request
    // names, so that nothing but this machine keeps the key from Air.
    pend();
    server.state().removals = vec![statement.clone()];
    let api = here.api(&fake);
    assert_eq!(ask(&api, &here.store, &account()), Ok(Keys::Held));
    assert!(here.record().pending_rotation().is_none());
    assert_eq!(latest(), 1);

    // Made again, the plan confirmed before the removal is asked for anew,
    // and the one confirmed after it is made.
    server.state().removals.clear();
    pend();
    server.state().removals = vec![statement];
    let after = plan_again(&here);
    assert_eq!(after.machines[2].left_out, Some(LeftOut::Removed));
    make(&here.client, &after, &[], 3_000).unwrap();
    assert_new_key_taken(&here, &server, &keyed);
    let state = server.state();
    assert!(state.sealed.contains_key(&id(3)) && !state.sealed.contains_key(&id(4)));
    assert!(!state.devices.contains_key(&id(4)));
}

#[test]
fn a_pending_new_key_the_account_took_before_a_removal_is_kept() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Air", &fake, &server, &keyed);
    let before = plan(&here.client).unwrap();
    let statement = removal(&mini, &certificate(&server, 3), id(4), &RemovalHead::EMPTY);
    server.state().lose.insert("account/keys/rotate".into());
    assert!(make(&here.client, &before, &[], 2_000).is_err());
    server.state().removals = vec![statement];

    // It is the account's key now, and a next one leaves Air out.
    assert_eq!(
        make(&here.client, &before, &[id(4)], 3_000),
        Err(Error::MadeBefore)
    );
    assert_new_key_taken(&here, &server, &keyed);
    let after = plan_again(&here);
    assert_eq!(after.machines[2].left_out, Some(LeftOut::Removed));
    make(&here.client, &after, &[], 4_000).unwrap();
    assert!(!server.state().devices.contains_key(&id(4)));
}

#[test]
fn a_machine_a_removal_names_is_told_it_was_removed() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    let before = plan(&here.client).unwrap();
    let statement = removal(&mini, &certificate(&server, 3), id(2), &RemovalHead::EMPTY);
    server.state().removals = vec![statement];
    assert_eq!(plan(&here.client).map(|_| ()), Err(Error::Removed));
    assert_eq!(make(&here.client, &before, &[], 2_000), Err(Error::Removed));
    assert!(here.record().pending_rotation().is_none());
}

#[test]
fn a_forged_removal_does_not_silence_the_head_its_device_holds() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    Machine::holder(4, "Air", &fake, &server, &keyed);
    // Mini removed Air. The server withholds it and makes up one of Mini.
    let statement = removal(&mini, &certificate(&server, 3), id(4), &RemovalHead::EMPTY);
    let path = removals_path(here.store.folder());
    keep(&path, &here, 2, &[], &[(id(3), head_of(&statement))]);
    server.state().removals = vec![forged(id(3))];
    assert_eq!(plan(&here.client).map(|_| ()), Err(Error::RemovalWithheld));
}

#[test]
fn a_rename_made_while_a_new_key_is_taken_up_is_kept() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let mini = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&mini.client).unwrap();
    let plan = plan(&here.client).unwrap();
    make(&here.client, &plan, &[], 2_000).unwrap();

    // Another device renames the Mini between the label its taking up
    // reads and the one it writes.
    let renamed = Bytes::from(seal_label(
        here.record().epoch_keys().unwrap(),
        &account(),
        &id(3),
        "Home Mini",
    ));
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hooked = server.clone();
    let counted = reads.clone();
    server.hook(move |sent| {
        if sent.method != crate::account_signin::http::Method::Get || sent.path() != "/v1/devices" {
            return;
        }
        if counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            hooked.state().devices.get_mut(&id(3)).unwrap().label = renamed.clone();
        }
    });
    assert_eq!(
        ask(&mini.api(&fake), &mini.store, &account()).unwrap(),
        Keys::Held
    );
    assert!(reads.load(std::sync::atomic::Ordering::SeqCst) >= 2);

    let state = server.state();
    let label = state.devices[&id(3)].label.as_slice();
    let label = open_label(
        mini.record().epoch_keys().unwrap(),
        &account(),
        &id(3),
        label,
    );
    assert_eq!(label.unwrap(), "Home Mini");
}

#[test]
fn an_old_account_key_cannot_authorize_a_rival_rotation() {
    for attack in [
        "stripped",
        "substituted",
        "unknown",
        "removed",
        "log",
        "missing",
    ] {
        let (fake, server, keyed) = world();
        let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
        let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
        account_devices::list(&away.client).unwrap();
        let rogue = Machine::holder(4, "Rival", &fake, &server, &keyed);
        // A later device list can carry a valid certificate made with
        // the compromised account key before the service shows the fork.
        account_devices::list(&away.client).unwrap();
        let maker = if attack == "unknown" { &rogue } else { &here };
        if attack == "missing" {
            let withheld = server.state().devices.remove(&id(2)).unwrap();
            account_devices::list(&away.client).unwrap();
            server.state().devices.insert(id(2), withheld);
            account_devices::list(&away.client).unwrap();
        }
        if attack == "removed" {
            away.store
                .update(&account(), |record| {
                    let mut removed = RemovedDevices::default();
                    removed.insert(id(2));
                    record.remember_removed(&removed);
                    Ok(())
                })
                .unwrap();
        }
        if attack == "log" {
            let removed = removal(&away, &certificate(&server, 3), id(2), &RemovalHead::EMPTY);
            keep(
                &host_removals_path(away.store.folder()),
                &away,
                3,
                &[removed],
                &[],
            );
        }
        make(&maker.client, &plan(&maker.client).unwrap(), &[], 2_000).unwrap();
        {
            let mut state = server.state();
            let statement = &mut state.keys.as_mut().unwrap().rotations[0];
            assert!(statement.device_proof.is_some());
            match attack {
                "stripped" => statement.device_proof = None,
                "substituted" => {
                    rotation::approve(statement, id(2), rogue.record().device_keys().unwrap())
                }
                _ => {}
            }
            crate::account_crypto::hybrid::verify_hybrid(
                &keyed.keys.aspk,
                &statement.signing_bytes(),
                &statement.signature,
            )
            .unwrap();
        }
        assert!(
            matches!(
                ask(&away.api(&fake), &away.store, &account()),
                Ok(Keys::NotHeld(_))
            ),
            "{attack}"
        );
        let record = away.record();
        assert!(record.needs_setup());
        assert_eq!(record.key().unwrap().as_bytes(), keyed.key.as_bytes());
        assert_eq!(record.trusted().unwrap().epoch, 1);
        assert!(server
            .state()
            .calls
            .iter()
            .all(|(_, path)| !path.ends_with("sealed-key")));
    }
}

#[test]
fn a_beta_rotation_needs_setup_and_then_becomes_trusted_history() {
    use crate::account_join::{self, approve};
    for by_code in [false, true] {
        let (fake, server, keyed) = world();
        let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
        let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
        account_devices::list(&away.client).unwrap();
        server.state().legacy_rotations = true;
        let old = plan(&here.client).unwrap();
        assert!(!old.device_proof);
        make(&here.client, &old, &[], 2_000).unwrap();
        assert!(!here.record().needs_setup());
        let Keys::NotHeld(keys) = ask(&away.api(&fake), &away.store, &account()).unwrap() else {
            panic!("unsigned rotation followed")
        };
        assert!(keys.rotations[0].device_proof.is_none());
        let client = restarted(&away, &fake);
        assert!(client.store().load().unwrap().unwrap().needs_setup());
        if by_code {
            let mut joining =
                account_join::start_pairing(&client, &keys, Platform::Macos, 1_000).unwrap();
            let seen = here.api(&fake).pairing(joining.pairing()).unwrap();
            approve::approve(&here.client, &seen, &joining.code(), 1_000).unwrap();
            assert_eq!(
                account_join::poll_pairing(&client, &mut joining, "Mini", Platform::Macos, 1_001)
                    .unwrap(),
                account_join::Status::Joined
            );
        } else {
            let text = here.record().key().unwrap().to_text();
            account_join::join_with_key(&client, &text, &keys, "Mini", Platform::Macos).unwrap();
        }
        assert!(!away.record().needs_setup());
        account_devices::list(&client).unwrap();
        assert_eq!(away.record().trusted(), here.record().trusted());
        server.state().legacy_rotations = false;
        make(&here.client, &plan(&here.client).unwrap(), &[], 2_100).unwrap();
        let json = serde_json::to_vec(server.state().keys.as_ref().unwrap()).unwrap();
        let beta: chord_account_wire_beta::AccountKeys = serde_json::from_slice(&json).unwrap();
        assert_eq!(beta.rotations.len(), 2);
        assert_eq!(
            serde_json::to_value(beta.aspk).unwrap(),
            serde_json::to_value(&here.record().trusted().unwrap().aspk).unwrap()
        );
        assert_eq!(
            ask(&away.api(&fake), &away.store, &account()).unwrap(),
            Keys::Held
        );
        assert_eq!(away.record().trusted(), here.record().trusted());
    }
}

fn signs_in_again(m: &Machine, n: u8) {
    m.store
        .update(&account(), |r| {
            r.drop_session();
            r.set_tokens(tokens(n));
            Ok(())
        })
        .unwrap();
    account_devices::register_again(&m.client, &Keys::Held, "Again", Platform::Macos).unwrap();
}

#[test]
fn signing_in_again_does_not_trust_a_new_peer() {
    let (fake, server, keyed) = world();
    let _here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    let rogue = Machine::holder(4, "Rival", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    assert!(!away.record().known.contains_key(&id(4)));
    signs_in_again(&away, 5);
    account_devices::list(&away.client).unwrap();
    assert!(!away.record().known.contains_key(&id(4)));
    assert!(away.record().known.contains_key(&id(5)));
    make(&rogue.client, &plan(&rogue.client).unwrap(), &[], 2_000).unwrap();
    let got = ask(&away.api(&fake), &away.store, &account()).unwrap();
    assert!(matches!(got, Keys::NotHeld(_)));
    assert_eq!(away.record().trusted().unwrap().epoch, 1);
}

#[test]
fn a_sealed_key_ahead_of_the_list_retries_without_pausing() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    make(&here.client, &plan(&here.client).unwrap(), &[], 2_000).unwrap();
    let second = server.state().keys.clone();
    make(&here.client, &plan(&here.client).unwrap(), &[], 2_100).unwrap();
    let third = server.state().keys.clone();
    server.state().keys = second;
    let a = ask(&away.api(&fake), &away.store, &account());
    assert!(matches!(a, Err(Error::Api(api::Error::SessionChanged))));
    assert!(!away.record().needs_setup());
    server.state().keys = third.clone();
    server.state().keys.as_mut().unwrap().rotations[0].device_proof = None;
    assert!(matches!(
        ask(&away.api(&fake), &away.store, &account()),
        Ok(Keys::NotHeld(_))
    ));
    assert!(away.record().needs_setup());
    server.state().keys = third;
    let b = ask(&away.api(&fake), &away.store, &account());
    assert!(matches!(b, Ok(Keys::Held)));
    assert!(!away.record().needs_setup());
}

#[test]
fn setup_rejects_the_held_key_at_a_later_epoch() {
    let (fake, server, keyed) = world();
    let _here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    let rogue = Machine::holder(4, "Rival", &fake, &server, &keyed);
    make(&rogue.client, &plan(&rogue.client).unwrap(), &[], 2_000).unwrap();
    ask(&away.api(&fake), &away.store, &account()).unwrap();
    assert!(away.record().needs_setup());
    let old = keyed.key.derive(&account());
    let epochs = keyed.epochs.next().next();
    server.state().keys = Some(AccountKeys {
        aspk: old.aspk(),
        keyring: keyring::seal(&old.kek, &account(), &epochs),
        rotations: Vec::new(),
    });
    let Keys::NotHeld(keys) = ask(&away.api(&fake), &away.store, &account()).unwrap() else {
        panic!()
    };
    let r = crate::account_join::join_with_key(
        &away.client,
        &keyed.key.to_text(),
        &keys,
        "Mini",
        Platform::Macos,
    );
    let rec = away.record();
    assert!(matches!(r, Err(crate::account_join::Error::OlderKey)));
    assert_eq!(rec.trusted().unwrap().epoch, 1);
    assert!(matches!(
        crate::account_join::start_pairing(&away.client, &keys, Platform::Macos, 3000),
        Err(crate::account_join::Error::OlderKey)
    ));
}

#[test]
fn setup_remembers_an_earlier_signing_key_across_reads() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    make(&here.client, &plan(&here.client).unwrap(), &[], 2_000).unwrap();
    assert_eq!(
        ask(&away.api(&fake), &away.store, &account()).unwrap(),
        Keys::Held
    );
    let mut stale = keyed.keys.clone();
    stale.keyring.latest = 3;
    server.state().keys = Some(stale.clone());
    assert!(matches!(
        ask(&away.api(&fake), &away.store, &account()),
        Ok(Keys::NotHeld(_))
    ));
    assert!(matches!(
        crate::account_join::start_pairing(&away.client, &stale, Platform::Macos, 3000),
        Err(crate::account_join::Error::OlderKey)
    ));
    assert!(matches!(
        crate::account_join::join_with_key(
            &away.client,
            &keyed.key.to_text(),
            &stale,
            "Mini",
            Platform::Macos
        ),
        Err(crate::account_join::Error::OlderKey)
    ));
    assert!(away.record().needs_setup());
}

#[test]
fn a_paused_machine_cannot_open_mail_or_add_a_phone() {
    let (fake, server, keyed) = world();
    let _here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    let rogue = Machine::holder(4, "Rival", &fake, &server, &keyed);
    let listed = server.state().devices.clone();
    make(&rogue.client, &plan(&rogue.client).unwrap(), &[], 2_000).unwrap();
    ask(&away.api(&fake), &away.store, &account()).unwrap();
    server.state().devices = listed;
    assert!(away.record().needs_setup());
    let letters = crate::account_mail::Letters::open(&away.client);
    assert!(matches!(letters, Err(api::Error::NotSignedIn)));
    assert!(matches!(
        crate::account_phone::desktop::open(&away.client, "Mini"),
        Err(crate::account_phone::Error::KeysNotHeld)
    ));
}

#[test]
fn a_verified_rotation_introduces_the_next_signer() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    let air = Machine::holder(4, "Air", &fake, &server, &keyed);
    account_devices::list(&air.client).unwrap();
    account_devices::list(&here.client).unwrap();
    make(&here.client, &plan(&here.client).unwrap(), &[], 2_000).unwrap();
    let a = ask(&away.api(&fake), &away.store, &account()).unwrap();
    ask(&air.api(&fake), &air.store, &account()).unwrap();
    account_devices::list(&away.client).unwrap();
    assert_eq!(a, Keys::Held);
    assert!(away.record().known.contains_key(&id(4)));
    make(&air.client, &plan(&air.client).unwrap(), &[], 2_100).unwrap();
    ask(&away.api(&fake), &away.store, &account()).unwrap();
    assert!(!away.record().needs_setup());
    assert_eq!(away.record().trusted().unwrap().epoch, 3);
}

#[test]
fn a_new_registration_is_unknown_to_an_away_machine() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    signs_in_again(&here, 5);
    make(&here.client, &plan(&here.client).unwrap(), &[], 2_000).unwrap();
    ask(&away.api(&fake), &away.store, &account()).unwrap();
    assert!(away.record().needs_setup());
}

#[test]
fn the_exact_held_key_clears_a_false_pause() {
    let (fake, server, keyed) = world();
    let _here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    let rival = AccountKey::generate().derive(&account());
    server.state().keys = Some(AccountKeys {
        aspk: rival.aspk(),
        keyring: keyring::seal(&rival.kek, &account(), &EpochKeys::first().next()),
        rotations: Vec::new(),
    });
    ask(&away.api(&fake), &away.store, &account()).unwrap();
    assert!(away.record().needs_setup());
    let mut changed = keyed.keys.clone();
    changed.keyring = keyring::seal(
        &keyed.key.derive(&account()).kek,
        &account(),
        &EpochKeys::first(),
    );
    server.state().keys = Some(changed);
    assert!(matches!(
        ask(&away.api(&fake), &away.store, &account()),
        Ok(Keys::NotHeld(_))
    ));
    assert!(away.record().needs_setup());
    server.state().keys = Some(keyed.keys.clone());
    let a = ask(&away.api(&fake), &away.store, &account()).unwrap();
    assert_eq!(a, Keys::Held);
    assert!(!away.record().needs_setup());
    assert!(away.record().known.contains_key(&id(2)));
}

#[test]
fn missing_roster_keeps_signers_until_the_next_verified_listing() {
    let (fake, server, keyed) = world();
    let here = Machine::holder(2, "Studio", &fake, &server, &keyed);
    let away = Machine::holder(3, "Mini", &fake, &server, &keyed);
    account_devices::list(&away.client).unwrap();
    make(&here.client, &plan(&here.client).unwrap(), &[], 2_000).unwrap();
    server.state().unreachable.insert("devices".into());
    let a = ask(&away.api(&fake), &away.store, &account());
    assert_eq!(a, Ok(Keys::Held));
    assert!(away.record().refresh_signers);
    assert!(away.record().known.contains_key(&id(2)));
    server.state().unreachable.clear();
    make(&here.client, &plan(&here.client).unwrap(), &[], 2_100).unwrap();
    let b = ask(&away.api(&fake), &away.store, &account());
    assert_eq!(b, Ok(Keys::Held));
    assert!(!away.record().needs_setup());
    assert!(!away.record().refresh_signers);
}
