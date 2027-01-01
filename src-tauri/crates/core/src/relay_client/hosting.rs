//! This desktop as a host, on the client's own connection: the relay takes
//! one connection per device, so the desktop's client and its host share
//! it, and the client's runner paces what both send. Every frame heard
//! goes to the host as well as to the client; the host answers `open`s and
//! holds the sessions opened to it, each a client of the hub over the
//! desktop's core through a [`Link`]. The host reads its peers from what
//! the client reads of the account.

use std::sync::{mpsc, Arc};
use std::time::Instant;

use chord_link::relay_client::{Event, Hosted, Hosts};

use crate::account_crypto::wire::{CloseReason, Id, Topic};
use crate::relay_client::{Hosting as With, HOST_SLEEPING, RANGE};
use crate::relay_host::host::{Host, Out};
use crate::relay_host::link::{update_answer, Asked, Link};
use crate::relay_host::{Identity, Peers, Status};

/// The answer to a hello asking a desktop to update. The app that asked
/// knows a desktop by these words, so they stay as they are.
pub const DESKTOP_UPDATES: &str =
    "Chord on that machine is the desktop app, which updates itself; update it there";

/// The desktop's hosting, plugged into the client's runner.
#[derive(Default)]
pub struct Desktop {
    /// What it hosts with while it lets itself be opened.
    hosting: Option<Hosting>,
    #[cfg(test)]
    pub(super) delivered: Option<mpsc::Sender<String>>,
}

/// What the desktop hosts with while it lets itself be opened.
struct Hosting {
    core: Arc<crate::Core>,
    account: Id,
    /// What a hello is answered with of the account.
    status: Arc<Status>,
    /// The host, once the client knows who it is and is connected.
    host: Option<Host>,
    link: Link<Event<Desktop>>,
}

fn line_event(session: Id, line: String) -> Event<Desktop> {
    Event::HostLine(session, line)
}

fn gone_event(session: Id) -> Event<Desktop> {
    Event::HostGone(session)
}

/// The same identity again: the host holds its own.
fn copied(me: &Identity) -> Identity {
    Identity {
        account: me.account,
        device: me.device,
        keys: me.keys.clone(),
        aspks: me.aspks.clone(),
    }
}

impl Desktop {
    fn host(&mut self) -> Option<&mut Host> {
        self.hosting.as_mut().and_then(|h| h.host.as_mut())
    }

    fn with_host(&mut self, decide: impl FnOnce(&mut Host) -> Vec<Out>) -> Vec<Out> {
        self.host().map(decide).unwrap_or_default()
    }
}

impl Hosts for Desktop {
    type With = With;
    type Out = Out;

    fn start(&mut self, with: With, events: &mpsc::Sender<Event<Desktop>>) -> bool {
        if self.hosting.is_some() {
            return false;
        }
        let With {
            account,
            served,
            machine,
        } = with;
        let status = Arc::new(Status::default());
        served.host_over_relay(&machine, Arc::clone(&status));
        let core = served.core.clone();
        let link = Link::new(served, events.clone(), line_event, gone_event);
        self.hosting = Some(Hosting {
            core,
            account,
            status,
            host: None,
            link,
        });
        true
    }

    fn stop(&mut self) {
        if let Some(mut hosting) = self.hosting.take() {
            hosting.core.phone_host_closed();
            hosting.link.clear();
        }
    }

    fn hosting(&self) -> bool {
        self.hosting.is_some()
    }

    fn set_renewing(&mut self, renewing: bool) {
        if let Some(host) = self.host() {
            host.set_renewing(renewing);
        }
    }

    fn connected(
        &mut self,
        number: u64,
        unix: u64,
        renewing: bool,
        now: Instant,
    ) -> Option<Vec<Out>> {
        self.host()
            .map(|host| host.connected(number, unix, renewing, now))
    }

    /// Makes the host once the client knows who it is, and hands it the
    /// peers the client read. A host of another device than the one the
    /// client is now closes its sessions and is made again.
    fn sync(
        &mut self,
        me: &Identity,
        peers: &Peers,
        withheld: bool,
        relay: Option<&str>,
        now: Instant,
    ) -> Vec<Out> {
        let Some(hosting) = &mut self.hosting else {
            return Vec::new();
        };
        // A new identity may reach the runner before the desktop closes the old host.
        if hosting.account != me.account {
            hosting.core.phone_host_closed();
            hosting.link.clear();
            hosting.host = None;
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(mut old) = hosting
            .host
            .take_if(|host| host.identity().device != me.device)
        {
            out.extend(old.close_all(CloseReason::Removed, now));
        }
        hosting.status.set_identity(&me.account, &me.device, relay);
        let host = hosting.host.get_or_insert_with(|| {
            Host::new(copied(me), peers.clone(), RANGE, env!("CARGO_PKG_VERSION"))
                .on_shared_connection()
        });
        hosting.core.phone_peers(peers);
        host.set_aspks(me.aspks.clone());
        out.extend(host.set_peers(peers.clone(), withheld, now));
        out
    }

    fn install_direct(&mut self, driver: crate::relay::direct::driver::Driver) {
        if let Some(host) = self.host() {
            host.direct = Some(driver);
        }
    }

    fn drive(&mut self, change: Option<crate::relay::direct::driver::Change>) -> Vec<Out> {
        self.with_host(|host| host.drive(change))
    }

    fn heard(
        &mut self,
        topic: &Topic,
        frame: &[u8],
        now: Instant,
        unix: u64,
        delivered: &mut Option<Id>,
    ) -> Vec<Out> {
        self.with_host(|host| host.heard_reporting(topic, frame, now, unix, delivered))
    }

    fn line(&mut self, session: Id, line: &str, now: Instant) -> Vec<Out> {
        self.with_host(|host| host.send(session, line, now))
    }

    fn gone(&mut self, session: Id, now: Instant) -> Vec<Out> {
        let Some(hosting) = &mut self.hosting else {
            return Vec::new();
        };
        hosting.link.detach(session);
        match hosting.host.as_mut() {
            Some(host) => host.client_gone(session, now),
            None => Vec::new(),
        }
    }

    fn close_all(&mut self, reason: CloseReason, now: Instant) -> Vec<Out> {
        self.with_host(|host| host.close_all(reason, now))
    }

    fn leave_broker(&mut self, now: Instant) -> Vec<Out> {
        self.with_host(|host| host.leave_broker(now))
    }

    fn let_go(&mut self) {
        if let Some(hosting) = &mut self.hosting {
            hosting.link.clear();
        }
    }

    fn withhold(&mut self, now: Instant) -> Vec<Out> {
        self.with_host(|host| host.withhold(now))
    }

    fn disconnect(&mut self, device: &Id, now: Instant) -> Vec<Out> {
        self.with_host(|host| host.close_device(device, CloseReason::Done, now))
    }

    fn sleeping(&mut self, now: Instant) -> Vec<Out> {
        let line = serde_json::json!({ "event": HOST_SLEEPING, "payload": {} }).to_string();
        self.with_host(|host| host.announce(&line, now))
    }

    fn poll(&mut self, now: Instant, drained: Instant) -> Vec<Out> {
        self.with_host(|host| host.poll_through(now, drained))
    }

    fn deadline(&mut self, now: Instant) -> Option<Instant> {
        self.host().and_then(|host| host.deadline(now))
    }

    fn disconnected(&mut self, now: Instant) {
        if let Some(host) = self.host() {
            host.disconnected(now);
        }
    }

    fn waiting(&self, now: Instant) -> Option<usize> {
        self.hosting
            .as_ref()
            .and_then(|h| h.host.as_ref())
            .and_then(|host| host.waiting(now))
    }

    fn take_waiting(&mut self, now: Instant) -> Option<(Option<Id>, Vec<u8>)> {
        self.host().and_then(|host| host.take_waiting(now))
    }

    fn apply(&mut self, out: Out) -> Hosted {
        match out {
            Out::Publish { to, frame } => Hosted::Publish { to, frame },
            Out::Attach { session, peer } => {
                if let Some(hosting) = &mut self.hosting {
                    hosting.link.attach(session, peer);
                }
                Hosted::Attached
            }
            Out::Lines { session, lines } => {
                #[cfg(test)]
                if let Some(delivered) = &self.delivered {
                    for line in &lines {
                        let _ = delivered.send(line.clone());
                    }
                }
                // A desktop restarts for nobody, so a hello asking for it
                // is served as any other, and its app updates itself, so a
                // hello asking for that is refused.
                if let Some(hosting) = &mut self.hosting {
                    let fresh = hosting.link.fresh(session);
                    if let Some(Asked::Update(id)) = hosting.link.lines(session, lines) {
                        hosting.link.answer(session)(update_answer(
                            &id,
                            Err(DESKTOP_UPDATES.to_string()),
                        ));
                    }
                    if fresh {
                        return Hosted::Attached;
                    }
                }
                Hosted::Done
            }
            Out::Silent(session) => {
                if let Some(hosting) = &mut self.hosting {
                    hosting.link.detach(session);
                }
                Hosted::Ended(chord_link::relay::journal::Event::SessionSilent)
            }
            Out::Detach { session, end } => {
                if let Some(hosting) = &mut self.hosting {
                    hosting.link.detach(session);
                }
                Hosted::Ended(end)
            }
            Out::ReadRemovals { from, head } => Hosted::ReadRemovals { from, head },
            Out::ReadDevices => Hosted::ReadDevices,
        }
    }

    /// Which devices are attached, said to what a hello is answered with.
    fn session_count(&mut self) -> usize {
        self.host().map_or(0, |h| h.session_count())
    }
    fn attached(&mut self) -> Vec<(Id, usize)> {
        let attached = self
            .hosting
            .as_ref()
            .and_then(|h| h.host.as_ref())
            .map(Host::attached)
            .unwrap_or_default();
        if let Some(hosting) = &self.hosting {
            hosting.status.set_attached(&attached);
        }
        attached
    }
}
