// The relay's connection against a broker in the test's own process. The
// broker speaks MQTT 5 through the client crate's own codec, over TCP or
// over WebSockets, and holds devices to the relay's policy: a device
// subscribes only to its own frames and its account's, and publishes only
// as itself.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use bytes::BytesMut;
use rumqttc::{
    matches, ConnAck, ConnectAuth, ConnectReturnCode, Disconnect, DisconnectReasonCode, LastWill,
    Packet, PubAck, PubAckReason, Publish, QoS, SubAck, SubscribeReasonCode,
};

use crate::account_crypto::wire::{
    all_filter, device_filter, FrameHeader, FrameKind, Id, Topic, NO_SESSION, TOPIC_PREFIX,
};

use super::mqtt::{gone_frame, Carrier, ConnectError, ConnectOptions, Connection, Ending, Heard};

/// Long enough for anything in these tests on a starved machine.
const PATIENCE: Duration = Duration::from_secs(30);

fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

/// What a device sent in its CONNECT.
#[derive(Debug, Clone)]
struct Connected {
    client_id: String,
    username: String,
    password: Vec<u8>,
    clean_start: bool,
    session_expiry: Option<u32>,
    keep_alive: u16,
    will: Option<LastWill>,
}

/// A publish the broker took, with the QoS it was sent at.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Published {
    topic: String,
    qos: QoS,
}

enum Out {
    Packet(Box<Packet>),
    Close,
}

struct Client {
    out: mpsc::Sender<Out>,
    account: Id,
    device: Id,
    filters: Vec<String>,
    will: Option<LastWill>,
    pkid: u16,
}

#[derive(Default)]
struct State {
    tokens: HashMap<String, (String, Id)>,
    clients: HashMap<String, Client>,
    next_link: u64,
    links: HashMap<String, u64>,
}

struct Broker {
    port: u16,
    state: Arc<Mutex<State>>,
    connected: mpsc::Receiver<Connected>,
    published: mpsc::Receiver<Published>,
}

impl Broker {
    fn start(websocket: bool) -> Broker {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let (connected_tx, connected) = mpsc::channel();
        let (published_tx, published) = mpsc::channel();
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let state = shared.clone();
                let connected = connected_tx.clone();
                let published = published_tx.clone();
                thread::spawn(move || {
                    let link: Box<dyn Link> = if websocket {
                        match WebSocketLink::accept(stream) {
                            Ok(link) => Box::new(link),
                            Err(_) => return,
                        }
                    } else {
                        Box::new(TcpLink(stream))
                    };
                    serve(link, &state, &connected, &published);
                });
            }
        });
        Broker {
            port,
            state,
            connected,
            published,
        }
    }

    /// Lets `device` of `account` connect with `token`.
    fn allow(&self, account: Id, device: Id, token: &str) {
        self.state
            .lock()
            .unwrap()
            .tokens
            .insert(device.to_string(), (token.into(), account));
    }

    /// Closes a device's connection as the broker does when its policy's
    /// refresh is refused.
    fn refuse(&self, device: Id) {
        let state = self.state.lock().unwrap();
        let client = &state.clients[&device.to_string()];
        let _ = client.out.send(Out::Packet(Box::new(disconnect(
            DisconnectReasonCode::NotAuthorized,
        ))));
        let _ = client.out.send(Out::Close);
    }

    fn next_connected(&self) -> Connected {
        self.connected.recv_timeout(PATIENCE).expect("a CONNECT")
    }

    fn next_published(&self) -> Published {
        self.published.recv_timeout(PATIENCE).expect("a PUBLISH")
    }
}

fn disconnect(reason_code: DisconnectReasonCode) -> Packet {
    Packet::Disconnect(Disconnect {
        reason_code,
        properties: None,
    })
}

trait Link: Send {
    /// Reads what has arrived into `buffer`: `Ok(false)` when nothing has.
    fn read_into(&mut self, buffer: &mut BytesMut) -> io::Result<bool>;
    fn send(&mut self, bytes: &[u8]) -> io::Result<()>;
}

fn quiet(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

struct TcpLink(TcpStream);

impl Link for TcpLink {
    fn read_into(&mut self, buffer: &mut BytesMut) -> io::Result<bool> {
        self.0.set_read_timeout(Some(Duration::from_millis(5)))?;
        let mut chunk = [0u8; 16 * 1024];
        match self.0.read(&mut chunk) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buffer.extend_from_slice(&chunk[..n]);
                Ok(true)
            }
            Err(error) if quiet(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }
}

struct WebSocketLink(tungstenite::WebSocket<TcpStream>);

impl WebSocketLink {
    /// Takes the upgrade at `/mqtt` only, answering with the `mqtt`
    /// subprotocol as a broker does.
    fn accept(stream: TcpStream) -> Result<Self, ()> {
        use tungstenite::handshake::server::{ErrorResponse, Request, Response};
        // tungstenite's callback trait fixes the error type.
        #[allow(clippy::result_large_err)]
        let callback = |request: &Request, mut response: Response| {
            if request.uri().path() != "/mqtt" {
                return Err(ErrorResponse::new(Some("not here".into())));
            }
            response
                .headers_mut()
                .insert("Sec-WebSocket-Protocol", "mqtt".parse().unwrap());
            Ok(response)
        };
        tungstenite::accept_hdr(stream, callback)
            .map(WebSocketLink)
            .map_err(|_| ())
    }
}

impl Link for WebSocketLink {
    fn read_into(&mut self, buffer: &mut BytesMut) -> io::Result<bool> {
        self.0
            .get_mut()
            .set_read_timeout(Some(Duration::from_millis(5)))?;
        match self.0.read() {
            Ok(tungstenite::Message::Binary(bytes)) => {
                buffer.extend_from_slice(&bytes);
                Ok(true)
            }
            Ok(tungstenite::Message::Close(_)) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => Ok(true),
            Err(tungstenite::Error::Io(error)) if quiet(&error) => Ok(false),
            Err(error) => Err(io::Error::other(error.to_string())),
        }
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0
            .send(tungstenite::Message::Binary(bytes.to_vec().into()))
            .map_err(|error| io::Error::other(error.to_string()))
    }
}

fn write(link: &mut dyn Link, packet: &Packet) -> io::Result<()> {
    let mut bytes = BytesMut::new();
    packet
        .write(&mut bytes, None)
        .map_err(|error| io::Error::other(format!("{error:?}")))?;
    link.send(&bytes)
}

/// One connection, from its CONNECT to its end.
fn serve(
    mut link: Box<dyn Link>,
    state: &Arc<Mutex<State>>,
    connected: &mpsc::Sender<Connected>,
    published: &mpsc::Sender<Published>,
) {
    let (out_tx, out_rx) = mpsc::channel();
    let mut buffer = BytesMut::new();
    let mut me: Option<(String, u64)> = None;
    // Whether the connection ended so that its will is published.
    let mut will_goes = true;
    'serving: while let Ok(got) = link.read_into(&mut buffer) {
        while let (true, Ok(packet)) = (got, Packet::read(&mut buffer, None)) {
            match packet {
                Packet::Connect(connect, will, auth) => {
                    let (username, password) = match auth {
                        ConnectAuth::UsernamePassword { username, password } => {
                            (username, password.to_vec())
                        }
                        _ => (String::new(), Vec::new()),
                    };
                    let _ = connected.send(Connected {
                        client_id: connect.client_id.clone(),
                        username,
                        password: password.clone(),
                        clean_start: connect.clean_start,
                        session_expiry: connect
                            .properties
                            .as_ref()
                            .and_then(|p| p.session_expiry_interval),
                        keep_alive: connect.keep_alive,
                        will: will.clone(),
                    });
                    let mut state = state.lock().unwrap();
                    let allowed = state
                        .tokens
                        .get(&connect.client_id)
                        .filter(|(token, _)| token.as_bytes() == password)
                        .map(|(_, account)| *account);
                    let Some(account) = allowed else {
                        let _ = write(
                            &mut *link,
                            &Packet::ConnAck(ConnAck {
                                session_present: false,
                                code: ConnectReturnCode::NotAuthorized,
                                properties: None,
                            }),
                        );
                        return;
                    };
                    state.next_link += 1;
                    let link_id = state.next_link;
                    let previous = state.clients.insert(
                        connect.client_id.clone(),
                        Client {
                            out: out_tx.clone(),
                            account,
                            device: connect.client_id.parse().unwrap(),
                            filters: Vec::new(),
                            will,
                            pkid: 0,
                        },
                    );
                    state.links.insert(connect.client_id.clone(), link_id);
                    if let Some(previous) = previous {
                        let _ = previous.out.send(Out::Packet(Box::new(disconnect(
                            DisconnectReasonCode::SessionTakenOver,
                        ))));
                        let _ = previous.out.send(Out::Close);
                        if let Some(will) = previous.will {
                            route(&mut state, previous.account, &will_publish(will));
                        }
                    }
                    me = Some((connect.client_id, link_id));
                    drop(state);
                    let _ = write(
                        &mut *link,
                        &Packet::ConnAck(ConnAck {
                            session_present: false,
                            code: ConnectReturnCode::Success,
                            properties: None,
                        }),
                    );
                }
                Packet::Subscribe(subscribe) => {
                    let Some((client_id, _)) = &me else { return };
                    let mut state = state.lock().unwrap();
                    let client = state.clients.get_mut(client_id).unwrap();
                    let allowed = [
                        device_filter(&client.account, &client.device),
                        all_filter(&client.account),
                    ];
                    let mut return_codes = Vec::new();
                    for filter in subscribe.filters {
                        if allowed.contains(&filter.path) {
                            client.filters.push(filter.path);
                            return_codes.push(SubscribeReasonCode::Success(QoS::AtLeastOnce));
                        } else {
                            return_codes.push(SubscribeReasonCode::NotAuthorized);
                        }
                    }
                    drop(state);
                    let _ = write(
                        &mut *link,
                        &Packet::SubAck(SubAck {
                            pkid: subscribe.pkid,
                            return_codes,
                            properties: None,
                        }),
                    );
                }
                Packet::Publish(publish) => {
                    let Some((client_id, _)) = &me else { return };
                    let topic = String::from_utf8(publish.topic.to_vec()).unwrap();
                    let _ = published.send(Published {
                        topic: topic.clone(),
                        qos: publish.qos,
                    });
                    let mut state = state.lock().unwrap();
                    let client = &state.clients[client_id];
                    let (account, device) = (client.account, client.device);
                    let mine = format!("{TOPIC_PREFIX}/{account}/");
                    let allowed = topic.starts_with(&mine)
                        && topic.ends_with(&format!("/{device}"))
                        && topic.matches('/').count() == 4;
                    if allowed {
                        route(&mut state, account, &publish);
                    }
                    drop(state);
                    if publish.qos == QoS::AtLeastOnce {
                        let reason = if allowed {
                            PubAckReason::Success
                        } else {
                            PubAckReason::NotAuthorized
                        };
                        let _ = write(
                            &mut *link,
                            &Packet::PubAck(PubAck {
                                pkid: publish.pkid,
                                reason,
                                properties: None,
                            }),
                        );
                    }
                }
                Packet::PingReq => {
                    let _ = write(&mut *link, &Packet::PingResp);
                }
                Packet::Disconnect(disconnect) => {
                    will_goes =
                        disconnect.reason_code == DisconnectReasonCode::DisconnectWithWillMessage;
                    end(state, &me, will_goes);
                    return;
                }
                _ => {}
            }
        }
        while let Ok(out) = out_rx.try_recv() {
            match out {
                Out::Packet(packet) => {
                    let _ = write(&mut *link, &packet);
                }
                Out::Close => break 'serving,
            }
        }
    }
    end(state, &me, will_goes);
}

/// A connection ended: it leaves the broker, and its will goes when it
/// ended without a DISCONNECT or asked for it.
fn end(state: &Arc<Mutex<State>>, me: &Option<(String, u64)>, will_goes: bool) {
    let Some((client_id, link_id)) = me else {
        return;
    };
    let mut state = state.lock().unwrap();
    if state.links.get(client_id) != Some(link_id) {
        return;
    }
    state.links.remove(client_id);
    let Some(client) = state.clients.remove(client_id) else {
        return;
    };
    if let (true, Some(will)) = (will_goes, client.will) {
        route(&mut state, client.account, &will_publish(will));
    }
}

fn will_publish(will: LastWill) -> Publish {
    let topic = String::from_utf8(will.topic.to_vec()).unwrap();
    Publish::new(topic, will.qos, will.message, None)
}

/// Delivers a publish to every client of the account whose filters match,
/// at the lower of the two QoS.
fn route(state: &mut State, account: Id, publish: &Publish) {
    let topic = String::from_utf8(publish.topic.to_vec()).unwrap();
    for client in state.clients.values_mut() {
        if client.account != account || !client.filters.iter().any(|f| matches(&topic, f)) {
            continue;
        }
        let mut delivery = Publish::new(topic.clone(), publish.qos, publish.payload.clone(), None);
        if publish.qos == QoS::AtLeastOnce {
            client.pkid = client.pkid % u16::MAX + 1;
            delivery.pkid = client.pkid;
        }
        let _ = client
            .out
            .send(Out::Packet(Box::new(Packet::Publish(delivery))));
    }
}

fn options(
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

fn heard(connection: &Connection) -> Heard {
    connection
        .heard()
        .recv_timeout(PATIENCE)
        .expect("something heard")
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
