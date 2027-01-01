//! The runner's side of its hosting: every frame heard goes to the
//! hosting as well as to the client, and what the hosting decides is
//! carried out here, on the client's own connection. What the hosting
//! queues to send is taken by the runner's flush, in turn with the
//! client's frames. The hosting reads its peers from what the client
//! reads of the account.

use std::time::Instant;

use crate::account_crypto::wire::{CloseReason, Id, Topic};

use super::{lock, unix_now, Hosted, Hosts, Running};

impl<H: Hosts> Running<H> {
    /// Starts hosting with `with`, or with `None` stops, closing every
    /// session opened here. While connected, the other devices hear at
    /// once whether this one may be opened.
    pub(super) fn set_hosting(&mut self, with: Option<H::With>) {
        let now = Instant::now();
        match with {
            Some(with) => {
                if !self.host.start(with, &self.events) {
                    return;
                }
                self.sync_host();
            }
            None => {
                // The closes are published at once, before the hosting
                // stops and drops what waits.
                self.host_close_all(CloseReason::NotAllowed, now);
                self.host.stop();
                self.stop_host_driver();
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
        let Some(out) = self.host.connected(number, unix_now(), renewing, now) else {
            self.ask(number);
            return;
        };
        self.apply_host(out);
    }

    /// Tells the hosting who the client is once it knows, and the peers it
    /// read.
    pub(super) fn sync_host(&mut self) {
        let now = Instant::now();
        let Some(me) = &self.me else { return };
        let relay = self.up.as_ref().map(|up| up.config.host.as_str());
        let out = self.host.sync(me, &self.peers, self.withheld, relay, now);
        self.install_drivers();
        self.apply_host(out);
    }

    /// A frame the connection heard, for the hosting.
    pub(super) fn host_heard(&mut self, topic: &Topic, frame: &[u8], now: Instant, seq: u64) {
        let mut delivered = None;
        let out = self
            .host
            .heard(topic, frame, now, unix_now(), &mut delivered);
        if let Some(peer) = delivered.filter(|_| seq == self.seq) {
            self.recovery.data.insert(peer, now);
        }
        self.apply_host(out);
    }

    /// A line for a hosted session.
    pub(super) fn host_line(&mut self, session: Id, line: &str, now: Instant) {
        let out = self.host.line(session, line, now);
        self.apply_host(out);
    }

    /// A hosted session's far end is gone here.
    pub(super) fn host_gone(&mut self, session: Id, now: Instant) {
        let out = self.host.gone(session, now);
        self.apply_host(out);
    }

    /// Ends every hosted session with `reason`.
    pub(super) fn host_close_all(&mut self, reason: CloseReason, now: Instant) {
        let out = self.host.close_all(reason, now);
        self.apply_host(out);
    }

    /// Ends every hosted session, saying this machine's Chord is quitting,
    /// and lets go of what they were carried to.
    pub(super) fn host_quit(&mut self, now: Instant) {
        self.host_close_all(CloseReason::Quitting, now);
        self.host.let_go();
    }

    /// Accepts no session and closes those open, as while a removal
    /// another device holds is not checked yet.
    pub(super) fn host_withhold(&mut self, now: Instant) {
        let out = self.host.withhold(now);
        self.apply_host(out);
    }

    /// Closes the sessions `device` has open here.
    pub(super) fn host_disconnect(&mut self, device: &Id, now: Instant) {
        let out = self.host.disconnect(device, now);
        self.apply_host(out);
    }

    /// Tells every hosted session this machine is going to sleep.
    pub(super) fn host_sleeping(&mut self, now: Instant) {
        let out = self.host.sleeping(now);
        self.apply_host(out);
    }

    /// What the hosting has due at `now`.
    pub(super) fn host_poll(&mut self, now: Instant) {
        self.host_poll_through(now, now);
    }

    pub(super) fn host_poll_through(&mut self, now: Instant, drained: Instant) {
        let out = self.host.poll(now, drained);
        self.apply_host(out);
    }

    /// When the hosting next has something due.
    pub(super) fn host_deadline(&mut self, now: Instant) -> Option<Instant> {
        self.host.deadline(now)
    }

    /// Carries out what the hosting decided.
    pub(super) fn apply_host(&mut self, out: Vec<H::Out>) {
        let mut attached = false;
        for item in out {
            match self.host.apply(item) {
                Hosted::Publish { to, frame } => {
                    let _ = self.publish_at_once(to, frame);
                }
                Hosted::Attached => attached = true,
                Hosted::Ended(reason) => {
                    self.journal.record(reason);
                    attached = true;
                }
                Hosted::ReadRemovals { from, head } => self.reread(super::Read::Head(from, head)),
                Hosted::ReadDevices => {
                    if self.peers_read.elapsed() >= super::REREAD_SOONEST {
                        self.reread(super::Read::Refresh);
                    }
                }
                Hosted::Done => {}
            }
        }
        if attached {
            self.share_attached();
        }
    }

    /// Shares which devices are attached, and says so where it changed.
    fn share_attached(&mut self) {
        let attached = self.host.attached();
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
