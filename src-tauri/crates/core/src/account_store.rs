//! What a machine signed in to a Chord account keeps, and gets back after a
//! restart.
//!
//! All of it is in the operating system's keychain, secret or not. The
//! trusted signing key, the highest epoch seen and the removed devices
//! decide what this machine believes of the server, so they are kept where
//! another process cannot quietly rewrite them, and in the same item as the
//! keys, so that they change together or not at all.
//!
//! The items, under one service name:
//!
//! - `index`: the ids of the accounts with items here, and the one the
//!   machine is in;
//! - `<account id>`: that account's record, or, where the record is longer
//!   than one item holds, a pointer to its parts;
//! - `<account id>/<slot>/<n>`: the parts, in one of two slots. A save fills
//!   the slot the pointer does not name and then replaces the pointer, so a
//!   save that stops partway leaves the record as it was.

pub mod keychain;

mod account;
mod record;

use std::fmt;
use std::sync::{Mutex, MutexGuard};

use zeroize::Zeroizing;

pub use account::{Account, Tokens};
pub use keychain::{Keychain, KeychainError};

use crate::account_crypto::wire::Id;
use record::{Index, Parts, Unreadable};

const INDEX_ITEM: &str = "index";
const SLOTS: [u8; 2] = [0, 1];

/// Which item an error is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Index,
    Account(Id),
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Item::Index => f.write_str("the list of accounts"),
            Item::Account(_) => f.write_str("the account's record"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The keychain could not be used, so nothing is known of what it holds.
    Keychain(KeychainError),
    /// An item that should be there is not.
    Missing(Item),
    /// An item whose bytes are not a record this store wrote.
    Corrupt(Item),
    /// An item a later version of Chord wrote in a form this one cannot
    /// read.
    Newer(Item, u8),
    /// Nothing is kept for this account.
    UnknownAccount,
    /// An epoch below the highest this machine has seen.
    Rollback { epoch: u32, seen: u32 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Keychain(error) => error.fmt(f),
            Error::Missing(item) => write!(f, "{item} is missing from the keychain"),
            Error::Corrupt(item) => write!(f, "{item} in the keychain is damaged"),
            Error::Newer(item, version) => write!(
                f,
                "{item} was saved by a newer version of Chord (format {version})"
            ),
            Error::UnknownAccount => f.write_str("nothing is kept for this account"),
            Error::Rollback { epoch, seen } => {
                write!(f, "epoch {epoch} is below epoch {seen} already seen")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<KeychainError> for Error {
    fn from(error: KeychainError) -> Self {
        Error::Keychain(error)
    }
}

fn unreadable(item: Item) -> impl Fn(Unreadable) -> Error {
    move |why| match why {
        Unreadable::Corrupt => Error::Corrupt(item),
        Unreadable::Newer(version) => Error::Newer(item, version),
    }
}

fn head_name(id: &Id) -> String {
    id.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn part_name(id: &Id, slot: u8, part: u32) -> String {
    format!("{}/{slot}/{part}", head_name(id))
}

/// The one way to the keychain items. A process makes one and shares it: it
/// runs one call at a time.
pub struct AccountStore {
    keychain: Mutex<Box<dyn Keychain>>,
}

impl AccountStore {
    pub fn new(keychain: impl Keychain + 'static) -> Self {
        AccountStore {
            keychain: Mutex::new(Box::new(keychain)),
        }
    }

    /// The store in this machine's keychain.
    #[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
    pub fn system() -> Result<Self, Error> {
        Ok(Self::new(keychain::SystemKeychain::new()?))
    }

    fn keychain(&self) -> MutexGuard<'_, Box<dyn Keychain>> {
        // The lock guards no state of its own, so a panic under it leaves
        // nothing half done that the items do not already allow for.
        self.keychain
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The account the machine is in, or `None` when it is in none.
    pub fn load(&self) -> Result<Option<Account>, Error> {
        let keychain = self.keychain();
        match read_index(&**keychain)?.current {
            Some(id) => read_account(&**keychain, &id).map(Some),
            None => Ok(None),
        }
    }

    /// What is kept for an account, whether or not the machine is in it.
    pub fn account(&self, id: &Id) -> Result<Option<Account>, Error> {
        let keychain = self.keychain();
        if !read_index(&**keychain)?.accounts.contains(id) {
            return Ok(None);
        }
        read_account(&**keychain, id).map(Some)
    }

    /// Puts the machine in an account, with whatever is already kept for it.
    /// What is kept for other accounts stays.
    pub fn enter(&self, id: &Id) -> Result<Account, Error> {
        let keychain = self.keychain();
        let mut index = read_index(&**keychain)?;
        let account = match read_account(&**keychain, id) {
            Ok(account) => account,
            Err(Error::Missing(_)) if !index.accounts.contains(id) => {
                let account = Account::empty(*id);
                write_account(&**keychain, &account)?;
                account
            }
            Err(error) => return Err(error),
        };
        // The record is there before the index names it.
        if !index.accounts.contains(id) {
            index.accounts.push(*id);
        }
        index.current = Some(*id);
        keychain.set(INDEX_ITEM, &index.encode())?;
        Ok(account)
    }

    /// Changes what is kept for an account and saves it, all of the change
    /// or none of it. Nothing is saved when `change` fails.
    pub fn update(
        &self,
        id: &Id,
        change: impl FnOnce(&mut Account) -> Result<(), Error>,
    ) -> Result<Account, Error> {
        let keychain = self.keychain();
        if !read_index(&**keychain)?.accounts.contains(id) {
            return Err(Error::UnknownAccount);
        }
        let mut account = read_account(&**keychain, id)?;
        let seen = account.highest_seen();
        change(&mut account)?;
        if account.id() != id {
            return Err(Error::UnknownAccount);
        }
        if account.highest_seen() < seen {
            return Err(Error::Rollback {
                epoch: account.highest_seen(),
                seen,
            });
        }
        write_account(&**keychain, &account)?;
        Ok(account)
    }

    /// Deletes everything kept for every account, for signing the machine
    /// out and for deleting the account. A wipe that fails partway leaves
    /// the machine in no account, and running it again finishes it.
    ///
    /// A damaged list of accounts is deleted and reported, since the items
    /// it named cannot be found without it. A list a newer version wrote is
    /// left as it is.
    pub fn wipe(&self) -> Result<(), Error> {
        let keychain = self.keychain();
        let mut index = match read_index(&**keychain) {
            Ok(index) => index,
            Err(error @ Error::Corrupt(_)) => {
                keychain.delete(INDEX_ITEM)?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        if index.current.take().is_some() {
            keychain.set(INDEX_ITEM, &index.encode())?;
        }
        for id in &index.accounts {
            keychain.delete(&head_name(id))?;
            for slot in SLOTS {
                clear_slot(&**keychain, id, slot)?;
            }
        }
        keychain.delete(INDEX_ITEM)?;
        Ok(())
    }
}

impl fmt::Debug for AccountStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountStore(..)")
    }
}

fn read_index(keychain: &dyn Keychain) -> Result<Index, Error> {
    match keychain.get(INDEX_ITEM)? {
        Some(bytes) => Index::decode(&bytes).map_err(unreadable(Item::Index)),
        None => Ok(Index::default()),
    }
}

fn read_account(keychain: &dyn Keychain, id: &Id) -> Result<Account, Error> {
    let item = Item::Account(*id);
    let head = keychain.get(&head_name(id))?.ok_or(Error::Missing(item))?;
    let bytes = if Parts::is_pointer(&head) {
        let parts = Parts::decode(&head).map_err(unreadable(item))?;
        let mut pieces = Vec::new();
        for part in 0..parts.count {
            let name = part_name(id, parts.slot, part);
            pieces.push(keychain.get(&name)?.ok_or(Error::Missing(item))?);
        }
        let length = pieces.iter().map(|piece| piece.len()).sum();
        let mut whole = Zeroizing::new(Vec::with_capacity(length));
        for piece in &pieces {
            whole.extend_from_slice(piece);
        }
        if Parts::digest_of(&whole) != parts.digest {
            return Err(Error::Corrupt(item));
        }
        whole
    } else {
        head
    };
    record::decode_account(id, &bytes).map_err(unreadable(item))
}

fn write_account(keychain: &dyn Keychain, account: &Account) -> Result<(), Error> {
    let id = account.id();
    let head = head_name(id);
    let record = record::encode_account(account);
    let limit = keychain.item_limit();
    let live = keychain
        .get(&head)?
        .filter(|old| Parts::is_pointer(old))
        .and_then(|old| Parts::decode(&old).ok())
        .map(|parts| parts.slot);

    let filled = if record.len() <= limit {
        keychain.set(&head, &record)?;
        None
    } else {
        let slot = if live == Some(0) { 1 } else { 0 };
        clear_slot(keychain, id, slot)?;
        let mut count = 0;
        for piece in record.chunks(limit) {
            keychain.set(&part_name(id, slot, count), piece)?;
            count += 1;
        }
        let parts = Parts {
            slot,
            count,
            digest: Parts::digest_of(&record),
        };
        keychain.set(&head, &parts.encode())?;
        Some(slot)
    };

    // The record is saved. Parts it no longer names hold old secrets, and a
    // failure to delete them now is made good by the next save or a wipe.
    for slot in SLOTS {
        if filled != Some(slot) {
            let _ = clear_slot(keychain, id, slot);
        }
    }
    Ok(())
}

/// Deletes a slot's parts, last first, so that those left by a run that
/// stops partway are still numbered from 0 without a gap and are found.
fn clear_slot(keychain: &dyn Keychain, id: &Id, slot: u8) -> Result<(), KeychainError> {
    let mut count = 0;
    while keychain.get(&part_name(id, slot, count))?.is_some() {
        count += 1;
    }
    for part in (0..count).rev() {
        keychain.delete(&part_name(id, slot, part))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "account_store/tests.rs"]
mod tests;
