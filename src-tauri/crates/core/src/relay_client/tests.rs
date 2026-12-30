// The desktop's client of the relay: the picker's rows and the machine map
// alone, then the client against a broker in the test's own process, opening
// a host that runs a daemon of its own, as the desktop opens one of the
// account's machines.

use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::account_crypto::relay::ProtocolRange;
use crate::account_crypto::wire::RelayState;
use crate::relay_host::test_support::id;

fn heard(openable: bool, online: bool, oldest: u32, newest: u32) -> Heard {
    Heard {
        openable,
        watch_held: true,
        online,
        protocol: ProtocolRange { oldest, newest },
        chord_version: "1.0.0".into(),
        asleep: None,
    }
}

fn listed(byte: u8, name: &str, current: bool) -> Listed {
    Listed {
        device: id(byte),
        name: Some(name.into()),
        platform: "linux".into(),
        chord_version: "0.9.0".into(),
        last_seen: 1_800_000_000,
        current,
        collects: false,
    }
}

#[test]
fn the_picker_lists_every_other_machine_with_whether_it_can_be_opened() {
    let scratch = crate::scratch::Scratch::new("relay-client-rows");
    let map = MachineMap::load(map_path(scratch.path()));
    map.learn("m-nuc", id(5));
    let listed = [
        listed(1, "this", true),
        listed(2, "lab", false),
        listed(3, "studio", false),
        listed(4, "buildbox", false),
        listed(5, "nuc", false),
        listed(6, "MacBook Pro", false),
        listed(7, "pi", false),
    ];
    let heard = HashMap::from([
        (id(2), heard(true, true, RANGE.oldest, RANGE.newest)),
        (id(3), heard(true, false, RANGE.oldest, RANGE.newest)),
        (id(4), heard(true, true, 0, RANGE.oldest.saturating_sub(1))),
        (id(6), heard(false, true, RANGE.oldest, RANGE.newest)),
        (id(7), heard(true, true, RANGE.newest + 1, RANGE.newest + 2)),
    ]);

    let rows = rows(&listed, &heard, &map);
    let seen: Vec<(&str, &str, bool)> = rows
        .iter()
        .map(|row| (row.name.as_deref().unwrap(), row.state, row.choosable))
        .collect();
    let update = if RANGE.oldest == 0 {
        "online"
    } else {
        "update"
    };
    let mut wanted = vec![
        ("lab", "online", true),
        ("buildbox", update, update == "online"),
        ("pi", "app_update", false),
        ("nuc", "offline", false),
        ("studio", "offline", false),
        ("MacBook Pro", "closed", false),
    ];
    if update == "online" {
        wanted.swap(0, 1);
    }
    assert_eq!(seen, wanted);
    let nuc = rows
        .iter()
        .find(|row| row.device == id(5).to_string())
        .unwrap();
    assert_eq!(nuc.machine.as_deref(), Some("m-nuc"));
    assert_eq!(
        rows[0].chord_version, "1.0.0",
        "the version a here said wins"
    );
}

#[test]
fn a_machine_that_said_it_went_to_sleep_is_asleep_since_then() {
    let scratch = crate::scratch::Scratch::new("relay-client-asleep");
    let map = MachineMap::load(map_path(scratch.path()));
    let listed = [listed(2, "studio", false), listed(3, "nuc", false)];
    let slept = 1_800_000_600;
    let heard = HashMap::from([
        (
            id(2),
            Heard {
                asleep: Some(slept),
                ..heard(true, false, RANGE.oldest, RANGE.newest)
            },
        ),
        (id(3), heard(true, false, RANGE.oldest, RANGE.newest)),
    ]);

    let rows = rows(&listed, &heard, &map);
    let seen: Vec<(&str, &str, u64)> = rows
        .iter()
        .map(|row| (row.name.as_deref().unwrap(), row.state, row.last_seen))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("nuc", "offline", 1_800_000_000),
            ("studio", "asleep", slept)
        ]
    );
}

#[test]
fn the_machine_map_is_kept_and_a_device_is_one_machine_at_a_time() {
    let scratch = crate::scratch::Scratch::new("relay-client-map");
    let path = map_path(scratch.path());
    let map = MachineMap::load(path.clone());
    assert_eq!(map.device("m1"), None);

    map.learn("m1", id(1));
    map.learn("m2", id(2));
    // m1 signed in again: a new device for the same machine.
    map.learn("m1", id(3));
    // A device that says it is another machine is that machine only.
    map.learn("m3", id(2));

    let again = MachineMap::load(path);
    assert_eq!(again.device("m1"), Some(id(3)));
    assert_eq!(again.device("m2"), None);
    assert_eq!(again.device("m3"), Some(id(2)));
    assert_eq!(again.machine(&id(2)).as_deref(), Some("m3"));
    assert_eq!(again.all().len(), 2);
}

#[test]
fn a_machine_map_that_does_not_read_is_empty() {
    let scratch = crate::scratch::Scratch::new("relay-client-map-bad");
    let path = map_path(scratch.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"not json").unwrap();
    assert!(MachineMap::load(path).all().is_empty());
}

#[test]
fn the_relays_state_reads_as_the_window_shows_it() {
    assert_eq!(
        Standing::Off(RelayState::Off, "x".into()).json(),
        json!({ "state": "off", "detail": "x" })
    );
    assert_eq!(
        Standing::Off(RelayState::Blocked, "x".into()).json()["state"],
        "blocked"
    );
    assert_eq!(
        Standing::Off(RelayState::UpgradeRequired, "x".into()).json()["state"],
        "upgrade"
    );
    assert_eq!(Standing::Connected.json(), json!({ "state": "connected" }));
    assert_eq!(Standing::SignedOut.json()["state"], "signed_out");
}

#[cfg(unix)]
mod through_the_broker {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::{json, Value};
    use zeroize::Zeroizing;

    use super::super::*;
    use crate::account_crypto::device::DeviceKeys;
    use crate::account_crypto::wire::{
        DeviceList, RelayConfig, RelayState, RemovalPage, RemovalStatement, SigningPublicKey,
        MAX_BYTES_PER_SECOND, MAX_FRAME_BYTES, MAX_PUBLISHES_PER_SECOND, TOPIC_PREFIX,
    };
    use crate::client::Connection;
    use crate::daemon::Served;
    use crate::hub::{Hub, Limits};
    use crate::relay::fake_broker::{Broker, PATIENCE};
    use crate::relay_host::test_support::{
        account, ask, id, listed, machine, removal, Address, Machine, UNIX,
    };
    use crate::relay_host::{Handle, Identity, Runner, Status, Token, Unready};
    use crate::scratch::Scratch;
    use crate::Core;

    mod review906 {
        use super::*;

        /// The doc says a foreground check waits at most 30 seconds altogether.
        /// The uplink dies under an image of 1.3 MB, as after picking a screenshot.
        #[test]
        fn a_dead_uplink_under_a_large_image_is_replaced_within_the_hard_bound() {
            use base64::Engine;
            let (world, connection) = opened_world();
            while world._broker.connected.try_recv().is_ok() {}
            let pause = world._broker.pause_upload(world.desktop.id);
            pause.wait();
            let before = world.client.published().len();
            let image =
                base64::engine::general_purpose::STANDARD.encode(incompressible(1_000_000, 906));
            let _sending = std::thread::spawn({
                let connection = Arc::clone(&connection);
                move || connection.call("ping", json!({"image": image}))
            });
            until("image frames go out", || {
                world.client.published()[before..]
                    .iter()
                    .any(|(_, size)| *size > 64 * 1024)
            });
            world.client.check();
            let start = Instant::now();
            let desktop = world.desktop.id.to_string();
            let reconnected = loop {
                match world._broker.connected.recv_timeout(Duration::from_secs(1)) {
                    Ok(up) if up.client_id == desktop => break true,
                    _ if start.elapsed() > Duration::from_secs(60) => break false,
                    _ => {}
                }
            };
            eprintln!("reconnected={reconnected} after {:?}", start.elapsed());
            // The runner would not stop either while it is stuck in a publish.
            drop(pause);
            assert!(reconnected, "still on the dead connection after 60 s");
        }

        /// The computer vanished without a word (lid closed, its network lost) while
        /// the app was away for a few seconds; the broker has not noticed yet.
        #[test]
        fn a_return_finds_a_computer_gone_without_a_word() {
            let (world, connection) = opened_world();
            world._broker.deafen(world.host.id);
            world.client.check();
            world.client.look();
            let start = Instant::now();
            while connection.is_alive() && start.elapsed() < Duration::from_secs(25) {
                std::thread::sleep(Duration::from_millis(50));
            }
            eprintln!(
                "alive={} after {:?}",
                connection.is_alive(),
                start.elapsed()
            );
            assert!(
                !connection.is_alive(),
                "25 s after the return the session still stands"
            );
        }

        /// A dead uplink with nothing large on its way: what the app writes by
        /// itself goes into the kernel's buffer.
        #[test]
        fn small_writes_do_not_keep_a_dead_connection() {
            let (world, connection) = opened_world();
            while world._broker.connected.try_recv().is_ok() {}
            let _pause = world._broker.pause_upload(world.desktop.id);
            _pause.wait();
            world.client.check();
            let start = Instant::now();
            let desktop = world.desktop.id.to_string();
            let after = loop {
                // As the app asks on its own after a return: presence and lists.
                world.client.look();
                match world._broker.connected.recv_timeout(Duration::from_secs(1)) {
                    Ok(up) if up.client_id == desktop => break start.elapsed(),
                    _ if start.elapsed() > Duration::from_secs(40) => break start.elapsed(),
                    _ => {}
                }
            };
            eprintln!("replaced after {after:?}");
            drop(connection);
            assert!(
                after < Duration::from_secs(8),
                "replaced only after {after:?}"
            );
        }

        /// The hosting desktop's one thread waits on the account (a slow reread of
        /// the device list) while a phone uploads, with more than 64 small event
        /// frames waiting for the pace, as when agents stream.
        #[test]
        fn a_hosting_desktop_survives_a_slow_account_read_under_two_way_traffic() {
            use crate::events::Sink;
            let world = desktops();
            world.host();
            let (connection, _) = world.open();
            let big = noise(8_000_000);
            let small = |n: usize| {
                for n in 0..n {
                    world.sink.emit("review-event", json!({"n": n}));
                }
            };
            let before = world.hosting.published().len();
            small(400);
            until("event frames are published", || {
                world.hosting.published().len() > before
            });
            eprintln!(
                "published in 0.4 s: {}",
                world.hosting.published().len() - before
            );
            let held = world.account_gate.hold();
            world.hosting.look();
            until("the account read reaches its gate", || {
                world.account_gate.entered()
            });
            small(1);
            let uploading: usize = world.opening.published().len();
            let _sending = std::thread::spawn({
                let connection = Arc::clone(&connection);
                move || {
                    connection.call_within("ping", json!({"image": big}), Duration::from_secs(120))
                }
            });
            let bytes = || {
                world.opening.published()[uploading..]
                    .iter()
                    .map(|p| p.1)
                    .sum::<usize>()
            };
            let start = Instant::now();
            while bytes() < 5_000_000 && start.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(50));
            }
            eprintln!("{} bytes sent in {:?}", bytes(), start.elapsed());
            drop(held);
            let start = Instant::now();
            let mut alive = false;
            while start.elapsed() < Duration::from_secs(60) {
                let opened = world.opening.open(world.here.id);
                if opened.is_ok() {
                    alive = true;
                    break;
                }
                eprintln!(
                    "{:?}: {:?}; hosting published {}",
                    start.elapsed(),
                    opened.err(),
                    world.hosting.published().len()
                );
                std::thread::sleep(Duration::from_millis(200));
            }
            eprintln!("hosting answers: {alive}");
            if !alive {
                std::process::exit(101);
            } // its threads never end
        }
    }
    const MACHINE: &str = "machine-through-the-relay";

    /// An account as one device of it reads it: signed in as `device`, the
    /// relay in the state the test sets, at the broker's port.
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
        status: Arc<Status>,
        wall_gate: AccountReadGate,
        wall: Mutex<std::time::SystemTime>,
        signed_out: Mutex<bool>,
        token_gate: AccountReadGate,
        clock: Mutex<Option<Instant>>,
        ticket: Mutex<Result<Option<String>, Unready>>,
        relay_gate: AccountReadGate,
        account_gate: Arc<AccountReadGate>,
        access: Mutex<std::sync::Weak<chord_link::account_store::Access>>,
        address: Address,
        state: Mutex<RelayState>,
        devices: Mutex<DeviceList>,
        removals: Vec<RemovalStatement>,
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
            Ok((*from == self.aspk).then(Vec::new))
        }

        fn token(&self, _stale: Option<&str>) -> Result<Token, Unready> {
            self.token_gate.pass();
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
        fn relay_now(&self) -> Instant {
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

        fn devices(&self) -> Result<DeviceList, Unready> {
            self.account_gate.pass();
            Ok(self.devices.lock().unwrap().clone())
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
            status: Arc::new(Status::default()),
            wall_gate: AccountReadGate::default(),
            wall: Mutex::new(std::time::SystemTime::now()),
            signed_out: Mutex::new(false),
            token_gate: AccountReadGate::default(),
            clock: Mutex::new(None),
            ticket: Mutex::new(Ok(None)),
            relay_gate: AccountReadGate::default(),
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
        }
    }

    const TICKET: &str = "relay-only-test-marker";
    const FRESH: &str = "replacement-relay-marker";

    impl FakeAccount {
        fn issue(&self, password: &str) {
            *self.ticket.lock().unwrap() = Ok(Some(password.to_owned()));
        }

        fn advance(&self, seconds: u64) {
            *self.clock.lock().unwrap().get_or_insert_with(Instant::now) +=
                Duration::from_secs(seconds);
        }
    }

    impl World {
        fn deadline(&self, host: bool) -> Instant {
            let start = Instant::now();
            loop {
                let (send, recv) = std::sync::mpsc::channel();
                if host {
                    self.handle.as_ref().unwrap().deadline_for_test(send);
                } else {
                    self.client.tell(Event::DeadlineForTest(send));
                }
                let (due, carrier) = recv
                    .recv_timeout(PATIENCE.saturating_sub(start.elapsed()))
                    .expect("still connected");
                assert_eq!(carrier, 0, "authentication cannot rotate the carrier");
                if let Some(due) = due {
                    return due;
                }
                assert!(start.elapsed() < PATIENCE);
                std::thread::yield_now();
            }
        }

        fn renew_at(&self, host: bool) -> Instant {
            if host {
                self.handle.as_ref().unwrap().renew()
            } else {
                self.client.tell(Event::RenewForTest)
            }
            self.deadline(host)
        }
    }

    fn renewal_outage(host: bool, refusal: bool) {
        let (world, connection) = opened_world();
        let api = if host {
            &world.host_account
        } else {
            &world.reading
        };
        api.advance(100);
        while world._broker.connected.try_recv().is_ok() {}
        if refusal {
            api.issue(TICKET);
        } else {
            *api.ticket.lock().unwrap() = Err(Unready::RelayUnavailable(Duration::from_secs(37)));
        }
        let due = world.renew_at(host);
        let delay = due.duration_since(api.relay_now());
        if refusal {
            assert_eq!(delay, Duration::from_secs(15));
            for _ in 0..2 {
                assert!(world._broker.next_connected().password == TICKET.as_bytes());
            }
        } else {
            assert!((Duration::from_secs(37)..Duration::from_secs(38)).contains(&delay));
        }
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
        api.address.set(None);
        let before = api.address.calls();
        *api.clock.lock().unwrap() = Some(due);
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
        let retry = world.deadline(host);
        assert!(retry > due && retry <= due + Duration::from_secs(60));
        assert_eq!(api.address.calls(), before + 1);
        assert!(world._broker.connected.try_recv().is_err());
        api.issue(FRESH);
        api.address.set(Some(world.port));
        world._broker.allow(account(), api.device, FRESH);
        *api.clock.lock().unwrap() = Some(retry);
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
        assert!(world._broker.next_connected().password == FRESH.as_bytes());
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
    }

    #[test]
    fn ticket_client_waits_on_503_and_survives_timeout() {
        renewal_outage(false, false)
    }
    #[test]
    fn ticket_host_waits_on_503_and_survives_timeout() {
        renewal_outage(true, false)
    }
    #[test]
    fn ticket_client_survives_refusal_then_timeout() {
        renewal_outage(false, true)
    }
    #[test]
    fn ticket_host_survives_refusal_then_timeout() {
        renewal_outage(true, true)
    }

    #[test]
    fn ticket_client_does_not_renew_with_the_old_ticket() {
        failed_renewal(false);
    }
    #[test]
    fn ticket_host_does_not_renew_with_the_old_ticket() {
        failed_renewal(true);
    }

    fn failed_renewal(host: bool) {
        let (world, connection) = opened_world();
        let api = if host {
            &world.host_account
        } else {
            &world.reading
        };
        api.issue(TICKET);
        world._broker.allow(account(), api.device, TICKET);
        while world._broker.connected.try_recv().is_ok() {}
        world.renew_at(host);
        assert!(world._broker.next_connected().password == TICKET.as_bytes());
        api.address.set(None);
        let retry = world.renew_at(host);
        assert!(retry < api.relay_now() + Duration::from_secs(6));
        assert!(world._broker.connected.try_recv().is_err());
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
    }

    #[test]
    fn ticket_address_check_upgrades_a_token_connection() {
        let (world, connection) = opened_world();
        while world._broker.connected.try_recv().is_ok() {}
        let hold = world.reading.relay_gate.hold();
        world.client.woke();
        until("address check", || world.reading.relay_gate.entered());
        assert!(world._broker.next_connected().password == b"desktop-token");
        world.reading.issue(TICKET);
        world._broker.allow(account(), world.desktop.id, TICKET);
        drop(hold);
        world.deadline(false);
        assert!(world
            ._broker
            .connected
            .try_recv()
            .is_ok_and(|sent| sent.password == TICKET.as_bytes()));
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
    }

    fn ticket_fixture() -> (
        Broker,
        FakeAccount,
        chord_link::relay_client::lookup::Lookup,
    ) {
        let device = machine(0xd1, &ask(1));
        let broker = Broker::start(false);
        let api = fake(
            &device,
            "access",
            broker.port,
            RelayState::On,
            listed(&[&device]),
        );
        api.advance(0);
        (broker, api, Default::default())
    }

    #[test]
    fn ticket_answer_supersedes_a_blocked_access_token_refresh() {
        for unavailable in [false, true] {
            let (broker, api, lookup) = ticket_fixture();
            let read = || lookup.read(api.device, || api.relay_now(), &api, None, || 0);
            read().unwrap();
            broker.allow(account(), api.device, TICKET);
            std::thread::scope(|scope| {
                let hold = api.token_gate.hold();
                let attempt = scope.spawn(|| {
                    lookup.connect(
                        &api,
                        account(),
                        api.device,
                        (&[Carrier::PlainTcp], &mut 0),
                        1,
                        Some("access"),
                    )
                });
                until("refresh", || api.token_gate.entered());
                if unavailable {
                    *api.ticket.lock().unwrap() =
                        Err(Unready::RelayUnavailable(Duration::from_secs(2)));
                    assert!(read().is_err());
                } else {
                    api.issue(TICKET);
                    read().unwrap();
                }
                drop(hold);
                let result = attempt.join().unwrap();
                if unavailable {
                    assert!(matches!(result, Err(Unready::RelayUnavailable(_))));
                } else {
                    assert!(result.is_ok());
                    assert!(broker.next_connected().password == TICKET.as_bytes());
                }
                assert!(broker.connected.try_recv().is_err());
            });
        }
    }

    #[test]
    fn ticket_failure_needs_a_successful_ticketless_answer_before_using_access() {
        for unavailable in [false, true] {
            let (broker, api, lookup) = ticket_fixture();
            let read = || lookup.read(api.device, || api.relay_now(), &api, None, || 0);
            let connect = || {
                lookup.connect(
                    &api,
                    account(),
                    api.device,
                    (&[Carrier::PlainTcp], &mut 0),
                    1,
                    None,
                )
            };
            broker.allow(account(), api.device, "access");
            if unavailable {
                read().unwrap();
                *api.ticket.lock().unwrap() =
                    Err(Unready::RelayUnavailable(Duration::from_secs(2)));
                assert!(read().is_err());
                assert!(connect().is_err());
                api.advance(60);
            } else {
                api.issue(TICKET);
                read().unwrap();
                lookup.refused();
            }
            api.address.set(None);
            assert!(connect().is_err());
            assert!(broker.connected.try_recv().is_err());

            api.address.set(Some(broker.port));
            *api.ticket.lock().unwrap() = Ok(None);
            read().unwrap();
            let calls = api.address.calls();
            let _up = connect().unwrap();
            assert!(broker.next_connected().password == b"access");
            assert_eq!(api.address.calls(), calls);
        }
    }

    #[test]
    fn ticket_issuance_can_be_switched_off_without_restarting_discovery() {
        for relay_off in [false, true] {
            let (broker, api, lookup) = ticket_fixture();
            let read = || lookup.read(api.device, || api.relay_now(), &api, None, || 0);
            api.issue(TICKET);
            read().unwrap();
            *api.ticket.lock().unwrap() = Ok(None);
            if relay_off {
                *api.state.lock().unwrap() = RelayState::Off;
                assert_eq!(read().unwrap().state, RelayState::Off);
                *api.state.lock().unwrap() = RelayState::On;
            }
            assert_eq!(read().unwrap().state, RelayState::On);
            assert!(!lookup.ticketed());
            api.address.set(None);
            read().unwrap();
            // The cached address uses the longer access-token retry delay again.
            let calls = api.address.calls();
            api.advance(2);
            read().unwrap();
            assert_eq!(api.address.calls(), calls);
            broker.allow(account(), api.device, "access");
            let _up = lookup
                .connect(
                    &api,
                    account(),
                    api.device,
                    (&[Carrier::PlainTcp], &mut 0),
                    1,
                    None,
                )
                .unwrap();
            assert!(broker.next_connected().password == b"access");
        }
    }

    #[test]
    fn ticket_rollback_keeps_the_session_on_both_runners() {
        let (world, connection) = opened_world();
        while world._broker.connected.try_recv().is_ok() {}
        for host in [true, false] {
            let api = if host {
                &world.host_account
            } else {
                &world.reading
            };
            api.issue(TICKET);
            world._broker.allow(account(), api.device, TICKET);
            world.renew_at(host);
            assert!(world._broker.next_connected().password == TICKET.as_bytes());

            *api.ticket.lock().unwrap() = Ok(None);
            world._broker.allow(account(), api.device, &api.token);
            world.renew_at(host);
            assert!(world._broker.next_connected().password == api.token.as_bytes());
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();
        }
    }

    #[test]
    fn ticket_is_withheld_after_signing_in_as_another_device() {
        let (broker, mut api, lookup) = ticket_fixture();
        let original = api.device;
        api.issue(TICKET);
        lookup
            .read(original, || api.relay_now(), &api, None, || 0)
            .unwrap();
        broker.allow(account(), original, TICKET);
        api.device = id(1);
        assert!(matches!(
            lookup.connect(
                &api,
                account(),
                original,
                (&[Carrier::PlainTcp], &mut 0),
                1,
                None
            ),
            Err(Unready::SignedOut)
        ));
        assert!(broker.connected.try_recv().is_err());
    }

    #[test]
    fn ticket_age_includes_the_request_and_sleep_on_the_client() {
        ticket_age(false);
    }
    #[test]
    fn ticket_age_includes_the_request_and_sleep_on_the_host() {
        ticket_age(true);
    }

    fn ticket_age(host: bool) {
        let (world, connection) = opened_world();
        let api = if host {
            &world.host_account
        } else {
            &world.reading
        };
        api.advance(100);
        api.issue(TICKET);
        world._broker.allow(account(), api.device, TICKET);
        let hold = api.relay_gate.hold();
        if host {
            world.handle.as_ref().unwrap().renew()
        } else {
            world.client.tell(Event::RenewForTest)
        }
        until("ticket lookup", || api.relay_gate.entered());
        api.advance(40);
        *api.wall.lock().unwrap() += Duration::from_secs(100);
        drop(hold);
        let left = world
            .deadline(host)
            .duration_since(api.relay_now())
            .as_secs();
        assert!((665..680).contains(&left));
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
    }

    #[test]
    fn ticket_takeover_uses_the_answer_already_in_flight() {
        let (broker, api, lookup) = ticket_fixture();
        let read = || lookup.read(api.device, || api.relay_now(), &api, None, || 0);
        api.issue(TICKET);
        read().unwrap();
        api.advance(900);
        api.issue(FRESH);
        broker.allow(account(), api.device, FRESH);
        std::thread::scope(|scope| {
            let request = api.relay_gate.hold();
            let pending = scope.spawn(read);
            until("background read", || api.relay_gate.entered());
            // The takeover checks the old answer under the cache lock.
            let check = api.wall_gate.hold();
            let attempt = scope.spawn(|| {
                lookup.connect(
                    &api,
                    account(),
                    api.device,
                    (&[Carrier::PlainTcp], &mut 0),
                    1,
                    None,
                )
            });
            until("cached ticket check", || api.wall_gate.entered());
            drop(request);
            drop(check);
            pending.join().unwrap().unwrap();
            let up = attempt.join().unwrap().unwrap();
            assert!(up.discovered);
            assert!(broker.next_connected().password == FRESH.as_bytes());
            assert_eq!(api.address.calls(), 2);
        });
    }

    #[test]
    fn ticket_lookup_cannot_reuse_an_answer_for_another_device() {
        let (broker, api, lookup) = ticket_fixture();
        lookup
            .read(api.device, || api.relay_now(), &api, None, || 0)
            .unwrap();
        api.address.set(None);
        assert!(lookup
            .connect(
                &api,
                account(),
                id(1),
                (&[Carrier::PlainTcp], &mut 0),
                1,
                None
            )
            .is_err());
        assert_eq!(api.address.calls(), 2);
        assert!(lookup
            .read(id(1), || api.relay_now(), &api, None, || 0)
            .is_err());
        assert!(broker.connected.try_recv().is_err());
    }

    #[test]
    fn ticket_failed_address_check_preserves_the_original_deadline() {
        let (world, connection) = opened_world();
        let api = &world.reading;
        api.advance(100);
        api.issue(TICKET);
        world._broker.allow(account(), api.device, TICKET);
        let due = world.renew_at(false);
        api.address.set(None);
        world.client.woke();
        let retry = world.deadline(false);
        assert!(retry < due);
        api.address.set(Some(world.port));
        *api.clock.lock().unwrap() = Some(retry);
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
        assert_eq!(world.deadline(false), due);
    }

    #[test]
    fn ticket_backoff_grows_diverges_caps_and_resets() {
        let (_, api, lookup) = ticket_fixture();
        let sample = |random| {
            api.issue(TICKET);
            let read = || lookup.read(api.device, || api.relay_now(), &api, None, || random);
            let config = read().unwrap();
            *api.ticket.lock().unwrap() = Err(Unready::RelayUnavailable(Duration::from_secs(2)));
            let mut delays = Vec::new();
            for _ in 0..10 {
                let Err(Unready::RelayUnavailable(delay)) = lookup.read(
                    api.device,
                    || api.relay_now(),
                    &api,
                    Some(&config),
                    || random,
                ) else {
                    panic!("expected a delay")
                };
                assert!(delay > Duration::from_secs(2) && delay <= Duration::from_secs(60));
                let calls = api.address.calls();
                lookup.retry_now();
                api.advance(1);
                assert!(read().is_ok());
                assert_eq!(api.address.calls(), calls);
                api.advance(60);
                delays.push(delay);
            }
            assert!(delays[..7].windows(2).all(|pair| pair[0] < pair[1]));
            delays
        };
        let slow = sample(0);
        assert_ne!(slow, sample(u32::MAX));
        assert_eq!(slow, sample(0));
    }

    #[test]
    fn ticket_during_503_needs_the_same_signed_in_device_and_wall_time_left() {
        let (broker, api, lookup) = ticket_fixture();
        api.issue(TICKET);
        broker.allow(account(), api.device, TICKET);
        let read = || lookup.read(api.device, || api.relay_now(), &api, None, || 0);
        let config = read().unwrap();
        *api.ticket.lock().unwrap() = Err(Unready::RelayUnavailable(Duration::from_secs(7)));
        assert!(lookup
            .read(api.device, || api.relay_now(), &api, Some(&config), || 0)
            .is_err());
        let connect = || {
            lookup.connect(
                &api,
                account(),
                api.device,
                (&[Carrier::PlainTcp], &mut 0),
                1,
                None,
            )
        };
        assert!(read().is_ok());
        let up = connect().unwrap();
        assert!(broker.next_connected().password == TICKET.as_bytes());
        drop(up);
        *api.signed_out.lock().unwrap() = true;
        assert!(matches!(connect(), Err(Unready::SignedOut)));
        *api.signed_out.lock().unwrap() = false;
        *api.wall.lock().unwrap() += Duration::from_secs(900);
        assert!(matches!(connect(), Err(Unready::RelayUnavailable(_))));
        assert_eq!(api.address.calls(), 2);
        assert!(broker.connected.try_recv().is_err());
        api.advance(60);
        api.address.set(None);
        for _ in 0..12 {
            let Err(Unready::RelayUnavailable(delay)) = read() else {
                panic!("expired ticket")
            };
            assert!(delay <= Duration::from_secs(60));
            api.advance(60);
        }
    }

    #[test]
    fn ticket_renewals_keep_the_session_and_secrets_out_of_diagnostics() {
        // Capture the runners' actual stdout and stderr in an isolated test process.
        const CHILD: &str = "CHORD_RELAY_LOG_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let logs = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(!logs.contains(TICKET) && !logs.contains(FRESH));
            assert!(
                output.status.success() && logs.contains("1 passed"),
                "{logs}"
            );
            return;
        }

        let (mut world, connection) = opened_world();
        while world._broker.connected.try_recv().is_ok() {}
        for host in [true, false] {
            let api = if host {
                &world.host_account
            } else {
                &world.reading
            };
            api.issue(TICKET);
            world._broker.allow(account(), api.device, TICKET);
            let renew = || {
                if host {
                    world.handle.as_ref().unwrap().renew()
                } else {
                    world.client.tell(Event::RenewForTest)
                }
            };
            renew();
            let sent = world._broker.next_connected();
            assert!(sent.password == TICKET.as_bytes());
            assert!(!format!("{sent:?}").contains(TICKET));
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();

            api.issue(FRESH);
            world._broker.allow(account(), api.device, FRESH);
            api.advance(780);
            // Ordinary traffic wakes the runner after the supplied clock advances.
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();
            assert!(world._broker.next_connected().password == FRESH.as_bytes());
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();
            assert_eq!(api.address.calls(), 3);
        }
        let diagnostics = json!([
            world.client.standing().json(),
            world.host_account.status.json()
        ])
        .to_string();
        assert!(world.client.quit(PATIENCE));
        world.handle.take().unwrap().stop();
        let journal =
            std::fs::read_to_string(world._scratch.path().join("remote/relay-events.log")).unwrap();
        assert!(journal.contains("renewed"));
        for secret in [TICKET, FRESH] {
            assert!(!diagnostics.contains(secret) && !journal.contains(secret));
        }
    }

    #[test]
    fn ticket_takeovers_reuse_a_recent_answer_and_refresh_before_connecting_after_sleep() {
        for event in [Event::Woke, Event::Network] {
            let (world, connection) = opened_world();
            while world._broker.connected.try_recv().is_ok() {}
            world.reading.issue(TICKET);
            world._broker.allow(account(), world.desktop.id, TICKET);
            world.client.tell(Event::RenewForTest);
            assert!(world._broker.next_connected().password == TICKET.as_bytes());
            let hold = world.reading.relay_gate.hold();
            world.client.tell(event);
            assert!(world._broker.next_connected().password == TICKET.as_bytes());
            until("background read", || world.reading.relay_gate.entered());
            drop(hold);
            until("address read", || world.reading.address.calls() == 3);
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();
            world.reading.issue(FRESH);
            world._broker.allow(account(), world.desktop.id, FRESH);
            *world.reading.wall.lock().unwrap() += Duration::from_secs(900);
            world.client.woke();
            assert!(world._broker.next_connected().password == FRESH.as_bytes());
            world.deadline(false);
            assert_eq!(world.reading.address.calls(), 4);
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();
        }
    }

    #[test]
    fn ticket_connections_start_and_reconnect_with_the_latest_answer_on_both_runners() {
        for host in [true, false] {
            crate::scratch::isolate();
            let scratch = Scratch::new("ticket-reconnect");
            let broker = Broker::start(false);
            let device = machine(0xd1, &ask(1));
            let api = Arc::new(fake(
                &device,
                "access",
                broker.port,
                RelayState::On,
                listed(&[&device]),
            ));
            api.issue(TICKET);
            broker.allow(account(), device.id, TICKET);
            let handle = host.then(|| start_host_account(api.clone(), &scratch));
            let client = (!host).then(|| {
                RelayClient::start(
                    api.clone(),
                    vec![Carrier::PlainTcp],
                    map_path(scratch.path()),
                    removals_path(scratch.path()),
                    Arc::new(|| {}),
                )
            });
            assert!(broker.next_connected().password == TICKET.as_bytes());
            broker.next_published();
            let hold = api.relay_gate.hold();
            broker.drop_socket(device.id);
            until("new discovery after the drop", || api.relay_gate.entered());
            api.advance(900);
            api.issue(FRESH);
            broker.allow(account(), device.id, FRESH);
            drop(hold);
            assert!(broker.next_connected().password == FRESH.as_bytes());
            broker.next_published();
            // Sleep covered the request itself, so its answer also aged out.
            assert_eq!(api.address.calls(), 3);
            if let Some(handle) = handle {
                handle.stop();
            }
            if let Some(client) = client {
                assert!(client.quit(PATIENCE));
            }
        }
    }

    #[test]
    fn ticket_failures_never_select_a_token_and_refusal_refreshes_once() {
        use chord_link::relay_client::lookup::Lookup;
        let device = machine(0xd1, &ask(1));
        let broker = Broker::start(false);
        let api = fake(
            &device,
            "access",
            broker.port,
            RelayState::On,
            listed(&[&device]),
        );
        api.advance(0);
        let lookup = Lookup::default();
        let read = || lookup.read(device.id, || api.relay_now(), &api, None, || 0);
        let connect = || {
            lookup.connect(
                &api,
                account(),
                device.id,
                (&[Carrier::PlainTcp], &mut 0),
                1,
                None,
            )
        };
        read().unwrap();
        *api.ticket.lock().unwrap() = Err(Unready::RelayUnavailable(Duration::from_secs(7)));
        assert!(read().is_err());
        lookup.retry_now();
        api.advance(6);
        assert!(connect().is_err());
        assert_eq!(api.address.calls(), 2);
        api.advance(2);
        api.address.set(None);
        assert!(read().is_err());
        assert!(broker.connected.try_recv().is_err());

        api.address.set(Some(broker.port));
        api.issue(TICKET);
        broker.allow(account(), device.id, TICKET);
        let config = read().unwrap();
        assert!(!format!("{config:?}").contains(TICKET));
        api.address.set(None);
        read().unwrap();
        let up = connect().unwrap();
        assert!(broker.next_connected().password == TICKET.as_bytes());
        assert!((765..780).contains(
            &up.renew_at
                .saturating_duration_since(api.relay_now())
                .as_secs()
        ));
        drop(up);
        api.advance(780);
        assert!(connect().is_err());
        assert!(broker.connected.try_recv().is_err());

        api.address.set(Some(broker.port));
        lookup.retry_now();
        read().unwrap();
        api.issue(FRESH);
        broker.allow(account(), device.id, FRESH);
        let up = connect().unwrap();
        assert!(broker.next_connected().password == TICKET.as_bytes());
        assert!(broker.next_connected().password == FRESH.as_bytes());
        drop(up);
        broker.allow(account(), device.id, "access");
        let before = api.address.calls();
        assert!(connect().is_err());
        assert_eq!(api.address.calls(), before + 1);
        for _ in 0..2 {
            assert!(broker.next_connected().password == FRESH.as_bytes());
        }
        assert!(broker.connected.try_recv().is_err());
    }

    #[test]
    fn relay_address_at_desktop_renewal() {
        renewal_address(Desktop::default());
    }

    #[test]
    fn relay_address_at_phone_renewal() {
        renewal_address(chord_link::relay_client::NoHost);
    }

    fn renewal_address<H: chord_link::relay_client::Hosts>(host: H) {
        crate::scratch::isolate();
        let scratch = Scratch::new("relay-renewal");
        let device = machine(0xd1, &ask(1));
        let first = Broker::start(false);
        let next = Broker::start(false);
        for broker in [&first, &next] {
            broker.allow(account(), device.id, "token");
        }
        let reading = Arc::new(fake(
            &device,
            "token",
            first.port,
            RelayState::On,
            listed(&[&device]),
        ));
        let client = chord_link::relay_client::RelayClient::start(
            reading.clone(),
            host,
            vec![Carrier::PlainTcp],
            map_path(scratch.path()),
            removals_path(scratch.path()),
            Arc::new(chord_link::relay_client::NoRecords),
            Arc::new(|| {}),
        );
        first.next_published();
        reading.address.set(Some(next.port));
        client.tell(Event::RenewForTest);
        assert_eq!(next.next_connected().client_id, device.id.to_string());
        next.next_published();
        until("old broker released", || !first.connected_now(device.id));
        reading.address.set(None);
        client.tell(Event::RenewForTest);
        assert_eq!(next.next_connected().client_id, device.id.to_string());
        assert_eq!(reading.address.calls(), 3);
        assert!(client.quit(PATIENCE));
    }

    /// A host hosting a daemon over the broker, and the desktop's client.
    struct World {
        host_account: Arc<FakeAccount>,
        reading: Arc<FakeAccount>,
        _broker: Broker,
        _scratch: Scratch,
        host: Machine,
        desktop: Machine,
        devices: DeviceList,
        port: u16,
        client: RelayClient,
        handle: Option<Handle>,
        changes: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Drop for World {
        fn drop(&mut self) {
            self.client.stop();
            if let Some(handle) = self.handle.take() {
                handle.stop();
            }
        }
    }

    fn world(state: RelayState) -> World {
        world_with(state, |_, _| Vec::new())
    }

    /// A world whose desktop reads the removals `removals` makes of the
    /// host and the desktop.
    fn world_with(
        state: RelayState,
        removals: impl Fn(&Machine, &Machine) -> Vec<RemovalStatement>,
    ) -> World {
        let ask = ask(1);
        let host = machine(0x40, &ask);
        let desktop = machine(0xd1, &ask);
        let broker = Broker::start(false);
        broker.allow(account(), host.id, "host-token");
        broker.allow(account(), desktop.id, "desktop-token");
        let devices = listed(&[&host, &desktop]);

        crate::scratch::isolate();
        let scratch = Scratch::new("relay-client-world");
        let host_account = Arc::new(fake(
            &host,
            "host-token",
            broker.port,
            RelayState::On,
            devices.clone(),
        ));
        let handle = start_host_account(host_account.clone(), &scratch);

        let changes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reading = fake(
            &desktop,
            "desktop-token",
            broker.port,
            state,
            devices.clone(),
        );
        reading.removals = removals(&host, &desktop);
        let reading = Arc::new(reading);
        let client = RelayClient::start(
            reading.clone(),
            vec![Carrier::PlainTcp],
            map_path(scratch.path()),
            super::removals_path(scratch.path()),
            Arc::new({
                let changes = Arc::clone(&changes);
                move || {
                    changes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            }),
        );
        let port = broker.port;
        World {
            host_account,
            reading,
            _broker: broker,
            _scratch: scratch,
            host,
            desktop,
            devices,
            port,
            client,
            handle: Some(handle),
            changes,
        }
    }

    /// A daemon of its own, a new instance, hosting as `host` over the
    /// broker at `port`, once it is connected.
    fn start_host(host: &Machine, port: u16, devices: &DeviceList, scratch: &Scratch) -> Handle {
        start_host_account(
            Arc::new(fake(
                host,
                "host-token",
                port,
                RelayState::On,
                devices.clone(),
            )),
            scratch,
        )
    }

    fn start_host_account(account: Arc<FakeAccount>, scratch: &Scratch) -> Handle {
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        let served = Served::new(core, hub, Duration::from_secs(60), None);
        let status = account.status.clone();
        served.host_over_relay(MACHINE, Arc::clone(&status));
        let handle = Runner {
            account,
            served,
            status: Arc::clone(&status),
            removals: crate::relay_host::removals_path(scratch.path()),
            carriers: vec![Carrier::PlainTcp],
            restart: None,
            update: None,
        }
        .start();
        until("the host is connected", || {
            status.json()["state"] == "connected"
        });
        handle
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < PATIENCE, "waited for {what}");
            std::thread::yield_now();
            std::thread::park_timeout(Duration::from_millis(5));
        }
    }

    impl World {
        /// Waits for the client to have heard the host say it may be opened.
        fn heard_host(&self) {
            until("the host's here", || {
                self.client
                    .heard()
                    .get(&self.host.id)
                    .is_some_and(|h| h.openable && h.online)
            });
        }
    }

    #[test]
    fn a_nonhosting_machine_answers_presence_with_an_explicit_refusal() {
        crate::scratch::isolate();
        let scratch = Scratch::new("closed-presence");
        let key = ask(1);
        let first = machine(0x41, &key);
        let second = machine(0x42, &key);
        let broker = Broker::start(false);
        broker.allow(account(), first.id, "first");
        broker.allow(account(), second.id, "second");
        let list = listed(&[&first, &second]);
        let start = |of: &Machine, token: &str| {
            chord_link::relay_client::RelayClient::start(
                Arc::new(fake(of, token, broker.port, RelayState::On, list.clone())),
                chord_link::relay_client::NoHost,
                vec![Carrier::PlainTcp],
                scratch.path().join(format!("{token}-map")),
                scratch.path().join(format!("{token}-removals")),
                Arc::new(chord_link::relay_client::NoRecords),
                Arc::new(|| {}),
            )
        };
        let a = start(&first, "first");
        until("first connected", || a.standing() == Standing::Connected);
        let b = start(&second, "second");
        until("explicit refusal", || {
            b.heard()
                .get(&first.id)
                .is_some_and(|h| !h.openable && h.online)
        });
        let machines = [super::listed(0x41, "Mac", false)];
        assert_eq!(b.rows(&machines)[0].state, "closed");
        a.stop();
        b.stop();
    }

    #[test]
    fn a_paired_phone_recovers_when_the_host_reads_its_certificate() {
        paired_phone_recovers(true);
    }

    #[test]
    fn a_paired_phone_retries_for_a_host_that_only_answers_like_beta29() {
        paired_phone_recovers(false);
    }

    fn paired_phone_recovers(announce: bool) {
        crate::scratch::isolate();
        let scratch = Scratch::new("late-phone-certificate");
        let key = ask(1);
        let host = machine(0x40, &key);
        let phone = machine(0xd1, &key);
        let broker = Broker::start(false);
        broker.allow(account(), host.id, "host-token");
        broker.allow(account(), phone.id, "phone-token");
        let account_api = Arc::new(fake(
            &host,
            "host-token",
            broker.port,
            RelayState::On,
            listed(&[&host]),
        ));
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        let served = Served::new(core, hub, Duration::from_secs(60), None);
        let status = Arc::new(Status::default());
        served.host_over_relay(MACHINE, status.clone());
        let handle = Runner {
            account: account_api.clone(),
            served,
            status: status.clone(),
            removals: scratch.path().join("host-removals.json"),
            carriers: vec![Carrier::PlainTcp],
            restart: None,
            update: None,
        }
        .start();
        until("host connected", || status.json()["state"] == "connected");
        broker.next_published();
        let complete = listed(&[&host, &phone]);
        let phone = chord_link::relay_client::RelayClient::start(
            Arc::new(fake(
                &phone,
                "phone-token",
                broker.port,
                RelayState::On,
                listed(&[&host, &phone]),
            )),
            chord_link::relay_client::NoHost,
            vec![Carrier::PlainTcp],
            scratch.path().join("phone-map.json"),
            scratch.path().join("phone-removals.json"),
            Arc::new(chord_link::relay_client::NoRecords),
            Arc::new(|| {}),
        );
        until("phone connected", || {
            phone.standing() == Standing::Connected
        });
        until(
            "the Mac ignored the phone before reading its certificate",
            || handle.unknown_here() > 0,
        );
        let machines = [super::listed(0x40, "Mac", false)];
        assert_eq!(phone.rows(&machines)[0].state, "looking");
        assert!(!phone.rows(&machines)[0].choosable);
        // The host reads the paired phone’s certificate.
        *account_api.devices.lock().unwrap() = complete;
        handle.read_peers(announce);
        until("the phone hears the Mac", || {
            phone.rows(&machines)[0].state == "online"
        });
        handle.read_peers(announce);
        assert_eq!(phone.rows(&machines)[0].state, "online");
        phone.stop();
        handle.stop();
    }

    #[test]
    fn the_desktop_hears_the_host_and_learns_which_machine_it_is() {
        let world = world(RelayState::On);
        until("the client is connected", || {
            world.client.standing() == Standing::Connected
        });
        world.heard_host();
        // Connecting and hearing the host were each told.
        assert!(world.changes.load(std::sync::atomic::Ordering::SeqCst) >= 2);

        assert_eq!(world.client.identify(world.host.id).unwrap(), MACHINE);
        assert_eq!(world.client.machines().device(MACHINE), Some(world.host.id));
        assert_eq!(world.client.device_of(MACHINE).unwrap(), world.host.id);
    }

    #[test]
    fn a_host_that_said_it_went_to_sleep_is_asleep_until_it_is_here_again() {
        let world = world(RelayState::On);
        world.heard_host();
        assert_eq!(world.client.take_back(), vec![world.host.id], "first heard");
        assert!(!world.client.slept(&world.desktop.id), "never heard");

        assert!(world.client.slept(&world.host.id));
        let heard = world.client.heard()[&world.host.id].clone();
        assert!(!heard.online);
        let since = heard.asleep.expect("asleep");
        assert!(!world.client.slept(&world.host.id), "already asleep");
        assert_eq!(world.client.heard()[&world.host.id].asleep, Some(since));

        assert!(world.client.take_back().is_empty(), "nothing is back yet");

        // Asking who is there hears the host again: it is awake, and back.
        world.client.look();
        until("the host's here after its sleep", || {
            world
                .client
                .heard()
                .get(&world.host.id)
                .is_some_and(|h| h.online && h.asleep.is_none())
        });
        assert_eq!(world.client.take_back(), vec![world.host.id]);
    }

    #[test]
    fn a_machine_the_map_does_not_hold_is_found_among_the_machines_online() {
        let world = world(RelayState::On);
        world.heard_host();
        assert_eq!(world.client.machines().device(MACHINE), None);

        assert_eq!(world.client.device_of(MACHINE).unwrap(), world.host.id);
        assert!(world.client.device_of("no-such-machine").is_err());
    }

    #[test]
    fn a_connection_over_a_session_speaks_to_the_hosts_daemon_as_over_ssh() {
        let world = world(RelayState::On);
        world.heard_host();

        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let connection = Connection::unopened(Box::new({
            let events = Arc::clone(&events);
            move |event, _| events.lock().unwrap().push(event.to_string())
        }));
        connection.reopen_carried(world.client.open(world.host.id).unwrap());
        let answer = connection
            .hello(
                json!({ "client": "desktop", "label": "desk", "protocol": [RANGE.oldest, RANGE.newest], "daemon": true }),
                PATIENCE,
            )
            .unwrap();
        assert_eq!(answer["machine"], MACHINE);
        assert_eq!(answer["account"], json!(account()));
        assert!(answer["instance"].is_string());

        let ping: Value = connection.call("ping", Value::Null).unwrap();
        assert_eq!(ping["version"], env!("CARGO_PKG_VERSION"));

        // The desktop lets go: the daemon's client leaves, and the
        // connection hears its stream end.
        connection.close();
        until("the connection to end", || !connection.is_alive());
    }

    #[test]
    fn a_session_the_host_ends_ends_the_connection_with_why() {
        let mut world = world(RelayState::On);
        world.heard_host();
        let events: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let connection = Connection::unopened(Box::new({
            let events = Arc::clone(&events);
            move |event, payload| events.lock().unwrap().push((event.to_string(), payload))
        }));
        connection.reopen_carried(world.client.open(world.host.id).unwrap());
        connection
            .hello(
                json!({ "protocol": [RANGE.oldest, RANGE.newest] }),
                PATIENCE,
            )
            .unwrap();

        world.handle.take().unwrap().stop();

        until("the connection to close", || {
            events
                .lock()
                .unwrap()
                .iter()
                .any(|(event, _)| event == crate::client::CLOSED)
        });
        let events = events.lock().unwrap();
        let (_, why) = events
            .iter()
            .find(|(event, _)| event == crate::client::CLOSED)
            .unwrap();
        assert!(
            why.as_str().unwrap().contains("the machine's Chord quit"),
            "{why}"
        );
    }

    #[test]
    fn a_host_started_again_without_closing_its_sessions_is_opened_again_as_the_new_instance() {
        let mut world = world(RelayState::On);
        world.heard_host();
        let events: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let connection = Connection::unopened(Box::new({
            let events = Arc::clone(&events);
            move |event, payload| events.lock().unwrap().push((event.to_string(), payload))
        }));
        let hello = json!({ "protocol": [RANGE.oldest, RANGE.newest] });
        connection.reopen_carried(world.client.open(world.host.id).unwrap());
        connection.hello(hello.clone(), PATIENCE).unwrap();
        let before = connection.instance().expect("an instance");

        // The daemon is killed, as its service does on a restart, and
        // another starts in its place: no session is closed, and the new
        // one drops the frames of a session it never held.
        world.handle.take().unwrap().die();
        world.handle = Some(start_host(
            &world.host,
            world.port,
            &world.devices,
            &world._scratch,
        ));

        let why = closed_why(&events);
        assert!(why.contains("no longer holds the session"), "{why}");

        // Opened again, it is the new instance, so what ran there ended.
        connection.reopen_carried(world.client.open(world.host.id).unwrap());
        let answer = connection.hello(hello, PATIENCE).unwrap();
        assert_ne!(answer["resumed"], true);
        let after = connection.instance().expect("an instance");
        assert_ne!(after, before);
        connection.close();
    }

    #[test]
    fn a_host_whose_connection_drops_and_comes_back_keeps_its_sessions() {
        let world = world(RelayState::On);
        world.heard_host();
        let connection = Connection::unopened(Box::new(|_, _| {}));
        connection.reopen_carried(world.client.open(world.host.id).unwrap());
        connection
            .hello(
                json!({ "protocol": [RANGE.oldest, RANGE.newest] }),
                PATIENCE,
            )
            .unwrap();
        let _ = world.client.take_back();

        // The broker drops the host's connection and the host connects
        // again, as after a network cut: the same daemon, a new connection.
        world._broker.refuse(world.host.id);
        until("the host to be back", || {
            world.client.take_back().contains(&world.host.id)
        });

        // The host answers the probe its new connection prompted, so the
        // session outlives the time it had to.
        let back = Instant::now();
        while back.elapsed() <= 2 * PROBE_WAIT {
            assert!(connection.is_alive(), "the session ended");
            std::thread::park_timeout(Duration::from_millis(50));
        }
        let ping: Value = connection.call("ping", Value::Null).unwrap();
        assert_eq!(ping["version"], env!("CARGO_PKG_VERSION"));
        connection.close();
    }

    #[test]
    fn with_the_relay_off_for_the_account_nothing_is_opened_and_it_says_why() {
        let world = world(RelayState::Off);
        until("the client to read the relay's state", || {
            matches!(world.client.standing(), Standing::Off(..))
        });
        assert_eq!(world.client.standing().json()["state"], "off");
        let error = match world.client.open(world.host.id) {
            Ok(_) => panic!("opened with the relay off"),
            Err(error) => error,
        };
        assert!(error.contains("not on for this account"), "{error}");
        assert!(world.client.heard().is_empty());
    }

    #[test]
    fn a_device_the_account_does_not_list_is_not_opened() {
        let world = world(RelayState::On);
        world.heard_host();
        let error = match world.client.open(id(0x77)) {
            Ok(_) => panic!("opened a device the account does not list"),
            Err(error) => error,
        };
        assert!(error.contains("does not let this one open it"), "{error}");
    }

    #[test]
    fn a_device_whose_signed_removal_the_client_holds_is_not_opened_though_listed() {
        let mut world = world_with(RelayState::On, |host, desktop| {
            vec![removal(desktop, &host.id)]
        });
        until("the client is connected", || {
            world.client.standing() == Standing::Connected
        });
        let error = match world.client.open(world.host.id) {
            Ok(_) => panic!("opened a device the account's log removes"),
            Err(error) => error,
        };
        assert!(error.contains("no longer in your account"), "{error}");
        assert!(!world.client.heard().contains_key(&world.host.id));

        // A client started again against a server that now leaves the
        // removal out still holds it.
        world.client.stop();
        let forgetting = fake(
            &world.desktop,
            "desktop-token",
            world.port,
            RelayState::On,
            world.devices.clone(),
        );
        world.client = RelayClient::start(
            Arc::new(forgetting),
            vec![Carrier::PlainTcp],
            map_path(world._scratch.path()),
            super::removals_path(world._scratch.path()),
            Arc::new(|| {}),
        );
        until("the client is connected again", || {
            world.client.standing() == Standing::Connected
        });
        let error = match world.client.open(world.host.id) {
            Ok(_) => panic!("opened a device whose removal the client kept"),
            Err(error) => error,
        };
        assert!(error.contains("no longer in your account"), "{error}");
    }

    #[test]
    fn the_head_of_a_host_only_a_forged_removal_names_is_waited_for() {
        use crate::account_crypto::removals::RemovalLog;
        use crate::relay_host::{load_removals, save_removals, KeptRemovals};

        let mut world = world_with(RelayState::On, |host, _| {
            vec![removal(&machine(0x02, &ask(9)), &host.id)]
        });
        until("the client is connected", || {
            world.client.standing() == Standing::Connected
        });
        // The host holds a removal the server leaves out, and says so when
        // it connects again.
        if let Some(handle) = world.handle.take() {
            handle.stop();
        }
        let aspk = ask(1).public();
        let mut log = RemovalLog::default();
        let statement = removal(&world.host, &id(0x77));
        log.take(&account(), std::slice::from_ref(&aspk), &[statement]);
        let head = log.head();
        let kept = KeptRemovals {
            log,
            device: world.host.id,
            aspks: vec![aspk],
            wanted: Default::default(),
        };
        let scratch = &world._scratch;
        let path = crate::relay_host::removals_path(scratch.path());
        save_removals(&path, &account(), &kept).unwrap();
        let handle = start_host(&world.host, world.port, &world.devices, scratch);

        let path = super::removals_path(scratch.path());
        until("the client waits for the host's head", || {
            load_removals(&path, &account())
                .is_some_and(|kept| kept.wanted.get(&world.host.id) == Some(&head))
        });
        assert!(!world.client.heard().contains_key(&world.host.id));
        world.handle = Some(handle);
    }

    #[test]
    fn waking_connects_again_at_once_and_the_session_goes_on() {
        let world = world(RelayState::On);
        world.heard_host();
        let connection = Connection::unopened(Box::new(|_, _| {}));
        connection.reopen_carried(world.client.open(world.host.id).unwrap());
        connection
            .hello(
                json!({ "protocol": [RANGE.oldest, RANGE.newest] }),
                PATIENCE,
            )
            .unwrap();
        let desktop = world.desktop.id.to_string();
        // What connected before the wake.
        while world._broker.connected.try_recv().is_ok() {}

        world.client.woke();

        while world._broker.next_connected().client_id != desktop {}
        let ping: Value = connection.call("ping", Value::Null).unwrap();
        assert_eq!(ping["version"], env!("CARGO_PKG_VERSION"));
        connection.close();
    }

    #[test]
    fn relay_address_after_wake_or_network_change_is_checked_beside_session_traffic() {
        for event in [Event::Woke, Event::Network] {
            let (world, connection) = opened_world();
            let next = Broker::start(false);
            next.allow(account(), world.desktop.id, "desktop-token");
            world.reading.address.set(Some(next.port));
            let hold = world.reading.relay_gate.hold();
            world.client.tell(event);
            until("background address check", || {
                world.reading.relay_gate.entered()
            });
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();
            drop(hold);
            next.next_published();
            until("old session closed", || !connection.is_alive());
            assert_eq!(world.reading.address.calls(), 2);
        }
    }

    #[test]
    fn relay_address_look_and_network_change_retry_a_failed_lookup() {
        for event in [Event::Look, Event::Network] {
            let world = world(RelayState::On);
            world.heard_host();
            let next = Broker::start(false);
            next.allow(account(), world.desktop.id, "desktop-token");
            while world._broker.connected.try_recv().is_ok() {}
            world.reading.address.set(None);
            world.client.tell(Event::RenewForTest);
            assert_eq!(
                world._broker.next_connected().client_id,
                world.desktop.id.to_string()
            );
            world.reading.address.set(Some(next.port));
            world.client.tell(event);
            next.next_published();
            assert_eq!(world.reading.address.calls(), 3);
        }
    }

    #[test]
    fn relay_address_retry_while_disconnected_after_an_outage() {
        for event in [Event::Look, Event::Network] {
            let world = world(RelayState::On);
            world.heard_host();
            let next = Broker::start(false);
            next.allow(account(), world.desktop.id, "desktop-token");
            world.reading.address.set(None);
            world._broker.crash();
            until("saved broker failed", || {
                matches!(world.client.standing(), Standing::Waiting(_))
            });
            world.reading.address.set(Some(next.port));
            world.client.tell(event);
            next.next_published();
            assert_eq!(
                next.next_connected().client_id,
                world.desktop.id.to_string()
            );
        }
    }

    #[test]
    fn relay_address_wake_observes_a_blocked_account() {
        let world = world(RelayState::On);
        world.heard_host();
        *world.reading.state.lock().unwrap() = RelayState::Blocked;
        world.client.woke();
        until("blocked after waking", || {
            matches!(
                world.client.standing(),
                Standing::Off(RelayState::Blocked, _)
            )
        });
    }

    #[test]
    fn relay_address_a_stalled_old_broker_does_not_hold_up_the_move() {
        let (world, _connection) = opened_world();
        let next = Broker::start(false);
        next.allow(account(), world.host.id, "host-token");
        let pause = world._broker.pause_upload(world.host.id);
        pause.wait();
        world.host_account.address.set(Some(next.port));
        world.handle.as_ref().unwrap().renew();
        next.next_published();
        drop(pause);
    }

    #[test]
    fn relay_address_host_moves_first_and_the_client_can_reopen() {
        let (world, connection) = opened_world();
        let next = Broker::start(false);
        next.allow(account(), world.host.id, "host-token");
        next.allow(account(), world.desktop.id, "desktop-token");
        world._broker.hold(world.host.id);
        let pending = std::thread::spawn({
            let connection = connection.clone();
            move || connection.call_within("ping", Value::Null, PATIENCE)
        });
        until("request in flight", || {
            !world._broker.held(world.host.id).is_empty()
        });
        world.host_account.address.set(Some(next.port));
        world.handle.as_ref().unwrap().renew();
        next.next_published();
        until("close from the old broker", || !connection.is_alive());
        assert!(pending.join().unwrap().is_err());
        assert!(connection
            .call_within("ping", Value::Null, PATIENCE)
            .is_err());
        until("host offline", || {
            !world.client.heard()[&world.host.id].online
        });
        world.reading.address.set(Some(next.port));
        world.client.tell(Event::RenewForTest);
        world.heard_host();
        world.client.open(world.host.id).unwrap();
    }

    #[test]
    fn relay_address_hosting_desktop_closes_over_the_departing_broker() {
        let world = desktops();
        world.host();
        let (connection, _events) = world.open();
        let next = Broker::start(false);
        next.allow(account(), world.here.id, "here-token");
        world.hosting_account.address.set(Some(next.port));
        world.hosting.tell(Event::RenewForTest);
        next.next_published();
        until("hosted session closed", || !connection.is_alive());
        assert!(world.hosting.attached().is_empty());
    }

    #[test]
    fn relay_address_move_ends_the_old_session_and_rediscovers_the_host() {
        let (mut world, connection) = opened_world();
        let next = Broker::start(false);
        next.allow(account(), world.desktop.id, "desktop-token");
        next.allow(account(), world.host.id, "host-token");
        world.reading.address.set(Some(next.port));
        let hold = world.reading.relay_gate.hold();
        world.client.tell(Event::RenewForTest);
        until("renewal lookup started", || {
            world.reading.relay_gate.entered()
        });
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
        drop(hold);
        next.next_published();
        until("old session closed", || !connection.is_alive());
        assert!(!world.client.heard()[&world.host.id].online);
        assert!(connection
            .call_within("ping", Value::Null, PATIENCE)
            .is_err());
        world.handle.take().unwrap().stop();
        world.handle = Some(start_host(
            &world.host,
            next.port,
            &world.devices,
            &world._scratch,
        ));
        world.heard_host();
        let reopened = world.client.open(world.host.id).unwrap();
        drop(reopened);
    }

    #[test]
    fn relay_address_renewal_honors_disabled_states() {
        for state in [
            RelayState::Off,
            RelayState::Blocked,
            RelayState::UpgradeRequired,
        ] {
            let world = world(RelayState::On);
            world.heard_host();
            *world.reading.state.lock().unwrap() = state;
            world.client.tell(Event::RenewForTest);
            until(
                "relay disabled",
                || matches!(world.client.standing(), Standing::Off(s, _) if s == state),
            );
            until("client disconnected", || {
                !world._broker.connected_now(world.desktop.id)
            });
        }
    }

    /// The world, with a session opened from the desktop to the host and
    /// its hello answered.
    fn opened_world() -> (World, Arc<Connection>) {
        let world = world(RelayState::On);
        world.heard_host();
        let connection = Connection::unopened(Box::new(|_, _| {}));
        connection.reopen_carried(world.client.open(world.host.id).unwrap());
        connection
            .hello(
                json!({ "protocol": [RANGE.oldest, RANGE.newest] }),
                PATIENCE,
            )
            .unwrap();
        (world, connection)
    }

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

    #[test]
    fn a_saved_removal_detaches_before_the_server_replies() {
        let world = desktops();
        world.host();
        let (_connection, events) = world.open();
        save_removal(&world, &world.opening_account, &world.there, world.here.id);
        let (reply, wait) = std::sync::mpsc::channel();
        world.opening.tell(Event::SessionsForTest(reply));
        assert!(wait.recv_timeout(PATIENCE).unwrap().is_empty());
        assert!(closed_why(&events).contains("removed from your account"));
        // The server still lists the removed device.
        world.opening.look();
        assert_eq!(
            world.opening.open(world.here.id).err().as_deref(),
            Some("the machine is no longer in your account")
        );
    }

    fn queue_client_output(client: &RelayClient) -> (Id, usize) {
        let (reply, wait) = std::sync::mpsc::channel();
        client.tell(Event::SessionsForTest(reply));
        let sessions = wait.recv_timeout(PATIENCE).unwrap();
        assert_eq!(sessions.len(), 1);
        client.pace_for_test(0);
        let before = client.published().len();
        let line = json!({"id":7,"method":"ping","params":{"blob":noise(8192)}}).to_string();
        client.tell(Event::Line(sessions[0], line));
        client.pace_for_test(0);
        (sessions[0], before)
    }

    fn assert_no_payload(client: &RelayClient, before: usize) {
        assert!(client.published()[before..]
            .iter()
            .all(|(_, bytes)| *bytes < 4096));
    }

    fn wait_for_client_close(world: &Desktops, session: Id) {
        // The discarded frame leaves a gap before the close. Observe the
        // handoff independently of how the receiver reports that gap.
        until("the broker routes the client's sealed close", || {
            world._broker.routed_close(world.here.id, session)
        });
    }

    #[test]
    fn a_withheld_read_sends_the_waiting_client_close_without_the_payload() {
        use crate::account_crypto::removals::statement_hash;
        let world = desktops();
        world.host();
        let (_connection, _) = world.open();
        let (session, before) = queue_client_output(&world.opening);
        world.opening.tell(Event::Gone(session));
        world.opening.pace_for_test(0);
        let missing = removal(&world.here, &id(77));
        world.opening_account.devices.lock().unwrap().removals =
            missing.head(statement_hash(&account(), &missing));
        world.opening.look();
        world.opening.pace_for_test(80);
        wait_for_client_close(&world, session);
        assert_no_payload(&world.opening, before);
    }

    #[test]
    fn a_received_access_close_discards_client_output_for_the_session() {
        for removed in [true, false] {
            let world = desktops();
            world.host();
            let (_connection, events) = world.open();
            let (_, before) = queue_client_output(&world.opening);
            if removed {
                save_removal(&world, &world.hosting_account, &world.here, world.there.id);
            } else {
                world.hosting.host(None);
            }
            assert!(closed_why(&events).contains("no longer lets"));
            world.opening.pace_for_test(80);
            world.opening.pace_for_test(80);
            assert_no_payload(&world.opening, before);
        }
    }

    #[test]
    fn a_forced_stop_sends_only_the_close_past_a_full_queue() {
        let world = desktops();
        world.host();
        let (_connection, _) = world.open();
        let (session, before) = queue_client_output(&world.opening);
        world.opening.stop();
        wait_for_client_close(&world, session);
        assert_no_payload(&world.opening, before);
    }

    #[test]
    fn removal_discards_client_output_waiting_for_a_send_slot() {
        let (world, connection) = opened_world();
        let (_, before) = queue_client_output(&world.client);
        *world.reading.devices.lock().unwrap() = listed(&[&world.desktop]);
        world.client.look();
        until("the removed host is detached", || !connection.is_alive());
        world.client.pace_for_test(80);
        // The second event runs after the first one's flush.
        world.client.pace_for_test(80);
        assert_no_payload(&world.client, before);
    }

    #[test]
    fn another_network_connects_again_at_once_and_the_session_goes_on() {
        let (world, connection) = opened_world();
        let desktop = world.desktop.id.to_string();
        while world._broker.connected.try_recv().is_ok() {}

        world.client.network_changed();

        while world._broker.next_connected().client_id != desktop {}
        connection.call("ping", Value::Null).unwrap();
        assert!(connection.is_alive());
    }

    #[test]
    fn a_check_leaves_a_live_connection_and_its_session_as_they_are() {
        let (world, connection) = opened_world();
        while world._broker.connected.try_recv().is_ok() {}

        world.client.check();
        // Past the three seconds the broker has to answer in.
        std::thread::sleep(Duration::from_millis(3_500));

        assert!(
            world._broker.connected.try_recv().is_err(),
            "nothing connects again"
        );
        connection.call("ping", Value::Null).unwrap();
        assert!(connection.is_alive());
    }

    #[test]
    fn a_foreground_check_behind_a_slow_image_upload_keeps_the_session() {
        use base64::Engine;
        let (world, connection) = opened_world();
        while world._broker.connected.try_recv().is_ok() {}
        world.client.pace_for_test(5);
        let pause = world._broker.pause_upload(world.desktop.id);
        pause.wait();
        let before = world.client.published().len();
        // The paced upload keeps frames waiting before they reach MQTT.
        let image =
            base64::engine::general_purpose::STANDARD.encode(incompressible(1_000_000, 906));
        let sending = std::thread::spawn({
            let connection = Arc::clone(&connection);
            move || connection.call("ping", json!({"image": image}))
        });
        until("image frames are queued", || {
            world.client.published().len() > before
        });
        let journal = world._scratch.path().join("remote/relay-events.log");
        world.client.check();
        until("the foreground check is queued", || {
            std::fs::read_to_string(&journal).is_ok_and(|text| text.contains("check-queued"))
        });
        // The modeled uplink holds its bytes longer than a broker-response window.
        // A reconnect here is the failure, rather than a timing assumption
        // about when another thread has completed its work.
        assert!(matches!(
            world._broker.connected.recv_timeout(Duration::from_secs(4)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        assert!(!std::fs::read_to_string(&journal)
            .unwrap()
            .contains("check-sent"));
        drop(pause);
        assert!(sending.join().unwrap().is_ok());
        assert!(connection.is_alive());
    }

    fn large_list() -> Desktops {
        let world = desktops();
        let token = |n| {
            incompressible(16, 2 * n + 1)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        world.served.core.sessions_held_here((0..1166).map(|i| {
            serde_json::from_value(json!({
                "token":token(i), "project":"/work/project", "title":format!("Follow up change {} in the session list", token(i+3000)),
                "starter":(i>1000).then(||token(1000)), "conversation":token(i+2000),
                "started":1798000000000u64+i*12345,"lastTurn":1798000000000u64+i*12345+987,
                "harness":"codex","cwd":format!("/work/project/.worktrees/{}",token(i)),
                "mode":"default","model":"test","run":(i==1000).then_some("running"),"unread":i==1000
            })).unwrap()
        }).collect());
        world
    }

    #[test]
    fn large_phone_list_over_the_broker() {
        let mut baseline = 0;
        for compact in [false, true] {
            let world = large_list();
            let start = Instant::now();
            world.host();
            let connection = Connection::unopened(Box::new(|_, _| {}));
            connection.reopen_carried(world.opening.open(world.here.id).unwrap());
            connection
            .hello(
                json!({"phoneList":compact,"label":"Phone","protocol":[RANGE.oldest,RANGE.newest]}),
                PATIENCE,
            )
            .unwrap();
            let before = world.hosting.published().len();
            let answer = connection
                .call("sessions_held", json!({"phoneList":compact}))
                .unwrap();
            let sent = world.hosting.published();
            let bytes = |from: usize| sent[from..].iter().map(|(_, size)| size).sum::<usize>();
            eprintln!(
                "list: {:?}, {} json, {} frames, {} bytes, {} total host",
                start.elapsed(),
                answer.to_string().len(),
                sent.len() - before,
                bytes(before),
                bytes(0)
            );
            assert_eq!(answer["rows"].as_array().unwrap().len(), 1166);
            assert_eq!(
                answer["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|r| r["starter"].is_string())
                    .count(),
                165
            );
            if compact {
                assert!(answer.to_string().len() * 3 < baseline * 2);
                assert!(bytes(before) < 409_600);
            } else {
                baseline = answer.to_string().len();
            }
        }
    }

    #[test]
    fn large_phone_list_repairs_a_lost_frame_and_survives_a_network_switch() {
        for lost in [true, false] {
            let world = large_list();
            world.host();
            let connection = Connection::unopened(Box::new(|_, _| {}));
            connection.reopen_carried(world.opening.open(world.here.id).unwrap());
            let greeting = connection
                .hello(
                    json!({"label":"Phone","protocol":[RANGE.oldest,RANGE.newest],
                "phoneList":true,"can":["frameRepair"]}),
                    PATIENCE,
                )
                .unwrap();
            assert!(greeting.get("sessions").is_none());
            if lost {
                world._broker.fault_frame(world.there.id, 4, false);
            } else {
                // A suspended receiver leaves its frames at the broker.
                world._broker.keep(world.there.id);
            }
            let start = Instant::now();
            let reading = std::thread::spawn({
                let connection = Arc::clone(&connection);
                move || connection.call_within("sessions_held", json!({"phoneList":true}), PATIENCE)
            });
            if !lost {
                until("part of the list waits at the broker", || {
                    world._broker.held(world.there.id).len() >= 2
                });
                world.opening.network_changed();
                until("the new phone network is subscribed", || {
                    world._broker.kept_and_replaced(world.there.id)
                });
                world._broker.release(world.there.id);
                world.opening.check();
            }
            let answer = reading.join().unwrap().unwrap();
            assert_eq!(answer["rows"].as_array().unwrap().len(), 1166);
            eprintln!("list lost={lost} took {:?}", start.elapsed());
            connection.call("ping", Value::Null).unwrap();
        }
    }

    #[test]
    fn a_slow_four_mb_answer_survives_check_probe_renewal_and_a_waiting_call() {
        let world = desktops();
        world.host();
        let (connection, _) = world.open();
        world.hosting.pace_for_test(1);
        let before = world.hosting.published().len();
        let reading = std::thread::spawn({
            let connection = Arc::clone(&connection);
            move || {
                connection.call_within("relay_test_history", Value::Null, Duration::from_secs(120))
            }
        });
        until("the history is being sent", || {
            world.hosting.published().len() >= before + 2
        });
        world.opening.check();
        world.hosting.reannounce();
        let journal = world._scratch.path().join("there/remote/relay-events.log");
        until("the history session is probed", || {
            std::fs::read_to_string(&journal).is_ok_and(|log| log.contains("probe-queued"))
        });
        world.hosting.woke();
        let pong = connection.call_within("ping", Value::Null, Duration::from_secs(120));
        let history = reading.join().unwrap().unwrap();
        assert_eq!(history["items"].as_array().unwrap().len(), 2975);
        assert!(history.to_string().len() > 4_000_000);
        assert!(pong.is_ok(), "a call queued behind history: {pong:?}");
        // The probe is a ping of its own, and its reply can come after the call's.
        until("the probe is answered", || {
            std::fs::read_to_string(&journal).is_ok_and(|log| log.contains("probe-answered"))
        });
        assert!(connection.is_alive());
        let log = std::fs::read_to_string(journal).unwrap();
        assert!(log.contains("check-queued") && log.contains("check-answered"));
    }

    /// `bytes` that do not compress, the same for a seed.
    fn incompressible(bytes: usize, seed: u64) -> Vec<u8> {
        let mut state = seed | 1;
        (0..bytes)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 24) as u8
            })
            .collect()
    }

    /// Carries a pack of `bytes` on the host through the relay, as taking
    /// carries one, and checks it came across whole.
    fn carry_through_the_relay(bytes: usize) {
        use base64::Engine;
        let (_world, connection) = opened_world();
        let pack = incompressible(bytes, bytes as u64);
        let mut id: Option<String> = None;
        for chunk in pack.chunks(1 << 20) {
            let data = base64::engine::general_purpose::STANDARD.encode(chunk);
            id = Some(crate::take_work::write_piece(id.as_deref(), &data).unwrap());
        }
        let id = id.unwrap();
        let mut carried = Vec::new();
        let read = |method: &str, params: Value| connection.call_within(method, params, PATIENCE);
        let outcome = crate::take_work::carry(
            &id,
            bytes as u64,
            &read,
            &|_| false,
            &|| false,
            &mut |piece| {
                let piece = base64::engine::general_purpose::STANDARD
                    .decode(piece)
                    .unwrap();
                carried.extend_from_slice(&piece);
                Ok(())
            },
        );
        let _ = crate::take_work::drop_pack(&id);
        outcome.unwrap();
        assert!(carried == pack, "the pack came across changed");
        assert!(connection.is_alive());
    }

    #[test]
    fn a_pack_of_a_few_hundred_kilobytes_comes_across_the_relay() {
        carry_through_the_relay(330 * 1024);
    }

    #[test]
    fn a_pack_of_a_few_megabytes_comes_across_the_relay() {
        carry_through_the_relay(5 * 1024 * 1024);
    }

    #[test]
    fn an_answer_heard_on_the_connection_a_renewal_replaced_is_taken() {
        let (world, connection) = opened_world();
        let to_desktop = crate::account_crypto::wire::Topic::Device {
            account: account(),
            to: world.desktop.id,
            from: world.host.id,
        }
        .to_string();
        world._broker.hold(world.desktop.id);
        let calling = std::thread::spawn({
            let connection = Arc::clone(&connection);
            move || connection.call_within("ping", Value::Null, PATIENCE)
        });
        until("the answer to wait on the old connection", || {
            world._broker.held(world.desktop.id).contains(&to_desktop)
        });

        // The renewal's connection takes the client id over, and the answer
        // reaches the old one only then.
        world.client.woke();

        let answer = calling.join().unwrap();
        assert!(answer.is_ok(), "{answer:?}");
        assert!(connection.is_alive());
    }

    #[test]
    fn a_gone_left_by_a_connection_the_host_replaced_leaves_it_online() {
        use crate::account_crypto::wire::{FrameHeader, Topic};
        use crate::relay::mqtt::gone_frame;

        let (world, connection) = opened_world();
        let will = world._broker.will(world.host.id);
        let (header, _) = FrameHeader::parse(&will).unwrap();
        let from_host = Topic::All {
            account: account(),
            from: world.host.id,
        }
        .to_string();
        let online = || {
            world
                .client
                .heard()
                .get(&world.host.id)
                .is_some_and(|h| h.online)
        };

        // Heard late, after the host's here on the connection it is on.
        world
            ._broker
            .deliver(account(), &from_host, gone_frame(header.counter - 1));
        // The answer comes after it on the same connection.
        let ping: Value = connection.call("ping", Value::Null).unwrap();
        assert_eq!(ping["version"], env!("CARGO_PKG_VERSION"));
        assert!(online(), "a stale gone listed the host offline");

        world
            ._broker
            .deliver(account(), &from_host, gone_frame(header.counter));
        until("the host's own gone to list it offline", || !online());
        connection.close();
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

    const HERE_MACHINE: &str = "machine-of-the-desktop";

    fn desktops() -> Desktops {
        desktops_beside(None)
    }

    /// The desktops, and the account listing `host` too, which may connect
    /// to the broker as [`start_host`] connects one.
    fn desktops_beside(host: Option<&Machine>) -> Desktops {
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
        let devices = listed(&machines);
        let scratch = Scratch::new("relay-desktops");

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
    fn removal_on_reconnect_delivers_the_close_reason() {
        let world = desktops();
        world.host();
        let (_connection, events) = world.open();
        *world.hosting_account.devices.lock().unwrap() = listed(&[&world.here]);
        world._broker.drop_socket(world.here.id);
        let why = closed_why(&events);
        assert!(why.contains("no longer lets"), "{why}");
    }

    #[test]
    fn repeated_host_reads_keep_the_waiting_close() {
        let world = desktops();
        world.host();
        let (_connection, events) = world.open();
        world.hosting.pace_for_test(0);
        *world.hosting_account.devices.lock().unwrap() = listed(&[&world.here]);
        world.hosting.look();
        until("host detached", || world.served.hub.attached() == 0);
        world.hosting.look();
        world.hosting.pace_for_test(80);
        let why = closed_why(&events);
        assert!(why.contains("no longer lets"), "{why}");
    }

    #[test]
    fn repeated_client_reads_keep_the_waiting_close() {
        let world = desktops();
        world.host();
        let (connection, _) = world.open();
        world.opening.pace_for_test(0);
        *world.opening_account.devices.lock().unwrap() = listed(&[&world.there]);
        world.opening.look();
        until("client detached", || !connection.is_alive());
        world.opening.look();
        world.opening.pace_for_test(80);
        let journal = world._scratch.path().join("here/remote/relay-events.log");
        until("host heard the removal close", || {
            std::fs::read_to_string(&journal)
                .is_ok_and(|log| log.contains("session-ended authorization-changed"))
        });
    }

    fn closed_why(events: &Mutex<Vec<(String, Value)>>) -> String {
        until("the connection to close", || {
            events
                .lock()
                .unwrap()
                .iter()
                .any(|(event, _)| event == crate::client::CLOSED)
        });
        let events = events.lock().unwrap();
        let (_, why) = events
            .iter()
            .find(|(event, _)| event == crate::client::CLOSED)
            .unwrap();
        why.as_str().unwrap().to_string()
    }

    #[test]
    fn temporary_refusal_keeps_the_list_and_retries_without_another_here() {
        let world = desktops();
        world.host();
        let device = world.here.id;
        let observe = watch::observing(&world.opening, account());
        let row = serde_json::from_value(json!({
            "token":"session", "title":"kept", "project":"/work", "harness":"codex"
        }))
        .unwrap();
        world.served.core.sessions_held_here(vec![row]);
        let machine = || observe()[device.to_string()].clone();
        until("the initial list", || {
            machine()["rows"][0]["title"] == "kept"
        });
        world.hosting.withhold_for_test(true);
        until("access withheld", || machine()["state"] != "online");
        assert!(world.opening.heard()[&device].openable);
        assert_eq!(machine()["state"], "connecting");
        assert_eq!(machine()["rows"][0]["title"], "kept");
        world.hosting.withhold_for_test(false);
        until("watch resumed", || machine()["state"] == "online");
    }

    #[test]
    fn watching_a_desktop_follows_its_rows_and_forgets_them_when_it_closes() {
        let world = desktops();
        world.host();
        let device = world.here.id.to_string();
        let observe = watch::observing(&world.opening, account());
        let report = |title: &str| {
            let row = serde_json::from_value(json!({
                "token":"session", "title":title, "project":"/work", "harness":"codex"
            }))
            .unwrap();
            world.served.core.sessions_held_here(vec![row]);
        };
        report("first");
        until("the initial list", || {
            observe()[&device]["rows"][0]["title"] == "first"
        });
        assert!(world.hosting.attached().is_empty());
        report("second");
        until("the change", || {
            observe()[&device]["rows"][0]["title"] == "second"
        });
        world.hosting.going_to_sleep(PATIENCE);
        until("sleep with the last rows", || {
            let seen = observe();
            seen[&device]["state"] == "asleep" && seen[&device]["rows"][0]["title"] == "second"
        });
        world.hosting.host(None);
        until("the list is gone", || {
            let seen = observe();
            seen[&device]["state"] == "closed" && seen[&device]["rows"] == json!([])
        });
    }

    #[test]
    fn watch_held_replays_changes_beside_an_open_project_and_ends_with_hosting() {
        let world = desktops();
        world.host();
        let device = world.here.id;
        assert!(world.opening.heard()[&device].watch_held);
        assert!(world
            .opening
            .computers(account())
            .unwrap()
            .iter()
            .any(|m| m.device == device));
        let report = |token: &str| {
            world
                .served
                .core
                .sessions_held_here(vec![serde_json::from_value(json!({
                    "project":"/work","token":token,"harness":"codex","lastLine":"done"
                }))
                .unwrap()])
        };
        report("a");
        world
            .served
            .core
            .projects_held_here(vec![crate::sessions_held::HeldProject {
                path: "/empty".into(),
                name: "empty".into(),
                inactive: true,
                identity: None,
            }]);
        let events: Heard = Arc::default();
        let heard = events.clone();
        let watch = Connection::unopened(Box::new(move |event, payload| {
            heard.lock().unwrap().push((event.into(), payload))
        }));
        let open = || {
            watch.reopen_carried(world.opening.open(device).unwrap());
            watch
                .hello(
                    json!({"watchHeld":true,"protocol":[RANGE.oldest,RANGE.newest]}),
                    PATIENCE,
                )
                .unwrap()
        };
        let hello = open();
        assert!(chord_link::protocol::can(&hello, "watchHeld"));
        assert!(hello.get("running").is_none());
        let list = watch.call("sessions_held", Value::Null).unwrap();
        assert_eq!(list["rows"][0]["lastLine"], "done");
        assert_eq!(list["projects"][0]["path"], "/empty");
        assert!(world.hosting.attached().is_empty());
        assert_eq!(world.served.hub.attached(), 0);
        let (regular, _) = world.open();
        watch.call("ping", Value::Null).unwrap();
        watch.close();
        report("b");
        assert_eq!(open()["resumed"], true);
        watch.call("ping", Value::Null).unwrap();
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|(name, data)| name == "sessions_held"
                && data["gone"] == json!(["a"])
                && data["rows"][0]["token"] == "b"));
        regular.call("ping", Value::Null).unwrap();
        assert_eq!(
            world.hosting.attached(),
            [Attached {
                device: world.there.id.to_string(),
                sessions: 1
            }]
        );
        let (replacement, _) = world.open();
        watch.call("ping", Value::Null).unwrap();
        replacement.call("ping", Value::Null).unwrap();
        world.hosting.host(None);
        until("watch closed and hosting off", || {
            !watch.is_alive() && !world.opening.heard()[&device].openable
        });
    }

    #[test]
    fn a_desktop_that_hosts_serves_its_own_core_to_another_and_conducts_itself() {
        let world = desktops();
        world.host();
        let (connection, events) = world.open();
        until("the hosting desktop lists the other as attached", || {
            world.hosting.attached()
                == [Attached {
                    device: world.there.id.to_string(),
                    sessions: 1,
                }]
        });

        // A request goes through the dispatcher on the hosting core.
        let ping: Value = connection.call("ping", Value::Null).unwrap();
        assert_eq!(ping["version"], env!("CARGO_PKG_VERSION"));
        // It says that it takes sessions in, and answers for them.
        assert!(connection.session_hold() && connection.session_take_in());
        assert!(connection.about().is_none());
        for (method, params) in [
            ("session_take_in", json!({ "token": "t-none" })),
            (
                "session_move_back",
                json!({ "token": "t-none", "claim": "c-none" }),
            ),
        ] {
            let refused = connection.call(method, params).unwrap_err();
            assert!(!refused.contains("unknown"), "{refused}");
        }
        // A desktop answers nothing of a daemon's own.
        assert!(connection.call("daemon_stop", Value::Null).is_err());

        // An event of the core reaches the window and the other machine;
        // a conducted call is the window's, never the other machine's.
        use crate::events::Sink;
        world.sink.emit(
            crate::show::CONDUCT_REQUEST,
            json!({ "id": "c-1", "tool": "show", "arguments": {}, "cwd": "/srv", "session": "s" }),
        );
        until("the other desktop hears the call", || {
            events
                .lock()
                .unwrap()
                .iter()
                .any(|(event, _)| event == crate::show::CONDUCT_REQUEST)
        });
        let heard = events.lock().unwrap();
        let (_, call) = heard
            .iter()
            .find(|(event, _)| event == crate::show::CONDUCT_REQUEST)
            .unwrap();
        assert_eq!(call["conductor"], "desk-here");
        let window = world.window.events.lock().unwrap();
        let (_, mine) = window
            .iter()
            .find(|(event, _)| event == crate::show::CONDUCT_REQUEST)
            .unwrap();
        assert_eq!(mine["id"], "c-1");
        assert!(mine.get("conductor").is_none());
        drop((heard, window));
        connection.close();
        until("nobody is attached", || world.hosting.attached().is_empty());
    }

    #[test]
    fn a_close_heard_on_a_replaced_connection_while_none_is_up_ends_the_hosted_session() {
        let world = desktops();
        world.host();
        let (connection, _events) = world.open();
        until("the hosting desktop lists the other as attached", || {
            !world.hosting.attached().is_empty()
        });
        let to_here = crate::account_crypto::wire::Topic::Device {
            account: account(),
            to: world.here.id,
            from: world.there.id,
        }
        .to_string();
        world._broker.keep(world.here.id);
        connection.close();
        until(
            "the close to wait on the hosting desktop's connection",
            || world._broker.held(world.here.id).contains(&to_here),
        );
        world.hosting.woke();
        until("the renewal's connection", || {
            world._broker.kept_and_replaced(world.here.id)
        });

        // The renewal's connection drops, and the close reaches the old one
        // while the hosting desktop waits to connect again.
        world._broker.refuse(world.here.id);
        until("the drop", || {
            world.hosting.standing() != Standing::Connected
        });
        world._broker.release(world.here.id);

        until("nobody is attached", || world.hosting.attached().is_empty());
    }

    #[test]
    fn a_desktop_that_does_not_host_refuses_every_device_and_turning_it_off_closes_them() {
        let world = desktops();
        until("both are connected", || {
            world.opening.standing() == Standing::Connected
                && world.hosting.standing() == Standing::Connected
        });
        let refused = match world.opening.open(world.here.id) {
            Ok(_) => panic!("opened a desktop that does not host"),
            Err(error) => error,
        };
        assert!(
            refused.contains("does not let this one open it"),
            "{refused}"
        );

        world.host();
        let (_connection, events) = world.open();
        world.hosting.host(None);
        let why = closed_why(&events);
        assert!(why.contains("no longer lets this one open it"), "{why}");
        until("nobody is attached", || world.hosting.attached().is_empty());
        until("the other desktop hears it may no longer be opened", || {
            world
                .opening
                .heard()
                .get(&world.here.id)
                .is_some_and(|h| !h.openable)
        });
    }

    #[test]
    fn a_desktop_asked_to_update_says_its_app_updates_itself_and_keeps_hosting() {
        use std::io::{BufRead, BufReader, Write};
        let world = desktops();
        world.host();
        let crate::client::Carried {
            reader,
            mut writer,
            end,
            ..
        } = world.opening.open(world.here.id).unwrap();
        writeln!(
            writer,
            "{}",
            json!({ "id": 7, "method": "hello", "params": { "update": true } })
        )
        .unwrap();
        writer.flush().unwrap();
        let mut answer = String::new();
        BufReader::new(reader).read_line(&mut answer).unwrap();
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["id"], 7, "{answer}");
        assert_eq!(answer["error"], super::DESKTOP_UPDATES, "{answer}");
        end();

        // The desktop still hosts and answers a hello as before.
        let (connection, _events) = world.open();
        connection.close();
    }

    #[test]
    fn renewing_the_client_probes_its_own_session() {
        let world = desktops();
        world.host();
        let (_live, _) = world.open();
        world.opening.network_changed();
        let path = world._scratch.path().join("there/remote/relay-events.log");
        until("a probe after renewal", || {
            std::fs::read_to_string(&path).is_ok_and(|log| {
                log.split_once("renewed 1")
                    .is_some_and(|(_, tail)| tail.contains("probe-queued"))
            })
        });
    }

    #[test]
    fn offline_desktop_holds_output_until_the_repair_queue_overflows() {
        let world = desktops();
        world.host();
        let (_live, _) = world.open();
        let (reply, wait) = std::sync::mpsc::channel();
        world.opening.tell(Event::SessionsForTest(reply));
        let sessions = wait.recv_timeout(PATIENCE).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(world.served.hub.attached(), 1);
        world._broker.allow(account(), world.here.id, "disabled");
        world._broker.refuse(world.here.id);
        until("the host disconnects", || {
            world.hosting.standing() != Standing::Connected
        });
        for _ in 0..257 {
            world
                .hosting
                .tell(Event::HostLine(sessions[0], r#"{"result":1}"#.into()));
        }
        // A round trip through the runner puts the assertion after every line.
        world.hosting.pace_for_test(80);
        assert!(world.hosting.attached().is_empty());
    }

    #[test]
    fn renewal_logs_only_the_number_of_sessions_in_each_direction() {
        let world = desktops();
        world.host();
        let (live, _events) = world.open();
        let _pending = world.opening.open(world.here.id).unwrap();
        world.hosting.woke();
        world.opening.woke();
        for folder in ["here", "there"] {
            let path = world
                ._scratch
                .path()
                .join(folder)
                .join("remote/relay-events.log");
            until("renewal names only the held session count", || {
                std::fs::read_to_string(&path).is_ok_and(|log| {
                    log.lines().any(|line| {
                        line.split_once(' ')
                            .is_some_and(|(_, event)| event == "renewed 2")
                    })
                })
            });
        }
        live.call("ping", Value::Null).unwrap();
    }

    // Replace the host's view without changing what the client's runner
    // remembers. Only a fresh report can release the second piece.
    fn reassert_screen(trigger: impl FnOnce(&Desktops, &Connection)) {
        use crate::events::Sink;
        let world = desktops();
        world.host();
        let (connection, heard) = screen_reader();
        connection.on_screen(Some(vec!["r".into()]));
        connection.reopen_carried(world.opening.open(world.here.id).unwrap());
        connection
            .hello(
                json!({"protocol":[RANGE.oldest,RANGE.newest],
            "can":["frameRepair","onScreen"]}),
                PATIENCE,
            )
            .unwrap();
        connection.call("ping", json!({"onScreen":[]})).unwrap();
        for text in ["first", "waiting"] {
            world.sink.emit(
                "integrated_event",
                json!({"id":"r","type":"text","block":"b","text":text,"done":false}),
            );
        }
        connection.call("ping", Value::Null).unwrap();
        assert_eq!(heard.recv_timeout(PATIENCE).unwrap()["text"], "first");
        assert!(heard.try_recv().is_err());
        trigger(&world, &connection);
        assert_eq!(heard.recv_timeout(PATIENCE).unwrap()["text"], "waiting");
    }

    #[test]
    fn renewal_reasserts_the_screen() {
        reassert_screen(|world, _| world.opening.network_changed());
    }

    #[test]
    fn a_gap_reasserts_the_screen() {
        reassert_screen(|world, connection| {
            world._broker.fault_frame(world.there.id, 12, false);
            connection
                .call_within("relay_test_history", Value::Null, PATIENCE * 4)
                .unwrap();
        });
    }

    fn screen_reader() -> (Arc<Connection>, std::sync::mpsc::Receiver<Value>) {
        let (tell, heard) = std::sync::mpsc::channel();
        let connection = Connection::unopened(Box::new(move |name, payload| {
            if name == "integrated_event" {
                let _ = tell.send(payload);
            }
        }));
        (connection, heard)
    }

    fn open_screen(world: &Desktops, connection: &Arc<Connection>) -> Value {
        connection.reopen_carried(world.opening.open(world.here.id).unwrap());
        let answer = connection
            .hello(
                json!({"client":"desktop","protocol":[RANGE.oldest,RANGE.newest],
                "can":["frameRepair","onScreen"]}),
                PATIENCE,
            )
            .unwrap();
        assert!(chord_link::protocol::can(&answer, "onScreen"));
        answer
    }

    fn resume_quiet_tool(shown: Vec<String>, while_away: &[Value]) {
        use crate::events::Sink;
        let world = desktops();
        world.host();
        let (connection, heard) = screen_reader();
        let open = || open_screen(&world, &connection);
        connection.on_screen(Some(shown));
        open();
        connection.call("ping", Value::Null).unwrap();
        world.sink.emit(
            "integrated_event",
            json!({"id":"r","type":"toolOutput","call":"c","delta":"compiling","seq":1}),
        );
        assert_eq!(heard.recv_timeout(PATIENCE).unwrap()["delta"], "compiling");
        // Watch-only entries evict the tool piece without reaching this reader.
        for _ in 0..5 {
            world.sink.emit(
                crate::sessions_held::PROJECTS_HELD,
                json!({"x":"y".repeat(1 << 20)}),
            );
        }
        world.sink.emit(
            "integrated_event",
            json!({"id":"other","type":"turnStarted","seq":1}),
        );
        assert_eq!(heard.recv_timeout(PATIENCE).unwrap()["type"], "turnStarted");
        connection.close();
        until("the opening leaves", || world.served.hub.attached() == 0);
        for event in while_away {
            world.sink.emit("integrated_event", event.clone());
        }
        world.sink.emit(
            "integrated_event",
            json!({"id":"other","type":"turnEnded","seq":2}),
        );
        assert_eq!(open()["resumed"], true);
        for event in while_away {
            assert_eq!(&heard.recv_timeout(PATIENCE).unwrap(), event);
        }
        assert_eq!(heard.recv_timeout(PATIENCE).unwrap()["type"], "turnEnded");
    }

    #[test]
    fn a_quiet_tool_past_the_log_does_not_hide_another_runs_finish_on_resume() {
        for shown in [vec!["r".to_owned()], vec![]] {
            resume_quiet_tool(shown, &[]);
        }
    }

    #[test]
    fn a_quiet_tool_can_finish_and_start_an_answer_while_away() {
        resume_quiet_tool(
            vec![],
            &[
                json!({"id":"r","type":"toolFinished","call":"c","seq":2}),
                json!({"id":"r","type":"text","block":"b","text":"Built","done":false,"seq":3}),
            ],
        );
    }

    #[test]
    fn a_quiet_tool_can_print_another_line_while_away() {
        resume_quiet_tool(
            vec!["r".into()],
            &[json!({"id":"r","type":"toolOutput","call":"c","delta":"linking","seq":2})],
        );
    }

    #[test]
    fn a_quiet_tool_can_end_its_run_while_away() {
        resume_quiet_tool(vec![], &[json!({"id":"r","type":"ended","seq":2})]);
    }

    #[test]
    fn a_lost_screen_report_and_a_resume_past_hidden_text_both_catch_up_once() {
        use crate::events::Sink;
        let world = desktops();
        world.host();
        let (connection, heard) = screen_reader();
        let open = || open_screen(&world, &connection);
        let say = |id, text| {
            world.sink.emit(
                "integrated_event",
                json!({"id":id,"type":"text","block":"b","text":text,"done":false}),
            )
        };
        let next = || {
            heard.recv_timeout(PATIENCE).unwrap()["text"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let barrier = || connection.call("ping", Value::Null).unwrap();
        connection.on_screen(Some(vec!["other".into()]));
        open();
        barrier();
        say("hidden", "start");
        say("hidden", "missed");
        say("other", "visible");
        assert_eq!(next(), "start");
        assert_eq!(next(), "visible");
        connection.close();
        until("the first opening leaves", || {
            world.served.hub.attached() == 0
        });
        assert_eq!(open()["resumed"], true);
        assert_eq!(next(), "missed");
        barrier();
        say("hidden", "block");
        say("hidden", "tail");
        say("other", "again");
        assert_eq!(next(), "block");
        assert_eq!(next(), "again");
        // The hello, initial report and barrier occupy counters one to three.
        world._broker.fault_frame(world.here.id, 4, false);
        connection.on_screen(Some(vec!["hidden".into()]));
        barrier();
        say("hidden", "live");
        assert_eq!(next(), "tail");
        assert_eq!(next(), "live");
    }

    #[test]
    fn a_cut_reader_reopens_from_the_last_delivered_line() {
        use crate::events::Sink;
        let world = desktops();
        world.host();
        let (connection, events) = world.open();
        let emit = |n: u32| {
            world
                .sink
                .emit("integrated_event", json!({"id":"s0","delta":n}))
        };
        let lines = || {
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, data)| name == "integrated_event" && data["id"] == "s0")
                .map(|(_, data)| data["delta"].as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        emit(1);
        until("last line before the cut", || lines() == [1]);
        world._broker.deafen(world.there.id);
        let before = world.hosting.published().len();
        emit(2);
        until("host publishes into the gap", || {
            world.hosting.published().len() > before
        });
        world.hosting.poll_host_for_test(Duration::from_secs(21));
        until("the host detaches the silent reader", || {
            world.served.hub.attached() == 0
        });
        emit(3);
        world.opening.network_changed();
        until("renewal ends the cut session", || !connection.is_alive());
        connection.reopen_carried(world.opening.open(world.here.id).unwrap());
        let hello = connection.hello(json!({"client":"desk-there","label":"there",
            "protocol":[RANGE.oldest,RANGE.newest],"daemon":true,"conducts":true,"can":["frameRepair"]}), PATIENCE).unwrap();
        assert_eq!(hello["resumed"], true);
        emit(4);
        connection.call("ping", Value::Null).unwrap();
        until("live output after replay", || lines().contains(&4));
        assert_eq!(lines(), [1, 2, 3, 4]);
    }

    #[test]
    fn a_probe_answer_waiting_during_an_account_read_precedes_expiry() {
        let world = desktops();
        world.host();
        let (connection, _) = world.open();
        let pause = world._broker.pause_upload(world.here.id);
        pause.wait();
        let journal = world._scratch.path().join("there/remote/relay-events.log");
        world.opening.check();
        until("foreground probe", || {
            std::fs::read_to_string(&journal).is_ok_and(|log| log.contains("probe-queued"))
        });
        world.opening.tell(Event::PollClientForTest(2 * PROBE_WAIT));
        drop(pause);
        until("the probe settles", || {
            !connection.is_alive()
                || std::fs::read_to_string(&journal).is_ok_and(|log| log.contains("probe-answered"))
        });
        assert!(connection.is_alive());
    }

    #[test]
    fn a_foreground_reply_in_flight_before_sleep_still_settles_on_return() {
        let world = desktops();
        world.host();
        let (connection, _) = world.open();
        let pause = world._broker.pause_upload(world.here.id);
        pause.wait();
        let path = world._scratch.path().join("there/remote/relay-events.log");
        let journal = || std::fs::read_to_string(&path).unwrap_or_default();
        world.opening.check();
        until("first foreground ping", || {
            journal().contains("probe-queued")
        });
        // The runner has not drained any input during the pause.
        world
            .opening
            .tell(Event::PollClientForTest(Duration::from_secs(120)));
        world.opening.check();
        until("the broker answers the return check", || {
            journal().matches("check-answered").count() >= 2
        });
        world.opening.pace_for_test(80);
        drop(pause);
        until("the pending ping is answered", || {
            journal().contains("probe-answered")
        });
        assert_eq!(journal().matches("probe-queued").count(), 1);
        assert!(connection.is_alive());
    }

    #[test]
    fn a_probe_stuck_in_the_outbox_ends_the_session() {
        let world = desktops();
        world.host();
        let (connection, _) = world.open();
        world.opening.pace_for_test(0);
        world.opening.quiet_for_test(Duration::ZERO);
        let path = world._scratch.path().join("there/remote/relay-events.log");
        until("the queued ping expires", || {
            !connection.is_alive()
                && std::fs::read_to_string(&path)
                    .is_ok_and(|log| log.contains("probe-queued") && log.contains("probe-expired"))
        });
    }

    #[test]
    fn foreground_and_quiet_probes_find_a_cut_without_a_socket_change() {
        use crate::events::Sink;
        for foreground in [true, false] {
            let world = desktops();
            world.host();
            let (connection, _) = world.open();
            let pause = world._broker.pause_upload(world.there.id);
            pause.wait();
            let before = world.hosting.published().len();
            world
                .sink
                .emit("integrated_event", json!({"id":"s0","delta":1}));
            until("output during suspension", || {
                world.hosting.published().len() > before
            });
            world.hosting.poll_host_for_test(Duration::from_secs(21));
            until("host cut", || world.served.hub.attached() == 0);
            drop(pause);
            if foreground {
                world.opening.check();
                world.opening.look();
            } else {
                assert_eq!(
                    world.opening.quiet_for_test(Duration::from_millis(100)),
                    Duration::from_secs(900)
                );
            }
            until("missing session is detected", || !connection.is_alive());
            let journal = world._scratch.path().join("here/remote/relay-events.log");
            until("distinct cut reason", || {
                std::fs::read_to_string(&journal).is_ok_and(|s| s.contains("peer-silent"))
            });
        }
    }
    #[test]
    fn reopening_without_a_close_leaves_one_relay_client() {
        let world = desktops();
        world.host();
        // Keep every handle alive so none can send a close on drop.
        let clients: Vec<_> = (0..27).map(|_| world.open()).collect();
        let (current, _) = clients.last().unwrap();
        current.call("ping", Value::Null).unwrap();
        assert_eq!(
            world.hosting.attached(),
            [Attached {
                device: world.there.id.to_string(),
                sessions: 1,
            }]
        );
        until("only the current client remains in the hub", || {
            world.served.hub.attached() == 1
        });
        for (old, _) in &clients[..26] {
            until("the superseded session closes", || !old.is_alive());
        }
        current.call("ping", Value::Null).unwrap();
    }

    #[test]
    fn two_desktops_on_one_host_each_repair_a_loss_and_reopen_alone() {
        let far = machine(0x43, &ask(1));
        let world = desktops_beside(Some(&far));
        world.host();
        let folder = world._scratch.path().join("far");
        let second = RelayClient::start(
            Arc::new(fake(
                &far,
                "host-token",
                world._broker.port,
                RelayState::On,
                world.devices.clone(),
            )),
            vec![Carrier::PlainTcp],
            map_path(&folder),
            super::removals_path(&folder),
            Arc::new(|| {}),
        );
        until("the second desktop hears the host", || {
            second
                .heard()
                .get(&world.here.id)
                .is_some_and(|h| h.openable && h.online)
        });
        let (replaced, _) = world.open();
        let (other, _) = world.open_from(&second, "desk-far");
        let (current, _) = world.open();
        until("the first desktop's earlier session closes", || {
            !replaced.is_alive()
        });
        for device in [world.there.id, far.id] {
            world._broker.fault_frame(device, 4, false);
        }
        let reading: Vec<_> = [&current, &other]
            .map(|connection| {
                let connection = Arc::clone(connection);
                std::thread::spawn(move || {
                    connection.call_within("relay_test_history", Value::Null, PATIENCE * 4)
                })
            })
            .into();
        for answer in reading {
            let history = answer.join().unwrap().unwrap();
            assert_eq!(history["items"].as_array().unwrap().len(), 2975);
        }
        assert!(current.is_alive() && other.is_alive());
        assert_eq!(world.hosting.attached().len(), 2);
    }

    #[test]
    fn disconnect_closes_a_devices_sessions_and_it_may_open_again() {
        let world = desktops();
        world.host();
        let (_connection, events) = world.open();
        until("the other is attached", || {
            !world.hosting.attached().is_empty()
        });
        world.hosting.disconnect(world.there.id);
        let why = closed_why(&events);
        assert!(why.contains("closed the session"), "{why}");
        until("nobody is attached", || world.hosting.attached().is_empty());
        let (again, _) = world.open();
        let ping: Value = again.call("ping", Value::Null).unwrap();
        assert_eq!(ping["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn a_desktop_going_to_sleep_or_quitting_tells_the_machine_attached() {
        let world = desktops();
        world.host();
        let (_connection, events) = world.open();
        until("the other is attached", || {
            !world.hosting.attached().is_empty()
        });
        world.hosting.going_to_sleep(PATIENCE);
        until("the other hears this one goes to sleep", || {
            events
                .lock()
                .unwrap()
                .iter()
                .any(|(event, _)| event == HOST_SLEEPING)
        });
        world.hosting.quit(PATIENCE);
        let why = closed_why(&events);
        assert!(why.contains("the machine's Chord quit"), "{why}");
    }

    /// `bytes` printable characters no compression shrinks.
    fn noise(bytes: usize) -> String {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        (0..bytes)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                char::from(b'0' + (x % 75) as u8)
            })
            .map(|c| if c == '\\' { '/' } else { c })
            .collect()
    }

    /// Sends a request of `bytes` to the hosting desktop, does `meanwhile`
    /// once it waits in the outbox, and asserts it is answered.
    fn a_large_request_outlives(bytes: usize, meanwhile: impl FnOnce(&Desktops)) {
        let world = desktops();
        world.host();
        let (connection, _events) = world.open();
        let blob = noise(bytes);
        let sending = std::thread::spawn({
            let connection = Arc::clone(&connection);
            move || connection.call("ping", json!({ "blob": blob }))
        });
        std::thread::sleep(Duration::from_millis(1500));
        meanwhile(&world);
        let answer = sending.join().unwrap();
        assert!(answer.is_ok(), "{answer:?}");
        assert!(connection.is_alive());
    }

    #[test]
    fn phone_screenshots_under_broker_quotas() {
        send_screenshots(Uplink::Open);
    }

    #[test]
    fn phone_screenshots_across_a_blocked_uplink_takeover() {
        send_screenshots(Uplink::Changed);
    }

    #[test]
    fn slow_upload_progress_keeps_the_session_and_a_queued_foreground_check_alive() {
        slow_upload(450_000, 12_000);
    }

    #[test]
    fn a_buffered_image_on_a_mobile_uplink_does_not_restart() {
        slow_upload(900_000, 50_000);
    }

    fn slow_upload(size: usize, rate: u32) {
        use base64::Engine;
        let world = desktops();
        world.host();
        let (connection, _events) = world.open();
        let image = base64::engine::general_purpose::STANDARD.encode(incompressible(size, 42));
        let before = world.opening.published().len();
        world._broker.upload_rate(world.there.id, rate);
        let start = Instant::now();
        let sending = std::thread::spawn({
            let connection = Arc::clone(&connection);
            move || connection.call_within("ping", json!({"image":image}), PATIENCE * 4)
        });
        until("first upload frame", || {
            world.opening.published()[before..]
                .iter()
                .any(|(_, n)| *n >= 64 * 1024)
        });
        world.opening.check();
        let reply = sending.join().unwrap();
        eprintln!(
            "upload of {size} at {rate} bytes/s took {:?}",
            start.elapsed()
        );
        let log = world._scratch.path().join("there/remote/relay-events.log");
        assert!(
            reply.is_ok(),
            "{reply:?} {:?}",
            std::fs::read_to_string(&log)
        );
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
        let journal = std::fs::read_to_string(log).unwrap();
        assert!(!journal.contains("upload-replay"), "{journal}");
    }

    #[test]
    fn phone_screenshots_recover_without_a_network_change_notice() {
        send_screenshots(Uplink::Silent);
    }

    #[derive(Debug, PartialEq)]
    enum Uplink {
        Open,
        Changed,
        Silent,
    }

    fn send_screenshots(uplink: Uplink) {
        use base64::Engine;
        let world = desktops();
        world.host();
        let stats = world._broker.limit(world.there.id);
        let host_stats = world._broker.limit(world.here.id);
        let connection = Connection::unopened(Box::new(|_, _| {}));
        connection.reopen_carried(world.opening.open(world.here.id).unwrap());
        let mut hello = json!({"label":"Phone","protocol":[RANGE.oldest,RANGE.newest]});
        if uplink == Uplink::Silent {
            hello["can"] = json!(["frameRepair"]);
            hello["phoneList"] = json!(true);
        }
        connection.hello(hello, PATIENCE).unwrap();
        for (n, size) in [1_000_000, 3_000_000].into_iter().enumerate() {
            let image = base64::engine::general_purpose::STANDARD
                .encode(incompressible(size, n as u64 + 42));
            let params = json!({
                "id":"int-none", "message":format!("11111111-1111-4111-8111-11111111111{n}"),
                "text":"screenshot", "images":[{"mediaType":"image/png","data":image}]
            });
            let pause = (uplink != Uplink::Open && n == 1)
                .then(|| world._broker.pause_upload(world.there.id));
            if let Some(pause) = &pause {
                pause.wait();
            }
            let before = world.opening.published().len();
            let start = Instant::now();
            let sending = std::thread::spawn({
                let connection = Arc::clone(&connection);
                move || connection.call_within("integrated_send", params, PATIENCE)
            });
            until("first upload frame", || {
                world.opening.published()[before..]
                    .iter()
                    .any(|(_, size)| *size > 64 * 1024)
            });
            world.opening.check();
            world.opening.look();
            if pause.is_some() {
                let journal = world._scratch.path().join("there/remote/relay-events.log");
                until("the upload outlives the replay window", || {
                    std::fs::read_to_string(&journal)
                        .is_ok_and(|log| log.contains("upload-stalled"))
                });
                let queued: usize = world.opening.published()[before..]
                    .iter()
                    .map(|(_, n)| n)
                    .sum();
                assert!(
                    queued <= MAX_BYTES_PER_SECOND as usize,
                    "{queued} submitted while blocked"
                );
                if uplink == Uplink::Changed {
                    world.opening.network_changed();
                }
                until("the unconfirmed batch is replayed", || {
                    std::fs::read_to_string(&journal).is_ok_and(|log| log.contains("upload-replay"))
                });
            }
            let result = sending.join().unwrap();
            let observed = stats.lock().unwrap().clone();
            drop(pause);
            eprintln!(
                "screenshot {size}, {uplink:?}, {:?}, {} delayed, {} dropped",
                start.elapsed(),
                observed.delayed,
                observed.dropped
            );
            let mut last = 0;
            for &(counter, _) in &observed.frames {
                // Repair controls have a separate counter space.
                if counter < 1 << 63 && counter > last {
                    assert_eq!(
                        counter,
                        last + 1,
                        "an earlier upload frame never reached the broker"
                    );
                    last = counter;
                }
            }
            // Only a complete request reaches the dispatcher for this absent run.
            assert!(result.unwrap_err().contains("no such session"));
            assert_eq!(observed.oversized + observed.dropped, 0);
            let host = host_stats.lock().unwrap();
            assert_eq!(host.oversized + host.dropped, 0);
            drop(host);
            connection
                .call_within("ping", Value::Null, PATIENCE)
                .unwrap();
        }
    }

    #[test]
    fn an_image_crossing_a_connection_renewal_arrives_whole_once() {
        use crate::events::Sink;
        let world = desktops();
        world.host();
        let (connection, events) = world.open();
        let image = noise(1_000_000);
        while world._broker.connected.try_recv().is_ok() {}
        let pause = world._broker.pause_upload(world.there.id);
        pause.wait();
        let before = world.opening.published().len();
        let sending = std::thread::spawn({
            let connection = Arc::clone(&connection);
            let image = image.clone();
            move || connection.call("ping", json!({"image": image}))
        });
        world.sink.emit(
            crate::show::CONDUCT_REQUEST,
            json!({
                "id": "image-renewal", "tool": "show", "arguments": {"image": image},
                "cwd": "/scratch", "session": "test"
            }),
        );
        until("image frames are queued", || {
            world.opening.published().len() > before
        });
        world.opening.woke();
        while world._broker.next_connected().client_id != world.there.id.to_string() {}
        let journal = world._scratch.path().join("there/remote/relay-events.log");
        until("the upload connection is renewed", || {
            std::fs::read_to_string(&journal).is_ok_and(|text| text.contains("renewed"))
        });
        drop(pause);
        assert!(sending.join().unwrap().is_ok());
        // The reply follows the image on the same ordered session stream.
        connection.call("ping", Value::Null).unwrap();
        until("the complete image", || {
            events.lock().unwrap().iter().any(|(event, body)| {
                event == crate::show::CONDUCT_REQUEST && body["arguments"]["image"] == image
            })
        });
        let copies = events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, body)| {
                event == crate::show::CONDUCT_REQUEST && body["id"] == "image-renewal"
            })
            .count();
        assert_eq!(copies, 1);
        assert!(connection.is_alive());
    }

    #[test]
    fn a_large_request_outlives_the_host_renewing_its_connection_while_it_goes_out() {
        // Waking connects again, taking the client id over from the
        // connection the request's first frames reached.
        a_large_request_outlives(6_000_000, |world| world.hosting.woke());
    }

    #[test]
    fn a_large_request_outlives_the_frames_the_broker_drops_while_the_host_renews() {
        // The renewed connection is subscribed only after the broker took
        // the client id over, and the frames of the request it had for the
        // host meanwhile are dropped: the host hears them again once it
        // says it is here.
        a_large_request_outlives(6_000_000, |world| {
            world
                ._broker
                .subscribe_late(world.here.id, Duration::from_millis(500));
            world.hosting.woke();
        });
    }

    #[test]
    fn a_request_outlives_the_frames_the_broker_drops_while_a_busy_host_renews() {
        // The host renews while a large event goes out from it, and the
        // frames of a request the broker had for it before its renewed
        // connection was subscribed are dropped. The client sends them
        // again once it hears the host is here, which must come before
        // the host gives up on the gap they left.
        let world = desktops();
        world.host();
        let (connection, events) = world.open();
        let big = noise(4_000_000);
        let request = json!({ "blob": noise(2_000_000) });
        use crate::events::Sink;
        world.sink.emit(
            crate::show::CONDUCT_REQUEST,
            json!({ "id": "c-1", "tool": "show", "arguments": { "blob": big }, "cwd": "/srv", "session": "s" }),
        );
        std::thread::sleep(Duration::from_millis(3000));
        let sending = std::thread::spawn({
            let connection = Arc::clone(&connection);
            move || connection.call("ping", request)
        });
        std::thread::sleep(Duration::from_millis(1000));
        world
            ._broker
            .subscribe_late(world.here.id, Duration::from_millis(500));
        world.hosting.woke();
        let answer = sending.join().unwrap();
        assert!(answer.is_ok(), "{answer:?}");
        assert!(connection.is_alive());
        until("the event arrives whole", || {
            events.lock().unwrap().iter().any(|(event, call)| {
                event == crate::show::CONDUCT_REQUEST && call["arguments"]["blob"] == json!(big)
            })
        });
    }

    #[test]
    fn a_large_request_outlives_a_probe_that_waits_behind_it() {
        // Heard on a new connection, the host is probed, and the probe
        // goes out once the request has.
        a_large_request_outlives(6_000_000, |world| world.hosting.reannounce());
    }

    #[test]
    fn a_desktop_that_hosts_and_opens_another_keeps_to_one_connections_pace() {
        // The hosting desktop sends a large event to the desktop attached
        // to it while it sends a large request to a machine it opened, both
        // on its one connection.
        let far = machine(0x43, &ask(1));
        let world = desktops_beside(Some(&far));
        let far_host = start_host(&far, world._broker.port, &world.devices, &world._scratch);
        world.host();
        let (_hosted, events) = world.open();
        until("the hosting desktop hears the machine", || {
            world
                .hosting
                .heard()
                .get(&far.id)
                .is_some_and(|h| h.openable && h.online)
        });
        let opened = Connection::unopened(Box::new(|_, _| {}));
        opened.reopen_carried(world.hosting.open(far.id).unwrap());
        opened
            .hello(
                json!({ "protocol": [RANGE.oldest, RANGE.newest] }),
                PATIENCE,
            )
            .unwrap();

        let before = world.hosting.published().len();
        let big = noise(1_500_000);
        use crate::events::Sink;
        world.sink.emit(
            crate::show::CONDUCT_REQUEST,
            json!({ "id": "c-1", "tool": "show", "arguments": { "blob": big }, "cwd": "/srv", "session": "s" }),
        );
        let answer = opened.call("ping", json!({ "blob": noise(1_500_000) }));
        assert!(answer.is_ok(), "{answer:?}");
        until("the event arrives whole", || {
            events.lock().unwrap().iter().any(|(event, call)| {
                event == crate::show::CONDUCT_REQUEST && call["arguments"]["blob"] == json!(big)
            })
        });
        opened.close();
        far_host.stop();

        let went = &world.hosting.published()[before..];
        let mut sent = 0;
        for (last, &(at, _)) in went.iter().enumerate() {
            let second: Vec<usize> = went[..=last]
                .iter()
                .filter(|(then, _)| at.duration_since(*then) < Duration::from_secs(1))
                .map(|&(_, bytes)| bytes)
                .collect();
            let bytes: usize = second.iter().sum();
            assert!(
                second.len() <= MAX_PUBLISHES_PER_SECOND as usize,
                "{} publishes in a second",
                second.len()
            );
            // Openings, refusals and announcements count but never wait, so a few
            // small frames can come on top of a second that is already full.
            assert!(
                bytes <= MAX_BYTES_PER_SECOND as usize + 8 * 1024,
                "{bytes} bytes in a second"
            );
            sent += went[last].1;
        }
        assert!(sent > 2_000_000, "only {sent} bytes went");
    }

    #[test]
    fn a_large_request_goes_through_with_nothing_in_its_way() {
        let world = desktops();
        world.host();
        let (connection, _events) = world.open();
        let answer = connection.call("ping", json!({ "blob": noise(6_000_000) }));
        assert!(answer.is_ok(), "{answer:?}");
    }
    /// A hosting desktop that slept while the other came online hears it
    /// once it wakes, as waking asks every device to answer.
    #[test]
    fn a_hosting_desktop_hears_after_waking_who_came_while_it_slept() {
        let world = desktops();
        world.host();
        let online = || {
            world
                .hosting
                .heard()
                .get(&world.there.id)
                .is_some_and(|h| h.online)
        };
        until("the client is connected", || {
            world.opening.standing() == Standing::Connected
        });
        until("there is heard", online);
        world.opening.stop();
        until("there is gone", || !online());
        world._broker.deafen(world.here.id);
        world._broker.allow(account(), world.there.id, "host-token");
        let again = start_host(
            &world.there,
            world._broker.port,
            &listed(&[&world.here, &world.there]),
            &Scratch::new("relay-again"),
        );
        std::thread::sleep(Duration::from_millis(500));
        assert!(!online(), "heard while asleep");
        world.hosting.woke();
        let start = Instant::now();
        while !online() && start.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let heard = online();
        again.stop();
        assert!(heard, "still listed offline after waking");
    }

    #[test]
    fn a_desktop_that_does_not_host_answers_a_check_with_no_version() {
        use crate::account_crypto::relay::{open, SessionEnds};
        use crate::account_crypto::wire::{CloseReason, FrameHeader, FrameKind, Purpose, Topic};
        use crate::relay::mqtt::{ConnectOptions, Connection as Mqtt, Heard as Got};
        use crate::relay::records::{Incoming, Outgoing};
        use crate::relay::session::{handshake_frame, End, Opening};

        let ask = ask(1);
        let here = machine(0x42, &ask);
        let asking = machine(0xd3, &ask);
        let broker = Broker::start(false);
        broker.allow(account(), here.id, "here-token");
        broker.allow(account(), asking.id, "asking-token");
        let devices = listed(&[&here, &asking]);
        let scratch = Scratch::new("relay-desktop-check");
        let client = RelayClient::start(
            Arc::new(fake(
                &here,
                "here-token",
                broker.port,
                RelayState::On,
                devices,
            )),
            vec![Carrier::PlainTcp],
            map_path(scratch.path()),
            super::removals_path(scratch.path()),
            Arc::new(|| {}),
        );
        until("the desktop is connected", || {
            client.standing() == Standing::Connected
        });

        let mut mqtt = Mqtt::connect(&ConnectOptions {
            host: "127.0.0.1".into(),
            port: broker.port,
            websocket_path: "/mqtt".into(),
            carrier: Carrier::PlainTcp,
            account: account(),
            device: asking.id,
            chord_version: "1.0.0".into(),
            token: "asking-token".into(),
            connection: 1,
            timeout: PATIENCE,
        })
        .unwrap();
        let heard = mqtt.take_heard();
        let next = |kinds: &[FrameKind]| -> (FrameHeader, Vec<u8>) {
            loop {
                match heard
                    .recv_timeout(PATIENCE)
                    .expect("a frame from the desktop")
                {
                    Got::Frame {
                        topic: Topic::Device { from, .. },
                        frame,
                    } if from == here.id => {
                        let (header, body) = FrameHeader::parse(&frame).unwrap();
                        if kinds.contains(&header.kind) {
                            return (header, body.to_vec());
                        }
                    }
                    Got::Ended(ending) => panic!("the connection ended: {ending:?}"),
                    _ => {}
                }
            }
        };

        let session = id(0x5c);
        let ends = SessionEnds {
            account: account(),
            client: asking.id,
            host: here.id,
            session,
        };
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let (pending, body) = open(
            &asking.keys,
            &ends,
            &here.keys.dxk_public(),
            unix,
            Purpose::Check,
            RANGE,
        )
        .unwrap();
        mqtt.publish(
            Some(here.id),
            handshake_frame(FrameKind::Open, session, &body),
        )
        .unwrap();
        let (_, accept) = next(&[FrameKind::Accept]);
        let (mut check, _) = Opening::new(pending, Instant::now())
            .finish(&here.keys.dsk_public(), &accept, Instant::now())
            .unwrap();
        let question = r#"{"check":1,"records":[{"kind":"agent","id":"4f2c"}]}"#;
        for frame in check
            .send(&Outgoing::Message(question.into()), Instant::now())
            .unwrap()
        {
            mqtt.publish(Some(here.id), frame).unwrap();
        }
        let mut lines = Vec::new();
        let end = loop {
            let (header, body) = next(&[FrameKind::Data, FrameKind::Close]);
            let received = check.receive(&header, &body, Instant::now());
            lines.extend(received.incoming);
            if let Some(end) = received.end {
                break end;
            }
        };
        client.stop();
        let [Incoming::Line(answer)] = lines.as_slice() else {
            panic!("one answer: {lines:?}");
        };
        assert_eq!(
            serde_json::from_str::<Value>(answer).unwrap(),
            json!({"check": 1, "records": [{"kind": "agent", "id": "4f2c"}]})
        );
        assert_eq!(end, End::Closed(CloseReason::Done));
    }
}

#[test]
fn unheard_is_offline_and_only_an_explicit_refusal_is_closed() {
    let scratch = crate::scratch::Scratch::new("unheard-row");
    let map = MachineMap::load(map_path(scratch.path()));
    let machines = [listed(2, "Mac", false)];
    assert_eq!(rows(&machines, &HashMap::new(), &map)[0].state, "offline");
    map.learn("mac", id(2));
    let refused = HashMap::from([(id(2), heard(false, true, RANGE.oldest, RANGE.newest))]);
    assert_eq!(rows(&machines, &refused, &map)[0].state, "closed");
    let mut row = rows(&machines, &HashMap::new(), &map).remove(0);
    row.state = "looking";
    let wire = serde_json::to_value(row).unwrap();
    assert_eq!(wire["state"], "offline");
    assert_eq!(wire["looking"], true);
}
