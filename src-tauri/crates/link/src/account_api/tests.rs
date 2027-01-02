use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::fake::{Fake, Tokens, BASE};
use super::*;
use crate::account_crypto::wire::{
    Account, AccountKeys, AccountSettings, AnswerPairing, Asset, AssetList, BeginAsset,
    BeginSegment, Bytes, Change, Changes, CommitResult, CreateKeys, Device, DeviceCertificate,
    DeviceList, Download, EvictResult, EvictTranscripts, FinishPairing, Fixed, HistoryEntry,
    HistoryList, HistoryReason, HybridSignature, Id, Keyring, Pairing, PairingList, PairingOutcome,
    PairingState, Platform, PutRecord, Record, RecordPage, RegisterDevice, RotateKeys,
    RotationStatement, SealedAccountKey, SealedKeyFor, SigningPublicKey, StartPairing, Transcript,
    TranscriptPage, UpdateDevice, Upload, WriteResult,
};
use crate::account_signin::http::{Http, Method, Request, Ureq};

struct Setup {
    api: Api,
    fake: Fake,
    tokens: Tokens,
    pauses: Arc<Mutex<Vec<Duration>>>,
}

fn setup() -> Setup {
    let (fake, tokens) = (Fake::default(), Tokens::default());
    let mut api = Api::new(&format!("{BASE}/"), fake.clone(), tokens.clone()).unwrap();
    let pauses = Arc::new(Mutex::new(Vec::new()));
    let kept = pauses.clone();
    api.pause = Arc::new(move |pause| kept.lock().unwrap().push(pause));
    Setup {
        api,
        fake,
        tokens,
        pauses,
    }
}

// Wire values.

fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

fn signing_key(byte: u8) -> SigningPublicKey {
    SigningPublicKey {
        ed25519: Fixed::from([byte; 32]),
        ml_dsa_65: Fixed::from([byte; 1952]),
    }
}

fn signature(byte: u8) -> HybridSignature {
    HybridSignature {
        ed25519: Fixed::from([byte; 64]),
        ml_dsa_65: Fixed::from([byte; 3309]),
    }
}

fn certificate() -> DeviceCertificate {
    DeviceCertificate {
        account_id: id(1),
        device_id: id(2),
        dsk: signing_key(3),
        dxk: Fixed::from([4; 1216]),
        created: 1_800_000_000,
        signature: signature(5),
    }
}

fn registration() -> RegisterDevice {
    RegisterDevice {
        certificate: certificate(),
        platform: Platform::Macos,
        chord_version: "1.4.0".into(),
        label: Bytes(vec![6; 64]),
        collects_messages: false,
        collects_parts: false,
    }
}

fn device() -> Device {
    Device {
        id: id(2),
        certificate: certificate(),
        platform: Platform::Linux,
        chord_version: "1.4.0".into(),
        label: Bytes(vec![6; 64]),
        registered: 1_800_000_000,
        last_seen: 1_800_000_100,
        current: true,
        added_by: None,
        collects_messages: false,
        collects_parts: false,
    }
}

fn keyring() -> Keyring {
    Keyring {
        latest: 2,
        wrapped: Bytes(vec![7; 40]),
        older: Vec::new(),
    }
}

fn statement() -> RotationStatement {
    RotationStatement {
        device_proof: None,
        account_id: id(1),
        from_epoch: 1,
        to_epoch: 2,
        aspk: signing_key(8),
        created: 1_800_000_000,
        signature: signature(9),
    }
}

fn account_keys() -> AccountKeys {
    AccountKeys {
        aspk: signing_key(8),
        keyring: keyring(),
        rotations: vec![statement()],
    }
}

fn sealed() -> SealedAccountKey {
    SealedAccountKey {
        epoch: 2,
        enc: Fixed::from([10; 1120]),
        ciphertext: Fixed::from([11; 32]),
    }
}

fn record() -> Record {
    Record {
        kind: "note".into(),
        id: "s3ssion".into(),
        version: 3,
        schema: 1,
        updated: 1_800_000_000,
        updated_by: id(2),
        chord_version: "1.4.0".into(),
        size: 4,
        deleted: false,
        body: Some(Bytes(b"seal".to_vec())),
    }
}

fn pairing() -> Pairing {
    Pairing {
        id: id(12),
        state: PairingState::Answered,
        joiner_device_id: id(13),
        platform: Platform::Windows,
        chord_version: "1.4.0".into(),
        msg_a: Bytes(vec![14; 33]),
        xwing: Fixed::from([17; 1216]),
        created: 1_800_000_000,
        expires: 1_800_000_600,
        approver_device_id: Some(id(2)),
        msg_b: Some(Bytes(vec![15; 33])),
        enc: Some(Fixed::from([18; 1120])),
        sealed: Some(Fixed::from([16; 56])),
    }
}

fn transcript() -> Transcript {
    Transcript {
        session_id: id(17),
        bytes: 100,
        segment_count: 1,
        last_upload: 1_800_000_000,
        removed_at: None,
        segments: Vec::new(),
    }
}

fn upload() -> Upload {
    Upload {
        url: "https://bucket.example/o/key?X-Amz-Signature=secret-signature".into(),
        headers: BTreeMap::from([
            ("content-length".into(), "4".into()),
            ("x-amz-checksum-sha256".into(), "c3VtCg==".into()),
            ("host".into(), "bucket.example".into()),
        ]),
        expires: u64::MAX,
    }
}

fn download() -> Download {
    Download {
        url: "https://bucket.example/o/key?X-Amz-Signature=secret-signature".into(),
        expires: u64::MAX,
    }
}

fn asset() -> Asset {
    Asset {
        id: id(18),
        size: 4,
        sha256: Bytes(vec![19; 32]),
        epoch: 2,
        committed: 1_800_000_000,
    }
}

fn json_of(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

// Each endpoint's request and answer.

#[test]
fn the_account_s_calls_send_their_requests() {
    let s = setup();
    let account = Account {
        notifications: None,
        messages: None,
        id: id(1),
        created: 1_700_000_000,
        terms_version: "2026-11".into(),
        terms_accepted: 1_700_000_000,
        usage: Default::default(),
        limits: Default::default(),
        settings: AccountSettings {
            transcript_retention_days: Some(30),
        },
        feed: 41,
    };
    s.fake.answer(200, &account);
    assert_eq!(s.api.account().unwrap(), account);
    let sent = s.fake.last();
    assert_eq!((sent.method, sent.path()), (Method::Get, "/v1/account"));
    assert_eq!(sent.body, None);

    let settings = AccountSettings {
        transcript_retention_days: Some(7),
    };
    s.fake.answer(200, &settings);
    assert_eq!(s.api.put_account_settings(&settings).unwrap(), settings);
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Put, "/v1/account/settings")
    );
    assert_eq!(sent.json(), json_of(&settings));

    s.fake.empty(204);
    s.api.sign_out_everywhere(&Default::default()).unwrap();
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Post, "/v1/account/sign-out-everywhere")
    );

    s.fake.empty(204);
    s.api.reset_account().unwrap();
    assert_eq!(s.fake.last().path(), "/v1/account/reset");

    s.fake.empty(204);
    s.api.delete_account().unwrap();
    let sent = s.fake.last();
    assert_eq!((sent.method, sent.path()), (Method::Delete, "/v1/account"));
}

#[test]
fn account_keys_reads_a_signed_rotation_history_larger_than_one_mib() {
    let mut keys = account_keys();
    keys.keyring.latest = 101;
    keys.rotations = (1..keys.keyring.latest)
        .map(|from_epoch| RotationStatement {
            from_epoch,
            to_epoch: from_epoch + 1,
            device_proof: Some(crate::account_crypto::wire::RotationDeviceProof {
                device_id: id(2),
                signature: signature(10),
            }),
            ..statement()
        })
        .collect();
    let body = serde_json::to_string(&keys).unwrap();
    assert!(body.len() as u64 > ANSWER_LIMIT);
    let (address, server) = serve_once(format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    ));
    let api = Api::new(&address, Ureq::new(), Tokens::default()).unwrap();
    let read = api.asking_once().account_keys(None);
    server.join().unwrap();
    assert_eq!(read.unwrap(), keys);
}

#[test]
fn one_malformed_device_proof_does_not_hide_the_keyring_or_other_proofs() {
    let s = setup();
    let mut keys = account_keys();
    let mut next = statement();
    next.from_epoch = 2;
    next.to_epoch = 3;
    next.device_proof = Some(crate::account_crypto::wire::RotationDeviceProof {
        device_id: id(2),
        signature: signature(10),
    });
    keys.rotations.push(next);
    keys.keyring.latest = 3;
    let mut damaged = serde_json::to_value(&keys).unwrap();
    damaged["rotations"][0]["device_proof"] = json!({"signature": "bad"});
    s.fake.answer(200, &damaged);
    assert_eq!(s.api.account_keys(None).unwrap(), keys);
}

#[test]
fn the_key_calls_send_their_requests() {
    let s = setup();
    s.fake
        .answer(200, &account_keys())
        .answer(200, &account_keys());
    assert_eq!(s.api.account_keys(None).unwrap(), account_keys());
    assert_eq!(s.fake.last().path(), "/v1/account/keys");
    s.api.account_keys(Some(4)).unwrap();
    assert_eq!(s.fake.last().path(), "/v1/account/keys?after_epoch=4");

    let create = CreateKeys {
        aspk: signing_key(8),
        keyring: keyring(),
        device: registration(),
    };
    s.fake.answer(201, &device());
    assert_eq!(s.api.create_account_keys(&create).unwrap(), device());
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Put, "/v1/account/keys")
    );
    assert_eq!(sent.json(), json_of(&create));

    let rotate = RotateKeys {
        statement: statement(),
        keyring: keyring(),
        certificates: vec![certificate()],
        sealed: vec![SealedKeyFor {
            device_id: id(3),
            key: sealed(),
        }],
        devices_version: 6,
    };
    s.fake.answer(200, &account_keys());
    assert_eq!(s.api.rotate_account_keys(&rotate).unwrap(), account_keys());
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Post, "/v1/account/keys/rotate")
    );
    assert_eq!(sent.json(), json_of(&rotate));

    s.fake.answer(200, &sealed());
    assert_eq!(s.api.sealed_account_key().unwrap(), sealed());
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Get, "/v1/devices/me/sealed-key")
    );
}

#[test]
fn the_device_calls_send_their_requests() {
    let s = setup();
    let list = DeviceList {
        rotation_device_proof: None,
        devices: vec![device()],
        version: 3,
        removals: Default::default(),
    };
    s.fake.answer(200, &list);
    assert_eq!(s.api.devices().unwrap(), list);
    assert_eq!(s.fake.last().path(), "/v1/devices");

    s.fake.answer(201, &device());
    assert_eq!(s.api.register_device(&registration()).unwrap(), device());
    let sent = s.fake.last();
    assert_eq!((sent.method, sent.path()), (Method::Post, "/v1/devices"));
    assert_eq!(sent.json(), json_of(&registration()));

    let update = UpdateDevice {
        chord_version: Some("1.5.0".into()),
        label: None,
        collects_messages: None,
        collects_parts: None,
    };
    s.fake.answer(200, &device());
    s.api.update_this_device(&update).unwrap();
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Patch, "/v1/devices/me")
    );
    assert_eq!(sent.json(), json!({"chord_version": "1.5.0"}));

    let relabel = UpdateDevice {
        chord_version: None,
        label: Some(Bytes::from(vec![7; 4])),
        collects_messages: None,
        collects_parts: None,
    };
    s.fake.answer(200, &device());
    assert_eq!(s.api.update_device(&id(9), &relabel).unwrap(), device());
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Patch, format!("/v1/devices/{}", id(9)).as_str())
    );
    assert_eq!(sent.json(), json_of(&relabel));
    s.fake
        .answer(404, &json!({"error": "not_found", "message": "gone"}));
    assert_eq!(s.api.update_device(&id(9), &relabel), Err(Error::NotFound));

    s.fake.empty(204).empty(204);
    s.api.remove_this_device(&Default::default()).unwrap();
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Delete, "/v1/devices/me")
    );
    s.api.remove_device(&id(3), &Default::default()).unwrap();
    assert_eq!(
        s.fake.last().path(),
        format!("/v1/devices/{}", id(3)).as_str()
    );
}

#[test]
fn the_record_calls_send_their_requests() {
    let s = setup();
    let page = RecordPage {
        records: vec![record()],
        next: Some("cursor/1+".into()),
        feed: 40,
    };
    s.fake.answer(200, &page).answer(200, &page);
    assert_eq!(s.api.records(None, None).unwrap(), page);
    let sent = s.fake.last();
    assert_eq!(sent.path(), "/v1/records");
    assert_eq!(sent.limit, PAGE_LIMIT);
    s.api.records(Some("note"), Some("cursor/1+")).unwrap();
    assert_eq!(
        s.fake.last().path(),
        "/v1/records?kind=note&after=cursor%2F1%2B"
    );

    s.fake.answer(200, &record());
    assert_eq!(s.api.record("note", "s3ssion").unwrap(), record());
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Get, "/v1/records/note/s3ssion")
    );
    assert_eq!(sent.limit, ANSWER_LIMIT);

    let put = PutRecord {
        if_version: 3,
        schema: 1,
        body: Bytes(b"seal".to_vec()),
        deleted: false,
    };
    let written = WriteResult {
        version: 4,
        feed: 42,
    };
    s.fake.answer(200, &written);
    assert_eq!(s.api.put_record("note", "s3ssion", &put).unwrap(), written);
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Put, "/v1/records/note/s3ssion")
    );
    assert_eq!(sent.json(), json_of(&put));

    let deletion = PutRecord {
        deleted: true,
        ..put.clone()
    };
    s.fake.answer(200, &written);
    assert_eq!(
        s.api.put_record("note", "s3ssion", &deletion).unwrap(),
        written
    );
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Put, "/v1/records/note/s3ssion")
    );
    assert_eq!(sent.json()["deleted"], json!(true));

    let history = HistoryList {
        entries: vec![HistoryEntry {
            kind: "note".into(),
            id: "s3ssion".into(),
            version: 2,
            schema: 1,
            updated_by: Some(id(2)),
            reason: HistoryReason::Replaced,
            at: 1_800_000_000,
            expires: 1_802_592_000,
        }],
        next: None,
    };
    s.fake.answer(200, &history).answer(200, &history);
    assert_eq!(s.api.history(&HistoryQuery::default()).unwrap(), history);
    assert_eq!(s.fake.last().path(), "/v1/history");
    let query = HistoryQuery {
        kind: Some("note"),
        id: Some("s3ssion"),
        limit: Some(50),
        cursor: Some("abc"),
    };
    s.api.history(&query).unwrap();
    assert_eq!(
        s.fake.last().path(),
        "/v1/history?kind=note&id=s3ssion&limit=50&cursor=abc"
    );

    s.fake.answer(200, &record());
    assert_eq!(
        s.api.history_record("note", "s3ssion", 2).unwrap(),
        record()
    );
    assert_eq!(s.fake.last().path(), "/v1/history/note/s3ssion/2");

    let changes = Changes {
        changes: vec![
            Change::Record {
                feed: 41,
                record: record(),
            },
            Change::Keys { feed: 42, epoch: 2 },
        ],
        next_since: 42,
        more: true,
        mail: false,
    };
    s.fake.answer(200, &changes).answer(200, &changes);
    assert_eq!(s.api.changes(40, None).unwrap(), changes);
    let sent = s.fake.last();
    assert_eq!(sent.path(), "/v1/changes?since=40");
    assert_eq!(sent.limit, PAGE_LIMIT);
    s.api.changes(40, Some(500)).unwrap();
    assert_eq!(s.fake.last().path(), "/v1/changes?since=40&limit=500");
}

#[test]
fn a_change_of_a_type_this_chord_does_not_know_is_read_as_unknown() {
    let s = setup();
    s.fake.answer(
        200,
        &json!({"changes": [{"type": "presence", "feed": 9}], "next_since": 9}),
    );
    let changes = s.api.changes(8, None).unwrap();
    assert_eq!(changes.changes, vec![Change::Unknown]);
    assert_eq!(changes.next_since, 9);
}

#[test]
fn the_pairing_calls_send_their_requests() {
    let s = setup();
    let start = StartPairing {
        pairing_id: id(12),
        msg_a: Bytes(vec![14; 33]),
        xwing: Fixed::from([17; 1216]),
        platform: Platform::Windows,
        chord_version: "1.4.0".into(),
    };
    s.fake.answer(201, &pairing());
    assert_eq!(s.api.start_pairing(&start).unwrap(), pairing());
    let sent = s.fake.last();
    assert_eq!((sent.method, sent.path()), (Method::Post, "/v1/pairings"));
    assert_eq!(sent.json(), json_of(&start));

    let list = PairingList {
        pairings: vec![pairing()],
    };
    s.fake.answer(200, &list);
    assert_eq!(s.api.pairings().unwrap(), list);
    assert_eq!(s.fake.last().path(), "/v1/pairings");

    let at = format!("/v1/pairings/{}", id(12));
    s.fake.answer(200, &pairing());
    assert_eq!(s.api.pairing(&id(12)).unwrap(), pairing());
    assert_eq!(s.fake.last().path(), at);

    let answer = AnswerPairing {
        msg_b: Bytes(vec![15; 33]),
        enc: Fixed::from([18; 1120]),
        sealed: Fixed::from([16; 56]),
    };
    s.fake.answer(200, &pairing());
    s.api.answer_pairing(&id(12), &answer).unwrap();
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Post, format!("{at}/answer").as_str())
    );
    assert_eq!(sent.json(), json_of(&answer));

    s.fake.answer(200, &pairing());
    s.api.decline_pairing(&id(12), &Default::default()).unwrap();
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Post, format!("{at}/decline").as_str())
    );
    assert_eq!(sent.json(), json!({}));

    let finish = FinishPairing {
        outcome: PairingOutcome::Mismatch,
    };
    s.fake.answer(200, &pairing());
    s.api.finish_pairing(&id(12), &finish).unwrap();
    let sent = s.fake.last();
    assert_eq!(sent.path(), format!("{at}/finish"));
    assert_eq!(sent.json(), json!({"outcome": "mismatch"}));
}

#[test]
fn the_transcript_and_asset_calls_send_their_requests() {
    let s = setup();
    let session = id(17);
    let at = format!("/v1/transcripts/{session}");

    let page = TranscriptPage {
        transcripts: vec![transcript()],
        next: Some("n".into()),
    };
    s.fake.answer(200, &page).answer(200, &page);
    assert_eq!(s.api.transcripts(None).unwrap(), page);
    assert_eq!(s.fake.last().path(), "/v1/transcripts");
    s.api.transcripts(Some("n")).unwrap();
    assert_eq!(s.fake.last().path(), "/v1/transcripts?after=n");

    s.fake.answer(200, &transcript());
    assert_eq!(s.api.transcript(&session).unwrap(), transcript());
    assert_eq!(s.fake.last().path(), at);

    let begin = BeginSegment {
        seq: 2,
        size: 4,
        sha256: Bytes(vec![19; 32]),
        epoch: 2,
        base: true,
        more: false,
    };
    s.fake.answer(200, &upload());
    assert_eq!(s.api.begin_segment(&session, &begin).unwrap(), upload());
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Post, format!("{at}/segments").as_str())
    );
    assert_eq!(sent.json(), json_of(&begin));

    let committed = CommitResult {
        transcript: transcript(),
        evicted: vec![id(20)],
    };
    s.fake.answer(200, &committed);
    assert_eq!(s.api.commit_segment(&session, 2).unwrap(), committed);
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Post, format!("{at}/segments/2/commit").as_str())
    );
    assert_eq!(sent.body, None);

    s.fake.answer(200, &download());
    assert_eq!(s.api.segment(&session, 2).unwrap(), download());
    assert_eq!(s.fake.last().path(), format!("{at}/segments/2"));

    s.fake.empty(204);
    s.api.delete_transcript(&session).unwrap();
    let sent = s.fake.last();
    assert_eq!((sent.method, sent.path()), (Method::Delete, at.as_str()));

    let evict = EvictTranscripts {
        older_than: 1_700_000_000,
    };
    let evicted = EvictResult {
        evicted: vec![session],
    };
    s.fake.answer(200, &evicted);
    assert_eq!(s.api.evict_transcripts(&evict).unwrap(), evicted);
    let sent = s.fake.last();
    assert_eq!(
        (sent.method, sent.path()),
        (Method::Post, "/v1/transcripts/evict")
    );
    assert_eq!(sent.json(), json!({"older_than": 1_700_000_000}));

    let list = AssetList {
        assets: vec![asset()],
    };
    s.fake.answer(200, &list);
    assert_eq!(s.api.assets().unwrap(), list);
    assert_eq!(s.fake.last().path(), "/v1/assets");

    let begin = BeginAsset {
        id: id(18),
        size: 4,
        sha256: Bytes(vec![19; 32]),
        epoch: 2,
    };
    s.fake.answer(200, &upload());
    assert_eq!(s.api.begin_asset(&begin).unwrap(), upload());
    let sent = s.fake.last();
    assert_eq!((sent.method, sent.path()), (Method::Post, "/v1/assets"));
    assert_eq!(sent.json(), json_of(&begin));

    let at = format!("/v1/assets/{}", id(18));
    s.fake.answer(200, &asset());
    assert_eq!(s.api.commit_asset(&id(18)).unwrap(), asset());
    assert_eq!(s.fake.last().path(), format!("{at}/commit"));

    s.fake.answer(200, &download());
    assert_eq!(s.api.asset(&id(18)).unwrap(), download());
    assert_eq!(s.fake.last().path(), at);

    s.fake.empty(204);
    s.api.delete_asset(&id(18)).unwrap();
    let sent = s.fake.last();
    assert_eq!((sent.method, sent.path()), (Method::Delete, at.as_str()));
}

#[test]
fn every_call_carries_the_token_the_version_and_json_headers() {
    let s = setup();
    s.fake.answer(200, &record());
    s.api.record("note", "s3ssion").unwrap();
    let read = s.fake.last();
    assert_eq!(read.header("authorization"), Some("Bearer token-1"));
    assert_eq!(read.header("chord-version"), Some(CHORD_VERSION));
    assert_eq!(read.header("accept"), Some("application/json"));
    assert_eq!(read.header("content-type"), None);
    assert_eq!(read.timeout, CALL_TIMEOUT);

    let put = PutRecord {
        if_version: 0,
        schema: 1,
        body: Bytes(b"seal".to_vec()),
        deleted: false,
    };
    s.fake.answer(
        200,
        &WriteResult {
            version: 1,
            feed: 1,
        },
    );
    s.api.put_record("note", "s3ssion", &put).unwrap();
    let write = s.fake.last();
    assert_eq!(write.header("authorization"), Some("Bearer token-1"));
    assert_eq!(write.header("content-type"), Some("application/json"));
    assert_eq!(write.timeout, CALL_TIMEOUT);
}

// Refusals.

#[test]
fn each_refusal_maps_to_a_variant() {
    let body = |code: &str| json!({"error": code, "message": "said the server"});
    let cases: Vec<(u16, Value, Error)> = vec![
        (400, body("bad_request"), Error::BadRequest),
        (401, body("signed_out"), Error::SignedOutEverywhere),
        (401, body("device_revoked"), Error::DeviceRemoved),
        (403, body("device_required"), Error::DeviceRequired),
        (403, body("sign_in_required"), Error::SignInRequired),
        (404, body("not_found"), Error::NotFound),
        (404, body("no_keys"), Error::NoKeys),
        (409, body("keys_exist"), Error::KeysExist),
        (409, body("schema_newer"), Error::SchemaNewer),
        (409, body("pairing_closed"), Error::PairingClosed),
        (409, body("devices_changed"), Error::DevicesChanged),
        (410, body("cursor_expired"), Error::CursorExpired),
        (413, body("too_large"), Error::TooLarge),
        (413, body("quota_exceeded"), Error::QuotaExceeded),
        (
            426,
            json!({"error": "upgrade_required", "min_version": "1.6.0"}),
            Error::UpgradeRequired {
                min_version: Some("1.6.0".into()),
            },
        ),
        (
            429,
            json!({"error": "rate_limited", "retry_after": 120}),
            Error::RateLimited {
                retry_after: Some(Duration::from_secs(120)),
            },
        ),
        (500, body("internal"), Error::Server(500)),
        // A code this Chord does not know, and bodies that are not the
        // API's, are read by their status.
        (
            409,
            body("something_new"),
            Error::Conflict { current: None },
        ),
        (404, json!({"message": "Not Found"}), Error::NotFound),
        (413, json!("Request Entity Too Large"), Error::TooLarge),
        (
            429,
            json!({"message": "Too Many Requests"}),
            Error::RateLimited { retry_after: None },
        ),
        (
            426,
            body("something_new"),
            Error::UpgradeRequired { min_version: None },
        ),
        (403, json!({"message": "Forbidden"}), Error::Status(403)),
        (418, json!(null), Error::Status(418)),
        // A known code with another status is read by the status too.
        (404, body("rate_limited"), Error::NotFound),
    ];
    for (status, answer, expected) in cases {
        let s = setup();
        s.fake.answer(status, &answer);
        // A change, which is made once whatever the answer.
        let error = s
            .api
            .decline_pairing(&id(12), &Default::default())
            .unwrap_err();
        assert_eq!(error, expected, "{status} {answer}");
        assert_eq!(s.fake.sent().len(), 1);
    }
}

#[test]
fn a_version_conflict_carries_the_record_as_it_is_now() {
    let s = setup();
    s.fake.answer(
        409,
        &json!({"error": "version_conflict", "message": "", "current": record()}),
    );
    let put = PutRecord {
        if_version: 2,
        schema: 1,
        body: Bytes(b"mine".to_vec()),
        deleted: false,
    };
    let error = s.api.put_record("note", "s3ssion", &put).unwrap_err();
    let Error::Conflict {
        current: Some(current),
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(current.record(), &record());
    assert_eq!(s.fake.sent().len(), 1);

    // Neither the error's text nor its debug form shows the body.
    let shown = format!("{error} {error:?}");
    assert!(shown.contains("note/s3ssion at 3"), "{shown}");
    let body = Bytes(b"seal".to_vec()).to_string();
    assert!(!shown.contains(&body), "{shown}");
}

#[test]
fn a_refused_token_is_renewed_once_and_the_call_made_again() {
    let s = setup();
    s.fake
        .answer(401, &json!({"error": "unauthorized", "message": ""}))
        .answer(200, &record());

    assert_eq!(s.api.record("note", "s3ssion").unwrap(), record());

    assert_eq!(s.tokens.renewed(), vec!["token-1"]);
    let sent = s.fake.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].header("authorization"), Some("Bearer token-2"));
}

#[test]
fn a_write_refused_for_its_token_is_made_again_once_renewed() {
    let s = setup();
    // The gateway's own refusal of a token, which is not the API's shape.
    s.fake
        .answer(401, &json!({"message": "Unauthorized"}))
        .answer(
            200,
            &WriteResult {
                version: 1,
                feed: 1,
            },
        );
    let put = PutRecord {
        if_version: 0,
        schema: 1,
        body: Bytes(b"seal".to_vec()),
        deleted: false,
    };
    s.api.put_record("note", "s3ssion", &put).unwrap();
    let sent = s.fake.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].body, sent[1].body);
}

#[test]
fn a_token_refused_again_after_renewal_is_unauthorized() {
    let s = setup();
    s.fake
        .answer(401, &json!({"error": "unauthorized"}))
        .answer(401, &json!({"error": "unauthorized"}));
    assert_eq!(s.api.account().unwrap_err(), Error::Unauthorized);
    assert_eq!(s.tokens.renewed(), vec!["token-1"]);
    assert_eq!(s.fake.sent().len(), 2);
}

#[test]
fn signed_out_everywhere_and_removed_are_not_renewed() {
    for (code, expected) in [
        ("signed_out", Error::SignedOutEverywhere),
        ("device_revoked", Error::DeviceRemoved),
    ] {
        let s = setup();
        s.fake.answer(401, &json!({"error": code}));
        assert_eq!(s.api.devices().unwrap_err(), expected);
        assert!(s.tokens.renewed().is_empty());
        assert_eq!(s.fake.sent().len(), 1);
    }
}

#[test]
fn a_renewal_the_issuer_refuses_is_signed_out() {
    let s = setup();
    s.tokens.0.lock().unwrap().renew_error = Some(signin::Error::SignedOut);
    s.fake.answer(401, &json!({"error": "unauthorized"}));
    assert_eq!(s.api.account().unwrap_err(), Error::SignedOut);
    assert_eq!(s.fake.sent().len(), 1);
}

#[test]
fn without_a_token_nothing_is_sent() {
    for (error, expected) in [
        (signin::Error::NotSignedIn, Error::NotSignedIn),
        (signin::Error::SignedOut, Error::SignedOut),
        (
            signin::Error::Network("refused".into()),
            Error::Unreachable("refused".into()),
        ),
        (
            signin::Error::Status(503),
            Error::SignIn(signin::Error::Status(503)),
        ),
    ] {
        let s = setup();
        s.tokens.0.lock().unwrap().access_error = Some(error);
        assert_eq!(s.api.account().unwrap_err(), expected);
        assert!(s.fake.sent().is_empty());
    }
}

// Repeating.

#[test]
fn a_read_is_made_again_after_no_answer_or_a_server_failure() {
    let s = setup();
    s.fake
        .fail()
        .answer(503, &json!({"message": "Service Unavailable"}))
        .answer(200, &record());

    assert_eq!(s.api.record("note", "s3ssion").unwrap(), record());

    assert_eq!(s.fake.sent().len(), 3);
    assert_eq!(
        *s.pauses.lock().unwrap(),
        vec![Duration::from_secs(1), Duration::from_secs(2)]
    );
}

#[test]
fn a_read_is_made_at_most_three_times() {
    let s = setup();
    s.fake.fail().fail().fail().fail();
    let error = s.api.devices().unwrap_err();
    assert_eq!(error, Error::Unreachable("connection refused".into()));
    assert_eq!(s.fake.sent().len(), ATTEMPTS as usize);
    assert_eq!(s.pauses.lock().unwrap().len(), 2);

    let s = setup();
    for _ in 0..3 {
        s.fake.answer(500, &json!({"error": "internal"}));
    }
    assert_eq!(s.api.devices().unwrap_err(), Error::Server(500));
    assert_eq!(s.fake.sent().len(), 3);
}

#[test]
fn a_change_is_made_once() {
    let put = PutRecord {
        if_version: 0,
        schema: 1,
        body: Bytes(b"seal".to_vec()),
        deleted: false,
    };
    let s = setup();
    s.fake.fail();
    let error = s.api.put_record("note", "s3ssion", &put).unwrap_err();
    assert!(matches!(error, Error::Unreachable(_)), "{error:?}");
    assert_eq!(s.fake.sent().len(), 1);

    let s = setup();
    s.fake
        .answer(503, &json!({"message": "Service Unavailable"}));
    assert_eq!(
        s.api
            .remove_device(&id(3), &Default::default())
            .unwrap_err(),
        Error::Server(503)
    );
    assert_eq!(s.fake.sent().len(), 1);
    assert!(s.pauses.lock().unwrap().is_empty());
}

#[test]
fn beginning_and_committing_are_made_again() {
    let s = setup();
    let begin = BeginAsset {
        id: id(18),
        size: 4,
        sha256: Bytes(vec![19; 32]),
        epoch: 2,
    };
    s.fake.fail().answer(200, &upload());
    s.api.begin_asset(&begin).unwrap();
    assert_eq!(s.fake.sent().len(), 2);

    let s = setup();
    s.fake.answer(502, &json!(null)).answer(200, &asset());
    s.api.commit_asset(&id(18)).unwrap();
    assert_eq!(s.fake.sent().len(), 2);
}

#[test]
fn a_refusal_is_not_made_again() {
    let s = setup();
    s.fake
        .answer(429, &json!({"error": "rate_limited", "retry_after": 60}));
    let error = s.api.record("note", "s3ssion").unwrap_err();
    assert_eq!(
        error,
        Error::RateLimited {
            retry_after: Some(Duration::from_secs(60))
        }
    );
    assert_eq!(s.fake.sent().len(), 1);
    assert!(s.pauses.lock().unwrap().is_empty());
}

#[test]
fn a_redirect_is_not_followed() {
    let s = setup();
    s.fake.empty(302);
    assert_eq!(s.api.account().unwrap_err(), Error::Status(302));
    assert_eq!(s.fake.sent().len(), 1);
}

// What is refused before sending.

#[test]
fn a_body_over_the_api_s_limit_is_not_sent() {
    let s = setup();
    let put = PutRecord {
        if_version: 0,
        schema: 1,
        body: Bytes(vec![0; REQUEST_LIMIT]),
        deleted: false,
    };
    assert_eq!(
        s.api.put_record("note", "s3ssion", &put).unwrap_err(),
        Error::TooLarge
    );
    assert!(s.fake.sent().is_empty());
}

#[test]
fn names_outside_the_design_s_forms_are_not_sent() {
    let s = setup();
    for (kind, id) in [
        ("Note", "ok"),
        ("note", "a/b"),
        ("note", ""),
        ("note", ".."),
    ] {
        let error = s.api.record(kind, id).unwrap_err();
        assert!(matches!(error, Error::NotSent(_)), "{kind} {id}: {error:?}");
    }
    assert!(matches!(
        s.api.records(Some("../x"), None).unwrap_err(),
        Error::NotSent(_)
    ));
    let orphan = HistoryQuery {
        id: Some("abc"),
        ..HistoryQuery::default()
    };
    assert!(matches!(
        s.api.history(&orphan).unwrap_err(),
        Error::NotSent(_)
    ));
    assert!(s.fake.sent().is_empty());
}

#[test]
fn an_answer_that_is_not_the_endpoint_s_type_is_invalid() {
    let s = setup();
    s.fake.answer(200, &json!({"records": "no"}));
    assert!(matches!(
        s.api.records(None, None).unwrap_err(),
        Error::Invalid(_)
    ));
}

// The address.

#[test]
fn the_api_is_on_the_issuer_s_origin_over_https() {
    let api = |address: &str| Api::new(address, Fake::default(), Tokens::default());
    assert_eq!(api("https://chord.example/").unwrap().base(), BASE);
    assert_eq!(api("https://chord.example/issuer/").unwrap().base(), BASE);
    assert_eq!(
        api("http://127.0.0.1:8123/").unwrap().base(),
        "http://127.0.0.1:8123"
    );
    for refused in [
        "http://chord.example/",
        "ftp://chord.example/",
        "https://user@chord.example/",
        "not a url",
    ] {
        assert!(
            matches!(api(refused).unwrap_err(), Error::Address(_)),
            "{refused}"
        );
    }
}

// Presigned transfers.

#[test]
fn an_upload_puts_the_bytes_with_the_upload_s_headers_and_no_token() {
    let s = setup();
    s.fake.empty(200);
    s.api.upload(upload(), b"seal").unwrap();

    let sent = s.fake.only();
    assert_eq!(sent.method, Method::Put);
    assert_eq!(sent.url, upload().url);
    assert_eq!(sent.body.as_deref(), Some(&b"seal"[..]));
    assert_eq!(
        sent.headers,
        BTreeMap::from([("x-amz-checksum-sha256".into(), "c3VtCg==".into())])
    );
    assert!(sent.timeout >= CALL_TIMEOUT);
}

#[test]
fn an_upload_refused_or_unreachable_says_nothing_of_its_address() {
    let s = setup();
    s.fake.empty(403);
    assert_eq!(
        s.api.upload(upload(), b"seal").unwrap_err(),
        Error::Storage(403)
    );
    assert_eq!(s.fake.sent().len(), 1);

    let s = setup();
    s.fake.fail();
    let error = s.api.upload(upload(), b"seal").unwrap_err();
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("secret-signature"), "{shown}");
    assert!(!shown.contains("bucket.example"), "{shown}");
    assert_eq!(s.fake.sent().len(), 1);

    let request = Request {
        method: Method::Put,
        url: upload().url,
        headers: Vec::new(),
        body: None,
        limit: 0,
        timeout: CALL_TIMEOUT,
    };
    let shown = format!("{request:?}");
    assert!(!shown.contains("secret-signature"), "{shown}");
}

#[test]
fn an_upload_that_cannot_succeed_is_not_sent() {
    let s = setup();
    let expired = Upload {
        expires: 1,
        ..upload()
    };
    assert_eq!(s.api.upload(expired, b"seal").unwrap_err(), Error::Expired);
    assert!(matches!(
        s.api.upload(upload(), b"longer").unwrap_err(),
        Error::NotSent(_)
    ));
    let plain = Upload {
        url: "http://bucket.example/o/key".into(),
        ..upload()
    };
    assert!(matches!(
        s.api.upload(plain, b"seal").unwrap_err(),
        Error::Address(_)
    ));
    assert!(s.fake.sent().is_empty());
}

#[test]
fn a_download_reads_the_size_listed_and_no_more() {
    let s = setup();
    s.fake.bytes(200, b"seal");
    assert_eq!(s.api.download(download(), 4).unwrap(), b"seal");
    let sent = s.fake.only();
    assert_eq!(
        (sent.method, sent.url.as_str()),
        (Method::Get, download().url.as_str())
    );
    assert_eq!(sent.limit, 4);
    assert!(sent.headers.is_empty());

    let s = setup();
    s.fake.empty(200);
    assert!(matches!(
        s.api.download(download(), 4).unwrap_err(),
        Error::Invalid(_)
    ));
    let s = setup();
    s.fake.empty(404);
    assert_eq!(
        s.api.download(download(), 4).unwrap_err(),
        Error::Storage(404)
    );
    let expired = Download {
        expires: 1,
        ..download()
    };
    assert_eq!(s.api.download(expired, 4).unwrap_err(), Error::Expired);
}

#[test]
fn a_presigned_address_is_plain_http_on_loopback_only_for_a_loopback_api() {
    let loopback = [
        "http://127.0.0.1:9/o/key?X-Amz-Signature=s",
        "http://[::1]:9/o/key?X-Amz-Signature=s",
    ];
    let s = setup();
    for url in loopback {
        let put = Upload {
            url: url.into(),
            ..upload()
        };
        assert!(matches!(
            s.api.upload(put, b"seal").unwrap_err(),
            Error::Address(_)
        ));
        let get = Download {
            url: url.into(),
            expires: u64::MAX,
        };
        assert!(matches!(
            s.api.download(get, 4).unwrap_err(),
            Error::Address(_)
        ));
    }
    assert!(s.fake.sent().is_empty());

    let fake = Fake::default();
    let api = Api::new("http://127.0.0.1:8123/", fake.clone(), Tokens::default()).unwrap();
    for url in loopback {
        fake.empty(200);
        let put = Upload {
            url: url.into(),
            ..upload()
        };
        api.upload(put, b"seal").unwrap();
        fake.bytes(200, b"seal");
        let get = Download {
            url: url.into(),
            expires: u64::MAX,
        };
        assert_eq!(api.download(get, 4).unwrap(), b"seal");
    }
    assert_eq!(fake.sent().len(), 4);
}

#[test]
fn a_transfer_over_the_largest_object_is_not_sent() {
    let s = setup();
    assert!(matches!(
        s.api.download(download(), TRANSFER_LIMIT + 1).unwrap_err(),
        Error::Invalid(_)
    ));
    let large = vec![0u8; TRANSFER_LIMIT as usize + 1];
    let long = Upload {
        headers: BTreeMap::new(),
        ..upload()
    };
    assert!(matches!(
        s.api.upload(long, &large).unwrap_err(),
        Error::NotSent(_)
    ));
    assert!(s.fake.sent().is_empty());

    let s = setup();
    s.fake.bytes(200, &vec![0u8; TRANSFER_LIMIT as usize]);
    assert_eq!(
        s.api.download(download(), TRANSFER_LIMIT).unwrap().len() as u64,
        TRANSFER_LIMIT
    );
    assert_eq!(s.fake.only().limit, TRANSFER_LIMIT);
}

// The real transport.

/// What a one-request server on the loopback read, and answers with
/// `answer`.
fn serve_once(answer: impl Into<String>) -> (String, thread::JoinHandle<(String, Vec<u8>)>) {
    let answer = answer.into();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            head.push_str(&line);
        }
        let length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        reader.get_mut().write_all(answer.as_bytes()).unwrap();
        (head, body)
    });
    (address, handle)
}

#[test]
fn the_transport_sends_any_method_with_headers_and_a_body() {
    let (address, server) = serve_once("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
    let request = Request {
        method: Method::Patch,
        url: format!("{address}/v1/devices/me"),
        headers: vec![(
            "Authorization".into(),
            Zeroizing::new("Bearer token-1".into()),
        )],
        body: Some(Zeroizing::new(b"{\"a\":1}".to_vec())),
        limit: 64,
        timeout: CALL_TIMEOUT,
    };
    let response = Ureq::new().send(&request).unwrap();
    assert_eq!(
        (response.status, response.body.as_slice()),
        (200, &b"{}"[..])
    );
    let (head, body) = server.join().unwrap();
    assert!(
        head.starts_with("PATCH /v1/devices/me HTTP/1.1\r\n"),
        "{head}"
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer token-1"),
        "{head}"
    );
    assert_eq!(body, b"{\"a\":1}");
}

#[test]
fn the_transport_follows_no_redirect_and_reads_no_more_than_its_limit() {
    let (address, server) = serve_once(
        "HTTP/1.1 302 Found\r\nLocation: https://elsewhere.example/\r\nContent-Length: 0\r\n\r\n",
    );
    let request = |url: String, limit| Request {
        method: Method::Get,
        url,
        headers: Vec::new(),
        body: None,
        limit,
        timeout: CALL_TIMEOUT,
    };
    let response = Ureq::new().send(&request(address.clone(), 64)).unwrap();
    assert_eq!(response.status, 302);
    server.join().unwrap();

    let (address, server) = serve_once("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n0123456789");
    assert!(Ureq::new().send(&request(address, 4)).is_err());
    server.join().unwrap();
}

fn removal(seq: u32) -> crate::account_crypto::wire::RemovalStatement {
    crate::account_crypto::wire::RemovalStatement {
        seq,
        previous: Fixed::from([seq as u8; 32]),
        removed: id(7),
        by: id(2),
        created: 40 + u64::from(seq),
        signature: signature(seq as u8),
        by_certificate: Some(certificate()),
    }
}

fn relay_config() -> crate::account_crypto::wire::RelayConfig {
    use crate::account_crypto::wire::{RelayConfig, RelayState};
    RelayConfig {
        ticket: None,
        state: RelayState::On,
        host: "relay.chord.example".into(),
        port: 443,
        websocket_path: "/mqtt".into(),
        authorizer: None,
        topic_prefix: "chord/v1".into(),
        max_publishes_per_second: 80,
        max_bytes_per_second: 409_600,
        max_frame_bytes: 122_880,
        min_chord_version: "1.0.0".into(),
    }
}

/// A server that knows device 2 as registered, and a client sending as it.
fn registered_server() -> (Fake, super::fake::server::Server, Api) {
    let fake = Fake::default();
    let server = super::fake::server::Server::default();
    server.serve(&fake);
    server.state().devices.insert(id(2), device());
    let api = super::fake::api_as(&fake, 2);
    (fake, server, api)
}

#[test]
fn the_relay_endpoint_reads_the_relay_config() {
    let (fake, server, api) = registered_server();
    server.state().relay = Some(relay_config());

    assert_eq!(api.relay().unwrap(), relay_config());
    let sent = fake.last();
    assert_eq!(sent.method, Method::Get);
    assert_eq!(sent.path(), "/v1/relay");
    assert_eq!(sent.timeout, std::time::Duration::from_secs(5));

    server.state().devices.clear();
    assert_eq!(api.relay().unwrap_err(), Error::DeviceRequired);
}

#[test]
fn removals_are_read_a_page_at_a_time_from_after() {
    let (fake, server, api) = registered_server();
    server.state().removals = (1..=5).map(removal).collect();

    let first = api.removals(0, Some(2)).unwrap();
    assert_eq!(first.removals, vec![removal(1), removal(2)]);
    assert_eq!(first.next, Some(2));
    assert_eq!(fake.last().path(), "/v1/devices/removals?after=0&limit=2");

    let rest = api.removals(first.next.unwrap(), None).unwrap();
    assert_eq!(rest.removals, vec![removal(3), removal(4), removal(5)]);
    assert_eq!(rest.next, None);
    assert_eq!(fake.last().path(), "/v1/devices/removals?after=2");

    server.state().removals.push(removal(6));
    let appended = api.removals(5, None).unwrap();
    assert_eq!(appended.removals, vec![removal(6)]);
    assert_eq!(api.removals(6, None).unwrap().removals, vec![]);
}

#[test]
fn notification_calls_send_only_sealed_bytes_and_bodyless_updates() {
    use crate::account_crypto::wire::{
        CreateNotification, Notification, NotificationState, NOTIFICATION_ENVELOPE_BYTES,
    };
    let s = setup();
    let event = CreateNotification {
        id: id(7),
        sealed: Bytes(vec![1; NOTIFICATION_ENVELOPE_BYTES]),
    };
    let accepted = Notification {
        id: event.id,
        host: id(1),
        state: NotificationState::Waiting,
        created: 1,
        expires: 86401,
        sealed: None,
    };
    s.fake.answer(200, &accepted).empty(204).empty(204);
    assert_eq!(s.api.create_notification(&event).unwrap(), accepted);
    s.api.notification_seen(&event.id).unwrap();
    s.api.resolve_notification(&event.id).unwrap();
    let calls = s.fake.sent();
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().all(|c| c.method == Method::Post));
    assert_eq!(calls[0].path(), "/v1/notifications");
    assert_eq!(calls[0].json(), json!(event));
    for (call, action) in calls[1..].iter().zip(["seen", "resolve"]) {
        assert_eq!(
            call.path(),
            format!("/v1/notifications/{}/{action}", event.id)
        );
        assert!(call.body.is_none());
    }
}

#[test]
fn relay_unavailable_returns_the_delay_without_an_http_retry() {
    let s = setup();
    s.fake
        .answer(503, &json!({"error":"relay_unavailable","retry_after":7}));
    assert!(matches!(s.api.relay(), Err(Error::RelayUnavailable(after)) if after.as_secs() == 7));
    assert_eq!(s.fake.sent().len(), 1);
}
