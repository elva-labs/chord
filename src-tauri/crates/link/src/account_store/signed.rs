//! The removals this machine signed, kept so that it never signs a second
//! statement for a place in the log it already signed one for, and so that
//! it holds each the account took whatever the server's log says later.

use serde::{Deserialize, Serialize};

use crate::account_crypto::removals::{statement_hash, RemovalLog};
use crate::account_crypto::wire::{Id, RemovalHead, RemovalStatement};

/// What one device signed. Another device's, as after a new sign-in, are
/// left aside, since that device's log is read from the start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRemovals {
    /// The last statement the account took. The ones before it are before
    /// it in the log.
    #[serde(default)]
    taken: Option<Box<RemovalStatement>>,
    /// Those signed and not known to be taken, each continuing the one
    /// before it.
    #[serde(default)]
    sent: Vec<RemovalStatement>,
}

/// The head `statement` brings the log of `account` to.
pub fn head_after(account: &Id, statement: &RemovalStatement) -> RemovalHead {
    statement.head(statement_hash(account, statement))
}

impl SignedRemovals {
    pub(super) fn is_empty(&self) -> bool {
        self.taken.is_none() && self.sent.is_empty()
    }

    /// The last statement of `device` the account took.
    pub fn taken(&self, device: &Id) -> Option<&RemovalStatement> {
        self.taken.as_deref().filter(|signed| signed.by == *device)
    }

    /// The statements of `device` not known to be taken.
    pub fn sent(&self, device: &Id) -> &[RemovalStatement] {
        match self.sent.first() {
            Some(first) if first.by == *device => &self.sent,
            _ => &[],
        }
    }

    /// Keeps `statements`, signed and about to be sent, in place of those
    /// not known to be taken.
    pub fn keep(&mut self, statements: Vec<RemovalStatement>) {
        self.sent = statements;
    }

    /// Marks `statements`, the first of those kept, as taken by the account.
    pub fn took(&mut self, statements: &[RemovalStatement]) {
        if self.sent.starts_with(statements) {
            self.sent.drain(..statements.len());
        }
        if let Some(last) = statements.last() {
            self.taken = Some(Box::new(last.clone()));
        }
    }

    /// Settles those not known to be taken against `log`, the account's as
    /// `device` holds it: the ones it holds were taken, and the others are
    /// dropped once the log went on without them. Says whether any changed.
    pub fn settle(&mut self, account: &Id, device: &Id, log: &RemovalLog) -> bool {
        let before = self.clone();
        self.sent.retain(|signed| signed.by == *device);
        let held = |signed: &RemovalStatement| log.holds(&head_after(account, signed));
        if let Some(last) = self.sent.iter().rposition(held) {
            let taken: Vec<_> = self.sent[..=last].to_vec();
            self.took(&taken);
        }
        if (self.sent.first()).is_some_and(|signed| !signed.follows(&log.head())) {
            self.sent.clear();
        }
        *self != before
    }
}
