// What the host's tests share: an account, its machines certified under one
// ASPK, the device list that shows them, a removal one of them signs, and
// the `open` a client starts a session with.

use std::time::Instant;

use crate::account_crypto::device::{certify, DeviceKeys};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::relay::{open, ProtocolRange, SessionEnds};
use crate::account_crypto::removals::sign_removal;
use crate::account_crypto::wire::{
    Device, DeviceCertificate, DeviceList, FrameKind, Id, Platform, Purpose, RemovalHead,
    RemovalStatement, Topic,
};
use crate::account_crypto::AccountSigningKey;
use crate::relay::session::{handshake_frame, Opening};

/// The wall clock the certificates are made at.
pub(crate) const UNIX: u64 = 1_800_000_000;

pub(crate) fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

pub(crate) fn account() -> Id {
    id(0xa0)
}

pub(crate) fn ask(seed: u8) -> AccountSigningKey {
    AccountKey::from_bytes(&mut [seed; 16])
        .derive(&account())
        .ask
}

pub(crate) struct Machine {
    pub(crate) id: Id,
    pub(crate) keys: DeviceKeys,
    pub(crate) certificate: DeviceCertificate,
}

pub(crate) fn machine(byte: u8, ask: &AccountSigningKey) -> Machine {
    machine_with_keys(byte, ask, DeviceKeys::generate())
}

pub(crate) fn machine_with_keys(byte: u8, ask: &AccountSigningKey, keys: DeviceKeys) -> Machine {
    let certificate = certify(
        ask,
        &account(),
        &id(byte),
        &keys.dsk_public(),
        &keys.dxk_public(),
        UNIX,
    );
    Machine {
        id: id(byte),
        keys,
        certificate,
    }
}

pub(crate) fn listed(machines: &[&Machine]) -> DeviceList {
    DeviceList {
        rotation_device_proof: None,
        devices: machines
            .iter()
            .map(|m| Device {
                id: m.id,
                certificate: m.certificate.clone(),
                platform: Platform::Linux,
                chord_version: "1.0.0".into(),
                label: Default::default(),
                registered: UNIX,
                last_seen: UNIX,
                current: false,
                added_by: None,
                collects_messages: false,
                collects_parts: false,
            })
            .collect(),
        version: 1,
        removals: RemovalHead::EMPTY,
    }
}

/// The first removal of the log: `remover` removes `removed`.
pub(crate) fn removal(remover: &Machine, removed: &Id) -> RemovalStatement {
    let mut statement = sign_removal(
        &remover.keys,
        &account(),
        &RemovalHead::EMPTY,
        removed,
        &remover.id,
        UNIX,
    );
    statement.by_certificate = Some(remover.certificate.clone());
    statement
}

pub(crate) fn to_host(from: &Machine, host: &Machine) -> Topic {
    Topic::Device {
        account: account(),
        to: host.id,
        from: from.id,
    }
}

/// The client's `open` to the host at the wall clock's `unix` seconds,
/// with what it finishes the handshake with.
pub(crate) fn opening(
    client: &Machine,
    host: &Machine,
    session: Id,
    t0: Instant,
    unix: u64,
    range: ProtocolRange,
) -> (Opening, Vec<u8>) {
    opening_for(client, host, session, t0, unix, range, Purpose::Session)
}

/// [`opening`] for a session of `purpose`.
pub(crate) fn opening_for(
    client: &Machine,
    host: &Machine,
    session: Id,
    t0: Instant,
    unix: u64,
    range: ProtocolRange,
    purpose: Purpose,
) -> (Opening, Vec<u8>) {
    let ends = SessionEnds {
        account: account(),
        client: client.id,
        host: host.id,
        session,
    };
    let (pending, body) = open(
        &client.keys,
        &ends,
        &host.keys.dxk_public(),
        unix,
        purpose,
        range,
    )
    .unwrap();
    (
        Opening::new(pending, t0),
        handshake_frame(FrameKind::Open, session, &body),
    )
}

/// The answer to GET /v1/relay and the number of reads.
pub(crate) struct Address(std::sync::Mutex<(Option<u16>, usize)>);

impl Address {
    pub fn new(port: u16) -> Self {
        Self(std::sync::Mutex::new((Some(port), 0)))
    }
    pub fn set(&self, port: Option<u16>) {
        self.0.lock().unwrap().0 = port;
    }
    pub fn read(&self) -> Result<u16, super::Unready> {
        let mut state = self.0.lock().unwrap();
        state.1 += 1;
        state
            .0
            .ok_or_else(|| super::Unready::Failed("relay lookup unavailable".into()))
    }
    pub fn calls(&self) -> usize {
        self.0.lock().unwrap().1
    }
}
