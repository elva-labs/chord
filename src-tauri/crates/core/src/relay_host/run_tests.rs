// The host's runner against a broker in the test's own process, beside a
// daemon of its own: a device of the account connects as a client with its
// own connection, opens the host, and talks to the daemon's hub through it.

use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::bridge::{incoming_line, outgoing};
use super::test_support::{
    account, ask, id, listed, machine, opening, removal, Address, Machine, UNIX,
};
use super::{Handle, HostAccount, Identity, Runner, Status, Token, Unready};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::relay::{sign_here, Here, ProtocolRange};
use crate::account_crypto::removals::statement_hash;
use crate::account_crypto::wire::{
    here_flags, CloseReason, DeviceList, FrameHeader, FrameKind, Id, RelayConfig, RelayState,
    RemovalHead, RemovalPage, RemovalStatement, RotationStatement, SigningPublicKey, Topic,
    MAX_FRAME_BYTES, NO_SESSION, TOPIC_PREFIX,
};
use crate::daemon::Served;
use crate::hub::{Hub, Limits};
use crate::protocol::{PROTOCOL, PROTOCOL_OLDEST};
use crate::relay::fake_broker::{Broker, PATIENCE};
use crate::relay::mqtt::{Carrier, ConnectOptions, Connection, Heard};
use crate::relay::session::{End, Session};
use crate::scratch::Scratch;
use crate::Core;

const RANGE: ProtocolRange = ProtocolRange {
    oldest: PROTOCOL_OLDEST,
    newest: PROTOCOL,
};

const HOST_TOKEN: &str = "host-token";
const CLIENT_TOKEN: &str = "client-token";
const MACHINE: &str = "machine-under-test";

/// The account as the host reads it: signed in as `host`, the relay on at
/// the broker's port, and the devices and removals the test gives.
struct FakeAccount {
    access: Mutex<std::sync::Weak<chord_link::account_store::Access>>,
    first_list: Mutex<Option<DeviceList>>,
    local_error: Option<Unready>,
    device: Id,
    keys: DeviceKeys,
    /// The ASPKs the account had, the first first: the last is the one
    /// trusted, and each leads to the next by a rotation statement.
    aspks: Mutex<Vec<SigningPublicKey>>,
    state: Mutex<RelayState>,
    address: Address,
    elapsed: Mutex<Duration>,
    /// Switch the next lookup after this attempt has read the old address.
    switch_during_setup: Mutex<Option<(u16, bool)>>,
    devices: DeviceList,
    removals: Vec<RemovalStatement>,
    /// Sent to when something may wait in the mailbox.
    mail: mpsc::Sender<()>,
}

impl HostAccount for FakeAccount {
    fn watch_access(&self, access: &Arc<chord_link::account_store::Access>) {
        *self.access.lock().unwrap() = Arc::downgrade(access);
    }

    fn identity(&self) -> Result<Identity, Unready> {
        Ok(Identity {
            account: account(),
            device: self.device,
            keys: DeviceKeys::from_secrets(&self.keys.secrets()),
            aspks: vec![self.aspks.lock().unwrap().last().unwrap().clone()],
        })
    }

    fn follow_keys(
        &self,
        from: &SigningPublicKey,
    ) -> Result<Option<Vec<SigningPublicKey>>, Unready> {
        let aspks = self.aspks.lock().unwrap();
        Ok(aspks
            .iter()
            .position(|aspk| aspk == from)
            .map(|at| aspks[at + 1..].iter().rev().cloned().collect()))
    }

    fn token(&self, _stale: Option<&str>) -> Result<Token, Unready> {
        Ok(Token {
            access: Zeroizing::new(HOST_TOKEN.to_string()),
            iat: UNIX,
            exp: UNIX + 60 * 60,
        })
    }

    fn relay(&self) -> Result<RelayConfig, Unready> {
        Ok(RelayConfig {
            ticket: None,
            state: *self.state.lock().unwrap(),
            host: "127.0.0.1".into(),
            port: self.address.read()?,
            websocket_path: "/mqtt".into(),
            authorizer: None,
            topic_prefix: TOPIC_PREFIX.into(),
            max_publishes_per_second: 100,
            max_bytes_per_second: 1 << 20,
            max_frame_bytes: MAX_FRAME_BYTES as u32,
            min_chord_version: "1.0.0".into(),
        })
    }

    fn authority_now(&self) -> Option<Duration> {
        Some(*self.elapsed.lock().unwrap())
    }

    fn devices(&self) -> Result<DeviceList, Unready> {
        *self.elapsed.lock().unwrap() += Duration::from_secs(1);
        if let Some((port, fail)) = self.switch_during_setup.lock().unwrap().take() {
            self.address.set(Some(port));
            if fail {
                return Err(Unready::Failed("device list unavailable".into()));
            }
        }
        Ok(self
            .first_list
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| self.devices.clone()))
    }

    fn removals(&self, after: u32) -> Result<RemovalPage, Unready> {
        Ok(RemovalPage {
            removals: self
                .removals
                .iter()
                .filter(|statement| statement.seq > after)
                .cloned()
                .collect(),
            next: None,
        })
    }

    fn local_removals(&self, _: &Identity) -> Result<(Option<RemovalStatement>, Vec<Id>), Unready> {
        match &self.local_error {
            Some(error) => Err(error.clone()),
            None => Ok((None, vec![])),
        }
    }

    fn removed_here(&self) -> Vec<Id> {
        Vec::new()
    }

    fn mail(&self) {
        let _ = self.mail.send(());
    }
}

/// A runner hosting a daemon over the broker, and a device of the account
/// connected to the broker as a client.
struct Hosting {
    fake: Arc<FakeAccount>,
    _broker: Broker,
    _scratch: Scratch,
    host: Machine,
    client: Machine,
    connection: Connection,
    status: Arc<Status>,
    served: Arc<Served>,
    mail: mpsc::Receiver<()>,
}

/// Starts the runner once the client is connected, with the client's
/// removal on the account's log when `removed`, and waits for the host's
/// `here`.
fn hosting(removed: bool) -> (Hosting, Handle) {
    hosting_with(removed, None, None)
}

/// [`hosting`], with what the runner restarts and updates the daemon with.
fn hosting_with(
    removed: bool,
    restart: Option<Arc<dyn Fn() + Send + Sync>>,
    update: Option<super::UpdateHere>,
) -> (Hosting, Handle) {
    hosting_beside(removed, restart, update, None)
}

/// [`hosting_with`], beside a daemon whose disk holds the build `disk`
/// reads.
fn hosting_beside(
    removed: bool,
    restart: Option<Arc<dyn Fn() + Send + Sync>>,
    update: Option<super::UpdateHere>,
    disk: Option<crate::daemon::DiskVersion>,
) -> (Hosting, Handle) {
    hosting_reading(restart, update, disk, |client, remover| {
        if removed {
            vec![removal(remover, &client.id)]
        } else {
            Vec::new()
        }
    })
}

/// [`hosting_beside`], reading the log of removals `log` makes of the
/// client and another device of the account.
fn hosting_reading(
    restart: Option<Arc<dyn Fn() + Send + Sync>>,
    update: Option<super::UpdateHere>,
    disk: Option<crate::daemon::DiskVersion>,
    log: impl FnOnce(&Machine, &Machine) -> Vec<RemovalStatement>,
) -> (Hosting, Handle) {
    let ask = ask(1);
    let host = machine(0x40, &ask);
    let client = machine(0xc1, &ask);
    let remover = machine(0x02, &ask);
    let removals = log(&client, &remover);

    let broker = Broker::start(false);
    broker.allow(account(), host.id, HOST_TOKEN);
    broker.allow(account(), client.id, CLIENT_TOKEN);
    let connection = Connection::connect(&ConnectOptions {
        host: "127.0.0.1".into(),
        port: broker.port,
        websocket_path: "/mqtt".into(),
        carrier: Carrier::PlainTcp,
        account: account(),
        device: client.id,
        chord_version: "1.0.0".into(),
        token: CLIENT_TOKEN.into(),
        connection: 1_800_000_000_000,
        timeout: PATIENCE,
    })
    .unwrap();

    crate::scratch::isolate();
    let hub = Hub::new(Limits::default());
    let core = Arc::new(Core::new(hub.clone()));
    let served = Served::new(core, hub, Duration::from_secs(60), None);
    let status = Arc::new(Status::default());
    served.host_over_relay(MACHINE, Arc::clone(&status));
    if let Some(disk) = disk {
        served.know_disk(disk);
    }

    let scratch = Scratch::new("relay-host-run");
    let (tells, mail) = mpsc::channel();
    let fake = FakeAccount {
        access: Mutex::default(),
        first_list: Mutex::default(),
        local_error: None,
        device: host.id,
        keys: DeviceKeys::from_secrets(&host.keys.secrets()),
        aspks: Mutex::new(vec![ask.public()]),
        elapsed: Mutex::default(),
        switch_during_setup: Mutex::default(),
        state: Mutex::new(RelayState::On),
        address: Address::new(broker.port),
        devices: listed(&[&host, &client, &remover]),
        removals,
        mail: tells,
    };
    let fake = Arc::new(fake);
    let handle = Runner {
        account: fake.clone(),
        served: Arc::clone(&served),
        status: Arc::clone(&status),
        removals: super::removals_path(&scratch),
        carriers: vec![Carrier::PlainTcp],
        restart,
        update,
    }
    .start();

    let hosting = Hosting {
        fake,
        _broker: broker,
        _scratch: scratch,
        host,
        client,
        connection,
        status,
        served,
        mail,
    };
    let (_, header, _) = hosting.next_frame(|topic, header| {
        *topic
            == Topic::All {
                account: account(),
                from: hosting.host.id,
            }
            && header.kind == FrameKind::Here
    });
    assert_eq!(header.kind, FrameKind::Here);
    (hosting, handle)
}

impl Hosting {
    /// The next frame the client hears that `wanted` picks, skipping the
    /// rest.
    fn next_frame(
        &self,
        wanted: impl Fn(&Topic, &FrameHeader) -> bool,
    ) -> (Topic, FrameHeader, Vec<u8>) {
        loop {
            let heard = self
                .connection
                .heard()
                .recv_timeout(PATIENCE)
                .expect("a frame for the client");
            let Heard::Frame { topic, frame } = heard else {
                panic!("the client's connection ended: {heard:?}");
            };
            let Ok((header, body)) = FrameHeader::parse(&frame) else {
                continue;
            };
            if wanted(&topic, &header) {
                return (topic, header, body.to_vec());
            }
        }
    }

    /// Says the client's `here` with `removals` as the head it holds.
    fn say_here(&self, removals: RemovalHead) {
        let connection = 1_800_000_000_000;
        let here = Here {
            flags: here_flags::ANSWER,
            frames_oldest: 1,
            frames_newest: 1,
            protocol: RANGE,
            chord_version: "1.0.0".into(),
            time: unix_now(),
            removals,
        };
        let client = &self.client;
        let body = sign_here(&client.keys, &account(), &client.id, connection, &here);
        let frame = FrameHeader {
            kind: FrameKind::Here,
            session: NO_SESSION,
            counter: connection,
        }
        .frame(&body)
        .unwrap();
        self.connection.publish(None, frame).unwrap();
    }

    /// The next frame of `session` from the host to the client.
    fn session_frame(&self, session: Id) -> (FrameHeader, Vec<u8>) {
        let from_host = Topic::Device {
            account: account(),
            to: self.client.id,
            from: self.host.id,
        };
        let (_, header, body) =
            self.next_frame(|topic, header| *topic == from_host && header.session == session);
        (header, body)
    }

    /// Sends the host the client's `open` for `session`, and hands back the
    /// first frame the host answers it with.
    fn open(&self, session: Id) -> (crate::relay::session::Opening, FrameHeader, Vec<u8>) {
        let (opening, frame) = opening(
            &self.client,
            &self.host,
            session,
            Instant::now(),
            unix_now(),
            RANGE,
        );
        self.connection.publish(Some(self.host.id), frame).unwrap();
        let (header, body) = self.session_frame(session);
        (opening, header, body)
    }

    /// Opens `session` and finishes the handshake with the host's `accept`.
    fn opened(&self, session: Id) -> Session {
        let (opening, header, body) = self.open(session);
        assert_eq!(header.kind, FrameKind::Accept);
        let (session, _) = opening
            .finish(&self.host.keys.dsk_public(), &body, Instant::now())
            .unwrap();
        session
    }

    /// Sends a hello over `session` and reads lines until the daemon's
    /// answer to it.
    fn hello(&self, session: &mut Session) -> Value {
        self.hello_with(session, json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL] }))
    }

    /// [`Hosting::hello`] with `params`.
    fn hello_with(&self, session: &mut Session, params: Value) -> Value {
        self.call(
            session,
            json!({ "id": 1, "method": "hello", "params": params }),
        )
    }

    /// Sends `request` over `session` and reads lines until the answer
    /// to it.
    fn call(&self, session: &mut Session, request: Value) -> Value {
        let sent = self.request(session, &request);
        assert!(sent > 0);
        self.answer(session, &request["id"])
    }

    /// Sends `request` over `session`, and says in how many frames.
    fn request(&self, session: &mut Session, request: &Value) -> usize {
        let frames = session
            .send(&outgoing(&request.to_string()), Instant::now())
            .unwrap();
        let sent = frames.len();
        for frame in frames {
            self.connection.publish(Some(self.host.id), frame).unwrap();
        }
        sent
    }

    /// Reads lines of `session` until the answer to the request `id`.
    fn answer(&self, session: &mut Session, id: &Value) -> Value {
        loop {
            let (header, body) = self.session_frame(session.id());
            let received = session.receive(&header, &body, Instant::now());
            for incoming in received.incoming {
                let line: Value = serde_json::from_str(&incoming_line(incoming)).unwrap();
                if line["id"] == *id {
                    return line;
                }
            }
            assert_eq!(received.end, None, "the session ended before the answer");
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Stops the runner, and fails when its thread does not end.
fn stop(handle: Handle) {
    let (done, ended) = mpsc::channel();
    thread::spawn(move || {
        handle.stop();
        let _ = done.send(());
    });
    ended.recv_timeout(PATIENCE).expect("the runner ends");
}

#[test]
fn a_local_sign_out_detaches_the_daemon_and_leaves_the_broker() {
    use chord_link::account_store::{keychain::MemoryKeychain, AccountStore};
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(7));
    hosting.hello(&mut session);
    let store = AccountStore::new(MemoryKeychain::default(), hosting._scratch.path());
    store.enter(&account()).unwrap();
    store.watch_access(&hosting.fake.access.lock().unwrap().upgrade().unwrap());
    *hosting.fake.state.lock().unwrap() = RelayState::Off;
    store.wipe().unwrap();
    // A round trip through the runner, without requesting an account read.
    handle.unknown_here();
    assert_eq!(hosting.status.json()["attached"], json!([]));
    until("signed-out broker connection closed", || {
        !hosting._broker.connected_now(hosting.host.id)
    });
    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_device_of_the_account_opens_the_host_and_the_daemon_answers_its_hello() {
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(0x5e));

    let answer = hosting.hello(&mut session);
    let result = &answer["result"];
    assert!(result["instance"].is_string(), "{answer}");
    assert_eq!(result["machine"], MACHINE);
    assert_eq!(result["account"], json!(account()));
    assert_eq!(
        hosting.status.json()["attached"],
        json!([{ "device": hosting.client.id, "sessions": 1 }])
    );
    assert_eq!(hosting.status.json()["state"], "connected");

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_message_signed_by_another_device_than_the_one_connected_is_refused() {
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(0x5e));
    // What the hello says of the client counts for nothing.
    hosting.hello_with(
        &mut session,
        json!({
            "protocol": [PROTOCOL_OLDEST, PROTOCOL],
            "client": id(0x02),
            "device": id(0x02),
        }),
    );
    let send = |request: u64, from: Id| {
        json!({ "id": request, "method": "integrated_send", "params": {
            "id": "int-none",
            "message": "0b5e6f0a-6a53-4b1c-9a8e-111111111111",
            "text": "Go on",
            "written": 1_800_000_000_000_u64,
            "signed": { "from": from, "written": 1_800_000_000 },
        }})
    };
    let refused = hosting.call(&mut session, send(2, id(0x02)));
    let error = refused["error"].to_string();
    assert!(error.contains("signed by another device"), "{refused}");
    let own = hosting.call(&mut session, send(3, hosting.client.id));
    let error = own["error"].to_string();
    assert!(!error.contains("signed by another device"), "{own}");
    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn the_mailbox_is_read_once_connected_and_when_the_account_says_so() {
    let (hosting, handle) = hosting(false);
    hosting.mail.recv_timeout(PATIENCE).expect("once connected");
    let mail = FrameHeader {
        kind: FrameKind::Mail,
        session: NO_SESSION,
        counter: 0,
    }
    .frame(&[])
    .unwrap();
    // Neither another device nor a device's own word counts.
    hosting
        .connection
        .publish(Some(hosting.host.id), mail.clone())
        .unwrap();
    let to = |to| Topic::ServerTo {
        account: account(),
        to,
    };
    assert!(!super::says_mail(
        &to(hosting.client.id),
        &mail,
        &hosting.host.id
    ));
    let mut session = hosting.opened(id(0x5e));
    hosting.hello(&mut session);
    assert!(hosting.mail.try_recv().is_err());

    let topic = to(hosting.host.id).to_string();
    hosting._broker.deliver(account(), &topic, mail);
    hosting.mail.recv_timeout(PATIENCE).expect("told");
    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_hello_asking_for_an_update_is_answered_by_the_host_which_then_restarts() {
    let (restarted, restarts) = mpsc::channel();
    let restart: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = restarted.send(());
    });
    let update: super::UpdateHere = Arc::new(|| Ok(Some("9.9.9".to_string())));
    let (hosting, handle) = hosting_with(false, Some(restart), Some(update));
    let mut session = hosting.opened(id(0x5e));

    // The host answers whatever protocol the hello names.
    let answer = hosting.hello_with(
        &mut session,
        json!({ "protocol": [99, 99], "update": true }),
    );
    assert_eq!(answer["result"], json!({ "updated": "9.9.9" }), "{answer}");
    restarts
        .recv_timeout(PATIENCE)
        .expect("a restart once answered");

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_daemon_with_a_newer_build_on_its_disk_says_so_over_the_relay_and_steps_aside_once_idle() {
    let probed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let disk: crate::daemon::DiskVersion = {
        let probed = Arc::clone(&probed);
        Box::new(move || {
            probed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some("999.0.0".to_string())
        })
    };
    let (hosting, handle) = hosting_beside(false, None, None, Some(disk));
    let mut session = hosting.opened(id(0x5e));

    let answer = hosting.hello(&mut session);
    assert!(answer["result"]["instance"].is_string(), "{answer}");
    assert_eq!(answer["about"]["waiting"], "999.0.0", "{answer}");
    assert_eq!(
        answer["about"]["running"],
        json!({ "integrated": 0, "ptys": 0 })
    );
    assert_eq!(probed.load(std::sync::atomic::Ordering::SeqCst), 1);

    // The desktop, counting nothing running there, asks it to step aside.
    let retired = hosting.call(&mut session, json!({ "id": 2, "method": "daemon_retire" }));
    assert_eq!(retired["result"], json!({ "retired": true }), "{retired}");
    assert!(
        hosting.served.ended_within(PATIENCE),
        "the daemon ends, for its service to start the build on the disk"
    );
    assert_eq!(hosting.served.wait_quit(), crate::daemon::Quit::Asked);

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_hello_asking_for_a_restart_over_the_relay_restarts_the_daemon() {
    let restarts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (restarted, heard) = mpsc::channel();
    let restart: Arc<dyn Fn() + Send + Sync> = {
        let restarts = Arc::clone(&restarts);
        Arc::new(move || {
            restarts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = restarted.send(());
        })
    };
    let disk: crate::daemon::DiskVersion = Box::new(|| Some("999.0.0".to_string()));
    let (hosting, handle) = hosting_beside(false, Some(restart), None, Some(disk));

    // An opening without the restart restarts nothing.
    let mut first = hosting.opened(id(0x5e));
    let answer = hosting.hello(&mut first);
    assert_eq!(answer["about"]["waiting"], "999.0.0", "{answer}");
    assert_eq!(restarts.load(std::sync::atomic::Ordering::SeqCst), 0);

    let mut second = hosting.opened(id(0x5f));
    hosting.hello_with(
        &mut second,
        json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL], "restart": true }),
    );
    heard.recv_timeout(PATIENCE).expect("a restart");
    assert_eq!(restarts.load(std::sync::atomic::Ordering::SeqCst), 1);

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_hello_asking_for_a_restart_restarts_nothing_where_no_newer_build_waits() {
    let restarts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let restart: Arc<dyn Fn() + Send + Sync> = {
        let restarts = Arc::clone(&restarts);
        Arc::new(move || {
            restarts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })
    };
    // The build on the disk is the one running, as once a restart took it.
    let disk: crate::daemon::DiskVersion = Box::new(|| Some(env!("CARGO_PKG_VERSION").to_string()));
    let (hosting, handle) = hosting_beside(false, Some(restart), None, Some(disk));

    let mut asking = hosting.opened(id(0x5e));
    let answer = hosting.hello_with(
        &mut asking,
        json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL], "restart": true }),
    );
    assert!(answer["about"].get("waiting").is_none(), "{answer}");
    // A later opening is answered only after the host dealt with the
    // first, so by then a restart would have been asked for.
    let mut later = hosting.opened(id(0x5f));
    hosting.hello(&mut later);
    assert_eq!(restarts.load(std::sync::atomic::Ordering::SeqCst), 0);

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn an_update_and_identity_probe_beside_a_live_client_survive_its_reconnect() {
    let (started, running) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = std::sync::Mutex::new(released);
    let update: super::UpdateHere = Arc::new(move || {
        started.send(()).unwrap();
        released.lock().unwrap().recv_timeout(PATIENCE).unwrap();
        Ok(None)
    });
    let (hosting, handle) = hosting_with(false, Some(Arc::new(|| {})), Some(update));
    let mut live = hosting.opened(id(11));
    let greeting = json!({"label":"desktop", "protocol":[PROTOCOL_OLDEST, PROTOCOL]});
    hosting.hello_with(&mut live, greeting.clone());
    let mut update = hosting.opened(id(12));
    hosting.request(
        &mut update,
        &json!({"id":1,"method":"hello","params":{"update":true}}),
    );
    running.recv_timeout(PATIENCE).unwrap();
    let mut probe = hosting.opened(id(13));
    assert_eq!(hosting.hello(&mut probe)["result"]["machine"], MACHINE);
    let ping = json!({"id":2,"method":"ping"});
    assert!(hosting
        .call(&mut live, ping.clone())
        .get("result")
        .is_some());
    let mut next = hosting.opened(id(14));
    hosting.hello_with(&mut next, greeting);
    release.send(()).unwrap();
    assert!(hosting.answer(&mut update, &json!(1))["result"]["current"].is_string());
    assert!(hosting.call(&mut next, ping).get("result").is_some());
    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_second_update_asked_while_one_runs_is_refused_and_the_first_goes_on() {
    let (restarted, restarts) = mpsc::channel();
    let restart: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = restarted.send(());
    });
    let (started, running) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = std::sync::Mutex::new(released);
    let update: super::UpdateHere = Arc::new(move || {
        started.send(()).unwrap();
        released.lock().unwrap().recv_timeout(PATIENCE).unwrap();
        Ok(Some("9.9.9".to_string()))
    });
    let (hosting, handle) = hosting_with(false, Some(restart), Some(update));
    let mut first = hosting.opened(id(0x5e));
    hosting.request(
        &mut first,
        &json!({ "id": 1, "method": "hello", "params": { "update": true } }),
    );
    running
        .recv_timeout(PATIENCE)
        .expect("first update started");
    let mut second = hosting.opened(id(0x5f));
    let refused = hosting.hello_with(&mut second, json!({ "update": true }));
    assert_eq!(
        refused["error"], "Chord on this machine is updating already",
        "{refused}"
    );

    release.send(()).unwrap();
    restarts
        .recv_timeout(PATIENCE)
        .expect("a restart once the first update is in place");

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_host_that_is_not_updated_from_here_says_so_and_keeps_running() {
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(0x5e));

    let answer = hosting.hello_with(&mut session, json!({ "update": true }));
    assert_eq!(
        answer["error"],
        "Chord on this machine is not updated from here"
    );
    assert_eq!(hosting.status.json()["state"], "connected");

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_device_whose_signed_removal_the_account_holds_is_refused_though_still_listed() {
    let (hosting, handle) = hosting(true);

    let (_, header, body) = hosting.open(id(0x5e));
    assert_eq!(header.kind, FrameKind::Close);
    assert_eq!(header.counter, 0);
    assert_eq!(CloseReason::from(body[0]), CloseReason::NotAllowed);
    assert!(hosting.status.json().get("attached").is_none());

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn stopping_the_runner_closes_its_sessions_and_leaves_its_will() {
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(0x5e));
    hosting.hello(&mut session);

    stop(handle);

    // The session closes as the host quits, then the will says it went.
    loop {
        let (header, body) = hosting.session_frame(session.id());
        let received = session.receive(&header, &body, Instant::now());
        if let Some(end) = received.end {
            assert_eq!(end, End::Closed(CloseReason::Quitting));
            break;
        }
    }
    let (_, header, _) = hosting.next_frame(|topic, _| {
        *topic
            == Topic::All {
                account: account(),
                from: hosting.host.id,
            }
    });
    assert_eq!(header.kind, FrameKind::Gone);
    hosting.connection.disconnect();
}

/// Sends `request` over `session` and waits for the broker to hold it for
/// the host's connection: kept until released, or released once a
/// renewal's connection is ready.
fn held(hosting: &Hosting, session: &mut Session, request: &Value, kept: bool) {
    let to_host = Topic::Device {
        account: account(),
        to: hosting.host.id,
        from: hosting.client.id,
    }
    .to_string();
    if kept {
        hosting._broker.keep(hosting.host.id);
    } else {
        hosting._broker.hold(hosting.host.id);
    }
    let sent = hosting.request(session, request);
    until("the request to be held", || {
        hosting
            ._broker
            .held(hosting.host.id)
            .iter()
            .filter(|t| **t == to_host)
            .count()
            >= sent
    });
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "waited for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_request_heard_on_the_connection_a_renewal_replaced_is_answered() {
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(0x5e));
    hosting.hello(&mut session);
    let request = json!({ "id": 2, "method": "ping" });
    held(&hosting, &mut session, &request, false);

    // The renewal's connection takes the client id over, and the request
    // reaches the old one once the new one is ready.
    handle.renew();

    let answer = hosting.answer(&mut session, &request["id"]);
    assert_eq!(
        answer["result"]["version"],
        env!("CARGO_PKG_VERSION"),
        "{answer}"
    );
    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_frame_heard_on_a_replaced_connection_while_none_is_up_is_taken() {
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(0x5f));
    hosting.hello(&mut session);
    // Its answer would have no connection to go out on.
    let notification = json!({ "method": "ping" });
    held(&hosting, &mut session, &notification, true);
    handle.renew();
    until("the renewal's connection", || {
        hosting._broker.kept_and_replaced(hosting.host.id)
    });

    // The renewal's connection drops, and the notification reaches the old
    // one while the runner waits to connect again.
    hosting._broker.refuse(hosting.host.id);
    until("the drop", || {
        hosting.status.json()["state"] == "connecting"
    });
    hosting._broker.release(hosting.host.id);
    until("the host to connect again", || {
        hosting.status.json()["state"] == "connected"
    });

    // Taken, it leaves no gap ahead of the next request.
    let answer = hosting.call(&mut session, json!({ "id": 3, "method": "ping" }));
    assert_eq!(
        answer["result"]["version"],
        env!("CARGO_PKG_VERSION"),
        "{answer}"
    );
    stop(handle);
    hosting.connection.disconnect();
}

/// A removal of a device long gone, by one certified under an account key
/// the account had before the one trusted.
fn under_an_earlier_key() -> RemovalStatement {
    removal(&machine(0x0e, &ask(9)), &id(0x77))
}

#[test]
fn a_host_that_joined_after_a_new_key_opens_to_a_device_holding_the_removals_before_it() {
    let (hosting, handle) = hosting_reading(None, None, None, |_, _| vec![under_an_earlier_key()]);
    let before = under_an_earlier_key();
    // Signatures are drawn afresh, and no part of what the head hashes.
    hosting.say_here(before.head(statement_hash(&account(), &before)));
    let mut session = hosting.opened(id(0x5e));
    assert_eq!(hosting.hello(&mut session)["result"]["machine"], MACHINE);

    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn a_head_the_server_withholds_is_kept_for_a_restart_and_for_a_new_key() {
    let (hosting, handle) = hosting(false);
    let theirs = under_an_earlier_key();
    let head = theirs.head(statement_hash(&account(), &theirs));
    hosting.say_here(head);
    let (_, header, body) = hosting.open(id(0x5e));
    assert_eq!(header.kind, FrameKind::Close);
    assert_eq!(CloseReason::from(body[0]), CloseReason::NotAllowed);

    let kept = super::load_removals(&super::removals_path(&hosting._scratch), &account());
    assert_eq!(kept.unwrap().wanted.get(&hosting.client.id), Some(&head));

    stop(handle);
    hosting.connection.disconnect();
}

/// A fake account that reads no relay, for reading peers alone.
fn reading(host: &Machine, devices: DeviceList, removals: Vec<RemovalStatement>) -> FakeAccount {
    FakeAccount {
        access: Mutex::default(),
        first_list: Mutex::default(),
        local_error: None,
        device: host.id,
        keys: DeviceKeys::from_secrets(&host.keys.secrets()),
        aspks: Mutex::new(vec![ask(1).public()]),
        elapsed: Mutex::default(),
        switch_during_setup: Mutex::default(),
        state: Mutex::new(RelayState::On),
        address: Address::new(0),
        devices,
        removals,
        mail: mpsc::channel().0,
    }
}

#[test]
fn a_withheld_read_does_not_grant_authority() {
    let key = ask(1);
    let host = machine(1, &key);
    let client = machine(2, &key);
    let fake = reading(&host, listed(&[&host, &client]), vec![]);
    let me = fake.identity().unwrap();
    let statement = removal(&client, &id(3));
    let head = statement.head(statement_hash(&account(), &statement));
    let mut wanted = std::collections::HashMap::from([(client.id, head)]);
    let mut authority = chord_link::relay_client::Authority::default();
    assert!(
        authority
            .read(&fake, &me, Default::default(), &mut wanted)
            .unwrap()
            .1
    );
    assert_eq!(authority.last_verified(&me), None);
}

#[test]
fn a_single_inconsistent_device_list_does_not_end_sessions() {
    let key = ask(1);
    let host = machine(1, &key);
    let client = machine(2, &key);
    let mut list = listed(&[&host, &client]);
    let fake = reading(&host, list.clone(), vec![]);
    let statement = removal(&client, &id(3));
    list.removals = statement.head(statement_hash(&account(), &statement));
    *fake.first_list.lock().unwrap() = Some(list);
    let mut authority = chord_link::relay_client::Authority::default();
    let me = fake.identity().unwrap();
    let (_, withheld) = authority
        .read(&fake, &me, Default::default(), &mut Default::default())
        .unwrap();
    assert!(!withheld);
    assert_eq!(*fake.elapsed.lock().unwrap(), Duration::from_secs(2));
    assert!(authority.last_verified(&me).is_some());
}

#[test]
fn a_failed_local_read_cannot_grant_authority() {
    let host = machine(1, &ask(1));
    let mut fake = reading(&host, listed(&[&host]), vec![]);
    fake.local_error = Some(Unready::Failed("keychain unavailable".into()));
    let mut authority = chord_link::relay_client::Authority::default();
    let me = fake.identity().unwrap();
    let result = authority.read(&fake, &me, Default::default(), &mut Default::default());
    assert_eq!(result.err(), fake.local_error);
    assert_eq!(authority.last_verified(&me), None);
}

#[test]
fn a_good_list_cannot_readmit_a_peer_removed_in_the_store() {
    use chord_link::account_crypto::rotation::RemovedDevices;
    use chord_link::account_store::{keychain::MemoryKeychain, AccountStore};
    let key = ask(1);
    let host = machine(1, &key);
    let client = machine(2, &key);
    let fake = reading(&host, listed(&[&host, &client]), vec![]);
    let mut authority = chord_link::relay_client::Authority::default();
    let me = fake.identity().unwrap();
    authority.watch(&fake, &me, || {});
    let scratch = Scratch::new("relay-local-access");
    let store = AccountStore::new(MemoryKeychain::default(), scratch.path());
    store.enter(&account()).unwrap();
    store
        .update(&account(), |record| {
            record.set_device(host.id, host.keys.clone());
            Ok(())
        })
        .unwrap();
    store.watch_access(&fake.access.lock().unwrap().upgrade().unwrap());
    store
        .update(&account(), |record| {
            let mut removed = RemovedDevices::default();
            removed.insert(client.id);
            record.remember_removed(&removed);
            Ok(())
        })
        .unwrap();
    let (peers, withheld) = authority
        .read(&fake, &me, Default::default(), &mut Default::default())
        .unwrap();
    assert!(!withheld);
    assert!(matches!(
        peers.allowed(&client.id),
        Err(CloseReason::Removed)
    ));
}

#[test]
fn a_removal_of_this_machine_withholds_every_session() {
    let key = ask(1);
    let host = machine(1, &key);
    let client = machine(2, &key);
    let fake = reading(
        &host,
        listed(&[&host, &client]),
        vec![removal(&client, &host.id)],
    );
    let mut authority = chord_link::relay_client::Authority::default();
    let me = fake.identity().unwrap();
    let (_, withheld) = authority
        .read(&fake, &me, Default::default(), &mut Default::default())
        .unwrap();
    assert!(withheld);
    assert_eq!(authority.last_verified(&me), None);
}

#[test]
fn the_device_lists_missing_removal_is_withheld() {
    use chord_link::relay_client::Authority;
    let key = ask(1);
    let host = machine(1, &key);
    let client = machine(2, &key);
    let mut list = listed(&[&host, &client]);
    let statement = removal(&client, &id(3));
    list.removals = statement.head(statement_hash(&account(), &statement));
    let mut fake = reading(&host, list, vec![]);
    let me = fake.identity().unwrap();
    let mut authority = Authority::default();
    let mut wanted = Default::default();
    let (_, withheld) = authority
        .read(&fake, &me, Default::default(), &mut wanted)
        .unwrap();
    assert!(withheld);
    assert_eq!(*fake.elapsed.lock().unwrap(), Duration::from_secs(2));
    assert_eq!(authority.last_verified(&me), None);
    fake.removals.push(statement);
    let (_, withheld) = authority
        .read(&fake, &me, Default::default(), &mut wanted)
        .unwrap();
    assert!(!withheld);
    assert!(authority.last_verified(&me).is_some());
}

#[test]
fn failed_incomplete_and_withheld_reads_leave_authority_at_the_last_good_read() {
    use chord_link::relay_client::Authority;
    let key = ask(1);
    let host = machine(1, &key);
    let client = machine(2, &key);
    let list = listed(&[&host, &client]);
    let fake = reading(&host, list.clone(), vec![]);
    let me = fake.identity().unwrap();
    let mut authority = Authority::default();
    let mut wanted = Default::default();
    authority
        .read(&fake, &me, Default::default(), &mut wanted)
        .unwrap();
    let good = authority.last_verified(&me).unwrap();
    assert_eq!(good, Duration::ZERO);
    *fake.elapsed.lock().unwrap() += Duration::from_secs(600);
    *fake.switch_during_setup.lock().unwrap() = Some((0, true));
    assert!(authority
        .read(&fake, &me, Default::default(), &mut wanted)
        .is_err());
    assert_eq!(authority.last_verified(&me), Some(good));
    let statement = removal(&client, &id(3));
    let head = statement.head(statement_hash(&account(), &statement));
    let refused = reading(&host, list, vec![statement.clone(), statement]);
    *refused.elapsed.lock().unwrap() = Duration::from_secs(605);
    authority
        .read(&refused, &me, Default::default(), &mut wanted)
        .unwrap();
    assert_eq!(authority.last_verified(&me), Some(good));
    wanted.insert(client.id, head);
    assert!(
        authority
            .read(&fake, &me, Default::default(), &mut wanted)
            .unwrap()
            .1
    );
    assert_eq!(authority.last_verified(&me), Some(good));
    wanted.clear();
    let next = *fake.elapsed.lock().unwrap();
    authority
        .read(&fake, &me, Default::default(), &mut wanted)
        .unwrap();
    assert_eq!(authority.last_verified(&me), Some(next));
    assert!(next > good + Duration::from_secs(600));
    assert!(authority
        .last_verified(&Identity {
            device: client.id,
            ..me
        })
        .is_none());
}

#[test]
fn a_head_another_device_holds_stays_wanted_until_the_log_reaches_it() {
    use crate::account_crypto::removals::RemovalLog;
    use std::collections::HashMap;

    let ask = ask(1);
    let (host, client, remover) = (
        machine(0x40, &ask),
        machine(0xc1, &ask),
        machine(0x02, &ask),
    );
    let list = listed(&[&host, &client, &remover]);
    let theirs = removal(&remover, &id(0x77));
    let head = theirs.head(statement_hash(&account(), &theirs));
    let fake = reading(&host, list.clone(), Vec::new());
    let me = fake.identity().unwrap();

    // The client holds a removal the server does not give: withheld, and
    // still withheld on a later read that wants nothing new.
    let mut wanted = HashMap::from([(client.id, head)]);
    let (_, withheld) = super::read_peers(&fake, &me, RemovalLog::default(), &mut wanted).unwrap();
    assert!(withheld);
    let (_, withheld) = super::read_peers(&fake, &me, RemovalLog::default(), &mut wanted).unwrap();
    assert!(withheld);
    assert_eq!(wanted.get(&client.id), Some(&head));

    // The server gives another statement at that seq: a fork, still withheld.
    let fork = removal(&remover, &id(0x78));
    let forked = reading(&host, list.clone(), vec![fork]);
    let (_, withheld) =
        super::read_peers(&forked, &me, RemovalLog::default(), &mut wanted).unwrap();
    assert!(withheld);

    // The log reaches the head: no longer withheld, and the head is dropped.
    let given = reading(&host, list.clone(), vec![theirs.clone()]);
    let (peers, withheld) =
        super::read_peers(&given, &me, RemovalLog::default(), &mut wanted).unwrap();
    assert!(!withheld);
    assert!(wanted.is_empty());
    assert!(peers.removals().removes(&id(0x77)));

    // A head said by a device that has since been removed does not count.
    let mut wanted = HashMap::from([(client.id, head)]);
    let gone = reading(&host, list, vec![removal(&remover, &client.id)]);
    let (_, withheld) = super::read_peers(&gone, &me, RemovalLog::default(), &mut wanted).unwrap();
    assert!(!withheld);
    assert!(wanted.is_empty());
}

#[test]
fn a_device_joining_after_a_new_key_reads_past_the_removals_before_it() {
    use crate::account_crypto::removals::RemovalLog;
    use std::collections::HashMap;

    let (one, two) = (ask(1), ask(2));
    let (host, client, removed) = (
        machine(0x40, &two),
        machine(0xc1, &two),
        machine(0xd1, &two),
    );
    let theirs = removal(&machine(0x02, &one), &removed.id);
    let head = theirs.head(statement_hash(&account(), &theirs));
    let fake = reading(
        &host,
        listed(&[&host, &client, &removed]),
        vec![theirs.clone()],
    );
    // It trusts the new key alone, and knows none before it.
    *fake.aspks.lock().unwrap() = vec![two.public()];
    let me = fake.identity().unwrap();

    let mut wanted = HashMap::from([(client.id, head)]);
    let (peers, withheld) =
        super::read_peers(&fake, &me, RemovalLog::default(), &mut wanted).unwrap();
    assert!(!withheld);
    assert_eq!(peers.removals().head(), head);
    assert!(peers.allowed(&client.id).is_ok());
    assert_eq!(peers.allowed(&removed.id), Err(CloseReason::Removed));
}

#[test]
fn a_forged_removal_does_not_silence_the_head_its_device_holds() {
    use crate::account_crypto::removals::RemovalLog;
    use std::collections::HashMap;

    let ask = ask(1);
    let (host, client) = (machine(0x40, &ask), machine(0xc1, &ask));
    let theirs = removal(&client, &id(0x77));
    let head = theirs.head(statement_hash(&account(), &theirs));
    let forged = removal(&machine(0x02, &self::ask(9)), &client.id);
    let fake = reading(&host, listed(&[&host, &client]), vec![forged]);
    let me = fake.identity().unwrap();

    let mut wanted = HashMap::from([(client.id, head)]);
    let (peers, withheld) =
        super::read_peers(&fake, &me, RemovalLog::default(), &mut wanted).unwrap();
    assert!(withheld);
    assert_eq!(wanted.get(&client.id), Some(&head));
    assert_eq!(peers.allowed(&client.id), Err(CloseReason::Removed));
    assert!(peers.counted(&client.id).is_some());
}

#[test]
fn a_log_of_made_up_removals_without_end_is_read_only_so_far() {
    use crate::account_crypto::removals::{sign_removal, RemovalLog, MOST_UNVERIFIED};

    let forger = machine(0x02, &ask(9));
    let hash = chord_account_wire::Fixed::from([7u8; 32]);
    let near = vec![hash; MOST_UNVERIFIED - 5];
    let mut log = RemovalLog::from_parts(near, [id(0x77)]).with_unverified([id(0x77)]);
    let mut head = log.head();
    let mut pages = 0;
    let read = chord_link::relay_client::read_log(
        |_| {
            pages += 1;
            assert!(pages < 10, "the log is read without end");
            let mut statement =
                sign_removal(&forger.keys, &account(), &head, &id(0x78), &forger.id, UNIX);
            statement.by_certificate = Some(forger.certificate.clone());
            head = statement.head(statement_hash(&account(), &statement));
            let next = Some(head.seq);
            Ok::<_, ()>(RemovalPage {
                removals: vec![statement],
                next,
            })
        },
        &account(),
        &[ask(1).public()],
        &mut log,
    );
    assert_eq!(read, Ok(()));
    assert_eq!(log.hashes().len(), MOST_UNVERIFIED);
}

#[test]
fn kept_removals_carry_across_rotations_and_not_to_another_device() {
    use crate::account_crypto::removals::RemovalLog;

    let (one, two, three, four) = (
        ask(1).public(),
        ask(2).public(),
        ask(3).public(),
        ask(4).public(),
    );
    let scratch = Scratch::new("relay-host-kept-removals");
    let path = super::removals_path(scratch.path());
    let hash = chord_account_wire::Fixed::from([7u8; 32]);
    let log = RemovalLog::from_parts(vec![hash], [id(0x77), id(0x78)]);
    let device = id(0x40);
    let kept = super::KeptRemovals {
        log: log.clone().with_unverified([id(0x78)]),
        device,
        aspks: vec![two.clone(), one.clone()],
        wanted: [(id(0x41), RemovalHead { seq: 2, hash })].into(),
    };
    super::save_removals(&path, &account(), &kept).unwrap();
    assert_eq!(super::load_removals(&path, &account()), Some(kept.clone()));
    assert_eq!(super::load_removals(&path, &id(0x99)), None);

    // The form without the unverified removals and the heads waited for:
    // an older build reads every device removed from it, and one it wrote
    // reads here.
    let mut value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(value["removed"], json!([id(0x77), id(0x78)]));
    let fields = value.as_object_mut().unwrap();
    fields.remove("unverified").unwrap();
    fields.remove("wanted").unwrap();
    std::fs::write(&path, value.to_string()).unwrap();
    assert_eq!(
        super::load_removals(&path, &account()),
        Some(super::KeptRemovals {
            log,
            wanted: Default::default(),
            ..kept
        })
    );

    let held = [two.clone(), one.clone()];
    // Still trusting the ASPK they were verified under.
    assert_eq!(
        super::carried((&device, &held), &device, Some(&[])),
        Some(held.to_vec())
    );
    // The same device followed a chain through every ASPK on it.
    assert_eq!(
        super::carried(
            (&device, &held),
            &device,
            Some(&[four.clone(), three.clone()])
        ),
        Some(vec![four.clone(), three.clone(), two.clone(), one.clone()])
    );
    // A key no chain led to from theirs: read from the start.
    assert_eq!(super::carried((&device, &held), &device, None), None);
    // Another device, as after a new sign-in, reads them from the start.
    assert_eq!(super::carried((&device, &held), &id(0x41), Some(&[])), None);
    assert_eq!(super::carried((&device, &[]), &device, Some(&[])), None);
}

/// The statement that rotates the account from `old` at `from` to `new`.
fn rotation(
    old: &crate::account_crypto::AccountSigningKey,
    new: &SigningPublicKey,
    from: u32,
) -> RotationStatement {
    let mut statement = RotationStatement {
        device_proof: None,
        account_id: account(),
        from_epoch: from,
        to_epoch: from + 1,
        aspk: new.clone(),
        created: UNIX,
        signature: crate::account_crypto::device::unsigned(),
    };
    statement.signature = old.sign_with(
        &mut rand_core::UnwrapErr(getrandom::SysRng),
        &statement.signing_bytes(),
    );
    statement
}

#[test]
fn a_chain_of_rotations_is_followed_only_where_it_verifies() {
    let (one, two, three) = (ask(1), ask(2), ask(3));
    let chain = [
        rotation(&one, &two.public(), 1),
        rotation(&two, &three.public(), 2),
    ];
    let between = |from: &SigningPublicKey, to: &SigningPublicKey, statements: &[_]| {
        super::chain_between(from, to, &account(), statements)
    };

    // Through every ASPK on the way, the latest first.
    assert_eq!(
        between(&one.public(), &three.public(), &chain),
        Some(vec![three.public(), two.public()])
    );
    assert_eq!(
        between(&two.public(), &three.public(), &chain),
        Some(vec![three.public()])
    );
    assert_eq!(
        between(&three.public(), &three.public(), &chain),
        Some(Vec::new())
    );
    // From a key the chain does not start at, or to one it never reaches.
    assert_eq!(between(&ask(9).public(), &three.public(), &chain), None);
    assert_eq!(between(&one.public(), &ask(9).public(), &chain), None);
    // Backwards: an older key is not followed to.
    assert_eq!(between(&three.public(), &one.public(), &chain), None);

    // A statement signed by a key the server made up.
    let forger = ask(8);
    let forged = [chain[0].clone(), rotation(&forger, &forger.public(), 2)];
    assert_eq!(between(&one.public(), &forger.public(), &forged), None);
    // One whose key was swapped after it was signed.
    let mut swapped = chain.clone();
    swapped[1].aspk = forger.public();
    assert_eq!(between(&one.public(), &forger.public(), &swapped), None);
    // A statement of another account, replayed.
    let mut other = rotation(&two, &forger.public(), 2);
    other.account_id = id(0x99);
    other.signature = two.sign_with(
        &mut rand_core::UnwrapErr(getrandom::SysRng),
        &other.signing_bytes(),
    );
    let replayed = [chain[0].clone(), other];
    assert_eq!(between(&one.public(), &forger.public(), &replayed), None);
    // An epoch skipped.
    let skipping = [chain[0].clone(), rotation(&two, &three.public(), 3)];
    assert_eq!(between(&one.public(), &three.public(), &skipping), None);
}

#[test]
fn after_rotations_a_device_removed_under_an_earlier_key_stays_out() {
    use crate::account_crypto::device::certify;
    use crate::account_crypto::removals::RemovalLog;

    let (one, two, three) = (ask(1), ask(2), ask(3));
    let host = machine(0x40, &one);
    let client = machine(0xc1, &one);
    let removed = machine(0xd1, &one);
    // Certified under the second key, the remover removes a machine that
    // the third key's rotation still certified, as a server that withheld
    // the removal from the rotating machine could have it.
    let remover = machine(0xe1, &two);
    let under = |m: &Machine, ask: &crate::account_crypto::AccountSigningKey| Machine {
        id: m.id,
        keys: DeviceKeys::from_secrets(&m.keys.secrets()),
        certificate: certify(
            ask,
            &account(),
            &m.id,
            &m.keys.dsk_public(),
            &m.keys.dxk_public(),
            UNIX,
        ),
    };
    let list = listed(&[
        &under(&host, &three),
        &under(&client, &three),
        &under(&removed, &three),
    ]);
    let fake = reading(&host, list, vec![removal(&remover, &removed.id)]);
    let me = fake.identity().unwrap();

    // Before following the keys, the new certificates do not verify.
    let (peers, _) =
        super::read_peers(&fake, &me, RemovalLog::default(), &mut Default::default()).unwrap();
    assert!(peers.allowed(&client.id).is_err());

    // Two rotations while the host was not looking.
    fake.aspks
        .lock()
        .unwrap()
        .extend([two.public(), three.public()]);
    let newer = fake.follow_keys(&one.public()).unwrap();
    assert_eq!(newer.as_deref(), Some(&[three.public(), two.public()][..]));
    let aspks = super::carried((&host.id, &[one.public()]), &host.id, newer.as_deref()).unwrap();
    let me = Identity {
        aspks,
        ..fake.identity().unwrap()
    };
    let (peers, _) =
        super::read_peers(&fake, &me, RemovalLog::default(), &mut Default::default()).unwrap();
    assert!(peers.allowed(&client.id).is_ok());
    assert!(
        peers.allowed(&removed.id).is_err(),
        "the removal signed under the key between stands"
    );
}

#[test]
fn disconnected_daemon_holds_output_until_the_repair_queue_overflows() {
    let (hosting, handle) = hosting(false);
    let mut session = hosting.opened(id(7));
    hosting.hello_with(&mut session, json!({"client":"test","label":"test","protocol":[PROTOCOL_OLDEST,PROTOCOL],"daemon":true,"can":["frameRepair"]}));
    assert_eq!(hosting.served.hub.attached(), 1);
    hosting
        ._broker
        .allow(account(), hosting.host.id, "disabled");
    hosting._broker.refuse(hosting.host.id);
    until("the host disconnects", || {
        hosting.status.json()["state"] != "connected"
    });
    for _ in 0..257 {
        handle.line_for_test(session.id(), r#"{"result":1}"#.into());
    }
    handle.read_peers(false);
    assert_eq!(hosting.status.json()["attached"], json!([]));
    stop(handle);
    hosting.connection.disconnect();
}

#[test]
fn relay_address_after_broker_loss() {
    move_host(false);
}

#[test]
fn relay_address_after_failed_setup() {
    retry_stale_address(true);
}

#[test]
fn relay_address_after_failed_connect() {
    retry_stale_address(false);
}

fn retry_stale_address(fail_setup: bool) {
    let (hosting, handle) = hosting(false);
    let next = Broker::start(false);
    next.allow(account(), hosting.host.id, HOST_TOKEN);
    *hosting.fake.switch_during_setup.lock().unwrap() = Some((next.port, fail_setup));
    hosting._broker.crash();
    assert_eq!(next.next_connected().client_id, hosting.host.id.to_string());
    next.next_published();
    assert_eq!(hosting.fake.address.calls(), 3);
    handle.stop();
}

#[test]
fn relay_address_at_host_renewal() {
    move_host(true);
}

fn move_host(renew: bool) {
    let (hosting, handle) = hosting(false);
    let next = Broker::start(false);
    next.allow(account(), hosting.host.id, HOST_TOKEN);
    hosting.fake.address.set(Some(next.port));
    if renew {
        handle.renew();
    } else {
        hosting._broker.crash();
    }
    assert_eq!(next.next_connected().client_id, hosting.host.id.to_string());
    next.next_published();
    until("old broker released", || {
        !hosting._broker.connected_now(hosting.host.id)
    });
    assert_eq!(hosting.fake.address.calls(), 2);
    handle.stop();
}

#[test]
fn relay_address_survives_lookup_failure_during_renewal() {
    lookup_fails(true);
}

#[test]
fn relay_address_survives_lookup_failure_during_reconnect() {
    lookup_fails(false);
}

fn lookup_fails(renew: bool) {
    let (hosting, handle) = hosting(false);
    let broker = &hosting._broker;
    broker.next_connected();
    broker.next_connected();
    hosting.fake.address.set(None);
    if renew {
        handle.renew();
    } else {
        broker.drop_socket(hosting.host.id);
    }
    assert_eq!(
        broker.next_connected().client_id,
        hosting.host.id.to_string()
    );
    hosting.next_frame(|_, header| header.kind == FrameKind::Here);
    assert_eq!(hosting.fake.address.calls(), 2);
    handle.stop();
}

#[test]
fn relay_address_reads_in_a_steady_hour() {
    use crate::relay::connect::TokenLife;
    let host = machine(0x40, &ask(1));
    let api = reading(&host, listed(&[&host]), vec![]);
    let lookup = chord_link::relay_client::lookup::Lookup::default();
    let mut now = Instant::now();
    let end = now + Duration::from_secs(3600);
    while now < end {
        lookup.read(host.id, || now, &api, None, || 0).unwrap();
        let token = api.token(None).unwrap();
        now = TokenLife::new(now, token.iat, token.exp).renew_at();
    }
    assert_eq!(api.address.calls(), 2);
}

#[test]
fn relay_address_reads_in_an_hour_of_outage() {
    use crate::relay::connect::Backoff;
    for (jitter, expected) in [(0, 17), (u32::MAX, 29)] {
        let host = machine(0x40, &ask(1));
        let api = reading(&host, listed(&[&host]), vec![]);
        let lookup = chord_link::relay_client::lookup::Lookup::default();
        let mut now = Instant::now();
        let end = now + Duration::from_secs(3600);
        let mut broker = Backoff::default();
        api.address.set(Some(443));
        lookup.read(host.id, || now, &api, None, || jitter).unwrap();
        api.address.set(None);
        while now < end {
            let config = lookup.read(host.id, || now, &api, None, || jitter).unwrap();
            assert_eq!(config.port, 443);
            now += broker.wait(jitter);
        }
        let calls = api.address.calls() - 1;
        assert_eq!(calls, expected);
        api.address.set(Some(8443));
        let config = lookup
            .read(
                host.id,
                || end + Duration::from_secs(300),
                &api,
                None,
                || jitter,
            )
            .unwrap();
        assert_eq!(config.port, 8443);
    }
}

#[test]
fn relay_address_host_renewal_honors_disabled_states() {
    for (state, reason) in [
        (RelayState::Off, "not on"),
        (RelayState::Blocked, "cut off"),
        (RelayState::UpgradeRequired, "needs Chord"),
    ] {
        let (hosting, handle) = hosting(false);
        *hosting.fake.state.lock().unwrap() = state;
        handle.renew();
        until("relay disabled", || hosting.status.json()["state"] == "off");
        assert!(hosting.status.json()["detail"]
            .as_str()
            .unwrap()
            .contains(reason));
        until("host disconnected", || {
            !hosting._broker.connected_now(hosting.host.id)
        });
        handle.stop();
    }
}

#[test]
fn relay_address_without_a_fallback_reads_on_every_attempt() {
    let host = machine(0x40, &ask(1));
    let api = reading(&host, listed(&[&host]), vec![]);
    let lookup = chord_link::relay_client::lookup::Lookup::default();
    let now = Instant::now();
    api.address.set(None);
    for _ in 0..10 {
        assert!(lookup.read(host.id, || now, &api, None, || 0).is_err());
    }
    api.address.set(Some(443));
    assert_eq!(
        lookup.read(host.id, || now, &api, None, || 0).unwrap().port,
        443
    );
    assert_eq!(api.address.calls(), 11);
}

#[test]
fn relay_address_delay_starts_when_a_slow_read_finishes() {
    let host = machine(0x40, &ask(1));
    let api = reading(&host, listed(&[&host]), vec![]);
    let lookup = chord_link::relay_client::lookup::Lookup::default();
    let start = Instant::now();
    let finish = start + Duration::from_secs(8);
    lookup.read(host.id, || start, &api, None, || 0).unwrap();
    api.address.set(None);
    lookup
        .read(
            host.id,
            || {
                if api.address.calls() == 1 {
                    start
                } else {
                    finish
                }
            },
            &api,
            None,
            || 0,
        )
        .unwrap();
    lookup.read(host.id, || finish, &api, None, || 0).unwrap();
    assert_eq!(api.address.calls(), 2);
    lookup
        .read(
            host.id,
            || finish + Duration::from_secs(5),
            &api,
            None,
            || 0,
        )
        .unwrap();
    assert_eq!(api.address.calls(), 3);
}
