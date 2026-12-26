use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::world::{value_of, Machine, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_api::{self, fake::machine};
use crate::account_store::{keychain::MemoryKeychain, AccountStore};
use crate::account_sync::engine::DEBOUNCE_MS;
use crate::account_sync::run::{stops, FEED_EVERY_MS, FIRST_BACKOFF_MS, FOCUS_EVERY_MS};
use crate::account_sync::{Choice, Engine, Error, Runner, Status, Time};
use crate::scratch::Scratch;
use crate::settings;

/// A clock the test moves.
#[derive(Default)]
struct Clock(AtomicU64);

impl Clock {
    fn at(ms: u64) -> Arc<Clock> {
        Arc::new(Clock(AtomicU64::new(ms)))
    }

    fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Time for Clock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Waits for `holds`, failing the test after half a minute.
fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..3_000 {
        if holds() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never {what}");
}

/// Every attempt of the next read fails.
fn unreachable(world: &World) {
    for _ in 0..account_api::ATTEMPTS {
        world.fake.fail();
    }
}

fn runner(world: &World, machine: &Machine, clock: &Arc<Clock>) -> Runner {
    let engine = world.engine(
        &machine.home,
        &machine.store,
        &machine.settings,
        machine.device,
    );
    let runner = Runner::start(Arc::new(engine), clock.clone()).unwrap();
    runner.listen(&machine.settings);
    runner
}

fn running(runner: &Runner) {
    until("running", || runner.status() == Status::Running);
}

/// Waits for the runner to end a pass after `poke`.
fn pass(runner: &Runner, poke: impl FnOnce()) {
    let passes = runner.passes();
    poke();
    until("a pass", || runner.passes() > passes);
}

#[test]
fn the_runner_sets_up_and_sends_a_change_once_its_debounce_has_passed() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    assert_eq!(world.version("look"), 1, "the first machine uploads");
    let puts = world.puts();
    a.set(json!({"palette": "rose"}));
    until("stamped", || {
        a.state()
            .mirror("look", "main")
            .is_some_and(|mirror| mirror.pending.contains("palette"))
    });
    assert_eq!(world.puts(), puts, "not before the debounce");
    clock.advance(DEBOUNCE_MS);
    runner.wake();
    until("written", || {
        value_of(&world.held("look"), "palette") == json!("rose")
    });
}

#[test]
fn the_feed_is_read_on_focus_at_most_so_often_and_regularly() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    let b = world.machine(3).started(T0);
    b.change(json!({"look": "terminal"}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    // The feed was read in the pass that started the runner.
    runner.focused(clock.now());
    pass(&runner, || runner.changed());
    assert_eq!(a.settings().look, "modern", "not read again so soon");
    clock.advance(FOCUS_EVERY_MS);
    runner.focused(clock.now());
    until("read on focus", || a.settings().look == "terminal");
    b.change(json!({"palette": "rose"}), T0 + 6_000);
    b.engine.flush(T0 + 9_000, false).unwrap();
    clock.advance(FEED_EVERY_MS);
    runner.wake();
    until("read regularly", || a.settings().palette == "rose");
}

#[test]
fn a_failed_pass_is_tried_again_after_a_wait_that_grows() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    let b = world.machine(3).started(T0);
    b.change(json!({"palette": "rose"}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    unreachable(&world);
    clock.advance(FEED_EVERY_MS);
    runner.wake();
    let first = clock.now() + FIRST_BACKOFF_MS;
    until(
        "waiting",
        || matches!(runner.status(), Status::Waiting { until, .. } if until == first),
    );
    unreachable(&world);
    clock.advance(FIRST_BACKOFF_MS);
    runner.wake();
    let second = clock.now() + 2 * FIRST_BACKOFF_MS;
    until(
        "waiting longer",
        || matches!(runner.status(), Status::Waiting { until, .. } if until == second),
    );
    pass(&runner, || runner.focused(clock.now()));
    assert_eq!(a.settings().palette, "teal", "not before the wait is over");
    clock.advance(2 * FIRST_BACKOFF_MS);
    runner.wake();
    until("caught up", || a.settings().palette == "rose");
    running(&runner);
}

/// Hands out device 2's token, and answers of every refusal that the
/// session was replaced while the call was under way.
struct Replaced;

impl account_api::TokenSource for Replaced {
    fn access_token(&self) -> Result<zeroize::Zeroizing<String>, crate::account_signin::Error> {
        Ok(machine::access(2))
    }

    fn renew_access_token(
        &self,
        _stale: &str,
    ) -> Result<zeroize::Zeroizing<String>, crate::account_signin::Error> {
        Ok(machine::access(2))
    }

    fn refused_session(
        &self,
        _token: &str,
        _refusal: &account_api::Error,
    ) -> Result<bool, crate::account_signin::Error> {
        Ok(false)
    }
}

#[test]
fn a_pass_the_session_changed_under_runs_again_at_once() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let api = account_api::fake::api_with(&world.fake, Replaced);
    let engine = Engine::new(
        &a.home,
        id(1),
        a.store.clone(),
        Arc::new(api),
        a.settings.clone(),
    );
    let runner = Runner::start(Arc::new(engine), clock.clone()).unwrap();
    running(&runner);
    let b = world.machine(3).started(T0);
    b.change(json!({"palette": "rose"}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    world.fake.answer(401, &json!({"error": "signed_out"}));
    clock.advance(FOCUS_EVERY_MS);
    runner.focused(clock.now());
    until("read again with the clock still", || {
        a.settings().palette == "rose"
    });
    assert_eq!(runner.status(), Status::Running);
}

#[test]
fn the_runner_reaches_the_account_only_once_the_system_is_awake() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    let read = runner.last_synced();
    let b = world.machine(3).started(T0);
    b.change(json!({"palette": "rose"}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    assert!(a.store.sleeping(Duration::from_secs(5)));
    let puts = world.puts();

    a.set(json!({"look": "terminal"}));
    until("stamped", || {
        a.state()
            .mirror("look", "main")
            .is_some_and(|mirror| mirror.pending.contains("look"))
    });
    clock.advance(FEED_EVERY_MS + DEBOUNCE_MS);
    pass(&runner, || runner.focused(clock.now()));
    pass(&runner, || runner.wake());
    assert_eq!(runner.last_synced(), read, "the feed is not read");
    assert_eq!(world.puts(), puts, "nothing is written");
    assert_eq!(a.settings().palette, "teal");

    a.store.awake();
    runner.wake();
    until("caught up", || a.settings().palette == "rose");
    until("written", || {
        value_of(&world.held("look"), "look") == json!("terminal")
    });
    until("read", || runner.last_synced() > read);
}

#[test]
fn the_runner_finds_the_system_awake_without_being_woken() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    let read = runner.last_synced();
    let b = world.machine(3).started(T0);
    b.change(json!({"palette": "rose"}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    assert!(a.store.sleeping(Duration::from_secs(5)));
    clock.advance(FEED_EVERY_MS);
    pass(&runner, || runner.wake());
    assert_eq!(runner.last_synced(), read, "the feed is not read");

    a.store.awake();
    until("caught up", || a.settings().palette == "rose");
    running(&runner);
}

#[test]
fn the_runner_waits_for_the_users_choice() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber"}));
    let _a = a.started(T0);
    let b = world.machine(3);
    b.set(json!({"palette": "rose"}));
    let clock = Clock::at(T0);
    let runner = runner(&world, &b, &clock);
    until("choosing", || {
        runner.status()
            == Status::Choosing(crate::account_sync::Differences {
                kinds: vec!["look"],
                names: Vec::new(),
            })
    });
    runner
        .engine()
        .choose(
            Choice::Account,
            &crate::account_sync::Names::new("Laptop"),
            clock.now(),
        )
        .unwrap();
    runner.wake();
    running(&runner);
    assert_eq!(b.settings().palette, "amber");
}

#[test]
fn the_runner_stops_when_the_machine_is_removed_or_asked_to() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    let feed = world.server.state().feed.len() + 1;
    world.server.state().push_raw(json!({
        "type": "device", "feed": feed, "device_id": id(2), "removed": true
    }));
    clock.advance(FEED_EVERY_MS);
    runner.wake();
    until("stopped", || {
        runner.status() == Status::Stopped(Some(Error::Removed))
    });
    runner.stop();

    let b = world.machine(3);
    let runner = self::runner(&world, &b, &clock);
    running(&runner);
    runner.stop();
    assert_eq!(runner.status(), Status::Stopped(None));
}

#[test]
fn a_machine_without_the_accounts_keys_does_not_run() {
    let world = World::new();
    let home = Scratch::new("account-sync-keyless");
    let store = AccountStore::new(MemoryKeychain::default(), &crate::home::dir(&home));
    store.enter(&id(1)).unwrap();
    store
        .update(&id(1), |record| {
            record.set_tokens(machine::tokens(2));
            Ok(())
        })
        .unwrap();
    let settings = Arc::new(settings::Store::new(
        &home,
        Arc::new(crate::events::testing::Recorder::default()),
    ));
    let engine = Engine::new(
        &home,
        id(1),
        store,
        Arc::new(crate::account_api::fake::api_as(&world.fake, 2)),
        settings,
    );
    let error = Runner::start(Arc::new(engine), Clock::at(T0)).err();
    assert_eq!(error, Some(Error::KeysNotHeld));
}

#[test]
fn signing_out_removal_and_lost_keys_stop_it_and_the_rest_waits() {
    for error in [
        account_api::Error::NotSignedIn,
        account_api::Error::SignedOut,
        account_api::Error::Unauthorized,
        account_api::Error::SignedOutEverywhere,
        account_api::Error::DeviceRemoved,
        account_api::Error::NoKeys,
    ] {
        assert!(stops(&Error::Api(error.clone())), "{error:?}");
    }
    assert!(stops(&Error::KeysNotHeld));
    assert!(stops(&Error::Removed));
    for error in [
        account_api::Error::Unreachable("down".into()),
        account_api::Error::Server(503),
        account_api::Error::CursorExpired,
        account_api::Error::Conflict { current: None },
    ] {
        assert!(!stops(&Error::Api(error.clone())), "{error:?}");
    }
    assert!(!stops(&Error::KeepsChanging("look")));
}

#[test]
fn a_record_that_cannot_be_written_does_not_keep_the_feed_from_being_read() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    let version = world.version("look") + 1;
    let mut newer = world.record("look", "main", version, 4, &[]);
    newer.schema = 2;
    world.server.state().put_raw(newer);
    let b = world.machine(3).started(T0);
    b.change(json!({"chime": true}), T0 + 10);
    b.engine.flush(T0 + 5_000, false).unwrap();
    pass(&runner, || a.set(json!({"palette": "rose"})));
    clock.advance(DEBOUNCE_MS + 1);
    runner.wake();
    until("read", || a.settings().chime);
    until("told the look waits", || {
        matches!(
            runner.status(),
            Status::Waiting {
                error: Error::SchemaNewer("look"),
                ..
            }
        )
    });
}

#[test]
fn a_wait_the_server_asks_for_is_kept_whole() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    for _ in 0..account_api::ATTEMPTS {
        world
            .fake
            .answer(429, &json!({"error": "rate_limited", "retry_after": 3600}));
    }
    clock.advance(FEED_EVERY_MS);
    runner.wake();
    let until_at = clock.now() + 3_600_000;
    until(
        "waiting an hour",
        || matches!(runner.status(), Status::Waiting { until, .. } if until == until_at),
    );
}

#[test]
fn stopping_ends_the_reading_and_the_listening() {
    let world = World::new();
    let a = world.machine(2);
    let clock = Clock::at(T0);
    let runner = runner(&world, &a, &clock);
    running(&runner);
    assert_eq!(a.settings.listening(), 1);
    runner.stop();
    assert_eq!(runner.status(), Status::Stopped(None));
    assert_eq!(a.settings.listening(), 0, "no listener is left behind");
    let calls = world.server.state().calls.len();
    let engine = runner.engine();
    assert_eq!(engine.pull(T0).unwrap_err(), Error::Halted);
    a.set(json!({"palette": "rose"}));
    engine.note_local(T0).unwrap();
    assert_eq!(engine.flush(T0, true).unwrap_err(), Error::Halted);
    assert_eq!(
        world.server.state().calls.len(),
        calls,
        "nothing reached the account"
    );
    drop(runner);
    let again = Runner::start(engine_of(&world, &a), clock.clone()).unwrap();
    running(&again);
}

fn engine_of(world: &World, machine: &Machine) -> Arc<Engine> {
    Arc::new(world.engine(
        &machine.home,
        &machine.store,
        &machine.settings,
        machine.device,
    ))
}

#[derive(Clone, Copy, PartialEq)]
enum RetirementFault {
    Damaged,
    Conflict,
    Refused,
    Permanent,
    Disconnect,
}

fn sync_during_retirement(fault: RetirementFault, archived: bool) {
    use super::world::stamp;
    use crate::account_crypto::envelope::epoch_of;
    use crate::account_crypto::wire::{ErrorBody, ErrorCode};
    let world = World::new();
    let a = world.machine(2).started(T0);
    let kind = if archived { "session" } else { "work" };
    let fields = [
        (
            if archived { "home" } else { "device" },
            json!(id(2)),
            stamp(T0),
        ),
        ("snapshot", json!({"stream":id(9)}), stamp(T0)),
        ("movedSession", json!(archived), stamp(T0)),
    ];
    let mut record = world.record(kind, "bad", 1, 2, &fields);
    if fault == RetirementFault::Damaged {
        record.body = Some(vec![0u8; 60].into());
    }
    world.server.state().put_raw(record);
    let good = world.record(
        "work",
        "good",
        1,
        2,
        &[
            ("device", json!(id(2)), stamp(T0)),
            ("snapshot", json!({"stream":id(10)}), stamp(T0)),
        ],
    );
    world.server.state().put_raw(good);
    {
        let mut locked = a.engine.folder().lock().unwrap();
        locked
            .state
            .rest
            .insert("conversations".into(), json!({"bad":{"stream":id(9)}}));
        if archived {
            locked.state.archived_homes.insert("bad".into(), 1);
        }
        locked.save().unwrap();
    }
    let attempts = Arc::new(AtomicU64::new(0));
    let calls = attempts.clone();
    let fake = world.fake.clone();
    world.server.hook(move |sent| {
        if !sent.path().ends_with(&format!("/records/{kind}/bad"))
            || !sent.body.as_ref().is_some_and(|b| {
                serde_json::from_slice::<serde_json::Value>(b).unwrap()["deleted"] == true
            })
        {
            return;
        }
        let n = calls.fetch_add(1, Ordering::SeqCst);
        match fault {
            RetirementFault::Conflict if n == 0 => {
                fake.answer(409, &ErrorBody::new(ErrorCode::VersionConflict, ""));
            }
            RetirementFault::Permanent | RetirementFault::Refused
                if fault == RetirementFault::Permanent || n < 2 =>
            {
                fake.answer(400, &ErrorBody::new(ErrorCode::BadRequest, ""));
            }
            RetirementFault::Disconnect => {
                fake.fail();
            }
            _ => {}
        }
    });
    a.change(json!({"palette":"rose","chime":true}), T0 + 1);
    world.rotate();
    world.learn(&a);
    a.store
        .update(&id(1), |record| {
            record.set_rewrite(Some(2));
            Ok(())
        })
        .unwrap();
    let clock = Clock::at(T0 + DEBOUNCE_MS + 2);
    let run_once = || {
        let runner = runner(&world, &a, &clock);
        until("first pass", || runner.passes() > 0);
        assert_eq!(runner.status(), Status::Running);
        runner.stop();
    };
    run_once();
    assert_eq!(value_of(&world.held("look"), "palette"), json!("rose"));
    assert_eq!(value_of(&world.held("prefs"), "chime"), json!(true));
    assert_eq!(a.store.account(&id(1)).unwrap().unwrap().rewrite(), None);
    for other in ["look", "prefs", "hooks"] {
        let r = world.named(other, "main").unwrap();
        assert_eq!(epoch_of(r.body.as_ref().unwrap().as_slice()).unwrap(), 2);
    }
    assert!(!world.named(kind, "bad").unwrap().deleted);
    assert!(!a.state().pending_delete_streams.contains(&id(9)));
    if fault != RetirementFault::Disconnect {
        assert!(world.named("work", "good").unwrap().deleted);
        assert!(a.state().pending_delete_streams.contains(&id(10)));
    }
    if fault == RetirementFault::Damaged {
        assert!(a.state().retired_copies);
        assert!(a
            .state()
            .retirement_skipped
            .contains(&format!("{kind}/bad")));
        assert!(a.state().archived_homes.is_empty());
    } else if fault == RetirementFault::Permanent {
        for _ in 0..6 {
            clock.advance(FEED_EVERY_MS);
            run_once();
        }
        assert_eq!(attempts.load(Ordering::SeqCst), 5);
        assert!(a.state().retired_copies);
        assert!(a
            .state()
            .retirement_skipped
            .contains(&format!("{kind}/bad")));
        assert!(a.state().archived_homes.is_empty());
        assert!(!a.state().pending_delete_streams.contains(&id(9)));
    } else if fault != RetirementFault::Disconnect {
        let r = world.named(kind, "bad").unwrap();
        assert_eq!(epoch_of(r.body.as_ref().unwrap().as_slice()).unwrap(), 2);
        let failures = if fault == RetirementFault::Conflict {
            1
        } else {
            2
        };
        for i in 0..failures {
            clock.advance((FIRST_BACKOFF_MS << i) - 1);
            run_once();
            assert_eq!(attempts.load(Ordering::SeqCst), i + 1);
            clock.advance(1);
            run_once();
            assert_eq!(attempts.load(Ordering::SeqCst), i + 2);
        }
        assert!(world.named(kind, "bad").unwrap().deleted);
        assert!(a.state().archived_homes.is_empty());
        assert!(a.state().retired_copies);
        if !archived {
            assert!(a.state().pending_delete_streams.contains(&id(9)));
        }
    } else {
        assert!(attempts.load(Ordering::SeqCst) > 0);
        assert!(!world.named("work", "good").unwrap().deleted);
    }
    world.server.hook(|_| {});
}

#[test]
fn damaged_retired_records_do_not_hold_up_sync_or_rewriting() {
    for archived in [false, true] {
        sync_during_retirement(RetirementFault::Damaged, archived);
    }
}
#[test]
fn retirement_conflicts_retry_without_delaying_sync_or_rewriting() {
    for archived in [false, true] {
        sync_during_retirement(RetirementFault::Conflict, archived);
    }
}
#[test]
fn refused_retirement_backs_off_without_delaying_sync_or_rewriting() {
    for archived in [false, true] {
        sync_during_retirement(RetirementFault::Refused, archived);
    }
}
#[test]
fn disconnected_retirement_ends_only_its_own_step() {
    for archived in [false, true] {
        sync_during_retirement(RetirementFault::Disconnect, archived);
    }
}

#[test]
fn retirement_stops_after_five_refusals_across_restarts() {
    for archived in [false, true] {
        sync_during_retirement(RetirementFault::Permanent, archived);
    }
}

#[test]
fn retirement_rate_limit_stops_the_step_until_the_server_deadline() {
    let w = World::new();
    let a = w.machine(2).started(T0);
    for key in ["a", "b", "c"] {
        w.server.state().put_raw(w.record(
            "work",
            key,
            1,
            2,
            &[("device", json!(id(2)), super::world::stamp(T0))],
        ));
    }
    let attempts = Arc::new(AtomicU64::new(0));
    let calls = attempts.clone();
    let fake = w.fake.clone();
    w.server.hook(move |sent| {
        if sent.path().contains("/records/work/") && sent.body.is_some() {
            calls.fetch_add(1, Ordering::SeqCst);
            fake.answer(429, &json!({"error":"rate_limited","retry_after":120}));
        }
    });
    let clock = Clock::at(T0);
    let runner = runner(&w, &a, &clock);
    until("first pass", || runner.passes() > 0);
    assert_eq!(runner.status(), Status::Running);
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    clock.advance(119_000);
    pass(&runner, || runner.wake());
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    clock.advance(1_000);
    runner.wake();
    until("retry", || attempts.load(Ordering::SeqCst) >= 2);
    runner.stop();
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    w.server.hook(|_| {});
}
