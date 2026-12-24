//! The messages a phone leaves in the account for a computer: what the
//! phone makes ready to deposit, and what the computer takes out.
//!
//! The phone seals and signs a message once, as [`Ready`], and keeps that
//! until the account has answered: the account takes the same bytes again
//! and refuses others under the same id. The computer reads only what
//! [`Letters`] verified. The API holds no word of a message in clear, and
//! nothing here puts one in an error.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::account_api::{Api, Error};
use crate::account_crypto::envelope::{open_label, MessagePlace};
use crate::account_crypto::message::{
    open_content, open_reason, refusal, seal_message, seal_reason, sign_take_back, verify_message,
};
use crate::account_crypto::wire::{
    Bytes, ClaimMessage, CloseReason, DepositMessage, Id, Message, MessageAnswer, MessageContent,
    MessageKind, MessageState, MessagesState, Platform, RefusalContent, RefusalReason,
    RefuseMessage, TakeBackMessage, MESSAGE_CONTENT_VERSION, MESSAGE_IDS, MESSAGE_SECONDS,
};
use crate::account_crypto::{self as crypto};
use crate::account_devices::mark_collects;
use crate::account_keys::{
    self,
    held_removals::{self, Reader},
};
use crate::account_phone::keys;
use crate::account_signin::Client;
use crate::account_store::Account;
use crate::relay_client::{
    host_removals_path, load_removals, mail_removals_path, removals_path, Peers,
};

/// What the account says of its mailbox. A service without one and a state
/// this Chord does not know are off.
pub fn state(api: &Api) -> Result<MessagesState, Error> {
    Ok(
        match api.account()?.messages.map(|messages| messages.state) {
            Some(state @ (MessagesState::On | MessagesState::Paused)) => state,
            _ => MessagesState::Off,
        },
    )
}

/// What a phone writes to a session.
#[derive(Debug, Clone, Copy)]
pub struct Written<'a> {
    pub message: &'a Id,
    /// The computer the session is on.
    pub to: &'a Id,
    pub session: &'a str,
    /// The words, empty with an answer.
    pub text: &'a str,
    /// The phone's local time, in RFC 3339 with its offset.
    pub at: &'a str,
    /// The message before it from this phone to the session.
    pub after: Option<Id>,
    /// How long ago it was written, in seconds.
    pub ago: u64,
    /// The answer it gives a request of the session, which makes it one and
    /// no message to the agent.
    pub answer: Option<&'a MessageAnswer>,
}

/// A message ready to be deposited and to be taken back, with nothing left
/// to ask the keychain or the account for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub deposit: DepositMessage,
    pub take_back: TakeBackMessage,
}

fn held(client: &Client) -> Result<Account, Error> {
    let not_held = |error| match error {
        keys::Error::Removed | keys::Error::NotPaired => Error::NotSignedIn,
        _ => Error::Invalid("account store"),
    };
    let held = keys::held(client).map_err(not_held)?;
    if held.epoch_keys().is_some() {
        return Ok(held);
    }
    // Only a phone that has just joined has none yet.
    keys::take_up(client).map_err(not_held)?;
    keys::held(client).map_err(not_held)
}

/// Seals and signs `written` as this phone. It asks nothing of the network
/// on a phone that has read anything of its account.
pub fn ready(client: &Client, written: &Written) -> Result<Ready, Error> {
    let held = held(client)?;
    let (Some(epochs), Some(device), Some(from)) =
        (held.epoch_keys(), held.device_keys(), held.device())
    else {
        return Err(Error::NotSignedIn);
    };
    let place = MessagePlace {
        account: held.id(),
        message: written.message,
        from,
        to: written.to,
    };
    let time = client.phone_now().saturating_sub(written.ago);
    let content = MessageContent {
        version: MESSAGE_CONTENT_VERSION,
        kind: match written.answer {
            Some(_) => MessageKind::Answer,
            None => MessageKind::Message,
        },
        session: written.session.into(),
        text: written.text.into(),
        at: written.at.into(),
        after: written.after,
        answer: written.answer.cloned(),
    };
    if content.answer.is_some() && !content.text.is_empty() {
        return Err(Error::NotSent("an answer holds no text of its own"));
    }
    let deposit =
        seal_message(epochs, device, &place, time, &content).map_err(|error| match error {
            crypto::Error::Malformed("message length") => Error::TooLarge,
            _ => Error::NotSent("the message could not be sealed"),
        })?;
    let take_back = sign_take_back(device, &place, time);
    Ok(Ready { deposit, take_back })
}

/// What this phone wrote in `ready`. `None` where the keys it was sealed
/// under are not held.
pub fn reopen(client: &Client, ready: &Ready) -> Option<MessageContent> {
    let held = held(client).ok()?;
    let DepositMessage {
        id,
        from,
        to,
        sealed,
        ..
    } = &ready.deposit;
    let place = MessagePlace {
        account: held.id(),
        message: id,
        from,
        to,
    };
    open_content(held.epoch_keys()?, &place, sealed.as_slice()).ok()
}

/// How a message of this phone's stands in the account, with why the
/// computer refused it where it did and that can be read. A refusal whose
/// reason is under a key this phone has not taken up yet is
/// [`MessageState::Unknown`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stand {
    pub id: Id,
    pub state: MessageState,
    /// When one that waits is dropped, in seconds by the account's clock. The
    /// computer gives none to an agent past [`MESSAGE_SECONDS`], also where
    /// the account would keep it longer.
    pub expires: Option<u64>,
    pub reason: Option<RefusalContent>,
}

/// How the messages `ids` of this phone's stand. One the account does not
/// hold is left out.
pub fn stands(client: &Client, ids: &[Id]) -> Result<Vec<Stand>, Error> {
    let (mut account, api, _) = client.account_snapshot()?;
    let api = api.asking_once();
    let mut stands = Vec::new();
    let mut renewed = false;
    for ids in ids.chunks(MESSAGE_IDS) {
        for message in api.message_states(ids)? {
            let mut why = Why::of(&account, &message);
            if why == Why::NotYet && !renewed {
                // Whatever it finds is the last word of this time.
                renewed = true;
                if keys::take_up(client).is_ok() {
                    account = held(client)?;
                    why = Why::of(&account, &message);
                }
            }
            let (state, reason) = match why {
                Why::Said(reason) => (message.state, Some(reason)),
                Why::NotSaid => (message.state, None),
                Why::NotYet => (MessageState::Unknown, None),
            };
            stands.push(Stand {
                id: message.id,
                state,
                expires: (state == MessageState::Waiting)
                    .then(|| message.expires.min(message.written + MESSAGE_SECONDS)),
                reason,
            });
        }
    }
    Ok(stands)
}

/// Why a computer refused a message, as far as this phone can read it.
#[derive(Debug, PartialEq, Eq)]
enum Why {
    Said(RefusalContent),
    /// It was not refused, or its reason can never be read.
    NotSaid,
    /// The reason is under a newer key than this phone has.
    NotYet,
}

impl Why {
    fn of(account: &Account, message: &Message) -> Why {
        let Some(sealed) = &message.reason else {
            return Why::NotSaid;
        };
        // A phone that has just joined has none.
        let Some(keys) = account.epoch_keys() else {
            return Why::NotYet;
        };
        let sealed = sealed.as_slice();
        match open_reason(keys, account.id(), &message.id, &message.to, sealed) {
            Ok(reason) => Why::Said(reason),
            Err(crypto::Error::UnknownEpoch(epoch)) if epoch > keys.latest().epoch() => Why::NotYet,
            Err(_) => Why::NotSaid,
        }
    }
}

/// How a computer stands with a phone that is about to send a message on to
/// it, on the word of another device of the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Computer {
    /// Its certificate is verified, no removal names it, and it collects
    /// messages.
    Collects,
    /// The same, but it collects none.
    CollectsNone,
    /// It is no computer of the account.
    Gone,
    /// Not known for now, as [`Phone::Withheld`].
    Withheld,
}

/// How `computer` stands in the account now.
pub fn computer(client: &Client, computer: &Id) -> Result<Computer, Error> {
    // A phone that has just joined takes up its keys first.
    held(client)?;
    let letters = Letters::open(client)?;
    let known = letters.knowing(computer)?;
    Ok(match (known.phone(computer)?, known.phones()?) {
        (Phone::Allowed(_), Some(devices)) => match devices.computers.get(computer) {
            Some(true) => Computer::Collects,
            Some(false) => Computer::CollectsNone,
            None => Computer::Gone,
        },
        (Phone::Gone, _) => Computer::Gone,
        _ => Computer::Withheld,
    })
}

/// A message this computer can give to a session's agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Letter {
    pub id: Id,
    pub from: Id,
    /// When the phone signed that it was written, in seconds.
    pub written: u64,
    pub sealed: Bytes,
    pub content: MessageContent,
}

/// An answer to a request of a session, which is for that request alone and
/// for no agent to read as words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub id: Id,
    pub from: Id,
    /// When the phone signed that it was given, in seconds.
    pub written: u64,
    pub session: String,
    pub answer: MessageAnswer,
}

/// One entry of what the account has for this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mail {
    Letter(Box<Letter>),
    Reply(Box<Reply>),
    /// The phone wrote it and this computer can't read it.
    Unreadable {
        id: Id,
    },
    /// This computer took it and the phone asked for it back since.
    AskedBack {
        id: Id,
        from: Id,
        written: u64,
    },
}

/// What the account answered a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claimed {
    /// The message is this computer's. Its phone may have asked for it back
    /// since, which the listing says no more once a claim was answered: the
    /// caller sees to that before it does anything else with the message.
    Taken { asked_back: bool },
    /// It came to its end there, taken back, expired or refused, or can be
    /// no message to this computer. No agent is given it, however it came.
    Ended,
    /// The mailbox takes no messages now and has none by that id.
    NoMailbox,
}

/// How a phone stands with this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phone {
    /// With its name, empty where that can't be read.
    Allowed(String),
    /// The account does not list it, or a removal names it.
    Gone,
    /// Not known for now: the server withholds a removal, which may be of
    /// any phone, or lists this one under a key this computer does not
    /// trust, as while the account's key changes.
    Withheld,
}

struct Phones {
    peers: Peers,
    names: HashMap<Id, String>,
    /// The devices the account lists, whatever their certificates say.
    listed: HashSet<Id>,
    /// Those that are computers, each with whether it collects messages.
    computers: HashMap<Id, bool>,
}

impl Phones {
    /// Whether the account lists `from` and no removal names it, while its
    /// certificate is not under the key trusted here.
    fn unsettled(&self, from: &Id) -> bool {
        self.listed.contains(from) && self.peers.allowed(from) == Err(CloseReason::NotAllowed)
    }
}

/// The computer's side of the mailbox, as one sign-in. It holds the keys it
/// was opened with, so it is opened again for each visit.
pub struct Letters {
    client: Client,
    account: Account,
    api: Api,
    device: Id,
    folder: PathBuf,
    phones: OnceLock<Option<Phones>>,
    /// The mailbox with the account's keys as they are now, where they
    /// changed since this one was opened.
    renewed: OnceLock<Option<Box<Letters>>>,
}

impl Letters {
    pub fn open(client: &Client) -> Result<Self, Error> {
        let (account, api, device) = client.account_snapshot()?;
        if account.trusted().is_none() || account.epoch_keys().is_none() {
            return Err(Error::NotSignedIn);
        }
        Ok(Letters {
            client: client.clone(),
            account,
            // The caller tries again by itself, so nothing waits on a pause.
            api: api.asking_once(),
            device,
            folder: client.store().folder().to_path_buf(),
            phones: OnceLock::new(),
            renewed: OnceLock::new(),
        })
    }

    /// Takes up the keys the account has now. `None` where those are the
    /// ones this was opened with.
    fn renewed(&self) -> Result<Option<&Letters>, Error> {
        if let Some(renewed) = self.renewed.get() {
            return Ok(renewed.as_deref());
        }
        account_keys::ask(&self.api, self.client.store(), self.account.id()).map_err(|error| {
            match error {
                account_keys::Error::Api(error) => error,
                _ => Error::Invalid("the account's keys"),
            }
        })?;
        let now = Letters::open(&self.client)?;
        let epoch = |of: &Letters| of.account.epoch_keys().map(|keys| keys.latest().epoch());
        let aspk = |of: &Letters| of.account.trusted().map(|trusted| trusted.aspk.clone());
        let changed = now.account.id() == self.account.id()
            && (epoch(&now) != epoch(self) || aspk(&now) != aspk(self));
        // Whatever it finds is the last word of this visit.
        let _ = now.renewed.set(None);
        let renewed = self.renewed.get_or_init(|| changed.then(|| Box::new(now)));
        Ok(renewed.as_deref())
    }

    /// The mailbox with the keys that `from` is known under.
    fn knowing(&self, from: &Id) -> Result<&Letters, Error> {
        Ok(match self.phones()? {
            Some(phones) if phones.unsettled(from) => self.renewed()?.unwrap_or(self),
            _ => self,
        })
    }

    pub fn account(&self) -> &Id {
        self.account.id()
    }

    pub fn device(&self) -> &Id {
        &self.device
    }

    pub fn state(&self) -> Result<MessagesState, Error> {
        state(&self.api)
    }

    /// Has the account's list say whether this computer collects what is
    /// left for it, which is where phones read it.
    pub fn mark_collects(&self, collects: bool) -> Result<(), Error> {
        mark_collects(&self.api, &self.device, collects)
    }

    /// Reads all that waits, a page at a time, and hands `take` what each
    /// holds that a phone of the account wrote. The rest is given to no one,
    /// and nothing is while the server withholds a removal.
    pub fn read(&self, mut take: impl FnMut(Mail)) -> Result<(), Error> {
        let mut after = None;
        loop {
            let page = self.api.messages(after.as_ref())?;
            if !page.messages.is_empty() {
                if self.phones()?.is_none() {
                    return Ok(());
                }
                for message in page.messages {
                    let letters = self.knowing(&message.from)?;
                    let Some(phones) = letters.phones()? else {
                        return Ok(());
                    };
                    if let Some(mail) = letters.verified(&phones.peers, message) {
                        take(mail);
                    }
                }
            }
            let Some(next) = page.next else {
                return Ok(());
            };
            if after.is_some_and(|after: Id| after.to_string() >= next.to_string()) {
                return Err(Error::Invalid("a message cursor that does not move"));
            }
            after = Some(next);
        }
    }

    /// How the phone `from` stands, with its name where its messages are
    /// taken now.
    pub fn phone(&self, from: &Id) -> Result<Phone, Error> {
        Ok(match self.knowing(from)?.phones()? {
            None => Phone::Withheld,
            Some(phones) if phones.peers.allowed(from).is_ok() => {
                Phone::Allowed(phones.names.get(from).cloned().unwrap_or_default())
            }
            Some(phones) if phones.unsettled(from) => Phone::Withheld,
            Some(_) => Phone::Gone,
        })
    }

    /// The devices whose messages are read: those that may open this
    /// computer. `None` while the server withholds a removal, since any
    /// phone may be the one removed.
    fn phones(&self) -> Result<Option<&Phones>, Error> {
        if let Some(phones) = self.phones.get() {
            return Ok(phones.as_ref());
        }
        let devices = self.api.devices()?;
        let trusted = self.account.trusted().ok_or(Error::NotSignedIn)?;
        let reader = Reader {
            account: *self.account.id(),
            device: self.device,
            aspk: trusted.aspk.clone(),
            removed_here: self.account.removed().iter().copied().collect(),
            own: self.account.signed_removals().taken(&self.device).cloned(),
        };
        // A removal kept here counts also where the key it was kept under
        // no longer leads to the one trusted.
        let kept = [removals_path, host_removals_path, mail_removals_path]
            .into_iter()
            .filter_map(|path| load_removals(&path(&self.folder), &reader.account));
        let mut gone = reader.removed_here.clone();
        gone.extend(kept.flat_map(|kept| kept.log.removed().copied().collect::<Vec<_>>()));
        let log = held_removals::read_and_keep(&self.api, &self.folder, &reader, &devices)?;
        let peers = log.map(|log| Peers::new(&reader.account, &reader.aspk, &devices, log, gone));
        let keys = self.account.epoch_keys();
        let names = devices.devices.iter().filter_map(|device| {
            let label = device.label.as_slice();
            let name = open_label(keys?, self.account.id(), &device.id, label).ok()?;
            Some((device.id, name))
        });
        let phones = peers.map(|peers| Phones {
            peers,
            names: names.collect(),
            listed: devices.devices.iter().map(|device| device.id).collect(),
            computers: devices
                .devices
                .iter()
                .filter(|device| !matches!(device.platform, Platform::Android | Platform::Ios))
                .map(|device| (device.id, device.collects_messages))
                .collect(),
        });
        Ok(self.phones.get_or_init(|| phones).as_ref())
    }

    fn verified(&self, peers: &Peers, message: Message) -> Option<Mail> {
        let Message {
            id, from, written, ..
        } = message;
        let phone = peers.allowed(&from).ok()?;
        if message.to != self.device {
            return None;
        }
        if message.state != MessageState::Waiting {
            return message
                .take_back
                .then_some(Mail::AskedBack { id, from, written });
        }
        verify_message(self.account.id(), &phone.dsk, &message).ok()?;
        let sealed = message.sealed?;
        let place = self.place(&id, &from);
        match open_content(self.account.epoch_keys()?, &place, sealed.as_slice()) {
            Ok(content) if content.kind == MessageKind::Message => {
                Some(Mail::Letter(Box::new(Letter {
                    id,
                    from,
                    written,
                    sealed,
                    content,
                })))
            }
            Ok(MessageContent {
                kind: MessageKind::Answer,
                session,
                answer: Some(answer),
                ..
            }) => Some(Mail::Reply(Box::new(Reply {
                id,
                from,
                written,
                session,
                answer,
            }))),
            // This computer has not taken up the account's newest key yet.
            Err(crypto::Error::UnknownEpoch(_)) => None,
            _ => Some(Mail::Unreadable { id }),
        }
    }

    fn place<'a>(&'a self, message: &'a Id, from: &'a Id) -> MessagePlace<'a> {
        MessagePlace {
            account: self.account.id(),
            message,
            from,
            to: &self.device,
        }
    }

    /// Opens the envelope of a message to an agent this computer keeps.
    /// `None` where it holds anything else or the keys it was sealed under
    /// are gone, as after signing out, and an error where this computer has not taken up a key as new as its.
    pub fn content(
        &self,
        message: &Id,
        from: &Id,
        sealed: &[u8],
    ) -> Result<Option<MessageContent>, Error> {
        let open = |letters: &Letters| {
            let keys = letters.account.epoch_keys()?;
            let opened = open_content(keys, &letters.place(message, from), sealed);
            Some((opened, keys.latest().epoch()))
        };
        let newer = |opened: &Option<(Result<_, crypto::Error>, u32)>| matches!(opened, Some((Err(crypto::Error::UnknownEpoch(epoch)), latest)) if epoch > latest);
        let mut opened = open(self);
        if newer(&opened) {
            opened = self.renewed()?.map_or(opened, open);
            if newer(&opened) {
                return Err(Error::Invalid("a message under a key not taken up yet"));
            }
        }
        Ok(opened
            .and_then(|(opened, _)| opened.ok())
            .filter(|content| content.kind == MessageKind::Message))
    }

    /// Takes a message for this computer, before it is given to anyone. An
    /// error is no answer.
    pub fn claim(&self, id: &Id, from: &Id, written: u64) -> Result<Claimed, Error> {
        let claim = ClaimMessage {
            from: *from,
            written,
        };
        match self.api.claim_message(id, &claim) {
            Ok(message) if message.state == MessageState::Taken => Ok(Claimed::Taken {
                asked_back: message.take_back,
            }),
            Ok(_) | Err(Error::RecipientGone | Error::BadRequest) => Ok(Claimed::Ended),
            // One that takes messages has none only of a phone it removed.
            Err(Error::NotFound) => Ok(match self.state()? {
                MessagesState::On => Claimed::Ended,
                _ => Claimed::NoMailbox,
            }),
            Err(error) => Err(error),
        }
    }

    /// Ends a message this computer can give to no one. `moved_to` is the
    /// machine its session went to, where that is the reason.
    pub fn refuse(
        &self,
        id: &Id,
        reason: RefusalReason,
        moved_to: Option<Id>,
    ) -> Result<MessageState, Error> {
        let epochs = self.account.epoch_keys().ok_or(Error::NotSignedIn)?;
        let refusal = refusal(reason, moved_to);
        let sealed = seal_reason(epochs, self.account.id(), id, &self.device, &refusal)
            .map_err(|_| Error::NotSent("the reason could not be sealed"))?;
        let refuse = RefuseMessage {
            reason: Bytes(sealed),
        };
        Ok(self.api.refuse_message(id, &refuse)?.state)
    }
}

#[cfg(test)]
#[path = "account_mail/tests.rs"]
mod tests;
