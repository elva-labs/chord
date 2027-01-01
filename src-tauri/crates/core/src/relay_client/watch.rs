//! A window follows each verified computer through its existing relay.
//! A watch has its own sealed stream so that opening a project can replay
//! the regular client's conversation and terminal history independently.
use super::{RelayClient, Standing, HOST_SLEEPING, RANGE};
use crate::account_crypto::wire::Id;
use crate::client::{Connection, CLOSED};
use crate::sessions_held::{Changes, HeldProject, HeldRow, PROJECTS_HELD, SESSIONS_HELD};
use crate::Core;
use chord_link::protocol::{can, refused, Behind, FRAME_REPAIR, WATCH_HELD};
use chord_link::relay_client::follow;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{
    mpsc::{self, SyncSender},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

const LIMIT: u64 = 8 << 20;
type Wake = SyncSender<()>;
type Machines = BTreeMap<String, Machine>;

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct List {
    rows: Vec<HeldRow>,
    projects: Vec<HeldProject>,
}

impl List {
    fn apply(&mut self, event: &str, payload: Value) -> Result<(), serde_json::Error> {
        if event == PROJECTS_HELD {
            self.projects = serde_json::from_value(payload)?;
        } else {
            let changes: Changes = serde_json::from_value(payload)?;
            self.rows.retain(|row| !changes.gone.contains(&row.token));
            for row in changes.rows {
                if let Some(old) = self.rows.iter_mut().find(|r| r.token == row.token) {
                    *old = row
                } else {
                    self.rows.push(row)
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Machine {
    device: String,
    machine: Option<String>,
    name: Option<String>,
    platform: String,
    state: String,
    last_seen: u64,
    #[serde(flatten)]
    list: Arc<List>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Default)]
struct Feed {
    list: Option<Arc<List>>,
    pending: Vec<(String, Value)>,
    online: bool,
    update: Option<&'static str>,
}

impl Feed {
    fn change(&mut self, event: &str, payload: Value) -> Result<(), serde_json::Error> {
        if let Some(list) = &mut self.list {
            return Arc::make_mut(list).apply(event, payload);
        }
        self.pending.push((event.to_owned(), payload));
        Ok(())
    }

    fn accept(&mut self, answer: Value) -> Result<(), serde_json::Error> {
        let mut list: List = serde_json::from_value(answer)?;
        for (event, payload) in self.pending.drain(..) {
            list.apply(&event, payload)?;
        }
        self.list = Some(Arc::new(list));
        Ok(())
    }
}

#[derive(PartialEq)]
enum Signal {
    Stop,
    Closed,
}

struct Watch {
    feed: Arc<Mutex<Feed>>,
    connection: Arc<Connection>,
    stop: mpsc::Sender<Signal>,
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(Signal::Stop);
        self.connection.close();
    }
}

impl Watch {
    fn start(client: RelayClient, device: Id, wake: Wake) -> Self {
        let feed = Arc::new(Mutex::new(Feed::default()));
        let heard = feed.clone();
        let relay = client.clone();
        let signal = wake.clone();
        let (stop, ended) = mpsc::channel();
        let closed = stop.clone();
        let connection = Connection::unopened(Box::new(move |event, payload| {
            match event {
                HOST_SLEEPING => {
                    relay.slept(&device);
                }
                CLOSED => {
                    lock(&heard).online = false;
                    let _ = closed.send(Signal::Closed);
                }
                SESSIONS_HELD | PROJECTS_HELD => {
                    let mut held = lock(&heard);
                    if held.change(event, payload).is_err() {
                        held.list = None;
                        held.online = false;
                        let _ = closed.send(Signal::Closed);
                    }
                }
                _ => return,
            }
            let _ = signal.try_send(());
        }));
        let result = Self {
            feed: feed.clone(),
            connection: connection.clone(),
            stop,
        };
        std::thread::spawn(move || {
            let mut tries = 0;
            let mut wait = follow::STAGE_WAIT;
            loop {
                if ended.try_iter().any(|s| s == Signal::Stop) {
                    break;
                }
                let attempt = client.follow_attempt(device);
                let opened = client.open_within(device, wait).and_then(|stream| {
                    if ended.try_iter().any(|s| s == Signal::Stop) {
                        (stream.end)();
                        return Ok(false);
                    }
                    connection.reopen_carried(stream);
                    let result = Self::greet(&connection, &feed, &client, device, wait);
                    match &result {
                        Ok(true) => attempt.succeeded(),
                        Err(error) => attempt.failed(error),
                        _ => {}
                    }
                    result
                });
                if let Err(error) = &opened {
                    match refused(error) {
                        Some((_, Behind::App)) => lock(&feed).update = Some("app_update"),
                        Some(_) => lock(&feed).update = Some("update"),
                        None => {}
                    }
                }
                if matches!(opened, Ok(true)) {
                    let mut held = lock(&feed);
                    held.online = connection.is_alive();
                    drop(held);
                    let _ = wake.try_send(());
                    while connection.is_alive() {
                        if ended.recv() != Ok(Signal::Closed) {
                            connection.close();
                            return;
                        }
                        if lock(&feed).list.is_none() {
                            connection.close();
                        }
                    }
                    tries = 0;
                    wait = follow::STAGE_WAIT;
                }
                connection.close();
                let _ = wake.try_send(());
                if matches!(opened, Ok(false)) || lock(&feed).update.is_some() {
                    break;
                }
                let (pause, next) = follow::retry(tries, wait);
                let until = std::time::Instant::now() + pause;
                while let Ok(stop) =
                    ended.recv_timeout(until.saturating_duration_since(std::time::Instant::now()))
                {
                    if stop == Signal::Stop {
                        return;
                    }
                }
                tries += 1;
                wait = next;
            }
        });
        result
    }

    fn greet(
        connection: &Connection,
        feed: &Mutex<Feed>,
        client: &RelayClient,
        device: Id,
        wait: Duration,
    ) -> Result<bool, String> {
        let previous = connection.instance();
        let hello = json!({
            "watchHeld":true,
            "can":[FRAME_REPAIR],
            "protocol":[RANGE.oldest,RANGE.newest]
        });
        let answer = connection
            .hello(hello, wait)
            .inspect_err(|_| lock(feed).list = None)?;
        if !can(&answer, WATCH_HELD) {
            lock(feed).update = Some("update");
            return Ok(false);
        }
        if let Some(machine) = answer["machine"].as_str() {
            client.machines().learn(machine, device);
        }
        let replay = follow::replayed(previous.as_deref(), &answer) && lock(feed).list.is_some();
        follow::catch_up(
            connection,
            replay,
            wait,
            json!({"watchHeld":true}),
            |ping| {
                if !ping {
                    let mut held = lock(feed);
                    held.list = None;
                    held.pending.clear();
                }
            },
            |answer, _| lock(feed).accept(answer).is_ok(),
        )?;
        Ok(true)
    }
}

#[derive(Default)]
struct Published {
    known: bool,
    seq: u64,
    machines: Machines,
}

impl Published {
    fn replace(&mut self, machines: &Machines, known: bool) -> Option<Value> {
        if self.known == known && &self.machines == machines {
            return None;
        }
        let mut changed = Vec::new();
        for (device, machine) in machines {
            let old = self.machines.get(device);
            if old == Some(machine) {
                continue;
            }
            let mut item = json!(machine);
            if let Some(old) = old {
                let delta = Changes::between(&old.list.rows, &machine.list.rows);
                item["rows"] = json!(delta.rows);
                item["gone"] = json!(delta.gone);
            }
            changed.push(item);
        }
        let removed: Vec<_> = self
            .machines
            .keys()
            .filter(|d| !machines.contains_key(*d))
            .cloned()
            .collect();
        self.known = known;
        self.machines.clone_from(machines);
        self.seq += 1;
        Some(json!({"seq":self.seq,"known":known,"machines":changed,"removed":removed}))
    }
}

fn read(path: &Path, owner: Id) -> Machines {
    let load = || {
        use std::io::Read;
        let file = std::fs::File::open(path).ok()?;
        if file.metadata().ok()?.len() > LIMIT {
            return None;
        }
        let (account, mut machines): (Id, Machines) =
            serde_json::from_reader(file.take(LIMIT)).ok()?;
        if account != owner {
            return None;
        }
        for machine in machines.values_mut() {
            if machine.state != "closed" {
                machine.state = "offline".into();
            }
        }
        Some(machines)
    };
    load().unwrap_or_default()
}

fn save(path: &Path, owner: Id, machines: &Machines) -> std::io::Result<()> {
    use std::io::Write;
    let data = serde_json::to_vec(&(owner, machines))?;
    if data.len() as u64 > LIMIT || machines.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    }
    let dir = path.parent().expect("cache directory");
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&data)?;
    file.persist(path)?;
    Ok(())
}

#[derive(Default)]
struct Membership {
    known: bool,
    dropped: bool,
}

fn reconcile(
    client: &RelayClient,
    owner: Id,
    machines: &mut Machines,
    watches: &mut HashMap<Id, Watch>,
    wake: &Wake,
    active: bool,
) -> Membership {
    let Some(listed) = client.computers(owner) else {
        watches.clear();
        for machine in machines.values_mut() {
            if matches!(machine.state.as_str(), "online" | "connecting") {
                machine.state = "offline".into();
            }
        }
        return Membership::default();
    };
    let connected = active && client.standing() == Standing::Connected;
    let count = machines.len();
    machines.retain(|d, _| listed.iter().any(|m| m.device.to_string() == *d));
    let mut dropped = machines.len() != count;
    watches.retain(|d, _| listed.iter().any(|m| m.device == *d));
    for row in client.watch_rows(&listed) {
        let Ok(device) = row.device.parse::<Id>() else {
            continue;
        };
        let previous = machines.get(&row.device);
        let mut list = previous.map(|m| m.list.clone()).unwrap_or_default();
        let mut last_seen = row.last_seen.max(previous.map_or(0, |m| m.last_seen));
        let mut status = if row.state == "looking" {
            "connecting"
        } else {
            row.state
        };
        if !connected && matches!(status, "online" | "connecting") {
            status = "offline"
        }
        if status == "online" {
            let watch = watches
                .entry(device)
                .or_insert_with(|| Watch::start(client.clone(), device, wake.clone()));
            let feed = lock(&watch.feed);
            if let Some(update) = feed.update {
                status = update
            } else if feed.online {
                if let Some(rows) = &feed.list {
                    list = rows.clone();
                }
            } else {
                status = "connecting"
            }
        } else {
            watches.remove(&device);
        }
        if status != "online" && previous.is_some_and(|m| m.state == "online") {
            last_seen = last_seen.max(chord_link::account_signin::now());
        }
        if matches!(status, "closed" | "update" | "app_update") {
            list = Arc::default();
        }
        dropped |= list.rows.is_empty()
            && list.projects.is_empty()
            && previous.is_some_and(|m| !m.list.rows.is_empty() || !m.list.projects.is_empty());
        machines.insert(
            row.device.clone(),
            Machine {
                device: row.device,
                machine: row.machine,
                name: row.name,
                platform: row.platform,
                state: status.to_owned(),
                last_seen,
                list,
            },
        );
    }
    Membership {
        known: true,
        dropped,
    }
}

#[derive(Default)]
struct Cache {
    owner: Option<Id>,
    machines: Machines,
    watches: HashMap<Id, Watch>,
    due: Option<Instant>,
}

impl Cache {
    fn clear(&mut self, path: &Path) {
        *self = Self::default();
        if let Err(error) = std::fs::remove_file(path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("could not clear the machine lists: {error}");
            }
        }
    }

    fn changed(&mut self, now: Instant) {
        self.due.get_or_insert(now + Duration::from_secs(3));
    }

    fn flush(&mut self, path: &Path, now: Instant, force: bool) {
        let Some(id) = self.owner else { return };
        if self.due.is_some_and(|due| force || due <= now) {
            self.due = None;
            if save(path, id, &self.machines).is_err() {
                eprintln!("could not save the machine lists");
            }
        }
    }
}

/// One publisher for the main window. Relay callbacks only wake its thread.
#[derive(Default)]
pub struct Lists {
    published: Mutex<Published>,
    wake: std::sync::OnceLock<Wake>,
    active: AtomicBool,
    stopping: AtomicBool,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for Lists {
    fn drop(&mut self) {
        self.changed();
    }
}

impl Lists {
    pub fn snapshot(&self) -> Value {
        let published = lock(&self.published);
        json!({"seq":published.seq,"known":published.known,"machines":published.machines.values().collect::<Vec<_>>()})
    }
    pub fn changed(&self) {
        if let Some(tx) = self.wake.get() {
            let _ = tx.try_send(());
        }
    }
    pub fn window(&self, open: bool) {
        self.active
            .store(open, std::sync::atomic::Ordering::Release);
        self.changed();
    }

    /// Wait for the last pending lists to reach disk before process exit.
    pub fn quit(&self) {
        self.stopping.store(true, Ordering::Release);
        self.changed();
        if let Some(worker) = lock(&self.worker).take() {
            let _ = worker.join();
        }
    }

    pub fn start(
        self: &Arc<Self>,
        core: Arc<Core>,
        client: RelayClient,
        path: PathBuf,
        emit: impl Fn(Value) + Send + 'static,
    ) {
        let (tx, rx) = mpsc::sync_channel(1);
        if self.wake.set(tx.clone()).is_err() {
            return;
        }
        let this = Arc::downgrade(self);
        *lock(&self.worker) = Some(std::thread::spawn(move || {
            use crate::account_here::Standing as Account;
            let Ok(account) = core.account() else { return };
            if let Ok(sign_in) = account.sign_in_client() {
                let signal = tx.clone();
                sign_in.store().on_session_change(move || {
                    let _ = signal.try_send(());
                });
            }
            let mut cache = Cache::default();
            while let Some(lists) = this.upgrade() {
                let stopping = lists.stopping.load(Ordering::Acquire);
                let mut membership = Membership::default();
                let standing = account.standing();
                if let Some(id) = account.signed_in_id() {
                    if cache.owner != Some(id) {
                        if cache.owner.is_some() {
                            cache.clear(&path);
                        }
                        cache.machines = read(&path, id);
                        cache.owner = Some(id);
                    }
                    let active = lists.active.load(Ordering::Acquire);
                    membership = reconcile(
                        &client,
                        id,
                        &mut cache.machines,
                        &mut cache.watches,
                        &tx,
                        active,
                    );
                } else if matches!(standing, Account::SignedOut | Account::SignedIn) {
                    // A known account can retain its keys after its tokens are revoked.
                    cache.clear(&path);
                    membership.known = true;
                }
                let Membership { known, dropped } = membership;
                let change = lock(&lists.published).replace(&cache.machines, known);
                if cache.owner.is_some() && (change.is_some() || dropped) {
                    cache.changed(Instant::now());
                }
                if let Some(change) = change {
                    emit(change);
                }
                drop(lists);
                if stopping {
                    break;
                }
                cache.flush(&path, Instant::now(), dropped);
                if let Some(due) = cache.due {
                    if matches!(
                        rx.recv_timeout(due.saturating_duration_since(Instant::now())),
                        Err(mpsc::RecvTimeoutError::Disconnected)
                    ) {
                        break;
                    }
                } else if rx.recv().is_err() {
                    break;
                }
            }
            cache.flush(&path, Instant::now(), true);
        }));
    }
}

#[cfg(test)]
pub(super) fn observing(client: &RelayClient, owner: Id) -> impl Fn() -> Value + '_ {
    let (wake, _rx) = mpsc::sync_channel(1);
    let mut machines = Machines::new();
    let mut watches = HashMap::new();
    let read = Mutex::new(move || {
        reconcile(client, owner, &mut machines, &mut watches, &wake, true);
        json!(machines)
    });
    move || lock(&read)()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay_host::test_support::id;
    #[test]
    fn an_authoritative_empty_list_is_published_even_without_row_changes() {
        let lists = Lists::default();
        assert_eq!(lists.snapshot()["known"], false);
        let change = lock(&lists.published)
            .replace(&Machines::new(), true)
            .unwrap();
        assert_eq!(change["known"], true);
        assert_eq!(lists.snapshot()["known"], true);
        assert!(lock(&lists.published)
            .replace(&Machines::new(), true)
            .is_none());
    }

    #[test]
    fn changes_during_a_read_apply_in_order_over_the_answer() {
        let mut feed = Feed::default();
        let row =
            |title: &str| json!({"project":"/work","token":"a","harness":"codex","title":title});
        feed.change(SESSIONS_HELD, json!({"rows":[row("first")],"gone":[]}))
            .unwrap();
        feed.change(SESSIONS_HELD, json!({"rows":[],"gone":["a","b"]}))
            .unwrap();
        feed.change(PROJECTS_HELD, json!([])).unwrap();
        feed.change(SESSIONS_HELD, json!({"rows":[row("last")],"gone":[]}))
            .unwrap();
        let mut other = row("other");
        other["token"] = json!("b");
        feed.accept(json!({"rows":[row("old"),other],"projects":[{"path":"/empty","name":"empty","inactive":true,"identity":null}]})).unwrap();
        let list = feed.list.unwrap();
        assert_eq!(list.rows.len(), 1);
        assert_eq!(json!(list.rows[0])["title"], "last");
        assert!(list.projects.is_empty());
    }

    #[test]
    fn unfamiliar_waits_still_need_the_user_in_snapshots_and_changes() {
        let row = json!({"project":"/work","token":"a","harness":"codex","waits":"future"});
        let mut list: List = serde_json::from_value(json!({"rows":[row],"projects":[]})).unwrap();
        assert_eq!(json!(list.rows[0])["waits"], "unknown");
        list.rows.clear();
        list.apply(SESSIONS_HELD, json!({"rows":[row],"gone":[]}))
            .unwrap();
        assert_eq!(json!(list.rows[0])["waits"], "unknown");
    }

    #[test]
    fn losing_the_session_stops_watches_and_cancels_pending_saves() {
        let scratch = crate::scratch::Scratch::new("held-revoked");
        let path = scratch.path().join("lists.json");
        let mut cache = Cache {
            owner: Some(id(1)),
            ..Cache::default()
        };
        let (stop, ended) = mpsc::channel();
        cache.watches.insert(
            id(2),
            Watch {
                feed: Arc::default(),
                connection: Connection::unopened(Box::new(|_, _| {})),
                stop,
            },
        );
        cache.machines.insert(
            "desk".into(),
            serde_json::from_value(json!({
                "device":"desk","platform":"linux","state":"online","lastSeen":1,
                "rows":[{"project":"/work","token":"a","harness":"codex"}],"projects":[]
            }))
            .unwrap(),
        );
        save(&path, id(1), &cache.machines).unwrap();
        assert!(path.exists());
        cache.changed(Instant::now());
        cache.clear(&path);
        assert!(matches!(ended.try_recv(), Ok(Signal::Stop)));
        assert!(cache.machines.is_empty() && cache.owner.is_none() && cache.due.is_none());
        assert!(!path.exists());
        cache.flush(&path, Instant::now(), true);
        assert!(!path.exists());
    }

    #[test]
    fn writes_share_a_deadline_and_flush_on_drop_and_exit() {
        let scratch = crate::scratch::Scratch::new("held-writes");
        let path = scratch.path().join("lists.json");
        let owner = id(1);
        let mut cache = Cache {
            owner: Some(owner),
            ..Cache::default()
        };
        let start = Instant::now();
        for i in 0..=3 {
            let now = start + Duration::from_secs(i);
            cache.machines.insert(
                "desk".into(),
                serde_json::from_value(json!({
                    "device":"desk","platform":"linux","state":"online","lastSeen":i,
                    "rows":[{"project":"/work","token":"a","harness":"codex"}],"projects":[]
                }))
                .unwrap(),
            );
            cache.changed(now);
            cache.flush(&path, now, false);
            assert_eq!(path.exists(), i == 3);
        }
        assert_eq!(read(&path, owner)["desk"].last_seen, 3);
        let now = start + Duration::from_secs(4);
        let saved = std::mem::take(&mut cache.machines);
        cache.changed(now);
        cache.flush(&path, now, true);
        assert!(!path.exists());
        assert!(cache.due.is_none());
        cache.machines = saved;
        cache.changed(now);
        cache.flush(&path, now, true);
        assert_eq!(read(&path, owner)["desk"].last_seen, 3);
        assert!(cache.due.is_none());
    }

    #[test]
    fn kept_lists_are_private_bounded_and_account_scoped() {
        let scratch = crate::scratch::Scratch::new("held-cache");
        let path = scratch.path().join("lists.json");
        let mut machines = Machines::new();
        machines.insert(
            "desk".into(),
            Machine {
                device: "desk".into(),
                machine: None,
                name: Some("desk".into()),
                platform: "linux".into(),
                state: "online".into(),
                last_seen: 22,
                list: serde_json::from_value(json!({
                    "rows":[{"project":"/work","token":"a","harness":"codex"}],
                    "projects":[{"path":"/empty","name":"empty","inactive":true,"identity":null}]
                }))
                .unwrap(),
            },
        );
        save(&path, id(1), &machines).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        let restored = read(&path, id(1));
        assert_eq!(restored["desk"].state, "offline");
        assert_eq!(restored["desk"].list.rows[0].token, "a");
        assert_eq!(restored["desk"].list.projects[0].name, "empty");
        assert!(read(&path, id(2)).is_empty());
        machines.get_mut("desk").unwrap().name = Some("x".repeat(LIMIT as usize));
        save(&path, id(1), &machines).unwrap();
        assert!(!path.exists());
    }
}
