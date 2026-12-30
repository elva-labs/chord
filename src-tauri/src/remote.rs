//! Projects on other machines.
//!
//! A path that starts with `chord://<machine id>` belongs to a core on one
//! of the account's machines, reached through the relay; so does a pty id
//! that starts the same way. The window never learns the difference: every
//! command routes by its path or id, results and events come back with the
//! host put back on, and a connection opens the first time a host is named.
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
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use chord_core::client::{Connection, OnReset, OverProcess, Peer, CLOSED};
use chord_core::env;
use chord_core::protocol::{self, PROTOCOL, PROTOCOL_OLDEST};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::remote_files::Files;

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

/// What an opening heard of a host's daemon, each time one answers its
/// hello, accepted or refused: `{ host, version, waiting, installed,
/// refused, running, restarted, at }`. `version` is the daemon's build;
/// `waiting`, the newer build on the machine that runs once this daemon
/// ends, or null; `installed`, `brew` where Homebrew put the daemon there,
/// or null; `refused`, the side to update where the two speak no protocol
/// in common, `daemon` or `app`, or null; `running`, what the daemon runs,
/// `{ integrated, ptys }`, where it refused or a newer build waits and it
/// said; `restarted`, whether the opening asked for an older daemon there
/// to be restarted; `at`, when, in milliseconds since the epoch.
pub const REMOTE_DAEMON: &str = "remote_daemon";

/// How long a daemon has to answer whether it steps aside.
const RETIRE_WAIT: Duration = Duration::from_secs(10);

/// How long a restart the user confirmed is asked for by the tries that
/// open the host again. Past it, what runs there is no longer what the
/// user was shown, so the tries open it as usual.
const RESTART_HOLD: Duration = Duration::from_secs(120);

/// The longest wait between tries.
pub const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How often a wait looks at the network.
const NETWORK_LOOK: Duration = Duration::from_secs(1);

/// How long the first exchange may take: the relay opening a session,
/// the daemon starting, one answer. Past this the machine or the daemon is not there.
const HELLO: Duration = Duration::from_secs(30);

/// How long a connection that still counts as connected has to answer
/// once the system wakes, before it is taken for gone.
#[cfg(not(test))]
const WAKE_ANSWER: Duration = Duration::from_secs(5);
#[cfg(test)]
const WAKE_ANSWER: Duration = Duration::from_secs(1);
/// How long after a wake there may be no network yet before the hosts are
/// left to the connection's own checks.
const WAKE_NETWORK: Duration = Duration::from_secs(30);
/// How long the network is back before a host is asked to answer.
#[cfg(not(test))]
const WAKE_SETTLE: Duration = Duration::from_secs(3);
#[cfg(test)]
const WAKE_SETTLE: Duration = Duration::from_millis(100);
/// How often the network is looked at while it is waited for.
const WAKE_LOOK: Duration = Duration::from_millis(250);

/// How long stopping a machine's sessions may take before it is said not
/// to have worked.
const STOP_WAIT: Duration = Duration::from_secs(10);

pub use chord_core::remote_path::{route, with_host, with_host_id, Route};

fn put_back(payload: &mut Value, key: &str, qualify: impl Fn(&str) -> String) {
    if let Some(text) = payload.get(key).and_then(Value::as_str) {
        let qualified = qualify(text);
        payload[key] = Value::String(qualified);
    }
}

/// The resumed run is addressed on the host. Its conversation id stays
/// as the harness named it.
pub fn held_start_homeward(host: &str, mut started: Value) -> Value {
    put_back(&mut started, "id", |id| with_host_id(host, id));
    started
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
        "clone_progress" => {
            put_back(&mut payload, "path", |path| with_host(host, path));
            put_back(&mut payload, "project", |path| with_host(host, path));
        }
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
        chord_core::show::SHOW_REQUEST | chord_core::show::DIFF_REQUEST => {
            put_back(&mut payload, "path", |path| with_host(host, path));
            put_back(&mut payload, "root", |path| with_host(host, path));
            put_back(&mut payload, "cwd", |path| with_host(host, path));
        }
        chord_core::show::TERMINAL_REQUEST
        | chord_core::show::NOTIFY_REQUEST
        | chord_core::show::NAME_REQUEST
        | chord_core::show::CONDUCT_REQUEST
        | chord_core::show::CONDUCT_CANCEL
        | chord_core::show::BROWSER_REQUEST
        | chord_core::show::SETTINGS_REQUEST
        | chord_core::secrets::SECRET_REQUEST => {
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
        | chord_core::plugins::PLUGIN_TELL
        | chord_core::plugins::PLUGIN_HEARD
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
        IDLE_STOPPED | chord_core::hub::PTY_SIZED => {
            put_back(&mut payload, "id", |id| with_host_id(host, id))
        }
        chord_core::running::STARTED => payload = running_homeward(host, payload),
        chord_core::hub::CLIENTS
        | chord_core::hub::CONDUCT_ASKING
        | chord_core::plugins::PLUGIN_STATE => {
            payload["host"] = Value::String(host.to_string());
        }
        chord_core::goals::GOAL_CHANGED | chord_core::goals::GOAL_CLEARED => {
            payload["host"] = Value::String(host.to_string());
        }
        chord_core::sessions_held::SESSIONS_HELD => {
            if let Some(rows) = payload.get_mut("rows").and_then(Value::as_array_mut) {
                for row in rows.iter_mut() {
                    put_back(row, "project", |path| with_host(host, path));
                    put_back(row, "cwd", |path| with_host(host, path));
                    put_back(row, "run", |id| with_host_id(host, id));
                }
            }
            payload["host"] = Value::String(host.to_string());
        }
        chord_core::sessions_held::SESSIONS_HELD_READ
        | chord_core::sessions_held::SESSIONS_HELD_UNREAD => {
            payload["host"] = Value::String(host.to_string());
        }
        _ => {}
    }
    payload
}

/// What a start said of a session or terminal on a remote core, as
/// `running` lists it and `started` tells it, with the host put back on its
/// id, on the project its start named and on where it runs in it.
///
/// The host's word is not trusted for where the run is: where its project
/// is not an absolute path there, the entry says nothing of itself.
pub fn running_homeward(host: &str, mut entry: Value) -> Value {
    put_back(&mut entry, "id", |id| with_host_id(host, id));
    if let Some(about) = entry.get_mut("about") {
        match about.get("project") {
            None | Some(Value::Null) => {}
            Some(Value::String(path)) if is_path_on_host(path) => {
                put_back(about, "project", |path| with_host(host, path));
                put_back(about, "startIn", |path| with_host(host, path));
            }
            Some(_) => *about = Value::Null,
        }
    }
    entry
}

/// Whether a path a host names is a project there: an absolute path.
fn is_path_on_host(path: &str) -> bool {
    path.starts_with('/')
}

/// What a window says of a session or terminal it starts on a machine,
/// with the project, and where in it the session runs, as that machine
/// names them.
pub fn about_outward(about: Option<Value>, rest: &str) -> Value {
    match about {
        Some(Value::Object(mut fields)) => {
            fields.insert("project".into(), Value::String(rest.to_string()));
            if let Some(Value::String(path)) = fields.get_mut("startIn") {
                *path = on_machine(path);
            }
            Value::Object(fields)
        }
        _ => Value::Null,
    }
}

/// A project described by a remote core, with the host put back on its paths.
pub fn project_homeward(host: &str, mut project: Value) -> Value {
    put_back(&mut project, "path", |path| with_host(host, path));
    put_back(&mut project, "repository", |path| with_host(host, path));
    project
}

/// A path as the machine it is on names it, with or without the host on it.
pub fn on_machine(path: &str) -> String {
    match route(path) {
        Route::Local(rest) | Route::Remote { rest, .. } => rest,
    }
}

/// The path of a worktree a remote core made, with the host put back.
pub fn worktree_homeward(host: &str, made: Value) -> Value {
    match made {
        Value::String(path) => Value::String(with_host(host, &path)),
        other => other,
    }
}

/// The worktrees a remote core lists for a project, with the host put back
/// on where each is.
pub fn worktrees_homeward(host: &str, trees: Value) -> Value {
    each_homeward(host, trees, "path")
}

/// The past sessions a remote core lists for a project, with the host put
/// back on where each ran.
pub fn transcripts_homeward(host: &str, transcripts: Value) -> Value {
    each_homeward(host, transcripts, "cwd")
}

/// Legacy hosts cannot distinguish a failed ACP listing from an empty
/// one. Their rows are usable for display but cannot justify pruning.
pub fn listings_homeward(host: &str, agent: &str, mut answer: Value) -> Value {
    let legacy = answer.is_array();
    let mut lists = if legacy {
        answer
    } else {
        answer["listings"].take()
    };
    let uncertain = legacy
        && chord_core::adapter::Registry::default()
            .adapter_for(agent)
            .is_none();
    for list in lists.as_array_mut().into_iter().flatten() {
        if list.is_array() {
            let rows = transcripts_homeward(host, list.take());
            *list = if uncertain {
                json!({"unread":rows})
            } else {
                rows
            };
        } else if let Some(rows) = list.get_mut("complete") {
            *rows = transcripts_homeward(host, rows.take());
        } else if let Some(rows) = list.get_mut("unread") {
            *rows = transcripts_homeward(host, rows.take());
        } else {
            *list = json!({"unread":[]});
        }
    }
    lists
}

fn each_homeward(host: &str, mut list: Value, key: &str) -> Value {
    for entry in list.as_array_mut().into_iter().flatten() {
        put_back(entry, key, |path| with_host(host, path));
    }
    list
}

fn strip_host(host: &str, path: &str) -> Option<String> {
    match route(path) {
        Route::Remote { host: h, rest } if h == host => Some(rest),
        Route::Local(rest) => Some(rest),
        Route::Remote { .. } => None,
    }
}

/// Session store data returned from a remote core, with `{host}` put back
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

/// Session store data sent to a remote core for handover, with `{host}`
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

/// A session store change sent to a remote core, with `{host}` stripped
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
    /// Being opened for the first time this run.
    Opening,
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
    /// `network` any more. Says whether it ended early. The network is
    /// read with the lock let go of, so a nudge is never held up by it.
    fn wait(
        &self,
        since: u64,
        deadline: Option<Instant>,
        network: &BTreeSet<std::net::IpAddr>,
    ) -> bool {
        loop {
            {
                let count = self.count.lock().expect("nudge lock");
                if *count != since {
                    return true;
                }
                let now = Instant::now();
                if deadline.is_some_and(|deadline| now >= deadline) {
                    return false;
                }
                let step =
                    deadline.map_or(NETWORK_LOOK, |deadline| (deadline - now).min(NETWORK_LOOK));
                let count = self.heard.wait_timeout(count, step).expect("nudge lock").0;
                if *count != since {
                    return true;
                }
            }
            if chord_core::network::network_addresses() != *network {
                return true;
            }
        }
    }
}

/// What an opening came to: the daemon's answer to the hello, and what
/// was heard of the daemon, where one answered.
type Opened = (Result<Value, String>, Option<Value>);

/// What a connection does when it goes away, with the reason.
type OnLost = Arc<dyn Fn(&Value) + Send + Sync>;

/// What the connections need from the app around them: opening a host,
/// the switches a machine is told, telling the window, and whether there
/// is a network to try on. Tests stand in for it.
trait Reach: Send + Sync {
    /// A connection to a host with nothing opened yet, with what to do
    /// when it goes away.
    fn unopened(&self, host: &str, lost: OnLost) -> Arc<Connection>;
    /// Opens a connection, for the first time or again, and hands back the
    /// daemon's answer to the hello, and what the opening heard of the
    /// daemon, as [`REMOTE_DAEMON`] tells it, where one answered. Where
    /// `restart`, the hello asks for an older daemon there to be stopped
    /// and the build on the machine started in its place.
    fn reopen(&self, host: &str, connection: &Arc<Connection>, restart: bool) -> Opened;
    /// The hosts the user disconnected from, as kept across runs.
    fn let_go(&self) -> Vec<String>;
    /// Keeps whether the user disconnected from a host. Called under the
    /// hosts lock, so changes are kept one at a time, in order.
    fn keep_let_go(&self, host: &str, let_go: bool);
    /// This machine's notes and agents switches, as a machine is told them.
    fn switches(&self) -> Option<Value>;
    /// Tells the window where a host's connection stands.
    fn tell(&self, host: &str, state: Value);
    /// The name the account's device list has for the machine at `host`,
    /// where it has one.
    fn name(&self, host: &str) -> Option<String>;
    /// What errors call the machine at `host`: its name, or the host where
    /// no name is known.
    fn called(&self, host: &str) -> String {
        self.name(host).unwrap_or_else(|| host.to_string())
    }
    /// Tells the window what an opening heard of a host's daemon.
    fn tell_daemon(&self, _host: &str, _seen: Value) {}
    /// Whether there is no network to try on.
    fn offline(&self, network: &BTreeSet<std::net::IpAddr>) -> bool;
}

/// The app's own reach: the relay to the host, the switches stored here, and the
/// window told through events.
struct AppReach {
    app: AppHandle,
}

impl Reach for AppReach {
    fn unopened(&self, host: &str, lost: OnLost) -> Arc<Connection> {
        Connection::unopened(heard(self.app.clone(), host.to_string(), lost))
    }

    fn name(&self, host: &str) -> Option<String> {
        let relay = self.app.try_state::<Arc<crate::relay::Relay>>()?;
        relay.name(chord_core::remote_path::machine_of(host)?)
    }

    fn reopen(&self, host: &str, connection: &Arc<Connection>, restart: bool) -> Opened {
        if let Some(command) = stand_in(host) {
            return match command.and_then(|mut command| connection.reopen(&mut command)) {
                Ok(()) => greet(&self.called(host), connection, restart, false),
                Err(error) => (Err(error), None),
            };
        }
        match chord_core::remote_path::machine_of(host) {
            Some(machine) => {
                open_relay(&self.app, machine, &self.called(host), connection, restart)
            }
            None => (Err(NO_SSH.into()), None),
        }
    }

    fn let_go(&self) -> Vec<String> {
        files().map(|files| files.let_go()).unwrap_or_default()
    }

    fn keep_let_go(&self, host: &str, let_go: bool) {
        if let Ok(files) = files() {
            let _ = files.keep_let_go(host, let_go);
        }
    }

    fn switches(&self) -> Option<Value> {
        let home = chord_core::api::home_directory()?;
        Some(switches(
            &self.app.state::<Arc<chord_core::Core>>().registry(),
            &home,
        ))
    }

    fn tell(&self, host: &str, state: Value) {
        tell(&self.app, host, state);
    }

    fn tell_daemon(&self, host: &str, mut seen: Value) {
        seen["host"] = Value::String(host.to_string());
        let _ = self.app.emit(REMOTE_DAEMON, seen);
    }

    fn offline(&self, network: &BTreeSet<std::net::IpAddr>) -> bool {
        network.is_empty() && std::env::var_os("CHORD_REMOTE_COMMAND").is_none()
    }
}

/// The app's own files for remotes, under the user's home.
fn files() -> Result<Files, String> {
    let home = chord_core::api::home_directory().ok_or("no home directory")?;
    Ok(Files::new(&home))
}

struct Host {
    connection: Arc<Connection>,
    standing: Standing,
    nudge: Arc<Nudge>,
    /// Held while a try runs, so the retries and the user's own never
    /// open the same host twice at once.
    trying: Arc<Mutex<()>>,
    /// Which run of tries is the host's own. Each new run and each
    /// disconnect moves it on, and a run that sees another number ends,
    /// so one host never has two.
    round: u64,
    /// The last thing the window was told of the host, and when, for a
    /// window that starts later.
    told: Option<(Value, Instant)>,
    /// While it first opens: whether any caller wants it tried again
    /// should that fail, rather than forgotten.
    keep: bool,
    /// What the latest opening that reached the daemon heard of it, as
    /// [`REMOTE_DAEMON`] tells it.
    seen: Option<Value>,
    /// When the user asked for the daemon there to be restarted on the
    /// build the machine has. Only an opening that starts within
    /// [`RESTART_HOLD`] asks for it. The first opening that reaches a
    /// daemon ends the ask, whether it asked or not, and so does a
    /// disconnect.
    restart: Option<Instant>,
}

#[derive(Default)]
struct Screens(HashMap<String, Vec<String>>);

impl Screens {
    fn on(&self, host: &str) -> Option<Vec<String>> {
        if self.0.is_empty() {
            return None;
        }
        let mut ids = BTreeSet::new();
        for run in self.0.values().flatten() {
            if let Route::Remote { host: of, rest } = route(run) {
                if of == host && chord_core::remote_path::machine_of(host).is_some() {
                    ids.insert(rest);
                }
            }
        }
        Some(ids.into_iter().collect())
    }
}

pub struct Remotes {
    screens: Mutex<Screens>,
    reach: Box<dyn Reach>,
    me: Weak<Remotes>,
    hosts: Mutex<HashMap<String, Host>>,
    /// Host, call and showing. True once the owning page has gone.
    questions: Mutex<HashMap<(String, String, String), bool>>,
}

impl Remotes {
    #[cfg(all(test, unix))]
    pub(crate) fn for_test() -> Arc<Self> {
        Self::with(Box::<standing_tests::Fake>::default())
    }

    pub fn new(app: AppHandle) -> Arc<Self> {
        Self::with(Box::new(AppReach { app }))
    }

    /// Hosts the user disconnected from in an earlier run start out
    /// disconnected, and are not dialled until the user connects.
    fn with(reach: Box<dyn Reach>) -> Arc<Self> {
        Arc::new_cyclic(|me: &Weak<Self>| {
            let mut hosts = HashMap::new();
            for host in reach.let_go() {
                let connection = reach.unopened(&host, on_lost(me.clone(), &host));
                let mut known = Host::new(connection, Standing::Disconnected);
                known.told = Some((json!({ "state": "disconnected" }), Instant::now()));
                hosts.insert(host, known);
            }
            Self {
                reach,
                me: me.clone(),
                hosts: Mutex::new(hosts),
                screens: Mutex::default(),
                questions: Mutex::default(),
            }
        })
    }

    /// Each window names its visible panes, including split terminals.
    /// No report opens a connection.
    pub fn screen(&self, window: &str, view: Option<Vec<String>>) {
        let hosts = self.hosts.lock().expect("hosts lock");
        let mut screens = self.screens.lock().expect("screens lock");
        if let Some(view) = view {
            screens.0.insert(window.to_owned(), view);
        } else if screens.0.remove(window).is_none() {
            return;
        }
        for (host, known) in hosts.iter() {
            if chord_core::remote_path::machine_of(host).is_some() {
                known.connection.on_screen(if screens.0.is_empty() {
                    Some(Vec::new())
                } else {
                    screens.on(host)
                });
            }
        }
    }

    /// Track the showing before dispatch so a reload during registration
    /// also withdraws it when the host replies.
    pub fn conduct(
        self: &Arc<Self>,
        host: String,
        params: Value,
    ) -> impl FnOnce() -> Result<Value, String> {
        let remotes = Arc::clone(self);
        let opening = params["asking"] == true;
        let received = params["received"] == true;
        let request = if opening {
            &params["question"]["request"]
        } else {
            &params["request"]
        };
        let key = request.as_str().map(|r| {
            (
                host.clone(),
                params["id"].as_str().unwrap().to_owned(),
                r.to_owned(),
            )
        });
        if let Some(key) = &key {
            if opening {
                self.questions.lock().unwrap().insert(key.clone(), false);
            }
        }
        move || {
            let connection = remotes.connection(&host)?;
            let result = connection.call(chord_core::hub::CONDUCT_ASKING, params);
            if let Some(key) = key {
                if !opening
                    && result
                        .as_ref()
                        .is_ok_and(|v| v.get("phone").is_none() || received)
                {
                    remotes.questions.lock().unwrap().remove(&key);
                } else if opening && remotes.questions.lock().unwrap().get(&key) != Some(&false) {
                    remotes.withdraw(&connection, key);
                }
            }
            result
        }
    }

    pub fn conduct_window_closed(self: &Arc<Self>) {
        let hosts: BTreeSet<_> = self
            .questions
            .lock()
            .unwrap()
            .iter_mut()
            .map(|((host, _, _), gone)| {
                *gone = true;
                host.clone()
            })
            .collect();
        for host in hosts {
            if let Some(connection) = self.live_connection(&host) {
                let remotes = Arc::clone(self);
                std::thread::spawn(move || remotes.withdraw_from(&host, &connection));
            }
        }
    }

    fn withdraw_from(&self, host: &str, connection: &Connection) {
        let retired: Vec<_> = self
            .questions
            .lock()
            .unwrap()
            .iter()
            .filter(|((machine, _, _), gone)| machine == host && **gone)
            .map(|(key, _)| key.clone())
            .collect();
        for key in retired {
            self.withdraw(connection, key);
        }
    }

    fn withdraw(&self, connection: &Connection, key: (String, String, String)) {
        let params = json!({"id":key.1,"asking":false,"request":key.2,"received":true});
        if connection
            .call_within(chord_core::hub::CONDUCT_ASKING, params, HELLO)
            .is_ok()
        {
            self.questions.lock().unwrap().remove(&key);
        }
    }

    /// What errors call the machine at `host`.
    pub fn called(&self, host: &str) -> String {
        self.reach.called(host)
    }

    /// A closed view no longer takes the terminal's output, even after
    /// a connection still on its way back reconnects.
    pub fn detach_terminal(&self, host: &str, id: &str) {
        let connection = self
            .hosts
            .lock()
            .expect("hosts lock")
            .get(host)
            .map(|known| Arc::clone(&known.connection));
        if let Some(connection) = connection {
            connection.detach_terminal(id);
        }
    }

    /// Returns an already-open connection to `host` without opening one.
    pub fn live_connection(&self, host: &str) -> Option<Arc<Connection>> {
        let hosts = self.hosts.lock().expect("hosts lock");
        hosts
            .get(host)
            .filter(|known| known.standing == Standing::Connected && known.connection.is_alive())
            .map(|known| Arc::clone(&known.connection))
    }

    /// Whether the user let go of `host`, so nothing opens it again until
    /// they ask.
    pub fn let_go(&self, host: &str) -> bool {
        self.hosts
            .lock()
            .expect("hosts lock")
            .get(host)
            .is_some_and(|known| known.standing == Standing::Disconnected)
    }

    /// The connection to a host, opened the first time it is named. Opening
    /// puts the daemon on the machine first when it is missing or old. A
    /// host that does not open then is lost, as a connection that goes away
    /// is, and tried again from then on. A host whose connection was lost
    /// is not dialled from here: its retries are, and what asks meanwhile
    /// is told it is not connected.
    pub fn connection(&self, host: &str) -> Result<Arc<Connection>, String> {
        self.open_first(host, true)
    }

    /// A host's connection, opened where it never has been this run. The
    /// dial runs with the hosts let go of, so no other host's calls wait on
    /// it, and only one runs for a host at once: a caller that comes
    /// meanwhile waits for that one. Where `keep` and it does not open, the
    /// host is lost and tried again from then on; otherwise it is
    /// forgotten.
    fn open_first(&self, host: &str, keep: bool) -> Result<Arc<Connection>, String> {
        // The host may come out of a path the window keeps, which may name
        // one Chord reached over ssh, or nothing at all.
        check_host(host)?;
        let fresh = Arc::new(Mutex::new(()));
        // Held from before the host is entered, so a caller that finds it
        // opening waits for this dial to end.
        let dialling = fresh.lock().expect("trying lock");
        let connection = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            match hosts.get_mut(host) {
                Some(known) if known.standing == Standing::Opening => {
                    known.keep |= keep;
                    let trying = Arc::clone(&known.trying);
                    drop(hosts);
                    drop(dialling);
                    let _waited = trying.lock().expect("trying lock");
                    return self.standing_connection(host);
                }
                Some(_) => {
                    drop(hosts);
                    return self.standing_connection(host);
                }
                None => {
                    let connection = self.reach.unopened(host, on_lost(self.me.clone(), host));
                    if chord_core::remote_path::machine_of(host).is_some() {
                        connection.on_screen(self.screens.lock().expect("screens lock").on(host));
                    }
                    let mut known = Host::new(Arc::clone(&connection), Standing::Opening);
                    known.trying = Arc::clone(&fresh);
                    known.keep = keep;
                    hosts.insert(host.to_string(), known);
                    connection
                }
            }
        };
        let (opened, seen) = self.reach.reopen(host, &connection, false);
        self.saw(host, seen, false);
        let opened = opened.and_then(|_| {
            self.told_switches(&connection);
            // Going away before the host counts as connected is never
            // heard as lost: it is this opening's failure instead.
            if connection.is_alive() {
                Ok(())
            } else {
                Err(connection.explain("the connection closed"))
            }
        });
        let mut hosts = self.hosts.lock().expect("hosts lock");
        // The entry is this dial's own only while it is the one it made: a
        // host forgotten meanwhile may be opening again for another caller.
        let own = hosts
            .get(host)
            .filter(|known| Arc::ptr_eq(&known.trying, &fresh));
        let opening = own.is_some_and(|known| known.standing == Standing::Opening);
        let keep = own.is_some_and(|known| known.keep);
        match opened {
            Ok(()) if opening => {
                if let Some(known) = hosts.get_mut(host) {
                    known.standing = Standing::Connected;
                }
                drop(hosts);
                self.withdraw_from(host, &connection);
                Ok(connection)
            }
            // Let go of or forgotten while it opened.
            Ok(()) => {
                connection.close();
                Err(format!("Disconnected from {}.", self.reach.called(host)))
            }
            Err(error) if opening && keep => {
                if let Some(known) = hosts.get_mut(host) {
                    known.standing = Standing::Reconnecting;
                }
                drop(hosts);
                drop(dialling);
                self.keep_trying(host, 1, Some(error.clone()));
                Err(error)
            }
            Err(error) => {
                if opening {
                    hosts.remove(host);
                }
                connection.close();
                Err(error)
            }
        }
    }

    /// The connection to a host already entered, where it is connected.
    fn standing_connection(&self, host: &str) -> Result<Arc<Connection>, String> {
        let hosts = self.hosts.lock().expect("hosts lock");
        let Some(known) = hosts.get(host) else {
            return Err(format!("{} could not be reached.", self.reach.called(host)));
        };
        match known.standing {
            Standing::Connected if known.connection.is_alive() => Ok(Arc::clone(&known.connection)),
            Standing::Disconnected => {
                Err(format!("Disconnected from {}.", self.reach.called(host)))
            }
            _ => Err(format!("Reconnecting to {}.", self.reach.called(host))),
        }
    }

    /// The machine checks the notes and agents switches itself, so it is
    /// told this machine's. A daemon that does not know the call keeps its
    /// own.
    fn told_switches(&self, connection: &Connection) {
        if let Some(switches) = self.reach.switches() {
            let _ = connection.call_within("switches", switches, HELLO);
        }
    }

    /// Tells every machine reached the notes and agents switches of this
    /// one, as they are stored.
    pub fn follow_switches(&self) {
        let Some(switches) = self.reach.switches() else {
            return;
        };
        for connection in self.all() {
            let _ = connection.call("switches", switches.clone());
        }
    }

    /// Opens the connection, or says why it cannot, and what the daemon
    /// there calls itself. A host whose connection was lost or let go of
    /// is tried now; one let go of that does not open is tried again from
    /// then on, as a lost one is.
    pub fn connect(&self, host: &str) -> Result<Value, String> {
        check_host(host)?;
        let known = self
            .hosts
            .lock()
            .expect("hosts lock")
            .get(host)
            .map(|known| known.standing);
        let connection = match known {
            Some(Standing::Disconnected) => {
                let picked_up = self.set_reconnecting(host);
                match self.attempt(host) {
                    Ok(connection) => connection,
                    Err(error) => {
                        if picked_up {
                            self.keep_trying(host, 1, Some(error.clone()));
                        }
                        return Err(error);
                    }
                }
            }
            Some(Standing::Reconnecting) => self.attempt(host)?,
            _ => self.open_first(host, false)?,
        };
        let version = match connection.peer() {
            Some(peer) => Value::from(peer.version),
            None => connection.call_within("ping", Value::Null, HELLO)?["version"].take(),
        };
        Ok(
            json!({ "host": host, "version": version, "canCreateProject": connection.can_create_project() }),
        )
    }

    /// Keeps what an opening heard of a host's daemon, and whether it asked
    /// for a restart, and tells the window.
    fn saw(&self, host: &str, seen: Option<Value>, restarted: bool) {
        let Some(mut seen) = seen else {
            return;
        };
        seen["restarted"] = Value::Bool(restarted);
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64);
        seen["at"] = Value::from(at);
        if let Some(known) = self.hosts.lock().expect("hosts lock").get_mut(host) {
            known.seen = Some(seen.clone());
        }
        self.reach.tell_daemon(host, seen);
    }

    /// What the latest opening of each host heard of its daemon this run,
    /// as [`REMOTE_DAEMON`] tells it, for a window that starts later.
    pub fn daemons(&self) -> Vec<Value> {
        let hosts = self.hosts.lock().expect("hosts lock");
        hosts
            .iter()
            .filter_map(|(host, known)| {
                let mut seen = known.seen.clone()?;
                seen["host"] = Value::String(host.clone());
                Some(seen)
            })
            .collect()
    }

    /// Restarts the daemon on a host on the build the machine has, where
    /// that is newer: its connection is opened again with a hello that
    /// asks for it, which stops the daemon there and every session and
    /// terminal it runs, and the window hears it as a connection lost and
    /// back. A host let go of is connected again for it. A host not known
    /// here, or still opening for the first time, is not restarted.
    pub fn restart(&self, host: &str) -> Result<(), String> {
        let standing = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            let Some(known) = hosts.get_mut(host) else {
                return Err(format!("{} is not connected.", self.reach.called(host)));
            };
            if known.standing == Standing::Opening {
                return Err(format!(
                    "{} is still connecting. Restart it once it is connected.",
                    self.reach.called(host)
                ));
            }
            known.restart = Some(Instant::now());
            (
                known.standing,
                Arc::clone(&known.connection),
                Arc::clone(&known.nudge),
            )
        };
        match standing {
            (Standing::Connected, connection, _) => {
                connection.close();
                self.lost(host, &Value::String("restarting".into()));
            }
            (Standing::Reconnecting, _, nudge) => nudge.nudge(),
            (Standing::Disconnected, _, _) => {
                if self.set_reconnecting(host) {
                    self.keep_trying(host, 0, None);
                }
            }
            (Standing::Opening, _, _) => {}
        }
        Ok(())
    }

    /// Asks the daemon on a connected host to step aside where it runs
    /// nothing, so the newer build on the machine takes its place: the
    /// connection then goes and is opened again to the new daemon. Says
    /// whether it stepped aside.
    pub fn retire(&self, host: &str) -> Result<bool, String> {
        let connection = self
            .live_connection(host)
            .ok_or_else(|| format!("{} is not connected.", self.reach.called(host)))?;
        let answer = connection.call_within("daemon_retire", Value::Null, RETIRE_WAIT)?;
        Ok(answer["retired"] == true)
    }

    /// The machine at `host` is there again: a lost connection to it waiting
    /// between tries is tried now. One the user let go of stays let go of.
    pub fn there_again(&self, host: &str) {
        if let Some(known) = self.hosts.lock().expect("hosts lock").get(host) {
            if known.standing == Standing::Reconnecting {
                known.nudge.nudge();
            }
        }
    }

    /// Tries a lost connection again now, or one let go of, without
    /// waiting for the answer: the window hears how it goes. A connection
    /// that went away unheard is lost from here.
    pub fn retry(&self, host: &str) {
        let standing = self
            .hosts
            .lock()
            .expect("hosts lock")
            .get(host)
            .map(|known| {
                (
                    known.standing,
                    known.connection.is_alive(),
                    Arc::clone(&known.nudge),
                )
            });
        match standing {
            Some((Standing::Reconnecting, _, nudge)) => nudge.nudge(),
            Some((Standing::Disconnected, _, _)) => {
                if self.set_reconnecting(host) {
                    self.keep_trying(host, 0, None);
                }
            }
            Some((Standing::Connected, false, _)) => {
                self.lost(host, &Value::String("the connection closed".into()));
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
            known.restart = None;
            known.round += 1;
            known.nudge.nudge();
            // Kept under the same lock as the standing, so the file follows
            // the order the standing changed in.
            self.reach.keep_let_go(host, true);
            Arc::clone(&known.connection)
        };
        connection.close();
        self.tell(host, json!({ "state": "disconnected" }));
    }

    /// Forgets a host altogether, its connection closed.
    #[cfg(all(test, unix))]
    fn forget(&self, host: &str) {
        let known = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            self.reach.keep_let_go(host, false);
            hosts.remove(host)
        };
        if let Some(known) = known {
            known.nudge.nudge();
            known.connection.close();
        }
    }

    /// Returns the runs to confirm, or null once the host stopped them.
    pub fn stop_checked(&self, host: &str, confirmed: Option<Value>) -> Result<Value, String> {
        self.connection(host)?.call_within(
            "sessions_stop_checked",
            confirmed.unwrap_or(Value::Null),
            STOP_WAIT,
        )
    }

    /// Stops every session and terminal on a host, waiting at most
    /// [`STOP_WAIT`] for it to say so.
    pub fn stop_sessions(&self, host: &str) -> Result<(), String> {
        let connection = self.connection(host)?;
        connection
            .call_within("sessions_stop_all", Value::Null, STOP_WAIT)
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

    /// Where each host that is not connected stands, as the window was
    /// last told it, the wait to the next try counted down since: for a
    /// window that opens or loads again meanwhile.
    pub fn states(&self) -> Vec<Value> {
        let hosts = self.hosts.lock().expect("hosts lock");
        hosts
            .iter()
            .filter(|(_, known)| known.standing != Standing::Connected)
            .filter_map(|(host, known)| {
                let (state, at) = known.told.as_ref()?;
                let mut state = state.clone();
                if let Some(next) = state["nextIn"].as_u64() {
                    let gone = at.elapsed().as_millis() as u64;
                    state["nextIn"] = Value::from(next.saturating_sub(gone));
                }
                state["host"] = Value::String(host.clone());
                Some(state)
            })
            .collect()
    }

    /// The system woke: every lost connection is tried again now, and
    /// every one that still counts as connected is asked to answer within
    /// [`WAKE_ANSWER`]. One that does not is closed, which loses it, so
    /// its tries start at once rather than when the connection notices.
    ///
    /// The asking waits for the network to be back, and for it to have
    /// been back [`WAKE_SETTLE`], since a system says it woke before it
    /// has joined its network; with no network within [`WAKE_NETWORK`],
    /// nothing is asked, and a dead connection is found by its own checks.
    /// A host whose daemon does not keep its sessions is not asked, since
    /// closing its connection would end them. A connection opened again
    /// while it was asked is not closed for the opening it replaced.
    pub fn woke(&self) {
        let mut asked = Vec::new();
        for known in self.hosts.lock().expect("hosts lock").values() {
            match known.standing {
                Standing::Reconnecting => known.nudge.nudge(),
                Standing::Connected if known.connection.keeps_sessions() => {
                    let connection = Arc::clone(&known.connection);
                    let opening = connection.opening();
                    asked.push((connection, opening));
                }
                Standing::Opening | Standing::Connected | Standing::Disconnected => {}
            }
        }
        if asked.is_empty() {
            return;
        }
        let me = self.me.clone();
        std::thread::spawn(move || {
            match me.upgrade() {
                Some(remotes) if remotes.network_within(WAKE_NETWORK) => {}
                _ => return,
            }
            std::thread::sleep(WAKE_SETTLE);
            for (connection, opening) in asked {
                std::thread::spawn(move || {
                    if connection
                        .call_within("ping", Value::Null, WAKE_ANSWER)
                        .is_err()
                    {
                        connection.close_opening(opening);
                    }
                });
            }
        });
    }

    /// Waits up to `within` for there to be a network to reach a host on.
    fn network_within(&self, within: Duration) -> bool {
        let deadline = std::time::Instant::now() + within;
        loop {
            if !self
                .reach
                .offline(&chord_core::network::network_addresses())
            {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(WAKE_LOOK);
        }
    }

    /// A host's connection went away. Unless the user let go of it, it is
    /// tried again until it opens. An opening's end can be heard after the
    /// one that took its place connected, so a connection that is alive is
    /// not lost.
    fn lost(&self, host: &str, reason: &Value) {
        let kept = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            let Some(known) = hosts.get_mut(host) else {
                return;
            };
            if known.standing != Standing::Connected || known.connection.is_alive() {
                return;
            }
            known.standing = Standing::Reconnecting;
            keeps(&known.connection)
        };
        self.tell(
            host,
            json!({ "state": "reconnecting", "kept": kept, "tries": 0, "trying": true, "nextIn": null, "offline": false, "reason": reason }),
        );
        self.keep_trying(host, 0, None);
    }

    /// Takes a host let go of back to being reconnected, and tells the
    /// window. Says whether it was let go of.
    fn set_reconnecting(&self, host: &str) -> bool {
        let kept = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            match hosts.get_mut(host) {
                Some(known) if known.standing == Standing::Disconnected => {
                    known.standing = Standing::Reconnecting;
                    self.reach.keep_let_go(host, false);
                    keeps(&known.connection)
                }
                _ => return false,
            }
        };
        self.tell(
            host,
            json!({ "state": "reconnecting", "kept": kept, "tries": 0, "trying": true, "nextIn": null, "offline": false }),
        );
        true
    }

    /// Tells the window where a host stands, and keeps it for a window
    /// that starts later.
    fn tell(&self, host: &str, state: Value) {
        if let Some(known) = self.hosts.lock().expect("hosts lock").get_mut(host) {
            known.told = Some((state.clone(), Instant::now()));
        }
        self.reach.tell(host, state);
    }

    /// Tries a lost host on a thread of its own until it opens or is let
    /// go of: at once, or after a wait where `failed` says a try just
    /// failed, then after waits that grow to [`LONGEST_WAIT`]. Any run of
    /// tries the host had before ends.
    fn keep_trying(&self, host: &str, tries: u32, failed: Option<String>) {
        let round = {
            let mut hosts = self.hosts.lock().expect("hosts lock");
            let Some(known) = hosts.get_mut(host) else {
                return;
            };
            known.round += 1;
            known.nudge.nudge();
            known.round
        };
        let Some(remotes) = self.me.upgrade() else {
            return;
        };
        let host = host.to_string();
        std::thread::spawn(move || remotes.tries(&host, round, tries, failed));
    }

    fn tries(&self, host: &str, round: u64, mut tries: u32, mut failed: Option<String>) {
        loop {
            let Some((nudge, kept)) = self.reconnecting(host, round) else {
                return;
            };
            let network = chord_core::network::network_addresses();
            let since = nudge.now();
            if let Some(reason) = failed.take() {
                let wait = wait_after(tries);
                self.tell(
                    host,
                    json!({ "state": "reconnecting", "kept": kept, "tries": tries, "trying": false, "nextIn": wait.as_millis() as u64, "offline": false, "reason": reason }),
                );
                nudge.wait(since, Some(Instant::now() + wait), &network);
                continue;
            }
            if self.reach.offline(&network) {
                // On no network, nothing is tried and no wait grows: the
                // next try is when there is one.
                self.tell(
                    host,
                    json!({ "state": "reconnecting", "kept": kept, "tries": tries, "trying": false, "nextIn": null, "offline": true }),
                );
                nudge.wait(since, None, &network);
                continue;
            }
            self.tell(
                host,
                json!({ "state": "reconnecting", "kept": kept, "tries": tries, "trying": true, "nextIn": null, "offline": false }),
            );
            match self.attempt(host) {
                Ok(_) => return,
                Err(error) => {
                    tries += 1;
                    failed = Some(error);
                }
            }
        }
    }

    /// The host's nudge and whether its sessions go on without it, while
    /// it is being reconnected by the run of tries `round`.
    fn reconnecting(&self, host: &str, round: u64) -> Option<(Arc<Nudge>, bool)> {
        let hosts = self.hosts.lock().expect("hosts lock");
        let known = hosts.get(host)?;
        (known.standing == Standing::Reconnecting && known.round == round)
            .then(|| (Arc::clone(&known.nudge), keeps(&known.connection)))
    }

    /// One try at opening a lost host again, with the hello naming where
    /// this end was. Once it opens, the ptys shown here are asked for what
    /// they wrote meanwhile, and the window is told what it missed. A
    /// connection that went away again before the host counts as connected
    /// is a failed try, since its going away was not heard as lost.
    fn attempt(&self, host: &str) -> Result<Arc<Connection>, String> {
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
            Some(Standing::Connected) if connection.is_alive() => return Ok(connection),
            Some(Standing::Reconnecting) => {}
            Some(Standing::Connected) => {
                return Err(format!("Reconnecting to {}.", self.reach.called(host)))
            }
            _ => return Err(format!("Disconnected from {}.", self.reach.called(host))),
        }
        let before = connection.instance();
        // A connection never opened this run had nothing shown here, so
        // nothing was missed.
        let first = connection.peer().is_none();
        let restart = self
            .hosts
            .lock()
            .expect("hosts lock")
            .get_mut(host)
            .is_some_and(|known| {
                known.restart = known.restart.filter(|asked| asked.elapsed() < RESTART_HOLD);
                known.restart.is_some()
            });
        let (answer, seen) = self.reach.reopen(host, &connection, restart);
        // An opening that reached a daemon, let in or refused, ends the
        // ask, whether it asked or was under way before the user did: the
        // window hears from the daemon event whether it asked. One that
        // did not reach the machine leaves it for the next try.
        if answer.is_ok() || seen.is_some() {
            if let Some(known) = self.hosts.lock().expect("hosts lock").get_mut(host) {
                known.restart = None;
            }
        }
        self.saw(host, seen, restart);
        let answer = answer?;
        self.told_switches(&connection);
        let resumed = first || answer["resumed"] == true;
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
                // The connection's going away is heard as lost only once
                // the host counts as connected, so it is looked at under
                // the same lock that makes it so.
                Some(known) if known.standing == Standing::Reconnecting => {
                    if !connection.is_alive() {
                        return Err(connection.explain("the connection closed"));
                    }
                    known.standing = Standing::Connected;
                }
                // Let go of while the try ran.
                _ => {
                    connection.close();
                    return Err(format!("Disconnected from {}.", self.reach.called(host)));
                }
            }
        }
        self.withdraw_from(host, &connection);
        self.tell(host, back(host, &answer, resumed, same, &ended));
        Ok(connection)
    }
}

impl Host {
    fn new(connection: Arc<Connection>, standing: Standing) -> Self {
        Self {
            connection,
            standing,
            nudge: Arc::new(Nudge::default()),
            trying: Arc::new(Mutex::new(())),
            round: 0,
            told: None,
            keep: false,
            seen: None,
            restart: None,
        }
    }
}

/// What a host's connection does when it goes away: the host is lost.
fn on_lost(me: Weak<Remotes>, host: &str) -> OnLost {
    let host = host.to_string();
    Arc::new(move |reason| {
        if let Some(remotes) = me.upgrade() {
            remotes.lost(&host, reason);
        }
    })
}

/// Whether the sessions on a host go on without its connection. A machine
/// not reached yet this run is taken to keep them, as the daemon this app
/// asks for does.
fn keeps(connection: &Connection) -> bool {
    connection.peer().is_none() || connection.keeps_sessions()
}

/// The window's news that a lost host is back: whether everything missed
/// came, and where it did not, what runs there now. Sessions of another
/// instance than the one before are none of the window's.
fn back(host: &str, answer: &Value, resumed: bool, same: bool, ended: &[String]) -> Value {
    let ended: Vec<String> = ended.iter().map(|id| with_host_id(host, id)).collect();
    let mut news = json!({ "state": "connected", "resumed": resumed, "ended": ended });
    if let Some(questions) = answer.get("questions") {
        news["questions"] = questions.clone();
    }
    if resumed {
        return news;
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
    let requested: Vec<_> = answer["sessions"]["requestedStops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|_| same)
        .filter_map(Value::as_str)
        .map(|id| with_host_id(host, id))
        .collect();
    news["sessions"] = json!({ "integrated": listed("integrated"), "stopped": listed("stopped"), "requestedStops": requested });
    news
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

/// What is said of a host Chord reached over ssh.
const NO_SSH: &str = "Chord no longer uses ssh. Run ~/.chord/bin/chord-remote sign-in on that machine, or just chord-remote sign-in if Homebrew installed it, then open the project again from Project on another machine";

/// Checks a host: `chord://` and a machine id.
fn check_host(host: &str) -> Result<(), String> {
    if host.starts_with(chord_core::remote_path::SSH) {
        return Err(NO_SSH.into());
    }
    match chord_core::remote_path::machine_of(host) {
        Some(machine) => check_machine(machine),
        None => Err("no machine named".into()),
    }
}

/// A machine id as one of the account's machines names itself: letters,
/// digits and dashes, not starting with a dash.
fn check_machine(machine: &str) -> Result<(), String> {
    if !machine.starts_with('-')
        && machine
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        Ok(())
    } else {
        Err("a machine id can only have letters, digits and -, and cannot start with -".into())
    }
}

/// The notes and agents switches stored on this machine, as a machine
/// reached from it is told them.
fn switches(registry: &chord_core::adapter::Registry, home: &std::path::Path) -> Value {
    let settings = chord_core::settings::read_from(registry, home);
    json!({ "notesOn": settings.notes_on, "agentsOn": settings.agents_on })
}

/// What a connection does with what the far end says: events go to the
/// window with the host put back on, and the connection going away is the
/// host lost. One of the account's machines that says it is going to sleep
/// is listed asleep from then on.
fn heard<R: tauri::Runtime>(
    app: AppHandle<R>,
    host: String,
    lost: OnLost,
) -> chord_core::client::OnEvent {
    Box::new(move |event, payload| {
        if event == CLOSED {
            lost(&payload);
        } else if event == chord_core::relay_client::HOST_SLEEPING {
            let relay = app.try_state::<Arc<crate::relay::Relay>>();
            if let (Some(relay), Some(machine)) =
                (relay, chord_core::remote_path::machine_of(&host))
            {
                relay.slept(&app, machine);
            }
        } else if chord_core::events::of_its_machine(event) {
            // The window follows the settings, look and Chord account of
            // the machine it runs on, never another's: the account's
            // overview there lists this machine's sessions as another's.
            // Of its own it tells a machine it reaches only the notes and
            // agents switches.
        } else {
            let _ = app.emit(event, homeward(&host, event, payload));
        }
    })
}

/// Opens a connection to one of the account's machines through the relay:
/// a session to the device that is that machine now, and the hello over
/// it. The answer has to name the machine, since a device id can be
/// handed on when a machine signs in again.
fn open_relay(
    app: &AppHandle,
    machine: &str,
    name: &str,
    connection: &Arc<Connection>,
    restart: bool,
) -> Opened {
    let relay = app.state::<Arc<crate::relay::Relay>>();
    let core = app.state::<Arc<chord_core::Core>>();
    let client = match relay.client(app, &core) {
        Ok(client) => client,
        Err(error) => return (Err(format!("{name}: {error}")), None),
    };
    let device = match client.device_of(machine) {
        Ok(device) => device,
        Err(error) => return (Err(format!("{name}: {error}")), None),
    };
    match client.open(device) {
        Ok(carried) => connection.reopen_carried(carried),
        Err(error) => return (Err(format!("{name}: {error}")), None),
    }
    let (answer, seen) = greet(name, connection, restart, true);
    let answer = answer.and_then(|said| {
        if said["machine"].as_str() == Some(machine) {
            client.machines().learn(machine, device);
            Ok(said)
        } else {
            connection.close();
            Err(format!(
                "{name}: the device that was this machine is another machine now; open it again from Project on another machine"
            ))
        }
    });
    (answer, seen)
}

/// The first exchange over a connection just opened: it proves the daemon
/// is there and agrees a protocol. `host` names the machine in errors.
fn greet(host: &str, connection: &Arc<Connection>, restart: bool, relay: bool) -> Opened {
    let answer = connection.hello(introduction(client_by(), restart, relay), HELLO);
    let said = answer.clone().unwrap_or(Value::Null);
    let about = connection.about().unwrap_or(Value::Null);
    let (agreed, daemon) = match greeting(host, answer) {
        Greeting::Speaks(peer) => {
            let version = peer.version.clone();
            (Ok(peer), Some((version, None)))
        }
        Greeting::Refused(error, side) => (Err(error), side.map(|(v, behind)| (v, Some(behind)))),
        Greeting::Older => match connection.call_within("ping", Value::Null, HELLO) {
            Ok(ping) => {
                let agreed = same_version(host, &ping);
                let version = ping["version"].as_str().unwrap_or("?").to_string();
                let behind = agreed.is_err().then_some(protocol::Behind::Daemon);
                (agreed, Some((version, behind)))
            }
            Err(error) => (Err(error), None),
        },
    };
    let seen = daemon.map(|(version, behind)| seen(&version, behind, &about));
    match agreed {
        Ok(peer) => {
            connection.agree(peer);
            (Ok(said), seen)
        }
        Err(error) => {
            connection.close();
            (Err(error), seen)
        }
    }
}

/// What an opening heard of a daemon, as [`REMOTE_DAEMON`] tells it: its
/// version, the side to update where it was refused, and what its answer
/// said of it besides.
fn seen(version: &str, refused: Option<protocol::Behind>, about: &Value) -> Value {
    json!({
        "version": version,
        "waiting": about["waiting"],
        "installed": about["installed"],
        "refused": refused.map(|behind| match behind {
            protocol::Behind::Daemon => "daemon",
            protocol::Behind::App => "app",
        }),
        "running": about["running"],
    })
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

/// This app as a client of the machines it reaches: the id it keeps
/// across its runs, read once a run, and this computer's name.
pub fn client_by() -> chord_core::caller::By {
    static CLIENT: OnceLock<String> = OnceLock::new();
    let client = CLIENT.get_or_init(|| match files() {
        Ok(files) => files.client_id(),
        Err(_) => uuid::Uuid::new_v4().to_string(),
    });
    chord_core::caller::By {
        client: client.clone(),
        label: chord_core::account_here::host_name().to_string(),
    }
}

/// The hello this app opens every connection with: who it is, `by`, the
/// protocols it speaks, that it wants the daemon that keeps sessions
/// between connections, that it carries out only the calls that name it
/// conductor, and that it repairs frames lost on the way, which a relay
/// session does where the daemon's answer says so too. Where `restart`, it
/// asks for an older daemon there to be stopped and the build on the
/// machine started.
fn introduction(by: chord_core::caller::By, restart: bool, relay: bool) -> Value {
    let mut hello = json!({
        "client": by.client,
        "label": by.label,
        "protocol": [PROTOCOL_OLDEST, PROTOCOL],
        "daemon": true,
        "conducts": true,
        "can": [protocol::FRAME_REPAIR],
    });
    if relay {
        hello["can"]
            .as_array_mut()
            .unwrap()
            .push(json!(protocol::ON_SCREEN));
    }
    if restart {
        hello["restart"] = Value::Bool(true);
    }
    hello
}

/// What a daemon's answer to the hello makes of the connection.
#[derive(Debug, PartialEq, Eq)]
enum Greeting {
    /// The daemon picked a protocol this app speaks.
    Speaks(Peer),
    /// The daemon has no hello: a build from before protocol numbers,
    /// which connects only at this app's own version.
    Older,
    /// The daemon refused, or answered what this app cannot speak: why,
    /// and the daemon's version and the side to update where it is a
    /// matter of versions.
    Refused(String, Option<(String, protocol::Behind)>),
}

fn greeting(host: &str, answer: Result<Value, String>) -> Greeting {
    let answer = match answer {
        Err(error) if protocol::unknown_method(&error) => return Greeting::Older,
        // The daemon's refusal names no machine; the relay's errors do.
        Err(error) if error.starts_with("chord-remote ") => {
            let side = protocol::refused(&error);
            return Greeting::Refused(format!("{host}: {error}"), side);
        }
        Err(error) => return Greeting::Refused(error, None),
        Ok(answer) => answer,
    };
    let version = answer["version"].as_str().unwrap_or("?");
    let Some(picked) = answer["protocol"]
        .as_u64()
        .and_then(|picked| u32::try_from(picked).ok())
    else {
        return Greeting::Refused(
            format!("{host}: chord-remote {version} there answered the hello with no protocol"),
            None,
        );
    };
    let ours = [PROTOCOL_OLDEST, PROTOCOL];
    match protocol::pick([picked, picked], ours) {
        Ok(_) => Greeting::Speaks(Peer {
            protocol: Some(picked),
            version: version.to_string(),
        }),
        Err(behind) => Greeting::Refused(
            format!(
                "{host}: {}",
                protocol::refusal(version, [picked, picked], ours, behind)
            ),
            Some((version.to_string(), behind)),
        ),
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

/// What carries the conversation in place of the relay where a test names
/// it in `CHORD_REMOTE_COMMAND`, `{host}` replaced.
fn stand_in(host: &str) -> Option<Result<Command, String>> {
    let template = std::env::var("CHORD_REMOTE_COMMAND").ok()?;
    let mut parts = template
        .split_whitespace()
        .map(|part| part.replace("{host}", host));
    let Some(program) = parts.next() else {
        return Some(Err("CHORD_REMOTE_COMMAND names no program".into()));
    };
    let mut command = Command::new(program);
    command.args(parts).envs(&env::environment().vars);
    Some(Ok(command))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not on Windows, where the test binary cannot link the mock runtime;
    /// `Cargo.toml` says why.
    #[cfg(not(windows))]
    #[test]
    fn a_reached_machine_s_own_account_settings_and_look_do_not_reach_the_window() {
        use tauri::Listener;

        let app = tauri::test::mock_app();
        let told = Arc::new(Mutex::new(Vec::<String>::new()));
        for event in [
            chord_core::account_here::ACCOUNT_CHANGED,
            chord_core::settings::SETTINGS_CHANGED,
            chord_core::settings::SETTINGS_MISSING,
            chord_core::styles::USER_STYLES_CHANGED,
            chord_core::watch::GIT_CHANGED,
        ] {
            let told = Arc::clone(&told);
            app.listen_any(event, move |_| told.lock().unwrap().push(event.to_string()));
        }
        let on_event = heard(
            app.handle().clone(),
            "chord://box".into(),
            Arc::new(|_: &Value| {}),
        );
        on_event(
            chord_core::account_here::ACCOUNT_CHANGED,
            json!({"seq": 9, "elsewhere": []}),
        );
        on_event(chord_core::settings::SETTINGS_CHANGED, json!({}));
        on_event(chord_core::settings::SETTINGS_MISSING, json!({}));
        on_event(chord_core::styles::USER_STYLES_CHANGED, json!({}));
        on_event(chord_core::watch::GIT_CHANGED, json!({"root": "/srv/api"}));
        assert_eq!(*told.lock().unwrap(), vec![chord_core::watch::GIT_CHANGED]);
    }

    #[test]
    fn the_sessions_a_machine_holds_come_home_with_its_host_on_their_paths_and_runs() {
        let held = homeward(
            "chord://box",
            chord_core::sessions_held::SESSIONS_HELD,
            json!({ "rows": [{ "token": "t-1", "project": "/srv/api", "cwd": null, "run": "int-4" }] }),
        );
        assert_eq!(held["host"], "chord://box");
        assert_eq!(held["rows"][0]["project"], "chord://box/srv/api");
        assert_eq!(held["rows"][0]["cwd"], Value::Null);
        assert_eq!(held["rows"][0]["run"], "chord://box#int-4");
        assert_eq!(held["rows"][0]["token"], "t-1");
        let resumed = held_start_homeward(
            "chord://box",
            json!({ "id": "int-5", "sessionId": "conversation" }),
        );
        assert_eq!(resumed["id"], "chord://box#int-5");
        assert_eq!(resumed["sessionId"], "conversation");
        let read = homeward(
            "chord://box",
            chord_core::sessions_held::SESSIONS_HELD_READ,
            json!({ "token": "t-1" }),
        );
        assert_eq!(read, json!({ "token": "t-1", "host": "chord://box" }));
    }

    #[test]
    fn a_running_entry_keeps_its_project_only_where_it_is_a_path_on_that_host() {
        let entry = |project: Value| json!({"id": "int-4", "about": {"kind": "integrated", "project": project}});
        let kept = running_homeward("chord://box", entry(json!("/srv/api")));
        assert_eq!(kept["id"], "chord://box#int-4");
        assert_eq!(kept["about"]["project"], "chord://box/srv/api");
        // Each would name another host, a pty, or nothing on this one.
        for crafted in [
            json!("en/srv/api"),
            json!(".lan/srv/api"),
            json!("@other/srv/api"),
            json!(":2222/srv/api"),
            json!("#int-9"),
            json!("chord://other/srv/api"),
            json!(""),
            json!(7),
        ] {
            let dropped = running_homeward("chord://box", entry(crafted.clone()));
            assert_eq!(dropped["about"], Value::Null, "{crafted}");
            assert_eq!(dropped["id"], "chord://box#int-4");
        }
        let hashed = running_homeward("chord://box", entry(json!("/srv/a#1")));
        assert_eq!(hashed["about"]["project"], "chord://box/srv/a#1");
        assert_eq!(
            route(hashed["about"]["project"].as_str().unwrap()),
            Route::Remote {
                host: "chord://box".into(),
                rest: "/srv/a#1".into()
            }
        );
        let unsaid = running_homeward(
            "chord://box",
            json!({"id": "pty-2", "about": {"kind": "shell"}}),
        );
        assert_eq!(unsaid["about"], json!({"kind": "shell"}));
    }

    #[test]
    fn all_visible_windows_share_one_screen_report_per_machine() {
        let mut screens = Screens::default();
        assert_eq!(screens.on("chord://one"), None);
        screens.0.insert(
            "main".into(),
            vec![
                "chord://one#run".into(),
                "local".into(),
                "ssh://old#pty".into(),
            ],
        );
        screens.0.insert(
            "second".into(),
            vec!["chord://one#shell".into(), "chord://two#run".into()],
        );
        assert_eq!(screens.on("chord://one").unwrap(), ["run", "shell"]);
        assert_eq!(screens.on("chord://two").unwrap(), ["run"]);
        assert!(screens.on("ssh://old").unwrap().is_empty());
        screens.0.remove("main");
        assert_eq!(screens.on("chord://one").unwrap(), ["shell"]);
    }

    #[test]
    fn the_hello_offers_frame_repair_on_every_opening() {
        for restart in [false, true] {
            let by = chord_core::caller::By {
                client: "desk".into(),
                label: "Desk".into(),
            };
            let ssh = introduction(by.clone(), restart, false);
            assert!(!protocol::can(&ssh, protocol::ON_SCREEN));
            let hello = introduction(by, restart, true);
            assert!(protocol::can(&hello, protocol::FRAME_REPAIR), "{hello}");
            assert!(protocol::can(&hello, protocol::ON_SCREEN), "{hello}");
        }
    }

    #[test]
    fn a_daemon_that_picks_a_protocol_this_app_speaks_is_connected() {
        let answer = json!({"protocol": PROTOCOL, "version": "9.9.9", "resumed": false});
        assert_eq!(
            greeting("chord://lab", Ok(answer)),
            Greeting::Speaks(Peer {
                protocol: Some(PROTOCOL),
                version: "9.9.9".into()
            })
        );
    }

    #[test]
    fn a_daemon_without_a_hello_is_asked_for_its_version_and_must_match() {
        let old = Err("no such method: hello".to_string());
        assert_eq!(greeting("chord://lab", old), Greeting::Older);
        let ours = json!({"version": env!("CARGO_PKG_VERSION")});
        assert_eq!(
            same_version("chord://lab", &ours),
            Ok(Peer {
                protocol: None,
                version: env!("CARGO_PKG_VERSION").into()
            })
        );
        let error = same_version("chord://lab", &json!({"version": "0.9.0"})).unwrap_err();
        assert_eq!(
            error,
            format!(
                "chord://lab runs daemon 0.9.0 and this app is {}; update chord-remote there",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn a_refusal_says_which_side_to_update() {
        // The daemon's own refusal is shown with the machine it came from;
        // The relay's errors, which name it already, as they are.
        let refused = protocol::refusal("2.0.0", [5, 6], [1, 1], protocol::Behind::App);
        assert_eq!(
            greeting("chord://lab", Err(refused.clone())),
            Greeting::Refused(
                format!("chord://lab: {refused}"),
                Some(("2.0.0".into(), protocol::Behind::App))
            )
        );
        let relay = "lab: the machine could not be reached".to_string();
        assert_eq!(
            greeting("chord://lab", Err(relay.clone())),
            Greeting::Refused(relay, None)
        );
        // A protocol this app does not speak, picked anyway.
        let ahead = json!({"protocol": PROTOCOL + 1, "version": "2.0.0"});
        let Greeting::Refused(error, side) = greeting("chord://lab", Ok(ahead)) else {
            panic!("a protocol past this app's range is refused");
        };
        assert!(
            error.starts_with("chord://lab: chord-remote 2.0.0 there"),
            "{error}"
        );
        assert!(error.ends_with("update this app"), "{error}");
        assert_eq!(side, Some(("2.0.0".into(), protocol::Behind::App)));
        let behind = json!({"protocol": 0, "version": "0.1.0"});
        let Greeting::Refused(error, side) = greeting("chord://lab", Ok(behind)) else {
            panic!("a protocol before this app's range is refused");
        };
        assert!(error.ends_with("update chord-remote there"), "{error}");
        assert_eq!(side, Some(("0.1.0".into(), protocol::Behind::Daemon)));
        let empty = greeting("chord://lab", Ok(json!({"version": "2.0.0"})));
        assert!(matches!(empty, Greeting::Refused(error, None) if error.contains("no protocol")));
    }

    #[test]
    fn what_was_heard_of_a_daemon_says_what_waits_and_what_to_update() {
        let about = json!({"waiting": "0.9.4", "installed": "brew", "running": {"integrated": 4, "ptys": 2}});
        let heard = seen("0.8.2", Some(protocol::Behind::Daemon), &about);
        assert_eq!(heard["version"], "0.8.2");
        assert_eq!(heard["waiting"], "0.9.4");
        assert_eq!(heard["installed"], "brew");
        assert_eq!(heard["refused"], "daemon");
        assert_eq!(heard["running"]["ptys"], 2);
        let plain = seen("0.9.4", None, &Value::Null);
        assert_eq!(
            plain,
            json!({"version": "0.9.4", "waiting": null, "installed": null, "refused": null, "running": null})
        );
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
            route("chord://lab/home/ada/repo"),
            Route::Remote {
                host: "chord://lab".into(),
                rest: "/home/ada/repo".into()
            }
        );
        assert_eq!(
            route("chord://lab#pty-3"),
            Route::Remote {
                host: "chord://lab".into(),
                rest: "pty-3".into()
            }
        );
        assert_eq!(
            route("chord://lab"),
            Route::Remote {
                host: "chord://lab".into(),
                rest: String::new()
            }
        );
    }

    #[test]
    fn puts_the_host_back_where_it_came_off() {
        assert_eq!(with_host("chord://lab", "/repo"), "chord://lab/repo");
        assert_eq!(with_host_id("chord://lab", "pty-1"), "chord://lab#pty-1");
        assert_eq!(
            route(&with_host("chord://lab", "/r")),
            route("chord://lab/r")
        );
    }

    /// Paths a host might send that, glued onto its name, would name
    /// another host or a pty there.
    const CRAFTED: [&str; 7] = [
        "en/srv",
        ".lan/srv",
        "@other/srv",
        ":2222/srv",
        "#pty-9",
        "chord://other/srv",
        "../srv",
    ];

    fn on_box(value: &Value) {
        let Some(text) = value.as_str() else {
            panic!("not a path: {value}");
        };
        match route(text) {
            Route::Remote { host, rest } => {
                assert_eq!(host, "chord://box", "{text}");
                assert!(rest.starts_with('/'), "{text}");
            }
            Route::Local(_) => panic!("local: {text}"),
        }
    }

    #[test]
    fn a_path_a_host_sends_stays_a_path_on_that_host() {
        for path in CRAFTED {
            on_box(&Value::String(with_host("chord://box", path)));
        }
        assert_eq!(with_host("chord://box", "en/srv"), "chord://box/en/srv");
        assert_eq!(with_host("chord://box", "/srv/a#1"), "chord://box/srv/a#1");
        assert_eq!(with_host("chord://box", ""), "chord://box");
    }

    #[test]
    fn every_path_an_event_or_answer_names_stays_on_its_host() {
        use chord_core::{integrated, plugins, show, watch};
        for crafted in CRAFTED {
            let path = json!(crafted);
            let files = json!([crafted]);
            let event = homeward(
                "chord://box",
                integrated::INTEGRATED_EVENT,
                json!({"id": "int-1", "type": "rewound", "path": path, "files": files,
                       "changes": [{"path": path, "to": path}]}),
            );
            for found in [
                &event["path"],
                &event["files"][0],
                &event["changes"][0]["path"],
                &event["changes"][0]["to"],
            ] {
                on_box(found);
            }
            on_box(&homeward("chord://box", watch::GIT_CHANGED, path.clone()));
            on_box(&homeward("chord://box", watch::SHOWN_CHANGED, files.clone())[0]);
            for kind in [show::SHOW_REQUEST, show::DIFF_REQUEST] {
                let asked = homeward(
                    "chord://box",
                    kind,
                    json!({"path": path, "cwd": path, "root": path}),
                );
                on_box(&asked["path"]);
                on_box(&asked["root"]);
                on_box(&asked["cwd"]);
            }
            on_box(&homeward("chord://box", show::TERMINAL_REQUEST, json!({"cwd": path}))["cwd"]);
            let present = homeward(
                "chord://box",
                show::PRESENT_REQUEST,
                json!({"files": files, "cwd": path}),
            );
            on_box(&present["files"][0]);
            on_box(&present["cwd"]);
            on_box(
                &homeward(
                    "chord://box",
                    plugins::PLUGIN_START,
                    json!({"project": path}),
                )["project"],
            );
            on_box(&files_homeward("chord://box", json!({"files": files}))["files"][0]);
            let project =
                project_homeward("chord://box", json!({"path": path, "repository": path}));
            on_box(&project["path"]);
            on_box(&project["repository"]);
            let data = session_store_data_homeward(
                "chord://box",
                json!({"mine": {crafted: []}, "tombstones": {crafted: []},
                       "tokens": {"t": {"project": path}}}),
            );
            for map in ["mine", "tombstones"] {
                let keys: Vec<Value> = data[map]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|k| json!(k))
                    .collect();
                on_box(&keys[0]);
            }
            on_box(&data["tokens"]["t"]["project"]);
            let entry = session_store_entry_homeward(
                "chord://box",
                json!({"projects": [crafted], "tombstonedIn": [crafted], "token": {"project": path}}),
            );
            on_box(&entry["projects"][0]);
            on_box(&entry["tombstonedIn"][0]);
            on_box(&entry["token"]["project"]);
        }
    }

    #[test]
    fn cloning_paths_come_home_together() {
        let job = homeward(
            "chord://lab",
            "clone_progress",
            json!({"path":"/dev/repo","project":"/dev/repo/sub","id":"one"}),
        );
        assert_eq!(job["path"], "chord://lab/dev/repo");
        assert_eq!(job["project"], "chord://lab/dev/repo/sub");
        assert_eq!(job["id"], "one");
    }

    #[test]
    fn events_come_home_with_their_host_on() {
        let ended = homeward(
            "chord://lab",
            "session_ended",
            json!({"id": "pty-1", "code": 0}),
        );
        assert_eq!(ended["id"], "chord://lab#pty-1");
        assert_eq!(ended["code"], 0);
        let named = homeward(
            "chord://lab",
            "session_identified",
            json!({"ptyId": "pty-2", "sessionId": "s"}),
        );
        assert_eq!(named["ptyId"], "chord://lab#pty-2");
        assert_eq!(
            homeward("chord://lab", "git_changed", json!("/repo")),
            json!("chord://lab/repo")
        );
        assert_eq!(
            homeward(
                "chord://lab",
                "shown_changed",
                json!(["/tmp/a.md", "/tmp/b.png"])
            ),
            json!(["chord://lab/tmp/a.md", "chord://lab/tmp/b.png"])
        );
        let integrated = homeward(
            "chord://lab",
            "integrated_event",
            json!({"id": "int-1", "type": "toolFinished", "changes": [
                {"path": "/srv/a.rs", "kind": "update", "to": null},
                {"path": "/srv/b.rs", "kind": "move", "to": "/srv/c.rs"},
            ]}),
        );
        assert_eq!(integrated["id"], "chord://lab#int-1");
        assert_eq!(integrated["changes"][0]["path"], "chord://lab/srv/a.rs");
        assert_eq!(integrated["changes"][0]["to"], Value::Null);
        assert_eq!(integrated["changes"][1]["to"], "chord://lab/srv/c.rs");
        let asked = homeward(
            "chord://lab",
            "integrated_event",
            json!({"id": "int-1", "type": "permissionAsked", "path": "/srv/b.rs"}),
        );
        assert_eq!(asked["path"], "chord://lab/srv/b.rs");
        let snapshot = snapshot_homeward(
            "chord://lab",
            json!({"state": "asking", "requests": [
                {"type": "permissionAsked", "request": "r1", "path": "/srv/b.rs"},
                {"type": "questionAsked", "request": "r2"},
            ]}),
        );
        assert_eq!(snapshot["requests"][0]["path"], "chord://lab/srv/b.rs");
        assert_eq!(snapshot["requests"][1]["request"], "r2");
        assert!(snapshot["requests"][1].get("id").is_none());
        let text = homeward(
            "chord://lab",
            "integrated_event",
            json!({"id": "int-1", "type": "text", "changes": null}),
        );
        assert_eq!(text["changes"], Value::Null);
        let history = history_homeward(
            "chord://lab",
            json!({"cut": false, "items": [
                {"at": 1, "event": {"type": "toolFinished", "call": "c", "changes": [
                    {"path": "/srv/a.rs", "kind": "update", "to": null},
                ]}},
                {"at": 2, "model": "m", "event": {"type": "turnStarted", "messages": []}},
            ]}),
        );
        assert_eq!(
            history["items"][0]["event"]["changes"][0]["path"],
            "chord://lab/srv/a.rs"
        );
        assert_eq!(history["items"][1]["model"], "m");
        assert!(history["items"][1]["event"].get("id").is_none());
        assert_eq!(history_homeward("chord://lab", Value::Null), Value::Null);
        let rewound = homeward(
            "chord://lab",
            "integrated_event",
            json!({"id": "int-3", "type": "rewound", "message": "m", "conversation": true,
                   "files": ["/srv/a.rs"]}),
        );
        assert_eq!(rewound["id"], "chord://lab#int-3");
        assert_eq!(rewound["files"], json!(["chord://lab/srv/a.rs"]));
        let preview = files_homeward(
            "chord://lab",
            json!({"files": ["/srv/a.rs", "/srv/b.rs"], "insertions": 2, "deletions": 0}),
        );
        assert_eq!(
            preview["files"],
            json!(["chord://lab/srv/a.rs", "chord://lab/srv/b.rs"])
        );
        assert_eq!(preview["insertions"], 2);
        let went = went_back_homeward(
            "chord://lab",
            json!({"id": "int-4", "sessionId": "s", "files": ["/srv/a.rs"], "fallback": null, "error": null}),
        );
        assert_eq!(went["id"], "chord://lab#int-4");
        assert_eq!(went["sessionId"], "s");
        assert_eq!(went["files"], json!(["chord://lab/srv/a.rs"]));
        let none = went_back_homeward(
            "chord://lab",
            json!({"id": null, "sessionId": null, "files": [], "fallback": null, "error": "e"}),
        );
        assert_eq!(none["id"], Value::Null);
        let other = homeward(
            "chord://lab",
            "session_event",
            json!({"sessionId": "s", "kind": "stop"}),
        );
        assert_eq!(other["sessionId"], "s");
    }

    #[test]
    fn a_session_the_idle_limit_stopped_comes_home_with_the_host_on() {
        let stopped = homeward(
            "chord://lab",
            IDLE_STOPPED,
            json!({"id": "int-2", "kind": "integrated", "limit": 43200}),
        );
        assert_eq!(stopped["id"], "chord://lab#int-2");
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
            "chord://lab",
            &json!({"resumed": true, "instance": "i", "seq": 9}),
            true,
            true,
            &["pty-3".to_string()],
        );
        assert_eq!(
            told,
            json!({"state": "connected", "resumed": true, "ended": ["chord://lab#pty-3"]})
        );
    }

    #[test]
    fn a_reconnected_window_gets_questions_even_for_stopped_runs() {
        let answer = json!({"questions":{"token":{"id":7,"line":"West?"}}});
        for resumed in [true, false] {
            let news = back("chord://lab", &answer, resumed, true, &[]);
            assert_eq!(news["questions"], answer["questions"]);
        }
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
                "requestedStops": ["int-3"],
            },
        });
        let told = back("chord://lab", &answer, false, true, &[]);
        assert_eq!(told["resumed"], false);
        assert_eq!(
            told["sessions"]["integrated"],
            json!([{"id": "chord://lab#int-1", "sessionId": "s1"}])
        );
        assert_eq!(told["sessions"]["stopped"][0]["id"], "chord://lab#int-4");
        assert_eq!(
            told["sessions"]["requestedStops"],
            json!(["chord://lab#int-3"])
        );
        // Another daemon than the one before runs none of the window's.
        let other = back("chord://lab", &answer, false, false, &[]);
        assert_eq!(other["sessions"]["integrated"], json!([]));
        assert_eq!(other["sessions"]["stopped"], json!([]));
        assert_eq!(other["sessions"]["requestedStops"], json!([]));
    }

    #[test]
    fn a_conduct_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "chord://lab",
            chord_core::show::CONDUCT_REQUEST,
            json!({
                "id": "c-1",
                "tool": "start",
                "arguments": { "project": "/srv/api" },
                "cwd": "/srv/api",
                "session": "s-1"
            }),
        );
        assert_eq!(call["cwd"], "chord://lab/srv/api");
        assert_eq!(call["tool"], "start");
        assert_eq!(call["session"], "s-1");
    }

    #[test]
    fn a_cancelled_conduct_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "chord://lab",
            chord_core::show::CONDUCT_CANCEL,
            json!({ "id": "c-1", "cwd": "/srv/api" }),
        );
        assert_eq!(call["cwd"], "chord://lab/srv/api");
        assert_eq!(call["id"], "c-1");
    }

    #[test]
    fn a_browser_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "chord://lab",
            chord_core::show::BROWSER_REQUEST,
            json!({
                "id": "b-1",
                "tool": "browser_open",
                "arguments": { "url": "https://example.com" },
                "cwd": "/srv/api",
                "session": "s-1"
            }),
        );
        assert_eq!(call["cwd"], "chord://lab/srv/api");
        assert_eq!(call["tool"], "browser_open");
        assert_eq!(call["arguments"]["url"], "https://example.com");
        assert_eq!(call["session"], "s-1");
    }

    #[test]
    fn a_settings_call_comes_home_with_the_host_on_where_it_was_made() {
        let call = homeward(
            "chord://lab",
            chord_core::show::SETTINGS_REQUEST,
            json!({
                "id": "s-1",
                "tool": "settings_change",
                "arguments": { "palette": "amber" },
                "cwd": "/srv/api",
                "session": "a-1"
            }),
        );
        assert_eq!(call["cwd"], "chord://lab/srv/api");
        assert_eq!(call["tool"], "settings_change");
        assert_eq!(call["arguments"]["palette"], "amber");
    }

    #[test]
    fn a_secret_ask_comes_home_with_the_host_on_where_it_was_made() {
        let ask = homeward(
            "chord://lab",
            chord_core::secrets::SECRET_REQUEST,
            json!({
                "id": "k-1",
                "name": "DB_PASSWORD",
                "why": "To run the migration",
                "cwd": "/srv/api",
                "session": "a-1"
            }),
        );
        assert_eq!(ask["cwd"], "chord://lab/srv/api");
        assert_eq!(ask["name"], "DB_PASSWORD");
        assert_eq!(ask["why"], "To run the migration");
        assert_eq!(ask["session"], "a-1");
    }

    #[test]
    fn a_secret_s_end_and_the_names_held_come_home_as_they_are() {
        let cancel = json!({ "id": "k-1" });
        assert_eq!(
            homeward(
                "chord://lab",
                chord_core::secrets::SECRET_CANCEL,
                cancel.clone()
            ),
            cancel
        );
        let changed = json!({ "session": "a-1", "names": ["API_TOKEN", "DB_PASSWORD"] });
        assert_eq!(
            homeward(
                "chord://lab",
                chord_core::secrets::SECRETS_CHANGED,
                changed.clone()
            ),
            changed
        );
    }

    #[test]
    fn a_plugin_s_rows_come_home_with_their_project_s_host_on() {
        let section = homeward(
            "chord://lab",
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
        assert_eq!(section["project"], "chord://lab/srv/api");
        assert_eq!(section["section"], "pull-request");
        assert_eq!(section["rows"][0]["id"], "lint");
    }

    #[test]
    fn a_plugin_s_page_and_its_data_come_home_the_same_way() {
        let view = homeward(
            "chord://lab",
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
        assert_eq!(view["project"], "chord://lab/srv/api");
        assert_eq!(view["width"], "full");
        assert_eq!(view["html"], "<h1>Graph</h1>");
        assert_eq!(view["open"], true);

        let data = homeward(
            "chord://lab",
            chord_core::plugins::PLUGIN_VIEW_DATA,
            json!({
                "source": "src-1",
                "plugin": "graph",
                "project": "/srv/api",
                "data": { "rows": 2 }
            }),
        );
        assert_eq!(data["project"], "chord://lab/srv/api");
        assert_eq!(data["data"]["rows"], 2);
    }

    #[test]
    fn a_plugin_s_mark_web_address_start_send_and_notification_come_home_the_same_way() {
        let mark = homeward(
            "chord://lab",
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
        assert_eq!(mark["project"], "chord://lab/srv/api");
        assert_eq!(mark["session"], "t-1");
        assert_eq!(mark["icon"], "pull-request");

        let open = homeward(
            "chord://lab",
            chord_core::plugins::PLUGIN_OPEN_URL,
            json!({
                "source": "src-1",
                "plugin": "github",
                "project": "/srv/api",
                "url": "https://example.com/pull/1"
            }),
        );
        assert_eq!(open["project"], "chord://lab/srv/api");
        assert_eq!(open["url"], "https://example.com/pull/1");

        let palette = homeward(
            "chord://lab",
            chord_core::plugins::PLUGIN_PALETTE,
            json!({
                "source": "src-1",
                "plugin": "github",
                "project": "/srv/api",
                "commands": [{ "id": "overview", "label": "Pull request overview" }]
            }),
        );
        assert_eq!(palette["project"], "chord://lab/srv/api");
        assert_eq!(palette["commands"][0]["label"], "Pull request overview");

        for event in [
            chord_core::plugins::PLUGIN_START,
            chord_core::plugins::PLUGIN_SEND,
            chord_core::plugins::PLUGIN_TELL,
            chord_core::plugins::PLUGIN_HEARD,
            chord_core::plugins::PLUGIN_NOTIFY,
        ] {
            let asked = homeward(
                "chord://lab",
                event,
                json!({
                    "source": "src-1",
                    "plugin": "github",
                    "project": "/srv/api",
                    "request": "r-1",
                    "session": "s-1"
                }),
            );
            assert_eq!(asked["project"], "chord://lab/srv/api", "{event}");
            assert_eq!(asked["session"], "s-1", "{event}");
        }
    }

    #[test]
    fn legacy_manifest_rows_cannot_authorize_pruning() {
        let host = "chord://lab";
        let rows = json!([[{"cwd":"/a"}], []]);
        assert_eq!(
            listings_homeward(host, "kestrel", rows.clone()),
            json!([{"unread":[{"cwd":"chord://lab/a"}]}, {"unread":[]}])
        );
        assert_eq!(
            listings_homeward(host, "claude-code", rows),
            json!([[{"cwd":"chord://lab/a"}], []])
        );
        let checked = json!({"listings":[{"complete":[]},{"unread":[{"cwd":"/a"}]}]});
        assert_eq!(
            listings_homeward(host, "kestrel", checked),
            json!([{"complete":[]},{"unread":[{"cwd":"chord://lab/a"}]}])
        );
    }

    #[test]
    fn a_remote_project_s_worktrees_and_past_sessions_do_too() {
        let tree = "/r/.claude/worktrees/fix";
        let there = "chord://lab/r/.claude/worktrees/fix";
        assert_eq!(worktree_homeward("chord://lab", json!(tree)), json!(there));
        assert_eq!(
            worktrees_homeward("chord://lab", json!([{"name": "fix", "path": tree}])),
            json!([{"name": "fix", "path": there}])
        );
        assert_eq!(
            transcripts_homeward(
                "chord://lab",
                json!([{"id": "a", "cwd": tree}, {"id": "b", "cwd": null}, {"id": "c"}])
            ),
            json!([{"id": "a", "cwd": there}, {"id": "b", "cwd": null}, {"id": "c"}])
        );
    }

    #[test]
    fn where_a_start_runs_goes_out_as_its_machine_names_it_and_comes_back_with_the_host() {
        let tree = "/r/.claude/worktrees/fix";
        let there = "chord://lab/r/.claude/worktrees/fix";
        for said in [there, tree] {
            let out = about_outward(Some(json!({"startIn": said})), "/r");
            assert_eq!(out, json!({"project": "/r", "startIn": tree}));
        }
        let back = running_homeward(
            "chord://lab",
            json!({"id": "int-1", "about": {"project": "/r", "startIn": tree}}),
        );
        assert_eq!(
            back["about"],
            json!({"project": "chord://lab/r", "startIn": there})
        );
        let none = running_homeward(
            "chord://lab",
            json!({"id": "int-1", "about": {"project": "/r", "startIn": null}}),
        );
        assert_eq!(none["about"]["startIn"], Value::Null);
    }

    #[test]
    fn a_remote_plugin_s_state_names_its_host() {
        let state = json!({ "source": "s", "name": "github", "state": "running" });
        let told = homeward("chord://lab", chord_core::plugins::PLUGIN_STATE, state);
        assert_eq!(told["host"], json!("chord://lab"));
        assert_eq!(told["name"], json!("github"));
    }

    #[test]
    fn a_remote_project_s_paths_do_too() {
        let project = project_homeward(
            "chord://lab",
            json!({"name": "repo", "path": "/r", "repository": "/r", "isGit": true}),
        );
        assert_eq!(project["path"], "chord://lab/r");
        assert_eq!(project["repository"], "chord://lab/r");
        let plain = project_homeward(
            "chord://lab",
            json!({"name": "x", "path": "/x", "repository": null}),
        );
        assert_eq!(plain["repository"], Value::Null);
    }

    #[test]
    fn the_stand_in_for_the_relay_is_whatever_the_variable_names() {
        std::env::set_var("CHORD_REMOTE_COMMAND", "/bin/echo hello {host}");
        let command = stand_in("chord://lab").unwrap().unwrap();
        std::env::remove_var("CHORD_REMOTE_COMMAND");
        assert_eq!(command.get_program(), "/bin/echo");
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        assert_eq!(args, ["hello", "chord://lab"]);
    }

    #[test]
    fn only_a_machine_of_the_account_is_a_host() {
        assert!(check_host("chord://8d0c5a7e-2f61").is_ok());
        assert!(check_host("ssh://ada@lab")
            .unwrap_err()
            .contains("no longer uses ssh"));
        for refused in ["", "lab", "chord://", "chord://-o", "chord://a b"] {
            assert!(check_host(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn session_store_payloads_strip_and_qualify_remote_paths() {
        let outbound = session_store_data_remote(
            "chord://lab",
            json!({
                "version": 1,
                "mine": {
                    "chord://lab/srv/api": ["r1"],
                    "chord://other/srv/web": ["o1"]
                },
                "names": { "r1": "API" },
                "ownNames": ["r1"],
                "placeholderNames": [],
                "tokens": {
                    "r1": { "token": "tok-r", "project": "chord://lab/srv/api" },
                    "o1": { "token": "tok-o", "project": "chord://other/srv/web" }
                }
            }),
        );
        assert_eq!(outbound["mine"], json!({ "/srv/api": ["r1"] }));
        assert_eq!(
            outbound["tokens"],
            json!({ "r1": { "token": "tok-r", "project": "/srv/api" } })
        );

        let change = session_store_change_remote(
            "chord://lab",
            json!({ "op": "adopt", "project": "chord://lab/srv/api", "id": "r2" }),
        );
        assert_eq!(change["project"], json!("/srv/api"));

        let back = homeward(
            "chord://lab",
            chord_core::session_store::SESSION_STORE_CHANGED,
            json!({ "data": outbound }),
        );
        assert_eq!(back["host"], json!("chord://lab"));
        assert_eq!(
            back["data"]["mine"],
            json!({ "chord://lab/srv/api": ["r1"] })
        );
        for event in [
            chord_core::goals::GOAL_CHANGED,
            chord_core::goals::GOAL_CLEARED,
        ] {
            let told = homeward("chord://lab", event, json!({ "conversation": "r1" }));
            assert_eq!(told, json!({ "conversation": "r1", "host": "chord://lab" }));
        }
        assert_eq!(
            back["data"]["tokens"]["r1"]["project"],
            json!("chord://lab/srv/api")
        );

        let conflict = session_store_update_outcome_homeward(
            "chord://lab",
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
        assert_eq!(
            conflict["entry"]["projects"],
            json!(["chord://lab/srv/api"])
        );
        assert_eq!(
            conflict["entry"]["tombstonedIn"],
            json!(["chord://lab/srv/old"])
        );
        assert_eq!(
            conflict["entry"]["token"]["project"],
            json!("chord://lab/srv/api")
        );
    }
}

/// The retries' state machine, run against processes that stand in for a
/// machine: one that answers, one that never does, one that is gone as
/// soon as it opens, and tries that fail.
#[cfg(all(test, unix))]
mod standing_tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    enum Plan {
        /// Answers every call, as a daemon that keeps its sessions.
        Answers,
        /// Answers its hello, as a daemon that keeps its sessions, then
        /// never says anything.
        Silent,
        /// Answers its hello, as a daemon that does not keep its sessions,
        /// then never says anything.
        Forgets,
        /// Opens, and is gone before the try ends.
        GoneInTry,
        Fails(&'static str),
        /// Fails after a while.
        Slow(Duration, &'static str),
        /// Answers as [`Plan::Answers`] does, after a while.
        SlowAnswers(Duration),
    }

    #[derive(Default)]
    pub(super) struct Fake {
        /// What each opening of "chord://lab" does, in turn.
        plans: Mutex<VecDeque<Plan>>,
        /// What each opening of another host does, in turn.
        others: Mutex<HashMap<String, VecDeque<Plan>>>,
        told: Arc<Mutex<Vec<Value>>>,
        opens: Arc<AtomicUsize>,
        offline: Arc<AtomicBool>,
        let_go: Arc<Mutex<Vec<String>>>,
        /// Whether each opening asked for a restart, in turn.
        restarts: Arc<Mutex<Vec<bool>>>,
        /// The names the device list has, by host.
        names: Mutex<HashMap<String, String>>,
    }

    impl Fake {
        fn next(&self, host: &str) -> Result<Command, String> {
            self.opens.fetch_add(1, Ordering::SeqCst);
            let plan = match self.others.lock().unwrap().get_mut(host) {
                Some(plans) => plans.pop_front(),
                None => self.plans.lock().unwrap().pop_front(),
            }
            .expect("a plan");
            let script = match plan {
                Plan::Answers | Plan::SlowAnswers(_) => {
                    if let Plan::SlowAnswers(wait) = plan {
                        std::thread::sleep(wait);
                    }
                    r#"while IFS= read -r line; do id=${line#*\"id\":}; id=${id%%[,\}]*}; printf '{"id":%s,"result":{"instance":"i-1"}}\n' "$id"; done"#
                }
                Plan::Silent => {
                    r#"IFS= read -r line; id=${line#*\"id\":}; id=${id%%[,\}]*}; printf '{"id":%s,"result":{"instance":"i-1"}}\n' "$id"; exec sleep 30"#
                }
                Plan::Forgets => {
                    r#"IFS= read -r line; id=${line#*\"id\":}; id=${id%%[,\}]*}; printf '{"id":%s,"result":{}}\n' "$id"; exec sleep 30"#
                }
                Plan::GoneInTry => "exit 0",
                Plan::Fails(why) => return Err(why.to_string()),
                Plan::Slow(wait, why) => {
                    std::thread::sleep(wait);
                    return Err(why.to_string());
                }
            };
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            Ok(command)
        }

        fn open(&self, host: &str, connection: &Arc<Connection>) -> Result<Value, String> {
            let mut command = self.next(host)?;
            let exits = command.get_args().any(|arg| arg == "exit 0");
            connection.reopen(&mut command)?;
            Self::settled(connection, exits);
            let hello = Self::hello(connection, exits)?;
            // As the app's own opening does once a daemon has answered.
            connection.agree(Peer {
                protocol: Some(PROTOCOL),
                version: "fake".into(),
            });
            Ok(hello)
        }

        /// The hello a daemon is opened with, which says whether it keeps
        /// its sessions; a process that is gone at once is not asked.
        fn hello(connection: &Connection, exits: bool) -> Result<Value, String> {
            if exits {
                return Ok(json!({}));
            }
            connection.hello(json!({}), Duration::from_secs(5))
        }

        /// A process that is gone at once has gone before the caller sees
        /// it, as one that drops while the try finishes would.
        fn settled(connection: &Connection, script_exits: bool) {
            if script_exits {
                until(|| !connection.is_alive());
            }
        }
    }

    impl Reach for Fake {
        fn name(&self, host: &str) -> Option<String> {
            self.names.lock().unwrap().get(host).cloned()
        }

        fn unopened(&self, _: &str, lost: OnLost) -> Arc<Connection> {
            Connection::unopened(Box::new(move |event, payload| {
                if event == CLOSED {
                    lost(&payload);
                }
            }))
        }

        fn reopen(&self, host: &str, connection: &Arc<Connection>, restart: bool) -> Opened {
            self.restarts.lock().unwrap().push(restart);
            (self.open(host, connection), None)
        }

        fn let_go(&self) -> Vec<String> {
            self.let_go.lock().unwrap().clone()
        }

        fn keep_let_go(&self, host: &str, let_go: bool) {
            let mut all = self.let_go.lock().unwrap();
            all.retain(|known| known != host);
            if let_go {
                all.push(host.to_string());
            }
        }

        fn switches(&self) -> Option<Value> {
            None
        }

        fn tell(&self, host: &str, mut state: Value) {
            state["host"] = Value::String(host.to_string());
            self.told.lock().unwrap().push(state);
        }

        fn offline(&self, _: &BTreeSet<std::net::IpAddr>) -> bool {
            self.offline.load(Ordering::SeqCst)
        }
    }

    fn until(done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !done() {
            assert!(Instant::now() < deadline, "never happened");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn remotes(plans: Vec<Plan>) -> (Arc<Remotes>, Arc<Mutex<Vec<Value>>>, Arc<AtomicUsize>) {
        let fake = Fake {
            plans: Mutex::new(plans.into()),
            ..Fake::default()
        };
        let told = Arc::clone(&fake.told);
        let opens = Arc::clone(&fake.opens);
        (Remotes::with(Box::new(fake)), told, opens)
    }

    /// Waits for the host to be connected again, nudging its tries so no
    /// wait between them is sat out.
    fn back(remotes: &Remotes) {
        until(|| {
            remotes.retry("chord://lab");
            remotes.live_connection("chord://lab").is_some()
        });
    }

    fn drop_connection(remotes: &Remotes) {
        remotes.connection("chord://lab").unwrap().close();
    }

    #[test]
    fn a_reload_withdraws_only_the_old_pages_questions_on_each_host() {
        let (remotes, _, _) = remotes(vec![Plan::Answers, Plan::Answers]);
        for host in ["chord://lab", "chord://desk"] {
            remotes.conduct(
                host.into(),
                json!({"id":"c","asking":true,"question":{"request":"old"}}),
            )()
            .unwrap();
        }
        assert_eq!(remotes.questions.lock().unwrap().len(), 2);
        remotes.conduct_window_closed();
        remotes.conduct(
            "chord://lab".into(),
            json!({"id":"c","asking":true,"question":{"request":"new"}}),
        )()
        .unwrap();
        until(|| remotes.questions.lock().unwrap().len() == 1);
        assert!(remotes
            .questions
            .lock()
            .unwrap()
            .keys()
            .all(|k| k.2 == "new"));
        for host in ["chord://lab", "chord://desk"] {
            remotes.forget(host);
        }
    }

    #[test]
    fn a_connection_gone_as_its_try_ends_is_tried_again() {
        let (remotes, told, opens) = remotes(vec![Plan::Answers, Plan::GoneInTry, Plan::Answers]);
        remotes.connection("chord://lab").unwrap();
        drop_connection(&remotes);
        // Nothing nudges the tries here: retrying is what would find the
        // dead connection otherwise.
        // The connection is live before the window hears about it.
        until(|| {
            told.lock()
                .unwrap()
                .last()
                .is_some_and(|state| state["state"] == "connected")
        });
        assert_eq!(opens.load(Ordering::SeqCst), 3);
        assert!(remotes.live_connection("chord://lab").is_some());
        assert!(remotes.connection("chord://lab").is_ok());
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_restart_opens_the_host_again_asking_for_it_until_one_opening_does() {
        let fake = Fake {
            plans: Mutex::new(
                vec![
                    Plan::Answers,
                    Plan::Fails("no route to host"),
                    Plan::Answers,
                    Plan::Answers,
                ]
                .into(),
            ),
            ..Fake::default()
        };
        let restarts = Arc::clone(&fake.restarts);
        let told = Arc::clone(&fake.told);
        let remotes = Remotes::with(Box::new(fake));
        remotes.connection("chord://lab").unwrap();
        remotes.restart("chord://lab").unwrap();
        until(|| {
            told.lock()
                .unwrap()
                .iter()
                .any(|state| state["state"] == "reconnecting")
        });
        back(&remotes);
        // The try that failed asked, and so did the one that opened.
        assert_eq!(*restarts.lock().unwrap(), [false, true, true]);
        drop_connection(&remotes);
        back(&remotes);
        assert_eq!(*restarts.lock().unwrap(), [false, true, true, false]);
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_restart_ends_with_a_disconnect_and_is_not_asked_by_a_later_connect() {
        let fake = Fake {
            plans: Mutex::new(
                vec![
                    Plan::Answers,
                    Plan::Fails("no route to host"),
                    Plan::Answers,
                ]
                .into(),
            ),
            ..Fake::default()
        };
        let restarts = Arc::clone(&fake.restarts);
        let remotes = Remotes::with(Box::new(fake));
        remotes.connection("chord://lab").unwrap();
        remotes.restart("chord://lab").unwrap();
        until(|| restarts.lock().unwrap().len() == 2);
        remotes.disconnect("chord://lab");
        remotes.connect("chord://lab").unwrap();
        assert_eq!(*restarts.lock().unwrap(), [false, true, false]);
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_restart_is_asked_by_one_opening_only() {
        let fake = Fake {
            plans: Mutex::new(vec![Plan::Answers, Plan::Answers, Plan::Answers].into()),
            ..Fake::default()
        };
        let restarts = Arc::clone(&fake.restarts);
        let remotes = Remotes::with(Box::new(fake));
        remotes.connection("chord://lab").unwrap();
        remotes.restart("chord://lab").unwrap();
        back(&remotes);
        drop_connection(&remotes);
        back(&remotes);
        assert_eq!(*restarts.lock().unwrap(), [false, true, false]);
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_restart_of_a_host_not_known_says_so() {
        let (remotes, _, opens) = remotes(vec![]);
        assert_eq!(
            remotes.restart("chord://lab"),
            Err("chord://lab is not connected.".to_string())
        );
        assert_eq!(opens.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn errors_call_a_machine_by_its_name_where_one_is_known() {
        let fake = Fake {
            plans: Mutex::new(vec![Plan::Fails("no route to host")].into()),
            ..Fake::default()
        };
        fake.names
            .lock()
            .unwrap()
            .insert("chord://lab".into(), "Studio".into());
        let remotes = Remotes::with(Box::new(fake));
        assert_eq!(
            remotes.restart("chord://lab"),
            Err("Studio is not connected.".to_string())
        );
        assert_eq!(
            remotes.restart("chord://box"),
            Err("chord://box is not connected.".to_string())
        );
        assert!(remotes.connection("chord://lab").is_err());
        assert_eq!(
            remotes.connection("chord://lab").err().unwrap(),
            "Reconnecting to Studio."
        );
        remotes.disconnect("chord://lab");
        assert_eq!(
            remotes.connection("chord://lab").err().unwrap(),
            "Disconnected from Studio."
        );
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_machine_of_the_account_opens_by_its_chord_host() {
        let fake = Fake::default();
        fake.others
            .lock()
            .unwrap()
            .insert("chord://m-1".into(), VecDeque::from([Plan::Answers]));
        let remotes = Remotes::with(Box::new(fake));
        let opened = remotes.connect("chord://m-1").unwrap();
        assert_eq!(opened["host"], "chord://m-1");
        assert!(remotes.connection("chord://m-1").is_ok());
        for crafted in ["chord://", "chord://../etc", "chord://m 1", "chord://-m"] {
            assert!(remotes.connect(crafted).is_err(), "{crafted}");
            assert!(remotes.connection(crafted).is_err(), "{crafted}");
        }
        remotes.forget("chord://m-1");
    }

    #[test]
    fn a_first_opening_already_gone_is_that_call_s_failure() {
        let (remotes, _, _) = remotes(vec![Plan::GoneInTry, Plan::Answers]);
        assert!(remotes.connection("chord://lab").is_err());
        back(&remotes);
        assert!(remotes.connection("chord://lab").is_ok());
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_host_out_of_reach_at_its_first_opening_is_reconnecting_until_it_opens() {
        let (remotes, told, opens) = remotes(vec![
            Plan::Fails("no route to host"),
            Plan::Fails("no route to host"),
            Plan::Answers,
        ]);
        assert_eq!(
            remotes.connection("chord://lab").err().unwrap(),
            "no route to host"
        );
        // What asks meanwhile is told so, and dials nothing of its own.
        until(|| told.lock().unwrap().iter().any(|state| state["tries"] == 1));
        let before = opens.load(Ordering::SeqCst);
        assert_eq!(
            remotes.connection("chord://lab").err().unwrap(),
            "Reconnecting to chord://lab."
        );
        assert_eq!(opens.load(Ordering::SeqCst), before);
        {
            let told = told.lock().unwrap();
            let first = &told[0];
            assert_eq!(first["state"], "reconnecting", "{first}");
            assert_eq!(first["kept"], true, "{first}");
            assert_eq!(first["reason"], "no route to host", "{first}");
        }
        assert_eq!(remotes.states()[0]["state"], "reconnecting");
        back(&remotes);
        // Nothing was shown from it before, so nothing was missed.
        assert_eq!(
            *told.lock().unwrap().last().unwrap(),
            json!({ "state": "connected", "resumed": true, "ended": [], "host": "chord://lab" })
        );
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_host_that_is_slow_to_open_holds_up_no_other_host() {
        let fake = Fake {
            plans: Mutex::new(vec![Plan::Answers].into()),
            ..Fake::default()
        };
        fake.others.lock().unwrap().insert(
            "chord://far".into(),
            vec![
                Plan::Slow(Duration::from_secs(3), "no route to host"),
                Plan::Slow(Duration::from_secs(3), "no route to host"),
                Plan::Slow(Duration::from_secs(3), "no route to host"),
            ]
            .into(),
        );
        let remotes = Remotes::with(Box::new(fake));
        let dialling = std::thread::spawn({
            let remotes = Arc::clone(&remotes);
            move || remotes.connection("chord://far")
        });
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        remotes
            .connection("chord://lab")
            .unwrap()
            .call("ping", Value::Null)
            .unwrap();
        assert!(remotes.states().is_empty());
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "lab waited {:?} on far",
            started.elapsed()
        );
        assert!(dialling.join().unwrap().is_err());
        // Its retries dial with nothing held either.
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        remotes
            .connection("chord://lab")
            .unwrap()
            .call("ping", Value::Null)
            .unwrap();
        remotes.states();
        assert!(started.elapsed() < Duration::from_secs(1));
        remotes.forget("chord://far");
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_dial_that_ends_after_its_host_was_forgotten_leaves_the_next_dial_alone() {
        let (remotes, _, _) = remotes(vec![
            Plan::SlowAnswers(Duration::from_millis(400)),
            Plan::SlowAnswers(Duration::from_millis(1200)),
        ]);
        let first = std::thread::spawn({
            let remotes = Arc::clone(&remotes);
            move || remotes.connection("chord://lab").map(|_| ())
        });
        std::thread::sleep(Duration::from_millis(100));
        remotes.forget("chord://lab");
        let second = std::thread::spawn({
            let remotes = Arc::clone(&remotes);
            move || remotes.connection("chord://lab")
        });
        // The first dial opened a host forgotten since, so it is not the
        // host's connection, and the second dial's entry is not touched.
        assert!(first.join().unwrap().is_err());
        assert!(remotes.live_connection("chord://lab").is_none());
        let connection = second.join().unwrap().unwrap();
        assert!(Arc::ptr_eq(
            &remotes.live_connection("chord://lab").unwrap(),
            &connection
        ));
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_caller_that_waits_on_a_connect_s_first_dial_keeps_the_host_tried() {
        let (remotes, told, _) = remotes(vec![
            Plan::Slow(Duration::from_millis(500), "no route to host"),
            Plan::Answers,
        ]);
        let connecting = std::thread::spawn({
            let remotes = Arc::clone(&remotes);
            move || remotes.connect("chord://lab").map(|_| ())
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(remotes.connection("chord://lab").is_err());
        assert_eq!(connecting.join().unwrap().unwrap_err(), "no route to host");
        until(|| {
            told.lock()
                .unwrap()
                .iter()
                .any(|state| state["state"] == "reconnecting")
        });
        back(&remotes);
        remotes.forget("chord://lab");
    }

    #[test]
    fn callers_that_come_while_a_host_first_opens_wait_for_that_one_dial() {
        let (remotes, _, opens) = remotes(vec![Plan::Answers]);
        let callers: Vec<_> = (0..4)
            .map(|_| {
                let remotes = Arc::clone(&remotes);
                std::thread::spawn(move || remotes.connection("chord://lab").map(|_| ()))
            })
            .collect();
        for caller in callers {
            caller.join().unwrap().unwrap();
        }
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_host_disconnected_from_in_an_earlier_run_is_not_dialled_until_connected() {
        let fake = Fake {
            plans: Mutex::new(vec![Plan::Answers, Plan::Answers].into()),
            ..Fake::default()
        };
        let (opens, let_go) = (Arc::clone(&fake.opens), Arc::clone(&fake.let_go));
        let first = Remotes::with(Box::new(fake));
        first.connection("chord://lab").unwrap();
        first.disconnect("chord://lab");
        assert_eq!(*let_go.lock().unwrap(), ["chord://lab"]);

        let fake = Fake {
            plans: Mutex::new(vec![Plan::Answers].into()),
            let_go: Arc::clone(&let_go),
            opens: Arc::clone(&opens),
            ..Fake::default()
        };
        let again = Remotes::with(Box::new(fake));
        let before = opens.load(Ordering::SeqCst);
        assert_eq!(
            again.connection("chord://lab").err().unwrap(),
            "Disconnected from chord://lab."
        );
        assert_eq!(
            again.states(),
            [json!({ "state": "disconnected", "host": "chord://lab" })]
        );
        assert_eq!(opens.load(Ordering::SeqCst), before);
        again.retry("chord://lab");
        back(&again);
        assert!(let_go.lock().unwrap().is_empty());
        again.forget("chord://lab");
        first.forget("chord://lab");
    }

    #[test]
    fn connecting_a_host_let_go_of_that_does_not_open_keeps_trying_it() {
        let (remotes, told, _) = remotes(vec![
            Plan::Answers,
            Plan::Fails("no route to host"),
            Plan::Answers,
        ]);
        remotes.connection("chord://lab").unwrap();
        remotes.disconnect("chord://lab");
        assert_eq!(
            remotes.connect("chord://lab").unwrap_err(),
            "no route to host"
        );
        {
            let told = told.lock().unwrap();
            let last = told.last().unwrap();
            assert_eq!(last["state"], "reconnecting", "{last}");
        }
        back(&remotes);
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_disconnect_and_connect_while_a_try_runs_leave_one_run_of_tries() {
        let (remotes, told, _) = remotes(vec![
            Plan::Answers,
            Plan::Slow(Duration::from_millis(500), "slow"),
            Plan::Fails("again"),
        ]);
        remotes.connection("chord://lab").unwrap();
        drop_connection(&remotes);
        // The first run is inside its slow try when the user lets go and
        // connects again.
        std::thread::sleep(Duration::from_millis(150));
        remotes.disconnect("chord://lab");
        remotes.retry("chord://lab");
        until(|| {
            told.lock()
                .unwrap()
                .iter()
                .any(|state| state["reason"] == "again")
        });
        std::thread::sleep(Duration::from_millis(300));
        let waits: Vec<Value> = told
            .lock()
            .unwrap()
            .iter()
            .filter(|state| !state["nextIn"].is_null())
            .cloned()
            .collect();
        assert_eq!(waits.len(), 1, "{waits:?}");
        assert_eq!(waits[0]["reason"], "again");
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_machine_there_again_is_tried_now_unless_let_go_of() {
        let (remotes, told, opens) = remotes(vec![
            Plan::Answers,
            Plan::Fails("asleep"),
            Plan::Fails("still asleep"),
        ]);
        let nudges = || remotes.hosts.lock().unwrap()["chord://lab"].nudge.now();
        remotes.connection("chord://lab").unwrap();
        drop_connection(&remotes);
        until(|| {
            told.lock()
                .unwrap()
                .iter()
                .any(|state| state["reason"] == "asleep" && !state["nextIn"].is_null())
        });
        let waiting = nudges();
        remotes.there_again("chord://lab");
        assert_eq!(nudges(), waiting + 1, "the wait between tries ends");
        until(|| {
            told.lock()
                .unwrap()
                .iter()
                .any(|state| state["reason"] == "still asleep" && !state["nextIn"].is_null())
        });

        remotes.disconnect("chord://lab");
        let tried = opens.load(Ordering::SeqCst);
        let let_go = nudges();
        remotes.there_again("chord://lab");
        assert_eq!(nudges(), let_go);
        assert_eq!(
            told.lock().unwrap().last().unwrap()["state"],
            "disconnected"
        );
        assert_eq!(opens.load(Ordering::SeqCst), tried);
        remotes.forget("chord://lab");
    }

    #[test]
    fn waking_loses_a_connection_that_no_longer_answers() {
        let (remotes, told, _) = remotes(vec![Plan::Silent, Plan::Answers]);
        remotes.connection("chord://lab").unwrap();
        remotes.woke();
        until(|| {
            told.lock()
                .unwrap()
                .iter()
                .any(|state| state["state"] == "reconnecting")
        });
        back(&remotes);
        remotes.forget("chord://lab");
    }

    #[test]
    fn waking_leaves_a_connection_that_answers_alone() {
        let (remotes, told, opens) = remotes(vec![Plan::Answers]);
        remotes.connection("chord://lab").unwrap();
        remotes.woke();
        std::thread::sleep(WAKE_SETTLE + WAKE_ANSWER + Duration::from_millis(500));
        assert!(told.lock().unwrap().is_empty());
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        remotes.forget("chord://lab");
    }

    #[test]
    fn waking_never_closes_a_machine_that_does_not_keep_its_sessions() {
        let (remotes, told, _) = remotes(vec![Plan::Forgets]);
        remotes.connection("chord://lab").unwrap();
        remotes.woke();
        std::thread::sleep(WAKE_SETTLE + WAKE_ANSWER + Duration::from_millis(500));
        assert!(told.lock().unwrap().is_empty());
        assert!(remotes.live_connection("chord://lab").is_some());
        remotes.forget("chord://lab");
    }

    #[test]
    fn waking_asks_once_the_network_is_back() {
        let fake = Fake {
            plans: Mutex::new(vec![Plan::Silent, Plan::Answers].into()),
            ..Fake::default()
        };
        let (told, offline) = (Arc::clone(&fake.told), Arc::clone(&fake.offline));
        let remotes = Remotes::with(Box::new(fake));
        remotes.connection("chord://lab").unwrap();
        offline.store(true, Ordering::SeqCst);
        remotes.woke();
        std::thread::sleep(WAKE_SETTLE + WAKE_ANSWER + Duration::from_millis(500));
        assert!(told.lock().unwrap().is_empty());
        offline.store(false, Ordering::SeqCst);
        until(|| {
            told.lock()
                .unwrap()
                .iter()
                .any(|state| state["state"] == "reconnecting")
        });
        back(&remotes);
        remotes.forget("chord://lab");
    }

    #[test]
    fn an_opening_heard_to_end_after_the_next_one_connected_loses_nothing() {
        let (remotes, told, opens) = remotes(vec![Plan::Answers, Plan::Answers]);
        remotes.connection("chord://lab").unwrap();
        remotes.disconnect("chord://lab");
        remotes.connect("chord://lab").unwrap();
        on_lost(Arc::downgrade(&remotes), "chord://lab")(&json!("the connection closed"));
        assert!(remotes.live_connection("chord://lab").is_some());
        assert_eq!(told.lock().unwrap().last().unwrap()["state"], "connected");
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        remotes.forget("chord://lab");
    }

    #[test]
    fn a_window_that_starts_later_hears_where_a_host_stands() {
        let (remotes, _, _) = remotes(vec![Plan::Answers, Plan::Answers]);
        remotes.connection("chord://lab").unwrap();
        assert!(remotes.states().is_empty());
        remotes.disconnect("chord://lab");
        assert_eq!(
            remotes.states(),
            [json!({ "state": "disconnected", "host": "chord://lab" })]
        );
        remotes.retry("chord://lab");
        back(&remotes);
        assert!(remotes.states().is_empty());
        remotes.forget("chord://lab");
    }
}
