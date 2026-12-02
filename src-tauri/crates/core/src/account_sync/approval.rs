//! Approval: a record of a kind that changes what agents do (`agent`,
//! `team`, `workflow` and `hooks`) is laid over this machine only when the
//! user approved what it holds here.
//!
//! Every record taken in passes [`decide`], whatever way it came in. What
//! it holds is laid when it is what this machine holds already, or when
//! its digest is the one last approved here, which is the SHA-256 of the
//! kind, the record id and the item, so approving one version approves
//! nothing else. A record whose digest was declined here is left as it
//! is. Anything else waits: it is kept in the account's sync folder under
//! `pending/`, one file per record holding the newest version that waits,
//! and the caller lists it with [`Engine::waiting`] and answers with
//! [`Engine::approve`] or [`Engine::decline`], naming the digest it showed
//! the user.
//!
//! A record removed on another machine waits in the same way, as an item
//! of none. A change made on this machine needs no approval here: it is
//! stamped whole, so the record holds what this machine holds. Declining
//! keeps this machine's item and writes nothing; once the user changes
//! the thing here, this machine's item is written over the account's.

use serde_json::{json, Value};

use super::engine::{self, switched_on, Engine, Error};
use super::items::{self, Fields, Lay};
use super::kinds::{self, Kind};
use super::state::{Locked, Mirror, Setup};
use crate::account_crypto::wire::Id;

/// A record that waits for the user's approval.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub kind: &'static str,
    pub id: String,
    /// The thing's name, from what arrived or else from what is here.
    pub name: Option<String>,
    /// The device whose change is the newest of those that differ from
    /// what is here, as the record's body says.
    pub from: Option<Id>,
    /// When that change was made, in milliseconds.
    pub at: Option<u64>,
    /// What arrived, none when the thing was removed.
    pub incoming: Option<Fields>,
    /// What this machine holds, none when it holds nothing of the name.
    pub here: Option<Fields>,
    /// The fields in which the two differ.
    pub changed: Vec<String>,
    /// What approving or declining names.
    pub digest: String,
}

/// What [`decide`] came to for a record.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Gate {
    /// What is here already, with the digest of a kind that waits.
    Same(Option<String>),
    /// To be laid, none to remove the thing, with the digest of a kind
    /// that waits.
    Lay(Option<Fields>, Option<String>),
    /// Declined here before.
    Declined,
    /// To wait for approval.
    Wait(Box<Waiting>),
    /// This machine does not take it.
    NotTaken,
}

/// Decides what to do with the item `winning` of `kind`'s record `id`,
/// none for a removed thing, against what this machine holds, `here`.
pub(super) fn decide(
    kind: &'static Kind,
    id: &str,
    mirror: &Mirror,
    winning: Option<&Fields>,
    here: Option<&Fields>,
) -> Gate {
    let digest = kind.approval.then(|| items::digest(kind, id, winning));
    if items::same(kind, winning, here) {
        return Gate::Same(digest);
    }
    let Some(digest) = digest else {
        return Gate::Lay(winning.cloned(), None);
    };
    if mirror.approved.as_deref() == Some(digest.as_str()) {
        return Gate::Lay(winning.cloned(), Some(digest));
    }
    if mirror.declined.as_deref() == Some(digest.as_str()) {
        return Gate::Declined;
    }
    let changed = changed(kind, winning, here);
    let newest = winning.and_then(|_| {
        mirror
            .body
            .fields
            .iter()
            .filter(|(field, _)| changed.contains(field))
            .map(|(_, entry)| entry)
            .max_by(|a, b| a.stamp.cmp(&b.stamp))
    });
    let name = winning
        .and_then(|item| items::name_of(kind, item))
        .or_else(|| here.and_then(|item| items::name_of(kind, item)));
    Gate::Wait(Box::new(Waiting {
        kind: kind.kind,
        id: id.to_string(),
        name,
        from: newest.map(|entry| entry.device),
        at: newest.map(|entry| entry.stamp.ms),
        incoming: winning.cloned(),
        here: here.cloned(),
        changed,
        digest,
    }))
}

/// The fields this build lays in which two items differ.
fn changed(kind: &Kind, a: Option<&Fields>, b: Option<&Fields>) -> Vec<String> {
    let empty = Fields::new();
    let (a, b) = (a.unwrap_or(&empty), b.unwrap_or(&empty));
    let mut fields: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|field| items::owns(kind, field) && a.get(*field) != b.get(*field))
        .cloned()
        .collect();
    fields.sort();
    fields.dedup();
    fields
}

/// Keeps what [`decide`] came to: the digest approved, and what waits.
pub(super) fn settle(
    locked: &Locked,
    kind: &Kind,
    id: &str,
    mirror: &mut Mirror,
    gate: &Gate,
    laid: bool,
) -> Result<(), Error> {
    if !kind.approval {
        return Ok(());
    }
    match gate {
        Gate::Same(digest) => {
            mirror.approved = digest.clone();
            locked.drop_pending(kind.kind, id)?;
        }
        Gate::Lay(_, digest) => {
            if laid {
                mirror.approved = digest.clone();
            }
            locked.drop_pending(kind.kind, id)?;
        }
        Gate::Declined | Gate::NotTaken => locked.drop_pending(kind.kind, id)?,
        Gate::Wait(waiting) => locked.keep_pending(kind.kind, id, &written(waiting))?,
    }
    Ok(())
}

/// A waiting record as its file holds it.
fn written(waiting: &Waiting) -> Value {
    json!({
        "kind": waiting.kind,
        "id": waiting.id,
        "name": waiting.name,
        "from": waiting.from.map(|device| device.to_string()),
        "at": waiting.at,
        "incoming": waiting.incoming,
        "here": waiting.here,
        "digest": waiting.digest,
    })
}

/// A waiting record from its file, or none when it does not read.
fn read(value: &Value) -> Option<Waiting> {
    let kind = kinds::find(value.get("kind")?.as_str()?)?;
    let item = |key: &str| value.get(key).and_then(Value::as_object).cloned();
    let incoming = item("incoming");
    let here = item("here");
    Some(Waiting {
        kind: kind.kind,
        id: value.get("id")?.as_str()?.to_string(),
        name: value
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string),
        from: value
            .get("from")
            .and_then(Value::as_str)
            .and_then(|text| text.parse().ok()),
        at: value.get("at").and_then(Value::as_u64),
        changed: changed(kind, incoming.as_ref(), here.as_ref()),
        incoming,
        here,
        digest: value.get("digest")?.as_str()?.to_string(),
    })
}

impl Engine {
    /// The records that wait for the user's approval, in the parts whose
    /// switch is on.
    pub fn waiting(&self) -> Result<Vec<Waiting>, Error> {
        let state = self.folder().peek()?;
        Ok(self
            .folder()
            .pending()
            .iter()
            .filter_map(read)
            .filter(|waiting| {
                kinds::find(waiting.kind).is_some_and(|kind| switched_on(&state, kind.part))
            })
            .collect())
    }

    /// The record of `kind` and `id` that waits with `digest`, as kept.
    fn waiting_one(
        &self,
        locked: &Locked,
        kind: &str,
        id: &str,
        digest: &str,
    ) -> Result<&'static Kind, Error> {
        let kind = kinds::find(kind)
            .filter(|kind| kind.approval)
            .ok_or(Error::NotWaiting)?;
        if !switched_on(&locked.state, kind.part) || locked.state.setup != Setup::Done {
            return Err(Error::NotWaiting);
        }
        let waiting = self
            .folder()
            .waiting(kind.kind, id)
            .ok_or(Error::NotWaiting)?;
        if waiting.get("digest").and_then(Value::as_str) != Some(digest) {
            return Err(Error::NotWaiting);
        }
        Ok(kind)
    }

    /// Lays the record of `kind` and `id` that waits with `digest` over
    /// this machine, and keeps its digest as approved. Answers
    /// [`Error::NotWaiting`] when nothing of that digest waits, as when a
    /// newer version arrived since or this machine changed the thing.
    pub fn approve(&self, kind: &str, id: &str, digest: &str, now: u64) -> Result<(), Error> {
        let mut locked = self.folder().lock()?;
        let kind = self.waiting_one(&locked, kind, id, digest)?;
        let device = self.this_device()?;
        let ids = self.ids()?;
        let base = locked.state.clone();
        let style = self.local.style().ok();
        let plugins = self.local.plugins();
        let mut outcome: Option<(super::state::State, Option<Lay>)> = None;
        let mut superseded = false;
        let written = self
            .local
            .update(&mut |current, stored| {
                if base.settings_file && !stored {
                    return Err("the settings file is missing".into());
                }
                let here = items::Here {
                    settings: current.clone(),
                    stored,
                    style: style.clone(),
                    plugins: plugins.clone(),
                };
                let mut state = base.clone();
                engine::stamp(&mut state, &here, &ids, device, now, &|_, _| false);
                let mirror = state.mirror_mut(kind.kind, id);
                let winning = if mirror.gone {
                    None
                } else {
                    items::winning(kind, id, &mirror.body, &ids)
                };
                if items::digest(kind, id, winning.as_ref()) != digest || mirror.deleting {
                    superseded = true;
                    return Err("superseded".into());
                }
                let laid = items::lay(kind, &here, &ids, id, winning.as_ref())?;
                let change = match &laid {
                    Some(Lay::Settings(change)) => change.clone(),
                    _ => json!({}),
                };
                outcome = Some((state, laid));
                Ok(change)
            })
            .map_err(|why| {
                if superseded {
                    Error::NotWaiting
                } else {
                    Error::Settings(why)
                }
            })?;
        let Some((mut state, laid)) = outcome else {
            return Err(Error::NotWaiting);
        };
        match &laid {
            Some(Lay::Style(css)) => self.local.set_style(css).map_err(Error::Settings)?,
            Some(Lay::Plugins(turns)) => {
                for (plugin, on) in turns {
                    self.local
                        .set_plugin(plugin, *on)
                        .map_err(Error::Settings)?;
                }
            }
            _ => {}
        }
        let after = self.here_with(written, true);
        let item = items::items(kind, &after, &ids).and_then(|items| items.get(id).cloned());
        let mirror = state.mirror_mut(kind.kind, id);
        mirror.seen = item.unwrap_or_default().into_iter().collect();
        mirror.approved = Some(digest.to_string());
        mirror.declined = None;
        locked.drop_pending(kind.kind, id)?;
        locked.state = state;
        locked.save()?;
        Ok(())
    }

    /// Declines the record of `kind` and `id` that waits with `digest`:
    /// this machine keeps its own item, and that version is not asked
    /// about again.
    pub fn decline(&self, kind: &str, id: &str, digest: &str) -> Result<(), Error> {
        let mut locked = self.folder().lock()?;
        let kind = self.waiting_one(&locked, kind, id, digest)?;
        locked.state.mirror_mut(kind.kind, id).declined = Some(digest.to_string());
        locked.drop_pending(kind.kind, id)?;
        locked.save()?;
        Ok(())
    }
}
