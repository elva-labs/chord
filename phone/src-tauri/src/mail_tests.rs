//! The messages a paired phone leaves in the link's fake account service.

use std::collections::BTreeSet;

use chord_link::account_crypto::wire::{MessageState, MessagesState, RefusalReason};
use chord_link::account_keys::new_key;
use chord_link::account_mail::Letters;
use serde_json::{json, Value};

use super::*;
use crate::mail::{clear, Ask, Mail};

const M1: &str = "11111111-1111-4111-8111-111111111111";
const M2: &str = "22222222-2222-4222-8222-222222222222";
/// The phone's time, in milliseconds.
const NOW: u64 = 1_000_000_000;

/// A paired phone whose account takes messages, and which knows that the
/// desktop collects them.
struct Writer {
    desk: Desk,
    phone: Phone,
    mail: Mail,
    account: u64,
}

fn allowed() -> Value {
    json!({
        "request": "p1", "run": "int-1", "instance": "i-1", "asked": "m-1", "choice": "allow",
    })
}

impl Writer {
    fn new() -> Self {
        let writer = Self::without_a_mailbox();
        writer.desk.server.state().mailbox.state = Some(MessagesState::On);
        writer.learns();
        writer
    }

    fn without_a_mailbox() -> Self {
        let (desk, phone) = paired();
        let mail = Mail::default();
        mail.open(phone.home.path(), NOW);
        let account = phone.pairing.seen().account.unwrap();
        Writer {
            desk,
            phone,
            mail,
            account,
        }
    }

    fn learns(&self) {
        let client = self.phone.account(&self.desk).client;
        let collect = BTreeSet::from([id(2)]);
        self.mail.learn(
            &client,
            self.mail.life(),
            collect.clone(),
            collect,
            NOW / 1000,
        );
    }

    fn ask(&self, ask: Value) -> Value {
        let ask: Ask = serde_json::from_value(ask).unwrap();
        self.mail
            .answer(&self.phone.pairing, self.account, ask, NOW)
            .unwrap()
    }

    fn seals(&self, message: &str, text: &str) -> Value {
        self.seals_at(message, text, NOW - 5_000)
    }

    fn seals_at(&self, message: &str, text: &str, written: u64) -> Value {
        self.seals_after(message, text, written, None)
    }

    fn seals_after(&self, message: &str, text: &str, written: u64, after: Option<&str>) -> Value {
        self.ask(json!({
            "ask": "seal", "machine": id(2).to_string(), "token": "t-1", "message": message,
            "text": text, "written": written, "at": "2026-12-23T10:00:00+01:00",
            "after": after,
        }))
    }

    /// Seals an answer that allows the request `p1`.
    fn seals_answer(&self, message: &str, text: &str, written: u64) -> Value {
        self.ask(json!({
            "ask": "seal", "machine": id(2).to_string(), "token": "t-1", "message": message,
            "text": text, "written": written, "at": "2026-12-23T10:00:00+01:00", "after": null,
            "answer": allowed(),
        }))
    }

    fn sends(&self, ask: &str, message: &str) -> Value {
        self.ask(json!({ "ask": ask, "message": message }))
    }

    /// The states of what the account holds.
    fn holds(&self) -> Vec<MessageState> {
        let state = self.desk.server.state();
        state.mailbox.held.values().map(|held| held.state).collect()
    }

    fn files(&self) -> usize {
        std::fs::read_dir(self.phone.home.path().join("mail")).map_or(0, |files| {
            files
                .filter(|file| file.as_ref().unwrap().file_name().len() == 32)
                .count()
        })
    }
}

#[test]
fn a_message_is_sealed_once_and_left_in_the_account_with_the_same_bytes() {
    let writer = Writer::new();
    let signed = writer.seals(M1, "Open a private PR");
    assert_eq!(
        signed["from"],
        json!(writer.desk.phone_device().unwrap().to_string())
    );
    assert!(signed["written"].is_u64());
    let folder = writer.phone.home.path().join("mail");
    for file in std::fs::read_dir(&folder).unwrap() {
        let kept = std::fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!kept.contains("private"));
    }
    // The app was closed and the words are asked for again.
    let mail = Mail::default();
    mail.open(writer.phone.home.path(), NOW);
    let writer = Writer { mail, ..writer };
    assert_eq!(writer.seals(M1, "Open a private PR"), signed);
    for _ in 0..2 {
        assert_eq!(writer.sends("deposit", M1), json!("waiting"));
    }
    assert_eq!(writer.holds(), [MessageState::Waiting]);
    // Three days after it was written, in milliseconds.
    let expires = (signed["written"].as_u64().unwrap() + 3 * 24 * 60 * 60) * 1000;
    assert_eq!(
        writer.ask(json!({ "ask": "stands", "messages": [M1, M2] })),
        json!({ M1: { "state": "waiting", "sessionGone": false, "expires": expires } })
    );
}

#[test]
fn nothing_is_left_where_no_mailbox_is_on_or_the_computer_does_not_collect() {
    let writer = Writer::without_a_mailbox();
    assert_eq!(writer.seals(M1, "words"), Value::Null);
    writer.learns();
    assert_eq!(writer.seals(M1, "words"), Value::Null);

    let writer = Writer::new();
    let client = writer.phone.account(&writer.desk).client;
    let none = BTreeSet::new();
    let life = writer.mail.life();
    writer
        .mail
        .learn(&client, life, none.clone(), none, NOW / 1000);
    assert_eq!(writer.seals(M1, "words"), Value::Null);
    assert_eq!(writer.files(), 0);
}

#[test]
fn the_page_is_told_whether_a_message_would_be_left_also_while_locked() {
    let writer = Writer::without_a_mailbox();
    let leaves =
        |writer: &Writer, machine: &str| writer.ask(json!({ "ask": "leaves", "machine": machine }));
    writer.learns();
    assert_eq!(leaves(&writer, &id(2).to_string()), json!(false));
    let writer = Writer::new();
    assert_eq!(leaves(&writer, &id(2).to_string()), json!(true));
    assert_eq!(leaves(&writer, &id(3).to_string()), json!(false));
    assert_eq!(leaves(&writer, "studio"), json!(false));
    let ask: Ask = serde_json::from_value(json!({ "ask": "leaves", "machine": "x" })).unwrap();
    assert!(ask.while_locked());
}

#[test]
fn a_mailbox_turned_off_since_takes_none_and_is_not_tried_again() {
    let writer = Writer::new();
    assert!(writer.seals(M1, "words").is_object());
    writer.desk.server.state().mailbox.state = None;
    assert_eq!(writer.sends("deposit", M1), json!("unfit"));
    assert_eq!(writer.seals(M2, "words"), Value::Null);
}

#[test]
fn an_account_that_cannot_now_is_told_apart_from_no_connection() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    writer.desk.server.state().mailbox.full = 1;
    assert_eq!(writer.sends("deposit", M1), json!("busy"));
    writer.desk.server.state().offline = true;
    assert_eq!(writer.sends("deposit", M1), json!("offline"));
    writer.desk.server.state().offline = false;
    assert_eq!(writer.sends("deposit", M1), json!("waiting"));
}

#[test]
fn a_take_back_wins_over_a_message_the_computer_did_not_take_and_over_a_late_deposit() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    writer.sends("deposit", M1);
    assert_eq!(writer.sends("takeBack", M1), json!("taken-back"));
    writer.seals(M2, "words");
    assert_eq!(writer.sends("takeBack", M2), json!("taken-back"));
    assert_eq!(writer.sends("deposit", M2), json!("taken-back"));
}

#[test]
fn a_message_to_a_computer_that_left_the_account_says_so() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    writer.desk.remove(&id(2));
    assert_eq!(writer.sends("deposit", M1), json!("computer-gone"));

    // Asked back, one the account had may have been collected before.
    let writer = Writer::new();
    writer.seals(M1, "words");
    writer.sends("deposit", M1);
    writer.desk.remove(&id(2));
    assert_eq!(writer.sends("takeBack", M1), json!("computer-gone-unsure"));
}

#[test]
fn the_page_is_told_which_messages_the_disk_has_any_trace_of() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    let sealed = |writer: &Writer| writer.ask(json!({ "ask": "sealed", "messages": [M1, M2] }));
    assert_eq!(sealed(&writer), json!([M1]));
    // Its file alone is gone, or does not read.
    let file = writer.phone.home.path().join("mail");
    let file = file.join(M1.replace('-', ""));
    std::fs::write(&file, "no message").unwrap();
    assert_eq!(writer.sends("takeBack", M1), json!("unfit"));
    assert_eq!(sealed(&writer), json!([M1]));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(sealed(&writer), json!([M1]));
    writer.ask(json!({ "ask": "forget", "messages": [M1] }));
    assert_eq!(sealed(&writer), json!([]));
    writer.mail.close();
    assert_eq!(sealed(&writer), Value::Null);
}

#[test]
fn files_go_with_their_messages_and_with_the_account() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    writer.seals(M2, "words");
    writer.ask(json!({ "ask": "forget", "messages": [M1] }));
    assert_eq!(writer.files(), 1);
    assert_eq!(writer.sends("deposit", M1), json!("unfit"));
    // One the page still knows stays, whatever else it says of it.
    writer.ask(json!({ "ask": "orphans", "messages": [M2], "gone": [M2] }));
    assert_eq!(writer.files(), 1);
    writer.ask(json!({ "ask": "orphans", "messages": [], "gone": [M2] }));
    assert_eq!(writer.files(), 0);

    writer.seals(M1, "words");
    writer.mail.close();
    clear(writer.phone.home.path()).unwrap();
    assert!(!writer.phone.home.path().join("mail").exists());
    assert_eq!(writer.seals(M1, "words"), Value::Null);
    writer.learns();
    assert!(!writer.phone.home.path().join("mail").exists());
}

#[test]
fn a_sealed_message_the_page_does_not_know_is_answered_with_its_words() {
    let writer = Writer::new();
    let phone = writer.desk.phone_device().unwrap().to_string();
    writer.seals_at(M1, "The second", NOW - 5_000);
    writer.seals_at(M2, "The first", NOW - 9_000);
    let told = |message: &str, text: &str, written: u64| {
        json!({
            "machine": id(2).to_string(), "token": "t-1", "message": message,
            "text": text, "from": phone, "written": written / 1000, "was": null,
            "answer": null, "images": [], "missingImages": false,
        })
    };
    let first = told(M2, "The first", NOW - 9_000);
    let second = told(M1, "The second", NOW - 5_000);
    let orphans = |messages: &[&str], gone: &[&str]| {
        writer.ask(json!({ "ask": "orphans", "messages": messages, "gone": gone }))
    };
    assert_eq!(orphans(&[], &[]), json!([first, second]));
    assert_eq!(orphans(&[M2], &[]), json!([second]));
    assert_eq!(writer.files(), 2);
    assert_eq!(orphans(&[], &[M2]), json!([second]));
    assert_eq!(writer.files(), 1);
    // It is left in the account with the bytes it was sealed in.
    assert_eq!(writer.sends("deposit", M1), json!("waiting"));

    let ask = json!({ "ask": "orphans", "messages": [], "gone": [] });
    let ask: Ask = serde_json::from_value(ask).unwrap();
    assert!(!ask.while_locked());
}

#[test]
fn a_sealed_message_too_old_to_be_sent_is_kept_for_a_month_and_no_longer() {
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let writer = Writer::new();
    writer.seals(M1, "words");
    writer.seals(M2, "words the page knows");
    let orphans = |now: u64| {
        let ask = json!({ "ask": "orphans", "messages": [M2], "gone": [] });
        let ask = serde_json::from_value(ask).unwrap();
        let answer = writer
            .mail
            .answer(&writer.phone.pairing, writer.account, ask, now);
        answer.unwrap().as_array().unwrap().len()
    };
    assert_eq!(orphans(NOW + 34 * DAY), 1);
    assert_eq!(writer.files(), 2);
    assert_eq!(orphans(NOW + 36 * DAY), 0);
    assert_eq!(writer.files(), 0);
}

#[cfg(unix)]
#[test]
fn a_sealed_message_that_cannot_be_read_now_is_kept_and_found_later() {
    use std::os::unix::fs::PermissionsExt;
    let writer = Writer::new();
    writer.seals(M1, "words");
    let file = writer
        .phone
        .home
        .path()
        .join("mail")
        .join(M1.replace('-', ""));
    let readable = |mode| {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    readable(0o000);
    if std::fs::read(&file).is_ok() {
        // The system refuses this user nothing.
        return;
    }
    let orphans = || writer.ask(json!({ "ask": "orphans", "messages": [], "gone": [] }));
    assert_eq!(orphans(), json!([]));
    assert_eq!(writer.files(), 1);
    // Nor is it said to be one the account can't have.
    assert_eq!(writer.sends("deposit", M1), json!("busy"));
    readable(0o600);
    assert_eq!(orphans()[0]["text"], json!("words"));
    assert_eq!(writer.sends("deposit", M1), json!("waiting"));
}

#[test]
fn a_sealed_message_that_does_not_read_as_one_is_not_deleted() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    let file = writer
        .phone
        .home
        .path()
        .join("mail")
        .join(M1.replace('-', ""));
    std::fs::write(&file, "{").unwrap();
    let ask = json!({ "ask": "orphans", "messages": [], "gone": [] });
    assert_eq!(writer.ask(ask), json!([]));
    assert_eq!(writer.files(), 1);
}

#[test]
fn another_account_answers_nothing_of_this_ones() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    let ask = serde_json::from_value(json!({ "ask": "deposit", "message": M1 })).unwrap();
    let answer = writer
        .mail
        .answer(&writer.phone.pairing, writer.account + 1, ask, NOW);
    assert!(answer.is_err());
    assert!(writer.holds().is_empty());
}

/// Lists the computer `n` in the account, as one that collects messages or
/// not.
fn lists(writer: &Writer, n: u8, collects: bool) {
    let mut computer = writer.desk.world.device(n, "Juniper");
    computer.collects_messages = collects;
    writer
        .desk
        .server
        .state()
        .devices
        .insert(computer.id, computer);
}

#[test]
fn a_message_refused_since_its_session_moved_says_where_to() {
    let writer = Writer::new();
    for message in [M1, M2] {
        writer.seals(message, "words");
        writer.sends("deposit", message);
    }
    let letters = Letters::open(&writer.desk.world.client).unwrap();
    let ids: Vec<Id> = {
        let state = writer.desk.server.state();
        state.mailbox.held.keys().copied().collect()
    };
    assert_eq!(ids.len(), 2);
    for (message, to) in ids.iter().zip([Some(id(5)), None]) {
        let refused = letters.refuse(message, RefusalReason::SessionMoved, to);
        assert_eq!(refused, Ok(MessageState::Refused));
    }
    assert_eq!(
        writer.ask(json!({ "ask": "stands", "messages": [M1, M2] })),
        json!({
            M1: { "state": "refused", "sessionGone": false, "moved": { "to": id(5).to_string() } },
            M2: { "state": "refused", "sessionGone": false, "moved": { "to": null } },
        })
    );
}

#[test]
fn a_refusal_whose_reason_can_not_be_read_yet_leaves_the_message_as_it_is() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    writer.sends("deposit", M1);
    let desk = &writer.desk.world.client;
    let plan = new_key::plan(desk).unwrap();
    new_key::make(desk, &plan, &[], 2_000).unwrap();
    let letters = Letters::open(&writer.desk.world.client).unwrap();
    let message = *writer
        .desk
        .server
        .state()
        .mailbox
        .held
        .keys()
        .next()
        .unwrap();
    let moved = letters.refuse(&message, RefusalReason::SessionMoved, Some(id(5)));
    assert_eq!(moved, Ok(MessageState::Refused));
    let stands = || writer.ask(json!({ "ask": "stands", "messages": [M1] }));
    writer
        .desk
        .server
        .state()
        .unreachable
        .insert("account/keys".into());
    assert_eq!(
        stands(),
        json!({ M1: { "state": "busy", "sessionGone": false } })
    );
    writer
        .desk
        .server
        .state()
        .unreachable
        .remove("account/keys");
    assert_eq!(stands()[M1]["moved"]["to"], json!(id(5).to_string()));
}

#[test]
fn a_message_goes_on_only_to_a_computer_of_the_account_that_collects() {
    let writer = Writer::new();
    let onward = |to: &str| writer.ask(json!({ "ask": "onward", "machine": to }));
    let there = id(5).to_string();
    assert_eq!(onward("juniper"), json!("gone"));
    assert_eq!(onward(&there), json!("gone"));
    lists(&writer, 5, false);
    assert_eq!(onward(&there), json!("collects-none"));
    lists(&writer, 5, true);
    writer.desk.server.state().offline = true;
    assert_eq!(onward(&there), json!("later"));
    writer.desk.server.state().offline = false;
    let leaves = json!({ "ask": "leaves", "machine": there });
    assert_eq!(writer.ask(leaves.clone()), json!(false));
    assert_eq!(onward(&there), json!("collects"));
    // A message to it is left in the account from now on.
    assert_eq!(writer.ask(leaves.clone()), json!(true));

    // It left the account.
    let left = writer.desk.server.state().devices.remove(&id(5)).unwrap();
    assert_eq!(onward(&there), json!("gone"));
    assert_eq!(writer.ask(leaves), json!(false));
    writer.desk.server.state().devices.insert(id(5), left);

    // The account lists it under a certificate that is another's.
    let other = writer.desk.world.device(6, "Another").certificate;
    (writer.desk.server.state().devices)
        .get_mut(&id(5))
        .unwrap()
        .certificate = other;
    assert_eq!(onward(&there), json!("later"));
    let ask: Ask = serde_json::from_value(json!({ "ask": "onward", "machine": "x" })).unwrap();
    assert!(!ask.while_locked());
}

#[test]
fn words_sent_on_are_never_found_as_the_message_they_were_in() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    let kept = writer
        .phone
        .home
        .path()
        .join("mail")
        .join(M1.replace('-', ""));
    let before = std::fs::read(&kept).unwrap();
    lists(&writer, 5, true);
    let there = id(5).to_string();
    writer.ask(json!({ "ask": "onward", "machine": there }));
    let seals = || {
        writer.ask(json!({
            "ask": "seal", "machine": there, "token": "t-1", "message": M2, "text": "words",
            "written": NOW - 5_000, "at": "2026-12-23T10:00:00+01:00", "after": null, "was": M1,
        }))
    };
    let signed = seals();
    assert!(signed.is_object());
    assert_eq!(writer.files(), 1);
    assert_eq!(seals(), signed);

    // The app ended before the first one was deleted.
    std::fs::write(&kept, before).unwrap();
    let found = writer.ask(json!({ "ask": "orphans", "messages": [], "gone": [] }));
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["message"], M2);
    assert_eq!(found[0]["was"], M1);
    assert_eq!(found[0]["machine"], there);
    assert_eq!(writer.files(), 1);
    assert_eq!(writer.sends("deposit", M2), json!("waiting"));
}

#[path = "handover_tests.rs"]
mod handover_tests;

#[test]
fn an_answer_is_left_as_one_and_found_as_one_and_never_as_words() {
    let writer = Writer::new();
    let sealed = writer.seals_answer(M1, "", NOW - 5_000);
    assert!(sealed["written"].is_u64(), "{sealed}");
    assert_eq!(writer.sends("deposit", M1), json!("waiting"));
    let letters = Letters::open(&writer.desk.world.client).unwrap();
    let mut mail = vec![];
    letters.read(|one| mail.push(one)).unwrap();
    let [chord_link::account_mail::Mail::Reply(reply)] = mail.as_slice() else {
        panic!("{mail:?}");
    };
    assert_eq!(serde_json::to_value(&reply.answer).unwrap(), allowed());

    let found = writer.ask(json!({ "ask": "orphans", "messages": [], "gone": [] }));
    assert_eq!(found[0]["answer"], allowed());
    assert_eq!(found[0]["text"], json!(""));
    // One that carries words is neither.
    assert_eq!(
        writer.seals_answer(M2, "run this", NOW - 5_000),
        Value::Null
    );
}

#[test]
fn an_answer_whose_request_was_over_says_so() {
    let writer = Writer::new();
    writer.seals_answer(M1, "", NOW - 5_000);
    writer.sends("deposit", M1);
    let letters = Letters::open(&writer.desk.world.client).unwrap();
    let message = {
        let state = writer.desk.server.state();
        *state.mailbox.held.keys().next().unwrap()
    };
    letters
        .refuse(&message, RefusalReason::RequestOver, None)
        .unwrap();
    assert_eq!(
        writer.ask(json!({ "ask": "stands", "messages": [M1] })),
        json!({ M1: { "state": "refused", "sessionGone": false, "requestOver": true } })
    );
}

type Plans = std::sync::Arc<std::sync::Mutex<Vec<crate::not_sent::Plan>>>;

impl Writer {
    /// Has the system note what it is asked.
    fn plans(&self) -> Plans {
        let plans = Plans::default();
        let to = plans.clone();
        (self.mail).tell_by(Box::new(move |plan| {
            to.lock().unwrap().push(plan.clone());
            true
        }));
        plans
    }

    /// The page saves these words.
    fn saves(&self, unsent: &Value) {
        let of = json!({ "machine": id(2).to_string(), "token": "t-1", "unsent": unsent });
        let words = json!({ "version": 1, "boxes": [of] });
        let saved = self
            .mail
            .saves(|| Ok::<_, ()>(words), |words| Some(words.clone()));
        saved.unwrap();
    }

    /// The messages shown by a look at `now` with no network.
    fn looks_away(&self, unsent: &Value, now: u64) -> Vec<Id> {
        let folder = crate::mail::folder(self.phone.home.path());
        let of = json!({ "machine": id(2).to_string(), "token": "t-1", "unsent": unsent });
        let away = Away {
            now,
            words: json!({ "version": 1, "boxes": [of] }),
            shown: Default::default(),
        };
        let life = folder.life();
        crate::not_sent::Told::of(folder, life).look(&away);
        away.shown.into_inner()
    }
}

/// A phone without a network, whose user is elsewhere.
struct Away {
    now: u64,
    words: Value,
    shown: std::cell::RefCell<Vec<Id>>,
}

impl crate::not_sent::World for Away {
    fn now(&self) -> u64 {
        self.now
    }

    fn words(&self) -> Result<Option<Value>, crate::not_sent::Unread> {
        Ok(Some(self.words.clone()))
    }

    fn stands(
        &self,
        _: &[Id],
    ) -> Result<Vec<chord_link::account_mail::Stand>, chord_link::account_api::Error> {
        let cause = chord_link::account_signin::http::Cause::not_connected("away");
        Err(chord_link::account_api::Error::Unreachable(cause))
    }

    fn onward(&self, _: &crate::mail::Further) -> crate::mail::Onward {
        crate::mail::Onward::Later
    }

    fn in_front(&self, _: &str, _: &str) -> bool {
        false
    }

    fn says(&self, tells: &[crate::not_sent::Tell]) -> Vec<crate::not_sent::Says> {
        let says = |_: &_| crate::not_sent::Says::This(json!({}));
        tells.iter().map(says).collect()
    }

    fn show(&self, id: &Id, _: &Value, _: u64, _: bool) -> bool {
        self.shown.borrow_mut().push(*id);
        true
    }

    fn asks(&self, _: &crate::not_sent::Plan) -> bool {
        true
    }
}

#[test]
fn the_system_is_asked_to_look_only_as_the_time_changes_or_a_notice_is_to_go() {
    let writer = Writer::new();
    let plans = writer.plans();
    let waits = json!([{ "id": M1, "state": "waiting", "at": NOW, "doubtful": false }]);
    writer.saves(&waits);
    writer.saves(&waits);
    assert_eq!(plans.lock().unwrap().len(), 1);
    let next = plans.lock().unwrap()[0].times.unwrap().next.unwrap();
    assert_eq!(writer.looks_away(&waits, next).len(), 1);
    writer.ask(json!({ "ask": "seen", "messages": [M1] }));
    let last = plans.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last.times.unwrap(), Default::default());
    assert_eq!(last.withdraw.len(), 1);
    writer.saves(&waits);
    assert_eq!(plans.lock().unwrap().len(), 2);
}

#[test]
fn a_message_that_never_left_the_phone_is_told_without_a_network() {
    let writer = Writer::new();
    writer.plans();
    writer.seals(M1, "words");
    // The page writes down that it is tried before the request is made.
    let mail = json!({ "reached": "phone", "tried": true });
    let waits = json!([{ "id": M1, "state": "waiting", "at": NOW, "mail": mail }]);
    writer.saves(&waits);
    let later = NOW + 80 * 60 * 60 * 1000;
    assert_eq!(writer.looks_away(&waits, later).len(), 1);

    let writer = Writer::new();
    writer.plans();
    writer.seals(M1, "words");
    writer.sends("deposit", M1);
    writer.saves(&waits);
    assert!(writer.looks_away(&waits, later).is_empty());
}

#[test]
fn a_message_goes_on_only_so_often_and_with_all_its_images() {
    let writer = Writer::new();
    lists(&writer, 5, true);
    let onward = |more: Value| {
        let mut ask = json!({ "ask": "onward", "machine": id(5).to_string() });
        for (key, value) in more.as_object().unwrap() {
            ask[key] = value.clone();
        }
        writer.ask(ask)
    };
    assert_eq!(onward(json!({ "hops": 4 })), json!("collects"));
    assert_eq!(onward(json!({ "hops": 5 })), json!("collects-none"));
    let missing = json!({ "images": true, "missing": true });
    assert_eq!(onward(missing), json!("collects-none"));
}
