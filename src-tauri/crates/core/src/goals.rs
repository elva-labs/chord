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
//! Chord caps goal work at [`MOST_TRIES`] tries in a row without a message
//! from the user. A try is each time the goal was found not met and work
//! went on, so the cap stops every engine at the same point. A check that
//! finds it not met is recorded apart from the try, which is counted only
//! once work did go on.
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
    /// A standing a later version of Chord wrote, kept as it was.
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
    /// Fields a later version of Chord wrote.
    #[serde(flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl GoalCheck {
    pub fn new(reason: &str, at: u64) -> Self {
        Self {
            reason: reason.to_string(),
            at,
            extra: BTreeMap::new(),
        }
    }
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
    /// The last check that found it not met. None before one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_check: Option<GoalCheck>,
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
    /// When it was set, in seconds since the epoch.
    pub set_at: u64,
    /// When it last changed, in seconds since the epoch.
    pub updated_at: u64,
    /// Fields a later version of Chord wrote.
    #[serde(flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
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
            self.last_check = Some(GoalCheck::new(UNKNOWN_LINE, now));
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

    /// Found not met at `at`, for `reason`. Records the check and nothing
    /// more: a check, paused or not, counts no try.
    pub fn not_met(&mut self, reason: &str, at: u64) {
        self.last_check = Some(GoalCheck::new(reason, at));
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
        self.tries = self.tries.saturating_add(1);
        self.updated_at = at;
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

    /// Whether a goal turn may start for it now: active and not paused.
    pub fn goes_on(&self) -> bool {
        !self.paused && self.status == GoalStatus::Active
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
}

/// Who a goal request is about: the conversation, the harness it runs
/// on, and the integrated session running it, where one is.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub conversation: &'a str,
    pub harness: &'a str,
    pub session: Option<&'a str>,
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
    /// the generation and engine it was given. An error refuses the
    /// request with nothing carried out.
    fn ask(&self, target: &Target, ask: Ask, goal: &Goal) -> Result<Goal, String>;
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

    fn ask(&self, target: &Target, ask: Ask, goal: &Goal) -> Result<Goal, String> {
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

/// The engine Codex's and Claude Code's own goals go through: a stub.
pub static NATIVE: Stub = Stub::new(GoalEngine::Native);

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
        Ask::Set => Ask::Clear,
        Ask::Clear => Ask::Set,
        Ask::Pause => Ask::Resume,
        Ask::Resume => Ask::Pause,
    }
}

/// Goal work in order, one conversation at a time: what is done for a
/// conversation waits for what is being done for it, and work for other
/// conversations goes on beside it.
#[derive(Default)]
pub struct Lanes {
    held: Mutex<HashMap<String, Arc<Mutex<()>>>>,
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
            goal.tries = self.after;
        }
        counts
    }
}

impl Lanes {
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
        goal.not_met(reason, at);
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
        assert_eq!(goal.last_check, Some(GoalCheck::new("still failing", 9)));
    }

    #[test]
    fn a_check_counts_no_try_until_work_went_on() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        // A check whose work was then refused, as by a permission or a send
        // that failed, records the check and counts nothing.
        goal.not_met("tests fail", 1);
        assert_eq!(goal.next_try(1), Verdict::GoesOn);
        assert_eq!(goal.tries, 0);
        assert_eq!(goal.last_check, Some(GoalCheck::new("tests fail", 1)));
        // A paused goal's running turn that ends not met holds, and counts
        // nothing.
        goal.pause(2);
        goal.not_met("still failing", 3);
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
        let target = |conversation| Target {
            conversation,
            harness: "codex",
            session: Some("s1"),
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
        for ask in [Ask::Set, Ask::Clear, Ask::Pause, Ask::Resume] {
            assert_ne!(undoing(ask), ask);
            assert_eq!(undoing(undoing(ask)), ask);
        }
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
