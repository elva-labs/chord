//! Requests of work that has a limited time.

use std::time::Instant;

use chord_link::account_signin::http::{Cause, Failure, Http, Request, Response};

/// Has no request go on for longer than the work has time.
pub struct Bounded<H> {
    pub http: H,
    pub until: Instant,
}

impl<H: Http> Http for Bounded<H> {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failure(Cause::not_connected("the work is out of time")));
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
