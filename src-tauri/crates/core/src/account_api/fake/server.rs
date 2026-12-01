//! A stand-in for the account's API that keeps state: the keys, the
//! devices, the marks removed devices leave, and pairings, with the moves
//! between their states the design allows. Every machine of a test sends
//! to the one server through the same [`Fake`], and is told apart by the
//! `did` of its token.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Serialize;

use super::{Fake, Scripted, Sent};
use crate::account_crypto::device::verify_certificate;
use crate::account_crypto::wire::{
    AccountKeys, AnswerPairing, CreateKeys, Device, DeviceList, ErrorBody, ErrorCode,
    FinishPairing, Id, Pairing, PairingOutcome, PairingState, RegisterDevice, StartPairing,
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
        let path = sent
            .path()
            .split('?')
            .next()
            .unwrap()
            .trim_start_matches("/v1/")
            .to_string();
        state.calls.push((sent.method, path.clone()));
        let answer = state.route(sent, &path);
        if state.lose.remove(&path) {
            return Err(crate::account_signin::http::Failure("answer lost".into()));
        }
        answer
    }
}

impl State {
    fn route(&mut self, sent: &Sent, path: &str) -> Scripted {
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
