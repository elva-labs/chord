//! Which messages of this phone reach no agent, so that the user is told
//! while the app is closed.
//!
//! A computer that refuses a message says so in an event. A message no
//! computer collected says nothing, so the time it runs out is known ahead
//! and the system is asked to look then: [`Told::plan`] says when, with
//! every save of the page's words. At that time the account is asked how the
//! message ended, since its computer may have collected it meanwhile.
//!
//! What was told is kept beside the sealed messages, by their ids alone, and
//! before the system shows it: a message is told of once at most, also where
//! the process ends in between. The page's words stay the page's, and are
//! only read here.

use std::collections::BTreeMap;
use std::sync::Arc;

use chord_link::account_api::Error;
use chord_link::account_crypto::wire::{Id, MessageState, RefusalReason};
use chord_link::account_inbox::{self, Why};
use chord_link::account_mail::Stand;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::handover::{name, named, Folder, Stood};
use crate::mail::page_id;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

/// How long a message waits, as the page counts it.
const WAITS: u64 = 72 * HOUR;

/// How long after it ran out the account is asked, which ends it by a clock
/// of its own.
const AFTER: u64 = MINUTE;

/// How long the account knows at least how a message ended.
const KNOWN: u64 = 30 * 24 * HOUR;

/// How long until one is looked at again that the account does not call
/// ended yet.
const AGAIN: u64 = 10 * MINUTE;

/// How long a notice stands, in seconds.
pub const STANDS: u64 = 7 * 24 * 60 * 60;

/// What is kept of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
enum Is {
    /// It is looked at then, by the phone's clock in milliseconds.
    Waits { until: u64 },
    /// It ran out and there was nothing to tell. Its computer may still
    /// refuse it.
    Quiet,
    /// The user was told by the system.
    Told { why: Why },
    /// The user saw it in its conversation, or it goes on after all.
    Done,
}

type Kept = BTreeMap<String, Is>;

/// What the system is to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// When to look next, by the phone's clock in milliseconds.
    pub next: Option<u64>,
    /// Whether that needs the account to be reached.
    pub network: bool,
    /// The messages whose notices are to go.
    pub withdraw: Vec<Id>,
}

/// A message the user is to be told of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tell {
    pub id: Id,
    pub machine: Id,
    pub token: String,
    pub why: Why,
}

/// Asks the account how messages stand.
type Stands<'a> = &'a dyn Fn(&[Id]) -> Result<Vec<Stand>, Error>;

/// How the account is asked, and what the app shows.
pub struct Ways<'a> {
    pub stands: Stands<'a>,
    /// Whether the page sends a message on to this computer by itself.
    pub collects: &'a dyn Fn(&Id) -> bool,
    /// Whether the user looks at the session `token` of the machine.
    pub in_front: &'a dyn Fn(&str, &str) -> bool,
}

/// A message as the page keeps it.
struct One<'a> {
    id: Id,
    machine: &'a str,
    token: &'a str,
    message: &'a Value,
}

impl One<'_> {
    fn is(&self, of: &str) -> bool {
        self.message[of] == true
    }

    fn mail(&self) -> &Value {
        &self.message["mail"]
    }

    fn state(&self) -> &str {
        self.message["state"].as_str().unwrap_or_default()
    }

    /// The user takes it back, or did and wants it again.
    fn taken_back(&self) -> bool {
        self.mail()["back"] == true || self.is("undone")
    }

    /// Its words are to go to another computer under another id.
    fn onward(&self) -> bool {
        self.message["onward"].is_object()
    }

    /// Its computer may have it, or the account in a way it does not tell of.
    fn may_be_there(&self) -> bool {
        self.mail()["direct"] == true
            || self.mail()["reached"] == "computer"
            || self.is("doubtful")
            || self.message["unsaid"].is_object()
    }

    fn may_have_left(&self) -> bool {
        let reached = self.mail()["reached"].as_str();
        self.mail()["tried"] == true || reached.is_some_and(|reached| reached != "phone")
    }

    /// When it runs out, for one that still waits and that no computer has.
    fn runs_out(&self) -> Option<u64> {
        let waits = matches!(self.state(), "waiting" | "sending") && !self.taken_back();
        let known = waits && (self.onward() || !self.may_be_there());
        let written = || Some(self.message["at"].as_u64()? + WAITS);
        self.mail()["expires"]
            .as_u64()
            .or_else(written)
            .filter(|_| known)
    }

    /// Why the page says that it was not sent, for what it heard from the
    /// account. A computer tells its own reasons in an event.
    fn ended(&self) -> Option<Why> {
        let error = self.message["error"].as_str();
        match error.filter(|_| self.state() == "dropped" && !self.is("doubtful"))? {
            "it waited for the computer for 3 days" => Some(Why::Waited),
            "this session was deleted on the computer" => Some(Why::SessionGone),
            "the computer was removed from the account" => Some(Why::ComputerGone),
            "an image could not be read" => Some(Why::Unreadable),
            "the session moved to another machine" => Some(Why::Moved { to: None }),
            "the computer refused the message" => Some(Why::Refused),
            _ => None,
        }
    }

    fn told(&self, why: Why) -> Option<Tell> {
        Some(Tell {
            id: self.id,
            machine: self.machine.parse().ok()?,
            token: self.token.to_string(),
            why,
        })
    }
}

fn messages(words: &Value) -> Vec<One<'_>> {
    let boxes = words["boxes"].as_array().into_iter().flatten();
    let messages = boxes.flat_map(|of| {
        let unsent = of["unsent"].as_array().into_iter().flatten();
        unsent.filter_map(|message| {
            Some(One {
                id: page_id(message["id"].as_str()?)?,
                machine: of["machine"].as_str()?,
                token: of["token"].as_str()?,
                message,
            })
        })
    });
    messages.collect()
}

/// What the user was told, beside the sealed messages in the folder.
pub struct Told(pub Arc<Folder>);

impl Told {
    fn read(&self) -> Kept {
        let kept = self.0.told();
        kept.and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default()
    }

    /// Changes what is kept, whole or not at all.
    fn change<T>(&self, change: impl FnOnce(&mut Kept) -> T) -> std::io::Result<T> {
        let _telling = self.0.telling();
        let before = self.read();
        let mut kept = before.clone();
        let answer = change(&mut kept);
        if kept != before {
            self.0.keep_told(&serde_json::to_vec(&kept)?)?;
        }
        Ok(answer)
    }

    /// Takes in the page's words as they are saved.
    pub fn plan(&self, words: &Value) -> Plan {
        let planned = self.change(|kept| {
            let mut plan = Plan::default();
            let mut now = Kept::new();
            for one in messages(words) {
                let key = name(&one.id);
                let before = kept.remove(&key);
                let goes_on = one.taken_back() || one.state() == "held";
                let is = match before {
                    Some(Is::Told { .. }) if goes_on => {
                        plan.withdraw.push(one.id);
                        Some(Is::Done)
                    }
                    Some(settled @ (Is::Told { .. } | Is::Done | Is::Quiet)) => Some(settled),
                    before => match one.runs_out() {
                        Some(at) => Some(Is::Waits { until: at + AFTER }),
                        // One the page has ended since. Those that ended
                        // before they were known here are old news.
                        None => before.and(one.ended()).map(|_| Is::Waits { until: 0 }),
                    },
                };
                if let Some(is) = is {
                    now.insert(key, is);
                }
            }
            // The page has let go of the rest: taken, removed or sent anew.
            let gone = kept.iter().filter(|(_, is)| matches!(is, Is::Told { .. }));
            plan.withdraw.extend(gone.filter_map(|(id, _)| named(id)));
            plan.next = next(&now);
            *kept = now;
            plan
        });
        planned.unwrap_or_default()
    }

    /// Looks at what ran out by `now`, in milliseconds. What is answered is
    /// kept as told.
    pub fn look(&self, words: &Value, now: u64, ways: &Ways) -> (Vec<Tell>, Plan) {
        let mut plan = self.plan(words);
        let kept = self.read();
        let messages = messages(words);
        let mut ends: Vec<(&One, Option<Why>)> = vec![];
        let mut asks = vec![];
        let mut later = vec![];
        for one in &messages {
            let Some(Is::Waits { until }) = kept.get(&name(&one.id)) else {
                continue;
            };
            if let Some(why) = one.ended() {
                ends.push((one, Some(why)));
                continue;
            }
            match self.0.stood(&one.id).filter(|_| !one.onward()) {
                Some(Stood::ComputerGone) => ends.push((one, Some(Why::ComputerGone))),
                Some(Stood::Unreadable) => ends.push((one, Some(Why::Unreadable))),
                Some(Stood::ComputerGoneUnsure) => ends.push((one, None)),
                _ if *until > now => later.push(*until),
                _ if one.onward() => ends.push((one, Some(Why::Waited))),
                _ if one.may_have_left() || self.0.may_have_left(&one.id) => asks.push(one),
                _ => ends.push((one, Some(Why::Waited))),
            }
        }
        plan.network = false;
        if !asks.is_empty() {
            let ids: Vec<Id> = asks.iter().map(|one| one.id).collect();
            match (ways.stands)(&ids) {
                Ok(stands) => {
                    for one in asks {
                        let stand = stands.iter().find(|stand| stand.id == one.id);
                        match ended(one, stand, now) {
                            Some(end) => ends.push((one, end)),
                            None => later.push(now + AGAIN),
                        }
                    }
                }
                Err(_) => {
                    // Not at once: an account that fails can be reached.
                    plan.network = true;
                    later.push(now + MINUTE);
                }
            }
        }
        plan.next = later.into_iter().min();
        (self.settle(ends, ways), plan)
    }

    /// Takes in what computers said of messages, which are not all of this
    /// phone.
    pub fn refused(
        &self,
        words: &Value,
        said: &[account_inbox::NotSent],
        ways: &Ways,
    ) -> Vec<Tell> {
        let messages = messages(words);
        let ends = said.iter().filter_map(|said| {
            let one = messages.iter().find(|one| one.id == said.message)?;
            // Its words go on by themselves, or the user wants them back.
            let goes_on = one.onward()
                || one.taken_back()
                || matches!(said.why, Why::Moved { to: Some(to) } if (ways.collects)(&to));
            (!goes_on).then_some((one, Some(said.why)))
        });
        self.settle(ends.collect(), ways)
    }

    /// Keeps how messages ended, and answers those the user is to be told
    /// of now.
    fn settle(&self, ends: Vec<(&One, Option<Why>)>, ways: &Ways) -> Vec<Tell> {
        let told = self.change(|kept| {
            let mut told = vec![];
            for (one, why) in ends {
                let key = name(&one.id);
                if matches!(kept.get(&key), Some(Is::Told { .. } | Is::Done)) {
                    continue;
                }
                let tell = why.and_then(|why| one.told(why));
                let is = match tell {
                    None => Is::Quiet,
                    Some(_) if (ways.in_front)(one.machine, one.token) => Is::Done,
                    Some(tell) => {
                        let why = tell.why;
                        told.push(tell);
                        Is::Told { why }
                    }
                };
                kept.insert(key, is);
            }
            told
        });
        // Not kept, it would be told again and again.
        told.unwrap_or_default()
    }

    /// The user sees in their conversation that `ids` were not sent.
    pub fn seen(&self, ids: impl IntoIterator<Item = Id>) -> Vec<Id> {
        let seen = self.change(|kept| {
            let ids = ids.into_iter();
            let told = ids.filter(|id| {
                let before = kept.insert(name(id), Is::Done);
                matches!(before, Some(Is::Told { .. }))
            });
            told.collect()
        });
        seen.unwrap_or_default()
    }

    /// The message whose notice has the id `id`.
    pub fn of(&self, words: &Value, id: &Id) -> Option<Tell> {
        let Some(Is::Told { why }) = self.read().get(&name(id)).copied() else {
            return None;
        };
        messages(words).iter().find(|one| one.id == *id)?.told(why)
    }

    /// When to look next.
    pub fn next(&self) -> Option<u64> {
        next(&self.read())
    }

    /// Whether the user was told of it by the system.
    pub fn told(&self, id: &Id) -> bool {
        matches!(self.read().get(&name(id)), Some(Is::Told { .. }))
    }
}

fn next(kept: &Kept) -> Option<u64> {
    let until = |is: &Is| match is {
        Is::Waits { until } => Some(*until),
        _ => None,
    };
    kept.values().filter_map(until).min()
}

/// How a message that ran out ended by the account's word, or `None` where
/// it has not ended there. One that ended another way than unsent has no
/// reason.
fn ended(one: &One, stand: Option<&Stand>, now: u64) -> Option<Option<Why>> {
    let written = one.message["at"].as_u64();
    // The account may have forgotten that it was taken.
    let forgotten = written.is_some_and(|at| now >= at + KNOWN);
    let waited = (!forgotten).then_some(Why::Waited);
    let Some(stand) = stand else {
        return Some(waited);
    };
    match stand.state {
        MessageState::Waiting | MessageState::Unknown => None,
        MessageState::Taken | MessageState::TakenBack => Some(None),
        MessageState::Expired | MessageState::Arriving => Some(waited),
        MessageState::Refused => {
            let why = stand
                .reason
                .as_ref()
                .map_or(Why::Refused, |said| match said.reason {
                    RefusalReason::SessionGone => Why::SessionGone,
                    RefusalReason::Unreadable => Why::Unreadable,
                    RefusalReason::SessionMoved => Why::Moved { to: said.moved_to },
                    _ => Why::Refused,
                });
            Some(Some(why))
        }
    }
}

/// Why a message was not sent, in the words its conversation has for it.
pub fn because(why: Why) -> &'static str {
    match why {
        Why::Waited => "it waited for the computer for 3 days",
        Why::SessionGone => "this session was deleted on the computer",
        Why::ComputerGone => "the computer was removed from the account",
        Why::Unreadable => "it could not be read on the computer",
        Why::Moved { .. } => "the session moved to another machine",
        Why::Refused => "the computer refused the message",
    }
}

#[cfg(test)]
#[path = "not_sent_tests.rs"]
mod tests;
