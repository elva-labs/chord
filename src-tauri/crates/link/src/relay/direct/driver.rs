//! The relay runner owns the endpoint. Its wakeups carry no link data.
//! Dropping a generation drops every receiver that could deliver its work.

use std::collections::VecDeque;
use std::future::{poll_fn, Future};
use std::pin::Pin;
#[cfg(any(test, feature = "test-support"))]
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{atomic::AtomicBool, Arc};
use std::task::Wake;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use tokio::sync::oneshot;

use super::{Direct, Endpoint, Link, Listening, Message, Ready, Record, LIFETIME};
use crate::account_crypto::relay::SessionEnds;
use crate::account_crypto::wire::{FrameHeader, Id};
use crate::relay::paths::{Path, Paths, Stop};
use crate::relay::resend::Sent;
use crate::relay::session::Received;

mod platform;
#[cfg(any(test, feature = "test-support"))]
mod testing;
pub use platform::{Local, Setup, ENABLED};
#[cfg(any(test, feature = "test-support"))]
pub use testing::TestNetwork;
#[cfg(test)]
mod review;

#[derive(Clone)]
pub(crate) struct Access {
    pub(crate) local: Arc<crate::account_store::Access>,
    pub(crate) epoch: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) remaining: Arc<dyn Fn() -> Option<Duration> + Send + Sync>,
}

#[derive(Clone)]
pub(super) struct Lease {
    generation: u64,
    access: Access,
    peer: Id,
}

impl Lease {
    pub(super) fn left(&self) -> Option<Duration> {
        self.admit(std::convert::identity)
    }

    pub(super) fn admit<T>(&self, handoff: impl FnOnce(Duration) -> T) -> Option<T> {
        self.access.local.submit(Some(self.peer), || {
            if self.access.epoch.load(std::sync::atomic::Ordering::Acquire) != self.generation {
                return None;
            }
            Some(handoff((self.access.remaining)()?))
        })?
    }

    // The runner may be blocked on the account when the lease expires.
    // Recheck before every poll, including the first after sleep.
    pub(super) async fn guard(self, work: impl Future<Output = ()>) {
        let mut work = std::pin::pin!(work);
        while let Some(left) = self.left() {
            tokio::select! {
                biased;
                _ = tokio::time::sleep(left) => (),
                _ = poll_fn(|cx| {
                    if self.left().is_none() {Poll::Ready(())} else {work.as_mut().poll(cx)}
                }) => break,
            }
        }
    }
}

trait Network: Send {
    fn accepts(&self, _peer: Option<crate::account_crypto::wire::Platform>) -> bool {
        true
    }
    fn cancel_ask(&mut self) {}
    fn poll_ask(
        &mut self,
        _: &mut Endpoint,
        _: SessionEnds,
        _: &mut Context<'_>,
    ) -> Poll<Option<Record>> {
        Poll::Ready(None)
    }
    fn listen(&self, _: &mut Endpoint, _: SessionEnds, _: Record) -> Option<Listening> {
        None
    }
    fn offer(&self, offer: Record) -> Record {
        offer
    }
    fn dial(&self, _: &mut Endpoint, _: SessionEnds, _: Record) -> Option<Ready> {
        None
    }
}

struct Signal {
    pending: Arc<AtomicBool>,
    send: Box<dyn Fn() + Send + Sync>,
}
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        if !self.pending.swap(true, std::sync::atomic::Ordering::AcqRel) {
            (self.send)();
        }
    }
}

struct Live {
    link: Link,
    since: Instant,
    joined: bool,
    leaving: bool,
    write: Option<oneshot::Receiver<()>>,
    tail: VecDeque<Message>,
}

impl Live {
    fn written(&mut self, cx: &mut Context<'_>) -> Poll<bool> {
        let Some(done) = &mut self.write else {
            return Poll::Ready(true);
        };
        let result = std::task::ready!(Pin::new(done).poll(cx));
        self.write = None;
        Poll::Ready(result.is_ok())
    }

    fn submit(&mut self, message: Message, cx: &mut Context<'_>) -> bool {
        let (done, wait) = oneshot::channel();
        if self.link.writer.try_send((message, done)).is_err() {
            return false;
        }
        cx.waker().wake_by_ref();
        self.write = Some(wait);
        true
    }
}

#[derive(Clone, Copy)]
pub enum Change {
    Background,
    Foreground,
    Network,
    Sleep,
}

pub struct Driver {
    endpoint: Endpoint,
    network: Box<dyn Network>,
    access: Access,
    wake: Waker,
    generation: u64,
    pub last_relay: Option<Id>,
    selected: Option<Id>,
    foreground: bool,
    client: bool,
    sleeping: bool,
    request: Option<Instant>,
    reported_authority: bool,
    retry: Option<Instant>,
    asked_at: Option<Instant>,
    delay: Duration,
    asking: bool,
    current: Option<SessionEnds>,
    until: Option<Instant>,
    offer: Option<oneshot::Receiver<Record>>,
    ready: Option<Ready>,
    live: Option<Live>,
}

impl Driver {
    pub(crate) fn record_in(&mut self, journal: crate::relay::journal::Journal) {
        self.endpoint.journal = Some(journal);
    }

    pub fn note(&self, reason: Direct) {
        self.endpoint.note(reason);
    }

    pub fn stop_for(&mut self, reason: Direct) {
        if self.current.is_some() {
            self.note(reason);
        }
        self.cancel(reason);
    }

    fn new(
        endpoint: Endpoint,
        network: Box<dyn Network>,
        access: Access,
        pending: Arc<AtomicBool>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            endpoint,
            network,
            access,
            wake: Waker::from(Arc::new(Signal {
                pending,
                send: Box::new(wake),
            })),
            last_relay: None,
            selected: None,
            generation: 0,
            foreground: true,
            client: false,
            sleeping: false,
            request: None,
            reported_authority: false,
            retry: None,
            asked_at: None,
            delay: super::ASK_INTERVAL,
            asking: false,
            current: None,
            until: None,
            offer: None,
            ready: None,
            live: None,
        }
    }

    /// A yes starts a fresh attempt. Respect the listener's ten-second
    /// limit even when the permission dialog was answered immediately.
    pub(crate) fn granted(&mut self, now: Instant) {
        if self.live.is_some() {
            return;
        }
        self.cancel(Direct::Replaced);
        self.delay = super::ASK_INTERVAL;
        self.retry = self.next_ask();
        if let Some(id) = self.selected {
            self.select(id, now);
        }
    }

    fn next_ask(&self) -> Option<Instant> {
        self.asked_at
            .map(|at| at + super::ASK_INTERVAL + Duration::from_millis(250))
    }

    pub(crate) fn deselect(&mut self) {
        self.selected = None;
        self.request = None;
        self.retry = self.retry.max(self.next_ask());
        if let Some(live) = &mut self.live {
            live.leaving = true;
        } else {
            self.cancel(Direct::Unviewed);
        }
    }

    /// Each negotiated session has a turn in id order. None is the shared
    /// queue, between the highest id and the lowest. Peeking spends no turn.
    pub fn next_relay(
        driver: Option<&Self>,
        shared: Option<usize>,
        ready: impl Iterator<Item = (Id, usize)>,
    ) -> Option<(Option<Id>, usize)> {
        let shared = shared.map(|size| (None, size));
        let Some(driver) = driver else { return shared };
        ready
            .map(|(id, size)| (Some(id), size))
            .chain(shared)
            .min_by_key(|&(id, _)| (id <= driver.last_relay, id))
    }

    pub fn advertise(
        &self,
        line: &str,
        client: bool,
        peer: Option<crate::account_crypto::wire::Platform>,
    ) -> Option<String> {
        use crate::relay::repair::{greeting_for_repair, regular};
        let mut value: serde_json::Value = serde_json::from_str(line).ok()?;
        let greeting = if client {
            value["method"] == "hello" && regular(&value["params"])
        } else {
            value["result"]["protocol"].is_u64()
        };
        if !greeting {
            return None;
        }
        if !self.network.accepts(peer) {
            self.note(Direct::Peer);
            return None;
        }
        if !greeting_for_repair(&value, client) {
            self.note(Direct::NoRepair);
            return None;
        }
        let params = &mut value[if client { "params" } else { "result" }];
        if crate::protocol::can(params, "directPath") {
            return None;
        }
        params["can"].as_array_mut()?.push("directPath".into());
        self.note(Direct::Hello);
        Some(value.to_string())
    }

    pub fn finish(&mut self, id: Id, tail: VecDeque<Message>) {
        if self.selected == Some(id) {
            self.selected = None;
            self.request = None;
        }
        if self.current.is_some_and(|s| s.session == id) {
            self.note(Direct::Session);
            if let Some(live) = &mut self.live {
                if !tail.is_empty() {
                    live.tail = tail;
                    self.until = Some(Instant::now() + Duration::from_secs(2));
                    self.drain();
                    return;
                }
            }
            self.cancel(Direct::Session);
        }
    }

    pub fn drain(&mut self) {
        let Some(live) = &mut self.live else { return };
        if self.until.is_none() {
            return;
        }
        let cx = &mut Context::from_waker(&self.wake);
        let lease = self.endpoint.lease.as_ref().unwrap();
        if lease.left().is_some() && self.until.is_some_and(|at| Instant::now() < at) {
            match live.written(cx) {
                Poll::Pending => return,
                Poll::Ready(true) => {
                    if let Some(message) = live.tail.pop_front() {
                        if lease.admit(|_| live.submit(message, cx)) == Some(true) {
                            return;
                        }
                    }
                }
                Poll::Ready(false) => {}
            }
        }
        self.cancel(Direct::Session);
    }

    pub fn deadline(&self) -> Option<Instant> {
        let lease = self
            .current
            .map(|_| Instant::now() + (self.access.remaining)().unwrap_or_default());
        [
            self.until,
            // An account read wakes the runner. A due request cannot
            // make progress while its authority has expired.
            self.request
                .filter(|_| self.current.is_none() && (self.access.remaining)().is_some()),
            lease,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn select(&mut self, id: Id, now: Instant) {
        if self.live.is_none() && self.current.is_some_and(|s| s.session != id) {
            self.stop_for(Direct::Replaced);
        }
        self.client = true;
        self.selected = Some(id);
        let staying = self.current.is_some_and(|s| s.session == id)
            && !self.live.as_ref().is_some_and(|live| live.leaving);
        self.reported_authority = false;
        self.request = (self.foreground && !self.sleeping && !staying)
            .then_some(self.retry.max(self.next_ask()).unwrap_or(now));
        if self.request.is_some_and(|at| at > now) {
            self.note(Direct::Wait);
        }
    }

    pub fn change(&mut self, change: Change, now: Instant) {
        let generation = self.access.epoch.load(std::sync::atomic::Ordering::Acquire);
        if matches!(change, Change::Foreground)
            && self.foreground
            && self.current.is_some()
            && self.generation == generation
        {
            return;
        }
        let reason = match change {
            Change::Sleep => Direct::Sleep,
            Change::Network => Direct::Network,
            Change::Background => Direct::Background,
            Change::Foreground => Direct::Replaced,
        };
        if self.current.is_some() {
            self.note(reason);
        }
        self.generation = generation;
        match change {
            Change::Sleep => self.sleeping = true,
            Change::Network => self.sleeping = false,
            Change::Background | Change::Foreground => {}
        }
        self.request = None;
        if matches!(change, Change::Background) {
            self.foreground = false;
            if self.live.is_none() {
                self.cancel(Direct::Background);
            }
            return;
        }
        self.cancel(reason);
        if matches!(change, Change::Network) {
            self.delay = super::ASK_INTERVAL;
            self.retry = None;
        }
        if matches!(change, Change::Foreground) {
            self.foreground = true;
        }
        if !matches!(change, Change::Sleep) {
            if let Some(id) = self.selected {
                self.select(id, now);
            }
        }
    }

    fn cancel(&mut self, reason: Direct) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(test) = &self.endpoint.testing {
            test.linked.store(false, SeqCst);
        }
        self.asking = false;
        self.network.cancel_ask();
        self.endpoint.cancel();
        if let Some(journal) = self
            .endpoint
            .journal
            .as_ref()
            .filter(|_| self.live.is_some())
        {
            journal.record(crate::relay::journal::Event::DirectEnded(reason));
        }
        self.current = None;
        self.offer = None;
        self.ready = None;
        self.live = None;
        self.until = None;
    }

    pub fn detach(&mut self, id: Id) {
        if self.selected == Some(id) {
            self.selected = None;
            self.request = None;
        }
        if self.current.is_some_and(|s| s.session == id)
            && !(self.live.is_some() && self.until.is_some())
        {
            self.stop_for(Direct::Session);
        }
    }

    pub fn invalidate(&mut self) {
        self.selected = None;
        self.request = None;
        self.stop_for(Direct::Relay);
    }

    pub fn revoke(&mut self, peer: Id) {
        if self.endpoint.lease.as_ref().is_some_and(|l| l.peer == peer) {
            self.stop_for(Direct::Authority);
        }
    }

    fn failed(&mut self, now: Instant, reason: Direct) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(test) = &self.endpoint.testing {
            test.failures.fetch_add(1, SeqCst);
        }
        if self.selected.is_some() {
            if self
                .live
                .as_ref()
                .is_some_and(|l| now.duration_since(l.since) >= Duration::from_secs(300))
            {
                self.delay = super::ASK_INTERVAL;
            }
            self.retry = Some(now + self.delay);
            self.delay = (self.delay * 2).min(Duration::from_secs(600));
        }
        self.cancel(reason);
    }

    fn begin(&mut self, paths: &Paths, now: Instant) {
        self.endpoint.lease = Some(Lease {
            generation: self.generation,
            access: self.access.clone(),
            peer: paths.peer(),
        });
        self.current = Some(*paths.session().keys().ends());
        self.until = Some(now + LIFETIME);
    }

    fn record(&mut self, paths: &mut Paths, now: Instant) -> Result<(), Stop> {
        let ends = *paths.session().keys().ends();
        if self.selected == Some(paths.id())
            && self.request.is_some_and(|at| now >= at)
            && self.current.is_none()
        {
            self.request = None;
            self.begin(paths, now);
            self.asking = true;
        }
        if self.asking && self.current == Some(ends) {
            let Poll::Ready(ask) = self.network.poll_ask(
                &mut self.endpoint,
                ends,
                &mut Context::from_waker(&self.wake),
            ) else {
                return Ok(());
            };
            self.asking = false;
            if let Some(ask) = ask {
                self.asked_at = Some(now);
                paths.send_record(&ask, now)?;
                self.note(Direct::Ask);
            } else {
                self.failed(now, Direct::Offline);
            }
        }
        let Some(record) = paths.take_record() else {
            return Ok(());
        };
        match record {
            Record::Ask { .. }
                if paths.session().keys().role() == crate::account_crypto::relay::Role::Host =>
            {
                self.note(Direct::Ask);
                if self.sleeping || self.current.is_some_and(|old| old.client != ends.client) {
                    self.note(if self.sleeping {
                        Direct::Sleep
                    } else {
                        Direct::Busy
                    });
                    return Ok(());
                }
                self.stop_for(Direct::Replaced);
                if paths.linked() {
                    paths.failed(now)?;
                    paths.take_failure();
                }
                self.begin(paths, now);
                if let Some(listener) = self.network.listen(&mut self.endpoint, ends, record) {
                    self.offer = Some(listener.offer);
                    self.ready = Some(listener.ready);
                } else {
                    self.cancel(Direct::ListenFailed);
                }
            }
            Record::Offer { .. } if self.current == Some(ends) && self.endpoint.ask.is_some() => {
                self.note(Direct::Offer);
                self.ready = self.network.dial(&mut self.endpoint, ends, record);
                if self.ready.is_some() {
                    self.note(Direct::Dial);
                }
                if self.endpoint.ask.is_none() {
                    self.asked_at = Some(now);
                    if self.ready.is_none() {
                        self.failed(now, Direct::DialFailed);
                    }
                }
            }
            _ => self.note(Direct::Stale),
        }
        Ok(())
    }

    pub fn step<T: Copy + Into<Option<Id>>>(
        &mut self,
        paths: &mut Paths,
        sent: &mut Sent,
        outbox: &mut VecDeque<(T, Vec<u8>)>,
        submitted: impl FnMut(u64, Instant),
    ) -> Result<Option<Received>, Stop> {
        let now = Instant::now();
        let ends = *paths.session().keys().ends();
        #[cfg(any(test, feature = "test-support"))]
        self.test_turn(paths, now)?;
        if self.access.epoch.load(std::sync::atomic::Ordering::Acquire) != self.generation {
            self.stop_for(Direct::Changed);
            paths.take_record();
            return Ok(None);
        }
        let here = self.current == Some(ends);
        if paths.linked() && !here {
            paths.failed(now)?;
        }
        let revoked = self
            .access
            .local
            .submit(Some(paths.peer()), || ())
            .is_none();
        if revoked || (self.access.remaining)().is_none() {
            let pending = self.selected == Some(paths.id()) && self.request.is_some();
            if paths.take_record().is_some() || here || (pending && !self.reported_authority) {
                if pending {
                    self.reported_authority = true;
                }
                self.note(Direct::Authority);
            }
            if here {
                self.cancel(Direct::Authority);
                paths.failed(now)?;
            }
            if revoked && self.selected == Some(paths.id()) {
                self.request = None;
            }
            return Ok(None);
        }
        if here && self.until.is_some_and(|at| now >= at) {
            self.note(Direct::Timeout);
            self.failed(now, Direct::Timeout);
        }
        self.record(paths, now)?;
        if self.current != Some(ends) {
            return Ok(None);
        }
        let wake = self.wake.clone();
        let cx = &mut Context::from_waker(&wake);
        #[cfg(any(test, feature = "test-support"))]
        if self.offer.is_some()
            && self
                .endpoint
                .testing
                .as_ref()
                .is_some_and(|t| t.hold_offer.load(SeqCst))
        {
            return Ok(None);
        }
        if let Some(offer) = &mut self.offer {
            match Pin::new(offer).poll(cx) {
                Poll::Pending => return Ok(None),
                Poll::Ready(Err(_)) => {
                    self.note(Direct::ListenFailed);
                    self.failed(now, Direct::ListenFailed);
                    return Ok(None);
                }
                Poll::Ready(Ok(record)) => {
                    self.offer = None;
                    paths.send_record(&self.network.offer(record), now)?;
                    self.note(Direct::Offer);
                }
            }
        }
        if self.ready.is_some() && paths.deadline(now).is_none_or(|due| now >= due) {
            return Ok(None);
        }
        if let Some(ready) = &mut self.ready {
            let Poll::Ready(result) = Pin::new(&mut ready.result).poll(cx) else {
                return Ok(None);
            };
            let link = result
                .ok()
                .filter(|l| l.ends == ends && !*ready.stop.borrow());
            self.ready = None;
            let Some(link) = link else {
                let reason = if self.client {
                    Direct::DialFailed
                } else {
                    Direct::AcceptFailed
                };
                self.note(reason);
                self.failed(now, reason);
                return Ok(None);
            };
            if self.endpoint.lease.as_ref().and_then(Lease::left).is_none()
                || !sent.join(outbox, paths, now)?
            {
                self.note(Direct::Join);
                self.failed(now, Direct::Join);
                return Ok(None);
            }
            self.until = None;
            if let Some(journal) = &self.endpoint.journal {
                journal.record(crate::relay::journal::Event::DirectReady);
            }
            self.live = Some(Live {
                link,
                since: now,
                joined: false,
                leaving: false,
                write: None,
                tail: VecDeque::new(),
            });
        }
        self.transfer(paths, submitted)
    }

    fn transfer(
        &mut self,
        paths: &mut Paths,
        mut submitted: impl FnMut(u64, Instant),
    ) -> Result<Option<Received>, Stop> {
        let now = Instant::now();
        let wake = self.wake.clone();
        let cx = &mut Context::from_waker(&wake);
        let Some(live) = &mut self.live else {
            return Ok(None);
        };
        if !live.joined && paths.direct() {
            live.joined = true;
            if let Some(journal) = &self.endpoint.journal {
                journal.record(crate::relay::journal::Event::DirectJoined);
            }
        }
        if !paths.linked() {
            if let Some(reason) = paths.failure_reason() {
                self.note(reason);
                self.failed(now, reason);
            } else {
                self.stop_for(Direct::Finish);
            }
            return Ok(None);
        }
        let reader = &mut live.link.reader;
        let mut closed = None;
        let received = match reader.incoming.poll_recv(cx) {
            Poll::Ready(Some(message)) if !*reader.stop.borrow() => {
                if self.endpoint.lease.as_ref().and_then(Lease::left).is_none() {
                    self.cancel(Direct::Authority);
                    paths.failed(now)?;
                    return Ok(None);
                }
                wake.wake_by_ref();
                let result = paths.receive(Path::Link, message, now)?;
                #[cfg(any(test, feature = "test-support"))]
                if let Some(test) = &self.endpoint.testing {
                    if result.delivered() {
                        test.received.store(paths.session().next() - 1, SeqCst);
                        // Stop the TLS worker with a partial record in the unpacker.
                        if result.incoming.is_empty() && test.cut_at_part.swap(false, SeqCst) {
                            self.endpoint.cancel();
                        }
                    }
                }
                Some(result)
            }
            Poll::Ready(_) => {
                closed = Some(Direct::Closed);
                None
            }
            Poll::Pending => None,
        };
        // Deliver final records before acting on a stop. A busy reader
        // still gives a completed write its turn.
        if paths.stopped().is_some() {
            return Ok(received);
        }
        if let Some(reason) = paths.failure_reason() {
            self.note(reason);
            self.failed(now, reason);
            return Ok(received);
        }
        if live.write.is_some() {
            match live.written(cx) {
                Poll::Pending if closed.is_none() => return Ok(received),
                Poll::Ready(true) => {
                    if paths.written(now).is_err() {
                        return Ok(received);
                    }
                }
                _ => {
                    closed = Some(Direct::Write);
                }
            }
        }
        if let Some(reason) = closed {
            self.note(reason);
            if paths.linked() {
                if let Err(stop) = paths.failed(now) {
                    // Both runners consult stopped() after delivering the lines.
                    return received.map(Some).ok_or(stop);
                }
                self.failed(now, reason);
            } else {
                self.cancel(reason);
            }
            return Ok(received);
        }
        if received.is_some() && paths.deadline(now).is_none_or(|due| now >= due) {
            return Ok(received);
        }
        if live.leaving || !self.foreground || (self.client && self.selected != Some(paths.id())) {
            live.leaving = true;
            paths.leave(now)?;
        }
        if !paths.linked() {
            self.cancel(Direct::Finish);
            return Ok(received);
        }
        let now = Instant::now();
        if paths.deadline(now).is_none_or(|due| now >= due) {
            return Ok(received);
        }
        if let Some(message) = paths.take_link(now)? {
            let accepted = self.endpoint.lease.as_ref().unwrap().admit(|_| {
                if let Message::Frame(bytes) = &message {
                    if let Ok((h, _)) = FrameHeader::parse(bytes) {
                        submitted(h.counter, now);
                    }
                }
                #[cfg(any(test, feature = "test-support"))]
                if let Some(test) = &self.endpoint.testing {
                    if message == Message::Finish {
                        test.finishes.fetch_add(1, SeqCst);
                    }
                    test.submissions.fetch_add(1, SeqCst);
                }
                live.submit(message, cx)
            });
            if accepted != Some(true) {
                self.note(Direct::Write);
                paths.failed(now)?;
                self.failed(now, Direct::Write);
            }
        }
        Ok(received)
    }
}
