use super::*;
use crate::account_crypto::device::certify;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::wire::DeviceCertificate;
use crate::account_crypto::AccountSigningKey;

fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

fn account() -> Id {
    id(0xa0)
}

fn ask(seed: u8) -> AccountSigningKey {
    AccountKey::from_bytes(&mut [seed; 16])
        .derive(&account())
        .ask
}

struct Machine {
    id: Id,
    keys: DeviceKeys,
    certificate: DeviceCertificate,
}

fn machine(byte: u8, ask: &AccountSigningKey) -> Machine {
    let keys = DeviceKeys::generate();
    let certificate = certify(
        ask,
        &account(),
        &id(byte),
        &keys.dsk_public(),
        &keys.dxk_public(),
        1_800_000_000,
    );
    Machine {
        id: id(byte),
        keys,
        certificate,
    }
}

/// `by` removes `removed`, after `head`, with its certificate attached as
/// the API answers it.
fn removal(by: &Machine, removed: &Id, head: &RemovalHead) -> RemovalStatement {
    let mut statement = sign_removal(&by.keys, &account(), head, removed, &by.id, 1_800_000_100);
    statement.by_certificate = Some(by.certificate.clone());
    statement
}

fn next(statement: &RemovalStatement) -> RemovalHead {
    statement.head(statement_hash(&account(), statement))
}

#[test]
fn a_chain_of_removals_is_taken_in_order_and_says_who_was_removed() {
    let ask = ask(1);
    let (one, two) = (machine(1, &ask), machine(2, &ask));
    let first = removal(&one, &id(3), &RemovalHead::EMPTY);
    let second = removal(&two, &id(4), &next(&first));

    let mut log = RemovalLog::default();
    let taken = log.take(
        &account(),
        &[ask.public()],
        &[first.clone(), second.clone()],
    );
    assert_eq!(
        taken,
        Taken {
            added: 2,
            refused: None
        }
    );
    assert!(log.removes(&id(3)) && log.removes(&id(4)));
    assert!(!log.removes(&one.id));
    assert_eq!(log.head(), next(&second));
    assert_eq!(log.head().seq, 2);
}

#[test]
fn a_statement_that_fails_stops_the_log_there_and_later_ones_are_ignored() {
    let ask = ask(1);
    let one = machine(1, &ask);
    let first = removal(&one, &id(3), &RemovalHead::EMPTY);
    let mut forged = removal(&one, &id(4), &next(&first));
    forged.removed = id(5);
    let third = removal(&one, &id(6), &next(&forged));

    let mut log = RemovalLog::default();
    let taken = log.take(&account(), &[ask.public()], &[first.clone(), forged, third]);
    assert_eq!(taken.added, 1);
    assert_eq!(taken.refused, Some(Error::Signature));
    assert!(log.removes(&id(3)));
    assert!(!log.removes(&id(5)) && !log.removes(&id(6)));
    assert_eq!(log.head(), next(&first));
}

#[test]
fn a_statement_must_continue_the_head_it_is_read_after() {
    let ask = ask(1);
    let one = machine(1, &ask);
    let first = removal(&one, &id(3), &RemovalHead::EMPTY);
    let skipped = removal(&one, &id(4), &next(&first));

    let mut log = RemovalLog::default();
    let taken = log.take(&account(), &[ask.public()], std::slice::from_ref(&skipped));
    assert_eq!(taken.added, 0);
    assert!(matches!(taken.refused, Some(Error::Chain(_))));

    // Kept from before, the log reads on past its head.
    let mut kept = RemovalLog::from_parts(vec![next(&first).hash], [id(3)]);
    assert_eq!(kept.head(), next(&first));
    assert_eq!(kept.take(&account(), &[ask.public()], &[skipped]).added, 1);
    assert!(kept.removes(&id(4)));
}

#[test]
fn a_log_holds_a_head_only_at_its_seq_with_the_same_hash() {
    let ask = ask(1);
    let one = machine(1, &ask);
    let first = removal(&one, &id(3), &RemovalHead::EMPTY);
    let second = removal(&one, &id(4), &next(&first));
    let other = removal(&one, &id(5), &next(&first));

    let mut log = RemovalLog::default();
    assert!(log.holds(&RemovalHead::EMPTY));
    assert!(!log.holds(&next(&first)));
    log.take(
        &account(),
        &[ask.public()],
        &[first.clone(), second.clone()],
    );
    assert!(log.holds(&RemovalHead::EMPTY));
    assert!(log.holds(&next(&first)));
    assert!(log.holds(&next(&second)));
    // A fork: another statement at a seq this log reaches.
    assert!(!log.holds(&next(&other)));
    // A head beyond this log.
    let third = removal(&one, &id(6), &next(&second));
    assert!(!log.holds(&next(&third)));
}

#[test]
fn a_remover_certified_by_another_account_key_is_refused() {
    let (ours, theirs) = (ask(1), ask(2));
    let stranger = machine(1, &theirs);
    let statement = removal(&stranger, &id(3), &RemovalHead::EMPTY);

    let mut log = RemovalLog::default();
    let taken = log.take(
        &account(),
        &[ours.public()],
        std::slice::from_ref(&statement),
    );
    assert_eq!(taken.refused, Some(Error::Signature));
    assert!(!log.removes(&id(3)));

    // Trusted as an earlier ASPK of the chain, it verifies.
    let mut log = RemovalLog::default();
    let taken = log.take(&account(), &[ours.public(), theirs.public()], &[statement]);
    assert_eq!(taken.added, 1);
}

#[test]
fn a_removal_by_a_device_already_removed_is_refused() {
    let ask = ask(1);
    let (one, two) = (machine(1, &ask), machine(2, &ask));
    let first = removal(&one, &two.id, &RemovalHead::EMPTY);
    let revenge = removal(&two, &one.id, &next(&first));

    let mut log = RemovalLog::default();
    let taken = log.take(&account(), &[ask.public()], &[first, revenge]);
    assert_eq!(taken.added, 1);
    assert!(matches!(taken.refused, Some(Error::Chain(_))));
    assert!(log.removes(&two.id) && !log.removes(&one.id));
}

#[test]
fn a_statement_without_its_removers_certificate_or_with_anothers_is_refused() {
    let ask = ask(1);
    let (one, two) = (machine(1, &ask), machine(2, &ask));
    let mut bare = removal(&one, &id(3), &RemovalHead::EMPTY);
    bare.by_certificate = None;
    let mut log = RemovalLog::default();
    let taken = log.take(&account(), &[ask.public()], &[bare]);
    assert!(matches!(taken.refused, Some(Error::Malformed(_))));

    let mut borrowed = removal(&one, &id(3), &RemovalHead::EMPTY);
    borrowed.by_certificate = Some(two.certificate.clone());
    let taken = log.take(&account(), &[ask.public()], &[borrowed]);
    assert_eq!(taken.refused, Some(Error::Signature));
    assert_eq!(log.head(), RemovalHead::EMPTY);
}
