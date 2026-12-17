//! A token source borrowing the locked record. Every refreshed token and
//! refused session is saved before control returns to another API call.

use super::*;
use crate::account_api::{self as api, TokenSource};
use crate::account_store::Account;

pub(crate) struct Session<'a> {
    client: Client,
    state: Mutex<State<'a>>,
    save: &'a (dyn Fn(&Account) -> Result<(), account_store::Error> + Sync),
}

struct State<'a> {
    record: &'a mut Account,
    /// Kept for sign-out's revocation even after the session is dropped.
    refresh: Option<Zeroizing<String>>,
}

impl<'a> Session<'a> {
    pub fn new(
        client: Client,
        record: &'a mut Account,
        save: &'a (dyn Fn(&Account) -> Result<(), account_store::Error> + Sync),
    ) -> Self {
        let refresh = record
            .tokens()
            .map(|t| copy(t.refresh()))
            .filter(|refresh| !refresh.is_empty());
        Self {
            client,
            state: Mutex::new(State { record, refresh }),
            save,
        }
    }

    pub fn refresh_token(&self) -> Option<Zeroizing<String>> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .refresh
            .clone()
    }

    /// Borrows the record without releasing the store lock. This callback
    /// must not call the API: its token source needs the same record.
    pub fn with_record<T>(
        &self,
        action: impl FnOnce(&mut Account, &dyn Fn(&Account) -> Result<(), account_store::Error>) -> T,
    ) -> T {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        action(state.record, self.save)
    }

    fn token(&self, stale: Option<&str>) -> Result<Zeroizing<String>, Error> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match state.record.tokens() {
            None if !self.client.is_phone() => return Err(Error::NotSignedIn),
            Some(tokens) if self.client.usable(tokens, stale) => return Ok(copy(tokens.access())),
            _ => {}
        }
        let endpoints = self.client.endpoints()?;
        let outcome = self
            .client
            .refresh_record(state.record, &endpoints, stale)?;
        match outcome {
            Change::Save(answer) => {
                if let Some(tokens) = state.record.tokens() {
                    state.refresh = Some(copy(tokens.refresh())).filter(|r| !r.is_empty());
                }
                if let Err(error) = (self.save)(state.record) {
                    if matches!(answer, Refreshed::Token(_)) {
                        let folder = self.client.store.folder();
                        refreshes::note(folder, None, refreshes::Outcome::SaveFailed);
                    }
                    return Err(error.into());
                }
                answer.into_result()
            }
            Change::Leave(answer) => answer.into_result(),
        }
    }
}

impl TokenSource for Session<'_> {
    fn access_token(&self) -> Result<Zeroizing<String>, Error> {
        self.token(None)
    }

    fn renew_access_token(&self, stale: &str) -> Result<Zeroizing<String>, Error> {
        self.token(Some(stale))
    }

    fn refused_session(&self, token: &str, refusal: &api::Error) -> Result<bool, Error> {
        self.with_record(|record, save| {
            if record.tokens().is_none_or(|t| t.access() != token) {
                return Ok(false);
            }
            self.client.drop_session_of(record);
            save(record)?;
            self.client.dropped(Some(refusal));
            Ok(true)
        })
    }
}

/// Tokens for an unlocked listing, constrained to its snapshot's account
/// and device. A new sign-in must not send another account's listing to
/// keys retained from the snapshot.
pub(super) struct Snapshot {
    client: Client,
    account: Id,
    device: Id,
}

impl Snapshot {
    pub fn new(client: Client, account: Id, device: Id) -> Self {
        Self {
            client,
            account,
            device,
        }
    }

    fn checked(&self, token: Zeroizing<String>) -> Result<Zeroizing<String>, Error> {
        if oauth::device_of(&token, &self.account).ok() != Some(self.device) {
            return Err(Error::SessionChanged);
        }
        Ok(token)
    }
}

impl TokenSource for Snapshot {
    fn access_token(&self) -> Result<Zeroizing<String>, Error> {
        self.checked(self.client.access_token()?)
    }
    fn renew_access_token(&self, stale: &str) -> Result<Zeroizing<String>, Error> {
        self.checked(self.client.renew_access_token(stale)?)
    }
    fn refused_session(&self, token: &str, refusal: &api::Error) -> Result<bool, Error> {
        self.client.refused_session(token, refusal)
    }
}

#[cfg(test)]
mod removed_tests;
#[cfg(test)]
mod signout_tests;
