//! A session of another machine moving to this one: what its `session`
//! record carries for continuing it here, and the write that makes this
//! machine its home.
//!
//! The home is taken over only on the version of the record read with the
//! old home still in it. A write refused because the record moved is read
//! again: when another machine became the home meanwhile, the claim gives
//! way and says which; any other change is merged and the claim tried
//! again. The claim writes `home`, a `state` of idle naming this machine
//! (a record whose state names another machine than its home does not
//! read), and `moved`, saying when, from which machine and what work it
//! took, so the machine it came from can tell its own newer work apart. It
//! clears `starter`: the session that started it stays on the machine it
//! left, and the moved session is listed on its own.
//!
//! A machine that froze its session offers it in the record, as `transfer`.
//! Its destination must present the exact offer. The claim names it in
//! `carried`, so that the machine that made it knows whether its queued
//! messages went with the session. The offer can only be withdrawn by the
//! same conditional write a claim makes, so one of the two happens.
//!
//! The machine a session moved from finds it again by `moved`: a record
//! whose home is another machine and whose `moved` names this one as
//! where it came from.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::engine::{held_newer, switched_on, Engine, Error, ATTEMPTS};
use super::items;
use super::kinds::{self, SCHEMA};
use super::projects;
use super::sessions::project_syncs;
use crate::account_api;
use crate::account_crypto::envelope::{seal_record, RecordPlace};
use crate::account_crypto::wire::{is_valid_record_id, Id, PutRecord};
use crate::carry::{Conversation, Origin, Version};

/// A conversation stream as a `session` record publishes it: the stream,
/// the head over its segments from its base to `seq`, and that last
/// segment's number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamHead {
    pub id: Id,
    pub head: String,
    pub seq: u32,
}

/// What a session of another machine carries for continuing it here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carrying {
    pub token: String,
    /// The `project` record id.
    pub project: String,
    pub harness: Option<String>,
    pub harness_account: Option<String>,
    /// The harness's own handle on the conversation, when its home
    /// published one.
    pub conversation: Option<Conversation>,
    /// The harness's version the conversation was last written under.
    pub version: Option<Version>,
    pub origin: Option<Origin>,
    pub stream: Option<StreamHead>,
    pub home: Id,
    /// The offer its home froze it with, when one stands.
    pub offer: Option<Transfer>,
}

/// Placement metadata lives only inside the outstanding offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub identity: crate::project::ProjectIdentity,
    pub harness: String,
    pub account: Option<String>,
    pub conversation: Conversation,
    pub version: Version,
    pub origin: Origin,
    pub title: Option<String>,
    pub worktree: Option<String>,
}

/// A single invitation to the device the source held the session for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
    pub id: String,
    /// The machine that made it. An offer stands only while that machine
    /// is the home: a version that knows no offers leaves it in the record
    /// it claims.
    #[serde(default)]
    pub from: String,
    pub target: String,
    pub stream: Value,
    pub snapshot: Option<crate::work_snapshot::WorkSnapshot>,
    pub work: Option<crate::work_state::WorkState>,
    pub queue: Vec<Value>,
    pub asks: Vec<Value>,
}

pub(crate) enum RequestSource {
    Record,
    Undo,
    Offer,
}

#[derive(Clone, Copy)]
pub(crate) enum Change<'a> {
    Offer(&'a Transfer),
    /// Withdraws what was offered. A home that is an earlier device id of
    /// this machine becomes this one.
    Release,
    /// Only reads whether this machine is still the home.
    Inspect,
    /// A legacy placement may have been accepted under a previous login.
    Recover,
    Take(Option<Taking<'a>>, Option<&'a Took>),
    /// Makes the machine this one claimed the session from its home again,
    /// for a move that is undone. What it holds is run just before each
    /// write is sent, and nothing is sent when it fails.
    GiveBack(&'a dyn Fn() -> Result<(), String>),
}

/// The offer a claim takes along.
#[derive(Clone, Copy)]
pub(crate) struct Taking<'a> {
    pub offer: &'a Transfer,
    /// The offer was found in the record rather than made for this
    /// machine.
    pub found: bool,
}

/// The most claims a record names as having carried their queue.
const CARRIED_MOST: usize = 32;

/// The offer that stands in a session's record whose home is `home`.
fn standing_offer(item: &Map<String, Value>, home: &str) -> Option<Transfer> {
    let offer: Transfer = serde_json::from_value(item.get("transfer")?.clone()).ok()?;
    (offer.from == home).then_some(offer)
}

/// How claiming a session's home ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// This machine is its home now.
    Claimed,
    /// Another machine than the one it was continued from became its home
    /// first.
    Moved(Id),
    /// What was to be claimed or offered is not what the record holds.
    Changed,
    /// The account has the session, and this machine cannot read who its
    /// home is or may not become it, as while its sessions or its project
    /// do not sync here. An earlier claim may have reached the account.
    Unread,
    /// The session is not in the account any more.
    Gone,
    /// The session is not in the account any more, and the other machine
    /// named here deleted it. That machine is most likely the one that
    /// claimed it, since a machine deletes only a session it is the home
    /// of. An older version may also delete one that has left it. Answered
    /// to a machine asking for its own session.
    DeletedBy(Id),
}

/// The work a session was continued with, as `moved` says it was taken:
/// the branch tip and the trees of the working tree and of the staged
/// state, and, when it came from a work snapshot, that snapshot's stream,
/// head and the time its machine took it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Took {
    pub head: Option<String>,
    pub tree: String,
    pub staged: String,
    #[serde(default)]
    pub stream: Option<String>,
    #[serde(default)]
    pub stream_head: Option<String>,
    /// When the snapshot was taken, by the clock of the machine that took
    /// it, in milliseconds.
    #[serde(default)]
    pub at: Option<u64>,
}

/// A session this machine was home to that went on on another machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedAway {
    pub token: String,
    /// The `project` record id.
    pub project: String,
    /// The machine it went on on.
    pub to: Id,
    /// When it went on there, by that machine's clock, in milliseconds;
    /// zero when its record says nothing of a move.
    pub at: u64,
    /// It went on from this machine. `took` is read only then: a session
    /// that went on again from another machine took nothing from here.
    pub ours: bool,
    pub took: Option<Took>,
    pub temporary: bool,
    /// The work snapshot its new home published, when its `work` record is
    /// that machine's.
    pub there: Option<crate::work_snapshot::WorkSnapshot>,
    /// The branch its new home's checkout is on.
    pub branch: Option<String>,
}

#[derive(Deserialize)]
struct PublishedStream {
    id: String,
    head: String,
    seq: u32,
}

impl Engine {
    /// What the session `token` carries for continuing it here, from the
    /// mirror, when it is another machine's session of a project that
    /// syncs.
    pub fn carrying(&self, token: &str) -> Result<Option<Carrying>, Error> {
        if !is_valid_record_id(token) {
            return Ok(None);
        }
        let ids = self.ids()?;
        let device = self.this_device()?;
        let state = self.folder.peek()?;
        if !switched_on(&state, kinds::SESSION.part) {
            return Ok(None);
        }
        let id = ids.id(&kinds::SESSION, token);
        let Some(item) = state
            .mirror(kinds::SESSION.kind, &id)
            .filter(|mirror| !mirror.gone && !mirror.deleting && !mirror.held_newer())
            .and_then(|mirror| items::winning(&kinds::SESSION, &id, &mirror.body, &ids))
        else {
            return Ok(None);
        };
        let text = |field: &str| item.get(field).and_then(Value::as_str).map(str::to_string);
        if text("token").as_deref() != Some(token) {
            return Ok(None);
        }
        let Some(project) = text("project") else {
            return Ok(None);
        };
        let Some(home) = text("home").and_then(|home| home.parse::<Id>().ok()) else {
            return Ok(None);
        };
        let offer = standing_offer(&item, &home.to_string());
        let details = offer.as_ref().and_then(|o| o.details.as_ref());
        if home == device
            || (details.is_none()
                && !item.contains_key("movedSession")
                && !project_syncs(&state, &ids, &project))
        {
            return Ok(None);
        }
        let read = |field: &str| item.get(field).filter(|value| !value.is_null()).cloned();
        let stream = if details.is_some() {
            offer.as_ref().map(|o| o.stream.clone())
        } else {
            read("stream")
        }
        .and_then(|value| serde_json::from_value::<PublishedStream>(value).ok())
        .and_then(|published| {
            let valid = published.head.len() == 64
                && published
                    .head
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            if !valid {
                return None;
            }
            Some(StreamHead {
                id: published.id.parse().ok()?,
                head: published.head,
                seq: published.seq,
            })
        });
        if let Some(details) = details {
            return Ok(Some(Carrying {
                token: token.to_string(),
                project: projects::id_for(&state, &ids, &details.identity),
                harness: Some(details.harness.clone()),
                harness_account: details.account.clone(),
                conversation: Some(details.conversation.clone()),
                version: Some(details.version.clone()),
                origin: Some(details.origin.clone()),
                stream,
                home,
                offer,
            }));
        }
        Ok(Some(Carrying {
            token: token.to_string(),
            project: projects::id_now(&state, &ids, &project),
            harness: text("harness"),
            harness_account: text("harness_account"),
            conversation: read("conversation").and_then(|v| serde_json::from_value(v).ok()),
            version: read("harness_version").and_then(|v| serde_json::from_value(v).ok()),
            origin: read("origin").and_then(|v| serde_json::from_value(v).ok()),
            stream,
            home,
            offer: standing_offer(&item, &home.to_string()),
        }))
    }

    /// A live claim carries its own requests. An undo restores the ones
    /// on disk. Only older records carry requests outside the offer.
    pub(crate) fn request_source(&self, token: &str) -> Result<RequestSource, Error> {
        let id = self.ids()?.id(&kinds::SESSION, token);
        let state = self.folder.peek()?;
        let Some(mirror) = state.mirror(kinds::SESSION.kind, &id) else {
            return Ok(RequestSource::Record);
        };
        let fields = &mirror.body.fields;
        Ok(if !fields.contains_key("movedSession") {
            RequestSource::Record
        } else if fields
            .get("moved")
            .is_some_and(|entry| entry.value.is_null())
        {
            RequestSource::Undo
        } else {
            RequestSource::Offer
        })
    }

    /// The requests the session `token`'s record carries as waiting on the
    /// user, as the mirror holds it now: what its home published with the
    /// conversation. None where the record carries none, or was written by
    /// a version that carries none.
    pub fn carried_asks(&self, token: &str) -> Result<Vec<Value>, Error> {
        if !is_valid_record_id(token) {
            return Ok(Vec::new());
        }
        let ids = self.ids()?;
        let state = self.folder.peek()?;
        let id = ids.id(&kinds::SESSION, token);
        let asks = state
            .mirror(kinds::SESSION.kind, &id)
            .filter(|mirror| !mirror.gone && !mirror.deleting && !mirror.held_newer())
            .and_then(|mirror| items::winning(&kinds::SESSION, &id, &mirror.body, &ids))
            .and_then(|mut item| item.remove("asks"));
        Ok(match asks {
            Some(Value::Array(asks)) => asks,
            _ => Vec::new(),
        })
    }

    /// Makes this machine the home of the session `token`, on the version
    /// of its record whose home is still `from`, and writes it to the
    /// account at once.
    #[cfg(test)]
    pub fn claim_home(&self, token: &str, from: Id, now: u64) -> Result<Claim, Error> {
        self.claim_home_with(token, from, None, now)
    }

    /// Claims the home as [`Engine::claim_home`] does, writing into `moved`
    /// the work this machine took.
    #[cfg(test)]
    pub fn claim_home_with(
        &self,
        token: &str,
        from: Id,
        took: Option<&Took>,
        now: u64,
    ) -> Result<Claim, Error> {
        self.change_home(token, from, Change::Take(None, took), now)
    }

    /// Whether the queue of the offer `claim` of the session `token` went
    /// with a claim, as the mirror holds the record now.
    pub(crate) fn queue_carried(&self, token: &str, claim: &str) -> Result<bool, Error> {
        let ids = self.ids()?;
        let state = self.folder.peek()?;
        let id = ids.id(&kinds::SESSION, token);
        Ok(state
            .mirror(kinds::SESSION.kind, &id)
            .and_then(|mirror| mirror.body.fields.get("carried"))
            .and_then(|entry| entry.value.as_array())
            .is_some_and(|claims| claims.iter().any(|held| held == claim)))
    }

    /// Establish a home before freezing. A lost create cannot leave an
    /// invitation in flight. A conflicting create must be read back.
    pub(crate) fn prepare_move(
        &self,
        token: &str,
        project: Option<&str>,
        now: u64,
    ) -> Result<(), Error> {
        let device = self.this_device()?;
        let kind = &kinds::SESSION;
        if !is_valid_record_id(token) || !switched_on(&*self.folder.peek()?, kind.part) {
            return Err(Error::Settings(
                "Turn on Sessions in the account first.".into(),
            ));
        }
        let home = self.change_home(token, device, Change::Inspect, now)?;
        if home == Claim::Claimed {
            return Ok(());
        }
        if home == Claim::Gone {
            let Some(project) = project else {
                return Ok(());
            };
            let id = self.ids()?.id(kind, token);
            // The project may have stopped syncing on this machine.
            // Recreate only over its own confirmed tombstone.
            let previous = self
                .folder
                .peek()?
                .mirror(kind.kind, &id)
                .filter(|mirror| mirror.gone)
                .map_or(0, |mirror| mirror.version);
            let mut body = super::body::Body::default();
            {
                let mut locked = self.folder.lock()?;
                for (field, value) in [
                    ("token", Value::from(token)),
                    ("project", Value::from(project)),
                    ("home", Value::from(device.to_string())),
                    ("movedSession", Value::Bool(true)),
                    (
                        "state",
                        serde_json::json!({"state":"idle","device":device.to_string(),"at":now}),
                    ),
                ] {
                    let stamp = locked.state.clock.stamp_over(None, now);
                    body.set(field, super::body::Entry::new(value, stamp, device));
                }
                locked.save()?;
            }
            let account = self.account_id();
            let place = RecordPlace {
                account: &account,
                kind: kind.kind,
                id: &id,
                version: previous
                    .checked_add(1)
                    .ok_or(Error::KeepsChanging(kind.kind))?,
                schema: SCHEMA,
            };
            let sealed = seal_record(&self.keys_for_writing()?, &place, &body.to_json())
                .map_err(|error| Error::Seal(error.to_string()))?;
            let put = PutRecord {
                if_version: previous,
                schema: SCHEMA,
                body: sealed.into(),
                deleted: false,
            };
            match self.api().put_record(kind.kind, &id, &put) {
                Ok(_) | Err(account_api::Error::Conflict { .. }) => (),
                Err(error) => return Err(error.into()),
            }
        }
        if home != Claim::Gone
            || self.change_home(token, device, Change::Inspect, now)? != Claim::Claimed
        {
            return Err(Error::Settings(
                "This machine cannot confirm it has the session.".into(),
            ));
        }
        Ok(())
    }

    /// Changes who is the home of the session `token`, or what is offered
    /// of it, in one conditional write. `from` is the home a claim takes
    /// over from, for a machine releasing its own session the device id it
    /// froze it under, and for one given back the machine it goes to.
    pub(crate) fn change_home(
        &self,
        token: &str,
        from: Id,
        change: Change<'_>,
        now: u64,
    ) -> Result<Claim, Error> {
        if !is_valid_record_id(token) {
            return Ok(Claim::Gone);
        }
        let ids = self.ids()?;
        let device = self.this_device()?;
        let id = ids.id(&kinds::SESSION, token);
        let kind = &kinds::SESSION;
        let ours = matches!(change, Change::Release | Change::Inspect | Change::Recover);
        for _ in 0..ATTEMPTS {
            self.go_on()?;
            match self.api().record(kind.kind, &id) {
                Ok(record) => {
                    let deleted = record.deleted.then_some(record.updated_by);
                    self.take_in_current(record, now)?;
                    if let Some(by) = deleted {
                        let here = by == device
                            || by == from
                            || self.folder.peek()?.earlier_devices.contains(&by);
                        return Ok(if ours && !here {
                            Claim::DeletedBy(by)
                        } else {
                            Claim::Gone
                        });
                    }
                }
                Err(account_api::Error::NotFound) => return Ok(Claim::Gone),
                Err(error) => return Err(error.into()),
            }
            let (version, body) = {
                let mut locked = self.folder.lock()?;
                if !switched_on(&locked.state, kind.part) {
                    return Ok(Claim::Unread);
                }
                if held_newer(&locked.state, kind.kind) {
                    return Err(Error::SchemaNewer(kind.kind));
                }
                let Some(mirror) = locked.state.mirror(kind.kind, &id) else {
                    return Ok(Claim::Unread);
                };
                if mirror.gone || mirror.deleting {
                    return Ok(Claim::Unread);
                }
                let Some(item) = items::winning(kind, &id, &mirror.body, &ids) else {
                    return Ok(Claim::Unread);
                };
                // Standing copies have project settings. An offer carrying
                // its own placement details stands independently.
                let project = item.get("project").and_then(Value::as_str).unwrap_or("");
                let syncs = project_syncs(&locked.state, &ids, project);
                let home = item
                    .get("home")
                    .and_then(Value::as_str)
                    .and_then(|home| home.parse::<Id>().ok());
                let Some(home) = home else {
                    return Ok(Claim::Unread);
                };
                let held = item.get("transfer");
                let matches_heads = |ticket: &Transfer| {
                    item.get("stream") == Some(&ticket.stream)
                        && item
                            .get("asks")
                            .and_then(Value::as_array)
                            .map(Vec::as_slice)
                            .unwrap_or_default()
                            == ticket.asks
                };
                let version = mirror.version;
                let mut body = mirror.body.clone();
                let mut fields = Map::new();
                match change {
                    Change::Offer(ticket) => {
                        if home != device {
                            return Ok(Claim::Moved(home));
                        }
                        if (ticket.details.is_none() && !matches_heads(ticket))
                            || ticket.from != device.to_string()
                            || ticket.target == device.to_string()
                            || ticket.target.parse::<Id>().is_err()
                        {
                            return Ok(Claim::Changed);
                        }
                        if ticket.details.is_some() {
                            fields.insert("movedSession".into(), Value::Bool(true));
                        } else if !syncs {
                            return Ok(Claim::Unread);
                        }
                        fields.insert("transfer".into(), serde_json::json!(ticket));
                    }
                    Change::Recover => {
                        return Ok(
                            if home == device || locked.state.earlier_devices.contains(&home) {
                                Claim::Claimed
                            } else {
                                Claim::Moved(home)
                            },
                        );
                    }
                    Change::Release | Change::Inspect => {
                        if home != device && home != from {
                            return Ok(Claim::Moved(home));
                        }
                        if matches!(change, Change::Inspect) {
                            return Ok(Claim::Claimed);
                        }
                        // Even a missing offer needs a write: a publish sent
                        // before a crash can still be in flight on this version.
                        fields.insert("transfer".into(), Value::Null);
                        if home != device {
                            fields.insert("home".into(), Value::String(device.to_string()));
                            fields.insert(
                                "state".into(),
                                serde_json::json!({
                                    "state": "idle", "device": device.to_string(), "at": now
                                }),
                            );
                        }
                    }
                    Change::GiveBack(_) => {
                        // The home can be the device id this machine had
                        // before a sign-out.
                        if home != device && !locked.state.earlier_devices.contains(&home) {
                            // An earlier try may have reached the account.
                            return Ok(if home == from {
                                Claim::Claimed
                            } else {
                                Claim::Moved(home)
                            });
                        }
                        let came = item.get("moved").and_then(|moved| moved["from"].as_str());
                        if came != Some(from.to_string().as_str()) {
                            return Ok(Claim::Changed);
                        }
                        fields.insert("home".into(), Value::String(from.to_string()));
                        fields.insert(
                            "state".into(),
                            serde_json::json!({
                                "state": "idle", "device": from.to_string(), "at": now
                            }),
                        );
                        fields.insert("moved".into(), Value::Null);
                        fields.insert("transfer".into(), Value::Null);
                    }
                    Change::Take(taking, took) => {
                        let carried = item.get("carried").and_then(Value::as_array);
                        // A claim made before a sign-out names the device id
                        // this machine had then.
                        if home == device || locked.state.earlier_devices.contains(&home) {
                            let ours = taking.is_none_or(|t| {
                                carried.is_some_and(|ids| ids.iter().any(|id| *id == t.offer.id))
                            });
                            return Ok(if ours { Claim::Claimed } else { Claim::Changed });
                        }
                        if home != from {
                            return Ok(Claim::Moved(home));
                        }
                        if let Some(Taking { offer, found }) = taking {
                            if held != Some(&serde_json::json!(offer))
                                || if offer.details.is_some() {
                                    found || offer.target != device.to_string()
                                } else {
                                    !found
                                        && (offer.target != device.to_string()
                                            || !matches_heads(offer))
                                }
                            {
                                return Ok(Claim::Changed);
                            }
                            let mut carried = carried.cloned().unwrap_or_default();
                            carried.push(Value::String(offer.id.clone()));
                            carried.drain(..carried.len().saturating_sub(CARRIED_MOST));
                            fields.insert("carried".into(), Value::Array(carried));
                        } else if standing_offer(&item, &home.to_string()).is_some() {
                            return Ok(Claim::Changed);
                        }
                        if taking.is_none_or(|t| t.offer.details.is_none())
                            && (!syncs || item.contains_key("movedSession"))
                        {
                            return Ok(Claim::Unread);
                        }
                        if held.is_some() {
                            fields.insert("transfer".into(), Value::Null);
                        }
                        fields.insert("home".into(), Value::String(device.to_string()));
                        fields.insert(
                            "state".into(),
                            serde_json::json!({
                                "state": "idle", "device": device.to_string(), "at": now
                            }),
                        );
                        let mut moved = serde_json::json!({ "at": now, "from": from.to_string(), "to": device.to_string() });
                        if let Some(took) = took {
                            // A temporary snapshot leaves only the Git comparison keys.
                            let mut receipt = took.clone();
                            if taking.is_some_and(|t| t.offer.details.is_some()) {
                                receipt.stream = None;
                                receipt.stream_head = None;
                            }
                            moved["took"] = serde_json::to_value(receipt).unwrap_or(Value::Null);
                        }
                        fields.insert("moved".into(), moved);
                        // The session that started it stays on the machine it left.
                        fields.insert("starter".into(), Value::Null);
                    }
                }
                for (field, value) in fields {
                    let stamp = locked.state.clock.stamp_over(body.fields.get(&field), now);
                    body.set(&field, super::body::Entry::new(value, stamp, device));
                }
                locked.save()?;
                (version, body)
            };
            let Some(next) = version.checked_add(1) else {
                return Err(Error::KeepsChanging(kind.kind));
            };
            let keys = self.keys_for_writing()?;
            let account = self.account_id();
            let place = RecordPlace {
                account: &account,
                kind: kind.kind,
                id: &id,
                version: next,
                schema: SCHEMA,
            };
            let sealed = seal_record(&keys, &place, &body.to_json())
                .map_err(|error| Error::Seal(error.to_string()))?;
            if sealed.len() > super::engine::MOST_BODY {
                return Err(Error::TooLarge(kind.kind));
            }
            let put = PutRecord {
                if_version: version,
                schema: SCHEMA,
                body: sealed.into(),
                deleted: false,
            };
            if let Change::GiveBack(sending) = change {
                sending().map_err(Error::Settings)?;
            }
            match self.api().put_record(kind.kind, &id, &put) {
                Ok(_) => {
                    let mut locked = self.folder.lock()?;
                    let mirror = locked.state.mirror_mut(kind.kind, &id);
                    mirror.body.merge(&body);
                    mirror.version = mirror.version.max(next);
                    mirror.gone = false;
                    locked.save()?;
                    return Ok(Claim::Claimed);
                }
                Err(account_api::Error::Conflict { .. }) => continue,
                Err(account_api::Error::NotFound) => return Ok(Claim::Gone),
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::KeepsChanging(kind.kind))
    }

    /// Makes this machine the home as a version that knows no offers does:
    /// what is offered stays in the record.
    #[cfg(test)]
    pub(crate) fn claim_leaving_the_offer(&self, token: &str, now: u64) -> Result<(), Error> {
        let (device, ids) = self.device_and_ids()?;
        let id = ids.id(&kinds::SESSION, token);
        let mut locked = self.folder.lock()?;
        let super::state::State { clock, records, .. } = &mut *locked.state;
        let mirror = records
            .get_mut(kinds::SESSION.kind)
            .and_then(|records| records.get_mut(&id))
            .expect("the session is mirrored");
        for (field, value) in [
            ("home", Value::String(device.to_string())),
            (
                "state",
                serde_json::json!({"state": "idle", "device": device.to_string(), "at": now}),
            ),
        ] {
            let stamp = clock.stamp_over(mirror.body.fields.get(field), now);
            mirror
                .body
                .set(field, super::body::Entry::new(value, stamp, device));
            mirror.pending.insert(field.to_string());
        }
        locked.save()?;
        Ok(())
    }

    /// Keeps the device id this machine syncs under, and the one before it
    /// among its earlier ones when it changed.
    pub(crate) fn know_this_device(&self) -> Result<(), Error> {
        let device = self.this_device()?;
        if self.folder.peek()?.this_device == Some(device) {
            return Ok(());
        }
        let mut locked = self.folder.lock()?;
        if let Some(before) = locked.state.this_device.replace(device) {
            if before != device {
                locked.state.earlier_devices.insert(before);
            }
        }
        locked.state.earlier_devices.remove(&device);
        locked.save()?;
        Ok(())
    }

    /// The machine that is the home of the session `token` where that is
    /// another than this one, under any device id this one had.
    pub(crate) fn homed_elsewhere(&self, token: &str) -> Result<Option<Id>, Error> {
        Ok(self
            .carrying(token)?
            .map(|carrying| carrying.home)
            .filter(|home| {
                self.folder
                    .peek()
                    .is_ok_and(|state| !state.earlier_devices.contains(home))
            }))
    }

    /// The sessions whose home is an earlier device id of this machine,
    /// with that id.
    pub(crate) fn homed_before(&self) -> Result<Vec<(String, Id)>, Error> {
        let ids = self.ids()?;
        let state = self.folder.peek()?;
        if state.earlier_devices.is_empty() || !switched_on(&state, kinds::SESSION.part) {
            return Ok(Vec::new());
        }
        let mirrors = state.records.get(kinds::SESSION.kind).into_iter().flatten();
        Ok(mirrors
            .filter(|(_, mirror)| !mirror.gone && !mirror.deleting && !mirror.held_newer())
            .filter_map(|(id, mirror)| {
                let item = items::winning(&kinds::SESSION, id, &mirror.body, &ids)?;
                let text = |field: &str| item.get(field).and_then(Value::as_str);
                let token = text("token").filter(|token| ids.id(&kinds::SESSION, token) == *id)?;
                let home = text("home")?.parse::<Id>().ok()?;
                state
                    .earlier_devices
                    .contains(&home)
                    .then(|| (token.to_string(), home))
            })
            .collect())
    }

    /// The sessions of projects that sync whose record names another
    /// machine as their home, whether they went on from here or, later,
    /// from another machine. The caller keeps those it holds.
    pub fn moved_away(&self) -> Result<Vec<MovedAway>, Error> {
        let ids = self.ids()?;
        let device = self.this_device()?;
        let state = self.folder.peek()?;
        if !switched_on(&state, kinds::SESSION.part) {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for (id, mirror) in state.records.get(kinds::SESSION.kind).into_iter().flatten() {
            if mirror.gone || mirror.deleting || mirror.held_newer() {
                continue;
            }
            let Some(item) = items::winning(&kinds::SESSION, id, &mirror.body, &ids) else {
                continue;
            };
            let text = |field: &str| item.get(field).and_then(Value::as_str).map(str::to_string);
            let Some(token) = text("token").filter(|token| ids.id(&kinds::SESSION, token) == *id)
            else {
                continue;
            };
            let Some(project) = text("project")
                .filter(|p| item.contains_key("movedSession") || project_syncs(&state, &ids, p))
            else {
                continue;
            };
            let Some(home) = text("home").and_then(|home| home.parse::<Id>().ok()) else {
                continue;
            };
            // One under an earlier device id of this machine is its own.
            if home == device || state.earlier_devices.contains(&home) {
                continue;
            }
            let moved = item.get("moved");
            let id_of = |field: &str| {
                moved
                    .and_then(|moved| moved.get(field))
                    .and_then(Value::as_str)
                    .and_then(|v| v.parse::<Id>().ok())
            };
            let at = moved
                .and_then(|moved| moved.get("at"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let ours = id_of("from") == Some(device) && id_of("to") == Some(home);
            let took = moved
                .filter(|_| ours)
                .and_then(|moved| moved.get("took"))
                .and_then(|took| serde_json::from_value::<Took>(took.clone()).ok());
            let (there, branch) = text("work")
                .and_then(|work| {
                    let mirror = state
                        .mirror(kinds::WORK.kind, &work)
                        .filter(|m| !m.gone && !m.deleting && !m.held_newer())?;
                    let item = items::winning(&kinds::WORK, &work, &mirror.body, &ids)?;
                    let of = |field: &str| item.get(field).and_then(Value::as_str);
                    if of("device") != Some(home.to_string().as_str())
                        || !of("project")
                            .is_some_and(|held| projects::same(&state, &ids, held, &project))
                    {
                        return None;
                    }
                    let snapshot = item
                        .get("snapshot")
                        .filter(|v| !v.is_null())
                        .and_then(|v| {
                            serde_json::from_value::<crate::work_snapshot::WorkSnapshot>(v.clone())
                                .ok()
                        })
                        .filter(|snap| {
                            snap.stream
                                .as_deref()
                                .and_then(|s| s.parse::<Id>().ok())
                                .is_some_and(|s| !state.removed_streams.contains(&s))
                                && snap.head.is_some()
                        });
                    Some((snapshot, of("branch").map(str::to_string)))
                })
                .unwrap_or((None, None));
            found.push(MovedAway {
                token,
                project: projects::id_now(&state, &ids, &project),
                to: home,
                at,
                ours,
                took,
                temporary: item.contains_key("movedSession"),
                there,
                branch,
            });
        }
        found.sort_by(|a, b| a.token.cmp(&b.token));
        Ok(found)
    }

    /// The tokens of the sessions whose record names this machine as their
    /// home, whatever the switches say: a session that went on elsewhere
    /// and came back is this machine's again.
    pub fn homed_here(&self) -> Result<Vec<String>, Error> {
        let ids = self.ids()?;
        let device = self.this_device()?;
        let state = self.folder.peek()?;
        let mut found = Vec::new();
        for (id, mirror) in state.records.get(kinds::SESSION.kind).into_iter().flatten() {
            if mirror.gone || mirror.deleting || mirror.held_newer() {
                continue;
            }
            let Some(item) = items::winning(&kinds::SESSION, id, &mirror.body, &ids) else {
                continue;
            };
            let text = |field: &str| item.get(field).and_then(Value::as_str).map(str::to_string);
            let Some(token) = text("token").filter(|token| ids.id(&kinds::SESSION, token) == *id)
            else {
                continue;
            };
            if text("home").and_then(|home| home.parse::<Id>().ok()) == Some(device) {
                found.push(token);
            }
        }
        Ok(found)
    }
}
