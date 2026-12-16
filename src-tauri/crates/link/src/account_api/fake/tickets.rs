//! The device tickets of the fake API and the issuer's grant that redeems
//! them, as the design's section "A phone's tokens" describes. A test
//! shapes them with the fields of [`Tickets`]: who has been removed and the
//! server's clock are the fake server's own.

use std::collections::BTreeMap;

use serde_json::json;

use super::issuer::{invalid_grant, jwt, refused};
use super::server::State;
use super::{Scripted, Sent};
use crate::account_crypto::hybrid::verify_hybrid;
use crate::account_crypto::wire::{
    DeviceTicket, ErrorBody, ErrorCode, Fixed, Id, Platform, RequestDeviceTicket,
};
use crate::account_signin::phone::{PHONE_CLIENT_ID, PHONE_SCOPE, TICKET_GRANT};

/// How long a ticket lives, in seconds.
pub const TICKET_LIFETIME: u64 = 60;

/// The most the server's clock and a request's time may differ, in
/// seconds.
pub const SKEW: u64 = 120;

/// A ticket the fake API drew and the issuer has not taken yet.
#[derive(Debug, Clone, Copy)]
pub struct Drawn {
    pub account: Id,
    pub device: Id,
    pub drawn: u64,
    pub expires: u64,
}

/// What the fake keeps of device tickets, and how a test shapes them.
#[derive(Default)]
pub struct Tickets {
    /// The tickets drawn and not yet redeemed.
    pub drawn: BTreeMap<Fixed<32>, Drawn>,
    /// The last time the API took from each device.
    pub times: BTreeMap<Id, u64>,
    /// The next this many redemptions are refused with `invalid_grant`, as
    /// a ticket that ran out on a slow network is.
    pub refuse_redeems: u32,
    /// The forms posted to the token endpoint with the ticket grant, in
    /// order.
    pub redeemed: Vec<BTreeMap<String, String>>,
    /// The times of the requests the API took a ticket request's time from,
    /// in order.
    pub taken: Vec<u64>,
}

impl State {
    /// `POST /v1/device-tickets`, which carries no token.
    pub(super) fn device_ticket(&mut self, sent: &Sent) -> Scripted {
        let refuse = |code| super::server::refuse(code);
        let Ok(request) =
            serde_json::from_slice::<RequestDeviceTicket>(sent.body.as_deref().unwrap_or_default())
        else {
            return refuse(ErrorCode::BadRequest);
        };
        if self.deleted || request.account_id != Id::from([1; 16]) {
            return refuse(ErrorCode::Unauthorized);
        }
        // The same answer for a device that is not there, one that was
        // removed and one that is not a phone.
        let phone = self
            .devices
            .get(&request.device_id)
            .filter(|device| matches!(device.platform, Platform::Android | Platform::Ios))
            .filter(|_| !self.removed.contains(&request.device_id));
        let Some(device) = phone else {
            return refuse(ErrorCode::DeviceRevoked);
        };
        if verify_hybrid(
            &device.certificate.dsk,
            &request.signing_bytes(),
            &request.signature,
        )
        .is_err()
        {
            return refuse(ErrorCode::Unauthorized);
        }
        if request.time.abs_diff(self.now) > SKEW {
            let mut body = ErrorBody::new(ErrorCode::ClockSkew, "");
            body.time = Some(self.now);
            return super::server::json(400, &body);
        }
        if self
            .tickets
            .times
            .get(&request.device_id)
            .is_some_and(|last| request.time <= *last)
        {
            return refuse(ErrorCode::TimeReused);
        }
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("the operating system's generator gives random bytes");
        let ticket = Fixed(bytes);
        let expires = self.now + TICKET_LIFETIME;
        self.tickets.drawn.insert(
            ticket,
            Drawn {
                account: request.account_id,
                device: request.device_id,
                drawn: self.now,
                expires,
            },
        );
        self.tickets.times.insert(request.device_id, request.time);
        self.tickets.taken.push(request.time);
        super::server::json(200, &DeviceTicket { ticket, expires })
    }

    /// The token endpoint's answer to a form from `chord-phone`, or to the
    /// ticket grant from another client.
    pub(super) fn ticket_grant(&mut self, form: &BTreeMap<String, String>) -> Scripted {
        let client = form.get("client_id").map(String::as_str);
        let grant = form.get("grant_type").map(String::as_str);
        // Only the phone's client takes the ticket grant, and it takes
        // nothing else.
        if client != Some(PHONE_CLIENT_ID) || grant != Some(TICKET_GRANT) {
            return refused("unauthorized_client");
        }
        self.tickets.redeemed.push(form.clone());
        let Some(drawn) = form
            .get("ticket")
            .and_then(|ticket| ticket.parse::<Fixed<32>>().ok())
            .and_then(|ticket| self.tickets.drawn.remove(&ticket))
        else {
            return invalid_grant();
        };
        if self.tickets.refuse_redeems > 0 {
            self.tickets.refuse_redeems -= 1;
            return invalid_grant();
        }
        if self.now > drawn.expires
            || self.deleted
            || self.signed_out
            || self.removed.contains(&drawn.device)
        {
            return invalid_grant();
        }
        Ok((
            200,
            serde_json::to_vec(&json!({
                "access_token": jwt(&json!({
                    "sub": drawn.account,
                    "did": drawn.device,
                    "client_id": PHONE_CLIENT_ID,
                    "scope": PHONE_SCOPE,
                    "auth_time": drawn.drawn,
                    "exp": drawn.drawn + 900,
                })),
                "token_type": "Bearer",
                "expires_in": 900,
            }))
            .unwrap(),
        ))
    }
}
