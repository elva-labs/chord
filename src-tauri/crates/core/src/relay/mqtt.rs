//! A device's connection to the relay: MQTT 5 on TLS 1.3 with the ALPN
//! protocol `mqtt` on port 443, or MQTT 5 over WebSockets on the same port
//! where a network does not pass ALPN. The connection starts clean and
//! keeps nothing on the broker, subscribes to the frames sent to this
//! device and to every device of the account, and leaves its `gone` as its
//! will. It does not reconnect by itself: a dropped connection ends it, and
//! the caller connects again with its backoff and a token fit to connect
//! with.

use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use rumqttc::{
    Broker, Client, ConnectReturnCode, ConnectionError, DisconnectProperties, DisconnectReasonCode,
    Event, LastWill, MqttOptions, Packet, PublishOptions, QoS, SubscribeReasonCode,
    TlsConfiguration, Transport,
};

use crate::account_crypto::wire::{
    all_filter, device_filter, FrameHeader, FrameKind, Id, Topic, ALPN, KEEP_ALIVE_SECONDS,
    MAX_FRAME_BYTES, NO_SESSION,
};

/// How a connection reaches the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carrier {
    /// MQTT on TLS 1.3 with the ALPN protocol `mqtt`.
    Tls,
    /// MQTT over WebSockets on TLS 1.3, at the relay's WebSocket path.
    WebSocket,
    /// MQTT on plain TCP, for a broker in a test.
    #[cfg(test)]
    PlainTcp,
    /// MQTT over WebSockets on plain TCP, for a broker in a test.
    #[cfg(test)]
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
    /// The access token, the MQTT password.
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// A frame, with the topic it came on.
    Frame { topic: Topic, frame: Vec<u8> },
    /// The connection ended; nothing is heard after.
    Ended(Ending),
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
    client: Client,
    account: Id,
    device: Id,
    heard: mpsc::Receiver<Heard>,
    driver: Option<thread::JoinHandle<()>>,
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
            .set_last_will(LastWill::new(
                will_topic.to_string(),
                gone_frame(options.connection),
                QoS::AtLeastOnce,
                false,
                None,
            ));
        let (client, mut connection) = Client::builder(mqtt).capacity(64).build();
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
        let driver = thread::Builder::new()
            .name("relay-mqtt".into())
            .spawn(move || {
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
                            let frame = publish.payload.to_vec();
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
            client,
            account,
            device,
            heard: heard_rx,
            driver: Some(driver),
        };
        match outcome {
            Ok(()) => Ok(connection),
            Err(error) => {
                connection.stop();
                Err(error)
            }
        }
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
        self.client
            .publish(
                topic.to_string(),
                frame,
                PublishOptions::new(qos(header.kind)),
            )
            .map_err(|error| ConnectError::Network(error.to_string()))
    }

    /// Disconnects on purpose, asking the broker to publish the will, so
    /// that the other devices learn at once that this one went away.
    pub fn disconnect(mut self) {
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
        let _ = self.client.disconnect_now();
        if let Some(driver) = self.driver.take() {
            let _ = driver.join();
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

fn mqtt_options(options: &ConnectOptions) -> Result<MqttOptions, ConnectError> {
    let id = options.device.to_string();
    let mqtt = match options.carrier {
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
        #[cfg(test)]
        Carrier::PlainTcp => MqttOptions::new(id, Broker::tcp(options.host.clone(), options.port)),
        #[cfg(test)]
        Carrier::PlainWebSocket => MqttOptions::new(
            id,
            Broker::websocket(format!(
                "ws://{}:{}{}",
                options.host, options.port, options.websocket_path
            ))
            .map_err(|error| ConnectError::Network(error.to_string()))?,
        ),
    };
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
