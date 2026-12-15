//! Showing the account key once, after this machine made it.
//!
//! The record is marked when the keys made here are taken as the account's,
//! in the same save. While the mark is set, [`key_to_show`] hands out the
//! key in its written form, as often as it is asked, so that a window closed
//! or a crash before the user saw it does not lose the showing. The mark
//! has no time limit. When the user says they have kept the key,
//! [`key_kept`] clears the mark, and from then on nothing here hands the key
//! out. A record without the mark, such as one from before it existed,
//! reads as shown.
//!
//! [`key_text`] hands out the key whether or not it was shown, for showing
//! it again in Settings.
//!
//! Nothing here asks who is at the machine. The caller, the window's account
//! key view, asks the operating system for the user's password or Touch ID
//! before every call to [`key_to_show`], the first showing included, and
//! hides the key again after a minute.

use zeroize::Zeroizing;

use super::Error;
use crate::account_crypto::wire::Id;
use crate::account_store::{self as store, Account, AccountStore, Change};

/// Marks the account key as waiting to be shown.
pub(super) fn mark_unshown(record: &mut Account) {
    record.set_key_unshown(true);
}

/// The account key as the user writes it down, `CHORD-` and seven groups,
/// while it waits to be shown; `None` once the user has kept it, or when
/// this machine holds no key for the account.
///
/// The caller asks the operating system for the user's password or Touch
/// ID before every call, the first included, and hides the key it shows
/// again after a minute.
pub fn key_to_show(store: &AccountStore, account: &Id) -> Result<Option<Zeroizing<String>>, Error> {
    let record = store
        .account(account)?
        .ok_or(store::Error::UnknownAccount)?;
    Ok(match record.key() {
        Some(key) if record.key_unshown() => Some(key.to_text()),
        _ => None,
    })
}

/// The account key this machine holds, in its written form, whether or
/// not it has been shown; `None` when this machine holds no key for the
/// account. The caller asks the operating system for the user's password
/// or Touch ID first, and hides the key again after a minute.
pub fn key_text(store: &AccountStore, account: &Id) -> Result<Option<Zeroizing<String>>, Error> {
    let record = store
        .account(account)?
        .ok_or(store::Error::UnknownAccount)?;
    Ok(record.key().map(|key| key.to_text()))
}

/// The user has kept the account key: it is not handed out again.
pub fn key_kept(store: &AccountStore, account: &Id) -> Result<(), Error> {
    store.update_waiting(account, |record| {
        if !record.key_unshown() {
            return Ok(Change::Leave(()));
        }
        record.set_key_unshown(false);
        Ok::<_, Error>(Change::Save(()))
    })?;
    Ok(())
}
