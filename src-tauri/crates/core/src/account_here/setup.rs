//! Setting the account up on this machine and bringing the next ones in.
//!
//! The first machine makes the account's keys by itself when the account
//! has none (see [`Inner::try_settle_keys`]) and holds the account key
//! until the user has kept it. A machine that is not set up joins by
//! typing the account key or through a pairing it starts here: the code
//! shows in the overview and the pairing is read every
//! [`PAIRS_EVERY_MS`] until it ends, or until [`JOINING_TRIES`] reads in a
//! row were refused. Failing to reach the account, or the server failing,
//! counts for nothing, and the pairing goes on until it expires. Once the
//! seal opened the code is dropped from the overview, and registering is
//! tried until it succeeds or is refused once.
//! A machine that holds the keys reads the requests to join when the feed
//! has pairing changes (it is read on focus), and every [`PAIRS_EVERY_MS`]
//! while one waits or one it answered has not ended; it approves one with
//! the code or says "Not me". It also makes a new account key for the
//! machines the user confirms.
//!
//! The pairings are looked at from the watcher, on a thread of their own
//! so that no network call holds the slot.

use std::fmt;
use std::thread;

use serde::Serialize;
use zeroize::Zeroizing;

use super::{platform_name, AccountHere, Inner, Overview};
use crate::account_crypto::key::KeyTextError;
use crate::account_crypto::rotation::LeftOut;
use crate::account_crypto::wire::{Id, Pairing};
use crate::account_join::{self, approve, Joining, Status as JoinStatus};
use crate::account_keys::{self, new_key, ThisDevice};

/// How often a pairing is read while it waits, in milliseconds.
pub const PAIRS_EVERY_MS: u64 = 3_000;
/// How many reads of a pairing this machine started may fail in a row
/// before it stops, with the last error shown.
pub const JOINING_TRIES: u32 = 3;

/// What this machine knows of pairings and of a new key being made.
#[derive(Default)]
pub(super) struct Pairs {
    /// The pairing this machine started, taken out while it is read.
    joining: Option<Box<Joining>>,
    /// Moves when a pairing is started, cancelled or reset, so one read
    /// meanwhile is not put back.
    joining_generation: u64,
    /// The reads of the pairing in a row that failed.
    joining_failures: u32,
    joining_view: Option<JoiningView>,
    /// The pairings waiting for an answer, as last read.
    requests: Vec<Pairing>,
    /// The answers given here in this run, until dismissed.
    answers: Vec<AnswerView>,
    /// The engine's count of pairing changes when the pairings were last
    /// read; none is 0.
    changes: Option<u64>,
    read_at: Option<u64>,
    polled_at: Option<u64>,
    /// A look at the pairings is under way.
    busy: bool,
    plan: Option<new_key::Plan>,
}

/// A code as the overview carries it. Its `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Code(pub(super) String);

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        drop(Zeroizing::new(std::mem::take(&mut self.0)));
    }
}

/// Where a pairing this machine started stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JoiningStatus {
    Waiting,
    /// The code was taken and the seal opened: this machine is
    /// registering.
    Joining,
    Mismatch,
    Declined,
    Expired,
    /// Reading the pairing was refused [`JOINING_TRIES`] times in a row,
    /// or registering after the seal opened was refused, and it stopped.
    Failed,
}

/// The pairing this machine started, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoiningView {
    pub status: JoiningStatus,
    /// The code, as two groups of three digits, while it waits.
    pub code: Option<Code>,
    /// When it runs out, in seconds since the Unix epoch.
    pub expires: u64,
    /// Why it stopped, once [`JoiningStatus::Failed`].
    pub error: Option<String>,
}

/// A machine asking to join, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestView {
    pub pairing: String,
    pub platform: String,
    pub version: String,
    /// Seconds since the Unix epoch, as the server says.
    pub created: u64,
    pub expires: u64,
}

/// Where an answer given here stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AnswerState {
    /// Approved, and not ended yet.
    Waiting,
    Joined,
    /// The server says it joined and no certificate for it verifies.
    Unverified,
    Mismatch,
    Declined,
    Expired,
    /// "Not me" was said.
    NotMe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerView {
    pub pairing: String,
    pub state: AnswerState,
    /// The new machine's name, once it joined and was listed.
    pub label: Option<String>,
    /// After "Not me", the pairing may have been answered: a new account
    /// key is suggested.
    pub suggest_new_key: bool,
}

/// Why a typed account key was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyRefused {
    /// Not shaped like an account key. Nothing was sent.
    Shape,
    /// A character was mistyped. Nothing was sent.
    Checksum,
    /// An account key, not this account's.
    WrongKey,
    OlderKey,
    /// The account's keys are not the ones this machine trusts.
    Reset,
    /// This machine is setting up the account's keys.
    Pending,
}

/// What typing the account key did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum KeyJoin {
    Joined { overview: Box<Overview> },
    Refused { why: KeyRefused },
}

/// Why a machine gets no new key, as the window words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LeftOutWhy {
    Certificate,
    Removed,
    /// Removed by a removal this machine cannot verify.
    RemovedUnverified,
    ByUser,
}

/// One machine a new key goes to or leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanMachineView {
    pub id: String,
    pub label: Option<String>,
    /// The time in its certificate, in seconds since the Unix epoch.
    pub added: u64,
    pub current: bool,
    pub left_out: Option<LeftOutWhy>,
    pub device_proof: bool,
}

/// What making a new key did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum NewKeyMade {
    /// Made and kept; the overview says the key waits to be shown.
    Made { overview: Box<Overview> },
    /// The machines changed meanwhile and nothing was kept: the list again.
    Changed { machines: Vec<PlanMachineView> },
}

fn machine_views(plan: &new_key::Plan) -> Vec<PlanMachineView> {
    plan.machines
        .iter()
        .map(|machine| PlanMachineView {
            id: machine.id.to_string(),
            label: machine.label.as_ref().map(|label| label.to_string()),
            added: machine.added,
            current: machine.current,
            device_proof: plan.device_proof,
            left_out: machine.left_out.map(|why| match why {
                LeftOut::Certificate => LeftOutWhy::Certificate,
                LeftOut::Removed if machine.unverified => LeftOutWhy::RemovedUnverified,
                LeftOut::Removed => LeftOutWhy::Removed,
                LeftOut::ByUser => LeftOutWhy::ByUser,
            }),
        })
        .collect()
}

/// Whether reading or finishing a pairing was refused, rather than not
/// reaching the account or the server failing, which a later read may get
/// past.
fn lasting(error: &account_join::Error) -> bool {
    use crate::account_api::Error as Api;
    let api = match error {
        account_join::Error::Api(api) => api,
        account_join::Error::Devices(crate::account_devices::Error::Api(api)) => api,
        _ => return true,
    };
    !matches!(
        api,
        Api::Unreachable(_) | Api::Server(_) | Api::RateLimited { .. }
    )
}

fn id_of(text: &str) -> Result<Id, String> {
    text.parse().map_err(|_| "not a pairing's id".to_string())
}

impl AccountHere {
    /// The account key in its written form, for the window to show once
    /// the operating system has asked who is there.
    pub fn key_text(&self) -> Result<Option<Zeroizing<String>>, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let account = inner.account()?;
        account_keys::show::key_text(&inner.wiring()?.store, &account)
            .map_err(|error| error.to_string())
    }

    /// The account key made here in its written form, while it waits to be
    /// shown, for the window to show once the operating system has asked
    /// who is there; none once the user has kept it.
    pub fn key_to_show(&self) -> Result<Option<Zeroizing<String>>, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let account = inner.account()?;
        account_keys::show::key_to_show(&inner.wiring()?.store, &account)
            .map_err(|error| error.to_string())
    }

    /// The user has kept the account key.
    pub fn key_kept(&self) -> Result<Overview, String> {
        let inner = &self.inner;
        let account = inner.account()?;
        account_keys::show::key_kept(&inner.wiring()?.store, &account)
            .map_err(|error| error.to_string())?;
        inner.read()?;
        inner.poke();
        Ok(inner.overview())
    }

    /// Joins with the account key the user typed.
    pub fn join_with_key(&self, typed: &str) -> Result<KeyJoin, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let wiring = inner.wiring()?;
        let _life = inner.life();
        let keys = inner
            .slot()
            .not_held
            .clone()
            .ok_or("this machine is not joining an account")?;
        let joined = account_join::join_with_key(
            &wiring.client,
            typed,
            &keys,
            &inner.machine_name(),
            account_keys::this_platform(),
        );
        let why = match joined {
            Ok(()) => {
                inner.joined()?;
                return Ok(KeyJoin::Joined {
                    overview: Box::new(inner.overview()),
                });
            }
            Err(account_join::Error::Malformed(KeyTextError::Checksum)) => KeyRefused::Checksum,
            Err(account_join::Error::Malformed(_)) => KeyRefused::Shape,
            Err(account_join::Error::OlderKey) => KeyRefused::OlderKey,
            Err(account_join::Error::WrongKey) => KeyRefused::WrongKey,
            Err(account_join::Error::Reset) => KeyRefused::Reset,
            Err(account_join::Error::KeysPending) => KeyRefused::Pending,
            Err(error) => return Err(error.to_string()),
        };
        Ok(KeyJoin::Refused { why })
    }

    /// Starts a pairing to join with, in place of any started before.
    /// While too many did not join, nothing starts and the overview says
    /// until when.
    pub fn pair_start(&self) -> Result<Overview, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let wiring = inner.wiring()?;
        let keys = inner
            .slot()
            .not_held
            .clone()
            .ok_or("this machine is not joining an account")?;
        let now = inner.time.now() / 1_000;
        let started =
            account_join::start_pairing(&wiring.client, &keys, account_keys::this_platform(), now);
        inner.read()?;
        let joining = match started {
            Ok(joining) => joining,
            Err(account_join::Error::TooManyPairings { .. }) => {
                inner.poke();
                return Ok(inner.overview());
            }
            Err(error) => return Err(error.to_string()),
        };
        {
            let mut slot = inner.slot();
            let pairs = &mut slot.pairs;
            pairs.joining_generation += 1;
            pairs.joining_failures = 0;
            pairs.joining_view = Some(JoiningView {
                status: JoiningStatus::Waiting,
                code: Some(Code(joining.code().to_string())),
                expires: joining.expires(),
                error: None,
            });
            pairs.joining = Some(Box::new(joining));
            pairs.polled_at = Some(inner.time.now());
        }
        inner.poke();
        Ok(inner.overview())
    }

    /// Ends the pairing this machine started, or forgets how it ended.
    pub fn pair_cancel(&self) -> Overview {
        {
            let mut slot = self.inner.slot();
            let pairs = &mut slot.pairs;
            pairs.joining_generation += 1;
            pairs.joining = None;
            pairs.joining_view = None;
        }
        self.inner.poke();
        self.inner.overview()
    }

    /// "I have lost my key": resets the account and sets it up again from
    /// this machine, whose new key then waits to be shown.
    pub fn reset_account(&self) -> Result<Overview, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let wiring = inner.wiring()?;
        let _life = inner.life();
        let api = wiring.api()?;
        let id = wiring.client.device().map_err(|error| error.to_string())?;
        let name = inner.machine_name();
        let device = ThisDevice {
            id,
            name: &name,
            platform: account_keys::this_platform(),
        };
        account_keys::reset(&api, &wiring.client, &device).map_err(|error| error.to_string())?;
        {
            let mut slot = inner.slot();
            slot.not_held = None;
            slot.pairs.joining_generation += 1;
            slot.pairs.joining = None;
            slot.pairs.joining_view = None;
            slot.phone = super::phones::Adding::default();
        }
        inner.read()?;
        inner.settle_keys()?;
        Ok(inner.overview())
    }

    /// Approves the request `pairing` with the code the user typed.
    pub fn approve_request(&self, pairing: &str, code: &str) -> Result<Overview, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let wiring = inner.wiring()?;
        let id = id_of(pairing)?;
        let request = inner.request(&id)?;
        approve::approve(&wiring.client, &request, code, inner.time.now() / 1_000)
            .map_err(|error| error.to_string())?;
        inner.answered(&id, AnswerState::Waiting, false);
        Ok(inner.overview())
    }

    /// "Not me" to the request `pairing`.
    pub fn not_me(&self, pairing: &str) -> Result<Overview, String> {
        let inner = &self.inner;
        let wiring = inner.wiring()?;
        let id = id_of(pairing)?;
        let request = inner.request(&id)?;
        let said = approve::not_me(&wiring.client, &request).map_err(|error| error.to_string())?;
        inner.answered(&id, AnswerState::NotMe, said.suggest_new_key);
        Ok(inner.overview())
    }

    /// Forgets the answer to `pairing` once its end was seen.
    pub fn dismiss_answer(&self, pairing: &str) -> Overview {
        self.inner
            .slot()
            .pairs
            .answers
            .retain(|answer| answer.pairing != pairing);
        self.inner.poke();
        self.inner.overview()
    }

    /// The machines a new key would go to, for the user to confirm.
    pub fn new_key_plan(&self) -> Result<Vec<PlanMachineView>, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let plan = new_key::plan(&inner.wiring()?.client).map_err(|error| error.to_string())?;
        let machines = machine_views(&plan);
        inner.slot().pairs.plan = Some(plan);
        Ok(machines)
    }

    /// Makes a new key for the machines of the last plan but those in
    /// `take_out`. When the machines changed meanwhile nothing is kept and
    /// the answer is the list again. When a key made before landed instead,
    /// leaving out other machines, it is kept and the answer is the list
    /// as it now stands.
    pub fn new_key_make(&self, take_out: &[String]) -> Result<NewKeyMade, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let wiring = inner.wiring()?;
        let plan = inner
            .slot()
            .pairs
            .plan
            .clone()
            .ok_or("there is no list of machines to make a key for")?;
        let take_out = take_out
            .iter()
            .map(|id| id.parse().map_err(|_| "not a machine's id".to_string()))
            .collect::<Result<Vec<Id>, String>>()?;
        let _life = inner.life();
        let made = new_key::make(&wiring.client, &plan, &take_out, inner.time.now() / 1_000);
        match made {
            Ok(()) => {}
            Err(account_keys::Error::Api(crate::account_api::Error::DevicesChanged)) => {
                drop(_life);
                return Ok(NewKeyMade::Changed {
                    machines: self.new_key_plan()?,
                });
            }
            Err(account_keys::Error::MadeBefore) => {
                drop(_life);
                inner.read()?;
                inner.start()?;
                return Ok(NewKeyMade::Changed {
                    machines: self.new_key_plan()?,
                });
            }
            Err(error) => return Err(error.to_string()),
        }
        inner.slot().pairs.plan = None;
        inner.read()?;
        inner.start()?;
        Ok(NewKeyMade::Made {
            overview: Box::new(inner.overview()),
        })
    }
}

impl Inner {
    /// The account the machine is in.
    pub(super) fn account(&self) -> Result<Id, String> {
        self.slot()
            .seen
            .as_ref()
            .map(|seen| seen.account)
            .ok_or_else(|| "this machine is not signed in".to_string())
    }

    /// The machine joined: what it holds is read again and it syncs. The
    /// caller holds the life lock.
    pub(super) fn joined(&self) -> Result<(), String> {
        {
            let mut slot = self.slot();
            slot.not_held = None;
            slot.pairs.joining_generation += 1;
            slot.pairs.joining = None;
            slot.pairs.joining_view = None;
        }
        self.read()?;
        self.start()
    }

    /// The request `pairing` as last read.
    fn request(&self, pairing: &Id) -> Result<Pairing, String> {
        self.slot()
            .pairs
            .requests
            .iter()
            .find(|request| request.id == *pairing)
            .cloned()
            .ok_or_else(|| "that machine no longer asks to join".to_string())
    }

    /// Notes an answer given to `pairing`, which no longer waits.
    fn answered(&self, pairing: &Id, state: AnswerState, suggest_new_key: bool) {
        {
            let mut slot = self.slot();
            let pairs = &mut slot.pairs;
            pairs.requests.retain(|request| request.id != *pairing);
            let text = pairing.to_string();
            pairs.answers.retain(|answer| answer.pairing != text);
            pairs.answers.push(AnswerView {
                pairing: text,
                state,
                label: None,
                suggest_new_key,
            });
        }
        self.poke();
    }

    /// The pairings, for the overview.
    pub(super) fn pairs_view(&self) -> (Option<JoiningView>, Vec<RequestView>, Vec<AnswerView>) {
        let slot = self.slot();
        let requests = slot
            .pairs
            .requests
            .iter()
            .map(|request| RequestView {
                pairing: request.id.to_string(),
                platform: platform_name(request.platform),
                version: request.chord_version.clone(),
                created: request.created,
                expires: request.expires,
            })
            .collect();
        (
            slot.pairs.joining_view.clone(),
            requests,
            slot.pairs.answers.clone(),
        )
    }

    /// Looks at the pairings on a thread of its own when that is due.
    pub(super) fn look_at_pairs(self: &std::sync::Arc<Self>) {
        let now = self.time.now();
        let every = |at: Option<u64>| at.is_none_or(|at| now.saturating_sub(at) >= PAIRS_EVERY_MS);
        let (poll, read) = {
            let mut slot = self.slot();
            if slot.pairs.busy {
                return;
            }
            let poll = slot.pairs.joining.is_some() && every(slot.pairs.polled_at);
            let changes = slot.engine.as_ref().map(|engine| engine.pairing_changes());
            let pairs = &slot.pairs;
            let pending = !pairs.requests.is_empty()
                || pairs
                    .answers
                    .iter()
                    .any(|answer| answer.state == AnswerState::Waiting);
            let read = changes.is_some_and(|changes| {
                changes > pairs.changes.unwrap_or(0) || (pending && every(pairs.read_at))
            });
            if !poll && !read {
                return;
            }
            let pairs = &mut slot.pairs;
            pairs.busy = true;
            if poll {
                pairs.polled_at = Some(now);
            }
            if read {
                pairs.changes = changes;
                pairs.read_at = Some(now);
            }
            (poll, read)
        };
        let inner = self.clone();
        let spawned = thread::Builder::new()
            .name("account-pairs".into())
            .spawn(move || {
                if poll {
                    inner.poll_joining();
                }
                if read {
                    inner.read_pairs();
                }
                inner.slot().pairs.busy = false;
                inner.poke();
            });
        if spawned.is_err() {
            self.slot().pairs.busy = false;
        }
    }

    /// Reads the pairing this machine started once.
    fn poll_joining(&self) {
        let Ok(wiring) = self.wiring() else {
            return;
        };
        let (joining, generation) = {
            let mut slot = self.slot();
            (slot.pairs.joining.take(), slot.pairs.joining_generation)
        };
        let Some(mut joining) = joining else {
            return;
        };
        let polled = account_join::poll_pairing(
            &wiring.client,
            &mut joining,
            &self.machine_name(),
            account_keys::this_platform(),
            self.time.now() / 1_000,
        );
        let status = match polled {
            Ok(JoinStatus::Joined) => {
                // Taken up even after a cancel meanwhile: the machine is
                // in the account whatever the window asked since.
                let _life = self.life();
                if let Err(error) = self.joined() {
                    eprintln!("account: {error}");
                }
                return;
            }
            Ok(JoinStatus::Waiting) => Ok(None),
            Ok(JoinStatus::Mismatch) => Ok(Some(JoiningStatus::Mismatch)),
            Ok(JoinStatus::Declined) => Ok(Some(JoiningStatus::Declined)),
            Ok(JoinStatus::Expired) => Ok(Some(JoiningStatus::Expired)),
            Err(error) => Err((lasting(&error), error.to_string())),
        };
        if status == Ok(Some(JoiningStatus::Declined)) {
            let _ = self.read();
        }
        let mut slot = self.slot();
        let pairs = &mut slot.pairs;
        if pairs.joining_generation != generation {
            return;
        }
        let ended = match status {
            Ok(None) => {
                pairs.joining_failures = 0;
                None
            }
            Ok(Some(status)) => Some((status, None)),
            Err((false, _)) => None,
            Err((true, error)) => {
                pairs.joining_failures += 1;
                (joining.opened() || pairs.joining_failures >= JOINING_TRIES)
                    .then_some((JoiningStatus::Failed, Some(error)))
            }
        };
        match ended {
            None => {
                if let Some(view) = pairs.joining_view.as_mut() {
                    if joining.opened() {
                        view.status = JoiningStatus::Joining;
                        view.code = None;
                    }
                }
                pairs.joining = Some(joining);
            }
            Some((status, error)) => {
                if let Some(view) = pairs.joining_view.as_mut() {
                    view.status = status;
                    view.code = None;
                    view.error = error;
                }
            }
        }
    }

    /// Reads the pairings waiting for an answer, and how those answered
    /// here ended.
    fn read_pairs(&self) {
        let Ok(wiring) = self.wiring() else {
            return;
        };
        let Ok(api) = wiring.api() else {
            return;
        };
        let Ok(Some(record)) = wiring.store.load() else {
            return;
        };
        let this = record.device().copied();
        if let Ok(list) = api.pairings() {
            let requests: Vec<Pairing> = list
                .pairings
                .into_iter()
                .filter(|pairing| {
                    approve::Request::of(pairing).is_some()
                        && Some(pairing.joiner_device_id) != this
                        && !record.removed().contains(&pairing.joiner_device_id)
                        && !record.approvals().answered(&pairing.id)
                })
                .collect();
            let mut slot = self.slot();
            let answered: Vec<String> = slot
                .pairs
                .answers
                .iter()
                .map(|answer| answer.pairing.clone())
                .collect();
            slot.pairs.requests = requests
                .into_iter()
                .filter(|request| !answered.contains(&request.id.to_string()))
                .collect();
        }
        drop(record);
        let waiting: Vec<String> = self
            .slot()
            .pairs
            .answers
            .iter()
            .filter(|answer| answer.state == AnswerState::Waiting)
            .map(|answer| answer.pairing.clone())
            .collect();
        for pairing in waiting {
            let Ok(id) = id_of(&pairing) else {
                continue;
            };
            let state = match approve::outcome(&wiring.client, &id) {
                Ok(approve::Outcome::Waiting) | Err(_) => continue,
                Ok(approve::Outcome::Joined) => AnswerState::Joined,
                Ok(approve::Outcome::Unverified) => AnswerState::Unverified,
                Ok(approve::Outcome::Mismatch) => AnswerState::Mismatch,
                Ok(approve::Outcome::Declined) => AnswerState::Declined,
                Ok(approve::Outcome::Expired) => AnswerState::Expired,
            };
            let label = if state == AnswerState::Joined {
                let joiner = wiring
                    .store
                    .load()
                    .ok()
                    .flatten()
                    .and_then(|record| record.approvals().get(&id).map(|note| note.joiner));
                let _ = self.machines();
                joiner.and_then(|joiner| self.slot().labels.get(&joiner).cloned())
            } else {
                None
            };
            let mut slot = self.slot();
            if let Some(answer) = slot
                .pairs
                .answers
                .iter_mut()
                .find(|answer| answer.pairing == pairing)
            {
                answer.state = state;
                answer.label = label;
            }
        }
    }

    /// Whether the account has keys this machine does not hold, kept to
    /// join them.
    pub(super) fn keep_not_held(&self, keys: &account_keys::Keys) {
        let mut slot = self.slot();
        slot.not_held = match keys {
            account_keys::Keys::NotHeld(keys) => Some(keys.clone()),
            _ => None,
        };
    }
}
