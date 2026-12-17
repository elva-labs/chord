use crate::account_api::{
    self,
    fake::machine::{access, discovery, id, tokens, World},
};
use crate::account_store::AccountStore;
use serde_json::json;
use std::sync::{Arc, Mutex};
#[test]
fn api_removal_and_everywhere_drop_only_the_session_without_renewal() {
    for (code, expected) in [
        ("device_revoked", account_api::Error::DeviceRemoved),
        ("signed_out", account_api::Error::SignedOutEverywhere),
    ] {
        let w = World::new();
        let before = *w.record().key().unwrap().as_bytes();
        w.fake.answer(401, &json!({"error":code}));
        assert_eq!(w.client.refused(), None);
        assert_eq!(w.api().devices(), Err(expected.clone()));
        w.assert_session_dropped();
        assert_eq!(w.client.refused(), Some(expected), "the refusal is kept");
        w.store
            .update(&id(1), |r| {
                r.set_tokens(tokens(3));
                Ok(())
            })
            .unwrap();
        assert_eq!(w.client.refused(), None, "nothing kept once signed in");
        assert_eq!(w.record().key().unwrap().as_bytes(), &before);
        assert_eq!(w.fake.sent().len(), 1);
    }
}
#[test]
fn unauthorized_refresh_refusal_is_distinct_from_removal_and_network_failure() {
    let w = World::new();
    w.fake
        .answer(401, &json!({"error":"unauthorized"}))
        .answer(200, &discovery())
        .answer(400, &json!({"error":"invalid_grant"}));
    assert_eq!(w.api().devices(), Err(account_api::Error::SignedOut));
    w.assert_session_dropped();
    assert_eq!(w.fake.sent().len(), 3);
    let w = World::new();
    w.fake
        .answer(401, &json!({"error":"unauthorized"}))
        .answer(200, &discovery())
        .fail();
    assert!(matches!(
        w.api().devices(),
        Err(account_api::Error::Unreachable(_))
    ));
    assert!(w.record().tokens().is_some() && w.record().device_keys().is_some());
}
#[test]
fn an_unauthorized_token_is_renewed_once_and_the_retry_can_report_removal() {
    for ending in ["device_revoked", "unauthorized"] {
        let w = World::new();
        w.fake.answer(401,&json!({"error":"unauthorized"})).answer(200,&discovery()).answer(200,&json!({"access_token":access(2).as_str(),"refresh_token":"new-refresh","expires_in":900,"token_type":"Bearer"})).answer(401,&json!({"error":ending}));
        let expected = if ending == "device_revoked" {
            account_api::Error::DeviceRemoved
        } else {
            account_api::Error::Unauthorized
        };
        assert_eq!(w.api().devices().unwrap_err(), expected);
        assert_eq!(w.fake.sent().len(), 4);
        if ending == "device_revoked" {
            w.assert_session_dropped();
        } else {
            assert_eq!(w.record().tokens().unwrap().refresh(), "new-refresh");
        }
    }
}
#[test]
fn a_late_refusal_cannot_drop_a_replaced_session() {
    let w = World::new();
    let store = w.store.clone();
    w.fake.serve(move |_| {
        store
            .update(&id(1), |r| {
                r.set_tokens(tokens(3));
                Ok(())
            })
            .unwrap();
        Ok((
            401,
            serde_json::to_vec(&json!({"error":"device_revoked"})).unwrap(),
        ))
    });
    assert_eq!(w.api().devices(), Err(account_api::Error::SessionChanged));
    assert_eq!(w.record().tokens().unwrap().access(), access(3).as_str());
    assert!(w.record().device_keys().is_some());
}
#[test]
fn missing_account_keys_preserve_the_fresh_sign_in_and_trust() {
    let w = World::new();
    w.fake.answer(404, &json!({"error":"no_keys"}));
    assert_eq!(
        crate::account_keys::ask(&w.api(), &w.store, &id(1)).unwrap(),
        crate::account_keys::Keys::Gone
    );
    assert!(w.record().tokens().is_some() && w.record().device_keys().is_some());
    assert!(w.record().key().is_some() && w.record().trusted().is_some());
}

#[test]
fn a_no_keys_answer_preceding_a_record_change_is_read_again() {
    let w = World::new();
    let store = w.store.clone();
    let changed = Arc::new(Mutex::new(false));
    let done = changed.clone();
    let record = w.record();
    let keys = crate::account_crypto::wire::AccountKeys {
        aspk: record.trusted().unwrap().aspk.clone(),
        keyring: crate::account_crypto::keyring::seal(
            &record.key().unwrap().derive(&id(1)).kek,
            &id(1),
            record.epoch_keys().unwrap(),
        ),
        rotations: vec![],
    };
    w.fake.serve(move |_| {
        let mut done = done.lock().unwrap();
        if !*done {
            store
                .update(&id(1), |r| {
                    r.set_key_unshown(true);
                    Ok(())
                })
                .unwrap();
            *done = true;
            Ok((
                404,
                serde_json::to_vec(&json!({"error":"no_keys"})).unwrap(),
            ))
        } else {
            Ok((200, serde_json::to_vec(&keys).unwrap()))
        }
    });
    assert_eq!(
        crate::account_keys::ask(&w.api(), &w.store, &id(1)).unwrap(),
        crate::account_keys::Keys::Held
    );
    assert!(w.record().tokens().is_some() && w.record().device_keys().is_some());
}

#[test]
fn two_threads_do_not_apply_old_refusals_to_new_sessions() {
    for _ in 0..4 {
        let w = World::new();
        let (arrived, request) = std::sync::mpsc::channel();
        let (release, proceed) = std::sync::mpsc::channel();
        w.fake.serve(move |_| {
            arrived.send(()).unwrap();
            proceed.recv().unwrap();
            Ok((
                401,
                serde_json::to_vec(&json!({"error":"device_revoked"})).unwrap(),
            ))
        });
        std::thread::scope(|scope| {
            let api = w.api();
            let first = scope.spawn(move || api.devices());
            let store = AccountStore::new(w.chain.clone(), w.home.path());
            let second = scope.spawn(move || {
                request.recv().unwrap();
                store
                    .update(&id(1), |r| {
                        r.set_tokens(tokens(3));
                        Ok(())
                    })
                    .unwrap();
                release.send(()).unwrap();
            });
            second.join().unwrap();
            assert_eq!(
                first.join().unwrap(),
                Err(account_api::Error::SessionChanged)
            );
        });
        assert_eq!(w.record().tokens().unwrap().access(), access(3).as_str());
        assert!(w.record().device_keys().is_some());
    }
}

#[test]
fn refusal_after_sign_out_is_a_changed_session() {
    let w = World::new();
    let store = w.store.clone();
    w.fake.serve(move |_| {
        store.wipe().unwrap();
        Ok((
            401,
            serde_json::to_vec(&json!({"error":"device_revoked"})).unwrap(),
        ))
    });
    assert_eq!(w.api().devices(), Err(account_api::Error::SessionChanged));
}

#[test]
fn locked_operations_persist_api_and_refresh_refusals() {
    for refresh_refused in [false, true] {
        let w = World::new();
        if refresh_refused {
            w.fake
                .answer(401, &json!({"error":"unauthorized"}))
                .answer(200, &discovery())
                .answer(400, &json!({"error":"invalid_grant"}));
        } else {
            w.fake.answer(401, &json!({"error":"device_revoked"}));
        }
        let answer = w
            .client
            .with_account_api(|api, _, _| api.remove_this_device(&Default::default()));
        let expected = if refresh_refused {
            account_api::Error::SignedOut
        } else {
            account_api::Error::DeviceRemoved
        };
        assert_eq!(answer, Err(expected));
        w.assert_session_dropped();
    }
}
