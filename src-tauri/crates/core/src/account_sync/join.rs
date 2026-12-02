//! Setting the single records up with an account.
//!
//! # The first machine and the next
//!
//! [`Engine::start`] lists the account's single records the first time the
//! engine runs for an account. An account that holds none takes this
//! machine's values, each stamped fresh. An account whose records hold
//! what this machine holds is taken as it is. Otherwise nothing is merged
//! by time, since the two sides were never the same thing: the engine
//! waits until the user has chosen which side wins, for every single kind
//! at once.
//!
//! A field this machine syncs and the account's record does not hold is not
//! a difference: it is written from this machine.

use super::engine::{switched_on, Engine, Error, Listing};
use super::kinds::{self, Part};
use super::state::Setup;

/// Where setting the single records up stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// Records move both ways.
    Ready,
    /// The account's records of these kinds differ from this machine's, and
    /// the user is to choose with [`Engine::choose`].
    Choose(Vec<&'static str>),
}

const PARTS: [Part; 2] = [Part::Look, Part::AgentsAndPreferences];

impl Engine {
    /// Sets the single records up with the account when that has not been
    /// done: see the module's doc.
    pub fn start(&self, now: u64) -> Result<Started, Error> {
        if self.folder().peek()?.setup == Setup::Done {
            return Ok(Started::Ready);
        }
        let parts = self.parts_on()?;
        let mut skipped = Vec::new();
        let listing = self.list(&parts, &mut skipped)?;
        let differing = self.differ(&listing)?;
        if !differing.is_empty() {
            let mut locked = self.folder().lock()?;
            locked.state.setup = Setup::Choosing;
            locked.save()?;
            return Ok(Started::Choose(differing));
        }
        for (kind, (record, body)) in &listing.records {
            if let Some(single) = kinds::single(kind) {
                self.apply(single, record.version, body, false, now)?;
            }
        }
        self.finish_setup(listing.feed, now)?;
        self.flush(now, true)?;
        Ok(Started::Ready)
    }

    /// The single kinds whose records the account holds with a field whose
    /// value is not this machine's.
    pub fn differing(&self) -> Result<Vec<&'static str>, Error> {
        let parts = self.parts_on()?;
        let listing = self.list(&parts, &mut Vec::new())?;
        self.differ(&listing)
    }

    fn parts_on(&self) -> Result<Vec<Part>, Error> {
        let state = self.folder().peek()?;
        Ok(PARTS
            .into_iter()
            .filter(|part| switched_on(&state, *part))
            .collect())
    }

    fn local_settings(&self) -> Result<crate::settings::Settings, Error> {
        self.local
            .read()
            .ok_or_else(|| Error::Settings("the settings file cannot be read".into()))
    }

    fn differ(&self, listing: &Listing) -> Result<Vec<&'static str>, Error> {
        let values = kinds::values(&self.local_settings()?);
        Ok(listing
            .records
            .iter()
            .filter(|(kind, (_, body))| {
                kinds::single(kind).is_some_and(|single| {
                    single.fields.iter().any(|field| {
                        body.fields.get(*field).is_some_and(|entry| {
                            let theirs = if entry.value.is_null() {
                                kinds::removed_value(field)
                            } else {
                                entry.value.clone()
                            };
                            values.get(*field) != Some(&theirs)
                        })
                    })
                })
            })
            .map(|(kind, _)| *kind)
            .collect())
    }

    /// Marks the records set up from a listing that began at `feed`, and
    /// stamps what this machine holds that the account does not.
    fn finish_setup(&self, feed: u64, now: u64) -> Result<(), Error> {
        {
            let mut locked = self.folder().lock()?;
            locked.state.setup = Setup::Done;
            locked.state.feed = feed;
            locked.save()?;
        }
        self.note_local(now)?;
        Ok(())
    }
}
