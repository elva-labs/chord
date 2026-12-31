//! Direct connections negotiated inside a sealed relay session.
//!
//! The Mac keeps one endpoint for all phones, including between attempts.
//! The owner cancels it on a change of network, authority or session.
//! A closed channel means to stay on the relay.

use std::future::Future;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use tokio::net::TcpSocket;
use tokio::sync::{mpsc, oneshot, watch, Semaphore};
use tokio::time::{timeout_at, Instant};

use crate::account_crypto::relay::SessionEnds;
use crate::relay::journal::{Direct, Journal};
use addresses::{accepts_offer, mac_address, phone_address, Binding, Interface};
use records::{Record, MAX_SECONDS};
use transport::{Report, Stream};

pub mod addresses;
pub mod driver;
mod messages;
pub mod records;
mod tls;
mod transport;

pub use messages::Message;
pub use transport::Counts;

const LIFETIME: Duration = Duration::from_secs(MAX_SECONDS as u64);
const ASK_INTERVAL: Duration = Duration::from_secs(10);

struct Ask {
    id: [u8; 16],
    ends: SessionEnds,
    binding: Binding,
    until: Instant,
}

struct Attempt {
    journal: Option<Journal>,
    lease: Option<driver::Lease>,
    #[cfg(any(test, feature = "test-support"))]
    testing: Option<driver::TestNetwork>,
    ask_id: [u8; 16],
    until: Instant,
    cancel: watch::Receiver<bool>,
}

impl Attempt {
    fn note(&self, reason: Direct) {
        if let Some(journal) = &self.journal {
            journal.direct(reason);
        }
    }

    fn current(&self) -> Option<()> {
        if let Some(lease) = &self.lease {
            lease.left()?;
        }
        (!*self.cancel.borrow() && Instant::now() < self.until).then_some(())
    }
}

/// The offer is available once the port is listening. Counts arrive once
/// per offer, including on cancellation. Ready requires both messages.
pub struct Listening {
    pub offer: oneshot::Receiver<Record>,
    pub counts: oneshot::Receiver<Counts>,
    pub ready: Ready,
}

/// Only a live generation can deliver a link, even when the worker
/// finished the handshake before the owner cancelled it.
pub struct Ready {
    result: oneshot::Receiver<Link>,
    stop: watch::Receiver<bool>,
}

impl Ready {
    pub async fn take(self) -> Option<Link> {
        let link = self.result.await.ok()?;
        (!*self.stop.borrow()).then_some(link)
    }
}

/// A queued message belongs to the generation that received it.
pub struct Reader {
    incoming: mpsc::Receiver<Message>,
    stop: watch::Receiver<bool>,
}

impl Reader {
    pub async fn recv(&mut self) -> Option<Message> {
        let message = self.incoming.recv().await?;
        (!*self.stop.borrow()).then_some(message)
    }
}

type Select = fn(&mut Endpoint, &[Interface<'_>], Ipv4Addr) -> Option<Bind>;
type Bind = Box<dyn FnOnce() -> Option<(TcpSocket, Ipv4Addr)> + Send>;

fn select(_: &mut Endpoint, interfaces: &[Interface<'_>], phone: Ipv4Addr) -> Option<Bind> {
    let binding = mac_address(interfaces, phone, route)?;
    Some(Box::new(move || {
        Some((transport::bound(binding, transport::bind_interface)?, phone))
    }))
}

pub struct Endpoint {
    journal: Option<Journal>,
    select: Select,
    valid: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    lease: Option<driver::Lease>,
    #[cfg(any(test, feature = "test-support"))]
    testing: Option<driver::TestNetwork>,
    sockets: Arc<Semaphore>,
    ask: Option<Ask>,
    next_ask: Option<Instant>,
    worker: Option<thread::JoinHandle<()>>,
    cancel: Option<watch::Sender<bool>>,
}

impl Default for Endpoint {
    fn default() -> Self {
        Self {
            journal: None,
            select,
            valid: None,
            lease: None,
            #[cfg(any(test, feature = "test-support"))]
            testing: None,
            sockets: Arc::new(Semaphore::new(1)),
            ask: None,
            next_ask: None,
            worker: None,
            cancel: None,
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Endpoint {
    fn note(&self, reason: Direct) {
        if let Some(journal) = &self.journal {
            journal.direct(reason);
        }
    }

    /// Retire the current generation. Its sockets are owned by the worker
    /// and a replacement waits for it to release them before binding.
    pub fn cancel(&mut self) {
        self.ask = None;
        if let Some(cancel) = self.cancel.take() {
            cancel.send_replace(true);
        }
    }

    fn idle(&self) -> bool {
        self.cancel.is_none()
            || self
                .worker
                .as_ref()
                .is_none_or(thread::JoinHandle::is_finished)
    }

    pub fn ask(
        &mut self,
        ends: SessionEnds,
        interfaces: &[Interface<'_>],
        default: u32,
    ) -> Option<Record> {
        if !self.idle() {
            return None;
        }
        self.ask = None;
        let binding = phone_address(interfaces, default)?;
        let mut id = [0; 16];
        getrandom::fill(&mut id).ok()?;
        self.ask = Some(Ask {
            id,
            ends,
            binding,
            until: Instant::now() + LIFETIME,
        });
        Some(Record::Ask {
            ask_id: id,
            address: binding.address.ip,
        })
    }

    /// The platform binds the unconnected socket to the retained network
    /// for the given interface. `bind_network` must return at once because
    /// it runs on the worker that drives deadlines. Return None on doubt.
    pub fn dial(
        &mut self,
        ends: SessionEnds,
        interfaces: &[Interface<'_>],
        default: u32,
        offer: Record,
        bind_network: impl FnOnce(&TcpSocket, u32) -> Option<()> + Send + 'static,
    ) -> Option<Ready> {
        let Record::Offer {
            ask_id,
            address,
            seconds,
            ..
        } = offer
        else {
            return None;
        };
        let ask = self.ask.as_ref()?;
        if ask.id != ask_id || ask.ends != ends {
            return None;
        }
        let ask = self.ask.take()?;
        if !(1..=MAX_SECONDS).contains(&seconds)
            || !accepts_offer(interfaces, default, ask.binding, address)
        {
            self.note(Direct::Invalid);
            return None;
        }
        #[cfg(any(test, feature = "test-support"))]
        let (ask, offer) = if let Some(test) = &self.testing {
            let mut ask = ask;
            let mut offer = offer;
            let ip = test
                .local
                .get()
                .map_or(Ipv4Addr::LOCALHOST, |b| b.address.ip);
            ask.binding.address.ip = ip;
            if let Record::Offer { address, .. } = &mut offer {
                address.set_ip(ip);
            }
            (ask, offer)
        } else {
            (ask, offer)
        };
        let until = ask
            .until
            .min(Instant::now() + Duration::from_secs(seconds.into()));
        self.start(ends, ask_id, until, move |attempt| async move {
            let socket = transport::bound(ask.binding, bind_network).or_else(|| {
                attempt.note(Direct::Bind);
                None
            })?;
            transport::dial(&attempt, socket, offer).await
        })
    }

    /// The Mac listens only on the interface selected by its route.
    pub fn listen(
        &mut self,
        ends: SessionEnds,
        interfaces: &[Interface<'_>],
        ask: Record,
    ) -> Option<Listening> {
        let Record::Ask { ask_id, address } = ask else {
            return None;
        };
        let now = Instant::now();
        if !self.idle() {
            self.note(Direct::Busy);
            return None;
        }
        if self.next_ask.is_some_and(|next| now < next) {
            self.note(Direct::Limited);
            return None;
        }
        self.next_ask = Some(now + ASK_INTERVAL);
        let bind = (self.select)(self, interfaces, address)?;
        let (send_offer, offer) = oneshot::channel();
        let (send, counts) = oneshot::channel();
        let ready = self.start(ends, ask_id, now + LIFETIME, move |attempt| async move {
            let (socket, address) = bind().or_else(|| {
                attempt.note(Direct::Bind);
                None
            })?;
            let report = Report {
                counts: Counts::default(),
                send: Some(send),
            };
            attempt.current()?;
            transport::listen(
                &attempt,
                transport::open(socket).or_else(|| {
                    attempt.note(Direct::Bind);
                    None
                })?,
                address,
                send_offer,
                report,
            )
            .await
        })?;
        Some(Listening {
            offer,
            counts,
            ready,
        })
    }

    fn start<F: Future<Output = Option<Stream>>>(
        &mut self,
        ends: SessionEnds,
        ask_id: [u8; 16],
        until: Instant,
        connect: impl FnOnce(Attempt) -> F + Send + 'static,
    ) -> Option<Ready> {
        if Instant::now() >= until {
            return None;
        }
        self.cancel();
        let (cancel, stop) = watch::channel(false);
        let attempt = Attempt {
            journal: self.journal.clone(),
            lease: self.lease.clone(),
            #[cfg(any(test, feature = "test-support"))]
            testing: self.testing.clone(),
            ask_id,
            until,
            cancel: stop.clone(),
        };
        let (ready, receive) = oneshot::channel();
        let sockets = Arc::clone(&self.sockets);
        let ready_handle = Ready {
            result: receive,
            stop: stop.clone(),
        };
        let lease = self.lease.clone();
        #[cfg(any(test, feature = "test-support"))]
        let testing = self.testing.clone();
        let valid = self.valid.take();
        let worker = thread::Builder::new()
            .name("direct".into())
            .spawn(move || {
                #[cfg(any(test, feature = "test-support"))]
                let _worker = testing.as_ref().map(|t| t.worker());
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                // Keep the permit until the runtime has dropped even the
                // losing TLS tasks. A cancelled waiter cannot let another
                // worker overtake the one still closing its sockets.
                let mut stop = stop;
                let permit = runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = stop.changed() => None,
                        result = timeout_at(until, sockets.acquire()) => result.ok()?.ok(),
                    }
                });
                let Some(_permit) = permit else { return };
                #[cfg(any(test, feature = "test-support"))]
                let _sockets = testing.as_ref().map(|t| t.sockets());
                let worker_runtime = runtime;
                if attempt.current().is_some() {
                    let future = run(ends, stop, until, connect(attempt), ready);
                    if let Some(lease) = lease {
                        worker_runtime.block_on(async {
                            let Some(valid) = valid else {
                                return lease.guard(future).await;
                            };
                            tokio::select! {
                                biased;
                                _ = async {
                                    while valid() {
                                        tokio::time::sleep(Duration::from_secs(1)).await;
                                    }
                                } => (),
                                _ = lease.guard(future) => (),
                            }
                        });
                    } else {
                        worker_runtime.block_on(future);
                    }
                }
            })
            .ok()?;
        self.worker = Some(worker);
        self.cancel = Some(cancel);
        Some(ready_handle)
    }
}

#[cfg(target_os = "macos")]
use addresses::route_interface as route;

#[cfg(not(target_os = "macos"))]
fn route(_: std::net::Ipv4Addr) -> Option<u32> {
    None
}

async fn run(
    ends: SessionEnds,
    mut stop: watch::Receiver<bool>,
    until: Instant,
    connect: impl Future<Output = Option<Stream>>,
    mut ready: oneshot::Sender<Link>,
) {
    let result = tokio::select! {
        biased;
        _ = stop.changed() => return,
        _ = ready.closed() => return,
        result = timeout_at(until, connect) => result,
    };
    let Ok(Some(stream)) = result else { return };
    let (incoming, messages) = mpsc::channel(1);
    let reader = Reader {
        incoming: messages,
        stop: stop.clone(),
    };
    let (writer, outgoing) = mpsc::channel(1);
    {
        let cancelled = stop.borrow();
        if *cancelled || Instant::now() >= until {
            return;
        }
        if ready
            .send(Link {
                ends,
                reader,
                writer,
            })
            .is_err()
        {
            return;
        }
    }
    tokio::select! {
        biased;
        _ = stop.changed() => (),
        _ = serve(stream, ends, incoming, outgoing) => (),
    }
}

type Write = (Message, oneshot::Sender<()>);

/// The two halves run independently. A completed write means that the
/// whole message was flushed. Only a session receipt confirms delivery.
/// Dropping a pending write acknowledgement ends the link. The owner
/// must use its ping deadline to notice a peer stalled mid-message.
pub struct Link {
    pub ends: SessionEnds,
    pub reader: Reader,
    pub writer: mpsc::Sender<Write>,
}

async fn serve(
    stream: Stream,
    ends: SessionEnds,
    incoming: mpsc::Sender<Message>,
    mut outgoing: mpsc::Receiver<Write>,
) {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let read = async {
        let mut finished = false;
        while let Some(message) = messages::read(&mut reader, ends.session).await {
            if finished {
                break;
            }
            finished = message == Message::Finish;
            if incoming.send(message).await.is_err() {
                break;
            }
        }
    };
    let write = async {
        let mut finished = false;
        while let Some((message, done)) = outgoing.recv().await {
            if finished
                || messages::send(&mut writer, ends.session, &message)
                    .await
                    .is_none()
            {
                break;
            }
            finished = message == Message::Finish;
            if done.send(()).is_err() {
                break;
            }
        }
    };
    tokio::select! {
        _ = read => (),
        _ = write => (),
    }
}
