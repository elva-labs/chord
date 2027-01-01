//! The pairing against the link's fake account service, with a desktop in
//! the same process, and the phone's camera and follower stood in for.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chord_link::account_api::fake::clock::FakeClock;
use chord_link::account_api::fake::machine::{id, World};
use chord_link::account_api::fake::server::Server;
use chord_link::account_api::fake::{Fake, BASE};
use chord_link::account_api::Api;
use chord_link::account_crypto::keyring;
use chord_link::account_crypto::wire::{AccountKeys, Id};
use chord_link::account_phone::desktop::{self, DesktopPairing, Status as DesktopStatus};
use chord_link::account_records::Reader;
use chord_link::account_signin::http::{Failure as Unanswered, Http, Request, Response};
use chord_link::account_signin::Client;
use chord_link::account_store::keychain::MemoryKeychain;
use chord_link::account_store::KeychainError;
use chord_link::account_store::{AccountStore, Profile};
use chord_link::scratch::Scratch;

use super::*;
use crate::platform::{Camera, Lock, Prompted, Scanned, StandIn};
use crate::sessions::follow::Records;
use crate::sessions::machine::tests::until;

/// The account on the fake API, with the desktop as device 2.
struct Desk {
    world: World,
    server: Server,
}

impl Desk {
    fn new() -> Self {
        let world = World::new();
        let server = Server::default();
        server.serve(&world.fake);
        world
            .store
            .update(&id(1), |record| {
                record.set_profile(Profile {
                    login: Some("octocat".into()),
                    picture: None,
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

    /// Polls the desktop pairing until a phone asks.
    fn request(&self, pairing: &mut DesktopPairing) {
        let start = std::time::Instant::now();
        loop {
            if let Ok(DesktopStatus::Request { .. }) = pairing.poll(&self.world.client) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no phone asked");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn add(&self, pairing: &mut DesktopPairing, digits: &str) {
        pairing
            .add(&self.world.client, &digits.replace(' ', ""))
            .unwrap();
    }

    /// Removes the device `device` from the account, as Remove does.
    fn remove(&self, device: &Id) {
        let mut state = self.server.state();
        state.devices.remove(device);
        state.removed.insert(*device);
    }

    fn phone_device(&self) -> Option<Id> {
        self.server
            .state()
            .devices
            .keys()
            .copied()
            .find(|device| *device != id(2))
    }
}

fn link_of(pairing: &DesktopPairing) -> String {
    match pairing.status() {
        DesktopStatus::Open { link, .. } => link,
        other => panic!("not open: {other:?}"),
    }
}

/// The code as a person might type it: lowercase, with a space, and the
/// letters that read as 1 and 0 where those digits are.
fn typed(pairing: &DesktopPairing) -> String {
    match pairing.status() {
        DesktopStatus::Open { code, .. } => code.to_lowercase().replace('1', "l").replace('0', "o"),
        other => panic!("not open: {other:?}"),
    }
}

/// Answers the phone is given in place of the fake account service's,
/// each for the requests whose path ends with its own, as long as it is
/// set.
#[derive(Clone, Default)]
struct Canned(Arc<Mutex<Vec<(String, u16, serde_json::Value)>>>);

impl Canned {
    fn set(&self, path: &str, status: u16, body: serde_json::Value) {
        self.0.lock().unwrap().push((path.into(), status, body));
    }

    fn refusal(&self, path: &str, status: u16, code: &str) {
        self.set(path, status, serde_json::json!({ "error": code }));
    }
}

/// The fake account service as the phone reaches it, with what is canned
/// answered in its place.
struct Wire {
    fake: Fake,
    canned: Canned,
}

impl Http for Wire {
    fn send(&self, request: &Request) -> Result<Response, Unanswered> {
        let canned = self
            .canned
            .0
            .lock()
            .unwrap()
            .iter()
            .find_map(|(path, status, body)| {
                request
                    .url
                    .ends_with(path.as_str())
                    .then(|| (*status, serde_json::to_vec(body).unwrap()))
            });
        match canned {
            Some((status, body)) => Ok(Response {
                status,
                body: Zeroizing::new(body),
            }),
            None => self.fake.send(request),
        }
    }
}

/// Holds the next request to the fake account service whose path ends
/// with the one armed, until it is released.
#[derive(Clone, Default)]
struct Hold(Arc<(Mutex<HoldState>, std::sync::Condvar)>);

#[derive(Default)]
struct HoldState {
    armed: Option<String>,
    held: bool,
    released: bool,
}

impl Hold {
    /// Holds the requests to `desk` as armed.
    fn over(desk: &Desk) -> Self {
        let hold = Hold::default();
        let holding = hold.clone();
        desk.world
            .fake
            .before(move |sent| holding.before(sent.path()));
        hold
    }

    fn before(&self, path: &str) {
        let (state, changed) = &*self.0;
        let mut state = state.lock().unwrap();
        if !state
            .armed
            .as_deref()
            .is_some_and(|armed| path.ends_with(armed))
        {
            return;
        }
        state.armed = None;
        state.held = true;
        changed.notify_all();
        while !state.released {
            state = changed.wait(state).unwrap();
        }
    }

    /// Holds the next request whose path ends with `path`.
    fn arm(&self, path: &str) {
        let mut state = self.0 .0.lock().unwrap();
        *state = HoldState {
            armed: Some(path.into()),
            ..HoldState::default()
        };
    }

    fn holding(&self) -> bool {
        self.0 .0.lock().unwrap().held
    }

    fn release(&self) {
        self.0 .0.lock().unwrap().released = true;
        self.0 .1.notify_all();
    }
}

/// A follower that keeps what it was handed.
#[derive(Default)]
struct Kept {
    labels: Mutex<Vec<String>>,
    gone: Mutex<Option<Gone>>,
    stopped: AtomicUsize,
    blocked: std::sync::atomic::AtomicBool,
    outgoing_gate: Mutex<Option<Arc<crate::gate::Gate>>>,
    prepared: Mutex<Vec<(u64, Id)>>,
}

impl Follower for Kept {
    fn prepare(&self, generation: u64, account: &Id) {
        self.prepared.lock().unwrap().push((generation, *account));
    }
    fn follow(&self, _client: Client, label: String, gone: Gone) {
        *self.gone.lock().unwrap() = Some(gone);
        self.labels.lock().unwrap().push(label);
    }

    fn stop(&self) -> bool {
        self.stopped.fetch_add(1, Ordering::SeqCst);
        let cleared = self
            .outgoing_gate
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|gate| gate.clear_outgoing().is_ok());
        !self.blocked.load(Ordering::SeqCst) && cleared
    }
}

impl Kept {
    fn followed(&self) -> usize {
        self.labels.lock().unwrap().len()
    }

    fn removed(&self) {
        let gone = self.gone.lock().unwrap().clone().expect("following");
        gone(Interruption::Removed);
    }
}

/// The name the phone joins with.
const PHONE_NAME: &str = "Pixel 9";

const QUICK: Timing = Timing {
    poll: Duration::from_millis(5),
    first_wait: Duration::from_millis(5),
    longest_wait: Duration::from_millis(40),
};

/// A phone: its keychain and folder, which outlive the app, and the app's
/// pairing over them.
struct Phone {
    home: Scratch,
    chain: MemoryKeychain,
    canned: Canned,
    pairing: Pairing,
    views: Arc<Mutex<Vec<Seen>>>,
    follower: Arc<Kept>,
    store: AccountStore,
}

impl Phone {
    fn new(desk: &Desk) -> Self {
        Self::timed(desk, QUICK)
    }

    /// A phone whose waits are `timing`'s.
    fn timed(desk: &Desk, timing: Timing) -> Self {
        Self::over(
            desk,
            Scratch::new("phone-pairing"),
            MemoryKeychain::service_owner(),
            Canned::default(),
            timing,
        )
    }

    /// The app started again over what the phone kept.
    fn restarted(self, desk: &Desk) -> Self {
        let Phone {
            home,
            chain,
            canned,
            ..
        } = self;
        Self::over(desk, home, chain, canned, QUICK)
    }

    fn over(
        desk: &Desk,
        home: Scratch,
        chain: MemoryKeychain,
        canned: Canned,
        timing: Timing,
    ) -> Self {
        let views = Arc::new(Mutex::new(Vec::new()));
        let told = views.clone();
        let follower = Arc::new(Kept::default());
        let preparing = follower.clone();
        let pairing = Pairing::new(
            Arc::new(move |seen: &Seen| {
                if let Some(generation) = seen.account {
                    assert!(preparing
                        .prepared
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|(prepared, _)| *prepared == generation));
                }
                told.lock().unwrap().push(seen.clone());
            }),
            follower.clone(),
            timing,
        );
        let store = AccountStore::new(chain.clone(), home.path());
        let phone = Phone {
            home,
            chain,
            canned,
            pairing,
            views,
            follower,
            store,
        };
        phone.start(desk);
        phone
    }

    fn account(&self, desk: &Desk) -> Account {
        let store = AccountStore::new(self.chain.clone(), self.home.path());
        let wire = || Wire {
            fake: desk.world.fake.clone(),
            canned: self.canned.clone(),
        };
        let api = Api::without_sign_in(BASE, wire())
            .unwrap()
            .pausing_for_nothing();
        let client = Client::phone(
            BASE,
            wire(),
            store.clone(),
            FakeClock::at(desk.server.state().now),
        )
        .unwrap();
        Account {
            api,
            store,
            client,
            media: Default::default(),
            calls: Default::default(),
        }
    }

    fn start(&self, desk: &Desk) {
        self.pairing.start(
            Some(self.account(desk)),
            PHONE_NAME.into(),
            Network::Online {
                metered: false,
                identity: 0,
            },
        );
    }

    fn until(&self, what: &str, holds: impl Fn(&View) -> bool) -> View {
        until(what, || holds(&self.pairing.view()));
        self.pairing.view()
    }

    fn digits(&self) -> String {
        match self.until("the phone shows the digits", |view| {
            matches!(
                view,
                View::Joined {
                    digits: Some(_),
                    ..
                }
            )
        }) {
            View::Joined {
                digits: Some(digits),
                desktop,
                phone,
                ..
            } => {
                assert_eq!(desktop.as_deref(), Some("Studio iMac"));
                assert_eq!(phone, PHONE_NAME);
                digits
            }
            _ => unreachable!(),
        }
    }

    fn confirm(&self, added: bool) {
        self.until("computer confirmation", |view| *view == View::Confirm);
        assert!(self.pairing.seen().account.is_none());
        self.pairing
            .confirm(self.pairing.seen().number, added)
            .unwrap();
    }

    fn paired(&self) -> View {
        self.until("the phone is paired", |view| {
            matches!(view, View::Paired { .. })
        })
    }

    fn unpaired(&self) -> Option<Ended> {
        match self.until("the pairing ended", |view| {
            matches!(view, View::Unpaired { .. })
        }) {
            View::Unpaired { ended } => ended,
            _ => unreachable!(),
        }
    }

    fn keeps_nothing(&self) -> bool {
        self.store.load().unwrap().is_none()
    }

    fn told(&self) -> Vec<View> {
        self.views
            .lock()
            .unwrap()
            .iter()
            .map(|seen| seen.view.clone())
            .collect()
    }
}

/// Pairs a phone by its typed code, and answers it with its desktop.
fn paired() -> (Desk, Phone) {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    desk.add(&mut pairing, &digits);
    phone.confirm(true);
    phone.paired();
    // The page is told before the account is followed.
    until("following", || phone.follower.followed() == 1);
    (desk, phone)
}

#[test]
fn a_typed_code_pairs_once_the_desktop_adds_it() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    let mut pairing = desk.open();

    let view = phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    assert!(matches!(view, View::Joined { digits: None, .. }));
    desk.request(&mut pairing);
    let digits = phone.digits();
    assert!(phone.keeps_nothing(), "nothing is kept before Add");
    assert_eq!(phone.follower.followed(), 0, "nor followed");

    desk.add(&mut pairing, &digits);
    phone.confirm(true);
    assert_eq!(
        phone.paired(),
        View::Paired {
            login: Some("octocat".into())
        }
    );
    // The page is told before the account is followed.
    until("following", || phone.follower.followed() == 1);
    assert_eq!(*phone.follower.labels.lock().unwrap(), ["Pixel 9"]);
    let record = phone.store.load().unwrap().unwrap();
    assert!(record.phone_finish().is_none() && record.key().is_some());
    assert!(phone.told().contains(&View::Paired {
        login: Some("octocat".into())
    }));
}

#[test]
fn a_typed_pairing_waits_across_restart_and_no_removes_the_account() {
    let (desk, phone) = added(|_, _, _| {});
    phone.until("confirmation", |view| *view == View::Confirm);
    assert_eq!(phone.follower.followed(), 0);
    assert!(phone.follower.prepared.lock().unwrap().is_empty());
    assert!(phone.store.phone_confirmation().unwrap());
    assert!(phone.pairing.confirm(0, true).is_err());
    let phone = phone.restarted(&desk);
    phone.confirm(false);
    assert_eq!(phone.unpaired(), None);
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
    assert!(!phone.store.phone_confirmation().unwrap());
    assert_eq!(phone.restarted(&desk).unpaired(), None);
}

#[test]
fn a_scanned_link_pairs_through_the_camera() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let platform = Arc::new(StandIn::default());
    platform.scan_answer(Ok(Scanned::Read(Zeroizing::new(link_of(&pairing)))));
    let app = app_phone(platform.clone());
    assert!(matches!(
        crate::scan(&app, &phone.pairing),
        Ok(crate::ScanEnd::Joined {
            view: Seen {
                view: View::Joined { .. },
                ..
            }
        })
    ));
    desk.request(&mut pairing);
    let digits = phone.digits();
    desk.add(&mut pairing, &digits);
    phone.paired();
}

#[test]
fn the_camera_takes_only_a_full_link_never_a_bare_code() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    let platform = Arc::new(StandIn::default());
    platform.scan_answer(Ok(Scanned::Read(Zeroizing::new(typed(&pairing)))));
    let app = app_phone(platform);
    let said = crate::scan(&app, &phone.pairing).unwrap_err();
    assert!(
        said.message.contains("not a pairing code"),
        "{}",
        said.message
    );
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    assert!(phone
        .told()
        .iter()
        .all(|view| !matches!(view, View::Joined { .. })));
    // Typed, the same code joins.
    assert!(matches!(
        phone.pairing.enter(&typed(&pairing), Source::Typed),
        Ok(View::Joined { .. })
    ));
}

/// The app's lock and camera over `platform`, open.
fn app_phone(platform: Arc<StandIn>) -> crate::Phone {
    let scans = Arc::new(crate::Scans::default());
    let gate = crate::gate::Gate::new(
        platform.clone(),
        crate::gate_told(platform.clone(), scans.clone(), |_| {}),
    );
    gate.start();
    platform.answer(Ok(Prompted::Passed));
    gate.unlock();
    crate::Phone {
        platform,
        gate,
        scans,
    }
}

#[test]
fn a_camera_that_cannot_scan_says_why_and_shows_nothing() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let platform = Arc::new(StandIn::default());
    let app = app_phone(platform.clone());
    platform.set_camera(Camera::Missing);
    assert_eq!(
        crate::scan(&app, &phone.pairing),
        Ok(crate::ScanEnd::NoCamera)
    );
    platform.set_camera(Camera::NoServices);
    assert_eq!(
        crate::scan(&app, &phone.pairing),
        Ok(crate::ScanEnd::NoServices)
    );
    platform.set_camera(Camera::Ready);
    platform.allow(Ok(false));
    assert_eq!(
        crate::scan(&app, &phone.pairing),
        Ok(crate::ScanEnd::Refused)
    );
    platform.scan_answer(Err(crate::platform::PlatformError::Unavailable));
    assert_eq!(
        crate::scan(&app, &phone.pairing).unwrap_err().message,
        "The camera did not open. Type the code instead."
    );
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
}

#[test]
fn the_phone_locking_puts_the_camera_away_and_drops_what_it_read() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    let app = Arc::new(app_phone(platform.clone()));
    let end = scanning(&app, &phone);
    until("the camera is up", || platform.scanning() == 1);
    put_away(&app);
    assert_eq!(ending(&end), Some(Ok(crate::ScanEnd::Cancelled)));
    assert_eq!(platform.scans_cancelled(), 1);

    // A code read as the phone locks is not entered.
    let end = scanning(&app, &phone);
    until("the camera is up again", || platform.scanning() == 1);
    platform.set_lock_unheard(Lock::Locked);
    let opened = desk.open();
    platform.scan_answer(Ok(Scanned::Read(Zeroizing::new(link_of(&opened)))));
    assert!(matches!(ending(&end), Some(Err(_))));
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    put_away(&app);
    assert_eq!(
        platform.scans_cancelled(),
        1,
        "no camera was up to put away"
    );
}

/// Puts the camera away as leaving Scan does.
fn put_away(app: &crate::Phone) {
    crate::put_the_camera_away(app.platform.clone(), app.scans.clone());
}

/// A scan on a thread of its own, and how it ends.
fn scanning(
    app: &Arc<crate::Phone>,
    phone: &Arc<Phone>,
) -> std::sync::mpsc::Receiver<Result<crate::ScanEnd, Failure>> {
    let (ended, end) = std::sync::mpsc::channel();
    let (app, phone) = (app.clone(), phone.clone());
    std::thread::spawn(move || {
        let _ = ended.send(crate::scan(&app, &phone.pairing));
    });
    end
}

/// How the scan ended, or none when it did not within a while.
fn ending(
    end: &std::sync::mpsc::Receiver<Result<crate::ScanEnd, Failure>>,
) -> Option<Result<crate::ScanEnd, Failure>> {
    end.recv_timeout(Duration::from_secs(10)).ok()
}

#[test]
fn a_cancel_during_the_camera_prompt_shows_no_camera() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    let app = Arc::new(app_phone(platform.clone()));
    platform.hold_prompt();
    let end = scanning(&app, &phone);
    until("the prompt is up", || platform.asking() == 1);
    put_away(&app);
    platform.allow(Ok(true));
    let ended = ending(&end);
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert_eq!(ended, Some(Ok(crate::ScanEnd::Cancelled)));
    assert_eq!(platform.scans_started(), 0);
}

#[test]
fn the_phone_locking_during_the_camera_prompt_shows_no_camera() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    let app = Arc::new(app_phone(platform.clone()));
    platform.hold_prompt();
    let end = scanning(&app, &phone);
    until("the prompt is up", || platform.asking() == 1);
    platform.set_lock_unheard(Lock::Locked);
    platform.allow(Ok(true));
    let ended = ending(&end);
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert!(matches!(
        ended,
        Some(Ok(crate::ScanEnd::Cancelled)) | Some(Err(_))
    ));
    assert_eq!(platform.scans_started(), 0);
}

#[test]
fn leaving_scan_before_the_camera_is_up_puts_it_away_once_it_is() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    let app = Arc::new(app_phone(platform.clone()));
    platform.bind_late();
    let end = scanning(&app, &phone);
    until("the scan is under way", || platform.scanning() == 1);
    put_away(&app);
    platform.bind();
    let ended = ending(&end);
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert_eq!(ended, Some(Ok(crate::ScanEnd::Cancelled)));
}

#[test]
fn a_code_seen_after_a_cancel_is_never_joined() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    let app = Arc::new(app_phone(platform.clone()));
    platform.bind_late();
    let end = scanning(&app, &phone);
    until("the scan is under way", || platform.scanning() == 1);
    put_away(&app);
    platform.scan_answer(Ok(Scanned::Read(Zeroizing::new(link_of(&desk.open())))));
    assert_eq!(ending(&end), Some(Ok(crate::ScanEnd::Cancelled)));
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
}

#[test]
fn the_app_locking_puts_the_camera_away_as_the_app_wires_it() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    let app = Arc::new(app_phone(platform.clone()));
    platform.bind_late();
    let end = scanning(&app, &phone);
    until("the scan is under way", || platform.scanning() == 1);
    platform.set_lock(Lock::Locked);
    platform.bind();
    assert_eq!(ending(&end), Some(Ok(crate::ScanEnd::Cancelled)));
}

#[test]
fn a_wrong_code_says_why_and_changes_nothing() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let short = phone.pairing.enter("HX4F 9KQ", Source::Typed).unwrap_err();
    assert!(short.message.starts_with("That is not a pairing code."));
    let unknown = phone.pairing.enter("HX4F 9KQ2", Source::Typed).unwrap_err();
    assert!(unknown.message.starts_with("That code is not known"));
    let other = phone
        .pairing
        .enter("https://other.example/phone#1.HX4F9KQ2.AAAA", Source::Typed)
        .unwrap_err();
    assert!(other.message.contains("another Chord account service"));
    for failure in [&short, &unknown, &other] {
        assert!(!failure.message.contains("HX4F"));
    }
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    assert!(phone.keeps_nothing());
}

#[test]
fn a_code_another_phone_used_first_is_refused() {
    let desk = Desk::new();
    let first = Phone::new(&desk);
    let second = Phone::new(&desk);
    let pairing = desk.open();
    first
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    let refused = second
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap_err();
    assert!(refused
        .message
        .starts_with("Another phone used that code first."));
}

#[test]
fn a_pairing_that_runs_out_ends_on_the_phone() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    phone.digits();
    desk.server.state().now += 3_600;
    assert_eq!(phone.unpaired(), Some(Ended::Expired));
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn not_me_on_the_desktop_ends_the_pairing_on_the_phone() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    phone.digits();
    pairing.not_me(&desk.world.client).unwrap();
    assert_eq!(phone.unpaired(), Some(Ended::Cancelled));
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn cancel_on_the_phone_before_add_keeps_nothing() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    // A poll under way as the person cancels may keep an answer, so the
    // phone is told Cancelling until that poll is back.
    let cancelled = phone.pairing.cancel().unwrap();
    assert!(
        matches!(cancelled, View::Cancelling | View::Unpaired { ended: None }),
        "{cancelled:?}"
    );
    assert_eq!(phone.unpaired(), None);
    assert!(phone.pairing.cancel().is_err(), "nothing waits any more");

    desk.add(&mut pairing, &digits);
    std::thread::sleep(QUICK.poll * 10);
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn a_cancel_while_the_answer_is_on_its_way_signs_the_phone_out_and_keeps_nothing() {
    let desk = Desk::new();
    let hold = Hold::over(&desk);
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    hold.arm("/poll");
    until("a poll is under way", || hold.holding());
    desk.add(&mut pairing, &digits);

    let cancelled = phone.pairing.cancel().unwrap();
    assert_eq!(cancelled, View::Cancelling);
    hold.release();
    assert_eq!(phone.unpaired(), None);
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
    assert_eq!(
        desk.phone_device(),
        None,
        "the device the finish made is removed"
    );
    assert!(
        !phone
            .told()
            .iter()
            .any(|view| matches!(view, View::Paired { .. })),
        "{:?}",
        phone.told()
    );
}

#[test]
fn a_cancel_while_finishing_signs_the_phone_out_and_keeps_nothing() {
    let (desk, phone) = added(|desk, pairing, _| {
        let path = format!("phone-pairings/{}/finish", pairing.pairing());
        desk.server.state().unreachable.insert(path);
    });
    phone.until("the phone is finishing", |view| {
        matches!(view, View::Finishing { .. })
    });
    assert!(phone.pairing.cancel().is_ok());
    assert_eq!(phone.unpaired(), Some(Ended::SignOutOffline));
    assert!(phone.keeps_nothing());
    desk.server.state().unreachable.clear();
    let phone = phone.restarted(&desk);
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
}

#[test]
fn a_join_that_comes_back_after_the_pairing_moved_on_is_dropped() {
    let desk = Desk::new();
    let hold = Hold::over(&desk);
    let phone = Arc::new(Phone::new(&desk));
    let pairing = desk.open();
    let code = typed(&pairing);
    hold.arm("/join");
    let entering = phone.clone();
    let entered = std::thread::spawn(move || entering.pairing.enter(&code, Source::Typed));
    until("the join is under way", || hold.holding());
    phone.start(&desk);
    hold.release();
    assert!(entered.join().unwrap().is_err());
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    assert!(phone
        .told()
        .iter()
        .all(|view| !matches!(view, View::Joined { .. })));
}

#[test]
fn a_code_cannot_be_entered_while_a_pairing_waits() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    let busy = phone
        .pairing
        .enter(&typed(&desk.open()), Source::Typed)
        .unwrap_err();
    assert_eq!(busy.message, "A pairing is already under way.");
}

#[test]
fn the_network_lost_at_the_look_up_says_so() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    desk.server.state().offline = true;
    let lost = phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap_err();
    assert!(lost
        .message
        .starts_with("Chord could not reach your account."));
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
}

#[test]
fn the_network_lost_at_the_join_is_sent_again_by_the_polls() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let join = format!("phone-pairings/{}/join", pairing.pairing());
    desk.server.state().unreachable.insert(join.clone());
    let view = phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    assert!(matches!(view, View::Joined { trouble: true, .. }));
    desk.server.state().unreachable.remove(&join);
    desk.request(&mut pairing);
    let digits = phone.digits();
    desk.add(&mut pairing, &digits);
    phone.confirm(true);
    phone.paired();
}

#[test]
fn the_network_lost_while_waiting_shows_trouble_and_goes_on() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    let poll = format!("phone-pairings/{}/poll", pairing.pairing());
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.server.state().unreachable.insert(poll.clone());
    phone.until("the phone shows the trouble", |view| {
        matches!(view, View::Joined { trouble: true, .. })
    });
    desk.server.state().unreachable.remove(&poll);
    desk.request(&mut pairing);
    let digits = phone.digits();

    desk.server.state().unreachable.insert(poll.clone());
    desk.add(&mut pairing, &digits);
    let shown = phone.until("the phone shows the trouble with the digits", |view| {
        matches!(
            view,
            View::Joined {
                trouble: true,
                digits: Some(_),
                ..
            }
        )
    });
    assert!(matches!(shown, View::Joined { digits: Some(kept), .. } if kept == digits));
    assert!(phone.keeps_nothing());
    desk.server.state().unreachable.remove(&poll);
    phone.confirm(true);
    phone.paired();
}

#[test]
fn a_finish_whose_answer_was_lost_is_settled_by_a_ticket() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().lose.insert(finish);
    desk.add(&mut pairing, &digits);
    phone.confirm(true);
    assert_eq!(
        phone.paired(),
        View::Paired {
            login: Some("octocat".into())
        }
    );
    assert!(phone
        .told()
        .iter()
        .any(|view| matches!(view, View::Finishing { .. })));
    assert!(phone
        .store
        .load()
        .unwrap()
        .unwrap()
        .phone_finish()
        .is_none());
    assert_eq!(phone.follower.followed(), 1);
}

#[test]
fn finishing_waits_while_the_ticket_cannot_tell_and_goes_on_when_the_network_returns() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().lose.insert(finish);
    desk.server
        .state()
        .unreachable
        .insert("device-tickets".into());
    desk.add(&mut pairing, &digits);
    phone.until("the phone is finishing with trouble", |view| {
        matches!(view, View::Finishing { trouble: true })
    });
    assert!(
        phone
            .store
            .load()
            .unwrap()
            .unwrap()
            .phone_finish()
            .is_some(),
        "all is kept"
    );
    assert_eq!(phone.follower.followed(), 0);

    desk.server.state().unreachable.clear();
    phone.pairing.network(Network::Offline);
    phone.pairing.network(Network::Online {
        metered: true,
        identity: 0,
    });
    phone.confirm(true);
    phone.paired();
}

#[test]
fn the_network_returning_during_a_try_is_not_missed() {
    let desk = Desk::new();
    let hold = Hold::over(&desk);
    let phone = Phone::timed(
        &desk,
        Timing {
            poll: QUICK.poll,
            first_wait: Duration::from_secs(600),
            longest_wait: Duration::from_secs(600),
        },
    );
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    desk.server
        .state()
        .lose
        .insert(format!("phone-pairings/{}/finish", pairing.pairing()));
    hold.arm("/finish");
    desk.add(&mut pairing, &digits);
    until("the finish is under way", || hold.holding());
    phone.pairing.network(Network::Offline);
    phone.pairing.network(Network::Online {
        metered: false,
        identity: 0,
    });
    hold.release();
    phone.confirm(true);
    phone.paired();
}

#[test]
fn the_waits_grow_to_the_longest() {
    let timing = Timing {
        poll: Duration::from_secs(2),
        first_wait: Duration::from_secs(2),
        longest_wait: Duration::from_secs(60),
    };
    let waits: Vec<u64> = (0..7)
        .map(|tries| timing.wait_after(tries).as_secs())
        .collect();
    assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60]);
    assert_eq!(timing.wait_after(u32::MAX).as_secs(), 60);
}

/// The desktop's name as the phone shows it, for a desktop that opened
/// its pairing as `name`.
fn desktop_shown_as(name: &str) -> Option<String> {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desktop::open(&desk.world.client, name).unwrap();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    match phone.until("the phone shows the digits", |view| {
        matches!(
            view,
            View::Joined {
                digits: Some(_),
                ..
            }
        )
    }) {
        View::Joined { desktop, .. } => desktop,
        _ => unreachable!(),
    }
}

#[test]
fn the_desktops_name_shows_without_control_or_bidi_characters() {
    assert_eq!(
        desktop_shown_as("Studio\u{202E}\u{200B} iMac\u{0007}\u{2066}").as_deref(),
        Some("Studio iMac")
    );
    assert_eq!(
        desktop_shown_as("Studio\n\t  iMac").as_deref(),
        Some("Studio iMac")
    );
    assert_eq!(
        desktop_shown_as("\u{202E}\u{200F}").as_deref(),
        Some("your desktop")
    );
}

#[test]
fn a_long_desktop_name_is_cut_short() {
    let shown = desktop_shown_as(&"Studio iMac ".repeat(5)).unwrap();
    assert!(shown.chars().count() <= DESKTOP_NAME_LONGEST, "{shown}");
    assert!(shown.starts_with("Studio iMac Studio iMac"));
    assert!(shown.ends_with('…') && !shown.ends_with(" …"), "{shown}");
}

#[test]
fn an_app_ended_before_add_starts_over() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    phone.digits();
    phone.pairing.cancel().unwrap();
    // A cancellation the ended app left unfinished is finished by a thread
    // of the next start.
    let phone = phone.restarted(&desk);
    phone.until("the cancelled pairing is gone", |view| {
        *view == View::Unpaired { ended: None }
    });
    assert!(phone.keeps_nothing());
}

#[test]
fn an_app_ended_after_add_finishes_at_its_next_start() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().unreachable.insert(finish.clone());
    desk.add(&mut pairing, &digits);
    phone.until("the phone is finishing", |view| {
        matches!(view, View::Finishing { .. })
    });
    let phone = phone.restarted(&desk);
    phone.until("the phone is finishing", |view| {
        matches!(view, View::Finishing { .. })
    });
    desk.server.state().unreachable.remove(&finish);
    phone.pairing.network(Network::Offline);
    phone.pairing.network(Network::Online {
        metered: false,
        identity: 0,
    });
    phone.confirm(true);
    phone.paired();
    assert_eq!(phone.follower.followed(), 1);
}

/// Adds the phone on the desktop, with `before` done once the phone shows
/// the digits.
fn added(before: impl FnOnce(&Desk, &DesktopPairing, &Phone)) -> (Desk, Phone) {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    before(&desk, &pairing, &phone);
    desk.add(&mut pairing, &digits);
    (desk, phone)
}

/// Whether the phone ever told the page it was in no account, or still
/// joined, after it told it was finishing.
fn left_finishing(told: &[View]) -> bool {
    told.iter()
        .skip_while(|view| !matches!(view, View::Finishing { .. }))
        .any(|view| matches!(view, View::Unpaired { .. } | View::Joined { .. }))
}

#[test]
fn a_kept_answer_whose_finish_cannot_reach_the_account_stays_on_finishing() {
    let finish = Arc::new(Mutex::new(String::new()));
    let unreachable = finish.clone();
    let (desk, phone) = added(move |desk, pairing, _| {
        let path = format!("phone-pairings/{}/finish", pairing.pairing());
        desk.server.state().unreachable.insert(path.clone());
        *unreachable.lock().unwrap() = path;
    });
    phone.until("the phone is finishing with trouble", |view| {
        matches!(view, View::Finishing { trouble: true })
    });
    assert!(!phone.keeps_nothing(), "the answer is kept");
    desk.server
        .state()
        .unreachable
        .remove(&*finish.lock().unwrap());
    phone.pairing.network(Network::Offline);
    phone.pairing.network(Network::Online {
        metered: false,
        identity: 0,
    });
    phone.confirm(true);
    phone.paired();
    assert!(!left_finishing(&phone.told()), "{:?}", phone.told());
}

#[test]
fn a_finish_refused_after_the_keep_wipes_before_it_says_so() {
    for (status, body, said) in [
        (
            426,
            serde_json::json!({ "error": "upgrade_required", "min_version": "9.0.0" }),
            Ended::TooOld,
        ),
        (200, serde_json::json!({ "no": "device" }), Ended::Broken),
    ] {
        let (_desk, phone) = added(|_, pairing, phone| {
            let path = format!("phone-pairings/{}/finish", pairing.pairing());
            phone.canned.set(&path, status, body.clone());
        });
        assert_eq!(phone.unpaired(), Some(said));
        assert!(phone.keeps_nothing(), "{said:?} left the keys");
        assert_eq!(phone.follower.followed(), 0);
    }
}

#[test]
fn a_ticket_that_says_too_old_or_signed_out_ends_finishing() {
    for (status, code, said) in [
        (426, "upgrade_required", Ended::TooOld),
        (401, "signed_out", Ended::Removed),
    ] {
        let (_desk, phone) = added(|desk, pairing, phone| {
            let path = format!("phone-pairings/{}/finish", pairing.pairing());
            desk.server.state().lose.insert(path);
            phone.canned.refusal("device-tickets", status, code);
        });
        assert_eq!(phone.unpaired(), Some(said));
        assert!(phone.keeps_nothing(), "{code} left the keys");
    }
}

#[test]
fn a_paired_phone_follows_its_account_at_each_start() {
    let (desk, phone) = paired();
    let phone = phone.restarted(&desk);
    assert_eq!(
        phone.pairing.view(),
        View::Paired {
            login: Some("octocat".into())
        }
    );
    assert_eq!(*phone.follower.labels.lock().unwrap(), ["Pixel 9"]);
}

#[test]
fn a_paused_phone_can_be_wiped_only_by_explicit_reset() {
    let (desk, phone) = paused_phone();
    assert!(!phone.keeps_nothing());
    assert_eq!(phone.pairing.reset(), Ok(View::Unpaired { ended: None }));
    assert!(phone.keeps_nothing());
    assert!(phone.chain.get("phone-outbox-v1").unwrap().is_none());
    assert!(desk.phone_device().is_some());
}

fn paused_phone() -> (Desk, Phone) {
    use chord_link::account_keys::new_key::{make, plan};
    let (desk, phone) = paired();
    let client = phone.account(&desk).client;
    chord_link::account_phone::keys::take_up(&client).unwrap();
    let desktop = &desk.world.client;
    make(desktop, &plan(desktop).unwrap(), &[], 1_000_001).unwrap();
    desk.server.state().keys.as_mut().unwrap().rotations[0].device_proof = None;
    assert!(chord_link::account_phone::keys::take_up(&client).is_err());
    phone.chain.set("phone-outbox-v1", b"pending").unwrap();
    let records = crate::sessions::account::AccountRecords {
        changed: Arc::new(|| {}),
        reader: Arc::new(Reader::new(client)),
        gone: phone.follower.gone.lock().unwrap().clone().unwrap(),
    };
    records.refresh();
    assert_eq!(phone.unpaired(), Some(Ended::KeyChanged));
    (desk, phone)
}

#[test]
fn paused_pairing_reports_the_reason_independently_of_reset_availability() {
    let (_desk, phone) = paused_phone();
    for (error, reason) in [
        (Error::Expired, Ended::Expired),
        (Error::DeviceLimit, Ended::DeviceLimit),
        (Error::TooOld { min_version: None }, Ended::TooOld),
        (Error::Cancelled, Ended::Cancelled),
        (Error::KeyRefused, Ended::ResetRequired),
        (Error::OtherAccount, Ended::ResetRequired),
        (Error::AccountRestarted, Ended::AccountRestarted),
    ] {
        let view = View::Unpaired {
            ended: Some(ended(&error)),
        };
        let seen = lock(&phone.pairing.shared.state).show(view);
        assert!(seen.paused);
        assert_eq!(
            seen.view,
            View::Unpaired {
                ended: Some(reason)
            }
        );
    }
    assert_eq!(phone.pairing.reset(), Ok(View::Unpaired { ended: None }));
    assert!(!phone.pairing.seen().paused);
}

#[test]
fn no_after_finish_removes_only_the_new_registration_and_restores_the_pause() {
    let (desk, phone) = paused_phone();
    let old = desk.phone_device().unwrap();
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    desk.add(&mut pairing, &phone.digits());
    phone.until("confirmation", |view| *view == View::Confirm);
    let new = *phone.store.load().unwrap().unwrap().device().unwrap();
    assert_ne!(new, old);
    assert!(desk.server.state().devices.contains_key(&new));
    phone.confirm(false);
    assert_eq!(phone.unpaired(), Some(Ended::Cancelled));
    assert!(phone.pairing.seen().paused);
    assert!(!desk.server.state().devices.contains_key(&new));
    assert!(desk.server.state().devices.contains_key(&old));
    assert_eq!(phone.store.load().unwrap().unwrap().device(), Some(&old));
    assert!(phone.chain.get("phone-outbox-v1").unwrap().is_some());
}

#[test]
fn an_unverified_key_stops_following_and_keeps_phone_work_through_setup() {
    let (desk, phone) = paused_phone();
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    desk.add(&mut pairing, &phone.digits());
    phone.confirm(true);
    phone.paired();
    assert!(phone.chain.get("phone-outbox-v1").unwrap().is_some());
    assert!(!phone.store.load().unwrap().unwrap().needs_setup());
}

#[test]
fn a_phone_removed_from_its_account_wipes_everything_and_says_so() {
    let (desk, phone) = paired();
    let records = phone.home.path().join("records.json");
    std::fs::write(&records, b"{}").unwrap();
    phone
        .chain
        .set("phone-outbox-v1", b"sealed outgoing words")
        .unwrap();
    let stops = phone.follower.stopped.load(Ordering::SeqCst);
    phone.follower.removed();
    assert_eq!(phone.unpaired(), Some(Ended::Removed));
    assert!(phone.chain.get("phone-outbox-v1").unwrap().is_none());
    assert!(phone.keeps_nothing());
    assert!(!records.exists());
    assert_eq!(phone.follower.stopped.load(Ordering::SeqCst), stops + 1);
    let phone = phone.restarted(&desk);
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
}

/// What the relay client and the record reader keep beside the store,
/// whole and half written.
fn kept_files(phone: &Phone) -> Vec<std::path::PathBuf> {
    let home = phone.home.path();
    let remote = home.join("remote");
    std::fs::create_dir_all(&remote).unwrap();
    let files = [
        home.join("records.json"),
        home.join("records.json.partial"),
        remote.join("relay-machines.json"),
        remote.join("relay-machines.json.partial"),
        remote.join("relay-client-removals.json"),
        remote.join("relay-client-removals.json.partial"),
    ];
    for file in &files {
        std::fs::write(file, b"{}").unwrap();
    }
    files.to_vec()
}

#[test]
fn a_removed_phone_deletes_the_half_written_files_too() {
    let (_desk, phone) = paired();
    let files = kept_files(&phone);
    phone.follower.removed();
    phone.until("the phone is out of the account", |view| {
        matches!(view, View::Unpaired { .. })
    });
    for file in files {
        assert!(!file.exists(), "{file:?} is left");
    }
}

#[test]
fn a_wipe_that_fails_does_not_say_everything_is_gone() {
    let (desk, phone) = paired();
    let records = phone.home.path().join("records.json");
    std::fs::create_dir_all(records.join("in-the-way")).unwrap();
    phone.follower.removed();
    phone.until("the phone says the wipe failed", |view| {
        matches!(
            view,
            View::Stuck {
                trouble: Trouble::Unwiped
            }
        )
    });
    assert!(!phone.told().contains(&View::Unpaired {
        ended: Some(Ended::Removed)
    }));
    std::fs::remove_dir_all(&records).unwrap();
    phone.pairing.retry().unwrap();
    assert_eq!(
        phone.pairing.view(),
        View::Unpaired {
            ended: Some(Ended::Removed)
        }
    );
    let phone = phone.restarted(&desk);
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
}

#[test]
fn a_wipe_deletes_the_files_before_the_keys() {
    let (_desk, phone) = paired();
    let files = kept_files(&phone);
    phone.chain.stop_after(Some(0));
    phone.follower.removed();
    phone.until("the phone says the wipe failed", |view| {
        matches!(view, View::Stuck { .. })
    });
    assert!(files.iter().all(|file| !file.exists()));
    assert!(!phone.keeps_nothing(), "the store stays as it was");
    phone.chain.stop_after(None);
    phone.pairing.retry().unwrap();
    assert_eq!(
        phone.pairing.view(),
        View::Unpaired {
            ended: Some(Ended::Removed)
        }
    );
    assert!(phone.keeps_nothing());
}

#[test]
fn files_an_ended_app_left_are_deleted_at_its_next_unpaired_start() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let files = kept_files(&phone);
    let phone = phone.restarted(&desk);
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    assert!(files.iter().all(|file| !file.exists()));
}

#[test]
fn the_record_reader_finding_the_phone_removed_tells_the_pairing() {
    let (desk, phone) = paired();
    let gone = Arc::new(AtomicUsize::new(0));
    let counted = gone.clone();
    let records = crate::sessions::account::AccountRecords {
        changed: Arc::new(|| {}),
        reader: Arc::new(Reader::new(phone.account(&desk).client)),
        gone: Arc::new(move |why| {
            assert_eq!(why, Interruption::Removed);
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    };
    records.refresh();
    assert_eq!(gone.load(Ordering::SeqCst), 0, "a phone in its account");
    desk.remove(&desk.phone_device().unwrap());
    records.refresh();
    assert_eq!(gone.load(Ordering::SeqCst), 1);
}

#[test]
fn a_phone_whose_keys_were_dropped_wipes_the_rest_at_its_start() {
    let (desk, phone) = paired();
    phone
        .store
        .update(&id(1), |record| {
            record.drop_phone_session();
            Ok(())
        })
        .unwrap();
    let phone = phone.restarted(&desk);
    assert_eq!(
        phone.pairing.view(),
        View::Unpaired {
            ended: Some(Ended::Removed)
        }
    );
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn a_phone_removed_before_its_finish_settled_starts_again() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    let finish = format!("phone-pairings/{}/finish", pairing.pairing());
    desk.server.state().lose.insert(finish);
    desk.server
        .state()
        .unreachable
        .insert("device-tickets".into());
    desk.add(&mut pairing, &digits);
    phone.until("the phone is finishing", |view| {
        matches!(view, View::Finishing { trouble: true })
    });
    desk.remove(&desk.phone_device().unwrap());
    desk.server.state().unreachable.clear();
    phone.pairing.network(Network::Offline);
    phone.pairing.network(Network::Online {
        metered: false,
        identity: 0,
    });
    assert_eq!(phone.unpaired(), Some(Ended::Unfinished));
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn a_store_that_cannot_be_read_waits_for_a_try_again() {
    let (desk, phone) = paired();
    phone
        .chain
        .refuse(Some(KeychainError::Locked("locked".into())));
    let phone = phone.restarted(&desk);
    assert_eq!(
        phone.pairing.view(),
        View::Stuck {
            trouble: Trouble::Unreadable
        }
    );
    assert!(phone.pairing.enter("HX4F 9KQ2", Source::Typed).is_err());
    assert!(
        phone.pairing.reset().is_err(),
        "only a damaged record resets"
    );
    phone.chain.refuse(None);
    phone.pairing.retry().unwrap();
    phone.paired();
}

#[test]
fn a_damaged_record_is_reset_only_when_asked() {
    let (desk, phone) = paired();
    let record = phone
        .chain
        .items()
        .into_keys()
        .find(|name| name != "index")
        .unwrap();
    phone.chain.tamper(&record, Some(b"not a record".to_vec()));
    let phone = phone.restarted(&desk);
    let damaged = View::Stuck {
        trouble: Trouble::Damaged,
    };
    assert_eq!(phone.pairing.view(), damaged);
    phone.pairing.retry().unwrap();
    assert_eq!(
        phone.pairing.view(),
        damaged,
        "trying again changes nothing"
    );
    assert_eq!(phone.pairing.reset(), Ok(View::Unpaired { ended: None }));
    assert!(phone.keeps_nothing());
}

#[test]
fn each_view_told_is_numbered_after_the_one_before() {
    let (_desk, phone) = paired();
    let numbers: Vec<u64> = phone
        .views
        .lock()
        .unwrap()
        .iter()
        .map(|seen| seen.number)
        .collect();
    assert!(
        numbers.windows(2).all(|pair| pair[0] < pair[1]),
        "{numbers:?}"
    );
    assert_eq!(phone.pairing.seen().number, *numbers.last().unwrap());
    assert_eq!(
        serde_json::to_value(phone.pairing.seen()).unwrap()["state"],
        "paired"
    );
}

#[test]
fn a_build_with_no_account_service_pairs_nothing() {
    let pairing = Pairing::new(Arc::new(|_| {}), Arc::new(Kept::default()), QUICK);
    pairing.start(None, "Pixel 9".into(), Network::Offline);
    assert_eq!(pairing.view(), View::NoService);
    assert!(pairing.enter("HX4F 9KQ2", Source::Typed).is_err());
}

#[test]
fn the_page_is_told_what_it_draws_and_nothing_more() {
    let to = |view: View| serde_json::to_value(view).unwrap();
    assert_eq!(
        to(View::Joined {
            digits: Some("482 117".into()),
            desktop: Some("studio".into()),
            phone: "Pixel 9".into(),
            trouble: false
        }),
        serde_json::json!({ "state": "joined", "digits": "482 117", "desktop": "studio", "phone": "Pixel 9", "trouble": false })
    );
    assert_eq!(
        to(View::Unpaired {
            ended: Some(Ended::DeviceLimit)
        }),
        serde_json::json!({ "state": "unpaired", "ended": "device-limit" })
    );
    assert_eq!(
        to(View::Finishing { trouble: true }),
        serde_json::json!({ "state": "finishing", "trouble": true })
    );
    assert_eq!(
        to(View::Paired { login: None }),
        serde_json::json!({ "state": "paired", "login": null })
    );
    assert_eq!(
        to(View::Stuck {
            trouble: Trouble::Unwiped
        }),
        serde_json::json!({ "state": "stuck", "trouble": "unwiped" })
    );
    assert_eq!(
        to(View::Cancelling),
        serde_json::json!({ "state": "cancelling" })
    );
    assert_eq!(
        to(View::NoService),
        serde_json::json!({ "state": "no-service" })
    );
    assert_eq!(
        serde_json::to_value(crate::ScanEnd::NoServices).unwrap(),
        serde_json::json!({ "ended": "no-services" })
    );
}

#[test]
fn review842_cancel_survives_process_death() {
    let desk = Desk::new();
    let hold = Hold::over(&desk);
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    hold.arm("/finish");
    desk.add(&mut pairing, &digits);
    until("finish is held", || hold.holding());
    assert_eq!(phone.pairing.cancel().unwrap(), View::Cancelling);
    // Snapshot the durable state at the exact process-death boundary.
    let snapshot = phone.chain.copy();
    let restarted = Phone::over(
        &desk,
        Scratch::new("review842-restarted"),
        snapshot,
        Canned::default(),
        QUICK,
    );
    let result = restarted.until("restart resolves", |v| {
        matches!(v, View::Paired { .. } | View::Unpaired { .. })
    });
    hold.release();
    phone.unpaired();
    assert!(
        matches!(result, View::Unpaired { .. }),
        "cancelled phone restarted as {result:?}"
    );
}

#[test]
fn cancellation_never_follows_after_a_crash_at_any_durable_write() {
    for boundary in ["/poll", "/finish"] {
        let desk = Desk::new();
        let hold = Hold::over(&desk);
        let phone = Phone::new(&desk);
        let mut pairing = desk.open();
        phone
            .pairing
            .enter(&typed(&pairing), Source::Typed)
            .unwrap();
        desk.request(&mut pairing);
        let digits = phone.digits();
        hold.arm(boundary);
        if boundary == "/poll" {
            until("poll held", || hold.holding());
        }
        desk.add(&mut pairing, &digits);
        until("network boundary held", || hold.holding());
        phone.chain.record_changes();
        phone.pairing.cancel().unwrap();
        hold.release();
        phone.unpaired();
        let snapshots = phone.chain.snapshots();
        assert!(snapshots.len() > 2);
        for snapshot in snapshots {
            let restarted = Phone::over(
                &desk,
                Scratch::new("cancel-write-boundary"),
                snapshot,
                Canned::default(),
                QUICK,
            );
            let view = restarted.until("restart resolves cancellation", |view| {
                matches!(
                    view,
                    View::Unpaired { .. } | View::Paired { .. } | View::Stuck { .. }
                )
            });
            assert!(!matches!(view, View::Paired { .. }));
            assert_eq!(restarted.follower.followed(), 0);
        }
    }
}

#[test]
fn cancel_before_the_poll_saves_survives_restart() {
    let desk = Desk::new();
    let hold = Hold::over(&desk);
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    hold.arm("/poll");
    until("poll held before saving", || hold.holding());
    desk.add(&mut pairing, &digits);
    assert_eq!(phone.pairing.cancel().unwrap(), View::Cancelling);
    let copy = phone.chain.copy();
    let restarted = Phone::over(
        &desk,
        Scratch::new("cancel-before-save"),
        copy,
        Canned::default(),
        QUICK,
    );
    restarted.unpaired();
    assert_eq!(restarted.follower.followed(), 0);
    hold.release();
    phone.unpaired();
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn cancel_is_not_acknowledged_if_its_intent_cannot_be_saved() {
    let desk = Desk::new();
    let hold = Hold::over(&desk);
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    phone.digits();
    hold.arm("/poll");
    until("poll held", || hold.holding());
    phone.chain.stop_after(Some(0));
    assert!(phone.pairing.cancel().is_err());
    assert!(matches!(phone.pairing.view(), View::Joined { .. }));
    phone.chain.stop_after(None);
    phone.pairing.cancel().unwrap();
    hold.release();
    phone.unpaired();
}

#[test]
fn damaged_index_never_loses_the_unwiped_state_on_retry_or_restart() {
    let (desk, phone) = paired();
    phone.chain.set_service_owner(false);
    until("following", || phone.follower.followed() == 1);
    phone.chain.tamper("index", Some(b"damaged".to_vec()));
    let phone = phone.restarted(&desk);
    assert_eq!(
        phone.pairing.view(),
        View::Stuck {
            trouble: Trouble::Damaged
        }
    );
    phone.pairing.reset().unwrap();
    assert_eq!(
        phone.pairing.view(),
        View::Stuck {
            trouble: Trouble::Unwiped
        }
    );
    phone.pairing.retry().unwrap();
    assert_eq!(
        phone.pairing.view(),
        View::Stuck {
            trouble: Trouble::Unwiped
        }
    );
    let restarted = Phone::over(
        &desk,
        Scratch::new("damaged-index-restart"),
        phone.chain.copy(),
        Canned::default(),
        QUICK,
    );
    assert_eq!(
        restarted.pairing.view(),
        View::Stuck {
            trouble: Trouble::Unwiped
        }
    );
}

#[test]
fn review842_resumed_finish_can_be_cancelled() {
    let (desk, phone) = added(|desk, pairing, _| {
        desk.server
            .state()
            .unreachable
            .insert(format!("phone-pairings/{}/finish", pairing.pairing()));
    });
    phone.until("finishing", |v| matches!(v, View::Finishing { .. }));
    let restarted = Phone::over(
        &desk,
        Scratch::new("review842-resume"),
        phone.chain.copy(),
        phone.canned.clone(),
        QUICK,
    );
    assert!(
        restarted.pairing.cancel().is_ok(),
        "a resumed finish refuses Cancel"
    );
}

#[test]
fn conversation_operations_cannot_cross_an_account_generation() {
    let (desk, phone) = paired();
    let before = phone.pairing.seen().account.unwrap();
    assert!(phone.pairing.in_account(before, || Ok(())).is_ok());
    phone.follower.removed();
    phone.unpaired();
    assert!(phone
        .pairing
        .in_account::<()>(before, || panic!("old account operation ran"))
        .is_err());
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let digits = phone.digits();
    desk.add(&mut pairing, &digits);
    phone.until("confirmation", |view| *view == View::Confirm);
    assert_eq!(phone.follower.followed(), 1, "only the first account");
    assert_eq!(phone.follower.prepared.lock().unwrap().len(), 1);
    phone.confirm(true);
    phone.paired();
    let after = phone.pairing.seen().account.unwrap();
    assert_ne!(before, after);
    assert!(phone
        .pairing
        .in_account::<()>(before, || panic!("old account operation ran"))
        .is_err());
    assert!(phone.pairing.in_account(after, || Ok(())).is_ok());
}

#[test]
fn a_wipe_waits_for_confirmed_quiescence() {
    let (_desk, phone) = paired();
    phone.follower.blocked.store(true, Ordering::SeqCst);
    phone.follower.removed();
    phone.until("removal resolves", |v| {
        matches!(v, View::Unpaired { .. } | View::Stuck { .. })
    });
    assert_eq!(
        phone.pairing.view(),
        View::Stuck {
            trouble: Trouble::Unwiped
        }
    );
    assert!(
        phone.store.load().unwrap().is_some(),
        "keys must stay until writers stop"
    );
    assert!(leaving(phone.home.path()));
    phone.follower.blocked.store(false, Ordering::SeqCst);
    phone.pairing.retry().unwrap();
    phone.unpaired();
    assert!(phone.keeps_nothing());
}

#[test]
fn a_scan_rejected_before_provider_binding_stays_active_until_dismantled() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    platform.reject_before_binding();
    let app = Arc::new(app_phone(platform.clone()));
    let end = scanning(&app, &phone);
    until("scanner starts", || platform.scanning() == 1);
    put_away(&app);
    let premature = Mutex::new(None);
    until("cancel settles or returns", || {
        *premature.lock().unwrap() = end.try_recv().ok();
        premature.lock().unwrap().is_some() || platform.settling()
    });
    let premature = premature.into_inner().unwrap();
    assert!(
        premature.as_ref().is_none_or(Result::is_err),
        "scan succeeded before the provider listener settled"
    );
    assert!(app.scans.is_open());
    platform.bind();
    if premature.is_none() {
        let answer = ending(&end).expect("the scan answers after binding");
        assert!(answer == Ok(crate::ScanEnd::Cancelled) || answer.is_err());
    }
    crate::retry_camera_cleanup(app.platform.clone(), app.scans.clone()).unwrap();
    assert!(!app.scans.is_open());
}

#[test]
fn backgrounding_ends_a_pending_camera_prompt_and_requires_a_new_scan() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    platform.hold_prompt();
    let app = Arc::new(app_phone(platform.clone()));
    let end = scanning(&app, &phone);
    until("permission prompt", || platform.asking() == 1);
    crate::scan_foreground(app.platform.clone(), app.scans.clone(), false);
    crate::scan_foreground(app.platform.clone(), app.scans.clone(), true);
    platform.allow(Ok(true));
    // An answer to the old permission prompt cannot arm another camera.
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert_eq!(ending(&end), Some(Ok(crate::ScanEnd::Cancelled)));
    assert_eq!(platform.scans_started(), 0);
}

#[test]
fn a_failed_camera_settlement_is_retried_by_the_next_scan() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let platform = Arc::new(StandIn::default());
    let app = app_phone(platform.clone());
    platform.fail_settlement(true);
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert!(crate::scan(&app, &phone.pairing).is_err());
    assert!(app.scans.is_open());
    platform.fail_settlement(false);
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert_eq!(
        crate::scan(&app, &phone.pairing),
        Ok(crate::ScanEnd::Cancelled)
    );
    assert!(!app.scans.is_open());
    assert_eq!(platform.scans_started(), 2);
}

#[test]
fn a_scan_that_waited_on_a_failing_settlement_asks_once_more() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    let app = Arc::new(app_phone(platform.clone()));
    platform.fail_settlement(true);
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert!(crate::scan(&app, &phone.pairing).is_err());
    platform.hold_settlement(true);
    until("the cleanup asks again", || platform.settling());

    // The attempt under way fails, the camera is free after it.
    platform.fail_settlement(false);
    platform.scan_answer(Ok(Scanned::Cancelled));
    let next = scanning(&app, &phone);
    assert!(
        next.recv_timeout(Duration::from_millis(100)).is_err(),
        "the scan waits for the attempt under way"
    );
    platform.hold_settlement(false);

    assert_eq!(ending(&next), Some(Ok(crate::ScanEnd::Cancelled)));
    assert!(!app.scans.is_open());
    assert_eq!(platform.scans_started(), 2);
}

#[test]
fn cancel_retries_a_failed_camera_settlement() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let platform = Arc::new(StandIn::default());
    let app = app_phone(platform.clone());
    platform.fail_settlement(true);
    platform.scan_answer(Ok(Scanned::Cancelled));
    assert!(crate::scan(&app, &phone.pairing).is_err());
    put_away(&app);
    until("cancel retries the failing barrier", || {
        platform.settlements() >= 2
    });
    assert!(app.scans.is_open());
    platform.fail_settlement(false);
    put_away(&app);
    until("cancel releases the recovered camera", || {
        !app.scans.is_open()
    });
}

#[test]
fn an_unanswered_camera_barrier_returns_to_a_recoverable_page() {
    let desk = Desk::new();
    let phone = Arc::new(Phone::new(&desk));
    let platform = Arc::new(StandIn::default());
    platform.reject_before_binding();
    let app = Arc::new(app_phone(platform.clone()));
    let end = scanning(&app, &phone);
    until("scanner starts", || platform.scanning() == 1);
    put_away(&app);
    until("native settlement starts", || platform.settling());
    let answer = ending(&end);
    let owned = app.scans.is_open();
    let retry = crate::scan(&app, &phone.pairing);
    let starts = platform.scans_started();
    let barriers = platform.settlements();
    platform.bind();
    assert!(
        matches!(answer, Some(Err(_))),
        "unanswered barrier stranded Scan: {answer:?}"
    );
    assert!(owned, "unconfirmed native setup lost its owner");
    assert!(retry.is_err(), "a new scan bypassed pending cleanup");
    assert_eq!(starts, 1);
    assert_eq!(barriers, 1, "retries must retain the unanswered barrier");
    platform.scan_answer(Ok(Scanned::Cancelled));
    let next = scanning(&app, &phone);
    until("the recovered camera starts a new scan", || {
        platform.scans_started() == 2
    });
    platform.bind();
    assert_eq!(ending(&next), Some(Ok(crate::ScanEnd::Cancelled)));
    assert!(!app.scans.is_open());
}

#[test]
fn sign_out_rejects_another_account_before_deleting_anything() {
    let (_desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    assert!(phone.pairing.sign_out(generation + 1).is_err());
    assert!(!phone.keeps_nothing());
    assert!(matches!(phone.pairing.view(), View::Paired { .. }));
}

#[test]
fn sign_out_removes_the_phone_and_wipes_through_pairing() {
    let (desk, phone) = paired();
    let device = *phone.store.load().unwrap().unwrap().device().unwrap();
    let generation = phone.pairing.seen().account.unwrap();
    phone
        .chain
        .set("phone-outbox-v1", b"sealed outgoing words")
        .unwrap();
    phone.pairing.sign_out(generation).unwrap();
    assert!(phone.chain.get("phone-outbox-v1").unwrap().is_none());
    assert_eq!(phone.unpaired(), Some(Ended::SignedOut));
    assert!(phone.keeps_nothing());
    assert!(!desk.server.state().devices.contains_key(&device));
    assert!(!leaving(phone.store.folder()));
}

#[test]
fn sign_out_waits_for_writers_and_retries_the_signed_removal() {
    let (desk, phone) = paired();
    let device = *phone.store.load().unwrap().unwrap().device().unwrap();
    until("following", || phone.follower.followed() == 1);
    phone.follower.blocked.store(true, Ordering::SeqCst);
    phone
        .pairing
        .sign_out(phone.pairing.seen().account.unwrap())
        .unwrap();
    assert_eq!(
        phone.pairing.view(),
        View::Stuck {
            trouble: Trouble::Unwiped
        }
    );
    assert!(!phone.keeps_nothing());
    assert!(desk.server.state().devices.contains_key(&device));
    assert!(signing_out(phone.store.folder()));
    phone.follower.blocked.store(false, Ordering::SeqCst);
    phone.pairing.retry().unwrap();
    assert_eq!(phone.unpaired(), Some(Ended::SignedOut));
    assert!(phone.keeps_nothing());
}

#[test]
fn settings_rename_and_appearance_refuse_a_stale_account() {
    let (_desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    assert!(phone.pairing.settings(generation + 1).is_err());
    assert!(phone
        .pairing
        .rename(generation + 1, "Travel phone")
        .is_err());
    assert!(phone.pairing.appearance(generation + 1).is_err());
    assert!(phone.pairing.hints(generation + 1, None).is_err());
    let settings = phone.pairing.settings(generation).unwrap();
    assert!(settings["devices"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["current"] == true));
    phone.pairing.rename(generation, "Travel phone").unwrap();
    let settings = phone.pairing.settings(generation).unwrap();
    assert!(settings["devices"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["current"] == true && d["name"] == "Travel phone"));
}

#[test]
fn sign_out_offline_wipes_and_explains_the_desktop_removal() {
    let (desk, phone) = paired();
    desk.server.state().unreachable.insert("devices/me".into());
    phone
        .pairing
        .sign_out(phone.pairing.seen().account.unwrap())
        .unwrap();
    assert_eq!(phone.unpaired(), Some(Ended::SignOutOffline));
    assert!(phone.keeps_nothing());
}

#[test]
fn slow_settings_and_rename_leave_the_pairing_view_available() {
    for rename in [false, true] {
        let (desk, phone) = paired();
        let generation = phone.pairing.seen().account.unwrap();
        phone.pairing.settings(generation).unwrap();
        let phone = Arc::new(phone);
        let (entered, waiting) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let released = Mutex::new(released);
        let armed = std::sync::atomic::AtomicBool::new(true);
        desk.server.hook(move |_| {
            if armed.swap(false, Ordering::SeqCst) {
                entered.send(()).unwrap();
                released.lock().unwrap().recv().unwrap();
            }
        });
        let calling = phone.clone();
        let worker = std::thread::spawn(move || {
            if rename {
                calling.pairing.rename(generation, "Travel phone")
            } else {
                calling.pairing.settings(generation).map(|_| ())
            }
        });
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        let viewing = phone.clone();
        let (viewed, view) = std::sync::mpsc::channel();
        let viewer = std::thread::spawn(move || viewed.send(viewing.pairing.view()).unwrap());
        let answer = view.recv_timeout(Duration::from_secs(2));
        // Replacement may proceed while the remote call is still waiting.
        if answer.is_ok() {
            lock(&phone.pairing.shared.state).run += 1;
        }
        release.send(()).unwrap();
        let result = worker.join().unwrap();
        viewer.join().unwrap();
        assert!(matches!(answer, Ok(View::Paired { .. })));
        assert!(result.is_err(), "an old generation must not be used");
        assert_ne!(lock(&phone.pairing.shared.state).name, "Travel phone");
    }
}

#[test]
fn a_hint_shown_on_the_phone_reaches_the_account_and_goes_with_the_pairing() {
    let (desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    assert!(phone.pairing.hints(generation, None).unwrap().is_null());
    let records = crate::sessions::account::AccountRecords {
        changed: Arc::new(|| {}),
        reader: Arc::new(Reader::new(phone.account(&desk).client)),
        gone: Arc::new(|_| {}),
    };
    records.refresh();
    let shown = |id: &str| {
        let change = serde_json::from_value(serde_json::json!({ "shown": id })).unwrap();
        phone.pairing.hints(generation, Some(change)).unwrap()
    };
    let stands = shown("phoneNotifications");
    assert_eq!(
        stands,
        serde_json::json!({ "on": null, "shown": ["phoneNotifications"] })
    );
    let kept = phone.home.path().join(chord_link::account_hints::FILE);
    assert!(kept.exists());
    // The next refresh sends it, and the one after reads it back.
    records.refresh();
    records.refresh();
    assert!(!kept.exists());
    assert_eq!(phone.pairing.hints(generation, None).unwrap(), stands);

    desk.server.state().unreachable.insert("records".into());
    shown("team");
    assert!(kept.exists());
    phone.pairing.sign_out(generation).unwrap();
    phone.unpaired();
    assert!(!kept.exists());
}

#[test]
fn appearance_notifications_follow_record_changes_not_refreshes() {
    let (desk, phone) = paired();
    let changed = Arc::new(AtomicUsize::new(0));
    let heard = changed.clone();
    let records = crate::sessions::account::AccountRecords {
        reader: Arc::new(Reader::new(phone.account(&desk).client)),
        gone: Arc::new(|_| {}),
        changed: Arc::new(move || {
            heard.fetch_add(1, Ordering::SeqCst);
        }),
    };
    records.refresh();
    assert_eq!(changed.load(Ordering::SeqCst), 1);
    records.refresh();
    assert_eq!(changed.load(Ordering::SeqCst), 1);
}

#[test]
fn sign_out_waits_for_an_admitted_account_call_without_blocking_the_view() {
    let (desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    phone.pairing.settings(generation).unwrap();
    let phone = Arc::new(phone);
    let (entered, waiting) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let released = Mutex::new(released);
    let armed = std::sync::atomic::AtomicBool::new(true);
    desk.server.hook(move |_| {
        if armed.swap(false, Ordering::SeqCst) {
            entered.send(()).unwrap();
            released.lock().unwrap().recv().unwrap();
        }
    });
    let reading = phone.clone();
    let reader = std::thread::spawn(move || reading.pairing.settings(generation));
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    let leaving = phone.clone();
    let signer = std::thread::spawn(move || leaving.pairing.sign_out(generation));
    phone.until("sign out starts while the account call waits", |v| {
        *v == View::Cancelling
    });
    let kept = phone.store.load().unwrap().is_some();
    release.send(()).unwrap();
    assert!(reader.join().unwrap().is_err());
    signer.join().unwrap().unwrap();
    assert!(kept, "deletion must wait for the account call");
    assert_eq!(phone.unpaired(), Some(Ended::SignedOut));
    assert!(phone.keeps_nothing());
}

#[test]
fn saving_words_is_independent_of_an_in_flight_conversation_and_key_first_clear() {
    use crate::platform::Platform;
    use crate::{
        gate::Gate,
        outgoing::{FILE, KEY},
    };
    let (_desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    let platform = Arc::new(StandIn::default());
    let gate = Gate::new(platform.clone(), Arc::new(|_| {}));
    gate.start();
    gate.bind_outgoing(generation, *phone.store.load().unwrap().unwrap().id())
        .unwrap();
    platform.answer(Ok(Prompted::Passed));
    gate.unlock();
    let (entered, waiting) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let pairing = &phone.pairing;
        let network = scope.spawn(move || {
            pairing.conversation_operation(generation, |_| {
                entered.send(()).unwrap();
                released.recv().unwrap();
                Ok(())
            })
        });
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        let (saved, observed) = std::sync::mpsc::channel();
        let gate_ref = &gate;
        let writing = scope.spawn(move || {
            saved
                .send(gate_ref.keep_outbox(generation, r#"{"version":1,"boxes":[]}"#))
                .unwrap();
        });
        let result = observed.recv_timeout(Duration::from_secs(30));
        release.send(()).unwrap();
        network.join().unwrap().unwrap();
        writing.join().unwrap();
        result.unwrap().unwrap();
    });
    assert!(platform.no_backup_folder().unwrap().join(FILE).exists());
    gate.clear_outgoing().unwrap();
    assert!(platform.keychain().unwrap().get(KEY).unwrap().is_none());
    assert!(!platform.no_backup_folder().unwrap().join(FILE).exists());
    assert!(gate
        .keep_outbox(generation, r#"{"version":1,"boxes":[]}"#)
        .is_err());
}

#[test]
fn sign_out_revokes_outgoing_files_while_an_admitted_conversation_still_waits() {
    use crate::{
        gate::Gate,
        outgoing::{FILE, KEY},
        platform::Platform,
    };
    let (_desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    let platform = Arc::new(StandIn::default());
    let gate = Gate::new(platform.clone(), Arc::new(|_| {}));
    gate.start();
    gate.bind_outgoing(generation, *phone.store.load().unwrap().unwrap().id())
        .unwrap();
    platform.answer(Ok(Prompted::Passed));
    gate.unlock();
    *phone.follower.outgoing_gate.lock().unwrap() = Some(gate.clone());
    let phone = Arc::new(phone);
    let (entered, waiting) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let reading = phone.clone();
    let network = std::thread::spawn(move || {
        reading.pairing.conversation_operation(generation, |_| {
            entered.send(()).unwrap();
            released.recv().unwrap();
            Ok(())
        })
    });
    waiting.recv_timeout(Duration::from_secs(30)).unwrap();
    gate.keep_outbox(generation, r#"{"version":1,"boxes":[]}"#)
        .unwrap();
    let leaving = phone.clone();
    let signer = std::thread::spawn(move || leaving.pairing.sign_out(generation));
    until(
        "outgoing files cleared before the network call ends",
        || !platform.no_backup_folder().unwrap().join(FILE).exists(),
    );
    let files_gone = !platform.no_backup_folder().unwrap().join(FILE).exists();
    let key_gone = platform.keychain().unwrap().get(KEY).unwrap().is_none();
    let rejected = gate
        .keep_outbox(generation, r#"{"version":1,"boxes":[]}"#)
        .is_err();
    release.send(()).unwrap();
    assert!(network.join().unwrap().is_err());
    signer.join().unwrap().unwrap();
    assert!(files_gone && key_gone && rejected);
    assert!(phone.keeps_nothing());
}

#[test]
fn a_paired_view_is_published_only_after_its_outgoing_account_is_prepared() {
    let (_desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    let account = *phone.store.load().unwrap().unwrap().id();
    assert!(phone
        .follower
        .prepared
        .lock()
        .unwrap()
        .contains(&(generation, account)));
}

#[path = "mail_tests.rs"]
mod mail;

#[test]
fn wrong_digits_return_the_phone_to_welcome_without_an_account() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut pairing = desk.open();
    phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap();
    desk.request(&mut pairing);
    let wrong = if phone.digits() == "123 456" {
        "654321"
    } else {
        "123456"
    };
    assert_eq!(
        pairing.add(&desk.world.client, wrong),
        Err(Error::WrongDigits)
    );
    assert_eq!(phone.unpaired(), Some(Ended::Cancelled));
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
    assert_eq!(desk.phone_device(), None);
}

#[test]
fn a_scan_after_an_abandoned_typed_code_needs_no_confirmation() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let mut first = desk.open();
    phone.pairing.enter(&typed(&first), Source::Typed).unwrap();
    desk.request(&mut first);
    phone.digits();
    assert!(phone.store.phone_confirmation().unwrap());
    phone.pairing.cancel().unwrap();
    assert_eq!(phone.unpaired(), None);
    first.cancel(&desk.world.client).unwrap();

    let mut scan = desk.open();
    phone
        .pairing
        .enter(&link_of(&scan), Source::Scanned)
        .unwrap();
    assert!(!phone.store.phone_confirmation().unwrap());
    desk.request(&mut scan);
    desk.add(&mut scan, &phone.digits());
    phone.paired();
    assert!(!phone.told().contains(&View::Confirm));
}

#[test]
fn an_unreadable_confirmation_marker_blocks_account_use_until_retry() {
    let (desk, phone) = added(|_, _, phone| {
        phone.chain.refuse_item(
            "phone-confirmation",
            Some(KeychainError::Locked("locked".into())),
        );
    });
    phone.until("waiting for the keychain", |view| {
        matches!(
            view,
            View::Stuck {
                trouble: Trouble::Unreadable
            }
        )
    });
    assert!(phone.pairing.seen().account.is_none());
    assert!(phone.follower.prepared.lock().unwrap().is_empty());
    assert!(phone.store.phone_background_blocked());
    phone.chain.refuse_item("phone-confirmation", None);
    phone.pairing.retry().unwrap();
    assert_eq!(phone.pairing.view(), View::Confirm);
    assert_eq!(phone.follower.followed(), 0);
    phone.confirm(true);
    phone.paired();
    assert!(desk.phone_device().is_some());
}

#[test]
fn a_typed_pairing_stops_when_the_confirmation_marker_cannot_be_saved() {
    let desk = Desk::new();
    let phone = Phone::new(&desk);
    let pairing = desk.open();
    phone.chain.stop_after(Some(0));
    let failure = phone
        .pairing
        .enter(&typed(&pairing), Source::Typed)
        .unwrap_err();
    assert!(failure.message.contains("Could not save the pairing"));
    assert_eq!(phone.pairing.view(), View::Unpaired { ended: None });
    assert!(phone.keeps_nothing());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn yes_cannot_open_an_account_when_the_marker_cannot_be_cleared() {
    let (_desk, phone) = added(|_, _, _| {});
    phone.until("confirmation", |view| *view == View::Confirm);
    phone.chain.stop_after(Some(0));
    assert!(phone
        .pairing
        .confirm(phone.pairing.seen().number, true)
        .is_err());
    assert_eq!(phone.pairing.view(), View::Confirm);
    assert!(phone.store.phone_confirmation().unwrap());
    assert_eq!(phone.follower.followed(), 0);
    phone.chain.stop_after(None);
    phone.confirm(true);
    phone.paired();
}

#[test]
fn no_offline_wipes_the_phone_and_reports_the_remaining_registration() {
    let (desk, phone) = added(|_, _, _| {});
    phone.until("confirmation", |view| *view == View::Confirm);
    desk.server.state().unreachable.insert("devices/me".into());
    phone.confirm(false);
    assert_eq!(phone.unpaired(), Some(Ended::SignOutOffline));
    assert!(phone.keeps_nothing());
    assert!(desk.phone_device().is_some());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn cancel_after_a_lost_finish_reports_the_remaining_registration() {
    let (desk, phone) = added(|desk, pairing, _| {
        let path = format!("phone-pairings/{}/finish", pairing.pairing());
        let mut state = desk.server.state();
        state.lose.insert(path);
        state.unreachable.insert("device-tickets".into());
    });
    phone.until("waiting for the account", |view| {
        matches!(view, View::Finishing { trouble: true })
    });
    phone.pairing.cancel().unwrap();
    assert_eq!(phone.unpaired(), Some(Ended::SignOutOffline));
    assert!(phone.keeps_nothing());
    assert!(desk.phone_device().is_some());
    assert_eq!(phone.follower.followed(), 0);
}

#[test]
fn file_reads_share_account_access_and_exclude_wiping() {
    let (_desk, phone) = paired();
    let generation = phone.pairing.seen().account.unwrap();
    phone
        .pairing
        .media_operation(generation, || {
            let account = phone.pairing.account_of(generation)?;
            assert!(account.media.try_read().is_some());
            assert!(account.media.try_write().is_none());
            assert!(account.calls.try_lock().is_some());
            Ok(())
        })
        .unwrap();
}
