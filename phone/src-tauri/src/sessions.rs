//! The sessions list: every session of the account's machines the phone can
//! show, and where each machine stands.
//!
//! The account's synced records, read by
//! [`chord_link::account_records::Reader`], name the sessions of projects
//! that sync and the machine each lives on, and work with no network. The
//! relay reaches each machine that is online and lets others open it: the
//! phone opens one connection to each, asks `sessions_held`, and hears the
//! `sessions_held` event as they change. Those rows say more: the sessions
//! of projects that do not sync, whether a turn runs, what a session waits
//! on, and whether it is unread there.
//!
//! A machine whose rows the phone holds is listed by them alone. Any other
//! machine uses synced sessions. Saved rows supplement disconnected machines
//! where their projects have no synced rows. Refusal and update states never
//! restore private rows.
//!
//! The page is given the [`List`] whole each time it changes. It holds no
//! key and no token: the relay's standing, the machines' names and states,
//! and the sessions' rows.

pub mod account;
pub mod follow;
pub mod held;
mod last_read;
pub mod machine;
mod presence;
pub mod recovery;
pub mod watch;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chord_link::account_records::{Reader, Synced};
use chord_link::account_signin::Client;
use chord_link::relay::journal::{Event as Recorded, Journal};
use chord_link::relay_client::{Row, Standing};
use chord_link::wait_line::WaitLine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::platform::Network;
use held::{HeldRow, Waits};

/// The event the page hears the list in, each time it changes.
pub const SESSIONS_CHANGED: &str = "chord-sessions";

/// How the phone follows a machine's sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Follows {
    /// It told its sessions over its connection.
    Held,
    /// It is online, and the phone is opening a connection to it.
    Connecting,
    /// Its Chord is from before `sessions_held`, or speaks no protocol the
    /// phone does: only synced sessions are shown.
    Update,
    /// It is away or closed to others: synced sessions are shown, supplemented
    /// with last-read rows only while disconnected.
    Synced,
}

/// One of the account's machines, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineView {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub phone_start: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub phone_presentations: bool,
    pub device: String,
    /// Its name in the account, none when its label does not open.
    pub name: Option<String>,
    pub platform: String,
    /// As the relay says: `online`, `update`, `app_update`, `asleep`,
    /// `looking`, `offline` or `closed`.
    pub state: &'static str,
    /// When the account last saw it, in seconds.
    pub last_seen: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notifications: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    pub follows: Follows,
}

/// One session, as a row of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conduct: Vec<serde_json::Value>,
    /// The token of the session that started this one, when known.
    pub starter: Option<String>,
    pub token: String,
    /// The device of the machine it lives on.
    pub machine: String,
    /// What the list groups it under: its folder there for a session the
    /// machine told, its project's record for a synced one.
    pub project: String,
    pub project_name: String,
    pub title: Option<String>,
    pub harness: Option<String>,
    /// In milliseconds, by its machine's clock.
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    /// A turn runs; none where that is not known.
    pub running: Option<bool>,
    /// A run is up for it.
    pub live: bool,
    pub run: Option<String>,
    pub instance: Option<String>,
    pub unread: bool,
    /// The user moved it into Earlier on its machine.
    #[serde(default)]
    pub earlier: bool,
    /// Whether its project stands under Inactive on its machine, where it
    /// says.
    #[serde(default)]
    pub inactive: Option<bool>,
    pub terminal: bool,
    pub waits: Option<Waits>,
    /// What it waits for, in one line, where its machine says.
    #[serde(default, deserialize_with = "chord_link::wait_line::read")]
    pub waits_for: Option<WaitLine>,
    /// The machine tells it live; false for synced and last-read rows.
    pub held: bool,
}

/// What the page is given.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    /// The phone follows an account. The relay's standing may say it is
    /// signed out a while, as while its token is renewed.
    pub in_account: bool,
    /// Where the relay stands, `{ state, detail? }`.
    pub relay: Value,
    pub machines: Vec<MachineView>,
    pub sessions: Vec<SessionView>,
}

impl List {
    /// The list of a phone that follows nothing yet.
    pub fn signed_out() -> Self {
        List {
            in_account: false,
            relay: Standing::SignedOut.json(),
            machines: Vec::new(),
            sessions: Vec::new(),
        }
    }
}

/// How long the app stays connected in the background before it closes
/// its connections to the relay and to every machine.
pub const CLOSE_IN_BACKGROUND: Duration = Duration::from_secs(180);

/// How long leaving the account waits for following to stop.
const STOP_WITHIN: Duration = Duration::from_secs(5);

/// Starts following anew, each time the app comes back after its
/// connections were closed.
pub type Start = Arc<dyn Fn() -> follow::Following + Send + Sync>;

#[derive(Default)]
struct State {
    /// How to follow the account, once the phone is in one.
    start: Option<Start>,
    following: Option<Arc<follow::Following>>,
    /// Detached followings still own writers until shutdown is acknowledged.
    retiring: Vec<Arc<follow::Following>>,
    starting: usize,
    /// The list as it stood when following closed in the background.
    kept: Option<List>,
    /// Counts each move between the foreground and the background, so a
    /// close that was waiting knows the app came back since.
    moved: u64,
    /// The app is in the background.
    background: bool,
}

/// The phone's following, once it has an account to follow.
///
/// In the background it goes on for [`CLOSE_IN_BACKGROUND`], then closes
/// its connections, keeping the list as it stood; it follows anew when the
/// app comes back. A network change connects to the relay again at once
/// and tries every machine.
pub struct Sessions {
    stopping: Mutex<()>,
    journal: Mutex<Option<Journal>>,
    cache: Mutex<Option<Arc<crate::history_cache::Cache>>>,
    state: Arc<Mutex<State>>,
    close_after: Duration,
    network: NetworkWatch,
    /// The conversation the page follows, over every following.
    watch: Arc<watch::Watch>,
    pub(crate) presence: Arc<presence::Presence>,
    /// The messages left in the account, and which computers collect them.
    pub(crate) mail: Arc<crate::mail::Mail>,
}

impl Default for Sessions {
    fn default() -> Self {
        Sessions::closing_after(CLOSE_IN_BACKGROUND)
    }
}

impl Sessions {
    /// Following that closes `close_after` in the background.
    pub fn closing_after(close_after: Duration) -> Self {
        Sessions {
            stopping: Mutex::new(()),
            journal: Mutex::new(None),
            cache: Mutex::new(None),
            state: Arc::default(),
            close_after,
            network: NetworkWatch::default(),
            watch: Arc::default(),
            presence: Arc::default(),
            mail: Arc::default(),
        }
    }

    pub fn remember_in(&self, cache: Arc<crate::history_cache::Cache>) {
        *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = Some(cache);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Follows the machines of the account `client` is in, keeping what
    /// the relay client keeps in `folder`, and saying hello to each machine
    /// as `label`. `emit` is given the list each time it changes, and `gone`
    /// called when the phone finds itself out of the account. Following
    /// that was under way stops. The records and the account's machines as
    /// last listed are kept across the closes in the background.
    pub fn follow(
        &self,
        client: Client,
        folder: &Path,
        label: String,
        emit: follow::Emit,
        gone: account::Gone,
        changed: follow::Changed,
    ) {
        let journal = self
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(|| Journal::new(&folder.join("remote")))
            .clone();
        self.presence.account(client.clone());
        let reader = Arc::new(Reader::new(client.clone()));
        let records: Arc<dyn follow::Records> = Arc::new(account::AccountRecords {
            reader: Arc::clone(&reader),
            gone,
            changed,
        });
        let listing = Arc::new(account::Listing::default());
        let folder = folder.to_path_buf();
        let mail = Arc::clone(&self.mail);
        self.follow_account(
            move |changed| {
                Arc::new(account::AccountRelay::start(
                    client.clone(),
                    Arc::clone(&reader),
                    Arc::clone(&listing),
                    &folder,
                    changed,
                    journal.clone(),
                    Arc::clone(&mail),
                ))
            },
            records,
            label,
            emit,
        );
    }

    /// Follows one account over the relay `relay` makes each time it
    /// starts. The records as last read are kept from one start to the
    /// next, and go with the account: following another, or stopping,
    /// leaves them behind.
    fn follow_account(
        &self,
        relay: impl Fn(follow::Changed) -> Arc<dyn follow::Relay> + Send + Sync + 'static,
        records: Arc<dyn follow::Records>,
        label: String,
        emit: follow::Emit,
    ) {
        let synced = follow::LastSynced::default();
        let mut remembering = recovery::Recovery::default();
        if let Some(cache) = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            remembering.remember_in(cache);
        }
        let recovery = Arc::new(Mutex::new(remembering));
        let watch = Arc::clone(&self.watch);
        let tell: follow::Tell = Arc::new(move |device, said| watch.heard(device, said));
        self.follow_with(Arc::new(move || {
            follow::Following::start_recovering(
                &relay,
                Arc::clone(&records),
                Arc::clone(&synced),
                label.clone(),
                Arc::clone(&emit),
                Arc::clone(&tell),
                Arc::clone(&recovery),
            )
        }));
    }

    /// Follows as `start` does, now and each time the app comes back.
    /// Following started in the background closes after a while, as any
    /// following does there. No conversation of the account before is
    /// followed on.
    pub fn follow_with(&self, start: Start) {
        self.watch.forget();
        let moved = {
            let mut state = self.state();
            if let Some(following) = state.following.take() {
                following.stop();
                state.retiring.push(following);
            }
            state.start = Some(Arc::clone(&start));
            state.kept = None;
            state.moved += 1;
            (state.moved, state.background)
        };
        let (moved, background) = moved;
        Self::start(&self.state, moved, &start);
        if background {
            self.close_later(moved);
        }
    }

    /// Starts following with `start`, outside the lock, and keeps it while
    /// nothing moved since `moved`.
    fn start(shared: &Mutex<State>, moved: u64, start: &Start) {
        {
            let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
            if state.moved != moved || state.start.is_none() {
                return;
            }
            state.starting += 1;
        }
        let following = Arc::new(start());
        let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
        state.starting -= 1;
        if state.moved == moved && state.following.is_none() {
            state.following = Some(following);
            state.kept = None;
        } else {
            following.stop();
            state.retiring.push(following);
        }
    }

    /// The following under way, taken out of the lock to be called.
    fn following(&self) -> Option<Arc<follow::Following>> {
        self.state().following.clone()
    }

    /// Stops following and answers whether every writer has stopped.
    /// Detached followings and admitted starts remain tracked on timeout.
    /// The conversation and its kept items are forgotten too.
    pub fn stop(&self) -> bool {
        let _stopping = self.stopping.lock().unwrap_or_else(PoisonError::into_inner);
        self.presence.stop();
        self.watch.forget();
        self.mail.close();
        *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let following = {
            let mut state = self.state();
            state.start = None;
            state.kept = None;
            state.moved += 1;
            if let Some(following) = state.following.take() {
                state.retiring.push(following);
            }
            std::mem::take(&mut state.retiring)
        };
        let since = std::time::Instant::now();
        let mut pending = Vec::new();
        for following in following {
            if !following.stop_waiting(STOP_WITHIN.saturating_sub(since.elapsed())) {
                pending.push(following);
            }
        }
        let mut state = self.state();
        state.retiring.extend(pending);
        state.starting == 0 && state.retiring.is_empty() && state.following.is_none()
    }

    /// The list as it stands, or as it stood when following closed in the
    /// background; an empty one while nothing is followed.
    pub fn list(&self) -> List {
        let (following, kept) = {
            let state = self.state();
            (state.following.clone(), state.kept.clone())
        };
        match (following, kept) {
            (Some(following), _) => following.list(),
            (None, Some(kept)) => kept,
            (None, None) => List::signed_out(),
        }
    }

    /// The conversation the page follows.
    pub fn watch(&self) -> &Arc<watch::Watch> {
        &self.watch
    }

    /// The machine `device`, while the phone follows it over an open
    /// connection.
    pub fn machine(&self, device: &str) -> Option<Arc<machine::Machine>> {
        self.following()?.machine(device)
    }

    pub fn choices_changed(&self) {
        if let Some(following) = self.following() {
            following.choices_changed();
        }
    }

    /// Tries every machine again now. Nothing while nothing is followed.
    pub fn try_now(&self) {
        if let Some(following) = self.following() {
            following.try_now();
        }
    }

    /// The phone moved to another network. Nothing while nothing is
    /// followed, as in the background once the connections closed.
    pub fn network_changed(&self) {
        if let Some(following) = self.following() {
            following.network_changed();
        }
    }

    /// The network the phone is on as the app starts, which the first
    /// report is told from. A report already heard is newer.
    pub fn starts_on(&self, network: Network) {
        self.network.starts_on(network);
    }

    /// The platform reports the network the phone is on: a move onto a
    /// network from another, or from none, connects again.
    pub fn network(&self, network: Network) {
        let (moved, event) = self.network.report(network);
        if event != Recorded::NetworkRepeated {
            self.record(event);
        }
        if event == Recorded::NetworkProperties {
            if let Some(following) = self.following() {
                following.foreground();
            }
        }
        if moved {
            self.network_changed();
        }
    }

    /// Deletes the journal once account writers have stopped.
    pub fn clear_record(&self) -> bool {
        let mut slot = self.journal.lock().unwrap_or_else(PoisonError::into_inner);
        if slot
            .as_ref()
            .is_some_and(|journal| journal.clear().is_err())
        {
            return false;
        }
        *slot = None;
        true
    }

    /// Keeps diagnostics and the messages left in the account in the
    /// platform's private no-backup folder.
    pub fn record_in(&self, folder: &Path) {
        *self.journal.lock().unwrap_or_else(PoisonError::into_inner) = Some(Journal::new(folder));
        self.mail.open(folder, crate::mail::now_millis());
    }

    fn record(&self, event: Recorded) {
        if let Some(journal) = self
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            journal.record(event);
        }
    }

    /// Closes connections after the background interval unless resumed.
    pub fn background(&self) {
        self.presence.foreground(false);
        self.record(Recorded::Background);
        let moved = {
            let mut state = self.state();
            state.moved += 1;
            state.background = true;
            if state.following.is_none() {
                return;
            }
            state.moved
        };
        self.close_later(moved);
    }

    /// Closes the connections after [`Sessions::closing_after`], unless
    /// anything moved since `moved`.
    fn close_later(&self, moved: u64) {
        let shared = Arc::clone(&self.state);
        let after = self.close_after;
        let journal = self
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
            if state.moved != moved {
                return;
            }
            if let Some(following) = state.following.take() {
                if let Some(journal) = journal {
                    journal.record(Recorded::BackgroundClosed);
                }
                // Read while it still follows, since a machine let go of
                // has no sessions open.
                state.kept = Some(following.list());
                following.stop();
                state.retiring.push(following);
            }
        });
    }

    /// The app came back: following goes on, or starts anew where it
    /// closed in the background, on a thread of its own since it reads the
    /// disk. The list stays as it stood until it has started.
    pub fn foreground(&self) {
        self.presence.foreground(true);
        self.record(Recorded::Foreground);
        if let Some(following) = self.following() {
            following.foreground();
        }
        let (moved, start) = {
            let mut state = self.state();
            state.moved += 1;
            state.background = false;
            match (&state.following, &state.start) {
                (None, Some(start)) => (state.moved, Arc::clone(start)),
                _ => return,
            }
        };
        let shared = Arc::clone(&self.state);
        std::thread::spawn(move || Self::start(&shared, moved, &start));
    }
}

/// The network the platform last reported, to tell a move from a report of
/// the same network.
#[derive(Default)]
pub struct NetworkWatch(Mutex<Option<Network>>);

impl NetworkWatch {
    fn last(&self) -> std::sync::MutexGuard<'_, Option<Network>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes `network` as where the phone is, unless a report said already.
    pub fn starts_on(&self, network: Network) {
        self.last().get_or_insert(network);
    }

    /// Whether `network` is a move onto a network: online now, and not on
    /// this same one before. With nothing known before, a report says only
    /// where the phone is.
    pub fn moved(&self, network: Network) -> bool {
        self.report(network).0
    }

    fn report(&self, network: Network) -> (bool, Recorded) {
        let last = self.last().replace(network);
        let moved = match (last, network) {
            (Some(Network::Offline), Network::Online { .. }) => true,
            (
                Some(Network::Online {
                    identity: before, ..
                }),
                Network::Online {
                    identity: after, ..
                },
            ) => before != after,
            _ => false,
        };
        let event = if last == Some(network) {
            Recorded::NetworkRepeated
        } else if moved {
            Recorded::NetworkChanged
        } else if matches!(network, Network::Offline) {
            Recorded::NetworkOffline
        } else if last.is_some_and(|last| last != network) {
            Recorded::NetworkProperties
        } else {
            Recorded::NetworkRepeated
        };
        (moved, event)
    }
}

/// What the phone knows of one machine's sessions over its connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Held(Vec<HeldRow>),
    Update,
}

/// The list from where the relay stands, the machines it lists, what each
/// machine's connection told, and the synced records. While no machine is
/// listed, as offline before the account was ever listed, each machine
/// the synced sessions name as their home is listed as offline, unnamed.
pub fn list(
    standing: &Standing,
    rows: &[Row],
    links: &HashMap<String, Link>,
    synced: &Synced,
) -> List {
    let projects: BTreeMap<&str, &str> = synced
        .projects
        .iter()
        .flat_map(|project| {
            project
                .ids
                .iter()
                .map(move |id| (id.as_str(), project.name.as_str()))
        })
        .collect();
    let synced_of = |device: &str| -> Vec<SessionView> {
        synced
            .sessions
            .iter()
            .filter(|session| session.home.to_string() == device)
            .filter_map(|session| {
                let name = projects.get(session.project.as_str())?;
                Some(SessionView {
                    token: session.token.clone(),
                    starter: session.starter.clone(),
                    machine: device.to_string(),
                    project: format!("#{}", session.project),
                    project_name: name.to_string(),
                    title: session.title.clone(),
                    harness: session.harness.clone(),
                    started: session.started,
                    last_turn: session.last_turn,
                    running: Some(session.running),
                    live: false,
                    run: None,
                    instance: None,
                    unread: false,
                    earlier: false,
                    inactive: None,
                    terminal: false,
                    conduct: vec![],
                    waits: None,
                    waits_for: None,
                    held: false,
                })
            })
            .collect()
    };
    let mut machines = Vec::new();
    let mut sessions = Vec::new();
    if rows.is_empty() {
        let mut homes: Vec<String> = synced
            .sessions
            .iter()
            .map(|session| session.home.to_string())
            .collect();
        homes.sort();
        homes.dedup();
        for home in homes {
            sessions.extend(synced_of(&home));
            machines.push(MachineView {
                phone_start: false,
                phone_presentations: false,
                device: home,
                name: None,
                platform: "unknown".into(),
                state: "offline",
                last_seen: 0,
                notifications: None,
                removed: Vec::new(),
                follows: Follows::Synced,
            });
        }
    }
    for row in rows {
        let follows = match (row.state, links.get(&row.device)) {
            ("update" | "app_update", _) | ("online", Some(Link::Update)) => Follows::Update,
            ("online", Some(Link::Held(_))) => Follows::Held,
            ("online", _) => Follows::Connecting,
            _ => Follows::Synced,
        };
        match (follows, links.get(&row.device)) {
            (Follows::Held, Some(Link::Held(held))) => {
                sessions.extend(held.iter().map(|session| told(&row.device, session)));
            }
            _ => sessions.extend(synced_of(&row.device)),
        }
        machines.push(MachineView {
            phone_start: false,
            phone_presentations: false,
            device: row.device.clone(),
            name: row.name.clone(),
            platform: row.platform.clone(),
            state: row.state,
            last_seen: row.last_seen,
            notifications: None,
            removed: Vec::new(),
            follows,
        });
    }
    List {
        in_account: true,
        relay: standing.json(),
        machines,
        sessions,
    }
}

/// A session as its machine told it.
fn told(device: &str, session: &HeldRow) -> SessionView {
    SessionView {
        token: session.token.clone(),
        starter: session.starter.clone(),
        machine: device.to_string(),
        project: session.project.clone(),
        project_name: folder_name(&session.project),
        title: session.title.clone(),
        harness: (!session.harness.is_empty()).then(|| session.harness.clone()),
        started: session.started,
        last_turn: session.last_turn,
        running: session.running,
        live: session.run.is_some(),
        run: session.run.clone(),
        instance: session.instance.clone(),
        unread: session.unread,
        earlier: session.earlier,
        inactive: session.inactive,
        terminal: session.terminal,
        conduct: session.conduct.clone(),
        waits: session.waits,
        waits_for: session.waits_for.clone(),
        held: true,
    }
}

/// A project's name from its folder: the folder's last part, on any
/// machine's paths.
pub fn folder_name(folder: &str) -> String {
    folder
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(folder)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_link::account_crypto::wire::Id;
    use chord_link::account_records::Project;
    use chord_link::account_sync::session::Session;
    use serde_json::json;

    fn device(n: u8) -> Id {
        Id::from([n; 16])
    }

    fn machine(n: u8, name: &str, state: &'static str) -> Row {
        Row {
            device: device(n).to_string(),
            machine: None,
            name: Some(name.into()),
            platform: "macos".into(),
            state,
            choosable: state == "online",
            chord_version: "1.0.0".into(),
            last_seen: 100,
        }
    }

    fn synced() -> Synced {
        let session = |token: &str, project: &str, home: u8| Session {
            token: token.into(),
            project: project.into(),
            title: Some(format!("{token} title")),
            harness: Some("claude-code".into()),
            harness_account: None,
            conversation: None,
            started: Some(1),
            last_turn: Some(5),
            home: device(home),
            running: false,
            state_at: None,
            work: None,
            starter: None,
        };
        Synced {
            projects: vec![Project {
                id: "p-new".into(),
                ids: vec!["p-new".into(), "p-old".into()],
                name: "garden".into(),
                remote: "github.com/x/garden".into(),
                subpath: None,
                sync: true,
            }],
            sessions: vec![
                session("s-1", "p-old", 1),
                session("s-2", "p-new", 2),
                session("s-3", "unknown", 2),
            ],
            ..Synced::default()
        }
    }

    fn held(token: &str) -> HeldRow {
        serde_json::from_value(json!({
            "token": token, "project": "/Users/me/work/chord/", "harness": "claude-code",
            "run": "r", "running": true, "unread": true, "waits": "question",
            "waitsFor": "Go on?"
        }))
        .unwrap()
    }

    #[test]
    fn starter_reaches_the_page_from_held_and_synced_rows() {
        let mut row = held("child");
        row.starter = Some("parent".into());
        assert_eq!(told("device", &row).starter.as_deref(), Some("parent"));
        let mut records = synced();
        records.sessions[0].starter = Some("synced-parent".into());
        let rows = [machine(1, "studio", "offline")];
        let listed = list(&Standing::Connected, &rows, &HashMap::new(), &records);
        assert!(listed
            .sessions
            .iter()
            .any(|s| s.starter.as_deref() == Some("synced-parent")));
        assert_eq!(
            serde_json::to_value(told("device", &row)).unwrap()["starter"],
            "parent"
        );
    }

    #[test]
    fn a_machine_that_told_its_sessions_is_listed_by_them_alone() {
        let rows = [machine(1, "studio", "online")];
        let links = HashMap::from([(device(1).to_string(), Link::Held(vec![held("h-1")]))]);
        let list = list(&Standing::Connected, &rows, &links, &synced());
        assert_eq!(list.machines[0].follows, Follows::Held);
        assert_eq!(list.sessions.len(), 1);
        let session = &list.sessions[0];
        assert_eq!(session.token, "h-1");
        assert_eq!(session.project, "/Users/me/work/chord/");
        assert_eq!(session.project_name, "chord");
        assert!(session.held && session.live && session.unread);
        assert_eq!(session.waits, Some(Waits::Question));
        assert_eq!(session.waits_for, WaitLine::of("Go on?"));
        assert_eq!(list.relay, json!({ "state": "connected" }));
        assert!(list.in_account && !List::signed_out().in_account);
    }

    #[test]
    fn a_machine_away_is_listed_by_its_synced_sessions_of_known_projects() {
        let rows = [machine(1, "studio", "asleep"), machine(2, "nuc", "closed")];
        let list = list(&Standing::Connected, &rows, &HashMap::new(), &synced());
        let follows: Vec<_> = list.machines.iter().map(|m| m.follows).collect();
        assert_eq!(follows, [Follows::Synced, Follows::Synced]);
        let tokens: Vec<_> = list.sessions.iter().map(|s| s.token.as_str()).collect();
        assert_eq!(tokens, ["s-1", "s-2"]);
        assert_eq!(list.sessions[0].project, "#p-old");
        assert_eq!(list.sessions[0].project_name, "garden");
        assert!(!list.sessions[0].held && !list.sessions[0].live);
    }

    #[test]
    fn a_machine_online_shows_its_synced_sessions_until_it_tells_its_own() {
        let rows = [machine(1, "studio", "online"), machine(2, "nuc", "online")];
        let links = HashMap::from([
            (device(1).to_string(), Link::Connecting),
            (device(2).to_string(), Link::Update),
        ]);
        let list = list(&Standing::Connected, &rows, &links, &synced());
        let follows: Vec<_> = list.machines.iter().map(|m| m.follows).collect();
        assert_eq!(follows, [Follows::Connecting, Follows::Update]);
        assert_eq!(list.sessions.len(), 2);
    }

    #[test]
    fn with_no_machine_listed_the_homes_of_the_synced_sessions_are_listed_offline() {
        let waiting = Standing::Waiting("offline".into());
        let list = list(&waiting, &[], &HashMap::new(), &synced());
        let machines: Vec<_> = list
            .machines
            .iter()
            .map(|m| (m.device.clone(), m.name.clone(), m.state, m.follows))
            .collect();
        assert_eq!(
            machines,
            [
                (device(1).to_string(), None, "offline", Follows::Synced),
                (device(2).to_string(), None, "offline", Follows::Synced),
            ]
        );
        let tokens: Vec<_> = list.sessions.iter().map(|s| s.token.as_str()).collect();
        assert_eq!(tokens, ["s-1", "s-2"]);
    }

    #[test]
    fn a_network_report_moves_only_onto_another_network() {
        let watch = NetworkWatch::default();
        let wifi = Network::Online {
            metered: false,
            identity: 0,
        };
        let cell = Network::Online {
            metered: true,
            identity: 0,
        };
        assert!(!watch.moved(wifi), "the first report says where it is");
        assert!(!watch.moved(wifi));
        assert!(
            !watch.moved(cell),
            "metering alone does not move the socket"
        );
        assert!(!watch.moved(cell), "a repeated report does not renew");
        assert!(!watch.moved(Network::Offline));
        assert!(watch.moved(cell));
    }

    #[test]
    fn equally_metered_networks_have_distinct_identities() {
        let watch = NetworkWatch::default();
        let first = Network::Online {
            metered: false,
            identity: 1,
        };
        let second = Network::Online {
            metered: false,
            identity: 2,
        };
        watch.starts_on(first);
        assert!(watch.moved(second));
        assert!(!watch.moved(second));
    }

    #[test]
    fn the_first_report_after_the_start_is_told_from_the_network_then() {
        let wifi = Network::Online {
            metered: false,
            identity: 0,
        };
        let cell = Network::Online {
            metered: true,
            identity: 1,
        };
        let watch = NetworkWatch::default();
        watch.starts_on(wifi);
        assert!(watch.moved(cell));

        let watch = NetworkWatch::default();
        watch.moved(cell);
        watch.starts_on(wifi);
        assert!(!watch.moved(cell), "a report already heard is newer");
    }

    #[test]
    fn a_machine_too_old_for_the_relay_needs_an_update() {
        let rows = [machine(1, "studio", "update")];
        let list = list(&Standing::Connected, &rows, &HashMap::new(), &synced());
        assert_eq!(list.machines[0].follows, Follows::Update);
    }

    #[test]
    fn the_page_is_told_no_key_or_token() {
        let rows = [machine(1, "studio", "online")];
        let links = HashMap::from([(device(1).to_string(), Link::Held(vec![held("h-1")]))]);
        let told =
            serde_json::to_value(list(&Standing::Connected, &rows, &links, &synced())).unwrap();
        assert_eq!(
            told["machines"][0],
            json!({
                "device": device(1).to_string(), "name": "studio", "platform": "macos",
                "state": "online", "lastSeen": 100, "follows": "held"
            })
        );
        let mut keys: Vec<_> = told["sessions"][0]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "earlier",
                "harness",
                "held",
                "inactive",
                "instance",
                "lastTurn",
                "live",
                "machine",
                "project",
                "projectName",
                "run",
                "running",
                "started",
                "starter",
                "terminal",
                "title",
                "token",
                "unread",
                "waits",
                "waitsFor"
            ]
        );
    }

    #[test]
    fn a_folder_is_named_by_its_last_part() {
        assert_eq!(folder_name("/Users/me/chord"), "chord");
        assert_eq!(folder_name("C:\\work\\demo\\"), "demo");
        assert_eq!(folder_name("/"), "/");
    }

    mod background {
        use super::*;
        use crate::sessions::follow::tests::{following, machine, serving, FakeRelay, NoRecords};
        use crate::sessions::machine::tests::until;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        /// Following over a new fake relay each start, with the relays
        /// started so far.
        fn sessions(close_after: Duration) -> (Sessions, Arc<Mutex<Vec<Arc<FakeRelay>>>>) {
            let relays = Arc::new(Mutex::new(Vec::new()));
            let started = Arc::clone(&relays);
            let sessions = Sessions::closing_after(close_after);
            sessions.follow_with(Arc::new(move || {
                let relay = FakeRelay::new();
                relay
                    .far
                    .lock()
                    .unwrap()
                    .insert("studio".into(), serving(&["a"]));
                relay.set(vec![machine("studio", "online")]);
                started.lock().unwrap().push(Arc::clone(&relay));
                following(&relay, Arc::new(|_| {}))
            }));
            (sessions, relays)
        }

        fn held(sessions: &Sessions) -> bool {
            sessions.list().sessions.iter().any(|session| session.held)
        }

        #[test]
        fn the_connections_close_a_while_in_the_background_and_follow_again_on_coming_back() {
            let (sessions, relays) = sessions(Duration::from_millis(50));
            until("the machine told its sessions", || held(&sessions));
            sessions.background();
            until("the relay is let go", || {
                relays.lock().unwrap()[0].stopped.load(Ordering::SeqCst)
            });
            assert!(held(&sessions), "the list stays as it stood");
            sessions.network_changed();
            assert_eq!(*relays.lock().unwrap()[0].reconnected.lock().unwrap(), 0);
            sessions.foreground();
            until("it follows anew", || relays.lock().unwrap().len() == 2);
            until("the machine told its sessions again", || held(&sessions));
        }

        #[test]
        fn following_started_in_the_background_closes_a_while_after() {
            let relays = Arc::new(Mutex::new(Vec::new()));
            let started = Arc::clone(&relays);
            let sessions = Sessions::closing_after(Duration::from_millis(20));
            sessions.background();
            sessions.follow_with(Arc::new(move || {
                let relay = FakeRelay::new();
                started.lock().unwrap().push(Arc::clone(&relay));
                following(&relay, Arc::new(|_| {}))
            }));
            until("the relay is let go", || {
                relays.lock().unwrap()[0].stopped.load(Ordering::SeqCst)
            });
            sessions.stop();
            sessions.follow_with(Arc::new({
                let started = Arc::clone(&relays);
                move || {
                    let relay = FakeRelay::new();
                    started.lock().unwrap().push(Arc::clone(&relay));
                    following(&relay, Arc::new(|_| {}))
                }
            }));
            until("a stop keeps the background", || {
                relays.lock().unwrap()[1].stopped.load(Ordering::SeqCst)
            });
            sessions.foreground();
            until("it follows anew", || relays.lock().unwrap().len() == 3);
        }

        #[test]
        fn a_stop_returns_once_the_relay_is_let_go() {
            let (sessions, relays) = sessions(CLOSE_IN_BACKGROUND);
            until("it follows", || held(&sessions));
            sessions.stop();
            assert!(relays.lock().unwrap()[0].stopped.load(Ordering::SeqCst));
        }

        #[test]
        fn coming_back_starts_following_off_the_thread_it_is_told_on() {
            let threads = Arc::new(Mutex::new(Vec::new()));
            let started = Arc::clone(&threads);
            let sessions = Sessions::closing_after(Duration::from_millis(1));
            sessions.follow_with(Arc::new(move || {
                started.lock().unwrap().push(std::thread::current().id());
                following(&FakeRelay::new(), Arc::new(|_| {}))
            }));
            sessions.background();
            until("following closed", || sessions.following().is_none());
            sessions.foreground();
            until("it follows anew", || threads.lock().unwrap().len() == 2);
            assert_ne!(threads.lock().unwrap()[1], std::thread::current().id());
        }

        /// The records of [`synced`], which take a while to read once
        /// `slow` is set.
        #[derive(Default)]
        struct SlowRecords {
            slow: AtomicBool,
            refreshed: AtomicUsize,
        }

        impl follow::Records for SlowRecords {
            fn refresh(&self) -> bool {
                self.refreshed.fetch_add(1, Ordering::SeqCst);
                false
            }
            fn read(&self) -> Option<Synced> {
                if self.slow.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Some(synced())
            }
        }

        type Lists = Arc<Mutex<Vec<List>>>;

        /// Follows an account with one machine, asleep, and `records`.
        fn follow_asleep(sessions: &Sessions, records: Arc<dyn follow::Records>) -> Lists {
            let lists = Lists::default();
            let told = Arc::clone(&lists);
            sessions.follow_account(
                |changed| {
                    let relay = FakeRelay::new();
                    *relay.changed.lock().unwrap() = Some(changed);
                    relay.set(vec![machine(&device(1).to_string(), "asleep")]);
                    relay
                },
                records,
                "Pixel 9".into(),
                Arc::new(move |list| told.lock().unwrap().push(list.clone())),
            );
            lists
        }

        #[test]
        fn no_list_after_coming_back_drops_the_synced_sessions() {
            let sessions = Sessions::closing_after(Duration::from_millis(1));
            let records = Arc::new(SlowRecords::default());
            let lists = follow_asleep(&sessions, Arc::clone(&records) as _);
            until("the synced sessions are listed", || {
                !sessions.list().sessions.is_empty()
            });
            let before = sessions.list();
            until("the records were refreshed", || {
                records.refreshed.load(Ordering::SeqCst) == 1
            });

            records.slow.store(true, Ordering::SeqCst);
            sessions.background();
            until("following closed", || sessions.following().is_none());
            lists.lock().unwrap().clear();
            sessions.foreground();
            until("the records were refreshed again", || {
                assert_eq!(sessions.list(), before);
                records.refreshed.load(Ordering::SeqCst) == 2
            });
            until("the list was told", || !lists.lock().unwrap().is_empty());
            for list in lists.lock().unwrap().iter() {
                assert_eq!(*list, before);
            }
        }

        #[test]
        fn another_account_lists_nothing_of_the_one_before() {
            let sessions = Sessions::default();
            follow_asleep(&sessions, Arc::new(SlowRecords::default()));
            until("the synced sessions are listed", || {
                !sessions.list().sessions.is_empty()
            });
            let lists = follow_asleep(&sessions, Arc::new(NoRecords));
            assert!(sessions.list().sessions.is_empty());
            until("the list was told", || !lists.lock().unwrap().is_empty());
            assert!(lists.lock().unwrap().iter().all(|l| l.sessions.is_empty()));

            follow_asleep(&sessions, Arc::new(SlowRecords::default()));
            sessions.stop();
            assert_eq!(sessions.list(), List::signed_out());
        }

        #[test]
        fn returning_after_background_close_requires_a_live_follow_for_calls() {
            let sessions = Sessions::closing_after(Duration::from_millis(1));
            let starts = AtomicUsize::new(0);
            let (started, opened) = std::sync::mpsc::channel();
            let (release, wait) = std::sync::mpsc::channel();
            let wait = Arc::new(Mutex::new(wait));
            sessions.follow_account(
                move |changed| {
                    let relay = FakeRelay::new();
                    *relay.changed.lock().unwrap() = Some(changed);
                    if starts.fetch_add(1, Ordering::SeqCst) == 0 {
                        relay
                            .far
                            .lock()
                            .unwrap()
                            .insert("studio".into(), serving(&["a"]));
                    } else {
                        let (started, wait) = (started.clone(), Arc::clone(&wait));
                        relay.far.lock().unwrap().insert(
                            "studio".into(),
                            Box::new(move || {
                                let _ = started.send(());
                                let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(30));
                                Err("first retry failed".into())
                            }),
                        );
                    }
                    relay.set(vec![machine("studio", "online")]);
                    relay
                },
                Arc::new(NoRecords),
                "phone".into(),
                Arc::new(|_| {}),
            );
            until("initial live rows", || sessions.list().sessions.len() == 1);
            sessions.background();
            until("background connections closed", || {
                sessions.following().is_none()
            });
            sessions.foreground();
            opened.recv_timeout(Duration::from_secs(30)).unwrap();
            until("new following installed", || sessions.following().is_some());
            assert!(!held(&sessions));
            release.send(()).unwrap();
            until("the failed retry is reflected", || {
                sessions.list().sessions.is_empty()
            });
        }

        #[test]
        fn coming_back_in_time_keeps_the_connections() {
            let (sessions, relays) = sessions(Duration::from_millis(50));
            sessions.background();
            sessions.foreground();
            assert_eq!(*relays.lock().unwrap()[0].checked.lock().unwrap(), 1);
            sessions.background();
            sessions.foreground();
            assert_eq!(*relays.lock().unwrap()[0].checked.lock().unwrap(), 2);
            std::thread::sleep(Duration::from_millis(150));
            assert!(!relays.lock().unwrap()[0].stopped.load(Ordering::SeqCst));
            assert_eq!(relays.lock().unwrap().len(), 1);
        }

        #[test]
        fn a_network_change_reaches_the_relay_while_following() {
            let (sessions, relays) = sessions(CLOSE_IN_BACKGROUND);
            sessions.network_changed();
            assert_eq!(*relays.lock().unwrap()[0].reconnected.lock().unwrap(), 1);
        }

        #[test]
        fn vpn_network_reports_renew_once_and_record_only_fixed_categories() {
            let scratch = chord_link::scratch::Scratch::new("vpn-reports");
            let (sessions, relays) = sessions(CLOSE_IN_BACKGROUND);
            sessions.record_in(scratch.path());
            let vpn = Network::Online {
                identity: 906,
                metered: false,
            };
            let metered = Network::Online {
                identity: 906,
                metered: true,
            };
            let restarted = Network::Online {
                identity: 907,
                metered: true,
            };
            for network in [vpn, vpn, metered, metered] {
                sessions.network(network);
            }
            assert_eq!(*relays.lock().unwrap()[0].reconnected.lock().unwrap(), 0);
            sessions.network(restarted);
            sessions.network(restarted);
            assert_eq!(*relays.lock().unwrap()[0].reconnected.lock().unwrap(), 1);
            sessions.network(Network::Offline);
            sessions.network(Network::Offline);
            sessions.network(restarted);
            sessions.network(restarted);
            assert_eq!(*relays.lock().unwrap()[0].reconnected.lock().unwrap(), 2);
            sessions.background();
            sessions.foreground();
            let log = std::fs::read_to_string(scratch.path().join("relay-events.log")).unwrap();
            let words: Vec<_> = log
                .lines()
                .map(|line| {
                    let (time, words) = line.split_once(' ').unwrap();
                    assert!(time.parse::<u128>().is_ok());
                    words
                })
                .collect();
            assert_eq!(
                words,
                [
                    "network-properties",
                    "network-changed",
                    "network-offline",
                    "network-changed",
                    "background",
                    "foreground"
                ]
            );
        }

        #[test]
        fn a_slow_look_holds_up_no_other_call() {
            let (sessions, relays) = sessions(CLOSE_IN_BACKGROUND);
            *relays.lock().unwrap()[0].look_takes.lock().unwrap() = Duration::from_millis(600);
            let sessions = Arc::new(sessions);
            let trying = Arc::clone(&sessions);
            let tried = std::thread::spawn(move || trying.try_now());
            std::thread::sleep(Duration::from_millis(50));
            let at = std::time::Instant::now();
            sessions.background();
            sessions.foreground();
            sessions.network(Network::Offline);
            let _ = sessions.list();
            assert!(
                at.elapsed() < Duration::from_millis(300),
                "{:?}",
                at.elapsed()
            );
            tried.join().unwrap();
        }

        #[test]
        fn nothing_followed_stays_so() {
            let sessions = Sessions::closing_after(Duration::from_millis(1));
            sessions.background();
            sessions.foreground();
            sessions.network_changed();
            assert_eq!(sessions.list(), List::signed_out());
        }

        #[test]
        fn leaving_the_account_lets_the_conversation_go() {
            let sessions = Sessions::default();
            let from = sessions.watch().follow("studio", "a", Some("int-1".into()));
            let event = json!({ "id": "int-1", "type": "text", "text": "secret" });
            sessions
                .watch()
                .heard("studio", machine::Said::Event(event.clone()));
            assert_eq!(sessions.watch().since(from).unwrap().len(), 1);
            sessions.stop();
            assert_eq!(sessions.watch().followed(), None);
            assert_eq!(sessions.watch().since(from), None, "nothing is kept");
            sessions
                .watch()
                .heard("studio", machine::Said::Event(event));
            assert_eq!(sessions.watch().since(from + 1), Some(vec![]));
        }

        #[test]
        fn shutdown_keeps_a_background_following_until_it_has_quiesced() {
            let (sessions, relays) = sessions(Duration::ZERO);
            let relay = relays.lock().unwrap()[0].clone();
            relay.blocked_shutdown.store(true, Ordering::SeqCst);
            sessions.background();
            until("background following detached", || {
                sessions.state().following.is_none()
            });
            assert!(!sessions.stop(), "a background writer still runs");
            relay.blocked_shutdown.store(false, Ordering::SeqCst);
            assert!(sessions.stop());
        }

        #[test]
        fn shutdown_accounts_for_a_following_still_starting() {
            let sessions = Arc::new(Sessions::default());
            let (began, started) = std::sync::mpsc::channel();
            let (release, wait) = std::sync::mpsc::channel();
            let wait = Mutex::new(wait);
            let started_sessions = sessions.clone();
            let thread = std::thread::spawn(move || {
                started_sessions.follow_with(Arc::new(move || {
                    began.send(()).unwrap();
                    wait.lock().unwrap().recv().unwrap();
                    following(&FakeRelay::new(), Arc::new(|_| {}))
                }))
            });
            started.recv().unwrap();
            let stopped = sessions.stop();
            release.send(()).unwrap();
            thread.join().unwrap();
            assert!(!stopped, "an admitted start has not returned yet");
            assert!(sessions.stop());
        }

        #[test]
        fn leaving_the_account_forgets_what_to_follow() {
            let (sessions, relays) = sessions(Duration::from_millis(50));
            sessions.stop();
            sessions.foreground();
            assert_eq!(relays.lock().unwrap().len(), 1);
            assert_eq!(sessions.list(), List::signed_out());
        }
        /// Under a local VPN a move from wifi to the cell keeps the handle and
        /// changes the metered flag alone. Not renewing is right; not even asking
        /// the broker leaves the dead connection up.
        #[test]
        fn a_metered_change_under_one_identity_at_least_checks_the_connection() {
            let (sessions, relays) = sessions(CLOSE_IN_BACKGROUND);
            sessions.network(Network::Online {
                identity: 906,
                metered: false,
            });
            sessions.network(Network::Online {
                identity: 906,
                metered: true,
            });
            let relay = relays.lock().unwrap()[0].clone();
            let (renewed, checked) = (
                *relay.reconnected.lock().unwrap(),
                *relay.checked.lock().unwrap(),
            );
            assert!(renewed + checked > 0, "neither renewed nor checked");
        }
        // Identical capability reports preserve earlier diagnostic events.
        #[test]
        fn repeated_network_reports_do_not_push_the_drop_out_of_the_record() {
            let scratch = chord_link::scratch::Scratch::new("journal-repeats");
            let (sessions, _relays) = sessions(CLOSE_IN_BACKGROUND);
            sessions.record_in(scratch.path());
            sessions.record(Recorded::Dropped);
            for _ in 0..1200 {
                sessions.network(Network::Online {
                    identity: 906,
                    metered: false,
                });
            }
            let log = std::fs::read_to_string(scratch.path().join("relay-events.log")).unwrap();
            assert!(
                log.contains(" dropped\n"),
                "the drop is gone; {} lines kept",
                log.lines().count()
            );
        }
        #[test]
        fn signing_out_clears_the_connection_record() {
            let scratch = chord_link::scratch::Scratch::new("clear-relay-record");
            let (sessions, _) = sessions(CLOSE_IN_BACKGROUND);
            sessions.record_in(scratch.path());
            sessions.record(Recorded::Dropped);
            assert!(sessions.clear_record());
            sessions.record(Recorded::NetworkChanged);
            assert!(!scratch.path().join("relay-events.log").exists());
            assert_eq!(CLOSE_IN_BACKGROUND, Duration::from_secs(180));
        }
    }
}
