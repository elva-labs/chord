//! The core's client of the account's sync API against the API's own
//! handlers, on DynamoDB Local. The client's requests are turned into the
//! events API Gateway hands the API's function, with the claims its JWT
//! authorizer would pass and the header CloudFront adds, and the function's
//! answers back into responses, so both sides' reading of the wire crate
//! and of each endpoint is checked with no network and no AWS.
//!
//! The tests are ignored by default, since they need the server's
//! repository and DynamoDB Local. To run them:
//!
//! ```text
//! docker run --rm -d -p 8000:8000 amazon/dynamodb-local:3.3.2
//! AWS_ENDPOINT_URL_DYNAMODB=http://localhost:8000 AWS_REGION=eu-north-1 \
//!   AWS_ACCESS_KEY_ID=local AWS_SECRET_ACCESS_KEY=local \
//!   cargo test --manifest-path src-tauri/crates/account-contract/Cargo.toml -- --ignored
//! ```
//!
//! The tests write to the endpoint `AWS_ENDPOINT_URL_DYNAMODB` names: each
//! one creates a table of its own, `chord-contract-*`, and deletes it when
//! it ends, on a best effort. Point it only at a DynamoDB Local that holds
//! nothing that matters.
//!
//! The API's stand-in for S3 hands out `memory:` addresses that are never
//! fetched, which the client refuses as not https, so the objects are put
//! into the stand-in directly, as the API's own tests do.
// Helpers used only by the unix tests are dead code in a Windows test build, which CI compiles with warnings denied.
#![cfg_attr(all(test, not(unix)), allow(dead_code))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use aws_sdk_dynamodb::types::{
    AttributeDefinition, AttributeValue, BillingMode, GlobalSecondaryIndex, KeySchemaElement,
    KeyType, Projection, ProjectionType, ScalarAttributeType,
};
use chord_account_api::storage::{Memory, Object};
use chord_account_api::{handle, App, Clock, Config, Keys, Queue, Relay, Storage};
use chord_core::account_api::{Api, Error, HistoryQuery, TokenSource};
use chord_core::account_crypto::wire::{
    AccountSettings, AnswerPairing, BeginAsset, BeginSegment, Bytes, Change, CreateKeys,
    DeviceCertificate, FinishPairing, Fixed, Id, Keyring, PairingOutcome, PairingState, Platform,
    PutRecord, RegisterDevice, RemoveDevice, StartPairing, Upload,
};
use chord_core::account_crypto::{
    device::{certify, DeviceKeys},
    envelope::{open_tombstone, seal_tombstone, RecordPlace},
    key::AccountKey,
    keyring::{EpochKey, EpochKeys},
    removals::{sign_removal, RemovalLog},
    AccountSecrets,
};
use chord_core::account_signin::http::{Failure, Http, Request, Response};
use chord_core::account_signin::Error as SignInError;
use serde_json::{json, Value};
use zeroize::Zeroizing;

const NOW: u64 = 1_800_000_000;
const SECRET: &str = "the-origin-secret";
const BASE: &str = "https://chord.test";

/// The stack the API's handlers run on, the size its own tests use:
/// unoptimised, the AWS SDK and `ml-dsa` need more than a test thread has.
const HANDLER_STACK: usize = 16 * 1024 * 1024;

static TABLES: AtomicU32 = AtomicU32::new(0);

/// The API's function on a table of its own, with the account the issuer
/// would have made.
struct Server {
    app: App,
    bucket: Memory,
    runtime: tokio::runtime::Runtime,
    table: String,
    account: Id,
    secrets: AccountSecrets,
}

impl Drop for Server {
    /// Deletes the table this server made. A table that cannot be deleted
    /// is left, since nothing waits on it.
    fn drop(&mut self) {
        let _ = self
            .runtime
            .block_on(self.app.db.delete_table().table_name(&self.table).send());
    }
}

impl Server {
    fn start(settings: &[(&str, &str)]) -> Arc<Server> {
        assert!(
            std::env::var_os("AWS_ENDPOINT_URL_DYNAMODB").is_some(),
            "AWS_ENDPOINT_URL_DYNAMODB names DynamoDB Local"
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let account = Id::from([0xA0; 16]);
        let table = format!(
            "chord-contract-{}-{}",
            std::process::id(),
            TABLES.fetch_add(1, Ordering::SeqCst)
        );
        let db = runtime.block_on(async {
            let sdk = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
            let db = aws_sdk_dynamodb::Client::new(&sdk);
            create_table(&db, &table).await;
            put_account(&db, &table, account).await;
            db
        });
        let mut env: HashMap<String, String> = settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        env.insert("CHORD_ACCOUNT_TABLE".into(), table.clone());
        env.insert("CHORD_ORIGIN_SECRET".into(), SECRET.into());
        env.entry("CHORD_MIN_VERSION".into())
            // Below every Chord, pre-releases of 1.0.0 included.
            .or_insert_with(|| "0.1.0".into());
        let config = Config::from_lookup(|name| env.get(name).cloned()).unwrap();
        let bucket = Memory::default();
        Arc::new(Server {
            app: App {
                db,
                storage: Storage::Memory(bucket.clone()),
                // As in a service with no relay and nothing sent to phones.
                relay: Relay::NONE,
                tickets: None,
                keys: Keys::default(),
                queue: Queue::None,
                fcm: None,
                apns: HashMap::new(),
                config,
                clock: Clock::fixed(NOW),
            },
            bucket,
            runtime,
            table,
            account,
            secrets: AccountKey::from_bytes(&mut [7; 16]).derive(&account),
        })
    }

    /// A client for the machine whose sign-in gave it `device` at
    /// `auth_time`.
    fn machine(self: &Arc<Self>, device: Id, auth_time: u64) -> (Api, Tokens) {
        let tokens = Tokens::signed_in(self.account, device, auth_time);
        let gateway = Gateway(self.clone());
        (Api::new(BASE, gateway, tokens.clone()).unwrap(), tokens)
    }

    /// The first machine, which sets the account's keys up.
    fn first_machine(self: &Arc<Self>, device: Id) -> Api {
        let (api, _) = self.machine(device, NOW - 60);
        api.create_account_keys(&self.create_keys(device)).unwrap();
        api
    }

    fn create_keys(&self, device: Id) -> CreateKeys {
        CreateKeys {
            aspk: self.secrets.aspk(),
            keyring: Keyring {
                latest: 1,
                wrapped: Bytes(vec![1; 48]),
                older: Vec::new(),
            },
            device: self.registration(device),
        }
    }

    fn certificate(&self, device: Id) -> DeviceCertificate {
        let keys = DeviceKeys::generate();
        certify(
            &self.secrets.ask,
            &self.account,
            &device,
            &keys.dsk_public(),
            &keys.dxk_public(),
            NOW,
        )
    }

    fn registration(&self, device: Id) -> RegisterDevice {
        RegisterDevice {
            certificate: self.certificate(device),
            platform: Platform::Macos,
            chord_version: "1.4.0".into(),
            label: Bytes(vec![6; 64]),
            collects_messages: false,
            collects_parts: false,
        }
    }

    /// Puts the object an upload names, as the storage would on a PUT.
    fn put(&self, upload: &Upload, size: u64, sha256: [u8; 32]) {
        let key = upload
            .url
            .strip_prefix("memory:put:")
            .expect("an address of the stand-in");
        self.bucket.put(
            key,
            Object {
                size,
                sha256: Some(sha256),
            },
        );
    }
}

async fn create_table(db: &aws_sdk_dynamodb::Client, table: &str) {
    let attribute = |name: &str, kind| {
        AttributeDefinition::builder()
            .attribute_name(name)
            .attribute_type(kind)
            .build()
            .unwrap()
    };
    let key = |name: &str, kind| {
        KeySchemaElement::builder()
            .attribute_name(name)
            .key_type(kind)
            .build()
            .unwrap()
    };
    db.create_table()
        .table_name(table)
        .billing_mode(BillingMode::PayPerRequest)
        .attribute_definitions(attribute("pk", ScalarAttributeType::S))
        .attribute_definitions(attribute("sk", ScalarAttributeType::S))
        .attribute_definitions(attribute("sweep_pk", ScalarAttributeType::S))
        .attribute_definitions(attribute("sweep_due", ScalarAttributeType::N))
        .key_schema(key("pk", KeyType::Hash))
        .key_schema(key("sk", KeyType::Range))
        .global_secondary_indexes(
            GlobalSecondaryIndex::builder()
                .index_name("sweep")
                .key_schema(key("sweep_pk", KeyType::Hash))
                .key_schema(key("sweep_due", KeyType::Range))
                .projection(
                    Projection::builder()
                        .projection_type(ProjectionType::KeysOnly)
                        .build(),
                )
                .build()
                .unwrap(),
        )
        .send()
        .await
        .expect("the table is created");
}

/// The account's `META` item as the issuer writes it when it creates one.
async fn put_account(db: &aws_sdk_dynamodb::Client, table: &str, account: Id) {
    let number = |value: u64| AttributeValue::N(value.to_string());
    db.put_item()
        .table_name(table)
        .item("pk", AttributeValue::S(format!("ACCOUNT#{account}")))
        .item("sk", AttributeValue::S("META".into()))
        .item("created", number(NOW - 3600))
        .item("github_hash", AttributeValue::S("hash".into()))
        .item("signed_out_at", number(0))
        .item("feed", number(0))
        .item("feed_floor", number(0))
        .item("devices_version", number(0))
        .item("records", number(0))
        .item("record_bytes", number(0))
        .item("transcript_bytes", number(0))
        .item("assets", number(0))
        .item("asset_bytes", number(0))
        .item("devices", number(0))
        .item("schemas", AttributeValue::M(HashMap::new()))
        .item("settings", AttributeValue::M(HashMap::new()))
        .item("sweep_pk", AttributeValue::S("SWEEP".into()))
        .item("sweep_due", number(NOW - 3600 + 86_400))
        .send()
        .await
        .expect("the META item is written");
}

/// API Gateway and CloudFront in front of the function. A token is
/// `<sub>.<did>.<auth_time>`, which stands for the claims the authorizer
/// would read from a JWT; any other token passes no claims, which the API
/// refuses as unauthorized.
struct Gateway(Arc<Server>);

impl Http for Gateway {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let url = url::Url::parse(&request.url).map_err(|_| Failure("not a URL".into()))?;
        assert_eq!(
            url.origin().ascii_serialization(),
            BASE,
            "only the API is called"
        );
        let mut headers: HashMap<String, String> = HashMap::new();
        let mut claims = Value::Null;
        for (name, value) in &request.headers {
            let name = name.to_ascii_lowercase();
            if name == "authorization" {
                let token = value.strip_prefix("Bearer ").expect("a bearer token");
                if let [sub, did, auth_time] = token.split('.').collect::<Vec<_>>()[..] {
                    claims = json!({"sub": sub, "did": did, "auth_time": auth_time});
                }
            } else {
                headers.insert(name, value.to_string());
            }
        }
        headers.insert("x-chord-origin-secret".into(), SECRET.into());
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let body = request
            .body
            .as_ref()
            .map(|body| String::from_utf8(body.to_vec()).expect("a JSON body"));
        let mut context = json!({"http": {"method": request.method.as_str()}});
        if !claims.is_null() {
            context["authorizer"] = json!({"jwt": {"claims": claims}});
        }
        let event = json!({
            "version": "2.0",
            "rawPath": url.path(),
            "headers": headers,
            "queryStringParameters": query,
            "requestContext": context,
            "body": body,
            "isBase64Encoded": false,
        });
        let server = &self.0;
        let answer = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(HANDLER_STACK)
                .spawn_scoped(scope, || {
                    server.runtime.block_on(handle(&server.app, event))
                })
                .unwrap()
                .join()
                .expect("the API answers")
        });
        let status = answer["statusCode"].as_u64().expect("a status") as u16;
        let body = answer["body"]
            .as_str()
            .unwrap_or_default()
            .as_bytes()
            .to_vec();
        assert!(
            body.len() as u64 <= request.limit,
            "an answer over the read bound"
        );
        Ok(Response {
            status,
            body: Zeroizing::new(body),
        })
    }
}

/// A sign-in's tokens: a token that stands for its claims, which can be
/// made stale to see it renewed.
#[derive(Clone)]
struct Tokens(Arc<Mutex<TokenState>>);

struct TokenState {
    good: String,
    current: String,
    renewals: u32,
}

impl Tokens {
    fn signed_in(account: Id, device: Id, auth_time: u64) -> Tokens {
        let good = format!("{account}.{device}.{auth_time}");
        Tokens(Arc::new(Mutex::new(TokenState {
            current: good.clone(),
            good,
            renewals: 0,
        })))
    }

    fn make_stale(&self) {
        self.0.lock().unwrap().current = "stale".into();
    }

    fn renewals(&self) -> u32 {
        self.0.lock().unwrap().renewals
    }
}

impl TokenSource for Tokens {
    fn access_token(&self) -> Result<Zeroizing<String>, SignInError> {
        Ok(Zeroizing::new(self.0.lock().unwrap().current.clone()))
    }

    fn renew_access_token(&self, _stale: &str) -> Result<Zeroizing<String>, SignInError> {
        let mut state = self.0.lock().unwrap();
        state.renewals += 1;
        state.current = state.good.clone();
        Ok(Zeroizing::new(state.current.clone()))
    }
}

fn record(body: &[u8], if_version: u64) -> PutRecord {
    PutRecord {
        if_version,
        schema: 1,
        body: Bytes(body.to_vec()),
        deleted: false,
    }
}

#[test]
#[ignore = "needs DynamoDB Local and the account's repository"]
fn keys_devices_records_and_the_feed() {
    let server = Server::start(&[]);
    let (a, b) = (Id::from([1; 16]), Id::from([2; 16]));
    let (first, first_tokens) = server.machine(a, NOW - 60);

    let account = first.account().unwrap();
    assert_eq!(account.id, server.account);
    assert_eq!(first.account_keys(None).unwrap_err(), Error::NoKeys);
    assert_eq!(first.devices().unwrap_err(), Error::DeviceRequired);

    let create = server.create_keys(a);
    assert_eq!(first.create_account_keys(&create).unwrap().id, a);
    assert_eq!(
        first.create_account_keys(&create).unwrap_err(),
        Error::KeysExist
    );
    assert_eq!(first.account_keys(None).unwrap().aspk, create.aspk);

    // A token the API refuses is renewed once and the call made again.
    first_tokens.make_stale();
    assert_eq!(first.devices().unwrap().devices.len(), 1);
    assert_eq!(first_tokens.renewals(), 1);

    let (second, _) = server.machine(b, NOW - 60);
    assert_eq!(
        second.register_device(&server.registration(b)).unwrap().id,
        b
    );
    assert_eq!(first.devices().unwrap().devices.len(), 2);

    // Records, a conflict with the record as it is now, the feed.
    let written = first.put_record("note", "s1", &record(b"one", 0)).unwrap();
    assert_eq!(written.version, 1);
    let Error::Conflict {
        current: Some(current),
    } = second
        .put_record("note", "s1", &record(b"two", 0))
        .unwrap_err()
    else {
        panic!("a conflict with the current record");
    };
    assert_eq!(current.record().version, 1);
    assert_eq!(current.record().body, Some(Bytes(b"one".to_vec())));
    assert_eq!(
        second
            .put_record("note", "s1", &record(b"two", 1))
            .unwrap()
            .version,
        2
    );
    assert_eq!(
        first.record("note", "s1").unwrap().body,
        Some(Bytes(b"two".to_vec()))
    );

    let mut listed = Vec::new();
    let mut after = None;
    loop {
        let page = first.records(Some("note"), after.as_deref()).unwrap();
        listed.extend(page.records);
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(listed.len(), 1);

    let changes = first.changes(0, Some(500)).unwrap();
    assert!(changes
        .changes
        .iter()
        .any(|change| matches!(change, Change::Record { record, .. } if record.id == "s1")));
    assert!(changes
        .changes
        .iter()
        .any(|change| matches!(change, Change::Device { .. })));

    let keys = EpochKeys::first();
    let place = RecordPlace {
        account: &server.account,
        kind: "note",
        id: "s1",
        version: 3,
        schema: 1,
    };
    let json = br#"{"t":"0001800000000000-0001"}"#;
    let tombstone = seal_tombstone(&keys, &place, json).unwrap();
    let deletion = PutRecord {
        deleted: true,
        ..record(&tombstone, 2)
    };
    assert_eq!(
        first.put_record("note", "s1", &deletion).unwrap().version,
        3
    );
    let stored = first.record("note", "s1").unwrap();
    assert!(stored.deleted);
    assert_eq!(stored.body.as_ref().unwrap().as_slice(), tombstone);
    assert_eq!(
        open_tombstone(&keys, &place, stored.body.as_ref().unwrap().as_slice()).unwrap(),
        json
    );
    let listed = first.records(Some("note"), None).unwrap();
    assert_eq!(listed.records, vec![stored]);
    let history = first
        .history(&HistoryQuery {
            kind: Some("note"),
            id: Some("s1"),
            ..HistoryQuery::default()
        })
        .unwrap();
    assert_eq!(history.entries.len(), 2);
    assert_eq!(
        first.history_record("note", "s1", 1).unwrap().body,
        Some(Bytes(b"one".to_vec()))
    );

    let settings = AccountSettings {
        transcript_retention_days: Some(30),
    };
    assert_eq!(first.put_account_settings(&settings).unwrap(), settings);
    assert_eq!(first.account().unwrap().settings, settings);

    // Removing a machine shuts it out at once.
    first.remove_device(&b, &Default::default()).unwrap();
    assert_eq!(second.devices().unwrap_err(), Error::DeviceRemoved);

    // Deleting the account needs a recent sign-in.
    let (stale_sign_in, _) = server.machine(a, NOW - 3600);
    assert_eq!(
        stale_sign_in.delete_account().unwrap_err(),
        Error::SignInRequired
    );

    first.sign_out_everywhere(&Default::default()).unwrap();
    assert_eq!(first.account().unwrap_err(), Error::SignedOutEverywhere);
}

#[test]
#[ignore = "needs DynamoDB Local and the account's repository"]
fn a_signed_removal_is_taken_and_read_back_as_one_that_verifies() {
    let server = Server::start(&[]);
    let [a, b, c] = [1, 2, 3].map(|n| Id::from([n; 16]));
    let keys = DeviceKeys::generate();
    let (first, _) = server.machine(a, NOW - 60);
    let mut create = server.create_keys(a);
    create.device.certificate = certify(
        &server.secrets.ask,
        &server.account,
        &a,
        &keys.dsk_public(),
        &keys.dxk_public(),
        NOW,
    );
    first.create_account_keys(&create).unwrap();
    for device in [b, c] {
        let (other, _) = server.machine(device, NOW - 60);
        other.register_device(&server.registration(device)).unwrap();
    }

    let empty = first.devices().unwrap().removals;
    let signed = |head, device| RemoveDevice {
        removal: Some(sign_removal(&keys, &server.account, head, device, &a, NOW)),
    };
    first.remove_device(&b, &signed(&empty, &b)).unwrap();

    // One that does not continue the log removes nothing, and one signed
    // after the new head does.
    assert_eq!(
        first.remove_device(&c, &signed(&empty, &c)).unwrap_err(),
        Error::DevicesChanged
    );
    let head = first.devices().unwrap().removals;
    first.remove_device(&c, &signed(&head, &c)).unwrap();

    let page = first.removals(0, None).unwrap();
    let mut log = RemovalLog::default();
    let taken = log.take(&server.account, &[server.secrets.aspk()], &page.removals);
    assert_eq!((taken.added, taken.refused), (2, None));
    assert!(log.removes(&b) && log.removes(&c));
    assert_eq!(log.head(), first.devices().unwrap().removals);
}

#[test]
#[ignore = "needs DynamoDB Local and the account's repository"]
fn a_pairing_from_start_to_mismatch() {
    let server = Server::start(&[]);
    let (a, joiner) = (Id::from([1; 16]), Id::from([3; 16]));
    let approver = server.first_machine(a);
    let (joining, _) = server.machine(joiner, NOW - 60);

    let id = Id::from([9; 16]);
    let start = StartPairing {
        pairing_id: id,
        msg_a: Bytes(vec![4; 33]),
        xwing: DeviceKeys::generate().dxk_public(),
        platform: Platform::Linux,
        chord_version: "1.4.0".into(),
    };
    assert_eq!(
        joining.start_pairing(&start).unwrap().state,
        PairingState::Pending
    );
    assert_eq!(approver.pairings().unwrap().pairings.len(), 1);

    let answer = AnswerPairing {
        msg_b: Bytes(vec![5; 33]),
        enc: Fixed::from([6; 1120]),
        sealed: Fixed::from([7; 56]),
    };
    let answered = approver.answer_pairing(&id, &answer).unwrap();
    assert_eq!(answered.state, PairingState::Answered);
    let read = joining.pairing(&id).unwrap();
    assert_eq!(
        (read.msg_b, read.enc, read.sealed),
        (Some(answer.msg_b), Some(answer.enc), Some(answer.sealed))
    );

    let mismatch = FinishPairing {
        outcome: PairingOutcome::Mismatch,
    };
    assert_eq!(
        joining.finish_pairing(&id, &mismatch).unwrap().state,
        PairingState::Mismatch
    );
    assert_eq!(
        joining.finish_pairing(&id, &mismatch).unwrap_err(),
        Error::PairingClosed
    );
    assert_eq!(
        approver
            .decline_pairing(&id, &Default::default())
            .unwrap_err(),
        Error::PairingClosed
    );
}

#[test]
#[ignore = "needs DynamoDB Local and the account's repository"]
fn a_transcript_and_an_asset_through_their_uploads() {
    let server = Server::start(&[]);
    let a = Id::from([1; 16]);
    let machine = server.first_machine(a);

    let session = Id::from([8; 16]);
    let begin = BeginSegment {
        seq: 1,
        size: 10,
        sha256: Bytes(vec![2; 32]),
        epoch: 1,
        base: false,
        more: false,
    };
    let upload = machine.begin_segment(&session, &begin).unwrap();
    assert!(matches!(
        machine.upload(upload.clone(), &[0; 10]).unwrap_err(),
        Error::Address(_)
    ));
    // Begun again, the same upload with a new address.
    assert_eq!(
        machine.begin_segment(&session, &begin).unwrap().url,
        upload.url
    );
    server.put(&upload, 10, [2; 32]);
    let committed = machine.commit_segment(&session, 1).unwrap();
    assert_eq!(committed.transcript.segment_count, 1);
    // Committed again, the transcript as it is.
    assert_eq!(
        machine.commit_segment(&session, 1).unwrap().transcript,
        committed.transcript
    );
    assert_eq!(machine.transcript(&session).unwrap().segments.len(), 1);
    assert!(machine
        .segment(&session, 1)
        .unwrap()
        .url
        .starts_with("memory:get:"));
    let page = machine.transcripts(None).unwrap();
    assert_eq!(page.transcripts.len(), 1);
    machine.delete_transcript(&session).unwrap();
    assert!(machine.transcript(&session).unwrap().removed_at.is_some());
    let evicted = machine
        .evict_transcripts(&chord_core::account_crypto::wire::EvictTranscripts {
            older_than: NOW + 1,
        })
        .unwrap();
    assert!(evicted.evicted.is_empty());

    let asset = Id::from([7; 16]);
    let begin = BeginAsset {
        id: asset,
        size: 5,
        sha256: Bytes(vec![3; 32]),
        epoch: 1,
    };
    let upload = machine.begin_asset(&begin).unwrap();
    server.put(&upload, 5, [3; 32]);
    assert_eq!(machine.commit_asset(&asset).unwrap().size, 5);
    assert_eq!(
        machine.begin_asset(&begin).unwrap_err(),
        Error::Conflict { current: None }
    );
    assert_eq!(machine.assets().unwrap().assets.len(), 1);
    assert!(machine
        .asset(&asset)
        .unwrap()
        .url
        .starts_with("memory:get:"));
    machine.delete_asset(&asset).unwrap();
    assert!(machine.assets().unwrap().assets.is_empty());
}

#[test]
#[ignore = "needs DynamoDB Local and the account's repository"]
fn limits_and_versions_are_refused_as_variants() {
    let server = Server::start(&[("CHORD_LIMIT_PAIRINGS_PER_HOUR", "1")]);
    server.first_machine(Id::from([1; 16]));
    let (joining, _) = server.machine(Id::from([3; 16]), NOW - 60);
    let start = |byte: u8| StartPairing {
        pairing_id: Id::from([byte; 16]),
        msg_a: Bytes(vec![4; 33]),
        xwing: DeviceKeys::generate().dxk_public(),
        platform: Platform::Linux,
        chord_version: "1.4.0".into(),
    };
    joining.start_pairing(&start(1)).unwrap();
    let Error::RateLimited {
        retry_after: Some(after),
    } = joining.start_pairing(&start(2)).unwrap_err()
    else {
        panic!("a rate limit with when to try again");
    };
    assert!(after.as_secs() > 0);

    let server = Server::start(&[("CHORD_MIN_VERSION", "99.0.0")]);
    let (machine, _) = server.machine(Id::from([1; 16]), NOW - 60);
    assert_eq!(
        machine.account().unwrap_err(),
        Error::UpgradeRequired {
            min_version: Some("99.0.0".into())
        }
    );
    assert!(machine
        .devices()
        .unwrap_err()
        .to_string()
        .contains("99.0.0"));
}

#[test]
#[ignore = "needs DynamoDB Local and the account's repository"]
fn the_design_tombstone_vector_round_trips_through_storage_and_listing() {
    let server = Server::start(&[]);
    let api = server.first_machine(Id::from([1; 16]));
    let vectors: Value =
        serde_json::from_str(include_str!("../../link/src/account_crypto/vectors.json")).unwrap();
    let vector = &vectors["envelope"]["tombstone"];
    let envelope = vector["envelope"].as_str().unwrap();
    let tombstone = hex::decode(envelope).unwrap();
    let json = hex::decode(vector["json"].as_str().unwrap()).unwrap();
    let kind = vector["kind"].as_str().unwrap();
    let id = vector["id"].as_str().unwrap();
    let version = vector["version"].as_u64().unwrap();
    let schema = vector["schema"].as_u64().unwrap() as u32;
    let keys = EpochKeys::from_keys(vec![
        EpochKey::from_bytes(1, &mut [0x11; 32]),
        EpochKey::from_bytes(2, &mut [0x22; 32]),
    ])
    .unwrap();
    let place = RecordPlace {
        account: &server.account,
        kind,
        id,
        version,
        schema,
    };
    for previous in 0..version - 1 {
        api.put_record(kind, id, &record(b"content", previous))
            .unwrap();
    }
    let put = PutRecord {
        if_version: version - 1,
        schema,
        body: Bytes(tombstone.clone()),
        deleted: true,
    };
    assert_eq!(api.put_record(kind, id, &put).unwrap().version, version);
    let read = api.record(kind, id).unwrap();
    assert!(read.deleted);
    assert_eq!(read.body.as_ref().unwrap().as_slice(), tombstone);
    assert_eq!(
        open_tombstone(&keys, &place, read.body.as_ref().unwrap().as_slice()).unwrap(),
        json
    );
    assert_eq!(api.records(Some(kind), None).unwrap().records, vec![read]);
}
