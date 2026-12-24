use super::*;
use chord_link::account_crypto::message::refusal;
use chord_link::account_inbox::NotSent;
use chord_link::account_signin::http::Cause;
use chord_link::scratch::Scratch;
use serde_json::json;
use std::cell::{Cell, RefCell};

const M1: &str = "11111111-1111-4111-8111-111111111111";
const M2: &str = "22222222-2222-4222-8222-222222222222";
const AT: u64 = 1_000_000_000;
const OUT: u64 = AT + WAITS + AFTER;

fn id(message: &str) -> Id {
    page_id(message).unwrap()
}

fn machine() -> Id {
    Id::from([2; 16])
}

/// A message left in the account, with `more` of its fields.
fn message(name: &str, more: Value) -> Value {
    let mut message = json!({
        "id": name, "text": "Open a PR", "state": "waiting", "at": AT, "error": null,
        "doubtful": false, "mail": { "reached": "account", "tried": true },
    });
    for (key, value) in more.as_object().unwrap() {
        message[key] = value.clone();
    }
    message
}

fn words(messages: &[Value]) -> Value {
    json!({ "version": 1, "boxes": [
        { "machine": machine().to_string(), "token": "t-1", "unsent": messages }
    ] })
}

/// The account as the phone asks it, and the app.
struct World {
    _home: Scratch,
    told: Told,
    stands: RefCell<Vec<Stand>>,
    offline: Cell<bool>,
    asked: Cell<usize>,
    in_front: Cell<bool>,
    collects: Cell<bool>,
}

impl World {
    fn new(name: &str) -> Self {
        let home = Scratch::new(name);
        let told = Told(Folder::at(&home.path().join("mail")));
        World {
            _home: home,
            told,
            stands: RefCell::default(),
            offline: Cell::default(),
            asked: Cell::default(),
            in_front: Cell::default(),
            collects: Cell::default(),
        }
    }

    fn stand(
        &self,
        message: &str,
        state: MessageState,
        reason: Option<chord_link::account_crypto::wire::RefusalContent>,
    ) {
        self.stands.replace(vec![Stand {
            id: id(message),
            state,
            expires: None,
            reason,
        }]);
    }

    fn with<T>(&self, act: impl FnOnce(&Ways) -> T) -> T {
        act(&Ways {
            stands: &|_| {
                self.asked.set(self.asked.get() + 1);
                match self.offline.get() {
                    true => Err(Error::Unreachable(Cause::not_connected("away"))),
                    false => Ok(self.stands.borrow().clone()),
                }
            },
            collects: &|_| self.collects.get(),
            in_front: &|of, token| {
                self.in_front.get() && of == machine().to_string() && token == "t-1"
            },
        })
    }

    fn look(&self, words: &Value, now: u64) -> (Vec<Why>, Plan) {
        let (tells, plan) = self.with(|ways| self.told.look(words, now, ways));
        (tells.into_iter().map(|tell| tell.why).collect(), plan)
    }

    fn refused(&self, words: &Value, message: &str, why: Why) -> Vec<Tell> {
        let said = NotSent {
            message: id(message),
            host: machine(),
            session: "t-1".into(),
            why,
        };
        self.with(|ways| self.told.refused(words, &[said], ways))
    }
}

#[test]
fn a_message_no_computer_collected_is_told_once_when_it_ran_out() {
    let world = World::new("not-sent-expired");
    let words = words(&[message(M1, json!({}))]);
    assert_eq!(world.told.plan(&words).next, Some(OUT));
    let (told, plan) = world.look(&words, OUT - 1);
    assert_eq!((told, plan.next), (vec![], Some(OUT)));
    assert_eq!(world.asked.get(), 0);
    world.stand(M1, MessageState::Expired, None);
    let (told, plan) = world.look(&words, OUT);
    assert_eq!((told, plan.next), (vec![Why::Waited], None));
    // Neither another look, a save nor the computer's word tells it again.
    assert_eq!(world.told.plan(&words), Plan::default());
    assert!(world.look(&words, OUT + HOUR).0.is_empty());
    assert!(world.refused(&words, M1, Why::SessionGone).is_empty());
    assert_eq!(world.told.of(&words, &id(M1)).unwrap().why, Why::Waited);
}

#[test]
fn the_time_the_account_names_counts_where_it_named_one() {
    let world = World::new("not-sent-expires");
    let mail = json!({ "reached": "away", "expires": AT + HOUR });
    let words = words(&[message(M1, json!({ "mail": mail })), message(M2, json!({}))]);
    assert_eq!(world.told.plan(&words).next, Some(AT + HOUR + AFTER));
}

#[test]
fn a_message_its_computer_collected_meanwhile_is_not_told_unless_that_refuses_it() {
    let world = World::new("not-sent-taken");
    let words = words(&[message(M1, json!({}))]);
    world.stand(M1, MessageState::Taken, None);
    let (told, plan) = world.look(&words, OUT);
    assert_eq!((told, plan), (vec![], Plan::default()));
    assert_eq!(world.told.plan(&words), Plan::default());
    let told = world.refused(&words, M1, Why::Refused);
    assert_eq!(told[0].why, Why::Refused);
    assert_eq!(
        (told[0].machine, told[0].token.as_str()),
        (machine(), "t-1")
    );
}

#[test]
fn without_the_account_it_is_looked_at_again_once_there_is_a_network() {
    let world = World::new("not-sent-offline");
    let words = words(&[message(M1, json!({}))]);
    world.offline.set(true);
    let (told, plan) = world.look(&words, OUT);
    assert!(told.is_empty());
    assert_eq!((plan.next, plan.network), (Some(OUT + MINUTE), true));
    // One the account never had needs no word of it.
    let world = World::new("not-sent-offline-here");
    let words = super::tests::words(&[message(M2, json!({ "mail": { "reached": "phone" } }))]);
    world.offline.set(true);
    assert_eq!(world.look(&words, OUT).0, [Why::Waited]);
    assert_eq!(world.asked.get(), 0);
}

#[test]
fn a_refusal_the_computer_could_not_tell_of_is_told_with_its_reason() {
    for (reason, moved_to, why) in [
        (RefusalReason::SessionGone, None, Why::SessionGone),
        (
            RefusalReason::SessionMoved,
            Some(Id::from([3; 16])),
            Why::Moved {
                to: Some(Id::from([3; 16])),
            },
        ),
    ] {
        let world = World::new("not-sent-refused");
        let refusal = refusal(reason, moved_to);
        world.stand(M1, MessageState::Refused, Some(refusal));
        let words = words(&[message(M1, json!({}))]);
        assert_eq!(world.look(&words, OUT).0, [why]);
    }
}

#[test]
fn one_the_account_does_not_call_ended_is_looked_at_again() {
    let world = World::new("not-sent-waiting");
    let words = words(&[message(M1, json!({}))]);
    world.stand(M1, MessageState::Waiting, None);
    let (told, plan) = world.look(&words, OUT);
    assert_eq!((told, plan.next), (vec![], Some(OUT + AGAIN)));
}

#[test]
fn what_the_computer_may_have_or_the_user_took_back_never_runs_out() {
    for more in [
        json!({ "state": "held" }),
        json!({ "doubtful": true }),
        json!({ "undone": true }),
        json!({ "unsaid": { "from": "x" } }),
        json!({ "mail": { "reached": "account", "direct": true } }),
        json!({ "mail": { "reached": "account", "back": true } }),
        json!({ "mail": { "reached": "computer" } }),
        // It ended before the phone looked for such.
        json!({ "state": "dropped", "error": "it waited for the computer for 3 days" }),
    ] {
        let world = World::new("not-sent-none");
        let words = words(&[message(M1, more.clone())]);
        assert_eq!(world.told.plan(&words), Plan::default(), "{more}");
        assert!(world.look(&words, OUT).0.is_empty(), "{more}");
    }
}

#[test]
fn a_notice_goes_with_its_message_and_with_a_take_back() {
    let world = World::new("not-sent-withdrawn");
    let both = [message(M1, json!({})), message(M2, json!({}))];
    let told = words(&both);
    assert_eq!(world.look(&told, OUT).0.len(), 2);
    let back = message(
        M2,
        json!({ "mail": { "reached": "account", "back": true } }),
    );
    let plan = world.told.plan(&words(&[back]));
    assert_eq!(plan.withdraw, [id(M2), id(M1)]);
    assert!(!world.told.told(&id(M1)) && !world.told.told(&id(M2)));
    assert_eq!(world.told.plan(&told).withdraw, []);
}

#[test]
fn what_the_page_ended_out_of_sight_is_told_and_what_the_user_saw_is_not() {
    let world = World::new("not-sent-page");
    let both = [message(M1, json!({})), message(M2, json!({}))];
    world.told.plan(&words(&both));
    let ended = json!({ "state": "dropped", "error": "this session was deleted on the computer" });
    let ended = words(&[message(M1, ended.clone()), message(M2, ended)]);
    assert!(world.told.seen([id(M2)]).is_empty());
    assert_eq!(world.told.plan(&ended).next, Some(0));
    assert_eq!(world.look(&ended, AT).0, [Why::SessionGone]);
    assert_eq!(world.told.seen([id(M1)]), [id(M1)]);
    assert!(world.refused(&ended, M2, Why::SessionGone).is_empty());
}

#[test]
fn a_computers_refusal_is_told_only_of_what_this_phone_still_has_waiting() {
    let world = World::new("not-sent-event");
    let waiting = words(&[message(M1, json!({}))]);
    assert!(world.refused(&waiting, M2, Why::Refused).is_empty());
    let back = json!({ "mail": { "reached": "account", "back": true } });
    let back = words(&[message(M1, back)]);
    assert!(world.refused(&back, M1, Why::Refused).is_empty());
    let onward = json!({ "onward": { "to": "x", "id": M2 } });
    let onward = words(&[message(M1, onward)]);
    assert!(world.refused(&onward, M1, Why::Refused).is_empty());
    assert_eq!(world.refused(&waiting, M1, Why::Refused).len(), 1);
}

#[test]
fn a_message_that_goes_on_to_another_computer_is_told_only_once_it_ran_out() {
    let world = World::new("not-sent-moved");
    let words = words(&[message(M1, json!({}))]);
    let moved = Why::Moved {
        to: Some(Id::from([3; 16])),
    };
    world.collects.set(true);
    assert!(world.refused(&words, M1, moved).is_empty());
    assert_eq!(world.told.plan(&words).next, Some(OUT));
    world.collects.set(false);
    assert_eq!(world.refused(&words, M1, moved).len(), 1);
}

#[test]
fn nothing_is_told_of_the_conversation_the_user_looks_at() {
    let world = World::new("not-sent-front");
    let words = words(&[message(M1, json!({}))]);
    world.in_front.set(true);
    assert!(world.refused(&words, M1, Why::Refused).is_empty());
    world.in_front.set(false);
    assert!(world.look(&words, OUT).0.is_empty());
    assert!(world.told.of(&words, &id(M1)).is_none());
}

#[test]
fn what_is_kept_holds_no_words_and_no_session() {
    let world = World::new("not-sent-file");
    let words = words(&[message(M1, json!({}))]);
    world.look(&words, OUT);
    let kept = String::from_utf8(world.told.0.told().unwrap()).unwrap();
    assert!(!kept.contains("PR") && !kept.contains("t-1"), "{kept}");
}
