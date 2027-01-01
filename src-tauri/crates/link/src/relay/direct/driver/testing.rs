//! Only the socket addresses are translated. The record codec still sees
//! private addresses and the proof travels over a real TLS stream to the same machine.
use super::*;
use crate::relay::direct::addresses::{Address, Interface, Medium};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};

use tokio::net::TcpSocket;

const PHONE: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 7);
const MAC: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 8);

#[derive(Default)]
pub struct State {
    pub local: std::sync::OnceLock<crate::relay::direct::addresses::Binding>,
    pub workers: AtomicUsize,
    pub sockets: AtomicUsize,
    pub addresses: AtomicUsize,
    pub asks: AtomicUsize,
    pub offers: AtomicUsize,
    pub listens: AtomicUsize,
    pub dials: AtomicUsize,
    pub permissions: AtomicUsize,
    pub finishes: AtomicUsize,
    pub probes: AtomicUsize,
    pub linked: AtomicBool,
    pub submissions: AtomicUsize,
    pub confirmed: AtomicU64,
    pub received: AtomicU64,
    pub cut_at_part: AtomicBool,
    pub failures: AtomicUsize,
    pub hold_offer: AtomicBool,
    pub hold_ready: AtomicBool,
    pub proof_stop: std::sync::Mutex<Option<tokio::sync::watch::Receiver<bool>>>,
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
    pub(in crate::relay::direct) fn sockets(&self) -> Sockets<'_> {
        Sockets(&self.sockets)
    }
}

pub(in crate::relay::direct) struct Sockets<'a>(&'a AtomicUsize);
impl Drop for Sockets<'_> {
    fn drop(&mut self) {
        // The worker has dropped its runtime and still holds the sole socket permit.
        self.0.store(0, SeqCst);
    }
}

impl Driver {
    pub(super) fn test_turn(&mut self, paths: &mut Paths, now: Instant) -> Result<(), Stop> {
        if let Some(test) = &self.endpoint.testing {
            let advance = Duration::from_secs(test.advance.swap(0, SeqCst) as u64);
            for at in [
                &mut self.until,
                &mut self.request,
                &mut self.retry,
                &mut self.asked_at,
            ]
            .into_iter()
            .flatten()
            {
                *at -= advance;
            }
            if let Some(at) = &mut self.endpoint.next_ask {
                *at -= advance;
            }
            // The host can still be draining a previous session on the relay.
            if self
                .current
                .is_none_or(|ends| ends == *paths.session().keys().ends())
            {
                test.linked.store(paths.direct(), SeqCst);
                test.confirmed.store(paths.confirmed_through(), SeqCst);
            }
            if paths.linked() && test.fail.swap(false, SeqCst) {
                paths.failed(now)?;
            }
        }
        Ok(())
    }

    pub(crate) fn probe(&self) {
        if let Some(test) = &self.endpoint.testing {
            test.probes.fetch_add(1, SeqCst);
        }
    }
    pub(crate) fn testing(
        network: TestNetwork,
        access: Access,
        pending: Arc<AtomicBool>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let mut endpoint = Endpoint::default();
        endpoint.testing = Some(network.clone());
        endpoint.select = |_, interfaces, ip| {
            if let Some(local) = interfaces.first() {
                use crate::relay::direct::{addresses::Binding, transport};
                // Darwin delivers traffic to the machine's own private IP
                // through lo0 even when the dial is scoped to Ethernet.
                #[cfg(target_os = "macos")]
                let index = unsafe { libc::if_nametoindex(c"lo0".as_ptr()) };
                #[cfg(not(target_os = "macos"))]
                let index = local.index;
                let binding = Binding {
                    interface: index,
                    address: *local.addresses.first()?,
                };
                return Some(Box::new(move || {
                    Some((
                        transport::bound(binding, transport::bind_interface)?,
                        binding.address.ip,
                    ))
                }));
            }
            (ip == PHONE).then(|| {
                Box::new(|| {
                    let socket = TcpSocket::new_v4().ok()?;
                    socket.bind((Ipv4Addr::LOCALHOST, 0).into()).ok()?;
                    Some((socket, Ipv4Addr::LOCALHOST))
                }) as super::super::Bind
            })
        };
        Self::new(endpoint, Box::new(network), access, pending, wake)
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
    fn poll_ask(
        &mut self,
        endpoint: &mut Endpoint,
        ends: SessionEnds,
        _: &mut Context<'_>,
    ) -> Poll<Option<Record>> {
        self.addresses.fetch_add(1, SeqCst);
        self.asks.fetch_add(1, SeqCst);
        Poll::Ready(endpoint.ask(ends, &interfaces(), 1))
    }
    fn listen(&self, endpoint: &mut Endpoint, ends: SessionEnds, ask: Record) -> Option<Listening> {
        self.addresses.fetch_add(1, SeqCst);
        let local = self.local.get().map(|binding| Interface {
            index: binding.interface,
            addresses: std::slice::from_ref(&binding.address),
            ..interfaces()[0]
        });
        let listening = endpoint.listen(ends, local.as_slice(), ask)?;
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
        let test = self.clone();
        let ready = endpoint.dial(ends, &interfaces(), 1, offer, move |socket, _| {
            if let Some(binding) = test.local.get() {
                super::super::transport::bind_interface(socket, binding.interface)?;
            }
            test.permissions.fetch_add(1, SeqCst);
            Some(())
        })?;
        self.dials.fetch_add(1, SeqCst);
        Some(ready)
    }
}

#[test]
fn a_new_trigger_waits_for_backoff_and_a_network_change_resets_it() {
    let now = Instant::now();
    let id = Id::from([5; 16]);
    let access = Access {
        local: Arc::new(crate::account_store::Access::new(id, id, Arc::new(|| {}))),
        epoch: Default::default(),
        remaining: Arc::new(|| Some(Duration::from_secs(600))),
    };
    let mut driver = Driver::testing(TestNetwork::default(), access, Default::default(), || {});
    driver.select(id, now);
    for seconds in [10, 20, 40, 80, 160, 320, 600, 600] {
        driver.request = None;
        driver.failed(now, Direct::Lost);
        assert!(driver.deadline().is_none());
        driver.change(Change::Foreground, now);
        assert_eq!(driver.deadline(), Some(now + Duration::from_secs(seconds)));
    }
    driver.change(Change::Network, now);
    assert_eq!(driver.deadline(), Some(now));
    driver.failed(now, Direct::Lost);
    driver.change(Change::Foreground, now);
    assert_eq!(driver.deadline(), Some(now + Duration::from_secs(10)));
}

#[test]
fn resume_retires_authority_before_the_runner_handles_the_event() {
    let id = Id::from([4; 16]);
    let access = Access {
        local: Arc::new(crate::account_store::Access::new(id, id, Arc::new(|| {}))),
        epoch: Default::default(),
        remaining: Arc::new(|| Some(Duration::from_secs(1))),
    };
    let lease = Lease {
        generation: 0,
        access,
        peer: id,
    };
    assert!(lease.left().is_some());
    lease.access.epoch.fetch_add(1, SeqCst);
    assert!(lease.left().is_none());
}
