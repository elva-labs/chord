//! The issuer's address and its discovery document, and the checks on
//! both: the issuer is https, or plain http on a loopback address, and the
//! document names that issuer and puts every endpoint on its origin.

use std::net::IpAddr;

use serde::Deserialize;
use url::{Host, Url};

use super::http::{Http, Request};
use super::loopback::Pages;
use super::Error;

/// Where a sign-in sends each of its requests.
pub(super) struct Endpoints {
    pub authorization: Url,
    pub token: String,
    pub pushed: String,
    pub revocation: String,
    /// The device authorization endpoint (RFC 8628), which a sign-in with
    /// a device code posts to, when the issuer has one.
    pub device: Option<String>,
    /// Whether the issuer names itself in its authorization response
    /// (RFC 9207), so that a callback without `iss` is refused.
    pub iss_in_response: bool,
    /// The issuer's pages the browser is sent to.
    pub pages: Pages,
}

impl Endpoints {
    /// The link the browser opens for a pushed request.
    pub fn authorize_link(&self, client_id: &str, request_uri: &str) -> String {
        let mut link = self.authorization.clone();
        link.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("request_uri", request_uri);
        link.into()
    }
}

/// The issuer's address, parsed, when it is one a sign-in may use.
pub(crate) fn check_issuer(issuer: &str) -> Result<Url, Error> {
    let url = Url::parse(issuer).map_err(|_| Error::Address("it is not a URL".into()))?;
    if url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() {
        return Err(Error::Address(
            "it has a query, a fragment or a user name".into(),
        ));
    }
    match url.scheme() {
        "https" if url.host().is_some() => Ok(url),
        "http" if is_loopback(&url) => Ok(url),
        "http" => Err(Error::Address(
            "plain http is allowed only on a loopback address".into(),
        )),
        _ => Err(Error::Address("it is not an https address".into())),
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(address)) => IpAddr::V4(address).is_loopback(),
        Some(Host::Ipv6(address)) => IpAddr::V6(address).is_loopback(),
        _ => false,
    }
}

#[derive(Deserialize)]
struct Document {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    pushed_authorization_request_endpoint: String,
    revocation_endpoint: String,
    #[serde(default)]
    device_authorization_endpoint: Option<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

/// Fetches the issuer's discovery document and checks it.
pub(super) fn fetch(http: &dyn Http, issuer: &str) -> Result<Endpoints, Error> {
    let issuer_url = check_issuer(issuer)?;
    let address = format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    );
    let response = http
        .send(&Request::get(&address))
        .map_err(|failure| Error::Network(failure.0.into()))?;
    if response.status != 200 {
        return Err(Error::Status(response.status));
    }
    let document: Document = serde_json::from_slice(&response.body)
        .map_err(|_| Error::Invalid("a discovery document without the endpoints sign-in needs"))?;
    if document.issuer != issuer {
        return Err(Error::Invalid("a discovery document for another issuer"));
    }
    let on_origin = |address: &str| -> Result<Url, Error> {
        let url = Url::parse(address).map_err(|_| {
            Error::Invalid("a discovery document with an endpoint that is not a URL")
        })?;
        if url.origin() != issuer_url.origin() || url.fragment().is_some() {
            return Err(Error::Invalid(
                "a discovery document with an endpoint on another origin",
            ));
        }
        Ok(url)
    };
    Ok(Endpoints {
        authorization: on_origin(&document.authorization_endpoint)?,
        token: on_origin(&document.token_endpoint)?.into(),
        pushed: on_origin(&document.pushed_authorization_request_endpoint)?.into(),
        revocation: on_origin(&document.revocation_endpoint)?.into(),
        device: document
            .device_authorization_endpoint
            .as_deref()
            .map(|address| on_origin(address).map(String::from))
            .transpose()?,
        iss_in_response: document.authorization_response_iss_parameter_supported,
        pages: Pages::new(&issuer_url),
    })
}
