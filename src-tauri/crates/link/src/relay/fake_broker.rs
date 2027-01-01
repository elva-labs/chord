//! A broker in the test's own process. It speaks MQTT 5 through the client
//! crate's own codec, over TCP or over WebSockets, and holds devices to the
//! relay's policy: a device subscribes only to its own frames and its
//! account's, and publishes only as itself.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bytes::BytesMut;
use rumqttc::{
    matches, ConnAck, ConnectAuth, ConnectReturnCode, Disconnect, DisconnectReasonCode, LastWill,
    Packet, PubAck, PubAckReason, Publish, QoS, SubAck, SubscribeReasonCode,
};

use crate::account_crypto::wire::{
    all_filter, device_filter, FrameHeader, FrameKind, Id, TOPIC_PREFIX,
};

/// Long enough for anything in these tests on a starved machine.
pub const PATIENCE: Duration = Duration::from_secs(30);

pub fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

/// What a device sent in its CONNECT.
#[derive(Clone)]
pub struct Connected {
    pub client_id: String,
    pub username: String,
    pub password: Vec<u8>,
    pub clean_start: bool,
    pub session_expiry: Option<u32>,
    pub keep_alive: u16,
    pub will: Option<LastWill>,
}

impl std::fmt::Debug for Connected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connected")
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// A publish the broker took, with the QoS it was sent at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub topic: String,
    pub qos: QoS,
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
    lose_data: bool,
    faults: HashMap<u64, bool>,
    delayed: Vec<Publish>,
    /// What reaches the connection is held here, and goes out on it once
    /// another connection that took its client id over is subscribed.
    held: Option<Vec<Publish>>,
}

/// Broker observations for a limited connection, without packet contents.
#[derive(Debug, Default, Clone)]
pub struct Traffic {
    /// MQTT payload bytes published by this device, including controls.
    pub bytes: usize,
    pub frames: Vec<(u64, usize)>,
    pub delayed: usize,
    pub dropped: usize,
    pub oversized: usize,
}

#[derive(Default)]
struct Quota {
    window: std::collections::VecDeque<(Instant, usize)>,
    bytes: usize,
}

impl Quota {
    // The broker delays excess bytes, drops excess publishes and rejects
    // oversize payloads. Each new transport has its own rolling window.
    fn admit(&mut self, packet: &Publish, stats: &Mutex<Traffic>, upload: bool) -> bool {
        let size = packet.payload.len();
        if size > 128 * 1024 {
            stats.lock().unwrap().oversized += 1;
            return false;
        }
        let mut delayed = false;
        loop {
            let now = Instant::now();
            while self
                .window
                .front()
                .is_some_and(|(t, _)| now.duration_since(*t) >= Duration::from_secs(1))
            {
                self.bytes -= self.window.pop_front().unwrap().1;
            }
            if self.window.len() >= 100 {
                stats.lock().unwrap().dropped += 1;
                return false;
            }
            if self.bytes + size <= 512 * 1024 {
                self.window.push_back((now, size));
                self.bytes += size;
                let mut stats = stats.lock().unwrap();
                stats.delayed += usize::from(delayed);
                if upload {
                    stats.bytes += size;
                    if let Ok((header, _)) = FrameHeader::parse(&packet.payload) {
                        if header.kind == FrameKind::Data {
                            stats.frames.push((header.counter, size));
                        }
                    }
                }
                return true;
            }
            delayed = true;
            thread::sleep(self.window[0].0 + Duration::from_secs(1) - now);
        }
    }
}

#[derive(Default)]
struct State {
    down: bool,
    sealed_closes: HashSet<(Id, Id)>,
    limited: HashMap<String, Arc<Mutex<Traffic>>>,
    tokens: HashMap<String, (String, Id)>,
    clients: HashMap<String, Client>,
    next_link: u64,
    links: HashMap<String, u64>,
    /// Connections taken over while they held frames, by client id: each is
    /// told of the takeover once the connection that took over is
    /// subscribed, or once released when kept.
    replaced: HashMap<String, Client>,
    /// The client ids whose replaced connection waits for a release.
    kept: HashSet<String>,
    /// The client ids whose next connection to take one over is subscribed
    /// only this long after it asks.
    late: HashMap<String, Duration>,
    latency: HashMap<String, Duration>,
    rate: HashMap<String, u32>,
    paused: HashMap<String, (mpsc::Receiver<()>, mpsc::Sender<()>)>,
}

pub struct Broker {
    pub port: u16,
    state: Arc<Mutex<State>>,
    pub connected: mpsc::Receiver<Connected>,
    published: mpsc::Receiver<Published>,
    _listener: Listener,
}

struct Listener {
    port: u16,
    stopping: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        // Wake accept even when the last device died without disconnecting.
        if TcpStream::connect(("127.0.0.1", self.port)).is_ok() {
            if let Some(listener) = self.thread.take() {
                let _ = listener.join();
            }
        }
    }
}

impl Broker {
    pub fn start(websocket: bool) -> Broker {
        Self::listen(websocket, false)
    }

    /// The caller owns every client and drops them before the broker.
    /// Wait for all accepted sockets to close, even during unwinding.
    pub fn scoped() -> Broker {
        Self::listen(false, true)
    }

    fn listen(websocket: bool, scoped: bool) -> Broker {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let (connected_tx, connected) = mpsc::channel();
        let (published_tx, published) = mpsc::channel();
        let shared = state.clone();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let listener = thread::spawn(move || {
            let mut workers = Vec::new();
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let state = shared.clone();
                let connected = connected_tx.clone();
                let published = published_tx.clone();
                let worker = thread::spawn(move || {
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
                if scoped {
                    workers.push(worker);
                }
            }
            for worker in workers {
                let _ = worker.join();
            }
        });
        Broker {
            port,
            state,
            connected,
            published,
            _listener: Listener {
                port,
                stopping,
                thread: Some(listener),
            },
        }
    }

    pub fn limit(&self, device: Id) -> Arc<Mutex<Traffic>> {
        self.state
            .lock()
            .unwrap()
            .limited
            .entry(device.to_string())
            .or_default()
            .clone()
    }

    /// Model one round trip per request from this device.
    pub fn latency(&self, device: Id, rtt: Duration) {
        self.state
            .lock()
            .unwrap()
            .latency
            .insert(device.to_string(), rtt);
    }

    /// Pace socket reads, including partial MQTT packets.
    pub fn upload_rate(&self, device: Id, bytes_per_second: u32) {
        self.state
            .lock()
            .unwrap()
            .rate
            .insert(device.to_string(), bytes_per_second);
    }

    /// Stops reading this device's socket until the guard is
    /// released. The socket has a small receive buffer to model backpressure.
    pub fn pause_upload(&self, device: Id) -> UploadPause {
        let (release, wait) = mpsc::channel();
        let (entered, reached) = mpsc::channel();
        self.state
            .lock()
            .unwrap()
            .paused
            .insert(device.to_string(), (wait, entered));
        UploadPause {
            release: Some(release),
            reached,
        }
    }

    /// Lets `device` of `account` connect with `token`.
    pub fn allow(&self, account: Id, device: Id, token: &str) {
        self.state
            .lock()
            .unwrap()
            .tokens
            .insert(device.to_string(), (token.into(), account));
    }

    /// Drops or delays one data counter on the device's downlink.
    pub fn fault_frame(&self, device: Id, counter: u64, delay: bool) {
        self.state
            .lock()
            .unwrap()
            .clients
            .get_mut(&device.to_string())
            .unwrap()
            .faults
            .insert(counter, delay);
    }

    pub fn release_delayed(&self, device: Id) {
        let mut state = self.state.lock().unwrap();
        let client = state.clients.get_mut(&device.to_string()).unwrap();
        for frame in client.delayed.drain(..) {
            let _ = client
                .out
                .send(Out::Packet(Box::new(Packet::Publish(frame))));
        }
    }

    /// Accepts and closes still arrive, but no session data on this socket.
    pub fn lose_data(&self, device: Id) {
        self.state
            .lock()
            .unwrap()
            .clients
            .get_mut(&device.to_string())
            .unwrap()
            .lose_data = true;
    }

    /// Nothing more reaches `device`, as while it sleeps.
    pub fn deafen(&self, device: Id) {
        self.state
            .lock()
            .unwrap()
            .clients
            .get_mut(&device.to_string())
            .unwrap()
            .filters
            .clear();
    }

    /// Holds what reaches `device`'s connection until another connection
    /// takes its client id over and is subscribed, then sends it on the
    /// connection it was for, ahead of the takeover: frames a connection
    /// had yet to read when its replacement was ready.
    pub fn hold(&self, device: Id) {
        self.state
            .lock()
            .unwrap()
            .clients
            .get_mut(&device.to_string())
            .unwrap()
            .held = Some(Vec::new());
    }

    /// As `hold`, and what is held still waits once the new connection is
    /// subscribed, until `release`.
    pub fn keep(&self, device: Id) {
        self.hold(device);
        self.state.lock().unwrap().kept.insert(device.to_string());
    }

    /// The next connection that takes `device`'s client id over is
    /// subscribed only `delay` after it asks. What reaches the client id
    /// meanwhile reaches no subscription and is dropped.
    pub fn subscribe_late(&self, device: Id, delay: Duration) {
        self.state
            .lock()
            .unwrap()
            .late
            .insert(device.to_string(), delay);
    }

    /// Sends what `device`'s replaced connection held, and the takeover.
    pub fn release(&self, device: Id) {
        let mut state = self.state.lock().unwrap();
        state.kept.remove(&device.to_string());
        let previous = state
            .replaced
            .remove(&device.to_string())
            .expect("a replaced connection");
        take_over(&mut state, previous);
    }

    /// Whether a connection took `device`'s client id over from one kept
    /// holding frames, and is subscribed.
    pub fn kept_and_replaced(&self, device: Id) -> bool {
        let state = self.state.lock().unwrap();
        let id = device.to_string();
        state.replaced.contains_key(&id)
            && state.clients.get(&id).is_some_and(|c| c.filters.len() == 2)
    }

    /// The topics of what is held for `device`'s connection.
    pub fn held(&self, device: Id) -> Vec<String> {
        let state = self.state.lock().unwrap();
        state.clients[&device.to_string()]
            .held
            .iter()
            .flatten()
            .map(|publish| String::from_utf8(publish.topic.to_vec()).unwrap())
            .collect()
    }

    /// The will `device`'s connection left.
    pub fn will(&self, device: Id) -> Vec<u8> {
        let state = self.state.lock().unwrap();
        let will = state.clients[&device.to_string()].will.clone();
        will.expect("a will").message.to_vec()
    }

    /// Delivers `payload` on `topic` to the account's devices, as though
    /// the device the topic names published it.
    pub fn deliver(&self, account: Id, topic: &str, payload: Vec<u8>) {
        let publish = Publish::new(topic, QoS::AtLeastOnce, payload, None);
        route(&mut self.state.lock().unwrap(), account, &publish);
    }

    /// Closes a device's connection as the broker does when its policy's
    /// refresh is refused.
    pub fn refuse(&self, device: Id) {
        let state = self.state.lock().unwrap();
        let client = &state.clients[&device.to_string()];
        let _ = client.out.send(Out::Packet(Box::new(disconnect(
            DisconnectReasonCode::NotAuthorized,
        ))));
        let _ = client.out.send(Out::Close);
    }

    /// Lose the sockets without sending an MQTT reason.
    pub fn crash(&self) {
        let mut state = self.state.lock().unwrap();
        state.down = true;
        for client in state.clients.values() {
            let _ = client.out.send(Out::Close);
        }
    }

    pub fn drop_socket(&self, device: Id) {
        let state = self.state.lock().unwrap();
        let _ = state.clients[&device.to_string()].out.send(Out::Close);
    }

    /// The broker routed a sealed close to this device for this session.
    pub fn routed_close(&self, device: Id, session: Id) -> bool {
        self.state
            .lock()
            .unwrap()
            .sealed_closes
            .contains(&(device, session))
    }

    pub fn connected_now(&self, device: Id) -> bool {
        self.state
            .lock()
            .unwrap()
            .clients
            .contains_key(&device.to_string())
    }

    pub fn next_connected(&self) -> Connected {
        self.connected.recv_timeout(PATIENCE).expect("a CONNECT")
    }

    pub fn next_published(&self) -> Published {
        self.published.recv_timeout(PATIENCE).expect("a PUBLISH")
    }
}

fn disconnect(reason_code: DisconnectReasonCode) -> Packet {
    Packet::Disconnect(Disconnect {
        reason_code,
        properties: None,
    })
}

pub struct UploadPause {
    release: Option<mpsc::Sender<()>>,
    reached: mpsc::Receiver<()>,
}
impl UploadPause {
    pub fn wait(&self) {
        self.reached
            .recv_timeout(PATIENCE)
            .expect("upload reached the pause");
    }
}
impl Drop for UploadPause {
    fn drop(&mut self) {
        self.release.take();
    }
}

trait Link: Send {
    /// Reads what has arrived into `buffer`: `Ok(false)` when nothing has.
    fn read_into(&mut self, buffer: &mut BytesMut) -> io::Result<bool>;
    fn send(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn receive_buffer(&self, _bytes: usize) {}
}

fn quiet(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

struct TcpLink(TcpStream);

impl Link for TcpLink {
    fn receive_buffer(&self, bytes: usize) {
        socket2::SockRef::from(&self.0)
            .set_recv_buffer_size(bytes)
            .unwrap();
    }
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
    let mut quota = Quota::default();
    let mut buffer = BytesMut::new();
    let mut me: Option<(String, u64)> = None;
    // Whether the connection ended so that its will is published.
    let mut will_goes = true;
    // Whether this connection took its client id over from another.
    let mut took_over = false;
    // When a paced upload has taken in what it read so far.
    let mut taken_in = Instant::now();
    'serving: loop {
        let paused = me
            .as_ref()
            .and_then(|(device, _)| state.lock().unwrap().paused.remove(device));
        if let Some((wait, entered)) = paused {
            link.receive_buffer(4096);
            let _ = entered.send(());
            let _ = wait.recv_timeout(Duration::from_secs(300));
            link.receive_buffer(256 * 1024);
        }
        let before = buffer.len();
        let Ok(got) = link.read_into(&mut buffer) else {
            break;
        };

        if got {
            let rate = me
                .as_ref()
                .and_then(|(device, _)| state.lock().unwrap().rate.get(device).copied());
            if let Some(rate) = rate {
                // By the clock, so that sleeps that run long on a busy
                // machine do not add up to a slower link.
                let now = Instant::now();
                if now > taken_in + Duration::from_secs(1) {
                    taken_in = now;
                }
                taken_in +=
                    Duration::from_secs_f64((buffer.len() - before) as f64 / f64::from(rate));
                thread::sleep(taken_in.saturating_duration_since(now));
            }
        }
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
                    if state.down {
                        return;
                    }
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
                            lose_data: false,
                            faults: HashMap::new(),
                            delayed: Vec::new(),
                            held: None,
                        },
                    );
                    state.links.insert(connect.client_id.clone(), link_id);
                    took_over = previous.is_some();
                    match previous {
                        Some(previous) if previous.held.is_some() => {
                            state.replaced.insert(connect.client_id.clone(), previous);
                        }
                        Some(previous) => take_over(&mut state, previous),
                        None => {}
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
                    let delay = me
                        .as_ref()
                        .and_then(|(id, _)| state.lock().unwrap().latency.get(id).copied());
                    if let Some(delay) = delay {
                        thread::sleep(delay);
                    }
                    let Some((client_id, _)) = &me else { return };
                    let late = took_over
                        .then(|| state.lock().unwrap().late.remove(client_id))
                        .flatten();
                    if let Some(delay) = late {
                        thread::sleep(delay);
                    }
                    let state_of = state;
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
                    let subscribed = client.filters.len() == allowed.len();
                    let _ = write(
                        &mut *link,
                        &Packet::SubAck(SubAck {
                            pkid: subscribe.pkid,
                            return_codes,
                            properties: None,
                        }),
                    );
                    if subscribed && !state.kept.contains(client_id) {
                        if let Some(previous) = state.replaced.remove(client_id) {
                            let state = Arc::clone(state_of);
                            thread::spawn(move || {
                                thread::sleep(RELEASE_AFTER);
                                take_over(&mut state.lock().unwrap(), previous);
                            });
                        }
                    }
                }
                Packet::Publish(publish) => {
                    let Some((client_id, _)) = &me else { return };
                    let delay = state.lock().unwrap().latency.get(client_id).copied();
                    if let Some(delay) = delay {
                        thread::sleep(delay);
                    }
                    let stats = state.lock().unwrap().limited.get(client_id).cloned();
                    if stats.is_some_and(|stats| !quota.admit(&publish, &stats, true)) {
                        continue;
                    }
                    let topic = String::from_utf8(publish.topic.to_vec()).unwrap();
                    let _ = published.send(Published {
                        topic: topic.clone(),
                        qos: publish.qos,
                    });
                    let mut state = state.lock().unwrap();
                    let Some(client) = state.clients.get(client_id) else {
                        return;
                    };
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
                    if let (Some((device, _)), Packet::Publish(publish)) = (&me, &*packet) {
                        let stats = state.lock().unwrap().limited.get(device).cloned();
                        if stats.is_some_and(|stats| !quota.admit(publish, &stats, false)) {
                            continue;
                        }
                    }
                    let _ = write(&mut *link, &packet);
                }
                Out::Close => break 'serving,
            }
        }
    }
    end(state, &me, will_goes);
}

/// How long after the connection that took a client id over is subscribed
/// the connection it replaced hears what it held: the time a connection
/// still reads after its replacement is ready.
const RELEASE_AFTER: Duration = Duration::from_millis(100);

/// Tells `previous` it was taken over, after what it held, and publishes
/// its will.
fn take_over(state: &mut State, previous: Client) {
    for publish in previous.held.into_iter().flatten() {
        let _ = previous
            .out
            .send(Out::Packet(Box::new(Packet::Publish(publish))));
    }
    let _ = previous.out.send(Out::Packet(Box::new(disconnect(
        DisconnectReasonCode::SessionTakenOver,
    ))));
    let _ = previous.out.send(Out::Close);
    if let Some(will) = previous.will {
        route(state, previous.account, &will_publish(will));
    }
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
        if let Ok((header, _)) = FrameHeader::parse(&publish.payload) {
            if header.kind == FrameKind::Close && header.counter != 0 {
                state.sealed_closes.insert((client.device, header.session));
            }
            if header.kind == FrameKind::Data {
                if client.lose_data {
                    continue;
                }
                if let Some(delay) = client.faults.remove(&header.counter) {
                    if delay {
                        client.delayed.push(delivery);
                    }
                    continue;
                }
            }
        }
        match &mut client.held {
            Some(held) => held.push(delivery),
            None => {
                let _ = client
                    .out
                    .send(Out::Packet(Box::new(Packet::Publish(delivery))));
            }
        }
    }
}

/// Four MiB of JSON, 2,975 entries, with about one MiB on the wire.
pub fn large_history() -> String {
    let mut state = 906u64;
    let entries: Vec<_> = (0..2975)
        .map(|n| {
            let text: String = (0..1380)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    char::from(b'a' + (state % 3) as u8)
                })
                .collect();
            serde_json::json!({"entry":n,"text":text})
        })
        .collect();
    serde_json::json!({"id":1,"result":{"items":entries}}).to_string()
}
