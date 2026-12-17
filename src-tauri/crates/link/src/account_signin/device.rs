//! Signing in with a device code: the OAuth 2.0 device authorization grant
//! (RFC 8628), which `chord-remote` signs in with on a machine without a
//! browser.
//!
//! The machine posts its client id, the scopes, its platform and its Chord
//! version to the issuer's device authorization endpoint, and gets a device
//! code, which it keeps to itself, and a user code and a link, which the
//! caller shows. The person opens the link in a browser on any machine and
//! enters the code there. Meanwhile the machine polls the token endpoint
//! with the device code every `interval` seconds: `authorization_pending`
//! goes on waiting, and `slow_down`, or a 429 from the issuer's firewall,
//! adds five seconds to the interval for the rest of the sign-in.
//! `access_denied` and `expired_token` end it, as does the code's life
//! running out here. The poll that gets tokens keeps them as the app's
//! sign-in does, with the ID token checked without a nonce, since the grant
//! has none.
//!
//! Nothing here reads a clock or sleeps: the caller hands in a [`Clock`],
//! so that a test drives the time.

use std::time::Duration;

use serde::Deserialize;
use url::Url;
use zeroize::Zeroizing;

use super::http::{Request, Response};
use super::oauth::{self, Refusal};
use super::{Cancel, Client, Error, SignedIn, LINK_LIFETIME, SCOPES};

/// The grant type of a poll.
pub const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// The interval a poll waits when the issuer names none, in seconds.
pub const DEFAULT_INTERVAL: u64 = 5;

/// What `slow_down` and a 429 add to the interval, in seconds.
pub const SLOW_DOWN: u64 = 5;

/// The time and the waiting a sign-in with a device code, and what follows
/// it, run on.
pub trait Clock: Send + Sync {
    /// Seconds since the Unix epoch.
    fn now(&self) -> u64;

    /// Waits `duration`, or until `cancel` is set, whichever is first.
    fn wait(&self, duration: Duration, cancel: &Cancel);
}

/// The system's clock, which waits by sleeping in short steps so that a
/// cancel is seen within a fraction of a second.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        super::now()
    }

    fn wait(&self, duration: Duration, cancel: &Cancel) {
        const STEP: Duration = Duration::from_millis(200);
        let until = std::time::Instant::now() + duration;
        while !cancel.is_cancelled() {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return;
            }
            std::thread::sleep(left.min(STEP));
        }
    }
}

/// What the person is shown: the link to open and the code to enter there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    /// The code to enter, as the issuer writes it.
    pub user_code: String,
    /// The page to enter it on, on the issuer's origin.
    pub verification_uri: String,
    /// How long the code works, in seconds.
    pub expires_in: u64,
}

/// The platform this build runs on, as the issuer names it.
pub fn platform_name() -> &'static str {
    name_of(std::env::consts::OS)
}

/// The issuer's name for an operating system as Rust names it. Anything
/// that is not one of the others is Linux.
fn name_of(os: &str) -> &'static str {
    match os {
        "macos" => "macos",
        "windows" => "windows",
        "android" => "android",
        "ios" => "ios",
        _ => "linux",
    }
}

#[cfg(test)]
mod platform_tests {
    use super::name_of;
    use crate::account_crypto::wire::Platform;

    #[test]
    fn android_and_ios_are_their_own_platforms() {
        for (os, name, platform) in [
            ("macos", "macos", Platform::Macos),
            ("windows", "windows", Platform::Windows),
            ("linux", "linux", Platform::Linux),
            ("freebsd", "linux", Platform::Linux),
            ("android", "android", Platform::Android),
            ("ios", "ios", Platform::Ios),
        ] {
            assert_eq!(name_of(os), name, "{os}");
            assert_eq!(crate::account_keys::platform_of(os), platform, "{os}");
            let wire: Platform = serde_json::from_value(name.into()).unwrap();
            assert_eq!(wire, platform, "{os}");
        }
    }
}

/// The device authorization endpoint's answer.
struct Authorization {
    device_code: Zeroizing<String>,
    shown: DeviceCode,
    interval: u64,
}

impl Client {
    /// Signs this machine in with a device code. `show` is handed the link
    /// and the code once the issuer has given them, and must return
    /// without waiting for the person. The sign-in then polls, waiting on
    /// `clock`, until the person answers, the code runs out or `cancel` is
    /// set.
    ///
    /// On success the machine is in the account the issuer named, with its
    /// tokens and profile saved, as [`Client::sign_in`] leaves it. The
    /// person declining is [`Error::Declined`], the code running out
    /// [`Error::CodeExpired`], and a cancel [`Error::Cancelled`].
    pub fn sign_in_with_code(
        &self,
        clock: &dyn Clock,
        cancel: &Cancel,
        show: impl FnOnce(&DeviceCode),
    ) -> Result<SignedIn, Error> {
        let endpoints = self.endpoints()?;
        let address = endpoints.device.as_deref().ok_or(Error::Invalid(
            "a discovery document without a device authorization endpoint",
        ))?;
        let authorization = self.authorize_device(address)?;
        let started = clock.now();
        let deadline = started.saturating_add(authorization.shown.expires_in);
        show(&authorization.shown);

        let mut interval = authorization.interval;
        let mut unanswered = None;
        loop {
            clock.wait(Duration::from_secs(interval), cancel);
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if clock.now() >= deadline {
                return Err(unanswered.unwrap_or(Error::CodeExpired));
            }
            let issued = clock.now();
            let form = oauth::form(&[
                ("grant_type", GRANT_TYPE),
                ("client_id", self.client_id),
                ("device_code", authorization.device_code.as_str()),
            ]);
            let response = match oauth::send(&*self.http, Request::post(&endpoints.token, form)) {
                Ok(response) => response,
                // A poll that got no answer is made again at the next
                // interval, until the code runs out.
                Err(refusal) => {
                    unanswered = Some(refusal.into_error());
                    continue;
                }
            };
            unanswered = None;
            match poll_answer(response) {
                Poll::Tokens(answer) => {
                    return self.keep(&endpoints, answer, None, issued, clock.now(), None)
                }
                Poll::Pending => {}
                Poll::SlowDown => interval = interval.saturating_add(SLOW_DOWN),
                Poll::Failed(error @ (Error::Status(_) | Error::Network(_))) => {
                    unanswered = Some(error);
                }
                Poll::Failed(error) => return Err(error),
            }
        }
    }

    /// Asks the issuer for a device code.
    fn authorize_device(&self, address: &str) -> Result<Authorization, Error> {
        let version = crate::account_api::CHORD_VERSION;
        let form = oauth::form(&[
            ("client_id", self.client_id),
            ("scope", SCOPES),
            ("platform", platform_name()),
            ("chord_version", version),
        ]);
        let response =
            oauth::send(&*self.http, Request::post(address, form)).map_err(Refusal::into_error)?;
        if response.status != 200 {
            return Err(oauth::refusal(&response).into_error());
        }
        #[derive(Deserialize)]
        struct Body {
            device_code: String,
            user_code: String,
            verification_uri: String,
            expires_in: u64,
            interval: Option<u64>,
        }
        let body: Body = serde_json::from_slice(&response.body)
            .map_err(|_| Error::Invalid("a device authorization answer that does not parse"))?;
        let device_code = Zeroizing::new(body.device_code);
        let issuer = Url::parse(&self.issuer).map_err(|_| Error::Address("not a URL".into()))?;
        let link = Url::parse(&body.verification_uri)
            .map_err(|_| Error::Invalid("a verification link that is not a URL"))?;
        if link.origin() != issuer.origin() {
            return Err(Error::Invalid("a verification link on another origin"));
        }
        let user_code: String = body
            .user_code
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(32)
            .collect();
        if user_code.is_empty() {
            return Err(Error::Invalid(
                "a device authorization answer without a code",
            ));
        }
        Ok(Authorization {
            device_code,
            shown: DeviceCode {
                user_code,
                verification_uri: link.into(),
                expires_in: body.expires_in.min(LINK_LIFETIME.as_secs()),
            },
            interval: body.interval.unwrap_or(DEFAULT_INTERVAL).max(1),
        })
    }
}

/// What one poll came to.
enum Poll {
    Tokens(oauth::TokenAnswer),
    Pending,
    SlowDown,
    Failed(Error),
}

fn poll_answer(response: Response) -> Poll {
    if response.status == 429 {
        return Poll::SlowDown;
    }
    match oauth::token_answer(response) {
        Ok(answer) => Poll::Tokens(answer),
        Err(Refusal::Other(code)) => match code.as_str() {
            "authorization_pending" => Poll::Pending,
            "slow_down" => Poll::SlowDown,
            "access_denied" => Poll::Failed(Error::Declined),
            "expired_token" => Poll::Failed(Error::CodeExpired),
            _ => Poll::Failed(Error::Refused(code)),
        },
        Err(refusal) => Poll::Failed(refusal.into_error()),
    }
}

#[cfg(test)]
mod tests;
