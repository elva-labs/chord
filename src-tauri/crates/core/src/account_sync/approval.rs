//! Approval: a record of a kind that changes what agents do (`agent`,
//! `team`, `workflow`, `hooks` and `plugins`) is laid over this machine
//! only when the user approved what it holds here.
//!
//! For `plugins`, only turning on a plugin installed here waits: what is
//! pinned is the set of plugins the record turns on here, each with what
//! the record holds for it. Turning one off is laid at once, also while
//! the rest waits or was declined.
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
//! of none pinned to the version that deleted it. A change made on this
//! machine needs no approval here: it is stamped whole, so the record
//! holds what this machine holds, and it stands approved in place of
//! anything approved or declined before, which answers nothing after it.
//! What waited for the record before the change no longer waits. Declining
//! keeps this machine's item and writes nothing; once the user changes
//! the thing here, this machine's item is written over the account's.
//!
//! An answer can be taken back with [`Engine::reopen`] while nothing has
//! moved since: the record is at the version answered, nothing newer
//! waits for it, the answer still stands, and after an approval this
//! machine still holds what was laid.
//! The change then waits again under the same digest, and after an
//! approval this machine holds what it held before.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::engine::{self, switched_on, Engine, Error};
use super::items::{self, Fields, Lay};
use super::kinds::{self, Kind, Shape};
use super::state::{Locked, Mirror, Setup, State};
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

/// A change that waited and was answered here, as [`Engine::approve`] and
/// [`Engine::decline`] answer it, which [`Engine::reopen`] puts back to
/// waiting.
#[derive(Debug, Clone, PartialEq)]
pub struct Answered {
    kind: &'static str,
    id: String,
    digest: String,
    /// The record's version when it was answered.
    version: u64,
    /// What waited, as its file held it.
    waiting: Value,
    /// The record's `seen`, `approved` and `declined` before the answer.
    seen: BTreeMap<String, Value>,
    approved: Option<String>,
    declined: Option<String>,
    default_gone: Option<String>,
    /// For an approval, the thing as this machine held it before it was
    /// laid, and as laid.
    laid: Option<(Option<Fields>, Option<Fields>)>,
}

impl Answered {
    pub fn kind(&self) -> &str {
        self.kind
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Whether the change was approved rather than declined.
    pub fn approved(&self) -> bool {
        self.laid.is_some()
    }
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
    let digest = kind
        .approval
        .then(|| gate_digest(kind, id, mirror.version, winning, here));
    if items::same(kind, winning, here) {
        return Gate::Same(digest);
    }
    let Some(digest) = digest else {
        return Gate::Lay(winning.cloned(), None);
    };
    let plugins = kind.shape == Shape::Plugins;
    let on = turned_on(winning, here);
    if plugins && on.is_empty() {
        return Gate::Lay(winning.cloned(), Some(digest));
    }
    if mirror.approved.as_deref() == Some(digest.as_str()) {
        return Gate::Lay(winning.cloned(), Some(digest));
    }
    if mirror.declined.as_deref() == Some(digest.as_str()) {
        return Gate::Declined;
    }
    let changed = if plugins {
        on.keys().cloned().collect()
    } else {
        changed(kind, winning, here)
    };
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
        incoming: if plugins { Some(on) } else { winning.cloned() },
        here: here.cloned(),
        changed,
        digest,
    }))
}

/// For the plugins record, the plugins installed here, `here`, that
/// `winning` turns on, each with what the record holds for it.
pub(super) fn turned_on(winning: Option<&Fields>, here: Option<&Fields>) -> Fields {
    let (Some(winning), Some(here)) = (winning, here) else {
        return Fields::new();
    };
    here.iter()
        .filter_map(|(plugin, value)| {
            let was = value.get("on")?.as_bool()?;
            let theirs = winning.get(plugin)?;
            let on = theirs.get("on")?.as_bool()?;
            (on && !was).then(|| (plugin.clone(), theirs.clone()))
        })
        .collect()
}

/// What an approval of record `id` of `kind` is pinned to, with the record
/// at `version` holding `winning` and this machine `here`.
pub(super) fn gate_digest(
    kind: &Kind,
    id: &str,
    version: u64,
    winning: Option<&Fields>,
    here: Option<&Fields>,
) -> String {
    if kind.shape == Shape::Plugins {
        let on = turned_on(winning, here);
        return items::digest(kind, id, Some(&on), 0);
    }
    items::digest(kind, id, winning, version)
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

/// Whether what waits for record `id` of `kind` with `digest` still does:
/// the record as merged here still holds it, and no change made here since
/// stands over it.
fn still_waits(
    state: &State,
    ids: &items::Ids,
    here: &items::Here,
    kind: &Kind,
    id: &str,
    digest: &str,
) -> bool {
    let Some(mirror) = state.mirror(kind.kind, id) else {
        return false;
    };
    if mirror.deleting || (mirror.gone && !mirror.pending.is_empty()) {
        return false;
    }
    let winning = if mirror.gone {
        None
    } else {
        match items::winning_here(kind, id, &mirror.body, ids, here) {
            Some(item) => Some(item),
            None => return false,
        }
    };
    let items = items::items(kind, here, ids);
    let here = items::item_of(&items, id);
    gate_digest(kind, id, mirror.version, winning.as_ref(), here) == digest
}

/// Drops what waits for a record that no longer holds it, as after a
/// change made here.
pub(super) fn prune(locked: &Locked, ids: &items::Ids, here: &items::Here) -> Result<(), Error> {
    for value in locked.pending() {
        let Some(waiting) = read(&value) else {
            continue;
        };
        let Some(kind) = kinds::find(waiting.kind) else {
            continue;
        };
        if !still_waits(&locked.state, ids, here, kind, &waiting.id, &waiting.digest) {
            locked.drop_pending(kind.kind, &waiting.id)?;
        }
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
        changed: if kind.shape == Shape::Plugins {
            incoming.iter().flat_map(|on| on.keys().cloned()).collect()
        } else {
            changed(kind, incoming.as_ref(), here.as_ref())
        },
        incoming,
        here,
        digest: value.get("digest")?.as_str()?.to_string(),
    })
}

impl Engine {
    /// The records that wait for the user's approval, in the parts whose
    /// switch is on, in the order their changes were made, those of no
    /// known time last. Changes made at the same time go by kind, then
    /// name, then record id, since record ids are drawn from the account's
    /// key and say nothing of order.
    pub fn waiting(&self) -> Result<Vec<Waiting>, Error> {
        let state = self.folder().peek()?;
        let ids = self.ids()?;
        let here = self.here().ok();
        let mut waiting: Vec<Waiting> = self
            .folder()
            .pending()
            .iter()
            .filter_map(read)
            .filter(|waiting| {
                kinds::find(waiting.kind).is_some_and(|kind| {
                    switched_on(&state, kind.part)
                        && here.as_ref().is_none_or(|here| {
                            still_waits(&state, &ids, here, kind, &waiting.id, &waiting.digest)
                        })
                })
            })
            .collect();
        waiting.sort_by(|one, other| {
            let order = |waiting: &Waiting| {
                (
                    waiting.at.is_none(),
                    waiting.at,
                    waiting.kind,
                    waiting.name.clone(),
                    waiting.id.clone(),
                )
            };
            order(one).cmp(&order(other))
        });
        Ok(waiting)
    }

    /// The record of `kind` and `id` that waits with `digest`, and its
    /// file as kept.
    fn waiting_one(
        &self,
        locked: &Locked,
        kind: &str,
        id: &str,
        digest: &str,
    ) -> Result<(&'static Kind, Value), Error> {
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
        Ok((kind, waiting))
    }

    /// What answering the record `id` of `kind` that waits as `waiting`
    /// takes the place of, in `state` as it was before the answer.
    fn answered(
        state: &State,
        kind: &'static Kind,
        id: &str,
        digest: &str,
        waiting: Value,
    ) -> Answered {
        let mirror = state.mirror(kind.kind, id).cloned().unwrap_or_default();
        Answered {
            kind: kind.kind,
            id: id.to_string(),
            digest: digest.to_string(),
            version: mirror.version,
            waiting,
            seen: mirror.seen,
            approved: mirror.approved,
            declined: mirror.declined,
            default_gone: state.default_gone.clone(),
            laid: None,
        }
    }

    /// Lays the record of `kind` and `id` that waits with `digest` over
    /// this machine, and keeps its digest as approved. Answers
    /// [`Error::NotWaiting`] when nothing of that digest waits, as when a
    /// newer version arrived since or this machine changed the thing.
    /// Answers what [`reopen`](Self::reopen) takes back.
    pub fn approve(&self, kind: &str, id: &str, digest: &str, now: u64) -> Result<Answered, Error> {
        let mut locked = self.folder().lock()?;
        let (kind, waiting) = self.waiting_one(&locked, kind, id, digest)?;
        let mut answered = Self::answered(&locked.state, kind, id, digest, waiting);
        let device = self.this_device()?;
        let ids = self.ids()?;
        let base = locked.state.clone();
        let style = self.local.style().ok();
        let plugins = self.local.plugins();
        let harnesses = self.local.harnesses();
        let mut outcome: Option<(super::state::State, Option<Lay>, Option<Fields>)> = None;
        let mut superseded = false;
        let written = self
            .local
            .update(&mut |current, stored| {
                if base.settings_file && !stored {
                    return Err("the settings file is missing".into());
                }
                let here = items::Here {
                    registry: (*self.local.registry()).clone(),
                    settings: current.clone(),
                    stored,
                    style: style.clone(),
                    plugins: plugins.clone(),
                    harnesses: harnesses.clone(),
                };
                let mut state = base.clone();
                engine::stamp(&mut state, &here, &ids, device, now, &|_, _| false);
                let mirror = state.mirror_mut(kind.kind, id);
                let winning = if mirror.gone {
                    None
                } else {
                    items::winning_here(kind, id, &mirror.body, &ids, &here)
                };
                let items_here = items::items(kind, &here, &ids);
                let item_here = items::item_of(&items_here, id);
                let current = gate_digest(kind, id, mirror.version, winning.as_ref(), item_here);
                if current != digest || mirror.deleting {
                    superseded = true;
                    return Err("superseded".into());
                }
                let mut laid = items::lay(kind, &here, &ids, id, winning.as_ref())?;
                if let (Some(Lay::Settings(change)), true) =
                    (&mut laid, kind.shape == kinds::Shape::Workflow)
                {
                    let gone = &mut state.default_gone;
                    items::follow_default(&here.settings, &ids, id, winning.as_ref(), change, gone);
                }
                let change = match &laid {
                    Some(Lay::Settings(change)) => change.clone(),
                    _ => json!({}),
                };
                outcome = Some((state, laid, item_here.cloned()));
                Ok(change)
            })
            .map_err(|why| {
                if superseded {
                    Error::NotWaiting
                } else {
                    Error::Settings(why)
                }
            })?;
        let Some((mut state, laid, before)) = outcome else {
            return Err(Error::NotWaiting);
        };
        if let Some(other) = &laid {
            if !self.lay_other(other, style.as_deref(), plugins.as_deref()) {
                return Err(Error::NotWaiting);
            }
        }
        let after = self.here_with(written, true);
        let item = items::items(kind, &after, &ids).and_then(|items| items.get(id).cloned());
        answered.laid = Some((before, item.clone()));
        let mirror = state.mirror_mut(kind.kind, id);
        mirror.seen = item.unwrap_or_default().into_iter().collect();
        mirror.approved = Some(digest.to_string());
        mirror.declined = None;
        locked.drop_pending(kind.kind, id)?;
        locked.state = state.into();
        locked.save()?;
        Ok(answered)
    }

    /// Declines the record of `kind` and `id` that waits with `digest`:
    /// this machine keeps its own item, and that version is not asked
    /// about again. Answers what [`reopen`](Self::reopen) takes back.
    pub fn decline(&self, kind: &str, id: &str, digest: &str) -> Result<Answered, Error> {
        let mut locked = self.folder().lock()?;
        let (kind, waiting) = self.waiting_one(&locked, kind, id, digest)?;
        let answered = Self::answered(&locked.state, kind, id, digest, waiting);
        locked.state.mirror_mut(kind.kind, id).declined = Some(digest.to_string());
        locked.drop_pending(kind.kind, id)?;
        locked.save()?;
        Ok(answered)
    }

    /// Puts a change answered with [`approve`](Self::approve) or
    /// [`decline`](Self::decline) back to waiting under the same digest,
    /// and after an approval lays back what this machine held before.
    /// Answers [`Error::NotAnswered`] when anything moved since: a newer
    /// version arrived, the answer was replaced, or this machine changed
    /// the thing.
    pub fn reopen(&self, answered: &Answered, now: u64) -> Result<(), Error> {
        let mut locked = self.folder().lock()?;
        let kind = kinds::find(answered.kind)
            .filter(|kind| kind.approval)
            .ok_or(Error::NotAnswered)?;
        let id = answered.id.as_str();
        if !switched_on(&locked.state, kind.part) || locked.state.setup != Setup::Done {
            return Err(Error::NotAnswered);
        }
        let stands = locked.state.mirror(kind.kind, id).is_some_and(|mirror| {
            let answer = if answered.approved() {
                &mirror.approved
            } else {
                &mirror.declined
            };
            mirror.version == answered.version
                && !mirror.deleting
                && answer.as_deref() == Some(answered.digest.as_str())
        });
        if !stands || self.folder().waiting(kind.kind, id).is_some() {
            return Err(Error::NotAnswered);
        }
        let mut state = locked.state.clone();
        if let Some((before, laid_then)) = &answered.laid {
            let device = self.this_device()?;
            let ids = self.ids()?;
            let base = locked.state.clone();
            let style = self.local.style().ok();
            let plugins = self.local.plugins();
            let harnesses = self.local.harnesses();
            let mut outcome: Option<(State, Option<Lay>)> = None;
            let mut moved = false;
            self.local
                .update(&mut |current, stored| {
                    if base.settings_file && !stored {
                        return Err("the settings file is missing".into());
                    }
                    let here = items::Here {
                        registry: (*self.local.registry()).clone(),
                        settings: current.clone(),
                        stored,
                        style: style.clone(),
                        plugins: plugins.clone(),
                        harnesses: harnesses.clone(),
                    };
                    let items_here = items::items(kind, &here, &ids);
                    if items::item_of(&items_here, id) != laid_then.as_ref() {
                        moved = true;
                        return Err("changed here".into());
                    }
                    let mut state = base.clone();
                    engine::stamp(&mut state, &here, &ids, device, now, &|_, _| false);
                    let mut laid = items::lay(kind, &here, &ids, id, before.as_ref())?;
                    if let (Some(Lay::Settings(change)), true) =
                        (&mut laid, kind.shape == kinds::Shape::Workflow)
                    {
                        let gone = &mut state.default_gone;
                        items::follow_default(
                            &here.settings,
                            &ids,
                            id,
                            before.as_ref(),
                            change,
                            gone,
                        );
                    }
                    let change = match &laid {
                        Some(Lay::Settings(change)) => change.clone(),
                        _ => json!({}),
                    };
                    outcome = Some((state, laid));
                    Ok(change)
                })
                .map_err(|why| {
                    if moved {
                        Error::NotAnswered
                    } else {
                        Error::Settings(why)
                    }
                })?;
            let Some((laid_state, laid)) = outcome else {
                return Err(Error::NotAnswered);
            };
            if let Some(other) = &laid {
                if !self.lay_other(other, style.as_deref(), plugins.as_deref()) {
                    return Err(Error::NotAnswered);
                }
            }
            state = laid_state;
            state.default_gone = answered.default_gone.clone();
        }
        let mirror = state.mirror_mut(kind.kind, id);
        mirror.seen = answered.seen.clone();
        mirror.approved = answered.approved.clone();
        mirror.declined = answered.declined.clone();
        locked.keep_pending(kind.kind, id, &answered.waiting)?;
        locked.state = state.into();
        locked.save()?;
        Ok(())
    }
}
