//! The seam between the client's runner and a device's hosting. The relay
//! takes one connection per device, so a device that lets the account's
//! other machines open it hosts on its client's connection: the runner
//! hands its hosting every frame heard and every turn of its own, and
//! carries out what the hosting decides. The hosting queues what it has to
//! send, and the runner takes it from the queue at the pace of the one
//! connection, in turn with what the client sends. A device that never
//! hosts runs with [`NoHost`].

use std::convert::Infallible;
use std::sync::mpsc;
use std::time::Instant;

use crate::account_crypto::wire::{CloseReason, Id, RemovalHead, Topic};

use super::{Event, Identity, Peers};

/// What the runner carries out of what its hosting decided.
pub enum Hosted {
    /// Publish `frame` at once to one device, or to every device of the
    /// account, ahead of what waits.
    Publish { to: Option<Id>, frame: Vec<u8> },
    /// Which devices are attached may have changed.
    Attached,
    /// A hosted session ended, with a fixed diagnostic reason.
    Ended(crate::relay::journal::Event),
    /// Read the removal log until it holds `head`, as `from` said it does.
    ReadRemovals { from: Id, head: RemovalHead },
    /// Read the device list again, unless it was read a moment ago.
    ReadDevices,
    /// Nothing more.
    Done,
}

/// A device's hosting, run by the client's runner on its thread. Every
/// call that decides something returns what it decided, as `Out`s, which
/// the runner hands back one by one to [`apply`](Hosts::apply) and then
/// carries out, so that what it carries out may call into the hosting
/// again. While the device does not host, every call decides nothing.
pub trait Hosts: Send + 'static {
    /// What hosting starts with.
    type With: Send + 'static;
    /// What the hosting decides.
    type Out;

    /// Starts hosting with `with`, sending what comes back from the
    /// sessions on `events`. Says false, starting nothing, while it hosts
    /// already.
    fn start(&mut self, with: Self::With, events: &mpsc::Sender<Event<Self>>) -> bool
    where
        Self: Sized;
    /// Stops hosting, once every session here was closed.
    fn stop(&mut self);
    /// Whether it hosts.
    fn hosting(&self) -> bool;
    /// The connection numbered `number` came up, at `unix` seconds since
    /// the epoch: says it is here, asking every device to answer unless
    /// `renewing`. `None` while it does not host, when the runner says it
    /// is here as a client.
    fn connected(
        &mut self,
        number: u64,
        unix: u64,
        renewing: bool,
        now: Instant,
    ) -> Option<Vec<Self::Out>>;
    /// The device is `me`, may be opened by `peers`, and accepts no session
    /// while `withheld`; `relay` is the relay host it is connected to.
    fn sync(
        &mut self,
        me: &Identity,
        peers: &Peers,
        withheld: bool,
        relay: Option<&str>,
        now: Instant,
    ) -> Vec<Self::Out>;
    fn install_direct(&mut self, _driver: crate::relay::direct::driver::Driver) {}
    fn drive(&mut self, _change: Option<crate::relay::direct::driver::Change>) -> Vec<Self::Out> {
        Vec::new()
    }

    /// A frame the connection heard.
    fn heard(
        &mut self,
        topic: &Topic,
        frame: &[u8],
        now: Instant,
        unix: u64,
        delivered: &mut Option<Id>,
    ) -> Vec<Self::Out>;
    /// A line for a hosted session.
    fn line(&mut self, session: Id, line: &str, now: Instant) -> Vec<Self::Out>;
    /// A hosted session's far end is gone here.
    fn gone(&mut self, session: Id, now: Instant) -> Vec<Self::Out>;
    /// Ends every hosted session with `reason`.
    fn close_all(&mut self, reason: CloseReason, now: Instant) -> Vec<Self::Out>;
    /// End hosted sessions before leaving their broker.
    fn leave_broker(&mut self, now: Instant) -> Vec<Self::Out> {
        self.close_all(CloseReason::Expired, now)
    }
    /// Lets go of what every hosted session was carried to.
    fn let_go(&mut self);
    /// Accepts no session and closes those open.
    fn withhold(&mut self, now: Instant) -> Vec<Self::Out>;
    /// Closes the sessions `device` has open here.
    fn disconnect(&mut self, device: &Id, now: Instant) -> Vec<Self::Out>;
    /// Tells every hosted session the device is going to sleep.
    fn sleeping(&mut self, now: Instant) -> Vec<Self::Out>;
    /// What is due at `now`, with incoming events handled through `drained`.
    fn poll(&mut self, now: Instant, drained: Instant) -> Vec<Self::Out>;
    /// When something is next due, leaving out the frames waiting to be
    /// published.
    fn deadline(&mut self, now: Instant) -> Option<Instant>;
    /// The size of the frame waiting to be published next.
    fn waiting(&self, now: Instant) -> Option<usize>;
    /// Credential preparation may outlast the old relay connection.
    fn set_renewing(&mut self, _renewing: bool) {}
    /// The connection dropped. A failed retry does not start a new outage.
    fn disconnected(&mut self, _now: Instant) {}
    /// Takes the frame waiting to be published next, published at `now`,
    /// with the device it goes to, or `None` for every device.
    fn take_waiting(&mut self, now: Instant) -> Option<(Option<Id>, Vec<u8>)>;
    /// Carries out the part of `out` that is the hosting's own, and says
    /// what the runner is to carry out.
    fn apply(&mut self, out: Self::Out) -> Hosted;
    /// The devices attached, each with how many sessions.
    fn attached(&mut self) -> Vec<(Id, usize)>;
    fn session_count(&mut self) -> usize {
        self.attached().iter().map(|(_, n)| n).sum()
    }
}

/// The hosting of a device that never hosts.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoHost;

impl Hosts for NoHost {
    type With = Infallible;
    type Out = Infallible;

    fn start(&mut self, with: Infallible, _: &mpsc::Sender<Event<Self>>) -> bool {
        match with {}
    }
    fn stop(&mut self) {}
    fn hosting(&self) -> bool {
        false
    }
    fn connected(&mut self, _: u64, _: u64, _: bool, _: Instant) -> Option<Vec<Infallible>> {
        None
    }
    fn sync(
        &mut self,
        _: &Identity,
        _: &Peers,
        _: bool,
        _: Option<&str>,
        _: Instant,
    ) -> Vec<Infallible> {
        Vec::new()
    }
    fn heard(
        &mut self,
        _: &Topic,
        _: &[u8],
        _: Instant,
        _: u64,
        _: &mut Option<Id>,
    ) -> Vec<Infallible> {
        Vec::new()
    }
    fn line(&mut self, _: Id, _: &str, _: Instant) -> Vec<Infallible> {
        Vec::new()
    }
    fn gone(&mut self, _: Id, _: Instant) -> Vec<Infallible> {
        Vec::new()
    }
    fn close_all(&mut self, _: CloseReason, _: Instant) -> Vec<Infallible> {
        Vec::new()
    }
    fn let_go(&mut self) {}
    fn withhold(&mut self, _: Instant) -> Vec<Infallible> {
        Vec::new()
    }
    fn disconnect(&mut self, _: &Id, _: Instant) -> Vec<Infallible> {
        Vec::new()
    }
    fn sleeping(&mut self, _: Instant) -> Vec<Infallible> {
        Vec::new()
    }
    fn poll(&mut self, _: Instant, _: Instant) -> Vec<Infallible> {
        Vec::new()
    }
    fn deadline(&mut self, _: Instant) -> Option<Instant> {
        None
    }
    fn waiting(&self, _: Instant) -> Option<usize> {
        None
    }
    fn take_waiting(&mut self, _: Instant) -> Option<(Option<Id>, Vec<u8>)> {
        None
    }
    fn apply(&mut self, out: Infallible) -> Hosted {
        match out {}
    }
    fn attached(&mut self) -> Vec<(Id, usize)> {
        Vec::new()
    }
}
