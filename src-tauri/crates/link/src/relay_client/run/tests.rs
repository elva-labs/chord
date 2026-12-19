use super::probes;

#[test]
fn a_here_on_a_new_connection_probes_unless_it_renews_one() {
    use crate::account_crypto::wire::here_flags::{ANSWER, OPENABLE};
    // The first heard, and the same connection again.
    assert!(!probes(None, 7, true, OPENABLE | ANSWER));
    assert!(!probes(Some(7), 7, true, OPENABLE | ANSWER));
    // A new connection asking every device to answer: a new start, or a
    // connection made again after it dropped.
    assert!(probes(Some(7), 8, true, OPENABLE | ANSWER));
    // A renewal, to every device without asking: the same run.
    assert!(!probes(Some(7), 8, true, OPENABLE));
    // An answer to this device alone never asks, and does not say renewal.
    assert!(probes(Some(7), 8, false, OPENABLE));
}

#[test]
fn discovery_slows_down_and_stops_without_a_polling_deadline() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut burst = super::Discovery::new(now);
    let mut questions = Vec::new();
    let mut finished = Vec::new();
    for seconds in 0..=600 {
        match burst.take(now + Duration::from_secs(seconds)) {
            Some(true) => questions.push(seconds),
            Some(false) => finished.push(seconds),
            None => {}
        }
    }
    assert_eq!(questions, [1, 3, 7, 15]);
    assert_eq!(finished, [31]);
    assert!(burst.deadline().is_none());
}
