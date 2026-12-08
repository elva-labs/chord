//! Chord's side of a session whose harness says what becomes of its goal.
//!
//! A harness that runs goals itself tells its session's goal lines as
//! [`crate::integrated::Event::Goal`]: that it took a goal or would not,
//! that a check found it not met, met or impossible, that it let it go, and
//! as the session starts, what its own record last said of it. A watch of
//! each such session hears those lines, the turns' ends and the user's
//! messages, and keeps the conversation's goal by them, one conversation at
//! a time in the same order as the goal requests from the window.
//!
//! What it keeps:
//!
//! - A check that finds the goal not met is the last check. Work on it is
//!   then one more try once the agent goes on, as the harness sends it on
//!   by itself; a check after five tries in a row stops the goal, and the
//!   harness's own work on it is stopped at once.
//! - Met and impossible end it, with the tokens and time the harness
//!   counted where it counts them. Each turn's output tokens and time count
//!   towards an active goal before that.
//! - A message of the user's counts the tries afresh.
//! - A goal the harness took that Chord does not keep, as one typed in the
//!   session or set in the harness's terminal, is kept as the harness's
//!   own. One the harness cleared itself goes, while Chord meant it to go
//!   on; one Chord paused or stopped stays.
//! - A goal the harness would not take goes to Chord's judge, which runs it
//!   from then on.
//! - As a session starts, the harness's record and Chord's goal are made to
//!   agree: Chord's active goal is set in the harness where the harness
//!   holds none or an older one, one Chord paused or stopped is cleared
//!   there, and one the harness found met or impossible since is so.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::events::Sink;
use crate::goals::{
    engine_for, judge, Ask, Goal, GoalCheck, GoalEngine, GoalOrigin, GoalSaid, GoalStatus, Lanes,
    Target, Verdict,
};

/// What goal work is carried out with: the lanes that keep it in order per
/// conversation, the store that keeps the goals, and the integrated
/// sessions an engine reaches a session through.
#[derive(Clone)]
pub struct Desk {
    pub lanes: Arc<Lanes>,
    pub store: Arc<crate::session_store::SessionStore>,
    pub sessions: Arc<crate::integrated::Sessions>,
}

impl Desk {
    /// Makes `change` to the goal of `conversation` for the setting of it
    /// `generation` names, once nothing else is done for the conversation.
    /// Answers with the goal kept, or None where the goal was since cleared
    /// or set again, which the change then leaves as it is.
    pub fn report(
        &self,
        conversation: &str,
        generation: &str,
        change: impl FnOnce(&mut Goal),
    ) -> Result<Option<Goal>, String> {
        self.lanes.run(conversation, || {
            self.change(conversation, generation, change)
        })
    }

    /// [`Desk::report`] from inside the conversation's lane.
    fn change(
        &self,
        conversation: &str,
        generation: &str,
        change: impl FnOnce(&mut Goal),
    ) -> Result<Option<Goal>, String> {
        let mut reported = None;
        self.store.edit_goal(conversation, |kept| match kept {
            Some(mut kept) if kept.generation == generation => {
                change(&mut kept);
                reported = Some(kept.clone());
                Ok(Some(kept))
            }
            kept => Ok(kept),
        })?;
        Ok(reported)
    }
}

/// A sink for an integrated session of `harness`, with `conversation` its
/// conversation as far as known at its start: every event goes on to
/// `sink`, and the session's goal is kept by what the session says, on a
/// thread of the watch's own that ends with the session.
pub fn tap(
    sink: Arc<dyn Sink>,
    desk: Desk,
    registry: crate::adapter::Registry,
    harness: &str,
    conversation: Option<String>,
) -> Arc<dyn Sink> {
    let (heard, hearing) = mpsc::channel::<Value>();
    let mut watch = Watch {
        desk,
        registry,
        harness: harness.to_string(),
        conversation,
        live: None,
        pending: None,
    };
    std::thread::spawn(move || {
        for payload in hearing {
            watch.hear(&payload);
        }
    });
    Arc::new(Tap {
        sink,
        heard: Mutex::new(heard),
    })
}

/// A watch heard on the caller's thread, for tests.
#[cfg(test)]
pub(crate) fn heard_now(
    desk: Desk,
    registry: crate::adapter::Registry,
    harness: &str,
    conversation: &str,
) -> impl FnMut(Value) {
    let mut watch = Watch {
        desk,
        registry,
        harness: harness.to_string(),
        conversation: Some(conversation.to_string()),
        live: None,
        pending: None,
    };
    move |payload| {
        if heeded(&payload) {
            watch.hear(&payload);
        }
    }
}

struct Tap {
    sink: Arc<dyn Sink>,
    heard: Mutex<mpsc::Sender<Value>>,
}

impl Sink for Tap {
    fn emit(&self, event: &str, payload: Value) {
        if event == crate::integrated::INTEGRATED_EVENT && heeded(&payload) {
            let _ = self
                .heard
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .send(payload.clone());
        }
        self.sink.emit(event, payload);
    }
}

/// Whether a session's event is one a watch keeps the goal by: of text
/// and thinking, only each whole block, not the pieces it streams in.
fn heeded(payload: &Value) -> bool {
    match payload["type"].as_str() {
        Some("ready" | "goal" | "turnEnded" | "message" | "toolStarted") => true,
        Some("text" | "thinking") => payload["done"] == true,
        _ => false,
    }
}

/// One session's watch.
struct Watch {
    desk: Desk,
    registry: crate::adapter::Registry,
    harness: String,
    /// The conversation whose goal it keeps, as the session names it once
    /// it is ready.
    conversation: Option<String>,
    /// The integrated session, as its events name it.
    live: Option<String>,
    /// The setting of the goal a check found not met in the running turn,
    /// until the agent goes on with it, which is a try.
    pending: Option<String>,
}

impl Watch {
    fn hear(&mut self, payload: &Value) {
        if let Some(id) = payload["id"].as_str() {
            self.live = Some(id.to_string());
        }
        let main = payload["parent"].is_null();
        match payload["type"].as_str() {
            Some("ready") => {
                if let Some(session) = payload["sessionId"].as_str().filter(|s| !s.is_empty()) {
                    self.conversation = Some(session.to_string());
                }
            }
            Some("goal") => {
                if let Ok(said) = serde_json::from_value::<GoalSaid>(payload["said"].clone()) {
                    self.goal_said(said);
                }
            }
            Some("text" | "thinking" | "toolStarted") if main => self.went_on(),
            Some("turnEnded") => {
                self.pending = None;
                let tokens = payload["usage"]["outputTokens"].as_u64().unwrap_or(0);
                let seconds = payload["durationMs"]
                    .as_u64()
                    .map_or(0, |ms| (ms + 500) / 1000);
                self.spent(tokens, seconds);
            }
            Some("message")
                if matches!(payload["state"].as_str(), Some("sent" | "queued"))
                    && payload["goal"] != true =>
            {
                self.user_wrote();
            }
            _ => {}
        }
    }

    /// Runs `work` in the conversation's lane, with the conversation, the
    /// harness and the target, and says what failed where something did.
    fn run(
        &self,
        work: impl FnOnce(&str, &dyn crate::adapter::Harness, &Target) -> Result<(), String>,
    ) {
        let Some(conversation) = self.conversation.as_deref() else {
            return;
        };
        let Some(harness) = self.registry.adapter_for(&self.harness) else {
            return;
        };
        let target = Target {
            conversation,
            harness: &self.harness,
            session: self.live.as_deref(),
            sessions: Some(&self.desk.sessions),
        };
        let done = self
            .desk
            .lanes
            .run(conversation, || work(conversation, harness, &target));
        if let Err(error) = done {
            eprintln!("chord: the goal of {conversation} was not kept: {error}");
        }
    }

    fn goal_said(&mut self, said: GoalSaid) {
        match said {
            GoalSaid::Set { objective } => self.set(&objective, None),
            GoalSaid::Refused { objective, .. } => self.refused(&objective),
            GoalSaid::Cleared { .. } => self.cleared(),
            GoalSaid::Shown { .. } => {}
            GoalSaid::NotMet { objective, reason } => self.not_met(&objective, &reason),
            ended @ (GoalSaid::Met { .. } | GoalSaid::Failed { .. }) => {
                let desk = self.desk.clone();
                self.run(|conversation, _, _| ended_with(&desk, conversation, &ended, None));
            }
            GoalSaid::Holds { last, at } => self.holds(last.map(|last| *last), at),
        }
    }

    /// The harness took `objective`: kept as its own where Chord keeps no
    /// goal it runs natively with that objective, set at `at`.
    fn set(&self, objective: &str, at: Option<u64>) {
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let kept = desk.store.goal(conversation)?;
            let adopt = match &kept {
                None => true,
                Some(kept) => {
                    native(kept)
                        && (kept.objective != objective.trim() || kept.status != GoalStatus::Active)
                }
            };
            if adopt {
                adopted(&desk, conversation, objective, at)?;
            }
            Ok(())
        });
    }

    /// The harness would not take `objective`: Chord's judge runs the goal
    /// from now on.
    fn refused(&self, objective: &str) {
        let desk = self.desk.clone();
        self.run(|conversation, _, target| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if !native(&kept) || kept.objective != objective.trim() {
                return Ok(());
            }
            let handed = Goal {
                engine: GoalEngine::Chord.into(),
                updated_at: crate::api::now_secs(),
                ..kept.clone()
            };
            judge().ask(target, Ask::Set, &handed)?;
            let stored = desk.store.edit_goal(conversation, |now| match now {
                Some(now) if now.generation == kept.generation => Ok(Some(handed.clone())),
                now => Ok(now),
            });
            if stored.is_err() {
                let _ = judge().ask(target, Ask::Clear, &handed);
            }
            stored.map(|_| ())
        });
    }

    /// The harness let its goal go: Chord's goes too where Chord meant it
    /// to go on. One Chord paused, stopped or found ended stays.
    fn cleared(&self) {
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if native(&kept) && kept.goes_on() {
                desk.store.edit_goal(conversation, |now| match now {
                    Some(now) if now.generation == kept.generation => Ok(None),
                    now => Ok(now),
                })?;
            }
            Ok(())
        });
    }

    /// A check found `objective` not met: the last check, and work going on
    /// is a try, or the goal stops where it had its tries.
    fn not_met(&mut self, objective: &str, reason: &str) {
        let desk = self.desk.clone();
        let mut pending = None;
        self.run(|conversation, harness, target| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if !native(&kept) || kept.objective != objective.trim() {
                return Ok(());
            }
            let now = crate::api::now_secs();
            let mut verdict = Verdict::Holds;
            let reported = desk.change(conversation, &kept.generation, |goal| {
                goal.not_met(reason.trim(), now);
                verdict = goal.next_try(now);
            })?;
            let Some(reported) = reported else {
                return Ok(());
            };
            match verdict {
                Verdict::GoesOn => pending = Some(reported.generation),
                Verdict::Stops => {
                    if let Some(engine) = engine_for(harness, &reported.engine) {
                        engine.stop(target, &reported)?;
                    }
                }
                Verdict::Holds => {}
            }
            Ok(())
        });
        self.pending = pending;
    }

    /// The agent said or did something: where a check found the goal not
    /// met in this turn, that is one more try.
    fn went_on(&mut self) {
        let Some(generation) = self.pending.take() else {
            return;
        };
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            desk.change(conversation, &generation, |goal| {
                goal.went_on(crate::api::now_secs());
            })
            .map(|_| ())
        });
    }

    /// A turn ended having spent `tokens` and `seconds`, which count
    /// towards an active goal.
    fn spent(&self, tokens: u64, seconds: u64) {
        if tokens == 0 && seconds == 0 {
            return;
        }
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if kept.status != GoalStatus::Active {
                return Ok(());
            }
            desk.change(conversation, &kept.generation, |goal| {
                goal.tokens_used = goal.tokens_used.saturating_add(tokens);
                goal.seconds_used = goal.seconds_used.saturating_add(seconds);
                goal.updated_at = crate::api::now_secs();
            })
            .map(|_| ())
        });
    }

    /// The user wrote to the session: the goal's tries count afresh.
    fn user_wrote(&self) {
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if kept.tries == 0 {
                return Ok(());
            }
            desk.change(conversation, &kept.generation, Goal::user_wrote)
                .map(|_| ())
        });
    }

    /// The session started with its harness's record saying `last` of the
    /// goal at `at`: the harness and Chord are made to agree.
    fn holds(&self, last: Option<GoalSaid>, at: Option<u64>) {
        let held = match &last {
            Some(GoalSaid::Set { objective } | GoalSaid::NotMet { objective, .. }) => {
                Some(objective.trim().to_string())
            }
            _ => None,
        };
        let desk = self.desk.clone();
        let at_or_zero = at.unwrap_or(0);
        self.run(|conversation, harness, target| {
            let Some(kept) = desk.store.goal(conversation)? else {
                if let Some(held) = &held {
                    adopted(&desk, conversation, held, at)?;
                }
                return Ok(());
            };
            if !native(&kept) {
                return Ok(());
            }
            if let Some(
                ended @ (GoalSaid::Met { objective, .. } | GoalSaid::Failed { objective, .. }),
            ) = &last
            {
                if objective.trim() == kept.objective
                    && at_or_zero >= kept.set_at
                    && kept.status == GoalStatus::Active
                {
                    return ended_with(&desk, conversation, ended, Some(&kept));
                }
            }
            let engine = engine_for(harness, &kept.engine).ok_or("no engine runs this goal")?;
            if held.as_deref() == Some(kept.objective.as_str()) {
                let off = matches!(kept.status, GoalStatus::Active | GoalStatus::Stopped);
                if !kept.goes_on() && off {
                    engine.stop(target, &kept)?;
                }
            } else if let Some(held) = held.as_deref().filter(|_| at_or_zero > kept.set_at) {
                adopted(&desk, conversation, held, at)?;
            } else if kept.goes_on() {
                engine.ask(target, Ask::Set, &kept)?;
            }
            Ok(())
        });
    }
}

/// Whether the harness's own goals run `goal`.
fn native(goal: &Goal) -> bool {
    goal.engine.known() == Some(GoalEngine::Native)
}

/// Keeps `objective` as the goal of `conversation` the harness set itself,
/// at `at` or now, in place of any Chord kept.
fn adopted(
    desk: &Desk,
    conversation: &str,
    objective: &str,
    at: Option<u64>,
) -> Result<(), String> {
    let now = crate::api::now_secs();
    let mut goal = Goal::new(objective, None, GoalEngine::Native, at.unwrap_or(now))?;
    goal.origin = GoalOrigin::Harness.into();
    goal.updated_at = now;
    desk.store.edit_goal(conversation, |_| Ok(Some(goal)))?;
    Ok(())
}

/// The goal of `conversation` ended as `ended` says, a met or failed line,
/// where it is the goal with that objective; `kept` where it is read.
fn ended_with(
    desk: &Desk,
    conversation: &str,
    ended: &GoalSaid,
    kept: Option<&Goal>,
) -> Result<(), String> {
    let read;
    let kept = match kept {
        Some(kept) => kept,
        None => match desk.store.goal(conversation)? {
            Some(goal) => {
                read = goal;
                &read
            }
            None => return Ok(()),
        },
    };
    let now = crate::api::now_secs();
    let change: Box<dyn FnOnce(&mut Goal)> = match ended {
        GoalSaid::Met {
            objective,
            tokens,
            seconds,
            ..
        } if objective.trim() == kept.objective => {
            let (tokens, seconds) = (*tokens, *seconds);
            Box::new(move |goal: &mut Goal| {
                goal.status = GoalStatus::Met;
                if let Some(tokens) = tokens {
                    goal.tokens_used = tokens;
                }
                if let Some(seconds) = seconds {
                    goal.seconds_used = seconds;
                }
                goal.updated_at = now;
            })
        }
        GoalSaid::Failed { objective, reason } if objective.trim() == kept.objective => {
            let reason = reason.trim().to_string();
            Box::new(move |goal: &mut Goal| {
                goal.status = GoalStatus::Stuck;
                goal.last_check = Some(GoalCheck::new(&reason, now));
                goal.updated_at = now;
            })
        }
        _ => return Ok(()),
    };
    if !native(kept) {
        return Ok(());
    }
    desk.change(conversation, &kept.generation, change)
        .map(|_| ())
}
