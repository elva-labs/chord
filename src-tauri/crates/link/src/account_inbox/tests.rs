use super::*;
use crate::{
    account_api::fake::{clock::FakeClock, machine::id, BASE},
    account_crypto::envelope::seal_notification,
    account_phone::tests::rotate,
    account_records::tests::Bench,
};
use serde_json::json;

fn choices(b: &Bench, fields: serde_json::Value) {
    settings(&b.client, Some(serde_json::from_value(fields).unwrap())).unwrap();
}
fn ready() -> Bench {
    let b = Bench::new();
    b.desk.server.state().notifications = Some(NotificationsCapability {
        state: NotificationsState::On,
        senders: vec![],
    });
    choices(&b, json!({"on":true}));
    b
}
fn event(b: &Bench, n: u8) -> Notification {
    event_with(b, n, |_| {})
}
fn event_with(b: &Bench, n: u8, change: impl FnOnce(&mut NotificationContent)) -> Notification {
    let now = b.client.phone_now();
    let mut content = NotificationContent {
        version: 1,
        kind: NotificationKind::Question,
        host: id(2),
        project: b.put_project(1, 1, "github.com/a/private", true),
        session: "private session".into(),
        conversation: None,
        turn: None,
        request: Some("request".into()),
        title: "private title".into(),
        text: None,
        created: now,
        expires: now + 3600,
    };
    change(&mut content);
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
        json!({"on":true,"projects":{(id(2).to_string()):[b.put_project(1,1,"github.com/a/private",true)]}}),
    ]
    .into_iter()
    .enumerate()
    {
        choices(&b, p);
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
            choices(&b, json!({"on":true,"permission":false}));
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
    assert!(b.reader.inbox_enabled());
    receive(&b.client, Some(id(3)));
    assert!(b.reader.inbox_enabled());
    choices(&b, json!({"on":false}));
    receive(&b.client, Some(id(4)));
    list();
    b.desk.server.state().notifications = None;
    choices(&b, json!({"on":true}));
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

#[test]
fn tap_checks_current_state_and_never_marks_seen() {
    let b = ready();
    let e = event(&b, 13);
    assert_eq!(destination(&b.client, e.id), "expired");
    let notice = receive(&b.client, Some(e.id));
    assert_eq!(notice.details.unwrap()["title"], "private title");
    let result = destination(&b.client, e.id);
    assert_eq!(result["token"], "private session");
    assert_eq!(result["request"], "request");
    b.desk.server.state().offline = true;
    assert_eq!(destination(&b.client, e.id), "unavailable");
    b.desk.server.state().offline = false;
    assert_eq!(destination(&b.client, e.id), result);
    b.desk.server.state().events.remove(&e.id);
    assert_eq!(destination(&b.client, e.id), "expired");
}

#[test]
fn a_finished_page_silences_only_a_verified_finished_turn() {
    let b = ready();
    for (n, turn) in [(21, Some(55)), (22, None)] {
        event_with(&b, n, |body| {
            body.kind = NotificationKind::Finished;
            body.turn = turn;
            body.request = None;
        });
        let mut delivery = receive(&b.client, Some(id(n)));
        assert!(delivery.show.is_some());
        delivery.suppress_visible(|host, session, alert| {
            host == id(2).to_string() && session == "private session" && alert == &Alert::Finished
        });
        assert_eq!(delivery.show.is_none(), turn.is_some());
    }
}

#[test]
fn a_question_with_a_starter_opens_the_asking_session() {
    let b = ready();
    let event = event_with(&b, 21, |body| body.conversation = Some("parent".into()));
    assert!(receive(&b.client, Some(event.id)).show.is_some());
    let tap = destination(&b.client, event.id);
    assert_eq!(tap["machine"], id(2).to_string());
    assert_eq!(tap["token"], "private session");
    assert_eq!(tap["request"], "request");
}

#[test]
fn a_child_permission_opens_and_is_silenced_only_in_the_child() {
    let b = ready();
    event_with(&b, 21, |body| {
        body.kind = NotificationKind::Permission;
        body.conversation = Some("parent".into());
    });
    let mut delivery = receive(&b.client, Some(id(21)));
    let request = Alert::Request("request".into());
    delivery.suppress_visible(|_, token, alert| token == "parent" && alert == &request);
    delivery.suppress_visible(|host, _, _| host == id(3).to_string());
    delivery.suppress_visible(|_, _, alert| alert == &Alert::Request("other".into()));
    delivery.suppress_visible(|_, _, alert| alert == &Alert::Finished);
    assert!(delivery.show.is_some());
    delivery.suppress_visible(|host, token, alert| {
        host == id(2).to_string() && token == "private session" && alert == &request
    });
    assert!(delivery.show.is_none() && delivery.details.is_none());
    assert!(receive(&b.client, Some(id(21))).show.is_none());
    let tap = destination(&b.client, id(21));
    assert_eq!(tap["token"], "private session");
    assert_eq!(tap["request"], "request");
    b.put_project(2, 2, "github.com/a/private", false);
    assert_eq!(destination(&b.client, id(21)), "expired");
}

#[test]
fn local_filters_are_sealed_and_do_not_cross_machines() {
    let b = ready();
    let e = event(&b, 23);
    let project = b.put_project(1, 1, "github.com/a/private", true);
    choices(
        &b,
        json!({"on":true,"projects":{(id(3).to_string()):[project,"private alias"]}}),
    );
    assert!(receive(&cold(&b), Some(e.id)).show.is_some());
    let saved = fs::read_to_string(b.phone.home.path().join(FILE)).unwrap();
    assert!(!saved.contains("private alias"));
    assert!(!saved.contains(&project));
}

fn with_sender() -> Bench {
    let b = ready();
    b.desk
        .server
        .state()
        .notifications
        .as_mut()
        .unwrap()
        .senders
        .push(PushSender {
            provider: PushProvider::Fcm,
            environment: if cfg!(debug_assertions) {
                PushEnvironment::Dev
            } else {
                PushEnvironment::Production
            },
            address_versions: vec![FCM_REGISTRATION_TOKEN],
        });
    b
}

#[test]
fn edits_apply_offline_then_merge_on_the_host_without_replacing_unknown_fields() {
    let b = ready();
    let record_id = b.device.to_string();
    b.desk.server.state().offline = true;
    choices(&b, json!({"on":true,"question":false}));
    assert!(maintain(&b.client, true, || panic!()).is_err());
    let saved = Cache::load(&b.phone.home.path().join(FILE), id(1), b.device).unwrap();
    assert_eq!(
        saved
            .choices(&current(&b.client).unwrap())
            .unwrap()
            .question,
        Some(false)
    );
    b.desk.server.state().offline = false;
    b.put(b.sealed(
        "notifications",
        &record_id,
        1,
        1,
        json!({"extension":4,"text":false}),
    ));
    assert_eq!(
        maintain(&cold(&b), true, || panic!()).unwrap(),
        Registration::Unsupported
    );
    let (held, api, device) = b.client.account_snapshot().unwrap();
    let (version, body) = registration::remote(&api, &held, device).unwrap();
    assert_eq!(version, 2);
    assert_eq!(body.fields["question"].value, false);
    assert_eq!(body.fields["text"].value, false);
    assert_eq!(body.fields["extension"].value, 4);
    choices(&b, json!({"on":true,"question":false,"permission":false}));
    maintain(&b.client, true, || None).unwrap();
    let (_, new) = registration::remote(&api, &held, device).unwrap();
    assert_eq!(body.fields["question"], new.fields["question"]);
    assert!(new.fields["permission"].stamp > body.fields["permission"].stamp);
}

#[test]
fn choices_signal_only_after_a_write_including_opt_out() {
    let b = ready();
    let writes = std::cell::Cell::new(0);
    let send = || maintain_with_publish(&b.client, true, || None, || writes.set(writes.get() + 1));
    b.desk.server.state().offline = true;
    assert!(send().is_err());
    assert_eq!(writes.get(), 0);
    b.desk.server.state().offline = false;
    send().unwrap();
    send().unwrap();
    assert_eq!(writes.get(), 1);
    choices(&b, json!({"on":false}));
    send().unwrap();
    assert_eq!(writes.get(), 2);
}

#[test]
fn registration_refresh_replacement_refusal_and_removal() {
    let b = with_sender();
    let register = |value: &str| maintain(&b.client, true, || Some(value.into())).unwrap();
    let seconds = b.desk.server.state().now + 86400 - b.client.phone_now();
    assert_eq!(register("first"), Registration::RefreshIn(seconds));
    register("replacement");
    assert_eq!(
        b.desk.server.state().registrations[&b.device].address,
        "replacement"
    );
    maintain(&b.client, false, || panic!()).unwrap();
    assert!(b.desk.server.state().registrations.is_empty());
    register("again");
    choices(&b, json!({"on":false}));
    maintain(&b.client, true, || panic!()).unwrap();
    assert!(b.desk.server.state().registrations.is_empty());
    choices(&b, json!({"on":true}));
    register("again");
    unregister(&b.client);
    assert!(b.desk.server.state().registrations.is_empty());
    b.desk.server.state().registration_missing = true;
    assert_eq!(register("again"), Registration::OlderService);
    b.desk
        .server
        .state()
        .notifications
        .as_mut()
        .unwrap()
        .senders[0]
        .address_versions = vec![2];
    assert_eq!(
        maintain(&b.client, true, || panic!()).unwrap(),
        Registration::Unsupported
    );
}

#[test]
fn opting_out_while_waiting_for_the_provider_prevents_registration() {
    let b = with_sender();
    let result = maintain(&b.client, true, || {
        choices(&b, json!({"on":false}));
        Some("stale".into())
    });
    assert!(matches!(result, Err(Error::SessionChanged)));
    assert!(b.desk.server.state().registrations.is_empty());
}

#[test]
fn offline_wake_uses_the_verified_channel_without_showing_cached_text() {
    let b = ready();
    let e = event(&b, 9);
    assert!(receive(&b.client, None).show.is_none());
    b.desk.server.state().offline = true;
    let mut delivery = receive(&cold(&b), Some(e.id));
    assert!(delivery.show.is_some());
    assert!(delivery.details.is_none());
    delivery.suppress_visible(|_, token, alert| {
        token == "private session" && alert == &Alert::Request("request".into())
    });
    assert!(delivery.show.is_none());
    assert!(matches!(
        delivery.cached_kind,
        Some(NotificationKind::Question)
    ));
}

#[test]
fn apple_requires_the_signed_environment_and_a_hex_token() {
    let b = with_sender();
    let target = PushTarget::AppleSandbox;
    let register =
        |token: &str| maintain_for(&b.client, target, true, || Some(token.into()), || {});
    assert_eq!(register("ab").unwrap(), Registration::Unsupported);
    b.desk
        .server
        .state()
        .notifications
        .as_mut()
        .unwrap()
        .senders
        .push(PushSender {
            provider: PushProvider::Apns,
            environment: PushEnvironment::Sandbox,
            address_versions: vec![APNS_DEVICE_TOKEN],
        });
    assert_eq!(
        settings_for(&b.client, None, PushTarget::AppleProduction).unwrap()["unsupported"],
        true
    );
    assert_eq!(
        settings_for(&b.client, None, target).unwrap()["unsupported"],
        false
    );
    assert!(register("abc").is_err());
    assert!(matches!(register("abcd"), Ok(Registration::RefreshIn(_))));
    register("012345").unwrap();
    let address = b.desk.server.state().registrations[&b.device].clone();
    assert_eq!(address.provider, PushProvider::Apns);
    assert_eq!(address.environment, PushEnvironment::Sandbox);
    assert_eq!(address.address, "012345");
    maintain_for(&b.client, target, false, || panic!(), || {}).unwrap();
    assert!(b.desk.server.state().registrations.is_empty());
}

#[test]
fn apple_can_display_before_the_app_has_a_receipt() {
    let b = ready();
    let e = event(&b, 13);
    assert_eq!(destination(&b.client, e.id), "expired");
    assert_eq!(
        apple_destination(&b.client, e.id)["token"],
        "private session"
    );
    b.desk.server.state().offline = true;
    assert!(receive(&b.client, None).waiting.is_none());
    b.desk.server.state().offline = false;
    assert_eq!(receive(&b.client, None).waiting, Some(vec![e.id]));
    b.desk.server.state().events.remove(&e.id);
    assert_eq!(receive(&b.client, None).waiting, Some(vec![]));
    assert_eq!(apple_destination(&b.client, e.id), "expired");
}

#[test]
fn periodic_apple_checks_only_list_until_a_new_event_arrives() {
    let b = ready();
    let first = event(&b, 13);
    receive(&b.client, None);
    b.desk.server.state().calls.clear();
    assert_eq!(
        apple_delivery(&b.client, None, true).waiting,
        Some(vec![first.id])
    );
    {
        let server = b.desk.server.state();
        assert_eq!(server.calls.len(), 1);
        assert_eq!(server.calls[0].1, "notifications");
    }
    let next = event(&b, 14);
    b.desk.server.state().events.remove(&first.id);
    let changed = apple_delivery(&b.client, None, true);
    assert_eq!(changed.waiting, Some(vec![next.id]));
    assert!(changed.cancel.contains(&first.id));
    b.desk.server.state().events.remove(&next.id);
    assert!(apple_delivery(&b.client, None, true)
        .cancel
        .contains(&next.id));
}

#[test]
fn an_unreachable_apple_event_can_sound_unless_known_over_or_off() {
    let b = ready();
    let e = event(&b, 13);
    b.desk.server.state().events.remove(&e.id);
    receive(&b.client, Some(e.id));
    choices(&b, json!({"on":true,"finished":false}));
    b.desk.server.state().offline = true;
    assert!(apple_delivery(&b.client, Some(e.id), false).show.is_none());
    assert!(apple_delivery(&b.client, Some(id(14)), false)
        .show
        .is_some());
    choices(&b, json!({"on":false}));
    assert!(apple_delivery(&b.client, Some(id(15)), false)
        .show
        .is_none());
}

#[test]
fn apple_retry_keeps_known_mutes_and_the_visible_request_silent() {
    let b = ready();
    let e = event(&b, 9);
    receive(&b.client, None);
    choices(&b, json!({"on":true,"finished":false}));
    b.desk.server.state().offline = true;
    let mut delivery = apple_delivery(&b.client, Some(e.id), false);
    assert!(delivery.retry && delivery.show.is_some());
    delivery.suppress_visible(|_, token, _| token == "private session");
    assert!(delivery.show.is_none());
    choices(&b, json!({"on":true,"question":false}));
    assert!(apple_delivery(&b.client, Some(e.id), false).show.is_none());
}
