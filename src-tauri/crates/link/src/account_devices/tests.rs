use super::*;
use crate::account_api::{
    self,
    fake::{
        machine::{id, tokens, World},
        server::{Gate, Server},
        BASE,
    },
};
use crate::account_crypto::{
    device::verify_certificate,
    keyring,
    wire::{AccountKeys, Device, DeviceList, Platform, RegisterDevice, RemovalPage},
};
use crate::account_phone::tests::{paired_phone, rotate};
use crate::account_signin::{http::Method, Client, UnkeptKey};
use crate::account_store::AccountStore;
use serde_json::json;
use std::sync::{Arc, Mutex};
#[test]
fn listing_opens_labels_and_preserves_metadata_with_one_bad_label() {
    let w = World::new();
    let mut bad = w.device(3, "broken");
    bad.label.0[30] ^= 1;
    w.fake.answer(
        200,
        &DeviceList {
            rotation_device_proof: None,
            devices: vec![w.device(2, "personal-machine-name"), bad],
            version: 91,
            removals: Default::default(),
        },
    );
    let result = list(&w.client).unwrap();
    assert_eq!(result.version, 91);
    let d = &result.devices[0];
    assert_eq!(d.label.as_ref().unwrap().as_str(), "personal-machine-name");
    assert_eq!(
        (d.platform, d.registered, d.last_seen, d.current),
        (Platform::Windows, 23, 47, true)
    );
    assert_eq!(d.chord_version, "2.3.4");
    assert!(result.devices[1].label.is_err());
    assert!(!format!("{result:?}").contains("personal-machine-name"));
}
/// The answers to the two reads a removal makes before it signs, of the
/// devices and of the log: a log with nothing in it.
fn empty_list() -> Vec<u8> {
    serde_json::to_vec(&DeviceList::default()).unwrap()
}
fn empty_log() -> Vec<u8> {
    serde_json::to_vec(&RemovalPage::default()).unwrap()
}
fn empty_read(path: &str) -> Vec<u8> {
    if path.contains("/removals") {
        empty_log()
    } else {
        empty_list()
    }
}
#[test]
fn removal_remembers_intent_and_refuses_both_local_ids() {
    let w = World::new();
    assert_eq!(remove(&w.client, &id(2)), Err(Error::ThisMachine));
    assert!(w.fake.sent().is_empty());
    w.fake
        .bytes(200, &empty_list())
        .bytes(200, &empty_log())
        .empty(204);
    remove(&w.client, &id(3)).unwrap();
    assert!(w.record().removed().contains(&id(3)));
    assert_eq!(w.fake.last().path(), format!("/v1/devices/{}", id(3)));
    w.fake.fail();
    assert!(remove(&w.client, &id(4)).is_err());
    assert!(w.record().removed().contains(&id(4)));
    w.fake
        .bytes(200, &empty_list())
        .bytes(200, &empty_log())
        .answer(404, &json!({"error":"not_found"}));
    remove(&w.client, &id(4)).unwrap();
    w.store
        .update(&id(1), |r| {
            r.set_tokens(tokens(5));
            Ok(())
        })
        .unwrap();
    assert_eq!(remove(&w.client, &id(2)), Err(Error::ThisMachine));
    assert_eq!(remove(&w.client, &id(5)), Err(Error::ThisMachine));
}
#[test]
fn listing_keeps_session_drop_on_error() {
    let w = World::new();
    w.fake.answer(401, &json!({"error":"device_revoked"}));
    assert_eq!(
        list(&w.client).unwrap_err(),
        Error::Api(account_api::Error::DeviceRemoved)
    );
    w.assert_session_dropped();
}
#[test]
fn two_runs_register_the_token_id_and_retire_the_previous_id() {
    for _ in 0..4 {
        let w = World::new();
        w.store
            .update(&id(1), |r| {
                r.set_tokens(tokens(3));
                r.drop_session();
                r.set_tokens(tokens(3));
                Ok(())
            })
            .unwrap();
        let registered = Arc::new(Mutex::new(Vec::<RegisterDevice>::new()));
        let registrations = registered.clone();
        let aspk = w.record().trusted().unwrap().aspk.clone();
        let (posted, first_post) = std::sync::mpsc::channel();
        let (started, second_started) = std::sync::mpsc::channel();
        w.fake.serve(move |sent| {
            if sent.method == Method::Post {
                posted.send(()).unwrap();
                second_started.recv().unwrap();
                let request: RegisterDevice =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                verify_certificate(
                    &aspk,
                    &id(1),
                    &request.certificate.device_id,
                    &request.certificate,
                )
                .unwrap();
                registrations.lock().unwrap().push(request.clone());
                let device = Device {
                    id: request.certificate.device_id,
                    certificate: request.certificate,
                    platform: request.platform,
                    chord_version: request.chord_version,
                    label: request.label,
                    registered: 1,
                    last_seen: 2,
                    current: true,
                    added_by: None,
                    collects_messages: false,
                    collects_parts: false,
                };
                Ok((201, serde_json::to_vec(&device).unwrap()))
            } else if sent.method == Method::Get {
                Ok((200, empty_read(sent.path())))
            } else {
                Ok((204, Vec::new()))
            }
        });
        std::thread::scope(|scope| {
            let first_client = Client::new(
                BASE,
                w.fake.clone(),
                AccountStore::new(w.chain.clone(), w.home.path()),
            )
            .unwrap();
            let first = scope.spawn(move || {
                register_again(
                    &first_client,
                    &crate::account_keys::Keys::Held,
                    "private-name",
                    Platform::Macos,
                )
                .unwrap()
            });
            first_post.recv().unwrap();
            let second_client = Client::new(
                BASE,
                w.fake.clone(),
                AccountStore::new(w.chain.clone(), w.home.path()),
            )
            .unwrap();
            let second = scope.spawn(move || {
                started.send(()).unwrap();
                register_again(
                    &second_client,
                    &crate::account_keys::Keys::Held,
                    "private-name",
                    Platform::Macos,
                )
                .unwrap();
            });
            first.join().unwrap();
            second.join().unwrap();
        });
        assert_eq!(registered.lock().unwrap().len(), 1);
        let r = w.record();
        assert_eq!(r.device(), Some(&id(3)));
        assert!(r.removed().contains(&id(2)));
        assert_eq!(
            registered.lock().unwrap().last().unwrap().certificate.dsk,
            r.device_keys().unwrap().dsk_public()
        );
        assert_eq!(
            w.fake
                .sent()
                .iter()
                .filter(|s| s.method == Method::Delete)
                .count(),
            1
        );
    }
}

#[test]
fn lost_registration_answers_reuse_durable_device_keys() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.drop_session();
            r.set_tokens(tokens(3));
            Ok(())
        })
        .unwrap();
    let requests = Arc::new(Mutex::new(Vec::<RegisterDevice>::new()));
    let seen = requests.clone();
    w.fake.serve(move |sent| {
        let request: RegisterDevice = serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
        seen.lock().unwrap().push(request);
        Err(crate::account_signin::http::Failure("answer lost".into()))
    });
    assert!(register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux
    )
    .is_err());
    let pending = w.record().pending_device.take().unwrap();
    assert_eq!(pending.device, id(3));
    let first = requests.lock().unwrap()[0].clone();
    assert_eq!(pending.keys.dsk_public(), first.certificate.dsk);
    assert_eq!(pending.keys.dxk_public(), first.certificate.dxk);
    assert_eq!(w.record().device(), Some(&id(2)));
    w.fake.serve(|sent| {
        if sent.method == Method::Post {
            let request: RegisterDevice =
                serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
            let device = Device {
                id: id(3),
                certificate: request.certificate,
                platform: request.platform,
                chord_version: request.chord_version,
                label: request.label,
                registered: 1,
                last_seen: 2,
                current: true,
                added_by: None,
                collects_messages: false,
                collects_parts: false,
            };
            Ok((201, serde_json::to_vec(&device).unwrap()))
        } else if sent.method == Method::Get {
            Ok((200, empty_read(sent.path())))
        } else {
            Ok((
                404,
                serde_json::to_vec(&json!({"error":"not_found"})).unwrap(),
            ))
        }
    });
    register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux,
    )
    .unwrap();
    let r = w.record();
    assert!(r.pending_device.is_none());
    assert_eq!(r.device_keys().unwrap().dxk_public(), first.certificate.dxk);
    assert_eq!(r.device(), Some(&id(3)));
    assert!(r.removed().contains(&id(2)));
}

#[test]
fn a_failed_old_device_removal_keeps_its_id_for_retry() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.set_tokens(tokens(3));
            Ok(())
        })
        .unwrap();
    w.fake.serve(|sent| {
        if sent.method == Method::Post {
            let request: RegisterDevice =
                serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
            Ok((
                201,
                serde_json::to_vec(&Device {
                    id: id(3),
                    certificate: request.certificate,
                    platform: request.platform,
                    chord_version: request.chord_version,
                    label: request.label,
                    registered: 1,
                    last_seen: 2,
                    current: true,
                    added_by: None,
                    collects_messages: false,
                    collects_parts: false,
                })
                .unwrap(),
            ))
        } else {
            Err(crate::account_signin::http::Failure("answer lost".into()))
        }
    });
    assert!(register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux
    )
    .is_err());
    let r = w.record();
    assert_eq!(r.device(), Some(&id(2)));
    assert!(r.removed().contains(&id(2)) && r.pending_device.is_some());
}

#[test]
fn replacement_registration_no_keys_keeps_the_fresh_sign_in() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.set_tokens(tokens(3));
            Ok(())
        })
        .unwrap();
    w.fake.answer(404, &json!({"error":"no_keys"}));
    assert_eq!(
        register_again(
            &w.client,
            &crate::account_keys::Keys::Held,
            "label",
            Platform::Linux
        ),
        Err(Error::Api(account_api::Error::NoKeys))
    );
    assert!(w.record().tokens().is_some() && w.record().device_keys().is_some());
    assert!(w.record().key().is_some());
    assert!(w.record().pending_device.is_some());
}

#[test]
fn already_registered_device_sends_nothing_and_unheld_answers_are_refused() {
    let w = World::new();
    register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "machine",
        Platform::Linux,
    )
    .unwrap();
    assert!(w.fake.sent().is_empty());
    for answer in [
        crate::account_keys::Keys::Gone,
        crate::account_keys::Keys::None,
    ] {
        assert_eq!(
            register_again(&w.client, &answer, "machine", Platform::Linux),
            Err(Error::KeysNotHeld)
        );
    }
    assert!(w.fake.sent().is_empty());
}

#[test]
fn listing_releases_the_store_lock_before_waiting_on_the_network() {
    let w = World::new();
    let store = AccountStore::new(w.chain.clone(), w.home.path());
    let answer = DeviceList {
        rotation_device_proof: None,
        devices: vec![w.device(2, "machine")],
        version: 1,
        removals: Default::default(),
    };
    w.fake.serve(move |_| {
        // A separate store using the same lock can write while the listing
        // is on the wire. A listing that holds the lock would deadlock.
        store
            .update(&id(1), |record| {
                record.set_key_unshown(true);
                Ok(())
            })
            .unwrap();
        Ok((200, serde_json::to_vec(&answer).unwrap()))
    });
    assert!(list(&w.client).unwrap().devices[0].current);
    assert!(w.record().key_unshown());
}

#[test]
fn a_replaced_registration_whose_answer_was_lost_is_removed_too() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.drop_session();
            r.set_tokens(tokens(3));
            Ok(())
        })
        .unwrap();
    w.fake
        .serve(|_| Err(crate::account_signin::http::Failure("answer lost".into())));
    assert!(register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux
    )
    .is_err());
    assert_eq!(w.record().pending_device.take().unwrap().device, id(3));
    w.store
        .update(&id(1), |r| {
            r.set_tokens(tokens(4));
            Ok(())
        })
        .unwrap();
    w.fake.fail();
    assert!(register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux
    )
    .is_err());
    let r = w.record();
    assert!(r.removed().contains(&id(3)));
    assert_eq!(r.superseded, vec![id(3)]);
    assert_eq!(r.pending_device.as_ref().unwrap().device, id(4));
    w.fake.serve(|sent| {
        if sent.method == Method::Post {
            let request: RegisterDevice =
                serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
            let device = Device {
                id: id(4),
                certificate: request.certificate,
                platform: request.platform,
                chord_version: request.chord_version,
                label: request.label,
                registered: 1,
                last_seen: 2,
                current: true,
                added_by: None,
                collects_messages: false,
                collects_parts: false,
            };
            Ok((201, serde_json::to_vec(&device).unwrap()))
        } else if sent.method == Method::Get {
            Ok((200, empty_read(sent.path())))
        } else {
            Ok((204, Vec::new()))
        }
    });
    register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux,
    )
    .unwrap();
    let deleted: Vec<String> = w
        .fake
        .sent()
        .iter()
        .filter(|sent| sent.method == Method::Delete)
        .map(|sent| sent.path().to_string())
        .collect();
    assert!(deleted.contains(&format!("/v1/devices/{}", id(2))));
    assert!(deleted.contains(&format!("/v1/devices/{}", id(3))));
    let r = w.record();
    assert_eq!(r.device(), Some(&id(4)));
    assert!(r.superseded.is_empty());
    assert!(r.removed().contains(&id(2)) && r.removed().contains(&id(3)));
}

#[test]
fn a_dropped_session_keeps_its_pending_registration_to_remove() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.set_tokens(tokens(3));
            Ok(())
        })
        .unwrap();
    w.fake.fail();
    assert!(register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux
    )
    .is_err());
    w.store
        .update(&id(1), |r| {
            r.drop_session();
            Ok(())
        })
        .unwrap();
    let r = w.record();
    assert!(r.pending_device.is_none());
    assert!(r.removed().contains(&id(3)));
    assert_eq!(r.superseded, vec![id(3)]);
}

#[test]
fn replaced_registrations_left_by_a_registered_machine_are_deleted() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.superseded.push(id(3));
            Ok(())
        })
        .unwrap();
    w.fake
        .bytes(200, &empty_list())
        .bytes(200, &empty_log())
        .empty(204);
    register_again(
        &w.client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux,
    )
    .unwrap();
    assert_eq!(w.fake.last().method, Method::Delete);
    assert_eq!(w.fake.last().path(), format!("/v1/devices/{}", id(3)));
    let r = w.record();
    assert!(r.superseded.is_empty());
    assert_eq!(r.device(), Some(&id(2)));
}

/// Serves the account `w` holds keys for, with this machine registered as
/// device 2 and signed in again as device 3.
fn signed_in_again(w: &World) -> Server {
    let server = Server::default();
    server.serve(&w.fake);
    let r = w.record();
    let secrets = r.key().unwrap().derive(&id(1));
    let listed = w.device(2, "machine");
    let mut state = server.state();
    state.keys = Some(AccountKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, &id(1), r.epoch_keys().unwrap()),
        rotations: Vec::new(),
    });
    state.devices.insert(id(2), listed);
    drop(state);
    w.store
        .update(&id(1), |r| {
            r.set_tokens(tokens(3));
            Ok(())
        })
        .unwrap();
    server
}

fn register(client: &Client) -> Result<(), Error> {
    register_again(
        client,
        &crate::account_keys::Keys::Held,
        "label",
        Platform::Linux,
    )
}

/// Another store and sign-in over the same keychain, as in another
/// process.
fn other_client(w: &World) -> Client {
    Client::new(
        BASE,
        w.fake.clone(),
        AccountStore::new(w.chain.clone(), w.home.path()),
    )
    .unwrap()
}

fn registering(sent: &account_api::fake::Sent) -> bool {
    sent.method == Method::Post && sent.path() == "/v1/devices"
}

#[test]
fn a_machine_removed_while_it_registers_is_signed_out_and_both_ids_go_later() {
    // Held at the registration, and at the deletion of the preceding id
    // after the registration went through.
    let points = [
        (Method::Post, "/v1/devices".to_string()),
        (Method::Delete, format!("/v1/devices/{}", id(2))),
    ];
    for (method, path) in points {
        let w = World::new();
        let server = signed_in_again(&w);
        let gate = Gate::on(&server, move |sent| {
            sent.method == method && sent.path() == path
        });
        std::thread::scope(|scope| {
            let client = w.client.clone();
            let registration = scope.spawn(move || register(&client));
            gate.reached();
            // Another machine removes this one.
            server.state().devices.remove(&id(3));
            server.state().removed.insert(id(3));
            gate.release();
            assert_eq!(
                registration.join().unwrap(),
                Err(Error::Api(account_api::Error::DeviceRemoved))
            );
        });
        let r = w.record();
        assert!(r.tokens().is_none() && r.device_keys().is_none());
        assert!(r.pending_device.is_none());
        assert_eq!(r.device(), Some(&id(2)));
        assert!(r.removed().contains(&id(3)));
        assert_eq!(r.superseded, vec![id(3)]);
        // The next sign-in registers its own id and deletes both others.
        w.store
            .update(&id(1), |r| {
                r.set_tokens(tokens(4));
                Ok(())
            })
            .unwrap();
        register(&w.client).unwrap();
        let r = w.record();
        assert_eq!(r.device(), Some(&id(4)));
        assert!(r.superseded.is_empty());
        assert!(r.removed().contains(&id(2)) && r.removed().contains(&id(3)));
        let state = server.state();
        assert_eq!(state.devices.keys().collect::<Vec<_>>(), vec![&id(4)]);
        // The new device signs the removal of the one it replaces.
        let last = state.removals.last().unwrap();
        assert_eq!((last.by, last.removed), (id(4), id(2)));
        assert_eq!(
            state.devices[&id(4)].certificate.dsk,
            r.device_keys().unwrap().dsk_public()
        );
    }
}

#[test]
fn a_sign_out_while_a_registration_is_out_waits_and_removes_it() {
    let w = World::new();
    let server = signed_in_again(&w);
    let gate = Gate::on(&server, registering);
    std::thread::scope(|scope| {
        let client = w.client.clone();
        let registration = scope.spawn(move || register(&client));
        gate.reached();
        let other = other_client(&w);
        let signing_out = scope.spawn(move || other.sign_out(UnkeptKey::Delete));
        gate.release();
        assert_eq!(registration.join().unwrap(), Ok(()));
        assert!(signing_out.join().unwrap().unwrap().removed);
    });
    assert!(w.store.load().unwrap().is_none());
    let state = server.state();
    assert!(state.devices.is_empty());
    assert!(state.removed.contains(&id(2)) && state.removed.contains(&id(3)));
}

#[test]
fn keys_retired_while_a_registration_is_out_wait_for_it() {
    let w = World::new();
    let server = signed_in_again(&w);
    let trusted = w.record().trusted().unwrap().clone();
    let gate = Gate::on(&server, registering);
    std::thread::scope(|scope| {
        let client = w.client.clone();
        let registration = scope.spawn(move || register(&client));
        gate.reached();
        let store = AccountStore::new(w.chain.clone(), w.home.path());
        let retiring = scope.spawn(move || store.retire_keys(&id(1), &trusted));
        gate.release();
        assert_eq!(registration.join().unwrap(), Ok(()));
        assert_eq!(retiring.join().unwrap(), Ok(()));
    });
    // The registration finished first, and the retired keys took its
    // device keys with them; the id stays, to register again under.
    let r = w.record();
    assert!(r.key().is_none() && r.device_keys().is_none());
    assert!(r.pending_device.is_none() && r.superseded.is_empty());
    assert_eq!(r.device(), Some(&id(3)));
    assert_eq!(r.retired().len(), 1);
    assert!(server.state().devices.contains_key(&id(3)));
}

#[test]
fn the_running_version_is_sent_only_when_the_account_holds_another() {
    let w = World::new();
    let list = |version: &str| {
        let mut this = w.device(2, "personal-machine-name");
        this.chord_version = version.into();
        DeviceList {
            rotation_device_proof: None,
            devices: vec![this],
            version: 1,
            removals: Default::default(),
        }
    };
    w.fake.answer(200, &list("0.0.1"));
    let mut updated = w.device(2, "personal-machine-name");
    updated.chord_version = CHORD_VERSION.into();
    w.fake.answer(200, &updated);
    assert_eq!(announce_version(&w.client), Ok(true));
    let sent = w.fake.last();
    assert_eq!(sent.path(), "/v1/devices/me");
    assert_eq!(sent.json(), json!({"chord_version": CHORD_VERSION}));

    let before = w.fake.sent().len();
    w.fake.answer(200, &list(CHORD_VERSION));
    assert_eq!(announce_version(&w.client), Ok(false));
    assert_eq!(w.fake.sent().len(), before + 1, "only the listing is sent");
}

#[test]
fn a_machine_the_account_does_not_list_is_left_alone() {
    let w = World::new();
    w.fake.answer(
        200,
        &DeviceList {
            rotation_device_proof: None,
            devices: vec![w.device(3, "another")],
            version: 1,
            removals: Default::default(),
        },
    );
    assert_eq!(announce_version(&w.client), Ok(false));
    assert_eq!(w.fake.sent().len(), 1);
}

#[test]
fn a_rename_seals_the_name_for_every_device() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    server
        .state()
        .devices
        .insert(id(2), w.device(2, "old name"));

    assert_eq!(
        rename(&w.client, None, "  Pixel 9 \n").unwrap().as_str(),
        "Pixel 9"
    );
    let listed = list(&w.client).unwrap();
    assert_eq!(
        listed.devices[0].label.as_ref().unwrap().as_str(),
        "Pixel 9"
    );
    let sent = w
        .fake
        .sent()
        .into_iter()
        .find(|sent| sent.method == Method::Patch)
        .unwrap();
    assert!(!String::from_utf8_lossy(sent.body.as_deref().unwrap()).contains("Pixel"));
    assert_eq!(sent.json().as_object().unwrap().len(), 1, "the label alone");
}

#[test]
fn a_long_name_comes_back_as_the_others_read_it() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    server.state().devices.insert(id(2), w.device(2, "old"));
    let kept = rename(&w.client, None, &"é".repeat(40)).unwrap();
    assert_eq!(kept.as_str(), "é".repeat(31));
    assert_eq!(
        list(&w.client).unwrap().devices[0].label.as_ref().unwrap(),
        &kept
    );
}

#[test]
fn a_rename_to_nothing_sends_nothing() {
    let w = World::new();
    assert!(matches!(
        rename(&w.client, None, " \t"),
        Err(Error::Api(account_api::Error::NotSent(_)))
    ));
    assert!(w.fake.sent().is_empty());
}

#[test]
fn a_phone_renamed_before_its_first_read_takes_up_the_keys() {
    // The account may have had a new key since the phone was paired.
    for rotated in [false, true] {
        let (desk, phone, client, device) = paired_phone();
        if rotated {
            rotate(&desk, &[]);
        }
        assert!(phone.store.load().unwrap().unwrap().epoch_keys().is_none());
        assert_eq!(
            rename(&client, None, "Pixel 10").unwrap().as_str(),
            "Pixel 10"
        );
        let listed = list(&desk.world.client).unwrap();
        let this = listed.devices.iter().find(|one| one.id == device).unwrap();
        assert_eq!(this.label.as_ref().unwrap().as_str(), "Pixel 10");
    }
}

#[test]
fn a_phone_renamed_after_it_was_removed_says_so() {
    let (desk, phone, client, device) = paired_phone();
    rotate(&desk, &[device]);
    assert_eq!(
        rename(&client, None, "Pixel 10"),
        Err(Error::Phone(keys::Error::Removed))
    );
    assert!(phone.store.load().unwrap().unwrap().key().is_none());
    assert_eq!(
        rename(&client, None, "Pixel 10"),
        Err(Error::Phone(keys::Error::Removed)),
        "and goes on saying so"
    );
}

#[test]
fn a_computer_without_the_keys_is_not_renamed() {
    let w = World::new();
    let trusted = w.record().trusted().unwrap().clone();
    w.store.retire_keys(&id(1), &trusted).unwrap();
    assert_eq!(rename(&w.client, None, "Studio"), Err(Error::KeysNotHeld));
    assert!(w.fake.sent().is_empty());
}

#[test]
fn another_device_is_renamed_under_its_own_id() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    server
        .state()
        .devices
        .insert(id(2), w.device(2, "Anton's MacBook Pro"));
    server
        .state()
        .devices
        .insert(id(3), w.device(3, "Anton's MacBook Pro"));
    let version = server.state().devices_version;

    assert_eq!(
        rename(&w.client, Some(&id(3)), " Home MacBook ")
            .unwrap()
            .as_str(),
        "Home MacBook"
    );
    let listed = list(&w.client).unwrap();
    let name = |n: u8| {
        let one = listed.devices.iter().find(|one| one.id == id(n)).unwrap();
        one.label.as_ref().unwrap().to_string()
    };
    assert_eq!(name(3), "Home MacBook");
    assert_eq!(name(2), "Anton's MacBook Pro", "this one is left");
    let sent = w
        .fake
        .sent()
        .into_iter()
        .find(|sent| sent.method == Method::Patch)
        .unwrap();
    assert_eq!(sent.path(), format!("/v1/devices/{}", id(3)));
    assert_eq!(sent.json().as_object().unwrap().len(), 1, "the label alone");
    let state = server.state();
    assert_eq!(state.devices_version, version + 1);
    assert!(
        matches!(
            state.feed.last(),
            Some(crate::account_api::fake::server::FeedItem::Raw(change))
                if change["type"] == "device" && change["removed"] == false
        ),
        "a device change is on the feed"
    );
}

#[test]
fn a_gone_device_is_not_renamed() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    server.state().devices.insert(id(2), w.device(2, "here"));
    assert_eq!(
        rename(&w.client, Some(&id(3)), "Studio"),
        Err(Error::Api(account_api::Error::NotFound))
    );
}

#[test]
fn renaming_this_device_by_its_id_writes_its_own_label() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    server.state().devices.insert(id(2), w.device(2, "old"));
    rename(&w.client, Some(&id(2)), "Studio").unwrap();
    let sent = w
        .fake
        .sent()
        .into_iter()
        .find(|sent| sent.method == Method::Patch)
        .unwrap();
    assert_eq!(sent.path(), "/v1/devices/me");
    assert_eq!(
        list(&w.client).unwrap().devices[0]
            .label
            .as_ref()
            .unwrap()
            .as_str(),
        "Studio"
    );
}

#[test]
fn a_label_that_opens_is_not_mended() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    server.state().devices.insert(id(2), w.device(2, "Studio"));
    assert_eq!(mend_label(&w.client, "Host"), Ok(false));
    assert_eq!(
        list(&w.client).unwrap().devices[0]
            .label
            .as_ref()
            .unwrap()
            .as_str(),
        "Studio"
    );
}

#[test]
fn a_label_nobody_can_open_is_written_with_the_name_given() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    let mut broken = w.device(2, "Studio");
    broken.label.0[30] ^= 1;
    server.state().devices.insert(id(2), broken);
    assert_eq!(mend_label(&w.client, " Host "), Ok(true));
    assert_eq!(
        list(&w.client).unwrap().devices[0]
            .label
            .as_ref()
            .unwrap()
            .as_str(),
        "Host"
    );
}

#[test]
fn a_label_under_a_newer_key_waits_for_the_key() {
    let w = World::new();
    let server = Server::default();
    server.serve(&w.fake);
    let mut newer = w.device(2, "Studio");
    let epoch = w.record().epoch_keys().unwrap().latest().epoch() + 1;
    newer.label.0[1..5].copy_from_slice(&epoch.to_be_bytes());
    server.state().devices.insert(id(2), newer);
    assert_eq!(mend_label(&w.client, "Host"), Ok(false));
}
