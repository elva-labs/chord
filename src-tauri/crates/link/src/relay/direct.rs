//! Direct connections negotiated inside a sealed relay session.
//!
//! One endpoint per device. Its owner cancels it before changing network,
//! authority or session. A closed channel means to stay on the relay.

use std::future::Future;
use std::thread;
use std::time::Duration;

use tokio::net::TcpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{timeout_at, Instant};

use crate::account_crypto::relay::SessionEnds;
use addresses::{accepts_offer, mac_address, phone_address, Binding, Interface};
use records::{Record, MAX_SECONDS};
use transport::{Report, Stream};

pub mod addresses;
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
    ask_id: [u8; 16],
    until: Instant,
    cancel: watch::Receiver<bool>,
}

impl Attempt {
    fn current(&self) -> Option<()> {
        (!*self.cancel.borrow() && Instant::now() < self.until).then_some(())
    }
}

/// The offer is available once the port is listening. Counts arrive once
/// per offer, including on cancellation. Ready requires both messages.
pub struct Listening {
    pub offer: oneshot::Receiver<Record>,
    pub counts: oneshot::Receiver<Counts>,
    pub ready: oneshot::Receiver<Link>,
}

#[derive(Default)]
pub struct Endpoint {
    ask: Option<Ask>,
    next_ask: Option<Instant>,
    worker: Option<thread::JoinHandle<()>>,
    cancel: Option<watch::Sender<bool>>,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Endpoint {
    /// Retire the current generation. Its sockets are owned by the worker
    /// and a replacement cannot start until it has exited.
    pub fn cancel(&mut self) {
        self.ask = None;
        if let Some(cancel) = self.cancel.take() {
            cancel.send_replace(true);
        }
    }

    fn idle(&self) -> bool {
        self.worker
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
    /// for the given interface. It must return None on any uncertainty.
    pub fn dial(
        &mut self,
        ends: SessionEnds,
        interfaces: &[Interface<'_>],
        default: u32,
        offer: Record,
        bind_network: impl FnOnce(&TcpSocket, u32) -> Option<()> + Send + 'static,
    ) -> Option<oneshot::Receiver<Link>> {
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
            return None;
        }
        let until = ask
            .until
            .min(Instant::now() + Duration::from_secs(seconds.into()));
        self.start(ends, ask_id, until, move |attempt| async move {
            let socket = transport::bound(ask.binding, bind_network)?;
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
        if !self.idle() || self.next_ask.is_some_and(|next| now < next) {
            return None;
        }
        self.next_ask = Some(now + ASK_INTERVAL);
        let binding = mac_address(interfaces, address, route)?;
        let (send_offer, offer) = oneshot::channel();
        let (send, counts) = oneshot::channel();
        let ready = self.start(ends, ask_id, now + LIFETIME, move |attempt| async move {
            let socket = transport::bound(binding, transport::bind_interface)?;
            let report = Report {
                counts: Counts::default(),
                send: Some(send),
            };
            transport::listen(&attempt, socket, address, send_offer, report).await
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
    ) -> Option<oneshot::Receiver<Link>> {
        if !self.idle() || Instant::now() >= until {
            return None;
        }
        self.cancel();
        let (cancel, stop) = watch::channel(false);
        let attempt = Attempt {
            ask_id,
            until,
            cancel: stop.clone(),
        };
        let (ready, receive) = oneshot::channel();
        let worker = thread::Builder::new()
            .name("direct".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(run(ends, stop, until, connect(attempt), ready));
            })
            .ok()?;
        self.worker = Some(worker);
        self.cancel = Some(cancel);
        Some(receive)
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
    let (incoming, reader) = mpsc::channel(1);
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
pub struct Link {
    pub ends: SessionEnds,
    pub reader: mpsc::Receiver<Message>,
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
