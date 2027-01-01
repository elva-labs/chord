//! The host reads the account, renews before its ticket or access token
//! runs out, reconnects with a backoff after a drop, and carries what the
//! host decides between the connection and the daemon's hub.
//!
//! One thread runs it. What the connection hears, what the hub writes to a
//! session's client, a client leaving and a stop all come in on one
//! channel, so the host is only ever touched from that thread.

use chord_link::relay_client::lookup::{Lookup, Renewal};
use chord_link::relay_client::Authority;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::account_crypto::relay::ProtocolRange;
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::wire::{
    CloseReason, Id, RelayConfig, RelayState, RemovalHead, SigningPublicKey,
};
use crate::daemon::Served;
use crate::protocol::{PROTOCOL, PROTOCOL_OLDEST};
use crate::relay::connect::{connection_number, same_endpoint, Backoff};
use crate::relay::mqtt::{Carrier, Connection, Ending, Heard};

use super::host::{Host, Out};
use super::link::{update_answer as answer_line, Asked, Link};
use super::{carried, save_removals, says_mail, HostAccount, KeptRemovals, Status, Unready};

/// How long the host waits before it reads the account again when the
/// relay is off for it or the machine is not signed in.
const LONG_WAIT: Duration = Duration::from_secs(60 * 60);

/// How long a machine that is not signed in waits before it looks again.
const SIGNED_OUT_WAIT: Duration = Duration::from_secs(60);

/// How often the host reads the device list and the removals without
/// being nudged.
const PEERS_EVERY: Duration = Duration::from_secs(5 * 60);

/// How soon after one read of the device list a nudge reads it again.
const NUDGE_GAP: Duration = Duration::from_secs(1);

/// The ways the runner tries to reach the broker, in turn after a failure
/// to reach it.
pub type Carriers = Vec<Carrier>;

enum Event {
    LocalAccess,
    Poll,
    RelayRead(Box<Renewal>),
    Heard(u64, Heard),
    Line(Id, String),
    Gone(Id),
    Stop,
    #[cfg(test)]
    ReadPeers(mpsc::Sender<()>, bool),
    #[cfg(test)]
    UnknownHere(mpsc::Sender<usize>),
    /// End as a daemon that is killed does: no session is closed, and the
    /// broker publishes the will.
    #[cfg(test)]
    Die,
    #[cfg(test)]
    DeadlineForTest(mpsc::Sender<(Option<Instant>, usize)>),
    #[cfg(test)]
    Renew,
}

fn line_event(session: Id, line: String) -> Event {
    Event::Line(session, line)
}

fn gone_event(session: Id) -> Event {
    Event::Gone(session)
}

/// Stops a runner and waits for it to end.
pub struct Handle {
    events: mpsc::Sender<Event>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Handle {
    #[cfg(test)]
    pub(crate) fn line_for_test(&self, session: Id, line: String) {
        self.events.send(Event::Line(session, line)).unwrap();
    }

    #[cfg(test)]
    pub(crate) fn unknown_here(&self) -> usize {
        let (send, receive) = mpsc::channel();
        self.events.send(Event::UnknownHere(send)).unwrap();
        receive.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    #[cfg(test)]
    pub(crate) fn read_peers(&self, announce: bool) {
        let (send, receive) = mpsc::channel();
        self.events.send(Event::ReadPeers(send, announce)).unwrap();
        receive.recv_timeout(Duration::from_secs(30)).unwrap();
    }

    /// Closes every session, saying the host is quitting, disconnects with
    /// the will so the other devices learn at once, and waits for the
    /// runner to end.
    pub fn stop(mut self) {
        let _ = self.events.send(Event::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    #[cfg(test)]
    pub(crate) fn deadline_for_test(&self, reply: mpsc::Sender<(Option<Instant>, usize)>) {
        let _ = self.events.send(Event::DeadlineForTest(reply));
    }

    /// Renews the connection now, as when its token is about to run out.
    #[cfg(test)]
    pub fn renew(&self) {
        let _ = self.events.send(Event::Renew);
    }

    /// Ends the runner as a daemon that is killed ends, with its sessions
    /// left open, and waits for it to end.
    #[cfg(test)]
    pub fn die(mut self) {
        let _ = self.events.send(Event::Die);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the runner is started with.
pub struct Runner {
    pub account: Arc<dyn HostAccount>,
    pub served: Arc<Served>,
    pub status: Arc<Status>,
    /// Where the verified removals are kept.
    pub removals: PathBuf,
    pub carriers: Carriers,
    /// Asked for by a hello with `restart: true`: ends the daemon so that
    /// its service starts the build on the disk. `None` where nothing
    /// would start it again.
    pub restart: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Asked for by a hello with `update: true`: puts the latest build of
    /// the binary's channel on the disk, and says the version it put there,
    /// or nothing where it already ran the latest. `None` where the
    /// machine's Chord is updated some other way.
    pub update: Option<UpdateHere>,
}

/// What updates the build on the disk, for [`Runner::update`].
pub type UpdateHere = Arc<dyn Fn() -> Result<Option<String>, String> + Send + Sync>;

/// How long the answer to an update has to reach the machine that asked
/// before the daemon ends for its service to start the new build.
const ANSWERED: Duration = Duration::from_secs(2);

impl Runner {
    /// Starts the runner on a thread of its own.
    pub fn start(self) -> Handle {
        let (events, receiver) = mpsc::channel();
        let sender = events.clone();
        let thread = thread::Builder::new()
            .name("relay-host".into())
            .spawn(move || {
                crate::relay::scheduling::interactive();
                Running::new(self, sender, receiver).run()
            })
            .expect("a thread for the relay host");
        Handle {
            events,
            thread: Some(thread),
        }
    }
}

/// The connection that is up, with its number.
struct Up {
    config: RelayConfig,
    seq: u64,
    connection: Connection,
    number: u64,
    renew_at: Option<Instant>,
    /// A renewal of this connection failed, so the next one cannot count
    /// on it having stayed open.
    renewal_failed: bool,
    access: Option<zeroize::Zeroizing<String>>,
}

/// Why serving a connection ended.
enum Ended {
    Stop,
    Dropped(Ending),
}

struct Running {
    runner: Runner,
    events: mpsc::Sender<Event>,
    receiver: mpsc::Receiver<Event>,
    host: Option<Host>,
    up: Option<Up>,
    /// Connections a renewal replaced, by their number in the run, each
    /// kept until the broker ends it: what it heard before the new one
    /// took the client id over is still read, and dropping it would stop
    /// its reading at once.
    replaced: Vec<(u64, Connection)>,
    link: Link<Event>,
    seq: u64,
    number: u64,
    carrier: usize,
    authority: Authority,
    peers_read: Instant,
    lookup: Lookup,
    broker_since: u64,
    /// Heads of the removal log other devices said they hold and the log
    /// this host read did not, by the device that said each. While any is
    /// left the host accepts no session.
    wanted: HashMap<Id, RemovalHead>,
    /// An update asked for runs, or has put a build in place that the
    /// daemon is about to end for.
    updating: Arc<AtomicBool>,
}

impl Running {
    fn record(&self, event: chord_link::relay::journal::Event) {
        if let Some(folder) = self.runner.removals.parent() {
            chord_link::relay::journal::Journal::new(folder).record(event);
        }
    }
    fn new(runner: Runner, events: mpsc::Sender<Event>, receiver: mpsc::Receiver<Event>) -> Self {
        let link = Link::new(
            Arc::clone(&runner.served),
            events.clone(),
            line_event,
            gone_event,
        );
        Running {
            runner,
            events,
            receiver,
            host: None,
            updating: Arc::default(),
            up: None,
            replaced: Vec::new(),
            link,
            seq: 0,
            number: 0,
            carrier: 0,
            authority: Authority::default(),
            peers_read: Instant::now(),
            lookup: Lookup::default(),
            broker_since: 0,
            wanted: HashMap::new(),
        }
    }

    fn run(mut self) {
        let mut backoff = Backoff::default();
        loop {
            let wait = match self.bring_up() {
                Ok(()) => {
                    backoff.reset();
                    match self.serve() {
                        Ended::Stop => return,
                        Ended::Dropped(ending) => {
                            self.record(chord_link::relay::journal::Event::Dropped);
                            self.runner
                                .status
                                .set("connecting", Some(&format!("{ending:?}")));
                            if ending == Ending::NotAuthorized {
                                self.lookup.refused();
                            }
                            backoff.wait(random())
                        }
                    }
                }
                Err(Unready::RelayUnavailable(after)) => {
                    self.runner
                        .status
                        .set("waiting", Some("the relay is temporarily unavailable"));
                    after
                }
                Err(Unready::SignedOut) => {
                    if let Some(host) = &mut self.host {
                        let out = host.close_all(CloseReason::Removed, Instant::now());
                        self.apply(out);
                    }
                    self.runner.status.set("signed_out", None);
                    SIGNED_OUT_WAIT
                }
                Err(Unready::Failed(why)) if why.starts_with("off:") => {
                    self.runner.status.set("off", Some(&why[4..]));
                    LONG_WAIT
                }
                Err(Unready::Failed(why)) => {
                    self.runner.status.set("waiting", Some(&why));
                    backoff.wait(random())
                }
            };
            if let Some(host) = &mut self.host {
                let now = Instant::now();
                host.disconnected(now);
                let out = host.poll(now);
                self.apply(out);
            }
            if self.idle(wait) {
                self.quit();
                return;
            }
        }
    }

    /// Reads the account, the relay's configuration and the peers, and
    /// connects.
    fn bring_up(&mut self) -> Result<(), Unready> {
        let account = Arc::clone(&self.runner.account);
        let before = account.identity()?;
        let held = match &self.host {
            Some(host) => Some(KeptRemovals {
                log: host.removals().clone(),
                device: host.identity().device,
                aspks: host.identity().aspks.clone(),
                wanted: self.wanted.clone(),
            }),
            None => super::load_removals(&self.runner.removals, &before.account),
        };
        let from = held
            .as_ref()
            .and_then(|held| held.aspks.first())
            .or(before.aspks.first())
            .cloned()
            .ok_or_else(|| Unready::Failed("no account signing key is trusted".into()))?;
        let newer = match account.follow_keys(&from) {
            Ok(newer) => newer,
            // The keys held stand while the machine trusts the key the
            // removals stand under; otherwise the chain to the one it trusts
            // is read at the next bring-up.
            Err(Unready::Failed(why)) if before.aspks.first() == Some(&from) => {
                eprintln!("reading the account's keys: {why}");
                Some(Vec::new())
            }
            Err(error) => return Err(error),
        };
        let mut me = account.identity()?;
        let config = self.lookup.read(
            me.device,
            || self.runner.account.relay_now(),
            &*account,
            None,
            random,
        )?;
        self.runner
            .status
            .set_identity(&me.account, &me.device, Some(&config.host));
        match config.state {
            RelayState::On => {}
            RelayState::Off => {
                return Err(Unready::Failed(
                    "off:the relay is not on for this account".into(),
                ))
            }
            RelayState::Blocked => {
                return Err(Unready::Failed(
                    "off:the account is cut off from the relay".into(),
                ))
            }
            RelayState::UpgradeRequired => {
                return Err(Unready::Failed(format!(
                    "off:the relay needs Chord {} or later",
                    config.min_chord_version
                )))
            }
            RelayState::Unknown => {
                return Err(Unready::Failed("off:the relay is not available".into()))
            }
        }
        self.runner.status.set("connecting", None);

        if self.host.as_ref().is_some_and(|host| {
            host.identity().device != me.device || host.identity().account != me.account
        }) {
            // Signed in again as another device: nothing of the old one goes on.
            if let Some(mut old) = self.host.take() {
                let out = old.close_all(CloseReason::Removed, Instant::now());
                self.apply(out);
            }
            self.wanted.clear();
        }
        let aspk = me
            .aspks
            .first()
            .cloned()
            .ok_or_else(|| Unready::Failed("no account signing key is trusted".into()))?;
        let (log, aspks, waited) = held
            .and_then(|held| {
                let aspks = carried((&held.device, &held.aspks), &me.device, newer.as_deref())?;
                Some((held.log, aspks, held.wanted))
            })
            .unwrap_or_else(|| (RemovalLog::default(), vec![aspk.clone()], HashMap::new()));
        if aspks.first() != Some(&aspk) {
            return Err(Unready::Failed(
                "the account's keys changed while they were read".into(),
            ));
        }
        me.aspks = aspks;
        if let Some(host) = &mut self.host {
            host.set_aspks(me.aspks.clone());
        }
        for (from, head) in waited {
            self.wanted.entry(from).or_insert(head);
        }
        let events = self.events.clone();
        self.authority.watch(&*account, &me, move || {
            let _ = events.send(Event::LocalAccess);
        });
        let (peers, withheld) = self.authority.read(&*account, &me, log, &mut self.wanted)?;
        self.keep_removals(&me.account, &me.device, &me.aspks, peers.removals());
        self.peers_read = Instant::now();

        let identity = (me.account, me.device);
        let host = self.host.get_or_insert_with(|| {
            Host::new(
                me,
                peers.clone(),
                ProtocolRange {
                    oldest: PROTOCOL_OLDEST,
                    newest: PROTOCOL,
                },
                env!("CARGO_PKG_VERSION"),
            )
        });
        self.runner.served.core.phone_peers(&peers);
        // Hosted sessions survive a failed reconnect.
        let out = host.set_peers(peers, withheld, Instant::now());
        self.apply(out);
        let up = self.connect(identity.0, identity.1, None)?;
        let out = self
            .host_mut()
            .connected(up.number, unix_now(), false, Instant::now());
        self.up = Some(up);
        self.record(chord_link::relay::journal::Event::Connected);
        self.apply(out);
        self.runner.status.set("connected", None);
        self.runner.account.mail();
        Ok(())
    }

    fn connect(&mut self, account: Id, device: Id, stale: Option<&str>) -> Result<Up, Unready> {
        self.number = connection_number(unix_millis(), self.number);
        let carriers = &self.runner.carriers;
        let opened = self.lookup.connect(
            &*self.runner.account,
            account,
            device,
            (carriers, &mut self.carrier),
            self.number,
            stale,
        )?;
        let mut connection = opened.connection;
        self.seq += 1;
        let seq = self.seq;
        let heard = connection.take_heard();
        let events = self.events.clone();
        thread::spawn(move || {
            crate::relay::scheduling::interactive();
            for item in heard {
                if events.send(Event::Heard(seq, item)).is_err() {
                    return;
                }
            }
        });
        Ok(Up {
            config: opened.config,
            seq,
            connection,
            number: self.number,
            renew_at: Some(opened.renew_at),
            renewal_failed: false,
            access: opened.access,
        })
    }

    /// Serves the connection that is up until it drops or the runner stops.
    fn serve(&mut self) -> Ended {
        let mut marker = None;
        loop {
            if self.up.is_none() {
                return Ended::Dropped(Ending::Disconnected);
            }
            // Busy sessions can keep the event queue nonempty past a deadline.
            if self
                .up
                .as_ref()
                .and_then(|up| up.renew_at)
                .is_some_and(|due| self.runner.account.relay_now() >= due)
            {
                self.schedule_renewal();
            }
            let now = Instant::now();
            let mut deadline = self.peers_read + PEERS_EVERY;
            if let Some(up) = &self.up {
                if let Some(due) = up.renew_at {
                    deadline = deadline.min(due);
                }
            }
            if let Some(due) = self.host.as_mut().and_then(|host| host.deadline(now)) {
                deadline = deadline.min(due);
            }
            // A marker lets receipts already waiting run before expiry while
            // bounding how many later events can delay the timer.
            if now >= deadline && marker.is_none() {
                let _ = self.events.send(Event::Poll);
                marker = Some(now);
            }
            let event = self
                .receiver
                .recv_timeout(deadline.saturating_duration_since(now));
            let now = Instant::now();
            match event {
                // Only the end of the connection that is up ends the
                // serving; a frame is taken from any connection.
                Ok(Event::Heard(seq, Heard::Ended(ending)))
                    if self.up.as_ref().is_some_and(|up| up.seq == seq) =>
                {
                    self.up = None;
                    return Ended::Dropped(ending);
                }
                Ok(Event::RelayRead(result)) => self.renew(*result),
                #[cfg(test)]
                Ok(Event::DeadlineForTest(reply)) => {
                    let _ = reply.send((self.up.as_ref().and_then(|up| up.renew_at), self.carrier));
                }
                #[cfg(test)]
                Ok(Event::Renew) => self.schedule_renewal(),
                #[cfg(test)]
                Ok(Event::UnknownHere(done)) => {
                    let _ = done.send(self.host_mut().unknown_here);
                }
                #[cfg(test)]
                Ok(Event::ReadPeers(done, announce)) => {
                    self.host_mut().announce_new_peers = announce;
                    self.reread(None);
                    let _ = done.send(());
                }
                #[cfg(test)]
                Ok(Event::Die) => {
                    if let Some(up) = self.up.take() {
                        up.connection.disconnect();
                    }
                    return Ended::Stop;
                }
                Ok(Event::Poll) | Err(mpsc::RecvTimeoutError::Timeout) => {
                    let drained = marker.take().unwrap_or(now);
                    let out = self.host_mut().poll_through(now, drained);
                    self.apply(out);
                    if now >= self.peers_read + PEERS_EVERY {
                        self.reread(None);
                    }
                }
                Ok(other) => {
                    if self.event(other) {
                        self.quit();
                        return Ended::Stop;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ended::Stop,
            }
        }
    }

    /// Takes an event that is not the connection's; whether it says stop.
    fn event(&mut self, event: Event) -> bool {
        let now = Instant::now();
        match event {
            Event::LocalAccess => {
                if let Some(host) = &mut self.host {
                    match host.local_access(&self.authority, now) {
                        Ok(out) => self.apply(out),
                        Err(_) => self.signed_out(now),
                    }
                }
            }
            Event::Line(session, line) => {
                if let Some(host) = &mut self.host {
                    let out = host.send(session, &line, now);
                    self.apply(out);
                }
            }
            Event::Gone(session) => {
                self.link.detach(session);
                if let Some(host) = &mut self.host {
                    let out = host.client_gone(session, now);
                    self.apply(out);
                }
            }
            // Sessions survive drops and renewals on the same broker.
            // Frames from a broker we left belong to sessions already closed.
            Event::Heard(seq, Heard::Frame { .. }) if seq < self.broker_since => {}
            Event::Heard(_, Heard::Frame { topic, frame }) => {
                let mail = self
                    .host
                    .as_ref()
                    .is_some_and(|host| says_mail(&topic, &frame, &host.identity().device));
                if mail {
                    self.runner.account.mail();
                } else if let Some(host) = &mut self.host {
                    let out = host.heard(&topic, &frame, now, unix_now());
                    self.apply(out);
                }
            }
            // The host asks for no check of its own.
            Event::Heard(_, Heard::Checked | Heard::CheckSent) => {}
            Event::Heard(seq, Heard::Ended(_)) => {
                self.record(chord_link::relay::journal::Event::Dropped);
                self.replaced.retain(|(of, _)| *of != seq);
            }
            Event::Poll | Event::RelayRead(_) => {}
            Event::Stop => return true,
            #[cfg(test)]
            Event::Die => return true,
            #[cfg(test)]
            Event::Renew | Event::DeadlineForTest(_) => {}
            #[cfg(test)]
            Event::UnknownHere(done) => {
                let _ = done.send(0);
            }
            #[cfg(test)]
            Event::ReadPeers(done, _) => {
                let _ = done.send(());
            }
        }
        false
    }

    /// Waits `period` without a connection, taking the hub's lines and
    /// clients leaving meanwhile; whether a stop came.
    fn idle(&mut self, period: Duration) -> bool {
        let until = Instant::now() + period;
        loop {
            let now = Instant::now();
            if now >= until {
                return false;
            }
            let due = self
                .host
                .as_mut()
                .and_then(|host| host.deadline(now))
                .unwrap_or(until);
            if now >= due {
                let out = self.host_mut().poll(now);
                self.apply(out);
                continue;
            }
            let left = due.min(until) - now;
            match self.receiver.recv_timeout(left) {
                Ok(event) => {
                    if self.event(event) {
                        return true;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
            }
        }
    }

    fn schedule_renewal(&mut self) {
        let (Some(up), Some(host)) = (&mut self.up, &self.host) else {
            return;
        };
        if up.renew_at.take().is_none() {
            return;
        }
        let events = self.events.clone();
        self.lookup.schedule(
            up.seq,
            host.identity().device,
            self.runner.account.clone(),
            up.config.clone(),
            move |result| {
                let _ = events.send(Event::RelayRead(result));
            },
        );
    }

    fn renew(&mut self, result: Renewal) {
        let Some(old) = self.up.as_ref().filter(|up| up.seq == result.seq) else {
            return;
        };

        let stale = old.access.clone();
        let Some(host) = self.host.as_ref() else {
            return;
        };
        let (account, device) = (host.identity().account, host.identity().device);
        let sessions = host.session_count();
        match result.config {
            Ok(config) if config.state == RelayState::On => (),
            Err(Unready::RelayUnavailable(after)) => {
                self.up.as_mut().unwrap().renew_at = Some(self.runner.account.relay_now() + after);
                return;
            }
            _ => {
                self.up = None;
                return;
            }
        }
        let previous = old.config.clone();
        let uninterrupted = !old.renewal_failed;
        match self.connect(account, device, stale.as_deref().map(String::as_str)) {
            Ok(up) => {
                let moved = !same_endpoint(&previous, &up.config);
                let renewing = !moved && uninterrupted;
                self.runner
                    .status
                    .set_identity(&account, &device, Some(&up.config.host));
                if moved {
                    let out = self.host_mut().leave_broker(Instant::now());
                    self.apply(out);
                    self.broker_since = up.seq;
                }
                self.record(chord_link::relay::journal::Event::Renewed(if moved {
                    0
                } else {
                    sessions
                }));
                let number = up.number;
                if let Some(old) = self.up.replace(up) {
                    if moved {
                        old.connection.leave_broker();
                        self.replaced.clear();
                    } else {
                        self.replaced.push((old.seq, old.connection));
                    }
                }
                let now = Instant::now();
                let out = self.host_mut().connected(number, unix_now(), renewing, now);
                self.apply(out);
            }
            Err(error) => {
                if let Some(up) = &mut self.up {
                    up.renew_at = Some(self.runner.account.relay_now() + error.renewal_delay());
                    up.renewal_failed = true;
                }
            }
        }
    }

    /// Reads the device list and the removals again, wanting `wanted` too
    /// when a device said it holds that head.
    fn reread(&mut self, wanted: Option<(Id, RemovalHead)>) {
        self.peers_read = Instant::now();
        if let Some((from, head)) = wanted {
            self.wanted.insert(from, head);
        }
        if self.host.is_none() {
            return;
        }
        let followed = self.follow_keys();
        let Some(host) = &self.host else { return };
        let me = host.identity();
        let log: RemovalLog = host.removals().clone();
        let read = followed.and_then(|()| {
            self.authority
                .read(&*self.runner.account, me, log.clone(), &mut self.wanted)
        });
        let held = read.as_ref().map_or(&log, |(peers, _)| peers.removals());
        self.keep_removals(&me.account, &me.device, &me.aspks, held);
        match read {
            Ok((peers, withheld)) => {
                if withheld {
                    eprintln!("the server withholds a removal another device holds: no session is accepted until it gives it");
                    self.runner.status.set(
                        "connected",
                        Some("the server withholds a removal another device holds"),
                    );
                }
                self.runner.served.core.phone_peers(&peers);
                let out = self.host_mut().set_peers(peers, withheld, Instant::now());
                self.apply(out);
            }
            // No session goes on, and the connection ends, so none opens
            // again before a bring-up reads the account afresh.
            Err(Unready::SignedOut) => self.signed_out(Instant::now()),
            Err(Unready::RelayUnavailable(_)) => (),
            Err(Unready::Failed(why)) => {
                eprintln!("reading the account's devices: {why}");
                if !self.wanted.is_empty() {
                    // A head another device holds is not checked yet.
                    let out = self.host_mut().withhold(Instant::now());
                    self.apply(out);
                }
            }
        }
    }

    fn signed_out(&mut self, now: Instant) {
        self.runner.served.core.phone_host_closed();
        let out = self.host_mut().close_all(CloseReason::Removed, now);
        self.apply(out);
        if let Some(up) = self.up.take() {
            up.connection.disconnect_by(now + Duration::from_secs(1));
        }
        self.replaced.clear();
    }

    /// Takes up a new account key the account may hold, and has the host
    /// trust every ASPK a chain of rotation statements leads through from
    /// the one it trusts, keeping those before it for the removals verified
    /// under them. A machine that is no longer the device the host runs
    /// as, whose account was reset, or that trusts a key no chain leads to
    /// from the host's, is [`Unready::SignedOut`]. A key that could not be
    /// read leaves the host as it is.
    fn follow_keys(&mut self) -> Result<(), Unready> {
        let account = Arc::clone(&self.runner.account);
        let Some(from) = self.host_mut().identity().aspks.first().cloned() else {
            return Err(Unready::SignedOut);
        };
        let newer = match account.follow_keys(&from) {
            Ok(newer) => newer,
            Err(Unready::Failed(why)) => {
                eprintln!("reading the account's keys: {why}");
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let now = account.identity()?;
        let host = self.host_mut();
        let held = (&host.identity().device, host.identity().aspks.as_slice());
        match carried(held, &now.device, newer.as_deref()) {
            Some(aspks) if aspks.first() == now.aspks.first() => {
                host.set_aspks(aspks);
                Ok(())
            }
            // Changed again since the chain was read: read at the next time.
            Some(_) => Ok(()),
            // Signed in again as another device, or trusting a key no chain
            // led to from the host's: no session goes on, and the next
            // bring-up starts afresh.
            None => Err(Unready::SignedOut),
        }
    }

    fn keep_removals(
        &self,
        account: &Id,
        device: &Id,
        aspks: &[SigningPublicKey],
        log: &RemovalLog,
    ) {
        let kept = KeptRemovals {
            log: log.clone(),
            device: *device,
            aspks: aspks.to_vec(),
            wanted: self.wanted.clone(),
        };
        if let Err(error) = save_removals(&self.runner.removals, account, &kept) {
            eprintln!("keeping the removals: {error}");
        }
    }

    /// Updates the build on the disk for a session's hello, answers it with
    /// the version put there, or `current` where it already ran the latest,
    /// and once the answer has had time to go, ends the daemon so that its
    /// service starts the new build. The update runs on a thread of its
    /// own, as it downloads the build, and one at a time.
    fn update(&self, session: Id, id: Value) {
        let answer = self.link.answer(session);
        let (Some(update), Some(restart)) = (&self.runner.update, &self.runner.restart) else {
            answer(answer_line(
                &id,
                Err("Chord on this machine is not updated from here".into()),
            ));
            return;
        };
        if self.updating.swap(true, Ordering::SeqCst) {
            answer(answer_line(
                &id,
                Err("Chord on this machine is updating already".into()),
            ));
            return;
        }
        let (update, restart) = (Arc::clone(update), Arc::clone(restart));
        let updating = Arc::clone(&self.updating);
        thread::spawn(move || {
            let outcome = update();
            let updated = matches!(outcome, Ok(Some(_)));
            answer(answer_line(&id, outcome));
            if updated {
                thread::sleep(ANSWERED);
                restart();
            } else {
                updating.store(false, Ordering::SeqCst);
            }
        });
    }

    fn host_mut(&mut self) -> &mut Host {
        self.host.as_mut().expect("a host once connected")
    }

    /// Carries out what the host decided.
    fn apply(&mut self, out: Vec<Out>) {
        let mut attached_changed = false;
        for item in out {
            match item {
                Out::Publish { to, frame } => {
                    if let Some(up) = &self.up {
                        let _ = self
                            .authority
                            .submit(to, frame, |frame| up.connection.publish(to, frame));
                    }
                }
                Out::Attach { session, peer } => {
                    self.link.attach(session, peer);
                    attached_changed = true;
                }
                Out::Lines { session, lines } => {
                    attached_changed |= self.link.fresh(session);
                    match self.link.lines(session, lines) {
                        Some(Asked::Restart) => {
                            // Only a newer build on the disk is worth ending the
                            // sessions for; a hello asking again once that build
                            // runs restarts nothing.
                            if let Some(restart) = &self.runner.restart {
                                if self.runner.served.waiting().is_some() {
                                    restart();
                                }
                            }
                        }
                        Some(Asked::Update(id)) => self.update(session, id),
                        None => {}
                    }
                }
                Out::Silent(session) => {
                    self.record(chord_link::relay::journal::Event::SessionSilent);
                    self.link.detach(session);
                    attached_changed = true;
                }
                Out::Detach { session, end } => {
                    self.record(chord_link::relay::journal::Event::ended(end));
                    self.link.detach(session);
                    attached_changed = true;
                }
                Out::ReadRemovals { from, head } => self.reread(Some((from, head))),
                Out::ReadDevices => {
                    if self.peers_read.elapsed() >= NUDGE_GAP {
                        self.reread(None);
                    }
                }
            }
        }
        if attached_changed {
            if let Some(host) = &self.host {
                self.runner.status.set_attached(&host.attached());
            }
        }
    }

    /// Closes every session, saying the host is quitting, and disconnects.
    fn quit(&mut self) {
        self.record(chord_link::relay::journal::Event::Stopped);
        if let Some(host) = &mut self.host {
            let out = host.close_all(CloseReason::Quitting, Instant::now());
            self.apply(out);
        }
        self.link.clear();
        if let Some(up) = self.up.take() {
            up.connection.disconnect();
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

fn random() -> u32 {
    let mut bytes = [0u8; 4];
    let _ = getrandom::fill(&mut bytes);
    u32::from_le_bytes(bytes)
}
