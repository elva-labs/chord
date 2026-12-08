//! A session's goal: what the session keeps working towards until it is
//! met, the same for every harness.
//!
//! Chord owns the goal. It is kept with the conversation in the session
//! store, so it survives a resume and a restart of Chord, and every change
//! to it is told to the window as [`GOAL_CHANGED`] or [`GOAL_CLEARED`].
//! Who runs it is the harness's to say, in its description: the harness's
//! own goals where it has them, else Chord's judge. Either is an [`Engine`],
//! which a set, clear, pause or resume is handed to before the store keeps
//! it.
//!
//! Chord caps goal work at [`MOST_TRIES`] tries in a row without a message
//! from the user. A try is each time the goal was found not met and work
//! went on, so the cap stops every engine at the same point.
//!
//! Every field of a kept goal defaults on read and fields it does not know
//! are kept through writes, so the store is read by the version before and
//! the one after.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

use serde::{Deserialize, Deserializer, Serialize};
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

/// The last time a goal was checked and found not met, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GoalCheck {
    /// Why it is not met yet, as the judge said.
    pub reason: String,
    /// When, in seconds since the epoch.
    pub at: u64,
}

/// A session's goal as Chord keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Goal {
    /// What the session works towards.
    pub objective: String,
    pub status: GoalStatus,
    #[serde(deserialize_with = "or_default")]
    pub origin: GoalOrigin,
    /// Who runs it, taken from the harness when the goal was set. One a
    /// later version names that this one does not know is run by Chord.
    #[serde(deserialize_with = "or_default")]
    pub engine: GoalEngine,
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
    /// The user paused it: the running turn finishes and no more goal
    /// turns start until Resume.
    pub paused: bool,
    /// When it was set, in seconds since the epoch.
    pub set_at: u64,
    /// When it last changed, in seconds since the epoch.
    pub updated_at: u64,
    /// Fields a later version of Chord wrote.
    #[serde(flatten, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// A value of `T`, or its default where it holds one `T` does not know.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// What a check that found the goal not met leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Work goes on, as one more try.
    GoesOn,
    /// It had its tries in a row and stops.
    Stops,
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
            engine,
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

    /// Resumed by the user at `now`: no longer paused, its tries counted
    /// afresh, and one that stopped after its tries active again. Says
    /// whether that changed it.
    pub fn resume(&mut self, now: u64) -> bool {
        let stopped = self.status == GoalStatus::Stopped;
        if !self.paused && !stopped && self.tries == 0 {
            return false;
        }
        self.paused = false;
        self.tries = 0;
        if stopped {
            self.status = GoalStatus::Active;
        }
        self.updated_at = now;
        true
    }

    /// Found not met at `at`, for `reason`: one more try where it has
    /// tries left, else it stops.
    pub fn not_met(&mut self, reason: &str, at: u64) -> Verdict {
        self.last_check = Some(GoalCheck {
            reason: reason.to_string(),
            at,
        });
        self.updated_at = at;
        if self.tries < MOST_TRIES {
            self.tries += 1;
            Verdict::GoesOn
        } else {
            self.status = GoalStatus::Stopped;
            Verdict::Stops
        }
    }

    /// The user wrote to the session: its tries are counted afresh.
    pub fn user_wrote(&mut self) {
        self.tries = 0;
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

/// A request to an engine, with the goal as Chord keeps it once the
/// request is carried out; for a clear, the goal that goes.
pub struct Asked<'a> {
    /// The conversation the goal belongs to.
    pub conversation: &'a str,
    /// The harness the conversation runs on.
    pub harness: &'a str,
    /// The integrated session running the conversation, where one is.
    pub session: Option<&'a str>,
    pub ask: Ask,
    pub goal: &'a Goal,
}

/// What runs a session's goal: a harness's own goals, or Chord's judge.
/// It carries out each request before Chord keeps the goal, and an error
/// refuses the request with the goal as it was.
pub trait Engine: Send + Sync {
    fn ask(&self, asked: &Asked) -> Result<(), String>;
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
}

/// An engine that carries out nothing: it records each request, the last
/// [`Stub::KEPT`] of them, and leaves the goal to the store. It stands in
/// for every engine whose harness side is not built.
pub struct Stub {
    asked: Mutex<VecDeque<Recorded>>,
}

impl Stub {
    /// How many requests it keeps.
    pub const KEPT: usize = 64;

    pub const fn new() -> Self {
        Self {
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

impl Default for Stub {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine for Stub {
    fn ask(&self, asked: &Asked) -> Result<(), String> {
        let mut kept = self
            .asked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if kept.len() == Self::KEPT {
            kept.pop_front();
        }
        kept.push_back(Recorded {
            conversation: asked.conversation.to_string(),
            harness: asked.harness.to_string(),
            session: asked.session.map(str::to_string),
            ask: asked.ask,
            objective: asked.goal.objective.clone(),
        });
        Ok(())
    }
}

/// The engine every harness's goals go through until its own is built.
pub static STUB: Stub = Stub::new();

/// Chord's judge, which runs the goals of a harness with none of its own.
pub fn judge() -> &'static dyn Engine {
    &STUB
}

/// The engine that runs a goal of `engine`'s kind for `harness`: its own
/// goals where the goal is native and it has them, else Chord's judge.
pub fn engine_for(harness: &dyn crate::adapter::Harness, engine: GoalEngine) -> &dyn Engine {
    match (engine, harness.goals()) {
        (GoalEngine::Native, Some(own)) => own,
        _ => judge(),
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
        assert_eq!(goal.origin, GoalOrigin::User);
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

    #[test]
    fn work_goes_on_five_tries_in_a_row_then_stops() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        for try_ in 1..=MOST_TRIES {
            assert_eq!(goal.not_met("tests fail", u64::from(try_)), Verdict::GoesOn);
            assert_eq!(goal.tries, try_);
            assert!(goal.goes_on());
        }
        assert_eq!(goal.not_met("still failing", 9), Verdict::Stops);
        assert_eq!(goal.status, GoalStatus::Stopped);
        assert_eq!(goal.tries, MOST_TRIES);
        assert!(!goal.goes_on());
        assert_eq!(
            goal.last_check,
            Some(GoalCheck {
                reason: "still failing".into(),
                at: 9
            })
        );
    }

    #[test]
    fn a_message_from_the_user_counts_the_tries_afresh() {
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        for _ in 0..MOST_TRIES {
            goal.not_met("no", 1);
        }
        goal.user_wrote();
        assert_eq!(goal.not_met("no", 2), Verdict::GoesOn);
        assert_eq!(goal.tries, 1);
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
            goal.not_met("no", 1);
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
        assert_eq!(goal.engine, GoalEngine::Chord);
        let empty: Goal = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, Goal::default());
    }

    #[test]
    fn a_goal_a_later_version_kept_reads_and_writes_back_what_it_does_not_know() {
        let kept = json!({
            "objective": "ship",
            "status": "waitsForReview",
            "origin": "workflow",
            "engine": "remote",
            "tries": 2,
            "reviewer": { "name": "lead" },
        });
        let goal: Goal = serde_json::from_value(kept).unwrap();
        assert_eq!(goal.status, GoalStatus::Other("waitsForReview".into()));
        assert_eq!(goal.origin, GoalOrigin::User);
        assert_eq!(goal.engine, GoalEngine::Chord);
        assert_eq!(goal.tries, 2);
        let written = serde_json::to_value(&goal).unwrap();
        assert_eq!(written["status"], json!("waitsForReview"));
        assert_eq!(written["reviewer"], json!({ "name": "lead" }));
    }

    #[test]
    fn a_goal_is_written_in_the_window_s_words() {
        let goal = Goal {
            last_check: Some(GoalCheck {
                reason: "tests fail".into(),
                at: 4,
            }),
            status: GoalStatus::BudgetSpent,
            ..Goal::new("ship", Some(10), GoalEngine::Native, 1).unwrap()
        };
        assert_eq!(
            serde_json::to_value(&goal).unwrap(),
            json!({
                "objective": "ship",
                "status": "budgetSpent",
                "origin": "user",
                "engine": "native",
                "budget": 10,
                "tokensUsed": 0,
                "secondsUsed": 0,
                "lastCheck": { "reason": "tests fail", "at": 4 },
                "tries": 0,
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
    fn the_stub_records_each_request_and_keeps_only_the_last() {
        let stub = Stub::new();
        let goal = Goal::new("ship", None, GoalEngine::Chord, 0).unwrap();
        for ask in [Ask::Set, Ask::Pause, Ask::Resume, Ask::Clear] {
            stub.ask(&Asked {
                conversation: "c1",
                harness: "codex",
                session: Some("s1"),
                ask,
                goal: &goal,
            })
            .unwrap();
        }
        let asks: Vec<Ask> = stub.asked("c1").iter().map(|r| r.ask).collect();
        assert_eq!(asks, [Ask::Set, Ask::Pause, Ask::Resume, Ask::Clear]);
        assert!(stub.asked("c2").is_empty());
        for _ in 0..Stub::KEPT {
            stub.ask(&Asked {
                conversation: "c2",
                harness: "codex",
                session: None,
                ask: Ask::Set,
                goal: &goal,
            })
            .unwrap();
        }
        assert!(stub.asked("c1").is_empty());
        assert_eq!(stub.asked("c2").len(), Stub::KEPT);
    }
}
