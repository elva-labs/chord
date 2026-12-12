// The relay's handshake, sealing and `here`, and their pinned vectors.

use serde_json::{json, Value};

use super::super::relay::{
    accept, accept_with, open, open_with, sign_here, sign_here_with, verify_here, Here, Opened,
    ProtocolRange, Role, SessionEnds, CLOCK_SKEW_SECONDS, OPEN_BODY_BYTES,
};
use super::super::wire::{
    here_flags, FrameHeader, FrameKind, Purpose, RemovalHead, FRAME_HEADER_BYTES,
};
use super::{device_keys, fill, fixed, flip_each_bit, h, id, signing_key_json, unhex};
use super::{DeviceKeys, Error, Id};
use crate::relay::records::{data_plaintext, Incoming, Outgoing, Unpacker};

const TIME: u64 = 1_800_000_000;
const CLIENT_SEED: u8 = 0x0d;
const HOST_SEED: u8 = 0x0e;

fn client_id() -> Id {
    id(0xd1)
}

fn host_id() -> Id {
    id(0xd2)
}

fn ends() -> SessionEnds {
    SessionEnds {
        account: super::account(),
        client: client_id(),
        host: host_id(),
        session: id(0x55),
    }
}

const CLIENT_RANGE: ProtocolRange = ProtocolRange {
    oldest: 1,
    newest: 1,
};
const HOST_RANGE: ProtocolRange = ProtocolRange {
    oldest: 1,
    newest: 2,
};

fn data_header(counter: u64) -> FrameHeader {
    FrameHeader {
        kind: FrameKind::Data,
        session: ends().session,
        counter,
    }
}

/// A whole handshake between fresh keys, returning both sides' keys.
fn handshake(
    client: &DeviceKeys,
    host: &DeviceKeys,
) -> (
    super::super::relay::SessionKeys,
    super::super::relay::SessionKeys,
) {
    let (pending, body) = open(
        client,
        &ends(),
        &host.dxk_public(),
        TIME,
        Purpose::Session,
        CLIENT_RANGE,
    )
    .unwrap();
    let (host_keys, opened, answer) = accept(
        host,
        &ends(),
        &client.dsk_public(),
        &body,
        TIME + 5,
        HOST_RANGE,
        "1.0.0",
    )
    .unwrap();
    assert_eq!(
        opened,
        Opened {
            time: TIME,
            purpose: Purpose::Session,
            protocol: CLIENT_RANGE,
        }
    );
    let (client_keys, accepted) = pending.finish(&host.dsk_public(), &answer).unwrap();
    assert_eq!(accepted.protocol, HOST_RANGE);
    assert_eq!(accepted.chord_version, "1.0.0");
    (client_keys, host_keys)
}

#[test]
fn a_handshake_gives_both_sides_the_same_two_keys() {
    let (client, host) = (device_keys(CLIENT_SEED), device_keys(HOST_SEED));
    let (client_keys, host_keys) = handshake(&client, &host);
    assert_eq!(client_keys.role(), Role::Client);
    assert_eq!(host_keys.role(), Role::Host);
    assert_eq!(client_keys.key_bytes(), host_keys.key_bytes());
    let (to_host, to_client) = client_keys.key_bytes();
    assert_ne!(to_host, to_client);

    // Each direction opens on the other side and only there.
    let header = data_header(1);
    let sealed = client_keys.seal(&header, b"to the host");
    assert_eq!(
        &host_keys.open(&header, &sealed).unwrap()[..],
        b"to the host"
    );
    assert_eq!(client_keys.open(&header, &sealed), Err(Error::Open));
    let sealed = host_keys.seal(&header, b"to the client");
    assert_eq!(
        &client_keys.open(&header, &sealed).unwrap()[..],
        b"to the client"
    );
    assert_eq!(host_keys.open(&header, &sealed), Err(Error::Open));

    // A second handshake between the same devices gives other keys.
    let (again, _) = handshake(&client, &host);
    assert_ne!(again.key_bytes(), client_keys.key_bytes());
}

#[test]
fn a_sealed_frame_is_bound_to_its_header_and_its_ends() {
    let (client, host) = (device_keys(CLIENT_SEED), device_keys(HOST_SEED));
    let (client_keys, host_keys) = handshake(&client, &host);
    let header = data_header(7);
    let sealed = client_keys.seal(&header, b"records");
    assert_eq!(sealed.len(), b"records".len() + 16);

    // Another counter, kind or session in the header does not open.
    for other in [
        data_header(8),
        FrameHeader {
            kind: FrameKind::Close,
            ..header
        },
        FrameHeader {
            session: id(0x56),
            ..header
        },
    ] {
        assert_eq!(host_keys.open(&other, &sealed), Err(Error::Open));
    }
    flip_each_bit(&sealed, |changed| {
        assert_eq!(host_keys.open(&header, changed), Err(Error::Open));
    });
}

#[test]
fn an_open_is_refused_when_anything_in_it_is_wrong() {
    let (client, host) = (device_keys(CLIENT_SEED), device_keys(HOST_SEED));
    let (_, body) = open(
        &client,
        &ends(),
        &host.dxk_public(),
        TIME,
        Purpose::Session,
        CLIENT_RANGE,
    )
    .unwrap();
    assert_eq!(body.len(), OPEN_BODY_BYTES);
    assert_eq!(FRAME_HEADER_BYTES + body.len(), 5752);
    let try_accept = |ends: &SessionEnds, dsk: &DeviceKeys, body: &[u8], now: u64| {
        accept(
            &host,
            ends,
            &dsk.dsk_public(),
            body,
            now,
            HOST_RANGE,
            "1.0.0",
        )
        .map(|_| ())
    };
    assert_eq!(try_accept(&ends(), &client, &body, TIME), Ok(()));

    // Signed by another device, or for other ends.
    let other = device_keys(0x0f);
    assert_eq!(
        try_accept(&ends(), &other, &body, TIME),
        Err(Error::Signature)
    );
    for changed in [
        SessionEnds {
            session: id(0x56),
            ..ends()
        },
        SessionEnds {
            host: id(0xd3),
            ..ends()
        },
        SessionEnds {
            client: id(0xd3),
            ..ends()
        },
        SessionEnds {
            account: id(0xa1),
            ..ends()
        },
    ] {
        assert_eq!(
            try_accept(&changed, &client, &body, TIME),
            Err(Error::Signature)
        );
    }

    // A time more than two minutes either side of the host's clock.
    assert_eq!(
        try_accept(&ends(), &client, &body, TIME + CLOCK_SKEW_SECONDS),
        Ok(())
    );
    assert_eq!(
        try_accept(&ends(), &client, &body, TIME + CLOCK_SKEW_SECONDS + 1),
        Err(Error::Clock)
    );
    assert_eq!(
        try_accept(&ends(), &client, &body, TIME - CLOCK_SKEW_SECONDS - 1),
        Err(Error::Clock)
    );

    // Any byte changed, or the body cut or lengthened.
    for index in (0..body.len()).step_by(97) {
        let mut changed = body.clone();
        changed[index] ^= 0x01;
        assert!(
            try_accept(&ends(), &client, &changed, TIME).is_err(),
            "byte {index}"
        );
    }
    assert_eq!(
        try_accept(&ends(), &client, &body[1..], TIME),
        Err(Error::Malformed("open"))
    );
    let mut longer = body.clone();
    longer.push(0);
    assert_eq!(
        try_accept(&ends(), &client, &longer, TIME),
        Err(Error::Malformed("open"))
    );
}

#[test]
fn an_accept_is_refused_when_anything_in_it_is_wrong() {
    let (client, host) = (device_keys(CLIENT_SEED), device_keys(HOST_SEED));
    let start = || {
        open(
            &client,
            &ends(),
            &host.dxk_public(),
            TIME,
            Purpose::Session,
            CLIENT_RANGE,
        )
        .unwrap()
    };
    let (_, body) = start();
    let (_, _, answer) = accept(
        &host,
        &ends(),
        &client.dsk_public(),
        &body,
        TIME,
        HOST_RANGE,
        "1.0.0",
    )
    .unwrap();

    // Signed by another device.
    let (pending, _) = start();
    assert_eq!(
        pending
            .finish(&device_keys(0x0f).dsk_public(), &answer)
            .map(|_| ()),
        Err(Error::Signature)
    );
    // An accept of another open: it signs the hash of that open.
    let (pending, _) = start();
    assert_eq!(
        pending.finish(&host.dsk_public(), &answer).map(|_| ()),
        Err(Error::Signature)
    );
    // Any byte changed, or the body cut.
    for index in (0..answer.len()).step_by(89) {
        let (pending, body) = start();
        let (_, _, answer) = accept(
            &host,
            &ends(),
            &client.dsk_public(),
            &body,
            TIME,
            HOST_RANGE,
            "1.0.0",
        )
        .unwrap();
        let mut changed = answer.clone();
        changed[index] ^= 0x01;
        assert!(
            pending.finish(&host.dsk_public(), &changed).is_err(),
            "byte {index}"
        );
    }
    let (pending, _) = start();
    assert!(pending.finish(&host.dsk_public(), &answer[..100]).is_err());
}

#[test]
fn an_open_to_another_host_gives_keys_that_do_not_match() {
    // The client encapsulated to another DXK than the host's: X-Wing's
    // decapsulation is implicit, so the host derives keys the client does
    // not hold, and their frames do not open.
    let (client, host, elsewhere) = (
        device_keys(CLIENT_SEED),
        device_keys(HOST_SEED),
        device_keys(0x0f),
    );
    let (pending, body) = open(
        &client,
        &ends(),
        &elsewhere.dxk_public(),
        TIME,
        Purpose::Session,
        CLIENT_RANGE,
    )
    .unwrap();
    let (host_keys, _, answer) = accept(
        &host,
        &ends(),
        &client.dsk_public(),
        &body,
        TIME,
        HOST_RANGE,
        "1.0.0",
    )
    .unwrap();
    let (client_keys, _) = pending.finish(&host.dsk_public(), &answer).unwrap();
    let header = data_header(1);
    assert_eq!(
        host_keys.open(&header, &client_keys.seal(&header, b"x")),
        Err(Error::Open)
    );
}

fn here_fields() -> Here {
    Here {
        flags: here_flags::OPENABLE | here_flags::ANSWER,
        frames_oldest: 1,
        frames_newest: 1,
        protocol: CLIENT_RANGE,
        chord_version: "1.0.0".into(),
        time: TIME,
        removals: RemovalHead::EMPTY,
    }
}

#[test]
fn a_here_verifies_with_its_device_and_connection_only() {
    let device = device_keys(CLIENT_SEED);
    let acct = super::account();
    let connection = 1_800_000_000_000;
    let body = sign_here(&device, &acct, &client_id(), connection, &here_fields());
    assert_eq!(
        verify_here(
            &device.dsk_public(),
            &acct,
            &client_id(),
            connection,
            &body,
            TIME
        ),
        Ok(here_fields())
    );
    let refused = |dsk: &DeviceKeys, device: &Id, connection: u64, body: &[u8], now: u64| {
        verify_here(&dsk.dsk_public(), &acct, device, connection, body, now)
    };
    assert_eq!(
        refused(&device_keys(0x0f), &client_id(), connection, &body, TIME),
        Err(Error::Signature)
    );
    assert_eq!(
        refused(&device, &host_id(), connection, &body, TIME),
        Err(Error::Signature)
    );
    assert_eq!(
        refused(&device, &client_id(), connection + 1, &body, TIME),
        Err(Error::Signature)
    );
    assert_eq!(
        refused(
            &device,
            &client_id(),
            connection,
            &body,
            TIME + CLOCK_SKEW_SECONDS + 1
        ),
        Err(Error::Clock)
    );
    assert!(refused(&device, &client_id(), connection, &body[..40], TIME).is_err());
    let mut changed = body.clone();
    changed[0] ^= here_flags::OPENABLE;
    assert_eq!(
        refused(&device, &client_id(), connection, &changed, TIME),
        Err(Error::Signature)
    );
}

// The pinned vectors: a handshake from `open` to both directions' keys, a
// `data` frame each way, one plain and one compressed, and a `here`.

struct Vectors {
    e_seed: Vec<u8>,
    open_encap: Vec<u8>,
    open_rnd: Vec<u8>,
    accept_encap: Vec<u8>,
    accept_rnd: Vec<u8>,
    here_rnd: Vec<u8>,
}

fn randomness() -> Vectors {
    Vectors {
        e_seed: fill(0xe1, 32),
        open_encap: fill(0xe2, 64),
        open_rnd: fill(0xe3, 32),
        accept_encap: fill(0xe4, 64),
        accept_rnd: fill(0xe5, 32),
        here_rnd: fill(0xe6, 32),
    }
}

fn plain_records() -> Vec<u8> {
    Outgoing::Message(r#"{"id":1,"method":"ping","params":{}}"#.into()).encode()
}

fn compressed_records() -> Vec<u8> {
    Outgoing::Terminal {
        terminal: "pty-1".into(),
        offset: 4096,
        bytes: b"y\n".repeat(4000),
    }
    .encode()
}

const CONNECTION: u64 = 1_800_000_000_000;

pub(super) fn relay_vectors() -> Value {
    let (client, host) = (device_keys(CLIENT_SEED), device_keys(HOST_SEED));
    let r = randomness();
    let mut rng = fixed(&[&r.e_seed, &r.open_encap, &r.open_rnd]);
    let (pending, open_body) = open_with(
        &mut rng,
        &client,
        &ends(),
        &host.dxk_public(),
        TIME,
        Purpose::Session,
        CLIENT_RANGE,
    )
    .unwrap();
    assert!(rng.is_empty());
    let mut rng = fixed(&[&r.accept_encap, &r.accept_rnd]);
    let (host_keys, _, accept_body) = accept_with(
        &mut rng,
        &host,
        &ends(),
        &client.dsk_public(),
        &open_body,
        TIME,
        HOST_RANGE,
        "1.0.0",
    )
    .unwrap();
    assert!(rng.is_empty());
    let (client_keys, _) = pending.finish(&host.dsk_public(), &accept_body).unwrap();
    let (to_host, to_client) = client_keys.key_bytes();

    let plain = data_plaintext(&plain_records());
    assert_eq!(plain[0], 0, "the small frame goes plain");
    let compressed = data_plaintext(&compressed_records());
    assert_eq!(compressed[0], 1, "the large frame goes compressed");
    let header = data_header(1);
    let to_host_frame = header.frame(&client_keys.seal(&header, &plain)).unwrap();
    let to_client_frame = header.frame(&host_keys.seal(&header, &compressed)).unwrap();

    let mut rng = fixed(&[&r.here_rnd]);
    let here = sign_here_with(
        &mut rng,
        &client,
        &super::account(),
        &client_id(),
        CONNECTION,
        &here_fields(),
    );
    assert!(rng.is_empty());

    json!({
        "client": {
            "device_id": h(client_id().as_bytes()),
            "dsk_ed25519_seed": h([CLIENT_SEED; 32]),
            "dsk_ml_dsa_seed": h([CLIENT_SEED ^ 0x55; 32]),
            "dxk_seed": h([CLIENT_SEED ^ 0xff; 32]),
            "dsk": signing_key_json(&client.dsk_public()),
        },
        "host": {
            "device_id": h(host_id().as_bytes()),
            "dsk_ed25519_seed": h([HOST_SEED; 32]),
            "dsk_ml_dsa_seed": h([HOST_SEED ^ 0x55; 32]),
            "dxk_seed": h([HOST_SEED ^ 0xff; 32]),
            "dsk": signing_key_json(&host.dsk_public()),
            "dxk": h(host.dxk_public().as_bytes()),
        },
        "session_id": h(ends().session.as_bytes()),
        "time": TIME,
        "open": {
            "ephemeral_seed": h(&r.e_seed),
            "xwing_encap_randomness": h(&r.open_encap),
            "ml_dsa_rnd": h(&r.open_rnd),
            "purpose": 1,
            "protocol": [CLIENT_RANGE.oldest, CLIENT_RANGE.newest],
            "body": h(&open_body),
        },
        "accept": {
            "xwing_encap_randomness": h(&r.accept_encap),
            "ml_dsa_rnd": h(&r.accept_rnd),
            "protocol": [HOST_RANGE.oldest, HOST_RANGE.newest],
            "chord_version": "1.0.0",
            "body": h(&accept_body),
        },
        "keys": {
            "client_to_host": h(to_host),
            "host_to_client": h(to_client),
        },
        "data": {
            "client_to_host_plain": {
                "records": h(plain_records()),
                "frame": h(&to_host_frame),
            },
            "host_to_client_zstd": {
                "records": h(compressed_records()),
                "frame": h(&to_client_frame),
            },
        },
        "here": {
            "connection": CONNECTION,
            "flags": here_fields().flags,
            "chord_version": "1.0.0",
            "ml_dsa_rnd": h(&r.here_rnd),
            "body": h(&here),
        },
    })
}

/// Checks the pinned relay vectors the other way: the host takes the
/// pinned `open`, its keys are the pinned keys, and the pinned frames open
/// to the pinned records.
pub(super) fn relay_vectors_open(pinned: &Value) {
    let get = |path: &[&str]| -> Vec<u8> {
        let mut value = pinned;
        for part in path {
            value = &value[*part];
        }
        unhex(value.as_str().unwrap())
    };
    let (client, host) = (device_keys(CLIENT_SEED), device_keys(HOST_SEED));
    let r = randomness();
    let mut rng = fixed(&[&r.accept_encap, &r.accept_rnd]);
    let (host_keys, opened, accept_body) = accept_with(
        &mut rng,
        &host,
        &ends(),
        &client.dsk_public(),
        &get(&["open", "body"]),
        TIME,
        HOST_RANGE,
        "1.0.0",
    )
    .unwrap();
    assert_eq!(opened.purpose, Purpose::Session);
    assert_eq!(accept_body, get(&["accept", "body"]));
    let (to_host, to_client) = host_keys.key_bytes();
    assert_eq!(to_host.to_vec(), get(&["keys", "client_to_host"]));
    assert_eq!(to_client.to_vec(), get(&["keys", "host_to_client"]));

    let frame = get(&["data", "client_to_host_plain", "frame"]);
    let (header, body) = FrameHeader::parse(&frame).unwrap();
    let plaintext = host_keys.open(&header, body).unwrap();
    assert_eq!(plaintext[0], 0);
    assert_eq!(
        plaintext[1..].to_vec(),
        get(&["data", "client_to_host_plain", "records"])
    );
    let incoming = Unpacker::default().read(&plaintext).unwrap();
    assert!(matches!(&incoming[..], [Incoming::Line(line)] if line.contains("ping")));

    // The client's side opens the host's compressed frame with its keys,
    // rebuilt from the pinned randomness.
    let mut rng = fixed(&[&r.e_seed, &r.open_encap, &r.open_rnd]);
    let (pending, _) = open_with(
        &mut rng,
        &client,
        &ends(),
        &host.dxk_public(),
        TIME,
        Purpose::Session,
        CLIENT_RANGE,
    )
    .unwrap();
    let (client_keys, _) = pending
        .finish(&host.dsk_public(), &get(&["accept", "body"]))
        .unwrap();
    let frame = get(&["data", "host_to_client_zstd", "frame"]);
    let (header, body) = FrameHeader::parse(&frame).unwrap();
    let plaintext = client_keys.open(&header, body).unwrap();
    assert_eq!(plaintext[0], 1);
    let records = zstd::bulk::decompress(&plaintext[1..], 1 << 20).unwrap();
    assert_eq!(records, get(&["data", "host_to_client_zstd", "records"]));

    let here = verify_here(
        &client.dsk_public(),
        &super::account(),
        &client_id(),
        CONNECTION,
        &get(&["here", "body"]),
        TIME,
    )
    .unwrap();
    assert_eq!(here, here_fields());
}
