//! Following the account's machines: one connection to each machine the
//! relay says is online, kept up while it is, and the list made again each
//! time anything changes.
//!
//! One thread decides. It wakes when the relay says what it heard changed,
//! when a machine's rows change or its connection closes, when the synced
//! records were read again, when asked to try now, and when a wait for a
//! machine to be tried again runs out. Connections are opened on threads
//! of their own, since opening one waits on the network. A machine that
//! failed is tried again after a wait that doubles, up to
//! [`FOLLOW_BACKOFF`]; Try now tries it at once. A machine that is no longer
//! online has its connection closed.
//!
//! A machine whose connection dropped is kept while it is tried again, so
//! the next connection to it picks up where the last one was.
//!
//! The synced records are read again on a thread of their own when
//! following starts and every [`RECORDS_EVERY`] after, and kept as read
//! until the next time. What was read last is handed in and outlives one
//! following, so the next one's first list has it. Once stopped, following
//! tells no list more.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use chord_link::account_records::Synced;
use chord_link::connection::Carried;
use chord_link::relay::journal::{Event as Recorded, Journal};
use chord_link::relay_client::{Row, Standing};

use super::machine::{Heard, Machine, Said};
use super::{list, Link, List};

/// How often the synced records are read again.
pub const RECORDS_EVERY: Duration = Duration::from_secs(60);

/// A machine still answering discovery gets another attempt within four seconds.
const FOLLOW_BACKOFF: Duration = Duration::from_secs(4);

/// Upper bound for account listing retries.
pub const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// The relay, as following needs it.
pub trait Relay: Send + Sync {
    fn standing(&self) -> Standing;
    fn journal(&self) -> Option<Journal> {
        None
    }
    fn listed_devices(&self) -> Option<Vec<String>> {
        None
    }
    /// The account's machines that hold sessions, this phone and other
    /// phones left out.
    fn rows(&self) -> Vec<Row>;
    /// Opens a session to the machine `device`, ready for a hello.
    fn open(&self, device: &str, wait: Duration) -> Result<Carried, String>;
    /// Reads the account again and asks who is there.
    fn look(&self);
    /// Connects to the relay again at once, as on another network, rather
    /// than waiting for the old connection's keep-alive to fail.
    fn reconnect(&self);
    fn check(&self);
    fn stop(&self);
    /// Stops, and returns once nothing of the relay runs any more, or
    /// after `within`.
    fn stop_waiting(&self, within: Duration) -> bool {
        let _ = within;
        self.stop();
        false
    }
}

/// The account's synced records, as following needs them.
pub trait Records: Send + Sync {
    /// Asks the account what changed. Answers whether its machines may
    /// have changed.
    fn refresh(&self) -> bool;
    fn read(&self) -> Option<Synced>;
}

/// One account's records as last read, none before the first read. Shared
/// by each following of that account in turn.
pub type LastSynced = Arc<Mutex<Option<Arc<Synced>>>>;

/// Called with the list each time it changes.
pub type Emit = Arc<dyn Fn(&List) + Send + Sync>;

/// Called when what the relay heard changes.
pub type Changed = Arc<dyn Fn() + Send + Sync>;

/// Told what each machine says that a followed conversation needs, with
/// the machine's device.
pub type Tell = Arc<dyn Fn(&str, Said) + Send + Sync>;

enum Wake {
    Changed,
    TryNow,
    Stop,
}

enum Slot {
    Opening,
    Open(Arc<Machine>),
    /// Tried again at `until`; `kept` is the machine whose connection
    /// dropped, opened again when it is.
    Waiting {
        until: Instant,
        tries: u32,
        stage: Duration,
        kept: Option<Arc<Machine>>,
    },
}

struct Inner {
    relay: Arc<dyn Relay>,
    records: Arc<dyn Records>,
    label: String,
    emit: Emit,
    tell: Tell,
    slots: Mutex<HashMap<String, Slot>>,
    recovery: Arc<Mutex<super::recovery::Recovery>>,
    workers: Mutex<usize>,
    workers_done: std::sync::Condvar,
    /// The machines as the relay last listed them, which may have taken
    /// the network to list.
    rows: Mutex<Vec<Row>>,
    last: Mutex<Option<List>>,
    /// Set under `last`, so no list is told once it is.
    stopped: AtomicBool,
    synced: LastSynced,
    reading: AtomicBool,
    retry_epoch: AtomicU64,
    wake: Mutex<mpsc::Sender<Wake>>,
}

/// The phone following its machines. Stopped when dropped.
pub struct Following {
    inner: Arc<Inner>,
    /// Hangs up once the thread that decides has ended.
    decided: Mutex<Option<mpsc::Receiver<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The wait before a machine that failed `tries` times is tried again.
pub fn wait_after(tries: u32) -> Duration {
    Duration::from_secs(1u64 << tries.min(6)).min(LONGEST_WAIT)
}

fn keep_read(kept: &LastSynced, read: Option<Synced>) {
    if let Some(read) = read {
        *lock(kept) = Some(Arc::new(read));
    }
}

impl Following {
    /// Starts following. `relay` is made with what to call when what it
    /// heard changes; the phone says hello to each machine as `label`. The
    /// list has what `synced` holds until `records` are read.
    pub fn start(
        relay: impl FnOnce(Changed) -> Arc<dyn Relay>,
        records: Arc<dyn Records>,
        synced: LastSynced,
        label: String,
        emit: Emit,
        tell: Tell,
    ) -> Self {
        Self::start_recovering(relay, records, synced, label, emit, tell, Arc::default())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_recovering(
        relay: impl FnOnce(Changed) -> Arc<dyn Relay>,
        records: Arc<dyn Records>,
        synced: LastSynced,
        label: String,
        emit: Emit,
        tell: Tell,
        recovery: Arc<Mutex<super::recovery::Recovery>>,
    ) -> Self {
        let (wake, woken) = mpsc::channel();
        let changed = {
            let wake = Mutex::new(wake.clone());
            Arc::new(move || {
                let _ = lock(&wake).send(Wake::Changed);
            })
        };
        let relay = relay(changed);
        let rows = relay.rows();
        let inner = Arc::new(Inner {
            relay,
            records,
            label,
            emit,
            tell,
            slots: Mutex::default(),
            recovery,
            workers: Mutex::new(0),
            workers_done: std::sync::Condvar::new(),
            rows: Mutex::new(rows),
            last: Mutex::default(),
            stopped: AtomicBool::new(false),
            synced,
            reading: AtomicBool::new(false),
            retry_epoch: AtomicU64::new(0),
            wake: Mutex::new(wake),
        });
        let deciding = Arc::clone(&inner);
        let (ended, decided) = mpsc::channel::<()>();
        thread::spawn(move || {
            deciding.decide(woken);
            drop(ended);
        });
        inner.read_records();
        Following {
            inner,
            decided: Mutex::new(Some(decided)),
        }
    }

    /// The list as it stands.
    pub fn list(&self) -> List {
        self.inner.made()
    }

    /// The machine `device`, while its connection is open.
    pub fn machine(&self, device: &str) -> Option<Arc<Machine>> {
        match lock(&self.inner.slots).get(device) {
            Some(Slot::Open(machine)) if machine.standing() => Some(Arc::clone(machine)),
            _ => None,
        }
    }

    pub fn choices_changed(&self) {
        for slot in lock(&self.inner.slots).values() {
            if let Slot::Open(machine) = slot {
                let machine = Arc::clone(machine);
                thread::spawn(move || machine.choices_changed());
            }
        }
    }

    /// Asks the account who is there, reads the records again, and tries
    /// every machine that is waiting to be tried again.
    pub fn try_now(&self) {
        self.inner.relay.look();
        self.inner.read_records();
        self.inner.send(Wake::TryNow);
    }

    /// Checks retained connections and starts retry delays over.
    pub fn foreground(&self) {
        self.inner.relay.check();
        self.inner.send(Wake::TryNow);
        let inner = Arc::clone(&self.inner);
        self.inner.spawn(move || {
            inner.relay.look();
            inner.read_records();
        });
    }

    /// Replaces the broker connection and retries machines on the new network.
    pub fn network_changed(&self) {
        self.inner.relay.reconnect();
        self.try_now();
    }

    pub fn stop(&self) {
        {
            let _workers = lock(&self.inner.workers);
            let _last = lock(&self.inner.last);
            self.inner.stopped.store(true, Ordering::SeqCst);
        }
        self.inner.send(Wake::Stop);
    }

    /// Stops and waits up to `within`. Answers true only once the decision
    /// thread, every worker and the relay have acknowledged shutdown.
    pub fn stop_waiting(&self, within: Duration) -> bool {
        let since = Instant::now();
        self.stop();
        let mut decided = lock(&self.decided);
        if let Some(wait) = decided.as_ref() {
            if matches!(
                wait.recv_timeout(within),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                return false;
            }
            *decided = None;
        }
        drop(decided);
        let (workers, _) = self
            .inner
            .workers_done
            .wait_timeout_while(
                lock(&self.inner.workers),
                within.saturating_sub(since.elapsed()),
                |workers| *workers != 0,
            )
            .unwrap_or_else(PoisonError::into_inner);
        if *workers != 0 {
            return false;
        }
        drop(workers);
        self.inner
            .relay
            .stop_waiting(within.saturating_sub(since.elapsed()))
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Worker(Arc<Inner>);
impl Drop for Worker {
    fn drop(&mut self) {
        *lock(&self.0.workers) -= 1;
        self.0.workers_done.notify_all();
    }
}

impl Inner {
    fn spawn(self: &Arc<Self>, body: impl FnOnce() + Send + 'static) {
        let mut workers = lock(&self.workers);
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        *workers += 1;
        let worker = Worker(Arc::clone(self));
        thread::spawn(move || {
            let _worker = worker;
            body();
        });
    }
    fn send(&self, wake: Wake) {
        let _ = lock(&self.wake).send(wake);
    }

    fn decide(self: Arc<Self>, woken: mpsc::Receiver<Wake>) {
        let mut records_at = Instant::now() + RECORDS_EVERY;
        let mut connected = false;
        loop {
            let up = matches!(self.relay.standing(), Standing::Connected);
            if up && !connected {
                self.reset_waits();
            }
            connected = up;
            self.reconcile();
            self.publish();
            let now = Instant::now();
            let next = self.next_try().map_or(records_at, |at| at.min(records_at));
            match woken.recv_timeout(next.saturating_duration_since(now)) {
                Ok(Wake::Changed) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Ok(Wake::TryNow) => {
                    self.reset_waits();
                }
                Ok(Wake::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if Instant::now() >= records_at {
                self.read_records();
                records_at = Instant::now() + RECORDS_EVERY;
            }
        }
        for (_, slot) in lock(&self.slots).drain() {
            if let Slot::Open(machine) = slot {
                machine.close();
            }
        }
        self.relay.stop();
    }

    fn reset_waits(&self) {
        self.retry_epoch.fetch_add(1, Ordering::SeqCst);
        for slot in lock(&self.slots).values_mut() {
            if let Slot::Waiting { until, tries, .. } = slot {
                *tries = 0;
                *until = Instant::now();
            }
        }
    }

    /// When the next machine is due. One that is not online is tried when
    /// the relay says it is back, and has no time of its own.
    fn next_try(&self) -> Option<Instant> {
        let online: Vec<String> = lock(&self.rows)
            .iter()
            .filter(|row| row.state == "online")
            .map(|row| row.device.clone())
            .collect();
        lock(&self.slots)
            .iter()
            .filter_map(|(device, slot)| match slot {
                Slot::Waiting { until, .. } if online.contains(device) => Some(*until),
                _ => None,
            })
            .min()
    }

    /// Opens a connection to each machine online that has none, and closes
    /// those of machines no longer online.
    fn reconcile(self: &Arc<Self>) {
        let rows = self.relay.rows();
        let online: Vec<String> = rows
            .iter()
            .filter(|row| row.state == "online")
            .map(|row| row.device.clone())
            .collect();
        let reconnecting = matches!(self.relay.standing(), Standing::Connecting);
        let recovering: Vec<String> = rows
            .iter()
            .filter(|row| matches!(row.state, "looking" | "offline"))
            .map(|row| row.device.clone())
            .collect();
        let lost = lock(&self.rows).iter().any(|before| {
            before.state == "online"
                && rows.iter().any(|row| {
                    row.device == before.device && matches!(row.state, "offline" | "looking")
                })
        });
        if lost {
            let inner = Arc::clone(self);
            self.spawn(move || inner.relay.look());
        }
        *lock(&self.rows) = rows;
        let mut slots = lock(&self.slots);
        slots.retain(|device, slot| {
            let keep = online.contains(device) || reconnecting || recovering.contains(device);
            if let Slot::Open(machine) = &*slot {
                if !online.contains(device) {
                    machine.close();
                }
            }
            keep
        });
        let now = Instant::now();
        for device in online {
            let (tries, stage, kept) = match slots.remove(&device) {
                None => (0, super::machine::STAGE_WAIT, None),
                Some(Slot::Open(machine)) if !machine.standing() => {
                    slots.insert(
                        device.clone(),
                        Slot::Waiting {
                            until: now + wait_after(0),
                            tries: 1,
                            stage: super::machine::STAGE_WAIT,
                            kept: Some(machine),
                        },
                    );
                    continue;
                }
                Some(Slot::Waiting {
                    until,
                    tries,
                    stage,
                    kept,
                }) if until <= now => (tries, stage, kept),
                Some(slot) => {
                    slots.insert(device, slot);
                    continue;
                }
            };
            slots.insert(device.clone(), Slot::Opening);
            let inner = Arc::clone(self);
            let epoch = self.retry_epoch.load(Ordering::SeqCst);
            self.spawn(move || inner.open(device, tries, stage, kept, epoch));
        }
    }

    /// Opens a connection to `device`, or opens `kept` again where its
    /// connection dropped.
    fn open(
        self: Arc<Self>,
        device: String,
        tries: u32,
        stage: Duration,
        kept: Option<Arc<Machine>>,
        epoch: u64,
    ) {
        let wake = Mutex::new(lock(&self.wake).clone());
        let heard = Arc::new(move |_: Heard| {
            let _ = lock(&wake).send(Wake::Changed);
        });
        let tell = Arc::clone(&self.tell);
        let of = device.clone();
        let said = Arc::new(move |said: Said| tell(&of, said));
        let journal = self.relay.journal();
        let start = Instant::now();
        if let Some(log) = &journal {
            log.record(Recorded::FollowOpen);
        }
        let opened = self.relay.open(&device, stage).and_then(|carried| {
            if let Some(log) = &journal {
                log.elapsed(Recorded::FollowHello, start.elapsed());
            }
            match &kept {
                Some(machine) => machine
                    .reopen_within(carried, &self.label, stage)
                    .map(|()| Arc::clone(machine)),
                None => Machine::open_recording(
                    carried,
                    &self.label,
                    heard,
                    said,
                    journal.clone(),
                    stage,
                ),
            }
        });
        if let Some(log) = &journal {
            match &opened {
                Ok(machine) if !machine.outdated() => {
                    log.elapsed(Recorded::FollowLive, start.elapsed())
                }
                Err(_) => log.elapsed(Recorded::FollowRetry, start.elapsed()),
                _ => {}
            }
        }
        let mut slots = lock(&self.slots);
        match opened {
            // A machine that went while it was opened is let go.
            Ok(machine) if !matches!(slots.get(&device), Some(Slot::Opening)) => machine.close(),
            Ok(machine) => {
                slots.insert(device, Slot::Open(Arc::clone(&machine)));
                drop(slots);
                // Once the slot answers for it, so who is told may ask it.
                machine.announce();
                self.send(Wake::Changed);
                return;
            }
            Err(_) if !matches!(slots.get(&device), Some(Slot::Opening)) => {}
            Err(_) => {
                let tries = if self.retry_epoch.load(Ordering::SeqCst) == epoch {
                    tries
                } else {
                    0
                };
                slots.insert(
                    device,
                    Slot::Waiting {
                        until: Instant::now() + wait_after(tries).min(FOLLOW_BACKOFF),
                        tries: tries + 1,
                        stage: (stage * 2).min(Duration::from_secs(20)),
                        kept,
                    },
                );
            }
        }
        drop(slots);
        self.send(Wake::Changed);
    }

    fn read_records(self: &Arc<Self>) {
        if self.reading.swap(true, Ordering::SeqCst) {
            return;
        }
        let inner = Arc::clone(self);
        self.spawn(move || {
            if lock(&inner.synced).is_none() {
                inner.keep_synced();
                inner.send(Wake::Changed);
            }
            let devices = inner.records.refresh();
            inner.keep_synced();
            inner.reading.store(false, Ordering::SeqCst);
            if devices {
                inner.relay.look();
            }
            inner.send(Wake::Changed);
        });
    }

    fn keep_synced(&self) {
        keep_read(&self.synced, self.records.read());
    }

    fn made(&self) -> List {
        let links: HashMap<String, Link> = lock(&self.slots)
            .iter()
            .filter_map(|(device, slot)| match slot {
                Slot::Open(machine) => Some((device.clone(), machine.link())),
                _ => None,
            })
            .collect();
        let synced_read = lock(&self.synced).clone();
        let synced = synced_read.clone().unwrap_or_default();
        let mut list = list(&self.relay.standing(), &lock(&self.rows), &links, &synced);
        {
            let slots = lock(&self.slots);
            for row in &mut list.machines {
                if let Some(Slot::Open(machine)) = slots.get(&row.device) {
                    if matches!(row.follows, super::Follows::Held) {
                        row.phone_start = machine.starts();
                        row.phone_presentations = machine.presentations();
                        row.notifications = Some(machine.notifications());
                        row.removed = machine.removed();
                    }
                }
            }
        }
        let _last = lock(&self.last);
        if self.stopped.load(Ordering::SeqCst) {
            return list;
        }
        let mut recovery = lock(&self.recovery);
        recovery.account_devices(self.relay.listed_devices());
        if synced_read.is_some() {
            recovery.project_sessions(
                synced
                    .sessions
                    .iter()
                    .map(|s| (s.home.to_string(), s.token.clone(), s.project.clone()))
                    .collect(),
                synced
                    .projects
                    .iter()
                    .filter(|p| p.sync)
                    .flat_map(|p| p.ids.clone())
                    .collect(),
            );
        }
        recovery.apply(list)
    }

    fn publish(&self) {
        let made = self.made();
        let mut last = lock(&self.last);
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        if last.as_ref() != Some(&made) {
            (self.emit)(&made);
            *last = Some(made);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sessions::machine::tests::{hello_ok, row, until, FarEnd};
    use crate::sessions::watch::{Again, Watch};
    use crate::sessions::Follows;
    use serde_json::json;

    #[test]
    fn failed_record_read_preserves_synced_ownership_while_offline() {
        use crate::history_cache::tests::{cache, flush};
        use chord_link::{account_records::Project, scratch::Scratch};
        let folder = Scratch::new("failed-synced-read");
        let cache = cache(&folder, 1);
        let mut recovery = super::super::recovery::Recovery::default();
        recovery.remember_in(cache.clone());
        let mut live = super::super::recovery::tests::live();
        recovery.project_sessions(
            vec![(
                live.machines[0].device.clone(),
                live.sessions[0].token.clone(),
                "record".into(),
            )],
            vec!["record".into()],
        );
        recovery.apply(live.clone());
        let mut synced = Synced::default();
        synced.projects.push(Project {
            id: "record".into(),
            ids: vec!["record".into()],
            name: "Project".into(),
            remote: "remote".into(),
            subpath: None,
            sync: true,
        });
        let kept = Arc::new(Mutex::new(Some(Arc::new(synced))));
        keep_read(&kept, None);
        let read = lock(&kept).clone().unwrap();
        recovery.project_sessions(
            vec![],
            read.projects.iter().flat_map(|p| p.ids.clone()).collect(),
        );
        live.machines[0].state = "offline";
        live.machines[0].follows = Follows::Synced;
        live.sessions.clear();
        assert!(recovery.apply(live).sessions.is_empty());
        flush(&cache);
    }

    /// What an open of one machine answers: a far end, or a failure.
    pub(crate) type Serve = Box<dyn Fn() -> Result<(Carried, FarEnd), String> + Send>;

    pub(crate) struct FakeRelay {
        standing: Mutex<Standing>,
        rows: Mutex<Vec<Row>>,
        /// What each open answers: a far end, or a failure.
        pub(crate) far: Mutex<HashMap<String, Serve>>,
        opened: Mutex<Vec<String>>,
        ends: Mutex<Vec<FarEnd>>,
        looked: Mutex<usize>,
        /// How often the rows were read, once for each round of following.
        read: Mutex<usize>,
        /// How long a look takes.
        pub(crate) look_takes: Mutex<Duration>,
        pub(crate) reconnected: Mutex<usize>,
        pub(crate) checked: Mutex<usize>,
        pub(crate) stopped: AtomicBool,
        pub(crate) blocked_shutdown: AtomicBool,
        pub(crate) changed: Mutex<Option<Changed>>,
    }

    impl FakeRelay {
        pub(crate) fn new() -> Arc<Self> {
            Arc::new(FakeRelay {
                standing: Mutex::new(Standing::Connected),
                rows: Mutex::default(),
                far: Mutex::default(),
                opened: Mutex::default(),
                ends: Mutex::default(),
                looked: Mutex::default(),
                read: Mutex::default(),
                look_takes: Mutex::default(),
                reconnected: Mutex::default(),
                checked: Mutex::default(),
                stopped: AtomicBool::new(false),
                blocked_shutdown: AtomicBool::new(false),
                changed: Mutex::default(),
            })
        }

        pub(crate) fn set(&self, rows: Vec<Row>) {
            *lock(&self.rows) = rows;
            let changed = lock(&self.changed).clone();
            if let Some(changed) = changed {
                changed();
            }
        }

        fn opens(&self) -> Vec<String> {
            lock(&self.opened).clone()
        }
    }

    impl Relay for FakeRelay {
        fn standing(&self) -> Standing {
            lock(&self.standing).clone()
        }
        fn rows(&self) -> Vec<Row> {
            *lock(&self.read) += 1;
            lock(&self.rows).clone()
        }
        fn open(&self, device: &str, _wait: Duration) -> Result<Carried, String> {
            lock(&self.opened).push(device.to_string());
            let far = lock(&self.far);
            let (carried, end) = far.get(device).ok_or("unknown")?()?;
            lock(&self.ends).push(end);
            Ok(carried)
        }
        fn look(&self) {
            thread::sleep(*lock(&self.look_takes));
            *lock(&self.looked) += 1;
        }
        fn check(&self) {
            *lock(&self.checked) += 1;
        }
        fn reconnect(&self) {
            *lock(&self.reconnected) += 1;
        }
        fn stop(&self) {
            self.stopped.store(true, Ordering::SeqCst);
        }
        fn stop_waiting(&self, _within: Duration) -> bool {
            self.stop();
            !self.blocked_shutdown.load(Ordering::SeqCst)
        }
    }

    /// Records that count how often they are refreshed and read.
    #[derive(Default)]
    struct CountedRecords {
        refreshed: Mutex<usize>,
        read: Mutex<usize>,
    }

    impl Records for CountedRecords {
        fn refresh(&self) -> bool {
            *lock(&self.refreshed) += 1;
            false
        }
        fn read(&self) -> Option<Synced> {
            *lock(&self.read) += 1;
            Some(Synced::default())
        }
    }

    pub(crate) struct NoRecords;

    impl Records for NoRecords {
        fn refresh(&self) -> bool {
            false
        }
        fn read(&self) -> Option<Synced> {
            Some(Synced::default())
        }
    }

    pub(crate) fn machine(device: &str, state: &'static str) -> Row {
        Row {
            device: device.into(),
            machine: None,
            name: Some(device.into()),
            platform: "linux".into(),
            state,
            choosable: state == "online",
            chord_version: "1.0.0".into(),
            last_seen: 0,
        }
    }

    pub(crate) fn serving(tokens: &'static [&'static str]) -> Serve {
        Box::new(move || {
            Ok(FarEnd::start(Box::new(move |method, _| match method {
                "hello" => hello_ok(),
                _ => Ok(json!({ "rows": tokens.iter().map(|t| row(t)).collect::<Vec<_>>() })),
            })))
        })
    }

    struct Heard {
        lists: Arc<Mutex<Vec<List>>>,
    }

    impl Heard {
        fn last(&self) -> Option<List> {
            lock(&self.lists).last().cloned()
        }
    }

    /// Starts following `relay` with no records, as `Pixel 9`.
    pub(crate) fn following(relay: &Arc<FakeRelay>, emit: Emit) -> Following {
        telling(relay, emit, Arc::new(|_, _| {}))
    }

    /// The same, telling `tell` what the machines say.
    fn telling(relay: &Arc<FakeRelay>, emit: Emit, tell: Tell) -> Following {
        let given = Arc::clone(relay);
        Following::start(
            move |changed| {
                *lock(&given.changed) = Some(changed);
                given
            },
            Arc::new(NoRecords),
            LastSynced::default(),
            "Pixel 9".into(),
            emit,
            tell,
        )
    }

    fn follow(relay: &Arc<FakeRelay>) -> (Following, Heard) {
        let lists = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&lists);
        let following = following(relay, Arc::new(move |list| lock(&kept).push(list.clone())));
        (following, Heard { lists })
    }

    fn held_tokens(list: &List) -> Vec<String> {
        list.sessions
            .iter()
            .filter(|s| s.held)
            .map(|s| s.token.clone())
            .collect()
    }

    #[test]
    fn a_six_second_hello_connects_on_the_second_attempt() {
        let relay = FakeRelay::new();
        let (ready, wait) = mpsc::channel();
        lock(&relay.far).insert(
            "studio".into(),
            Box::new(move || {
                let ready = ready.clone();
                Ok(FarEnd::start(Box::new(move |method, _| {
                    if method == "hello" {
                        // Model the remote's response latency on every connection.
                        thread::sleep(Duration::from_secs(6));
                        return hello_ok();
                    }
                    let _ = ready.send(());
                    Ok(json!({"rows":[row("a")]}))
                })))
            }),
        );
        relay.set(vec![machine("studio", "online")]);
        let (_following, heard) = follow(&relay);
        wait.recv_timeout(Duration::from_secs(40)).unwrap();
        until("slow machine live", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        assert_eq!(relay.opens(), ["studio", "studio"]);
    }

    #[test]
    fn an_unanswered_list_retries_while_presence_stays_online() {
        let relay = FakeRelay::new();
        let first = AtomicBool::new(true);
        let (ready, wait) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let blocked = Arc::new(Mutex::new(blocked));
        lock(&relay.far).insert(
            "studio".into(),
            Box::new(move || {
                let silent = first.swap(false, Ordering::SeqCst);
                let ready = ready.clone();
                let blocked = Arc::clone(&blocked);
                Ok(FarEnd::start(Box::new(move |method, _| {
                    if method == "hello" {
                        return hello_ok();
                    }
                    if silent {
                        let _ = lock(&blocked).recv_timeout(Duration::from_secs(90));
                    } else {
                        let _ = ready.send(());
                    }
                    Ok(json!({"rows":[row("a")]}))
                })))
            }),
        );
        relay.set(vec![machine("studio", "online")]);
        let started = Instant::now();
        let (_following, heard) = follow(&relay);
        wait.recv_timeout(Duration::from_secs(30)).unwrap();
        release.send(()).unwrap();
        until("list recovered", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        eprintln!("silent list recovered in {:?}", started.elapsed());
    }

    #[test]
    fn each_machine_online_is_opened_once_and_its_sessions_listed() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        lock(&relay.far).insert("lab".into(), serving(&["b"]));
        relay.set(vec![
            machine("studio", "online"),
            machine("lab", "online"),
            machine("nuc", "asleep"),
        ]);
        let (_following, heard) = follow(&relay);
        until("both machines told their sessions", || {
            heard
                .last()
                .is_some_and(|list| held_tokens(&list).len() == 2)
        });
        let list = heard.last().unwrap();
        let follows: Vec<_> = list.machines.iter().map(|m| m.follows).collect();
        assert_eq!(follows, [Follows::Held, Follows::Held, Follows::Synced]);
        let mut opens = relay.opens();
        opens.sort();
        assert_eq!(opens, ["lab", "studio"]);
    }

    #[test]
    fn a_machine_s_changes_reach_the_list() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        relay.set(vec![machine("studio", "online")]);
        let (_following, heard) = follow(&relay);
        until("the machine told its sessions", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        lock(&relay.ends)[0].event(json!({ "rows": [row("b")], "gone": ["a"] }));
        until("the change is listed", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["b"])
        });
        assert!(heard.last().unwrap().machines[0].removed.is_empty());
        lock(&relay.ends)[0].event(json!({ "rows": [], "gone": [], "removed": ["a"] }));
        until("an explicit removal reaches the phone", || {
            heard
                .last()
                .is_some_and(|list| list.machines[0].removed == ["a"])
        });
    }

    #[test]
    fn a_machine_that_goes_away_is_let_go_and_one_that_comes_back_opened_again() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        relay.set(vec![machine("studio", "online")]);
        let (_following, heard) = follow(&relay);
        until("the machine is followed", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        relay.set(vec![machine("studio", "asleep")]);
        until("the machine is let go", || {
            lock(&relay.ends)[0].ended.load(Ordering::SeqCst)
        });
        until("the list says it is away", || {
            heard
                .last()
                .is_some_and(|list| list.machines[0].follows == Follows::Synced)
        });
        relay.set(vec![machine("studio", "online")]);
        until("the machine is followed again", || relay.opens().len() == 2);
        until("its sessions are listed again", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
    }

    #[test]
    fn a_relay_drop_keeps_the_slot_but_pauses_calls_until_a_live_retry() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        relay.set(vec![machine("studio", "online")]);
        let (following, heard) = follow(&relay);
        until("live rows", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        *lock(&relay.standing) = Standing::Connecting;
        relay.set(vec![machine("studio", "offline")]);
        until("the dropped relay is reconciled", || {
            lock(&following.inner.rows)[0].state == "offline"
        });
        lock(&relay.ends)[0].hang_up();
        assert!(lock(&following.inner.slots).contains_key("studio"));
        assert!(held_tokens(&following.list()).is_empty());
        let (started, opened) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        lock(&relay.far).insert(
            "studio".into(),
            Box::new(move || {
                started.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(30)).unwrap();
                Err("first real retry failed".into())
            }),
        );
        *lock(&relay.standing) = Standing::Connected;
        relay.set(vec![machine("studio", "online")]);
        opened.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(held_tokens(&following.list()).is_empty());
        release.send(()).unwrap();
        until("the failed retry is waiting", || {
            matches!(
                lock(&following.inner.slots).get("studio"),
                Some(Slot::Waiting { .. })
            ) && heard
                .last()
                .is_some_and(|list| held_tokens(&list).is_empty())
        });
    }

    #[test]
    fn a_dropped_connection_is_opened_again() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        relay.set(vec![machine("studio", "online")]);
        let (_following, heard) = follow(&relay);
        until("the machine is followed", || relay.opens().len() == 1);
        until("it told its sessions", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        lock(&relay.ends)[0].hang_up();
        until("it is opened again", || relay.opens().len() == 2);
    }

    /// A conversation of `studio` followed over each following of `relay`
    /// in turn, and whether the machine could be asked each time the page
    /// was told something.
    struct Told {
        watch: Arc<Watch>,
        from: u64,
        relay: Arc<FakeRelay>,
        following: Arc<Mutex<Option<Following>>>,
        reachable: Arc<Mutex<Vec<bool>>>,
    }

    impl Told {
        fn new() -> Self {
            let relay = FakeRelay::new();
            lock(&relay.far).insert("studio".into(), serving(&["a"]));
            relay.set(vec![machine("studio", "online")]);
            let watch = Arc::new(Watch::default());
            let following: Arc<Mutex<Option<Following>>> = Arc::default();
            let reachable: Arc<Mutex<Vec<bool>>> = Arc::default();
            let (asked, into) = (Arc::clone(&following), Arc::clone(&reachable));
            watch.emit_with(Arc::new(move |_| {
                let open = lock(&asked)
                    .as_ref()
                    .is_some_and(|following| following.machine("studio").is_some());
                lock(&into).push(open);
            }));
            let told = Told {
                from: 0,
                watch,
                relay,
                following,
                reachable,
            };
            told.start();
            told
        }

        /// Follows the machines anew, as the app does when it comes back.
        fn start(&self) {
            let watch = Arc::clone(&self.watch);
            let mut following = lock(&self.following);
            *following = None;
            *following = Some(telling(
                &self.relay,
                Arc::new(|_| {}),
                Arc::new(move |device, said| watch.heard(device, said)),
            ));
        }

        fn open(&self) -> bool {
            lock(&self.following)
                .as_ref()
                .is_some_and(|following| following.machine("studio").is_some())
        }

        /// Waits until the page is told to read again, `times` in all, and
        /// holds that the machine could be asked each time.
        fn reads_again(&self, times: usize) {
            until("the page is told to read again", || {
                lock(&self.reachable).len() >= times
            });
            assert_eq!(*lock(&self.reachable), vec![true; times]);
            let items = self.watch.since(self.from).unwrap();
            assert_eq!(items.len(), times);
            assert!(items.iter().all(|item| item.again == Some(Again::Missed)));
        }
    }

    #[test]
    fn every_fresh_connection_has_the_page_read_again_once_the_machine_can_be_asked() {
        let told = Told::new();
        until("the machine is open", || told.open());
        told.watch.follow("studio", "a", None);

        // The app came back after its connections were closed.
        told.start();
        told.reads_again(1);

        // The machine went offline and came back.
        told.relay.set(vec![machine("studio", "offline")]);
        until("the machine is let go", || !told.open());
        told.relay.set(vec![machine("studio", "online")]);
        told.reads_again(2);

        // Its connection dropped, and it could not send what came since.
        lock(&told.relay.ends).last().unwrap().hang_up();
        told.reads_again(3);
    }

    #[test]
    fn a_machine_that_fails_is_tried_again_and_try_now_asks_who_is_there() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), Box::new(|| Err("no answer".into())));
        relay.set(vec![machine("studio", "online")]);
        let (following, heard) = follow(&relay);
        until("the machine was tried", || relay.opens().len() == 1);
        until("the list says it is being reached", || {
            heard
                .last()
                .is_some_and(|list| list.machines[0].follows == Follows::Connecting)
        });
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        following.try_now();
        until("Try now opened it", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        assert!(*lock(&relay.looked) >= 1, "Try now asks who is there");
    }

    #[test]
    fn foreground_restarts_a_machine_retry_from_one_second() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), Box::new(|| Err("no answer".into())));
        relay.set(vec![machine("studio", "online")]);
        let (following, _) = follow(&relay);
        until("opening failed", || {
            matches!(
                lock(&following.inner.slots).get("studio"),
                Some(Slot::Waiting { .. })
            )
        });
        {
            let mut slots = lock(&following.inner.slots);
            let Some(Slot::Waiting { until, tries, .. }) = slots.get_mut("studio") else {
                panic!("waiting")
            };
            *until = Instant::now() + LONGEST_WAIT;
            *tries = 6;
        }
        following.foreground();
        until("a fresh retry failed", || {
            matches!(
                lock(&following.inner.slots).get("studio"),
                Some(Slot::Waiting { tries: 1, .. })
            )
        });
        assert_eq!(*lock(&relay.checked), 1);
        assert_eq!(*lock(&relay.reconnected), 0);
    }

    #[test]
    fn a_network_change_connects_again_and_tries_every_machine() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), Box::new(|| Err("no answer".into())));
        relay.set(vec![machine("studio", "online")]);
        let (following, heard) = follow(&relay);
        until("the machine was tried", || relay.opens().len() == 1);
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        following.network_changed();
        assert_eq!(*lock(&relay.reconnected), 1);
        until("the machine is opened on the new network", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
    }

    #[test]
    fn the_records_are_read_once_a_refresh_however_often_the_list_is_made() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        relay.set(vec![machine("studio", "online")]);
        let records = Arc::new(CountedRecords::default());
        let given = Arc::clone(&relay);
        let following = Following::start(
            move |changed| {
                *lock(&given.changed) = Some(changed);
                given
            },
            Arc::clone(&records) as Arc<dyn Records>,
            LastSynced::default(),
            "Pixel 9".into(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        );
        until("the records were refreshed", || {
            *lock(&records.refreshed) == 1
        });
        until("and read after", || *lock(&records.read) == 2);
        for _ in 0..20 {
            let _ = following.list();
        }
        relay.set(vec![machine("studio", "asleep")]);
        relay.set(vec![machine("studio", "online")]);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(*lock(&records.read), 2);
        following.try_now();
        until("Try now reads them again", || *lock(&records.read) == 3);
    }

    #[test]
    fn once_stopped_no_list_is_told() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        relay.set(vec![machine("studio", "online")]);
        let (following, heard) = follow(&relay);
        until("the machine told its sessions", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        following.stop();
        let told = lock(&heard.lists).len();
        relay.set(vec![machine("studio", "asleep")]);
        following.inner.reconcile();
        following.inner.publish();
        thread::sleep(Duration::from_millis(50));
        assert_eq!(lock(&heard.lists).len(), told);
    }

    #[test]
    fn waits_double_up_to_a_minute() {
        assert_eq!(wait_after(0), Duration::from_secs(1));
        assert_eq!(wait_after(3), Duration::from_secs(8));
        assert_eq!(wait_after(20), LONGEST_WAIT);
    }

    /// The rounds following takes in a second with nothing to do, once
    /// the wait of a machine that went away is over.
    fn rounds_while_away(relay: &FakeRelay) -> usize {
        relay.set(vec![machine("studio", "offline")]);
        thread::sleep(wait_after(0) + Duration::from_millis(500));
        let before = *lock(&relay.read);
        thread::sleep(Duration::from_secs(1));
        *lock(&relay.read) - before
    }

    #[test]
    fn a_machine_that_went_offline_while_waiting_to_be_tried_costs_nothing() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), Box::new(|| Err("no answer".into())));
        relay.set(vec![machine("studio", "online")]);
        let (_following, _heard) = follow(&relay);
        until("a failed open", || !relay.opens().is_empty());
        thread::sleep(Duration::from_millis(100));
        let rounds = rounds_while_away(&relay);
        assert!(rounds < 10, "{rounds} rounds");
    }

    #[test]
    fn a_computer_that_quit_costs_nothing_while_it_is_away() {
        let relay = FakeRelay::new();
        lock(&relay.far).insert("studio".into(), serving(&["a"]));
        relay.set(vec![machine("studio", "online")]);
        let (_following, heard) = follow(&relay);
        until("live rows", || {
            heard.last().is_some_and(|list| held_tokens(&list) == ["a"])
        });
        lock(&relay.ends)[0].hang_up();
        thread::sleep(Duration::from_millis(200));
        let rounds = rounds_while_away(&relay);
        assert!(rounds < 10, "{rounds} rounds");
    }
}
