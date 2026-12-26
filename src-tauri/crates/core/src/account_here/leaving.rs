//! Signing every machine out, and deleting the account.
//!
//! Both stop the sync before they ask, and both can lose their answer:
//! the account may have done what was asked with the reply never arriving.
//! Neither is asked again blindly. The account is read instead, with the
//! token the machine holds, and what it answers settles it: after a sign
//! out everywhere the token is refused as `signed_out`, and after a
//! deletion the account is gone. When the read gets no answer either, the
//! outcome is not known, nothing is changed here, and the sync goes on;
//! asking again is safe, as each request may be made twice.
//!
//! Only `signed_out` says every machine was signed out. `device_revoked`
//! says this machine was removed by another, and a refused refresh is
//! given for a removed machine as well, so neither says it went through.
//! The access token is renewed before asking, so that the read after a
//! lost answer reaches the account with a token it can judge.
//!
//! Signed out everywhere, this machine drops its tokens and device keys,
//! as a machine told so by the account does, and keeps the account key,
//! so signing in again needs no approval. Deleted, it is signed out as
//! the user's own sign-out does, deleting the account key and every
//! account record from the keychain: they open nothing any more. The
//! settings, sessions and notes on the machine stay as they are.
//!
//! Deleting needs a sign-in made in the last ten minutes, by the GitHub
//! account whose login the user typed. It is made here, through GitHub
//! again, for this machine's account only and keeping its device id. One
//! that ends well is kept for [`FRESH_FOR_MS`], so asking again after a
//! lost answer does not go through the browser again.

use serde::Serialize;

use super::{stop_apart, AccountHere, Inner, Slot, Wiring};
use crate::account_api::{self, Api};
use crate::account_crypto::wire::Id;
use crate::account_removals::{self, Signer};
use crate::account_signin::{self as signin, Cancel, SignInOptions, UnkeptKey};
use crate::account_sync as sync;

/// How long a sign-in made to delete the account is used for, in
/// milliseconds: under the API's ten minutes, with room for the call.
pub const FRESH_FOR_MS: u64 = 9 * 60 * 1_000;

/// How signing every machine out went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum Everywhere {
    /// Every machine is signed out, this one too. `cleared` says this
    /// machine's sign-in was removed from its keychain.
    SignedOut { cleared: bool },
    /// This machine was removed from the account by another, so it could
    /// not sign the others out. It is signed out, and must sign in again
    /// first.
    Removed,
    /// No answer came, and the account could not be read to tell whether
    /// it went through. Nothing changed here.
    Unknown,
}

/// How deleting the account went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum Deleted {
    /// The account is deleted, and this machine is signed out of it.
    /// `cleared` says the account's key and records were removed from
    /// this machine's keychain.
    Deleted { cleared: bool },
    /// The sign-in in the browser was cancelled. Nothing was deleted.
    Cancelled,
    /// The sign-in was by another GitHub account than the one typed, or
    /// for another Chord account. Nothing was deleted. `login` is the one
    /// that signed in, when the sign-in said.
    OtherLogin { login: Option<String> },
    /// No answer came, and the account could not be read to tell whether
    /// it was deleted. This machine is as it was.
    Unknown,
}

/// A sign-in made to delete the account.
#[derive(Debug, Clone)]
pub(super) struct Fresh {
    account: Id,
    login: String,
    /// When the user signed in at the issuer, in milliseconds.
    at: u64,
}

/// What the account's answer, or the read after it, says of a request.
enum Settled {
    Done,
    NotDone(account_api::Error),
    Unknown,
}

/// Whether `error` is no answer at all, which says nothing of whether the
/// request went through.
fn no_answer(error: &account_api::Error) -> bool {
    matches!(
        error,
        account_api::Error::Unreachable(_)
            | account_api::Error::Server(_)
            | account_api::Error::Status(_)
            | account_api::Error::Invalid(_)
            | account_api::Error::RateLimited { .. }
    )
}

/// Whether the account refusing this machine with `error` means every
/// machine was signed out.
fn signed_out_everywhere(error: &account_api::Error) -> bool {
    *error == account_api::Error::SignedOutEverywhere
}

/// Whether `error` leaves a sign out everywhere unsettled: a refused
/// refresh is given for a machine signed out everywhere and for a removed
/// one alike.
fn unsettled_everywhere(error: &account_api::Error) -> bool {
    no_answer(error) || *error == account_api::Error::SignedOut
}

/// Whether the account refusing this machine with `error` means it no
/// longer exists. The issuer refuses every refresh of a deleted account.
fn account_gone(error: &account_api::Error) -> bool {
    matches!(
        error,
        account_api::Error::Unauthorized | account_api::Error::SignedOut
    )
}

/// Settles what `asked` came to: done when it or the account read after
/// it says `done`, not known when both leave it `unsettled`, and not done
/// on any other refusal or a read that works.
fn settle(
    api: &Api,
    asked: Result<(), account_api::Error>,
    done: fn(&account_api::Error) -> bool,
    unsettled: fn(&account_api::Error) -> bool,
) -> Settled {
    let error = match asked {
        Ok(()) => return Settled::Done,
        Err(error) => error,
    };
    if done(&error) {
        return Settled::Done;
    }
    if !unsettled(&error) {
        return Settled::NotDone(error);
    }
    match api.account() {
        Ok(_) => Settled::NotDone(error),
        Err(read) if done(&read) => Settled::Done,
        Err(read) if unsettled(&read) => Settled::Unknown,
        Err(read) => Settled::NotDone(read),
    }
}

impl AccountHere {
    /// Signs every machine on the account out, this one too. This machine
    /// keeps its account key and everything local.
    pub fn sign_out_everywhere(&self) -> Result<Everywhere, String> {
        self.inner.ask_keychain_again();
        self.inner.sign_out_everywhere()
    }

    /// Deletes the account, once a sign-in through GitHub again shows the
    /// user is `login`. `open` opens the sign-in page in the browser.
    pub fn delete_account(&self, login: &str, open: impl FnOnce(&str)) -> Result<Deleted, String> {
        self.inner.ask_keychain_again();
        self.inner.delete_account(login, open)
    }
}

impl Inner {
    /// Stops the runner and waits for it. The caller holds the life lock.
    fn stop_runner(&self) {
        let runner = {
            let mut slot = self.slot();
            slot.set_engine(None);
            slot.runner.take()
        };
        if let Some(runner) = runner {
            let _ = stop_apart(runner).join();
        }
    }

    fn sign_out_everywhere(&self) -> Result<Everywhere, String> {
        let wiring = self.wiring()?.clone();
        let _life = self.life();
        let account = self.account()?;
        let api = wiring.api()?;
        let moves = self.settle_moves();
        self.delete_before_sign_out();
        self.stop_runner();
        drop(moves);
        let settled = match wiring.client.access_token() {
            Ok(_) => settle(
                &api,
                self.ask_everywhere(&wiring, &api),
                signed_out_everywhere,
                unsettled_everywhere,
            ),
            Err(error) => Settled::NotDone(error.into()),
        };
        let answer = match settled {
            Settled::Done => {
                let dropped = wiring.store.update(&account, |record| {
                    record.drop_session();
                    Ok::<_, crate::account_store::Error>(())
                });
                {
                    let mut slot = self.slot();
                    slot.ended = Some(sync::Error::Api(account_api::Error::SignedOutEverywhere));
                    slot.everywhere_here = true;
                    slot.fresh = None;
                }
                let _ = self.read();
                Ok(Everywhere::SignedOut {
                    cleared: dropped.is_ok(),
                })
            }
            Settled::NotDone(account_api::Error::DeviceRemoved) => {
                self.slot().ended = Some(sync::Error::Api(account_api::Error::DeviceRemoved));
                let _ = self.read();
                Ok(Everywhere::Removed)
            }
            Settled::NotDone(error) => {
                let _ = self.resume_held();
                Err(error.to_string())
            }
            Settled::Unknown => {
                self.resume_held()?;
                Ok(Everywhere::Unknown)
            }
        };
        self.poke();
        answer
    }

    /// Asks the account to sign every machine out, with a removal of each
    /// signed by this one when it holds the keys it is registered with.
    fn ask_everywhere(&self, wiring: &Wiring, api: &Api) -> Result<(), account_api::Error> {
        let this = wiring.client.device()?;
        let record = wiring
            .store
            .load()?
            .ok_or(account_api::Error::NotSignedIn)?;
        let signer = Signer::of(&record, &this, wiring.store.folder());
        let ledger = (&wiring.store, *record.id());
        account_removals::sign_out_everywhere(api, signer.as_ref(), &ledger)
    }

    fn delete_account(&self, login: &str, open: impl FnOnce(&str)) -> Result<Deleted, String> {
        let login = login.trim();
        if login.is_empty() {
            return Err("type your GitHub login to delete the account".into());
        }
        let account = self.account()?;
        let fresh = self.slot().fresh.clone().filter(|fresh| {
            fresh.account == account
                && fresh.login.eq_ignore_ascii_case(login)
                && self.time.now().saturating_sub(fresh.at) < FRESH_FOR_MS
        });
        if fresh.is_none() {
            if let Some(refused) = self.sign_in_to_delete(account, login, open)? {
                return Ok(refused);
            }
        }
        self.delete_now()
    }

    /// Signs in through GitHub again for this machine's account, keeping
    /// its device id, and keeps the sign-in when its login is `login`.
    /// Answers why nothing is to be deleted, or none to go on.
    fn sign_in_to_delete(
        &self,
        account: Id,
        login: &str,
        open: impl FnOnce(&str),
    ) -> Result<Option<Deleted>, String> {
        let wiring = self.wiring()?.clone();
        let held = wiring.store.load().map_err(|error| error.to_string())?;
        let device_before = held.as_ref().and_then(|record| record.device().copied());
        let cancel = Cancel::new();
        {
            let mut slot = self.slot();
            if slot.signing_in.is_some() {
                return Err("a sign-in is under way".into());
            }
            slot.signing_in = Some(cancel.clone());
        }
        self.poke();
        // The hint keeps the device id only while it has not expired, so
        // the token is renewed first. Without one the issuer gives a new
        // device id, which the machine registers again.
        let options = SignInOptions {
            max_age: Some(0),
            device_token: held
                .as_ref()
                .and_then(|record| record.tokens())
                .and_then(|_| wiring.client.access_token().ok()),
            only_account: Some(account),
        };
        let signed = wiring.client.sign_in(&options, &cancel, open);
        self.slot().signing_in = None;
        self.poke();
        let signed = match signed {
            Ok(signed) => signed,
            Err(signin::Error::Cancelled) => return Ok(Some(Deleted::Cancelled)),
            Err(signin::Error::OtherAccount) => {
                return Ok(Some(Deleted::OtherLogin { login: None }))
            }
            Err(error) => return Err(error.to_string()),
        };
        // The sign-in is kept whoever made it, as any sign-in to this
        // account is: it replaced the tokens the machine held.
        let signed_login = signed.profile.login.clone();
        let signed_at = signed.auth_time;
        if signed.device != device_before.unwrap_or(signed.device) {
            // The issuer did not keep the device id, so the machine
            // registers again under the new one before anything is asked.
            self.signed_in()?;
        } else {
            self.read()?;
        }
        if !signed_login
            .as_deref()
            .is_some_and(|signed| signed.eq_ignore_ascii_case(login))
        {
            return Ok(Some(Deleted::OtherLogin {
                login: signed_login,
            }));
        }
        // Timed from the issuer's own time of the sign-in, which is what
        // the account's ten minutes are measured from.
        self.slot().fresh = Some(Fresh {
            account,
            login: login.to_string(),
            at: signed_at.map_or_else(|| self.time.now(), |at| at.saturating_mul(1_000)),
        });
        Ok(None)
    }

    /// Deletes the account with the sign-in the machine holds, and signs
    /// this machine out once it is gone.
    pub(super) fn delete_now(&self) -> Result<Deleted, String> {
        let wiring = self.wiring()?.clone();
        let _life = self.life();
        let api = wiring.api()?;
        let account = self.account()?;
        let moves = self.settle_moves();
        self.stop_runner();
        drop(moves);
        let settled = settle(&api, api.delete_account(), account_gone, no_answer);
        let answer = match settled {
            Settled::Done => {
                self.release_moves_of(&account);
                let signed_out = wiring.client.sign_out(UnkeptKey::Delete);
                let mut slot = self.slot();
                let watching = slot.watching;
                let emitted = slot.emitted.take();
                let generation = slot.generation + 1;
                *slot = Slot {
                    loaded: true,
                    generation,
                    watching,
                    emitted,
                    ..Slot::default()
                };
                drop(slot);
                Ok(Deleted::Deleted {
                    cleared: signed_out.is_ok(),
                })
            }
            Settled::NotDone(error) => {
                if error == account_api::Error::SignInRequired {
                    self.slot().fresh = None;
                }
                let _ = self.resume_held();
                Err(error.to_string())
            }
            Settled::Unknown => {
                self.resume_held()?;
                Ok(Deleted::Unknown)
            }
        };
        self.poke();
        answer
    }

    /// Keeps a sign-in made to delete the account, as made now.
    #[cfg(test)]
    pub(super) fn fresh_for_test(&self, login: &str) {
        let account = self.account().unwrap();
        self.slot().fresh = Some(Fresh {
            account,
            login: login.to_string(),
            at: self.time.now(),
        });
    }
}
