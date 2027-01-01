// The host's state machine, driven with a clock the test sets and a client
// played by the relay's own client half: who may open the host, the
// handshake, the session's lines both ways, and removals.

use std::time::{Duration, Instant};

use super::bridge::{incoming_line, outgoing};
use super::host::{Host, Out};
use super::test_support::{account, ask, id, listed, machine, removal, to_host, Machine, UNIX};
use super::{Identity, Peers};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::relay::{sign_here, Here, ProtocolRange};
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::wire::{
    here_flags, CloseReason, DeviceList, FrameHeader, FrameKind, Id, Platform, RemovalHead, Topic,
    NO_SESSION,
};
use crate::account_crypto::AccountSigningKey;
use crate::relay::journal::Event as Recorded;
use crate::relay::records::{Incoming, Outgoing};
use crate::relay::session::{End, Opening, Session};

const RANGE: ProtocolRange = ProtocolRange {
    oldest: 1,
    newest: 1,
};

struct World {
    ask: AccountSigningKey,
    host_machine: Machine,
    client: Machine,
    host: Host,
    t0: Instant,
}

fn peers(world_ask: &AccountSigningKey, list: &DeviceList, log: RemovalLog) -> Peers {
    Peers::new(&account(), &world_ask.public(), list, log, [])
}

fn world() -> World {
    let ask = ask(1);
    let host_machine = machine(0x40, &ask);
    let client = machine(0xc1, &ask);
    let list = listed(&[&host_machine, &client]);
    let me = Identity {
        account: account(),
        device: host_machine.id,
        keys: DeviceKeys::from_secrets(&host_machine.keys.secrets()),
        aspks: vec![ask.public()],
    };
    let host = Host::new(
        me,
        peers(&ask, &list, RemovalLog::default()),
        RANGE,
        "1.0.0",
    );
    World {
        ask,
        host_machine,
        client,
        host,
        t0: Instant::now(),
    }
}

#[test]
fn project_creation_and_cloning_check_the_hosts_list_even_when_the_greeting_claims_a_computer() {
    use crate::caller::{from_device, By, RelayDevice};
    use serde_json::json;

    crate::scratch::isolate();
    let dir = crate::scratch::Scratch::new("relay-create");
    let core = crate::Core::new(std::sync::Arc::new(
        crate::events::testing::Recorder::default(),
    ));
    let ask = ask(1);
    let client = machine(0xc1, &ask);
    let mut list = listed(&[&client]);
    for (name, platform) in [
        ("missing", None),
        ("unknown", Some(Platform::Unknown)),
        ("phone", Some(Platform::Ios)),
        ("android", Some(Platform::Android)),
        ("computer", Some(Platform::Macos)),
    ] {
        let id = if let Some(platform) = platform {
            list.devices[0].platform = platform;
            client.id
        } else {
            id(0x11)
        };
        let peers = peers(&ask, &list, RemovalLog::default());
        let device = RelayDevice {
            id,
            platform: peers.platform(&id),
        };
        let result = from_device(Some(device), || {
            crate::protocol::dispatch_by(
                &core,
                "create_project",
                json!({"path":dir.path(),"name":name}),
                Some(By::from_hello(
                    &json!({"client":"desktop","platform":"macos"}),
                )),
                |_| Box::new(|_| true),
            )
        });
        let clone = from_device(Some(device), || {
            crate::protocol::dispatch_by(
                &core,
                "clone_repository",
                json!({"op":"parse","address":"team/demo"}),
                Some(By::from_hello(
                    &json!({"client":"desktop","platform":"macos"}),
                )),
                |_| Box::new(|_| true),
            )
        });
        if name == "computer" {
            assert_eq!(clone.unwrap()["remote"], "github.com/team/demo");
            result.unwrap();
            assert!(dir.join(name).is_dir());
        } else {
            assert!(clone.unwrap_err().contains("Only a computer"));
            assert!(result.unwrap_err().contains("Only a computer"));
            assert!(!dir.join(name).try_exists().unwrap());
        }
    }
}

/// The client's `open` to the host, with what it finishes the handshake
/// with.
fn opening(client: &Machine, host: &Machine, session: Id, t0: Instant) -> (Opening, Vec<u8>) {
    super::test_support::opening(client, host, session, t0, UNIX, RANGE)
}

fn published(out: &[Out]) -> Vec<(Option<Id>, FrameHeader, Vec<u8>)> {
    out.iter()
        .filter_map(|o| match o {
            Out::Publish { to, frame } => {
                let (header, body) = FrameHeader::parse(frame).unwrap();
                Some((*to, header, body.to_vec()))
            }
            _ => None,
        })
        .collect()
}

/// Opens a session from the world's client, and hands back the client's
/// side of it.
fn opened(world: &mut World, session: Id) -> Session {
    let (opening, frame) = opening(&world.client, &world.host_machine, session, world.t0);
    let topic = to_host(&world.client, &world.host_machine);
    let out = world.host.heard(&topic, &frame, world.t0, UNIX);
    assert!(out.contains(&Out::Attach {
        peer: crate::caller::RelayDevice {
            id: world.client.id,
            platform: Some(Platform::Linux)
        },
        session
    }));
    let sent = published(&out);
    assert_eq!(sent.len(), 1);
    let (to, header, body) = &sent[0];
    assert_eq!(*to, Some(world.client.id));
    assert_eq!(header.kind, FrameKind::Accept);
    assert_eq!(header.session, session);
    let (session, accepted) = opening
        .finish(&world.host_machine.keys.dsk_public(), body, world.t0)
        .unwrap();
    assert_eq!(accepted.protocol, RANGE);
    session
}

fn deliver(to: &mut Session, out: &[Out], now: Instant) -> Vec<Incoming> {
    let mut incoming = Vec::new();
    for (_, header, body) in published(out) {
        incoming.extend(to.receive(&header, &body, now).incoming);
    }
    incoming
}

fn refusal(out: &[Out]) -> Option<CloseReason> {
    let sent = published(out);
    match sent.as_slice() {
        [(_, header, body)] if header.kind == FrameKind::Close && header.counter == 0 => {
            Some(CloseReason::from(body[0]))
        }
        _ => None,
    }
}

#[test]
fn a_device_of_the_account_opens_the_host_and_lines_go_both_ways() {
    let mut world = world();
    let session_id = id(0x5e);
    let mut client = opened(&mut world, session_id);
    let topic = to_host(&world.client, &world.host_machine);
    let now = world.t0 + Duration::from_millis(10);

    // The client's hello reaches the hub as the line it sent.
    let hello = r#"{"id":1,"method":"hello","params":{"daemon":true}}"#;
    let frames = client.send(&outgoing(hello), now).unwrap();
    let out = world.host.heard(&topic, &frames[0], now, UNIX);
    assert_eq!(
        out,
        vec![Out::Lines {
            session: session_id,
            lines: vec![hello.to_string()]
        }]
    );

    // The answer goes at once; a terminal's output goes as its bytes and
    // reads back as the event it stood for.
    let answer = r#"{"id":1,"ok":{"instance":"x"}}"#;
    let out = world.host.send(session_id, answer, now);
    assert_eq!(
        deliver(&mut client, &out, now),
        vec![Incoming::Line(answer.to_string())]
    );
    let output = r#"{"event":"pty_output","payload":{"data":"aGk=","id":"t1","offset":7}}"#;
    let later = now + Duration::from_secs(1);
    let out = world.host.send(session_id, output, later);
    let heard = deliver(&mut client, &out, later);
    assert_eq!(
        heard,
        vec![Incoming::Terminal {
            terminal: "t1".into(),
            offset: 7,
            bytes: b"hi".to_vec()
        }]
    );
    let line: serde_json::Value = serde_json::from_str(&incoming_line(heard[0].clone())).unwrap();
    assert_eq!(
        line,
        serde_json::from_str::<serde_json::Value>(output).unwrap()
    );
    assert_eq!(world.host.attached(), vec![(world.client.id, 1)]);

    // The hub's client leaving closes the session.
    let out = world.host.client_gone(session_id, later);
    assert!(out.contains(&Out::Detach {
        session: session_id,
        end: Recorded::SessionEnded
    }));
    let (_, header, body) = &published(&out)[0];
    assert_eq!(header.kind, FrameKind::Close);
    let received = client.receive(header, body, later);
    assert_eq!(
        received.end,
        Some(crate::relay::session::End::Closed(CloseReason::Done))
    );
    assert!(world.host.attached().is_empty());
}

#[test]
fn a_device_whose_signed_removal_the_host_holds_is_refused_whatever_the_list_says() {
    let mut world = world();
    let remover = machine(0x02, &world.ask);
    let statement = removal(&remover, &world.client.id);
    let mut log = RemovalLog::default();
    assert_eq!(
        log.take(&account(), &[world.ask.public()], &[statement])
            .added,
        1
    );

    // The server still lists the client.
    let list = listed(&[&world.host_machine, &world.client, &remover]);
    let out = world
        .host
        .set_peers(peers(&world.ask, &list, log), false, world.t0);
    assert!(out.is_empty());

    let (_, frame) = opening(&world.client, &world.host_machine, id(0x5e), world.t0);
    let topic = to_host(&world.client, &world.host_machine);
    let out = world.host.heard(&topic, &frame, world.t0, UNIX);
    assert_eq!(refusal(&out), Some(CloseReason::NotAllowed));
    assert!(!out.iter().any(|o| matches!(o, Out::Attach { .. })));
}

#[test]
fn a_removal_closes_the_removed_devices_sessions_at_once() {
    let mut world = world();
    let session_id = id(0x5e);
    let mut client = opened(&mut world, session_id);
    let remover = machine(0x02, &world.ask);
    let statement = removal(&remover, &world.client.id);
    let mut log = RemovalLog::default();
    log.take(&account(), &[world.ask.public()], &[statement]);
    let list = listed(&[&world.host_machine, &world.client, &remover]);

    let now = world.t0 + Duration::from_secs(1);
    let out = world
        .host
        .set_peers(peers(&world.ask, &list, log), false, now);
    assert!(out.contains(&Out::Detach {
        session: session_id,
        end: Recorded::AuthorizationChanged
    }));
    let (to, header, body) = &published(&out)[0];
    assert_eq!(*to, Some(world.client.id));
    assert_eq!(
        client.receive(header, body, now).end,
        Some(crate::relay::session::End::Closed(CloseReason::Removed))
    );
}

#[test]
fn a_device_not_listed_or_certified_under_another_key_is_refused() {
    let mut world = world();
    let stranger = machine(0xc2, &ask(2));
    let unlisted = machine(0xc3, &world.ask);
    for device in [&stranger, &unlisted] {
        let (_, frame) = opening(device, &world.host_machine, id(0x5e), world.t0);
        let out = world.host.heard(
            &to_host(device, &world.host_machine),
            &frame,
            world.t0,
            UNIX,
        );
        assert_eq!(refusal(&out), Some(CloseReason::NotAllowed));
    }
    // Listed, a device certified under another key is still refused.
    let list = listed(&[&world.host_machine, &world.client, &stranger]);
    world.host.set_peers(
        peers(&world.ask, &list, RemovalLog::default()),
        false,
        world.t0,
    );
    let (_, frame) = opening(&stranger, &world.host_machine, id(0x5f), world.t0);
    let out = world.host.heard(
        &to_host(&stranger, &world.host_machine),
        &frame,
        world.t0,
        UNIX,
    );
    assert_eq!(refusal(&out), Some(CloseReason::NotAllowed));
}

#[test]
fn an_open_sent_again_is_refused_and_a_forged_one_fails_the_handshake() {
    let mut world = world();
    let session_id = id(0x5e);
    opened(&mut world, session_id);
    let topic = to_host(&world.client, &world.host_machine);
    // The same session delivered twice is ignored; closed and sent again,
    // its id has been seen.
    let (_, again) = opening(&world.client, &world.host_machine, session_id, world.t0);
    assert!(published(&world.host.heard(&topic, &again, world.t0, UNIX)).is_empty());
    world.host.client_gone(session_id, world.t0);
    let out = world.host.heard(&topic, &again, world.t0, UNIX);
    assert_eq!(refusal(&out), Some(CloseReason::HandshakeFailed));

    // An open signed by another device's key, from the client's topic.
    let impostor = machine(0xc1, &world.ask);
    let (_, forged) = opening(&impostor, &world.host_machine, id(0x60), world.t0);
    let out = world.host.heard(&topic, &forged, world.t0, UNIX);
    assert_eq!(refusal(&out), Some(CloseReason::HandshakeFailed));
}

#[test]
fn a_here_that_asks_is_answered_and_a_head_beyond_the_hosts_reads_the_log() {
    let mut world = world();
    let out = world
        .host
        .connected(1_800_000_000_000, UNIX, false, world.t0);
    let (to, header, body) = &published(&out)[0];
    assert_eq!(*to, None);
    assert_eq!(header.kind, FrameKind::Here);
    let here = crate::account_crypto::relay::verify_here(
        &world.host_machine.keys.dsk_public(),
        &account(),
        &world.host_machine.id,
        header.counter,
        body,
        UNIX,
    )
    .unwrap();
    assert_eq!(
        here.flags,
        here_flags::OPENABLE | here_flags::ANSWER | chord_link::protocol::WATCH_HERE
    );

    let ahead = RemovalHead {
        seq: 3,
        hash: chord_account_wire::Fixed::from([0u8; 32]),
    };
    let theirs = Here {
        flags: here_flags::ANSWER,
        frames_oldest: 1,
        frames_newest: 1,
        protocol: RANGE,
        chord_version: "1.0.0".into(),
        time: UNIX,
        removals: ahead,
    };
    let body = sign_here(&world.client.keys, &account(), &world.client.id, 9, &theirs);
    let frame = FrameHeader {
        kind: FrameKind::Here,
        session: NO_SESSION,
        counter: 9,
    }
    .frame(&body)
    .unwrap();
    let topic = Topic::All {
        account: account(),
        from: world.client.id,
    };
    let out = world.host.heard(&topic, &frame, world.t0, UNIX);
    assert!(out.contains(&Out::ReadRemovals {
        from: world.client.id,
        head: ahead
    }));
    assert!(published(&out).is_empty());
    let sent = published(&world.host.poll(world.t0));
    assert_eq!(sent[0].0, Some(world.client.id));
    assert_eq!(sent[0].1.kind, FrameKind::Here);

    // Withheld, the host accepts nothing.
    let list = listed(&[&world.host_machine, &world.client]);
    world.host.set_peers(
        peers(&world.ask, &list, RemovalLog::default()),
        true,
        world.t0,
    );
    let (_, open) = opening(&world.client, &world.host_machine, id(0x5e), world.t0);
    let out = world.host.heard(
        &to_host(&world.client, &world.host_machine),
        &open,
        world.t0,
        UNIX,
    );
    assert_eq!(refusal(&out), Some(CloseReason::NotAllowed));
}

#[test]
fn a_nudge_from_the_api_reads_the_devices_again() {
    let mut world = world();
    let frame = FrameHeader {
        kind: FrameKind::Feed,
        session: NO_SESSION,
        counter: 41,
    }
    .frame(&[])
    .unwrap();
    let out = world.host.heard(
        &Topic::Server { account: account() },
        &frame,
        world.t0,
        UNIX,
    );
    assert_eq!(out, vec![Out::ReadDevices]);
}

#[test]
fn only_plain_terminal_output_goes_as_bytes() {
    let truncated =
        r#"{"event":"pty_output","payload":{"data":"aGk=","id":"t1","offset":7,"truncated":true}}"#;
    assert!(matches!(outgoing(truncated), Outgoing::Event(_)));
    assert!(matches!(
        outgoing(r#"{"event":"clients","payload":[]}"#),
        Outgoing::Event(_)
    ));
    assert!(matches!(
        outgoing(r#"{"id":3,"ok":null}"#),
        Outgoing::Message(_)
    ));
}

#[test]
fn the_hosts_own_here_delivered_back_is_dropped() {
    let mut world = world();
    let out = world
        .host
        .connected(1_800_000_000_000, UNIX, false, world.t0);
    let (_, _, body) = &published(&out)[0];
    let frame = FrameHeader {
        kind: FrameKind::Here,
        session: NO_SESSION,
        counter: 1_800_000_000_000,
    }
    .frame(body)
    .unwrap();
    let topic = Topic::All {
        account: account(),
        from: world.host_machine.id,
    };
    assert!(world.host.heard(&topic, &frame, world.t0, UNIX).is_empty());
}

#[test]
fn a_check_of_record_versions_is_answered_with_no_version_and_closed() {
    let mut world = world();
    let session_id = id(0x5c);
    let (opening, frame) = super::test_support::opening_for(
        &world.client,
        &world.host_machine,
        session_id,
        world.t0,
        UNIX,
        RANGE,
        crate::account_crypto::wire::Purpose::Check,
    );
    let topic = to_host(&world.client, &world.host_machine);
    let out = world.host.heard(&topic, &frame, world.t0, UNIX);
    // A check is answered by the host itself: no client of the hub joins.
    assert!(!out.iter().any(|o| matches!(o, Out::Attach { .. })));
    let sent = published(&out);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.kind, FrameKind::Accept);
    let (mut client, _) = opening
        .finish(&world.host_machine.keys.dsk_public(), &sent[0].2, world.t0)
        .unwrap();
    assert!(world.host.attached().is_empty());

    let now = world.t0 + Duration::from_millis(10);
    let question =
        r#"{"check":1,"records":[{"kind":"agent","id":"4f2c"},{"kind":"theme","id":"9a"}]}"#;
    let frames = client
        .send(&Outgoing::Message(question.to_string()), now)
        .unwrap();
    let out = world.host.heard(&topic, &frames[0], now, UNIX);
    assert!(!out
        .iter()
        .any(|o| matches!(o, Out::Lines { .. } | Out::Detach { .. })));

    let mut answers = Vec::new();
    let mut end = None;
    for (_, header, body) in published(&out) {
        let received = client.receive(&header, &body, now);
        answers.extend(received.incoming);
        end = end.or(received.end);
    }
    let [Incoming::Line(answer)] = answers.as_slice() else {
        panic!("one answer: {answers:?}");
    };
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(answer).unwrap(),
        serde_json::json!({"check": 1, "records": [
            {"kind": "agent", "id": "4f2c"},
            {"kind": "theme", "id": "9a"},
        ]})
    );
    assert_eq!(
        end,
        Some(crate::relay::session::End::Closed(CloseReason::Done))
    );
}

/// Opens a check from the world's client, with no question asked yet, and
/// hands back the client's side of it.
fn checking(world: &mut World, session: Id) -> Session {
    let (opening, frame) = super::test_support::opening_for(
        &world.client,
        &world.host_machine,
        session,
        world.t0,
        UNIX,
        RANGE,
        crate::account_crypto::wire::Purpose::Check,
    );
    let topic = to_host(&world.client, &world.host_machine);
    let out = world.host.heard(&topic, &frame, world.t0, UNIX);
    let sent = published(&out);
    assert_eq!(sent[0].1.kind, FrameKind::Accept);
    let (client, _) = opening
        .finish(&world.host_machine.keys.dsk_public(), &sent[0].2, world.t0)
        .unwrap();
    client
}

/// How the host ended the check the client holds, from what it sent.
fn check_ended(client: &mut Session, out: &[Out], now: Instant) -> crate::relay::session::End {
    let sent = published(out);
    let [(_, header, body)] = sent.as_slice() else {
        panic!("one close: {} frames", sent.len());
    };
    assert_eq!(header.kind, FrameKind::Close);
    client
        .receive(header, body, now)
        .end
        .expect("the check ends")
}

#[test]
fn a_held_check_is_closed_with_the_sessions_of_its_device() {
    use crate::relay::session::End;
    let now = Instant::now() + Duration::from_secs(1);

    // The asking device leaves the list.
    let mut held = world();
    let mut client = checking(&mut held, id(0x61));
    let list = listed(&[&held.host_machine]);
    let left = peers(&held.ask, &list, RemovalLog::default());
    let out = held.host.set_peers(left, false, now);
    assert_eq!(
        check_ended(&mut client, &out, now),
        End::Closed(CloseReason::NotAllowed)
    );

    // The server withholds a removal another device holds.
    let mut held = world();
    let mut client = checking(&mut held, id(0x62));
    let out = held.host.withhold(now);
    assert_eq!(
        check_ended(&mut client, &out, now),
        End::Closed(CloseReason::NotAllowed)
    );

    // The person at the machine disconnects the device.
    let mut held = world();
    let mut client = checking(&mut held, id(0x63));
    let out = held
        .host
        .close_device(&held.client.id, CloseReason::Done, now);
    assert_eq!(
        check_ended(&mut client, &out, now),
        End::Closed(CloseReason::Done)
    );

    // The machine signs out.
    let mut held = world();
    let mut client = checking(&mut held, id(0x64));
    let out = held.host.close_all(CloseReason::Removed, now);
    assert_eq!(
        check_ended(&mut client, &out, now),
        End::Closed(CloseReason::Removed)
    );
}

#[test]
fn disconnecting_a_device_closes_its_sessions_and_it_may_open_again() {
    let mut world = world();
    let first = id(0x5e);
    let mut client = opened(&mut world, first);
    let now = world.t0 + Duration::from_secs(1);
    let out = world
        .host
        .close_device(&world.client.id, CloseReason::Done, now);
    assert!(out.contains(&Out::Detach {
        session: first,
        end: Recorded::SessionEnded
    }));
    let (to, header, body) = &published(&out)[0];
    assert_eq!(*to, Some(world.client.id));
    assert_eq!(
        client.receive(header, body, now).end,
        Some(crate::relay::session::End::Closed(CloseReason::Done))
    );
    assert!(world.host.attached().is_empty());
    opened(&mut world, id(0x5f));
    assert_eq!(world.host.session_count(), 1);
    assert!(world.host.attached().is_empty());
}

#[test]
fn news_of_the_machine_goes_to_every_session_at_once() {
    let mut world = world();
    let session_id = id(0x5e);
    let mut client = opened(&mut world, session_id);
    let now = world.t0 + Duration::from_millis(10);
    // A host sends nothing before it hears from the client.
    let hello = r#"{"id":1,"method":"hello","params":{}}"#;
    let frames = client.send(&outgoing(hello), now).unwrap();
    let topic = to_host(&world.client, &world.host_machine);
    world.host.heard(&topic, &frames[0], now, UNIX);
    let line = r#"{"event":"host_sleeping","payload":{}}"#;
    let out = world.host.announce(line, now);
    assert_eq!(
        deliver(&mut client, &out, now),
        vec![Incoming::Line(line.to_string())]
    );
}

#[test]
fn the_head_of_a_device_only_an_unverified_removal_names_is_read_and_no_more() {
    let mut world = world();
    let list = listed(&[&world.host_machine, &world.client]);
    let here = Here {
        flags: here_flags::ANSWER,
        frames_oldest: 1,
        frames_newest: 1,
        protocol: RANGE,
        chord_version: "1.0.0".into(),
        time: UNIX,
        removals: RemovalHead {
            seq: 3,
            hash: chord_account_wire::Fixed::from([0u8; 32]),
        },
    };
    let body = sign_here(&world.client.keys, &account(), &world.client.id, 9, &here);
    let frame = FrameHeader {
        kind: FrameKind::Here,
        session: NO_SESSION,
        counter: 9,
    }
    .frame(&body)
    .unwrap();
    let topic = Topic::All {
        account: account(),
        from: world.client.id,
    };
    // One forged under a key the host does not know, then one that verifies.
    for (key, read) in [(ask(9), true), (ask(1), false)] {
        let mut log = RemovalLog::default();
        let statement = removal(&machine(0x02, &key), &world.client.id);
        let taken = log.take(&account(), &[world.ask.public()], &[statement]);
        assert_eq!(taken.added, 1);
        let peers = peers(&world.ask, &list, log);
        world.host.set_peers(peers, false, world.t0);
        let out = world.host.heard(&topic, &frame, world.t0, UNIX);
        let expected = Out::ReadRemovals {
            from: world.client.id,
            head: here.removals,
        };
        assert_eq!(out.contains(&expected), read);
        assert!(published(&out).is_empty(), "it is not answered");
    }
}

/// A `here` from the world's client on `connection`, asking nothing.
fn client_here(world: &World, connection: u64) -> Vec<u8> {
    let here = Here {
        flags: 0,
        frames_oldest: 1,
        frames_newest: 1,
        protocol: RANGE,
        chord_version: "1.0.0".into(),
        time: UNIX,
        removals: RemovalHead::default(),
    };
    let body = sign_here(
        &world.client.keys,
        &account(),
        &world.client.id,
        connection,
        &here,
    );
    FrameHeader {
        kind: FrameKind::Here,
        session: NO_SESSION,
        counter: connection,
    }
    .frame(&body)
    .unwrap()
}

fn frames(out: &[Out]) -> Vec<(Option<Id>, Vec<u8>)> {
    out.iter()
        .filter_map(|o| match o {
            Out::Publish { to, frame } => Some((*to, frame.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn what_went_to_a_device_lately_goes_again_when_either_side_is_on_a_new_connection() {
    let mut world = world();
    world.host.connected(1, UNIX, false, world.t0);
    let session_id = id(0x5e);
    let mut client = opened(&mut world, session_id);
    let now = world.t0 + Duration::from_millis(10);
    // The host sends once it heard from the client.
    let hello = client
        .send(&outgoing(r#"{"id":0,"method":"hello"}"#), now)
        .unwrap();
    let topic = to_host(&world.client, &world.host_machine);
    world.host.heard(&topic, &hello[0], now, UNIX);
    let mut lines = Vec::new();
    for n in 1..=2 {
        let out = world
            .host
            .send(session_id, &format!(r#"{{"id":{n},"ok":{{}}}}"#), now);
        let sent = frames(&out);
        assert_eq!(sent.len(), 1);
        lines.push(sent[0].clone());
        deliver(&mut client, &out, now);
    }
    let all = Topic::All {
        account: account(),
        from: world.client.id,
    };

    // The client's first `here`, and one again on the same connection,
    // send nothing again.
    let here = client_here(&world, 9);
    assert!(frames(&world.host.heard(&all, &here, now, UNIX)).is_empty());
    assert!(frames(&world.host.heard(&all, &here, now, UNIX)).is_empty());

    // The accept precedes the data on replay. The client reads each line once.
    let out = world.host.heard(&all, &client_here(&world, 10), now, UNIX);
    let again = frames(&out);
    assert_eq!(again[1..], lines);
    assert_eq!(
        FrameHeader::parse(&again[0].1).unwrap().0.kind,
        FrameKind::Accept
    );
    assert!(deliver(&mut client, &out, now).is_empty());

    // The host on a new connection of its own says it is here first, and
    // then sends them again as well.
    let out = world.host.connected(2, UNIX, true, now);
    let again = frames(&out);
    assert_eq!(again[0].0, None, "its here");
    assert_eq!(
        FrameHeader::parse(&again[0].1).unwrap().0.kind,
        FrameKind::Here
    );
    assert_eq!(again[2..], lines);
}

#[test]
fn a_host_on_a_new_connection_says_it_is_here_before_what_waits_for_the_pace() {
    let mut world = world();
    world.host.connected(1, UNIX, false, world.t0);
    let session_id = id(0x5e);
    let mut client = opened(&mut world, session_id);
    let now = world.t0 + Duration::from_millis(10);
    let hello = client
        .send(&outgoing(r#"{"id":0,"method":"hello"}"#), now)
        .unwrap();
    let topic = to_host(&world.client, &world.host_machine);
    world.host.heard(&topic, &hello[0], now, UNIX);
    // More than the pace lets go in a second waits to go.
    let line = format!(r#"{{"id":1,"ok":"{}"}}"#, "x".repeat(2_000_000));
    world.host.send(session_id, &line, now);

    let out = world.host.connected(2, UNIX, true, now);
    let sent = frames(&out);
    assert_eq!(sent[0].0, None);
    assert_eq!(
        FrameHeader::parse(&sent[0].1).unwrap().0.kind,
        FrameKind::Here
    );
}

#[test]
fn what_went_on_a_session_that_ended_does_not_go_again() {
    let mut world = world();
    world.host.connected(1, UNIX, false, world.t0);
    let session_id = id(0x5e);
    let mut client = opened(&mut world, session_id);
    let now = world.t0 + Duration::from_millis(10);
    let hello = client
        .send(&outgoing(r#"{"id":0,"method":"hello"}"#), now)
        .unwrap();
    let topic = to_host(&world.client, &world.host_machine);
    world.host.heard(&topic, &hello[0], now, UNIX);
    world.host.send(session_id, r#"{"id":1,"ok":{}}"#, now);
    world.host.client_gone(session_id, now);

    // Only the close, sent once the session ended, goes again.
    let out = world.host.connected(2, UNIX, true, now);
    let again: Vec<FrameKind> = frames(&out)[1..]
        .iter()
        .map(|(_, frame)| FrameHeader::parse(frame).unwrap().0.kind)
        .collect();
    assert_eq!(again, [FrameKind::Close]);
}

#[test]
fn disabling_hosting_on_a_shared_connection_sends_only_the_closes() {
    let world = world();
    let mut world = World {
        host: world.host.on_shared_connection(),
        ..world
    };
    world.host.connected(1, UNIX, false, world.t0);
    let session_id = id(0x5e);
    let (opening, frame) = opening(&world.client, &world.host_machine, session_id, world.t0);
    let topic = to_host(&world.client, &world.host_machine);
    world.host.heard(&topic, &frame, world.t0, UNIX);
    let (_, accept) = world.host.take_waiting(world.t0).unwrap();
    let (header, body) = FrameHeader::parse(&accept).unwrap();
    assert_eq!(header.kind, FrameKind::Accept);
    let (mut client, _) = opening
        .finish(&world.host_machine.keys.dsk_public(), body, world.t0)
        .unwrap();
    let now = world.t0 + Duration::from_millis(10);
    let hello = client
        .send(&outgoing(r#"{"id":0,"method":"hello"}"#), now)
        .unwrap();
    world.host.heard(&topic, &hello[0], now, UNIX);
    while world.host.take_waiting(now).is_some() {}
    let line = format!(r#"{{"id":1,"ok":"{}"}}"#, "x".repeat(200_000));
    world.host.send(session_id, &line, now);
    let waited = world.host.waiting(now);
    assert!(waited.is_some());

    let out = world.host.close_all(CloseReason::NotAllowed, now);
    let sent: Vec<(Option<Id>, FrameKind)> = published(&out)
        .into_iter()
        .map(|(to, header, _)| (to, header.kind))
        .collect();
    assert_eq!(sent, [(Some(world.client.id), FrameKind::Close)]);
    assert!(world.host.waiting(now).is_none());
}

#[test]
fn reading_a_new_phones_certificate_announces_the_host_to_it() {
    let mut world = world();
    let old = peers(
        &world.ask,
        &listed(&[&world.host_machine]),
        RemovalLog::default(),
    );
    world.host.set_peers(old, false, world.t0);
    world.host.connected(1, UNIX, false, world.t0);
    let frame = client_here(&world, 2);
    let topic = to_host(&world.client, &world.host_machine);
    assert!(published(&world.host.heard(&topic, &frame, world.t0, UNIX)).is_empty());
    let new = peers(
        &world.ask,
        &listed(&[&world.host_machine, &world.client]),
        RemovalLog::default(),
    );
    let out = world.host.set_peers(new.clone(), false, world.t0);
    assert!(published(&out)
        .iter()
        .any(|(to, header, _)| *to == Some(world.client.id) && header.kind == FrameKind::Here));
    assert!(published(
        &world
            .host
            .set_peers(new, false, world.t0 + Duration::from_secs(60))
    )
    .is_empty());
}

#[test]
fn new_unverified_or_removed_certificates_receive_no_announcement() {
    let mut world = world();
    let old = peers(
        &world.ask,
        &listed(&[&world.host_machine]),
        RemovalLog::default(),
    );
    world.host.set_peers(old, false, world.t0);
    world.host.connected(1, UNIX, false, world.t0);
    let stranger = machine(0xc1, &ask(2));
    let invalid = peers(
        &world.ask,
        &listed(&[&world.host_machine, &stranger]),
        RemovalLog::default(),
    );
    assert!(published(&world.host.set_peers(invalid, false, world.t0)).is_empty());
    let removed = Peers::new(
        &account(),
        &world.ask.public(),
        &listed(&[&world.host_machine, &world.client]),
        RemovalLog::default(),
        [world.client.id],
    );
    assert!(published(&world.host.set_peers(removed.clone(), false, world.t0)).is_empty());
    assert!(published(&world.host.set_peers(removed, false, world.t0)).is_empty());
}

#[test]
fn only_a_verified_normal_hello_replaces_its_devices_previous_client() {
    let mut world = world();
    let now = world.t0;
    let other = machine(0xc2, &world.ask);
    let list = listed(&[&world.host_machine, &world.client, &other]);
    world
        .host
        .set_peers(peers(&world.ask, &list, RemovalLog::default()), false, now);
    let (_, frame) = opening(&other, &world.host_machine, id(10), now);
    world
        .host
        .heard(&to_host(&other, &world.host_machine), &frame, now, UNIX);
    let old = id(11);
    let mut client = opened(&mut world, old);
    let mut check = checking(&mut world, id(12));
    let topic = to_host(&world.client, &world.host_machine);
    let greeting = outgoing(r#"{"id":1,"method":"hello","params":{"label":"phone"}}"#);
    let first = client.send(&greeting, now).unwrap();
    world.host.heard(&topic, &first[0], now, UNIX);
    let impostor = machine(0xc1, &world.ask);
    let (_, forged) = opening(&impostor, &world.host_machine, id(13), now);
    assert_eq!(
        refusal(&world.host.heard(&topic, &forged, now, UNIX)),
        Some(CloseReason::HandshakeFailed)
    );
    let attached = vec![(world.client.id, 1)];
    assert_eq!(world.host.session_count(), 2);
    assert_eq!(world.host.attached(), attached);

    let new = id(14);
    let mut next = opened(&mut world, new);
    assert_eq!(world.host.session_count(), 3);
    assert_eq!(world.host.attached(), attached);
    let hello = next.send(&greeting, now).unwrap();
    let out = world.host.heard(&topic, &hello[0], now, UNIX);
    assert!(out.starts_with(&[Out::Detach {
        session: old,
        end: Recorded::SessionEnded
    }]));
    assert_eq!(world.host.attached(), attached);
    let (_, header, body) = published(&out)
        .into_iter()
        .find(|(_, h, _)| h.session == old)
        .unwrap();
    assert_eq!(
        client.receive(&header, &body, now).end,
        Some(End::Closed(CloseReason::Done))
    );
    assert!(world.host.heard(&topic, &hello[0], now, UNIX).is_empty());
    assert!(world.host.client_gone(old, now).is_empty());
    assert_eq!(world.host.attached(), attached);
    world.host.client_gone(new, now);
    let out = world
        .host
        .close_device(&world.client.id, CloseReason::Done, now);
    assert_eq!(
        check_ended(&mut check, &out, now),
        End::Closed(CloseReason::Done)
    );
}

#[test]
fn forced_ends_discard_waiting_output_and_reserved_replays_before_the_close() {
    for case in ["removed", "signed out", "disabled"] {
        assert_waiting_frames(case);
    }
}

#[test]
fn disconnect_keeps_waiting_closes_and_refusals() {
    assert_waiting_frames("disconnect");
}

#[test]
fn withholding_keeps_waiting_closes_and_refusals() {
    assert_waiting_frames("withheld");
}

fn assert_waiting_frames(case: &str) {
    let mut w = world();
    let now = w.t0;
    w.host.connected(1, UNIX, false, now);
    let session = id(7);
    let _phone = repairing(&mut w, session, false, true);
    let _other = opened(&mut w, id(8));
    w.host = w.host.on_shared_connection();
    w.host.client_gone(id(8), now);
    let topic = to_host(&w.client, &w.host_machine);
    let invalid = crate::relay::session::handshake_frame(FrameKind::Open, id(9), b"bad");
    w.host.heard(&topic, &invalid, now, UNIX);
    w.host.send(session, r#"{"result":1}"#, now);
    w.host.connected(2, UNIX, true, now);
    assert!(w.host.waiting(now).is_some());
    let out = match case {
        "removed" => {
            let list = listed(&[&w.host_machine]);
            w.host
                .set_peers(peers(&w.ask, &list, RemovalLog::default()), false, now)
        }
        "withheld" => w.host.withhold(now),
        "disconnect" => w.host.close_device(&w.client.id, CloseReason::Done, now),
        "signed out" => w.host.close_all(CloseReason::Removed, now),
        _ => w.host.close_all(CloseReason::NotAllowed, now),
    };
    let mut frames = published(&out)
        .into_iter()
        .map(|(_, h, _)| h)
        .collect::<Vec<_>>();
    frames.extend(
        std::iter::from_fn(|| w.host.take_waiting(now))
            .map(|(_, f)| FrameHeader::parse(&f).unwrap().0),
    );
    let closes = frames
        .iter()
        .map(|h| {
            assert_eq!(h.kind, FrameKind::Close, "{case}");
            (h.session, h.counter != 0)
        })
        .collect::<Vec<_>>();
    if matches!(case, "disconnect" | "withheld") {
        assert_eq!(
            closes,
            [(id(8), true), (id(9), false), (session, true)],
            "{case}"
        );
    } else {
        assert_eq!(closes, [(session, true)], "{case}");
    }
    w.host.connected(3, UNIX, true, now);
    if case == "disconnect" {
        // Access remains open, so the ordinary close can be replayed.
        while let Some((_, frame)) = w.host.take_waiting(now) {
            assert_eq!(FrameHeader::parse(&frame).unwrap().0.kind, FrameKind::Close);
        }
    } else {
        assert!(w.host.take_waiting(now).is_none(), "{case}");
    }
}

#[test]
fn removal_between_submissions_keeps_the_other_devices_queue_and_replay() {
    let mut w = world();
    let now = w.t0;
    let other = machine(0xc2, &w.ask);
    let list = listed(&[&w.host_machine, &w.client, &other]);
    w.host
        .set_peers(peers(&w.ask, &list, RemovalLog::default()), false, now);
    w.host.connected(1, UNIX, false, now);
    let _first = repairing(&mut w, id(7), false, true);
    let removed = std::mem::replace(&mut w.client, other);
    let _second = repairing(&mut w, id(8), false, true);
    w.host = w.host.on_shared_connection();
    for session in [id(7), id(8), id(7)] {
        w.host.send(session, r#"{"id":2,"result":1}"#, now);
    }
    let (to, _) = w.host.take_waiting(now).unwrap();
    assert_eq!(to, Some(removed.id));
    w.host.connected(2, UNIX, true, now);
    let remaining = listed(&[&w.host_machine, &w.client]);
    w.host
        .set_peers(peers(&w.ask, &remaining, RemovalLog::default()), false, now);
    let mut sent = Vec::new();
    while let Some((to, frame)) = w.host.take_waiting(now) {
        let header = FrameHeader::parse(&frame).unwrap().0;
        sent.push((to.unwrap(), header.kind));
    }
    assert_eq!(
        sent,
        [
            (w.client.id, FrameKind::Accept),
            (w.client.id, FrameKind::Data),
            (w.client.id, FrameKind::Data),
            (removed.id, FrameKind::Close)
        ]
    );
}

#[test]
fn replacing_a_client_discards_its_backlog_and_queued_replay() {
    let mut world = world();
    let now = world.t0;
    world.host.connected(1, UNIX, false, now);
    let old = id(11);
    let mut client = opened(&mut world, old);
    let topic = to_host(&world.client, &world.host_machine);
    let hello = client
        .send(&outgoing(r#"{"id":1,"method":"hello"}"#), now)
        .unwrap();
    world.host.heard(&topic, &hello[0], now, UNIX);
    let new = id(12);
    let mut next = opened(&mut world, new);
    world.host = world.host.on_shared_connection();
    world.host.send(old, r#"{"id":1,"result":{}}"#, now);
    world.host.connected(2, UNIX, true, now);

    let hello = next
        .send(&outgoing(r#"{"id":1,"method":"hello"}"#), now)
        .unwrap();
    world.host.heard(&topic, &hello[0], now, UNIX);
    let drain = |host: &mut Host| {
        std::iter::from_fn(|| host.take_waiting(now))
            .map(|(_, frame)| {
                let (header, _) = FrameHeader::parse(&frame).unwrap();
                (header.session, header.kind)
            })
            .collect::<Vec<_>>()
    };
    let expected = [(new, FrameKind::Accept), (old, FrameKind::Close)];
    assert_eq!(drain(&mut world.host), expected);
    world.host.connected(3, UNIX, true, now);
    assert_eq!(drain(&mut world.host), expected);
}

#[test]
fn thirty_phone_reconnects_leave_one_client_and_one_copy_of_each_event() {
    let mut world = world();
    let now = world.t0;
    let topic = to_host(&world.client, &world.host_machine);
    let mut attached = 0;
    let mut last = None;
    for n in 1..=30 {
        let mut phone = opened(&mut world, id(n));
        attached += 1;
        if n % 3 == 1 {
            continue;
        }
        let hello = phone
            .send(
                &outgoing(r#"{"method":"hello","params":{"label":"phone"}}"#),
                now,
            )
            .unwrap();
        let out = world.host.heard(&topic, &hello[0], now, UNIX);
        attached -= out
            .iter()
            .filter(|o| matches!(o, Out::Detach { .. }))
            .count();
        last = Some(phone);
    }
    assert_eq!(attached, 11);
    world.host = world.host.on_shared_connection();
    let due = now + Duration::from_secs(30);
    assert_eq!(world.host.deadline(now), Some(due));
    let out = world.host.poll(due);
    assert_eq!(
        out.iter()
            .filter(|o| matches!(
                o,
                Out::Detach {
                    end: Recorded::SessionExpired,
                    ..
                }
            ))
            .count(),
        10
    );
    assert_eq!(world.host.attached(), [(world.client.id, 1)]);
    let mut phone = last.unwrap();
    let mut expected = Vec::new();
    for n in 0..5 {
        let event = format!(r#"{{"event":"test","payload":{n}}}"#);
        world.host.announce(&event, due);
        expected.push(Incoming::Line(event));
    }
    let mut got = Vec::new();
    let mut copies = 0;
    while let Some((_, frame)) = world.host.take_waiting(due) {
        let (header, body) = FrameHeader::parse(&frame).unwrap();
        if header.kind == FrameKind::Data {
            assert_eq!(header.session, id(30));
            copies += 1;
            got.extend(phone.receive(&header, body, due).incoming);
        }
    }
    assert_eq!(copies, 5);
    assert_eq!(got, expected);
}

#[test]
fn host_traffic_cannot_keep_an_abandoned_probe_or_update_alive() {
    let mut world = world();
    let now = world.t0;
    let topic = to_host(&world.client, &world.host_machine);
    for (n, line) in [
        (1, r#"{"method":"hello","params":{"protocol":[1,1]}}"#),
        (2, r#"{"method":"hello","params":{"update":true}}"#),
    ] {
        let mut client = opened(&mut world, id(n));
        let hello = client.send(&outgoing(line), now).unwrap();
        world.host.heard(&topic, &hello[0], now, UNIX);
    }
    world.host = world.host.on_shared_connection();
    for (n, seconds) in [(1, 30), (2, 330)] {
        let due = now + Duration::from_secs(seconds);
        assert_eq!(world.host.deadline(now), Some(due));
        world.host.send(
            id(n),
            r#"{"id":1,"result":{}}"#,
            due - Duration::from_millis(1),
        );
        assert_eq!(
            world.host.poll(due),
            [Out::Detach {
                session: id(n),
                end: Recorded::SessionExpired
            }]
        );
        let (_, frame) = world.host.take_waiting(due).unwrap();
        let (header, _) = FrameHeader::parse(&frame).unwrap();
        assert_eq!((header.kind, header.session), (FrameKind::Close, id(n)));
        assert!(world.host.waiting(due).is_none());
    }
    assert!(world.host.attached().is_empty());
}

fn repairing(world: &mut World, session: Id, watch: bool, phone: bool) -> Session {
    let mut client = opened(world, session);
    let topic = to_host(&world.client, &world.host_machine);
    let hello = serde_json::json!({"method":"hello","params":{
        "can":["frameRepair"],"watchHeld":watch,"phoneList":phone
    }});
    let now = world.t0;
    let frame = client.send(&outgoing(&hello.to_string()), now).unwrap();
    world.host.heard(&topic, &frame[0], now, UNIX);
    let answer = r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#;
    let out = world.host.send(session, answer, now);
    assert_eq!(deliver(&mut client, &out, now).len(), 1);
    client
}

#[test]
fn silent_peers_lose_output_checks_and_replays_on_both_host_paths() {
    for case in ["killed", "sleep", "phone", "watch", "sparse", "burst"] {
        for shared in [true, false] {
            let mut w = world();
            let start = w.t0;
            w.host.connected(1, UNIX, false, start);
            let session = id(7);
            let mut client = repairing(&mut w, session, case == "watch", case == "phone");
            let topic = to_host(&w.client, &w.host_machine);
            let now = start + Duration::from_secs(1);
            let ack = client.poll(now).unwrap().pop().unwrap();
            w.host.heard(&topic, &ack, now, UNIX);
            w.host.heard(&topic, &client_here(&w, 1), now, UNIX);
            if shared {
                w.host = w.host.on_shared_connection();
            }
            if case == "killed" || case == "phone" {
                let gone = FrameHeader {
                    kind: FrameKind::Gone,
                    session: NO_SESSION,
                    counter: 1,
                }
                .frame(&[])
                .unwrap();
                w.host.heard(&topic, &gone, now, UNIX);
            }
            let mut detached = false;
            let mut published_before = 0;
            for tick in 0..=225 {
                let at = now + Duration::from_millis(tick * 100);
                let mut out = w.host.poll(at);
                let send = match case {
                    "watch" => tick % 10 == 0,
                    "sparse" => tick % 20 == 0,
                    "burst" => !(20..=210).contains(&tick),
                    _ => true,
                };
                if send {
                    out.extend(w.host.send(session, r#"{"event":"row","payload":1}"#, at));
                }
                if tick == 199 {
                    out.extend(w.host.heard(&topic, &client_here(&w, 2), at, UNIX));
                }
                if shared && tick != 199 {
                    while let Some((to, frame)) = w.host.take_waiting(at) {
                        out.push(Out::Publish { to, frame });
                    }
                }
                for item in out {
                    match item {
                        Out::Silent(s) => {
                            assert_eq!((s, tick), (session, 200));
                            detached = true;
                        }
                        Out::Publish { frame, .. }
                            if FrameHeader::parse(&frame).unwrap().0.session == session =>
                        {
                            assert!(tick < 200, "{case} at {tick}");
                            published_before += 1;
                        }
                        _ => {}
                    }
                }
            }
            assert!(detached && published_before > 0, "{case}");
            assert_eq!(w.host.session_count(), 0);
        }
    }
}

#[test]
fn a_stalled_shared_queue_starts_the_clock_on_send_and_respects_the_budget_and_sibling() {
    let mut w = world();
    let mut regular = repairing(&mut w, id(7), false, false);
    let mut watch = repairing(&mut w, id(8), true, false);
    let topic = to_host(&w.client, &w.host_machine);
    for client in [&mut regular, &mut watch] {
        let at = w.t0 + Duration::from_secs(8);
        let ack = client.poll(at).unwrap().pop().unwrap();
        w.host.heard(&topic, &ack, at, UNIX);
    }
    w.host = w.host.on_shared_connection();
    let now = w.t0 + Duration::from_secs(100);
    for _ in 0..810 {
        w.host.send(id(7), r#"{"result":"reply"}"#, now);
    }
    let at = now + Duration::from_secs(30);
    let mut units = 0;
    while let Some((_, frame)) = w.host.take_waiting(at) {
        units += frame.len().div_ceil(5120);
    }
    assert!((750..=800).contains(&units));
    let later = at + Duration::from_secs(9);
    w.host.send(id(8), r#"{"result":"watch"}"#, later);
    let (_, frame) = w.host.take_waiting(later).unwrap();
    let (header, body) = FrameHeader::parse(&frame).unwrap();
    assert_eq!(watch.receive(&header, body, later).incoming.len(), 1);
    let due = at + Duration::from_secs(20);
    assert_eq!(w.host.poll(due), [Out::Silent(id(7))]);
    assert_eq!(w.host.session_count(), 1);
    while let Some((_, frame)) = w.host.take_waiting(due) {
        assert_eq!(FrameHeader::parse(&frame).unwrap().0.session, id(8));
    }
}

#[test]
fn released_phones_get_a_sealed_end_on_switch_foreground_or_input() {
    for signal in ["here", "ping", "pty_write"] {
        let mut w = world();
        let topic = to_host(&w.client, &w.host_machine);
        let mut phone = repairing(&mut w, id(7), false, true);
        let now = w.t0 + Duration::from_secs(21);
        assert_eq!(w.host.poll(now), [Out::Silent(id(7))]);
        let frame = if signal == "here" {
            client_here(&w, 2)
        } else {
            phone
                .send(
                    &outgoing(&format!(r#"{{"id":3,"method":"{signal}"}}"#)),
                    now,
                )
                .unwrap()
                .pop()
                .unwrap()
        };
        let out = w.host.heard(&topic, &frame, now, UNIX);
        assert_eq!(published(&out).len(), 1);
        assert_eq!(
            check_ended(&mut phone, &out, now),
            End::Closed(CloseReason::Expired)
        );
        assert!(w.host.heard(&topic, &frame, now, UNIX).is_empty());
        assert_eq!(published(&w.host.connected(3, UNIX, true, now)).len(), 1);
        assert!(w
            .host
            .heard(&topic, &frame, now + Duration::from_secs(86400), UNIX)
            .is_empty());
    }
}

#[test]
fn queued_receipts_and_an_offline_host_survive_a_stall() {
    for offline in [true, false] {
        let mut w = world();
        let topic = to_host(&w.client, &w.host_machine);
        w.host.connected(1, UNIX, false, w.t0);
        let mut phone = repairing(&mut w, id(7), false, true);
        let ack = phone
            .poll(w.t0 + Duration::from_secs(1))
            .unwrap()
            .pop()
            .unwrap();
        let now = w.t0 + Duration::from_secs(32);
        if offline {
            w.host.disconnected(now - Duration::from_secs(12));
            assert!(w.host.send(id(7), r#"{"result":1}"#, now).is_empty());
            assert!(w.host.waiting(now).is_none());
            let out = w.host.connected(2, UNIX, false, now);
            assert_eq!(deliver(&mut phone, &out, now).len(), 1);
        } else {
            w.host.send(id(7), r#"{"result":1}"#, now);
        }
        w.host.heard(&topic, &ack, now, UNIX);
        w.host.poll(now);
        assert_eq!(w.host.session_count(), 1);
    }
}

#[test]
fn phone_upload_keeps_output_and_a_sibling_watch_alive_with_bounded_grace() {
    for (bytes, rate) in [(300_000, 10240), (3_000_000, 100_000)] {
        let mut w = world();
        let topic = to_host(&w.client, &w.host_machine);
        let mut phone = repairing(&mut w, id(7), false, true);
        let mut watch = repairing(&mut w, id(8), true, false);
        let upload = outgoing(&format!(
            r#"{{"method":"ping","image":"{}"}}"#,
            "x".repeat(bytes)
        ));
        let frames = phone.send(&upload, w.t0).unwrap();
        let mut next = 0;
        for second in 1..=40 {
            let at = w.t0 + Duration::from_secs(second);
            if next < frames.len() && ((next + 1) * 122880).min(bytes) <= second as usize * rate {
                w.host.heard(&topic, &frames[next], at, UNIX);
                next += 1;
            }
            let out = w.host.poll(at);
            assert!(!out.iter().any(|o| matches!(o, Out::Silent(_))));
            for client in [&mut watch, &mut phone] {
                let out = w
                    .host
                    .send(client.id(), r#"{"event":"row","payload":1}"#, at);
                assert_eq!(deliver(client, &out, at).len(), 1);
            }
        }
        assert_eq!(next, frames.len());
        for second in [45, 55, 60] {
            let at = w.t0 + Duration::from_secs(second);
            let ping = phone.send(&outgoing(r#"{"method":"ping"}"#), at).unwrap();
            w.host.heard(&topic, &ping[0], at, UNIX);
            w.host.poll(at);
        }
        assert_eq!(w.host.session_count(), 1);
    }
}

#[test]
fn twelve_seconds_without_coverage_allows_switch_foreground_and_the_next_call() {
    for switch in [true, false] {
        let mut w = world();
        let mut client = repairing(&mut w, id(7), false, true);
        let topic = to_host(&w.client, &w.host_machine);
        let at = w.t0 + Duration::from_secs(12);
        for n in 1..12 {
            w.host.send(
                id(7),
                r#"{"event":"row","payload":1}"#,
                w.t0 + Duration::from_secs(n),
            );
        }
        assert!(!w.host.poll(at).contains(&Out::Silent(id(7))));
        if switch {
            w.host.heard(&topic, &client_here(&w, 2), at, UNIX);
        }
        for (i, method) in ["ping", "pty_write"].into_iter().enumerate() {
            let at = at + Duration::from_secs(i as u64);
            let request = format!(r#"{{"id":3,"method":"{method}"}}"#);
            let frame = client.send(&outgoing(&request), at).unwrap();
            assert!(w
                .host
                .heard(&topic, &frame[0], at, UNIX)
                .contains(&Out::Lines {
                    session: id(7),
                    lines: vec![request]
                }));
        }
    }
}

#[test]
fn a_live_sibling_does_not_repeat_a_close_and_a_new_greeting_retires_it() {
    let mut w = world();
    let topic = to_host(&w.client, &w.host_machine);
    let mut watch = repairing(&mut w, id(8), true, false);
    w.t0 += Duration::from_secs(1);
    let ack = watch.poll(w.t0).unwrap().pop().unwrap();
    w.host.heard(&topic, &ack, w.t0, UNIX);
    let _phone = repairing(&mut w, id(7), false, true);
    w.t0 += Duration::from_secs(21);
    assert_eq!(w.host.poll(w.t0), [Out::Silent(id(7))]);
    let ping = watch.send(&outgoing(r#"{"method":"ping"}"#), w.t0).unwrap();
    let out = w.host.heard(&topic, &ping[0], w.t0, UNIX);
    assert!(published(&out).is_empty());
    let here = client_here(&w, 2);
    assert_eq!(published(&w.host.heard(&topic, &here, w.t0, UNIX)).len(), 1);
    let _new = repairing(&mut w, id(9), false, true);
    w.t0 += Duration::from_secs(31);
    assert!(published(&w.host.heard(&topic, &here, w.t0, UNIX)).is_empty());
}

#[test]
fn unanswered_closes_are_bounded_in_number_and_attempts() {
    let mut w = world();
    let topic = to_host(&w.client, &w.host_machine);
    for n in 1..=65 {
        opened(&mut w, id(n));
        w.t0 += Duration::from_millis(100);
    }
    w.host.disconnected(w.t0);
    w.t0 += Duration::from_secs(20);
    assert_eq!(w.host.poll(w.t0).len(), 65);
    w.host.connected(1, UNIX, false, w.t0);
    let here = client_here(&w, 2);
    for count in [64, 64, 64, 0] {
        let sent = published(&w.host.heard(&topic, &here, w.t0, UNIX));
        assert_eq!(sent.len(), count);
        assert!(sent.iter().all(|(_, h, _)| h.kind == FrameKind::Close));
        w.t0 += Duration::from_secs(31);
    }
}

#[test]
fn forced_ends_forget_closes_even_for_authenticated_late_input() {
    for reason in ["disconnect", "removal", "sign out"] {
        let mut w = world();
        let topic = to_host(&w.client, &w.host_machine);
        let mut phone = repairing(&mut w, id(7), false, true);
        let now = w.t0 + Duration::from_secs(21);
        assert_eq!(w.host.poll(now), [Out::Silent(id(7))]);
        if reason == "disconnect" {
            w.host.close_device(&w.client.id, CloseReason::Done, now);
        } else if reason == "removal" {
            let list = listed(&[&w.host_machine]);
            w.host
                .set_peers(peers(&w.ask, &list, RemovalLog::default()), false, now);
        } else {
            w.host.close_all(CloseReason::Removed, now);
        }
        let ping = phone.send(&outgoing(r#"{"method":"ping"}"#), now).unwrap();
        assert!(published(&w.host.heard(&topic, &ping[0], now, UNIX)).is_empty());
    }
}

#[test]
fn offline_queue_ends_at_the_frame_byte_or_time_limit_and_only_the_close_returns() {
    for limit in ["frames", "bytes", "time", "reconnect"] {
        let mut w = world();
        let topic = to_host(&w.client, &w.host_machine);
        w.host.connected(1, UNIX, false, w.t0);
        let mut phone = repairing(&mut w, id(7), false, true);
        w.host.disconnected(w.t0);
        let mut now = w.t0;
        let mut out = Vec::new();
        if limit == "bytes" {
            use base64::Engine;
            let mut data = vec![0; 90_000];
            getrandom::fill(&mut data).unwrap();
            let text = base64::engine::general_purpose::STANDARD.encode(data);
            let line = format!(r#"{{"result":"{text}"}}"#);
            for _ in 0..50 {
                out.extend(w.host.send(id(7), &line, now));
            }
        } else {
            for _ in 0..256 {
                assert!(w.host.send(id(7), r#"{"result":1}"#, now).is_empty());
            }
            if limit == "frames" {
                out = w.host.send(id(7), r#"{"result":1}"#, now);
            } else {
                now += Duration::from_secs(19);
                w.host.disconnected(now);
                assert!(w.host.poll(now).is_empty());
                now += Duration::from_secs(1);
                if limit == "time" {
                    out = w.host.poll(now);
                }
            }
        }
        if limit != "reconnect" {
            assert_eq!(out, [Out::Silent(id(7))]);
        }
        out.extend(w.host.connected(2, UNIX, false, now));
        assert!(out.contains(&Out::Silent(id(7))));
        assert_eq!(published(&out).len(), 1);
        assert_eq!(published(&out)[0].1.kind, FrameKind::Here);
        let out = w.host.heard(&topic, &client_here(&w, 2), now, UNIX);
        let sent = published(&out);
        assert_eq!(sent.len(), 1);
        let (_, header, body) = &sent[0];
        assert_eq!(header.kind, FrameKind::Close);
        // The authenticated close follows the discarded counters. It exposes
        // the gap even to a client that never probes.
        let received = phone.receive(header, body, now);
        assert!(received.opened && received.incoming.is_empty());
        assert_eq!(
            phone.poll(now + crate::relay::order::HOLD_TIME),
            Err(End::Close(CloseReason::Gap))
        );
    }
}

#[test]
fn overdue_head_does_not_block_a_healthy_watch_before_poll() {
    let mut w = world();
    let topic = to_host(&w.client, &w.host_machine);
    let mut watch = repairing(&mut w, id(8), true, false);
    w.t0 += Duration::from_secs(1);
    let ack = watch.poll(w.t0).unwrap().pop().unwrap();
    w.host.heard(&topic, &ack, w.t0, UNIX);
    repairing(&mut w, id(7), false, true);
    w.host = w.host.on_shared_connection();
    for session in [id(7), id(8)] {
        w.host.send(session, r#"{"result":1}"#, w.t0);
    }
    let due = w.t0 + Duration::from_secs(20);
    let (_, frame) = w.host.take_waiting(due).unwrap();
    assert_eq!(FrameHeader::parse(&frame).unwrap().0.session, id(8));
    assert!(w.host.waiting(due).is_none());
    let marker = due - Duration::from_millis(1);
    assert!(w.host.poll_through(due, marker).is_empty());
    assert_eq!(w.host.poll(due), [Out::Silent(id(7))]);
}

#[test]
fn a_gap_request_passes_both_readers_backlogs_at_the_next_send_slot() {
    let mut w = world();
    let mut reader = repairing(&mut w, id(7), false, false);
    let _watch = repairing(&mut w, id(8), true, false);
    w.host = w.host.on_shared_connection();
    let at = w.t0 + Duration::from_secs(1);
    for n in 2..12 {
        w.host.send(id(7), &format!(r#"{{"result":{n}}}"#), at);
    }
    for n in 2..=5 {
        let (_, frame) = w.host.take_waiting(at).unwrap();
        let (header, body) = FrameHeader::parse(&frame).unwrap();
        assert_eq!(header.counter, n);
        if n != 4 {
            reader.receive(&header, body, at);
        }
    }
    let request = reader
        .poll(at + Duration::from_millis(50))
        .unwrap()
        .pop()
        .unwrap();
    let ready = at + Duration::from_millis(1100);
    for _ in 0..10 {
        w.host.send(id(8), r#"{"result":1}"#, ready);
    }
    let topic = to_host(&w.client, &w.host_machine);
    w.host.heard(&topic, &request, ready, UNIX);
    let (_, frame) = w.host.take_waiting(ready).unwrap();
    let (header, body) = FrameHeader::parse(&frame).unwrap();
    assert_eq!((header.session, header.counter), (id(7), 4));
    let received = reader.receive(&header, body, ready);
    assert_eq!(received.incoming.len(), 2);
    assert!(reader.poll(at + crate::relay::order::HOLD_TIME).is_ok());
}

#[test]
fn disconnect_forgets_the_checks_accept_on_reconnect() {
    let mut w = world();
    let now = w.t0;
    w.host.connected(1, UNIX, false, now);
    let _check = checking(&mut w, id(7));
    w.host.close_device(&w.client.id, CloseReason::Done, now);
    let out = w.host.connected(2, UNIX, true, now);
    assert!(!published(&out)
        .iter()
        .any(|(_, h, _)| h.kind == FrameKind::Accept));
}

#[test]
fn a_received_access_close_discards_host_output_for_the_session() {
    for reason in [CloseReason::Removed, CloseReason::NotAllowed] {
        let mut w = world();
        let now = w.t0;
        w.host.connected(1, UNIX, false, now);
        let mut client = repairing(&mut w, id(7), false, true);
        w.host = w.host.on_shared_connection();
        w.host.send(id(7), r#"{"result":1}"#, now);
        assert!(w.host.waiting(now).is_some());
        let topic = to_host(&w.client, &w.host_machine);
        let out = w.host.heard(&topic, &client.close(reason), now, UNIX);
        assert!(out.contains(&Out::Detach {
            session: id(7),
            end: Recorded::ended(End::Closed(reason))
        }));
        assert!(w.host.take_waiting(now).is_none());
    }
}
