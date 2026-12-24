//! A phone's tokens. A phone holds no refresh token: when it has no access
//! token, or one with less than [`FRESH_FOR`] left, it asks the API for a
//! device ticket, signing the request with both halves of its device key,
//! and redeems the ticket at the issuer's token endpoint as the client
//! `chord-phone`.
//!
//! The API takes each device's times in order. The phone keeps the last time
//! it signed with, whether or not an answer came, in its account record, and
//! signs with the later of its clock and that time plus one. Its clock is
//! corrected by the difference the API names when it answers `clock_skew`,
//! for as long as this client lives. A time answered `clock_skew` was not
//! taken and is not kept, and a kept time more than [`SKEW`] past the API's
//! own is lowered to the API's plus [`SKEW`], the furthest the API could have
//! taken.
//!
//! Every renewal runs with the store locked against every thread and
//! process, and decides from the record as it stands under the lock, so
//! callers that ask together share one renewal.

use std::sync::{Arc, Mutex, PoisonError};

use zeroize::Zeroizing;

use super::discovery::Endpoints;
use super::http::Http;
use super::oauth::{self, Refusal};
use super::{copy, device::Clock, Change, Client, Error, Refreshed};
use crate::account_api as api;
use crate::account_crypto::wire::{DeviceTicket, RequestDeviceTicket};
use crate::account_store::{Account, Tokens};

/// The client id the phone app is registered under. The issuer allows it
/// the device ticket grant and nothing else.
pub const PHONE_CLIENT_ID: &str = "chord-phone";

/// The grant type that redeems a device ticket.
pub const TICKET_GRANT: &str = "urn:chord:params:oauth:grant-type:device-ticket";

/// The scope a phone asks for.
pub const PHONE_SCOPE: &str = "chord.sync";

/// How much life an access token of a phone has left at least when it is
/// handed out.
pub const FRESH_FOR: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// The most a phone's clock may differ from the API's before the API refuses
/// the time, in seconds.
pub const SKEW: u64 = 2 * 60;

/// How a client that is a phone gets its tokens.
pub(super) struct Phone {
    clock: Arc<dyn Clock>,
    /// Seconds to add to the clock's time to get the API's, learned from a
    /// `clock_skew` answer.
    correction: Mutex<i64>,
}

impl Phone {
    pub fn new(clock: impl Clock + 'static) -> Self {
        Phone {
            clock: Arc::new(clock),
            correction: Mutex::new(0),
        }
    }

    /// The clock's time, corrected.
    pub fn now(&self) -> u64 {
        self.clock.now().saturating_add_signed(self.correction())
    }

    /// What the clock is behind the API's, in seconds.
    fn correction(&self) -> i64 {
        *self
            .correction
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn correct_to(&self, api_time: u64) {
        let difference = i128::from(api_time) - i128::from(self.clock.now());
        *self
            .correction
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            difference.clamp(i64::MIN.into(), i64::MAX.into()) as i64;
    }
}

/// What asking for a ticket came to, as far as the phone's record goes.
enum Asked {
    Ticket(DeviceTicket),
    /// The API says the device is removed.
    Removed(api::Error),
    Failed(Error),
}

impl Client {
    /// What the phone's clock is behind the API's, in seconds, as far as the
    /// API said when it refused the time; zero for a client that is no
    /// phone.
    pub fn clock_correction(&self) -> i64 {
        self.phone.as_ref().map_or(0, |phone| phone.correction())
    }

    pub(crate) fn phone_now(&self) -> u64 {
        self.phone
            .as_ref()
            .map_or_else(super::now, |phone| phone.now())
    }
    /// A client of the issuer at `issuer`, as [`Client::new`] makes one, that
    /// signs in as the phone app, [`PHONE_CLIENT_ID`], and gets its access
    /// tokens by device ticket; see [`Client::access_token`]. `clock` is the
    /// phone's own time, which the requests are dated with.
    pub fn phone(
        issuer: &str,
        http: impl Http + 'static,
        store: crate::account_store::AccountStore,
        clock: impl Clock + 'static,
    ) -> Result<Self, Error> {
        let mut client = Self::as_client(issuer, PHONE_CLIENT_ID, http, store)?;
        client.phone = Some(Arc::new(Phone::new(clock)));
        Ok(client)
    }

    /// Whether this client gets its tokens by device ticket.
    pub(crate) fn is_phone(&self) -> bool {
        self.phone.is_some()
    }

    /// Whether `tokens` will do now: they have at least as much life left as
    /// this client hands out, and are not `stale`.
    pub(super) fn usable(&self, tokens: &Tokens, stale: Option<&str>) -> bool {
        let (now, fresh_for) = match &self.phone {
            Some(phone) => (phone.now(), FRESH_FOR),
            None => (super::now(), super::FRESH_FOR),
        };
        tokens.access_expires() >= now.saturating_add(fresh_for.as_secs())
            && stale.is_none_or(|stale| tokens.access() != stale)
    }

    /// Gets a new access token for the phone in `account` by device ticket,
    /// unless another caller got one while this one waited for the lock.
    pub(super) fn renew_by_ticket(
        &self,
        account: &mut Account,
        endpoints: &Endpoints,
        stale: Option<&str>,
    ) -> Result<Change<Refreshed>, Error> {
        let phone = self.phone.as_ref().expect("a phone client");
        if let Some(tokens) = account.tokens() {
            if self.usable(tokens, stale) {
                return Ok(Change::Leave(Refreshed::Token(copy(tokens.access()))));
            }
        }
        let (Some(device), true) = (account.device().copied(), account.device_keys().is_some())
        else {
            return Ok(Change::Leave(Refreshed::Gone));
        };
        let api = api::Api::without_sign_in(&self.issuer, self.http.clone())
            .expect("the sign-in issuer is checked");

        let mut skewed = false;
        let mut reused = false;
        let mut redeemed = 0;
        loop {
            let held = account.ticket_time();
            let time = phone
                .now()
                .max(held.map_or(0, |held| held.saturating_add(1)));
            let request = {
                let keys = account.device_keys().expect("checked above");
                let mut request = RequestDeviceTicket {
                    account_id: *account.id(),
                    device_id: device,
                    time,
                    signature: crate::account_crypto::device::unsigned(),
                };
                request.signature = keys.sign(&request.signing_bytes());
                request
            };
            // Kept whatever comes of the request: it may have reached the
            // API with only its answer lost.
            account.set_ticket_time(Some(time));
            let asked = match api.device_ticket(&request) {
                Ok(ticket) => Asked::Ticket(ticket),
                Err(api::Error::ClockSkew { time }) => {
                    // Not taken, so not kept. A kept time further past the
                    // API's than it takes times from is one the API cannot
                    // have taken, from a clock that was ahead, so it comes
                    // down to the furthest the API could have taken.
                    let kept = match (held, time) {
                        (Some(held), Some(api_time)) if held > api_time.saturating_add(SKEW) => {
                            Some(api_time.saturating_add(SKEW))
                        }
                        _ => held,
                    };
                    account.set_ticket_time(kept);
                    match time {
                        Some(api_time) if !skewed => {
                            phone.correct_to(api_time);
                            skewed = true;
                            continue;
                        }
                        _ => Asked::Failed(ticket_error(api::Error::ClockSkew { time })),
                    }
                }
                Err(api::Error::TimeReused) if !reused => {
                    reused = true;
                    continue;
                }
                Err(refusal @ (api::Error::DeviceRemoved | api::Error::SignedOutEverywhere)) => {
                    Asked::Removed(refusal)
                }
                Err(other) => Asked::Failed(ticket_error(other)),
            };
            let ticket = match asked {
                Asked::Ticket(ticket) => ticket,
                // A phone whose finish is pending is not yet a device, and
                // the API cannot tell it from a removed one: its keys stay,
                // and the pairing's settle decides.
                Asked::Removed(refusal) if account.phone_finish().is_some() => {
                    return Ok(Change::Save(Refreshed::Failed(ticket_error(refusal))));
                }
                Asked::Removed(refusal) => {
                    self.drop_session_of(account);
                    self.dropped(Some(&refusal));
                    return Ok(Change::Save(Refreshed::SignedOut));
                }
                Asked::Failed(error) => return Ok(Change::Save(Refreshed::Failed(error))),
            };

            let issued = phone.now();
            match redeem(&*self.http, endpoints, &ticket) {
                Ok(answer) => {
                    let access = match oauth::device_of(&answer.access, account.id()) {
                        Ok(did) if did == device => answer.access,
                        Ok(_) => {
                            let error = Error::Invalid("an access token for another device");
                            return Ok(Change::Save(Refreshed::Failed(error)));
                        }
                        Err(error) => return Ok(Change::Save(Refreshed::Failed(error))),
                    };
                    account.set_tokens(Tokens::new(
                        access.clone(),
                        issued.saturating_add(answer.expires_in),
                        Zeroizing::new(String::new()),
                    ));
                    self.dropped(None);
                    return Ok(Change::Save(Refreshed::Token(access)));
                }
                // The ticket may have run out its 60 seconds on a slow
                // network: one more is asked for before giving up.
                Err(Refusal::Grant) if redeemed == 0 => redeemed += 1,
                Err(refusal) => {
                    return Ok(Change::Save(Refreshed::Failed(refusal.into_error())));
                }
            }
        }
    }
}

/// Redeems a device ticket at the token endpoint.
fn redeem(
    http: &dyn Http,
    endpoints: &Endpoints,
    ticket: &DeviceTicket,
) -> Result<oauth::TokenAnswer, Refusal> {
    let ticket = Zeroizing::new(ticket.ticket.to_string());
    let pairs = [
        ("grant_type", TICKET_GRANT),
        ("client_id", PHONE_CLIENT_ID),
        ("scope", PHONE_SCOPE),
        ("ticket", ticket.as_str()),
    ];
    oauth::token_answer(oauth::send(
        http,
        super::http::Request::post(&endpoints.token, oauth::form(&pairs)),
    )?)
}

/// What the sign-in says of an answer to a ticket request that is no
/// ticket.
fn ticket_error(error: api::Error) -> Error {
    match error {
        api::Error::Unreachable(why) => Error::Network(why.into()),
        api::Error::Server(status) | api::Error::Status(status) => Error::Status(status),
        api::Error::Unauthorized => Error::Refused("unauthorized".into()),
        api::Error::ClockSkew { .. } => Error::Refused("clock_skew".into()),
        api::Error::TimeReused => Error::Refused("time_reused".into()),
        api::Error::RateLimited { .. } => Error::Refused("rate_limited".into()),
        api::Error::UpgradeRequired { .. } => Error::Refused("upgrade_required".into()),
        api::Error::DeviceRemoved => Error::Refused("device_revoked".into()),
        api::Error::SignedOutEverywhere => Error::Refused("signed_out".into()),
        _ => Error::Invalid("an unexpected answer to a device ticket request"),
    }
}

#[cfg(test)]
#[path = "phone_tests.rs"]
mod tests;
