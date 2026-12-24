use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use zeroize::Zeroizing;

use super::*;
use crate::account_api::fake::clock::FakeClock;
use crate::account_api::fake::machine::{access, id};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{Fake, Sent, BASE};
use crate::account_api::{self as api, ApiClient};
use crate::account_crypto::device::{certify, DeviceKeys};
use crate::account_crypto::envelope::seal_label;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::{Bytes, Device, ErrorBody, ErrorCode, Id, Platform};
use crate::account_signin::device::Clock;
use crate::account_signin::http::{Http, Request};
use crate::account_signin::Cancel;
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::AccountStore;
use crate::scratch::Scratch;

/// The server's time when a test starts.
const T: u64 = 1_800_000_000;

/// A phone in an account, against the fake API and issuer.
struct Rig {
    _home: Scratch,
    store: AccountStore,
    fake: Fake,
    server: Server,
    clock: FakeClock,
    client: Client,
    device: Id,
}

impl Rig {
    /// A phone whose clock reads `phone` while the server's reads [`T`].
    fn new(phone: u64) -> Self {
        let home = Scratch::new("account-phone");
        let store = AccountStore::new(MemoryKeychain::default(), home.path());
        store.enter(&id(1)).unwrap();
        let keys = DeviceKeys::generate();
        let device = Device {
            id: id(5),
            certificate: certify(
                &AccountKey::generate().derive(&id(1)).ask,
                &id(1),
                &id(5),
                &keys.dsk_public(),
                &keys.dxk_public(),
                15,
            ),
            label: Bytes::from(seal_label(&EpochKeys::first(), &id(1), &id(5), "Pixel")),
            platform: Platform::Android,
            chord_version: "2.3.4".into(),
            registered: 23,
            last_seen: 47,
            current: false,
            added_by: Some(id(1)),
            collects_messages: false,
            collects_parts: false,
        };
        store
            .update(&id(1), |record| {
                let key = AccountKey::generate();
                let aspk = key.derive(&id(1)).aspk();
                record.set_key(key);
                record.set_chain(ChainEnd { epoch: 1, aspk }, EpochKeys::first())?;
                record.set_device(id(5), keys);
                Ok(())
            })
            .unwrap();
        let fake = Fake::default();
        let server = Server::default();
        server.serve(&fake);
        {
            let mut state = server.state();
            state.now = T;
            state.devices.insert(id(5), device);
        }
        let clock = FakeClock::at(phone);
        let client = Client::phone(BASE, fake.clone(), store.clone(), clock.clone()).unwrap();
        Rig {
            _home: home,
            store,
            fake,
            server,
            clock,
            client,
            device: id(5),
        }
    }

    /// Moves the phone's clock and the server's on together.
    fn pass(&self, seconds: u64) {
        self.clock
            .wait(Duration::from_secs(seconds), &Cancel::new());
        self.server.state().now += seconds;
    }

    fn sent_to(&self, path: &str) -> Vec<Sent> {
        self.fake
            .sent()
            .into_iter()
            .filter(|sent| sent.path() == path)
            .collect()
    }

    fn ticket_requests(&self) -> usize {
        self.sent_to("/v1/device-tickets").len()
    }

    fn redemptions(&self) -> usize {
        self.sent_to("/connect/token").len()
    }

    fn record(&self) -> crate::account_store::Account {
        self.store.load().unwrap().unwrap()
    }

    /// Keeps tokens with `left` seconds of life by the phone's clock.
    fn hold_token(&self, left: u64) {
        let expires = self.clock.now() + left;
        self.store
            .update(&id(1), |record| {
                record.set_tokens(Tokens::new(
                    access(5),
                    expires,
                    Zeroizing::new(String::new()),
                ));
                Ok(())
            })
            .unwrap();
    }
}

/// A phone that found itself removed keeps no key but the public one it
/// trusts the account under.
fn assert_phone_forgot_its_keys(record: &crate::account_store::Account) {
    assert!(record.key().is_none() && record.epoch_keys().is_none());
    assert!(!record.key_unshown() && record.device_keys().is_none());
    assert!(record.trusted().is_some());
    assert_eq!(record.device(), Some(&id(5)));
}

fn did(token: &str) -> Id {
    oauth::device_of(token, &id(1)).unwrap()
}

#[test]
fn a_phone_without_a_token_gets_one_by_ticket() {
    let rig = Rig::new(T);
    let token = rig.client.access_token().unwrap();
    assert_eq!(did(&token), rig.device);
    assert_eq!((rig.ticket_requests(), rig.redemptions()), (1, 1));

    let ticket = &rig.sent_to("/v1/device-tickets")[0];
    assert!(ticket.header("authorization").is_none());
    let redeemed = rig.server.state().tickets.redeemed.clone();
    assert_eq!(redeemed.len(), 1);
    let form = &redeemed[0];
    assert_eq!(form["grant_type"], TICKET_GRANT);
    assert_eq!(form["client_id"], PHONE_CLIENT_ID);
    assert_eq!(form["scope"], PHONE_SCOPE);
    assert!(!form.contains_key("refresh_token"));

    let held = rig.record();
    let tokens = held.tokens().unwrap();
    assert_eq!(tokens.access(), &**token);
    assert_eq!(tokens.access_expires(), T + 900);
    assert_eq!(tokens.refresh(), "");
    assert_eq!(held.ticket_time(), Some(T));
    assert_eq!(rig.server.state().tickets.taken, vec![T]);
}

#[test]
fn a_fresh_token_is_handed_out_without_a_request() {
    let rig = Rig::new(T);
    rig.hold_token(10 * 60);
    let token = rig.client.access_token().unwrap();
    assert_eq!(&**token, &**access(5));
    assert!(rig.fake.sent().is_empty());
}

#[test]
fn a_token_with_under_ten_minutes_left_is_renewed() {
    let rig = Rig::new(T);
    rig.hold_token(10 * 60 - 1);
    let token = rig.client.access_token().unwrap();
    assert_ne!(&**token, &**access(5));
    assert_eq!((rig.ticket_requests(), rig.redemptions()), (1, 1));
    assert_eq!(rig.record().tokens().unwrap().access(), &**token);
}

#[test]
fn a_stale_token_the_api_refused_is_replaced_though_it_has_life_left() {
    let rig = Rig::new(T);
    rig.hold_token(800);
    let renewed = rig.client.renew_access_token(&access(5)).unwrap();
    assert_ne!(&**renewed, &**access(5));
    assert_eq!(rig.ticket_requests(), 1);
}

#[test]
fn the_rest_of_the_crate_asks_for_a_token_as_before() {
    let rig = Rig::new(T);
    let api = ApiClient::of_sign_in(Arc::new(rig.client.clone()), rig.fake.clone()).unwrap();
    let account = api.account().unwrap();
    assert_eq!(account.usage.devices, 1);
    let token = rig.record().tokens().unwrap().access().to_string();
    let sent = rig.sent_to("/v1/account");
    assert_eq!(
        sent[0].header("authorization"),
        Some(format!("Bearer {token}").as_str())
    );
    assert_eq!(rig.ticket_requests(), 1);

    // A token the API refuses is renewed once, by another ticket.
    rig.fake
        .answer(401, &ErrorBody::new(ErrorCode::Unauthorized, ""));
    api.account().unwrap();
    assert_eq!((rig.ticket_requests(), rig.redemptions()), (2, 2));
    assert_eq!(rig.sent_to("/v1/account").len(), 3);
}

#[test]
fn a_fast_clock_is_corrected_to_the_apis_time() {
    let rig = Rig::new(T + 300);
    rig.client.access_token().unwrap();
    assert_eq!(rig.ticket_requests(), 2);
    let times = rig.server.state().tickets.taken.clone();
    assert_eq!(times, vec![T]);
    // The time that was not taken is not kept.
    assert_eq!(rig.record().ticket_time(), Some(T));
    assert_eq!(rig.record().tokens().unwrap().access_expires(), T + 900);

    // The correction stays, so the next renewal is asked once.
    rig.pass(900);
    rig.client.access_token().unwrap();
    assert_eq!(rig.ticket_requests(), 3);
    assert_eq!(rig.server.state().tickets.taken, vec![T, T + 900]);
}

#[test]
fn a_slow_clock_is_corrected_to_the_apis_time() {
    let rig = Rig::new(T - 3_600);
    rig.client.access_token().unwrap();
    assert_eq!(rig.ticket_requests(), 2);
    assert_eq!(rig.server.state().tickets.taken, vec![T]);
    assert_eq!(rig.record().ticket_time(), Some(T));
    rig.pass(900);
    rig.client.access_token().unwrap();
    assert_eq!(rig.ticket_requests(), 3);
}

#[test]
fn a_clock_that_is_just_inside_the_limit_needs_no_correction() {
    let rig = Rig::new(T + 120);
    rig.client.access_token().unwrap();
    assert_eq!(rig.ticket_requests(), 1);
}

#[test]
fn a_second_clock_skew_is_an_error_and_keeps_no_time() {
    let rig = Rig::new(T);
    // Discovery is fetched before the script is read.
    rig.client.endpoints().unwrap();
    let mut skew = ErrorBody::new(ErrorCode::ClockSkew, "");
    skew.time = Some(T);
    rig.fake.answer(400, &skew).answer(400, &skew);
    assert_eq!(
        rig.client.access_token().unwrap_err(),
        Error::Refused("clock_skew".into())
    );
    assert_eq!(rig.ticket_requests(), 2);
    assert_eq!(rig.redemptions(), 0);
    assert_eq!(rig.record().ticket_time(), None);
    assert!(rig.record().device_keys().is_some());
}

#[test]
fn times_are_signed_in_order_even_when_the_clock_stands_still() {
    let rig = Rig::new(T);
    rig.client.access_token().unwrap();
    rig.hold_token(0);
    rig.client.access_token().unwrap();
    // A restart keeps what the record holds.
    rig.hold_token(0);
    let restarted =
        Client::phone(BASE, rig.fake.clone(), rig.store.clone(), rig.clock.clone()).unwrap();
    restarted.access_token().unwrap();
    assert_eq!(rig.server.state().tickets.taken, vec![T, T + 1, T + 2]);
    assert_eq!(rig.record().ticket_time(), Some(T + 2));
}

#[test]
fn a_time_the_api_already_took_is_signed_again_one_later() {
    let rig = Rig::new(T);
    rig.server.state().tickets.times.insert(rig.device, T);
    rig.client.access_token().unwrap();
    assert_eq!(rig.ticket_requests(), 2);
    assert_eq!(rig.server.state().tickets.taken, vec![T + 1]);
    assert_eq!(rig.record().ticket_time(), Some(T + 1));
}

#[test]
fn a_time_the_api_keeps_refusing_is_an_error() {
    let rig = Rig::new(T);
    rig.server.state().tickets.times.insert(rig.device, T + 50);
    assert_eq!(
        rig.client.access_token().unwrap_err(),
        Error::Refused("time_reused".into())
    );
    assert_eq!(rig.ticket_requests(), 2);
}

#[test]
fn a_request_whose_answer_was_lost_is_not_signed_again() {
    let rig = Rig::new(T);
    rig.server.state().lose.insert("device-tickets".into());
    assert!(matches!(
        rig.client.access_token().unwrap_err(),
        Error::Network(_)
    ));
    assert_eq!(rig.record().ticket_time(), Some(T));
    assert!(rig.record().tokens().is_none());
    // The API took the time, so the next request is later.
    rig.client.access_token().unwrap();
    assert_eq!(rig.server.state().tickets.taken, vec![T, T + 1]);
}

#[test]
fn a_removed_phone_is_refused_and_drops_its_session() {
    let rig = Rig::new(T);
    rig.server.state().removed.insert(rig.device);
    assert_eq!(rig.client.access_token().unwrap_err(), Error::SignedOut);
    assert_eq!(rig.redemptions(), 0);
    let held = rig.record();
    assert!(held.tokens().is_none() && held.device_keys().is_none());
    assert_phone_forgot_its_keys(&held);
    assert_eq!(rig.client.refused(), Some(api::Error::DeviceRemoved));
    // With no keys it asks for nothing more.
    assert_eq!(rig.client.access_token().unwrap_err(), Error::NotSignedIn);
    assert_eq!(rig.ticket_requests(), 1);
}

#[test]
fn a_device_the_api_does_not_hold_or_that_is_not_a_phone_is_refused_alike() {
    let gone = Rig::new(T);
    gone.server.state().devices.clear();
    let desktop = Rig::new(T);
    desktop
        .server
        .state()
        .devices
        .get_mut(&desktop.device)
        .unwrap()
        .platform = Platform::Macos;
    for rig in [gone, desktop] {
        assert_eq!(rig.client.access_token().unwrap_err(), Error::SignedOut);
        assert_eq!(rig.client.refused(), Some(api::Error::DeviceRemoved));
        assert_eq!(rig.redemptions(), 0);
    }
}

#[test]
fn a_request_signed_with_other_keys_is_refused_and_nothing_is_dropped() {
    let rig = Rig::new(T);
    rig.store
        .update(&id(1), |record| {
            record.set_device(id(5), DeviceKeys::generate());
            Ok(())
        })
        .unwrap();
    assert_eq!(
        rig.client.access_token().unwrap_err(),
        Error::Refused("unauthorized".into())
    );
    assert!(rig.record().device_keys().is_some());
}

#[test]
fn a_ticket_the_issuer_refuses_is_asked_for_again_once() {
    let rig = Rig::new(T);
    rig.server.state().tickets.refuse_redeems = 1;
    rig.client.access_token().unwrap();
    assert_eq!((rig.ticket_requests(), rig.redemptions()), (2, 2));

    let rig = Rig::new(T);
    rig.server.state().tickets.refuse_redeems = 2;
    assert_eq!(
        rig.client.access_token().unwrap_err(),
        Error::Refused("invalid_grant".into())
    );
    assert_eq!((rig.ticket_requests(), rig.redemptions()), (2, 2));
    assert!(rig.record().device_keys().is_some());
    // Both times were taken.
    assert_eq!(rig.record().ticket_time(), Some(T + 1));
}

#[test]
fn a_ticket_that_ran_out_is_refused_by_the_issuer() {
    let rig = Rig::new(T);
    let api = api::Api::without_sign_in(BASE, rig.fake.clone()).unwrap();
    let keys_time = T;
    let request = {
        let record = rig.record();
        let mut request = RequestDeviceTicket {
            account_id: id(1),
            device_id: rig.device,
            time: keys_time,
            signature: crate::account_crypto::device::unsigned(),
        };
        request.signature = record.device_keys().unwrap().sign(&request.signing_bytes());
        request
    };
    let ticket = api.device_ticket(&request).unwrap();
    rig.server.state().now = T + 61;
    let endpoints = rig.client.endpoints().unwrap();
    assert!(matches!(
        redeem(&rig.fake, &endpoints, &ticket),
        Err(Refusal::Grant)
    ));
    // A ticket works once.
    rig.server.state().now = T;
    let ticket = api.device_ticket(&RequestDeviceTicket {
        time: T + 1,
        signature: rig.record().device_keys().unwrap().sign(
            &RequestDeviceTicket {
                time: T + 1,
                ..request.clone()
            }
            .signing_bytes(),
        ),
        ..request
    });
    let ticket = ticket.unwrap();
    assert!(redeem(&rig.fake, &endpoints, &ticket).is_ok());
    assert!(matches!(
        redeem(&rig.fake, &endpoints, &ticket),
        Err(Refusal::Grant)
    ));
}

#[test]
fn the_issuer_gives_the_ticket_grant_to_the_phones_client_only() {
    let rig = Rig::new(T);
    let token_endpoint = format!("{BASE}/connect/token");
    let post = |pairs: &[(&str, &str)]| {
        let response = rig
            .fake
            .send(&Request::post(&token_endpoint, oauth::form(pairs)))
            .unwrap();
        (
            response.status,
            serde_json::from_slice::<serde_json::Value>(&response.body).unwrap()["error"]
                .as_str()
                .map(str::to_string),
        )
    };
    let refused = (400, Some("unauthorized_client".to_string()));
    assert_eq!(
        post(&[
            ("grant_type", TICKET_GRANT),
            ("client_id", "chord-desktop"),
            ("ticket", "AAAA")
        ]),
        refused
    );
    assert_eq!(
        post(&[
            ("grant_type", TICKET_GRANT),
            ("client_id", "chord-remote"),
            ("ticket", "AAAA")
        ]),
        refused
    );
    for grant in ["refresh_token", "authorization_code"] {
        assert_eq!(
            post(&[("grant_type", grant), ("client_id", PHONE_CLIENT_ID)]),
            refused
        );
    }
    assert_eq!(
        post(&[
            ("grant_type", TICKET_GRANT),
            ("client_id", PHONE_CLIENT_ID),
            ("ticket", "AAAA")
        ]),
        (400, Some("invalid_grant".to_string()))
    );
}

#[test]
fn callers_that_ask_together_share_one_renewal() {
    let rig = Rig::new(T);
    let callers = 8;
    let barrier = Arc::new(Barrier::new(callers));
    let tokens: Vec<String> = thread::scope(|scope| {
        let handles: Vec<_> = (0..callers)
            .map(|_| {
                let client = rig.client.clone();
                let barrier = barrier.clone();
                scope.spawn(move || {
                    barrier.wait();
                    client.access_token().unwrap().to_string()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(tokens.iter().all(|token| *token == tokens[0]));
    assert_eq!((rig.ticket_requests(), rig.redemptions()), (1, 1));

    // The same through the API's token source.
    rig.pass(900);
    let api =
        Arc::new(ApiClient::of_sign_in(Arc::new(rig.client.clone()), rig.fake.clone()).unwrap());
    let barrier = Arc::new(Barrier::new(callers));
    thread::scope(|scope| {
        for _ in 0..callers {
            let (api, barrier) = (api.clone(), barrier.clone());
            scope.spawn(move || {
                barrier.wait();
                api.account().unwrap();
            });
        }
    });
    assert_eq!((rig.ticket_requests(), rig.redemptions()), (2, 2));
}

#[test]
fn a_phone_the_api_refuses_with_a_token_forgets_its_keys_where_a_computer_keeps_them() {
    for (removal, refusal) in [
        (false, api::Error::DeviceRemoved),
        (true, api::Error::SignedOutEverywhere),
    ] {
        let rig = Rig::new(T);
        rig.hold_token(800);
        let api = ApiClient::of_sign_in(Arc::new(rig.client.clone()), rig.fake.clone()).unwrap();
        if removal {
            rig.server.state().signed_out = true;
        } else {
            rig.server.state().removed.insert(rig.device);
        }
        assert_eq!(api.account().unwrap_err(), refusal);
        let held = rig.record();
        assert!(held.tokens().is_none());
        assert_phone_forgot_its_keys(&held);
    }

    // The same refusal to a computer leaves its keys where they are.
    let rig = Rig::new(T);
    rig.hold_token(800);
    let computer = Client::new(BASE, rig.fake.clone(), rig.store.clone()).unwrap();
    let api = ApiClient::of_sign_in(Arc::new(computer), rig.fake.clone()).unwrap();
    rig.server.state().removed.insert(rig.device);
    assert_eq!(api.account().unwrap_err(), api::Error::DeviceRemoved);
    let held = rig.record();
    assert!(held.tokens().is_none() && held.device_keys().is_none());
    assert!(held.key().is_some() && held.epoch_keys().is_some());
}

#[test]
fn a_kept_time_the_api_cannot_have_taken_comes_down_and_the_phone_is_not_locked_out() {
    // The phone's clock is a day ahead and a time from it was kept, with the
    // correction lost to a restart.
    let rig = Rig::new(T + 86_400);
    rig.store
        .update(&id(1), |record| {
            record.set_ticket_time(Some(T + 86_400));
            Ok(())
        })
        .unwrap();
    assert_eq!(
        rig.client.access_token().unwrap_err(),
        Error::Refused("clock_skew".into())
    );
    assert_eq!(rig.record().ticket_time(), Some(T + SKEW));
    assert!(rig.server.state().tickets.taken.is_empty());

    // Once the API's clock is past the lowered time's window, a ticket comes.
    rig.pass(2);
    rig.client.access_token().unwrap();
    assert_eq!(rig.server.state().tickets.taken, vec![T + SKEW + 1]);
    assert_eq!(rig.record().ticket_time(), Some(T + SKEW + 1));
}

#[test]
fn a_kept_time_within_reach_of_the_api_is_not_lowered() {
    let rig = Rig::new(T + 300);
    rig.store
        .update(&id(1), |record| {
            record.set_ticket_time(Some(T + SKEW));
            Ok(())
        })
        .unwrap();
    // The kept time may have been taken, so the next is later than it.
    assert_eq!(
        rig.client.access_token().unwrap_err(),
        Error::Refused("clock_skew".into())
    );
    assert_eq!(rig.record().ticket_time(), Some(T + SKEW));
}

#[test]
fn a_deleted_account_answers_a_ticket_request_as_a_removed_device() {
    let rig = Rig::new(T);
    rig.server.state().deleted = true;
    assert_eq!(rig.client.access_token().unwrap_err(), Error::SignedOut);
    assert_eq!(rig.redemptions(), 0);
}
