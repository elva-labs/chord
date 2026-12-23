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
//! What the page asks is an [`Ask`]. How a message stands is for the page
//! to keep, beside its words.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chord_link::account_api::Error;
use chord_link::account_crypto::wire::{Id, MessageState, MessagesState, RefusalReason};
use chord_link::account_mail::{self, Computer, Ready, Written};
use chord_link::account_signin::Client;
use serde::{Deserialize, Serialize};

use crate::edge::Failure;
use crate::pairing::{Account, Pairing};

/// The folder of the files, in the app's no-backup folder.
const FOLDER: &str = "mail";
const KNOWN: &str = "known";
const PARTIAL: &str = "partial";

/// How long the account's word on its mailbox is good for.
const ASK_EVERY: Duration = Duration::from_secs(60 * 60);

/// How old a message is that no computer takes any more.
const TOO_OLD: Duration = Duration::from_secs(35 * 24 * 60 * 60);

/// What the page asks of the mailbox.
#[derive(Debug, Deserialize)]
#[serde(tag = "ask", rename_all = "camelCase")]
pub enum Ask {
    /// Whether a message to the computer would be left in the account.
    Leaves {
        machine: String,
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
    },
    /// Whether a message may be sent on to the computer, which another
    /// device of the account named.
    Onward {
        machine: String,
    },
    Deposit {
        message: String,
    },
    TakeBack {
        message: String,
    },
    /// How messages stand; one the account does not hold is left out.
    Stands {
        messages: Vec<String>,
    },
    Forget {
        messages: Vec<String>,
    },
    /// Forgets those `gone`, and answers what is sealed here and is not one
    /// of `messages`, which the page then no longer knows of: its own copy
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

/// Whether a message may be sent on to a computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Onward {
    /// The account holds messages for it, and its certificate is verified.
    Collects,
    /// It is of the account, which holds no messages for it.
    CollectsNone,
    Gone,
    /// Not to be told now.
    Later,
}

/// The message a file says its words were in before.
#[derive(Default, Deserialize)]
struct Before {
    was: Option<Id>,
}

/// How a message stands, or why the account did not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stood {
    Waiting,
    Taken,
    TakenBack,
    Refused,
    Expired,
    /// The computer is no longer in the account.
    ComputerGone,
    /// The message cannot be left in the account: it takes none, or not
    /// this one.
    Unfit,
    /// The account was not reached.
    Offline,
    /// The account answered that it cannot now, or the message can't be
    /// read here now.
    Busy,
}

impl From<MessageState> for Stood {
    fn from(state: MessageState) -> Self {
        match state {
            MessageState::Waiting | MessageState::Arriving => Stood::Waiting,
            MessageState::Taken => Stood::Taken,
            MessageState::TakenBack => Stood::TakenBack,
            MessageState::Refused => Stood::Refused,
            MessageState::Expired => Stood::Expired,
            MessageState::Unknown => Stood::Busy,
        }
    }
}

impl From<&Error> for Stood {
    fn from(error: &Error) -> Self {
        match error {
            Error::Unreachable(_) => Stood::Offline,
            Error::RecipientGone => Stood::ComputerGone,
            Error::NotFound
            | Error::BadRequest
            | Error::Unauthorized
            | Error::DeviceRemoved
            | Error::DeviceRequired
            | Error::TooLarge
            | Error::UpgradeRequired { .. }
            | Error::NotSent(_) => Stood::Unfit,
            _ => Stood::Busy,
        }
    }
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
}

/// The files, while the phone is in an account.
#[derive(Default)]
pub struct Mail {
    folder: Mutex<Option<PathBuf>>,
}

impl Mail {
    fn folder(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.folder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps the files in the no-backup folder `folder` from here on.
    pub fn open(&self, folder: &Path) {
        *self.folder() = Some(folder.join(FOLDER));
    }

    /// Writes nothing more until it is opened again.
    pub fn close(&self) {
        *self.folder() = None;
    }

    /// Keeps which computers collect messages, and asks `client`'s account
    /// whether it takes any, where it was not asked lately.
    pub fn learn(&self, client: &Client, collect: BTreeSet<Id>, now: u64) {
        let before = self.known();
        let old = now.abs_diff(before.asked) >= ASK_EVERY.as_secs();
        // Without a computer that collects, it is no matter yet.
        let answer = (old && !collect.is_empty())
            .then(|| client.account_snapshot())
            .and_then(Result::ok)
            .and_then(|(_, api, _)| account_mail::state(&api.asking_once()).ok());
        let mut known = Known {
            collect,
            ..before.clone()
        };
        if let Some(state) = answer {
            // A paused one takes the message later.
            known.on = matches!(state, MessagesState::On | MessagesState::Paused);
            known.asked = now;
        }
        if known != before {
            self.keep(&known);
        }
    }

    fn known(&self) -> Known {
        self.folder()
            .as_ref()
            .and_then(|folder| fs::read(folder.join(KNOWN)).ok())
            .and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default()
    }

    fn keep(&self, known: &Known) {
        if let Ok(known) = serde_json::to_vec(known) {
            // Lost, it is asked again.
            let _ = self.write(KNOWN, &known);
        }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        let folder = self.folder();
        let folder = folder.as_ref().ok_or(ErrorKind::NotConnected)?;
        fs::create_dir_all(folder)?;
        let partial = folder.join(PARTIAL);
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&partial, folder.join(name))?;
        #[cfg(unix)]
        fs::File::open(folder)?.sync_all()?;
        Ok(())
    }

    /// The message as it was sealed, or nothing where it is not here. An
    /// error is one of reading it, which may work later.
    fn read(&self, message: &Id) -> std::io::Result<Option<Ready>> {
        let kept = self.bytes(message)?;
        Ok(kept.and_then(|kept| serde_json::from_slice(&kept).ok()))
    }

    /// The message the words of `message` were in before.
    fn was(&self, message: &Id) -> Option<Id> {
        let kept = self.bytes(message).ok().flatten()?;
        serde_json::from_slice::<Before>(&kept).ok()?.was
    }

    fn bytes(&self, message: &Id) -> std::io::Result<Option<Vec<u8>>> {
        let folder = self.folder();
        let Some(folder) = folder.as_ref() else {
            return Ok(None);
        };
        match fs::read(folder.join(name(message))) {
            Ok(kept) => Ok(Some(kept)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether a message may be sent on to `machine`, as the account says
    /// now. One that may be is known from then on to collect messages, and
    /// one that is gone no more.
    fn onward(&self, account: &Account, machine: &str) -> Onward {
        let Ok(to) = machine.parse::<Id>() else {
            return Onward::Gone;
        };
        match account_mail::computer(&account.client, &to) {
            Ok(Computer::Collects) => {
                let mut known = self.known();
                if !known.on {
                    return Onward::CollectsNone;
                }
                if known.collect.insert(to) {
                    self.keep(&known);
                }
                Onward::Collects
            }
            Ok(Computer::CollectsNone) => Onward::CollectsNone,
            Ok(Computer::Gone) => {
                let mut known = self.known();
                if known.collect.remove(&to) {
                    self.keep(&known);
                }
                Onward::Gone
            }
            Ok(Computer::Withheld) | Err(_) => Onward::Later,
        }
    }

    /// Forgets the messages `gone`.
    fn forget<'a>(&self, gone: impl IntoIterator<Item = &'a Id>) {
        if let Some(folder) = self.folder().as_ref() {
            for message in gone {
                // One that stays is forgotten the next time.
                let _ = fs::remove_file(folder.join(name(message)));
            }
        }
    }

    /// The messages sealed here.
    fn sealed(&self) -> Vec<Id> {
        let folder = self.folder();
        let files = folder.as_ref().and_then(|folder| fs::read_dir(folder).ok());
        let files = files.into_iter().flatten().flatten();
        files
            .filter_map(|file| page_id(&file.file_name().to_string_lossy()))
            .collect()
    }

    /// What is sealed here besides `known`, in the order written. Only one
    /// that was read and that no computer would take any more is deleted.
    /// One that can't be read or opened now stays for the next time.
    fn orphans(&self, client: &Client, known: &BTreeMap<Id, &str>, now: u64) -> serde_json::Value {
        let mut found = vec![];
        let sealed = self.sealed();
        // Words sent on already are not found as the message they were in.
        let before: BTreeMap<Id, Id> = (sealed.iter())
            .filter_map(|id| Some((*id, self.was(id)?)))
            .collect();
        self.forget(before.values());
        for id in sealed {
            if known.contains_key(&id) {
                continue;
            }
            let Ok(Some(ready)) = self.read(&id) else {
                continue;
            };
            if (now / 1000).saturating_sub(ready.deposit.written) > TOO_OLD.as_secs() {
                self.forget([&id]);
            } else if let Some(content) = account_mail::reopen(client, &ready) {
                found.push((ready.deposit, content));
            }
        }
        found.sort_by_key(|(deposit, _)| deposit.written);
        let told = found.into_iter().map(|(deposit, content)| {
            serde_json::json!({
                "machine": deposit.to,
                "token": content.session,
                "message": page_name(&deposit.id),
                "text": content.text,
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
        let account = pairing.account_of(generation)?;
        let answer = match ask {
            Ask::Leaves { machine } => {
                let known = self.known();
                let to = machine.parse::<Id>();
                serde_json::json!(known.on && to.is_ok_and(|to| known.collect.contains(&to)))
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
            } => {
                let was = was.as_deref().and_then(page_id);
                let (Ok(to), Some(id)) = (machine.parse::<Id>(), page_id(&message)) else {
                    return Ok(serde_json::Value::Null);
                };
                let ready = match self.read(&id).ok().flatten() {
                    Some(ready) if ready.deposit.to == to => Some(ready),
                    Some(_) => None,
                    None => {
                        let known = self.known();
                        if !known.on || !known.collect.contains(&to) {
                            return Ok(serde_json::Value::Null);
                        }
                        let ready = account_mail::ready(
                            &account.client,
                            &Written {
                                message: &id,
                                to: &to,
                                session: &token,
                                text: &text,
                                at: &at,
                                after: after.as_deref().and_then(page_id),
                                ago: now.saturating_sub(written) / 1000,
                            },
                        );
                        // Without it on the disk, it goes only directly.
                        ready.ok().filter(|ready| {
                            let mut kept = serde_json::json!(ready);
                            if let Some(was) = &was {
                                kept["was"] = serde_json::json!(was);
                            }
                            let bytes = kept.to_string().into_bytes();
                            pairing
                                .in_account(generation, || {
                                    self.write(&name(&id), &bytes)
                                        .map_err(|error| Failure::new(error.to_string()))
                                })
                                .is_ok()
                        })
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
            Ask::Onward { machine } => serde_json::json!(self.onward(&account, &machine)),
            Ask::Deposit { message } => {
                serde_json::json!(self.send(&message, |_, ready| {
                    let answer = account.api.asking_once().deposit_message(&ready.deposit);
                    if matches!(answer, Err(Error::NotFound)) {
                        self.keep(&Known {
                            on: false,
                            ..self.known()
                        });
                    }
                    answer.map(|message| message.state)
                }))
            }
            Ask::TakeBack { message } => {
                serde_json::json!(self.send(&message, |id, ready| {
                    let api = account.api.asking_once();
                    let answer = api.take_back_message(id, &ready.take_back);
                    answer.map(|message| message.state)
                }))
            }
            Ask::Stands { messages } => self.stands(&account, &messages),
            Ask::Forget { messages } => {
                self.forget(page_ids(&messages).keys());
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

    fn send(
        &self,
        message: &str,
        ask: impl FnOnce(&Id, &Ready) -> Result<MessageState, Error>,
    ) -> Stood {
        let Some(id) = page_id(message) else {
            return Stood::Unfit;
        };
        match self.read(&id) {
            Err(_) => Stood::Busy,
            Ok(None) => Stood::Unfit,
            Ok(Some(ready)) => match ask(&id, &ready) {
                Ok(state) => state.into(),
                Err(error) => (&error).into(),
            },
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
            if let Some(refusal) = because(RefusalReason::SessionMoved) {
                let to = refusal.moved_to.as_ref().map(Id::to_string);
                told["moved"] = serde_json::json!({ "to": to });
            }
            Some((*ids.get(&stand.id)?, told))
        });
        serde_json::json!(told.collect::<BTreeMap<_, _>>())
    }
}

/// Deletes the files, in the no-backup folder `folder`.
pub fn clear(folder: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder.join(FOLDER)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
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
fn page_id(message: &str) -> Option<Id> {
    let digits = message.replace('-', "");
    if digits.len() != 32 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let mut id = [0; 16];
    for (at, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(Id::from(id))
}

/// The UUID the page calls the message `message` by.
fn page_name(message: &Id) -> String {
    let digits = name(message);
    let parts = [0..8, 8..12, 12..16, 16..20, 20..32].map(|part| &digits[part]);
    parts.join("-")
}

/// The file `message` is kept in.
fn name(message: &Id) -> String {
    let digits = message.0.iter().map(|byte| format!("{byte:02x}"));
    digits.collect()
}
