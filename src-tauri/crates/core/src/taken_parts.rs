//! The sealed parts of the images of messages from the mailbox, kept here
//! until their message is claimed and its images are kept with its words.
//! They go with the envelope of their message.

use chord_link::account_crypto::wire::Sha256;
use chord_link::account_mail::Part;
use rusqlite::{params, Connection};

use super::Taken;

/// A part of a message that is written down here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    /// Its number, from 1.
    pub number: u32,
    pub part: Part,
    /// Its envelope is here.
    pub here: bool,
}

/// Writes down which parts `message` has, while its envelope is kept.
pub(super) fn name(conn: &Connection, message: &str, parts: &[Part]) -> rusqlite::Result<()> {
    for (part, number) in parts.iter().zip(1_i64..) {
        conn.execute(
            "INSERT OR IGNORE INTO taken_parts (message, part, sha256, size)
             SELECT message, ?2, ?3, ?4 FROM taken_messages
             WHERE message = ?1 AND sealed IS NOT NULL",
            params![
                message,
                number,
                part.sha256.as_bytes().as_slice(),
                part.size as i64
            ],
        )?;
    }
    Ok(())
}

impl Taken {
    /// The parts of a message whose envelope is kept here, in their order.
    pub(crate) fn parts(&self, message: &str) -> Result<Vec<Kept>, String> {
        self.with(vec![], false, |conn| {
            conn.prepare(
                "SELECT part, sha256, size, sealed IS NOT NULL FROM taken_parts
                 WHERE message = ?1 ORDER BY part",
            )?
            .query_map([message], |row| {
                Ok(Kept {
                    number: row.get(0)?,
                    part: Part {
                        sha256: Sha256::from(row.get::<_, [u8; 32]>(1)?),
                        size: row.get::<_, i64>(2)?.max(0) as u64,
                    },
                    here: row.get(3)?,
                })
            })?
            .collect()
        })
    }

    /// Whether a part of the message is still only in the account.
    pub(crate) fn lacks_parts(&self, message: &str) -> Result<bool, String> {
        Ok(self.parts(message)?.iter().any(|kept| !kept.here))
    }

    /// Keeps the envelope of a part.
    pub(crate) fn keep_part(
        &self,
        message: &str,
        number: u32,
        sealed: &[u8],
    ) -> Result<(), String> {
        self.with((), true, |conn| {
            conn.execute(
                "UPDATE taken_parts SET sealed = ?3 WHERE message = ?1 AND part = ?2",
                params![message, number, sealed],
            )
            .map(|_| ())
        })
    }

    /// The envelopes of all the parts of a message, in their order. `None`
    /// where one is not here.
    pub(crate) fn sealed_parts(&self, message: &str) -> Result<Option<Vec<Vec<u8>>>, String> {
        self.with(None, false, |conn| {
            conn.prepare("SELECT sealed FROM taken_parts WHERE message = ?1 ORDER BY part")?
                .query_map([message], |row| row.get(0))?
                .collect()
        })
    }

    /// The message is about to be claimed, so its parts here may be the only
    /// ones there are until the account says that it was not.
    pub(crate) fn claims_parts(&self, message: &str) -> Result<(), String> {
        self.with((), true, |conn| {
            conn.execute(
                "UPDATE taken_parts SET claiming = 1 WHERE message = ?1",
                [message],
            )
            .map(|_| ())
        })
    }

    /// Lets go of the parts of other messages that are still in the account,
    /// where those here and the ones of `message` are over `most` bytes.
    pub(crate) fn makes_room(&self, message: &str, most: u64) -> Result<(), String> {
        self.with((), true, |conn| {
            conn.execute(
                "UPDATE taken_parts SET sealed = NULL
                 WHERE message <> ?1 AND claiming = 0 AND sealed IS NOT NULL
                   AND (SELECT SUM(size) FROM taken_parts
                        WHERE sealed IS NOT NULL OR message = ?1) > ?2",
                params![message, most as i64],
            )
            .map(|_| ())
        })
    }

    /// The bytes of the messages that wait here with their words and images.
    pub(crate) fn waiting_bytes(&self) -> Result<u64, String> {
        self.with(0, false, |conn| {
            conn.query_row(
                "SELECT COALESCE(SUM(octet_length(body)), 0) FROM taken_messages
                 WHERE body IS NOT NULL",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|bytes| bytes.max(0) as u64)
        })
    }
}
