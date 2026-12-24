//! Sealed messages on their way by the iPhone's uploads, which a stand-in
//! makes one by one, also while the app is closed.

use std::sync::OnceLock;

use chord_link::account_api::fake::Fake;
use chord_link::account_signin::http::{Cause, Failure, Http, Method, Request};
use zeroize::Zeroizing;

use super::*;
use crate::uploads::{ByIphone, Found, Start, Told, Uploads};

/// The uploads of an iPhone, which outlive the app.
#[derive(Clone, Default)]
struct Iphone {
    has: Arc<Mutex<Vec<Start>>>,
    /// Those the app had it leave.
    left: Arc<Mutex<Vec<String>>>,
    rests: Arc<AtomicUsize>,
    /// Makes each as it is started and tells the app at once.
    quick: Arc<OnceLock<(Fake, Arc<ByIphone>)>>,
}

impl Uploads for Iphone {
    fn start(&self, start: Start) -> bool {
        let mut has = self.has.lock();
        match has.iter().position(|held| held.name == start.name) {
            Some(at) if has[at].delay > 0 && start.delay == 0 => has[at] = start,
            Some(_) => {}
            None => has.push(start),
        }
        drop(has);
        if let Some((fake, app)) = self.quick.get() {
            let (iphone, fake, app) = (self.clone(), fake.clone(), Arc::clone(app));
            std::thread::spawn(move || iphone.makes_all(&fake, Some(&app)));
        }
        true
    }

    fn cancel(&self, names: Vec<String>) {
        self.has.lock().retain(|held| !names.contains(&held.name));
        self.left.lock().extend(names);
    }

    fn rest(&self) {
        self.rests.fetch_add(1, Ordering::SeqCst);
    }
}

impl Iphone {
    /// What each upload asks and how long it is to wait.
    fn waits(&self) -> Vec<(String, u64)> {
        let has = self.has.lock();
        has.iter()
            .map(|start| (asks(&start.name).to_string(), start.delay))
            .collect()
    }

    fn asks(&self) -> Vec<String> {
        self.waits().into_iter().map(|(asks, _)| asks).collect()
    }

    /// Makes all it has, and answers what it is to tell of them.
    fn makes(&self, fake: &Fake) -> Vec<Told> {
        let has = std::mem::take(&mut *self.has.lock());
        has.into_iter().map(|start| made(fake, start)).collect()
    }

    fn makes_all(&self, fake: &Fake, app: Option<&ByIphone>) {
        for told in self.makes(fake) {
            app.inspect(|app| app.told(told));
        }
    }
}

fn asks(name: &str) -> &str {
    name.split_once('.').unwrap().1
}

fn made(fake: &Fake, start: Start) -> Told {
    let headers = start.headers.into_iter();
    let answer = fake.send(&Request {
        method: match start.method {
            "POST" => Method::Post,
            "PUT" => Method::Put,
            other => panic!("{other}"),
        },
        url: start.url,
        headers: headers
            .map(|(name, value)| (name, Zeroizing::new(value)))
            .collect(),
        body: Some(Zeroizing::new(std::fs::read(start.file).unwrap())),
        limit: 1 << 20,
        timeout: Duration::from_secs(1),
    });
    let answer = answer.ok();
    Told::Done {
        name: start.name,
        status: answer.as_ref().map(|answer| answer.status),
        body: answer
            .map(|answer| String::from_utf8(answer.body.to_vec()).unwrap())
            .unwrap_or_default(),
    }
}

/// A phone whose messages go by the uploads of `iphone`.
struct Closing {
    writer: Writer,
    iphone: Iphone,
    app: Arc<ByIphone>,
    leaves: Arc<AtomicBool>,
}

fn started(writer: &Writer, iphone: &Iphone, leaves: &Arc<AtomicBool>) -> Arc<ByIphone> {
    let leaving = Arc::clone(leaves);
    let names: Vec<_> = {
        let has = iphone.has.lock();
        has.iter().map(|start| start.name.clone()).collect()
    };
    ByIphone::new(
        folder(writer.phone.home.path()),
        BASE.into(),
        Arc::new(iphone.clone()),
        Found {
            names,
            behind: false,
        },
        Arc::new(writer.desk.world.fake.clone()),
        move || leaving.load(Ordering::SeqCst),
        || NOW,
    )
}

impl Closing {
    fn new() -> Self {
        let writer = writer();
        let iphone = Iphone::default();
        let leaves = Arc::new(AtomicBool::new(false));
        let app = started(&writer, &iphone, &leaves);
        let giving = Arc::clone(&app);
        (writer.mail).hand_over_by(Box::new(move || giving.hand(false)));
        Closing {
            writer,
            iphone,
            app,
            leaves,
        }
    }

    fn fake(&self) -> &Fake {
        &self.writer.desk.world.fake
    }

    /// iOS makes its uploads, wakes the app and tells it.
    fn wakes(&self) {
        for told in self.iphone.makes(self.fake()) {
            self.app.told(told);
        }
        self.app.run(false);
    }
}

fn state(writer: &Writer, message: &str) -> Option<MessageState> {
    writer.state_of(&crate::handover::named(&message.replace('-', "")).unwrap())
}

#[test]
fn a_message_goes_by_the_system_alone() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    assert_eq!(phone.iphone.waits(), [("deposit".to_string(), 0)]);
    let told = phone.iphone.makes(phone.fake());
    assert_eq!(state(&phone.writer, M1), Some(MessageState::Waiting));

    // Its answer is read, so the account is not asked again.
    let before = phone.writer.asked().len();
    told.into_iter().for_each(|told| phone.app.told(told));
    phone.app.run(false);
    assert_eq!(phone.writer.asked().len(), before);
    assert_eq!(phone.writer.said(M1), json!("waiting"));
    assert_eq!(phone.iphone.rests.load(Ordering::SeqCst), 1);
    assert!(phone.iphone.asks().is_empty());
}

#[test]
fn what_the_system_sends_is_what_the_page_sends() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.iphone.makes(phone.fake());
    assert_eq!(phone.writer.sends("deposit", M1), json!("waiting"));
    let sent = phone.fake().sent();
    let [by_system, by_page] = &sent[sent.len() - 2..] else {
        panic!("{sent:?}");
    };
    assert_eq!(by_system.url, by_page.url);
    assert_eq!(by_system.body, by_page.body);
    assert_eq!(by_system.method, by_page.method);
    assert_eq!(by_system.headers, by_page.headers);
    assert!(by_system.header("authorization").is_none());
}

#[test]
fn an_answer_that_comes_without_its_body_is_asked_for_again() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    for mut told in phone.iphone.makes(phone.fake()) {
        if let Told::Done { body, .. } = &mut told {
            body.clear();
        }
        phone.app.told(told);
    }
    phone.app.run(false);
    assert_eq!(phone.writer.said(M1), json!("waiting"));
}

#[test]
fn a_message_written_behind_another_goes_once_that_is_there() {
    let phone = Closing::new();
    let written = NOW - 5_000;
    phone.writer.seals_after(M1, "one", written, None);
    phone
        .writer
        .seals_after(M2, "two", written + 1_000, Some(M1));
    assert_eq!(phone.iphone.asks(), ["deposit"]);
    phone.wakes();
    assert_eq!(state(&phone.writer, M1), Some(MessageState::Waiting));
    assert_eq!(state(&phone.writer, M2), Some(MessageState::Waiting));
}

#[test]
fn images_the_system_puts_while_the_app_is_awake_end_in_the_same_run() {
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    let quick = (phone.fake().clone(), Arc::clone(&phone.app));
    assert!(phone.iphone.quick.set(quick).is_ok());
    phone.wakes();
    assert_eq!(state(&phone.writer, M1), Some(MessageState::Waiting));
    assert_eq!(phone.writer.said(M1), json!("waiting"));
    assert!(phone.iphone.asks().is_empty());
}

#[test]
fn images_go_on_after_the_time_of_a_run() {
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    phone.iphone.has.lock().clear();
    let name = format!("{}.deposit", M1.replace('-', ""));
    let (status, body) = (None, String::new());
    phone.app.told(Told::Done { name, status, body });
    // The run is out of time once iOS has all parts.
    let work = Work::of(&phone.writer);
    let until = Instant::now() + Duration::from_secs(60);
    let has = || phone.iphone.asks().len() == 3;
    assert!(work.folder.hand_over(&work.api, NOW, until, has));
    // While it has them, the account is asked for nothing.
    assert!(phone.app.hand(false));
    let mut asks = phone.iphone.asks();
    asks.sort();
    assert_eq!(asks, ["1", "2", "3"]);
    phone.wakes();
    assert_eq!(state(&phone.writer, M1), Some(MessageState::Waiting));
    assert_eq!(phone.writer.said(M1), json!("waiting"));
    let mut puts = phone.writer.puts();
    puts.sort();
    assert_eq!(puts, ["1", "2", "3"]);
}

#[test]
fn the_app_puts_the_images_itself_while_the_system_would_wait() {
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    phone.app.told(Told::Left);
    // iOS makes the deposit, and none of the parts it is given in the run.
    phone.wakes();
    assert_eq!(state(&phone.writer, M1), Some(MessageState::Waiting));
    assert_eq!(phone.writer.said(M1), json!("waiting"));
    assert_eq!(phone.writer.puts(), ["1", "2", "3"]);
    // It was given each before the app began, and leaves them after.
    let left = phone.iphone.left.lock().clone();
    let left: Vec<_> = left.iter().map(|name| asks(name)).collect();
    assert_eq!(left, ["1", "2", "3"]);
    assert!(phone.iphone.asks().is_empty());
}

#[test]
fn the_system_keeps_the_images_the_app_could_not_put() {
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    phone.app.told(Told::Left);
    let told = phone.iphone.makes(phone.fake());
    told.into_iter().for_each(|told| phone.app.told(told));
    phone
        .fake()
        .serve(|_| Err(Failure(Cause::not_connected("no network"))));
    phone.app.run(false);
    let given = [("1", 0), ("2", 0), ("3", 0)].map(|(part, delay)| (part.to_string(), delay));
    assert_eq!(phone.iphone.waits(), given);
    assert!(phone.iphone.left.lock().is_empty());
}

#[test]
fn the_page_waits_for_the_images_the_system_puts() {
    let phone = Closing::new();
    let quick = (phone.fake().clone(), Arc::clone(&phone.app));
    phone.writer.seals_images(M1);
    phone.iphone.has.lock().clear();
    assert!(phone.iphone.quick.set(quick).is_ok());
    assert_eq!(phone.writer.sends("deposit", M1), json!("waiting"));
    let mut puts = phone.writer.puts();
    puts.sort();
    assert_eq!(puts, ["1", "2", "3"]);
}

#[test]
fn a_part_whose_address_ran_out_is_put_to_a_new_one() {
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    phone.iphone.has.lock().clear();
    let server = phone.writer.desk.server.clone();
    phone
        .writer
        .before_part(1, move || server.state().now += 16 * 60);
    let quick = (phone.fake().clone(), Arc::clone(&phone.app));
    assert!(phone.iphone.quick.set(quick).is_ok());
    assert_eq!(phone.writer.sends("deposit", M1), json!("waiting"));
}

#[test]
fn a_message_the_system_was_given_is_taken_back_in_the_account() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    // Neither a try without a network nor one of the user's says it never
    // left, since the system may send it at any time.
    phone
        .fake()
        .serve(|_| Err(Failure(Cause::not_connected("no network"))));
    assert_eq!(phone.writer.sends("deposit", M1), json!("offline"));
    assert_eq!(phone.writer.sends("takeBack", M1), json!("offline"));
    // The take-back goes by the system in the deposit's place.
    assert_eq!(phone.iphone.asks(), ["back"]);
    assert_eq!(phone.iphone.left.lock().len(), 1);
}

#[test]
fn a_take_back_the_system_sent_ends_the_message() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.iphone.makes(phone.fake());
    phone.fake().fail();
    assert_eq!(phone.writer.sends("takeBack", M1), json!("offline"));
    assert_eq!(phone.iphone.asks(), ["back"]);
    phone.wakes();
    assert_eq!(state(&phone.writer, M1), Some(MessageState::TakenBack));
    assert_eq!(phone.writer.said(M1), json!("taken-back"));
}

#[test]
fn what_failed_is_given_again_with_a_growing_pause() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.fake().serve(|_| Ok((503, b"{}".to_vec())));
    let mut delays = vec![];
    for _ in 0..9 {
        phone.wakes();
        delays.extend(phone.iphone.waits().into_iter().map(|(_, delay)| delay));
    }
    assert_eq!(delays, [30, 60, 120, 240, 480, 960, 1920, 3600, 3600]);
    // Once the app is opened or a message is written it goes at once.
    phone.app.hand(false);
    assert_eq!(phone.iphone.waits(), [("deposit".to_string(), 0)]);
}

#[test]
fn the_system_waits_as_long_as_the_account_said() {
    let phone = Closing::new();
    {
        let mut state = phone.writer.desk.server.state();
        state.mailbox.full = 1;
        state.mailbox.retry_after = Some(100);
    }
    phone.writer.seals(M1, "words");
    phone.wakes();
    assert_eq!(phone.iphone.waits(), [("deposit".to_string(), 100)]);
}

/// As after a swipe in the app switcher, which ends the uploads.
#[test]
fn an_app_opened_again_gives_the_system_what_it_lost() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.iphone.has.lock().clear();
    let name = format!("{}.deposit", M1.replace('-', ""));
    let (status, body) = (None, String::new());
    phone.app.told(Told::Done { name, status, body });
    phone.fake().fail();
    phone.app.run(true);
    assert_eq!(phone.iphone.waits(), [("deposit".to_string(), 0)]);
}

#[test]
fn nothing_goes_once_the_phone_leaves_its_account() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.leaves.store(true, Ordering::SeqCst);
    phone.app.run(true);
    assert!(phone.iphone.asks().is_empty());
    assert_eq!(state(&phone.writer, M1), None);

    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    clear(phone.writer.phone.home.path()).unwrap();
    assert!(phone.iphone.asks().is_empty());
    assert!(!phone.writer.phone.home.path().join("mail").exists());
    phone.app.run(true);
    assert!(phone.iphone.asks().is_empty());
}

#[test]
fn a_message_the_page_forgets_leaves_nothing_behind() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone
        .writer
        .ask(json!({ "ask": "forget", "messages": [M1] }));
    phone.app.run(false);
    assert!(phone.iphone.asks().is_empty());
    let bodies = phone.writer.phone.home.path().join("mail/system");
    assert_eq!(std::fs::read_dir(bodies).unwrap().count(), 0);
}
