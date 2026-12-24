//! The answers phones gave the requests of this machine's sessions, each
//! used at most once, whichever way it came and also across a crash.
//!
//! An answer has a row of its own kind beside the messages, which says
//! nothing of what was answered: no code that hands words to an agent reads
//! one. It goes through the states of a message:
//!
//! - `held`: written before the account is asked for it.
//! - `handing`: written just before the request is given it.
//! - `given`: the request took it.
//! - `passed`: the request was over, or the phone took the answer back.
//! - `refused`: the request does not take it and is still open.
//! - `unknown`: a crash left no way to tell whether it was given.
//!
//! A request is of one process, so a row that another process left `held`
//! reads as `passed`, and one it left `handing` as `unknown`.

use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use chord_link::account_mail::Reply;
use rusqlite::{params, OptionalExtension};

use super::{Signed, State, Taken, KEEP};
use crate::integrated::now_millis;

/// How long one way an answer came waits for the other to be done with it.
/// Longer than a claim is waited for.
const BUSY: Duration = Duration::from_secs(5);

pub(super) struct Answers {
    /// Names this process in the rows it writes.
    process: String,
    /// The answers someone is about, each by one caller at a time.
    busy: Mutex<HashSet<String>>,
    freed: Condvar,
    /// The answers from the mailbox that are this machine's or may be by
    /// now, which the mailbox then lists no more.
    waiting: Mutex<HashMap<String, Reply>>,
    /// How the answers ended whose row could not say so and still has them
    /// as `handing`.
    unwritten: Mutex<HashMap<String, State>>,
    /// The next answer that ends cannot be written down.
    #[cfg(test)]
    loses_end: std::sync::atomic::AtomicBool,
}

impl Default for Answers {
    fn default() -> Self {
        Answers {
            process: uuid::Uuid::new_v4().simple().to_string(),
            busy: Mutex::default(),
            freed: Condvar::new(),
            waiting: Mutex::default(),
            unwritten: Mutex::default(),
            #[cfg(test)]
            loses_end: Default::default(),
        }
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// One answer, as its row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub session: String,
    pub signed: Signed,
    pub state: State,
    /// The account said that it is this machine's.
    pub claimed: bool,
}

/// The one caller that goes on with an answer, until it is dropped.
pub(crate) struct Hold<'a> {
    of: &'a Answers,
    answer: String,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        lock(&self.of.busy).remove(&self.answer);
        self.of.freed.notify_all();
    }
}

impl Taken {
    /// Makes the caller the one that goes on with `answer`. `None` where
    /// another is still about it.
    pub(crate) fn hold_answer(&self, answer: &str) -> Option<Hold<'_>> {
        let of = &self.answers;
        let busy = lock(&of.busy);
        let (mut busy, waited) = of
            .freed
            .wait_timeout_while(busy, BUSY, |busy| busy.contains(answer))
            .unwrap_or_else(|e| e.into_inner());
        if waited.timed_out() && busy.contains(answer) {
            return None;
        }
        busy.insert(answer.to_string());
        Some(Hold {
            of,
            answer: answer.to_string(),
        })
    }

    /// The row of an answer.
    pub(crate) fn answer(&self, answer: &str) -> Result<Option<Answer>, String> {
        let mut known = self.answer_row(answer)?;
        if let Some(known) = known.as_mut().filter(|row| row.state == State::Handing) {
            if let Some(state) = lock(&self.answers.unwritten).get(answer) {
                known.state = *state;
            }
        }
        Ok(known)
    }

    fn answer_row(&self, answer: &str) -> Result<Option<Answer>, String> {
        self.with(None, false, |conn| {
            conn.query_row(
                "SELECT session, phone, signed, state, claimed, process = ?2
                 FROM taken_answers WHERE answer = ?1",
                params![answer, self.answers.process],
                |row| {
                    let ours: bool = row.get(5)?;
                    Ok(Answer {
                        session: row.get(0)?,
                        signed: Signed {
                            from: row.get(1)?,
                            written: row.get::<_, i64>(2)?.max(0) as u64,
                        },
                        state: match State::read(&row.get::<_, String>(3)?) {
                            State::Held if !ours => State::Passed,
                            State::Handing if !ours => State::Unknown,
                            state => state,
                        },
                        claimed: row.get(4)?,
                    })
                },
            )
            .optional()
        })
    }

    /// Writes down an answer that came, where it is not known yet.
    pub(crate) fn answer_came(
        &self,
        answer: &str,
        session: &str,
        request: &str,
        signed: &Signed,
    ) -> Result<(), String> {
        let now = now_millis();
        self.with((), true, |conn| {
            conn.execute(
                "DELETE FROM taken_answers WHERE taken < ?1",
                [now.saturating_sub(KEEP.as_millis() as u64) as i64],
            )?;
            conn.execute(
                "INSERT OR IGNORE INTO taken_answers
                    (answer, phone, signed, session, request, state, claimed, taken, process)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'held', 0, ?6, ?7)",
                params![
                    answer,
                    signed.from,
                    signed.written as i64,
                    session,
                    request,
                    now as i64,
                    self.answers.process,
                ],
            )
            .map(|_| ())
        })?;
        #[cfg(test)]
        {
            self.reaches(super::Point::AfterMailed);
            if self.dead() {
                return Err("the process ended".into());
            }
        }
        Ok(())
    }

    /// The account said that the answer is this machine's.
    pub(crate) fn answer_claimed(&self, answer: &str) -> Result<(), String> {
        #[cfg(test)]
        self.reaches(super::Point::AfterClaim);
        self.with((), false, |conn| {
            conn.execute(
                "UPDATE taken_answers SET claimed = 1 WHERE answer = ?1",
                [answer],
            )
            .map(|_| ())
        })?;
        #[cfg(test)]
        self.reaches(super::Point::AfterClaimed);
        Ok(())
    }

    /// The answer goes from `was` to `state`. Fails where it is not `was`,
    /// or that cannot be written down.
    pub(crate) fn answer_goes(&self, answer: &str, was: State, state: State) -> Result<(), String> {
        #[cfg(test)]
        self.reaches(match state {
            State::Handing => super::Point::BeforeHanding,
            _ => super::Point::BeforeGiven,
        });
        #[cfg(test)]
        if was == State::Handing
            && (self.answers.loses_end).swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err("the disk is full".into());
        }
        let went = self.with(1, false, |conn| {
            conn.execute(
                "UPDATE taken_answers SET state = ?3
                 WHERE answer = ?1 AND state = ?2 AND process = ?4",
                params![answer, was.name(), state.name(), self.answers.process],
            )
        })?;
        if !matches!(state, State::Held | State::Handing) {
            self.answer_waits_no_more(answer);
        }
        #[cfg(test)]
        if state == State::Handing {
            self.reaches(super::Point::AfterHanding);
        }
        if went == 1 {
            Ok(())
        } else {
            Err("that answer was settled already".into())
        }
    }

    /// Keeps in mind that an answer handed to its request came to `state`,
    /// where its row could not be written. It is never handed over again, so
    /// one the request had no use for yet is refused.
    pub(crate) fn answer_ended_unwritten(&self, answer: &str, state: State) {
        let state = match state {
            State::Held => State::Refused,
            state => state,
        };
        lock(&self.answers.unwritten).insert(answer.into(), state);
        self.answer_waits_no_more(answer);
    }

    /// Has the next answer that ends not written down.
    #[cfg(test)]
    pub(crate) fn loses_end(&self) {
        (self.answers.loses_end).store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Keeps an answer from the mailbox until it is settled, as the mailbox
    /// lists it no more once it is claimed.
    pub(crate) fn answer_waits(&self, answer: &str, reply: &Reply) {
        lock(&self.answers.waiting).insert(answer.into(), reply.clone());
    }

    pub(crate) fn answer_waits_no_more(&self, answer: &str) {
        lock(&self.answers.waiting).remove(answer);
    }

    /// The answers from the mailbox that are not settled.
    pub(crate) fn answers_waiting(&self) -> HashMap<String, Reply> {
        lock(&self.answers.waiting).clone()
    }
}
