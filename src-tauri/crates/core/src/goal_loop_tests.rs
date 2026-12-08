use super::*;
use crate::goals::{GoalEngine, GoalStatus, MOST_TRIES};
use serde_json::json;
use std::collections::VecDeque;

/// A seat with one goal, a judge that answers what it is given in turn,
/// and a record of what was judged and sent.
#[derive(Default)]
struct StandIn {
    goal: Mutex<Option<Goal>>,
    answers: Mutex<VecDeque<Result<Answer, String>>>,
    waits: Mutex<Option<String>>,
    judged: Mutex<Vec<Turn>>,
    sent: Mutex<Vec<(String, String)>>,
    refuse_sends: Mutex<bool>,
}

impl StandIn {
    fn with(goal: Goal) -> Arc<Self> {
        let seat = Self::default();
        *seat.goal.lock().unwrap() = Some(goal);
        Arc::new(seat)
    }

    fn answer(&self, verdict: Verdict, reason: &str) {
        self.answers.lock().unwrap().push_back(Ok(Answer {
            verdict,
            reason: reason.into(),
        }));
    }

    fn kept(&self) -> Goal {
        self.goal.lock().unwrap().clone().unwrap()
    }

    fn sent(&self) -> Vec<(String, String)> {
        self.sent.lock().unwrap().clone()
    }

    fn judged(&self) -> usize {
        self.judged.lock().unwrap().len()
    }
}

impl Seat for StandIn {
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
        match kept.as_mut() {
            Some(goal) if goal.generation == generation => {
                change(goal);
                Ok(Some(goal.clone()))
            }
            _ => Ok(None),
        }
    }

    fn waits(&self, _session: &str, _conversation: &str) -> Option<String> {
        self.waits.lock().unwrap().clone()
    }

    fn diff_stat(&self, _session: &str) -> Option<String> {
        Some(" a.rs | 2 +-".into())
    }

    fn judge(&self, _session: &str, turn: &Turn) -> Result<Answer, String> {
        self.judged.lock().unwrap().push(turn.clone());
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err("no answer".into()))
    }

    fn send(&self, session: &str, _message: &str, text: &str) -> Result<(), String> {
        if *self.refuse_sends.lock().unwrap() {
            return Err("the session is gone".into());
        }
        self.sent
            .lock()
            .unwrap()
            .push((session.to_string(), text.to_string()));
        Ok(())
    }

    fn now(&self) -> u64 {
        100
    }
}

fn judged_goal() -> Goal {
    Goal::new("make the tests pass", None, GoalEngine::Chord, 1).unwrap()
}

fn hear(goals: &Arc<GoalLoop>, event: Value) {
    if let Some(work) = goals.hear(&event) {
        work.join().unwrap();
    }
}

/// A turn of session `int-1` on conversation `c1` that ran `cargo test`,
/// which failed, and ended with `text`.
fn turn(goals: &Arc<GoalLoop>, text: &str, outcome: &str) {
    for event in [
        json!({"id": "int-1", "type": "turnStarted", "messages": []}),
        json!({"id": "int-1", "type": "toolStarted", "call": "t1", "parent": null, "name": "Bash", "kind": "command"}),
        json!({"id": "int-1", "type": "toolInput", "call": "t1", "parent": null, "delta": null, "input": {"command": "cargo test"}, "truncated": false}),
        json!({"id": "int-1", "type": "toolFinished", "call": "t1", "parent": null, "output": "1 failed", "error": true, "truncated": false, "changes": []}),
        json!({"id": "int-1", "type": "text", "block": "b", "parent": null, "text": text, "done": true}),
        json!({"id": "int-1", "type": "turnEnded", "outcome": outcome, "error": null, "totalCostUsd": null, "durationMs": 4000,
               "usage": {"inputTokens": 1000, "cachedTokens": 800, "outputTokens": 50, "reasoningTokens": 0}}),
    ] {
        hear(goals, event);
    }
}

fn ready(goals: &Arc<GoalLoop>) {
    hear(
        goals,
        json!({"id": "int-1", "type": "ready", "sessionId": "c1"}),
    );
}

#[test]
fn a_turn_found_not_met_is_recorded_sent_on_and_counted() {
    let seat = StandIn::with(judged_goal());
    seat.answer(Verdict::NotMet, "the parser test still fails");
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "I fixed the lexer.", "done");

    let judged = seat.judged.lock().unwrap()[0].clone();
    assert_eq!(judged.objective, "make the tests pass");
    assert_eq!(judged.text, "I fixed the lexer.");
    assert_eq!(judged.diff_stat.as_deref(), Some(" a.rs | 2 +-"));
    let check = judged.check.unwrap();
    assert_eq!((check.command.as_str(), check.failed), ("cargo test", true));

    let kept = seat.kept();
    assert_eq!(
        kept.last_check.unwrap().reason,
        "the parser test still fails"
    );
    assert_eq!(kept.tries, 1);
    assert_eq!(kept.tokens_used, 250);
    assert_eq!(kept.seconds_used, 4);
    let sent = seat.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "int-1");
    assert!(sent[0].1.contains("the parser test still fails"));
    assert!(sent[0].1.contains("make the tests pass"));
}

#[test]
fn a_goal_found_met_or_impossible_sends_nothing() {
    let seat = StandIn::with(judged_goal());
    seat.answer(Verdict::Met, "all tests pass");
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Done.", "done");
    assert_eq!(seat.kept().status, GoalStatus::Met);
    assert!(seat.sent().is_empty());

    let seat = StandIn::with(judged_goal());
    seat.answer(Verdict::Impossible, "it needs the user's API key");
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "I need a key.", "done");
    let kept = seat.kept();
    assert_eq!(kept.status, GoalStatus::Stuck);
    assert_eq!(
        kept.last_check.unwrap().reason,
        "it needs the user's API key"
    );
    assert!(seat.sent().is_empty());
}

#[test]
fn after_five_tries_in_a_row_the_goal_stops() {
    let seat = StandIn::with(judged_goal());
    for _ in 0..=MOST_TRIES {
        seat.answer(Verdict::NotMet, "not yet");
    }
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    for _ in 0..=MOST_TRIES {
        turn(&goals, "More work.", "done");
    }
    let kept = seat.kept();
    assert_eq!(kept.status, GoalStatus::Stopped);
    assert_eq!(kept.tries, MOST_TRIES);
    assert_eq!(seat.sent().len(), MOST_TRIES as usize);
    // A stopped goal is judged no more.
    turn(&goals, "More work.", "done");
    assert_eq!(seat.judged(), MOST_TRIES as usize + 1);
}

#[test]
fn a_continue_that_does_not_go_counts_no_try() {
    let seat = StandIn::with(judged_goal());
    seat.answer(Verdict::NotMet, "not yet");
    *seat.refuse_sends.lock().unwrap() = true;
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Work.", "done");
    let kept = seat.kept();
    assert_eq!(kept.tries, 0);
    assert_eq!(kept.last_check.unwrap().reason, "not yet");
}

#[test]
fn a_message_of_the_user_s_counts_tries_afresh_and_chord_s_own_does_not() {
    let seat = StandIn::with(judged_goal());
    seat.answer(Verdict::NotMet, "not yet");
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Work.", "done");
    assert_eq!(seat.kept().tries, 1);

    let own = goals
        .heard()
        .get("int-1")
        .unwrap()
        .own
        .iter()
        .next()
        .cloned();
    hear(
        &goals,
        json!({"id": "int-1", "type": "message", "message": own, "state": "sent", "text": "Chord checked", "images": []}),
    );
    assert_eq!(seat.kept().tries, 1);

    hear(
        &goals,
        json!({"id": "int-1", "type": "message", "message": "m-user", "state": "sent", "text": "try the other way", "images": []}),
    );
    assert_eq!(seat.kept().tries, 0);
}

#[test]
fn nothing_is_judged_while_the_session_waits_or_the_goal_is_paused() {
    // On its members, a gate or the user, as the seat says.
    let seat = StandIn::with(judged_goal());
    *seat.waits.lock().unwrap() = Some("it waits on the sessions it started".into());
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Work.", "done");
    assert_eq!(seat.judged(), 0);

    // On a question it asked.
    let seat = StandIn::with(judged_goal());
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    for event in [
        json!({"id": "int-1", "type": "turnStarted", "messages": []}),
        json!({"id": "int-1", "type": "questionAsked", "request": "q1"}),
        json!({"id": "int-1", "type": "turnEnded", "outcome": "done", "usage": null}),
    ] {
        hear(&goals, event);
    }
    assert_eq!(seat.judged(), 0);

    // On a message of the user's queued for the next turn.
    let seat = StandIn::with(judged_goal());
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    hear(
        &goals,
        json!({"id": "int-1", "type": "message", "message": "m1", "state": "queued", "text": "and this", "images": []}),
    );
    turn(&goals, "Work.", "done");
    assert_eq!(seat.judged(), 0);

    // Paused: the running turn finished, and no more goal turns start.
    let mut paused = judged_goal();
    paused.pause(1);
    let seat = StandIn::with(paused);
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Work.", "done");
    assert_eq!(seat.judged(), 0);
    assert!(seat.sent().is_empty());

    // A turn the user stopped.
    let seat = StandIn::with(judged_goal());
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Work.", "interrupted");
    assert_eq!(seat.judged(), 0);
}

#[test]
fn a_usage_limit_holds_the_goal_until_a_turn_ends_fine() {
    let seat = StandIn::with(judged_goal());
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    hear(
        &goals,
        json!({"id": "int-1", "type": "turnStarted", "messages": []}),
    );
    hear(
        &goals,
        json!({"id": "int-1", "type": "limitReached", "window": "session", "resetsAt": null}),
    );
    hear(
        &goals,
        json!({"id": "int-1", "type": "turnEnded", "outcome": "failed", "error": "limit", "usage": null}),
    );
    assert_eq!(seat.kept().status, GoalStatus::WaitsForLimit);
    assert_eq!(seat.judged(), 0);

    seat.answer(Verdict::Met, "done");
    turn(&goals, "Done.", "done");
    assert_eq!(seat.kept().status, GoalStatus::Met);
}

#[test]
fn a_goal_a_harness_runs_itself_is_not_judged() {
    let seat = StandIn::with(Goal::new("ship", None, GoalEngine::Native, 1).unwrap());
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Work.", "done");
    assert_eq!(seat.judged(), 0);
    assert_eq!(seat.kept().tokens_used, 0);
}

#[test]
fn a_judge_that_fails_says_why_and_sends_nothing() {
    let seat = StandIn::with(judged_goal());
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    turn(&goals, "Work.", "done");
    let kept = seat.kept();
    assert_eq!(kept.status, GoalStatus::Active);
    assert_eq!(kept.tries, 0);
    assert!(kept
        .last_check
        .unwrap()
        .reason
        .contains("could not be checked: no answer"));
    assert!(seat.sent().is_empty());
}

#[test]
fn a_goal_set_again_while_judged_is_not_sent_on() {
    struct Replacing(Arc<StandIn>);
    impl Seat for Replacing {
        fn goal(&self, conversation: &str) -> Option<Goal> {
            self.0.goal(conversation)
        }
        fn report(
            &self,
            conversation: &str,
            generation: &str,
            change: &mut dyn FnMut(&mut Goal),
        ) -> Result<Option<Goal>, String> {
            self.0.report(conversation, generation, change)
        }
        fn waits(&self, session: &str, conversation: &str) -> Option<String> {
            self.0.waits(session, conversation)
        }
        fn diff_stat(&self, session: &str) -> Option<String> {
            self.0.diff_stat(session)
        }
        fn judge(&self, session: &str, turn: &Turn) -> Result<Answer, String> {
            let answer = self.0.judge(session, turn);
            *self.0.goal.lock().unwrap() =
                Some(Goal::new("something else", None, GoalEngine::Chord, 2).unwrap());
            answer
        }
        fn send(&self, session: &str, message: &str, text: &str) -> Result<(), String> {
            self.0.send(session, message, text)
        }
    }
    let inner = StandIn::with(judged_goal());
    inner.answer(Verdict::NotMet, "not yet");
    let goals = GoalLoop::new(Arc::new(Replacing(inner.clone())));
    ready(&goals);
    turn(&goals, "Work.", "done");
    let kept = inner.kept();
    assert_eq!(kept.objective, "something else");
    assert!(kept.last_check.is_none());
    assert!(inner.sent().is_empty());
}

#[test]
fn a_goal_set_on_an_idle_session_is_started_and_counts_no_try() {
    let seat = StandIn::with(judged_goal());
    let goals = GoalLoop::new(seat.clone());
    assert!(goals.start("int-1", "c1", &seat.kept()));
    let sent = seat.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].1.contains("make the tests pass"));
    assert_eq!(seat.kept().tries, 0);

    *seat.waits.lock().unwrap() = Some("it is working".into());
    assert!(!goals.start("int-1", "c1", &seat.kept()));
    let native = Goal::new("ship", None, GoalEngine::Native, 1).unwrap();
    *seat.waits.lock().unwrap() = None;
    assert!(!goals.start("int-1", "c1", &native));
}

#[test]
fn a_user_s_check_command_is_the_last_check_with_its_exit_code() {
    let seat = StandIn::with(judged_goal());
    seat.answer(Verdict::Met, "done");
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    hear(
        &goals,
        json!({"id": "int-1", "type": "turnStarted", "messages": []}),
    );
    hear(
        &goals,
        json!({"id": "int-1", "type": "command", "command": "c", "state": "done", "text": "npm run check", "exitCode": 0}),
    );
    hear(
        &goals,
        json!({"id": "int-1", "type": "turnEnded", "outcome": "done", "usage": null}),
    );
    let check = seat.judged.lock().unwrap()[0].check.clone().unwrap();
    assert_eq!(check.exit_code, Some(0));
    assert!(!check.failed);
}

#[test]
fn the_tap_passes_every_event_on() {
    let seat = StandIn::with(judged_goal());
    let goals = GoalLoop::new(seat);
    let recorder = Arc::new(crate::events::testing::Recorder::default());
    let tap = goals.tap(recorder.clone());
    tap.emit(
        INTEGRATED_EVENT,
        json!({"id": "int-1", "type": "ready", "sessionId": "c1"}),
    );
    tap.emit("other", json!({}));
    assert_eq!(recorder.events.lock().unwrap().len(), 2);
    assert_eq!(
        goals.heard().get("int-1").unwrap().conversation.as_deref(),
        Some("c1")
    );
}

#[test]
fn a_queued_message_that_went_waits_no_more() {
    let seat = StandIn::with(judged_goal());
    seat.answer(Verdict::Met, "done");
    let goals = GoalLoop::new(seat.clone());
    ready(&goals);
    hear(
        &goals,
        json!({"id": "int-1", "type": "message", "message": "m1", "state": "queued", "text": "and this", "images": []}),
    );
    hear(
        &goals,
        json!({"id": "int-1", "type": "message", "message": "m1", "state": "sent"}),
    );
    turn(&goals, "Done.", "done");
    assert_eq!(seat.kept().status, GoalStatus::Met);
}
