//! Signing this machine in to a Chord account, and keeping its tokens fresh.
//!
//! The account's issuer is an OpenID Connect provider. Chord is its one
//! public native client, `chord-desktop`, with no secret. A sign-in is the
//! authorization code flow with PKCE (S256) and a pushed authorization
//! request: the request is pushed to the issuer, the caller opens the
//! browser at the link that names it, and the browser comes back to a
//! listener on 127.0.0.1, on a port the operating system picks, with the
//! code. The code is redeemed for an ID token, an access token and a
//! refresh token.
//!
//! What a sign-in gets is kept in the [`AccountStore`]: the account the ID
//! token's `sub` names is entered, and the tokens and the profile are saved
//! to it. [`Client::access_token`] hands out an access token good for at
//! least a minute, and refreshes it when it is not. A refresh token rotates
//! at every use and may be presented once, so every refresh runs with the
//! store locked against every thread and process, and decides from the
//! record as it stands under the lock.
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
//!
//! A build against musl, which is the daemon's, has no sign-in.

pub mod http;

mod discovery;
mod loopback;
mod oauth;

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

/// The issuer Chord signs in to unless configured otherwise. It is the
/// issuer's identifier as the issuer writes it, so it ends with a slash.
pub const DEFAULT_ISSUER: &str = "https://chord.elva.land/";

/// The environment variable that names another issuer in a debug build. A
/// release build ignores it.
pub const ISSUER_VARIABLE: &str = "CHORD_ACCOUNT_ISSUER";

/// The client id Chord is registered under.
pub const CLIENT_ID: &str = "chord-desktop";

/// The scopes every sign-in asks for.
pub const SCOPES: &str = "openid offline_access profile chord.sync";

/// How long an access token [`Client::access_token`] hands out is good for,
/// at least.
pub const FRESH_FOR: Duration = Duration::from_secs(60);

/// The longest a sign-in waits for the browser. It is the life of a pushed
/// request's `request_uri`, which the issuer may make shorter.
pub const LINK_LIFETIME: Duration = Duration::from_secs(10 * 60);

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
    /// than is read. Nothing kept was changed.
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
    /// The machine is in no account, or holds no tokens for it.
    NotSignedIn,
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
            Error::NotSignedIn => f.write_str("this machine is not signed in to an account"),
            Error::SignedOut => f.write_str("this machine was signed out of the account"),
            Error::Store(error) => error.fmt(f),
            Error::KeyNotKept => f.write_str(
                "signing out would delete an account key that has not been kept anywhere else",
            ),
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
    /// Whether the issuer took back the refresh token. When it could not be
    /// reached, the token is gone from this machine and lapses on the
    /// issuer within 30 days of its issue.
    pub revoked: bool,
}

/// Signs this machine in to the account's issuer and keeps its tokens. The
/// calls block, on the network and on the keychain, so they are made off
/// any thread that must stay responsive.
pub struct Client {
    issuer: String,
    http: Arc<dyn Http>,
    store: AccountStore,
    endpoints: Mutex<Option<Arc<Endpoints>>>,
}

impl Client {
    /// A client of the issuer at `issuer`, which must be https, or plain
    /// http on a loopback address. The address is kept as a URL writes it,
    /// with a lowercase scheme and host and a path of at least `/`, which
    /// is how the issuer writes its identifier, and every `iss` it sends is
    /// compared with it as written.
    pub fn new(
        issuer: &str,
        http: impl Http + 'static,
        store: AccountStore,
    ) -> Result<Self, Error> {
        let issuer = discovery::check_issuer(issuer)?;
        Ok(Client {
            issuer: issuer.into(),
            http: Arc::new(http),
            store,
            endpoints: Mutex::new(None),
        })
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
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
    /// issuer can be reached, and the sign-in succeeds either way.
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

        let pushed = oauth::push(&*self.http, &endpoints, &redirect_uri, &secrets, options)?;
        let lifetime = pushed.lifetime.min(LINK_LIFETIME);
        open(&endpoints.authorize_link(&pushed.request_uri));

        let pages = endpoints.pages.clone();
        let expected = loopback::Expected {
            state: &secrets.state,
            issuer: &self.issuer,
            issuer_required: endpoints.iss_in_response,
        };
        let answer = loopback.wait(&expected, &pages, Instant::now() + lifetime, cancel);
        loopback.linger(pages);
        let code = match answer? {
            Answer::Code(code) => code,
            Answer::Denied => return Err(Error::Cancelled),
            Answer::Error(code) => return Err(Error::Refused(code)),
        };

        let issued = now();
        let answer = oauth::redeem(&*self.http, &endpoints, &code, &redirect_uri, &secrets)
            .map_err(Refusal::into_error)?;
        let id_token = answer
            .id_token
            .as_deref()
            .ok_or(Error::Invalid("no ID token"))?;
        let claims = oauth::check_id_token(id_token, &self.issuer, &secrets.nonce, now())?;
        let device = oauth::device_of(&answer.access, &claims.account)?;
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
            account.set_profile(claims.profile.clone());
            Ok::<_, Error>(Change::Save(replaced))
        })?;
        // The refresh token this sign-in replaced is held nowhere now. It is
        // taken back with the store unlocked, within one call's timeout, and
        // one the issuer does not take back lapses there.
        if let Some(replaced) = replaced {
            let _ = oauth::revoke(&*self.http, &endpoints, &replaced);
        }
        Ok(SignedIn {
            account: claims.account,
            device,
            profile: claims.profile,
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
        let usable = |tokens: &Tokens, now: u64| {
            is_fresh(tokens, now) && stale.is_none_or(|stale| tokens.access() != stale)
        };
        let account = self.store.load()?.ok_or(Error::NotSignedIn)?;
        let id = *account.id();
        match account.tokens() {
            None => return Err(Error::NotSignedIn),
            Some(tokens) if usable(tokens, now()) => return Ok(copy(tokens.access())),
            Some(_) => {}
        }
        drop(account);

        // Fetched before the lock is taken, so that the lock is held for the
        // refresh alone.
        let endpoints = self.endpoints()?;
        let (outcome, _) = self.store.update_waiting(&id, |account| {
            let now = now();
            let Some(tokens) = account.tokens() else {
                return Ok(Change::Leave(Refreshed::Gone));
            };
            // Another thread or process refreshed while this one waited.
            if usable(tokens, now) {
                return Ok(Change::Leave(Refreshed::Token(copy(tokens.access()))));
            }
            let refresh = copy(tokens.refresh());
            let held_device = oauth::device_of(tokens.access(), &id).ok();
            match oauth::refresh(&*self.http, &endpoints, &refresh) {
                Ok(TokenAnswer {
                    access,
                    refresh: rotated,
                    expires_in,
                    ..
                }) => {
                    // A token for another account or device is not kept. The
                    // refresh token presented is spent, so the next refresh
                    // is refused and the machine is signed out.
                    let device = oauth::device_of(&access, &id)?;
                    if held_device.is_some_and(|held| held != device) {
                        return Err(Error::Invalid("an access token for another device"));
                    }
                    let kept = rotated.unwrap_or(refresh);
                    let expires = now.saturating_add(expires_in);
                    account.set_tokens(Tokens::new(access.clone(), expires, kept));
                    Ok(Change::Save(Refreshed::Token(access)))
                }
                Err(Refusal::Grant) => {
                    account.drop_session();
                    Ok(Change::Save(Refreshed::SignedOut))
                }
                Err(other) => Err(other.into_error()),
            }
        })?;
        match outcome {
            Refreshed::Token(access) => Ok(access),
            Refreshed::SignedOut => Err(Error::SignedOut),
            Refreshed::Gone => Err(Error::NotSignedIn),
        }
    }

    /// The device id the kept tokens carry, which the issuer gave at the
    /// last sign-in. [`Account::device`](crate::account_store::Account::device)
    /// is the one the device keys were registered under, which differs from
    /// it from a sign-in until the device is registered again.
    pub fn device(&self) -> Result<Id, Error> {
        let account = self.store.load()?.ok_or(Error::NotSignedIn)?;
        let tokens = account.tokens().ok_or(Error::NotSignedIn)?;
        oauth::device_of(tokens.access(), account.id())
    }

    /// Signs this machine out: its refresh token is revoked at the issuer,
    /// and everything kept for every account is deleted, the account key
    /// included. The deleting goes ahead when the issuer cannot be reached,
    /// and when the account's record cannot be read, in which case nothing
    /// is revoked.
    ///
    /// While a record holds an account key that may exist nowhere else, one
    /// not yet shown or keys pending, `unkept` says whether to refuse with
    /// [`Error::KeyNotKept`] or go ahead. A record that cannot be read holds
    /// nothing that can be judged, and does not refuse. Any other error is
    /// the wipe's.
    pub fn sign_out(&self, unkept: UnkeptKey) -> Result<SignedOut, Error> {
        if unkept == UnkeptKey::Refuse && self.holds_unkept_key() {
            return Err(Error::KeyNotKept);
        }
        let revoked = self.revoke_for_sign_out().unwrap_or(false);
        self.store.wipe()?;
        Ok(SignedOut { revoked })
    }

    /// Whether any account's record holds a key that may exist nowhere else.
    fn holds_unkept_key(&self) -> bool {
        let Ok(accounts) = self.store.accounts() else {
            return false;
        };
        accounts.iter().any(
            |id| matches!(self.store.account(id), Ok(Some(account)) if account.key_only_here()),
        )
    }

    /// Revokes the refresh token of the account the machine is in and drops
    /// its session, and says whether the issuer took the token back.
    fn revoke_for_sign_out(&self) -> Result<bool, Error> {
        let Some(account) = self.store.load()? else {
            return Ok(false);
        };
        let id = *account.id();
        let holds_tokens = account.tokens().is_some();
        drop(account);

        let endpoints = if holds_tokens {
            self.endpoints().ok()
        } else {
            None
        };
        remove_device();
        let (revoked, _) = self.store.update_waiting(&id, |account| {
            let revoked = match (account.tokens(), &endpoints) {
                (Some(tokens), Some(endpoints)) => {
                    oauth::revoke(&*self.http, endpoints, tokens.refresh()).is_ok()
                }
                _ => false,
            };
            account.drop_session();
            Ok::<_, Error>(Change::Save(revoked))
        })?;
        Ok(revoked)
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Client({}, ..)", self.issuer)
    }
}

/// The step of signing out that removes this machine's device from the
/// account, `DELETE /v1/devices/me`, made with the access token before the
/// refresh token is revoked. This module makes no call to the sync API, so
/// the step does nothing here.
fn remove_device() {}

/// What a refresh under the lock came to.
enum Refreshed {
    Token(Zeroizing<String>),
    SignedOut,
    /// The session was dropped while this call waited for the lock.
    Gone,
}

fn is_fresh(tokens: &Tokens, now: u64) -> bool {
    tokens.access_expires() >= now + FRESH_FOR.as_secs()
}

fn copy(secret: &str) -> Zeroizing<String> {
    Zeroizing::new(secret.to_string())
}

/// Seconds since the Unix epoch.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "account_signin/tests.rs"]
mod tests;
