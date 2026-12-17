use crate::account_api::{
    self,
    fake::machine::{access, discovery, id, World},
};
use crate::account_crypto::wire::{DeviceList, RemovalPage};
use crate::account_signin::{http::Method, UnkeptKey};
use crate::account_store::Tokens;
use serde_json::json;
use zeroize::Zeroizing;
#[test]
fn sign_out_removes_then_revokes_then_wipes_despite_network_failures() {
    for outcome in [204, 401, 503, 0] {
        for issuer_up in [true, false] {
            let w = World::new();
            w.fake
                .answer(200, &DeviceList::default())
                .answer(200, &RemovalPage::default());
            if outcome == 0 {
                w.fake.fail();
            } else if outcome == 401 {
                w.fake.answer(401, &json!({"error":"device_revoked"}));
            } else {
                w.fake.empty(outcome);
            }
            if outcome == 503 {
                // Asked for once more, without the statement.
                w.fake.empty(503);
            }
            w.fake.answer(200, &discovery());
            if issuer_up {
                w.fake.empty(200);
            } else {
                w.fake.fail();
            }
            let result = w.client.sign_out(UnkeptKey::Refuse).unwrap();
            assert_eq!(result.removed, matches!(outcome, 204 | 401));
            assert_eq!(result.revoked, issuer_up);
            let calls = w.fake.sent();
            assert_eq!(calls[0].path(), "/v1/devices");
            assert!(calls[1].path().starts_with("/v1/devices/removals?"));
            assert_eq!(calls[2].method, Method::Delete);
            assert_eq!(calls[2].path(), "/v1/devices/me");
            assert_eq!(calls[2].json()["removal"]["removed"], json!(id(2)));
            assert_eq!(calls.last().unwrap().path(), "/connect/revoke");
            assert!(w.chain.items().is_empty());
        }
    }
}
#[test]
fn sign_out_refuses_unkept_keys_before_any_network_call() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.set_key_unshown(true);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        w.client.sign_out(UnkeptKey::Refuse).unwrap_err(),
        crate::account_signin::Error::KeyNotKept
    );
    assert!(w.fake.sent().is_empty());
    assert!(w.record().key().is_some());
    w.client.sign_out(UnkeptKey::Delete).unwrap();
    assert!(w.chain.items().is_empty());
}
#[test]
fn sign_out_reports_a_failed_wipe_and_can_finish_it() {
    let w = World::new();
    w.chain.stop_after(Some(0));
    assert!(matches!(
        w.client.sign_out(UnkeptKey::Delete),
        Err(crate::account_signin::Error::Store(_))
    ));
    w.chain.stop_after(None);
    w.client.sign_out(UnkeptKey::Delete).unwrap();
    assert!(w.chain.items().is_empty());
}

#[test]
fn sign_out_revokes_the_token_rotated_while_removing_this_device() {
    let w = World::new();
    w.store
        .update(&id(1), |r| {
            r.set_tokens(Tokens::new(
                access(2),
                0,
                Zeroizing::new("old-refresh".into()),
            ));
            Ok(())
        })
        .unwrap();
    w.fake.answer(200,&discovery()).answer(200,&json!({"access_token":access(2).as_str(),"refresh_token":"rotated-refresh","expires_in":900,"token_type":"Bearer"})).answer(200,&DeviceList::default()).answer(200,&RemovalPage::default()).empty(204).empty(200);
    let result = w.client.sign_out(UnkeptKey::Refuse).unwrap();
    assert!(result.removed && result.revoked);
    let sent = w.fake.sent();
    assert_eq!(sent[4].path(), "/v1/devices/me");
    assert_eq!(sent[5].path(), "/connect/revoke");
    let form = url::form_urlencoded::parse(sent[5].body.as_ref().unwrap())
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(form.get("token").unwrap(), "rotated-refresh");
    assert!(w.chain.items().is_empty());
}

#[test]
fn sign_out_with_both_services_unreachable_still_wipes() {
    let w = World::new();
    w.fake.fail().fail();
    let result = w.client.sign_out(UnkeptKey::Refuse).unwrap();
    assert!(!result.removed && !result.revoked);
    assert!(w.chain.items().is_empty());
}

#[test]
fn sign_out_everywhere_already_removed_the_device() {
    let w = World::new();
    w.fake
        .answer(401, &json!({"error":"signed_out"}))
        .answer(200, &discovery())
        .empty(200);
    assert!(w.client.sign_out(UnkeptKey::Refuse).unwrap().removed);
    assert!(w.chain.items().is_empty());
}

#[test]
fn a_rotated_refresh_is_durable_before_the_operation_can_panic() {
    let w = World::new();
    w.store
        .update(&id(1), |record| {
            record.set_tokens(Tokens::new(
                access(2),
                0,
                Zeroizing::new("original-refresh".into()),
            ));
            Ok(())
        })
        .unwrap();
    w.fake.answer(200,&discovery()).answer(200,&json!({"access_token":access(2).as_str(),"refresh_token":"durable-refresh","expires_in":900,"token_type":"Bearer"}));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        w.client
            .with_account_api(|_, _, _| -> Result<(), account_api::Error> {
                panic!("operation stopped")
            })
    }));
    assert!(result.is_err());
    assert_eq!(w.record().tokens().unwrap().refresh(), "durable-refresh");
}
