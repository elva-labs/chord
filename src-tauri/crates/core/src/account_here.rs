//! The Chord account on this machine, as one service the core holds: who
//! is signed in, signing in and out, the account's machines, and keeping
//! the records in sync while the machine holds the account's keys.
//!
//! # Starting and stopping the sync
//!
//! The sync runs whenever the machine is in an account, holds its tokens
//! and holds the account's key, epoch keys and a device registered under
//! the tokens' device id: at launch and after a sign-in. A sign-in asks the
//! account for its keys first ([`account_keys::ask`]) and registers the
//! machine again when it holds them; a machine that does not is reported
//! as not set up here, and nothing syncs.
//!
//! Beside the account's sync state the service keeps the id the account's
//! style sheet record draws, which follows from the account's epoch 1 key.
//! A reset makes a new epoch 1 key and a rotation keeps it, so when the id
//! drawn now differs from the one kept, the account was reset and joined
//! again, and the sync state is set back with [`Engine::start_over`] before
//! the runner starts.
//!
//! The runner hears every change to the settings and the style sheet
//! through the store, whether made in the app or on disk, and is told of
//! the plugins changing by the core, and of the window gaining focus by
//! the app. It is stopped on a thread of its own:
//! on sign-out, when a new sign-in replaces it, and once it has stopped for
//! good, as when the machine was removed or its sign-in ran out.
//!
//! The app says when the system is going to sleep and when it has woken
//! fully. From the first until the second, no refresh starts and the runner
//! runs no pass, and going to sleep waits, bounded, for a refresh under way
//! to save. The window gaining focus also counts as a full wake. The app's
//! end waits the same way, and no refresh starts after it begins.
//!
//! When the runner waits for keys of a newer epoch, the account's keys are
//! asked for and the runner woken once the keyring holds that epoch. Until
//! the client takes up a new epoch the overview says which one is wanted.
//! An ask that does not end with the keys is made again after the runner's
//! next pass, which comes after its backoff or when the window gains focus.
//!
//! Settling the keys at launch or after a sign-in needs the account. When
//! that fails, the overview says why, and it is tried again while the
//! machine holds its tokens and nothing syncs: after a wait that doubles
//! from [`FIRST_BACKOFF_MS`] up to [`MOST_BACKOFF_MS`] when the account
//! could not be reached or failed, and whenever the window gains focus, at
//! most once in [`FOCUS_EVERY_MS`].
//!
//! Launching, signing in and signing out take one lock for what they do
//! after the browser, so one never starts a runner over another's. The
//! runner never needs that lock, so they may stop it while they hold it.
//!
//! # Answers to changes that wait
//!
//! Approving or declining a change keeps the engine's [`Answered`] for the
//! run, by digest, so [`AccountHere::reopen`] can put the change back to
//! waiting while the window still shows the answer. The engine decides
//! whether it still can.
//!
//! # The overview
//!
//! [`Overview`] is all the window shows of the account. A watcher thread
//! looks at the runner every [`WATCH_EVERY`] and after every call, and
//! emits [`ACCOUNT_CHANGED`] with the overview whenever it differs from the
//! one emitted last. Every overview built to emit or to answer a call
//! carries a number higher than any before it in the run, so the window
//! keeps the newest whatever order they reach it in.
//!
//! A build against musl, which is the daemon's, has none of this.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zeroize::Zeroizing;

use crate::account_api::{self, Api, Http};
use crate::account_crypto::wire::{AccountKeys, Id, Platform};
use crate::account_devices;
use crate::account_keys::{self, Keys};
use crate::account_signin::{self as signin, Cancel, Client, SignInOptions, UnkeptKey};
use crate::account_store::{self, Account, AccountStore, KeychainError, Profile};
use crate::account_sync::items::STYLE_NAME;
use crate::account_sync::kinds::Part;
use crate::account_sync::run::{FIRST_BACKOFF_MS, FOCUS_EVERY_MS, MOST_BACKOFF_MS};
use crate::account_sync::state::Folder;
use crate::account_sync::{
    self as sync, Answered, Choice, Engine, Keep, Local, Names, Plugin, Runner, Status,
    SystemClock, Time,
};
use crate::events::{self, Sink};
use crate::kept_name;
use crate::plugins::{Plugins, SourceInfo};
use crate::settings::{self, Settings};

/// The event the window hears the overview by, whenever it changes.
pub const ACCOUNT_CHANGED: &str = "account_changed";

/// How often the watcher looks at the runner.
pub const WATCH_EVERY: Duration = Duration::from_millis(500);

/// The file beside the account's sync state that holds the id the style
/// sheet's record drew when the state was last used.
const KEYS_FILE: &str = "keys-of";

/// This machine as the engine reads and changes it: the settings store,
/// the user's style sheet, the plugins of the sources cloned here and the
/// harness manifests in the folder under the home.
pub struct HereLocal {
    settings: Arc<settings::Store>,
    plugins: Option<Plugins>,
    home: Option<PathBuf>,
    /// Told of each read of the feed, and whether messages wait.
    feed_read: Arc<FeedRead>,
}

type FeedRead = OnceLock<Box<dyn Fn(bool) + Send + Sync>>;

impl HereLocal {
    pub fn new(settings: Arc<settings::Store>, plugins: Option<Plugins>) -> Self {
        HereLocal {
            settings,
            plugins,
            home: None,
            feed_read: Arc::default(),
        }
    }

    /// Syncs the harness manifests of the machine whose home is `home`.
    pub fn harnesses_in(mut self, home: &Path) -> Self {
        self.home = Some(home.to_path_buf());
        self
    }
}

impl Local for HereLocal {
    fn feed_read(&self, mail: bool) {
        if let Some(told) = self.feed_read.get() {
            told(mail);
        }
    }

    fn registry(&self) -> std::sync::Arc<crate::adapter::Registry> {
        self.settings.registry()
    }
    fn read(&self) -> settings::Stored {
        self.settings.load()
    }

    fn update(
        &self,
        change: &mut dyn FnMut(&Settings, bool) -> Result<Value, String>,
    ) -> Result<Settings, String> {
        self.settings.update(change)
    }

    fn style(&self) -> Result<String, String> {
        Local::style(&*self.settings)
    }

    fn set_style(&self, css: &str) -> Result<(), String> {
        Local::set_style(&*self.settings, css)
    }

    fn plugins(&self) -> Option<Vec<Plugin>> {
        self.plugins
            .as_ref()
            .map(|plugins| installed(&plugins.stored()))
    }

    fn set_plugin(&self, id: &str, on: bool) -> Result<(), String> {
        let plugins = self.plugins.as_ref().ok_or("plugins are not synced here")?;
        let (source, name) = id
            .split_once('/')
            .ok_or_else(|| format!("{id} is not a plugin's id"))?;
        plugins.enable(source, name, on).map(|_| ())
    }

    fn harnesses(&self) -> Option<sync::items::Harnesses> {
        self.home.as_deref().and_then(crate::manifest_sync::read)
    }

    fn set_harness(&self, id: &str, text: Option<&str>, was: Option<&str>) -> Result<(), String> {
        let home = self
            .home
            .as_deref()
            .ok_or("harness manifests are not synced here")?;
        crate::manifest_sync::write(home, id, text, was)
    }
}

/// What the account's sync says of the harness manifests on this machine,
/// for the settings to show. The machines named are labels only: records
/// are not signed per machine, so none is proof of who wrote a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HarnessSync {
    /// The manifests whose account text another machine wrote last, by id,
    /// with the hash of that text and the machine's name where it is known.
    pub from: BTreeMap<String, (String, Option<String>)>,
    /// The harnesses of `offered` a deletion from the account removed
    /// here, by id, with the machine's name where it is known.
    pub removed: BTreeMap<String, Option<String>>,
    /// How many other machines the account has, phones left out.
    pub others: usize,
}

/// The plugins of `sources` that sync, by `<source id>/<name>`: those of
/// sources cloned from a repository. A source that is a folder on the
/// machine is not synced. The repository and ref are named for a source
/// the app's own list does not name, so another machine can be offered it.
pub fn installed(sources: &[SourceInfo]) -> Vec<Plugin> {
    sources
        .iter()
        .filter(|source| source.kind == "git")
        .flat_map(|source| {
            source.plugins.iter().map(move |plugin| Plugin {
                id: format!("{}/{}", source.id, plugin.declared.name),
                on: plugin.enabled,
                location: (!source.known).then(|| source.location.clone()),
                reference: if source.known {
                    None
                } else {
                    source.reference.clone()
                },
            })
        })
        .collect()
}

/// Whether the account's keys are held on this machine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeysHere {
    /// Not known yet: the account has not been asked.
    #[default]
    Unknown,
    /// Held, and the records sync.
    Held,
    /// The account has keys this machine does not hold: it is not set up
    /// on this machine.
    NotHere,
    /// The account has no keys yet.
    None,
    /// The account has no keys and this machine holds a key it held
    /// before: it was reset elsewhere.
    Gone,
}

/// Why the sync waits or stopped, as the window words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// The account could not be reached.
    Offline,
    /// The sign-in ran out or was refused: the user is to sign in again.
    SignInRanOut,
    /// This machine was removed from the account.
    Removed,
    /// The account needs a newer Chord.
    Upgrade,
    /// The account has keys of a newer epoch than this machine holds.
    NewKeys,
    /// This machine does not hold the account's keys.
    KeysNotHeld,
    Other,
}

impl Reason {
    fn of_api(error: &account_api::Error) -> Reason {
        Reason::of(&sync::Error::Api(error.clone()))
    }

    fn of(error: &sync::Error) -> Reason {
        use account_api::Error as Api;
        match error {
            sync::Error::Api(Api::Unreachable(_)) => Reason::Offline,
            sync::Error::Api(
                Api::NotSignedIn | Api::SignedOut | Api::Unauthorized | Api::SignedOutEverywhere,
            ) => Reason::SignInRanOut,
            sync::Error::Removed | sync::Error::Api(Api::DeviceRemoved) => Reason::Removed,
            sync::Error::Api(Api::UpgradeRequired { .. }) => Reason::Upgrade,
            sync::Error::NewKeys(_) => Reason::NewKeys,
            sync::Error::KeysNotHeld | sync::Error::NoFirstKey | sync::Error::Api(Api::NoKeys) => {
                Reason::KeysNotHeld
            }
            _ => Reason::Other,
        }
    }
}

/// Where the sync stands.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SyncView {
    /// Not running: signed out, or the keys are not held here.
    Off,
    /// The first pass has not ended.
    Starting,
    /// The account's records differ from this machine's, and nothing syncs
    /// until the user chooses: one choice for `kinds`, a keep per clash.
    Choosing {
        kinds: Vec<String>,
        clashes: Vec<ClashView>,
    },
    Running,
    /// A pass failed, and the next is tried at `until`, in milliseconds.
    Waiting {
        until: u64,
        reason: Reason,
        error: String,
    },
    /// The sync stopped for good, with why, none when it was asked to.
    Stopped {
        reason: Option<Reason>,
        error: Option<String>,
    },
}

/// A name both sides hold with different content.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClashView {
    pub kind: String,
    pub id: String,
    pub name: String,
    /// This machine's copy, its fields as the record holds them.
    pub here: Map<String, Value>,
    /// The account's copy.
    pub account: Map<String, Value>,
}

/// A change from another machine that waits for the user's approval.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingView {
    pub kind: String,
    pub id: String,
    pub name: Option<String>,
    /// The device whose change it is.
    pub from: Option<String>,
    /// That device's name, when the machines were listed.
    pub from_label: Option<String>,
    /// When the change was made, in milliseconds.
    pub at: Option<u64>,
    /// What arrived, none when the thing was removed. For plugins, the set
    /// turned on.
    pub incoming: Option<Map<String, Value>>,
    /// What this machine holds, none when it holds nothing of the name.
    pub here: Option<Map<String, Value>>,
    pub changed: Vec<String>,
    /// What approving or declining names.
    pub digest: String,
}

/// A name made here and on another machine apart, merged by field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetView {
    pub kind: String,
    pub id: String,
    pub name: String,
}

/// A thing kept on this machine whose record is gone from the account
/// without a deletion this machine acts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptView {
    pub kind: String,
    pub id: String,
    pub name: String,
    /// When the record was found gone, in milliseconds since the Unix
    /// epoch.
    pub at: u64,
}

/// A plugin on elsewhere and not installed here, offered to install by
/// hand: from `location` at `reference` when the account names a place
/// this machine trusts, otherwise by id alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferedPlugin {
    pub id: String,
    pub location: Option<String>,
    pub reference: Option<String>,
}

/// One project known to the account's sync state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedProjectView {
    pub id: String,
    pub identity: crate::project::ProjectIdentity,
    pub display: String,
    pub name: String,
    pub sync: bool,
    pub never: Vec<String>,
}

/// The machine's sync switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Switches {
    pub look: bool,
    pub agents_and_preferences: bool,
    pub sessions: bool,
}

impl Default for Switches {
    fn default() -> Self {
        Switches {
            look: true,
            agents_and_preferences: true,
            sessions: true,
        }
    }
}

/// The account on this machine, as the window shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// Higher in every overview emitted or answered than in any before it
    /// in the run.
    pub seq: u64,
    /// Whether the keychain has been read. Until it has, the overview
    /// says nothing of the account.
    pub loaded: bool,
    /// The machine has no keychain Chord can use, so it cannot sign in.
    pub no_keychain: bool,
    /// The keychain could not be read the last time it was asked, so
    /// whether the machine is in an account is not known.
    pub unreadable: bool,
    /// Whether the machine is in an account, whether or not its sign-in
    /// still holds.
    pub signed_in: bool,
    /// A phone wants notifications and the service offers them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub notifications_enabled: bool,
    /// A sign-in waits for the browser.
    pub signing_in: bool,
    pub login: Option<String>,
    /// The user's display name, when the issuer gives one.
    pub name: Option<String>,
    pub picture: Option<String>,
    /// The name this machine's copies are given when both are kept on
    /// joining: its name in the account, or the operating system's.
    pub machine_name: String,
    pub keys: KeysHere,
    /// Why settling the account's keys last failed; none once it succeeds
    /// or when it was not tried.
    pub keys_error: Option<Reason>,
    /// The machine is in an account whose sign-in ran out or was refused.
    pub sign_in_ran_out: bool,
    pub sync: SyncView,
    /// When the account's changes were last read, in milliseconds, since
    /// the app started.
    pub last_synced: Option<u64>,
    /// The kinds the account holds in a form only a newer Chord writes.
    pub newer_kinds: Vec<String>,
    /// The style sheet is over the most that syncs, and stays here.
    pub style_too_large: bool,
    /// The epoch of keys the account has that this machine has not taken
    /// up yet; nothing syncs until it has.
    pub new_keys_wanted: Option<u32>,
    /// This machine made the account key it holds, and the user has not
    /// kept it yet.
    pub key_unshown: bool,
    /// The pairing this machine started to join with.
    pub joining: Option<JoiningView>,
    /// While too many pairings started here did not join, when one may be
    /// started again, in seconds since the Unix epoch.
    pub pairing_blocked_until: Option<u64>,
    /// Machines asking to join, waiting for an answer here.
    pub requests: Vec<RequestView>,
    /// The answers given here to machines asking to join, until dismissed.
    pub answers: Vec<AnswerView>,
    /// The phone this machine adds to the account, and how adding the last
    /// one ended until dismissed.
    pub phone: Option<PhoneView>,
    pub waiting: Vec<WaitingView>,
    pub met: Vec<MetView>,
    /// Things kept here whose records are gone from the account.
    pub kept: Vec<KeptView>,
    pub offered_plugins: Vec<OfferedPlugin>,
    pub projects: Vec<SyncedProjectView>,
    /// The sessions of the user's other machines in projects that sync.
    pub elsewhere: Vec<elsewhere::ElsewhereView>,
    /// This machine's sessions that went on on another machine.
    pub moved_away: Vec<afterwards::MovedAwayView>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moving: Vec<String>,
    /// The account's Sessions storage usage, once read.
    pub storage: Option<snapshots::StorageView>,
    pub switches: Switches,
    /// The account was signed out everywhere, and who did it, while the
    /// machine has not signed in since.
    pub signed_out_everywhere: Option<EverywhereBy>,
    /// The address the account's own pages are at, its terms and privacy
    /// page among them.
    pub pages: String,
    /// How many times in this run the machines were listed again for a
    /// machine registered, renamed or removed on the account's feed: the
    /// window reads its machines again when it moves.
    pub machines_read: u64,
}

/// Where the account was signed out everywhere from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EverywhereBy {
    ThisMachine,
    AnotherMachine,
}

impl Overview {
    fn signed_out(signing_in: bool) -> Self {
        Overview {
            seq: 0,
            loaded: true,
            no_keychain: false,
            unreadable: false,
            signed_in: false,
            notifications_enabled: false,
            signing_in,
            login: None,
            name: None,
            picture: None,
            machine_name: String::new(),
            keys: KeysHere::Unknown,
            keys_error: None,
            sign_in_ran_out: false,
            sync: SyncView::Off,
            last_synced: None,
            newer_kinds: Vec::new(),
            style_too_large: false,
            new_keys_wanted: None,
            key_unshown: false,
            joining: None,
            pairing_blocked_until: None,
            requests: Vec::new(),
            answers: Vec::new(),
            phone: None,
            waiting: Vec::new(),
            met: Vec::new(),
            kept: Vec::new(),
            offered_plugins: Vec::new(),
            projects: Vec::new(),
            elsewhere: Vec::new(),
            moved_away: Vec::new(),
            moving: Vec::new(),
            storage: None,
            switches: Switches::default(),
            signed_out_everywhere: None,
            pages: signin::configured_issuer(),
            machines_read: 0,
        }
    }
}

/// The answer to approving a change that waits.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approved {
    /// Whether the change was laid. It was not when it no longer waited.
    pub applied: bool,
    pub overview: Overview,
}

/// One of the account's machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineView {
    pub id: String,
    /// Its name, none when its label does not open.
    pub label: Option<String>,
    /// `macos`, `linux`, `windows`, `android`, `ios` or `unknown`.
    pub platform: String,
    pub version: String,
    /// When it was registered and last seen, in seconds.
    pub registered: u64,
    pub last_seen: u64,
    /// Whether it is this machine.
    pub current: bool,
    /// The device that added it, for a phone.
    pub added_by: Option<String>,
}

/// What removing a machine came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineRemoved {
    /// The machines still on the account.
    pub machines: Vec<MachineView>,
    /// Whether the removal is signed, so that the other machines can check
    /// it themselves.
    pub signed: bool,
}

/// How a sign-out went.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum SignOut {
    /// Signed out: the account's records are gone from this machine.
    #[serde(rename_all = "camelCase")]
    SignedOut {
        /// The account removed this machine.
        removed: bool,
        /// The issuer took the sign-in back.
        revoked: bool,
    },
    /// Refused, with nothing changed: the account key may exist only on
    /// this machine, as it has not been shown to the user yet.
    KeyNotKept,
}

/// A part of what syncs, which one switch turns on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncPart {
    Look,
    AgentsAndPreferences,
    Sessions,
}

impl From<SyncPart> for Part {
    fn from(part: SyncPart) -> Part {
        match part {
            SyncPart::Look => Part::Look,
            SyncPart::AgentsAndPreferences => Part::AgentsAndPreferences,
            SyncPart::Sessions => Part::Sessions,
        }
    }
}

/// Which side wins for the single records when joining.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Account,
    ThisMachine,
}

/// Which copy of a clash is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeepSide {
    Both,
    Account,
    ThisMachine,
}

/// What the user keeps of one clash.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub kind: String,
    pub id: String,
    pub keep: KeepSide,
    /// The account's copy as the dialog showed it, which keeping both or
    /// the account's approves. Without it, the account's copy of a kind
    /// that waits for approval waits.
    #[serde(default)]
    pub account: Option<Map<String, Value>>,
}

/// Weak handle for forwarding filesystem-watcher events to the account
/// service without holding it alive.
#[derive(Clone)]
pub(crate) struct TreeWatcher(Weak<Inner>);

impl TreeWatcher {
    pub(crate) fn tree_moved(&self, root: &Path) {
        if let Some(inner) = self.0.upgrade() {
            AccountHere { inner }.tree_moved(root);
        }
    }
}

/// The account on this machine. Clones are the same service.
#[derive(Clone)]
pub struct AccountHere {
    inner: Arc<Inner>,
}

impl AccountHere {
    pub(crate) fn tree_watcher(&self) -> TreeWatcher {
        TreeWatcher(Arc::downgrade(&self.inner))
    }
}

struct Inner {
    notifications: OnceLock<std::sync::Weak<crate::notifications::Host>>,
    home: PathBuf,
    sink: Arc<dyn Sink>,
    settings: Arc<settings::Store>,
    local: Arc<HereLocal>,
    time: Arc<dyn Time>,
    wiring: OnceLock<Wiring>,
    slot: Mutex<Slot>,
    poked: Condvar,
    /// Held by launching, signing in and signing out for what they do
    /// after the browser.
    life: Mutex<()>,
    /// The number the last overview built to emit or answer carried.
    /// Taken before the slot, never while it is held.
    seq: Mutex<u64>,
    /// Told of each conversation seen to go on on another machine, so that
    /// what its sessions here wait on the user for is withdrawn.
    went_elsewhere: OnceLock<WentElsewhere>,
    feed_read: Arc<FeedRead>,
    /// Where the copies read here are laid out, when not in the system's
    /// temporary folder.
    copies_in: OnceLock<PathBuf>,
    moves: holding::Moves,
    /// The messages of other devices, which go along with their sessions.
    taken: OnceLock<Arc<crate::taken::Taken>>,
    last_recovery: Mutex<Option<u64>>,
    /// The homes of sessions under an earlier device id of this machine are
    /// being written as this one's.
    taking_up: std::sync::atomic::AtomicBool,
}

/// What is told of a conversation that went on on another machine.
type WentElsewhere = Box<dyn Fn(&str) + Send + Sync>;

/// The keychain and the network, set once.
#[derive(Clone)]
struct Wiring {
    store: AccountStore,
    client: Client,
    http: Arc<dyn Http>,
}

impl Wiring {
    /// A client of the account's API. Under test it pauses for nothing
    /// between attempts, since what it calls is a fake that answers at
    /// once or never.
    fn api(&self) -> Result<Api, String> {
        let api = Api::of_sign_in(Arc::new(self.client.clone()), self.http.clone())
            .map_err(|error| error.to_string())?;
        #[cfg(test)]
        let api = api.pausing_for_nothing();
        Ok(api)
    }
}

/// The account the machine is in, as last read from the keychain.
#[derive(Debug, Clone)]
struct Seen {
    account: Id,
    profile: Profile,
    /// It holds tokens.
    tokens: bool,
    key_unshown: bool,
    /// When a pairing may be started again, as of the read.
    pairing_blocked_until: Option<u64>,
}

/// When settling the account's keys is tried again.
#[derive(Debug, Clone, Copy)]
struct Retry {
    at: u64,
    backoff: u64,
}

/// Why settling the account's keys failed, and what it said.
struct Failed {
    reason: Reason,
    text: String,
}

impl From<String> for Failed {
    fn from(text: String) -> Self {
        Failed {
            reason: Reason::Other,
            text,
        }
    }
}

#[derive(Default)]
struct Slot {
    /// The keychain was read.
    loaded: bool,
    /// The keychain could not be opened.
    no_keychain: bool,
    /// The keychain could not be read the last time it was asked.
    unreadable: bool,
    /// Moves when a sign-out or sign-in sets the slot back, so what was
    /// read before cannot be laid over it.
    generation: u64,
    seen: Option<Seen>,
    engine: Option<Arc<Engine>>,
    runner: Option<Arc<Runner>>,
    /// Why the last runner stopped for good, until another starts.
    ended: Option<sync::Error>,
    keys: KeysHere,
    /// Why settling the keys last failed.
    keys_error: Option<Reason>,
    /// When settling the keys is next tried on its own.
    keys_retry: Option<Retry>,
    /// When settling the keys was last tried.
    tried_at: Option<u64>,
    /// Settling the keys is being tried again.
    settling: bool,
    /// The epoch the runner waits for that the keyring lacks.
    keys_wanted: Option<u32>,
    /// The epoch the account's keys were asked for, while the ask is under
    /// way or ended with them.
    asked: Option<u32>,
    /// The runner's passes when an ask last ended without the keys; the
    /// next is made after a later pass.
    asked_after: Option<u64>,
    signing_in: Option<Cancel>,
    /// Machines' names by device id, from the last listing.
    labels: HashMap<Id, String>,
    /// This machine's name in the account, from the last listing.
    this_label: Option<String>,
    /// When the machines were last listed and when each was last seen.
    machines: elsewhere::Machines,
    /// Whether the account holds this machine's running version.
    version: version::Version,
    /// The sessions the window holds, and when they are written.
    held: elsewhere::Held,
    /// Work-snapshot scheduling and upload state per checkout.
    snapshots: snapshots::Snapshots,
    conversations_working: bool,
    conversation_rows: Option<Vec<SessionRow>>,
    conversation_ending: Vec<SessionRow>,
    /// The account's Sessions storage usage, once read.
    storage: Option<snapshots::StorageView>,
    /// The answers given in this run that can be taken back, by digest.
    answered: HashMap<String, Answered>,
    /// Look again at once.
    poked: bool,
    /// The runner's status and passes when last looked at.
    looked: Option<(Status, u64)>,
    emitted: Option<Overview>,
    watching: bool,
    /// The account's keys, when it has keys this machine does not hold.
    not_held: Option<Box<AccountKeys>>,
    pairs: setup::Pairs,
    /// The phone this machine adds.
    phone: phones::Adding,
    /// The devices that are phones, from the last listing.
    phones: HashSet<Id>,
    phones_listed: bool,
    /// This machine signed every machine out in this run.
    everywhere_here: bool,
    /// A sign-in made to delete the account.
    fresh: Option<leaving::Fresh>,
    /// Runs whose claim of the home could not be read, by token, with
    /// what they laid and placed, as the state folder holds them.
    waits: continuing::Waits,
    /// What placing each session's conversation here costs, by token, as
    /// read once its conversation came.
    costs: continuing::Costs,
    /// This machine's sessions that went on elsewhere, as acted on.
    moves: afterwards::Moves,
    /// The last copies of other machines' sessions the window reads.
    copies: Vec<copies::Held>,
    /// Which page of the window may read copies, counted up as each goes.
    copies_page: u64,
    /// Chord ends, so no copy is read any more.
    copies_over: bool,
}

impl Slot {
    /// A replacement engine owns a fresh conversation worker slot. Pending
    /// rows stay available when sync resumes on the same account.
    fn set_engine(&mut self, engine: Option<Arc<Engine>>) {
        self.engine = engine;
        self.machines.devices = 0;
        self.conversations_working = false;
        self.moves.engine_changed();
    }
}

/// Where the machine stands with the account, as the keychain says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The keychain has not been read yet.
    Unread,
    /// The machine has no keychain Chord can use.
    NoKeychain,
    /// The keychain could not be read, so whether the machine is signed
    /// in is not known.
    Unreadable,
    SignedOut,
    SignedIn,
}

impl AccountHere {
    /// The service over the settings store and plugins of `home`, telling
    /// `sink` of the overview. Nothing is read until [`launch`](Self::launch).
    pub fn new(
        home: &Path,
        settings: Arc<settings::Store>,
        plugins: Option<Plugins>,
        sink: Arc<dyn Sink>,
    ) -> Self {
        Self::with_time(home, settings, plugins, sink, Arc::new(SystemClock))
    }

    pub(crate) fn with_time(
        home: &Path,
        settings: Arc<settings::Store>,
        plugins: Option<Plugins>,
        sink: Arc<dyn Sink>,
        time: Arc<dyn Time>,
    ) -> Self {
        let local = HereLocal::new(settings.clone(), plugins).harnesses_in(home);
        AccountHere {
            inner: Arc::new(Inner {
                notifications: Default::default(),
                home: home.to_path_buf(),
                sink,
                feed_read: Arc::clone(&local.feed_read),
                local: Arc::new(local),
                settings,
                time,
                wiring: OnceLock::new(),
                slot: Mutex::new(Slot::default()),
                poked: Condvar::new(),
                life: Mutex::new(()),
                seq: Mutex::new(0),
                went_elsewhere: OnceLock::new(),
                taken: OnceLock::new(),
                copies_in: OnceLock::new(),
                moves: Default::default(),
                last_recovery: Default::default(),
                taking_up: Default::default(),
            }),
        }
    }

    /// Tells `told` of each conversation seen to go on on another machine,
    /// once a move, as its requests here are let go. Set once.
    pub fn on_went_elsewhere(&self, told: impl Fn(&str) + Send + Sync + 'static) {
        let _ = self.inner.went_elsewhere.set(Box::new(told));
    }

    /// Has the messages kept in `taken` go along with a session that moves
    /// from here. Set once.
    pub(crate) fn moves_messages_of(&self, taken: &Arc<crate::taken::Taken>) {
        let _ = self.inner.taken.set(Arc::clone(taken));
    }

    /// Tells `told` of each read of the account's feed, and whether it said
    /// that messages wait for this machine. Set once.
    pub(crate) fn on_feed_read(&self, told: impl Fn(bool) + Send + Sync + 'static) {
        let _ = self.inner.feed_read.set(Box::new(told));
    }

    /// Uses `store` and the issuer at `issuer` over `http`, in place of
    /// the system's keychain and the network.
    #[cfg(test)]
    pub(crate) fn connect(
        &self,
        store: AccountStore,
        http: Arc<dyn Http>,
        issuer: &str,
    ) -> Result<(), String> {
        let client =
            Client::new(issuer, http.clone(), store.clone()).map_err(|error| error.to_string())?;
        self.inner
            .wiring
            .set(Wiring {
                store,
                client,
                http,
            })
            .map_err(|_| "the account is connected already".to_string())
    }

    /// Reads the account the machine is in and starts syncing when it
    /// holds the keys, on a thread of its own, and starts watching. Returns
    /// at once.
    pub fn launch(&self) {
        let inner = self.inner.clone();
        let spawned = thread::Builder::new()
            .name("account-launch".into())
            .spawn(move || {
                inner.sweep_copies();
                let wired = inner.wiring().map(|_| ());
                if let Err(error) = &wired {
                    eprintln!("account: {error}");
                    let mut slot = inner.slot();
                    slot.no_keychain = true;
                    slot.loaded = true;
                }
                inner.watch();
                if wired.is_ok() {
                    if let Err(error) = inner.resume() {
                        eprintln!("account: {error}");
                    }
                    inner.slot().loaded = true;
                }
                inner.poke();
            });
        if let Err(error) = spawned {
            eprintln!("account: could not start: {error}");
        }
    }

    /// The sign-in client of the account on this machine, which reads its
    /// tokens and the API, for whatever else talks to the account as this
    /// machine.
    pub fn sign_in_client(&self) -> Result<Client, String> {
        Ok(self.inner.wiring()?.client.clone())
    }

    /// The account on this machine as it is now.
    pub fn overview(&self) -> Overview {
        self.inner.overview()
    }

    pub fn signed_in_id(&self) -> Option<Id> {
        let slot = self.inner.slot();
        let seen = slot.seen.as_ref()?;
        let store = &self.inner.wiring.get()?.store;
        (seen.tokens && !store.without_tokens(&seen.account)).then_some(seen.account)
    }

    /// The account allowed to host, excluding a revoked sign-in still shown in Settings.
    pub fn hosting_id(&self) -> Option<Id> {
        let (id, runner, ended) = {
            let slot = self.inner.slot();
            if slot.everywhere_here {
                return None;
            }
            (
                slot.seen.as_ref()?.account,
                slot.runner.clone(),
                slot.ended.clone(),
            )
        };
        let stopped = ended.or_else(|| {
            runner.and_then(|r| match r.status() {
                Status::Stopped(error) => error,
                _ => None,
            })
        });
        (!matches!(
            stopped,
            Some(sync::Error::Api(account_api::Error::SignedOutEverywhere))
        ))
        .then_some(id)
    }

    /// Where the machine stands with the account, as last read from the
    /// keychain. Asks nothing of the network.
    pub fn standing(&self) -> Standing {
        let slot = self.inner.slot();
        if !slot.loaded {
            Standing::Unread
        } else if slot.no_keychain {
            Standing::NoKeychain
        } else if slot.seen.is_some() {
            Standing::SignedIn
        } else if slot.unreadable {
            Standing::Unreadable
        } else {
            Standing::SignedOut
        }
    }

    /// Signs the machine in, handing `open` the link to open in the user's
    /// browser, and waits for the browser until the link expires or
    /// [`cancel_sign_in`](Self::cancel_sign_in). A machine that is signed in
    /// already, and did not say so because the user had refused the app the
    /// keychain, goes on with that sign-in. Otherwise asks the account for
    /// its keys and, when the machine holds them, registers it again and
    /// starts syncing. A sign-in cancelled answers the overview as it is.
    pub fn sign_in(&self, open: impl FnOnce(&str)) -> Result<Overview, String> {
        self.inner.sign_in(open)
    }

    /// Ends the wait of a sign-in under way.
    pub fn cancel_sign_in(&self) {
        if let Some(cancel) = &self.inner.slot().signing_in {
            cancel.cancel();
        }
    }

    /// Signs the machine out, stopping the sync first. Refused with
    /// nothing changed while the account key may exist only here.
    pub fn sign_out(&self) -> Result<SignOut, String> {
        self.inner.sign_out()
    }

    /// The account's machines.
    pub fn machines(&self) -> Result<Vec<MachineView>, String> {
        self.inner.machines()
    }

    /// Removes another machine from the account, and lists them again.
    /// This machine is refused: it leaves by signing out.
    pub fn remove_machine(&self, id: &str) -> Result<MachineRemoved, String> {
        self.inner.ask_keychain_again();
        let device: Id = id
            .parse()
            .map_err(|_| format!("{id} is not a machine's id"))?;
        let wiring = self.inner.wiring()?;
        if wiring.client.device().ok() == Some(device) {
            return Err(account_devices::Error::ThisMachine.to_string());
        }
        let signed =
            account_devices::remove(&wiring.client, &device).map_err(|error| error.to_string())?;
        Ok(MachineRemoved {
            machines: self.inner.machines()?,
            signed,
        })
    }

    /// Gives a machine of the account a new name, this machine where
    /// `id` is none, which every machine of the account reads, and lists
    /// the machines again. The name is taken without the space around it;
    /// one that is empty, longer than a label holds or has a control
    /// character in it is refused with nothing sent, as is an id that is
    /// not a machine's. A name the account took whose listing after fails
    /// answers none: the machine is known here by the new name and the
    /// machines are listed again later.
    pub fn rename_machine(
        &self,
        id: Option<&str>,
        name: &str,
    ) -> Result<Option<Vec<MachineView>>, String> {
        let name = name.trim();
        if let Some(why) = name_refused(name) {
            return Err(why.to_string());
        }
        let device: Option<Id> = id
            .map(|id| {
                id.parse()
                    .map_err(|_| format!("{id} is not a machine's id"))
            })
            .transpose()?;
        self.inner.ask_keychain_again();
        let wiring = self.inner.wiring()?;
        let kept =
            account_devices::rename(&wiring.client, device.as_ref(), name).map_err(|error| {
                match error {
                    account_devices::Error::Api(account_api::Error::NotFound) => {
                        "that machine is no longer in the account".to_string()
                    }
                    error => error.to_string(),
                }
            })?;
        match self.inner.machines() {
            Ok(machines) => Ok(Some(machines)),
            Err(_) => {
                self.inner.renamed_unlisted(device, &kept);
                Ok(None)
            }
        }
    }

    /// Turns a part of what syncs on or off.
    pub fn switch(&self, part: SyncPart, on: bool) -> Result<Overview, String> {
        // With Sessions off the account can no longer be asked who has a
        // session that is moving.
        let _moves = if matches!(part, SyncPart::Sessions) && !on {
            let (guard, settled) = self.inner.settle_moves()?;
            settled.map_err(|why| {
                format!("A session is moving to another machine, and the move could not be taken back: {why}")
            })?;
            Some(guard)
        } else {
            None
        };
        self.inner
            .with_engine(|engine, now| engine.switch(part.into(), on, now).map(|_| ()))
    }

    /// Turns syncing on or off for the project identified by `identity`.
    pub fn set_project_sync(
        &self,
        identity: &crate::project::ProjectIdentity,
        name: &str,
        on: bool,
    ) -> Result<Overview, String> {
        self.inner
            .with_engine(|engine, now| engine.set_project_sync(identity, name, on, now).map(|_| ()))
    }

    /// Answers the joining choice: `side` for the single records, and
    /// what to keep of each clash, both kept for one not named.
    pub fn choose(&self, side: Side, kept: &[Kept]) -> Result<Overview, String> {
        let machine = self.inner.machine_name();
        let mut names = Names::new(&machine);
        for kept in kept {
            let keep = match kept.keep {
                KeepSide::Both => Keep::Both,
                KeepSide::Account => Keep::Account,
                KeepSide::ThisMachine => Keep::ThisMachine,
            };
            names = names.with(&kept.kind, &kept.id, keep);
            if let Some(account) = &kept.account {
                names = names.shown(&kept.kind, &kept.id, account.clone());
            }
        }
        let choice = match side {
            Side::Account => Choice::Account,
            Side::ThisMachine => Choice::ThisMachine,
        };
        self.inner
            .with_engine(|engine, now| engine.choose(choice, &names, now))
    }

    /// Lays a change that waits over this machine. One that no longer
    /// waits is not applied, and answers the overview as it is.
    pub fn approve(&self, kind: &str, id: &str, digest: &str) -> Result<Approved, String> {
        let mut applied = false;
        let overview =
            self.inner
                .with_engine(|engine, now| match engine.approve(kind, id, digest, now) {
                    Ok(answered) => {
                        applied = true;
                        self.inner.keep_answer(answered);
                        Ok(())
                    }
                    Err(sync::Error::NotWaiting) => Ok(()),
                    Err(error) => Err(error),
                })?;
        Ok(Approved { applied, overview })
    }

    /// Keeps this machine's own in place of a change that waits. One that
    /// no longer waits answers the overview as it is.
    pub fn decline(&self, kind: &str, id: &str, digest: &str) -> Result<Overview, String> {
        self.inner
            .with_engine(|engine, _| match engine.decline(kind, id, digest) {
                Ok(answered) => {
                    self.inner.keep_answer(answered);
                    Ok(())
                }
                Err(sync::Error::NotWaiting) => Ok(()),
                Err(error) => Err(error),
            })
    }

    /// Takes back an approval or decline given in this run, so the change
    /// waits again under `digest`; after an approval, this machine holds
    /// what it held before. Refused when the answer is not known here or
    /// anything moved since; an answer refused for anything else can be
    /// taken back again.
    pub fn reopen(&self, kind: &str, id: &str, digest: &str) -> Result<Overview, String> {
        let answered = self
            .inner
            .slot()
            .answered
            .remove(digest)
            .filter(|answered| answered.kind() == kind && answered.id() == id)
            .ok_or("that answer is not known here")?;
        self.inner.with_engine(|engine, now| {
            let reopened = engine.reopen(&answered, now);
            if matches!(&reopened, Err(error) if *error != sync::Error::NotAnswered) {
                self.inner.keep_answer(answered.clone());
            }
            reopened
        })
    }

    /// Forgets a name made apart once the user was told.
    pub fn dismiss_met(&self, kind: &str, id: &str) -> Result<Overview, String> {
        self.inner
            .with_engine(|engine, _| engine.dismiss_met(kind, id))
    }

    /// Removes a thing kept here over a record gone from the account from
    /// this machine too.
    pub fn remove_kept(&self, kind: &str, id: &str) -> Result<Overview, String> {
        self.inner
            .with_engine(|engine, now| engine.remove_kept(kind, id, now))
    }

    /// Writes a thing kept here over a record gone from the account back
    /// to the account.
    pub fn write_back(&self, kind: &str, id: &str) -> Result<Overview, String> {
        self.inner
            .with_engine(|engine, now| engine.write_back(kind, id, now))
    }

    /// The plugins changed on this machine.
    pub fn changed(&self) {
        if let Some(runner) = self.inner.runner() {
            runner.changed();
        }
    }

    /// What the sync says of the harness manifests here, where it runs
    /// and syncs agents and preferences; `offered` are the ids of the
    /// harnesses this core offers from a manifest.
    pub fn harness_sync(&self, offered: &[String]) -> Option<HarnessSync> {
        let (engine, labels, phones) = {
            let slot = self.inner.slot();
            (
                slot.engine.clone()?,
                slot.labels.clone(),
                slot.phones.clone(),
            )
        };
        self.inner.runner()?;
        if !engine.switched_on(Part::AgentsAndPreferences).ok()? {
            return None;
        }
        let this = engine.this_device().ok()?;
        // A machine's label is any text the machine chose, so a hidden
        // character in it is shown as its code, as in the file's text.
        let label = |device: &Id| {
            labels
                .get(device)
                .map(|label| crate::manifest::escaped(label))
        };
        let from = engine
            .harnesses_from_elsewhere()
            .ok()?
            .into_iter()
            .map(|(id, (text, device))| {
                (id, (crate::manifest::hash(text.as_bytes()), label(&device)))
            })
            .collect();
        let removed_records = engine.harnesses_removed();
        let mut removed = BTreeMap::new();
        for id in offered {
            let Ok(Some(record)) = engine.record_id(sync::kinds::HARNESS.kind, id) else {
                continue;
            };
            if let Some(device) = removed_records.get(&record) {
                removed.insert(id.clone(), label(device));
            }
        }
        Some(HarnessSync {
            from,
            removed,
            others: labels
                .keys()
                .filter(|device| **device != this && !phones.contains(device))
                .count(),
        })
    }

    /// The app's window gained focus.
    pub fn focused(&self) {
        if let Some(wiring) = self.inner.wiring.get() {
            wiring.store.awake();
        }
        if let Some(runner) = self.inner.runner() {
            runner.focused(self.inner.time.now());
        }
        self.inner.retry_keys(true);
    }

    /// The system is going to sleep: no refresh starts and the runner runs
    /// no pass until [`woke`](Self::woke). Waits up to `within` for a
    /// refresh under way to save, and answers whether nothing was left
    /// holding the store. The sleep may go on either way. Before the store
    /// is first reached there is nothing under way, and nothing is done.
    pub fn sleeping(&self, within: Duration) -> bool {
        snapshots::finish_with_snapshots(&self.inner, within, true, true)
    }

    /// The system woke fully, with a user at it: refreshes may start again
    /// and the runner looks at what is due.
    pub fn woke(&self) {
        if let Some(wiring) = self.inner.wiring.get() {
            wiring.store.awake();
        }
        if let Some(runner) = self.inner.runner() {
            runner.wake();
        }
        self.inner.resume_snapshots_on_wake();
    }

    /// The app is ending: a code shown for a phone is cancelled, and pending
    /// work snapshots and any refresh under way are given what is left of
    /// `within` to finish. Answers whether they did.
    pub fn ending(&self, within: Duration) -> bool {
        let started = Instant::now();
        self.inner.slot().copies_over = true;
        self.last_copies_done();
        // Before the store stops refreshes, which the cancel may need.
        self.inner
            .leave_phone(phones::PHONE_CANCEL_WAIT.min(within / 4));
        let left = within.saturating_sub(started.elapsed());
        snapshots::finish_with_snapshots(&self.inner, left, false, false)
    }

    #[cfg(test)]
    fn inner(&self) -> &Arc<Inner> {
        &self.inner
    }
}

impl Inner {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn life(&self) -> MutexGuard<'_, ()> {
        self.life
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn poke(&self) {
        self.slot().poked = true;
        self.poked.notify_all();
    }

    fn runner(&self) -> Option<Arc<Runner>> {
        self.slot().runner.clone()
    }

    /// The keychain and the network, the system's unless connected first.
    fn wiring(&self) -> Result<&Wiring, String> {
        if let Some(wiring) = self.wiring.get() {
            return Ok(wiring);
        }
        let home = crate::api::home_directory().ok_or_else(|| {
            crate::account_store::Error::Lock("there is no home directory".into()).to_string()
        })?;
        let store =
            AccountStore::system(&crate::home::dir(&home)).map_err(|error| error.to_string())?;
        let http: Arc<dyn Http> = Arc::new(account_api::Ureq::new());
        let client = Client::new(&signin::configured_issuer(), http.clone(), store.clone())
            .map_err(|error| error.to_string())?;
        let _ = self.wiring.set(Wiring {
            store,
            client,
            http,
        });
        self.slot().no_keychain = false;
        self.wiring
            .get()
            .ok_or_else(|| "the account is not connected".to_string())
    }

    /// Reads the account the machine is in again.
    fn read(&self) -> Result<Option<Account>, String> {
        let loaded = self.wiring()?.store.load();
        let mut slot = self.slot();
        slot.unreadable = loaded.is_err();
        let record = loaded.map_err(|error| error.to_string())?;
        slot.seen = record.as_ref().map(|record| seen(record, self.time.now()));
        slot.loaded = true;
        Ok(record)
    }

    /// Reads the account the machine is in again, and keeps what was read
    /// only while the slot is still of `generation`.
    fn read_at(&self, generation: u64) {
        let Ok(wiring) = self.wiring() else {
            return;
        };
        let Ok(record) = wiring.store.load() else {
            return;
        };
        let mut slot = self.slot();
        if slot.generation == generation {
            slot.seen = record.as_ref().map(|record| seen(record, self.time.now()));
        }
    }

    fn resume(&self) -> Result<(), String> {
        let _life = self.life();
        self.resume_held()
    }

    /// Starts syncing when the machine holds what it needs and nothing
    /// syncs yet, asking the account for its keys and registering the
    /// machine again first when the keychain alone does not say. The
    /// caller holds the life lock.
    fn resume_held(&self) -> Result<(), String> {
        if self.slot().runner.is_some() {
            return Ok(());
        }
        let Some(record) = self.read()? else {
            return Ok(());
        };
        if record.tokens().is_none() {
            return Ok(());
        }
        let registered = self.wiring()?.client.device().ok() == record.device().copied()
            && !record.device_pending();
        if holds_keys(&record) && registered {
            return self.start();
        }
        self.settle_keys()
    }

    /// Asks the account for its keys, and registers the machine and starts
    /// syncing when it holds them. A failure is kept for the overview, and
    /// settling is tried again after a wait.
    fn settle_keys(&self) -> Result<(), String> {
        let settled = self.try_settle_keys();
        let now = self.time.now();
        {
            let mut slot = self.slot();
            slot.tried_at = Some(now);
            match &settled {
                Ok(()) => {
                    slot.keys_error = None;
                    slot.keys_retry = None;
                }
                Err(failed) => {
                    slot.keys_error = Some(failed.reason);
                    slot.keys_retry = matches!(failed.reason, Reason::Offline | Reason::Other)
                        .then(|| {
                            let backoff = slot.keys_retry.map_or(FIRST_BACKOFF_MS, |retry| {
                                retry.backoff.saturating_mul(2).min(MOST_BACKOFF_MS)
                            });
                            Retry {
                                at: now.saturating_add(backoff),
                                backoff,
                            }
                        });
                }
            }
        }
        self.poke();
        settled.map_err(|failed| failed.text)
    }

    fn try_settle_keys(&self) -> Result<(), Failed> {
        let wiring = self.wiring()?;
        let account = self
            .slot()
            .seen
            .as_ref()
            .map(|seen| seen.account)
            .ok_or("this machine is not signed in".to_string())?;
        let api = wiring.api()?;
        let failed = |error: account_keys::Error| Failed {
            reason: match &error {
                account_keys::Error::Api(error) => Reason::of_api(error),
                _ => Reason::Other,
            },
            text: error.to_string(),
        };
        let mut keys = account_keys::ask(&api, &wiring.store, &account).map_err(failed)?;
        if keys == Keys::None {
            let id = wiring.client.device().map_err(|error| error.to_string())?;
            let name = self.machine_name();
            let device = account_keys::ThisDevice {
                id,
                name: &name,
                platform: account_keys::this_platform(),
            };
            keys = account_keys::set_up(&api, &wiring.store, &account, &device).map_err(failed)?;
            self.read()?;
        }
        self.keep_not_held(&keys);
        let here = match &keys {
            Keys::Held | Keys::Made => KeysHere::Held,
            Keys::NotHeld(_) => KeysHere::NotHere,
            Keys::None => KeysHere::None,
            Keys::Gone => KeysHere::Gone,
        };
        {
            // The keys were read, so no error from an earlier try stands
            // beside what they are.
            let mut slot = self.slot();
            slot.keys = here;
            slot.keys_error = None;
        }
        self.poke();
        if here != KeysHere::Held {
            return Ok(());
        }
        account_devices::register_again(
            &wiring.client,
            &keys,
            &self.machine_name(),
            account_keys::this_platform(),
        )
        .map_err(|error| Failed {
            reason: match &error {
                account_devices::Error::Api(error) => Reason::of_api(error),
                _ => Reason::Other,
            },
            text: error.to_string(),
        })?;
        self.read()?;
        Ok(self.start()?)
    }

    /// Tries settling the keys again on a thread of its own when it is
    /// due: on focus, or when the wait after the last failure has passed.
    fn retry_keys(self: &Arc<Self>, focus: bool) {
        let now = self.time.now();
        {
            let mut slot = self.slot();
            let due = if focus {
                slot.tried_at
                    .is_none_or(|tried| now.saturating_sub(tried) >= FOCUS_EVERY_MS)
            } else {
                slot.keys_retry.is_some_and(|retry| now >= retry.at)
            };
            let tokens = slot.seen.as_ref().is_some_and(|seen| seen.tokens);
            if !due
                || !tokens
                || slot.settling
                || slot.runner.is_some()
                || slot.keys_error.is_none()
            {
                return;
            }
            slot.settling = true;
        }
        let inner = self.clone();
        let spawned = thread::Builder::new()
            .name("account-settle".into())
            .spawn(move || {
                {
                    let _life = inner.life();
                    let due = {
                        let slot = inner.slot();
                        slot.runner.is_none() && slot.keys_error.is_some()
                    };
                    if due {
                        if let Err(error) = inner.resume_held() {
                            eprintln!("account: {error}");
                        }
                    }
                }
                inner.slot().settling = false;
                inner.poke();
            });
        if spawned.is_err() {
            self.slot().settling = false;
        }
    }

    /// Starts the runner for the account the machine is in, in place of
    /// any running.
    fn start(&self) -> Result<(), String> {
        let wiring = self.wiring()?;
        let account = self
            .slot()
            .seen
            .as_ref()
            .map(|seen| seen.account)
            .ok_or("this machine is not signed in")?;
        let engine = Arc::new(Engine::new(
            &self.home,
            account,
            wiring.store.clone(),
            Arc::new(wiring.api()?),
            self.local.clone(),
        ));
        keys_of(&engine)?;
        let runner = Arc::new(
            Runner::start(engine.clone(), self.time.clone()).map_err(|error| error.to_string())?,
        );
        runner.listen(&self.settings);
        let before = {
            let mut slot = self.slot();
            slot.set_engine(Some(engine));
            if self.notifications.get().is_some() && slot.machines.at.is_none() {
                slot.machines.wanted = true;
            }
            slot.ended = None;
            slot.keys = KeysHere::Held;
            slot.keys_error = None;
            slot.keys_retry = None;
            slot.keys_wanted = None;
            slot.asked = None;
            slot.asked_after = None;
            slot.looked = None;
            slot.version = version::Version::default();
            slot.runner.replace(runner)
        };
        if let Some(before) = before {
            stop_apart(before);
        }
        self.poke();
        Ok(())
    }

    /// The user does something that needs the keychain, so the system may
    /// ask about it again if they refused it before. Answers whether they
    /// had. What runs in the background never calls this.
    fn ask_keychain_again(&self) -> bool {
        self.wiring
            .get()
            .is_some_and(|wiring| wiring.store.ask_again())
    }

    fn sign_in(&self, open: impl FnOnce(&str)) -> Result<Overview, String> {
        let wiring = self.wiring()?.clone();
        let cancel = Cancel::new();
        {
            let mut slot = self.slot();
            if slot.signing_in.is_some() {
                return Err("a sign-in is under way".into());
            }
            slot.signing_in = Some(cancel.clone());
        }
        self.poke();
        let had_refused = self.ask_keychain_again();
        let held = match wiring.store.load() {
            Ok(record) => record.filter(|record| record.tokens().is_some()),
            // What the browser brings could not be kept either.
            Err(error @ account_store::Error::Keychain(KeychainError::Refused(_))) => {
                self.slot().signing_in = None;
                self.poke();
                return Err(error.to_string());
            }
            Err(_) => None,
        };
        if had_refused && held.is_some() && self.slot().seen.is_none() {
            // The machine was signed in all along, and can now tell.
            self.slot().signing_in = None;
            let resumed = self.resume();
            // The window hears that the sign-in ended however it did: the
            // system may ask again partway through, and the user refuse.
            self.poke();
            return resumed.map(|()| self.overview());
        }
        let options = SignInOptions {
            max_age: None,
            device_token: held.and_then(|record| {
                record
                    .tokens()
                    .map(|tokens| Zeroizing::new(tokens.access().to_string()))
            }),
            only_account: None,
        };
        let signed = wiring.client.sign_in(&options, &cancel, open);
        self.slot().signing_in = None;
        self.poke();
        match signed {
            Ok(_) => {}
            Err(signin::Error::Cancelled) => return Ok(self.overview()),
            Err(error) => return Err(error.to_string()),
        }
        self.signed_in()
    }

    /// Takes up the sign-in the browser just ended in place of what ran
    /// before: stops the runner, forgets what was known of the account
    /// before, and settles the keys.
    fn signed_in(&self) -> Result<Overview, String> {
        let _life = self.life();
        let before = {
            let mut slot = self.slot();
            slot.generation += 1;
            slot.set_engine(None);
            slot.ended = None;
            slot.keys = KeysHere::Unknown;
            slot.keys_error = None;
            slot.keys_retry = None;
            slot.keys_wanted = None;
            slot.asked = None;
            slot.asked_after = None;
            slot.labels.clear();
            slot.this_label = None;
            slot.machines = elsewhere::Machines::default();
            slot.snapshots = snapshots::Snapshots::default();
            slot.conversation_rows = None;
            slot.conversation_ending.clear();
            slot.storage = None;
            slot.answered.clear();
            slot.not_held = None;
            slot.pairs = setup::Pairs::default();
            slot.phone = phones::Adding::default();
            slot.phones.clear();
            slot.phones_listed = false;
            slot.everywhere_here = false;
            slot.runner.take()
        };
        if let Some(before) = before {
            let _ = stop_apart(before).join();
        }
        self.read()?;
        let settled = self.settle_keys();
        self.poke();
        settled.map(|()| self.overview())
    }

    fn sign_out(&self) -> Result<SignOut, String> {
        self.ask_keychain_again();
        let wiring = self.wiring()?.clone();
        let _life = self.life();
        let record = wiring.store.load().map_err(|error| error.to_string())?;
        if record.as_ref().is_some_and(Account::key_only_here) {
            return Ok(SignOut::KeyNotKept);
        }
        // A move that cannot be taken back now is once this machine is
        // signed in to the account again.
        let moves = self.settle_moves();
        self.delete_before_sign_out();
        let runner = {
            let mut slot = self.slot();
            slot.set_engine(None);
            slot.runner.take()
        };
        drop(moves);
        if let Some(runner) = runner {
            let _ = stop_apart(runner).join();
        }
        // The account takes the cancel only while this machine is signed in.
        self.leave_phone(phones::PHONE_CANCEL_WAIT);
        let signed_out = wiring.client.sign_out(UnkeptKey::Refuse);
        let answer = match signed_out {
            Ok(out) => {
                let mut slot = self.slot();
                let watching = slot.watching;
                let emitted = slot.emitted.take();
                let generation = slot.generation + 1;
                // Runs left waiting are this machine's, not the account's:
                // what they laid stays laid through a sign-out.
                let waits = std::mem::take(&mut slot.waits);
                *slot = Slot {
                    loaded: true,
                    generation,
                    watching,
                    emitted,
                    waits,
                    ..Slot::default()
                };
                drop(slot);
                self.notify_sync();
                Ok(SignOut::SignedOut {
                    removed: out.removed,
                    revoked: out.revoked,
                })
            }
            Err(signin::Error::KeyNotKept) => {
                self.resume_held()?;
                Ok(SignOut::KeyNotKept)
            }
            Err(error) => {
                let _ = self.resume_held();
                Err(error.to_string())
            }
        };
        self.poke();
        answer
    }

    fn machines(&self) -> Result<Vec<MachineView>, String> {
        let wiring = self.wiring()?;
        let mut listed =
            account_devices::list(&wiring.client).map_err(|error| error.to_string())?;
        self.mend_label(&wiring.client, &mut listed);
        let machines: Vec<MachineView> = listed
            .devices
            .iter()
            .map(|machine| MachineView {
                id: machine.id.to_string(),
                label: machine.label.as_ref().ok().map(|label| label.to_string()),
                platform: platform_name(machine.platform),
                version: machine.chord_version.clone(),
                registered: machine.registered,
                last_seen: machine.last_seen,
                current: machine.current,
                added_by: machine.added_by.map(|id| id.to_string()),
            })
            .collect();
        let mut slot = self.slot();
        slot.labels = listed
            .devices
            .iter()
            .filter_map(|machine| {
                let label = machine.label.as_ref().ok()?;
                Some((machine.id, label.to_string()))
            })
            .collect();
        slot.phones_listed = true;
        slot.phones = listed
            .devices
            .iter()
            .filter(|machine| phones::is_phone(machine.platform))
            .map(|machine| machine.id)
            .collect();
        // A label of its own that does not open leaves the name it was
        // last listed by, which a mend writes again.
        let this_label = machines
            .iter()
            .find(|machine| machine.current)
            .and_then(|machine| machine.label.clone());
        if let Some(label) = &this_label {
            slot.this_label = Some(label.clone());
        }
        let now = self.time.now();
        slot.machines.at = Some(now);
        slot.machines.clock = listed
            .devices
            .iter()
            .find(|machine| machine.current)
            .map(|machine| (machine.last_seen.saturating_mul(1000), now));
        slot.machines.seen = listed
            .devices
            .iter()
            .map(|machine| (machine.id, machine.last_seen))
            .collect();
        slot.poked = true;
        drop(slot);
        self.notify_sync();
        self.poked.notify_all();
        if let Some(label) = this_label {
            self.keep_name(&label);
        }
        Ok(machines)
    }

    /// Knows the machine `device`, this one where it is none, by `name`,
    /// which the account took but the listing after did not show, and
    /// wants the machines listed again, told to the window as a device
    /// change.
    fn renamed_unlisted(&self, device: Option<Id>, name: &str) {
        let this = self
            .wiring()
            .ok()
            .and_then(|wiring| wiring.client.device().ok());
        let device = device.or(this);
        let own = device.is_some() && device == this;
        {
            let mut slot = self.slot();
            if let Some(device) = device {
                slot.labels.insert(device, name.to_string());
            }
            if own {
                slot.this_label = Some(name.to_string());
            }
            slot.machines.wanted = true;
            slot.machines.for_devices = true;
            slot.poked = true;
        }
        self.poked.notify_all();
        if own {
            self.keep_name(name);
        }
    }

    /// Keeps `name` on the disk as this machine's name in the account it
    /// is in, for a later sign-in to it.
    fn keep_name(&self, name: &str) {
        let Ok(account) = self.account() else {
            return;
        };
        let Ok(wiring) = self.wiring() else {
            return;
        };
        if let Err(error) =
            kept_name::keep(wiring.store.folder(), kept_name::Of::App, &account, name)
        {
            eprintln!("account: this machine's name was not kept: {error}");
        }
    }

    /// Writes this machine's name as its label where the account holds
    /// one for it that no key opens, so that every machine can read it
    /// again: [its name](Self::machine_name) as last known.
    fn mend_label(&self, client: &Client, listed: &mut account_devices::Machines) {
        let Some(this) = listed
            .devices
            .iter_mut()
            .find(|machine| machine.current && machine.label.is_err())
        else {
            return;
        };
        let name = self.machine_name();
        if let Ok(true) = account_devices::mend_label(client, &name) {
            this.label = Ok(zeroize::Zeroizing::new(name));
        }
    }

    /// Keeps an answer given in this run, so it can be taken back.
    fn keep_answer(&self, answered: Answered) {
        self.slot()
            .answered
            .insert(answered.digest().to_string(), answered);
    }

    /// Runs `call` with the engine and the time, then wakes the runner and
    /// answers the overview.
    fn with_engine(
        &self,
        call: impl FnOnce(&Engine, u64) -> Result<(), sync::Error>,
    ) -> Result<Overview, String> {
        let (engine, runner) = {
            let slot = self.slot();
            (slot.engine.clone(), slot.runner.clone())
        };
        let engine = engine.ok_or("the records do not sync on this machine")?;
        call(&engine, self.time.now()).map_err(|error| error.to_string())?;
        if let Some(runner) = runner {
            runner.wake();
        }
        self.poke();
        Ok(self.overview())
    }

    /// This machine's name: its name in the account when the machines were
    /// last listed, else the name it last had in this account, kept on the
    /// disk over a sign-out, else the operating system's.
    fn machine_name(&self) -> String {
        let (label, account) = {
            let slot = self.slot();
            (
                slot.this_label.clone(),
                slot.seen.as_ref().map(|seen| seen.account),
            )
        };
        if let Some(label) = label {
            return label;
        }
        account
            .zip(self.wiring.get())
            .and_then(|(account, wiring)| {
                kept_name::read(wiring.store.folder(), kept_name::Of::App, &account)
            })
            .unwrap_or_else(|| host_name().to_string())
    }

    /// Watches the runner on a thread of its own, once. A thread the system
    /// refuses is logged and leaves the watch unstarted, so the next call
    /// tries again.
    fn watch(self: &Arc<Self>) {
        {
            let mut slot = self.slot();
            if slot.watching {
                return;
            }
            slot.watching = true;
        }
        let weak: Weak<Inner> = Arc::downgrade(self);
        let spawned = thread::Builder::new()
            .name("account-watch".into())
            .spawn(move || {
                while let Some(inner) = weak.upgrade() {
                    inner.look();
                    inner.want_machines_if_devices_moved();
                    inner.list_machines_if_wanted();
                    inner.announce_version_if_due();
                    inner.write_sessions_if_due();
                    inner.act_on_moves_if_due();
                    inner.recover_moves();
                    inner.run_snapshots_if_due();
                    inner.refresh_storage_if_moved();
                    let slot = inner.slot();
                    if slot.poked {
                        continue;
                    }
                    let _ = inner.poked.wait_timeout(slot, WATCH_EVERY);
                }
            });
        if let Err(error) = spawned {
            eprintln!("account: could not start watching: {error}");
            self.slot().watching = false;
        }
    }

    /// Looks at the runner: ends one stopped for good, asks for keys it
    /// waits for, tries settling the keys again when that is due, and
    /// emits the overview when it changed.
    fn look(self: &Arc<Self>) {
        let (runner, poked) = {
            let mut slot = self.slot();
            (slot.runner.clone(), std::mem::take(&mut slot.poked))
        };
        let mut changed = poked || self.turn_due();
        if let Some(runner) = runner {
            let status = runner.status();
            let passes = runner.passes();
            match &status {
                Status::Stopped(error) => {
                    // A runner that finds the session already gone was
                    // beaten to the account's refusal by another call; the
                    // refusal is what ended it.
                    let refused = matches!(
                        error,
                        Some(sync::Error::Api(account_api::Error::NotSignedIn))
                    )
                    .then(|| self.wiring.get().and_then(|wiring| wiring.client.refused()))
                    .flatten();
                    let error = &refused.map(sync::Error::Api).or_else(|| error.clone());
                    let ended = {
                        let mut slot = self.slot();
                        let ours = slot
                            .runner
                            .as_ref()
                            .is_some_and(|held| Arc::ptr_eq(held, &runner));
                        if ours {
                            slot.runner = None;
                            slot.set_engine(None);
                            slot.ended = error.clone();
                        }
                        ours.then_some(slot.generation)
                    };
                    if let Some(generation) = ended {
                        stop_apart(runner);
                        self.read_at(generation);
                    }
                    changed = true;
                }
                Status::Waiting {
                    error: sync::Error::NewKeys(epoch),
                    ..
                } => {
                    let epoch = *epoch;
                    let ask = {
                        let mut slot = self.slot();
                        let ask = slot.asked != Some(epoch)
                            && slot.asked_after.is_none_or(|after| passes > after);
                        if ask {
                            slot.asked = Some(epoch);
                            slot.asked_after = None;
                        }
                        ask
                    };
                    if ask {
                        let inner = self.clone();
                        let _ = thread::Builder::new()
                            .name("account-keys".into())
                            .spawn(move || inner.fetch_keys(epoch));
                    }
                }
                _ => {}
            }
            let mut slot = self.slot();
            let looked = Some((status, passes));
            if slot.looked != looked {
                slot.looked = looked;
                changed = true;
            }
        }
        self.retry_keys(false);
        self.look_at_pairs();
        self.look_at_phone();
        self.notify_sync();
        // Capability discovery runs independently of the sync runner.
        if !changed
            && self
                .slot()
                .emitted
                .as_ref()
                .is_none_or(|last| last.notifications_enabled == self.notifications_enabled())
        {
            return;
        }
        let overview = self.overview();
        let unnumbered = Overview {
            seq: 0,
            ..overview.clone()
        };
        let mut slot = self.slot();
        if slot.emitted.as_ref() != Some(&unnumbered) {
            slot.emitted = Some(unnumbered);
            drop(slot);
            events::emit(&self.sink, ACCOUNT_CHANGED, &overview);
        }
    }

    /// Asks the account for its keys, which the runner waits for at
    /// `epoch`, and wakes the runner once the keyring holds them. An ask
    /// that does not end with them is made again after the runner's next
    /// pass.
    fn fetch_keys(&self, epoch: u32) {
        let held = self.wiring().ok().and_then(|wiring| {
            let account = self.slot().seen.as_ref()?.account;
            let api = wiring.api().ok()?;
            let _ = account_keys::ask(&api, &wiring.store, &account);
            let record = wiring.store.account(&account).ok().flatten()?;
            Some(
                record
                    .epoch_keys()
                    .is_some_and(|keys| keys.latest().epoch() >= epoch),
            )
        }) == Some(true);
        let runner = {
            let mut slot = self.slot();
            slot.keys_wanted = (!held).then_some(epoch);
            if !held {
                slot.asked = None;
                slot.asked_after = slot.runner.as_ref().map(|runner| runner.passes());
            }
            slot.runner.clone()
        };
        if held {
            if let Some(runner) = runner {
                runner.wake();
            }
        }
        self.poke();
    }

    /// The sessions here held for a move, signed in or not.
    fn held_for_move(&self) -> Vec<String> {
        let rows = self.slot().held.rows.clone();
        holding::tokens(&self.home, &rows)
    }

    /// The overview as it is now, numbered to emit or to answer a call.
    /// It is built under the number's lock, so one built later always
    /// carries a higher number.
    fn overview(&self) -> Overview {
        let mut seq = self
            .seq
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *seq += 1;
        Overview {
            seq: *seq,
            ..self.build()
        }
    }

    /// The overview as it is now, numbered 0.
    fn build(&self) -> Overview {
        let (seen, engine, runner, ended, keys, keys_error, keys_wanted, signing_in, labels) = {
            let slot = self.slot();
            (
                slot.seen.clone(),
                slot.engine.clone(),
                slot.runner.clone(),
                slot.ended.clone(),
                slot.keys,
                slot.keys_error,
                slot.keys_wanted,
                slot.signing_in.is_some(),
                slot.labels.clone(),
            )
        };
        let (loaded, no_keychain, unreadable, storage, machines_read) = {
            let slot = self.slot();
            (
                slot.loaded,
                slot.no_keychain,
                slot.unreadable,
                slot.storage.clone(),
                slot.machines.read,
            )
        };
        let machine_name = self.machine_name();
        let Some(seen) = seen else {
            return Overview {
                loaded,
                no_keychain,
                unreadable,
                machine_name,
                machines_read,
                moving: self.held_for_move(),
                ..Overview::signed_out(signing_in)
            };
        };
        let sync = match (&runner, &ended) {
            (Some(runner), _) => sync_view(runner.status()),
            (None, Some(error)) => SyncView::Stopped {
                reason: Some(Reason::of(error)),
                error: Some(error.to_string()),
            },
            (None, None) => SyncView::Off,
        };
        let ran_out = !seen.tokens
            || keys_error == Some(Reason::SignInRanOut)
            || ended
                .as_ref()
                .is_some_and(|error| Reason::of(error) == Reason::SignInRanOut);
        let everywhere_here = self.slot().everywhere_here;
        let stopped_by = ended.clone().or_else(|| {
            runner.as_ref().and_then(|runner| match runner.status() {
                Status::Stopped(error) => error,
                _ => None,
            })
        });
        let signed_out_everywhere = if everywhere_here {
            Some(EverywhereBy::ThisMachine)
        } else if matches!(
            stopped_by,
            Some(sync::Error::Api(account_api::Error::SignedOutEverywhere))
        ) {
            Some(EverywhereBy::AnotherMachine)
        } else {
            None
        };
        // The engine's own folder has the state parsed already.
        let folder = Folder::new(&self.home, &seen.account);
        let folder = engine
            .as_ref()
            .map(|engine| engine.folder())
            .filter(|engine| engine.path() == folder.path())
            .unwrap_or(&folder);
        let state = folder.peek().ok();
        let switches = state
            .as_ref()
            .map_or_else(Switches::default, |state| Switches {
                look: state.switches.look,
                agents_and_preferences: state.switches.agents_and_preferences,
                sessions: state.switches.sessions,
            });
        let style_too_large = state.as_ref().is_some_and(|state| {
            state
                .records
                .get(sync::kinds::STYLE.kind)
                .is_some_and(|mirrors| mirrors.values().any(|mirror| mirror.too_large))
        });
        let (joining, requests, answers) = self.pairs_view();
        let phone = self.phone_view();
        let mut overview = Overview {
            seq: 0,
            loaded,
            no_keychain,
            unreadable,
            signed_in: true,
            notifications_enabled: self.notifications_enabled(),
            signing_in,
            login: seen.profile.login.clone(),
            name: seen.profile.name.clone(),
            picture: seen.profile.picture.clone(),
            machine_name,
            keys,
            keys_error,
            sign_in_ran_out: ran_out,
            sync,
            last_synced: runner.as_ref().and_then(|runner| runner.last_synced()),
            newer_kinds: Vec::new(),
            style_too_large,
            new_keys_wanted: keys_wanted,
            key_unshown: seen.key_unshown,
            joining,
            pairing_blocked_until: seen.pairing_blocked_until,
            requests,
            answers,
            phone,
            waiting: Vec::new(),
            met: Vec::new(),
            kept: Vec::new(),
            offered_plugins: Vec::new(),
            projects: Vec::new(),
            elsewhere: Vec::new(),
            moved_away: Vec::new(),
            moving: self.held_for_move(),
            storage,
            switches,
            signed_out_everywhere,
            pages: signin::configured_issuer(),
            machines_read,
        };
        if let Some(engine) = engine {
            overview.newer_kinds = engine
                .newer_kinds()
                .unwrap_or_default()
                .into_iter()
                .map(str::to_string)
                .collect();
            overview.waiting = engine
                .waiting()
                .unwrap_or_default()
                .into_iter()
                .map(|waiting| WaitingView {
                    kind: waiting.kind.to_string(),
                    id: waiting.id,
                    name: waiting.name,
                    from: waiting.from.map(|from| from.to_string()),
                    from_label: waiting.from.and_then(|from| labels.get(&from).cloned()),
                    at: waiting.at,
                    incoming: waiting.incoming,
                    here: waiting.here,
                    changed: waiting.changed,
                    digest: waiting.digest,
                })
                .collect();
            overview.met = engine
                .met()
                .unwrap_or_default()
                .into_iter()
                .map(|met| MetView {
                    kind: met.kind,
                    id: met.id,
                    name: met.name,
                })
                .collect();
            overview.kept = engine
                .kept()
                .unwrap_or_default()
                .into_iter()
                .map(|kept| KeptView {
                    kind: kept.kind,
                    id: kept.id,
                    name: kept.name,
                    at: kept.at,
                })
                .collect();
            overview.offered_plugins = engine
                .offered_plugins()
                .unwrap_or_default()
                .into_iter()
                .map(|plugin| OfferedPlugin {
                    id: plugin.id,
                    location: plugin.location,
                    reference: plugin.reference,
                })
                .collect();
            overview.elsewhere = self.elsewhere();
            overview.moved_away = self.moved_away_views();
            overview.projects = engine
                .projects()
                .unwrap_or_default()
                .into_iter()
                .map(|project| SyncedProjectView {
                    id: project.id,
                    identity: project.identity,
                    display: project.display,
                    name: project.name,
                    sync: project.sync,
                    never: project.never,
                })
                .collect();
        }
        overview
    }
}

/// What the overview needs of the account `record`.
fn seen(record: &Account, now: u64) -> Seen {
    Seen {
        account: *record.id(),
        profile: record.profile().cloned().unwrap_or_default(),
        tokens: record.tokens().is_some(),
        key_unshown: record.key_unshown() && record.key().is_some(),
        pairing_blocked_until: record.started_pairings().blocked_until(now / 1_000),
    }
}

/// Whether the record holds the account's key, its epoch keys, and the
/// device keys registered under a device id.
fn holds_keys(record: &Account) -> bool {
    record.key().is_some()
        && record.epoch_keys().is_some()
        && record.device().is_some()
        && record.device_keys().is_some()
}

/// The runner's status as the window reads it.
fn sync_view(status: Status) -> SyncView {
    match status {
        Status::Starting => SyncView::Starting,
        Status::Running => SyncView::Running,
        Status::Choosing(differences) => SyncView::Choosing {
            kinds: differences
                .kinds
                .iter()
                .map(|kind| kind.to_string())
                .collect(),
            clashes: differences
                .names
                .into_iter()
                .map(|clash| ClashView {
                    kind: clash.kind.to_string(),
                    id: clash.id,
                    name: clash.name,
                    here: clash.here,
                    account: clash.account,
                })
                .collect(),
        },
        Status::Waiting { until, error } => SyncView::Waiting {
            until,
            reason: Reason::of(&error),
            error: error.to_string(),
        },
        Status::Stopped(error) => SyncView::Stopped {
            reason: error.as_ref().map(Reason::of),
            error: error.map(|error| error.to_string()),
        },
    }
}

/// Sets the account's sync state back when the account's keys are not
/// the ones it was used with, and keeps the mark of the keys used now.
/// The mark is the id the style sheet's record draws, which follows from
/// the account's epoch 1 key alone. State with no mark is taken as the
/// keys' own.
fn keys_of(engine: &Engine) -> Result<(), String> {
    let mark = engine
        .record_id(sync::kinds::STYLE.kind, STYLE_NAME)
        .map_err(|error| error.to_string())?
        .ok_or("the style sheet draws no record id")?;
    let folder = engine.folder().path();
    let path = folder.join(KEYS_FILE);
    let kept = std::fs::read_to_string(&path).ok();
    if kept.as_deref().map(str::trim) == Some(mark.as_str()) {
        return Ok(());
    }
    if kept.is_some() {
        engine.start_over().map_err(|error| error.to_string())?;
    }
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let staged = folder.join(format!("{KEYS_FILE}.new"));
    std::fs::write(&staged, &mark).map_err(|error| error.to_string())?;
    std::fs::rename(&staged, &path).map_err(|error| error.to_string())
}

/// Stops `runner` on a thread of its own, so a caller never waits on the
/// settings' write lock where it holds it.
fn stop_apart(runner: Arc<Runner>) -> JoinHandle<()> {
    thread::spawn(move || runner.stop())
}

fn platform_name(platform: Platform) -> String {
    serde_json::to_value(platform)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

pub use crate::kept_name::name_refused;

/// The machine's name as the operating system gives it, read once.
pub fn host_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(read_host_name)
}

fn read_host_name() -> String {
    let given = if cfg!(target_os = "macos") {
        std::process::Command::new("scutil")
            .args(["--get", "ComputerName"])
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else {
        std::fs::read_to_string("/etc/hostname")
            .ok()
            .map(|name| name.trim().to_string())
    };
    given
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "This machine".into())
}

#[path = "account_here/afterwards.rs"]
mod afterwards;
#[path = "account_here/continuing.rs"]
mod continuing;
mod conversations;
mod copies;
#[path = "account_here/elsewhere.rs"]
mod elsewhere;
#[path = "account_here/export.rs"]
mod export;
pub mod holding;
#[path = "account_here/leaving.rs"]
mod leaving;
#[path = "account_here/phones.rs"]
mod phones;
#[path = "account_here/setup.rs"]
mod setup;
#[path = "account_here/snapshots.rs"]
mod snapshots;
mod streams;
#[path = "account_here/taking.rs"]
pub mod taking;
#[path = "account_here/version.rs"]
mod version;

pub use afterwards::{MovedAwayView, Stage as MoveStage};
pub use continuing::{
    Check, CheckLine, ContinueChecks, ContinueChoice, ContinueOutcome, ContinueProgress, Continued,
    Level, MovedBack, MovedHere, NotCarried, PlaceView, Step, StepState, Undone, Waiting,
    WaitingRun,
};
pub use copies::{LastCopy, NoCopy};
pub use elsewhere::{CopyView, ElsewhereView, SessionRow, TurnThere};
pub use export::{ExportProgress, ExportStage, Exported};
pub use leaving::{Deleted, Everywhere, FRESH_FOR_MS};
pub use phones::{PhoneStatus, PhoneView, Qr, PHONE_EVERY_MS};
pub use setup::{
    AnswerState, AnswerView, Code, JoiningStatus, JoiningView, KeyJoin, KeyRefused, LeftOutWhy,
    NewKeyMade, PlanMachineView, RequestView, JOINING_TRIES, PAIRS_EVERY_MS,
};
pub use snapshots::{
    StorageView, StoredStreamView, FILES_QUIET_MS, MIN_INTERVAL_MS, TURN_END_DELAY_MS,
};

#[cfg(test)]
#[path = "account_here/tests.rs"]
mod tests;

impl AccountHere {
    pub(crate) fn watch_notifications(&self, host: &Arc<crate::notifications::Host>) {
        let _ = self.inner.notifications.set(Arc::downgrade(host));
        {
            let mut slot = self.inner.slot();
            if slot.engine.is_some() && slot.machines.at.is_none() && !slot.machines.listing {
                slot.machines.wanted = true;
            }
        }
        self.inner.notify_sync();
    }
}

impl Inner {
    fn notifications_enabled(&self) -> bool {
        self.notifications
            .get()
            .and_then(|host| host.upgrade())
            .is_some_and(|host| host.enabled())
    }

    fn notify_sync(&self) {
        let Some(host) = self.notifications.get().and_then(|weak| weak.upgrade()) else {
            return;
        };
        let mut slot = self.slot();
        if slot.engine.is_some()
            && !slot.phones_listed
            && !slot.machines.listing
            && slot
                .machines
                .at
                .is_some_and(|at| self.time.now().saturating_sub(at) >= 60_000)
        {
            slot.machines.wanted = true;
        }
        if slot.engine.is_none()
            && (!slot.loaded || slot.unreadable || slot.seen.as_ref().is_some_and(|s| s.tokens))
        {
            return;
        }
        host.desktop_sync(
            slot.engine.clone(),
            slot.generation,
            slot.phones_listed,
            &slot.phones,
        );
    }
}
