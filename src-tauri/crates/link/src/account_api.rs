//! The one place a device speaks HTTP to the account's sync API: one typed
//! method per endpoint the account design lists, each taking and returning
//! the wire crate's types, and the presigned uploads and downloads of
//! transcript segments and assets.
//!
//! Every call carries the `Chord-Version` of this build and, but for the
//! phone's side of a phone pairing and a phone's device ticket request,
//! the access token the sign-in hands out. A token the API refuses with
//! `401 unauthorized` (or a 401 it does not explain) is renewed through the
//! sign-in once and the call made again; a second refusal is
//! [`Error::Unauthorized`]. Each refusal the API can give is a variant of
//! [`Error`] the caller can act on, read from the error's code, or from its
//! status when the code is one this Chord does not know.
//!
//! A call is made again only where the design says repeating it is safe:
//! reads, and beginning and committing a segment or an asset, which the API
//! answers the same way a second time. It is made again when no answer
//! came or the server failed with a 5xx, at most [`ATTEMPTS`] times with
//! a doubling pause. A refusal is never repeated, and neither is any call
//! to a presigned address, which is used once.
//!
//! The base address is the origin of the issuer the sign-in is configured
//! with: https, or plain http on a loopback address. No redirect is
//! followed, every call has a timeout, and what is read of an answer is
//! bounded. Bodies, tokens and presigned addresses are held in
//! [`Zeroizing`] buffers where they are built here, and none of them is put
//! in an error's text; neither is a presigned address, which is a
//! credential until it expires.
//!
//! Nothing here holds state between calls, decides what to sync or when, or
//! reads the account store other than through the sign-in.

mod endpoints;
mod transfer;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::account_crypto::wire::{
    is_valid_kind, is_valid_record_id, ErrorBody, ErrorCode, Record, API_VERSION,
    CHORD_VERSION_HEADER,
};
use crate::account_signin::http::{Cause, Method, Request, Response};
use crate::account_signin::{self as signin, check_issuer};

pub use crate::account_signin::http::{Failure, Http, Ureq};
pub use endpoints::HistoryQuery;

/// How long a call to the API may take, connecting included.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// The most of an answer that is read: a record of 256 KiB in base64, or a
/// refusal carrying one, with room to spare.
pub const ANSWER_LIMIT: u64 = 1024 * 1024;
/// The most of a listing's answer that is read. The API fills a page up to
/// 4 MiB, and a Lambda function's answer is at most 6 MB.
pub const PAGE_LIMIT: u64 = 6 * 1024 * 1024;
/// The largest request body the API takes.
pub const REQUEST_LIMIT: usize = 1024 * 1024;
/// The largest request body the API takes on a route that takes no token.
pub const NO_TOKEN_REQUEST_LIMIT: usize = 16 * 1024;
/// The largest deposit of a message the API takes, which takes no token
/// either.
pub const DEPOSIT_REQUEST_LIMIT: usize = 96 * 1024;
/// The largest object a presigned transfer moves: a segment's largest size.
/// An asset is smaller. A larger transfer is refused before anything is
/// sent, so what is read and how long it may take stay bounded.
pub const TRANSFER_LIMIT: u64 = 16 * 1024 * 1024;
/// How many times a call that is safe to repeat is made at most.
pub const ATTEMPTS: u32 = 3;
/// The pause before the second attempt, doubled before each one after.
pub const BACKOFF: Duration = Duration::from_secs(1);

/// The version of Chord every call names in `Chord-Version`.
pub const CHORD_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Why a call did not succeed. Nothing in it holds a token, a key, a
/// presigned address or an envelope's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The API's address, or a presigned one, is not https and not plain
    /// http on a loopback address.
    Address(String),
    /// The machine is in no account, or holds no tokens for it.
    NotSignedIn,
    /// The answer concerns a session replaced while the call was in flight.
    SessionChanged,
    /// The issuer refused the refresh token, so the sign-in has dropped this
    /// machine's tokens and device keys.
    SignedOut,
    /// Getting a token failed for another reason, such as the keychain.
    SignIn(signin::Error),
    /// The API refused the token again after it was renewed, or the account
    /// no longer exists.
    Unauthorized,
    /// `signed_out`: the account was signed out everywhere after this
    /// machine's sign-in.
    SignedOutEverywhere,
    /// `device_revoked`: this machine was removed from the account.
    DeviceRemoved,
    /// `device_required`: the endpoint needs a registered device.
    DeviceRequired,
    /// `sign_in_required`: the endpoint needs a sign-in made in the last ten
    /// minutes.
    SignInRequired,
    NotFound,
    /// `recipient_gone`: the computer a message is for is not one of the
    /// account's any more.
    RecipientGone,
    /// `no_keys`: the account has no keys yet.
    NoKeys,
    /// `version_conflict`: what was named changed since it was read. For a
    /// record it carries the record as it is now.
    Conflict {
        current: Option<Current>,
    },
    /// `keys_exist`: another machine set the account's keys up first.
    KeysExist,
    /// `schema_newer`: the account holds a newer schema of the kind than the
    /// one written.
    SchemaNewer,
    /// `pairing_closed`: the pairing cannot move from its state, or expired.
    PairingClosed,
    /// `clock_skew`: a device ticket was asked for with a time more than two
    /// minutes from the API's own, which it names when it says.
    ClockSkew {
        time: Option<u64>,
    },
    /// `time_reused`: a device ticket was asked for with a time not later
    /// than the last one the API took from the device.
    TimeReused,
    /// `devices_changed`: the devices or keys changed since the devices
    /// version the request named.
    DevicesChanged,
    /// `cursor_expired`: the feed no longer keeps the position asked from,
    /// so every record is listed again.
    CursorExpired,
    /// `too_large`: a body, record, segment, asset or field is over its
    /// limit. A request body over [`REQUEST_LIMIT`] is refused here without
    /// being sent.
    TooLarge,
    /// `quota_exceeded`: a count or the storage limit would be exceeded.
    QuotaExceeded,
    /// `rate_limited`: an hourly limit was reached; try again after this.
    RateLimited {
        retry_after: Option<Duration>,
    },
    /// The relay cannot issue a ticket. Discovery must wait.
    RelayUnavailable(Duration),
    /// `upgrade_required`: the API is newer than this Chord, and accepts
    /// none older than `min_version`.
    UpgradeRequired {
        min_version: Option<String>,
    },
    /// `bad_request`: the API could not take the request as sent.
    BadRequest,
    /// The server failed, with this 5xx status.
    Server(u16),
    /// An answer with a status the API does not give, a redirect among
    /// them, which is not followed.
    Status(u16),
    /// The server could not be reached, did not answer in time, or sent
    /// more than is read.
    Unreachable(Cause),
    /// An answer that is not what the endpoint returns.
    Invalid(&'static str),
    /// A request refused here before it was sent: a kind or record id
    /// outside the forms the design allows, or bytes that do not match the
    /// upload they are for.
    NotSent(&'static str),
    /// A presigned address whose time has passed. Begin the upload, or ask
    /// for the download, again for a new one.
    Expired,
    /// The storage refused a presigned upload or download with this status.
    Storage(u16),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Address(why) => write!(f, "the account's address is not usable: {why}"),
            Error::SessionChanged => f.write_str("the account session changed during the call"),
            Error::NotSignedIn => f.write_str("this machine is not signed in to an account"),
            Error::SignedOut => f.write_str("this machine was signed out of the account"),
            Error::SignIn(error) => error.fmt(f),
            Error::Unauthorized => f.write_str("the account did not accept this machine's sign-in"),
            Error::SignedOutEverywhere => {
                f.write_str("the account was signed out everywhere from another machine")
            }
            Error::DeviceRemoved => f.write_str("this machine was removed from the account"),
            Error::DeviceRequired => f.write_str("this machine is not registered with the account"),
            Error::SignInRequired => f.write_str("this needs a sign-in in the last ten minutes"),
            Error::NotFound => f.write_str("the account has no such item"),
            Error::RecipientGone => f.write_str("the computer is no longer in the account"),
            Error::NoKeys => f.write_str("the account has no keys yet"),
            Error::Conflict { .. } => f.write_str("it has changed since it was read"),
            Error::KeysExist => f.write_str("the account's keys were set up on another machine"),
            Error::SchemaNewer => f.write_str("the account holds a newer form of it"),
            Error::PairingClosed => f.write_str("the pairing is over or has expired"),
            Error::ClockSkew { .. } => {
                f.write_str("this device's clock is off by over two minutes")
            }
            Error::TimeReused => {
                f.write_str("the account already took a later time from this device")
            }
            Error::DevicesChanged => f.write_str("the account's machines changed meanwhile"),
            Error::CursorExpired => f.write_str("the change feed no longer reaches that far back"),
            Error::TooLarge => f.write_str("it is over the account's size limit"),
            Error::QuotaExceeded => f.write_str("the account is full"),
            Error::RateLimited {
                retry_after: Some(after),
            } => write!(
                f,
                "too many requests; try again in {} seconds",
                after.as_secs()
            ),
            Error::RateLimited { retry_after: None } => {
                f.write_str("too many requests; try again later")
            }
            Error::UpgradeRequired {
                min_version: Some(version),
            } => write!(f, "the account needs Chord {version} or later"),
            Error::UpgradeRequired { min_version: None } => {
                f.write_str("the account needs a later Chord")
            }
            Error::RelayUnavailable(_) => f.write_str("the relay is temporarily unavailable"),
            Error::BadRequest => f.write_str("the account could not take the request"),
            Error::Server(status) => write!(f, "the account's server failed with status {status}"),
            Error::Status(status) => write!(f, "the account answered with status {status}"),
            Error::Unreachable(why) => write!(f, "the account could not be reached: {why}"),
            Error::Invalid(what) => write!(f, "the account sent {what}"),
            Error::NotSent(why) => write!(f, "the request was not sent: {why}"),
            Error::Expired => f.write_str("the transfer's address has expired"),
            Error::Storage(status) => write!(f, "the storage answered with status {status}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<signin::Error> for Error {
    fn from(error: signin::Error) -> Self {
        match error {
            signin::Error::SessionChanged => Error::SessionChanged,
            signin::Error::NotSignedIn => Error::NotSignedIn,
            signin::Error::SignedOut => Error::SignedOut,
            signin::Error::Network(why) => Error::Unreachable(why.into()),
            other => Error::SignIn(other),
        }
    }
}

impl From<crate::account_store::Error> for Error {
    fn from(error: crate::account_store::Error) -> Self {
        Error::SignIn(signin::Error::Store(error))
    }
}

/// The record a `version_conflict` carries, as it is now. Its `Debug`
/// names the record and its version, and leaves the body out.
#[derive(Clone, PartialEq, Eq)]
pub struct Current(Box<Record>);

impl Current {
    pub fn record(&self) -> &Record {
        &self.0
    }

    pub fn into_record(self) -> Record {
        *self.0
    }
}

impl fmt::Debug for Current {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let record = &self.0;
        write!(
            f,
            "Current({}/{} at {}, ..)",
            record.kind, record.id, record.version
        )
    }
}

/// Where the API's access token comes from: the sign-in, or a stand-in in
/// tests.
pub trait TokenSource: Send + Sync {
    /// An access token good for at least a minute.
    fn access_token(&self) -> Result<Zeroizing<String>, signin::Error>;
    /// Drops only the session that sent `token`, which the account refused
    /// with `refusal`. False means it has been replaced, so the refusal
    /// says nothing about the current session.
    fn refused_session(&self, _token: &str, _refusal: &Error) -> Result<bool, signin::Error> {
        Ok(true)
    }
    /// A token in place of `stale`, which the API refused.
    fn renew_access_token(&self, stale: &str) -> Result<Zeroizing<String>, signin::Error>;
}

impl TokenSource for signin::Client {
    fn refused_session(&self, token: &str, refusal: &Error) -> Result<bool, signin::Error> {
        signin::Client::refused_session(self, token, refusal)
    }

    fn access_token(&self) -> Result<Zeroizing<String>, signin::Error> {
        signin::Client::access_token(self)
    }

    fn renew_access_token(&self, stale: &str) -> Result<Zeroizing<String>, signin::Error> {
        signin::Client::renew_access_token(self, stale)
    }
}

impl<T: TokenSource + ?Sized> TokenSource for Arc<T> {
    fn refused_session(&self, token: &str, refusal: &Error) -> Result<bool, signin::Error> {
        (**self).refused_session(token, refusal)
    }

    fn access_token(&self) -> Result<Zeroizing<String>, signin::Error> {
        (**self).access_token()
    }

    fn renew_access_token(&self, stale: &str) -> Result<Zeroizing<String>, signin::Error> {
        (**self).renew_access_token(stale)
    }
}

/// An API client whose token source is owned for the client's lifetime.
pub type Api = ApiClient<'static>;

/// The sync API's client. The calls block, on the network and, for a
/// token, on the keychain, so they are made off any thread that must stay
/// responsive.
pub struct ApiClient<'a> {
    /// The origin, without a trailing slash.
    base: String,
    http: Arc<dyn Http>,
    tokens: Arc<dyn TokenSource + 'a>,
    version: String,
    pause: Arc<dyn Fn(Duration) + Send + Sync>,
    /// Whether a call that may be made again is made once all the same.
    once: bool,
}

impl<'a> ApiClient<'a> {
    /// A client of the API at the origin of `address`, which must be https,
    /// or plain http on a loopback address.
    pub fn new(
        address: &str,
        http: impl Http + 'static,
        tokens: impl TokenSource + 'a,
    ) -> Result<Self, Error> {
        let url = check_issuer(address).map_err(|error| match error {
            signin::Error::Address(why) => Error::Address(why),
            other => Error::Address(other.to_string()),
        })?;
        Ok(ApiClient {
            base: url.origin().ascii_serialization(),
            http: Arc::new(http),
            tokens: Arc::new(tokens),
            version: CHORD_VERSION.to_string(),
            pause: Arc::new(std::thread::sleep),
            once: false,
        })
    }

    /// A client of the API on the origin of the sign-in's issuer, with the
    /// sign-in's tokens.
    pub fn of_sign_in(
        client: Arc<signin::Client>,
        http: impl Http + 'static,
    ) -> Result<Self, Error> {
        let issuer = client.issuer().to_string();
        Api::new(&issuer, http, client)
    }

    /// A client of the API at the origin of `address` for a device that
    /// holds no token: a phone before it has paired. It makes only the
    /// calls that take no token; any other is [`Error::NotSignedIn`].
    pub fn without_sign_in(address: &str, http: impl Http + 'static) -> Result<Self, Error> {
        ApiClient::new(address, http, NoToken)
    }

    /// The same client, making each call once whatever comes of it, for a
    /// caller something waits on.
    pub fn asking_once(&self) -> Self {
        ApiClient {
            base: self.base.clone(),
            http: self.http.clone(),
            tokens: self.tokens.clone(),
            version: self.version.clone(),
            pause: self.pause.clone(),
            once: true,
        }
    }

    /// The same client, pausing for nothing between attempts.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pausing_for_nothing(mut self) -> Self {
        self.pause = Arc::new(|_| {});
        self
    }

    /// The origin the calls go to.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Makes a call and reads its answer as `T`.
    fn call<T: DeserializeOwned>(&self, call: Call) -> Result<T, Error> {
        let response = self.exchange(&call)?;
        serde_json::from_slice(&response.body)
            .map_err(|_| Error::Invalid("an answer that is not the endpoint's type"))
    }

    /// Makes a call whose answer has no body.
    fn call_empty(&self, call: Call) -> Result<(), Error> {
        self.exchange(&call).map(drop)
    }

    /// Sends a call, renewing the token once and repeating what is safe to
    /// repeat, and returns a success or the refusal it maps to.
    fn exchange(&self, call: &Call) -> Result<Response, Error> {
        let limit = match call.anonymous {
            true if call.path == "messages" => DEPOSIT_REQUEST_LIMIT,
            true => NO_TOKEN_REQUEST_LIMIT,
            false => REQUEST_LIMIT,
        };
        if call.body.as_ref().is_some_and(|body| body.len() > limit) {
            return Err(Error::TooLarge);
        }
        let url = self.url(call);
        let mut token = if call.anonymous {
            Zeroizing::new(String::new())
        } else {
            self.tokens.access_token()?
        };
        let mut renewed = false;
        let mut attempt = 1;
        // An earlier try may have got there.
        let mut left = false;
        loop {
            let answer = self.http.send(&self.request(call, &url, &token));
            let failed = match &answer {
                Err(_) => true,
                Ok(response) => matches!(response.status, 500 | 502 | 503 | 504),
            };
            if failed && call.repeatable && !self.once && attempt < ATTEMPTS {
                left |= !matches!(&answer, Err(failure) if !failure.0.may_have_left());
                (self.pause)(BACKOFF * 2u32.pow(attempt - 1));
                attempt += 1;
                continue;
            }
            let response = answer.map_err(|failure| Error::Unreachable(failure.0.after(left)))?;
            if (200..300).contains(&response.status) {
                return Ok(response);
            }
            let refusal = refusal(&response);
            if refusal == Error::Unauthorized && !renewed && !call.anonymous {
                token = self.tokens.renew_access_token(&token)?;
                renewed = true;
                continue;
            }
            if !call.anonymous
                && matches!(refusal, Error::DeviceRemoved | Error::SignedOutEverywhere)
                && !self.tokens.refused_session(&token, &refusal)?
            {
                return Err(Error::SessionChanged);
            }
            return Err(refusal);
        }
    }

    fn url(&self, call: &Call) -> String {
        let mut url = format!("{}/{API_VERSION}/{}", self.base, call.path);
        if !call.query.is_empty() {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            for (name, value) in &call.query {
                query.append_pair(name, value);
            }
            url.push('?');
            url.push_str(&query.finish());
        }
        url
    }

    fn request(&self, call: &Call, url: &str, token: &str) -> Request {
        let header =
            |name: &str, value: &str| (name.to_string(), Zeroizing::new(value.to_string()));
        let mut headers = vec![
            header(CHORD_VERSION_HEADER, &self.version),
            header("Accept", "application/json"),
        ];
        if !call.anonymous {
            headers.insert(0, header("Authorization", &format!("Bearer {token}")));
        }
        if call.body.is_some() {
            headers.push(header("Content-Type", "application/json"));
        }
        Request {
            method: call.method,
            url: url.to_string(),
            headers,
            body: call.body.clone(),
            limit: call.limit,
            timeout: call.timeout,
        }
    }
}

impl fmt::Debug for ApiClient<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Api({}, ..)", self.base)
    }
}

/// The refusal an answer that is not a success stands for: its code, when
/// it is one this Chord knows and matches the status, otherwise its status.
fn refusal(response: &Response) -> Error {
    let status = response.status;
    let body: Option<ErrorBody> = serde_json::from_slice(&response.body).ok();
    let known = body
        .as_ref()
        .map(|body| body.error)
        .filter(|code| *code != ErrorCode::Unknown && code.status() == status);
    let Some(code) = known else {
        return match status {
            400 => Error::BadRequest,
            401 => Error::Unauthorized,
            404 => Error::NotFound,
            409 => Error::Conflict { current: None },
            410 => Error::CursorExpired,
            413 => Error::TooLarge,
            426 => Error::UpgradeRequired { min_version: None },
            429 => Error::RateLimited { retry_after: None },
            500..=599 => Error::Server(status),
            _ => Error::Status(status),
        };
    };
    let body = body.unwrap_or_else(|| ErrorBody::new(code, ""));
    match code {
        ErrorCode::BadRequest => Error::BadRequest,
        ErrorCode::Unauthorized => Error::Unauthorized,
        ErrorCode::SignedOut => Error::SignedOutEverywhere,
        ErrorCode::DeviceRevoked => Error::DeviceRemoved,
        ErrorCode::DeviceRequired => Error::DeviceRequired,
        ErrorCode::SignInRequired => Error::SignInRequired,
        ErrorCode::NotFound => Error::NotFound,
        ErrorCode::NoKeys => Error::NoKeys,
        ErrorCode::RecipientGone => Error::RecipientGone,
        ErrorCode::VersionConflict => Error::Conflict {
            current: body.current.map(|record| Current(Box::new(record))),
        },
        ErrorCode::KeysExist => Error::KeysExist,
        ErrorCode::SchemaNewer => Error::SchemaNewer,
        ErrorCode::PairingClosed => Error::PairingClosed,
        ErrorCode::DevicesChanged => Error::DevicesChanged,
        ErrorCode::CursorExpired => Error::CursorExpired,
        ErrorCode::TooLarge => Error::TooLarge,
        ErrorCode::QuotaExceeded => Error::QuotaExceeded,
        ErrorCode::UpgradeRequired => Error::UpgradeRequired {
            min_version: body.min_version,
        },
        ErrorCode::RelayUnavailable => Error::RelayUnavailable(Duration::from_secs(
            body.retry_after.unwrap_or(2).clamp(1, u32::MAX.into()),
        )),
        ErrorCode::RateLimited => Error::RateLimited {
            retry_after: body.retry_after.map(Duration::from_secs),
        },
        ErrorCode::ClientNotAllowed => Error::Status(status),
        ErrorCode::TimeReused => Error::TimeReused,
        ErrorCode::ClockSkew => Error::ClockSkew { time: body.time },
        ErrorCode::Internal | ErrorCode::Unknown => Error::Server(status),
    }
}

/// One call to the API, before its token is added.
struct Call {
    timeout: Duration,
    method: Method,
    /// The path after `/v1/`.
    path: String,
    query: Vec<(&'static str, String)>,
    body: Option<Zeroizing<Vec<u8>>>,
    limit: u64,
    /// Whether the design says the call may be made again.
    repeatable: bool,
    /// Whether the call carries no token.
    anonymous: bool,
}

impl Call {
    /// A read, which may be repeated.
    fn get(path: String) -> Self {
        Call {
            method: Method::Get,
            timeout: CALL_TIMEOUT,
            path,
            query: Vec::new(),
            body: None,
            limit: ANSWER_LIMIT,
            repeatable: true,
            anonymous: false,
        }
    }

    /// A call that changes something, made once.
    fn change(method: Method, path: String) -> Self {
        Call {
            method,
            repeatable: false,
            ..Call::get(path)
        }
    }

    /// A call that goes without a token, for a device that has none.
    fn anonymous(mut self) -> Self {
        self.anonymous = true;
        self
    }

    fn json(mut self, body: &impl Serialize) -> Result<Self, Error> {
        let bytes = serde_json::to_vec(body)
            .map_err(|_| Error::NotSent("a body that does not serialize"))?;
        self.body = Some(Zeroizing::new(bytes));
        Ok(self)
    }

    fn query(mut self, name: &'static str, value: Option<impl ToString>) -> Self {
        if let Some(value) = value {
            self.query.push((name, value.to_string()));
        }
        self
    }

    /// A listing, whose answer may be up to [`PAGE_LIMIT`].
    fn listing(mut self) -> Self {
        self.limit = PAGE_LIMIT;
        self
    }

    /// A change the design says may be made again with the same answer.
    fn repeatable(mut self) -> Self {
        self.repeatable = true;
        self
    }
}

/// The token source of a client without a sign-in, which has none.
struct NoToken;

impl TokenSource for NoToken {
    fn access_token(&self) -> Result<Zeroizing<String>, signin::Error> {
        Err(signin::Error::NotSignedIn)
    }

    fn renew_access_token(&self, _stale: &str) -> Result<Zeroizing<String>, signin::Error> {
        Err(signin::Error::NotSignedIn)
    }
}

/// A record's kind and id as a path, when both have the forms the design
/// allows.
fn record_path(prefix: &str, kind: &str, id: &str) -> Result<String, Error> {
    check_kind(kind)?;
    check_record_id(id)?;
    Ok(format!("{prefix}/{kind}/{id}"))
}

fn check_kind(kind: &str) -> Result<(), Error> {
    if is_valid_kind(kind) {
        Ok(())
    } else {
        Err(Error::NotSent("a kind outside the form the design allows"))
    }
}

fn check_record_id(id: &str) -> Result<(), Error> {
    if is_valid_record_id(id) {
        Ok(())
    } else {
        Err(Error::NotSent(
            "a record id outside the form the design allows",
        ))
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod fake;
#[cfg(test)]
#[path = "account_api/tests.rs"]
mod tests;
