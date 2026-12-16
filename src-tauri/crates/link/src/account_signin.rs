//! Signing this machine in to a Chord account, and keeping its tokens fresh.
//!
//! The account's issuer is an OpenID Connect provider with three public
//! native clients and no secret: the app, `chord-desktop`, the daemon,
//! `chord-remote`, and the phone app, `chord-phone`. A [`Client`] carries
//! the one it signs in as, and makes every request as it. The app's sign-in is the
//! authorization code flow with PKCE (S256) and a pushed authorization
//! request: the request is pushed to the issuer, the caller opens the
//! browser at the link that names it, and the browser comes back to a
//! listener on 127.0.0.1, on a port the operating system picks, with the
//! code. The code is redeemed for an ID token, an access token and a
//! refresh token. The daemon's is the device authorization grant; see
//! [`device`]. A phone holds no refresh token and gets each access token
//! by device ticket; see [`phone`].
//!
//! What a sign-in gets is kept in the [`AccountStore`]: the account the ID
//! token's `sub` names is entered, and the tokens and the profile are saved
//! to it. [`Client::access_token`] hands out an access token good for at
//! least a minute, and refreshes it when it is not. A refresh token rotates
//! at every use and may be presented once, so every refresh runs with the
//! store locked against every thread and process, and decides from the
//! record as it stands under the lock.
//!
//! A refresh that reads no answer is made once more at once, under the same
//! lock and with the same token: the request may have reached the issuer
//! and rotated the token with only the answer lost, and an issuer with a
//! reuse leeway takes a spent refresh token again for a short while. While the
//! store says the system is asleep no refresh starts, since a wake too short
//! to read the answer would spend the token for nothing. Each attempt is
//! written to a local log, which holds no token.
//!
//! The issuer's endpoints come from its discovery document, fetched once
//! per [`Client`] and checked: it names the configured issuer, and every
//! endpoint is on the issuer's origin.
//!
//! Tokens, the PKCE verifier and the code are held in [`Zeroizing`]
//! buffers, and none of them is put in an error's text or a URL. The HTTP
//! client, the JSON reader and the operating system's sockets make copies
//! of their own, which they do not clear.
//!
//! A release build always signs in to [`DEFAULT_ISSUER`]. A debug build,
//! whose keychain items are kept apart from the installed app's, signs in
//! to the issuer [`ISSUER_VARIABLE`] names when it is set, so that tokens
//! from another issuer never land in the records a release build reads.

pub mod device;
pub mod http;
pub mod phone;

mod discovery;
mod loopback;
mod oauth;
pub(crate) mod refreshes;
pub(crate) mod session;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use zeroize::Zeroizing;

use crate::account_crypto::wire::Id;
use crate::account_store::{self, AccountStore, Change, Profile, Tokens};
pub(crate) use discovery::check_issuer;
use discovery::Endpoints;
use http::Http;
use loopback::{Answer, Loopback};
use oauth::{Refusal, TokenAnswer};
pub use phone::{PHONE_CLIENT_ID, PHONE_SCOPE, TICKET_GRANT};

/// The issuer Chord signs in to unless configured otherwise. It is the
/// issuer's identifier as the issuer writes it, so it ends with a slash.
pub const DEFAULT_ISSUER: &str = "https://chord.elva.land/";

/// The environment variable that names another issuer in a debug build. A
/// release build ignores it.
pub const ISSUER_VARIABLE: &str = "CHORD_ACCOUNT_ISSUER";

/// Why no refresh was made while the system is asleep.
const ASLEEP: &str = "the system is going to sleep";

/// The client id the app is registered under.
pub const CLIENT_ID: &str = "chord-desktop";

/// The client id the daemon, `chord-remote`, is registered under. The
/// issuer allows it the device code grant, the refresh grant and
/// revocation, and nothing else.
pub const REMOTE_CLIENT_ID: &str = "chord-remote";

/// The scopes every sign-in asks for.
pub const SCOPES: &str = "openid offline_access profile chord.sync";

/// How long an access token [`Client::access_token`] hands out is good for,
/// at least.
pub const FRESH_FOR: Duration = Duration::from_secs(60);

/// The longest a sign-in waits for the browser. It is the life of a pushed
/// request's `request_uri`, which the issuer may make shorter.
pub const LINK_LIFETIME: Duration = Duration::from_secs(10 * 60);

/// The error a sign-in that names its account is answered with when the
/// GitHub user who signed in has no account. The issuer creates nothing
/// and issues no code.
const NO_ACCOUNT: &str = "no_account";

/// The issuer configured for this process: in a debug build
/// [`ISSUER_VARIABLE`] when it is set, otherwise, and always in a release
/// build, [`DEFAULT_ISSUER`].
pub fn configured_issuer() -> String {
    cfg!(debug_assertions)
        .then(|| std::env::var(ISSUER_VARIABLE).ok())
        .flatten()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_ISSUER.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The issuer's address is not https, or is plain http somewhere other
    /// than this machine's loopback address.
    Address(String),
    /// The issuer could not be reached, did not answer in time, or sent more
    /// than is read, or no refresh was made because the system is asleep.
    /// Nothing kept was changed.
    Network(String),
    /// The issuer answered with a status that carries no answer, such as a
    /// 5xx. Nothing kept was changed.
    Status(u16),
    /// The issuer refused a request with this OAuth error code.
    Refused(String),
    /// An answer that is not what the protocol says it is: a discovery
    /// document or a token that fails a check, or a body that does not
    /// parse.
    Invalid(&'static str),
    /// The loopback listener could not be set up or failed.
    Listener(String),
    /// The sign-in ended without a code: the user declined or pressed "Not
    /// now" in the browser, or the caller cancelled the wait.
    Cancelled,
    /// The browser did not come back before the sign-in link expired.
    Expired,
    /// The person declined a sign-in with a device code, at the issuer's
    /// confirmation or at GitHub.
    Declined,
    /// A device code ran out before the person answered.
    CodeExpired,
    /// The machine is in no account, or holds no tokens for it.
    NotSignedIn,
    /// A snapshot belongs to a session replaced during a call.
    SessionChanged,
    /// The issuer refused the refresh token, so this machine is signed out:
    /// its tokens and device keys have been dropped, and the account key
    /// and what it trusts are kept.
    SignedOut,
    /// The account store failed.
    Store(account_store::Error),
    /// Signing out was refused: an account key this machine holds may exist
    /// nowhere else yet, because it has not been shown to the user, or
    /// because keys made here may have reached the account unconfirmed.
    /// Nothing was changed.
    KeyNotKept,
    /// The sign-in named another account than the one asked for, or the
    /// GitHub user who signed in has no account, and nothing of it was
    /// kept.
    OtherAccount,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Address(why) => write!(f, "the account issuer's address is not usable: {why}"),
            Error::Network(why) => write!(f, "the account issuer could not be reached: {why}"),
            Error::Status(status) => write!(f, "the account issuer answered with status {status}"),
            Error::Refused(code) => write!(f, "the account issuer refused the request: {code}"),
            Error::Invalid(what) => write!(f, "the account issuer sent {what}"),
            Error::Listener(why) => {
                write!(f, "the sign-in could not listen for the browser: {why}")
            }
            Error::Cancelled => f.write_str("the sign-in was cancelled"),
            Error::Expired => f.write_str("the sign-in link expired before the browser came back"),
            Error::Declined => f.write_str("the sign-in was declined in the browser"),
            Error::CodeExpired => {
                f.write_str("the code ran out before it was entered; sign in again for a new one")
            }
            Error::SessionChanged => f.write_str("the account session changed during the call"),
            Error::NotSignedIn => f.write_str("this machine is not signed in to an account"),
            Error::SignedOut => f.write_str("this machine was signed out of the account"),
            Error::Store(error) => error.fmt(f),
            Error::KeyNotKept => f.write_str(
                "signing out would delete an account key that has not been kept anywhere else",
            ),
            Error::OtherAccount => f.write_str("the sign-in was not for this machine's account"),
        }
    }
}

impl std::error::Error for Error {}

impl From<account_store::Error> for Error {
    fn from(error: account_store::Error) -> Self {
        Error::Store(error)
    }
}

/// What the pushed request of a sign-in carries besides what every one
/// does.
#[derive(Default)]
pub struct SignInOptions {
    /// The most seconds since the user last signed in at GitHub that the
    /// issuer may accept. `Some(0)` sends them through GitHub again.
    pub max_age: Option<u64>,
    /// The access token this machine holds, as a hint that the new tokens
    /// keep its device id. The issuer ignores a hint it does not accept.
    pub device_token: Option<Zeroizing<String>>,
    /// The account the sign-in must name, sent to the issuer as
    /// `only_account`, which then creates no account for a GitHub user who
    /// has none and answers `no_account`. That answer, or a sign-in that
    /// names another account, is [`Error::OtherAccount`], and nothing is
    /// kept of it.
    pub only_account: Option<Id>,
}

/// Ends a sign-in's wait for the browser when set. Clones are the same
/// switch.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Who signed in, as the issuer said at the sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    /// The account, the ID token's `sub`. The machine is in it now.
    pub account: Id,
    /// The device id the issuer gave this sign-in, the access token's
    /// `did`. It is carried in every token refreshed from this sign-in, and
    /// the account's record keeps the device id it was last registered
    /// under until the device is registered again.
    pub device: Id,
    pub profile: Profile,
    /// When the user signed in at the issuer, the ID token's `auth_time`,
    /// in seconds since the epoch, when it says.
    pub auth_time: Option<u64>,
}

/// What a sign-out does when an account key may exist only on this
/// machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnkeptKey {
    /// Refuse with [`Error::KeyNotKept`], and change nothing.
    Refuse,
    /// Sign out anyway, deleting the key. The user has been told it may be
    /// the only copy.
    Delete,
}

/// How a sign-out went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedOut {
    /// The API removed this device, or reported that it was already removed.
    pub removed: bool,
    /// Whether the issuer took back the refresh token. When it could not be
    /// reached, the token is gone from this machine and lapses on the
    /// issuer within 30 days of its issue.
    pub revoked: bool,
}

/// Signs this machine in to the account's issuer and keeps its tokens. The
/// calls block, on the network and on the keychain, so they are made off
/// any thread that must stay responsive.
#[derive(Clone)]
pub struct Client {
    issuer: String,
    /// The client id every request is made as.
    client_id: &'static str,
    http: Arc<dyn Http>,
    store: AccountStore,
    endpoints: Arc<Mutex<Option<Arc<Endpoints>>>>,
    /// The account's refusal that dropped the session last, while no
    /// tokens have been kept since. It is set and cleared under the
    /// store's lock, with the change to the tokens.
    refused: Arc<Mutex<Option<crate::account_api::Error>>>,
    /// How a phone gets its tokens, which it does by device ticket in place
    /// of a refresh token.
    phone: Option<Arc<phone::Phone>>,
}

impl Client {
    /// A client of the issuer at `issuer`, which must be https, or plain
    /// http on a loopback address. The address is kept as a URL writes it,
    /// with a lowercase scheme and host and a path of at least `/`, which
    /// is how the issuer writes its identifier, and every `iss` it sends is
    /// compared with it as written. It signs in as the app,
    /// [`CLIENT_ID`].
    pub fn new(
        issuer: &str,
        http: impl Http + 'static,
        store: AccountStore,
    ) -> Result<Self, Error> {
        Self::as_client(issuer, CLIENT_ID, http, store)
    }

    /// A client of the issuer at `issuer`, as [`Client::new`] makes one,
    /// that signs in as the daemon, [`REMOTE_CLIENT_ID`], with a device
    /// code; see [`Client::sign_in_with_code`].
    pub fn remote(
        issuer: &str,
        http: impl Http + 'static,
        store: AccountStore,
    ) -> Result<Self, Error> {
        Self::as_client(issuer, REMOTE_CLIENT_ID, http, store)
    }

    fn as_client(
        issuer: &str,
        client_id: &'static str,
        http: impl Http + 'static,
        store: AccountStore,
    ) -> Result<Self, Error> {
        let issuer = discovery::check_issuer(issuer)?;
        Ok(Client {
            issuer: issuer.into(),
            client_id,
            http: Arc::new(http),
            store,
            endpoints: Arc::new(Mutex::new(None)),
            refused: Arc::new(Mutex::new(None)),
            phone: None,
        })
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// The client id this client signs in as.
    pub fn client_id(&self) -> &'static str {
        self.client_id
    }

    /// The store the sign-in keeps its tokens in.
    pub fn store(&self) -> &AccountStore {
        &self.store
    }

    /// Fetches the issuer's discovery document, so that a test's scripted
    /// answers are not taken by it.
    #[cfg(test)]
    pub(crate) fn discover(&self) -> Result<(), Error> {
        self.endpoints().map(|_| ())
    }

    /// The issuer's endpoints, from its discovery document. A fetch that
    /// fails is made again by the next call.
    fn endpoints(&self) -> Result<Arc<Endpoints>, Error> {
        let held = self
            .endpoints
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(endpoints) = held {
            return Ok(endpoints);
        }
        let endpoints = Arc::new(discovery::fetch(&*self.http, &self.issuer)?);
        *self
            .endpoints
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(endpoints.clone());
        Ok(endpoints)
    }

    /// Signs this machine in. `open` is handed the link to open in the
    /// user's browser and must return without waiting for the browser;
    /// the sign-in then waits for the browser to come back, until the link
    /// expires or `cancel` is set.
    ///
    /// The browser is sent to the issuer's `/signed-in` page as soon as it
    /// brings a code, before the code is redeemed. On success the machine
    /// is in the account the issuer named, with its tokens and profile
    /// saved, and what was kept for any other account stays as it was. A
    /// refresh token the account held before is revoked, as far as the
    /// issuer can be reached, and the sign-in succeeds either way. When
    /// `options` names the account it must be and the issuer named
    /// another, the new refresh token is revoked and nothing is kept; when
    /// the issuer answers that the GitHub user has no account, there is
    /// nothing to keep. Both are [`Error::OtherAccount`].
    pub fn sign_in(
        &self,
        options: &SignInOptions,
        cancel: &Cancel,
        open: impl FnOnce(&str),
    ) -> Result<SignedIn, Error> {
        let endpoints = self.endpoints()?;
        let mut loopback = Loopback::bind().map_err(|e| Error::Listener(e.to_string()))?;
        let redirect_uri = loopback.redirect_uri();
        let secrets = oauth::Secrets::new();

        let pushed = oauth::push(
            &*self.http,
            &endpoints,
            self.client_id,
            &redirect_uri,
            &secrets,
            options,
        )?;
        let lifetime = pushed.lifetime.min(LINK_LIFETIME);
        open(&endpoints.authorize_link(self.client_id, &pushed.request_uri));

        let pages = endpoints.pages.clone();
        let expected = loopback::Expected {
            state: &secrets.state,
            issuer: &self.issuer,
            issuer_required: endpoints.iss_in_response,
            named: options.only_account.is_some(),
        };
        let answer = loopback.wait(&expected, &pages, Instant::now() + lifetime, cancel);
        loopback.linger(pages);
        let code = match answer? {
            Answer::Code(code) => code,
            Answer::Denied => return Err(Error::Cancelled),
            Answer::Error(code) if code == NO_ACCOUNT && options.only_account.is_some() => {
                return Err(Error::OtherAccount)
            }
            Answer::Error(code) => return Err(Error::Refused(code)),
        };

        let issued = now();
        let answer = oauth::redeem(
            &*self.http,
            &endpoints,
            self.client_id,
            &code,
            &redirect_uri,
            &secrets,
        )
        .map_err(Refusal::into_error)?;
        self.keep(
            &endpoints,
            answer,
            Some(&secrets.nonce),
            issued,
            now(),
            options.only_account,
        )
    }

    /// Checks the tokens a sign-in redeemed and keeps them: the ID token
    /// against the issuer, this client and `nonce` at `now`, and the device
    /// id from the access token. The machine enters the account the ID
    /// token names, the tokens and profile are saved to it, and a refresh
    /// token they replace is revoked. When `only_account` names another
    /// account, the new refresh token is revoked and nothing is kept.
    fn keep(
        &self,
        endpoints: &Endpoints,
        answer: TokenAnswer,
        nonce: Option<&str>,
        issued: u64,
        now: u64,
        only_account: Option<Id>,
    ) -> Result<SignedIn, Error> {
        let id_token = answer
            .id_token
            .as_deref()
            .ok_or(Error::Invalid("no ID token"))?;
        let claims = oauth::check_id_token(id_token, &self.issuer, self.client_id, nonce, now)?;
        let device = oauth::device_of(&answer.access, &claims.account)?;
        if only_account.is_some_and(|only| only != claims.account) {
            if let Some(refresh) = answer.refresh.as_ref() {
                let _ = oauth::revoke(&*self.http, endpoints, self.client_id, refresh);
            }
            return Err(Error::OtherAccount);
        }
        let refresh = answer
            .refresh
            .clone()
            .ok_or(Error::Invalid("no refresh token"))?;
        let expires = issued.saturating_add(answer.expires_in);
        let tokens = Tokens::new(answer.access.clone(), expires, refresh);

        self.store.enter(&claims.account)?;
        let (replaced, _) = self.store.update_waiting(&claims.account, |account| {
            let replaced = account.tokens().map(|held| copy(held.refresh()));
            account.set_tokens(tokens);
            self.dropped(None);
            account.set_profile(claims.profile.clone());
            Ok::<_, Error>(Change::Save(replaced))
        })?;
        // The refresh token this sign-in replaced is held nowhere now. It is
        // taken back with the store unlocked, within one call's timeout, and
        // one the issuer does not take back lapses there.
        if let Some(replaced) = replaced {
            let _ = oauth::revoke(&*self.http, endpoints, self.client_id, &replaced);
        }
        Ok(SignedIn {
            account: claims.account,
            device,
            profile: claims.profile,
            auth_time: claims.auth_time,
        })
    }

    /// An access token for the account the machine is in, good for at least
    /// [`FRESH_FOR`], refreshed first when the one kept is not.
    ///
    /// [`Error::SignedOut`] says the issuer refused the refresh token and
    /// the session has been dropped. A network failure or an issuer that
    /// does not answer changes nothing kept.
    pub fn access_token(&self) -> Result<Zeroizing<String>, Error> {
        self.token_other_than(None)
    }

    /// A new access token in place of `stale`, one the sync API refused
    /// although its expiry had not passed. The kept token is refreshed when
    /// it is still `stale` or is not fresh; when another caller has already
    /// replaced it, the replacement is handed out without a refresh. The
    /// errors are those of [`Client::access_token`].
    pub fn renew_access_token(&self, stale: &str) -> Result<Zeroizing<String>, Error> {
        self.token_other_than(Some(stale))
    }

    /// A fresh access token that is not `stale`, refreshed when the kept one
    /// will not do.
    fn token_other_than(&self, stale: Option<&str>) -> Result<Zeroizing<String>, Error> {
        let account = self.store.load()?.ok_or(Error::NotSignedIn)?;
        let id = *account.id();
        match account.tokens() {
            None if !self.is_phone() => return Err(Error::NotSignedIn),
            Some(tokens) if self.usable(tokens, stale) => return Ok(copy(tokens.access())),
            _ => {}
        }
        drop(account);

        // Fetched before the lock is taken, so that the lock is held for the
        // refresh alone.
        let endpoints = self.endpoints()?;
        let mut rotated = false;
        let changed = self.store.update_waiting(&id, |account| {
            let change = self.refresh_record(account, &endpoints, stale);
            rotated = matches!(change, Ok(Change::Save(Refreshed::Token(_))));
            change
        });
        if rotated && changed.is_err() {
            refreshes::note(self.store.folder(), None, refreshes::Outcome::SaveFailed);
        }
        let (outcome, _) = changed?;
        outcome.into_result()
    }

    /// Refreshes the record in hand. A Save outcome must reach the keychain
    /// before another request uses the returned token.
    fn refresh_record(
        &self,
        account: &mut account_store::Account,
        endpoints: &Endpoints,
        stale: Option<&str>,
    ) -> Result<Change<Refreshed>, Error> {
        if self.is_phone() {
            return self.renew_by_ticket(account, endpoints, stale);
        }
        let issued = now();
        let Some(tokens) = account.tokens() else {
            return Ok(Change::Leave(Refreshed::Gone));
        };
        if self.usable(tokens, stale) {
            return Ok(Change::Leave(Refreshed::Token(copy(tokens.access()))));
        }
        let refresh = copy(tokens.refresh());
        let held_device = oauth::device_of(tokens.access(), account.id()).ok();
        let folder = self.store.folder();
        if self.store.asleep() {
            refreshes::note(folder, Some(1), refreshes::Outcome::Asleep);
            return Err(Error::Network(ASLEEP.into()));
        }
        let mut attempt = 1;
        let mut answer = oauth::refresh(&*self.http, endpoints, self.client_id, &refresh);
        if let Err(refusal @ Refusal::Network(_)) = &answer {
            refreshes::note(folder, Some(attempt), refreshes::Outcome::Refused(refusal));
            attempt = 2;
            if self.store.asleep() {
                refreshes::note(folder, Some(attempt), refreshes::Outcome::Asleep);
            } else {
                answer = oauth::refresh(&*self.http, endpoints, self.client_id, &refresh);
                if let Err(refusal) = &answer {
                    refreshes::note(folder, Some(attempt), refreshes::Outcome::Refused(refusal));
                }
            }
        } else if let Err(refusal) = &answer {
            refreshes::note(folder, Some(attempt), refreshes::Outcome::Refused(refusal));
        }
        match answer {
            Ok(TokenAnswer {
                access,
                refresh: rotated,
                expires_in,
                ..
            }) => {
                // A token for another account or device is not kept. The
                // spent refresh token will be refused at the next refresh.
                let device = oauth::device_of(&access, account.id());
                let kept =
                    matches!(&device, Ok(device) if held_device.is_none_or(|held| held == *device));
                let outcome = if kept {
                    refreshes::Outcome::Rotated
                } else {
                    refreshes::Outcome::NotKept
                };
                refreshes::note(folder, Some(attempt), outcome);
                let device = device?;
                if held_device.is_some_and(|held| held != device) {
                    return Err(Error::Invalid("an access token for another device"));
                }
                account.set_tokens(Tokens::new(
                    access.clone(),
                    issued.saturating_add(expires_in),
                    rotated.unwrap_or(refresh),
                ));
                self.dropped(None);
                Ok(Change::Save(Refreshed::Token(access)))
            }
            Err(Refusal::Grant) => {
                account.drop_session();
                self.dropped(None);
                Ok(Change::Save(Refreshed::SignedOut))
            }
            Err(other) => Err(other.into_error()),
        }
    }

    /// The device id the kept tokens carry, which the issuer gave at the
    /// last sign-in. [`Account::device`](crate::account_store::Account::device)
    /// is the one the device keys were registered under, which differs from
    /// it from a sign-in until the device is registered again.
    pub fn device(&self) -> Result<Id, Error> {
        let account = self.store.load()?.ok_or(Error::NotSignedIn)?;
        self.device_of(&account)
    }

    /// The device id of `account`: the kept tokens', or for a phone, which
    /// may hold none, the one it is registered under.
    fn device_of(&self, account: &account_store::Account) -> Result<Id, Error> {
        match account.tokens() {
            Some(tokens) => oauth::device_of(tokens.access(), account.id()),
            None if self.is_phone() && account.device_keys().is_some() => {
                account.device().copied().ok_or(Error::NotSignedIn)
            }
            None => Err(Error::NotSignedIn),
        }
    }

    /// Runs an operation with the current record locked across its bounded
    /// network calls. The callback must not re-enter the store or call the
    /// API while borrowing the session's record.
    ///
    /// The lock is held for the discovery, the initial refresh, and up to
    /// four calls per request (freshness refresh, request, forced refresh,
    /// repeated request), each bounded by 30 seconds. A removal is the
    /// device list, the log past what this machine holds, the rotation
    /// statements where the account key changed since, and the removal, made
    /// again at most twice when another device's removal comes in between or
    /// an earlier one of this machine's is still to be made. The first call
    /// that gets no answer ends it. Callbacks here do not make repeatable
    /// reads with backoff.
    pub(crate) fn with_account_api<T, E>(
        &self,
        action: impl FnOnce(
            &crate::account_api::ApiClient<'_>,
            &session::Session<'_>,
            Id,
        ) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<account_store::Error> + From<crate::account_api::Error>,
    {
        use crate::account_api::{ApiClient, TokenSource};
        let (answer, _) = self.store.update_current_waiting(|record, save| {
            let session = Arc::new(session::Session::new(self.clone(), record, save));
            let api = ApiClient::new(&self.issuer, self.http.clone(), session.clone())
                .expect("the sign-in issuer is checked");
            let answer = match session.access_token() {
                Ok(token) => {
                    match session.with_record(|record, _| oauth::device_of(&token, record.id())) {
                        Ok(device) => action(&api, &session, device),
                        Err(error) => Err(crate::account_api::Error::from(error).into()),
                    }
                }
                Err(error) => Err(crate::account_api::Error::from(error).into()),
            };
            Ok::<_, E>(Change::Save(answer))
        })?;
        answer
    }

    /// Reads keys and tokens together for a listing whose network requests
    /// run after the store lock is released.
    pub fn account_snapshot(
        &self,
    ) -> Result<(account_store::Account, crate::account_api::Api, Id), crate::account_api::Error>
    {
        let record = self
            .store
            .load()
            .map_err(Error::from)?
            .ok_or(Error::NotSignedIn)?;
        let device = self.device_of(&record)?;
        let source = session::Snapshot::new(self.clone(), *record.id(), device);
        let api = crate::account_api::Api::new(&self.issuer, self.http.clone(), source)?;
        Ok((record, api, device))
    }

    /// Why the account refused this machine's session, when that refusal
    /// dropped the session and the machine holds no tokens since.
    pub fn refused(&self) -> Option<crate::account_api::Error> {
        let refused = self
            .refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let signed_in = self
            .store
            .load()
            .ok()
            .flatten()
            .is_some_and(|record| record.tokens().is_some());
        (!signed_in).then_some(refused)
    }

    /// Drops the session of `record` as this client's machine does: a phone
    /// deletes its account key too, a computer keeps it.
    pub(super) fn drop_session_of(&self, record: &mut account_store::Account) {
        if self.is_phone() {
            record.drop_phone_session();
        } else {
            record.drop_session();
        }
    }

    /// Keeps `refusal` as the reason the session was dropped, or forgets
    /// the reason when the session was dropped for another or tokens were
    /// kept again. The caller holds the store's lock.
    fn dropped(&self, refusal: Option<&crate::account_api::Error>) {
        *self.refused.lock().unwrap_or_else(PoisonError::into_inner) = refusal.cloned();
    }

    /// Drops tokens and device keys only if `token` still belongs to the
    /// current session, which the account refused with `refusal`. Keys,
    /// trust, epochs and local data stay.
    pub(crate) fn refused_session(
        &self,
        token: &str,
        refusal: &crate::account_api::Error,
    ) -> Result<bool, Error> {
        match self.store.update_current_waiting(|record, _| {
            if record
                .tokens()
                .is_none_or(|tokens| tokens.access() != token)
            {
                return Ok::<_, Error>(Change::Leave(false));
            }
            self.drop_session_of(record);
            self.dropped(Some(refusal));
            Ok(Change::Save(true))
        }) {
            Ok((changed, _)) => Ok(changed),
            Err(Error::Store(account_store::Error::UnknownAccount)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Drops the session of `device` in `account`, which a new account key
    /// left out, as when the account refuses it as removed. A record that
    /// has another device by now, or none, stays as it is.
    pub(crate) fn left_out(&self, account: &Id, device: &Id) -> Result<(), account_store::Error> {
        self.store.update_waiting(account, |record| {
            if record.device() != Some(device) || record.device_keys().is_none() {
                return Ok::<_, account_store::Error>(Change::Leave(()));
            }
            self.drop_session_of(record);
            self.dropped(Some(&crate::account_api::Error::DeviceRemoved));
            Ok(Change::Save(()))
        })?;
        Ok(())
    }

    /// Removes this device, with a signed removal where one may be signed,
    /// revokes its refresh token, then wipes every account record. Network failures never
    /// prevent the wipe. A device already removed counts as removed; an
    /// unreachable API does not.
    /// A failed revocation leaves the issuer's token to expire there.
    ///
    /// `Refuse` leaves everything unchanged while any readable record holds
    /// pending or unshown keys. Other errors are the wipe's.
    pub fn sign_out(&self, unkept: UnkeptKey) -> Result<SignedOut, Error> {
        self.store.wipe_waiting(|current, records, save| {
            if unkept == UnkeptKey::Refuse && records.iter().any(|r| r.key_only_here()) {
                return Err(Error::KeyNotKept);
            }
            let mut answer = SignedOut {
                revoked: false,
                removed: false,
            };
            if let Some(record) = records.iter_mut().find(|r| Some(*r.id()) == current) {
                let session = Arc::new(session::Session::new(self.clone(), record, save));
                let api = crate::account_api::ApiClient::new(
                    &self.issuer,
                    self.http.clone(),
                    session.clone(),
                )
                .expect("the sign-in issuer is checked");
                let signer = session.with_record(|record, _| {
                    let this = self.device_of(record).ok()?;
                    crate::account_removals::Signer::of(record, &this, self.store.folder())
                });
                let removed =
                    crate::account_removals::remove_this(&api, signer.as_ref(), &*session);
                answer.removed = matches!(
                    removed,
                    Ok(())
                        | Err(crate::account_api::Error::DeviceRemoved
                            | crate::account_api::Error::SignedOutEverywhere)
                );
                // A refresh during removal rotates this token. Revocation
                // uses the latest one even if removal dropped the session.
                let refresh = session.refresh_token();
                if let Some(refresh) = refresh {
                    if let Ok(endpoints) = self.endpoints() {
                        answer.revoked =
                            oauth::revoke(&*self.http, &endpoints, self.client_id, &refresh)
                                .is_ok();
                    }
                }
            }
            Ok(answer)
        })
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Client({}, ..)", self.issuer)
    }
}

/// What a refresh under the lock came to.
enum Refreshed {
    Token(Zeroizing<String>),
    SignedOut,
    /// The session was dropped while this call waited for the lock.
    Gone,
    /// No token was got, and the record changed all the same: a phone keeps
    /// the time of a request whose answer may have been lost.
    Failed(Error),
}

impl Refreshed {
    fn into_result(self) -> Result<Zeroizing<String>, Error> {
        match self {
            Self::Token(token) => Ok(token),
            Self::SignedOut => Err(Error::SignedOut),
            Self::Gone => Err(Error::NotSignedIn),
            Self::Failed(error) => Err(error),
        }
    }
}

fn copy(secret: &str) -> Zeroizing<String> {
    Zeroizing::new(secret.to_string())
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "account_signin/tests.rs"]
mod tests;
