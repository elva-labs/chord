//! A session's goal: what the session keeps working towards until it is
//! met, the same for every harness.
//!
//! Chord owns the goal. It is kept with the conversation in the session
//! store, so it survives a resume and a restart of Chord, and every change
//! to it is told to the window as [`GOAL_CHANGED`] or [`GOAL_CLEARED`].
//! Who runs it is the harness's to say, in its description: the harness's
//! own goals where it has them, else Chord's judge. Either is an [`Engine`],
//! which a set, clear, pause or resume is handed to before the store keeps
//! it. The harness's own engine has the last word for a session: it can
//! send a session's goal to Chord's judge where that session cannot run its
//! own, and the goal keeps the engine that runs it.
//!
//! Each set gives the goal a fresh [`Goal::generation`], which every later
//! request and every report from an engine names, so a request or report
//! for a goal since replaced or cleared never lands on the one there now.
//!
//! A harness that runs goals of its own also tells what it has of the
//! goal, as [`Heard`]: its work's standing and what it spent, and a goal
//! the user set in its own terminal. Each report and each request's answer
//! is numbered in the order the harness's output was read, so a report read
//! before an answer Chord kept is passed over, and one read after it is
//! kept, however late it is carried out.
//!
//! Chord caps goal work at [`MOST_TRIES`] tries in a row without a message
//! from the user. A try is each time the goal was found not met and work
//! went on, so the cap stops every engine at the same point. A check that
//! finds it not met is recorded apart from the try, which is counted only
//! once work did go on. The turns a harness that runs goals of its own
//! starts by itself are not counted as tries, so the cap does not stop
//! them.
//!
//! Each check of a goal, met or not, is numbered within its setting and
//! keeps what anchors it to the turn it judged: the last text of that
//! turn, the line Chord sent after it, and when, to the millisecond. The
//! store keeps the checks of each conversation's goals, the settings
//! replaced or cleared too, as [`Checked`], mirrored from the goal's last
//! check and its met check wherever it writes a goal, so every engine's
//! checks are kept alike and the window draws them in the turns they
//! judged, in any window and after a restart. A goal Chord's judge runs
//! also keeps what ran its latest check, as [`Judged`].
//!
//! Every field of a kept goal defaults on read, and fields and values it
//! does not know are kept through writes, so the store is read by the
//! version before and the one after.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Told whenever a session's goal is set or changes.
pub const GOAL_CHANGED: &str = "goal_changed";

/// Told when a session's goal is cleared.
pub const GOAL_CLEARED: &str = "goal_cleared";

/// The most tries in a row a goal is given before it stops, each a time
/// the goal was found not met and work went on. A message from the user
/// starts the count again.
pub const MOST_TRIES: u32 = 5;

/// The longest objective a goal takes, in characters.
pub const LONGEST_OBJECTIVE: usize = 4000;

/// Who runs a session's goal: the harness itself, with its own goals, or
/// Chord, which judges after each turn whether the goal is met and sends
/// the session on when it is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GoalEngine {
    Native,
    #[default]
    Chord,
}

/// Where a goal's work stands. Whether the user paused it is kept apart,
/// in [`Goal::paused`], since a paused goal keeps its standing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum GoalStatus {
    /// Being worked on.
    #[default]
    Active,
    /// Found met. Nothing more goes on for it.
    Met,
    /// Found impossible, or blocked, by the engine.
    Stuck,
    /// Stopped after [`MOST_TRIES`] tries in a row, until Resume.
    Stopped,
    /// The harness's own budget for it is spent.
    BudgetSpent,
    /// A usage limit holds it until the limit resets.
    WaitsForLimit,
    /// A standing this version does not know, as a later version of Chord
    /// or the harness named it, kept as it was.
    #[serde(untagged)]
    Other(String),
}

/// Who set a goal: the user through Chord, or the harness, where the goal
/// was set in its own terminal and read back from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GoalOrigin {
    #[default]
    User,
    Harness,
}

/// A value of `T`, or one a later version of Chord wrote that this one
/// does not know, kept as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Kept<T> {
    Known(T),
    Other(Value),
}

impl<T: Default> Default for Kept<T> {
    fn default() -> Self {
        Self::Known(T::default())
    }
}

impl<T> From<T> for Kept<T> {
    fn from(value: T) -> Self {
        Self::Known(value)
    }
}

impl<T: Copy> Kept<T> {
    /// The value, where this version knows it.
    pub fn known(&self) -> Option<T> {
        match self {
            Self::Known(value) => Some(*value),
            Self::Other(_) => None,
        }
    }
}

/// The last time a goal was checked and found not met, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GoalCheck {
    /// Why it is not met yet, as the judge said.
    pub reason: String,
    /// When, in seconds since the epoch.
    pub at: u64,
    /// Which check of its setting it is, from one; none for one kept
    /// before checks were numbered.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub n: u32,
    /// When, in milliseconds since the epoch, where known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// The block of text the turn it judged ended with, or the agent's
    /// message holding it, where known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The id of the line Chord sent the session on with after it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// That line, as it was sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    /// The goal's tries in a row once work went on after it; none where
    /// no work went on.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub tries: u32,
    /// Fields a later version of Chord wrote.
    #[serde(flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl GoalCheck {
    pub fn new(reason: &str, at: u64) -> Self {
        Self {
            reason: reason.to_string(),
            at,
            ..Self::default()
        }
    }

    /// Anchored to the turn it judged by `anchor`.
    pub fn anchored(mut self, anchor: &Anchor) -> Self {
        self.after.clone_from(&anchor.after);
        self.ms = anchor.ms;
        self
    }
}

/// What ties a check to the turn it judged: the block of text the turn
/// ended with, or the agent's message holding it, and when the check was
/// made, in milliseconds since the epoch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Anchor {
    pub after: Option<String>,
    pub ms: Option<u64>,
}

impl Anchor {
    /// Made now, after the turn that ended with `after`.
    pub fn now(after: Option<String>) -> Self {
        Self {
            after,
            ms: Some(crate::integrated::now_millis()),
        }
    }
}

/// The most checks the store keeps of a conversation's goals, the
/// latest.
pub const CHECKS_KEPT: usize = 40;

/// The most the kept checks of a conversation's goals may come to, in
/// bytes of their words, the oldest dropped first.
pub const CHECKS_BYTES: usize = 16 * 1024;

/// How long the checks of a conversation are kept once its goal is no
/// longer active, in seconds after the latest of them.
pub const CHECKS_LINGER: u64 = 14 * 24 * 60 * 60;

/// A check of a conversation's goal, as the store keeps it for the thread
/// to draw in the turn it judged: found met, or not met with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Checked {
    /// The setting of the goal it checked.
    pub generation: String,
    /// Which check of that setting it is, from one; none where not known.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub n: u32,
    /// When, in seconds since the epoch.
    pub at: u64,
    /// When, in milliseconds since the epoch, where known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    pub met: bool,
    /// Why it is not met yet; empty for a check that found it met.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Who ran the goal as it was checked.
    pub engine: Kept<GoalEngine>,
    /// The goal's tries in a row once work went on after it; none where
    /// no work went on.
    pub tries: u32,
    /// The block of text the turn it judged ended with, or the agent's
    /// message holding it, where known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The id of the line Chord sent the session on with after it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// That line, kept for the latest [`MOST_TRIES`] checks only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    /// Fields a later version of Chord wrote.
    #[serde(flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl Checked {
    /// `check` of `goal`, found met or not.
    fn of(goal: &Goal, check: &GoalCheck, met: bool) -> Self {
        Self {
            generation: goal.generation.clone(),
            n: check.n,
            at: check.at,
            ms: check.ms,
            met,
            reason: if met {
                String::new()
            } else {
                check.reason.clone()
            },
            engine: goal.engine.clone(),
            tries: check.tries,
            after: check.after.clone(),
            line: check.line.clone(),
            sent: check.sent.clone(),
            extra: BTreeMap::new(),
        }
    }

    /// Whether it is the same check as `other`: of the same setting, and
    /// the met one of it, or the same by number, or by its words and time
    /// where either has no number.
    fn same(&self, other: &Checked) -> bool {
        if self.generation != other.generation || self.met != other.met {
            return false;
        }
        if self.met {
            return true;
        }
        if self.n > 0 && other.n > 0 {
            return self.n == other.n;
        }
        self.reason == other.reason && self.at == other.at
    }

    /// About how many bytes it takes in the store.
    fn size(&self) -> usize {
        let words = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        80 + self.generation.len()
            + self.reason.len()
            + words(&self.after)
            + words(&self.line)
            + words(&self.sent)
    }
}

/// Records in `log`, the kept checks of a conversation's goals, the checks
/// of `goal` as the store writes it in place of `before`: its last check
/// and its met check, each where it is new to the setting or kept already,
/// then updated with what came after it, as its tries and the line sent.
/// A goal met with no met check of its own, as a harness that judges its
/// own goal reports it, records nothing: its "Goal met" line says it.
/// Says whether that changed `log`.
pub fn record_checks(log: &mut Vec<Checked>, before: Option<&Goal>, goal: &Goal) -> bool {
    let base = before.filter(|before| before.generation == goal.generation);
    let met = goal
        .met_check
        .as_ref()
        .filter(|_| goal.status == GoalStatus::Met);
    let was_met = base.is_some_and(|base| base.status == GoalStatus::Met);
    let mut changed = false;
    for (check, is_met, new) in [
        (
            goal.last_check.as_ref(),
            false,
            base.is_none_or(|base| base.last_check != goal.last_check),
        ),
        (met, true, !was_met),
    ] {
        let Some(check) = check else {
            continue;
        };
        let check = Checked::of(goal, check, is_met);
        match log.iter_mut().find(|kept| kept.same(&check)) {
            Some(kept) => {
                if (kept.tries, &kept.line, &kept.sent) != (check.tries, &check.line, &check.sent) {
                    kept.tries = check.tries;
                    kept.line = check.line;
                    kept.sent = check.sent;
                    changed = true;
                }
            }
            None if new => {
                log.push(check);
                changed = true;
            }
            None => {}
        }
    }
    if changed {
        bound_checks(log);
    }
    changed
}

/// Keeps `log` to the latest [`CHECKS_KEPT`] checks, their words within
/// [`CHECKS_BYTES`], and the line sent of the latest [`MOST_TRIES`] only.
fn bound_checks(log: &mut Vec<Checked>) {
    let older = log.len().saturating_sub(MOST_TRIES as usize);
    for check in &mut log[..older] {
        check.sent = None;
    }
    let over = log.len().saturating_sub(CHECKS_KEPT);
    log.drain(..over);
    let mut size: usize = log.iter().map(Checked::size).sum();
    let mut drop = 0;
    while size > CHECKS_BYTES && drop + 1 < log.len() {
        size -= log[drop].size();
        drop += 1;
    }
    log.drain(..drop);
}

/// Whether the kept checks `log` of a conversation whose goal is `goal`
/// are past keeping at `now`: its goal no longer active, and the latest
/// of them older than [`CHECKS_LINGER`].
pub fn checks_lapsed(log: &[Checked], goal: Option<&Goal>, now: u64) -> bool {
    let active = goal
        .is_some_and(|goal| matches!(goal.status, GoalStatus::Active | GoalStatus::WaitsForLimit));
    let latest = log.iter().map(|check| check.at).max().unwrap_or(0);
    !active && latest.saturating_add(CHECKS_LINGER) < now
}

/// What ran Chord's judge: the model, as its harness names it to the
/// user, and the harness by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Judged {
    pub model: String,
    pub harness: String,
    /// Fields a later version of Chord wrote.
    #[serde(flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// A goal as a harness that runs goals of its own has it, in Chord's
/// words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    pub objective: String,
    /// Where its work stands. Read only where it is not paused.
    pub status: GoalStatus,
    pub paused: bool,
    pub budget: Option<u64>,
    pub tokens_used: u64,
    pub seconds_used: u64,
    /// When the harness set it, in seconds since the epoch, which tells
    /// one setting of the harness's goal from another.
    pub set_at: u64,
    pub updated_at: u64,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A session's goal as Chord keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Goal {
    /// What the session works towards.
    pub objective: String,
    /// Which setting of the goal this is, fresh each time it is set. Empty
    /// for one kept before goals had it.
    pub generation: String,
    pub status: GoalStatus,
    pub origin: Kept<GoalOrigin>,
    /// Who runs it, as the engine that took it said when it was set. One a
    /// later version names that this one does not know is run by none of
    /// this version's engines.
    pub engine: Kept<GoalEngine>,
    /// The tokens it may spend, for a harness with a budget for goals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<u64>,
    /// The tokens spent on it since it was set.
    pub tokens_used: u64,
    /// The seconds worked on it since it was set.
    pub seconds_used: u64,
    /// The tokens and seconds spent on it before a harness that runs goals
    /// of its own was given it back with nothing spent, which what the
    /// harness tells it spent adds to, as its budget does.
    #[serde(skip_serializing_if = "is_zero")]
    pub carried_tokens: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub carried_seconds: u64,
    /// The last check that found it not met. None before one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_check: Option<GoalCheck>,
    /// The check that found it met, where one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub met_check: Option<GoalCheck>,
    /// The checks of this setting so far, by which each is numbered.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub checked: u32,
    /// What ran Chord's judge for its latest check, where it ran one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judge: Option<Judged>,
    /// The tries in a row since the user last wrote, each a time it was
    /// found not met and work went on.
    pub tries: u32,
    /// Which count of tries in a row [`Goal::tries`] is: fresh each time
    /// the count begins again, so a try owed to an earlier count is never
    /// laid over a later one that reached the same number. Empty for one
    /// kept before goals had it.
    pub streak: String,
    /// Paused, by the user or by Chord for a goal line whose fate is not
    /// known ([`UNKNOWN_LINE`], given as [`Goal::last_check`]): the running
    /// turn finishes and no more goal turns start until Resume.
    pub paused: bool,
    /// The harness's own setting that runs it, for a goal the harness's
    /// own goals run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native: Option<NativeSetting>,
    /// When it was set, in seconds since the epoch.
    pub set_at: u64,
    /// When it last changed, in seconds since the epoch.
    pub updated_at: u64,
    /// Fields a later version of Chord wrote.
    #[serde(flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// Which of the harness's settings of its goal runs a goal of Chord's,
/// and what the goal had spent as that setting began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct NativeSetting {
    /// Which setting it is, as the session's record counts them from its
    /// first; None until the harness answers the command that sets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting: Option<u64>,
    /// Whether Chord sent the command that sets it and has not yet heard
    /// its answer.
    pub asked: bool,
    /// When Chord asked for it, or the harness set it, in milliseconds
    /// since the epoch.
    pub at: u64,
    /// The output tokens and seconds the goal had spent as it began.
    pub tokens_before: u64,
    pub seconds_before: u64,
    /// The messages that carried the goal's requests for a setting since
    /// the harness last answered its latest, apart from any it dropped: a
    /// setting the harness's record says one of them made is the goal's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<String>,
    /// The messages that carried requests of the goals this one replaced
    /// whose latest the harness had not answered as it did: a setting one
    /// of them made is older than this goal's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replaced: Vec<String>,
}

impl NativeSetting {
    /// The harness dropped the request `message` carried: it made no
    /// setting.
    pub fn dropped(&mut self, message: &str) {
        self.requests.retain(|request| request != message);
        self.replaced.retain(|request| request != message);
    }

    /// Every message whose command made a setting of this goal's or of one
    /// it replaced, as far as it is known.
    pub fn messages(&self) -> impl Iterator<Item = &String> {
        self.requests.iter().chain(&self.replaced)
    }
}

/// A goal that went from the store, as kept so that the harness's setting
/// of it is not taken up again as the session next starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GoalGone {
    pub generation: String,
    pub objective: String,
    /// The harness's setting that ran it, where one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting: Option<u64>,
    /// The messages that carried its requests for a setting while the
    /// harness had not answered the latest of them as it went: a setting
    /// one of them made is its, carried out after it went.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<String>,
    /// When it went, in milliseconds since the epoch.
    pub at: u64,
}

/// Whether work may go on for a goal found not met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// It may, as one more try, counted by [`Goal::went_on`] once the
    /// work did go on.
    GoesOn,
    /// It had its tries in a row and has stopped.
    Stops,
    /// It is paused, or no longer active: nothing goes on and no try is
    /// counted.
    Holds,
}

impl Goal {
    /// A goal the user set, run by `engine`, at `now`. The objective is
    /// trimmed, and refused when empty or longer than
    /// [`LONGEST_OBJECTIVE`].
    pub fn new(
        objective: &str,
        budget: Option<u64>,
        engine: GoalEngine,
        now: u64,
    ) -> Result<Self, String> {
        let objective = objective.trim();
        if objective.is_empty() {
            return Err("a goal needs an objective".to_string());
        }
        if objective.chars().count() > LONGEST_OBJECTIVE {
            return Err(format!(
                "a goal's objective is at most {LONGEST_OBJECTIVE} characters"
            ));
        }
        if budget == Some(0) {
            return Err("a goal's budget is more than no tokens".to_string());
        }
        Ok(Self {
            objective: objective.to_string(),
            generation: uuid::Uuid::new_v4().to_string(),
            streak: uuid::Uuid::new_v4().to_string(),
            engine: engine.into(),
            budget,
            set_at: now,
            updated_at: now,
            ..Self::default()
        })
    }

    /// What is left of its budget, None for none.
    pub fn budget_left(&self) -> Option<u64> {
        self.budget
            .map(|budget| budget.saturating_sub(self.tokens_used))
    }

    /// It as an engine given it back with nothing spent on it has it: what
    /// was spent is carried, so what the engine tells it spent adds to it.
    pub fn carried(&self) -> Self {
        Self {
            carried_tokens: self.tokens_used,
            carried_seconds: self.seconds_used,
            ..self.clone()
        }
    }

    /// Paused by the user at `now`. Says whether that changed it.
    pub fn pause(&mut self, now: u64) -> bool {
        if self.paused {
            return false;
        }
        self.paused = true;
        self.updated_at = now;
        true
    }

    /// Paused by Chord at `now` for a goal line that was about to go when
    /// a Chord stopped, whether the session took it not known, with
    /// [`UNKNOWN_LINE`] as its last check so the window says why. Says
    /// whether that changed it.
    pub fn pause_for_unknown_line(&mut self, now: u64) -> bool {
        let told = self
            .last_check
            .as_ref()
            .is_some_and(|check| check.reason == UNKNOWN_LINE);
        if self.paused && told {
            return false;
        }
        self.paused = true;
        if !told {
            self.checked_now(UNKNOWN_LINE, now, &Anchor::now(None));
        }
        self.updated_at = now;
        true
    }

    /// Resumed by the user at `now`: no longer paused, its tries counted
    /// afresh, and one that stopped after its tries active again. Says
    /// whether that changed it.
    pub fn resume(&mut self, now: u64) -> bool {
        let stopped = self.status == GoalStatus::Stopped;
        if !self.paused && !stopped && self.tries == 0 {
            return false;
        }
        self.paused = false;
        self.count_afresh();
        if stopped {
            self.status = GoalStatus::Active;
        }
        self.updated_at = now;
        true
    }

    /// Given `budget` tokens in all at `now`, None for no limit, with what
    /// was spent on it kept. A budget at or below what was spent is
    /// refused. One whose budget was spent is active again. Says whether
    /// that changed it.
    pub fn budgeted(&mut self, budget: Option<u64>, now: u64) -> Result<bool, String> {
        if let Some(budget) = budget.filter(|budget| *budget <= self.tokens_used) {
            return Err(format!(
                "a budget of {budget} tokens is not more than the {} spent on the goal",
                self.tokens_used
            ));
        }
        if budget == self.budget {
            return Ok(false);
        }
        self.budget = budget;
        if self.status == GoalStatus::BudgetSpent {
            self.status = GoalStatus::Active;
        }
        self.updated_at = now;
        Ok(true)
    }

    /// Found not met at `at`, for `reason`. Records the check and nothing
    /// more: a check, paused or not, counts no try.
    pub fn not_met(&mut self, reason: &str, at: u64, anchor: &Anchor) {
        self.checked_now(reason, at, anchor);
        self.updated_at = at;
    }

    /// Its next check, at `at` for `reason` and anchored by `anchor`, as
    /// its last check.
    pub fn checked_now(&mut self, reason: &str, at: u64, anchor: &Anchor) {
        self.checked = self.checked.saturating_add(1);
        self.last_check = Some(GoalCheck {
            n: self.checked,
            ..GoalCheck::new(reason, at).anchored(anchor)
        });
    }

    /// Found met at `at` by a check anchored by `anchor`.
    pub fn found_met(&mut self, at: u64, anchor: &Anchor) {
        self.checked = self.checked.saturating_add(1);
        self.met_check = Some(GoalCheck {
            n: self.checked,
            ..GoalCheck::new("", at).anchored(anchor)
        });
        self.status = GoalStatus::Met;
        self.updated_at = at;
    }

    /// Whether work may go on for it once found not met, at `at`. One out
    /// of tries stops here; one paused or no longer active holds. Neither
    /// this nor a refusal later, as a permission or a send that fails,
    /// counts a try: [`Goal::went_on`] does, once work went on.
    pub fn next_try(&mut self, at: u64) -> Verdict {
        if !self.goes_on() {
            return Verdict::Holds;
        }
        if self.tries >= MOST_TRIES {
            self.status = GoalStatus::Stopped;
            self.updated_at = at;
            return Verdict::Stops;
        }
        Verdict::GoesOn
    }

    /// Work went on for it at `at` after [`Goal::next_try`] let it: one
    /// more try.
    pub fn went_on(&mut self, at: u64) {
        self.tried(self.tries.saturating_add(1));
        self.updated_at = at;
    }

    /// Its tries in a row are `tries`, which its last check went on as
    /// where that is its latest.
    pub fn tried(&mut self, tries: u32) {
        self.tries = tries;
        if let Some(last) = self.latest_not_met() {
            last.tries = tries;
        }
    }

    /// Chord sent the session on with `line`, under the id `message`,
    /// after its latest check, which found it not met.
    pub fn sent_on(&mut self, message: &str, line: &str) {
        if let Some(last) = self.latest_not_met() {
            last.line = Some(message.to_string());
            last.sent = Some(line.to_string());
        }
    }

    /// The line sent after its latest check went nowhere: the try it
    /// counted is given back, from `after`, and the check keeps no line.
    pub fn line_dropped(&mut self, after: u32) {
        self.tried(after.saturating_sub(1));
        if let Some(last) = self.latest_not_met() {
            last.line = None;
            last.sent = None;
        }
    }

    /// Its last check, where no check found it met after.
    fn latest_not_met(&mut self) -> Option<&mut GoalCheck> {
        let met = self.met_check.as_ref().map(|met| (met.n, met.at));
        self.last_check
            .as_mut()
            .filter(|last| met.is_none_or(|(n, at)| (last.n, last.at) > (n, at)))
    }

    /// The user wrote to the session: its tries are counted afresh.
    pub fn user_wrote(&mut self) {
        self.count_afresh();
    }

    /// Its tries counted from none, as a fresh [`Goal::streak`].
    fn count_afresh(&mut self) {
        self.tries = 0;
        self.streak = uuid::Uuid::new_v4().to_string();
    }

    /// [`Goal::next_try`] for a goal its harness still runs, as one paused
    /// while the harness's own work on it goes on in the running turn: the
    /// pause holds no work back there, so its tries still count and stop
    /// it.
    pub fn next_running_try(&mut self, at: u64) -> Verdict {
        let paused = std::mem::replace(&mut self.paused, false);
        let verdict = self.next_try(at);
        self.paused = paused;
        verdict
    }

    /// Set or resumed in the harness's own goals at `at`, in milliseconds
    /// since the epoch: a setting of its own begins there, from what it
    /// spent so far, once the harness answers. `message` is the one that
    /// carried the command to a session, none where it went to none.
    pub fn asked_natively(&mut self, message: Option<String>, at: u64) {
        let (mut requests, replaced) = self
            .native
            .take()
            .map(|native| (native.requests, native.replaced))
            .unwrap_or_default();
        let asked = message.is_some();
        requests.extend(message);
        self.native = Some(NativeSetting {
            setting: None,
            asked,
            at,
            tokens_before: self.tokens_used,
            seconds_before: self.seconds_used,
            requests,
            replaced,
        });
    }

    /// Set in place of `before`, another setting of the goal: the commands
    /// of `before`'s, kept until the harness answered the latest of them,
    /// may still make a setting of its, which is then older than this one's.
    pub fn replacing(&mut self, before: &Goal) {
        if let Some(old) = before.native.as_ref() {
            self.carry(old.messages());
        }
    }

    /// Set after `gone` went: the commands of its kept as it went may still
    /// make a setting of its, older than this one's.
    pub fn replacing_gone(&mut self, gone: &GoalGone) {
        self.carry(gone.asked.iter());
    }

    fn carry<'a>(&mut self, messages: impl Iterator<Item = &'a String>) {
        let Some(native) = self.native.as_mut() else {
            return;
        };
        for message in messages {
            if !native.replaced.contains(message) {
                native.replaced.push(message.clone());
            }
        }
    }

    /// Whether a goal turn may start for it now: active and not paused.
    pub fn goes_on(&self) -> bool {
        !self.paused && self.status == GoalStatus::Active
    }

    /// One the harness has that Chord did not set, as the user set it in
    /// the harness's own terminal, run by the harness's own goals.
    pub fn of_harness(heard: &Heard) -> Self {
        let mut goal = Self {
            generation: uuid::Uuid::new_v4().to_string(),
            origin: GoalOrigin::Harness.into(),
            engine: GoalEngine::Native.into(),
            ..Self::default()
        };
        goal.hear(heard);
        goal
    }

    /// Whether the harness's goal `heard` is this one: the same objective,
    /// set at the same time. Any other was set or changed in the harness's
    /// own terminal.
    pub fn is(&self, heard: &Heard) -> bool {
        heard.set_at == self.set_at && heard.objective == self.objective
    }

    /// Takes what the harness has of it: its objective, standing, budget
    /// and what it spent, after what was carried. Paused, its standing is
    /// kept as it was.
    pub fn hear(&mut self, heard: &Heard) {
        if !heard.objective.trim().is_empty() {
            self.objective.clone_from(&heard.objective);
        }
        self.paused = heard.paused;
        if !heard.paused {
            self.status = heard.status.clone();
        }
        self.budget = heard
            .budget
            .map(|budget| budget.saturating_add(self.carried_tokens));
        self.tokens_used = heard.tokens_used.saturating_add(self.carried_tokens);
        self.seconds_used = heard.seconds_used.saturating_add(self.carried_seconds);
        self.set_at = heard.set_at;
        self.updated_at = heard.updated_at;
    }
}

/// The goal to keep once the harness told `heard` of its own goal, or that
/// it has none, where `kept` is the one kept. A report comes after every
/// request's answer Chord kept, so it is the harness's goal as it is now.
/// The harness's goal is the one kept where it has the same objective and
/// was set at the same time; any other is a goal set or changed in the
/// harness's own terminal, which takes the kept one's place as a fresh
/// setting. A goal run by Chord's judge, or by an engine of a later
/// version, is left as it is.
pub fn heard(kept: Option<Goal>, heard: Option<&Heard>) -> Option<Goal> {
    match (kept, heard) {
        (Some(kept), _) if kept.engine.known() != Some(GoalEngine::Native) => Some(kept),
        (Some(_), None) | (None, None) => None,
        (None, Some(heard)) => Some(Goal::of_harness(heard)),
        (Some(mut kept), Some(heard)) => {
            if kept.is(heard) {
                kept.hear(heard);
                Some(kept)
            } else {
                Some(Goal::of_harness(heard))
            }
        }
    }
}

/// The time to ask a harness for a setting of a goal at, in milliseconds
/// since the epoch: now, and later than any asked before, so that each
/// request is known by it.
pub fn asked_at() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::integrated::now_millis();
    let mut last = LAST.load(Ordering::Relaxed);
    loop {
        let at = now.max(last.saturating_add(1));
        match LAST.compare_exchange_weak(last, at, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return at,
            Err(seen) => last = seen,
        }
    }
}

/// What an engine is asked to do with a session's goal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ask {
    /// Set the goal, in place of any the session had.
    Set,
    /// Clear it.
    Clear,
    /// Start no more goal turns once the running one finishes.
    Pause,
    /// Go on with it.
    Resume,
    /// Give it the budget it has now, its total in tokens, keeping what
    /// was spent on it.
    Budget,
    /// Put back a goal Chord keeps that the engine may no longer have, as
    /// it is kept: with what was spent on it and only what is left of its
    /// budget, never a fresh one.
    Restore,
}

/// Who a goal request is about: the conversation, the harness it runs
/// on, and the integrated session running it, where one is, among the
/// integrated sessions here.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub conversation: &'a str,
    pub harness: &'a str,
    pub session: Option<&'a str>,
    pub sessions: &'a crate::integrated::Sessions,
    /// Where an engine whose answers are numbered as its reports are says
    /// which it answered with.
    pub lanes: &'a Lanes,
}

impl Target<'_> {
    /// The integrated session running the conversation, with the sessions
    /// it is among, while it is there and runs this conversation, as it
    /// said once it was ready. One not ready yet is none: it is told the
    /// goal as it is ready.
    pub fn live(&self) -> Option<(&crate::integrated::Sessions, &str)> {
        let session = self.session?;
        let runs = crate::integrated::conversation(self.sessions, session).ok()?;
        (runs == self.conversation).then_some((self.sessions, session))
    }
}

/// What runs a session's goal: a harness's own goals, or Chord's judge.
///
/// Chord asks an engine for one conversation at a time, in order: the
/// next request or report for that conversation waits until the store has
/// kept what the engine answered. An engine reports a change it makes on
/// its own, as tokens spent or a check, through the core with the goal's
/// generation, never from inside [`Engine::ask`], which Chord may call
/// while it holds the session store's lock.
pub trait Engine: Send + Sync {
    /// Which engine runs a goal set on `target`, before anything is asked
    /// of it: [`GoalEngine::Native`] where this engine runs it,
    /// [`GoalEngine::Chord`] where this session's goal goes to Chord's
    /// judge instead, as a session of a harness whose own goals are off.
    /// An error refuses a target the engine cannot take, with nothing
    /// carried out.
    fn admit(&self, target: &Target) -> Result<GoalEngine, String>;

    /// Carries out `ask` for `goal`, the goal as Chord keeps it once the
    /// request is carried out, or for a clear the goal that goes. Answers
    /// with the goal as the engine took it, which Chord keeps; it keeps
    /// the generation and engine it was given. A refusal says whether the
    /// engine may have carried out some or all of the request all the same.
    fn ask(&self, target: &Target, ask: Ask, goal: &Goal) -> Result<Goal, Refusal>;

    /// Stops the harness's own work on `goal` at once, as when it has had
    /// its tries: Chord keeps the goal. Nothing for an engine whose turns
    /// Chord starts itself.
    fn stop(&self, _target: &Target, _goal: &Goal) -> Result<(), String> {
        Ok(())
    }

    /// The command this engine sent as `message`, once: a session's answer
    /// to it is the engine's own request carried out, not a change of the
    /// user's. None for a message it did not send.
    fn sent(&self, _message: &str) -> Option<Sent> {
        None
    }

    /// Clears the harness's own goal after the session dropped a command
    /// of this engine's, as `sent` was, where Chord's goal no longer wants
    /// one running there; once for each command. Nothing for an engine
    /// that sends none.
    fn again(&self, _target: &Target, _sent: &Sent, _goal: &Goal) -> Result<(), String> {
        Ok(())
    }
}

/// Why an engine did not carry out a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
    /// The engine may have carried out some or all of the request: it
    /// failed after a first step it took, or was not heard from once the
    /// request went to it. Chord then leaves the engine with the goal it
    /// keeps. False where nothing was carried out.
    pub unsettled: bool,
    /// The goal the engine holds in place of the one the request was for,
    /// set or changed in the harness's own terminal meanwhile, as the
    /// engine has it once the request was carried out on it. Chord keeps
    /// it as a fresh setting in place of the one the request was for.
    pub replaced: Option<Box<Goal>>,
}

impl Refusal {
    /// A refusal where the engine may have carried out the request.
    pub fn unsettled(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            unsettled: true,
            replaced: None,
        }
    }

    /// A refusal of a request about a goal the engine holds `now` in
    /// place of.
    pub fn replaced(now: Goal) -> Self {
        Self {
            reason: "the goal was changed in the agent's own terminal meanwhile".into(),
            unsettled: false,
            replaced: Some(Box::new(now)),
        }
    }
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self {
            reason,
            unsettled: false,
            replaced: None,
        }
    }
}

impl From<&str> for Refusal {
    fn from(reason: &str) -> Self {
        reason.to_string().into()
    }
}

/// What a session said of its goal, in the harness's own words, which the
/// window draws as goal lines in place of the lines that carried it, and
/// which Chord keeps the goal by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum GoalSaid {
    /// The harness took `objective` as the session's goal.
    Set { objective: String },
    /// The harness would not take `objective` as a goal, for `reason`, as
    /// where its hooks are off or the folder is not trusted.
    Refused { objective: String, reason: String },
    /// The harness let its goal go: `objective`, or none where it had none.
    Cleared { objective: Option<String> },
    /// The harness's answer to being asked where its goal stands.
    Shown { text: String },
    /// A check found `objective` not met, for `reason`; work goes on.
    NotMet { objective: String, reason: String },
    /// A check found `objective` met, for `reason`, with the checks, the
    /// output tokens and the seconds this setting of it took, where the
    /// harness counts them.
    Met {
        objective: String,
        reason: String,
        #[serde(default)]
        iterations: Option<u32>,
        tokens: Option<u64>,
        seconds: Option<u64>,
    },
    /// A check found `objective` cannot be met, for `reason`, with what
    /// this setting of it took as for [`GoalSaid::Met`].
    Failed {
        objective: String,
        reason: String,
        #[serde(default)]
        iterations: Option<u32>,
        #[serde(default)]
        tokens: Option<u64>,
        #[serde(default)]
        seconds: Option<u64>,
    },
    /// As a session starts, what its harness's own record says of the
    /// goal: its last setting there and what became of it, none where the
    /// record holds none. `readable` is false where the record was there
    /// and could not be read, so it says nothing either way. `takes` is
    /// false where this version of the harness has no goals of its own.
    /// Not a line of the thread.
    Holds {
        held: Option<Held>,
        readable: bool,
        takes: bool,
    },
}

/// A harness's last setting of a goal, as its record keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Held {
    pub objective: String,
    /// When it was set, in milliseconds since the epoch, where known.
    pub at: Option<u64>,
    /// The message that carried the command that set it, where the record
    /// keeps it.
    pub by: Option<String>,
    /// The checks that found it not met since, and the last one's reason
    /// with when it was given, in milliseconds since the epoch.
    pub checks: u32,
    pub check: Option<String>,
    pub check_at: Option<u64>,
    /// The agent's message the last check followed in the record.
    pub check_after: Option<String>,
    /// The tries in a row since the user last wrote: checks that found it
    /// not met after which the agent went on working.
    pub tries: u32,
    /// What ended it, met, failed or cleared, and when, in milliseconds
    /// since the epoch; none while it goes on.
    pub ended: Option<Box<GoalSaid>>,
    pub ended_at: Option<u64>,
    /// The agent's message its end followed in the record.
    pub ended_after: Option<String>,
}

/// A command an engine sent a session for a goal request, which the
/// session answers by the message that carried it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub conversation: String,
    /// The setting of the goal the request was for.
    pub generation: String,
    pub ask: Ask,
    /// For a set or resume, when it was asked, in milliseconds since the
    /// epoch: the [`NativeSetting::at`] of the request it carries out.
    pub at: Option<u64>,
    /// Whether it is sent again for one the session dropped.
    pub again: bool,
}

/// A request an engine took, as [`Stub`] records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recorded {
    pub conversation: String,
    pub harness: String,
    pub session: Option<String>,
    pub ask: Ask,
    pub objective: String,
    pub generation: String,
}

/// An engine that records each request, the last [`Stub::KEPT`] of them,
/// and does no goal work: it takes every target and answers with the goal
/// as it was given.
pub struct Stub {
    runs: GoalEngine,
    asked: Mutex<VecDeque<Recorded>>,
}

impl Stub {
    /// How many requests it keeps.
    pub const KEPT: usize = 64;

    /// A stub that admits every target as run by `runs`.
    pub const fn new(runs: GoalEngine) -> Self {
        Self {
            runs,
            asked: Mutex::new(VecDeque::new()),
        }
    }

    /// The requests it took for `conversation`, oldest first.
    pub fn asked(&self, conversation: &str) -> Vec<Recorded> {
        self.asked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|recorded| recorded.conversation == conversation)
            .cloned()
            .collect()
    }
}

impl Engine for Stub {
    fn admit(&self, _target: &Target) -> Result<GoalEngine, String> {
        Ok(self.runs)
    }

    fn ask(&self, target: &Target, ask: Ask, goal: &Goal) -> Result<Goal, Refusal> {
        let mut kept = self
            .asked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if kept.len() == Self::KEPT {
            kept.pop_front();
        }
        kept.push_back(Recorded {
            conversation: target.conversation.to_string(),
            harness: target.harness.to_string(),
            session: target.session.map(str::to_string),
            ask,
            objective: goal.objective.clone(),
            generation: goal.generation.clone(),
        });
        Ok(goal.clone())
    }
}

/// Chord's judge, which runs the goals of a harness with none of its own,
/// and of a session whose harness's own goals are off. It takes every
/// request as given: the checks after each turn, and the lines that send a
/// session on, are [`crate::goal_loop`]'s.
pub static JUDGE: Stub = Stub::new(GoalEngine::Chord);

/// Chord's judge.
pub fn judge() -> &'static dyn Engine {
    &JUDGE
}

/// The engine that runs a goal of `engine`'s kind for `harness`: its own
/// goals where the goal is native and it has them, else Chord's judge.
/// None for an engine a later version of Chord names, which this version
/// does not run.
pub fn engine_for<'a>(
    harness: &'a dyn crate::adapter::Harness,
    engine: &Kept<GoalEngine>,
) -> Option<&'a dyn Engine> {
    match (engine.known()?, harness.goals()) {
        (GoalEngine::Native, Some(own)) => Some(own),
        _ => Some(judge()),
    }
}

/// The request that takes back `ask`, for an engine that carried it out
/// when the store then could not keep the goal.
pub fn undoing(ask: Ask) -> Ask {
    match ask {
        Ask::Set | Ask::Restore => Ask::Clear,
        Ask::Clear => Ask::Restore,
        Ask::Pause => Ask::Resume,
        Ask::Resume => Ask::Pause,
        Ask::Budget => Ask::Budget,
    }
}

/// Goal work in order, one conversation at a time: what is done for a
/// conversation waits for what is being done for it, and work for other
/// conversations goes on beside it. It also holds, per conversation, the
/// number of the latest of a harness's reports or answers Chord took, so
/// that one read before it does not undo it.
#[derive(Default)]
pub struct Lanes {
    held: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    heard: Mutex<HashMap<String, u64>>,
}

/// The try of a goal line, kept by the session store beside the goals
/// under its lock: reserved before the line goes, marked as gone once the
/// session took it, and dropped once the goal's new count of tries is
/// written. It holds the goal's setting, its count of tries, and its tries
/// before and after the line. Every write of the goal, by any Chord on the
/// store and after a restart, counts a try that went first. A reservation
/// found there was left by a Chord that stopped or failed between keeping
/// it and hearing back from the session: whether the line went is not
/// known, so it counts nothing and the goal is paused until Resume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owed {
    pub generation: String,
    #[serde(default)]
    pub streak: String,
    pub before: u32,
    pub after: u32,
    /// The session took the line. False while it is only reserved.
    #[serde(default)]
    pub went: bool,
}

/// Why a goal is paused for a reservation left beside it.
pub const UNKNOWN_LINE: &str =
    "a goal line was about to go and whether the session took it is not known";

impl Owed {
    /// The reservation of a line on `goal`, which goes from `goal` to
    /// `after`.
    pub fn of(goal: &Goal, after: &Goal) -> Self {
        Self {
            generation: goal.generation.clone(),
            streak: goal.streak.clone(),
            before: goal.tries,
            after: after.tries,
            went: false,
        }
    }

    /// The same try, the session having taken its line.
    pub fn gone(&self) -> Self {
        Self {
            went: true,
            ..self.clone()
        }
    }

    /// Whether it belongs on `goal` as it stands: the same setting and the
    /// same count of tries, still where the line left it. A count begun
    /// afresh since, or one that counted it already, is not.
    pub fn belongs(&self, goal: &Goal) -> bool {
        goal.generation == self.generation
            && goal.streak == self.streak
            && goal.tries == self.before
    }

    /// Applies it to `goal`, read under the store's lock where no line is
    /// on its way, at `now`: a try whose line went is counted, and a
    /// reservation that belongs there pauses it for [`UNKNOWN_LINE`].
    /// Says whether it changed `goal`.
    pub fn apply(&self, goal: &mut Goal, now: u64) -> bool {
        if self.went {
            self.settle(goal)
        } else if self.belongs(goal) {
            goal.pause_for_unknown_line(now)
        } else {
            false
        }
    }

    /// Counts the try on `goal` where its line went and it belongs there.
    /// Says whether it changed `goal`.
    pub fn settle(&self, goal: &mut Goal) -> bool {
        let counts = self.went && self.belongs(goal);
        if counts {
            goal.tried(self.after);
        }
        counts
    }
}

impl Lanes {
    /// Says that the goal of `conversation` was taken as the harness had it
    /// once it told `order`.
    pub fn answered(&self, conversation: &str, order: u64) {
        let mut heard = self.heard.lock().unwrap_or_else(|p| p.into_inner());
        let latest = heard.entry(conversation.to_string()).or_default();
        *latest = (*latest).max(order);
    }

    /// Runs `work` for what a harness told of `conversation`'s goal as
    /// `order`, as [`Lanes::run`] does, unless what Chord took of it since
    /// was told later. None where it was.
    pub fn hear<R>(&self, conversation: &str, order: u64, work: impl FnOnce() -> R) -> Option<R> {
        self.run(conversation, || {
            {
                let mut heard = self.heard.lock().unwrap_or_else(|p| p.into_inner());
                let latest = heard.entry(conversation.to_string()).or_default();
                if order <= *latest {
                    return None;
                }
                *latest = order;
            }
            Some(work())
        })
    }

    /// Runs `work` once nothing else runs for `conversation`.
    pub fn run<R>(&self, conversation: &str, work: impl FnOnce() -> R) -> R {
        let lane = {
            let mut held = self.held.lock().unwrap_or_else(|p| p.into_inner());
            Arc::clone(held.entry(conversation.to_string()).or_default())
        };
        let done = {
            let _turn = lane.lock().unwrap_or_else(|p| p.into_inner());
            work()
        };
        let mut held = self.held.lock().unwrap_or_else(|p| p.into_inner());
        if Arc::strong_count(&lane) == 2 {
            held.remove(conversation);
        }
        done
    }

    /// How many conversations have work running or waiting.
    #[cfg(test)]
    pub fn busy(&self) -> usize {
        self.held.lock().unwrap_or_else(|p| p.into_inner()).len()
    }
}

/// What [`GOAL_CHANGED`] carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalChanged {
    /// None for the local core; the remote host where a remote core told it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub conversation: String,
    pub goal: Goal,
}

/// What [`GOAL_CLEARED`] carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalCleared {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub conversation: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_new_goal_is_active_with_nothing_used() {
        let goal = Goal::new("  ship it  ", Some(5000), GoalEngine::Native, 7).unwrap();
        assert_eq!(goal.objective, "ship it");
        assert_eq!(goal.status, GoalStatus::Active);
        assert_eq!(goal.origin, Kept::Known(GoalOrigin::User));
        assert_eq!(goal.budget, Some(5000));
        assert_eq!((goal.tokens_used, goal.seconds_used, goal.tries), (0, 0, 0));
        assert!(!goal.paused);
        assert_eq!((goal.set_at, goal.updated_at), (7, 7));
        assert!(goal.goes_on());
    }

    #[test]
    fn an_objective_is_given_and_not_too_long() {
        assert!(Goal::new("   ", None, GoalEngine::Chord, 0).is_err());
        let longest = "x".repeat(LONGEST_OBJECTIVE);
        assert!(Goal::new(&longest, None, GoalEngine::Chord, 0).is_ok());
        assert!(Goal::new(&format!("{longest}x"), None, GoalEngine::Chord, 0).is_err());
        assert!(Goal::new("ship", Some(0), GoalEngine::Chord, 0).is_err());
    }

    /// Found not met and sent on, as an engine does when the send went
    /// through.
    fn try_again(goal: &mut Goal, reason: &str, at: u64) -> Verdict {
        goal.not_met(reason, at, &Anchor::default());
        let verdict = goal.next_try(at);
        if verdict == Verdict::GoesOn {
            goal.went_on(at);
        }
        verdict
    }

    #[test]
    fn work_goes_on_five_tries_in_a_row_then_stops() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        for try_ in 1..=MOST_TRIES {
            assert_eq!(
                try_again(&mut goal, "tests fail", u64::from(try_)),
                Verdict::GoesOn
            );
            assert_eq!(goal.tries, try_);
            assert!(goal.goes_on());
        }
        assert_eq!(try_again(&mut goal, "still failing", 9), Verdict::Stops);
        assert_eq!(goal.status, GoalStatus::Stopped);
        assert_eq!(goal.tries, MOST_TRIES);
        assert!(!goal.goes_on());
        assert_eq!(
            goal.last_check
                .as_ref()
                .map(|check| (check.reason.as_str(), check.at)),
            Some(("still failing", 9))
        );
    }

    #[test]
    fn a_check_counts_no_try_until_work_went_on() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        // A check whose work was then refused, as by a permission or a send
        // that failed, records the check and counts nothing.
        goal.not_met("tests fail", 1, &Anchor::default());
        assert_eq!(goal.next_try(1), Verdict::GoesOn);
        assert_eq!(goal.tries, 0);
        assert_eq!(
            goal.last_check
                .as_ref()
                .map(|check| (check.reason.as_str(), check.at, check.n)),
            Some(("tests fail", 1, 1))
        );
        // A paused goal's running turn that ends not met holds, and counts
        // nothing.
        goal.pause(2);
        goal.not_met("still failing", 3, &Anchor::default());
        assert_eq!(goal.next_try(3), Verdict::Holds);
        assert_eq!(goal.tries, 0);
        assert_eq!(goal.status, GoalStatus::Active);
        // One no longer active holds too.
        let mut met = Goal {
            status: GoalStatus::Met,
            ..Goal::new("ship", None, GoalEngine::Chord, 0).unwrap()
        };
        assert_eq!(met.next_try(4), Verdict::Holds);
        assert_eq!(met.status, GoalStatus::Met);
    }

    #[test]
    fn a_message_from_the_user_counts_the_tries_afresh() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        for _ in 0..MOST_TRIES {
            try_again(&mut goal, "no", 1);
        }
        goal.user_wrote();
        assert_eq!(try_again(&mut goal, "no", 2), Verdict::GoesOn);
        assert_eq!(goal.tries, 1);
    }

    /// Each count of tries has a streak of its own, so a try owed to one
    /// count lands on that count only.
    #[test]
    fn a_try_owed_to_one_count_of_tries_lands_on_that_count_only() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        assert!(!goal.streak.is_empty());
        let before = goal.clone();
        let mut after = goal.clone();
        after.went_on(1);
        let reserved = Owed::of(&before, &after);
        let owed = reserved.gone();

        // Only reserved, the line may not have gone: nothing is counted.
        let mut held = before.clone();
        assert!(reserved.belongs(&held));
        assert!(!reserved.settle(&mut held));
        assert_eq!(held.tries, 0);

        // Counted afresh by the user, then by Resume, and back at the same
        // number: the owed try is not laid over it.
        for afresh in [Goal::user_wrote as fn(&mut Goal), |goal| {
            goal.resume(2);
        }] {
            let streak = goal.streak.clone();
            goal.tries = 1;
            afresh(&mut goal);
            assert_ne!(goal.streak, streak);
            assert!(!owed.settle(&mut goal));
            assert_eq!(goal.tries, 0);
        }

        // On the count it belongs to, it is counted once.
        let mut same = before.clone();
        assert!(owed.settle(&mut same));
        assert_eq!(same.tries, 1);
        assert!(!owed.settle(&mut same));
        assert_eq!(same.tries, 1);
    }

    #[test]
    fn pause_keeps_the_goal_and_resume_goes_on_with_it() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        assert!(goal.pause(3));
        assert!(!goal.pause(4));
        assert!(goal.paused);
        assert_eq!(goal.status, GoalStatus::Active);
        assert!(!goal.goes_on());
        assert!(goal.resume(5));
        assert!(goal.goes_on());
        assert!(!goal.resume(6));
        assert_eq!(goal.updated_at, 5);
    }

    #[test]
    fn resume_takes_up_a_goal_stopped_after_its_tries() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        for _ in 0..=MOST_TRIES {
            try_again(&mut goal, "no", 1);
        }
        assert_eq!(goal.status, GoalStatus::Stopped);
        assert!(goal.resume(2));
        assert_eq!(goal.status, GoalStatus::Active);
        assert_eq!(goal.tries, 0);
    }

    #[test]
    fn resume_leaves_a_met_or_stuck_goal_as_it_is() {
        for status in [GoalStatus::Met, GoalStatus::Stuck] {
            let mut goal = Goal {
                status: status.clone(),
                paused: true,
                ..Goal::default()
            };
            assert!(goal.resume(1));
            assert_eq!(goal.status, status);
        }
    }

    #[test]
    fn a_kept_goal_reads_with_every_field_defaulted() {
        let goal: Goal = serde_json::from_value(json!({ "objective": "ship" })).unwrap();
        assert_eq!(
            goal,
            Goal {
                objective: "ship".into(),
                ..Goal::default()
            }
        );
        assert_eq!(goal.engine, Kept::Known(GoalEngine::Chord));
        assert_eq!(goal.generation, "");
        let empty: Goal = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, Goal::default());
    }

    #[test]
    fn a_goal_a_later_version_kept_reads_and_writes_back_what_it_does_not_know() {
        let kept = json!({
            "objective": "ship",
            "generation": "g1",
            "status": "waitsForReview",
            "origin": "workflow",
            "engine": "remote",
            "lastCheck": { "reason": "no", "at": 3, "judge": { "model": "small" } },
            "tries": 2,
            "reviewer": { "name": "lead" },
        });
        let goal: Goal = serde_json::from_value(kept.clone()).unwrap();
        assert_eq!(goal.status, GoalStatus::Other("waitsForReview".into()));
        assert_eq!(goal.origin, Kept::Other(json!("workflow")));
        assert_eq!(goal.engine, Kept::Other(json!("remote")));
        assert_eq!(goal.engine.known(), None);
        assert_eq!(goal.tries, 2);
        assert_eq!(goal.last_check.as_ref().unwrap().reason, "no");
        // Written back, every value it does not know is as it was.
        let written = serde_json::to_value(&goal).unwrap();
        for field in [
            "status",
            "origin",
            "engine",
            "lastCheck",
            "reviewer",
            "generation",
        ] {
            assert_eq!(written[field], kept[field], "{field}");
        }
    }

    #[test]
    fn a_goal_is_written_in_the_window_s_words() {
        let goal = Goal {
            generation: "g1".into(),
            streak: "s1".into(),
            last_check: Some(GoalCheck::new("tests fail", 4)),
            status: GoalStatus::BudgetSpent,
            ..Goal::new("ship", Some(10), GoalEngine::Native, 1).unwrap()
        };
        assert_eq!(
            serde_json::to_value(&goal).unwrap(),
            json!({
                "objective": "ship",
                "generation": "g1",
                "status": "budgetSpent",
                "origin": "user",
                "engine": "native",
                "budget": 10,
                "tokensUsed": 0,
                "secondsUsed": 0,
                "lastCheck": { "reason": "tests fail", "at": 4 },
                "tries": 0,
                "streak": "s1",
                "paused": false,
                "setAt": 1,
                "updatedAt": 1,
            })
        );
        assert_eq!(
            serde_json::to_value(GoalStatus::WaitsForLimit).unwrap(),
            json!("waitsForLimit")
        );
    }

    #[test]
    fn each_setting_of_a_goal_has_its_own_generation() {
        let first = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        let again = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        assert!(!first.generation.is_empty());
        assert_ne!(first.generation, again.generation);
    }

    #[test]
    fn the_stub_records_each_request_and_keeps_only_the_last() {
        let stub = Stub::new(GoalEngine::Native);
        let goal = Goal::new("ship", None, GoalEngine::Native, 0).unwrap();
        let sessions = crate::integrated::Sessions::default();
        let lanes = Lanes::default();
        let target = |conversation| Target {
            conversation,
            harness: "codex",
            session: Some("s1"),
            sessions: &sessions,
            lanes: &lanes,
        };
        assert_eq!(stub.admit(&target("c1")), Ok(GoalEngine::Native));
        assert_eq!(
            Stub::new(GoalEngine::Chord).admit(&target("c1")),
            Ok(GoalEngine::Chord)
        );
        for ask in [Ask::Set, Ask::Pause, Ask::Resume, Ask::Clear] {
            assert_eq!(stub.ask(&target("c1"), ask, &goal).unwrap(), goal);
        }
        let asks: Vec<Ask> = stub.asked("c1").iter().map(|r| r.ask).collect();
        assert_eq!(asks, [Ask::Set, Ask::Pause, Ask::Resume, Ask::Clear]);
        assert_eq!(stub.asked("c1")[0].generation, goal.generation);
        assert!(stub.asked("c2").is_empty());
        for _ in 0..Stub::KEPT {
            stub.ask(&target("c2"), Ask::Set, &goal).unwrap();
        }
        assert!(stub.asked("c1").is_empty());
        assert_eq!(stub.asked("c2").len(), Stub::KEPT);
    }

    #[test]
    fn each_request_has_one_that_takes_it_back() {
        for ask in [Ask::Clear, Ask::Pause, Ask::Resume, Ask::Restore] {
            assert_ne!(undoing(ask), ask);
            assert_eq!(undoing(undoing(ask)), ask);
        }
        // A set is taken back as a restore is: the goal goes.
        assert_eq!(undoing(Ask::Set), Ask::Clear);
        // A change of budget is taken back by the budget before it.
        assert_eq!(undoing(Ask::Budget), Ask::Budget);
    }

    #[test]
    fn a_budget_raised_keeps_what_was_spent_and_the_goal_goes_on() {
        let mut goal = Goal {
            tokens_used: 200_000,
            seconds_used: 60,
            tries: 2,
            status: GoalStatus::BudgetSpent,
            ..Goal::new("ship", Some(200_000), GoalEngine::Native, 1).unwrap()
        };
        let before = goal.clone();
        assert!(goal.budgeted(Some(400_000), 9).unwrap());
        assert_eq!(goal.budget, Some(400_000));
        assert_eq!(goal.budget_left(), Some(200_000));
        assert_eq!(goal.status, GoalStatus::Active);
        assert_eq!(
            (&goal.generation, goal.tokens_used, goal.seconds_used),
            (&before.generation, 200_000, 60)
        );
        assert_eq!((goal.tries, goal.set_at, goal.updated_at), (2, 1, 9));
        // The same budget again changes nothing.
        assert!(!goal.budgeted(Some(400_000), 10).unwrap());
        assert_eq!(goal.updated_at, 9);
        // No limit is more than any spent.
        assert!(goal.budgeted(None, 11).unwrap());
        assert_eq!(goal.budget, None);
    }

    /// The goal as a write of it after `change` keeps it, with its checks
    /// recorded in `log` as the store records them.
    fn written(log: &mut Vec<Checked>, before: &Goal, change: impl FnOnce(&mut Goal)) -> Goal {
        let mut after = before.clone();
        change(&mut after);
        record_checks(log, Some(before), &after);
        after
    }

    fn at(after: &str, ms: u64) -> Anchor {
        Anchor {
            after: Some(after.to_string()),
            ms: Some(ms),
        }
    }

    #[test]
    fn each_check_is_kept_with_its_anchor_tries_and_the_line_after_it() {
        let mut log = Vec::new();
        let goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        let goal = written(&mut log, &goal, |goal| {
            goal.not_met("no tests", 10, &at("b1", 10_200))
        });
        let goal = written(&mut log, &goal, |goal| {
            goal.went_on(11);
            goal.sent_on("m1", "Keep working");
        });
        // The same words in the same second are another check.
        let goal = written(&mut log, &goal, |goal| {
            goal.not_met("no tests", 10, &at("b2", 10_900))
        });
        // A write that changes no check records none.
        let goal = written(&mut log, &goal, |goal| goal.tokens_used = 5);
        let goal = written(&mut log, &goal, |goal| {
            goal.found_met(30, &at("b3", 30_000))
        });
        let seen: Vec<_> = log
            .iter()
            .map(|check| {
                (
                    check.n,
                    check.met,
                    check.reason.as_str(),
                    check.after.as_deref(),
                    check.ms,
                    check.tries,
                    check.line.as_deref(),
                    check.sent.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    1,
                    false,
                    "no tests",
                    Some("b1"),
                    Some(10_200),
                    1,
                    Some("m1"),
                    Some("Keep working")
                ),
                (
                    2,
                    false,
                    "no tests",
                    Some("b2"),
                    Some(10_900),
                    0,
                    None,
                    None
                ),
                (3, true, "", Some("b3"), Some(30_000), 0, None, None),
            ]
        );
        assert!(log
            .iter()
            .all(|check| check.engine == Kept::Known(GoalEngine::Chord)
                && check.generation == goal.generation));
        // A try counted after a met check changes no check.
        let kept = log.clone();
        written(&mut log, &goal, |goal| goal.went_on(31));
        assert_eq!(log, kept);
        // Set again, the checks before stay, and the new setting adds its
        // own from one.
        let again = Goal::new("ship", None, GoalEngine::Chord, 40).unwrap();
        let again = written(&mut log, &goal, |kept| *kept = again.clone());
        written(&mut log, &again, |goal| {
            goal.not_met("none", 41, &Anchor::default())
        });
        assert_eq!(log.len(), 4);
        assert_eq!(
            (log[3].n, log[3].generation.as_str()),
            (1, again.generation.as_str())
        );
    }

    #[test]
    fn a_line_that_went_nowhere_gives_its_try_back_and_is_not_kept() {
        let mut log = Vec::new();
        let goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        let goal = written(&mut log, &goal, |goal| {
            goal.not_met("no tests", 10, &Anchor::default());
            goal.went_on(10);
            goal.sent_on("m1", "Keep working");
        });
        assert_eq!((log[0].tries, log[0].line.as_deref()), (1, Some("m1")));
        let goal = written(&mut log, &goal, |goal| goal.line_dropped(1));
        assert_eq!(goal.tries, 0);
        assert_eq!(
            (log[0].tries, &log[0].line, &log[0].sent),
            (0, &None, &None)
        );
    }

    #[test]
    fn a_goal_that_arrives_checked_or_met_records_them_once() {
        let mut goal = Goal::new("ship", None, GoalEngine::Native, 1).unwrap();
        goal.not_met("no tests", 10, &Anchor::default());
        goal.found_met(20, &Anchor::default());
        let mut log = Vec::new();
        assert!(record_checks(&mut log, None, &goal));
        assert_eq!(log.len(), 2);
        assert!(!record_checks(&mut log, None, &goal));
        // In place of another setting, it is new there too.
        let other = Goal::new("other", None, GoalEngine::Native, 0).unwrap();
        let mut fresh = Vec::new();
        record_checks(&mut fresh, Some(&other), &goal);
        assert_eq!(fresh, log);
        // Checks dropped since are not taken up again by a write that
        // changes none of them.
        let mut dropped = Vec::new();
        assert!(!record_checks(&mut dropped, Some(&goal), &goal));
        assert!(dropped.is_empty());
    }

    #[test]
    fn a_goal_its_harness_reports_met_without_a_check_records_none() {
        let mut log = Vec::new();
        let goal = Goal::new("ship", None, GoalEngine::Native, 1).unwrap();
        let goal = written(&mut log, &goal, |goal| {
            goal.status = GoalStatus::Met;
            goal.updated_at = 20;
        });
        assert!(log.is_empty());
        assert!(!record_checks(&mut log, None, &goal));
        assert!(log.is_empty());
    }

    #[test]
    fn the_kept_checks_are_bounded_by_count_and_size_and_lines_sent() {
        let mut log = Vec::new();
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        for at in 0..(CHECKS_KEPT as u64 + 3) {
            goal = written(&mut log, &goal, |goal| {
                goal.not_met(&format!("r{at}"), at, &Anchor::default());
                goal.went_on(at);
                goal.sent_on(&format!("m{at}"), &format!("line {at}"));
            });
        }
        assert_eq!(log.len(), CHECKS_KEPT);
        assert_eq!(log[0].reason, "r3");
        let sent = log.iter().filter(|check| check.sent.is_some()).count();
        assert_eq!(sent, MOST_TRIES as usize);
        assert!(log.iter().all(|check| check.line.is_some()));
        // Long words drop the oldest until they fit.
        let long = "x".repeat(crate::judge::REASON_MOST);
        for at in 0..CHECKS_KEPT as u64 {
            goal = written(&mut log, &goal, |goal| {
                goal.not_met(&long, 100 + at, &Anchor::default());
                goal.sent_on("m", &"y".repeat(1200));
            });
        }
        let size: usize = log.iter().map(Checked::size).sum();
        assert!(size <= CHECKS_BYTES, "{size}");
        assert!(log.len() < CHECKS_KEPT);
        assert_eq!(log.last().unwrap().at, 100 + CHECKS_KEPT as u64 - 1);
    }

    #[test]
    fn the_checks_of_a_goal_no_longer_active_lapse_after_a_while() {
        let mut log = Vec::new();
        let goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        let goal = written(&mut log, &goal, |goal| {
            goal.not_met("no", 100, &Anchor::default())
        });
        let later = 100 + CHECKS_LINGER + 1;
        assert!(!checks_lapsed(&log, Some(&goal), later));
        let mut met = goal.clone();
        met.found_met(100, &Anchor::default());
        assert!(!checks_lapsed(&log, Some(&met), 100 + CHECKS_LINGER));
        assert!(checks_lapsed(&log, Some(&met), later));
        assert!(checks_lapsed(&log, None, later));
    }

    #[test]
    fn a_goal_paused_for_a_line_not_known_to_have_gone_keeps_that_as_a_check() {
        let goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        let mut after = goal.clone();
        after.tries = 1;
        let owed = Owed::of(&goal, &after);
        let mut kept = goal.clone();
        assert!(owed.apply(&mut kept, 9));
        let check = kept.last_check.as_ref().unwrap();
        assert_eq!((check.reason.as_str(), check.n), (UNKNOWN_LINE, 1));
        // The line known to have gone counts its try on the check.
        let mut kept = goal.clone();
        kept.not_met("no tests", 5, &Anchor::default());
        assert!(owed.gone().settle(&mut kept));
        assert_eq!((kept.tries, kept.last_check.unwrap().tries), (1, 1));
    }

    #[test]
    fn a_goal_s_checks_and_judge_are_written_in_the_window_s_words() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        goal.judge = Some(Judged {
            model: "Haiku".into(),
            harness: "claude-code".into(),
            ..Judged::default()
        });
        let mut log = Vec::new();
        let goal = written(&mut log, &goal, |goal| {
            goal.not_met("no tests", 10, &at("b", 10_500))
        });
        let generation = goal.generation.clone();
        assert_eq!(
            serde_json::to_value(&log).unwrap(),
            json!([{ "generation": generation, "n": 1, "at": 10, "ms": 10_500, "met": false,
                     "reason": "no tests", "engine": "chord", "tries": 0, "after": "b" }])
        );
        let written = serde_json::to_value(&goal).unwrap();
        assert_eq!(
            written["judge"],
            json!({ "model": "Haiku", "harness": "claude-code" })
        );
        // Read back as it was written, by this version and with fields a
        // later one adds.
        let mut later = serde_json::to_value(&log).unwrap();
        later[0]["verdictBy"] = json!("panel");
        let read: Vec<Checked> = serde_json::from_value(later.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), later);
    }

    #[test]
    fn a_budget_at_or_below_what_was_spent_is_refused() {
        let mut goal = Goal {
            tokens_used: 1000,
            ..Goal::new("ship", Some(5000), GoalEngine::Native, 0).unwrap()
        };
        for budget in [0, 999, 1000] {
            assert_eq!(
                goal.budgeted(Some(budget), 1).unwrap_err(),
                format!("a budget of {budget} tokens is not more than the 1000 spent on the goal")
            );
        }
        assert_eq!(goal.budget, Some(5000));
        // Lowered above what was spent, it is taken.
        assert!(goal.budgeted(Some(1001), 2).unwrap());
        assert_eq!(goal.status, GoalStatus::Active);
    }

    /// What a harness tells of its goal, set at `set_at`.
    fn told(objective: &str, set_at: u64) -> Heard {
        Heard {
            objective: objective.into(),
            status: GoalStatus::Active,
            paused: false,
            budget: Some(900),
            tokens_used: 40,
            seconds_used: 5,
            set_at,
            updated_at: set_at + 5,
        }
    }

    /// A goal Chord set at `set_at`, run by the harness's own goals.
    fn native(objective: &str, set_at: u64) -> Goal {
        Goal::new(objective, None, GoalEngine::Native, set_at).unwrap()
    }

    #[test]
    fn what_a_harness_tells_of_its_goal_lands_on_the_goal_it_is() {
        let kept = native("ship", 100);
        // The same setting takes what the harness spent.
        let same = heard(Some(kept.clone()), Some(&told("ship", 100))).unwrap();
        assert_eq!(same.generation, kept.generation);
        assert_eq!((same.tokens_used, same.seconds_used), (40, 5));
        assert_eq!((same.budget, same.updated_at), (Some(900), 105));
        assert_eq!(same.origin, Kept::Known(GoalOrigin::User));
        // Codex keeps a goal's creation time when its objective is changed
        // in the terminal: that is a goal of the harness's own, a fresh
        // setting with what the harness spent and none of Chord's tries.
        let tried = Goal {
            tries: 3,
            ..kept.clone()
        };
        let edited = heard(Some(tried), Some(&told("ship it", 100))).unwrap();
        assert_ne!(edited.generation, kept.generation);
        assert_eq!(edited.origin, Kept::Known(GoalOrigin::Harness));
        assert_eq!(edited.engine, Kept::Known(GoalEngine::Native));
        assert_eq!((edited.objective.as_str(), edited.tries), ("ship it", 0));
        assert_eq!((edited.tokens_used, edited.set_at), (40, 100));
        // So is the same objective set again there, and another one, set
        // later or earlier.
        for (objective, set_at) in [("ship", 300), ("other", 300), ("older", 50)] {
            let replaced = heard(Some(kept.clone()), Some(&told(objective, set_at))).unwrap();
            assert_ne!(replaced.generation, kept.generation, "{objective}");
            assert_eq!(replaced.origin, Kept::Known(GoalOrigin::Harness));
            assert_eq!(
                (replaced.objective.as_str(), replaced.set_at),
                (objective, set_at)
            );
        }
        // A harness with no goal clears the kept one.
        assert_eq!(heard(Some(kept), None), None);
        // One told where none is kept is the harness's own.
        let own = heard(None, Some(&told("own", 10))).unwrap();
        assert_eq!(own.origin, Kept::Known(GoalOrigin::Harness));
        assert!(!own.generation.is_empty());
        assert_eq!(heard(None, None), None);
    }

    #[test]
    fn what_a_harness_tells_leaves_a_goal_it_does_not_run() {
        let judged = Goal::new("ship", None, GoalEngine::Chord, 100).unwrap();
        let later = Goal {
            engine: Kept::Other(json!("remote")),
            ..native("ship", 100)
        };
        for kept in [judged, later] {
            assert_eq!(
                heard(Some(kept.clone()), Some(&told("other", 300))),
                Some(kept.clone())
            );
            assert_eq!(heard(Some(kept.clone()), None), Some(kept));
        }
    }

    #[test]
    fn what_was_spent_on_a_goal_put_back_is_carried() {
        let goal = Goal {
            tokens_used: 900,
            seconds_used: 60,
            ..Goal::new("ship", Some(1000), GoalEngine::Native, 100).unwrap()
        };
        assert_eq!(goal.budget_left(), Some(100));
        let mut put_back = goal.carried();
        // The harness has it with nothing spent and what was left.
        put_back.hear(&Heard {
            budget: Some(100),
            tokens_used: 30,
            seconds_used: 5,
            ..told("ship", 200)
        });
        assert_eq!((put_back.tokens_used, put_back.seconds_used), (930, 65));
        assert_eq!(
            (put_back.budget, put_back.budget_left()),
            (Some(1000), Some(70))
        );
        assert_eq!(put_back.generation, goal.generation);
        // Carried is kept with it, and read back.
        let kept: Goal = serde_json::from_value(serde_json::to_value(&put_back).unwrap()).unwrap();
        assert_eq!(kept, put_back);
        // A goal with none carried writes no such field.
        let fresh = serde_json::to_value(&goal).unwrap();
        assert!(fresh.get("carriedTokens").is_none(), "{fresh}");
        assert_eq!(
            Goal::new("ship", None, GoalEngine::Native, 0)
                .unwrap()
                .budget_left(),
            None
        );
    }

    #[test]
    fn a_goal_the_harness_paused_keeps_its_standing() {
        let mut goal = Goal {
            status: GoalStatus::Met,
            ..native("ship", 100)
        };
        goal.hear(&Heard {
            paused: true,
            ..told("ship", 100)
        });
        assert!(goal.paused);
        assert_eq!(goal.status, GoalStatus::Met);
        goal.hear(&Heard {
            status: GoalStatus::Stuck,
            ..told("ship", 100)
        });
        assert!(!goal.paused);
        assert_eq!(goal.status, GoalStatus::Stuck);
        // An objective told empty leaves the one kept.
        goal.hear(&told("", 100));
        assert_eq!(goal.objective, "ship");
    }

    #[test]
    fn goal_news_told_before_what_chord_took_is_passed_over() {
        let lanes = Lanes::default();
        assert_eq!(lanes.hear("c1", 1, || 1), Some(1));
        // A request's answer read as 5: a report read before it, an echo
        // of the request or older news, is passed over, however late it
        // comes; one read after it is kept.
        lanes.answered("c1", 5);
        assert_eq!(lanes.hear("c1", 4, || 2), None);
        assert_eq!(lanes.hear("c1", 6, || 3), Some(3));
        // As is one read before the one last kept.
        assert_eq!(lanes.hear("c1", 6, || 4), None);
        // An answer read before what was kept changes nothing.
        lanes.answered("c1", 2);
        assert_eq!(lanes.hear("c1", 7, || 5), Some(5));
        // Another conversation's numbers are its own.
        assert_eq!(lanes.hear("c2", 3, || 6), Some(6));
        assert_eq!(lanes.busy(), 0);
    }

    #[test]
    fn work_for_a_conversation_waits_for_the_work_before_it() {
        let lanes = Arc::new(Lanes::default());
        let order = Arc::new(Mutex::new(Vec::new()));
        let (entered, wait_entered) = std::sync::mpsc::channel();
        let (release, wait_release) = std::sync::mpsc::channel::<()>();
        let first = {
            let (lanes, order) = (Arc::clone(&lanes), Arc::clone(&order));
            std::thread::spawn(move || {
                lanes.run("c1", || {
                    entered.send(()).unwrap();
                    wait_release.recv().unwrap();
                    order.lock().unwrap().push("first");
                })
            })
        };
        wait_entered.recv().unwrap();
        // Another conversation is not held up.
        lanes.run("c2", || order.lock().unwrap().push("other"));
        let second = {
            let (lanes, order) = (Arc::clone(&lanes), Arc::clone(&order));
            std::thread::spawn(move || lanes.run("c1", || order.lock().unwrap().push("second")))
        };
        release.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        assert_eq!(*order.lock().unwrap(), ["other", "first", "second"]);
        assert_eq!(lanes.busy(), 0);
    }
}
