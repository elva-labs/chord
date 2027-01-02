//! Both halves of a phone pairing in one process, against the fake API.

use super::desktop::{self, DesktopPairing, NotMe, Status as DesktopStatus};
use super::phone::{self, Joining, Paired, Status as PhoneStatus};
use super::Error;
use crate::account_api::fake::clock::FakeClock;
use crate::account_api::fake::machine::{id, World};
use crate::account_api::fake::server::{
    Server, ANSWER_LIFETIME, CODE_LIFETIME, DEVICE_LIMIT, JOIN_LIFETIME,
};
use crate::account_api::fake::BASE;
use crate::account_api::{self, Api};
use crate::account_crypto::device::verify_certificate;
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::envelope::open_label;
use crate::account_crypto::keyring;
use crate::account_crypto::phone_pairing::{PhoneJoiner, PhoneSelf};
use crate::account_crypto::wire::{AccountKeys, ErrorBody, ErrorCode, Id, Platform};
use crate::account_signin::http::Method;
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::{AccountStore, Profile};
use crate::scratch::Scratch;

const ME: PhoneSelf<'static> = PhoneSelf {
    platform: Platform::Android,
    chord_version: "1.0.0",
    name: "Pixel 9",
};

/// The account on the fake API, with the desktop registered as device 2.
pub(crate) struct Desk {
    pub(crate) world: World,
    pub(crate) server: Server,
}

impl Desk {
    pub(crate) fn new() -> Self {
        let world = World::new();
        let server = Server::default();
        server.serve(&world.fake);
        world
            .store
            .update(&id(1), |record| {
                record.set_profile(Profile {
                    login: Some("octocat".into()),
                    picture: Some("https://avatars.example/u/1".into()),
                    name: None,
                });
                Ok(())
            })
            .unwrap();
        let record = world.record();
        let secrets = record.key().unwrap().derive(&id(1));
        {
            let mut state = server.state();
            state.now = 1_000_000;
            state.keys = Some(AccountKeys {
                aspk: secrets.aspk(),
                keyring: keyring::seal(&secrets.kek, &id(1), record.epoch_keys().unwrap()),
                rotations: Vec::new(),
            });
            state.devices.insert(id(2), world.device(2, "Studio iMac"));
        }
        Desk { world, server }
    }

    fn open(&self) -> DesktopPairing {
        desktop::open(&self.world.client, "Studio iMac").unwrap()
    }

    fn poll(&self, pairing: &mut DesktopPairing) -> Result<DesktopStatus, Error> {
        pairing.poll(&self.world.client)
    }

    fn pass(&self, seconds: u64) {
        self.server.state().now += seconds;
    }
}

/// A phone with no account: its own keychain and a client with no token.
pub(crate) struct Phone {
    pub(crate) home: Scratch,
    pub(crate) chain: MemoryKeychain,
    pub(crate) store: AccountStore,
    pub(crate) api: Api,
}

impl Phone {
    pub(crate) fn new(desk: &Desk) -> Self {
        let home = Scratch::new("account-phone");
        let chain = MemoryKeychain::default();
        let store = AccountStore::new(chain.clone(), home.path());
        let api = Api::without_sign_in(BASE, desk.world.fake.clone())
            .unwrap()
            .pausing_for_nothing();
        Phone {
            home,
            chain,
            store,
            api,
        }
    }

    /// The same keychain through a new store, as after a restart.
    fn restarted(&self) -> AccountStore {
        AccountStore::new(self.chain.clone(), self.home.path())
    }

    fn joined(&self, text: &str) -> Joining {
        let entered = phone::read_code(text, BASE).unwrap();
        let mut joining = phone::look_up(&self.api, &self.store, entered, &ME).unwrap();
        joining.join(&self.api).unwrap();
        joining
    }

    fn poll(&self, joining: &mut Joining) -> Result<PhoneStatus, Error> {
        joining.poll(&self.api, &self.store)
    }

    /// A client signed in as the paired phone's device, as chunk 5's
    /// ticket will make one.
    fn signed_in(&self, desk: &Desk, paired: &Paired) -> Api {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let claims = serde_json::json!({"sub": id(1), "did": paired.device});
        let access = format!(
            "e30.{}.sig",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap())
        );
        self.store
            .update(&id(1), |record| {
                record.set_tokens(crate::account_store::Tokens::new(
                    zeroize::Zeroizing::new(access),
                    crate::account_signin::now() + 3600,
                    zeroize::Zeroizing::new("refresh".into()),
                ));
                Ok(())
            })
            .unwrap();
        let client =
            crate::account_signin::Client::new(BASE, desk.world.fake.clone(), self.store.clone())
                .unwrap();
        Api::of_sign_in(std::sync::Arc::new(client), desk.world.fake.clone()).unwrap()
    }
}

fn link_of(pairing: &DesktopPairing) -> String {
    match pairing.status() {
        DesktopStatus::Open { link, .. } => link,
        other => panic!("not open: {other:?}"),
    }
}

fn code_of(pairing: &DesktopPairing) -> String {
    match pairing.status() {
        DesktopStatus::Open { code, .. } => code,
        other => panic!("not open: {other:?}"),
    }
}

fn digits_of_phone(status: &PhoneStatus) -> String {
    match status {
        PhoneStatus::Compare { digits, .. } => digits.replace(' ', ""),
        other => panic!("nothing to compare: {other:?}"),
    }
}

/// The phone joined and shows the digits to enter.
fn to_digits(desk: &Desk, phone: &Phone, pairing: &mut DesktopPairing) -> (Joining, String) {
    let mut joining = phone.joined(&link_of(pairing));
    assert_eq!(phone.poll(&mut joining).unwrap(), PhoneStatus::Waiting);
    let request = desk.poll(pairing).unwrap();
    let shown = phone.poll(&mut joining).unwrap();
    assert!(matches!(request, DesktopStatus::Request { .. }));
    (joining, digits_of_phone(&shown))
}

/// The requests sent to a path, in order, with their bodies.
fn bodies(desk: &Desk, path_end: &str) -> Vec<Vec<u8>> {
    desk.world
        .fake
        .sent()
        .into_iter()
        .filter(|sent| sent.method == Method::Post && sent.path().ends_with(path_end))
        .map(|sent| sent.body.unwrap())
        .collect()
}

fn paired(status: PhoneStatus) -> Paired {
    match status {
        PhoneStatus::Paired(paired) => paired,
        other => panic!("not paired: {other:?}"),
    }
}

/// Checks that the phone is a device of the account, as the desktop added
/// it, and that it keeps what it needs.
fn assert_phone_is_a_device(desk: &Desk, phone: &Phone, paired: &Paired) {
    let device = desk.server.state().devices[&paired.device].clone();
    assert_eq!(device.added_by, Some(id(2)));
    assert_eq!(device.platform, Platform::Android);
    assert_eq!(device.chord_version, "1.0.0");
    let record = desk.world.record();
    let label = open_label(
        record.epoch_keys().unwrap(),
        &id(1),
        &device.id,
        &device.label.0,
    );
    assert_eq!(label.unwrap(), "Pixel 9");
    let aspk = record.trusted().unwrap().aspk.clone();
    verify_certificate(&aspk, &id(1), &device.id, &device.certificate).unwrap();

    let kept = phone.restarted().load().unwrap().unwrap();
    assert_eq!(kept.id(), &id(1));
    assert_eq!(
        kept.key().unwrap().as_bytes(),
        record.key().unwrap().as_bytes()
    );
    assert_eq!(kept.device(), Some(&device.id));
    let keys = kept.device_keys().unwrap();
    assert_eq!(keys.dsk_public(), device.certificate.dsk);
    assert_eq!(keys.dxk_public(), device.certificate.dxk);
    assert!(kept.phone_finish().is_none());
    // It trusts the ASPK the key derives, at the epoch the desktop was at.
    assert_eq!(kept.trusted(), record.trusted());
    assert_eq!(kept.highest_seen(), record.trusted().unwrap().epoch);
    assert!(kept.epoch_keys().is_none());
    let profile = kept.profile().unwrap();
    assert_eq!(profile.login.as_deref(), Some("octocat"));
    assert_eq!(paired.login, "octocat");
    assert_eq!(paired.avatar, "https://avatars.example/u/1");
}

/// An account with a desktop and a phone paired by it, and the phone's
/// client, whose clock is the server's.
pub(crate) fn paired_phone() -> (Desk, Phone, crate::account_signin::Client, Id) {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let device = paired(phone.poll(&mut joining).unwrap()).device;
    let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
    let (record, api, _) = client.account_snapshot().unwrap();
    crate::account_devices::remember(&client, &record, &api.devices().unwrap()).unwrap();
    (desk, phone, client, device)
}

/// The desktop makes a new account key, leaving out `take_out`.
pub(crate) fn rotate(desk: &Desk, take_out: &[Id]) {
    use crate::account_keys::new_key::{make, plan};
    let plan = plan(&desk.world.client).unwrap();
    make(&desk.world.client, &plan, take_out, 2_000).unwrap();
}

#[test]
fn a_paused_phone_can_cancel_or_complete_a_replacement_without_losing_its_account() {
    use crate::account_phone::keys::take_up;
    let (desk, phone, client, original) = paired_phone();
    take_up(&client).unwrap();
    rotate(&desk, &[]);
    desk.server.state().keys.as_mut().unwrap().rotations[0].device_proof = None;
    assert!(take_up(&client).is_err());
    for accepted in [false, true] {
        let mut pairing = desk.open();
        let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
        pairing.add(&desk.world.client, &digits).unwrap();
        let next = paired(phone.poll(&mut joining).unwrap()).device;
        assert!(desk.server.state().devices.contains_key(&original));
        assert_eq!(
            phone.store.finish_phone_replacement(accepted).unwrap(),
            !accepted
        );
        let held = phone.store.load().unwrap().unwrap();
        assert_eq!(held.needs_setup(), !accepted);
        assert_eq!(
            held.device(),
            Some(if accepted { &next } else { &original })
        );
        if accepted {
            assert!(held.retired()[0].epoch_keys.is_some());
            crate::account_records::Reader::new(client.clone())
                .refresh()
                .unwrap();
            assert!(!desk.server.state().devices.contains_key(&original));
            assert!(desk.server.state().devices.contains_key(&next));
        } else {
            assert!(desk.server.state().devices.contains_key(&original));
        }
    }
}

#[test]
fn a_phone_pairs_by_scanning() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    assert!(link_of(&pairing).starts_with(&format!("{BASE}/phone#1.")));
    assert_eq!(desk.poll(&mut pairing).unwrap(), pairing.status());

    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    match pairing.status() {
        DesktopStatus::Request {
            name,
            platform,
            chord_version,
            ..
        } => {
            assert_eq!(name, "Pixel 9");
            assert_eq!(platform, Platform::Android);
            assert_eq!(chord_version, "1.0.0");
        }
        other => panic!("{other:?}"),
    }
    match phone.poll(&mut joining).unwrap() {
        PhoneStatus::Compare { desktop, .. } => assert_eq!(desktop, "Studio iMac"),
        other => panic!("{other:?}"),
    }

    let adding = pairing.add(&desk.world.client, &digits).unwrap();
    let DesktopStatus::Adding { phone: drawn } = adding else {
        panic!("{adding:?}");
    };
    let paired = paired(phone.poll(&mut joining).unwrap());
    assert_eq!(paired.device, drawn);
    assert_eq!(paired.account, id(1));
    assert_eq!(
        desk.poll(&mut pairing).unwrap(),
        DesktopStatus::Added { phone: drawn }
    );
    assert_phone_is_a_device(&desk, &phone, &paired);
    assert!(desk.server.state().phone_pairings.is_empty());

    // The phone's side carried no token; the desktop's did.
    for sent in desk.world.fake.sent() {
        let phones = ["/offer", "/join", "/poll", "/finish"]
            .iter()
            .any(|end| sent.path().ends_with(end));
        assert_eq!(
            sent.header("authorization").is_none(),
            phones,
            "{}",
            sent.path()
        );
    }
}

#[test]
fn a_server_join_cannot_get_an_answer_or_retry_after_a_wrong_entry() {
    let desk = Desk::new();
    let server = Phone::new(&desk);
    let mut pairing = desk.open();
    // The service has the id and public offer but never sees the code or link.
    let id = *pairing.pairing();
    let offer = server.api.phone_pairing_offer(&id).unwrap();
    let join = PhoneJoiner::join(id, &offer, &ME).unwrap();
    server.api.join_phone_pairing(&id, join.request()).unwrap();
    desk.poll(&mut pairing).unwrap();
    let reveal = server
        .api
        .poll_phone_pairing(&id, &join.secret())
        .unwrap()
        .reveal
        .unwrap();
    let correct = join
        .open_reveal(reveal.as_slice())
        .unwrap()
        .digits
        .as_string();
    desk.server.state().offline = true;
    let wrong = if correct == "000000" {
        "000001"
    } else {
        "000000"
    };
    assert_eq!(
        pairing.add(&desk.world.client, wrong),
        Err(Error::WrongDigits)
    );
    assert_eq!(pairing.status(), DesktopStatus::Cancelled);
    assert_eq!(
        pairing.add(&desk.world.client, &correct),
        Err(Error::NotNow)
    );
    assert!(bodies(&desk, "/answer").is_empty());
    assert!(desk.server.state().phone_pairings[&id].answer.is_none());
}

#[test]
fn a_phone_pairs_by_typing_the_code() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let typed = code_of(&pairing).to_lowercase().replace(' ', "-");
    let mut joining = phone.joined(&typed);
    desk.poll(&mut pairing).unwrap();
    let shown = phone.poll(&mut joining).unwrap();
    let digits = digits_of_phone(&shown);
    pairing.add(&desk.world.client, &digits).unwrap();
    let paired = paired(phone.poll(&mut joining).unwrap());
    assert_phone_is_a_device(&desk, &phone, &paired);
}

#[test]
fn a_code_is_read_only_for_this_account_service() {
    let desk = Desk::new();
    let pairing = desk.open();
    let link = link_of(&pairing);
    let elsewhere = link.replace(BASE, "https://evil.example");
    assert_eq!(phone::read_code(&elsewhere, BASE), Err(Error::OtherIssuer));
    assert_eq!(phone::read_code("HX4F 9KQ", BASE), Err(Error::BadCode));
    assert_eq!(
        phone::read_code(&format!("{link}x"), BASE),
        Err(Error::BadCode)
    );
    let entered = phone::read_code(&link, BASE).unwrap();
    assert!(entered.scanned());
    assert!(!phone::read_code(&code_of(&pairing), BASE)
        .unwrap()
        .scanned());
}

#[test]
fn a_scanned_code_whose_commitment_was_replaced_is_refused_before_anything_is_sent() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    for kept in desk.server.state().phone_pairings.values_mut() {
        kept.open.commitment = [0x55; 32].into();
    }
    let entered = phone::read_code(&link_of(&pairing), BASE).unwrap();
    let refused = phone::look_up(&phone.api, &phone.store, entered, &ME).unwrap_err();
    assert_eq!(refused.error, Error::CommitmentMismatch);
    // The offer was read: the code is used up.
    assert_eq!(refused.entered, None);
    assert!(bodies(&desk, "/join").is_empty());
}

#[test]
fn a_code_is_handed_back_only_when_no_offer_was_read() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    let offer = format!("phone-pairings/{}/offer", pairing.pairing());
    desk.server.state().unreachable.insert(offer);
    let entered = phone::read_code(&link_of(&pairing), BASE).unwrap();
    let failed = phone::look_up(&phone.api, &phone.store, entered, &ME).unwrap_err();
    assert!(matches!(
        failed.error,
        Error::Api(account_api::Error::Unreachable(_))
    ));
    let entered = failed.entered.expect("no offer was read");
    desk.server.state().unreachable.clear();
    let mut joining = phone::look_up(&phone.api, &phone.store, entered, &ME).unwrap();
    joining.join(&phone.api).unwrap();
    assert_eq!(bodies(&desk, "/join").len(), 1);
}

#[test]
fn a_typed_code_whose_commitment_or_key_was_replaced_ends_at_the_desktop() {
    for replace_key in [false, true] {
        let desk = Desk::new();
        let phone = Phone::new(&desk);
        let mut pairing = desk.open();
        for kept in desk.server.state().phone_pairings.values_mut() {
            if replace_key {
                kept.open.xwing = DeviceKeys::generate().dxk_public();
            } else {
                kept.open.commitment = [0x55; 32].into();
            }
        }
        let mut joining = phone.joined(&code_of(&pairing));
        let error = desk.poll(&mut pairing).unwrap_err();
        assert!(matches!(error, Error::Message(_)), "{error:?}");
        assert_eq!(pairing.status(), DesktopStatus::Cancelled);
        assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Cancelled);
    }
}

#[test]
fn the_desktop_takes_one_join_and_no_other() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let mut joining = phone.joined(&link_of(&pairing));
    desk.poll(&mut pairing).unwrap();
    let digits = digits_of_phone(&phone.poll(&mut joining).unwrap());
    // The server shows another join afterwards.
    let offer = phone.api.phone_pairing_offer(pairing.pairing());
    assert_eq!(offer.unwrap_err(), account_api::Error::PairingClosed);
    let open = desk.server.state().phone_pairings[pairing.pairing()]
        .open
        .clone();
    let swapped = PhoneJoiner::join(
        *pairing.pairing(),
        &crate::account_crypto::wire::PhonePairingOffer {
            commitment: open.commitment,
            xwing: open.xwing,
            expires: 0,
        },
        &ME,
    )
    .unwrap();
    desk.server
        .state()
        .phone_pairings
        .get_mut(pairing.pairing())
        .unwrap()
        .join = Some(swapped.request().clone());
    assert_eq!(desk.poll(&mut pairing).unwrap_err(), Error::OtherJoin);
    assert_eq!(
        pairing.add(&desk.world.client, &digits).unwrap_err(),
        Error::OtherJoin
    );
}

#[test]
fn a_replaced_reveal_or_answer_is_refused_by_the_phone_and_nothing_is_kept() {
    // The reveal.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let mut joining = phone.joined(&link_of(&pairing));
    desk.poll(&mut pairing).unwrap();
    {
        let mut state = desk.server.state();
        let kept = state.phone_pairings.get_mut(pairing.pairing()).unwrap();
        kept.reveal.as_mut().unwrap().0[60] ^= 1;
    }
    assert!(matches!(phone.poll(&mut joining), Err(Error::Message(_))));

    // The answer.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    {
        let mut state = desk.server.state();
        let kept = state.phone_pairings.get_mut(pairing.pairing()).unwrap();
        kept.answer.as_mut().unwrap().sealed.0[40] ^= 1;
    }
    assert!(matches!(phone.poll(&mut joining), Err(Error::Message(_))));
    assert!(phone.store.load().unwrap().is_none());
    assert!(bodies(&desk, "/finish").is_empty());
}

#[test]
fn a_reveal_changed_after_the_phone_read_it_is_refused() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, _) = to_digits(&desk, &phone, &mut pairing);
    {
        let mut state = desk.server.state();
        let kept = state.phone_pairings.get_mut(pairing.pairing()).unwrap();
        kept.reveal.as_mut().unwrap().0[60] ^= 1;
    }
    assert!(matches!(phone.poll(&mut joining), Err(Error::Message(_))));
}

#[test]
fn a_second_phone_cannot_join() {
    let desk = Desk::new();
    let first = Phone::new(&desk);
    let second = Phone::new(&desk);
    let pairing = desk.open();
    let link = link_of(&pairing);
    // The second read the offer before the first joined.
    let entered = phone::read_code(&link, BASE).unwrap();
    let mut late = phone::look_up(&second.api, &second.store, entered, &ME).unwrap();
    first.joined(&link);
    assert_eq!(late.join(&second.api).unwrap_err(), Error::AlreadyJoined);
    // One that looks up afterwards is told at once.
    let entered = phone::read_code(&link, BASE).unwrap();
    assert_eq!(
        phone::look_up(&second.api, &second.store, entered, &ME)
            .unwrap_err()
            .error,
        Error::AlreadyJoined
    );
}

#[test]
fn a_join_whose_reply_was_lost_is_sent_again_byte_for_byte() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let entered = phone::read_code(&link_of(&pairing), BASE).unwrap();
    let mut joining = phone::look_up(&phone.api, &phone.store, entered, &ME).unwrap();
    desk.server.state().offline = true;
    assert!(matches!(
        joining.join(&phone.api),
        Err(Error::Api(account_api::Error::Unreachable(_)))
    ));
    desk.server.state().offline = false;
    joining.join(&phone.api).unwrap();
    let sent = bodies(&desk, "/join");
    assert!(sent.len() >= 2);
    assert!(sent.iter().all(|body| *body == sent[0]));
    desk.poll(&mut pairing).unwrap();
    let digits = digits_of_phone(&phone.poll(&mut joining).unwrap());
    pairing.add(&desk.world.client, &digits).unwrap();
    paired(phone.poll(&mut joining).unwrap());
}

#[test]
fn a_join_refused_as_closed_is_settled_by_a_poll() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    let entered = phone::read_code(&link_of(&pairing), BASE).unwrap();
    let mut joining = phone::look_up(&phone.api, &phone.store, entered, &ME).unwrap();
    // The join arrives and every answer is lost, the poll's too.
    desk.server.state().offline = true;
    assert!(joining.join(&phone.api).is_err());
    desk.server.state().offline = false;
    // The next try is refused as closed: the poll says it was this join.
    desk.world
        .fake
        .answer(409, &ErrorBody::new(ErrorCode::PairingClosed, ""));
    joining.join(&phone.api).unwrap();
    assert_eq!(phone.poll(&mut joining).unwrap(), PhoneStatus::Waiting);
    let sent = bodies(&desk, "/join");
    assert!(sent.len() >= 2);
    assert!(sent.iter().all(|body| *body == sent[0]));
}

#[test]
fn a_reveal_and_an_answer_whose_replies_were_lost_are_sent_again_byte_for_byte() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let mut joining = phone.joined(&link_of(&pairing));
    let id = *pairing.pairing();
    desk.server
        .state()
        .unreachable
        .insert(format!("phone-pairings/{id}/reveal"));
    assert!(desk.poll(&mut pairing).is_err());
    desk.server.state().unreachable.clear();
    desk.server
        .state()
        .lose
        .insert(format!("phone-pairings/{id}/reveal"));
    let request = desk.poll(&mut pairing).unwrap();
    let reveals = bodies(&desk, "/reveal");
    assert_eq!(reveals.len(), 5);
    assert!(reveals.iter().all(|body| *body == reveals[0]));
    assert!(matches!(request, DesktopStatus::Request { .. }));
    let digits = digits_of_phone(&phone.poll(&mut joining).unwrap());

    desk.server.state().offline = true;
    assert!(pairing.add(&desk.world.client, &digits).is_err());
    desk.server.state().offline = false;
    pairing.add(&desk.world.client, &digits).unwrap();
    let answers = bodies(&desk, "/answer");
    assert!(answers.len() >= 2);
    assert!(answers.iter().all(|body| *body == answers[0]));
    let paired = paired(phone.poll(&mut joining).unwrap());
    assert_eq!(
        desk.poll(&mut pairing).unwrap(),
        DesktopStatus::Added {
            phone: paired.device
        }
    );
}

#[test]
fn a_reveal_and_an_answer_read_in_one_poll_still_show_the_digits_first() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let mut joining = phone.joined(&link_of(&pairing));
    desk.poll(&mut pairing).unwrap();
    let reveal = desk.server.state().phone_pairings[pairing.pairing()]
        .reveal
        .clone()
        .unwrap();
    let digits = joining.preview_digits(reveal.as_slice());
    pairing.add(&desk.world.client, &digits).unwrap();
    let shown = phone.poll(&mut joining).unwrap();
    assert_eq!(digits, digits_of_phone(&shown));
    assert!(phone.store.load().unwrap().is_none());
    assert!(bodies(&desk, "/finish").is_empty());
    let paired = paired(phone.poll(&mut joining).unwrap());
    assert_phone_is_a_device(&desk, &phone, &paired);
}

#[test]
fn the_code_runs_out_after_five_minutes() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    desk.pass(CODE_LIFETIME);
    let entered = phone::read_code(&link_of(&pairing), BASE).unwrap();
    assert_eq!(
        phone::look_up(&phone.api, &phone.store, entered, &ME)
            .unwrap_err()
            .error,
        Error::UnknownCode
    );
    assert_eq!(desk.poll(&mut pairing).unwrap(), DesktopStatus::Expired);
}

#[test]
fn add_runs_out_five_minutes_after_the_join() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    // Joined at the last second of the code, the person still has five
    // minutes from the join.
    desk.pass(CODE_LIFETIME - 1);
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    desk.pass(JOIN_LIFETIME - 1);
    assert!(matches!(
        desk.poll(&mut pairing).unwrap(),
        DesktopStatus::Request { .. }
    ));
    desk.pass(1);
    assert_eq!(desk.poll(&mut pairing).unwrap(), DesktopStatus::Expired);
    assert_eq!(
        pairing.add(&desk.world.client, &digits).unwrap_err(),
        Error::NotNow
    );
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Expired);
}

#[test]
fn finishing_runs_out_ten_minutes_after_the_answer() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    desk.pass(ANSWER_LIFETIME);
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Expired);
    assert_eq!(desk.poll(&mut pairing).unwrap(), DesktopStatus::Expired);
    assert!(phone.store.load().unwrap().is_none());
}

#[test]
fn abandoning_an_unfinished_replacement_checks_the_restored_account() {
    let (desk, phone, client, original) = paired_phone();
    crate::account_phone::keys::take_up(&client).unwrap();
    rotate(&desk, &[]);
    desk.server.state().keys.as_mut().unwrap().rotations[0].device_proof = None;
    assert!(crate::account_phone::keys::take_up(&client).is_err());
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    desk.server
        .state()
        .unreachable
        .insert(format!("phone-pairings/{}/finish", pairing.pairing()));
    assert!(matches!(
        phone.poll(&mut joining),
        Err(Error::Api(account_api::Error::Unreachable(_)))
    ));
    assert_eq!(
        phone::prepare_account(&phone.store, &id(9)),
        Err(Error::OtherAccount)
    );
    let restored = phone.store.load().unwrap().unwrap();
    assert_eq!(restored.device(), Some(&original));
    assert!(restored.needs_setup());
}

#[test]
fn a_finish_cut_short_by_a_restart_is_made_again() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().unreachable.insert(finish);
    assert!(matches!(
        phone.poll(&mut joining),
        Err(Error::Api(account_api::Error::Unreachable(_)))
    ));
    let kept = phone.restarted().load().unwrap().unwrap();
    assert!(kept.phone_finish().is_some());
    drop(joining);

    desk.server.state().unreachable.clear();
    let store = phone.restarted();
    let paired = phone::resume(&phone.api, &store).unwrap().unwrap();
    assert_phone_is_a_device(&desk, &phone, &paired);
    assert_eq!(phone::resume(&phone.api, &store).unwrap(), None);
}

#[test]
fn a_finish_whose_reply_was_lost_is_settled_by_a_ticket() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().lose.insert(finish);
    assert!(phone.poll(&mut joining).is_err());
    assert_eq!(bodies(&desk, "/finish").len(), 1);
    // The device was made; the second finish finds no pairing.
    assert_eq!(
        phone.poll(&mut joining).unwrap_err(),
        Error::FinishUnsettled
    );
    assert_eq!(
        phone::resume(&phone.api, &phone.restarted()).unwrap_err(),
        Error::FinishUnsettled
    );
    // A ticket would say the phone is a device.
    phone::settle(&phone.store, true).unwrap();
    let kept = phone.restarted().load().unwrap().unwrap();
    assert!(kept.phone_finish().is_none());
    assert!(kept.key().is_some() && kept.device().is_some());

    // A phone that is not a device drops what it kept.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().unreachable.insert(finish);
    assert!(phone.poll(&mut joining).is_err());
    phone::settle(&phone.store, false).unwrap();
    assert!(phone.restarted().load().unwrap().is_none());
}

#[test]
fn a_ticket_asked_for_while_the_finish_is_pending_keeps_the_keys() {
    use crate::account_signin::Error as SigninError;

    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().unreachable.insert(finish);
    assert!(phone.poll(&mut joining).is_err());

    // The finish never reached the API, so it answers that this is no
    // device; the phone keeps everything and the finish goes on.
    let clock = FakeClock::at(desk.server.state().now);
    let client = crate::account_signin::Client::phone(
        BASE,
        desk.world.fake.clone(),
        phone.store.clone(),
        clock,
    )
    .unwrap();
    assert_eq!(
        client.access_token().unwrap_err(),
        SigninError::Refused("device_revoked".into())
    );
    let kept = phone.restarted().load().unwrap().unwrap();
    assert!(kept.device_keys().is_some() && kept.key().is_some());
    assert!(kept.phone_finish().is_some());

    desk.server.state().unreachable.clear();
    let paired = phone::resume(&phone.api, &phone.restarted())
        .unwrap()
        .unwrap();
    assert_phone_is_a_device(&desk, &phone, &paired);
    assert!(client.access_token().is_ok());
}

/// A phone whose finish found no pairing, because the reply to the call
/// that made it a device was lost.
fn unsettled(desk: &Desk, phone: &Phone) -> Joining {
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(desk, phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().lose.insert(finish);
    assert!(phone.poll(&mut joining).is_err());
    assert_eq!(
        phone.poll(&mut joining).unwrap_err(),
        Error::FinishUnsettled
    );
    joining
}

pub(crate) fn phone_client(
    desk: &Desk,
    phone: &Phone,
    clock: FakeClock,
) -> crate::account_signin::Client {
    crate::account_signin::Client::phone(BASE, desk.world.fake.clone(), phone.store.clone(), clock)
        .unwrap()
}

#[test]
fn a_ticket_settles_an_unfinished_finish_whose_device_was_made() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let joining = unsettled(&desk, &phone);
    let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
    assert!(phone::settle_by_ticket(&phone.store, &client, joining.pairing()).unwrap());
    let kept = phone.restarted().load().unwrap().unwrap();
    assert!(kept.phone_finish().is_none());
    assert!(kept.key().is_some() && kept.device().is_some());
    assert_eq!(phone::resume(&phone.api, &phone.restarted()).unwrap(), None);
}

#[test]
fn a_phone_whose_clock_is_wrong_settles_and_gets_its_token() {
    for offset in [-3600_i64, 3600] {
        let desk = Desk::new();
        let phone = Phone::new(&desk);
        let joining = unsettled(&desk, &phone);
        let wrong = desk.server.state().now.saturating_add_signed(offset);
        let client = phone_client(&desk, &phone, FakeClock::at(wrong));
        assert!(phone::settle_by_ticket(&phone.store, &client, joining.pairing()).unwrap());

        // The first request was refused for its time, the second carried
        // the API's.
        let requests = desk
            .world
            .fake
            .sent()
            .into_iter()
            .filter(|sent| sent.path() == "/v1/device-tickets")
            .count();
        assert_eq!(requests, 2);
        let now = desk.server.state().now;
        assert_eq!(desk.server.state().tickets.taken, vec![now]);
        let kept = phone.restarted().load().unwrap().unwrap();
        assert!(kept.phone_finish().is_none());
        assert!(kept.key().is_some() && kept.device().is_some());
        assert!(client.access_token().is_ok());
    }
}

#[test]
fn a_removed_phone_is_refused_a_token_and_drops_what_it_kept() {
    // The phone is a device its finish did not hear of, and was removed.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let joining = unsettled(&desk, &phone);
    let device = phone.restarted().load().unwrap().unwrap().device().copied();
    desk.server.state().removed.insert(device.unwrap());
    let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
    assert!(!phone::settle_by_ticket(&phone.store, &client, joining.pairing()).unwrap());
    assert!(phone.restarted().load().unwrap().is_none());

    // A phone that finished is signed out by the refusal: it forgets its
    // keys and keeps what it trusts and its device id.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let paired = paired(phone.poll(&mut joining).unwrap());
    desk.server.state().removed.insert(paired.device);
    let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
    assert_eq!(
        client.access_token().unwrap_err(),
        crate::account_signin::Error::SignedOut
    );
    let kept = phone.restarted().load().unwrap().unwrap();
    assert!(kept.device_keys().is_none() && kept.key().is_none());
    assert!(kept.trusted().is_some() && kept.device() == Some(&paired.device));
}

#[test]
fn a_ticket_that_fails_for_another_reason_leaves_the_finish_unsettled() {
    let failures: [(u16, Option<ErrorBody>); 5] = [
        (500, None),
        (503, None),
        (400, Some(clock_skew())),
        (409, Some(ErrorBody::new(ErrorCode::TimeReused, ""))),
        (0, None),
    ];
    for (status, body) in failures {
        let desk = Desk::new();
        let phone = Phone::new(&desk);
        let joining = unsettled(&desk, &phone);
        let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
        // Discovery is fetched before the script is read.
        client.discover().unwrap();
        if status == 0 {
            desk.server
                .state()
                .unreachable
                .insert("device-tickets".into());
        } else {
            let fake = desk.world.fake.clone();
            for _ in 0..2 {
                match &body {
                    Some(body) => fake.answer(status, body),
                    None => fake.answer(status, &ErrorBody::new(ErrorCode::BadRequest, "")),
                };
            }
        }
        assert!(
            matches!(
                phone::settle_by_ticket(&phone.store, &client, joining.pairing()),
                Err(Error::Ticket(_))
            ),
            "status {status}"
        );
        let kept = phone.restarted().load().unwrap().unwrap();
        assert!(kept.phone_finish().is_some() && kept.device_keys().is_some());
        assert!(kept.key().is_some());
    }
}

/// An answer to a ticket request for a clock the API will not take.
fn clock_skew() -> ErrorBody {
    let mut body = ErrorBody::new(ErrorCode::ClockSkew, "");
    body.time = Some(1_000_000);
    body
}

#[test]
fn a_device_that_was_never_made_drops_what_the_phone_kept() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().unreachable.insert(finish);
    assert!(phone.poll(&mut joining).is_err());
    let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
    assert!(!phone::settle_by_ticket(&phone.store, &client, joining.pairing()).unwrap());
    assert!(phone.restarted().load().unwrap().is_none());
}

#[test]
fn another_pairings_finish_is_left_as_it_is() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let joining = unsettled(&desk, &phone);
    let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
    let other = id(9);
    assert!(phone::settle_by_ticket(&phone.store, &client, &other).unwrap());
    let kept = phone.restarted().load().unwrap().unwrap();
    assert_eq!(kept.phone_finish().unwrap().pairing, *joining.pairing());
}

#[test]
fn a_finish_without_device_keys_is_not_made() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().unreachable.insert(finish);
    assert!(phone.poll(&mut joining).is_err());
    desk.server.state().unreachable.clear();
    phone
        .store
        .update(&id(1), |record| {
            record.drop_phone_session();
            Ok(())
        })
        .unwrap();
    let devices = desk.server.state().devices.len();
    assert_eq!(
        phone::resume(&phone.api, &phone.restarted()).unwrap_err(),
        Error::Refused
    );
    assert_eq!(bodies(&desk, "/finish").len(), 1);
    assert_eq!(desk.server.state().devices.len(), devices);
    assert!(phone.restarted().load().unwrap().is_none());
}

#[test]
fn not_me_before_add_hands_nothing_over() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, _) = to_digits(&desk, &phone, &mut pairing);
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap(),
        NotMe {
            suggest_new_key: false,
            removed: None
        }
    );
    assert_eq!(pairing.status(), DesktopStatus::Cancelled);
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Cancelled);
    assert!(bodies(&desk, "/answer").is_empty());

    // Hide on an open code cancels it as well.
    let mut pairing = desk.open();
    let code = code_of(&pairing);
    pairing.cancel(&desk.world.client).unwrap();
    let entered = phone::read_code(&code, BASE).unwrap();
    assert_eq!(
        phone::look_up(&phone.api, &phone.store, entered, &ME)
            .unwrap_err()
            .error,
        Error::UnknownCode
    );
}

#[test]
fn not_me_after_add_suggests_a_new_key_and_removes_a_finished_phone() {
    // The phone has not finished: the cancel stops it.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    assert_eq!(
        pairing.cancel(&desk.world.client).unwrap_err(),
        Error::NotNow
    );
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap(),
        NotMe {
            suggest_new_key: true,
            removed: None
        }
    );
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Cancelled);
    assert_eq!(desk.server.state().devices.len(), 1);

    // The phone finished: the cancel finds no pairing, and the device the
    // desktop drew is removed.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let paired = paired(phone.poll(&mut joining).unwrap());
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap(),
        NotMe {
            suggest_new_key: true,
            removed: Some(paired.device)
        }
    );
    let state = desk.server.state();
    assert!(!state.devices.contains_key(&paired.device));
    assert!(state.removed.contains(&paired.device));
    // The removal is one the account's other devices verify.
    let mut log = crate::account_crypto::removals::RemovalLog::default();
    let aspk = desk.world.record().trusted().unwrap().aspk.clone();
    let taken = log.take(&id(1), &[aspk], &state.removals);
    assert_eq!((taken.added, taken.refused), (1, None));
    assert!(log.removes(&paired.device));
    drop(state);
    assert!(desk.world.record().removed().contains(&paired.device));
}

#[test]
fn not_me_after_add_that_failed_is_made_again_and_still_removes_the_phone() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let paired = paired(phone.poll(&mut joining).unwrap());
    let remove = format!("devices/{}", paired.device);
    desk.server.state().unreachable.insert(remove);
    assert!(pairing.not_me(&desk.world.client).is_err());
    assert!(desk.server.state().devices.contains_key(&paired.device));
    desk.server.state().unreachable.clear();
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap(),
        NotMe {
            suggest_new_key: true,
            removed: Some(paired.device)
        }
    );
    assert!(!desk.server.state().devices.contains_key(&paired.device));
    assert_eq!(pairing.status(), DesktopStatus::Cancelled);
    // Asked again, the new key is still suggested.
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap(),
        NotMe {
            suggest_new_key: true,
            removed: None
        }
    );
}

#[test]
fn not_me_after_add_suggests_a_new_key_after_a_lost_cancel_or_the_time_ran_out() {
    // The cancel's reply was lost, and a poll read the pairing cancelled.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let cancel = format!("phone-pairings/{}/cancel", pairing.pairing());
    desk.server.state().lose.insert(cancel);
    assert!(pairing.not_me(&desk.world.client).is_err());
    assert_eq!(desk.poll(&mut pairing).unwrap(), DesktopStatus::Cancelled);
    assert_eq!(
        pairing.cancel(&desk.world.client).unwrap_err(),
        Error::NotNow
    );
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap(),
        NotMe {
            suggest_new_key: true,
            removed: None
        }
    );
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Cancelled);

    // The phone never finished and the pairing ran out.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (_, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    desk.pass(ANSWER_LIFETIME);
    assert_eq!(desk.poll(&mut pairing).unwrap(), DesktopStatus::Expired);
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap(),
        NotMe {
            suggest_new_key: true,
            removed: None
        }
    );
}

/// The desktop takes a new account key at epoch 2, and so does the account
/// when `account` is set.
fn replace_desktop_key(desk: &Desk, account: bool) {
    use crate::account_crypto::key::AccountKey;
    use crate::account_crypto::keyring::{EpochKey, EpochKeys};
    use crate::account_crypto::rotation::ChainEnd;

    let key = AccountKey::generate();
    let aspk = key.derive(&id(1)).aspk();
    if account {
        desk.server.state().keys.as_mut().unwrap().aspk = aspk.clone();
    }
    desk.world
        .store
        .update(&id(1), |record| {
            let epochs = (1..=2)
                .map(|epoch| EpochKey::from_bytes(epoch, &mut [0x40 + epoch as u8; 32]))
                .collect();
            record.set_key(key);
            record.set_chain(
                ChainEnd { epoch: 2, aspk },
                EpochKeys::from_keys(epochs).unwrap(),
            )?;
            Ok(())
        })
        .unwrap();
}

#[test]
fn add_ends_the_pairing_when_the_desktops_key_changed_since_the_reveal() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    replace_desktop_key(&desk, false);
    assert_eq!(
        pairing.add(&desk.world.client, &digits).unwrap_err(),
        Error::Changed
    );
    assert_eq!(pairing.status(), DesktopStatus::Cancelled);
    assert!(bodies(&desk, "/answer").is_empty());
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Cancelled);
}

#[test]
fn an_answer_made_before_the_key_changed_is_settled_by_sending_it() {
    // It arrived: Add and the poll go on with it.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (_, digits) = to_digits(&desk, &phone, &mut pairing);
    let adding = pairing.add(&desk.world.client, &digits).unwrap();
    replace_desktop_key(&desk, false);
    assert_eq!(pairing.add(&desk.world.client, &digits).unwrap(), adding);
    assert_eq!(desk.poll(&mut pairing).unwrap(), adding);

    // It never arrived, and the account refuses it now: the pairing ends
    // on the next poll instead of being refused until it runs out.
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    let answer = format!("phone-pairings/{}/answer", pairing.pairing());
    desk.server.state().unreachable.insert(answer);
    assert!(pairing.add(&desk.world.client, &digits).is_err());
    desk.server.state().unreachable.clear();
    replace_desktop_key(&desk, true);
    assert_eq!(desk.poll(&mut pairing).unwrap_err(), Error::Changed);
    assert_eq!(desk.poll(&mut pairing).unwrap(), DesktopStatus::Cancelled);
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Cancelled);
    assert!(pairing.not_me(&desk.world.client).unwrap().suggest_new_key);
}

#[test]
fn a_paired_phone_opens_the_epoch_keys_at_its_first_read_of_the_keys() {
    use crate::account_keys::{self, Keys};

    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let paired = paired(phone.poll(&mut joining).unwrap());
    assert!(phone.store.load().unwrap().unwrap().epoch_keys().is_none());

    let api = phone.signed_in(&desk, &paired);
    assert_eq!(
        account_keys::ask(&api, &phone.store, &id(1)).unwrap(),
        Keys::Held
    );
    let kept = phone.restarted().load().unwrap().unwrap();
    let desktop = desk.world.record();
    assert_eq!(kept.trusted(), desktop.trusted());
    let epochs = kept.epoch_keys().unwrap();
    assert_eq!(epochs.latest().epoch(), 1);
    let device = desk.server.state().devices[&paired.device].clone();
    assert_eq!(
        open_label(epochs, &id(1), &paired.device, &device.label.0).unwrap(),
        "Pixel 9"
    );
    // A second read changes nothing.
    let revision = kept.revision();
    assert_eq!(
        account_keys::ask(&api, &phone.store, &id(1)).unwrap(),
        Keys::Held
    );
    assert_eq!(
        phone.restarted().load().unwrap().unwrap().revision(),
        revision
    );
}

#[test]
fn a_phone_paired_before_a_new_account_key_follows_to_it() {
    use crate::account_keys::{self, new_key, Keys};

    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let paired = paired(phone.poll(&mut joining).unwrap());
    desk.poll(&mut pairing).unwrap();

    let client = phone_client(&desk, &phone, FakeClock::at(desk.server.state().now));
    crate::account_phone::keys::take_up(&client).unwrap();
    let plan = new_key::plan(&desk.world.client).unwrap();
    new_key::make(&desk.world.client, &plan, &[], 2_000).unwrap();
    let desktop = desk.world.record();
    assert_eq!(desktop.trusted().unwrap().epoch, 2);

    let api = phone.signed_in(&desk, &paired);
    assert_eq!(
        account_keys::ask(&api, &phone.store, &id(1)).unwrap(),
        Keys::Held
    );
    let kept = phone.restarted().load().unwrap().unwrap();
    assert_eq!(
        kept.key().unwrap().as_bytes(),
        desktop.key().unwrap().as_bytes()
    );
    assert_eq!(kept.trusted(), desktop.trusted());
    assert_eq!(kept.epoch_keys().unwrap().latest().epoch(), 2);
}

#[test]
fn an_account_with_all_its_devices_cannot_add_a_phone() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    for n in 3..(DEVICE_LIMIT as u8 + 2) {
        let device = desk.world.device(n, "machine");
        desk.server.state().devices.insert(id(n), device);
    }
    let mut pairing = desk.open();
    let (_, digits) = to_digits(&desk, &phone, &mut pairing);
    assert_eq!(
        pairing.add(&desk.world.client, &digits).unwrap_err(),
        Error::DeviceLimit
    );
}

#[test]
fn a_new_account_key_before_the_finish_sends_the_phone_back_to_the_start() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    desk.server.state().keys.as_mut().unwrap().keyring.latest = 2;
    assert_eq!(phone.poll(&mut joining).unwrap_err(), Error::Refused);
    assert!(phone.restarted().load().unwrap().is_none());
}

#[test]
fn an_unfinished_pairing_left_from_before_a_reset_gives_way_to_a_new_one() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().unreachable.insert(finish);
    assert!(phone.poll(&mut joining).is_err());
    let left = phone.restarted().load().unwrap().unwrap();
    assert!(left.phone_finish().is_some());

    // The account was reset: same id, a new key at epoch 1.
    let reset = Desk::new();
    let store = phone.restarted();
    let api = Api::without_sign_in(BASE, reset.world.fake.clone())
        .unwrap()
        .pausing_for_nothing();
    let mut pairing = reset.open();
    let entered = phone::read_code(&link_of(&pairing), BASE).unwrap();
    let mut joining = phone::look_up(&api, &store, entered, &ME).unwrap();
    joining.join(&api).unwrap();
    reset.poll(&mut pairing).unwrap();
    let digits = digits_of_phone(&joining.poll(&api, &store).unwrap());
    pairing.add(&reset.world.client, &digits).unwrap();
    let paired = match joining.poll(&api, &store).unwrap() {
        PhoneStatus::Paired(paired) => paired,
        other => panic!("not paired: {other:?}"),
    };
    let kept = phone.restarted().load().unwrap().unwrap();
    assert_eq!(kept.device(), Some(&paired.device));
    assert_eq!(kept.trusted(), reset.world.record().trusted());
    assert_ne!(kept.trusted(), left.trusted());
    assert!(kept.phone_finish().is_none());
}

#[test]
fn a_removed_phone_pairs_again() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    let first = paired(phone.poll(&mut joining).unwrap());
    desk.poll(&mut pairing).unwrap();
    assert_eq!(
        pairing.not_me(&desk.world.client).unwrap().removed,
        Some(first.device)
    );

    // Its next ticket request finds it removed, and it drops its keys.
    let clock = FakeClock::at(desk.server.state().now);
    let client = crate::account_signin::Client::phone(
        BASE,
        desk.world.fake.clone(),
        phone.store.clone(),
        clock,
    )
    .unwrap();
    assert!(client.access_token().is_err());
    let left = phone.restarted().load().unwrap().unwrap();
    assert!(left.device_keys().is_none() && left.key().is_none());

    let mut again = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut again);
    again.add(&desk.world.client, &digits).unwrap();
    let second = paired(phone.poll(&mut joining).unwrap());
    assert_ne!(second.device, first.device);
    assert_phone_is_a_device(&desk, &phone, &second);
}

#[test]
fn a_phone_in_an_account_does_not_pair_again() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    paired(phone.poll(&mut joining).unwrap());

    // Told before the code is looked up.
    let again = desk.open();
    let offers = |desk: &Desk| {
        desk.world
            .fake
            .sent()
            .iter()
            .filter(|sent| sent.path().ends_with("/offer"))
            .count()
    };
    let before = offers(&desk);
    let entered = phone::read_code(&link_of(&again), BASE).unwrap();
    let refused = phone::look_up(&phone.api, &phone.store, entered, &ME).unwrap_err();
    assert_eq!(refused.error, Error::AlreadyPaired);
    assert!(refused.entered.is_some());
    assert_eq!(offers(&desk), before);

    // A store that took a device meanwhile still refuses to keep the
    // answer.
    let other = Phone::new(&desk);
    let mut third = desk.open();
    let (mut joining, digits) = to_digits(&desk, &other, &mut third);
    third.add(&desk.world.client, &digits).unwrap();
    other
        .store
        .enter(&id(1))
        .and_then(|_| {
            other.store.update(&id(1), |record| {
                record.set_device(id(9), DeviceKeys::generate());
                Ok(())
            })
        })
        .unwrap();
    assert_eq!(other.poll(&mut joining).unwrap_err(), Error::AlreadyPaired);
}

#[test]
fn a_desktop_without_the_keys_opens_nothing() {
    let desk = Desk::new();
    desk.world
        .store
        .update(&id(1), |record| {
            record.set_device(id(9), crate::account_crypto::device::DeviceKeys::generate());
            Ok(())
        })
        .unwrap();
    assert_eq!(
        desktop::open(&desk.world.client, "Studio iMac").unwrap_err(),
        Error::KeysNotHeld
    );
    assert!(desk.server.state().phone_pairings.is_empty());
}

#[test]
fn an_older_app_is_told_so() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    desk.world.fake.answer(
        426,
        &ErrorBody {
            min_version: Some("2.0.0".into()),
            ..ErrorBody::new(ErrorCode::UpgradeRequired, "")
        },
    );
    let entered = phone::read_code(&link_of(&pairing), BASE).unwrap();
    assert_eq!(
        phone::look_up(&phone.api, &phone.store, entered, &ME)
            .unwrap_err()
            .error,
        Error::TooOld {
            min_version: Some("2.0.0".into())
        }
    );
}

#[test]
fn a_phone_can_pair_again_at_the_same_key_after_a_false_pause() {
    use crate::account_phone::keys::take_up;
    let (desk, phone, client, _) = paired_phone();
    take_up(&client).unwrap();
    let real = desk.server.state().keys.clone();
    // The service shows a rival key once, then the real one again.
    let rival = crate::account_crypto::key::AccountKey::generate().derive(&id(1));
    let epochs = crate::account_crypto::keyring::EpochKeys::first().next();
    desk.server.state().keys = Some(crate::account_crypto::wire::AccountKeys {
        aspk: rival.aspk(),
        keyring: crate::account_crypto::keyring::seal(&rival.kek, &id(1), &epochs),
        rotations: Vec::new(),
    });
    assert!(matches!(
        take_up(&client),
        Err(crate::account_phone::keys::Error::SetupNeeded)
    ));
    desk.server.state().keys = real;
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    paired(phone.poll(&mut joining).unwrap());
    phone.store.finish_phone_replacement(true).unwrap();
    take_up(&client).unwrap();
    assert!(!phone.store.load().unwrap().unwrap().needs_setup());
}

#[test]
fn a_different_key_at_the_same_epoch_requires_an_explicit_phone_reset() {
    different_key_at_same_epoch(1, Error::AccountRestarted);
}

#[test]
fn a_refused_key_after_rotation_is_distinct_from_a_restart() {
    different_key_at_same_epoch(2, Error::KeyRefused);
}

fn different_key_at_same_epoch(epoch: u32, reason: Error) {
    use crate::account_phone::keys::take_up;
    let (desk, phone, client, _) = paired_phone();
    take_up(&client).unwrap();
    if epoch == 2 {
        rotate(&desk, &[]);
        take_up(&client).unwrap();
    }
    rotate(&desk, &[]);
    desk.server
        .state()
        .keys
        .as_mut()
        .unwrap()
        .rotations
        .last_mut()
        .unwrap()
        .device_proof = None;
    assert!(matches!(
        take_up(&client),
        Err(crate::account_phone::keys::Error::SetupNeeded)
    ));
    // A different key at epoch one starts a fresh account.
    let key = crate::account_crypto::key::AccountKey::generate();
    let secrets = key.derive(&id(1));
    let mut epochs = keyring::EpochKeys::first();
    if epoch == 2 {
        epochs = epochs.next();
    }
    desk.server.state().keys = Some(crate::account_crypto::wire::AccountKeys {
        aspk: secrets.aspk(),
        keyring: crate::account_crypto::keyring::seal(&secrets.kek, &id(1), &epochs),
        rotations: Vec::new(),
    });
    let held = desk.world.client.store().load().unwrap().unwrap();
    let (device, keys) = (*held.device().unwrap(), held.device_keys().unwrap().clone());
    desk.world
        .client
        .store()
        .retire_keys(&id(1), held.trusted().unwrap())
        .unwrap();
    desk.world
        .client
        .store()
        .update(&id(1), |r| {
            r.set_key(key);
            r.set_chain(
                crate::account_crypto::rotation::ChainEnd {
                    epoch,
                    aspk: secrets.aspk(),
                },
                epochs,
            )?;
            r.set_device(device, keys);
            Ok(())
        })
        .unwrap();
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    assert_eq!(phone.poll(&mut joining).unwrap_err(), reason);
    assert!(phone.store.load().unwrap().unwrap().needs_setup());
    phone.store.wipe_phone().unwrap();
    let mut pairing = desk.open();
    let (mut joining, digits) = to_digits(&desk, &phone, &mut pairing);
    pairing.add(&desk.world.client, &digits).unwrap();
    paired(phone.poll(&mut joining).unwrap());
}
