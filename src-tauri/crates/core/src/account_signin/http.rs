//! The one way the sign-in reaches the issuer: a blocking call with a
//! timeout on connecting and on the whole call, no redirects followed, and
//! a bound on what it reads.
//!
//! The HTTP crate copies a request's body and a response's bytes on the way
//! out and in, and does not clear its copies.

use std::fmt;
use std::time::Duration;

use zeroize::Zeroizing;

/// How long a call waits to connect.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a whole call may take, connecting included. The store is locked
/// for at most this long while a refresh token is redeemed.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// The most of a response's body that is read. The issuer's answers are a
/// few kilobytes.
pub const BODY_LIMIT: u64 = 64 * 1024;

/// A call to the issuer.
pub struct Request {
    pub url: String,
    /// A GET when `None`, otherwise a POST of this url-encoded form. Its
    /// values may be secret, and it is cleared when dropped.
    pub form: Option<Zeroizing<String>>,
}

impl Request {
    pub fn get(url: &str) -> Self {
        Request {
            url: url.to_string(),
            form: None,
        }
    }

    pub fn post(url: &str, form: Zeroizing<String>) -> Self {
        Request {
            url: url.to_string(),
            form: Some(form),
        }
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let method = if self.form.is_some() { "POST" } else { "GET" };
        write!(f, "Request({method} {}, ..)", self.url)
    }
}

/// The issuer's answer, whatever its status.
pub struct Response {
    pub status: u16,
    pub body: Zeroizing<Vec<u8>>,
}

/// Why a call got no answer: the issuer could not be reached, did not
/// answer in time, or sent more than is read. Its text holds nothing of
/// the request but where it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(pub String);

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Makes calls to the issuer. A refresh is made with the account store
/// locked against every process, so a call returns within
/// [`CALL_TIMEOUT`], and follows no redirect.
pub trait Http: Send + Sync {
    fn send(&self, request: &Request) -> Result<Response, Failure>;
}

/// [`Http`] over ureq and rustls, trusting the certificates the operating
/// system trusts.
pub struct Ureq {
    agent: ureq::Agent,
}

impl Ureq {
    pub fn new() -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(CALL_TIMEOUT))
            .max_redirects(0)
            .http_status_as_error(false)
            .tls_config(tls)
            .user_agent("Chord")
            .build();
        Ureq {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

impl Default for Ureq {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for Ureq {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        // A proxy named in the environment is used, except for an issuer on
        // this machine.
        let direct = is_loopback(&request.url);
        let answer = match &request.form {
            None => {
                let mut call = self
                    .agent
                    .get(&request.url)
                    .header("Accept", "application/json");
                if direct {
                    call = call.config().proxy(None).build();
                }
                call.call()
            }
            Some(form) => {
                let mut call = self
                    .agent
                    .post(&request.url)
                    .header("Accept", "application/json")
                    .content_type("application/x-www-form-urlencoded");
                if direct {
                    call = call.config().proxy(None).build();
                }
                call.send(form.as_bytes())
            }
        };
        let response = answer.map_err(failure)?;
        let status = response.status().as_u16();
        let mut body = response.into_body();
        let body = body
            .with_config()
            .limit(BODY_LIMIT)
            .read_to_vec()
            .map_err(failure)?;
        Ok(Response {
            status,
            body: Zeroizing::new(body),
        })
    }
}

/// ureq's errors name the address at most, never a header or a body.
fn failure(error: ureq::Error) -> Failure {
    Failure(error.to_string())
}

fn is_loopback(address: &str) -> bool {
    match url::Url::parse(address)
        .ok()
        .and_then(|url| url.host().map(|h| h.to_owned()))
    {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}
