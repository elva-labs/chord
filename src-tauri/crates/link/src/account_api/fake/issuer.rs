//! The issuer beside the fake account's API: discovery, pushed requests,
//! the browser's part of a sign-in, device codes, and the token endpoint.
//! A test sets who signs in, and plays the browser with
//! [`Server::authorize`], or the person answering a device code with
//! [`Issuer::polls`].

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread::{self, JoinHandle};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;

use super::server::{Server, State};
use super::{Scripted, Sent, BASE};
use crate::account_crypto::wire::Id;
use crate::account_signin::device::GRANT_TYPE;
use crate::account_signin::http::Method;
use crate::account_signin::{CLIENT_ID, PHONE_CLIENT_ID, REMOTE_CLIENT_ID, TICKET_GRANT};

/// Who signs in at the fake issuer, as a test sets it.
#[derive(Default)]
pub struct Issuer {
    /// The GitHub login of the next sign-in; `ada` when not set.
    pub login: Option<String>,
    /// The account the next sign-in is for; account 1 when not set.
    pub account: Option<Id>,
    /// The GitHub user who signs in has no account: a pushed request that
    /// names its account is answered with `no_account`, and any other
    /// signs in to the account as usual.
    pub no_account: bool,
    /// The device id given; the hint's when not set and there is one,
    /// otherwise device 9.
    pub device: Option<Id>,
    /// The ID token's `auth_time`, in seconds.
    pub auth_time: Option<u64>,
    /// Refuses every refresh with `invalid_grant`.
    pub refuse_refresh: bool,
    /// The forms of the pushed requests, in order.
    pub pushed: Vec<BTreeMap<String, String>>,
    /// The forms posted to the device authorization endpoint, in order.
    pub device_codes: Vec<BTreeMap<String, String>>,
    /// The forms of the polls with a device code, in order.
    pub device_polls: Vec<BTreeMap<String, String>>,
    /// How each poll with a device code is answered, in order; once they
    /// are spent, every poll is approved.
    pub polls: VecDeque<DevicePoll>,
    /// The `expires_in` of a device code; 600 when not set.
    pub device_lifetime: Option<u64>,
}

/// How the fake issuer answers one poll with a device code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevicePoll {
    /// `authorization_pending`.
    Pending,
    /// `slow_down`.
    SlowDown,
    /// A 429 from the firewall, with no OAuth body.
    TooMany,
    /// `access_denied`.
    Denied,
    /// `expired_token`.
    Expired,
    /// The person approved: tokens.
    Approved,
}

pub(super) fn jwt(claims: &serde_json::Value) -> String {
    format!(
        "e30.{}.sig",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).unwrap())
    )
}

/// The `did` a token carries, read as the issuer reads its hint.
fn did_of(token: &str) -> Option<Id> {
    let payload = token.split('.').nth(1)?;
    let claims: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    claims["did"].as_str()?.parse().ok()
}

fn form(sent: &Sent) -> BTreeMap<String, String> {
    url::form_urlencoded::parse(sent.body.as_deref().unwrap_or_default())
        .into_owned()
        .collect()
}

pub(super) fn ok(body: serde_json::Value) -> Scripted {
    Ok((200, serde_json::to_vec(&body).unwrap()))
}

pub(super) fn invalid_grant() -> Scripted {
    Ok((
        400,
        serde_json::to_vec(&json!({ "error": "invalid_grant" })).unwrap(),
    ))
}

/// An OAuth refusal with `error`.
pub(super) fn refused(error: &str) -> Scripted {
    Ok((400, serde_json::to_vec(&json!({ "error": error })).unwrap()))
}

impl State {
    /// Answers a request to the issuer, or none for one to the API.
    pub(super) fn issue(&mut self, sent: &Sent, path: &str) -> Option<Scripted> {
        let answer = match (sent.method, path) {
            (Method::Get, "/.well-known/openid-configuration") => ok(super::machine::discovery()),
            (Method::Post, "/connect/revoke") => ok(json!({})),
            (Method::Post, "/connect/par") => {
                self.issuer.pushed.push(form(sent));
                ok(json!({
                    "request_uri": format!("urn:fake:{}", self.issuer.pushed.len() - 1),
                    "expires_in": 600,
                }))
            }
            (Method::Post, "/connect/device") => {
                self.issuer.device_codes.push(form(sent));
                ok(json!({
                    "device_code": format!("device-code-{}", self.issuer.device_codes.len() - 1),
                    "user_code": "BCDF-GHJK",
                    "verification_uri": format!("{BASE}/machine"),
                    "expires_in": self.issuer.device_lifetime.unwrap_or(600),
                    "interval": 5,
                }))
            }
            (Method::Post, "/connect/token") => self.token(&form(sent)),
            _ => return None,
        };
        Some(answer)
    }

    fn token(&mut self, form: &BTreeMap<String, String>) -> Scripted {
        let now = crate::account_signin::now();
        let account = self.issuer.account.unwrap_or(Id::from([1; 16]));
        // The phone's client has the ticket grant and no other, and no other
        // client has the ticket grant.
        if form.get("client_id").map(String::as_str) == Some(PHONE_CLIENT_ID)
            || form.get("grant_type").map(String::as_str) == Some(TICKET_GRANT)
        {
            return self.ticket_grant(form);
        }
        match form.get("grant_type").map(String::as_str) {
            Some("refresh_token") => {
                if self.deleted || self.signed_out || self.issuer.refuse_refresh {
                    return invalid_grant();
                }
                let device = form
                    .get("refresh_token")
                    .and_then(|token| token.strip_prefix("refresh-"))
                    .and_then(|did| did.parse().ok())
                    .unwrap_or(Id::from([2; 16]));
                if self.removed.contains(&device) {
                    return invalid_grant();
                }
                ok(json!({
                    "access_token": jwt(&json!({ "sub": account, "did": device, "exp": now + 900 })),
                    "token_type": "Bearer",
                    "expires_in": 900,
                    "refresh_token": format!("refresh-{device}"),
                }))
            }
            Some("authorization_code") => {
                let Some(pushed) = form
                    .get("code")
                    .and_then(|code| code.strip_prefix("code-"))
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| self.issuer.pushed.get(n))
                else {
                    return invalid_grant();
                };
                let device = self
                    .issuer
                    .device
                    .or_else(|| pushed.get("device_token").and_then(|hint| did_of(hint)))
                    .unwrap_or(Id::from([9; 16]));
                let mut id_claims = json!({
                    "iss": format!("{BASE}/"),
                    "sub": account,
                    "aud": CLIENT_ID,
                    "exp": now + 600,
                    "nonce": pushed.get("nonce"),
                    "preferred_username": self.issuer.login.clone().unwrap_or("ada".into()),
                });
                if let Some(at) = self.issuer.auth_time {
                    id_claims["auth_time"] = json!(at);
                }
                ok(json!({
                    "access_token": jwt(&json!({ "sub": account, "did": device, "exp": now + 900 })),
                    "token_type": "Bearer",
                    "expires_in": 900,
                    "refresh_token": format!("refresh-{device}"),
                    "id_token": jwt(&id_claims),
                }))
            }
            Some(GRANT_TYPE) => self.device_poll(form, account, now),
            _ => invalid_grant(),
        }
    }

    fn device_poll(&mut self, form: &BTreeMap<String, String>, account: Id, now: u64) -> Scripted {
        self.issuer.device_polls.push(form.clone());
        let known = form
            .get("device_code")
            .and_then(|code| code.strip_prefix("device-code-"))
            .and_then(|n| n.parse::<usize>().ok())
            .is_some_and(|n| n < self.issuer.device_codes.len());
        if !known {
            return invalid_grant();
        }
        let refused =
            |error: &str| Ok((400, serde_json::to_vec(&json!({ "error": error })).unwrap()));
        match self
            .issuer
            .polls
            .pop_front()
            .unwrap_or(DevicePoll::Approved)
        {
            DevicePoll::Pending => refused("authorization_pending"),
            DevicePoll::SlowDown => refused("slow_down"),
            DevicePoll::TooMany => Ok((429, b"Too Many Requests".to_vec())),
            DevicePoll::Denied => refused("access_denied"),
            DevicePoll::Expired => refused("expired_token"),
            DevicePoll::Approved => {
                let device = self.issuer.device.unwrap_or(Id::from([9; 16]));
                let mut id_claims = json!({
                    "iss": format!("{BASE}/"),
                    "sub": account,
                    "aud": REMOTE_CLIENT_ID,
                    "exp": now + 600,
                    "preferred_username": self.issuer.login.clone().unwrap_or("ada".into()),
                });
                if let Some(at) = self.issuer.auth_time {
                    id_claims["auth_time"] = json!(at);
                }
                ok(json!({
                    "access_token": jwt(&json!({ "sub": account, "did": device, "exp": now + 900 })),
                    "token_type": "Bearer",
                    "expires_in": 900,
                    "refresh_token": format!("refresh-{device}"),
                    "id_token": jwt(&id_claims),
                }))
            }
        }
    }
}

impl Server {
    /// Plays the browser at `link`, the sign-in page a sign-in opened:
    /// sends the loopback its code, `access_denied` when `deny`, or
    /// `no_account` for a request that names its account when
    /// [`Issuer::no_account`] is set.
    pub fn authorize(&self, link: &str, deny: bool) -> JoinHandle<()> {
        let link = url::Url::parse(link).unwrap();
        let n: usize = link
            .query_pairs()
            .find(|(name, _)| name == "request_uri")
            .and_then(|(_, uri)| uri.strip_prefix("urn:fake:").and_then(|n| n.parse().ok()))
            .expect("a pushed request");
        let (pushed, no_account) = {
            let state = self.state();
            (state.issuer.pushed[n].clone(), state.issuer.no_account)
        };
        let mut callback = url::Url::parse(&pushed["redirect_uri"]).unwrap();
        {
            let mut query = callback.query_pairs_mut();
            if deny {
                query.append_pair("error", "access_denied");
            } else if no_account && pushed.contains_key("only_account") {
                query.append_pair("error", "no_account");
            } else {
                query.append_pair("code", &format!("code-{n}"));
            }
            query.append_pair("state", &pushed["state"]);
            query.append_pair("iss", &format!("{BASE}/"));
        }
        thread::spawn(move || {
            let address = format!(
                "{}:{}",
                callback.host_str().unwrap(),
                callback.port().unwrap()
            );
            let mut stream = TcpStream::connect(&address).unwrap();
            let target = format!("{}?{}", callback.path(), callback.query().unwrap());
            write!(
                stream,
                "GET {target} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut answer = Vec::new();
            let _ = stream.read_to_end(&mut answer);
        })
    }
}
