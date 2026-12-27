//! Reviewer agents kept running between reviews.
//!
//! An added harness's agent takes longer to start than a review may last,
//! so one is started ahead for the pinned route, account and model, and
//! waits. It is kept to the configuration and the login it was started
//! with: a review names the ones that hold now, and an agent of others is
//! ended and started afresh. An agent whose review failed is ended too.

use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use crate::{
    reviewer::{Pin, Request, Response},
    short_lived::Cancel,
};

/// How long an agent waits for a review before it is ended.
pub(crate) const IDLE: Duration = Duration::from_secs(10 * 60);
/// How long an agent has to start, or to open its next session.
pub(crate) const START: Duration = Duration::from_secs(30);
/// How soon a wait notices that its review was cancelled.
const LOOK: Duration = Duration::from_millis(20);
/// How long ending every agent waits for those at work.
const END: Duration = Duration::from_secs(2);

/// What an agent runs with: its binary, configuration, login and policy.
pub(crate) type Key = [u8; 32];

pub(crate) trait Agent: Send + 'static {
    fn review(&mut self, request: &Request) -> Result<Response, String>;
    /// A one-shot process needs a fresh launch even after success.
    fn reusable(&self) -> bool {
        true
    }
    /// Makes ready for the next review, with nothing left of the last.
    fn renew(&mut self, deadline: Instant, cancel: Cancel) -> Result<(), String>;
}

type Start<A> = dyn Fn(&Pin, &Key, Instant, Cancel) -> Result<A, String> + Send + Sync;

enum Stand<A> {
    Starting,
    Idle(A, Instant),
    Busy,
    Failed(String),
}

struct Slot<A> {
    pin: Pin,
    /// Tells this agent from one that took its place.
    id: u64,
    key: Key,
    /// Ends what the agent is at, other than a review, which has its own.
    cancel: Cancel,
    stand: Stand<A>,
}

struct State<A> {
    slots: HashMap<(String, Option<String>, String), Slot<A>>,
    ids: u64,
    /// The threads that hold an agent, or are starting one.
    working: usize,
    /// Whether every agent was ended, so that none is started.
    closed: bool,
}

struct Inner<A> {
    state: Mutex<State<A>>,
    moved: Condvar,
    start: Box<Start<A>>,
    now: Box<dyn Fn() -> Instant + Send + Sync>,
}

pub(crate) struct Pool<A>(Arc<Inner<A>>);

fn name(pin: &Pin) -> (String, Option<String>, String) {
    (pin.route.clone(), pin.account.clone(), pin.model.clone())
}

/// Counts a thread among those that work, until it is done.
struct Working<A>(Arc<Inner<A>>);

impl<A> Drop for Working<A> {
    fn drop(&mut self) {
        self.0.state().working -= 1;
        self.0.moved.notify_all();
    }
}

impl<A> Inner<A> {
    fn state(&self) -> MutexGuard<'_, State<A>> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<A: Agent> Inner<A> {
    /// Takes the place of what is there with an agent about to start, and
    /// hands back the old one, to be ended without the lock held. The pool
    /// must not be closed.
    fn begin(&self, state: &mut State<A>, pin: &Pin, key: Key) -> (u64, Cancel, Option<Slot<A>>) {
        debug_assert!(!state.closed);
        state.ids += 1;
        let (id, cancel) = (state.ids, Cancel::default());
        let old = state.slots.insert(
            name(pin),
            Slot {
                pin: pin.clone(),
                id,
                key,
                cancel: cancel.clone(),
                stand: Stand::Starting,
            },
        );
        if let Some(old) = &old {
            old.cancel.store(true, Ordering::SeqCst);
        }
        state.working += 1;
        (id, cancel, old)
    }

    /// Leaves an agent where its slot is, or ends it where that is gone.
    fn put(&self, pin: &Pin, id: u64, made: Result<A, String>) {
        let mut state = self.state();
        let at = (self.now)();
        let slot = state.slots.get_mut(&name(pin)).filter(|slot| slot.id == id);
        let left = match (slot, made) {
            (Some(slot), Ok(agent)) => {
                slot.stand = Stand::Idle(agent, at);
                None
            }
            (Some(slot), Err(why)) => {
                slot.stand = Stand::Failed(why);
                None
            }
            (None, made) => made.ok(),
        };
        self.moved.notify_all();
        drop(state);
        drop(left);
    }

    fn starts(self: &Arc<Self>, pin: &Pin, key: Key, id: u64, cancel: Cancel) {
        let working = Working(Arc::clone(self));
        let pin = pin.clone();
        // Where no thread can be had the agent's place says so, at once.
        let (inner, at) = (Arc::clone(self), pin.clone());
        let spawned = std::thread::Builder::new()
            .name("reviewer-start".into())
            .spawn(move || {
                let pool = &working.0;
                let made = (pool.start)(&pin, &key, Instant::now() + START, cancel);
                pool.put(&pin, id, made);
            });
        if spawned.is_err() {
            inner.put(&at, id, Err("the reviewer could not be started".into()));
        }
    }
}

impl<A: Agent> Pool<A> {
    pub(crate) fn new(
        start: impl Fn(&Pin, &Key, Instant, Cancel) -> Result<A, String> + Send + Sync + 'static,
        now: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Inner {
            state: Mutex::new(State {
                slots: HashMap::new(),
                ids: 0,
                working: 0,
                closed: false,
            }),
            moved: Condvar::new(),
            start: Box::new(start),
            now: Box::new(now),
        }))
    }

    /// Has an agent start for `pin`, unless one of `key` is there or `cancel`
    /// is set.
    pub(crate) fn prepare(&self, pin: &Pin, key: Key, cancel: &Cancel) {
        let mut state = self.0.state();
        // Read under the lock: whoever sets it ends the agents after.
        if state.closed || cancel.load(Ordering::SeqCst) {
            return;
        }
        if state
            .slots
            .get(&name(pin))
            .is_some_and(|slot| slot.key == key && !matches!(slot.stand, Stand::Failed(_)))
        {
            return;
        }
        let (id, cancel, old) = self.0.begin(&mut state, pin, key);
        drop(state);
        drop(old);
        self.0.starts(pin, key, id, cancel);
    }

    /// Has the agent of `pin` and `key` review, within the request's time.
    /// One that is starting or at work is waited for.
    pub(crate) fn review(
        &self,
        pin: &Pin,
        key: Key,
        request: &Request,
    ) -> Result<Response, String> {
        let (mut agent, id, _working) = self.take(pin, key, request)?;
        match agent.review(request) {
            Ok(response) => {
                if request.is_over() {
                    self.forget(pin, id);
                    return Err("review cancelled".into());
                }
                if agent.reusable() {
                    self.renew(pin, id, agent);
                } else {
                    drop(agent);
                    self.replace(pin, key, id);
                }
                Ok(response)
            }
            Err(why) => {
                drop(agent);
                if request.is_over() {
                    self.forget(pin, id);
                } else {
                    self.replace(pin, key, id);
                }
                Err(why)
            }
        }
    }

    fn take(&self, pin: &Pin, key: Key, request: &Request) -> Result<(A, u64, Working<A>), String> {
        let mut started = false;
        let mut state = self.0.state();
        loop {
            let cancelled = request
                .cancel
                .as_ref()
                .is_some_and(|cancel| cancel.load(Ordering::SeqCst));
            let left = request.deadline.saturating_duration_since(Instant::now());
            if cancelled || left.is_zero() {
                return Err("review timed out".into());
            }
            if state.closed {
                return Err("the reviewer was ended".into());
            }
            let current = &mut *state;
            let slot = current.slots.get_mut(&name(pin));
            match slot.filter(|slot| slot.key == key) {
                Some(slot) if matches!(slot.stand, Stand::Idle(..)) => {
                    let Stand::Idle(agent, _) = std::mem::replace(&mut slot.stand, Stand::Busy)
                    else {
                        unreachable!()
                    };
                    let id = slot.id;
                    current.working += 1;
                    return Ok((agent, id, Working(Arc::clone(&self.0))));
                }
                Some(slot) if matches!(slot.stand, Stand::Failed(_)) => {
                    let Some(Slot {
                        stand: Stand::Failed(why),
                        ..
                    }) = current.slots.remove(&name(pin))
                    else {
                        unreachable!()
                    };
                    return Err(why);
                }
                Some(_) => {
                    state = self
                        .0
                        .moved
                        .wait_timeout(state, left.min(LOOK))
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .0;
                }
                // What was started here is gone: every agent was ended.
                None if started => return Err("the reviewer was ended".into()),
                None => {
                    started = true;
                    let (id, cancel, old) = self.0.begin(current, pin, key);
                    drop(state);
                    drop(old);
                    self.0.starts(pin, key, id, cancel);
                    state = self.0.state();
                }
            }
        }
    }

    /// Readies an agent for its next review, without the caller waiting.
    fn renew(&self, pin: &Pin, id: u64, mut agent: A) {
        let cancel = {
            let mut state = self.0.state();
            let slot = state.slots.get(&name(pin)).filter(|slot| slot.id == id);
            let Some(cancel) = slot.map(|slot| slot.cancel.clone()) else {
                drop(state);
                return;
            };
            state.working += 1;
            cancel
        };
        let working = Working(Arc::clone(&self.0));
        let pin = pin.clone();
        let again = Pool(Arc::clone(&self.0));
        // Without a thread the agent is dropped with the closure, and its
        // place is taken by the next review's.
        let (left, failed) = (Pool(Arc::clone(&self.0)), pin.clone());
        let spawned = std::thread::Builder::new()
            .name("reviewer-renew".into())
            .spawn(move || {
                let _working = working;
                match agent.renew(Instant::now() + START, cancel) {
                    Ok(()) => again.0.put(&pin, id, Ok(agent)),
                    Err(_) => {
                        drop(agent);
                        again.forget(&pin, id);
                    }
                }
            });
        if spawned.is_err() {
            left.forget(&failed, id);
        }
    }

    fn forget(&self, pin: &Pin, id: u64) {
        let mut state = self.0.state();
        if state
            .slots
            .get(&name(pin))
            .is_some_and(|slot| slot.id == id)
        {
            state.slots.remove(&name(pin));
        }
        self.0.moved.notify_all();
    }

    /// Starts an agent in place of one that failed, where that still held
    /// its place.
    fn replace(&self, pin: &Pin, key: Key, id: u64) {
        let mut state = self.0.state();
        if state.closed || state.slots.get(&name(pin)).is_none_or(|slot| slot.id != id) {
            return;
        }
        let (id, cancel, _old) = self.0.begin(&mut state, pin, key);
        drop(state);
        self.0.starts(pin, key, id, cancel);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn wait_ready(&self, pin: &Pin) {
        let (state, _) = self
            .0
            .moved
            .wait_timeout_while(self.0.state(), START, |state| state.working > 0)
            .unwrap();
        assert!(matches!(
            state.slots.get(&name(pin)).map(|slot| &slot.stand),
            Some(Stand::Idle(..))
        ));
    }

    pub(crate) fn holds_any(&self) -> bool {
        !self.0.state().slots.is_empty()
    }

    /// Ends the agents `wanted` turns down and those idle too long, and
    /// says whether any is left.
    pub(crate) fn sweep(&self, wanted: impl Fn(&Pin, &Key) -> bool) -> bool {
        let held: Vec<_> = {
            let state = self.0.state();
            let slots = state.slots.values();
            slots
                .map(|slot| (slot.pin.clone(), slot.id, slot.key))
                .collect()
        };
        let turned_down: Vec<_> = held
            .into_iter()
            .filter(|(pin, _, key)| !wanted(pin, key))
            .map(|(_, id, _)| id)
            .collect();
        let mut state = self.0.state();
        let now = (self.0.now)();
        let mut ended = vec![];
        let all = std::mem::take(&mut state.slots);
        for (name, slot) in all {
            let idle = match &slot.stand {
                Stand::Idle(_, since) => now.saturating_duration_since(*since) >= IDLE,
                Stand::Failed(_) => true,
                Stand::Starting | Stand::Busy => false,
            };
            if idle || turned_down.contains(&slot.id) {
                slot.cancel.store(true, Ordering::SeqCst);
                ended.push(slot);
            } else {
                state.slots.insert(name, slot);
            }
        }
        let left = !state.slots.is_empty();
        self.0.moved.notify_all();
        drop(state);
        drop(ended);
        left
    }

    /// Ends every agent, those at work too, and waits a moment for them to
    /// be gone. None is started from here on, until [`Self::open`].
    pub(crate) fn end_all(&self) {
        let ended = {
            let mut state = self.0.state();
            state.closed = true;
            for slot in state.slots.values() {
                slot.cancel.store(true, Ordering::SeqCst);
            }
            std::mem::take(&mut state.slots)
        };
        self.0.moved.notify_all();
        drop(ended);
        let _ = self
            .0
            .moved
            .wait_timeout_while(self.0.state(), END, |state| state.working > 0);
    }

    /// Lets agents be started again after [`Self::end_all`].
    pub(crate) fn open(&self) {
        self.0.state().closed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::mpsc::{channel, Receiver, Sender};

    #[derive(Default)]
    struct World {
        started: usize,
        alive: usize,
        renewed: usize,
        /// Holds each start back until it is let go.
        held: bool,
        fails: Option<String>,
    }

    type Shared = Arc<(Mutex<World>, Condvar)>;

    struct Fake {
        n: usize,
        world: Shared,
        fresh: bool,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.world.0.lock().unwrap().alive -= 1;
            self.world.1.notify_all();
        }
    }

    impl Agent for Fake {
        fn review(&mut self, request: &Request) -> Result<Response, String> {
            assert!(std::mem::take(&mut self.fresh), "a session was used twice");
            if request.input == "cancel" {
                request
                    .cancel
                    .as_ref()
                    .unwrap()
                    .store(true, Ordering::SeqCst);
                return Err("review cancelled".into());
            }
            if request.input == "wait" {
                let cancel = request.cancel.as_ref().unwrap();
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
                return Err("review cancelled".into());
            }
            if request.input == "die" {
                return Err("review agent disconnected".into());
            }
            Ok(Response {
                model: "small".into(),
                answer: json!(self.n),
                usage: None,
            })
        }

        fn renew(&mut self, _: Instant, _: Cancel) -> Result<(), String> {
            self.fresh = true;
            self.world.0.lock().unwrap().renewed += 1;
            Ok(())
        }
    }

    fn pool() -> (Pool<Fake>, Shared, Arc<Mutex<Instant>>) {
        let world = Shared::default();
        let now = Arc::new(Mutex::new(Instant::now()));
        let (from, clock) = (world.clone(), now.clone());
        let pool = Pool::new(
            move |_, _, deadline, cancel| {
                let mut state = from.0.lock().unwrap();
                state.started += 1;
                from.1.notify_all();
                while state.held {
                    if cancel.load(Ordering::SeqCst) || Instant::now() >= deadline {
                        return Err("ended".into());
                    }
                    state = from
                        .1
                        .wait_timeout(state, Duration::from_millis(5))
                        .unwrap()
                        .0;
                }
                if let Some(why) = state.fails.clone() {
                    return Err(why);
                }
                state.alive += 1;
                Ok(Fake {
                    n: state.started,
                    world: from.clone(),
                    fresh: true,
                })
            },
            move || *clock.lock().unwrap(),
        );
        (pool, world, now)
    }

    fn pin(model: &str) -> Pin {
        Pin {
            route: "added".into(),
            account: None,
            model: model.into(),
            binding: None,
        }
    }

    fn review(pool: &Pool<Fake>, key: u8, input: Value, wait: Duration) -> Result<Value, String> {
        pool.review(
            &pin("small"),
            [key; 32],
            &Request {
                policy: "",
                input: &input,
                schema: &Value::Null,
                deadline: Instant::now() + wait,
                cancel: None,
            },
        )
        .map(|response| response.answer)
    }

    fn until(world: &Shared, look: impl Fn(&World) -> bool) {
        let (_state, waited) = world
            .1
            .wait_timeout_while(world.0.lock().unwrap(), LONG, |state| !look(state))
            .unwrap();
        assert!(!waited.timed_out());
    }

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn one_agent_answers_review_after_review_each_in_a_fresh_session() {
        let (pool, world, _) = pool();
        pool.prepare(&pin("small"), [1; 32], &Cancel::default());
        pool.prepare(&pin("small"), [1; 32], &Cancel::default());
        for _ in 0..3 {
            assert_eq!(review(&pool, 1, json!("x"), LONG), Ok(json!(1)));
        }
        pool.end_all();
        let state = world.0.lock().unwrap();
        assert_eq!((state.started, state.alive), (1, 0));
    }

    #[test]
    fn a_dead_agent_fails_its_review_and_another_is_there_for_the_next() {
        let (pool, world, _) = pool();
        assert!(review(&pool, 1, json!("die"), LONG).is_err());
        until(&world, |state| state.started == 2);
        assert_eq!(review(&pool, 1, json!("x"), LONG), Ok(json!(2)));
    }

    #[test]
    fn a_start_that_outlasts_a_review_serves_the_next() {
        let (pool, world, _) = pool();
        world.0.lock().unwrap().held = true;
        assert_eq!(
            review(&pool, 1, json!("x"), Duration::from_millis(50)),
            Err("review timed out".into())
        );
        world.0.lock().unwrap().held = false;
        world.1.notify_all();
        assert_eq!(review(&pool, 1, json!("x"), LONG), Ok(json!(1)));
    }

    #[test]
    fn a_failed_start_is_said_once_and_then_tried_again() {
        let (pool, world, _) = pool();
        world.0.lock().unwrap().fails = Some("not signed in".into());
        assert_eq!(
            review(&pool, 1, json!("x"), LONG),
            Err("not signed in".into())
        );
        world.0.lock().unwrap().fails = None;
        assert_eq!(review(&pool, 1, json!("x"), LONG), Ok(json!(2)));
    }

    #[test]
    fn an_agent_ends_when_idle_unpinned_or_changed() {
        let (pool, world, now) = pool();
        assert_eq!(review(&pool, 1, json!("x"), LONG), Ok(json!(1)));
        // Another configuration or login ends the one before.
        assert_eq!(review(&pool, 2, json!("x"), LONG), Ok(json!(2)));
        until(&world, |state| state.alive == 1 && state.renewed >= 1);
        assert!(pool.sweep(|_, key| *key == [2; 32]));
        // It is idle from when it was ready again.
        until_idle(&pool);
        *now.lock().unwrap() += IDLE - Duration::from_secs(1);
        assert!(pool.sweep(|_, _| true));
        *now.lock().unwrap() += Duration::from_secs(1);
        assert!(!pool.sweep(|_, _| true));
        until(&world, |state| state.alive == 0);
        assert_eq!(review(&pool, 2, json!("x"), LONG), Ok(json!(3)));
        assert!(!pool.sweep(|pin, _| pin.model == "other"));
        until(&world, |state| state.alive == 0);
    }

    fn until_idle(pool: &Pool<Fake>) {
        let (_state, waited) = pool
            .0
            .moved
            .wait_timeout_while(pool.0.state(), LONG, |state| state.working > 0)
            .unwrap();
        assert!(!waited.timed_out());
    }

    #[test]
    fn ending_all_stops_a_start_and_an_opened_pool_begins_anew() {
        let (pool, world, _) = pool();
        world.0.lock().unwrap().held = true;
        let pool = Arc::new(pool);
        let (told, heard): (Sender<_>, Receiver<_>) = channel();
        let waiting = Arc::clone(&pool);
        let thread = std::thread::spawn(move || {
            told.send(review(&waiting, 1, json!("x"), LONG)).unwrap();
        });
        until(&world, |state| state.started == 1);
        pool.end_all();
        assert!(heard.recv_timeout(LONG).unwrap().is_err());
        thread.join().unwrap();
        world.0.lock().unwrap().held = false;
        pool.open();
        assert_eq!(review(&pool, 1, json!("x"), LONG), Ok(json!(2)));
    }

    #[test]
    fn an_ended_pool_starts_and_replaces_nothing() {
        for _ in 0..50 {
            let (pool, world, _) = pool();
            let pool = Arc::new(pool);
            pool.prepare(&pin("small"), [1; 32], &Cancel::default());
            until_idle(&pool);
            let cancel = Cancel::default();
            let (reviewing, stop) = (Arc::clone(&pool), cancel.clone());
            let thread = std::thread::spawn(move || {
                let input = json!("wait");
                let request = Request {
                    policy: "",
                    input: &input,
                    schema: &Value::Null,
                    deadline: Instant::now() + LONG,
                    cancel: Some(stop),
                };
                assert!(reviewing.review(&pin("small"), [1; 32], &request).is_err());
            });
            while pool.0.state().working == 0 {
                std::thread::yield_now();
            }
            cancel.store(true, Ordering::SeqCst);
            pool.end_all();
            thread.join().unwrap();
            until_idle(&pool);
            assert!(!pool.holds_any());
            assert_eq!(world.0.lock().unwrap().alive, 0);
            let started = world.0.lock().unwrap().started;
            pool.prepare(&pin("small"), [1; 32], &Cancel::default());
            assert!(!pool.holds_any());
            assert!(review(&pool, 1, json!("x"), LONG).is_err());
            assert_eq!(world.0.lock().unwrap().started, started);
        }
    }

    #[test]
    fn cancellation_drops_the_reviewing_agent_without_a_replacement() {
        let (pool, world, _) = pool();
        let request = Request {
            policy: "",
            input: &json!("cancel"),
            schema: &Value::Null,
            deadline: Instant::now() + LONG,
            cancel: Some(Cancel::default()),
        };
        assert!(pool.review(&pin("small"), [1; 32], &request).is_err());
        until_idle(&pool);
        assert!(!pool.holds_any());
        let state = world.0.lock().unwrap();
        assert_eq!((state.started, state.alive), (1, 0));
    }

    #[test]
    fn what_is_readied_after_the_end_is_not_started() {
        let (pool, world, _) = pool();
        let cancel = Cancel::default();
        cancel.store(true, Ordering::SeqCst);
        pool.end_all();
        pool.prepare(&pin("small"), [1; 32], &cancel);
        assert!(!pool.holds_any());
        assert_eq!(world.0.lock().unwrap().started, 0);
    }
}
