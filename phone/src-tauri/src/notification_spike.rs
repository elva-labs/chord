//! A debug proof using the small singleton appearance record instead of a
//! notification endpoint. It never writes the sealed-record cache.

use std::time::{Duration, Instant};

use chord_link::account_crypto::envelope::RecordPlace;
use chord_link::account_signin::http::{Failure, Http, Request, Response};
use chord_link::account_signin::Client;
use chord_link::account_sync::open_body;

pub const WORKER_NAME: &str = "notification-proof";
pub const BUDGET: Duration = Duration::from_secs(60);

/// The debug fetch needs about 1.3 MiB on arm64 macOS. Leave room for
/// platform calls and differences in code generation on Android.
pub fn run(
    work: impl FnOnce() -> Result<(), &'static str> + Send + 'static,
) -> Result<(), &'static str> {
    std::thread::Builder::new()
        .name(WORKER_NAME.into())
        .stack_size(4 * 1024 * 1024)
        .spawn(work)
        .map_err(|_| "failed")?
        .join()
        .map_err(|_| "failed")?
}

/// Caps each normal HTTP request by the proof's remaining network budget.
/// Store locks and platform calls remain synchronous and are measured too.
pub struct Bounded<H> {
    pub http: H,
    pub until: Instant,
}

impl<H: Http> Http for Bounded<H> {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failure("spike budget exhausted".into()));
        }
        self.http.send(&Request {
            method: request.method,
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
            limit: request.limit,
            timeout: request.timeout.min(left),
        })
    }
}

/// Step names are the entire diagnostic vocabulary. No error is formatted.
pub fn fetch(client: &Client, mut step: impl FnMut(&'static str)) -> Result<(), &'static str> {
    let store = client.store();
    if store.folder().join("leaving").exists()
        || store.phone_cancelling().map_err(|_| "stores_failed")?
        || store.phone_unwiped().map_err(|_| "stores_failed")?
    {
        return Err("unsettled");
    }
    let held = store
        .load()
        .map_err(|_| "stores_failed")?
        .ok_or("unpaired")?;
    if held.phone_finish().is_some() || held.device_keys().is_none() {
        return Err("unsettled");
    }
    step("stores_open");
    // Force the normal ticket path even when foreground use left a fresh
    // token. No stored token or key is altered to induce the renewal.
    let stale = held
        .tokens()
        .map(|tokens| zeroize::Zeroizing::new(tokens.access().to_owned()));
    drop(held);
    step("renew_start");
    match stale {
        Some(stale) => client.renew_access_token(&stale),
        None => client.access_token(),
    }
    .map_err(|_| "renew_failed")?;
    step("renew_done");
    step("keys_start");
    chord_link::account_phone::keys::take_up(client).map_err(|_| "keys_failed")?;
    step("keys_done");
    let (held, api, _) = client.account_snapshot().map_err(|_| "stores_failed")?;
    step("fetch_start");
    let record = api
        .asking_once()
        .record("look", "main")
        .map_err(|_| "fetch_failed")?;
    step("fetch_done");
    if record.deleted
        || record.schema != 1
        || record.kind != "look"
        || record.id != "main"
        || record
            .body
            .as_ref()
            .is_none_or(|body| body.as_slice().len() > 4096)
    {
        return Err("record_unavailable");
    }
    let place = RecordPlace {
        account: held.id(),
        kind: &record.kind,
        id: &record.id,
        version: record.version,
        schema: record.schema,
    };
    step("decrypt_start");
    let _body = open_body(
        held.epoch_keys().ok_or("keys_failed")?,
        &place,
        record.body.as_ref().ok_or("record_unavailable")?.as_slice(),
    )
    .map_err(|_| "decrypt_failed")?;
    step("decrypt_done");
    Ok(())
}

#[cfg(test)]
mod tests;
