//! Chord's goal loop: after each turn of a session whose goal Chord's
//! judge runs, whether the goal is met, and when it is not, the session
//! sent on with a continue line.
//!
//! The loop hears every event an integrated session puts out, on the way
//! to the window, whatever its harness. From them it keeps, for the turn
//! that runs, the conversation's id, the text the turn ends with, the last
//! check it ran (see [`crate::judge::is_check`]), whether a usage limit
//! refused it, and what the session waits on: questions and permissions
//! open, and messages of the user's queued for the next turn. What the
//! session is, its account, its folder and its run, is the [`Seat`]'s.
//!
//! When a turn ends, its tokens and time count for the goal. A turn the
//! usage limit refused leaves the goal waiting for the limit, and the
//! next turn that ends fine takes it up again. A turn that ended done, of
//! a goal that is active and not paused, is judged, unless the session
//! waits on the user, on its members or at a gate. The judge runs off the
//! session's own thread, one at a time for a session.
//!
//! - **Met**: the goal is met.
//! - **Impossible**: the goal is stuck, with the judge's reason.
//! - **Not met**: the check is recorded with its reason, and where the
//!   goal has tries left and the session still waits on nothing, the
//!   continue line is sent. The try counts once the line went. A goal out
//!   of tries stops.
//!
//! Chord's own lines are sent under ids the loop keeps, so that a message
//! of the user's, which counts the goal's tries afresh, is told apart from
//! them. A goal set or resumed on an idle session is started with a line
//! of its own, which counts no try.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

use crate::events::Sink;
use crate::goals::{Goal, GoalCheck, GoalEngine, GoalStatus, Verdict as Next};
use crate::integrated::INTEGRATED_EVENT;
use crate::judge::{Answer, Check, Turn, Verdict};

/// What the loop needs of the core for one session: its goal, the judge,
/// what it waits on, and a way to send it a line.
pub trait Seat: Send + Sync {
    /// The goal kept for `conversation`, if any.
    fn goal(&self, conversation: &str) -> Option<Goal>;

    /// Makes `change` to the goal of `conversation` while it is the
    /// setting `generation` names, in order with the goal's requests.
    /// Answers with the goal kept, or None where it was cleared or set
    /// again.
    fn report(
        &self,
        conversation: &str,
        generation: &str,
        change: &mut dyn FnMut(&mut Goal),
    ) -> Result<Option<Goal>, String>;

    /// Why `session`, running `conversation`, may not be sent a goal line
    /// now: it is not idle, it asks the user, it waits on the sessions it
    /// started or at a gate of its run. None where it may.
    fn waits(&self, session: &str, conversation: &str) -> Option<String>;

    /// How the files of `session`'s folder stand against the last commit.
    fn diff_stat(&self, session: &str) -> Option<String>;

    /// The judge's answer for a turn of `session`.
    fn judge(&self, session: &str, turn: &Turn) -> Result<Answer, String>;

    /// Sends `text` to `session` as a message under the id `message`.
    fn send(&self, session: &str, message: &str, text: &str) -> Result<(), String>;

    /// Now, in seconds since the epoch.
    fn now(&self) -> u64 {
        crate::integrated::now_seconds()
    }
}

/// The line that starts a goal's work.
pub fn start_line(objective: &str) -> String {
    format!("Work towards this goal until it is met:\n\n{objective}")
}

/// The line that sends a session on with a goal the judge found not met.
pub fn continue_line(objective: &str, reason: &str) -> String {
    format!(
        "Chord checked the goal and it is not met yet: {reason}\n\nKeep working towards the goal:\n\n{objective}"
    )
}

/// What the loop has heard of one session.
#[derive(Default)]
struct Heard {
    conversation: Option<String>,
    text: Option<String>,
    check: Option<Check>,
    /// The shell commands of the turn's tool calls, by call.
    commands: HashMap<String, Option<String>>,
    limited: bool,
    /// Questions and permissions open, by request.
    open: HashSet<String>,
    /// Messages of the user's waiting for a turn.
    queued: HashSet<String>,
    /// The ids of the lines Chord sent.
    own: HashSet<String>,
    /// A judge runs for it.
    judging: bool,
}

/// How a turn ended, as the loop takes it up.
struct Ended {
    conversation: String,
    done: bool,
    limited: bool,
    waits: bool,
    text: String,
    check: Option<Check>,
    tokens: u64,
    seconds: u64,
}

/// Chord's goal loop over the integrated sessions of one core.
pub struct GoalLoop {
    seat: Arc<dyn Seat>,
    heard: Mutex<HashMap<String, Heard>>,
}

impl GoalLoop {
    pub fn new(seat: Arc<dyn Seat>) -> Arc<Self> {
        Arc::new(Self {
            seat,
            heard: Mutex::default(),
        })
    }

    fn heard(&self) -> MutexGuard<'_, HashMap<String, Heard>> {
        self.heard.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// A sink for integrated sessions: every event goes on to `sink`, and
    /// the loop hears it after.
    pub fn tap(self: &Arc<Self>, sink: Arc<dyn Sink>) -> Arc<dyn Sink> {
        Arc::new(Tap {
            sink,
            goals: Arc::clone(self),
        })
    }

    /// Takes in one event a session put out, as JSON with the session's id
    /// in `id`. Hands back the work it started off the session's thread,
    /// for a test to wait on.
    pub fn hear(self: &Arc<Self>, payload: &Value) -> Option<std::thread::JoinHandle<()>> {
        let session = payload["id"].as_str()?.to_string();
        let mut all = self.heard();
        if payload["type"] == "ended" {
            all.remove(&session);
            return None;
        }
        let heard = all.entry(session.clone()).or_default();
        let call = || payload["call"].as_str().map(str::to_string);
        let request = || payload["request"].as_str().map(str::to_string);
        match payload["type"].as_str()? {
            "ready" => {
                if let Some(id) = payload["sessionId"].as_str().filter(|id| !id.is_empty()) {
                    heard.conversation = Some(id.to_string());
                }
            }
            "turnStarted" => {
                heard.text = None;
                heard.check = None;
                heard.commands.clear();
                heard.limited = false;
                heard.open.clear();
            }
            "text" if payload["parent"].is_null() && payload["done"] == true => {
                heard.text = payload["text"].as_str().map(str::to_string);
            }
            "toolStarted" if payload["parent"].is_null() && payload["kind"] == "command" => {
                heard.commands.insert(call()?, None);
            }
            "toolInput" => {
                if let Some(command) = heard.commands.get_mut(&call()?) {
                    *command = command_of(&payload["input"]).or(command.take());
                }
            }
            "toolFinished" => {
                if let Some(Some(command)) = heard.commands.remove(&call()?) {
                    if crate::judge::is_check(&command) {
                        heard.check = Some(Check {
                            command,
                            exit_code: None,
                            failed: payload["error"] == true,
                        });
                    }
                }
            }
            "command" if payload["state"] == "done" => {
                let command = payload["text"].as_str().unwrap_or_default();
                if crate::judge::is_check(command) {
                    let exit_code = payload["exitCode"].as_i64().map(|code| code as i32);
                    heard.check = Some(Check {
                        command: command.to_string(),
                        exit_code,
                        failed: exit_code != Some(0),
                    });
                }
            }
            "limitReached" => heard.limited = true,
            "permissionAsked" | "questionAsked" => {
                heard.open.insert(request()?);
            }
            "withdrawn" | "answered" => {
                heard.open.remove(&request()?);
            }
            "message" => {
                let message = payload["message"].as_str()?.to_string();
                match payload["state"].as_str()? {
                    state @ ("sent" | "queued") => {
                        if state == "queued" && !heard.own.contains(&message) {
                            heard.queued.insert(message.clone());
                        } else {
                            heard.queued.remove(&message);
                        }
                        let first = payload["text"].is_string();
                        if first && !heard.own.contains(&message) {
                            let conversation = heard.conversation.clone()?;
                            drop(all);
                            let goals = Arc::clone(self);
                            return Some(std::thread::spawn(move || {
                                goals.user_wrote(&conversation);
                            }));
                        }
                    }
                    _ => {
                        heard.queued.remove(&message);
                    }
                }
            }
            "turnEnded" => {
                let conversation = heard.conversation.clone()?;
                if heard.judging {
                    return None;
                }
                let usage = &payload["usage"];
                let fresh = usage["inputTokens"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(usage["cachedTokens"].as_u64().unwrap_or(0));
                let ended = Ended {
                    conversation,
                    done: payload["outcome"] == "done",
                    limited: heard.limited,
                    waits: !heard.open.is_empty() || !heard.queued.is_empty(),
                    text: heard.text.take().unwrap_or_default(),
                    check: heard.check.take(),
                    tokens: fresh.saturating_add(usage["outputTokens"].as_u64().unwrap_or(0)),
                    seconds: payload["durationMs"].as_u64().unwrap_or(0) / 1000,
                };
                heard.judging = true;
                drop(all);
                let goals = Arc::clone(self);
                return Some(std::thread::spawn(move || {
                    goals.turn_ended(&session, ended);
                    if let Some(heard) = goals.heard().get_mut(&session) {
                        heard.judging = false;
                    }
                }));
            }
            _ => {}
        }
        None
    }

    /// The user wrote to the session: the goal's tries count afresh.
    fn user_wrote(&self, conversation: &str) {
        let Some(goal) = self.seat.goal(conversation).filter(|goal| goal.tries > 0) else {
            return;
        };
        let _ = self
            .seat
            .report(conversation, &goal.generation, &mut |goal| {
                goal.user_wrote()
            });
    }

    /// Sends `text` to `session` under an id of Chord's own.
    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        let message = uuid::Uuid::new_v4().to_string();
        self.heard()
            .entry(session.to_string())
            .or_default()
            .own
            .insert(message.clone());
        self.seat.send(session, &message, text)
    }

    /// Starts the work of a goal Chord's judge runs, just set or resumed,
    /// on `session` where it is idle and waits on nothing. Says whether a
    /// line went.
    pub fn start(&self, session: &str, conversation: &str, goal: &Goal) -> bool {
        if goal.engine.known() != Some(GoalEngine::Chord) || !goal.goes_on() {
            return false;
        }
        if self.seat.waits(session, conversation).is_some() {
            return false;
        }
        self.send(session, &start_line(&goal.objective)).is_ok()
    }

    fn turn_ended(&self, session: &str, ended: Ended) {
        let seat = &self.seat;
        let conversation = ended.conversation.as_str();
        let Some(mut goal) = seat.goal(conversation) else {
            return;
        };
        if goal.engine.known() != Some(GoalEngine::Chord) {
            return;
        }
        let generation = goal.generation.clone();
        let report = |change: &mut dyn FnMut(&mut Goal)| {
            seat.report(conversation, &generation, change)
                .ok()
                .flatten()
        };
        let now = seat.now();
        let counted = (ended.tokens > 0 || ended.seconds > 0) && goal.status == GoalStatus::Active;
        if counted || ended.limited || goal.status == GoalStatus::WaitsForLimit {
            let Some(kept) = report(&mut |goal| {
                if matches!(goal.status, GoalStatus::Active | GoalStatus::WaitsForLimit) {
                    goal.tokens_used = goal.tokens_used.saturating_add(ended.tokens);
                    goal.seconds_used = goal.seconds_used.saturating_add(ended.seconds);
                }
                if ended.limited && goal.status == GoalStatus::Active {
                    goal.status = GoalStatus::WaitsForLimit;
                } else if !ended.limited && ended.done && goal.status == GoalStatus::WaitsForLimit {
                    goal.status = GoalStatus::Active;
                }
                goal.updated_at = now;
            }) else {
                return;
            };
            goal = kept;
        }
        if !ended.done || ended.limited || ended.waits || !goal.goes_on() {
            return;
        }
        if seat.waits(session, conversation).is_some() {
            return;
        }
        let turn = Turn {
            objective: goal.objective.clone(),
            text: ended.text,
            diff_stat: seat.diff_stat(session),
            check: ended.check,
        };
        let answer = match seat.judge(session, &turn) {
            Ok(answer) => answer,
            Err(error) => {
                let reason = format!("The goal could not be checked: {error}");
                report(&mut |goal| {
                    goal.last_check = Some(GoalCheck::new(&reason, now));
                    goal.updated_at = now;
                });
                return;
            }
        };
        let now = seat.now();
        match answer.verdict {
            Verdict::Met => {
                report(&mut |goal| {
                    if goal.status == GoalStatus::Active {
                        goal.status = GoalStatus::Met;
                        goal.updated_at = now;
                    }
                });
            }
            Verdict::Impossible => {
                report(&mut |goal| {
                    goal.last_check = Some(GoalCheck::new(&answer.reason, now));
                    if goal.status == GoalStatus::Active {
                        goal.status = GoalStatus::Stuck;
                    }
                    goal.updated_at = now;
                });
            }
            Verdict::NotMet => {
                let mut next = Next::Holds;
                let Some(kept) = report(&mut |goal| {
                    goal.not_met(&answer.reason, now);
                    next = goal.next_try(now);
                }) else {
                    return;
                };
                if next != Next::GoesOn {
                    return;
                }
                // What changed while the judge ran: a pause, a clear, the
                // user, or a turn of its own.
                let still = seat
                    .goal(conversation)
                    .is_some_and(|goal| goal.generation == kept.generation && goal.goes_on());
                if !still || seat.waits(session, conversation).is_some() {
                    return;
                }
                let line = continue_line(&kept.objective, &answer.reason);
                if self.send(session, &line).is_ok() {
                    report(&mut |goal| goal.went_on(seat.now()));
                }
            }
        }
    }
}

/// The shell command a tool call's input names, in the shapes the
/// harnesses give it: a line, or its words.
fn command_of(input: &Value) -> Option<String> {
    let command = &input["command"];
    if let Some(line) = command.as_str() {
        return Some(line.to_string());
    }
    let words: Vec<&str> = command
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The sink the loop hears integrated sessions through.
struct Tap {
    sink: Arc<dyn Sink>,
    goals: Arc<GoalLoop>,
}

impl Sink for Tap {
    fn emit(&self, event: &str, payload: Value) {
        let heard = (event == INTEGRATED_EVENT).then(|| payload.clone());
        self.sink.emit(event, payload);
        if let Some(payload) = heard {
            self.goals.hear(&payload);
        }
    }
}

#[cfg(test)]
#[path = "goal_loop_tests.rs"]
mod tests;
