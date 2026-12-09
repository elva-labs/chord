//! Projects on other machines.
//!
//! A path that starts with `ssh://host` belongs to a core on `host`, reached
//! over ssh running the daemon there; so does a pty id that starts the same
//! way. The window never learns the difference: every command routes by its
//! path or id, results and events come back with the host put back on, and
//! a connection opens the first time a host is named.
//!
//! A connection that goes away is opened again by itself: at once, then
//! after a wait that grows to [`LONGEST_WAIT`], and at once again when the
//! system wakes, the network changes or the user asks. While the machine is
//! on no network at all, nothing is tried until it is on one. The daemon
//! there keeps its sessions meanwhile, and the hello of the new opening
//! names where this end was: the daemon sends what was missed, or, where
//! it no longer can, says what still runs so the window can read each
//! session again. The window hears each step as `remote_state`. A host the
//! user disconnects from is not tried again until they connect.

use std::collections::{BTreeSet, HashMap};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chord_core::client::{Connection, OnReset, Peer, CLOSED};
use chord_core::env;
use chord_core::protocol::{self, PROTOCOL, PROTOCOL_OLDEST};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::ssh;

pub const SCHEME: &str = "ssh://";

/// The daemon stopped a session or closed a terminal for being idle with
/// nobody attached: `{ id, kind, limit }`.
const IDLE_STOPPED: &str = "idle_stopped";

/// Where a host's connection stands: `{ host, state, … }`, `state` one of
/// `connected`, `reconnecting` or `disconnected`.
///
/// - `reconnecting`: `kept`, whether the sessions there go on without the
///   connection; `tries`, the tries that failed so far; `trying`, a try is
///   under way; `nextIn`, the milliseconds to the next one, or null;
///   `offline`, this machine is on no network; `reason`, the last failure.
/// - `connected`, after a connection was lost: `resumed`, whether the
///   daemon sent everything missed; where it did not, `sessions`, what runs
///   there (`integrated`, each `{ id, sessionId }`, and `stopped`, those the
///   idle limit stopped, each `{ id, kind, limit }`); `ended`, the ptys
///   shown here that are gone. Ids carry the host.
pub const REMOTE_STATE: &str = "remote_state";

/// The longest wait between tries.
pub const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How often a wait looks at the network.
const NETWORK_LOOK: Duration = Duration::from_secs(1);

/// How long the first exchange may take: ssh connecting, the daemon
/// starting, one answer. Past this the machine or the daemon is not there.
const HELLO: Duration = Duration::from_secs(30);

/// Where a path or a pty id points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Local(String),
    /// `rest` is the path on the host, or the pty id there.
    Remote {
        host: String,
        rest: String,
    },
}

pub fn route(value: &str) -> Route {
    let Some(after) = value.strip_prefix(SCHEME) else {
        return Route::Local(value.to_string());
    };
    let end = after.find(['/', '#']).unwrap_or(after.len());
    let host = after[..end].to_string();
    let tail = &after[end..];
    let rest = tail.strip_prefix('#').unwrap_or(tail).to_string();
    Route::Remote { host, rest }
}

/// A path on the host, as the window sees it.
pub fn with_host(host: &str, path: &str) -> String {
    format!("{SCHEME}{host}{path}")
}

/// A pty id on the host, as the window sees it.
pub fn with_host_id(host: &str, id: &str) -> String {
    format!("{SCHEME}{host}#{id}")
}

fn put_back(payload: &mut Value, key: &str, qualify: impl Fn(&str) -> String) {
    if let Some(text) = payload.get(key).and_then(Value::as_str) {
        let qualified = qualify(text);
        payload[key] = Value::String(qualified);
    }
}

/// An integrated session's snapshot from a remote core, with the host put
/// back on the paths its requests name, as on the events they were.
pub fn snapshot_homeward(host: &str, mut snapshot: Value) -> Value {
    if let Some(requests) = snapshot.get_mut("requests").and_then(Value::as_array_mut) {
        for request in requests {
            *request = homeward(
                host,
                chord_core::integrated::INTEGRATED_EVENT,
                request.take(),
            );
        }
    }
    snapshot
}

/// A conversation's history from a remote core, with the host put back on
/// the paths its events name, as on the events of a live session.
pub fn history_homeward(host: &str, mut history: Value) -> Value {
    if let Some(items) = history.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            if let Some(event) = item.get_mut("event") {
                *event = homeward(host, chord_core::integrated::INTEGRATED_EVENT, event.take());
            }
        }
    }
    history
}

/// What names files from a remote core, a preview of putting files back or
/// what going back put back, with the host put back on each.
pub fn files_homeward(host: &str, mut payload: Value) -> Value {
    if let Some(files) = payload.get_mut("files").and_then(Value::as_array_mut) {
        for file in files.iter_mut() {
            if let Some(path) = file.as_str() {
                *file = Value::String(with_host(host, path));
            }
        }
    }
    payload
}

/// What going back came to on a remote core, with the host put back on the
/// session that goes on and the files put back.
pub fn went_back_homeward(host: &str, went: Value) -> Value {
    let mut went = files_homeward(host, went);
    put_back(&mut went, "id", |id| with_host_id(host, id));
    went
}

/// An event from a remote core, with the host put back on whatever names
/// a pty or a path.
pub fn homeward(host: &str, event: &str, mut payload: Value) -> Value {
    match event {
        chord_core::pty::SESSION_ENDED => put_back(&mut payload, "id", |id| with_host_id(host, id)),
        chord_core::SESSION_IDENTIFIED => {
            put_back(&mut payload, "ptyId", |id| with_host_id(host, id))
        }
        chord_core::integrated::INTEGRATED_EVENT => {
            put_back(&mut payload, "id", |id| with_host_id(host, id));
            put_back(&mut payload, "path", |path| with_host(host, path));
            if payload["type"] == "rewound" {
                payload = files_homeward(host, payload);
            }
            if let Some(changes) = payload.get_mut("changes").and_then(Value::as_array_mut) {
                for change in changes {
                    put_back(change, "path", |path| with_host(host, path));
                    put_back(change, "to", |path| with_host(host, path));
                }
            }
        }
        chord_core::watch::GIT_CHANGED => {
            if let Some(root) = payload.as_str() {
                return Value::String(with_host(host, root));
            }
        }
        chord_core::watch::SHOWN_CHANGED => {
            if let Some(files) = payload.as_array() {
                return Value::Array(
                    files
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|file| Value::String(with_host(host, file)))
                        .collect(),
                );
            }
        }
        chord_core::show::SHOW_REQUEST => {
            put_back(&mut payload, "path", |path| with_host(host, path));
            put_back(&mut payload, "cwd", |path| with_host(host, path));
        }
        chord_core::show::TERMINAL_REQUEST
        | chord_core::show::NOTIFY_REQUEST
        | chord_core::show::NAME_REQUEST
        | chord_core::show::CONDUCT_REQUEST
        | chord_core::show::CONDUCT_CANCEL
        | chord_core::show::BROWSER_REQUEST
        | chord_core::show::SETTINGS_REQUEST => {
            put_back(&mut payload, "cwd", |path| with_host(host, path));
        }
        chord_core::show::DIFF_REQUEST => {
            put_back(&mut payload, "path", |path| with_host(host, path));
            put_back(&mut payload, "cwd", |path| with_host(host, path));
        }
        chord_core::show::PRESENT_REQUEST => {
            if let Some(files) = payload.get_mut("files").and_then(Value::as_array_mut) {
                for file in files.iter_mut() {
                    if let Some(path) = file.as_str() {
                        *file = Value::String(with_host(host, path));
                    }
                }
            }
            put_back(&mut payload, "cwd", |path| with_host(host, path));
        }
        chord_core::plugins::PLUGIN_SECTION
        | chord_core::plugins::PLUGIN_VIEW
        | chord_core::plugins::PLUGIN_VIEW_DATA
        | chord_core::plugins::PLUGIN_MARK
        | chord_core::plugins::PLUGIN_OPEN_URL
        | chord_core::plugins::PLUGIN_START
        | chord_core::plugins::PLUGIN_SEND
        | chord_core::plugins::PLUGIN_NOTIFY
        | chord_core::plugins::PLUGIN_PALETTE => {
            put_back(&mut payload, "project", |path| with_host(host, path));
        }
        chord_core::session_store::SESSION_STORE_CHANGED => {
            if let Some(data) = payload.get_mut("data") {
                *data = session_store_data_homeward(host, data.take());
            }
            payload["host"] = Value::String(host.to_string());
        }
        IDLE_STOPPED => put_back(&mut payload, "id", |id| with_host_id(host, id)),
        chord_core::goals::GOAL_CHANGED | chord_core::goals::GOAL_CLEARED => {
            payload["host"] = Value::String(host.to_string());
        }
        _ => {}
    }
    payload
}

/// A project described by a remote core, with the host put back on its paths.
pub fn project_homeward(host: &str, mut project: Value) -> Value {
    put_back(&mut project, "path", |path| with_host(host, path));
    put_back(&mut project, "repository", |path| with_host(host, path));
    project
}

fn strip_host(host: &str, path: &str) -> Option<String> {
    match route(path) {
        Route::Remote { host: h, rest } if h == host => Some(rest),
        Route::Local(rest) => Some(rest),
        Route::Remote { .. } => None,
    }
}

/// Session store data returned from a remote core, with `ssh://{host}` put back
/// on project paths in `mine`, `tombstones` and `tokens`.
pub fn session_store_data_homeward(host: &str, mut data: Value) -> Value {
    if let Some(mine) = data.get_mut("mine").and_then(Value::as_object_mut) {
        let mut qualified = serde_json::Map::with_capacity(mine.len());
        for (project, ids) in std::mem::take(mine) {
            qualified.insert(with_host(host, &project), ids);
        }
        *mine = qualified;
    }
    if let Some(tombstones) = data.get_mut("tombstones").and_then(Value::as_object_mut) {
        let mut qualified = serde_json::Map::with_capacity(tombstones.len());
        for (project, ids) in std::mem::take(tombstones) {
            qualified.insert(with_host(host, &project), ids);
        }
        *tombstones = qualified;
    }
    if let Some(tokens) = data.get_mut("tokens").and_then(Value::as_object_mut) {
        for entry in tokens.values_mut() {
            put_back(entry, "project", |path| with_host(host, path));
        }
    }
    data
}

/// A `Stored` session store answer from a remote core, with project paths qualified.
pub fn session_store_stored_homeward(host: &str, mut stored: Value) -> Value {
    if let Some(data) = stored.get_mut("data") {
        *data = session_store_data_homeward(host, data.take());
    }
    stored
}

fn session_store_entry_homeward(host: &str, mut entry: Value) -> Value {
    for field in ["projects", "tombstonedIn"] {
        if let Some(list) = entry.get_mut(field).and_then(Value::as_array_mut) {
            for project in list.iter_mut() {
                if let Some(path) = project.as_str() {
                    *project = Value::String(with_host(host, path));
                }
            }
        }
    }
    if let Some(token) = entry.get_mut("token") {
        put_back(token, "project", |path| with_host(host, path));
    }
    entry
}

/// An `UpdateOutcome` answer from a remote core, with project paths qualified
/// in `data`, `entry` and `entries`.
pub fn session_store_update_outcome_homeward(host: &str, mut outcome: Value) -> Value {
    if let Some(data) = outcome.get_mut("data") {
        if !data.is_null() {
            *data = session_store_data_homeward(host, data.take());
        }
    }
    if let Some(entry) = outcome.get_mut("entry") {
        if !entry.is_null() {
            *entry = session_store_entry_homeward(host, entry.take());
        }
    }
    if let Some(entries) = outcome.get_mut("entries").and_then(Value::as_array_mut) {
        for entry in entries.iter_mut() {
            *entry = session_store_entry_homeward(host, entry.take());
        }
    }
    outcome
}

/// Session store data sent to a remote core for handover, with `ssh://{host}`
/// stripped from project paths and entries for other hosts dropped.
pub fn session_store_data_remote(host: &str, mut data: Value) -> Value {
    if let Some(mine) = data.get_mut("mine").and_then(Value::as_object_mut) {
        let mut stripped = serde_json::Map::with_capacity(mine.len());
        for (project, ids) in std::mem::take(mine) {
            if let Some(rest) = strip_host(host, &project) {
                stripped.insert(rest, ids);
            }
        }
        *mine = stripped;
    }
    if let Some(tombstones) = data.get_mut("tombstones").and_then(Value::as_object_mut) {
        let mut stripped = serde_json::Map::with_capacity(tombstones.len());
        for (project, ids) in std::mem::take(tombstones) {
            if let Some(rest) = strip_host(host, &project) {
                stripped.insert(rest, ids);
            }
        }
        *tombstones = stripped;
    }
    if let Some(tokens) = data.get_mut("tokens").and_then(Value::as_object_mut) {
        let mut stripped = serde_json::Map::with_capacity(tokens.len());
        for (id, mut entry) in std::mem::take(tokens) {
            if let Some(project) = entry.get("project").and_then(Value::as_str) {
                if let Some(rest) = strip_host(host, project) {
                    entry["project"] = Value::String(rest);
                    stripped.insert(id, entry);
                }
            }
        }
        *tokens = stripped;
    }
    data
}

/// A session store change sent to a remote core, with `ssh://{host}` stripped
/// from any `project` field.
pub fn session_store_change_remote(host: &str, mut change: Value) -> Value {
    if let Some(project) = change.get("project").and_then(Value::as_str) {
        if let Some(rest) = strip_host(host, project) {
            change["project"] = Value::String(rest);
        }
    }
    change
}

/// Where a host's connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    Connected,
    /// Lost, and being opened again.
    Reconnecting,
    /// Let go of by the user; not opened again until they ask.
    Disconnected,
}

/// What wakes a wait between tries before its time: the user, the system
/// waking, or a disconnect.
#[derive(Default)]
struct Nudge {
    count: Mutex<u64>,
    heard: Condvar,
}

impl Nudge {
    fn nudge(&self) {
        *self.count.lock().expect("nudge lock") += 1;
        self.heard.notify_all();
    }

    fn now(&self) -> u64 {
        *self.count.lock().expect("nudge lock")
    }

    /// Waits until `deadline`, or, where there is none, for as long as it
    /// takes: up to a nudge after `since`, or until the network is not
    /// `network` any more. Says whether it ended early.
    fn wait(
        &self,
        since: u64,
        deadline: Option<Instant>,
        network: &BTreeSet<std::net::IpAddr>,
    ) -> bool {
        let mut count = self.count.lock().expect("nudge lock");
        loop {
            if *count != since {
                return true;
            }
            let now = Instant::now();
            if deadline.is_some_and(|deadline| now >= deadline) {
                return false;
            }
            let step = deadline.map_or(NETWORK_LOOK, |deadline| (deadline - now).min(NETWORK_LOOK));
            count = self.heard.wait_timeout(count, step).expect("nudge lock").0;
            if *count == since && chord_core::pair::network_addresses() != *network {
                return true;
            }
        }
    }
}

struct Host {
    connection: Arc<Connection>,
    standing: Standing,
    nudge: Arc<Nudge>,
    /// Held while a try runs, so the retries and the user's own never
    /// open the same host twice at once.
    trying: Arc<Mutex<()>>,
}

pub struct Remotes {
    app: AppHandle,
    hosts: Mutex<HashMap<String, Host>>,
}

impl Remotes {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            hosts: Mutex::new(HashMap::new()),
        }
    }

    /// Returns an already-open connection to `host` without dialing ssh.
    pub fn live_connection(&self, host: &str) -> Option<Arc<Connection>> {
        let hosts = self.hosts.lock().expect("hosts lock");
        hosts
            .get(host)
            .filter(|known| known.standing == Standing::Connected && known.connection.is_alive())
            .map(|known| Arc::clone(&known.connection))
    }

    /// The app's own files for remotes, under the user's home.
    pub fn files(&self) -> Result<ssh::Files, String> {
        let home = chord_core::api::home_directory().ok_or("no home directory")?;
        Ok(ssh::Files::new(&home))
    }

    /// The connection to a host, opened the first time it is named. Opening
    /// puts the daemon on the machine first when it is missing or old. A
    /// host whose connection was lost is not dialled from here: its retries
    /// are, and what asks meanwhile is told it is not connected.
    pub fn connection(&self, host: &str) -> Result<Arc<Connection>, String> {
        // The host came out of a path the window keeps, and a path is not
        // trusted to be a name rather than a flag for ssh.
        ssh::check_name(host, "host")?;
        let mut hosts = self.hosts.lock().expect("hosts lock");
        if let Some(known) = hosts.get(host) {
            return match known.standing {
                Standing::Connected if known.connection.is_alive() => {
                    Ok(Arc::clone(&known.connection))
                }
                Standing::Disconnected => Err(format!("Disconnected from {host}.")),
                _ => Err(format!("Reconnecting to {host}.")),
            };
        }
        // A paired machine has the daemon, since the daemon made the token,
        // and its key can run nothing else; a host from the ssh
        // configuration gets the daemon put there when it is missing.
        let files = self.files()?;
        if std::env::var_os("CHORD_REMOTE_COMMAND").is_none() && !files.is_saved(host) {
            let resources = self.app.path().resource_dir().ok();
            ssh::ensure_daemon(host, resources.as_deref())?;
        }
        let (connection, _) = open(&self.app, host, &files, None)?;
        self.told_switches(&connection);
        hosts.insert(
            host.to_string(),
            Host {
                connection: Arc::clone(&connection),
                standing: Standing::Connected,
                nudge: Arc::new(Nudge::default()),
                trying: Arc::new(Mutex::new(())),
            },
        );
        Ok(connection)
    }

    /// The machine checks the notes and agents switches itself, so it is
    /// told this machine's. A daemon that does not know the call keeps its
    /// own.
    fn told_switches(&self, connection: &Connection) {
        if let Some(home) = chord_core::api::home_directory() {
            let _ = connection.call_within(
                "switches",
                switches(self.app.state::<Arc<chord_core::Core>>().registry(), &home),
                HELLO,
            );
        }
    }

    /// Tells every machine reached the notes and agents switches of this
    /// one, as they are stored.
    pub fn follow_switches(&self) {
        let Some(home) = chord_core::api::home_directory() else {
            return;
        };
        for connection in self.all() {
            let _ = connection.call(
                "switches",
                switches(self.app.state::<Arc<chord_core::Core>>().registry(), &home),
            );
        }
    }

    /// Opens the connection, or says why it cannot, and what the daemon
    /// there calls itself. A host whose connection was lost or let go of
    /// is tried again now.
    pub fn connect(self: &Arc<Self>, host: &str) -> Result<Value, String> {
        ssh::check_name(host, "host")?;
        let known = self
            .hosts
            .lock()
            .expect("hosts lock")
            .get(host)
            .map(|known| known.standing);
        let connection = match known {
            Some(Standing::Reconnecting | Standing::Disconnected) => {
                self.set_reconnecting(host);
                self.attempt(host)?
            }
            _ => self.connection(host)?,
        };
        let version = match connection.peer() {
            Some(peer) => Value::from(peer.version),
            None => connection.call_within("ping", Value::Null, HELLO)?["version"].take(),
        };
        Ok(json!({ "host": host, "version": version }))
    }

    /// Tries a lost connection again now, or one let go of, without
    /// waiting for the answer: the window hears how it goes.
    pub fn retry(self: &Arc<Self>, host: &str) {
        let standing = self
            .hosts
            .lock()
            .expect("hosts lock")
            .get(host)
            .map(|known| (known.standing, Arc::clone(&known.nudge)));
        match standing {
            Some((Standing::Reconnecting, nudge)) => nudge.nudge(),
            Some((Standing::Disconnected, _)) => {
                self.set_reconnecting(host);
                self.keep_trying(host);
            }
            _ => {}
        }
    }

    /// Lets go of a host: its connection closes, the sessions there go on
    /// where its daemon keeps them, and nothing tries it again until the
    /// user connects.
    pub fn disconnect(&self, host: &str) {
        let connection = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            let Some(known) = hosts.get_mut(host) else {
                return;
            };
            known.standing = Standing::Disconnected;
            known.nudge.nudge();
            Arc::clone(&known.connection)
        };
        connection.close();
        tell(&self.app, host, json!({ "state": "disconnected" }));
    }

    /// Forgets a host altogether, its connection closed.
    pub fn forget(&self, host: &str) {
        let known = self.hosts.lock().expect("hosts lock").remove(host);
        if let Some(known) = known {
            known.nudge.nudge();
            known.connection.close();
        }
    }

    /// Stops every session and terminal on a host.
    pub fn stop_sessions(&self, host: &str) -> Result<(), String> {
        let connection = self.connection(host)?;
        connection
            .call("sessions_stop_all", Value::Null)
            .map(|_| ())
    }

    /// The hosts with a live connection, for what every machine is told.
    pub fn hosts(&self) -> Vec<String> {
        self.hosts
            .lock()
            .expect("hosts lock")
            .iter()
            .filter(|(_, known)| {
                known.standing == Standing::Connected && known.connection.is_alive()
            })
            .map(|(host, _)| host.clone())
            .collect()
    }

    /// Every live connection, for what has no path to route by.
    pub fn all(&self) -> Vec<Arc<Connection>> {
        self.hosts
            .lock()
            .expect("hosts lock")
            .values()
            .filter(|known| known.standing == Standing::Connected && known.connection.is_alive())
            .map(|known| Arc::clone(&known.connection))
            .collect()
    }

    /// The system woke: every lost connection is tried again now.
    pub fn woke(&self) {
        for known in self.hosts.lock().expect("hosts lock").values() {
            if known.standing == Standing::Reconnecting {
                known.nudge.nudge();
            }
        }
    }

    /// A host's connection went away. Unless the user let go of it, it is
    /// tried again until it opens.
    fn lost(self: &Arc<Self>, host: &str, reason: &Value) {
        let kept = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            let Some(known) = hosts.get_mut(host) else {
                return;
            };
            if known.standing != Standing::Connected {
                return;
            }
            known.standing = Standing::Reconnecting;
            known.connection.keeps_sessions()
        };
        tell(
            &self.app,
            host,
            json!({ "state": "reconnecting", "kept": kept, "tries": 0, "trying": true, "nextIn": null, "offline": false, "reason": reason }),
        );
        self.keep_trying(host);
    }

    fn set_reconnecting(&self, host: &str) {
        if let Some(known) = self.hosts.lock().expect("hosts lock").get_mut(host) {
            if known.standing == Standing::Disconnected {
                known.standing = Standing::Reconnecting;
            }
        }
    }

    /// Tries a lost host on a thread of its own until it opens or is let
    /// go of: at once, then after waits that grow to [`LONGEST_WAIT`].
    fn keep_trying(self: &Arc<Self>, host: &str) {
        let remotes = Arc::clone(self);
        let host = host.to_string();
        std::thread::spawn(move || remotes.tries(&host));
    }

    fn tries(self: &Arc<Self>, host: &str) {
        let mut tries: u32 = 0;
        loop {
            let Some((nudge, kept)) = self.reconnecting(host) else {
                return;
            };
            let network = chord_core::pair::network_addresses();
            let since = nudge.now();
            if network.is_empty() && std::env::var_os("CHORD_REMOTE_COMMAND").is_none() {
                // On no network, nothing is tried and no wait grows: the
                // next try is when there is one.
                tell(
                    &self.app,
                    host,
                    json!({ "state": "reconnecting", "kept": kept, "tries": tries, "trying": false, "nextIn": null, "offline": true }),
                );
                nudge.wait(since, None, &network);
                continue;
            }
            tell(
                &self.app,
                host,
                json!({ "state": "reconnecting", "kept": kept, "tries": tries, "trying": true, "nextIn": null, "offline": false }),
            );
            let failed = match self.attempt(host) {
                Ok(_) => return,
                Err(error) => error,
            };
            let Some((nudge, kept)) = self.reconnecting(host) else {
                return;
            };
            tries += 1;
            let wait = wait_after(tries);
            tell(
                &self.app,
                host,
                json!({ "state": "reconnecting", "kept": kept, "tries": tries, "trying": false, "nextIn": wait.as_millis() as u64, "offline": false, "reason": failed }),
            );
            nudge.wait(
                since.max(nudge.now()),
                Some(Instant::now() + wait),
                &network,
            );
        }
    }

    /// The host's nudge and whether its sessions go on without it, while
    /// it is being reconnected.
    fn reconnecting(&self, host: &str) -> Option<(Arc<Nudge>, bool)> {
        let hosts = self.hosts.lock().expect("hosts lock");
        let known = hosts.get(host)?;
        (known.standing == Standing::Reconnecting)
            .then(|| (Arc::clone(&known.nudge), known.connection.keeps_sessions()))
    }

    /// One try at opening a lost host again, with the hello naming where
    /// this end was. Once it opens, the ptys shown here are asked for what
    /// they wrote meanwhile, and the window is told what it missed.
    fn attempt(self: &Arc<Self>, host: &str) -> Result<Arc<Connection>, String> {
        let (connection, trying) = {
            let hosts = self.hosts.lock().expect("hosts lock");
            let known = hosts.get(host).ok_or("no such host")?;
            (Arc::clone(&known.connection), Arc::clone(&known.trying))
        };
        let _trying = trying.lock().expect("trying lock");
        match self
            .hosts
            .lock()
            .expect("hosts lock")
            .get(host)
            .map(|known| known.standing)
        {
            Some(Standing::Connected) => return Ok(connection),
            Some(Standing::Reconnecting) => {}
            _ => return Err(format!("Disconnected from {host}.")),
        }
        let before = connection.instance();
        let files = self.files()?;
        let (connection, answer) = open(&self.app, host, &files, Some(&connection))?;
        self.told_switches(&connection);
        let resumed = answer["resumed"] == true;
        let same = before.is_some() && connection.instance() == before;
        let running: Vec<String> = if same {
            answer["sessions"]["ptys"]
                .as_array()
                .map(|ptys| {
                    ptys.iter()
                        .filter_map(|pty| pty["id"].as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let ended = connection.reattach_terminals((!resumed).then_some(running.as_slice()));
        {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            match hosts.get_mut(host) {
                Some(known) if known.standing == Standing::Reconnecting => {
                    known.standing = Standing::Connected;
                }
                // Let go of while the try ran.
                _ => {
                    connection.close();
                    return Err(format!("Disconnected from {host}."));
                }
            }
        }
        tell(&self.app, host, back(host, &answer, same, &ended));
        Ok(connection)
    }
}

/// The window's news that a lost host is back: whether everything missed
/// came, and where it did not, what runs there now. Sessions of another
/// instance than the one before are none of the window's.
fn back(host: &str, answer: &Value, same: bool, ended: &[String]) -> Value {
    let resumed = answer["resumed"] == true;
    let ended: Vec<String> = ended.iter().map(|id| with_host_id(host, id)).collect();
    if resumed {
        return json!({ "state": "connected", "resumed": true, "ended": ended });
    }
    let listed = |key: &str| -> Vec<Value> {
        if !same {
            return Vec::new();
        }
        answer["sessions"][key]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|mut entry| {
                put_back(&mut entry, "id", |id| with_host_id(host, id));
                entry
            })
            .collect()
    };
    json!({
        "state": "connected",
        "resumed": false,
        "sessions": { "integrated": listed("integrated"), "stopped": listed("stopped") },
        "ended": ended,
    })
}

/// How long to wait after `tries` failed tries: twice as long each time,
/// from two seconds up to [`LONGEST_WAIT`].
fn wait_after(tries: u32) -> Duration {
    let seconds = 1u64 << tries.clamp(1, 5);
    Duration::from_secs(seconds).min(LONGEST_WAIT)
}

/// Tells the window where a host's connection stands.
fn tell(app: &AppHandle, host: &str, mut state: Value) {
    state["host"] = Value::String(host.to_string());
    let _ = app.emit(REMOTE_STATE, state);
}

/// Opens the connection to a host, or, given one that was lost, opens it
/// again. A paired machine is tried at each of its addresses in turn, the
/// one that reached it last first, and the one that answers is
/// remembered; a host from the ssh configuration is what ssh makes of it.
/// Hands back the connection and the daemon's answer to the hello.
fn open(
    app: &AppHandle,
    host: &str,
    files: &ssh::Files,
    again: Option<&Arc<Connection>>,
) -> Result<(Arc<Connection>, Value), String> {
    let Some(saved) = files.saved_target(host) else {
        return open_at(app, host, files, None, again);
    };
    if std::env::var_os("CHORD_REMOTE_COMMAND").is_some() {
        return open_at(app, host, files, None, again);
    }
    let addresses = saved.addresses();
    let mut failures = Vec::new();
    for address in &addresses {
        match open_at(app, host, files, Some((&saved, address)), again) {
            Ok(opened) => {
                let _ = files.remember_address(host, address);
                return Ok(opened);
            }
            Err(error) => failures.push((address.clone(), error)),
        }
    }
    // Every address said no. One that was refused by the machine itself,
    // a key or a version, is the reason; addresses that never answered are
    // the network, and that is said plainly with what helps.
    if let Some((_, refused)) = failures.iter().find(|(_, error)| !unreachable(error)) {
        return Err(refused.clone());
    }
    let tried = addresses.join(", ");
    Err(format!(
        "{}: none of its addresses answered on port {} from here ({tried}). The machine is on another network, or the port is closed there. A VPN such as Tailscale on both ends, a port forwarded to it, or a host your ssh configuration knows how to reach all work.",
        saved.name, saved.port
    ))
}

/// Whether ssh's complaint is the network, not the machine: nothing
/// answered, or nothing there to answer.
fn unreachable(error: &str) -> bool {
    let lower = error.to_lowercase();
    [
        "timed out",
        "no route",
        "unreachable",
        "connection refused",
        "could not resolve",
        "name or service not known",
        "nodename nor servname",
    ]
    .iter()
    .any(|sign| lower.contains(sign))
}

/// The notes and agents switches stored on this machine, as a machine
/// reached from it is told them.
fn switches(registry: &chord_core::adapter::Registry, home: &std::path::Path) -> Value {
    let settings = chord_core::settings::read_from(registry, home);
    json!({ "notesOn": settings.notes_on, "agentsOn": settings.agents_on })
}

/// What a connection does with what the far end says: events go to the
/// window with the host put back on, and the connection going away is the
/// host lost.
fn heard(app: AppHandle, host: String) -> chord_core::client::OnEvent {
    Box::new(move |event, payload| {
        if event == CLOSED {
            if let Some(remotes) = app.try_state::<Arc<Remotes>>() {
                remotes.lost(&host, &payload);
            }
        } else if event == chord_core::settings::SETTINGS_CHANGED
            || event == chord_core::settings::SETTINGS_MISSING
            || event == chord_core::styles::USER_STYLES_CHANGED
        {
            // The window follows the settings of the machine it runs on,
            // never another's. Of its own it tells a machine it reaches
            // only the notes and agents switches.
        } else {
            let _ = app.emit(event, homeward(&host, event, payload));
        }
    })
}

fn open_at(
    app: &AppHandle,
    host: &str,
    files: &ssh::Files,
    at: Option<(&ssh::Saved, &str)>,
    again: Option<&Arc<Connection>>,
) -> Result<(Arc<Connection>, Value), String> {
    let mut command = transport(host, files, at)?;
    let connection = match again {
        Some(connection) => {
            connection.reopen(&mut command)?;
            Arc::clone(connection)
        }
        None => Connection::open(&mut command, heard(app.clone(), host.to_string()))?,
    };
    // The first exchange proves the daemon is there and agrees a protocol.
    // An ssh that could not get in has said why on stderr, and that is the
    // error.
    let answer = connection.hello(introduction(), HELLO);
    let said = answer.clone().unwrap_or(Value::Null);
    let agreed = match greeting(host, answer) {
        Greeting::Speaks(peer) => Ok(peer),
        Greeting::Refused(error) => Err(error),
        Greeting::Older => connection
            .call_within("ping", Value::Null, HELLO)
            .and_then(|answer| same_version(host, &answer)),
    };
    match agreed {
        Ok(peer) => {
            connection.agree(peer);
            Ok((connection, said))
        }
        Err(error) => {
            connection.close();
            Err(error)
        }
    }
}

/// A remote pty's bytes jumped past what the window had: `{ id }`, the
/// id with the host on. The terminal was reset before the bytes after it.
pub const PTY_TRUNCATED: &str = "pty_truncated";

/// What resets a remote pty's terminal in the window where its bytes jump,
/// sent on the channel its bytes take so it lands between them in order:
/// CAN ends whatever sequence the bytes before were inside, RIS resets the
/// terminal and its scrollback, and the modes the bytes after start in
/// follow. The window is told as well, to say the earlier output is gone.
pub fn reset_to(app: AppHandle, host: &str, id: &str, channel: tauri::ipc::Channel) -> OnReset {
    let id = with_host_id(host, id);
    Box::new(move |modes| {
        let bytes = format!("\x18\x1bc{modes}").into_bytes();
        let _ = channel.send(tauri::ipc::InvokeResponseBody::Raw(bytes));
        let _ = app.emit(PTY_TRUNCATED, json!({ "id": id }));
    })
}

/// The hello this app opens every connection with: who it is, an id kept
/// for the app's run and this machine's name, the protocols it speaks, and
/// that it wants the daemon that keeps sessions between connections.
fn introduction() -> Value {
    static CLIENT: OnceLock<String> = OnceLock::new();
    let client = CLIENT.get_or_init(|| uuid::Uuid::new_v4().to_string());
    json!({
        "client": client,
        "label": chord_core::account_here::host_name(),
        "protocol": [PROTOCOL_OLDEST, PROTOCOL],
        "daemon": true,
    })
}

/// What a daemon's answer to the hello makes of the connection.
#[derive(Debug, PartialEq, Eq)]
enum Greeting {
    /// The daemon picked a protocol this app speaks.
    Speaks(Peer),
    /// The daemon has no hello: a build from before protocol numbers,
    /// which connects only at this app's own version.
    Older,
    /// The daemon refused, or answered what this app cannot speak.
    Refused(String),
}

fn greeting(host: &str, answer: Result<Value, String>) -> Greeting {
    let answer = match answer {
        Err(error) if protocol::unknown_method(&error) => return Greeting::Older,
        // The daemon's refusal names no machine; ssh's own errors do.
        Err(error) if error.starts_with("chord-remote ") => {
            return Greeting::Refused(format!("{host}: {error}"))
        }
        Err(error) => return Greeting::Refused(error),
        Ok(answer) => answer,
    };
    let version = answer["version"].as_str().unwrap_or("?");
    let Some(picked) = answer["protocol"]
        .as_u64()
        .and_then(|picked| u32::try_from(picked).ok())
    else {
        return Greeting::Refused(format!(
            "{host}: chord-remote {version} there answered the hello with no protocol"
        ));
    };
    let ours = [PROTOCOL_OLDEST, PROTOCOL];
    match protocol::pick([picked, picked], ours) {
        Ok(_) => Greeting::Speaks(Peer {
            protocol: Some(picked),
            version: version.to_string(),
        }),
        Err(behind) => Greeting::Refused(format!(
            "{host}: {}",
            protocol::refusal(version, [picked, picked], ours, behind)
        )),
    }
}

/// A daemon from before protocol numbers connects only at exactly this
/// app's version, and is always the older side.
fn same_version(host: &str, ping: &Value) -> Result<Peer, String> {
    let theirs = ping["version"].as_str().unwrap_or("?");
    if theirs == env!("CARGO_PKG_VERSION") {
        return Ok(Peer {
            protocol: None,
            version: theirs.to_string(),
        });
    }
    Err(format!(
        "{host} runs daemon {theirs} and this app is {}; update chord-remote there",
        env!("CARGO_PKG_VERSION")
    ))
}

/// `transport`, for a test outside this crate.
pub fn transport_for_test(host: &str, files: &ssh::Files) -> Command {
    let saved = files.saved_target(host);
    let at = saved.as_ref().map(|saved| (saved, saved.host.as_str()));
    transport(host, files, at).expect("a transport")
}

/// The process that carries the conversation. ssh, with the user's login
/// environment so the agent and its keys are the user's own, and the app's
/// own key for a host the app set up; or, for a test, whatever
/// `CHORD_REMOTE_COMMAND` names, `{host}` replaced.
fn transport(
    host: &str,
    files: &ssh::Files,
    at: Option<(&ssh::Saved, &str)>,
) -> Result<Command, String> {
    let vars = &env::environment().vars;
    if let Ok(template) = std::env::var("CHORD_REMOTE_COMMAND") {
        let parts: Vec<String> = template
            .split_whitespace()
            .map(|part| part.replace("{host}", host))
            .collect();
        let (program, args) = parts
            .split_first()
            .ok_or("CHORD_REMOTE_COMMAND names no program")?;
        let mut command = Command::new(program);
        command.args(args).envs(vars);
        return Ok(command);
    }
    let ssh = env::find_on_path(vars, "ssh").ok_or("ssh is not on the PATH")?;
    let mut command = Command::new(ssh);
    command
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            // Short enough that trying a machine's addresses in turn is
            // not a wait; a connection that takes longer is not one.
            "ConnectTimeout=8",
            "-o",
            "ServerAliveInterval=30",
            "-o",
            "StrictHostKeyChecking=accept-new",
        ])
        .args(match at {
            Some((saved, address)) => files.options_at(saved, address),
            None => files.options(host),
        })
        .args(ssh::target_args(host))
        // Through the login shell there, so `$HOME` is the user's.
        .arg(format!(
            "\"$HOME/{}/{}\" serve",
            ssh::DAEMON_DIR,
            ssh::DAEMON_NAME
        ))
        .envs(vars);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daemon_that_picks_a_protocol_this_app_speaks_is_connected() {
        let answer = json!({"protocol": PROTOCOL, "version": "9.9.9", "resumed": false});
        assert_eq!(
            greeting("lab", Ok(answer)),
            Greeting::Speaks(Peer {
                protocol: Some(PROTOCOL),
                version: "9.9.9".into()
            })
        );
    }

    #[test]
    fn a_daemon_without_a_hello_is_asked_for_its_version_and_must_match() {
        let old = Err("no such method: hello".to_string());
        assert_eq!(greeting("lab", old), Greeting::Older);
        let ours = json!({"version": env!("CARGO_PKG_VERSION")});
        assert_eq!(
            same_version("lab", &ours),
            Ok(Peer {
                protocol: None,
                version: env!("CARGO_PKG_VERSION").into()
            })
        );
        let error = same_version("lab", &json!({"version": "0.9.0"})).unwrap_err();
        assert_eq!(
            error,
            format!(
                "lab runs daemon 0.9.0 and this app is {}; update chord-remote there",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn a_refusal_says_which_side_to_update() {
        // The daemon's own refusal is shown with the machine it came from;
        // ssh's errors, which name it already, as they are.
        let refused = protocol::refusal("2.0.0", [5, 6], [1, 1], protocol::Behind::App);
        assert_eq!(
            greeting("lab", Err(refused.clone())),
            Greeting::Refused(format!("lab: {refused}"))
        );
        let ssh = "ssh: Could not resolve hostname lab".to_string();
        assert_eq!(greeting("lab", Err(ssh.clone())), Greeting::Refused(ssh));
        // A protocol this app does not speak, picked anyway.
        let ahead = json!({"protocol": PROTOCOL + 1, "version": "2.0.0"});
        let Greeting::Refused(error) = greeting("lab", Ok(ahead)) else {
            panic!("a protocol past this app's range is refused");
        };
        assert!(
            error.starts_with("lab: chord-remote 2.0.0 there"),
            "{error}"
        );
        assert!(error.ends_with("update this app"), "{error}");
        let behind = json!({"protocol": 0, "version": "0.1.0"});
        let Greeting::Refused(error) = greeting("lab", Ok(behind)) else {
            panic!("a protocol before this app's range is refused");
        };
        assert!(error.ends_with("update chord-remote there"), "{error}");
        let empty = greeting("lab", Ok(json!({"version": "2.0.0"})));
        assert!(matches!(empty, Greeting::Refused(error) if error.contains("no protocol")));
    }

    #[test]
    fn a_plain_path_is_local() {
        assert_eq!(
            route("/home/ada/repo"),
            Route::Local("/home/ada/repo".into())
        );
        assert_eq!(route("pty-3"), Route::Local("pty-3".into()));
        assert_eq!(route(r"C:\Users\ada"), Route::Local(r"C:\Users\ada".into()));
    }

    #[test]
    fn a_path_with_a_scheme_names_its_host() {
        assert_eq!(
            route("ssh://ada@lab/home/ada/repo"),
            Route::Remote {
                host: "ada@lab".into(),
                rest: "/home/ada/repo".into()
            }
        );
        assert_eq!(
            route("ssh://lab#pty-3"),
            Route::Remote {
                host: "lab".into(),
                rest: "pty-3".into()
            }
        );
        assert_eq!(
            route("ssh://lab"),
            Route::Remote {
                host: "lab".into(),
                rest: String::new()
            }
        );
    }

    #[test]
    fn puts_the_host_back_where_it_came_off() {
        assert_eq!(with_host("lab", "/repo"), "ssh://lab/repo");
        assert_eq!(with_host_id("lab", "pty-1"), "ssh://lab#pty-1");
        assert_eq!(route(&with_host("ada@lab", "/r")), route("ssh://ada@lab/r"));
    }

    #[test]
    fn events_come_home_with_their_host_on() {
        let ended = homeward("lab", "session_ended", json!({"id": "pty-1", "code": 0}));
        assert_eq!(ended["id"], "ssh://lab#pty-1");
        assert_eq!(ended["code"], 0);
        let named = homeward(
            "lab",
            "session_identified",
            json!({"ptyId": "pty-2", "sessionId": "s"}),
        );
        assert_eq!(named["ptyId"], "ssh://lab#pty-2");
        assert_eq!(
            homeward("lab", "git_changed", json!("/repo")),
            json!("ssh://lab/repo")
        );
        assert_eq!(
            homeward("lab", "shown_changed", json!(["/tmp/a.md", "/tmp/b.png"])),
            json!(["ssh://lab/tmp/a.md", "ssh://lab/tmp/b.png"])
        );
        let integrated = homeward(
            "lab",
            "integrated_event",
            json!({"id": "int-1", "type": "toolFinished", "changes": [
                {"path": "/srv/a.rs", "kind": "update", "to": null},
                {"path": "/srv/b.rs", "kind": "move", "to": "/srv/c.rs"},
            ]}),
        );
        assert_eq!(integrated["id"], "ssh://lab#int-1");
        assert_eq!(integrated["changes"][0]["path"], "ssh://lab/srv/a.rs");
        assert_eq!(integrated["changes"][0]["to"], Value::Null);
        assert_eq!(integrated["changes"][1]["to"], "ssh://lab/srv/c.rs");
        let asked = homeward(
            "lab",
            "integrated_event",
            json!({"id": "int-1", "type": "permissionAsked", "path": "/srv/b.rs"}),
        );
        assert_eq!(asked["path"], "ssh://lab/srv/b.rs");
        let snapshot = snapshot_homeward(
            "lab",
            json!({"state": "asking", "requests": [
                {"type": "permissionAsked", "request": "r1", "path": "/srv/b.rs"},
                {"type": "questionAsked", "request": "r2"},
            ]}),
        );
        assert_eq!(snapshot["requests"][0]["path"], "ssh://lab/srv/b.rs");
        assert_eq!(snapshot["requests"][1]["request"], "r2");
        assert!(snapshot["requests"][1].get("id").is_none());
        let text = homeward(
            "lab",
            "integrated_event",
            json!({"id": "int-1", "type": "text", "changes": null}),
        );
        assert_eq!(text["changes"], Value::Null);
        let history = history_homeward(
            "lab",
            json!({"cut": false, "items": [
                {"at": 1, "event": {"type": "toolFinished", "call": "c", "changes": [
                    {"path": "/srv/a.rs", "kind": "update", "to": null},
                ]}},
                {"at": 2, "model": "m", "event": {"type": "turnStarted", "messages": []}},
            ]}),
        );
        assert_eq!(
            history["items"][0]["event"]["changes"][0]["path"],
            "ssh://lab/srv/a.rs"
        );
        assert_eq!(history["items"][1]["model"], "m");
        assert!(history["items"][1]["event"].get("id").is_none());
        assert_eq!(history_homeward("lab", Value::Null), Value::Null);
        let rewound = homeward(
            "lab",
            "integrated_event",
            json!({"id": "int-3", "type": "rewound", "message": "m", "conversation": true,
                   "files": ["/srv/a.rs"]}),
        );
        assert_eq!(rewound["id"], "ssh://lab#int-3");
        assert_eq!(rewound["files"], json!(["ssh://lab/srv/a.rs"]));
        let preview = files_homeward(
            "lab",
            json!({"files": ["/srv/a.rs", "/srv/b.rs"], "insertions": 2, "deletions": 0}),
        );
        assert_eq!(
            preview["files"],
            json!(["ssh://lab/srv/a.rs", "ssh://lab/srv/b.rs"])
        );
        assert_eq!(preview["insertions"], 2);
        let went = went_back_homeward(
            "lab",
            json!({"id": "int-4", "sessionId": "s", "files": ["/srv/a.rs"], "fallback": null, "error": null}),
        );
        assert_eq!(went["id"], "ssh://lab#int-4");
        assert_eq!(went["sessionId"], "s");
        assert_eq!(went["files"], json!(["ssh://lab/srv/a.rs"]));
        let none = went_back_homeward(
            "lab",
            json!({"id": null, "sessionId": null, "files": [], "fallback": null, "error": "e"}),
        );
        assert_eq!(none["id"], Value::Null);
        let other = homeward(
            "lab",
            "session_event",
            json!({"sessionId": "s", "kind": "stop"}),
        );
        assert_eq!(other["sessionId"], "s");
    }

    #[test]
    fn a_session_the_idle_limit_stopped_comes_home_with_the_host_on() {
        let stopped = homeward(
            "lab",
            IDLE_STOPPED,
            json!({"id": "int-2", "kind": "integrated", "limit": 43200}),
        );
        assert_eq!(stopped["id"], "ssh://lab#int-2");
        assert_eq!(stopped["limit"], 43200);
    }

    #[test]
    fn waits_between_tries_double_up_to_the_longest() {
        let waits: Vec<u64> = (1..=7).map(|tries| wait_after(tries).as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn a_host_back_with_everything_missed_says_only_what_ended() {
        let told = back(
            "lab",
            &json!({"resumed": true, "instance": "i", "seq": 9}),
            true,
            &["pty-3".to_string()],
        );
        assert_eq!(
            told,
            json!({"state": "connected", "resumed": true, "ended": ["ssh://lab#pty-3"]})
        );
    }

    #[test]
    fn a_host_back_without_the_tail_lists_what_runs_there() {
        let answer = json!({
            "resumed": false,
            "instance": "i",
            "sessions": {
                "integrated": [{"id": "int-1", "sessionId": "s1"}],
                "ptys": [{"id": "pty-2", "start": 0, "end": 10}],
                "stopped": [{"id": "int-4", "kind": "integrated", "limit": 43200}],
            },
        });
        let told = back("lab", &answer, true, &[]);
        assert_eq!(told["resumed"], false);
        assert_eq!(
            told["sessions"]["integrated"],
            json!([{"id": "ssh://lab#int-1", "sessionId": "s1"}])
        );
        assert_eq!(told["sessions"]["stopped"][0]["id"], "ssh://lab#int-4");
        // Another daemon than the one before runs none of the window's.
        let other = back("lab", &answer, false, &[]);
        assert_eq!(other["sessions"]["integrated"], json!([]));
        assert_eq!(other["sessions"]["stopped"], json!([]));
    }

    #[test]
    fn a_conduct_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "lab",
            chord_core::show::CONDUCT_REQUEST,
            json!({
                "id": "c-1",
                "tool": "start",
                "arguments": { "project": "/srv/api" },
                "cwd": "/srv/api",
                "session": "s-1"
            }),
        );
        assert_eq!(call["cwd"], "ssh://lab/srv/api");
        assert_eq!(call["tool"], "start");
        assert_eq!(call["session"], "s-1");
    }

    #[test]
    fn a_cancelled_conduct_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "lab",
            chord_core::show::CONDUCT_CANCEL,
            json!({ "id": "c-1", "cwd": "/srv/api" }),
        );
        assert_eq!(call["cwd"], "ssh://lab/srv/api");
        assert_eq!(call["id"], "c-1");
    }

    #[test]
    fn a_browser_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "lab",
            chord_core::show::BROWSER_REQUEST,
            json!({
                "id": "b-1",
                "tool": "browser_open",
                "arguments": { "url": "https://example.com" },
                "cwd": "/srv/api",
                "session": "s-1"
            }),
        );
        assert_eq!(call["cwd"], "ssh://lab/srv/api");
        assert_eq!(call["tool"], "browser_open");
        assert_eq!(call["arguments"]["url"], "https://example.com");
        assert_eq!(call["session"], "s-1");
    }

    #[test]
    fn a_settings_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "lab",
            chord_core::show::SETTINGS_REQUEST,
            json!({
                "id": "s-1",
                "tool": "settings_change",
                "arguments": { "palette": "amber" },
                "cwd": "/srv/api",
                "session": "a-1"
            }),
        );
        assert_eq!(call["cwd"], "ssh://lab/srv/api");
        assert_eq!(call["tool"], "settings_change");
        assert_eq!(call["arguments"]["palette"], "amber");
    }

    #[test]
    fn a_plugin_s_rows_come_home_with_their_project_s_host_on() {
        let section = homeward(
            "lab",
            chord_core::plugins::PLUGIN_SECTION,
            json!({
                "source": "src-1",
                "plugin": "github",
                "section": "pull-request",
                "title": "Pull request",
                "project": "/srv/api",
                "rows": [{"id": "lint", "label": "lint"}],
                "actions": []
            }),
        );
        assert_eq!(section["project"], "ssh://lab/srv/api");
        assert_eq!(section["section"], "pull-request");
        assert_eq!(section["rows"][0]["id"], "lint");
    }

    #[test]
    fn a_plugin_s_page_and_its_data_come_home_the_same_way() {
        let view = homeward(
            "lab",
            chord_core::plugins::PLUGIN_VIEW,
            json!({
                "source": "src-1",
                "plugin": "graph",
                "project": "/srv/api",
                "width": "full",
                "html": "<h1>Graph</h1>",
                "open": true
            }),
        );
        assert_eq!(view["project"], "ssh://lab/srv/api");
        assert_eq!(view["width"], "full");
        assert_eq!(view["html"], "<h1>Graph</h1>");
        assert_eq!(view["open"], true);

        let data = homeward(
            "lab",
            chord_core::plugins::PLUGIN_VIEW_DATA,
            json!({
                "source": "src-1",
                "plugin": "graph",
                "project": "/srv/api",
                "data": { "rows": 2 }
            }),
        );
        assert_eq!(data["project"], "ssh://lab/srv/api");
        assert_eq!(data["data"]["rows"], 2);
    }

    #[test]
    fn a_plugin_s_mark_web_address_start_send_and_notification_come_home_the_same_way() {
        let mark = homeward(
            "lab",
            chord_core::plugins::PLUGIN_MARK,
            json!({
                "source": "src-1",
                "plugin": "github",
                "project": "/srv/api",
                "session": "t-1",
                "icon": "pull-request",
                "count": 2,
                "state": "failed"
            }),
        );
        assert_eq!(mark["project"], "ssh://lab/srv/api");
        assert_eq!(mark["session"], "t-1");
        assert_eq!(mark["icon"], "pull-request");

        let open = homeward(
            "lab",
            chord_core::plugins::PLUGIN_OPEN_URL,
            json!({
                "source": "src-1",
                "plugin": "github",
                "project": "/srv/api",
                "url": "https://example.com/pull/1"
            }),
        );
        assert_eq!(open["project"], "ssh://lab/srv/api");
        assert_eq!(open["url"], "https://example.com/pull/1");

        let palette = homeward(
            "lab",
            chord_core::plugins::PLUGIN_PALETTE,
            json!({
                "source": "src-1",
                "plugin": "github",
                "project": "/srv/api",
                "commands": [{ "id": "overview", "label": "Pull request overview" }]
            }),
        );
        assert_eq!(palette["project"], "ssh://lab/srv/api");
        assert_eq!(palette["commands"][0]["label"], "Pull request overview");

        for event in [
            chord_core::plugins::PLUGIN_START,
            chord_core::plugins::PLUGIN_SEND,
            chord_core::plugins::PLUGIN_NOTIFY,
        ] {
            let asked = homeward(
                "lab",
                event,
                json!({
                    "source": "src-1",
                    "plugin": "github",
                    "project": "/srv/api",
                    "request": "r-1",
                    "session": "s-1"
                }),
            );
            assert_eq!(asked["project"], "ssh://lab/srv/api", "{event}");
            assert_eq!(asked["session"], "s-1", "{event}");
        }
    }

    #[test]
    fn a_remote_project_s_paths_do_too() {
        let project = project_homeward(
            "lab",
            json!({"name": "repo", "path": "/r", "repository": "/r", "isGit": true}),
        );
        assert_eq!(project["path"], "ssh://lab/r");
        assert_eq!(project["repository"], "ssh://lab/r");
        let plain = project_homeward(
            "lab",
            json!({"name": "x", "path": "/x", "repository": null}),
        );
        assert_eq!(plain["repository"], Value::Null);
    }

    #[test]
    fn tells_the_network_from_the_machine_in_ssh_s_complaints() {
        assert!(unreachable(
            "ssh: connect to host 10.0.0.5 port 22: Operation timed out"
        ));
        assert!(unreachable(
            "ssh: connect to host lab port 22: Connection refused"
        ));
        assert!(unreachable(
            "ssh: Could not resolve hostname lab: Name or service not known"
        ));
        assert!(!unreachable("ada@lab: Permission denied (publickey)."));
        assert!(!unreachable(
            "lab runs daemon 0.1.1 and this app is 0.1.2; update chord-remote there"
        ));
    }

    #[test]
    fn the_test_transport_is_whatever_the_variable_names() {
        let home = chord_core::scratch::Scratch::absent("remote-none");
        let files = ssh::Files::new(&home);
        std::env::set_var("CHORD_REMOTE_COMMAND", "/bin/echo hello {host}");
        let command = transport("lab", &files, None).unwrap();
        std::env::remove_var("CHORD_REMOTE_COMMAND");
        assert_eq!(command.get_program(), "/bin/echo");
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        assert_eq!(args, ["hello", "lab"]);
    }

    #[test]
    fn session_store_payloads_strip_and_qualify_remote_paths() {
        let outbound = session_store_data_remote(
            "lab",
            json!({
                "version": 1,
                "mine": {
                    "ssh://lab/srv/api": ["r1"],
                    "ssh://other/srv/web": ["o1"]
                },
                "names": { "r1": "API" },
                "ownNames": ["r1"],
                "placeholderNames": [],
                "tokens": {
                    "r1": { "token": "tok-r", "project": "ssh://lab/srv/api" },
                    "o1": { "token": "tok-o", "project": "ssh://other/srv/web" }
                }
            }),
        );
        assert_eq!(outbound["mine"], json!({ "/srv/api": ["r1"] }));
        assert_eq!(
            outbound["tokens"],
            json!({ "r1": { "token": "tok-r", "project": "/srv/api" } })
        );

        let change = session_store_change_remote(
            "lab",
            json!({ "op": "adopt", "project": "ssh://lab/srv/api", "id": "r2" }),
        );
        assert_eq!(change["project"], json!("/srv/api"));

        let back = homeward(
            "lab",
            chord_core::session_store::SESSION_STORE_CHANGED,
            json!({ "data": outbound }),
        );
        assert_eq!(back["host"], json!("lab"));
        assert_eq!(back["data"]["mine"], json!({ "ssh://lab/srv/api": ["r1"] }));
        for event in [
            chord_core::goals::GOAL_CHANGED,
            chord_core::goals::GOAL_CLEARED,
        ] {
            let told = homeward("lab", event, json!({ "conversation": "r1" }));
            assert_eq!(told, json!({ "conversation": "r1", "host": "lab" }));
        }
        assert_eq!(
            back["data"]["tokens"]["r1"]["project"],
            json!("ssh://lab/srv/api")
        );

        let conflict = session_store_update_outcome_homeward(
            "lab",
            json!({
                "conflict": true,
                "revision": 4,
                "entry": {
                    "id": "r1",
                    "version": 3,
                    "projects": ["/srv/api"],
                    "tombstonedIn": ["/srv/old"],
                    "name": "API",
                    "own": true,
                    "placeholder": false,
                    "token": { "token": "tok-r", "project": "/srv/api" }
                }
            }),
        );
        assert_eq!(conflict["entry"]["projects"], json!(["ssh://lab/srv/api"]));
        assert_eq!(
            conflict["entry"]["tombstonedIn"],
            json!(["ssh://lab/srv/old"])
        );
        assert_eq!(
            conflict["entry"]["token"]["project"],
            json!("ssh://lab/srv/api")
        );
    }
}
