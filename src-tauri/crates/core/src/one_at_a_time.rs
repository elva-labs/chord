//! A costly reading that many ask for at once, made once for all of them.
//!
//! One reading of a thing is under way at a time. Who asks while one is
//! takes none of it, since what it read may have changed before they asked:
//! they wait, and one of them makes the next, which answers everybody who
//! asked before it began. So an answer is never from before its question.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// The readings under way, by what they are of. `G` is what a reading goes
/// by besides: it answers only those who go by the same.
pub(crate) struct OneAtATime<K, G, T>(Mutex<Option<ByKey<K, G, T>>>);

type ByKey<K, G, T> = HashMap<K, Asked<G, T>>;

/// The readings of one thing, and how many ask for them.
struct Asked<G, T> {
    askers: usize,
    readings: Arc<Readings<G, T>>,
}

struct Readings<G, T> {
    turns: Mutex<Turns<G, T>>,
    ended: Condvar,
}

struct Turns<G, T> {
    /// How many readings have begun.
    begun: u64,
    under_way: bool,
    /// The last that ended: which it was, what it went by and what it read.
    last: Option<(u64, G, T)>,
    /// How many wait for one to end.
    waiting: usize,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A reading's turn, over once it is dropped, also where it panicked.
struct Turn<'a, G, T>(&'a Readings<G, T>);

impl<G, T> Drop for Turn<'_, G, T> {
    fn drop(&mut self) {
        held(&self.0.turns).under_way = false;
        self.0.ended.notify_all();
    }
}

/// One who asks for the readings of `of`, until it is dropped, also where
/// its reading panicked. They are let go of with the last who asks, so
/// nothing read is kept.
struct Asker<'a, K: Eq + Hash, G, T> {
    all: &'a Mutex<Option<ByKey<K, G, T>>>,
    of: K,
}

impl<K: Eq + Hash, G, T> Drop for Asker<'_, K, G, T> {
    fn drop(&mut self) {
        let mut all = held(self.all);
        let Some(all) = all.as_mut() else { return };
        if let Some(asked) = all.get_mut(&self.of) {
            asked.askers -= 1;
            if asked.askers == 0 {
                all.remove(&self.of);
            }
        }
    }
}

impl<K: Eq + Hash + Clone, G: PartialEq, T: Clone> OneAtATime<K, G, T> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// What `read` reads of `of`, or what another that went by the same
    /// reads in a reading begun after this call.
    pub(crate) fn read(&self, of: K, by: G, read: impl FnOnce() -> T) -> T {
        let readings = {
            let mut all = held(&self.0);
            let asked = all
                .get_or_insert_with(HashMap::new)
                .entry(of.clone())
                .or_insert_with(|| Asked {
                    askers: 0,
                    readings: Arc::new(Readings {
                        turns: Mutex::new(Turns {
                            begun: 0,
                            under_way: false,
                            last: None,
                            waiting: 0,
                        }),
                        ended: Condvar::new(),
                    }),
                });
            asked.askers += 1;
            asked.readings.clone()
        };
        let _asker = Asker { all: &self.0, of };
        Self::answer(&readings, by, read)
    }

    fn answer(readings: &Readings<G, T>, by: G, read: impl FnOnce() -> T) -> T {
        let mut turns = held(&readings.turns);
        let asked = turns.begun;
        loop {
            if let Some((turn, went_by, found)) = &turns.last {
                if *turn > asked && *went_by == by {
                    return found.clone();
                }
            }
            if !turns.under_way {
                break;
            }
            turns.waiting += 1;
            turns = readings
                .ended
                .wait(turns)
                .unwrap_or_else(PoisonError::into_inner);
            turns.waiting -= 1;
        }
        turns.begun += 1;
        turns.under_way = true;
        let turn = turns.begun;
        drop(turns);
        let over = Turn(readings);
        let found = read();
        held(&readings.turns).last = Some((turn, by, found.clone()));
        drop(over);
        found
    }

    /// How many wait for a reading of `of` to end.
    #[cfg(test)]
    pub(crate) fn waiting(&self, of: &K) -> usize {
        held(&self.0)
            .as_ref()
            .and_then(|all| all.get(of))
            .map_or(0, |asked| held(&asked.readings.turns).waiting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    /// Runs `asks` while a reading of "run" that went by 0 is under way,
    /// `count` of them waiting before it ends. The reading under way read 0,
    /// and each after it the number of its turn.
    fn meanwhile(count: usize, by: impl Fn(usize) -> u8) -> (Vec<usize>, usize) {
        let all = OneAtATime::<&str, u8, usize>::new();
        let made = AtomicUsize::new(0);
        let (began, begins) = mpsc::channel();
        let (end, ends) = mpsc::channel::<()>();
        let answers = std::thread::scope(|scope| {
            let (all, made) = (&all, &made);
            let first = scope.spawn(move || {
                all.read("run", 0, || {
                    began.send(()).unwrap();
                    ends.recv().unwrap();
                    0
                })
            });
            begins.recv().unwrap();
            let asking: Vec<_> = (0..count)
                .map(|one| {
                    let by = by(one);
                    scope.spawn(move || {
                        all.read("run", by, || made.fetch_add(1, Ordering::SeqCst) + 1)
                    })
                })
                .collect();
            while all.waiting(&"run") < count {
                std::thread::yield_now();
            }
            assert_eq!(all.read("other", 0, || 7), 7, "another is not waited for");
            end.send(()).unwrap();
            assert_eq!(first.join().unwrap(), 0);
            asking.into_iter().map(|one| one.join().unwrap()).collect()
        });
        assert!(held(&all.0).as_ref().unwrap().is_empty(), "nothing is kept");
        (answers, made.into_inner())
    }

    #[test]
    fn those_who_ask_during_a_reading_share_the_next() {
        assert_eq!(meanwhile(8, |_| 0), (vec![1; 8], 1));
    }

    #[test]
    fn a_reading_answers_only_those_who_go_by_the_same() {
        let (answers, made) = meanwhile(2, |one| one as u8);
        assert_eq!(made, 2);
        assert_ne!(answers[0], answers[1]);
    }

    #[test]
    fn a_reading_after_another_ended_is_its_own() {
        let all = OneAtATime::<&str, (), usize>::new();
        assert_eq!(all.read("run", (), || 1), 1);
        assert_eq!(all.read("run", (), || 2), 2);
    }

    #[test]
    fn a_reading_that_panics_holds_nobody_up() {
        let all = OneAtATime::<&str, (), usize>::new();
        let read = std::panic::AssertUnwindSafe(|| all.read("run", (), || panic!("unread")));
        assert!(std::panic::catch_unwind(read).is_err());
        assert!(held(&all.0).as_ref().unwrap().is_empty(), "nothing is kept");
        assert_eq!(all.read("run", (), || 2), 2);
    }

    #[test]
    fn those_who_leave_together_leave_nothing_behind() {
        for _ in 0..500 {
            meanwhile(8, |_| 0);
        }
    }
}
