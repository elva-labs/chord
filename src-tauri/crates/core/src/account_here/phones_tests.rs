use super::super::tests::{until, World, T0};
use super::super::PhoneStatus as S;
use super::*;
use crate::account_api::fake::server::{ANSWER_LIFETIME, CODE_LIFETIME, DEVICE_LIMIT};
use crate::account_api::fake::BASE;
use crate::account_api::Api as Account;
use crate::account_crypto::phone_pairing::PhoneSelf;

use crate::account_phone::phone::{self, Joining, Status as OnPhone};
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::AccountStore;
use crate::scratch::Scratch;

/// How far the account's clock is behind this machine's, in seconds.
const BEHIND: u64 = 40;

const ME: PhoneSelf<'static> = PhoneSelf {
    platform: Platform::Android,
    chord_version: "1.0.0",
    name: "Pixel 9",
};

/// A machine in an account that shows a code, and its watch running.
fn desk() -> World {
    let desk = World::new(true);
    desk.serve_keys();
    desk.register(2);
    desk.server.state().now = T0 / 1_000 - BEHIND;
    desk.here.inner().watch();
    desk.running();
    desk
}

fn shown(desk: &World) -> PhoneView {
    desk.here.overview().phone.expect("a phone is shown")
}

fn text(code: &Option<Code>) -> String {
    code.as_ref().expect("a code").0.clone()
}

/// Moves this machine's clock on from one read to the next until the phone
/// shows as `status`.
fn until_shown(desk: &World, status: PhoneStatus) -> PhoneView {
    until(&format!("{status:?}"), || {
        desk.clock.advance(PHONE_EVERY_MS);
        desk.here.inner().poke();
        desk.here
            .overview()
            .phone
            .is_some_and(|view| view.status == status)
    });
    shown(desk)
}

/// A phone with a keychain of its own.
struct Phone {
    _home: Scratch,
    store: AccountStore,
    api: Account,
    joining: Joining,
}

impl Phone {
    /// Types the code `desk` shows.
    fn joins(desk: &World) -> Self {
        let home = Scratch::new("account-here-phone");
        let store = AccountStore::new(MemoryKeychain::default(), home.path());
        let api = Account::without_sign_in(BASE, Arc::new(desk.fake.clone())).unwrap();
        let code = phone::read_code(&text(&shown(desk).code), BASE).unwrap();
        let mut joining = phone::look_up(&api, &store, code, &ME).unwrap();
        joining.join(&api).unwrap();
        Phone {
            _home: home,
            store,
            api,
            joining,
        }
    }

    fn poll(&mut self) -> OnPhone {
        self.joining.poll(&self.api, &self.store).unwrap()
    }
}

#[test]
fn an_address_is_drawn_and_one_too_long_is_not() {
    let drawn = qr("https://github.com/elva-labs/chord/releases").unwrap();
    assert!(drawn.size >= 21 && drawn.path.0.starts_with("M0 0h7v1h-7z"));
    assert!(qr(&"a".repeat(4_000)).is_none());
}

/// A desk whose code a phone used, with the request shown.
fn asked() -> (World, Phone, PhoneView, String) {
    let desk = desk();
    desk.here.phone_start().unwrap();
    let mut phone = Phone::joins(&desk);
    let view = until_shown(&desk, S::Request);
    let OnPhone::Compare { digits, .. } = phone.poll() else {
        panic!("no digits")
    };
    (desk, phone, view, digits.replace(' ', ""))
}

#[test]
fn a_phone_is_added_and_listed_with_the_machine_that_added_it() {
    let desk = desk();
    let open = desk.here.phone_start().unwrap().phone.unwrap();
    assert_eq!(open.status, S::Open);
    assert_eq!(text(&open.code).len(), 9, "two groups of four");
    assert_eq!(
        open.expires,
        T0 / 1_000 + CODE_LIFETIME,
        "by this machine's clock"
    );
    let drawn = open.qr.clone().unwrap();
    assert!(drawn.size >= 21 && drawn.path.0.starts_with("M0 0h7v1h-7z"));
    assert!(!format!("{open:?}").contains(&text(&open.code)));
    let again = desk.here.phone_start().unwrap().phone.unwrap();
    assert_eq!(again.pairing, open.pairing, "a code shown goes on");

    let mut phone = Phone::joins(&desk);
    let asks = until_shown(&desk, S::Request);
    assert_eq!(asks.name.as_deref(), Some("Pixel 9"));
    assert_eq!(asks.platform.as_deref(), Some("android"));
    assert!(asks.code.is_none() && asks.qr.is_none());
    assert!(asks.asked.is_some());
    let OnPhone::Compare { digits, .. } = phone.poll() else {
        panic!("the phone has no digits");
    };
    assert!(serde_json::to_value(&asks).unwrap().get("digits").is_none());
    let digits = digits.replace(' ', "");
    assert!(desk.here.phone_asks("another").is_err());
    desk.here.phone_asks(&asks.pairing).unwrap();

    let adding = desk
        .here
        .phone_add(&asks.pairing, &digits)
        .unwrap()
        .phone
        .unwrap();
    assert_eq!(adding.status, S::Adding);
    assert!(desk.here.phone_asks(&asks.pairing).is_err());
    assert!(
        desk.here.phone_cancel(&asks.pairing).is_err(),
        "only Not me ends it now"
    );
    assert!(matches!(phone.poll(), OnPhone::Paired(_)));
    let added = until_shown(&desk, S::Added);
    let machines = desk.here.machines().unwrap();
    let listed = machines
        .iter()
        .find(|machine| Some(&machine.id) == added.device.as_ref())
        .expect("the phone is listed");
    assert_eq!(listed.label.as_deref(), Some("Pixel 9"));
    assert_eq!(listed.platform, "android");
    let this = machines.iter().find(|machine| machine.current).unwrap();
    assert_eq!(listed.added_by.as_ref(), Some(&this.id));
    assert_eq!(this.added_by, None);
    assert_eq!(
        desk.here.harness_sync(&[]).unwrap().others,
        0,
        "a phone is no other machine"
    );
    assert!(desk
        .here
        .phone_cancel(&added.pairing)
        .unwrap()
        .phone
        .is_none());
}

#[test]
fn a_code_nobody_uses_expires_and_another_is_made() {
    let desk = desk();
    let first = desk.here.phone_start().unwrap().phone.unwrap();
    desk.server.state().now += CODE_LIFETIME;
    let ended = until_shown(&desk, S::Expired);
    assert!(ended.code.is_none() && ended.qr.is_none());
    let next = desk.here.phone_start().unwrap().phone.unwrap();
    assert_eq!(next.status, S::Open);
    assert_ne!(next.pairing, first.pairing);
}

#[test]
fn a_code_expires_with_the_account_out_of_reach() {
    let desk = desk();
    desk.here.phone_start().unwrap();
    desk.offline(true);
    until_shown(&desk, S::Expired);
}

#[test]
fn hiding_the_code_cancels_it() {
    let desk = desk();
    let open = desk.here.phone_start().unwrap().phone.unwrap();
    assert!(desk.here.phone_cancel("another").unwrap().phone.is_some());
    assert!(desk
        .here
        .phone_cancel(&open.pairing)
        .unwrap()
        .phone
        .is_none());
    until("cancelled at the account", || !taken(&desk, &open));
}

/// Whether the account still takes the code of `open` from a phone.
fn taken(desk: &World, open: &PhoneView) -> bool {
    let home = Scratch::new("account-here-phone");
    let store = AccountStore::new(MemoryKeychain::default(), home.path());
    let api = Account::without_sign_in(BASE, Arc::new(desk.fake.clone())).unwrap();
    let code = phone::read_code(&text(&open.code), BASE).unwrap();
    phone::look_up(&api, &store, code, &ME).is_ok()
}

#[test]
fn signing_out_cancels_the_code_at_the_account() {
    let desk = desk();
    let open = desk.here.phone_start().unwrap().phone.unwrap();
    assert!(taken(&desk, &open));
    desk.here.sign_out().unwrap();
    until("cancelled at the account", || !taken(&desk, &open));
}

#[test]
fn the_apps_end_cancels_the_code_at_the_account() {
    let desk = desk();
    let open = desk.here.phone_start().unwrap().phone.unwrap();
    assert!(taken(&desk, &open));
    desk.here.ending(Duration::from_secs(20));
    assert!(desk.here.overview().phone.is_none());
    until("cancelled at the account", || !taken(&desk, &open));
}

#[test]
fn the_apps_end_leaves_a_phone_being_added() {
    let (desk, mut phone, asks, digits) = asked();
    desk.here.phone_add(&asks.pairing, &digits).unwrap();
    desk.here.ending(Duration::from_secs(20));
    until("the phone finished", || {
        matches!(phone.poll(), OnPhone::Paired(_))
    });
}

#[test]
fn a_phone_whose_time_passes_before_add_is_gone() {
    let (desk, _phone, asks, digits) = asked();
    desk.server.state().now += CODE_LIFETIME;
    let gone = until_shown(&desk, S::Gone);
    assert_eq!(gone.name.as_deref(), Some("Pixel 9"));
    assert!(!gone.suggest_new_key);
    assert!(desk.here.phone_add(&asks.pairing, &digits).is_err());
}

#[test]
fn an_add_the_time_passed_before_hands_nothing_over() {
    let (desk, _phone, asks, digits) = asked();
    desk.server.state().now += CODE_LIFETIME;
    let gone = desk.here.phone_add(&asks.pairing, &digits);
    // The watch may have read that it passed first.
    if let Ok(overview) = gone {
        assert_eq!(overview.phone.unwrap().status, S::Gone);
    }
    let gone = until_shown(&desk, S::Gone);
    assert!(!gone.suggest_new_key);
}

#[test]
fn a_phone_that_does_not_finish_suggests_a_new_key() {
    let (desk, _phone, asks, digits) = asked();
    desk.here.phone_add(&asks.pairing, &digits).unwrap();
    desk.server.state().now += ANSWER_LIFETIME;
    assert!(until_shown(&desk, S::Unfinished).suggest_new_key);
}

#[test]
fn not_me_ends_the_request_with_nothing_handed_over() {
    let (desk, mut phone, asks, _) = asked();
    let said = desk
        .here
        .phone_not_me(&asks.pairing)
        .unwrap()
        .phone
        .unwrap();
    assert_eq!(said.status, S::NotMe);
    assert!(!said.suggest_new_key);
    assert!(phone.joining.poll(&phone.api, &phone.store).is_err());
    assert_eq!(desk.here.machines().unwrap().len(), 1);
}

/// The pairing `desk` shows, as a read that waits for its turn holds it.
fn waiting(desk: &World) -> Pairing {
    let slot = desk.here.inner().slot();
    slot.phone.pairing.clone().expect("a pairing goes on")
}

#[test]
fn a_read_that_waited_for_not_me_leaves_how_it_ended() {
    let (desk, _phone, asks, _) = asked();
    let read = waiting(&desk);
    desk.here.phone_not_me(&asks.pairing).unwrap();
    desk.here.inner().poll_phone(&asks.pairing, &read);
    assert_eq!(shown(&desk).status, S::NotMe);
}

#[test]
fn a_read_that_waited_for_a_failed_add_leaves_why_it_failed() {
    let (desk, _phone, asks, digits) = asked();
    let read = waiting(&desk);
    fill(&desk);
    desk.here.phone_add(&asks.pairing, &digits).unwrap();
    desk.here.inner().poll_phone(&asks.pairing, &read);
    let failed = shown(&desk);
    assert_eq!(failed.status, S::Failed);
    assert!(failed.error.unwrap().contains("remove one first"));
}

#[test]
fn not_me_after_add_removes_a_phone_that_finished() {
    let (desk, mut phone, asks, digits) = asked();
    desk.here.phone_add(&asks.pairing, &digits).unwrap();
    desk.offline(true);
    assert!(desk.here.phone_not_me(&asks.pairing).is_err());
    assert_eq!(shown(&desk).status, S::Adding, "it can be said again");
    assert!(matches!(phone.poll(), OnPhone::Paired(_)));
    desk.offline(false);
    // The watch may see that it finished first; then Remove removes it.
    if let Ok(overview) = desk.here.phone_not_me(&asks.pairing) {
        let said = overview.phone.unwrap();
        assert_eq!(said.status, S::NotMe);
        assert!(said.suggest_new_key);
        assert_eq!(desk.here.machines().unwrap().len(), 1);
    }
}

#[test]
fn an_answer_whose_reply_was_lost_is_sent_again() {
    let (desk, mut phone, asks, digits) = asked();
    desk.offline(true);
    // Add reads the account's tokens here and reaches the account only to
    // send the answer.
    let adding = desk
        .here
        .phone_add(&asks.pairing, &digits)
        .unwrap()
        .phone
        .unwrap();
    assert_eq!(adding.status, S::Adding);
    desk.offline(false);
    until("the phone finished", || {
        desk.clock.advance(PHONE_EVERY_MS);
        desk.here.inner().poke();
        matches!(phone.poll(), OnPhone::Paired(_))
    });
    until_shown(&desk, S::Added);
}

/// Gives the account all the devices it may have.
fn fill(desk: &World) {
    let mut state = desk.server.state();
    let device = state.devices.values().next().unwrap().clone();
    for n in 0..DEVICE_LIMIT as u8 {
        let id = crate::account_api::fake::machine::id(100 + n);
        let device = crate::account_crypto::wire::Device {
            id,
            ..device.clone()
        };
        state.devices.insert(id, device);
    }
}

#[test]
fn an_account_with_all_its_devices_says_so() {
    let (desk, _phone, asks, digits) = asked();
    fill(&desk);
    let failed = desk
        .here
        .phone_add(&asks.pairing, &digits)
        .unwrap()
        .phone
        .unwrap();
    assert_eq!(failed.status, S::Failed);
    assert!(failed.error.unwrap().contains("remove one first"));
    assert!(!failed.suggest_new_key);
}

#[test]
fn an_account_service_without_phones_is_said_as_such() {
    let desk = desk();
    let calls = desk.server.clone();
    calls.state().no_phones = true;
    let view = desk.here.phone_start().unwrap().phone.unwrap();
    assert_eq!(view.status, S::Unsupported);
    assert!(desk
        .here
        .phone_cancel(&view.pairing)
        .unwrap()
        .phone
        .is_none());
}

#[test]
fn too_many_codes_in_an_hour_are_refused() {
    let desk = desk();
    let refused = (0..20).find_map(|_| match desk.here.phone_start() {
        Ok(overview) => {
            desk.here
                .phone_cancel(&overview.phone.unwrap().pairing)
                .unwrap();
            None
        }
        Err(error) => Some(error),
    });
    assert!(refused.unwrap().contains("too many codes"));
}

#[test]
fn signing_out_forgets_the_phone() {
    let (desk, _phone, _, _) = asked();
    desk.here.sign_out().unwrap();
    assert!(desk.here.overview().phone.is_none());
}

#[test]
fn missing_or_wrong_digits_end_the_request_even_for_a_waiting_poll() {
    for entry in ["", "123456"] {
        reject_entry(entry);
    }
}

fn reject_entry(entry: &str) {
    let (desk, _, asks, digits) = asked();
    let read = waiting(&desk);
    let wrong = if entry == digits { "654321" } else { entry };
    let result = desk
        .here
        .phone_add(&asks.pairing, wrong)
        .unwrap()
        .phone
        .unwrap();
    assert_eq!(result.status, S::Failed);
    assert_eq!(result.error.unwrap(), "the digits did not match. Nothing was shared. Try again with a new code. If the phone asks whether it was added, choose No.");
    desk.here.inner().poll_phone(&asks.pairing, &read);
    assert!(desk.here.phone_add(&asks.pairing, &digits).is_err());
    assert_ne!(
        desk.here.phone_start().unwrap().phone.unwrap().pairing,
        asks.pairing
    );
}
