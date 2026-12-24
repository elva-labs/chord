//! The images of a message in the mailbox: their parts are read, checked
//! and written to this machine's disk before the message is claimed, since
//! the account deletes its own with the claim.

use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chord_link::account_crypto::wire::{Id, MessageContent};
use chord_link::account_mail::Fetched;

use super::{lock, Mailbox, Opened, MISSING, REGULAR};
use crate::integrated::{Image, IMAGE_TYPES};
use crate::taken::parts::Kept;
use crate::taken::{Row, Taken};

/// The most bytes of parts kept here of messages that are still in the
/// account. Those of another message are read again when it goes on.
const PARTS_KEPT: u64 = 128 * 1024 * 1024;

/// While messages of this many bytes wait here for their agents, those with
/// images stay in the account.
const WAITING_KEPT: u64 = 256 * 1024 * 1024;

/// What became of the images of a message.
pub(super) enum Images {
    /// They are here, and can be read.
    Here(Vec<Image>),
    /// They are asked for again after this.
    Wait(Duration),
    /// The message does not wait in the account any more.
    Ended,
    /// They can't be read, and never will be.
    Unreadable,
}

enum Read {
    Here,
    Not(Images),
}

impl Mailbox {
    /// Has the images `content` names here, all of them.
    pub(super) fn images(
        &self,
        taken: &Taken,
        opened: &dyn Opened,
        row: &Row,
        (id, from): (&Id, &Id),
        content: &MessageContent,
    ) -> Result<Images, String> {
        if content.images.is_empty() {
            return Ok(Images::Here(vec![]));
        }
        let taken_by_agents = |kind: &str| IMAGE_TYPES.contains(&kind);
        if !(content.images.iter()).all(|image| taken_by_agents(&image.media_type)) {
            return Ok(Images::Unreadable);
        }
        let parts = taken.parts(&row.message)?;
        if parts.iter().any(|kept| !kept.here) {
            if taken.waiting_bytes()? > WAITING_KEPT {
                return Ok(Images::Wait(REGULAR));
            }
            taken.makes_room(&row.message, PARTS_KEPT)?;
        }
        for kept in parts.iter().filter(|kept| !kept.here) {
            match self.read_part(taken, opened, &row.message, id, kept) {
                Read::Here => {}
                Read::Not(why) => return Ok(why),
            }
        }
        kept_images(taken, opened, &row.message, (id, from), content)
    }

    fn read_part(
        &self,
        taken: &Taken,
        opened: &dyn Opened,
        message: &str,
        id: &Id,
        kept: &Kept,
    ) -> Read {
        let read = || opened.part(id, kept.number, &kept.part);
        let fetched = match read() {
            // It may have been changed on its way here.
            Ok(Some(Fetched::Altered)) => read(),
            fetched => fetched,
        };
        Read::Not(match fetched {
            Ok(Some(Fetched::Part(sealed))) => {
                lock(&self.lost).remove(&(message.to_string(), kept.number));
                match taken.keep_part(message, kept.number, &sealed) {
                    Ok(()) => return Read::Here,
                    Err(error) => {
                        eprintln!("chord: an image of a message waits: {error}");
                        Images::Wait(REGULAR)
                    }
                }
            }
            Ok(Some(Fetched::Altered)) => Images::Unreadable,
            Ok(Some(Fetched::Missing)) => {
                let since = *lock(&self.lost)
                    .entry((message.into(), kept.number))
                    .or_insert_with(Instant::now);
                match MISSING.checked_sub(since.elapsed()) {
                    Some(left) if !left.is_zero() => Images::Wait(left),
                    _ => Images::Unreadable,
                }
            }
            Ok(None) => Images::Ended,
            Err(_) => Images::Wait(REGULAR),
        })
    }
}

/// The images of a message whose parts are all here.
pub(super) fn kept_images(
    taken: &Taken,
    opened: &dyn Opened,
    message: &str,
    (id, from): (&Id, &Id),
    content: &MessageContent,
) -> Result<Images, String> {
    if content.images.is_empty() {
        return Ok(Images::Here(vec![]));
    }
    let Some(sealed) = taken.sealed_parts(message)? else {
        return Ok(Images::Wait(REGULAR));
    };
    Ok(match opened.images(id, from, content, &sealed) {
        Ok(Some(images)) => {
            let images = images.into_iter().map(|image| Image {
                media_type: image.media_type,
                data: STANDARD.encode(&*image.bytes),
                at: None,
                picture: None,
            });
            Images::Here(images.collect())
        }
        Ok(None) => Images::Unreadable,
        Err(_) => Images::Wait(REGULAR),
    })
}
