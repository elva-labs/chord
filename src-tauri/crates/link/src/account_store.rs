//! What a machine signed in to a Chord account keeps, and gets back after a
//! restart.
//!
//! All of it is in the operating system's keychain, secret or not, and in
//! one record per account, so that the trusted signing key, the highest
//! epoch seen, the removed devices and the keys change together or not at
//! all. The keychain keeps the record from other users of the machine and
//! from someone who reads its disk while it is off. It does not keep it from
//! every process the user runs, which may be allowed to read or rewrite it,
//! nor from being put back to an older copy by a restore.
//!
//! The platform's keychain crates copy an item's bytes on the way in and
//! out, and those for macOS and the Secret Service do not clear their
//! copies.
//!
//! Each call holds an exclusive lock on `account.lock` in the app's folder,
//! so that calls from every store and every process run one at a time.
//!
//! The store also carries whether the system is asleep: from the moment it
//! says it is going to sleep until it wakes fully, with a user at it. While
//! it is, the sign-in starts no refresh and the sync runs no pass, so a
//! refresh token is never spent in a wake too short to read the answer.
//! [`AccountStore::sleeping`] sets it and waits, bounded, for a call under
//! way to save; [`AccountStore::awake`] clears it. A store made by
//! [`AccountStore::new`] has a flag of its own; the system's is one for the
//! process.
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
//!
//! `chord-remote` keeps the same items in a store of its own, in the system
//! keychain where it can be written and in files where it cannot; see
//! [`remote_place`].

pub mod keychain;
pub mod pairings;

mod access;
mod account;
mod built;
mod record;
pub mod signed;

use std::fmt;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use zeroize::Zeroizing;

pub use access::Access;
pub(crate) use account::PendingDevice;
pub use account::{
    Account, PendingKeys, PendingRotation, PhoneFinish, Profile, RetiredKeys, Tokens,
};
pub use keychain::{Keychain, KeychainError};

use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::Id;
use built::BuiltKeys;
use keychain::{Refusal, Remembering};
use record::{Index, Parts, Unreadable};

const INDEX_ITEM: &str = "index";
const LOCK_FILE: &str = "account.lock";
const SLOTS: [u8; 2] = [0, 1];

/// What [`AccountStore::update_waiting`] does with a change: save it, or
/// leave the record as it was read.
pub enum Change<T> {
    Save(T),
    Leave(T),
}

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
    /// A chain that ends at one epoch, with keys whose newest is another.
    Mismatch { trusted: u32, keys: u32 },
    /// A signing key other than the one trusted at the same epoch.
    OtherKey { epoch: u32 },
    /// A chain end at epoch 0, which no account's keys are at.
    NoEpoch,
    /// The lock that keeps calls apart could not be taken.
    Lock(String),
    /// A wipe found the list of accounts damaged and removed it. The records
    /// it named cannot be found without it.
    RecordsMayRemain,
    /// A wipe found a list of accounts a later version wrote, and changed
    /// nothing.
    WipeNeedsNewer(u8),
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
            Error::Mismatch { trusted, keys } => write!(
                f,
                "the trusted key is for epoch {trusted} and the newest epoch key for epoch {keys}"
            ),
            Error::OtherKey { epoch } => write!(
                f,
                "a different signing key is already trusted at epoch {epoch}"
            ),
            Error::NoEpoch => f.write_str("no account's keys are at epoch 0"),
            Error::Lock(why) => write!(f, "the account could not be locked for use: {why}"),
            Error::RecordsMayRemain => f.write_str(
                "the list of accounts in the keychain was damaged and has been removed, \
                 so account records may remain in the keychain",
            ),
            Error::WipeNeedsNewer(version) => write!(
                f,
                "nothing was signed out: a newer version of Chord saved the list of \
                 accounts (format {version}), and signing out needs that version"
            ),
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

/// The way to the keychain items. Clones are the same store, so one can be
/// moved to the thread a blocking call is made on.
#[derive(Clone)]
pub struct AccountStore {
    shared: Arc<Shared>,
}

struct Shared {
    keychain: Mutex<Box<dyn Keychain>>,
    /// The device keys built from the records read and written, used only
    /// with the keychain held.
    built: BuiltKeys,
    folder: PathBuf,
    /// What the user last answered the system with, where the store
    /// remembers a refusal.
    refusal: Refusal,
    /// The system is going to sleep, or has woken without a user at it.
    asleep: AtomicBool,
    /// The wait for the store that [`AccountStore::settle`] started last.
    settling: Mutex<Option<Arc<Settling>>>,
}

/// One wait for the store to be free, which every settle shares while it
/// lasts.
#[derive(Default)]
struct Settling {
    /// Whether the store was taken, once the wait has ended.
    taken: Mutex<Option<bool>>,
    ended: Condvar,
}

/// The keychain, for the length of one call.
struct Held<'a> {
    /// Unlocked when dropped, which is before the mutex is released.
    _file: File,
    keychain: MutexGuard<'a, Box<dyn Keychain>>,
}

impl AccountStore {
    /// Signal a relay when a saved record revokes its identity or a peer.
    pub fn watch_access(&self, access: &Arc<Access>) {
        self.shared.built.access.add(access);
    }

    /// Wake a reader when a record gains or loses its session. The
    /// callback runs under the store lock and must only signal.
    pub fn on_session_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.shared.built.session_changed.set(Box::new(wake));
    }

    /// The last successful read or write found no tokens.
    pub fn without_tokens(&self, id: &Id) -> bool {
        self.shared
            .built
            .without_tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(id)
    }

    /// Observes the epoch keys actually read or saved by this store. The
    /// observer runs under the store lock and must never call back into it.
    pub fn watch_epochs(
        &self,
        observe: impl Fn(&Id, Option<&crate::account_crypto::keyring::EpochKeys>)
            + Send
            + Sync
            + 'static,
    ) {
        let _ = self.shared.built.watch.set(Box::new(move |account| {
            observe(account.id(), account.epoch_keys())
        }));
    }

    /// The app's folder, which the store keeps its files in and which
    /// names it.
    pub fn folder(&self) -> &Path {
        &self.shared.folder
    }

    /// A store over `keychain`, whose calls lock a file in `folder`, the
    /// app's folder: `.chord` in the user's home on the desktop, the app's
    /// own data folder on a phone.
    pub fn new(keychain: impl Keychain + 'static, folder: &Path) -> Self {
        Self::over(Box::new(keychain), Refusal::default(), folder)
    }

    /// As [`new`](Self::new), for a keychain that may ask the user: once
    /// they refuse, every call fails with that refusal and the keychain is
    /// left alone until [`ask_again`](Self::ask_again).
    pub fn remembering_a_refusal(keychain: impl Keychain + 'static, folder: &Path) -> Self {
        let refusal = Refusal::default();
        let keychain = Remembering {
            keychain,
            refusal: refusal.clone(),
        };
        Self::over(Box::new(keychain), refusal, folder)
    }

    /// The user does something that needs the keychain, so the system may
    /// ask them again if they refused before. Answers whether they had.
    pub fn ask_again(&self) -> bool {
        self.shared.refusal.forget()
    }

    fn over(keychain: Box<dyn Keychain>, refusal: Refusal, folder: &Path) -> Self {
        AccountStore {
            shared: Arc::new(Shared {
                keychain: Mutex::new(keychain),
                refusal,
                built: BuiltKeys::default(),
                folder: folder.to_path_buf(),
                asleep: AtomicBool::new(false),
                settling: Mutex::new(None),
            }),
        }
    }

    /// The store in this machine's keychain, one for the whole process,
    /// with its files in `folder`, the app's folder. A call that fails is
    /// tried afresh by the next, except after the user refused the app the
    /// keychain, which [remains](Self::remembering_a_refusal) for the run.
    #[cfg(all(
        any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "android",
            target_os = "ios"
        ),
        not(target_env = "musl")
    ))]
    pub fn system(folder: &Path) -> Result<Self, Error> {
        static SYSTEM: Mutex<Option<AccountStore>> = Mutex::new(None);
        let mut system = SYSTEM.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(store) = &*system {
            return Ok(store.clone());
        }
        let store = Self::remembering_a_refusal(keychain::SystemKeychain::new()?, folder);
        *system = Some(store.clone());
        Ok(store)
    }

    /// `chord-remote`'s store, apart from the app's, as a signed-in daemon
    /// reads it: in files in `remote/account` in `folder`, the app's
    /// folder, when they hold an account, and otherwise in the system
    /// keychain under a service name of its own where this build has one
    /// that answers. See [`remote_place`].
    #[cfg(unix)]
    pub fn remote(folder: &Path) -> Result<Self, Error> {
        Self::remote_for(folder, Use::Read)
    }

    /// `chord-remote`'s store for a sign-in, which writes to it: as
    /// [`remote`](Self::remote), except that a system keychain that cannot
    /// be written now, as a locked one cannot, gives way to the files, and
    /// a system keychain it uses is the one the machine reads from after.
    #[cfg(unix)]
    pub fn remote_to_sign_in(folder: &Path) -> Result<Self, Error> {
        Self::remote_for(folder, Use::SignIn)
    }

    #[cfg(unix)]
    fn remote_for(folder: &Path, purpose: Use) -> Result<Self, Error> {
        let files = keychain::FileKeychain::new(&remote_folder(folder))?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if !keychain::files_only() {
            let system = keychain::SystemKeychain::for_service(keychain::remote_service_name());
            let place = choose_remote_place(
                &files,
                system
                    .as_ref()
                    .map(|system| system as &dyn Keychain)
                    .map_err(Clone::clone),
                purpose,
            )?;
            if let (Place::System, Ok(system)) = (place, system) {
                return Ok(Self::new(system, folder));
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let _ = purpose;
        Ok(Self::new(files, folder))
    }

    /// Whether the system is between going to sleep and waking fully.
    pub fn asleep(&self) -> bool {
        self.shared.asleep.load(Ordering::SeqCst)
    }

    /// The system is going to sleep: no refresh starts until
    /// [`awake`](Self::awake). Waits up to `within` for a call holding the
    /// store, such as a refresh whose answer is being read, to end and
    /// save, and answers whether it did.
    pub fn sleeping(&self, within: Duration) -> bool {
        self.shared.asleep.store(true, Ordering::SeqCst);
        self.settle(within)
    }

    /// The system woke fully, with a user at it.
    pub fn awake(&self) {
        self.shared.asleep.store(false, Ordering::SeqCst);
    }

    /// Waits up to `within` for every call holding the store, in this
    /// process and others, to end, and answers whether they did. The store
    /// is taken on a thread of its own, which goes on waiting after a
    /// timeout and lets the store go as soon as it has it. A settle made
    /// while that thread still waits shares it.
    pub fn settle(&self, within: Duration) -> bool {
        let settling = {
            let mut slot = self
                .shared
                .settling
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let waiting = slot.as_ref().filter(|settling| {
                settling
                    .taken
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_none()
            });
            match waiting {
                Some(settling) => settling.clone(),
                None => {
                    let settling = Arc::new(Settling::default());
                    let taking = settling.clone();
                    let store = self.clone();
                    let spawned = std::thread::Builder::new()
                        .name("account-settle".into())
                        .spawn(move || {
                            let taken = store.lock().is_ok();
                            *taking.taken.lock().unwrap_or_else(PoisonError::into_inner) =
                                Some(taken);
                            taking.ended.notify_all();
                        });
                    if spawned.is_err() {
                        return false;
                    }
                    *slot = Some(settling.clone());
                    settling
                }
            }
        };
        let taken = settling
            .taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (taken, _) = settling
            .ended
            .wait_timeout_while(taken, within, |taken| taken.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        taken.unwrap_or(false)
    }

    fn lock(&self) -> Result<Held<'_>, Error> {
        // The mutex guards no state of its own, so a panic under it leaves
        // nothing half done that the items do not already allow for.
        let keychain = self
            .shared
            .keychain
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let file =
            lock_file(&self.shared.folder).map_err(|error| Error::Lock(error.to_string()))?;
        Ok(Held {
            _file: file,
            keychain,
        })
    }

    /// The account the machine is in, or `None` when it is in none.
    pub fn load(&self) -> Result<Option<Account>, Error> {
        let held = self.lock()?;
        let keychain = &**held.keychain;
        let built = &self.shared.built;
        match listed(keychain, built)?.current {
            Some(id) => read_account(keychain, built, &id).map(Some),
            None => Ok(None),
        }
    }

    /// What is kept for an account, whether or not the machine is in it.
    pub fn account(&self, id: &Id) -> Result<Option<Account>, Error> {
        let held = self.lock()?;
        let keychain = &**held.keychain;
        let built = &self.shared.built;
        if !listed(keychain, built)?.accounts.contains(id) {
            return Ok(None);
        }
        read_account(keychain, built, id).map(Some)
    }

    /// The ids of every account with a record here.
    pub fn accounts(&self) -> Result<Vec<Id>, Error> {
        let held = self.lock()?;
        Ok(listed(&**held.keychain, &self.shared.built)?.accounts)
    }

    /// Puts the machine in an account, with whatever is already kept for it.
    /// What is kept for other accounts stays. Items for an account the list
    /// does not name are left over, and are deleted.
    pub fn enter(&self, id: &Id) -> Result<Account, Error> {
        let held = self.lock()?;
        let keychain = &**held.keychain;
        let built = &self.shared.built;
        let mut index = listed(keychain, built)?;
        let account = if index.accounts.contains(id) {
            read_account(keychain, built, id)?
        } else {
            delete_account(keychain, built, id)?;
            let account = Account::empty(*id);
            // The record is there before the list names it.
            write_account(keychain, built, &account)?;
            index.accounts.push(*id);
            account
        };
        index.current = Some(*id);
        keychain.set(INDEX_ITEM, &index.encode())?;
        built.access.current(index.current);
        Ok(account)
    }

    /// Changes what is kept for an account and saves it, all of the change
    /// or none of it. Nothing is saved when `change` fails.
    ///
    /// `change` runs with the store locked, against every process. It must
    /// not call a store, which would never return, nor wait on the network.
    pub fn update(
        &self,
        id: &Id,
        change: impl FnOnce(&mut Account) -> Result<(), Error>,
    ) -> Result<Account, Error> {
        self.update_waiting(id, |account| change(account).map(Change::Save))
            .map(|((), account)| account)
    }

    /// Like [`update`](Self::update), for a change that needs one call to
    /// another machine made with the record in hand, such as redeeming a
    /// token that may be redeemed once. `change` says whether its change is
    /// saved, and what it returns is handed back with the account as saved,
    /// or as read when nothing was.
    ///
    /// Every other call to every store waits while `change` runs, so it
    /// must bound what it waits on with a timeout. It must not call a store,
    /// which would never return.
    pub fn update_waiting<T, E: From<Error>>(
        &self,
        id: &Id,
        change: impl FnOnce(&mut Account) -> Result<Change<T>, E>,
    ) -> Result<(T, Account), E> {
        let held = self.lock()?;
        let keychain = &**held.keychain;
        let built = &self.shared.built;
        if !listed(keychain, built)?.accounts.contains(id) {
            return Err(Error::UnknownAccount.into());
        }
        Self::change_locked(keychain, built, id, change)
    }

    /// Changes the current account while holding the cross-process lock,
    /// including while the bounded network calls in `change` run.
    pub(crate) fn update_current_waiting<T, E: From<Error>>(
        &self,
        change: impl FnOnce(
            &mut Account,
            &(dyn Fn(&Account) -> Result<(), Error> + Sync),
        ) -> Result<Change<T>, E>,
    ) -> Result<(T, Account), E> {
        let held = self.lock()?;
        let keychain = &**held.keychain;
        let built = &self.shared.built;
        let id = listed(keychain, built)?
            .current
            .ok_or(Error::UnknownAccount)?;
        Self::change_locked(keychain, built, &id, |record| {
            change(record, &|record| write_account(keychain, built, record))
        })
    }

    fn change_locked<T, E: From<Error>>(
        keychain: &dyn Keychain,
        built: &BuiltKeys,
        id: &Id,
        change: impl FnOnce(&mut Account) -> Result<Change<T>, E>,
    ) -> Result<(T, Account), E> {
        let mut account = read_account(keychain, built, id)?;
        let seen = account.highest_seen();
        let value = match change(&mut account)? {
            Change::Save(value) => value,
            Change::Leave(value) => return Ok((value, read_account(keychain, built, id)?)),
        };
        if account.id() != id {
            return Err(Error::UnknownAccount.into());
        }
        if account.highest_seen() < seen {
            return Err(Error::Rollback {
                epoch: account.highest_seen(),
                seen,
            }
            .into());
        }
        write_account(keychain, built, &account)?;
        Ok((value, account))
    }

    /// Sets the account's keys aside for an account the user confirmed was
    /// reset on another machine: the account key, the trusted chain end,
    /// the epoch keys and the highest epoch seen move to the record's
    /// [`RetiredKeys`], the one change that may lower the live
    /// highest epoch. Nothing is destroyed but the device keys the retired
    /// key certified. `confirmed` is the chain end the user was told of; a
    /// record that trusts another one keeps its keys and answers
    /// [`Error::OtherKey`], and one that trusts none and holds no key is
    /// left as it is.
    pub fn retire_keys(&self, id: &Id, confirmed: &ChainEnd) -> Result<(), Error> {
        let held = self.lock()?;
        let keychain = &**held.keychain;
        let built = &self.shared.built;
        if !listed(keychain, built)?.accounts.contains(id) {
            return Err(Error::UnknownAccount);
        }
        let mut account = read_account(keychain, built, id)?;
        match account.trusted() {
            Some(trusted) if trusted == confirmed => {}
            None if account.key().is_none() => return Ok(()),
            _ => {
                return Err(Error::OtherKey {
                    epoch: confirmed.epoch,
                })
            }
        }
        account.retire_keys();
        write_account(keychain, built, &account)
    }

    /// The phone records a pending sign-out or removal here until the wipe finishes.
    pub const PHONE_LEAVING: &'static str = "leaving";

    /// Background work must wait until the phone can use its account.
    pub fn phone_background_blocked(&self) -> bool {
        self.folder()
            .join(Self::PHONE_LEAVING)
            .try_exists()
            .unwrap_or(true)
            || self.phone_confirmation().unwrap_or(true)
            || self.phone_cancelling().unwrap_or(true)
            || self.phone_unwiped().unwrap_or(true)
    }

    /// A typed pairing needs confirmation before any account work, including
    /// after a restart. The marker is written before a poll can keep keys.
    pub fn set_phone_confirmation(&self, pending: bool) -> Result<(), Error> {
        let held = self.lock()?;
        if pending {
            held.keychain.set("phone-confirmation", b"1")?;
        } else {
            held.keychain.delete("phone-confirmation")?;
        }
        Ok(())
    }

    /// Ends a replacement pairing. Until confirmation the phone can go
    /// back to the exact account it had before entering the code.
    pub fn finish_phone_replacement(&self, accepted: bool) -> Result<bool, Error> {
        let held = self.lock()?;
        let chain = &**held.keychain;
        let built = &self.shared.built;
        let Some(id) = listed(chain, built)?.current else {
            return Ok(false);
        };
        let mut current = read_account(chain, built, &id)?;
        let Some(saved) = current.paused_phone.take() else {
            return Ok(current.needs_setup());
        };
        // A tentative pairing has not superseded the paused account.
        // Cancellation can restore only that specific saved record.
        let paused = record::decode_account(&id, &saved).map_err(unreadable(Item::Account(id)))?;
        if !paused.needs_setup() || paused.paused_phone.is_some() {
            return Err(Error::Corrupt(Item::Account(id)));
        }
        if !accepted {
            current = paused;
        } else if let Some(old) = paused.device().filter(|old| current.device() != Some(*old)) {
            current.superseded.push(*old);
            current.known.remove(old);
        }
        write_account(chain, built, &current)?;
        Ok(!accepted)
    }

    pub fn phone_confirmation(&self) -> Result<bool, Error> {
        Ok(self.lock()?.keychain.get("phone-confirmation")?.is_some())
    }

    /// Whether a phone cancellation must finish before this store is used.
    pub fn phone_cancelling(&self) -> Result<bool, Error> {
        let held = self.lock()?;
        Ok(held.keychain.get("phone-cancelling")?.is_some())
    }

    /// Records cancellation independently of the account index and record.
    pub fn cancel_phone(&self) -> Result<(), Error> {
        let held = self.lock()?;
        held.keychain.set("phone-cancelling", b"1")?;
        Ok(())
    }

    /// Clears cancellation after every writer stopped and all keys were wiped.
    pub fn phone_cancelled(&self) -> Result<(), Error> {
        let held = self.lock()?;
        held.keychain.delete("phone-cancelling")?;
        Ok(())
    }

    /// Wipes the phone-owned service, including records absent from a
    /// damaged index. Without namespace enumeration an uncertain wipe
    /// remains marked and cannot be mistaken for an empty store.
    pub fn wipe_phone(&self) -> Result<(), Error> {
        {
            let held = self.lock()?;
            let chain = &**held.keychain;
            self.shared.built.access.current(None);
            chain.set("phone-unwiped", b"1")?;
            if let Some(result) = chain.clear_service(&["phone-unwiped", "phone-cancelling"]) {
                result?;
                self.shared.built.clear();
                chain.delete("phone-unwiped")?;
                return Ok(());
            }
            // An absent index after an interrupted wipe proves nothing.
            if chain.get(INDEX_ITEM)?.is_none() {
                return Err(Error::RecordsMayRemain);
            }
            read_index(chain)?;
        }
        self.wipe()?;
        self.set_phone_confirmation(false)?;
        self.lock()?.keychain.delete("phone-unwiped")?;
        Ok(())
    }

    /// A phone wipe was interrupted or could not establish complete deletion.
    pub fn phone_unwiped(&self) -> Result<bool, Error> {
        Ok(self.lock()?.keychain.get("phone-unwiped")?.is_some())
    }

    /// Deletes everything kept for every account, for signing the machine
    /// out and for deleting the account. A wipe that fails partway leaves
    /// the machine in no account, and running it again finishes it.
    ///
    /// A damaged list of accounts is deleted and reported as
    /// [`Error::RecordsMayRemain`]. A list a newer version wrote is left as
    /// it is.
    pub fn wipe(&self) -> Result<(), Error> {
        self.wipe_waiting(|_, _, _| Ok::<_, Error>(()))
    }

    /// Checks readable records and performs bounded sign-out calls before
    /// wiping, under the same lock as the deletion. Damaged records are
    /// still deleted. A record the keychain refuses to give may hold the
    /// only copy of the account key, so a refusal leaves every item
    /// unchanged, as a failure from `before` does.
    pub(crate) fn wipe_waiting<T, E: From<Error>>(
        &self,
        before: impl FnOnce(
            Option<Id>,
            &mut [Account],
            &(dyn Fn(&Account) -> Result<(), Error> + Sync),
        ) -> Result<T, E>,
    ) -> Result<T, E> {
        let held = self.lock()?;
        let keychain = &**held.keychain;
        let built = &self.shared.built;
        built.clear();
        let mut index = match read_index(keychain) {
            Ok(index) => index,
            Err(Error::Corrupt(_)) => {
                keychain.delete(INDEX_ITEM).map_err(Error::from)?;
                built.access.current(None);
                return Err(Error::RecordsMayRemain.into());
            }
            Err(Error::Newer(_, version)) => return Err(Error::WipeNeedsNewer(version).into()),
            Err(error) => return Err(error.into()),
        };
        let mut records = Vec::new();
        for id in &index.accounts {
            match read_account(keychain, built, id) {
                Ok(record) => records.push(record),
                Err(error @ Error::Keychain(_)) => return Err(error.into()),
                Err(_) => {}
            }
        }
        let result = before(index.current, &mut records, &|record| {
            write_account(keychain, built, record)
        })?;
        if index.current.take().is_some() {
            keychain
                .set(INDEX_ITEM, &index.encode())
                .map_err(Error::from)?;
        }
        built.access.current(None);
        for id in &index.accounts {
            delete_account(keychain, built, id).map_err(Error::from)?;
        }
        keychain.delete(INDEX_ITEM).map_err(Error::from)?;
        Ok(result)
    }
}

impl fmt::Debug for AccountStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountStore(..)")
    }
}

/// The folder `chord-remote` keeps its account's items in where it keeps
/// them in files, in `folder`, the app's folder.
pub fn remote_folder(folder: &Path) -> PathBuf {
    folder.join("remote").join("account")
}

/// What `chord-remote`'s store is opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// A daemon or a command that reads what a sign-in kept.
    Read,
    /// A sign-in, which writes the account's items.
    SignIn,
}

/// Where `chord-remote` keeps its account's items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In files of the user's own, 0600 in a folder 0700.
    Files,
    /// In the system keychain: the login keychain on macOS, the Secret
    /// Service on Linux.
    System,
}

/// What a look at the system keychain found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// It answered, holding an account or not.
    Answered { holds: bool },
    /// It did not answer, or refused what was asked.
    Refused(KeychainError),
}

/// The name of the item in `chord-remote`'s folder that says its account
/// was kept in the system keychain. It holds no secret.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const SYSTEM_MARK: &str = "system";

/// Where `chord-remote`'s items are, given whether the files hold an
/// account, whether a sign-in kept its account in the system keychain, and
/// what the system keychain answered, where this build has one. Where a
/// machine has kept its account is where it reads it: files that hold one,
/// or the system keychain once a sign-in chose it, which says it is locked
/// when it is, rather than that the machine is signed out. A machine that
/// has not chosen uses the system keychain when it can be used, and files
/// when it is locked, refuses, is not there or the build has none, so a Mac
/// no one is logged in at keeps its account in files. A choice is made at
/// a sign-in, which probes with a write.
pub fn remote_place(in_files: bool, marked: bool, system: Option<&Probe>) -> Place {
    match (in_files, marked, system) {
        (true, _, _) => Place::Files,
        (false, true, _) => Place::System,
        (false, false, Some(Probe::Answered { .. })) => Place::System,
        (false, false, _) => Place::Files,
    }
}

/// Where `chord-remote`'s items are, from what `files` hold and what
/// `system`, the system keychain, answers, where this build has one. A
/// sign-in that chooses the system keychain leaves the mark that makes it
/// the machine's place from then on.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn choose_remote_place(
    files: &dyn Keychain,
    system: Result<&dyn Keychain, KeychainError>,
    purpose: Use,
) -> Result<Place, Error> {
    let in_files = files.get(INDEX_ITEM)?.is_some();
    if in_files {
        return Ok(Place::Files);
    }
    let marked = files.get(SYSTEM_MARK)?.is_some();
    let probed = match system {
        Ok(system) if !marked => probe(system, purpose),
        Ok(_) => Probe::Answered { holds: true },
        Err(error) => Probe::Refused(error),
    };
    let place = remote_place(false, marked, Some(&probed));
    if place == Place::System && purpose == Use::SignIn && !marked {
        files.set(SYSTEM_MARK, b"system")?;
    }
    Ok(place)
}

/// The name of the item a sign-in writes and removes to learn whether the
/// system keychain can be written now.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const PROBE_ITEM: &str = "probe";

/// Looks at the system keychain: a read of the index, and for a sign-in a
/// write, since a locked keychain may still answer a read of an item it
/// does not hold.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn probe(system: &dyn Keychain, purpose: Use) -> Probe {
    let holds = match system.get(INDEX_ITEM) {
        Ok(found) => found.is_some(),
        Err(error) => return Probe::Refused(error),
    };
    if purpose == Use::SignIn && !holds {
        if let Err(error) = system
            .set(PROBE_ITEM, b"")
            .and_then(|()| system.delete(PROBE_ITEM))
        {
            return Probe::Refused(error);
        }
    }
    Probe::Answered { holds }
}

/// Opens and locks the lock file in `dir`, waiting for whoever holds it.
fn lock_file(dir: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(dir)?;
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(LOCK_FILE))?;
    file.lock()?;
    Ok(file)
}

fn read_index(keychain: &dyn Keychain) -> Result<Index, Error> {
    match keychain.get(INDEX_ITEM)? {
        Some(bytes) => Index::decode(&bytes).map_err(unreadable(Item::Index)),
        None => Ok(Index::default()),
    }
}

/// The list of accounts, letting go of the keys kept for accounts it does
/// not name, or of every account's keys when it cannot be read.
fn listed(keychain: &dyn Keychain, built: &BuiltKeys) -> Result<Index, Error> {
    let index = read_index(keychain);
    match &index {
        Ok(index) => {
            built.access.current(index.current);
            built.keep_only(&index.accounts)
        }
        Err(_) => built.clear(),
    }
    index
}

/// An account's record. One that cannot be read lets go of the keys kept
/// for the account.
fn read_account(keychain: &dyn Keychain, built: &BuiltKeys, id: &Id) -> Result<Account, Error> {
    read_record(keychain, built, id).inspect_err(|_| built.forget(id))
}

fn read_record(keychain: &dyn Keychain, built: &BuiltKeys, id: &Id) -> Result<Account, Error> {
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
    built.read(id, |build| {
        record::decode_account_with(id, &bytes, build).map_err(unreadable(item))
    })
}

fn write_account(
    keychain: &dyn Keychain,
    built: &BuiltKeys,
    account: &Account,
) -> Result<(), Error> {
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
    built.keep(account);
    Ok(())
}

fn delete_account(
    keychain: &dyn Keychain,
    built: &BuiltKeys,
    id: &Id,
) -> Result<(), KeychainError> {
    built.forget(id);
    keychain.delete(&head_name(id))?;
    for slot in SLOTS {
        clear_slot(keychain, id, slot)?;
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
