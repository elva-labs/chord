//! The hand-over of sealed messages, by the page and by the system's work,
//! each ended at every step a process may end at.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chord_link::account_api::Api;
use chord_link::account_crypto::wire::Id;
use chord_link::account_mail;
use parking_lot::{Condvar, Mutex};

use super::*;
use crate::handover::{ends, Folder, Stood};
use crate::mail::folder;

/// The UUID of the message `n`, and the id the account knows it by.
fn named(n: usize) -> (String, Id) {
    let mut bytes = [0x11; 16];
    bytes[14..].copy_from_slice(&(n as u16).to_be_bytes());
    (
        format!("11111111-1111-1111-1111-11111111{n:04x}"),
        Id::from(bytes),
    )
}

/// The system's work, which has no sign-in.
struct Work {
    folder: Arc<Folder>,
    api: Api,
}

impl Work {
    fn of(writer: &Writer) -> Self {
        let api = Api::without_sign_in(BASE, writer.desk.world.fake.clone()).unwrap();
        Work {
            folder: folder(writer.phone.home.path()),
            api: api.asking_once(),
        }
    }

    fn runs(&self) -> bool {
        let until = Instant::now() + Duration::from_secs(60);
        self.folder.hand_over(&self.api, NOW, until, || false)
    }
}

impl Writer {
    fn state_of(&self, id: &Id) -> Option<MessageState> {
        let state = self.desk.server.state();
        state.mailbox.held.get(id).map(|held| held.state)
    }

    /// The paths of the messages' requests, in order.
    fn asked(&self) -> Vec<String> {
        let sent = self.desk.world.fake.sent();
        sent.iter()
            .map(|sent| sent.path().to_string())
            .filter(|path| path.contains("/messages"))
            .collect()
    }

    /// Seals a message without a step of it counted.
    fn seals_whole(&self, message: &str) {
        ends::without(|| self.seals(message, "words"));
    }

    fn said(&self, message: &str) -> Value {
        self.ask(json!({ "ask": "said", "messages": [message] }))[message].take()
    }
}

/// Ends `what` at each of its steps in turn, for a message each time, and
/// has `after` look at what is left. Answers how many steps there were.
fn ended_at_each(what: impl Fn(&str, &Id), after: impl Fn(&str, &Id, bool)) -> usize {
    for step in 0..100 {
        let (message, id) = named(step);
        let whole = ends::at(step, || what(&message, &id));
        after(&message, &id, whole);
        if whole {
            return step;
        }
    }
    panic!("it never got to its end");
}

#[test]
fn a_message_sealed_as_the_app_ends_is_whole_or_not_there() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    let steps = ended_at_each(
        |message, _| {
            writer.seals(message, "words");
        },
        |message, id, _| {
            let there = work.folder.read(id).unwrap().is_some();
            assert_eq!(there, work.folder.sealed().contains(id));
            assert!(!work.runs());
            assert_eq!(
                writer.state_of(id),
                there.then_some(MessageState::Waiting),
                "{message}"
            );
            // The page asks for the same words again as it opens.
            assert!(writer.seals(message, "words").is_object());
            assert_eq!(writer.sends("deposit", message), json!("waiting"));
        },
    );
    assert!(steps >= 3, "{steps}");
}

#[test]
fn work_that_ends_at_any_step_leaves_the_message_to_the_next() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    let steps = ended_at_each(
        |message, _| {
            writer.seals_whole(message);
            work.runs();
        },
        |message, id, whole| {
            // What was asked and not heard is asked again.
            assert!(!whole || !work.folder.waits(NOW));
            assert!(!work.runs());
            assert!(!work.folder.waits(NOW));
            assert_eq!(writer.state_of(id), Some(MessageState::Waiting));
            assert_eq!(writer.said(message), json!("waiting"));
        },
    );
    assert!(steps >= 8, "{steps}");
}

#[test]
fn a_take_back_that_ends_at_any_step_is_finished_or_never_began() {
    for tried in [false, true] {
        let writer = Writer::new();
        let work = Work::of(&writer);
        let steps = ended_at_each(
            |message, _| {
                writer.seals_whole(message);
                if tried {
                    ends::without(|| writer.sends("deposit", message));
                }
                writer.sends("takeBack", message);
            },
            |message, id, _| {
                let before = writer.said(message);
                assert!(!work.runs());
                let state = writer.state_of(id);
                match writer.said(message) == json!("taken-back") {
                    // One that never left the phone is unknown there.
                    true => assert!(matches!(state, None | Some(MessageState::TakenBack))),
                    false => {
                        assert_ne!(before, json!("taken-back"));
                        assert_eq!(state, Some(MessageState::Waiting));
                    }
                }
                // The page, which kept that it is taken back, asks on.
                assert_eq!(writer.sends("takeBack", message), json!("taken-back"));
                assert_ne!(writer.state_of(id), Some(MessageState::Waiting));
                assert_eq!(writer.sends("deposit", message), json!("taken-back"));
                assert!(!work.runs());
            },
        );
        assert!(steps >= if tried { 5 } else { 3 }, "{steps}");
    }
}

#[test]
fn a_message_half_forgotten_never_seems_not_to_have_left() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    ended_at_each(
        |message, _| {
            ends::without(|| {
                writer.seals(message, "words");
                writer.sends("deposit", message)
            });
            writer.ask(json!({ "ask": "forget", "messages": [message] }));
        },
        |message, id, _| {
            if work.folder.read(id).unwrap().is_some() {
                assert_eq!(writer.sends("takeBack", message), json!("taken-back"));
                assert_eq!(writer.state_of(id), Some(MessageState::TakenBack));
            }
            writer.ask(json!({ "ask": "forget", "messages": [message] }));
            assert_eq!(work.folder.read(id).unwrap(), None);
        },
    );
    assert!(marks(&writer).len() <= 1);
    writer.mail.open(writer.phone.home.path(), NOW);
    assert_eq!(marks(&writer), Vec::<PathBuf>::new());
}

/// The marks on the disk.
fn marks(writer: &Writer) -> Vec<PathBuf> {
    let files = std::fs::read_dir(writer.phone.home.path().join("mail")).unwrap();
    files
        .map(|file| file.unwrap().path())
        .filter(|file| file.extension().is_some_and(|end| end == "mark"))
        .collect()
}

#[test]
fn a_message_is_never_on_the_disk_without_its_mark() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    let steps = ended_at_each(
        |message, _| {
            writer.seals(message, "words");
        },
        |_, id, _| {
            let marked = |id: &Id| {
                let name = crate::handover::name(id) + ".mark";
                marks(&writer).iter().any(|mark| mark.ends_with(&name))
            };
            assert!(marked(id) || work.folder.read(id).unwrap().is_none());
            // A mark alone goes as the app opens, and the others stay.
            writer.mail.open(writer.phone.home.path(), NOW);
            assert_eq!(marked(id), work.folder.read(id).unwrap().is_some());
        },
    );
    assert!(steps >= 6, "{steps}");
}

#[test]
fn the_work_sends_what_is_on_the_disk_and_no_sign_in() {
    let writer = Writer::new();
    writer.seals(M1, "words");
    let work = Work::of(&writer);
    let before = writer.desk.world.fake.sent().len();
    assert!(!work.runs());
    let sent = writer.desk.world.fake.sent();
    let [sent] = &sent[before..] else {
        panic!("{sent:?}");
    };
    assert_eq!(sent.header("authorization"), None);
    let id = work.folder.sealed()[0];
    let ready = work.folder.read(&id).unwrap().unwrap();
    assert_eq!(sent.json(), serde_json::to_value(&ready.deposit).unwrap());
}

#[test]
fn messages_wait_for_the_internet_and_go_in_the_order_written() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    let (first, first_id) = named(9);
    let (second, second_id) = named(3);
    writer.seals_at(&first, "one", NOW - 9_000);
    writer.seals_at(&second, "two", NOW - 5_000);
    writer.desk.server.state().unreachable = ["messages".to_string()].into();
    // Without a connection the rest is not tried either.
    let before = writer.asked().len();
    assert!(work.runs());
    assert_eq!(writer.asked().len(), before + 1);
    assert_eq!(writer.said(&first), Value::Null);

    writer.desk.server.state().unreachable.clear();
    writer.desk.server.state().mailbox.full = 1;
    // One the account does not take for now is waited for.
    assert!(work.runs());
    assert_eq!(writer.state_of(&first_id), None);
    assert_eq!(writer.state_of(&second_id), None);
    assert!(!work.runs());
    assert_eq!(writer.state_of(&first_id), Some(MessageState::Waiting));
    assert_eq!(writer.state_of(&second_id), Some(MessageState::Waiting));
}

#[test]
fn an_answer_goes_before_the_messages_and_waits_for_none_of_them() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    let (first, first_id) = named(1);
    let (second, second_id) = named(2);
    let (answer, answer_id) = named(3);
    writer.seals_at(&first, "one", NOW - 9_000);
    writer.seals_after(&second, "two", NOW - 7_000, Some(&first));
    writer.seals_answer(&answer, "", NOW - 5_000);
    // Of the first tried the account takes nothing for now, which is the
    // answer, and it holds up nothing.
    writer.desk.server.state().mailbox.full = 1;
    assert!(work.runs());
    assert_eq!(writer.state_of(&answer_id), None);
    assert_eq!(writer.state_of(&first_id), Some(MessageState::Waiting));
    assert_eq!(writer.state_of(&second_id), Some(MessageState::Waiting));
    assert!(!work.runs());
    assert_eq!(writer.state_of(&answer_id), Some(MessageState::Waiting));
}

#[test]
fn work_that_is_stopped_or_out_of_time_asks_nothing_more() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    let before = writer.asked().len();
    let later = Instant::now() + Duration::from_secs(60);
    assert!(work.folder.hand_over(&work.api, NOW, later, || true));
    let now = Instant::now();
    assert!(work.folder.hand_over(&work.api, NOW, now, || false));
    assert_eq!(writer.asked().len(), before);
}

#[test]
fn a_message_that_ended_is_tried_no_more() {
    // Its computer left the account.
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    writer.desk.remove(&id(2));
    assert!(!work.runs());
    assert_eq!(writer.said(M1), json!("computer-gone"));

    // The account had it, so the computer may have collected it before.
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    assert!(!work.runs());
    writer.desk.remove(&id(2));
    writer.desk.server.state().mailbox.held.clear();
    assert_eq!(writer.sends("deposit", M1), json!("computer-gone-unsure"));
    assert_eq!(writer.said(M1), json!("computer-gone-unsure"));
    assert!(!work.folder.waits(NOW));

    // The phone left it.
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    let phone = writer.desk.phone_device().unwrap();
    writer.desk.remove(&phone);
    assert!(!work.runs());
    assert_eq!(writer.state_of(&work.folder.sealed()[0]), None);

    // The mailbox was turned off, and one behind it goes only directly.
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    writer.desk.server.state().mailbox.state = None;
    assert!(!work.runs());
    assert_eq!(writer.said(M1), json!("unfit"));

    // No computer takes it any more.
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    let before = writer.asked().len();
    let old = NOW + 3 * 24 * 60 * 60 * 1000;
    assert!(work.folder.waits(old - 60_000));
    let until = Instant::now() + Duration::from_secs(60);
    assert!(!work.folder.hand_over(&work.api, old, until, || false));
    assert_eq!(writer.asked().len(), before);

    // It was signed out here, and its files are gone.
    writer.mail.close();
    clear(writer.phone.home.path()).unwrap();
    assert!(!work.runs());
    assert_eq!(writer.asked().len(), before);
    assert!(!writer.phone.home.path().join("mail").exists());
}

#[test]
fn a_phone_whose_clock_is_ahead_gives_a_message_no_less_time() {
    const AHEAD: u64 = 20 * 60 * 60;
    let mut writer = Writer::new();
    let now = |seconds: u64| writer.desk.server.state().now = seconds;
    let time = NOW / 1000;
    now(time + AHEAD);
    let account = writer.phone.account(&writer.desk);
    now(time);
    // The account says so as it refuses the time of a request.
    account_mail::stands(&account.client, &[]).unwrap();
    account
        .client
        .account_snapshot()
        .unwrap()
        .1
        .account()
        .unwrap();
    assert_eq!(account.client.clock_correction(), -(AHEAD as i64));
    let online = Network::Online {
        metered: false,
        identity: 0,
    };
    let before = writer.account;
    writer
        .phone
        .pairing
        .start(Some(account), PHONE_NAME.into(), online);
    writer.phone.paired();
    writer.account = writer.phone.pairing.seen().account.unwrap();
    assert_ne!(writer.account, before);

    let phone = NOW + AHEAD * 1000;
    let ask = json!({
        "ask": "seal", "machine": id(2).to_string(), "token": "t-1", "message": M1,
        "text": "words", "written": phone, "at": "2026-12-23T10:00:00+01:00", "after": null,
    });
    let ask = serde_json::from_value(ask).unwrap();
    let sealed = writer
        .mail
        .answer(&writer.phone.pairing, writer.account, ask, phone);
    assert_eq!(sealed.unwrap()["written"], json!(time));

    // The work knows only the phone's clock and what is on the disk.
    let work = Work::of(&writer);
    let out = phone + 3 * 24 * 60 * 60 * 1000;
    assert!(work.folder.waits(out - 60_000));
    assert!(!work.folder.waits(out));
}

#[test]
fn a_message_taken_back_before_any_work_ran_never_leaves_the_phone() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    writer.desk.server.state().offline = true;
    let before = writer.asked().len();
    assert_eq!(writer.sends("takeBack", M1), json!("taken-back"));
    assert!(!work.runs());
    assert_eq!(writer.sends("deposit", M1), json!("taken-back"));
    assert_eq!(writer.asked().len(), before);
}

#[test]
fn a_message_only_tried_without_a_connection_never_left_the_phone() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    writer.desk.server.state().unreachable = ["messages".to_string()].into();
    assert_eq!(writer.sends("deposit", M1), json!("offline"));
    assert!(work.runs());
    let before = writer.asked().len();
    assert_eq!(writer.sends("takeBack", M1), json!("taken-back"));
    assert_eq!(writer.asked().len(), before);

    // The answer to one that did leave was lost, and no later try without a
    // connection makes that untrue.
    writer.desk.server.state().unreachable.clear();
    writer.seals(M2, "words");
    writer.desk.server.state().lose = ["messages".to_string()].into();
    assert_eq!(writer.sends("deposit", M2), json!("offline"));
    writer.desk.server.state().unreachable = ["messages".to_string()].into();
    assert_eq!(writer.sends("deposit", M2), json!("offline"));
    writer.desk.server.state().offline = true;
    assert_eq!(writer.sends("takeBack", M2), json!("offline"));
}

#[test]
fn a_take_back_without_internet_is_finished_by_the_work() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    assert!(!work.runs());
    let id = work.folder.sealed()[0];
    let back = format!("messages/{id}/take-back");
    writer.desk.server.state().unreachable = [back.clone()].into();
    assert_eq!(writer.sends("takeBack", M1), json!("offline"));
    assert!(work.runs());
    writer.desk.server.state().unreachable.clear();
    assert!(!work.runs());
    assert_eq!(writer.asked().pop(), Some(format!("/v1/{back}")));
    assert_eq!(writer.said(M1), json!("taken-back"));
    assert_eq!(writer.state_of(&id), Some(MessageState::TakenBack));
}

/// Holds each deposit until it is let go.
#[derive(Default)]
struct Held {
    /// Whether one came, and whether it may go on.
    state: Mutex<(bool, bool)>,
    moved: Condvar,
}

impl Held {
    fn over(writer: &Writer) -> Arc<Held> {
        let held = Arc::new(Held::default());
        let gate = Arc::clone(&held);
        writer.desk.world.fake.before(move |sent| {
            if !sent.path().ends_with("/messages") {
                return;
            }
            let mut state = gate.state.lock();
            state.0 = true;
            gate.moved.notify_all();
            gate.moved.wait_while(&mut state, |(_, go)| !*go);
        });
        held
    }

    fn came(&self) {
        let mut state = self.state.lock();
        self.moved.wait_while(&mut state, |(came, _)| !*came);
    }

    fn goes(&self) {
        self.state.lock().1 = true;
        self.moved.notify_all();
    }
}

#[test]
fn a_take_back_while_the_work_leaves_the_message_wins() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    let held = Held::over(&writer);
    std::thread::scope(|scope| {
        let runs = scope.spawn(|| work.runs());
        held.came();
        assert_eq!(writer.sends("takeBack", M1), json!("taken-back"));
        held.goes();
        assert!(!runs.join().unwrap());
    });
    assert_eq!(writer.holds(), [MessageState::TakenBack]);
    assert_eq!(writer.said(M1), json!("taken-back"));
}

#[test]
fn the_page_and_the_work_leave_a_message_once() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    writer.seals(M1, "words");
    let before = writer.asked().len();
    let held = Held::over(&writer);
    std::thread::scope(|scope| {
        let runs = scope.spawn(|| work.runs());
        held.came();
        let page = scope.spawn(|| {
            work.folder
                .deposit(&work.folder.sealed()[0], &work.api, NOW)
        });
        held.goes();
        assert!(!runs.join().unwrap());
        assert_eq!(page.join().unwrap(), Stood::Waiting);
    });
    assert_eq!(writer.holds(), [MessageState::Waiting]);
    // The page asks once more only where it began after the work was done.
    assert!((1..=2).contains(&(writer.asked().len() - before)));
}

#[test]
fn a_message_whose_mark_does_not_read_whole_may_be_in_the_account() {
    let untried = r#"{"tried":false,"back":false,"told_back":false}"#;
    for broken in [None, Some("{"), Some("{}"), Some(untried)] {
        let writer = Writer::new();
        writer.seals(M1, "words");
        writer.sends("deposit", M1);
        let [mark] = &marks(&writer)[..] else {
            panic!("not one mark");
        };
        match broken {
            Some(broken) => std::fs::write(mark, broken).unwrap(),
            None => std::fs::remove_file(mark).unwrap(),
        }
        assert_eq!(writer.sends("takeBack", M1), json!("taken-back"));
        assert_eq!(writer.holds(), [MessageState::TakenBack], "{broken:?}");
    }
}

/// Three messages, the second taken back before it left, of which the
/// account does not take the first for now.
fn one_fails_with_the_next_taken_back(named_before: bool) -> (Writer, [Id; 3]) {
    let writer = Writer::new();
    let work = Work::of(&writer);
    // Written in the same second as the last, and of a later id.
    let [(a, a_id), (b, b_id), (c, c_id)] = [9, 5, 3].map(named);
    let written = |ago| NOW - if named_before { 5_000 } else { ago };
    writer.seals_after(&a, "one", written(9_000), None);
    writer.seals_after(&b, "two", written(7_000), named_before.then_some(&*a));
    writer.seals_after(&c, "three", written(5_000), named_before.then_some(&*b));
    assert_eq!(writer.sends("takeBack", &b), json!("taken-back"));
    writer.desk.server.state().mailbox.full = 1;
    let before = writer.asked().len();
    assert!(work.runs());
    assert_eq!(writer.asked().len(), before + 1);
    let ids = [a_id, b_id, c_id];
    assert_eq!(ids.map(|id| writer.state_of(&id)), [None; 3]);
    (writer, ids)
}

#[test]
fn a_message_that_fails_for_now_holds_back_all_written_after_it() {
    for named_before in [false, true] {
        let (writer, ids) = one_fails_with_the_next_taken_back(named_before);
        let before = writer.desk.world.fake.sent().len();
        assert!(!Work::of(&writer).runs());
        let there = Some(MessageState::Waiting);
        assert_eq!(ids.map(|id| writer.state_of(&id)), [there, None, there]);
        let sent = writer.desk.world.fake.sent();
        let left = sent[before..].iter().map(|sent| sent.json()["id"].clone());
        let order = [ids[0], ids[2]].map(|id| json!(id));
        assert_eq!(left.collect::<Vec<_>>(), order);
    }
}

#[test]
fn a_take_back_waits_for_no_message_that_fails() {
    let writer = Writer::new();
    let work = Work::of(&writer);
    let [(first, _), (second, second_id)] = [1, 2].map(named);
    writer.seals_at(&second, "two", NOW - 5_000);
    assert!(!work.runs());
    let back = format!("messages/{second_id}/take-back");
    writer.desk.server.state().unreachable = [back].into();
    assert_eq!(writer.sends("takeBack", &second), json!("offline"));
    writer.desk.server.state().unreachable.clear();
    writer.seals_at(&first, "one", NOW - 9_000);
    writer.desk.server.state().mailbox.full = 1;
    assert!(work.runs());
    assert_eq!(writer.state_of(&second_id), Some(MessageState::TakenBack));
}

#[test]
fn the_work_is_asked_for_once_there_is_something_to_hand_over() {
    let asked = Arc::new(AtomicUsize::new(0));
    let there = Arc::new(AtomicBool::new(true));
    let over = |writer: &Writer| {
        let (asked, there) = (Arc::clone(&asked), Arc::clone(&there));
        let path = writer.phone.home.path().to_path_buf();
        writer.mail.hand_over_by(Box::new(move || {
            asked.fetch_add(1, Ordering::SeqCst);
            there.store(!folder(&path).sealed().is_empty(), Ordering::SeqCst);
            true
        }));
    };
    let count = || asked.load(Ordering::SeqCst);

    // Where the mailbox is off, nothing is.
    let writer = Writer::without_a_mailbox();
    over(&writer);
    writer.learns();
    assert_eq!(writer.seals(M1, "words"), Value::Null);
    writer.mail.open(writer.phone.home.path(), NOW);
    assert_eq!(count(), 0);

    // Once the file is written, and not again for the same one.
    let writer = Writer::new();
    over(&writer);
    writer.seals(M1, "words");
    writer.seals(M1, "words");
    assert_eq!(count(), 1);
    assert!(there.load(Ordering::SeqCst));

    // An app that ended before it asked asks as it opens.
    writer.mail.open(writer.phone.home.path(), NOW);
    assert_eq!(count(), 2);
    writer.sends("deposit", M1);
    writer.mail.open(writer.phone.home.path(), NOW);
    assert_eq!(count(), 2);

    // A take-back the account is to hear of, and one it is not.
    writer.sends("takeBack", M1);
    assert_eq!(count(), 3);
    writer.seals(M2, "words");
    assert_eq!(count(), 4);
    writer.sends("takeBack", M2);
    assert_eq!(count(), 4);
}

#[test]
fn work_the_system_did_not_store_is_asked_for_again_as_the_page_asks() {
    let writer = Writer::new();
    let asked = Arc::new(AtomicUsize::new(0));
    let stores = Arc::new(AtomicBool::new(false));
    let (count, answer) = (Arc::clone(&asked), Arc::clone(&stores));
    writer.mail.hand_over_by(Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        answer.load(Ordering::SeqCst)
    }));
    let asks = |what: &dyn Fn()| {
        let before = asked.load(Ordering::SeqCst);
        what();
        asked.load(Ordering::SeqCst) - before
    };
    let look = |ask: &str| {
        writer.ask(json!({ "ask": ask, "messages": [M1] }));
    };
    writer.desk.server.state().unreachable = ["messages".to_string()].into();
    assert_eq!(asks(&|| _ = writer.seals(M1, "words")), 1);
    // Each time until it is stored, before the account is asked.
    assert_eq!(asks(&|| _ = writer.sends("deposit", M1)), 1);
    assert_eq!(asks(&|| look("said")), 1);
    assert_eq!(asks(&|| look("stands")), 1);
    stores.store(true, Ordering::SeqCst);
    assert_eq!(asks(&|| look("said")), 1);
    assert_eq!(asks(&|| look("said")), 0);
    assert_eq!(asks(&|| _ = writer.sends("deposit", M1)), 0);

    // Not once nothing waits any more.
    stores.store(false, Ordering::SeqCst);
    assert_eq!(asks(&|| _ = writer.seals(M2, "more")), 1);
    writer.desk.server.state().unreachable.clear();
    assert!(!Work::of(&writer).runs());
    assert_eq!(asks(&|| look("said")), 0);
}

#[test]
fn what_the_work_learned_is_told_while_the_app_is_locked() {
    let ask: Ask = serde_json::from_value(json!({ "ask": "said", "messages": [M1] })).unwrap();
    assert!(ask.while_locked());
    let writer = Writer::new();
    writer.seals(M1, "words");
    let asked = |writer: &Writer| writer.ask(json!({ "ask": "said", "messages": [M1, M2, "x"] }));
    assert_eq!(asked(&writer), json!({}));
    Work::of(&writer).runs();
    let before = writer.asked().len();
    assert_eq!(asked(&writer), json!({ M1: "waiting" }));
    assert_eq!(writer.asked().len(), before);
}

#[path = "mail_image_tests.rs"]
mod mail_image_tests;

impl Writer {
    /// Once, as the first request is under way: the phone leaves its account
    /// and joins another, which said `known`.
    fn changes_account_meanwhile(&self, known: &'static str) {
        let home = self.phone.home.path().to_path_buf();
        let changed = AtomicBool::new(false);
        self.desk.world.fake.before(move |_| {
            if !changed.swap(true, Ordering::SeqCst) {
                clear(&home).unwrap();
                std::fs::create_dir_all(home.join("mail")).unwrap();
                std::fs::write(home.join("mail/known"), known).unwrap();
            }
        });
    }

    /// What lies in the folder of the messages.
    fn in_folder(&self) -> Vec<(String, String)> {
        let files = std::fs::read_dir(self.phone.home.path().join("mail")).unwrap();
        files
            .map(|file| file.unwrap())
            .map(|file| {
                let name = file.file_name().to_string_lossy().into_owned();
                (name, std::fs::read_to_string(file.path()).unwrap())
            })
            .collect()
    }
}

#[test]
fn an_answer_to_the_account_before_changes_nothing_of_the_next() {
    let asks: [fn(&Work, &Id); 3] = [
        |work, id| _ = work.folder.deposit(id, &work.api, NOW),
        |work, id| _ = work.folder.take_back(id, &work.api, NOW, || ()),
        |work, _| _ = work.runs(),
    ];
    for limited in [true, false] {
        for (at, ask) in asks.iter().enumerate() {
            let writer = Writer::new();
            let work = Work::of(&writer);
            writer.seals(M1, "words");
            let id = work.folder.sealed()[0];
            // One that may have left is taken back in the account.
            writer.desk.world.fake.serve(|_| Ok((503, b"{}".to_vec())));
            writer.sends("deposit", M1);
            writer.desk.world.fake.serve(move |_| {
                let limit = json!({ "error": "rate_limited", "retry_after": 100 });
                let gone = json!({ "error": "not_found" });
                Ok(match limited {
                    true => (429, limit.to_string().into_bytes()),
                    false => (404, gone.to_string().into_bytes()),
                })
            });
            let before = writer.asked().len();
            writer.changes_account_meanwhile("of the next");
            ask(&work, &id);
            assert_eq!(writer.asked().len(), before + 1);
            let known = ("known".to_string(), "of the next".to_string());
            assert_eq!(writer.in_folder(), [known], "{limited} {at}");
        }
    }
}

#[test]
fn what_an_account_offers_is_not_kept_for_the_next() {
    let writer = Writer::without_a_mailbox();
    writer.desk.server.state().mailbox.state = Some(MessagesState::On);
    writer.changes_account_meanwhile("of the next");
    writer.learns();
    let known = ("known".to_string(), "of the next".to_string());
    assert_eq!(writer.in_folder(), [known]);
}

#[test]
fn an_answer_about_another_message_is_not_believed() {
    for wrong in [None, Some("id"), Some("from"), Some("to"), Some("written")] {
        let writer = Writer::new();
        let work = Work::of(&writer);
        writer.seals(M1, "words");
        let ready = work.folder.read(&work.folder.sealed()[0]).unwrap().unwrap();
        writer.desk.world.fake.serve(move |sent| {
            let state = match sent.path().ends_with("/take-back") {
                true => "taken_back",
                false => "waiting",
            };
            let mut answer = json!({
                "id": ready.deposit.id, "from": ready.deposit.from, "to": ready.deposit.to,
                "written": ready.deposit.written, "state": state, "created": 1, "expires": 2,
            });
            match wrong {
                Some("written") => answer["written"] = 1.into(),
                Some(field) => answer[field] = json!(id(9)),
                None => {}
            }
            Ok((200, answer.to_string().into_bytes()))
        });
        let (left, back) = match wrong {
            None => ("waiting", "taken-back"),
            Some(_) => ("busy", "busy"),
        };
        assert_eq!(writer.sends("deposit", M1), json!(left), "{wrong:?}");
        assert_eq!(writer.sends("takeBack", M1), json!(back), "{wrong:?}");
    }
}
