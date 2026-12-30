//! A team's run: the lead the user started with a team, the members it
//! started, the plan it wrote, the verdicts its gates were given, and the
//! user's waivers.
//!
//! A run begins when its lead starts, with the team as it was then and the
//! commit its folder was at. Who leads, plans and builds and its gates stay
//! as they were then, while its agents are those the team of its name has in
//! the settings now, written to the record whenever they differ; see
//! [`refresh`]. Its gates are the team's and any the lead adds; none is ever
//! removed. A plan is kept in versions, each with a
//! hash of its text and its paths sorted. The run's work is in places:
//! the lead's folder and each folder a member that changes files joined
//! in; a member's folder that is gone is left out. A place's checkout is
//! read as it stands, untracked files included, as its tree. Its change
//! counts from its base: the commit the run began at, or for a folder
//! other than the lead's, the newest commit it shares with the run's, or
//! where a rebase on the followed remote's default branch moved it, the
//! newest commit the branch shares with that branch as the remote is known
//! to have it, unless that leaves nothing changed and the branch contains
//! the start. See [`crate::default_branch`] and [`git::moved_base`].
//! A folder in another repository counts from the newest commit it
//! shares with its own remote's confirmed default branch. Without a
//! base every file counts as new. See [`Runs::landed_apart`].
//! An unchanged checkout recorded before the lead started contributes
//! nothing. A starting commit still on its branch can narrow the
//! change before checking for merged work. See [`Place::read`]. The change
//! is the paths changed since the base and a hash of the lines taken out
//! and put in there, with no lines around them, each run placed in the
//! file as the base has it; see [`git::change_hash`]. Paths, in the change
//! and in a gate, are measured from the run's folder. A verdict names the
//! plan version or the place and change its member read, is refused when
//! that is no longer what stands, and records the hash it was given on
//! and, for a change, the base it counted from. A plan or a change that
//! differs since makes an approval out of date. A rebase that puts the
//! same lines on a newer base keeps it: the change is hashed again with
//! its lines placed in the files of the verdict's base, so what the base
//! brought in before the verdict counts as its reader saw it. A verdict
//! recorded on a tree approves while the place has that tree. A
//! member that only reads makes no place of its folder; reading there, it
//! approves the change in the place whose tree, or failing that whose
//! change, that folder has. A clean checkout that moved onto the followed
//! default branch is merged even when the start was squashed. Where
//! the branch contains the start, matching its tree or matching it on
//! each changed file also counts. A clean folder's change can also
//! have landed in an earlier squash since its shared base.
//! A merged checkout keeps its approval
//! when applying the approved change would leave its tree unchanged.
//! A file whose contents are already on that branch is left out of the
//! change unless that leaves nothing changed. See [`git::without_landed`].
//! A gate on the change is judged in each place with unmerged changes,
//! or in the lead's folder while there are none. A push or a pull
//! request is judged in the places on the branches it names, in the
//! repository it runs in, since worktrees share their branches, and
//! against them all when its command does not name them, runs anything
//! else that may move them first, names one no place is on, or runs in a
//! repository that cannot be told.
//!
//! A gate is Waiting, Approved, Kept, Out of date, Waived or Not needed.
//! While a gate on the plan is open, building is held: starting a session
//! that changes files. While any gate is open, handing over is held: the
//! lead's done, a pull request, a merge and a push, where a push or a
//! pull request is held by a gate on the plan, and by a gate on the change
//! only in the places it is judged in. A push and a pull request send
//! commits alone, so they are held too while a place they may send from
//! holds work that is not committed. The lead's stop is held only when
//! something an open gate is for was done since the lead was last let
//! stop, or since its first turn began, in whichever turn or between
//! turns; see [`Stood`]. A gate that asked for changes as many times as
//! its rounds waits for the user, who may allow it another round or waive
//! it with a reason. A waiver records what the gate judged when it was
//! given: the plan's hash, or the change in each place a gate on the
//! change is judged in, as a verdict records it. It passes the gate while
//! that is what the gate judges, and once the plan or a change it
//! recorded moves, or a place it did not record is judged, the gate
//! stands as its verdicts have it, waiting or out of date. A waiver given
//! before anything changed covers only that. A waiver is refused while a
//! change the gate judges cannot be read, and when the plan or a change
//! moved on from what the window showed the user. Waivers are a table of
//! their own, so a build that knows nothing of what they cover reads a
//! gate waived since as not waived, and each names the run and the gate
//! it was given in, so one such a build leaves behind holds no later run.
//! A gate on the change counts its rounds in each place on its own: one
//! at its limit in a place waits for the user there and takes no verdict
//! there, and goes on in the others. A place it judges no more, gone or
//! with nothing changed, adds its rounds to every place it judges, unless
//! its last verdict there was an approval or its work is merged.
//!
//! Rounds bound one review, not the run: they count from the latest time
//! the gate let the work through, on the plan or in a place, by an
//! approval there or the user's waiver of the work there. While that pass
//! stands, an approval of the work as it is or kept, or a waiver that
//! covers it, the gate reads the rounds that led to it. Once the work
//! moves on, the approval out of date or the waiver lapsed, they count
//! anew, so the next change is reviewed with its rounds unused. A place
//! judged no more adds only the asks and allowances given since the gate
//! last let the work through there, and since the latest pass in the
//! place they are added to that counted them, one given while that place
//! was judged no more: a pass given while it was judged on its own let
//! through none of its work. Each pass is recorded in a table of its own,
//! after the verdicts and allowances recorded before it by their ids, with
//! the places whose asks counted in it, so a place an earlier waiver let
//! through counts from that waiver once a later one replaced it. A pass
//! an earlier Chord gave and recorded none of is placed by its time,
//! after every verdict and allowance of its second.
//!
//! The user may allow a gate that waits for them another round: on the
//! plan, or in every place it waits for the user in, each such place
//! taking one allowance. An allowance raises the gate's limit there by
//! one, so it takes a verdict there again, and an approval passes it; a
//! request for changes in that round leaves it waiting for the user once
//! more. It is refused where the gate does not wait for the user, when it
//! stands waived, and as a waiver is when the window does not say what it
//! showed, or the plan or a change moved on from that. It records what the
//! gate judged when it was given, but a plan or a change that moves since
//! leaves it standing: it passes nothing itself. A place judged no more
//! adds its allowances to every place it judges as it adds its rounds, but
//! the allowances of one call are one grant, which a place counts once
//! however many of them reach it, so one call allows one round. The gate
//! is read and the allowances written in one write, so two calls at once
//! allow one round. A waiver that covers what the gate judges passes it
//! however many rounds were allowed. Allowances are a table of their own, so a build that
//! knows nothing of them reads such a gate as waiting for the user, and
//! each names the run and the gate it was given in, as a waiver does. An
//! ended run started again loses them with its waivers.
//!
//! An approval may name follow-ups: small fixes the reviewer needs no
//! second look at. The lead may keep a gate on the change whose last
//! verdict in a place was an approval and is out of date there, with a
//! reason: the gate is Kept, and passes, while that place's change is the
//! one it was kept for, and a later change puts it out of date again. A
//! gate on the plan, one never approved, and one in a place where it
//! waits for the user are never kept. Keeps are a table of their own, so
//! a build that knows nothing of them reads a kept gate as out of date.
//!
//! The lead records the hand-over when it hands the work over, with a
//! line of what it hands over, while no gate is open. It records the plan
//! and the change in each place a gate on the change is judged in, as a
//! waiver does, and stands while those are what the run has: a new plan,
//! a change to the work, a place it did not record and a gate that opens
//! again each leave the run not handed over. Starting a member that
//! changes files, and sending more work to one, takes it back; the
//! window recording a member again with a new session leaves it. An
//! ended run started again keeps it. A hand-over is a table of its own,
//! so a build that knows nothing of it reads the run as not handed over.
//!
//! The record is kept in a small database in the core's home, written by
//! the tool server and read by the window and the harnesses' holds.
//! Nothing of it is in the project.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[path = "run_attempts.rs"]
pub mod attempts;

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::agents::Agent;
use crate::default_branch::{self, Apart, Followed, Landed, Patience};
use crate::git;
use crate::notes::now;
use crate::one_at_a_time::OneAtATime;
use crate::stores::{make_own, RUNS};
use crate::team::{self, Gate, Team, When, MOST_GATES};

/// The database's file, in the runs' folder.
pub const FILE: &str = "runs.db";

/// How long a plan, a path, a list of paths, findings and follow-ups, a
/// brief and the reason for a waiver or a keep may be, in characters or
/// entries.
pub const PLAN_MOST: usize = 20_000;
pub const PATH_MOST: usize = 400;
pub const PATHS_MOST: usize = 500;
pub const FINDINGS_MOST: usize = 8_000;
pub const BRIEF_MOST: usize = 8_000;
pub const REASON_MOST: usize = 500;
pub const HAND_OVER_MOST: usize = 500;

/// The tables that keep a run, by its lead, the run's own last.
const RUN_TABLES: [&str; 14] = [
    "review_attempts",
    "members",
    "earlier_sessions",
    "gates",
    "plans",
    "verdicts",
    "waivers",
    "waived",
    "allowed_rounds",
    "passes",
    "keeps",
    "handed_over",
    "turn_starts",
    "runs",
];

/// The runs' folder in the workbench's directory in the user's home. It
/// and everything in it are the user's alone.
pub fn folder(home: &Path) -> PathBuf {
    crate::home::dir(home).join("runs")
}

fn make_folder(path: &Path) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(path)
        .map_err(|e| format!("the run could not be kept in {}: {e}", path.display()))
}

/// How long an ended run is kept before it is deleted.
pub const KEPT_ENDED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Whether two paths name the same folder, as written or once resolved.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn failed(error: rusqlite::Error) -> String {
    format!("the run could not be read or written: {error}")
}

fn too_long(what: &str, text: &str, most: usize) -> Result<(), String> {
    let length = text.chars().count();
    if length > most {
        return Err(format!(
            "The {what} is {length} characters; keep it to {most} at most."
        ));
    }
    Ok(())
}

/// A hash of some bytes, the one git gives them as a file.
fn hash(bytes: &[u8]) -> Result<String, String> {
    git2::Oid::hash_object(git2::ObjectType::Blob, bytes)
        .map(|oid| oid.to_string())
        .map_err(|e| format!("the hash could not be made: {e}"))
}

/// The version of one of the user's own agents, or of a shipped one the
/// user changed, by the title the start tool takes: a hash of it as it is
/// kept. None for a shipped agent as it ships and an agent installed for
/// a harness.
pub fn agent_version(own: &[Agent], title: &str) -> Option<String> {
    let title = title.trim();
    let agent = own
        .iter()
        .find(|agent| agent.shipped.is_none() && agent.title.trim().eq_ignore_ascii_case(title))
        .or_else(|| {
            own.iter().find(|agent| {
                agent.shipped.as_deref().is_some_and(|shipped| {
                    shipped.eq_ignore_ascii_case(title)
                        || agent.title.trim().eq_ignore_ascii_case(title)
                })
            })
        })?;
    hash(&serde_json::to_vec(agent).ok()?).ok()
}

/// A run as it began, its team's agents as [`refresh`] last took them.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub lead: String,
    /// By canonical checkout root, never refreshed on a join or resume.
    #[serde(skip)]
    pub(crate) checkouts: git::Checkouts,
    #[serde(skip)]
    pub(crate) branch_tips: git::BranchTips,
    pub team: Team,
    pub folder: PathBuf,
    /// The commit the folder was at when the run began; none before its
    /// first commit.
    pub base: Option<String>,
    pub at: i64,
    /// The default branch of the remote the folder followed when the run
    /// began, which the run follows from then on; none where it followed
    /// none, and for a run an earlier Chord began.
    #[serde(skip)]
    pub followed: Option<Followed>,
    /// The newest commit known to be on that branch at the remote, once
    /// one after the recorded is.
    #[serde(skip)]
    pub landed: Option<String>,
    /// A commit known to have been pushed to that branch from a repository
    /// of the run.
    #[serde(skip)]
    pub pushed: Option<String>,
}

fn checkout_root(folder: &Path) -> Option<PathBuf> {
    dunce::canonicalize(git::workdir(folder).ok()?).ok()
}

/// A session the lead started in the run.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub token: String,
    pub lead: String,
    pub agent: String,
    /// The harness's id for the session, once known.
    pub session: Option<String>,
    pub reads_only: bool,
    pub brief: String,
    /// The folder it works in, as it was when it joined.
    pub folder: PathBuf,
    /// The commit the change in its folder counts from: the run's for the
    /// lead's folder, and for another the newest commit both the run's and
    /// the one that folder was at when it joined come from, so commits made
    /// there before it joined count in its change. In another repository
    /// than the lead's, one that shares no history with the run, the newest
    /// commit shared with the default branch of that repository's own
    /// remote once that remote confirmed it. Older runs can have a base
    /// recorded at joining in repositories with no remote. None where
    /// there is no known base.
    pub base: Option<String>,
    /// A digest of where its repository's history was cut off when it
    /// joined; see [`default_branch::cut_off`]. None for a folder in no
    /// repository, and for a member an earlier Chord recorded.
    #[serde(skip)]
    pub shallow: Option<String>,
    /// What is known of the default branch of its repository, where that is
    /// another than the lead's, or that it joined in none of its own. None
    /// where it shares history with the run, and for a member an earlier
    /// Chord recorded.
    #[serde(skip)]
    pub apart: Option<Apart>,
}

/// A gate of the run: one of the team's, or one the lead added.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunGate {
    /// Its place in the run, from 1.
    pub id: i64,
    pub who: String,
    pub when: When,
    pub touches: Option<Vec<String>>,
    pub rounds: u32,
    pub added: bool,
}

impl RunGate {
    /// The paths the change must touch for this gate to apply. An
    /// unrestricted gate or one the plan already triggers always applies.
    fn paths_to_check(&self, plan: Option<&Plan>) -> Option<&[String]> {
        self.touches
            .as_deref()
            .filter(|globs| !plan.is_some_and(|plan| team::plan_touches(globs, &plan.paths)))
    }
}

/// One version of the plan.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub version: i64,
    pub text: String,
    pub paths: Vec<String>,
    pub hash: String,
    pub at: i64,
}

/// A verdict given on a gate.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub id: i64,
    pub gate: i64,
    /// The token of the session that gave it.
    pub token: String,
    pub agent: String,
    /// The version of the agent it ran as, where it is one of the user's.
    pub agent_version: Option<String>,
    /// The hash of the plan or the change it was given on, or for a
    /// verdict recorded before changes were hashed, the tree.
    pub on: String,
    /// The version of the plan it was given on, for a gate on the plan.
    pub plan: Option<i64>,
    /// The place whose change it was given on, for a gate on the change.
    pub folder: Option<PathBuf>,
    /// The commit that change counted from, in whose files its lines are
    /// placed. None for a gate on the plan, and for a verdict recorded
    /// without one, whose lines are placed in the files the work began
    /// with.
    pub base: Option<String>,
    pub brief: String,
    pub approved: bool,
    pub findings: String,
    /// What an approval leaves to fix that needs no second look; empty for
    /// none and for asking for changes.
    pub follow_ups: String,
    /// The folder's tree when the verdict was given on its change, written
    /// to the repository's objects without touching its index, branch or
    /// files, for a diff from it to the change as it is later. None for a
    /// gate on the plan and for a verdict recorded without one.
    pub tree: Option<String>,
    /// The commit the change in that tree counted from, the base of the
    /// place whose tree it is, which differs from `base` where the change
    /// was read by its lines in another folder. None where no tree or no
    /// such base was recorded.
    #[serde(skip)]
    pub tree_base: Option<String>,
    /// The repository of the reviewed tree, even after its worktree goes.
    #[serde(skip)]
    pub(crate) repository: Option<PathBuf>,
    pub at: i64,
}

/// The user's waiver of a gate, for what it judged when it was given.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Waiver {
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "public_by")]
    pub by: Option<DecisionBy>,
    pub gate: i64,
    pub reason: String,
    pub at: i64,
    /// What it was given for: the plan, or the change in each folder the
    /// gate judged. Empty for a waiver recorded without them, which covers
    /// nothing.
    #[serde(skip)]
    pub covers: Vec<Covered>,
}

/// Recorded inside the coverage so a replacement by an older window
/// cannot inherit attribution from the previous decision.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DecisionBy {
    pub user: bool,
    pub device: Option<String>,
    pub phone: bool,
}

impl DecisionBy {
    fn current() -> Self {
        Self {
            user: true,
            device: crate::caller::device(),
            phone: crate::caller::phone(),
        }
    }

    pub(crate) fn public(&self) -> serde_json::Value {
        serde_json::json!({"user":self.user,"phone":self.phone})
    }
}

/// The device id belongs to the stored coverage only.
fn public_by<S: serde::Serializer>(
    by: &Option<DecisionBy>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    by.as_ref().map(DecisionBy::public).serialize(serializer)
}

impl Waiver {
    fn covers_commit(&self, repo: &git2::Repository, common: &Path, id: git2::Oid) -> bool {
        self.covers
            .first()
            .and_then(|covered| covered.tips.get(common))
            .is_some_and(|tips| {
                tips.iter().any(|tip| {
                    git2::Oid::from_str(tip).is_ok_and(|tip| git::from_start(repo, tip, id))
                })
            })
    }
}

/// The user's allowance of another round of a gate that waited for them,
/// on the plan or in one place.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Allowance {
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "public_by")]
    pub by: Option<DecisionBy>,
    /// Only on the direct reply when this grant answered a question.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub answered: bool,
    /// Its id, which orders it against the gate's passes.
    #[serde(skip)]
    pub id: i64,
    pub gate: i64,
    /// The place it was given in; none for a gate on the plan.
    pub folder: Option<PathBuf>,
    pub at: i64,
    /// The user's one grant it is part of: every allowance of one click has
    /// the same, and a place counts each grant once, however many of its
    /// allowances reach it.
    #[serde(skip)]
    pub grant: i64,
    /// What the gate judged there when it was given, kept for the record.
    #[serde(skip)]
    pub covers: Option<Covered>,
}

/// What the user was shown of a run when waiving one of its gates: the
/// plan's hash, and in each folder, the hash of the change, none where it
/// could not be read, with the commit it counts from.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approvals: Option<std::collections::BTreeMap<i64, String>>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub changes: Vec<SeenChange>,
}

/// The change the user was shown in one folder.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SeenChange {
    pub folder: PathBuf,
    pub change: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
}

/// Why a waiver is refused when the run moved on from what the user was
/// shown.
pub const WORK_CHANGED: &str = "The work changed since the approvals were read, so the approval is not waived. Look at it again, and waive it again if the work still should pass.";

/// Why a waiver is refused when the window says nothing of what it showed.
pub const NOT_SHOWN: &str = "The window did not say what it showed of the run, so the approval is not waived. Update Chord, look at the approvals again and waive it again.";

/// One thing a waiver was given for: the plan by its hash, none while no
/// plan was written, or with a folder, the change there by its hash,
/// counted from `base`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Covered {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    #[serde(default)]
    pub on: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    /// A change waiver stores its repository tips once, with its first
    /// folder. Replacing the waiver also replaces the tips, even when
    /// the writer knows only the folder fields.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    tips: git::BranchTips,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<DecisionBy>,
}

/// The lead's keep of an approval that went out of date in one place,
/// for the change there as it was kept.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Keep {
    pub id: i64,
    pub gate: i64,
    /// The approving verdict kept: the last the gate was given there.
    pub verdict: i64,
    /// The token of the session that kept it, the run's lead.
    pub token: String,
    pub folder: PathBuf,
    /// The hash of the change it was kept for, its lines placed in the
    /// files of `base`.
    pub on: String,
    pub base: Option<String>,
    pub reason: String,
    pub at: i64,
}

/// The lead's record that it handed the work over, for the plan and the
/// change as they were then.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HandOver {
    /// What the lead says it hands over, in one line.
    pub line: String,
    pub at: i64,
    /// The plan, and the change in each place a gate on the change was
    /// judged in, when it was recorded.
    #[serde(skip)]
    pub covers: Vec<Covered>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    Waiting,
    Approved,
    /// Approved on an earlier change, kept by the lead for this one.
    Kept,
    OutOfDate,
    Waived,
    NotNeeded,
}

impl Standing {
    pub fn words(self) -> &'static str {
        match self {
            Standing::Waiting => "Waiting",
            Standing::Approved => "Approved",
            Standing::Kept => "Approved, kept by the lead",
            Standing::OutOfDate => "Out of date",
            Standing::Waived => "Waived",
            Standing::NotNeeded => "Not needed",
        }
    }

    /// Whether the gate still holds what it holds.
    pub fn open(self) -> bool {
        matches!(self, Standing::Waiting | Standing::OutOfDate)
    }

    /// Whether the work stands passed on an approval, given on it or kept
    /// for it.
    fn approved(self) -> bool {
        matches!(self, Standing::Approved | Standing::Kept)
    }
}

/// A gate as it stands now.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GateState {
    pub gate: RunGate,
    pub standing: Standing,
    /// How many times it asked for changes: to the plan, or to the change
    /// in the folder it asked most in of those it is judged in, which is
    /// what its rounds count.
    pub asks: u32,
    /// Whether it holds only where it asked for changes as many times as
    /// its rounds: on the plan, or in every folder it holds in, so it waits
    /// for the user and nothing the lead does moves it on.
    pub at_limit: bool,
    /// How many rounds the user allowed past its rounds: on the plan, or in
    /// the folder it allowed most in of those it is judged in, those
    /// carried from places it judges no more included.
    pub allowed: u32,
    /// When the latest of the allowances that count in `allowed` was
    /// given; none while none counts.
    pub allowed_at: Option<i64>,
    /// The user's allowances of another round, the earliest first.
    pub allowances: Vec<Allowance>,
    /// The line that says why it stands as it does.
    pub reason: String,
    pub verdict: Option<Verdict>,
    pub waiver: Option<Waiver>,
    /// The lead's keep in the first place it stands kept in.
    pub kept: Option<Keep>,
    /// How a gate on the change stands in each place it is judged in.
    pub folders: Vec<FolderStanding>,
    /// The folders it judges no more whose asks and allowances count in
    /// each place it is judged in; see [`left_folders`].
    #[serde(skip)]
    pub carried: Vec<PathBuf>,
}

/// How a gate on the change stands in one place.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FolderStanding {
    pub folder: PathBuf,
    pub standing: Standing,
    pub reason: String,
    /// How many times the gate asked for changes to the change there.
    pub asks: u32,
    /// Whether it asked for changes there as many times as its rounds and
    /// holds there, so it waits for the user there and takes no verdict
    /// or keep there.
    pub at_limit: bool,
    /// How many rounds the user allowed past its rounds there, those
    /// carried from places it judges no more included.
    pub allowed: u32,
    /// When the latest of the allowances that count there was given.
    #[serde(skip)]
    pub allowed_at: Option<i64>,
    /// The tree the approval that went out of date there was given on,
    /// where its verdict recorded one; the gates tool names a diff from it.
    #[serde(skip)]
    pub approved_tree: Option<String>,
    /// The base the tree that approval was given on counted from; for a
    /// verdict that recorded none, the base its change counted from, or
    /// failing that the commit the work began at. The gates tool compares
    /// the change alone from it once the base moved.
    #[serde(skip)]
    pub approved_base: Option<String>,
    /// Whether the approval that went out of date there may be kept: it
    /// was not kept once already.
    #[serde(skip)]
    pub keepable: bool,
}

/// A folder the run's work is in, as it stands now.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub folder: PathBuf,
    /// The commit the change there counts from.
    pub base: Option<String>,
    /// The commit the change there began at, which a rebase on a remote's
    /// default branch moves the base on from.
    pub start: Option<String>,
    /// The tree of the commit the folder's branch is on.
    pub head: Option<String>,
    /// The folder's tree, or why it could not be read.
    #[serde(serialize_with = "outcome")]
    pub tree: Result<String, String>,
    /// The hash of the change from the base to the tree, its lines placed
    /// in the base's files, or why it could not be read.
    #[serde(serialize_with = "outcome")]
    pub change: Result<String, String>,
    /// The paths changed there since the base, or why they could not be
    /// read.
    #[serde(serialize_with = "outcome")]
    pub changed: Result<Vec<String>, String>,
    /// Whether the folder moved onto the known default branch or all
    /// its changes landed there. See [`git::merged`] and [`git::without_landed`].
    pub merged: bool,
    /// The tree the change is measured to: the folder's, with the files
    /// whose contents are already on that branch as the base has them,
    /// unless that leaves nothing changed.
    #[serde(skip)]
    pub counted: Result<String, String>,
    /// The newest commit known to be on the default branch the place is
    /// read against: that of the remote its repository follows.
    #[serde(skip)]
    pub tip: Option<String>,
    /// In another repository than the lead's, or a clone of it, why what is
    /// new on that branch is not taken, or the commit the change counts from
    /// is not known.
    #[serde(skip)]
    pub unsure: Option<String>,
    /// How the checkout's base was determined.
    #[serde(skip)]
    pub by: Option<CountedBy>,
}

/// The evidence for a checkout's base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CountedBy {
    /// The branch, commit, index and working tree still match the run start.
    Unchanged,
    /// New work on the branch checked out when the run began.
    Recorded,
    /// The branch its remote confirmed, named with the remote's address.
    Branch(String),
    /// A joining commit kept by an older run in a repository with no remote.
    Joining,
}

/// A reading that may have failed, as `{"ok": ...}` or `{"error": why}`.
fn outcome<T: Serialize, S: serde::Serializer>(
    read: &Result<T, String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    enum Outcome<'a, T> {
        Ok(&'a T),
        Error(&'a str),
    }
    match read {
        Ok(value) => Outcome::Ok(value).serialize(serializer),
        Err(why) => Outcome::<T>::Error(why).serialize(serializer),
    }
}

impl Place {
    /// The place a folder is, its change counted from where `start` moved
    /// to, with the paths changed there measured from `from`, where the
    /// run's folder is in the repository. When the branch contains `start`
    /// and all of the work, the change still counts from `start` so it
    /// keeps the approval given there.
    fn read(
        folder: &Path,
        from: &str,
        start: Option<&str>,
        tip: Option<&str>,
        recorded: Option<&str>,
        initial: Option<&git::Checkout>,
    ) -> Place {
        let tree = git::tree_hash(folder);
        let current = initial.and_then(|_| git::Checkout::read(folder, Some(tree.as_ref().ok()?)));
        if let Some((before, now)) = initial.zip(current.as_ref()) {
            if before.index.is_some() && before == now {
                let base = Some(before.head.as_str());
                let counted = Ok(before.committed.clone());
                let mut place =
                    Place::measured(folder, from, base, Some(before.head.clone()), tree, counted);
                place.by = Some(CountedBy::Unchanged);
                place.tip = tip.map(str::to_string);
                return place;
            }
        }
        let mut place = Place::of_tree(folder, from, start, tip, tree);
        // A removal can be invisible from the common ancestor. Measure
        // from the recorded commit before deciding what has landed, with
        // the original base as the lower bound on default-branch history.
        if let Some((before, now)) = initial.zip(current.as_ref()) {
            if now.continues(folder, before, place.base.as_deref()) {
                place = Place::from_base(
                    folder,
                    from,
                    place.base.as_deref(),
                    tip,
                    Some(before.head.clone()),
                    place.tree.clone(),
                );
                place.by = Some(CountedBy::Recorded);
            }
        }
        let floor = if place.by == Some(CountedBy::Recorded) {
            place.start.as_deref()
        } else {
            recorded
        };
        // A squash can leave the start off the branch. The moved base
        // is on it even when the change from there is empty.
        if !place.merged && (place.changed_any() || place.base.as_deref() != start) {
            if let Ok(tree) = &place.tree {
                match git::landing(folder, tree, place.base.as_deref(), tip, floor) {
                    git::Landing::Merged => place.merged = true,
                    git::Landing::Open => (),
                    git::Landing::Limited => {
                        place.unsure = Some(format!(
                            "The search for merged work in {} reached its limit. The change still needs review.",
                            folder.display()
                        ));
                    }
                }
            }
        }
        if let Some(now) = current.as_ref().filter(|_| !place.merged) {
            // An unstaged edit can hide a staged change or a new commit.
            if !place.changed_any() {
                let hidden = std::iter::once(&now.committed)
                    .chain(&now.index)
                    .find(|id| place.tree.as_ref() != Ok(*id))
                    .map(|id| Ok(id.clone()))
                    .or_else(|| {
                        now.index
                            .is_none()
                            .then(|| Err("the index could not be read".into()))
                    });
                if let Some(hidden) = hidden {
                    let mut measured = Place::measured(
                        folder,
                        from,
                        place.start.as_deref(),
                        place.base.clone(),
                        place.tree.clone(),
                        hidden,
                    );
                    measured.by = place.by;
                    place = measured;
                }
            }
        }
        place.tip = tip.map(str::to_string);
        place
    }

    /// The place a folder with the tree `tree` is, `tip` being the newest
    /// commit known to be on the followed remote's default branch.
    fn of_tree(
        folder: &Path,
        from: &str,
        start: Option<&str>,
        tip: Option<&str>,
        tree: Result<String, String>,
    ) -> Place {
        let base = git::moved_base(folder, start, tip);
        let moved = Place::from_base(folder, from, start, tip, base, tree.clone());
        // Counting from a start off the branch would bring the branch's
        // own commits into an otherwise empty change.
        if moved.base.as_deref() == start
            || !moved.changed.as_ref().is_ok_and(|paths| paths.is_empty())
            || start
                .zip(moved.base.as_deref())
                .is_some_and(|(start, base)| {
                    git::merge_base(folder, start, base).as_deref() != Some(start)
                })
        {
            return moved;
        }
        Place::from_base(folder, from, start, tip, start.map(str::to_string), tree)
    }

    /// The place a folder with the tree `tree` is, its change counted from
    /// `base`. Files whose contents are already on the followed remote's
    /// default branch are left out of the change, as another's branch
    /// merged there by a squash has them; where that leaves nothing
    /// changed, the change is the whole of it and the place is merged.
    fn from_base(
        folder: &Path,
        from: &str,
        start: Option<&str>,
        tip: Option<&str>,
        base: Option<String>,
        tree: Result<String, String>,
    ) -> Place {
        let counted = tree
            .clone()
            .and_then(|tree| git::without_landed(folder, base.as_deref(), start, tip, &tree));
        if counted == tree {
            return Place::measured(folder, from, start, base, tree, counted);
        }
        let without = Place::measured(folder, from, start, base.clone(), tree.clone(), counted);
        if !without.changed.as_ref().is_ok_and(|paths| paths.is_empty()) {
            return without;
        }
        let mut whole = Place::measured(folder, from, start, base, tree.clone(), tree);
        whole.merged = whole.changed_any();
        whole
    }

    /// The place a folder with the tree `tree` is, its change counted from
    /// `base` to the tree `counted`.
    fn measured(
        folder: &Path,
        from: &str,
        start: Option<&str>,
        base: Option<String>,
        tree: Result<String, String>,
        counted: Result<String, String>,
    ) -> Place {
        let change = counted
            .clone()
            .and_then(|tree| git::change_hash(folder, base.as_deref(), base.as_deref(), &tree))
            .map_err(|e| format!("the change in {} cannot be read: {e}", folder.display()));
        let changed = counted
            .clone()
            .and_then(|tree| git::changed_paths(folder, from, base.as_deref(), &tree))
            .map_err(|e| {
                format!(
                    "what the change in {} touches cannot be read: {e}",
                    folder.display()
                )
            });
        Place {
            folder: folder.to_path_buf(),
            base,
            start: start.map(str::to_string),
            head: git::head_tree(folder),
            tree,
            change,
            changed,
            merged: false,
            counted,
            tip: None,
            unsure: None,
            by: None,
        }
    }

    /// That commits made before the first member joined are not in the
    /// change, where that is so.
    pub(crate) fn leaves_out(&self) -> Option<String> {
        (self.by == Some(CountedBy::Joining)).then(|| {
            format!(
                "the change in {} is counted from the commit it was at when the first member joined there, and earlier commits are not in the change",
                self.folder.display()
            )
        })
    }

    /// The hash of the change there with its lines placed in the files of
    /// the commit `anchor`, which is its own hash when that is its base.
    fn change_from(&self, anchor: Option<&str>) -> Result<String, String> {
        if anchor == self.base.as_deref() {
            return self.change.clone();
        }
        self.counted.clone().and_then(|tree| {
            git::change_hash(&self.folder, anchor, self.base.as_deref(), &tree).map_err(|e| {
                format!(
                    "the change in {} cannot be read: {e}",
                    self.folder.display()
                )
            })
        })
    }

    /// Whether an approval stands for the place. It names the place's
    /// tree, or its change with the lines placed in the files of the base
    /// the verdict was given on, so lines the base brought in before the
    /// verdict count as the reader saw them, and only lines it brought in
    /// since are passed over. A verdict that records no base has its lines
    /// placed in the files the work began with.
    fn approves(&self, verdict: &Verdict) -> bool {
        if self.holds(&verdict.on, verdict.base.as_deref()) {
            return true;
        }
        // Once the work lands, the change may be empty or include the
        // rest of the branch. Check the approved lines against the tree.
        match (&verdict.tree_base, &verdict.tree, &self.tree) {
            (Some(base), Some(approved), Ok(tree))
                if self.merged && self.head.as_ref() == Some(tree) =>
            {
                git::contains_change(&self.folder, base, approved, tree)
                    && self
                        .base
                        .as_deref()
                        .zip(self.tip.as_deref())
                        .is_some_and(|(from, tip)| {
                            git::still_on_branch(&self.folder, from, tree, tip)
                        })
            }
            _ => false,
        }
    }

    /// Whether the place is still what the hash `on` names: its tree, or
    /// its change with the lines placed in the files of `base`, or of the
    /// commit the work began at when there is none.
    fn holds(&self, on: &str, base: Option<&str>) -> bool {
        if self.tree.as_deref() == Ok(on) {
            return true;
        }
        let anchor = base.or(self.start.as_deref());
        self.change_from(anchor).as_deref() == Ok(on)
    }

    /// Whether anything changed there since its base, or that cannot be
    /// told.
    fn changed_any(&self) -> bool {
        self.changed
            .as_ref()
            .map_or(true, |paths| !paths.is_empty())
    }
}

/// A run as it stands now.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct State {
    #[serde(skip)]
    pub(crate) approval_epoch: String,
    /// Earlier trees in a stack can still be sent after a later review.
    #[serde(skip)]
    verdicts: Vec<Verdict>,
    pub attempts: Vec<attempts::Attempt>,
    pub run: Run,
    pub plan: Option<Plan>,
    /// The folders the run's work is in, the lead's first.
    pub places: Vec<Place>,
    /// The folders of members that are gone, left out of the places.
    pub gone: Vec<PathBuf>,
    /// The paths the plan names and those changed in every place.
    pub paths: Vec<String>,
    pub gates: Vec<GateState>,
    /// The sessions the lead started in the run, which tell the window
    /// which of its rows is which of the team's agents.
    pub members: Vec<Member>,
    /// The lead's hand-over, while the work is what it handed over and no
    /// gate is open.
    pub handed_over: Option<HandOver>,
    /// What is known of the default branch the run follows, which the
    /// places in the lead's repository are read against.
    #[serde(skip)]
    pub landed: Landed,
}

impl State {
    /// Identifies a decision independently of the work, which the window
    /// compares by its lines even after a rebase.
    pub(crate) fn round_id(&self, gate: &GateState) -> String {
        use sha2::{Digest, Sha256};
        let key = (
            &self.approval_epoch,
            &gate.gate,
            gate.asks,
            gate.allowed,
            gate.verdict.as_ref().map(|v| v.id),
            gate.allowances.last().map(|a| a.id),
            gate.waiver.as_ref().map(|w| w.at),
            gate.standing,
        );
        crate::history_part::hex(Sha256::digest(
            serde_json::to_vec(&key).expect("approval fields"),
        ))
    }

    fn check_round(&self, gate: i64, seen: &Seen) -> Result<(), String> {
        if let Some(shown) = &seen.approvals {
            let held = self.gates.iter().find(|g| g.gate.id == gate);
            if held.is_none_or(|g| shown.get(&gate) != Some(&self.round_id(g))) {
                return Err("That approval has changed. Read the run again.".into());
            }
        }
        Ok(())
    }

    /// What the user is shown of the run, which a waiver names.
    pub fn seen(&self) -> Seen {
        Seen {
            approvals: None,
            plan: self.plan.as_ref().map(|plan| plan.hash.clone()),
            changes: self
                .places
                .iter()
                .map(|place| SeenChange {
                    folder: place.folder.clone(),
                    change: place.change.clone().ok(),
                    base: place.base.clone(),
                })
                .collect(),
        }
    }

    /// The places a gate on the change is judged in; see
    /// [`judged_places`].
    pub(crate) fn judged(&self) -> Vec<&Place> {
        judged_places(&self.places)
    }

    /// The place a verdict on the change names, or the one place it is
    /// judged in when it names none.
    fn place_for(&self, folder: Option<&Path>) -> Result<&Place, String> {
        let list = |places: &[&Place]| {
            places
                .iter()
                .map(|place| place.folder.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match folder {
            Some(folder) => self
                .places
                .iter()
                .find(|place| same(&place.folder, folder))
                .ok_or_else(|| {
                    format!(
                        "{} is not a folder the run's work is in; those are {}.",
                        folder.display(),
                        list(&self.places.iter().collect::<Vec<_>>())
                    )
                }),
            None => match self.judged().as_slice() {
                [one] => Ok(one),
                several => Err(format!(
                    "The run's change is in more than one folder, so a verdict names the folder it read: {}.",
                    list(several)
                )),
            },
        }
    }

    /// The place whose change a member that reads in a folder of its own,
    /// which is no place of the run's work, reads there: the one place
    /// whose tree is the tree that folder has now, or failing that, the one
    /// whose change, with its lines placed in the files of that folder's
    /// base, is the change that folder has. With the place comes the
    /// commit a verdict given there is anchored at: the place's base when
    /// the trees are the same, and that folder's base when the lines are,
    /// since those are the files the member read the lines in. None has
    /// it, or more than one does, and the member reads the change where it
    /// is and names that folder.
    pub fn read_in(&self, own: &Path) -> Result<(&Place, Option<String>), String> {
        let tree =
            git::tree_hash(own).map_err(|e| format!("{} cannot be read: {e}", own.display()))?;
        let mut with: Vec<(&Place, Option<String>)> = self
            .places
            .iter()
            .filter(|place| place.tree.as_ref() == Ok(&tree))
            .map(|place| (place, place.base.clone()))
            .collect();
        if with.is_empty() {
            with = self
                .places
                .iter()
                .filter_map(|place| {
                    let mine = Place::of_tree(
                        own,
                        "",
                        place.start.as_deref(),
                        place.tip.as_deref(),
                        Ok(tree.clone()),
                    );
                    (mine.change.is_ok() && place.change_from(mine.base.as_deref()) == mine.change)
                        .then_some((place, mine.base))
                })
                .collect();
        }
        match with.as_slice() {
            [(one, anchor)] => Ok((one, anchor.clone())),
            [] => Err(format!(
                "{} has tree {tree}, which is the change in none of the run's folders, by its tree or its lines: {}. Check the change out there, or read it in the folder it is in and name that folder.",
                own.display(),
                self.places
                    .iter()
                    .map(|place| match &place.change {
                        Ok(change) => format!("{} has change {change}", place.folder.display()),
                        Err(_) => format!("{} cannot be read", place.folder.display()),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            several => Err(format!(
                "{} has the change in more than one folder, so a verdict names the one it is on: {}.",
                own.display(),
                several
                    .iter()
                    .map(|(place, _)| place.folder.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    fn first_open(&self, when: Option<When>) -> Option<&GateState> {
        self.gates
            .iter()
            .filter(|gate| when.is_none_or(|when| gate.gate.when == when))
            .find(|gate| gate.standing.open())
    }

    /// Why building is held, while a gate on the plan is open.
    pub fn building_held(&self) -> Option<String> {
        self.first_open(Some(When::Plan))
            .map(|gate| format!("Building is held: {}.", gate.reason))
    }

    pub(crate) fn merged_folders(&self) -> impl Iterator<Item = String> + '_ {
        let judged = self.judged();
        self.places.iter().filter(move |place| {
            place.merged && !judged.iter().any(|one| same(&one.folder,&place.folder))
        }).map(|place| format!(
            "The work in {} is all in the default branch of the remote it follows, so no gate judges it.",
            place.folder.display()
        ))
    }

    /// Why handing over is held, while any gate is open. Where a gate on
    /// the change holds first, with why what is new on the remote's default
    /// branch is held too, and what clears the gate; see
    /// [`State::landed_held`] and [`State::commits_held`].
    pub fn handing_over_held(&self) -> Option<String> {
        let gate = self.first_open(None)?;
        let mut held = vec![format!("Handing over is held: {}.", gate.reason)];
        if gate.gate.when == When::Change {
            held.extend(self.landed_held());
            held.extend(self.commits_held());
            held.extend(self.merged_folders());
        }
        Some(held.join(" "))
    }

    /// Why what is new on the remote's default branch is not left out of
    /// the change, such as that the remote could not be reached, while a
    /// gate on the change is open; see [`Landed::unsure`]. The same for
    /// each other repository with a folder such a gate is open in.
    pub fn landed_held(&self) -> Option<String> {
        self.first_open(Some(When::Change))?;
        let mut held: Vec<&str> = self.landed.unsure.as_deref().into_iter().collect();
        for place in &self.places {
            let open = self
                .gates
                .iter()
                .flat_map(|gate| &gate.folders)
                .any(|folder| folder.standing.open() && same(&folder.folder, &place.folder));
            if let Some(why) = place.unsure.as_deref().filter(|_| open) {
                if !held.contains(&why) {
                    held.push(why);
                }
            }
        }
        (!held.is_empty()).then(|| held.join(" "))
    }

    /// Dates can prompt a warning but never exempt work. A checkout
    /// absent from the starting record has no evidence even of old edits.
    pub fn commits_held(&self) -> Option<String> {
        let mut messages = Vec::new();
        for place in &self.places {
            let open =
                self.gates.iter().flat_map(|gate| &gate.folders).any(|one| {
                    one.standing == Standing::Waiting && same(&one.folder, &place.folder)
                });
            if !open || !place.changed_any() {
                continue;
            }
            let existing =
                checkout_root(&place.folder).and_then(|root| self.run.checkouts.get(&root));
            let pending = existing.is_some_and(|start| {
                let start = start.as_ref();
                start.is_some_and(git::Checkout::had_edits)
                    || (start.and_then(|s| s.tree.as_ref()).is_none()
                        && place.tree.as_ref().ok() != place.head.as_ref())
            });
            if pending
                || git::committed_before(
                    &place.folder,
                    place.base.as_deref(),
                    place.tip.as_deref(),
                    self.run.at,
                )
            {
                messages.push(format!(
                    "Chord cannot tell which work in {} predates the run. Approval by the gate's agent clears the gate. For unrelated work the user can waive the gate in the window.",
                    place.folder.display()
                ));
            }
        }
        (!messages.is_empty()).then(|| messages.join(" "))
    }

    /// Whether a hand-over stands: no gate is open, and the plan and the
    /// change in each place a gate on the change is judged in are those it
    /// was recorded for, a rebase that keeps the lines keeping it as it
    /// keeps an approval.
    fn handed_over_stands(&self, handed: &HandOver) -> bool {
        let judged = self.judged();
        self.first_open(None).is_none()
            && covers(&handed.covers, When::Plan, self.plan.as_ref(), &judged)
            && covers(&handed.covers, When::Change, self.plan.as_ref(), &judged)
    }

    /// Whether the lead's keeps could pass a gate that holds: one on the
    /// change open in at least one folder, whose every open folder is out
    /// of date, does not wait for the user there, and is on an approval not
    /// kept once already.
    fn keepable(&self) -> bool {
        self.gates.iter().any(|gate| {
            gate.gate.when == When::Change
                && gate.standing.open()
                && gate.folders.iter().any(|place| place.standing.open())
                && gate
                    .folders
                    .iter()
                    .filter(|place| place.standing.open())
                    .all(|place| {
                        place.standing == Standing::OutOfDate && place.keepable && !place.at_limit
                    })
        })
    }

    /// Why a push or a pull request is held beyond handing over: a place
    /// where a gate on the change stands approved or kept holds work that
    /// is not committed, and only commits go out.
    pub fn uncommitted_held(&self) -> Option<String> {
        self.uncommitted_in(&self.places.iter().collect::<Vec<_>>(), true)
    }

    /// Why a push or a pull request that may send from `places` is held as
    /// only commits go out: the files in one of them differ from its
    /// commit, which then goes out without them. With `approved`, only a
    /// place where a gate on the change stands approved or kept counts.
    fn uncommitted_in(&self, places: &[&Place], approved: bool) -> Option<String> {
        let approved_in = |place: &Place| {
            self.gates
                .iter()
                .flat_map(|gate| &gate.folders)
                .any(|folder| folder.standing.approved() && same(&folder.folder, &place.folder))
        };
        let place = places.iter().find(|place| {
            place.by != Some(CountedBy::Unchanged)
                && place
                    .tree
                    .as_ref()
                    .is_ok_and(|tree| place.head.as_ref() != Some(tree))
                && (!approved || approved_in(place))
        })?;
        let what = if approved_in(place) {
            "the approved change"
        } else {
            "the work"
        };
        Some(format!(
            "Sending is held: {what} in {} is not all committed, and only commits go out. Commit it, or remove what should not go out.",
            place.folder.display()
        ))
    }

    /// The places what a push or a pull request sends is in: those on a
    /// branch it sends, or whose checked-out commit it sends. A branch is
    /// looked for in the repository of the folder the command names, or,
    /// where it names none, only while every place is in one repository,
    /// since the command runs in a folder of the run's. None when one of
    /// them is in no place, the command does not say, or its repository
    /// cannot be told.
    fn sent_from(&self, sent: Option<&[Sent]>) -> Option<Vec<&Place>> {
        let sent = sent?;
        let repositories: Vec<Option<PathBuf>> = self
            .places
            .iter()
            .map(|place| git::common_dir(&place.folder))
            .collect();
        let mut from: Vec<&Place> = Vec::new();
        for one in sent {
            let found: Vec<&Place> = match one {
                Sent::Branch { name, dir } => {
                    let repository = match dir {
                        Some(dir) => git::common_dir(dir)?,
                        None => {
                            let first = repositories.first()?.clone()?;
                            if repositories.iter().any(|one| one.as_ref() != Some(&first)) {
                                return None;
                            }
                            first
                        }
                    };
                    self.places
                        .iter()
                        .zip(&repositories)
                        .filter(|(place, of)| {
                            of.as_ref() == Some(&repository)
                                && git::branch(&place.folder).as_deref() == Some(name.as_str())
                        })
                        .map(|(place, _)| place)
                        .collect()
                }
                Sent::Commit { dir, id } => {
                    let repository = git::common_dir(dir)?;
                    let commit = id.to_string();
                    self.places
                        .iter()
                        .zip(&repositories)
                        .filter(|(place, of)| {
                            of.as_ref() == Some(&repository)
                                && git::head(&place.folder).as_ref() == Some(&commit)
                        })
                        .map(|(place, _)| place)
                        .collect()
                }
                Sent::Other | Sent::Repository(_) => return None,
                Sent::Head(dir) => self
                    .places
                    .iter()
                    .filter(|place| same(&place.folder, dir))
                    .collect(),
            };
            if found.is_empty() {
                return None;
            }
            from.extend(found);
        }
        Some(from)
    }

    fn outside_run(&self, dir: &Path) -> bool {
        let Some(common) = git::common_dir(dir) else {
            return false;
        };
        !self
            .places
            .iter()
            .any(|p| git::common_dir(&p.folder).as_ref() == Some(&common))
            && !self.members.iter().any(|m| {
                !m.reads_only
                    && m.apart
                        .as_ref()
                        .is_some_and(|a| Path::new(&a.repository) == common)
            })
    }

    /// The last verdict on this exact tree wins. Reviewing the next tree
    /// in a stack does not revoke the previous one's approval.
    fn approved_tree(&self, gate: &RunGate, repository: &Path, tree: &str) -> bool {
        self.verdicts
            .iter()
            .rev()
            .find(|v| {
                v.gate == gate.id
                    && v.repository.as_deref() == Some(repository)
                    && v.tree.as_deref() == Some(tree)
            })
            .is_some_and(|v| v.approved && v.agent.eq_ignore_ascii_case(&gate.who))
    }

    /// A branch left behind by a switch can carry work no current
    /// folder shows. Each change gate needs evidence for the tip.
    fn unchecked_branch(&self, sent: &[Sent]) -> Option<String> {
        let gates: Vec<_> = self
            .gates
            .iter()
            .filter(|g| g.gate.when == When::Change)
            .collect();
        if gates.is_empty() {
            return None;
        }
        for source in sent {
            let (name, dir) = match source {
                Sent::Branch { name, dir } => (name.clone(), dir.as_ref()),
                Sent::Commit { dir, id } => (id.to_string(), Some(dir)),
                Sent::Head(dir) => ("HEAD".to_string(), Some(dir)),
                Sent::Other | Sent::Repository(_) => continue,
            };
            let folders = self
                .places
                .iter()
                .map(|p| &p.folder)
                .filter(|_| dir.is_none())
                .chain(dir);
            for folder in folders {
                if dir.is_some() && self.outside_run(folder) {
                    continue;
                }
                let Ok(repo) = git::open(folder) else {
                    continue;
                };
                let commit = match source {
                    Sent::Commit { id, .. } => repo.find_commit(*id),
                    Sent::Branch { .. } => repo
                        .find_branch(&name, git2::BranchType::Local)
                        .and_then(|branch| branch.get().peel_to_commit())
                        .or_else(|_| repo.revparse_single(&name)?.peel_to_commit()),
                    _ => repo.head().and_then(|head| head.peel_to_commit()),
                };
                let Ok(commit) = commit else { continue };
                let Some(common) = git::common_dir(folder) else {
                    continue;
                };
                let id = commit.id();
                let tip = id.to_string();
                let tree = commit.tree_id().to_string();
                let local = self.run.branch_tips.get(&common);
                if local.is_some_and(|tips| tips.contains(&tip)) {
                    continue;
                }
                let here = self
                    .places
                    .iter()
                    .filter(|p| git::common_dir(&p.folder).as_ref() == Some(&common));
                if here
                    .clone()
                    .any(|p| git::head(&p.folder).as_ref() == Some(&tip))
                {
                    continue;
                }
                let pending: Vec<_> = gates
                    .iter()
                    .filter(|gate| {
                        let waived = gate.standing == Standing::Waived
                            && gate
                                .waiver
                                .as_ref()
                                .is_some_and(|w| w.covers_commit(&repo, &common, id));
                        !waived && !self.approved_tree(&gate.gate, &common, &tree)
                    })
                    .collect();
                if pending.is_empty() {
                    continue;
                }
                let confirmed: BTreeSet<_> = here
                    .filter_map(|p| git2::Oid::from_str(p.tip.as_deref()?).ok())
                    .collect();
                let starts = self
                    .run
                    .base
                    .iter()
                    .filter(|_| git::common_dir(&self.run.folder).as_ref() == Some(&common))
                    .chain(local.into_iter().flatten())
                    .chain(self.run.checkouts.iter().filter_map(|(root, start)| {
                        let head = &start.as_ref()?.head;
                        (git::common_dir(root).as_ref() == Some(&common)).then_some(head)
                    }))
                    .filter_map(|tip| git2::Oid::from_str(tip).ok());
                let mut known: Vec<_> = confirmed.iter().copied().chain(starts).collect();
                if known.iter().any(|tip| git::from_start(&repo, *tip, id)) {
                    continue;
                }
                let paths = std::cell::LazyCell::new(|| {
                    // The default branch may have advanced since the merge.
                    // Only its confirmed history can supply a shared base.
                    known.extend(
                        confirmed
                            .into_iter()
                            .filter_map(|tip| git::newest_shared(&repo, id, tip)),
                    );
                    let base = git::outgoing_base(&repo, id, &known)?;
                    let from = git::prefix(&self.run.folder).ok()?;
                    git::changed_paths(&common, &from, Some(&base.to_string()), &tree).ok()
                });
                if pending.iter().any(|gate| {
                    gate.gate
                        .paths_to_check(self.plan.as_ref())
                        .is_none_or(|globs| {
                            paths
                                .as_ref()
                                .is_none_or(|paths| team::touches(globs, paths))
                        })
                }) {
                    return Some(format!(
                        "Sending is held. Chord cannot account for {name} in {}. Check out the commit in a folder of the run for review.",
                        folder.display()
                    ));
                }
            }
        }
        None
    }

    /// Why a push or a pull request that sends `sent` is held: a gate on
    /// the plan that is open, a gate on the change open in a place it
    /// sends from, or work there not committed, approved or not. Where
    /// what it sends is not known, or is in no place, every place is
    /// judged, as handing over is.
    fn sending_held(&self, sent: Option<&[Sent]>) -> Option<String> {
        if sent.is_some_and(|sources| {
            !sources.is_empty()
                && sources.iter().all(|source| match source {
                    Sent::Branch { dir: Some(dir), .. }
                    | Sent::Head(dir)
                    | Sent::Repository(dir)
                    | Sent::Commit { dir, .. } => self.outside_run(dir),
                    _ => false,
                })
        }) {
            return None;
        }
        let Some(from) = self.sent_from(sent) else {
            return self
                .handing_over_held()
                .map(|held| format!("{held} Pushing and opening or merging a pull request wait until every gate passes or the user waives it."))
                .or_else(|| self.uncommitted_in(&self.places.iter().collect::<Vec<_>>(), false))
                .or_else(|| self.unchecked_branch(sent?));
        };
        let open = self.gates.iter().find_map(|gate| {
            if !gate.standing.open() {
                return None;
            }
            if gate.gate.when == When::Plan || gate.folders.is_empty() {
                return Some((&gate.reason, None));
            }
            gate.folders
                .iter()
                .find(|folder| {
                    folder.standing.open()
                        && from.iter().any(|place| same(&place.folder, &folder.folder))
                })
                .map(|folder| {
                    (
                        &folder.reason,
                        (gate.folders.len() == 1).then_some(&folder.folder),
                    )
                })
        });
        match open {
            Some((reason, folder)) => {
                let mut held = vec![format!("Handing over is held: {reason}. A push or a pull request waits until every gate passes in the folders on what it sends, or the user waives the gate.")];
                if let Some(folder) = folder {
                    held.push(format!("The gate holds in {}.", folder.display()));
                }
                held.extend(self.merged_folders());
                Some(held.join(" "))
            }
            None => self.uncommitted_in(&from, false),
        }
    }

    /// The one line of attention shared by the held row and notification.
    pub(crate) fn approval_wait(&self) -> Option<String> {
        let mut waiting = self
            .gates
            .iter()
            .filter(|g| g.at_limit && g.standing.open());
        let first = waiting.next()?;
        Some(match waiting.count() {
            0 => format!("{} waits for you", first.gate.who),
            rest => format!("{} approvals wait for you", rest + 1),
        })
    }

    /// Whether every open gate waits for the user, so nothing the lead
    /// does moves the run on.
    pub fn waits_for_the_user(&self) -> bool {
        let mut open = self.gates.iter().filter(|gate| gate.standing.open());
        let mut any = false;
        let all = open.all(|gate| {
            any = true;
            gate.at_limit
        });
        any && all
    }

    /// The one line a run is summed up in: how many gates passed of how
    /// many, and while one holds, why, or while none does
    /// and the lead kept one, that it did.
    pub fn line(&self) -> String {
        let passed = self.gates.iter().filter(|g| !g.standing.open()).count();
        let count = format!("Gates {passed} of {}", self.gates.len());
        let kept = || {
            self.gates
                .iter()
                .find(|gate| gate.standing == Standing::Kept)
        };
        match self.first_open(None).or_else(kept) {
            Some(gate) => format!("{count} · {}", capitalised(&gate.reason)),
            None => count,
        }
    }
}

pub(crate) fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Opens the database the runs are kept in, made the first time.
pub(crate) fn open_store(home: &Path) -> Result<Connection, String> {
    let dir = folder(home);
    #[cfg(test)]
    crate::scratch::own_store(&dir);
    make_folder(&dir)?;
    let file = dir.join(FILE);
    // Made the user's alone before SQLite opens it: its journal files
    // take the database's permissions.
    make_own(&file).map_err(|e| format!("the run could not be kept in {}: {e}", dir.display()))?;
    RUNS.open(&file)
}

/// Whether the database the runs are kept in is there.
pub(crate) fn store_is_there(home: &Path) -> bool {
    folder(home).join(FILE).is_file()
}

/// The store, opened for one call.
pub struct Runs {
    conn: Connection,
    home: PathBuf,
}

impl Runs {
    /// Opens the store in the core's home, made the first time.
    pub fn open(home: &Path) -> Result<Self, String> {
        Ok(Self {
            conn: open_store(home)?,
            home: home.to_path_buf(),
        })
    }

    /// Opens the store only when it is there: reading a run never makes
    /// one.
    pub fn existing(home: &Path) -> Result<Option<Self>, String> {
        if !folder(home).join(FILE).is_file() {
            return Ok(None);
        }
        Self::open(home).map(Some)
    }

    /// Deletes the runs that ended more than [`KEPT_ENDED`] ago, with
    /// everything kept of them.
    fn prune(&self) -> Result<(), String> {
        let before = now() - KEPT_ENDED.as_secs() as i64;
        let old = "(SELECT lead FROM ended WHERE at < ?1)";
        for table in RUN_TABLES {
            self.conn
                .execute(
                    &format!("DELETE FROM {table} WHERE lead IN {old}"),
                    params![before],
                )
                .map_err(failed)?;
        }
        self.conn
            .execute("DELETE FROM ended WHERE at < ?1", params![before])
            .map_err(failed)?;
        // A Chord that does not know the earlier ids deletes a run's
        // members without them.
        self.conn
            .execute(
                "DELETE FROM earlier_sessions WHERE token NOT IN (SELECT token FROM members)",
                [],
            )
            .map_err(failed)?;
        // Nor does one that does not know keeps delete a run's keeps with
        // its verdicts.
        self.conn
            .execute(
                "DELETE FROM keeps WHERE verdict NOT IN (SELECT id FROM verdicts)",
                [],
            )
            .map_err(failed)?;
        // Nor does one that does not know hand-overs delete a run's hand-over,
        // one that does not know allowances its allowances, one that does
        // not know passes its passes, or one that does not know turn starts
        // its turn start.
        for table in ["handed_over", "allowed_rounds", "passes", "turn_starts"] {
            self.conn
                .execute(
                    &format!("DELETE FROM {table} WHERE lead NOT IN (SELECT lead FROM runs)"),
                    [],
                )
                .map_err(failed)?;
        }
        Ok(())
    }

    /// Takes back the end of a lead's run, with the waivers and the rounds
    /// the user gave it before it ended and the passes those waivers made,
    /// so it holds again from now on. What was done while it was ended is
    /// no turn's, so its next turn is read anew as it begins.
    /// Nothing for a run that has not ended. True when it had ended.
    fn reopen(&self, lead: &str) -> Result<bool, String> {
        let ended = self
            .conn
            .execute("DELETE FROM ended WHERE lead = ?1", params![lead])
            .map_err(failed)?
            > 0;
        if ended {
            for table in ["waivers", "waived", "allowed_rounds", "turn_starts"] {
                self.conn
                    .execute(
                        &format!("DELETE FROM {table} WHERE lead = ?1"),
                        params![lead],
                    )
                    .map_err(failed)?;
            }
            self.conn
                .execute(
                    "DELETE FROM passes WHERE lead = ?1 AND approval IS NULL",
                    params![lead],
                )
                .map_err(failed)?;
        }
        Ok(ended)
    }

    /// Deletes a lead's run with everything kept of it.
    fn remove(&self, lead: &str) -> Result<(), String> {
        for table in RUN_TABLES.iter().chain(&["ended"]) {
            self.conn
                .execute(
                    &format!("DELETE FROM {table} WHERE lead = ?1"),
                    params![lead],
                )
                .map_err(failed)?;
        }
        Ok(())
    }

    /// Runs `change` as one write, so another session's tool server sees
    /// all of it or none.
    fn at_once<T>(&self, change: impl FnOnce(&Self) -> Result<T, String>) -> Result<T, String> {
        if !self.conn.is_autocommit() {
            return change(self);
        }
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(failed)?;
        let made = change(self)?;
        transaction.commit().map_err(failed)?;
        Ok(made)
    }

    /// The run a lead leads, while it has not ended: an ended run holds
    /// nothing and takes nothing.
    pub fn run(&self, lead: &str) -> Result<Option<Run>, String> {
        let row = self
            .conn
            .query_row(
                "SELECT team, folder, base, at, followed, landed, pushed, checkouts, branch_tips FROM runs
                 WHERE lead = ?1 AND lead NOT IN (SELECT lead FROM ended)",
                params![lead],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                        row.get::<_, Option<String>>(8)?,
                    ))
                },
            )
            .optional()
            .map_err(failed)?;
        let Some((team, folder, base, at, followed, landed, pushed, checkouts, branch_tips)) = row
        else {
            return Ok(None);
        };
        let team = team::read_stored(&team, || {
            let path = crate::settings::settings_path(&self.home);
            std::fs::read_to_string(path)
                .ok()
                .and_then(|text| {
                    crate::settings::parse(&crate::adapter::Registry::default(), &text)
                })
                .map(|settings| settings.agents)
                .unwrap_or_default()
        })?;
        Ok(Some(Run {
            lead: lead.to_string(),
            branch_tips: branch_tips
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default(),
            checkouts: checkouts
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default(),
            team,
            folder: PathBuf::from(folder),
            base,
            at,
            followed: followed.and_then(|kept| serde_json::from_str(&kept).ok()),
            landed,
            pushed,
        }))
    }

    /// What is known of the default branches the work of the lead's run is
    /// measured against, its own and that of each other repository its
    /// members change files in, keeping what was found out. A remote may be
    /// asked, so the caller holds no write. `patience` says how long each
    /// answer is waited for.
    fn landed(&self, lead: &str, patience: Patience) -> Result<Known, String> {
        let Some(run) = self.run(lead)? else {
            return Ok(Known::default());
        };
        let all = self.members(lead)?;
        let (members, apart) = by_repository(&run, all);
        let others: Vec<&Path> = apart
            .iter()
            .flat_map(|(_, members)| members)
            .map(|member| member.folder.as_path())
            .collect();
        let landed = default_branch::read(&run, &members, &others, patience);
        let recorded = run.followed.as_ref().map(|followed| &followed.tip);
        let known = run.landed.as_ref().or(recorded);
        // No commit is known while the history cannot be trusted, and the one
        // kept counts again once it can.
        let tip = landed.tip.as_ref().or(known);
        if tip != known || landed.pushed != run.pushed {
            // Where it cannot be kept, it is found out again.
            let _ = self.conn.execute(
                "UPDATE runs SET landed = ?1, pushed = ?2 WHERE lead = ?3 AND at = ?4",
                params![tip, landed.pushed, lead, run.at],
            );
        }
        let mut found = Known {
            lead: landed,
            apart: HashMap::new(),
        };
        for (at, (repository, there)) in apart.iter().enumerate() {
            let elsewhere: Vec<&Path> = apart
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != at)
                .flat_map(|(_, (_, members))| members)
                .chain(&members)
                .map(|member| member.folder.as_path())
                .chain([run.folder.as_path()])
                .collect();
            self.landed_apart(
                &run,
                repository,
                there.clone(),
                &elsewhere,
                patience,
                &mut found,
            )?;
        }
        Ok(found)
    }

    /// What is known of the default branch of `repository`, another than the
    /// lead's, for its `members`, put in `found`. A member with no commit to
    /// count from in a folder that has commits is given the newest one its
    /// folder shares with that branch, once the remote confirmed the
    /// branch, and until then says why it has none. Nothing is read, and
    /// the remote not asked, where no member there changes files.
    fn landed_apart(
        &self,
        run: &Run,
        repository: &str,
        mut members: Vec<Member>,
        others: &[&Path],
        patience: Patience,
        found: &mut Known,
    ) -> Result<(), String> {
        let Some(folder) = members
            .iter()
            .find(|member| !member.reads_only && member.folder.exists())
            .map(|member| member.folder.clone())
        else {
            return Ok(());
        };
        let heads: HashMap<String, String> = members
            .iter()
            .filter(|member| member.base.is_none())
            .filter_map(|member| Some((member.token.clone(), git::head(&member.folder)?)))
            .collect();
        // Recorded here only for members an earlier Chord recorded, and once:
        // one that joins now is recorded with what was followed then, be it
        // nothing.
        // That no branch could be followed is kept as well: what could be
        // since may have been made so by the run's sessions.
        let mut known = apart_of(&members).unwrap_or_else(|| {
            default_branch::recorded_apart(&folder, run.at)
                .unwrap_or_else(|| unfollowed(repository.to_string(), false))
        });
        let read_as = |known: &Apart| Run {
            folder: folder.clone(),
            base: None,
            at: known.since,
            followed: known.followed.clone(),
            landed: known.landed.clone(),
            pushed: known.pushed.clone(),
            ..run.clone()
        };
        let mut unknown = None;
        if known.no_remote {
            unknown = Some(format!(
                "Its repository follows no remote. {}",
                default_branch::FOR_GOOD
            ));
        } else if known.repository.is_empty() {
            unknown = Some(format!(
                "The folder was in no repository of its own when its member joined, and what one put there since follows does not count. {}",
                default_branch::FOR_GOOD
            ));
        } else if known.followed.is_none() {
            unknown = Some(format!(
                "Its repository followed no remote whose default branch Chord could read when Chord recorded it for the run, and one added or changed since does not count. {}",
                default_branch::FOR_GOOD
            ));
        } else if !known.sure && !heads.is_empty() {
            match default_branch::confirmed(&read_as(&known), run.at, &members, others, patience) {
                Ok(tip) => {
                    known.sure = true;
                    known.pushed = None;
                    if let Some(followed) = &mut known.followed {
                        followed.tip = tip;
                    }
                }
                Err(untold) => {
                    unknown = Some(untold.why);
                    known.pushed = untold.pushed;
                }
            }
        }
        let landed = if known.sure || known.followed.is_none() {
            default_branch::read(&read_as(&known), &members, others, patience)
        } else {
            Landed::default()
        };
        if known.sure {
            if landed.tip.is_some() {
                known.landed = landed.tip.clone();
            } else {
                unknown = landed.unsure.clone();
            }
            known.pushed = landed.pushed.clone();
        }
        for member in members.iter_mut() {
            let mut landed = landed.clone();
            let unset = member.base.is_none();
            if let Some(head) = heads.get(&member.token) {
                member.base = landed
                    .tip
                    .as_ref()
                    .filter(|_| unknown.is_none())
                    .and_then(|tip| git::merge_base(&member.folder, tip, head));
                if member.base.is_none() {
                    let why = unknown.clone().unwrap_or_else(|| {
                        format!(
                            "It shares no commit with the default branch of the remote its repository follows. {}",
                            default_branch::cleared(None)
                        )
                    });
                    landed.unsure = Some(format!(
                        "Chord does not know which commit the change in {} counts from, so every file there counts as new. {why}",
                        member.folder.display()
                    ));
                }
            }
            let settled = unset && member.base.is_some();
            let moved = member.apart.as_ref() != Some(&known);
            if settled || moved {
                let text = serde_json::to_string(&known).map_err(|e| e.to_string())?;
                // Where it cannot be kept, it is found out again. What
                // another process kept meanwhile stands where this would
                // put another address in its place, or doubt what the
                // remote confirmed.
                let _ = self.conn.execute(
                    "UPDATE members SET base = COALESCE(base, ?1), apart = ?2
                     WHERE token = ?3 AND lead = ?4
                       AND (apart IS NULL
                            OR ?5 AND (?6 OR json_extract(apart, '$.sure') IS NOT 1))",
                    params![
                        member.base,
                        text,
                        member.token,
                        run.lead,
                        member.apart.is_some(),
                        known.sure
                    ],
                );
            }
            found
                .apart
                .insert(member.token.clone(), (member.base.clone(), landed));
        }
        Ok(())
    }

    /// The commit the change in the folder of a member that joins counts
    /// from, with what is known of the default branch of its repository
    /// where that is another than the lead's; see [`Member::base`]. A clone
    /// that shares history with the run counts as the lead's repository. No
    /// remote is asked, so a member in another repository has no such commit
    /// until a reading has that repository's remote confirm its branch.
    fn begins_at(
        &self,
        run: &Run,
        folder: &Path,
    ) -> Result<(Option<String>, Option<Apart>), String> {
        if same(folder, &run.folder) {
            return Ok((run.base.clone(), None));
        }
        let head = git::head(folder);
        let shared = run
            .base
            .as_deref()
            .zip(head.as_deref())
            .and_then(|(base, head)| git::merge_base(folder, base, head));
        let repository = git::common_dir(folder);
        if shared.is_some() {
            return Ok((shared, None));
        }
        let Some(repository) =
            repository.filter(|there| Some(there) != git::common_dir(&run.folder).as_ref())
        else {
            return Ok((None, Some(unfollowed(String::new(), false))));
        };
        let repository = repository.to_string_lossy().into_owned();
        let (_, apart) = by_repository(run, self.members(&run.lead)?);
        let (before, others): (Vec<_>, Vec<_>) = apart
            .into_iter()
            .partition(|(there, _)| *there == repository);
        let before: Vec<Member> = before.into_iter().flat_map(|(_, there)| there).collect();
        let known = apart_of(&before).unwrap_or_else(|| {
            default_branch::recorded_apart(folder, run.at).unwrap_or_else(|| {
                // A copy of a repository the run works in may have had its
                // remote taken away.
                let a_copy = || {
                    others.iter().flat_map(|(_, there)| there).any(|member| {
                        let tip = member.apart.as_ref().and_then(|apart| {
                            apart.followed.as_ref().map(|followed| &followed.tip)
                        });
                        let now = git::head(&member.folder);
                        let known = [member.base.as_ref(), tip, now.as_ref()];
                        head.as_ref().is_some_and(|head| {
                            known
                                .into_iter()
                                .flatten()
                                .any(|at| git::merge_base(folder, at, head).is_some())
                                || now.as_ref().is_some_and(|now| {
                                    git::merge_base(&member.folder, now, head).is_some()
                                })
                        })
                    })
                };
                let alone = before.is_empty() && default_branch::no_remote(folder) && !a_copy();
                unfollowed(repository, alone)
            })
        });
        let base = head.and_then(|head| git::merge_base(folder, known.tip()?, &head));
        Ok((base, Some(known)))
    }

    pub fn member(&self, token: &str) -> Result<Option<Member>, String> {
        self.conn
            .query_row(
                "SELECT token, lead, agent, session, reads_only, brief, folder, base, shallow, apart FROM members
                 WHERE token = ?1",
                params![token],
                member_from,
            )
            .optional()
            .map_err(failed)
    }

    pub fn members(&self, lead: &str) -> Result<Vec<Member>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT token, lead, agent, session, reads_only, brief, folder, base, shallow, apart FROM members
                 WHERE lead = ?1 ORDER BY rowid",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], member_from)
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    /// The ids the members of a lead's run went by before the one each is
    /// on now, each with the member's token.
    fn earlier_sessions(&self, lead: &str) -> Result<Vec<(String, String)>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT earlier.token, earlier.session FROM earlier_sessions AS earlier
                 JOIN members ON members.token = earlier.token AND members.lead = earlier.lead
                 WHERE earlier.lead = ?1",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    /// The member a token names goes on as the conversation `session`: the
    /// id it was on is kept among its earlier ones, which still name it.
    /// Nothing for a token that is no member.
    fn went_on(&self, token: &str, session: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO earlier_sessions (lead, token, session)
                 SELECT lead, token, session FROM members
                 WHERE token = ?1 AND session IS NOT NULL AND session <> ?2",
                params![token, session],
            )
            .map_err(failed)?;
        self.conn
            .execute(
                "UPDATE members SET session = ?2 WHERE token = ?1",
                params![token, session],
            )
            .map_err(failed)?;
        Ok(())
    }

    /// The lead of the run a session is in, as its lead or a member, while
    /// the run has not ended.
    pub fn lead_of(&self, token: &str) -> Result<Option<String>, String> {
        if self.run(token)?.is_some() {
            return Ok(Some(token.to_string()));
        }
        let Some(member) = self.member(token)? else {
            return Ok(None);
        };
        Ok(self.run(&member.lead)?.map(|_| member.lead))
    }

    /// The active lead for each team session, without reading any work.
    pub(crate) fn active_teams(&self) -> Result<HashMap<String, String>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT token,lead FROM members WHERE lead NOT IN (SELECT lead FROM ended)
             UNION ALL SELECT lead,lead FROM runs WHERE lead NOT IN (SELECT lead FROM ended)",
            )
            .map_err(failed)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    pub fn gates(&self, lead: &str) -> Result<Vec<RunGate>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, who, time, touches, rounds, added FROM gates
                 WHERE lead = ?1 ORDER BY id",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, u32>(4)?,
                    row.get::<_, bool>(5)?,
                ))
            })
            .map_err(failed)?;
        let mut gates = Vec::new();
        for row in rows {
            let (id, who, time, touches, rounds, added) = row.map_err(failed)?;
            gates.push(RunGate {
                id,
                who,
                when: if time == "plan" {
                    When::Plan
                } else {
                    When::Change
                },
                touches: touches.and_then(|text| serde_json::from_str(&text).ok()),
                rounds,
                added,
            });
        }
        Ok(gates)
    }

    fn insert_gate(
        &self,
        lead: &str,
        id: i64,
        gate: &Gate,
        rounds: u32,
        added: bool,
    ) -> Result<(), String> {
        let touches = gate
            .touches
            .as_ref()
            .map(|globs| serde_json::to_string(globs).unwrap_or_default());
        let time = match gate.when {
            When::Plan => "plan",
            When::Change => "change",
        };
        self.conn
            .execute(
                "INSERT INTO gates (lead, id, who, time, touches, rounds, added)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![lead, id, gate.who.trim(), time, touches, rounds, added],
            )
            .map_err(failed)?;
        Ok(())
    }

    pub fn latest_plan(&self, lead: &str) -> Result<Option<Plan>, String> {
        self.conn
            .query_row(
                "SELECT version, text, paths, hash, at FROM plans
                 WHERE lead = ?1 ORDER BY version DESC LIMIT 1",
                params![lead],
                plan_from,
            )
            .optional()
            .map_err(failed)
    }

    pub fn plans(&self, lead: &str) -> Result<Vec<Plan>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT version, text, paths, hash, at FROM plans
                 WHERE lead = ?1 ORDER BY version",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], plan_from)
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    pub fn verdicts(&self, lead: &str) -> Result<Vec<Verdict>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, gate, token, agent, agent_version, seen, plan, brief, approved,
                        findings, at, folder, base, follow_ups, tree, tree_base, repository
                 FROM verdicts WHERE lead = ?1 ORDER BY id",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], |row| {
                Ok(Verdict {
                    id: row.get(0)?,
                    gate: row.get(1)?,
                    token: row.get(2)?,
                    agent: row.get(3)?,
                    agent_version: row.get(4)?,
                    on: row.get(5)?,
                    plan: row.get(6)?,
                    brief: row.get(7)?,
                    approved: row.get(8)?,
                    findings: row.get(9)?,
                    at: row.get(10)?,
                    folder: row.get::<_, Option<String>>(11)?.map(PathBuf::from),
                    base: row.get(12)?,
                    follow_ups: row.get::<_, Option<String>>(13)?.unwrap_or_default(),
                    tree: row.get(14)?,
                    tree_base: row.get(15)?,
                    repository: row.get::<_, Option<String>>(16)?.map(PathBuf::from),
                })
            })
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    pub fn keeps(&self, lead: &str) -> Result<Vec<Keep>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT id, gate, verdict, token, folder, seen, base, reason, at
                 FROM keeps WHERE lead = ?1 ORDER BY id",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], |row| {
                Ok(Keep {
                    id: row.get(0)?,
                    gate: row.get(1)?,
                    verdict: row.get(2)?,
                    token: row.get(3)?,
                    folder: PathBuf::from(row.get::<_, String>(4)?),
                    on: row.get(5)?,
                    base: row.get(6)?,
                    reason: row.get(7)?,
                    at: row.get(8)?,
                })
            })
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    /// The user's waivers, one for each gate waived, the latest given,
    /// one in `waived` over one in `waivers` given the same second. Those
    /// in `waived` name what they were given for, and the run and the gate
    /// they were given in: a Chord that knows only `waivers` leaves them
    /// when it removes a run, and one that names another run or gate is
    /// not read. Those in `waivers` were recorded by a Chord that kept none
    /// of it, and cover nothing; a Chord that knows only `waivers` reads a
    /// gate waived in `waived` as not waived. A run such a Chord ended and
    /// began again keeps the run it was, so the waivers given in `waived`
    /// before it ended stand for it, each still only for what it covers.
    pub fn waivers(&self, lead: &str) -> Result<Vec<Waiver>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT w.gate, w.reason, w.at, w.covers, 1 FROM waived w
                 JOIN runs r ON r.lead = w.lead AND r.at = w.run_at
                 JOIN gates g ON g.lead = w.lead AND g.id = w.gate AND g.who = w.who
                     AND g.time = w.time AND g.touches IS w.touches
                 WHERE w.lead = ?1
                 UNION ALL
                 SELECT gate, reason, at, '[]', 0 FROM waivers WHERE lead = ?1
                 ORDER BY 1, 3, 5",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], |row| {
                let covers: String = row.get(3)?;
                let covers: Vec<Covered> = serde_json::from_str(&covers).unwrap_or_default();
                Ok(Waiver {
                    by: covers.first().and_then(|c| c.by.clone()),
                    gate: row.get(0)?,
                    reason: row.get(1)?,
                    at: row.get(2)?,
                    covers,
                })
            })
            .map_err(failed)?;
        let mut waivers: Vec<Waiver> = Vec::new();
        for waiver in rows {
            let waiver = waiver.map_err(failed)?;
            match waivers.last_mut() {
                Some(last) if last.gate == waiver.gate => *last = waiver,
                _ => waivers.push(waiver),
            }
        }
        Ok(waivers)
    }

    /// The user's allowances of another round, the earliest first, those
    /// given in the run as it began and in the gate as it is; one a build
    /// that does not know them left from another run or gate is not read.
    pub fn allowances(&self, lead: &str) -> Result<Vec<Allowance>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT a.gate, a.folder, a.at, a.covers, a.grant_of, a.id FROM allowed_rounds a
                 JOIN runs r ON r.lead = a.lead AND r.at = a.run_at
                 JOIN gates g ON g.lead = a.lead AND g.id = a.gate AND g.who = a.who
                     AND g.time = a.time AND g.touches IS a.touches
                 WHERE a.lead = ?1
                 ORDER BY a.id",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], |row| {
                let covers: String = row.get(3)?;
                let covers: Option<Covered> = serde_json::from_str(&covers).ok();
                Ok(Allowance {
                    by: covers.as_ref().and_then(|c| c.by.clone()),
                    answered: false,
                    id: row.get(5)?,
                    gate: row.get(0)?,
                    folder: row.get::<_, Option<String>>(1)?.map(PathBuf::from),
                    at: row.get(2)?,
                    grant: row.get(4)?,
                    covers,
                })
            })
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    /// The passes recorded of a lead's gates, the earliest first, those
    /// given in the run as it began and in the gate as it is, an approval's
    /// only while its verdict is kept.
    fn passes(&self, lead: &str) -> Result<Vec<Pass>, String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT p.gate, p.folder, p.approval, p.waived_at, p.verdict, p.allowance,
                        p.carried
                 FROM passes p
                 JOIN runs r ON r.lead = p.lead AND r.at = p.run_at
                 JOIN gates g ON g.lead = p.lead AND g.id = p.gate AND g.who = p.who
                     AND g.time = p.time AND g.touches IS p.touches
                 WHERE p.lead = ?1 AND (p.approval IS NULL OR p.approval IN
                     (SELECT id FROM verdicts WHERE lead = ?1 AND gate = p.gate AND approved))
                 ORDER BY p.id",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(params![lead], |row| {
                let carried: String = row.get(6)?;
                Ok(Pass {
                    gate: row.get(0)?,
                    folder: row.get::<_, Option<String>>(1)?.map(PathBuf::from),
                    approval: row.get(2)?,
                    waived_at: row.get(3)?,
                    since: Since {
                        verdict: row.get(4)?,
                        allowance: row.get(5)?,
                    },
                    carried: serde_json::from_str(&carried).unwrap_or_default(),
                })
            })
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    /// Records that `gate` let the work through on the plan, or with a
    /// folder in the place there: by the approving verdict `approval`, or
    /// by the user's waiver given at `waived_at`, after every verdict and
    /// allowance recorded so far, with the folders whose asks counted
    /// there then.
    fn record_pass(
        &self,
        lead: &str,
        gate: i64,
        folder: Option<&Path>,
        approval: Option<i64>,
        waived_at: Option<i64>,
        carried: &[PathBuf],
    ) -> Result<(), String> {
        let carried = serde_json::to_string(carried).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO passes (lead, gate, folder, approval, waived_at, verdict, allowance,
                                     carried, run_at, who, time, touches)
                 SELECT ?1, ?2, ?3, ?4, ?5,
                        (SELECT COALESCE(MAX(id), 0) FROM verdicts),
                        (SELECT COALESCE(MAX(id), 0) FROM allowed_rounds),
                        ?6, r.at, g.who, g.time, g.touches
                 FROM runs r JOIN gates g ON g.lead = r.lead AND g.id = ?2
                 WHERE r.lead = ?1",
                params![
                    lead,
                    gate,
                    folder.map(|folder| folder.to_string_lossy().into_owned()),
                    approval,
                    waived_at,
                    carried
                ],
            )
            .map_err(failed)?;
        Ok(())
    }

    /// The lead's hand-over in the run as it began at `run_at`, however
    /// the work stands.
    fn hand_over(&self, lead: &str, run_at: i64) -> Result<Option<HandOver>, String> {
        self.conn
            .query_row(
                "SELECT line, at, covers FROM handed_over WHERE lead = ?1 AND run_at = ?2",
                params![lead, run_at],
                |row| {
                    let covers: String = row.get(2)?;
                    Ok(HandOver {
                        line: row.get(0)?,
                        at: row.get(1)?,
                        covers: serde_json::from_str(&covers).unwrap_or_default(),
                    })
                },
            )
            .optional()
            .map_err(failed)
    }

    /// Takes back the lead's hand-over, as the work moves on.
    fn take_back(&self, lead: &str) -> Result<bool, String> {
        self.conn
            .execute("DELETE FROM handed_over WHERE lead = ?1", params![lead])
            .map(|deleted| deleted > 0)
            .map_err(failed)
    }
}

/// What is known of the default branches a run's work is measured against.
#[derive(Debug, Clone, Default, PartialEq)]
struct Known {
    /// The one the run follows.
    lead: Landed,
    /// For each member in another repository than the lead's, by its token,
    /// the commit the change in its folder began at and what is known of
    /// its repository's.
    apart: HashMap<String, (Option<String>, Landed)>,
}

/// A run's members in the lead's repository, and those in each other, by
/// the git directory its worktrees share. One with a commit to count from
/// and no record of its own repository shares history with the run, and
/// goes with the lead's. One that joined with no repository of its own goes
/// by where its folder is now.
fn by_repository(run: &Run, members: Vec<Member>) -> (Vec<Member>, Vec<(String, Vec<Member>)>) {
    let leads = git::common_dir(&run.folder);
    let mut with_lead = Vec::new();
    let mut apart: Vec<(String, Vec<Member>)> = Vec::new();
    for member in members {
        let repository = match &member.apart {
            Some(apart) if !apart.repository.is_empty() => Some(apart.repository.clone()),
            _ if member.base.is_none() => git::common_dir(&member.folder)
                .filter(|there| Some(there) != leads.as_ref())
                .map(|there| there.to_string_lossy().into_owned()),
            _ => None,
        };
        let Some(repository) = repository else {
            with_lead.push(member);
            continue;
        };
        match apart.iter_mut().find(|(there, _)| *there == repository) {
            Some((_, members)) => members.push(member),
            None => apart.push((repository, vec![member])),
        }
    }
    (with_lead, apart)
}

/// What is kept of the default branch of the repository the members are
/// in: what its remote confirmed before what names a branch, and that
/// before what names none, the first kept of each.
fn apart_of(members: &[Member]) -> Option<Apart> {
    members
        .iter()
        .filter_map(|member| member.apart.as_ref())
        .min_by_key(|apart| (!apart.sure, apart.followed.is_none()))
        .cloned()
}

/// What is kept of a repository that follows no branch Chord can read.
fn unfollowed(repository: String, no_remote: bool) -> Apart {
    Apart {
        repository,
        followed: None,
        since: crate::notes::now(),
        sure: false,
        no_remote,
        landed: None,
        pushed: None,
    }
}

fn member_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    Ok(Member {
        token: row.get(0)?,
        lead: row.get(1)?,
        agent: row.get(2)?,
        session: row.get(3)?,
        reads_only: row.get(4)?,
        brief: row.get(5)?,
        folder: PathBuf::from(row.get::<_, String>(6)?),
        base: row.get(7)?,
        shallow: row.get(8)?,
        apart: row
            .get::<_, Option<String>>(9)?
            .and_then(|kept| serde_json::from_str(&kept).ok()),
    })
}

fn plan_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Plan> {
    let paths: String = row.get(2)?;
    Ok(Plan {
        version: row.get(0)?,
        text: row.get(1)?,
        paths: serde_json::from_str(&paths).unwrap_or_default(),
        hash: row.get(3)?,
        at: row.get(4)?,
    })
}

/// Begins the run of a lead started with a team, in its folder, with the
/// team's gates. A lead started again with the team its run has goes on
/// with that run's record, an ended run's too, which holds again from then
/// on without the waivers the user gave it before it ended. A lead
/// started with any other team, or the same team since changed, ends
/// the run it had: its record is removed, its members are in no run, and a
/// run begins with the team as it is now.
///
/// With `from_here`, a lead that takes up a team partway through its
/// conversation, the run always begins anew: whatever run it had, of any
/// team, ended or not, is removed as above, and the new one counts from
/// the commit its folder is at now, so what is not committed there is its
/// change.
#[cfg(test)]
pub(crate) fn test_begin(
    home: &Path,
    lead: &str,
    team: &Team,
    folder: &Path,
) -> Result<Run, String> {
    begin(
        &crate::adapter::Registry::default(),
        home,
        lead,
        team,
        folder,
        false,
    )
}

pub fn begin(
    registry: &crate::adapter::Registry,
    home: &Path,
    lead: &str,
    team: &Team,
    folder: &Path,
    from_here: bool,
) -> Result<Run, String> {
    begin_with_projects(registry, home, lead, team, folder, from_here, &[])
}

pub(crate) fn begin_with_projects(
    registry: &crate::adapter::Registry,
    home: &Path,
    lead: &str,
    team: &Team,
    folder: &Path,
    from_here: bool,
    projects: &[PathBuf],
) -> Result<Run, String> {
    let lead = lead.trim();
    if lead.is_empty() {
        return Err("A run needs its lead's token.".into());
    }
    team::check_team(registry, team)?;
    let runs = Runs::open(home)?;
    // A session can write in another open project before anyone joins
    // there. Read each checkout once, outside the database write lock.
    // A conversation taking up a team may already have written in any
    // of these checkouts, including worktrees of its previous members.
    let existing: bool = runs
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE lead = ?1)",
            [lead],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let (checkouts, branch_tips) = if from_here || existing {
        Default::default()
    } else {
        git::starting_checkouts(
            std::iter::once(folder).chain(projects.iter().map(PathBuf::as_path)),
        )
    };
    runs.at_once(|runs| {
        runs.prune()?;
        if from_here {
            runs.remove(lead)?;
        }
        runs.reopen(lead)?;
        if let Some(run) = runs.run(lead)? {
            if run.team == *team {
                return Ok(run);
            }
            runs.remove(lead)?;
        }
        let run = Run {
            lead: lead.to_string(),
            checkouts,
            branch_tips,
            team: team.clone(),
            folder: folder.to_path_buf(),
            base: git::head(folder),
            at: now(),
            followed: default_branch::recorded(folder),
            landed: None,
            pushed: None,
        };
        let followed = run
            .followed
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| e.to_string())?;
        let team_json = serde_json::to_string(&team::for_file(team)).map_err(|e| e.to_string())?;
        runs.conn
            .execute(
                "INSERT INTO runs (lead, team, folder, base, at, followed, checkouts, branch_tips)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    lead,
                    team_json,
                    folder.to_string_lossy(),
                    run.base,
                    run.at,
                    followed,
                    serde_json::to_string(&run.checkouts).map_err(|e| e.to_string())?,
                    serde_json::to_string(&run.branch_tips).map_err(|e| e.to_string())?
                ],
            )
            .map_err(failed)?;
        for (index, gate) in team.gates.iter().enumerate() {
            runs.insert_gate(lead, index as i64 + 1, gate, team.rounds_of(gate), false)?;
        }
        Ok(run)
    })
}

/// The name of the team a run was stored with, trimmed, where it can be
/// read.
fn named(stored: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(stored).ok()?;
    Some(value.get("name")?.as_str()?.trim().to_string())
}

/// How a lead started again went on with the run it had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejoined {
    /// Its run goes on as it was.
    Kept,
    /// Its run had ended, and holds again.
    Reopened,
    /// No run of it is kept.
    NotKept,
}

/// Engages again the run of a lead started again with the team named
/// `team`: a run that goes on keeps its record and the team it began
/// with, whatever team the start names and whatever that team has become
/// since. An ended one of the team named holds again from then on without
/// the waivers the user gave it before it ended, as [`begin`] reopens it;
/// an ended one of another team is one the lead left, and stays ended, so
/// none is kept for the team named. Team names match as settings name
/// teams, trimmed and in any case. Never begins a run.
pub fn rejoin(home: &Path, lead: &str, team: &str) -> Result<Rejoined, String> {
    let lead = lead.trim();
    if lead.is_empty() {
        return Ok(Rejoined::NotKept);
    }
    let Some(runs) = Runs::existing(home)? else {
        return Ok(Rejoined::NotKept);
    };
    runs.at_once(|runs| {
        runs.prune()?;
        let kept = runs
            .conn
            .query_row(
                "SELECT team, lead IN (SELECT lead FROM ended) FROM runs WHERE lead = ?1",
                params![lead],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()
            .map_err(failed)?;
        let Some((stored, ended)) = kept else {
            return Ok(Rejoined::NotKept);
        };
        let same = named(&stored).is_some_and(|name| name.eq_ignore_ascii_case(team.trim()));
        if ended && !same {
            return Ok(Rejoined::NotKept);
        }
        Ok(if runs.reopen(lead)? {
            Rejoined::Reopened
        } else {
            Rejoined::Kept
        })
    })
}

/// Ends the run a lead leads: its gates hold nothing from then on, its
/// members are in no run, and it is deleted once [`KEPT_ENDED`] has passed.
/// True when a run ended; false for a session that leads none, a member's
/// included, whose end ends nothing. The lead's session is gone once its
/// row is closed for good, and the user may end a run before that.
pub fn end(home: &Path, lead: &str) -> Result<bool, String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(false);
    };
    runs.at_once(|runs| {
        runs.prune()?;
        if runs.run(lead)?.is_none() {
            return Ok(false);
        }
        runs.conn
            .execute(
                "INSERT INTO ended (lead, at) VALUES (?1, ?2) ON CONFLICT (lead) DO NOTHING",
                params![lead, now()],
            )
            .map_err(failed)?;
        Ok(true)
    })
}

/// Records a session the lead started as one of its team's agents, in the
/// folder it works in, with the brief it was given and, once known, its
/// harness's id. The change in a folder other than the lead's counts from
/// the newest commit it shares with the run's. A member recorded already
/// keeps its agent, brief and folder and takes the id, and the id it was on
/// still names it, as [`member_by_session`] takes it. A brief is a record
/// and never holds a start back: one longer than [`BRIEF_MOST`] is kept
/// cut to that.
#[allow(clippy::too_many_arguments)]
pub fn join(
    home: &Path,
    lead: &str,
    token: &str,
    agent: &str,
    folder: &Path,
    session: Option<&str>,
    reads_only: bool,
    brief: &str,
) -> Result<Member, String> {
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        runs.record(lead, token, agent, folder, session, reads_only, brief)?
            .ok_or_else(|| "That lead has no run.".to_string())
    })
}

/// What the settings have of the team of a run, found by its name, as a
/// team has no other mark.
enum Listed {
    Has(Vec<team::Member>),
    /// No team has the name: the run's was renamed or deleted.
    Gone,
    /// No settings file reads, or the team's entry in it does not.
    Unread,
}

fn listed(registry: &crate::adapter::Registry, home: &Path, name: &str) -> Listed {
    let Some(settings) = std::fs::read_to_string(crate::settings::settings_path(home))
        .ok()
        .and_then(|text| crate::settings::parse(registry, &text))
    else {
        return Listed::Unread;
    };
    if let Some(team) = settings.team_named(registry, name) {
        return Listed::Has(team.members);
    }
    let unread = settings.unread_entries.iter().any(|entry| {
        let of = entry.name.trim();
        entry.field == "teams" && (of.is_empty() || of.eq_ignore_ascii_case(name.trim()))
    });
    if unread {
        Listed::Unread
    } else {
        Listed::Gone
    }
}

/// What the lead of a run is told when no team in the settings has the
/// name of its run's any more; None while one has, or may have.
pub(crate) fn team_gone(
    registry: &crate::adapter::Registry,
    home: &Path,
    team: &Team,
) -> Option<String> {
    matches!(listed(registry, home, &team.name), Listed::Gone).then(|| {
        format!(
            "No team in the settings is named {} any more: it was renamed or deleted. This run keeps the agents it had, and no change to a team's agents reaches it.",
            team::quoted(team.name.trim())
        )
    })
}

/// Takes the agents the team has in the settings now, with the models it
/// gives them, for the run the session `token` names is in, and writes them
/// to its record where they differ. Who leads, plans and builds, the gates
/// and their rounds, and the members that joined stay as they are. The run
/// keeps the agents it has where its team is renamed or deleted and where
/// the settings cannot be read.
pub fn refresh(
    registry: &crate::adapter::Registry,
    home: &Path,
    token: &str,
) -> Result<(), String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(());
    };
    let Some(lead) = runs.lead_of(token)? else {
        return Ok(());
    };
    let differs = |runs: &Runs| -> Result<Option<Team>, String> {
        let Some(mut team) = runs.run(&lead)?.map(|run| run.team) else {
            return Ok(None);
        };
        match listed(registry, home, &team.name) {
            Listed::Has(members) if members != team.members => {
                team.members = members;
                Ok(Some(team))
            }
            _ => Ok(None),
        }
    };
    if differs(&runs)?.is_none() {
        return Ok(());
    }
    runs.at_once(|runs| {
        let Some(team) = differs(runs)? else {
            return Ok(());
        };
        let kept = serde_json::to_string(&team::for_file(&team)).map_err(|e| e.to_string())?;
        runs.conn
            .execute(
                "UPDATE runs SET team = ?2 WHERE lead = ?1",
                params![lead, kept],
            )
            .map_err(failed)?;
        Ok(())
    })
}

impl Runs {
    /// The agent a session is in the lead's run already, whether or not the
    /// team still has it: as the member `token` names, or as the member of
    /// the agent whose conversation `session` is.
    fn joined_as(
        &self,
        lead: &str,
        token: &str,
        agent: &str,
        session: Option<&str>,
    ) -> Result<Option<String>, String> {
        let members = self.members(lead)?;
        if let Some(member) = members.iter().find(|member| member.token == token) {
            return Ok(Some(member.agent.clone()));
        }
        let Some(session) = session.map(str::trim).filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        let earlier = self.earlier_sessions(lead)?;
        Ok(members
            .iter()
            .filter(|member| member.agent.eq_ignore_ascii_case(agent))
            .find(|member| {
                member.session.as_deref() == Some(session)
                    || earlier
                        .iter()
                        .any(|(token, id)| *token == member.token && id == session)
            })
            .map(|member| member.agent.clone()))
    }

    /// [`join`] within a write the caller holds. None when the lead has
    /// no run, or its run has ended.
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        lead: &str,
        token: &str,
        agent: &str,
        folder: &Path,
        session: Option<&str>,
        reads_only: bool,
        brief: &str,
    ) -> Result<Option<Member>, String> {
        let runs = self;
        let Some(run) = runs.run(lead)? else {
            return Ok(None);
        };
        let named = run.team.member(agent.trim());
        let agent = match named.map(|member| member.agent.clone()) {
            Some(agent) => agent,
            None => runs
                .joined_as(lead, token, agent.trim(), session)?
                .ok_or_else(|| {
                    format!("{} is not one of {}'s agents.", agent.trim(), run.team.name)
                })?,
        };
        let brief: String = brief.chars().take(BRIEF_MOST).collect();
        let session = session.map(str::trim).filter(|id| !id.is_empty());
        let (base, apart) = runs.begins_at(&run, folder)?;
        let apart = apart
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| e.to_string())?;
        let shallow = git::open(folder)
            .ok()
            .map(|repo| default_branch::cut_off(&repo));
        if let Some(session) = session {
            runs.went_on(token, session)?;
        }
        runs.conn
            .execute(
                "INSERT INTO members (token, lead, agent, session, reads_only, brief, folder, base, shallow, apart)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT (token) DO UPDATE SET session = COALESCE(?4, session)",
                params![
                    token,
                    lead,
                    agent,
                    session,
                    reads_only,
                    brief,
                    folder.to_string_lossy(),
                    base,
                    shallow,
                    apart
                ],
            )
            .map_err(failed)?;
        let member = runs
            .member(token)?
            .ok_or_else(|| "The member could not be recorded.".to_string())?;
        Ok(Some(member))
    }
}

/// What a session started for another says of it: the token of the
/// session that asked for it, the agent it is and the brief it was given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Joining {
    pub by: String,
    pub agent: String,
    #[serde(default)]
    pub brief: String,
}

/// Records a session as a member of the run the session that asked for it
/// is in, as its lead or a member, so a member's own start is in its
/// lead's run as well. None, and nothing kept, when that session is in no
/// run. The run is found and the member recorded in one write, so a run
/// that ends as the start lands leaves the session in no run.
pub fn join_from(
    home: &Path,
    joining: &Joining,
    token: &str,
    folder: &Path,
    session: Option<&str>,
    reads_only: bool,
) -> Result<Option<Member>, String> {
    let by = joining.by.trim();
    if by.is_empty() {
        return Ok(None);
    }
    let Some(runs) = Runs::existing(home)? else {
        return Ok(None);
    };
    let token = token.trim();
    runs.at_once(|runs| {
        let Some(lead) = runs.lead_of(by)? else {
            return Ok(None);
        };
        if token.is_empty() {
            return Err("A session in a team's run needs its token.".into());
        }
        runs.record(
            &lead,
            token,
            &joining.agent,
            folder,
            session,
            reads_only,
            &joining.brief,
        )
    })
}

/// Why a start the caller asks for is refused for leaving its run: a
/// session in a team's run starts only the agents its team has now, as
/// [`refresh`] takes them, and resumes only the run's members, so every
/// session it starts is in the run and held as the run is. `agent` and
/// `resumed` are what the start names. None for a caller in no run, for a
/// start the run takes, and while agents are switched off.
#[cfg(test)]
pub(crate) fn test_start_outside(
    home: &Path,
    caller: &str,
    agent: Option<&str>,
    resumed: Option<&str>,
) -> Result<Option<String>, String> {
    start_outside(
        crate::adapter::test_registry(),
        home,
        caller,
        agent,
        resumed,
    )
}

pub fn start_outside(
    registry: &crate::adapter::Registry,
    home: &Path,
    caller: &str,
    agent: Option<&str>,
    resumed: Option<&str>,
) -> Result<Option<String>, String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(None);
    };
    if paused(registry, home) {
        return Ok(None);
    }
    let Some(lead) = runs.lead_of(caller)? else {
        return Ok(None);
    };
    refresh(registry, home, caller)?;
    let Some(run) = runs.run(&lead)? else {
        return Ok(None);
    };
    drop(runs);
    if let Some(resumed) = resumed.map(str::trim).filter(|id| !id.is_empty()) {
        return Ok(member_by_session(home, caller, resumed)?
            .is_none()
            .then(|| format!("This session is in {}'s run, which resumes only the sessions in it; {resumed} is not one of them.", run.team.name)));
    }
    let agents = || {
        run.team
            .members
            .iter()
            .map(|member| member.agent.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    Ok(
        match agent.map(str::trim).filter(|agent| !agent.is_empty()) {
            Some(agent) if run.team.member(agent).is_some() => None,
            Some(agent) => Some(match team_gone(registry, home, &run.team) {
                Some(gone) => format!(
                    "{agent} is not one of the agents this run may start. {gone} Name one of those: {}.",
                    agents()
                ),
                None => format!(
            "{agent} is not one of {}'s agents; this session is in that team's run, which starts only the agents the team has now: {}. Once the user adds {agent} to the team in the settings, this run can start it.",
            run.team.name,
            agents()
        ),
            }),
            None => Some(format!(
                "This session is in {}'s run, which starts only its agents: name one of {}.",
                run.team.name,
                agents()
            )),
        },
    )
}

/// The paths a plan names, each as written in the folder, without a
/// leading `./`, once, in order.
fn plan_paths(paths: &[String]) -> Result<Vec<String>, String> {
    if paths.len() > PATHS_MOST {
        return Err(format!(
            "The plan names {} paths; keep it to {PATHS_MOST} at most.",
            paths.len()
        ));
    }
    let mut kept: Vec<String> = Vec::new();
    for path in paths {
        let path = path.trim();
        let path = path
            .strip_prefix("./")
            .unwrap_or(path)
            .trim_end_matches('/');
        if path.is_empty() {
            continue;
        }
        too_long("path", path, PATH_MOST)?;
        if !kept.iter().any(|seen| seen == path) {
            kept.push(path.to_string());
        }
    }
    kept.sort();
    Ok(kept)
}

/// Keeps a new version of the lead's plan, with the paths it touches.
pub fn plan(home: &Path, lead: &str, text: &str, paths: &[String]) -> Result<Plan, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("The plan is empty.".into());
    }
    too_long("plan", text, PLAN_MOST)?;
    let paths = plan_paths(paths)?;
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    bytes.extend(paths.join("\n").as_bytes());
    let hash = hash(&bytes)?;
    let runs = Runs::existing(home)?.ok_or(ONLY_THE_LEAD)?;
    runs.at_once(|runs| {
        runs.run(lead)?.ok_or(ONLY_THE_LEAD)?;
        let version = runs.latest_plan(lead)?.map_or(1, |plan| plan.version + 1);
        let plan = Plan {
            version,
            text: text.to_string(),
            paths,
            hash,
            at: now(),
        };
        runs.conn
            .execute(
                "INSERT INTO plans (lead, version, text, paths, hash, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    lead,
                    plan.version,
                    plan.text,
                    serde_json::to_string(&plan.paths).unwrap_or_default(),
                    plan.hash,
                    plan.at
                ],
            )
            .map_err(failed)?;
        runs.take_back(lead)?;
        Ok(plan)
    })
}

/// What a session that is not a run's lead is told when it writes a plan,
/// adds a gate, keeps an approval or records the hand-over.
pub const ONLY_THE_LEAD: &str =
    "Only the lead of a team's run writes its plan, adds its gates, keeps an approval and records the hand-over, and this session leads none.";

/// Adds a gate to the lead's run: `who`, one of its team's agents,
/// approves the plan or the change, when the work touches `touches` if
/// given. A gate is never removed; one the run has already is refused.
#[cfg(test)]
pub(crate) fn test_gate_add(
    home: &Path,
    lead: &str,
    who: &str,
    when: When,
    touches: Option<Vec<String>>,
) -> Result<RunGate, String> {
    gate_add(
        &crate::adapter::Registry::default(),
        home,
        lead,
        who,
        when,
        touches,
    )
}

pub fn gate_add(
    registry: &crate::adapter::Registry,
    home: &Path,
    lead: &str,
    who: &str,
    when: When,
    touches: Option<Vec<String>>,
) -> Result<RunGate, String> {
    refresh(registry, home, lead)?;
    let runs = Runs::existing(home)?.ok_or(ONLY_THE_LEAD)?;
    runs.at_once(|runs| {
        let run = runs.run(lead)?.ok_or(ONLY_THE_LEAD)?;
        let gates = runs.gates(lead)?;
        if gates.len() >= MOST_GATES {
            return Err(format!(
                "The run has {MOST_GATES} gates, the most it may have."
            ));
        }
        let touches = touches.filter(|globs| !globs.is_empty());
        let gate = Gate {
            who: who.trim().to_string(),
            when,
            touches,
            rounds: None,
            later: Default::default(),
        };
        // Checked as the team would be with every gate the run has that an
        // agent of the team approves.
        let mut whole = run.team.clone();
        whole.gates = gates
            .iter()
            .map(|gate| Gate {
                who: gate.who.clone(),
                when: gate.when,
                touches: gate.touches.clone(),
                rounds: None,
                later: Default::default(),
            })
            .collect();
        // What the run began with may name agents the team no longer has.
        // They are left out, so only the gate being added must name one it
        // has, and only the agents it has count towards the most it may.
        let has = |agent: &String| run.team.member(agent.trim()).is_some();
        whole.plan = whole.plan.filter(has);
        whole.build = whole.build.filter(has);
        whole.gates.retain(|gate| has(&gate.who));
        whole.gates.push(gate.clone());
        team::check_team(registry, &whole)?;
        let who = run
            .team
            .member(&gate.who)
            .map(|member| member.agent.clone())
            .unwrap_or(gate.who.clone());
        let gate = Gate { who, ..gate };
        let id = gates.len() as i64 + 1;
        let rounds = run.team.rounds();
        runs.insert_gate(lead, id, &gate, rounds, true)?;
        Ok(RunGate {
            id,
            who: gate.who,
            when,
            touches: gate.touches,
            rounds,
            added: true,
        })
    })
}

/// The user's waiver of one of the run's gates, with why. It covers what
/// the gate judges as the run stands now: the plan, or the change in each
/// place a gate on the change is judged in. It is refused when `seen`
/// names no folder, as a window that says nothing of what it showed sends
/// it; when what the gate judges is not what `seen` says the user was
/// shown: the plan, or in each of those places, the change, a rebase that
/// keeps its lines keeping it; and for a gate on the change, while the
/// change in one of those places cannot be read, as the waiver could not
/// name it. Waiving a gate again replaces its waiver. It is recorded with
/// the run and the gate it was given in.
pub fn waive(
    home: &Path,
    lead: &str,
    gate: i64,
    reason: &str,
    seen: &Seen,
) -> Result<Waiver, String> {
    decide(home, lead, |runs, state| {
        waive_in(runs, state, gate, reason, seen)
    })
}

/// Resolve remote branches before taking the write lock. Read the work
/// and the decision and record its result under the same lock.
pub(crate) fn decide<T>(
    home: &Path,
    lead: &str,
    change: impl FnOnce(&Runs, &State) -> Result<T, String>,
) -> Result<T, String> {
    let runs = Runs::existing(home)?.ok_or("That lead has no run.")?;
    let landed = runs.landed(lead, Patience::Answer)?;
    runs.at_once(|runs| {
        let state = state_in(runs, lead, landed)?.ok_or("That lead has no run.")?;
        change(runs, &state)
    })
}

pub(crate) fn waive_in(
    runs: &Runs,
    now_state: &State,
    gate: i64,
    reason: &str,
    seen: &Seen,
) -> Result<Waiver, String> {
    let lead = &now_state.run.lead;
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("A waiver says why.".into());
    }
    too_long("reason", reason, REASON_MOST)?;
    if seen.changes.is_empty() {
        return Err(NOT_SHOWN.into());
    }
    now_state.check_round(gate, seen)?;
    let when = now_state
        .gates
        .iter()
        .find(|known| known.gate.id == gate)
        .ok_or("The run has no such approval.")?
        .gate
        .when;
    let carried = now_state
        .gates
        .iter()
        .find(|known| known.gate.id == gate)
        .map(|known| known.carried.clone())
        .unwrap_or_default();
    let covers: Vec<Covered> = match when {
        When::Plan => {
            let plan = now_state.plan.as_ref().map(|plan| plan.hash.clone());
            if seen.plan != plan {
                return Err(WORK_CHANGED.into());
            }
            vec![Covered {
                folder: None,
                on: plan,
                base: None,
                tips: git::BranchTips::new(),
                by: None,
            }]
        }
        When::Change => {
            let mut covers = Vec::new();
            for place in now_state.judged() {
                let change = place.change.clone().map_err(|_| {
                    format!(
                        "The change in {} cannot be read, so the approval is not waived: a waiver covers only a change it can name. Waive it again once the change there can be read.",
                        place.folder.display()
                    )
                })?;
                let shown = seen.changes.iter().any(|one| {
                    same(&one.folder, &place.folder)
                        && one
                            .change
                            .as_deref()
                            .is_some_and(|on| place.holds(on, one.base.as_deref()))
                });
                if !shown {
                    return Err(WORK_CHANGED.into());
                }
                covers.push(Covered {
                    folder: Some(place.folder.clone()),
                    on: Some(change),
                    base: place.base.clone(),
                    tips: git::BranchTips::new(),
                    by: None,
                });
            }
            if let Some(first) = covers.first_mut() {
                first.tips = git::waiver_tips(
                    now_state.places.iter().map(|p| p.folder.as_path()),
                    now_state
                        .members
                        .iter()
                        .filter(|m| !m.reads_only)
                        .filter_map(|m| m.apart.as_ref())
                        .filter(|apart| !apart.repository.is_empty())
                        .map(|apart| Path::new(&apart.repository)),
                );
            }
            covers
        }
    };
    // A window without round ids may repeat a request. A standing
    // waiver already covers these lines and keeps its original author.
    if let Some(previous) = now_state
        .gates
        .iter()
        .find(|g| g.gate.id == gate && g.standing == Standing::Waived)
        .and_then(|g| g.waiver.clone())
    {
        return Ok(previous);
    }
    let by = Some(DecisionBy::current());
    let mut covers = covers;
    if let Some(first) = covers.first_mut() {
        first.by.clone_from(&by);
    }
    let waiver = Waiver {
        by,
        gate,
        reason: reason.to_string(),
        at: now(),
        covers,
    };
    let covers = serde_json::to_string(&waiver.covers).map_err(|e| e.to_string())?;
    runs.conn
        .execute(
            "INSERT INTO waived (lead, gate, reason, at, covers, run_at, who, time, touches)
                 SELECT ?1, ?2, ?3, ?4, ?5, r.at, g.who, g.time, g.touches
                 FROM runs r JOIN gates g ON g.lead = r.lead AND g.id = ?2
                 WHERE r.lead = ?1
                 ON CONFLICT (lead, gate) DO UPDATE SET reason = excluded.reason,
                     at = excluded.at, covers = excluded.covers, run_at = excluded.run_at,
                     who = excluded.who, time = excluded.time, touches = excluded.touches",
            params![lead, gate, waiver.reason, waiver.at, covers],
        )
        .map_err(failed)?;
    for covered in &waiver.covers {
        runs.record_pass(
            lead,
            gate,
            covered.folder.as_deref(),
            None,
            Some(waiver.at),
            &carried,
        )?;
    }
    Ok(waiver)
}

/// Why another round is refused when the run moved on from what the user
/// was shown.
pub const ROUND_WORK_CHANGED: &str = "The work changed since the approvals were read, so no round is allowed. Look at the approval again, and allow the round again if it still should go ahead.";

/// Why another round is refused when the window says nothing of what it
/// showed.
pub const ROUND_NOT_SHOWN: &str = "The window did not say what it showed of the run, so no round is allowed. Update Chord, look at the approvals again and allow the round again.";

/// The user's allowance of another round of one of the run's gates that
/// waits for them: on the plan, or in every place a gate on the change
/// waits for them in, one allowance each, recording what the gate judges
/// there. Refused when `seen` names no folder, as a window that says
/// nothing of what it showed sends it; when the plan, or the change in a
/// place the gate is judged in, is not what `seen` says the user was
/// shown, a rebase that keeps its lines keeping it; when the gate stands
/// waived; and where it does not wait for the user. Each is recorded with
/// the run and the gate it was given in.
pub fn allow_round(
    home: &Path,
    lead: &str,
    gate: i64,
    seen: &Seen,
) -> Result<Vec<Allowance>, String> {
    if seen.changes.is_empty() {
        return Err(ROUND_NOT_SHOWN.into());
    }
    decide(home, lead, |runs, state| allow_in(runs, state, gate, seen))
}

pub(crate) fn allow_in(
    runs: &Runs,
    state: &State,
    gate: i64,
    seen: &Seen,
) -> Result<Vec<Allowance>, String> {
    let lead = &state.run.lead;
    state.check_round(gate, seen)?;
    let given = to_allow(state, gate, seen)?;
    let at = now();
    let grant: i64 = runs
        .conn
        .query_row(
            "SELECT COALESCE(MAX(grant_of), 0) + 1 FROM allowed_rounds WHERE lead = ?1",
            params![lead],
            |row| row.get(0),
        )
        .map_err(failed)?;
    let mut allowed = Vec::new();
    let by = DecisionBy::current();
    for mut covered in given {
        covered.by = Some(by.clone());
        let covers = serde_json::to_string(&covered).map_err(|e| e.to_string())?;
        let folder = covered
            .folder
            .as_ref()
            .map(|folder| folder.to_string_lossy().into_owned());
        runs.conn
                .execute(
                    "INSERT INTO allowed_rounds (lead, gate, folder, covers, at, grant_of, run_at, who, time, touches)
                     SELECT ?1, ?2, ?3, ?4, ?5, ?6, r.at, g.who, g.time, g.touches
                     FROM runs r JOIN gates g ON g.lead = r.lead AND g.id = ?2
                     WHERE r.lead = ?1",
                    params![lead, gate, folder, covers, at, grant],
                )
                .map_err(failed)?;
        allowed.push(Allowance {
            by: covered.by.clone(),
            answered: false,
            id: runs.conn.last_insert_rowid(),
            gate,
            folder: covered.folder.clone(),
            at,
            grant,
            covers: Some(covered),
        });
    }
    Ok(allowed)
}

/// What one allowance of another round of `gate` covers, by the run as it
/// stands: the plan, or each place the gate waits for the user in; see
/// [`allow_round`] for when it is refused.
fn to_allow(now_state: &State, gate: i64, seen: &Seen) -> Result<Vec<Covered>, String> {
    let held = now_state
        .gates
        .iter()
        .find(|known| known.gate.id == gate)
        .ok_or("The run has no such approval.")?;
    let who = &held.gate.who;
    if held.standing == Standing::Waived {
        return Err(format!(
            "The user waived {who}'s approval, so it needs no other round."
        ));
    }
    let not_waiting = || {
        format!(
            "{who}'s approval does not wait for the user, so it needs no other round: {}.",
            held.reason.replacen(
                &format!("the user waived {who}'s gate for"),
                &format!("the user waived {who}'s approval for"),
                1
            )
        )
    };
    match held.gate.when {
        When::Plan => {
            if !held.at_limit {
                return Err(not_waiting());
            }
            let plan = now_state.plan.as_ref().map(|plan| plan.hash.clone());
            if seen.plan != plan {
                return Err(ROUND_WORK_CHANGED.into());
            }
            Ok(vec![Covered {
                folder: None,
                on: plan,
                base: None,
                tips: git::BranchTips::new(),
                by: None,
            }])
        }
        When::Change => {
            for place in now_state.judged() {
                let Ok(change) = &place.change else {
                    continue;
                };
                let shown = seen.changes.iter().any(|one| {
                    same(&one.folder, &place.folder)
                        && one
                            .change
                            .as_deref()
                            .is_some_and(|on| on == change || place.holds(on, one.base.as_deref()))
                });
                if !shown {
                    return Err(ROUND_WORK_CHANGED.into());
                }
            }
            let waiting: Vec<Covered> = held
                .folders
                .iter()
                .filter(|folder| folder.at_limit)
                .filter_map(|folder| {
                    let place = now_state
                        .places
                        .iter()
                        .find(|place| same(&place.folder, &folder.folder))?;
                    Some(Covered {
                        folder: Some(place.folder.clone()),
                        on: place.change.clone().ok(),
                        base: place.base.clone(),
                        tips: git::BranchTips::new(),
                        by: None,
                    })
                })
                .collect();
            if waiting.is_empty() {
                return Err(not_waiting());
            }
            Ok(waiting)
        }
    }
}

/// Whether a waiver covers what a gate judges now: the plan it was given
/// for, or in each place a gate on the change is judged in, the change it
/// was given for there, a rebase that keeps its lines keeping it as it
/// keeps an approval. A place whose change it does not name is not
/// covered. A place it was given for that is no longer judged leaves it
/// standing.
fn covers(covered: &[Covered], when: When, plan: Option<&Plan>, judged: &[&Place]) -> bool {
    match when {
        When::Plan => covered.iter().any(|covered| {
            covered.folder.is_none() && covered.on.as_deref() == plan.map(|plan| plan.hash.as_str())
        }),
        When::Change => judged.iter().all(|place| {
            covered.iter().any(|covered| {
                covered
                    .folder
                    .as_deref()
                    .is_some_and(|folder| same(folder, &place.folder))
                    && covered
                        .on
                        .as_deref()
                        .is_some_and(|on| place.holds(on, covered.base.as_deref()))
            })
        }),
    }
}

/// The lead's keep of an approval on gate `gate` that went out of date,
/// with why the change since needs no second look. It is kept for the
/// change `read` the lead read, by its hash or its tree, in the folder
/// named, or in the one place the approval is out of date in when none is
/// named, and passes the gate there while that is the change. An approval
/// is kept once. Refused when the change there is no longer `read`, for a
/// gate on the plan, one the user waived, one that waits for the user, a
/// place whose last verdict asked for changes or that was never approved,
/// and while agents are switched off.
#[cfg(test)]
pub(crate) fn test_keep(
    home: &Path,
    lead: &str,
    gate: i64,
    folder: Option<&Path>,
    read: &str,
    reason: &str,
) -> Result<Keep, String> {
    keep(
        crate::adapter::test_registry(),
        home,
        lead,
        gate,
        folder,
        read,
        reason,
    )
}

pub fn keep(
    registry: &crate::adapter::Registry,
    home: &Path,
    lead: &str,
    gate: i64,
    folder: Option<&Path>,
    read: &str,
    reason: &str,
) -> Result<Keep, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("Keeping an approval says why the change since needs no second look.".into());
    }
    too_long("reason", reason, REASON_MOST)?;
    if paused(registry, home) {
        return Err(
            "Agents and teams are switched off in the settings, so no gate holds and no approval is kept."
                .into(),
        );
    }
    let now_state = state(home, lead)?.ok_or(ONLY_THE_LEAD)?;
    let held = now_state
        .gates
        .iter()
        .find(|known| known.gate.id == gate)
        .ok_or_else(|| format!("The run has no gate {gate}."))?;
    let who = &held.gate.who;
    if held.gate.when == When::Plan {
        return Err(format!(
            "{who}'s gate is on the plan, and only an approval of the change is kept: a plan is read again whenever it changes."
        ));
    }
    if held.standing == Standing::Waived {
        return Err(format!(
            "The user waived {who}'s gate, so there is nothing to keep."
        ));
    }
    if held.at_limit {
        return Err(format!(
            "{who}'s gate {}, so the lead keeps none of it.",
            at_its_limit(held, None)
        ));
    }
    let list = |places: &[&FolderStanding]| {
        places
            .iter()
            .map(|place| place.folder.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let place = match folder {
        Some(folder) => {
            let place = held
                .folders
                .iter()
                .find(|place| same(&place.folder, folder))
                .ok_or_else(|| {
                    format!(
                        "{} is not a folder {who}'s gate is judged in; those are {}.",
                        folder.display(),
                        list(&held.folders.iter().collect::<Vec<_>>())
                    )
                })?;
            if place.standing != Standing::OutOfDate {
                return Err(not_kept(place.standing, &place.reason));
            }
            place
        }
        None => {
            let out_of_date: Vec<&FolderStanding> = held
                .folders
                .iter()
                .filter(|place| place.standing == Standing::OutOfDate)
                .collect();
            match out_of_date.as_slice() {
                [one] => *one,
                [] => return Err(not_kept(held.standing, &held.reason)),
                several => {
                    return Err(format!(
                        "{who}'s approval is out of date in more than one folder, so keeping it names the folder: {}.",
                        list(several)
                    ))
                }
            }
        }
    };
    if place.at_limit {
        return Err(format!(
            "{who}'s gate {}, so the lead keeps none of it.",
            at_its_limit(held, Some(&place.folder))
        ));
    }
    let at = now_state
        .places
        .iter()
        .find(|known| same(&known.folder, &place.folder))
        .ok_or_else(|| {
            format!(
                "{} is not a folder the run's work is in.",
                place.folder.display()
            )
        })?;
    let on = at
        .change
        .clone()
        .map_err(|e| format!("The change in {} cannot be read: {e}", at.folder.display()))?;
    let runs = Runs::existing(home)?.ok_or(ONLY_THE_LEAD)?;
    let approval = runs
        .verdicts(lead)?
        .into_iter()
        .rev()
        .find(|given| {
            given.gate == gate
                && given
                    .folder
                    .as_deref()
                    .is_some_and(|given| same(given, &place.folder))
        })
        .filter(|given| given.approved)
        .ok_or_else(|| {
            format!(
                "{who} has given no approval of the change in {}, so there is nothing to keep.",
                place.folder.display()
            )
        })?;
    runs.at_once(|runs| {
        runs.run(lead)?.ok_or(ONLY_THE_LEAD)?;
        let before: i64 = runs
            .conn
            .query_row(
                "SELECT COUNT(*) FROM keeps WHERE lead = ?1 AND verdict = ?2",
                params![lead, approval.id],
                |row| row.get(0),
            )
            .map_err(failed)?;
        if before > 0 {
            return Err(KEPT_ONCE.into());
        }
        let read = read.trim();
        if on != read && at.tree.as_deref() != Ok(read) {
            return Err(format!(
                "The change in {} is not the one read: it is {on} now, not {read}. Read it again with the gates tool and keep the approval for it.",
                at.folder.display()
            ));
        }
        let mut kept = Keep {
            id: 0,
            gate,
            verdict: approval.id,
            token: lead.to_string(),
            folder: at.folder.clone(),
            on,
            base: at.base.clone(),
            reason: reason.to_string(),
            at: now(),
        };
        runs.conn
            .execute(
                "INSERT INTO keeps (lead, gate, verdict, token, folder, seen, base, reason, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    lead,
                    gate,
                    kept.verdict,
                    kept.token,
                    kept.folder.to_string_lossy(),
                    kept.on,
                    kept.base,
                    kept.reason,
                    kept.at
                ],
            )
            .map_err(failed)?;
        kept.id = runs.conn.last_insert_rowid();
        Ok(kept)
    })
}

/// Records that the lead hands the work over, with `line`, what it hands
/// over: for the plan and the change in each place a gate on the change
/// is judged in as they are now, in place of a hand-over before. Refused
/// while a gate is open, while a change it would record cannot be read,
/// and while agents are switched off.
#[cfg(test)]
pub(crate) fn test_hand_over(home: &Path, lead: &str, line: &str) -> Result<HandOver, String> {
    hand_over(crate::adapter::test_registry(), home, lead, line)
}

pub fn hand_over(
    registry: &crate::adapter::Registry,
    home: &Path,
    lead: &str,
    line: &str,
) -> Result<HandOver, String> {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err("A hand-over says in one line what is handed over.".into());
    }
    too_long("line", &line, HAND_OVER_MOST)?;
    if paused(registry, home) {
        return Err(
            "Agents and teams are switched off in the settings, so no run records a hand-over."
                .into(),
        );
    }
    let runs = Runs::existing(home)?.ok_or(ONLY_THE_LEAD)?;
    let landed = runs.landed(lead, Patience::Answer)?;
    runs.at_once(|runs| {
        let now_state = state_in(runs, lead, landed)?.ok_or(ONLY_THE_LEAD)?;
        if let Some(held) = now_state.handing_over_held() {
            return Err(format!(
                "{held} The gates tool says what each gate waits on; record the hand-over once every gate passes."
            ));
        }
        let mut covers = vec![Covered {
            folder: None,
            on: now_state.plan.as_ref().map(|plan| plan.hash.clone()),
            base: None,
            tips: git::BranchTips::new(), by: None,
        }];
        for place in now_state.judged() {
            let change = place.change.clone().map_err(|_| {
                format!(
                    "The change in {} cannot be read, so the hand-over is not recorded. Record it again once the change there can be read.",
                    place.folder.display()
                )
            })?;
            covers.push(Covered {
                folder: Some(place.folder.clone()),
                on: Some(change),
                base: place.base.clone(),
                tips: git::BranchTips::new(), by: None,
            });
        }
        let handed = HandOver {
            line,
            at: now(),
            covers,
        };
        let covers = serde_json::to_string(&handed.covers).map_err(|e| e.to_string())?;
        runs.conn
            .execute(
                "INSERT INTO handed_over (lead, line, covers, run_at, at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (lead) DO UPDATE SET line = excluded.line,
                     covers = excluded.covers, run_at = excluded.run_at, at = excluded.at",
                params![lead, handed.line, covers, now_state.run.at, handed.at],
            )
            .map_err(failed)?;
        Ok(handed)
    })
}

/// Takes back the hand-over of the run `caller` is in when it sends more
/// work to the member `session` names, or starts it again, and that
/// member changes files. True when a hand-over was taken back.
pub fn sent_work(home: &Path, caller: &str, session: &str) -> Result<bool, String> {
    let Some(member) = member_by_session(home, caller, session)? else {
        return Ok(false);
    };
    if member.reads_only {
        return Ok(false);
    }
    let Some(runs) = Runs::existing(home)? else {
        return Ok(false);
    };
    runs.at_once(|runs| runs.take_back(&member.lead))
}

/// Takes back the hand-over of the run `caller` is in when it starts a
/// new session of an agent that changes files. True when a hand-over was
/// taken back.
pub fn started_work(home: &Path, caller: &str) -> Result<bool, String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(false);
    };
    let Some(lead) = runs.lead_of(caller)? else {
        return Ok(false);
    };
    runs.at_once(|runs| runs.take_back(&lead))
}

/// What a gate that waits for the user did, on the plan or the change, or
/// with a folder on the change there, named where the gate is judged in
/// more than one.
fn at_its_limit(gate: &GateState, folder: Option<&Path>) -> String {
    match folder.filter(|_| gate.folders.len() > 1) {
        Some(folder) => format!(
            "asked for changes to the change in {} as many times as its rounds and waits for the user there",
            folder.display()
        ),
        None => "asked for changes as many times as its rounds and waits for the user".into(),
    }
}

/// Why an approval kept once is not kept again: one review stands in for
/// one round of small changes, not for a series of them.
pub const KEPT_ONCE: &str = "This approval was kept once already; ask the gate's agent again.";

/// Why a gate, or a place it is judged in, that stands as `standing` for
/// `reason` is not kept: only an approval that is out of date is.
fn not_kept(standing: Standing, reason: &str) -> String {
    match standing {
        Standing::Approved => format!(
            "{}, and that approval stands, so there is nothing to keep.",
            capitalised(reason)
        ),
        Standing::Kept => "The approval is kept already, for the change as it is now.".into(),
        Standing::NotNeeded | Standing::Waived => {
            format!("{}, so there is nothing to keep.", capitalised(reason))
        }
        Standing::Waiting | Standing::OutOfDate => {
            format!("Only an approval that is out of date is kept, and {reason}.")
        }
    }
}

/// The run of the session a token names, as its lead or a member.
pub fn state_of(home: &Path, token: &str) -> Result<Option<State>, String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(None);
    };
    match runs.lead_of(token)? {
        Some(lead) => state(home, &lead),
        None => Ok(None),
    }
}

/// [`state_of`], waiting as [`state_at_once`] does.
pub fn state_of_at_once(home: &Path, token: &str) -> Result<Option<State>, String> {
    match lead_of(home, token)? {
        Some(lead) => state_at_once(home, &lead),
        None => Ok(None),
    }
}

/// The role that determines which run tools a session can use.
pub(crate) enum ToolRole {
    Lead,
    Member { approves: bool },
}

/// Reads the session's role from the store's rows alone. Returns None
/// unless the session leads or belongs to a run that has not ended.
pub(crate) fn tool_role(home: &Path, token: &str) -> Result<Option<ToolRole>, String> {
    let file = folder(home).join(FILE);
    if !file.is_file() {
        return Ok(None);
    }
    let conn = RUNS.open_read_only(&file)?;
    conn.query_row(
        "SELECT r.lead = ?1 AS is_lead,
                EXISTS (SELECT 1 FROM gates WHERE lead = r.lead AND who = m.agent COLLATE NOCASE)
         FROM runs r LEFT JOIN members m ON m.lead = r.lead AND m.token = ?1
         WHERE r.lead IN (?1, (SELECT lead FROM members WHERE token = ?1))
           AND r.lead NOT IN (SELECT lead FROM ended)
         ORDER BY is_lead DESC LIMIT 1",
        params![token],
        |row| {
            Ok(if row.get(0)? {
                ToolRole::Lead
            } else {
                ToolRole::Member {
                    approves: row.get(1)?,
                }
            })
        },
    )
    .optional()
    .map_err(failed)
}

/// The lead of the run the session a token names is in, as its lead or a
/// member, or none.
pub fn lead_of(home: &Path, token: &str) -> Result<Option<String>, String> {
    match Runs::existing(home)? {
        Some(runs) => runs.lead_of(token),
        None => Ok(None),
    }
}

/// Whether the session a token names is in a run that holds, as its lead
/// or a member, while agents are switched on. A store that cannot be read
/// says it is, so that nothing the run would hold is left unheld.
pub fn in_run(registry: &crate::adapter::Registry, home: &Path, token: &str) -> bool {
    !paused(registry, home) && lead_of(home, token).map_or(true, |lead| lead.is_some())
}

/// A run as the window reads it: how it stands, with the lines it shows
/// for it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub approvals: std::collections::BTreeMap<i64, String>,
    #[serde(flatten)]
    pub state: State,
    /// The run in one line. See [`State::line`].
    pub line: String,
    pub building_held: Option<String>,
    pub handing_over_held: Option<String>,
    pub uncommitted_held: Option<String>,
    pub waits_for_the_user: bool,
    /// How long the user's reason for a waiver may be, in characters.
    pub reason_most: usize,
    /// The run holds its lead to reading only, so that cannot be turned
    /// off in the lead's session until the run ends.
    pub lead_reads_only: bool,
}

impl From<State> for View {
    fn from(state: State) -> View {
        View {
            approvals: state
                .gates
                .iter()
                .map(|g| (g.gate.id, state.round_id(g)))
                .collect(),
            line: state.line(),
            building_held: state.building_held(),
            handing_over_held: state.handing_over_held(),
            uncommitted_held: state.uncommitted_held(),
            waits_for_the_user: state.waits_for_the_user(),
            reason_most: REASON_MOST,
            lead_reads_only: false,
            state,
        }
    }
}

/// The run of a lead as it stands now, or none where it has none.
pub fn state(home: &Path, lead: &str) -> Result<Option<State>, String> {
    state_by(home, lead, Patience::Answer)
}

/// [`state`] for what holds an agent up until it returns, so it waits only
/// a moment on the remote the run follows.
pub fn state_at_once(home: &Path, lead: &str) -> Result<Option<State>, String> {
    state_by(home, lead, Patience::Hook)
}

fn state_by(home: &Path, lead: &str, patience: Patience) -> Result<Option<State>, String> {
    match Runs::existing(home)? {
        Some(runs) => {
            let known = runs.landed(lead, patience)?;
            let of = (home.to_path_buf(), lead.to_string());
            READINGS.read(of, known.clone(), || state_in(&runs, lead, known))
        }
        None => Ok(None),
    }
}

/// The readings of runs under way, by their home and lead. Reading one
/// hashes every folder it has, so it is read once at a time, and those who
/// ask meanwhile share the reading after, which began once they had asked:
/// nobody is answered with the work as it was before. Each waits on the
/// remotes by its own patience first, and shares only a reading that went
/// by the same answers.
type Readings = OneAtATime<(PathBuf, String), Known, Result<Option<State>, String>>;
static READINGS: Readings = OneAtATime::new();

/// [`state`] read through `runs`, within a write the caller may hold, with
/// what is known of its default branches, read before that write.
fn state_in(runs: &Runs, lead: &str, known: Known) -> Result<Option<State>, String> {
    let Some(run) = runs.run(lead)? else {
        return Ok(None);
    };
    let plan = runs.latest_plan(lead)?;
    let verdicts = runs.verdicts(lead)?;
    let waivers = runs.waivers(lead)?;
    let keeps = runs.keeps(lead)?;
    let allowances = runs.allowances(lead)?;
    let passes = runs.passes(lead)?;
    let members = runs.members(lead)?;
    let handed = runs.hand_over(lead, run.at)?;
    let (folders, gone) = work_folders(&run, &members);
    let from = git::prefix(&run.folder).unwrap_or_default();
    let places: Vec<Place> = folders
        .iter()
        .map(|(folder, member)| {
            let initial = checkout_root(folder).and_then(|root| run.checkouts.get(&root)?.as_ref());
            let Some(member) = member else {
                let tip = known.lead.tip.as_deref();
                return Place::read(folder, &from, run.base.as_deref(), tip, None, initial);
            };
            let mut place = match known.apart.get(&member.token) {
                Some((base, landed)) => {
                    let tip = landed.tip.as_deref();
                    let mut place = Place::read(folder, &from, base.as_deref(), tip, None, initial);
                    place.unsure = landed.unsure.clone().or(place.unsure);
                    place
                }
                // One that joined since that was read follows none yet.
                None => {
                    let with_lead = member
                        .apart
                        .as_ref()
                        .is_none_or(|apart| apart.repository.is_empty());
                    let tip = known.lead.tip.as_deref().filter(|_| with_lead);
                    let recorded = run
                        .followed
                        .as_ref()
                        .filter(|_| member.base == run.base)
                        .map(|branch| branch.tip.as_str());
                    let mut place = Place::read(
                        folder,
                        &from,
                        member.base.as_deref(),
                        tip,
                        recorded,
                        initial,
                    );
                    if with_lead && place.changed_any() {
                        let base = place.base.as_deref();
                        place.unsure =
                            default_branch::ahead_of_the_lead(&run, folder, base, &known.lead)
                                .or(place.unsure);
                    }
                    place
                }
            };
            if place.by.is_some() {
                place.unsure = None;
                return place;
            }
            if let Some(apart) = member.apart.as_ref().filter(|_| place.base.is_some()) {
                place.by = if apart.no_remote {
                    Some(CountedBy::Joining)
                } else {
                    apart.named().map(CountedBy::Branch)
                };
            }
            place
        })
        .collect();
    let mut paths: Vec<String> = plan
        .as_ref()
        .map(|plan| plan.paths.clone())
        .unwrap_or_default();
    for place in &places {
        for path in place.changed.iter().flatten() {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
    }
    let gates = runs
        .gates(lead)?
        .into_iter()
        .map(|gate| {
            let mine: Vec<&Verdict> = verdicts.iter().filter(|v| v.gate == gate.id).collect();
            let kept: Vec<&Keep> = keeps.iter().filter(|k| k.gate == gate.id).collect();
            let allowed: Vec<&Allowance> =
                allowances.iter().filter(|a| a.gate == gate.id).collect();
            let waiver = waivers.iter().find(|w| w.gate == gate.id).cloned();
            let recorded: Vec<Pass> = passes
                .iter()
                .filter(|p| p.gate == gate.id)
                .cloned()
                .collect();
            let passed = passes_of(recorded, &mine, &allowed, waiver.as_ref());
            let mut stood = stand(
                gate,
                &mine,
                &kept,
                &allowed,
                &passed,
                waiver,
                plan.as_ref(),
                &places,
            );
            if stood.gate.when == When::Change {
                say_left_out(&mut stood, &places);
            }
            stood
        })
        .collect();
    let mut state = State {
        approval_epoch: runs
            .conn
            .query_row(
                "SELECT COALESCE(approval_epoch, '') FROM runs WHERE lead = ?1",
                [lead],
                |row| row.get(0),
            )
            .map_err(failed)?,
        verdicts,
        attempts: attempts::list_in(runs, &run.lead)?,
        run,
        plan,
        places,
        gone,
        paths,
        gates,
        members,
        handed_over: None,
        landed: known.lead,
    };
    state.handed_over = handed.filter(|handed| state.handed_over_stands(handed));
    Ok(Some(state))
}

/// Has the line of a gate on the change say which folders count from the
/// commit a member joined at, whether the gate is judged there or not:
/// where earlier commits were all there is, nothing is judged there.
fn say_left_out(gate: &mut GateState, places: &[Place]) {
    for place in places {
        let Some(left_out) = place.leaves_out() else {
            continue;
        };
        let there = gate
            .folders
            .iter_mut()
            .filter(|one| same(&one.folder, &place.folder))
            .map(|one| &mut one.reason);
        for reason in there.chain([&mut gate.reason]) {
            reason.push_str("; ");
            reason.push_str(&left_out);
        }
    }
}

/// The folders a run's work is in, the lead's first, each other with the
/// member whose it is, the first to join there, and the folders of members
/// that are gone.
fn work_folders<'a>(
    run: &'a Run,
    members: &'a [Member],
) -> (Vec<(&'a Path, Option<&'a Member>)>, Vec<PathBuf>) {
    let mut folders: Vec<(&Path, Option<&Member>)> = vec![(&run.folder, None)];
    let mut gone: Vec<PathBuf> = Vec::new();
    for member in members.iter().filter(|member| !member.reads_only) {
        if folders
            .iter()
            .any(|(folder, _)| same(folder, &member.folder))
            || gone.contains(&member.folder)
        {
            continue;
        }
        if member.folder.exists() {
            folders.push((&member.folder, Some(member)));
        } else {
            gone.push(member.folder.clone());
        }
    }
    (folders, gone)
}

/// The places a gate on the change is judged in: those something changed
/// in that is not merged, or the lead's folder while there are none, as it
/// stands, merged or not, so a gate on the change never passes on no work.
fn judged_places(places: &[Place]) -> Vec<&Place> {
    let changed: Vec<&Place> = places
        .iter()
        .filter(|place| place.changed_any() && !place.merged)
        .collect();
    if changed.is_empty() {
        places.iter().take(1).collect()
    } else {
        changed
    }
}

/// Where a gate's rounds in a place begin: after the gate's verdicts and
/// the user's allowances up to these ids, which count no more there. Ids
/// grow with each verdict and allowance recorded, so they order a pass
/// against the verdicts and allowances given in its second. A pass this
/// build did not record, an approval or waiver an earlier Chord gave, is
/// placed by its time, which puts a verdict or allowance of its second
/// before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
struct Since {
    verdict: i64,
    allowance: i64,
}

impl Since {
    /// The run's start: every verdict and allowance counts.
    const START: Since = Since {
        verdict: 0,
        allowance: 0,
    };

    /// Whether a verdict was given since.
    fn has_verdict(self, given: &Verdict) -> bool {
        given.id > self.verdict
    }

    /// Whether an allowance was given since.
    fn has_allowance(self, given: &Allowance) -> bool {
        given.id > self.allowance
    }
}

/// A time a gate let the work through, by an approval or the user's
/// waiver, on the plan or in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pass {
    pub gate: i64,
    /// The place it was given in; none on the plan, and for an approval a
    /// verdict that names no folder gave, which is in every place.
    pub folder: Option<PathBuf>,
    /// The approving verdict; none for a waiver.
    pub approval: Option<i64>,
    /// When the user's waiver was given; none for an approval.
    pub waived_at: Option<i64>,
    /// What came before it.
    since: Since,
    /// The folders the gate judged no more whose asks and allowances
    /// counted in the place when it passed; see [`left_folders`].
    pub carried: Vec<PathBuf>,
}

impl Pass {
    /// Whether it was given on the plan, or with a folder, in the place
    /// there.
    fn in_place(&self, folder: Option<&Path>) -> bool {
        folder.is_none_or(|folder| {
            self.folder
                .as_deref()
                .is_none_or(|given| same(given, folder))
        })
    }
}

/// A gate's passes in the order given: those recorded, with an approval
/// or the waiver standing for the gate that none was recorded for placed
/// by its time.
fn passes_of(
    mut recorded: Vec<Pass>,
    verdicts: &[&Verdict],
    allowances: &[&Allowance],
    waiver: Option<&Waiver>,
) -> Vec<Pass> {
    let by_time = |at: i64| Since {
        verdict: verdicts
            .iter()
            .filter(|given| given.at <= at)
            .map(|given| given.id)
            .max()
            .unwrap_or(0),
        allowance: allowances
            .iter()
            .filter(|given| given.at <= at)
            .map(|given| given.id)
            .max()
            .unwrap_or(0),
    };
    for given in verdicts.iter().filter(|given| given.approved) {
        if !recorded.iter().any(|pass| pass.approval == Some(given.id)) {
            recorded.push(Pass {
                gate: given.gate,
                folder: given.folder.clone(),
                approval: Some(given.id),
                waived_at: None,
                since: Since {
                    verdict: given.id,
                    ..by_time(given.at)
                },
                carried: Vec::new(),
            });
        }
    }
    if let Some(waiver) = waiver {
        if !recorded
            .iter()
            .any(|pass| pass.waived_at == Some(waiver.at))
        {
            for covered in &waiver.covers {
                recorded.push(Pass {
                    gate: waiver.gate,
                    folder: covered.folder.clone(),
                    approval: None,
                    waived_at: Some(waiver.at),
                    since: by_time(waiver.at),
                    carried: Vec::new(),
                });
            }
        }
    }
    // A waiver is given while the gate holds, so after an approval with
    // the same verdicts and allowances before it.
    recorded.sort_by_key(|pass| (pass.since, pass.approval.is_none()));
    recorded
}

/// Whether a verdict was given on the plan, or with a folder, in the place
/// there. A verdict that names no folder is in every folder.
fn verdict_in(given: &Verdict, folder: Option<&Path>) -> bool {
    folder.is_none_or(|folder| {
        given
            .folder
            .as_deref()
            .is_none_or(|given| same(given, folder))
    })
}

/// Whether an allowance was given on the plan, or with a folder, in the
/// place there.
fn allowance_in(given: &Allowance, folder: Option<&Path>) -> bool {
    match (folder, given.folder.as_deref()) {
        (None, None) => true,
        (Some(folder), Some(given)) => same(given, folder),
        _ => false,
    }
}

/// Where the gate's rounds on the plan, or with a folder in the place
/// there, begin: after its latest pass there. A pass that still stands,
/// an approval by `stands` and the waiver given at `waived`, ends the
/// rounds that led to it rather than beginning new ones, so they count
/// from the pass before it: the gate is read as it was let through until
/// the work moves on.
fn since(
    passes: &[Pass],
    verdicts: &[&Verdict],
    folder: Option<&Path>,
    stands: impl Fn(&Verdict) -> bool,
    waived: Option<i64>,
) -> Since {
    let mut here: Vec<&Pass> = passes.iter().filter(|pass| pass.in_place(folder)).collect();
    let last_verdict = verdicts
        .iter()
        .rev()
        .find(|given| verdict_in(given, folder));
    let standing = here.last().is_some_and(|pass| match pass.approval {
        None => waived.is_some() && pass.waived_at == waived,
        Some(approval) => last_verdict.is_some_and(|given| given.id == approval && stands(given)),
    });
    if standing {
        here.pop();
    }
    here.last().map_or(Since::START, |pass| pass.since)
}

/// How many of a gate's verdicts asked for changes since `since`: on the
/// plan, or with a folder, those given on the change there.
fn asks_in(verdicts: &[&Verdict], folder: Option<&Path>, since: Since) -> u32 {
    verdicts
        .iter()
        .filter(|given| !given.approved && verdict_in(given, folder) && since.has_verdict(given))
        .count() as u32
}

/// A gate's allowances given since `since` on the plan, or with a folder,
/// in the place there.
fn allowances_in<'a>(
    allowances: &[&'a Allowance],
    folder: Option<&Path>,
    since: Since,
) -> Vec<&'a Allowance> {
    allowances
        .iter()
        .filter(|given| allowance_in(given, folder) && since.has_allowance(given))
        .copied()
        .collect()
}

/// How many rounds the user allowed in a place by the allowances that
/// count there, its own and those carried to it: each grant once, so one
/// click that reached a place by several ways allows it one round.
fn rounds_allowed(counted: &[&Allowance]) -> u32 {
    let mut grants: Vec<i64> = counted.iter().map(|given| given.grant).collect();
    grants.sort_unstable();
    grants.dedup();
    grants.len() as u32
}

/// How many rounds the user allowed by the allowances that count in a
/// place, with when the latest of them was given.
fn allowed_by(counted: &[&Allowance]) -> (u32, Option<i64>) {
    (
        rounds_allowed(counted),
        counted.iter().map(|given| given.at).max(),
    )
}

/// The folders a gate judges no more whose rounds, and the rounds the user
/// allowed there, count in each folder it judges: one that is gone, or
/// where nothing changed any longer, carries them to wherever the work
/// went, unless its last verdict was an approval or its work is merged.
fn left_folders<'a>(
    verdicts: &[&'a Verdict],
    allowances: &[&'a Allowance],
    judged: &[&Place],
    places: &[Place],
) -> Vec<&'a Path> {
    let mut left: Vec<&Path> = Vec::new();
    let named = verdicts
        .iter()
        .filter_map(|given| given.folder.as_deref())
        .chain(
            allowances
                .iter()
                .filter_map(|given| given.folder.as_deref()),
        );
    for folder in named {
        let judged_now = judged.iter().any(|place| same(&place.folder, folder));
        if !judged_now && !left.iter().any(|known| same(known, folder)) {
            left.push(folder);
        }
    }
    left.retain(|folder| {
        let merged = places
            .iter()
            .any(|place| place.merged && same(&place.folder, folder));
        let approved = verdicts
            .iter()
            .rev()
            .find(|given| {
                given
                    .folder
                    .as_deref()
                    .is_some_and(|given| same(given, folder))
            })
            .is_some_and(|last| last.approved);
        !merged && !approved
    });
    left
}

/// How many times a gate asked for changes, and the allowances the user
/// gave, in folders it judges no more, which count in the folder `here`
/// it judges, whose rounds begin at `since_here`; see [`left_folders`].
/// Each counts from the latest pass in its own folder, and from the
/// latest pass here up to `since_here` that counted it, so a pass here
/// given while that folder was judged on its own cuts nothing of it.
#[allow(clippy::too_many_arguments)]
fn left_in<'a>(
    verdicts: &[&Verdict],
    allowances: &[&'a Allowance],
    passes: &[Pass],
    judged: &[&Place],
    places: &[Place],
    here: &Path,
    since_here: Since,
) -> (u32, Vec<&'a Allowance>) {
    left_folders(verdicts, allowances, judged, places)
        .into_iter()
        .fold((0, Vec::new()), |(asks, mut counted), folder| {
            let since_there = since(passes, verdicts, Some(folder), |_| false, None);
            let cut = passes
                .iter()
                .filter(|pass| {
                    pass.in_place(Some(here))
                        && pass.since <= since_here
                        && pass.carried.iter().any(|carried| same(carried, folder))
                })
                .map(|pass| pass.since)
                .max()
                .unwrap_or(Since::START);
            let asked = verdicts
                .iter()
                .filter(|given| {
                    !given.approved
                        && given
                            .folder
                            .as_deref()
                            .is_some_and(|given| same(given, folder))
                        && since_there.has_verdict(given)
                        && cut.has_verdict(given)
                })
                .count() as u32;
            counted.extend(
                allowances_in(allowances, Some(folder), since_there)
                    .into_iter()
                    .filter(|given| cut.has_allowance(given)),
            );
            (asks + asked, counted)
        })
}

/// How a gate stands, by its verdicts, the lead's keeps of them and the
/// user's waiver. A waiver that covers what the gate judges passes it; see
/// [`covers`]. One that does not leaves the gate as its verdicts and keeps
/// have it, and where that holds, its reason says the waiver was for an
/// earlier plan or change. A place where the last
/// verdict was an approval that is out of date stands kept while a keep
/// of that verdict names the change there as it is now. Its rounds count on the plan, or in each place on
/// its own, with those of places it judges no more added, so a place at
/// its limit waits for the user while the others go on; the gate gives
/// the reason of a place it holds in that does not wait for the user
/// before one that does. The rounds the user allowed there raise its
/// limit there, one each.
#[allow(clippy::too_many_arguments)]
fn stand(
    gate: RunGate,
    verdicts: &[&Verdict],
    keeps: &[&Keep],
    allowances: &[&Allowance],
    passes: &[Pass],
    waiver: Option<Waiver>,
    plan: Option<&Plan>,
    places: &[Place],
) -> GateState {
    let verdict = verdicts.last().map(|v| (*v).clone());
    let who = gate.who.clone();
    let given: Vec<Allowance> = allowances.iter().map(|a| (*a).clone()).collect();
    let carried: Vec<PathBuf> = match gate.when {
        When::Plan => Vec::new(),
        When::Change => left_folders(verdicts, allowances, &judged_places(places), places)
            .into_iter()
            .map(Path::to_path_buf)
            .collect(),
    };
    let state =
        |standing, asks, (allowed, allowed_at), at_limit, reason: String, folders| GateState {
            gate: gate.clone(),
            standing,
            asks,
            at_limit,
            allowed,
            allowed_at,
            allowances: given.clone(),
            reason,
            verdict: verdict.clone(),
            waiver: waiver.clone(),
            kept: None,
            folders,
            carried: carried.clone(),
        };
    if let Some(waiver) = &waiver {
        if covers(&waiver.covers, gate.when, plan, &judged_places(places)) {
            // The rounds that led to the waiver, which stands.
            let waived = Some(waiver.at);
            let (asks, allowed) = match gate.when {
                When::Plan => {
                    let from = since(passes, verdicts, None, |_| false, waived);
                    (
                        asks_in(verdicts, None, from),
                        allowed_by(&allowances_in(allowances, None, from)),
                    )
                }
                When::Change => {
                    let judged = judged_places(places);
                    judged
                        .iter()
                        .map(|place| {
                            let from =
                                since(passes, verdicts, Some(&place.folder), |_| false, waived);
                            let (left, carried) = left_in(
                                verdicts,
                                allowances,
                                passes,
                                &judged,
                                places,
                                &place.folder,
                                from,
                            );
                            let mut counted = allowances_in(allowances, Some(&place.folder), from);
                            counted.extend(carried);
                            (
                                asks_in(verdicts, Some(&place.folder), from) + left,
                                allowed_by(&counted),
                            )
                        })
                        .fold((0, (0, None)), |(asks, allowed), (here, allowed_here)| {
                            (asks.max(here), allowed.max(allowed_here))
                        })
                }
            };
            return state(
                Standing::Waived,
                asks,
                allowed,
                false,
                format!("the user waived {who}'s gate: {}", waiver.reason),
                Vec::new(),
            );
        }
    }
    let mut stood = by_verdicts(
        &gate, verdicts, keeps, allowances, passes, plan, places, state,
    );
    if waiver.is_some() && stood.standing.open() {
        let what = match gate.when {
            When::Plan => "plan",
            When::Change => "change",
        };
        let earlier = |reason: &str| {
            format!("the user waived {who}'s gate for an earlier {what}, and {reason}")
        };
        stood.reason = earlier(&stood.reason);
        for place in stood
            .folders
            .iter_mut()
            .filter(|place| place.standing.open())
        {
            place.reason = earlier(&place.reason);
        }
    }
    stood
}

/// How a gate stands by its verdicts and the lead's keeps of them alone,
/// its line made by `state`. Its passes, the user's waivers among them,
/// which do not cover what the gate judges, say only where its rounds
/// begin.
#[allow(clippy::too_many_arguments)]
fn by_verdicts(
    gate: &RunGate,
    verdicts: &[&Verdict],
    keeps: &[&Keep],
    allowances: &[&Allowance],
    passes: &[Pass],
    plan: Option<&Plan>,
    places: &[Place],
    state: impl Fn(Standing, u32, (u32, Option<i64>), bool, String, Vec<FolderStanding>) -> GateState,
) -> GateState {
    let who = gate.who.clone();
    let paths = gate.paths_to_check(plan);
    let touched = |changed: &[String]| paths.is_none_or(|globs| team::touches(globs, changed));
    if gate.when == When::Plan {
        let from = since(
            passes,
            verdicts,
            None,
            |given| plan.is_some_and(|plan| given.on == plan.hash),
            None,
        );
        let asks = asks_in(verdicts, None, from);
        let allowed = allowed_by(&allowances_in(allowances, None, from));
        let Some(plan) = plan else {
            return state(
                Standing::Waiting,
                asks,
                allowed,
                false,
                "no plan is written yet".into(),
                Vec::new(),
            );
        };
        // Needed unless the plan, and all of the change in every place,
        // touches none of the gate's paths.
        let unread = places.iter().any(|place| place.changed.is_err());
        let changed: Vec<String> = places
            .iter()
            .flat_map(|place| place.changed.iter().flatten().cloned())
            .collect();
        if !unread && !touched(&changed) {
            return state(
                Standing::NotNeeded,
                asks,
                allowed,
                false,
                format!("the plan touches nothing {who} approves"),
                Vec::new(),
            );
        }
        let last = verdicts.last().copied();
        let (standing, at_limit, reason) = judge(
            &who,
            "the plan",
            last,
            |given| given.on == plan.hash,
            asks,
            gate.rounds,
            allowed.0,
        );
        return state(standing, asks, allowed, at_limit, reason, Vec::new());
    }
    let judged = judged_places(places);
    let several = judged.len() > 1;
    let (folders, kept): (Vec<FolderStanding>, Vec<Option<Keep>>) = judged
        .iter()
        .map(|place| {
            let mut approved_tree = None;
            let mut approved_base = None;
            let mut keepable = false;
            let mut at_limit = false;
            let from = since(
                passes,
                verdicts,
                Some(&place.folder),
                |given| {
                    place.approves(given)
                        || keeps.iter().any(|keep| {
                            keep.verdict == given.id
                                && same(&keep.folder, &place.folder)
                                && place.holds(&keep.on, keep.base.as_deref())
                        })
                },
                None,
            );
            let (left, carried) = left_in(
                verdicts,
                allowances,
                passes,
                &judged,
                places,
                &place.folder,
                from,
            );
            let asks = asks_in(verdicts, Some(&place.folder), from) + left;
            let mut counted = allowances_in(allowances, Some(&place.folder), from);
            counted.extend(carried);
            let (allowed, allowed_at) = allowed_by(&counted);
            let of = if several {
                format!("the change in {}", place.folder.display())
            } else {
                "the change".to_string()
            };
            let (standing, reason, kept) = match (&place.change, &place.changed) {
                (Err(e), _) => (Standing::Waiting, format!("{of} cannot be read: {e}"), None),
                (Ok(_), Ok(changed)) if !touched(changed) => (
                    Standing::NotNeeded,
                    format!("{of} touches nothing {who} approves"),
                    None,
                ),
                (Ok(_), _) => {
                    let last = verdicts
                        .iter()
                        .rev()
                        .find(|v| v.folder.as_deref().is_some_and(|f| same(f, &place.folder)))
                        .copied();
                    let (standing, limit, reason) = judge(
                        &who,
                        &of,
                        last,
                        |given| place.approves(given),
                        asks,
                        gate.rounds,
                        allowed,
                    );
                    if let Some(last) = last.filter(|_| standing == Standing::OutOfDate) {
                        approved_tree = last.tree.clone();
                        approved_base = last
                            .tree_base
                            .clone()
                            .or_else(|| last.base.clone())
                            .or_else(|| place.start.clone());
                        keepable = !keeps.iter().any(|keep| keep.verdict == last.id);
                    }
                    let kept = last
                        .filter(|_| standing == Standing::OutOfDate)
                        .and_then(|last| {
                            keeps.iter().rev().find(|keep| {
                                keep.verdict == last.id
                                    && same(&keep.folder, &place.folder)
                                    && place.holds(&keep.on, keep.base.as_deref())
                            })
                        });
                    match kept {
                        Some(keep) => (
                            Standing::Kept,
                            format!("the lead kept {who}'s approval of {of}: {}", keep.reason),
                            Some((*keep).clone()),
                        ),
                        None => {
                            at_limit = limit;
                            (standing, reason, None)
                        }
                    }
                }
            };
            (
                FolderStanding {
                    folder: place.folder.clone(),
                    standing,
                    reason,
                    asks,
                    at_limit,
                    allowed,
                    allowed_at,
                    approved_tree,
                    approved_base,
                    keepable,
                },
                kept,
            )
        })
        .unzip();
    let kept = kept.into_iter().flatten().next();
    let asks = folders.iter().map(|place| place.asks).max().unwrap_or(0);
    let allowed = folders
        .iter()
        .map(|place| (place.allowed, place.allowed_at))
        .max()
        .unwrap_or((0, None));
    let mut open = folders.iter().filter(|place| place.standing.open());
    let first_open = open.clone().next();
    let moving = open.clone().find(|place| !place.at_limit);
    let at_limit = first_open.is_some() && open.all(|place| place.at_limit);
    let (standing, reason) = match moving.or(first_open) {
        Some(place) => (place.standing, place.reason.clone()),
        // A gate kept in one place and approved in another stands kept:
        // part of what it passes no reviewer saw.
        None => folders
            .iter()
            .find(|place| place.standing == Standing::Kept)
            .or_else(|| {
                folders
                    .iter()
                    .find(|place| place.standing == Standing::Approved)
            })
            .or(folders.first())
            .map_or(
                (Standing::Waiting, "the change cannot be read".to_string()),
                |place| (place.standing, place.reason.clone()),
            ),
    };
    GateState {
        kept,
        ..state(standing, asks, allowed, at_limit, reason, folders)
    }
}

/// How a gate stands on the plan or on the change in one place, by the
/// last verdict it was given there and whether what it was given on
/// stands now, and whether it waits for the user: it does once it asked
/// for changes as many times as its rounds and the rounds the user allowed
/// past them.
fn judge(
    who: &str,
    of: &str,
    last: Option<&Verdict>,
    stands: impl Fn(&Verdict) -> bool,
    asks: u32,
    rounds: u32,
    allowed: u32,
) -> (Standing, bool, String) {
    let at_limit = asks >= rounds.saturating_add(allowed);
    // The round going on is one the user allowed.
    let allowing = allowed > 0 && asks >= rounds;
    let waits = || waits_for_the_user(who, of, asks, allowed);
    let next = || {
        format!(
            "the user allowed {who} a {} round on {of}",
            ordinal(asks.saturating_add(1))
        )
    };
    match last {
        Some(last) if last.approved && stands(last) => {
            (Standing::Approved, false, format!("{who} approved {of}"))
        }
        Some(last) if last.approved && at_limit => (
            Standing::OutOfDate,
            true,
            format!("{who}'s approval of {of} is out of date, and {}", waits()),
        ),
        Some(last) if last.approved => (
            Standing::OutOfDate,
            false,
            format!("{who}'s approval of {of} is out of date"),
        ),
        _ if at_limit => (Standing::Waiting, true, waits()),
        _ if allowing => (Standing::Waiting, false, next()),
        Some(_) => (
            Standing::Waiting,
            false,
            format!("{who} asked for changes to {of}"),
        ),
        None => (
            Standing::Waiting,
            false,
            format!("{who} has not approved {of} yet"),
        ),
    }
}

fn waits_for_the_user(who: &str, of: &str, asks: u32, allowed: u32) -> String {
    let allowed = match allowed {
        0 => String::new(),
        1 => ", once in a round the user allowed".into(),
        2 => ", twice in rounds the user allowed".into(),
        n => format!(", {n} times in rounds the user allowed"),
    };
    let asks = match asks {
        1 => "once".to_string(),
        2 => "twice".to_string(),
        n => format!("{n} times"),
    };
    format!("{who} asked for changes to {of} {asks}{allowed}; the gate waits for the user, who may allow another round or waive it")
}

/// A number as a place in a series: 1st, 2nd, 3rd, 4th, 11th, 21st.
pub(crate) fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// What a session that is not a gate's member is told when it gives a
/// verdict.
pub const NOT_A_MEMBER: &str =
    "Only an agent a team's run started to approve one of its gates gives a verdict, and this session is none.";

/// What a member read before its verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read<'a> {
    /// The version of the plan it read.
    Plan { version: i64 },
    /// The hash of the change it read, in the folder named, which may be
    /// left out while the change is judged in one place. The hash of the
    /// folder's tree stands for its change as well.
    Change {
        folder: Option<&'a Path>,
        change: &'a str,
    },
}

/// Records the verdict of the session `token` names on what it read, the
/// plan's version or the change in one place, on each gate of the run its
/// agent approves then, recording the change's hash. A member that reads
/// in a folder of its own, which is no place of the run's work, and names
/// it, gives its verdict on the change in the place that folder has, with
/// its lines placed in the files that folder read them in; see
/// [`State::read_in`]. A verdict on something that no longer
/// stands is refused, saying what changed. A gate the user waived, or one
/// that waits for the user, takes none. Asking for changes says what must
/// change. An approval may name follow-ups, small fixes it needs no second
/// look at; asking for changes names none, all of it being findings.
pub fn verdict(
    home: &Path,
    token: &str,
    read: Read<'_>,
    approved: bool,
    findings: &str,
    follow_ups: &str,
    agent_version: Option<&str>,
) -> Result<Vec<GateState>, String> {
    let findings = findings.trim();
    if !approved && findings.is_empty() {
        return Err("Asking for changes says what must change, in the findings.".into());
    }
    too_long("findings", findings, FINDINGS_MOST)?;
    let follow_ups = follow_ups.trim();
    if !approved && !follow_ups.is_empty() {
        return Err(
            "Follow-ups go with an approval; asking for changes puts all of it in the findings."
                .into(),
        );
    }
    too_long("follow-ups", follow_ups, FINDINGS_MOST)?;
    let runs = Runs::existing(home)?.ok_or(NOT_A_MEMBER)?;
    let member = runs.member(token)?.ok_or(NOT_A_MEMBER)?;
    let now_state = state(home, &member.lead)?.ok_or(NOT_A_MEMBER)?;
    let on = match read {
        Read::Plan { .. } => When::Plan,
        Read::Change { .. } => When::Change,
    };
    let mine: Vec<&GateState> = now_state
        .gates
        .iter()
        .filter(|gate| gate.gate.when == on && gate.gate.who.eq_ignore_ascii_case(&member.agent))
        .collect();
    if mine.is_empty() {
        return Err(format!(
            "{} approves no gate {} in this run.",
            member.agent,
            on.words()
        ));
    }
    let (seen, version, folder, base, tree, tree_base, read_folder) = match read {
        Read::Plan { version } => {
            let plan = now_state
                .plan
                .as_ref()
                .ok_or("No plan is written yet, so there is nothing to approve before building.")?;
            if version != plan.version {
                return Err(if (1..plan.version).contains(&version) {
                    format!(
                        "Version {version} of the plan is not the latest: version {} is. Read it with the gates tool and give the verdict on it.",
                        plan.version
                    )
                } else {
                    format!(
                        "The plan has no version {version}; the latest is version {}.",
                        plan.version
                    )
                });
            }
            (
                plan.hash.clone(),
                Some(plan.version),
                None,
                None,
                None,
                None,
                None,
            )
        }
        Read::Change { folder, change } => {
            let own = folder.filter(|folder| {
                same(folder, &member.folder)
                    && !now_state
                        .places
                        .iter()
                        .any(|place| same(&place.folder, folder))
            });
            let (place, anchor) = match own {
                Some(own) => now_state.read_in(own)?,
                None => {
                    let place = now_state.place_for(folder)?;
                    (place, place.base.clone())
                }
            };
            let now = place.change.clone().map_err(|e| {
                format!(
                    "The change in {} cannot be read: {e}",
                    place.folder.display()
                )
            })?;
            let read = change.trim();
            if now != read && place.tree.as_deref() != Ok(read) {
                return Err(format!(
                    "The change in {} is not the one read: it is {now} now, not {read}. Read it again with the gates tool and give the verdict on it.",
                    place.folder.display()
                ));
            }
            (
                place.change_from(anchor.as_deref())?,
                None,
                Some(place.folder.to_string_lossy().into_owned()),
                anchor,
                place.tree.clone().ok(),
                place.tree.as_ref().ok().and(place.base.clone()),
                Some(place.folder.clone()),
            )
        }
    };
    // A gate on the change waits for the user in the folder read alone.
    let at_limit = |gate: &GateState| match &read_folder {
        None => gate.at_limit,
        Some(read) => gate
            .folders
            .iter()
            .any(|place| place.at_limit && same(&place.folder, read)),
    };
    let taking: Vec<&&GateState> = mine
        .iter()
        .filter(|gate| gate.standing != Standing::Waived && !at_limit(gate))
        .collect();
    if taking.is_empty() {
        let gate = mine[0];
        return Err(if gate.standing == Standing::Waived {
            format!(
                "The user waived {}'s gate, so it takes no verdict.",
                gate.gate.who
            )
        } else {
            format!(
                "{}'s gate {}, so it takes no verdict. The user may allow it another round, or waive it; the lead's next start of {} asks the user about one gate that waits at a time.",
                gate.gate.who,
                at_its_limit(gate, read_folder.as_deref()),
                gate.gate.who
            )
        });
    }
    let repository = read_folder.as_deref().and_then(git::common_dir);
    let at = now();
    runs.at_once(|runs| {
        attempts::accept(
            runs,
            token,
            &seen,
            &taking.iter().map(|g| g.gate.id).collect::<Vec<_>>(),
            version,
            read_folder.as_deref(),
        )?;
        for gate in &taking {
            runs.conn
                .execute(
                    "INSERT INTO verdicts (lead, gate, token, agent, agent_version, seen, plan,
                                           brief, approved, findings, at, folder, base,
                                           follow_ups, tree, tree_base, repository)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                             ?15, ?16, ?17)",
                    params![
                        member.lead,
                        gate.gate.id,
                        token,
                        member.agent,
                        agent_version,
                        seen,
                        version,
                        member.brief,
                        approved,
                        findings,
                        at,
                        folder,
                        base,
                        follow_ups,
                        tree,
                        tree_base,
                        repository.as_deref().and_then(Path::to_str)
                    ],
                )
                .map_err(failed)?;
            if approved {
                // A place whose approval stands, or is kept, takes verdicts
                // past its limit, carried asks counted; a pass there counts
                // none of the folders carried to it, whose asks then go on
                // counting there.
                let hidden = read_folder.as_deref().is_some_and(|read| {
                    gate.folders.iter().any(|place| {
                        same(&place.folder, read)
                            && place.asks >= gate.gate.rounds.saturating_add(place.allowed)
                    })
                });
                runs.record_pass(
                    &member.lead,
                    gate.gate.id,
                    read_folder.as_deref(),
                    Some(runs.conn.last_insert_rowid()),
                    None,
                    if hidden { &[] } else { &gate.carried },
                )?;
            }
        }
        Ok(())
    })?;
    let ids: Vec<i64> = taking.iter().map(|gate| gate.gate.id).collect();
    let after = state(home, &member.lead)?.ok_or(NOT_A_MEMBER)?;
    Ok(after
        .gates
        .into_iter()
        .filter(|gate| ids.contains(&gate.gate.id))
        .collect())
}

/// Why starting a session in a run is held: while a gate on the plan is
/// open, a session that changes files does not start. `reads_only` is
/// whether the session's agent only reads, or for a session resumed,
/// whether the member it resumes did. None when nothing holds it, the
/// caller leads no run and is in none, or agents are switched off.
#[cfg(test)]
pub(crate) fn test_start_held(
    home: &Path,
    caller: &str,
    reads_only: bool,
) -> Result<Option<String>, String> {
    start_held(crate::adapter::test_registry(), home, caller, reads_only)
}

pub fn start_held(
    registry: &crate::adapter::Registry,
    home: &Path,
    caller: &str,
    reads_only: bool,
) -> Result<Option<String>, String> {
    if reads_only || paused(registry, home) {
        return Ok(None);
    }
    Ok(state_of_at_once(home, caller)?.and_then(|state| state.building_held()))
}

/// Whether the session a token names leads a run that holds: one that has
/// not ended, while agents are switched on. A store that cannot be read
/// says it leads none.
pub fn leads(registry: &crate::adapter::Registry, home: &Path, token: &str) -> bool {
    !paused(registry, home)
        && Runs::existing(home)
            .ok()
            .flatten()
            .and_then(|runs| runs.run(token).ok().flatten())
            .is_some()
}

/// Whether the session a token names leads a run that holds, as
/// [`leads`] says, and the session a send or a stop names is a member of
/// that run, named by its id or a start of it as [`member_by_session`]
/// takes it. A store that cannot be read, or a name that is too short or
/// fits more than one member, says no.
#[cfg(test)]
pub(crate) fn test_leads_member(home: &Path, token: &str, session: &str) -> bool {
    leads_member(crate::adapter::test_registry(), home, token, session)
}

pub fn leads_member(
    registry: &crate::adapter::Registry,
    home: &Path,
    token: &str,
    session: &str,
) -> bool {
    leads(registry, home, token)
        && member_by_session(home, token, session)
            .ok()
            .flatten()
            .is_some_and(|member| member.lead == token)
}

/// Whether the session a token names is a member that reads only of a run
/// that holds, as [`leads`] takes one to: as it joined the run. A store
/// that cannot be read says it is not.
#[cfg(test)]
pub(crate) fn test_member_reads_only(home: &Path, token: &str) -> bool {
    member_reads_only(crate::adapter::test_registry(), home, token)
}

pub fn member_reads_only(registry: &crate::adapter::Registry, home: &Path, token: &str) -> bool {
    if paused(registry, home) {
        return false;
    }
    let Some(runs) = Runs::existing(home).ok().flatten() else {
        return false;
    };
    runs.member(token)
        .ok()
        .flatten()
        .filter(|member| member.reads_only)
        .is_some_and(|member| runs.run(&member.lead).ok().flatten().is_some())
}

/// Whether every run holds nothing: agents are switched off in the
/// settings. The runs are kept as they are and hold again once agents are
/// on.
fn paused(registry: &crate::adapter::Registry, home: &Path) -> bool {
    !crate::settings::agents_on(registry, home)
}

/// Why the lead of a run goes on rather than ending its turn: a gate holds
/// the hand-over and something the lead does can move it on, so the turn
/// would end with the work not handed over. None for a session that leads
/// no run, when nothing holds, when every open gate waits for the user,
/// while agents are switched off, or when the run cannot be read, so a
/// broken store never keeps a lead going. What the turn did is not asked:
/// [`stopping`] asks it.
#[cfg(test)]
pub(crate) fn test_stop_held(home: &Path, token: &str) -> Option<String> {
    stop_held(crate::adapter::test_registry(), home, token)
}

pub fn stop_held(registry: &crate::adapter::Registry, home: &Path, token: &str) -> Option<String> {
    let state = state_at_once(home, token).ok().flatten()?;
    stop_hold(registry, home, &state).map(|hold| hold.told)
}

/// How a lead's run stood when the lead was last let stop, or as its first
/// turn began: what the end of its turn is compared with, to tell whether
/// anything an open gate is for was done since. It is kept with the run and
/// moves only when a turn completes and the lead is let stop, so what a turn
/// that was interrupted or failed did, and what was done between turns,
/// still counts at the end of the next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stood {
    /// When the run began, which tells it from another run of the lead's.
    run: i64,
    /// The plan's latest version.
    plan: Option<i64>,
    /// The newest verdict given in the run, by its id.
    verdict: Option<i64>,
    /// Each folder the work is in, with the commit it was on and its tree,
    /// none where that could not be read.
    folders: Vec<(PathBuf, Option<String>, Option<String>)>,
}

impl Runs {
    /// How the run stood when its lead was last let stop, and whether a push
    /// or a pull request was refused since. None where that is not kept.
    fn turn_start(&self, run: &Run) -> Result<Option<(Stood, bool)>, String> {
        let kept = self
            .conn
            .query_row(
                "SELECT stood, refused FROM turn_starts WHERE lead = ?1",
                params![run.lead],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()
            .map_err(failed)?;
        Ok(kept.and_then(|(stood, refused)| {
            let stood: Stood = serde_json::from_str(&stood).ok()?;
            (stood.run == run.at).then_some((stood, refused))
        }))
    }

    fn keep_turn_start(&self, lead: &str, stood: &Stood) -> Result<(), String> {
        let stood = serde_json::to_string(stood).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO turn_starts (lead, stood, refused) VALUES (?1, ?2, 0)
                 ON CONFLICT (lead) DO UPDATE SET stood = excluded.stood, refused = 0",
                params![lead, stood],
            )
            .map(|_| ())
            .map_err(failed)
    }
}

/// Reads how the run a token leads stands, with no gate judged. None for a
/// session that leads no run, or where the run cannot be read.
pub fn stood(home: &Path, token: &str) -> Option<Stood> {
    let runs = Runs::existing(home).ok()??;
    let run = runs.run(token).ok()??;
    stood_in(&runs, &run).ok()
}

fn stood_in(runs: &Runs, run: &Run) -> Result<Stood, String> {
    let members = runs.members(&run.lead)?;
    Ok(Stood {
        run: run.at,
        plan: runs.latest_plan(&run.lead)?.map(|plan| plan.version),
        verdict: runs.verdicts(&run.lead)?.last().map(|given| given.id),
        folders: work_folders(run, &members)
            .0
            .into_iter()
            .map(|(folder, _)| {
                (
                    folder.to_path_buf(),
                    git::head(folder),
                    git::tree_hash(folder).ok(),
                )
            })
            .collect(),
    })
}

/// Keeps how the run a token leads stands as its first turn begins, before
/// the agent can change anything. Nothing is read for a later turn, which
/// counts from where the lead was last let stop, or for a session that
/// leads no run. Where it cannot be kept, the turn counts as one that did
/// something.
pub fn turn_began(home: &Path, token: &str) {
    let keep = || -> Result<(), String> {
        let Some(runs) = Runs::existing(home)? else {
            return Ok(());
        };
        let Some(run) = runs.run(token)? else {
            return Ok(());
        };
        if runs.turn_start(&run)?.is_some() {
            return Ok(());
        }
        runs.keep_turn_start(token, &stood_in(&runs, &run)?)
    };
    let _ = keep();
}

/// Notes that a push or a pull request of the lead a token names was
/// refused, which counts until the lead is let stop.
pub fn refused(home: &Path, token: &str) {
    if let Ok(Some(runs)) = Runs::existing(home) {
        let _ = runs.conn.execute(
            "UPDATE turn_starts SET refused = 1 WHERE lead = ?1",
            params![token],
        );
    }
}

/// Keeps how the run stood at the end of a turn that completed and in which
/// the lead was let stop, so the next turn counts from there.
pub fn let_stop(home: &Path, token: &str, stood: &Stood) {
    if let Ok(Some(runs)) = Runs::existing(home) {
        let _ = runs.keep_turn_start(token, stood);
    }
}

/// Whether a lead at the end of its turn is let stop.
#[derive(Debug, Clone, Default)]
pub struct Stopping {
    /// What holds its stop, none where it is let stop.
    pub hold: Option<StopHold>,
    /// How its run stands, for [`let_stop`]. None where it leads no run or
    /// the run cannot be read.
    pub stood: Option<Stood>,
}

/// What holds a lead's stop at the end of a turn, as [`stop_held`] says,
/// where something an open gate is for was done since the lead was last let
/// stop. A lead that only answered a question is let stop, though a change
/// from before waits for its gate. Where how the run stood then is not kept,
/// something was done.
pub fn stopping(registry: &crate::adapter::Registry, home: &Path, token: &str) -> Stopping {
    let Some(state) = state_at_once(home, token).ok().flatten() else {
        return Stopping::default();
    };
    let start = Runs::existing(home)
        .ok()
        .flatten()
        .and_then(|runs| runs.turn_start(&state.run).ok().flatten());
    let stood = Stood::of(&state);
    let did = start.is_none_or(|(start, refused)| refused || start.did(&state, &stood));
    Stopping {
        hold: did.then(|| stop_hold(registry, home, &state)).flatten(),
        stood: Some(stood),
    }
}

impl Stood {
    fn of(state: &State) -> Stood {
        Stood {
            run: state.run.at,
            plan: state.plan.as_ref().map(|plan| plan.version),
            verdict: state
                .gates
                .iter()
                .filter_map(|gate| gate.verdict.as_ref())
                .map(|given| given.id)
                .max(),
            folders: state
                .places
                .iter()
                .map(|place| {
                    (
                        place.folder.clone(),
                        git::head(&place.folder),
                        place.tree.clone().ok(),
                    )
                })
                .collect(),
        }
    }

    /// Whether something a gate that is open is for was done between this
    /// and `now`, how `state` stands: files or the commit checked out
    /// changed in a folder the gate holds in, the gate was given a verdict,
    /// such as one that asks for changes, or, for a gate on the plan, which
    /// holds in every folder, a plan was written.
    fn did(&self, state: &State, now: &Stood) -> bool {
        state
            .gates
            .iter()
            .filter(|gate| gate.standing.open())
            .any(|gate| {
                let everywhere = gate.gate.when == When::Plan || gate.folders.is_empty();
                let planned = gate.gate.when == When::Plan && now.plan != self.plan;
                let judged = gate.verdict.as_ref().map(|given| given.id) > self.verdict;
                planned
                    || judged
                    || state
                        .places
                        .iter()
                        .zip(&now.folders)
                        .filter(|(place, _)| {
                            everywhere
                                || gate.folders.iter().any(|folder| {
                                    folder.standing.open() && same(&folder.folder, &place.folder)
                                })
                        })
                        .any(|(place, now)| self.moved(place, now))
            })
    }

    /// Whether a place, which stands as `now`, is not as it was: its files
    /// or the commit it is on differ, or cannot be read. A folder the work
    /// came to be in since counts where anything is changed there.
    fn moved(&self, place: &Place, now: &(PathBuf, Option<String>, Option<String>)) -> bool {
        match self
            .folders
            .iter()
            .find(|(folder, ..)| same(folder, &place.folder))
        {
            Some((_, head, tree)) => tree.is_none() || *tree != now.2 || *head != now.1,
            None => place.changed_any(),
        }
    }
}

/// A lead's stop held, as said to the user and as told to the lead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopHold {
    /// The gate that holds it, such as that handing over is held as a
    /// reviewer has not approved the change yet.
    pub held: String,
    /// What the lead is told: what holds it, and how to go on. Keeping is
    /// named only where a keep could move on a gate that holds.
    pub told: String,
}

#[cfg(test)]
pub(crate) fn test_stop_hold(home: &Path, token: &str) -> Option<StopHold> {
    let state = state_at_once(home, token).ok().flatten()?;
    stop_hold(crate::adapter::test_registry(), home, &state)
}

/// What holds a lead's stop as its run stands, whatever its turn did.
fn stop_hold(registry: &crate::adapter::Registry, home: &Path, state: &State) -> Option<StopHold> {
    if state.waits_for_the_user() || paused(registry, home) {
        return None;
    }
    let held = state.handing_over_held()?;
    let next = if state.keepable() {
        "Ask for the verdicts it names and wait for them, keep an approval that is out of date where the change since needs no second look, or stop to ask the user."
    } else {
        "Ask for the verdicts it names and wait for them, or stop to ask the user."
    };
    let told = format!("{held} The gates tool says what each gate waits on. {next}");
    Some(StopHold { held, told })
}

/// Why a shell command a session in a run would run is refused: it hands
/// the work over while a gate holds what it sends, or while approved work
/// it sends is not committed. A push or a pull request that names the
/// branches it sends is judged in the places on them, and any other in
/// every place; see [`sent`]. A run that cannot be read holds it too.
/// None for a command that hands nothing over, a session in no run, a run
/// with no gate open, or while agents are switched off.
#[cfg(test)]
pub(crate) fn test_command_held(home: &Path, token: &str, command: &str) -> Option<String> {
    command_held(crate::adapter::test_registry(), home, token, command)
}

pub fn command_held(
    registry: &crate::adapter::Registry,
    home: &Path,
    token: &str,
    command: &str,
) -> Option<String> {
    if !hands_over(command) {
        return None;
    }
    sending_held(registry, home, token, sent(command).as_deref())
}

/// Why handing over is held for a session in a run, judged in every place
/// as a push whose branches are not known: for a request that may hand the
/// work over though no command says what it sends, such as access to the
/// network. A run that cannot be read holds it too. None for a session in
/// no run, a run with nothing held, or while agents are switched off.
pub fn hand_over_held(
    registry: &crate::adapter::Registry,
    home: &Path,
    token: &str,
) -> Option<String> {
    sending_held(registry, home, token, None)
}

/// Git may run with no write access outside its workspace. Use the live WAL
/// when present and avoid creating sidecars for a closed database.
fn push_state(home: &Path, token: &str) -> Result<Option<State>, String> {
    let file = folder(home).join(FILE);
    if !file.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let conn = crate::foreign_db::open_read_only(&file)
        .ok_or("cannot open the runs database for reading")?;
    RUNS.refuse_later(&conn, &file)?;
    let runs = Runs {
        conn,
        home: home.into(),
    };
    let Some(lead) = runs.lead_of(token)? else {
        return Ok(None);
    };
    let known = runs.landed(&lead, Patience::Hook)?;
    state_in(&runs, &lead, known)
}

/// Git supplies the actual object id even for a tag, a revision
/// expression, or a branch that has moved since Git resolved it.
fn pushed(dir: &Path, refs: &[u8]) -> Result<Vec<Sent>, String> {
    let repo = git::open(dir)?;
    refs.split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let id = line
                .split(|byte| *byte == b' ')
                .nth(1)
                .and_then(|id| std::str::from_utf8(id).ok())
                .filter(|id| id.len() == 40)
                .and_then(|id| git2::Oid::from_str(id).ok())
                .ok_or("Git did not name the object being pushed.")?;
            if id.is_zero() {
                return Ok(Sent::Other);
            }
            let commit = repo
                .find_object(id, None)
                .and_then(|object| object.peel_to_commit())
                .map_err(|_| {
                    format!(
                        "Chord cannot read the commit being pushed in {}.",
                        dir.display()
                    )
                })?;
            Ok(Sent::Commit {
                dir: dir.to_path_buf(),
                id: commit.id(),
            })
        })
        .collect()
}

pub fn check_push(
    registry: &crate::adapter::Registry,
    home: &Path,
    token: &str,
    refs: &[u8],
) -> Result<(), String> {
    if token.is_empty() || !home.is_absolute() {
        return Err("Missing Chord run context".into());
    }
    if paused(registry, home) {
        return Ok(());
    }
    let held = match push_state(home, token) {
        Ok(None) => return Ok(()),
        Ok(Some(state)) => {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            // Git can run the hook in a different working tree. Open its
            // Git directory directly, including a linked worktree's gitfile.
            let dir = match std::env::var_os("GIT_DIR") {
                Some(path) => git2::Repository::open(cwd.join(path))
                    .map_err(|e| e.to_string())?
                    .path()
                    .to_path_buf(),
                None => cwd,
            };
            if state.outside_run(&dir) {
                return Ok(());
            }
            let sent = pushed(&dir, refs)?;
            state.sending_held((!sent.is_empty()).then_some(sent.as_slice()))
        }
        Err(e) => held_for_state(Err(e), None),
    };
    if let Some(reason) = held {
        refused(home, token);
        return Err(reason);
    }
    Ok(())
}

/// Why a push that sends `sent` is held for a session in a run.
fn sending_held(
    registry: &crate::adapter::Registry,
    home: &Path,
    token: &str,
    sent: Option<&[Sent]>,
) -> Option<String> {
    if paused(registry, home) {
        return None;
    }
    held_for_state(state_of_at_once(home, token), sent)
}

fn held_for_state(state: Result<Option<State>, String>, sent: Option<&[Sent]>) -> Option<String> {
    match state {
        Ok(state) => state.and_then(|state| state.sending_held(sent)),
        Err(e) => Some(format!(
            "Handing over is held: the team's run this session is in cannot be read: {e}"
        )),
    }
}

/// The member of the caller's run that a session's id names, by the id or
/// a prefix of it eight characters long at least that names one member
/// alone. The id a member is on now names it first; only where none fits
/// does one it went by before in the run, so a member that went on as a
/// fresh conversation or from the conversation before it is still named
/// by the id it joined with.
pub fn member_by_session(
    home: &Path,
    caller: &str,
    session: &str,
) -> Result<Option<Member>, String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(None);
    };
    let Some(lead) = runs.lead_of(caller)? else {
        return Ok(None);
    };
    let session = session.trim();
    if session.is_empty() {
        return Ok(None);
    }
    if session.chars().count() < SESSION_PREFIX {
        return Ok(None);
    }
    let members = runs.members(&lead)?;
    let now: Vec<&Member> = members
        .iter()
        .filter(|member| {
            member
                .session
                .as_deref()
                .is_some_and(|id| id.starts_with(session))
        })
        .collect();
    if !now.is_empty() {
        return Ok(match now.as_slice() {
            [member] => Some((*member).clone()),
            _ => None,
        });
    }
    let earlier: BTreeSet<String> = runs
        .earlier_sessions(&lead)?
        .into_iter()
        .filter(|(_, id)| id.starts_with(session))
        .map(|(token, _)| token)
        .collect();
    let mut tokens = earlier.into_iter();
    Ok(match (tokens.next(), tokens.next()) {
        (Some(token), None) => members.into_iter().find(|member| member.token == token),
        _ => None,
    })
}

/// Records that the session a token names goes on as the conversation
/// `session`, a fresh one or one resumed, so where it is a member of a
/// team's run the id names it, and so do the ids it went by before.
/// Nothing for a token that is no member, or where no run was ever kept.
/// Only a member on a new id writes: the rest only read, which waits on
/// no other writer of the store.
pub fn went_on(home: &Path, token: &str, session: &str) -> Result<(), String> {
    let session = session.trim();
    if session.is_empty() {
        return Ok(());
    }
    let Some(runs) = Runs::existing(home)? else {
        return Ok(());
    };
    match runs.member(token)? {
        Some(member) if member.session.as_deref() != Some(session) => {
            runs.at_once(|runs| runs.went_on(token, session))
        }
        _ => Ok(()),
    }
}

/// How much of a session's id names it, at least, as the start tool takes
/// it.
pub const SESSION_PREFIX: usize = 8;

#[path = "run_command.rs"]
mod command;
pub use command::{hands_over, sent, Sent};

#[cfg(test)]
#[path = "run_tests.rs"]
pub(crate) mod tests;
