//! Only the socket addresses are translated. The record codec still sees
//! private addresses and the proof travels over a real loopback TLS stream.
use super::*;
use crate::relay::direct::addresses::{Address, Interface, Medium};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::task::Wake;
use tokio::net::TcpSocket;

const PHONE: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 7);
const MAC: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 8);

#[derive(Default)]
pub struct State {
    pub workers: AtomicUsize,
    pub sockets: AtomicUsize,
    pub addresses: AtomicUsize,
    pub asks: AtomicUsize,
    pub offers: AtomicUsize,
    pub listens: AtomicUsize,
    pub dials: AtomicUsize,
    pub linked: AtomicBool,
    pub submissions: AtomicUsize,
    pub failures: AtomicUsize,
    pub hold_offer: AtomicBool,
    pub hold_ready: AtomicBool,
    pub proved: AtomicBool,
    pub hold_dial: AtomicBool,
    pub dialled: AtomicBool,
    pub fail: AtomicBool,
    pub advance: AtomicUsize,
    pub wake: tokio::sync::Notify,
}

pub type TestNetwork = Arc<State>;

pub(in crate::relay::direct) struct Count<'a>(&'a AtomicUsize);
impl Drop for Count<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

impl State {
    pub(in crate::relay::direct) fn worker(&self) -> Count<'_> {
        self.workers.fetch_add(1, SeqCst);
        Count(&self.workers)
    }
    pub(in crate::relay::direct) fn sockets(&self) -> Count<'_> {
        self.sockets.fetch_add(1, SeqCst);
        Count(&self.sockets)
    }
}

struct Signal(Box<dyn Fn() + Send + Sync>);
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }
}

impl Driver {
    pub(crate) fn testing(
        network: TestNetwork,
        access: Access,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let mut endpoint = Endpoint::default();
        endpoint.testing = Some(network.clone());
        endpoint.select = |_, ip| {
            (ip == PHONE).then(|| {
                Box::new(|| {
                    let socket = TcpSocket::new_v4().ok()?;
                    socket.bind((Ipv4Addr::LOCALHOST, 0).into()).ok()?;
                    Some((socket, Ipv4Addr::LOCALHOST))
                }) as super::super::Bind
            })
        };
        Self {
            endpoint,
            network: Box::new(network),
            access,
            wake: Waker::from(Arc::new(Signal(Box::new(wake)))),
            selected: None,
            generation: 0,
            foreground: true,
            request: None,
            retry: None,
            delay: super::super::ASK_INTERVAL,
            current: None,
            until: None,
            offer: None,
            ready: None,
            live: None,
        }
    }
}

fn interfaces() -> [Interface<'static>; 1] {
    [Interface {
        index: 1,
        medium: Medium::Wifi,
        tunnel: false,
        point_to_point: false,
        addresses: &[Address {
            ip: PHONE,
            prefix: 24,
        }],
    }]
}

impl Network for TestNetwork {
    fn ask(&self, endpoint: &mut Endpoint, ends: SessionEnds) -> Option<Record> {
        self.addresses.fetch_add(1, SeqCst);
        self.asks.fetch_add(1, SeqCst);
        endpoint.ask(ends, &interfaces(), 1)
    }
    fn listen(&self, endpoint: &mut Endpoint, ends: SessionEnds, ask: Record) -> Option<Listening> {
        self.addresses.fetch_add(1, SeqCst);
        let listening = endpoint.listen(ends, &[], ask)?;
        self.listens.fetch_add(1, SeqCst);
        Some(listening)
    }
    fn offer(&self, mut offer: Record) -> Record {
        self.offers.fetch_add(1, SeqCst);
        if let Record::Offer { address, .. } = &mut offer {
            address.set_ip(MAC);
        }
        offer
    }
    fn dial(&self, endpoint: &mut Endpoint, ends: SessionEnds, offer: Record) -> Option<Ready> {
        let ready = endpoint.dial(ends, &interfaces(), 1, offer, |_, _| Some(()))?;
        self.dials.fetch_add(1, SeqCst);
        Some(ready)
    }
}
