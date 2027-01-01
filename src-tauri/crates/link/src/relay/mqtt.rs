//! A device's connection to the relay: MQTT 5 on TLS 1.3 with the ALPN
//! protocol `mqtt` on port 443, or MQTT 5 over WebSockets on the same port
//! where a network does not pass ALPN. The connection starts clean and
//! keeps nothing on the broker, subscribes to the frames sent to this
//! device and to every device of the account, and leaves its `gone` as its
//! will. It does not reconnect by itself: a dropped connection ends it, and
//! the caller connects again with its backoff and a token fit to connect
//! with. It keeps at most [`BEHIND_FRAMES`] frames and [`BEHIND_BYTES`]
//! heard and not yet read. A full queue backpressures the socket until
//! the consumer makes room; it never creates a gap by discarding a frame.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[path = "mqtt/progress.rs"]
mod progress;

use rumqttc::{
    Broker, Client, ConnectReturnCode, ConnectionError, DisconnectProperties, DisconnectReasonCode,
    Event, LastWill, MqttOptions, Outgoing, Packet, PublishOptions, QoS, SubscribeReasonCode,
    TlsConfiguration, Transport,
};

use crate::account_crypto::wire::{
    all_filter, device_filter, FrameHeader, FrameKind, Id, Topic, ALPN, KEEP_ALIVE_SECONDS,
    MAX_FRAME_BYTES, NO_SESSION,
};

use super::pace::{BEHIND_BYTES, BEHIND_FRAMES};

/// Opens, accepts and presence share one connection across all peers.
/// Neither pacing nor the replay queues bound how many can await PUBACK.
/// AWS IoT Core accepts 100 outstanding QoS 1 publishes per client and
/// Chord advertises 100 in CONNACK. rumqttc applies any lower receive maximum.
pub const OUTGOING_INFLIGHT: u16 = 100;

/// How a connection reaches the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carrier {
    /// MQTT on TLS 1.3 with the ALPN protocol `mqtt`.
    Tls,
    /// MQTT over WebSockets on TLS 1.3, at the relay's WebSocket path.
    WebSocket,
    /// MQTT on plain TCP, for a broker in a test.
    #[cfg(any(test, feature = "test-support"))]
    PlainTcp,
    /// MQTT over WebSockets on plain TCP, for a broker in a test.
    #[cfg(any(test, feature = "test-support"))]
    PlainWebSocket,
}

/// What a device connects with.
#[derive(Clone)]
pub struct ConnectOptions {
    pub host: String,
    pub port: u16,
    pub websocket_path: String,
    pub carrier: Carrier,
    pub account: Id,
    pub device: Id,
    pub chord_version: String,
    /// The MQTT password, a relay ticket or an access token.
    pub token: String,
    /// The connection's number, which its `gone` carries.
    pub connection: u64,
    /// How long to wait for the broker to take the connection and the
    /// subscriptions.
    pub timeout: Duration,
}

impl std::fmt::Debug for ConnectOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectOptions")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("carrier", &self.carrier)
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

/// Why a connection did not come up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    /// The broker refused it: the token, the device or the account is not
    /// let on, and `GET /v1/relay` says why.
    NotAuthorized,
    /// The broker refused a subscription.
    Subscription,
    /// It could not be reached or dropped before it was up.
    Network(String),
    /// It did not come up in time.
    Timeout,
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectError::NotAuthorized => f.write_str("the relay refused the connection"),
            ConnectError::Subscription => f.write_str("the relay refused a subscription"),
            ConnectError::Network(why) => write!(f, "the relay could not be reached: {why}"),
            ConnectError::Timeout => f.write_str("the relay did not answer in time"),
        }
    }
}

impl std::error::Error for ConnectError {}

/// What a connection hears.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// The check passed through the socket writer.
    CheckSent,
    /// The broker answered a check.
    Checked,
    /// A frame, with the topic it came on.
    Frame { topic: Topic, frame: HeardFrame },
    /// The connection ended; nothing is heard after.
    Ended(Ending),
}

/// A frame heard and not yet read. It counts toward what its connection
/// keeps waiting until it is dropped, wherever it waits.
pub struct HeardFrame {
    bytes: Vec<u8>,
    waiting: Arc<Waiting>,
}

impl std::ops::Deref for HeardFrame {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for HeardFrame {
    fn drop(&mut self) {
        let _guard = self
            .waiting
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.waiting.frames.fetch_sub(1, Ordering::AcqRel);
        self.waiting
            .bytes
            .fetch_sub(self.bytes.len(), Ordering::AcqRel);
        self.waiting.room.notify_all();
    }
}

impl std::fmt::Debug for HeardFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.bytes.fmt(f)
    }
}

impl PartialEq for HeardFrame {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for HeardFrame {}

impl PartialEq<Vec<u8>> for HeardFrame {
    fn eq(&self, other: &Vec<u8>) -> bool {
        &self.bytes == other
    }
}

/// The frames a connection heard that are not yet read, and how many
/// bytes they hold. One thread takes frames in; any thread drops them.
#[derive(Debug)]
pub(crate) struct Waiting {
    frames: AtomicUsize,
    bytes: AtomicUsize,
    gate: Mutex<()>,
    room: Condvar,
    stopped: std::sync::atomic::AtomicBool,
    most_frames: usize,
    most_bytes: usize,
    #[cfg(any(test, feature = "test-support"))]
    discarded: AtomicUsize,
    paused: std::sync::atomic::AtomicBool,
}

impl Waiting {
    pub(crate) fn new(most_frames: usize, most_bytes: usize) -> Arc<Self> {
        Arc::new(Waiting {
            frames: AtomicUsize::new(0),
            bytes: AtomicUsize::new(0),
            gate: Mutex::new(()),
            room: Condvar::new(),
            stopped: std::sync::atomic::AtomicBool::new(false),
            most_frames,
            most_bytes,
            #[cfg(any(test, feature = "test-support"))]
            discarded: AtomicUsize::new(0),
            paused: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn stop(&self) {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.stopped.store(true, Ordering::Release);
        self.room.notify_all();
    }

    fn wait_for(self: &Arc<Self>, bytes: Vec<u8>) -> Option<HeardFrame> {
        if bytes.len() > self.most_bytes {
            #[cfg(any(test, feature = "test-support"))]
            self.discarded.fetch_add(1, Ordering::AcqRel);
            return None;
        }
        let mut guard = self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !self.stopped.load(Ordering::Acquire) {
            if self.frames.load(Ordering::Acquire) < self.most_frames
                && self.bytes.load(Ordering::Acquire) + bytes.len() <= self.most_bytes
            {
                self.paused.store(false, Ordering::Release);
                return self.take(bytes);
            }
            self.paused.store(true, Ordering::Release);
            guard = self
                .room
                .wait(guard)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        self.paused.store(false, Ordering::Release);
        None
    }

    /// The frame, counted, or `None` when it would take what waits past
    /// either limit.
    pub(crate) fn take(self: &Arc<Self>, bytes: Vec<u8>) -> Option<HeardFrame> {
        let frames = self.frames.load(Ordering::Acquire);
        let held = self.bytes.load(Ordering::Acquire);
        if frames >= self.most_frames || held + bytes.len() > self.most_bytes {
            return None;
        }
        self.frames.fetch_add(1, Ordering::AcqRel);
        self.bytes.fetch_add(bytes.len(), Ordering::AcqRel);
        Some(HeardFrame {
            bytes,
            waiting: Arc::clone(self),
        })
    }
}

/// Why a connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// The broker closed it as not authorized, at a refresh of its policy
    /// or after the device's removal.
    NotAuthorized,
    /// Another connection took the client id over.
    TakenOver,
    /// It dropped, or the broker closed it for another reason.
    Dropped(String),
    /// This device disconnected.
    Disconnected,
}

/// A connection that is up.
pub struct Connection {
    waiting: Arc<Waiting>,
    progress: Arc<progress::Progress>,
    client: Client,
    account: Id,
    device: Id,
    heard: mpsc::Receiver<Heard>,
    driver: Option<thread::JoinHandle<()>>,
    finished: mpsc::Receiver<()>,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

/// The QoS a frame of `kind` goes at: the frames that set things up at 1,
/// a session's frames and the API's nudges at 0.
pub fn qos(kind: FrameKind) -> QoS {
    match kind {
        FrameKind::Data | FrameKind::Close | FrameKind::Feed => QoS::AtMostOnce,
        _ => QoS::AtLeastOnce,
    }
}

/// The device's will: the header of a `gone` with the connection's number.
pub fn gone_frame(connection: u64) -> Vec<u8> {
    FrameHeader {
        kind: FrameKind::Gone,
        session: NO_SESSION,
        counter: connection,
    }
    .to_bytes()
    .to_vec()
}

impl Connection {
    /// The last successful read of bytes from the underlying socket.
    pub fn last_read(&self) -> Instant {
        self.progress.last()
    }

    /// Last socket write while a publish was pending.
    pub fn last_write(&self) -> Instant {
        self.progress.last_write()
    }

    /// Checks the broker without replacing the connection.
    pub fn check(&self) {
        self.progress.checking.store(true, Ordering::Release);
        if self.progress.pending.load(Ordering::Acquire) == 0
            && self.progress.checking.swap(false, Ordering::AcqRel)
        {
            let _ = self
                .client
                .subscribe(device_filter(&self.account, &self.device), QoS::AtLeastOnce);
        }
    }

    /// Connects, subscribes, and returns once the broker has taken both
    /// subscriptions. The connection is then driven by a thread of its own
    /// until it ends.
    pub fn connect(options: &ConnectOptions) -> Result<Connection, ConnectError> {
        let will_topic = Topic::All {
            account: options.account,
            from: options.device,
        };
        let mut mqtt = mqtt_options(options)?;
        mqtt.set_clean_start(true)
            .set_session_expiry_interval(Some(0))
            .set_keep_alive(KEEP_ALIVE_SECONDS)
            .set_credentials(
                format!("?v={}", options.chord_version),
                options.token.clone(),
            )
            .set_max_packet_size(Some(u32::try_from(MAX_FRAME_BYTES * 2).expect("fits")))
            .set_connect_timeout(options.timeout)
            // A broker's DISCONNECT fails the read batch it is in, and the
            // publishes read before it in that batch are never handed out:
            // the frames a connection heard just before it was taken over
            // would be lost. One packet a batch hands each out first.
            .set_read_batch_size(1)
            .set_last_will(LastWill::new(
                will_topic.to_string(),
                gone_frame(options.connection),
                QoS::AtLeastOnce,
                false,
                None,
            ));
        #[cfg(any(test, feature = "test-support"))]
        if matches!(options.carrier, Carrier::PlainTcp) {
            let mut network = rumqttc::NetworkOptions::new();
            network.set_tcp_send_buffer_size(4096);
            mqtt.set_network_options(network);
        }
        let progress = Arc::new(progress::Progress::new());
        let writing = Arc::clone(&progress);
        mqtt.set_socket_connector(move |host, network| {
            let writing = Arc::clone(&writing);
            async move {
                rumqttc::default_socket_connect(host, network)
                    .await
                    .map(|socket| progress::Socket::new(socket, writing))
            }
        });
        // The runner drains incoming frames and submits outgoing requests on
        // one thread. Submission must not wait for the backpressured reader.
        let (client, mut connection) = Client::builder(mqtt).unbounded().build();
        let filters = [
            device_filter(&options.account, &options.device),
            all_filter(&options.account),
        ];
        for filter in &filters {
            client
                .subscribe(filter.as_str(), QoS::AtLeastOnce)
                .map_err(|error| ConnectError::Network(error.to_string()))?;
        }

        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), ConnectError>>();
        let (heard_tx, heard_rx) = mpsc::channel();
        let device = options.device;
        let account = options.account;
        let waiting = Waiting::new(BEHIND_FRAMES, BEHIND_BYTES);
        let receiving = Arc::clone(&waiting);
        let written = Arc::clone(&progress);
        let checking_client = client.clone();
        let (done, finished) = mpsc::channel();
        let driver = thread::Builder::new()
            .name("relay-mqtt".into())
            .spawn(move || {
                crate::relay::scheduling::interactive();
                let _done = done;
                let mut ready = Some(ready_tx);
                let mut granted = 0;
                for event in connection.iter() {
                    match event {
                        Ok(Event::Incoming(Packet::SubAck(ack))) if ready.is_some() => {
                            if ack
                                .return_codes
                                .iter()
                                .any(|code| !matches!(code, SubscribeReasonCode::Success(_)))
                            {
                                let _ = ready
                                    .take()
                                    .map(|tx| tx.send(Err(ConnectError::Subscription)));
                                break;
                            }
                            granted += ack.return_codes.len();
                            if granted >= filters.len() {
                                let _ = ready.take().map(|tx| tx.send(Ok(())));
                            }
                        }
                        Ok(Event::Outgoing(Outgoing::Subscribe(_))) if ready.is_none() => {
                            let _ = heard_tx.send(Heard::CheckSent);
                        }
                        Ok(Event::Outgoing(Outgoing::Publish(_))) => {
                            let before = written.pending.fetch_sub(1, Ordering::AcqRel);
                            if before == 1 && written.checking.swap(false, Ordering::AcqRel) {
                                let _ = checking_client
                                    .subscribe(device_filter(&account, &device), QoS::AtLeastOnce);
                            }
                        }
                        Ok(Event::Incoming(Packet::SubAck(_))) => {
                            let _ = heard_tx.send(Heard::Checked);
                        }
                        Ok(Event::Incoming(Packet::Publish(publish))) => {
                            let Some(topic) = std::str::from_utf8(&publish.topic)
                                .ok()
                                .and_then(Topic::parse)
                            else {
                                continue;
                            };
                            if topic.account() != account || topic.from() == Some(device) {
                                continue;
                            }
                            let Some(frame) = waiting.wait_for(publish.payload.to_vec()) else {
                                continue;
                            };
                            if heard_tx.send(Heard::Frame { topic, frame }).is_err() {
                                break;
                            }
                        }
                        Ok(Event::Incoming(Packet::Disconnect(disconnect))) => {
                            end(
                                &mut ready,
                                &heard_tx,
                                ending_of_disconnect(disconnect.reason_code),
                            );
                            break;
                        }
                        Ok(_) => {}
                        Err(error) => {
                            end(&mut ready, &heard_tx, ending_of(&error));
                            break;
                        }
                    }
                }
            })
            .map_err(|error| ConnectError::Network(error.to_string()))?;

        let outcome = ready_rx
            .recv_timeout(options.timeout)
            .unwrap_or(Err(ConnectError::Timeout));
        let connection = Connection {
            waiting: receiving,
            progress,
            client,
            account,
            device,
            heard: heard_rx,
            driver: Some(driver),
            finished,
        };
        match outcome {
            Ok(()) => Ok(connection),
            Err(error) => {
                connection.stop();
                Err(error)
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn buffered(&self) -> (usize, usize, usize, bool) {
        (
            self.waiting.frames.load(Ordering::Acquire),
            self.waiting.bytes.load(Ordering::Acquire),
            self.waiting.discarded.load(Ordering::Acquire),
            self.waiting.paused.load(Ordering::Acquire),
        )
    }

    /// What the connection hears, in the order it hears it.
    pub fn heard(&self) -> &mpsc::Receiver<Heard> {
        &self.heard
    }

    /// Takes what the connection hears, for a thread of its own to read;
    /// [`Connection::heard`] hears nothing after.
    pub fn take_heard(&mut self) -> mpsc::Receiver<Heard> {
        std::mem::replace(&mut self.heard, mpsc::channel().1)
    }

    /// Publishes a frame to `to`, or to every device of the account when
    /// `to` is `None`, at the QoS of its kind.
    pub fn publish(&self, to: Option<Id>, frame: Vec<u8>) -> Result<(), ConnectError> {
        let (header, _) =
            FrameHeader::parse(&frame).map_err(|error| ConnectError::Network(error.to_string()))?;
        let topic = match to {
            Some(to) => Topic::Device {
                account: self.account,
                to,
                from: self.device,
            },
            None => Topic::All {
                account: self.account,
                from: self.device,
            },
        };
        self.progress.pending.fetch_add(1, Ordering::AcqRel);
        let result = self
            .client
            .publish(
                topic.to_string(),
                frame,
                PublishOptions::new(qos(header.kind)),
            )
            .map_err(|error| ConnectError::Network(error.to_string()));
        if result.is_err() {
            self.progress.pending.fetch_sub(1, Ordering::AcqRel);
        }
        result
    }

    /// Queue a graceful disconnect behind the closes. The old driver
    /// drains independently for up to a second once it sees the barrier.
    /// Dropping the join handle lets the new broker serve immediately.
    pub fn leave_broker(mut self) {
        if self.queue_disconnect(Duration::from_secs(1)) {
            self.driver.take();
        }
    }

    /// Keep the process waiting for the writer through the last close.
    /// A stalled socket cannot hold up shutdown past the deadline.
    pub fn disconnect_by(mut self, deadline: Instant) {
        if self.queue_disconnect(deadline.saturating_duration_since(Instant::now())) {
            let left = deadline.saturating_duration_since(Instant::now());
            if !matches!(
                self.finished.recv_timeout(left),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                self.driver.take();
            }
        }
    }

    fn queue_disconnect(&self, within: Duration) -> bool {
        self.waiting.stop();
        self.client
            .try_disconnect_with_properties_timeout(
                DisconnectReasonCode::DisconnectWithWillMessage,
                DisconnectProperties {
                    session_expiry_interval: None,
                    reason_string: None,
                    user_properties: Vec::new(),
                    server_reference: None,
                },
                within,
            )
            .is_ok()
    }

    /// Disconnects on purpose, asking the broker to publish the will, so
    /// that the other devices learn at once that this one went away.
    pub fn disconnect(mut self) {
        self.waiting.stop();
        let _ = self.client.disconnect_with_properties(
            DisconnectReasonCode::DisconnectWithWillMessage,
            DisconnectProperties {
                session_expiry_interval: None,
                reason_string: None,
                user_properties: Vec::new(),
                server_reference: None,
            },
        );
        if let Some(driver) = self.driver.take() {
            let _ = driver.join();
        }
    }

    fn stop(mut self) {
        self.waiting.stop();
        let _ = self.client.disconnect_now();
        if let Some(driver) = self.driver.take() {
            let _ = driver.join();
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.waiting.stop();
        if self.driver.is_some() {
            let _ = self.client.try_disconnect_now_with_properties(
                DisconnectReasonCode::DisconnectWithWillMessage,
                DisconnectProperties {
                    session_expiry_interval: None,
                    reason_string: None,
                    user_properties: Vec::new(),
                    server_reference: None,
                },
            );
        }
    }
}

fn end(
    ready: &mut Option<mpsc::Sender<Result<(), ConnectError>>>,
    heard: &mpsc::Sender<Heard>,
    ending: Ending,
) {
    match ready.take() {
        Some(ready) => {
            let error = match ending {
                Ending::NotAuthorized => ConnectError::NotAuthorized,
                Ending::Dropped(why) => ConnectError::Network(why),
                Ending::TakenOver => ConnectError::Network("taken over".into()),
                Ending::Disconnected => ConnectError::Network("disconnected".into()),
            };
            let _ = ready.send(Err(error));
        }
        None => {
            let _ = heard.send(Heard::Ended(ending));
        }
    }
}

fn ending_of(error: &ConnectionError) -> Ending {
    match error {
        ConnectionError::ConnectionRefused(
            ConnectReturnCode::NotAuthorized | ConnectReturnCode::BadUserNamePassword,
        ) => Ending::NotAuthorized,
        ConnectionError::ConnectionRefused(code) => Ending::Dropped(format!("{code:?}")),
        ConnectionError::RequestsDone => Ending::Disconnected,
        ConnectionError::MqttState(rumqttc::StateError::ConnectionAborted) => Ending::Disconnected,
        ConnectionError::MqttState(rumqttc::StateError::ServerDisconnect {
            reason_code, ..
        }) => ending_of_disconnect(*reason_code),
        other => Ending::Dropped(other.to_string()),
    }
}

/// The ending a broker's DISCONNECT names. The client reports one as an
/// error from the event loop, before the packet's own event.
fn ending_of_disconnect(code: DisconnectReasonCode) -> Ending {
    match code {
        DisconnectReasonCode::NotAuthorized => Ending::NotAuthorized,
        DisconnectReasonCode::SessionTakenOver => Ending::TakenOver,
        other => Ending::Dropped(format!("{other:?}")),
    }
}

pub(super) fn mqtt_options(options: &ConnectOptions) -> Result<MqttOptions, ConnectError> {
    let id = options.device.to_string();
    let mut mqtt = match options.carrier {
        Carrier::Tls => {
            let mut mqtt = MqttOptions::new(id, Broker::tcp(options.host.clone(), options.port));
            mqtt.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(
                tls_config(&[ALPN.as_bytes()])?,
            )));
            mqtt
        }
        Carrier::WebSocket => MqttOptions::websocket_with_tls_config(
            id,
            format!(
                "wss://{}:{}{}",
                options.host, options.port, options.websocket_path
            ),
            TlsConfiguration::Rustls(tls_config(&[])?),
        )
        .map_err(|error| ConnectError::Network(error.to_string()))?,
        #[cfg(any(test, feature = "test-support"))]
        Carrier::PlainTcp => MqttOptions::new(id, Broker::tcp(options.host.clone(), options.port)),
        #[cfg(any(test, feature = "test-support"))]
        Carrier::PlainWebSocket => MqttOptions::new(
            id,
            Broker::websocket(format!(
                "ws://{}:{}{}",
                options.host, options.port, options.websocket_path
            ))
            .map_err(|error| ConnectError::Network(error.to_string()))?,
        ),
    };
    mqtt.set_outgoing_inflight_upper_limit(OUTGOING_INFLIGHT);
    Ok(mqtt)
}

/// TLS 1.3 with ring, checked against the operating system's trust store,
/// offering `alpn`.
fn tls_config(alpn: &[&[u8]]) -> Result<Arc<rustls::ClientConfig>, ConnectError> {
    use rustls_platform_verifier::BuilderVerifierExt;

    // rustls marks ring's provider deprecated because ring has no
    // post-quantum key exchange. The core reaches the account API through
    // the same provider, and what the relay carries in a session is sealed
    // with X-Wing inside the TLS.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .and_then(|builder| builder.with_platform_verifier())
        .map_err(|error| ConnectError::Network(error.to_string()))?
        .with_no_client_auth();
    config.alpn_protocols = alpn.iter().map(|protocol| protocol.to_vec()).collect();
    Ok(Arc::new(config))
}

#[cfg(test)]
mod waiting_tests {
    use super::*;

    #[test]
    fn shutdown_unblocks_a_full_queue_without_waiting_for_its_reader() {
        let waiting = Waiting::new(1, 16);
        let held = waiting.take(vec![0; 8]).unwrap();
        let (done, ended) = mpsc::channel();
        let queued = Arc::clone(&waiting);
        let worker = thread::spawn(move || {
            done.send(queued.wait_for(vec![0; 8]).is_none()).unwrap();
        });
        let until = Instant::now() + Duration::from_secs(30);
        while !waiting.paused.load(Ordering::Acquire) {
            assert!(
                Instant::now() < until,
                "producer paused at the receive bound"
            );
            thread::yield_now();
        }
        waiting.stop();
        assert!(ended.recv_timeout(Duration::from_secs(30)).unwrap());
        worker.join().unwrap();
        drop(held);
        assert_eq!(waiting.frames.load(Ordering::Acquire), 0);
        assert_eq!(waiting.bytes.load(Ordering::Acquire), 0);
    }
}
