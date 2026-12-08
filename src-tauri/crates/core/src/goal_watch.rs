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
//! Each goal line names the setting of the harness's goal it is about, as
//! the session counts them, and a command's answer names the message that
//! carried the command. The watch keeps which setting of Chord's goal each
//! of the harness's settings is, so a line about a setting since replaced,
//! even one with the same objective, changes nothing.
//!
//! What it keeps:
//!
//! - The answer to a command the engine sent for a goal request is that
//!   request carried out, which the store already keeps: it changes
//!   nothing there, however late it comes. The answer to a command the
//!   user typed in the session is the user's change: a goal set is kept as
//!   a new setting of the harness's own, even with the objective it had; a
//!   goal cleared goes; a goal refused is kept and goes to Chord's judge.
//! - A command of the engine's the session dropped is settled: a set or
//!   resume leaves the goal paused, as the harness does not run it; a
//!   clear or pause is sent once more.
//! - A check that finds the goal not met is the last check. Work on it is
//!   then one more try once the agent goes on, as the harness sends it on
//!   by itself; a check after five tries in a row stops the goal, and the
//!   harness's own work on it is stopped at once. That holds for a goal
//!   paused while the harness still runs it, until its clear is answered.
//! - Met and impossible end it, with the checks, tokens and time the
//!   harness counted for its setting, added to what the goal spent before
//!   that setting began. Each turn's output tokens and time count towards
//!   the goal while the harness runs it, before that.
//! - A message of the user's counts the tries afresh.
//! - A goal the harness would not take goes to Chord's judge, which runs it
//!   from then on, as does one a session whose harness has no goals of its
//!   own starts with.
//! - As a session starts, the harness's record and Chord's goal are made to
//!   agree, by which is newer, the harness's on a tie: a goal the harness
//!   set since is kept, as it goes on or as it ended; one it cleared since
//!   goes; one it met or found impossible ends so, with what it counted;
//!   Chord's goal is set in the harness where the harness holds none or an
//!   older one; and one Chord paused or stopped is cleared there. A record
//!   that could not be read changes nothing.

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::events::Sink;
use crate::goals::{
    engine_for, judge, Ask, Goal, GoalCheck, GoalEngine, GoalOrigin, GoalSaid, GoalStatus, Held,
    Lanes, Sent, Target, Verdict,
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
        settings: HashMap::new(),
        running: None,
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
        settings: HashMap::new(),
        running: None,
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

/// Which setting of Chord's goal one of the harness's settings is, with
/// what that goal had spent as the harness's setting began.
#[derive(Debug, Clone, Default)]
struct Native {
    generation: String,
    spent: Spent,
}

/// Output tokens and seconds spent.
#[derive(Debug, Clone, Copy, Default)]
struct Spent {
    tokens: u64,
    seconds: u64,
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
    /// Which setting of Chord's goal each of the harness's settings is, by
    /// the number the session gives it.
    settings: HashMap<u64, Native>,
    /// The harness's setting it runs, from its setting until its clear,
    /// met or impossible is heard.
    running: Option<u64>,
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
                    let command = payload["command"].as_str();
                    self.goal_said(said, command, payload["setting"].as_u64());
                }
            }
            Some("text" | "thinking" | "toolStarted") if main => self.went_on(),
            Some("turnEnded") => {
                self.pending = None;
                let tokens = payload["usage"]["outputTokens"].as_u64().unwrap_or(0);
                let seconds = payload["durationMs"]
                    .as_u64()
                    .map_or(0, |ms| (ms + 500) / 1000);
                self.spent(Spent { tokens, seconds });
            }
            Some("message") => match payload["state"].as_str() {
                Some("sent" | "queued") if payload["goal"] != true => self.user_wrote(),
                Some("dropped" | "withdrawn") => {
                    if let Some(message) = payload["message"].as_str() {
                        self.dropped(message);
                    }
                }
                _ => {}
            },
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

    /// The command of the harness's engine `message` carried, for this
    /// conversation, taken once; None for one the user sent.
    fn sent(&self, message: &str) -> Option<Sent> {
        let engine = self.registry.adapter_for(&self.harness)?.goals()?;
        engine
            .sent(message)
            .filter(|sent| Some(sent.conversation.as_str()) == self.conversation.as_deref())
    }

    /// The setting of Chord's goal the harness's `setting` is.
    fn native(&self, setting: Option<u64>) -> Option<Native> {
        self.settings.get(&setting?).cloned()
    }

    fn goal_said(&mut self, said: GoalSaid, command: Option<&str>, setting: Option<u64>) {
        let sent = command.and_then(|message| self.sent(message));
        match said {
            GoalSaid::Set { objective } => self.set(&objective, sent, setting),
            GoalSaid::Refused { objective, .. } => self.refused(&objective, sent),
            GoalSaid::Cleared { .. } => self.cleared(sent),
            GoalSaid::Shown { .. } => {}
            GoalSaid::NotMet { objective, reason } => self.not_met(setting, &objective, &reason),
            ended @ (GoalSaid::Met { .. } | GoalSaid::Failed { .. }) => self.ended(setting, &ended),
            GoalSaid::Holds {
                held,
                readable,
                takes,
            } => self.holds(held, readable, takes, setting),
        }
    }

    /// The harness took `objective` as its `setting`: for a command of the
    /// engine's, the setting of Chord's goal it was sent for; for one of the
    /// user's, a new goal of the harness's own.
    fn set(&mut self, objective: &str, sent: Option<Sent>, setting: Option<u64>) {
        let desk = self.desk.clone();
        let mut native = None;
        match sent {
            Some(sent) => self.run(|conversation, _, _| {
                let kept = desk.store.goal(conversation)?;
                let spent = kept
                    .filter(|kept| kept.generation == sent.generation)
                    .map(|kept| spent_of(&kept))
                    .unwrap_or_default();
                native = Some(Native {
                    generation: sent.generation,
                    spent,
                });
                Ok(())
            }),
            None => self.run(|conversation, _, target| {
                let goal = harness_goal(objective, Some(GoalEngine::Native), None)?;
                replaced(&desk, conversation, target, &goal)?;
                native = Some(Native {
                    generation: goal.generation,
                    spent: Spent::default(),
                });
                Ok(())
            }),
        }
        if let (Some(setting), Some(native)) = (setting, native) {
            self.settings.insert(setting, native);
            self.running = Some(setting);
        }
    }

    /// The harness would not take `objective`: Chord's judge runs the goal
    /// from now on, the setting of Chord's goal a command of the engine's
    /// was sent for, or for one of the user's, the goal the user asked for.
    fn refused(&self, objective: &str, sent: Option<Sent>) {
        let desk = self.desk.clone();
        self.run(|conversation, _, target| match sent {
            Some(sent) => {
                let Some(kept) = desk.store.goal(conversation)? else {
                    return Ok(());
                };
                if !native(&kept) || kept.generation != sent.generation {
                    return Ok(());
                }
                judged(&desk, conversation, target, &kept)
            }
            None => {
                let goal = harness_goal(objective, Some(GoalEngine::Chord), None)?;
                judge().ask(target, Ask::Set, &goal)?;
                let kept = replaced(&desk, conversation, target, &goal);
                if kept.is_err() {
                    let _ = judge().ask(target, Ask::Clear, &goal);
                }
                kept
            }
        });
    }

    /// The harness let its goal go. Its answer to a command of the
    /// engine's changes nothing in the store; the user's clear takes
    /// Chord's goal the harness runs with it.
    fn cleared(&mut self, sent: Option<Sent>) {
        self.running = None;
        if sent.is_some() {
            return;
        }
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if native(&kept) {
                removed(&desk, conversation, &kept.generation)?;
            }
            Ok(())
        });
    }

    /// A check found the harness's `setting` of `objective` not met: the
    /// last check, and work going on is a try, or the goal stops where it
    /// had its tries. A goal paused while the harness still runs it counts
    /// its tries as one not paused.
    fn not_met(&mut self, setting: Option<u64>, objective: &str, reason: &str) {
        let Some(of) = self.native(setting) else {
            return;
        };
        let running = setting.is_some() && self.running == setting;
        let desk = self.desk.clone();
        let mut pending = None;
        self.run(|conversation, harness, target| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if !native(&kept)
                || kept.generation != of.generation
                || kept.objective != objective.trim()
            {
                return Ok(());
            }
            let now = crate::api::now_secs();
            let mut verdict = Verdict::Holds;
            let reported = desk.change(conversation, &kept.generation, |goal| {
                goal.not_met(reason.trim(), now);
                verdict = if running {
                    goal.next_running_try(now)
                } else {
                    goal.next_try(now)
                };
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

    /// A check found the harness's `setting` met or impossible, as `ended`
    /// says: the setting of Chord's goal it is ends so.
    fn ended(&mut self, setting: Option<u64>, ended: &GoalSaid) {
        let Some(of) = self.native(setting) else {
            return;
        };
        if self.running == setting {
            self.running = None;
        }
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if kept.generation != of.generation {
                return Ok(());
            }
            ended_with(&desk, conversation, ended, &kept, of.spent)
        });
    }

    /// A turn ended having spent what it did, which counts towards the
    /// goal while it goes on or the harness runs it.
    fn spent(&self, spent: Spent) {
        if spent.tokens == 0 && spent.seconds == 0 {
            return;
        }
        let running = self.native(self.running).map(|native| native.generation);
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            let runs = running.as_deref() == Some(kept.generation.as_str());
            if kept.status != GoalStatus::Active || !(kept.goes_on() || runs) {
                return Ok(());
            }
            desk.change(conversation, &kept.generation, |goal| {
                goal.tokens_used = goal.tokens_used.saturating_add(spent.tokens);
                goal.seconds_used = goal.seconds_used.saturating_add(spent.seconds);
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

    /// The session dropped `message`: where it carried a command of the
    /// engine's, what the command was for is settled. A set or resume of
    /// the goal still kept leaves it paused, as the harness does not run
    /// it; a clear or pause goes once more.
    fn dropped(&self, message: &str) {
        let Some(sent) = self.sent(message) else {
            return;
        };
        let desk = self.desk.clone();
        self.run(|conversation, harness, target| {
            let kept = desk
                .store
                .goal(conversation)?
                .filter(|kept| kept.generation == sent.generation);
            match sent.ask {
                Ask::Set | Ask::Resume => {
                    if kept.is_some_and(|kept| kept.goes_on()) {
                        desk.change(conversation, &sent.generation, |goal| {
                            goal.pause(crate::api::now_secs());
                        })?;
                    }
                    Ok(())
                }
                Ask::Clear | Ask::Pause => {
                    let goal = kept.unwrap_or_else(|| Goal {
                        generation: sent.generation.clone(),
                        engine: GoalEngine::Native.into(),
                        ..Goal::default()
                    });
                    match engine_for(harness, &goal.engine) {
                        Some(engine) => engine.again(target, &sent, &goal),
                        None => Ok(()),
                    }
                }
            }
        });
    }

    /// The session started with its harness's record holding `held`, as
    /// its `setting`: the harness and Chord are made to agree.
    fn holds(&mut self, held: Option<Held>, readable: bool, takes: bool, setting: Option<u64>) {
        if !readable {
            return;
        }
        let desk = self.desk.clone();
        let mut known: Option<String> = None;
        let runs = held.as_ref().is_some_and(|held| held.ended.is_none());
        self.run(|conversation, harness, target| {
            let kept = desk.store.goal(conversation)?;
            if !takes {
                if let Some(kept) = kept.filter(native) {
                    judged(&desk, conversation, target, &kept)?;
                }
                return Ok(());
            }
            let Some(kept) = kept else {
                if let Some(goal) = held.as_ref().map(adopted_from).transpose()?.flatten() {
                    replaced(&desk, conversation, target, &goal)?;
                    known = Some(goal.generation);
                }
                return Ok(());
            };
            if !native(&kept) {
                return Ok(());
            }
            let engine = engine_for(harness, &kept.engine).ok_or("no engine runs this goal")?;
            let Some(held) = &held else {
                if kept.goes_on() {
                    engine.ask(target, Ask::Set, &kept)?;
                }
                return Ok(());
            };
            let same = held.objective == kept.objective;
            let newer = held
                .at
                .map_or(same, |at| at >= kept.set_at.saturating_mul(1000));
            if newer && same {
                known = Some(kept.generation.clone());
                match held.ended.as_deref() {
                    None => {
                        if let Some(check) =
                            held.check.as_deref().filter(|_| kept.last_check.is_none())
                        {
                            desk.change(conversation, &kept.generation, |goal| {
                                goal.last_check =
                                    Some(GoalCheck::new(check, crate::api::now_secs()));
                            })?;
                        }
                        if !kept.goes_on() {
                            engine.stop(target, &kept)?;
                        }
                    }
                    Some(GoalSaid::Cleared { .. }) => {
                        let since =
                            held.ended_at.unwrap_or(0) >= kept.updated_at.saturating_mul(1000);
                        if kept.goes_on() && since {
                            removed(&desk, conversation, &kept.generation)?;
                        } else if kept.goes_on() {
                            engine.ask(target, Ask::Set, &kept)?;
                        }
                    }
                    Some(ended) => {
                        if kept.status == GoalStatus::Active {
                            ended_with(&desk, conversation, ended, &kept, Spent::default())?;
                        }
                    }
                }
            } else if newer {
                match adopted_from(held)? {
                    Some(goal) => {
                        replaced(&desk, conversation, target, &goal)?;
                        known = Some(goal.generation);
                    }
                    None => removed(&desk, conversation, &kept.generation)?,
                }
            } else if kept.goes_on() {
                engine.ask(target, Ask::Set, &kept)?;
            } else if runs {
                engine.stop(target, &kept)?;
            }
            Ok(())
        });
        if let (Some(setting), Some(generation)) = (setting, known) {
            self.settings.insert(
                setting,
                Native {
                    generation,
                    spent: Spent::default(),
                },
            );
            if runs {
                self.running = Some(setting);
            }
        }
    }
}

/// Whether the harness's own goals run `goal`.
fn native(goal: &Goal) -> bool {
    goal.engine.known() == Some(GoalEngine::Native)
}

/// What `goal` has spent.
fn spent_of(goal: &Goal) -> Spent {
    Spent {
        tokens: goal.tokens_used,
        seconds: goal.seconds_used,
    }
}

/// A goal of `objective` the harness set itself, run by `engine`, set at
/// `at` in milliseconds since the epoch, or now.
fn harness_goal(
    objective: &str,
    engine: Option<GoalEngine>,
    at: Option<u64>,
) -> Result<Goal, String> {
    let now = crate::api::now_secs();
    let engine = engine.unwrap_or(GoalEngine::Native);
    let mut goal = Goal::new(objective, None, engine, at.map_or(now, |ms| ms / 1000))?;
    goal.origin = GoalOrigin::Harness.into();
    goal.updated_at = now;
    Ok(goal)
}

/// The goal the harness's record holds as `held`, as it goes on or as it
/// ended, with its last check and what it counted; None for one it
/// cleared.
fn adopted_from(held: &Held) -> Result<Option<Goal>, String> {
    if matches!(held.ended.as_deref(), Some(GoalSaid::Cleared { .. })) {
        return Ok(None);
    }
    let now = crate::api::now_secs();
    let mut goal = harness_goal(&held.objective, None, held.at)?;
    if let Some(check) = &held.check {
        goal.last_check = Some(GoalCheck::new(check, now));
    }
    goal.tries = held.checks.min(crate::goals::MOST_TRIES);
    if let Some(ended) = held.ended.as_deref() {
        ending(&mut goal, ended, Spent::default(), now);
    }
    Ok(Some(goal))
}

/// Keeps `goal` for `conversation` in place of any goal kept, clearing a
/// goal Chord's judge ran there first.
fn replaced(desk: &Desk, conversation: &str, target: &Target, goal: &Goal) -> Result<(), String> {
    if let Some(before) = desk.store.goal(conversation)? {
        if before.engine.known() == Some(GoalEngine::Chord) && before.generation != goal.generation
        {
            judge().ask(target, Ask::Clear, &before)?;
        }
    }
    desk.store
        .edit_goal(conversation, |_| Ok(Some(goal.clone())))?;
    Ok(())
}

/// Takes the goal of `conversation` from the store, while it is the
/// setting `generation` names.
fn removed(desk: &Desk, conversation: &str, generation: &str) -> Result<(), String> {
    desk.store.edit_goal(conversation, |now| match now {
        Some(now) if now.generation == generation => Ok(None),
        now => Ok(now),
    })?;
    Ok(())
}

/// Hands `kept`, which the harness cannot run, to Chord's judge.
fn judged(desk: &Desk, conversation: &str, target: &Target, kept: &Goal) -> Result<(), String> {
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
}

/// Ends `goal` as `ended` says, met or impossible, at `now`, with what the
/// harness counted for its setting added to `before`, what the goal had
/// spent as that setting began. What the turns counted meanwhile stands
/// where it is more.
fn ending(goal: &mut Goal, ended: &GoalSaid, before: Spent, now: u64) {
    let (iterations, tokens, seconds) = match ended {
        GoalSaid::Met {
            iterations,
            tokens,
            seconds,
            ..
        } => {
            goal.status = GoalStatus::Met;
            (*iterations, *tokens, *seconds)
        }
        GoalSaid::Failed {
            reason,
            iterations,
            tokens,
            seconds,
            ..
        } => {
            goal.status = GoalStatus::Stuck;
            goal.last_check = Some(GoalCheck::new(reason.trim(), now));
            (*iterations, *tokens, *seconds)
        }
        _ => return,
    };
    if let Some(tokens) = tokens {
        goal.tokens_used = goal.tokens_used.max(before.tokens.saturating_add(tokens));
    }
    if let Some(seconds) = seconds {
        goal.seconds_used = goal
            .seconds_used
            .max(before.seconds.saturating_add(seconds));
    }
    if let Some(iterations) = iterations {
        goal.tries = goal.tries.max(iterations.saturating_sub(1));
    }
    goal.updated_at = now;
}

/// The goal of `conversation`, `kept`, ended as `ended` says, a met or
/// failed line, where it is the goal with that objective; `before` is what
/// it had spent as the harness's setting of it began.
fn ended_with(
    desk: &Desk,
    conversation: &str,
    ended: &GoalSaid,
    kept: &Goal,
    before: Spent,
) -> Result<(), String> {
    let objective = match ended {
        GoalSaid::Met { objective, .. } | GoalSaid::Failed { objective, .. } => objective,
        _ => return Ok(()),
    };
    if !native(kept) || objective.trim() != kept.objective {
        return Ok(());
    }
    let now = crate::api::now_secs();
    desk.change(conversation, &kept.generation, |goal| {
        ending(goal, ended, before, now);
    })
    .map(|_| ())
}
