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
