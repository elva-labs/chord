use super::direct::Pair;
use super::*;
use crate::relay_host::test_support::{id, removal};
use chord_link::relay::direct::driver::TestNetwork;
use std::sync::atomic::Ordering::SeqCst;

/// The relay goes away, `event` comes meanwhile, and the relay is back.
fn away(pair: &Pair, host: bool, event: impl Fn(&RelayClient)) {
    let world = &pair.world;
    let (account, client, id) = if host {
        (&world.hosting_account, &world.hosting, world.here.id)
    } else {
        (&world.opening_account, &world.opening, world.there.id)
    };
    *account.state.lock().unwrap() = RelayState::Off;
    world._broker.drop_socket(id);
    until("the relay is off", || {
        matches!(client.standing(), Standing::Off(..))
    });
    *account.state.lock().unwrap() = RelayState::On;
    event(client);
    until("the relay is back", || {
        client.standing() == Standing::Connected
    });
}

#[test]
fn a_phone_that_changed_network_without_a_relay_links_again() {
    let pair = Pair::new();
    // Joining has one second to collect outstanding relay receipts. Keep
    // the ready message behind the receipts so this tests the network
    // change independently of how quickly the broker threads run.
    let link = |attempt| {
        pair.mac.hold_ready.store(true, SeqCst);
        let (connection, events) = pair.world.open();
        let turns = &pair.world.opening_account.turns;
        let before = turns.load(SeqCst);
        until("the phone asked", || {
            assert!(turns.load(SeqCst) - before < 1000, "the runner spins");
            pair.phone.asks.load(SeqCst) >= attempt
        });
        until("the Mac listened", || {
            pair.mac.listens.load(SeqCst) >= attempt
        });
        until("the phone dialled the offer", || {
            pair.phone.dials.load(SeqCst) >= attempt
        });
        until("the Mac received the proof", || {
            pair.mac.proof_stop.lock().unwrap().take().is_some()
        });
        // Each end sent its greeting and one direct record (ask or offer).
        until("both greetings and direct records confirmed", || {
            pair.mac.confirmed.load(SeqCst) >= 2 && pair.phone.confirmed.load(SeqCst) >= 2
        });
        pair.mac.hold_ready.store(false, SeqCst);
        pair.mac.wake.notify_one();
        pair.linked();
        pair.round(&connection, &events, 1);
        connection
    };
    let first = link(1);
    away(&pair, false, |c| c.network_changed());
    drop(first);
    pair.empty();
    pair.advance();
    let _second = link(2);
}

#[test]
fn a_mac_that_woke_without_a_relay_answers_an_ask() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    away(&pair, true, |c| c.woke());
    pair.round(&connection, &events, 1);
    let listens = pair.mac.listens.load(SeqCst);
    pair.advance();
    pair.world.opening.check();
    until("the phone asked", || pair.phone.asks.load(SeqCst) == 2);
    pair.round(&connection, &events, 2);
    pair.round(&connection, &events, 3);
    assert_eq!(pair.mac.listens.load(SeqCst), listens + 1);
    pair.linked();
}

#[test]
fn a_phone_in_front_again_without_a_relay_links_again() {
    let pair = Pair::new();
    let (first, _) = pair.world.open();
    pair.linked();
    pair.world.opening.tell(Event::Background);
    pair.empty();
    away(&pair, false, |c| c.check());
    drop(first);
    pair.advance();
    let (connection, events) = pair.world.open();
    pair.round(&connection, &events, 1);
    pair.linked();
}

fn with_second_phone() -> (Desktops, RelayClient) {
    let third = machine(0x77, &ask(1));
    let world = desktops_beside(Some(&third));
    world.host();
    let reading = Arc::new(fake(
        &third,
        "host-token",
        world._broker.port,
        RelayState::On,
        world.devices.clone(),
    ));
    let other = RelayClient::start(
        reading,
        vec![Carrier::PlainTcp],
        map_path(&world._scratch.path().join("third")),
        super::removals_path(&world._scratch.path().join("third")),
        Arc::new(|| {}),
    );
    until("the other phone hears the host", || {
        other
            .heard()
            .get(&world.here.id)
            .is_some_and(|h| h.openable && h.online)
    });
    (world, other)
}

fn two_phones(direct: usize) -> (usize, usize) {
    let (world, other) = with_second_phone();
    if direct > 0 {
        let mac = TestNetwork::default();
        // Both sessions stay on the relay.
        mac.hold_offer.store(true, SeqCst);
        world.hosting.tell(Event::DirectForTest {
            host: true,
            network: mac,
        });
        for client in [&world.opening, &other].into_iter().take(direct) {
            client.tell(Event::DirectForTest {
                host: false,
                network: TestNetwork::default(),
            });
        }
    }
    let (_a, first) = world.open();
    let (_b, second) = world.open_from(&other, "phone-two");
    use crate::events::Sink;
    let mut seed = 7u64;
    for n in 0..24 {
        let noise: String = (0..100_000)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                char::from(b'0' + (seed >> 58) as u8)
            })
            .collect();
        world.sink.emit("bulk", json!({ "n": n, "noise": noise }));
    }
    let count = |heard: &Heard| {
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|(e, _)| e == "bulk")
            .count()
    };
    until("one phone has most of it", || {
        count(&first).max(count(&second)) >= 18
    });
    let seen = (count(&first), count(&second));
    other.stop();
    seen
}

#[test]
fn two_phones_share_the_relay() {
    let today = two_phones(0);
    let owned = two_phones(2);
    println!("today {today:?}, with one queue each {owned:?}");
    assert!(today.0.min(today.1) >= 12);
    assert!(owned.0.min(owned.1) >= 12, "{owned:?}");
}

#[test]
fn a_second_phone_does_not_take_the_link() {
    let (world, other) = with_second_phone();
    let nets = [
        TestNetwork::default(),
        TestNetwork::default(),
        TestNetwork::default(),
    ];
    for (i, client) in [&world.hosting, &world.opening, &other]
        .into_iter()
        .enumerate()
    {
        client.tell(Event::DirectForTest {
            host: i == 0,
            network: nets[i].clone(),
        });
    }
    let (_a, _) = world.open();
    until("the first phone linked", || {
        nets[0].linked.load(SeqCst) && nets[1].linked.load(SeqCst)
    });
    nets[0].advance.store(11, SeqCst);
    world.hosting.tell(Event::Direct);
    let (b, _) = world.open_from(&other, "phone-two");
    until("the second phone asked", || nets[2].asks.load(SeqCst) == 1);
    for _ in 0..5 {
        b.call_within("ping", Value::Null, PATIENCE).unwrap();
    }
    assert_eq!(nets[0].listens.load(SeqCst), 1);
    assert!(nets[1].linked.load(SeqCst));
    other.stop();
}

#[test]
fn a_direct_phone_shares_the_relay_with_an_ordinary_one() {
    let (direct, ordinary) = two_phones(1);
    println!("direct {direct}, ordinary {ordinary}");
    assert!(direct.min(ordinary) >= 12, "{direct} beside {ordinary}");
}

/// Saves a removal, or leaves the account, on one end while lines cross
/// at a random moment from the open on. Nothing may be submitted after.
fn cut_off(host: bool, leave: bool, seed: u64) {
    use crate::events::Sink;
    use chord_link::account_store::{keychain::MemoryKeychain, AccountStore};
    let mut state = seed | 1;
    for round in 0..3 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let pair = Pair::new();
        let world = &pair.world;
        let (connection, _events) = world.open();
        if round != 0 {
            pair.linked();
        }
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (net, account, local, peer) = if host {
            (
                &pair.mac,
                &world.hosting_account,
                &world.here,
                world.there.id,
            )
        } else {
            (
                &pair.phone,
                &world.opening_account,
                &world.there,
                world.here.id,
            )
        };
        let (sink, stopped) = (&world.sink, &stop);
        std::thread::scope(|s| {
            s.spawn({
                let connection = connection.clone();
                move || {
                    let mut n = 0;
                    let deadline = Instant::now() + PATIENCE;
                    while !stopped.load(SeqCst) && Instant::now() < deadline {
                        n += 1;
                        sink.emit("line", json!([n, "x".repeat(2000)]));
                        let _ = connection.call_within(
                            "ping",
                            json!({ "n": n }),
                            Duration::from_millis(200),
                        );
                    }
                }
            });
            if round != 0 {
                let target = net.submissions.load(SeqCst) + 1 + ((state >> 40) % 8) as usize;
                until("traffic on the link", || {
                    net.submissions.load(SeqCst) >= target
                });
            }
            if leave {
                let store = AccountStore::new(MemoryKeychain::default(), world._scratch.path());
                store.enter(&account_id()).unwrap();
                store.watch_access(&account.access.lock().unwrap().upgrade().unwrap());
                store.enter(&Id::from([0x5a; 16])).unwrap();
            } else {
                save_removal(world, account, local, peer);
            }
            let sent = net.submissions.load(SeqCst);
            until("the cut end released its link", || {
                !net.linked.load(SeqCst)
                    && net.sockets.load(SeqCst) == 0
                    && net.workers.load(SeqCst) == 0
            });
            stop.store(true, SeqCst);
            assert_eq!(
                net.submissions.load(SeqCst),
                sent,
                "round {round}: sent after the cut"
            );
        });
        pair.empty();
    }
}

fn account_id() -> Id {
    account()
}

#[test]
fn a_saved_removal_on_the_mac_ends_the_link_at_any_moment() {
    cut_off(true, false, 11);
}
#[test]
fn a_saved_removal_on_the_phone_ends_the_link_at_any_moment() {
    cut_off(false, false, 12);
}
#[test]
fn another_identity_on_the_mac_ends_the_link_at_any_moment() {
    cut_off(true, true, 13);
}
#[test]
fn another_identity_on_the_phone_ends_the_link_at_any_moment() {
    cut_off(false, true, 14);
}

#[test]
fn sleep_offline_and_a_check_with_both_drivers_allow_new_links() {
    let pair = Pair::new();
    pair.world.hosting.tell(Event::DirectForTest {
        host: false,
        network: TestNetwork::default(),
    });
    let (connection, events) = pair.world.open();
    pair.linked();
    away(&pair, true, |c| {
        c.going_to_sleep(PATIENCE);
        c.woke();
    });
    pair.empty();
    pair.advance();
    pair.world.opening.check();
    pair.linked();
    pair.round(&connection, &events, 1);

    let listens = pair.mac.listens.load(SeqCst);
    pair.world.hosting.check();
    pair.world.opening.check();
    pair.round(&connection, &events, 2);
    pair.linked();
    assert_eq!(pair.mac.listens.load(SeqCst), listens);
    connection.close();
    pair.empty();
}

/// The phone has a driver in both cases. An older Mac uses the relay alone.
fn devices(link: bool) -> Pair {
    let pair = if link {
        Pair::new()
    } else {
        let world = desktops();
        world.host();
        let phone = TestNetwork::default();
        world.opening.tell(Event::DirectForTest {
            host: false,
            network: phone.clone(),
        });
        Pair {
            world,
            mac: TestNetwork::default(),
            phone,
        }
    };
    for client in [&pair.world.opening, &pair.world.hosting] {
        client.tell(Event::EndDiscoveryForTest);
        barrier(client);
    }
    pair
}

fn barrier(client: &RelayClient) {
    let (send, wait) = std::sync::mpsc::channel();
    client.tell(Event::SessionsForTest(send));
    wait.recv_timeout(PATIENCE).unwrap();
}

fn end_old_socket(world: &Desktops) {
    world._broker.drop_socket(world.there.id);
    until("the runner heard the old connection end", || {
        let (send, wait) = std::sync::mpsc::channel();
        world.opening.tell(Event::OldEndedForTest(send));
        wait.recv_timeout(PATIENCE).unwrap()
    });
}

fn outlives(link: bool, event: impl Fn(&RelayClient)) {
    let pair = devices(link);
    let world = &pair.world;
    let (connection, _) = world.open();
    if link {
        pair.linked();
    }
    let gate = &world.opening_account.token_gate;
    let hold = gate.hold();
    event(&world.opening);
    until("the token read", || gate.entered());
    end_old_socket(world);
    world.opening.check();
    world.opening.tell(Event::ExpireCheckForTest);
    world.opening.tell(Event::Poll);
    let (reply, result) = std::sync::mpsc::channel();
    world.opening.tell(Event::Open(world.here.id, reply, None));
    barrier(&world.opening);
    assert!(matches!(
        result.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    drop(hold);
    let _extra = result.recv_timeout(PATIENCE).unwrap().unwrap();
    connection
        .call_within("ping", Value::Null, PATIENCE)
        .unwrap();
    connection.close();
}

#[test]
fn removal_cuts_a_linked_session_before_renewal_can_finish() {
    for mac in [false, true] {
        let pair = devices(true);
        let world = &pair.world;
        let (connection, _) = world.open();
        pair.linked();
        let hold = world.opening_account.token_gate.hold();
        world.opening.network_changed();
        until("renewal awaiting credentials", || {
            world.opening_account.token_gate.entered()
        });
        end_old_socket(world);
        if mac {
            save_removal(world, &world.hosting_account, &world.here, world.there.id);
            until("the host detached", || world.hosting.attached().is_empty());
        } else {
            save_removal(world, &world.opening_account, &world.there, world.here.id);
            until("the phone let go", || !connection.is_alive());
        }
        drop(hold);
    }
}

#[test]
fn an_idle_phone_outlives_a_long_renewal_with_its_old_socket_gone() {
    let pair = devices(true);
    let world = &pair.world;
    let (connection, events) = world.open();
    pair.linked();
    let gate = &world.opening_account.token_gate;
    let hold = gate.hold();
    world.opening.network_changed();
    until("renewal awaiting credentials", || gate.entered());
    end_old_socket(world);
    until("failure probe", || pair.phone.probes.load(SeqCst) == 1);
    let (reply, count) = std::sync::mpsc::channel();
    world
        .opening
        .tell(Event::DrainForTest(Duration::from_secs(50), reply));
    assert_eq!(count.recv_timeout(PATIENCE).unwrap(), 1);
    drop(hold);
    pair.round(&connection, &events, 1);
    connection.close();
}

#[test]
fn a_successful_phone_renewal_starts_the_reply_clock_without_a_mac_announcement() {
    let pair = devices(true);
    let world = &pair.world;
    let (connection, _) = world.open();
    pair.linked();
    world._broker.deafen(world.here.id);
    let gate = &world.opening_account.token_gate;
    let hold = gate.hold();
    world.opening.network_changed();
    until("renewal awaiting credentials", || gate.entered());
    until("failure probe", || pair.phone.probes.load(SeqCst) == 1);
    drop(hold);
    let journal = world._scratch.path().join("there/remote/relay-events.log");
    until("the phone renewed", || {
        std::fs::read_to_string(&journal).is_ok_and(|log| log.contains("renewed"))
    });
    let (reply, count) = std::sync::mpsc::channel();
    world.opening.tell(Event::DrainForTest(PROBE_WAIT, reply));
    assert_eq!(count.recv_timeout(PATIENCE).unwrap(), 0);
    until("the unanswered session ended", || !connection.is_alive());
}

#[test]
fn a_linked_session_outlives_a_slow_renewal_at_either_end() {
    use crate::events::Sink;
    for mac in [true, false] {
        let pair = devices(true);
        let world = &pair.world;
        let (connection, events) = world.open();
        pair.linked();
        let (client, api, id) = if mac {
            (&world.hosting, &world.hosting_account, world.here.id)
        } else {
            (&world.opening, &world.opening_account, world.there.id)
        };
        let hold = api.token_gate.hold();
        world._broker.deafen(id);
        client.network_changed();
        until("renewal awaiting credentials", || api.token_gate.entered());
        until("the phone's failure probe", || {
            pair.phone.probes.load(SeqCst) == 1
        });
        barrier(&world.opening);

        let traffic = |device| {
            let sent = world._broker.limit(device);
            move || {
                sent.lock()
                    .unwrap()
                    .frames
                    .iter()
                    .any(|&(n, _)| n < 1 << 63)
            }
        };
        let phone_sent = traffic(world.there.id);
        let waiting = connection.clone();
        let call = std::thread::spawn(move || waiting.call_within("ping", Value::Null, PATIENCE));
        until("the phone published data", phone_sent);
        let mac_sent = traffic(world.here.id);
        world.sink.emit("numbered_line", json!(1));
        until("the Mac published data", mac_sent);
        if !mac {
            end_old_socket(world);
        }
        // The Mac has output outstanding. Only its own pending renewal
        // can defer its silence clock.
        for runner in [&world.hosting, &world.opening] {
            let (reply, count) = std::sync::mpsc::channel();
            let gap = if mac { 50 } else { 25 };
            runner.tell(Event::DrainForTest(Duration::from_secs(gap), reply));
            assert_eq!(count.recv_timeout(PATIENCE).unwrap(), 1);
        }
        drop(hold);
        call.join().unwrap().unwrap();
        pair.round(&connection, &events, 2);
        connection.close();
    }
}

#[test]
fn round11_sessions_outlive_a_network_change() {
    for linked in [false, true] {
        outlives(linked, |c| c.network_changed());
    }
}

#[test]
fn round11_sessions_outlive_a_wake() {
    for linked in [false, true] {
        outlives(linked, |c| c.woke());
    }
}

#[test]
fn round11_failed_wake_reconnects_only_if_the_old_socket_ended() {
    for lost in [false, true] {
        let pair = devices(false);
        let world = &pair.world;
        let (connection, _) = world.open();
        let api = &world.opening_account;
        let hold = api.token_gate.hold();
        world.opening.woke();
        until("preparing renewal", || api.token_gate.entered());
        if lost {
            end_old_socket(world);
        }
        api.fail_token.store(true, SeqCst);
        drop(hold);
        let path = world._scratch.path().join("there/remote/relay-events.log");
        until("failed renewal", || {
            std::fs::read_to_string(&path).is_ok_and(|log| log.contains("renewal-failed"))
        });
        let live = if lost {
            until("new broker connection", || {
                !connection.is_alive() && world.opening.standing() == Standing::Connected
            });
            world.open().0
        } else {
            connection
        };
        live.call_within("ping", Value::Null, PATIENCE).unwrap();
        live.close();
    }
}

#[test]
fn switching_before_the_first_offer_waits_then_links_without_another_view() {
    let pair = Pair::new();
    pair.mac.hold_offer.store(true, SeqCst);
    let (connection, events) = pair.world.open();
    until("the first listener", || pair.mac.sockets.load(SeqCst) == 1);
    for _ in 0..3 {
        pair.world.opening.tell(Event::Viewing(None));
        pair.world
            .opening
            .tell(Event::Viewing(Some(pair.world.here.id)));
    }
    pair.round(&connection, &events, 1);
    assert_eq!(pair.phone.asks.load(SeqCst), 1);
    pair.mac.hold_offer.store(false, SeqCst);
    pair.world.hosting.tell(Event::Direct);
    until("the stale offer", || pair.mac.offers.load(SeqCst) == 1);
    pair.round(&connection, &events, 2);
    assert_eq!(pair.phone.dials.load(SeqCst), 0);

    pair.advance();
    pair.linked();
    assert_eq!(pair.phone.asks.load(SeqCst), 2);
    pair.round(&connection, &events, 3);
    connection.close();
}

#[test]
fn round11_another_conversation_on_the_same_mac_gets_a_link() {
    let pair = Pair::new();
    let (connection, events) = pair.world.open();
    pair.linked();
    pair.advance();
    pair.world.opening.tell(Event::Viewing(None));
    pair.world
        .opening
        .tell(Event::Viewing(Some(pair.world.here.id)));
    until("another ask", || pair.phone.asks.load(SeqCst) >= 2);
    pair.linked();
    pair.round(&connection, &events, 1);
    connection.close();
}

fn removal_of_a_third(world: &Desktops) -> chord_link::account_crypto::wire::RemovalHead {
    use crate::account_crypto::removals::statement_hash;
    let gone = removal(&world.there, &id(0x77));
    let head = gone.head(statement_hash(&account(), &gone));
    for of in [&world.hosting_account, &world.opening_account] {
        of.later.lock().unwrap().push(gone.clone());
        of.devices.lock().unwrap().removals = head;
    }
    head
}

#[test]
fn round11_a_look_tells_of_a_removal_even_when_a_read_is_in_progress() {
    for overlap in [false, true] {
        let pair = devices(false);
        let world = &pair.world;
        let gate = &world.opening_account.labels_gate;
        let hold = overlap.then(|| gate.hold());
        if overlap {
            world.opening.look();
            until("the earlier list and log were read", || gate.entered());
        }
        let head = removal_of_a_third(world);
        let path = super::removals_path(&world._scratch.path().join("here"));
        world.opening.look();
        barrier(&world.opening);
        drop(hold);
        until("the other device reads the removal", || {
            crate::relay_host::load_removals(&path, &account())
                .is_some_and(|k| k.log.head() == head)
        });
    }
}

#[test]
fn round11_a_newer_head_is_not_withheld_by_an_earlier_read() {
    let pair = devices(true);
    let world = &pair.world;
    let (connection, _) = world.open();
    pair.linked();
    let gate = &world.hosting_account.labels_gate;
    let hold = gate.hold();
    world.hosting.look();
    until("the host has the earlier list and log", || gate.entered());
    let head = removal_of_a_third(world);
    let path = super::removals_path(&world._scratch.path().join("here"));
    world.opening.look();
    until("the new head is pending", || {
        crate::relay_host::load_removals(&path, &account())
            .is_some_and(|k| k.wanted.get(&world.there.id) == Some(&head))
    });
    drop(hold);
    until("the next read includes the head", || {
        crate::relay_host::load_removals(&path, &account()).is_some_and(|k| k.log.head() == head)
    });
    connection
        .call_within("ping", Value::Null, PATIENCE)
        .unwrap();
    connection.close();
}

#[test]
fn round11_an_open_waits_for_the_read_with_direct_on() {
    let pair = devices(true);
    let world = &pair.world;
    let hold = world.account_gate.hold();
    removal_of_a_third(world);
    world.opening.look();
    until("the read for the head", || world.account_gate.entered());
    let (answer, answered) = std::sync::mpsc::channel();
    world
        .hosting
        .tell(Event::Open(world.there.id, answer, None));
    barrier(&world.hosting);
    assert!(matches!(
        answered.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    drop(hold);
    // The other device does not host.
    let why = answered.recv_timeout(PATIENCE).unwrap().err().unwrap();
    assert_eq!(why, "the machine does not let this one open it");
}

#[test]
fn slow_return_keeps_the_session_and_direct_link() {
    let pair = Pair::new();
    let w = &pair.world;
    let (connection, events) = w.open();
    pair.linked();
    let gate = &w.opening_account.token_gate;
    let held = gate.hold();
    let path = w._scratch.path().join("there/remote/relay-events.log");
    w._broker.latency(w.there.id, Duration::from_millis(1500));
    w.opening.tell(Event::Resume);
    until("a slow broker answers while preparing credentials", || {
        assert!(connection.is_alive());
        gate.entered()
            && std::fs::read_to_string(&path).is_ok_and(|log| log.contains("check-answered"))
    });
    drop(held);
    pair.round(&connection, &events, 1);
    pair.linked();
    let log = std::fs::read_to_string(path).unwrap();
    assert!(!log.contains("renewed ") && !log.contains("dropped "));
}
