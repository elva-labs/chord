//! The client's runner: it reads the account and the relay's state,
//! renews before its ticket or access token runs out, reconnects with
//! a backoff after a drop, and
//! carries each session between the broker and the stream the router reads.
//!
//! One thread runs it. What the connection hears, the lines the router
//! writes, a stream ending, an open asked for and a stop all come in on one
//! channel, so the sessions are only ever touched from that thread.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::account_crypto::relay::{open, sign_here, verify_here, Here, SessionEnds};
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::wire::{
    here_flags, CloseReason, FrameHeader, FrameKind, Id, Purpose, RelayConfig, RelayState,
    RemovalHead, SigningPublicKey, Topic, NO_SESSION,
};
use crate::relay::connect::{connection_number, same_endpoint, Backoff};
use crate::relay::direct::driver::{Change, Driver};
use crate::relay::mqtt::{Carrier, ConnectError, Connection, Ending, Heard as Got};
use crate::relay::owner::Owner;
use crate::relay::pace::{Side, Turns};
use crate::relay::paths::{Path, Stop, QUIET};
use crate::relay::records::{Incoming, Outgoing};
use crate::relay::resend::{Sent, RESEND_WINDOW};
use crate::relay::session::{handshake_frame, refusal_frame, End, Opening, Received, SeenOpens};

use crate::relay::journal::{Event as Recorded, Journal};

use super::answering::{self, Checks, RecordVersions};
use super::bridge::{incoming_line, Lines, Writer};
use super::lookup::{Lookup, Renewal};
use super::{
    carried, load_removals, lock, save_removals, Authority, Carried, Heard, HostAccount, Hosted,
    Hosts, Identity, KeptRemovals, Peers, Shared, Standing, Unready, RANGE,
};

mod direct;
#[path = "run/hosting.rs"]
mod hosting;
#[cfg(test)]
#[path = "run/tests.rs"]
mod tests;

/// How long the client waits before it reads the account again when the
/// relay is off for it, unless asked to look sooner.
const LONG_WAIT: Duration = Duration::from_secs(60 * 60);

/// How long a device that is not signed in waits before it looks again.
const SIGNED_OUT_WAIT: Duration = Duration::from_secs(60);

/// How often the client reads the device list again while connected.
const PEERS_EVERY: Duration = Duration::from_secs(5 * 60);

/// The least time between reads of the account that a device's `here`
/// prompts.
const REREAD_SOONEST: Duration = Duration::from_secs(1);

/// How long a connection may take to come up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

pub use crate::relay::paths::PROBE_WAIT;

/// A finite discovery burst, shared by hosting and non-hosting clients.
struct Discovery {
    started: Instant,
    step: usize,
}

impl Discovery {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            step: 0,
        }
    }
    fn deadline(&self) -> Option<Instant> {
        [1, 3, 7, 15, 31]
            .get(self.step)
            .map(|seconds| self.started + Duration::from_secs(*seconds))
    }
    /// Whether a due step asks again; the final step ends discovery.
    fn take(&mut self, now: Instant) -> Option<bool> {
        if now < self.deadline()? {
            return None;
        }
        self.step += 1;
        Some(self.step < 5)
    }
}

/// Whether a `here` on `connection`, sent to every device when `to_all`
/// and carrying `flags`, probes the sessions held with its device, whose
/// last `here` taken came on `before`. A `here` on the same connection does
/// not, nor does one renewing a connection: sent to every device without
/// asking them to answer, it comes from the run of the device that holds
/// its sessions.
pub(super) fn probes(before: Option<u64>, connection: u64, to_all: bool, flags: u8) -> bool {
    let renewing = to_all && flags & here_flags::ANSWER == 0;
    before.is_some_and(|before| before != connection) && !renewing
}

/// What the runner is told.
pub enum Event<H: Hosts> {
    /// An address check preserves the scheduled renewal deadline.
    RelayRead(Box<Renewal>, Option<Instant>),
    Devices(Box<Devices>),
    Credentials(Box<Credentials>),
    Heard(u64, Got),
    /// Open a session to the device, and answer with its stream.
    Open(Id, OpenReply, Option<Publication>),
    OpenResult(u64, Id, Instant, Option<super::follow::Stage>),
    Unpublished,
    /// A line the router wrote to a session.
    Line(Id, String),
    /// The router ended a session's stream.
    Gone(Id),
    /// Read the account again now, and ask who is there.
    Look,
    /// A saved account record revoked access.
    LocalAccess,
    /// The machine woke: the connection may have died while it slept.
    Woke,
    /// The app came to the front: the broker is asked for a sign of life,
    /// and a connection that gives none is replaced.
    Check,
    /// Check a retained phone socket alongside device discovery.
    Resume,
    /// Only the cost of the network changed.
    Metered,
    Poll,
    Flush,
    Direct,
    #[cfg(any(test, feature = "test-support"))]
    DirectForTest {
        host: bool,
        network: crate::relay::direct::driver::TestNetwork,
    },
    EnableDirect(crate::relay::direct::driver::Setup),
    Viewing(Option<Id>),
    LocalNetwork,
    LocalGrant,
    Background,
    Locked(bool),
    /// The machine is on another network.
    Network,
    /// Say `here` under the next connection number without connecting
    /// again, as a connection made again after a drop says it.
    #[cfg(any(test, feature = "test-support"))]
    Reannounce,
    #[cfg(any(test, feature = "test-support"))]
    DeadlineForTest(mpsc::Sender<(Option<Instant>, usize)>),
    #[cfg(any(test, feature = "test-support"))]
    RenewForTest,
    #[cfg(any(test, feature = "test-support"))]
    PaceForTest(usize, mpsc::Sender<()>),
    #[cfg(any(test, feature = "test-support"))]
    QuietForTest(Duration, mpsc::Sender<Duration>),
    #[cfg(any(test, feature = "test-support"))]
    TakeoverWaitForTest(Duration),
    #[cfg(any(test, feature = "test-support"))]
    SessionsForTest(mpsc::Sender<Vec<Id>>),
    #[cfg(any(test, feature = "test-support"))]
    OldEndedForTest(mpsc::Sender<bool>),
    #[cfg(any(test, feature = "test-support"))]
    ExpireCheckForTest,
    #[cfg(any(test, feature = "test-support"))]
    EndDiscoveryForTest,
    #[cfg(any(test, feature = "test-support"))]
    PollHostForTest(Duration),
    #[cfg(any(test, feature = "test-support"))]
    PollClientForTest(Duration),
    /// No more input can arrive from the peer. Advance both deadline clocks.
    #[cfg(any(test, feature = "test-support"))]
    DrainForTest(Duration, mpsc::Sender<usize>),
    /// A forced stop discards session content and bounds the writer wait.
    Stop {
        deadline: Instant,
        done: mpsc::Sender<()>,
    },
    /// Stop, saying so once every machine attached was told.
    Quit(mpsc::Sender<()>),
    /// Let the account's other machines open this device, or stop.
    Host(Option<H::With>),
    /// A line the hub wrote to a hosted session's client.
    HostLine(Id, String),
    /// A hosted session's client left the hub.
    HostGone(Id),
    #[cfg(any(test, feature = "test-support"))]
    Withhold(bool),
    /// Close the sessions a device has open here.
    Disconnect(Id),
    /// The system is going to sleep: tell the machines attached, and say
    /// so once it went.
    Sleeping(mpsc::Sender<()>),
}

impl<H: Hosts> Event<H> {
    pub(super) fn link_change(&self) -> Option<Change> {
        match self {
            Self::Network | Self::LocalNetwork | Self::Woke => Some(Change::Network),
            Self::Check | Self::Resume => Some(Change::Foreground),
            Self::Sleeping(_) => Some(Change::Sleep),
            _ => None,
        }
    }
}

fn line_event<H: Hosts>(session: Id, line: String) -> Event<H> {
    Event::Line(session, line)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn start<H: Hosts>(
    journal: Journal,
    account: Arc<dyn HostAccount>,
    host: H,
    carriers: Vec<Carrier>,
    removals: PathBuf,
    records: Arc<dyn RecordVersions>,
    shared: Arc<Mutex<Shared>>,
    changed: Arc<dyn Fn() + Send + Sync>,
    events: mpsc::Sender<Event<H>>,
    receiver: mpsc::Receiver<Event<H>>,
) {
    thread::Builder::new()
        .name("relay-client".into())
        .spawn(move || {
            crate::relay::scheduling::interactive();
            Running {
                lookup: Lookup::default(),
                broker_since: 0,
                journal,
                account,
                carriers,
                removals,
                wanted: HashMap::new(),
                withheld: false,
                reread_due: false,
                reading: false,
                read_generation: 0,
                read_again: None,
                deferred: Vec::new(),
                shared,
                changed,
                events,
                receiver,
                me: None,
                discovery: None,
                peers: Peers::default(),
                up: None,
                preparing: None,
                recovery: Recovery::default(),
                replaced: Vec::new(),
                seq: 0,
                number: 0,
                carrier: 0,
                authority: Authority::default(),
                peers_read: Instant::now(),
                connections: HashMap::new(),
                departures: HashMap::new(),
                takeover_wait: Duration::from_secs(2),
                opening: HashMap::new(),
                sessions: HashMap::new(),
                direct: None,
                drivers: Default::default(),
                quiet_interval: QUIET,
                seen: SeenOpens::default(),
                checks: Checks::new(records),
                pace: Turns::default(),
                outbox: VecDeque::new(),
                sent: Sent::default(),
                host,
                quitting: None,
                stop_deadline: None,
            }
            .run()
        })
        .expect("a thread for the relay client");
}

/// The connection that is up.
struct Up {
    seq: u64,
    /// An end heard during takeover still matters if the replacement fails.
    ended: Option<Ending>,
    connection: Connection,
    number: u64,
    renew_at: Option<Instant>,
    /// Original renewal deadline while retrying a background address check.
    resume_after_check: Option<Instant>,
    /// A renewal of this connection failed, so the next one cannot count
    /// on it having stayed open.
    renewal_failed: bool,
    check_due: Option<Check>,
    /// Start of a large client batch awaiting its broker subscription reply.
    upload: Option<Instant>,
    upload_bytes: usize,
    upload_flushed: Option<Instant>,
    upload_stalled: bool,
    /// Only one automatic takeover until the broker confirms progress.
    upload_retried: bool,
    access: Option<zeroize::Zeroizing<String>>,
    discovered: bool,
    config: RelayConfig,
}

impl Up {
    fn upload_progress(&self) -> Option<Instant> {
        self.upload.map(|at| {
            self.upload_flushed
                .unwrap_or_else(|| at.max(self.connection.last_write()))
        })
    }

    // A socket can buffer a whole publish at once. Once the check has
    // also left the writer, allow time for those bytes on a 10 KiB/s link.
    fn retry_after(&self) -> Duration {
        if self.upload_flushed.is_some() {
            UPLOAD_RETRY.max(
                Duration::from_secs_f64(self.upload_bytes as f64 / 10_240.0)
                    + Duration::from_secs(1),
            )
        } else {
            UPLOAD_RETRY
        }
    }

    fn check_deadline(&self) -> Option<Instant> {
        let check = self.check_due?;
        if !check.issued {
            // Foreground checks queue behind data on the same socket.
            return Some(
                check
                    .hard
                    .max(self.connection.last_write() + CONNECT_TIMEOUT),
            );
        }
        Some(check.deadline(self.connection.last_read()))
    }
}

/// A stalled upload gets one fresh transport even when the network
/// identity stays the same, as it can under a VPN.
const UPLOAD_RETRY: Duration = Duration::from_secs(6);

/// A queued check has a hard bound even when the writer makes no progress.
#[derive(Clone, Copy)]
struct Check {
    quick: bool,
    attempted: bool,
    probe: bool,
    hard: Instant,
    sent: Option<Instant>,
    issued: bool,
}

fn broker_blocks(uploading: bool, check: Option<Check>) -> bool {
    uploading || check.is_some_and(|c| c.issued)
}

impl Check {
    fn new(now: Instant) -> Self {
        Self {
            quick: false,
            attempted: false,
            probe: true,
            hard: now + CONNECT_TIMEOUT,
            sent: None,
            issued: false,
        }
    }

    fn deadline(&self, last_progress: Instant) -> Instant {
        self.sent.map_or(self.hard, |sent| {
            self.hard.min(
                sent.max(last_progress)
                    + Duration::from_secs(if self.quick && !self.attempted { 1 } else { 3 }),
            )
        })
    }
}

/// An `open` sent, waiting for its `accept`.
struct Pending {
    peer: Id,
    opening: Opening,
    dsk: SigningPublicKey,
    reply: mpsc::Sender<Result<Carried, String>>,
}

/// A session that is open, and the stream the router reads it from.
struct Held {
    peer: Id,
    session: Owner,
    lines: mpsc::Sender<String>,
    why: Arc<Mutex<String>>,
    /// A queued probe or the deadline for its answer.
    probed: Option<Probe>,
    next_probe: u64,
    // A host can drop this session while the connection stays up.
    last_data: Instant,
    screen: Option<String>,
}

impl Held {
    fn queue_probe(&mut self, foreground: bool, now: Instant) -> Result<Vec<Vec<u8>>, Stop> {
        let request = self.next_probe;
        self.next_probe -= 1;
        let mut line = format!(r#"{{"id":{request},"method":"ping""#);
        if let Some(params) = self
            .screen
            .as_deref()
            .and_then(|line| line.strip_prefix(crate::protocol::SCREEN_PING))
        {
            line.push_str(r#","params":"#);
            line.push_str(params);
        } else {
            line.push('}');
        }
        let frames = self.session.send(&Outgoing::Message(line), now)?;
        // A request flushes the batch. Its last part completes the ping.
        self.probed = Some(Probe::new(
            self.session.session().last_number(),
            foreground.then_some(request),
            now,
        ));
        Ok(frames)
    }

    fn probe_expired(&self, blocked: bool, drained: Instant) -> bool {
        self.probed
            .as_ref()
            .and_then(|probe| probe.deadline(blocked))
            .is_some_and(|due| drained >= due)
    }

    fn answered(&mut self, received: &Received, now: Instant) -> bool {
        if !received.delivered() {
            return false;
        }
        self.last_data = now;
        if self
            .probed
            .as_mut()
            .is_some_and(|probe| probe.answered(&received.incoming, now))
        {
            self.probed = None;
            return true;
        }
        false
    }

    fn returned(&mut self, now: Instant) {
        if let Some(probe) = &mut self.probed {
            probe.returned(now);
        }
        if let Some(paths) = self.session.paths() {
            paths.returned(now);
        }
    }

    fn quiet_probe(&self, interval: Duration) -> Option<Instant> {
        (self.probed.is_none() && self.session.session().repairing())
            .then_some(self.last_data + interval)
    }
}

#[derive(Clone, Copy)]
enum ProbeReason {
    Screen,
    Liveness,
    Renewal,
    ForegroundRenewal,
    Foreground,
}

impl ProbeReason {
    fn needs_ping(self, pending: Option<&mut Probe>, now: Instant) -> bool {
        match (self, pending) {
            (Self::Screen, _) => false,
            (_, None) => true,
            (Self::Liveness, Some(_)) => false,
            (Self::Foreground | Self::ForegroundRenewal, Some(probe)) if probe.reply.is_none() => {
                true
            }
            (Self::Foreground | Self::ForegroundRenewal | Self::Renewal, Some(probe)) => {
                // A broker check or takeover can block the queue. Once the ping
                // has left, another return cannot extend its answer deadline.
                probe.restart_queue_wait(now);
                false
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeWait {
    Ordinary,
    LinkLost,
    Returned,
}

/// A queued ping is identified by its own session's final data counter.
struct Probe {
    queued: Option<u64>,
    reply: Option<u64>,
    since: Instant,
    wait: ProbeWait,
}

impl Probe {
    fn new(counter: u64, reply: Option<u64>, now: Instant) -> Self {
        Self {
            queued: Some(counter),
            reply,
            since: now,
            wait: ProbeWait::Ordinary,
        }
    }

    // A broker check has its own deadline. A lost link can also leave
    // the ping queued on an ended socket during credential preparation.
    fn deadline(&self, blocked: bool) -> Option<Instant> {
        if self.wait == ProbeWait::LinkLost {
            return Some(self.since + QUIET);
        }
        (self.queued.is_none() || !blocked).then_some(self.since + PROBE_WAIT)
    }

    fn returned(&mut self, now: Instant) {
        if self.wait == ProbeWait::LinkLost {
            self.since = now;
        }
        self.wait = ProbeWait::Returned;
    }

    fn restart_queue_wait(&mut self, now: Instant) {
        if self.queued.is_some() {
            self.since = now;
        }
    }

    fn submitted(&mut self, counter: u64, now: Instant) {
        if self.queued == Some(counter) {
            self.queued = None;
            self.since = now;
        }
    }

    fn answered(&mut self, incoming: &[Incoming], now: Instant) -> bool {
        if self.queued.is_some() {
            return false;
        }
        let Some(id) = self.reply else { return true };
        // Each newly delivered frame can precede the ping reply in the peer's queue.
        self.since = now;
        incoming.iter().any(|record| {
            #[derive(serde::Deserialize)]
            struct Reply {
                id: u64,
                #[serde(rename = "result", alias = "error")]
                _result: serde::de::IgnoredAny,
            }
            matches!(record, Incoming::Line(line) if serde_json::from_str::<Reply>(line).is_ok_and(|reply| reply.id == id))
        })
    }
}

// A probe belongs to one peer, session and numbered data frame.
fn pending_probe(
    sessions: &mut HashMap<Id, Held>,
    peer: Id,
    header: FrameHeader,
) -> Option<(&mut Probe, u64)> {
    let held = sessions.get_mut(&header.session)?;
    if header.kind != FrameKind::Data || held.peer != peer {
        return None;
    }
    Some((held.probed.as_mut()?, header.counter))
}

// The writer takes ownership under the access lock, even on a failed write.
fn submit<T>(
    authority: &Authority,
    to: Option<Id>,
    frame: Vec<u8>,
    probe: Option<(&mut Probe, u64)>,
    write: impl FnOnce(Vec<u8>) -> T,
) -> Option<T> {
    authority.submit(to, frame, |frame| {
        if let Some((probe, counter)) = probe {
            probe.submitted(counter, Instant::now());
        }
        write(frame)
    })
}

enum Ended {
    Reconnect(&'static str),
    Stop,
    Dropped(Ending),
}

/// Only the runner may extend a lease, after checking the identity and
/// applying removals saved since this read began.
pub struct Devices {
    generation: u64,
    announce: bool,
    checking_head: bool,
    started: Option<Duration>,
    result: Result<(Peers, bool, bool), Unready>,
}

enum Read {
    Resume,
    Look,
    Refresh,
    Head(Id, RemovalHead),
}

pub(super) const UNPUBLISHED: &str = "Chord couldn’t send the connection request in time.";

pub(super) const ACCEPT_EXPIRED: &str = "the machine did not answer through the relay: it is asleep, offline, or its Chord is not running";

pub struct Publication {
    pub(super) by: Instant,
    pub(super) sent: mpsc::Sender<u64>,
}

type OpenReply = mpsc::Sender<Result<Carried, String>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reason {
    Resume,
    Timed,
    Upload,
    Wake,
    Network,
}

/// All peers share one subscription. A stalled peer may prompt a renewal
/// once per interval, and late timeouts cannot replace the new socket.
#[derive(Default)]
struct Recovery {
    next: Option<Instant>,
    delay: Duration,
    failed: HashMap<Id, Instant>,
    owner: Option<Id>,
    data: HashMap<Id, Instant>,
}

impl Recovery {
    fn connected(&mut self) {
        self.failed.clear();
        self.data.clear();
    }

    fn success(&mut self, peer: Id) {
        self.failed.remove(&peer);
        if self.owner == Some(peer) {
            self.owner = None;
            self.next = None;
            self.delay = Duration::ZERO;
        }
    }

    fn due(&mut self, peer: Id, since: Instant, now: Instant) -> bool {
        if self
            .failed
            .insert(peer, now)
            .is_none_or(|last| now.duration_since(last) > Duration::from_secs(120))
        {
            return false;
        }
        self.available(peer, since, now)
    }

    fn available(&mut self, peer: Id, since: Instant, now: Instant) -> bool {
        if self.next.is_some_and(|next| now < next)
            || self
                .data
                .iter()
                .any(|(&other, &at)| other != peer && at >= since)
        {
            return false;
        }
        self.delay = (self.delay * 2).clamp(Duration::from_secs(30), Duration::from_secs(600));
        self.owner = Some(peer);
        self.next = Some(now + self.delay);
        true
    }
}

pub struct Credentials {
    number: u64,
    seq: u64,
    result: Result<super::lookup::Prepared, Unready>,
    retried: bool,
}

struct Running<H: Hosts> {
    lookup: Lookup,
    broker_since: u64,
    journal: Journal,
    account: Arc<dyn HostAccount>,
    carriers: Vec<Carrier>,
    /// Where the removals this client verified are kept, so that a server
    /// that later leaves one out cannot hide it.
    removals: PathBuf,
    /// Removal heads other devices said they hold that the log has not
    /// reached yet.
    wanted: HashMap<Id, RemovalHead>,
    /// The server withholds a removal another device holds: nothing is
    /// opened until it gives it.
    withheld: bool,
    /// A device showed a removals head not read for yet, and the account is
    /// read for it within [`REREAD_SOONEST`], or before anything opens.
    reread_due: bool,
    reading: bool,
    read_generation: u64,
    read_again: Option<Read>,
    /// Opens wait for a current device list and a usable broker.
    deferred: Vec<(Id, OpenReply, Option<Publication>)>,
    shared: Arc<Mutex<Shared>>,
    changed: Arc<dyn Fn() + Send + Sync>,
    events: mpsc::Sender<Event<H>>,
    receiver: mpsc::Receiver<Event<H>>,
    me: Option<Identity>,
    peers: Peers,
    up: Option<Up>,
    preparing: Option<Reason>,
    recovery: Recovery,
    /// Connections a renewal replaced, by their number in the run, each
    /// kept until the broker ends it: what it heard before the new one
    /// took the client id over is still read, and dropping it would stop
    /// its reading at once.
    replaced: Vec<(u64, Connection)>,
    seq: u64,
    number: u64,
    carrier: usize,
    authority: Authority,
    peers_read: Instant,
    discovery: Option<Discovery>,
    /// The connection number of the last `here` taken from each device.
    connections: HashMap<Id, u64>,
    departures: HashMap<Id, Instant>,
    takeover_wait: Duration,
    opening: HashMap<Id, Pending>,
    sessions: HashMap<Id, Held>,
    direct: Option<Driver>,
    drivers: direct::Drivers,
    quiet_interval: Duration,
    /// The session ids devices opened with while it does not host.
    seen: SeenOpens,
    /// The checks of record versions held while the device does not host.
    checks: Checks,
    /// The connection's pace, shared by the client and the hosting.
    pace: Turns,
    outbox: VecDeque<(Id, Vec<u8>)>,
    /// The frames published lately, to publish again when a connection
    /// changes.
    sent: Sent,
    /// The device's hosting.
    host: H,
    /// Who asked the client to quit, told once it has.
    quitting: Option<mpsc::Sender<()>>,
    stop_deadline: Option<Instant>,
}

impl<H: Hosts> Running<H> {
    fn run(mut self) {
        let mut backoff = Backoff::default();
        loop {
            let wait = match self.bring_up() {
                Ok(()) => {
                    backoff.reset();
                    match self.serve() {
                        Ended::Reconnect(why) => {
                            let event = match why {
                                "broker liveness deadline" => Recorded::DropDeadline,
                                "the local identity changed" => Recorded::DropIdentity,
                                "the old relay connection ended during renewal" => {
                                    Recorded::DropRenewal
                                }
                                "the foreground socket closed" => Recorded::DropDisconnected,
                                _ => Recorded::DropNetwork,
                            };
                            self.dropped(why, event);
                            self.stand(Standing::Connecting);
                            backoff.reset();
                            Duration::ZERO
                        }
                        Ended::Stop => {
                            self.quit();
                            self.quitted();
                            return;
                        }
                        Ended::Dropped(ending) => {
                            if ending == Ending::NotAuthorized {
                                self.lookup.refused();
                            }
                            let event = Recorded::dropped(&ending);
                            self.dropped(
                                &format!("the relay connection dropped ({ending:?})"),
                                event,
                            );
                            self.stand(Standing::Connecting);
                            backoff.wait(random())
                        }
                    }
                }
                Err(Unready::RelayUnavailable(after)) => {
                    self.stand(Standing::Waiting(
                        "the relay is temporarily unavailable".into(),
                    ));
                    after
                }
                Err(Unready::SignedOut) => {
                    self.host_close_all(CloseReason::Removed, Instant::now());
                    self.stand(Standing::SignedOut);
                    SIGNED_OUT_WAIT
                }
                Err(Unready::Failed(why)) => match off_state(&why) {
                    Some(state) => {
                        self.stand(Standing::Off(
                            state,
                            why[why.find(':').map_or(0, |at| at + 1)..].to_string(),
                        ));
                        LONG_WAIT
                    }
                    None => {
                        self.stand(Standing::Waiting(why));
                        backoff.wait(random())
                    }
                },
            };
            if self.idle(wait, &mut backoff) {
                self.quit();
                self.quitted();
                return;
            }
        }
    }

    fn stand(&self, standing: Standing) {
        let differs = {
            let mut shared = lock(&self.shared);
            let differs = shared.standing.as_ref() != Some(&standing);
            if standing == Standing::SignedOut {
                shared.roster = None;
            }
            shared.standing = Some(standing);
            differs
        };
        if differs {
            (self.changed)();
        }
    }

    /// Reads the account, the relay's state and the device list, connects,
    /// and asks who is there.
    fn bring_up(&mut self) -> Result<(), Unready> {
        let before = self.account.identity()?;
        let held = self.held_removals(&before);
        let from = held
            .as_ref()
            .and_then(|held| held.aspks.first())
            .or(before.aspks.first())
            .cloned()
            .ok_or_else(|| Unready::Failed("no account signing key is trusted".into()))?;
        // The relay address depends on the signed-in device, not the
        // account's signing key chain. Verify both before connecting.
        let account = &*self.account;
        let lookup = &self.lookup;
        let address = |device| lookup.read(device, || account.relay_now(), account, None, random);
        let reconnecting = self
            .me
            .as_ref()
            .is_some_and(|was| was.device == before.device && was.account == before.account);
        let (keys, config) = thread::scope(|scope| {
            let reading = reconnecting.then(|| scope.spawn(|| address(before.device)));
            let keys = account.follow_keys(&from);
            (
                keys,
                reading.map(|work| work.join().expect("relay address lookup")),
            )
        });
        let newer = match keys {
            Ok(newer) => newer,
            // The removals held stand while the device trusts the key they
            // stand under; otherwise the chain to the one it trusts is read
            // at the next bring-up.
            Err(Unready::Failed(why)) if before.aspks.first() == Some(&from) => {
                eprintln!("reading the account's keys: {why}");
                Some(Vec::new())
            }
            Err(error) => return Err(error),
        };
        let mut me = self.account.identity()?;
        let config = config
            .filter(|_| me.device == before.device && me.account == before.account)
            .unwrap_or_else(|| address(me.device))?;
        match config.state {
            RelayState::On => {}
            RelayState::Off => {
                return Err(Unready::Failed(
                    "off:the relay is not on for this account".into(),
                ))
            }
            RelayState::Blocked => {
                return Err(Unready::Failed(
                    "blocked:the account is cut off from the relay".into(),
                ))
            }
            RelayState::UpgradeRequired => {
                return Err(Unready::Failed(format!(
                    "upgrade:the relay needs Chord {} or later",
                    config.min_chord_version
                )))
            }
            RelayState::Unknown => {
                return Err(Unready::Failed("unknown:the relay is not available".into()))
            }
        }
        self.stand(Standing::Connecting);
        if self
            .me
            .as_ref()
            .is_some_and(|was| was.device != me.device || was.account != me.account)
        {
            self.host_close_all(CloseReason::Removed, Instant::now());
            // Signed in again as another device: nothing of the old one goes on.
            self.wanted.clear();
            self.peers = Peers::default();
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
        for (from, head) in waited {
            self.wanted.entry(from).or_insert(head);
        }
        let events = self.events.clone();
        self.authority.watch(&*self.account, &me, move || {
            let _ = events.send(Event::LocalAccess);
        });
        let (peers, withheld) = self
            .authority
            .read(&*self.account, &me, log, &mut self.wanted)?;
        self.keep_removals(&me, peers.removals());
        lock(&self.shared).roster = Some((me.account, peers.listed.clone()));
        self.peers = peers;
        self.withheld = withheld;
        self.peers_read = Instant::now();

        let (account, device) = (me.account, me.device);
        self.me = Some(me);
        // Hosted sessions survive a failed reconnect.
        self.sync_host();
        let up = self.connect(account, device, None)?;
        let number = up.number;
        self.up = Some(up);
        self.journal.record(Recorded::Connected);
        self.sync_host();
        self.say_here(number, false);
        self.discovery = Some(Discovery::new(Instant::now()));
        lock(&self.shared).discovering = true;
        self.stand(Standing::Connected);
        self.account.mail();
        Ok(())
    }

    fn connect(&mut self, account: Id, device: Id, stale: Option<&str>) -> Result<Up, Unready> {
        self.number = connection_number(unix_millis(), self.number);
        let carriers = &self.carriers;
        let opened = self.lookup.connect(
            &*self.account,
            account,
            device,
            (carriers, &mut self.carrier),
            self.number,
            stale,
        )?;
        Ok(self.activate(opened))
    }

    fn activate(&mut self, opened: super::lookup::Opened) -> Up {
        let mut connection = opened.connection;
        self.seq += 1;
        self.recovery.connected();
        lock(&self.shared).connection = self.seq;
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
        Up {
            seq,
            ended: None,
            connection,
            number: self.number,
            renew_at: Some(opened.renew_at),
            resume_after_check: None,
            renewal_failed: false,
            check_due: None,
            upload: None,
            upload_bytes: 0,
            upload_flushed: None,
            upload_stalled: false,
            upload_retried: false,
            access: opened.access,
            discovered: opened.discovered,
            config: opened.config,
        }
    }

    /// Says to every device that this one is here, asking each to answer.
    /// This device does not let itself be opened.
    fn ask(&mut self, connection: u64) {
        self.announce(connection, None, true);
    }

    fn announce(&mut self, connection: u64, to: Option<Id>, answer: bool) {
        let Some(me) = &self.me else { return };
        let here = Here {
            flags: if answer { here_flags::ANSWER } else { 0 },
            frames_oldest: 1,
            frames_newest: 1,
            protocol: RANGE,
            chord_version: env!("CARGO_PKG_VERSION").to_string(),
            time: unix_now(),
            removals: self.peers.removals().head(),
        };
        let body = sign_here(&me.keys, &me.account, &me.device, connection, &here);
        let frame = FrameHeader {
            kind: FrameKind::Here,
            session: NO_SESSION,
            counter: connection,
        }
        .frame(&body)
        .expect("a here fits in a frame");
        let _ = self.publish_at_once(to, frame);
    }

    /// Serves the connection that is up until it drops or the runner stops.
    fn serve(&mut self) -> Ended {
        let mut marker = None;
        let mut flush_queued = false;
        loop {
            // Busy sessions can keep the event queue nonempty past a deadline.
            if self
                .up
                .as_ref()
                .and_then(|up| up.renew_at)
                .is_some_and(|due| self.account.relay_now() >= due)
            {
                self.schedule_lookup(false);
            }
            let now = Instant::now();
            let deadline = self.deadline(now);
            // A marker lets receipts already waiting run before expiry while
            // bounding how many later events can delay the timer.
            if now >= deadline && marker.is_none() {
                let _ = self.events.send(Event::Poll);
                marker = Some(now);
            }
            let event = self.next_event(deadline.saturating_duration_since(now));
            let now = Instant::now();
            match event {
                // Earlier connections on this broker can still carry session
                // frames. Only the active connection can end serving.
                Ok(Event::Heard(seq, heard)) => match heard {
                    Got::CheckSent => {
                        if let Some(up) = self.up.as_mut().filter(|up| up.seq == seq) {
                            if up.upload.is_some() {
                                up.upload_flushed = Some(now);
                            } else if let Some(check) =
                                up.check_due.as_mut().filter(|check| check.issued)
                            {
                                self.journal.record(Recorded::CheckSent);
                                check.sent = Some(now);
                            }
                        }
                    }
                    Got::Checked => {
                        if let Some(up) = self.up.as_mut().filter(|up| up.seq == seq) {
                            if let Some(since) = up.upload.take() {
                                up.upload_retried = false;
                                self.sent.retain_from(since, now);
                                self.pace.confirmed(since, now);
                                for held in self.sessions.values_mut() {
                                    if let Some(probe) = &mut held.probed {
                                        probe.restart_queue_wait(now);
                                    }
                                }
                            } else if let Some(check) = up.check_due.take() {
                                if self.preparing == Some(Reason::Resume) && up.ended.is_none() {
                                    self.preparing = None;
                                    self.host.set_renewing(false);
                                }
                                self.journal.record(Recorded::CheckAnswered);
                                if check.probe {
                                    self.probe(None, ProbeReason::Foreground, now);
                                }
                            }
                        }
                    }
                    Got::Frame { .. } if seq < self.broker_since => {}
                    Got::Frame { topic, frame } => {
                        self.host_heard(&topic, &frame, now, seq);
                        self.heard(&topic, &frame, now, seq);
                    }
                    Got::Ended(ending) => {
                        if let Some(up) = self.up.as_mut().filter(|up| up.seq == seq) {
                            if self.preparing.is_none() {
                                if up.check_due.is_some_and(|c| c.quick)
                                    && matches!(ending, Ending::Disconnected | Ending::Dropped(_))
                                {
                                    self.up = None;
                                    return Ended::Reconnect("the foreground socket closed");
                                }
                                self.up = None;
                                return Ended::Dropped(ending);
                            }
                            up.ended = Some(ending);
                        } else {
                            self.replaced.retain(|(of, _)| *of != seq);
                        }
                    }
                },
                Ok(Event::Stop { deadline, done }) => {
                    self.stop_deadline = Some(deadline);
                    self.quitting = Some(done);
                    return Ended::Stop;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ended::Stop,
                Ok(Event::Quit(done)) => {
                    self.quitting = Some(done);
                    return Ended::Stop;
                }
                Ok(Event::LocalAccess) => {
                    if self.local_access().is_err() {
                        return Ended::Reconnect("the local identity changed");
                    }
                }
                Ok(Event::Look) => {
                    if self.lookup.retry_now() {
                        self.schedule_lookup(true);
                    }
                    self.reread(Read::Look);
                }
                Ok(Event::Host(hosting)) => self.set_hosting(hosting),
                Ok(Event::HostLine(session, line)) => {
                    let waiting = self.host.waiting(now);
                    self.host_line(session, &line, now);
                    // Encoding a large answer can span the next send slot.
                    // Give requests already received a chance to move a
                    // missing frame ahead of the backlog before spending it.
                    if !flush_queued
                        && send_slot_opened(&mut self.pace, waiting, now, Instant::now())
                    {
                        let _ = self.events.send(Event::Flush);
                        flush_queued = true;
                    }
                }
                Ok(
                    Event::Direct
                    | Event::Background
                    | Event::Locked(_)
                    | Event::Viewing(_)
                    | Event::LocalGrant
                    | Event::LocalNetwork,
                ) => {}
                Ok(Event::EnableDirect(_)) => unreachable!(),
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::DirectForTest { .. }) => unreachable!(),
                Ok(Event::Flush) => flush_queued = false,
                Ok(Event::HostGone(session)) => self.host_gone(session, now),
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::Withhold(withhold)) => {
                    self.withheld = withhold;
                    self.sync_host();
                }
                Ok(Event::Disconnect(device)) => self.host_disconnect(&device, now),
                Ok(Event::Sleeping(done)) => {
                    self.host_sleeping(now);
                    // The announcement goes, as far as the pace lets it,
                    // before the machine may sleep.
                    self.flush(now);
                    let _ = done.send(());
                }
                Ok(Event::Credentials(credentials)) => {
                    if let Some(end) = self.credentials(*credentials) {
                        return end;
                    }
                }
                Ok(Event::Devices(devices)) => self.devices(*devices),
                Ok(Event::RelayRead(result, resume)) => {
                    let result = *result;
                    if let Some(up) = self.up.as_mut().filter(|up| up.seq == result.seq) {
                        match result.config {
                            Ok(config) if config.state == RelayState::On => {
                                if resume.is_some()
                                    && same_endpoint(&up.config, &config)
                                    && !(up.access.is_some() && self.lookup.ticketed())
                                {
                                    up.renew_at = resume;
                                } else {
                                    self.renew(Reason::Timed);
                                }
                            }
                            Err(Unready::RelayUnavailable(after)) => {
                                let retry = self.account.relay_now() + after;
                                up.resume_after_check = resume.filter(|due| *due > retry);
                                up.renew_at = Some(retry);
                            }
                            _ => {
                                self.up = None;
                                self.replaced.clear();
                                return Ended::Dropped(Ending::Disconnected);
                            }
                        }
                    }
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::DeadlineForTest(reply)) => {
                    let _ = reply.send((self.up.as_ref().and_then(|up| up.renew_at), self.carrier));
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::RenewForTest) => self.schedule_lookup(false),
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::Reannounce) => {
                    if let Some(up) = &mut self.up {
                        up.number += 1;
                        let number = up.number;
                        self.say_here(number, false);
                    }
                }
                Ok(Event::Network) => {
                    self.lookup.retry_now();
                    self.journal.record(Recorded::NetworkRenewal);
                    if self.renew(Reason::Network) {
                        return Ended::Reconnect("the network changed");
                    }
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::SessionsForTest(reply)) => {
                    let _ = reply.send(self.sessions.keys().copied().collect());
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::OldEndedForTest(reply)) => {
                    let _ = reply.send(self.up.as_ref().is_some_and(|up| up.ended.is_some()));
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::ExpireCheckForTest) => {
                    if let Some(check) = self.up.as_mut().and_then(|up| up.check_due.as_mut()) {
                        check.issued = true;
                        check.hard = now;
                    }
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::EndDiscoveryForTest) => {
                    self.discovery = None;
                    lock(&self.shared).discovering = false;
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::PollHostForTest(offset)) => self.host_poll(Instant::now() + offset),
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::PollClientForTest(offset)) => {
                    let drained = Instant::now();
                    self.poll(drained + offset, drained);
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::DrainForTest(offset, reply)) => {
                    let at = Instant::now() + offset;
                    self.host_poll(at);
                    self.poll(at, at);
                    let _ = reply.send(self.sessions.len() + self.host.session_count());
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::TakeoverWaitForTest(wait)) => self.takeover_wait = wait,
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::QuietForTest(interval, reply)) => {
                    let _ = reply.send(std::mem::replace(&mut self.quiet_interval, interval));
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::PaceForTest(frames, done)) => {
                    self.pace = Turns::limited(frames);
                    let _ = done.send(());
                }
                Ok(request @ (Event::Check | Event::Resume | Event::Metered)) => {
                    let mut due = Check::new(now);
                    due.quick = matches!(request, Event::Resume);
                    due.probe = !matches!(request, Event::Metered);
                    if due.quick {
                        if self.lookup.retry_now() {
                            self.schedule_lookup(true);
                        }
                        self.reread(Read::Resume);
                    }
                    if let Some(up) = &mut self.up {
                        if let Some(waiting) = &mut up.check_due {
                            waiting.quick |= due.quick;
                            waiting.probe |= due.probe;
                        } else {
                            self.journal.record(Recorded::CheckQueued);
                            up.check_due = Some(due);
                        }
                    }
                }
                Ok(Event::Woke) => {
                    self.lookup.retry_now();
                    self.renew(Reason::Wake);
                }
                Ok(Event::Open(device, reply, publish)) => self.open(device, reply, publish),
                Ok(Event::Unpublished) => self.journal.record(Recorded::Unpublished),
                Ok(Event::OpenResult(seq, peer, _, None)) => {
                    if seq == self.seq {
                        self.recovery.success(peer);
                    }
                }
                Ok(Event::OpenResult(seq, peer, start, Some(stage))) => {
                    self.journal.record(Recorded::OpenTimeout(stage));
                    if self.preparing.is_none()
                        && seq == self.seq
                        && self.recovery.due(peer, start, now)
                    {
                        self.journal.record(Recorded::OpenRenewal);
                        self.renew(Reason::Wake);
                    }
                }
                Ok(Event::Line(session, line)) => self.send(session, &line, now),
                Ok(Event::Gone(session)) => {
                    if let Some(paths) = self
                        .sessions
                        .get_mut(&session)
                        .and_then(|h| h.session.paths())
                    {
                        if let Err(stop) = paths.close(now) {
                            self.stopped(session, stop);
                        }
                    } else {
                        self.end(session, End::Close(CloseReason::Done), "");
                    }
                }
                Ok(Event::Poll) | Err(mpsc::RecvTimeoutError::Timeout) => {
                    let drained = marker.take().unwrap_or(now);
                    self.drive();
                    let now = Instant::now();
                    self.host_poll_through(now, drained);
                    // A slow radio gets one parallel credential read. Until
                    // takeover the old subscription can still win the race.
                    if self.preparing.is_none()
                        && self.up.as_mut().is_some_and(|up| {
                            if !up.check_deadline().is_some_and(|due| drained >= due) {
                                return false;
                            }
                            let check = up.check_due.as_mut().unwrap();
                            let start = check.quick && !check.attempted;
                            check.attempted = true;
                            start
                        })
                    {
                        self.renew(Reason::Resume);
                    }
                    if self.preparing.is_none()
                        && self.up.as_ref().is_some_and(|up| {
                            up.upload_progress()
                                .is_some_and(|at| drained >= at + CONNECT_TIMEOUT)
                                || up.check_deadline().is_some_and(|due| drained >= due)
                        })
                    {
                        self.up = None;
                        self.replaced.clear();
                        self.journal.record(Recorded::CheckExpired);
                        return Ended::Reconnect("broker liveness deadline");
                    }
                    if let Some(up) = self.up.as_mut() {
                        if !up.upload_stalled
                            && up
                                .upload_progress()
                                .is_some_and(|at| now >= at + RESEND_WINDOW)
                        {
                            up.upload_stalled = true;
                            self.journal.record(Recorded::UploadStalled);
                        }
                    }
                    if self.up.as_ref().is_some_and(|up| {
                        !up.upload_retried
                            && up
                                .upload_progress()
                                .is_some_and(|at| now >= at + up.retry_after())
                    }) {
                        self.renew(Reason::Upload);
                    }
                    if now >= self.peers_read + PEERS_EVERY
                        || (self.reread_due && now >= self.peers_read + REREAD_SOONEST)
                    {
                        self.reread(Read::Refresh);
                    }
                    match self.discovery.as_mut().and_then(|burst| burst.take(now)) {
                        Some(true) => {
                            if let Some(number) = self.up.as_ref().map(|up| up.number) {
                                self.say_here(number, false);
                            }
                        }
                        Some(false) => {
                            self.discovery = None;
                            lock(&self.shared).discovering = false;
                            (self.changed)();
                        }
                        None => {}
                    }
                    self.poll(Instant::now(), drained);
                }
            }
            if !self.deferred.is_empty() && !self.reading && self.preparing.is_none() {
                for (device, reply, publish) in std::mem::take(&mut self.deferred) {
                    self.open(device, reply, publish);
                }
            }
            self.drive();
            if !flush_queued {
                self.flush(Instant::now());
            }
        }
    }

    // A generation raised by tell must be adopted even during reconnect.
    fn next_event(&mut self, wait: Duration) -> Result<Event<H>, mpsc::RecvTimeoutError> {
        let event = self.receiver.recv_timeout(wait)?;
        self.direct_event(&event);
        match event {
            Event::EnableDirect(setup) => {
                if crate::relay::direct::driver::ENABLED {
                    self.journal.direct(crate::relay::journal::Direct::Setup);
                    self.configure(setup.host, direct::Source::Platform(setup));
                } else {
                    self.journal.direct(crate::relay::journal::Direct::Disabled);
                }
                Ok(Event::Direct)
            }
            #[cfg(any(test, feature = "test-support"))]
            Event::DirectForTest { host, network } => {
                self.configure(host, direct::Source::Test(network));
                Ok(Event::Direct)
            }
            other => Ok(other),
        }
    }

    fn drive(&mut self) {
        let out = self.host.drive(None);
        self.apply_host(out);
        let Some(driver) = &mut self.direct else {
            return;
        };
        if self.withheld || self.up.is_none() {
            driver.invalidate();
            return;
        }
        driver.drain();
        let ids: Vec<_> = self
            .sessions
            .iter()
            .filter_map(|(&id, h)| matches!(h.session, Owner::Negotiated(_)).then_some(id))
            .collect();
        for id in ids {
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            if self.peers.allowed(&held.peer).is_err() {
                self.end(
                    id,
                    End::Close(CloseReason::Removed),
                    "the machine was removed from your account",
                );
                continue;
            }
            let gap = held.session.session().has_gap();
            let paths = held.session.paths().unwrap();
            let result = self.direct.as_mut().unwrap().step(
                paths,
                &mut self.sent,
                &mut self.outbox,
                |counter, now| {
                    if let Some(probe) = &mut held.probed {
                        probe.submitted(counter, now);
                    }
                },
            );
            let failed = paths.take_failure();
            let now = Instant::now();
            match result {
                Ok(Some(received)) => self.deliver(id, gap, received, now),
                Err(stop) => self.stopped(id, stop),
                Ok(None) => {}
            }
            if !failed {
                continue;
            }
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            // The new connection can announce itself before the link reports EOF.
            let returned = held
                .probed
                .as_ref()
                .is_some_and(|p| p.wait == ProbeWait::Returned);
            if ProbeReason::Foreground.needs_ping(held.probed.as_mut(), now) {
                #[cfg(any(test, feature = "test-support"))]
                if let Some(driver) = &self.direct {
                    driver.probe();
                }
                self.probe_session(id, true, now);
            }
            if let Some(held) = self.sessions.get_mut(&id) {
                if returned {
                    held.returned(now);
                } else if let Some(probe) = &mut held.probed {
                    probe.wait = ProbeWait::LinkLost;
                }
            }
        }
    }

    fn deadline(&mut self, now: Instant) -> Instant {
        let mut deadline = self.peers_read
            + if self.reread_due {
                REREAD_SOONEST
            } else {
                PEERS_EVERY
            };
        // An expired check on the old socket cannot decide a takeover.
        if let Some(up) = self.up.as_ref().filter(|_| self.preparing.is_none()) {
            if let Some(due) = up.renew_at {
                deadline = deadline.min(due);
            }
            if let Some(at) = up.upload_progress() {
                deadline = deadline.min(
                    at + if !up.upload_stalled {
                        RESEND_WINDOW
                    } else if !up.upload_retried {
                        up.retry_after()
                    } else {
                        CONNECT_TIMEOUT
                    },
                );
            }
            if let Some(due) = up.check_deadline() {
                deadline = deadline.min(due);
            }
        }
        if let Some(due) = self.discovery.as_ref().and_then(Discovery::deadline) {
            deadline = deadline.min(due);
        }
        if let Some(&due) = self.departures.values().min() {
            deadline = deadline.min(due);
        }
        for pending in self.opening.values() {
            deadline = deadline.min(pending.opening.deadline());
        }
        let blocked = self.waiting_for_broker();
        for held in self.sessions.values() {
            if let Owner::Negotiated(paths) = &held.session {
                if let Some(due) = paths.recovery_deadline().filter(|_| !blocked) {
                    deadline = deadline.min(due);
                }
            }
            if let Some(due) = held.session.deadline(now) {
                deadline = deadline.min(due);
            }
            if let Some(due) = held.quiet_probe(self.quiet_interval) {
                deadline = deadline.min(due);
            }
            if let Some(due) = held
                .probed
                .as_ref()
                .and_then(|probe| probe.deadline(blocked))
            {
                deadline = deadline.min(due);
            }
        }
        if !blocked {
            let waiting = self.client_waiting(now).map(|(_, size)| size);
            if let Some(paced) = self.pace.due(now, waiting, self.host.waiting(now)) {
                deadline = deadline.min(paced);
            }
        }
        if let Some(due) = self.checks.deadline() {
            deadline = deadline.min(due);
        }
        if let Some(due) = self.direct.as_ref().and_then(Driver::deadline) {
            deadline = deadline.min(due);
        }
        if let Some(due) = self.host_deadline(now) {
            deadline = deadline.min(due);
        }
        deadline
    }

    /// Waits `period` without a connection, refusing the opens asked for
    /// meanwhile; whether a stop came. A look ends the wait at once.
    fn idle(&mut self, period: Duration, backoff: &mut Backoff) -> bool {
        let until = Instant::now() + period;
        loop {
            let now = Instant::now();
            if now >= until {
                return false;
            }
            let due = self.host_deadline(now).unwrap_or(until);
            if now >= due {
                self.host_poll(now);
                continue;
            }
            let left = due.min(until) - now;
            match self.next_event(left) {
                Ok(Event::Stop { deadline, done }) => {
                    self.stop_deadline = Some(deadline);
                    self.quitting = Some(done);
                    return true;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                Ok(Event::Quit(done)) => {
                    self.quitting = Some(done);
                    return true;
                }
                Ok(Event::LocalAccess) => {
                    let _ = self.local_access();
                }
                Ok(Event::Look | Event::Woke | Event::Network | Event::Resume) => {
                    self.lookup.retry_now();
                    backoff.reset();
                    return false;
                }
                Ok(Event::Metered) => {}
                Ok(Event::Check) => {
                    backoff.reset();
                    return false;
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::PollHostForTest(offset)) => self.host_poll(Instant::now() + offset),
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::PollClientForTest(_)) => {}
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::QuietForTest(interval, reply)) => {
                    let _ = reply.send(std::mem::replace(&mut self.quiet_interval, interval));
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::PaceForTest(frames, done)) => {
                    self.pace = Turns::limited(frames);
                    let _ = done.send(());
                }
                Ok(Event::Open(_, reply, _)) => {
                    let _ = reply.send(Err(unreachable_why(&lock(&self.shared).standing)));
                }
                Ok(Event::Host(hosting)) => self.set_hosting(hosting),
                Ok(Event::HostLine(session, line)) => {
                    self.host_line(session, &line, Instant::now());
                    self.flush(Instant::now());
                }
                Ok(Event::HostGone(session)) => {
                    self.host_gone(session, Instant::now());
                    self.flush(Instant::now());
                }
                #[cfg(any(test, feature = "test-support"))]
                Ok(Event::Withhold(withhold)) => {
                    self.withheld = withhold;
                    self.sync_host();
                }
                Ok(Event::Disconnect(device)) => {
                    self.host_disconnect(&device, Instant::now());
                    self.flush(Instant::now());
                }
                Ok(Event::Sleeping(done)) => {
                    let _ = done.send(());
                }
                // A frame still coming from a connection renewed before the
                // drop goes to the sessions hosted here, which outlast the
                // drop. The drop ended every session opened from here and
                // listed every device offline, so nothing else takes it: a
                // `here` would list a device online with no connection up
                // to reach it by.
                Ok(Event::Heard(seq, Got::Frame { topic, frame })) if seq >= self.broker_since => {
                    self.host_heard(&topic, &frame, Instant::now(), seq);
                    self.flush(Instant::now());
                }
                Ok(Event::Heard(seq, Got::Ended(_))) => {
                    self.replaced.retain(|(of, _)| *of != seq);
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
    }

    /// A frame the connection heard.
    fn heard(&mut self, topic: &Topic, frame: &[u8], now: Instant, seq: u64) {
        let Ok((header, body)) = FrameHeader::parse(frame) else {
            return;
        };
        let Some(me) = &self.me else { return };
        if super::says_mail(topic, frame, &me.device) {
            self.account.mail();
            return;
        }
        let from = match topic {
            Topic::All { from, .. } => *from,
            Topic::Device { from, to, .. } if *to == me.device => *from,
            _ => return,
        };
        if from == me.device {
            return;
        }
        match header.kind {
            FrameKind::Here => {
                let to_all = matches!(topic, Topic::All { .. });
                self.here(from, header.counter, body, to_all, now);
            }
            FrameKind::Gone => {
                // A device's will names the connection it was left by. One
                // left by a connection the device has since replaced, heard
                // late on a connection this one renewed, says nothing of
                // the connection it is on now.
                if self
                    .connections
                    .get(&from)
                    .is_some_and(|&on| header.counter < on)
                {
                    return;
                }
                // A takeover can deliver the old will just before the new
                // announcement. Keep a live reader through that interval.
                if !self.takeover_wait.is_zero()
                    && self.connections.get(&from) == Some(&header.counter)
                    && (self.sessions.values().any(|held| held.peer == from)
                        || self.opening.values().any(|pending| pending.peer == from)
                        || self.deferred.iter().any(|(peer, ..)| *peer == from))
                {
                    self.journal.record(Recorded::PeerHold);
                    self.departures
                        .entry(from)
                        .or_insert(now + self.takeover_wait);
                } else {
                    self.departures.remove(&from);
                    self.offline(from);
                }
            }
            FrameKind::Accept => self.accepted(from, header.session, body, now),
            // A device that does not let itself be opened answers a check
            // and refuses any other session at once to a device of the
            // account, rather than leaving it to wait.
            FrameKind::Open if !self.host.hosting() && self.peers.allowed(&from).is_ok() => {
                self.open_here(from, header.session, body, now);
            }
            FrameKind::Close if header.counter == 0 => {
                if let Some(pending) = self.opening.remove(&header.session) {
                    if pending.peer == from {
                        let reason = CloseReason::from(body.first().copied().unwrap_or(0));
                        self.journal.record(Recorded::ended(End::Closed(reason)));
                        let _ = pending.reply.send(Err(refusal(reason)));
                    } else {
                        self.opening.insert(header.session, pending);
                    }
                }
            }
            FrameKind::Data | FrameKind::Close if self.checks.holds(&header.session) => {
                let answered = self.checks.heard(from, &header, body, now);
                self.outbox.extend(answered);
            }
            FrameKind::Data | FrameKind::Close => self.session_frame(from, &header, body, now, seq),
            _ => {}
        }
    }

    /// An `open` from `from` while this device does not host: a check is
    /// taken and answered, and anything else refused with why.
    fn open_here(&mut self, from: Id, session: Id, body: &[u8], now: Instant) {
        if self.checks.holds(&session) {
            // The same `open` delivered twice.
            return;
        }
        let Some(me) = &self.me else { return };
        let opening = answering::Opening {
            me,
            peers: &self.peers,
            withheld: self.withheld,
            protocol: RANGE,
            chord_version: env!("CARGO_PKG_VERSION"),
        };
        match opening.take(&mut self.seen, from, session, body, now, unix_now()) {
            Ok(accepted) if accepted.check => {
                self.outbox.push_back((from, accepted.frame));
                self.checks.take(from, session, accepted.keys, now);
            }
            refused => {
                let reason = refused.err().unwrap_or(CloseReason::NotAllowed);
                let _ = self.publish_at_once(Some(from), refusal_frame(session, reason));
            }
        }
    }

    /// A `here` from `from`, verified against its certificate: its removals
    /// head is checked against the log held, and where this device may open
    /// `from`, it shows as [`Runner::present`] says.
    fn here(&mut self, from: Id, connection: u64, body: &[u8], to_all: bool, now: Instant) {
        let Some(me) = &self.me else { return };
        let Some(certificate) = self.peers.counted(&from) else {
            return;
        };
        let Ok(here) = verify_here(
            &certificate.dsk,
            &me.account,
            &from,
            connection,
            body,
            unix_now(),
        ) else {
            return;
        };
        let head = here.removals;
        if self.peers.allowed(&from).is_ok() {
            if !self.host.hosting() && here.flags & here_flags::ANSWER != 0 {
                if let Some(number) = self.up.as_ref().map(|up| up.number) {
                    self.announce(number, Some(from), false);
                }
            }
            self.present(from, connection, here, to_all, now);
        }
        if !self.peers.removals().holds(&head) && self.wanted.get(&from) != Some(&head) {
            if self.peers_read.elapsed() < REREAD_SOONEST {
                self.wanted.insert(from, head);
                self.reread_due = true;
                if let Some(me) = &self.me {
                    self.keep_removals(me, self.peers.removals());
                }
            } else {
                self.reread(Read::Head(from, head));
            }
        }
    }

    fn offline(&self, peer: Id) {
        let went = lock(&self.shared)
            .heard
            .get_mut(&peer)
            .is_some_and(|heard| std::mem::take(&mut heard.online));
        if went {
            self.journal
                .record(Recorded::PeerGone(self.peers.platform(&peer)));
            (self.changed)();
        }
    }

    /// Takes `from` as online with what its `here` says, which may probe the
    /// sessions held with it, as [`probes`] says.
    fn present(&mut self, from: Id, connection: u64, here: Here, to_all: bool, now: Instant) {
        // Frames from both subscriptions can arrive during renewal. Keep
        // the same per-device ordering as the broker's disconnect wills.
        if self
            .connections
            .get(&from)
            .is_some_and(|&on| connection < on)
        {
            return;
        }
        let before = self.connections.insert(from, connection);
        let replaced = before.is_some_and(|before| before != connection);
        let takeover = replaced && self.departures.remove(&from).is_some();
        if replaced {
            if takeover {
                self.journal.record(Recorded::PeerTakeover);
            }
            self.journal.record(Recorded::PeerReconnected);
            self.send_again(Some(from), now);
            self.probe(
                Some(from),
                if probes(before, connection, to_all, here.flags) {
                    ProbeReason::Liveness
                } else {
                    ProbeReason::Screen
                },
                now,
            );
        }
        let heard = Heard {
            watch_held: here.flags & crate::protocol::WATCH_HERE != 0,
            openable: here.flags & here_flags::OPENABLE != 0,
            online: true,
            protocol: here.protocol,
            chord_version: here.chord_version,
            asleep: None,
        };
        let before = {
            let mut shared = lock(&self.shared);
            let before = shared.heard.insert(from, heard.clone());
            if (takeover || !before.as_ref().is_some_and(|was| was.online))
                && !shared.back.contains(&from)
            {
                shared.back.push(from);
            }
            before
        };
        if takeover || before.as_ref() != Some(&heard) {
            (self.changed)();
        }
    }

    /// Publishes again, ahead of what waits, the frames lately published to
    /// `to`, or to every device: a change of connection, `to`'s or this
    /// device's, may have lost them.
    fn send_again(&mut self, to: Option<Id>, now: Instant) {
        if let Some(since) = self.up.as_ref().and_then(|up| up.upload) {
            self.sent.retain_from(since, now);
        }
        self.sent.renew(
            &mut self.outbox,
            self.sessions.values_mut().filter_map(|h| h.session.paths()),
            to,
            now,
        );
    }

    /// Successive foreground checks share the outstanding ping until its reply arrives.
    fn probe(&mut self, peer: Option<Id>, reason: ProbeReason, now: Instant) {
        let ids: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, h)| peer.is_none_or(|peer| peer == h.peer))
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            // The first request classifies the session and negotiates repair.
            if held.session.session().awaiting_local_greeting() {
                continue;
            }
            let foreground = matches!(
                reason,
                ProbeReason::Foreground | ProbeReason::ForegroundRenewal
            );
            if reason.needs_ping(held.probed.as_mut(), now) {
                self.probe_session(id, foreground, now);
            } else if let Some(line) = held.screen.clone() {
                self.send(id, &line, now);
            }
            if matches!(
                reason,
                ProbeReason::Liveness
                    | ProbeReason::Renewal
                    | ProbeReason::ForegroundRenewal
                    | ProbeReason::Foreground
            ) {
                if let Some(held) = self.sessions.get_mut(&id) {
                    held.returned(now);
                }
            }
        }
    }

    fn probe_session(&mut self, id: Id, foreground: bool, now: Instant) {
        let Some(held) = self.sessions.get_mut(&id) else {
            return;
        };
        match held.queue_probe(foreground, now) {
            Ok(frames) => {
                self.outbox
                    .extend(frames.into_iter().map(|frame| (held.peer, frame)));
                self.journal.record(Recorded::ProbeQueued);
            }
            Err(stop) => self.stopped(id, stop),
        }
    }

    /// Sends `device` an `open`, when the account lets it be opened.
    fn open(&mut self, device: Id, reply: OpenReply, publish: Option<Publication>) {
        if self.reread_due {
            self.reread(Read::Refresh);
        }
        if self.reading || self.preparing.is_some() {
            self.deferred.push((device, reply, publish));
            return;
        }
        let (Some(me), true) = (&self.me, self.up.is_some()) else {
            let _ = reply.send(Err(unreachable_why(&lock(&self.shared).standing)));
            return;
        };
        if self.withheld {
            let _ = reply.send(Err(WITHHELD.into()));
            return;
        }
        let certificate = match self.peers.allowed(&device) {
            Ok(certificate) => certificate.clone(),
            Err(reason) => {
                let _ = reply.send(Err(refusal(reason)));
                return;
            }
        };
        let session = Id::from(random_bytes());
        let ends = SessionEnds {
            account: me.account,
            client: me.device,
            host: device,
            session,
        };
        let opened = open(
            &me.keys,
            &ends,
            &certificate.dxk,
            unix_now(),
            Purpose::Session,
            RANGE,
        );
        let (pending, body) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                let _ = reply.send(Err(error.to_string()));
                return;
            }
        };
        let frame = handshake_frame(FrameKind::Open, session, &body);
        if publish
            .as_ref()
            .is_some_and(|notice| Instant::now() >= notice.by)
        {
            let _ = reply.send(Err(UNPUBLISHED.into()));
            return;
        }
        if let Err(error) = self.publish_at_once(Some(device), frame) {
            let _ = reply.send(Err(error.to_string()));
            return;
        }
        let now = Instant::now();
        if let Some(notice) = publish {
            let _ = notice.sent.send(self.seq);
        }
        self.opening.insert(
            session,
            Pending {
                peer: device,
                opening: Opening::new(pending, now),
                dsk: certificate.dsk,
                reply,
            },
        );
    }

    /// The host's `accept`: the session is open, and its stream goes to
    /// whoever asked.
    fn accepted(&mut self, from: Id, session: Id, body: &[u8], now: Instant) {
        let Some(pending) = self.opening.remove(&session) else {
            return;
        };
        if pending.peer != from {
            self.opening.insert(session, pending);
            return;
        }
        if self.withheld || self.peers.allowed(&from).is_err() {
            let why = if self.withheld {
                WITHHELD.to_string()
            } else {
                refusal(CloseReason::Removed)
            };
            let _ = pending.reply.send(Err(why));
            if let Ok((mut opened, _)) = pending.opening.finish(&pending.dsk, body, now) {
                let frame = opened.close(CloseReason::NotAllowed);
                self.outbox.push_back((from, frame));
            }
            return;
        }
        let (opened, _) = match pending.opening.finish(&pending.dsk, body, now) {
            Ok(finished) => finished,
            Err(error) => {
                self.journal.record(Recorded::HandshakeFailed);
                let _ = pending
                    .reply
                    .send(Err(format!("the machine's answer did not verify: {error}")));
                return;
            }
        };
        let (lines, from_session) = mpsc::channel();
        let why = Arc::new(Mutex::new(String::new()));
        let gone = self.events.clone();
        let said = Arc::clone(&why);
        let carried = Carried {
            reader: Box::new(Lines::new(from_session)),
            writer: Box::new(Writer::new(session, self.events.clone(), line_event)),
            end: Box::new(move || {
                let _ = gone.send(Event::Gone(session));
            }),
            said: Arc::new(move || lock(&said).clone()),
        };
        if pending.reply.send(Ok(carried)).is_err() {
            // Whoever asked gave up waiting: the session goes at once.
            let mut session_now = opened;
            let frame = session_now.close(CloseReason::Done);
            self.outbox.push_back((from, frame));
            return;
        }
        self.sessions.insert(
            session,
            Held {
                peer: from,
                session: opened.into(),
                lines,
                why,
                probed: None,
                // Router calls count up from one. The two highest ids are reserved.
                next_probe: u64::MAX - 2,
                last_data: now,
                screen: None,
            },
        );
    }

    fn session_frame(
        &mut self,
        from: Id,
        header: &FrameHeader,
        body: &[u8],
        now: Instant,
        seq: u64,
    ) {
        let Some(held) = self.sessions.get_mut(&header.session) else {
            return;
        };
        if held.peer != from {
            return;
        }
        let gap = held.session.session().has_gap();
        let greeting = self.direct.is_some() && held.session.session().awaiting_direct_reply();
        let received = match held.session.receive(Path::Relay, header, body, now) {
            Ok(received) => received,
            Err(stop) => return self.stopped(header.session, stop),
        };
        if seq == self.seq && received.delivered() {
            self.recovery.data.insert(from, now);
        }
        if greeting && !held.session.session().awaiting_direct_reply() {
            self.journal.direct(held.session.session().direct_outcome());
        }
        if self.direct.is_some() && matches!(&held.session, Owner::Relay(s) if s.negotiated()) {
            let mut held = self.sessions.remove(&header.session).unwrap();
            held.session = held.session.promote(&mut self.outbox, &self.sent);
            self.sessions.insert(header.session, held);
            self.select_link(from, header.session, now);
        }
        self.deliver(header.session, gap, received, now);
    }

    fn deliver(&mut self, session: Id, gap: bool, received: Received, now: Instant) {
        let held = self.sessions.get_mut(&session).unwrap();
        let from = held.peer;
        let stopped = held.session.paths().and_then(|p| p.stopped());
        let restate = (!gap && held.session.session().has_gap() || received.retry.is_some())
            .then(|| held.screen.clone())
            .flatten();
        if held.answered(&received, now) {
            self.journal.record(Recorded::ProbeAnswered);
        }
        for incoming in received.incoming {
            let _ = held.lines.send(incoming_line(incoming));
        }
        if let Some(frame) = received.retry {
            if self.sent.retry(from, &frame) {
                self.outbox.push_front((from, frame));
            } else if let Some(i) = self
                .outbox
                .iter()
                .position(|(to, f)| *to == from && f == &frame)
            {
                let requested = self.outbox.remove(i).unwrap();
                self.outbox.push_front(requested);
            }
        }
        if let Some(stop) = stopped {
            self.stopped(session, stop);
        } else if let Some(end) = received.end {
            // Only a signed here says whether hosting is enabled. A host
            // can withhold access while it checks a removal.
            let why = match end {
                End::Closed(reason) => closed_why(reason),
                End::Close(_) => "the session through the relay broke off",
            };
            self.end(session, end, why);
        } else if let Some(screen) = restate {
            self.send(session, &screen, now);
        }
    }

    /// A line the router wrote, sealed and sent.
    fn send(&mut self, session: Id, line: &str, now: Instant) {
        let Some(held) = self.sessions.get_mut(&session) else {
            return;
        };
        if line.starts_with(crate::protocol::SCREEN_PING) {
            held.screen = Some(line.to_owned());
        }
        let peer = held.peer;
        let advertised = self
            .direct
            .as_ref()
            .filter(|_| matches!(&held.session, Owner::Relay(s) if s.awaiting_local_greeting()))
            .and_then(|d| d.advertise(line, true, self.peers.platform(&peer)));
        match held.session.send(
            &Outgoing::Message(advertised.unwrap_or_else(|| line.to_string())),
            now,
        ) {
            Ok(frames) => self
                .outbox
                .extend(frames.into_iter().map(|frame| (peer, frame))),
            Err(stop) => self.stopped(session, stop),
        }
    }

    /// What is due at `now`: batched records, gaps that did not fill,
    /// sessions at their day, and opens no answer came to.
    fn poll(&mut self, now: Instant, drained: Instant) {
        let gone: Vec<_> = self
            .departures
            .extract_if(|_, due| *due <= drained)
            .collect();
        for (peer, _) in gone {
            self.offline(peer);
        }
        // Answers received during a blocking account read can still be waiting.
        let blocked = self.waiting_for_broker();
        let late: Vec<Id> = self
            .opening
            .iter()
            .filter(|(_, pending)| drained >= pending.opening.deadline())
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            if let Some(pending) = self.opening.remove(&id) {
                self.journal.record(Recorded::AcceptExpired);
                eprintln!("chord-relay: session ended accept-deadline");
                let _ = pending.reply.send(Err(ACCEPT_EXPIRED.into()));
            }
        }
        let ids: Vec<Id> = self.sessions.keys().copied().collect();
        for id in ids {
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            if held
                .quiet_probe(self.quiet_interval)
                .is_some_and(|due| now >= due)
            {
                self.probe_session(id, false, now);
                continue;
            }
            if held.probe_expired(blocked, drained) {
                self.sent.purge(&mut self.outbox, id);
                self.end(
                    id,
                    End::Close(CloseReason::Done),
                    "the machine no longer holds the session through the relay: its Chord may have started again",
                );
                continue;
            }
            let peer = held.peer;
            match held.session.poll(now, drained) {
                Ok(frames) => {
                    for frame in frames {
                        enqueue(&mut self.outbox, peer, frame);
                    }
                }
                Err(stop) => self.stopped(id, stop),
            }
        }
        // Only a stalled ordered stream prompts takeover. Slow application
        // work after the request was confirmed does not need another socket.
        if !blocked
            && self.sessions.values_mut().any(|held| {
                held.session
                    .paths()
                    .and_then(|p| p.take_stall(drained))
                    .is_some_and(|since| {
                        self.preparing.is_none() && self.recovery.available(held.peer, since, now)
                    })
            })
        {
            self.journal.record(Recorded::StreamRenewal);
            self.renew(Reason::Wake);
        }
        let due = self.checks.poll(now);
        self.outbox.extend(due);
        if self.up.as_ref().is_none_or(|up| up.upload.is_none()) {
            self.sent.forget_old(now);
        }
    }

    fn stopped(&mut self, id: Id, stop: Stop) {
        let broken = "the session through the relay broke off";
        match stop {
            Stop::Silent => self.end(id, End::Closed(CloseReason::Gap), broken),
            Stop::Session(end) => {
                let why = match end {
                    End::Closed(reason) => closed_why(reason),
                    End::Close(_) => broken,
                };
                self.end(id, end, why);
            }
            Stop::Finished { interrupted } => {
                let held = self.sessions.get_mut(&id).unwrap();
                let peer = held.peer;
                let close = held.session.paths().unwrap().take_close();
                let mut relay = Vec::new();
                let mut tail = VecDeque::new();
                for (frame, link) in close.into_iter().flatten() {
                    relay.push(frame);
                    tail.extend(link);
                }
                if let Some(driver) = &mut self.direct {
                    driver.finish(id, tail);
                }
                let reason = if interrupted {
                    CloseReason::Gap
                } else {
                    CloseReason::Done
                };
                self.end(
                    id,
                    End::Closed(reason),
                    if interrupted { broken } else { "" },
                );
                for frame in relay {
                    self.outbox.push_back((peer, frame));
                }
            }
        }
    }

    /// Ends a session: a `close` goes when this side ends it, and the
    /// stream the router reads ends with `why`.
    fn end(&mut self, session: Id, end: End, why: &str) {
        let Some(held) = self.sessions.remove(&session) else {
            return;
        };
        self.journal
            .record(if let Some(finish) = held.session.finish_event() {
                finish
            } else if matches!(&held.session, Owner::Negotiated(p) if p.stopped() == Some(Stop::Silent)) {
                Recorded::SessionSilent
            } else if why.starts_with("the machine no longer holds") {
                Recorded::ProbeExpired
            } else {
                Recorded::ended(end)
            });
        if why.starts_with("the machine no longer holds") {
            eprintln!("chord-relay: session ended probe-deadline");
        } else {
            let detail = held.session.session().end_detail(end, Instant::now());
            eprintln!("chord-relay: session ended {detail} {end:?}");
        }
        if let Some(driver) = &mut self.direct {
            driver.detach(session);
        }
        self.sent.forget_session(session);
        if matches!(held.session, Owner::Negotiated(_))
            || matches!(
                end,
                End::Closed(CloseReason::Removed | CloseReason::NotAllowed)
            )
        {
            self.sent.purge(&mut self.outbox, session);
        }
        if let End::Close(reason) = end {
            let frame = held.session.into_session().close(reason);
            self.outbox.push_back((held.peer, frame));
        }
        *lock(&held.why) = why.to_string();
    }

    /// The connection dropped: every session and every open with it.
    fn dropped(&mut self, why: &str, reason: Recorded) {
        self.preparing = None;
        self.host.set_renewing(false);
        self.read_generation += 1;
        self.reading = false;
        self.read_again = None;
        self.fail_deferred(why);
        if let Some(driver) = &mut self.direct {
            driver.invalidate();
        }
        let now = Instant::now();
        self.host.disconnected(now);
        self.host_poll(now);
        self.departures.clear();
        self.journal.record(reason);
        self.discovery = None;
        lock(&self.shared).discovering = false;
        for (_, held) in self.sessions.drain() {
            let reason = match why {
                "broker liveness deadline" => "broker-liveness-deadline",
                "the network changed" => "network-replaced",
                _ => "broker-disconnected",
            };
            self.journal.record(Recorded::BrokerSessionEnded);
            eprintln!("chord-relay: session ended {reason}");
            *lock(&held.why) = why.to_string();
        }
        for (_, pending) in self.opening.drain() {
            let _ = pending.reply.send(Err(why.to_string()));
        }
        self.checks.clear();
        self.outbox.clear();
        self.sent = Sent::default();
        for heard in lock(&self.shared).heard.values_mut() {
            heard.online = false;
        }
        (self.changed)();
    }

    /// Upload and foreground checks use the same subscription. Only one
    /// may be outstanding, so each reply belongs to exactly one check.
    fn waiting_for_broker(&self) -> bool {
        self.up.as_ref().is_some_and(|up| {
            up.ended.is_some() || broker_blocks(up.upload.is_some(), up.check_due)
        })
    }

    fn client_waiting(&self, now: Instant) -> Option<(Option<Id>, usize)> {
        Driver::next_relay(
            self.direct.as_ref(),
            self.outbox.front().map(|(_, frame)| frame.len()),
            self.sessions
                .iter()
                .filter_map(|(&id, held)| Some((id, held.session.waiting(now)?))),
        )
    }

    /// Publishes what the pace lets go at `now`, the client's frames and
    /// the hosting's in turn. Both queues wait for a live connection.
    fn flush(&mut self, now: Instant) {
        if self.up.is_none() || self.waiting_for_broker() {
            return;
        }
        let mut uploaded = 0;
        loop {
            let client = self.client_waiting(now);
            match self
                .pace
                .take(now, client.map(|(_, size)| size), self.host.waiting(now))
            {
                Some(Side::Client) => {
                    let (queue, _) = client.expect("a paced frame");
                    let (to, frame) = if let Some(id) = queue {
                        let held = self.sessions.get_mut(&id).unwrap();
                        let Ok(Some(frame)) =
                            self.sent.take_relay(held.session.paths().unwrap(), now)
                        else {
                            break;
                        };
                        (held.peer, frame)
                    } else {
                        self.outbox.pop_front().unwrap()
                    };
                    if let Some(driver) = &mut self.direct {
                        driver.last_relay = queue;
                    }
                    let header = FrameHeader::parse(&frame).ok().map(|(header, _)| header);
                    if queue.is_none() {
                        if let Some(header) = &header {
                            if let Some(held) = self.sessions.get_mut(&header.session) {
                                held.session.published(header, &frame, now);
                            }
                        }
                        if !self.withheld && self.peers.allowed(&to).is_ok() {
                            self.sent.submitted(now, to, &frame);
                        }
                    }
                    uploaded += frame.len();
                    let _ = self.publish(now, Some(to), frame, header);
                    if uploaded >= 64 * 1024 {
                        break;
                    }
                }
                Some(Side::Host) => {
                    let Some((to, frame)) = self.host.take_waiting(now) else {
                        break;
                    };
                    let _ = self.publish(now, to, frame, None);
                }
                None => break,
            }
        }
        // MQTT accepts a publish before the socket writes it. A SUBACK
        // behind a large burst proves broker progress without waiting on
        // the runner thread or changing the session's delivery QoS.
        if uploaded >= 64 * 1024 {
            if let Some(up) = self.up.as_mut() {
                up.upload = Some(now);
                up.upload_bytes = uploaded;
                up.upload_flushed = None;
                up.upload_stalled = false;
                up.connection.check();
            }
        } else if self.client_waiting(now).is_none() && self.host.waiting(now).is_none() {
            if let Some(up) = self.up.as_mut() {
                if let Some(check) = up.check_due.as_mut().filter(|check| !check.issued) {
                    check.hard = check.hard.max(up.connection.last_write() + CONNECT_TIMEOUT);
                    check.issued = true;
                    up.connection.check();
                }
            }
        }
    }

    /// Publishes `frame` at once, ahead of what waits, and counts it in the
    /// pace.
    fn publish_at_once(&mut self, to: Option<Id>, frame: Vec<u8>) -> Result<(), ConnectError> {
        let now = Instant::now();
        self.pace.sent(now, frame.len());
        self.publish(now, to, frame, None)
    }

    /// Publishes `frame` on the connection that is up, to `to` or to every
    /// device.
    fn publish(
        &mut self,
        now: Instant,
        to: Option<Id>,
        frame: Vec<u8>,
        client: Option<FrameHeader>,
    ) -> Result<(), ConnectError> {
        let Some(up) = &self.up else {
            return Err(ConnectError::Network("no connection is up".into()));
        };
        let probe = to
            .zip(client)
            .and_then(|(peer, header)| pending_probe(&mut self.sessions, peer, header));
        submit(&self.authority, to, frame, probe, |frame| {
            #[cfg(any(test, feature = "test-support"))]
            lock(&self.shared).published.push((now, frame.len()));
            #[cfg(not(any(test, feature = "test-support")))]
            let _ = now;
            up.connection.publish(to, frame)
        })
        .unwrap_or_else(|| Err(ConnectError::Network("relay access ended".into())))
    }

    /// Reads the device list and the removals again, wanting the new head too
    /// when a device said it holds that head, and ends the sessions of
    /// every device the account no longer lets this one open.
    fn reread(&mut self, request: Read) {
        self.peers_read = Instant::now();
        self.reread_due = false;
        let announce = matches!(request, Read::Look | Read::Resume);
        let resume = matches!(request, Read::Resume);
        if let Read::Head(from, head) = request {
            self.wanted.insert(from, head);
        }
        let Some(me) = self.me.as_ref() else { return };
        let log = self.peers.removals().clone();
        if resume || self.reading || self.drivers.installed.iter().any(Option::is_some) {
            if !self.wanted.is_empty() {
                self.keep_removals(me, &log);
            }
            if self.reading {
                if announce || self.read_again.is_none() {
                    self.read_again = Some(if announce { Read::Look } else { Read::Refresh });
                }
                return;
            }
            self.reading = true;
            let me = me.clone();
            let account = self.account.clone();
            let events = self.events.clone();
            let mut wanted = self.wanted.clone();
            let checking_head = !wanted.is_empty();
            let generation = self.read_generation;
            thread::spawn(move || {
                let started = account.authority_now();
                let result = super::peers::read_list(&*account, &me, log, &mut wanted);
                let _ = events.send(Event::Devices(Box::new(Devices {
                    generation,
                    announce,
                    checking_head,
                    started,
                    result,
                })));
            });
            return;
        }
        let read = self
            .authority
            .read(&*self.account, me, log, &mut self.wanted);
        self.apply_read(read, !self.wanted.is_empty(), announce);
    }

    fn devices(&mut self, devices: Devices) {
        if self.read_generation != devices.generation || !self.reading {
            return;
        }
        self.reading = false;
        let Some(me) = &self.me else { return };
        let read = devices.result.and_then(|(mut peers, withheld, complete)| {
            self.wanted.retain(|from, head| {
                peers.counted(from).is_some() && !peers.removals().holds(head)
            });
            // Only a head known when this read began can be withheld by it.
            // A later head has its own read pending.
            let withheld = self.authority.checked(
                me,
                &mut peers,
                withheld,
                complete && self.wanted.is_empty(),
                devices.started,
            )?;
            Ok((peers, withheld))
        });
        self.apply_read(read, devices.checking_head, devices.announce);
        if let Some(next) = self.read_again.take() {
            self.reread(next);
        }
    }

    fn apply_read(
        &mut self,
        read: Result<(Peers, bool), Unready>,
        checking_head: bool,
        announce: bool,
    ) {
        let Some(me) = &self.me else { return };
        let held = read.as_ref().map_or(&self.peers, |(peers, _)| peers);
        self.keep_removals(me, held.removals());
        let owner = me.account;
        match read {
            Ok((peers, withheld)) => {
                if withheld && !self.withheld {
                    eprintln!("the server withholds a removal another device holds: nothing is opened through the relay until it gives it");
                }
                let added = peers.newly_allowed(&self.peers);
                self.apply_peers(owner, peers, withheld);
                if !withheld && !self.host.hosting() {
                    if let Some(number) = self.up.as_ref().map(|up| up.number) {
                        for device in added {
                            if self.me.as_ref().is_some_and(|me| me.device != device) {
                                self.announce(number, Some(device), false);
                            }
                        }
                    }
                }
            }
            Err(Unready::SignedOut) => {
                self.force_end("this app signed out of your account");
                return;
            }
            Err(Unready::RelayUnavailable(_)) => (),
            Err(Unready::Failed(why)) => {
                eprintln!("reading the account's devices: {why}");
                if checking_head {
                    // A head another device holds is not checked yet.
                    self.replace_peers(self.peers.clone(), true);
                    self.host_withhold(Instant::now());
                }
            }
        }
        if announce {
            if let Some(number) = self.up.as_ref().map(|up| up.number) {
                self.say_here(number, false);
            }
        }
    }

    fn local_access(&mut self) -> Result<(), Unready> {
        let mut peers = self.peers.clone();
        if let Err(error) = self.authority.apply_local(&mut peers) {
            self.force_end("this app signed out of your account");
            if let Some(up) = self.up.take() {
                up.connection
                    .disconnect_by(Instant::now() + Duration::from_secs(1));
            }
            self.replaced.clear();
            return Err(error);
        }
        if let Some(me) = &self.me {
            self.apply_peers(me.account, peers, self.withheld);
        }
        Ok(())
    }

    fn replace_peers(&mut self, peers: Peers, withheld: bool) {
        if let Some(driver) = &mut self.direct {
            if withheld
                || !peers.newly_allowed(&self.peers).is_empty()
                || !self.peers.newly_allowed(&peers).is_empty()
            {
                driver.stop_for(crate::relay::journal::Direct::Authority);
            }
        }
        let allowed = |device: &Id| !withheld && peers.allowed(device).is_ok();
        self.sent.keep_devices(allowed);
        self.outbox.retain(|(to, frame)| {
            allowed(to)
                || (self.sent.keep_close(*to, frame, withheld)
                    && (withheld || self.withheld || self.peers.allowed(to).is_err()))
        });
        self.peers = peers;
        self.withheld = withheld;
        self.end_unallowed();
    }

    fn apply_peers(&mut self, owner: Id, peers: Peers, withheld: bool) {
        self.replace_peers(peers, withheld);
        self.sync_host();
        let disallowed = {
            let mut shared = lock(&self.shared);
            let before = shared.heard.len();
            shared
                .heard
                .retain(|device, _| self.peers.allowed(device).is_ok());
            let changed = shared
                .roster
                .replace((owner, self.peers.listed.clone()))
                .is_none_or(|(_, old)| old != self.peers.listed);
            changed || shared.heard.len() != before
        };
        if disallowed {
            (self.changed)();
        }
    }

    fn fail_deferred(&mut self, why: &str) {
        for (_, reply, _) in self.deferred.drain(..) {
            let _ = reply.send(Err(why.to_owned()));
        }
    }

    fn force_end(&mut self, why: &str) {
        self.fail_deferred(why);
        if let Some(driver) = &mut self.direct {
            driver.invalidate();
        }
        self.withheld = true;
        self.outbox.clear();
        self.sent = Sent::default();
        self.host_close_all(CloseReason::Removed, Instant::now());
        let closed = self.checks.close(|_| Some(CloseReason::Removed));
        self.outbox.extend(closed);
        for (_, pending) in self.opening.drain() {
            let _ = pending.reply.send(Err(why.to_owned()));
        }
        let ids: Vec<Id> = self.sessions.keys().copied().collect();
        for id in ids {
            self.end(id, End::Close(CloseReason::Done), why);
        }
        // Only newly sealed closes remain. They precede the disconnect
        // even while a broker check or the pace holds up ordinary output.
        while let Some((to, frame)) = self.outbox.pop_front() {
            let _ = self.publish_at_once(Some(to), frame);
        }
    }

    /// Ends every session and every open while the server withholds a
    /// removal, since any of their machines may be the one removed, and
    /// otherwise those of every device the account no longer lets this one
    /// open.
    fn end_unallowed(&mut self) {
        let ending: Vec<(Id, CloseReason)> = self
            .sessions
            .iter()
            .filter_map(|(id, held)| {
                if self.withheld {
                    Some((*id, CloseReason::NotAllowed))
                } else {
                    self.peers
                        .allowed(&held.peer)
                        .err()
                        .map(|_| (*id, CloseReason::Removed))
                }
            })
            .collect();
        let pending: Vec<Id> = self
            .opening
            .iter()
            .filter(|(_, pending)| self.withheld || self.peers.allowed(&pending.peer).is_err())
            .map(|(id, _)| *id)
            .collect();
        for id in pending {
            if let Some(pending) = self.opening.remove(&id) {
                self.journal.record(Recorded::AuthorizationChanged);
                eprintln!("chord-relay: session ended authorization-changed");
                let why = if self.withheld {
                    WITHHELD.to_string()
                } else {
                    refusal(CloseReason::Removed)
                };
                let _ = pending.reply.send(Err(why));
            }
        }
        let (withheld, peers) = (self.withheld, &self.peers);
        let closed = self.checks.close(|peer| {
            if withheld {
                Some(CloseReason::NotAllowed)
            } else {
                peers.allowed(peer).err().map(|_| CloseReason::Removed)
            }
        });
        self.outbox.extend(closed);
        for (id, reason) in ending {
            let why = if reason == CloseReason::Removed {
                "the machine was removed from your account"
            } else {
                WITHHELD
            };
            self.end(id, End::Close(reason), why);
        }
    }

    /// The removals to read on from, with the device they were kept for and
    /// the ASPKs they stand under: the ones in hand for this account, or
    /// else the ones kept on the disk for it. [`carried`] says whether they
    /// still hold.
    fn held_removals(&self, me: &Identity) -> Option<KeptRemovals> {
        match &self.me {
            Some(was) if was.account == me.account => Some(KeptRemovals {
                log: self.peers.removals().clone(),
                device: was.device,
                aspks: was.aspks.clone(),
                wanted: self.wanted.clone(),
            }),
            _ => load_removals(&self.removals, &me.account),
        }
    }

    fn keep_removals(&self, me: &Identity, log: &RemovalLog) {
        let shared = lock(&self.shared);
        if shared.quitting {
            return;
        }
        let kept = KeptRemovals {
            log: log.clone(),
            device: me.device,
            aspks: me.aspks.clone(),
            wanted: self.wanted.clone(),
        };
        if let Err(error) = save_removals(&self.removals, &me.account, &kept) {
            eprintln!("keeping the relay's removals: {error}");
        }
    }

    fn schedule_lookup(&mut self, check_only: bool) {
        let (Some(up), Some(me)) = (&mut self.up, &self.me) else {
            return;
        };
        let Some(due) = up.renew_at.take() else {
            return;
        };
        let resume = up
            .resume_after_check
            .take()
            .or(check_only.then_some(due))
            .filter(|deadline| *deadline > self.account.relay_now());
        let events = self.events.clone();
        self.lookup.schedule(
            up.seq,
            me.device,
            self.account.clone(),
            up.config.clone(),
            move |result| {
                let _ = events.send(Event::RelayRead(result, resume));
            },
        );
    }

    /// Credential reads can wait on another account operation. Keep
    /// serving the link until the broker is ready for the takeover.
    fn renew(&mut self, reason: Reason) -> bool {
        let (Some(old), Some(me)) = (&mut self.up, &self.me) else {
            return false;
        };
        old.upload_retried |= old.upload.is_some();
        if reason == Reason::Resume
            || self.drivers.installed.iter().any(Option::is_some)
            || self.preparing.is_some()
        {
            if let Some(pending) = &mut self.preparing {
                if *pending == Reason::Resume
                    || reason == Reason::Network
                    || (*pending != Reason::Network && reason == Reason::Wake)
                {
                    *pending = reason;
                }
            } else {
                self.preparing = Some(reason);
                self.host.set_renewing(true);
                self.prepare(false);
            }
            return false;
        }
        let stale = old.access.clone();
        let result = self.connect(me.account, me.device, stale.as_deref().map(String::as_str));
        self.replace(reason, result)
    }

    fn prepare(&mut self, retried: bool) {
        let (Some(old), Some(me)) = (&mut self.up, &self.me) else {
            return;
        };
        if self.preparing != Some(Reason::Resume) {
            old.renew_at = None;
        }
        self.number = connection_number(unix_millis(), self.number);
        let (owner, device, number, seq) = (me.account, me.device, self.number, old.seq);
        let carrier = self.carriers[self.carrier % self.carriers.len()];
        let stale = old.access.clone();
        let (events, lookup, account) = (
            self.events.clone(),
            self.lookup.clone(),
            self.account.clone(),
        );
        thread::spawn(move || {
            let result = lookup.prepare(
                &*account,
                owner,
                device,
                carrier,
                number,
                stale.as_deref().map(String::as_str),
            );
            let _ = events.send(Event::Credentials(Box::new(Credentials {
                number,
                seq,
                result,
                retried,
            })));
        });
    }

    fn credentials(&mut self, credentials: Credentials) -> Option<Ended> {
        if self.up.as_ref()?.seq != credentials.seq || credentials.number != self.number {
            return None;
        }
        let reason = self.preparing?;
        let result = match credentials.result {
            Err(Unready::SignedOut) => {
                self.force_end("this app signed out of your account");
                self.up = None;
                return Some(Ended::Reconnect("the local identity changed"));
            }
            Err(error) => Err(error),
            Ok(prepared) => {
                let access = prepared.access.clone();
                match self.lookup.finish(prepared, &mut self.carrier) {
                    Ok(Some(opened)) => Ok(self.activate(opened)),
                    Ok(None) => {
                        self.prepare(credentials.retried);
                        return None;
                    }
                    Err(ConnectError::NotAuthorized) => {
                        if let Some(access) = access {
                            let account = self.account.clone();
                            thread::spawn(move || {
                                let _ = account.token(Some(&access));
                            });
                        } else if !credentials.retried {
                            self.prepare(true);
                            return None;
                        }
                        Err(Unready::Failed("the relay refused the connection".into()))
                    }
                    Err(error) => Err(Unready::Failed(error.to_string())),
                }
            }
        };
        self.preparing = None;
        self.host.set_renewing(false);
        if let Some(ending) = self.up.as_ref()?.ended.as_ref().filter(|_| result.is_err()) {
            if *ending == Ending::NotAuthorized {
                self.lookup.refused();
            }
            self.journal.record(Recorded::RenewalFailed);
            self.up = None;
            self.replaced.clear();
            return Some(Ended::Reconnect(
                "the old relay connection ended during renewal",
            ));
        }
        self.replace(reason, result)
            .then_some(Ended::Reconnect("the network changed"))
    }

    fn replace(&mut self, reason: Reason, result: Result<Up, Unready>) -> bool {
        let Some(old) = &self.up else { return false };
        let foreground = old.check_due.is_some();
        let replaying = old.upload.is_some();
        let previous = old.config.clone();
        let uninterrupted = reason == Reason::Timed && !old.renewal_failed && old.ended.is_none();
        match result {
            Ok(mut up) => {
                let moved = !same_endpoint(&previous, &up.config);
                let renewing = uninterrupted && !moved;
                if moved {
                    let out = self.host.leave_broker(Instant::now());
                    self.apply_host(out);
                }
                up.upload_retried = replaying && !moved;
                let number = up.number;
                if let Some(old) = self.up.replace(up) {
                    if let Some(since) = old.upload {
                        self.sent.retain_from(since, Instant::now());
                        self.journal.record(Recorded::UploadReplay);
                    }
                    if moved {
                        self.replaced.clear();
                        old.connection.leave_broker();
                        self.broker_since = self.seq;
                        self.dropped("the relay address changed", Recorded::DropNetwork);
                        self.discovery = Some(Discovery::new(Instant::now()));
                        lock(&self.shared).discovering = true;
                        self.sync_host();
                        (self.changed)();
                    } else if old.ended.is_none() {
                        self.replaced.push((old.seq, old.connection));
                    }
                }
                let hosted: usize = self.host.session_count();
                self.journal
                    .record(Recorded::Renewed(hosted + self.sessions.len()));
                self.send_again(None, Instant::now());
                self.say_here(number, renewing);
                self.probe(
                    None,
                    if foreground {
                        ProbeReason::ForegroundRenewal
                    } else {
                        ProbeReason::Renewal
                    },
                    Instant::now(),
                );
            }
            Err(error) => {
                if reason == Reason::Network {
                    self.up = None;
                    self.replaced.clear();
                    return true;
                }
                self.journal.record(Recorded::RenewalFailed);
                if let Some(up) = &mut self.up {
                    up.renew_at = Some(self.account.relay_now() + error.renewal_delay());
                    up.renewal_failed = true;
                }
            }
        }
        if matches!(reason, Reason::Resume | Reason::Wake | Reason::Network)
            && self
                .up
                .as_ref()
                .is_some_and(|up| !up.discovered && !up.renewal_failed)
        {
            self.schedule_lookup(true);
        }
        false
    }

    fn quit(&mut self) {
        self.journal.record(Recorded::Stopped);
        if self.stop_deadline.is_some() || self.quitting.is_none() {
            self.force_end("this app's relay client stopped");
            self.host.let_go();
            if let Some(up) = self.up.take() {
                up.connection.disconnect_by(
                    self.stop_deadline
                        .unwrap_or_else(|| Instant::now() + Duration::from_secs(1)),
                );
            }
            return;
        }
        self.host_quit(Instant::now());
        self.fail_deferred("this app's relay client stopped");
        let ids: Vec<Id> = self.sessions.keys().copied().collect();
        for id in ids {
            self.end(
                id,
                End::Close(CloseReason::Done),
                "this app's relay client stopped",
            );
        }
        self.flush(Instant::now());
        for (_, pending) in self.opening.drain() {
            let _ = pending
                .reply
                .send(Err("this app's relay client stopped".into()));
        }
        if let Some(up) = self.up.take() {
            up.connection.disconnect();
        }
    }
}

impl<H: Hosts> Running<H> {
    /// Says the client has stopped to whoever asked it to quit.
    fn quitted(&mut self) {
        if let Some(done) = self.quitting.take() {
            let _ = done.send(());
        }
    }
}

/// Why nothing is opened while the server withholds a removal.
const WITHHELD: &str = "the account's server leaves out a removal another of your machines holds, so nothing is opened through the relay until it gives it";

/// The relay state a failure to bring the connection up names, where it is
/// the account's state and not a failure to wait out.
fn off_state(why: &str) -> Option<RelayState> {
    let (state, _) = why.split_once(':')?;
    match state {
        "off" => Some(RelayState::Off),
        "blocked" => Some(RelayState::Blocked),
        "upgrade" => Some(RelayState::UpgradeRequired),
        "unknown" => Some(RelayState::Unknown),
        _ => None,
    }
}

/// Why nothing can be opened while the client is not connected.
fn unreachable_why(standing: &Option<Standing>) -> String {
    match standing {
        Some(Standing::SignedOut) => "this app is not signed in to your Chord account".into(),
        Some(Standing::Off(_, detail)) => detail.clone(),
        Some(Standing::Waiting(why)) => format!("this app cannot reach the relay: {why}"),
        _ => "this app is still connecting to the relay".into(),
    }
}

/// A host's refusal of an `open`, or the account's, in words.
fn refusal(reason: CloseReason) -> String {
    match reason {
        CloseReason::NotAllowed => "the machine does not let this one open it".into(),
        CloseReason::Removed => "the machine is no longer in your account".into(),
        CloseReason::Quitting => "the machine's Chord is quitting".into(),
        CloseReason::HandshakeFailed => "the machine could not verify this one".into(),
        _ => "the machine refused the session".into(),
    }
}

/// Why a session the host closed ended, in words.
fn closed_why(reason: CloseReason) -> &'static str {
    match reason {
        CloseReason::Quitting => "the machine's Chord quit",
        CloseReason::Removed | CloseReason::NotAllowed => {
            "the machine no longer lets this one open it"
        }
        CloseReason::Expired => "the session through the relay reached its end",
        _ => "the machine closed the session",
    }
}

pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

fn random_bytes() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    bytes
}

pub(super) fn random() -> u32 {
    let mut bytes = [0u8; 4];
    let _ = getrandom::fill(&mut bytes);
    u32::from_le_bytes(bytes)
}

/// Returns whether a control passed the ordered queue.
fn enqueue(outbox: &mut VecDeque<(Id, Vec<u8>)>, peer: Id, frame: Vec<u8>) -> bool {
    if !control(&frame) {
        outbox.push_back((peer, frame));
        return false;
    }
    let index = outbox.iter().take_while(|(_, f)| control(f)).count();
    outbox.insert(index, (peer, frame));
    true
}

fn send_slot_opened(
    pace: &mut Turns,
    waiting: Option<usize>,
    start: Instant,
    end: Instant,
) -> bool {
    pace.due(start, None, waiting)
        .is_some_and(|due| start < due && due <= end)
}

fn control(frame: &[u8]) -> bool {
    FrameHeader::parse(frame)
        .is_ok_and(|(header, _)| header.kind == FrameKind::Data && header.counter & (1 << 63) != 0)
}
#[cfg(test)]
mod check_tests {
    use super::*;

    #[test]
    fn socket_progress_extends_a_sent_check_but_never_past_thirty_seconds() {
        let now = Instant::now();
        let mut check = Check::new(now);
        let seconds = Duration::from_secs;
        assert_eq!(check.deadline(now), now + seconds(30));
        assert_eq!(check.deadline(now + seconds(100)), now + seconds(30));
        check.sent = Some(now + seconds(4));
        assert_eq!(check.deadline(now), now + seconds(7));
        assert_eq!(check.deadline(now + seconds(6)), now + seconds(9));
        assert_eq!(check.deadline(now + seconds(29)), now + seconds(30));
        assert_eq!(check.deadline(now + seconds(100)), now + seconds(30));
    }
}
