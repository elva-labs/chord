use super::*;
use crate::relay::direct::run;
use std::collections::VecDeque;
use tokio::time::timeout;

// Real TCP sockets, already queued in accept order. No kernel scheduling
// decision can move the fifth connection past another peer's deadline.
struct Queue {
    listener: TcpListener,
    peers: VecDeque<(TcpStream, SocketAddr)>,
    closed: Option<oneshot::Sender<Instant>>,
}

impl Port for Queue {
    fn address(&self) -> Option<SocketAddr> {
        self.listener.local_addr().ok()
    }

    async fn next(&mut self) -> Option<(TcpStream, SocketAddr)> {
        if let Some(peer) = self.peers.pop_front() {
            return Some(peer);
        }
        std::future::pending().await
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        let _ = self.closed.take().unwrap().send(Instant::now());
    }
}

async fn queued(count: usize) -> (Queue, Vec<TcpStream>, oneshot::Receiver<Instant>) {
    let listener = local().listen(1).unwrap();
    let mut peers = VecDeque::new();
    let mut clients = Vec::new();
    for _ in 0..count {
        let client = local()
            .connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        peers.push_back(listener.accept().await.unwrap());
        clients.push(client);
    }
    let (closed, when) = oneshot::channel();
    (
        Queue {
            listener,
            peers,
            closed: Some(closed),
        },
        clients,
        when,
    )
}

// Skip straight to the last few candidates without asking the listener
// to authenticate the filler connections.
fn strangers(queue: &mut Queue, n: usize) {
    for (_, peer) in queue.peers.iter_mut().take(n) {
        peer.set_ip(Ipv4Addr::new(127, 0, 0, 2).into());
    }
}

async fn drive(port: impl Port, counts: oneshot::Sender<Counts>) {
    let (_cancel, stop) = watch::channel(false);
    drive_until_cancel(port, counts, stop).await;
}

async fn drive_until_cancel(
    port: impl Port,
    counts: oneshot::Sender<Counts>,
    stop: watch::Receiver<bool>,
) {
    let until = Instant::now() + LIFETIME;
    let attempt = Attempt {
        journal: None,
        lease: None,
        testing: None,
        ask_id: [0; 16],
        until,
        cancel: stop.clone(),
    };
    let (offer, _received) = oneshot::channel();
    let report = Report {
        counts: Counts::default(),
        send: Some(counts),
    };
    let (ready, _result) = oneshot::channel();
    run(
        ENDS,
        stop,
        until,
        listen(&attempt, port, LOCAL, offer, report),
        ready,
    )
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_sixteenth_accept_closes_the_port_before_its_proof() {
    let (mut queue, _clients, closed) = queued(17).await;
    strangers(&mut queue, 15);
    let (send, counts) = oneshot::channel();
    let start = Instant::now();
    timeout(Duration::from_secs(4), drive(queue, send))
        .await
        .unwrap();
    assert_eq!(closed.await.unwrap(), start);
    let counts = counts.await.unwrap();
    assert_eq!((counts.accepted, counts.wrong_endpoint), (16, 15));
}

#[tokio::test(start_paused = true)]
async fn only_four_of_five_queued_peers_can_start_together() {
    let (mut queue, _clients, _closed) = queued(16).await;
    strangers(&mut queue, 11);
    let (send, counts) = oneshot::channel();
    let start = Instant::now();
    drive(queue, send).await;
    let counts = counts.await.unwrap();
    assert_eq!(counts.peak_pending, 4);
    assert_eq!(counts.accepted, 16);
    assert_eq!(start.elapsed(), Duration::from_secs(6));
}

async fn incomplete(bytes: usize) -> Duration {
    let (mut queue, mut clients, _closed) = queued(16).await;
    strangers(&mut queue, 15);
    if bytes != 0 {
        // A TLS handshake record declaring 12 KiB, never completed.
        let mut record = vec![0; bytes];
        record[..5].copy_from_slice(&[22, 3, 3, 48, 0]);
        clients
            .last_mut()
            .unwrap()
            .write_all(&record)
            .await
            .unwrap();
        queue.peers.back().unwrap().0.readable().await.unwrap();
    }
    let (send, counts) = oneshot::channel();
    let start = Instant::now();
    timeout(Duration::from_secs(4), drive(queue, send))
        .await
        .unwrap();
    let elapsed = start.elapsed();
    let counts = counts.await.unwrap();
    assert_eq!((counts.accepted, counts.peak_pending), (16, 1));
    elapsed
}

#[tokio::test(start_paused = true)]
async fn the_candidate_stops_at_8192_tls_bytes() {
    assert_eq!(incomplete(8191).await, Duration::from_secs(3));
    assert_eq!(incomplete(8192).await, Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn silent_and_partial_tls_end_at_three_seconds() {
    assert_eq!(incomplete(0).await, Duration::from_secs(3));
    assert_eq!(incomplete(5).await, Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn run_expires_a_real_listener_at_fifteen_seconds() {
    let listener = open(local()).unwrap();
    let address = listener.local_addr().unwrap();
    let (send, counts) = oneshot::channel();
    let start = Instant::now();
    timeout(Duration::from_secs(16), drive(listener, send))
        .await
        .unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(15));
    assert_eq!(counts.await.unwrap().accepted, 0);
    assert!(local().connect(address).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn cancel_does_not_wait_for_the_pending_proof_timeout() {
    let (mut queue, _clients, closed) = queued(16).await;
    strangers(&mut queue, 15);
    let (send, report) = oneshot::channel();
    let (cancel, stop) = watch::channel(false);
    let mut owner = Endpoint::default();
    owner.cancel = Some(cancel);
    let start = Instant::now();
    tokio::join!(
        biased;
        drive_until_cancel(queue, send, stop),
        async {
            closed.await.unwrap();
            owner.cancel();
        },
    );
    let counts = report.await.unwrap();
    assert_eq!((counts.accepted, counts.peak_pending), (16, 1));
    assert_eq!(start.elapsed(), Duration::ZERO);
}
