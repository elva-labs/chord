//! This desktop as a host, on the client's own connection: the relay takes
//! one connection per device, so the desktop's client and its host share
//! it. Every frame heard goes to the host as well as to the client; the
//! host answers `open`s and holds the sessions opened to it, each a client
//! of the hub over the desktop's core through a [`Link`]. The host reads
//! its peers from what the client reads of the account.

use std::sync::Arc;
use std::time::Instant;

use crate::account_crypto::wire::{CloseReason, Id, Topic};
use crate::relay_client::{Hosting as With, HOST_SLEEPING, RANGE};
use crate::relay_host::host::{Host, Identity, Out};
use crate::relay_host::link::{update_answer, Asked, Link};
use crate::relay_host::Status;

use super::{lock, unix_now, Event, Running};

/// The answer to a hello asking a desktop to update. The app that asked
/// knows a desktop by these words, so they stay as they are.
pub const DESKTOP_UPDATES: &str =
    "Chord on that machine is the desktop app, which updates itself; update it there";

/// What the desktop hosts with while it lets itself be opened.
pub(super) struct Hosting {
    /// What a hello is answered with of the account.
    status: Arc<Status>,
    /// The host, once the client knows who it is and is connected.
    host: Option<Host>,
    link: Link<Event>,
}

fn line_event(session: Id, line: String) -> Event {
    Event::HostLine(session, line)
}

fn gone_event(session: Id) -> Event {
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

impl Running {
    /// Starts hosting with `with`, or with `None` stops, closing every
    /// session opened here. While connected, the other devices hear at
    /// once whether this one may be opened.
    pub(super) fn set_hosting(&mut self, with: Option<With>) {
        let now = Instant::now();
        match with {
            Some(With { served, machine }) => {
                if self.hosting.is_some() {
                    return;
                }
                let status = Arc::new(Status::default());
                served.host_over_relay(&machine, Arc::clone(&status));
                let link = Link::new(served, self.events.clone(), line_event, gone_event);
                self.hosting = Some(Hosting {
                    status,
                    host: None,
                    link,
                });
                self.sync_host();
            }
            None => {
                let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
                    Some(host) => host.close_all(CloseReason::NotAllowed, now),
                    None => Vec::new(),
                };
                self.apply_host(out);
                if let Some(mut hosting) = self.hosting.take() {
                    hosting.link.clear();
                }
                self.share_attached();
            }
        }
        if let Some(number) = self.up.as_ref().map(|up| up.number) {
            self.say_here(number, false);
        }
    }

    /// Says to every device that this one is here: as a host that may be
    /// opened while it hosts, asking each to answer unless `renewing`, else
    /// as a client, asking each to answer.
    pub(super) fn say_here(&mut self, number: u64, renewing: bool) {
        let now = Instant::now();
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.connected(number, unix_now(), renewing, now),
            None => {
                self.ask(number);
                return;
            }
        };
        self.apply_host(out);
    }

    /// Makes the host once the client knows who it is, and hands it the
    /// peers the client read. A host of another device than the one the
    /// client is now closes its sessions and is made again.
    pub(super) fn sync_host(&mut self) {
        let now = Instant::now();
        let Some(me) = &self.me else { return };
        let Some(hosting) = &mut self.hosting else {
            return;
        };
        let mut out = Vec::new();
        if let Some(mut old) = hosting
            .host
            .take_if(|host| host.identity().device != me.device)
        {
            out.extend(old.close_all(CloseReason::Removed, now));
        }
        hosting.status.set_identity(
            &me.account,
            &me.device,
            self.up.as_ref().map(|up| up.config.host.as_str()),
        );
        let host = hosting.host.get_or_insert_with(|| {
            Host::new(
                copied(me),
                self.peers.clone(),
                RANGE,
                env!("CARGO_PKG_VERSION"),
            )
        });
        host.set_aspks(me.aspks.clone());
        out.extend(host.set_peers(self.peers.clone(), self.withheld, now));
        self.apply_host(out);
    }

    /// A frame the connection heard, for the host.
    pub(super) fn host_heard(&mut self, topic: &Topic, frame: &[u8], now: Instant) {
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.heard(topic, frame, now, unix_now()),
            None => return,
        };
        self.apply_host(out);
    }

    /// A line the hub wrote to a hosted session's client.
    pub(super) fn host_line(&mut self, session: Id, line: &str, now: Instant) {
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.send(session, line, now),
            None => return,
        };
        self.apply_host(out);
    }

    /// A hosted session's client left the hub.
    pub(super) fn host_gone(&mut self, session: Id, now: Instant) {
        let Some(hosting) = &mut self.hosting else {
            return;
        };
        hosting.link.detach(session);
        let out = match hosting.host.as_mut() {
            Some(host) => host.client_gone(session, now),
            None => return,
        };
        self.apply_host(out);
    }

    /// Ends every hosted session with `reason`.
    pub(super) fn host_close_all(&mut self, reason: CloseReason, now: Instant) {
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.close_all(reason, now),
            None => return,
        };
        self.apply_host(out);
    }

    /// Ends every hosted session, saying this machine's Chord is quitting,
    /// and lets go of their clients of the hub.
    pub(super) fn host_quit(&mut self, now: Instant) {
        self.host_close_all(CloseReason::Quitting, now);
        if let Some(hosting) = &mut self.hosting {
            hosting.link.clear();
        }
    }

    /// Accepts no session and closes those open, as while a removal
    /// another device holds is not checked yet.
    pub(super) fn host_withhold(&mut self, now: Instant) {
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.withhold(now),
            None => return,
        };
        self.apply_host(out);
    }

    /// Closes the sessions `device` has open here.
    pub(super) fn host_disconnect(&mut self, device: &Id, now: Instant) {
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.close_device(device, CloseReason::Done, now),
            None => return,
        };
        self.apply_host(out);
    }

    /// Tells every hosted session this machine is going to sleep.
    pub(super) fn host_sleeping(&mut self, now: Instant) {
        let line = serde_json::json!({ "event": HOST_SLEEPING, "payload": {} }).to_string();
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.announce(&line, now),
            None => return,
        };
        self.apply_host(out);
    }

    /// What the host has due at `now`.
    pub(super) fn host_poll(&mut self, now: Instant) {
        let out = match self.hosting.as_mut().and_then(|h| h.host.as_mut()) {
            Some(host) => host.poll(now),
            None => return,
        };
        self.apply_host(out);
    }

    /// When the host next has something due.
    pub(super) fn host_deadline(&mut self, now: Instant) -> Option<Instant> {
        self.hosting
            .as_mut()
            .and_then(|h| h.host.as_mut())
            .and_then(|host| host.deadline(now))
    }

    /// Carries out what the host decided.
    fn apply_host(&mut self, out: Vec<Out>) {
        let mut attached = false;
        for item in out {
            match item {
                Out::Publish { to, frame } => {
                    if let Some(up) = &self.up {
                        let _ = up.connection.publish(to, frame);
                    }
                }
                Out::Attach { session, .. } => {
                    if let Some(hosting) = &mut self.hosting {
                        hosting.link.attach(session);
                    }
                    attached = true;
                }
                Out::Lines { session, lines } => {
                    // A desktop restarts for nobody, so a hello asking for
                    // it is served as any other, and its app updates
                    // itself, so a hello asking for that is refused.
                    if let Some(hosting) = &mut self.hosting {
                        if let Some(Asked::Update(id)) = hosting.link.lines(session, lines) {
                            hosting.link.answer(session)(update_answer(
                                &id,
                                Err(DESKTOP_UPDATES.to_string()),
                            ));
                        }
                    }
                }
                Out::Detach { session } => {
                    if let Some(hosting) = &mut self.hosting {
                        hosting.link.detach(session);
                    }
                    attached = true;
                }
                Out::ReadRemovals { from, head } => self.reread(Some((from, head))),
                Out::ReadDevices => {
                    if self.peers_read.elapsed() >= super::REREAD_SOONEST {
                        self.reread(None);
                    }
                }
            }
        }
        if attached {
            self.share_attached();
        }
    }

    /// Shares which devices are attached, and says so where it changed.
    fn share_attached(&mut self) {
        let attached = self
            .hosting
            .as_ref()
            .and_then(|h| h.host.as_ref())
            .map(Host::attached)
            .unwrap_or_default();
        if let Some(hosting) = &self.hosting {
            hosting.status.set_attached(&attached);
        }
        let changed = {
            let mut shared = lock(&self.shared);
            let changed = shared.attached != attached;
            shared.attached = attached;
            changed
        };
        if changed {
            (self.changed)();
        }
    }
}
