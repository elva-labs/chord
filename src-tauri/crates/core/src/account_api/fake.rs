//! A stand-in for the network and the sign-in, for the tests of the API
//! client and of what is built on it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use zeroize::Zeroizing;

use super::{signin, Api, TokenSource};
use crate::account_signin::http::{Failure, Http, Method, Request, Response};

/// The address every fake API is at.
pub(crate) const BASE: &str = "https://chord.example";

/// A client of the fake API, with the fake sign-in, that pauses for nothing
/// between attempts.
pub(crate) fn api(fake: &Fake, tokens: &Tokens) -> Api {
    let mut api = Api::new(&format!("{BASE}/"), fake.clone(), tokens.clone()).unwrap();
    api.pause = Arc::new(|_| {});
    api
}

/// A client of the fake API that sends as device `n` of the fixtures in
/// [`machine`], and pauses for nothing between attempts.
pub(crate) fn api_as(fake: &Fake, device: u8) -> Api {
    api_with(fake, Device(device))
}

/// A client of the fake API with the token source `tokens`, that pauses
/// for nothing between attempts.
pub(crate) fn api_with(fake: &Fake, tokens: impl TokenSource + 'static) -> Api {
    let mut api = Api::new(&format!("{BASE}/"), fake.clone(), tokens).unwrap();
    api.pause = Arc::new(|_| {});
    api
}

/// Hands out a token whose `did` is device `n`, and the same again at each
/// renewal.
#[derive(Clone, Copy)]
pub(crate) struct Device(pub u8);

impl TokenSource for Device {
    fn access_token(&self) -> Result<Zeroizing<String>, signin::Error> {
        Ok(machine::access(self.0))
    }

    fn renew_access_token(&self, _stale: &str) -> Result<Zeroizing<String>, signin::Error> {
        Ok(machine::access(self.0))
    }
}

/// A request as the fake transport saw it.
#[derive(Debug, Clone)]
pub(crate) struct Sent {
    pub method: Method,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Vec<u8>>,
    pub limit: u64,
    pub timeout: Duration,
}

impl Sent {
    /// The path and query after the base.
    pub(crate) fn path(&self) -> &str {
        self.url.strip_prefix(BASE).unwrap_or(&self.url)
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::from_slice(self.body.as_deref().expect("a body")).expect("a JSON body")
    }

    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

/// An answer's status and body, or no answer.
pub(crate) type Scripted = Result<(u16, Vec<u8>), Failure>;

/// What answers a request once the script is spent.
type Server = Box<dyn FnMut(&Sent) -> Scripted + Send>;
/// Runs before each request is answered, with no lock held, so that it may
/// wait on a gate while other requests are answered.
pub(crate) type Before = Arc<dyn Fn(&Sent) + Send + Sync>;

/// Answers from a script, in order, and keeps what it was sent. With
/// nothing left in the script it answers from the server it was given, or,
/// without one, as an unreachable server.
#[derive(Clone, Default)]
pub(crate) struct Fake {
    sent: Arc<Mutex<Vec<Sent>>>,
    script: Arc<Mutex<VecDeque<Scripted>>>,
    server: Arc<Mutex<Option<Server>>>,
    before: Arc<Mutex<Option<Before>>>,
}

impl Fake {
    pub(crate) fn answer(&self, status: u16, body: &impl Serialize) -> &Self {
        let body = serde_json::to_vec(body).unwrap();
        self.script.lock().unwrap().push_back(Ok((status, body)));
        self
    }

    pub(crate) fn empty(&self, status: u16) -> &Self {
        self.bytes(status, b"")
    }

    pub(crate) fn bytes(&self, status: u16, body: &[u8]) -> &Self {
        self.script
            .lock()
            .unwrap()
            .push_back(Ok((status, body.to_vec())));
        self
    }

    pub(crate) fn fail(&self) -> &Self {
        let failure = Failure("connection refused".into());
        self.script.lock().unwrap().push_back(Err(failure));
        self
    }

    /// Answers every request the script does not with `server`.
    pub(crate) fn serve(&self, server: impl FnMut(&Sent) -> Scripted + Send + 'static) -> &Self {
        *self.server.lock().unwrap() = Some(Box::new(server));
        self
    }

    /// Runs `before` ahead of answering each request.
    pub(crate) fn before(&self, before: impl Fn(&Sent) + Send + Sync + 'static) -> &Self {
        *self.before.lock().unwrap() = Some(Arc::new(before));
        self
    }

    pub(crate) fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }

    pub(crate) fn only(&self) -> Sent {
        let sent = self.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        sent[0].clone()
    }

    pub(crate) fn last(&self) -> Sent {
        self.sent().pop().expect("a request was sent")
    }
}

impl Http for Fake {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let sent = Sent {
            method: request.method,
            url: request.url.clone(),
            headers: request
                .headers
                .iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value.to_string()))
                .collect(),
            body: request.body.as_ref().map(|body| body.to_vec()),
            limit: request.limit,
            timeout: request.timeout,
        };
        let before = self.before.lock().unwrap().clone();
        if let Some(before) = before {
            before(&sent);
        }
        self.sent.lock().unwrap().push(sent.clone());
        let next = self.script.lock().unwrap().pop_front();
        let next = next.or_else(|| {
            let mut server = self.server.lock().unwrap();
            server.as_mut().map(|server| server(&sent))
        });
        match next {
            Some(Ok((status, body))) => Ok(Response {
                status,
                body: Zeroizing::new(body),
            }),
            Some(Err(failure)) => Err(failure),
            None => Err(Failure("nothing scripted".into())),
        }
    }
}

#[derive(Default)]
pub(crate) struct TokenState {
    issued: u32,
    /// The tokens renewal was asked to replace.
    renewed: Vec<String>,
    pub access_error: Option<signin::Error>,
    pub renew_error: Option<signin::Error>,
}

/// Hands out `token-1`, and `token-2` and on at each renewal.
#[derive(Clone, Default)]
pub(crate) struct Tokens(pub Arc<Mutex<TokenState>>);

impl Tokens {
    pub(crate) fn renewed(&self) -> Vec<String> {
        self.0.lock().unwrap().renewed.clone()
    }
}

impl TokenSource for Tokens {
    fn access_token(&self) -> Result<Zeroizing<String>, signin::Error> {
        let mut state = self.0.lock().unwrap();
        if let Some(error) = state.access_error.clone() {
            return Err(error);
        }
        state.issued = state.issued.max(1);
        Ok(Zeroizing::new(format!("token-{}", state.issued)))
    }

    fn renew_access_token(&self, stale: &str) -> Result<Zeroizing<String>, signin::Error> {
        let mut state = self.0.lock().unwrap();
        state.renewed.push(stale.to_string());
        if let Some(error) = state.renew_error.clone() {
            return Err(error);
        }
        state.issued += 1;
        Ok(Zeroizing::new(format!("token-{}", state.issued)))
    }
}

pub(crate) mod clock;
pub(crate) mod issuer;
pub(crate) mod machine;
pub(crate) mod server;
