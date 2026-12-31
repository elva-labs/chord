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

use super::conversations::{fetch_carried, Unfetched};
use super::streams::{fetch_stream, FetchError};
use super::Inner;
struct OfferView {
    title: Option<String>,
    machine_id: String,
    machine: Option<String>,
    work: Option<crate::work_state::WorkState>,
    worktree: Option<String>,
    snapshot: Option<crate::work_snapshot::WorkSnapshot>,
}
use crate::account_crypto::wire::Id;
use crate::account_signin::Cancel;
use crate::account_sync::moving::{Carrying, Change, Claim, Taking, Took, Transfer};
use crate::account_sync::Engine;
use crate::carry::{CanPlace, CarryCtx, Error as CarryError, Origin, Placed, Platform, Target};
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
    /// This machine does not have the project open.
    NoProject,
    /// The harness is not installed here, or this build has none of that
    /// name.
    NoHarness { harness: Option<String> },
    /// The harness cannot carry a conversation to another machine.
    CannotCarry { harness: String },
    /// The harness cannot have the conversation placed on this machine
    /// until something here changes, as it says.
    NotReadyHere { harness: String },
    /// The harness account it ran under is not on this machine.
    NoAccount { account: String },
    /// Its conversation has not reached the account.
    NoConversation,
    /// The harness's word on placing a conversation of that version here.
    Version { from: String, here: String },
    /// It ran on another operating system.
    AcrossSystems { from: Platform, to: Platform },
    /// The harness's word on placing its conversation here, read once the
    /// conversation came.
    Placing { harness: String },
    /// Where the work goes, and onto what branch.
    WorkGoes {
        into: Destination,
        folder: String,
        branch: Option<String>,
        reuse: Reuse,
    },
    /// This checkout has changes of its own, kept first on the branch
    /// `name`, or one with a number after it when that is taken.
    KeepsChanges { name: String },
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
    /// What Chord keeps of runs left waiting could not be read, so
    /// nothing continues here until it can.
    RecordUnreadable { path: String },
}

/// A check, how much it weighs and what the card says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckLine {
    #[serde(flatten)]
    pub check: Check,
    pub level: Level,
    pub text: String,
    /// Names this check with what it says: a warning that says something
    /// new has a new id.
    pub id: String,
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
    /// Canonical git remote for opening or cloning the missing project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    pub token: String,
    pub machine_id: String,
    pub machine: Option<String>,
    pub harness: Option<String>,
    pub harness_account: Option<String>,
    /// The destination account's configured directory. Empty uses the agent's default.
    pub trust_config: String,
    /// The session's working folder when already present on this machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trust_folder: Option<String>,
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
    /// Only letting it go is offered: its record could not be read back,
    /// or it is done and its record could not be removed.
    pub only_forget: bool,
    /// The work went into a new worktree, which an undo removes.
    pub worktree: bool,
    /// The branch, or commit, this checkout was on before continuing, and
    /// is back on after an undo.
    pub back_on: Option<String>,
}

/// A run of continuing that waits on the user, with what the card needs
/// to show it whether or not the account still lists the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingRun {
    pub token: String,
    /// The project's folder here.
    pub project: Option<String>,
    pub title: Option<String>,
    pub harness: Option<String>,
    pub harness_account: Option<String>,
    pub machine_id: Option<String>,
    pub machine: Option<String>,
    /// The session is here with all it brought, and only listing it among
    /// those that moved here is left.
    pub taken_in: bool,
    pub waiting: Waiting,
}

/// What an undo of a run that waited did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Undone {
    /// What could not be undone; none when all of it was.
    pub left: Option<String>,
    /// The work had gone into a new worktree.
    pub worktree: bool,
    /// The branch, or commit, the checkout is back on.
    pub back_on: Option<String>,
}

/// How moving a session back went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "outcome"
)]
pub enum MovedBack {
    /// It is not here any more.
    Back {
        /// The machine it is on now, where that is not the one it came
        /// from.
        machine: Option<String>,
        /// Why something of it stayed here; none when all of it was undone.
        left: Option<String>,
        /// Its conversation stayed here.
        conversation: bool,
        /// Files it brought stayed here.
        files: bool,
    },
    /// Whether the account has it there is not known. It goes on neither
    /// here nor back until the account is asked again and answers.
    Unsure {
        reason: String,
        /// Why the account cannot be asked, where it cannot: the user may
        /// then say that the session is not there.
        anyway: Option<CannotAsk>,
    },
    /// It went back and is in the account no more, as one archived there
    /// since. What it has here stays.
    Gone,
}

/// Why this machine cannot ask the account a session moved here in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CannotAsk {
    /// This machine is signed out of it, or does not sync with it.
    SignedOut,
    /// This machine is signed in to another one.
    OtherAccount,
    /// It was deleted from this machine.
    Deleted,
}

/// A session that moved here and has not gone on yet, or is on its way
/// back, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedHere {
    pub token: String,
    pub machine_id: String,
    pub machine: Option<String>,
    /// When it moved, in milliseconds.
    pub at: u64,
    pub checkout: String,
    pub worktree: bool,
    pub branch: Option<String>,
    /// The branch this checkout's own changes were kept on.
    pub kept: Option<String>,
    /// It is on its way back, and whether the account has it there is not
    /// known yet.
    pub returning: bool,
    /// It can be moved back. One that brought messages cannot: they are
    /// sent as it starts.
    pub undo: bool,
    /// The account has the session here, or it is on its way back. False
    /// also while this machine cannot say, as when it is signed out: the
    /// move is still kept then, and is not shown.
    pub here: bool,
    /// The session's name when it moved, and what resuming it here needs,
    /// for a window that did not hear the move end.
    pub title: Option<String>,
    pub continued: Box<Continued>,
}

/// What the window chose on the card.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueChoice {
    /// The claim the machine holding the session offered it under. What it
    /// offers is read from the account.
    #[serde(default)]
    pub claim: Option<String>,
    pub token: String,
    /// The project folders the window has open.
    pub folders: Vec<String>,
    /// Where the work goes; none for where the checks would put it.
    pub into: Option<Destination>,
    /// Another harness account to continue under, by the name the user
    /// gave it.
    pub account: Option<String>,
    /// The ids of the warnings the card showed, which the user went on
    /// past. A warning that stands now and is not among them refuses, so
    /// it is shown first.
    #[serde(default)]
    pub warnings: Vec<String>,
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
    /// Fetching from the account, some of it here.
    Loading,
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
    /// While a step is `loading`, the bytes there are in all, of which
    /// `count` are here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// The remote fetched from.
    pub remote: Option<String>,
}

/// The session continued here: what resuming it needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Continued {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes_missing: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes_too_large: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier: Option<crate::account_sync::moving::Earlier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<Transfer>,
    /// That offer was found in the record rather than made for this
    /// machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transfer_found: bool,
    pub token: String,
    pub harness: String,
    pub harness_account: Option<String>,
    /// A change of login or a pending briefing can choose how to resume.
    /// True rebuilds the briefing, false resumes the placed conversation whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_from_notes: Option<bool>,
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
    /// The work as it was taken, written with the claim of the home so
    /// the machine it came from can tell its own newer work apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took: Option<Took>,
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
        only_forget: bool,
        worktree: bool,
        back_on: Option<String>,
    },
}

impl Continued {
    fn taking(&self) -> Option<Taking<'_>> {
        self.transfer.as_ref().map(|offer| Taking {
            offer,
            found: self.transfer_found,
        })
    }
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

    /// The checks as [`AccountHere::continue_checks`] gives them, read
    /// after the account is asked what changed.
    pub fn continue_checks_now(
        &self,
        token: &str,
        folders: &[String],
        account: Option<&str>,
    ) -> Result<ContinueChecks, String> {
        let engine = self.inner.engine_now()?;
        engine
            .pull(self.inner.time.now())
            .map_err(|e| e.to_string())?;
        self.continue_checks(token, folders, None, account)
    }

    /// Continues the session `choice` names here, telling `progress` as
    /// each step starts and ends; `cancel` stops it between steps.
    pub fn continue_here(
        &self,
        choice: &ContinueChoice,
        progress: impl Fn(ContinueProgress),
        cancel: &Cancel,
    ) -> Result<ContinueOutcome, String> {
        if choice.claim.is_none() {
            return Err("The other machine must be awake to move this session.".into());
        }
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
    pub fn continue_undo(&self, token: &str) -> Result<Undone, String> {
        self.inner.continue_undo(token)
    }

    /// Lets go of the run of the session `token` whose claim could not be
    /// read, keeping the conversation and the work as they are now.
    pub fn continue_forget(&self, token: &str) -> Result<(), String> {
        self.inner.continue_forget(token)
    }

    /// The sessions that moved here and have not gone on yet, and those on
    /// their way back until the account answered.
    pub fn moved_here(&self) -> Vec<MovedHere> {
        let mut all = self.moves_kept().unwrap_or_default();
        all.retain(|one| one.here);
        all
    }

    /// Every move here that is kept, also of a session the account does not
    /// have here now. Fails where what is kept cannot be read, which is not
    /// the same as none.
    pub fn moves_kept(&self) -> Result<Vec<MovedHere>, String> {
        self.inner.moves_kept()
    }

    /// Moves the session `token` back to the machine it came from, which
    /// need not be there: the account is told, and then what the move did
    /// here is undone. What changed here since stays as it is, and the
    /// answer says so. From before `stop` ends its run here, the session
    /// starts here no more and takes no message, also after a restart,
    /// until the account answered. Called again, it asks again, or answers
    /// how it ended until [`AccountHere::moved_back_told`].
    pub fn move_back(
        &self,
        token: &str,
        stop: impl FnOnce() -> Result<(), String>,
    ) -> Result<MovedBack, String> {
        self.inner.move_back(token, None, stop)
    }

    /// The same for the machine that sent the session here under `claim`.
    /// An arrival under another claim is another move, and stays.
    pub fn move_back_of(
        &self,
        token: &str,
        claim: &str,
        stop: impl FnOnce() -> Result<(), String>,
    ) -> Result<MovedBack, String> {
        self.inner.move_back(token, Some(claim), stop)
    }

    /// A window was told how moving the session `token` back ended, and
    /// closed its row.
    pub fn moved_back_told(&self, token: &str) -> Result<(), String> {
        self.inner.moved_back_told(token)
    }

    /// Keeps the move of the session `token` here for good, as it goes on
    /// here. Refuses for one on its way back.
    pub fn stay_here(&self, token: &str) -> Result<(), String> {
        self.inner.keep_move(token)
    }

    /// Every run of continuing that waits on the user, whatever the
    /// account says of its session now.
    pub fn continue_waiting(&self) -> Vec<WaitingRun> {
        self.inner.continue_waiting()
    }
}

/// A run whose claim of the home could not be read, kept until the user
/// claims again, its undo finishes or the user lets it go. It is written
/// to the state folder, so it outlives a restart.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Unsure {
    account_dir: PathBuf,
    /// As in settings, an empty directory means the agent's own login.
    /// Older pending moves have no record of the launch directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    login_directory: Option<String>,
    #[serde(with = "id_text")]
    home: Id,
    /// What of the work is still laid; `None` once an undo took it all
    /// out.
    laid: Option<Laid>,
    /// The conversation placed; `None` once an undo took it out.
    placed: Option<(String, Placed)>,
    continued: Box<Continued>,
    /// The session's name when it was continued.
    #[serde(default)]
    title: Option<String>,
    /// The branch, or commit, the checkout was on before continuing.
    #[serde(default)]
    back_on: Option<String>,
    /// A claim, undo or letting go of it began, and how it ended is not
    /// written yet. Read back so after a restart, what it left is not
    /// known.
    #[serde(default)]
    ending: bool,
    /// Why what is here could not be shown to be what this run left, so
    /// claiming and undoing it are off and only letting it go is offered.
    #[serde(default)]
    doubt: Option<String>,
    /// The session goes on here already, so that its move cannot be undone.
    #[serde(default)]
    went_on: bool,
    /// A claim or undo of it is under way.
    #[serde(skip)]
    busy: bool,
    /// Why its latest state could not be written to the state folder.
    #[serde(skip)]
    unsaved: Option<String>,
    /// It is done with, but its record could not be removed from the
    /// state folder: why.
    #[serde(skip)]
    settled: Option<String>,
}

/// The moves here as a file of the state folder holds them, by token.
type Moves = serde_json::Map<String, serde_json::Value>;

/// The runs that wait on the user, as the state folder holds them.
#[derive(Default)]
pub(super) struct Waits {
    runs: std::collections::HashMap<String, Unsure>,
    /// Entries of the file that could not be read, kept as written, by
    /// token, with why.
    broken: std::collections::BTreeMap<String, (serde_json::Value, String)>,
    /// Why the file could not be read at all. While it holds nothing
    /// continues here and nothing is written over the file.
    unreadable: Option<String>,
    /// The file was read.
    read: bool,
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

#[cfg(test)]
thread_local! {
    /// Taking the file of runs that wait out of the state folder fails on
    /// this thread.
    pub(super) static REMOVAL_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The file in the state folder holding the runs that wait on the user.
const WAITING_FILE: &str = "continuing.json";

/// The least bytes a fetch tells its progress for.
const LOADED_FROM: u64 = 1024 * 1024;

impl Unsure {
    /// Whether nothing of it is undone yet, so that it can still be
    /// claimed.
    fn whole(&self) -> bool {
        self.doubt.is_none() && self.placed.is_some() && self.laid.as_ref().is_some_and(Laid::whole)
    }

    /// Whether only letting it go is offered.
    fn only_forget(&self) -> bool {
        self.settled.is_some() || self.doubt.is_some()
    }

    /// Why it waits, as the card and a second continue say it.
    fn reason(&self) -> String {
        if let Some(error) = &self.settled {
            return format!(
                "It is done, but its record could not be removed from the state folder ({error}), so it would come back after a restart. Let it go once the folder can be written."
            );
        }
        if let Some(doubt) = &self.doubt {
            return format!(
                "{doubt}. Claiming and undoing it are off, since what is here now is not known to be what continuing left: look over {} by hand, then let it go, which keeps the conversation and the work as they are.",
                self.continued.checkout
            );
        }
        let why = if self.busy {
            "It is being claimed or undone."
        } else if self.whole() {
            "It is waiting on its last try: claim it again, or undo it."
        } else {
            "Its undo stopped partway: undo it again, or keep it as it is."
        };
        match &self.unsaved {
            Some(error) => format!(
                "{why} It could not be saved to the state folder ({error}), so it is kept only until Chord quits."
            ),
            None => why.into(),
        }
    }

    fn waiting(&self, reason: String) -> Waiting {
        Waiting {
            reason,
            checkout: self.continued.checkout.clone(),
            kept: self.continued.kept.clone(),
            whole: self.whole() && self.settled.is_none(),
            only_forget: self.only_forget(),
            worktree: self.continued.worktree,
            back_on: self.back_on.clone(),
        }
    }

    fn outcome(&self, reason: String) -> ContinueOutcome {
        let Waiting {
            reason,
            checkout,
            kept,
            whole,
            only_forget,
            worktree,
            back_on,
        } = self.waiting(reason);
        ContinueOutcome::Unsure {
            reason,
            checkout,
            kept,
            whole,
            only_forget,
            worktree,
            back_on,
        }
    }

    fn run(&self, token: &str) -> WaitingRun {
        let continued = &self.continued;
        WaitingRun {
            token: token.to_string(),
            project: Some(continued.project.clone()),
            title: self.title.clone(),
            harness: Some(continued.harness.clone()),
            harness_account: continued.harness_account.clone(),
            machine_id: Some(continued.machine_id.clone()),
            machine: continued.machine.clone(),
            taken_in: false,
            waiting: self.waiting(self.reason()),
        }
    }
}

/// A run whose record could not be read, as the card shows it: only
/// letting it go is offered, since what it did here is not known.
fn broken_run(token: &str, raw: &serde_json::Value, error: &str) -> WaitingRun {
    let text = |at: &[&str]| {
        at.iter()
            .try_fold(raw, |value, key| value.get(key))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    };
    let checkout = text(&["continued", "checkout"]);
    let look = checkout
        .as_deref()
        .map(|dir| format!("look over {dir} by hand"))
        .unwrap_or_else(|| "look over the project by hand".into());
    WaitingRun {
        token: token.to_string(),
        project: text(&["continued", "project"]),
        title: text(&["title"]),
        harness: text(&["continued", "harness"]),
        harness_account: text(&["continued", "harnessAccount"]),
        machine_id: text(&["continued", "machineId"]),
        machine: text(&["continued", "machine"]),
        taken_in: false,
        waiting: Waiting {
            reason: format!(
                "What continuing it here did could not be read back from the state folder ({error}). Undo is off: {look}, then let it go."
            ),
            checkout: checkout.unwrap_or_default(),
            kept: text(&["continued", "kept"]),
            whole: false,
            only_forget: true,
            worktree: false,
            back_on: text(&["backOn"]),
        },
    }
}

/// One run of continuing a session, of which there is one at a time,
/// whether this window or another machine began it.
struct Continues<'a> {
    inner: &'a Inner,
    token: String,
}

impl<'a> Continues<'a> {
    fn begin(inner: &'a Inner, token: &str) -> Result<Self, String> {
        if !super::holding::held(&inner.moves.continues).insert(token.to_string()) {
            return Err("The session is on its way here already.".into());
        }
        Ok(Continues {
            inner,
            token: token.to_string(),
        })
    }
}

impl Drop for Continues<'_> {
    fn drop(&mut self) {
        super::holding::held(&self.inner.moves.continues).remove(&self.token);
    }
}

/// What an undo could not take back.
struct Left {
    said: Option<String>,
    placed: Option<(String, Placed)>,
    laid: Option<Laid>,
    /// Why nothing was undone, when what is here no longer matches what
    /// the run laid: undoing over it would take the user's later work.
    doubt: Option<String>,
}

/// What placing a session's conversation here costs, by token: the head
/// of the conversation's stream and the harness's folder for the account
/// it was read for, and what the card says.
pub(super) type Costs = std::collections::HashMap<String, (String, PathBuf, CheckLine)>;

/// What the checks read, kept for continuing.
struct Read {
    checks: ContinueChecks,
    carrying: Option<Carrying>,
    view: Option<OfferView>,
    project: Option<PathBuf>,
    plan: Option<Plan>,
    placement: Option<(PathBuf, String)>,
}

fn line(check: Check, level: Level, text: impl Into<String>) -> CheckLine {
    use sha2::{Digest, Sha256};
    let text = text.into();
    let named = serde_json::to_vec(&(&check, level, &text)).unwrap_or_default();
    let id = Sha256::digest(named)[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    CheckLine {
        check,
        level,
        text,
        id,
    }
}

fn mb(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

impl Inner {
    pub(super) fn engine_now(&self) -> Result<Arc<Engine>, String> {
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

    /// Checks that need neither a checkout nor an offer in the account.
    pub(super) fn agent_checks(
        &self,
        id: Option<&str>,
        account: Option<&str>,
        from: Option<&crate::carry::Version>,
    ) -> (Vec<CheckLine>, Option<(PathBuf, String)>) {
        let registry = self.settings.registry();
        let Some((id, harness)) = id.and_then(|id| Some((id, registry.adapter_for(id)?))) else {
            return (
                vec![line(
                    Check::NoHarness {
                        harness: id.map(str::to_string),
                    },
                    Level::Refuse,
                    "Its agent is not one this version of Chord runs.",
                )],
                None,
            );
        };
        let name = &harness.describe().name;
        let Some(carry) = harness.carry() else {
            return (vec![line(Check::CannotCarry { harness: id.into() }, Level::Refuse,
                format!("{name} cannot carry a conversation to another machine. Go on from its notes instead."))], None);
        };
        let settings = self.settings.load().settings;
        let named = account.and_then(|name| settings.accounts.list.get(name));
        let mut lines = Vec::new();
        if let (Some(account), None) = (account, named) {
            lines.push(line(
                Check::NoAccount {
                    account: account.into(),
                },
                Level::Refuse,
                format!(
                    "The {name} account {account} is not on this machine. Add it, or pick another."
                ),
            ));
        }
        let vars = &crate::env::environment().vars;
        let directory = named.and_then(|a| a.directories.of(id));
        let dir = crate::account::harness_dir(harness.describe(), &self.home, directory, vars);
        let ctx = CarryCtx {
            account_dir: &dir,
            state_dir: &crate::home::dir(&self.home),
            vars,
        };
        let Ok(here) = carry.version(&ctx) else {
            lines.push(line(
                Check::NoHarness {
                    harness: Some(id.into()),
                },
                Level::Refuse,
                format!("{name} is not installed here. Install it to continue."),
            ));
            return (lines, None);
        };
        if let Some(from) = from {
            let check = Check::Version {
                from: from.to_string(),
                here: here.to_string(),
            };
            match carry.can_place(from, &here) {
                CanPlace::Yes => {}
                CanPlace::Warn(text) => lines.push(line(check, Level::Warn, text)),
                CanPlace::No(text) => lines.push(line(check, Level::Refuse, text)),
            }
        }
        (
            lines,
            (account.is_none() || named.is_some())
                .then(|| (dir, directory.unwrap_or_default().to_owned())),
        )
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
        let view = carrying.as_ref().and_then(|one| {
            let offer = one.offer.as_ref()?;
            let details = offer.details.as_ref()?;
            Some(OfferView {
                machine_id: one.home.to_string(),
                title: details.title.clone(),
                machine: self.label_of(&one.home),
                work: offer.work.clone(),
                worktree: details.worktree.clone(),
                snapshot: offer.snapshot.clone(),
            })
        });
        let (Some(carrying), Some(view)) = (carrying, view) else {
            return Err("That session is not on another machine".into());
        };
        let machine = view.machine.clone();
        let there = machine
            .clone()
            .unwrap_or_else(|| "the other machine".into());
        let (mut lines, placement) = self.agent_checks(
            carrying.harness.as_deref(),
            account_of(account, &carrying).as_deref(),
            carrying.version.as_ref(),
        );
        let account_dir = placement.as_ref().map(|(dir, _)| dir);
        let registry = self.settings.registry();
        let harness = carrying
            .harness
            .as_deref()
            .and_then(|id| registry.adapter_for(id));
        if let Some(stream) = &carrying.stream {
            let slot = self.slot();
            if let Some((_, _, cost)) = slot
                .costs
                .get(token)
                .filter(|(head, dir, _)| *head == stream.head && account_dir == Some(dir))
            {
                lines.push(cost.clone());
            }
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
                carrying
                    .offer
                    .as_ref()
                    .and_then(|o| o.details.as_ref())
                    .map_or_else(
                        || "Open the project on this machine to continue it here.".to_string(),
                        |d| {
                            format!(
                                "Open or clone {} on this machine first.",
                                d.identity.remote()
                            )
                        },
                    ),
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
                        let name = continue_work::kept_name(
                            crate::git::branch(&planned.dir).as_deref(),
                            &self.this_name(),
                            self.time.now(),
                        );
                        lines.push(line(
                            Check::KeepsChanges { name: name.clone() },
                            Level::Info,
                            format!("This checkout has changes of its own. They move to the branch {name} before the work is laid, untracked files included."),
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

        let mut trust_folder = None;
        // A harness may keep a conversation to one folder: asked about the
        // folder it would go on in here.
        if let (
            Some(carry),
            Some(id),
            Some(conversation),
            Some(origin),
            Some(project),
            Some(planned),
        ) = (
            harness.and_then(|harness| harness.carry()),
            carrying.harness.as_deref(),
            carrying.conversation.as_ref(),
            carrying.origin.as_ref(),
            project.as_ref(),
            plan.as_ref(),
        ) {
            let repo = crate::git::workdir(project).unwrap_or_else(|_| project.clone());
            let (_, folder) = folder_here(
                origin,
                view.worktree.as_deref(),
                project,
                &repo,
                &planned.dir,
                false,
            );
            if folder.is_dir() {
                trust_folder = Some(folder.to_string_lossy().into_owned());
            }
            if let Err(text) = carry.goes_on_in(conversation, &folder) {
                lines.push(line(
                    Check::CannotCarry { harness: id.into() },
                    Level::Refuse,
                    text,
                ));
            }
        }

        // What on this machine stops the conversation being placed, read
        // before anything moves.
        if let (Some(carry), Some(id), Some(conversation), Some(dir)) = (
            harness.and_then(|harness| harness.carry()),
            carrying.harness.as_deref(),
            carrying.conversation.as_ref(),
            account_dir,
        ) {
            let ctx = CarryCtx {
                account_dir: dir,
                state_dir: &crate::home::dir(&self.home),
                vars: &crate::env::environment().vars,
            };
            if let Err(text) = carry.ready_here(&ctx, conversation, None) {
                lines.push(line(
                    Check::NotReadyHere { harness: id.into() },
                    Level::Refuse,
                    text,
                ));
            }
        }

        let not_carried = match &view.snapshot {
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
                    Level::Warn,
                    format!(
                        "Left out: {}{more}. They stay on {there}.",
                        named.join("; ")
                    ),
                ));
            }
        }

        if let Some(error) = self.waits().waits.unreadable.clone() {
            let path = self.waiting_path().to_string_lossy().to_string();
            lines.push(line(
                Check::RecordUnreadable { path: path.clone() },
                Level::Refuse,
                format!("What Chord keeps of runs left waiting, in {path}, could not be read ({error}). Nothing continues here until it can; move the file away to start afresh."),
            ));
        }
        let can_continue = !lines.iter().any(|l| l.level == Level::Refuse);
        let warned = lines.iter().any(|l| l.level == Level::Warn);
        let checks = ContinueChecks {
            remote: carrying
                .offer
                .as_ref()
                .and_then(|o| o.details.as_ref())
                .map(|d| d.identity.remote().to_owned()),
            token: token.to_string(),
            machine_id: view.machine_id.clone(),
            machine,
            harness: carrying.harness.clone(),
            harness_account: account_of(account, &carrying),
            trust_folder,
            trust_config: placement
                .as_ref()
                .map(|(_, config)| config.clone())
                .unwrap_or_default(),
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
            placement,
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
        let _one = Continues::begin(self, &choice.token)?;
        // A run left waiting holds the only record of what it changed
        // here; another run would lay and place over it. One whose record
        // cannot be read is refused too, since what it changed is not
        // known.
        {
            let slot = self.waits();
            let waits = &slot.waits;
            if let Some(unsure) = waits.runs.get(&choice.token) {
                return Ok(unsure.outcome(unsure.reason()));
            }
            if let Some((raw, error)) = waits.broken.get(&choice.token) {
                let run = broken_run(&choice.token, raw, error);
                let waiting = run.waiting;
                return Ok(ContinueOutcome::Unsure {
                    reason: waiting.reason,
                    checkout: waiting.checkout,
                    kept: waiting.kept,
                    whole: false,
                    only_forget: true,
                    worktree: waiting.worktree,
                    back_on: waiting.back_on,
                });
            }
        }
        if cancel.is_cancelled() {
            return Ok(ContinueOutcome::Cancelled {
                step: Step::Conversation,
                left: None,
            });
        }
        // The mark an earlier move from here left is settled once this
        // machine is the home again, so it has to read.
        crate::held_moves::read(&self.home, &choice.token)?;
        if choice.claim.is_some() {
            self.engine_now()?
                .pull(self.time.now())
                .map_err(|e| e.to_string())?;
        }
        let read = self.read_checks(
            &choice.token,
            &choice.folders,
            choice.into,
            choice.account.as_deref(),
        )?;
        let unseen = read
            .checks
            .lines
            .iter()
            .any(|l| l.level == Level::Warn && !choice.warnings.contains(&l.id));
        if !read.checks.can_continue || unseen {
            let stops = if read.checks.can_continue {
                Level::Warn
            } else {
                Level::Refuse
            };
            return Ok(ContinueOutcome::Refused {
                lines: read
                    .checks
                    .lines
                    .into_iter()
                    .filter(|l| l.level == stops)
                    .collect(),
            });
        }
        let (Some(carrying), Some(view), Some(project), Some(plan), Some(placement)) = (
            read.carrying,
            read.view,
            read.project,
            read.plan,
            read.placement,
        ) else {
            return Err("That session cannot be continued here".into());
        };
        let engine = self.engine_now()?;
        let offer = carrying.offer.clone();
        if let Some(claim) = &choice.claim {
            let device = engine.this_device().map_err(|e| e.to_string())?;
            let stream = carrying
                .stream
                .as_ref()
                .map(|s| serde_json::json!({"id": s.id, "head": s.head, "seq": s.seq}));
            let stands = offer.as_ref().is_some_and(|offer| {
                offer.details.is_some()
                    && offer.id == *claim
                    && offer.target == device.to_string()
                    && stream.as_ref() == Some(&offer.stream)
                    && view.snapshot == offer.snapshot
                    && view.work == offer.work
            });
            if !stands {
                return Err(CHANGED.into());
            }
        }
        let (account_dir, login_directory) = placement;
        let run = Run {
            transfer: offer,
            transfer_found: choice.claim.is_none(),
            inner: self,
            engine: &engine,
            token: choice.token.clone(),
            progress,
            cancel,
            laid: None,
            placed: None,
            account_dir,
            login_directory,
            account: account_of(choice.account.as_deref(), &carrying),
            warnings: choice.warnings.clone(),
        };
        run.go(carrying, view, project, plan)
    }

    /// Claims the home again for a run whose claim could not be read.
    /// The saved work and placing are read against what is here first;
    /// when they do not match, claiming is off and only letting it go is
    /// offered.
    pub(super) fn continue_claim(&self, token: &str) -> Result<ContinueOutcome, String> {
        let mut unsure = self.take_unsure(token)?;
        if self.took_in(&unsure.continued) {
            // Only its arrival or its own record was left to write.
            if unsure.settled.is_none() {
                if let Err(reason) = self.recover_arrival(token, &mut unsure) {
                    let outcome = unsure.outcome(reason);
                    self.settle_unsure(token, Some(unsure));
                    return Ok(outcome);
                }
            }
            let continued = unsure.continued.clone();
            let _ = self.settle_done(token, unsure);
            return Ok(ContinueOutcome::Continued(continued));
        }
        if unsure.only_forget() {
            self.settle_unsure(token, None);
            return Err("Only letting it go is offered for it".into());
        }
        if !unsure.whole() {
            self.settle_unsure(token, None);
            return Err("Its undo stopped partway: undo it again".into());
        }
        if let Some(outcome) = self.prove(token, &mut unsure, true)? {
            return Ok(outcome);
        }
        if unsure.continued.transfer.is_none() {
            self.mark_ending(token, &mut unsure)?;
        }
        let claim = self.engine_now().and_then(|engine| {
            // A legacy placement can recover an accepted claim, but must
            // never initiate a takeover from a stored copy on restart.
            let (from, change) = match unsure.continued.taking() {
                Some(taking) if taking.offer.details.is_some() && !taking.found => (
                    unsure.home,
                    Change::Take(Some(taking), unsure.continued.took.as_ref()),
                ),
                _ => (
                    engine.this_device().map_err(|e| e.to_string())?,
                    Change::Recover,
                ),
            };
            engine
                .change_home(token, from, change, self.time.now())
                .map_err(|e| e.to_string())
                .and_then(answered)
        });
        let undo = |unsure: Unsure| self.undo_waiting(token, unsure).left;
        Ok(match claim {
            Ok(Claim::Claimed) => {
                let kept = self
                    .keep_transfer(&unsure.continued)
                    .and_then(|()| self.recover_arrival(token, &mut unsure));
                if let Err(reason) = kept {
                    let outcome = unsure.outcome(reason);
                    self.settle_unsure(token, Some(unsure));
                    return Ok(outcome);
                }
                let continued = unsure.continued.clone();
                // A record that cannot be removed stays listed, done with,
                // and is read back after a restart as ending, so only
                // letting it go is offered for it either way.
                let _ = self.settle_done(token, unsure);
                ContinueOutcome::Continued(continued)
            }
            Ok(Claim::Moved(id)) => ContinueOutcome::Moved {
                machine_id: id.to_string(),
                machine: self.label_of(&id),
                left: undo(unsure),
            },
            Ok(Claim::Changed) => ContinueOutcome::Failed {
                step: Step::Home,
                reason: CHANGED.into(),
                left: undo(unsure),
            },
            Ok(Claim::Gone | Claim::DeletedBy(_) | Claim::Unread) => ContinueOutcome::Failed {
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
    pub(super) fn continue_undo(&self, token: &str) -> Result<Undone, String> {
        let mut unsure = self.take_unsure(token)?;
        let took_in = self.took_in(&unsure.continued);
        if took_in || unsure.continued.transfer.is_some() && unsure.whole() {
            self.settle_unsure(token, None);
            return Err("Check the session’s home before undoing the move.".into());
        }

        if unsure.only_forget() {
            self.settle_unsure(token, None);
            return Err("Only letting it go is offered for it".into());
        }
        if let Some(ContinueOutcome::Unsure { reason, .. }) =
            self.prove(token, &mut unsure, false)?
        {
            return Ok(Undone {
                left: Some(reason),
                worktree: unsure.continued.worktree,
                back_on: unsure.back_on.clone(),
            });
        }
        self.mark_ending(token, &mut unsure)?;
        Ok(self.undo_waiting(token, unsure))
    }

    /// Lets go of a run whose claim could not be read. The conversation
    /// and the work stay as they are; a placing still held is kept, as one
    /// resumed is. A run whose record could not be read is let go as
    /// well, its record taken out of the state folder.
    pub(super) fn continue_forget(&self, token: &str) -> Result<(), String> {
        {
            let mut slot = self.waits();
            if let Some(broken) = slot.waits.broken.remove(token) {
                return self.write_waits(&slot.waits).inspect_err(|_| {
                    slot.waits.broken.insert(token.to_string(), broken);
                });
            }
        }
        let mut unsure = self.take_unsure(token)?;
        let waits = unsure.continued.transfer.is_some() && !self.took_in(&unsure.continued);
        if waits && unsure.whole() {
            self.settle_unsure(token, None);
            return Err("Check the session’s home before undoing the move.".into());
        }

        if unsure.settled.is_none() && self.took_in(&unsure.continued) {
            if let Err(error) = self.recover_arrival(token, &mut unsure) {
                self.settle_unsure(token, None);
                return Err(error);
            }
            return self.settle_done(token, unsure);
        }
        if unsure.settled.is_none() {
            self.mark_ending(token, &mut unsure)?;
        }
        // With the account's folder gone, no receipt of it is kept here.
        let account_there = unsure.account_dir.exists();
        if let (Some((harness, placed)), None, true) =
            (&unsure.placed, &unsure.settled, account_there)
        {
            if let Err(error) = self.keep_placing(&unsure.account_dir, harness, placed) {
                self.settle_unsure(token, Some(unsure));
                return Err(error);
            }
        }
        self.settle_done(token, unsure)
    }

    /// Every run that waits on the user, the ones whose record could not
    /// be read among them.
    pub(super) fn continue_waiting(&self) -> Vec<WaitingRun> {
        let slot = self.waits();
        let waits = &slot.waits;
        let mut runs: Vec<WaitingRun> = waits
            .runs
            .iter()
            .map(|(token, unsure)| WaitingRun {
                taken_in: self.took_in(&unsure.continued),
                ..unsure.run(token)
            })
            .chain(
                waits
                    .broken
                    .iter()
                    .map(|(token, (raw, error))| broken_run(token, raw, error)),
            )
            .collect();
        runs.sort_by(|a, b| a.token.cmp(&b.token));
        runs
    }

    fn waiting_path(&self) -> PathBuf {
        crate::home::dir(&self.home).join(WAITING_FILE)
    }

    /// The runs that wait on the user, read from the state folder the
    /// first time. An entry that cannot be read is kept aside as written;
    /// a file that cannot be read at all is left as it is and holds
    /// everything back.
    fn waits(&self) -> std::sync::MutexGuard<'_, super::Slot> {
        let mut slot = self.slot();
        // A file that could not be read holds every run back, so none is
        // kept in memory beside it: reading it again each time lets a
        // repaired file count at once.
        if !slot.waits.read || slot.waits.unreadable.is_some() {
            slot.waits = read_waits(&self.waiting_path());
        }
        slot
    }

    /// Writes the runs that wait on the user to the state folder, or
    /// removes the file when none waits.
    fn write_waits(&self, waits: &Waits) -> Result<(), String> {
        let path = self.waiting_path();
        if let Some(error) = &waits.unreadable {
            return Err(format!(
                "{} could not be read ({error}), so it is left as it is",
                path.to_string_lossy()
            ));
        }
        let mut all = serde_json::Map::new();
        for (token, unsure) in &waits.runs {
            if unsure.settled.is_none() {
                let value = serde_json::to_value(unsure).map_err(|e| e.to_string())?;
                all.insert(token.clone(), value);
            }
        }
        for (token, (raw, _)) in &waits.broken {
            all.insert(token.clone(), raw.clone());
        }
        if all.is_empty() {
            #[cfg(test)]
            if REMOVAL_FAILS.with(std::cell::Cell::get) {
                return Err("removal held back by the test".into());
            }
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_string(&all).map_err(|e| e.to_string())?;
        crate::kept_asks::write_own(&path, &text)
    }

    /// The run waiting on `token`, as the card shows it.
    fn waiting_on(&self, token: &str) -> Option<Waiting> {
        let slot = self.waits();
        let waits = &slot.waits;
        if let Some(unsure) = waits.runs.get(token) {
            return Some(unsure.waiting(unsure.reason()));
        }
        waits
            .broken
            .get(token)
            .map(|(raw, error)| broken_run(token, raw, error).waiting)
    }

    /// Marks the run waiting on `token` busy and answers it; refuses when
    /// none waits or another claim or undo of it is under way.
    fn take_unsure(&self, token: &str) -> Result<Unsure, String> {
        let mut slot = self.waits();
        match slot.waits.runs.get_mut(token) {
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

    /// Ends a claim or undo of the run waiting on `token`, which waits
    /// again as `unsure` says. When that cannot be written, it says so.
    fn settle_unsure(&self, token: &str, unsure: Option<Unsure>) {
        let Some(unsure) = unsure else {
            let mut slot = self.waits();
            if let Some(held) = slot.waits.runs.get_mut(token) {
                held.busy = false;
            }
            return;
        };
        let mut slot = self.waits();
        let went_on = unsure.went_on || slot.waits.runs.get(token).is_some_and(|run| run.went_on);
        slot.waits.runs.insert(
            token.to_string(),
            Unsure {
                went_on,
                busy: false,
                unsaved: None,
                ending: false,
                ..unsure
            },
        );
        if let Err(error) = self.write_waits(&slot.waits) {
            if let Some(held) = slot.waits.runs.get_mut(token) {
                held.unsaved = Some(error);
            }
        }
    }

    /// Reads the run waiting on `token`, taken as `unsure`, against what is
    /// here: its work against what it laid, striking off steps found
    /// undone, and, when `claiming`, its whole work and its placed
    /// conversation as still there. When they do not match, it is marked
    /// in doubt, waits again so and is answered as it waits; an error
    /// reading them leaves it waiting as it was.
    fn prove(
        &self,
        token: &str,
        unsure: &mut Unsure,
        claiming: bool,
    ) -> Result<Option<ContinueOutcome>, String> {
        let doubt = match self.doubt_of(unsure, claiming) {
            Ok(doubt) => doubt,
            Err(error) => {
                self.settle_unsure(token, None);
                return Err(error);
            }
        };
        let Some(doubt) = doubt else {
            return Ok(None);
        };
        unsure.doubt = Some(doubt);
        unsure.busy = false;
        let outcome = unsure.outcome(unsure.reason());
        self.settle_unsure(token, Some(unsure.clone()));
        Ok(Some(outcome))
    }

    /// Why `unsure` does not match what is here, if it does not.
    fn doubt_of(&self, unsure: &mut Unsure, claiming: bool) -> Result<Option<String>, String> {
        let checkout = unsure.continued.checkout.clone();
        if let Some(laid) = unsure.laid.as_mut() {
            match continue_work::reconcile(laid) {
                Ok(()) => {}
                Err(continue_work::WorkError::Refused(why)) => return Ok(Some(why)),
                Err(error) => return Err(error.to_string()),
            }
            if claiming && !laid.whole() {
                return Ok(Some(format!(
                    "Some of what continuing laid in {checkout} is undone already"
                )));
            }
        }
        if !claiming {
            return Ok(None);
        }
        if unsure.continued.worktree && !Path::new(&checkout).is_dir() {
            return Ok(Some(format!("The worktree at {checkout} is gone")));
        }
        let Some((harness_id, placed)) = &unsure.placed else {
            return Ok(None);
        };
        let ctx = CarryCtx {
            account_dir: &unsure.account_dir,
            state_dir: &crate::home::dir(&self.home),
            vars: &crate::env::environment().vars,
        };
        let registry = self.settings.registry();
        let Some(carry) = registry.adapter_for(harness_id).and_then(|h| h.carry()) else {
            return Err(format!("{harness_id} cannot carry a conversation here"));
        };
        // The conversation is read where it resumes, which is a folder of
        // the checkout when the session ran in one.
        let folder = Path::new(&unsure.continued.folder);
        match carry.conversation(&ctx, &placed.session, folder) {
            Ok(found) if carry.same_conversation(&found, &placed.conversation) => Ok(None),
            Ok(_) => Ok(Some(
                "The conversation in the harness account here is not the one continuing placed"
                    .into(),
            )),
            Err(CarryError::NotFound(_)) => Ok(Some(
                "Its conversation is no longer placed in the harness account here".into(),
            )),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Writes down that a claim, undo or letting go of the run waiting on
    /// `token`, taken as `unsure`, begins, so that a restart before its end
    /// is written finds it in doubt. Refuses, and leaves it waiting as it
    /// was, when that cannot be written.
    fn mark_ending(&self, token: &str, unsure: &mut Unsure) -> Result<(), String> {
        let mut slot = self.waits();
        let mut marked = Unsure {
            went_on: unsure.went_on || slot.waits.runs.get(token).is_some_and(|run| run.went_on),
            ending: true,
            ..unsure.clone()
        };
        let was = slot.waits.runs.insert(token.to_string(), marked.clone());
        match self.write_waits(&slot.waits) {
            Ok(()) => {
                marked.unsaved = None;
                slot.waits.runs.insert(token.to_string(), marked.clone());
                *unsure = marked;
                Ok(())
            }
            Err(error) => {
                if let Some(mut was) = was {
                    was.busy = false;
                    slot.waits.runs.insert(token.to_string(), was);
                }
                Err(format!(
                    "Its record could not be written to the state folder ({error}), so nothing was done. Try again once the folder can be written"
                ))
            }
        }
    }

    /// Ends the run waiting on `token` for good. When its record cannot be
    /// taken out of the state folder, it stays listed, done with, until it
    /// can, and the error says why.
    fn settle_done(&self, token: &str, unsure: Unsure) -> Result<(), String> {
        let mut slot = self.waits();
        slot.waits.runs.remove(token);
        match self.write_waits(&slot.waits) {
            Ok(()) => {
                drop(slot);
                Ok(())
            }
            Err(error) => {
                slot.waits.runs.insert(
                    token.to_string(),
                    Unsure {
                        busy: false,
                        settled: Some(error.clone()),
                        ..unsure
                    },
                );
                Err(format!(
                    "Its record could not be removed from the state folder ({error})"
                ))
            }
        }
    }

    /// Undoes the run waiting on `token`: it waits again while its work
    /// is still laid, with the conversation as the undo left it.
    fn undo_waiting(&self, token: &str, unsure: Unsure) -> Undone {
        let left = self.undo_run(
            &unsure.account_dir,
            unsure.placed.clone(),
            unsure.laid.clone(),
        );
        let worktree = unsure.continued.worktree;
        let back_on = unsure.back_on.clone();
        let waits = left.laid.is_some() || left.placed.is_some();
        let said = if waits {
            let doubted = left.doubt.is_some();
            self.settle_unsure(
                token,
                Some(Unsure {
                    laid: left.laid,
                    placed: left.placed,
                    doubt: left.doubt.or(unsure.doubt.clone()),
                    ..unsure
                }),
            );
            left.said.map(|said| {
                if doubted {
                    said
                } else {
                    format!("{said}. Undo can be tried again")
                }
            })
        } else {
            match self.settle_done(token, unsure) {
                Ok(()) => left.said,
                Err(error) => Some(left.said.unwrap_or(error)),
            }
        };
        Undone {
            left: said,
            worktree,
            back_on,
        }
    }

    /// Keeps a placing for good through its harness's carry part, or, where
    /// this Chord no longer carries for that harness, by discarding its
    /// receipt.
    fn keep_placing(
        &self,
        account_dir: &Path,
        harness: &str,
        placed: &Placed,
    ) -> Result<(), String> {
        let ctx = CarryCtx {
            account_dir,
            state_dir: &crate::home::dir(&self.home),
            vars: &crate::env::environment().vars,
        };
        let registry = self.settings.registry();
        match registry.adapter_for(harness).and_then(|h| h.carry()) {
            Some(carry) => carry.keep(&ctx, placed),
            None => ctx.discard_receipt(placed),
        }
        .map_err(|error| error.to_string())
    }

    /// Whether what came with the claim of `continued` was taken in here,
    /// after which the session may have started and sent it.
    fn took_in(&self, continued: &Continued) -> bool {
        continued.transfer.as_ref().is_some_and(|ticket| {
            crate::held_moves::took_in(&self.home, &continued.token, &ticket.id).unwrap_or(false)
        })
    }

    /// Saves the queue and pending requests before releasing the journal.
    fn keep_transfer(&self, continued: &Continued) -> Result<(), String> {
        self.came_back(&continued.token)?;
        if let Some(ticket) = &continued.transfer {
            crate::kept_asks::take_in(
                &crate::kept_asks::path(&self.home),
                &continued.placed.session,
                &ticket.asks,
            )?;
            crate::held_moves::take_transfer(
                &self.home,
                &continued.token,
                &continued.harness,
                &continued.placed.session,
                &ticket.id,
                &ticket.queue,
            )?;
        }
        Ok(())
    }

    /// A claim can be confirmed after a restart. Its optional stream may
    /// already have been retired by the source.
    fn recover_arrival(&self, token: &str, unsure: &mut Unsure) -> Result<(), String> {
        let continued = &mut unsure.continued;
        continued.notes_missing &= self.settings.load().settings.notes_on;
        continued.notes_too_large &= continued.notes_missing;
        if continued.notes_missing {
            let snapshot = continued
                .transfer
                .as_ref()
                .and_then(|offer| offer.details.as_ref()?.notes.as_ref())
                .and_then(|notes| {
                    super::conversations::fetch_notes(self.engine_now().ok()?.as_ref(), notes)
                });
            self.merge_notes(continued, snapshot);
        }
        self.arrive(token, unsure)
    }

    fn merge_notes(&self, continued: &mut Continued, snapshot: Option<crate::notes::Snapshot>) {
        if let Some(snapshot) = snapshot {
            continued.notes_missing = self.settings.load().settings.notes_on
                && crate::notes::Notes::open(&self.home)
                    .and_then(|store| store.take_in(&continued.token, &snapshot))
                    .is_err();
        }
    }

    /// Finishes a move the account has here now. An error says why the move
    /// is not kept yet: its record stays then, and [`Inner::arrive`] is
    /// tried again.
    fn arrive(&self, token: &str, unsure: &Unsure) -> Result<(), String> {
        // A transfer can already be taken in when saving the login fails.
        // Every retry binds the placed copy before making its row available.
        let harness = &unsure.continued.harness;
        let placed = &unsure.continued.placed;
        let account = unsure.continued.harness_account.as_deref();
        let registry = self.settings.registry();
        let settings;
        let directory = match unsure.login_directory.as_deref() {
            Some(dir) => Some(dir),
            None => {
                settings = self.settings.load().settings;
                account
                    .and_then(|name| settings.accounts.list.get(name))
                    .and_then(|account| account.directories.of(harness))
            }
        };
        let login =
            crate::account_logins::resolve_at(&registry, &self.home, harness, directory, account)?;
        crate::session_store::SessionStore::new(&self.home, self.sink.clone()).arrival_login(
            &placed.session,
            token,
            login,
        )?;
        self.brought_back(token);
        if let Some(runner) = self.slot().runner.as_ref() {
            runner.wake();
        }
        let arrived = self.record_arrival(token, unsure);
        if arrived.is_err() && unsure.continued.transfer.is_none() {
            // The window that made this move hears how it ended, and gives
            // the session its row. A receipt left behind is only ever read
            // to undo a placing.
            let _ = self.keep_placing(&unsure.account_dir, harness, placed);
            return Ok(());
        }
        arrived
    }

    /// Lists the session `token` among those that moved here, which is what
    /// gives it a row where no window made the move.
    fn record_arrival(&self, token: &str, unsure: &Unsure) -> Result<(), String> {
        // Messages that came along are sent as the session starts, and what
        // was said here is not moved back.
        let queued = unsure
            .continued
            .transfer
            .as_ref()
            .is_some_and(|ticket| !ticket.queue.is_empty());
        if !self.keep_arrival(token, unsure, queued)? {
            if let Some((harness, placed)) = &unsure.placed {
                // A receipt left behind is only ever read to undo a placing.
                let _ = self.keep_placing(&unsure.account_dir, harness, placed);
            }
        }
        self.poke();
        Ok(())
    }

    /// Edits what is kept of the moves here, in the state folder, until
    /// the first message sent here. Answers what
    /// `edit` does. Entries that do not read are left as they are.
    pub(super) fn moves_here<T>(
        &self,
        edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> T,
    ) -> Result<T, String> {
        self.edit_moves(false, edit)
    }

    /// Edits the moves here, those that stay among them. They are kept in a
    /// file of their own: an earlier version of Chord offers every move of
    /// [`crate::held_moves::MOVED_HERE`] to be undone. With `aside`, a file
    /// that is damaged is set aside under another name and begun anew.
    fn edit_moves<T>(
        &self,
        aside: bool,
        edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> T,
    ) -> Result<T, String> {
        let _one = super::holding::held(&self.moves.here);
        let undoable = self.read_kept(crate::held_moves::MOVED_HERE, aside)?;
        let staying = self.read_kept(crate::held_moves::STAYS_HERE, aside)?;
        // One in both was being written as one that stays.
        let mut all = undoable.clone();
        all.extend(staying.clone());
        let done = edit(&mut all);
        let (stays, moved): (Moves, Moves) = all
            .into_iter()
            .partition(|(_, entry)| crate::held_moves::stays(entry));
        if stays != staying {
            self.write_kept(crate::held_moves::STAYS_HERE, &stays)?;
        }
        if moved != undoable {
            self.write_kept(crate::held_moves::MOVED_HERE, &moved)?;
        }
        Ok(done)
    }

    /// One of the two files of the moves here. The caller holds the lock on
    /// them. With `aside`, a damaged one is set aside under another name and
    /// reads as empty.
    fn read_kept(&self, name: &str, aside: bool) -> Result<Moves, String> {
        let path = crate::home::dir(&self.home).join(name);
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(all) => Ok(all),
                Err(_) if aside => std::fs::rename(&path, path.with_extension("damaged"))
                    .map(|()| Moves::new())
                    .map_err(|e| format!("{}: {e}", path.display())),
                Err(e) => Err(format!("{} could not be read ({e})", path.display())),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Moves::new()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    fn write_kept(&self, name: &str, all: &Moves) -> Result<(), String> {
        let path = crate::home::dir(&self.home).join(name);
        if all.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_string(all).map_err(|e| e.to_string())?;
        crate::kept_asks::write_own(&path, &text)
    }

    /// Keeps the move of `token` here, in place of an earlier one. One that
    /// `stays` is not undone, and one that went on here meanwhile is not
    /// kept. Answers whether it can be undone.
    fn keep_arrival(&self, token: &str, unsure: &Unsure, stays: bool) -> Result<bool, String> {
        let mut value = serde_json::to_value(unsure).map_err(|e| e.to_string())?;
        value["movedAt"] = self.time.now().into();
        if stays {
            value["stays"] = true.into();
        }
        if let Ok(engine) = self.engine_now() {
            value["account"] = engine.account_id().to_string().into();
        }
        self.edit_moves(true, |all| {
            let went_on = unsure.went_on
                || self
                    .waits()
                    .waits
                    .runs
                    .get(token)
                    .is_some_and(|run| run.went_on);
            if went_on {
                all.remove(token);
            } else {
                all.insert(token.to_string(), value);
            }
            !went_on && !stays
        })
    }

    /// Notes that the session `token` goes on here in the record of its
    /// move, where that still waits: once that is over it is not kept to
    /// be undone. Answers whether there is such a record, and fails where
    /// the note could not be written.
    fn note_went_on(&self, token: &str) -> Result<bool, String> {
        let mut slot = self.waits();
        let Some(run) = slot.waits.runs.get_mut(token) else {
            return Ok(false);
        };
        if run.went_on && run.unsaved.is_none() {
            return Ok(true);
        }
        run.went_on = true;
        let saved = self.write_waits(&slot.waits);
        if let Some(run) = slot.waits.runs.get_mut(token) {
            run.unsaved = saved.as_ref().err().cloned();
        }
        saved.map(|()| true)
    }

    fn moves_kept(&self) -> Result<Vec<MovedHere>, String> {
        let all = self.moves_here(|all| all.clone())?;
        if all.is_empty() {
            return Ok(Vec::new());
        }
        let here = self
            .engine_now()
            .and_then(|engine| engine.homed_here().map_err(|e| e.to_string()))
            .unwrap_or_default();
        let listed = all
            .into_iter()
            .filter_map(|(token, value)| {
                let at = value["movedAt"].as_u64()?;
                let returning = crate::held_moves::returning(&value);
                let undo = !returning && !crate::held_moves::stays(&value);
                let one: Unsure = serde_json::from_value(value).ok()?;
                Some(MovedHere {
                    here: returning || here.contains(&token),
                    token,
                    machine_id: one.continued.machine_id.clone(),
                    machine: one.continued.machine.clone(),
                    at,
                    checkout: one.continued.checkout.clone(),
                    worktree: one.continued.worktree,
                    branch: one.continued.branch.clone(),
                    kept: one.continued.kept.clone(),
                    returning,
                    undo,
                    title: one.title,
                    continued: one.continued,
                })
            })
            .collect();
        Ok(listed)
    }

    fn move_back(
        &self,
        token: &str,
        claim: Option<&str>,
        stop: impl FnOnce() -> Result<(), String>,
    ) -> Result<MovedBack, String> {
        // None begins while those under way are settled for a sign-out.
        let _starting = self.moves.starting.read().map_err(|e| e.to_string())?;
        let lock = self.moves.session(token);
        let _guard = super::holding::held(&lock);
        self.give_back(token, claim, stop)
    }

    /// The account the session of `entry` moved in, to be asked about it.
    fn account_of_move(
        &self,
        entry: &serde_json::Value,
    ) -> Result<Arc<Engine>, (String, CannotAsk)> {
        if entry["accountDeleted"] == true {
            return Err((
                "The account it moved here in was deleted.".into(),
                CannotAsk::Deleted,
            ));
        }
        let engine = self.engine_now();
        let now = match &engine {
            Ok(engine) => Some(engine.account_id()),
            Err(_) => self.account().ok(),
        };
        let other = entry["account"]
            .as_str()
            .is_some_and(|account| now.is_some_and(|now| account != now.to_string()));
        if other {
            return Err((
                "It moved here in another account. Sign in to that one.".into(),
                CannotAsk::OtherAccount,
            ));
        }
        engine.map_err(|reason| (reason, CannotAsk::SignedOut))
    }

    /// Moves the session `token` back, its lock held by the caller. An
    /// error says that it is still here, for certain: no write that gives
    /// it back was sent, or the account has it here.
    fn give_back(
        &self,
        token: &str,
        claim: Option<&str>,
        stop: impl FnOnce() -> Result<(), String>,
    ) -> Result<MovedBack, String> {
        const NO_LONGER: &str = "This session can no longer be moved back this way.";
        let Some(entry) = self.moves_here(|all| all.get(token).cloned())? else {
            // An earlier request ended the way back, whoever heard of it.
            let engine = self.engine_now().map_err(|_| NO_LONGER)?;
            return match engine.homed_elsewhere(token).map_err(|e| e.to_string())? {
                Some(id) => Ok(MovedBack::Back {
                    machine: Some(self.name_of(&id)),
                    left: None,
                    conversation: false,
                    files: false,
                }),
                None => Err(NO_LONGER.into()),
            };
        };
        if claim.is_some() && claim != crate::held_moves::claim_of(&entry) {
            return Err("It moved here again since. That move is another one.".into());
        }
        if crate::held_moves::stays(&entry) {
            return Err(NO_LONGER.into());
        }
        if let Some(went) = crate::held_moves::went_back(&entry) {
            return serde_json::from_value(went.clone()).map_err(|e| e.to_string());
        }
        let one: Unsure = serde_json::from_value(entry.clone()).map_err(|_| NO_LONGER)?;
        // Whether the account may have it there already. Until then nothing
        // was sent, and it stays here where it cannot be.
        let asked = std::cell::Cell::new(crate::held_moves::asked_back(&entry));
        let not_now = |reason: String, anyway: Option<CannotAsk>| {
            if asked.get() {
                return Ok(MovedBack::Unsure { reason, anyway });
            }
            self.not_returning(token);
            Err(reason)
        };
        if let Err(reason) = crate::held_moves::check(&self.home, token) {
            return not_now(reason, None);
        }
        let engine = match self.account_of_move(&entry) {
            Ok(engine) => engine,
            Err((reason, why)) => return not_now(reason, Some(why)),
        };
        // Saved before its run ends, so that no start or message comes in
        // between.
        let mark = |field: &'static str| {
            self.moves_here(|all| {
                if let Some(value) = all.get_mut(token) {
                    value[field] = true.into();
                }
            })
        };
        if let Err(reason) = mark("goingBack").and_then(|()| stop()) {
            return not_now(reason, None);
        }
        let sending = || {
            mark("asked")?;
            asked.set(true);
            Ok(())
        };
        let change = Change::GiveBack(&sending);
        // An answer that says nothing of the home leaves open what became
        // of an earlier request whose answer was lost.
        let machine = match engine.change_home(token, one.home, change, self.time.now()) {
            Ok(Claim::Claimed) => None,
            Ok(Claim::Moved(id)) => Some(self.name_of(&id)),
            Err(error) => return not_now(error.to_string(), None),
            Ok(Claim::Unread) => return not_now(UNREAD_BACK.into(), None),
            Ok(Claim::Gone | Claim::DeletedBy(_)) if asked.get() => {
                // It was there, and was archived there since: only the home
                // deletes a session.
                if let Some((harness, placed)) = &one.placed {
                    let _ = self.keep_placing(&one.account_dir, harness, placed);
                }
                return Ok(self.went_back(token, &one, MovedBack::Gone));
            }
            Ok(Claim::Gone | Claim::DeletedBy(_)) => {
                self.not_returning(token);
                self.keep_move(token)?;
                return Err("The session is no longer in the account.".into());
            }
            Ok(Claim::Changed) => {
                self.not_returning(token);
                return Err("The account could not confirm the session’s home.".into());
            }
        };
        let left = self.undo_run(&one.account_dir, one.placed.clone(), one.laid.clone());
        if let Some((harness, placed)) = &left.placed {
            let _ = self.keep_placing(&one.account_dir, harness, placed);
        }
        let back = MovedBack::Back {
            machine,
            left: left.said,
            conversation: left.placed.is_some(),
            files: left.laid.is_some(),
        };
        Ok(self.went_back(token, &one, back))
    }

    fn name_of(&self, id: &Id) -> String {
        self.label_of(id)
            .unwrap_or_else(|| "another machine".into())
    }

    /// The session `token` stays here after all, and can still be moved
    /// back.
    fn not_returning(&self, token: &str) {
        let _ = self.moves_here(|all| {
            if let Some(entry) = all.get_mut(token).and_then(|value| value.as_object_mut()) {
                entry.remove("goingBack");
                entry.remove("asked");
            }
        });
    }

    /// Keeps how the way back of the session `token` ended until a window
    /// says it was told: one that reloaded meanwhile, or was not there,
    /// asks again.
    fn went_back(&self, token: &str, one: &Unsure, back: MovedBack) -> MovedBack {
        let _ = crate::kept_asks::went_elsewhere(
            &crate::kept_asks::path(&self.home),
            &one.continued.placed.session,
        );
        let _ = self.moves_here(|all| {
            let ticket = one.continued.transfer.as_ref().map(|t| t.id.as_str());
            // It can have moved here anew since it went back.
            if let Some(entry) = all
                .get_mut(token)
                .filter(|entry| crate::held_moves::claim_of(entry) == ticket)
            {
                entry["went"] = serde_json::to_value(&back).unwrap_or_default();
            }
        });
        if let Some(runner) = self.slot().runner.as_ref() {
            runner.wake();
        }
        self.poke();
        back
    }

    fn moved_back_told(&self, token: &str) -> Result<(), String> {
        let lock = self.moves.session(token);
        let _guard = super::holding::held(&lock);
        let entry = self.moves_here(|all| all.get(token).cloned())?;
        if entry
            .as_ref()
            .and_then(crate::held_moves::went_back)
            .is_none()
        {
            return Ok(());
        }
        // Its row is closed, though the rows last told can still hold it:
        // written again, it would be a session of this machine.
        self.slot().held.rows.retain(|row| row.token != token);
        self.moves_here(|all| all.remove(token)).map(|_| ())
    }

    /// The moves back whose write was sent and whose end is not known, and
    /// those a stop of Chord cut off before it was.
    fn returning_now(&self) -> Vec<String> {
        let all = self.moves_here(|all| all.clone()).unwrap_or_default();
        all.into_iter()
            .filter(|(_, entry)| {
                crate::held_moves::returning(entry) && crate::held_moves::went_back(entry).is_none()
            })
            .map(|(token, _)| token)
            .collect()
    }

    /// Finishes every move back while the account can still be asked. The
    /// caller holds off new ones.
    pub(super) fn settle_moves_back(&self) -> Result<(), String> {
        let mut settled = Ok(());
        for token in self.returning_now() {
            let lock = self.moves.session(&token);
            let _guard = super::holding::held(&lock);
            let entry = self.moves_here(|all| all.get(&token).cloned());
            if !entry.is_ok_and(|entry| entry.is_some_and(|e| crate::held_moves::asked_back(&e))) {
                self.not_returning(&token);
                continue;
            }
            // Its run ended before the write was sent. One that errs is
            // still here, and settled so.
            if let Ok(MovedBack::Unsure { reason, .. }) = self.give_back(&token, None, || Ok(())) {
                settled = settled.and(Err(reason));
            }
        }
        settled
    }

    /// Lets go of the moves here made in `account`, which is deleted, so
    /// that none can be undone. One the account may have had back there
    /// stays until the user says that it is not, and is known to be of a
    /// deleted account.
    pub(super) fn release_moves_here_of(&self, account: &Id) {
        let all = self.moves_here(|all| all.clone()).unwrap_or_default();
        for (token, entry) in all {
            if entry["account"] != account.to_string().as_str() {
                continue;
            }
            let lock = self.moves.session(&token);
            let _guard = super::holding::held(&lock);
            if self.keep_move(&token).is_err() {
                let _ = self.moves_here(|all| {
                    if let Some(entry) = all.get_mut(&token) {
                        entry["accountDeleted"] = true.into();
                    }
                });
            }
        }
    }

    /// Starts a session here again that the account may have back where it
    /// came from, once the user confirmed that it is not there, while the
    /// account cannot be asked. Whether `token` was on its way back.
    pub(super) fn returns_anyway(&self, token: &str) -> Result<bool, String> {
        let entry = self
            .moves_here(|all| all.get(token).cloned())?
            .filter(crate::held_moves::returning);
        let Some(entry) = entry else {
            return Ok(false);
        };
        if crate::held_moves::went_back(&entry).is_some() {
            return Err("The session went back. Move it here from there.".into());
        }
        if self.account_of_move(&entry).is_ok() {
            return Err(
                "Your account can be asked again, and will say where the session is.".into(),
            );
        }
        self.not_returning(token);
        self.keep_move(token)?;
        Ok(true)
    }

    /// Takes the move of `token` out of those that can be undone, keeping
    /// what it placed. Refuses for one on its way back that the account may
    /// have there, and where it cannot be made sure that the move is not
    /// undone later. The file of the moves that stay offers no way back, so
    /// it does not matter to that whether it reads.
    pub(super) fn keep_move(&self, token: &str) -> Result<(), String> {
        use crate::held_moves::{MOVED_HERE, STAYS_HERE};
        let one = {
            let _one = super::holding::held(&self.moves.here);
            let mut all = match self.read_kept(MOVED_HERE, true) {
                Ok(all) => all,
                // A move that still waits is not in the file yet.
                Err(_) if self.note_went_on(token)? => return Ok(()),
                Err(why) => {
                    return Err(format!(
                        "Chord cannot tell whether this session can still be moved back, so it does not go on here yet. {why}"
                    ))
                }
            };
            if let Some(value) = all
                .get(token)
                .filter(|value| crate::held_moves::returning(value))
            {
                return Err(crate::held_moves::returning_words(value));
            }
            self.note_went_on(token)?;
            let one = all.remove(token);
            if one.is_some() {
                self.write_kept(MOVED_HERE, &all)?;
            }
            // One left here is only listed longer.
            if let Ok(mut stays) = self.read_kept(STAYS_HERE, false) {
                if stays.remove(token).is_some() {
                    let _ = self.write_kept(STAYS_HERE, &stays);
                }
            }
            one
        }
        // What one that brought messages placed is kept already.
        .filter(|value| !crate::held_moves::stays(value))
        .and_then(|value| serde_json::from_value::<Unsure>(value).ok());
        if let Some((one, (harness, placed))) =
            one.and_then(|one| one.placed.clone().map(|placed| (one, placed)))
        {
            // A receipt left behind is only ever read to undo a placing.
            let _ = self.keep_placing(&one.account_dir, &harness, &placed);
        }
        Ok(())
    }

    /// Lets go of the moves here of the sessions `tokens`, archived here,
    /// so that none is offered to go back. One on its way back stays until
    /// the account answered.
    pub(super) fn not_moved_back(&self, tokens: &[String]) {
        for token in tokens {
            let _ = self.moved_back_told(token);
            let _ = self.keep_move(token);
        }
    }

    /// Takes out the conversation placed and the work laid, in that
    /// order; answers what could not be. Every undo goes through here, so
    /// the work is read against what is here first, at the moment the
    /// undo acts: when the checkout or worktree holds anything the run
    /// did not lay, ignored files included, nothing is undone.
    fn undo_run(
        &self,
        account_dir: &Path,
        placed: Option<(String, Placed)>,
        laid: Option<Laid>,
    ) -> Left {
        let mut laid = laid;
        if let Some(held) = laid.as_mut() {
            if let Err(error) = continue_work::reconcile(held) {
                let doubt = match &error {
                    continue_work::WorkError::Refused(why) => Some(why.clone()),
                    _ => None,
                };
                return Left {
                    said: Some(error.to_string()),
                    placed,
                    laid,
                    doubt,
                };
            }
        }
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
            doubt: None,
        }
    }
}

/// Reads the runs that wait on the user from `path`.
fn read_waits(path: &Path) -> Waits {
    let mut waits = Waits {
        read: true,
        ..Waits::default()
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return waits,
        Err(e) => {
            waits.unreadable = Some(e.to_string());
            return waits;
        }
    };
    let all = match serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes) {
        Ok(all) => all,
        Err(e) => {
            waits.unreadable = Some(e.to_string());
            return waits;
        }
    };
    for (token, raw) in all {
        match serde_json::from_value::<Unsure>(raw.clone()) {
            Ok(mut unsure) => {
                if unsure.ending && unsure.doubt.is_none() {
                    unsure.doubt = Some(
                        "Chord stopped, or could not write down how it ended, while it was being claimed, undone or let go".into(),
                    );
                }
                waits.runs.insert(token, unsure);
            }
            Err(e) => {
                waits.broken.insert(token, (raw, e.to_string()));
            }
        }
    }
    waits
}

/// Why a claim that no longer matches the record was not made.
const CHANGED: &str = "The session changed during the move. Try again.";

/// Why a claim waits for the account.
const UNREAD: &str = "Chord could not confirm which machine holds this session. Try again.";

/// Why a return waits for the account.
const UNREAD_BACK: &str = "Chord could not confirm which machine holds this session.";

/// A claim's answer, as an error when it says nothing of who the home is:
/// an earlier claim may have reached the account, so nothing is undone.
fn answered(claim: Claim) -> Result<Claim, String> {
    match claim {
        Claim::Unread => Err(UNREAD.into()),
        claim => Ok(claim),
    }
}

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
    transfer: Option<Transfer>,
    transfer_found: bool,
    inner: &'a Inner,
    engine: &'a Engine,
    token: String,
    progress: &'a dyn Fn(ContinueProgress),
    cancel: &'a Cancel,
    laid: Option<Laid>,
    placed: Option<(String, Placed)>,
    account_dir: PathBuf,
    login_directory: String,
    /// The harness account it goes on under here; none for the agent's own.
    account: Option<String>,
    /// The ids of the warnings the user went on past.
    warnings: Vec<String>,
}

/// A different login has no prompt cache. Read the placed copy, which
/// includes any turn that ended while the move waited on its source.
fn switch_from_notes(
    notes_on: bool,
    registry: &crate::adapter::Registry,
    harness: &dyn crate::adapter::Harness,
    account_dir: &Path,
    target: &Target,
    session: &str,
) -> bool {
    if !notes_on {
        return false;
    }
    if !harness.caps().resumes_across_accounts {
        return true;
    }
    let Some(records) = harness.records() else {
        return false;
    };
    let held = crate::rewind::Held::new(Some(&target.home));
    let ctx = crate::records::RecordsCtx::new(
        registry,
        harness.describe(),
        &target.home,
        account_dir.to_str(),
        &crate::env::environment().vars,
        &held,
    );
    let take = crate::records::TakeUp {
        notes_on: true,
        notes: &|_| None,
        // Only the context is needed here. The first run reads the briefing.
        now: 0,
        always: false,
    };
    let judged = records.going_on(
        &ctx,
        &target.project_root,
        Some(&target.folder),
        session,
        &take,
    );
    judged
        .context
        .is_some_and(|size| size >= crate::going_on::LARGE)
}

/// What the agents' own login goes by where an account is named, which no
/// account of the user's can be called.
pub(super) const OWN_ACCOUNT: &str = "Default";

/// The harness account a session goes on under here: the one `chosen`, or
/// else the one it ran under. None is the agent's own login.
fn account_of(chosen: Option<&str>, carrying: &Carrying) -> Option<String> {
    match chosen {
        Some(own) if own.eq_ignore_ascii_case(OWN_ACCOUNT) => None,
        Some(name) => Some(name.to_string()),
        None => carrying.harness_account.clone(),
    }
}

/// How a step ended short of done.
enum Stop {
    /// A check read once the conversation came refuses, or warns of what
    /// the user has not gone on past; nothing was done.
    Refused(Vec<CheckLine>),
    Failed(String),
    Cancelled,
    Moved(Id),
    /// The claim's outcome could not be read; nothing is undone.
    Unsure(String, Id, Box<Continued>),
}

impl From<FetchError> for Stop {
    fn from(error: FetchError) -> Self {
        match error {
            FetchError::Cancelled => Stop::Cancelled,
            FetchError::Gone => Stop::Failed("It is no longer in the account.".into()),
            FetchError::Stale => Stop::Failed(
                "The account holds another copy than the one the session named. Try again shortly."
                    .into(),
            ),
            FetchError::Broken(why) => Stop::Failed(format!("It did not check: {why}.")),
            FetchError::Api(error) => Stop::Failed(error.to_string()),
        }
    }
}

impl From<Unfetched> for Stop {
    fn from(error: Unfetched) -> Self {
        match error {
            Unfetched::NotThere => {
                Stop::Failed("Its conversation has not reached the account.".into())
            }
            Unfetched::Stream(error) => error.into(),
            Unfetched::Unread(error) => Stop::Failed(error.to_string()),
        }
    }
}

impl Run<'_> {
    fn tell(&self, step: Step, state: StepState, count: Option<u64>, remote: Option<String>) {
        (self.progress)(ContinueProgress {
            token: self.token.clone(),
            step,
            state,
            count,
            total: None,
            remote,
        });
    }

    /// Tells how much of what the step `step` fetches is here, where it is
    /// enough to take a while.
    fn tell_loaded(&self, step: Step, count: u64, total: u64) {
        if total >= LOADED_FROM {
            (self.progress)(ContinueProgress {
                token: self.token.clone(),
                step,
                state: StepState::Loading,
                count: Some(count),
                total: Some(total),
                remote: None,
            });
        }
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
        view: OfferView,
        project: PathBuf,
        plan: Plan,
    ) -> Result<ContinueOutcome, String> {
        let mut step = Step::Conversation;
        let result = self.steps(&carrying, &view, &project, &plan, &mut step);
        match result {
            Ok(continued) => {
                self.inner.slot().costs.remove(&self.token);
                Ok(ContinueOutcome::Continued(Box::new(continued)))
            }
            Err(Stop::Unsure(reason, home, continued)) => {
                self.tell(step, StepState::Failed, None, None);
                let (Some(laid), Some(placed)) = (self.laid.take(), self.placed.take()) else {
                    return Err("A run with no work laid cannot be unsure of its home".into());
                };
                let mut slot = self.inner.waits();
                let mut unsure = Unsure {
                    went_on: slot
                        .waits
                        .runs
                        .get(&self.token)
                        .is_some_and(|run| run.went_on),
                    account_dir: self.account_dir.clone(),
                    login_directory: Some(self.login_directory.clone()),
                    home,
                    back_on: laid.was_on(),
                    laid: Some(laid),
                    placed: Some(placed),
                    continued,
                    title: view.title.clone(),
                    busy: false,
                    unsaved: None,
                    settled: None,
                    ending: false,
                    doubt: None,
                };
                slot.waits.runs.insert(self.token.clone(), unsure.clone());
                if let Err(error) = self.inner.write_waits(&slot.waits) {
                    unsure.unsaved = Some(error.clone());
                    if let Some(held) = slot.waits.runs.get_mut(&self.token) {
                        held.unsaved = Some(error);
                    }
                }
                let saved = match &unsure.unsaved {
                    Some(error) => format!(
                        " It could not be saved to the state folder ({error}), so it is kept only until Chord quits."
                    ),
                    None => String::new(),
                };
                Ok(unsure.outcome(format!("{reason}{saved}")))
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
                    Stop::Refused(lines) => ContinueOutcome::Refused { lines },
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

    fn fetch(&self, step: Step, stream: &Id, head: &str, most: u64) -> Result<Vec<Vec<u8>>, Stop> {
        let keys = self
            .engine
            .epoch_keys()
            .map_err(|e| Stop::Failed(e.to_string()))?;
        let account = self.engine.account_id();
        let stop = |done: u64, total: u64| {
            self.tell_loaded(step, done, total);
            self.cancel.is_cancelled()
        };
        let fetched = fetch_stream(
            self.engine.api(),
            &keys,
            &account,
            stream,
            head,
            most,
            &stop,
        );
        fetched.map_err(Stop::from)
    }

    fn steps(
        &mut self,
        carrying: &Carrying,
        view: &OfferView,
        project: &Path,
        plan: &Plan,
        step: &mut Step,
    ) -> Result<Continued, Stop> {
        let harness_id = carrying.harness.clone().unwrap_or_default();
        let (Some(origin), Some(stream)) = (carrying.origin.clone(), carrying.stream.clone())
        else {
            return Err(Unfetched::NotThere.into());
        };

        *step = Step::Conversation;
        self.stop_if_cancelled()?;
        self.tell(Step::Conversation, StepState::Started, None, None);
        let carried = fetch_carried(self.engine, carrying, &|done, total| {
            self.tell_loaded(Step::Conversation, done, total);
            self.cancel.is_cancelled()
        })?;
        let bytes: u64 = carried.files.iter().map(|f| f.bytes.len() as u64).sum();
        let registry = self.inner.settings.registry();
        let harness = registry
            .adapter_for(&harness_id)
            .ok_or_else(|| Stop::Failed("Its agent is not installed here.".into()))?;
        let carry = harness
            .carry()
            .ok_or_else(|| Stop::Failed("Its agent cannot carry conversations here.".into()))?;
        let (state_dir, vars) = self.ctx();
        let ctx = CarryCtx {
            account_dir: &self.account_dir,
            state_dir: &state_dir,
            vars,
        };
        carry
            .ready_here(&ctx, &carried.conversation, Some(&carried))
            .map_err(Stop::Failed)?;
        let check = Check::Placing {
            harness: harness_id.clone(),
        };
        let cost = match carry.placing_costs(&ctx, &carried) {
            CanPlace::Yes => None,
            CanPlace::Warn(text) => Some(line(check, Level::Warn, text)),
            CanPlace::No(text) => Some(line(check, Level::Refuse, text)),
        };
        // The cost the user went on past, which placing may then incur.
        let mut agreed = Vec::new();
        match cost {
            None => {
                self.inner.slot().costs.remove(&self.token);
            }
            Some(cost) => {
                self.inner.slot().costs.insert(
                    self.token.clone(),
                    (stream.head.clone(), self.account_dir.clone(), cost.clone()),
                );
                if cost.level == Level::Refuse || !self.warnings.contains(&cost.id) {
                    return Err(Stop::Refused(vec![cost]));
                }
                agreed.push(cost.text);
            }
        }
        self.tell(Step::Conversation, StepState::Done, Some(bytes), None);

        *step = Step::Commits;
        self.stop_if_cancelled()?;
        self.tell(Step::Commits, StepState::Started, None, None);
        let work_state = view.work.clone().unwrap_or_default();
        let repo = crate::git::workdir(project).map_err(Stop::Failed)?;
        let snapshot = view.snapshot.as_ref().and_then(|snap| {
            Some((
                snap.stream.as_deref()?.parse::<Id>().ok()?,
                snap.head.clone()?,
            ))
        });
        let (work, not_carried) = match snapshot {
            Some((snap_stream, head)) => {
                let archives = self.fetch(
                    Step::Commits,
                    &snap_stream,
                    &head,
                    DEFAULT_MAX_SNAPSHOT_BYTES,
                )?;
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
                let why = match &view.snapshot {
                    None => NotCarried::None,
                    Some(snap) if snap.too_large => NotCarried::TooLarge,
                    Some(_) => NotCarried::HeldBack,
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
        let (project_root, folder) = folder_here(
            &origin,
            view.worktree.as_deref(),
            project,
            &repo,
            &checkout,
            true,
        );
        let target = Target {
            project_root: project_root.clone(),
            folder: folder.clone(),
            home: self.inner.home.clone(),
            platform: Platform::current(),
            agreed,
        };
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
        let took = continue_work::trees_of(&repo, &work)
            .ok()
            .map(|(tree, staged)| Took {
                head: work.head.clone(),
                tree,
                staged,
                at: snapshot.map(|s| s.at),
            });
        let details = self
            .transfer
            .as_ref()
            .and_then(|offer| offer.details.as_ref());
        let earlier = details.and_then(|details| details.earlier);
        let notes_on = self.inner.settings.load().settings.notes_on;
        let notes = details
            .and_then(|details| details.notes.as_ref())
            .filter(|_| notes_on);
        // Fetch before the claim lets the source retire the streams. An
        // interrupted arrival keeps a warning until the local merge succeeds.
        let notes_snapshot =
            notes.and_then(|notes| super::conversations::fetch_notes(self.engine, notes));
        let mut continued = Continued {
            earlier,
            notes_missing: notes.is_some(),
            notes_too_large: matches!(
                notes,
                Some(crate::account_sync::moving::MoveNotes::TooLarge)
            ),
            transfer: self.transfer.clone(),
            transfer_found: self.transfer.is_some() && self.transfer_found,
            token: self.token.clone(),
            harness: harness_id,
            harness_account: self.account.clone(),
            switch_from_notes: if notes_on
                && matches!(
                    earlier,
                    Some(
                        crate::account_sync::moving::Earlier::Command
                            | crate::account_sync::moving::Earlier::Briefing
                    )
                ) {
                Some(true)
            } else {
                (self.account != carrying.harness_account).then(|| {
                    switch_from_notes(
                        self.inner.settings.load().settings.notes_on,
                        &registry,
                        harness,
                        &self.account_dir,
                        &target,
                        &placed.session,
                    )
                })
            },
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
            took,
        };

        *step = Step::Home;
        self.stop_if_cancelled()?;
        self.tell(Step::Home, StepState::Started, None, None);
        // A crash after the account accepts the claim must leave enough
        // information to reopen the exact placement and recover the queue.
        let mut pending = Unsure {
            account_dir: self.account_dir.clone(),
            login_directory: Some(self.login_directory.clone()),
            home: carrying.home,
            back_on: laid.was_on(),
            laid: self.laid.clone(),
            placed: self.placed.clone(),
            continued: Box::new(continued.clone()),
            title: view.title.clone(),
            went_on: false,
            busy: true,
            unsaved: None,
            settled: None,
            ending: false,
            doubt: None,
        };
        let saved = continued.transfer.is_some();
        if saved {
            let mut slot = self.inner.waits();
            if slot.waits.runs.contains_key(&self.token) {
                return Err(Stop::Failed("This session is already moving.".into()));
            }
            slot.waits.runs.insert(self.token.clone(), pending.clone());
            if let Err(e) = self.inner.write_waits(&slot.waits) {
                slot.waits.runs.remove(&self.token);
                return Err(Stop::Failed(e));
            }
        }
        let claim = self.claim(carrying.home, &continued);
        if let Ok(Claim::Claimed) = claim {
            let kept = self.inner.keep_transfer(&continued).and_then(|()| {
                self.inner.merge_notes(&mut continued, notes_snapshot);
                pending.continued.notes_missing = continued.notes_missing;
                self.inner.arrive(&self.token, &pending)
            });
            if let Err(reason) = kept {
                return Err(Stop::Unsure(reason, carrying.home, Box::new(continued)));
            }
        }
        if saved && claim.is_ok() {
            let _ = self.inner.settle_done(&self.token, pending);
        }
        match claim {
            Ok(Claim::Claimed) => {}
            Ok(Claim::Moved(id)) => return Err(Stop::Moved(id)),
            Ok(Claim::Changed) => return Err(Stop::Failed(CHANGED.into())),
            Ok(Claim::Gone | Claim::DeletedBy(_) | Claim::Unread) => {
                return Err(Stop::Failed(
                    "The session is no longer in the account.".into(),
                ))
            }
            Err(reason) => return Err(Stop::Unsure(reason, carrying.home, Box::new(continued))),
        }
        self.tell(Step::Home, StepState::Done, None, None);
        self.laid = None;
        self.placed = None;
        Ok(continued)
    }

    /// Claims the home over the version `home` read. A write may reach
    /// the account and its answer be lost; reading again says which, so
    /// a failed claim is tried again a few times before it is unsure.
    fn claim(&self, home: Id, continued: &Continued) -> Result<Claim, String> {
        let mut last = String::new();
        for wait in CLAIM_WAITS {
            std::thread::sleep(wait);
            match self.engine.change_home(
                &self.token,
                home,
                Change::Take(continued.taking(), continued.took.as_ref()),
                self.inner.time.now(),
            ) {
                Ok(claim) => return answered(claim),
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

/// The path with links resolved in as much of it as is there, and the rest
/// joined on as given.
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = dunce::canonicalize(at) {
            return rest.iter().rev().fold(real, |done, part| done.join(part));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// The source paths available before the session publishes its offer.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFrom {
    project_root: String,
    folder: String,
    platform: Platform,
}

impl MoveFrom {
    pub fn trust_status(
        &self,
        core: &crate::Core,
        agent: &str,
        project: &Path,
        config: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let repo = crate::git::workdir(project).unwrap_or_else(|_| project.to_owned());
        let origin = Origin {
            project_root: self.project_root.clone(),
            folder: self.folder.clone(),
            platform: self.platform,
            home: String::new(),
        };
        let (_, folder) = folder_here(&origin, None, project, &repo, &repo, false);
        if !folder.is_dir() {
            return Ok(serde_json::json!({"moveFolder": null}));
        }
        let mut status = core.integrated_trust_status(agent, &folder, config)?;
        status["moveFolder"] = serde_json::json!(folder);
        Ok(status)
    }
}

/// The project's folder and the session's folder here, for a session that
/// ran in `origin` with its checkout at `worktree` from the repository's
/// root, its work in `checkout`, laid there already or not yet.
pub(super) fn folder_here(
    origin: &Origin,
    worktree: Option<&str>,
    project: &Path,
    repo: &Path,
    checkout: &Path,
    laid: bool,
) -> (PathBuf, PathBuf) {
    let clean = |path: &Path| resolved(path);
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
    // Before the work is laid, a folder it brings is not there yet, so it
    // is kept where it would lie in the checkout; the run asks again once
    // the work is laid.
    let root = clean(checkout);
    let inside = |at: &PathBuf| (!laid || at.is_dir()) && clean(at).starts_with(&root);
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
