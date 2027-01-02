// Checks of record versions answered by any device: the answer alone, the
// handshake and the check against a stand-in for what a device read, then a
// phone that does not host answering through a broker in the test's own
// process from what its reader holds.

use std::time::Duration;

use serde_json::{json, Value};

use super::*;
use crate::account_crypto::device::{certify, DeviceKeys};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::relay::open;
use crate::account_crypto::removals::{sign_removal, RemovalLog};
use crate::account_crypto::wire::{
    Device, DeviceList, Platform, RemovalHead, SigningPublicKey, Topic,
};
use crate::account_crypto::AccountSigningKey;
use crate::relay::session::Opening as Pending;
use crate::relay_client::RANGE;

const UNIX: u64 = 1_800_000_000;

fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

/// A device that follows `agent` records alone: it read version 7 of
/// `4f2c` and the deletion at version 3 of `gone`, and no other.
struct Follows;

impl RecordVersions for Follows {
    fn versions(&self, records: &[(&str, &str)]) -> Vec<Option<Version>> {
        records
            .iter()
            .map(|&(kind, id)| {
                if kind != "agent" {
                    return None;
                }
                Some(match id {
                    "4f2c" => Version {
                        version: 7,
                        deleted: false,
                    },
                    "gone" => Version {
                        version: 3,
                        deleted: true,
                    },
                    _ => Version {
                        version: 0,
                        deleted: false,
                    },
                })
            })
            .collect()
    }
}

const QUESTION: &str = r#"{"check":1,"records":[{"kind":"agent","id":"4f2c"},{"kind":"agent","id":"gone"},{"kind":"agent","id":"new"},{"kind":"theme","id":"9a"}]}"#;

fn answered() -> Value {
    json!({"check": 1, "records": [
        {"kind": "agent", "id": "4f2c", "version": 7, "deleted": false},
        {"kind": "agent", "id": "gone", "version": 3, "deleted": true},
        {"kind": "agent", "id": "new", "version": 0, "deleted": false},
        {"kind": "theme", "id": "9a"},
    ]})
}

#[test]
fn a_check_is_answered_with_the_versions_read_and_none_for_kinds_not_followed() {
    let answer = check_answer(QUESTION, &Follows).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&answer).unwrap(), answered());
    let none = check_answer(QUESTION, &NoRecords).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&none).unwrap(),
        json!({"check": 1, "records": [
            {"kind": "agent", "id": "4f2c"},
            {"kind": "agent", "id": "gone"},
            {"kind": "agent", "id": "new"},
            {"kind": "theme", "id": "9a"},
        ]})
    );
}

/// Counts the times it is asked, and what.
#[derive(Default)]
struct Counted(std::sync::Mutex<Vec<usize>>);

impl RecordVersions for Counted {
    fn versions(&self, records: &[(&str, &str)]) -> Vec<Option<Version>> {
        self.0.lock().unwrap().push(records.len());
        Follows.versions(records)
    }
}

#[test]
fn a_check_asks_for_all_its_records_at_once() {
    let counted = Counted::default();
    let answer = check_answer(QUESTION, &counted).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&answer).unwrap(), answered());
    assert_eq!(*counted.0.lock().unwrap(), [4]);
}

#[test]
fn a_check_question_that_does_not_read_gets_no_answer() {
    assert_eq!(check_answer("not json", &Follows), None);
    assert_eq!(check_answer(r#"{"check":2,"records":[]}"#, &Follows), None);
    assert_eq!(
        check_answer(r#"{"check":1,"records":[{"kind":"agent"}]}"#, &Follows),
        None
    );
    let many: Vec<_> = (0..=CHECK_RECORDS)
        .map(|n| json!({"kind": "agent", "id": n.to_string()}))
        .collect();
    assert_eq!(
        check_answer(&json!({"check": 1, "records": many}).to_string(), &Follows),
        None
    );
    assert_eq!(
        check_answer(r#"{"check":1,"records":[]}"#, &Follows).as_deref(),
        Some(r#"{"check":1,"records":[]}"#)
    );
}

struct Machine {
    id: Id,
    keys: DeviceKeys,
    device: Device,
}

fn ask() -> AccountSigningKey {
    AccountKey::from_bytes(&mut [1; 16]).derive(&id(0xa0)).ask
}

fn machine(byte: u8, ask: &AccountSigningKey) -> Machine {
    let keys = DeviceKeys::generate();
    let certificate = certify(
        ask,
        &id(0xa0),
        &id(byte),
        &keys.dsk_public(),
        &keys.dxk_public(),
        UNIX,
    );
    Machine {
        id: id(byte),
        device: Device {
            id: id(byte),
            certificate,
            platform: Platform::Android,
            chord_version: "1.0.0".into(),
            label: Default::default(),
            registered: UNIX,
            last_seen: UNIX,
            current: false,
            added_by: None,
            collects_messages: false,
            collects_parts: false,
        },
        keys,
    }
}

/// A phone, the desktop that asks it, and another device the phone holds a
/// removal of.
struct Account {
    aspk: SigningPublicKey,
    phone: Machine,
    desktop: Machine,
    removed: Machine,
    removals: RemovalLog,
}

fn account() -> Account {
    let ask = ask();
    let (phone, desktop, removed) = (
        machine(0x70, &ask),
        machine(0xd1, &ask),
        machine(0x33, &ask),
    );
    let mut statement = sign_removal(
        &desktop.keys,
        &id(0xa0),
        &RemovalHead::EMPTY,
        &removed.id,
        &desktop.id,
        UNIX,
    );
    statement.by_certificate = Some(desktop.device.certificate.clone());
    let mut removals = RemovalLog::default();
    removals.take(&id(0xa0), &[ask.public()], &[statement]);
    Account {
        aspk: ask.public(),
        phone,
        desktop,
        removed,
        removals,
    }
}

impl Account {
    fn me(&self) -> Identity {
        Identity {
            account: id(0xa0),
            device: self.phone.id,
            keys: DeviceKeys::from_secrets(&self.phone.keys.secrets()),
            aspks: vec![self.aspk.clone()],
        }
    }

    fn peers(&self) -> Peers {
        let list = DeviceList {
            rotation_device_proof: None,
            devices: [&self.phone, &self.desktop, &self.removed]
                .iter()
                .map(|m| m.device.clone())
                .collect(),
            version: 1,
            removals: RemovalHead::EMPTY,
        };
        Peers::new(
            &id(0xa0),
            &self.aspk,
            &list,
            self.removals.clone(),
            Vec::new(),
        )
    }

    /// `from`'s `open` of a session of `purpose` to the phone.
    fn open(
        &self,
        from: &Machine,
        session: Id,
        purpose: Purpose,
        t0: Instant,
    ) -> (Pending, Vec<u8>) {
        let ends = SessionEnds {
            account: id(0xa0),
            client: from.id,
            host: self.phone.id,
            session,
        };
        let (pending, body) = open(
            &from.keys,
            &ends,
            &self.phone.keys.dxk_public(),
            UNIX,
            purpose,
            RANGE,
        )
        .unwrap();
        (Pending::new(pending, t0), body)
    }
}

fn opening<'a>(me: &'a Identity, peers: &'a Peers, withheld: bool) -> Opening<'a> {
    Opening {
        me,
        peers,
        withheld,
        protocol: RANGE,
        chord_version: "1.0.0",
    }
}

/// Reads `frames` on the asking side, and answers the lines and the end.
fn read(
    client: &mut Session,
    frames: &[(Id, Vec<u8>)],
    now: Instant,
) -> (Vec<Incoming>, Option<End>) {
    let mut lines = Vec::new();
    let mut end = None;
    for (_, frame) in frames {
        let (header, body) = FrameHeader::parse(frame).unwrap();
        let received = client.receive(&header, body, now);
        lines.extend(received.incoming);
        end = end.or(received.end);
    }
    (lines, end)
}

#[test]
fn a_check_is_taken_answered_once_and_closed() {
    let account = account();
    let (me, peers) = (account.me(), account.peers());
    let t0 = Instant::now();
    let mut seen = SeenOpens::default();
    let mut checks = Checks::new(Arc::new(Follows));
    let session = id(0x5c);

    let (pending, opened) = account.open(&account.desktop, session, Purpose::Check, t0);
    let accepted = opening(&me, &peers, false)
        .take(&mut seen, account.desktop.id, session, &opened, t0, UNIX)
        .ok()
        .unwrap();
    assert!(accepted.check);
    let (header, answer) = FrameHeader::parse(&accepted.frame).unwrap();
    assert_eq!(header.kind, FrameKind::Accept);
    let (mut client, _) = pending
        .finish(&account.phone.keys.dsk_public(), answer, t0)
        .unwrap();
    checks.take(account.desktop.id, session, accepted.keys, t0);
    assert!(checks.holds(&session));

    let now = t0 + Duration::from_millis(10);
    let frames = client
        .send(&Outgoing::Message(QUESTION.into()), now)
        .unwrap();
    let (header, body) = FrameHeader::parse(&frames[0]).unwrap();
    // A frame of the check from another device is not taken.
    assert!(checks
        .heard(account.removed.id, &header, body, now)
        .is_empty());
    let out = checks.heard(account.desktop.id, &header, body, now);
    assert!(out.iter().all(|(to, _)| *to == account.desktop.id));
    let (lines, end) = read(&mut client, &out, now);
    let [Incoming::Line(line)] = lines.as_slice() else {
        panic!("one answer: {lines:?}");
    };
    assert_eq!(serde_json::from_str::<Value>(line).unwrap(), answered());
    assert_eq!(end, Some(End::Closed(CloseReason::Done)));
    assert!(!checks.holds(&session));
    assert_eq!(checks.deadline(), None);

    // The same `open` again is refused.
    let again =
        opening(&me, &peers, false).take(&mut seen, account.desktop.id, session, &opened, t0, UNIX);
    assert_eq!(again.err(), Some(CloseReason::HandshakeFailed));
}

#[test]
fn a_question_that_does_not_read_closes_the_check_as_unreadable() {
    let account = account();
    let (me, peers) = (account.me(), account.peers());
    let t0 = Instant::now();
    let mut checks = Checks::new(Arc::new(Follows));
    let session = id(0x5d);
    let (pending, body) = account.open(&account.desktop, session, Purpose::Check, t0);
    let accepted = opening(&me, &peers, false)
        .take(
            &mut SeenOpens::default(),
            account.desktop.id,
            session,
            &body,
            t0,
            UNIX,
        )
        .ok()
        .unwrap();
    let (_, answer) = FrameHeader::parse(&accepted.frame).unwrap();
    let (mut client, _) = pending
        .finish(&account.phone.keys.dsk_public(), answer, t0)
        .unwrap();
    checks.take(account.desktop.id, session, accepted.keys, t0);

    let frames = client
        .send(&Outgoing::Message("not a check".into()), t0)
        .unwrap();
    let (header, body) = FrameHeader::parse(&frames[0]).unwrap();
    let out = checks.heard(account.desktop.id, &header, body, t0);
    let (lines, end) = read(&mut client, &out, t0);
    assert!(lines.is_empty());
    assert_eq!(end, Some(End::Closed(CloseReason::Unreadable)));
}

#[test]
fn a_session_is_told_apart_and_who_may_not_open_is_refused_with_why() {
    let account = account();
    let (me, peers) = (account.me(), account.peers());
    let t0 = Instant::now();
    let mut seen = SeenOpens::default();
    let stranger = machine(0x99, &ask());

    let (_, body) = account.open(&account.desktop, id(1), Purpose::Session, t0);
    let accepted = opening(&me, &peers, false)
        .take(&mut seen, account.desktop.id, id(1), &body, t0, UNIX)
        .ok()
        .unwrap();
    assert!(!accepted.check);

    let (_, body) = account.open(&account.desktop, id(2), Purpose::Check, t0);
    let withheld =
        opening(&me, &peers, true).take(&mut seen, account.desktop.id, id(2), &body, t0, UNIX);
    assert_eq!(withheld.err(), Some(CloseReason::NotAllowed));

    let (_, body) = account.open(&account.removed, id(3), Purpose::Check, t0);
    let removed =
        opening(&me, &peers, false).take(&mut seen, account.removed.id, id(3), &body, t0, UNIX);
    assert_eq!(removed.err(), Some(CloseReason::NotAllowed));

    let (_, body) = account.open(&stranger, id(4), Purpose::Check, t0);
    let unlisted = opening(&me, &peers, false).take(&mut seen, stranger.id, id(4), &body, t0, UNIX);
    assert_eq!(unlisted.err(), Some(CloseReason::NotAllowed));

    let (_, body) = account.open(&account.desktop, id(5), Purpose::Unknown(9), t0);
    let unknown =
        opening(&me, &peers, false).take(&mut seen, account.desktop.id, id(5), &body, t0, UNIX);
    assert_eq!(unknown.err(), Some(CloseReason::NotAllowed));
}

#[test]
fn checks_are_closed_by_device() {
    let account = account();
    let (me, peers) = (account.me(), account.peers());
    let t0 = Instant::now();
    let mut seen = SeenOpens::default();
    let mut checks = Checks::new(Arc::new(NoRecords));
    for session in [id(1), id(2)] {
        let (_, body) = account.open(&account.desktop, session, Purpose::Check, t0);
        let accepted = opening(&me, &peers, false)
            .take(&mut seen, account.desktop.id, session, &body, t0, UNIX)
            .ok()
            .unwrap();
        checks.take(account.desktop.id, session, accepted.keys, t0);
    }
    assert!(checks
        .close(|device| (*device == account.removed.id).then_some(CloseReason::Removed))
        .is_empty());
    let closed = checks.close(|_| Some(CloseReason::Removed));
    assert_eq!(closed.len(), 2);
    assert!(!checks.holds(&id(1)) && !checks.holds(&id(2)));
}

/// A phone that does not host, signed in on the fake API, answers a
/// desktop's check through the broker from what its reader holds, and
/// refuses a session of Chord's protocol with why.
mod through_the_broker {
    use std::sync::mpsc;

    use super::*;
    use crate::account_api::fake::machine::id as api_id;
    use crate::account_crypto::wire::{RelayConfig, RelayState, MAX_FRAME_BYTES, TOPIC_PREFIX};
    use crate::account_records::tests::Bench;
    use crate::relay::fake_broker::{Broker, PATIENCE};
    use crate::relay::mqtt::{Carrier, ConnectOptions, Connection, Heard};
    use crate::relay_client::{
        map_path, removals_path, ClientAccount, NoHost, RelayClient, Standing,
    };
    use crate::scratch::Scratch;

    fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < PATIENCE, "waited for {what}");
            std::thread::park_timeout(Duration::from_millis(5));
        }
    }

    /// The desktop's own connection to the broker, which asks the phone.
    struct Desktop {
        connection: Connection,
        heard: mpsc::Receiver<Heard>,
        keys: DeviceKeys,
    }

    impl Desktop {
        /// The next frame of one of `kinds` the phone sent it.
        fn next(&self, phone: Id, kinds: &[FrameKind]) -> (FrameHeader, Vec<u8>) {
            let start = Instant::now();
            loop {
                let left = PATIENCE.saturating_sub(start.elapsed());
                match self.heard.recv_timeout(left) {
                    Ok(Heard::Frame {
                        topic: Topic::Device { from, .. },
                        frame,
                    }) if from == phone => {
                        let (header, body) = FrameHeader::parse(&frame).unwrap();
                        if kinds.contains(&header.kind) {
                            return (header, body.to_vec());
                        }
                    }
                    Ok(Heard::Ended(ending)) => {
                        panic!("the desktop's connection ended: {ending:?}")
                    }
                    Ok(_) => {}
                    Err(_) => panic!("waited for one of {kinds:?} from the phone"),
                }
            }
        }
    }

    struct World {
        bench: Bench,
        _broker: Broker,
        _scratch: Scratch,
        phone: RelayClient<NoHost>,
        desktop: Desktop,
    }

    impl Drop for World {
        fn drop(&mut self) {
            self.phone.stop();
        }
    }

    fn world() -> World {
        let bench = Bench::new();
        bench.put(bench.sealed("look", "main", 4, 4, json!({"palette": "dusk"})));
        bench.put(bench.deleted("theme", "t1", 2));
        bench.reader.refresh().unwrap();

        let broker = Broker::start(false);
        bench.desk.server.state().relay = Some(RelayConfig {
            ticket: None,
            state: RelayState::On,
            host: "127.0.0.1".into(),
            port: broker.port,
            websocket_path: "/mqtt".into(),
            authorizer: None,
            topic_prefix: TOPIC_PREFIX.into(),
            max_publishes_per_second: 100,
            max_bytes_per_second: 1 << 20,
            max_frame_bytes: MAX_FRAME_BYTES as u32,
            min_chord_version: "1.0.0".into(),
        });
        let token = bench.client.access_token().unwrap();
        broker.allow(api_id(1), bench.device, &token);
        broker.allow(api_id(1), api_id(2), "desktop-token");

        let scratch = Scratch::new("relay-checks");
        let phone = RelayClient::start(
            Arc::new(ClientAccount::new(bench.client.clone())),
            NoHost,
            vec![Carrier::PlainTcp],
            map_path(scratch.path()),
            removals_path(scratch.path()),
            Arc::new(Reader::new(bench.client.clone())),
            Arc::new(|| {}),
        );
        until("the phone is connected", || {
            phone.standing() == Standing::Connected
        });

        let mut connection = Connection::connect(&ConnectOptions {
            host: "127.0.0.1".into(),
            port: broker.port,
            websocket_path: "/mqtt".into(),
            carrier: Carrier::PlainTcp,
            account: api_id(1),
            device: api_id(2),
            chord_version: "1.0.0".into(),
            token: "desktop-token".into(),
            connection: 1,
            timeout: PATIENCE,
        })
        .unwrap();
        let heard = connection.take_heard();
        let keys = bench.desk.world.record().device_keys().unwrap().clone();
        World {
            bench,
            _broker: broker,
            _scratch: scratch,
            phone,
            desktop: Desktop {
                connection,
                heard,
                keys,
            },
        }
    }

    impl World {
        /// The desktop's `open` of a session of `purpose` to the phone.
        fn open(&self, session: Id, purpose: Purpose) -> Pending {
            let phone_keys = self.bench.phone.store.load().unwrap().unwrap();
            let phone_keys = phone_keys.device_keys().unwrap();
            let ends = SessionEnds {
                account: api_id(1),
                client: api_id(2),
                host: self.bench.device,
                session,
            };
            let (pending, body) = open(
                &self.desktop.keys,
                &ends,
                &phone_keys.dxk_public(),
                crate::relay_client::run::unix_now(),
                purpose,
                RANGE,
            )
            .unwrap();
            self.desktop
                .connection
                .publish(
                    Some(self.bench.device),
                    handshake_frame(FrameKind::Open, session, &body),
                )
                .unwrap();
            Pending::new(pending, Instant::now())
        }

        fn phone_dsk(&self) -> SigningPublicKey {
            let record = self.bench.phone.store.load().unwrap().unwrap();
            record.device_keys().unwrap().dsk_public()
        }
    }

    #[test]
    fn a_new_answer_while_credentials_are_queued_requires_fresh_preparation() {
        let world = world();
        let lookup = crate::relay_client::lookup::Lookup::default();
        let api = ClientAccount::new(world.bench.client.clone());
        let device = world.bench.device;
        let prepare = || {
            lookup
                .prepare(&api, api_id(1), device, Carrier::PlainTcp, 2, None)
                .unwrap()
        };
        let first = prepare();
        lookup.read(device, Instant::now, &api, None, || 0).unwrap();
        let mut carrier = 0;
        assert!(lookup.finish(first, &mut carrier).unwrap().is_none());
        assert_eq!(carrier, 0);

        let next = prepare();
        lookup.refused();
        assert!(lookup.finish(next, &mut carrier).is_err());
    }

    #[test]
    fn late_presence_cannot_make_a_renewed_desktop_go_offline() {
        use crate::account_crypto::relay::{sign_here, Here};
        use crate::account_crypto::wire::{here_flags, NO_SESSION};
        let world = world();
        let desktop = api_id(2);
        let send = |frame| world.desktop.connection.publish(None, frame).unwrap();
        for counter in [2, 1] {
            let here = Here {
                flags: here_flags::OPENABLE,
                frames_oldest: 1,
                frames_newest: 1,
                protocol: RANGE,
                chord_version: env!("CARGO_PKG_VERSION").to_string(),
                time: crate::relay_client::run::unix_now(),
                removals: RemovalLog::default().head(),
            };
            let body = sign_here(&world.desktop.keys, &api_id(1), &desktop, counter, &here);
            send(
                FrameHeader {
                    kind: FrameKind::Here,
                    session: NO_SESSION,
                    counter,
                }
                .frame(&body)
                .unwrap(),
            );
        }
        send(crate::relay::mqtt::gone_frame(1));
        // A reply on the same connection fences all three presence frames.
        let _pending = world.open(id(0x5c), Purpose::Check);
        world.desktop.next(world.bench.device, &[FrameKind::Accept]);
        assert!(world.phone.heard()[&desktop].online);
        send(crate::relay::mqtt::gone_frame(2));
        until("the current will", || !world.phone.heard()[&desktop].online);
    }

    #[test]
    fn a_phone_answers_a_check_from_its_reader_and_refuses_a_session() {
        let world = world();
        let phone = world.bench.device;

        let pending = world.open(id(0x5c), Purpose::Check);
        let (_, accept) = world.desktop.next(phone, &[FrameKind::Accept]);
        let (mut session, _) = pending
            .finish(&world.phone_dsk(), &accept, Instant::now())
            .unwrap();
        let question = json!({"check": 1, "records": [
            {"kind": "look", "id": "main"},
            {"kind": "theme", "id": "t1"},
            {"kind": "session", "id": "never"},
            {"kind": "agent", "id": "a1"},
        ]});
        for frame in session
            .send(&Outgoing::Message(question.to_string()), Instant::now())
            .unwrap()
        {
            world
                .desktop
                .connection
                .publish(Some(phone), frame)
                .unwrap();
        }
        let mut lines = Vec::new();
        let end = loop {
            let (header, body) = world
                .desktop
                .next(phone, &[FrameKind::Data, FrameKind::Close]);
            let received = session.receive(&header, &body, Instant::now());
            lines.extend(received.incoming);
            if let Some(end) = received.end {
                break end;
            }
        };
        let [Incoming::Line(answer)] = lines.as_slice() else {
            panic!("one answer: {lines:?}");
        };
        assert_eq!(
            serde_json::from_str::<Value>(answer).unwrap(),
            json!({"check": 1, "records": [
                {"kind": "look", "id": "main", "version": 4, "deleted": false},
                {"kind": "theme", "id": "t1", "version": 2, "deleted": true},
                {"kind": "session", "id": "never"},
                {"kind": "agent", "id": "a1"},
            ]})
        );
        assert_eq!(end, End::Closed(CloseReason::Done));

        let _ = world.open(id(0x5e), Purpose::Session);
        let (header, body) = world.desktop.next(phone, &[FrameKind::Close]);
        assert_eq!((header.session, header.counter), (id(0x5e), 0));
        assert_eq!(CloseReason::from(body[0]), CloseReason::NotAllowed);
    }

    impl World {
        /// A check the desktop opened as `session` and the phone took, with
        /// no question asked yet: the desktop's end of it.
        fn held_check(&self, session: Id) -> Session {
            let pending = self.open(session, Purpose::Check);
            let (_, accept) = self.desktop.next(self.bench.device, &[FrameKind::Accept]);
            let (session, _) = pending
                .finish(&self.phone_dsk(), &accept, Instant::now())
                .unwrap();
            session
        }

        /// How the phone ended the check the desktop holds as `session`.
        fn ended(&self, session: &mut Session) -> End {
            let (header, body) = self.desktop.next(self.bench.device, &[FrameKind::Close]);
            session
                .receive(&header, &body, Instant::now())
                .end
                .expect("the check ends")
        }
    }

    #[test]
    fn a_held_check_is_closed_once_the_asking_device_leaves_the_account() {
        let world = world();
        let mut check = world.held_check(id(0x61));
        {
            let mut state = world.bench.desk.server.state();
            state.devices.remove(&api_id(2));
            state.devices_version += 1;
        }
        world.phone.look();
        assert_eq!(world.ended(&mut check), End::Closed(CloseReason::Removed));
    }

    #[test]
    fn a_held_check_is_closed_once_the_phone_signs_out() {
        let world = world();
        let mut check = world.held_check(id(0x62));
        world.bench.reader.sign_out().unwrap();
        world.phone.look();
        assert_eq!(world.ended(&mut check), End::Closed(CloseReason::Removed));
    }
}
