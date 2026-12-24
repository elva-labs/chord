//! Collects what phones left for this machine in the account's mailbox.
//!
//! A message goes from the mailbox to an agent in steps that each leave it
//! whole in one place at least: its envelope is written down here, it is
//! claimed in the account, which is what a phone that takes it back loses
//! to, its words are kept, and it is handed over as any other that waits
//! for its session. The images of one that has any are read before it is
//! claimed, which deletes the account's own. After a crash the next visit goes on from what was
//! written down. A message that came directly as well owes the same claim.
//!
//! One thread visits the mailbox when told something may wait there and
//! every [`REGULAR`], or every [`FED`] while this machine reads the
//! account's feed, which says when something waits. While it does, the
//! account's device list says that this machine collects messages: a phone
//! leaves none for a machine that is not marked so. An account without a mailbox is asked about one now
//! and then and nothing else happens.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use chord_link::account_crypto::wire::{
    Id, MessageContent, MessageState, MessagesCapability, MessagesState, RefusalReason,
    MESSAGE_SECONDS,
};
use chord_link::account_devices::Collects;
use chord_link::account_inbox::Why;
use chord_link::account_mail::{self, Claimed, Fetched, Letters, Mail, Part, Phone};
use chord_link::account_signin::Client;

use crate::api::answers::Stands;
use crate::caller::{acting, By};
use crate::integrated::now_millis;
use crate::taken::{Body, Mailed, Row, Sender, Signed, State, Taken, Vouched, Waits};
use crate::Core;

#[path = "mailbox_parts.rs"]
mod parts;

use parts::Images;

/// How often the mailbox is read without being told to.
const REGULAR: Duration = Duration::from_secs(5 * 60);

/// The same while the account's feed is read here, and how long after a
/// read of it that is taken to go on.
const FED: Duration = Duration::from_secs(60 * 60);
const FEED_GOES_ON: Duration = Duration::from_secs(15 * 60);

/// How long the mark in the device list is taken to stand as it was left.
const MARKED: Duration = Duration::from_secs(60 * 60);

/// How often an account whose mailbox is off is asked again.
const OFF: Duration = Duration::from_secs(60 * 60);

/// How long a message in a run waits for the account's word on its phone.
const ASKED: Duration = Duration::from_secs(10);

/// The least time between two such questions, however often a hint comes.
const OFF_LEAST: Duration = Duration::from_secs(5 * 60);

/// How long a session that could not be started is left alone.
const NOT_STARTED: Duration = Duration::from_secs(30 * 60);

/// How long a session must be missing before its message is refused, and an
/// image of the message.
const MISSING: Duration = Duration::from_secs(10 * 60);

/// How long a message waits for the one it names before it, where that is
/// not known here, and where it is known and waits itself.
const UNKNOWN_BEFORE: Duration = Duration::from_secs(2 * 60);
const KNOWN_BEFORE: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a message that came directly waits for its claim.
const CLAIM_WAIT: Duration = Duration::from_secs(2);

/// How old a message is when no agent is given it any more, which is how
/// long the account keeps one, and how far ahead of this machine's clock it
/// may say it was written. It holds for every way a message comes, and for
/// one that waits here. Both together stay under how long a taken message is
/// remembered, so one that comes again after it was forgotten is too old.
const OLDEST: u64 = MESSAGE_SECONDS;
const AHEAD: u64 = 24 * 60 * 60;
const _: () = assert!(OLDEST + AHEAD < crate::taken::KEEP.as_secs());

/// The account's mailbox as this machine reaches it.
pub(crate) trait Post: Send + Sync {
    /// Opens it with the keys the machine holds now.
    fn open(&self) -> Result<Box<dyn Opened>, String>;
}

/// The mailbox for one visit.
pub(crate) trait Opened {
    /// This machine, as the account knows it.
    fn me(&self) -> Id;
    /// Has the device list say what this machine collects of the messages
    /// phones leave.
    fn mark(&self, collects: Collects) -> Result<(), String>;
    fn offers(&self) -> Result<MessagesCapability, String>;
    fn read(&self, take: &mut dyn FnMut(Mail)) -> Result<(), String>;
    fn phone(&self, from: &Id) -> Result<Phone, String>;
    /// What the envelope holds, `None` where that can't be read any more.
    /// An error is no answer.
    fn content(
        &self,
        message: &Id,
        from: &Id,
        sealed: &[u8],
    ) -> Result<Option<MessageContent>, String>;
    /// Reads part `number` of a message. `None` where the message does not
    /// wait any more, and an error is no answer.
    fn part(&self, message: &Id, number: u32, part: &Part) -> Result<Option<Fetched>, String>;
    /// What the images of a message hold, from the envelopes of its parts.
    /// The answers are as of [`Opened::content`].
    fn images(
        &self,
        message: &Id,
        from: &Id,
        content: &MessageContent,
        parts: &[Vec<u8>],
    ) -> Result<Option<Vec<account_mail::Opened>>, String>;
    /// Claims the message, which has the account delete the parts it has of
    /// its images. An error is no answer.
    fn claim(&self, message: &Id, from: &Id, written: u64) -> Result<Claimed, String>;
    /// Ends the message in the account. `moved_to` is the machine its
    /// session went to. False where this machine had claimed it before.
    fn refuse(
        &self,
        message: &Id,
        reason: RefusalReason,
        moved_to: Option<Id>,
    ) -> Result<bool, String>;
}

impl Post for Client {
    fn open(&self) -> Result<Box<dyn Opened>, String> {
        let letters = Letters::open(self).map_err(|error| error.to_string())?;
        Ok(Box::new(letters))
    }
}

impl Opened for Letters {
    fn me(&self) -> Id {
        *self.device()
    }

    fn mark(&self, collects: Collects) -> Result<(), String> {
        self.mark_collects(collects)
            .map_err(|error| error.to_string())
    }

    fn offers(&self) -> Result<MessagesCapability, String> {
        Letters::offers(self).map_err(|error| error.to_string())
    }

    fn read(&self, take: &mut dyn FnMut(Mail)) -> Result<(), String> {
        Letters::read(self, take).map_err(|error| error.to_string())
    }

    fn phone(&self, from: &Id) -> Result<Phone, String> {
        Letters::phone(self, from).map_err(|error| error.to_string())
    }

    fn content(
        &self,
        message: &Id,
        from: &Id,
        sealed: &[u8],
    ) -> Result<Option<MessageContent>, String> {
        Letters::content(self, message, from, sealed).map_err(|error| error.to_string())
    }

    fn part(&self, message: &Id, number: u32, part: &Part) -> Result<Option<Fetched>, String> {
        use chord_link::account_api::Error;
        match Letters::part(self, message, number, part) {
            Ok(fetched) => Ok(Some(fetched)),
            Err(Error::NotFound) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn images(
        &self,
        message: &Id,
        from: &Id,
        content: &MessageContent,
        parts: &[Vec<u8>],
    ) -> Result<Option<Vec<account_mail::Opened>>, String> {
        Letters::images(self, message, from, content, parts).map_err(|error| error.to_string())
    }

    fn claim(&self, message: &Id, from: &Id, written: u64) -> Result<Claimed, String> {
        Letters::claim(self, message, from, written, true).map_err(|error| error.to_string())
    }

    fn refuse(
        &self,
        message: &Id,
        reason: RefusalReason,
        moved_to: Option<Id>,
    ) -> Result<bool, String> {
        use chord_link::account_api::Error;
        match Letters::refuse(self, message, reason, moved_to) {
            Ok(state) => Ok(state != MessageState::Taken),
            Err(Error::NotFound) => Ok(true),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// The id a phone gives a message, as the account writes it.
fn mail_id(message: &str) -> Option<Id> {
    let id = uuid::Uuid::parse_str(message).ok()?;
    // Only the form the phone writes names the same row again.
    (id.to_string() == message).then(|| Id::from(*id.as_bytes()))
}

pub(crate) fn message_id(id: &Id) -> String {
    uuid::Uuid::from_bytes(id.0).to_string()
}

fn from(signed: &Signed) -> Option<Id> {
    signed.from.parse().ok()
}

/// Whether the account can know the message by these.
pub(crate) fn names(message: &str, signed: &Signed) -> bool {
    mail_id(message).is_some() && from(signed).is_some()
}

/// Whether a message signed at `written` is of a time it can be of.
pub(crate) fn timely(written: u64) -> bool {
    !too_far_ahead(written) && !too_old(written)
}

/// Whether a message says it was written further ahead of this machine's
/// clock than any phone's clock is taken to be.
pub(crate) fn too_far_ahead(written: u64) -> bool {
    written > now_millis() / 1_000 + AHEAD
}

/// Whether a message written at `written`, in seconds, is given to no agent
/// any more.
pub(crate) fn too_old(written: u64) -> bool {
    (now_millis() / 1_000).saturating_sub(written) >= OLDEST
}

/// Why a message this machine had claimed is no agent's once its session
/// moved without it. The account calls it taken, so its phone does not send
/// the words on, and no machine is named.
pub(crate) const STAYED: Why = Why::Moved { to: None };

/// The collector of a core.
pub struct Mailbox {
    post: Arc<dyn Post>,
    /// Whether other devices may open this machine, whose messages are
    /// collected only then.
    open: Box<dyn Fn() -> bool + Send + Sync>,
    told: Mutex<bool>,
    wake: Condvar,
    /// What the account last said of its mailbox, and when.
    known: Mutex<Option<(MessagesCapability, Instant)>>,
    /// Whether it last said that it has one, which an account that is not
    /// reached now does not change.
    collects: Mutex<Option<bool>>,
    /// What the device list was last left saying of this machine, by the
    /// device it was then, and when.
    marked: Mutex<Option<(Id, Collects, Instant)>>,
    /// When the account's feed was last read here.
    fed: Mutex<Option<Instant>>,
    /// The sessions that could not be started, and when.
    not_started: Mutex<HashMap<String, Instant>>,
    /// The messages whose session is not here, and since when.
    missing: Mutex<HashMap<String, Instant>>,
    /// The parts of images that the account does not have, each by its
    /// message and number, and since when.
    lost: Mutex<HashMap<(String, u32), Instant>>,
    /// The messages the account last listed as not claimed.
    listed: Mutex<HashSet<String>>,
    /// The last visit left a message for its session.
    waits: AtomicBool,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Mailbox {
    pub(crate) fn new(post: Arc<dyn Post>, open: Box<dyn Fn() -> bool + Send + Sync>) -> Self {
        Mailbox {
            post,
            open,
            told: Mutex::new(true),
            wake: Condvar::new(),
            known: Mutex::default(),
            collects: Mutex::default(),
            marked: Mutex::default(),
            fed: Mutex::default(),
            not_started: Mutex::default(),
            missing: Mutex::default(),
            lost: Mutex::default(),
            listed: Mutex::default(),
            waits: AtomicBool::new(false),
        }
    }

    /// Whether it is read now.
    pub(crate) fn is_open(&self) -> bool {
        (self.open)()
    }

    /// Something may wait in the mailbox.
    pub fn hint(&self) {
        *lock(&self.told) = true;
        self.wake.notify_one();
    }

    /// The account's feed was read, which said whether something waits.
    pub(crate) fn feed_read(&self, mail: bool) {
        *lock(&self.fed) = Some(Instant::now());
        if mail {
            self.hint();
        }
    }

    /// Has the account's list say what is collected here. Not being able to
    /// is tried again by the next visit.
    fn mark(&self, opened: &dyn Opened, collects: Collects) -> Result<(), String> {
        let mut marked = lock(&self.marked);
        let me = opened.me();
        let stands = marked
            .is_some_and(|(of, said, at)| of == me && said == collects && at.elapsed() < MARKED);
        if !stands {
            *marked = None;
            opened.mark(collects)?;
            *marked = Some((me, collects, Instant::now()));
        }
        Ok(())
    }

    /// Other devices may not open this machine, so nothing is read and no
    /// phone is to leave more. The messages that came along with a session
    /// that moved here go on all the same. Answers when to look again.
    pub(crate) fn rests(&self, core: &Core, taken: &Taken) -> Duration {
        self.waits.store(false, Ordering::SeqCst);
        let told = self.post.open().and_then(|opened| {
            if self.has_mail(&*opened)? {
                self.mark(&*opened, Collects::Nothing)?;
            }
            self.settle(core, taken, &*opened, |row| row.along)
        });
        match told {
            Ok(soon) => {
                self.waits.store(soon.is_some(), Ordering::SeqCst);
                soon.map_or(OFF, |soon| soon.min(OFF))
            }
            Err(_) => REGULAR,
        }
    }

    /// A session may be there now that a message waits for.
    pub(crate) fn sessions_changed(&self) {
        if self.waits.load(Ordering::SeqCst) {
            self.hint();
        }
    }

    /// Whether it was told since it was last asked that something may wait.
    #[cfg(test)]
    pub(crate) fn was_told(&self) -> bool {
        std::mem::take(&mut *lock(&self.told))
    }

    /// Has the session of `message`, and those of its parts found missing,
    /// have been missing for `by`.
    #[cfg(test)]
    pub(crate) fn missing_for(&self, message: &str, by: Duration) {
        let since = Instant::now().checked_sub(by).expect("a clock past that");
        lock(&self.missing).insert(message.into(), since);
        for ((of, _), at) in lock(&self.lost).iter_mut() {
            if of == message {
                *at = since;
            }
        }
    }

    /// Waits for a hint, at most `most`.
    fn rest(&self, most: Duration) {
        let told = lock(&self.told);
        let (mut told, _) = self
            .wake
            .wait_timeout_while(told, most, |told| !*told)
            .unwrap_or_else(|e| e.into_inner());
        *told = false;
    }

    /// Whether the account has a mailbox, as far as it ever said.
    pub(crate) fn collects(&self) -> Option<bool> {
        *lock(&self.collects)
    }

    /// Asks the account whether `phone` was removed, and waits for the
    /// answer no longer than [`ASKED`].
    pub(crate) fn ask(self: &Arc<Self>, phone: &str) -> Vouched {
        if !self.is_open() {
            return Vouched::Unknown(Waits::Closed);
        }
        self.ask_also_closed(phone)
    }

    /// The same, also while other devices may not open this machine.
    pub(crate) fn ask_also_closed(self: &Arc<Self>, phone: &str) -> Vouched {
        let Ok(phone) = phone.parse::<Id>() else {
            return Vouched::Unknown(Waits::Account);
        };
        let of = Arc::clone(self);
        let (send, answer) = mpsc::channel();
        let asked = std::thread::Builder::new()
            .name("phone".into())
            .spawn(move || {
                let _ = send.send(of.phone_now(&phone));
            });
        match asked.ok().and_then(|_| answer.recv_timeout(ASKED).ok()) {
            Some(Ok(Phone::Allowed(_))) => Vouched::Yes,
            Some(Ok(Phone::Gone)) => Vouched::Removed,
            _ => Vouched::Unknown(Waits::Account),
        }
    }

    /// What the account says of the phone `from` now. A visit reads the
    /// devices once, so its own answer may be older than a removal.
    pub(crate) fn phone_now(&self, from: &Id) -> Result<Phone, String> {
        self.post.open()?.phone(from)
    }

    /// Whether the account has a mailbox to read, asked again only after a
    /// while where it had none or takes no images.
    fn has_mail(&self, opened: &dyn Opened) -> Result<bool, String> {
        let mut known = lock(&self.known);
        if let Some((offers, at)) = *known {
            let on = offers.state != MessagesState::Off;
            let again = match (on, offers.parts) {
                (true, true) => None,
                (true, false) => Some(OFF),
                (false, _) => Some(OFF_LEAST),
            };
            if again.is_none_or(|again| at.elapsed() < again) {
                return Ok(on);
            }
        }
        let offers = opened.offers()?;
        let on = offers.state != MessagesState::Off;
        *known = Some((offers, Instant::now()));
        *lock(&self.collects) = Some(on);
        Ok(on)
    }

    /// What is collected here of an account with a mailbox: messages with
    /// images only where that says that it takes them.
    fn takes(&self) -> Collects {
        match *lock(&self.known) {
            Some((MessagesCapability { parts: true, .. }, _)) => Collects::All,
            _ => Collects::Words,
        }
    }

    /// Reads the mailbox and takes every message as far as it can go now.
    /// Answers when to look again.
    pub(crate) fn visit(&self, core: &Core, taken: &Taken) -> Duration {
        self.waits.store(false, Ordering::SeqCst);
        let fed = lock(&self.fed).is_some_and(|at| at.elapsed() < FEED_GOES_ON);
        let mut again = if fed { FED } else { REGULAR };
        let visited = self.post.open().and_then(|opened| {
            let mail = self.has_mail(&*opened)?;
            if mail {
                if self.mark(&*opened, self.takes()).is_err() {
                    again = REGULAR;
                }
                self.write_down(core, taken, &*opened)?;
                if self.waits.load(Ordering::SeqCst) {
                    again = REGULAR;
                }
            } else {
                again = OFF;
            }
            self.settle(core, taken, &*opened, |_| true)
        });
        match visited {
            Ok(soon) => {
                self.waits.fetch_or(soon.is_some(), Ordering::SeqCst);
                again = soon.map_or(again, |soon| soon.min(again));
            }
            // Signed out, or not to be reached: the next visit does it.
            Err(_) => *lock(&self.known) = None,
        }
        again
    }

    /// Keeps what the mailbox holds for this machine, before any of it is
    /// claimed.
    pub(crate) fn write_down(
        &self,
        core: &Core,
        taken: &Taken,
        opened: &dyn Opened,
    ) -> Result<(), String> {
        let mut mail = vec![];
        opened.read(&mut |one| mail.push(one))?;
        *lock(&self.listed) = letters(&mail);
        self.answers(core, taken, opened, &mail);
        for one in mail {
            match one {
                Mail::Letter(letter) if timely(letter.written) => {
                    let label = match opened.phone(&letter.from)? {
                        Phone::Allowed(label) => label,
                        Phone::Gone | Phone::Withheld => continue,
                    };
                    taken.mailed(&Mailed {
                        message: &message_id(&letter.id),
                        session: &letter.content.session,
                        signed: &Signed {
                            from: letter.from.to_string(),
                            written: letter.written,
                        },
                        sealed: letter.sealed.as_slice(),
                        after: letter.content.after.as_ref().map(message_id).as_deref(),
                        label: &label,
                        parts: &letter.parts,
                    })?;
                }
                // The account ends one that is too old by itself.
                Mail::Letter(_) => {}
                // It went to its request above, and is no agent's to read.
                Mail::Reply(_) => {}
                Mail::Unreadable { id, from } => {
                    if opened.refuse(&id, RefusalReason::Unreadable, None)? {
                        core.not_sent(&from, &id, "", Why::Unreadable);
                    }
                }
                Mail::AskedBack { id, from, written } => {
                    if core.leaves_with(taken, &message_id(&id)) {
                        // Listed again until the move has ended.
                        continue;
                    }
                    core.take_back_mailed(taken, &message_id(&id));
                    // Claimed again, it is no longer listed.
                    opened.claim(&id, &from, written)?;
                }
            }
        }
        Ok(())
    }

    /// Has the answers phones left used, each by the request it is for, and
    /// those an earlier visit could not settle. An agent that waits for one
    /// goes on before it is given more to read. One that fails is left for the
    /// next visit, and holds up neither the others nor the messages.
    fn answers(&self, core: &Core, taken: &Taken, opened: &dyn Opened, mail: &[Mail]) {
        let mut replies = taken.answers_waiting();
        let mut listed = HashSet::new();
        for one in mail {
            match one {
                Mail::AskedBack { id, .. } => {
                    core.take_back_answer_mailed(taken, id);
                    replies.remove(&message_id(id));
                }
                Mail::Reply(reply) => {
                    listed.insert(message_id(&reply.id));
                    replies.insert(message_id(&reply.id), (**reply).clone());
                }
                _ => {}
            }
        }
        for (id, reply) in &replies {
            let listed = listed.contains(id);
            match core.answer_mailed(self, taken, opened, reply, listed) {
                Ok(Stands::Settled) => {}
                Ok(Stands::Waits) | Err(_) => self.waits.store(true, Ordering::SeqCst),
            }
        }
    }

    /// Goes through the messages of `which` that have not come to their end,
    /// until none goes further.
    fn settle(
        &self,
        core: &Core,
        taken: &Taken,
        opened: &dyn Opened,
        which: impl Fn(&Row) -> bool,
    ) -> Result<Option<Duration>, String> {
        loop {
            let rows = taken.in_the_mail()?;
            let still = |id: &String| rows.iter().any(|row| row.message == *id);
            lock(&self.missing).retain(|id, _| still(id));
            lock(&self.lost).retain(|(id, _), _| still(id));
            let (mut went, mut soon) = (false, None::<Duration>);
            for row in rows.into_iter().filter(&which) {
                // A row before it may have changed this one's.
                let Some(row) = taken.row(&row.message)? else {
                    continue;
                };
                match self.step(core, taken, opened, &row)? {
                    Step::Went => went = true,
                    Step::Stays => {}
                    Step::Waits(wait) => {
                        soon = Some(soon.map_or(wait, |soon| soon.min(wait)));
                    }
                }
            }
            if !went {
                return Ok(soon);
            }
        }
    }

    /// Has the claims the messages of `session` still owe answered, as it is
    /// about to leave this machine: the account knows them as this
    /// machine's. One the account still lists is not, nor one whose images
    /// were not all read, and those stay there.
    pub(crate) fn claims_owed(
        &self,
        core: &Core,
        taken: &Taken,
        session: &str,
    ) -> Result<(), String> {
        let mut rows = taken.in_the_mail()?;
        rows.retain(|row| {
            row.session == session && row.claim.as_ref().is_some_and(|claim| claim.owed)
        });
        rows.retain(|row| row.unclaimed() || row.body.is_some());
        if rows.is_empty() {
            return Ok(());
        }
        let opened = self.post.open()?;
        if rows.iter().any(Row::unclaimed) {
            let mut mail = vec![];
            opened.read(&mut |one| mail.push(one))?;
            let listed = letters(&mail);
            for row in std::mem::take(&mut rows) {
                let stays = row.unclaimed()
                    && (listed.contains(&row.message) || taken.lacks_parts(&row.message)?);
                if !stays {
                    rows.push(row);
                }
            }
        }
        for row in &rows {
            if row.unclaimed() {
                self.claimed_before(core, taken, &*opened, row)?;
            } else {
                self.step(core, taken, &*opened, row)?;
            }
        }
        Ok(())
    }

    /// Keeps the words of a message the account gave this machine as it
    /// ended before it wrote that down. No run is handed it here. An error
    /// says that it still can't be told.
    fn claimed_before(
        &self,
        core: &Core,
        taken: &Taken,
        opened: &dyn Opened,
        row: &Row,
    ) -> Result<(), String> {
        const NOT_YET: &str = "Your account did not say yet what a message from a phone holds.";
        let known = row
            .claim
            .as_ref()
            .and_then(|claim| Some((mail_id(&row.message)?, from(&claim.signed)?, claim)));
        let Some((id, from, claim)) = known else {
            return taken.claimed(&row.message, "", None);
        };
        let sealed = row.sealed.as_deref().unwrap_or_default();
        let kept = match opened.phone(&from)? {
            Phone::Withheld => return Err(NOT_YET.into()),
            Phone::Gone => None,
            Phone::Allowed(label) => {
                let content = opened.content(&id, &from, sealed);
                match content.map_err(|_| NOT_YET)? {
                    None => None,
                    Some(content) => {
                        let ids = (&id, &from);
                        let images =
                            parts::kept_images(taken, opened, &row.message, ids, &content)?;
                        let images = match images {
                            Images::Here(images) => Some(images),
                            Images::Wait(_) => return Err(NOT_YET.into()),
                            Images::Ended | Images::Unreadable => None,
                        };
                        images.map(|images| Body {
                            user_request: None,
                            text: content.text,
                            images,
                            answering: vec![],
                            by: By {
                                client: String::new(),
                                label,
                            },
                        })
                    }
                }
            }
        };
        let claimed = opened.claim(&id, &from, claim.signed.written)?;
        if claimed == Claimed::NoMailbox {
            return Err(NOT_YET.into());
        }
        let kept = kept.filter(|_| !stops(claimed));
        if kept.is_none() {
            taken.settle(&row.message, ended(row, claimed));
        }
        let held = core.sessions_held();
        let held = held.into_iter().find(|held| held.token == row.session);
        let harness = held.map(|held| held.harness).unwrap_or_default();
        taken.claimed(&row.message, &harness, kept.as_ref())
    }

    /// Refuses a message the account gave this machine before its words were
    /// kept. The account has no reason for it, so its phone is told `why`
    /// here.
    pub(crate) fn refuse_left(
        &self,
        (core, taken): (&Core, &Taken),
        opened: &dyn Opened,
        row: &Row,
        (id, from, written): (&Id, &Id, u64),
        why: Why,
    ) -> Result<Step, String> {
        let (state, why) = match opened.claim(id, from, written)? {
            Claimed::NoMailbox => return Ok(Step::Waits(REGULAR)),
            claimed if stops(claimed) => (ended(row, claimed), was_refused(row)),
            _ => (State::Refused, why),
        };
        if state == State::Refused {
            core.let_go(taken, row, state, why);
        } else {
            taken.settle(&row.message, state);
        }
        taken.claimed(&row.message, "", None)?;
        Ok(Step::Went)
    }

    /// Refuses a message that is still the account's and whose session went
    /// to the machine `to`, so that its phone sends it there. No run is
    /// given it meanwhile, also where it comes directly. Where the answer is
    /// lost that goes on until the account says how the message stands.
    fn refuse_moved(
        &self,
        (core, taken): (&Core, &Taken),
        opened: &dyn Opened,
        row: &Row,
        known: (&Id, &Id, u64),
        to: Option<Id>,
    ) -> Result<Step, String> {
        if !still_there(taken, row)? {
            return Ok(Step::Waits(REGULAR));
        }
        if let Err(error) = taken.refuses(&row.message, to.map(|to| to.to_string()).as_deref()) {
            taken.leave(&row.message);
            return Err(error);
        }
        let refused = opened.refuse(known.0, RefusalReason::SessionMoved, to);
        if refused != Ok(true) {
            taken.leave(&row.message);
        }
        if !refused? {
            return self.refuse_left((core, taken), opened, row, known, STAYED);
        }
        core.let_go(taken, row, State::Refused, Why::Moved { to });
        taken.claimed(&row.message, "", None)?;
        Ok(Step::Went)
    }

    /// Ends a message that is still the account's and that this machine can
    /// give to no agent, for `reason`, and has its phone told `why`. One that
    /// came directly by now is its run's, and nothing is said of it.
    fn refuse_here(
        &self,
        (core, taken): (&Core, &Taken),
        opened: &dyn Opened,
        row: &Row,
        known: (&Id, &Id, u64),
        (reason, why): (RefusalReason, Why),
        ended: State,
    ) -> Result<Step, String> {
        if !still_there(taken, row)? {
            return Ok(Step::Waits(REGULAR));
        }
        let step = match opened.refuse(known.0, reason, None) {
            Ok(true) => {
                if ended == State::Refused {
                    core.let_go(taken, row, ended, why);
                } else {
                    taken.settle(&row.message, ended);
                }
                taken.claimed(&row.message, "", None).map(|()| Step::Went)
            }
            Ok(false) => self.refuse_left((core, taken), opened, row, known, why),
            Err(error) => Err(error),
        };
        if !matches!(step, Ok(Step::Went)) {
            taken.leave(&row.message);
        }
        step
    }

    fn step(
        &self,
        core: &Core,
        taken: &Taken,
        opened: &dyn Opened,
        row: &Row,
    ) -> Result<Step, String> {
        let Some(claim) = &row.claim else {
            let Sender::Device(from) = &row.sender else {
                return Ok(Step::Stays);
            };
            // Its phone reached this machine, and starts the session itself.
            let goes_on = core.live_run(&row.session).is_some() || row.too_old();
            return match from.parse() {
                Ok(from) if goes_on => self.left(core, taken, opened, row, &from),
                _ => Ok(Step::Stays),
            };
        };
        let (Some(id), Some(from)) = (mail_id(&row.message), from(&claim.signed)) else {
            taken.claimed(&row.message, "", None)?;
            return Ok(Step::Stays);
        };
        let known = (&id, &from, claim.signed.written);
        let ask = || opened.claim(&id, &from, claim.signed.written);
        if !row.unclaimed() {
            if claim.owed {
                if stops(ask()?) {
                    core.take_back_mailed(taken, &row.message);
                }
                taken.claimed(&row.message, "", None)?;
                return Ok(Step::Went);
            }
            return self.left(core, taken, opened, row, &from);
        }
        let over = |message: &str, state| {
            taken.settle(message, state);
            taken.claimed(message, "", None).map(|()| Step::Went)
        };
        let gone = |message: &str| over(message, State::Passed);
        let label = match opened.phone(&from)? {
            Phone::Allowed(label) => label,
            Phone::Gone => return gone(&row.message),
            Phone::Withheld => return Ok(Step::Waits(REGULAR)),
        };
        let sealed = row.sealed.as_deref().unwrap_or_default();
        let content = match opened.content(&id, &from, sealed) {
            Ok(Some(content)) => content,
            // Written to who this machine was before it signed in again.
            Ok(None) => return gone(&row.message),
            Err(_) => return Ok(Step::Waits(REGULAR)),
        };
        // Also where it was claimed in time and a crash kept that from being
        // heard. The account says whether it was refused before.
        if !timely(claim.signed.written) {
            // One that came directly by now is its run's.
            if !still_there(taken, row)? {
                return Ok(Step::Waits(REGULAR));
            }
            let claimed = ask().inspect_err(|_| taken.leave(&row.message))?;
            // One the account ended itself is told by its phone.
            if stops(claimed) {
                return over(&row.message, ended(row, claimed));
            }
            core.let_go(taken, row, ended(row, claimed), Why::Waited);
            taken.claimed(&row.message, "", None)?;
            return Ok(Step::Went);
        }
        match core.went_on(&row.session) {
            WentOn::Here => {}
            // The end of the move has the mailbox visited.
            WentOn::Unsettled => return Ok(Step::Waits(REGULAR)),
            WentOn::To(to) => {
                let listed = lock(&self.listed).contains(&row.message);
                if !listed && !taken.lacks_parts(&row.message)? {
                    return self.refuse_left((core, taken), opened, row, known, STAYED);
                }
                return self.refuse_moved((core, taken), opened, row, known, to);
            }
        }
        if let Some(wait) = self.behind(core, taken, row)? {
            return Ok(Step::Waits(wait));
        }
        let refuse = |reason, why, ended| {
            self.refuse_here((core, taken), opened, row, known, (reason, why), ended)
        };
        if core.lacks_session(&row.session) {
            let since = *lock(&self.missing)
                .entry(row.message.clone())
                .or_insert_with(Instant::now);
            let left = MISSING.saturating_sub(since.elapsed());
            if !left.is_zero() {
                return Ok(Step::Waits(left));
            }
            return refuse(RefusalReason::SessionGone, Why::SessionGone, State::Refused);
        }
        lock(&self.missing).remove(&row.message);
        if !content.images.is_empty() && self.cannot_start(core, &row.session) {
            return Ok(Step::Waits(NOT_STARTED));
        }
        let unreadable = |why, ended| refuse(RefusalReason::Unreadable, why, ended);
        let images = match self.images(taken, opened, row, (&id, &from), &content)? {
            Images::Here(images) => images,
            Images::Wait(wait) => return Ok(Step::Waits(wait)),
            Images::Unreadable => return unreadable(Why::Unreadable, State::Refused),
            // One that ended stays as it did.
            Images::Ended => return unreadable(was_refused(row), ended(row, Claimed::Ended)),
        };
        let by = By {
            client: String::new(),
            label,
        };
        let Some(run) = self.run(core, &row.session, Some(by.clone())) else {
            return Ok(Step::Waits(NOT_STARTED));
        };
        if !images.is_empty() {
            taken.claims_parts(&row.message)?;
        }
        match ask()? {
            Claimed::Taken { asked_back: false } => {}
            claimed @ (Claimed::Taken { asked_back: true } | Claimed::Ended) => {
                return over(&row.message, ended(row, claimed));
            }
            Claimed::NoMailbox => return Ok(Step::Waits(REGULAR)),
        }
        let body = Body {
            user_request: None,
            text: content.text,
            images,
            answering: vec![],
            by,
        };
        taken.claimed(&row.message, &core.harness_of(&run), Some(&body))?;
        self.give(core, taken, &run, &row.message, &from)
    }

    /// How long the message of `row` still waits for the one before it.
    fn behind(&self, core: &Core, taken: &Taken, row: &Row) -> Result<Option<Duration>, String> {
        if row.after.is_some() {
            // Said before it is looked at, so that one that goes meanwhile
            // has the mailbox visited again.
            self.waits.store(true, Ordering::SeqCst);
        }
        core.waits_for(taken, row)
    }

    /// Hands over a message of the device `from` that waits here with its
    /// words.
    fn left(
        &self,
        core: &Core,
        taken: &Taken,
        opened: &dyn Opened,
        row: &Row,
        from: &Id,
    ) -> Result<Step, String> {
        if taken.is_open(&row.message) {
            // A run has it, and its agent may take it at any moment.
            if matches!(opened.phone(from)?, Phone::Gone) {
                if let Some(run) = core.live_run(&row.session) {
                    crate::integrated::drop_removed(&core.integrated, &run, &row.message);
                }
            }
            return Ok(Step::Stays);
        }
        // One an earlier process was handing over waits only where the
        // agent does not have it. The session's next run tells of one that
        // may have been read.
        match core.fate_of(row) {
            State::Held => {}
            State::Handing => return Ok(Step::Waits(REGULAR)),
            _ => return Ok(Step::Stays),
        }
        if row.too_old() && !core.leaves_with(taken, &row.message) {
            // Before a session is started for it.
            return Ok(match core.drop_old(taken, row) {
                true => Step::Went,
                false => Step::Stays,
            });
        }
        if let Some(wait) = self.behind(core, taken, row)? {
            return Ok(Step::Waits(wait));
        }
        // Nothing is started for a phone that is gone.
        match asked(core, taken, &row.message, opened.phone(from))? {
            Phone::Allowed(_) => {}
            Phone::Gone => {
                core.drop_removed(taken, row);
                return Ok(Step::Went);
            }
            Phone::Withheld => return Ok(Step::Waits(REGULAR)),
        }
        let by = row.body.as_ref().map(|body| body.by.clone());
        let Some(run) = self.run(core, &row.session, by) else {
            return Ok(Step::Waits(NOT_STARTED));
        };
        self.give(core, taken, &run, &row.message, from)
    }

    /// Hands the run `run` the one message `message`, where its phone is
    /// one of the account's as it goes.
    fn give(
        &self,
        core: &Core,
        taken: &Taken,
        run: &str,
        message: &str,
        from: &Id,
    ) -> Result<Step, String> {
        match asked(core, taken, message, self.phone_now(from))? {
            Phone::Allowed(_) => {}
            Phone::Gone => {
                if let Some(row) = taken.row(message)? {
                    core.drop_removed(taken, &row);
                }
                return Ok(Step::Went);
            }
            Phone::Withheld => return Ok(Step::Waits(REGULAR)),
        }
        core.hand_over_checked(taken, run, Checked(message.into()));
        let left = taken.row(message)?;
        let moved = left.is_none_or(|left| !matches!(left.state, State::Held | State::Handing));
        Ok(if moved || taken.is_open(message) {
            Step::Went
        } else {
            Step::Waits(REGULAR)
        })
    }

    /// Whether the session has no run and is left alone after it could not
    /// be started.
    fn cannot_start(&self, core: &Core, session: &str) -> bool {
        core.live_run(session).is_none()
            && (lock(&self.not_started).get(session)).is_some_and(|at| at.elapsed() < NOT_STARTED)
    }

    /// The run of the session, started where it has none. `None` where it
    /// cannot start now.
    fn run(&self, core: &Core, session: &str, by: Option<By>) -> Option<String> {
        if let Some(run) = core.live_run(session) {
            lock(&self.not_started).remove(session);
            return Some(run);
        }
        if core.held_for_move(session).is_some() {
            // Not for long: the end of the move has the mailbox visited.
            return None;
        }
        if self.cannot_start(core, session) {
            return None;
        }
        match acting(by, || core.sessions_held_resume(session)) {
            Ok(started) => {
                lock(&self.not_started).remove(session);
                Some(started.id)
            }
            Err(error) => {
                eprintln!("chord: a message waits for a session that did not start: {error}");
                lock(&self.not_started).insert(session.to_string(), Instant::now());
                None
            }
        }
    }
}

/// Where the session of a message goes on.
pub(crate) enum WentOn {
    /// On this machine, as far as is known here.
    Here,
    /// A move of it is under way and may still be undone, so its messages
    /// wait.
    Unsettled,
    /// On another machine of the account, by its device id where that is
    /// known.
    To(Option<Id>),
}

/// That the account said just now that the phone of one message was not
/// removed. Only the mailbox makes one, and a message it is not of cannot
/// be handed over with it.
pub(crate) struct Checked(String);

impl Checked {
    pub(crate) fn message(&self) -> &str {
        &self.0
    }
}

pub(crate) enum Step {
    /// It came further, so another may too.
    Went,
    Stays,
    /// It is looked at again after this.
    Waits(Duration),
}

/// What the account answered of the phone of a claimed message. Where that
/// is no answer the message waits, and its session's windows are told.
fn asked(
    core: &Core,
    taken: &Taken,
    message: &str,
    phone: Result<Phone, String>,
) -> Result<Phone, String> {
    if !matches!(phone, Ok(Phone::Allowed(_) | Phone::Gone)) {
        core.mail_waits(taken, message);
    }
    phone
}

/// The messages of `mail` that no machine claimed.
fn letters(mail: &[Mail]) -> HashSet<String> {
    let letter = |one: &Mail| match one {
        Mail::Letter(letter) => Some(message_id(&letter.id)),
        _ => None,
    };
    mail.iter().filter_map(letter).collect()
}

/// Whether the answer to its claim keeps the message from every agent.
pub(crate) fn stops(claimed: Claimed) -> bool {
    matches!(
        claimed,
        Claimed::Ended | Claimed::Taken { asked_back: true }
    )
}

/// What a message is here whose claim was answered with one that
/// [`stops`]. Where the answer to its refusal was lost, it is that refusal
/// that ended it, and its phone asks the account for the reason.
fn ended(row: &Row, claimed: Claimed) -> State {
    match claimed {
        Claimed::Ended if row.refusing() => State::Refused,
        _ => State::Passed,
    }
}

/// Why a message that was refused as its session moved is no agent's. The
/// account has that reason too, and its phone may send the words on.
fn was_refused(row: &Row) -> Why {
    let to = row.went.as_ref().and_then(|to| to.parse().ok());
    Why::Moved { to }
}

/// Whether the message of `row` is still the account's. It is claimed here
/// then, so that no run is given it before that is let go of. One that came
/// directly just before is not.
fn still_there(taken: &Taken, row: &Row) -> Result<bool, String> {
    if !taken.claim(&row.message) {
        return Ok(false);
    }
    let now = taken.row(&row.message);
    let still = matches!(&now, Ok(Some(now)) if now.unclaimed());
    if !still {
        taken.leave(&row.message);
    }
    now.map(|_| still)
}

fn work(core: &Weak<Core>, mailbox: &Mailbox) {
    let mut most = Duration::ZERO;
    loop {
        mailbox.rest(most);
        let Some(core) = core.upgrade() else {
            return;
        };
        most = match &core.integrated.taken {
            Some(taken) if mailbox.is_open() => mailbox.visit(&core, taken),
            Some(taken) => mailbox.rests(&core, taken),
            None => REGULAR,
        };
    }
}

impl Row {
    /// The phone of the account that sent it and the id it gave it, where
    /// it came from one.
    pub(crate) fn by_phone(&self) -> Option<(Id, Id)> {
        let claimed = || from(&self.claim.as_ref()?.signed);
        let from = match &self.sender {
            Sender::Device(phone) => phone.parse().ok(),
            _ => claimed(),
        };
        Some((from?, mail_id(&self.message)?))
    }
}

impl Core {
    /// Tells the phone `from` that its message goes to no agent.
    fn not_sent(&self, from: &Id, message: &Id, session: &str, why: Why) {
        if let Some(host) = &self.integrated.notifications {
            host.not_sent(from, message, session, why);
        }
    }

    /// The same of a message kept here, which was settled as untold.
    pub(crate) fn row_not_sent(&self, row: &Row, why: Why) {
        if let Some(host) = &self.integrated.notifications {
            host.row_not_sent(row, why);
        }
    }

    /// Collects the messages phones leave for this machine in the account
    /// `client` is signed in to, while `open` says other devices may open
    /// this machine. Answers what is to be told when something may wait.
    pub fn collect_mail(
        self: &Arc<Self>,
        client: Client,
        open: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Arc<Mailbox> {
        let made = Arc::new(Mailbox::new(Arc::new(client), Box::new(open)));
        let mailbox = self.has_mailbox(&made);
        if Arc::ptr_eq(&made, &mailbox) {
            // The daemon of a remote machine holds no account.
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            if let Ok(account) = self.account() {
                let of = Arc::clone(&mailbox);
                let core = Arc::downgrade(self);
                account.on_feed_read(move |mail| {
                    of.feed_read(mail);
                    // The feed tells of a change of the devices too, and a
                    // phone removed has nothing more given to an agent.
                    let taken = core
                        .upgrade()
                        .and_then(|core| core.integrated.taken.clone());
                    if taken.is_some_and(|taken| taken.waits_in_a_run()) {
                        of.hint();
                    }
                });
            }
            let (core, of) = (Arc::downgrade(self), Arc::clone(&mailbox));
            let thread = std::thread::Builder::new()
                .name("mailbox".into())
                .spawn(move || work(&core, &of));
            if let Err(error) = thread {
                eprintln!("chord: the mailbox is not read: {error}");
            }
        }
        mailbox
    }

    /// How long the message of `row` still waits for the one its phone
    /// wrote before it. That one waits itself until a run has it, also
    /// while its claim is asked for.
    pub(crate) fn waits_for(&self, taken: &Taken, row: &Row) -> Result<Option<Duration>, String> {
        let Some(after) = &row.after else {
            return Ok(None);
        };
        let most = match taken.row(after)? {
            Some(before) => {
                let waits = if taken.is_open(after) {
                    before.state == State::Held
                        && !self.live_run(&before.session).is_some_and(|run| {
                            crate::integrated::given(&self.integrated, &run, after)
                        })
                } else {
                    matches!(self.fate_of(&before), State::Held | State::Handing)
                };
                if !waits {
                    return Ok(None);
                }
                KNOWN_BEFORE
            }
            None => UNKNOWN_BEFORE,
        };
        let waited = Duration::from_millis(now_millis().saturating_sub(row.taken));
        Ok(most.checked_sub(waited).filter(|left| !left.is_zero()))
    }

    /// Makes `made` the mailbox, where there is none, and answers which is.
    pub(crate) fn has_mailbox(&self, made: &Arc<Mailbox>) -> Arc<Mailbox> {
        let mailbox = Arc::clone(self.mailbox.get_or_init(|| Arc::clone(made)));
        if let Some(taken) = &self.integrated.taken {
            taken.asks_by(&mailbox);
        }
        mailbox
    }

    /// Has the mailbox read soon, where it is.
    pub fn mail_may_wait(&self) {
        if let Some(mailbox) = self.mailbox.get() {
            mailbox.hint();
        }
    }

    /// Claims a message that came directly and is in the mailbox too. False
    /// where it came to its end there or its phone asked for it back, and it
    /// is settled so. Where the account does not answer in time the message
    /// goes on, and the claim stays owed.
    pub(crate) fn claims(&self, message: &str, signed: &Signed) -> bool {
        let stopped = self.claim_stops(message, signed, |taken, message| {
            taken.claimed(message, "", None)
        });
        if let Some(taken) = self.integrated.taken.as_ref().filter(|_| stopped) {
            taken.settle(message, State::Passed);
            if let Err(error) = taken.claimed(message, "", None) {
                eprintln!("chord: {error}");
            }
        }
        !stopped
    }

    /// Claims an answer that came directly and is in the mailbox too. False
    /// as with [`Core::claims`], and it is then the caller's to settle.
    pub(crate) fn claims_answer(&self, answer: &str, signed: &Signed) -> bool {
        !self.claim_stops(answer, signed, Taken::answer_claimed)
    }

    /// Whether the account answers in time that the message goes no
    /// further. Where it says that it is this machine's, `claimed` writes
    /// that down.
    fn claim_stops(
        &self,
        message: &str,
        signed: &Signed,
        claimed: impl Fn(&Taken, &str) -> Result<(), String> + Send + 'static,
    ) -> bool {
        let (Some(mailbox), Some(taken)) = (self.mailbox.get(), &self.integrated.taken) else {
            return false;
        };
        let (Some(id), Some(from)) = (mail_id(message), from(signed)) else {
            return false;
        };
        let (mailbox, taken) = (Arc::clone(mailbox), Arc::clone(taken));
        let (message, written) = (message.to_string(), signed.written);
        let (send, answer) = mpsc::channel();
        let asked = std::thread::Builder::new()
            .name("claim".into())
            .spawn(move || {
                let answer = mailbox
                    .post
                    .open()
                    .and_then(|opened| opened.claim(&id, &from, written));
                let stopped = answer.as_ref().is_ok_and(|claimed| stops(*claimed));
                if answer.is_ok() && !stopped {
                    if let Err(error) = claimed(&taken, &message) {
                        eprintln!("chord: {error}");
                    }
                }
                // Too late to hold the message up: the claim stays owed, and
                // the next visit takes the message back where it still can.
                if send.send(stopped).is_err() && stopped {
                    mailbox.hint();
                }
            });
        if asked.is_err() {
            return false;
        }
        answer.recv_timeout(CLAIM_WAIT) == Ok(true)
    }
}
