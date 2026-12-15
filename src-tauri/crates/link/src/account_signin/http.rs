//! The one way the account's client reaches the network, for the issuer,
//! the sync API and the storage its presigned addresses name: a blocking
//! call with a timeout on connecting and on the whole call, no redirects
//! followed, and a bound on what it reads, each set per request.
//!
//! The HTTP crate copies a request's headers and body and a response's
//! bytes on the way out and in, and does not clear its copies.

use std::fmt;
use std::time::Duration;

use zeroize::Zeroizing;

/// How long a call waits to connect.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a whole call to the issuer may take, connecting included. The
/// store is locked for at most this long while a refresh token is
/// redeemed.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// The most of an issuer's answer that is read. Its answers are a few
/// kilobytes.
pub const BODY_LIMIT: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }
}

/// A call. Header values and the body may be secret, a bearer token or a
/// refresh token among them, and are cleared when dropped.
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, Zeroizing<String>)>,
    pub body: Option<Zeroizing<Vec<u8>>>,
    /// The most of the answer's body that is read.
    pub limit: u64,
    /// How long the whole call may take, connecting included.
    pub timeout: Duration,
}

impl Request {
    /// A GET of the issuer's JSON.
    pub fn get(url: &str) -> Self {
        Request {
            method: Method::Get,
            url: url.to_string(),
            headers: vec![accept_json()],
            body: None,
            limit: BODY_LIMIT,
            timeout: CALL_TIMEOUT,
        }
    }

    /// A POST of a url-encoded form to the issuer.
    pub fn post(url: &str, form: Zeroizing<String>) -> Self {
        Request {
            method: Method::Post,
            url: url.to_string(),
            headers: vec![
                accept_json(),
                (
                    "Content-Type".to_string(),
                    Zeroizing::new("application/x-www-form-urlencoded".to_string()),
                ),
            ],
            body: Some(Zeroizing::new(form.as_bytes().to_vec())),
            limit: BODY_LIMIT,
            timeout: CALL_TIMEOUT,
        }
    }
}

fn accept_json() -> (String, Zeroizing<String>) {
    (
        "Accept".to_string(),
        Zeroizing::new("application/json".to_string()),
    )
}

/// Prints the method and the address without its query, which for a
/// presigned address holds the signature, and nothing of the headers or
/// the body.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let address = self.url.split(['?', '#']).next().unwrap_or_default();
        write!(f, "Request({} {address}, ..)", self.method.as_str())
    }
}

/// The answer, whatever its status.
pub struct Response {
    pub status: u16,
    pub body: Zeroizing<Vec<u8>>,
}

/// Why a call got no answer: the server could not be reached, did not
/// answer in time, or sent more than is read. Its text holds nothing of
/// the request but where it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(pub String);

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Makes calls. A refresh is made with the account store locked against
/// every process, so a call returns within the request's timeout, and
/// follows no redirect.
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

    fn run<S: ureq::AsSendBody>(
        &self,
        request: &Request,
        call: ureq::http::Request<S>,
    ) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        let mut config = self
            .agent
            .configure_request(call)
            .timeout_global(Some(request.timeout));
        // A proxy named in the environment is used, except for a server on
        // this machine.
        if is_loopback(&request.url) {
            config = config.proxy(None);
        }
        self.agent.run(config.build())
    }
}

impl Default for Ureq {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for Ureq {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let mut call = ureq::http::Request::builder()
            .method(request.method.as_str())
            .uri(&request.url);
        for (name, value) in &request.headers {
            call = call.header(name.as_str(), value.as_str());
        }
        let answer = match &request.body {
            None => self.run(request, call.body(()).map_err(not_built)?),
            Some(body) => self.run(request, call.body(body.as_slice()).map_err(not_built)?),
        };
        let response = answer.map_err(failure)?;
        let status = response.status().as_u16();
        let mut body = response.into_body();
        let body = body
            .with_config()
            .limit(request.limit)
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

/// A request the HTTP crate would not build: an address or a header it
/// cannot send. The value is not repeated.
fn not_built(_: ureq::http::Error) -> Failure {
    Failure("the request could not be built".to_string())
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

impl<T: Http + ?Sized> Http for std::sync::Arc<T> {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        (**self).send(request)
    }
}
