//! Optional session repair. Each endpoint observes the first greeting in
//! each direction. Both must advertise repair inside their sealed records.
//! Controls are sealed data frames outside the ordered stream. A lost
//! acknowledgement cannot make another hole in that stream.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::order::HOLD_FRAMES;
use super::pace::BEHIND_BYTES;
use super::records::UNIT_BYTES;
use super::session::SESSION_FRAMES;
use crate::protocol::{can, FRAME_REPAIR};

// Ordered frames use counters 1 through 2^32. Controls have independent,
// strictly increasing counters with the high bit set, under the same key.
pub(super) const CONTROL: u64 = 1 << 63;
const ACK: u8 = 0;
const REQUEST: u8 = 1;
const CHECK: u8 = 2;
const ACK_DELAY: Duration = Duration::from_millis(250);
const GAP_DELAY: Duration = Duration::from_millis(50);
const MAX_UNANSWERED_UNITS: usize = 800;
const SILENCE: Duration = Duration::from_secs(10);
const REPEAT: Duration = Duration::from_millis(250);
const CHECK_AFTER: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Repair {
    client: Option<bool>,
    host: Option<bool>,
    sent: u64,
    received: u64,
    // The highest data counter published, and the ciphertext still available.
    published: u64,
    confirmed: u64,
    unanswered: Option<Instant>,
    units: usize,
    retained: VecDeque<(u64, Vec<u8>)>,
    bytes: usize,
    check: Option<Instant>,
    checks: u8,
    reply: Option<Instant>,
    // A check can expose a missing tail without a later data frame.
    expected: u64,
    last_retry: Option<Instant>,
    attempts: u8,
}

impl Repair {
    pub fn greeting(&mut self, client: bool, line: &str) {
        let offer = if client {
            &mut self.client
        } else {
            &mut self.host
        };
        offer.get_or_insert_with(|| {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                return false;
            };
            if client {
                value["method"] == "hello" && can(&value["params"], FRAME_REPAIR)
            } else {
                value["result"]["protocol"].is_u64() && can(&value["result"], FRAME_REPAIR)
            }
        });
    }

    pub fn enabled(&self) -> bool {
        self.client == Some(true) && self.host == Some(true)
    }

    pub fn unanswered(&self) -> Option<Instant> {
        self.unanswered
    }

    // Leave room for any next frame so a smaller one cannot overtake it.
    pub fn has_budget(&self) -> bool {
        self.units + crate::account_crypto::wire::MAX_FRAME_BYTES.div_ceil(UNIT_BYTES)
            <= MAX_UNANSWERED_UNITS
    }

    pub fn progress(&mut self, now: Instant) {
        self.unanswered = (self.confirmed < self.published).then_some(now + SILENCE);
        self.units = 0;
    }

    pub fn published(&mut self, counter: u64, frame: &[u8], now: Instant) {
        if !self.enabled() {
            return;
        }
        if counter > self.published && counter < SESSION_FRAMES {
            self.unanswered.get_or_insert(now + SILENCE);
        }
        if self.unanswered.is_some() {
            self.units += frame.len().div_ceil(UNIT_BYTES);
        }
        if counter <= self.published || counter >= SESSION_FRAMES {
            return;
        }
        self.published = counter;
        self.retained.push_back((counter, frame.to_vec()));
        self.bytes += frame.len();
        self.check = Some(now + CHECK_AFTER);
        self.checks = 0;
        while self.retained.len() > HOLD_FRAMES || self.bytes > BEHIND_BYTES {
            self.pop();
        }
    }

    fn pop(&mut self) {
        self.bytes -= self.retained.pop_front().unwrap().1.len();
    }

    pub fn data(&mut self, counter: u64, gap: bool, now: Instant) {
        if self.enabled() {
            if counter > self.expected {
                self.attempts = 0;
            }
            self.expected = self.expected.max(counter);
            let due = self.reply.get_or_insert(now + ACK_DELAY);
            if gap && self.attempts == 0 {
                *due = (*due).min(now + GAP_DELAY);
            }
        }
    }

    pub fn ack_now(&mut self, now: Instant) {
        if let Some(at) = &mut self.reply {
            *at = now;
        }
    }

    /// The caller has authenticated the header and body. A request for N
    /// acknowledges everything before N. Only the original sealed bytes go again.
    pub fn receive(&mut self, counter: u64, body: &[u8], now: Instant) -> Option<Vec<u8>> {
        if !self.enabled() || counter <= self.received || body.len() != 9 {
            return None;
        }
        let number = u64::from_be_bytes(body[1..].try_into().unwrap());
        if number == 0 || number >= SESSION_FRAMES {
            return None;
        }
        self.received = counter;
        match body[0] {
            CHECK => {
                self.attempts = 0;
                self.data(number, true, now);
                None
            }
            kind @ (ACK | REQUEST) if number <= self.published => {
                let through = if kind == ACK { number } else { number - 1 };
                if through > self.confirmed {
                    self.confirmed = through;
                    self.progress(now);
                }
                while self.retained.front().is_some_and(|(n, _)| *n <= through) {
                    self.pop();
                }
                if self.retained.is_empty() {
                    self.check = None;
                }
                if kind != REQUEST || self.last_retry.is_some_and(|at| now < at + GAP_DELAY) {
                    return None;
                }
                let (_, frame) = self.retained.front().filter(|(n, _)| *n == number)?;
                self.last_retry = Some(now);
                Some(frame.clone())
            }
            _ => None,
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.reply.into_iter().chain(self.check).min()
    }

    pub fn poll(&mut self, next: u64, now: Instant) -> Option<(u64, [u8; 9])> {
        let (kind, number) = if self.reply.is_some_and(|at| now >= at) {
            self.reply = None;
            if next <= self.expected {
                self.attempts = self.attempts.saturating_add(1);
                self.reply = (self.attempts < 6).then_some(now + REPEAT);
                (REQUEST, next)
            } else {
                (ACK, next - 1)
            }
        } else if self.check.is_some_and(|at| now >= at) {
            self.checks += 1;
            self.check = (self.checks < 3).then_some(now + CHECK_AFTER);
            (CHECK, self.published)
        } else {
            return None;
        };
        self.sent += 1;
        let mut body = [0; 9];
        body[0] = kind;
        body[1..].copy_from_slice(&number.to_be_bytes());
        Some((CONTROL | self.sent, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_greetings_are_required_and_ack_releases_bounded_storage() {
        let now = Instant::now();
        for client in [false, true] {
            for host in [false, true] {
                let mut repair = Repair::default();
                repair.greeting(
                    true,
                    if client {
                        r#"{"method":"hello","params":{"can":["frameRepair"]}}"#
                    } else {
                        "{}"
                    },
                );
                repair.greeting(
                    false,
                    if host {
                        r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#
                    } else {
                        "{}"
                    },
                );
                for n in 1..=300 {
                    repair.published(n, &[0; 100], now);
                }
                if !(client && host) {
                    assert!(repair.retained.is_empty() && repair.deadline().is_none());
                    continue;
                }
                assert_eq!(repair.retained.len(), HOLD_FRAMES);
                for n in 301..=400 {
                    repair.published(n, &[0; 50_000], now);
                }
                assert!(repair.bytes <= BEHIND_BYTES);
                let mut ack = vec![ACK];
                ack.extend_from_slice(&400u64.to_be_bytes());
                assert!(repair.receive(CONTROL + 1, &ack, now).is_none());
                assert_eq!(repair.bytes, 0);
                assert!(repair.deadline().is_none());
            }
        }
    }

    #[test]
    fn one_ack_covers_three_batches_but_a_gap_does_not_wait_for_it() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut repair = Repair {
            client: Some(true),
            host: Some(true),
            ..Repair::default()
        };
        for n in 1..=3 {
            let at = start + ms((n - 1) * 100);
            repair.data(n, false, at);
            assert!(repair.poll(n + 1, at).is_none());
        }
        let (_, body) = repair.poll(4, start + ms(250)).unwrap();
        assert_eq!(body[0], ACK);
        assert_eq!(&body[1..], &3u64.to_be_bytes());
        assert_eq!(repair.deadline(), None);
        repair.data(4, false, start + ms(300));
        repair.data(6, true, start + ms(400));
        let (_, body) = repair.poll(5, start + ms(450)).unwrap();
        assert_eq!(body[0], REQUEST);
        assert_eq!(&body[1..], &5u64.to_be_bytes());
    }

    #[test]
    fn only_advancing_acknowledgements_renew_the_window() {
        let mut repair = Repair {
            client: Some(true),
            host: Some(true),
            ..Repair::default()
        };
        let start = Instant::now();
        let later = start + Duration::from_secs(8);
        repair.published(1, &[1], start);
        repair.published(2, &[2], later);
        let mut body = [0; 9];
        body[8] = 3;
        repair.receive(CONTROL + 1, &body, later);
        assert_eq!(repair.unanswered(), Some(start + SILENCE));
        body[8] = 1;
        repair.receive(CONTROL + 2, &body, later);
        let due = later + SILENCE;
        let at = later + Duration::from_secs(1);
        repair.receive(CONTROL + 3, &body, at);
        body[8] = 2;
        repair.receive(CONTROL + 2, &body, at);
        assert_eq!(repair.unanswered(), Some(due));
        repair.receive(CONTROL + 4, &body, at);
        assert_eq!(repair.unanswered(), None);
    }
}
