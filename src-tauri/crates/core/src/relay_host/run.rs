//! The host's runner: it reads the account, connects to the relay with a
//! token fit to connect with, renews the connection before the token runs
//! out, connects again with a backoff after a drop, and carries what the
//! host decides between the connection and the daemon's hub.
//!
//! One thread runs it. What the connection hears, what the hub writes to a
//! session's client, a client leaving and a stop all come in on one
//! channel, so the host is only ever touched from that thread.

use std::collections::HashMap;
use std::path::PathBuf;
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
use crate::hub::Closer;
use crate::protocol::{PROTOCOL, PROTOCOL_OLDEST};
use crate::relay::connect::{connection_number, Backoff, TokenLife};
use crate::relay::mqtt::{Carrier, ConnectError, ConnectOptions, Connection, Ending, Heard};

use super::bridge::{Lines, Writer};
use super::host::{Host, Out};
use super::{
    carried, read_peers, save_removals, HostAccount, KeptRemovals, Status, Token, Unready,
};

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

/// How long a connection may take to come up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// The ways the runner tries to reach the broker, in turn after a failure
/// to reach it.
pub type Carriers = Vec<Carrier>;

enum Event {
    Heard(u64, Heard),
    Line(Id, String),
    Gone(Id),
    Stop,
}

fn line_event(session: Id, line: String) -> Event {
    Event::Line(session, line)
}

/// Stops a runner and waits for it to end.
pub struct Handle {
    events: mpsc::Sender<Event>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Handle {
    /// Closes every session, saying the host is quitting, disconnects with
    /// the will so the other devices learn at once, and waits for the
    /// runner to end.
    pub fn stop(mut self) {
        let _ = self.events.send(Event::Stop);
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
}

impl Runner {
    /// Starts the runner on a thread of its own.
    pub fn start(self) -> Handle {
        let (events, receiver) = mpsc::channel();
        let sender = events.clone();
        let thread = thread::Builder::new()
            .name("relay-host".into())
            .spawn(move || Running::new(self, sender, receiver).run())
            .expect("a thread for the relay host");
        Handle {
            events,
            thread: Some(thread),
        }
    }
}

/// The connection that is up, with its number.
struct Up {
    seq: u64,
    connection: Connection,
    number: u64,
    renew_at: Instant,
    token: String,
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
    clients: HashMap<Id, mpsc::Sender<String>>,
    /// Sessions whose first line has not come yet.
    fresh: std::collections::HashSet<Id>,
    seq: u64,
    number: u64,
    carrier: usize,
    peers_read: Instant,
    config: Option<RelayConfig>,
    /// Heads of the removal log other devices said they hold and the log
    /// this host read did not, by the device that said each. While any is
    /// left the host accepts no session.
    wanted: HashMap<Id, RemovalHead>,
}

impl Running {
    fn new(runner: Runner, events: mpsc::Sender<Event>, receiver: mpsc::Receiver<Event>) -> Self {
        Running {
            runner,
            events,
            receiver,
            host: None,
            up: None,
            clients: HashMap::new(),
            fresh: Default::default(),
            seq: 0,
            number: 0,
            carrier: 0,
            peers_read: Instant::now(),
            config: None,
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
                            self.runner
                                .status
                                .set("connecting", Some(&format!("{ending:?}")));
                            if ending == Ending::NotAuthorized {
                                self.config = None;
                            }
                            backoff.wait(random())
                        }
                    }
                }
                Err(Unready::SignedOut) => {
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
        let config = match self.config.clone() {
            Some(config) => config,
            None => account.relay()?,
        };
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
        self.config = Some(config.clone());
        self.runner.status.set("connecting", None);

        if self
            .host
            .as_ref()
            .is_some_and(|host| host.identity().device != me.device)
        {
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
        let (log, aspks) = held
            .and_then(|held| {
                let aspks = carried((&held.device, &held.aspks), &me.device, newer.as_deref())?;
                Some((held.log, aspks))
            })
            .unwrap_or_else(|| (RemovalLog::default(), vec![aspk.clone()]));
        if aspks.first() != Some(&aspk) {
            return Err(Unready::Failed(
                "the account's keys changed while they were read".into(),
            ));
        }
        me.aspks = aspks;
        if let Some(host) = &mut self.host {
            host.set_aspks(me.aspks.clone());
        }
        let (peers, withheld) = read_peers(&*account, &me, log, &mut self.wanted)?;
        self.keep_removals(&me.account, &me.device, &me.aspks, peers.removals());
        self.peers_read = Instant::now();

        let mut token = account.token(None)?;
        let received = Instant::now();
        if !TokenLife::new(received, token.iat, token.exp).fit_to_connect(received) {
            token = account.token(Some(&token.access))?;
        }
        let up = self.connect(me.account, me.device, &config, token)?;

        let now = Instant::now();
        let unix = unix_now();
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
        let mut out = host.set_peers(peers, withheld, now);
        out.extend(host.connected(up.number, unix, false, now));
        self.up = Some(up);
        self.apply(out);
        self.runner.status.set("connected", None);
        Ok(())
    }

    fn connect(
        &mut self,
        account: Id,
        device: Id,
        config: &RelayConfig,
        token: Token,
    ) -> Result<Up, Unready> {
        let received = Instant::now();
        self.number = connection_number(unix_millis(), self.number);
        let carriers = &self.runner.carriers;
        let carrier = carriers[self.carrier % carriers.len().max(1)];
        let options = ConnectOptions {
            host: config.host.clone(),
            port: config.port,
            websocket_path: config.websocket_path.clone(),
            carrier,
            account,
            device,
            chord_version: env!("CARGO_PKG_VERSION").to_string(),
            token: token.access.to_string(),
            connection: self.number,
            timeout: CONNECT_TIMEOUT,
        };
        let mut connection = match Connection::connect(&options) {
            Ok(connection) => connection,
            Err(ConnectError::NotAuthorized) => {
                // The token, the device or the account is refused: read
                // the relay's state again with a fresh token next time.
                self.config = None;
                let _ = self.runner.account.token(Some(&token.access));
                return Err(Unready::Failed("the relay refused the connection".into()));
            }
            Err(error) => {
                self.carrier += 1;
                return Err(Unready::Failed(error.to_string()));
            }
        };
        self.seq += 1;
        let seq = self.seq;
        let heard = connection.take_heard();
        let events = self.events.clone();
        thread::spawn(move || {
            for item in heard {
                if events.send(Event::Heard(seq, item)).is_err() {
                    return;
                }
            }
        });
        Ok(Up {
            seq,
            connection,
            number: self.number,
            renew_at: TokenLife::new(received, token.iat, token.exp).renew_at(),
            token: token.access.to_string(),
        })
    }

    /// Serves the connection that is up until it drops or the runner stops.
    fn serve(&mut self) -> Ended {
        loop {
            if self.up.is_none() {
                return Ended::Dropped(Ending::Disconnected);
            }
            let now = Instant::now();
            let mut deadline = self.peers_read + PEERS_EVERY;
            if let Some(up) = &self.up {
                deadline = deadline.min(up.renew_at);
            }
            if let Some(due) = self.host.as_mut().and_then(|host| host.deadline(now)) {
                deadline = deadline.min(due);
            }
            let event = self
                .receiver
                .recv_timeout(deadline.saturating_duration_since(now));
            let now = Instant::now();
            match event {
                Ok(Event::Heard(seq, heard)) => {
                    if self.up.as_ref().is_none_or(|up| up.seq != seq) {
                        continue;
                    }
                    match heard {
                        Heard::Frame { topic, frame } => {
                            let out = self.host_mut().heard(&topic, &frame, now, unix_now());
                            self.apply(out);
                        }
                        Heard::Ended(ending) => {
                            self.up = None;
                            return Ended::Dropped(ending);
                        }
                    }
                }
                Ok(other) => {
                    if self.event(other) {
                        self.quit();
                        return Ended::Stop;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.up.as_ref().is_some_and(|up| now >= up.renew_at) {
                        self.renew();
                    }
                    if now >= self.peers_read + PEERS_EVERY {
                        self.reread(None);
                    }
                    let out = self.host_mut().poll(now);
                    self.apply(out);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ended::Stop,
            }
        }
    }

    /// Takes an event that is not the connection's; whether it says stop.
    fn event(&mut self, event: Event) -> bool {
        let now = Instant::now();
        match event {
            Event::Line(session, line) => {
                if let Some(host) = &mut self.host {
                    let out = host.send(session, &line, now);
                    self.apply(out);
                }
            }
            Event::Gone(session) => {
                self.clients.remove(&session);
                if let Some(host) = &mut self.host {
                    let out = host.client_gone(session, now);
                    self.apply(out);
                }
            }
            Event::Stop => return true,
            Event::Heard(..) => {}
        }
        false
    }

    /// Waits `period` without a connection, taking the hub's lines and
    /// clients leaving meanwhile; whether a stop came.
    fn idle(&mut self, period: Duration) -> bool {
        let until = Instant::now() + period;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            match self.receiver.recv_timeout(left) {
                Ok(event) => {
                    if self.event(event) {
                        return true;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
            }
        }
    }

    /// Connects again with a fresh token before the one the connection was
    /// made with runs out. The new connection takes the client id over;
    /// the sessions go on across the change.
    fn renew(&mut self) {
        let Some(old) = self.up.as_ref() else { return };
        let stale = old.token.clone();
        let (Some(config), Some(host)) = (self.config.clone(), self.host.as_ref()) else {
            return;
        };
        let (account, device) = (host.identity().account, host.identity().device);
        let token = match self.runner.account.token(Some(&stale)) {
            Ok(token) => token,
            Err(_) => {
                // Tried again at the next deadline; the connection drops
                // when the token runs out and the backoff takes over.
                if let Some(up) = &mut self.up {
                    up.renew_at = Instant::now() + Duration::from_secs(15);
                }
                return;
            }
        };
        match self.connect(account, device, &config, token) {
            Ok(up) => {
                let number = up.number;
                // The old connection goes once the new one holds the id.
                self.up = Some(up);
                let now = Instant::now();
                let out = self.host_mut().connected(number, unix_now(), true, now);
                self.apply(out);
            }
            Err(_) => {
                if let Some(up) = &mut self.up {
                    up.renew_at = Instant::now() + Duration::from_secs(15);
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
        let read =
            followed.and_then(|()| read_peers(&*self.runner.account, me, log, &mut self.wanted));
        match read {
            Ok((peers, withheld)) => {
                let (account, device, aspks) = (me.account, me.device, me.aspks.clone());
                self.keep_removals(&account, &device, &aspks, peers.removals());
                if withheld {
                    eprintln!("the server withholds a removal another device holds: no session is accepted until it gives it");
                    self.runner.status.set(
                        "connected",
                        Some("the server withholds a removal another device holds"),
                    );
                }
                let out = self.host_mut().set_peers(peers, withheld, Instant::now());
                self.apply(out);
            }
            // No session goes on, and the connection ends, so none opens
            // again before a bring-up reads the account afresh.
            Err(Unready::SignedOut) => {
                let now = Instant::now();
                let mut out = self.host_mut().close_all(CloseReason::Removed, now);
                out.extend(self.host_mut().withhold(now));
                self.apply(out);
                if let Some(up) = self.up.take() {
                    up.connection.disconnect();
                }
            }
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
        if let Err(error) = save_removals(&self.runner.removals, account, device, aspks, log) {
            eprintln!("keeping the removals: {error}");
        }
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
                        let _ = up.connection.publish(to, frame);
                    }
                }
                Out::Attach { session, .. } => {
                    self.attach(session);
                    attached_changed = true;
                }
                Out::Lines { session, lines } => {
                    for line in lines {
                        if self.fresh.remove(&session) && asks_restart(&line) {
                            if let Some(restart) = &self.runner.restart {
                                restart();
                            }
                        }
                        if let Some(client) = self.clients.get(&session) {
                            let _ = client.send(line);
                        }
                    }
                }
                Out::Detach { session } => {
                    self.clients.remove(&session);
                    self.fresh.remove(&session);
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

    /// Joins a client of the hub for a session just accepted.
    fn attach(&mut self, session: Id) {
        let (lines, from) = mpsc::channel();
        self.clients.insert(session, lines);
        self.fresh.insert(session);
        let writer = Writer::new(session, self.events.clone(), line_event);
        let gone = self.events.clone();
        let closer: Closer = Box::new(move || {
            let _ = gone.send(Event::Gone(session));
        });
        let served = Arc::clone(&self.runner.served);
        let left = self.events.clone();
        thread::spawn(move || {
            if let Some(client) = served.client(Lines::new(from), Box::new(writer), Some(closer)) {
                served.hub.leave(client);
            }
            let _ = left.send(Event::Gone(session));
        });
    }

    /// Closes every session, saying the host is quitting, and disconnects.
    fn quit(&mut self) {
        if let Some(host) = &mut self.host {
            let out = host.close_all(CloseReason::Quitting, Instant::now());
            self.apply(out);
        }
        self.clients.clear();
        if let Some(up) = self.up.take() {
            up.connection.disconnect();
        }
    }
}

/// Whether a session's first line is a hello asking for a restart.
fn asks_restart(line: &str) -> bool {
    serde_json::from_str::<Value>(line)
        .is_ok_and(|value| value["method"] == "hello" && value["params"]["restart"] == true)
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
