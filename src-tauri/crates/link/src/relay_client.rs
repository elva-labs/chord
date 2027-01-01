//! A device as a client of the relay: it reads `GET /v1/relay` for the
//! account it is signed in to, connects when the relay is on for it, asks
//! who is there with a `here`, and opens a sealed session to one of the
//! account's machines whenever a project there is opened. A session
//! carries Chord's protocol as JSON lines, as a [`Carried`] stream, so
//! nothing above the transport knows the difference.
//!
//! A project on one of these machines has a path that starts with
//! `chord://<machine id>`. A machine id is the machine's own and outlives
//! the device id, which changes each time the machine signs in again; the
//! client keeps a map from each machine id to the device it was last heard
//! as, learned from the `machine` in each `hello` answer.
//!
//! A device that lets other machines open it hosts on the same
//! connection, since the relay takes one connection per device. The
//! client runs with a [`Hosts`], which is that device's hosting; a device
//! that never hosts runs with [`NoHost`].
//!
//! Every device answers a check of record versions another device of the
//! account opens to it, from what it has read of the account's records, as
//! [`answering`] says. While it does not host, it refuses every other
//! session with the reason that it does not let itself be opened.

mod account;
pub mod answering;
pub mod bridge;
pub mod follow;
mod hosts;
pub mod lookup;
mod peers;
mod run;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::account_crypto::relay::ProtocolRange;
use crate::account_crypto::wire::{Id, RelayState};
use crate::protocol::{PROTOCOL, PROTOCOL_OLDEST};
use crate::relay::mqtt::Carrier;

pub use crate::relay::Carried;
pub use account::{says_mail, ClientAccount, HostAccount, Token, Unready};
pub use answering::{NoRecords, RecordVersions};
pub use hosts::{Hosted, Hosts, NoHost};
pub use peers::{
    carried, chain_between, load_removals, read_log, read_log_with_own, read_peers, save_removals,
    Authority, Identity, KeptRemovals, Peers,
};
pub use run::{Event, PROBE_WAIT};

/// The event a desktop sends each machine attached to it as it goes to
/// sleep, so the machine can say it is asleep rather than offline:
/// `{}`, outside the hub's numbered events.
pub const HOST_SLEEPING: &str = "host_sleeping";

/// How long an `open` may wait for its session, the handshake and the
/// broker's round trips together.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(20);

/// How long finding which machine a device is may take: a session and the
/// daemon's answer to a hello.
pub const IDENTIFY_TIMEOUT: Duration = Duration::from_secs(30);

/// The protocol range this build speaks.
pub const RANGE: ProtocolRange = ProtocolRange {
    oldest: PROTOCOL_OLDEST,
    newest: PROTOCOL,
};

/// Where the relay stands for this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Not looked at yet.
    Starting,
    /// The device is not signed in, or holds no device keys yet.
    SignedOut,
    /// `GET /v1/relay` said the relay is not on for the account, or not
    /// for this build, with the state it said.
    Off(RelayState, String),
    Connecting,
    Connected,
    /// The last try failed, with why; tried again after a wait.
    Waiting(String),
}

impl Standing {
    /// As the window reads it: `{ state, detail? }`, the state one of
    /// `starting`, `signed_out`, `off`, `blocked`, `upgrade`, `unavailable`,
    /// `connecting`, `connected` or `waiting`.
    pub fn json(&self) -> Value {
        match self {
            Standing::Starting => json!({ "state": "starting" }),
            Standing::SignedOut => json!({ "state": "signed_out" }),
            Standing::Off(state, detail) => {
                let state = match state {
                    RelayState::Off | RelayState::On => "off",
                    RelayState::Blocked => "blocked",
                    RelayState::UpgradeRequired => "upgrade",
                    RelayState::Unknown => "unavailable",
                };
                json!({ "state": state, "detail": detail })
            }
            Standing::Connecting => json!({ "state": "connecting" }),
            Standing::Connected => json!({ "state": "connected" }),
            Standing::Waiting(why) => json!({ "state": "waiting", "detail": why }),
        }
    }
}

/// What the client heard of a device in its `here`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    /// It lets itself be opened.
    pub openable: bool,
    pub watch_held: bool,
    /// It is connected: no `gone` since its last `here`, and this device's
    /// own connection has not dropped since.
    pub online: bool,
    pub protocol: ProtocolRange,
    pub chord_version: String,
    /// When it said it was going to sleep, in seconds since the epoch,
    /// where it has said so since its last `here`.
    pub asleep: Option<u64>,
}

/// What the client shares with whoever asks: where it stands and what it
/// heard, by device.
#[derive(Default)]
struct Shared {
    connection: u64,
    background: bool,
    direct_epochs: [Option<Arc<std::sync::atomic::AtomicU64>>; 2],
    /// A quit fences every subsequent write of account files.
    quitting: bool,
    standing: Option<Standing>,
    roster: Option<(Id, Vec<Listed>)>,
    discovering: bool,
    heard: HashMap<Id, Heard>,
    /// The devices attached to this device while it hosts.
    attached: Vec<(Id, usize)>,
    /// The devices heard here that were not online before, until taken.
    back: Vec<Id>,
    /// Every frame published, with when and its size.
    #[cfg(any(test, feature = "test-support"))]
    published: Vec<(std::time::Instant, usize)>,
}

/// A device's client of the relay, hosting with `H`. Clones are the same
/// client.
pub struct RelayClient<H: Hosts = NoHost> {
    events: mpsc::Sender<Event<H>>,
    shared: Arc<Mutex<Shared>>,
    machines: Arc<MachineMap>,
}

impl<H: Hosts> Clone for RelayClient<H> {
    fn clone(&self) -> Self {
        RelayClient {
            events: self.events.clone(),
            shared: Arc::clone(&self.shared),
            machines: Arc::clone(&self.machines),
        }
    }
}

impl<H: Hosts> RelayClient<H> {
    /// Starts the client for `account` on a thread of its own, hosting
    /// with `host`, trying
    /// `carriers` in turn, keeping the machine map at `map` and the
    /// removals it verified at `removals`, and answering checks of record
    /// versions from `records` while it does not host.
    /// `changed` runs whenever where the relay stands or what was heard of
    /// a device changes.
    pub fn start(
        account: Arc<dyn HostAccount>,
        host: H,
        carriers: Vec<Carrier>,
        map: PathBuf,
        removals: PathBuf,
        records: Arc<dyn RecordVersions>,
        changed: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let journal =
            crate::relay::journal::Journal::new(removals.parent().expect("relay state folder"));
        Self::start_recording(
            account, host, carriers, map, removals, records, changed, journal,
        )
    }

    /// Starts with the connection journal in the supplied private folder.
    #[allow(clippy::too_many_arguments)]
    pub fn start_recording(
        account: Arc<dyn HostAccount>,
        host: H,
        carriers: Vec<Carrier>,
        map: PathBuf,
        removals: PathBuf,
        records: Arc<dyn RecordVersions>,
        changed: Arc<dyn Fn() + Send + Sync>,
        journal: crate::relay::journal::Journal,
    ) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (events, receiver) = mpsc::channel();
        run::start(
            journal,
            account,
            host,
            carriers,
            removals,
            records,
            Arc::clone(&shared),
            changed,
            events.clone(),
            receiver,
        );
        RelayClient {
            events,
            shared,
            machines: Arc::new(MachineMap::load(map)),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn poll_host_for_test(&self, offset: Duration) {
        self.tell(Event::PollHostForTest(offset));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn quiet_for_test(&self, interval: Duration) -> Duration {
        let (reply, wait) = mpsc::channel();
        self.tell(Event::QuietForTest(interval, reply));
        wait.recv_timeout(Duration::from_secs(30))
            .expect("the quiet interval is applied")
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pace_for_test(&self, frames: usize) {
        let (done, wait) = mpsc::channel();
        self.tell(Event::PaceForTest(frames, done));
        wait.recv_timeout(Duration::from_secs(30))
            .expect("the test pace is applied");
    }

    /// Where the relay stands.
    pub fn standing(&self) -> Standing {
        lock(&self.shared)
            .standing
            .clone()
            .unwrap_or(Standing::Starting)
    }

    /// What was heard of each device.
    pub fn heard(&self) -> HashMap<Id, Heard> {
        lock(&self.shared).heard.clone()
    }

    /// The other verified computers, from the last successful peer read.
    pub fn computers(&self, account: Id) -> Option<Vec<Listed>> {
        lock(&self.shared)
            .roster
            .as_ref()
            .filter(|(id, _)| *id == account)
            .map(|(_, list)| list.clone())
    }

    /// Lists machines, showing discovery while the bounded questions run.
    pub fn rows(&self, listed: &[Listed]) -> Vec<Row> {
        self.discovery_rows(listed, false)
    }

    /// Judge watch support from the same signed presence as availability.
    pub fn watch_rows(&self, listed: &[Listed]) -> Vec<Row> {
        self.discovery_rows(listed, true)
    }

    fn discovery_rows(&self, listed: &[Listed], watching: bool) -> Vec<Row> {
        let shared = lock(&self.shared);
        let mut result = rows_for(listed, &shared.heard, &self.machines, watching);
        if shared.discovering {
            for row in &mut result {
                if !shared.heard.keys().any(|id| id.to_string() == row.device) {
                    row.state = "looking";
                }
            }
        }
        result
    }

    /// Devices newly online or back after a disconnect notice, including
    /// a takeover during the grace period. Pending connections can retry now.
    pub fn take_back(&self) -> Vec<Id> {
        std::mem::take(&mut lock(&self.shared).back)
    }

    pub fn machines(&self) -> &MachineMap {
        &self.machines
    }

    /// Reads the account again now and asks who is there, as after signing
    /// in or when the machines are about to be shown.
    pub fn look(&self) {
        let _ = self.events.send(Event::Look);
    }

    /// Opens a session to `device`, ready for a hello.
    pub fn open(&self, device: Id) -> Result<Carried, String> {
        let attempt = self.follow_attempt(device);
        let stream = self.open_within(device, OPEN_TIMEOUT)?;
        attempt.succeeded();
        Ok(stream)
    }

    /// The local queue and the peer each have their own deadline. A caller
    /// that leaves the queue before publication cancels the unsent open.
    pub fn open_within(&self, device: Id, within: Duration) -> Result<Carried, String> {
        let start = Instant::now();
        let (reply, answer) = mpsc::channel();
        let (publish, sent) = mpsc::channel();
        self.events
            .send(Event::Open(
                device,
                reply,
                Some(run::Publication {
                    by: start + within,
                    sent: publish,
                }),
            ))
            .map_err(|_| "the relay client has stopped".to_string())?;
        let published = match sent.recv_timeout(within) {
            Ok(seq) => Some(seq),
            Err(mpsc::RecvTimeoutError::Disconnected) => None,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.tell(Event::Unpublished);
                return Err(run::UNPUBLISHED.into());
            }
        };
        let result = match answer.recv_timeout(within) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("the relay client has stopped".into())
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(run::ACCEPT_EXPIRED.into()),
        };
        if result.as_ref().is_err_and(|e| e == run::UNPUBLISHED) {
            self.tell(Event::Unpublished);
        }
        if let Some(seq) = published {
            if result.as_ref().is_err_and(|e| e == run::ACCEPT_EXPIRED) {
                self.tell(Event::OpenResult(
                    seq,
                    device,
                    start,
                    Some(follow::Stage::Accept),
                ));
            }
        }
        result
    }

    /// A late failure on an old socket cannot replace its successor.
    pub fn follow_attempt(&self, peer: Id) -> follow::Attempt {
        let connection = lock(&self.shared).connection;
        let start = Instant::now();
        let events = self.events.clone();
        follow::Attempt::new(move |stage| {
            let _ = events.send(Event::OpenResult(connection, peer, start, stage));
        })
    }

    /// The machine id `device` names itself by, asked of its daemon in a
    /// hello over a session of its own, and kept in the map.
    pub fn identify(&self, device: Id) -> Result<String, String> {
        let carried = self.open(device)?;
        let answer = hello_over(carried, IDENTIFY_TIMEOUT)?;
        let machine = answer["machine"]
            .as_str()
            .filter(|machine| !machine.is_empty())
            .ok_or("the machine's Chord does not say which machine it is")?
            .to_string();
        self.machines.learn(&machine, device);
        Ok(machine)
    }

    /// The device that is `machine` now: the one the map holds while the
    /// account still lets it be opened, or else the one of the machines
    /// online that says it is, asked in turn.
    pub fn device_of(&self, machine: &str) -> Result<Id, String> {
        let heard = self.heard();
        let openable = |device: &Id| heard.get(device).is_some_and(|h| h.openable && h.online);
        if let Some(device) = self.machines.device(machine) {
            if openable(&device) {
                return Ok(device);
            }
        }
        let mut unknown: Vec<Id> = heard
            .iter()
            .filter(|(device, h)| h.openable && h.online && self.machines.machine(device).is_none())
            .map(|(device, _)| *device)
            .collect();
        unknown.sort();
        for device in unknown {
            if self.identify(device).ok().as_deref() == Some(machine) {
                return Ok(device);
            }
        }
        match self.machines.device(machine) {
            Some(device) => Ok(device),
            None => Err("this machine is not one this app has opened through your account; open it again from Project on another machine".into()),
        }
    }

    /// `device` said it is going to sleep: it is no longer online, and is
    /// asleep until its next `here`. Says whether anything changed, as
    /// nothing does for a device never heard.
    pub fn slept(&self, device: &Id) -> bool {
        let mut shared = lock(&self.shared);
        let Some(heard) = shared.heard.get_mut(device) else {
            return false;
        };
        let was = heard.clone();
        heard.online = false;
        heard.asleep.get_or_insert_with(run::unix_now);
        *heard != was
    }

    /// Replaces the old network socket and starts connecting immediately.
    pub fn network_changed(&self) {
        self.tell(Event::Network);
    }

    /// Checks broker liveness without closing live connections.
    pub fn check(&self) {
        self.tell(Event::Check);
    }

    /// Renews a connection after sleep while retaining its sessions.
    pub fn woke(&self) {
        self.tell(Event::Woke);
    }

    /// Every frame this client published, the hosting's among them, with
    /// the time its pace counted it at and its size.
    #[cfg(any(test, feature = "test-support"))]
    pub fn published(&self) -> Vec<(std::time::Instant, usize)> {
        lock(&self.shared).published.clone()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn withhold_for_test(&self, withhold: bool) {
        let _ = self.events.send(Event::Withhold(withhold));
    }

    /// Says `here` as on a new connection, asking every device to answer,
    /// without connecting again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reannounce(&self) {
        let _ = self.events.send(Event::Reannounce);
    }

    /// Discards queued content and waits up to one second for the closes.
    pub fn stop(&self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        let (done, wait) = mpsc::channel();
        if self.events.send(Event::Stop { deadline, done }).is_ok() {
            let _ =
                wait.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()));
        }
    }

    /// Stops the client as the app quits, waiting up to `within` for every
    /// machine attached to have been told this machine's Chord is quitting.
    pub fn quit(&self, within: Duration) -> bool {
        lock(&self.shared).quitting = true;
        let (done, wait) = mpsc::channel();
        self.events.send(Event::Quit(done)).is_err()
            || !matches!(
                wait.recv_timeout(within),
                Err(mpsc::RecvTimeoutError::Timeout)
            )
    }

    /// Hands the runner `event`, as the device's hosting calls do.
    pub fn tell(&self, event: Event<H>) {
        // A real resume retires old callbacks before draining the queue.
        // A repeated broker check leaves an active link alone.
        if event.link_change().is_some()
            || matches!(
                event,
                Event::Background | Event::Locked(true) | Event::Host(None)
            )
        {
            let mut shared = lock(&self.shared);
            let retire = match event {
                Event::Background => {
                    shared.background = true;
                    None
                }
                Event::Check | Event::Resume if !std::mem::take(&mut shared.background) => None,
                Event::Check | Event::Resume | Event::Locked(true) => Some(0..1),
                Event::Host(None) => Some(1..2),
                _ => Some(0..2),
            };
            if let Some(range) = retire {
                for epoch in shared.direct_epochs[range].iter().flatten() {
                    epoch.fetch_add(1, std::sync::atomic::Ordering::Release);
                }
            }
            let _ = self.events.send(event);
            return;
        }
        let _ = self.events.send(event);
    }

    /// The devices attached to this device while it hosts, each with how
    /// many sessions.
    pub fn attached_here(&self) -> Vec<(Id, usize)> {
        lock(&self.shared).attached.clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Sends a hello over a session that just opened and reads its answer,
/// then ends the session.
pub fn hello_over(carried: Carried, within: Duration) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    let Carried {
        reader,
        mut writer,
        end,
        said,
    } = carried;
    let hello = json!({
        "id": 1,
        "method": "hello",
        "params": { "protocol": [RANGE.oldest, RANGE.newest] },
    });
    writeln!(writer, "{hello}").map_err(|error| error.to_string())?;
    let (answered, answer) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value["id"] == 1 {
                let _ = answered.send(value);
                return;
            }
        }
    });
    let answer = answer.recv_timeout(within);
    end();
    let answer = answer.map_err(|_| {
        let why = said();
        if why.is_empty() {
            "the machine's Chord did not answer".to_string()
        } else {
            why
        }
    })?;
    if let Some(error) = answer["error"].as_str() {
        return Err(error.to_string());
    }
    Ok(answer["result"].clone())
}

/// The map from each machine id to the device it was last heard as, kept
/// on the disk so that a project's `chord://` path opens across runs.
pub struct MachineMap {
    path: PathBuf,
    map: Mutex<BTreeMap<String, Id>>,
}

impl MachineMap {
    /// The map kept at `path`, empty where there is none or it does not
    /// read.
    pub fn load(path: PathBuf) -> Self {
        let map = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| serde_json::from_value(value["machines"].clone()).ok())
            .unwrap_or_default();
        MachineMap {
            path,
            map: Mutex::new(map),
        }
    }

    /// The device `machine` was last heard as.
    pub fn device(&self, machine: &str) -> Option<Id> {
        lock(&self.map).get(machine).copied()
    }

    /// The machine `device` said it is.
    pub fn machine(&self, device: &Id) -> Option<String> {
        lock(&self.map)
            .iter()
            .find(|(_, held)| *held == device)
            .map(|(machine, _)| machine.clone())
    }

    /// Every machine and the device it was last heard as.
    pub fn all(&self) -> BTreeMap<String, Id> {
        lock(&self.map).clone()
    }

    /// Takes in that `device` is `machine`, as its hello said, and keeps
    /// the map. A device is one machine at a time, so another machine that
    /// held it lets go of it.
    pub fn learn(&self, machine: &str, device: Id) {
        let mut map = lock(&self.map);
        if map.get(machine) == Some(&device) {
            return;
        }
        map.retain(|_, held| *held != device);
        map.insert(machine.to_string(), device);
        if let Err(error) = keep(&self.path, &map) {
            eprintln!("keeping the relay's machines: {error}");
        }
    }
}

fn keep(path: &Path, map: &BTreeMap<String, Id>) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("json.partial");
    std::fs::write(
        &partial,
        serde_json::to_vec_pretty(&json!({ "machines": map }))?,
    )?;
    std::fs::rename(partial, path)
}

/// Where a device keeps its machine map, under the app's folder.
pub fn map_path(app: &Path) -> PathBuf {
    app.join("remote").join("relay-machines.json")
}

/// Where a device keeps the removals its client of the relay took, apart
/// from those a host on this machine keeps.
pub fn removals_path(app: &Path) -> PathBuf {
    app.join("remote").join("relay-client-removals.json")
}

/// Where a machine's daemon, hosting over the relay, keeps the removals it
/// took.
pub fn host_removals_path(app: &Path) -> PathBuf {
    app.join("remote").join("removals.json")
}

/// Where a machine that collects messages keeps the removals it read as it
/// did, which the relay may not have told it of.
pub fn mail_removals_path(app: &Path) -> PathBuf {
    app.join("remote").join("mail-removals.json")
}

/// One of the account's machines as the picker lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(into = "Value")]
pub struct Row {
    pub device: String,
    /// The machine id it last said it is, where it has said.
    pub machine: Option<String>,
    pub name: Option<String>,
    pub platform: String,
    /// `looking` while discovering, `online`, `update` (its Chord is too old for this app), `app_update`
    /// (this app is too old for it), `asleep` (it said it was going to
    /// sleep), `offline`, or `closed` (it does not let itself be opened).
    pub state: &'static str,
    /// Whether choosing it opens it.
    pub choosable: bool,
    pub chord_version: String,
    /// When the account last saw it, or when it said it was going to
    /// sleep where that is later, in seconds.
    pub last_seen: u64,
}

// Older clients treat an unknown state as refusal. Keep their offline state.
impl From<Row> for Value {
    fn from(row: Row) -> Self {
        json!({"device": row.device, "machine": row.machine, "name": row.name,
            "platform": row.platform, "state": if row.state == "looking" { "offline" } else { row.state },
            "looking": row.state == "looking", "choosable": row.choosable,
            "chordVersion": row.chord_version, "lastSeen": row.last_seen})
    }
}

/// A machine of the account as the account lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub device: Id,
    pub name: Option<String>,
    pub platform: String,
    pub chord_version: String,
    pub last_seen: u64,
    pub current: bool,
    /// Whether it collects the messages phones leave for it.
    pub collects: bool,
}

/// The picker's rows: every machine of the account but this one, those
/// that can be opened now first, then the rest, each by name. A machine
/// heard letting itself be opened that said it was going to sleep is
/// asleep. An unheard machine is offline; only a machine that said it
/// cannot be opened is closed.
pub fn rows(listed: &[Listed], heard: &HashMap<Id, Heard>, map: &MachineMap) -> Vec<Row> {
    rows_for(listed, heard, map, false)
}

fn rows_for(
    listed: &[Listed],
    heard: &HashMap<Id, Heard>,
    map: &MachineMap,
    watching: bool,
) -> Vec<Row> {
    let mut rows: Vec<Row> = listed
        .iter()
        .filter(|machine| !machine.current)
        .map(|machine| {
            let known = map.machine(&machine.device);
            let state = match heard.get(&machine.device) {
                Some(h) if h.openable && h.online => {
                    if h.protocol.newest < RANGE.oldest {
                        "update"
                    } else if h.protocol.oldest > RANGE.newest {
                        "app_update"
                    } else if watching && !h.watch_held {
                        "update"
                    } else {
                        "online"
                    }
                }
                Some(h) if h.openable && h.asleep.is_some() => "asleep",
                Some(h) if h.openable => "offline",
                Some(_) => "closed",
                None => "offline",
            };
            let chord_version = heard
                .get(&machine.device)
                .map(|h| h.chord_version.clone())
                .unwrap_or_else(|| machine.chord_version.clone());
            let slept = heard.get(&machine.device).and_then(|h| h.asleep);
            Row {
                device: machine.device.to_string(),
                machine: known,
                name: machine.name.clone(),
                platform: machine.platform.clone(),
                state,
                choosable: state == "online",
                chord_version,
                last_seen: slept.map_or(machine.last_seen, |at| at.max(machine.last_seen)),
            }
        })
        .collect();
    let order = |state: &str| match state {
        "online" => 0,
        "update" | "app_update" => 1,
        "asleep" | "offline" => 2,
        _ => 3,
    };
    rows.sort_by(|a, b| {
        order(a.state)
            .cmp(&order(b.state))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.device.cmp(&b.device))
    });
    rows
}

#[test]
fn the_first_here_gives_watch_support_and_availability_together() {
    let map = MachineMap {
        path: PathBuf::new(),
        map: Mutex::default(),
    };
    let device = Id::from([1; 16]);
    let listed = [Listed {
        device,
        name: None,
        platform: "linux".into(),
        chord_version: String::new(),
        last_seen: 0,
        current: false,
        collects: false,
    }];
    let mut heard = HashMap::new();
    let state = |heard: &HashMap<Id, Heard>| rows_for(&listed, heard, &map, true)[0].state;
    assert_eq!(state(&heard), "offline");
    heard.insert(
        device,
        Heard {
            online: true,
            openable: true,
            watch_held: true,
            protocol: RANGE,
            chord_version: String::new(),
            asleep: None,
        },
    );
    assert_eq!(state(&heard), "online");
    heard.get_mut(&device).unwrap().watch_held = false;
    assert_eq!(state(&heard), "update");
    assert_eq!(rows(&listed, &heard, &map)[0].state, "online");
}
