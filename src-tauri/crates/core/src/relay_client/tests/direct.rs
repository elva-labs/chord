use super::*;
use chord_link::relay::direct::driver::TestNetwork;
use std::sync::atomic::Ordering::SeqCst;

pub(super) struct Pair {
    pub(super) world: Desktops,
    pub(super) mac: TestNetwork,
    pub(super) phone: TestNetwork,
}

impl Pair {
    pub(super) fn new() -> Self {
        let world = desktops();
        world.host();
        let phone = TestNetwork::default();
        let mac = TestNetwork::default();
        world.hosting.tell(Event::DirectForTest {
            host: true,
            network: mac.clone(),
        });
        world.opening.tell(Event::DirectForTest {
            host: false,
            network: phone.clone(),
        });
        Self { world, mac, phone }
    }

    pub(super) fn linked(&self) {
        until("both senders joined", || {
            self.phone.linked.load(SeqCst) && self.mac.linked.load(SeqCst)
        });
        for net in [&self.mac, &self.phone] {
            assert_eq!(net.sockets.load(SeqCst), 1);
            assert_eq!(net.workers.load(SeqCst), 1);
        }
    }

    pub(super) fn empty(&self) {
        until("each endpoint released its sockets and worker", || {
            [&self.mac, &self.phone].iter().all(|n| {
                !n.linked.load(SeqCst) && n.sockets.load(SeqCst) == 0 && n.workers.load(SeqCst) == 0
            })
        });
    }

    pub(super) fn round(&self, connection: &Connection, events: &Heard, n: usize) {
        use crate::events::Sink;
        let before = self.phone.submissions.load(SeqCst);
        let direct = self.phone.linked.load(SeqCst);
        let ping = connection
            .call_within("ping", json!({"line":n}), PATIENCE)
            .unwrap();
        assert_eq!(ping["version"], env!("CARGO_PKG_VERSION"));
        self.world.sink.emit("numbered_line", json!(n));
        let lines = || {
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|(event, _)| event == "numbered_line")
                .map(|(_, value)| value.as_u64().unwrap() as usize)
                .collect::<Vec<_>>()
        };
        until("the numbered reply", || lines().len() >= n);
        assert_eq!(lines(), (1..=n).collect::<Vec<_>>());
        if direct {
            assert!(self.phone.submissions.load(SeqCst) > before);
        }
    }

    pub(super) fn advance(&self) {
        self.mac.advance.store(11, SeqCst);
        self.world.hosting.tell(Event::Direct);
        self.phone.advance.store(11, SeqCst);
        self.world.opening.tell(Event::Direct);
    }
}

#[test]
fn lines_cross_both_cuts_failure_and_rejoin() {
    let pair = Pair::new();
    pair.mac.hold_offer.store(true, SeqCst);
    let (connection, events) = pair.world.open();
    pair.round(&connection, &events, 1);
    pair.mac.hold_offer.store(false, SeqCst);
    pair.world.hosting.tell(Event::Direct);
    pair.linked();
    pair.round(&connection, &events, 2);
    pair.phone.fail.store(true, SeqCst);
    pair.world.opening.tell(Event::Direct);
    pair.empty();
    pair.round(&connection, &events, 3);
    assert_eq!(pair.phone.probes.load(SeqCst), 1);
    pair.advance();
    pair.world.opening.check();
    pair.linked();
    pair.round(&connection, &events, 4);
    connection.close();
    pair.empty();
    until("the host detached", || {
        pair.world.hosting.attached().is_empty()
    });
}

#[test]
fn background_finishes_in_order_and_return_probes_before_rejoining() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    pair.round(&connection, &events, 1);
    pair.world.opening.tell(Event::Background);
    pair.empty();
    assert_eq!(pair.phone.failures.load(SeqCst), 0);
    for net in [&pair.phone, &pair.mac] {
        assert_eq!(net.finishes.load(SeqCst), 1);
    }
    pair.round(&connection, &events, 2);
    pair.advance();
    pair.world.opening.check();
    pair.linked();
    pair.round(&connection, &events, 3);
    connection.close();
    pair.empty();
}

#[test]
fn late_offer_cannot_start_a_dial() {
    let pair = Pair::new();
    pair.mac.hold_offer.store(true, SeqCst);
    let (connection, events) = pair.world.open();
    until("the listener", || pair.mac.sockets.load(SeqCst) == 1);
    pair.phone.advance.store(16, SeqCst);
    pair.world.opening.tell(Event::Direct);
    until("the ask expired", || pair.phone.failures.load(SeqCst) == 1);
    pair.mac.hold_offer.store(false, SeqCst);
    pair.world.hosting.tell(Event::Direct);
    until("the late offer was sent", || {
        pair.mac.offers.load(SeqCst) == 1
    });
    pair.round(&connection, &events, 1);
    assert_eq!(pair.phone.dials.load(SeqCst), 0);
    connection.close();
    pair.empty();
}

#[test]
fn network_change_retires_the_dial_before_its_proof() {
    let pair = Pair::new();
    pair.phone.hold_dial.store(true, SeqCst);
    let (connection, events) = pair.world.open();
    until("the dial reached TLS", || pair.phone.dialled.load(SeqCst));
    pair.world.opening.network_changed();
    until("the old dial retired", || {
        pair.phone.workers.load(SeqCst) == 0
    });
    pair.round(&connection, &events, 1);
    assert_eq!(pair.phone.asks.load(SeqCst), 1);
    pair.phone.hold_dial.store(false, SeqCst);
    pair.phone.wake.notify_one();
    assert!(pair.mac.proof_stop.lock().unwrap().is_none());
    pair.advance();
    pair.linked();
    assert_eq!(pair.phone.asks.load(SeqCst), 2);
    pair.round(&connection, &events, 2);
    connection.close();
}

#[test]
fn removal_after_proof_cancels_ready_and_both_workers() {
    let pair = Pair::new();
    pair.mac.hold_ready.store(true, SeqCst);
    let (connection, _) = pair.world.open();
    until("proof spent", || {
        pair.mac.proof_stop.lock().unwrap().is_some()
    });
    let stop = pair.mac.proof_stop.lock().unwrap().take().unwrap();
    *pair.world.hosting_account.devices.lock().unwrap() = listed(&[&pair.world.here]);
    pair.world.hosting.look();
    until("the removed client detached", || !connection.is_alive());
    assert!(*stop.borrow(), "removal must cancel the proved attempt");
    until("proof was cancelled before ready", || {
        pair.mac.workers.load(SeqCst) == 0
    });
    pair.mac.hold_ready.store(false, SeqCst);
    pair.mac.wake.notify_one();
    pair.empty();
    assert_eq!(pair.mac.submissions.load(SeqCst), 0);
    assert_eq!(pair.phone.submissions.load(SeqCst), 0);
}

#[test]
fn a_forced_end_discards_the_link_and_even_late_host_lines() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    pair.round(&connection, &events, 1);
    let (send, recv) = std::sync::mpsc::channel();
    pair.world.opening.tell(Event::SessionsForTest(send));
    let id = recv.recv_timeout(PATIENCE).unwrap()[0];
    pair.world.hosting.disconnect(pair.world.there.id);
    until("host detached", || pair.world.hosting.attached().is_empty());
    let sent = pair.mac.submissions.load(SeqCst);
    pair.world
        .hosting
        .tell(Event::HostLine(id, r#"{"event":"late"}"#.into()));
    pair.world.hosting.pace_for_test(80);
    pair.empty();
    assert_eq!(pair.mac.submissions.load(SeqCst), sent);
    until("closed", || !connection.is_alive());
}

#[test]
fn authority_counts_sleep_and_only_the_link_expires() {
    for host in [true, false] {
        let pair = Pair::new();
        let (connection, events) = pair.world.open();
        pair.linked();
        let (account, client) = if host {
            (&pair.world.hosting_account, &pair.world.hosting)
        } else {
            (&pair.world.opening_account, &pair.world.opening)
        };
        *account.authority.lock().unwrap() = Duration::from_secs(599);
        pair.round(&connection, &events, 1);
        *account.authority.lock().unwrap() = Duration::from_secs(600);
        client.tell(Event::Direct);
        pair.empty();
        pair.round(&connection, &events, 2);
        connection.close();
    }
}

#[test]
fn losing_either_relay_releases_the_link() {
    for host in [true, false] {
        let pair = Pair::new();
        let (connection, events) = pair.world.open();
        pair.linked();
        pair.round(&connection, &events, 1);
        let world = &pair.world;
        world
            ._broker
            .drop_socket(if host { world.here.id } else { world.there.id });
        pair.empty();
        if host {
            pair.round(&connection, &events, 2);
        } else {
            until("the phone reported an interruption", || {
                !connection.is_alive()
            });
            until("the phone reconnected", || {
                world.opening.standing() == Standing::Connected
            });
            let (next, heard) = world.open();
            pair.round(&next, &heard, 1);
            next.close();
            pair.empty();
        }
    }
}

#[test]
fn no_capability_by_default_and_no_network_work_with_an_ordinary_peer() {
    for (phone, mac) in [(false, false), (true, false), (false, true)] {
        let world = desktops();
        world.host();
        let net = TestNetwork::default();
        if phone {
            world.opening.tell(Event::DirectForTest {
                host: false,
                network: net.clone(),
            });
        }
        if mac {
            world.hosting.tell(Event::DirectForTest {
                host: true,
                network: net.clone(),
            });
        }
        let connection = Connection::unopened(Box::new(|_, _| {}));
        connection.reopen_carried(world.opening.open(world.here.id).unwrap());
        let reply = connection.hello(json!({"client":"regular","label":"opening","protocol":[RANGE.oldest,RANGE.newest],"can":["frameRepair"]}),PATIENCE).unwrap();
        assert_eq!(chord_link::protocol::can(&reply, "directPath"), mac);
        connection
            .call_within("ping", Value::Null, PATIENCE)
            .unwrap();
        assert_eq!(net.addresses.load(SeqCst), 0);
        assert_eq!(net.listens.load(SeqCst), 0);
        assert_eq!(net.dials.load(SeqCst), 0);
        assert_eq!(net.permissions.load(SeqCst), 0);
        connection.close();
    }
}

#[test]
fn the_dial_deadline_retires_a_worker_waiting_to_show_proof() {
    let pair = Pair::new();
    pair.phone.hold_dial.store(true, SeqCst);
    let (connection, events) = pair.world.open();
    until("the pinned handshake", || pair.phone.dialled.load(SeqCst));
    pair.phone.advance.store(15, SeqCst);
    pair.world.opening.tell(Event::Direct);
    until("the dial was retired", || {
        pair.phone.failures.load(SeqCst) == 1
    });
    pair.phone.hold_dial.store(false, SeqCst);
    pair.phone.wake.notify_one();
    assert!(!pair.phone.linked.load(SeqCst));
    pair.round(&connection, &events, 1);
    connection.close();
    pair.empty();
    assert!(pair.mac.proof_stop.lock().unwrap().is_none());
}

#[test]
fn a_device_list_read_does_not_hold_up_either_direction() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    let _hold = pair.world.account_gate.hold();
    pair.world.hosting.look();
    until("the read started", || pair.world.account_gate.entered());
    pair.round(&connection, &events, 1);
    pair.linked();
    connection.close();
    pair.empty();
}

#[test]
fn a_link_cannot_outlive_authority_during_a_blocked_read() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    let held = pair.world.account_gate.hold();
    pair.world.hosting.look();
    until("account read blocked", || pair.world.account_gate.entered());
    *pair.world.hosting_account.authority.lock().unwrap() = Duration::from_secs(600);
    let worker = std::thread::spawn({
        let connection = connection.clone();
        move || connection.call_within("ping", Value::Null, PATIENCE)
    });
    until("the worker closes before the account answers", || {
        pair.mac.workers.load(SeqCst) == 0
    });
    drop(held);
    worker.join().unwrap().unwrap();
    pair.empty();
    pair.round(&connection, &events, 1);
    connection.close();
}

#[test]
fn link_traffic_does_not_spend_relay_turns() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    for client in [&pair.world.hosting, &pair.world.opening] {
        client.pace_for_test(0);
    }
    let before = pair.mac.submissions.load(SeqCst);
    pair.round(&connection, &events, 1);
    assert!(pair.mac.submissions.load(SeqCst) > before);
    for client in [&pair.world.hosting, &pair.world.opening] {
        client.pace_for_test(80);
    }
    connection.close();
    pair.empty();
}

#[test]
fn renewal_can_wait_for_a_token_while_a_link_moves_lines() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    let gate = &pair.world.opening_account.token_gate;
    let hold = gate.hold();
    pair.world.opening.tell(Event::RenewForTest);
    until("the token read", || gate.entered());
    pair.round(&connection, &events, 1);
    pair.linked();
    drop(hold);
    pair.round(&connection, &events, 2);
    connection.close();
    pair.empty();
}

#[test]
fn locking_retires_the_link_and_unlocking_selects_the_same_session() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    pair.world.opening.tell(Event::Locked(true));
    pair.empty();
    pair.round(&connection, &events, 1);
    pair.advance();
    pair.world.opening.tell(Event::Locked(false));
    pair.linked();
    pair.round(&connection, &events, 2);
    connection.close();
    pair.empty();
}

#[cfg(target_os = "macos")]
#[test]
fn a_conversation_opened_during_an_authority_refresh_still_asks() {
    use chord_link::account_crypto::wire::Platform;
    use chord_link::relay::direct::driver::Setup;

    let world = desktops_with(None, |devices| {
        devices.devices[0].platform = Platform::Macos;
        devices.devices[1].platform = Platform::Android;
    });
    world.hosting.enable_direct();
    let (read, reads) = std::sync::mpsc::channel();
    world.opening.tell(Event::EnableDirect(Setup::phone(
        move || {
            let _ = read.send(());
            None
        },
        |_| unreachable!(),
    )));
    world.host();
    let connection = Connection::unopened(Box::new(|_, _| {}));
    connection.reopen_carried(world.opening.open(world.here.id).unwrap());
    let hello = connection
        .hello(
            json!({
                "label": "phone", "phoneList": true, "can": ["frameRepair", "onScreen"],
                "protocol": [RANGE.oldest, RANGE.newest]
            }),
            PATIENCE,
        )
        .unwrap();
    assert!(chord_link::protocol::can(&hello, "directPath"));
    assert!(chord_link::protocol::can(&hello, "frameRepair"));

    *world.opening_account.authority.lock().unwrap() = Duration::from_secs(600);
    world.opening.tell(Event::Viewing(Some(world.here.id)));
    // A round trip puts the selection behind us before the account answers.
    connection.call_within("ping", json!({}), PATIENCE).unwrap();
    assert!(reads.try_recv().is_err());
    world.opening.look();
    reads
        .recv_timeout(PATIENCE)
        .expect("a fresh read permits the pending ask");
    for (folder, role) in [("here", "direct-host"), ("there", "direct-phone")] {
        let path = world
            ._scratch
            .path()
            .join(folder)
            .join("remote/relay-events.log");
        until("both journals explain the negotiation", || {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let has = |category: &str| {
                text.lines().any(|line| {
                    line.split_once(' ')
                        .is_some_and(|(_, word)| word == category)
                })
            };
            has(role)
                && has("direct-hello")
                && has("direct-negotiated")
                && (folder == "here" || (has("direct-viewing") && has("direct-authority")))
        });
    }
    connection.close();
}

#[test]
fn an_unresponsive_relay_after_leaving_a_conversation_keeps_the_session() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    pair.round(&connection, &events, 1);
    pair.world.opening.tell(Event::Viewing(None));
    pair.empty();
    let opening = connection.opening();
    // The broker still accepts publications and answers its own checks.
    // Only a new subscription can carry the reply to this phone.
    pair.world._broker.lose_data(pair.world.there.id);
    pair.round(&connection, &events, 2);
    assert_eq!(connection.opening(), opening);
    assert_eq!(pair.phone.failures.load(SeqCst), 0);
    connection.close();
}
