// The desktop's client of the relay: the picker's rows and the machine map
// alone, then the client against a broker in the test's own process, opening
// a host that runs a daemon of its own, as the desktop opens one of the
// account's machines.

use std::collections::HashMap;

use super::*;
use crate::relay_host::test_support::id;

fn heard(openable: bool, online: bool, oldest: u32, newest: u32) -> Heard {
    Heard {
        openable,
        online,
        protocol: ProtocolRange { oldest, newest },
        chord_version: "1.0.0".into(),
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
        DeviceList, RelayConfig, RemovalPage, RemovalStatement, SigningPublicKey, MAX_FRAME_BYTES,
        TOPIC_PREFIX,
    };
    use crate::client::Connection;
    use crate::daemon::Served;
    use crate::hub::{Hub, Limits};
    use crate::relay::fake_broker::{Broker, PATIENCE};
    use crate::relay_host::test_support::{
        account, ask, id, listed, machine, removal, Machine, UNIX,
    };
    use crate::relay_host::{Handle, Identity, Runner, Status, Token, Unready};
    use crate::scratch::Scratch;
    use crate::Core;

    const MACHINE: &str = "machine-through-the-relay";

    /// An account as one device of it reads it: signed in as `device`, the
    /// relay in the state the test sets, at the broker's port.
    struct FakeAccount {
        device: Id,
        keys: DeviceKeys,
        aspk: SigningPublicKey,
        token: String,
        port: u16,
        state: Mutex<RelayState>,
        devices: DeviceList,
        removals: Vec<RemovalStatement>,
    }

    impl HostAccount for FakeAccount {
        fn identity(&self) -> Result<Identity, Unready> {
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
            Ok(Token {
                access: Zeroizing::new(self.token.clone()),
                iat: UNIX,
                exp: u64::MAX / 2,
            })
        }

        fn relay(&self) -> Result<RelayConfig, Unready> {
            Ok(RelayConfig {
                state: *self.state.lock().unwrap(),
                host: "127.0.0.1".into(),
                port: self.port,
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
            Ok(self.devices.clone())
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
            device: of.id,
            keys: DeviceKeys::from_secrets(&of.keys.secrets()),
            aspk: ask(1).public(),
            token: token.into(),
            port,
            state: Mutex::new(state),
            devices,
            removals: Vec::new(),
        }
    }

    /// A host hosting a daemon over the broker, and the desktop's client.
    struct World {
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
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        let served = Served::new(core, hub, Duration::from_secs(60), None);
        let status = Arc::new(Status::default());
        served.host_over_relay(MACHINE, Arc::clone(&status));
        let scratch = Scratch::new("relay-client-world");
        let handle = Runner {
            account: Arc::new(fake(
                &host,
                "host-token",
                broker.port,
                RelayState::On,
                devices.clone(),
            )),
            served,
            status: Arc::clone(&status),
            removals: crate::relay_host::removals_path(scratch.path()),
            carriers: vec![Carrier::PlainTcp],
            restart: None,
        }
        .start();
        until("the host is connected", || {
            status.json()["state"] == "connected"
        });

        let changes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reading = fake(
            &desktop,
            "desktop-token",
            broker.port,
            state,
            devices.clone(),
        );
        reading.removals = removals(&host, &desktop);
        let client = RelayClient::start(
            Arc::new(reading),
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
}
