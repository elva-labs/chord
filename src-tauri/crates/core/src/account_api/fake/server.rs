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
use crate::account_crypto::wire::{
    AccountKeys, AnswerPairing, CreateKeys, Device, DeviceList, ErrorBody, ErrorCode,
    FinishPairing, Id, Pairing, PairingList, PairingOutcome, PairingState, PutRecord, Record,
    RecordPage, RegisterDevice, RotateKeys, SealedAccountKey, StartPairing, UpdateDevice,
    WriteResult, TOMBSTONE_BYTES,
};
use crate::account_signin::http::Method;

/// How long a pairing lives, in seconds.
pub(crate) const PAIRING_LIFETIME: u64 = 600;

/// Changes a pairing as the joining machine reads it.
pub(crate) type Tamper = Box<dyn FnMut(&mut Pairing) + Send>;

#[derive(Default)]
pub(crate) struct State {
    pub keys: Option<AccountKeys>,
    pub devices: BTreeMap<Id, Device>,
    pub removed: BTreeSet<Id>,
    pub pairings: BTreeMap<Id, Pairing>,
    /// Seconds since the Unix epoch, as the server's clock reads.
    pub now: u64,
    pub resets: u32,
    /// Every request, as method and path, in order.
    pub calls: Vec<(Method, String)>,
    /// Applied to each pairing the joining machine reads.
    pub tamper: Option<Tamper>,
    /// Paths whose next request is applied and its answer lost.
    pub lose: BTreeSet<String>,
    /// Records by kind and id.
    pub records: BTreeMap<(String, String), Record>,
    /// The change feed, from position 1.
    pub feed: Vec<FeedItem>,
    /// Changes answered per page of the feed.
    pub page: usize,
    /// Moves each time a device registers or is removed, and at each
    /// rotation.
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
    /// Who signs in at the issuer.
    pub issuer: super::issuer::Issuer,
    /// Deleting the account is refused as needing a recent sign-in.
    pub sign_in_required: bool,
}

/// Rotations an account may ask for in an hour, as the API's default.
pub(crate) const ROTATIONS_PER_HOUR: u64 = 5;

/// One change in the fake feed: a record, answered in its current form, or
/// a change answered as written.
#[derive(Debug, Clone)]
pub(crate) enum FeedItem {
    Record(String, String),
    Raw(serde_json::Value),
}

/// The largest body a record holds.
const MOST_BODY: usize = 256 * 1024;

impl State {
    /// Adds a change to the feed, answered as written, and answers its
    /// position.
    pub(crate) fn push_raw(&mut self, change: serde_json::Value) -> u64 {
        self.feed.push(FeedItem::Raw(change));
        self.feed.len() as u64
    }

    /// Puts a record in place as it is, with a change on the feed.
    pub(crate) fn put_raw(&mut self, record: Record) {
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
                "more": end < self.feed.len(),
            }),
        )
    }
}

/// The value of `name` in a query string.
fn query_value(query: &str, name: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

#[derive(Clone, Default)]
pub(crate) struct Server {
    pub state: Arc<Mutex<State>>,
    fake: Arc<Mutex<Option<Fake>>>,
}

fn json(status: u16, body: &impl Serialize) -> Scripted {
    Ok((status, serde_json::to_vec(body).unwrap()))
}

fn refuse(code: ErrorCode) -> Scripted {
    json(code.status(), &ErrorBody::new(code, ""))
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
    pub(crate) fn serve(&self, fake: &Fake) {
        let server = self.clone();
        fake.serve(move |sent| server.answer(sent));
        *self.fake.lock().unwrap() = Some(fake.clone());
    }

    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Runs `hook` before each request is answered, with no lock held, so
    /// that it may wait on a gate while other requests go through.
    pub(crate) fn hook(&self, hook: impl Fn(&Sent) + Send + Sync + 'static) {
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
        let answer = state.route(sent, &path, query);
        if state.lose.remove(&path) {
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
        let Some(did) = did(sent) else {
            return refuse(ErrorCode::Unauthorized);
        };
        if self.deleted {
            return refuse(ErrorCode::Unauthorized);
        }
        if self.signed_out {
            return refuse(ErrorCode::SignedOut);
        }
        if self.removed.contains(&did) {
            return refuse(ErrorCode::DeviceRevoked);
        }
        let parts: Vec<&str> = path.split('/').collect();
        match (sent.method, parts.as_slice()) {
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
                if let Some(label) = update.label {
                    device.label = label;
                }
                if let Some(version) = update.chord_version {
                    device.chord_version = version;
                }
                json(200, &device.clone())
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
            (Method::Get, ["account"]) => json(
                200,
                &crate::account_crypto::wire::Account {
                    id: Id::from([1; 16]),
                    created: 1,
                    terms_version: "1".into(),
                    terms_accepted: 1,
                    usage: Default::default(),
                    limits: Default::default(),
                    settings: Default::default(),
                    feed: self.feed.len() as u64,
                },
            ),
            (Method::Post, ["account", "sign-out-everywhere"]) => {
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                self.signed_out = true;
                let ids: Vec<Id> = self.devices.keys().copied().collect();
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
            (Method::Get, ["devices"]) => {
                if !self.devices.contains_key(&did) {
                    return refuse(ErrorCode::DeviceRequired);
                }
                json(
                    200,
                    &DeviceList {
                        devices: self.devices.values().cloned().collect(),
                        version: self.devices_version,
                    },
                )
            }
            (Method::Delete, ["devices", "me"]) => {
                self.devices_version += 1;
                self.removed.insert(did);
                self.devices.remove(&did);
                json(204, &())
            }
            (Method::Delete, ["devices", id]) => {
                let id: Id = id.parse().unwrap();
                self.devices_version += 1;
                self.removed.insert(id);
                match self.devices.remove(&id) {
                    Some(_) => json(204, &()),
                    None => refuse(ErrorCode::NotFound),
                }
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
                let records = self
                    .records
                    .values()
                    .filter(|record| kind.as_deref().is_none_or(|kind| record.kind == kind))
                    .cloned()
                    .collect();
                json(
                    200,
                    &RecordPage {
                        records,
                        next: None,
                        feed: self.feed.len() as u64,
                    },
                )
            }
            (Method::Get, ["changes"]) => self.changes(query),
            (Method::Get, ["history"]) => json(200, &serde_json::json!({ "entries": [] })),
            (Method::Get, ["transcripts"]) => json(200, &serde_json::json!({ "transcripts": [] })),
            (Method::Get, ["assets"]) => json(200, &serde_json::json!({ "assets": [] })),
            _ => refuse(ErrorCode::NotFound),
        }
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
        };
        self.devices.insert(did, device.clone());
        self.devices_version += 1;
        json(201, &device)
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

/// Holds the first request `matches` picks until released, with no lock
/// held, so that another thread can go on meanwhile.
pub(crate) struct Gate {
    reached: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
}

impl Gate {
    pub(crate) fn on(
        server: &Server,
        matches: impl Fn(&Sent) -> bool + Send + Sync + 'static,
    ) -> Gate {
        let (reach, reached) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(Some((reach, released)));
        server.hook(move |sent| {
            if matches(sent) {
                let taken = held.lock().unwrap().take();
                if let Some((reach, released)) = taken {
                    reach.send(()).unwrap();
                    released.recv().unwrap();
                }
            }
        });
        Gate { reached, release }
    }

    pub(crate) fn reached(&self) {
        self.reached.recv().unwrap();
    }

    pub(crate) fn release(&self) {
        self.release.send(()).unwrap();
    }
}
