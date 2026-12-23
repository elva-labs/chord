//! The messages a phone leaves in the account for a computer: what the
//! phone makes ready to deposit, and what the computer takes out.
//!
//! The phone seals and signs a message once, as [`Ready`], and keeps that
//! until the account has answered: the account takes the same bytes again
//! and refuses others under the same id. The computer reads only what
//! [`Letters`] verified. The API holds no word of a message in clear, and
//! nothing here puts one in an error.

use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::account_api::{Api, Error};
use crate::account_crypto::envelope::MessagePlace;
use crate::account_crypto::message::{
    open_content, seal_message, seal_reason, sign_take_back, verify_message,
};
use crate::account_crypto::wire::{
    Bytes, ClaimMessage, DepositMessage, Id, Message, MessageContent, MessageKind, MessageState,
    MessagesState, RefusalReason, RefuseMessage, TakeBackMessage, MESSAGE_CONTENT_VERSION,
};
use crate::account_crypto::{self as crypto};
use crate::account_keys::held_removals::{self, Reader};
use crate::account_phone::keys;
use crate::account_signin::Client;
use crate::account_store::Account;
use crate::relay_client::Peers;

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
    pub text: &'a str,
    /// The phone's local time, in RFC 3339 with its offset.
    pub at: &'a str,
    /// The message before it from this phone to the session.
    pub after: Option<Id>,
    /// How long ago it was written, in seconds.
    pub ago: u64,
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
        kind: MessageKind::Message,
        session: written.session.into(),
        text: written.text.into(),
        at: written.at.into(),
        after: written.after,
    };
    let deposit =
        seal_message(epochs, device, &place, time, &content).map_err(|error| match error {
            crypto::Error::Malformed("message length") => Error::TooLarge,
            _ => Error::NotSent("the message could not be sealed"),
        })?;
    let take_back = sign_take_back(device, &place, time);
    Ok(Ready { deposit, take_back })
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

/// One entry of what the account has for this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mail {
    Letter(Box<Letter>),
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

/// The computer's side of the mailbox, as one sign-in. It holds the keys it
/// was opened with, so it is opened again for each visit.
pub struct Letters {
    account: Account,
    api: Api,
    device: Id,
    folder: PathBuf,
    peers: OnceLock<Option<Peers>>,
}

impl Letters {
    pub fn open(client: &Client) -> Result<Self, Error> {
        let (account, api, device) = client.account_snapshot()?;
        if account.trusted().is_none() || account.epoch_keys().is_none() {
            return Err(Error::NotSignedIn);
        }
        Ok(Letters {
            account,
            // The caller tries again by itself, so nothing waits on a pause.
            api: api.asking_once(),
            device,
            folder: client.store().folder().to_path_buf(),
            peers: OnceLock::new(),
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

    /// Reads all that waits, a page at a time, and hands `take` what each
    /// holds that a phone of the account wrote. The rest is given to no one,
    /// and nothing is while the server withholds a removal.
    pub fn read(&self, mut take: impl FnMut(Mail)) -> Result<(), Error> {
        let mut after = None;
        loop {
            let page = self.api.messages(after.as_ref())?;
            if !page.messages.is_empty() {
                let Some(peers) = self.peers()? else {
                    return Ok(());
                };
                for message in page.messages {
                    if let Some(mail) = self.verified(peers, message) {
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

    /// Whether messages of the phone `from` are taken now. One the account
    /// no longer lists, or a removal names, has none taken.
    pub fn allows(&self, from: &Id) -> Result<bool, Error> {
        let peers = self.peers()?;
        Ok(peers.is_some_and(|peers| peers.allowed(from).is_ok()))
    }

    /// The devices whose messages are read: those that may open this
    /// computer. `None` while the server withholds a removal, since any
    /// phone may be the one removed.
    fn peers(&self) -> Result<Option<&Peers>, Error> {
        if let Some(peers) = self.peers.get() {
            return Ok(peers.as_ref());
        }
        let devices = self.api.devices()?;
        let trusted = self.account.trusted().ok_or(Error::NotSignedIn)?;
        let reader = Reader {
            account: *self.account.id(),
            device: self.device,
            aspk: trusted.aspk.clone(),
            removed_here: self.account.removed().iter().copied().collect(),
            own: self
                .account
                .signed_removals()
                .taken(&self.device)
                .cloned(),
        };
        let log = held_removals::read(&self.api, &self.folder, &reader, &devices)?;
        let peers = log.map(|log| {
            Peers::new(
                &reader.account,
                &reader.aspk,
                &devices,
                log,
                reader.removed_here,
            )
        });
        Ok(self.peers.get_or_init(|| peers).as_ref())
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

    /// Opens the envelope of a message this computer keeps. `None` where
    /// the keys it was sealed under are gone, as after signing out.
    pub fn content(&self, message: &Id, from: &Id, sealed: &[u8]) -> Option<MessageContent> {
        open_content(
            self.account.epoch_keys()?,
            &self.place(message, from),
            sealed,
        )
        .ok()
    }

    /// Takes a message for this computer, before it is given to anyone. The
    /// answer says how the message stands: it is this computer's only where
    /// that is [`MessageState::Taken`].
    pub fn claim(&self, id: &Id, from: &Id, written: u64) -> Result<MessageState, Error> {
        let claim = ClaimMessage {
            from: *from,
            written,
        };
        Ok(self.api.claim_message(id, &claim)?.state)
    }

    /// Ends a message this computer can give to no one.
    pub fn refuse(&self, id: &Id, reason: RefusalReason) -> Result<MessageState, Error> {
        let epochs = self.account.epoch_keys().ok_or(Error::NotSignedIn)?;
        let sealed = seal_reason(epochs, self.account.id(), id, &self.device, reason)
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
