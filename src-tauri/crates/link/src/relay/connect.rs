//! When a device connects to the relay: the backoff after a dropped
//! connection, the access token's life it connects within, and the
//! connection's number its `here` and `gone` carry.

use std::time::{Duration, Instant};

use crate::account_crypto::wire::RelayConfig;

/// Only a connection to the same endpoint can rely on client-id takeover.
pub fn same_endpoint(a: &RelayConfig, b: &RelayConfig) -> bool {
    a.host == b.host && a.port == b.port && a.websocket_path == b.websocket_path
}

/// The first wait after a dropped connection.
pub const BACKOFF_FIRST: Duration = Duration::from_secs(1);

/// The longest wait between attempts.
pub const BACKOFF_MOST: Duration = Duration::from_secs(60);

/// A device connects only with an access token that has this long left.
pub const TOKEN_LEFT_TO_CONNECT: Duration = Duration::from_secs(10 * 60);

/// A device connects again with a fresh token before the one it connected
/// with has this long left.
pub const TOKEN_LEFT_TO_RENEW: Duration = Duration::from_secs(2 * 60);

/// The waits between attempts to connect: from one second, doubling to at
/// most a minute, each shortened by up to half at random, since the broker
/// takes one connect a second per client id and every device that lost the
/// broker at once tries again.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            next: BACKOFF_FIRST,
        }
    }
}

impl Backoff {
    /// The wait before the next attempt. `random` is drawn uniformly from
    /// the whole range of a u32 and sets how much of up to half is taken
    /// off.
    pub fn wait(&mut self, random: u32) -> Duration {
        let base = self.next;
        self.next = (self.next * 2).min(BACKOFF_MOST);
        let half = base / 2;
        let off = half.mul_f64(f64::from(random) / f64::from(u32::MAX));
        base - off
    }

    /// After a connection that held, the next drop starts from one second.
    pub fn reset(&mut self) {
        self.next = BACKOFF_FIRST;
    }
}

/// An access token's life as this device measures it: from when it was
/// received, for `exp - iat`, on a clock that does not jump, so that a
/// wrong wall clock on the machine does not matter.
#[derive(Debug, Clone, Copy)]
pub struct TokenLife {
    received: Instant,
    lifetime: Duration,
}

impl TokenLife {
    pub fn new(received: Instant, iat: u64, exp: u64) -> Self {
        TokenLife {
            received,
            lifetime: Duration::from_secs(exp.saturating_sub(iat)),
        }
    }

    fn left(&self, now: Instant) -> Duration {
        self.lifetime
            .saturating_sub(now.saturating_duration_since(self.received))
    }

    /// Whether the token has long enough left to connect with.
    pub fn fit_to_connect(&self, now: Instant) -> bool {
        self.left(now) >= TOKEN_LEFT_TO_CONNECT
    }

    /// When a connection made with this token connects again with a fresh
    /// one.
    pub fn renew_at(&self) -> Instant {
        self.received + self.lifetime.saturating_sub(TOKEN_LEFT_TO_RENEW)
    }
}

/// The number of a new connection: the time it is made, in milliseconds
/// since the Unix epoch, made one higher than the device's previous number
/// when it is not already higher.
pub fn connection_number(now_millis: u64, previous: u64) -> u64 {
    now_millis.max(previous.saturating_add(1))
}
