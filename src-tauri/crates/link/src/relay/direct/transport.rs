//! One socket per dial, one ephemeral listener per offer. All socket and
//! TLS work runs on the endpoint's worker.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use rumqttc::tokio_rustls::{TlsAcceptor, TlsStream};
use subtle::ConstantTimeEq;
use tokio::io::{join, AsyncReadExt, Join, Take};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::{timeout_at, Instant};
use zeroize::Zeroizing;

use super::addresses::Binding;
use super::messages::{mac_ready, phone_ready, proof, read_proof, Proof};
use super::records::{Record, MAX_SECONDS};
use super::{tls, Attempt, Direct};

const CONNECTIONS: u8 = 16;
const PARALLEL: usize = 4;
const BEFORE_PROOF: u64 = 8192;
const PROVE: Duration = Duration::from_secs(3);

pub(super) type Stream = TlsStream<Join<Take<OwnedReadHalf>, OwnedWriteHalf>>;

fn socket_io(stream: TcpStream, limit: u64) -> Join<Take<OwnedReadHalf>, OwnedWriteHalf> {
    let (reader, writer) = stream.into_split();
    join(reader.take(limit), writer)
}

#[cfg(target_os = "macos")]
pub(super) fn bind_interface(socket: &TcpSocket, interface: u32) -> Option<()> {
    use std::os::fd::AsRawFd;

    // SAFETY: the descriptor belongs to this socket and the option value
    // is a live Darwin interface index of exactly the supplied size.
    let result = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::IPPROTO_IP,
            libc::IP_BOUND_IF,
            std::ptr::from_ref(&interface).cast(),
            std::mem::size_of::<u32>() as libc::socklen_t,
        )
    };
    (result == 0).then_some(())
}

pub(super) fn bound(
    binding: Binding,
    bind_interface: impl FnOnce(&TcpSocket, u32) -> Option<()>,
) -> Option<TcpSocket> {
    let ip = binding.address.ip;
    if binding.interface == 0 || ip.is_unspecified() {
        return None;
    }
    let socket = TcpSocket::new_v4().ok()?;
    bind_interface(&socket, binding.interface)?;
    socket.bind(SocketAddrV4::new(ip, 0).into()).ok()?;
    (socket.local_addr().ok()?.ip() == ip).then_some(socket)
}

pub(super) async fn dial(attempt: &Attempt, socket: TcpSocket, offer: Record) -> Option<Stream> {
    let Record::Offer {
        address,
        link_id,
        secret,
        public_key,
        ..
    } = offer
    else {
        return None;
    };
    #[cfg(any(test, feature = "test-support"))]
    if let Some(test) = &attempt.testing {
        test.sockets
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    let local = socket.local_addr().ok()?;
    let connector = tls::phone(&public_key)?;
    attempt.current()?;
    let stream = socket
        .connect(address.into())
        .await
        .map_err(|_| attempt.note(Direct::Connect))
        .ok()?;
    if stream.local_addr().ok()? != local || stream.peer_addr().ok()? != address.into() {
        return None;
    }
    let name = rustls::pki_types::ServerName::IpAddress((*address.ip()).into());
    let mut stream = connector
        .connect(name, socket_io(stream, u64::MAX))
        .await
        .map_err(|_| attempt.note(Direct::Tls))
        .ok()?;
    attempt.current()?;
    let bytes = proof(&link_id, &secret);
    drop(secret);
    #[cfg(any(test, feature = "test-support"))]
    if let Some(test) = &attempt.testing {
        use std::sync::atomic::Ordering::SeqCst;
        test.dialled.store(true, SeqCst);
        while test.hold_dial.load(SeqCst) {
            test.wake.notified().await;
        }
    }
    phone_ready(&mut stream, bytes).await.or_else(|| {
        attempt.note(Direct::Proof);
        None
    })?;
    attempt.current()?;
    Some(stream.into())
}

/// The only diagnostics from an offer. No peer or offer identifiers.
#[derive(Default, Debug)]
pub struct Counts {
    pub accepted: u8,
    pub wrong_endpoint: u8,
    pub peak_pending: u8,
    pub spent: bool,
    pub ready: bool,
}

impl Counts {
    // Only the accept loop holds the expected proof. A mismatch drops
    // that connection. A stale or spent proof ends the whole attempt.
    fn spend(
        &mut self,
        attempt: &Attempt,
        until: Instant,
        expected: &[u8; 48],
        received: &[u8; 48],
    ) -> Option<bool> {
        if !bool::from(expected.ct_eq(received)) {
            return Some(false);
        }
        let cancelled = attempt.cancel.borrow();
        if *cancelled || self.spent || Instant::now() >= until.min(attempt.until) {
            return None;
        }
        if let Some(lease) = &attempt.lease {
            lease.admit(|_| self.spent = true)?;
        } else {
            self.spent = true;
        }
        Some(true)
    }
}

pub(super) struct Report {
    pub counts: Counts,
    pub send: Option<oneshot::Sender<Counts>>,
}

impl Drop for Report {
    fn drop(&mut self) {
        if let Some(send) = self.send.take() {
            if let Err(counts) = send.send(std::mem::take(&mut self.counts)) {
                eprintln!("chord-relay: direct offer {counts:?}");
            }
        }
    }
}

pub(super) fn open(socket: TcpSocket) -> Option<TcpListener> {
    socket.listen(PARALLEL as u32).ok()
}

pub(super) trait Port {
    fn address(&self) -> Option<SocketAddr>;
    async fn next(&mut self) -> Option<(TcpStream, SocketAddr)>;
}

impl Port for TcpListener {
    fn address(&self) -> Option<SocketAddr> {
        self.local_addr().ok()
    }

    async fn next(&mut self) -> Option<(TcpStream, SocketAddr)> {
        self.accept().await.ok()
    }
}

pub(super) async fn listen(
    attempt: &Attempt,
    listener: impl Port,
    phone: Ipv4Addr,
    offer: oneshot::Sender<Record>,
    mut report: Report,
) -> Option<Stream> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(test) = &attempt.testing {
        test.sockets
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    let SocketAddr::V4(address) = listener.address()? else {
        return None;
    };
    if address.port() < 1024 {
        return None;
    }
    let (acceptor, public_key) = tls::listener().or_else(|| {
        attempt.note(Direct::Tls);
        None
    })?;
    let mut link_id = [0; 16];
    getrandom::fill(&mut link_id).ok()?;
    let mut secret = Box::new(Zeroizing::new([0; 32]));
    getrandom::fill(secret.as_mut_slice()).ok()?;
    let expected = proof(&link_id, &secret);
    attempt.current()?;
    offer
        .send(Record::Offer {
            ask_id: attempt.ask_id,
            link_id,
            public_key,
            secret,
            seconds: MAX_SECONDS,
            address,
        })
        .ok()?;
    let mut stream = accept(
        attempt,
        listener,
        phone,
        acceptor,
        expected,
        &mut report.counts,
    )
    .await?;
    attempt.current()?;
    stream.get_mut().0.reader_mut().set_limit(u64::MAX);
    #[cfg(any(test, feature = "test-support"))]
    if let Some(test) = &attempt.testing {
        use std::sync::atomic::Ordering::SeqCst;
        test.sockets.fetch_sub(1, SeqCst);
        *test.proof_stop.lock().unwrap() = Some(attempt.cancel.clone());
        while test.hold_ready.load(SeqCst) {
            test.wake.notified().await;
        }
    }
    mac_ready(&mut stream).await.or_else(|| {
        attempt.note(Direct::Proof);
        None
    })?;
    attempt.current()?;
    report.counts.ready = true;
    Some(stream)
}

fn endpoints(peer: SocketAddr, local: SocketAddr, phone: Ipv4Addr, offered: SocketAddr) -> bool {
    peer.ip() == phone && local == offered
}

async fn accept(
    attempt: &Attempt,
    listener: impl Port,
    phone: Ipv4Addr,
    acceptor: TlsAcceptor,
    expected: Proof,
    counts: &mut Counts,
) -> Option<Stream> {
    let offered = listener.address()?;
    let mut listener = Some(listener);
    let mut peers: JoinSet<Option<(Stream, Proof, Instant)>> = JoinSet::new();
    loop {
        attempt.current()?;
        tokio::select! {
            biased;
            result = peers.join_next(), if !peers.is_empty() => {
                let Some((stream, received, until)) = result?.ok()? else { attempt.note(Direct::Handshake); continue };
                if counts.spend(attempt, until, &expected, &received)? {
                    return Some(stream);
                }
                attempt.note(Direct::Proof);
            }
            result = async { listener.as_mut()?.next().await },
                if listener.is_some() && peers.len() < PARALLEL => {
                let (stream, peer) = result?;
                #[cfg(any(test, feature = "test-support"))]
                if let Some(test) = &attempt.testing {
                    test.sockets.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
                }
                let until = attempt.until.min(Instant::now() + PROVE);
                counts.accepted += 1;
                if counts.accepted == CONNECTIONS {
                    listener.take();
                }
                if !endpoints(peer, stream.local_addr().ok()?, phone, offered) {
                    attempt.note(Direct::WrongEndpoint);
                    counts.wrong_endpoint += 1;
                    continue;
                }
                peers.spawn(candidate(acceptor.clone(), stream, until));
                counts.peak_pending = counts.peak_pending.max(peers.len() as u8);
            }
            else => return None,
        }
    }
}

async fn candidate(
    acceptor: TlsAcceptor,
    stream: TcpStream,
    until: Instant,
) -> Option<(Stream, Proof, Instant)> {
    timeout_at(until, async {
        if Instant::now() >= until {
            return None;
        }
        let mut stream = acceptor
            .accept(socket_io(stream, BEFORE_PROOF))
            .await
            .ok()?;
        if stream.get_ref().1.server_name().is_some() {
            return None;
        }
        let received = read_proof(&mut stream).await?;
        Some((stream.into(), received, until))
    })
    .await
    .ok()?
}

#[cfg(not(target_os = "macos"))]
pub(super) fn bind_interface(_: &TcpSocket, _: u32) -> Option<()> {
    None
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
