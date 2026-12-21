use super::*;
use crate::{
    account_api::fake::{clock::FakeClock, machine::id, BASE},
    account_crypto::envelope::seal_notification,
    account_phone::tests::rotate,
    account_records::tests::Bench,
};
use serde_json::json;

fn choices(b: &Bench, version: u64, fields: serde_json::Value) {
    b.put(b.sealed("notifications", &b.device.to_string(), version, 1, fields));
}
fn ready() -> Bench {
    let b = Bench::new();
    b.desk.server.state().notifications = Some(NotificationsCapability {
        state: NotificationsState::On,
        senders: vec![],
    });
    choices(&b, 1, json!({"on":true}));
    b
}
fn event(b: &Bench, n: u8) -> Notification {
    let now = b.client.phone_now();
    let content = NotificationContent {
        version: 1,
        kind: NotificationKind::Question,
        host: id(2),
        project: "private project".into(),
        session: "private session".into(),
        conversation: None,
        turn: None,
        request: Some("request".into()),
        title: "private title".into(),
        text: None,
        created: now,
        expires: now + 3600,
    };
    let sealed = seal_notification(
        b.desk.world.record().epoch_keys().unwrap(),
        &id(1),
        &id(n),
        &content,
    )
    .unwrap();
    let event = Notification {
        id: id(n),
        host: id(2),
        state: NotificationState::Waiting,
        created: now,
        expires: now + NOTIFICATION_SECONDS,
        sealed: Some(Bytes(sealed)),
    };
    b.desk.server.state().events.insert(id(n), event.clone());
    event
}
fn cold(b: &Bench) -> Client {
    Client::phone(
        BASE,
        b.desk.world.fake.clone(),
        account_store::AccountStore::new(b.phone.chain.clone(), b.phone.home.path()),
        FakeClock::at(b.client.phone_now()),
    )
    .unwrap()
}
#[test]
fn cold_wakes_share_ticket_and_sealed_state_with_foreground() {
    let b = ready();
    event(&b, 9);
    let worker = cold(&b);
    std::thread::scope(|s| {
        let other = s.spawn(|| b.client.access_token().unwrap());
        assert!(receive(&worker, Some(id(9))).show.is_some());
        other.join().unwrap();
    });
    assert_eq!(
        b.desk
            .server
            .state()
            .calls
            .iter()
            .filter(|(_, path)| path == "device-tickets")
            .count(),
        1
    );
    let bytes = fs::read_to_string(b.phone.home.path().join(FILE)).unwrap();
    assert!(!bytes.contains("private"));
    let cache: Cache = serde_json::from_str(&bytes).unwrap();
    assert!(cache.events[&id(9)].sealed.is_some());
    assert!(receive(&cold(&b), Some(id(9))).show.is_none());
    event(&b, 4);
    assert!(receive(&worker, Some(id(4))).show.is_some());
}

#[test]
fn listing_and_delayed_wakes_do_not_revive_ended_events() {
    let b = ready();
    receive(&b.client, Some(id(99)));
    for (n, state) in [
        (7, NotificationState::Seen),
        (8, NotificationState::Resolved),
    ] {
        let e = event(&b, n);
        b.desk.server.state().events.get_mut(&e.id).unwrap().state = state;
        assert!(receive(&b.client, None).cancel.contains(&e.id));
        event(&b, n);
        assert!(receive(&b.client, Some(e.id)).show.is_none());
    }
    let mut old = event(&b, 9);
    old.created -= WINDOW;
    b.desk.server.state().events.insert(old.id, old);
    assert!(receive(&b.client, Some(id(9))).show.is_none());
}

#[test]
fn newer_epochs_are_taken_up_and_removal_wipes_the_cache() {
    let b = ready();
    event(&b, 3);
    assert!(receive(&b.client, Some(id(3))).show.is_some());
    rotate(&b.desk, &[]);
    event(&b, 4);
    assert!(receive(&b.client, Some(id(4))).show.is_some());
    assert_eq!(keys::held(&b.client).unwrap().trusted().unwrap().epoch, 2);
    rotate(&b.desk, &[b.device]);
    assert!(receive(&b.client, Some(id(4))).clear);
    assert!(!b.phone.home.path().join(FILE).exists());
}

#[test]
fn service_and_phone_must_opt_in_and_mutes_precede_delivery() {
    let b = Bench::new();
    event(&b, 3);
    assert!(receive(&b.client, Some(id(3))).show.is_none());
    b.desk.server.state().notifications = Some(NotificationsCapability {
        state: NotificationsState::On,
        senders: vec![],
    });
    assert!(receive(&b.client, Some(id(3))).show.is_none());
    for (i, p) in [
        json!({"on":true,"question":false}),
        json!({"on":true,"machines":[id(2)]}),
        json!({"on":true,"projects":{(id(2).to_string()):["private project"]}}),
    ]
    .into_iter()
    .enumerate()
    {
        choices(&b, i as u64 + 1, p);
        let e = event(&b, i as u8 + 4);
        assert!(receive(&b.client, Some(e.id)).show.is_none());
    }
}
#[test]
fn unknown_epoch_and_offline_fallback_respect_choices() {
    let b = ready();
    for n in [5, 6] {
        let mut e = event(&b, n);
        e.sealed.as_mut().unwrap().0[1..5].copy_from_slice(&99u32.to_be_bytes());
        b.desk.server.state().events.insert(e.id, e);
        if n == 6 {
            choices(&b, 2, json!({"on":true,"permission":false}));
        }
        assert_eq!(receive(&b.client, Some(id(n))).show.is_some(), n == 5);
        b.desk.server.state().offline = true;
        let offline = receive(&b.client, Some(id(n + 2)));
        assert!(offline.retry);
        assert_eq!(offline.show.is_some(), n == 5);
        b.desk.server.state().offline = false;
    }
}

#[test]
fn muted_project_keeps_its_identity_across_rotation() {
    let b = ready();
    let old = b.put_project(1, 1, "github.com/a/p", true);
    b.reader.refresh().unwrap();
    rotate(&b.desk, &[]);
    let new = b.put_project(1, 2, "github.com/a/p", true);
    assert_ne!(old, new);
    choices(
        &b,
        2,
        json!({"on":true,"projects":{(id(2).to_string()):[old]}}),
    );
    let mut e = event(&b, 6);
    let held = b.desk.world.record();
    let keys = held.epoch_keys().unwrap();
    let mut body = open_notification(
        keys,
        &id(1),
        &e.id,
        &e.host,
        e.sealed.as_ref().unwrap().as_slice(),
    )
    .unwrap();
    body.project = new;
    e.sealed = Some(Bytes(
        seal_notification(keys, &id(1), &e.id, &body).unwrap(),
    ));
    b.desk.server.state().events.insert(e.id, e);
    assert!(receive(&b.client, Some(id(6))).cancel.contains(&id(6)));
    event(&b, 7);
    assert!(receive(&b.client, Some(id(7))).show.is_some());
}

#[test]
fn a_missing_or_uncertified_host_cannot_alert() {
    let b = ready();
    event(&b, 6);
    let other = b.desk.world.device(3, "Other");
    b.desk
        .server
        .state()
        .devices
        .get_mut(&id(2))
        .unwrap()
        .certificate = other.certificate;
    assert!(receive(&b.client, Some(id(6))).cancel.contains(&id(6)));
    b.desk.server.state().devices.remove(&id(2));
    event(&b, 7);
    assert!(receive(&b.client, Some(id(7))).cancel.contains(&id(7)));
}

#[test]
fn a_phone_behind_the_service_accepts_a_fresh_event() {
    let b = ready();
    for (n, offset) in [(4, SKEW), (5, SKEW + 1)] {
        let mut e = event(&b, n);
        e.created += offset;
        e.expires += offset;
        b.desk.server.state().events.insert(e.id, e);
        assert_eq!(
            receive(&b.client, Some(id(n))).show.is_some(),
            offset <= SKEW
        );
    }
}

#[test]
fn paging_follows_wire_order_and_reaches_the_last_cancellation() {
    let b = ready();
    b.desk.server.state().page = 1;
    for n in [2, 255, 42] {
        event(&b, n);
    }
    assert!(receive(&b.client, Some(id(42))).show.is_some());
    b.desk.server.state().events.get_mut(&id(42)).unwrap().state = NotificationState::Resolved;
    let result = receive(&b.client, None);
    assert!(!result.retry);
    assert_eq!(result.cancel, vec![id(42)]);
    let cached = Cache::load(&b.phone.home.path().join(FILE), id(1), b.device).unwrap();
    assert!(cached.events.contains_key(&id(255)));
    assert!(cached.events.contains_key(&id(2)));
    assert_eq!(
        b.desk
            .server
            .state()
            .calls
            .iter()
            .filter(|(_, path)| path == "notifications")
            .count(),
        3
    );
}

#[test]
fn listing_requires_cached_capability_and_opt_in() {
    let b = ready();
    let list = || {
        let before = b.desk.server.state().calls.len();
        assert!(!b.reader.inbox_enabled());
        receive(&b.client, None);
        assert_eq!(b.desk.server.state().calls.len(), before);
    };
    list();
    assert!(!b.phone.home.path().join(FILE).exists());
    receive(&b.client, Some(id(3)));
    assert!(b.reader.inbox_enabled());
    choices(&b, 2, json!({"on":false}));
    receive(&b.client, Some(id(4)));
    list();
    b.desk.server.state().notifications = None;
    choices(&b, 3, json!({"on":true}));
    receive(&b.client, Some(id(5)));
    list();
}

#[test]
fn a_gateway_refusal_keeps_notices_and_consumed_ids() {
    let b = ready();
    event(&b, 3);
    assert!(receive(&b.client, Some(id(3))).show.is_some());
    b.desk.server.state().gateway_unauthorized = true;
    let refusal = receive(&b.client, Some(id(3)));
    assert!(!refusal.clear);
    assert!(refusal.retry);
    b.desk.server.state().gateway_unauthorized = false;
    let duplicate = receive(&b.client, Some(id(3)));
    assert!(!duplicate.retry && duplicate.show.is_none());
}
