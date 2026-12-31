//! Answers left in the account's mailbox and given over a phone's own
//! connection, each used once and only by the request it is for.

use super::*;
use crate::api::answers::Sent;
use crate::integrated::{Choice, Given, OVER};
use chord_link::account_crypto::wire::{AnswerGiven, MessageAnswer, PermissionChoice};

/// A core whose session asks for a permission as `p1`, and the run it is in.
struct Asking {
    core: Core,
    run: String,
}

const HERE: &str = "instance-1";

fn asking(place: &Place, account: &Account) -> Asking {
    asking_with(place, account, "asks p1\n")
}

fn asking_with(place: &Place, account: &Account, says: &str) -> Asking {
    std::fs::write(place.project.join("asks"), says).unwrap();
    let core = collecting(place, account);
    core.serves_as(HERE);
    let run = start(&core);
    let asking = Asking { core, run };
    assert!(until(|| !asking.open().is_empty()));
    asking
}

impl Asking {
    /// The requests that are open, each with its mark.
    fn open(&self) -> Vec<(String, String)> {
        let now = crate::integrated::snapshot(&self.core.integrated, &self.run).unwrap();
        let open = now.requests.into_iter().map(|asked| match asked {
            Event::PermissionAsked { request, mark, .. }
            | Event::QuestionAsked { request, mark, .. } => (request, mark.unwrap()),
            other => panic!("{other:?}"),
        });
        open.collect()
    }

    fn mark(&self, request: &str) -> String {
        let open = self.open();
        let of = open.iter().find(|(open, _)| open == request);
        of.expect("it is open").1.clone()
    }

    fn answer(&self, request: &str, given: AnswerGiven) -> MessageAnswer {
        MessageAnswer {
            request: request.into(),
            run: self.run.clone(),
            instance: HERE.into(),
            asked: self.mark(request),
            given,
        }
    }

    fn allows(&self) -> MessageAnswer {
        self.answer("p1", picks(PermissionChoice::Allow))
    }

    /// Allows `p1` over the connection of `device`, as the answer `answer`.
    fn direct(&self, device: Id, mark: &str, answer: &str, signed: &Signed) -> Result<(), String> {
        let sent = Sent {
            request: "p1",
            given: Given::Choice(Choice::Allow, None),
            mark,
            signed: Some((answer, signed)),
        };
        crate::caller::from_device(Some(phone_device(device)), || {
            acting(phone(), || {
                self.core.integrated_answer_put(&self.run, &sent)
            })
        })
    }

    fn end(self) {
        end(self.core);
    }
}

fn picks(choice: PermissionChoice) -> AnswerGiven {
    AnswerGiven::Permission {
        choice,
        message: None,
    }
}

fn leave(account: &Account, id: &str, answer: MessageAnswer) -> Signed {
    let signed = account.deposit(id, "", None);
    account.now().held.last_mut().unwrap().answer = Some(answer);
    signed
}

/// Each answer the agent was given, once it had `count` or a while went.
fn used(place: &Place, count: usize) -> Vec<String> {
    let read = || -> Vec<String> {
        std::fs::read_to_string(place.project.join("given"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with("answer ") || line.starts_with("reply "))
            .map(str::to_string)
            .collect()
    };
    until(|| read().len() >= count);
    std::thread::sleep(Duration::from_millis(100));
    read()
}

fn said(core: &Core, answer: &str) -> Option<State> {
    state(core, answer)
}

/// Why the account was told that `answer` is refused.
fn refused(account: &Account, answer: &str) -> Option<RefusalReason> {
    let state = account.now();
    let mut refused = state.refused.iter().filter(|(of, ..)| *of == id(answer));
    refused.next().map(|(_, reason, _)| *reason)
}

#[test]
fn an_answer_left_in_the_account_goes_to_its_request_once() {
    let place = Place::new("answer-left");
    let account = Account::new();
    let asking = asking(&place, &account);
    leave(&account, M1, asking.allows());
    visit(&asking.core);
    assert_eq!(used(&place, 1), ["answer p1 Allow"]);
    assert_eq!(asking.open(), []);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    assert_eq!(said(&asking.core, M1), Some(State::Given));
    visit(&asking.core);
    assert_eq!(used(&place, 1).len(), 1);
    // No agent read a word of it, and no message was kept.
    assert_eq!(place.given(0), Vec::<String>::new());
    assert!(taken(&asking.core).row(M1).unwrap().is_none());
    asking.end();
}

#[test]
fn an_answer_is_told_as_given_by_its_phone() {
    let place = Place::new("answer-by");
    let account = Account::new();
    std::fs::write(place.project.join("asks"), "asks p1\n").unwrap();
    let sink: Arc<crate::events::testing::Recorder> = Default::default();
    let core = collecting_telling(&place, &account, Arc::clone(&sink));
    core.serves_as(HERE);
    let run = start(&core);
    let asking = Asking { core, run };
    assert!(until(|| !asking.open().is_empty()));
    leave(&account, M1, asking.allows());
    visit(&asking.core);
    assert!(until(|| sink.events.lock().unwrap().iter().any(
        |event| event.1["type"] == "answered" && event.1["by"]["label"] == "Pixel"
    )));
    asking.end();
}

#[test]
fn an_answer_to_a_request_that_is_over_is_refused_and_not_used() {
    let place = Place::new("answer-over");
    let account = Account::new();
    let asking = asking(&place, &account);
    let answer = asking.allows();
    // Answered on the computer meanwhile, and the agent asks again under
    // the same id.
    std::fs::write(place.project.join("next"), "asks p1\n").unwrap();
    let first = asking.mark("p1");
    let deny = asking
        .core
        .integrated_answer(&asking.run, "p1", Choice::Deny, None, None);
    deny.unwrap();
    assert!(until(|| asking
        .open()
        .iter()
        .any(|(_, mark)| *mark != first)));
    leave(&account, M1, answer);
    visit(&asking.core);
    assert_eq!(refused(&account, M1), Some(RefusalReason::RequestOver));
    assert_eq!(account.stands(M1), Some(Stands::Refused));
    assert_eq!(used(&place, 1), ["answer p1 Deny"]);
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn an_answer_that_names_another_run_or_instance_is_over() {
    let place = Place::new("answer-elsewhere");
    let account = Account::new();
    let asking = asking(&place, &account);
    let (mut run, mut instance) = (asking.allows(), asking.allows());
    run.run = "int-other".into();
    instance.instance = "instance-0".into();
    leave(&account, M1, run);
    leave(&account, M2, instance);
    visit(&asking.core);
    for answer in [M1, M2] {
        assert_eq!(refused(&account, answer), Some(RefusalReason::RequestOver));
    }
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn a_request_with_an_old_id_after_a_restart_takes_no_answer_from_before() {
    let place = Place::new("answer-restart");
    let account = Account::new();
    let before = asking(&place, &account);
    let answer = before.allows();
    before.end();
    let after = asking(&place, &account);
    let mut same_run = answer.clone();
    same_run.run = after.run.clone();
    leave(&account, M1, answer);
    leave(&account, M2, same_run);
    visit(&after.core);
    for answer in [M1, M2] {
        assert_eq!(refused(&account, answer), Some(RefusalReason::RequestOver));
    }
    assert_eq!(used(&place, 0), Vec::<String>::new());
    after.end();
}

#[test]
fn an_answer_to_a_session_without_a_run_starts_none() {
    let place = Place::new("answer-no-run");
    let account = Account::new();
    let asking = asking(&place, &account);
    leave(&account, M1, asking.allows());
    stop(&asking.core, &asking.run);
    visit(&asking.core);
    assert_eq!(refused(&account, M1), Some(RefusalReason::RequestOver));
    assert!(asking.core.live_run("t-1").is_none());
}

#[test]
fn of_two_phones_answers_to_one_request_the_first_is_used() {
    let place = Place::new("answer-twice");
    let account = Account::new();
    let asking = asking(&place, &account);
    let (mark, answer) = (asking.mark("p1"), asking.allows());
    leave(&account, M1, answer);
    let other = Signed {
        from: OTHER.to_string(),
        written: now() / 1_000,
    };
    asking.direct(OTHER, &mark, M2, &other).unwrap();
    visit(&asking.core);
    assert_eq!(used(&place, 1).len(), 1);
    assert_eq!(refused(&account, M1), Some(RefusalReason::RequestOver));
    assert_eq!(said(&asking.core, M2), Some(State::Given));
    // The other phone has it over its own connection too.
    let late = asking.direct(PHONE, &mark, M3, &signed(now() / 1_000));
    assert_eq!(late, Err(OVER.into()));
    asking.end();
}

#[test]
fn an_answer_that_comes_both_ways_is_used_once_whichever_is_first() {
    let place = Place::new("answer-both");
    let account = Account::new();
    let asking = asking(&place, &account);
    let mark = asking.mark("p1");
    std::fs::write(place.project.join("next"), "asks p1\n").unwrap();
    let first = leave(&account, M1, asking.allows());
    asking.direct(PHONE, &mark, M1, &first).unwrap();
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    visit(&asking.core);
    assert_eq!(used(&place, 1).len(), 1);

    assert!(until(|| asking.open().len() == 1));
    let mark = asking.mark("p1");
    let second = leave(&account, M2, asking.allows());
    visit(&asking.core);
    // It was used, as the phone is told however often it asks.
    asking.direct(PHONE, &mark, M2, &second).unwrap();
    assert_eq!(used(&place, 2).len(), 2);
    asking.end();
}

#[test]
fn an_answer_taken_directly_owes_its_claim_until_the_mailbox_lists_it() {
    let place = Place::new("answer-owed");
    let account = Account::new();
    let asking = asking(&place, &account);
    let mark = asking.mark("p1");
    let answer = asking.allows();
    account.now().down = true;
    asking
        .direct(PHONE, &mark, M1, &signed(now() / 1_000))
        .unwrap();
    account.now().down = false;
    leave(&account, M1, answer);
    visit(&asking.core);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    assert_eq!(used(&place, 1).len(), 1);
    asking.end();
}

#[test]
fn an_answer_taken_back_in_the_account_is_not_used() {
    let place = Place::new("answer-back");
    let account = Account::new();
    let asking = asking(&place, &account);
    let mark = asking.mark("p1");
    let left = leave(&account, M1, asking.allows());
    account.take_back(M1);
    let late = asking.direct(PHONE, &mark, M1, &left);
    assert!(late.unwrap_err().contains("taken back"));
    visit(&asking.core);
    assert_eq!(used(&place, 0), Vec::<String>::new());
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn a_take_back_over_the_connection_ends_an_answer_that_has_not_come_yet() {
    let place = Place::new("answer-back-first");
    let account = Account::new();
    let asking = asking(&place, &account);
    let left = leave(&account, M1, asking.allows());
    let back = |signed: &Signed| {
        crate::caller::from_device(Some(phone_device(PHONE)), || {
            (asking.core).integrated_take_back(&asking.run, "t-1", M1, signed)
        })
    };
    back(&left).unwrap();
    visit(&asking.core);
    assert_eq!(used(&place, 0), Vec::<String>::new());
    assert_eq!(asking.open().len(), 1);
    assert_eq!(account.stands(M1), Some(Stands::Refused));
    back(&left).unwrap();

    let used = leave(&account, M2, asking.allows());
    visit(&asking.core);
    let why = crate::caller::from_device(Some(phone_device(PHONE)), || {
        (asking.core).integrated_take_back(&asking.run, "t-1", M2, &used)
    });
    assert!(why.unwrap_err().contains("used already"));
    asking.end();
}

#[test]
fn a_removed_phone_answers_nothing_also_where_it_goes_as_its_answer_is_claimed() {
    let place = Place::new("answer-removed");
    let account = Account::new();
    let asking = asking(&place, &account);
    leave(&account, M1, asking.allows());
    account.now().leaving = vec![PHONE];
    visit(&asking.core);
    visit(&asking.core);
    assert_eq!(used(&place, 0), Vec::<String>::new());
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn an_answer_claimed_while_its_phone_is_not_known_waits_and_is_used_once_it_is() {
    let place = Place::new("answer-withheld");
    let account = Account::new();
    let asking = asking(&place, &account);
    leave(&account, M1, asking.allows());
    account.now().withheld_next = true;
    visit(&asking.core);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    assert_eq!(said(&asking.core, M1), Some(State::Held));
    assert_eq!(asking.open().len(), 1);
    account.now().phone = Phone::Allowed("Pixel".into());
    visit(&asking.core);
    assert_eq!(used(&place, 1).len(), 1);
    assert_eq!(said(&asking.core, M1), Some(State::Given));
    asking.end();
}

#[test]
fn a_machine_closed_to_other_devices_takes_no_answer() {
    let place = Place::new("answer-closed");
    let account = Account::new();
    let asking = asking(&place, &account);
    leave(&account, M1, asking.allows());
    let mailbox = asking.core.mailbox.get().unwrap();
    mailbox.rests(&asking.core, taken(&asking.core));
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn a_choice_the_request_did_not_offer_is_refused_and_it_stays_open() {
    let place = Place::new("answer-unoffered");
    let account = Account::new();
    let asking = asking(&place, &account);
    leave(
        &account,
        M1,
        asking.answer("p1", picks(PermissionChoice::AllowAlways)),
    );
    let replies = AnswerGiven::Question {
        answers: Some(vec![vec!["yes".into()]]),
    };
    leave(&account, M2, asking.answer("p1", replies));
    visit(&asking.core);
    for answer in [M1, M2] {
        assert_eq!(refused(&account, answer), Some(RefusalReason::Unreadable));
    }
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn a_secret_answer_is_not_taken_from_the_account_and_a_decline_is() {
    let place = Place::new("answer-secret");
    let account = Account::new();
    let asking = asking_with(&place, &account, "question q1\n");
    let answers = Some(vec![vec!["hunter2".into()], vec!["yes".into()]]);
    let secret = asking.answer("q1", AnswerGiven::Question { answers });
    leave(&account, M1, secret);
    visit(&asking.core);
    assert_eq!(refused(&account, M1), Some(RefusalReason::Unreadable));
    assert_eq!(asking.open().len(), 1);
    let declined = asking.answer("q1", AnswerGiven::Question { answers: None });
    leave(&account, M2, declined);
    visit(&asking.core);
    assert_eq!(used(&place, 1), ["reply q1"]);
    assert_eq!(asking.open(), []);
    asking.end();
}

#[test]
fn an_answer_signed_by_another_device_than_the_one_connected_is_not_used() {
    let place = Place::new("answer-not-its-own");
    let account = Account::new();
    let asking = asking(&place, &account);
    let mark = asking.mark("p1");
    let why = asking.direct(OTHER, &mark, M1, &signed(now() / 1_000));
    assert!(why.unwrap_err().contains("another device"));
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn a_process_that_ends_at_any_step_uses_an_answer_once_at_most() {
    for (point, uses, after) in [
        (Point::AfterMailed, 0, None),
        (Point::AfterClaim, 0, Some(State::Passed)),
        (Point::AfterClaimed, 0, Some(State::Passed)),
        (Point::BeforeHanding, 0, Some(State::Passed)),
        (Point::AfterHanding, 0, Some(State::Unknown)),
        (Point::BeforeGiven, 1, Some(State::Unknown)),
    ] {
        let place = Place::new("answer-crash");
        let account = Account::new();
        let before = asking(&place, &account);
        leave(&account, M1, before.allows());
        taken(&before.core).dies_at(point);
        visit(&before.core);
        assert_eq!(used(&place, uses).len(), uses, "{point:?}");
        before.end();

        let next = asking(&place, &account);
        visit(&next.core);
        assert_eq!(used(&place, uses).len(), uses, "{point:?}");
        assert_eq!(next.open().len(), 1, "{point:?}");
        match after {
            Some(state) => assert_eq!(said(&next.core, M1), Some(state), "{point:?}"),
            None => assert_eq!(refused(&account, M1), Some(RefusalReason::RequestOver)),
        }
        next.end();
    }
}

#[test]
fn an_answer_signed_at_another_time_is_not_used_over_the_connection_either() {
    let place = Place::new("answer-time");
    let account = Account::new();
    let asking = asking(&place, &account);
    let mark = asking.mark("p1");
    let (at, day) = (now() / 1_000, 24 * 60 * 60);
    for (answer, written) in [(M1, at - 36 * day), (M2, at + 2 * day)] {
        let why = asking.direct(PHONE, &mark, answer, &signed(written));
        assert!(why.unwrap_err().contains("clock"));
        assert_eq!(said(&asking.core, answer), None);
    }
    assert_eq!(asking.open().len(), 1);
    asking.direct(PHONE, &mark, M3, &signed(at)).unwrap();
    assert_eq!(used(&place, 1).len(), 1);
    asking.end();
}

#[test]
fn an_answer_waits_where_the_machine_is_closed_as_it_is_claimed() {
    let place = Place::new("answer-closing");
    let account = Account::new();
    let asking = asking(&place, &account);
    leave(&account, M1, asking.allows());
    account.now().closes_at_claim = true;
    visit(&asking.core);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    assert_eq!(said(&asking.core, M1), Some(State::Held));
    assert_eq!(asking.open().len(), 1);
    account.now().closes_at_claim = false;
    account.now().closed = false;
    visit(&asking.core);
    assert_eq!(used(&place, 1), ["answer p1 Allow"]);
    assert_eq!(said(&asking.core, M1), Some(State::Given));
    asking.end();
}

#[test]
fn an_answer_has_its_session_go_on_here_and_waits_while_that_is_on_its_way_back() {
    let place = Place::new("answer-going-back");
    let account = Account::new();
    let asking = asking(&place, &account);
    assert!(acting(phone(), || asking.core.integrated_answer(
        &asking.run,
        "p1",
        Choice::Allow,
        None,
        None
    ))
    .is_err());
    assert_eq!(asking.open().len(), 1);
    let file = crate::home::dir(&place.home).join("moved-here.json");
    std::fs::write(&file, r#"{"t-1":{"goingBack":false}}"#).unwrap();
    assert!(asking
        .core
        .integrated_answer(&asking.run, "p1", Choice::Allow, None, Some("stale"))
        .is_err());
    assert!(file.exists());
    assert!(acting(phone(), || asking.core.integrated_answer(
        &asking.run,
        "already-closed",
        Choice::Allow,
        None,
        None
    ))
    .is_err());
    assert!(file.exists());
    std::fs::write(&file, r#"{"t-1":{"goingBack":true}}"#).unwrap();
    leave(&account, M1, asking.allows());
    visit(&asking.core);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    assert_eq!(asking.open().len(), 1);

    std::fs::write(&file, r#"{"t-1":{"goingBack":false}}"#).unwrap();
    visit(&asking.core);
    assert_eq!(used(&place, 1).len(), 1);
    assert!(!file.exists(), "it can't be moved back any more");
    asking.end();
}

#[test]
fn an_answer_to_a_session_that_went_on_elsewhere_is_over() {
    let place = Place::new("answer-moved-on");
    let account = Account::new();
    let asking = asking(&place, &account);
    is_elsewhere(&place);
    (asking.core.account.as_ref().unwrap()).reads_moves_again();
    leave(&account, M1, asking.allows());
    visit(&asking.core);
    assert_eq!(refused(&account, M1), Some(RefusalReason::RequestOver));
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn an_answer_that_fails_holds_up_no_other_and_no_message() {
    let place = Place::new("answer-fails");
    let account = Account::new();
    let asking = asking_with(&place, &account, "asks p1\nasks p2\n");
    assert!(until(|| asking.open().len() == 2));
    let second = asking.answer("p2", picks(PermissionChoice::Allow));
    leave(&account, M1, asking.allows());
    leave(&account, M2, second);
    account.deposit(M3, "Open a PR", None);
    account.now().fails = Some(id(M1));
    visit(&asking.core);
    assert_eq!(said(&asking.core, M1), Some(State::Held));
    assert_eq!(said(&asking.core, M2), Some(State::Given));
    assert!(taken(&asking.core).row(M3).unwrap().is_some());
    assert_eq!(asking.open()[0].0, "p1");
    account.now().fails = None;
    visit(&asking.core);
    assert_eq!(said(&asking.core, M1), Some(State::Given));
    assert_eq!(used(&place, 2).len(), 2);
    asking.end();
}

#[test]
fn an_answer_whose_end_cannot_be_written_down_is_told_as_it_went_and_not_used_again() {
    let place = Place::new("answer-unwritten");
    let account = Account::new();
    std::fs::write(place.project.join("next"), "asks p1\n").unwrap();
    let asking = asking(&place, &account);
    let mark = asking.mark("p1");
    let left = leave(&account, M1, asking.allows());
    taken(&asking.core).loses_end();
    visit(&asking.core);
    assert_eq!(used(&place, 1).len(), 1);
    assert_eq!(said(&asking.core, M1), Some(State::Given));
    // The phone is told so, and the next request takes nothing of it.
    asking.direct(PHONE, &mark, M1, &left).unwrap();
    visit(&asking.core);
    assert_eq!(used(&place, 1).len(), 1);
    assert!(until(|| asking.open().len() == 1));
    asking.end();
}

#[test]
fn an_answer_on_its_way_as_it_is_taken_back_is_told_as_used_where_it_was() {
    let place = Place::new("answer-back-late");
    let account = Account::new();
    let asking = asking(&place, &account);
    let mark = asking.mark("p1");
    let left = leave(&account, M1, asking.allows());
    // The account took it back, and can't be asked as the answer comes.
    account.take_back(M1);
    account.now().down = true;
    asking.direct(PHONE, &mark, M1, &left).unwrap();
    assert_eq!(used(&place, 1), ["answer p1 Allow"]);
    let back = || {
        crate::caller::from_device(Some(phone_device(PHONE)), || {
            (asking.core).integrated_take_back(&asking.run, "t-1", M1, &left)
        })
    };
    assert!(back().unwrap_err().contains("used already"));
    account.now().down = false;
    visit(&asking.core);
    assert!(back().unwrap_err().contains("used already"));
    assert_eq!(said(&asking.core, M1), Some(State::Given));
    asking.end();
}

#[test]
fn a_method_that_names_another_mark_answers_nothing_of_an_open_request() {
    let place = Place::new("answer-method");
    let account = Account::new();
    let asking = asking_with(&place, &account, "asks p1\nquestion q1\n");
    assert!(until(|| asking.open().len() == 2));
    let call = |method: &str, request: &str, mark: &str, given: (&str, serde_json::Value)| {
        let mut params = serde_json::json!({ "id": asking.run, "request": request, "mark": mark });
        params[given.0] = given.1;
        crate::protocol::dispatch(&asking.core, method, params, |_| {
            unreachable!("an answer has no output")
        })
    };
    let methods = [
        ("integrated_answer", "p1", ("choice", "allow".into())),
        (
            "integrated_reply",
            "q1",
            ("answers", serde_json::Value::Null),
        ),
    ];
    for (method, request, given) in &methods {
        // Also the mark of the other request that is open.
        let other = if *request == "p1" { "q1" } else { "p1" };
        for mark in ["m", &asking.mark(other)] {
            let why = call(method, request, mark, given.clone());
            assert_eq!(why.unwrap_err(), OVER, "{method}");
        }
    }
    assert_eq!(asking.open().len(), 2);
    assert_eq!(used(&place, 0), Vec::<String>::new());
    for (method, request, given) in methods {
        call(method, request, &asking.mark(request), given).unwrap();
    }
    assert_eq!(used(&place, 2).len(), 2);
    assert_eq!(asking.open(), []);
    asking.end();
}

#[test]
fn a_window_that_names_the_mark_answers_only_the_request_put_with_it() {
    let place = Place::new("answer-window");
    let account = Account::new();
    let asking = asking_with(&place, &account, "asks p1\nquestion q1\nasks page1\n");
    assert!(until(|| asking.open().len() == 3));
    let answer = |request: &str, mark: &str| {
        let core = &asking.core;
        if request == "q1" {
            core.integrated_reply(&asking.run, request, None, Some(mark))
        } else {
            core.integrated_answer(&asking.run, request, Choice::Allow, None, Some(mark))
        }
    };
    for request in ["p1", "q1", "page1"] {
        assert_eq!(answer(request, "m").unwrap_err(), OVER, "{request}");
    }
    assert_eq!(used(&place, 0), Vec::<String>::new());
    // Also a page, which a window opens before it lets the server go on.
    for request in ["p1", "q1", "page1"] {
        answer(request, &asking.mark(request)).unwrap();
    }
    assert_eq!(used(&place, 3).len(), 3);
    assert_eq!(asking.open(), []);
    asking.end();
}

#[test]
fn a_driver_refusal_preserves_undo_and_the_open_question() {
    let place = Place::new("answer-validation");
    let asking = asking_with(&place, &Account::new(), "question q1\n");
    let file = crate::home::dir(&place.home).join("moved-here.json");
    std::fs::write(&file, r#"{"t-1":{"goingBack":false}}"#).unwrap();
    let mark = asking.mark("q1");
    let reply = |answers| {
        asking
            .core
            .integrated_reply(&asking.run, "q1", answers, Some(&mark))
    };
    assert!(reply(Some(&[])).is_err());
    assert!(file.exists());
    assert_eq!(asking.mark("q1"), mark);
    assert!(used(&place, 0).is_empty());
    reply(None).unwrap();
    assert!(!file.exists());
    asking.end();
}

#[test]
fn a_page_is_never_allowed_by_an_answer_left_in_the_account() {
    let place = Place::new("answer-page");
    let account = Account::new();
    let asking = asking_with(&place, &account, "asks page1\n");
    let allows = asking.answer("page1", picks(PermissionChoice::Allow));
    leave(&account, M1, allows);
    visit(&asking.core);
    assert_eq!(refused(&account, M1), Some(RefusalReason::Unreadable));
    assert_eq!(used(&place, 0), Vec::<String>::new());
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn conduct_answers_are_bound_to_one_open_question_and_never_reach_the_driver() {
    let place = Place::new("conduct-answers");
    let account = Account::new();
    let asking = asking(&place, &account);
    let core = &asking.core;
    let token = crate::integrated::token(&core.integrated, &asking.run).unwrap();
    let put = |id: &str| {
        let q=serde_json::from_value(serde_json::json!({
            "request":id,"call":id,"session":token,"from":"/p","project":"/q",
            "prompt":"Check","worktree":false,"kind":"round","title":"Review","fact":"One more","line":"Review",
            "choices":[{"choice":"allow","message":false,"label":"Allow one more"},{"choice":"deny","message":false,"label":"Stop here"}]
        })).unwrap();
        assert_eq!(core.put_question("window", q).unwrap(), true);
        core.questions.lock().unwrap().last().unwrap().mark.clone()
    };
    let mut rows = core.sessions_held();
    rows.iter_mut().find(|r| r.token == token).unwrap().run = Some(asking.run.clone());
    core.sessions_held_here(rows);
    let first = put("conduct-a");
    let desktop = crate::protocol::dispatch(core, "sessions_held", serde_json::json!({}), |_| {
        Box::new(|_| true)
    })
    .unwrap();
    assert_eq!(desktop["rows"][0]["conduct"][0]["mark"], first);
    assert!(desktop["rows"][0].get("desktopQuestions").is_none());
    let second = put("conduct-b");
    let desktop_card = serde_json::from_value(serde_json::json!({
        "request":"conduct-setting","call":"desktop-change","session":token,"from":"/p","project":"/p",
        "prompt":"","worktree":false,"kind":"settings","card":{"caller":"test"},"title":"Settings","fact":"","line":"Settings",
        "choices":[{"choice":"deny","message":false,"label":"Don't allow"}]
    })).unwrap();
    core.put_question("window", desktop_card).unwrap();
    let desktop = core.sessions_held();
    let settings = &desktop[0].desktop_questions[0];
    assert!(core.phone_rows(&desktop)[0].desktop_questions.is_empty());
    assert!(core
        .integrated_answer(
            &asking.run,
            "conduct-setting",
            Choice::Allow,
            None,
            Some(&settings.mark)
        )
        .is_err());
    core.integrated_answer(
        &asking.run,
        "conduct-setting",
        Choice::Deny,
        None,
        Some(&settings.mark),
    )
    .unwrap();
    assert_eq!(
        core.integrated_answer(
            &asking.run,
            "conduct-setting",
            Choice::Deny,
            None,
            Some(&settings.mark)
        )
        .unwrap_err(),
        OVER
    );
    let held = crate::protocol::dispatch(
        core,
        "sessions_held",
        serde_json::json!({"phoneList":true}),
        |_| Box::new(|_| true),
    )
    .unwrap();
    let row = &held["rows"][0];
    assert_eq!(row["waits"], "permission");
    assert_eq!(row["conduct"][0]["mark"], first);
    assert_eq!(row["conduct"][1]["mark"], second);
    let give = |id, mark, choice| core.integrated_answer(&asking.run, id, choice, None, Some(mark));
    assert_eq!(give("conduct-a", &second, Choice::Allow).unwrap_err(), OVER);
    assert!(give("conduct-a", &first, Choice::AllowAlways)
        .unwrap_err()
        .contains("not offered"));
    let answer = MessageAnswer {
        request: "conduct-b".into(),
        run: asking.run.clone(),
        instance: HERE.into(),
        asked: second.clone(),
        given: picks(PermissionChoice::Allow),
    };
    let receipt = leave(&account, M1, answer);
    visit(core);
    assert_eq!(said(core, M1), Some(State::Given));
    let resend = |id| {
        crate::caller::from_device(Some(phone_device(PHONE)), || {
            acting(phone(), || {
                core.integrated_answer_put(
                    &asking.run,
                    &Sent {
                        request: "conduct-b",
                        given: Given::Choice(Choice::Allow, None),
                        mark: &second,
                        signed: Some((id, &receipt)),
                    },
                )
            })
        })
    };
    resend(M1).unwrap();
    assert_eq!(resend(M2).unwrap_err(), OVER);
    assert_eq!(give("conduct-b", &second, Choice::Allow).unwrap_err(), OVER);
    assert!(core.close_questions(|q| q.question.request == "conduct-a"));
    assert_eq!(give("conduct-a", &first, Choice::Allow).unwrap_err(), OVER);
    let third = put("conduct-c");
    give("conduct-c", &third, Choice::Deny).unwrap();
    assert_eq!(
        core.claim_question("other", "conduct-c", Some("conduct-c"), false),
        "missing"
    );
    assert_eq!(
        core.claim_question("window", "conduct-c", Some("conduct-c"), false),
        serde_json::json!({"phone":"deny"})
    );
    assert_eq!(
        core.claim_question("window", "conduct-c", Some("conduct-c"), true),
        serde_json::json!({"phone":"deny"})
    );
    assert!(core
        .phone_choices
        .lock()
        .unwrap()
        .keys()
        .all(|(_, _, id)| id != "conduct-c"));
    assert!(!core.close_questions(|_| true));
    let remote = put("conduct-remote");
    assert_eq!(
        core.claim_question("window", "conduct-remote", Some("conduct-remote"), true),
        true
    );
    assert_eq!(
        give("conduct-remote", &remote, Choice::Allow).unwrap_err(),
        OVER
    );
    let last = put("conduct-d");
    core.sessions_window_closed();
    assert_eq!(give("conduct-d", &last, Choice::Allow).unwrap_err(), OVER);
    assert_eq!(asking.open().len(), 1);
    asking.end();
}

#[test]
fn a_folder_answer_needs_the_same_open_gate_and_cannot_grant_a_later_one() {
    let place = Place::new("folder-question");
    let core = collecting(&place, &Account::new());
    let row = || {
        serde_json::from_value(serde_json::json!({
            "token":"session", "project":"/project", "harness":"claude-code",
            "needsTrust":true,"trustGate":"own", "startError":"The folder is not trusted yet."
        }))
        .unwrap()
    };
    core.sessions_held_here(vec![row()]);
    let post = || {
        let q = serde_json::from_value(serde_json::json!({
            "request":"conduct-folder","call":"desktop-folder","session":"session",
            "from":"/project","project":"/project","worktree":false,"prompt":"",
            "kind":"folder","card":{"gate":"own","folder":{"target":"/project"}},"title":"Trust","fact":"","line":"Trust",
            "choices":[{"choice":"allow","message":false,"label":"Trust and start"}]
        })).unwrap();
        core.put_question("window", q).unwrap();
        core.sessions_held()[0].desktop_questions[0].mark.clone()
    };
    let answer = |mark: &str| {
        core.integrated_answer(
            "folder-conduct-folder",
            "conduct-folder",
            Choice::Allow,
            None,
            Some(mark),
        )
    };
    assert!(core
        .sessions_held_resume("session")
        .unwrap_err()
        .contains("folder trust"));
    let first = post();
    assert_eq!(
        core.phone_rows(&core.sessions_held())[0].waits_for,
        chord_link::wait_line::WaitLine::of("Answer on the computer running this session.")
    );
    let mut other: crate::sessions_held::HeldRow = row();
    other.trust_gate = Some("other".into());
    let mut detached = row();
    detached.detached = Some(true);
    core.sessions_held_here(vec![detached, other]);
    assert!(core.sessions_held()[0].desktop_questions.is_empty());
    assert_eq!(answer(&first).unwrap_err(), OVER);
    core.sessions_held_here(vec![]);
    assert_eq!(answer(&first).unwrap_err(), OVER);
    core.close_questions(|_| true);
    core.sessions_held_here(vec![row()]);
    let second = post();
    assert_eq!(answer(&first).unwrap_err(), OVER);
    answer(&second).unwrap();
    assert_eq!(answer(&second).unwrap_err(), OVER);
}
