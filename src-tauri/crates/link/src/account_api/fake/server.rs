//! A stand-in for the account's API that keeps state: the keys, the
//! devices, the marks removed devices leave, pairings, with the moves
//! between their states the design allows, and records with the change
//! feed. Every machine of a test sends to the one server through the same
//! [`Fake`], and is told apart by the `did` of its token.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Serialize;

use super::{Fake, Scripted, Sent};
use crate::account_crypto::device::verify_certificate;
use crate::account_crypto::hybrid::verify_hybrid;
use crate::account_crypto::removals::statement_hash;
use crate::account_crypto::wire::{
    AccountKeys, AccountSettings, AnswerPairing, BeginSegment, CommitResult, CreateKeys,
    DeclinePairing, Device, DeviceList, Download, ErrorBody, ErrorCode, EvictResult,
    EvictTranscripts, FinishPairing, Id, Limits, Pairing, PairingList, PairingOutcome,
    PairingState, Platform, PutRecord, Record, RecordPage, RegisterDevice, RelayConfig,
    RemovalHead, RemovalPage, RemovalStatement, RemoveDevice, RotateKeys, SealedAccountKey,
    Segment, SignOutEverywhere, StartPairing, Transcript, TranscriptPage, UpdateDevice, Upload,
    Usage, WriteResult, TOMBSTONE_BYTES,
};
use crate::account_signin::http::Method;

#[path = "phone.rs"]
mod phone;
pub use phone::{
    FakePhonePairing, ANSWER_LIFETIME, CODE_LIFETIME, DEVICE_LIMIT, JOIN_LIFETIME, OPENS_AN_HOUR,
};

/// How long a pairing lives, in seconds.
pub const PAIRING_LIFETIME: u64 = 600;

/// Changes a pairing as the joining machine reads it.
pub type Tamper = Box<dyn FnMut(&mut Pairing) + Send>;

#[derive(Default)]
pub struct State {
    pub registration_missing: bool,
    pub registrations: BTreeMap<Id, chord_account_wire::PushRegistration>,
    pub notifications: Option<chord_account_wire::NotificationsCapability>,
    pub events: BTreeMap<Id, chord_account_wire::Notification>,
    pub mailbox: super::messages::Mailbox,
    pub keys: Option<AccountKeys>,
    pub devices: BTreeMap<Id, Device>,
    pub removed: BTreeSet<Id>,
    pub pairings: BTreeMap<Id, Pairing>,
    /// Phone pairings, kept until a finish deletes one.
    pub phone_pairings: BTreeMap<Id, FakePhonePairing>,
    /// Phone pairings opened, by the hour of [`State::now`] they were
    /// opened in.
    pub phone_opens: BTreeMap<u64, u64>,
    /// The service has no routes for phone pairings.
    pub no_phones: bool,
    /// Seconds since the Unix epoch, as the server's clock reads.
    pub now: u64,
    pub resets: u32,
    /// Every request, as method and path, in order.
    pub calls: Vec<(Method, String)>,
    /// Applied to each pairing the joining machine reads.
    pub tamper: Option<Tamper>,
    /// Paths whose next request is applied and its answer lost.
    pub lose: BTreeSet<String>,
    /// While true, every request is applied and its answer lost.
    pub offline: bool,
    /// Paths whose requests never reach the server: nothing is applied
    /// and no answer comes.
    pub unreachable: BTreeSet<String>,
    /// When true, `DELETE /v1/devices/<id>` answers 404 for a device that is
    /// not registered, with a statement or without.
    pub refuses_gone_removals: bool,
    /// Records by kind and id.
    pub records: BTreeMap<(String, String), Record>,
    /// The kind each page of records was listed for, in order, `None`
    /// for a page of every kind.
    pub listed: Vec<Option<String>>,
    /// Kinds whose every page of records names a next one, as a listing
    /// longer than a client reads.
    pub unending: BTreeSet<String>,
    /// The change feed, from position 1.
    pub feed: Vec<FeedItem>,
    /// Changes answered per page of the feed.
    pub page: usize,
    /// Moves each time a device registers or is removed, and at each
    /// rotation.
    pub legacy_rotations: bool,
    pub devices_version: u64,
    /// The account key sealed to each device by the last rotation that
    /// kept it.
    pub sealed: BTreeMap<Id, SealedAccountKey>,
    /// Rotations asked for, refused or not, by the hour of [`State::now`]
    /// they were asked in.
    pub rotations: BTreeMap<u64, u64>,
    /// Every machine was signed out, so every token held is refused as
    /// `signed_out`.
    pub signed_out: bool,
    /// The account was deleted, so every token is refused.
    pub deleted: bool,
    /// The gateway rejects access tokens even after successful ticket renewal.
    pub gateway_unauthorized: bool,
    /// Who signs in at the issuer.
    pub issuer: super::issuer::Issuer,
    /// Deleting the account is refused as needing a recent sign-in.
    pub sign_in_required: bool,
    /// Transcript and work-snapshot streams held on the server, by stream id.
    pub transcripts: BTreeMap<Id, FakeTranscript>,
    /// Uploaded ciphertext objects by `(stream_id, life, seq)`.
    pub objects: BTreeMap<(Id, u64, u32), Vec<u8>>,
    /// Storage quota in bytes; 0 falls back to 1 GiB.
    pub storage_limit: u64,
    /// Per-segment limit in bytes; 0 falls back to 16 MiB.
    pub segment_limit: u64,
    /// Account settings (e.g., retention days).
    pub settings: AccountSettings,
    /// When set, the next `begin_segment` returns `429 RateLimited` with this retry_after (secs).
    pub rate_limit_segment: Option<u64>,
    /// When true, every `begin_segment` fails with 500 Internal.
    pub fail_all_uploads: bool,
    /// One-shot: fail `begin_segment` with 500 Internal when `req.seq == seq`.
    pub fail_segment_seq: Option<u32>,
    /// When true, `DELETE /v1/transcripts/<id>` fails with 500 Internal.
    pub fail_delete_transcript: bool,
    /// What `GET /v1/relay` answers; `404` when not set.
    pub relay: Option<RelayConfig>,
    /// The log of signed removals, from `seq` 1: those requests carried,
    /// and any a test appends.
    pub removals: Vec<RemovalStatement>,
    /// The device tickets, and how a test shapes them.
    pub tickets: super::tickets::Tickets,
}

/// One transcript/snapshot stream in the fake server.
#[derive(Debug, Clone)]
pub struct FakeTranscript {
    pub session_id: Id,
    pub life: u64,
    pub first: u32,
    pub last: u32,
    pub bytes: u64,
    pub last_upload: u64,
    pub removed_at: Option<u64>,
    pub open_base: Option<u32>,
    pub base_bytes: u64,
    pub begun: Option<BeginSegment>,
    pub segments: BTreeMap<u32, Segment>,
}

impl FakeTranscript {
    fn empty(session_id: Id) -> Self {
        Self {
            session_id,
            life: 0,
            first: 1,
            last: 0,
            bytes: 0,
            last_upload: 0,
            removed_at: None,
            open_base: None,
            base_bytes: 0,
            begun: None,
            segments: BTreeMap::new(),
        }
    }

    fn to_wire(&self, with_segments: bool) -> Transcript {
        let segments = if with_segments {
            self.segments
                .range(self.first..=self.last)
                .map(|(_, seg)| seg.clone())
                .collect()
        } else {
            Vec::new()
        };
        Transcript {
            session_id: self.session_id,
            bytes: self.bytes,
            segment_count: if self.last >= self.first {
                self.last - self.first + 1
            } else {
                0
            },
            last_upload: self.last_upload,
            removed_at: self.removed_at,
            segments,
        }
    }
}

/// Rotations an account may ask for in an hour, as the API's default.
pub const ROTATIONS_PER_HOUR: u64 = 5;

/// One change in the fake feed: a record, answered in its current form, or
/// a change answered as written.
#[derive(Debug, Clone)]
pub enum FeedItem {
    Record(String, String),
    Raw(serde_json::Value),
}

/// The largest body a record holds.
const MOST_BODY: usize = 256 * 1024;

impl State {
    /// Adds a change to the feed, answered as written, and answers its
    /// position.
    pub fn push_raw(&mut self, change: serde_json::Value) -> u64 {
        self.feed.push(FeedItem::Raw(change));
        self.feed.len() as u64
    }

    /// A device's label was written: the devices version moves and the
    /// feed carries a device change, as the account's do.
    fn relabelled(&mut self, device: &Id) {
        self.devices_version += 1;
        let feed = self.feed.len() as u64 + 1;
        self.push_raw(serde_json::json!({
            "type": "device", "feed": feed, "device_id": device, "removed": false
        }));
    }

    /// Puts a record in place as it is, with a change on the feed.
    pub fn put_raw(&mut self, record: Record) {
        let key = (record.kind.clone(), record.id.clone());
        self.records.insert(key.clone(), record);
        self.feed.push(FeedItem::Record(key.0, key.1));
    }

    fn write_record(&mut self, did: Id, kind: &str, id: &str, put: PutRecord) -> Scripted {
        if put.deleted {
            return self.seal_deletion(did, kind, id, put);
        }
        if put.body.as_slice().len() > MOST_BODY {
            return refuse(ErrorCode::TooLarge);
        }
        let key = (kind.to_string(), id.to_string());
        let current = self.records.get(&key);
        let version = current.map_or(0, |record| record.version);
        if current.is_some_and(|record| record.schema > put.schema) {
            return refuse(ErrorCode::SchemaNewer);
        }
        if put.if_version != version {
            let mut body = ErrorBody::new(ErrorCode::VersionConflict, "");
            body.current = current.cloned();
            return json(409, &body);
        }
        let record = Record {
            kind: kind.to_string(),
            id: id.to_string(),
            version: version + 1,
            schema: put.schema,
            updated: self.now,
            updated_by: did,
            chord_version: String::new(),
            size: put.body.as_slice().len() as u64,
            deleted: false,
            body: Some(put.body),
        };
        self.records.insert(key.clone(), record);
        self.feed.push(FeedItem::Record(key.0, key.1));
        json(
            200,
            &WriteResult {
                version: version + 1,
                feed: self.feed.len() as u64,
            },
        )
    }

    /// A deletion written as its tombstone, as the API takes it: refused
    /// empty or over [`TOMBSTONE_BYTES`], not found when there is no
    /// record, a conflict at another version, and answered with the
    /// version as it is when the record is deleted already at that one.
    fn seal_deletion(&mut self, did: Id, kind: &str, id: &str, put: PutRecord) -> Scripted {
        if put.body.as_slice().is_empty() {
            return refuse(ErrorCode::BadRequest);
        }
        if put.body.as_slice().len() > TOMBSTONE_BYTES {
            return refuse(ErrorCode::TooLarge);
        }
        let key = (kind.to_string(), id.to_string());
        let Some(current) = self.records.get(&key) else {
            return refuse(ErrorCode::NotFound);
        };
        if put.if_version != current.version {
            let mut body = ErrorBody::new(ErrorCode::VersionConflict, "");
            body.current = Some(current.clone());
            return json(409, &body);
        }
        if current.deleted {
            return json(
                200,
                &WriteResult {
                    version: current.version,
                    feed: self.feed.len() as u64,
                },
            );
        }
        let record = Record {
            version: current.version + 1,
            schema: put.schema,
            updated: self.now,
            updated_by: did,
            size: 0,
            deleted: true,
            body: Some(put.body),
            ..current.clone()
        };
        let version = record.version;
        self.records.insert(key.clone(), record);
        self.feed.push(FeedItem::Record(key.0, key.1));
        json(
            200,
            &WriteResult {
                version,
                feed: self.feed.len() as u64,
            },
        )
    }

    /// A deletion without a tombstone, as a Chord built with wire 0.2.0
    /// makes one.
    fn delete_record(&mut self, did: Id, kind: &str, id: &str, if_version: u64) -> Scripted {
        let key = (kind.to_string(), id.to_string());
        let Some(current) = self.records.get(&key) else {
            return refuse(ErrorCode::NotFound);
        };
        if if_version != current.version {
            let mut body = ErrorBody::new(ErrorCode::VersionConflict, "");
            body.current = Some(current.clone());
            return json(409, &body);
        }
        let record = Record {
            version: current.version + 1,
            updated: self.now,
            updated_by: did,
            size: 0,
            deleted: true,
            body: None,
            ..current.clone()
        };
        let version = record.version;
        self.records.insert(key.clone(), record);
        self.feed.push(FeedItem::Record(key.0, key.1));
        json(
            200,
            &WriteResult {
                version,
                feed: self.feed.len() as u64,
            },
        )
    }

    fn changes(&self, query: &str) -> Scripted {
        let since: usize = query_value(query, "since")
            .and_then(|since| since.parse().ok())
            .unwrap_or(0);
        if since > self.feed.len() {
            return refuse(ErrorCode::CursorExpired);
        }
        let limit = if self.page == 0 { 200 } else { self.page };
        let end = (since + limit).min(self.feed.len());
        let mut changes = Vec::new();
        let mut seen = BTreeSet::new();
        for at in (since..end).rev() {
            let feed = at as u64 + 1;
            match &self.feed[at] {
                FeedItem::Record(kind, id) => {
                    if !seen.insert((kind.clone(), id.clone())) {
                        continue;
                    }
                    let record = &self.records[&(kind.clone(), id.clone())];
                    changes.push(serde_json::json!({
                        "type": "record", "feed": feed, "record": record
                    }));
                }
                FeedItem::Raw(change) => changes.push(change.clone()),
            }
        }
        changes.reverse();
        json(
            200,
            &serde_json::json!({
                "changes": changes,
                "next_since": end,
                "mail": self.mailbox.told,
                "more": end < self.feed.len(),
            }),
        )
    }
}

/// The value of `name` in a query string.
pub(super) fn query_value(query: &str, name: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

#[derive(Clone, Default)]
pub struct Server {
    pub state: Arc<Mutex<State>>,
    fake: Arc<Mutex<Option<Fake>>>,
}

pub(super) fn json(status: u16, body: &impl Serialize) -> Scripted {
    Ok((status, serde_json::to_vec(body).unwrap()))
}

pub(super) fn refuse(code: ErrorCode) -> Scripted {
    json(code.status(), &ErrorBody::new(code, ""))
}

/// A request's body, or the type's default when it carries none.
fn or_default<T: serde::de::DeserializeOwned + Default>(sent: &Sent) -> T {
    sent.body
        .as_deref()
        .map(|body| serde_json::from_slice(body).unwrap())
        .unwrap_or_default()
}

/// The `did` of the bearer token a request carries.
fn did(sent: &Sent) -> Option<Id> {
    let token = sent.header("authorization")?.strip_prefix("Bearer ")?;
    let payload = token.split('.').nth(1)?;
    let claims: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    claims["did"].as_str()?.parse().ok()
}

impl Server {
    /// Serves every request `fake` is sent and has no script for.
    pub fn serve(&self, fake: &Fake) {
        let server = self.clone();
        fake.serve(move |sent| server.answer(sent));
        *self.fake.lock().unwrap() = Some(fake.clone());
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Runs `hook` before each request is answered, with no lock held, so
    /// that it may wait on a gate while other requests go through.
    pub fn hook(&self, hook: impl Fn(&Sent) + Send + Sync + 'static) {
        let fake = self.fake.lock().unwrap();
        fake.as_ref()
            .expect("the server serves a fake")
            .before(hook);
    }

    fn answer(&self, sent: &Sent) -> Scripted {
        let mut state = self.state();
        let (path, query) = sent.path().split_once('?').unwrap_or((sent.path(), ""));
        let path = path.trim_start_matches("/v1/").to_string();
        state.calls.push((sent.method, path.clone()));
        if state.unreachable.contains(&path) {
            let cause = crate::account_signin::http::Cause::not_connected("unreachable");
            return Err(crate::account_signin::http::Failure(cause));
        }
        let answer = state.route(sent, &path, query);
        if state.lose.remove(&path) || state.offline {
            return Err(crate::account_signin::http::Failure("answer lost".into()));
        }
        answer
    }
}

impl State {
    fn route(&mut self, sent: &Sent, path: &str, query: &str) -> Scripted {
        if let Some(answer) = self.issue(sent, path) {
            return answer;
        }
        let parts: Vec<&str> = path.split('/').collect();
        if let Some(answer) = self.part_object(sent, &parts, query) {
            return answer;
        }
        if let Some(answer) = self.storage_object(sent, &parts) {
            return answer;
        }
        if (sent.method, path) == (Method::Post, "device-tickets") {
            return self.device_ticket(sent);
        }
        if let Some(answer) = self.phone_side(sent, &parts) {
            return answer;
        }
        if let Some(answer) = self.message_without_token(sent, &parts) {
            return answer;
        }
        let Some(did) = did(sent) else {
            return refuse(ErrorCode::Unauthorized);
        };
        if self.deleted || self.gateway_unauthorized {
            return refuse(ErrorCode::Unauthorized);
        }
        if self.signed_out {
            return refuse(ErrorCode::SignedOut);
        }
        if self.removed.contains(&did) {
            return refuse(ErrorCode::DeviceRevoked);
        }
        if self.no_phones && parts.first() == Some(&"phone-pairings") {
            return refuse(ErrorCode::NotFound);
        }
        if let Some(answer) = self.desktop_side(sent, did, &parts) {
            return answer;
        }
        if let Some(answer) = self.message_with_token(sent, did, &parts, query) {
            return answer;
        }
        match (sent.method, parts.as_slice()) {
            (Method::Put, ["push", "registration"]) => {
                if self.registration_missing {
                    return refuse(ErrorCode::NotFound);
                }
                let registration = serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                self.registrations.insert(did, registration);
                json(
                    200,
                    &chord_account_wire::PushRegistered {
                        registered: self.now,
                        refresh_by: self.now + 86400,
                    },
                )
            }
            (Method::Delete, ["push", "registration"]) => {
                self.registrations.remove(&did);
                json(204, &())
            }
            (Method::Get, ["notifications", id]) => {
                match id.parse::<Id>().ok().and_then(|id| self.events.get(&id)) {
                    Some(event) => json(200, event),
                    None => refuse(ErrorCode::NotFound),
                }
            }
            (Method::Get, ["notifications"]) => {
                let after = query_value(query, "after");
                let mut notifications: Vec<_> = self
                    .events
                    .values()
                    .filter(|e| after.as_ref().is_none_or(|a| e.id.to_string() > *a))
                    .cloned()
                    .collect();
                notifications.sort_by_key(|e| e.id.to_string());
                let limit = if self.page == 0 {
                    chord_account_wire::NOTIFICATION_PAGE_EVENTS
                } else {
                    self.page
                };
                let next = (notifications.len() > limit).then(|| notifications[limit - 1].id);
                notifications.truncate(limit);
                json(
                    200,
                    &chord_account_wire::NotificationPage {
                        notifications,
                        next,
                    },
                )
            }
            (Method::Get, ["account", "keys"]) => match &self.keys {
                Some(keys) => {
                    let after: u32 = query_value(query, "after_epoch")
                        .and_then(|after| after.parse().ok())
                        .unwrap_or(0);
                    let mut keys = keys.clone();
                    keys.rotations
                        .retain(|statement| statement.to_epoch > after);
                    json(200, &keys)
                }
                None => refuse(ErrorCode::NoKeys),
            },
            (Method::Post, ["account", "keys", "rotate"]) => {
                let rotate: RotateKeys =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                self.rotate(did, rotate)
            }
            (Method::Get, ["devices", "me", "sealed-key"]) => match self.sealed.get(&did) {
                Some(sealed) => json(200, sealed),
                None => refuse(ErrorCode::NotFound),
            },
            (Method::Patch, ["devices", "me"]) => {
                let update: UpdateDevice =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                let Some(device) = self.devices.get_mut(&did) else {
                    return refuse(ErrorCode::DeviceRequired);
                };
                let relabelled = update.label.is_some();
                if let Some(label) = update.label {
                    device.label = label;
                }
                if update.chord_version.is_some()
                    || update.collects_messages.is_some()
                    || update.collects_parts.is_some()
                {
                    let computer = !matches!(device.platform, Platform::Android | Platform::Ios);
                    let messages = computer && update.collects_messages == Some(true);
                    device.collects_messages = messages;
                    device.collects_parts = messages && update.collects_parts == Some(true);
                }
                if let Some(version) = update.chord_version {
                    device.chord_version = version;
                }
                let device = device.clone();
                if relabelled {
                    self.relabelled(&did);
                }
                json(200, &device)
            }
            (Method::Patch, ["devices", id]) => {
                let update: UpdateDevice =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                if update.chord_version.is_some() {
                    return refuse(ErrorCode::BadRequest);
                }
                let Ok(id) = id.parse::<Id>() else {
                    return refuse(ErrorCode::NotFound);
                };
                let Some(device) = self.devices.get_mut(&id) else {
                    return refuse(ErrorCode::NotFound);
                };
                let relabelled = update.label.is_some();
                if let Some(label) = update.label {
                    device.label = label;
                }
                let device = device.clone();
                if relabelled {
                    self.relabelled(&id);
                }
                json(200, &device)
            }
            (Method::Get, ["pairings"]) => {
                let ids: Vec<Id> = self.pairings.keys().copied().collect();
                let pairings = ids
                    .iter()
                    .filter_map(|id| self.pairing(&id.to_string()))
                    .filter(|pairing| {
                        matches!(
                            pairing.state,
                            PairingState::Pending | PairingState::Answered
                        )
                    })
                    .map(|mut pairing| {
                        if pairing.joiner_device_id != did {
                            pairing.msg_b = None;
                            pairing.enc = None;
                            pairing.sealed = None;
                        }
                        pairing
                    })
                    .collect();
                json(200, &PairingList { pairings })
            }
            (Method::Put, ["account", "keys"]) => {
                if self.keys.is_some() {
                    return refuse(ErrorCode::KeysExist);
                }
                let create: CreateKeys =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                self.keys = Some(AccountKeys {
                    aspk: create.aspk,
                    keyring: create.keyring,
                    rotations: Vec::new(),
                });
                self.register(did, create.device)
            }
            (Method::Get, ["account"]) => {
                let storage_bytes: u64 = self
                    .transcripts
                    .values()
                    .filter(|t| t.removed_at.is_none())
                    .map(|t| t.bytes)
                    .sum();
                let limit = if self.storage_limit == 0 {
                    1 << 30
                } else {
                    self.storage_limit
                };
                let seg_limit = if self.segment_limit == 0 {
                    16 << 20
                } else {
                    self.segment_limit
                };
                json(
                    200,
                    &crate::account_crypto::wire::Account {
                        notifications: self.notifications.clone(),
                        messages: self.mailbox.capability(),
                        id: Id::from([1; 16]),
                        created: 1,
                        terms_version: "1".into(),
                        terms_accepted: 1,
                        usage: Usage {
                            storage_bytes,
                            devices: self.devices.len() as u32,
                            records: self.records.len() as u64,
                            ..Default::default()
                        },
                        limits: Limits {
                            storage_bytes: limit,
                            segment_bytes: seg_limit,
                            ..Default::default()
                        },
                        settings: self.settings.clone(),
                        feed: self.feed.len() as u64,
                    },
                )
            }
            (Method::Put, ["account", "settings"]) => {
                let settings: AccountSettings =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                self.settings = settings.clone();
                let feed = self.feed.len() as u64 + 1;
                self.push_raw(serde_json::json!({ "type": "account", "feed": feed }));
                json(200, &settings)
            }
            (Method::Post, ["account", "sign-out-everywhere"]) => {
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                let ids: Vec<Id> = self.devices.keys().copied().collect();
                let request: SignOutEverywhere = or_default(sent);
                if let Err(code) = self.take_removals(did, &ids, &request.removals) {
                    return refuse(code);
                }
                self.signed_out = true;
                self.removed.extend(ids);
                self.devices.clear();
                json(204, &())
            }
            (Method::Delete, ["account"]) => {
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                if self.sign_in_required {
                    return refuse(ErrorCode::SignInRequired);
                }
                self.deleted = true;
                self.keys = None;
                self.devices.clear();
                self.records.clear();
                json(204, &())
            }
            (Method::Post, ["account", "reset"]) => {
                self.resets += 1;
                self.keys = None;
                // The caller's device goes without the removed mark, so its
                // token still works.
                let ids: Vec<Id> = self
                    .devices
                    .keys()
                    .copied()
                    .filter(|id| *id != did)
                    .collect();
                self.removed.extend(ids);
                self.devices.clear();
                self.pairings.clear();
                json(204, &())
            }
            (Method::Post, ["devices"]) => {
                let request: RegisterDevice =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                self.register(did, request)
            }
            (Method::Get, ["devices", "removals"]) => {
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                let after: u32 = query_value(query, "after")
                    .and_then(|after| after.parse().ok())
                    .unwrap_or(0);
                let limit: usize = query_value(query, "limit")
                    .and_then(|limit| limit.parse().ok())
                    .unwrap_or(100)
                    .clamp(1, 100);
                let mut removals: Vec<RemovalStatement> = self
                    .removals
                    .iter()
                    .filter(|statement| statement.seq > after)
                    .take(limit + 1)
                    .cloned()
                    .collect();
                let next = (removals.len() > limit).then(|| {
                    removals.truncate(limit);
                    removals.last().map_or(after, |statement| statement.seq)
                });
                json(200, &RemovalPage { removals, next })
            }
            (Method::Get, ["relay"]) => {
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                match &self.relay {
                    Some(relay) => json(200, relay),
                    None => refuse(ErrorCode::NotFound),
                }
            }
            (Method::Get, ["devices"]) => {
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                let list = DeviceList {
                    devices: self.devices.values().cloned().collect(),
                    version: self.devices_version,
                    removals: self.removal_head(),
                };
                let mut body = serde_json::to_value(list).unwrap();
                if !self.legacy_rotations {
                    body["rotation_device_proof"] = true.into();
                }
                json(200, &body)
            }
            (Method::Delete, ["devices", "me"]) => {
                let request: RemoveDevice = or_default(sent);
                if let Err(code) = self.take_removals(did, &[did], request.removal.as_slice()) {
                    return refuse(code);
                }
                self.devices_version += 1;
                self.removed.insert(did);
                self.devices.remove(&did);
                json(204, &())
            }
            (Method::Delete, ["devices", id]) => {
                let id: Id = id.parse().unwrap();
                let listed = self.devices.contains_key(&id);
                let request: RemoveDevice = or_default(sent);
                // A device that is gone takes only a statement of its
                // removal.
                if !listed && (request.removal.is_none() || self.refuses_gone_removals) {
                    return refuse(ErrorCode::NotFound);
                }
                if let Err(code) = self.take_removals(did, &[id], request.removal.as_slice()) {
                    return refuse(code);
                }
                if listed {
                    self.devices_version += 1;
                    self.removed.insert(id);
                    self.devices.remove(&id);
                }
                json(204, &())
            }
            (Method::Post, ["pairings"]) => {
                let start: StartPairing =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                let pairing = Pairing {
                    id: start.pairing_id,
                    state: PairingState::Pending,
                    joiner_device_id: did,
                    platform: start.platform,
                    chord_version: start.chord_version,
                    msg_a: start.msg_a,
                    xwing: start.xwing,
                    created: self.now,
                    expires: self.now + PAIRING_LIFETIME,
                    approver_device_id: None,
                    msg_b: None,
                    enc: None,
                    sealed: None,
                };
                self.pairings.insert(pairing.id, pairing.clone());
                self.push_pairing(pairing.id);
                json(201, &pairing)
            }
            (Method::Get, ["pairings", id]) => {
                let Some(mut pairing) = self.pairing(id) else {
                    return refuse(ErrorCode::NotFound);
                };
                if pairing.joiner_device_id == did {
                    if let Some(tamper) = &mut self.tamper {
                        tamper(&mut pairing);
                    }
                } else {
                    pairing.msg_b = None;
                    pairing.enc = None;
                    pairing.sealed = None;
                }
                json(200, &pairing)
            }
            (Method::Post, ["pairings", id, action]) => self.move_pairing(sent, did, id, action),
            (Method::Put, ["records", kind, id]) => {
                let put: PutRecord = serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                self.write_record(did, kind, id, put)
            }
            (Method::Delete, ["records", kind, id]) => {
                let if_version = query_value(query, "if_version")
                    .and_then(|version| version.parse().ok())
                    .unwrap_or(0);
                self.delete_record(did, kind, id, if_version)
            }
            (Method::Get, ["records", kind, id]) => {
                match self.records.get(&(kind.to_string(), id.to_string())) {
                    Some(record) => json(200, record),
                    None => refuse(ErrorCode::NotFound),
                }
            }
            (Method::Get, ["records"]) => {
                let kind = query_value(query, "kind");
                self.listed.push(kind.clone());
                let records = self
                    .records
                    .values()
                    .filter(|record| kind.as_deref().is_none_or(|kind| record.kind == kind))
                    .cloned()
                    .collect();
                let next = kind
                    .filter(|kind| self.unending.contains(kind))
                    .map(|_| "more".to_string());
                json(
                    200,
                    &RecordPage {
                        records,
                        next,
                        feed: self.feed.len() as u64,
                    },
                )
            }
            (Method::Get, ["changes"]) => self.changes(query),
            (Method::Get, ["history"]) => json(200, &serde_json::json!({ "entries": [] })),
            (Method::Get, ["transcripts"]) => {
                let transcripts: Vec<Transcript> = self
                    .transcripts
                    .values()
                    .map(|t| t.to_wire(false))
                    .collect();
                json(
                    200,
                    &TranscriptPage {
                        transcripts,
                        next: None,
                    },
                )
            }
            (Method::Post, ["transcripts", "evict"]) => {
                let req: EvictTranscripts =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                let victims: Vec<Id> = self
                    .transcripts
                    .values()
                    .filter(|t| t.removed_at.is_none() && t.last_upload < req.older_than)
                    .map(|t| t.session_id)
                    .collect();
                let evicted = self.remove_transcripts(&victims);
                json(200, &EvictResult { evicted })
            }
            (Method::Get, ["transcripts", id]) => match id
                .parse::<Id>()
                .ok()
                .and_then(|id| self.transcripts.get(&id))
            {
                Some(t) => json(200, &t.to_wire(true)),
                None => refuse(ErrorCode::NotFound),
            },
            (Method::Delete, ["transcripts", id]) => {
                if self.fail_delete_transcript {
                    return refuse(ErrorCode::Internal);
                }
                match id.parse::<Id>() {
                    Ok(session) if self.transcripts.contains_key(&session) => {
                        self.remove_transcripts(&[session]);
                        json(204, &())
                    }
                    _ => refuse(ErrorCode::NotFound),
                }
            }
            (Method::Post, ["transcripts", id, "segments"]) => match id.parse::<Id>() {
                Ok(session) => {
                    let req: BeginSegment =
                        serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                    self.begin_segment(session, req)
                }
                Err(_) => refuse(ErrorCode::BadRequest),
            },
            (Method::Post, ["transcripts", id, "segments", seq, "commit"]) => {
                match (id.parse::<Id>(), seq.parse::<u32>()) {
                    (Ok(session), Ok(seq)) => self.commit_segment(session, seq),
                    _ => refuse(ErrorCode::BadRequest),
                }
            }
            (Method::Get, ["transcripts", id, "segments", seq]) => {
                match (id.parse::<Id>(), seq.parse::<u32>()) {
                    (Ok(session), Ok(seq)) => self.get_segment(session, seq),
                    _ => refuse(ErrorCode::BadRequest),
                }
            }
            (Method::Get, ["assets"]) => json(200, &serde_json::json!({ "assets": [] })),
            _ => refuse(ErrorCode::NotFound),
        }
    }

    fn storage_object(&mut self, sent: &Sent, parts: &[&str]) -> Option<Scripted> {
        let ["", "storage", id, life, seq] = parts else {
            return None;
        };
        let (Ok(session), Ok(life), Ok(seq)) =
            (id.parse::<Id>(), life.parse::<u64>(), seq.parse::<u32>())
        else {
            return Some(Ok((400, Vec::new())));
        };
        match sent.method {
            Method::Put => {
                let body = sent.body.clone().unwrap_or_default();
                self.objects.insert((session, life, seq), body);
                Some(Ok((200, Vec::new())))
            }
            Method::Get => match self.objects.get(&(session, life, seq)) {
                Some(bytes) => Some(Ok((200, bytes.clone()))),
                None => Some(Ok((404, Vec::new()))),
            },
            _ => Some(Ok((405, Vec::new()))),
        }
    }

    fn begin_segment(&mut self, session: Id, req: BeginSegment) -> Scripted {
        if self.fail_all_uploads {
            return refuse(ErrorCode::QuotaExceeded);
        }
        if self.fail_segment_seq == Some(req.seq) {
            self.fail_segment_seq = None;
            return refuse(ErrorCode::QuotaExceeded);
        }
        if let Some(retry) = self.rate_limit_segment.take() {
            let mut body = ErrorBody::new(ErrorCode::RateLimited, "");
            body.retry_after = Some(retry);
            return json(ErrorCode::RateLimited.status(), &body);
        }
        let seg_limit = if self.segment_limit == 0 {
            16 << 20
        } else {
            self.segment_limit
        };
        if req.seq == 0 || req.size == 0 || (req.more && !req.base) {
            return refuse(ErrorCode::BadRequest);
        }
        if req.size > seg_limit {
            return refuse(ErrorCode::TooLarge);
        }
        let entry = self
            .transcripts
            .entry(session)
            .or_insert_with(|| FakeTranscript::empty(session));
        if req.seq != entry.last + 1 {
            return refuse(ErrorCode::VersionConflict);
        }
        let life = entry.life;
        entry.begun = Some(req.clone());
        let url = format!("{}/storage/{session}/{life}/{}", super::BASE, req.seq);
        let headers = BTreeMap::from([("content-length".into(), req.size.to_string())]);
        json(
            200,
            &Upload {
                url,
                headers,
                expires: u64::MAX,
            },
        )
    }

    fn commit_segment(&mut self, session: Id, seq: u32) -> Scripted {
        let Some(t) = self.transcripts.get(&session).cloned() else {
            return refuse(ErrorCode::VersionConflict);
        };
        if let Some(existing) = t.segments.get(&seq) {
            if seq <= t.last {
                let _ = existing;
                return json(
                    200,
                    &CommitResult {
                        transcript: t.to_wire(false),
                        evicted: Vec::new(),
                    },
                );
            }
        }
        let Some(begun) = t.begun.clone().filter(|b| b.seq == seq) else {
            return refuse(ErrorCode::VersionConflict);
        };
        let Some(uploaded) = self.objects.get(&(session, t.life, seq)) else {
            return refuse(ErrorCode::BadRequest);
        };
        let actual_sha: [u8; 32] = {
            use sha2::{Digest, Sha256};
            Sha256::digest(uploaded).into()
        };
        if uploaded.len() as u64 != begun.size || actual_sha.as_slice() != begun.sha256.as_slice() {
            return refuse(ErrorCode::BadRequest);
        }
        let limit = if self.storage_limit == 0 {
            1 << 30
        } else {
            self.storage_limit
        };
        let now = self.now;
        let mut next = t;
        let was_removed = next.removed_at.is_some();
        next.last = seq;
        next.last_upload = now;
        next.removed_at = None;
        next.begun = None;
        next.segments.insert(
            seq,
            Segment {
                seq,
                size: begun.size,
                sha256: begun.sha256,
                epoch: begun.epoch,
                base: begun.base,
                more: begun.more,
                committed: now,
            },
        );
        match (begun.base, begun.more) {
            (true, true) => {
                next.open_base = Some(next.open_base.unwrap_or(seq));
                next.base_bytes += begun.size;
                next.bytes += begun.size;
            }
            (true, false) => {
                let start = next.open_base.unwrap_or(seq);
                let base_bytes = if next.open_base.is_some() {
                    next.base_bytes
                } else {
                    0
                };
                next.first = start;
                next.bytes = base_bytes + begun.size;
                next.open_base = None;
                next.base_bytes = 0;
                // Trim earlier segments and their objects.
                let old_seqs: Vec<u32> = next
                    .segments
                    .keys()
                    .copied()
                    .filter(|s| *s < start)
                    .collect();
                for old in old_seqs {
                    next.segments.remove(&old);
                    self.objects.remove(&(session, next.life, old));
                }
            }
            _ => {
                next.open_base = None;
                next.base_bytes = 0;
                next.bytes += begun.size;
            }
        }
        if next.bytes > limit {
            return refuse(ErrorCode::QuotaExceeded);
        }
        let wire = next.to_wire(false);
        self.transcripts.insert(session, next);
        if was_removed {
            let feed = self.feed.len() as u64 + 1;
            self.push_raw(serde_json::json!({
                "type": "transcript", "feed": feed, "session_id": session, "removed": false
            }));
        }
        // Evict oldest other streams if total storage exceeds limit.
        let total: u64 = self
            .transcripts
            .values()
            .filter(|t| t.removed_at.is_none())
            .map(|t| t.bytes)
            .sum();
        let evicted = if total > limit {
            let excess = total - limit;
            let mut candidates: Vec<(u64, Id, u64)> = self
                .transcripts
                .values()
                .filter(|t| t.session_id != session && t.removed_at.is_none() && t.bytes > 0)
                .map(|t| (t.last_upload, t.session_id, t.bytes))
                .collect();
            candidates.sort();
            let mut freed = 0u64;
            let mut victims = Vec::new();
            for (_, id, bytes) in candidates {
                if freed >= excess {
                    break;
                }
                freed += bytes;
                victims.push(id);
            }
            self.remove_transcripts(&victims)
        } else {
            Vec::new()
        };
        json(
            200,
            &CommitResult {
                transcript: wire,
                evicted,
            },
        )
    }

    fn get_segment(&self, session: Id, seq: u32) -> Scripted {
        let Some(t) = self.transcripts.get(&session) else {
            return refuse(ErrorCode::NotFound);
        };
        if t.removed_at.is_some() || seq < t.first || seq > t.last || !t.segments.contains_key(&seq)
        {
            return refuse(ErrorCode::NotFound);
        }
        json(
            200,
            &Download {
                url: format!("{}/storage/{session}/{}/{seq}", super::BASE, t.life),
                expires: u64::MAX,
            },
        )
    }

    fn remove_transcripts(&mut self, sessions: &[Id]) -> Vec<Id> {
        let now = self.now;
        let mut removed = Vec::new();
        for &session in sessions {
            if let Some(t) = self.transcripts.get_mut(&session) {
                if t.removed_at.is_some() {
                    continue;
                }
                let old_life = t.life;
                let seqs: Vec<u32> = t.segments.keys().copied().collect();
                for seq in seqs {
                    self.objects.remove(&(session, old_life, seq));
                }
                t.life += 1;
                t.first = 1;
                t.last = 0;
                t.bytes = 0;
                t.removed_at = Some(now);
                t.open_base = None;
                t.base_bytes = 0;
                t.begun = None;
                t.segments.clear();
                let feed = self.feed.len() as u64 + 1;
                self.push_raw(serde_json::json!({
                    "type": "transcript", "feed": feed, "session_id": session, "removed": true
                }));
                removed.push(session);
            }
        }
        removed
    }

    /// A pairing as it reads now, expired once its time has passed.
    fn pairing(&self, id: &str) -> Option<Pairing> {
        let mut pairing = self.pairings.get(&id.parse().ok()?)?.clone();
        let open = matches!(
            pairing.state,
            PairingState::Pending | PairingState::Answered
        );
        if open && self.now >= pairing.expires {
            pairing.state = PairingState::Expired;
        }
        Some(pairing)
    }

    fn move_pairing(&mut self, sent: &Sent, did: Id, id: &str, action: &str) -> Scripted {
        let Some(mut pairing) = self.pairing(id) else {
            return refuse(ErrorCode::NotFound);
        };
        let registered = self.devices.contains_key(&did);
        match (action, pairing.state) {
            ("answer", PairingState::Pending) if registered => {
                let answer: AnswerPairing =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                pairing.state = PairingState::Answered;
                pairing.approver_device_id = Some(did);
                pairing.msg_b = Some(answer.msg_b);
                pairing.enc = Some(answer.enc);
                pairing.sealed = Some(answer.sealed);
            }
            ("decline", PairingState::Pending | PairingState::Answered) if registered => {
                let request: DeclinePairing = or_default(sent);
                let joiner = [pairing.joiner_device_id];
                if let Err(code) = self.take_removals(did, &joiner, request.removal.as_slice()) {
                    return refuse(code);
                }
                pairing.state = PairingState::Declined;
                self.removed.insert(pairing.joiner_device_id);
                if self.devices.remove(&pairing.joiner_device_id).is_some() {
                    self.devices_version += 1;
                }
            }
            ("finish", PairingState::Answered) if did == pairing.joiner_device_id => {
                let finish: FinishPairing =
                    serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
                pairing.state = match finish.outcome {
                    PairingOutcome::Joined if registered => PairingState::Joined,
                    PairingOutcome::Mismatch => PairingState::Mismatch,
                    _ => return refuse(ErrorCode::PairingClosed),
                };
            }
            ("answer" | "decline", _) if !registered => return refuse(ErrorCode::DeviceRequired),
            _ => return refuse(ErrorCode::PairingClosed),
        }
        self.pairings.insert(pairing.id, pairing.clone());
        self.push_pairing(pairing.id);
        let mut shown = pairing;
        if shown.joiner_device_id != did {
            shown.msg_b = None;
            shown.enc = None;
            shown.sealed = None;
        }
        json(200, &shown)
    }

    fn register(&mut self, did: Id, request: RegisterDevice) -> Scripted {
        let Some(keys) = &self.keys else {
            return refuse(ErrorCode::NoKeys);
        };
        let account = request.certificate.account_id;
        if request.certificate.device_id != did
            || verify_certificate(&keys.aspk, &account, &did, &request.certificate).is_err()
        {
            return refuse(ErrorCode::BadRequest);
        }
        let device = Device {
            id: did,
            certificate: request.certificate,
            platform: request.platform,
            chord_version: request.chord_version,
            label: request.label,
            registered: self.now,
            last_seen: self.now,
            current: true,
            added_by: None,
            collects_messages: request.collects_messages,
            collects_parts: request.collects_messages && request.collects_parts,
        };
        self.devices.insert(did, device.clone());
        self.devices_version += 1;
        json(201, &device)
    }

    /// The account the devices' certificates name.
    fn account(&self) -> Option<Id> {
        let device = self.devices.values().next()?;
        Some(device.certificate.account_id)
    }

    /// The head of the log of signed removals.
    pub fn removal_head(&self) -> RemovalHead {
        match (self.removals.last(), self.account()) {
            (Some(last), Some(account)) => last.head(statement_hash(&account, last)),
            _ => RemovalHead::EMPTY,
        }
    }

    /// Adds the `statements` a request by `by` carries to the log, when it
    /// carries any, checked as the API checks them: one for each of
    /// `removing`, made and signed by `by`, each continuing the log.
    fn take_removals(
        &mut self,
        by: Id,
        removing: &[Id],
        statements: &[RemovalStatement],
    ) -> Result<(), ErrorCode> {
        if statements.is_empty() {
            return Ok(());
        }
        let named: BTreeSet<Id> = statements.iter().map(|s| s.removed).collect();
        if named != removing.iter().copied().collect() {
            return Err(ErrorCode::DevicesChanged);
        }
        let certificate = match self.devices.get(&by) {
            Some(device) => device.certificate.clone(),
            None => return Err(ErrorCode::DeviceRevoked),
        };
        let account = certificate.account_id;
        let mut head = self.removal_head();
        let mut taken = Vec::new();
        for statement in statements {
            if !statement.follows(&head) {
                return Err(ErrorCode::DevicesChanged);
            }
            let bytes = statement.signing_bytes(&account);
            if statement.by != by
                || verify_hybrid(&certificate.dsk, &bytes, &statement.signature).is_err()
            {
                return Err(ErrorCode::BadRequest);
            }
            head = statement.head(statement_hash(&account, statement));
            let mut kept = statement.clone();
            kept.by_certificate = Some(certificate.clone());
            taken.push(kept);
        }
        self.removals.extend(taken);
        Ok(())
    }

    fn push_pairing(&mut self, pairing: Id) {
        let feed = self.feed.len() as u64 + 1;
        self.push_raw(serde_json::json!({
            "type": "pairing", "feed": feed, "pairing_id": pairing
        }));
    }

    /// A new account key, checked as the API checks it: counted against
    /// the hourly limit first, then the devices version and the epoch
    /// against the ones held, the statement against the ASPK held, every
    /// new certificate against the new ASPK and a device of the account,
    /// and every sealed key against a device kept. Devices left out are
    /// removed.
    fn rotate(&mut self, did: Id, rotate: RotateKeys) -> Scripted {
        let hour = self.now / 3600;
        let asked = self.rotations.entry(hour).or_default();
        if *asked >= ROTATIONS_PER_HOUR {
            let mut body = ErrorBody::new(ErrorCode::RateLimited, "");
            body.retry_after = Some((hour + 1) * 3600 - self.now);
            return json(ErrorCode::RateLimited.status(), &body);
        }
        *asked += 1;
        let Some(keys) = self.keys.clone() else {
            return refuse(ErrorCode::NoKeys);
        };
        let statement = &rotate.statement;
        if rotate.devices_version != self.devices_version
            || statement.from_epoch != keys.keyring.latest
            || rotate.certificates.len() > self.devices.len()
        {
            return refuse(ErrorCode::DevicesChanged);
        }
        let signed = verify_hybrid(&keys.aspk, &statement.signing_bytes(), &statement.signature);
        if signed.is_err()
            || statement.to_epoch != statement.from_epoch + 1
            || rotate.keyring.latest != statement.to_epoch
        {
            return refuse(ErrorCode::BadRequest);
        }
        let account = statement.account_id;
        for certificate in &rotate.certificates {
            let id = certificate.device_id;
            if verify_certificate(&statement.aspk, &account, &id, certificate).is_err() {
                return refuse(ErrorCode::BadRequest);
            }
        }
        if !self.devices.contains_key(&did) {
            return refuse(ErrorCode::DeviceRevoked);
        }
        if let Some(proof) = &statement.device_proof {
            let known = [(did, self.devices[&did].certificate.dsk.clone())].into();
            if proof.device_id != did
                || statement
                    .verify_device(&known, &Default::default())
                    .is_err()
            {
                return refuse(ErrorCode::BadRequest);
            }
        }
        let mut kept = BTreeSet::new();
        for certificate in &rotate.certificates {
            let Some(device) = self.devices.get(&certificate.device_id) else {
                return refuse(ErrorCode::DevicesChanged);
            };
            if device.certificate.dsk != certificate.dsk
                || device.certificate.dxk != certificate.dxk
                || !kept.insert(certificate.device_id)
            {
                return refuse(ErrorCode::BadRequest);
            }
        }
        if !kept.contains(&did) {
            return refuse(ErrorCode::BadRequest);
        }
        let mut sealed_to = BTreeSet::new();
        for sealed in &rotate.sealed {
            if !kept.contains(&sealed.device_id)
                || !sealed_to.insert(sealed.device_id)
                || sealed.key.epoch != statement.to_epoch
            {
                return refuse(ErrorCode::BadRequest);
            }
        }
        if kept.iter().any(|id| *id != did && !sealed_to.contains(id)) {
            return refuse(ErrorCode::BadRequest);
        }
        let gone: Vec<Id> = self
            .devices
            .keys()
            .copied()
            .filter(|id| !kept.contains(id))
            .collect();
        for id in gone {
            self.devices.remove(&id);
            self.removed.insert(id);
        }
        for certificate in rotate.certificates {
            if let Some(device) = self.devices.get_mut(&certificate.device_id) {
                device.certificate = certificate;
            }
        }
        for sealed in rotate.sealed {
            self.sealed.insert(sealed.device_id, sealed.key);
        }
        let mut rotations = keys.rotations;
        rotations.push(rotate.statement.clone());
        self.keys = Some(AccountKeys {
            aspk: rotate.statement.aspk.clone(),
            keyring: rotate.keyring.clone(),
            rotations,
        });
        self.devices_version += 1;
        let feed = self.feed.len() as u64 + 1;
        let epoch = rotate.statement.to_epoch;
        self.push_raw(serde_json::json!({"type": "keys", "feed": feed, "epoch": epoch}));
        json(
            200,
            &AccountKeys {
                aspk: rotate.statement.aspk.clone(),
                keyring: rotate.keyring,
                rotations: vec![rotate.statement],
            },
        )
    }
}

/// Holds the first request `matches` picks until released or the gate is
/// dropped, with no lock held, so that another thread can go on meanwhile.
/// A request held when the gate is dropped, as when a test ends, goes on.
pub struct Gate {
    reached: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
}

impl Gate {
    pub fn on(server: &Server, matches: impl Fn(&Sent) -> bool + Send + Sync + 'static) -> Gate {
        let (reach, reached) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(Some((reach, released)));
        server.hook(move |sent| {
            if matches(sent) {
                let taken = held.lock().unwrap().take();
                if let Some((reach, released)) = taken {
                    let _ = reach.send(());
                    let _ = released.recv();
                }
            }
        });
        Gate { reached, release }
    }

    /// Waits for a request to reach the gate, failing the test when none
    /// has within a minute, so a request that is never sent fails it
    /// rather than hanging the run.
    pub fn reached(&self) {
        if self
            .reached
            .recv_timeout(std::time::Duration::from_secs(60))
            .is_err()
        {
            panic!("no request reached the gate within a minute");
        }
    }

    pub fn release(&self) {
        self.release.send(()).unwrap();
    }
}
