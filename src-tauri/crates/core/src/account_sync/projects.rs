//! Which `project` records are of one project.
//!
//! A `project` record's id is drawn from the project's identity with the
//! account key held when the record was made, and the record keeps that id
//! when the account gets a new key. So a machine finds a project's record by
//! the identity inside it, and draws an id only for a project with none.
//!
//! An account can hold more than one record of a project, made under
//! different account keys. They are read as one: each field from the record
//! that wrote it last, under the id [`id_for`] answers. The empty `never` a
//! record is made with is no one's choice, so it counts as not written (see
//! [`never_unset`]). A change is written to every one of them, since a
//! version of Chord that reads a record only under the id its own key draws
//! sees just one. `session`, `note` and `work` records may name the project
//! by any of their ids.

use serde_json::Value;

use super::body::Body;
use super::items::{self, Fields, Ids};
use super::kinds::{self, Kind, Shape};
use super::state::{Mirror, State};
use crate::project::ProjectIdentity;

/// The records that hold the identity `identity`, live or
/// gone from the account, by id.
fn every_record_of<'a>(
    state: &'a State,
    ids: &'a Ids,
    identity: &'a ProjectIdentity,
) -> impl Iterator<Item = (&'a str, &'a Mirror)> {
    state
        .records
        .get(kinds::PROJECT.kind)
        .into_iter()
        .flatten()
        .filter(|(_, mirror)| !mirror.deleting)
        .filter(move |(id, mirror)| {
            items::identity_in(&mirror.body).as_ref() == Some(identity)
                && items::draws(id, identity, ids)
        })
        .map(|(id, mirror)| (id.as_str(), mirror))
}

/// The live records of the project `identity`, by id.
fn records_of<'a>(
    state: &'a State,
    ids: &'a Ids,
    identity: &'a ProjectIdentity,
) -> impl Iterator<Item = (&'a str, &'a Mirror)> {
    every_record_of(state, ids, identity).filter(|(_, mirror)| !mirror.gone)
}

/// The ids of the records a change to the project `identity` is written to:
/// the live ones, and those gone from the account that changes made here
/// are about to write again.
pub(super) fn written_to(state: &State, ids: &Ids, identity: &ProjectIdentity) -> Vec<String> {
    every_record_of(state, ids, identity)
        .filter(|(_, mirror)| !mirror.gone || !mirror.pending.is_empty())
        .map(|(id, _)| id.to_string())
        .collect()
}

/// The id the project `identity` goes by: the one this machine's account
/// key draws when the project has no record or has one under it, and
/// otherwise that of the record made first.
pub(super) fn id_for(state: &State, ids: &Ids, identity: &ProjectIdentity) -> String {
    let drawn = ids.project_id(identity);
    let made = |mirror: &Mirror| mirror.body.fields.get("identity").map(|entry| entry.stamp);
    let mut first = None;
    for (id, mirror) in records_of(state, ids, identity) {
        if id == drawn {
            return drawn;
        }
        let this = (made(mirror), id);
        if first.is_none_or(|held| this < held) {
            first = Some(this);
        }
    }
    first.map_or(drawn, |(_, id)| id.to_string())
}

/// The identity of the record `id`, when this machine reads it. One gone
/// from the account has that of the copy kept of it or, with none kept,
/// that of the project with a live record whose identity draws `id`.
fn identity_of(state: &State, ids: &Ids, id: &str) -> Option<ProjectIdentity> {
    let mirror = state
        .mirror(kinds::PROJECT.kind, id)
        .filter(|mirror| !mirror.deleting)?;
    items::project_identity(id, &mirror.body, ids).or_else(|| {
        let records = state.records.get(kinds::PROJECT.kind)?;
        records
            .iter()
            .filter(|(_, other)| mirror.gone && !other.gone && !other.deleting)
            .filter_map(|(other_id, other)| items::project_identity(other_id, &other.body, ids))
            .find(|identity| ids.project_id(identity) == id)
    })
}

/// The id the project that record `id` is of goes by, `id` itself when this
/// machine reads no live record of it.
pub(super) fn id_now(state: &State, ids: &Ids, id: &str) -> String {
    identity_of(state, ids, id)
        .filter(|identity| records_of(state, ids, identity).next().is_some())
        .map_or_else(|| id.to_string(), |identity| id_for(state, ids, &identity))
}

/// Whether the ids `a` and `b` are of one project.
pub(super) fn same(state: &State, ids: &Ids, a: &str, b: &str) -> bool {
    a == b || identity_of(state, ids, a).is_some_and(|of| Some(of) == identity_of(state, ids, b))
}

/// Whether the `never` of `body` is the empty one a record is made with:
/// making a record, or writing it again whole, gives `identity`, `name` and
/// `never` consecutive times on one device. Patterns someone cleared have a
/// later time.
fn never_unset(body: &Body) -> bool {
    let (Some(identity), Some(never)) = (body.fields.get("identity"), body.fields.get("never"))
    else {
        return false;
    };
    never.value.as_array().is_some_and(Vec::is_empty)
        && never.device == identity.device
        && (identity.stamp..=identity.stamp.next().next()).contains(&never.stamp)
}

/// What the live records of the project `identity` hold together, none when
/// it has none or a newer version of Chord wrote one of them. `never` is
/// left out when no record has had it set.
pub(super) fn fields_for(state: &State, ids: &Ids, identity: &ProjectIdentity) -> Option<Fields> {
    let mut body = Body::default();
    for (_, mirror) in records_of(state, ids, identity) {
        if mirror.held_newer() {
            return None;
        }
        if never_unset(&mirror.body) {
            let mut written = mirror.body.clone();
            written.fields.remove("never");
            body.merge(&written);
        } else {
            body.merge(&mirror.body);
        }
    }
    items::winning(&kinds::PROJECT, &id_for(state, ids, identity), &body, ids)
}

/// What the records of the project that record `id` is of hold together;
/// see [`fields_for`].
pub(super) fn fields_of(state: &State, ids: &Ids, id: &str) -> Option<Fields> {
    fields_for(state, ids, &identity_of(state, ids, id)?)
}

/// Whether the project that record `id` is of says `sync` is on, none when
/// it does not say.
pub(super) fn sync_of(state: &State, ids: &Ids, id: &str) -> Option<bool> {
    fields_of(state, ids, id)?
        .get("sync")
        .and_then(Value::as_bool)
}

/// Whether the project that record `id` is of is known not to sync: switched
/// off, or with every record of it read here deleted. One with no record
/// here, or with one written by a newer Chord, is not known to be off.
pub(super) fn off(state: &State, ids: &Ids, id: &str) -> bool {
    let Some(mirror) = state.mirror(kinds::PROJECT.kind, id) else {
        return false;
    };
    if mirror.held_newer() {
        return false;
    }
    let live = identity_of(state, ids, id)
        .is_some_and(|identity| records_of(state, ids, &identity).next().is_some());
    if live {
        sync_of(state, ids, id) == Some(false)
    } else {
        mirror.gone
    }
}

/// Whether an incoming `body` of a kind kept in the mirror alone is taken as
/// the record `id`: it reads as one, and a `project` record keeps the
/// identity it is held with here.
pub(super) fn takes(state: &State, kind: &Kind, id: &str, body: &Body, ids: &Ids) -> bool {
    if !items::valid_mirrored_body(kind, id, body, ids) {
        return false;
    }
    if kind.shape != Shape::Project {
        return true;
    }
    state
        .mirror(kind.kind, id)
        .and_then(|mirror| items::project_identity(id, &mirror.body, ids))
        .is_none_or(|held| items::identity_in(body) == Some(held))
}
