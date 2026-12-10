//! Chord's side of a session whose harness says what becomes of its goal.
//!
//! A harness that runs goals itself says what becomes of its session's
//! goal in one of two ways. Claude Code tells goal lines as
//! [`crate::integrated::Event::Goal`]: that it took a goal or would not,
//! that a check found it not met, met or impossible, that it let it go, and
//! as the session starts, what its own record last said of it. Codex
//! reports the goal it holds as [`crate::integrated::Event::GoalReport`]. A
//! watch of each such session hears those, the turns' ends and the user's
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
//!   resume leaves the goal paused, as the harness does not run it; the
//!   harness's goal is then cleared, once, where the goal kept wants none
//!   of the harness's running, and left where one set since wants it.
//! - A check that finds the goal not met is the last check. Work on it is
//!   then one more try once the agent goes on, as the harness sends it on
//!   by itself; a check after five tries in a row stops the goal, and the
//!   harness's own work on it is stopped at once. That holds for a goal
//!   paused while the harness still runs it, until its clear is answered.
//! - Met and impossible end it, with the checks, tokens and time the
//!   harness counted for its setting, added to what the goal spent before
//!   that setting began, which the goal keeps with the setting. Each
//!   turn's output tokens and time count towards the goal whose setting
//!   ran the turn, before that.
//! - A message of the user's counts the tries afresh. A goal Chord's judge
//!   runs is left to the goal loop: its tries and what its turns spent
//!   are counted there, never here.
//! - What a harness that keeps its own goal reports of it, as Codex does
//!   with [`crate::integrated::Event::GoalReport`], is kept as the goal,
//!   in the order of the harness's reports and answers, and goes no
//!   further: the window hears of the goal kept.
//! - A goal the harness would not take goes to Chord's judge, which runs it
//!   from then on, as does one a session whose harness has no goals of its
//!   own starts with.
//! - As a session starts, the harness's record and Chord's goal are made to
//!   agree by which of the harness's settings Chord's goal is. That
//!   setting, or the one Chord asked for, brings the goal up to its tries
//!   and last check, and ends it as it ended. A setting after it is the
//!   harness's own goal, even with the same objective, kept as it goes on
//!   or as it ended, or gone where it was cleared. Chord's goal is set in
//!   the harness where the harness holds none or an older one, unless the
//!   session was already given a command that sets it, and one Chord
//!   paused or stopped is cleared there. A goal that went from the
//!   store has its setting cleared in the harness, not taken up again. A
//!   record that could not be read changes nothing.

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::events::Sink;
use crate::goals::{
    engine_for, judge, Anchor, Ask, Goal, GoalEngine, GoalGone, GoalOrigin, GoalSaid, GoalStatus,
    Held, Lanes, NativeSetting, Sent, Target, Verdict, MOST_TRIES,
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
/// conversation as far as known at its start: every event but the agent's
/// report of its own goal goes on to `sink`, and the session's goal is kept
/// by what the session says, on a thread of the watch's own that ends with
/// the session.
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
        block: None,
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
        block: None,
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
        if event != crate::integrated::INTEGRATED_EVENT || !heeded(&payload) {
            self.sink.emit(event, payload);
            return;
        }
        let sends = |payload: Value| {
            let _ = self
                .heard
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .send(payload);
        };
        // The window hears of the goal kept, not of the agent's report.
        if payload["type"] == "goalReport" {
            sends(payload);
            return;
        }
        sends(payload.clone());
        self.sink.emit(event, payload);
    }
}

/// Whether a session's event is one a watch keeps the goal by: of text
/// and thinking, only each whole block, not the pieces it streams in.
fn heeded(payload: &Value) -> bool {
    match payload["type"].as_str() {
        Some("ready" | "goal" | "goalReport" | "turnEnded" | "message" | "toolStarted") => true,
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
    /// The latest block of text the agent wrote in the main thread, which
    /// a check after it judged.
    block: Option<String>,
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
        if main && payload["type"] == "text" {
            if let Some(block) = payload["block"].as_str() {
                self.block = Some(block.to_string());
            }
        }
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
            Some("goalReport") => self.reported(payload),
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

    /// The agent reported what it has of its own goal, as its `order`th
    /// report or answer: kept with the goal of the conversation it names,
    /// unless what Chord took of the goal since was told after it. A store
    /// that cannot keep it leaves the goal as it was, to be told again on
    /// the agent's next change or resume.
    fn reported(&self, payload: &Value) {
        let Some(conversation) = payload["conversation"].as_str().filter(|c| !c.is_empty()) else {
            return;
        };
        let (Ok(heard), Some(order)) = (
            serde_json::from_value::<Option<crate::goals::Heard>>(payload["goal"].clone()),
            payload["order"].as_u64(),
        ) else {
            return;
        };
        let store = &self.desk.store;
        if store.keeps_goals().is_err() {
            return;
        }
        let _ = self.desk.lanes.hear(conversation, order, || {
            store.edit_goal(conversation, |kept| {
                Ok(crate::goals::heard(kept, heard.as_ref()))
            })
        });
    }

    /// Runs `work` in the conversation's lane, with the conversation, the
    /// harness and the target, and says what failed where something did.
    /// Nothing is run while the store cannot keep a goal.
    fn run(
        &self,
        work: impl FnOnce(&str, &dyn crate::adapter::Harness, &Target) -> Result<(), String>,
    ) {
        let Some(conversation) = self.conversation.as_deref() else {
            return;
        };
        if self.desk.store.keeps_goals().is_err() {
            return;
        }
        let Some(harness) = self.registry.adapter_for(&self.harness) else {
            return;
        };
        let target = Target {
            conversation,
            harness: &self.harness,
            session: self.live.as_deref(),
            sessions: &self.desk.sessions,
            lanes: &self.desk.lanes,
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
                let mut spent = Spent::default();
                desk.change(conversation, &sent.generation, |goal| {
                    spent = spent_of(goal);
                    let later = goal.native.as_ref().is_some_and(|native| {
                        native.asked && sent.at.is_some_and(|at| at != native.at)
                    });
                    if later {
                        // A later request of the goal's waits on its own
                        // answer: this one is known live, not kept, and
                        // its message still names a setting of the goal's.
                        return;
                    }
                    // The latest request answered: the settings before it
                    // are told apart by their number from here.
                    let at = goal.native.as_ref().map_or_else(now_ms, |native| native.at);
                    goal.native = Some(NativeSetting {
                        setting,
                        asked: false,
                        at,
                        tokens_before: spent.tokens,
                        seconds_before: spent.seconds,
                        ..NativeSetting::default()
                    });
                })?;
                native = Some(Native {
                    generation: sent.generation,
                    spent,
                });
                Ok(())
            }),
            None => self.run(|conversation, _, target| {
                let mut goal = harness_goal(objective, Some(GoalEngine::Native), None)?;
                goal.native = Some(NativeSetting {
                    setting,
                    at: now_ms(),
                    ..NativeSetting::default()
                });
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
                judge()
                    .ask(target, Ask::Set, &goal)
                    .map_err(|refusal| refusal.reason)?;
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
        let anchor = Anchor::now(self.block.clone());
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
                goal.not_met(reason.trim(), now, &anchor);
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
        let anchor = Anchor::now(self.block.clone());
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if kept.generation != of.generation {
                return Ok(());
            }
            ended_with(&desk, conversation, ended, &kept, of.spent, &anchor)
        });
    }

    /// A turn ended having spent what it did, which counts towards the
    /// goal of the harness's own that ran it: the setting of Chord's goal
    /// the harness ran. A goal Chord's judge runs is counted by the goal
    /// loop, which hears the same turns.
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
            if !native(&kept) || kept.status != GoalStatus::Active || !runs {
                return Ok(());
            }
            desk.change(conversation, &kept.generation, |goal| {
                goal.tokens_used = goal.tokens_used.saturating_add(spent.tokens);
                goal.seconds_used = goal.seconds_used.saturating_add(spent.seconds);
                // A setting asked for and not yet answered begins after
                // this turn, which it waited behind.
                if let Some(native) = goal.native.as_mut().filter(|native| native.asked) {
                    native.tokens_before = native.tokens_before.saturating_add(spent.tokens);
                    native.seconds_before = native.seconds_before.saturating_add(spent.seconds);
                }
                goal.updated_at = crate::api::now_secs();
            })
            .map(|_| ())
        });
    }

    /// The user wrote to the session: the tries of a goal of the harness's
    /// own count afresh. A goal Chord's judge runs is left to the goal
    /// loop, which tells the user's messages from its own lines; here a
    /// line of the judge's is a message like any other.
    fn user_wrote(&self) {
        let desk = self.desk.clone();
        self.run(|conversation, _, _| {
            let Some(kept) = desk.store.goal(conversation)? else {
                return Ok(());
            };
            if !native(&kept) || kept.tries == 0 {
                return Ok(());
            }
            desk.change(conversation, &kept.generation, Goal::user_wrote)
                .map(|_| ())
        });
    }

    /// The session dropped `message`: where it carried a command of the
    /// engine's, what the command was for is settled against the goal kept
    /// now. A set or resume of the goal still kept, its latest request,
    /// leaves it paused, as the harness does not run it; one a later
    /// request of the goal's followed changes nothing, as that request
    /// stands. The harness's goal is then cleared where the goal kept wants
    /// none of the harness's running; where it wants one, the command that
    /// sets it went after the one dropped, and the clear would undo it.
    fn dropped(&self, message: &str) {
        let Some(sent) = self.sent(message) else {
            return;
        };
        let desk = self.desk.clone();
        self.run(|conversation, harness, target| {
            if matches!(sent.ask, Ask::Set | Ask::Resume | Ask::Restore) {
                let mut followed = false;
                desk.change(conversation, &sent.generation, |goal| {
                    if let Some(native) = goal.native.as_mut() {
                        native.dropped(message);
                        followed = sent.at.is_some_and(|at| at != native.at);
                        if followed {
                            return;
                        }
                        native.asked = false;
                    }
                    if goal.goes_on() {
                        goal.pause(crate::api::now_secs());
                    }
                })?;
                if followed {
                    return Ok(());
                }
            }
            let kept = desk.store.goal(conversation)?;
            if kept.is_some_and(|kept| native(&kept) && kept.goes_on()) {
                return Ok(());
            }
            let goal = Goal {
                generation: sent.generation.clone(),
                engine: GoalEngine::Native.into(),
                ..Goal::default()
            };
            match engine_for(harness, &goal.engine) {
                Some(engine) => engine.again(target, &sent, &goal),
                None => Ok(()),
            }
        });
    }

    /// The session started with its harness's record holding `held`, as
    /// its `setting`: the harness and Chord are made to agree, by which
    /// setting of the harness's Chord's goal is.
    fn holds(&mut self, held: Option<Held>, readable: bool, takes: bool, setting: Option<u64>) {
        if !readable {
            return;
        }
        let desk = self.desk.clone();
        let mut known: Option<Native> = None;
        let runs = held.as_ref().is_some_and(|held| held.ended.is_none());
        // A request this session was given is answered or dropped here,
        // whenever its record was read: it is not asked for again.
        let in_hand = |kept: &Goal, target: &Target| {
            let Some(session) = target.session else {
                return false;
            };
            kept.native.as_ref().is_some_and(|native| {
                native.asked
                    && native
                        .requests
                        .iter()
                        .any(|m| crate::integrated::given(target.sessions, session, m))
            })
        };
        self.run(|conversation, harness, target| {
            let kept = desk.store.goal(conversation)?;
            if !takes {
                if let Some(kept) = kept.filter(native) {
                    judged(&desk, conversation, target, &kept)?;
                }
                return Ok(());
            }
            let Some(held) = &held else {
                if let Some(kept) =
                    kept.filter(|kept| native(kept) && kept.goes_on() && !in_hand(kept, target))
                {
                    asked(&desk, conversation, harness, target, &kept)?;
                }
                return Ok(());
            };
            let Some(kept) = kept else {
                let gone = desk.store.goal_gone(conversation)?;
                if let Some(gone) = gone.filter(|gone| went_after(gone, held, setting)) {
                    if runs {
                        let goal = Goal {
                            objective: gone.objective,
                            generation: gone.generation,
                            engine: GoalEngine::Native.into(),
                            ..Goal::default()
                        };
                        if let Some(engine) = engine_for(harness, &goal.engine) {
                            engine
                                .ask(target, Ask::Clear, &goal)
                                .map_err(|refusal| refusal.reason)?;
                        }
                    }
                    return Ok(());
                }
                if let Some(goal) = adopted_from(held, setting)? {
                    replaced(&desk, conversation, target, &goal)?;
                    known = Some(Native {
                        generation: goal.generation,
                        spent: Spent::default(),
                    });
                }
                return Ok(());
            };
            if !native(&kept) {
                return Ok(());
            }
            let engine = engine_for(harness, &kept.engine).ok_or("no engine runs this goal")?;
            match standing(&kept, held, setting) {
                Standing::Same => {
                    let before = kept
                        .native
                        .as_ref()
                        .map_or_else(Spent::default, |native| Spent {
                            tokens: native.tokens_before,
                            seconds: native.seconds_before,
                        });
                    let Some(kept) = desk.change(conversation, &kept.generation, |goal| {
                        caught_up(goal, held, setting);
                    })?
                    else {
                        return Ok(());
                    };
                    known = Some(Native {
                        generation: kept.generation.clone(),
                        spent: before,
                    });
                    match held.ended.as_deref() {
                        None => {
                            if !kept.goes_on() {
                                engine.stop(target, &kept)?;
                            }
                        }
                        Some(GoalSaid::Cleared { .. }) => {
                            let since =
                                held.ended_at.unwrap_or(0) >= kept.updated_at.saturating_mul(1000);
                            if kept.goes_on() && since {
                                removed(&desk, conversation, &kept.generation)?;
                            } else if kept.goes_on() && !in_hand(&kept, target) {
                                asked(&desk, conversation, harness, target, &kept)?;
                            }
                        }
                        Some(ended) => {
                            if kept.status == GoalStatus::Active {
                                let anchor = Anchor {
                                    after: held.ended_after.clone(),
                                    ms: held.ended_at,
                                };
                                ended_with(&desk, conversation, ended, &kept, before, &anchor)?;
                            }
                        }
                    }
                }
                Standing::Newer => match adopted_from(held, setting)? {
                    Some(goal) => {
                        replaced(&desk, conversation, target, &goal)?;
                        known = Some(Native {
                            generation: goal.generation,
                            spent: Spent::default(),
                        });
                    }
                    None => removed(&desk, conversation, &kept.generation)?,
                },
                Standing::Older => {
                    if kept.goes_on() {
                        if !in_hand(&kept, target) {
                            asked(&desk, conversation, harness, target, &kept)?;
                        }
                    } else if runs {
                        engine.stop(target, &kept)?;
                    }
                }
            }
            Ok(())
        });
        if let (Some(setting), Some(native)) = (setting, known) {
            self.settings.insert(setting, native);
            if runs {
                self.running = Some(setting);
            }
        }
    }
}

/// How the harness's last setting stands to Chord's goal.
enum Standing {
    /// It is the setting that runs Chord's goal, or the one Chord asked
    /// for and had no answer to.
    Same,
    /// A setting of the harness's own since Chord's goal was set there or
    /// asked for, even with the same objective.
    Newer,
    /// One from before.
    Older,
}

/// How `held`, the harness's `setting`, stands to `kept`, Chord's goal.
fn standing(kept: &Goal, held: &Held, setting: Option<u64>) -> Standing {
    let link = kept.native.as_ref();
    let mine = link.and_then(|link| link.setting);
    if let (Some(mine), Some(setting)) = (mine, setting) {
        if setting == mine {
            return Standing::Same;
        }
        if setting < mine {
            return Standing::Older;
        }
    }
    if mine.is_some() && setting.is_some() {
        return Standing::Newer;
    }
    // Chord's goal has no setting of the harness's yet: one made by a
    // command of Chord's for it is the answer, and one made by a command
    // for a goal it replaced is older. One set since it was asked for is
    // otherwise the harness's own, or where the record does not say which
    // command made it, the answer where Chord's command went with that
    // objective.
    let asked_at = link.map_or(kept.set_at.saturating_mul(1000), |link| link.at);
    let since = held.at.is_some_and(|at| at >= asked_at);
    if let (Some(by), Some(link)) = (held.by.as_ref(), link) {
        if link.requests.contains(by) {
            return Standing::Same;
        }
        if link.replaced.contains(by) {
            return Standing::Older;
        }
        if link.asked {
            return if since {
                Standing::Newer
            } else {
                Standing::Older
            };
        }
    }
    let answered = link.is_some_and(|link| link.asked) && held.objective == kept.objective;
    match (since, answered) {
        (true, true) => Standing::Same,
        (true, false) => Standing::Newer,
        (false, _) => Standing::Older,
    }
}

/// How near in time a check the harness's record holds is to the one kept
/// with the same words for the two to be one, in milliseconds.
const SAME_CHECK_MS: u64 = 5_000;

/// Brings `goal` up to what the harness's record says of its `setting`,
/// `held`, which runs it: that setting, its tries since the user last
/// wrote, and its last check where newer than the one kept.
fn caught_up(goal: &mut Goal, held: &Held, setting: Option<u64>) {
    let native = goal.native.get_or_insert_with(|| NativeSetting {
        at: held.at.unwrap_or_else(now_ms),
        tokens_before: goal.tokens_used,
        seconds_before: goal.seconds_used,
        ..NativeSetting::default()
    });
    native.setting = setting.or(native.setting);
    native.asked = false;
    if goal.status == GoalStatus::Active {
        goal.tries = held.tries.min(MOST_TRIES);
    }
    if let Some(check) = &held.check {
        // An untimed check, or one timed within a few seconds of the one
        // kept with the same words, is that one, heard live or read before.
        let check = check.trim();
        let kept = goal.last_check.as_ref().filter(|last| {
            last.reason == check
                && held
                    .check_at
                    .is_none_or(|ms| last.at.saturating_mul(1000).abs_diff(ms) < SAME_CHECK_MS)
        });
        let at = held
            .check_at
            .map_or_else(crate::api::now_secs, |ms| ms / 1000);
        if kept.is_none() && goal.last_check.as_ref().is_none_or(|last| at >= last.at) {
            let anchor = Anchor {
                after: held.check_after.clone(),
                ms: held.check_at,
            };
            goal.checked_now(check, at, &anchor);
        }
    }
}

/// Whether `gone`, Chord's goal that went, went after `held`, the
/// harness's `setting`: that setting is one Chord's goal ran, one a
/// request of Chord's for it made, carried out after it went, or one from
/// before it went.
fn went_after(gone: &GoalGone, held: &Held, setting: Option<u64>) -> bool {
    if held.by.as_ref().is_some_and(|by| gone.asked.contains(by)) {
        return true;
    }
    match (gone.setting, setting) {
        (Some(ran), Some(setting)) => setting <= ran,
        _ => held.at.is_none_or(|at| at <= gone.at),
    }
}

/// Sets `kept` in the harness, keeping the setting it asked for.
fn asked(
    desk: &Desk,
    conversation: &str,
    harness: &dyn crate::adapter::Harness,
    target: &Target,
    kept: &Goal,
) -> Result<(), String> {
    let engine = engine_for(harness, &kept.engine).ok_or("no engine runs this goal")?;
    let taken = engine
        .ask(target, Ask::Set, kept)
        .map_err(|refusal| refusal.reason)?;
    desk.change(conversation, &kept.generation, |goal| {
        goal.native = taken.native;
    })?;
    Ok(())
}

/// Now, in milliseconds since the epoch.
fn now_ms() -> u64 {
    crate::integrated::now_millis()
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

/// The goal the harness's record holds as `held`, its `setting`, as it
/// goes on or as it ended, with its last check, its tries and what it
/// counted; None for one it cleared.
fn adopted_from(held: &Held, setting: Option<u64>) -> Result<Option<Goal>, String> {
    if matches!(held.ended.as_deref(), Some(GoalSaid::Cleared { .. })) {
        return Ok(None);
    }
    let now = crate::api::now_secs();
    let mut goal = harness_goal(&held.objective, None, held.at)?;
    goal.native = Some(NativeSetting {
        setting,
        at: held.at.unwrap_or_else(now_ms),
        ..NativeSetting::default()
    });
    if let Some(check) = &held.check {
        let at = held.check_at.map_or(now, |ms| ms / 1000);
        let anchor = Anchor {
            after: held.check_after.clone(),
            ms: held.check_at,
        };
        goal.checked_now(check.trim(), at, &anchor);
    }
    goal.tries = held.tries.min(MOST_TRIES);
    if let Some(ended) = held.ended.as_deref() {
        let anchor = Anchor {
            after: held.ended_after.clone(),
            ms: held.ended_at,
        };
        let at = held.ended_at.map_or(now, |ms| ms / 1000);
        ending(&mut goal, ended, Spent::default(), at, &anchor);
        goal.updated_at = now;
    }
    Ok(Some(goal))
}

/// Keeps `goal` for `conversation` in place of any goal kept, clearing a
/// goal Chord's judge ran there first.
fn replaced(desk: &Desk, conversation: &str, target: &Target, goal: &Goal) -> Result<(), String> {
    if let Some(before) = desk.store.goal(conversation)? {
        if before.engine.known() == Some(GoalEngine::Chord) && before.generation != goal.generation
        {
            judge()
                .ask(target, Ask::Clear, &before)
                .map_err(|refusal| refusal.reason)?;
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
    judge()
        .ask(target, Ask::Set, &handed)
        .map_err(|refusal| refusal.reason)?;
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
fn ending(goal: &mut Goal, ended: &GoalSaid, before: Spent, now: u64, anchor: &Anchor) {
    let (iterations, tokens, seconds) = match ended {
        GoalSaid::Met {
            iterations,
            tokens,
            seconds,
            ..
        } => {
            goal.found_met(now, anchor);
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
            goal.checked_now(reason.trim(), now, anchor);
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
    anchor: &Anchor,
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
        ending(goal, ended, before, now, anchor);
    })
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(check: Option<u64>) -> Held {
        Held {
            objective: "ship".into(),
            checks: 1,
            check: Some("no tests".into()),
            check_at: check,
            check_after: Some("msg_1".into()),
            ..Held::default()
        }
    }

    #[test]
    fn a_check_read_again_is_the_same_check() {
        let mut goal = Goal::new("ship", None, GoalEngine::Native, 1).unwrap();
        // Untimed, it is stamped once, and read again it stays that check.
        caught_up(&mut goal, &checked(None), Some(1));
        let first = goal.last_check.clone().unwrap();
        assert_eq!((first.n, first.after.as_deref()), (1, Some("msg_1")));
        caught_up(&mut goal, &checked(None), Some(1));
        assert_eq!(goal.last_check.as_ref(), Some(&first));
        assert_eq!(goal.checked, 1);
        // Timed close to it, with the same words, it is that check too.
        caught_up(&mut goal, &checked(Some(first.at * 1000 + 800)), Some(1));
        assert_eq!(goal.checked, 1);
        // Later, it is the next.
        caught_up(&mut goal, &checked(Some(first.at * 1000 + 60_000)), Some(1));
        assert_eq!(goal.last_check.as_ref().map(|check| check.n), Some(2));
    }

    #[test]
    fn a_goal_adopted_met_keeps_where_it_was_met() {
        let held = Held {
            ended: Some(Box::new(GoalSaid::Met {
                objective: "ship".into(),
                reason: "done".into(),
                iterations: None,
                tokens: None,
                seconds: None,
            })),
            ended_at: Some(5_000),
            ended_after: Some("msg_9".into()),
            ..checked(Some(4_000))
        };
        let goal = adopted_from(&held, Some(1)).unwrap().unwrap();
        assert_eq!(goal.status, GoalStatus::Met);
        let met = goal.met_check.unwrap();
        assert_eq!(
            (met.n, met.at, met.ms, met.after.as_deref()),
            (2, 5, Some(5_000), Some("msg_9"))
        );
        assert_eq!(goal.last_check.unwrap().n, 1);
    }
}
