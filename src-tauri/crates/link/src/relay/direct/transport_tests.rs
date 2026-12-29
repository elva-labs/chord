use super::super::{messages, Endpoint, Link, Listening, Message, LIFETIME};
use super::*;
use crate::account_crypto::relay::SessionEnds;
use crate::account_crypto::wire::{
    Fixed, FrameHeader, FrameKind, FRAME_HEADER_BYTES, MAX_FRAME_BYTES,
};
use crate::relay::direct::addresses::Address;
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
const ENDS: SessionEnds = SessionEnds {
    account: Fixed([1; 16]),
    client: Fixed([2; 16]),
    host: Fixed([3; 16]),
    session: Fixed([4; 16]),
};

fn local() -> TcpSocket {
    let binding = Binding {
        interface: 1,
        address: Address {
            ip: LOCAL,
            prefix: 24,
        },
    };
    bound(binding, |_, _| Some(())).unwrap()
}

fn host(endpoint: &mut Endpoint, phone: Ipv4Addr) -> Listening {
    let (send_offer, offer) = oneshot::channel();
    let (send, counts) = oneshot::channel();
    let ready = endpoint
        .start(
            ENDS,
            [1; 16],
            Instant::now() + LIFETIME,
            move |attempt| async move {
                let report = Report {
                    counts: Counts::default(),
                    send: Some(send),
                };
                listen(&attempt, local(), phone, send_offer, report).await
            },
        )
        .unwrap();
    Listening {
        offer,
        counts,
        ready,
    }
}

fn connect(endpoint: &mut Endpoint, offer: Record) -> oneshot::Receiver<Link> {
    endpoint
        .start(
            ENDS,
            [1; 16],
            Instant::now() + LIFETIME,
            move |attempt| async move { dial(&attempt, local(), offer).await },
        )
        .unwrap()
}

fn copy_offer(offer: &Record) -> Record {
    let Record::Offer {
        address,
        ask_id,
        link_id,
        secret,
        public_key,
        seconds,
    } = offer
    else {
        unreachable!()
    };
    Record::Offer {
        address: *address,
        ask_id: *ask_id,
        link_id: *link_id,
        secret: secret.clone(),
        public_key: *public_key,
        seconds: *seconds,
    }
}

fn destination(offer: &Record) -> SocketAddrV4 {
    let Record::Offer { address, .. } = offer else {
        unreachable!()
    };
    *address
}

async fn peer(offer: &Record) -> Stream {
    let Record::Offer {
        public_key,
        address,
        ..
    } = offer
    else {
        unreachable!()
    };
    let stream = local().connect((*address).into()).await.unwrap();
    let name = rustls::pki_types::ServerName::IpAddress(LOCAL.into());
    tls::phone(public_key)
        .unwrap()
        .connect(name, socket_io(stream, u64::MAX))
        .await
        .unwrap()
        .into()
}

async fn prove(stream: &mut Stream, offer: &Record) {
    let Record::Offer {
        link_id, secret, ..
    } = offer
    else {
        unreachable!()
    };
    stream.write_all(&[0, 0, 0, 49, 1]).await.unwrap();
    stream.write_all(&proof(link_id, secret)[..]).await.unwrap();
    stream.flush().await.unwrap();
}

async fn transfer(sender: &Link, recipient: &mut Link, message: Message) {
    let (done, flushed) = oneshot::channel();
    assert!(sender.writer.send((message.clone(), done)).await.is_ok());
    flushed.await.unwrap();
    assert!(recipient.reader.recv().await == Some(message));
}

#[tokio::test]
async fn only_the_pinned_key_and_right_proof_reach_the_largest_frame() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let offer = listening.offer.await.unwrap();
    let mut wrong = copy_offer(&offer);
    if let Record::Offer { public_key, .. } = &mut wrong {
        *public_key = tls::listener().unwrap().1;
    }
    assert!(connect(&mut Endpoint::default(), wrong).await.is_err());
    for id in [false, true] {
        let mut wrong = copy_offer(&offer);
        if let Record::Offer {
            link_id, secret, ..
        } = &mut wrong
        {
            if id {
                link_id[0] ^= 1
            } else {
                secret[31] ^= 1
            }
        }
        assert!(connect(&mut Endpoint::default(), wrong).await.is_err());
    }

    let mut phone = Endpoint::default();
    let mut client = connect(&mut phone, offer).await.unwrap();
    let mut server = listening.ready.await.unwrap();
    let counts = listening.counts.await.unwrap();
    assert!(counts.ready && counts.spent && counts.accepted == 4);
    let frame = FrameHeader {
        kind: FrameKind::Data,
        counter: 1,
        session: ENDS.session,
    }
    .frame(&vec![42; MAX_FRAME_BYTES - FRAME_HEADER_BYTES])
    .unwrap();
    transfer(&client, &mut server, Message::Frame(frame)).await;
    transfer(&server, &mut client, Message::Ping(7)).await;
    transfer(&client, &mut server, Message::Pong(7)).await;
    transfer(&client, &mut server, Message::Finish).await;
    transfer(&server, &mut client, Message::Finish).await;
    let (done, ack) = oneshot::channel();
    assert!(client.writer.send((Message::Ping(1), done)).await.is_ok());
    assert!(ack.await.is_err());
    assert!(server.reader.recv().await.is_none());
}

#[tokio::test]
async fn two_authenticated_dials_can_spend_the_proof_only_once() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let offer = listening.offer.await.unwrap();
    let (mut a, mut b) = tokio::join!(peer(&offer), peer(&offer));
    let bytes = |offer: &Record| {
        let Record::Offer {
            link_id, secret, ..
        } = offer
        else {
            unreachable!()
        };
        proof(link_id, secret)
    };
    let (first, second) = tokio::join!(
        messages::phone_ready(&mut a, bytes(&offer)),
        messages::phone_ready(&mut b, bytes(&offer)),
    );
    assert_ne!(first.is_some(), second.is_some());
    let _link = listening.ready.await.unwrap();
    let counts = listening.counts.await.unwrap();
    assert!(counts.ready && counts.accepted == 2);
    assert!(connect(&mut Endpoint::default(), offer).await.is_err());
}

#[tokio::test]
async fn a_network_change_or_lost_reply_after_spending_cannot_reopen_the_offer() {
    for cancel in [false, true] {
        let mut mac = Endpoint::default();
        let listening = host(&mut mac, LOCAL);
        let offer = listening.offer.await.unwrap();
        let mut stream = peer(&offer).await;
        prove(&mut stream, &offer).await;
        let mut ready = [0; 5];
        stream.read_exact(&mut ready).await.unwrap();
        assert_eq!(ready, [0, 0, 0, 1, 2]);
        if cancel {
            mac.cancel();
            let _ = stream.write_all(&ready).await;
            let _ = stream.flush().await;
        }
        drop(stream);
        assert!(listening.ready.await.is_err());
        let counts = listening.counts.await.unwrap();
        assert!(counts.spent && !counts.ready);
        assert!(connect(&mut Endpoint::default(), offer).await.is_err());
    }
}

#[tokio::test]
async fn wrong_source_is_rejected_before_tls_and_sixteen_exhaust_the_port() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, Ipv4Addr::new(127, 0, 0, 2));
    let address = destination(&listening.offer.await.unwrap());
    assert!(address.ip().is_loopback());
    assert!(!endpoints(
        SocketAddrV4::new(LOCAL, 1024).into(),
        address.into(),
        LOCAL,
        SocketAddrV4::new(LOCAL, 0).into()
    ));
    for _ in 0..16 {
        let mut stream = local().connect(address.into()).await.unwrap();
        assert!(!matches!(stream.read(&mut [0]).await, Ok(1)));
    }
    assert!(listening.ready.await.is_err());
    let counts = listening.counts.await.unwrap();
    assert_eq!((counts.accepted, counts.wrong_endpoint), (16, 16));
    assert!(local().connect(address.into()).await.is_err());
}

#[tokio::test]
async fn four_silent_tls_peers_leave_room_when_one_disconnects() {
    let mut mac = Endpoint::default();
    let listening = host(&mut mac, LOCAL);
    let offer = listening.offer.await.unwrap();
    let mut peers = Vec::new();
    for _ in 0..4 {
        peers.push(peer(&offer).await);
    }
    let mut phone = Endpoint::default();
    let connecting = connect(&mut phone, offer);
    drop(peers.pop());
    let _phone = connecting.await.unwrap();
    let _mac = listening.ready.await.unwrap();
    let counts = listening.counts.await.unwrap();
    assert_eq!(counts.accepted, 5);
    assert_eq!(counts.peak_pending, 4);
}

#[tokio::test]
async fn one_budget_counts_tls_bytes_and_stops_an_unfinished_record() {
    let listener = local().listen(1).unwrap();
    let client = local()
        .connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (server, _) = listener.accept().await.unwrap();
    let mut raw = socket_io(server, BEFORE_PROOF);
    let mut client = client;
    client.write_all(&[0; 8193]).await.unwrap();
    let mut bytes = vec![];
    raw.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes.len(), 8192);
    raw.reader_mut().set_limit(u64::MAX);
    assert_eq!(raw.read_u8().await.unwrap(), 0);
}

#[tokio::test]
async fn slow_and_silent_peers_have_one_deadline_from_accept() {
    for start in [false, true] {
        let listener = local().listen(1).unwrap();
        let mut client = local()
            .connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        if start {
            client.write_all(&[22, 3, 1, 0, 80]).await.unwrap();
        }
        let (acceptor, _) = tls::listener().unwrap();
        tokio::time::pause();
        let until = Instant::now() + PROVE;
        let result = candidate(acceptor, server, until).await;
        assert!(result.is_none() && Instant::now() >= until);
        tokio::time::resume();
    }
}

#[tokio::test(start_paused = true)]
async fn expiry_closes_the_listener_without_a_dial() {
    let (_cancel, stop) = watch::channel(false);
    let until = Instant::now() + LIFETIME;
    let attempt = Attempt {
        ask_id: [0; 16],
        until,
        cancel: stop,
    };
    let (send_offer, offer) = oneshot::channel();
    let report = Report {
        counts: Counts::default(),
        send: None,
    };
    let task = tokio::spawn(async move {
        timeout_at(until, listen(&attempt, local(), LOCAL, send_offer, report)).await
    });
    let address = destination(&offer.await.unwrap());
    tokio::time::advance(LIFETIME).await;
    assert!(task.await.unwrap().is_err());
    tokio::time::resume();
    assert!(local().connect(address.into()).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn the_right_proof_must_be_current_unspent_and_on_time() {
    let (change, cancel) = watch::channel(false);
    let attempt = Attempt {
        ask_id: [1; 16],
        until: Instant::now() + LIFETIME,
        cancel,
    };
    let until = Instant::now() + PROVE;
    let bytes = proof(&[1; 16], &[2; 32]);
    let mut counts = Counts::default();
    assert_eq!(counts.spend(&attempt, until, &bytes, &bytes), Some(true));
    assert_eq!(counts.spend(&attempt, until, &bytes, &bytes), None);
    let mut late = Counts::default();
    tokio::time::advance(PROVE).await;
    assert_eq!(late.spend(&attempt, until, &bytes, &bytes), None);
    change.send_replace(true);
    assert_eq!(late.spend(&attempt, attempt.until, &bytes, &bytes), None);
    assert!(!late.spent);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_mac_socket_is_scoped_to_loopback_and_a_specific_address() {
    use std::os::fd::AsRawFd;
    // SAFETY: the name is a NUL-terminated static string.
    let index = unsafe { libc::if_nametoindex(c"lo0".as_ptr()) };
    let binding = Binding {
        interface: index,
        address: Address {
            ip: LOCAL,
            prefix: 24,
        },
    };
    let listener = bound(binding, bind_interface).unwrap().listen(1).unwrap();
    let mut actual = 0u32;
    let mut size = std::mem::size_of::<u32>() as libc::socklen_t;
    // SAFETY: actual is writable for size bytes and the listener owns the descriptor.
    let result = unsafe {
        libc::getsockopt(
            listener.as_raw_fd(),
            libc::IPPROTO_IP,
            libc::IP_BOUND_IF,
            std::ptr::from_mut(&mut actual).cast(),
            &mut size,
        )
    };
    assert_eq!(result, 0);
    assert_eq!(actual, index);
    assert!(listener.local_addr().unwrap().ip() == LOCAL);
}

#[tokio::test(start_paused = true)]
async fn only_a_current_ask_can_reach_the_network_binder_once() {
    use crate::relay::direct::addresses::{Interface, Medium};

    let interfaces = [Interface {
        index: 7,
        medium: Medium::Wifi,
        tunnel: false,
        point_to_point: false,
        addresses: &[Address {
            ip: Ipv4Addr::new(192, 168, 1, 7),
            prefix: 24,
        }],
    }];
    let mut endpoint = Endpoint::default();
    let offer = |ask_id| Record::Offer {
        ask_id,
        address: SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 8), 50000),
        link_id: [0; 16],
        secret: Box::new(Zeroizing::new([0; 32])),
        public_key: [0; 32],
        seconds: MAX_SECONDS,
    };
    let Record::Ask { ask_id, .. } = endpoint.ask(ENDS, &interfaces, 7).unwrap() else {
        unreachable!()
    };
    let mut stale = ask_id;
    stale[0] ^= 1;
    assert!(endpoint
        .dial(ENDS, &interfaces, 7, offer(stale), |_, _| unreachable!())
        .is_none());
    let (bound, called) = oneshot::channel();
    let ready = endpoint
        .dial(ENDS, &interfaces, 7, offer(ask_id), move |_, index| {
            bound.send(index).unwrap();
            None
        })
        .unwrap();
    assert_eq!(called.await.unwrap(), 7);
    assert!(ready.await.is_err());
    assert!(endpoint
        .dial(ENDS, &interfaces, 7, offer(ask_id), |_, _| unreachable!())
        .is_none());

    let mut other = Endpoint::default();
    let Record::Ask { ask_id, .. } = other.ask(ENDS, &interfaces, 7).unwrap() else {
        unreachable!()
    };
    tokio::time::advance(LIFETIME).await;
    assert!(other
        .dial(ENDS, &interfaces, 7, offer(ask_id), |_, _| unreachable!())
        .is_none());
}
