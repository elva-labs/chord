//! A goal Chord's judge runs for an Antigravity CLI session, against the
//! stand-in for `agy acp`: the session is a real integrated session over
//! ACP and its events go through Chord's goal loop, while the seat is a
//! stand-in for the core's. It keeps the goal itself, its judge answers
//! what each test gives it, and it has no store, lanes or journal of owed
//! tries; the core's seat, which is the same for every harness, is tested
//! with the loop. Chord's lines reach `agy` as `session/prompt`, as a
//! message of the user's does.

use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::*;
use crate::events::Sink;
use crate::goal_loop::{continue_line, start_line, GoalLoop, Refused, Seat, Wait};
use crate::goals::{Goal, GoalEngine, GoalStatus, MOST_TRIES};
use crate::integrated::SessionState;
use crate::judge::{Answer, Turn, Verdict};

const OBJECTIVE: &str = "make the tests pass";

/// The loop's seat for one agy session: the goal is kept here, the judge
/// answers in turn what the test gives it, and what the session is, what
/// it waits on and the lines sent to it are the real session's. A gate
/// of its run is open while the test says.
#[derive(Default)]
struct AgySeat {
    sessions: OnceLock<Arc<Sessions>>,
    goal: Mutex<Option<Goal>>,
    answers: Mutex<VecDeque<Answer>>,
    judged: Mutex<Vec<Turn>>,
    /// How many times a change was asked of the goal.
    reports: Mutex<usize>,
    gate: Mutex<bool>,
    /// What the account's limits say, for [`Seat::limit_spent`].
    spent: Mutex<Option<Option<u64>>>,
}

impl AgySeat {
    fn with(goal: Option<Goal>) -> Arc<Self> {
        let seat = Self::default();
        *seat.goal.lock().unwrap() = goal;
        Arc::new(seat)
    }

    fn answer(&self, verdict: Verdict, reason: &str) {
        self.answers.lock().unwrap().push_back(Answer {
            verdict,
            reason: reason.into(),
        });
    }

    fn kept(&self) -> Goal {
        self.goal.lock().unwrap().clone().unwrap()
    }

    fn set(&self, change: impl FnOnce(&mut Goal)) {
        change(self.goal.lock().unwrap().as_mut().unwrap());
    }

    fn judged(&self) -> Vec<Turn> {
        self.judged.lock().unwrap().clone()
    }

    fn reports(&self) -> usize {
        *self.reports.lock().unwrap()
    }

    fn sessions(&self) -> &Sessions {
        self.sessions.get().expect("the session started")
    }
}

impl Seat for AgySeat {
    fn goal(&self, _conversation: &str) -> Option<Goal> {
        self.goal.lock().unwrap().clone()
    }

    fn report(
        &self,
        _conversation: &str,
        generation: &str,
        change: &mut dyn FnMut(&mut Goal),
    ) -> Result<Option<Goal>, String> {
        let mut kept = self.goal.lock().unwrap();
        let reported = match kept.as_mut() {
            Some(goal) if goal.generation == generation => {
                change(goal);
                Some(goal.clone())
            }
            _ => None,
        };
        *self.reports.lock().unwrap() += 1;
        Ok(reported)
    }

    fn waits(&self, session: &str, _conversation: &str) -> Option<Wait> {
        let Ok((state, _)) = crate::integrated::standing(self.sessions(), session) else {
            return Some(Wait::Busy("the session is not running".into()));
        };
        match state {
            SessionState::Working => Some(Wait::Busy("the session is working".into())),
            SessionState::Asking => Some(Wait::Busy("the session asks the user".into())),
            SessionState::Idle if *self.gate.lock().unwrap() => {
                Some(Wait::Blocked("a gate of its run is open".into()))
            }
            SessionState::Idle => None,
        }
    }

    fn activity(&self, session: &str) -> Option<u64> {
        crate::integrated::activity(self.sessions(), session).ok()
    }

    fn diff_stat(&self, _session: &str) -> Option<String> {
        None
    }

    fn judge(&self, _session: &str, turn: &Turn) -> Result<Answer, String> {
        self.judged.lock().unwrap().push(turn.clone());
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| "no answer".to_string())
    }

    fn deliver(
        &self,
        session: &str,
        conversation: &str,
        generation: &str,
        activity: u64,
        message: &str,
        text: &str,
        admit: &mut dyn FnMut(&Goal) -> Result<Goal, String>,
    ) -> Result<Goal, Refused> {
        let goal = self
            .goal(conversation)
            .filter(|goal| goal.generation == generation)
            .ok_or_else(|| Refused::No("the goal was cleared or set again".into()))?;
        let after = admit(&goal).map_err(Refused::No)?;
        if let Some(wait) = self.waits(session, conversation) {
            return Err(Refused::Waits(wait));
        }
        crate::integrated::send_when_idle(
            self.sessions(),
            session,
            conversation,
            activity,
            message,
            text,
        )
        .map_err(Refused::No)?;
        *self.goal.lock().unwrap() = Some(after.clone());
        Ok(after)
    }

    fn limit_spent(&self, _session: &str) -> Option<Option<u64>> {
        *self.spent.lock().unwrap()
    }
}

/// Starts an agy session playing `scenario` whose events go through a
/// goal loop on `seat`.
fn begin_with_goals(name: &str, scenario: &str, seat: &Arc<AgySeat>) -> (Harness, Arc<GoalLoop>) {
    let goals = GoalLoop::new(Arc::clone(seat) as Arc<dyn Seat>);
    let h = start_heard(
        name,
        &ANTIGRAVITY_ACP,
        scenario,
        |_| {},
        |recorder, sessions| {
            let _ = seat.sessions.set(Arc::clone(sessions));
            goals.tap(recorder as Arc<dyn Sink>)
        },
    );
    (h, goals)
}

fn judged_goal() -> Goal {
    Goal::new(OBJECTIVE, None, GoalEngine::Chord, 1).unwrap()
}

/// Waits until `what` holds, for as long as a stand-in on a loaded machine
/// may take.
fn eventually(what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
    while !what() {
        assert!(Instant::now() < deadline, "it never came to hold");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The text of each prompt the driver sent `agy`.
fn prompts(h: &Harness) -> Vec<String> {
    h.sent("session/prompt")
        .iter()
        .map(|line| {
            line["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

/// `agy` running the tests, as it calls its command tool, and the call
/// done.
fn runs_the_tests() -> [String; 2] {
    [
        update(
            r#"{"sessionUpdate":"tool_call","toolCallId":"call_7001","name":"run_command","args":{"CommandLine":"cargo test","toolSummary":"Run the tests"},"status":"pending","kind":"execute","title":"cargo test","rawInput":{"CommandLine":"cargo test","toolSummary":"Run the tests"}}"#,
        ),
        update(
            r#"{"sessionUpdate":"tool_call_update","toolCallId":"call_7001","status":"completed","content":[{"type":"content","content":{"type":"text","text":"1 failed"}}]}"#,
        ),
    ]
}

/// The end of the turn the prompt last expected opened, with the usage
/// `agy` gives with it.
fn ends() -> String {
    r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"stopReason":"end_turn","usage":{"inputTokens":1000,"outputTokens":50,"cachedReadTokens":800,"cachedWriteTokens":0,"thoughtTokens":0,"totalTokens":1050}}}"#.to_string()
}

/// A turn opened by a prompt holding `holds`, that says `says` and ends.
fn turn(holds: &str, says: &str) -> String {
    [
        prompted(),
        format!("has {holds}"),
        chunk("agent_message_chunk", says),
        ends(),
    ]
    .join("\n")
}

const STARTS: &str = "Work towards this goal until it is met";
const GOES_ON: &str = "goal check found the goal not met yet";

#[test]
fn an_agy_goal_is_started_judged_and_sent_on_until_met() {
    let mut scenario = vec![opened(), prompted(), format!("has {STARTS}")];
    scenario.extend(runs_the_tests());
    scenario.extend([
        chunk("agent_message_chunk", "The parser test still fails."),
        ends(),
        turn(GOES_ON, "All the tests pass now."),
        closed(),
    ]);
    let seat = AgySeat::with(Some(judged_goal()));
    seat.answer(Verdict::NotMet, "the parser test fails");
    seat.answer(Verdict::Met, "the tests pass");
    let (h, goals) = begin_with_goals("goal-met", &scenario.join("\n"), &seat);
    h.until_type("ready");
    assert!(goals.start(&h.id, SESSION, &seat.kept()));
    eventually(|| seat.kept().status == GoalStatus::Met);

    assert_eq!(
        prompts(&h),
        [
            start_line(OBJECTIVE),
            continue_line(OBJECTIVE, "the parser test fails")
        ]
    );
    let judged = seat.judged();
    assert_eq!(judged.len(), 2);
    assert_eq!(judged[0].objective, OBJECTIVE);
    assert_eq!(judged[0].text, "The parser test still fails.");
    let check = judged[0]
        .check
        .clone()
        .expect("agy's command tool is a check");
    assert_eq!(check.command, "cargo test");
    assert!(!check.failed);
    assert_eq!(judged[1].text, "All the tests pass now.");
    assert!(judged[1].check.is_none());
    let kept = seat.kept();
    assert_eq!(kept.tries, 1, "the start counts no try");
    assert_eq!(kept.last_check.unwrap().reason, "the parser test fails");
    // `agy` gives its fresh input apart from what it read from the cache:
    // each turn counts its fresh input and its output.
    assert_eq!(kept.tokens_used, 2 * 1050);
    // Chord's lines are its own, not the user's: neither counted the tries
    // afresh.
    let sent = of_type(&h.events(), "message")
        .into_iter()
        .filter(|event| event["state"] == "sent")
        .count();
    assert_eq!(sent, 2);
    h.stop();
}

#[test]
fn an_agy_goal_stops_after_its_tries() {
    let mut scenario = vec![opened(), turn(STARTS, "Not yet.")];
    for _ in 0..MOST_TRIES {
        scenario.push(turn(GOES_ON, "Still not."));
    }
    scenario.push(closed());
    let seat = AgySeat::with(Some(judged_goal()));
    for _ in 0..=MOST_TRIES {
        seat.answer(Verdict::NotMet, "a test fails");
    }
    let (h, goals) = begin_with_goals("goal-cap", &scenario.join("\n"), &seat);
    h.until_type("ready");
    assert!(goals.start(&h.id, SESSION, &seat.kept()));
    eventually(|| seat.kept().status == GoalStatus::Stopped);

    let kept = seat.kept();
    assert_eq!(kept.tries, MOST_TRIES);
    assert_eq!(seat.judged().len(), MOST_TRIES as usize + 1);
    let prompts = prompts(&h);
    assert_eq!(prompts.len(), MOST_TRIES as usize + 1);
    assert!(prompts[1..].iter().all(|prompt| prompt.contains(GOES_ON)));
    h.stop();
}

#[test]
fn a_paused_agy_goal_finishes_its_turn_and_goes_on_only_once_resumed() {
    let scenario = [
        opened(),
        prompted(),
        format!("has {STARTS}"),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        chunk("agent_message_chunk", "Slept."),
        stopped(PROMPT, "end_turn"),
        turn(STARTS, "Done."),
        closed(),
    ]
    .join("\n");
    let seat = AgySeat::with(Some(judged_goal()));
    seat.answer(Verdict::Met, "done");
    let (h, goals) = begin_with_goals("goal-paused", &scenario, &seat);
    h.until_type("ready");
    assert!(goals.start(&h.id, SESSION, &seat.kept()));
    // Paused while the turn asks the user; the turn still finishes.
    h.asked("permissionAsked", "acp-ask-1");
    seat.set(|goal| {
        goal.pause(2);
    });
    let reports = seat.reports();
    h.answer("acp-ask-1", Choice::Allow);
    h.until_type("turnEnded");
    eventually(|| seat.reports() > reports && goals.settled());
    assert!(seat.judged().is_empty(), "a paused goal is not judged");
    assert_eq!(prompts(&h).len(), 1);

    // Resumed on the idle session, its work starts again.
    seat.set(|goal| {
        goal.resume(3);
    });
    assert!(goals.start(&h.id, SESSION, &seat.kept()));
    eventually(|| seat.kept().status == GoalStatus::Met);
    assert_eq!(prompts(&h), [start_line(OBJECTIVE), start_line(OBJECTIVE)]);
    assert_eq!(seat.judged().len(), 1);
    h.stop();
}

#[test]
fn an_agy_turn_held_by_an_open_gate_is_judged_once_it_clears() {
    let scenario = [
        opened(),
        prompted(),
        format!("has {STARTS}"),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        chunk("agent_message_chunk", "Done."),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let seat = AgySeat::with(Some(judged_goal()));
    seat.answer(Verdict::Met, "done");
    let (h, goals) = begin_with_goals("goal-gate", &scenario, &seat);
    h.until_type("ready");
    assert!(goals.start(&h.id, SESSION, &seat.kept()));
    h.asked("permissionAsked", "acp-ask-1");
    *seat.gate.lock().unwrap() = true;
    let reports = seat.reports();
    h.answer("acp-ask-1", Choice::Allow);
    h.until_type("turnEnded");
    eventually(|| seat.reports() > reports && goals.settled());
    assert!(seat.judged().is_empty(), "not judged at an open gate");

    // The gate clears and another session's turn ends: the turn held is
    // judged.
    *seat.gate.lock().unwrap() = false;
    goals.hear(&json!({"id": "int-other", "type": "turnEnded"}));
    eventually(|| seat.kept().status == GoalStatus::Met);
    assert_eq!(seat.judged().len(), 1);
    assert_eq!(prompts(&h).len(), 1);
    h.stop();
}

/// `agy` fails a turn in words, as for its quota: a message that begins
/// with a warning sign and an end with no usage. The turn after a continue
/// line is not judged, keeps its try, and is the goal's last check; with
/// the account's limit used up as Chord read it, the goal waits for it.
#[test]
fn an_agy_goal_turn_failed_in_words_is_not_judged_and_waits_for_the_limit() {
    let scenario = [
        opened(),
        turn(STARTS, "The parser test still fails."),
        prompted(),
        format!("has {GOES_ON}"),
        chunk("agent_message_chunk", "⚠ You have reached the quota limit."),
        r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"stopReason":"end_turn"}}"#.to_string(),
        closed(),
    ]
    .join("\n");
    let seat = AgySeat::with(Some(judged_goal()));
    seat.answer(Verdict::NotMet, "the parser test fails");
    *seat.spent.lock().unwrap() = Some(Some(2_000_000_000));
    let (h, goals) = begin_with_goals("goal-failed", &scenario, &seat);
    h.until_type("ready");
    assert!(goals.start(&h.id, SESSION, &seat.kept()));
    eventually(|| seat.kept().status == GoalStatus::WaitsForLimit && goals.settled());

    let events = h.events();
    let ended = of_type(&events, "turnEnded");
    assert_eq!(ended.last().unwrap()["outcome"], "failed");
    assert_eq!(seat.judged().len(), 1, "the failed turn is not judged");
    assert_eq!(prompts(&h).len(), 2);
    let kept = seat.kept();
    assert_eq!(kept.tries, 1, "agy took the continue line");
    let reason = kept.last_check.unwrap().reason;
    assert!(
        reason.starts_with("The goal's turn failed: ⚠ You have reached the quota limit"),
        "{reason}"
    );
    assert!(reason.contains("usage limit is used up"), "{reason}");
    h.stop();
}

/// `agy` refuses a prompt by answering it with an error: the line is
/// dropped with no turn. A continue line refused gives its try back, and
/// the refusal is the goal's last check.
#[test]
fn an_agy_continue_line_refused_gives_its_try_back_and_says_why() {
    let scenario = [
        opened(),
        turn(STARTS, "The parser test still fails."),
        prompted(),
        format!("has {GOES_ON}"),
        r#"reply {"jsonrpc":"2.0","id":@ID@,"error":{"code":-32603,"message":"stream broke"}}"#
            .to_string(),
        closed(),
    ]
    .join("\n");
    let seat = AgySeat::with(Some(judged_goal()));
    seat.answer(Verdict::NotMet, "the parser test fails");
    let (h, goals) = begin_with_goals("goal-refused", &scenario, &seat);
    h.until_type("ready");
    assert!(goals.start(&h.id, SESSION, &seat.kept()));
    let refused = || {
        seat.kept()
            .last_check
            .is_some_and(|check| check.reason.starts_with("The session refused"))
    };
    eventually(|| refused() && goals.settled());

    let kept = seat.kept();
    assert_eq!((kept.status, kept.tries), (GoalStatus::Active, 0));
    let reason = kept.last_check.unwrap().reason;
    assert!(reason.contains("stream broke"), "{reason}");
    assert!(reason.ends_with("The goal goes on with your next message."));
    assert_eq!(seat.judged().len(), 1);
    assert_eq!(prompts(&h).len(), 2);
    h.stop();
}

/// A `/goal` that reaches `agy` as a prompt, as one typed in its own
/// terminal does, is `agy`'s own goal: Chord keeps none and judges
/// nothing.
#[test]
fn a_goal_agy_is_prompted_with_is_its_own_and_chord_keeps_none() {
    let scenario = [
        opened(),
        turn("/goal make the tests pass", "Working on the goal."),
        closed(),
    ]
    .join("\n");
    let seat = AgySeat::with(None);
    let (h, _goals) = begin_with_goals("goal-typed", &scenario, &seat);
    h.until_type("ready");
    h.send("/goal make the tests pass");
    h.until_type("turnEnded");
    assert_eq!(prompts(&h), ["/goal make the tests pass"]);
    h.stop();
    assert!(seat.goal.lock().unwrap().is_none());
    assert!(seat.judged().is_empty());
}
