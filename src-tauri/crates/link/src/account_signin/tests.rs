use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Barrier, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use url::Url;
use zeroize::Zeroizing;

use super::http::{Failure, Http, Request, Response, Ureq};
use super::*;
use crate::account_crypto::device::{DeviceKeys, DeviceSecrets};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{EpochKey, EpochKeys};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::{Fixed, SigningPublicKey};
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::{Account, Keychain, KeychainError, PendingKeys};
use crate::scratch::Scratch;

fn account() -> Id {
    Id::from([7; 16])
}

fn device() -> Id {
    Id::from([8; 16])
}

// The fake issuer.

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefreshAnswer {
    Rotate,
    InvalidGrant,
    InvalidClient,
    /// A 200 whose body is not JSON.
    Garbled,
    Unavailable,
}

/// How the fake issuer answers, as a test sets it.
struct Behaviour {
    /// Fields put over the discovery document's.
    discovery: Map<String, Value>,
    /// The pushed request's `expires_in`.
    request_lifetime: u64,
    /// The error the authorize endpoint answers with, in place of a code.
    authorize_error: Option<&'static str>,
    /// The GitHub user who signs in has no account: a request that names
    /// its account is answered with `no_account`, and any other creates
    /// the account as usual.
    no_account: bool,
    /// Claims put over the ID token's.
    id_claims: Map<String, Value>,
    /// Claims put over the access token's.
    access_claims: Map<String, Value>,
    refresh: RefreshAnswer,
    refresh_delay: Duration,
    /// A spent refresh token is taken again, as within the issuer's reuse
    /// leeway.
    reuse_leeway: bool,
    /// The token answer's `expires_in`.
    expires_in: u64,
    /// The account the tokens are for.
    subject: Id,
}

impl Default for Behaviour {
    fn default() -> Self {
        Behaviour {
            discovery: Map::new(),
            request_lifetime: 600,
            authorize_error: None,
            no_account: false,
            id_claims: Map::new(),
            access_claims: Map::new(),
            refresh: RefreshAnswer::Rotate,
            refresh_delay: Duration::ZERO,
            reuse_leeway: false,
            expires_in: 900,
            subject: account(),
        }
    }
}

struct Grant {
    challenge: String,
    redirect_uri: String,
    nonce: String,
}

/// What the fake issuer was sent and holds.
#[derive(Default)]
struct Seen {
    pushed: Vec<HashMap<String, String>>,
    requests: HashMap<String, HashMap<String, String>>,
    codes: HashMap<String, Grant>,
    live_refresh: HashSet<String>,
    spent_refresh: HashSet<String>,
    refreshes: usize,
    revoked: Vec<String>,
    issued: usize,
}

struct FakeState {
    behaviour: Behaviour,
    seen: Seen,
}

/// An issuer on a loopback socket that speaks discovery, PAR, authorize,
/// token and revoke, and keeps PKCE, single-use codes and rotating refresh
/// tokens as the real one does.
struct Fake {
    issuer: String,
    state: Arc<Mutex<FakeState>>,
}

impl Fake {
    fn start() -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let issuer = format!(
            "http://127.0.0.1:{}/",
            listener.local_addr().unwrap().port()
        );
        let state = Arc::new(Mutex::new(FakeState {
            behaviour: Behaviour::default(),
            seen: Seen::default(),
        }));
        let (shared, base) = (state.clone(), issuer.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (state, issuer) = (shared.clone(), base.clone());
                thread::spawn(move || serve(stream, &issuer, &state));
            }
        });
        Fake { issuer, state }
    }

    fn set(&self, change: impl FnOnce(&mut Behaviour)) {
        change(&mut self.state.lock().unwrap().behaviour);
    }

    fn seen<T>(&self, read: impl FnOnce(&Seen) -> T) -> T {
        read(&self.state.lock().unwrap().seen)
    }
}

struct HttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    form: HashMap<String, String>,
}

fn read_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
    };
    let head = String::from_utf8(bytes[..end].to_vec()).ok()?;
    let mut body = bytes[end + 4..].to_vec();
    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while body.len() < length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    let mut line = head.lines().next()?.split(' ');
    let (method, target) = (line.next()?.to_string(), line.next()?);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let pairs = |text: &[u8]| -> HashMap<String, String> {
        url::form_urlencoded::parse(text).into_owned().collect()
    };
    Some(HttpRequest {
        method,
        path: path.to_string(),
        query: pairs(query.as_bytes()),
        form: pairs(&body),
    })
}

fn respond(stream: &mut TcpStream, status: u16, headers: &str, body: &str) {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        302 => "Found",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Service Unavailable",
    };
    let text = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n{headers}\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(text.as_bytes());
}

fn oauth_error(stream: &mut TcpStream, error: &str) {
    respond(stream, 400, "", &json!({ "error": error }).to_string());
}

fn b64(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// A JWT with these claims and a signature that is not one.
fn jwt(claims: &Value) -> String {
    format!(
        "{}.{}.c2lnbmF0dXJl",
        b64(r#"{"alg":"RS256","typ":"JWT"}"#),
        b64(claims.to_string())
    )
}

fn serve(mut stream: TcpStream, issuer: &str, state: &Mutex<FakeState>) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/.well-known/openid-configuration") => {
            let mut document = json!({
                "issuer": issuer,
                "authorization_endpoint": format!("{issuer}connect/authorize"),
                "token_endpoint": format!("{issuer}connect/token"),
                "pushed_authorization_request_endpoint": format!("{issuer}connect/par"),
                "revocation_endpoint": format!("{issuer}connect/revoke"),
                "authorization_response_iss_parameter_supported": true,
                "code_challenge_methods_supported": ["S256"],
            });
            let overrides = state.lock().unwrap().behaviour.discovery.clone();
            document.as_object_mut().unwrap().extend(overrides);
            respond(&mut stream, 200, "", &document.to_string());
        }
        ("POST", "/connect/par") => {
            let form = request.form;
            let redirect = form.get("redirect_uri").cloned().unwrap_or_default();
            let fits = form.get("client_id").map(String::as_str) == Some(CLIENT_ID)
                && form.get("response_type").map(String::as_str) == Some("code")
                && form.get("code_challenge_method").map(String::as_str) == Some("S256")
                && redirect.starts_with("http://127.0.0.1:")
                && redirect.ends_with("/callback");
            if !fits {
                return oauth_error(&mut stream, "invalid_request");
            }
            let mut state = state.lock().unwrap();
            state.seen.issued += 1;
            let request_uri = format!("urn:ietf:params:oauth:request_uri:{}", state.seen.issued);
            state.seen.pushed.push(form.clone());
            state.seen.requests.insert(request_uri.clone(), form);
            let lifetime = state.behaviour.request_lifetime;
            drop(state);
            respond(
                &mut stream,
                201,
                "",
                &json!({ "request_uri": request_uri, "expires_in": lifetime }).to_string(),
            );
        }
        ("GET", "/connect/authorize") => {
            let mut state = state.lock().unwrap();
            let Some(form) = request
                .query
                .get("request_uri")
                .and_then(|uri| state.seen.requests.remove(uri))
            else {
                drop(state);
                return respond(&mut stream, 302, "Location: /expired\r\n", "");
            };
            let mut back = Url::parse(&form["redirect_uri"]).unwrap();
            let no_account = state.behaviour.no_account && form.contains_key("only_account");
            match state
                .behaviour
                .authorize_error
                .or(no_account.then_some("no_account"))
            {
                Some(error) => {
                    back.query_pairs_mut().append_pair("error", error);
                }
                None => {
                    state.seen.issued += 1;
                    let code = format!("code-{}", state.seen.issued);
                    state.seen.codes.insert(
                        code.clone(),
                        Grant {
                            challenge: form["code_challenge"].clone(),
                            redirect_uri: form["redirect_uri"].clone(),
                            nonce: form.get("nonce").cloned().unwrap_or_default(),
                        },
                    );
                    back.query_pairs_mut().append_pair("code", &code);
                }
            }
            back.query_pairs_mut()
                .append_pair("state", &form["state"])
                .append_pair("iss", issuer);
            drop(state);
            respond(&mut stream, 302, &format!("Location: {back}\r\n"), "");
        }
        ("POST", "/connect/token") => token(&mut stream, request.form, issuer, state),
        ("POST", "/connect/revoke") => {
            let token = request.form.get("token").cloned().unwrap_or_default();
            let mut state = state.lock().unwrap();
            state.seen.live_refresh.remove(&token);
            state.seen.revoked.push(token);
            drop(state);
            respond(&mut stream, 200, "", "");
        }
        _ => respond(&mut stream, 404, "", ""),
    }
}

fn token(
    stream: &mut TcpStream,
    form: HashMap<String, String>,
    issuer: &str,
    state: &Mutex<FakeState>,
) {
    if form.get("client_id").map(String::as_str) != Some(CLIENT_ID) {
        return oauth_error(stream, "invalid_client");
    }
    let nonce = match form.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let grant = state
                .lock()
                .unwrap()
                .seen
                .codes
                .remove(form.get("code").map(String::as_str).unwrap_or_default());
            let verifier = form.get("code_verifier").cloned().unwrap_or_default();
            match grant {
                Some(grant)
                    if b64(Sha256::digest(verifier.as_bytes())) == grant.challenge
                        && form.get("redirect_uri") == Some(&grant.redirect_uri) =>
                {
                    Some(grant.nonce)
                }
                _ => return oauth_error(stream, "invalid_grant"),
            }
        }
        Some("refresh_token") => {
            let presented = form.get("refresh_token").cloned().unwrap_or_default();
            let (answer, delay) = {
                let mut state = state.lock().unwrap();
                state.seen.refreshes += 1;
                (state.behaviour.refresh, state.behaviour.refresh_delay)
            };
            thread::sleep(delay);
            match answer {
                RefreshAnswer::Unavailable => return respond(stream, 503, "", ""),
                RefreshAnswer::InvalidGrant => return oauth_error(stream, "invalid_grant"),
                RefreshAnswer::InvalidClient => return oauth_error(stream, "invalid_client"),
                RefreshAnswer::Garbled => return respond(stream, 200, "", "{\"access_token\":"),
                RefreshAnswer::Rotate => {
                    // A refresh token is taken once, or again within the
                    // leeway when the fake has one.
                    let mut state = state.lock().unwrap();
                    let leeway = state.behaviour.reuse_leeway;
                    let seen = &mut state.seen;
                    if seen.live_refresh.remove(&presented) {
                        seen.spent_refresh.insert(presented);
                    } else if !(leeway && seen.spent_refresh.contains(&presented)) {
                        drop(state);
                        return oauth_error(stream, "invalid_grant");
                    }
                }
            }
            None
        }
        _ => return oauth_error(stream, "unsupported_grant_type"),
    };

    let mut state = state.lock().unwrap();
    state.seen.issued += 1;
    let serial = state.seen.issued;
    let refresh = format!("refresh-{serial}");
    let subject = state.behaviour.subject.to_string();
    state.seen.live_refresh.insert(refresh.clone());
    let exp = now() + 900;
    let mut access_claims = json!({
        "iss": issuer,
        "sub": subject,
        "aud": "chord-account-api",
        "did": device().to_string(),
        "exp": exp,
        "jti": serial,
    });
    access_claims
        .as_object_mut()
        .unwrap()
        .extend(state.behaviour.access_claims.clone());
    let access = jwt(&access_claims);
    let mut id_claims = json!({
        "iss": issuer,
        "sub": subject,
        "aud": CLIENT_ID,
        "exp": exp,
        "preferred_username": "octocat",
        "picture": "https://avatars.example/u/1",
        "name": "The Octocat",
    });
    if let Some(nonce) = nonce {
        id_claims["nonce"] = json!(nonce);
    }
    id_claims
        .as_object_mut()
        .unwrap()
        .extend(state.behaviour.id_claims.clone());
    let expires_in = state.behaviour.expires_in;
    drop(state);
    let body = json!({
        "access_token": access,
        "token_type": "Bearer",
        "expires_in": expires_in,
        "id_token": jwt(&id_claims),
        "refresh_token": refresh,
        "scope": SCOPES,
    });
    respond(stream, 200, "", &body.to_string());
}

// The browser.

/// Where an answer sends the browser, with its status and body.
struct Answered {
    status: u16,
    location: Option<String>,
    body: String,
}

/// Sends raw bytes to `address` and reads the answer.
fn exchange(address: &str, bytes: &[u8]) -> Answered {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(bytes).unwrap();
    let mut text = String::new();
    let _ = stream.read_to_string(&mut text);
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .unwrap_or(0);
    let location = text
        .lines()
        .find_map(|line| line.strip_prefix("Location: "))
        .map(str::to_string);
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    Answered {
        status,
        location,
        body,
    }
}

fn get(link: &str) -> Answered {
    let url = Url::parse(link).unwrap();
    let address = format!("{}:{}", url.host_str().unwrap(), url.port().unwrap());
    let target = match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_string(),
    };
    exchange(
        &address,
        format!("GET {target} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
}

/// Follows the issuer's answer to the link back to the loopback, and
/// returns where the loopback sent the browser.
fn browse(link: &str) -> JoinHandle<Answered> {
    let link = link.to_string();
    thread::spawn(move || {
        let back = get(&link)
            .location
            .expect("the issuer sends the browser back");
        get(&back)
    })
}

/// The callback the issuer would send the browser to, without following it.
fn callback_for(link: &str) -> String {
    get(link)
        .location
        .expect("the issuer sends the browser back")
}

// Setting up.

/// A [`Http`] that hands each request to `intercept` first, which may
/// answer it in place of the issuer.
struct Intercept {
    inner: Ureq,
    #[allow(clippy::type_complexity)]
    intercept: Mutex<Box<dyn FnMut(&Request) -> Option<Result<Response, Failure>> + Send>>,
}

impl Intercept {
    fn new(
        intercept: impl FnMut(&Request) -> Option<Result<Response, Failure>> + Send + 'static,
    ) -> Self {
        Intercept {
            inner: Ureq::new(),
            intercept: Mutex::new(Box::new(intercept)),
        }
    }
}

impl Http for Intercept {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        if let Some(answer) = (self.intercept.lock().unwrap())(request) {
            return answer;
        }
        self.inner.send(request)
    }
}

#[test]
fn a_delete_carries_its_body() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let served = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream).unwrap();
        respond(&mut stream, 200, "", "");
        request
    });
    let request = Request {
        method: super::http::Method::Delete,
        url,
        headers: Vec::new(),
        body: Some(zeroize::Zeroizing::new(b"removal=signed".to_vec())),
        limit: 1024,
        timeout: Duration::from_secs(30),
    };
    assert_eq!(Ureq::new().send(&request).unwrap().status, 200);
    let request = served.join().unwrap();
    assert_eq!(request.method, "DELETE");
    assert_eq!(
        request.form.get("removal").map(String::as_str),
        Some("signed")
    );
}

/// A keychain that hands every read's name to `hook` first, with the
/// items in hand.
struct Hooked {
    inner: MemoryKeychain,
    #[allow(clippy::type_complexity)]
    hook: Mutex<Box<dyn FnMut(&str, &MemoryKeychain) + Send>>,
}

impl Hooked {
    fn new(
        inner: MemoryKeychain,
        hook: impl FnMut(&str, &MemoryKeychain) + Send + 'static,
    ) -> Self {
        Hooked {
            inner,
            hook: Mutex::new(Box::new(hook)),
        }
    }
}

impl Keychain for Hooked {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
        (self.hook.lock().unwrap())(name, &self.inner);
        self.inner.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
        self.inner.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        self.inner.delete(name)
    }

    fn item_limit(&self) -> usize {
        self.inner.item_limit()
    }
}

struct Machine {
    fake: Fake,
    keychain: MemoryKeychain,
    home: Scratch,
}

impl Machine {
    fn new() -> Machine {
        Machine {
            fake: Fake::start(),
            keychain: MemoryKeychain::default(),
            home: Scratch::new("account-signin"),
        }
    }

    /// A store of its own over the machine's keychain, locking under its
    /// home, as another process's would.
    fn store(&self) -> AccountStore {
        AccountStore::new(self.keychain.clone(), self.home.path())
    }

    fn client(&self) -> Client {
        self.client_over(Ureq::new())
    }

    fn client_over(&self, http: impl Http + 'static) -> Client {
        Client::new(&self.fake.issuer, http, self.store()).unwrap()
    }

    fn page(&self, path: &str) -> String {
        format!("{}{path}", self.fake.issuer)
    }

    /// Signs in through the fake issuer and checks the browser lands on the
    /// signed-in page.
    fn signed_in(&self, client: &Client) -> SignedIn {
        let mut browser = None;
        let signed_in = client
            .sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
                browser = Some(browse(link))
            })
            .unwrap();
        let landed = browser.unwrap().join().unwrap();
        assert_eq!(landed.status, 302);
        assert_eq!(landed.location, Some(self.page("signed-in")));
        signed_in
    }

    /// Puts the kept access token a few seconds from expiry.
    fn age_tokens(&self) {
        let store = self.store();
        store
            .update(&account(), |kept| {
                let tokens = kept.tokens().unwrap();
                let aged = Tokens::new(copy(tokens.access()), now() + 10, copy(tokens.refresh()));
                kept.set_tokens(aged);
                Ok(())
            })
            .unwrap();
    }

    /// A client whose store finds the record changed as `change` says
    /// when it takes the lock to refresh, as when another process changed
    /// it after this one read it.
    fn client_racing(&self, change: impl FnOnce(&mut Account)) -> Client {
        let staged = self.keychain.copy();
        let staging = Scratch::new("account-signin-staged");
        AccountStore::new(staged.clone(), staging.path())
            .update(&account(), |kept| {
                change(kept);
                Ok(())
            })
            .unwrap();
        let items = staged.items();
        // A refresh reads the list of accounts once without the lock and
        // then again with it.
        let mut index_reads = 0;
        let keychain = Hooked::new(self.keychain.clone(), move |name, inner| {
            if name == "index" {
                index_reads += 1;
                if index_reads == 2 {
                    for (name, value) in &items {
                        inner.tamper(name, Some(value.clone()));
                    }
                }
            }
        });
        Client::new(
            &self.fake.issuer,
            Ureq::new(),
            AccountStore::new(keychain, self.home.path()),
        )
        .unwrap()
    }

    fn kept(&self) -> Option<Account> {
        self.store().load().unwrap()
    }

    fn redirect_uri(&self) -> String {
        self.fake
            .seen(|seen| seen.pushed.last().unwrap()["redirect_uri"].clone())
    }
}

fn tokens_of(account: &Account) -> (String, String, u64) {
    let tokens = account.tokens().unwrap();
    (
        tokens.access().to_string(),
        tokens.refresh().to_string(),
        tokens.access_expires(),
    )
}

// Signing in.

#[test]
fn a_sign_in_keeps_the_account_its_tokens_and_profile() {
    let machine = Machine::new();
    let client = machine.client();

    let signed_in = machine.signed_in(&client);

    assert_eq!(client.device().unwrap(), device());
    assert_eq!(signed_in.account, account());
    assert_eq!(signed_in.device, device());
    assert_eq!(signed_in.profile.login.as_deref(), Some("octocat"));
    assert_eq!(
        signed_in.profile.picture.as_deref(),
        Some("https://avatars.example/u/1")
    );
    assert_eq!(signed_in.profile.name.as_deref(), Some("The Octocat"));

    let kept = machine.kept().expect("the machine is in the account");
    assert_eq!(kept.id(), &account());
    assert_eq!(kept.profile(), Some(&signed_in.profile));
    assert_eq!(kept.device(), None, "no device is registered yet");
    let (access, refresh, expires) = tokens_of(&kept);
    assert!(access.contains('.'));
    assert!(machine
        .fake
        .seen(|seen| seen.live_refresh.contains(&refresh)));
    assert!(expires >= now() + 800);

    let pushed = machine.fake.seen(|seen| seen.pushed[0].clone());
    assert_eq!(pushed["scope"], SCOPES);
    assert_eq!(pushed["code_challenge_method"], "S256");
    assert_eq!(pushed["code_challenge"].len(), 43);
    assert!(pushed["state"].len() >= 43 && pushed["nonce"].len() >= 43);
    assert_ne!(pushed["state"], pushed["nonce"]);
    for absent in [
        "resource",
        "max_age",
        "device_token",
        "only_account",
        "client_secret",
    ] {
        assert!(!pushed.contains_key(absent), "{absent} was sent");
    }
    let redirect = Url::parse(&pushed["redirect_uri"]).unwrap();
    assert_eq!(redirect.host_str(), Some("127.0.0.1"));
    assert_ne!(redirect.port(), Some(80));
    assert_eq!(redirect.path(), "/callback");
}

#[test]
fn the_pushed_request_carries_max_age_and_the_device_hint() {
    let machine = Machine::new();
    let client = machine.client();
    let options = SignInOptions {
        max_age: Some(0),
        device_token: Some(Zeroizing::new("held-access-token".into())),
        only_account: None,
    };

    let mut browser = None;
    client
        .sign_in(&options, &Cancel::new(), |link| {
            browser = Some(browse(link))
        })
        .unwrap();
    browser.unwrap().join().unwrap();

    let pushed = machine.fake.seen(|seen| seen.pushed[0].clone());
    assert_eq!(pushed["max_age"], "0");
    assert_eq!(pushed["device_token"], "held-access-token");
}

#[test]
fn a_sign_in_for_another_account_than_asked_keeps_nothing() {
    let machine = Machine::new();
    let client = machine.client();
    let options = SignInOptions {
        max_age: Some(0),
        only_account: Some(Id::from([9; 16])),
        ..SignInOptions::default()
    };

    let mut browser = None;
    let signed = client.sign_in(&options, &Cancel::new(), |link| {
        browser = Some(browse(link))
    });
    browser.unwrap().join().unwrap();

    assert_eq!(signed, Err(Error::OtherAccount));
    assert!(machine.kept().is_none(), "nothing of the sign-in is kept");
    assert_eq!(machine.fake.seen(|seen| seen.revoked.len()), 1);
}

#[test]
fn a_sign_in_for_the_account_asked_is_kept() {
    let machine = Machine::new();
    let client = machine.client();
    let options = SignInOptions {
        only_account: Some(account()),
        ..SignInOptions::default()
    };

    let mut browser = None;
    let signed = client
        .sign_in(&options, &Cancel::new(), |link| {
            browser = Some(browse(link))
        })
        .unwrap();
    browser.unwrap().join().unwrap();

    assert_eq!(signed.account, account());
    assert!(machine.kept().is_some());
}

#[test]
fn a_named_sign_in_sends_the_account_it_is_for() {
    let machine = Machine::new();
    let client = machine.client();
    let options = SignInOptions {
        only_account: Some(account()),
        ..SignInOptions::default()
    };

    let mut browser = None;
    client
        .sign_in(&options, &Cancel::new(), |link| {
            browser = Some(browse(link))
        })
        .unwrap();
    browser.unwrap().join().unwrap();

    let pushed = machine.fake.seen(|seen| seen.pushed[0].clone());
    assert_eq!(pushed["only_account"], account().to_string());
}

#[test]
fn a_named_sign_in_by_a_github_user_with_no_account_is_another_account() {
    let machine = Machine::new();
    let client = machine.client();
    machine.fake.set(|b| b.no_account = true);
    let options = SignInOptions {
        max_age: Some(0),
        only_account: Some(account()),
        ..SignInOptions::default()
    };

    let mut browser = None;
    let signed = client.sign_in(&options, &Cancel::new(), |link| {
        browser = Some(browse(link))
    });
    let landed = browser.unwrap().join().unwrap();

    assert_eq!(signed, Err(Error::OtherAccount));
    assert_eq!(landed.location, Some(machine.page("unchanged")));
    assert!(machine.kept().is_none(), "nothing of the sign-in is kept");
    assert_eq!(machine.fake.seen(|seen| seen.codes.len()), 0);
}

#[test]
fn every_error_of_a_named_sign_in_is_sent_to_unchanged() {
    for error in ["access_denied", "server_error", "login_required"] {
        let machine = Machine::new();
        machine.fake.set(|b| b.authorize_error = Some(error));
        let client = machine.client();
        let options = SignInOptions {
            only_account: Some(account()),
            ..SignInOptions::default()
        };

        let mut browser = None;
        let result = client.sign_in(&options, &Cancel::new(), |link| {
            browser = Some(browse(link))
        });

        assert!(result.is_err(), "{error}");
        let landed = browser.unwrap().join().unwrap();
        assert_eq!(landed.location, Some(machine.page("unchanged")), "{error}");
        assert!(machine.kept().is_none());
    }
}

#[test]
fn the_errors_of_a_sign_in_that_names_none_are_sent_to_cancelled() {
    for error in ["access_denied", "no_account", "server_error"] {
        let machine = Machine::new();
        machine.fake.set(|b| b.authorize_error = Some(error));
        let client = machine.client();

        let mut browser = None;
        let result = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
            browser = Some(browse(link))
        });

        assert!(result.is_err(), "{error}");
        let landed = browser.unwrap().join().unwrap();
        assert_eq!(landed.location, Some(machine.page("cancelled")), "{error}");
    }
}

#[test]
fn no_account_for_a_sign_in_that_names_none_stays_a_refusal() {
    let machine = Machine::new();
    let client = machine.client();
    machine.fake.set(|b| b.authorize_error = Some("no_account"));

    let mut browser = None;
    let signed = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
        browser = Some(browse(link))
    });
    browser.unwrap().join().unwrap();

    assert_eq!(signed, Err(Error::Refused("no_account".into())));
    assert!(machine.kept().is_none());
}

#[test]
fn a_callback_with_another_state_does_not_end_the_wait() {
    let machine = Machine::new();
    let client = machine.client();

    let mut browser = None;
    let signed_in = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
        let link = link.to_string();
        browser = Some(thread::spawn(move || {
            let back = callback_for(&link);
            let mut wrong = Url::parse(&back).unwrap();
            let pairs: Vec<(String, String)> = wrong
                .query_pairs()
                .map(|(name, value)| match &*name {
                    "state" => (name.into_owned(), "another".to_string()),
                    _ => (name.into_owned(), value.into_owned()),
                })
                .collect();
            wrong.query_pairs_mut().clear().extend_pairs(pairs);
            let refused = get(wrong.as_str());
            (refused, get(&back))
        }));
    });

    let (refused, landed) = browser.unwrap().join().unwrap();
    assert_eq!(refused.status, 400);
    assert_eq!(landed.location, Some(machine.page("signed-in")));
    assert_eq!(signed_in.unwrap().account, account());
}

#[test]
fn stray_requests_do_not_end_the_wait() {
    let machine = Machine::new();
    let client = machine.client();
    let issuer = machine.fake.issuer.clone();

    let mut browser = None;
    let signed_in = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
        let link = link.to_string();
        browser = Some(thread::spawn(move || {
            let back = Url::parse(&callback_for(&link)).unwrap();
            let address = format!("127.0.0.1:{}", back.port().unwrap());
            let query = back.query().unwrap().to_string();
            // The callback with its parameters changed as `edit` says.
            let edited = |edit: &dyn Fn(&str, String) -> Option<String>| {
                let pairs: Vec<(String, String)> = back
                    .query_pairs()
                    .filter_map(|(name, value)| {
                        edit(&name, value.into_owned()).map(|value| (name.into_owned(), value))
                    })
                    .collect();
                let mut url = back.clone();
                url.query_pairs_mut().clear().extend_pairs(pairs);
                url.query().unwrap().to_string()
            };

            // A connection that sends nothing holds nothing up.
            let _idle = TcpStream::connect(&address).unwrap();
            let raw = |text: String| {
                let answered = exchange(&address, text.as_bytes());
                if answered.status == 400 {
                    assert_eq!(answered.body, loopback::NOT_TAKEN);
                }
                answered.status
            };
            let host = format!("Host: {address}\r\n");
            let at = |query: String| raw(format!("GET /callback?{query} HTTP/1.1\r\n{host}\r\n"));
            let statuses = vec![
                raw(format!("GET / HTTP/1.1\r\n{host}\r\n")),
                raw(format!("GET /favicon.ico HTTP/1.1\r\n{host}\r\n")),
                raw(format!(
                    "POST /callback?{query} HTTP/1.1\r\n{host}Content-Length: 0\r\n\r\n"
                )),
                raw("hello\r\n\r\n".into()),
                // A head over the limit, though it is the callback awaited.
                raw(format!(
                    "GET /callback?{query} HTTP/1.1\r\n{host}X: {}\r\n\r\n",
                    "a".repeat(loopback::HEAD_LIMIT)
                )),
                // The callback awaited, sent to another name for this
                // machine, to no name, or to two.
                raw(format!(
                    "GET /callback?{query} HTTP/1.1\r\nHost: localhost:{}\r\n\r\n",
                    back.port().unwrap()
                )),
                raw(format!(
                    "GET /callback?{query} HTTP/1.1\r\nHost: rebound.example\r\n\r\n"
                )),
                raw(format!("GET /callback?{query} HTTP/1.1\r\n\r\n")),
                raw(format!(
                    "GET /callback?{query} HTTP/1.1\r\n{host}{host}\r\n"
                )),
                at(edited(&|name, value| (name != "code").then_some(value))),
                at(format!(
                    "{query}&{}",
                    edited(&|name, value| (name == "state").then_some(value))
                )),
                at(edited(&|name, value| match name {
                    "iss" => Some("https://elsewhere.example/".into()),
                    _ => Some(value),
                })),
                at(edited(&|name, value| (name != "iss").then_some(value))),
            ];

            (statuses, get(back.as_str()))
        }));
    });

    let (statuses, landed) = browser.unwrap().join().unwrap();
    assert_eq!(
        statuses,
        [404, 404, 404, 400, 400, 400, 400, 400, 400, 400, 400, 400, 400]
    );
    assert_eq!(landed.location, Some(format!("{issuer}signed-in")));
    assert_eq!(signed_in.unwrap().account, account());
}

#[test]
fn access_denied_ends_the_sign_in_as_cancelled() {
    let machine = Machine::new();
    machine
        .fake
        .set(|b| b.authorize_error = Some("access_denied"));
    let client = machine.client();

    let mut browser = None;
    let result = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
        browser = Some(browse(link))
    });

    assert_eq!(result.unwrap_err(), Error::Cancelled);
    let landed = browser.unwrap().join().unwrap();
    assert_eq!(landed.location, Some(machine.page("cancelled")));
    assert!(machine.kept().is_none());
}

#[test]
fn the_wait_ends_when_the_link_expires() {
    let machine = Machine::new();
    machine.fake.set(|b| b.request_lifetime = 1);
    let client = machine.client();

    let started = Instant::now();
    let result = client.sign_in(&SignInOptions::default(), &Cancel::new(), |_| {});

    assert_eq!(result.unwrap_err(), Error::Expired);
    let waited = started.elapsed();
    assert!(waited >= Duration::from_secs(1) && waited < Duration::from_secs(10));
}

#[test]
fn the_caller_can_cancel_the_wait() {
    let machine = Machine::new();
    let client = machine.client();
    let cancel = Cancel::new();

    let result = client.sign_in(&SignInOptions::default(), &cancel, |_| {
        let cancel = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            cancel.cancel();
        });
    });

    assert_eq!(result.unwrap_err(), Error::Cancelled);
}

#[test]
fn a_late_callback_is_sent_to_not_waiting() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);

    let late = get(&format!("{}?code=late&state=late", machine.redirect_uri()));
    assert_eq!(late.status, 302);
    assert_eq!(late.location, Some(machine.page("not-waiting")));

    let machine = Machine::new();
    machine.fake.set(|b| b.request_lifetime = 1);
    let client = machine.client();
    let mut link = None;
    let expired = client.sign_in(&SignInOptions::default(), &Cancel::new(), |opened| {
        link = Some(opened.to_string())
    });
    assert_eq!(expired.unwrap_err(), Error::Expired);
    let late = get(&callback_for(&link.unwrap()));
    assert_eq!(late.location, Some(machine.page("not-waiting")));
}

#[test]
fn an_id_token_for_another_sign_in_issuer_or_client_is_refused() {
    let cases: [(&str, Value); 6] = [
        ("nonce", json!("another")),
        ("azp", json!("someone-else")),
        ("iss", json!("https://elsewhere.example/")),
        ("aud", json!("someone-else")),
        ("aud", json!([CLIENT_ID, "someone-else"])),
        ("exp", json!(1_000_000)),
    ];
    for (claim, value) in cases {
        let machine = Machine::new();
        machine.fake.set(|b| {
            b.id_claims.insert(claim.to_string(), value.clone());
        });
        let client = machine.client();

        let mut browser = None;
        let result = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
            browser = Some(browse(link))
        });
        browser.unwrap().join().unwrap();

        assert!(
            matches!(result, Err(Error::Invalid(_))),
            "{claim} = {value} gave {result:?}"
        );
        assert!(machine.kept().is_none(), "{claim} = {value} was kept");
    }
}

#[test]
fn a_discovery_document_naming_another_origin_or_issuer_is_refused() {
    let cases: [(&str, String); 5] = [
        ("token_endpoint", "http://127.0.0.2:9/connect/token".into()),
        (
            "pushed_authorization_request_endpoint",
            "https://elsewhere.example/connect/par".into(),
        ),
        (
            "authorization_endpoint",
            "http://localhost/connect/authorize".into(),
        ),
        ("revocation_endpoint", "not a url".into()),
        ("issuer", "https://elsewhere.example/".into()),
    ];
    for (field, value) in cases {
        let machine = Machine::new();
        machine.fake.set(|b| {
            b.discovery.insert(field.to_string(), json!(value));
        });
        let client = machine.client();

        let result = client.sign_in(&SignInOptions::default(), &Cancel::new(), |_| {
            panic!("no link is opened")
        });

        assert!(
            matches!(result, Err(Error::Invalid(_))),
            "{field} = {value} gave {result:?}"
        );
        assert!(machine.fake.seen(|seen| seen.pushed.is_empty()));
    }
}

#[test]
fn only_an_https_or_loopback_issuer_is_taken() {
    let store = || AccountStore::new(MemoryKeychain::default(), Scratch::new("issuer").path());
    for good in [
        DEFAULT_ISSUER,
        "http://127.0.0.1:8080/",
        "http://[::1]:8080/",
    ] {
        assert!(Client::new(good, Ureq::new(), store()).is_ok(), "{good}");
    }
    for bad in [
        "http://chord.elva.land/",
        "http://localhost:8080/",
        "ftp://chord.elva.land/",
        "https://chord.elva.land/?x=1",
        "chord.elva.land",
    ] {
        assert!(
            matches!(
                Client::new(bad, Ureq::new(), store()),
                Err(Error::Address(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn the_configured_issuer_is_the_production_one_by_default() {
    if std::env::var_os(ISSUER_VARIABLE).is_none() {
        assert_eq!(configured_issuer(), "https://chord.elva.land/");
    }
}

// Keeping the tokens fresh.

#[test]
fn a_fresh_access_token_is_handed_out_as_kept() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    let (access, _, _) = tokens_of(&machine.kept().unwrap());

    assert_eq!(*client.access_token().unwrap(), access);
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 0);
}

#[test]
fn two_callers_at_once_make_one_refresh() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    machine.age_tokens();
    machine
        .fake
        .set(|b| b.refresh_delay = Duration::from_millis(300));
    let (old, _, _) = tokens_of(&machine.kept().unwrap());

    // Two clients over stores of their own, as in two processes, and two
    // threads on one of them.
    let (first, second) = (Arc::new(machine.client()), Arc::new(machine.client()));
    let start = Arc::new(Barrier::new(3));
    let callers: Vec<_> = [first.clone(), first, second]
        .into_iter()
        .map(|client| {
            let start = start.clone();
            thread::spawn(move || {
                start.wait();
                client.access_token().unwrap()
            })
        })
        .collect();
    let handed: Vec<_> = callers.into_iter().map(|c| c.join().unwrap()).collect();

    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1);
    assert_ne!(*handed[0], old);
    assert!(handed.iter().all(|token| *token == handed[0]));
    let (access, _, expires) = tokens_of(&machine.kept().unwrap());
    assert_eq!(access, *handed[0]);
    assert!(expires >= now() + 800);
}

#[test]
fn a_refresh_that_finds_the_token_already_replaced_uses_it() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    machine.age_tokens();
    let client = machine.client_racing(|kept| {
        let fresh = Tokens::new(
            copy("replaced-access"),
            now() + 900,
            copy("replaced-refresh"),
        );
        kept.set_tokens(fresh);
    });

    assert_eq!(*client.access_token().unwrap(), "replaced-access");
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 0);
    assert_eq!(tokens_of(&machine.kept().unwrap()).1, "replaced-refresh");
}

#[test]
fn a_token_the_api_refused_is_renewed_though_fresh() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    let (stale, _, _) = tokens_of(&machine.kept().unwrap());

    let renewed = client.renew_access_token(&stale).unwrap();

    assert_ne!(*renewed, stale);
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1);
    assert_eq!(tokens_of(&machine.kept().unwrap()).0, *renewed);
    // Another caller that held the same stale token gets the renewed one
    // without a second refresh.
    assert_eq!(*client.renew_access_token(&stale).unwrap(), *renewed);
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1);
}

#[test]
fn a_renewal_that_finds_the_token_already_replaced_uses_it() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    let (stale, _, _) = tokens_of(&machine.kept().unwrap());
    let client = machine.client_racing(|kept| {
        let fresh = Tokens::new(
            copy("replaced-access"),
            now() + 900,
            copy("replaced-refresh"),
        );
        kept.set_tokens(fresh);
    });

    assert_eq!(
        *client.renew_access_token(&stale).unwrap(),
        "replaced-access"
    );
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 0);
}

#[test]
fn invalid_grant_drops_the_session_and_keeps_the_account_key() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine
        .store()
        .update(&account(), |kept| {
            kept.set_key(AccountKey::from_bytes(&mut [3; 16]));
            kept.set_device(
                device(),
                DeviceKeys::from_secrets(&DeviceSecrets::filled(0x11, 0x22, 0x23)),
            );
            let keys =
                EpochKeys::from_keys(vec![EpochKey::from_bytes(1, &mut [0x41; 32])]).unwrap();
            kept.set_chain(
                ChainEnd {
                    epoch: 1,
                    aspk: SigningPublicKey {
                        ed25519: Fixed::from([0x33; 32]),
                        ml_dsa_65: Fixed::from([0x33; 1952]),
                    },
                },
                keys,
            )
        })
        .unwrap();
    machine.age_tokens();
    machine
        .fake
        .set(|b| b.refresh = RefreshAnswer::InvalidGrant);

    assert_eq!(client.access_token().unwrap_err(), Error::SignedOut);

    let kept = machine.kept().expect("the machine stays in the account");
    assert!(kept.tokens().is_none());
    assert!(kept.device_keys().is_none());
    assert!(kept.key().is_some());
    assert!(kept.trusted().is_some());
    assert!(kept.epoch_keys().is_some());
    assert_eq!(kept.highest_seen(), 1);
    assert_eq!(kept.device(), Some(&device()));
    assert_eq!(kept.profile().unwrap().login.as_deref(), Some("octocat"));
    assert_eq!(client.access_token().unwrap_err(), Error::NotSignedIn);
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1);
}

#[test]
fn a_refresh_that_gets_no_answer_changes_nothing() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    machine.age_tokens();
    let before = tokens_of(&machine.kept().unwrap());

    machine.fake.set(|b| b.refresh = RefreshAnswer::Unavailable);
    let unavailable = machine.client().access_token().unwrap_err();
    assert_eq!(unavailable, Error::Status(503));
    assert_eq!(tokens_of(&machine.kept().unwrap()), before);

    let unreachable = machine
        .client_over(Intercept::new(|request| {
            request
                .url
                .ends_with("/connect/token")
                .then(|| Err(Failure("connection refused".into())))
        }))
        .access_token()
        .unwrap_err();
    assert!(matches!(unreachable, Error::Network(_)), "{unreachable:?}");
    assert_eq!(tokens_of(&machine.kept().unwrap()), before);

    for error in [unavailable, unreachable] {
        let text = format!("{error} {error:?}");
        assert!(!text.contains(&before.0) && !text.contains(&before.1));
    }
}

// Signing out.

#[test]
fn signing_out_revokes_the_refresh_token_and_wipes_the_keychain() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    let (_, refresh, _) = tokens_of(&machine.kept().unwrap());

    assert_eq!(
        client.sign_out(UnkeptKey::Refuse).unwrap(),
        SignedOut {
            revoked: true,
            removed: false
        }
    );

    assert_eq!(machine.fake.seen(|seen| seen.revoked.clone()), [refresh]);
    assert!(machine.keychain.items().is_empty());
    assert_eq!(client.access_token().unwrap_err(), Error::NotSignedIn);
}

#[test]
fn signing_out_offline_still_wipes_the_keychain() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    let client = machine.client_over(Intercept::new(|request| {
        request
            .url
            .ends_with("/connect/revoke")
            .then(|| Err(Failure("connection refused".into())))
    }));

    assert_eq!(
        client.sign_out(UnkeptKey::Refuse).unwrap(),
        SignedOut {
            revoked: false,
            removed: false
        }
    );

    assert!(machine.fake.seen(|seen| seen.revoked.is_empty()));
    assert!(machine.keychain.items().is_empty());
}

#[test]
fn signing_out_wipes_the_keychain_when_the_record_cannot_be_read() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine
        .store()
        .update(&account(), |kept| {
            kept.set_key(AccountKey::from_bytes(&mut [3; 16]));
            Ok(())
        })
        .unwrap();
    let head: String = account()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    machine
        .keychain
        .tamper(&head, Some(b"not a record".to_vec()));
    assert!(machine.store().load().is_err());

    assert_eq!(
        client.sign_out(UnkeptKey::Refuse).unwrap(),
        SignedOut {
            revoked: false,
            removed: false
        }
    );

    assert!(machine.keychain.items().is_empty());
    assert!(machine.fake.seen(|seen| seen.revoked.is_empty()));
    assert_eq!(client.access_token().unwrap_err(), Error::NotSignedIn);
}

#[test]
fn signing_out_is_refused_while_the_account_key_may_be_the_only_copy() {
    let unshown = |kept: &mut Account| {
        kept.set_key(AccountKey::from_bytes(&mut [3; 16]));
        kept.set_key_unshown(true);
    };
    let pending = |kept: &mut Account| {
        kept.set_pending_keys(PendingKeys {
            key: AccountKey::from_bytes(&mut [4; 16]),
            epoch_key: EpochKey::from_bytes(1, &mut [5; 32]),
            device_keys: DeviceKeys::from_secrets(&DeviceSecrets::filled(6, 7, 8)),
            device: Id::from([8; 16]),
        });
    };
    for state in [&unshown as &dyn Fn(&mut Account), &pending] {
        let machine = Machine::new();
        let client = machine.client();
        machine.signed_in(&client);
        machine
            .store()
            .update(&account(), |kept| {
                state(kept);
                Ok(())
            })
            .unwrap();
        let before = machine.keychain.items();

        assert_eq!(
            client.sign_out(UnkeptKey::Refuse).unwrap_err(),
            Error::KeyNotKept
        );
        assert_eq!(machine.keychain.items(), before);
        assert!(machine.fake.seen(|seen| seen.revoked.is_empty()));
        assert!(client.access_token().is_ok());

        assert_eq!(
            client.sign_out(UnkeptKey::Delete).unwrap(),
            SignedOut {
                revoked: true,
                removed: false
            }
        );
        assert!(machine.keychain.items().is_empty());
    }
}

#[test]
fn signing_out_goes_ahead_once_the_key_is_kept() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine
        .store()
        .update(&account(), |kept| {
            kept.set_key(AccountKey::from_bytes(&mut [3; 16]));
            kept.set_key_unshown(false);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        client.sign_out(UnkeptKey::Refuse).unwrap(),
        SignedOut {
            revoked: true,
            removed: false
        }
    );
    assert!(machine.keychain.items().is_empty());
}

#[test]
fn a_callback_with_a_long_head_is_taken() {
    let machine = Machine::new();
    let client = machine.client();

    let mut browser = None;
    let signed_in = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
        let link = link.to_string();
        browser = Some(thread::spawn(move || {
            let back = Url::parse(&callback_for(&link)).unwrap();
            let address = format!("127.0.0.1:{}", back.port().unwrap());
            // The cookies a browser holds for 127.0.0.1 from other local
            // servers come with the callback.
            let cookie = format!("session={}", "c".repeat(24 * 1024));
            let head = format!(
                "GET /callback?{} HTTP/1.1\r\nHost: {address}\r\nCookie: {cookie}\r\n\r\n",
                back.query().unwrap()
            );
            exchange(&address, head.as_bytes())
        }));
    });

    let landed = browser.unwrap().join().unwrap();
    assert_eq!(landed.location, Some(machine.page("signed-in")));
    assert_eq!(signed_in.unwrap().account, account());
}

#[test]
fn an_issuer_configured_without_its_slash_is_the_same_issuer() {
    let machine = Machine::new();
    let written = machine
        .fake
        .issuer
        .trim_end_matches('/')
        .replace("http://", "HTTP://");
    let client = Client::new(&written, Ureq::new(), machine.store()).unwrap();

    assert_eq!(client.issuer(), machine.fake.issuer);
    assert_eq!(machine.signed_in(&client).account, account());
}

#[test]
fn an_error_callback_without_iss_does_not_end_the_wait() {
    let machine = Machine::new();
    machine
        .fake
        .set(|b| b.authorize_error = Some("access_denied"));
    let client = machine.client();

    let mut browser = None;
    let result = client.sign_in(&SignInOptions::default(), &Cancel::new(), |link| {
        let link = link.to_string();
        browser = Some(thread::spawn(move || {
            let back = Url::parse(&callback_for(&link)).unwrap();
            let mut without = back.clone();
            let pairs: Vec<(String, String)> = back
                .query_pairs()
                .filter(|(name, _)| name != "iss")
                .map(|(name, value)| (name.into_owned(), value.into_owned()))
                .collect();
            without.query_pairs_mut().clear().extend_pairs(pairs);
            (get(without.as_str()), get(back.as_str()))
        }));
    });

    let (refused, landed) = browser.unwrap().join().unwrap();
    assert_eq!(refused.status, 400);
    assert_eq!(landed.location, Some(machine.page("cancelled")));
    assert_eq!(result.unwrap_err(), Error::Cancelled);
}

#[test]
fn an_expiry_past_the_clock_s_end_is_kept_as_the_end() {
    let machine = Machine::new();
    machine.fake.set(|b| b.expires_in = u64::MAX);
    let client = machine.client();

    machine.signed_in(&client);
    assert_eq!(tokens_of(&machine.kept().unwrap()).2, u64::MAX);

    machine.age_tokens();
    client.access_token().unwrap();
    assert_eq!(tokens_of(&machine.kept().unwrap()).2, u64::MAX);
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1);
}

#[test]
fn a_refreshed_token_for_another_account_or_device_is_not_kept() {
    let other = Id::from([9; 16]).to_string();
    for claim in ["sub", "did"] {
        let machine = Machine::new();
        let client = machine.client();
        machine.signed_in(&client);
        machine.age_tokens();
        let before = tokens_of(&machine.kept().unwrap());
        machine.fake.set(|b| {
            b.access_claims.insert(claim.to_string(), json!(other));
        });

        let refused = client.access_token().unwrap_err();

        assert!(matches!(refused, Error::Invalid(_)), "{claim}: {refused:?}");
        assert_eq!(tokens_of(&machine.kept().unwrap()), before, "{claim}");
        assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1, "{claim}");
        assert_eq!(
            logged(&machine),
            [(1, "rotated_not_kept".to_string())],
            "{claim}"
        );
    }
}

#[test]
fn signing_in_again_revokes_the_replaced_token_and_keeps_the_key_and_device() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine
        .store()
        .update(&account(), |kept| {
            kept.set_key(AccountKey::from_bytes(&mut [3; 16]));
            kept.set_device(
                device(),
                DeviceKeys::from_secrets(&DeviceSecrets::filled(0x11, 0x22, 0x23)),
            );
            Ok(())
        })
        .unwrap();
    let (_, first, _) = tokens_of(&machine.kept().unwrap());

    machine.signed_in(&client);

    let kept = machine.kept().unwrap();
    let (_, second, _) = tokens_of(&kept);
    assert_ne!(second, first);
    assert_eq!(machine.fake.seen(|seen| seen.revoked.clone()), [first]);
    assert!(machine
        .fake
        .seen(|seen| seen.live_refresh.contains(&second)));
    assert!(kept.key().is_some());
    assert_eq!(kept.device(), Some(&device()));
    assert!(kept.device_keys().is_some());
}

#[test]
fn a_replaced_token_the_issuer_does_not_take_back_does_not_fail_the_sign_in() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    let client = machine.client_over(Intercept::new(|request| {
        request
            .url
            .ends_with("/connect/revoke")
            .then(|| Err(Failure("connection refused".into())))
    }));

    assert_eq!(machine.signed_in(&client).account, account());
    assert!(machine.fake.seen(|seen| seen.revoked.is_empty()));
    assert!(machine.kept().unwrap().tokens().is_some());
}

#[test]
fn a_refresh_refused_otherwise_or_garbled_changes_nothing() {
    for (answer, expected) in [
        (
            RefreshAnswer::InvalidClient,
            Error::Refused("invalid_client".into()),
        ),
        (
            RefreshAnswer::Garbled,
            Error::Invalid("a token answer that does not parse"),
        ),
    ] {
        let machine = Machine::new();
        let client = machine.client();
        machine.signed_in(&client);
        machine.age_tokens();
        let before = machine.kept().unwrap();
        machine.fake.set(|b| b.refresh = answer);

        assert_eq!(client.access_token().unwrap_err(), expected);

        let kept = machine.kept().unwrap();
        assert_eq!(tokens_of(&kept), tokens_of(&before), "{expected:?}");
        assert_eq!(kept.profile(), before.profile(), "{expected:?}");
    }
}

#[test]
fn a_session_dropped_while_waiting_for_the_lock_is_not_refreshed() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    machine.age_tokens();
    let client = machine.client_racing(Account::drop_session);

    assert_eq!(client.access_token().unwrap_err(), Error::NotSignedIn);
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 0);
    assert!(machine.kept().unwrap().tokens().is_none());
}

#[test]
fn signing_in_to_a_second_account_leaves_the_first_as_it_was() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine
        .store()
        .update(&account(), |kept| {
            kept.set_key(AccountKey::from_bytes(&mut [3; 16]));
            Ok(())
        })
        .unwrap();
    let first = tokens_of(&machine.kept().unwrap());
    let second = Id::from([9; 16]);
    machine.fake.set(|b| b.subject = second);

    let signed_in = machine.signed_in(&client);

    assert_eq!(signed_in.account, second);
    let kept = machine.kept().unwrap();
    assert_eq!(kept.id(), &second);
    assert!(kept.key().is_none());
    let left = machine.store().account(&account()).unwrap().unwrap();
    assert!(left.key().is_some());
    assert_eq!(tokens_of(&left), first);
    assert!(machine.fake.seen(|seen| seen.revoked.is_empty()));
}

// A refresh around sleep and lost answers.

/// The refresh token each request to the token endpoint carried.
fn presented(request: &Request) -> String {
    let body = request
        .body
        .as_deref()
        .map(|b| b.to_vec())
        .unwrap_or_default();
    url::form_urlencoded::parse(&body)
        .find(|(key, _)| key == "refresh_token")
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

/// The refresh log's lines, as attempt, 0 when there is none, and outcome.
fn logged(machine: &Machine) -> Vec<(u64, String)> {
    let text = std::fs::read_to_string(refreshes::path(machine.home.path())).unwrap_or_default();
    text.lines()
        .map(|line| {
            let line: Value = serde_json::from_str(line).unwrap();
            assert!(line["at"].as_u64().is_some_and(|at| at > 0));
            (
                line["attempt"].as_u64().unwrap_or(0),
                line["outcome"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn a_refresh_whose_answer_is_lost_is_made_again_at_once_with_the_same_token() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    machine.age_tokens();
    machine.fake.set(|b| b.reuse_leeway = true);
    let (_, spent, _) = tokens_of(&machine.kept().unwrap());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let heard = sent.clone();
    let client = machine.client_over(Intercept::new(move |request| {
        if !request.url.ends_with("/connect/token") {
            return None;
        }
        let mut sent = heard.lock().unwrap();
        sent.push(presented(request));
        if sent.len() > 1 {
            return None;
        }
        // The issuer takes the token and rotates it; its answer is lost.
        Ureq::new().send(request).unwrap();
        Some(Err(Failure("connection reset".into())))
    }));

    let access = client.access_token().unwrap();

    assert_eq!(*sent.lock().unwrap(), [spent.clone(), spent.clone()]);
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 2);
    let (kept_access, kept_refresh, _) = tokens_of(&machine.kept().unwrap());
    assert_eq!(kept_access, *access);
    assert_ne!(kept_refresh, spent);
    assert_eq!(
        logged(&machine),
        [(1, "network".to_string()), (2, "rotated".to_string())]
    );
    let log = std::fs::read_to_string(refreshes::path(machine.home.path())).unwrap();
    assert!(!log.contains(&spent) && !log.contains(&kept_refresh) && !log.contains(&*access));
}

#[test]
fn a_refresh_is_made_again_once_only() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    machine.age_tokens();
    let before = tokens_of(&machine.kept().unwrap());
    let sent = Arc::new(Mutex::new(0));
    let heard = sent.clone();
    let client = machine.client_over(Intercept::new(move |request| {
        request.url.ends_with("/connect/token").then(|| {
            *heard.lock().unwrap() += 1;
            Err(Failure("connection refused".into()))
        })
    }));

    assert!(matches!(client.access_token(), Err(Error::Network(_))));

    assert_eq!(*sent.lock().unwrap(), 2);
    assert_eq!(tokens_of(&machine.kept().unwrap()), before);
    assert_eq!(
        logged(&machine),
        [(1, "network".to_string()), (2, "network".to_string())]
    );
}

#[test]
fn a_refused_refresh_is_logged_and_not_made_again() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine.age_tokens();
    client.access_token().unwrap();
    machine.age_tokens();
    machine
        .fake
        .set(|b| b.refresh = RefreshAnswer::InvalidGrant);

    assert_eq!(client.access_token().unwrap_err(), Error::SignedOut);

    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 2);
    assert_eq!(
        logged(&machine),
        [(1, "rotated".to_string()), (1, "invalid_grant".to_string())]
    );
}

#[test]
fn a_refresh_the_issuer_answered_is_not_made_again() {
    for (answer, outcome) in [
        (RefreshAnswer::Unavailable, "status"),
        (RefreshAnswer::InvalidClient, "refused"),
    ] {
        let machine = Machine::new();
        let client = machine.client();
        machine.signed_in(&client);
        machine.age_tokens();
        let before = tokens_of(&machine.kept().unwrap());
        machine.fake.set(|b| b.refresh = answer);

        assert!(client.access_token().is_err());

        assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1, "{outcome}");
        assert_eq!(tokens_of(&machine.kept().unwrap()), before);
        assert_eq!(logged(&machine), [(1, outcome.to_string())]);
    }
}

#[test]
fn a_refresh_is_not_made_again_once_the_system_is_going_to_sleep() {
    let machine = Machine::new();
    machine.signed_in(&machine.client());
    machine.age_tokens();
    let before = tokens_of(&machine.kept().unwrap());
    let store = Arc::new(std::sync::OnceLock::<AccountStore>::new());
    let sent = Arc::new(Mutex::new(0));
    let (heard, sleeper) = (sent.clone(), store.clone());
    let client = machine.client_over(Intercept::new(move |request| {
        request.url.ends_with("/connect/token").then(|| {
            *heard.lock().unwrap() += 1;
            // The sleep comes while the request is under way, and waits
            // for the store this refresh holds no longer than given.
            assert!(!sleeper.get().unwrap().sleeping(Duration::from_millis(10)));
            Err(Failure("connection reset".into()))
        })
    }));
    let _ = store.set(client.store().clone());

    assert!(matches!(client.access_token(), Err(Error::Network(_))));

    assert_eq!(*sent.lock().unwrap(), 1);
    assert_eq!(tokens_of(&machine.kept().unwrap()), before);
    assert_eq!(
        logged(&machine),
        [(1, "network".to_string()), (2, "asleep".to_string())]
    );
}

#[test]
fn a_rotation_that_could_not_be_saved_is_logged() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine.age_tokens();
    machine.keychain.stop_after(Some(0));

    assert!(client.access_token().is_err());

    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1);
    assert_eq!(
        logged(&machine),
        [(1, "rotated".to_string()), (0, "save_failed".to_string())]
    );
}

#[test]
fn no_refresh_starts_while_the_system_is_asleep() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine.age_tokens();
    let before = tokens_of(&machine.kept().unwrap());

    assert!(client.store().sleeping(Duration::from_secs(5)));
    assert!(matches!(client.access_token(), Err(Error::Network(_))));
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 0);
    assert_eq!(tokens_of(&machine.kept().unwrap()), before);
    assert_eq!(logged(&machine), [(1, "asleep".to_string())]);

    client.store().awake();
    client.access_token().unwrap();
    assert_eq!(machine.fake.seen(|seen| seen.refreshes), 1);
}

#[test]
fn going_to_sleep_waits_for_a_refresh_under_way_to_save() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine.age_tokens();
    let (_, spent, _) = tokens_of(&machine.kept().unwrap());
    machine
        .fake
        .set(|b| b.refresh_delay = Duration::from_millis(500));
    let refreshing = {
        let client = client.clone();
        thread::spawn(move || client.access_token().unwrap())
    };
    while machine.fake.seen(|seen| seen.refreshes) == 0 {
        thread::sleep(Duration::from_millis(5));
    }

    assert!(client.store().sleeping(Duration::from_secs(10)));

    // Read through a store of its own, which waits for no one in this
    // process: the rotated token was saved before the sleep went ahead.
    assert_ne!(tokens_of(&machine.kept().unwrap()).1, spent);
    refreshing.join().unwrap();
}

#[test]
fn going_to_sleep_waits_for_a_stuck_call_no_longer_than_it_is_given() {
    let machine = Machine::new();
    let client = machine.client();
    machine.signed_in(&client);
    machine.age_tokens();
    machine
        .fake
        .set(|b| b.refresh_delay = Duration::from_secs(2));
    let refreshing = {
        let client = client.clone();
        thread::spawn(move || client.access_token())
    };
    while machine.fake.seen(|seen| seen.refreshes) == 0 {
        thread::sleep(Duration::from_millis(5));
    }

    let started = Instant::now();
    assert!(!client.store().sleeping(Duration::from_millis(100)));
    assert!(started.elapsed() < Duration::from_secs(1));
    let _ = refreshing.join();
}
