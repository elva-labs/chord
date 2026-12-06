//! Continuing another machine's session here: the checks the card shows,
//! each with what continuing does about it, and continuing itself, step
//! by step with progress the window shows.
//!
//! Nothing here knows a harness. The session's harness is found by the
//! name its adapter registers under, and its conversation is the opaque
//! value the session's record carries, read only by that adapter.
//!
//! Continuing runs these steps, each told as it starts and ends:
//!
//! 1. *Conversation:* the conversation stream fetched, checked against
//!    the head the session's record published, and opened.
//! 2. *Commits:* the work snapshot fetched and checked the same way, and
//!    its bundle checked before anything touches a tree; when this
//!    repository lacks a commit the bundle is built on, a fetch from the
//!    project's remote first. A session whose work is not in the account
//!    goes on from its branch tip when the remote has it.
//! 3. *Files:* the work laid into this checkout or a new worktree (see
//!    [`crate::continue_work`]).
//! 4. *Placing:* the conversation handed to the harness's `place`.
//! 5. *Home:* this machine written as the session's home, on the version
//!    whose home is still the machine it came from.
//!
//! A step that fails or is cancelled undoes what this run did, in the
//! reverse order: the conversation unplaced, the work taken back out.
//! Cancelling is honoured between steps and between segments fetched;
//! once the home is being written it is too late to cancel. The home is
//! written only after everything else succeeded, so a session never
//! belongs to this machine with its conversation or work half placed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::conversations::unpack;
use super::streams::{fetch_stream, FetchError};
use super::{ElsewhereView, Inner, TurnThere};
use crate::account_crypto::wire::Id;
use crate::account_signin::Cancel;
use crate::account_sync::moving::{Carrying, Claim};
use crate::account_sync::Engine;
use crate::carry::{CanPlace, Carried, CarryCtx, Origin, Placed, Platform, Target};
use crate::continue_work::{self, Destination, Laid, Plan, Reuse};
use crate::work_snapshot::{LeftOutFile, DEFAULT_MAX_SNAPSHOT_BYTES};

/// How much a check weighs on continuing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Says what continuing does; nothing to weigh.
    Info,
    /// Continuing goes ahead; the button reads "Continue anyway".
    Warn,
    /// Continuing cannot start until it is dealt with.
    Refuse,
}

/// Why the session's work is not in the account to carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotCarried {
    /// Its commits not pushed and changed files were too large to carry.
    TooLarge,
    /// A commit not pushed holds a file never carried.
    HeldBack,
    /// The account removed it for space.
    Removed,
    /// No snapshot was taken there.
    None,
}

/// One check of a session from another machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum Check {
    /// A turn runs there now: continuing runs it in two places.
    RunningThere { since: Option<u64> },
    /// Its machine went quiet inside a turn.
    CutOff {
        at: Option<u64>,
        work_at: Option<u64>,
    },
    /// Files changed there after the work in the account was taken.
    NewerThere { since: u64, work_at: Option<u64> },
    /// This machine does not have the project open.
    NoProject,
    /// The harness is not installed here, or this build has none of that
    /// name.
    NoHarness { harness: Option<String> },
    /// The harness cannot carry a conversation to another machine.
    CannotCarry { harness: String },
    /// The harness account it ran under is not on this machine.
    NoAccount { account: String },
    /// Its conversation has not reached the account.
    NoConversation,
    /// The harness's word on placing a conversation of that version here.
    Version { from: String, here: String },
    /// It ran on another operating system.
    AcrossSystems { from: Platform, to: Platform },
    /// Where the work goes, and onto what branch.
    WorkGoes {
        into: Destination,
        folder: String,
        branch: Option<String>,
        reuse: Reuse,
    },
    /// This checkout has changes of its own, kept on a branch first.
    KeepsChanges,
    /// A session here is in a turn in this checkout, or git is in the
    /// middle of something in it.
    CheckoutBusy,
    /// Files the work in the account left out.
    LeftOut { files: Vec<LeftOutFile>, more: u64 },
    /// The work is not in the account; it goes on from what the remote
    /// has.
    WorkNotCarried { why: NotCarried },
    /// There is no commit to go on from.
    NoCommit,
}

/// A check, how much it weighs and what the card says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckLine {
    #[serde(flatten)]
    pub check: Check,
    pub level: Level,
    pub text: String,
}

/// One place the work can go, as read now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceView {
    pub into: Destination,
    pub folder: String,
    pub branch: Option<String>,
    pub reuse: Reuse,
    /// The checkout has changes of its own.
    pub changes_here: bool,
    /// A session here is in a turn in it, or git is in the middle of
    /// something in it.
    pub busy: bool,
}

/// The checks of a session from another machine, for its card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueChecks {
    pub token: String,
    pub machine_id: String,
    pub machine: Option<String>,
    pub harness: Option<String>,
    pub harness_account: Option<String>,
    /// The project's folder here, when this machine has it open.
    pub project: Option<String>,
    /// Where the work goes: the one asked for, or this checkout when it
    /// is clean and idle and a new worktree otherwise.
    pub into: Option<Destination>,
    pub places: Vec<PlaceView>,
    pub lines: Vec<CheckLine>,
    /// Nothing refuses.
    pub can_continue: bool,
    /// A warning stands.
    pub warned: bool,
    /// A run of continuing it here waits on the user: whether the account
    /// took this machine as its home could not be read.
    pub unsure: Option<Waiting>,
}

/// A run of continuing that waits on the user, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub reason: String,
    /// The checkout the work is laid in.
    pub checkout: String,
    /// The branch this checkout's own changes were kept on.
    pub kept: Option<String>,
    /// Nothing of it is undone yet, so it can still be claimed.
    pub whole: bool,
}

/// What the window chose on the card.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueChoice {
    pub token: String,
    /// The project folders the window has open.
    pub folders: Vec<String>,
    /// Where the work goes; none for where the checks would put it.
    pub into: Option<Destination>,
    /// Another harness account to continue under, by the name the user
    /// gave it.
    pub account: Option<String>,
}

/// A step of continuing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Conversation,
    Commits,
    Files,
    Placing,
    Home,
}

/// Where a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    Started,
    /// Fetching from the project's remote, which may ask for a key.
    Fetching,
    Done,
    Failed,
    Cancelled,
    /// Undoing what the run did.
    Undoing,
    Undone,
}

/// One line of progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueProgress {
    pub token: String,
    pub step: Step,
    pub state: StepState,
    /// What the step holds once done: bytes of conversation, commits not
    /// pushed, files not committed.
    pub count: Option<u64>,
    /// The remote fetched from.
    pub remote: Option<String>,
}

/// The session continued here: what resuming it needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Continued {
    pub token: String,
    pub harness: String,
    pub harness_account: Option<String>,
    /// The placed conversation: the value to keep for the session and
    /// the harness's session id to resume.
    pub placed: Placed,
    /// The folder the session resumes in.
    pub folder: String,
    /// The project's folder here.
    pub project: String,
    /// The checkout the work is in, and whether it is a new worktree.
    pub checkout: String,
    pub worktree: bool,
    pub branch: Option<String>,
    /// The commit the branch is at.
    pub head: Option<String>,
    /// The branch this checkout's own changes were kept on.
    pub kept: Option<String>,
    /// The machine it came from.
    pub machine_id: String,
    pub machine: Option<String>,
    /// What came: commits not pushed and files not committed as the
    /// machine it came from last said, and when the work was taken.
    pub unpushed: u64,
    pub changed: u64,
    pub work_at: Option<u64>,
    /// Files the work left out.
    pub left_out: Vec<LeftOutFile>,
    pub left_out_more: u64,
    /// The work was not in the account; it went on from the branch tip.
    pub work_not_carried: Option<NotCarried>,
    /// It ran on another operating system.
    pub from_platform: Platform,
    /// Paths in the project start here now.
    pub project_root_there: Option<String>,
}

/// How continuing ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "outcome"
)]
pub enum ContinueOutcome {
    Continued(Box<Continued>),
    /// A check refuses; nothing was done.
    Refused {
        lines: Vec<CheckLine>,
    },
    /// A step failed; what this run did was undone, or `left` says what
    /// could not be.
    Failed {
        step: Step,
        reason: String,
        left: Option<String>,
    },
    /// Cancelled before `step`; what this run did was undone, or `left`
    /// says what could not be.
    Cancelled {
        step: Step,
        left: Option<String>,
    },
    /// Another machine became its home first; what this run did was
    /// undone.
    Moved {
        machine_id: String,
        machine: Option<String>,
        left: Option<String>,
    },
    /// Whether the account took this machine as its home could not be
    /// read. The work stays laid in `checkout` and the conversation
    /// placed, until claiming again or undoing on the user's word.
    Unsure {
        reason: String,
        checkout: String,
        kept: Option<String>,
        /// Nothing of it is undone yet, so it can still be claimed.
        whole: bool,
    },
}

impl super::AccountHere {
    /// The checks of the session `token` of another machine, read against
    /// the project `folders` the window has open, with the work going
    /// `into` the place asked for or else where the checks put it, under
    /// the harness `account` named or else the one it ran under.
    pub fn continue_checks(
        &self,
        token: &str,
        folders: &[String],
        into: Option<Destination>,
        account: Option<&str>,
    ) -> Result<ContinueChecks, String> {
        self.inner.continue_checks(token, folders, into, account)
    }

    /// Continues the session `choice` names here, telling `progress` as
    /// each step starts and ends; `cancel` stops it between steps.
    pub fn continue_here(
        &self,
        choice: &ContinueChoice,
        progress: impl Fn(ContinueProgress),
        cancel: &Cancel,
    ) -> Result<ContinueOutcome, String> {
        self.inner.continue_here(choice, &progress, cancel)
    }

    /// Claims the home again for the session `token`, whose claim could
    /// not be read; undoes what continuing did when another machine has
    /// it.
    pub fn continue_claim(&self, token: &str) -> Result<ContinueOutcome, String> {
        self.inner.continue_claim(token)
    }

    /// Undoes what continuing the session `token` did, whose claim could
    /// not be read; answers what could not be undone.
    pub fn continue_undo(&self, token: &str) -> Result<Option<String>, String> {
        self.inner.continue_undo(token)
    }

    /// Lets go of the run of the session `token` whose claim could not be
    /// read, keeping the conversation and the work as they are now.
    pub fn continue_forget(&self, token: &str) -> Result<(), String> {
        self.inner.continue_forget(token)
    }
}

/// A run whose claim of the home could not be read, kept until the user
/// claims again, its undo finishes or the user lets it go. It is written
/// to the state folder, so it outlives a restart.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Unsure {
    account_dir: PathBuf,
    #[serde(with = "id_text")]
    home: Id,
    /// What of the work is still laid; `None` once an undo took it all
    /// out.
    laid: Option<Laid>,
    /// The conversation placed; `None` once an undo took it out.
    placed: Option<(String, Placed)>,
    continued: Box<Continued>,
    /// A claim or undo of it is under way.
    #[serde(skip)]
    busy: bool,
}

/// An id, written as its text.
mod id_text {
    use super::Id;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(id: &Id, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(&id.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Id, D::Error> {
        String::deserialize(from)?
            .parse::<Id>()
            .map_err(|_| serde::de::Error::custom("not an id"))
    }
}

/// The file in the state folder holding the runs that wait on the user.
const WAITING_FILE: &str = "continuing.json";

impl Unsure {
    /// Whether nothing of it is undone yet, so that it can still be
    /// claimed.
    fn whole(&self) -> bool {
        self.placed.is_some() && self.laid.as_ref().is_some_and(Laid::whole)
    }

    /// Why it waits, as the card and a second continue say it.
    fn reason(&self) -> &'static str {
        if self.busy {
            "It is being claimed or undone."
        } else if self.whole() {
            "It is waiting on its last try: claim it again, or undo it."
        } else {
            "Its undo stopped partway: undo it again, or keep it as it is."
        }
    }

    fn waiting(&self, reason: String) -> Waiting {
        Waiting {
            reason,
            checkout: self.continued.checkout.clone(),
            kept: self.continued.kept.clone(),
            whole: self.whole(),
        }
    }

    fn outcome(&self, reason: String) -> ContinueOutcome {
        let Waiting {
            reason,
            checkout,
            kept,
            whole,
        } = self.waiting(reason);
        ContinueOutcome::Unsure {
            reason,
            checkout,
            kept,
            whole,
        }
    }
}

/// What an undo could not take back.
struct Left {
    said: Option<String>,
    placed: Option<(String, Placed)>,
    laid: Option<Laid>,
}

/// What the checks read, kept for continuing.
struct Read {
    checks: ContinueChecks,
    carrying: Option<Carrying>,
    view: Option<ElsewhereView>,
    project: Option<PathBuf>,
    plan: Option<Plan>,
    account_dir: Option<PathBuf>,
}

fn line(check: Check, level: Level, text: impl Into<String>) -> CheckLine {
    CheckLine {
        check,
        level,
        text: text.into(),
    }
}

fn mb(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

impl Inner {
    fn engine_now(&self) -> Result<Arc<Engine>, String> {
        self.slot()
            .engine
            .clone()
            .ok_or_else(|| "This machine is not syncing with the account".to_string())
    }

    /// The machine name the account listing gave `id`.
    fn label_of(&self, id: &Id) -> Option<String> {
        self.slot().labels.get(id).cloned()
    }

    fn this_name(&self) -> String {
        self.slot()
            .this_label
            .clone()
            .unwrap_or_else(|| "here".into())
    }

    /// Whether a session this window holds is in a turn in the checkout
    /// at `dir`.
    fn busy(&self, dir: &Path) -> bool {
        let rows = self.slot().held.rows.clone();
        let dir = dunce::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        rows.iter().filter(|row| row.running).any(|row| {
            let at = PathBuf::from(row.cwd.as_deref().unwrap_or(&row.project));
            let checkout = crate::git::workdir(&at).unwrap_or(at);
            dunce::canonicalize(&checkout).unwrap_or(checkout) == dir
        })
    }

    fn read_checks(
        &self,
        token: &str,
        folders: &[String],
        into: Option<Destination>,
        account: Option<&str>,
    ) -> Result<Read, String> {
        let engine = self.engine_now()?;
        let carrying = engine.carrying(token).map_err(|e| e.to_string())?;
        let view = self.elsewhere().into_iter().find(|one| one.token == token);
        let (Some(carrying), Some(view)) = (carrying, view) else {
            return Err("That session is not on another machine".into());
        };
        let machine = view.machine.clone();
        let there = machine
            .clone()
            .unwrap_or_else(|| "the other machine".into());
        let mut lines = Vec::new();

        match view.turn {
            TurnThere::Running => lines.push(line(
                Check::RunningThere { since: view.turn_at },
                Level::Warn,
                format!(
                    "Running on {there} now. Continuing here runs it in two places; what {there} does after this stays there."
                ),
            )),
            TurnThere::CutOff => lines.push(line(
                Check::CutOff {
                    at: view.turn_at,
                    work_at: view.snapshot.as_ref().map(|s| s.at),
                },
                Level::Warn,
                format!(
                    "{there} went to sleep or quit during a turn. What it did after the work here was taken is still there."
                ),
            )),
            TurnThere::Idle => {}
        }
        if let Some(since) = view.work_since {
            lines.push(line(
                Check::NewerThere {
                    since,
                    work_at: view.snapshot.as_ref().map(|s| s.at),
                },
                Level::Warn,
                format!(
                    "{there} changed files after the work here was taken; those changes have not reached the account."
                ),
            ));
        }

        let settings = self.settings.load().settings;
        let registry = self.settings.registry();
        let harness = carrying
            .harness
            .as_deref()
            .and_then(|id| registry.adapter_for(id));
        let mut account_dir = None;
        match (harness, carrying.harness.as_deref()) {
            (None, named) => lines.push(line(
                Check::NoHarness {
                    harness: named.map(str::to_string),
                },
                Level::Refuse,
                "Its agent is not one this version of Chord runs.",
            )),
            (Some(harness), Some(id)) => {
                let name = harness.describe().name.to_string();
                match harness.carry() {
                    None => lines.push(line(
                        Check::CannotCarry { harness: id.into() },
                        Level::Refuse,
                        format!("{name} cannot carry a conversation to another machine. Go on from its notes instead."),
                    )),
                    Some(carry) => {
                        let account = account.map(str::to_string).or(carrying.harness_account.clone());
                        let named = account.as_ref().and_then(|name| settings.accounts.list.get(name));
                        if let (Some(account), None) = (&account, named) {
                            lines.push(line(
                                Check::NoAccount {
                                    account: account.clone(),
                                },
                                Level::Refuse,
                                format!("The {name} account {account} is not on this machine. Add it, or pick another."),
                            ));
                        } else {
                            let vars = &crate::env::environment().vars;
                            let dir = crate::account::harness_dir(
                                harness.describe(),
                                &self.home,
                                named.and_then(|a| a.directories.of(id)),
                                vars,
                            );
                            let ctx = CarryCtx {
                                account_dir: &dir,
                                state_dir: &crate::home::dir(&self.home),
                                vars,
                            };
                            match carry.version(&ctx) {
                                Err(_) => lines.push(line(
                                    Check::NoHarness {
                                        harness: Some(id.into()),
                                    },
                                    Level::Refuse,
                                    format!("{name} is not installed here. Install it to continue."),
                                )),
                                Ok(here) => {
                                    if let Some(from) = &carrying.version {
                                        let check = Check::Version {
                                            from: from.to_string(),
                                            here: here.to_string(),
                                        };
                                        match carry.can_place(from, &here) {
                                            CanPlace::Yes => {}
                                            CanPlace::Warn(text) => {
                                                lines.push(line(check, Level::Warn, text))
                                            }
                                            CanPlace::No(text) => {
                                                lines.push(line(check, Level::Refuse, text))
                                            }
                                        }
                                    }
                                    account_dir = Some(dir);
                                }
                            }
                        }
                    }
                }
            }
            (Some(_), None) => {}
        }
        if carrying.conversation.is_none() || carrying.stream.is_none() || carrying.origin.is_none()
        {
            lines.push(line(
                Check::NoConversation,
                Level::Refuse,
                format!("Its conversation has not reached the account yet. Go on from its notes, or wait for {there}."),
            ));
        }
        if let Some(origin) = &carrying.origin {
            let here = Platform::current();
            if origin.platform != here && origin.platform != Platform::Unknown {
                lines.push(line(
                    Check::AcrossSystems {
                        from: origin.platform,
                        to: here,
                    },
                    Level::Warn,
                    "It ran on another operating system. Paths in the project are mapped; commands it ran stay as they were.",
                ));
            }
        }

        let project = folders.iter().map(PathBuf::from).find(|folder| {
            crate::project::identify(folder)
                .ok()
                .and_then(|identity| engine.project_id(&identity).ok())
                .is_some_and(|id| id == carrying.project)
        });
        let mut places = Vec::new();
        let mut chosen = None;
        let mut plan = None;
        let work = view.work.clone().unwrap_or_default();
        match &project {
            None => lines.push(line(
                Check::NoProject,
                Level::Refuse,
                "Open the project on this machine to continue it here.",
            )),
            Some(folder) => {
                let machine_name = machine.clone().unwrap_or_else(|| "elsewhere".into());
                for into in [Destination::Checkout, Destination::Worktree] {
                    if let Ok(planned) = continue_work::plan(
                        folder,
                        into,
                        work.branch.as_deref(),
                        work.head.as_deref(),
                        &machine_name,
                    ) {
                        let busy = into == Destination::Checkout && self.busy(&planned.dir);
                        places.push((planned, busy));
                    }
                }
                let wanted = into.or_else(|| {
                    places
                        .iter()
                        .find(|(p, busy)| {
                            p.into == Destination::Checkout
                                && !p.changes_here
                                && p.under_way.is_none()
                                && !busy
                        })
                        .map(|_| Destination::Checkout)
                        .or(Some(Destination::Worktree))
                });
                if let Some((planned, busy)) =
                    places.iter().find(|(p, _)| Some(p.into) == wanted).cloned()
                {
                    let folder = planned.dir.to_string_lossy().to_string();
                    let text = match (&planned.into, &planned.reuse, &planned.branch) {
                        (Destination::Checkout, _, Some(branch)) => {
                            format!("Into this checkout, on branch {branch}.")
                        }
                        (Destination::Worktree, _, Some(branch)) => {
                            format!("Into a new worktree, {folder}, on branch {branch}.")
                        }
                        (Destination::Checkout, _, None) => {
                            "Into this checkout, on no branch.".to_string()
                        }
                        (Destination::Worktree, _, None) => {
                            format!("Into a new worktree, {folder}, on no branch.")
                        }
                    };
                    let text = match &planned.reuse {
                        Reuse::Beside { wanted } => format!(
                            "{text} The branch {wanted} here has other commits; it is left as it is."
                        ),
                        Reuse::Forward { .. } => {
                            format!("{text} The branch here is moved forward to it.")
                        }
                        _ => text,
                    };
                    lines.push(line(
                        Check::WorkGoes {
                            into: planned.into,
                            folder,
                            branch: planned.branch.clone(),
                            reuse: planned.reuse.clone(),
                        },
                        Level::Info,
                        text,
                    ));
                    if planned.changes_here {
                        let prefix = continue_work::kept_prefix(
                            crate::git::branch(&planned.dir).as_deref(),
                            &self.this_name(),
                        );
                        lines.push(line(
                            Check::KeepsChanges,
                            Level::Info,
                            format!("This checkout has changes of its own. They move to the branch {prefix}… before the work is laid, untracked files included."),
                        ));
                    }
                    if busy {
                        lines.push(line(
                            Check::CheckoutBusy,
                            Level::Refuse,
                            "A session here is in a turn in this checkout. Pick a new worktree, or wait for it.",
                        ));
                    } else if let Some(what) = &planned.under_way {
                        lines.push(line(
                            Check::CheckoutBusy,
                            Level::Refuse,
                            format!("This checkout is in the middle of {what}. Pick a new worktree, or finish it first."),
                        ));
                    }
                    chosen = Some(planned.into);
                    plan = Some(planned);
                }
            }
        }

        let not_carried = match &view.snapshot {
            _ if view.snapshot_removed => Some(NotCarried::Removed),
            None => Some(NotCarried::None),
            Some(snap) if snap.too_large => Some(NotCarried::TooLarge),
            Some(snap) if snap.stream.is_none() || snap.head.is_none() => {
                Some(NotCarried::HeldBack)
            }
            Some(_) => None,
        };
        let has_work = work.unpushed > 0 || work.changed.count > 0;
        match not_carried {
            Some(why) if has_work || why != NotCarried::None => {
                let text = match why {
                    NotCarried::TooLarge => format!("Its work is too large to carry. It goes on from the branch as the remote has it; push from {there} to bring the rest."),
                    NotCarried::HeldBack => format!("Its work holds a file never carried, so it stayed on {there}. It goes on from the branch as the remote has it."),
                    NotCarried::Removed => "Its work is no longer in the account. It goes on from the branch as the remote has it.".to_string(),
                    NotCarried::None => "Its work has not reached the account. It goes on from the branch as the remote has it.".to_string(),
                };
                lines.push(line(Check::WorkNotCarried { why }, Level::Warn, text));
            }
            _ => {}
        }
        if work.head.is_none() {
            lines.push(line(
                Check::NoCommit,
                Level::Refuse,
                "Its branch has no commit to go on from.",
            ));
        }
        if let Some(snap) = view.snapshot.as_ref().filter(|_| not_carried.is_none()) {
            if !snap.left_out.is_empty() || snap.left_out_more > 0 {
                let named: Vec<String> = snap
                    .left_out
                    .iter()
                    .take(3)
                    .map(|file| match file.size {
                        Some(size) => format!("{}, {}", file.path, mb(size)),
                        None => file.path.clone(),
                    })
                    .collect();
                let more = snap.left_out.len().saturating_sub(3) as u64 + snap.left_out_more;
                let more = if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                };
                lines.push(line(
                    Check::LeftOut {
                        files: snap.left_out.clone(),
                        more: snap.left_out_more,
                    },
                    Level::Info,
                    format!(
                        "Left out: {}{more}. They stay on {there}.",
                        named.join("; ")
                    ),
                ));
            }
        }

        let can_continue = !lines.iter().any(|l| l.level == Level::Refuse);
        let warned = lines.iter().any(|l| l.level == Level::Warn);
        let checks = ContinueChecks {
            token: token.to_string(),
            machine_id: view.machine_id.clone(),
            machine,
            harness: carrying.harness.clone(),
            harness_account: account
                .map(str::to_string)
                .or(carrying.harness_account.clone()),
            project: project.as_ref().map(|p| p.to_string_lossy().to_string()),
            into: chosen,
            places: places
                .into_iter()
                .map(|(p, busy)| PlaceView {
                    into: p.into,
                    folder: p.dir.to_string_lossy().to_string(),
                    branch: p.branch,
                    reuse: p.reuse,
                    changes_here: p.changes_here,
                    busy: busy || p.under_way.is_some(),
                })
                .collect(),
            lines,
            can_continue,
            warned,
            unsure: self.waiting_on(token),
        };
        Ok(Read {
            checks,
            carrying: Some(carrying),
            view: Some(view),
            project,
            plan,
            account_dir,
        })
    }

    /// The checks of the session `token` of another machine.
    pub(super) fn continue_checks(
        &self,
        token: &str,
        folders: &[String],
        into: Option<Destination>,
        account: Option<&str>,
    ) -> Result<ContinueChecks, String> {
        self.read_checks(token, folders, into, account)
            .map(|read| read.checks)
    }

    /// Continues the session `choice` names here.
    pub(super) fn continue_here(
        &self,
        choice: &ContinueChoice,
        progress: &dyn Fn(ContinueProgress),
        cancel: &Cancel,
    ) -> Result<ContinueOutcome, String> {
        // A run left unsure holds the only record of what it changed here;
        // another run would lay and place over it.
        if let Some(unsure) = self.waiting_slot().unsure.get(&choice.token) {
            return Ok(unsure.outcome(unsure.reason().into()));
        }
        let read = self.read_checks(
            &choice.token,
            &choice.folders,
            choice.into,
            choice.account.as_deref(),
        )?;
        if !read.checks.can_continue {
            return Ok(ContinueOutcome::Refused {
                lines: read
                    .checks
                    .lines
                    .into_iter()
                    .filter(|l| l.level == Level::Refuse)
                    .collect(),
            });
        }
        let (Some(carrying), Some(view), Some(project), Some(plan), Some(account_dir)) = (
            read.carrying,
            read.view,
            read.project,
            read.plan,
            read.account_dir,
        ) else {
            return Err("That session cannot be continued here".into());
        };
        let engine = self.engine_now()?;
        let run = Run {
            inner: self,
            engine: &engine,
            token: choice.token.clone(),
            progress,
            cancel,
            laid: None,
            placed: None,
            account_dir,
        };
        run.go(carrying, view, project, plan)
    }

    /// Claims the home again for a run whose claim could not be read.
    pub(super) fn continue_claim(&self, token: &str) -> Result<ContinueOutcome, String> {
        let unsure = self.take_unsure(token)?;
        let (Some(placed), true) = (unsure.placed.clone(), unsure.whole()) else {
            self.settle_unsure(token, Some(unsure));
            return Err("Its undo stopped partway: undo it again".into());
        };
        let claim = self.engine_now().and_then(|engine| {
            engine
                .claim_home(token, unsure.home, self.time.now())
                .map_err(|e| e.to_string())
        });
        let undo = |unsure: Unsure| {
            let left = self.undo_run(
                &unsure.account_dir,
                unsure.placed.clone(),
                unsure.laid.clone(),
            );
            self.settle_left(token, unsure, left)
        };
        Ok(match claim {
            Ok(Claim::Claimed) => {
                self.claimed(&unsure.account_dir, &placed.1);
                self.settle_unsure(token, None);
                ContinueOutcome::Continued(unsure.continued)
            }
            Ok(Claim::Moved(id)) => ContinueOutcome::Moved {
                machine_id: id.to_string(),
                machine: self.label_of(&id),
                left: undo(unsure),
            },
            Ok(Claim::Gone) => ContinueOutcome::Failed {
                step: Step::Home,
                reason: "The session is no longer in the account.".into(),
                left: undo(unsure),
            },
            Err(reason) => {
                let outcome = unsure.outcome(reason);
                self.settle_unsure(token, Some(unsure));
                outcome
            }
        })
    }

    /// Undoes a run whose claim could not be read. When its work cannot
    /// be taken back, the run stays waiting so that undo can be tried
    /// again.
    pub(super) fn continue_undo(&self, token: &str) -> Result<Option<String>, String> {
        let unsure = self.take_unsure(token)?;
        let left = self.undo_run(
            &unsure.account_dir,
            unsure.placed.clone(),
            unsure.laid.clone(),
        );
        Ok(self.settle_left(token, unsure, left))
    }

    /// Lets go of a run whose claim could not be read. The conversation
    /// and the work stay as they are; a placing still held is kept, as one
    /// resumed is.
    pub(super) fn continue_forget(&self, token: &str) -> Result<(), String> {
        let unsure = self.take_unsure(token)?;
        if let Some((_, placed)) = &unsure.placed {
            let ctx = CarryCtx {
                account_dir: &unsure.account_dir,
                state_dir: &crate::home::dir(&self.home),
                vars: &crate::env::environment().vars,
            };
            if let Err(error) = ctx.discard_receipt(placed) {
                self.settle_unsure(token, Some(unsure));
                return Err(error.to_string());
            }
        }
        self.settle_unsure(token, None);
        Ok(())
    }

    /// The slot, with the runs that wait on the user read from the state
    /// folder the first time.
    fn waiting_slot(&self) -> std::sync::MutexGuard<'_, super::Slot> {
        let mut slot = self.slot();
        if !slot.unsure_read {
            slot.unsure_read = true;
            let path = crate::home::dir(&self.home).join(WAITING_FILE);
            if let Ok(bytes) = std::fs::read(path) {
                slot.unsure = serde_json::from_slice(&bytes).unwrap_or_default();
            }
        }
        slot
    }

    /// Writes the runs that wait on the user to the state folder, or
    /// removes the file when none waits.
    fn write_waiting(&self, slot: &super::Slot) {
        let path = crate::home::dir(&self.home).join(WAITING_FILE);
        if slot.unsure.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Ok(text) = serde_json::to_string(&slot.unsure) {
            let _ = crate::hook::write_whole(&path, &text);
        }
    }

    /// The run waiting on `token`, as the card shows it.
    fn waiting_on(&self, token: &str) -> Option<Waiting> {
        self.waiting_slot()
            .unsure
            .get(token)
            .map(|unsure| unsure.waiting(unsure.reason().into()))
    }

    /// Marks the run waiting on `token` busy and answers it; refuses when
    /// none waits or another claim or undo of it is under way.
    fn take_unsure(&self, token: &str) -> Result<Unsure, String> {
        let mut slot = self.waiting_slot();
        match slot.unsure.get_mut(token) {
            None => Err("Nothing waits on that session's home".into()),
            Some(unsure) if unsure.busy => {
                Err("That session's home is being claimed or undone".into())
            }
            Some(unsure) => {
                unsure.busy = true;
                Ok(unsure.clone())
            }
        }
    }

    /// Ends a claim or undo of the run waiting on `token`: it waits again
    /// as `unsure` says, or is done with when `None`.
    fn settle_unsure(&self, token: &str, unsure: Option<Unsure>) {
        let mut slot = self.waiting_slot();
        match unsure {
            Some(unsure) => {
                slot.unsure.insert(
                    token.to_string(),
                    Unsure {
                        busy: false,
                        ..unsure
                    },
                );
            }
            None => {
                slot.unsure.remove(token);
            }
        }
        self.write_waiting(&slot);
    }

    /// Ends an undo of the run waiting on `token`: it waits again while
    /// its work is still laid, with the conversation as the undo left it.
    fn settle_left(&self, token: &str, unsure: Unsure, left: Left) -> Option<String> {
        let waits = (left.laid.is_some() || left.placed.is_some()).then_some(Unsure {
            laid: left.laid,
            placed: left.placed,
            ..unsure
        });
        let again = waits.is_some();
        self.settle_unsure(token, waits);
        match (left.said, again) {
            (Some(said), true) => Some(format!("{said}. Undo can be tried again.")),
            (said, _) => said,
        }
    }

    /// Keeps the placing of a run whose home is claimed for good, and lets
    /// the runner write the home.
    fn claimed(&self, account_dir: &Path, placed: &Placed) {
        let ctx = CarryCtx {
            account_dir,
            state_dir: &crate::home::dir(&self.home),
            vars: &crate::env::environment().vars,
        };
        // A receipt left behind is only ever read to undo a placing, and
        // nothing undoes one whose home is claimed.
        let _ = ctx.discard_receipt(placed);
        if let Some(runner) = self.slot().runner.as_ref() {
            runner.wake();
        }
        self.poke();
    }

    /// Takes out the conversation placed and the work laid, in that
    /// order; answers what could not be.
    fn undo_run(
        &self,
        account_dir: &Path,
        placed: Option<(String, Placed)>,
        laid: Option<Laid>,
    ) -> Left {
        let mut left = Vec::new();
        let mut placed_left = None;
        let mut laid_left = None;
        if let Some((harness_id, placed)) = placed {
            let registry = self.settings.registry();
            let ctx = CarryCtx {
                account_dir,
                state_dir: &crate::home::dir(&self.home),
                vars: &crate::env::environment().vars,
            };
            match registry.adapter_for(&harness_id).and_then(|h| h.carry()) {
                Some(carry) => {
                    if let Err(error) = carry.unplace(&ctx, &placed.receipt) {
                        left.push(format!("the conversation ({error})"));
                        placed_left = Some((harness_id, placed));
                    }
                }
                None => {
                    left.push("the conversation".into());
                    placed_left = Some((harness_id, placed));
                }
            }
        }
        if let Some(mut laid) = laid {
            if let Err(error) = continue_work::undo(&mut laid) {
                left.push(error.to_string());
                laid_left = Some(laid);
            }
        }
        Left {
            said: (!left.is_empty()).then(|| left.join("; ")),
            placed: placed_left,
            laid: laid_left,
        }
    }
}

/// The most bytes of a conversation fetched, opened.
const CONVERSATION_MOST: u64 = 1024 * 1024 * 1024;

/// How long to wait before each try of claiming the home.
#[cfg(not(test))]
const CLAIM_WAITS: [std::time::Duration; 3] = [
    std::time::Duration::ZERO,
    std::time::Duration::from_millis(500),
    std::time::Duration::from_secs(2),
];
#[cfg(test)]
const CLAIM_WAITS: [std::time::Duration; 3] = [std::time::Duration::ZERO; 3];

/// One run of continuing, holding what it did for undoing it.
struct Run<'a> {
    inner: &'a Inner,
    engine: &'a Engine,
    token: String,
    progress: &'a dyn Fn(ContinueProgress),
    cancel: &'a Cancel,
    laid: Option<Laid>,
    placed: Option<(String, Placed)>,
    account_dir: PathBuf,
}

/// How a step ended short of done.
enum Stop {
    Failed(String),
    Cancelled,
    Moved(Id),
    /// The claim's outcome could not be read; nothing is undone.
    Unsure(String, Id, Box<Continued>),
}

impl Run<'_> {
    fn tell(&self, step: Step, state: StepState, count: Option<u64>, remote: Option<String>) {
        (self.progress)(ContinueProgress {
            token: self.token.clone(),
            step,
            state,
            count,
            remote,
        });
    }

    fn ctx(&self) -> (PathBuf, &'static std::collections::HashMap<String, String>) {
        (
            crate::home::dir(&self.inner.home),
            &crate::env::environment().vars,
        )
    }

    fn go(
        mut self,
        carrying: Carrying,
        view: ElsewhereView,
        project: PathBuf,
        plan: Plan,
    ) -> Result<ContinueOutcome, String> {
        let mut step = Step::Conversation;
        let result = self.steps(&carrying, &view, &project, &plan, &mut step);
        match result {
            Ok(continued) => Ok(ContinueOutcome::Continued(Box::new(continued))),
            Err(Stop::Unsure(reason, home, continued)) => {
                self.tell(step, StepState::Failed, None, None);
                let (Some(laid), Some(placed)) = (self.laid.take(), self.placed.take()) else {
                    return Err("A run with no work laid cannot be unsure of its home".into());
                };
                let unsure = Unsure {
                    account_dir: self.account_dir.clone(),
                    home,
                    laid: Some(laid),
                    placed: Some(placed),
                    continued,
                    busy: false,
                };
                let outcome = unsure.outcome(reason);
                let mut slot = self.inner.waiting_slot();
                slot.unsure.insert(self.token.clone(), unsure);
                self.inner.write_waiting(&slot);
                Ok(outcome)
            }
            Err(stop) => {
                let state = match stop {
                    Stop::Cancelled => StepState::Cancelled,
                    _ => StepState::Failed,
                };
                self.tell(step, state, None, None);
                let left = self.undo(step);
                Ok(match stop {
                    Stop::Failed(reason) => ContinueOutcome::Failed { step, reason, left },
                    Stop::Cancelled => ContinueOutcome::Cancelled { step, left },
                    Stop::Moved(id) => ContinueOutcome::Moved {
                        machine_id: id.to_string(),
                        machine: self.inner.label_of(&id),
                        left,
                    },
                    Stop::Unsure(..) => unreachable!("answered above"),
                })
            }
        }
    }

    fn stop_if_cancelled(&self) -> Result<(), Stop> {
        if self.cancel.is_cancelled() {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    fn fetch(&self, stream: &Id, head: &str, most: u64) -> Result<Vec<Vec<u8>>, Stop> {
        let keys = self
            .engine
            .epoch_keys()
            .map_err(|e| Stop::Failed(e.to_string()))?;
        let account = self.engine.account_id();
        let stop = || self.cancel.is_cancelled();
        let fetched = fetch_stream(
            self.engine.api(),
            &keys,
            &account,
            stream,
            head,
            most,
            &stop,
        );
        fetched.map_err(|e| match e {
            FetchError::Cancelled => Stop::Cancelled,
            FetchError::Gone => Stop::Failed("It is no longer in the account.".into()),
            FetchError::Stale => Stop::Failed(
                "The account holds another copy than the one the session named. Try again shortly."
                    .into(),
            ),
            FetchError::Broken(why) => Stop::Failed(format!("It did not check: {why}.")),
            FetchError::Api(error) => Stop::Failed(error.to_string()),
        })
    }

    fn steps(
        &mut self,
        carrying: &Carrying,
        view: &ElsewhereView,
        project: &Path,
        plan: &Plan,
        step: &mut Step,
    ) -> Result<Continued, Stop> {
        let harness_id = carrying.harness.clone().unwrap_or_default();
        let (Some(conversation), Some(version), Some(origin), Some(stream)) = (
            carrying.conversation.clone(),
            carrying.version.clone(),
            carrying.origin.clone(),
            carrying.stream.clone(),
        ) else {
            return Err(Stop::Failed(
                "Its conversation has not reached the account.".into(),
            ));
        };

        *step = Step::Conversation;
        self.stop_if_cancelled()?;
        self.tell(Step::Conversation, StepState::Started, None, None);
        let archives = self.fetch(&stream.id, &stream.head, CONVERSATION_MOST)?;
        let files = unpack(&archives).map_err(Stop::Failed)?;
        drop(archives);
        let carried = Carried {
            conversation,
            version,
            files,
        };
        carried
            .check_unique_paths()
            .map_err(|e| Stop::Failed(e.to_string()))?;
        let bytes: u64 = carried.files.iter().map(|f| f.bytes.len() as u64).sum();
        self.tell(Step::Conversation, StepState::Done, Some(bytes), None);

        *step = Step::Commits;
        self.stop_if_cancelled()?;
        self.tell(Step::Commits, StepState::Started, None, None);
        let work_state = view.work.clone().unwrap_or_default();
        let repo = crate::git::workdir(project).map_err(Stop::Failed)?;
        let snapshot = view
            .snapshot
            .as_ref()
            .filter(|_| !view.snapshot_removed)
            .and_then(|snap| {
                Some((
                    snap.stream.as_deref()?.parse::<Id>().ok()?,
                    snap.head.clone()?,
                ))
            });
        let (work, not_carried) = match snapshot {
            Some((snap_stream, head)) => {
                let archives = self.fetch(&snap_stream, &head, DEFAULT_MAX_SNAPSHOT_BYTES)?;
                let folder = TempFolder::new().map_err(Stop::Failed)?;
                let bundle = folder.0.join("work.bundle");
                {
                    use std::io::Write as _;
                    let mut file = std::fs::File::create(&bundle)
                        .map_err(|e| Stop::Failed(format!("Could not keep the work: {e}")))?;
                    for archive in &archives {
                        file.write_all(archive)
                            .map_err(|e| Stop::Failed(format!("Could not keep the work: {e}")))?;
                    }
                }
                drop(archives);
                let heads = continue_work::bundle_heads(&repo, &bundle)
                    .map_err(|e| Stop::Failed(e.to_string()))?;
                if !continue_work::bundle_fits(&repo, &bundle)
                    .map_err(|e| Stop::Failed(e.to_string()))?
                {
                    self.fetch_remote(&repo)?;
                }
                let work = continue_work::take_in(&repo, &bundle, &heads).map_err(|e| match e {
                    continue_work::WorkError::Lacks => Stop::Failed(
                        "This checkout lacks commits the work is built on, and the remote does not have them."
                            .into(),
                    ),
                    other => Stop::Failed(other.to_string()),
                })?;
                (work, None)
            }
            None => {
                let head = work_state.head.clone().ok_or_else(|| {
                    Stop::Failed("Its branch has no commit to go on from.".into())
                })?;
                if !continue_work::has_commit(&repo, &head) {
                    self.fetch_remote(&repo)?;
                }
                let work = continue_work::work_at(&repo, &head).map_err(|e| match e {
                    continue_work::WorkError::Lacks => Stop::Failed(
                        "The remote does not have its branch. Push it from the other machine first.".into(),
                    ),
                    other => Stop::Failed(other.to_string()),
                })?;
                let why = if view.snapshot_removed {
                    NotCarried::Removed
                } else {
                    match &view.snapshot {
                        None => NotCarried::None,
                        Some(snap) if snap.too_large => NotCarried::TooLarge,
                        Some(_) => NotCarried::HeldBack,
                    }
                };
                (work, Some(why))
            }
        };
        self.tell(
            Step::Commits,
            StepState::Done,
            Some(work_state.unpushed),
            None,
        );

        *step = Step::Files;
        self.stop_if_cancelled()?;
        self.tell(Step::Files, StepState::Started, None, None);
        let machine = view.machine.clone().unwrap_or_else(|| "elsewhere".into());
        // Planned again over the head the work in the account holds, which
        // may differ from the one the record named when the checks ran.
        let plan = continue_work::plan(
            project,
            plan.into,
            work_state.branch.as_deref(),
            work.head.as_deref(),
            &machine,
        )
        .map_err(|e| Stop::Failed(e.to_string()))?;
        if plan.into == Destination::Checkout && self.inner.busy(&plan.dir) {
            return Err(Stop::Failed(
                "A session here started a turn in this checkout.".into(),
            ));
        }
        let this = self.inner.this_name();
        let now = self.inner.time.now();
        let kept = |branch: Option<&str>| continue_work::kept_name(branch, &this, now);
        let laid = continue_work::lay(project, &plan, &work, &kept)
            .map_err(|e| Stop::Failed(e.to_string()))?;
        let checkout = laid.dir.clone();
        let kept_branch = laid.kept.clone();
        self.laid = Some(laid);
        self.tell(
            Step::Files,
            StepState::Done,
            Some(work_state.changed.count),
            None,
        );

        *step = Step::Placing;
        self.stop_if_cancelled()?;
        self.tell(Step::Placing, StepState::Started, None, None);
        let (project_root, folder) =
            folder_here(&origin, view.worktree.as_deref(), project, &repo, &checkout);
        let target = Target {
            project_root: project_root.clone(),
            folder: folder.clone(),
            home: self.inner.home.clone(),
            platform: Platform::current(),
        };
        let registry = self.inner.settings.registry();
        let carry = registry
            .adapter_for(&harness_id)
            .and_then(|harness| harness.carry())
            .ok_or_else(|| Stop::Failed("Its agent cannot carry conversations here.".into()))?;
        let (state_dir, vars) = self.ctx();
        let ctx = CarryCtx {
            account_dir: &self.account_dir,
            state_dir: &state_dir,
            vars,
        };
        let placed = carry
            .place(&ctx, &carried, &origin, &target, &mut |_| Ok(()))
            .map_err(|e| Stop::Failed(e.to_string()))?;
        self.placed = Some((harness_id.clone(), placed.clone()));
        self.tell(Step::Placing, StepState::Done, None, None);

        let laid = self.laid.as_ref().expect("laid before placing");
        let snapshot = view.snapshot.as_ref().filter(|_| not_carried.is_none());
        let continued = Continued {
            token: self.token.clone(),
            harness: harness_id,
            harness_account: carrying.harness_account.clone(),
            placed: placed.clone(),
            folder: folder.to_string_lossy().to_string(),
            project: project_root.to_string_lossy().to_string(),
            checkout: checkout.to_string_lossy().to_string(),
            worktree: laid.plan.into == Destination::Worktree,
            branch: laid.plan.branch.clone(),
            head: work.head.clone(),
            kept: kept_branch,
            machine_id: view.machine_id.clone(),
            machine: view.machine.clone(),
            unpushed: work_state.unpushed,
            changed: if not_carried.is_some() {
                0
            } else {
                work_state.changed.count
            },
            work_at: snapshot.map(|s| s.at),
            left_out: snapshot.map(|s| s.left_out.clone()).unwrap_or_default(),
            left_out_more: snapshot.map(|s| s.left_out_more).unwrap_or(0),
            work_not_carried: not_carried.filter(|why| {
                *why != NotCarried::None || work_state.unpushed > 0 || work_state.changed.count > 0
            }),
            from_platform: origin.platform,
            project_root_there: Some(origin.project_root.clone()),
        };

        *step = Step::Home;
        self.stop_if_cancelled()?;
        self.tell(Step::Home, StepState::Started, None, None);
        match self.claim(carrying.home) {
            Ok(Claim::Claimed) => {}
            Ok(Claim::Moved(id)) => return Err(Stop::Moved(id)),
            Ok(Claim::Gone) => {
                return Err(Stop::Failed(
                    "The session is no longer in the account.".into(),
                ))
            }
            Err(reason) => return Err(Stop::Unsure(reason, carrying.home, Box::new(continued))),
        }
        self.tell(Step::Home, StepState::Done, None, None);
        self.inner.claimed(&self.account_dir, &placed);
        self.laid = None;
        self.placed = None;
        Ok(continued)
    }

    /// Claims the home over the version `home` read. A write may reach
    /// the account and its answer be lost; reading again says which, so
    /// a failed claim is tried again a few times before it is unsure.
    fn claim(&self, home: Id) -> Result<Claim, String> {
        let mut last = String::new();
        for wait in CLAIM_WAITS {
            std::thread::sleep(wait);
            match self
                .engine
                .claim_home(&self.token, home, self.inner.time.now())
            {
                Ok(claim) => return Ok(claim),
                Err(error) => last = error.to_string(),
            }
        }
        Err(last)
    }

    fn fetch_remote(&self, repo: &Path) -> Result<(), Stop> {
        let remote = continue_work::remote_name(repo)
            .ok_or_else(|| Stop::Failed("This checkout has no remote to fetch from.".into()))?;
        self.tell(
            Step::Commits,
            StepState::Fetching,
            None,
            Some(remote.clone()),
        );
        continue_work::fetch(repo, &remote, &|| self.cancel.is_cancelled()).map_err(|e| {
            if self.cancel.is_cancelled() {
                Stop::Cancelled
            } else {
                Stop::Failed(format!("Could not fetch from {remote}: {e}"))
            }
        })
    }

    /// Undoes what this run did, in reverse; answers what could not be.
    fn undo(&mut self, step: Step) -> Option<String> {
        if self.laid.is_none() && self.placed.is_none() {
            return None;
        }
        self.tell(step, StepState::Undoing, None, None);
        let left = self
            .inner
            .undo_run(&self.account_dir, self.placed.take(), self.laid.take())
            .said;
        self.tell(step, StepState::Undone, None, None);
        left
    }
}

/// A folder of the system's temporary folder, removed with what is in it.
struct TempFolder(PathBuf);

impl TempFolder {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("chord-continue-{}", uuid::Uuid::new_v4()));
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder
            .create(&dir)
            .map_err(|e| format!("Could not make a folder for the work: {e}"))?;
        Ok(TempFolder(dir))
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The parts of `path` below `base`, both paths of `platform`, when it is
/// below it and its parts are plain names.
fn below(path: &str, base: &str, platform: Platform) -> Option<Vec<String>> {
    let split = |text: &str| -> Vec<String> {
        text.split(|c| c == '/' || (platform.is_windows() && c == '\\'))
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_string)
            .collect()
    };
    let (path, base) = (split(path), split(base));
    if path.len() < base.len() {
        return None;
    }
    let same = |a: &String, b: &String| {
        if platform.is_windows() {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    if !path.iter().zip(&base).all(|(a, b)| same(a, b)) {
        return None;
    }
    let rest = path[base.len()..].to_vec();
    rest.iter().all(|part| part != "..").then_some(rest)
}

/// The project's folder and the session's folder here, for a session that
/// ran in `origin` with its checkout at `worktree` from the repository's
/// root, its work now in `checkout`.
fn folder_here(
    origin: &Origin,
    worktree: Option<&str>,
    project: &Path,
    repo: &Path,
    checkout: &Path,
) -> (PathBuf, PathBuf) {
    let clean = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let in_repo: Vec<String> = clean(project)
        .strip_prefix(clean(repo))
        .map(|rest| {
            rest.components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    let join = |base: &Path, parts: &[String]| {
        let mut at = base.to_path_buf();
        for part in parts {
            at.push(part);
        }
        at
    };
    // A folder is kept only when, with its links resolved, it is still in
    // the checkout: the work laid may hold a link to a folder elsewhere.
    let root = clean(checkout);
    let inside = |at: &PathBuf| at.is_dir() && clean(at).starts_with(&root);
    let project_here = Some(join(checkout, &in_repo))
        .filter(inside)
        .unwrap_or_else(|| checkout.to_path_buf());
    let platform = origin.platform;
    let sep = if platform.is_windows() { "\\" } else { "/" };
    // The repository's root there: the project's folder less its place
    // in the repository.
    let root_there = {
        let parts = below(&origin.project_root, "", platform).unwrap_or_default();
        let keep = parts.len().saturating_sub(in_repo.len());
        let ends = parts[keep..].iter().zip(&in_repo).all(|(a, b)| a == b);
        if ends {
            let prefix = if origin.project_root.starts_with(['/', '\\']) {
                sep
            } else {
                ""
            };
            format!("{prefix}{}", parts[..keep].join(sep))
        } else {
            origin.project_root.clone()
        }
    };
    let checkout_there = match worktree.filter(|w| !w.is_empty()) {
        Some(worktree) if below(worktree, "", platform).is_some_and(|p| p.len() > 1) => {
            format!("{root_there}{sep}{worktree}")
        }
        _ => root_there,
    };
    // Only plain names are joined onto the checkout here: a part holding a
    // separator or a drive of this system's could leave it.
    let plain = |part: &String| !part.contains(['/', '\\', ':']);
    let folder = below(&origin.folder, &checkout_there, platform)
        .filter(|parts| parts.iter().all(plain))
        .map(|parts| join(checkout, &parts))
        .filter(inside)
        .unwrap_or_else(|| project_here.clone());
    (clean(&project_here), clean(&folder))
}

#[cfg(test)]
#[path = "continuing_tests.rs"]
mod tests;
