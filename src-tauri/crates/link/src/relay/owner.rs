//! Exactly one sender owns the session keys, its batch and its repair state.

use std::collections::VecDeque;
use std::time::Instant;

use super::paths::{Path, Paths, Stop};
use super::records::Outgoing;
use super::resend::Sent;
use super::session::{Received, Session};
use crate::account_crypto::wire::{FrameHeader, Id};

pub enum Owner {
    Relay(Box<Session>),
    Negotiated(Box<Paths>),
}

impl From<Session> for Owner {
    fn from(session: Session) -> Self {
        Self::Relay(Box::new(session))
    }
}

impl Owner {
    pub fn finish_event(&self) -> Option<super::journal::Event> {
        use super::journal::Event;
        let Self::Negotiated(paths) = self else {
            return None;
        };
        let Stop::Finished { interrupted } = paths.stopped()? else {
            return None;
        };
        Some(if interrupted {
            Event::InterruptedFinish
        } else {
            Event::LocalFinish
        })
    }

    pub fn session(&self) -> &Session {
        match self {
            Self::Relay(session) => session,
            Self::Negotiated(paths) => paths.session(),
        }
    }

    pub fn into_session(self) -> Session {
        match self {
            Self::Relay(session) => *session,
            Self::Negotiated(paths) => paths.into_session(),
        }
    }

    pub fn paths(&mut self) -> Option<&mut Paths> {
        match self {
            Self::Relay(_) => None,
            Self::Negotiated(paths) => Some(paths),
        }
    }

    pub fn promote<T: Copy + Into<Option<Id>>>(
        self,
        outbox: &mut VecDeque<(T, Vec<u8>)>,
        sent: &Sent,
    ) -> Self {
        let Self::Relay(session) = self else {
            return self;
        };
        assert!(session.negotiated());
        let mut paths = Box::new(Paths::new(*session));
        paths.adopt(outbox, sent);
        Self::Negotiated(paths)
    }

    pub fn unanswered_deadline(&self) -> Option<Instant> {
        match self {
            Self::Relay(session) => session.unanswered_deadline(),
            Self::Negotiated(_) => None,
        }
    }

    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        match self {
            Self::Relay(session) => session.deadline(),
            Self::Negotiated(paths) => paths.deadline(now).or(Some(now)),
        }
    }

    pub fn waiting(&self, now: Instant) -> Option<usize> {
        match self {
            Self::Relay(_) => None,
            Self::Negotiated(paths) => paths.waiting(now),
        }
    }

    pub fn send(&mut self, record: &Outgoing, now: Instant) -> Result<Vec<Vec<u8>>, Stop> {
        match self {
            Self::Relay(session) => session.send(record, now).map_err(Stop::Session),
            Self::Negotiated(paths) => paths.send(record, now).map(|_| Vec::new()),
        }
    }

    pub fn receive(
        &mut self,
        path: Path,
        header: &FrameHeader,
        body: &[u8],
        now: Instant,
    ) -> Result<Received, Stop> {
        match self {
            Self::Relay(session) => Ok(session.receive(header, body, now)),
            Self::Negotiated(paths) => paths.frame(path, header, body, now),
        }
    }

    pub fn poll(&mut self, now: Instant, drained: Instant) -> Result<Vec<Vec<u8>>, Stop> {
        match self {
            Self::Relay(session) => session.poll_through(now, drained).map_err(Stop::Session),
            Self::Negotiated(paths) => paths.poll(now, drained).map(|_| Vec::new()),
        }
    }

    pub fn published(&mut self, header: &FrameHeader, frame: &[u8], now: Instant) {
        match self {
            Self::Relay(session) => session.published(header, frame, now),
            Self::Negotiated(paths) => paths.charge_copy(frame),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::direct::records::Record;
    use crate::relay::tests::session_keys;

    #[test]
    fn only_a_regular_session_with_both_capabilities_can_move() {
        for (client, host, eligible) in [
            (r#""can":["frameRepair","directPath"]"#, true, true),
            (r#""can":["frameRepair"]"#, true, false),
            (r#""can":["directPath"]"#, true, false),
            (r#""can":["frameRepair","directPath"]"#, false, false),
            (
                r#""watchHeld":true,"can":["frameRepair","directPath"]"#,
                true,
                false,
            ),
            (
                r#""update":true,"can":["frameRepair","directPath"]"#,
                true,
                false,
            ),
        ] {
            let now = Instant::now();
            let (a, b) = session_keys();
            let mut phone = Session::new(a, now);
            let mut mac = Session::new(b, now);
            let hello = format!(r#"{{"method":"hello","params":{{{client}}}}}"#);
            let reply = if host {
                r#"{"result":{"protocol":4,"can":["frameRepair","directPath"]}}"#
            } else {
                r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#
            };
            let frame = phone
                .send(&Outgoing::Message(hello), now)
                .unwrap()
                .pop()
                .unwrap();
            let (h, body) = FrameHeader::parse(&frame).unwrap();
            mac.receive(&h, body, now);
            let frame = mac
                .send(&Outgoing::Message(reply.into()), now)
                .unwrap()
                .pop()
                .unwrap();
            let (h, body) = FrameHeader::parse(&frame).unwrap();
            phone.receive(&h, body, now);
            assert_eq!(phone.negotiated(), eligible);
            assert_eq!(mac.negotiated(), eligible);
            if !eligible {
                continue;
            }
            let mut sent = Sent::default();
            let mut queue = VecDeque::from([(mac.keys().ends().client, frame.clone())]);
            let mut owner = Owner::from(mac).promote(&mut queue, &sent);
            assert!(queue.is_empty());
            let paths = owner.paths().unwrap();
            assert_eq!(sent.take_relay(paths, now).unwrap(), Some(frame));
            let mut other = Paths::new(phone);
            let ask = Record::Ask {
                ask_id: [3; 16],
                address: [10, 1, 1, 2].into(),
            };
            other.send_record(&ask, now).unwrap();
            let bytes = sent.take_relay(&mut other, now).unwrap().unwrap();
            let (h, body) = FrameHeader::parse(&bytes).unwrap();
            let got = paths.frame(Path::Relay, &h, body, now).unwrap();
            assert!(got.incoming.is_empty());
            assert!(paths.take_record() == Some(ask));
        }
    }
}
