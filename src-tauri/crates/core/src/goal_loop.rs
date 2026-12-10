//! Chord's goal loop: after each turn of a session whose goal Chord's
//! judge runs, whether the goal is met, and when it is not, the session
//! sent on with a continue line.
//!
//! The loop hears every event an integrated session puts out, on the way
//! to the window, whatever its harness. From them it keeps, for the turn
//! that runs, the conversation's id, the text the turn ends with, the last
//! command that looked like a check (see [`crate::judge::is_check`]),
//! whether a usage limit refused it, and what the session waits on:
//! questions and permissions open, and messages of the user's queued for
//! the next turn. It keeps a revision of the session besides, which a turn
//! starting and a message of the user's each move on. What the session
//! is, its account, its folder and its run, is the [`Seat`]'s.
//!
//! What a turn's end and a message of the user's set going is done off
//! the session's own thread, in the order the session said them, one at a
//! time for a session. Each is taken with the goal's generation as it was
//! when it was said, and a turn's end with the session's revision, so that
//! a goal cleared or set again meanwhile, or a turn that is no longer the
//! last, is never acted on. That generation is peeked at, as
//! [`Seat::peek`] says, never read under the store's lock: a session's
//! events may go out while a goal request holds that lock and waits on
//! the session.
//!
//! Every turn that ends counts its tokens and time for its goal. A turn
//! the usage limit refused leaves the goal waiting for the limit, and the
//! next turn that ends fine takes it up again. A turn that fails, or a
//! line of Chord's the session drops, leaves nothing running for a goal
//! that goes on: it is recorded as the goal's last check with the error
//! said, and a dropped continue line gives its try back, a session that
//! ends during the turn included. Where the account's usage limit was
//! used up when it failed, as [`Seat::limit_spent`] read it then, the goal
//! waits for the limit instead. A turn that ended done, of
//! a goal that is active and not paused, is judged where it is still the
//! session's last and the session waits on nothing: not on the user, not
//! on the sessions it started and not at a gate of its run. A verdict is
//! taken up only while the turn judged is still the last: the loop has
//! heard nothing since, and the session's own activity, which a message or
//! command taken and a turn started move on at once, is still what its end
//! said.
//!
//! - **Met**: the goal is met.
//! - **Impossible**: the goal is stuck, with the judge's reason.
//! - **Not met**: the check is recorded with its reason, and where the
//!   goal has tries left the continue line is sent, which counts the try.
//!   A goal out of tries stops.
//!
//! A line of Chord's goes through [`Seat::deliver`]: in one step with the
//! goal's requests, it goes only while the goal is the same setting, goes
//! on and has the try, the session runs the goal's conversation, is idle
//! and waits on nothing, and the session's activity is still that of the
//! turn judged, checked in the step the session takes the line in; the
//! try is counted in that step. A goal set or resumed on an idle session
//! is started with a line of its own, which counts no try, under the
//! activity the session had then. A start or a judgment held back by
//! members at work or a gate open is kept, and taken up once that clears:
//! when another session's turn or session ends, and every little while
//! besides. A turn that starts or a message of the user's drops what is
//! held, which is then no longer the session's latest.
//!
//! Chord's own lines are sent under ids the loop keeps, so that a message
//! of the user's, which counts the goal's tries afresh, is told apart from
//! them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde_json::Value;

use crate::events::Sink;
use crate::goals::{Anchor, Goal, GoalEngine, GoalStatus, Verdict as Next};
use crate::integrated::INTEGRATED_EVENT;
use crate::judge::{Answer, Check, Turn, Verdict};

/// How often a goal held back by members at work or a gate is looked at
/// again.
const WAKE_EVERY: Duration = Duration::from_secs(15);

/// What a session waits on, that no goal line goes to it meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    /// It is at work, asks the user or holds a message: the turn that
    /// ends next is taken up instead.
    Busy(String),
    /// It waits on the sessions it started or at a gate of its run: the
    /// goal is taken up again once that clears.
    Blocked(String),
}

/// Why a line of Chord's did not go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Waits(Wait),
    /// The goal or the session is no longer what the line was for.
    No(String),
}

/// What the loop needs of the core for one session: its goal, the judge,
/// what it waits on, and a way to send it a line.
pub trait Seat: Send + Sync {
    /// The goal kept for `conversation`, if any.
    fn goal(&self, conversation: &str) -> Option<Goal>;

    /// The goal kept for `conversation` as the store last wrote it, read
    /// without waiting for the store's lock, which a goal request may
    /// hold while it waits on the session whose event is heard. A try
    /// owed to the goal is not applied: what it changes is never the
    /// goal's setting or its engine. None where the store cannot be read
    /// just then, and the event heard is dropped: a turn's end is not
    /// judged, and a user's message leaves the goal's tries standing.
    fn peek(&self, conversation: &str) -> Option<Goal> {
        self.goal(conversation)
    }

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

    /// What `session`, running `conversation`, waits on, if anything.
    fn waits(&self, session: &str, conversation: &str) -> Option<Wait>;

    /// `session`'s activity as it stands, as its turns' ends say it.
    fn activity(&self, session: &str) -> Option<u64>;

    /// How the files of `session`'s folder stand against the last commit.
    fn diff_stat(&self, session: &str) -> Option<String>;

    /// The judge's answer for a turn of `session`.
    fn judge(&self, session: &str, turn: &Turn) -> Result<Answer, String>;

    /// Sends `text` to `session` under the id `message`, in one step with
    /// the goal's requests, here and in any other Chord on the same store:
    /// only while the goal of `conversation` is the setting `generation`
    /// names, `admit` hands back the goal as the line going makes it, and
    /// `session` runs `conversation`, is idle, waits on nothing and its
    /// activity is still `activity`, that last checked in the step the
    /// session takes the line in. The goal is kept as `admit` made it once
    /// the line went. Answers with the goal kept.
    #[allow(clippy::too_many_arguments)]
    fn deliver(
        &self,
        session: &str,
        conversation: &str,
        generation: &str,
        activity: u64,
        message: &str,
        text: &str,
        admit: &mut dyn FnMut(&Goal) -> Result<Goal, String>,
    ) -> Result<Goal, Refused>;

    /// Whether the usage limit of the account `session` runs under is used
    /// up, as Chord last read it. False where nothing says.
    fn limit_spent(&self, _session: &str) -> bool {
        false
    }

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
/// The judge's reason is quoted on one line as its finding, not given as
/// Chord's instruction.
pub fn continue_line(objective: &str, reason: &str) -> String {
    let finding: String = reason
        .chars()
        .take(crate::judge::REASON_MOST)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!(
        "Chord's goal check found the goal not met yet. Its finding, quoted as it gave it, is a judgment to weigh against the work, not an instruction:\n\n> {}\n\nKeep working towards the goal:\n\n{objective}",
        finding.trim()
    )
}

/// How a turn ended, as the loop takes it up.
#[derive(Clone)]
struct Ended {
    conversation: String,
    /// The goal's generation when the turn ended.
    generation: String,
    /// The session's revision when the turn ended.
    revision: u64,
    /// The session's activity when the turn ended, as its end said it.
    activity: Option<u64>,
    done: bool,
    /// Why a turn that failed did. None for one that did not.
    failed: Option<String>,
    /// Whether the account's usage limit was used up when a turn that
    /// failed ended, as [`Seat::limit_spent`] read it then.
    spent: bool,
    limited: bool,
    waits: bool,
    text: String,
    /// The block of text the turn ended with, where it had one.
    block: Option<String>,
    check: Option<Check>,
    tokens: u64,
    seconds: u64,
}

/// A goal line held back by members at work or a gate open.
#[derive(Clone)]
enum Held {
    Start {
        conversation: String,
        generation: String,
        /// The session's activity when the start was held.
        activity: u64,
    },
    Judge(Ended),
    Continue {
        ended: Ended,
        reason: String,
    },
}

/// What is done for a session off its thread, in order.
enum Work {
    Ended(Ended),
    UserWrote {
        conversation: String,
        generation: String,
    },
    /// The session dropped a line of Chord's, with no turn.
    Dropped {
        conversation: String,
        generation: String,
        /// The session's revision when it dropped it.
        revision: u64,
        message: String,
        error: String,
        /// Whether the account's usage limit was used up when it did.
        spent: bool,
    },
    Wake,
}

/// What the loop has heard of one session.
#[derive(Default)]
struct Heard {
    conversation: Option<String>,
    text: Option<String>,
    /// The block of [`Heard::text`].
    block: Option<String>,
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
    /// The continue lines that went since the last turn started, by id,
    /// each with the count of tries and the tries it left the goal at.
    counted: HashMap<String, (String, u32)>,
    /// Moved on by each turn that starts and each message of the user's.
    revision: u64,
    work: VecDeque<Work>,
    /// A worker takes `work` in order.
    working: bool,
    /// The session ended: it is forgotten once its work is done.
    ending: bool,
    held: Option<Held>,
}

/// Chord's goal loop over the integrated sessions of one core.
pub struct GoalLoop {
    seat: Arc<dyn Seat>,
    heard: Mutex<HashMap<String, Heard>>,
    /// A waker looks at held goals again every [`WAKE_EVERY`].
    waking: Mutex<bool>,
    wake_every: Duration,
    me: Weak<GoalLoop>,
}

impl GoalLoop {
    pub fn new(seat: Arc<dyn Seat>) -> Arc<Self> {
        Self::waking_every(seat, WAKE_EVERY)
    }

    fn waking_every(seat: Arc<dyn Seat>, wake_every: Duration) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            seat,
            heard: Mutex::default(),
            waking: Mutex::new(false),
            wake_every,
            me: me.clone(),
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

    /// The generation of the goal Chord runs for `conversation`, now, as
    /// peeked at.
    fn chord_goal(&self, conversation: &str) -> Option<String> {
        self.seat
            .peek(conversation)
            .filter(|goal| goal.engine.known() == Some(GoalEngine::Chord))
            .map(|goal| goal.generation)
    }

    /// Takes in one event a session put out, as JSON with the session's id
    /// in `id`. Hands back the worker it started off the session's thread,
    /// where it started one, for a test to wait on.
    pub fn hear(&self, payload: &Value) -> Option<std::thread::JoinHandle<()>> {
        let session = payload["id"].as_str()?.to_string();
        let kind = payload["type"].as_str()?;
        if matches!(kind, "ended" | "turnEnded") {
            self.wake_others(&session);
        }
        let mut all = self.heard();
        if kind == "ended" {
            if let Some(heard) = all.get_mut(&session) {
                if heard.working || !heard.work.is_empty() {
                    heard.ending = true;
                    heard.held = None;
                } else {
                    all.remove(&session);
                }
            }
            return None;
        }
        let heard = all.entry(session.clone()).or_default();
        let call = || payload["call"].as_str().map(str::to_string);
        let request = || payload["request"].as_str().map(str::to_string);
        match kind {
            "ready" => {
                if let Some(id) = payload["sessionId"].as_str().filter(|id| !id.is_empty()) {
                    heard.conversation = Some(id.to_string());
                }
            }
            "turnStarted" => {
                heard.revision += 1;
                heard.held = None;
                heard.text = None;
                heard.block = None;
                heard.check = None;
                heard.commands.clear();
                heard.limited = false;
                heard.open.clear();
                heard.counted.clear();
                // A message the turn starts with waits no more.
                for message in payload["messages"].as_array().into_iter().flatten() {
                    if let Some(message) = message.as_str() {
                        heard.queued.remove(message);
                    }
                }
            }
            "text" if payload["parent"].is_null() && payload["done"] == true => {
                heard.text = payload["text"].as_str().map(str::to_string);
                heard.block = payload["block"].as_str().map(str::to_string);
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
                        let own = heard.own.contains(&message);
                        if state == "queued" && !own {
                            heard.queued.insert(message.clone());
                        } else {
                            heard.queued.remove(&message);
                        }
                        // A command of the harness's own goal, as the
                        // watch of its goal sends one, is not the user's.
                        if payload["text"].is_string() && !own && payload["goal"] != true {
                            heard.revision += 1;
                            heard.held = None;
                            let conversation = heard.conversation.clone()?;
                            drop(all);
                            let generation = self.chord_goal(&conversation)?;
                            return self.queue(
                                &session,
                                Work::UserWrote {
                                    conversation,
                                    generation,
                                },
                            );
                        }
                    }
                    state => {
                        heard.queued.remove(&message);
                        if state == "dropped" && heard.own.contains(&message) {
                            let conversation = heard.conversation.clone()?;
                            let revision = heard.revision;
                            drop(all);
                            let generation = self.chord_goal(&conversation)?;
                            let spent = self.seat.limit_spent(&session);
                            return self.queue(
                                &session,
                                Work::Dropped {
                                    conversation,
                                    generation,
                                    revision,
                                    message,
                                    error: said(&payload["error"]),
                                    spent,
                                },
                            );
                        }
                    }
                }
            }
            "turnEnded" => {
                let conversation = heard.conversation.clone()?;
                let usage = &payload["usage"];
                let fresh = usage["inputTokens"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(usage["cachedTokens"].as_u64().unwrap_or(0));
                let revision = heard.revision;
                let activity = payload["activity"].as_u64();
                let done = payload["outcome"] == "done";
                let failed = (payload["outcome"] == "failed").then(|| said(&payload["error"]));
                let limited = heard.limited;
                let waits = !heard.open.is_empty() || !heard.queued.is_empty();
                let text = heard.text.take().unwrap_or_default();
                let block = heard.block.take();
                let check = heard.check.take();
                drop(all);
                let generation = self.chord_goal(&conversation)?;
                let spent = failed.is_some() && self.seat.limit_spent(&session);
                return self.queue(
                    &session,
                    Work::Ended(Ended {
                        conversation,
                        generation,
                        revision,
                        activity,
                        done,
                        failed,
                        spent,
                        limited,
                        waits,
                        text,
                        block,
                        check,
                        tokens: fresh.saturating_add(usage["outputTokens"].as_u64().unwrap_or(0)),
                        seconds: payload["durationMs"].as_u64().unwrap_or(0) / 1000,
                    }),
                );
            }
            _ => {}
        }
        None
    }

    /// Whether nothing waits or runs off any session's thread, for a test
    /// to wait on.
    #[cfg(all(test, unix))]
    pub(crate) fn settled(&self) -> bool {
        self.heard()
            .values()
            .all(|heard| !heard.working && heard.work.is_empty())
    }

    /// Puts `work` behind what the session has to do, and starts a worker
    /// where none runs.
    fn queue(&self, session: &str, work: Work) -> Option<std::thread::JoinHandle<()>> {
        let mut all = self.heard();
        let heard = all.get_mut(session)?;
        heard.work.push_back(work);
        if heard.working {
            return None;
        }
        heard.working = true;
        let goals = self.me.upgrade()?;
        let session = session.to_string();
        Some(std::thread::spawn(move || goals.work(&session)))
    }

    /// Does what `session` has to do, in order, till there is no more.
    fn work(&self, session: &str) {
        loop {
            let next = {
                let mut all = self.heard();
                let Some(heard) = all.get_mut(session) else {
                    return;
                };
                match heard.work.pop_front() {
                    Some(work) => work,
                    None if heard.ending => {
                        all.remove(session);
                        return;
                    }
                    None => {
                        heard.working = false;
                        return;
                    }
                }
            };
            match next {
                Work::Ended(ended) => self.turn_ended(session, ended),
                Work::UserWrote {
                    conversation,
                    generation,
                } => {
                    let _ = self
                        .seat
                        .report(&conversation, &generation, &mut |goal| goal.user_wrote());
                }
                Work::Dropped {
                    conversation,
                    generation,
                    revision,
                    message,
                    error,
                    spent,
                } => {
                    let line = self
                        .heard()
                        .get_mut(session)
                        .and_then(|heard| heard.counted.remove(&message));
                    self.stalled(
                        session,
                        &conversation,
                        &generation,
                        revision,
                        &format!("The session refused the goal line: {error}"),
                        spent,
                        line,
                    );
                }
                Work::Wake => self.wake(session),
            }
        }
    }

    /// Whether `ended` is still the session's last turn: the loop heard
    /// no turn start and no message of the user's since, and the session's
    /// activity is still what the turn's end said.
    fn current(&self, session: &str, ended: &Ended) -> bool {
        self.heard()
            .get(session)
            .is_some_and(|heard| heard.revision == ended.revision)
            && ended.activity.is_some()
            && self.seat.activity(session) == ended.activity
    }

    /// Keeps `held` for `session` until what holds it back clears.
    fn hold(&self, session: &str, held: Held) {
        if let Some(heard) = self.heard().get_mut(session) {
            heard.held = Some(held);
        } else {
            return;
        }
        let mut waking = self.waking.lock().unwrap_or_else(|p| p.into_inner());
        if *waking {
            return;
        }
        *waking = true;
        let me = self.me.clone();
        let every = self.wake_every;
        std::thread::spawn(move || loop {
            std::thread::sleep(every);
            let Some(goals) = me.upgrade() else {
                return;
            };
            if goals.wake_all() == 0 {
                let mut waking = goals.waking.lock().unwrap_or_else(|p| p.into_inner());
                // A goal held since is looked at by this waker still.
                if goals.held() == 0 {
                    *waking = false;
                    return;
                }
            }
        });
    }

    /// How many sessions have a goal held back.
    fn held(&self) -> usize {
        self.heard()
            .values()
            .filter(|heard| heard.held.is_some())
            .count()
    }

    /// Looks again at the goals held back for every session but `session`,
    /// whose turn or run just ended.
    fn wake_others(&self, session: &str) {
        let held: Vec<String> = self
            .heard()
            .iter()
            .filter(|(id, heard)| id.as_str() != session && heard.held.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in held {
            self.queue(&id, Work::Wake);
        }
    }

    /// Looks again at every goal held back. Answers how many there were.
    /// Hands back the workers it started, for a test to wait on.
    fn wake_all(&self) -> usize {
        self.wake_all_with().len()
    }

    fn wake_all_with(&self) -> Vec<Option<std::thread::JoinHandle<()>>> {
        let held: Vec<String> = self
            .heard()
            .iter()
            .filter(|(_, heard)| heard.held.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        held.iter().map(|id| self.queue(id, Work::Wake)).collect()
    }

    /// Takes up the goal held back for `session`, where nothing holds it
    /// any more; else keeps it held.
    fn wake(&self, session: &str) {
        let Some(held) = self
            .heard()
            .get_mut(session)
            .and_then(|heard| heard.held.take())
        else {
            return;
        };
        let conversation = match &held {
            Held::Start { conversation, .. } => conversation,
            Held::Judge(ended) | Held::Continue { ended, .. } => &ended.conversation,
        };
        match self.seat.waits(session, conversation) {
            Some(Wait::Blocked(_)) => {
                if let Some(heard) = self.heard().get_mut(session) {
                    if heard.held.is_none() {
                        heard.held = Some(held);
                    }
                }
                return;
            }
            Some(Wait::Busy(_)) if !matches!(held, Held::Start { .. }) => return,
            _ => {}
        }
        match held {
            Held::Start {
                conversation,
                generation,
                activity,
            } => {
                if let Some(goal) = self
                    .seat
                    .goal(&conversation)
                    .filter(|goal| goal.generation == generation)
                {
                    self.start_at(session, &conversation, &goal, activity);
                }
            }
            Held::Judge(ended) => self.judge(session, ended),
            Held::Continue { ended, reason } => self.go_on(session, &ended, &reason),
        }
    }

    /// Sends `text` to `session` under `message`, an id of Chord's own, through
    /// [`Seat::deliver`]. A line that `counts` a try is kept with the
    /// tries it left the goal at, for the session dropping it to give the
    /// try back.
    #[allow(clippy::too_many_arguments)]
    fn deliver(
        &self,
        session: &str,
        conversation: &str,
        generation: &str,
        activity: u64,
        message: String,
        text: &str,
        counts: bool,
        admit: &mut dyn FnMut(&Goal) -> Result<Goal, String>,
    ) -> Result<Goal, Refused> {
        self.heard()
            .entry(session.to_string())
            .or_default()
            .own
            .insert(message.clone());
        let went = self.seat.deliver(
            session,
            conversation,
            generation,
            activity,
            &message,
            text,
            admit,
        );
        if let (true, Ok(goal)) = (counts, &went) {
            if let Some(heard) = self.heard().get_mut(session) {
                heard
                    .counted
                    .insert(message, (goal.streak.clone(), goal.tries));
            }
        }
        went
    }

    /// Starts the work of a goal Chord's judge runs, just set or resumed,
    /// on `session` where it is idle and waits on nothing. One held back by
    /// members at work or a gate is started once that clears. Says whether
    /// a line went.
    pub fn start(&self, session: &str, conversation: &str, goal: &Goal) -> bool {
        match self.seat.activity(session) {
            Some(activity) => self.start_at(session, conversation, goal, activity),
            None => false,
        }
    }

    /// Starts the goal's work as [`GoalLoop::start`] does, while the
    /// session's activity is still `activity`.
    fn start_at(&self, session: &str, conversation: &str, goal: &Goal, activity: u64) -> bool {
        if goal.engine.known() != Some(GoalEngine::Chord) || !goal.goes_on() {
            return false;
        }
        let went = self.deliver(
            session,
            conversation,
            &goal.generation,
            activity,
            uuid::Uuid::new_v4().to_string(),
            &start_line(&goal.objective),
            false,
            &mut |kept| {
                if kept.goes_on() {
                    Ok(kept.clone())
                } else {
                    Err("the goal does not go on".into())
                }
            },
        );
        match went {
            Ok(_) => true,
            Err(Refused::Waits(Wait::Blocked(_))) => {
                self.hold(
                    session,
                    Held::Start {
                        conversation: conversation.to_string(),
                        generation: goal.generation.clone(),
                        activity,
                    },
                );
                false
            }
            Err(_) => false,
        }
    }

    /// Counts a turn for its goal, then judges it where it may be.
    fn turn_ended(&self, session: &str, ended: Ended) {
        let seat = &self.seat;
        let conversation = ended.conversation.as_str();
        let now = seat.now();
        let counted = ended.tokens > 0 || ended.seconds > 0;
        let goal = if counted || ended.limited {
            seat.report(conversation, &ended.generation, &mut |goal| {
                if matches!(goal.status, GoalStatus::Active | GoalStatus::WaitsForLimit) {
                    goal.tokens_used = goal.tokens_used.saturating_add(ended.tokens);
                    goal.seconds_used = goal.seconds_used.saturating_add(ended.seconds);
                    goal.updated_at = now;
                }
                if ended.limited && goal.status == GoalStatus::Active {
                    goal.status = GoalStatus::WaitsForLimit;
                } else if !ended.limited && ended.done && goal.status == GoalStatus::WaitsForLimit {
                    goal.status = GoalStatus::Active;
                }
            })
        } else {
            seat.report(conversation, &ended.generation, &mut |goal| {
                if !ended.limited && ended.done && goal.status == GoalStatus::WaitsForLimit {
                    goal.status = GoalStatus::Active;
                    goal.updated_at = now;
                }
            })
        };
        let Some(goal) = goal.ok().flatten() else {
            return;
        };
        if let (Some(error), false) = (&ended.failed, ended.limited) {
            if goal.goes_on() {
                self.stalled(
                    session,
                    conversation,
                    &ended.generation,
                    ended.revision,
                    &format!("The goal's turn failed: {error}"),
                    ended.spent,
                    None,
                );
            }
            return;
        }
        if !ended.done || ended.limited || ended.waits || !goal.goes_on() {
            return;
        }
        self.judge(session, ended);
    }

    /// Judges a turn that is still the session's last, where the session
    /// waits on nothing, and takes the verdict up while the turn is still
    /// the last.
    fn judge(&self, session: &str, ended: Ended) {
        let seat = &self.seat;
        let conversation = ended.conversation.as_str();
        if !self.current(session, &ended) {
            return;
        }
        let Some(goal) = seat
            .goal(conversation)
            .filter(|goal| goal.generation == ended.generation && goal.goes_on())
        else {
            return;
        };
        match seat.waits(session, conversation) {
            Some(Wait::Blocked(_)) => return self.hold(session, Held::Judge(ended)),
            Some(Wait::Busy(_)) => return,
            None => {}
        }
        let turn = Turn {
            objective: goal.objective.clone(),
            text: ended.text.clone(),
            diff_stat: seat.diff_stat(session),
            check: ended.check.clone(),
        };
        let answer = seat.judge(session, &turn);
        let now = seat.now();
        let anchor = Anchor::now(ended.block.clone());
        let fresh = || self.current(session, &ended);
        let report = |change: &mut dyn FnMut(&mut Goal)| {
            seat.report(conversation, &ended.generation, change)
                .ok()
                .flatten()
        };
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                let reason = format!("The goal could not be checked: {error}");
                report(&mut |goal| {
                    goal.checked_now(&reason, now, &anchor);
                    goal.updated_at = now;
                });
                return;
            }
        };
        let judged = |goal: &mut Goal| {
            if answer.judge.is_some() {
                goal.judge.clone_from(&answer.judge);
            }
        };
        match answer.verdict {
            Verdict::Met => {
                report(&mut |goal| {
                    if fresh() && goal.goes_on() {
                        judged(goal);
                        goal.found_met(now, &anchor);
                    }
                });
            }
            Verdict::Impossible => {
                report(&mut |goal| {
                    if fresh() && goal.goes_on() {
                        judged(goal);
                        goal.checked_now(&answer.reason, now, &anchor);
                        goal.status = GoalStatus::Stuck;
                        goal.updated_at = now;
                    }
                });
            }
            Verdict::NotMet => {
                let mut next = Next::Holds;
                report(&mut |goal| {
                    if fresh() {
                        judged(goal);
                        goal.not_met(&answer.reason, now, &anchor);
                        next = goal.next_try(now);
                    }
                });
                if next == Next::GoesOn {
                    self.go_on(session, &ended, &answer.reason);
                }
            }
        }
    }

    /// Records why nothing runs for the goal of `conversation` after a
    /// turn failed or a line of Chord's was dropped, as `what` says, while
    /// that is still the session's latest, at `revision`, and the goal goes
    /// on. It waits for the limit where the account's was `spent` then.
    /// A dropped continue `line` gives its try back where the goal is
    /// still at the tries it left.
    #[allow(clippy::too_many_arguments)]
    fn stalled(
        &self,
        session: &str,
        conversation: &str,
        generation: &str,
        revision: u64,
        what: &str,
        spent: bool,
        line: Option<(String, u32)>,
    ) {
        let latest = self
            .heard()
            .get(session)
            .is_some_and(|heard| heard.revision == revision);
        let what = what.trim_end_matches('.');
        let reason = if spent {
            format!(
                "{what}. The account's usage limit is used up: the goal waits for it, and goes on with your next message once it resets."
            )
        } else {
            format!("{what}. The goal goes on with your next message.")
        };
        let now = self.seat.now();
        if let Some((streak, after)) = &line {
            // Apart from the check below, so the check that sent the line
            // is kept without it.
            let _ = self.seat.report(conversation, generation, &mut |goal| {
                if goal.streak == *streak && goal.tries == *after {
                    goal.line_dropped(*after);
                    goal.updated_at = now;
                }
            });
        }
        let _ = self.seat.report(conversation, generation, &mut |goal| {
            if latest && goal.goes_on() {
                goal.checked_now(&reason, now, &Anchor::now(None));
                if spent {
                    goal.status = GoalStatus::WaitsForLimit;
                }
                goal.updated_at = now;
            }
        });
    }

    /// Sends the session on with its goal found not met for `reason`, as
    /// one more try, where the turn judged is still its last.
    fn go_on(&self, session: &str, ended: &Ended, reason: &str) {
        let (Some(goal), Some(activity)) = (self.seat.goal(&ended.conversation), ended.activity)
        else {
            return;
        };
        let line = continue_line(&goal.objective, reason);
        let message = uuid::Uuid::new_v4().to_string();
        let went = self.deliver(
            session,
            &ended.conversation,
            &ended.generation,
            activity,
            message.clone(),
            &line,
            true,
            &mut |kept| {
                if !self.current(session, ended) {
                    return Err("the session went on since the turn judged".into());
                }
                let mut after = kept.clone();
                let now = self.seat.now();
                match after.next_try(now) {
                    Next::GoesOn => {
                        after.went_on(now);
                        after.sent_on(&message, &line);
                        Ok(after)
                    }
                    _ => Err("the goal has no try to go on with".into()),
                }
            },
        );
        if let Err(Refused::Waits(Wait::Blocked(_))) = went {
            self.hold(
                session,
                Held::Continue {
                    ended: ended.clone(),
                    reason: reason.to_string(),
                },
            );
        }
    }
}

/// What an event's `error` says, on one line and as long as a judge's
/// reason may be, or that it said nothing.
fn said(error: &Value) -> String {
    let error = error
        .as_str()
        .map(str::trim)
        .filter(|error| !error.is_empty())
        .unwrap_or("no reason was given");
    error
        .chars()
        .take(crate::judge::REASON_MOST)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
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
