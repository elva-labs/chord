//! The messages this phone leaves in the account for a computer.
//!
//! A message is sealed and signed once, as it is written, and kept in a
//! file of its own until the page lets go of it, so that every try sends
//! the same bytes, also after the app was closed. A file holds no word in
//! clear and needs no key to be sent. Whether the account takes messages,
//! and which computers collect them, is kept too, since a message may be
//! written before either could be asked.
//!
//! A message whose computer refused it because its session moved goes to the
//! session's new computer as another message, whose file names the one
//! before it. That is what is left of the link where the page's own words
//! are lost, so that the same words are not sent on twice.
//!
//! The images of a message are sealed along with it, where the account takes
//! them and the computer collects them, and are given back with its words.
//!
//! An answer to a permission request or a question is left the same way, as a
//! message of its own kind that holds no words for the agent.
//!
//! How the files get to the account, from here or from the system's work
//! while the app is closed, is the [`handover`](crate::handover)'s. That
//! work is asked for with each file that is to be sent, and where the system
//! did not store it, once more the next time the page asks how messages
//! stand or for one to be left or taken back.
//!
//! What the page asks is an [`Ask`]. How a message stands is for the page
//! to keep, beside its words.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chord_link::account_crypto::message::Image;
use chord_link::account_crypto::wire::{
    Id, MessageAnswer, MessagesState, RefusalReason, MESSAGE_PART_CONTENT_BYTES,
};
use chord_link::account_mail::{self, Computer, Written};
use chord_link::account_signin::Client;
use serde::{Deserialize, Serialize};

use crate::edge::Failure;
use crate::handover::{name, named, Beside, Folder, Life, Stood};
use crate::not_sent::{Asks, Plan, Told};
use crate::pairing::{Account, Pairing};

/// The folder of the files, in the app's no-backup folder.
const FOLDER: &str = "mail";

/// How long the account's word on its mailbox is good for.
const ASK_EVERY: Duration = Duration::from_secs(60 * 60);

/// An image as the page has it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    media_type: String,
    /// Its bytes in base64.
    data: String,
}

/// Nothing of the image is printed.
impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture").finish_non_exhaustive()
    }
}

/// What the page asks of the mailbox.
#[derive(Debug, Deserialize)]
#[serde(tag = "ask", rename_all = "camelCase")]
pub enum Ask {
    /// Whether a message to the computer would be left in the account.
    Leaves {
        machine: String,
        /// One with images.
        #[serde(default)]
        images: bool,
    },
    /// Seals a message, or finds it sealed already. Answers what the
    /// computer knows it by, or nothing where it cannot be left.
    Seal {
        machine: String,
        token: String,
        message: String,
        text: String,
        /// When it was written: by the phone's clock in milliseconds, and
        /// as the time of day there, in RFC 3339.
        written: u64,
        at: String,
        after: Option<String>,
        /// The refused message these words were in before.
        #[serde(default)]
        was: Option<String>,
        /// The answer it is to a request of the session, which has no text
        /// and follows no message.
        #[serde(default)]
        answer: Option<Box<MessageAnswer>>,
        #[serde(default)]
        images: Vec<Picture>,
    },
    /// Whether a message may be sent on to the computer, which another
    /// device of the account named.
    Onward {
        machine: String,
        /// It has images.
        #[serde(default)]
        images: bool,
        /// Some of those are here no more.
        #[serde(default)]
        missing: bool,
        /// How often its words were sent on.
        #[serde(default)]
        hops: u32,
    },
    Deposit {
        message: String,
    },
    /// How many images of the message the account has, while it is being
    /// left there; null at any other time. It asks the account nothing.
    Sent {
        message: String,
    },
    TakeBack {
        message: String,
    },
    /// What the account said of messages as they were left there, also while
    /// the app was closed. It asks the account nothing.
    Said {
        messages: Vec<String>,
    },
    /// Which of the messages were ever sealed here, as far as the disk can
    /// tell; null where the files are closed.
    Sealed {
        messages: Vec<String>,
    },
    /// How messages stand; one the account does not hold is left out.
    Stands {
        messages: Vec<String>,
    },
    Forget {
        messages: Vec<String>,
    },
    /// The user sees in their conversation that the messages were not sent.
    Seen {
        messages: Vec<String>,
    },
    /// Forgets those `gone` and those too old to be kept, and answers what is
    /// sealed here and is not one of `messages`, which the page then no longer knows of: its own copy
    /// could not be written.
    Orphans {
        messages: Vec<String>,
        gone: Vec<String>,
    },
}

impl Ask {
    /// Whether it is answered while the app is locked too: it says no word
    /// of the user's, and a message sent just before a lock is to get there.
    pub fn while_locked(&self) -> bool {
        !matches!(
            self,
            Ask::Seal { .. } | Ask::Onward { .. } | Ask::Stands { .. } | Ask::Orphans { .. }
        )
    }
}

/// How often words are sent on by themselves, so that computers that each
/// name the other do not pass them round for ever.
const MOST_HOPS: u32 = 5;

/// What decides whether a message goes on to the computer `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Further {
    pub to: Id,
    /// It has images.
    pub images: bool,
    /// Some of those are here no more.
    pub missing: bool,
    /// How often its words were sent on.
    pub hops: u32,
}

impl Further {
    /// Whether it goes nowhere, whatever the account says of the computer.
    fn stays(&self) -> bool {
        self.missing || self.hops >= MOST_HOPS
    }

    /// Whether it goes on, by what is `known` and what the account says of
    /// the computer.
    fn goes(
        &self,
        known: &Known,
        says: &Result<Computer, chord_link::account_api::Error>,
    ) -> Onward {
        match says {
            _ if self.stays() => Onward::CollectsNone,
            Ok(Computer::Collects { images }) => {
                let pictured = known.images && *images;
                match known.on && (!self.images || pictured) {
                    true => Onward::Collects,
                    false => Onward::CollectsNone,
                }
            }
            Ok(Computer::CollectsNone) => Onward::CollectsNone,
            Ok(Computer::Gone) => Onward::Gone,
            Ok(Computer::Withheld) | Err(_) => Onward::Later,
        }
    }
}

/// Whether the page would send a message on, asked while it may be closed.
/// Nothing of what the account says is kept.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn onward(folder: &Folder, client: &Client, further: &Further) -> Onward {
    if further.stays() {
        return Onward::CollectsNone;
    }
    let says = account_mail::computer(client, &further.to);
    further.goes(&Known::of(folder), &says)
}

/// Whether a message may be sent on to a computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Onward {
    /// The account holds such messages for it, and its certificate is
    /// verified.
    Collects,
    /// It is of the account, which holds no such messages for it.
    CollectsNone,
    Gone,
    /// Not to be told now.
    Later,
}

/// What the phone last heard of the account and its computers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    /// The account takes messages.
    on: bool,
    /// When the account said so, in seconds.
    asked: u64,
    /// The computers that collect messages.
    collect: BTreeSet<Id>,
    /// The account takes messages with images.
    #[serde(default)]
    images: bool,
    /// The computers that also collect those.
    #[serde(default)]
    collect_images: BTreeSet<Id>,
}

impl Known {
    fn of(folder: &Folder) -> Known {
        let kept = folder.known();
        kept.and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default()
    }

    /// Whether a message to the computer is left in the account.
    fn leaves(&self, to: &Id, images: bool) -> bool {
        let one = self.on && self.collect.contains(to);
        one && (!images || (self.images && self.collect_images.contains(to)))
    }
}

/// Has the system run the hand-over once there is a network, also after the
/// app was closed. Answers whether the system stored that.
pub type Later = Box<dyn Fn() -> bool + Send + Sync>;

/// Has the system look at a time for messages that were not sent, and take
/// away the notices of others. Answers whether the system stored that.
pub type Looks = Box<dyn Fn(&Plan) -> bool + Send + Sync>;

/// The files, while the phone is in an account.
#[derive(Default)]
pub struct Mail {
    folder: Mutex<Option<Arc<Folder>>>,
    later: OnceLock<Later>,
    /// The system did not store the last of what was asked of it.
    owed: AtomicBool,
    looks: OnceLock<Looks>,
}

/// The folder of the sealed messages in the no-backup folder `folder`.
pub fn folder(folder: &Path) -> Arc<Folder> {
    Folder::at(&folder.join(FOLDER))
}

impl Mail {
    fn folder(&self) -> MutexGuard<'_, Option<Arc<Folder>>> {
        self.folder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The folder for reading and for asking the account. What is written
    /// anew is written under the lock of [`Mail::folder`].
    fn files(&self) -> Option<Arc<Folder>> {
        self.folder().clone()
    }

    /// Asks for the hand-over by `later` from here on. A second is ignored.
    #[cfg_attr(
        not(any(test, target_os = "android", target_os = "ios")),
        allow(dead_code)
    )]
    pub fn hand_over_by(&self, later: Later) {
        let _ = self.later.set(later);
    }

    /// Tells the user of messages that were not sent by `looks` from here on.
    /// Without it nothing is told while the app is closed.
    #[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
    pub fn tell_by(&self, looks: Looks) {
        let _ = self.looks.set(looks);
    }

    /// What the user is told by in the files' `life`, where the system can
    /// look.
    fn told(&self, life: Option<Life>) -> Option<(Told, impl Fn(&Plan) -> bool + '_)> {
        let looks = self.looks.get()?;
        Some((Told::of(self.files()?, life?), |plan: &Plan| looks(plan)))
    }

    /// Runs `save`, which writes the page's words or reads them and answers
    /// them as they are on the disk then, and takes in what `words` reads of
    /// that.
    pub fn saves<T, E>(
        &self,
        save: impl FnOnce() -> Result<T, E>,
        words: impl FnOnce(&T) -> Option<serde_json::Value>,
    ) -> Result<T, E> {
        // Before `save` finds out that the account is the page's still.
        let Some((told, looks)) = self.told(self.life()) else {
            return save();
        };
        let looks: Asks = &looks;
        let save = || {
            let saved = save()?;
            let words = words(&saved);
            Ok((saved, words))
        };
        told.save(save, now_millis(), looks)
    }

    /// The user sees that `ids`, of the files' `life`, were not sent.
    fn seen(&self, ids: impl IntoIterator<Item = Id>, life: Option<Life>) {
        if let Some((told, looks)) = self.told(life) {
            told.seen(ids, &looks);
        }
    }

    fn later(&self) {
        if let Some(later) = self.later.get() {
            self.owed.store(!later(), Ordering::SeqCst);
        }
    }

    /// Asks again for what the system did not store, while something waits.
    fn later_again(&self, now: u64) {
        if let Some((told, looks)) = self.told(self.life()) {
            told.owes(&looks);
        }
        let waits = || self.files().is_some_and(|folder| folder.waits(now));
        if self.owed.swap(false, Ordering::SeqCst) && waits() {
            self.later();
        }
    }

    /// Keeps the files in the no-backup folder `within` from here on, and
    /// has what still waits there handed over: an app may end just before it
    /// asks for that. `now` is the phone's time in milliseconds.
    pub fn open(&self, within: &Path, now: u64) {
        let folder = folder(within);
        folder.tidy();
        *self.folder() = Some(Arc::clone(&folder));
        if self.later.get().is_some() && folder.waits(now) {
            self.later();
        }
    }

    /// Writes nothing more until it is opened again.
    pub fn close(&self) {
        *self.folder() = None;
    }

    /// The life the files are in, while there are any.
    pub fn life(&self) -> Option<Life> {
        self.files().map(|folder| folder.life())
    }

    /// Keeps which computers collect messages, and which of them also those
    /// with images, as heard in the files' `life`, and asks `client`'s account whether it takes any, where
    /// it was not asked lately.
    pub fn learn(
        &self,
        client: &Client,
        life: Option<Life>,
        collect: BTreeSet<Id>,
        collect_images: BTreeSet<Id>,
        now: u64,
    ) {
        let before = self.known();
        let old = now.abs_diff(before.asked) >= ASK_EVERY.as_secs();
        // Without a computer that collects, it is no matter yet.
        let answer = (old && !collect.is_empty())
            .then(|| client.account_snapshot())
            .and_then(Result::ok)
            .and_then(|(_, api, _)| account_mail::offers(&api.asking_once()).ok());
        let mut known = Known {
            collect,
            collect_images,
            ..before.clone()
        };
        if let Some(offers) = answer {
            // A paused one takes the message later.
            known.on = matches!(offers.state, MessagesState::On | MessagesState::Paused);
            known.images = offers.parts;
            known.asked = now;
        }
        if known != before {
            self.keep(&known, life);
        }
    }

    fn known(&self) -> Known {
        self.files()
            .map(|folder| Known::of(&folder))
            .unwrap_or_default()
    }

    fn keep(&self, known: &Known, life: Option<Life>) {
        let folder = self.folder();
        let folder = folder.as_ref().zip(life);
        if let (Some((folder, life)), Ok(known)) = (folder, serde_json::to_vec(known)) {
            // Lost, it is asked again.
            let _ = folder.keep_known(&known, life);
        }
    }

    /// Whether a message may be sent on to `machine`, as the account says
    /// now. One that may be is known from then on to collect messages, and
    /// one that is gone no more.
    fn onward(
        &self,
        account: &Account,
        life: Option<Life>,
        machine: &str,
        of: impl FnOnce(Id) -> Further,
    ) -> Onward {
        let Ok(to) = machine.parse::<Id>() else {
            return Onward::Gone;
        };
        let further = of(to);
        if further.stays() {
            return Onward::CollectsNone;
        }
        let says = account_mail::computer(&account.client, &to);
        let before = self.known();
        let mut known = before.clone();
        match &says {
            Ok(Computer::Collects { images }) if known.on => {
                known.collect.insert(to);
                match images {
                    true => known.collect_images.insert(to),
                    false => known.collect_images.remove(&to),
                };
            }
            Ok(Computer::Gone) if known.collect.remove(&to) => {
                known.collect_images.remove(&to);
            }
            _ => {}
        }
        if known != before {
            self.keep(&known, life);
        }
        further.goes(&known, &says)
    }

    /// Forgets the messages `gone`.
    fn forget<'a>(&self, gone: impl IntoIterator<Item = &'a Id>) {
        if let Some(folder) = self.folder().as_ref() {
            folder.forget(gone);
        }
    }

    /// What is sealed here besides `known`, in the order written. One that
    /// was read and was written too long ago to be kept is deleted, also one
    /// of `known`, whose words the page has. The page tells of one that is
    /// too old to be sent.
    /// One that can't be read or opened now stays for the next time.
    fn orphans(&self, client: &Client, known: &BTreeMap<Id, &str>, now: u64) -> serde_json::Value {
        let mut found = vec![];
        let Some(folder) = self.files() else {
            return serde_json::json!([]);
        };
        let sealed = folder.sealed();
        // Words sent on already are not found as the message they were in.
        let before: BTreeMap<Id, Id> = (sealed.iter())
            .filter_map(|id| Some((*id, folder.was(id)?)))
            .collect();
        self.forget(before.values());
        for id in sealed {
            let Ok(Some(ready)) = folder.read(&id) else {
                continue;
            };
            if folder.forgotten(&id, &ready, now) {
                self.forget([&id]);
            } else if known.contains_key(&id) {
                continue;
            } else if let Some(content) = account_mail::reopen(client, &ready) {
                let parts = folder.parts(&id, &ready);
                let Ok(parts) = parts else {
                    continue;
                };
                let images = parts
                    .filter(|parts| !parts.is_empty())
                    .and_then(|parts| account_mail::reopen_images(client, &ready, &parts));
                found.push((ready.deposit, content, images));
            }
        }
        found.sort_by_key(|(deposit, ..)| deposit.written);
        let told = found.into_iter().map(|(deposit, content, images)| {
            let images = images.unwrap_or_default().into_iter();
            let images: Vec<Picture> = images
                .map(|image| Picture {
                    data: BASE64.encode(&*image.bytes),
                    media_type: image.media_type,
                })
                .collect();
            serde_json::json!({
                "machine": deposit.to,
                "token": content.session,
                "message": page_name(&deposit.id),
                "text": content.text,
                "answer": content.answer,
                "missingImages": images.len() < content.images.len(),
                "images": images,
                "from": deposit.from,
                "written": deposit.written,
                "was": before.get(&deposit.id).map(page_name),
            })
        });
        told.collect()
    }

    /// Answers the page's `ask`, for the account `generation` of `pairing`.
    /// `now` is the phone's time in milliseconds.
    pub fn answer(
        &self,
        pairing: &Pairing,
        generation: u64,
        ask: Ask,
        now: u64,
    ) -> Result<serde_json::Value, Failure> {
        // Before the account is known to be the page's still.
        let life = self.life();
        let account = pairing.account_of(generation)?;
        if let Ask::Deposit { .. } | Ask::TakeBack { .. } | Ask::Said { .. } | Ask::Stands { .. } =
            ask
        {
            self.later_again(now);
        }
        let answer = match ask {
            Ask::Leaves { machine, images } => {
                let to = machine.parse::<Id>();
                serde_json::json!(to.is_ok_and(|to| self.known().leaves(&to, images)))
            }
            Ask::Seal {
                machine,
                token,
                message,
                text,
                written,
                at,
                after,
                was,
                answer,
                images,
            } => {
                let was = was.as_deref().and_then(page_id);
                let (Ok(to), Some(id)) = (machine.parse::<Id>(), page_id(&message)) else {
                    return Ok(serde_json::Value::Null);
                };
                let Some(folder) = self.files() else {
                    return Ok(serde_json::Value::Null);
                };
                let after = after.as_deref().and_then(page_id);
                let ready = match folder.read(&id).ok().flatten() {
                    Some(ready) if ready.deposit.to == to => Some(ready),
                    Some(_) => None,
                    None => {
                        if !self.known().leaves(&to, !images.is_empty()) {
                            return Ok(serde_json::Value::Null);
                        }
                        let read = images.iter().map(|image| BASE64.decode(&image.data));
                        let Ok(read) = read.collect::<Result<Vec<_>, _>>() else {
                            return Ok(serde_json::Value::Null);
                        };
                        let pictures: Vec<Image> = (images.iter().zip(&read))
                            .map(|(image, bytes)| Image {
                                media_type: &image.media_type,
                                bytes,
                            })
                            .collect();
                        let ready = account_mail::ready(
                            &account.client,
                            &Written {
                                message: &id,
                                to: &to,
                                session: &token,
                                text: &text,
                                at: &at,
                                after,
                                ago: now.saturating_sub(written) / 1000,
                                answer: answer.as_deref(),
                                images: &pictures,
                            },
                        );
                        let in_parts =
                            |bytes: &Vec<u8>| bytes.len().div_ceil(MESSAGE_PART_CONTENT_BYTES);
                        let beside = Beside {
                            was,
                            after,
                            answer: answer.is_some(),
                            clock: account.client.clock_correction(),
                            images: read.iter().map(|bytes| in_parts(bytes) as u32).collect(),
                        };
                        // Without it on the disk, it goes only directly.
                        let ready = ready.ok().filter(|(ready, parts)| {
                            let kept = pairing.in_account(generation, || {
                                let folder = self.folder();
                                let folder = folder.as_ref();
                                let folder = folder.ok_or_else(|| Failure::new("closed"))?;
                                folder
                                    .seal(&id, ready, parts, &beside)
                                    .map_err(|error| Failure::new(error.to_string()))
                            });
                            if kept.is_err() {
                                // The page takes it for one that is not here.
                                self.forget([&id]);
                            }
                            kept.is_ok()
                        });
                        if ready.is_some() {
                            self.later();
                        }
                        ready.map(|(ready, _)| ready)
                    }
                };
                if let (Some(was), Some(_)) = (&was, &ready) {
                    self.forget([was]);
                }
                serde_json::json!(ready.map(|ready| serde_json::json!({
                    "from": ready.deposit.from,
                    "written": ready.deposit.written,
                })))
            }
            Ask::Onward {
                machine,
                images,
                missing,
                hops,
            } => serde_json::json!(self.onward(&account, life, &machine, |to| Further {
                to,
                images,
                missing,
                hops,
            })),
            Ask::Deposit { message } => {
                let stood = self.of(&message, |folder, id| {
                    folder.deposit(id, &account.api.asking_once(), now)
                });
                serde_json::json!(stood)
            }
            Ask::TakeBack { message } => {
                let stood = self.of(&message, |folder, id| {
                    folder.take_back(id, &account.api.asking_once(), now, || self.later())
                });
                serde_json::json!(stood)
            }
            Ask::Sent { message } => {
                let sent = page_id(&message).zip(self.files());
                serde_json::json!(sent.and_then(|(id, folder)| folder.sent(&id)))
            }
            Ask::Said { messages } => {
                let folder = self.files();
                let said = page_ids(&messages).into_iter().filter_map(|(id, message)| {
                    let stood = folder.as_ref()?.stood(&id)?;
                    Some((message, stood))
                });
                serde_json::json!(said.collect::<BTreeMap<_, _>>())
            }
            Ask::Sealed { messages } => {
                let sealed = self.files().map(|folder| {
                    let ids = page_ids(&messages).into_iter();
                    let sealed = ids.filter(|(id, _)| folder.sealed_once(id));
                    sealed.map(|(_, message)| message).collect::<Vec<_>>()
                });
                serde_json::json!(sealed)
            }
            Ask::Stands { messages } => self.stands(&account, &messages),
            Ask::Forget { messages } => {
                self.forget(page_ids(&messages).keys());
                serde_json::Value::Null
            }
            Ask::Seen { messages } => {
                self.seen(page_ids(&messages).into_keys(), life);
                serde_json::Value::Null
            }
            Ask::Orphans { messages, gone } => {
                let known = page_ids(&messages);
                let gone = page_ids(&gone);
                self.forget(gone.keys().filter(|id| !known.contains_key(id)));
                self.orphans(&account.client, &known, now)
            }
        };
        pairing.in_account(generation, || Ok(answer))
    }

    fn of(&self, message: &str, ask: impl FnOnce(&Folder, &Id) -> Stood) -> Stood {
        match (page_id(message), self.files()) {
            (Some(id), Some(folder)) => ask(&folder, &id),
            _ => Stood::Unfit,
        }
    }

    /// Each message's standing by its id, or null where the account did not
    /// answer.
    fn stands(&self, account: &Account, messages: &[String]) -> serde_json::Value {
        let ids = page_ids(messages);
        let asked: Vec<Id> = ids.keys().copied().collect();
        let Ok(stands) = account_mail::stands(&account.client, &asked) else {
            return serde_json::Value::Null;
        };
        let told = stands.iter().filter_map(|stand| {
            let because =
                |reason| (stand.reason.as_ref()).filter(|refusal| refusal.reason == reason);
            let gone = because(RefusalReason::SessionGone).is_some();
            let mut told =
                serde_json::json!({ "state": Stood::from(stand.state), "sessionGone": gone });
            if let Some(expires) = stand.expires {
                // By the phone's clock, which the page counts with.
                let expires = expires as i64 - account.client.clock_correction();
                told["expires"] = (expires * 1000).into();
            }
            if because(RefusalReason::Unreadable).is_some() {
                told["unreadable"] = true.into();
            }
            if because(RefusalReason::RequestOver).is_some() {
                told["requestOver"] = true.into();
            }
            if let Some(refusal) = because(RefusalReason::SessionMoved) {
                let to = refusal.moved_to.as_ref().map(Id::to_string);
                told["moved"] = serde_json::json!({ "to": to });
            }
            Some((*ids.get(&stand.id)?, told))
        });
        serde_json::json!(told.collect::<BTreeMap<_, _>>())
    }
}

/// Deletes the files, in the no-backup folder `within`.
pub fn clear(within: &Path) -> std::io::Result<()> {
    folder(within).clear()
}

/// The phone's time, in milliseconds.
pub fn now_millis() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

fn page_ids(messages: &[String]) -> BTreeMap<Id, &str> {
    let ids = messages.iter().map(String::as_str);
    ids.filter_map(|message| Some((page_id(message)?, message)))
        .collect()
}

/// The account's id of the message the page calls by the UUID `message`.
pub(crate) fn page_id(message: &str) -> Option<Id> {
    named(&message.replace('-', ""))
}

/// The UUID the page calls the message `message` by.
fn page_name(message: &Id) -> String {
    let digits = name(message);
    let parts = [0..8, 8..12, 12..16, 16..20, 20..32].map(|part| &digits[part]);
    parts.join("-")
}
