// The relay's connection against a broker in the test's own process. The
// broker speaks MQTT 5 through the client crate's own codec, over TCP or
// over WebSockets, and holds devices to the relay's policy: a device
// subscribes only to its own frames and its account's, and publishes only
// as itself.

use rumqttc::QoS;

use crate::account_crypto::wire::{FrameHeader, FrameKind, Id, Topic, NO_SESSION, TOPIC_PREFIX};

use super::fake_broker::{id, Broker, Published, PATIENCE};
use super::mqtt::{
    gone_frame, Carrier, ConnectError, ConnectOptions, Connection, Ending, Heard as Got,
};

pub(super) fn options(
    broker: &Broker,
    carrier: Carrier,
    account: Id,
    device: Id,
    token: &str,
) -> ConnectOptions {
    ConnectOptions {
        host: "127.0.0.1".into(),
        port: broker.port,
        websocket_path: "/mqtt".into(),
        carrier,
        account,
        device,
        chord_version: "1.0.0-beta.22".into(),
        token: token.into(),
        connection: 1_800_000_000_000 + u64::from(device.as_bytes()[0]),
        timeout: PATIENCE,
    }
}

/// What a connection heard, with a frame's bytes copied out of it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Heard {
    Frame { topic: Topic, frame: Vec<u8> },
    Ended(Ending),
}

pub(super) fn heard(connection: &Connection) -> Heard {
    match connection
        .heard()
        .recv_timeout(PATIENCE)
        .expect("something heard")
    {
        Got::Frame { topic, frame } => Heard::Frame {
            topic,
            frame: frame.to_vec(),
        },
        Got::Ended(ending) => Heard::Ended(ending),
        Got::Checked | Got::CheckSent => heard(connection),
    }
}

fn frame(kind: FrameKind, counter: u64) -> Vec<u8> {
    FrameHeader {
        kind,
        session: if matches!(kind, FrameKind::Here) {
            NO_SESSION
        } else {
            id(0x5e)
        },
        counter,
    }
    .frame(b"body")
    .unwrap()
}

#[test]
fn outgoing_window_respects_both_limits() {
    let broker = Broker::start(false);
    let options = options(&broker, Carrier::PlainTcp, id(1), id(2), "token");
    let mqtt = super::mqtt::mqtt_options(&options).unwrap();
    let mut state = rumqttc::EventLoop::new(mqtt, 1).state;
    assert_eq!(state.outbound_diagnostics().max_inflight, 100);

    // Successful CONNACK with Receive Maximum (0x21) of three.
    let mut bytes = bytes::BytesMut::from(&[0x20, 6, 0, 0, 3, 0x21, 0, 3][..]);
    let packet = rumqttc::Packet::read(&mut bytes, None).unwrap();
    state.handle_incoming_packet(packet).unwrap();
    assert_eq!(state.outbound_diagnostics().max_inflight, 3);
}

#[test]
fn acknowledged_burst_crosses_the_window_in_order() {
    let broker = Broker::start(false);
    let (account, from, to) = (id(1), id(2), id(3));
    let connect = |device| {
        broker.allow(account, device, "token");
        Connection::connect(&options(
            &broker,
            Carrier::PlainTcp,
            account,
            device,
            "token",
        ))
        .unwrap()
    };
    let sender = connect(from);
    let receiver = connect(to);
    let pause = broker.pause_upload(from);
    pause.wait();
    let count = u64::from(super::mqtt::OUTGOING_INFLIGHT) * 2 + 1;
    for counter in 0..count {
        sender
            .publish(Some(to), frame(FrameKind::Here, counter))
            .unwrap();
    }
    drop(pause);
    for counter in 0..count {
        assert_eq!(broker.next_published().qos, QoS::AtLeastOnce);
        assert_eq!(
            heard(&receiver),
            Heard::Frame {
                topic: Topic::Device { account, from, to },
                frame: frame(FrameKind::Here, counter),
            }
        );
    }
}

/// Two devices of one account carry frames to each other, one to one and
/// to every device, and each frame goes at the QoS of its kind.
fn two_devices_carry_frames(carrier: Carrier) {
    let broker = Broker::start(carrier == Carrier::PlainWebSocket);
    let (account, one, two) = (id(0xa0), id(0x01), id(0x02));
    broker.allow(account, one, "token-1");
    broker.allow(account, two, "token-2");
    let first = Connection::connect(&options(&broker, carrier, account, one, "token-1")).unwrap();

    let seen = broker.next_connected();
    assert_eq!(seen.client_id, one.to_string());
    assert_eq!(seen.username, "?v=1.0.0-beta.22");
    assert_eq!(seen.password, b"token-1");
    assert!(seen.clean_start);
    assert_eq!(seen.session_expiry, Some(0));
    assert_eq!(seen.keep_alive, 60);
    let will = seen.will.expect("a will");
    assert_eq!(
        will.topic,
        Topic::All { account, from: one }.to_string().as_bytes()
    );
    assert_eq!(will.message, gone_frame(1_800_000_000_001));
    assert_eq!(will.qos, QoS::AtLeastOnce);
    assert!(!will.retain);

    let second = Connection::connect(&options(&broker, carrier, account, two, "token-2")).unwrap();
    broker.next_connected();

    let data = frame(FrameKind::Data, 1);
    first.publish(Some(two), data.clone()).unwrap();
    assert_eq!(
        broker.next_published(),
        Published {
            topic: format!("{TOPIC_PREFIX}/{account}/{two}/{one}"),
            qos: QoS::AtMostOnce,
        }
    );
    assert_eq!(
        heard(&second),
        Heard::Frame {
            topic: Topic::Device {
                account,
                to: two,
                from: one
            },
            frame: data,
        }
    );

    // A frame to every device reaches the other one; the sender drops its
    // own copy, so the next thing it hears is the other's answer.
    let here = frame(FrameKind::Here, 7);
    first.publish(None, here.clone()).unwrap();
    assert_eq!(broker.next_published().qos, QoS::AtLeastOnce);
    assert_eq!(
        heard(&second),
        Heard::Frame {
            topic: Topic::All { account, from: one },
            frame: here,
        }
    );
    let answer = frame(FrameKind::Accept, 0);
    second.publish(Some(one), answer.clone()).unwrap();
    assert_eq!(
        heard(&first),
        Heard::Frame {
            topic: Topic::Device {
                account,
                to: one,
                from: two
            },
            frame: answer,
        }
    );

    // Disconnecting on purpose leaves the will for the other device.
    first.disconnect();
    assert_eq!(
        heard(&second),
        Heard::Frame {
            topic: Topic::All { account, from: one },
            frame: gone_frame(1_800_000_000_001),
        }
    );
    second.disconnect();
}

#[test]
fn two_devices_carry_frames_over_mqtt() {
    two_devices_carry_frames(Carrier::PlainTcp);
}

#[test]
fn two_devices_carry_frames_over_websockets() {
    two_devices_carry_frames(Carrier::PlainWebSocket);
}

#[test]
fn a_refused_token_does_not_connect() {
    let broker = Broker::start(false);
    let (account, device) = (id(0xa0), id(0x01));
    broker.allow(account, device, "token");
    let refused = Connection::connect(&options(
        &broker,
        Carrier::PlainTcp,
        account,
        device,
        "stale",
    ));
    assert_eq!(refused.unwrap_err(), ConnectError::NotAuthorized);
}

#[test]
fn a_refusal_at_refresh_ends_the_connection_and_the_others_hear_gone() {
    let broker = Broker::start(false);
    let (account, one, two) = (id(0xa0), id(0x01), id(0x02));
    broker.allow(account, one, "1");
    broker.allow(account, two, "2");
    let first =
        Connection::connect(&options(&broker, Carrier::PlainTcp, account, one, "1")).unwrap();
    let second =
        Connection::connect(&options(&broker, Carrier::PlainTcp, account, two, "2")).unwrap();
    broker.refuse(one);
    assert_eq!(heard(&first), Heard::Ended(Ending::NotAuthorized));
    assert_eq!(
        heard(&second),
        Heard::Frame {
            topic: Topic::All { account, from: one },
            frame: gone_frame(1_800_000_000_001),
        }
    );
}

#[test]
fn a_new_connection_takes_the_client_id_over() {
    let broker = Broker::start(false);
    let (account, device) = (id(0xa0), id(0x01));
    broker.allow(account, device, "token");
    let old = Connection::connect(&options(
        &broker,
        Carrier::PlainTcp,
        account,
        device,
        "token",
    ))
    .unwrap();
    let new = Connection::connect(&options(
        &broker,
        Carrier::PlainTcp,
        account,
        device,
        "token",
    ))
    .unwrap();
    assert_eq!(heard(&old), Heard::Ended(Ending::TakenOver));
    new.disconnect();
}

#[test]
fn a_large_history_failure_leaves_the_session_usable_through_the_broker() {
    use super::records::{Incoming, Outgoing};
    use super::session::Session;
    use crate::relay_client::bridge::outgoing;
    let broker = Broker::start(false);
    let (account, one, two) = (id(0xa0), id(1), id(2));
    broker.allow(account, one, "one");
    broker.allow(account, two, "two");
    let phone =
        Connection::connect(&options(&broker, Carrier::PlainTcp, account, one, "one")).unwrap();
    let desktop =
        Connection::connect(&options(&broker, Carrier::PlainTcp, account, two, "two")).unwrap();
    let now = std::time::Instant::now();
    let (client_keys, host_keys) = super::tests::session_keys();
    let (mut client, mut host) = (Session::new(client_keys, now), Session::new(host_keys, now));
    let cross = |sender: &Connection,
                 to,
                 receiver: &Connection,
                 session: &mut Session,
                 frames: Vec<Vec<u8>>| {
        let mut lines = Vec::new();
        for frame in frames {
            sender.publish(Some(to), frame).unwrap();
            let Heard::Frame { frame, .. } = heard(receiver) else {
                panic!("a frame")
            };
            let (header, body) = FrameHeader::parse(&frame).unwrap();
            let got = session.receive(&header, body, now);
            assert_eq!(got.end, None);
            lines.extend(got.incoming);
        }
        lines
    };
    let request = Outgoing::Message(r#"{"id":1,"method":"integrated_history"}"#.into());
    cross(
        &phone,
        two,
        &desktop,
        &mut host,
        client.send(&request, now).unwrap(),
    );
    let huge = serde_json::json!({"id":1,"result":{"items":["x".repeat(18_000_000)],"cut":false}})
        .to_string();
    let answer = outgoing(&huge);
    let frames = host.send(&answer, now).unwrap();
    let lines = cross(&desktop, one, &phone, &mut client, frames);
    assert!(matches!(&lines[..], [Incoming::Line(line)] if line.contains("16 MiB")));
    let ping = Outgoing::Message(r#"{"id":2,"method":"ping"}"#.into());
    let frames = client.send(&ping, now).unwrap();
    assert_eq!(
        cross(&phone, two, &desktop, &mut host, frames),
        [Incoming::Line(r#"{"id":2,"method":"ping"}"#.into())]
    );
    phone.disconnect();
    desktop.disconnect();
}

#[test]
fn a_broker_check_keeps_the_connection() {
    let broker = Broker::start(false);
    broker.allow(id(1), id(2), "check");
    let connection =
        Connection::connect(&options(&broker, Carrier::PlainTcp, id(1), id(2), "check")).unwrap();
    connection.check();
    loop {
        match connection.heard().recv_timeout(PATIENCE).unwrap() {
            Got::Checked => break,
            Got::CheckSent => {}
            other => panic!("expected a check answer, got {other:?}"),
        }
    }
}
