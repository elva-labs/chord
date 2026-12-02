//! Setting the single records up with an account, and the machine's sync
//! switches.
//!
//! # The first machine and the next
//!
//! [`Engine::start`] lists the account's single records the first time the
//! engine runs for an account. An account that holds none takes this
//! machine's values, each stamped fresh. An account whose records hold
//! what this machine holds is taken as it is. Otherwise nothing is merged
//! by time, since the two sides were never the same thing: the engine
//! waits until the caller asks the user and calls [`Engine::choose`]
//! with the answer, which holds for every single kind at once.
//!
//! - [`Choice::Account`]: the account's records are taken as they are, and
//!   this machine's values are set aside in the account's folder first.
//! - [`Choice::ThisMachine`]: this machine's values are written over the
//!   account's, every field with a fresh time, so they win everywhere.
//!   Fields this build does not know are left as the account holds them.
//!
//! A field this machine syncs and the account's record does not hold is not
//! a difference: with either choice it is written from this machine.
//!
//! # Switches
//!
//! A part switched off neither sends nor applies its kinds; the feed is
//! still read past them. Switching a part on lists its kinds again and
//! merges them in by time, and what changed here meanwhile is stamped
//! fresh, so it wins.

use serde_json::{Map, Value};

use super::engine::{parts_on, stamp_every, switched_on, At, Engine, Error, Listing, Pulled};
use super::kinds::{self, Part, MAIN, SINGLES};
use super::state::Setup;

/// Which side wins when the account and this machine hold different single
/// records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// "Use the account's".
    Account,
    /// "Keep this machine's".
    ThisMachine,
}

/// Where setting the single records up stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// Records move both ways.
    Ready,
    /// The account's records of these kinds differ from this machine's, and
    /// the user is to choose with [`Engine::choose`].
    Choose(Vec<&'static str>),
}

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
        self.take_listing(&listing, now)?;
        self.finish_setup(listing.feed, now)?;
        self.flush(now, true)?;
        Ok(Started::Ready)
    }

    fn take_listing(&self, listing: &Listing, now: u64) -> Result<(), Error> {
        for (kind, (record, body)) in &listing.records {
            if let Some(single) = kinds::single(kind) {
                self.apply(single, At::Read(record.version), body, false, now)?;
            }
        }
        Ok(())
    }

    /// The single kinds whose records the account holds with a field whose
    /// value is not this machine's.
    pub fn differing(&self) -> Result<Vec<&'static str>, Error> {
        let parts = self.parts_on()?;
        let listing = self.list(&parts, &mut Vec::new())?;
        self.differ(&listing)
    }

    /// Takes the account's single records or this machine's, as the user
    /// chose, and starts syncing them. Answers [`Error::NotChoosing`] when
    /// the records are not waiting for a choice.
    pub fn choose(&self, choice: Choice, now: u64) -> Result<(), Error> {
        if self.folder().peek()?.setup != Setup::Choosing {
            return Err(Error::NotChoosing);
        }
        let parts = self.parts_on()?;
        let listing = self.list(&parts, &mut Vec::new())?;
        let settings = self.local_settings()?;
        match choice {
            Choice::Account => {
                let values = kinds::values(&settings);
                let mut aside = Map::new();
                for single in SINGLES.iter().filter(|s| parts.contains(&s.part)) {
                    let fields: Map<String, Value> = single
                        .fields
                        .iter()
                        .filter_map(|field| Some((field.to_string(), values.get(*field)?.clone())))
                        .collect();
                    aside.insert(single.kind.to_string(), Value::Object(fields));
                }
                {
                    let locked = self.folder().lock()?;
                    if locked.state.setup != Setup::Choosing {
                        return Err(Error::NotChoosing);
                    }
                    locked.set_aside(now / 1000, Value::Object(aside))?;
                }
                self.take_listing(&listing, now)?;
            }
            Choice::ThisMachine => {
                let device = self.this_device()?;
                let mut locked = self.folder().lock()?;
                if locked.state.setup != Setup::Choosing {
                    return Err(Error::NotChoosing);
                }
                for (kind, (record, body)) in &listing.records {
                    let mirror = locked.state.mirror_mut(kind, MAIN);
                    mirror.body = body.clone();
                    mirror.version = record.version;
                }
                let state = &mut locked.state;
                stamp_every(state, &settings, device, now);
                locked.save()?;
            }
        }
        self.finish_setup(listing.feed, now)?;
        self.flush(now, true)?;
        Ok(())
    }

    /// Turns a part's switch on or off. Turning it on lists its kinds again
    /// and merges them in by time.
    pub fn switch(&self, part: Part, on: bool, now: u64) -> Result<Pulled, Error> {
        let mut pulled = Pulled::default();
        let done = {
            let mut locked = self.folder().lock()?;
            let state = &mut locked.state;
            let was = switched_on(state, part);
            match part {
                Part::Look => state.switches.look = on,
                Part::AgentsAndPreferences => state.switches.agents_and_preferences = on,
            }
            locked.save()?;
            if was == on || !on {
                return Ok(pulled);
            }
            locked.state.setup == Setup::Done
        };
        if done {
            self.relist(&[part], false, now, &mut pulled)?;
            self.note_local(now)?;
        }
        Ok(pulled)
    }

    /// Whether a part's switch is on.
    pub fn switched_on(&self, part: Part) -> Result<bool, Error> {
        Ok(switched_on(&self.folder().peek()?, part))
    }

    fn parts_on(&self) -> Result<Vec<Part>, Error> {
        Ok(parts_on(&self.folder().peek()?))
    }

    /// The settings as they are, the defaults when there is no file.
    fn local_settings(&self) -> Result<crate::settings::Settings, Error> {
        let read = self.local.read();
        if read.unreadable {
            return Err(Error::Settings("the settings file cannot be read".into()));
        }
        Ok(read.settings)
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
