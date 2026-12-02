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
use crate::account_crypto::wire::{
    AccountKeys, AnswerPairing, CreateKeys, Device, DeviceList, ErrorBody, ErrorCode,
    FinishPairing, Id, Pairing, PairingOutcome, PairingState, PutRecord, Record, RecordPage,
    RegisterDevice, StartPairing, WriteResult,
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
}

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
        let Some(did) = did(sent) else {
            return refuse(ErrorCode::Unauthorized);
        };
        if self.removed.contains(&did) {
            return refuse(ErrorCode::DeviceRevoked);
        }
        let parts: Vec<&str> = path.split('/').collect();
        match (sent.method, parts.as_slice()) {
            (Method::Get, ["account", "keys"]) => match &self.keys {
                Some(keys) => json(200, keys),
                None => refuse(ErrorCode::NoKeys),
            },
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
                        version: 1,
                    },
                )
            }
            (Method::Delete, ["devices", "me"]) => {
                self.removed.insert(did);
                self.devices.remove(&did);
                json(204, &())
            }
            (Method::Delete, ["devices", id]) => {
                let id: Id = id.parse().unwrap();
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
                    created: self.now,
                    expires: self.now + PAIRING_LIFETIME,
                    approver_device_id: None,
                    msg_b: None,
                    sealed: None,
                };
                self.pairings.insert(pairing.id, pairing.clone());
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
                pairing.sealed = Some(answer.sealed);
            }
            ("decline", PairingState::Pending | PairingState::Answered) if registered => {
                pairing.state = PairingState::Declined;
                self.removed.insert(pairing.joiner_device_id);
                self.devices.remove(&pairing.joiner_device_id);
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
        let mut shown = pairing;
        if shown.joiner_device_id != did {
            shown.msg_b = None;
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
        json(201, &device)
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
