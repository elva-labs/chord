//! A platform supplies one kind of socket. A fresh driver owns each identity.
use super::*;
#[cfg(any(
    test,
    feature = "test-support",
    target_os = "macos",
    target_os = "android"
))]
use crate::account_crypto::wire::Platform;
#[cfg(any(test, feature = "test-support", target_os = "android"))]
use crate::relay::direct::addresses::Address;
use std::net::Ipv4Addr;

/// The release switch for both greetings.
pub const ENABLED: bool = true;

#[derive(Clone)]
pub struct Setup {
    pub(crate) host: bool,
    make: Arc<dyn Fn() -> Box<dyn Network> + Send + Sync>,
}

impl Setup {
    pub(crate) fn install(
        &self,
        access: Access,
        pending: Arc<AtomicBool>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Driver {
        Driver::new(Endpoint::default(), (self.make)(), access, pending, wake)
    }

    #[cfg(target_os = "macos")]
    pub fn desktop() -> Self {
        Self {
            host: true,
            make: Arc::new(|| Box::new(Mac)),
        }
    }

    #[cfg(any(test, feature = "test-support", target_os = "android"))]
    pub fn phone(
        read: impl Fn() -> Option<Local> + Send + Sync + 'static,
        prompt: impl Fn(Id) + Send + Sync + 'static,
    ) -> Self {
        let read = Arc::new(read);
        let prompt = Arc::new(prompt);
        Self {
            host: false,
            make: Arc::new(move || {
                Box::new(Android {
                    read: read.clone(),
                    prompt: prompt.clone(),
                    asked: None,
                    reading: None,
                    worker: None,
                    retired: None,
                })
            }),
        }
    }
}

#[cfg(target_os = "macos")]
struct Mac;

#[cfg(target_os = "macos")]
impl Network for Mac {
    fn accepts(&self, peer: Option<Platform>) -> bool {
        peer == Some(Platform::Android)
    }

    fn listen(&self, endpoint: &mut Endpoint, ends: SessionEnds, ask: Record) -> Option<Listening> {
        use crate::relay::direct::{addresses, transport};
        endpoint.select = |endpoint, _, phone| {
            let changes = addresses::Changes::watch().or_else(|| {
                endpoint.note(Direct::Watch);
                None
            })?;
            let binding = addresses::listener(phone).or_else(|| {
                endpoint.note(Direct::Route);
                None
            })?;
            let journal = endpoint.journal.clone();
            let valid = Arc::new(move || {
                let current = changes.unchanged() && addresses::listener(phone) == Some(binding);
                if !current {
                    if let Some(log) = &journal {
                        log.direct(Direct::Changed);
                    }
                }
                current
            });
            endpoint.valid = Some(valid.clone());
            Some(Box::new(move || {
                let socket = transport::bound(binding, transport::bind_interface)?;
                valid().then_some((socket, phone))
            }))
        };
        endpoint.listen(ends, &[], ask)
    }
}

/// A snapshot of the default physical network. Its handle is never sent
/// to the peer or the page.
#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Local {
    pub handle: u64,
    pub index: u32,
    pub ip: Ipv4Addr,
    pub prefix: u8,
    pub others: Vec<Ipv4Addr>,
    pub allowed: bool,
}

#[cfg(any(test, feature = "test-support", target_os = "android"))]
impl Local {
    fn interfaces<T>(
        &self,
        use_it: impl FnOnce(&[crate::relay::direct::addresses::Interface<'_>]) -> Option<T>,
    ) -> Option<T> {
        use crate::relay::direct::addresses::{Interface, Medium};
        if self.handle == 0 {
            return None;
        }
        let current = Interface {
            index: self.index,
            medium: Medium::Wifi,
            tunnel: false,
            point_to_point: false,
            addresses: &[Address {
                ip: self.ip,
                prefix: self.prefix,
            }],
        };
        let others: Vec<_> = self
            .others
            .iter()
            .map(|&ip| Address { ip, prefix: 32 })
            .collect();
        use_it(&[
            current,
            Interface {
                index: 0,
                addresses: &others,
                ..current
            },
        ])
    }
}

#[cfg(any(test, feature = "test-support", target_os = "android"))]
struct Worker {
    jobs: std::sync::mpsc::SyncSender<Box<dyn FnOnce() + Send>>,
    started: Arc<std::sync::Mutex<Option<Instant>>>,
    thread: std::thread::JoinHandle<()>,
    retired: Arc<AtomicBool>,
}

#[cfg(any(test, feature = "test-support", target_os = "android"))]
impl Android {
    // Bridge calls may block in the platform indefinitely. Retire at most
    // one worker, and discard its queued jobs if it eventually returns.
    fn worker(&mut self, now: Instant) -> Option<&Worker> {
        use std::sync::atomic::Ordering;
        if let Some(worker) = &self.worker {
            let stuck = worker
                .started
                .lock()
                .ok()?
                .is_some_and(|at| now.saturating_duration_since(at) >= Duration::from_secs(60));
            if worker.thread.is_finished() {
                self.worker = None;
                self.reading = None;
            } else if stuck {
                if self.retired.as_ref().is_some_and(|old| !old.is_finished()) {
                    return None;
                }
                worker.retired.store(true, Ordering::Release);
                self.retired = Some(self.worker.take()?.thread);
                self.reading = None;
            }
        }
        if self.worker.is_none() {
            let (jobs, queue) = std::sync::mpsc::sync_channel::<Box<dyn FnOnce() + Send>>(1);
            let started = Arc::new(std::sync::Mutex::new(None));
            let running = started.clone();
            let retired = Arc::new(AtomicBool::new(false));
            let stop = retired.clone();
            let thread = std::thread::Builder::new()
                .name("direct-network".into())
                .spawn(move || {
                    for job in queue {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        *running.lock().unwrap() = Some(Instant::now());
                        job();
                        *running.lock().unwrap() = None;
                    }
                })
                .ok()?;
            self.worker = Some(Worker {
                jobs,
                started,
                thread,
                retired,
            });
        }
        self.worker.as_ref()
    }
}

#[cfg(any(test, feature = "test-support", target_os = "android"))]
struct Android {
    read: Arc<dyn Fn() -> Option<Local> + Send + Sync>,
    prompt: Arc<dyn Fn(Id) + Send + Sync>,
    asked: Option<Local>,
    reading: Option<oneshot::Receiver<Option<Local>>>,
    worker: Option<Worker>,
    retired: Option<std::thread::JoinHandle<()>>,
}

#[cfg(any(test, feature = "test-support", target_os = "android"))]
impl Network for Android {
    fn accepts(&self, peer: Option<Platform>) -> bool {
        peer == Some(Platform::Macos)
    }

    fn cancel_ask(&mut self) {
        self.reading = None;
        self.asked = None;
    }

    fn poll_ask(
        &mut self,
        endpoint: &mut Endpoint,
        ends: SessionEnds,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Record>> {
        if self.worker(Instant::now()).is_none() {
            endpoint.note(Direct::Busy);
            return Poll::Ready(None);
        }
        if self.reading.is_none() {
            let (send, receive) = oneshot::channel();
            let read = self.read.clone();
            if self
                .worker
                .as_ref()
                .unwrap()
                .jobs
                .try_send(Box::new(move || {
                    if !send.is_closed() {
                        let _ = send.send(read());
                    }
                }))
                .is_err()
            {
                endpoint.note(Direct::Busy);
                return Poll::Ready(None);
            }
            self.reading = Some(receive);
        }
        let answer = std::task::ready!(Pin::new(self.reading.as_mut().unwrap()).poll(cx));
        self.reading = None;
        let Ok(Some(local)) = answer else {
            return Poll::Ready(None);
        };
        let Some(ask) = local
            .interfaces(|interfaces| endpoint.ask(ends, interfaces, local.index))
            .or_else(|| {
                endpoint.note(Direct::Address);
                None
            })
        else {
            return Poll::Ready(None);
        };
        self.asked = Some(local);
        Poll::Ready(Some(ask))
    }

    fn dial(&self, endpoint: &mut Endpoint, ends: SessionEnds, offer: Record) -> Option<Ready> {
        use crate::relay::direct::addresses::accepts_offer;
        let Record::Offer {
            ask_id, address, ..
        } = offer
        else {
            return None;
        };
        let ask = endpoint.ask.as_ref()?;
        if ask.id != ask_id || ask.ends != ends || tokio::time::Instant::now() >= ask.until {
            endpoint.note(Direct::Stale);
            return None;
        }
        let local = self.asked.as_ref()?.clone();
        let worker = self.worker.as_ref()?.jobs.clone();
        let read = self.read.clone();
        let journal = endpoint.journal.clone();
        if !local.allowed {
            if local
                .interfaces(|interfaces| {
                    accepts_offer(interfaces, local.index, ask.binding, address).then_some(())
                })
                .is_none()
            {
                endpoint.note(Direct::Invalid);
                return None;
            }
            let lease = endpoint.lease.clone()?;
            lease.left()?;
            let until = ask.until;
            let prompt = self.prompt.clone();
            endpoint.ask = None;
            worker
                .try_send(Box::new(move || {
                    if read().as_ref() != Some(&local) {
                        if let Some(log) = journal {
                            log.direct(Direct::Changed);
                        }
                    } else if tokio::time::Instant::now() < until && lease.left().is_some() {
                        prompt(ends.host);
                    }
                }))
                .ok()?;
            return None;
        }
        let until = ask.until;
        let asked = local.clone();
        local.interfaces(|interfaces| {
            endpoint.dial(ends, interfaces, local.index, offer, move |socket, _| {
                // Only the socket worker waits for the Android bridge.
                let (send, answer) = std::sync::mpsc::channel();
                worker
                    .try_send(Box::new(move || {
                        let _ = send.send(read());
                    }))
                    .ok()?;
                if answer
                    .recv_timeout(until.saturating_duration_since(tokio::time::Instant::now()))
                    .ok()??
                    != asked
                {
                    if let Some(log) = &journal {
                        log.direct(Direct::Changed);
                    }
                    return None;
                }
                bind(socket, asked.handle)
            })
        })
    }
}

#[cfg(target_os = "android")]
fn bind(socket: &tokio::net::TcpSocket, handle: u64) -> Option<()> {
    use std::os::fd::AsRawFd;
    #[link(name = "android")]
    extern "C" {
        fn android_setsocknetwork(network: u64, fd: libc::c_int) -> libc::c_int;
    }
    // SAFETY: the live, unconnected socket belongs to the calling worker.
    (unsafe { android_setsocknetwork(handle, socket.as_raw_fd()) } == 0).then_some(())
}

#[cfg(all(any(test, feature = "test-support"), not(target_os = "android")))]
fn bind(_: &tokio::net::TcpSocket, _: u64) -> Option<()> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zeroize::Zeroizing;

    #[test]
    fn one_stuck_bridge_worker_can_be_left_behind() {
        let mut phone = Android {
            read: Arc::new(|| None),
            prompt: Arc::new(|_| {}),
            asked: None,
            reading: None,
            worker: None,
            retired: None,
        };
        let block = |worker: &Worker| {
            let (started, entered) = std::sync::mpsc::channel();
            let (release, wait) = std::sync::mpsc::channel::<()>();
            worker
                .jobs
                .send(Box::new(move || {
                    started.send(()).unwrap();
                    let _ = wait.recv_timeout(Duration::from_secs(30));
                }))
                .unwrap();
            entered.recv_timeout(Duration::from_secs(30)).unwrap();
            release
        };
        let first = block(phone.worker(Instant::now()).unwrap());
        let later = Instant::now() + Duration::from_secs(61);
        let second = block(phone.worker(later).unwrap());
        assert!(phone.worker(later + Duration::from_secs(61)).is_none());
        drop(first);
        phone.retired.take().unwrap().join().unwrap();
        assert!(phone.worker(later + Duration::from_secs(61)).is_some());
        drop(second);
    }

    #[test]
    fn only_a_current_local_offer_can_request_permission() {
        let local = Local {
            handle: 12,
            index: 4,
            ip: Ipv4Addr::new(192, 168, 4, 8),
            prefix: 24,
            others: vec![Ipv4Addr::new(192, 168, 4, 10)],
            allowed: false,
        };
        let prompts = Arc::new(AtomicUsize::new(0));
        let id = Id::from([1; 16]);
        let ends = SessionEnds {
            account: id,
            client: id,
            host: id,
            session: id,
        };
        let session_thread = std::thread::current().id();
        let mut phone = Android {
            read: Arc::new(move || {
                assert_ne!(session_thread, std::thread::current().id());
                Some(local.clone())
            }),
            prompt: {
                let prompts = prompts.clone();
                Arc::new(move |_| {
                    assert_ne!(session_thread, std::thread::current().id());
                    prompts.fetch_add(1, Ordering::Relaxed);
                })
            },
            asked: None,
            reading: None,
            worker: None,
            retired: None,
        };
        assert!(!phone.accepts(Some(Platform::Ios)));
        let mut endpoint = Endpoint::default();
        endpoint.lease = Some(Lease {
            generation: 0,
            peer: id,
            access: Access {
                local: Arc::new(crate::account_store::Access::new(id, id, Arc::new(|| {}))),
                epoch: Default::default(),
                remaining: Arc::new(|| Some(Duration::from_secs(30))),
            },
        });
        let ask = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(poll_fn(|cx| phone.poll_ask(&mut endpoint, ends, cx)))
            .unwrap();
        let Record::Ask { ask_id, .. } = ask else {
            panic!()
        };
        for (ip, stale, expected) in [
            (0, false, 0),
            (8, false, 0),
            (10, false, 0),
            (255, false, 0),
            (9, true, 0),
            (9, false, 1),
            (9, false, 1),
        ] {
            let offer = Record::Offer {
                ask_id: if stale { [0; 16] } else { ask_id },
                link_id: [1; 16],
                secret: Box::new(Zeroizing::new([2; 32])),
                public_key: [3; 32],
                seconds: 15,
                address: std::net::SocketAddrV4::new(Ipv4Addr::new(192, 168, 4, ip), 4000),
            };
            assert!(phone.dial(&mut endpoint, ends, offer).is_none());
            let (done, finished) = std::sync::mpsc::channel();
            phone
                .worker
                .as_ref()
                .unwrap()
                .jobs
                .send(Box::new(move || done.send(()).unwrap()))
                .unwrap();
            finished.recv_timeout(Duration::from_secs(30)).unwrap();
            assert_eq!(prompts.load(Ordering::Relaxed), expected);
        }
    }
}
