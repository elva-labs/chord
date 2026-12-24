//! The messages of other devices that go along as their session moves.
//!
//! One that no agent has travels in the queue of the move, as an entry like
//! those of a run's own queue that also names the device it is from. One goes
//! only to a machine that says it knows such entries. Its row
//! stays `held` while the session is held for the move, and becomes `moved`
//! once the account says that the queue was carried. Until then the move can
//! be undone, and the row has the message. On the other machine the entry
//! becomes a row before it goes to an agent, and from then on the row alone
//! says what is to happen with it.
#![cfg_attr(target_env = "musl", allow(dead_code))]

use rusqlite::params;
use serde_json::Value;

use super::{row, Body, Row, Sender, State, Taken, COLUMNS};
use crate::integrated::{now_millis, Event, MessageState};

/// The key of an entry that names the device its message is from, empty for
/// a client that did not come by the account.
const DEVICE: &str = "device";
const ANSWERING: &str = "answering";
/// The message its phone wrote before it, where that goes along too. One
/// that does not would be waited for in vain on the other machine.
const AFTER: &str = "after";

fn id_of(entry: &Value) -> Option<&str> {
    entry["message"].as_str()
}

/// The device an entry of a queue says its message is from.
pub(crate) fn device_of(entry: &Value) -> Option<&str> {
    entry[DEVICE].as_str()
}

/// The entry of a message that waits here with its words.
fn entry_of(row: &Row, body: &Body) -> Result<Value, String> {
    let mut event = Event::message(&row.message, MessageState::Queued, None);
    if let Event::Message { text, images, .. } = &mut event {
        *text = Some(body.text.clone());
        *images = body.images.clone();
    }
    serde_json::to_value(event).map_err(|error| error.to_string())
}

/// Has `entry` say whose message it is and when that was written.
fn name(entry: &mut Value, row: &Row, body: &Body) -> Result<(), String> {
    let device = match &row.sender {
        Sender::Device(device) => device.as_str(),
        Sender::NoAccount => "",
        Sender::NotKept => return Ok(()),
    };
    entry[DEVICE] = device.into();
    if let Some(request) = &body.user_request {
        entry["userRequest"] = request.as_str().into();
    }
    entry["written"] = row.written.into();
    entry["by"] = serde_json::to_value(&body.by).map_err(|error| error.to_string())?;
    if !body.answering.is_empty() {
        entry[ANSWERING] = body.answering.clone().into();
    }
    if let Some(after) = &row.after {
        entry[AFTER] = after.clone().into();
    }
    Ok(())
}

/// Has every entry of `queue` stand behind the one it names before it, also
/// where a phone's clock was set back, and name none that does not go along.
pub(crate) fn keep_order(queue: &mut Vec<Value>) {
    let mut at = 0;
    // An entry that goes back is looked at again behind the one it names.
    // Where two name each other the looks end all the same.
    let mut looks = queue.len() * queue.len();
    while at < queue.len() && looks > 0 {
        looks -= 1;
        let named = queue[at][AFTER].as_str().map(|after| {
            let after = Some(after);
            queue.iter().position(|entry| id_of(entry) == after)
        });
        match named {
            Some(Some(before)) if before > at => {
                let entry = queue.remove(at);
                queue.insert(before, entry);
            }
            Some(None) => {
                if let Some(entry) = queue[at].as_object_mut() {
                    entry.remove(AFTER);
                }
                at += 1;
            }
            _ => at += 1,
        }
    }
}

impl Taken {
    /// The messages of the session that wait here with their words or are
    /// on their way, also those a run has, in the order written.
    pub(crate) fn waiting(&self, session: &str) -> Result<Vec<Row>, String> {
        self.with(vec![], false, |conn| {
            conn.prepare(&format!(
                "SELECT {COLUMNS} FROM taken_messages
                 WHERE session = ?1 AND state IN ('held', 'handing') AND body IS NOT NULL
                 ORDER BY written, rowid"
            ))?
            .query_map([session], row)?
            .collect()
        })
    }

    /// The queue the session leaves with: `queue`, what its run and its
    /// last move left, with the messages of other devices that no agent has,
    /// in the order written. `None` while one of them is just being handed
    /// over, or its claim in the account is not answered.
    pub(crate) fn joins(
        &self,
        session: &str,
        mut queue: Vec<Value>,
    ) -> Result<Option<Vec<Value>>, String> {
        self.drop_ended(&mut queue)?;
        for row in self.waiting(session)? {
            let Some(body) = &row.body else {
                continue;
            };
            let at = queue
                .iter()
                .position(|entry| id_of(entry) == Some(&row.message));
            let open = self.is_open(&row.message);
            if at.is_none() && open && row.state == State::Handing {
                // The agent has it.
                continue;
            }
            let owed = row.claim.as_ref().is_some_and(|claim| claim.owed);
            if owed && self.mailbox.get().is_some() {
                return Ok(None);
            }
            if let Some(at) = at {
                name(&mut queue[at], &row, body)?;
                continue;
            }
            if open || row.state == State::Handing {
                return Ok(None);
            }
            let mut entry = entry_of(&row, body)?;
            name(&mut entry, &row, body)?;
            let later = |entry: &Value| entry["written"].as_u64() > row.written;
            let at = queue.iter().position(later).unwrap_or(queue.len());
            queue.insert(at, entry);
        }
        keep_order(&mut queue);
        Ok(Some(queue))
    }

    /// `queue` without the messages of other devices, for a machine that
    /// does not know them as such and could lose one or give it twice. They
    /// wait here, those that came along with an earlier move too, until the
    /// session is back or has left without them.
    pub(crate) fn leaves_behind(
        &self,
        session: &str,
        harness: &str,
        queue: Vec<Value>,
    ) -> Result<Vec<Value>, String> {
        let (stay, go): (Vec<Value>, Vec<Value>) = queue
            .into_iter()
            .partition(|entry| device_of(entry).is_some());
        for entry in &stay {
            self.arrived(session, harness, entry)?;
        }
        Ok(go)
    }

    /// Takes the messages of other devices that came to their end here out
    /// of `queue`. One not known here came along with an earlier move.
    pub(crate) fn drop_ended(&self, queue: &mut Vec<Value>) -> Result<(), String> {
        let mut kept = Vec::with_capacity(queue.len());
        for entry in queue.drain(..) {
            let known = match (device_of(&entry), id_of(&entry)) {
                (Some(_), Some(message)) => self.row(message)?,
                _ => None,
            };
            if known
                .is_none_or(|row| matches!(row.state, State::Held | State::Handing | State::Moved))
            {
                kept.push(entry);
            }
        }
        *queue = kept;
        Ok(())
    }

    /// The messages of `queue` went with their session to the machine of the
    /// device `to`, which says from now on what becomes of them.
    pub(crate) fn moved(&self, session: &str, queue: &[Value], to: &str) -> Result<(), String> {
        self.gone(session, queue, State::Moved, Some(to))?;
        for message in queue.iter().filter_map(id_of) {
            self.leave(message);
        }
        Ok(())
    }

    /// Writes down that the messages of `queue` left with their session. One
    /// that only passed through, with no run of the session here, has no row
    /// yet or one of an earlier move, and a phone asks here for it too.
    fn gone(
        &self,
        session: &str,
        queue: &[Value],
        state: State,
        to: Option<&str>,
    ) -> Result<(), String> {
        let now = now_millis();
        let phones = queue.iter().any(|entry| device_of(entry).is_some());
        self.with((), phones, |conn| {
            let mut gone = conn.prepare(
                "UPDATE taken_messages SET state = ?2, went = ?3, body = NULL, sealed = NULL
                 WHERE message = ?1 AND state IN ('held', 'handing', 'moved')",
            )?;
            let mut passed_through = conn.prepare(
                "INSERT OR IGNORE INTO taken_messages
                    (message, phone, session, state, written, taken, harness, sender, went)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', ?7, ?8)",
            )?;
            for entry in queue {
                let Some(message) = id_of(entry) else {
                    continue;
                };
                gone.execute(params![message, state.name(), to])?;
                let Some(device) = device_of(entry) else {
                    continue;
                };
                passed_through.execute(params![
                    message,
                    entry["by"]["client"].as_str().unwrap_or_default(),
                    session,
                    state.name(),
                    entry["written"].as_u64().unwrap_or(now).min(now) as i64,
                    now as i64,
                    device,
                    to
                ])?;
            }
            Ok(())
        })
    }

    /// The machine the messages of `queue` went to with their session has
    /// that no more, so nothing tells whether an agent read them.
    pub(crate) fn lost(&self, session: &str, queue: &[Value]) {
        self.said(self.gone(session, queue, State::Unknown, None));
        for message in queue.iter().filter_map(id_of) {
            self.settle(message, State::Unknown);
        }
    }

    /// The session goes on on another machine. What still waits for it here
    /// did not go along and is given to no agent, which its sender is told.
    /// Answers what that is.
    pub(crate) fn stays_behind(&self, session: &str) -> Result<Vec<Row>, String> {
        let mut behind = vec![];
        for row in self.left(session)? {
            if row.state == State::Held && self.claim(&row.message) {
                self.settle_untold(&row.message, State::Refused, crate::mailbox::STAYED);
                behind.push(row);
            }
        }
        Ok(behind)
    }

    /// Writes down the message of `entry`, which came along with the
    /// session as that moved here and goes to its agent of `harness`. One
    /// known here already stays as it is, unless it had gone from here to
    /// another machine and is back.
    pub(crate) fn arrived(
        &self,
        session: &str,
        harness: &str,
        entry: &Value,
    ) -> Result<Option<Row>, String> {
        let (Some(message), Some(device)) = (id_of(entry), device_of(entry)) else {
            return Ok(None);
        };
        let read = |error: serde_json::Error| error.to_string();
        let body = Body {
            user_request: entry["userRequest"].as_str().map(str::to_owned),
            text: entry["text"].as_str().ok_or("it has no text")?.to_string(),
            images: serde_json::from_value(entry["images"].clone()).map_err(read)?,
            answering: serde_json::from_value(entry[ANSWERING].clone()).unwrap_or_default(),
            by: serde_json::from_value(entry["by"].clone()).unwrap_or_default(),
        };
        let words = serde_json::to_string(&body).map_err(read)?;
        let now = now_millis();
        let written = entry["written"].as_u64().unwrap_or(now).min(now) as i64;
        self.with((), true, |conn| {
            conn.execute(
                "INSERT INTO taken_messages
                    (message, phone, session, state, written, taken, harness, body, sender,
                     after, along)
                 VALUES (?1, ?2, ?3, 'held', ?4, ?5, ?6, ?7, ?8, ?9, 1)
                 ON CONFLICT(message) DO UPDATE
                 SET state = 'held', session = ?3, taken = ?5, harness = ?6, body = ?7,
                     sender = ?8, after = ?9, handed = NULL, agent = NULL, along = 1,
                     went = NULL
                 WHERE state = 'moved'",
                params![
                    message,
                    body.by.client,
                    session,
                    written,
                    now as i64,
                    harness,
                    words,
                    device,
                    entry[AFTER].as_str()
                ],
            )
            .map(|_| ())
        })?;
        self.row(message)
    }
}
