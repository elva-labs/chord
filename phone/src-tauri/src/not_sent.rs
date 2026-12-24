//! Which messages of this phone reach no agent, so that the user is told
//! while the app is closed.
//!
//! A computer that refuses a message says so in an event. A message no
//! computer collected says nothing, so the time it runs out is known ahead
//! and the system is asked to look then. At that time the account is asked
//! how the message ended, since its computer may have collected it meanwhile.
//!
//! What is known of each message is kept beside the sealed ones, by their
//! ids and without a word of them. A message is first kept as one to be
//! shown, and as told once the system took its notice, so a process that
//! ends in between has the next look show it. The notice has the message's
//! id, and is shown twice as one.
//!
//! [`Told`] alone reads and changes that, and asks the system when to look.
//! It does each step under one lock, by the page's words as they were last
//! saved: the page saves them under the same lock. Nothing is held while the
//! account is asked, so what it answers counts only for a message that is
//! as it was.
//!
//! It does so in one life of the folder. Once the phone left the account,
//! nothing more is kept, told or planned for it.

use std::collections::BTreeMap;
use std::sync::Arc;

use chord_link::account_api::Error;
use chord_link::account_crypto::wire::{Id, MessageState, RefusalReason};
use chord_link::account_inbox::{self, Why};
use chord_link::account_mail::Stand;
use parking_lot::MutexGuard;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::handover::{name, named, Folder, Life, Stood};
use crate::mail::{page_id, Further, Onward};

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
const STANDS: u64 = 7 * 24 * 60 * 60;

/// What is kept of a message. Times are by the phone's clock, in
/// milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
enum Is {
    /// It runs out, and is looked at then, or at once where it ended before.
    Waits { until: u64 },
    /// It ran out, and how it ended was not to be learned yet. `online` is
    /// that the account was not reached for it.
    Again { until: u64, online: bool },
    /// Its computer said why it goes to no agent. Whether its words go on to
    /// another is to be found out, or the page is to send them on until then.
    Said { why: Why, until: u64, online: bool },
    /// The user is to be told, from then on. `said` is that its computer
    /// said why.
    Shows { why: Why, said: bool, from: u64 },
    /// The system took the notice, at that time.
    Told { why: Why, said: bool, at: u64 },
    /// It ran out and there was nothing to tell. Its computer may still
    /// refuse it.
    Quiet,
    /// The user saw it in its conversation, or it goes on after all.
    Done,
}

type Kept = BTreeMap<String, Is>;

/// When the system is to look, by the phone's clock in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Times {
    pub next: Option<u64>,
    /// When to look for what needs the account to be reached.
    pub online: Option<u64>,
}

/// What the system is to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Nothing where the times it was asked stand.
    pub times: Option<Times>,
    /// The messages whose notices are to go.
    pub withdraw: Vec<Id>,
}

/// What the system was last asked and in which life of the folder, where it
/// is known to have stored that.
pub type Asked = Option<(Life, Times)>;

/// Has the system do what is planned. Answers whether it stored that.
pub type Asks<'a> = &'a dyn Fn(&Plan) -> bool;

/// A message the user is to be told of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tell {
    pub id: Id,
    pub machine: Id,
    pub token: String,
    pub why: Why,
}

/// What a notice says.
#[derive(Debug, Clone, PartialEq)]
pub enum Says {
    This(Value),
    /// The user wants none of that machine or project.
    Unwanted,
    /// It can't be read now.
    Later,
}

/// The words could not be read now.
#[derive(Debug)]
pub struct Unread;

/// What is asked while messages are looked at.
pub trait World {
    /// The phone's time, in milliseconds.
    fn now(&self) -> u64;
    /// The page's words as they were last saved, where there are any.
    fn words(&self) -> Result<Option<Value>, Unread>;
    /// How the account says messages stand.
    fn stands(&self, ids: &[Id]) -> Result<Vec<Stand>, Error>;
    /// Whether the page sends a message on by itself.
    fn onward(&self, further: &Further) -> Onward;
    /// Whether the user looks at the session `token` of the machine.
    fn in_front(&self, machine: &str, token: &str) -> bool;
    /// What the notices of `tells` say, in their order.
    fn says(&self, tells: &[Tell]) -> Vec<Says>;
    /// Shows a notice that says `says` for `left` seconds, in place of the
    /// one with its id, and `only` there. Answers whether the system took it.
    fn show(&self, id: &Id, says: &Value, left: u64, only: bool) -> bool;
    fn asks(&self, plan: &Plan) -> bool;
}

/// What was found out of a message.
enum Found {
    /// It reaches no agent, or there is nothing to tell of it.
    Ends(Option<Why>),
    /// Not to be told now, `true` where the account was not reached.
    Again(bool),
    /// Its session moved and its words go on, unless it runs out before.
    GoesOn(Why),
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

    /// Whether the account may have it. The page writes down that it does
    /// as it is sealed, and its file here says whether a request ever left.
    fn may_have_left(&self, folder: &Folder) -> bool {
        let reached = self.mail()["reached"].as_str();
        reached.is_some_and(|reached| reached != "phone")
            || (folder.may_have_left(&self.id)).unwrap_or(self.mail()["tried"] == true)
    }

    /// When it is looked at, just after it ran out, for one that still waits and that no computer has.
    fn runs_out(&self) -> Option<u64> {
        let waits = matches!(self.state(), "waiting" | "sending") && !self.taken_back();
        let known = waits && (self.onward() || !self.may_be_there());
        self.lasts().filter(|_| known)
    }

    /// The same whoever may have it.
    fn lasts(&self) -> Option<u64> {
        let written = || Some(self.message["at"].as_u64()? + WAITS);
        Some(self.mail()["expires"].as_u64().or_else(written)? + AFTER)
    }

    /// Whether it ended for a reason that this phone alone knows.
    fn ended_here(&self, folder: &Folder) -> bool {
        !self.onward() && folder.stood(&self.id).is_some_and(Stood::ended_here)
    }

    /// What decides whether its words go on by themselves to the computer
    /// `to`, as the page asks it.
    fn further(&self, to: Id) -> Further {
        let missing = self.is("missingImages");
        let images = self.message["images"].as_array();
        Further {
            to,
            images: missing || images.is_some_and(|images| !images.is_empty()),
            missing,
            hops: self.message["hops"].as_u64().unwrap_or(0) as u32,
        }
    }

    /// Whether it is no more to be told of. What its computer `said` of it
    /// holds also while the page takes it to be held there.
    fn goes_on(&self, said: bool) -> bool {
        self.taken_back() || (self.state() == "held" && !said)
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

/// What is known of messages that were not sent, beside the sealed messages
/// in the folder, in one life of that.
pub struct Told {
    folder: Arc<Folder>,
    life: Life,
}

/// What is kept, for as long as nobody else may change it.
struct Held<'a> {
    folder: &'a Folder,
    life: Life,
    before: Kept,
    kept: Kept,
    withdraw: Vec<Id>,
    asked: MutexGuard<'a, Asked>,
}

impl Held<'_> {
    /// Takes in the page's words. The page has let go of a message that is
    /// not among them: taken, removed or sent anew.
    fn plan(&mut self, words: &Value, now: u64) {
        let mut before = std::mem::take(&mut self.kept);
        for one in messages(words) {
            let key = name(&one.id);
            if let Some(is) = self.planned(&one, before.remove(&key), now) {
                self.kept.insert(key, is);
            }
        }
        let shown = |is: &Is| matches!(is, Is::Told { .. } | Is::Shows { .. });
        let gone = before.iter().filter(|(_, is)| shown(is));
        self.withdraw.extend(gone.filter_map(|(id, _)| named(id)));
    }

    fn planned(&mut self, one: &One, before: Option<Is>, now: u64) -> Option<Is> {
        let out = one.runs_out();
        match before {
            Some(Is::Told { said, .. } | Is::Shows { said, .. }) if one.goes_on(said) => {
                self.withdraw.push(one.id);
                Some(Is::Done)
            }
            Some(Is::Shows { .. }) if one.onward() && out.is_some_and(|out| now < out) => {
                self.withdraw.push(one.id);
                out.map(|until| Is::Waits { until })
            }
            Some(Is::Told { .. } | Is::Shows { .. } | Is::Done | Is::Quiet) => before,
            Some(Is::Said { .. })
                if !one.taken_back() && !one.onward() && one.ended().is_none() =>
            {
                before
            }
            // Due until a look has settled it.
            _ if out.is_some() && one.ended_here(self.folder) => Some(Is::Waits { until: 0 }),
            Some(Is::Again { .. }) if out.is_some() => before,
            // One the page has ended since. Those that ended before they
            // were known here are old news.
            before => (out.map(|until| Is::Waits { until }))
                .or(before.and(one.ended()).map(|_| Is::Waits { until: 0 })),
        }
    }

    fn times(&self) -> Times {
        let mut times = Times::default();
        for is in self.kept.values() {
            let (at, of) = match *is {
                Is::Waits { until } => (until, &mut times.next),
                Is::Shows { from, .. } => (from, &mut times.next),
                Is::Again { until, online } | Is::Said { until, online, .. } => match online {
                    true => (until, &mut times.online),
                    false => (until, &mut times.next),
                },
                Is::Told { .. } | Is::Quiet | Is::Done => continue,
            };
            *of = Some(of.map_or(at, |of| of.min(at)));
        }
        times
    }

    /// Keeps what changed, whole or not at all.
    fn keep(&mut self) -> bool {
        if self.kept == self.before {
            return true;
        }
        let kept = serde_json::to_vec(&self.kept).map_err(std::io::Error::from);
        let kept = kept
            .and_then(|kept| self.folder.keep_told(&kept, self.life))
            .is_ok();
        if kept {
            self.before = self.kept.clone();
        }
        kept
    }

    /// Has the system look at `times`, and withdraw what is to go. What it
    /// is known to have stored it is not asked again, unless `anew`.
    fn ask(&mut self, times: Times, asks: Asks, anew: bool) -> bool {
        let asked = Some((self.life, times));
        if *self.asked == asked && self.withdraw.is_empty() && !anew {
            return true;
        }
        let withdraw = std::mem::take(&mut self.withdraw);
        let plan = Plan {
            times: Some(times),
            withdraw,
        };
        let stored = self.has(|| asks(&plan));
        *self.asked = asked.filter(|_| stored);
        stored
    }

    /// Has the system do something while the phone is in the account, which
    /// it does not leave meanwhile. Answers whether the system did.
    fn has(&self, does: impl FnOnce() -> bool) -> bool {
        self.folder.within(self.life).is_some_and(|_files| does())
    }

    /// Whether the system was asked something in this life and stored it.
    fn has_asked(&self) -> bool {
        self.asked.is_some_and(|(life, _)| life == self.life)
    }
}

impl Told {
    pub fn of(folder: Arc<Folder>, life: Life) -> Self {
        Told { folder, life }
    }

    /// The only way to what is kept, and none once the phone left the
    /// account.
    fn held(&self) -> Option<Held<'_>> {
        let asked = self.folder.telling();
        if self.folder.life() != self.life {
            return None;
        }
        let kept = self.folder.told();
        let kept: Kept = kept
            .and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default();
        Some(Held {
            folder: &self.folder,
            life: self.life,
            before: kept.clone(),
            kept,
            withdraw: vec![],
            asked,
        })
    }

    /// Has `save` write the page's words, or read them, and takes them in as
    /// it answers them.
    pub fn save<T, E>(
        &self,
        save: impl FnOnce() -> Result<(T, Option<Value>), E>,
        now: u64,
        asks: Asks,
    ) -> Result<T, E> {
        let mut held = self.held();
        let (answer, words) = save()?;
        if let Some((held, words)) = held.as_mut().zip(words) {
            held.plan(&words, now);
            if held.keep() {
                let times = held.times();
                held.ask(times, asks, false);
            }
        }
        Ok(answer)
    }

    /// Asks again for what the system did not store.
    pub fn owes(&self, asks: Asks) {
        let Some(mut held) = self.held() else {
            return;
        };
        let times = held.times();
        if !held.has_asked() && times != Times::default() {
            held.ask(times, asks, true);
        }
    }

    /// Has the system look at `now`, whatever else is planned.
    pub fn look_at(&self, now: u64, asks: Asks) -> bool {
        let Some(mut held) = self.held() else {
            return true;
        };
        let times = Times {
            next: Some(now),
            ..held.times()
        };
        held.ask(times, asks, true)
    }

    /// The user sees in their conversation that `ids` were not sent.
    pub fn seen(&self, ids: impl IntoIterator<Item = Id>, asks: Asks) {
        let Some(mut held) = self.held() else {
            return;
        };
        for id in ids {
            let before = held.kept.insert(name(&id), Is::Done);
            if matches!(before, Some(Is::Told { .. } | Is::Shows { .. })) {
                held.withdraw.push(id);
            }
        }
        if held.keep() {
            let times = held.times();
            held.ask(times, asks, false);
        }
    }

    /// Writes down what computers said of messages, which are not all of
    /// this phone, for the next [`look`](Told::look). The system is asked
    /// for one, where this process ends before its own. Answers whether it
    /// was written down.
    pub fn hear(&self, said: &[account_inbox::NotSent], now: u64, asks: Asks) -> bool {
        let Some(mut held) = self.held() else {
            return false;
        };
        for said in said {
            let is = held.kept.entry(name(&said.message)).or_insert(Is::Quiet);
            if !matches!(is, Is::Told { .. } | Is::Shows { .. } | Is::Done) {
                *is = Is::Said {
                    why: said.why,
                    until: now,
                    online: false,
                };
            }
        }
        let heard = held.keep();
        if heard {
            let times = Times {
                next: Some(now + MINUTE),
                ..held.times()
            };
            held.ask(times, asks, true);
        }
        heard
    }

    /// Looks at what ran out and at what computers said, and shows what the
    /// user is to be told. Answers whether the system is to run it again.
    pub fn look(&self, world: &dyn World) -> bool {
        let now = world.now();
        let (before, due) = {
            let Some(mut held) = self.held() else {
                return false;
            };
            let Ok(words) = world.words() else {
                return true;
            };
            let words = words.unwrap_or_default();
            held.plan(&words, now);
            let due = held.kept.iter().filter(|(_, is)| self.is_due(is, now));
            let due = due.map(|(id, is)| (id.clone(), *is)).collect::<Kept>();
            (words, due)
        };
        let found = self.find(&before, &due, world);
        let tells = {
            let Some(mut held) = self.held() else {
                return false;
            };
            let Ok(words) = world.words() else {
                return true;
            };
            let words = words.unwrap_or_default();
            held.plan(&words, world.now());
            for one in messages(&words) {
                let key = name(&one.id);
                let Some(is) = held.kept.get(&key).copied() else {
                    continue;
                };
                // It changed while the account was asked.
                let Some(found) = found.get(&key).filter(|_| due.get(&key) == Some(&is)) else {
                    continue;
                };
                match settled(&one, is, found, world.now()) {
                    Some(is) => held.kept.insert(key, is),
                    None => held.kept.remove(&key),
                };
            }
            if !held.keep() {
                return true;
            }
            if !held.withdraw.is_empty() {
                // The system is asked when to look once all is shown: that
                // ends the work this may run in.
                let plan = Plan {
                    times: None,
                    withdraw: std::mem::take(&mut held.withdraw),
                };
                held.has(|| world.asks(&plan));
            }
            tells(&words, &held.kept, world.now())
        };
        let says = match tells.is_empty() {
            true => vec![],
            false => world.says(&tells),
        };
        self.show(world, tells.iter().zip(says))
    }

    /// Whether a message that is so is looked at by `now`. The mark of the
    /// system's work may end one before.
    fn is_due(&self, is: &Is, now: u64) -> bool {
        match is {
            Is::Waits { .. } => true,
            Is::Again { until, .. } | Is::Said { until, .. } => *until <= now,
            _ => false,
        }
    }

    /// Finds out what became of those of `due`, with nothing held.
    fn find(&self, words: &Value, due: &Kept, world: &dyn World) -> BTreeMap<String, Found> {
        let now = world.now();
        let mut found = BTreeMap::new();
        let mut asks = vec![];
        for one in messages(words) {
            let key = name(&one.id);
            let Some(is) = due.get(&key) else {
                continue;
            };
            if let Some(why) = one.ended() {
                found.insert(key, Found::Ends(Some(why)));
                continue;
            }
            if let Is::Said { why, .. } = *is {
                found.insert(key, goes(&one, why, now, world));
                continue;
            }
            let until = match is {
                Is::Waits { until } => *until,
                _ => now,
            };
            let stood = self.folder.stood(&one.id).filter(|_| !one.onward());
            let ends = match stood {
                Some(Stood::ComputerGone) => Some(Why::ComputerGone),
                Some(Stood::Unreadable) => Some(Why::Unreadable),
                Some(Stood::ComputerGoneUnsure) => None,
                _ if until > now => continue,
                _ if !one.onward() && one.may_have_left(&self.folder) => {
                    asks.push(one);
                    continue;
                }
                _ => Some(Why::Waited),
            };
            found.insert(key, Found::Ends(ends));
        }
        if asks.is_empty() {
            return found;
        }
        let ids: Vec<Id> = asks.iter().map(|one| one.id).collect();
        let stands = world.stands(&ids);
        for one in &asks {
            let ended = stands.as_ref().map(|stands| {
                let stand = stands.iter().find(|stand| stand.id == one.id);
                ended(one, stand, now)
            });
            let ended = match ended {
                Ok(Some(Some(why))) => goes(one, why, now, world),
                Ok(Some(None)) => Found::Ends(None),
                Ok(None) => Found::Again(false),
                Err(_) => Found::Again(true),
            };
            found.insert(name(&one.id), ended);
        }
        found
    }

    /// Shows what is still to be told as its turn comes, and has the system
    /// look at what is left.
    fn show<'a>(&self, world: &dyn World, tells: impl Iterator<Item = (&'a Tell, Says)>) -> bool {
        let Some(mut held) = self.held() else {
            return false;
        };
        // The words may have changed while its texts were read.
        let Ok(words) = world.words() else {
            return true;
        };
        held.plan(&words.unwrap_or_default(), world.now());
        for (tell, says) in tells {
            let key = name(&tell.id);
            let Some(Is::Shows { why, said, .. }) = held.kept.get(&key).copied() else {
                continue;
            };
            let now = world.now();
            let is = match says {
                _ if world.in_front(&tell.machine.to_string(), &tell.token) => Is::Done,
                Says::Unwanted => Is::Quiet,
                Says::This(says) if held.has(|| world.show(&tell.id, &says, STANDS, false)) => {
                    Is::Told { why, said, at: now }
                }
                Says::This(_) | Says::Later => Is::Shows {
                    why,
                    said,
                    from: now + MINUTE,
                },
            };
            held.kept.insert(key, is);
        }
        // Not kept, the next look shows them again as they are.
        if !held.keep() {
            return true;
        }
        let times = held.times();
        !held.ask(times, &|plan| world.asks(plan), true)
    }

    /// Whether the notice with the id `id` is of a message.
    pub fn told(&self, id: &Id) -> bool {
        let is = self
            .held()
            .and_then(|held| held.kept.get(&name(id)).copied());
        matches!(is, Some(Is::Told { .. } | Is::Shows { .. }))
    }

    /// Says anew what the notice of the message `id` says, after the app was
    /// unlocked. Answers whether the system is to run it again.
    pub fn again(&self, id: &Id, world: &dyn World) -> bool {
        let told = |held: &mut Held| {
            let words = world.words()?.unwrap_or_default();
            held.plan(&words, world.now());
            let Some(Is::Told { why, at, .. }) = held.kept.get(&name(id)).copied() else {
                return Ok(None);
            };
            let left = STANDS.saturating_sub(world.now().saturating_sub(at) / 1000);
            let one = messages(&words).into_iter().find(|one| one.id == *id);
            let tell = one.and_then(|one| one.told(why));
            Ok::<_, Unread>(tell.filter(|_| left > 0).map(|tell| (tell, left)))
        };
        let Some(first) = self.held().map(|mut held| told(&mut held)) else {
            return false;
        };
        let tell = match first {
            Err(Unread) => return true,
            Ok(None) => return self.look(world),
            Ok(Some((tell, _))) => tell,
        };
        let says = world.says(std::slice::from_ref(&tell)).pop();
        let Some(mut held) = self.held() else {
            return false;
        };
        let left = match told(&mut held) {
            Err(Unread) => return true,
            Ok(told) => told.map(|(_, left)| left),
        };
        match (says, left) {
            (_, None) => {
                drop(held);
                self.look(world)
            }
            (Some(Says::This(says)), Some(left)) => !held.has(|| world.show(id, &says, left, true)),
            (Some(Says::Unwanted), _) => {
                drop(held);
                self.seen([*id], &|plan| world.asks(plan));
                false
            }
            (Some(Says::Later) | None, _) => true,
        }
    }
}

/// Whether the words of a message its computer refused for `why` go on. The
/// page sends them on also where the message may have come directly.
fn goes(one: &One, why: Why, now: u64, world: &dyn World) -> Found {
    let Why::Moved { to: Some(to) } = why else {
        return Found::Ends(Some(why));
    };
    if one.lasts().is_none_or(|out| out <= now) {
        return Found::Ends(Some(why));
    }
    match world.onward(&one.further(to)) {
        Onward::Collects => Found::GoesOn(why),
        Onward::CollectsNone | Onward::Gone => Found::Ends(Some(why)),
        Onward::Later => Found::Again(true),
    }
}

/// What is kept from `now` on of a message that was `is`.
fn settled(one: &One, is: Is, found: &Found, now: u64) -> Option<Is> {
    let of_computer = match is {
        Is::Said { why, .. } => Some(why),
        _ => None,
    };
    Some(match *found {
        Found::Ends(None) => Is::Quiet,
        Found::Ends(Some(why)) => Is::Shows {
            why,
            said: of_computer.is_some(),
            from: now,
        },
        Found::GoesOn(why) => Is::Said {
            why,
            until: one.lasts()?,
            online: false,
        },
        Found::Again(online) => {
            // Not at once: an account that fails can be reached.
            let until = now + if online { MINUTE } else { AGAIN };
            match of_computer {
                Some(why) => Is::Said { why, until, online },
                None => Is::Again { until, online },
            }
        }
    })
}

/// The messages to be told of by `now`.
fn tells(words: &Value, kept: &Kept, now: u64) -> Vec<Tell> {
    let words = messages(words).into_iter();
    let tells = words.filter_map(|one| match kept.get(&name(&one.id)) {
        Some(Is::Shows { why, from, .. }) if *from <= now => one.told(*why),
        _ => None,
    });
    tells.collect()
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
        // The phone's clock may be ahead of the account's, which ends it.
        MessageState::Waiting | MessageState::Arriving | MessageState::Unknown => None,
        MessageState::Taken | MessageState::TakenBack => Some(None),
        MessageState::Expired => Some(waited),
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
        Why::Unreadable => "it could not be read",
        Why::Moved { .. } => "the session moved to another machine",
        Why::Refused => "the computer refused the message",
    }
}

#[cfg(test)]
#[path = "not_sent_tests.rs"]
mod tests;
