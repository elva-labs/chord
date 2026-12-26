//! Sealed messages on their way by the iPhone's uploads, which a stand-in
//! makes one by one, also while the app is closed.

use std::sync::OnceLock;

use chord_link::account_api::fake::Fake;
use chord_link::account_signin::http::{Cause, Failure, Http, Method, Request};
use zeroize::Zeroizing;

use super::*;
use crate::handover::System;
use crate::uploads::{ByIphone, Found, Start, Told, Until, Uploads};

/// The uploads of an iPhone, which outlive the app.
#[derive(Clone, Default)]
struct Iphone {
    has: Arc<Mutex<Vec<Start>>>,
    /// Those the app had it leave.
    left: Arc<Mutex<Vec<String>>>,
    rests: Arc<Mutex<Vec<Until>>>,
    /// Makes each as it is started and tells the app at once.
    quick: Arc<OnceLock<(Fake, Arc<ByIphone>)>>,
    /// Runs once it has one that was started.
    started: Arc<OnceLock<Box<dyn Fn() + Send + Sync>>>,
}

impl Uploads for Iphone {
    fn start(&self, start: Start) -> bool {
        let mut has = self.has.lock();
        has.push(start);
        drop(has);
        self.started.get().inspect(|started| started());
        if let Some((fake, app)) = self.quick.get() {
            let (iphone, fake, app) = (self.clone(), fake.clone(), Arc::clone(app));
            std::thread::spawn(move || iphone.makes_all(&fake, Some(&app)));
        }
        true
    }

    fn cancel(&self, tags: Vec<String>) {
        self.has.lock().retain(|held| !tags.contains(&held.tag));
        self.left.lock().extend(tags);
    }

    fn cancel_all(&self) {
        let has = std::mem::take(&mut *self.has.lock());
        self.left
            .lock()
            .extend(has.into_iter().map(|held| held.tag));
    }

    fn rest(&self, until: Until) {
        self.rests.lock().push(until);
    }
}

impl Iphone {
    fn on_start(&self, what: impl Fn() + Send + Sync + 'static) {
        assert!(self.started.set(Box::new(what)).is_ok());
    }

    /// What each upload asks and how long it is to wait.
    fn waits(&self) -> Vec<(String, u64)> {
        let has = self.has.lock();
        has.iter()
            .map(|start| (asks(&start.tag).to_string(), start.delay))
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

fn asks(tag: &str) -> &str {
    let name = tag.split(' ').next().unwrap();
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
        url: start.url.clone(),
        headers: headers
            .map(|(name, value)| (name, Zeroizing::new(value)))
            .collect(),
        body: Some(Zeroizing::new(std::fs::read(start.file).unwrap())),
        limit: 1 << 20,
        timeout: Duration::from_secs(1),
    });
    let answer = answer.ok();
    Told::Done {
        tag: start.tag,
        status: answer.as_ref().map(|answer| answer.status),
        body: answer
            .map(|answer| String::from_utf8(answer.body.to_vec()).unwrap())
            .unwrap_or_default(),
        asked: Some(start.url.clone()),
        answered: Some(start.url),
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
    let tags: Vec<_> = {
        let has = iphone.has.lock();
        has.iter().map(|start| start.tag.clone()).collect()
    };
    ByIphone::new(
        folder(writer.phone.home.path()),
        BASE.into(),
        Arc::new(iphone.clone()),
        Found {
            tags,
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

    /// iOS gives up on all it has.
    fn loses(&self) {
        let has = std::mem::take(&mut *self.iphone.has.lock());
        for Start { tag, .. } in has {
            self.app.told(Told::Done {
                tag,
                status: None,
                body: String::new(),
                asked: None,
                answered: None,
            });
        }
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
    assert_eq!(phone.iphone.rests.lock().len(), 1);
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
    phone.loses();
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
    phone.app.told(Told::Left { left: 1 });
    // iOS makes the deposit, and none of the parts it is given in the run.
    phone.wakes();
    assert_eq!(state(&phone.writer, M1), Some(MessageState::Waiting));
    assert_eq!(phone.writer.said(M1), json!("waiting"));
    assert_eq!(phone.writer.puts(), ["1", "2", "3"]);
    // It was given each before the app began, and leaves them after.
    let left = phone.iphone.left.lock().clone();
    let left = left.iter().map(|name| asks(name));
    let left: Vec<_> = left.filter(|asks| *asks != "deposit").collect();
    assert_eq!(left, ["1", "2", "3"]);
    assert!(phone.iphone.asks().is_empty());
}

#[test]
fn the_system_keeps_the_images_the_app_could_not_put() {
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    phone.app.told(Told::Left { left: 1 });
    let told = phone.iphone.makes(phone.fake());
    told.into_iter().for_each(|told| phone.app.told(told));
    phone
        .fake()
        .serve(|_| Err(Failure(Cause::not_connected("no network"))));
    phone.app.run(false);
    let given = [("1", 0), ("2", 0), ("3", 0)].map(|(part, delay)| (part.to_string(), delay));
    assert_eq!(phone.iphone.waits(), given);
    let left = phone.iphone.left.lock().clone();
    assert!(left.iter().all(|tag| asks(tag) == "deposit"), "{left:?}");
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
    phone.loses();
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

#[test]
fn a_wipe_waits_for_what_is_being_given_to_the_system() {
    let phone = Closing::new();
    // Sealed and not given yet.
    phone.leaves.store(true, Ordering::SeqCst);
    phone.writer.seals(M1, "one");
    phone.writer.seals(M2, "two");
    phone.leaves.store(false, Ordering::SeqCst);
    let home = phone.writer.phone.home.path().to_path_buf();
    let wiping = Arc::new(Mutex::new(None));
    let wipes = Arc::clone(&wiping);
    let within = home.clone();
    phone.iphone.on_start(move || {
        let home = within.clone();
        let mut wipes = wipes.lock();
        if wipes.is_none() {
            *wipes = Some(std::thread::spawn(move || clear(&home).unwrap()));
            // Time for a wipe that does not wait.
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    phone.app.hand(false);
    let wiped = wiping.lock().take();
    wiped.unwrap().join().unwrap();
    assert!(!home.join("mail").exists());
    assert!(phone.iphone.asks().is_empty());
}

#[test]
fn the_system_has_the_next_try_before_the_app_makes_its_own() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.loses();
    phone.fake().serve(|_| Ok((503, b"{}".to_vec())));
    let (iphone, seen) = (phone.iphone.clone(), Arc::new(Mutex::new(vec![])));
    let sees = Arc::clone(&seen);
    let before = phone.fake().sent().len();
    phone
        .fake()
        .before(move |_| sees.lock().push(iphone.waits()));
    phone.app.run(false);
    let own = phone.fake().sent().split_off(before);
    assert!(!own.is_empty());
    assert_eq!(*seen.lock(), [vec![("deposit".to_string(), 30)]]);
    // Nor does its own try go on for longer than the run.
    assert!(own
        .iter()
        .all(|sent| sent.timeout <= Duration::from_secs(20)));
}

#[test]
fn an_answer_that_comes_during_a_run_is_for_the_next() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.loses();
    // iOS makes its try while the app's own finds no answer.
    let (iphone, fake, app) = (
        phone.iphone.clone(),
        phone.fake().clone(),
        Arc::clone(&phone.app),
    );
    let made = AtomicBool::new(false);
    phone.fake().before(move |_| {
        if !made.swap(true, Ordering::SeqCst) {
            iphone.makes_all(&fake, Some(&app));
            fake.fail();
        }
    });
    phone.app.run(false);
    let asked = phone.writer.asked().len();
    phone.app.run(false);
    assert_eq!(phone.writer.said(M1), json!("waiting"));
    assert_eq!(phone.writer.asked().len(), asked);
}

#[test]
fn a_try_set_before_the_account_named_a_time_is_set_again() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.fake().serve(|_| Ok((503, b"{}".to_vec())));
    phone.wakes();
    assert_eq!(phone.iphone.waits(), [("deposit".to_string(), 30)]);
    phone.writer.desk.server.serve(phone.fake());
    {
        let mut state = phone.writer.desk.server.state();
        state.mailbox.full = 1;
        state.mailbox.retry_after = Some(100);
    }
    // The app's own try hears it.
    phone.app.run(false);
    assert_eq!(phone.iphone.waits(), [("deposit".to_string(), 100)]);
}

#[test]
fn the_end_of_an_upload_that_was_replaced_says_nothing_of_the_new_one() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.loses();
    phone.fake().serve(|_| Ok((503, b"{}".to_vec())));
    phone.app.run(false);
    // It waits, and is given again to go at once.
    let first = phone.iphone.has.lock()[0].clone();
    assert!(first.delay > 0);
    phone.app.hand(false);
    let second = phone.iphone.has.lock()[0].clone();
    assert_ne!(first.tag, second.tag);
    phone.writer.desk.server.serve(phone.fake());
    phone.app.told(made(phone.fake(), first));
    // A take-back still finds the one iOS has.
    phone.fake().fail();
    phone.writer.sends("takeBack", M1);
    assert!(phone.iphone.left.lock().contains(&second.tag));
    assert_eq!(phone.iphone.asks(), ["back"]);
}

#[test]
fn an_answer_iphone_kept_while_the_app_was_ended_counts() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    let told = phone.iphone.makes(phone.fake());
    // The app starts again, and finds none under way.
    let app = started(&phone.writer, &phone.iphone, &phone.leaves);
    let asked = phone.writer.asked().len();
    told.into_iter().for_each(|told| app.told(told));
    app.run(false);
    assert_eq!(phone.writer.asked().len(), asked);
    assert_eq!(phone.writer.said(M1), json!("waiting"));
}

#[test]
fn of_two_uploads_by_one_name_the_later_stays() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    let first = phone.iphone.has.lock()[0].clone();
    phone.loses();
    phone.app.hand(false);
    let second = phone.iphone.has.lock()[0].tag.clone();
    phone.iphone.has.lock().push(first.clone());
    let stray = Start {
        tag: "unknown".into(),
        ..first.clone()
    };
    phone.iphone.has.lock().push(stray);
    started(&phone.writer, &phone.iphone, &phone.leaves);
    let has: Vec<_> = (phone.iphone.has.lock().iter())
        .map(|start| start.tag.clone())
        .collect();
    assert_eq!(has, [second]);
}

#[test]
fn an_answer_from_another_address_says_nothing() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    let mut told = phone.iphone.makes(phone.fake());
    if let Told::Done { answered, .. } = &mut told[0] {
        *answered = Some("https://elsewhere.example/".into());
    }
    told.into_iter().for_each(|told| phone.app.told(told));
    let asked = phone.writer.asked().len();
    phone.app.run(false);
    // The app asks itself.
    assert_eq!(phone.writer.asked().len(), asked + 1);

    // Nor is a part there that was put elsewhere.
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    phone.app.told(Told::Left { left: 1 });
    let mut told = phone.iphone.makes(phone.fake());
    phone.app.told(told.remove(0));
    phone.fake().before({
        let fake = phone.fake().clone();
        move |sent| {
            if sent.path().starts_with("/parts/") {
                fake.fail();
            }
        }
    });
    phone.app.run(false);
    let id = crate::handover::named(&M1.replace('-', "")).unwrap();
    for mut told in phone.iphone.makes(phone.fake()) {
        if let Told::Done {
            answered, status, ..
        } = &mut told
        {
            (*answered, *status) = (None, Some(200));
        }
        phone.app.told(told);
    }
    let put = phone.app.put_so_far(&id, Duration::ZERO).unwrap();
    assert!(!put.is_empty());
    assert!(put.iter().all(|(_, there)| !there), "{put:?}");
}

#[test]
fn a_run_ends_only_the_wakes_told_before_it_began() {
    let phone = Closing::new();
    phone.writer.seals(M1, "words");
    phone.loses();
    phone.app.told(Told::Left { left: 1 });
    phone.app.told(Told::Finished { wake: 1 });
    let app = Arc::clone(&phone.app);
    phone.fake().before(move |_| {
        app.told(Told::Left { left: 2 });
        app.told(Told::Finished { wake: 2 });
    });
    phone.app.run(false);
    phone.app.run(false);
    let both = [1, 2].map(|at| Until { wake: at, left: at });
    assert_eq!(*phone.iphone.rests.lock(), both);
}

#[test]
fn a_part_of_the_account_before_is_not_given_after_the_wipe() {
    let phone = Closing::new();
    let folder = folder(phone.writer.phone.home.path());
    let life = folder.life();
    let id = crate::handover::named(&M1.replace('-', "")).unwrap();
    let upload = || chord_link::account_crypto::wire::Upload {
        url: format!("{BASE}/parts/1"),
        headers: Default::default(),
        expires: NOW,
    };
    let put = |life| {
        let file = phone.writer.phone.home.path().join("part");
        phone.app.put(&id, 1, &upload(), b"part", &file, life)
    };
    clear(phone.writer.phone.home.path()).unwrap();
    assert!(!put(life));
    assert!(phone.iphone.asks().is_empty());
    assert!(put(folder.life()));
}

#[test]
fn a_deposit_answer_delivered_during_startup_supplies_the_parts_at_once() {
    let phone = Closing::new();
    phone.writer.seals_images(M1);
    let answers = phone.iphone.makes(phone.fake());

    // A new process has the same files and none of the first one's memory.
    let home = phone.writer.phone.home.path();
    let files = folder(&home.join("restart"));
    std::fs::create_dir_all(home.join("restart")).unwrap();
    std::fs::rename(folder(home).path(), files.path()).unwrap();
    let app = ByIphone::new(
        files,
        BASE.into(),
        Arc::new(phone.iphone.clone()),
        Found {
            tags: vec![],
            behind: true,
        },
        Arc::new(phone.fake().clone()),
        || false,
        || NOW,
    );
    // The delegate delivers the old answer while iOS takes the next deposit.
    let listener = Arc::clone(&app);
    let pending = Mutex::new(answers);
    phone.iphone.on_start(move || {
        for answer in pending.lock().drain(..) {
            listener.told(answer);
        }
    });
    // Even if the app's first request fails and iOS suspends it at the
    // end of this run, iOS should have the parts.
    phone.fake().fail();
    app.run(true);
    assert_eq!(phone.iphone.asks(), ["1", "2", "3"]);
}
