//! The account's log of signed removals, as the account design's "Signed
//! removals" sets it out: each statement says that one device removed
//! another, is signed with both halves of the removing device's DSK, and
//! is bound to the statement before it. A machine acts on the removals it
//! has verified whatever the device list says, so a server that goes on
//! listing a removed device cannot let it back in.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256 as Sha256Hash};

use super::device::{unsigned, verify_certificate, DeviceKeys};
use super::hybrid::verify_hybrid;
use super::wire::{Fixed, Id, RemovalHead, RemovalStatement, SigningPublicKey};
use super::Error;

/// The statements of an account's log this machine has verified, as the
/// head they reach and the devices they removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemovalLog {
    head: RemovalHead,
    removed: BTreeSet<Id>,
}

/// How far a page of statements was taken in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// How many statements were verified and added, from the first.
    pub added: usize,
    /// Why the statement after them was not, when one was refused. It and
    /// every statement after it are ignored, since the chain breaks there.
    pub refused: Option<Error>,
}

impl RemovalLog {
    /// A log kept from before: its head and the devices it removed.
    pub fn from_parts(head: RemovalHead, removed: impl IntoIterator<Item = Id>) -> Self {
        RemovalLog {
            head,
            removed: removed.into_iter().collect(),
        }
    }

    /// The head of what has been verified: its last `seq` and the SHA-256
    /// of that statement's signed bytes.
    pub fn head(&self) -> RemovalHead {
        self.head
    }

    /// Whether a verified statement removed `device`.
    pub fn removes(&self, device: &Id) -> bool {
        self.removed.contains(device)
    }

    /// The devices the verified statements removed.
    pub fn removed(&self) -> impl Iterator<Item = &Id> {
        self.removed.iter()
    }

    /// Verifies `statements`, the next ones of the account's log in order,
    /// and adds each that verifies, stopping at the first that does not. A
    /// statement verifies when it continues the head, its removing device's
    /// certificate is for that device and verifies against one of `aspks`,
    /// the ASPK this machine trusts and those before it that it verified,
    /// both signatures verify with that certificate's DSK, and no statement
    /// before it removed the removing device.
    pub fn take(
        &mut self,
        account: &Id,
        aspks: &[SigningPublicKey],
        statements: &[RemovalStatement],
    ) -> Taken {
        for (added, statement) in statements.iter().enumerate() {
            if let Err(refused) = self.verify(account, aspks, statement) {
                return Taken {
                    added,
                    refused: Some(refused),
                };
            }
            self.head = statement.head(statement_hash(account, statement));
            self.removed.insert(statement.removed);
        }
        Taken {
            added: statements.len(),
            refused: None,
        }
    }

    fn verify(
        &self,
        account: &Id,
        aspks: &[SigningPublicKey],
        statement: &RemovalStatement,
    ) -> Result<(), Error> {
        if !statement.follows(&self.head) {
            return Err(Error::Chain("a removal does not continue the log"));
        }
        if self.removed.contains(&statement.by) {
            return Err(Error::Chain("a removal is by a device already removed"));
        }
        let certificate = statement.by_certificate.as_ref().ok_or(Error::Malformed(
            "removal without its remover's certificate",
        ))?;
        if !aspks
            .iter()
            .any(|aspk| verify_certificate(aspk, account, &statement.by, certificate).is_ok())
        {
            return Err(Error::Signature);
        }
        verify_hybrid(
            &certificate.dsk,
            &statement.signing_bytes(account),
            &statement.signature,
        )
    }
}

/// A statement that `by`, whose keys these are, removes `removed`,
/// continuing the log at `head`. `created` is the time in the units the
/// API uses for times.
pub fn sign_removal(
    keys: &DeviceKeys,
    account: &Id,
    head: &RemovalHead,
    removed: &Id,
    by: &Id,
    created: u64,
) -> RemovalStatement {
    let mut statement = RemovalStatement {
        seq: head.seq + 1,
        previous: head.hash,
        removed: *removed,
        by: *by,
        created,
        signature: unsigned(),
        by_certificate: None,
    };
    statement.signature = keys.sign(&statement.signing_bytes(account));
    statement
}

/// The SHA-256 of a statement's signed bytes, which the statement after it
/// names as `previous`.
pub fn statement_hash(account: &Id, statement: &RemovalStatement) -> Fixed<32> {
    Fixed::from(<[u8; 32]>::from(Sha256Hash::digest(
        statement.signing_bytes(account),
    )))
}

#[cfg(test)]
#[path = "removals_tests.rs"]
mod tests;
