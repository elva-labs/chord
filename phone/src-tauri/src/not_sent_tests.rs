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
const DAY: u64 = 24 * HOUR;

const WAITED: &str = "it waited for the computer for 3 days";
const GONE: &str = "this session was deleted on the computer";
const MOVED: &str = "the session moved to another machine";
const REFUSED: &str = "the computer refused the message";

fn id(message: &str) -> Id {
    page_id(message).unwrap()
}

fn machine() -> Id {
    Id::from([2; 16])
}

fn elsewhere() -> Id {
    Id::from([3; 16])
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

fn back(name: &str) -> Value {
    message(
        name,
        json!({ "mail": { "reached": "account", "back": true } }),
    )
}

fn words(messages: &[Value]) -> Value {
    json!({ "version": 1, "boxes": [
        { "machine": machine().to_string(), "token": "t-1", "unsent": messages }
    ] })
}

fn times(next: Option<u64>, online: Option<u64>) -> Times {
    Times { next, online }
}

/// A notice as the system was given it.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    id: Id,
    text: String,
    left: u64,
    only: bool,
}

type Meanwhile = RefCell<Option<Box<dyn Fn(&Phone)>>>;

/// The phone, its system and its account.
struct Phone {
    _home: Scratch,
    folder: Arc<Folder>,
    told: Told,
    now: Cell<u64>,
    words: RefCell<Value>,
    unread: Cell<bool>,
    stands: RefCell<Vec<Stand>>,
    offline: Cell<bool>,
    /// How often the account was asked how messages stand.
    lookups: Cell<usize>,
    onward: Cell<Onward>,
    further: RefCell<Vec<Further>>,
    in_front: Cell<bool>,
    says: RefCell<Option<Says>>,
    /// What happens while the account is asked, and while texts are read.
    in_stands: Meanwhile,
    in_says: Meanwhile,
    /// The system takes no notice of this message.
    refuses: Cell<Option<Id>>,
    shown: RefCell<Vec<Shown>>,
    stores: Cell<bool>,
    plans: RefCell<Vec<Plan>>,
}

impl World for Phone {
    fn now(&self) -> u64 {
        self.now.get()
    }

    fn words(&self) -> Result<Option<Value>, Unread> {
        match self.unread.get() {
            true => Err(Unread),
            false => Ok(Some(self.words.borrow().clone())),
        }
    }

    fn stands(&self, _: &[Id]) -> Result<Vec<Stand>, Error> {
        self.lookups.set(self.lookups.get() + 1);
        self.meanwhile(&self.in_stands);
        match self.offline.get() {
            true => Err(Error::Unreachable(Cause::not_connected("away"))),
            false => Ok(self.stands.borrow().clone()),
        }
    }

    fn onward(&self, further: &Further) -> Onward {
        self.further.borrow_mut().push(*further);
        self.onward.get()
    }

    fn in_front(&self, of: &str, token: &str) -> bool {
        self.in_front.get() && of == machine().to_string() && token == "t-1"
    }

    fn says(&self, tells: &[Tell]) -> Vec<Says> {
        self.meanwhile(&self.in_says);
        let says = tells.iter().map(|tell| {
            let of = |tell: &Tell| Says::This(json!(because(tell.why)));
            self.says.borrow().clone().unwrap_or_else(|| of(tell))
        });
        says.collect()
    }

    fn show(&self, id: &Id, says: &Value, left: u64, only: bool) -> bool {
        if self.refuses.get() == Some(*id) {
            return false;
        }
        self.shown.borrow_mut().push(Shown {
            id: *id,
            text: says.as_str().unwrap().into(),
            left,
            only,
        });
        true
    }

    fn asks(&self, plan: &Plan) -> bool {
        self.plans.borrow_mut().push(plan.clone());
        self.stores.get()
    }
}

impl Phone {
    fn new(name: &str) -> Self {
        let home = Scratch::new(name);
        let folder = Folder::at(&home.path().join("mail"));
        Phone {
            _home: home,
            told: Told::of(Arc::clone(&folder), folder.life()),
            folder,
            now: Cell::new(AT),
            words: RefCell::new(words(&[])),
            unread: Cell::default(),
            stands: RefCell::default(),
            offline: Cell::default(),
            lookups: Cell::default(),
            onward: Cell::new(Onward::CollectsNone),
            further: RefCell::default(),
            in_front: Cell::default(),
            says: RefCell::default(),
            in_stands: RefCell::default(),
            in_says: RefCell::default(),
            refuses: Cell::default(),
            shown: RefCell::default(),
            stores: Cell::new(true),
            plans: RefCell::default(),
        }
    }

    /// One with these messages, saved at [`AT`].
    fn with(name: &str, messages: &[Value]) -> Self {
        let phone = Phone::new(name);
        phone.save(messages);
        phone
    }

    fn meanwhile(&self, of: &Meanwhile) {
        let does = of.borrow_mut().take();
        if let Some(does) = does {
            does(self);
        }
    }

    fn save(&self, messages: &[Value]) {
        let save = || {
            self.words.replace(words(messages));
            Ok::<_, ()>(((), Some(words(messages))))
        };
        let asks = |plan: &Plan| self.asks(plan);
        self.told.save(save, self.now.get(), &asks).unwrap();
    }

    fn stand(
        &self,
        message: &str,
        state: MessageState,
        reason: Option<chord_link::account_crypto::wire::RefusalContent>,
    ) {
        self.stands.borrow_mut().push(Stand {
            id: id(message),
            state,
            expires: None,
            reason,
        });
    }

    /// What is shown by a look at `now`.
    fn look(&self, now: u64) -> Vec<String> {
        self.now.set(now);
        let before = self.shown.borrow().len();
        self.told.look(self);
        let shown = &self.shown.borrow()[before..];
        shown.iter().map(|shown| shown.text.clone()).collect()
    }

    fn hear(&self, message: &str, why: Why) -> bool {
        let said = NotSent {
            message: id(message),
            host: machine(),
            session: "t-1".into(),
            why,
        };
        let asks = |plan: &Plan| self.asks(plan);
        self.told.hear(&[said], self.now.get(), &asks)
    }

    /// What is shown as the computer says why the message was not sent.
    fn refused(&self, message: &str, why: Why) -> Vec<String> {
        assert!(self.hear(message, why));
        self.look(self.now.get())
    }

    fn seen(&self, message: &str) {
        self.told.seen([id(message)], &|plan| self.asks(plan));
    }

    /// When the system is to look by the last it was asked.
    fn times(&self) -> Times {
        let plans = self.plans.borrow();
        let asked = plans.iter().rev().find_map(|plan| plan.times);
        asked.unwrap_or_default()
    }

    fn withdrawn(&self) -> Vec<Id> {
        let plans = self.plans.borrow();
        plans
            .iter()
            .flat_map(|plan| plan.withdraw.clone())
            .collect()
    }
}

#[test]
fn a_message_no_computer_collected_is_told_once_when_it_ran_out() {
    let phone = Phone::with("not-sent-expired", &[message(M1, json!({}))]);
    assert_eq!(phone.times(), times(Some(OUT), None));
    assert!(phone.look(OUT - 1).is_empty());
    assert_eq!((phone.lookups.get(), phone.times().next), (0, Some(OUT)));
    phone.stand(M1, MessageState::Expired, None);
    assert_eq!(phone.look(OUT), [WAITED]);
    assert_eq!(phone.times(), Times::default());
    // Neither a save, another look nor the computer's word tells it again.
    phone.save(&[message(M1, json!({}))]);
    assert!(phone.look(OUT + HOUR).is_empty());
    assert!(phone.refused(M1, Why::SessionGone).is_empty());
    assert!(phone.told.told(&id(M1)) && phone.withdrawn().is_empty());
}

#[test]
fn the_time_the_account_names_counts_where_it_named_one() {
    let mail = json!({ "reached": "away", "expires": AT + HOUR });
    let named = message(M1, json!({ "mail": mail }));
    let phone = Phone::with("not-sent-expires", &[named, message(M2, json!({}))]);
    assert_eq!(phone.times().next, Some(AT + HOUR + AFTER));
}

#[test]
fn a_message_its_computer_collected_meanwhile_is_not_told_unless_that_refuses_it() {
    let phone = Phone::with("not-sent-taken", &[message(M1, json!({}))]);
    phone.stand(M1, MessageState::Taken, None);
    assert!(phone.look(OUT).is_empty());
    assert_eq!(phone.times(), Times::default());
    assert_eq!(phone.refused(M1, Why::Refused), [REFUSED]);
}

#[test]
fn only_what_needs_the_account_waits_for_a_network() {
    let later = json!({ "at": AT + HOUR });
    let phone = Phone::with(
        "not-sent-offline",
        &[message(M1, json!({})), message(M2, later)],
    );
    phone.offline.set(true);
    assert!(phone.look(OUT).is_empty());
    assert_eq!(phone.times(), times(Some(OUT + HOUR), Some(OUT + MINUTE)));
    // It is not asked before that time, and tells once it can.
    phone.offline.set(false);
    phone.look(OUT + MINUTE - 1);
    assert_eq!(phone.lookups.get(), 1);
    assert_eq!(phone.look(OUT + MINUTE), [WAITED]);
}

#[test]
fn one_the_account_never_had_needs_no_word_of_it() {
    let here = message(M1, json!({ "mail": { "reached": "phone" } }));
    let phone = Phone::with("not-sent-offline-here", &[here]);
    phone.offline.set(true);
    assert_eq!(phone.look(OUT), [WAITED]);
    assert_eq!(phone.lookups.get(), 0);
}

#[test]
fn a_refusal_the_computer_could_not_tell_of_is_told_with_its_reason() {
    for (reason, moved_to, text) in [
        (RefusalReason::SessionGone, None, GONE),
        (RefusalReason::SessionMoved, Some(elsewhere()), MOVED),
    ] {
        let phone = Phone::with("not-sent-refused", &[message(M1, json!({}))]);
        phone.stand(M1, MessageState::Refused, Some(refusal(reason, moved_to)));
        assert_eq!(phone.look(OUT), [text]);
    }
}

#[test]
fn one_the_account_does_not_call_ended_is_looked_at_again() {
    let phone = Phone::with("not-sent-waiting", &[message(M1, json!({}))]);
    phone.stand(M1, MessageState::Waiting, None);
    assert!(phone.look(OUT).is_empty());
    assert_eq!(phone.times(), times(Some(OUT + AGAIN), None));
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
        json!({ "state": "dropped", "error": WAITED }),
    ] {
        let phone = Phone::with("not-sent-none", &[message(M1, more.clone())]);
        assert_eq!(phone.times(), Times::default(), "{more}");
        assert!(phone.look(OUT).is_empty(), "{more}");
    }
}

#[test]
fn a_notice_goes_with_its_message_and_with_a_take_back() {
    let both = [message(M1, json!({})), message(M2, json!({}))];
    let phone = Phone::with("not-sent-withdrawn", &both);
    assert_eq!(phone.look(OUT).len(), 2);
    phone.save(&[back(M2)]);
    let mut gone = phone.withdrawn();
    gone.sort();
    assert_eq!(gone, [id(M1), id(M2)]);
    assert!(!phone.told.told(&id(M1)) && !phone.told.told(&id(M2)));
    phone.save(&both);
    assert_eq!(phone.withdrawn().len(), 2);
}

#[test]
fn what_the_page_ended_out_of_sight_is_told_and_what_the_user_saw_is_not() {
    let both = [message(M1, json!({})), message(M2, json!({}))];
    let phone = Phone::with("not-sent-page", &both);
    let ended = json!({ "state": "dropped", "error": GONE });
    phone.seen(M2);
    phone.save(&[message(M1, ended.clone()), message(M2, ended)]);
    assert_eq!(phone.times().next, Some(0));
    assert_eq!(phone.look(AT), [GONE]);
    phone.seen(M1);
    assert_eq!(phone.withdrawn(), [id(M1)]);
    assert!(phone.refused(M2, Why::SessionGone).is_empty());
}

#[test]
fn a_computers_refusal_is_told_only_of_what_this_phone_still_has_waiting() {
    let phone = Phone::with("not-sent-event", &[message(M1, json!({}))]);
    assert!(phone.refused(M2, Why::Refused).is_empty());
    phone.save(&[back(M1)]);
    assert!(phone.refused(M1, Why::Refused).is_empty());
    let onward = json!({ "onward": { "to": "x", "id": M2 } });
    phone.save(&[message(M1, onward)]);
    assert!(phone.refused(M1, Why::Refused).is_empty());
    let phone = Phone::with("not-sent-event-waiting", &[message(M1, json!({}))]);
    assert_eq!(phone.refused(M1, Why::Refused), [REFUSED]);
}

#[test]
fn one_the_page_takes_to_be_held_is_told_once_its_computer_drops_it() {
    let held = message(M1, json!({ "state": "held" }));
    let phone = Phone::with("not-sent-held", std::slice::from_ref(&held));
    assert_eq!(phone.refused(M1, Why::Refused), [REFUSED]);
    phone.save(&[held]);
    assert!(phone.withdrawn().is_empty());
}

#[test]
fn a_moved_message_is_told_where_it_goes_no_further() {
    let moved = Why::Moved {
        to: Some(elsewhere()),
    };
    let phone = Phone::with("not-sent-moved", &[message(M1, json!({}))]);
    phone.onward.set(Onward::Collects);
    assert!(phone.refused(M1, moved).is_empty());
    assert_eq!(phone.times().next, Some(OUT));
    for goes in [Onward::CollectsNone, Onward::Gone] {
        let phone = Phone::with("not-sent-moved-ends", &[message(M1, json!({}))]);
        phone.onward.set(goes);
        assert_eq!(phone.refused(M1, moved), [MOVED], "{goes:?}");
    }
    // One left behind by the move has nowhere to go.
    let phone = Phone::with("not-sent-stayed", &[message(M1, json!({}))]);
    phone.onward.set(Onward::Collects);
    assert_eq!(phone.refused(M1, Why::Moved { to: None }), [MOVED]);
    assert!(phone.further.borrow().is_empty());
}

#[test]
fn a_moved_message_goes_on_also_where_the_phone_gave_it_directly_too() {
    let moved = Why::Moved {
        to: Some(elsewhere()),
    };
    for more in [
        json!({ "mail": { "reached": "account", "direct": true } }),
        json!({ "doubtful": true }),
        json!({ "state": "held" }),
        json!({ "mail": { "reached": "computer" }, "state": "held" }),
    ] {
        let unsure = message(M1, more.clone());
        let phone = Phone::with("not-sent-moved-direct", std::slice::from_ref(&unsure));
        phone.onward.set(Onward::Collects);
        assert!(phone.refused(M1, moved).is_empty(), "{more}");
        // It is told where the page never got to send it on.
        phone.save(&[unsure]);
        assert_eq!(phone.times(), times(Some(OUT), None), "{more}");
        assert_eq!(phone.look(OUT), [MOVED], "{more}");
    }
    // The page sends it on, and says itself how that ends.
    let phone = Phone::with("not-sent-moved-onward", &[message(M1, json!({}))]);
    phone.onward.set(Onward::Collects);
    assert!(phone.refused(M1, moved).is_empty());
    let onward = json!({ "onward": { "to": "x", "id": M2 }, "doubtful": false });
    phone.save(&[message(M1, onward)]);
    assert_eq!(phone.look(OUT), [WAITED]);
}

#[test]
fn a_move_the_account_tells_of_is_decided_as_one_its_computer_tells_of() {
    let phone = Phone::with("not-sent-moved-account", &[message(M1, json!({}))]);
    phone.onward.set(Onward::Collects);
    phone.offline.set(true);
    phone.look(OUT);
    // The account named a later time meanwhile.
    let mail = json!({ "reached": "account", "tried": true, "expires": OUT + HOUR });
    phone.save(&[message(M1, json!({ "mail": mail }))]);
    phone.offline.set(false);
    let moved = refusal(RefusalReason::SessionMoved, Some(elsewhere()));
    phone.stand(M1, MessageState::Refused, Some(moved));
    assert!(phone.look(OUT + MINUTE).is_empty());
    let until = OUT + HOUR + AFTER;
    assert_eq!(phone.times(), times(Some(until), None));
    assert_eq!(phone.look(until), [MOVED]);
}

#[test]
fn one_whose_images_still_arrive_is_told_only_once_the_account_ended_it() {
    let phone = Phone::with("not-sent-arriving", &[message(M1, json!({}))]);
    phone.stand(M1, MessageState::Arriving, None);
    assert!(phone.look(OUT).is_empty());
    assert_eq!(phone.times(), times(Some(OUT + AGAIN), None));
    phone.stands.borrow_mut().clear();
    phone.stand(M1, MessageState::Expired, None);
    assert_eq!(phone.look(OUT + AGAIN), [WAITED]);
}

#[test]
fn whether_a_moved_message_goes_on_is_asked_again_where_that_is_unsure() {
    let moved = Why::Moved {
        to: Some(elsewhere()),
    };
    let phone = Phone::with("not-sent-moved-unsure", &[message(M1, json!({}))]);
    phone.onward.set(Onward::Later);
    assert!(phone.refused(M1, moved).is_empty());
    assert_eq!(phone.times(), times(None, Some(AT + MINUTE)));
    phone.onward.set(Onward::CollectsNone);
    assert_eq!(phone.look(AT + MINUTE), [MOVED]);
}

#[test]
fn the_outbox_decides_by_the_images_and_the_moves_before() {
    let more = json!({ "hops": 4, "images": [{}], "missingImages": true });
    let phone = Phone::with("not-sent-further", &[message(M1, more)]);
    let to = Some(elsewhere());
    phone.refused(M1, Why::Moved { to });
    let further = Further {
        to: elsewhere(),
        images: true,
        missing: true,
        hops: 4,
    };
    assert_eq!(*phone.further.borrow(), [further]);
}

#[test]
fn nothing_is_told_of_the_conversation_the_user_looks_at() {
    let phone = Phone::with("not-sent-front", &[message(M1, json!({}))]);
    phone.in_front.set(true);
    assert!(phone.refused(M1, Why::Refused).is_empty());
    phone.in_front.set(false);
    assert!(phone.look(OUT).is_empty());
    assert!(!phone.told.told(&id(M1)));
}

#[test]
fn nothing_is_told_of_a_machine_the_user_wants_nothing_of() {
    let phone = Phone::with("not-sent-unwanted", &[message(M1, json!({}))]);
    phone.says.replace(Some(Says::Unwanted));
    assert!(phone.look(OUT).is_empty());
    phone.says.replace(None);
    assert!(phone.look(OUT + DAY).is_empty());
}

#[test]
fn what_is_kept_holds_no_words_and_no_session() {
    let phone = Phone::with("not-sent-file", &[message(M1, json!({}))]);
    phone.look(OUT);
    let kept = String::from_utf8(phone.folder.told().unwrap()).unwrap();
    assert!(!kept.contains("PR") && !kept.contains("t-1"), "{kept}");
}

#[test]
fn a_message_taken_back_while_the_account_is_asked_is_not_told() {
    let phone = Phone::with("not-sent-back-asked", &[message(M1, json!({}))]);
    let takes_back = |phone: &Phone| phone.save(&[back(M1)]);
    phone.in_stands.replace(Some(Box::new(takes_back)));
    assert!(phone.look(OUT).is_empty());
    assert_eq!(phone.times(), Times::default());
}

#[test]
fn a_message_taken_back_while_its_text_is_read_is_not_told() {
    for left in [vec![back(M1)], vec![]] {
        let phone = Phone::with("not-sent-back-read", &[message(M1, json!({}))]);
        let takes_back = move |phone: &Phone| phone.save(&left);
        phone.in_says.replace(Some(Box::new(takes_back)));
        assert!(phone.look(OUT).is_empty());
        assert_eq!(phone.withdrawn(), [id(M1)]);
        assert!(phone.look(OUT + HOUR).is_empty());
    }
}

#[test]
fn what_the_page_saved_counts_also_where_it_could_not_be_noted() {
    let phone = Phone::with("not-sent-unnoted", &[message(M1, json!({}))]);
    let takes_back = |phone: &Phone| {
        phone.words.replace(words(&[back(M1)]));
    };
    phone.in_says.replace(Some(Box::new(takes_back)));
    assert!(phone.look(OUT).is_empty());
    assert_eq!(phone.withdrawn(), [id(M1)]);
}

#[test]
fn what_its_computer_says_while_the_account_is_asked_is_told() {
    let phone = Phone::with("not-sent-heard-asked", &[message(M1, json!({}))]);
    phone.stand(M1, MessageState::Taken, None);
    let hears = |phone: &Phone| assert!(phone.hear(M1, Why::Refused));
    phone.in_stands.replace(Some(Box::new(hears)));
    phone.look(OUT);
    assert_eq!(phone.look(OUT + 1), [REFUSED]);
}

#[test]
fn a_message_sent_while_a_look_is_under_way_is_looked_at_in_its_time() {
    let phone = Phone::with("not-sent-newer", &[message(M1, json!({}))]);
    let sends = |phone: &Phone| {
        let newer = message(M2, json!({ "at": AT + HOUR }));
        phone.save(&[message(M1, json!({})), newer]);
    };
    phone.in_stands.replace(Some(Box::new(sends)));
    assert_eq!(phone.look(OUT), [WAITED]);
    assert_eq!(phone.times(), times(Some(OUT + HOUR), None));
}

#[test]
fn a_notice_the_system_did_not_take_is_shown_at_the_next_look() {
    let both = [message(M1, json!({})), message(M2, json!({}))];
    let phone = Phone::with("not-sent-not-taken", &both);
    phone.refuses.set(Some(id(M1)));
    phone.look(OUT);
    let shown = |phone: &Phone| {
        let shown = phone.shown.borrow();
        shown.iter().map(|shown| shown.id).collect::<Vec<_>>()
    };
    assert_eq!(shown(&phone), [id(M2)]);
    assert_eq!(phone.times().next, Some(OUT + MINUTE));
    phone.refuses.set(None);
    phone.look(OUT + MINUTE);
    assert_eq!(shown(&phone), [id(M2), id(M1)]);
}

#[test]
fn a_notice_is_shown_by_the_next_process_where_one_ended_before() {
    let mut phone = Phone::with("not-sent-ended", &[message(M1, json!({}))]);
    // It gets no further than the texts.
    let ends = |phone: &Phone| phone.unread.set(true);
    phone.in_says.replace(Some(Box::new(ends)));
    assert!(phone.look(OUT).is_empty());
    phone.unread.set(false);
    phone.told = Told::of(Arc::clone(&phone.folder), phone.folder.life());
    assert_eq!(phone.look(OUT + 1), [WAITED]);
    assert_eq!(phone.lookups.get(), 1);
}

#[test]
fn a_computers_word_is_told_by_the_next_process_where_one_ended_before() {
    let mut phone = Phone::with("not-sent-heard", &[message(M1, json!({}))]);
    assert!(phone.hear(M1, Why::Refused));
    assert_eq!(phone.times().next, Some(AT + MINUTE));
    phone.told = Told::of(Arc::clone(&phone.folder), phone.folder.life());
    assert_eq!(phone.look(AT + MINUTE), [REFUSED]);
}

#[test]
fn words_that_can_not_be_read_now_are_looked_at_again() {
    let phone = Phone::with("not-sent-unread", &[message(M1, json!({}))]);
    phone.unread.set(true);
    phone.now.set(OUT);
    assert!(phone.told.look(&phone));
    phone.unread.set(false);
    assert_eq!(phone.look(OUT), [WAITED]);
}

#[test]
fn the_system_is_asked_again_for_what_it_did_not_store() {
    let phone = Phone::new("not-sent-owed");
    phone.stores.set(false);
    phone.save(&[message(M1, json!({}))]);
    let owes = || phone.told.owes(&|plan| phone.asks(plan));
    owes();
    assert_eq!(phone.plans.borrow().len(), 2);
    phone.stores.set(true);
    owes();
    assert_eq!(phone.times(), times(Some(OUT), None));
    owes();
    phone.save(&[message(M1, json!({}))]);
    assert_eq!(phone.plans.borrow().len(), 3);
    // A look that could not have the next one stored is run again.
    phone.stores.set(false);
    assert!(phone.told.look(&phone));
}

#[test]
fn a_notice_said_anew_stands_no_longer_than_the_first() {
    let phone = Phone::with("not-sent-anew", &[message(M1, json!({}))]);
    phone.look(OUT);
    let left = |days: u64| STANDS - days * DAY / 1000;
    for days in [1, 3] {
        phone.now.set(OUT + days * DAY);
        assert!(!phone.told.again(&id(M1), &phone));
        let last = phone.shown.borrow().last().cloned().unwrap();
        assert_eq!((last.left, last.only), (left(days), true));
    }
    phone.now.set(OUT + 7 * DAY);
    phone.told.again(&id(M1), &phone);
    assert_eq!(phone.shown.borrow().len(), 3);
}

#[test]
fn a_notice_is_not_said_anew_once_its_message_was_taken_back() {
    let phone = Phone::with("not-sent-anew-back", &[message(M1, json!({}))]);
    phone.look(OUT);
    let takes_back = |phone: &Phone| phone.save(&[back(M1)]);
    phone.in_says.replace(Some(Box::new(takes_back)));
    phone.told.again(&id(M1), &phone);
    assert_eq!(phone.shown.borrow().len(), 1);
    assert_eq!(phone.withdrawn(), [id(M1)]);
}

/// Has the folder hold the message as one the account answered `state` of.
fn stood(phone: &Phone, message: &str, state: &str) {
    let mail = phone._home.path().join("mail");
    let mark = json!({ "tried": true, "back": false, "told_back": false, "state": state });
    let sealed = name(&id(message));
    std::fs::write(mail.join(format!("{sealed}.mark")), mark.to_string()).unwrap();
    std::fs::write(mail.join(sealed), "sealed").unwrap();
}

#[test]
fn a_look_that_is_due_stays_so_until_it_ran_whatever_the_page_saves() {
    let later = message(M2, json!({ "at": AT + HOUR }));
    let both = [message(M1, json!({})), later];
    for next_process in [false, true] {
        let mut phone = Phone::with("not-sent-due", &both);
        stood(&phone, M1, "computer-gone");
        phone.told.look_at(AT, &|plan| phone.asks(plan));
        if next_process {
            phone.told = Told::of(Arc::clone(&phone.folder), phone.folder.life());
        }
        phone.save(&both);
        assert!(phone.times().next.is_some_and(|next| next <= AT));
        assert_eq!(phone.look(AT), [because(Why::ComputerGone)]);
        assert_eq!(phone.times().next, Some(OUT + HOUR));
        phone.save(&both);
        assert_eq!(phone.times().next, Some(OUT + HOUR));
    }
}

#[test]
fn nothing_is_told_or_planned_for_an_account_the_phone_left() {
    let phone = Phone::with("not-sent-left", &[message(M1, json!({}))]);
    let planned = phone.plans.borrow().len();
    phone.folder.clear().unwrap();
    phone.save(&[message(M1, json!({})), message(M2, json!({ "at": AT - 1 }))]);
    assert!(!phone.hear(M1, Why::Refused));
    assert!(phone.look(OUT).is_empty());
    phone.seen(M1);
    phone.told.owes(&|plan| phone.asks(plan));
    phone.told.look_at(OUT, &|plan| phone.asks(plan));
    assert_eq!(phone.plans.borrow().len(), planned);
    assert!(phone.folder.told().is_none());
}

#[test]
fn nothing_is_told_once_the_phone_leaves_the_account_during_a_look() {
    let leaves = |phone: &Phone| phone.folder.clear().unwrap();
    for during in ["stands", "says"] {
        let phone = Phone::with("not-sent-leaves", &[message(M1, json!({}))]);
        let planned = phone.plans.borrow().len();
        let of = match during {
            "stands" => &phone.in_stands,
            _ => &phone.in_says,
        };
        of.replace(Some(Box::new(leaves)));
        assert!(phone.look(OUT).is_empty(), "{during}");
        assert_eq!(phone.plans.borrow().len(), planned, "{during}");
        assert!(phone.folder.told().is_none(), "{during}");
    }
}

#[test]
fn the_next_account_has_the_system_asked_anew_and_the_last_reads_none_of_it() {
    let mut phone = Phone::with("not-sent-next", &[message(M1, json!({}))]);
    let planned = phone.plans.borrow().len();
    phone.folder.clear().unwrap();
    let next = Told::of(Arc::clone(&phone.folder), phone.folder.life());
    let left = std::mem::replace(&mut phone.told, next);
    phone.save(&[message(M1, json!({}))]);
    assert_eq!(phone.plans.borrow().len(), planned + 1);
    assert_eq!(phone.look(OUT), [WAITED]);
    assert!(phone.told.told(&id(M1)) && !left.told(&id(M1)));
}
