//! The account's log of signed removals, as the account design's "Signed
//! removals" sets it out: each statement says that one device removed
//! another, is signed with both halves of the removing device's DSK, and
//! is bound to the statement before it. A machine acts on the removals it
//! has verified whatever the device list says, so a server that goes on
//! listing a removed device cannot let it back in.
//!
//! A device that joined after a new account key knows no key the removals
//! before it verify under. Such a statement is checked only for continuing
//! the log: the head moves past it and the device it names is refused. A
//! server can forge one, and with it only deny a device access. A new
//! account key certifies every device again, so in an honest log these
//! statements come before every one that verifies, and none is taken after
//! one that does.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256 as Sha256Hash};

use super::device::{unsigned, DeviceKeys};
use super::hybrid::verify_hybrid;
use super::wire::{Fixed, Id, RemovalHead, RemovalStatement, Sha256, SigningPublicKey};
use super::Error;

/// How many statements a log may hold for one that does not verify to be
/// added to it. No honest account comes near it, and a server that makes up
/// removals without end grows no machine's log past it.
pub const MOST_UNVERIFIED: usize = 10_000;

/// The statements of an account's log this machine has taken, as the hash
/// of each statement's signed bytes in order and the devices they removed.
/// The hashes let another device's head be checked against the statement
/// this machine holds at that `seq`, which is how a fork of the log shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemovalLog {
    hashes: Vec<Sha256>,
    removed: BTreeSet<Id>,
    /// Those of `removed` that only statements under an account key this
    /// machine does not know name.
    unverified: BTreeSet<Id>,
}

/// How far a page of statements was taken in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// How many statements were added, from the first.
    pub added: usize,
    /// Why the statement after them was not, when one was refused. It and
    /// every statement after it are ignored, since the chain breaks there.
    pub refused: Option<Error>,
}

impl RemovalLog {
    /// A log kept from before: the hash of each statement, from `seq` 1,
    /// and the devices it removed.
    pub fn from_parts(hashes: Vec<Sha256>, removed: impl IntoIterator<Item = Id>) -> Self {
        RemovalLog {
            hashes,
            removed: removed.into_iter().collect(),
            unverified: BTreeSet::new(),
        }
    }

    /// The log with the removals of `devices` marked as unverified. A device
    /// the log does not remove is not marked.
    pub fn with_unverified(mut self, devices: impl IntoIterator<Item = Id>) -> Self {
        self.unverified = devices
            .into_iter()
            .filter(|device| self.removed.contains(device))
            .collect();
        self
    }

    /// The head of what has been taken: its last `seq` and the SHA-256
    /// of that statement's signed bytes.
    pub fn head(&self) -> RemovalHead {
        match self.hashes.last() {
            Some(hash) => RemovalHead {
                seq: u32::try_from(self.hashes.len()).unwrap_or(u32::MAX),
                hash: *hash,
            },
            None => RemovalHead::EMPTY,
        }
    }

    /// The hash of each statement taken, from `seq` 1.
    pub fn hashes(&self) -> &[Sha256] {
        &self.hashes
    }

    /// Whether this log holds `head`: it reaches that `seq`, and the
    /// statement it holds there has that hash. A head beyond this log, or
    /// one whose hash differs from this log's at its `seq`, is not held.
    pub fn holds(&self, head: &RemovalHead) -> bool {
        match head.seq.checked_sub(1) {
            None => head.hash == RemovalHead::EMPTY.hash,
            Some(index) => self.hashes.get(index as usize) == Some(&head.hash),
        }
    }

    /// Whether a statement removed `device`, verified or not.
    pub fn removes(&self, device: &Id) -> bool {
        self.removed.contains(device)
    }

    /// Whether a verified statement removed `device`.
    pub fn removes_verified(&self, device: &Id) -> bool {
        self.removed.contains(device) && !self.unverified.contains(device)
    }

    /// Whether any statement taken was verified.
    fn holds_verified(&self) -> bool {
        self.removed.len() > self.unverified.len()
    }

    /// The devices the statements removed, verified or not.
    pub fn removed(&self) -> impl Iterator<Item = &Id> {
        self.removed.iter()
    }

    /// The devices only unverified statements removed.
    pub fn unverified(&self) -> impl Iterator<Item = &Id> {
        self.unverified.iter()
    }

    /// Verifies `statements`, the next ones of the account's log in order,
    /// and adds each that verifies, stopping at the first that does not. A
    /// statement verifies when it continues the head, its removing device's
    /// certificate is for that device and verifies against one of `aspks`,
    /// the ASPK this machine trusts and those before it that it verified,
    /// both signatures verify with that certificate's DSK, and no verified
    /// statement before it removed the removing device.
    ///
    /// A statement whose certificate verifies against none of `aspks` is
    /// added when it continues the head, and its removal is marked as
    /// unverified, while no statement taken was verified and the log holds
    /// fewer than [`MOST_UNVERIFIED`]. After a verified one it is refused:
    /// it is forged, its certificate was spoiled, or it stands under a newer
    /// account key, and it is read again once the server gives it whole or
    /// that key is followed.
    pub fn take(
        &mut self,
        account: &Id,
        aspks: &[SigningPublicKey],
        statements: &[RemovalStatement],
    ) -> Taken {
        for (added, statement) in statements.iter().enumerate() {
            let verified = match self.verify(account, aspks, statement) {
                Ok(verified) => verified,
                Err(refused) => {
                    return Taken {
                        added,
                        refused: Some(refused),
                    }
                }
            };
            self.hashes.push(statement_hash(account, statement));
            let new = self.removed.insert(statement.removed);
            if verified {
                self.unverified.remove(&statement.removed);
            } else if new {
                self.unverified.insert(statement.removed);
            }
        }
        Taken {
            added: statements.len(),
            refused: None,
        }
    }

    /// Whether `statement`, which may be added, is verified, or stands under
    /// an account key that is none of `aspks`.
    fn verify(
        &self,
        account: &Id,
        aspks: &[SigningPublicKey],
        statement: &RemovalStatement,
    ) -> Result<bool, Error> {
        if !statement.follows(&self.head()) {
            return Err(Error::Chain("a removal does not continue the log"));
        }
        let certificate = statement.by_certificate.as_ref().ok_or(Error::Malformed(
            "removal without its remover's certificate",
        ))?;
        let signed = certificate.signing_bytes();
        if !aspks
            .iter()
            .any(|aspk| verify_hybrid(aspk, &signed, &certificate.signature).is_ok())
        {
            if self.holds_verified() {
                return Err(Error::Chain(
                    "a removal that does not verify follows one that does",
                ));
            }
            if self.hashes.len() >= MOST_UNVERIFIED {
                return Err(Error::Chain("too many removals that do not verify"));
            }
            return Ok(false);
        }
        if certificate.account_id != *account {
            return Err(Error::OtherAccount);
        }
        if certificate.device_id != statement.by {
            return Err(Error::OtherDevice);
        }
        if self.removes_verified(&statement.by) {
            return Err(Error::Chain("a removal is by a device already removed"));
        }
        verify_hybrid(
            &certificate.dsk,
            &statement.signing_bytes(account),
            &statement.signature,
        )?;
        Ok(true)
    }
}

/// A statement that `by`, whose keys these are, removes `removed`,
/// continuing the log at `head`. `created` is the time in the units the
/// API uses for times. No statement continues a head at the last `seq`
/// there is, so one signed after it is refused.
pub fn sign_removal(
    keys: &DeviceKeys,
    account: &Id,
    head: &RemovalHead,
    removed: &Id,
    by: &Id,
    created: u64,
) -> RemovalStatement {
    let mut statement = RemovalStatement {
        seq: head.seq.saturating_add(1),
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
