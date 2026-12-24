//! Messages with images, sealed in parts, on their way into the account.

use chord_link::account_mail::{Fetched, Mail as Collected};

use super::*;
use crate::handover::Sent;

/// An image in two parts, and one in a single part.
fn images() -> [Vec<u8>; 2] {
    let large = (0..1_000_000u32).map(|n| (n % 251) as u8).collect();
    [large, vec![7; 300]]
}

fn pictures() -> Value {
    use base64::Engine;
    let [large, small] = images().map(|image| crate::mail::BASE64.encode(image));
    json!([
        { "mediaType": "image/jpeg", "data": large },
        { "mediaType": "image/png", "data": small },
    ])
}

/// A phone that knows that the desktop collects messages with images.
fn writer() -> Writer {
    let writer = Writer::without_a_mailbox();
    {
        let mut state = writer.desk.server.state();
        state.mailbox.state = Some(MessagesState::On);
        state.mailbox.parts = true;
        let desk = state.devices.get_mut(&id(2)).unwrap();
        desk.collects_messages = true;
        desk.collects_parts = true;
    }
    writer.learns();
    writer
}

/// The number of the part the address `path` is for.
fn part_in(path: &str) -> &str {
    let part = path.rsplit('/').next().unwrap();
    part.split('?').next().unwrap()
}

impl Writer {
    fn seals_images(&self, message: &str) -> Value {
        self.ask(json!({
            "ask": "seal", "machine": id(2).to_string(), "token": "t-1", "message": message,
            "text": "Look", "written": NOW - 5_000, "at": "2026-12-23T10:00:00+01:00",
            "after": null, "images": pictures(),
        }))
    }

    fn mail_files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.phone.home.path().join("mail")).unwrap();
        files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    fn part_files(&self, id: &Id) -> Vec<PathBuf> {
        let folder = self.phone.home.path().join("mail");
        let name = crate::handover::name(id);
        (1..=3)
            .map(|part| folder.join(format!("{name}.{part}.part")))
            .collect()
    }

    /// The numbers of the parts put to the storage, in order.
    fn puts(&self) -> Vec<String> {
        let sent = self.desk.world.fake.sent();
        sent.iter()
            .map(|sent| sent.path().to_string())
            .filter(|path| path.starts_with("/parts/"))
            .map(|path| part_in(&path).to_string())
            .collect()
    }

    /// Runs `what` before the put of the part `part`, once.
    fn before_part(&self, part: u32, what: impl Fn() + Send + Sync + 'static) {
        let done = AtomicBool::new(false);
        self.desk.world.fake.before(move |sent| {
            let path = sent.path().to_string();
            if path.starts_with("/parts/")
                && part_in(&path) == part.to_string()
                && !done.swap(true, Ordering::SeqCst)
            {
                what();
            }
        });
    }
}

#[test]
fn a_message_with_images_gets_to_the_computer_whole() {
    let writer = writer();
    let signed = writer.seals_images(M1);
    assert!(signed.is_object());
    assert_eq!(writer.seals_images(M1), signed);
    assert_eq!(writer.sends("deposit", M1), json!("waiting"));
    assert_eq!(writer.puts(), ["1", "2", "3"]);

    let letters = Letters::open(&writer.desk.world.client).unwrap();
    let mut mail = vec![];
    letters.read(|one| mail.push(one)).unwrap();
    let [Collected::Letter(letter)] = mail.as_slice() else {
        panic!("{mail:?}");
    };
    assert_eq!(letter.content.text, "Look");
    let parts: Vec<_> = (1..)
        .zip(&letter.parts)
        .map(
            |(number, part)| match letters.part(&letter.id, number, part) {
                Ok(Fetched::Part(sealed)) => sealed,
                other => panic!("{other:?}"),
            },
        )
        .collect();
    let opened = letters.images(&letter.id, &letter.from, &letter.content, &parts);
    let opened = opened.unwrap().unwrap();
    let opened: Vec<_> = opened.iter().map(|image| image.bytes.to_vec()).collect();
    assert_eq!(opened, images());
}

#[test]
fn a_message_with_images_sealed_as_the_app_ends_is_whole_or_not_there() {
    let writer = writer();
    let work = Work::of(&writer);
    let steps = ended_at_each(
        |message, _| {
            writer.seals_images(message);
        },
        |_, id, _| {
            let ready = work.folder.read(id).unwrap();
            if let Some(ready) = &ready {
                assert!(work.folder.parts(id, ready).unwrap().is_some());
            }
            // What was left of one that is not whole goes as the app opens.
            writer.mail.open(writer.phone.home.path(), NOW);
            let mut left = writer.mail_files();
            left.retain(|file| file != crate::handover::KNOWN);
            assert_eq!(left.len(), if ready.is_some() { 5 } else { 0 }, "{left:?}");
            work.folder.forget([id]);
        },
    );
    assert!(steps >= 15, "{steps}");
}

#[test]
fn an_upload_that_ends_at_any_step_goes_on_with_what_is_missing() {
    let writer = writer();
    let work = Work::of(&writer);
    let steps = ended_at_each(
        |message, _| {
            ends::without(|| writer.seals_images(message));
            work.runs();
        },
        |message, id, _| {
            let there = |id: &Id| {
                let state = writer.desk.server.state();
                let parts = state.mailbox.objects.keys();
                parts.filter(|(of, _)| of == id).count()
            };
            let (before, puts) = (there(id), writer.puts().len());
            let ended = writer.state_of(id) == Some(MessageState::Waiting);
            assert!(!work.runs());
            assert_eq!(writer.state_of(id), Some(MessageState::Waiting));
            assert_eq!(writer.said(message), json!("waiting"));
            // No part that is there goes again.
            let left = if ended { 0 } else { 3 - before };
            assert_eq!(writer.puts().len() - puts, left);
        },
    );
    assert!(steps >= 10, "{steps}");
}

#[test]
fn a_take_back_ends_an_upload() {
    let writer = writer();
    let work = Work::of(&writer);
    writer.seals_images(M1);
    let (folder, api) = (Arc::clone(&work.folder), Work::of(&writer).api);
    let id = work.folder.sealed()[0];
    writer.before_part(2, move || {
        assert_eq!(folder.take_back(&id, &api, NOW, || ()), Stood::TakenBack);
    });
    assert!(!work.runs());
    assert_eq!(writer.puts(), ["1", "2"]);
    assert_eq!(writer.state_of(&id), Some(MessageState::TakenBack));
    assert_eq!(writer.said(M1), json!("taken-back"));
}

#[test]
fn work_that_is_stopped_puts_no_further_part_and_holds_back_what_follows() {
    let writer = writer();
    let work = Work::of(&writer);
    writer.seals_images(M1);
    writer.seals_at(M2, "after it", NOW - 1_000);
    let puts = AtomicUsize::new(0);
    let until = Instant::now() + Duration::from_secs(60);
    let stopped = || {
        puts.store(writer.puts().len(), Ordering::SeqCst);
        puts.load(Ordering::SeqCst) == 1
    };
    assert!(work.folder.hand_over(&work.api, NOW, until, stopped));
    assert_eq!(writer.puts(), ["1"]);
    assert_eq!(writer.holds(), [MessageState::Arriving]);
    // Known to no page as one that is there.
    assert_eq!(writer.said(M1), Value::Null);
    assert!(!work.runs());
    assert_eq!(writer.puts(), ["1", "2", "3"]);
    assert_eq!(writer.holds(), [MessageState::Waiting; 2]);
}

#[test]
fn a_message_with_an_image_that_does_not_read_is_no_agents() {
    for altered in [false, true] {
        let writer = writer();
        let work = Work::of(&writer);
        writer.seals_images(M1);
        let id = work.folder.sealed()[0];
        let part = &writer.part_files(&id)[1];
        match altered {
            true => std::fs::write(part, "other").unwrap(),
            false => std::fs::remove_file(part).unwrap(),
        }
        // The account is told before the page is.
        let back = format!("messages/{id}/take-back");
        writer.desk.server.state().unreachable = [back].into();
        assert_eq!(writer.sends("deposit", M1), json!("offline"));
        assert_eq!(writer.said(M1), Value::Null);
        writer.desk.server.state().unreachable.clear();
        assert_eq!(writer.sends("deposit", M1), json!("unreadable"));
        assert_eq!(writer.state_of(&id), Some(MessageState::TakenBack));
        assert_eq!(writer.said(M1), json!("unreadable"));
        assert!(!work.folder.waits(NOW));

        let found = writer.ask(json!({ "ask": "orphans", "messages": [], "gone": [] }));
        assert_eq!(found[0]["text"], json!("Look"));
        assert_eq!(found[0]["images"], json!([]));
        assert_eq!(found[0]["missingImages"], json!(true));
    }
}

#[test]
fn a_part_the_storage_refuses_is_put_to_a_new_address() {
    let writer = writer();
    writer.seals_images(M1);
    let server = writer.desk.server.clone();
    // The addresses are out of time once the first part is there.
    writer.before_part(2, move || server.state().now += 16 * 60);
    assert_eq!(writer.sends("deposit", M1), json!("waiting"));
    assert_eq!(writer.puts(), ["1", "2", "2", "3"]);
}

#[test]
fn the_page_is_told_how_many_images_are_there() {
    let writer = writer();
    let work = Work::of(&writer);
    writer.seals_images(M1);
    let id = work.folder.sealed()[0];
    let sent = json!({ "ask": "sent", "message": M1 });
    assert_eq!(writer.ask(sent.clone()), Value::Null);
    let heard = Arc::new(Mutex::new(vec![]));
    let (told, folder) = (Arc::clone(&heard), Arc::clone(&work.folder));
    writer.desk.world.fake.before(move |sent| {
        if sent.path().starts_with("/parts/") {
            told.lock().push(folder.sent(&id));
        }
    });
    assert_eq!(writer.sends("deposit", M1), json!("waiting"));
    let of = |sent| Some(Sent { sent, of: 2 });
    assert_eq!(*heard.lock(), [of(0), of(0), of(1)]);
    assert_eq!(writer.ask(sent.clone()), Value::Null);
    let ask: Ask = serde_json::from_value(sent).unwrap();
    assert!(ask.while_locked());
}

#[test]
fn nothing_is_asked_before_the_time_a_limit_names() {
    let writer = writer();
    let work = Work::of(&writer);
    writer.seals_images(M1);
    let id = work.folder.sealed()[0];
    let asked = |what: &dyn Fn() -> Stood| {
        let before = writer.asked().len();
        (what(), writer.asked().len() - before)
    };
    let deposit = |now| move |folder: &Folder, api: &Api| folder.deposit(&id, api, now);
    let deposits = |now| asked(&|| deposit(now)(&work.folder, &work.api));
    let backs = |now| asked(&|| work.folder.take_back(&id, &work.api, now, || ()));
    {
        let mut state = writer.desk.server.state();
        state.mailbox.full = 1;
        state.mailbox.retry_after = Some(100);
    }
    assert_eq!(deposits(NOW), (Stood::Busy, 1));
    assert_eq!(deposits(NOW + 99_000), (Stood::Busy, 0));
    // Nor by the work, which is to run again.
    let before = writer.asked().len();
    assert!(work.runs());
    assert_eq!(writer.asked().len(), before);
    // A clock set back does not keep it for longer than a limit lasts.
    writer.desk.server.state().mailbox.full = 1;
    assert_eq!(deposits(NOW - 7_200_000), (Stood::Busy, 1));
    // A take-back has a limit of its own.
    assert_eq!(backs(NOW), (Stood::TakenBack, 1));
}

#[test]
fn the_time_a_limit_names_counts_from_its_answer() {
    const TOOK: Duration = Duration::from_secs(2);
    let writer = writer();
    let work = Work::of(&writer);
    writer.seals_images(M1);
    {
        let mut state = writer.desk.server.state();
        state.mailbox.full = 1;
        state.mailbox.retry_after = Some(100);
    }
    // The answer takes a while to come.
    let slow = AtomicBool::new(true);
    writer.desk.world.fake.before(move |_| {
        if slow.swap(false, Ordering::SeqCst) {
            std::thread::sleep(TOOK);
        }
    });
    assert_eq!(writer.sends("deposit", M1), json!("busy"));
    let id = work.folder.sealed()[0];
    let asked = writer.asked().len();
    let later = NOW + 100_000 + TOOK.as_millis() as u64 - 1_000;
    assert_eq!(work.folder.deposit(&id, &work.api, later), Stood::Busy);
    assert_eq!(writer.asked().len(), asked);
}

#[test]
fn a_message_forgotten_takes_its_parts_along_at_any_step() {
    let writer = writer();
    writer.seals_images(M2);
    let kept = writer.mail_files().len();
    ended_at_each(
        |message, _| {
            ends::without(|| writer.seals_images(message));
            writer.ask(json!({ "ask": "forget", "messages": [message] }));
        },
        |message, _, whole| {
            if !whole {
                writer.mail.open(writer.phone.home.path(), NOW);
                writer.ask(json!({ "ask": "forget", "messages": [message] }));
            }
            assert_eq!(writer.mail_files().len(), kept);
        },
    );
}

#[test]
fn a_sealed_message_the_page_does_not_know_is_answered_with_its_images() {
    let writer = writer();
    writer.seals_images(M1);
    let found = writer.ask(json!({ "ask": "orphans", "messages": [], "gone": [] }));
    assert_eq!(found[0]["images"], pictures());
    assert_eq!(found[0]["missingImages"], json!(false));
}

#[test]
fn images_are_left_only_where_the_account_and_the_computer_take_them() {
    let leaves = |writer: &Writer, images: bool| {
        let to = id(2).to_string();
        writer.ask(json!({ "ask": "leaves", "machine": to, "images": images }))
    };
    let onward = |writer: &Writer, images: bool| {
        let to = id(2).to_string();
        writer.ask(json!({ "ask": "onward", "machine": to, "images": images }))
    };
    let writer = writer();
    assert_eq!(leaves(&writer, true), json!(true));
    assert_eq!(onward(&writer, true), json!("collects"));
    // The computer is an older one.
    (writer.desk.server.state().devices)
        .get_mut(&id(2))
        .unwrap()
        .collects_parts = false;
    assert_eq!(onward(&writer, true), json!("collects-none"));
    assert_eq!(onward(&writer, false), json!("collects"));
    assert_eq!(leaves(&writer, true), json!(false));
    assert_eq!(leaves(&writer, false), json!(true));
    assert_eq!(writer.seals_images(M1), Value::Null);
    assert_eq!(writer.files(), 0);

    // The service is.
    let writer = Writer::new();
    assert_eq!(leaves(&writer, true), json!(false));
    assert_eq!(leaves(&writer, false), json!(true));
}

#[test]
fn a_computer_that_could_not_read_an_image_says_so() {
    let writer = writer();
    writer.seals_images(M1);
    writer.sends("deposit", M1);
    let message = Work::of(&writer).folder.sealed()[0];
    let letters = Letters::open(&writer.desk.world.client).unwrap();
    letters
        .refuse(&message, RefusalReason::Unreadable, None)
        .unwrap();
    assert_eq!(
        writer.ask(json!({ "ask": "stands", "messages": [M1] })),
        json!({ M1: { "state": "refused", "sessionGone": false, "unreadable": true } })
    );
}

#[path = "uploads_tests.rs"]
mod uploads_tests;
