use super::*;
use crate::account_api::fake::{machine::id, BASE};
use crate::account_crypto::wire::{AnswerGiven, PermissionChoice};
use crate::account_phone::tests::rotate;
use crate::account_records::tests::Bench;
use crate::account_signin::http::{Http, Method, Request};

const NOW: &str = "2027-01-15T09:00:00+01:00";

const OURS: Claimed = Claimed::Taken { asked_back: false };

fn bench() -> Bench {
    let bench = Bench::new();
    bench.desk.server.state().mailbox.state = Some(MessagesState::On);
    bench
}

fn write(bench: &Bench, message: u8, text: &str, after: Option<u8>) -> Ready {
    ready(
        &bench.client,
        &Written {
            message: &id(message),
            to: &id(2),
            session: "session",
            text,
            at: NOW,
            after: after.map(id),
            ago: 0,
            answer: None,
        },
    )
    .unwrap()
}

fn allowed() -> MessageAnswer {
    MessageAnswer {
        request: "permission-1".into(),
        run: "run".into(),
        instance: "instance".into(),
        asked: "mark".into(),
        given: AnswerGiven::Permission {
            choice: PermissionChoice::Allow,
            message: None,
        },
    }
}

fn reply(bench: &Bench, text: &str, answer: &MessageAnswer) -> Result<Ready, Error> {
    ready(
        &bench.client,
        &Written {
            message: &id(9),
            to: &id(2),
            session: "session",
            text,
            at: NOW,
            after: None,
            ago: 0,
            answer: Some(answer),
        },
    )
}

fn phone(bench: &Bench) -> Api {
    bench.client.account_snapshot().unwrap().1.asking_once()
}

fn read(bench: &Bench) -> Vec<Mail> {
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    let mut mail = vec![];
    letters.read(|each| mail.push(each)).unwrap();
    mail
}

fn texts(mail: &[Mail]) -> Vec<String> {
    mail.iter()
        .map(|mail| match mail {
            Mail::Letter(letter) => letter.content.text.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_deposited_message_is_read_claimed_once_and_gone() {
    let bench = bench();
    let ready = write(&bench, 9, "run the tests", Some(8));
    let api = phone(&bench);
    let state = |message: Message| message.state;
    assert_eq!(
        api.deposit_message(&ready.deposit).map(state),
        Ok(MessageState::Waiting)
    );
    // The same bytes again create nothing.
    assert_eq!(
        api.deposit_message(&ready.deposit).map(state),
        Ok(MessageState::Waiting)
    );
    let mail = read(&bench);
    let [Mail::Letter(letter)] = mail.as_slice() else {
        panic!("{mail:?}");
    };
    assert_eq!((letter.id, letter.from), (id(9), bench.device));
    assert_eq!(letter.written, ready.deposit.written);
    assert_eq!(letter.content.text, "run the tests");
    assert_eq!(letter.content.after, Some(id(8)));

    let letters = Letters::open(&bench.desk.world.client).unwrap();
    for _ in 0..2 {
        assert_eq!(
            letters.claim(&letter.id, &letter.from, letter.written),
            Ok(OURS)
        );
    }
    assert!(read(&bench).is_empty());
    let kept = letters.content(&letter.id, &letter.from, letter.sealed.as_slice());
    assert_eq!(kept.unwrap().as_ref(), Some(&letter.content));
    let stands = api.message_states(&[id(9), id(77)]).unwrap();
    assert_eq!(stands.len(), 1);
    assert_eq!(stands[0].state, MessageState::Taken);
}

#[test]
fn an_answer_is_read_as_one_and_opens_as_no_words() {
    let bench = bench();
    let ready = reply(&bench, "", &allowed()).unwrap();
    phone(&bench).deposit_message(&ready.deposit).unwrap();
    let mail = read(&bench);
    let [Mail::Reply(reply)] = mail.as_slice() else {
        panic!("{mail:?}");
    };
    assert_eq!((reply.id, reply.from), (id(9), bench.device));
    assert_eq!(reply.written, ready.deposit.written);
    assert_eq!(reply.session, "session");
    assert_eq!(reply.answer, allowed());

    let letters = Letters::open(&bench.desk.world.client).unwrap();
    let sealed = ready.deposit.sealed.as_slice();
    assert_eq!(letters.content(&id(9), &bench.device, sealed), Ok(None));
    let kept = reopen(&bench.client, &ready).unwrap();
    assert_eq!(kept.answer, Some(allowed()));
}

#[test]
fn an_answer_with_words_of_its_own_is_not_sealed() {
    let bench = bench();
    assert!(matches!(
        reply(&bench, "run this", &allowed()),
        Err(Error::NotSent(_))
    ));
}

#[test]
fn of_a_claim_and_a_take_back_one_wins() {
    let bench = bench();
    let api = phone(&bench);
    let first = write(&bench, 9, "one", None);
    api.deposit_message(&first.deposit).unwrap();
    let taken_back = api.take_back_message(&id(9), &first.take_back).unwrap();
    assert_eq!(taken_back.state, MessageState::TakenBack);
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    assert_eq!(
        letters.claim(&id(9), &bench.device, first.deposit.written),
        Ok(Claimed::Ended)
    );

    let second = write(&bench, 10, "two", None);
    // The computer had it directly, before the deposit came.
    assert_eq!(
        letters.claim(&id(10), &bench.device, second.deposit.written),
        Ok(OURS)
    );
    let late = api.deposit_message(&second.deposit).unwrap();
    assert_eq!(late.state, MessageState::Taken);
    let late = api.take_back_message(&id(10), &second.take_back).unwrap();
    assert_eq!(late.state, MessageState::Taken);
    let asked = read(&bench);
    assert!(
        matches!(asked[..], [Mail::AskedBack { id: i, .. }] if i == id(10)),
        "{asked:?}"
    );
    letters
        .claim(&id(10), &bench.device, second.deposit.written)
        .unwrap();
    assert!(read(&bench).is_empty());
}

#[test]
fn every_page_is_read() {
    let bench = bench();
    bench.desk.server.state().mailbox.page = 2;
    let api = phone(&bench);
    for n in 20..25 {
        let ready = write(&bench, n, &format!("{n}"), None);
        api.deposit_message(&ready.deposit).unwrap();
    }
    let mut texts = texts(&read(&bench));
    texts.sort();
    assert_eq!(texts, ["20", "21", "22", "23", "24"]);
}

#[test]
fn a_message_the_service_changed_or_a_removed_phone_wrote_is_given_to_no_one() {
    let bench = bench();
    let api = phone(&bench);
    for n in [20, 21] {
        let ready = write(&bench, n, "words", None);
        api.deposit_message(&ready.deposit).unwrap();
    }
    let change = |change: &dyn Fn(&mut Message)| {
        change(
            bench
                .desk
                .server
                .state()
                .mailbox
                .held
                .get_mut(&id(20))
                .unwrap(),
        )
    };
    change(&|message| message.written -= 60);
    assert_eq!(texts(&read(&bench)), ["words"]);
    change(&|message| message.written += 60);
    assert_eq!(read(&bench).len(), 2);
    let device = bench.device;
    bench
        .desk
        .world
        .store
        .update(&id(1), |record| {
            let mut gone = record.removed().clone();
            gone.insert(device);
            record.remember_removed(&gone);
            Ok(())
        })
        .unwrap();
    assert!(read(&bench).is_empty());
}

#[test]
fn a_message_sealed_before_the_account_got_a_new_key_is_still_read() {
    let bench = bench();
    let api = phone(&bench);
    let before = write(&bench, 20, "old key", None);
    api.deposit_message(&before.deposit).unwrap();
    rotate(&bench.desk, &[]);
    assert_eq!(texts(&read(&bench)), ["old key"]);
}

#[test]
fn a_message_this_computer_cannot_read_is_told_so_it_can_refuse_it() {
    let bench = bench();
    let api = phone(&bench);
    let mut ready = write(&bench, 20, "words", None);
    // An envelope for another message, signed by the phone all the same.
    ready.deposit.id = id(21);
    let held = keys::held(&bench.client).unwrap();
    let hash: [u8; 32] = {
        use sha2::Digest;
        sha2::Sha256::digest(ready.deposit.sealed.as_slice()).into()
    };
    let signed = ready.deposit.signing_bytes(&hash.into());
    ready.deposit.signature = held.device_keys().unwrap().sign(&signed);
    api.deposit_message(&ready.deposit).unwrap();
    assert_eq!(read(&bench), [Mail::Unreadable { id: id(21) }]);
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    assert_eq!(
        letters.refuse(&id(21), RefusalReason::Unreadable, None),
        Ok(MessageState::Refused)
    );
    assert!(read(&bench).is_empty());
}

#[test]
fn a_phone_reads_how_its_messages_stand_and_why_one_was_refused() {
    let bench = bench();
    let api = phone(&bench);
    for n in [9, 10, 11] {
        let ready = write(&bench, n, "words", None);
        api.deposit_message(&ready.deposit).unwrap();
    }
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    letters
        .refuse(&id(10), RefusalReason::SessionGone, None)
        .unwrap();
    letters
        .refuse(&id(11), RefusalReason::SessionMoved, Some(id(5)))
        .unwrap();
    let mut stand = stands(&bench.client, &[id(9), id(10), id(11), id(77)]).unwrap();
    stand.sort_by_key(|stand| stand.id);
    let told: Vec<_> = stand
        .into_iter()
        .map(|stand| (stand.id, stand.state, stand.reason))
        .collect();
    assert_eq!(
        told,
        [
            (id(9), MessageState::Waiting, None),
            (
                id(10),
                MessageState::Refused,
                Some(refusal(RefusalReason::SessionGone, None))
            ),
            (
                id(11),
                MessageState::Refused,
                Some(refusal(RefusalReason::SessionMoved, Some(id(5))))
            ),
        ]
    );
}

#[test]
fn a_message_waits_three_days_from_when_it_was_written() {
    const WAITS: u64 = 3 * 24 * 60 * 60;
    let bench = bench();
    let api = phone(&bench);
    let state = |message: Message| message.state;
    let at = |now: u64| bench.desk.server.state().now = now;
    let began = bench.desk.server.state().now;
    let nine = write(&bench, 9, "words", None);
    let ten = write(&bench, 10, "words", None);
    let written = nine.deposit.written;
    let told = || stands(&bench.client, &[id(9)]).unwrap()[0].clone();

    // Left there a day after it was written, it has two more.
    at(written + WAITS / 3);
    api.deposit_message(&nine.deposit).unwrap();
    assert_eq!(told().expires, Some(written + WAITS));
    at(written + WAITS - 1);
    assert_eq!(told().state, MessageState::Waiting);
    at(written + WAITS);
    let ended = (told().state, told().expires);
    assert_eq!(ended, (MessageState::Expired, None));
    assert!(read(&bench).is_empty());

    // One that comes only then is told the same however it is asked about.
    let expired = Ok(MessageState::Expired);
    assert_eq!(api.deposit_message(&ten.deposit).map(state), expired);
    let back = api.take_back_message(&id(10), &ten.take_back);
    assert_eq!(back.map(state), expired);
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    let claimed = letters.claim(&id(10), &bench.device, ten.deposit.written);
    assert_eq!(claimed, Ok(Claimed::Ended));
    assert_eq!(stands(&bench.client, &[id(10)]), Ok(vec![]));

    // Written by a clock that is ahead, it counts from when it was left.
    at(began - 60 * 60);
    let eleven = write(&bench, 11, "words", None);
    api.deposit_message(&eleven.deposit).unwrap();
    let expires = bench.desk.server.state().mailbox.held[&id(11)].expires;
    assert_eq!(expires, began - 60 * 60 + WAITS);
}

#[test]
fn the_fake_account_answers_a_deposit_as_the_service_does() {
    let bench = bench();
    let api = phone(&bench);
    let state = |message: Message| message.state;
    let status = |ready: &Ready| {
        let deposit = serde_json::to_vec(&ready.deposit).unwrap();
        let request = Request {
            method: Method::Post,
            body: Some(deposit.into()),
            ..Request::get(&format!("{BASE}/v1/messages"))
        };
        bench.desk.world.fake.send(&request).unwrap().status
    };
    // An ended message is still known by what it held.
    let nine = write(&bench, 9, "words", None);
    let other = write(&bench, 9, "other words", None);
    assert_eq!(status(&nine), 201);
    let ended = api.take_back_message(&id(9), &nine.take_back);
    assert_eq!(ended.map(state), Ok(MessageState::TakenBack));
    assert_eq!(
        api.deposit_message(&nine.deposit).map(state),
        Ok(MessageState::TakenBack)
    );
    assert_eq!(status(&other), 400);

    // One that ended before it was deposited held nothing yet.
    let ten = write(&bench, 10, "words", None);
    api.take_back_message(&id(10), &ten.take_back).unwrap();
    assert_eq!(status(&ten), 201);
    assert_eq!(status(&write(&bench, 10, "other words", None)), 201);

    // One too old is answered as any other deposit, and is not kept.
    let eleven = write(&bench, 11, "words", None);
    bench.desk.server.state().now += 3 * 24 * 60 * 60;
    assert_eq!(status(&eleven), 201);
    let expired = Ok(MessageState::Expired);
    assert_eq!(api.deposit_message(&eleven.deposit).map(state), expired);
    assert_eq!(stands(&bench.client, &[id(11)]), Ok(vec![]));
}

#[test]
fn a_reason_under_a_newer_key_is_read_with_it_or_the_message_is_not_settled() {
    let bench = bench();
    let api = phone(&bench);
    for n in [9, 10, 11] {
        let ready = write(&bench, n, "words", None);
        api.deposit_message(&ready.deposit).unwrap();
    }
    rotate(&bench.desk, &[]);
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    for n in [10, 11] {
        letters
            .refuse(&id(n), RefusalReason::SessionMoved, Some(id(5)))
            .unwrap();
    }
    let told = || {
        let mut stands = stands(&bench.client, &[id(9), id(10), id(11)]).unwrap();
        stands.sort_by_key(|stand| stand.id);
        let told = stands.into_iter().map(|stand| (stand.state, stand.reason));
        told.collect::<Vec<_>>()
    };
    let waits = (MessageState::Waiting, None);
    let not_yet = (MessageState::Unknown, None);
    let keys = || "account/keys".to_string();
    bench.desk.server.state().unreachable.insert(keys());
    assert_eq!(told(), [waits, not_yet, not_yet]);
    bench.desk.server.state().unreachable.remove(&keys());
    let moved = refusal(RefusalReason::SessionMoved, Some(id(5)));
    let moved = (MessageState::Refused, Some(moved));
    assert_eq!(told(), [waits, moved, moved]);

    // One under a key the account does not tell of yet, and one that is no
    // reason at all.
    let change = |n: u8, change: &dyn Fn(&mut Vec<u8>)| {
        let mut state = bench.desk.server.state();
        let held = state.mailbox.held.get_mut(&id(n)).unwrap();
        change(&mut held.reason.as_mut().unwrap().0);
    };
    change(10, &|sealed| {
        sealed[1..5].copy_from_slice(&9_u32.to_be_bytes())
    });
    change(11, &|sealed| *sealed.last_mut().unwrap() ^= 1);
    assert_eq!(told(), [waits, not_yet, (MessageState::Refused, None)]);
}

#[test]
fn a_service_without_a_mailbox_is_off() {
    let bench = Bench::new();
    let api = phone(&bench);
    assert_eq!(state(&api), Ok(MessagesState::Off));
    bench.desk.server.state().mailbox.state = Some(MessagesState::Unknown);
    assert_eq!(state(&api), Ok(MessagesState::Off));
    bench.desk.server.state().mailbox.state = Some(MessagesState::Paused);
    assert_eq!(state(&api), Ok(MessagesState::Paused));
}

#[test]
fn what_is_kept_on_the_phone_reads_back_as_the_same_bytes() {
    let bench = bench();
    let ready = write(&bench, 9, "private words", None);
    let kept = serde_json::to_string(&ready).unwrap();
    assert!(!kept.contains("private"));
    assert_eq!(serde_json::from_str::<Ready>(&kept).unwrap(), ready);
}

#[test]
fn no_message_is_taken_while_a_removal_is_withheld() {
    use crate::account_crypto::removals::RemovalLog;
    use crate::account_crypto::wire::RemovalHead;
    use crate::relay_client::{host_removals_path, save_removals, KeptRemovals};

    let bench = bench();
    let ready = write(&bench, 20, "words", None);
    phone(&bench).deposit_message(&ready.deposit).unwrap();
    let record = bench.desk.world.record();
    let keep = |wanted| {
        let kept = KeptRemovals {
            log: RemovalLog::default(),
            device: id(2),
            aspks: vec![record.trusted().unwrap().aspk.clone()],
            wanted,
        };
        let folder = bench.desk.world.client.store().folder().to_path_buf();
        save_removals(&host_removals_path(&folder), record.id(), &kept).unwrap();
    };
    let allowed = || {
        let letters = Letters::open(&bench.desk.world.client).unwrap();
        letters.phone(&bench.device).unwrap()
    };
    // The phone said it holds a removal the account's log does not give.
    let head = RemovalHead {
        seq: 1,
        hash: [7; 32].into(),
    };
    keep([(bench.device, head)].into());
    assert!(read(&bench).is_empty());
    assert_eq!(allowed(), Phone::Withheld);
    keep(Default::default());
    assert_eq!(texts(&read(&bench)), ["words"]);
    assert!(matches!(allowed(), Phone::Allowed(_)));
}

#[test]
fn a_removal_read_once_stands_though_the_server_leaves_it_out_later() {
    use crate::account_crypto::removals::sign_removal;
    use crate::account_crypto::wire::RemovalHead;

    let bench = bench();
    let ready = write(&bench, 20, "words", None);
    phone(&bench).deposit_message(&ready.deposit).unwrap();
    let stands = || {
        let letters = Letters::open(&bench.desk.world.client).unwrap();
        letters.phone(&bench.device)
    };
    assert!(matches!(stands(), Ok(Phone::Allowed(_))));

    // Another device removed the phone, which only the service told of.
    let desk = keys::held(&bench.desk.world.client).unwrap();
    let mut statement = sign_removal(
        desk.device_keys().unwrap(),
        &id(1),
        &RemovalHead::EMPTY,
        &bench.device,
        &id(2),
        1,
    );
    {
        let mut state = bench.desk.server.state();
        statement.by_certificate = Some(state.devices[&id(2)].certificate.clone());
        state.removals = vec![statement];
    }
    let remote = bench.desk.world.client.store().folder().join("remote");
    // What was read cannot be kept, so no phone is said to be known.
    std::fs::remove_dir_all(&remote).ok();
    std::fs::write(&remote, "").unwrap();
    assert!(stands().is_err());
    std::fs::remove_file(&remote).unwrap();
    assert_eq!(stands(), Ok(Phone::Gone));

    bench.desk.server.state().removals.clear();
    for _ in 0..2 {
        assert_eq!(stands(), Ok(Phone::Gone));
        assert!(read(&bench).is_empty());
    }
    // It stands after the account's key changed too.
    rotate(&bench.desk, &[]);
    assert_eq!(stands(), Ok(Phone::Gone));
}

#[test]
fn a_removal_kept_under_a_key_that_leads_nowhere_still_counts() {
    use crate::account_crypto::removals::RemovalLog;
    use crate::relay_client::{removals_path, save_removals, KeptRemovals};

    let bench = bench();
    let ready = write(&bench, 20, "words", None);
    phone(&bench).deposit_message(&ready.deposit).unwrap();
    let held = keys::held(&bench.client).unwrap();
    let other = held.device_keys().unwrap().dsk_public();
    let kept = KeptRemovals {
        log: RemovalLog::from_parts(vec![[7; 32].into()], vec![bench.device]),
        device: id(2),
        aspks: vec![other],
        wanted: Default::default(),
    };
    let desk = &bench.desk.world.client;
    save_removals(&removals_path(desk.store().folder()), &id(1), &kept).unwrap();
    assert!(read(&bench).is_empty());
}

#[test]
fn the_mark_of_a_computer_that_collects_stays_as_its_version_is_told_again() {
    let bench = bench();
    let desk = &bench.desk.world.client;
    let letters = Letters::open(desk).unwrap();
    let marked = || {
        let machines = crate::account_devices::list(desk).unwrap();
        let of = |id: Id| machines.devices.iter().find(|machine| machine.id == id);
        let phone = of(bench.device).unwrap().collects_messages;
        (of(*letters.device()).unwrap().collects_messages, phone)
    };
    letters.mark_collects(true).unwrap();
    assert_eq!(marked(), (true, false));

    // The account holds another version, as after an update.
    let this = *letters.device();
    {
        let mut state = bench.desk.server.state();
        state.devices.get_mut(&this).unwrap().chord_version = "0.0.1".into();
    }
    assert_eq!(crate::account_devices::announce_version(desk), Ok(true));
    assert_eq!(marked(), (true, false));

    letters.mark_collects(false).unwrap();
    assert_eq!(marked(), (false, false));
}

#[test]
fn a_phone_whose_certificate_was_renewed_during_a_visit_is_not_gone() {
    let bench = bench();
    let ready = write(&bench, 20, "words", None);
    phone(&bench).deposit_message(&ready.deposit).unwrap();
    let before = Letters::open(&bench.desk.world.client).unwrap();
    rotate(&bench.desk, &[]);
    assert!(matches!(before.phone(&bench.device), Ok(Phone::Allowed(_))));
    let mut mail = vec![];
    before.read(|each| mail.push(each)).unwrap();
    assert_eq!(texts(&mail), ["words"]);
}

#[test]
fn a_phone_listed_under_a_key_not_trusted_here_is_not_known_and_one_not_listed_is_gone() {
    let bench = bench();
    let stands = || {
        let letters = Letters::open(&bench.desk.world.client).unwrap();
        letters.phone(&bench.device).unwrap()
    };
    let certificate = {
        let mut state = bench.desk.server.state();
        let own = state.devices[&id(2)].certificate.clone();
        let phone = state.devices.get_mut(&bench.device).unwrap();
        std::mem::replace(&mut phone.certificate, own)
    };
    assert_eq!(stands(), Phone::Withheld);
    {
        let mut state = bench.desk.server.state();
        state.devices.get_mut(&bench.device).unwrap().certificate = certificate;
    }
    assert!(matches!(stands(), Phone::Allowed(_)));
    bench.desk.server.state().devices.remove(&bench.device);
    assert_eq!(stands(), Phone::Gone);
}

#[test]
fn an_envelope_under_a_newer_key_opens_with_it_or_is_kept() {
    let bench = bench();
    let before = Letters::open(&bench.desk.world.client).unwrap();
    rotate(&bench.desk, &[]);
    keys::take_up(&bench.client).unwrap();
    let ready = write(&bench, 20, "new key", None);
    let sealed = ready.deposit.sealed.as_slice();
    let content = before.content(&id(20), &bench.device, sealed).unwrap();
    assert_eq!(content.unwrap().text, "new key");

    // An envelope of a key the account does not tell of yet.
    let mut ahead = sealed.to_vec();
    ahead[1..5].copy_from_slice(&9_u32.to_be_bytes());
    assert_eq!(crate::account_crypto::envelope::epoch_of(&ahead), Ok(9));
    assert!(before.content(&id(20), &bench.device, &ahead).is_err());
}

#[test]
fn a_claim_says_whether_the_message_ended_or_there_is_no_mailbox() {
    let bench = bench();
    let api = phone(&bench);
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    let claim = |n: u8, written| letters.claim(&id(n), &bench.device, written);
    let written = |n: u8, state| {
        let ready = write(&bench, n, "one", None);
        api.deposit_message(&ready.deposit).unwrap();
        let mut server = bench.desk.server.state();
        server.mailbox.held.get_mut(&id(n)).unwrap().state = state;
        ready.deposit.written
    };
    for (n, state) in [
        (9, MessageState::Expired),
        (10, MessageState::Refused),
        (11, MessageState::TakenBack),
    ] {
        let at = written(n, state);
        assert_eq!(claim(n, at), Ok(Claimed::Ended), "{state:?}");
    }
    let at = written(12, MessageState::Waiting);
    assert_eq!(claim(12, at + 1), Ok(Claimed::Ended));
    assert_eq!(
        letters.claim(&id(13), &id(77), at),
        Ok(Claimed::Ended),
        "of a phone the account does not know"
    );

    bench.desk.server.state().mailbox.state = Some(MessagesState::Paused);
    assert_eq!(claim(12, at), Ok(OURS));
    assert_eq!(claim(14, at), Ok(Claimed::NoMailbox));
    bench.desk.server.state().mailbox.state = None;
    assert_eq!(claim(14, at), Ok(Claimed::NoMailbox));
}

#[test]
fn a_claim_made_again_still_says_that_the_message_was_asked_back() {
    let bench = bench();
    let api = phone(&bench);
    let ready = write(&bench, 9, "one", None);
    api.deposit_message(&ready.deposit).unwrap();
    let letters = Letters::open(&bench.desk.world.client).unwrap();
    let claim = || letters.claim(&id(9), &bench.device, ready.deposit.written);
    assert_eq!(claim(), Ok(OURS));
    // The answer was lost, and the phone asks for the message back.
    api.take_back_message(&id(9), &ready.take_back).unwrap();
    for _ in 0..2 {
        assert_eq!(claim(), Ok(Claimed::Taken { asked_back: true }));
    }
}

#[test]
fn a_computer_a_message_is_sent_on_to_is_one_with_a_verified_certificate_that_collects() {
    let bench = bench();
    let ask = |n: u8| computer(&bench.client, &id(n));
    let mut listed = bench.desk.world.device(5, "Juniper");
    listed.collects_messages = true;
    let list = |device: &crate::account_crypto::wire::Device| {
        let mut state = bench.desk.server.state();
        state.devices.insert(device.id, device.clone());
    };
    assert_eq!(ask(5), Ok(Computer::Gone));
    list(&listed);
    assert_eq!(ask(5), Ok(Computer::Collects));
    listed.collects_messages = false;
    list(&listed);
    assert_eq!(ask(5), Ok(Computer::CollectsNone));

    // A certificate made for another device is none of this one's.
    listed.collects_messages = true;
    listed.certificate = bench.desk.world.device(6, "Another").certificate;
    list(&listed);
    assert_eq!(ask(5), Ok(Computer::Withheld));

    let mut phone = bench.desk.world.device(6, "Pixel");
    phone.platform = Platform::Android;
    phone.collects_messages = true;
    list(&phone);
    assert_eq!(ask(6), Ok(Computer::Gone));
}
