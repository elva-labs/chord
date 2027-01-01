use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::super::*;
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::wire::{
    DeviceList, RelayConfig, RelayState, RemovalPage, RemovalStatement, SigningPublicKey,
    MAX_FRAME_BYTES, TOPIC_PREFIX,
};
use crate::client::Connection;
use crate::hub::{Hub, Limits};
use crate::relay::fake_broker::{Broker, PATIENCE};
use crate::relay_host::test_support::{account, ask, listed, machine, Address, Machine, UNIX};
use crate::relay_host::{Identity, Token, Unready};
use crate::scratch::Scratch;
use crate::served::Served;
use crate::Core;

#[derive(Default)]
struct AccountReadGate {
    state: Mutex<(bool, bool)>,
    room: std::sync::Condvar,
}

struct AccountReadHold<'a>(&'a AccountReadGate);

impl AccountReadGate {
    fn hold(&self) -> AccountReadHold<'_> {
        *self.state.lock().unwrap() = (true, false);
        AccountReadHold(self)
    }

    fn entered(&self) -> bool {
        self.state.lock().unwrap().1
    }

    fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        while state.0 {
            state.1 = true;
            state = self.room.wait(state).unwrap();
        }
    }
}

impl Drop for AccountReadHold<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().0 = false;
        self.0.room.notify_all();
    }
}

struct FakeAccount {
    device: Id,
    keys: DeviceKeys,
    aspk: SigningPublicKey,
    token: String,
    #[cfg(unix)]
    status: Arc<Status>,
    wall_gate: AccountReadGate,
    wall: Mutex<std::time::SystemTime>,
    signed_out: Mutex<bool>,
    token_gate: AccountReadGate,
    fail_token: std::sync::atomic::AtomicBool,
    labels_gate: AccountReadGate,
    clock: Mutex<Option<Instant>>,
    authority: Mutex<Duration>,
    /// Turns of the serving loop, which reads this clock once each.
    turns: std::sync::atomic::AtomicUsize,
    ticket: Mutex<Result<Option<String>, Unready>>,
    relay_gate: AccountReadGate,
    keys_gate: AccountReadGate,
    account_gate: Arc<AccountReadGate>,
    access: Mutex<std::sync::Weak<chord_link::account_store::Access>>,
    address: Address,
    state: Mutex<RelayState>,
    devices: Mutex<DeviceList>,
    removals: Vec<RemovalStatement>,
    later: Mutex<Vec<RemovalStatement>>,
}

impl HostAccount for FakeAccount {
    fn identity(&self) -> Result<Identity, Unready> {
        if *self.signed_out.lock().unwrap() {
            return Err(Unready::SignedOut);
        }
        Ok(Identity {
            account: account(),
            device: self.device,
            keys: DeviceKeys::from_secrets(&self.keys.secrets()),
            aspks: vec![self.aspk.clone()],
        })
    }

    fn follow_keys(
        &self,
        from: &SigningPublicKey,
    ) -> Result<Option<Vec<SigningPublicKey>>, Unready> {
        self.keys_gate.pass();
        Ok((*from == self.aspk).then(Vec::new))
    }

    fn token(&self, _stale: Option<&str>) -> Result<Token, Unready> {
        self.token_gate.pass();
        if self
            .fail_token
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(Unready::Failed("token read failed".into()));
        }
        Ok(Token {
            access: Zeroizing::new(self.token.clone()),
            iat: UNIX,
            exp: u64::MAX / 2,
        })
    }

    fn relay_wall(&self) -> std::time::SystemTime {
        self.wall_gate.pass();
        *self.wall.lock().unwrap()
    }
    fn authority_now(&self) -> Option<Duration> {
        Some(*self.authority.lock().unwrap())
    }

    fn relay_now(&self) -> Instant {
        self.turns.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.clock.lock().unwrap().unwrap_or_else(Instant::now)
    }

    fn relay(&self) -> Result<RelayConfig, Unready> {
        self.relay_gate.pass();
        Ok(RelayConfig {
            state: *self.state.lock().unwrap(),
            host: "127.0.0.1".into(),
            port: self.address.read()?,
            ticket: self.ticket.lock().unwrap().clone()?,
            websocket_path: "/mqtt".into(),
            authorizer: None,
            topic_prefix: TOPIC_PREFIX.into(),
            max_publishes_per_second: 100,
            max_bytes_per_second: 1 << 20,
            max_frame_bytes: MAX_FRAME_BYTES as u32,
            min_chord_version: "1.0.0".into(),
        })
    }

    fn labels(&self, _: &DeviceList) -> std::collections::HashMap<Id, String> {
        self.labels_gate.pass();
        Default::default()
    }

    fn devices(&self) -> Result<DeviceList, Unready> {
        self.account_gate.pass();
        Ok(self.devices.lock().unwrap().clone())
    }

    fn removals(&self, after: u32) -> Result<RemovalPage, Unready> {
        Ok(RemovalPage {
            removals: self
                .removals
                .iter()
                .chain(self.later.lock().unwrap().iter())
                .filter(|statement| statement.seq > after)
                .cloned()
                .collect(),
            next: None,
        })
    }

    fn watch_access(&self, access: &Arc<chord_link::account_store::Access>) {
        *self.access.lock().unwrap() = Arc::downgrade(access);
    }

    fn removed_here(&self) -> Vec<Id> {
        Vec::new()
    }
}

fn fake(
    of: &Machine,
    token: &str,
    port: u16,
    state: RelayState,
    devices: DeviceList,
) -> FakeAccount {
    FakeAccount {
        #[cfg(unix)]
        status: Arc::new(Status::default()),
        wall_gate: AccountReadGate::default(),
        wall: Mutex::new(std::time::SystemTime::now()),
        signed_out: Mutex::new(false),
        token_gate: AccountReadGate::default(),
        fail_token: Default::default(),
        labels_gate: AccountReadGate::default(),
        clock: Mutex::new(None),
        authority: Mutex::default(),
        turns: Default::default(),
        ticket: Mutex::new(Ok(None)),
        relay_gate: AccountReadGate::default(),
        keys_gate: AccountReadGate::default(),
        account_gate: Arc::new(AccountReadGate::default()),
        access: Mutex::default(),
        device: of.id,
        keys: DeviceKeys::from_secrets(&of.keys.secrets()),
        aspk: ask(1).public(),
        token: token.into(),
        address: Address::new(port),
        state: Mutex::new(state),
        devices: Mutex::new(devices),
        removals: Vec::new(),
        later: Mutex::default(),
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "waited for {what}");
        std::thread::yield_now();
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

/// A desktop that may host, and another desktop opening it, both
/// through the broker.
struct Desktops {
    hosting_account: Arc<FakeAccount>,
    opening_account: Arc<FakeAccount>,
    account_gate: Arc<AccountReadGate>,
    _broker: Broker,
    _scratch: Scratch,
    here: Machine,
    there: Machine,
    /// The hosting desktop's client of the relay.
    hosting: RelayClient,
    /// The other desktop's.
    opening: RelayClient,
    /// The hosting desktop's core, whose sink feeds its window and hub.
    sink: Arc<crate::events::Both>,
    /// What the hosting desktop's window hears from its core and hub.
    #[cfg(unix)]
    window: Arc<crate::events::testing::Recorder>,
    served: Arc<Served>,
    devices: DeviceList,
}

impl Drop for Desktops {
    fn drop(&mut self) {
        self.hosting.stop();
        self.opening.stop();
    }
}

#[path = "direct.rs"]
mod direct;
fn save_removal(world: &Desktops, reading: &FakeAccount, local: &Machine, peer: Id) {
    use chord_link::account_crypto::rotation::RemovedDevices;
    use chord_link::account_store::{keychain::MemoryKeychain, AccountStore, Tokens};
    let store = AccountStore::new(MemoryKeychain::default(), world._scratch.path());
    store.enter(&account()).unwrap();
    store
        .update(&account(), |record| {
            record.set_device(local.id, local.keys.clone());
            record.set_tokens(Tokens::new(
                Zeroizing::new("access".into()),
                UNIX,
                Zeroizing::new("refresh".into()),
            ));
            Ok(())
        })
        .unwrap();
    store.watch_access(&reading.access.lock().unwrap().upgrade().unwrap());
    store
        .update(&account(), |record| {
            let mut gone = RemovedDevices::default();
            gone.insert(peer);
            record.remember_removed(&gone);
            Ok(())
        })
        .unwrap();
}

#[path = "direct_review.rs"]
mod direct_review;

#[path = "processes.rs"]
mod processes;

fn desktop_hub() -> (
    Arc<Served>,
    Arc<crate::events::Both>,
    Arc<crate::events::testing::Recorder>,
) {
    crate::scratch::isolate();
    let hub = Hub::new(Limits::default());
    let window = Arc::new(crate::events::testing::Recorder::default());
    let sink = Arc::new(crate::events::Both {
        first: window.clone(),
        second: hub.clone(),
    });
    let core = Arc::new(Core::new(sink.clone()));
    hub.know_core(&core);
    hub.conduct_here(
        crate::caller::By {
            client: "desk-here".into(),
            label: "here".into(),
        },
        window.clone(),
    );
    let served = Served::desktop(core, hub);
    (served, sink, window)
}

const HERE_MACHINE: &str = "machine-of-the-desktop";

fn desktops() -> Desktops {
    desktops_beside(None)
}

/// The desktops and an optional third machine on their account.
fn desktops_beside(host: Option<&Machine>) -> Desktops {
    desktops_with(host, |_| {})
}

fn desktops_with(host: Option<&Machine>, configure: impl FnOnce(&mut DeviceList)) -> Desktops {
    let ask = ask(1);
    let here = machine(0x41, &ask);
    let there = machine(0xd2, &ask);
    let broker = Broker::start(false);
    broker.allow(account(), here.id, "here-token");
    broker.allow(account(), there.id, "there-token");
    let mut machines = vec![&here, &there];
    if let Some(host) = host {
        broker.allow(account(), host.id, "host-token");
        machines.push(host);
    }
    let mut devices = listed(&machines);
    configure(&mut devices);
    let scratch = Scratch::new("relay-desktops");

    let (served, sink, window) = desktop_hub();
    #[cfg(not(unix))]
    let _ = window;
    let account_gate = Arc::new(AccountReadGate::default());
    let start = |of: &Machine, token: &str, folder: &str| {
        let mut account = fake(of, token, broker.port, RelayState::On, devices.clone());
        if folder == "here" {
            account.account_gate = Arc::clone(&account_gate);
        }
        let reading = Arc::new(account);
        let client = RelayClient::start(
            reading.clone(),
            vec![Carrier::PlainTcp],
            map_path(&scratch.path().join(folder)),
            super::removals_path(&scratch.path().join(folder)),
            Arc::new(|| {}),
        );
        (client, reading)
    };
    let (hosting, hosting_account) = start(&here, "here-token", "here");
    // A desktop that does not host answers no one's asking, so the
    // hosting desktop hears the other only from the here it says on
    // connecting, and must be listening by then.
    until("the hosting desktop is connected", || {
        hosting.standing() == Standing::Connected
    });
    let (opening, opening_account) = start(&there, "there-token", "there");
    Desktops {
        opening_account,
        hosting_account,
        account_gate,
        _broker: broker,
        _scratch: scratch,
        here,
        there,
        hosting,
        opening,
        sink,
        #[cfg(unix)]
        window,
        served,
        devices,
    }
}

/// The events a connection heard, in order.
type Heard = Arc<Mutex<Vec<(String, Value)>>>;

impl Desktops {
    fn host(&self) {
        self.hosting.host(Some(Hosting {
            account: account(),
            served: Arc::clone(&self.served),
            machine: HERE_MACHINE.into(),
        }));
        until("the other desktop hears this one may be opened", || {
            self.opening
                .heard()
                .get(&self.here.id)
                .is_some_and(|h| h.openable && h.online)
        });
    }

    /// Opens the hosting desktop from the other, with a hello, and
    /// hands back the connection and the events it hears.
    fn open(&self) -> (Arc<Connection>, Heard) {
        self.open_from(&self.opening, "desk-there")
    }

    /// Opens the hosting desktop from `opening`, as the desktop app
    /// that names itself `client`.
    fn open_from(&self, opening: &RelayClient, client: &str) -> (Arc<Connection>, Heard) {
        let events: Heard = Arc::default();
        let connection = Connection::unopened(Box::new({
            let events = Arc::clone(&events);
            move |event, payload| events.lock().unwrap().push((event.to_string(), payload))
        }));
        connection.reopen_carried(opening.open(self.here.id).unwrap());
        let answer = connection
            .hello(
                json!({ "client": client, "label": "there", "protocol": [RANGE.oldest, RANGE.newest], "daemon": true, "conducts": true, "can": ["frameRepair"] }),
                PATIENCE,
            )
            .unwrap();
        assert_eq!(answer["machine"], HERE_MACHINE);
        assert_eq!(answer["account"], json!(account()));
        (connection, events)
    }
}

#[test]
fn cellular_watch_replaces_a_subscription_that_loses_greetings() {
    let world = desktops();
    world.host();
    world._broker.lose_data(world.there.id);
    let observe = watch::observing(&world.opening, account());
    until("a fresh subscription receives the list", || {
        observe()[world.here.id.to_string()]["state"] == "online"
    });
    for (folder, reason) in [
        ("here", "session-ended peer-close watch"),
        ("there", "open-timeout hello"),
        ("there", "open-renewal"),
    ] {
        let path = world
            ._scratch
            .path()
            .join(folder)
            .join("remote/relay-events.log");
        until(reason, || {
            std::fs::read_to_string(&path)
                .is_ok_and(|log| log.lines().any(|line| line.ends_with(reason)))
        });
    }
}

#[test]
fn cellular_watch_replaces_a_subscription_that_loses_accepts() {
    let world = desktops();
    world.host();
    world._broker.deafen(world.there.id);
    let observe = watch::observing(&world.opening, account());
    until("a fresh subscription receives the accept", || {
        observe()[world.here.id.to_string()]["state"] == "online"
    });
}

#[test]
fn cellular_renewal_cannot_send_a_ping_before_hello() {
    let world = desktops();
    world.host();
    let connection = Connection::unopened(Box::new(|_, _| {}));
    connection.reopen_carried(world.opening.open(world.here.id).unwrap());
    world.opening.woke();
    let path = world._scratch.path().join("there/remote/relay-events.log");
    until("the client renews", || {
        std::fs::read_to_string(&path).is_ok_and(|log| log.contains("renewed 1"))
    });
    connection
        .hello(
            json!({"watchHeld":true,"can":["frameRepair"],"protocol":[RANGE.oldest,RANGE.newest]}),
            PATIENCE,
        )
        .unwrap();
    assert!(!std::fs::read_to_string(path)
        .unwrap()
        .contains("probe-queued"));
    connection.close();
}

#[test]
fn cellular_takeover_will_does_not_evict_a_live_reader() {
    let world = desktops();
    world.host();
    world.opening.tell(Event::TakeoverWaitForTest(2 * PATIENCE));
    let (connection, _) = world.open();
    let _ = world.opening.take_back();
    // The broker publishes the old will before subscribing the new socket.
    world.hosting.woke();
    until("the replacement wakes pending retries", || {
        world.opening.take_back().contains(&world.here.id)
    });
    let path = world._scratch.path().join("there/remote/relay-events.log");
    until("the new announcement cancelled the will", || {
        std::fs::read_to_string(&path)
            .is_ok_and(|log| log.contains("peer-takeover") && !log.contains("peer-gone"))
    });
    assert!(world.opening.heard()[&world.here.id].online);
    connection
        .call_within("ping", Value::Null, PATIENCE)
        .unwrap();
    connection.close();
}

#[test]
fn dead_socket_resume() {
    for ms in [100, 300] {
        let w = desktops();
        w.host();
        let (old, _) = w.open();
        let pause = w._broker.pause_upload(w.there.id);
        pause.wait();
        w._broker.latency(w.there.id, Duration::from_millis(ms));
        let gate = &w.opening_account.account_gate;
        let hold = gate.hold();
        let path = w._scratch.path().join("there/remote/relay-events.log");
        let start = Instant::now();
        w.opening.tell(Event::Resume);
        until("list read in parallel with broker check", || gate.entered());
        until("renewed alongside the device read", || {
            assert!(old.is_alive());
            std::fs::read_to_string(&path).is_ok_and(|log| log.contains("renewed 1"))
        });
        let relay = start.elapsed();
        drop(hold);
        // The relay sends its own probe on renewal. Ask for the list
        // alongside that probe, without an extra round trip.
        let confirmed = std::thread::scope(|scope| {
            let probe = scope.spawn(|| {
                until("retained session answers", || {
                    std::fs::read_to_string(&path).is_ok_and(|log| log.contains("probe-answered"))
                });
                start.elapsed()
            });
            old.call_within("sessions_held", json!({"phoneList":true}), PATIENCE)
                .unwrap();
            probe.join().unwrap()
        });
        eprintln!(
            "resume {ms}ms relay {relay:?} retained session confirmed {confirmed:?} list {:?}",
            start.elapsed()
        );
        let log = std::fs::read_to_string(w._scratch.path().join("there/remote/relay-events.log"))
            .unwrap();
        let mut lines = log.lines();
        for word in ["check-queued", "check-sent", "renewed 1"] {
            assert!(lines.any(|line| line.ends_with(word)), "{word}: {log}");
        }
        drop(pause);
        old.close();
    }
}

#[test]
fn dead_socket_and_failed_preparation_require_a_later_reconnect() {
    let w = desktops();
    w.host();
    let (old, _) = w.open();
    let pause = w._broker.pause_upload(w.there.id);
    pause.wait();
    let keys = w.opening_account.keys_gate.hold();
    let relay_read = w.opening_account.relay_gate.hold();
    w.opening_account
        .fail_token
        .store(true, std::sync::atomic::Ordering::SeqCst);
    w.opening.tell(Event::Resume);
    until("dead reader ends", || !old.is_alive());
    until("keys and relay address in flight together", || {
        w.opening_account.keys_gate.entered() && w.opening_account.relay_gate.entered()
    });
    let log =
        std::fs::read_to_string(w._scratch.path().join("there/remote/relay-events.log")).unwrap();
    assert_eq!(log.matches("renewal-failed").count(), 1);
    assert!(log.find("renewal-failed").unwrap() < log.find("check-expired").unwrap());
    drop((keys, relay_read, pause));
    until("relay up", || w.opening.standing() == Standing::Connected);
}

/// The third computer is listed but never subscribes. Advance the accept
/// deadline only after the broker has received the opening frame.
fn unanswered_open(w: &Desktops, peer: Id, during: impl FnOnce()) {
    let topic = crate::account_crypto::wire::Topic::Device {
        account: account(),
        to: peer,
        from: w.there.id,
    }
    .to_string();
    let client = &w.opening;
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| client.open_within(peer, PATIENCE).is_err());
        until("open published", || {
            w._broker.next_published().topic == topic
        });
        during();
        let (done, answer) = std::sync::mpsc::channel();
        client.tell(Event::DrainForTest(Duration::from_secs(10), done));
        answer.recv_timeout(PATIENCE).unwrap();
        assert!(waiting.join().unwrap());
    });
    client.pace_for_test(80);
}

#[test]
fn one_timeout_leaves_the_socket_alone() {
    let stuck = machine(0x77, &ask(1));
    let w = desktops_beside(Some(&stuck));
    w.host();
    let will = w._broker.will(w.there.id);
    unanswered_open(&w, stuck.id, || {});
    let log =
        std::fs::read_to_string(w._scratch.path().join("there/remote/relay-events.log")).unwrap();
    assert!(log.contains("open-timeout accept") && !log.contains("open-renewal"));
    assert_eq!(will, w._broker.will(w.there.id));
}

#[test]
fn a_stuck_computer_beside_a_working_one_keeps_the_subscription() {
    let stuck = machine(0x77, &ask(1));
    let w = desktops_beside(Some(&stuck));
    w.host();
    let (live, _) = w.open();
    let will = w._broker.will(w.there.id);
    let host_will = w._broker.will(w.here.id);
    for _ in 0..4 {
        let hosted = w.hosting.follow_attempt(stuck.id);
        unanswered_open(&w, stuck.id, || {
            live.call_within("ping", Value::Null, PATIENCE).unwrap();
        });
        hosted.failed("no answer to hello in time");
        w.hosting.pace_for_test(80);
    }
    for (folder, stage) in [("there", "accept"), ("here", "hello")] {
        let log = std::fs::read_to_string(
            w._scratch
                .path()
                .join(folder)
                .join("remote/relay-events.log"),
        )
        .unwrap();
        assert_eq!(log.matches(&format!("open-timeout {stage}")).count(), 4);
        assert!(!log.contains("open-renewal"));
    }
    assert_eq!(will, w._broker.will(w.there.id));
    assert_eq!(host_will, w._broker.will(w.here.id));
    live.close();
}

#[test]
fn a_device_read_cannot_use_the_accept_budget() {
    let w = desktops();
    w.host();
    let gate = &w.opening_account.account_gate;
    let hold = gate.hold();
    w.opening.look();
    until("the list read starts", || gate.entered());
    let error = w
        .opening
        .open_within(w.here.id, Duration::ZERO)
        .err()
        .unwrap();
    drop(hold);
    assert!(!error.contains("published"), "{error}");
    w.opening.open(w.here.id).unwrap();
    let log =
        std::fs::read_to_string(w._scratch.path().join("there/remote/relay-events.log")).unwrap();
    assert!(log.contains("open-not-published") && !log.contains("open-timeout"));
}

#[test]
fn an_unanswered_will_during_an_open_expires_after_two_seconds() {
    let w = desktops();
    w.host();
    w._broker.deafen(w.here.id);
    let (reply, _answer) = std::sync::mpsc::channel();
    w.opening.tell(Event::Open(w.here.id, reply, None));
    w.opening.pace_for_test(80);
    let topic = crate::account_crypto::wire::Topic::All {
        account: account(),
        from: w.here.id,
    };
    w._broker
        .deliver(account(), &topic.to_string(), w._broker.will(w.here.id));
    let path = w._scratch.path().join("there/remote/relay-events.log");
    until("will held during open", || {
        std::fs::read_to_string(&path).is_ok_and(|log| log.contains("peer-hold"))
    });
    assert!(w.opening.heard()[&w.here.id].online);
    let (done, answer) = std::sync::mpsc::channel();
    w.opening
        .tell(Event::DrainForTest(Duration::from_secs(2), done));
    answer.recv_timeout(PATIENCE).unwrap();
    assert!(!w.opening.heard()[&w.here.id].online);
}

#[test]
fn beta_51_reader_reopens_after_repeated_renewals() {
    let w = desktops();
    w.host();
    // Beta 51 marks the computer offline on every current will. Its
    // follower closes the reader and opens again upon rediscovery.
    w.opening.tell(Event::TakeoverWaitForTest(Duration::ZERO));
    let (mut reader, _) = w.open();
    let path = w._scratch.path().join("there/remote/relay-events.log");
    for n in 1..=3 {
        let _ = w.opening.take_back();
        w.hosting.woke();
        until("the old reader sees the will and rediscovery", || {
            w.opening.take_back().contains(&w.here.id)
        });
        assert_eq!(
            std::fs::read_to_string(&path)
                .unwrap()
                .matches("peer-gone computer")
                .count(),
            n
        );
        reader.close();
        reader = w.open().0;
        reader.call_within("ping", Value::Null, PATIENCE).unwrap();
    }
    reader.close();
}

#[path = "latency.rs"]
mod latency;

#[test]
fn resume_during_metered_check_renews_without_losing_the_session() {
    let w = desktops();
    w.host();
    let (reader, _) = w.open();
    let pause = w._broker.pause_upload(w.there.id);
    pause.wait();
    let path = w._scratch.path().join("there/remote/relay-events.log");
    w.opening.tell(Event::Metered);
    until("the metered check has left", || {
        std::fs::read_to_string(&path).is_ok_and(|log| log.contains("check-sent"))
    });
    w.opening.tell(Event::Resume);
    until("the outstanding check prompted renewal", || {
        assert!(reader.is_alive());
        std::fs::read_to_string(&path).is_ok_and(|log| log.contains("renewed 1"))
    });
    reader.call_within("ping", Value::Null, PATIENCE).unwrap();
    let log = std::fs::read_to_string(path).unwrap();
    assert_eq!(log.matches("check-sent").count(), 1);
    assert_eq!(log.matches("renewed ").count(), 1);
    drop(pause);
    reader.close();
}
