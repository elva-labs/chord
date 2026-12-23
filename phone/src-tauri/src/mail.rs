//! The messages this phone leaves in the account for a computer.
//!
//! A message is sealed and signed once, as it is written, and kept in a
//! file of its own until the page lets go of it, so that every try sends
//! the same bytes, also after the app was closed. A file holds no word in
//! clear and needs no key to be sent. Whether the account takes messages,
//! and which computers collect them, is kept too, since a message may be
//! written before either could be asked.
//!
//! What the page asks is an [`Ask`]. How a message stands is for the page
//! to keep, beside its words.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chord_link::account_api::Error;
use chord_link::account_crypto::wire::{Id, MessageState, MessagesState, RefusalReason};
use chord_link::account_mail::{self, Ready, Written};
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
    /// Forgets all but these.
    Keep {
        messages: Vec<String>,
    },
}

impl Ask {
    /// Whether it is answered while the app is locked too: it says no word
    /// of the user's, and a message sent just before a lock is to get there.
    pub fn while_locked(&self) -> bool {
        !matches!(self, Ask::Seal { .. } | Ask::Stands { .. })
    }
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
    /// The account answered that it cannot now.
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
        File::open(folder)?.sync_all()?;
        Ok(())
    }

    fn ready(&self, message: &Id) -> Option<Ready> {
        let folder = self.folder();
        let kept = fs::read(folder.as_ref()?.join(name(message))).ok()?;
        serde_json::from_slice(&kept).ok()
    }

    /// Forgets each message `goes` names.
    fn forget(&self, goes: impl Fn(&Id) -> bool) {
        let folder = self.folder();
        let files = folder.as_ref().and_then(|folder| fs::read_dir(folder).ok());
        for file in files.into_iter().flatten().flatten() {
            let message = page_id(&file.file_name().to_string_lossy());
            if message.is_some_and(|message| goes(&message)) {
                // One that stays is forgotten with the next.
                let _ = fs::remove_file(file.path());
            }
        }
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
            } => {
                let (Ok(to), Some(id)) = (machine.parse::<Id>(), page_id(&message)) else {
                    return Ok(serde_json::Value::Null);
                };
                let ready = match self.ready(&id) {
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
                            let bytes = serde_json::to_vec(ready).unwrap_or_default();
                            pairing
                                .in_account(generation, || {
                                    self.write(&name(&id), &bytes)
                                        .map_err(|error| Failure::new(error.to_string()))
                                })
                                .is_ok()
                        })
                    }
                };
                serde_json::json!(ready.map(|ready| serde_json::json!({
                    "from": ready.deposit.from,
                    "written": ready.deposit.written,
                })))
            }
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
                let gone = page_ids(&messages);
                self.forget(|message| gone.contains_key(message));
                serde_json::Value::Null
            }
            Ask::Keep { messages } => {
                let stay = page_ids(&messages);
                self.forget(|message| !stay.contains_key(message));
                serde_json::Value::Null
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
        match self.ready(&id) {
            None => Stood::Unfit,
            Some(ready) => match ask(&id, &ready) {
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
            let gone = stand.reason == Some(RefusalReason::SessionGone);
            Some((
                *ids.get(&stand.id)?,
                serde_json::json!({ "state": Stood::from(stand.state), "sessionGone": gone }),
            ))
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

/// The file `message` is kept in.
fn name(message: &Id) -> String {
    let digits = message.0.iter().map(|byte| format!("{byte:02x}"));
    digits.collect()
}
