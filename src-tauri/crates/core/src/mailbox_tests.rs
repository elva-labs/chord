//! Messages left in the account's mailbox, taken by a core whose account
//! is one in memory.

use std::sync::mpsc;

use super::*;
use crate::mailbox::{message_id, Mailbox, Opened, Post, STAYED};
use crate::taken::{Signed, Waits};
use chord_link::account_crypto::message::digest;
use chord_link::account_crypto::wire::{
    Bytes, Id, MessageAnswer, MessageContent, MessageImage, MessageKind, MessageState as Stands,
    MessagesCapability, MessagesState, RefusalReason, MESSAGE_CONTENT_VERSION,
    MESSAGE_IMAGES_VERSION,
};
use chord_link::account_devices::Collects;
use chord_link::account_inbox::Why;
use chord_link::account_mail::{self, Claimed, Fetched, Letter, Mail, Part, Phone, Reply};

fn phone_device(id: Id) -> crate::caller::RelayDevice {
    crate::caller::RelayDevice {
        id,
        platform: Some(crate::account_crypto::wire::Platform::Ios),
    }
}

const PHONE: Id = chord_link::account_crypto::wire::Fixed([7; 16]);
const OTHER: Id = chord_link::account_crypto::wire::Fixed([8; 16]);

fn id(message: &str) -> Id {
    (*uuid::Uuid::parse_str(message).unwrap().as_bytes()).into()
}

struct Held {
    letter: Letter,
    /// It is this answer and no letter.
    answer: Option<MessageAnswer>,
    stands: Stands,
    asked_back: bool,
    /// A claim said that it was asked back.
    told_back: bool,
}

/// What the account holds and how it answers.
struct State_ {
    mailbox: MessagesState,
    /// It takes messages with images.
    takes_images: bool,
    held: Vec<Held>,
    /// The parts the account has, by the message and the number of the part.
    parts: std::collections::BTreeMap<(Id, u32), Vec<u8>>,
    /// The parts read, in order.
    read: Vec<(Id, u32)>,
    /// No read of a part is answered.
    loses_parts: bool,
    /// The next read of a part says so, and goes on once it hears back.
    stops_at_part: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    /// The next claim gets there and its answer is lost.
    loses_claim: bool,
    claims: usize,
    asked: usize,
    listed: usize,
    /// What the device list says, and each time that was written.
    marks: Vec<Collects>,
    /// The device this machine is.
    me: Id,
    refused: Vec<(Id, RefusalReason, Option<Id>)>,
    /// The next refusal gets there and its answer is lost.
    loses_refusal: bool,
    phone: Phone,
    /// The phones that were removed, whatever `phone` says.
    removed: Vec<Id>,
    /// Those removed right after the account next answered about a phone.
    leaving: Vec<Id>,
    /// What it says of its phones is withheld after it is next asked.
    withheld_next: bool,
    down: bool,
    slow: Duration,
    /// The claims asked for, answered or not.
    asking: usize,
    /// The envelopes open with the keys this machine has.
    opens: bool,
    /// They are under a key this machine has not taken up yet.
    keys_behind: bool,
    /// Other devices may not open this machine.
    closed: bool,
    /// That is so from the next claim on.
    closes_at_claim: bool,
    /// The message whose claims are not answered.
    fails: Option<Id>,
}

#[derive(Clone)]
struct Account(Arc<Mutex<State_>>);

/// The account as opened once, which reads the list of its devices once.
struct Open {
    account: Account,
    phones: std::cell::OnceCell<(Vec<Id>, Phone)>,
}

impl std::ops::Deref for Open {
    type Target = Account;

    fn deref(&self) -> &Account {
        &self.account
    }
}

impl Account {
    fn new() -> Self {
        Account(Arc::new(Mutex::new(State_ {
            mailbox: MessagesState::On,
            takes_images: true,
            held: vec![],
            parts: Default::default(),
            read: vec![],
            loses_parts: false,
            stops_at_part: None,
            loses_claim: false,
            claims: 0,
            asked: 0,
            listed: 0,
            marks: vec![],
            me: chord_link::account_crypto::wire::Fixed([1; 16]),
            refused: vec![],
            loses_refusal: false,
            phone: Phone::Allowed("Pixel".into()),
            removed: vec![],
            leaving: vec![],
            withheld_next: false,
            down: false,
            slow: Duration::ZERO,
            asking: 0,
            opens: true,
            keys_behind: false,
            closed: false,
            closes_at_claim: false,
            fails: None,
        })))
    }

    fn now(&self) -> std::sync::MutexGuard<'_, State_> {
        self.0.lock().unwrap()
    }

    fn deposit(&self, message: &str, text: &str, after: Option<&str>) -> Signed {
        self.deposit_at(message, text, after, now() / 1_000, "t-1")
    }

    fn deposit_at(
        &self,
        message: &str,
        text: &str,
        after: Option<&str>,
        written: u64,
        session: &str,
    ) -> Signed {
        let content = MessageContent {
            version: MESSAGE_CONTENT_VERSION,
            kind: MessageKind::Message,
            session: session.into(),
            text: text.into(),
            at: String::new(),
            after: after.map(id),
            answer: None,
            images: vec![],
        };
        self.now().held.push(Held {
            letter: Letter {
                id: id(message),
                from: PHONE,
                written,
                sealed: Bytes(serde_json::to_vec(&content).unwrap()),
                content,
                parts: vec![],
            },
            answer: None,
            stands: Stands::Waiting,
            asked_back: false,
            told_back: false,
        });
        signed(written)
    }

    /// Leaves a message with images, each of its parts as it is given.
    fn deposit_images(&self, message: &str, after: Option<&str>, images: &[&[&[u8]]]) -> Signed {
        let signed = self.deposit(message, "Look at this", after);
        let mut state = self.now();
        let State_ { held, parts, .. } = &mut *state;
        let letter = &mut held.last_mut().unwrap().letter;
        letter.content.version = MESSAGE_IMAGES_VERSION;
        letter.content.images = images
            .iter()
            .map(|image| MessageImage {
                media_type: "image/png".into(),
                size: image.concat().len() as u64,
                parts: image.len() as u32,
            })
            .collect();
        letter.sealed = Bytes(serde_json::to_vec(&letter.content).unwrap());
        for (sealed, number) in images.concat().into_iter().zip(1..) {
            letter.parts.push(Part {
                sha256: digest(sealed),
                size: sealed.len() as u64,
            });
            parts.insert((letter.id, number), sealed.to_vec());
        }
        signed
    }

    /// Lets go of the parts of messages that do not wait.
    fn clear(&self) {
        let mut state = self.now();
        let State_ { held, parts, .. } = &mut *state;
        parts.retain(|(id, _), _| {
            held.iter()
                .any(|held| held.letter.id == *id && held.stands == Stands::Waiting)
        });
    }

    fn take_back(&self, message: &str) {
        let mut state = self.now();
        let held = state.held.iter_mut();
        for held in held.filter(|held| held.letter.id == id(message)) {
            match held.stands {
                Stands::Waiting => held.stands = Stands::TakenBack,
                _ => held.asked_back = true,
            }
        }
    }

    fn stands(&self, message: &str) -> Option<Stands> {
        let state = self.now();
        let mut held = state.held.iter();
        held.find(|held| held.letter.id == id(message))
            .map(|held| held.stands)
    }
}

fn signed(written: u64) -> Signed {
    Signed {
        from: PHONE.to_string(),
        written,
    }
}

impl Post for Account {
    fn open(&self) -> Result<Box<dyn Opened>, String> {
        match self.now().down {
            true => Err("offline".into()),
            false => Ok(Box::new(Open {
                account: self.clone(),
                phones: Default::default(),
            })),
        }
    }
}

impl Opened for Open {
    fn me(&self) -> Id {
        self.now().me
    }

    fn mark(&self, collects: Collects) -> Result<(), String> {
        self.now().marks.push(collects);
        Ok(())
    }

    fn offers(&self) -> Result<MessagesCapability, String> {
        let mut state = self.now();
        state.asked += 1;
        Ok(MessagesCapability {
            state: state.mailbox,
            parts: state.takes_images,
        })
    }

    fn part(&self, message: &Id, number: u32, part: &Part) -> Result<Option<Fetched>, String> {
        let stops = self.now().stops_at_part.take();
        if let Some((says, goes_on)) = stops {
            says.send(()).unwrap();
            goes_on.recv().unwrap();
        }
        self.clear();
        let mut state = self.now();
        if state.loses_parts {
            return Err("lost".into());
        }
        let mut waiting = (state.held.iter()).filter(|held| held.stands == Stands::Waiting);
        if !waiting.any(|held| held.letter.id == *message) {
            return Ok(None);
        }
        state.read.push((*message, number));
        Ok(Some(match state.parts.get(&(*message, number)) {
            None => Fetched::Missing,
            Some(sealed) if part.is(sealed) => Fetched::Part(sealed.clone()),
            Some(_) => Fetched::Altered,
        }))
    }

    fn images(
        &self,
        _: &Id,
        _: &Id,
        content: &MessageContent,
        parts: &[Vec<u8>],
    ) -> Result<Option<Vec<account_mail::Opened>>, String> {
        let mut parts = parts.iter();
        let images = content.images.iter().map(|image| account_mail::Opened {
            media_type: image.media_type.clone(),
            bytes: (parts.by_ref().take(image.parts as usize).flatten().copied())
                .collect::<Vec<u8>>()
                .into(),
        });
        Ok(Some(images.collect()))
    }

    fn read(&self, take: &mut dyn FnMut(Mail)) -> Result<(), String> {
        let mut state = self.now();
        state.listed += 1;
        for held in &state.held {
            if held.stands == Stands::Waiting {
                let letter = held.letter.clone();
                take(match &held.answer {
                    None => Mail::Letter(Box::new(letter)),
                    Some(answer) => Mail::Reply(Box::new(Reply {
                        id: letter.id,
                        from: letter.from,
                        written: letter.written,
                        session: letter.content.session,
                        answer: answer.clone(),
                    })),
                });
            } else if held.asked_back && !held.told_back {
                take(Mail::AskedBack {
                    id: held.letter.id,
                    from: PHONE,
                    written: held.letter.written,
                });
            }
        }
        Ok(())
    }

    fn phone(&self, from: &Id) -> Result<Phone, String> {
        let (removed, phone) = self.phones.get_or_init(|| {
            let mut state = self.now();
            let read = (state.removed.clone(), state.phone.clone());
            let leaving = std::mem::take(&mut state.leaving);
            state.removed.extend(leaving);
            if std::mem::take(&mut state.withheld_next) {
                state.phone = Phone::Withheld;
            }
            read
        });
        Ok(match removed.contains(from) {
            true => Phone::Gone,
            false => phone.clone(),
        })
    }

    fn content(&self, _: &Id, _: &Id, sealed: &[u8]) -> Result<Option<MessageContent>, String> {
        let state = self.now();
        match state.keys_behind {
            true => Err("no key yet".into()),
            false => Ok(serde_json::from_slice(sealed).ok().filter(|_| state.opens)),
        }
    }

    fn claim(&self, message: &Id, from: &Id, written: u64) -> Result<Claimed, String> {
        let slow = {
            let mut state = self.now();
            state.asking += 1;
            state.slow
        };
        std::thread::sleep(slow);
        let mut state = self.now();
        state.claims += 1;
        state.closed |= state.closes_at_claim;
        if state.fails == Some(*message) {
            return Err("the account answered with an error".into());
        }
        if state.removed.contains(from) {
            return Ok(Claimed::Ended);
        }
        let on = state.mailbox == MessagesState::On;
        let mut held = state.held.iter_mut();
        let Some(held) = held.find(|held| held.letter.id == *message) else {
            // It is written down as taken, so a deposit finds it so.
            return Ok(if on {
                Claimed::Taken { asked_back: false }
            } else {
                Claimed::NoMailbox
            });
        };
        if held.letter.written != written {
            return Ok(Claimed::Ended);
        }
        if matches!(held.stands, Stands::Waiting | Stands::Arriving) {
            held.stands = Stands::Taken;
        }
        let claimed = if held.stands == Stands::Taken {
            held.told_back |= held.asked_back;
            Claimed::Taken {
                asked_back: held.asked_back,
            }
        } else {
            Claimed::Ended
        };
        match std::mem::take(&mut state.loses_claim) {
            true => Err("lost".into()),
            false => Ok(claimed),
        }
    }

    fn refuse(
        &self,
        message: &Id,
        reason: RefusalReason,
        moved_to: Option<Id>,
    ) -> Result<bool, String> {
        let mut state = self.now();
        let held = state.held.iter_mut();
        for held in held.filter(|held| held.letter.id == *message) {
            match held.stands {
                Stands::Waiting => held.stands = Stands::Refused,
                Stands::Taken => return Ok(false),
                _ => return Ok(true),
            }
        }
        state.refused.push((*message, reason, moved_to));
        match std::mem::take(&mut state.loses_refusal) {
            true => Err("lost".into()),
            false => Ok(true),
        }
    }
}

/// A core that collects from `account`, visited only by the test.
fn collecting(place: &Place, account: &Account) -> Core {
    collecting_telling(place, account, Default::default())
}

/// The same, with what it tells kept in `sink`.
fn collecting_telling(
    place: &Place,
    account: &Account,
    sink: Arc<crate::events::testing::Recorder>,
) -> Core {
    let core = place.core_telling(sink, "c-1");
    let of = account.clone();
    let mailbox = Mailbox::new(
        Arc::new(account.clone()),
        Box::new(move || !of.now().closed),
    );
    core.has_mailbox(&Arc::new(mailbox));
    if let Some(host) = &core.integrated.notifications {
        host.keeps_not_sent();
    }
    core
}

/// The messages the core told their phone of as not sent.
fn told_not_sent(core: &Core) -> Vec<(String, Why)> {
    let host = core.integrated.notifications.as_ref().unwrap();
    let told = host.told_not_sent().into_iter();
    told.map(|(from, message, _, why)| {
        assert_eq!(from, PHONE);
        (message_id(&message), why)
    })
    .collect()
}

fn visit(core: &Core) -> Duration {
    core.mailbox.get().unwrap().visit(core, taken(core))
}

fn end(core: Core) {
    if let Some(id) = core.live_run("t-1") {
        stop(&core, &id);
    }
}

fn direct(core: &Core, id: &str, message: &str, signed: &Signed) -> Result<(), String> {
    over(Some(PHONE), core, id, message, Some(signed))
}

/// Sends `message` directly as one written after `after`.
fn direct_after(
    core: &Core,
    id: &str,
    message: &str,
    signed: &Signed,
    after: &str,
) -> Result<(), String> {
    over_after(Some(PHONE), core, id, message, Some(signed), Some(after))
}

/// Sends `message` over a connection of the account's device `device`.
fn over(
    device: Option<Id>,
    core: &Core,
    id: &str,
    message: &str,
    signed: Option<&Signed>,
) -> Result<(), String> {
    over_after(device, core, id, message, signed, None)
}

fn over_after(
    device: Option<Id>,
    core: &Core,
    id: &str,
    message: &str,
    signed: Option<&Signed>,
    after: Option<&str>,
) -> Result<(), String> {
    let written = signed.map_or_else(now, |signed| signed.written * 1_000);
    over_written(device, core, id, message, written, signed, after)
}

fn over_written(
    device: Option<Id>,
    core: &Core,
    id: &str,
    message: &str,
    written: u64,
    signed: Option<&Signed>,
    after: Option<&str>,
) -> Result<(), String> {
    crate::caller::from_device(device.map(phone_device), || {
        acting(phone(), || {
            core.integrated_take_in(
                id,
                message,
                "Open a PR",
                &[],
                &[],
                None,
                Some(written),
                signed,
                after,
                None,
            )
        })
    })
}

fn row(core: &Core, message: &str) -> crate::taken::Row {
    taken(core).row(message).unwrap().unwrap()
}

#[test]
fn a_message_left_while_the_computer_was_away_starts_its_session_and_goes_once() {
    let place = Place::new("mail-away");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    assert_eq!(row(&core, M1).sealed, None);
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_under_a_key_not_taken_up_yet_is_kept_until_it_is() {
    let place = Place::new("mail-keys-behind");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    account.now().keys_behind = true;
    visit(&core);
    assert_eq!(row(&core, M1).state, State::Held);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    account.now().keys_behind = false;
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_that_comes_both_ways_goes_once_whichever_is_first() {
    let place = Place::new("mail-both");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let first = account.deposit(M1, "Open a PR", None);
    direct(&core, &id, M1, &first).unwrap();
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    visit(&core);
    assert_eq!(place.given(1).len(), 1);

    let second = account.deposit(M2, "Open a PR", None);
    visit(&core);
    assert_eq!(direct(&core, &id, M2, &second), Err(ALREADY.into()));
    assert_eq!(place.given(2).len(), 2);
    end(core);
}

#[test]
fn a_direct_message_waits_behind_the_one_written_before_it() {
    let place = Place::new("mail-overtake");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    taken(&core).dies_at(Point::AfterClaim);
    visit(&core);
    end(core);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    assert!(place.given(0).is_empty());

    let second = account.deposit(M2, "Open a PR", Some(M1));
    let core = collecting(&place, &account);
    let id = start(&core);
    direct_after(&core, &id, M2, &second, M1).unwrap();
    assert!(place.given(0).is_empty(), "the second went first");
    assert_eq!(state(&core, M2), Some(State::Held));
    visit(&core);
    let given = place.given(2);
    assert_eq!(given.len(), 2);
    assert!(given[0].contains(M1) && given[1].contains(M2), "{given:?}");
    end(core);
}

#[test]
fn a_direct_message_waits_behind_one_whose_claim_is_asked_for() {
    let place = Place::new("mail-claiming");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let first = account.deposit(M1, "Open a PR", None);
    let second = account.deposit(M2, "Open a PR", Some(M1));
    account.now().slow = Duration::from_secs(1);
    std::thread::scope(|threads| {
        let one = threads.spawn(|| direct(&core, &id, M1, &first));
        assert!(until(|| account.now().asking == 1));
        account.now().slow = Duration::ZERO;
        direct_after(&core, &id, M2, &second, M1).unwrap();
        one.join().unwrap().unwrap();
    });
    visit(&core);
    let given = place.given(2);
    assert_eq!(given.len(), 2);
    assert!(given[0].contains(M1) && given[1].contains(M2), "{given:?}");
    end(core);
}

#[test]
fn a_direct_message_goes_once_the_one_before_it_is_taken_back() {
    let place = Place::new("mail-behind-back");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let first = signed(now() / 1_000);
    let second = account.deposit(M2, "Open a PR", Some(M1));
    direct_after(&core, &id, M2, &second, M1).unwrap();
    assert!(matches!(visit(&core), wait if wait <= Duration::from_secs(120)));
    assert!(place.given(0).is_empty());
    crate::caller::from_device(Some(phone_device(PHONE)), || {
        acting(phone(), || {
            core.integrated_take_back(&id, "t-1", M1, &first)
        })
    })
    .unwrap();
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_taken_directly_that_still_waits_in_the_account_is_claimed_and_not_given_again() {
    let place = Place::new("mail-owed");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    account.now().down = true;
    direct(&core, &id, M1, &signed).unwrap();
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    account.now().down = false;
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    assert_eq!(place.given(1).len(), 1);
    assert!(!row(&core, M1).claim.unwrap().owed);
    end(core);
}

#[test]
fn a_direct_message_waits_only_so_long_for_the_account() {
    let place = Place::new("mail-slow");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    account.now().slow = Duration::from_secs(4);
    direct(&core, &id, M1, &signed).unwrap();
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    assert_eq!(place.given(1).len(), 1);
    // The claim goes on, and what it answers is kept.
    assert!(until(|| !row(&core, M1).claim.unwrap().owed));
    end(core);
}

#[test]
fn a_message_taken_back_in_the_account_goes_to_no_agent_by_either_way() {
    let place = Place::new("mail-back");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    account.take_back(M1);
    visit(&core);
    assert_eq!(direct(&core, &id, M1, &signed), Err(LET_GO.into()));
    assert_eq!(state(&core, M1), Some(State::Passed));

    // Taken back after it was written down and before it was claimed.
    let account_ = account.clone();
    account.deposit(M2, "Open a PR", None);
    taken(&core)
        .mailed(&crate::taken::Mailed {
            message: M2,
            session: "t-1",
            signed: &signed,
            sealed: &account_.now().held[1].letter.sealed.0.clone(),
            after: None,
            label: "Pixel",
            parts: &[],
        })
        .unwrap();
    account.take_back(M2);
    visit(&core);
    assert_eq!(state(&core, M2), Some(State::Passed));
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn a_crash_at_any_moment_neither_loses_a_message_nor_gives_it_twice() {
    for point in [
        Point::AfterMailed,
        Point::AfterClaim,
        Point::AfterClaimed,
        Point::BeforeHanding,
        Point::AfterHanding,
        Point::BeforeGiven,
        Point::AfterGiven,
    ] {
        let place = Place::new(&format!("mail-crash-{point:?}"));
        let account = Account::new();
        account.deposit(M1, "Open a PR", None);
        let core = collecting(&place, &account);
        taken(&core).dies_at(point);
        visit(&core);
        assert!(until(|| taken(&core).dead()), "{point:?} is never reached");
        end(core);
        // Only one that ended after the agent said so had handed it over,
        // and the harness's history has what the agent read.
        let gave = matches!(point, Point::BeforeGiven | Point::AfterGiven);
        assert_eq!(place.given(0).len(), usize::from(gave), "{point:?}");
        match gave {
            true => place.history(&[(M1, "Open a PR", now())]),
            false => place.history(&[]),
        }

        let core = collecting(&place, &account);
        visit(&core);
        assert!(
            until(|| state(&core, M1) == Some(State::Given)),
            "{point:?}"
        );
        visit(&core);
        assert_eq!(place.given(1).len(), 1, "{point:?}");
        assert_eq!(account.stands(M1), Some(Stands::Taken));
        end(core);
    }
}

#[test]
fn messages_go_in_the_order_their_phone_wrote_them_whatever_order_they_are_listed_in() {
    let place = Place::new("mail-order");
    let account = Account::new();
    let at = now() / 1_000;
    account.deposit_at(M3, "three", Some(M1), at, "t-1");
    account.deposit_at(M1, "one", Some(M2), at, "t-1");
    account.deposit_at(M2, "two", None, at, "t-1");
    let core = collecting(&place, &account);
    visit(&core);
    let given = place.given(3);
    let order: Vec<_> = [M2, M1, M3]
        .iter()
        .map(|id| given.iter().position(|line| line.contains(id)).unwrap())
        .collect();
    assert_eq!(order, [0, 1, 2], "{given:?}");
    end(core);
}

#[test]
fn a_message_waits_a_little_for_one_before_it_that_never_came() {
    let place = Place::new("mail-missing");
    let account = Account::new();
    account.deposit(M2, "two", Some(M1));
    let core = collecting(&place, &account);
    let soon = visit(&core);
    assert!(soon <= Duration::from_secs(120), "{soon:?}");
    assert_eq!(account.stands(M2), Some(Stands::Waiting));
    assert_eq!(state(&core, M2), Some(State::Held));
    taken(&core).age(M2, Duration::from_secs(121));
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_of_a_removed_phone_or_one_whose_keys_are_gone_is_never_given() {
    let place = Place::new("mail-removed");
    let account = Account::new();
    let core = collecting(&place, &account);
    account.now().phone = Phone::Gone;
    account.deposit(M1, "Open a PR", None);
    visit(&core);
    assert!(taken(&core).row(M1).unwrap().is_none());
    account.now().held.clear();

    // Removed after its message was written down here.
    account.now().phone = Phone::Allowed("Pixel".into());
    account.deposit(M2, "Open a PR", Some(M3));
    visit(&core);
    account.now().phone = Phone::Withheld;
    taken(&core).age(M2, Duration::from_secs(121));
    visit(&core);
    assert_eq!(state(&core, M2), Some(State::Held));
    account.now().phone = Phone::Gone;
    visit(&core);
    assert_eq!(state(&core, M2), Some(State::Passed));

    account.now().phone = Phone::Allowed("Pixel".into());
    account.now().held.clear();
    account.now().opens = false;
    account.deposit(M3, "Open a PR", None);
    visit(&core);
    assert_eq!(state(&core, M3), Some(State::Passed));
    assert!(place.given(0).is_empty());
    assert_eq!(account.now().claims, 0);
}

#[test]
fn a_message_of_another_time_or_listed_again_is_not_taken() {
    let place = Place::new("mail-replay");
    let account = Account::new();
    let at = now() / 1_000;
    let day = 24 * 60 * 60;
    account.deposit_at(M1, "old", None, at - 3 * day, "t-1");
    account.deposit_at(M2, "ahead", None, at + 2 * day, "t-1");
    account.deposit_at(M3, "Open a PR", None, at - 3 * day + 600, "t-1");
    let core = collecting(&place, &account);
    visit(&core);
    assert!(place.given(1)[0].contains(M3));
    assert!(until(|| state(&core, M3) == Some(State::Given)));
    // The server lists it as if nobody had taken it.
    account.now().held[2].stands = Stands::Waiting;
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(taken(&core).row(M1), Ok(None));
    assert_eq!(taken(&core).row(M2), Ok(None));
    end(core);
}

#[test]
fn a_message_to_a_session_that_cannot_start_stays_in_the_account() {
    let place = Place::new("mail-no-start");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    std::fs::rename(&place.project, place.home.join("away")).unwrap();
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    assert_eq!(account.now().claims, 0);
    // Once the session runs, however it was started, it goes there.
    std::fs::rename(place.home.join("away"), &place.project).unwrap();
    start(&core);
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_to_a_session_no_longer_here_is_refused_only_after_a_while() {
    let place = Place::new("mail-gone");
    let account = Account::new();
    account.deposit_at(M1, "Open a PR", None, now() / 1_000, "t-9");
    let core = collecting(&place, &account);
    visit(&core);
    assert!(account.now().refused.is_empty());
    core.mailbox
        .get()
        .unwrap()
        .missing_for(M1, Duration::from_secs(601));
    visit(&core);
    assert_eq!(
        account.now().refused,
        [(id(M1), RefusalReason::SessionGone, None)]
    );
    assert_eq!(row(&core, M1).state, State::Refused);
    assert_eq!(told_not_sent(&core), [(M1.into(), Why::SessionGone)]);
}

#[test]
fn a_message_only_written_down_here_is_told_as_still_the_accounts() {
    let place = Place::new("mail-unclaimed");
    let account = Account::new();
    let core = collecting(&place, &account);
    // It waits for one before it that is not here.
    account.deposit(M1, "Open a PR", Some(M3));
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Held));
    assert_eq!(account.now().claims, 0);
    assert_eq!(waits(&core, M1), Some(Waits::Claim));
    taken(&core).age(M1, Duration::from_secs(121));
    visit(&core);
    assert_eq!(account.now().claims, 1);
    assert_ne!(waits(&core, M1), Some(Waits::Claim));
    end(core);
}

#[test]
fn an_account_without_a_mailbox_is_asked_once_and_nothing_else_is_done() {
    let place = Place::new("mail-off");
    let account = Account::new();
    account.now().mailbox = MessagesState::Off;
    let core = collecting(&place, &account);
    for _ in 0..3 {
        assert_eq!(visit(&core), Duration::from_secs(60 * 60));
    }
    let id = start(&core);
    sends(&core, &id, M1, Some(now())).unwrap();
    assert_eq!(place.given(1).len(), 1);
    visit(&core);
    let state = account.now();
    assert_eq!((state.asked, state.listed, state.claims), (1, 0, 0));
    drop(state);
    end(core);
}

#[test]
fn a_message_asked_back_after_it_was_taken_is_taken_from_the_queue() {
    let place = Place::new("mail-asked");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    // It waits here for a run that ended before it was handed over.
    taken(&core).dies_at(Point::BeforeHanding);
    let _ = direct(&core, &id, M1, &signed);
    end(core);
    account.take_back(M1);
    let core = collecting(&place, &account);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert!(place.given(0).is_empty());
    assert!(account.now().held[0].told_back);
}

#[test]
fn a_take_back_the_account_answers_too_late_ends_only_what_the_agent_has_not_got() {
    for busy in [false, true] {
        let place = Place::new(&format!("mail-late-back-{busy}"));
        let account = Account::new();
        let core = collecting(&place, &account);
        let id = start(&core);
        if busy {
            place.keeps_busy();
            sends(&core, &id, M2, Some(now())).unwrap();
            assert!(until(|| works(&core, &id)));
        }
        let before = usize::from(busy);
        assert_eq!(place.given(before).len(), before);
        let signed = account.deposit(M1, "Open a PR", None);
        account.take_back(M1);
        account.now().slow = Duration::from_secs(3);
        direct(&core, &id, M1, &signed).unwrap();
        assert!(until(|| account.now().claims == 1));
        // The claim is owed until a visit has seen to the message.
        assert!(row(&core, M1).claim.unwrap().owed);
        account.now().slow = Duration::ZERO;
        visit(&core);
        assert!(!row(&core, M1).claim.unwrap().owed);
        place.rests();
        // The agent had the one it was free to take, and the phone is told
        // so. The other waited behind the turn.
        assert_eq!(place.given(1).len(), 1);
        assert_eq!(place.given(1)[0].contains(M1), !busy);
        let told = if busy { State::Passed } else { State::Given };
        assert!(until(|| state(&core, M1) == Some(told)));
        assert_eq!(take_back(&core, &id, M1, &signed).is_ok(), busy);
        end(core);
    }
}

#[test]
fn a_claimed_message_of_a_phone_removed_since_starts_nothing() {
    let place = Place::new("mail-removed-claimed");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    taken(&core).dies_at(Point::AfterClaimed);
    visit(&core);
    end(core);
    let core = collecting(&place, &account);
    account.now().phone = Phone::Gone;
    visit(&core);
    assert_eq!(core.live_run("t-1"), None);
    assert_eq!(state(&core, M1), Some(State::Passed));
}

/// Leaves `message` of the phone `from` as a process that ended between the
/// claim and the handover does.
fn claimed(core: &Core, message: &str, from: Id) {
    let signed = Signed {
        from: from.to_string(),
        written: now() / 1_000,
    };
    let mail = crate::taken::Mailed {
        message,
        session: "t-1",
        signed: &signed,
        sealed: b"sealed",
        after: None,
        label: "Pixel",
        parts: &[],
    };
    taken(core).mailed(&mail).unwrap();
    let body = crate::taken::Body {
        user_request: None,
        text: "Open a PR".into(),
        images: vec![],
        answering: vec![],
        by: phone().unwrap(),
    };
    taken(core).claimed(message, "claude", Some(&body)).unwrap();
}

/// How the windows see the message in the session's run.
fn seen(core: &Core, id: &str, message: &str) -> Option<serde_json::Value> {
    let snapshot = crate::integrated::snapshot(&core.integrated, id).unwrap();
    let snapshot = serde_json::to_value(snapshot).unwrap();
    let messages = snapshot["messages"].as_array().unwrap();
    messages
        .iter()
        .find(|told| told["message"] == message)
        .cloned()
}

fn waits(core: &Core, message: &str) -> Option<Waits> {
    let said = core
        .integrated_taken("t-1", &[message.to_string()])
        .unwrap();
    said.waits.get(message).copied()
}

#[test]
fn a_session_started_by_hand_is_not_given_the_claimed_message_of_a_removed_phone() {
    let place = Place::new("mail-by-hand");
    let account = Account::new();
    let core = collecting(&place, &account);
    claimed(&core, M1, PHONE);
    account.now().removed.push(PHONE);
    let id = start(&core);
    // Asked before the mailbox was visited, the phone's own question gives
    // it to nobody either.
    assert_eq!(state(&core, M1), Some(State::Held));
    assert_eq!(waits(&core, M1), Some(Waits::Account));
    core.hand_over_left(&id);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Passed));
    let told = seen(&core, &id, M1).unwrap();
    assert_eq!(told["state"], "dropped");
    assert_eq!(told["error"], "the phone it came from was removed");
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn of_two_phones_with_messages_in_a_session_only_the_one_not_removed_has_its_given() {
    for (first, second) in [(PHONE, OTHER), (OTHER, PHONE)] {
        let place = Place::new(&format!("mail-two-phones-{}", first == PHONE));
        let account = Account::new();
        let core = collecting(&place, &account);
        claimed(&core, M1, first);
        claimed(&core, M2, second);
        account.now().removed.push(OTHER);
        let (stays, goes) = if first == PHONE { (M2, M1) } else { (M1, M2) };
        visit(&core);
        let given = place.given(1);
        assert!(given.len() == 1 && given[0].contains(goes), "{given:?}");
        assert_eq!(state(&core, stays), Some(State::Passed));
        end(core);
    }
}

#[test]
fn a_claimed_message_left_by_a_crash_waits_for_the_account_and_says_so() {
    let place = Place::new("mail-unreachable");
    let account = Account::new();
    let core = collecting(&place, &account);
    claimed(&core, M1, PHONE);
    account.now().down = true;
    let id = start(&core);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Held));
    assert_eq!(waits(&core, M1), Some(Waits::Account));
    let told = seen(&core, &id, M1).unwrap();
    assert_eq!(
        (&told["state"], &told["waits"]),
        (&"queued".into(), &"account".into())
    );
    assert!(place.given(0).is_empty());

    // It can be reached, and withholds a removal of some phone.
    account.now().down = false;
    account.now().phone = Phone::Withheld;
    visit(&core);
    assert_eq!(waits(&core, M1), Some(Waits::Account));
    assert!(place.given(0).is_empty());

    account.now().phone = Phone::Allowed("Pixel".into());
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(waits(&core, M1), None);
    assert!(until(
        || seen(&core, &id, M1).is_none_or(|told| told.get("waits").is_none())
    ));
    end(core);
}

#[test]
fn a_message_that_waits_for_the_account_can_be_taken_back() {
    let place = Place::new("mail-waits-back");
    let account = Account::new();
    let core = collecting(&place, &account);
    claimed(&core, M1, PHONE);
    account.now().down = true;
    let id = start(&core);
    assert!(seen(&core, &id, M1).is_some());
    core.integrated_withdraw(&id, M1).unwrap();
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert_eq!(seen(&core, &id, M1), None);
    end(core);
}

#[test]
fn a_message_its_phone_sends_again_itself_needs_no_account() {
    let place = Place::new("mail-direct-again");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    taken(&core).dies_at(Point::BeforeHanding);
    let _ = direct(&core, &id, M1, &signed);
    end(core);
    let core = collecting(&place, &account);
    account.now().down = true;
    let id = start(&core);
    assert!(place.given(0).is_empty());
    direct(&core, &id, M1, &signed).unwrap();
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_direct_message_left_waiting_is_checked_once_its_phone_is_gone() {
    let place = Place::new("mail-direct-left");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    taken(&core).dies_at(Point::BeforeHanding);
    let _ = direct(&core, &id, M1, &signed);
    end(core);
    let core = collecting(&place, &account);
    account.now().removed.push(PHONE);
    start(&core);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn a_message_another_device_signed_is_refused_over_the_connection_of_this_one() {
    let place = Place::new("mail-not-its-own");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    for connected in [Some(OTHER), None] {
        let sent = over(connected, &core, &id, M1, Some(&signed));
        assert_eq!(sent, Err(NOT_ITS_OWN.into()));
    }
    assert!(taken(&core).row(M1).unwrap().is_none());
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    assert!(place.given(0).is_empty());
    direct(&core, &id, M1, &signed).unwrap();
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

/// A process that ended as a message the mailbox knows nothing of came in
/// over a connection of `device`.
fn ended_unsigned(place: &Place, account: &Account, device: Option<Id>) {
    let core = collecting(place, account);
    let id = start(&core);
    taken(&core).dies_at(Point::BeforeHanding);
    let _ = over(device, &core, &id, M1, None);
    assert!(until(|| taken(&core).dead()));
    end(core);
}

#[test]
fn a_message_the_mailbox_does_not_know_is_checked_as_any_other_after_a_crash() {
    for mailbox in [MessagesState::On, MessagesState::Off] {
        let place = Place::new(&format!("mail-unsigned-{mailbox:?}"));
        let account = Account::new();
        account.now().mailbox = mailbox;
        ended_unsigned(&place, &account, Some(PHONE));

        // Nothing is started for it: its phone starts the session itself.
        let core = collecting(&place, &account);
        visit(&core);
        assert_eq!(core.live_run("t-1"), None);
        account.now().down = true;
        let id = start(&core);
        visit(&core);
        assert_eq!(waits(&core, M1), Some(Waits::Account));
        assert_eq!(seen(&core, &id, M1).unwrap()["waits"], "account");
        assert!(place.given(0).is_empty());

        account.now().down = false;
        visit(&core);
        assert_eq!(place.given(1).len(), 1);
        end(core);
    }
}

#[test]
fn a_message_the_mailbox_does_not_know_of_a_phone_removed_since_is_never_given() {
    let place = Place::new("mail-unsigned-removed");
    let account = Account::new();
    ended_unsigned(&place, &account, Some(PHONE));
    let core = collecting(&place, &account);
    account.now().removed.push(PHONE);
    let id = start(&core);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert_eq!(seen(&core, &id, M1).unwrap()["error"], REMOVED);
    assert!(place.given(0).is_empty());
    end(core);
}

/// Whether the windows were told that `message` was dropped as its phone
/// was removed.
fn told_removed(sink: &crate::events::testing::Recorder, message: &str) -> bool {
    let events = sink.events.lock().unwrap();
    let mut told = events.iter().map(|(_, event)| event.to_string());
    told.any(|event| event.contains(message) && event.contains(REMOVED))
}

/// A run in a turn that has the direct message [`M2`] waiting for its end.
fn waits_behind_a_turn(
    place: &Place,
    account: &Account,
    sink: Arc<crate::events::testing::Recorder>,
) -> (Core, String) {
    let core = collecting_telling(place, account, sink);
    visit(&core);
    place.keeps_busy();
    let id = start(&core);
    let first = account.deposit(M1, "Open a PR", None);
    direct(&core, &id, M1, &first).unwrap();
    assert!(until(|| works(&core, &id)));
    let second = account.deposit(M2, "Open a PR", None);
    direct(&core, &id, M2, &second).unwrap();
    let waits = [Some(State::Held), Some(State::Handing)];
    assert!(waits.contains(&state(&core, M2)));
    (core, id)
}

fn expire_and_wait(core: &Core, sink: &crate::events::testing::Recorder, id: &str) {
    crate::integrated::expire(&core.integrated, id).unwrap();
    assert!(until(|| sink.events.lock().unwrap().iter().any(
        |(_, event)| { event["id"] == id && event["type"] == "ended" && event["stopped"] != true }
    )));
}

#[test]
fn idle_expiry_keeps_alerts_until_the_held_row_is_gone() {
    for finished in [true, false] {
        let place = Place::new("mail-idle-alert");
        let sink = Arc::new(crate::events::testing::Recorder::default());
        let core = place.core_telling(Arc::clone(&sink), "c-1");
        let id = start(&core);
        let host = core.integrated.notifications.as_ref().unwrap();
        if finished {
            core.integrated_send(&id, M1, "Go on", &[], &[]).unwrap();
            core.integrated.hears(&id, &format!("start {M1}"));
            core.integrated.hears(&id, "end");
            assert!(until(|| host.unseen("t-1").unwrap()["turn"].is_number()));
        } else {
            host.conduct(&id, "t-1", "ask", "Continue?").unwrap();
            assert_eq!(
                host.unseen("t-1").unwrap()["requests"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
        }
        let unseen = host.unseen("t-1").unwrap();
        expire_and_wait(&core, &sink, &id);
        for _ in 0..2 {
            let rows = core.sessions_held();
            assert!(rows[0].run.is_none() && rows[0].waits.is_none());
            host.reconcile(&rows).unwrap();
            assert_eq!(host.unseen("t-1").unwrap(), unseen);
        }
        host.reconcile(&[]).unwrap();
        assert_eq!(
            host.unseen("t-1").unwrap(),
            serde_json::json!({"requests":[],"turn":null})
        );
    }
}

#[test]
fn idle_expiry_wakes_the_mailbox_for_a_queued_message() {
    let place = Place::new("mail-idle-expiry");
    let account = Account::new();
    let sink = Arc::new(crate::events::testing::Recorder::default());
    let core = collecting_telling(&place, &account, Arc::clone(&sink));
    visit(&core);
    let id = start(&core);
    core.integrated.hears(&id, "start first");
    let second = account.deposit(M2, "Open a PR", None);
    direct(&core, &id, M2, &second).unwrap();
    assert_eq!(state(&core, M2), Some(State::Held));
    let mailbox = core.mailbox.get().unwrap();
    mailbox.was_told();
    expire_and_wait(&core, &sink, &id);
    assert!(until(|| mailbox.was_told()));
    visit(&core);
    assert!(until(|| state(&core, M2) == Some(State::Given)));
    end(core);
}

#[test]
fn a_requested_stop_drops_queued_phone_messages_before_the_next_visit() {
    let place = Place::new("mail-requested-stop");
    let account = Account::new();
    let (core, id) = waits_behind_a_turn(&place, &account, Arc::default());
    crate::integrated::stop_selected(&core.integrated, vec![id]);
    place.rests();
    assert_eq!(state(&core, M2), Some(State::Passed));
    visit(&core);
    assert!(core.live_run("t-1").is_none());
    assert_eq!(place.given(1).len(), 1);
}

#[test]
fn a_message_waiting_behind_a_turn_is_dropped_where_its_phone_was_removed_meanwhile() {
    type Ends = fn(&Place, &Core, &str);
    let ends: [(&str, Ends); 3] = [
        ("turn", |place, _, _| place.rests()),
        ("now", |_, core, id| {
            let _ = core.integrated_send_now(id);
        }),
        ("visit", |_, core, _| {
            visit(core);
        }),
    ];
    for (name, ends) in ends {
        let place = Place::new(&format!("mail-queued-removed-{name}"));
        let account = Account::new();
        let sink = Arc::new(crate::events::testing::Recorder::default());
        let (core, id) = waits_behind_a_turn(&place, &account, Arc::clone(&sink));
        account.now().removed.push(PHONE);
        ends(&place, &core, &id);
        assert!(until(|| state(&core, M2) == Some(State::Passed)), "{name}");
        assert!(until(|| told_removed(&sink, M2)));
        place.rests();
        // One of the computer's own goes on after it.
        core.integrated_send(&id, M3, "Go on", &[], &[]).unwrap();
        let given = place.given(2);
        assert_eq!(given.len(), 2, "{name}: {given:?}");
        assert!(given[1].contains(M3), "{name}: {given:?}");
        end(core);
    }
}

#[test]
fn a_collected_message_waiting_behind_a_turn_is_dropped_where_its_phone_was_removed_just_after() {
    let place = Place::new("mail-queued-collected");
    let account = Account::new();
    let core = collecting(&place, &account);
    place.keeps_busy();
    let id = start(&core);
    let first = account.deposit(M1, "Open a PR", None);
    direct(&core, &id, M1, &first).unwrap();
    assert!(until(|| works(&core, &id)));
    // The account vouches for the phone as the message is put in the queue.
    account.deposit(M2, "Open a PR", None);
    visit(&core);
    assert_eq!(account.stands(M2), Some(Stands::Taken));
    account.now().removed.push(PHONE);
    place.rests();
    assert!(until(|| state(&core, M2) == Some(State::Passed)));
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_of_a_phone_removed_as_the_session_starts_for_it_is_not_given() {
    let place = Place::new("mail-removed-starting");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    taken(&core).dies_at(Point::AfterClaimed);
    visit(&core);
    end(core);
    let core = collecting(&place, &account);
    account.now().leaving.push(PHONE);
    visit(&core);
    assert!(core.live_run("t-1").is_some());
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn a_message_in_the_agents_own_queue_is_taken_back_where_its_phone_was_removed() {
    for now in [false, true] {
        let place = Place::new(&format!("mail-own-queue-{now}"));
        std::fs::write(place.project.join("queues"), "").unwrap();
        let account = Account::new();
        let (core, id) = waits_behind_a_turn(&place, &account, Default::default());
        account.now().removed.push(PHONE);
        if now {
            let _ = core.integrated_send_now(&id);
        } else {
            visit(&core);
        }
        assert!(until(|| state(&core, M2) == Some(State::Passed)), "{now}");
        place.rests();
        end(core);
    }
}

#[test]
fn a_message_waiting_behind_a_turn_goes_once_the_account_vouches_for_its_phone() {
    let place = Place::new("mail-queued-kept");
    let account = Account::new();
    let (core, _) = waits_behind_a_turn(&place, &account, Default::default());
    place.rests();
    assert_eq!(place.given(2).len(), 2);
    end(core);

    // One that gives no answer holds up nothing else.
    let place = Place::new("mail-queued-away");
    let account = Account::new();
    let (core, run) = waits_behind_a_turn(&place, &account, Default::default());
    core.integrated_send(&run, M3, "Go on", &[], &[]).unwrap();
    account.now().down = true;
    place.rests();
    let given = place.given(2);
    assert!(given[1].contains(M3), "{given:?}");
    assert_eq!(state(&core, M2), Some(State::Held));
    assert_eq!(seen(&core, &run, M2).unwrap()["waits"], "account");
    account.now().down = false;
    visit(&core);
    let given = place.given(3);
    assert!(given[2].contains(M2), "{given:?}");
    end(core);
}

#[test]
fn a_message_behind_a_turn_asks_nothing_of_an_account_without_a_mailbox() {
    let place = Place::new("mail-queued-off");
    let account = Account::new();
    account.now().mailbox = MessagesState::Off;
    let core = collecting(&place, &account);
    visit(&core);
    place.keeps_busy();
    let id = start(&core);
    over(Some(PHONE), &core, &id, M1, None).unwrap();
    assert!(until(|| works(&core, &id)));
    over(Some(PHONE), &core, &id, M2, None).unwrap();
    account.now().down = true;
    place.rests();
    assert_eq!(place.given(2).len(), 2);
    end(core);
}

#[test]
fn a_message_that_came_by_no_account_is_handed_over_without_asking_it() {
    let place = Place::new("mail-no-account");
    let account = Account::new();
    ended_unsigned(&place, &account, None);
    let core = collecting(&place, &account);
    account.now().down = true;
    start(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_kept_without_its_sender_is_not_known_and_never_given() {
    // Whether the session starts first or its phone asks first.
    for starts in [true, false] {
        let place = Place::new(&format!("mail-of-nobody-{starts}"));
        let account = Account::new();
        ended_unsigned(&place, &account, Some(PHONE));
        let core = collecting(&place, &account);
        taken(&core).forget_sender(M1);
        if starts {
            let id = start(&core);
            let told = seen(&core, &id, M1).unwrap();
            assert_eq!(
                (&told["state"], &told["error"]),
                (&"dropped".into(), &OF_NOBODY.into())
            );
        }
        assert_eq!(state(&core, M1), Some(State::Unknown));
        if !starts {
            start(&core);
        }
        visit(&core);
        assert!(place.given(0).is_empty());
        end(core);
    }
}

#[test]
fn a_message_kept_without_its_sender_is_its_phones_once_that_sends_it_again() {
    let place = Place::new("mail-of-nobody-again");
    let account = Account::new();
    ended_unsigned(&place, &account, Some(PHONE));
    let core = collecting(&place, &account);
    taken(&core).forget_sender(M1);
    account.deposit(M1, "Open a PR", None);
    visit(&core);
    // The words are those the mailbox had, which its phone signed.
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    end(core);
}

#[test]
fn the_words_that_wait_are_always_of_the_device_the_row_names() {
    let place = Place::new("mail-other-device");
    let account = Account::new();
    ended_unsigned(&place, &account, Some(OTHER));
    let core = collecting(&place, &account);
    let id = start(&core);
    // The phone signed in again since, as another device of the account.
    taken(&core).dies_at(Point::BeforeHanding);
    let _ = over(Some(PHONE), &core, &id, M1, None);
    end(core);
    let core = collecting(&place, &account);
    account.now().removed.push(OTHER);
    start(&core);
    visit(&core);
    assert_eq!(place.given(1).len(), 1);

    // One the mailbox has is of the device that signed it.
    claimed(&core, M2, OTHER);
    let id = core.live_run("t-1").unwrap();
    assert_eq!(over(Some(PHONE), &core, &id, M2, None), Err(ALREADY.into()));
    end(core);
}

#[test]
fn the_device_list_says_whether_messages_are_collected_here() {
    let place = Place::new("mail-marks");
    let account = Account::new();
    let core = collecting(&place, &account);
    let mailbox = core.mailbox.get().unwrap();
    visit(&core);
    visit(&core);
    assert_eq!(account.now().marks, [Collects::All]);
    // Closed to other devices, and open again.
    mailbox.rests(&core, taken(&core));
    mailbox.rests(&core, taken(&core));
    visit(&core);
    assert_eq!(
        account.now().marks,
        [Collects::All, Collects::Nothing, Collects::All]
    );
    // Signed in again, it is another device.
    account.now().me = OTHER;
    visit(&core);
    assert_eq!(account.now().marks.len(), 4);

    let account = Account::new();
    account.now().mailbox = MessagesState::Off;
    let core = collecting(&Place::new("mail-marks-off"), &account);
    visit(&core);
    core.mailbox.get().unwrap().rests(&core, taken(&core));
    assert!(account.now().marks.is_empty());
}

#[test]
fn a_feed_that_says_when_something_waits_is_read_in_place_of_the_mailbox() {
    let place = Place::new("mail-fed");
    let account = Account::new();
    let core = collecting(&place, &account);
    assert_eq!(visit(&core), Duration::from_secs(5 * 60));
    core.mailbox.get().unwrap().feed_read(false);
    assert_eq!(visit(&core), Duration::from_secs(60 * 60));
}

/// What a phone says over its connection, which is gone from the hub by
/// the time its last request is read.
struct Leaving {
    says: std::collections::VecDeque<String>,
    hub: Arc<crate::hub::Hub>,
    now: std::io::Cursor<Vec<u8>>,
}

impl std::io::Read for Leaving {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let left = std::io::BufRead::fill_buf(self)?;
        let count = left.len().min(into.len());
        into[..count].copy_from_slice(&left[..count]);
        std::io::BufRead::consume(self, count);
        Ok(count)
    }
}

impl std::io::BufRead for Leaving {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.now.position() == self.now.get_ref().len() as u64 {
            let next = self.says.pop_front().unwrap_or_default();
            if self.says.is_empty() {
                self.hub.leave(1);
            }
            self.now = std::io::Cursor::new(next.into_bytes());
        }
        self.now.fill_buf()
    }

    fn consume(&mut self, count: usize) {
        self.now.consume(count);
    }
}

#[test]
fn a_message_of_a_phone_that_left_as_it_was_read_is_still_that_phones() {
    let place = Place::new("mail-left-mid-request");
    let account = Account::new();
    let core = Arc::new(collecting(&place, &account));
    let id = start(&core);
    taken(&core).dies_at(Point::BeforeHanding);
    let hub = crate::hub::Hub::new(crate::hub::Limits::default());
    let served = crate::served::Served::desktop(Arc::clone(&core), Arc::clone(&hub));
    let says = [
        serde_json::json!({"id": 1, "method": "hello", "params": {
            "protocol": [1, crate::protocol::PROTOCOL], "client": "p-1", "label": "phone",
        }}),
        serde_json::json!({"id": 2, "method": "integrated_send", "params": {
            "id": id, "message": M1, "text": "Open a PR", "written": now(),
        }}),
    ];
    let phone = Leaving {
        says: says.iter().map(|said| format!("{said}\n")).collect(),
        hub: Arc::clone(&hub),
        now: Default::default(),
    };
    let client = served.client_of(
        phone,
        Box::new(std::io::sink()),
        None,
        Some(phone_device(PHONE)),
    );
    assert_eq!(client, Some(1));
    assert_eq!(hub.attached(), 0);
    assert!(until(|| taken(&core).dead()));
    stop(&core, &id);

    let core = collecting(&place, &account);
    assert_eq!(
        row(&core, M1).sender,
        crate::taken::Sender::Device(PHONE.to_string())
    );
    account.now().removed.push(PHONE);
    start(&core);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn a_direct_message_that_came_to_its_end_in_the_account_goes_to_no_agent() {
    let place = Place::new("mail-ended");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    for (message, stands) in [(M1, Stands::Expired), (M2, Stands::Refused)] {
        let days = 2 * 24 * 60 * 60;
        let signed = account.deposit_at(message, "Open a PR", None, now() / 1_000 - days, "t-1");
        account.now().held.last_mut().unwrap().stands = stands;
        assert_eq!(
            direct(&core, &id, message, &signed),
            Err(LET_GO.into()),
            "{stands:?}"
        );
        assert_eq!(state(&core, message), Some(State::Passed));
    }
    // The account has another message by that id.
    let mut signed = account.deposit(M3, "Open a PR", None);
    signed.written -= 1;
    assert_eq!(direct(&core, &id, M3, &signed), Err(LET_GO.into()));
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn a_direct_message_goes_on_while_the_mailbox_is_off() {
    let place = Place::new("mail-off-direct");
    let account = Account::new();
    account.now().mailbox = MessagesState::Off;
    let core = collecting(&place, &account);
    let id = start(&core);
    direct(&core, &id, M1, &signed(now() / 1_000)).unwrap();
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_written_down_waits_while_the_mailbox_is_off() {
    let place = Place::new("mail-off-waits");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    taken(&core).dies_at(Point::AfterMailed);
    visit(&core);
    end(core);
    let core = collecting(&place, &account);
    let held = std::mem::take(&mut account.now().held);
    account.now().mailbox = MessagesState::Off;
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Held));
    assert!(place.given(0).is_empty());
    account.now().held = held;
    account.now().mailbox = MessagesState::On;
    end(core);
    let core = collecting(&place, &account);
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_asked_back_before_its_claim_is_made_again_goes_to_no_agent() {
    // Whether the message came by the mailbox, or directly as well.
    for direct_ in [false, true] {
        let place = Place::new(&format!("mail-claim-again-{direct_}"));
        let account = Account::new();
        let signed = account.deposit(M1, "Open a PR", None);
        let core = collecting(&place, &account);
        taken(&core).dies_at(Point::AfterClaim);
        visit(&core);
        end(core);
        assert_eq!(account.stands(M1), Some(Stands::Taken));

        let core = collecting(&place, &account);
        account.take_back(M1);
        // The phone asked after this visit's listing, which the service
        // shows as one it was told of.
        account.now().held[0].told_back = true;
        if direct_ {
            let id = start(&core);
            assert_eq!(direct(&core, &id, M1, &signed), Err(LET_GO.into()));
        }
        visit(&core);
        assert_eq!(state(&core, M1), Some(State::Passed));
        assert!(place.given(0).is_empty());
        end(core);
    }
}

/// When a message was written that has just waited too long.
fn three_days_ago() -> u64 {
    now() / 1_000 - 3 * 24 * 60 * 60
}

#[test]
fn a_message_claimed_before_a_crash_is_not_given_once_it_is_three_days_old() {
    for claimed in [true, false] {
        let place = Place::new(&format!("mail-old-claim-{claimed}"));
        let account = Account::new();
        let old = three_days_ago();
        account.deposit_at(M1, "Open a PR", None, old + 600, "t-1");
        let core = collecting(&place, &account);
        taken(&core).dies_at(if claimed {
            Point::AfterClaim
        } else {
            Point::AfterMailed
        });
        visit(&core);
        end(core);

        // The ten minutes go by, and the account ends what nobody claimed.
        let core = collecting(&place, &account);
        taken(&core).signed_at(M1, old);
        account.now().held[0].letter.written = old;
        if !claimed {
            account.now().held[0].stands = Stands::Expired;
        }
        visit(&core);
        assert!(place.given(0).is_empty());
        assert_eq!(state(&core, M1), Some(State::Passed));
        // The phone knows itself when the account lets one go.
        let told = claimed.then(|| (M1.to_string(), Why::Waited));
        assert_eq!(told_not_sent(&core), Vec::from_iter(told));
        end(core);
    }
}

#[test]
fn a_message_that_waited_here_for_three_days_is_dropped_and_starts_nothing() {
    for runs in [true, false] {
        let place = Place::new(&format!("mail-old-here-{runs}"));
        let account = Account::new();
        let core = collecting(&place, &account);
        claimed(&core, M1, PHONE);
        taken(&core).signed_at(M1, three_days_ago());
        let id = runs.then(|| start(&core));
        visit(&core);
        assert_eq!(state(&core, M1), Some(State::Passed));
        assert_eq!(told_not_sent(&core), [(M1.into(), Why::Waited)]);
        if let Some(id) = id {
            let told = seen(&core, &id, M1).unwrap();
            assert_eq!(told["state"], "dropped");
            assert_eq!(told["error"], "it waited for more than 3 days");
        } else {
            assert!(core.live_run("t-1").is_none());
        }
        assert!(place.given(0).is_empty());
        end(core);
    }
}

#[test]
fn a_direct_message_that_waited_on_its_phone_for_three_days_is_not_taken() {
    let place = Place::new("mail-old-direct");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    // The account can't be asked, so its age alone decides.
    account.now().down = true;
    let old = signed(three_days_ago());
    let too_old = || Err("the message is too old to be taken".to_string());
    assert_eq!(direct(&core, &id, M1, &old), too_old());
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert_eq!(direct(&core, &id, M1, &old), Err(LET_GO.into()));
    assert!(place.given(0).is_empty());

    let nearly = signed(three_days_ago() + 600);
    assert_eq!(direct(&core, &id, M2, &nearly), Ok(()));
    assert!(place.given(1)[0].contains(M2));
    end(core);
}

#[test]
fn a_direct_message_is_as_old_as_the_earlier_of_the_times_it_names() {
    let place = Place::new("mail-old-ahead");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    account.now().down = true;
    let send = |message: &str, written: u64, signed: &Signed| {
        let written = written * 1_000;
        over_written(
            Some(PHONE),
            &core,
            &id,
            message,
            written,
            Some(signed),
            None,
        )
    };
    // No phone's clock is taken to be a week ahead.
    let today = now() / 1_000;
    let ahead = signed(today + 7 * 24 * 60 * 60);
    assert!(send(M1, today, &ahead).is_err());
    assert_eq!(state(&core, M1), None);
    // Signed a little ahead, and written three days ago.
    let ahead = signed(today + 60 * 60);
    assert_eq!(
        send(M2, three_days_ago(), &ahead),
        Err("the message is too old to be taken".into())
    );
    assert!(place.given(0).is_empty());
    assert_eq!(send(M3, today, &ahead), Ok(()));
    assert!(place.given(1)[0].contains(M3));
    end(core);
}

#[test]
fn a_message_the_agent_has_is_told_so_however_late_its_phone_asks() {
    let place = Place::new("mail-old-given");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let sent = account.deposit(M1, "Open a PR", None);
    direct(&core, &id, M1, &sent).unwrap();
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    let old = three_days_ago();
    taken(&core).signed_at(M1, old);
    assert_eq!(
        direct(&core, &id, M1, &signed(old)),
        Err("that message was sent already".into())
    );
    assert_eq!(state(&core, M1), Some(State::Given));
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

/// Asks as the phone does whether `message` is kept from every agent.
fn take_back(core: &Core, run: &str, message: &str, signed: &Signed) -> Result<(), String> {
    crate::caller::from_device(Some(phone_device(PHONE)), || {
        acting(phone(), || {
            core.integrated_take_back(run, "t-1", message, signed)
        })
    })
}

#[test]
fn a_message_taken_back_before_it_came_directly_is_refused_when_it_does() {
    let place = Place::new("mail-back-first");
    let account = Account::new();
    let core = collecting(&place, &account);
    let signed = account.deposit(M1, "Open a PR", None);
    account.take_back(M1);
    // No run is up, and the phone may ask again.
    for _ in 0..2 {
        assert_eq!(take_back(&core, "", M1, &signed), Ok(()));
    }
    let id = start(&core);
    // The account is too slow to be waited for.
    account.now().down = true;
    assert_eq!(direct(&core, &id, M1, &signed), Err(LET_GO.into()));
    assert!(place.given(0).is_empty());

    let other = Signed {
        from: OTHER.to_string(),
        ..signed
    };
    let answer = take_back(&core, &id, M2, &other);
    assert_eq!(answer, Err(NOT_ITS_OWN.into()));
    assert!(taken(&core).row(M2).unwrap().is_none());
    end(core);
}

#[test]
fn a_message_the_agent_was_given_is_never_said_to_be_taken_back() {
    let place = Place::new("mail-back-given");
    let account = Account::new();
    let core = collecting(&place, &account);
    let id = start(&core);
    let signed = account.deposit(M1, "Open a PR", None);
    account.take_back(M1);
    account.now().slow = Duration::from_secs(3);
    direct(&core, &id, M1, &signed).unwrap();
    assert_eq!(place.given(1).len(), 1);
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    assert!(take_back(&core, &id, M1, &signed).is_err());
    end(core);
}

/// Has the session of `message` be missing for longer than it may.
fn long_missing(core: &Core, message: &str) {
    visit(core);
    core.mailbox
        .get()
        .unwrap()
        .missing_for(message, Duration::from_secs(601));
    visit(core);
}

#[test]
fn a_message_is_refused_once_the_last_session_is_deleted_and_not_where_the_window_went() {
    let place = Place::new("mail-last-session");
    let account = Account::new();
    let core = collecting(&place, &account);
    // Its session can't be started, so only a deletion ends its message.
    std::fs::rename(&place.project, place.home.join("away")).unwrap();
    account.deposit(M1, "Open a PR", None);
    core.sessions_window_closed();
    long_missing(&core, M1);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));

    core.sessions_held_here(vec![]);
    let store = crate::session_store::store_path(&place.home);
    let kept = std::fs::read(&store).unwrap();
    std::fs::write(&store, "{").unwrap();
    long_missing(&core, M1);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));

    std::fs::write(&store, kept).unwrap();
    long_missing(&core, M1);
    assert_eq!(account.stands(M1), Some(Stands::Refused));
    assert_eq!(
        account.now().refused,
        [(id(M1), RefusalReason::SessionGone, None)]
    );
}

#[test]
fn a_message_claimed_as_chord_ended_goes_along_and_one_still_in_the_account_stays() {
    let place = Place::new("mail-claimed-move");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    taken(&core).dies_at(Point::AfterClaim);
    visit(&core);
    assert!(taken(&core).dead());
    end(core);
    assert_eq!(account.stands(M1), Some(Stands::Taken));

    let core = collecting(&place, &account);
    account.deposit(M2, "And merge it", None);
    let mailbox = core.mailbox.get().unwrap();
    let opened = Post::open(&account).unwrap();
    mailbox.write_down(&core, taken(&core), &*opened).unwrap();
    assert!(taken(&core).row(M1).unwrap().unwrap().unclaimed());
    // Nothing moves while the account does not say.
    account.now().down = true;
    assert!(core.settle_before_move("t-1", true).is_err());
    account.now().down = false;
    account.now().keys_behind = true;
    assert!(core.settle_before_move("t-1", true).is_err());
    account.now().keys_behind = false;
    assert_eq!(core.settle_before_move("t-1", false), Ok(true));
    let queue = taken(&core).joins("t-1", vec![]).unwrap().unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0]["message"], M1);
    assert_eq!(queue[0]["text"], "Open a PR");
    assert_eq!(account.stands(M2), Some(Stands::Waiting));
    assert_eq!(core.live_run("t-1"), None);
}

#[test]
fn a_message_claimed_as_chord_ended_is_refused_once_its_session_is_gone() {
    let place = Place::new("mail-claimed-gone");
    let account = Account::new();
    let signed = account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    taken(&core).dies_at(Point::AfterClaim);
    visit(&core);
    end(core);
    let core = collecting(&place, &account);
    let row = taken(&core).row(M1).unwrap().unwrap();
    let opened = Post::open(&account).unwrap();
    let mailbox = core.mailbox.get().unwrap();
    let known = (&id(M1), &PHONE, signed.written);
    mailbox
        .refuse_left((&core, taken(&core)), &*opened, &row, known, STAYED)
        .unwrap();
    assert_eq!(state(&core, M1), Some(State::Refused));
    assert!(!taken(&core).row(M1).unwrap().unwrap().claim.unwrap().owed);
    // The account calls it taken, so its phone sends the words nowhere.
    assert_eq!(told_not_sent(&core), [(M1.into(), STAYED)]);
}

/// The entry a move brings of the message `message` of the phone `from`,
/// as the machine it waited on makes it.
fn brought(message: &str, from: Id) -> serde_json::Value {
    let there = Scratch::new("mail-brought");
    let taken = Taken::new(Some(there.to_path_buf()));
    let new = Incoming {
        message,
        session: "t-1",
        harness: "keeper",
        written: Some(now()),
        again: false,
        signed: None,
        device: Some(&from.to_string()),
        after: None,
        body: crate::taken::Body {
            user_request: None,
            text: "Open a PR".into(),
            images: vec![],
            answering: vec![],
            by: phone().unwrap(),
        },
    };
    taken.take(&new).unwrap();
    taken.leave(message);
    taken.joins("t-1", vec![]).unwrap().unwrap().remove(0)
}

fn queue(place: &Place, entries: &[serde_json::Value]) {
    crate::held_moves::save_queue(&place.home, "t-1", entries).unwrap();
}

fn queued(place: &Place) -> usize {
    crate::held_moves::queued(&place.home, "t-1").unwrap().len()
}

/// Holds the session for a move that takes `queue` along.
fn hold(place: &Place, queue: Vec<serde_json::Value>) {
    crate::held_moves::mark_for_test(&place.home, "t-1");
    let mut mark = crate::held_moves::read(&place.home, "t-1")
        .unwrap()
        .unwrap();
    mark.queue = queue;
    crate::held_moves::save(&place.home, &mark).unwrap();
}

#[test]
fn a_crash_as_a_message_that_moved_here_is_handed_over_neither_loses_nor_doubles_it() {
    for point in [
        Point::BeforeHanding,
        Point::AfterHanding,
        Point::BeforeGiven,
        Point::AfterGiven,
    ] {
        let place = Place::new(&format!("mail-moved-{point:?}"));
        let account = Account::new();
        let entries = [brought(M1, PHONE), brought(M2, PHONE)];
        queue(&place, &entries);
        let core = collecting(&place, &account);
        taken(&core).dies_at(point);
        start(&core);
        assert!(until(|| taken(&core).dead()), "{point:?} is never reached");
        end(core);
        let read = place.given(0);
        let had = |message: &str| read.iter().any(|line| line.contains(message));
        let said: Vec<_> = [M1, M2]
            .into_iter()
            .filter(|message| had(message))
            .map(|message| (message, "Open a PR", now()))
            .collect();
        place.history(&said);

        // The queue is as it was before any of it was written down as sent.
        queue(&place, &entries);
        let core = collecting(&place, &account);
        start(&core);
        for message in [M1, M2] {
            assert!(
                until(|| {
                    visit(&core);
                    state(&core, message) == Some(State::Given)
                }),
                "{point:?}"
            );
        }
        let given = place.given(2);
        assert_eq!(given.len(), 2, "{point:?}: {given:?}");
        assert!(given[0].contains(M1) && given[1].contains(M2), "{given:?}");
        assert_eq!(queued(&place), 0);
        end(core);
    }
}

#[test]
fn a_message_that_moved_here_is_held_before_the_next_run_and_told_of_where_it_went() {
    let place = Place::new("mail-moved-asked");
    let account = Account::new();
    let entry = brought(M1, PHONE);
    queue(&place, std::slice::from_ref(&entry));
    let core = collecting(&place, &account);
    let asked = || {
        core.integrated_taken("t-1", &[M1.into(), M2.into()])
            .unwrap()
    };
    // It has no row yet, and one that never came is not known.
    assert_eq!(asked().states, HashMap::from([(M1.into(), State::Held)]));
    start(&core);
    assert_eq!(place.given(1).len(), 1);
    assert!(until(|| state(&core, M1) == Some(State::Given)));

    let gone = brought(M2, PHONE);
    taken(&core).arrived("t-1", "keeper", &gone).unwrap();
    taken(&core).moved("t-1", &[gone], "juniper").unwrap();
    let said = serde_json::to_value(asked()).unwrap();
    assert_eq!(
        said["states"],
        serde_json::json!({ M1: "given", M2: "unknown" })
    );
    assert_eq!(said["moved"], serde_json::json!({ M2: "juniper" }));
    end(core);
}

#[test]
fn a_message_that_moved_here_goes_only_where_its_phone_was_not_removed() {
    let place = Place::new("mail-moved-removed");
    let account = Account::new();
    account.now().removed.push(OTHER);
    queue(&place, &[brought(M1, OTHER), brought(M2, PHONE)]);
    let core = collecting(&place, &account);
    start(&core);
    let given = place.given(1);
    assert!(given.len() == 1 && given[0].contains(M2), "{given:?}");
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert_eq!(queued(&place), 0);
    end(core);
}

#[test]
fn a_phone_removed_as_its_first_message_that_moved_here_goes_has_no_other_given() {
    let place = Place::new("mail-moved-leaving");
    // The agent takes messages at any time, so none waits in the run.
    std::fs::write(place.project.join("queues"), "").unwrap();
    let account = Account::new();
    account.now().leaving.push(PHONE);
    queue(&place, &[brought(M1, PHONE), brought(M2, PHONE)]);
    let core = collecting(&place, &account);
    start(&core);
    let given = place.given(1);
    assert!(given.len() == 1 && given[0].contains(M1), "{given:?}");
    assert_eq!(state(&core, M2), Some(State::Passed));
    end(core);
}

/// A core that collects from `account`, which other devices may open only
/// where it is `open`.
fn collecting_where(place: &Place, account: &Account, open: bool) -> Core {
    let core = place.core();
    let mailbox = Mailbox::new(Arc::new(account.clone()), Box::new(move || open));
    core.has_mailbox(&Arc::new(mailbox));
    core
}

/// What the mailbox's thread does as it is told to look.
fn looks(core: &Core) {
    let mailbox = core.mailbox.get().unwrap();
    if mailbox.is_open() {
        mailbox.visit(core, taken(core));
    } else {
        mailbox.rests(core, taken(core));
    }
}

#[test]
fn a_message_that_moved_here_waits_where_the_account_says_nothing() {
    for open in [true, false] {
        let place = Place::new(&format!("mail-moved-down-{open}"));
        let account = Account::new();
        account.now().down = true;
        queue(&place, &[brought(M1, PHONE)]);
        let core = collecting_where(&place, &account, open);
        start(&core);
        assert_eq!(state(&core, M1), Some(State::Held));
        assert!(place.given(0).is_empty());
        // The row alone has it now.
        assert_eq!(queued(&place), 0);
        looks(&core);
        assert!(place.given(0).is_empty());
        account.now().down = false;
        looks(&core);
        assert_eq!(place.given(1).len(), 1, "open: {open}");
        end(core);
    }
}

#[test]
fn a_message_that_moved_here_is_given_after_a_turn_also_where_the_machine_is_closed() {
    for down in [false, true] {
        let place = Place::new(&format!("mail-moved-closed-{down}"));
        let account = Account::new();
        place.keeps_busy();
        queue(&place, &[brought(M1, PHONE), brought(M2, PHONE)]);
        let core = collecting_where(&place, &account, false);
        let id = start(&core);
        assert!(until(|| works(&core, &id)));
        assert_eq!(state(&core, M2), Some(State::Held));
        assert!(taken(&core).is_open(M2));
        // One that came here itself waits for the machine to be opened.
        claimed(&core, M3, PHONE);
        account.now().down = down;
        place.rests();
        if down {
            assert!(until(|| !taken(&core).is_open(M2)));
            assert_eq!(state(&core, M2), Some(State::Held));
            assert_eq!(place.given(1).len(), 1);
            account.now().down = false;
        }
        looks(&core);
        let given = place.given(2);
        assert_eq!(given.len(), 2, "down: {down}: {given:?}");
        assert!(given[1].contains(M2));
        assert_eq!(state(&core, M3), Some(State::Held));
        end(core);
    }
}

#[test]
fn a_message_that_moved_here_and_was_left_by_its_run_is_given_where_the_machine_is_closed() {
    let place = Place::new("mail-moved-closed-again");
    place.history(&[]);
    let account = Account::new();
    queue(&place, &[brought(M1, PHONE)]);
    let core = collecting_where(&place, &account, false);
    taken(&core).dies_at(Point::BeforeHanding);
    start(&core);
    assert!(until(|| taken(&core).dead()));
    end(core);
    queue(&place, &[]);
    let core = collecting_where(&place, &account, false);
    start(&core);
    looks(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_held_for_a_move_stays_as_it_is_until_the_move_has_ended() {
    let place = Place::new("mail-held-move");
    place.history(&[]);
    let account = Account::new();
    let core = collecting(&place, &account);
    let signed = account.deposit(M1, "Open a PR", None);
    let id = start(&core);
    taken(&core).dies_at(Point::BeforeHanding);
    let _ = direct(&core, &id, M1, &signed);
    end(core);
    let core = collecting(&place, &account);
    hold(&place, vec![serde_json::json!({ "message": M1 })]);

    // Sent again, taken back and collected, it still is the move's.
    assert_eq!(
        over(Some(PHONE), &core, "t-1", M1, None),
        Err(ALREADY.into())
    );
    assert!(take_back(&core, "", M1, &signed).is_err());
    account.take_back(M1);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Held));
    assert!(!account.now().held[0].told_back);
    assert_eq!(core.live_run("t-1"), None);

    // The move is undone.
    crate::held_moves::remove(&place.home, "t-1").unwrap();
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn a_session_held_for_a_move_starts_for_its_message_as_soon_as_it_is_released() {
    let place = Place::new("mail-released");
    let account = Account::new();
    account.deposit(M1, "Open a PR", None);
    let core = collecting(&place, &account);
    hold(&place, vec![]);
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    crate::held_moves::remove(&place.home, "t-1").unwrap();
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_that_came_as_its_session_was_frozen_waits_only_where_it_goes_along() {
    let place = Place::new("mail-frozen");
    let account = Account::new();
    let core = collecting(&place, &account);
    claimed(&core, M1, PHONE);
    claimed(&core, M2, PHONE);
    hold(&place, vec![serde_json::json!({ "message": M1 })]);
    assert!(core.waits_on(taken(&core), "gone", M1, "ended"));
    assert!(!core.waits_on(taken(&core), "gone", M2, "ended"));
}

#[test]
fn a_claim_that_is_owed_is_answered_before_the_session_leaves() {
    let place = Place::new("mail-owed-move");
    let account = Account::new();
    let core = collecting(&place, &account);
    let (mut signs, id) = (vec![], start(&core));
    for message in [M1, M2] {
        signs.push(account.deposit(message, "Open a PR", None));
    }
    account.now().down = true;
    taken(&core).dies_at(Point::BeforeHanding);
    let _ = direct(&core, &id, M1, &signs[0]);
    end(core);
    let core = collecting(&place, &account);
    assert!(taken(&core).joins("t-1", vec![]).unwrap().is_none());
    assert!(core.settle_before_move("t-1", false).is_err());

    // Its phone took it back while it was owed.
    account.now().down = false;
    account.take_back(M1);
    assert_eq!(core.settle_before_move("t-1", false), Ok(true));
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert_eq!(taken(&core).joins("t-1", vec![]), Ok(Some(vec![])));
}

/// The machine the session went on on.
const THERE: Id = chord_link::account_crypto::wire::Fixed([9; 16]);

/// Has the account say that the session `t-1` is on another machine, as a
/// core that starts from now on reads it.
fn is_elsewhere(place: &Place) {
    let moved = serde_json::json!({
        "t-1": { "to": THERE.to_string(), "at": 1, "stage": "done" }
    });
    let path = crate::home::dir(&place.home).join("moved-away.json");
    std::fs::write(path, moved.to_string()).unwrap();
}

#[test]
fn a_message_in_the_account_is_refused_with_the_machine_its_session_went_to() {
    let place = Place::new("mail-moved");
    let account = Account::new();
    let core = collecting(&place, &account);
    end(core);
    is_elsewhere(&place);
    let core = collecting(&place, &account);
    account.deposit(M1, "Open a PR", None);
    // The one before it never came, which is the other machine's to wait for.
    account.deposit(M2, "And merge it", Some(M3));
    visit(&core);
    let moved = |message| (id(message), RefusalReason::SessionMoved, Some(THERE));
    assert_eq!(account.now().refused, [moved(M1), moved(M2)]);
    assert_eq!(account.now().claims, 0);
    assert_eq!(state(&core, M1), Some(State::Refused));
    assert!(!taken(&core).is_open(M1));
    visit(&core);
    assert_eq!(account.now().refused.len(), 2);
    let why = Why::Moved { to: Some(THERE) };
    let told = [(M1.into(), why), (M2.into(), why)];
    assert_eq!(told_not_sent(&core), told);
    assert_eq!(core.live_run("t-1"), None);
    assert!(place.given(0).is_empty());
}

#[test]
fn a_message_waits_in_the_account_while_its_session_is_held_for_a_move() {
    let place = Place::new("mail-moving");
    let account = Account::new();
    end(collecting(&place, &account));
    is_elsewhere(&place);
    let core = collecting(&place, &account);
    account.deposit(M1, "Open a PR", None);
    hold(&place, vec![]);
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));

    // The move is undone and the session is this machine's again.
    crate::held_moves::remove(&place.home, "t-1").unwrap();
    let moved = crate::home::dir(&place.home).join("moved-away.json");
    std::fs::remove_file(moved).unwrap();
    end(core);
    let core = collecting(&place, &account);
    visit(&core);
    assert!(account.now().refused.is_empty());
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_waits_in_the_account_while_a_move_back_here_is_not_answered() {
    let place = Place::new("mail-coming-back");
    let account = Account::new();
    end(collecting(&place, &account));
    is_elsewhere(&place);
    let runs = serde_json::json!({ "t-1": { "continued": { "transfer": { "id": "claim" } } } });
    let path = crate::home::dir(&place.home).join("continuing.json");
    std::fs::write(&path, runs.to_string()).unwrap();
    let core = collecting(&place, &account);
    account.deposit(M1, "Open a PR", None);
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    std::fs::remove_file(path).unwrap();
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Refused));
}

#[test]
fn a_refusal_whose_answer_is_lost_ends_the_message_here_all_the_same() {
    let place = Place::new("mail-moved-lost");
    let account = Account::new();
    end(collecting(&place, &account));
    is_elsewhere(&place);
    let core = collecting(&place, &account);
    let signed = account.deposit(M1, "Open a PR", None);
    account.now().loses_refusal = true;
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Held));
    assert!(!taken(&core).is_open(M1));
    end(core);
    let core = collecting(&place, &account);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Refused));
    // The phone asks the account why only of one that was refused.
    let said = core.integrated_taken("t-1", &[M1.into()]).unwrap();
    assert_eq!(said.states.get(M1), Some(&State::Refused));
    assert_eq!(account.now().refused.len(), 1);
    // It is no longer taken by the direct way either.
    std::fs::remove_file(crate::home::dir(&place.home).join("moved-away.json")).unwrap();
    end(core);
    let core = collecting(&place, &account);
    let run = start(&core);
    assert_eq!(direct(&core, &run, M1, &signed), Err(LET_GO.into()));
    assert!(place.given(0).is_empty());
    end(core);
}

/// Has the session `t-1` be this machine's again, in a core that starts.
fn is_back(place: &Place, account: &Account, core: Core) -> Core {
    let moved = crate::home::dir(&place.home).join("moved-away.json");
    std::fs::remove_file(moved).unwrap();
    end(core);
    collecting(place, account)
}

#[test]
fn a_message_whose_refusal_was_not_answered_goes_to_no_agent_that_is_back_first() {
    let place = Place::new("mail-moved-unanswered");
    let account = Account::new();
    end(collecting(&place, &account));
    is_elsewhere(&place);
    let core = collecting(&place, &account);
    let signed = account.deposit(M1, "Open a PR", None);
    account.now().loses_refusal = true;
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Refused));

    // The account can't be asked as it comes directly.
    let core = is_back(&place, &account, core);
    let run = start(&core);
    account.now().down = true;
    for _ in 0..2 {
        assert_eq!(direct(&core, &run, M1, &signed), Err(ALREADY.into()));
        visit(&core);
    }
    assert_eq!(state(&core, M1), Some(State::Held));

    account.now().down = false;
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Refused));
    assert_eq!(direct(&core, &run, M1, &signed), Err(LET_GO.into()));
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn a_message_whose_refusal_never_got_there_is_given_once_by_the_session_that_is_back() {
    let place = Place::new("mail-moved-unheard");
    let account = Account::new();
    end(collecting(&place, &account));
    is_elsewhere(&place);
    let core = collecting(&place, &account);
    let signed = account.deposit(M1, "Open a PR", None);
    account.now().loses_refusal = true;
    visit(&core);
    // The account never had it.
    account.now().held[0].stands = Stands::Waiting;

    let core = is_back(&place, &account, core);
    let run = start(&core);
    assert_eq!(direct(&core, &run, M1, &signed), Err(ALREADY.into()));
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(direct(&core, &run, M1, &signed), Err(ALREADY.into()));
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_taken_back_as_its_session_moved_is_not_refused() {
    let place = Place::new("mail-moved-back");
    let account = Account::new();
    end(collecting(&place, &account));
    is_elsewhere(&place);
    let core = collecting(&place, &account);
    account.deposit(M1, "Open a PR", None);
    let opened = Post::open(&account).unwrap();
    let mailbox = core.mailbox.get().unwrap();
    mailbox.write_down(&core, taken(&core), &*opened).unwrap();
    account.take_back(M1);
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::TakenBack));
    assert!(account.now().refused.is_empty());
    assert_eq!(state(&core, M1), Some(State::Passed));
}

#[test]
fn a_message_that_comes_directly_as_it_is_refused_is_left_to_that() {
    let place = Place::new("mail-moved-direct");
    let account = Account::new();
    end(collecting(&place, &account));
    is_elsewhere(&place);
    let core = collecting(&place, &account);
    account.deposit(M1, "Open a PR", None);
    let opened = Post::open(&account).unwrap();
    let mailbox = core.mailbox.get().unwrap();
    mailbox.write_down(&core, taken(&core), &*opened).unwrap();
    // The direct way has it in hand.
    assert!(taken(&core).claim(M1));
    visit(&core);
    assert!(account.now().refused.is_empty());
    taken(&core).leave(M1);
    visit(&core);
    assert_eq!(account.now().refused.len(), 1);
}

/// A core that starts after another ended here, whose phones are told what
/// that did not get to tell.
fn started_again(place: &Place, account: &Account) -> Core {
    let core = collecting(place, account);
    core.integrated
        .notifications
        .as_ref()
        .unwrap()
        .tell_untold();
    core
}

#[test]
fn what_a_process_settled_and_did_not_tell_is_told_by_the_next_one() {
    // Claimed and too old, refused in the account, and left behind.
    for (at, why) in [
        ("old", Why::Waited),
        ("gone", Why::SessionGone),
        ("stayed", STAYED),
    ] {
        let place = Place::new(&format!("mail-untold-{at}"));
        let account = Account::new();
        let core = collecting(&place, &account);
        if at == "gone" {
            account.deposit_at(M1, "Open a PR", None, now() / 1_000, "t-9");
            visit(&core);
            let mailbox = core.mailbox.get().unwrap();
            mailbox.missing_for(M1, Duration::from_secs(601));
        } else {
            claimed(&core, M1, PHONE);
        }
        taken(&core).dies_at(Point::AfterLetGo);
        match at {
            "old" => {
                taken(&core).signed_at(M1, three_days_ago());
                visit(&core);
            }
            "gone" => drop(visit(&core)),
            _ => drop(taken(&core).stays_behind("t-1")),
        }
        assert!(taken(&core).dead(), "{at}");
        end(core);

        let core = started_again(&place, &account);
        assert_eq!(told_not_sent(&core), [(M1.into(), why)], "{at}");
        visit(&core);
        assert_eq!(told_not_sent(&core).len(), 1, "{at}");
        end(core);
    }
}

#[test]
fn what_is_still_to_be_told_is_kept_for_an_hour_until_its_phone_is_told() {
    let place = Place::new("mail-untold-until");
    let account = Account::new();
    let core = collecting(&place, &account);
    claimed(&core, M1, PHONE);
    let row = row(&core, M1);
    core.let_go(taken(&core), &row, State::Refused, Why::Refused);
    let kept = taken(&core).untold().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].1.why, Why::Refused);
    let left = kept[0].1.until - now();
    assert!(left <= 3_600_000 && left > 3_500_000, "{left}");
    let host = core.integrated.notifications.as_ref().unwrap();
    host.finds_its_account();
    assert!(taken(&core).untold().unwrap().is_empty());
    assert!(told_not_sent(&core).is_empty());
    // An agent has it after all.
    claimed(&core, M2, PHONE);
    taken(&core).settle_untold(M2, State::Refused, Why::Refused);
    taken(&core).settle(M2, State::Given);
    assert!(taken(&core).untold().unwrap().is_empty());
    end(core);
}

#[test]
fn a_message_that_comes_directly_as_it_runs_out_is_left_to_that() {
    let place = Place::new("mail-old-direct");
    let account = Account::new();
    let core = collecting(&place, &account);
    let old = three_days_ago();
    account.deposit_at(M1, "Open a PR", None, old + 600, "t-1");
    let opened = Post::open(&account).unwrap();
    let mailbox = core.mailbox.get().unwrap();
    mailbox.write_down(&core, taken(&core), &*opened).unwrap();
    taken(&core).signed_at(M1, old);
    account.now().held[0].letter.written = old;
    // The direct way has it in hand.
    assert!(taken(&core).claim(M1));
    visit(&core);
    assert_eq!(account.now().claims, 0);
    assert_eq!(state(&core, M1), Some(State::Held));
    assert!(told_not_sent(&core).is_empty());
    // It did not go that way after all.
    taken(&core).leave(M1);
    visit(&core);
    assert_eq!(told_not_sent(&core), [(M1.into(), Why::Waited)]);
    end(core);
}

#[path = "answers_tests.rs"]
mod answers;

/// The images that wait here with the words of `message`, as they were
/// written.
fn kept_images(core: &Core, message: &str) -> Vec<Vec<u8>> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let body = row(core, message).body.expect("its words are here");
    let images = body.images.iter();
    images
        .map(|image| STANDARD.decode(&image.data).unwrap())
        .collect()
}

const TWO: &[&[&[u8]]] = &[&[b"one ", b"image"], &[b"another"]];

#[test]
fn the_images_of_a_message_are_here_before_it_is_claimed_and_go_with_its_words() {
    let place = Place::new("mail-images");
    let account = Account::new();
    let core = collecting(&place, &account);
    account.deposit_images(M1, None, TWO);
    // The words are kept, and the process ends before they are handed over.
    taken(&core).dies_at(Point::AfterClaimed);
    visit(&core);
    end(core);
    assert_eq!(account.now().marks, [Collects::All]);
    assert_eq!(account.now().read, [(id(M1), 1), (id(M1), 2), (id(M1), 3)]);
    account.clear();
    assert!(account.now().parts.is_empty());

    let core = collecting(&place, &account);
    assert_eq!(kept_images(&core, M1), [&b"one image"[..], b"another"]);
    assert!(taken(&core).parts(M1).unwrap().is_empty());
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    end(core);
}

#[test]
fn a_crash_at_any_moment_neither_loses_an_image_nor_gives_it_twice() {
    for point in [
        Point::AfterMailed,
        Point::AfterClaim,
        Point::AfterClaimed,
        Point::BeforeHanding,
    ] {
        let place = Place::new(&format!("mail-images-crash-{point:?}"));
        let account = Account::new();
        account.deposit_images(M1, None, TWO);
        let core = collecting(&place, &account);
        taken(&core).dies_at(point);
        visit(&core);
        assert!(until(|| taken(&core).dead()), "{point:?} is never reached");
        end(core);
        // What the claim let the account delete is gone there.
        account.clear();
        place.history(&[]);
        let core = collecting(&place, &account);
        visit(&core);
        assert!(
            until(|| state(&core, M1) == Some(State::Given)),
            "{point:?}"
        );
        visit(&core);
        assert_eq!(place.given(1).len(), 1, "{point:?}");
        end(core);
    }
}

#[test]
fn images_are_kept_where_the_answer_to_the_claim_is_lost() {
    let place = Place::new("mail-images-claim-lost");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    account.now().loses_claim = true;
    let core = collecting(&place, &account);
    visit(&core);
    account.clear();
    assert!(row(&core, M1).unclaimed());
    // Nothing makes room of the only copy there is.
    taken(&core).makes_room(M2, 0).unwrap();
    assert!(!taken(&core).lacks_parts(M1).unwrap());
    let read = account.now().read.len();
    visit(&core);
    assert_eq!(account.now().read.len(), read);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn an_image_that_did_not_come_is_read_again_and_the_next_message_waits_for_it() {
    let place = Place::new("mail-images-again");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    account.deposit(M2, "And merge it", Some(M1));
    account.deposit(M3, "Of another session", None);
    account.now().loses_parts = true;
    let core = collecting(&place, &account);
    visit(&core);
    // Those that do not name it go on.
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    assert_eq!(account.stands(M2), Some(Stands::Waiting));
    assert_eq!(account.stands(M3), Some(Stands::Taken));
    account.now().loses_parts = false;
    let part = account.now().parts.remove(&(id(M1), 3)).unwrap();
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    account.now().parts.insert((id(M1), 3), part);
    account.now().read.clear();
    visit(&core);
    // Those that are here are not read again.
    assert_eq!(account.now().read, [(id(M1), 3)]);
    let given = place.given(3);
    let at = |id: &str| given.iter().position(|line| line.contains(id)).unwrap();
    assert!(at(M1) < at(M2), "{given:?}");
    end(core);
}

#[test]
fn a_message_whose_image_is_another_or_never_comes_is_refused() {
    let place = Place::new("mail-images-refused");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    account.deposit_images(M2, None, TWO);
    account.deposit(M3, "Go on", Some(M2));
    account.now().parts.get_mut(&(id(M1), 2)).unwrap()[0] ^= 1;
    account.now().parts.remove(&(id(M2), 1));
    let core = collecting(&place, &account);
    visit(&core);
    let refused = |message: &str| (id(message), RefusalReason::Unreadable, None);
    assert_eq!(account.now().refused, [refused(M1)]);
    assert_eq!(state(&core, M1), Some(State::Refused));
    // It is read once more before it is given up.
    let again = account.now().read.iter().filter(|part| part.1 == 2).count();
    assert_eq!(again, 2);
    assert_eq!(account.stands(M2), Some(Stands::Waiting));
    let mailbox = core.mailbox.get().unwrap();
    mailbox.missing_for(M2, Duration::from_secs(601));
    visit(&core);
    assert_eq!(account.now().refused, [refused(M1), refused(M2)]);
    let told = [M1, M2].map(|message| (message.to_string(), Why::Unreadable));
    assert_eq!(told_not_sent(&core), told);
    // What was written after it goes on.
    let given = place.given(1);
    assert_eq!(given.len(), 1);
    assert!(given[0].contains(M3));
    assert!(taken(&core).parts(M1).unwrap().is_empty());
    end(core);
}

#[test]
fn an_image_no_agent_takes_is_refused_before_it_is_read() {
    let place = Place::new("mail-images-kind");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    {
        let letter = &mut account.now().held[0].letter;
        letter.content.images[1].media_type = "image/tiff".into();
        letter.sealed = Bytes(serde_json::to_vec(&letter.content).unwrap());
    }
    let core = collecting(&place, &account);
    visit(&core);
    assert_eq!(account.now().refused.len(), 1);
    assert!(account.now().read.is_empty());
}

#[test]
fn a_message_taken_back_as_its_images_are_read_goes_to_no_agent() {
    let place = Place::new("mail-images-back");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    let core = collecting(&place, &account);
    account.now().loses_parts = true;
    visit(&core);
    account.now().loses_parts = false;
    account.take_back(M1);
    visit(&core);
    assert_eq!(state(&core, M1), Some(State::Passed));
    assert!(told_not_sent(&core).is_empty());
    assert_eq!(account.stands(M1), Some(Stands::TakenBack));
    assert!(account.now().refused.is_empty());
    assert!(taken(&core).parts(M1).unwrap().is_empty());
    assert!(place.given(0).is_empty());
}

#[test]
fn images_of_a_session_that_cannot_start_are_not_read_at_each_visit() {
    let place = Place::new("mail-images-no-start");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    let core = collecting(&place, &account);
    std::fs::rename(&place.project, place.home.join("away")).unwrap();
    visit(&core);
    assert_eq!(account.now().read.len(), 3);
    // Others needed the room meanwhile.
    taken(&core).makes_room(M2, 0).unwrap();
    assert!(taken(&core).lacks_parts(M1).unwrap());
    visit(&core);
    assert_eq!(account.now().read.len(), 3);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    std::fs::rename(place.home.join("away"), &place.project).unwrap();
    start(&core);
    visit(&core);
    assert_eq!(account.now().read.len(), 6);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn an_account_that_takes_no_images_is_told_that_words_alone_are_collected() {
    let place = Place::new("mail-images-old-account");
    let account = Account::new();
    account.now().takes_images = false;
    let core = collecting(&place, &account);
    visit(&core);
    visit(&core);
    assert_eq!(account.now().marks, [Collects::Words]);
    assert_eq!(account.now().asked, 1);
}

#[test]
fn a_message_with_images_leaves_with_its_session_only_where_it_is_this_machines() {
    let place = Place::new("mail-images-move");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    let core = collecting(&place, &account);
    taken(&core).dies_at(Point::AfterClaim);
    visit(&core);
    end(core);
    account.clear();

    let core = collecting(&place, &account);
    account.deposit_images(M2, None, TWO);
    let mailbox = core.mailbox.get().unwrap();
    let opened = Post::open(&account).unwrap();
    mailbox.write_down(&core, taken(&core), &*opened).unwrap();
    // The account stops telling of images here, as to an older Chord.
    let hidden = account.now().held.pop().unwrap();
    assert_eq!(core.settle_before_move("t-1", false), Ok(true));
    let queue = taken(&core).joins("t-1", vec![]).unwrap().unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0]["message"], M1);
    assert_eq!(queue[0]["images"].as_array().unwrap().len(), 2);
    assert!(row(&core, M2).unclaimed());
    assert_eq!(hidden.stands, Stands::Waiting);
}

/// The images of a message that comes directly.
fn pictures() -> Vec<Image> {
    let image = |data: &str| Image {
        media_type: "image/png".into(),
        data: data.into(),
        at: None,
        picture: None,
    };
    vec![image("b25lIGltYWdl"), image("YW5vdGhlcg==")]
}

/// Sends `message` directly with [`pictures`].
fn direct_images(core: &Core, id: &str, message: &str, signed: &Signed) -> Result<(), String> {
    let written = Some(signed.written * 1_000);
    crate::caller::from_device(Some(phone_device(PHONE)), || {
        acting(phone(), || {
            core.integrated_take_in(
                id,
                message,
                "Look at this",
                &pictures(),
                &[],
                None,
                written,
                Some(signed),
                None,
                None,
            )
        })
    })
}

#[test]
fn a_message_with_images_that_came_directly_too_is_claimed_without_reading_them() {
    for stands in [Stands::Waiting, Stands::Arriving] {
        let place = Place::new(&format!("mail-images-both-{stands:?}"));
        let account = Account::new();
        let core = collecting(&place, &account);
        let run = start(&core);
        let signed = account.deposit_images(M1, None, TWO);
        account.now().held[0].stands = stands;
        direct_images(&core, &run, M1, &signed).unwrap();
        assert_eq!(account.stands(M1), Some(Stands::Taken), "{stands:?}");
        visit(&core);
        assert!(account.now().read.is_empty());
        assert_eq!(place.given(1).len(), 1);
        end(core);
    }
}

#[test]
fn a_message_that_came_directly_as_its_images_are_read_is_not_called_unsent() {
    let place = Place::new("mail-images-meanwhile");
    let account = Account::new();
    let core = collecting(&place, &account);
    let run = start(&core);
    let signed = account.deposit_images(M1, None, TWO);
    let (says, stopped) = mpsc::channel();
    let (go, goes_on) = mpsc::channel();
    account.now().stops_at_part = Some((says, goes_on));
    std::thread::scope(|scope| {
        let visits = scope.spawn(|| visit(&core));
        stopped.recv().unwrap();
        direct_images(&core, &run, M1, &signed).unwrap();
        go.send(()).unwrap();
        visits.join().unwrap();
    });
    assert!(told_not_sent(&core).is_empty());
    assert!(account.now().refused.is_empty());
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_message_claimed_before_and_asked_back_since_is_not_called_unsent() {
    let place = Place::new("mail-gone-asked-back");
    let account = Account::new();
    account.deposit_at(M1, "Open a PR", None, now() / 1_000, "t-9");
    let core = collecting(&place, &account);
    visit(&core);
    account.now().held[0].stands = Stands::Taken;
    account.now().held[0].asked_back = true;
    account.now().held[0].told_back = true;
    let mailbox = core.mailbox.get().unwrap();
    mailbox.missing_for(M1, Duration::from_secs(601));
    visit(&core);
    assert_eq!(row(&core, M1).state, State::Passed);
    assert!(told_not_sent(&core).is_empty());
}

#[test]
fn a_message_an_agent_refuses_as_it_comes_directly_is_told_as_unsent() {
    let place = Place::new("mail-direct-refused");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    let account = Account::new();
    let core = collecting(&place, &account);
    let run = start(&core);
    let signed = account.deposit(M1, "bad", None);
    let written = signed.written * 1_000;
    let sent = crate::caller::from_device(Some(phone_device(PHONE)), || {
        acting(phone(), || {
            let signed = Some(&signed);
            core.integrated_take_in(
                &run,
                M1,
                "bad",
                &[],
                &[],
                None,
                Some(written),
                signed,
                None,
                None,
            )
        })
    });
    assert!(sent.unwrap_err().contains("not a message"));
    assert_eq!(state(&core, M1), Some(State::Refused));
    assert_eq!(told_not_sent(&core), [(M1.into(), Why::Refused)]);
    end(core);
}

#[test]
fn a_message_with_images_that_came_to_its_end_in_the_account_goes_to_no_agent_directly() {
    let place = Place::new("mail-images-direct-ended");
    let account = Account::new();
    let core = collecting(&place, &account);
    let run = start(&core);
    let back = account.deposit_images(M1, None, TWO);
    account.take_back(M1);
    let expired = account.deposit_images(M2, None, TWO);
    account.now().held[1].stands = Stands::Expired;
    for (message, signed) in [(M1, &back), (M2, &expired)] {
        assert_eq!(
            direct_images(&core, &run, message, signed),
            Err(LET_GO.into())
        );
        assert_eq!(state(&core, message), Some(State::Passed));
    }
    assert!(place.given(0).is_empty());
    end(core);
}

#[test]
fn images_that_came_directly_are_kept_whole_before_the_account_deletes_its_own() {
    let place = Place::new("mail-images-direct-crash");
    let account = Account::new();
    let core = collecting(&place, &account);
    let run = start(&core);
    let signed = account.deposit_images(M1, None, TWO);
    taken(&core).dies_at(Point::AfterClaim);
    let _ = direct_images(&core, &run, M1, &signed);
    assert_eq!(account.stands(M1), Some(Stands::Taken));
    end(core);
    account.clear();
    place.history(&[]);
    let core = collecting(&place, &account);
    assert_eq!(kept_images(&core, M1), [&b"one image"[..], b"another"]);
    visit(&core);
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn each_part_of_an_image_has_its_own_time_to_be_found() {
    let place = Place::new("mail-images-each-lost");
    let account = Account::new();
    account.deposit_images(M1, None, TWO);
    let first = account.now().parts.remove(&(id(M1), 1)).unwrap();
    let core = collecting(&place, &account);
    visit(&core);
    let mailbox = core.mailbox.get().unwrap();
    mailbox.missing_for(M1, Duration::from_secs(599));
    account.now().parts.insert((id(M1), 1), first);
    let second = account.now().parts.remove(&(id(M1), 2)).unwrap();
    visit(&core);
    std::thread::sleep(Duration::from_millis(1100));
    visit(&core);
    assert_eq!(account.stands(M1), Some(Stands::Waiting));
    account.now().parts.insert((id(M1), 2), second);
    visit(&core);
    assert_eq!(place.given(1).len(), 1);
    end(core);
}

#[test]
fn a_phone_message_set_aside_gets_the_briefing_when_released() {
    let place = Place::new("mail-briefing-retry");
    let account = Account::new();
    let core = collecting(&place, &account);
    visit(&core);
    place.keeps_busy();
    let id = briefed(&place, &core);
    core.integrated_send(&id, M1, "/review", &[], &[]).unwrap();
    assert!(until(|| works(&core, &id)));
    let second = account.deposit(M2, "Open a PR", None);
    direct(&core, &id, M2, &second).unwrap();
    account.now().down = true;
    place.rests();
    assert!(until(
        || seen(&core, &id, M2).is_some_and(|event| event["waits"] == "account")
    ));
    assert_eq!(
        core.integrated_snapshot(&id)
            .unwrap()
            .briefing
            .unwrap()
            .message,
        None
    );
    account.now().down = false;
    visit(&core);
    let lines = wait_for_line(&place, "Open a PR on ");
    end(core);
    assert!(lines.contains("The notes\n\nOpen a PR"), "{lines}");
}

/// The account answers only after the test releases this request.
pub(crate) struct CommandAccount {
    account: Account,
    asked: mpsc::Receiver<mpsc::Sender<()>>,
}

impl CommandAccount {
    pub(crate) fn asked(&self) -> mpsc::Sender<()> {
        self.asked.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    pub(crate) fn remove(&self, id: Id) {
        self.account.now().removed.push(id);
    }
    pub(crate) fn withhold(&self) {
        self.account.now().phone = Phone::Withheld;
    }
    pub(crate) fn offline(&self) {
        self.account.now().down = true;
    }
}

impl Core {
    pub(crate) fn command_account(&self) -> CommandAccount {
        struct Waiting(Account, mpsc::Sender<mpsc::Sender<()>>);
        impl Post for Waiting {
            fn open(&self) -> Result<Box<dyn Opened>, String> {
                let (answer, wait) = mpsc::channel();
                self.1.send(answer).map_err(|_| "closed")?;
                wait.recv_timeout(Duration::from_secs(30))
                    .map_err(|_| "no answer")?;
                self.0.open()
            }
        }
        let account = Account::new();
        let (send, asked) = mpsc::channel();
        self.has_mailbox(&Arc::new(Mailbox::new(
            Arc::new(Waiting(account.clone(), send)),
            Box::new(|| true),
        )));
        CommandAccount { account, asked }
    }
}
