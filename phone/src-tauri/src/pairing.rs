//! Pairing the phone with an account through a desktop in it, and the
//! account it is in from then on.
//!
//! A code the person scanned or typed is read, looked up and joined here,
//! as [`chord_link::account_phone::phone`] lays out. A worker thread then
//! polls the pairing every [`Timing::poll`]: first for the desktop's reveal,
//! which gives the six digits and the desktop's name, then for its answer,
//! which the link checks, keeps and finishes. Before a poll can keep
//! the answer, a typed code marks the account as awaiting confirmation.
//! Restarting before Add returns to Welcome. After Add, the person must
//! confirm that the desktop added the phone before following can start.
//!
//! A finish whose reply was lost, or one an ended app left, is finished
//! again at every start with `resume`. One that finds no pairing is settled
//! by asking for a device ticket. While that cannot tell yet, everything is
//! kept, the page shows Finishing, and it is asked again after waits that
//! grow from [`Timing::first_wait`] to [`Timing::longest_wait`], and at once
//! when the network comes back.
//!
//! Once paired, and at each start of a paired phone, the account is handed
//! to a [`Follower`]. A phone that finds itself removed from the account, or
//! left out of a new account key, wipes everything it keeps, its keys
//! included, and Welcome says it can be added again from a desktop.
//!
//! The page is told a [`View`]: where the pairing stands, the digits and
//! the desktop's name, and the account's login once paired. No
//! code, key, token or ticket reaches it, a log or an error's text.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use chord_link::account_api::{self, Api, CHORD_VERSION};
use chord_link::account_crypto::phone_pairing::PhoneSelf;
use chord_link::account_crypto::wire::Platform as AccountPlatform;
use chord_link::account_phone::phone::{self, Joining, Paired, Status};
use chord_link::account_phone::Error;
use chord_link::account_signin::{self, Client, UnkeptKey};
use chord_link::account_store::{AccountStore, Error as StoreError, Keychain, KeychainError};
use chord_link::relay_client::{map_path, removals_path};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::edge::Failure;
use crate::platform::Network;
use crate::sessions::NetworkWatch;

/// The event the page hears each change of the pairing in.
/// Where a code came from: the camera, which reads only a full pairing
/// link, or the person typing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Scanned,
    Typed,
}

/// The most characters of a desktop's name the phone shows, its cut
/// included.
pub const DESKTOP_NAME_LONGEST: usize = 32;

pub const PAIRING_CHANGED: &str = "chord-pairing";

/// How the phone reaches the account: the API's calls that take no token,
/// the store its keys are kept in, and its own client, which gets tokens
/// by device ticket.
pub struct Account {
    pub api: Api,
    pub store: AccountStore,
    pub client: Client,
    /// File reads can overlap each other and ordinary account commands.
    pub media: parking_lot::RwLock<()>,
    /// Account commands finish before the account is wiped.
    pub calls: Arc<parking_lot::Mutex<()>>,
}

/// Called with the phone's account once it is paired, and told when the
/// phone leaves it.
pub trait Follower: Send + Sync {
    /// Installs local account state before the paired view can reach the page.
    fn prepare(&self, _generation: u64, _account: &chord_link::account_crypto::wire::Id) {}
    /// Follows the account `client` is in, saying hello to each machine as
    /// `label`. `gone` is called when the phone finds itself removed.
    fn follow(&self, client: Client, label: String, gone: Gone);
    /// Stops following, and returns once nothing writes what the phone
    /// keeps of the account any more.
    fn stop(&self) -> bool;
    fn pause(&self) -> bool {
        self.stop()
    }
    fn clear_record(&self) -> bool {
        true
    }
}

/// A pause keeps the account and all pending work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interruption {
    Removed,
    KeyChanged,
}
pub type Gone = Arc<dyn Fn(Interruption) + Send + Sync>;

/// Called with each change of the pairing.
pub type Told = Arc<dyn Fn(&Seen) + Send + Sync>;

/// A view as the page is told it, numbered in the order the changes were
/// made: changes told from several threads may reach the page out of
/// order, and it drops a view older than the one it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Seen {
    pub number: u64,
    pub account: Option<u64>,
    pub paused: bool,
    #[serde(flatten)]
    pub view: View,
}

/// How long the waits are.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Between two polls of a pairing under way.
    pub poll: Duration,
    /// Before a finish that could not be told is asked again the first
    /// time, doubling after each try.
    pub first_wait: Duration,
    pub longest_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            poll: Duration::from_secs(2),
            first_wait: Duration::from_secs(2),
            longest_wait: Duration::from_secs(60),
        }
    }
}

impl Timing {
    /// The wait after `tries` finishes that could not be told.
    fn wait_after(&self, tries: u32) -> Duration {
        self.first_wait
            .saturating_mul(1u32 << tries.min(16))
            .min(self.longest_wait)
    }
}

/// Why a pairing ended, or why the phone left its account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ended {
    KeyChanged,
    CancelOffline,
    ResetRequired,
    AccountRestarted,
    /// The phone was removed from the account, or left out of a new key.
    Removed,
    /// Signed out here; a desktop must remove the unreachable registration.
    SignOutOffline,
    /// Signed out and removed from the account.
    SignedOut,
    /// Not me on the desktop, or the pairing cancelled there.
    Cancelled,
    /// The pairing ran out of time.
    Expired,
    /// The account refused the finish; a new code starts again.
    Refused,
    /// The account has as many devices as it may.
    DeviceLimit,
    /// The account needs a later Chord on the phone.
    TooOld,
    /// A message did not check out: the server, or something in its place,
    /// changed it.
    Broken,
    /// Asking for a device ticket told that the finish made no device.
    Unfinished,
    /// The phone could not keep what it was handed.
    Failed,
}

/// What the page is told of the pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum View {
    /// The phone's store has not been read yet.
    Starting,
    /// This build talks to no account service.
    NoService,
    /// In no account. `ended` says why the last pairing ended, or that the
    /// phone left its account.
    Unpaired { ended: Option<Ended> },
    /// Joined: the digits and the desktop's name once it has revealed, the
    /// name the phone joined with, and whether the last poll could not reach
    /// the account.
    Joined {
        digits: Option<String>,
        desktop: Option<String>,
        phone: String,
        trouble: bool,
    },
    /// The answer is kept and the finish is being told.
    Finishing { trouble: bool },
    /// The person cancelled while the desktop's answer may be kept: the
    /// phone signs out of the account and wipes what it kept.
    Cancelling,
    /// The computer must report success before a typed pairing is used.
    Confirm,
    /// In the account, named by its login.
    Paired { login: Option<String> },
    /// What the phone keeps could not be read or wiped: it waits for the
    /// person to try again.
    Stuck { trouble: Trouble },
}

/// Why the phone is stuck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Trouble {
    /// Part of what the phone kept of its account could not be deleted.
    Unwiped,
    /// What the phone keeps could not be read just now.
    Unreadable,
    /// The account's record is damaged.
    Damaged,
    /// A later Chord wrote the account's record.
    Newer,
}

/// What the commands share of the pairing.
pub struct Pairing {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    /// Wakes a worker's wait: a cancel, or the network back.
    woken: Condvar,
    told: Told,
    follower: Arc<dyn Follower>,
    timing: Timing,
    network: NetworkWatch,
}

struct State {
    view: View,
    paused: bool,
    /// Counts the changes of `view`.
    number: u64,
    /// Counts each pairing and each change of account, so a worker of an
    /// earlier one changes nothing.
    run: u64,
    /// Bumped to end a worker's wait early.
    wakes: u64,
    /// A code is being looked up.
    entering: bool,
    /// The worker of the pairing under way may hold the account's key: a
    /// poll that may keep the desktop's answer is under way, or the answer
    /// is kept and the finish not told.
    may_keep: bool,
    /// The person cancelled while `may_keep`: the worker signs the phone
    /// out or restores a paused account before moving the view.
    cancelled: bool,
    account: Option<Arc<Account>>,
    /// The phone's name, which it joins and follows with.
    name: String,
    /// What the page is told once a wipe that failed is done.
    left: Option<Ended>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    /// Moves to `view`, numbered as the next change.
    fn show(&mut self, view: View) -> Seen {
        self.paused = matches!(view, View::Unpaired { .. })
            && self
                .account
                .as_ref()
                .is_some_and(|a| matches!(a.store.load(), Ok(Some(r)) if r.needs_setup()));
        self.number += 1;
        self.view = view;
        self.seen()
    }

    fn seen(&self) -> Seen {
        Seen {
            number: self.number,
            paused: self.paused,
            account: matches!(self.view, View::Paired { .. }).then_some(self.run),
            view: self.view.clone(),
        }
    }
}

#[cfg(target_os = "ios")]
use chord_link::account_inbox::apple_destination as destination;
#[cfg(not(target_os = "ios"))]
use chord_link::account_inbox::destination;

fn push_target() -> chord_link::account_inbox::PushTarget {
    #[cfg(target_os = "ios")]
    return crate::ios::notices::target();
    #[cfg(not(target_os = "ios"))]
    chord_link::account_inbox::PushTarget::Firebase
}

impl Pairing {
    pub fn new(told: Told, follower: Arc<dyn Follower>, timing: Timing) -> Self {
        Pairing {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    view: View::Starting,
                    paused: false,
                    number: 0,
                    run: 0,
                    wakes: 0,
                    entering: false,
                    may_keep: false,
                    cancelled: false,
                    account: None,
                    name: String::new(),
                    left: None,
                }),
                woken: Condvar::new(),
                told,
                follower,
                timing,
                network: NetworkWatch::default(),
            }),
        }
    }

    /// Runs a conversation operation only in the account that admitted it.
    /// Account replacement waits for the operation to return.
    pub fn in_account<T>(
        &self,
        generation: u64,
        call: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let state = lock(&self.shared.state);
        if state.run != generation || !matches!(state.view, View::Paired { .. }) {
            return Err(Failure::new(
                "The account changed. Open the conversation again.",
            ));
        }
        call()
    }

    /// The account of `generation`, for asking what may answer once the
    /// phone has left it. What comes of that is kept in
    /// [`Pairing::in_account`].
    pub(crate) fn account_of(&self, generation: u64) -> Result<Arc<Account>, Failure> {
        let account = lock(&self.shared.state).account.clone();
        self.in_account(generation, || {
            account.ok_or_else(|| Failure::new("Chord is still starting."))
        })
    }

    pub(crate) fn media_operation<T>(
        &self,
        generation: u64,
        call: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let account = self.account_of(generation)?;
        let _reading = account.media.read();
        self.in_account(generation, || Ok(()))?;
        let answer = call();
        self.in_account(generation, || answer)
    }

    /// Runs a network operation without holding the pairing state lock.
    pub(crate) fn conversation_operation<T>(
        &self,
        generation: u64,
        call: impl FnOnce(&Account) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.account_call(generation, call)
    }

    /// Runs account IO without holding the pairing state. Wiping waits
    /// for admitted calls, and replies belong only to their generation.
    fn account_call<T>(
        &self,
        generation: u64,
        call: impl FnOnce(&Account) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let account = {
            let state = lock(&self.shared.state);
            if state.run != generation || !matches!(state.view, View::Paired { .. }) {
                return Err(Failure::new("The account changed. Open Settings again."));
            }
            state
                .account
                .clone()
                .ok_or_else(|| Failure::new("Chord is still starting."))?
        };
        let _calling = account.calls.lock();
        self.in_account(generation, || Ok(()))?;
        let answer = call(&account);
        self.in_account(generation, || answer)
    }

    /// Reads only the appearance kinds the phone understands.
    pub fn appearance(&self, generation: u64) -> Result<serde_json::Value, Failure> {
        self.account_call(generation, |account| {
            let mut records = chord_link::account_records::Reader::new(account.client.clone())
                .read()
                .map_err(|_| Failure::new("The account's appearance could not be read."))?;
            if let Some(look) = &mut records.look {
                look.remove("userStyles");
            }
            Ok(serde_json::json!({ "look": records.look, "themes": records.themes }))
        })
    }

    /// The one-time hints as the account has them, once `change` is kept.
    /// Null while the account's record has not been read. A change is sent
    /// by [`send_hints`](Self::send_hints).
    pub fn hints(
        &self,
        generation: u64,
        change: Option<chord_link::account_hints::Change>,
    ) -> Result<serde_json::Value, Failure> {
        self.account_call(generation, |account| {
            let reader = chord_link::account_records::Reader::new(account.client.clone());
            if let Some(change) = change {
                chord_link::account_hints::change(&reader, &change)
                    .map_err(|_| Failure::new("The choice could not be kept on this phone."))?;
            }
            let hints = chord_link::account_hints::read(&reader)
                .map_err(|_| Failure::new("The account's hints could not be read."))?;
            Ok(serde_json::json!(hints))
        })
    }

    /// Sends what [`hints`](Self::hints) kept. What does not reach the
    /// account is tried again when the records are next read.
    pub(crate) fn send_hints(&self, generation: u64) {
        if let Ok(account) = self.account_of(generation) {
            let reader = chord_link::account_records::Reader::new(account.client.clone());
            let _ = chord_link::account_hints::send(&reader);
        }
    }

    pub fn notifications(
        &self,
        generation: u64,
        save: Option<chord_link::account_inbox::Choices>,
        event: Option<String>,
        list: crate::sessions::List,
    ) -> Result<serde_json::Value, Failure> {
        self.account_call(generation, |account| {
            if let Some(event) = event {
                let id = event
                    .parse()
                    .map_err(|_| Failure::new("Invalid notification."))?;
                return Ok(destination(&account.client, id));
            }
            #[cfg(target_os = "android")]
            let changed = save.is_some();
            let mut result =
                chord_link::account_inbox::settings_for(&account.client, save, push_target())
                    .map_err(|_| Failure::new("Could not load notifications."))?;
            #[cfg(target_os = "android")]
            if changed && !result.is_null() {
                crate::background_android::registration();
            }
            if !result.is_null() {
                result["projects"] = chord_link::account_inbox::folders(
                    &account.client,
                    list.sessions
                        .into_iter()
                        .map(|s| (s.machine, s.project, s.project_name)),
                )
                .map_err(|_| Failure::new("Could not load projects."))?;
            }
            Ok(result)
        })
    }

    /// Reads the profile and devices without holding the pairing state.
    #[cfg(test)]
    pub fn settings(&self, generation: u64) -> Result<serde_json::Value, Failure> {
        self.settings_with_projects(generation, Vec::new())
    }

    pub fn settings_with_projects(
        &self,
        generation: u64,
        sessions: Vec<crate::sessions::SessionView>,
    ) -> Result<serde_json::Value, Failure> {
        self.account_call(generation, |account| {
            let record = account
                .store
                .load()
                .map_err(|_| Failure::new("The account could not be read."))?;
            let profile = record.as_ref().and_then(|r| r.profile());
            if record.as_ref().is_some_and(|r| r.epoch_keys().is_none()) {
                chord_link::account_phone::keys::take_up(&account.client).map_err(|_| {
                    Failure::new("The account's keys could not be reached. Try again.")
                })?;
            }
            let devices = chord_link::account_devices::list(&account.client)
                .map_err(|_| Failure::new("The devices could not be reached. Try again."))?;
            let mut settings = serde_json::json!({
                "name": profile.and_then(|p| p.name.as_deref()),
                "login": profile.and_then(|p| p.login.as_deref()),
                "picture": profile.and_then(|p| p.picture.as_deref()),
                "devices": devices.devices.into_iter().map(|d| serde_json::json!({
                    "id": d.id, "name": d.label.ok().map(|s| s.to_string()),
                    "current": d.current, "added": d.registered, "lastSeen": d.last_seen,
                    "addedBy": d.added_by, "platform": d.platform
                })).collect::<Vec<_>>()
            });
            // Choices that could not be read are left out, apart from null,
            // which says the service has none.
            if let Ok(mut choices) =
                chord_link::account_inbox::settings_for(&account.client, None, push_target())
            {
                if !choices.is_null() && !sessions.is_empty() {
                    choices["projects"] = chord_link::account_inbox::folders(
                        &account.client,
                        sessions
                            .into_iter()
                            .map(|s| (s.machine, s.project, s.project_name)),
                    )
                    .map_err(|_| Failure::new("Could not load projects."))?;
                }
                settings["notifications"] = choices;
            }
            Ok(settings)
        })
    }

    /// Renames this phone through the account's encrypted device label.
    pub fn rename(&self, generation: u64, name: &str) -> Result<(), Failure> {
        if name.trim().is_empty()
            || name.chars().count() > 100
            || name.chars().any(char::is_control)
        {
            return Err(Failure::new("Use a name of 1 to 100 characters."));
        }
        let kept = self.account_call(generation, |account| {
            chord_link::account_devices::rename(&account.client, None, name)
                .map_err(|_| Failure::new("The name could not be saved. Try again."))
        })?;
        let mut state = lock(&self.shared.state);
        if state.run != generation || !matches!(state.view, View::Paired { .. }) {
            return Err(Failure::new("The account changed. Open Settings again."));
        }
        state.name = kept.to_string();
        Ok(())
    }

    /// Signs out only the account that admitted the action.
    pub fn sign_out(&self, generation: u64) -> Result<View, Failure> {
        let (account, run) = {
            let mut state = lock(&self.shared.state);
            if state.run != generation || !matches!(state.view, View::Paired { .. }) {
                return Err(Failure::new("The account changed. Open Settings again."));
            }
            let account = state
                .account
                .clone()
                .ok_or_else(|| Failure::new("Chord is still starting."))?;
            std::fs::write(account.store.folder().join(LEAVING), b"sign-out")
                .map_err(|_| Failure::new("Sign out could not be saved. Try again."))?;
            state.run += 1;
            (account, state.run)
        };
        self.shared.set_view(Some(run), View::Cancelling);
        self.shared.finish_sign_out(run, &account);
        Ok(self.view())
    }

    /// Only the answer to this particular question may release the account.
    pub fn confirm(&self, number: u64, added: bool) -> Result<(), Failure> {
        let (account, run) = {
            let mut state = lock(&self.shared.state);
            if state.view != View::Confirm || state.number != number {
                return Err(Failure::new("That pairing has ended."));
            }
            let account = state
                .account
                .clone()
                .ok_or_else(|| Failure::new("No account."))?;
            if added {
                account.store.set_phone_confirmation(false)
            } else {
                account.store.cancel_phone()
            }
            .map_err(|_| Failure::new("Could not save your answer. Try again."))?;
            state.run += 1;
            state.number += 1;
            (account, state.run)
        };
        if added {
            self.shared.paired(run, &account);
        } else {
            self.shared.set_view(Some(run), View::Cancelling);
            self.shared.undo(run, &account);
        }
        Ok(())
    }

    /// Where the pairing stands.
    pub fn view(&self) -> View {
        lock(&self.shared.state).view.clone()
    }

    /// Where the pairing stands, numbered as the page is told it.
    pub fn seen(&self) -> Seen {
        lock(&self.shared.state).seen()
    }

    /// Reads what the phone keeps once its stores are open, as the app
    /// starts: a pairing to finish is finished again, and a paired phone
    /// follows its account. `account` is none when the build talks to no
    /// account service. It may reach the network, so it is not called on
    /// the main thread.
    pub fn start(&self, account: Option<Account>, name: String, network: Network) {
        self.shared.network.starts_on(network);
        let Some(account) = account.map(Arc::new) else {
            self.shared.set_view(None, View::NoService);
            return;
        };
        {
            let mut state = lock(&self.shared.state);
            state.account = Some(Arc::clone(&account));
            state.name = name;
        }
        let run = self.shared.next_run();
        self.shared.read(run, &account);
    }

    /// Tries again what the phone is stuck on: a wipe is made again, and
    /// what the phone keeps is read again.
    pub fn retry(&self) -> Result<View, Failure> {
        let (account, run, trouble) = {
            let mut state = lock(&self.shared.state);
            let View::Stuck { trouble } = state.view else {
                return Err(Failure::new("Nothing to try again."));
            };
            let Some(account) = state.account.clone() else {
                return Err(Failure::new("Chord is still starting. Try again."));
            };
            state.run += 1;
            (account, state.run, trouble)
        };
        if trouble == Trouble::Unwiped && account.store.phone_cancelling().unwrap_or(true) {
            lock(&self.shared.state).cancelled = true;
            self.shared.set_view(Some(run), View::Cancelling);
            self.shared.undo(run, &account);
            return Ok(self.view());
        }
        match trouble {
            Trouble::Unwiped if signing_out(account.store.folder()) => {
                self.shared.finish_sign_out(run, &account);
            }
            Trouble::Unwiped => {
                let left = lock(&self.shared.state).left.take();
                self.shared.wipe_then(run, &account, left);
            }
            Trouble::Unreadable | Trouble::Damaged | Trouble::Newer => {
                self.shared.read(run, &account)
            }
        }
        Ok(self.view())
    }

    /// Reads, looks up and joins the code in `text`, scanned or typed as
    /// `source` says. It reaches the network, so it is not called on the
    /// main thread. The failure's words say why, never what the code was.
    pub fn enter(&self, text: &str, source: Source) -> Result<View, Failure> {
        let (account, name, run) = {
            let mut state = lock(&self.shared.state);
            match state.view {
                View::Unpaired { .. } if !state.entering => {}
                View::NoService => {
                    return Err(Failure::new("This build of Chord talks to no account."))
                }
                View::Paired { .. } => {
                    return Err(Failure::new("This phone is already in an account."))
                }
                View::Stuck { .. } => {
                    return Err(Failure::new("Chord could not read what this phone keeps."))
                }
                _ => return Err(Failure::new("A pairing is already under way.")),
            }
            let Some(account) = state.account.clone() else {
                return Err(Failure::new("Chord is still starting. Try again."));
            };
            state.entering = true;
            (account, state.name.clone(), state.run)
        };
        let entered = self.join(&account, &name, text, source);
        let mut state = lock(&self.shared.state);
        state.entering = false;
        let (joining, trouble) = entered?;
        // The phone may have moved on while the code was looked up and
        // joined: that pairing is dropped, and runs out on the desktop.
        if state.run != run || !matches!(state.view, View::Unpaired { .. }) {
            return Err(Failure::new(
                "The pairing did not go through. Try again with a new code.",
            ));
        }
        account
            .store
            .set_phone_confirmation(source == Source::Typed)
            .map_err(|_| Failure::new("Could not save the pairing. Try again with a new code."))?;
        state.run += 1;
        let run = state.run;
        let seen = state.show(View::Joined {
            digits: None,
            desktop: None,
            phone: name,
            trouble,
        });
        drop(state);
        (self.shared.told)(&seen);
        let shared = Arc::clone(&self.shared);
        std::thread::spawn(move || shared.poll(run, &account, joining));
        Ok(seen.view)
    }

    /// Reads and looks up the code, and sends the join once. A join that
    /// could not reach the account is sent again by the polls.
    fn join(
        &self,
        account: &Arc<Account>,
        name: &str,
        text: &str,
        source: Source,
    ) -> Result<(Joining, bool), Failure> {
        let me = PhoneSelf {
            platform: this_platform(),
            chord_version: CHORD_VERSION,
            name,
        };
        let entered =
            phone::read_code(text, account.api.base()).map_err(|error| entering(&error))?;
        // A code the camera read is only ever a desktop's whole link, which
        // carries the commitment the look-up checks.
        if source == Source::Scanned && !entered.scanned() {
            return Err(Failure::new(
                "That is not a pairing code. Scan the code your desktop shows.",
            ));
        }
        if matches!(account.store.load(), Ok(Some(record)) if record.needs_setup())
            && !self.shared.follower.pause()
        {
            return Err(Failure::new("This phone is still pausing sync. Try again."));
        }
        let mut joining = phone::look_up(&account.api, &account.store, entered, &me)
            .map_err(|refused| entering(&refused.error))?;
        match joining.join(&account.api) {
            Ok(()) => Ok((joining, false)),
            Err(error) if passing(&error) => Ok((joining, true)),
            Err(error) => Err(entering(&error)),
        }
    }

    /// Ends the pairing under way, which is final: the desktop's pairing
    /// runs out there, and an answer kept meanwhile is undone, the phone
    /// signing out of the account and wiping what it kept. Until that is
    /// done the page is told Cancelling.
    pub fn cancel(&self) -> Result<View, Failure> {
        let mut state = lock(&self.shared.state);
        match state.view {
            View::Joined { .. } => {}
            View::Finishing { .. } | View::Cancelling if state.may_keep => {}
            _ => return Err(Failure::new("No pairing is waiting.")),
        }
        if state.may_keep {
            let account = state
                .account
                .as_ref()
                .ok_or_else(|| Failure::new("Chord is still starting."))?;
            account
                .store
                .cancel_phone()
                .map_err(|_| Failure::new("The cancellation could not be saved. Try again."))?;
        }
        state.wakes += 1;
        let seen = if state.may_keep {
            state.cancelled = true;
            state.show(View::Cancelling)
        } else {
            state.run += 1;
            let cancelled = state
                .account
                .as_ref()
                .is_some_and(|a| matches!(a.store.load(), Ok(Some(r)) if r.needs_setup()));
            state.show(View::Unpaired {
                ended: cancelled.then_some(Ended::Cancelled),
            })
        };
        drop(state);
        self.shared.woken.notify_all();
        (self.shared.told)(&seen);
        Ok(seen.view)
    }

    /// Deletes a damaged or paused account and everything the phone keeps with it,
    /// which the person asked for knowing what it does.
    pub fn reset(&self) -> Result<View, Failure> {
        let (account, run) = {
            let mut state = lock(&self.shared.state);
            if state.entering
                || !(state.paused
                    || matches!(
                        state.view,
                        View::Stuck {
                            trouble: Trouble::Damaged
                        }
                    ))
            {
                return Err(Failure::new(
                    "Only a damaged or paused account can be reset.",
                ));
            }
            let Some(account) = state.account.clone() else {
                return Err(Failure::new("Chord is still starting. Try again."));
            };
            state.run += 1;
            (account, state.run)
        };
        self.shared.wipe_then(run, &account, None);
        Ok(self.view())
    }

    /// The platform reports the network the phone is on: a move onto one
    /// asks again at once what was waiting.
    pub fn network(&self, network: Network) {
        if self.shared.network.moved(network) {
            lock(&self.shared.state).wakes += 1;
            self.shared.woken.notify_all();
        }
    }
}

/// What a try at a finish came to.
enum Outcome {
    /// Paired, as the store keeps it.
    Paired,
    /// The finish found no pairing: a device ticket tells.
    Settle(chord_link::account_crypto::wire::Id),
    /// It could not tell yet.
    Retry,
    /// The pairing is over, and what was kept goes.
    End(Ended),
    /// The phone is out of the account.
    Removed,
}

/// How a finish is told.
enum Finish {
    /// Called again, as after a restart.
    Resume,
    /// Settled by asking for a device ticket, for the pairing with this id.
    Settle(chord_link::account_crypto::wire::Id),
}

impl Shared {
    /// Reads what the phone keeps, as the app starts or the person tries
    /// again: a pairing to finish is finished again, a paired phone follows
    /// its account, and a removal or a wipe an ended app left is done.
    fn read(self: &Arc<Self>, run: u64, account: &Arc<Account>) {
        match account.store.phone_cancelling() {
            Ok(true) => {
                lock(&self.state).cancelled = true;
                self.set_view(Some(run), View::Cancelling);
                let (shared, account) = (Arc::clone(self), Arc::clone(account));
                std::thread::spawn(move || shared.undo(run, &account));
                return;
            }
            Err(_) => {
                self.set_view(
                    Some(run),
                    View::Stuck {
                        trouble: Trouble::Unreadable,
                    },
                );
                return;
            }
            Ok(false) => {}
        }
        match account.store.phone_unwiped() {
            Ok(true) => {
                self.set_view(
                    Some(run),
                    View::Stuck {
                        trouble: Trouble::Unwiped,
                    },
                );
                return;
            }
            Err(_) => {
                self.set_view(
                    Some(run),
                    View::Stuck {
                        trouble: Trouble::Unreadable,
                    },
                );
                return;
            }
            Ok(false) => {}
        }
        if signing_out(account.store.folder()) {
            return self.finish_sign_out(run, account);
        }
        if leaving(account.store.folder()) {
            return self.wipe_then(run, account, Some(Ended::Removed));
        }
        match account.store.load() {
            Ok(None) => {
                let left = lock(&self.state).left.take();
                self.wipe_then(run, account, left);
            }
            Ok(Some(record)) if record.needs_setup() => self.ended(run, Ended::KeyChanged),
            Ok(Some(record)) if record.phone_finish().is_some() => {
                lock(&self.state).may_keep = true;
                self.set_view(Some(run), View::Finishing { trouble: false });
                let (shared, account) = (Arc::clone(self), Arc::clone(account));
                std::thread::spawn(move || shared.finish(run, &account, Finish::Resume, None, 0));
            }
            Ok(Some(record))
                if record.key().is_some()
                    && record.device_keys().is_some()
                    && record.device().is_some() =>
            {
                self.paired(run, account);
            }
            // Its keys were dropped as the account refused it, and the app
            // ended before it wiped the rest.
            Ok(Some(_)) => self.removed(run, account),
            Err(error) => {
                eprintln!("chord-phone: the account's record did not read: {error}");
                let trouble = match error {
                    StoreError::Corrupt(_) | StoreError::Missing(_) => Trouble::Damaged,
                    StoreError::Newer(..) => Trouble::Newer,
                    _ => Trouble::Unreadable,
                };
                self.set_view(Some(run), View::Stuck { trouble });
            }
        }
    }

    fn next_run(&self) -> u64 {
        let mut state = lock(&self.state);
        state.run += 1;
        state.run
    }

    /// Moves to `view` and tells it, while `run` is still the one under
    /// way, or whatever runs when it is none. Answers whether it moved.
    fn set_view(&self, run: Option<u64>, view: View) -> bool {
        let seen = {
            let mut state = lock(&self.state);
            if run.is_some_and(|run| run != state.run) {
                return false;
            }
            if state.cancelled
                && !matches!(
                    view,
                    View::Unpaired { .. } | View::Cancelling | View::Stuck { .. }
                )
            {
                return false;
            }
            if matches!(
                view,
                View::Unpaired { .. } | View::Paired { .. } | View::Stuck { .. }
            ) {
                state.may_keep = false;
                state.cancelled = false;
            }
            if state.view == view {
                return true;
            }
            state.show(view)
        };
        (self.told)(&seen);
        true
    }

    /// Counts the wakes so far. It is read before a try, so a wake that
    /// comes during the try ends the wait after it.
    fn wakes(&self) -> u64 {
        lock(&self.state).wakes
    }

    /// Waits `wait`, or less when woken since `wakes` was read. Answers
    /// whether `run` is still the one under way.
    fn wait(&self, run: u64, wakes: u64, wait: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .woken
            .wait_timeout_while(state, wait, |state| {
                state.wakes == wakes && state.run == run
            })
            .unwrap_or_else(PoisonError::into_inner);
        state.run == run
    }

    fn is_run(&self, run: u64) -> bool {
        lock(&self.state).run == run
    }

    /// Polls a pairing every [`Timing::poll`] until it is paired, ends or
    /// is cancelled. Once the desktop's answer is kept the phone holds the
    /// account's key, so whatever the poll came to is left to
    /// [`Shared::finish`]. A cancel during a poll is undone by this worker
    /// once the poll is back, whatever it came to.
    fn poll(self: Arc<Self>, run: u64, account: &Arc<Account>, mut joining: Joining) {
        let name = lock(&self.state).name.clone();
        let mut wakes = self.wakes();
        loop {
            if !self.wait(run, wakes, self.timing.poll) || !self.polling(run) {
                return;
            }
            wakes = self.wakes();
            let polled = joining.poll(&account.api, &account.store);
            if self.polled(joining.kept()) {
                drop(joining);
                return self.undo(run, account);
            }
            if joining.kept() {
                return match polled {
                    Ok(Status::Paired(paired)) => self.paired_as(run, account, &paired),
                    Ok(_) => self.finish(run, account, Finish::Resume, None, wakes),
                    Err(error) => {
                        self.set_view(Some(run), View::Finishing { trouble: false });
                        let how = match error {
                            Error::FinishUnsettled => Finish::Settle(*joining.pairing()),
                            _ => Finish::Resume,
                        };
                        drop(joining);
                        self.finish(run, account, how, Some(error), wakes)
                    }
                };
            }
            if !self.is_run(run) {
                return;
            }
            let view = match polled {
                Ok(Status::Waiting) => View::Joined {
                    digits: None,
                    desktop: None,
                    phone: name.clone(),
                    trouble: false,
                },
                Ok(Status::Compare { digits, desktop }) => View::Joined {
                    digits: Some(digits),
                    desktop: Some(shown_name(&desktop)),
                    phone: name.clone(),
                    trouble: false,
                },
                // Only a kept answer is paired.
                Ok(Status::Paired(_)) => continue,
                Err(error) if passing(&error) => {
                    let mut view = self.current();
                    if let View::Joined { trouble, .. } = &mut view {
                        *trouble = true;
                    }
                    view
                }
                Err(error) => {
                    eprintln!("chord-phone: the pairing ended: {error}");
                    // Nothing is kept before the answer, so whatever a keep
                    // that failed part of the way left goes.
                    if !matches!(account.store.load(), Ok(None)) && !discard_attempt(&account.store)
                    {
                        return self.finish(run, account, Finish::Resume, Some(error), wakes);
                    }
                    self.set_view(
                        Some(run),
                        View::Unpaired {
                            ended: Some(ended(&error)),
                        },
                    );
                    return;
                }
            };
            self.set_view(Some(run), view);
        }
    }

    fn current(&self) -> View {
        lock(&self.state).view.clone()
    }

    /// A poll that may keep the answer starts, while `run` is under way.
    fn polling(&self, run: u64) -> bool {
        let mut state = lock(&self.state);
        if state.run != run {
            return false;
        }
        state.may_keep = true;
        true
    }

    /// A poll is back, `kept` saying whether the answer is kept now.
    /// Answers whether the person cancelled meanwhile.
    fn polled(&self, kept: bool) -> bool {
        let mut state = lock(&self.state);
        if !kept && !state.cancelled {
            state.may_keep = false;
        }
        state.cancelled
    }

    fn cancelled(&self) -> bool {
        lock(&self.state).cancelled
    }

    /// Undoes a pairing the person cancelled while its answer may be kept:
    /// the phone removes itself from the account and wipes what it kept,
    /// and is told Unpaired only once nothing is kept. A wipe that fails
    /// retains the cancellation intent and waits for Try again.
    fn undo(self: &Arc<Self>, run: u64, account: &Arc<Account>) {
        let removed = matches!(
            phone::remove_replacement(&account.client),
            Ok(())
                | Err(account_api::Error::DeviceRemoved | account_api::Error::SignedOutEverywhere)
        );
        match account.store.finish_phone_replacement(false) {
            Ok(false) => {}
            Ok(true) if account.store.phone_cancelled().is_ok() => {
                lock(&self.state).cancelled = false;
                return self.ended(
                    run,
                    if removed {
                        Ended::Cancelled
                    } else {
                        Ended::CancelOffline
                    },
                );
            }
            _ => {
                self.set_view(
                    Some(run),
                    View::Stuck {
                        trouble: Trouble::Unreadable,
                    },
                );
                return;
            }
        }
        let ended = if matches!(account.store.load(), Ok(None)) {
            lock(&self.state).left.take()
        } else {
            match account.client.sign_out(UnkeptKey::Delete) {
                Ok(result) if result.removed => None,
                Ok(_) => Some(Ended::SignOutOffline),
                Err(error) => {
                    eprintln!("chord-phone: the cancelled pairing did not sign out: {error}");
                    Some(Ended::SignOutOffline)
                }
            }
        };
        if wipe(&account.store) && account.store.phone_cancelled().is_ok() {
            self.set_view(Some(run), View::Unpaired { ended });
        } else {
            lock(&self.state).left = ended;
            self.set_view(
                Some(run),
                View::Stuck {
                    trouble: Trouble::Unwiped,
                },
            );
        }
    }

    /// Tells a finish that was kept, until it is told: paired, or ended.
    /// `first` is what the call before this one came to, made once the
    /// wakes counted `wakes`. While the phone
    /// holds the account's key the page is told Finishing, and every try
    /// that cannot tell yet is made again after a wait that grows. A finish
    /// that ends wipes what was kept before the page is told it ended, and
    /// stays on Finishing while the wipe fails.
    fn finish(
        self: &Arc<Self>,
        run: u64,
        account: &Arc<Account>,
        mut how: Finish,
        mut first: Option<Error>,
        mut wakes: u64,
    ) {
        let mut tries = 0;
        let mut ending = None;
        loop {
            if self.cancelled() {
                return self.undo(run, account);
            }
            if first.is_none() {
                wakes = self.wakes();
            }
            let outcome = match ending {
                Some(ended) => Outcome::End(ended),
                None => match &how {
                    Finish::Resume => {
                        let resumed = match first.take() {
                            Some(error) => Err(error),
                            None => phone::resume(&account.api, &account.store),
                        };
                        match resumed {
                            Ok(Some(paired)) => return self.paired_as(run, account, &paired),
                            // Settled meanwhile: the store says where the
                            // phone is.
                            Ok(None) => settled(&account.store),
                            Err(Error::FinishUnsettled) => match kept_pairing(&account.store) {
                                Ok(Some(pairing)) => Outcome::Settle(pairing),
                                Ok(None) => settled(&account.store),
                                Err(()) => Outcome::Retry,
                            },
                            Err(error) => after_the_keep(&error),
                        }
                    }
                    Finish::Settle(pairing) => {
                        let told = match first.take() {
                            Some(Error::FinishUnsettled) | None => {
                                phone::settle_by_ticket(&account.store, &account.client, pairing)
                            }
                            Some(error) => Err(error),
                        };
                        match told {
                            Ok(true) => settled(&account.store),
                            Ok(false) => Outcome::End(Ended::Unfinished),
                            Err(error) => match ticket_says(&error) {
                                Some(outcome) => outcome,
                                None if dropped(&account.store) => Outcome::Removed,
                                None => Outcome::Retry,
                            },
                        }
                    }
                },
            };
            if self.cancelled() {
                return self.undo(run, account);
            }
            match outcome {
                Outcome::Paired => return self.paired(run, account),
                Outcome::Removed => return self.removed(run, account),
                Outcome::Settle(pairing) => {
                    how = Finish::Settle(pairing);
                    continue;
                }
                Outcome::End(ended) => {
                    if discard_attempt(&account.store) {
                        return self.ended(run, ended);
                    }
                    ending = Some(ended);
                }
                Outcome::Retry => {}
            }
            self.set_view(Some(run), View::Finishing { trouble: true });
            if !self.wait(run, wakes, self.timing.wait_after(tries)) {
                return;
            }
            tries += 1;
        }
    }

    fn ended(&self, run: u64, ended: Ended) {
        self.set_view(Some(run), View::Unpaired { ended: Some(ended) });
    }

    /// Paired, as the finish said.
    fn paired_as(self: &Arc<Self>, run: u64, account: &Arc<Account>, paired: &Paired) {
        let login = Some(paired.login.clone()).filter(|login| !login.is_empty());
        self.follow(run, account, login);
    }

    /// Paired, as the store keeps it.
    fn paired(self: &Arc<Self>, run: u64, account: &Arc<Account>) {
        let login = account
            .store
            .load()
            .ok()
            .flatten()
            .and_then(|record| record.profile().and_then(|profile| profile.login.clone()));
        self.follow(run, account, login);
    }

    fn follow(self: &Arc<Self>, run: u64, account: &Arc<Account>, login: Option<String>) {
        let waiting = match account.store.phone_confirmation() {
            Ok(false) => None,
            Ok(true) => Some(View::Confirm),
            Err(_) => Some(View::Stuck {
                trouble: Trouble::Unreadable,
            }),
        };
        if let Some(view) = waiting {
            if !self.set_view(Some(run), view) && self.cancelled() {
                self.undo(run, account);
            }
            return;
        }
        let record = account.store.load().ok().flatten();
        // Keep cancellation and acceptance mutually exclusive. Until the
        // paired view wins, cancellation can restore the paused account.
        let (name, seen) = {
            let mut state = lock(&self.state);
            if state.run != run {
                return;
            }
            if state.cancelled {
                drop(state);
                return self.undo(run, account);
            }
            if account.store.finish_phone_replacement(true).is_err() {
                drop(state);
                self.set_view(
                    Some(run),
                    View::Stuck {
                        trouble: Trouble::Unreadable,
                    },
                );
                return;
            }
            if let Some(record) = record {
                self.follower.prepare(run, record.id());
            }
            state.may_keep = false;
            (state.name.clone(), state.show(View::Paired { login }))
        };
        (self.told)(&seen);
        let shared = Arc::downgrade(self);
        let kept = account.clone();
        // Leaving waits for following to stop, so it is not done on a
        // thread of following's.
        let gone: Gone = Arc::new(move |why| {
            if let Some(shared) = Weak::upgrade(&shared) {
                let kept = kept.clone();
                std::thread::spawn(move || match why {
                    Interruption::Removed => shared.removed(run, &kept),
                    Interruption::KeyChanged => {
                        if !matches!(kept.store.load(), Ok(Some(record)) if record.needs_setup()) {
                            return;
                        }
                        let paused = {
                            let mut state = lock(&shared.state);
                            if state.run != run || !matches!(state.view, View::Paired { .. }) {
                                return;
                            }
                            // Retire callbacks from this account before stopping its writers.
                            state.run += 1;
                            state.run
                        };
                        shared.follower.pause();
                        shared.ended(paused, Ended::KeyChanged);
                    }
                });
            }
        });
        self.follower.follow(account.client.clone(), name, gone);
    }

    /// The phone was removed from its account, or left out of a new key:
    /// it stops following and wipes everything it keeps, its keys and the
    /// account's records with them.
    fn removed(&self, run: u64, account: &Arc<Account>) {
        if !self.is_run(run) {
            return;
        }
        let folder = account.store.folder();
        if let Err(error) = std::fs::write(folder.join(LEAVING), b"") {
            eprintln!("chord-phone: the removal was not noted: {error}");
        }
        self.wipe_then(run, account, Some(Ended::Removed));
    }

    /// Stops every account writer before the client removes its keys.
    fn finish_sign_out(&self, run: u64, account: &Arc<Account>) {
        if !self.follower.stop() {
            self.set_view(
                Some(run),
                View::Stuck {
                    trouble: Trouble::Unwiped,
                },
            );
            return;
        }
        let ended = {
            let _calling = account.calls.lock();
            let _exclusive = account.media.write();
            chord_link::account_inbox::unregister(&account.client);
            match account.client.sign_out(UnkeptKey::Delete) {
                Ok(result) if result.removed => Ended::SignedOut,
                Ok(_) => Ended::SignOutOffline,
                Err(_) => {
                    self.set_view(
                        Some(run),
                        View::Stuck {
                            trouble: Trouble::Unwiped,
                        },
                    );
                    return;
                }
            }
        };
        self.wipe_then(run, account, Some(ended));
    }

    /// Wipes what the phone keeps, then tells the page it is in no
    /// account, `ended` saying why, or that it is stuck when the wipe
    /// failed, keeping `ended` for the try after.
    fn wipe_then(&self, run: u64, account: &Arc<Account>, ended: Option<Ended>) {
        let stopped = self.follower.stop();
        let _calling = account.calls.lock();
        let _exclusive = account.media.write();
        if stopped && self.follower.clear_record() && wipe(&account.store) {
            let _ = std::fs::remove_file(account.store.folder().join(LEAVING));
            self.set_view(Some(run), View::Unpaired { ended });
        } else {
            lock(&self.state).left = ended;
            self.set_view(
                Some(run),
                View::Stuck {
                    trouble: Trouble::Unwiped,
                },
            );
        }
    }
}

/// The platform's keychain, shared by the stores made over it.
pub struct SharedKeychain(pub Arc<dyn Keychain>);

impl Keychain for SharedKeychain {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
        self.0.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
        self.0.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        self.0.delete(name)
    }

    fn clear_service(&self, retain: &[&str]) -> Option<Result<(), KeychainError>> {
        self.0.clear_service(retain)
    }

    fn item_limit(&self) -> usize {
        self.0.item_limit()
    }
}

/// The file that notes the phone is leaving its account, until the wipe
/// is done.
const LEAVING: &str = AccountStore::PHONE_LEAVING;

fn signing_out(folder: &Path) -> bool {
    std::fs::read(folder.join(LEAVING)).is_ok_and(|intent| intent == b"sign-out")
}

/// Whether an app that ended left a removal unfinished.
pub(crate) fn leaving(folder: &Path) -> bool {
    folder.join(LEAVING).exists()
}

/// Deletes everything the phone keeps of an account: the synced records
/// and what the relay client kept, whole or half written, and then the
/// store's record and keys. Answers whether all of it is gone.
pub fn wipe(store: &AccountStore) -> bool {
    #[cfg(target_os = "android")]
    crate::background_android::sync(true);
    let mut gone = true;
    for file in kept_files(store.folder()) {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                eprintln!("chord-phone: a file of the account was not deleted: {error}");
                gone = false;
            }
        }
    }
    if let Err(error) = store.wipe_phone() {
        eprintln!("chord-phone: the account's record was not wiped: {error}");
        gone = false;
    }
    gone && matches!(store.load(), Ok(None))
}

fn discard_attempt(store: &AccountStore) -> bool {
    match store.finish_phone_replacement(false) {
        Ok(true) => true,
        Ok(false) => wipe(store),
        Err(_) => false,
    }
}

/// Where a settled finish left the phone: paired with what the store
/// keeps, or in no account.
fn settled(store: &AccountStore) -> Outcome {
    match store.load() {
        Ok(Some(record)) if record.key().is_some() && record.device_keys().is_some() => {
            Outcome::Paired
        }
        Ok(_) => Outcome::End(Ended::Unfinished),
        Err(_) => Outcome::Retry,
    }
}

/// The pairing whose finish the store keeps.
fn kept_pairing(store: &AccountStore) -> Result<Option<chord_link::account_crypto::wire::Id>, ()> {
    store
        .load()
        .map(|record| record.and_then(|record| record.phone_finish().map(|kept| kept.pairing)))
        .map_err(|_| ())
}

/// What a finish that failed after the answer was kept comes to: tried
/// again while a later call may get past it, and over when the account
/// said no or what it said did not check out.
fn after_the_keep(error: &Error) -> Outcome {
    match error {
        error if passing(error) => Outcome::Retry,
        Error::Store(_) => Outcome::Retry,
        error => {
            eprintln!("chord-phone: the pairing did not finish: {error}");
            Outcome::End(ended(error))
        }
    }
}

/// What a device ticket's refusal says of a finish being settled: the
/// account needs a later Chord, or signed the phone out.
fn ticket_says(error: &Error) -> Option<Outcome> {
    use account_signin::Error as Signin;
    match error {
        Error::Ticket(Signin::SignedOut) => Some(Outcome::Removed),
        Error::Ticket(Signin::Refused(code)) if code == "signed_out" => Some(Outcome::Removed),
        Error::Ticket(Signin::Refused(code)) if code == "upgrade_required" => {
            Some(Outcome::End(Ended::TooOld))
        }
        _ => None,
    }
}

/// The files the phone keeps of its account beside the store, and the
/// half-written copies each is saved through.
fn kept_files(folder: &Path) -> Vec<PathBuf> {
    [
        folder.join("records.json"),
        folder.join(chord_link::account_inbox::FILE),
        folder.join(chord_link::account_hints::FILE),
        map_path(folder),
        removals_path(folder),
    ]
    .into_iter()
    .flat_map(|file| {
        let partial = file.with_extension("json.partial");
        [file, partial]
    })
    .collect()
}

/// Whether the phone's keys are gone from the store, as when the account
/// refused it.
fn dropped(store: &AccountStore) -> bool {
    match store.load() {
        Ok(Some(record)) => record.device_keys().is_none(),
        Ok(None) => true,
        Err(_) => false,
    }
}

/// The platform the phone tells the account it is.
fn this_platform() -> AccountPlatform {
    if cfg!(target_os = "ios") {
        AccountPlatform::Ios
    } else {
        AccountPlatform::Android
    }
}

/// A desktop's name as the phone shows it: what the desktop says it is
/// called, with nothing in it that is drawn as something else or not at
/// all, its spaces single, cut to [`DESKTOP_NAME_LONGEST`] characters, and
/// "your desktop" for a name with nothing left.
fn shown_name(name: &str) -> String {
    let drawn: String = name
        .chars()
        .filter_map(|c| {
            if c.is_control() || c.is_whitespace() || matches!(c, '\u{2028}' | '\u{2029}') {
                Some(' ')
            } else if hidden(c) {
                None
            } else {
                Some(c)
            }
        })
        .collect();
    let words = drawn.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return "your desktop".into();
    }
    if words.chars().count() <= DESKTOP_NAME_LONGEST {
        return words;
    }
    let cut: String = words.chars().take(DESKTOP_NAME_LONGEST - 1).collect();
    format!("{}…", cut.trim_end())
}

/// A character drawn as something else or not at all: a format character,
/// such as a bidirectional override or isolate or a zero-width space, and
/// any other character Unicode leaves undrawn. These are Unicode 16's Cf
/// and Default_Ignorable_Code_Point, as the desktop's own check has them.
fn hidden(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x034F
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

/// Whether a later call may get past `error`: the account could not be
/// reached, or asked the phone to wait.
fn passing(error: &Error) -> bool {
    matches!(
        error,
        Error::Api(
            account_api::Error::Unreachable(_)
                | account_api::Error::Server(_)
                | account_api::Error::RateLimited { .. }
        )
    )
}

/// Why a pairing under way ended, for the page.
fn ended(error: &Error) -> Ended {
    match error {
        Error::KeyRefused | Error::OtherAccount => Ended::ResetRequired,
        Error::AccountRestarted => Ended::AccountRestarted,
        Error::Cancelled => Ended::Cancelled,
        Error::Expired | Error::UnknownCode => Ended::Expired,
        Error::Refused | Error::AlreadyJoined => Ended::Refused,
        Error::DeviceLimit => Ended::DeviceLimit,
        Error::TooOld { .. } => Ended::TooOld,
        Error::Message(_)
        | Error::CommitmentMismatch
        | Error::OtherJoin
        | Error::Changed
        | Error::Api(account_api::Error::Invalid(_)) => Ended::Broken,
        Error::Store(_) => Ended::Failed,
        _ => Ended::Failed,
    }
}

/// The words for a code that did not lead to a pairing.
fn entering(error: &Error) -> Failure {
    Failure::new(match error {
        Error::BadCode => {
            "That is not a pairing code. It is the eight letters and digits under the code on your desktop."
        }
        Error::UnknownCode | Error::Expired => {
            "That code is not known or has run out. Add a phone again on your desktop for a new one."
        }
        Error::AlreadyJoined => {
            "Another phone used that code first. Add a phone again on your desktop for a new one."
        }
        Error::OtherIssuer => "That code is for another Chord account service than this app's.",
        Error::CommitmentMismatch | Error::Message(_) => {
            "That code did not check out. Add a phone again on your desktop for a new one."
        }
        Error::TooOld { .. } => "Your account needs a newer Chord on this phone.",
        Error::DeviceLimit => {
            "Your account has as many devices as it may. Remove one on a desktop first."
        }
        Error::AlreadyPaired => "This phone is already in an account.",
        error if passing(error) => {
            "Chord could not reach your account. Check the network and try again."
        }
        _ => "The pairing did not go through. Try again with a new code.",
    })
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod tests;
