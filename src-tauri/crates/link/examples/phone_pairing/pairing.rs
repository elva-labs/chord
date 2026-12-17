//! The sign-in and the run.

use std::error::Error;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chord_link::account_api::{self, Api, CHORD_VERSION};
use chord_link::account_crypto::phone_pairing::PhoneSelf;
use chord_link::account_crypto::wire::{Id, Platform};
use chord_link::account_devices::{self, Machine};
use chord_link::account_join;
use chord_link::account_keys::{self, Keys, ThisDevice};
use chord_link::account_phone::desktop::{self, DesktopPairing, Status as DesktopStatus};
use chord_link::account_phone::phone::{self, Joining, Paired, Status as PhoneStatus};
use chord_link::account_phone::Error as PairingError;
use chord_link::account_signin::device::{Clock, SystemClock};
use chord_link::account_signin::http::{Failure, Http, Request, Response, Ureq};
use chord_link::account_signin::{
    self, configured_issuer, Cancel, Client, SignInOptions, DEFAULT_ISSUER,
};
use chord_link::account_store::keychain::{FileKeychain, MemoryKeychain};
use chord_link::account_store::AccountStore;
use chord_link::scratch::Scratch;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

pub const DESKTOP: &str = "Pairing test desktop";
const PHONE: &str = "Pairing test phone";

const ME: PhoneSelf<'static> = PhoneSelf {
    platform: Platform::Android,
    chord_version: CHORD_VERSION,
    name: PHONE,
};

/// How often each side polls, and the longest it waits for the other.
const EVERY: Duration = Duration::from_secs(2);
const PATIENCE: Duration = Duration::from_secs(60);

/// How far off a phone's wrong clock is, in seconds.
const HOUR: i64 = 3_600;

macro_rules! check {
    ($holds:expr, $($why:tt)+) => {
        if !$holds {
            return Err(format!($($why)+).into());
        }
    };
}

pub fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let issuer = configured_issuer();
    if issuer == DEFAULT_ISSUER {
        return Err("CHORD_ACCOUNT_ISSUER must name a service other than production".into());
    }
    match arguments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["sign-in", folder] => sign_in(&issuer, Path::new(folder), false),
        ["sign-in", folder, "--reset"] => sign_in(&issuer, Path::new(folder), true),
        ["run", folder] => run(&issuer, Path::new(folder)),
        ["offer", folder] => {
            crate::offer::offer(&*desktop_client(issuer.as_str(), Path::new(folder))?)
        }
        _ => Err(
            "usage: phone_pairing (sign-in <folder> [--reset] | run <folder> | offer <folder>)"
                .into(),
        ),
    }
}

fn desktop_client(issuer: &str, folder: &Path) -> Result<Arc<Client>> {
    let store = AccountStore::new(FileKeychain::new(folder)?, folder);
    Ok(Arc::new(Client::new(issuer, Ureq::new(), store)?))
}

fn sign_in(issuer: &str, folder: &Path, reset: bool) -> Result<()> {
    let client = desktop_client(issuer, folder)?;
    let signed_in = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
        println!("Open this link and sign in with GitHub:\n\n  {link}\n");
    })?;
    let api = Api::of_sign_in(client.clone(), Ureq::new())?;
    let platform = account_keys::this_platform();
    let this = ThisDevice {
        id: signed_in.device,
        name: DESKTOP,
        platform,
    };
    let keys = match account_keys::set_up(&api, client.store(), &signed_in.account, &this)? {
        Keys::NotHeld(_) if reset => account_keys::reset(&api, &client, &this)?,
        Keys::NotHeld(keys) => {
            println!("The account has keys. Its account key, or sign in again with --reset:");
            let mut typed = zeroize::Zeroizing::new(String::new());
            std::io::stdin().read_line(&mut typed)?;
            account_join::join_with_key(&client, typed.trim(), &keys, DESKTOP, platform)?;
            Keys::Held
        }
        keys => keys,
    };
    account_devices::register_again(&client, &keys, DESKTOP, platform)?;
    println!(
        "Signed in to account {} as device {}.",
        signed_in.account, signed_in.device
    );
    Ok(())
}

/// The desktop, signed in, and the service it talks to.
struct Desk {
    issuer: String,
    client: Arc<Client>,
}

impl Desk {
    fn open(&self) -> Result<DesktopPairing> {
        Ok(desktop::open(&self.client, DESKTOP)?)
    }

    fn listed(&self, device: &Id) -> Result<Option<Machine>> {
        let machines = account_devices::list(&self.client)?;
        Ok(machines.devices.into_iter().find(|m| m.id == *device))
    }

    /// Polls until `seen` takes what the desktop shows.
    fn until<T>(
        &self,
        pairing: &mut DesktopPairing,
        what: &str,
        seen: impl Fn(&DesktopStatus) -> Option<T>,
    ) -> Result<T> {
        waiting(what, || Ok(seen(&pairing.poll(&self.client)?)))
    }

    /// The digits the desktop shows once the phone has joined.
    fn digits(&self, pairing: &mut DesktopPairing) -> Result<String> {
        self.until(pairing, "the phone's request", |status| match status {
            DesktopStatus::Request {
                digits,
                name,
                platform,
                ..
            } if name == ME.name && *platform == ME.platform => Some(digits.clone()),
            _ => None,
        })
    }
}

/// A phone with no account: its keychain and what it calls the service with.
struct Phone {
    _home: Scratch,
    store: AccountStore,
    http: Arc<Losing>,
    api: Api,
}

impl Phone {
    fn new(issuer: &str) -> Result<Self> {
        let home = Scratch::new("phone-pairing");
        let store = AccountStore::new(MemoryKeychain::default(), home.path());
        let http = Arc::new(Losing::default());
        let api = Api::without_sign_in(issuer, http.clone())?;
        Ok(Phone {
            _home: home,
            store,
            http,
            api,
        })
    }

    /// Reads what was scanned or typed, looks it up and joins.
    fn join(&self, text: &str) -> Result<Joining> {
        let entered = phone::read_code(text, self.api.base())?;
        let mut joining = phone::look_up(&self.api, &self.store, entered, &ME)?;
        joining.join(&self.api)?;
        Ok(joining)
    }

    /// The digits the phone shows once the desktop has revealed.
    fn digits(&self, joining: &mut Joining) -> Result<String> {
        waiting("the desktop's reveal", || {
            match joining.poll(&self.api, &self.store)? {
                PhoneStatus::Compare { digits, desktop } => {
                    check!(
                        desktop == DESKTOP,
                        "the phone shows the desktop as {desktop}"
                    );
                    Ok(Some(digits))
                }
                _ => Ok(None),
            }
        })
    }

    fn finish(&self, joining: &mut Joining) -> Result<Paired> {
        waiting("the desktop's answer", || {
            match joining.poll(&self.api, &self.store)? {
                PhoneStatus::Paired(paired) => Ok(Some(paired)),
                _ => Ok(None),
            }
        })
    }

    /// The phone's own client, which gets its tokens by device ticket, on a
    /// clock `ahead` seconds from this machine's.
    fn client(&self, issuer: &str, ahead: i64) -> Result<Arc<Client>> {
        Ok(Arc::new(Client::phone(
            issuer,
            self.http.clone(),
            self.store.clone(),
            OffClock(ahead),
        )?))
    }
}

/// A clock this many seconds ahead of the system's, or behind it.
struct OffClock(i64);

impl Clock for OffClock {
    fn now(&self) -> u64 {
        SystemClock.now().saturating_add_signed(self.0)
    }

    fn wait(&self, duration: Duration, cancel: &Cancel) {
        SystemClock.wait(duration, cancel);
    }
}

/// The network, which drops the answer to the next finish when asked to.
#[derive(Default)]
struct Losing {
    http: Ureq,
    next_finish: AtomicBool,
}

impl Http for Losing {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let response = self.http.send(request)?;
        if request.url.ends_with("/finish") && self.next_finish.swap(false, Ordering::SeqCst) {
            return Err(Failure("the answer was lost".into()));
        }
        Ok(response)
    }
}

fn waiting<T>(what: &str, mut poll: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let until = Instant::now() + PATIENCE;
    loop {
        if let Some(seen) = poll()? {
            return Ok(seen);
        }
        check!(Instant::now() < until, "waited too long for {what}");
        std::thread::sleep(EVERY);
    }
}

fn run(issuer: &str, folder: &Path) -> Result<()> {
    let desk = Desk {
        issuer: issuer.to_string(),
        client: desktop_client(issuer, folder)?,
    };
    remove_left_over(&desk)?;
    let outcome = scanned(&desk)
        .and_then(|()| typed_with_a_lost_finish(&desk))
        .and_then(|()| cancelled(&desk));
    // A run that failed leaves no phone in the account either.
    let cleaned = remove_left_over(&desk);
    outcome?;
    cleaned?;
    println!("All of it passed on {issuer}");
    Ok(())
}

/// Removes the phones an earlier run left when it was cut short.
fn remove_left_over(desk: &Desk) -> Result<()> {
    for machine in account_devices::list(&desk.client)?.devices {
        if machine
            .label
            .as_ref()
            .is_ok_and(|label| label.as_str() == PHONE)
        {
            account_devices::remove(&desk.client, &machine.id)?;
            println!("Removed {}, left by a run that failed", machine.id);
        }
    }
    Ok(())
}

/// The whole of it by QR code: the pairing, the phone's tokens on a clock
/// that is right and one that is ahead, and the phone's removal.
fn scanned(desk: &Desk) -> Result<()> {
    println!("Pairing by scan");
    let phone = Phone::new(&desk.issuer)?;
    let mut pairing = desk.open()?;
    let DesktopStatus::Open { link, code, .. } = pairing.status() else {
        return Err("the desktop shows no code".into());
    };
    let mut joining = phone.join(&link)?;
    let shown = desk.digits(&mut pairing)?;
    let compared = phone.digits(&mut joining)?;
    check!(
        shown == compared,
        "the desktop shows {shown} and the phone {compared}"
    );
    println!("  both show {shown}");

    let late = Phone::new(&desk.issuer)?;
    let entered = phone::read_code(&code, late.api.base())?;
    match phone::look_up(&late.api, &late.store, entered, &ME) {
        Err(refusal) if refusal.error == PairingError::AlreadyJoined => {}
        other => return Err(format!("a second phone got {other:?}").into()),
    }
    println!("  a second phone is refused the code");

    pairing.add(&desk.client)?;
    let paired = phone.finish(&mut joining)?;
    desk.until(&mut pairing, "the phone to arrive", |status| {
        matches!(status, DesktopStatus::Added { phone } if *phone == paired.device).then_some(())
    })?;
    println!("  the phone finished as device {}", paired.device);

    let machine = desk
        .listed(&paired.device)?
        .ok_or("the account does not list the phone")?;
    check!(
        machine.platform == ME.platform,
        "listed as {:?}",
        machine.platform
    );
    check!(
        machine.label.as_ref().is_ok_and(|label| **label == *PHONE),
        "the desktop cannot read the phone's name"
    );
    check!(
        machine.added_by == Some(desk.client.device()?),
        "listed as added by {:?}",
        machine.added_by
    );
    println!("  the account lists it as a phone this desktop added");

    let client = phone.client(&desk.issuer, 0)?;
    let first = client.access_token()?;
    let api = Api::of_sign_in(client.clone(), phone.http.clone())?;
    check!(
        api.devices()?.devices.iter().any(|d| d.id == paired.device),
        "the phone does not see itself in the account"
    );
    println!("  the phone's token by device ticket opens the account");
    let fast = phone.client(&desk.issuer, HOUR)?;
    let token = fast.renew_access_token(&first)?;
    check!(*token != *first, "the same token came again");
    println!("  it gets one with its clock an hour ahead");

    account_devices::remove(&desk.client, &paired.device)?;
    check!(
        desk.listed(&paired.device)?.is_none(),
        "the account still lists the removed phone"
    );
    match client.renew_access_token(&token) {
        Err(account_signin::Error::SignedOut) => {}
        other => return Err(format!("a removed phone got {:?}", other.map(drop)).into()),
    }
    check!(
        client.refused() == Some(account_api::Error::DeviceRemoved),
        "the removed phone was refused for {:?}",
        client.refused()
    );
    println!("  the removed phone is refused a token");
    Ok(())
}

/// A pairing by the typed code whose finish lost its answer, so a device
/// ticket tells the phone that it is a device. Its clock is behind.
fn typed_with_a_lost_finish(desk: &Desk) -> Result<()> {
    println!("Pairing by typing, with the answer to the finish lost");
    let phone = Phone::new(&desk.issuer)?;
    let mut pairing = desk.open()?;
    let DesktopStatus::Open { code, .. } = pairing.status() else {
        return Err("the desktop shows no code".into());
    };
    let mut joining = phone.join(&code.to_lowercase())?;
    let shown = desk.digits(&mut pairing)?;
    check!(shown == phone.digits(&mut joining)?, "the digits differ");
    pairing.add(&desk.client)?;

    phone.http.next_finish.store(true, Ordering::SeqCst);
    match phone.finish(&mut joining) {
        Err(error)
            if matches!(
                error.downcast_ref(),
                Some(PairingError::Api(account_api::Error::Unreachable(_)))
            ) => {}
        other => return Err(format!("the lost answer came to {other:?}").into()),
    }
    match phone::resume(&phone.api, &phone.store) {
        Err(PairingError::FinishUnsettled) => {}
        other => return Err(format!("finishing again came to {other:?}").into()),
    }
    // The first time this phone signs with, so nothing but the service's
    // answer corrects its clock.
    let client = phone.client(&desk.issuer, -HOUR)?;
    check!(
        phone::settle_by_ticket(&phone.store, &client, joining.pairing())?,
        "the phone was told it is no device"
    );
    let device = client.device()?;
    check!(
        desk.listed(&device)?.is_some(),
        "the account does not list the phone"
    );
    println!("  a device ticket settled it, with the clock an hour behind: device {device}");
    account_devices::remove(&desk.client, &device)?;
    Ok(())
}

/// Not me, once the digits are shown.
fn cancelled(desk: &Desk) -> Result<()> {
    println!("Not me");
    let phone = Phone::new(&desk.issuer)?;
    let mut pairing = desk.open()?;
    let DesktopStatus::Open { link, .. } = pairing.status() else {
        return Err("the desktop shows no code".into());
    };
    let mut joining = phone.join(&link)?;
    desk.digits(&mut pairing)?;
    phone.digits(&mut joining)?;
    pairing.not_me(&desk.client)?;
    match joining.poll(&phone.api, &phone.store) {
        Err(PairingError::Cancelled) => {}
        other => return Err(format!("the phone was told {other:?}").into()),
    }
    println!("  the phone is told the pairing was cancelled");
    Ok(())
}
