//! Optional session repair. Each endpoint observes the first greeting in
//! each direction. Both must advertise repair inside their sealed records.
//! Controls are sealed data frames outside the ordered stream. A lost
//! acknowledgement cannot make another hole in that stream.

pub mod paths;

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
const SILENCE: Duration = Duration::from_secs(20);
const REPEAT: Duration = Duration::from_millis(250);
const CHECK_AFTER: Duration = Duration::from_secs(1);

pub(super) fn greeting_for_repair(value: &serde_json::Value, client: bool) -> bool {
    if client {
        value["method"] == "hello" && can(&value["params"], FRAME_REPAIR)
    } else {
        value["result"]["protocol"].is_u64() && can(&value["result"], FRAME_REPAIR)
    }
}

pub(super) fn regular(params: &serde_json::Value) -> bool {
    params["watchHeld"] != true && params["update"] != true
}

#[derive(Default)]
pub(super) struct Repair {
    direct: [bool; 2],
    client: Option<bool>,
    host: Option<bool>,
    sent: u64,
    received: u64,
    // The highest data counter submitted, and the ciphertext still available.
    highest: u64,
    confirmed: u64,
    replaying: bool,
    unanswered: Option<Instant>,
    sibling_limit: Option<Instant>,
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
    pub(super) fn awaiting_greeting(&self, client: bool) -> bool {
        if client {
            self.client.is_none()
        } else {
            self.host.is_none()
        }
    }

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
            let params = &value[if client { "params" } else { "result" }];
            self.direct[usize::from(client)] =
                can(params, "directPath") && (!client || regular(params));
            greeting_for_repair(&value, client)
        });
    }

    pub(super) fn awaiting_direct_reply(&self) -> bool {
        self.direct[1] && self.host.is_none()
    }

    pub fn direct(&self) -> bool {
        self.enabled() && self.direct == [true, true]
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
        self.replaying = false;
        self.unanswered = (self.confirmed < self.highest).then_some(now + SILENCE);
        self.sibling_limit = self.unanswered.map(|_| now + Duration::from_secs(60));
        self.units = 0;
    }

    pub fn sibling(&mut self, now: Instant) {
        if let (Some(due), Some(limit)) = (&mut self.unanswered, self.sibling_limit) {
            *due = limit.min(now + SILENCE);
        }
    }

    pub fn reconnect(&mut self, now: Instant) {
        if self.unanswered.is_some() {
            self.progress(now);
            self.replaying = true;
            self.restart_checks(now);
        }
    }

    pub fn received(&self) -> u64 {
        self.received
    }

    pub fn published(&mut self, counter: u64, frame: &[u8], now: Instant) {
        self.submitted(counter, frame, now);
        self.charge(frame);
    }

    fn charge(&mut self, frame: &[u8]) {
        if self.unanswered.is_some() {
            self.units += frame.len().div_ceil(UNIT_BYTES);
        }
    }

    fn restart_checks(&mut self, now: Instant) {
        self.check = Some(now + CHECK_AFTER);
        self.checks = 0;
    }

    fn submitted(&mut self, counter: u64, frame: &[u8], now: Instant) {
        if !self.enabled() {
            return;
        }
        // The last outstanding frame can wait for pacing after takeover.
        if self.replaying && counter == self.highest {
            self.unanswered = Some(now + SILENCE);
            self.sibling_limit = Some(now + Duration::from_secs(60));
            self.replaying = false;
        }
        if counter > self.highest && counter < SESSION_FRAMES {
            self.replaying = false;
            self.unanswered.get_or_insert(now + SILENCE);
            self.sibling_limit
                .get_or_insert(now + Duration::from_secs(60));
        }
        if counter <= self.highest || counter >= SESSION_FRAMES {
            return;
        }
        self.highest = counter;
        self.retained.push_back((counter, frame.to_vec()));
        self.bytes += frame.len();
        self.restart_checks(now);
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
        if body[0] != CHECK && (!matches!(body[0], ACK | REQUEST) || number > self.highest) {
            return None;
        }
        self.received = counter;
        match body[0] {
            CHECK => {
                self.attempts = 0;
                self.data(number, true, now);
                None
            }
            kind @ (ACK | REQUEST) if number <= self.highest => {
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
        let (kind, number) = self
            .reply_due(next, now, false)
            .or_else(|| self.check_due(now))?;
        Some(self.control(kind, number))
    }

    fn reply_due(&mut self, next: u64, now: Instant, repeat: bool) -> Option<(u8, u64)> {
        if self.reply.is_some_and(|at| now >= at) {
            self.reply = None;
            if next <= self.expected {
                self.attempts = self.attempts.saturating_add(1);
                self.reply = (repeat || self.attempts < 6).then_some(now + REPEAT);
                Some((REQUEST, next))
            } else {
                Some((ACK, next - 1))
            }
        } else {
            None
        }
    }

    fn check_due(&mut self, now: Instant) -> Option<(u8, u64)> {
        if self.check.is_some_and(|at| now >= at) {
            self.checks = self.checks.saturating_add(1);
            self.check = (self.checks < 3).then_some(now + CHECK_AFTER);
            Some((CHECK, self.highest))
        } else {
            None
        }
    }

    fn control(&mut self, kind: u8, number: u64) -> (u64, [u8; 9]) {
        self.sent += 1;
        let mut body = [0; 9];
        body[0] = kind;
        body[1..].copy_from_slice(&number.to_be_bytes());
        (CONTROL | self.sent, body)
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

    #[test]
    fn a_half_second_round_trip_leaves_room_for_batched_receipts() {
        let start = Instant::now();
        let mut sender = Repair {
            client: Some(true),
            host: Some(true),
            ..Repair::default()
        };
        let mut reader = Repair {
            client: Some(true),
            host: Some(true),
            ..Repair::default()
        };
        for n in 1..=60 {
            let at = start + Duration::from_secs(n);
            sender.published(n, &[1], at);
            reader.data(n, false, at + ACK_DELAY);
            let (counter, receipt) = reader.poll(n + 1, at + 2 * ACK_DELAY).unwrap();
            assert!(sender.poll(1, at + 3 * ACK_DELAY).is_none());
            sender.receive(counter, &receipt, at + 3 * ACK_DELAY);
            assert!(sender.deadline().is_none());
        }
    }

    #[test]
    fn only_the_first_replay_after_a_host_outage_restarts_the_window() {
        let start = Instant::now();
        let mut r = Repair {
            client: Some(true),
            host: Some(true),
            ..Repair::default()
        };
        r.published(1, &[1], start);
        let back = start + Duration::from_secs(40);
        r.reconnect(back);
        let sent = back + Duration::from_secs(2);
        r.published(1, &[1], sent);
        r.published(1, &[1], sent + Duration::from_secs(5));
        assert_eq!(r.unanswered(), Some(sent + SILENCE));
    }
}
