use super::*;

use chord_link::account_api::fake::{clock::FakeClock, machine::id, server::Server, Fake, BASE};
use chord_link::account_crypto::{
    device::{certify, DeviceKeys},
    envelope::{seal_label, seal_record},
    key::AccountKey,
    keyring::EpochKeys,
    rotation::ChainEnd,
    wire::{Bytes, Device, Platform, Record},
};
use chord_link::account_store::{keychain::MemoryKeychain, AccountStore};
use chord_link::account_sync::body::Body;

struct Rig {
    folder: std::path::PathBuf,
    client: Client,
    fake: Fake,
    server: Server,
    keychain: MemoryKeychain,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Rig {
    fn ready(&self) {
        // The local double serves the same trusted epoch the phone already holds.
        let held = self.client.store().load().unwrap().unwrap();
        let derived = held.key().unwrap().derive(held.id());
        self.server.state().keys = Some(chord_link::account_crypto::wire::AccountKeys {
            aspk: derived.aspk(),
            keyring: chord_link::account_crypto::keyring::seal(
                &derived.kek,
                held.id(),
                held.epoch_keys().unwrap(),
            ),
            rotations: vec![],
        });
    }

    fn new() -> Self {
        let mut unique = [0; 16];
        getrandom::fill(&mut unique).unwrap();
        let folder = std::env::temp_dir().join(format!("chord-notification-{unique:x?}"));
        std::fs::create_dir(&folder).unwrap();
        let keychain = MemoryKeychain::default();
        let store = AccountStore::new(keychain.clone(), &folder);
        store.enter(&id(1)).unwrap();
        let key = AccountKey::generate();
        let epochs = EpochKeys::first();
        let keys = DeviceKeys::generate();
        let device = Device {
            id: id(5),
            certificate: certify(
                &key.derive(&id(1)).ask,
                &id(1),
                &id(5),
                &keys.dsk_public(),
                &keys.dxk_public(),
                15,
            ),
            label: Bytes::from(seal_label(&epochs, &id(1), &id(5), "fixture")),
            platform: Platform::Android,
            chord_version: "1.0.0".into(),
            registered: 23,
            last_seen: 47,
            current: false,
            added_by: Some(id(2)),
        };
        let sealed = seal_record(
            &epochs,
            &RecordPlace {
                account: &id(1),
                kind: "look",
                id: "main",
                version: 1,
                schema: 1,
            },
            &Body::default().to_json(),
        )
        .unwrap();
        store
            .update(&id(1), |record| {
                let aspk = key.derive(&id(1)).aspk();
                record.set_key(key);
                record.set_chain(ChainEnd { epoch: 1, aspk }, epochs)?;
                record.set_device(id(5), keys);
                Ok(())
            })
            .unwrap();
        let fake = Fake::default();
        let server = Server::default();
        server.serve(&fake);
        {
            let mut state = server.state();
            state.now = 1_800_000_000;
            state.devices.insert(id(5), device);
            state.put_raw(Record {
                kind: "look".into(),
                id: "main".into(),
                version: 1,
                schema: 1,
                updated: 1,
                updated_by: id(2),
                chord_version: String::new(),
                size: sealed.len() as u64,
                deleted: false,
                body: Some(Bytes(sealed)),
            });
        }
        let client =
            Client::phone(BASE, fake.clone(), store, FakeClock::at(1_800_000_000)).unwrap();
        Self {
            folder,
            client,
            fake,
            server,
            keychain,
        }
    }
}

#[test]
fn a_small_caller_can_run_the_whole_proof() {
    let rig = Rig::new();
    rig.ready();
    // Direct debug fetch overflows 1 MiB during renewal on arm64 macOS.
    // Keep setup off the small stack so only the worker boundary is tested.
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || run(move || fetch(&rig.client, |_| {})))
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
}

#[test]
fn a_worker_panic_returns_a_constant_failure() {
    assert_eq!(run(|| panic!()), Err("failed"));
}

#[test]
fn a_cold_client_renews_fetches_one_record_and_decrypts_without_a_cache_writer() {
    let rig = Rig::new();
    rig.ready();
    let mut steps = vec![];
    fetch(&rig.client, |step| steps.push(step)).unwrap();
    assert_eq!(
        steps,
        [
            "stores_open",
            "renew_start",
            "renew_done",
            "keys_start",
            "keys_done",
            "fetch_start",
            "fetch_done",
            "decrypt_start",
            "decrypt_done"
        ]
    );
    let first_tickets = rig
        .fake
        .sent()
        .iter()
        .filter(|s| s.path() == "/v1/device-tickets")
        .count();
    assert_eq!(first_tickets, 1);
    fetch(&rig.client, |_| {}).unwrap();
    assert_eq!(
        rig.fake
            .sent()
            .iter()
            .filter(|s| s.path() == "/v1/device-tickets")
            .count(),
        2,
        "fresh foreground tokens still exercise renewal"
    );
    assert_eq!(
        rig.fake
            .sent()
            .iter()
            .filter(|s| s.path() == "/v1/records/look/main")
            .count(),
        2
    );
    assert!(!rig.folder.join("records.json").exists());
}

#[test]
fn unfinished_sign_out_does_not_make_a_network_call() {
    let rig = Rig::new();
    std::fs::write(rig.folder.join("leaving"), b"sign-out").unwrap();
    assert_eq!(fetch(&rig.client, |_| {}), Err("unsettled"));
    assert!(rig.fake.sent().is_empty());
}

#[test]
fn exhausted_network_budget_sends_nothing() {
    let fake = Fake::default();
    let bounded = Bounded {
        http: fake.clone(),
        until: Instant::now(),
    };
    assert!(bounded.send(&Request::get(BASE)).is_err());
    assert!(fake.sent().is_empty());
}

#[test]
fn independent_stores_serialize_ticket_renewal_and_keep_the_result() {
    use std::sync::{Arc, Barrier};
    let rig = Rig::new();
    let ready = Arc::new(Barrier::new(3));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let store = AccountStore::new(rig.keychain.clone(), &rig.folder);
            let client =
                Client::phone(BASE, rig.fake.clone(), store, FakeClock::at(1_800_000_000)).unwrap();
            let ready = ready.clone();
            std::thread::spawn(move || {
                ready.wait();
                client.access_token().unwrap()
            })
        })
        .collect();
    ready.wait();
    let tokens: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert_eq!(tokens[0], tokens[1]);
    assert_eq!(
        rig.fake
            .sent()
            .iter()
            .filter(|s| s.path() == "/v1/device-tickets")
            .count(),
        1
    );
    let saved = rig.client.store().load().unwrap().unwrap();
    assert_eq!(saved.tokens().unwrap().access(), tokens[0].as_str());
    assert_eq!(saved.ticket_time(), Some(1_800_000_000));
}

#[test]
fn a_failed_renewal_never_reaches_fetch_or_decryption() {
    let rig = Rig::new();
    rig.server.state().offline = true;
    let mut steps = vec![];
    assert_eq!(
        fetch(&rig.client, |step| steps.push(step)),
        Err("renew_failed")
    );
    assert_eq!(steps, ["stores_open", "renew_start"]);
    assert!(!rig.folder.join("records.json").exists());
}

#[test]
fn a_record_that_cannot_be_opened_never_finishes_decryption() {
    let rig = Rig::new();
    rig.ready();
    rig.server
        .state()
        .records
        .get_mut(&("look".into(), "main".into()))
        .unwrap()
        .body = Some(Bytes(vec![0; 64]));
    let mut steps = vec![];
    assert_eq!(
        fetch(&rig.client, |step| steps.push(step)),
        Err("decrypt_failed")
    );
    assert_eq!(steps.last(), Some(&"decrypt_start"));
    assert!(!steps.contains(&"decrypt_done"));
}
