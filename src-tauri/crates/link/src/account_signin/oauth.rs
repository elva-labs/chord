//! The OAuth requests a sign-in makes and their answers: the pushed
//! request, redeeming the code, refreshing, revoking, and the checks on
//! the tokens that come back.

use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::discovery::Endpoints;
use super::http::{Http, Request, Response};
use super::{Error, SignInOptions, LINK_LIFETIME, SCOPES};
use crate::account_crypto::wire::Id;
use crate::account_store::Profile;

/// How far this machine's clock may be ahead of the issuer's when an ID
/// token's expiry is checked.
const CLOCK_LEEWAY: u64 = 5 * 60;

/// The random values of one sign-in.
pub(super) struct Secrets {
    /// Sent with the request and checked on the callback.
    pub state: String,
    /// Sent with the request and checked in the ID token.
    pub nonce: String,
    /// The PKCE verifier, sent only with the code.
    pub verifier: Zeroizing<String>,
}

impl Secrets {
    pub fn new() -> Self {
        Secrets {
            state: random(),
            nonce: random(),
            verifier: Zeroizing::new(random()),
        }
    }

    fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()))
    }
}

/// 32 bytes from the operating system's generator, in base64url. As a PKCE
/// verifier that is 43 characters, the shortest RFC 7636 allows.
fn random() -> String {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *bytes).expect("the operating system's generator gives random bytes");
    URL_SAFE_NO_PAD.encode(*bytes)
}

/// Why the issuer gave no tokens.
pub(super) enum Refusal {
    /// `invalid_grant`: the code or the refresh token is not good, and will
    /// not become good.
    Grant,
    /// Another OAuth error code.
    Other(String),
    /// A status with no OAuth error, such as a 5xx.
    Status(u16),
    Network(String),
    Invalid(&'static str),
}

impl Refusal {
    pub fn into_error(self) -> Error {
        match self {
            Refusal::Grant => Error::Refused("invalid_grant".into()),
            Refusal::Other(code) => Error::Refused(code),
            Refusal::Status(status) => Error::Status(status),
            Refusal::Network(why) => Error::Network(why),
            Refusal::Invalid(what) => Error::Invalid(what),
        }
    }
}

/// The refusal an answer that is not a success carries.
pub(super) fn refusal(response: &Response) -> Refusal {
    #[derive(Deserialize)]
    struct Body {
        error: String,
    }
    if response.status >= 500 {
        return Refusal::Status(response.status);
    }
    match serde_json::from_slice::<Body>(&response.body) {
        Ok(body) if body.error == "invalid_grant" => Refusal::Grant,
        Ok(body) => Refusal::Other(error_code(&body.error)),
        Err(_) => Refusal::Status(response.status),
    }
}

/// An OAuth error code as the issuer sent it, cut to the characters and
/// length a code has, so that it can be shown.
pub(super) fn error_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(64)
        .collect()
}

/// A url-encoded form, which may hold secrets.
pub(super) fn form(pairs: &[(&str, &str)]) -> Zeroizing<String> {
    let mut serializer = url::form_urlencoded::Serializer::new(String::with_capacity(4096));
    serializer.extend_pairs(pairs);
    Zeroizing::new(serializer.finish())
}

pub(super) fn send(http: &dyn Http, request: Request) -> Result<Response, Refusal> {
    http.send(&request)
        .map_err(|failure| Refusal::Network(failure.0.into()))
}

/// A pushed request, as the issuer took it.
pub(super) struct Pushed {
    pub request_uri: String,
    /// How long the `request_uri` lives.
    pub lifetime: Duration,
}

/// Pushes the authorization request of a sign-in.
pub(super) fn push(
    http: &dyn Http,
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    secrets: &Secrets,
    options: &SignInOptions,
) -> Result<Pushed, Error> {
    let challenge = secrets.challenge();
    let max_age = options.max_age.map(|seconds| seconds.to_string());
    let only_account = options.only_account.map(|account| account.to_string());
    let mut pairs = vec![
        ("client_id", client_id),
        ("response_type", "code"),
        ("redirect_uri", redirect_uri),
        ("scope", SCOPES),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("state", secrets.state.as_str()),
        ("nonce", secrets.nonce.as_str()),
    ];
    if let Some(max_age) = &max_age {
        pairs.push(("max_age", max_age));
    }
    if let Some(token) = &options.device_token {
        pairs.push(("device_token", token));
    }
    if let Some(account) = &only_account {
        pairs.push(("only_account", account));
    }
    let response =
        send(http, Request::post(&endpoints.pushed, form(&pairs))).map_err(Refusal::into_error)?;
    if !matches!(response.status, 200 | 201) {
        return Err(refusal(&response).into_error());
    }
    #[derive(Deserialize)]
    struct Body {
        request_uri: String,
        expires_in: Option<u64>,
    }
    let body: Body = serde_json::from_slice(&response.body)
        .map_err(|_| Error::Invalid("a pushed request answer that does not parse"))?;
    Ok(Pushed {
        request_uri: body.request_uri,
        lifetime: body
            .expires_in
            .map(Duration::from_secs)
            .unwrap_or(LINK_LIFETIME),
    })
}

/// What the token endpoint gave.
pub(super) struct TokenAnswer {
    pub access: Zeroizing<String>,
    /// The next refresh token. Without one the one presented stays good.
    pub refresh: Option<Zeroizing<String>>,
    pub id_token: Option<Zeroizing<String>>,
    /// Seconds from when the request was made.
    pub expires_in: u64,
}

pub(super) fn token_answer(response: Response) -> Result<TokenAnswer, Refusal> {
    if response.status != 200 {
        return Err(refusal(&response));
    }
    #[derive(Deserialize)]
    struct Body {
        access_token: String,
        token_type: String,
        expires_in: u64,
        refresh_token: Option<String>,
        id_token: Option<String>,
    }
    let body: Body = serde_json::from_slice(&response.body)
        .map_err(|_| Refusal::Invalid("a token answer that does not parse"))?;
    let answer = TokenAnswer {
        access: Zeroizing::new(body.access_token),
        refresh: body.refresh_token.map(Zeroizing::new),
        id_token: body.id_token.map(Zeroizing::new),
        expires_in: body.expires_in,
    };
    if !body.token_type.eq_ignore_ascii_case("Bearer") {
        return Err(Refusal::Invalid("a token that is not a bearer token"));
    }
    Ok(answer)
}

/// Redeems a sign-in's code with its verifier.
pub(super) fn redeem(
    http: &dyn Http,
    endpoints: &Endpoints,
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    secrets: &Secrets,
) -> Result<TokenAnswer, Refusal> {
    let pairs = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", secrets.verifier.as_str()),
    ];
    token_answer(send(http, Request::post(&endpoints.token, form(&pairs)))?)
}

/// Redeems a refresh token, which the issuer then never takes again.
pub(super) fn refresh(
    http: &dyn Http,
    endpoints: &Endpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenAnswer, Refusal> {
    let pairs = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", refresh_token),
    ];
    token_answer(send(http, Request::post(&endpoints.token, form(&pairs)))?)
}

/// Asks the issuer to take back a refresh token.
pub(super) fn revoke(
    http: &dyn Http,
    endpoints: &Endpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<(), Refusal> {
    let pairs = [
        ("token", refresh_token),
        ("token_type_hint", "refresh_token"),
        ("client_id", client_id),
    ];
    let response = send(http, Request::post(&endpoints.revocation, form(&pairs)))?;
    match response.status {
        200 => Ok(()),
        _ => Err(refusal(&response)),
    }
}

/// What the ID token of a sign-in says.
pub(super) struct IdClaims {
    pub account: Id,
    pub profile: Profile,
    /// When the user signed in at the issuer, in seconds since the epoch.
    pub auth_time: Option<u64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

/// Checks the ID token of a sign-in and reads who signed in from it.
///
/// Its signature is not checked. It comes from the token endpoint, over
/// TLS to the issuer the discovery document was checked against, in answer
/// to the code and its verifier, and OpenID Connect Core 1.0 section
/// 3.1.3.7 lets that TLS server validation stand in for the signature. On a
/// loopback issuer, which only tests use, there is no TLS. The claims are
/// checked as that section asks: the issuer, the audience and authorized
/// party, the expiry, and the nonce this sign-in sent. A sign-in with a
/// device code sends no nonce, and `nonce` is then `None`; its token is
/// redeemed with the device code, which only this machine holds.
pub(super) fn check_id_token(
    token: &str,
    issuer: &str,
    client_id: &str,
    nonce: Option<&str>,
    now: u64,
) -> Result<IdClaims, Error> {
    #[derive(Deserialize)]
    struct Claims {
        iss: String,
        sub: String,
        aud: Audience,
        azp: Option<String>,
        exp: u64,
        auth_time: Option<u64>,
        nonce: Option<String>,
        preferred_username: Option<String>,
        picture: Option<String>,
        name: Option<String>,
    }
    let claims: Claims = payload(token, "an ID token that does not parse")?;
    if claims.iss != issuer {
        return Err(Error::Invalid("an ID token from another issuer"));
    }
    let audiences = match claims.aud {
        Audience::One(audience) => vec![audience],
        Audience::Many(audiences) => audiences,
    };
    // An `azp`, which several audiences need, names this client.
    let azp = claims.azp.as_deref();
    let for_client = audiences.iter().any(|audience| audience == client_id)
        && (audiences.len() == 1 || azp.is_some())
        && azp.is_none_or(|azp| azp == client_id);
    if !for_client {
        return Err(Error::Invalid("an ID token for another client"));
    }
    if claims.exp.saturating_add(CLOCK_LEEWAY) < now {
        return Err(Error::Invalid("an ID token that has expired"));
    }
    if nonce.is_some_and(|nonce| claims.nonce.as_deref() != Some(nonce)) {
        return Err(Error::Invalid("an ID token for another sign-in"));
    }
    let account = claims
        .sub
        .parse()
        .map_err(|_| Error::Invalid("an ID token whose subject is not an account id"))?;
    let shown = |value: Option<String>| value.filter(|value| !value.is_empty());
    Ok(IdClaims {
        account,
        profile: Profile {
            login: shown(claims.preferred_username),
            picture: shown(claims.picture),
            name: shown(claims.name),
        },
        auth_time: claims.auth_time,
    })
}

/// The device id an access token carries. Nothing else is read from it,
/// besides checking that it is for the account the ID token named.
pub(super) fn device_of(access: &str, account: &Id) -> Result<Id, Error> {
    #[derive(Deserialize)]
    struct Claims {
        sub: String,
        did: String,
    }
    let claims: Claims = payload(access, "an access token without a device id")?;
    if claims.sub.parse::<Id>().ok().as_ref() != Some(account) {
        return Err(Error::Invalid("an access token for another account"));
    }
    claims
        .did
        .parse()
        .map_err(|_| Error::Invalid("an access token whose device id is not an id"))
}

/// The claims of a JWT, unverified.
fn payload<T: DeserializeOwned>(token: &str, what: &'static str) -> Result<T, Error> {
    let mut parts = token.split('.');
    let (Some(_header), Some(payload), Some(_signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Error::Invalid(what));
    };
    let bytes = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| Error::Invalid(what))?,
    );
    serde_json::from_slice(&bytes).map_err(|_| Error::Invalid(what))
}
