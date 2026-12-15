use std::time::Duration;

use serde_json::json;
use zeroize::Zeroizing;

use super::*;
use crate::account_api::fake::clock::FakeClock;
use crate::account_api::fake::issuer::DevicePoll;
use crate::account_api::fake::machine::{discovery, id};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{Fake, BASE};
use crate::account_api::CHORD_VERSION;
use crate::account_signin::http::Method;
use crate::account_signin::{UnkeptKey, REMOTE_CLIENT_ID};
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::{AccountStore, Tokens};
use crate::scratch::Scratch;

struct World {
    _home: Scratch,
    fake: Fake,
    server: Server,
    store: AccountStore,
    client: Client,
    clock: FakeClock,
}

fn world() -> World {
    let home = Scratch::new("account-device");
    let fake = Fake::default();
    let server = Server::default();
    server.serve(&fake);
    let store = AccountStore::new(MemoryKeychain::default(), home.path());
    let client = Client::remote(BASE, fake.clone(), store.clone()).unwrap();
    World {
        _home: home,
        fake,
        server,
        store,
        client,
        clock: FakeClock::from_system(),
    }
}

impl World {
    fn polls(&self, polls: &[DevicePoll]) {
        self.server
            .state()
            .issuer
            .polls
            .extend(polls.iter().copied());
    }

    fn sign_in(&self) -> (Result<SignedIn, Error>, Option<DeviceCode>) {
        let mut shown = None;
        let signed = self
            .client
            .sign_in_with_code(&self.clock, &Cancel::new(), |code| {
                shown = Some(code.clone())
            });
        (signed, shown)
    }

    fn waits(&self) -> Vec<u64> {
        self.clock.waits().iter().map(Duration::as_secs).collect()
    }
}

#[test]
fn a_code_approved_after_waiting_keeps_the_sign_in() {
    let w = world();
    w.polls(&[
        DevicePoll::Pending,
        DevicePoll::SlowDown,
        DevicePoll::TooMany,
        DevicePoll::Pending,
    ]);

    let (signed, shown) = w.sign_in();
    let signed = signed.unwrap();

    assert_eq!(
        shown,
        Some(DeviceCode {
            user_code: "BCDF-GHJK".into(),
            verification_uri: format!("{BASE}/machine"),
            expires_in: 600,
        })
    );
    // Five seconds, and five more after each slow_down and 429.
    assert_eq!(w.waits(), [5, 5, 10, 15, 15]);
    assert_eq!(signed.account, id(1));
    assert_eq!(signed.device, id(9));
    assert_eq!(signed.profile.login.as_deref(), Some("ada"));

    let state = w.server.state();
    let asked = &state.issuer.device_codes;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["client_id"], REMOTE_CLIENT_ID);
    assert_eq!(
        asked[0]["scope"],
        "openid offline_access profile chord.sync"
    );
    assert_eq!(asked[0]["platform"], platform_name());
    assert_eq!(asked[0]["chord_version"], CHORD_VERSION);
    assert_eq!(state.issuer.device_polls.len(), 5);
    for poll in &state.issuer.device_polls {
        assert_eq!(poll["grant_type"], GRANT_TYPE);
        assert_eq!(poll["client_id"], REMOTE_CLIENT_ID);
        assert_eq!(poll["device_code"], "device-code-0");
    }
    drop(state);

    let record = w.store.load().unwrap().expect("in the account");
    assert_eq!(record.id(), &id(1));
    assert_eq!(
        record.tokens().unwrap().refresh(),
        format!("refresh-{}", id(9))
    );
    assert_eq!(record.profile().unwrap().login.as_deref(), Some("ada"));
    assert_eq!(w.client.device().unwrap(), id(9));
}

#[test]
fn a_declined_code_ends_the_sign_in_and_keeps_nothing() {
    let w = world();
    w.polls(&[DevicePoll::Pending, DevicePoll::Denied]);

    assert_eq!(w.sign_in().0, Err(Error::Declined));
    assert_eq!(w.waits(), [5, 5]);
    assert!(w.store.load().unwrap().is_none());
}

#[test]
fn a_code_the_issuer_says_expired_ends_the_sign_in() {
    let w = world();
    w.polls(&[DevicePoll::Expired]);

    assert_eq!(w.sign_in().0, Err(Error::CodeExpired));
    assert!(w.store.load().unwrap().is_none());
}

#[test]
fn the_sign_in_stops_when_the_code_runs_out_here() {
    let w = world();
    w.server.state().issuer.device_lifetime = Some(12);
    w.polls(&[DevicePoll::Pending; 10]);

    let (signed, shown) = w.sign_in();

    assert_eq!(signed, Err(Error::CodeExpired));
    assert_eq!(shown.unwrap().expires_in, 12);
    assert_eq!(w.waits(), [5, 5, 5]);
    assert_eq!(w.server.state().issuer.device_polls.len(), 2);
}

#[test]
fn a_cancel_ends_the_wait() {
    let w = world();
    w.polls(&[DevicePoll::Pending; 10]);
    let cancel = Cancel::new();
    let cancelling = cancel.clone();
    w.clock.on_wait(move |_| cancelling.cancel());

    let signed = w.client.sign_in_with_code(&w.clock, &cancel, |_| {});

    assert_eq!(signed, Err(Error::Cancelled));
    assert!(w.server.state().issuer.device_polls.is_empty());
}

#[test]
fn polls_that_get_no_answer_go_on_until_one_does() {
    let w = world();
    w.fake.answer(200, &discovery());
    w.fake.answer(
        200,
        &json!({
            "device_code": "device-code-0",
            "user_code": "BCDF-GHJK",
            "verification_uri": format!("{BASE}/machine"),
            "expires_in": 600,
        }),
    );
    w.fake.fail().empty(503);
    w.server
        .state()
        .issuer
        .device_codes
        .push(Default::default());

    let (signed, _) = w.sign_in();

    assert_eq!(signed.unwrap().device, id(9));
    // No interval named: the default.
    assert_eq!(w.waits(), [5, 5, 5]);
}

#[test]
fn a_document_without_a_device_endpoint_or_with_one_elsewhere_is_refused() {
    let mut elsewhere = discovery();
    elsewhere["device_authorization_endpoint"] = json!("https://other.example/connect/device");
    let mut without = discovery();
    without
        .as_object_mut()
        .unwrap()
        .remove("device_authorization_endpoint");
    for document in [elsewhere, without] {
        let w = world();
        w.fake.answer(200, &document);
        assert!(matches!(w.sign_in().0, Err(Error::Invalid(_))));
        assert!(w.server.state().issuer.device_codes.is_empty());
    }
}

#[test]
fn a_link_on_another_origin_is_never_shown() {
    let w = world();
    w.fake.answer(200, &discovery());
    w.fake.answer(
        200,
        &json!({
            "device_code": "device-code-0",
            "user_code": "BCDF-GHJK",
            "verification_uri": "https://phish.example/machine",
            "expires_in": 600,
            "interval": 5,
        }),
    );

    let (signed, shown) = w.sign_in();

    assert!(matches!(signed, Err(Error::Invalid(_))));
    assert_eq!(shown, None);
}

#[test]
fn a_sign_in_that_replaces_tokens_revokes_the_old_refresh_token_as_the_remote_client() {
    let w = world();
    w.store.enter(&id(1)).unwrap();
    w.store
        .update(&id(1), |r| {
            r.set_tokens(Tokens::new(
                Zeroizing::new("old-access".into()),
                0,
                Zeroizing::new("old-refresh".into()),
            ));
            Ok(())
        })
        .unwrap();

    w.sign_in().0.unwrap();

    let revoked: Vec<_> = w
        .fake
        .sent()
        .into_iter()
        .filter(|sent| sent.path() == "/connect/revoke")
        .collect();
    assert_eq!(revoked.len(), 1);
    let form: std::collections::BTreeMap<String, String> =
        url::form_urlencoded::parse(revoked[0].body.as_deref().unwrap())
            .into_owned()
            .collect();
    assert_eq!(form["token"], "old-refresh");
    assert_eq!(form["client_id"], REMOTE_CLIENT_ID);
}

#[test]
fn the_remote_client_refreshes_and_revokes_as_itself() {
    let w = world();
    w.sign_in().0.unwrap();
    w.store
        .update(&id(1), |r| {
            let refresh = Zeroizing::new(r.tokens().unwrap().refresh().to_string());
            let access = Zeroizing::new(r.tokens().unwrap().access().to_string());
            r.set_tokens(Tokens::new(access, 0, refresh));
            Ok(())
        })
        .unwrap();

    w.client.access_token().unwrap();
    w.client.sign_out(UnkeptKey::Refuse).unwrap();

    let forms: Vec<_> = w
        .fake
        .sent()
        .into_iter()
        .filter(|sent| {
            sent.method == Method::Post
                && matches!(sent.path(), "/connect/token" | "/connect/revoke")
        })
        .map(|sent| {
            url::form_urlencoded::parse(sent.body.as_deref().unwrap())
                .into_owned()
                .collect::<std::collections::BTreeMap<String, String>>()
        })
        .collect();
    assert!(forms
        .iter()
        .any(|form| form.get("grant_type").map(String::as_str) == Some("refresh_token")));
    assert!(forms.iter().any(|form| form.contains_key("token")));
    for form in forms {
        assert_eq!(form["client_id"], REMOTE_CLIENT_ID);
    }
}
