use super::*;
use crate::{
    account_api::fake::{clock::FakeClock, machine::id, BASE},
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
        project: b.ids().notification_project("/private"),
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
    let sealed = crate::account_crypto::envelope::seal_named(
        b.desk.world.record().epoch_keys().unwrap(),
        &id(1),
        &id(n),
        &crate::account_crypto::envelope::NamedNotification {
            body: content,
            project_name: Some("private".into()),
            harness: Some("codex".into()),
            presentation: None,
        },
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
fn folder_mutes_use_the_sending_hosts_id_and_path_without_account_projects() {
    let b = Bench::new();
    let row = (
        id(2).to_string(),
        "/private".to_string(),
        "private".to_string(),
    );
    let rows = folders(
        &b.client,
        [row.clone(), row.clone(), (id(4).to_string(), row.1, row.2)].into_iter(),
    )
    .unwrap();
    let list = rows.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_ne!(list[0]["host"], list[1]["host"]);
    assert!(list
        .iter()
        .all(|p| p["ids"][0] == b.ids().notification_project("/private")));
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
        json!({"on":true,"projects":{(id(2).to_string()):[b.ids().notification_project("/private")]}}),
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
}

#[test]
fn local_filters_are_sealed_and_do_not_cross_machines() {
    let b = ready();
    let e = event(&b, 23);
    let project = b.ids().notification_project("/private");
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
    assert_eq!(body.fields[crate::protocol::CONDUCT_QUESTIONS].value, true);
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

fn not_sent(b: &Bench, n: u8, session: &str, why: Why) -> NotSent {
    let not_sent = NotSent {
        message: id(70),
        host: id(2),
        session: session.into(),
        why,
    };
    event_with(b, n, |content| {
        *content = not_sent.content(content.created);
    });
    not_sent
}

#[test]
fn a_message_that_was_not_sent_is_told_once_and_shows_no_notice_of_its_own() {
    let b = ready();
    for (n, why) in [
        (4, Why::SessionGone),
        (5, Why::Moved { to: Some(id(3)) }),
        (6, Why::Moved { to: None }),
    ] {
        let told = not_sent(&b, n, "session", why);
        let out = receive(&b.client, Some(id(n)));
        assert_eq!(out.not_sent, [told]);
        assert!(out.show.is_none() && out.details.is_none() && !out.retry);
        assert!(receive(&b.client, Some(id(n))).not_sent.is_empty());
        assert!(receive(&b.client, None).not_sent.is_empty());
    }
    // A listing that comes before the wake tells of it too.
    let told = not_sent(&b, 7, "session", Why::Waited);
    assert_eq!(receive(&b.client, None).not_sent, [told]);
}

#[test]
fn a_reason_a_newer_computer_gives_is_told_as_a_refusal() {
    let b = ready();
    event_with(&b, 4, |content| {
        *content = NotSent {
            message: id(70),
            host: id(2),
            session: "session".into(),
            why: Why::Waited,
        }
        .content(content.created);
        content.text = Some(r#"{"why":"new_one","more":1}"#.into());
    });
    let out = receive(&b.client, Some(id(4)));
    assert_eq!(out.not_sent[0].why, Why::Refused);
}

#[test]
fn a_phone_that_does_not_know_the_kind_ends_it_unsaid() {
    let b = ready();
    // Without its reason it is read as any unknown kind is.
    event_with(&b, 4, |content| {
        let known = NotSent {
            message: id(70),
            host: id(2),
            session: "session".into(),
            why: Why::Waited,
        };
        *content = known.content(content.created);
        content.text = None;
    });
    let out = receive(&b.client, Some(id(4)));
    assert!(out.show.is_none() && out.not_sent.is_empty() && !out.retry);
    assert_eq!(out.cancel, [id(4)]);
}

#[test]
fn a_message_that_was_not_sent_is_heard_again_where_it_could_not_be_written_down() {
    let b = ready();
    let told = not_sent(&b, 4, "session", Why::SessionGone);
    let out = receive_keeping(&b.client, Some(id(4)), |_| false);
    assert!(out.retry && out.not_sent.is_empty());
    let kept = std::cell::RefCell::new(vec![]);
    let out = receive_keeping(&b.client, Some(id(4)), |said| {
        kept.borrow_mut().extend_from_slice(said);
        true
    });
    assert!(!out.retry);
    assert_eq!(kept.into_inner(), [told]);
}

#[test]
fn a_notice_of_a_message_follows_the_choices_of_its_machine_and_project() {
    let b = ready();
    let project = b.ids().notification_project("/private");
    let other = b.ids().notification_project("/other");
    b.reader.refresh().unwrap();
    let host = id(2).to_string();
    let off = |id: &str| json!({"on":true,"projects":{(host.clone()):[id]}});
    for (fields, token, told) in [
        (
            json!({"on":true,"question":false,"finished":false}),
            "muted",
            true,
        ),
        (json!({"on":true,"machines":[host]}), "muted", false),
        (off(&project), "muted", false),
        (off(&other), "muted", true),
        (off(&other), "deleted", true),
        (off(&b.ids().id("project", "old")), "muted", true),
        (json!({"on":true}), "deleted", true),
        (json!({"on":false}), "muted", false),
    ] {
        choices(&b, fields.clone());
        let row = json!({"project":"/private","projectName":"private","harness":"codex"});
        let says = Sessions::read(&b.client)
            .unwrap()
            .of(&id(2), (token == "muted").then_some(&row));
        if told && token == "muted" {
            assert_eq!(says.as_ref().unwrap()["project"], "private");
        }
        assert_eq!(says.is_some(), told, "{fields} {token}");
    }
}

#[test]
fn the_devices_are_read_once_for_all_notices() {
    let b = ready();
    let listed = || {
        let state = b.desk.server.state();
        state
            .calls
            .iter()
            .filter(|(_, path)| path == "devices")
            .count()
    };
    let before = listed();
    let sessions = Sessions::read(&b.client).unwrap();
    for _token in ["one", "two", "three"] {
        assert!(sessions.of(&id(2), None).is_some());
    }
    assert_eq!(listed(), before + 1);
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
fn an_iphone_shows_no_notice_of_a_message_that_was_not_sent() {
    let b = ready();
    not_sent(&b, 14, "session", Why::Refused);
    let woken = apple_delivery(&b.client, Some(id(14)), false);
    assert!(woken.show.is_none() && woken.cancel.contains(&id(14)));
    // One that iOS showed while the app was closed goes at the next check.
    not_sent(&b, 15, "session", Why::Refused);
    let checked = apple_delivery(&b.client, None, false);
    assert!(checked.show.is_none() && checked.cancel.contains(&id(15)));
    assert_eq!(checked.waiting, Some(vec![]));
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

#[test]
fn hiding_details_keeps_the_verified_presentation_destination() {
    use crate::account_crypto::envelope::{seal_named, NamedNotification};
    for text in [false, true] {
        let b = ready();
        choices(&b, json!({"on": true, "text": text}));
        let mut event = event_with(&b, 17, |c| c.text = Some("Which layout?".into()));
        let held = b.desk.world.record();
        let keys = held.epoch_keys().unwrap();
        let content = open_notification(
            keys,
            &id(1),
            &event.id,
            &event.host,
            event.sealed.as_ref().unwrap().as_slice(),
        )
        .unwrap();
        let presentation = json!({"id":"two","about":"2 mockups"});
        let notice = NamedNotification {
            body: content,
            project_name: Some("private".into()),
            harness: Some("codex".into()),
            presentation: Some(presentation.clone()),
        };
        // A phone reading only the original fields can still open the conversation.
        let original: NotificationContent =
            serde_json::from_slice(&serde_json::to_vec(&notice).unwrap()).unwrap();
        assert_eq!(original, notice.body);
        let sealed = seal_named(keys, &id(1), &event.id, &notice).unwrap();
        assert_eq!(
            open_notification(keys, &id(1), &event.id, &event.host, &sealed).unwrap(),
            notice.body
        );
        event.sealed = Some(Bytes(sealed));
        b.desk.server.state().events.insert(event.id, event.clone());
        let details = receive(&b.client, Some(event.id)).details.unwrap();
        assert_eq!(details["project"].as_str(), text.then_some("private"));
        assert_eq!(details["harness"], "codex");
        assert_eq!(details["about"].as_str(), text.then_some("2 mockups"));
        assert_eq!(details["text"].as_str(), text.then_some("Which layout?"));
        assert_eq!(
            destination(&b.client, event.id)["presentation"],
            presentation
        );
    }
}

#[test]
fn a_hidden_finished_alert_omits_session_and_location() {
    let b = ready();
    choices(&b, json!({"on": true, "text": false}));
    let event = event_with(&b, 17, |c| {
        c.kind = NotificationKind::Finished;
        c.request = None;
    });
    let details = receive(&b.client, Some(event.id)).details.unwrap();
    for field in ["title", "project", "name", "about", "text"] {
        assert!(details[field].is_null(), "{field}");
    }
}

#[test]
fn sealed_names_reach_both_notice_and_destination() {
    let b = ready();
    let e = event(&b, 8);
    let out = receive(&b.client, Some(e.id));
    for one in [out.details.unwrap(), out.destination.unwrap()] {
        assert_eq!(one["project"], "private");
        assert_eq!(one["harness"], "codex");
    }
    let old = b.ids().id("project", "old");
    choices(
        &b,
        json!({"on":true,"projects":{(id(2).to_string()):[old]}}),
    );
    assert_eq!(
        settings(&b.client, None).unwrap()["choices"]["projects"],
        json!({})
    );
}

/// The emulator replays these answers at the worker's delivery boundary.
/// Only the in-memory service knows the events and the phone's choices.
#[test]
fn android_notification_wakes() {
    let b = ready();
    let mut wakes = Vec::new();
    let mut wake = |id| {
        let d = receive(&cold(&b), Some(id));
        wakes.push(json!({
            "id": id, "show": d.show, "cachedKind": d.cached_kind, "details": d.details,
            "update": d.details.as_ref().map(|_| id), "cancel": d.cancel, "clear": d.clear,
        }));
        d.show.is_some()
    };
    for (n, fields) in [
        (4, json!({"permission":false})),
        (5, json!({"machines":[id(2)]})),
        (
            6,
            json!({"projects":{(id(2).to_string()):[b.ids().notification_project("/private")]}}),
        ),
        (7, json!({})),
    ] {
        let mut fields = fields;
        fields["on"] = json!(true);
        choices(&b, fields);
        let event = event_with(&b, n, |body| {
            body.kind = NotificationKind::Permission;
            body.session = "relay".into();
            body.request = Some("r1".into());
        });
        assert_eq!(wake(event.id), n == 7);
    }
    assert!(!wake(id(7)));
    let tap = destination(&b.client, id(7));
    assert_eq!(tap["request"], "r1");
    println!("android-notifications {}", json!({"wakes":wakes,"tap":tap}));
}

#[test]
fn a_turn_question_opens_the_composer_and_uses_one_channel() {
    for (questions, finished, channel) in [
        (true, false, "question"),
        (true, true, "question"),
        (false, true, "finished"),
        (false, false, ""),
    ] {
        let b = ready();
        choices(
            &b,
            json!({"on":true,"question":questions,"finished":finished}),
        );
        let event = event_with(&b, 23, |body| {
            body.turn = Some(42);
            body.request = None;
            body.text = Some("Which region?".into());
        });
        let mut delivery = receive(&b.client, Some(event.id));
        if channel.is_empty() {
            assert!(delivery.show.is_none());
            continue;
        }
        let details = delivery.details.as_ref().unwrap();
        assert_eq!(details["kind"], channel);
        assert_eq!(
            details["text"].as_str(),
            questions.then_some("Which region?")
        );
        let tap = destination(&b.client, event.id);
        assert_eq!(tap["token"], "private session");
        assert!(tap["request"].is_null());
        delivery.suppress_visible(|_, _, alert| alert == &Alert::Finished);
        assert!(delivery.show.is_none());
    }
}
