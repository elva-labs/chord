use super::*;
use crate::relay::direct::addresses::{Interface, Medium};
use tokio::time::{advance, timeout};

fn ask() -> Record {
    Record::Ask {
        ask_id: [3; 16],
        address: LOCAL,
    }
}

fn networks() -> [Interface<'static>; 1] {
    const HOST: Address = Address {
        ip: Ipv4Addr::new(192, 168, 1, 7),
        prefix: 24,
    };
    [Interface {
        index: 7,
        medium: Medium::Wifi,
        tunnel: false,
        point_to_point: false,
        addresses: &[HOST],
    }]
}

fn offer(ask_id: [u8; 16], peer: Ipv4Addr) -> Record {
    Record::Offer {
        ask_id,
        address: SocketAddrV4::new(peer, 50000),
        link_id: [0; 16],
        secret: Box::new(Zeroizing::new([0; 32])),
        public_key: [0; 32],
        seconds: 15,
    }
}

#[tokio::test]
async fn the_offer_must_match_the_session_and_network() {
    let interfaces = networks();
    let mut phone = Endpoint::default();
    let Record::Ask { ask_id, .. } = phone.ask(ENDS, &interfaces, 7).unwrap() else {
        unreachable!()
    };
    let other = SessionEnds {
        session: Fixed([8; 16]),
        ..ENDS
    };
    assert!(phone
        .dial(
            other,
            &interfaces,
            7,
            offer(ask_id, Ipv4Addr::new(192, 168, 1, 8)),
            |_, _| None
        )
        .is_none());
    assert!(phone.ask.is_some());
    assert!(phone
        .dial(
            ENDS,
            &interfaces,
            7,
            offer(ask_id, Ipv4Addr::new(192, 168, 2, 8)),
            |_, _| None
        )
        .is_none());
}

#[tokio::test(start_paused = true)]
async fn the_mac_keeps_the_ten_second_limit_across_cancel() {
    let mut mac = Endpoint::default();
    let first = host(&mut mac, LOCAL);
    first.offer.await.unwrap();
    mac.cancel();
    advance(Duration::from_millis(9999)).await;
    assert!(mac.listen(ENDS, &[], ask()).is_none());
    advance(Duration::from_millis(1)).await;
    mac.listen(ENDS, &[], ask()).unwrap().offer.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_active_listener_refuses_a_second_ask_even_after_ten_seconds() {
    let mut mac = Endpoint::default();
    let first = host(&mut mac, LOCAL);
    first.offer.await.unwrap();
    advance(Duration::from_secs(10)).await;
    assert!(mac.listen(ENDS, &[], ask()).is_none());
    assert!(mac.ask(ENDS, &networks(), 7).is_none());
}

#[tokio::test]
async fn cancel_accepts_an_immediate_ask_and_replacement_before_teardown() {
    let mut mac = Endpoint::default();
    let (started, listening) = oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let old = mac
        .start(
            ENDS,
            [1; 16],
            Instant::now() + Duration::from_secs(15),
            move |_| async move {
                let listener = open(local()).unwrap();
                started.send(listener.local_addr().unwrap()).unwrap();
                // Hold the listener until the owner has requested the next worker.
                wait.recv_timeout(Duration::from_secs(30)).unwrap();
                drop(listener);
                None
            },
        )
        .unwrap();
    let old_port = listening.await.unwrap();
    mac.cancel();
    assert!(mac.ask(ENDS, &networks(), 7).is_some());
    let replacement = host(&mut mac, LOCAL);
    assert_eq!(mac.sockets.available_permits(), 0);
    release.send(()).unwrap();
    let next = replacement.offer.await.unwrap();
    assert!(old.take().await.is_none());
    if old_port != destination(&next).into() {
        assert!(local().connect(old_port).await.is_err());
    }
}

async fn queued(condition: impl Fn() -> bool) {
    timeout(Duration::from_secs(30), async {
        let mut poll = tokio::time::interval(Duration::from_millis(5));
        while !condition() {
            poll.tick().await;
        }
    })
    .await
    .expect("the worker did not queue the result");
}

async fn ping(client: &Link) {
    let (done, flushed) = oneshot::channel();
    assert!(client.writer.send((Message::Ping(7), done)).await.is_ok());
    flushed.await.unwrap();
}

#[tokio::test]
async fn cancel_discards_a_link_already_waiting_for_its_owner() {
    let mut mac = Endpoint::default();
    let mut phone = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let client = connect(&mut phone, listening.offer.await.unwrap())
        .take()
        .await
        .unwrap();
    ping(&client).await;
    queued(|| !listening.ready.result.is_empty()).await;
    mac.cancel();
    assert!(listening.ready.take().await.is_none());
}

#[tokio::test]
async fn cancel_discards_an_unread_message_and_closes_the_established_socket() {
    let mut mac = Endpoint::default();
    let mut phone = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let mut client = connect(&mut phone, listening.offer.await.unwrap())
        .take()
        .await
        .unwrap();
    let mut link = listening.ready.take().await.unwrap();
    ping(&client).await;
    queued(|| !link.reader.incoming.is_empty()).await;
    mac.cancel();
    assert!(link.reader.recv().await.is_none());
    assert!(timeout(Duration::from_secs(30), client.reader.recv())
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn cancel_closes_the_listener_and_a_peer_waiting_for_proof() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let offer = listening.offer.await.unwrap();
    let mut stream = peer(&offer).await;
    let stop = mac.cancel.as_ref().unwrap().clone();
    mac.cancel();
    assert!(*stop.borrow());
    assert!(listening.ready.take().await.is_none());
    assert!(!listening.counts.await.unwrap().spent);
    assert!(local().connect(destination(&offer).into()).await.is_err());
    assert!(stream.read_u8().await.is_err());
}

#[tokio::test]
async fn dropping_the_endpoint_or_ready_closes_the_port() {
    for owner in [true, false] {
        let mut mac = Endpoint::default();
        let listening = host(&mut mac, LOCAL);
        let offer = listening.offer.await.unwrap();
        // Keep the worker's stop sender alive to distinguish explicit
        // cancellation from losing the last sender.
        let stop = mac.cancel.as_ref().unwrap().clone();
        if owner {
            drop(mac);
            assert!(*stop.borrow());
        } else {
            drop(listening.ready);
        }
        let counts = timeout(Duration::from_secs(10), listening.counts)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(counts.accepted, 0);
        assert!(local().connect(destination(&offer).into()).await.is_err());
    }
}

#[tokio::test]
async fn cancel_at_handshake_completion_prevents_publication() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let offer = listening.offer.await.unwrap();
    let mut phone = Endpoint::default();
    let (send, receive) = oneshot::channel::<watch::Sender<bool>>();
    let ready = phone
        .start(
            ENDS,
            [1; 16],
            Instant::now() + Duration::from_secs(15),
            move |attempt| async move {
                let stop = receive.await.unwrap();
                let connected = dial(&attempt, local(), offer).await.unwrap();
                // The select has already polled cancellation in this turn.
                stop.send_replace(true);
                Some(connected)
            },
        )
        .unwrap();
    send.send(phone.cancel.as_ref().unwrap().clone()).unwrap();
    let _server = listening.ready.take().await.unwrap();
    assert!(ready.result.await.is_err());
}

#[tokio::test]
async fn interface_zero_or_a_failed_binder_cannot_open_a_socket() {
    let mut binding = Binding {
        interface: 0,
        address: Address {
            ip: LOCAL,
            prefix: 24,
        },
    };
    assert!(bound(binding, |_, _| Some(())).is_none());
    binding.interface = 1;
    assert!(bound(binding, |_, _| None).is_none());
}

#[tokio::test]
async fn a_peer_cannot_send_another_message_after_finish() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let offer = listening.offer.await.unwrap();
    let mut stream = peer(&offer).await;
    let Record::Offer {
        link_id, secret, ..
    } = offer
    else {
        unreachable!()
    };
    messages::phone_ready(&mut stream, proof(&link_id, &secret))
        .await
        .unwrap();
    let mut server = listening.ready.take().await.unwrap();
    messages::send(&mut stream, ENDS.session, &Message::Finish)
        .await
        .unwrap();
    assert!(server.reader.recv().await == Some(Message::Finish));
    messages::send(&mut stream, ENDS.session, &Message::Ping(8))
        .await
        .unwrap();
    assert!(server.reader.recv().await.is_none());
}

#[tokio::test]
async fn a_client_sending_a_server_name_cannot_spend_the_proof() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let offer = listening.offer.await.unwrap();
    let Record::Offer {
        address,
        public_key,
        link_id,
        secret,
        ..
    } = offer
    else {
        unreachable!()
    };
    let mut config = (**tls::phone(&public_key).unwrap().config()).clone();
    config.enable_sni = true;
    let client = rumqttc::tokio_rustls::TlsConnector::from(std::sync::Arc::new(config));
    let tcp = local().connect(address.into()).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("test.invalid").unwrap();
    let mut stream = client.connect(name, tcp).await.unwrap();
    assert!(messages::phone_ready(&mut stream, proof(&link_id, &secret))
        .await
        .is_none());
    mac.cancel();
    assert!(!listening.counts.await.unwrap().spent);
}
