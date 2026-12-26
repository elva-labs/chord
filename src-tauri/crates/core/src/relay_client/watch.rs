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
use std::sync::{
    mpsc::{self, SyncSender},
    Arc, Mutex,
};
use std::time::Duration;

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
    list: List,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Default)]
struct Feed {
    list: Option<List>,
    changed: bool,
    online: bool,
    update: Option<&'static str>,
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
                    held.changed = true;
                    if let Some(list) = &mut held.list {
                        if list.apply(event, payload).is_err() {
                            held.list = None;
                            held.online = false;
                            let _ = closed.send(Signal::Closed);
                        }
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
                let opened = client.open_within(device, wait).and_then(|stream| {
                    if ended.try_iter().any(|s| s == Signal::Stop) {
                        (stream.end)();
                        return Ok(false);
                    }
                    connection.reopen_carried(stream);
                    Self::greet(&connection, &feed, &client, device, wait)
                });
                if let Err(error) = &opened {
                    match refused(error) {
                        Some((_, Behind::App)) => lock(&feed).update = Some("app_update"),
                        Some(_) => lock(&feed).update = Some("update"),
                        None => {}
                    }
                }
                if !matches!(opened, Ok(true)) {
                    connection.close();
                    let _ = wake.try_send(());
                    if opened.is_ok() || lock(&feed).update.is_some() {
                        break;
                    }
                    let (pause, next) = follow::retry(tries, wait);
                    let until = std::time::Instant::now() + pause;
                    while let Ok(stop) = ended
                        .recv_timeout(until.saturating_duration_since(std::time::Instant::now()))
                    {
                        if stop == Signal::Stop {
                            return;
                        }
                    }
                    tries += 1;
                    wait = next;
                    continue;
                }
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
                    held.changed = false;
                }
            },
            |answer, _| {
                let mut held = lock(feed);
                if held.changed {
                    return false;
                }
                held.list = serde_json::from_value(answer).ok();
                held.list.is_some()
            },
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
    fn replace(&mut self, machines: Machines, known: bool) -> Option<Value> {
        if self.known == known && self.machines == machines {
            return None;
        }
        let mut changed = Vec::new();
        for (device, machine) in &machines {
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
        self.machines = machines;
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

fn state(state: &str, support: bool) -> &str {
    match state {
        "online" if !support => "update",
        "looking" => "connecting",
        other => other,
    }
}

fn reconcile(
    client: &RelayClient,
    owner: Id,
    machines: &mut Machines,
    watches: &mut HashMap<Id, Watch>,
    wake: &Wake,
    active: bool,
) -> bool {
    let Some(listed) = client.computers(owner) else {
        watches.clear();
        return false;
    };
    let heard = client.heard();
    let connected = active && client.standing() == Standing::Connected;
    machines.retain(|d, _| listed.iter().any(|m| m.device.to_string() == *d));
    watches.retain(|d, _| listed.iter().any(|m| m.device == *d));
    for row in client.rows(&listed) {
        let Ok(device) = row.device.parse::<Id>() else {
            continue;
        };
        let previous = machines.get(&row.device);
        let mut list = previous.map(|m| m.list.clone()).unwrap_or_default();
        let mut last_seen = row.last_seen.max(previous.map_or(0, |m| m.last_seen));
        let mut status = state(row.state, heard.get(&device).is_some_and(|h| h.watch_held));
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
            list = List::default();
        }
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
    true
}

/// One publisher for the main window. Relay callbacks only wake its thread.
#[derive(Default)]
pub struct Lists {
    published: Mutex<Published>,
    wake: std::sync::OnceLock<Wake>,
    active: std::sync::atomic::AtomicBool,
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
        std::thread::spawn(move || {
            use crate::account_here::Standing as Account;
            let mut owner = None;
            let mut watches = HashMap::new();
            let mut machines = Machines::new();
            loop {
                {
                    let Some(lists) = this.upgrade() else { return };
                    let Ok(account) = core.account() else { return };
                    let active = lists.active.load(std::sync::atomic::Ordering::Acquire);
                    let known = if let Some(id) = account.signed_in_id() {
                        if owner != Some(id) {
                            watches.clear();
                            machines = read(&path, id);
                            owner = Some(id);
                        }
                        reconcile(&client, id, &mut machines, &mut watches, &tx, active)
                    } else if matches!(account.standing(), Account::SignedOut) {
                        watches.clear();
                        machines.clear();
                        owner = None;
                        let _ = std::fs::remove_file(&path);
                        true
                    } else {
                        false
                    };
                    let change = lock(&lists.published).replace(machines.clone(), known);
                    if let Some(change) = change {
                        if let Some(id) = owner {
                            if save(&path, id, &machines).is_err() {
                                eprintln!("could not save the machine lists");
                            }
                        }
                        emit(change);
                    };
                }
                if rx.recv().is_err() {
                    return;
                }
            }
        });
    }
}

#[cfg(all(test, unix))]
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
            .replace(Machines::new(), true)
            .unwrap();
        assert_eq!(change["known"], true);
        assert_eq!(lists.snapshot()["known"], true);
        assert!(lock(&lists.published)
            .replace(Machines::new(), true)
            .is_none());
    }

    #[test]
    fn old_hosts_never_receive_a_watch_hello() {
        assert_eq!(state("online", false), "update");
        assert_eq!(state("app_update", false), "app_update");
        assert_eq!(state("closed", false), "closed");
        assert_eq!(state("online", true), "online");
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
