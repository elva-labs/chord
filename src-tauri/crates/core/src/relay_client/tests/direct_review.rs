use super::direct::Pair;
use super::*;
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
    let (first, _) = pair.world.open();
    pair.linked();
    away(&pair, false, |c| c.network_changed());
    drop(first);
    pair.empty();
    pair.advance();
    let (connection, events) = pair.world.open();
    pair.round(&connection, &events, 1);
    let turns = &pair.world.opening_account.turns;
    let before = turns.load(SeqCst);
    until("the new ask", || {
        assert!(turns.load(SeqCst) - before < 1000, "the runner spins");
        pair.phone.asks.load(SeqCst) >= 2
    });
    pair.linked();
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
