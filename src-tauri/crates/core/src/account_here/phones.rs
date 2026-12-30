//! Adding a phone to the account from this machine.
//!
//! One phone is added at a time. The pairing is held in memory, so it goes
//! on while the settings are closed and ends with the app. The overview
//! carries what to show of it as [`PhoneView`]: the code with its QR code,
//! the phone that asks with the digits to compare, and how it ended until
//! that is dismissed.
//!
//! The pairing is read every [`PHONE_EVERY_MS`] from the watcher, on a
//! thread of its own. Every call that reaches the account holds the
//! pairing's own lock and never the slot's, so a read, Add and Not me
//! follow one another, and each lays what it learned only while the view is
//! still of the same pairing. A read whose turn comes after the pairing
//! ended reads nothing, so how it ended stays.
//!
//! The account's times are moved to this machine's clock by the difference
//! between them when the pairing was opened.

use std::fmt;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use qrcode::{Color, EcLevel, QrCode};
use serde::Serialize;

use super::setup::Code;
use super::{platform_name, AccountHere, Inner, Overview};
use crate::account_api::Error as Api;
use crate::account_crypto::wire::Platform;
use crate::account_phone::desktop::{self, DesktopPairing, Status};
use crate::account_phone::Error;

/// How often the pairing with a phone is read, in milliseconds.
pub const PHONE_EVERY_MS: u64 = 2_000;

/// The longest a sign-out or the app's end waits for the account to hear
/// that the code is cancelled. An account that does not answer lets the code
/// run out by itself.
pub(super) const PHONE_CANCEL_WAIT: Duration = Duration::from_secs(2);

/// What a call with a pairing that is no longer shown is told.
const NOT_ASKING: &str = "that phone no longer asks to join";

type Pairing = Arc<Mutex<DesktopPairing>>;

/// The phone this machine adds.
#[derive(Default)]
pub(super) struct Adding {
    view: Option<PhoneView>,
    /// The pairing of `view`, until it ends.
    pairing: Option<Pairing>,
    /// An answer was made for the phone and may have reached it.
    answered: bool,
    /// This machine's clock less the account's, in seconds.
    ahead: i64,
    polled_at: Option<u64>,
    /// A read is under way.
    busy: bool,
    /// A pairing is being opened.
    opening: bool,
}

/// Where adding a phone stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PhoneStatus {
    /// The code is shown and no phone has used it.
    Open,
    /// A phone used the code and waits for an answer.
    Request,
    /// Add was pressed, and the phone has yet to finish.
    Adding,
    /// The phone is in the account.
    Added,
    /// The code ran out with no phone.
    Expired,
    /// The phone's request ended before it was added.
    Gone,
    /// The phone did not finish after Add.
    Unfinished,
    /// "Not me" was said.
    NotMe,
    /// It stopped, for the reason in `error`.
    Failed,
    /// The account's service does not take phones.
    Unsupported,
}

impl PhoneStatus {
    /// Whether the pairing goes on.
    fn live(self) -> bool {
        matches!(
            self,
            PhoneStatus::Open | PhoneStatus::Request | PhoneStatus::Adding
        )
    }
}

/// A QR code as the window draws it: `path` is an SVG path of its dark
/// modules in a square of `size` units, with no quiet zone around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Qr {
    pub size: usize,
    pub path: Code,
}

/// The phone being added, as the window shows it. Its `Debug` leaves out
/// the code and the digits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneView {
    pub status: PhoneStatus,
    /// What Add, Not me and Hide name.
    pub pairing: String,
    /// The code to type, as two groups of four, while it is open.
    pub code: Option<Code>,
    pub qr: Option<Qr>,
    /// When the code or the request runs out, in seconds since the Unix
    /// epoch by this machine's clock.
    pub expires: u64,
    /// The phone that asks, once one does.
    pub name: Option<String>,
    pub platform: Option<String>,
    pub version: Option<String>,
    /// The digits the phone shows too, as two groups of three.
    pub digits: Option<Code>,
    /// When its request was first seen, in seconds.
    pub asked: Option<u64>,
    /// Its id in the account, once it is added.
    pub device: Option<String>,
    /// The phone may hold the account key and is not in the account: a new
    /// account key is suggested.
    pub suggest_new_key: bool,
    pub error: Option<String>,
}

impl PhoneView {
    fn new(status: PhoneStatus, pairing: String) -> Self {
        PhoneView {
            status,
            pairing,
            code: None,
            qr: None,
            expires: 0,
            name: None,
            platform: None,
            version: None,
            digits: None,
            asked: None,
            device: None,
            suggest_new_key: false,
            error: None,
        }
    }

    /// Ends it, forgetting the code and the digits.
    fn end(&mut self, status: PhoneStatus) {
        self.status = status;
        self.code = None;
        self.qr = None;
        self.digits = None;
    }
}

/// Whether devices on `platform` are phones.
pub(super) fn is_phone(platform: Platform) -> bool {
    matches!(platform, Platform::Android | Platform::Ios)
}

/// The QR code of `link`, at the level that reads with 15 % of it lost, or
/// none where it is too long for one.
pub fn qr(link: &str) -> Option<Qr> {
    let code = QrCode::with_error_correction_level(link, EcLevel::M).ok()?;
    let size = code.width();
    let colors = code.to_colors();
    let mut path = String::new();
    for (y, row) in colors.chunks(size).enumerate() {
        let mut x = 0;
        while x < size {
            if row[x] == Color::Light {
                x += 1;
                continue;
            }
            let run = row[x..].iter().take_while(|c| **c == Color::Dark).count();
            let _ = fmt::Write::write_fmt(&mut path, format_args!("M{x} {y}h{run}v1h-{run}z"));
            x += run;
        }
    }
    Some(Qr {
        size,
        path: Code(path),
    })
}

/// Whether a later call may get past `error`.
fn passing(error: &Error) -> bool {
    matches!(
        error,
        Error::Api(
            Api::Unreachable(_) | Api::Server(_) | Api::RateLimited { .. } | Api::SessionChanged
        ) | Error::Store(_)
    )
}

/// Why it stopped, in words for the user.
fn worded(error: &Error) -> String {
    match error {
        Error::DeviceLimit => {
            "the account has as many machines and phones as it may; remove one first".into()
        }
        error => error.to_string(),
    }
}

fn locked(pairing: &Pairing) -> std::sync::MutexGuard<'_, DesktopPairing> {
    pairing
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl AccountHere {
    /// Shows a code for a phone to join with. While one is shown, or a
    /// phone asks or is being added, that one goes on.
    pub fn phone_start(&self) -> Result<Overview, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let wiring = inner.wiring()?;
        let generation = {
            let mut slot = inner.slot();
            let live = slot
                .phone
                .view
                .as_ref()
                .is_some_and(|view| view.status.live());
            if live || slot.phone.opening {
                drop(slot);
                return Ok(inner.overview());
            }
            slot.phone.opening = true;
            slot.generation
        };
        let opened = desktop::open(&wiring.client, &inner.machine_name());
        let now = inner.time.now();
        let mut slot = inner.slot();
        if slot.generation != generation || !slot.phone.opening {
            // The account was left or reset meanwhile.
            drop(slot);
            if let Ok(mut pairing) = opened {
                let _ = pairing.cancel(&wiring.client);
            }
            return Ok(inner.overview());
        }
        slot.phone.opening = false;
        match opened {
            Ok(pairing) => {
                let ahead = (now / 1_000) as i64 - pairing.created() as i64;
                let mut view = PhoneView::new(PhoneStatus::Open, pairing.pairing().to_string());
                show(&mut view, pairing.status(), ahead, now);
                slot.phone = Adding {
                    view: Some(view),
                    pairing: Some(Arc::new(Mutex::new(pairing))),
                    answered: false,
                    ahead,
                    polled_at: Some(now),
                    // A read of the pairing before this one may be ending.
                    busy: slot.phone.busy,
                    opening: false,
                };
            }
            Err(Error::Api(Api::NotFound)) => {
                slot.phone.view = Some(PhoneView::new(PhoneStatus::Unsupported, String::new()));
            }
            Err(Error::Api(Api::RateLimited { .. })) => {
                return Err("too many codes were made in an hour; try again later".into());
            }
            Err(error) => return Err(worded(&error)),
        }
        drop(slot);
        inner.poke();
        Ok(inner.overview())
    }

    /// Hides the pairing: ends one nobody pressed Add on, and forgets how
    /// one ended. Refused once Add was pressed, where
    /// [`phone_not_me`](Self::phone_not_me) ends it.
    pub fn phone_cancel(&self, pairing: &str) -> Result<Overview, String> {
        let inner = &self.inner;
        let cancelled = {
            let mut slot = inner.slot();
            match slot.phone.view.as_ref() {
                Some(view) if view.pairing != pairing => None,
                Some(view) if view.status == PhoneStatus::Adding => {
                    return Err("the phone is being added".into());
                }
                _ => {
                    slot.phone.view = None;
                    slot.phone.pairing.take()
                }
            }
        };
        if let Some(cancelled) = cancelled {
            inner.cancel_apart(cancelled);
        }
        inner.poke();
        Ok(inner.overview())
    }

    /// Whether the phone of `pairing` waits to be added, for the app to ask
    /// before it asks the user who they are.
    pub fn phone_asks(&self, pairing: &str) -> Result<(), String> {
        let slot = self.inner.slot();
        slot.phone
            .view
            .as_ref()
            .filter(|view| view.pairing == pairing && view.status == PhoneStatus::Request)
            .map(drop)
            .ok_or_else(|| NOT_ASKING.to_string())
    }

    /// Adds the phone of `pairing`, once the user compared the digits and
    /// the operating system asked who is there.
    pub fn phone_add(&self, pairing: &str) -> Result<Overview, String> {
        let inner = &self.inner;
        inner.ask_keychain_again();
        let wiring = inner.wiring()?;
        let held = {
            let mut slot = inner.slot();
            let held = slot.phone.pairing.clone();
            let view = slot
                .phone
                .view
                .as_mut()
                .filter(|view| view.pairing == pairing && view.status == PhoneStatus::Request)
                .ok_or(NOT_ASKING)?;
            let held = held.ok_or(NOT_ASKING)?;
            view.status = PhoneStatus::Adding;
            held
        };
        inner.poke();
        let mut desktop = locked(&held);
        if inner
            .phone_view()
            .is_none_or(|view| view.pairing != pairing || view.status != PhoneStatus::Adding)
        {
            // It ended, or "Not me" was said, before the answer was made.
            return Ok(inner.overview());
        }
        let added = desktop.add(&wiring.client);
        if matches!(desktop.status(), Status::Adding { .. }) {
            inner.slot().phone.answered = true;
        }
        let answer = match added {
            // Nothing was handed over when the first answer was refused.
            Ok(Status::Expired | Status::Cancelled) => {
                inner.end_phone(pairing, PhoneStatus::Gone, false, None);
                Ok(())
            }
            Ok(status) => {
                inner.lay_phone(pairing, status);
                Ok(())
            }
            Err(error) => match desktop.status() {
                // The answer is made, and reading the pairing sends it again.
                Status::Adding { .. } if passing(&error) => Ok(()),
                Status::Adding { .. } => {
                    let _ = desktop.not_me(&wiring.client);
                    inner.end_phone(pairing, PhoneStatus::Failed, false, Some(worded(&error)));
                    Ok(())
                }
                status @ Status::Request { .. } => {
                    inner.ask_phone_again(pairing, status);
                    Err(worded(&error))
                }
                _ => {
                    inner.end_phone(pairing, PhoneStatus::Failed, false, Some(worded(&error)));
                    Ok(())
                }
            },
        };
        drop(desktop);
        inner.poke();
        answer.map(|()| inner.overview())
    }

    /// "Not me" to the phone of `pairing`. After Add the phone may hold the
    /// account key: it is removed if it finished, and the call fails with
    /// nothing changed when the account is not reached.
    pub fn phone_not_me(&self, pairing: &str) -> Result<Overview, String> {
        let inner = &self.inner;
        let wiring = inner.wiring()?;
        let held = {
            let slot = inner.slot();
            slot.phone
                .view
                .as_ref()
                .filter(|view| {
                    view.pairing == pairing
                        && matches!(view.status, PhoneStatus::Request | PhoneStatus::Adding)
                })
                .and(slot.phone.pairing.clone())
                .ok_or(NOT_ASKING)?
        };
        let mut desktop = locked(&held);
        let before = matches!(desktop.status(), Status::Request { .. });
        let suggest = match desktop.not_me(&wiring.client) {
            Ok(said) => said.suggest_new_key,
            // Nothing was handed over, and nothing is once it is forgotten.
            Err(_) if before => false,
            Err(error) => return Err(worded(&error)),
        };
        inner.end_phone(pairing, PhoneStatus::NotMe, suggest, None);
        drop(desktop);
        inner.poke();
        Ok(inner.overview())
    }
}

/// Lays `status` of a pairing that goes on, or whose phone was added, over
/// `view`.
fn show(view: &mut PhoneView, status: Status, ahead: i64, now: u64) {
    let here = |at: u64| at.saturating_add_signed(ahead);
    match status {
        Status::Open {
            code,
            link,
            expires,
        } => {
            view.status = PhoneStatus::Open;
            view.expires = here(expires);
            if view.qr.is_none() {
                view.qr = qr(&link);
                view.code = Some(Code(code));
            }
        }
        Status::Request {
            name,
            platform,
            chord_version,
            digits,
            expires,
        } => {
            view.end(PhoneStatus::Request);
            view.expires = here(expires);
            view.name = Some(name);
            view.platform = Some(platform_name(platform));
            view.version = Some(chord_version);
            view.digits = Some(Code(digits));
            view.asked.get_or_insert(now / 1_000);
        }
        Status::Adding { .. } => view.status = PhoneStatus::Adding,
        Status::Added { phone } => {
            view.end(PhoneStatus::Added);
            view.device = Some(phone.to_string());
        }
        Status::Expired | Status::Cancelled => {}
    }
}

impl Inner {
    pub(super) fn phone_view(&self) -> Option<PhoneView> {
        self.slot().phone.view.clone()
    }

    /// Cancels `pairing` at the account on a thread of its own, and answers
    /// what hears when that ended. The code runs out by itself when the
    /// account is not reached.
    fn cancel_apart(&self, pairing: Pairing) -> Receiver<()> {
        let (ended, hears) = mpsc::channel();
        if let Ok(wiring) = self.wiring() {
            let client = wiring.client.clone();
            let _ = thread::Builder::new()
                .name("account-phone-cancel".into())
                .spawn(move || {
                    let _ = locked(&pairing).cancel(&client);
                    let _ = ended.send(());
                });
        }
        hears
    }

    /// Takes back the code, or the request of a phone nobody pressed Add
    /// on, while this machine can still say so to the account. Waits up to
    /// `within` for the account to hear it. A phone being added is left as
    /// it is.
    pub(super) fn leave_phone(&self, within: Duration) {
        let pairing = {
            let mut slot = self.slot();
            let phone = &mut slot.phone;
            match phone.view.as_ref() {
                Some(view) if view.status.live() && view.status != PhoneStatus::Adding => {
                    phone.view = None;
                    phone.pairing.take()
                }
                _ => None,
            }
        };
        if let Some(pairing) = pairing {
            let _ = self.cancel_apart(pairing).recv_timeout(within);
        }
    }

    /// Lays `status` over the view of `pairing`. One read before Add was
    /// pressed does not take it back, and how a pairing ended follows from
    /// how far it was.
    fn lay_phone(&self, pairing: &str, status: Status) {
        let now = self.time.now();
        let added = matches!(status, Status::Added { .. });
        {
            let mut slot = self.slot();
            let phone = &mut slot.phone;
            let Some(view) = phone.view.as_mut().filter(|view| view.pairing == pairing) else {
                return;
            };
            match (&status, view.status) {
                (Status::Request { .. }, PhoneStatus::Adding) => return,
                (Status::Expired | Status::Cancelled, before) => {
                    view.end(match before {
                        PhoneStatus::Open => PhoneStatus::Expired,
                        PhoneStatus::Adding if phone.answered => PhoneStatus::Unfinished,
                        _ => PhoneStatus::Gone,
                    });
                    view.suggest_new_key = view.status == PhoneStatus::Unfinished;
                }
                _ => show(view, status, phone.ahead, now),
            }
            if !view.status.live() {
                phone.pairing = None;
            }
        }
        if added {
            // Its name is among the machines' from here on.
            let _ = self.machines();
        }
    }

    /// The phone asks again after an Add that did not go out.
    fn ask_phone_again(&self, pairing: &str, status: Status) {
        let now = self.time.now();
        let mut slot = self.slot();
        let phone = &mut slot.phone;
        if let Some(view) = phone.view.as_mut().filter(|view| view.pairing == pairing) {
            show(view, status, phone.ahead, now);
        }
    }

    fn end_phone(&self, pairing: &str, status: PhoneStatus, suggest: bool, error: Option<String>) {
        let mut slot = self.slot();
        let phone = &mut slot.phone;
        if let Some(view) = phone.view.as_mut().filter(|view| view.pairing == pairing) {
            view.end(status);
            view.suggest_new_key = suggest;
            view.error = error;
            phone.pairing = None;
        }
    }

    /// Reads the pairing with a phone on a thread of its own when that is
    /// due.
    pub(super) fn look_at_phone(self: &Arc<Self>) {
        let now = self.time.now();
        let (id, pairing) = {
            let mut slot = self.slot();
            let phone = &mut slot.phone;
            let due = phone
                .polled_at
                .is_none_or(|at| now.saturating_sub(at) >= PHONE_EVERY_MS);
            let (Some(view), Some(pairing)) = (&phone.view, &phone.pairing) else {
                return;
            };
            if phone.busy || !due {
                return;
            }
            let found = (view.pairing.clone(), pairing.clone());
            phone.busy = true;
            phone.polled_at = Some(now);
            found
        };
        let inner = self.clone();
        let spawned = thread::Builder::new()
            .name("account-phone".into())
            .spawn(move || {
                inner.poll_phone(&id, &pairing);
                inner.slot().phone.busy = false;
                inner.poke();
            });
        if spawned.is_err() {
            self.slot().phone.busy = false;
        }
    }

    /// Reads the pairing once. While the account is not reached it goes on:
    /// before Add until its time has passed by this machine's clock, and
    /// after Add until the account says how it ended.
    fn poll_phone(&self, id: &str, pairing: &Pairing) {
        let Ok(wiring) = self.wiring() else {
            return;
        };
        let mut desktop = locked(pairing);
        if self
            .phone_view()
            .is_none_or(|view| view.pairing != id || !view.status.live())
        {
            // It ended while this read waited, and how it ended stays.
            return;
        }
        let error = match desktop.poll(&wiring.client) {
            Ok(status) => return self.lay_phone(id, status),
            Err(error) => error,
        };
        let status = desktop.status();
        let adding = matches!(status, Status::Adding { .. });
        if passing(&error) {
            // What was learned before the call that failed still shows.
            self.lay_phone(id, status);
            let passed = self
                .phone_view()
                .is_some_and(|view| self.time.now() / 1_000 >= view.expires);
            if !adding && passed {
                self.lay_phone(id, Status::Expired);
            }
            return;
        }
        let _ = desktop.not_me(&wiring.client);
        // An answer the account refused never reached the phone.
        let refused = matches!(error, Error::DeviceLimit | Error::Api(Api::BadRequest));
        self.end_phone(
            id,
            PhoneStatus::Failed,
            adding && !refused,
            Some(worded(&error)),
        );
    }
}

#[cfg(test)]
#[path = "phones_tests.rs"]
mod tests;
