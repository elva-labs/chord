//! That a message a phone left will reach no agent, as a computer tells the
//! account's phones. It travels as an event of a kind the wire does not
//! name, about no project: a phone that does not know it ends it unsaid,
//! since no synced project has that id. Every phone hears of it, and only
//! the one that keeps the message has anything to say.
use crate::account_crypto::wire::*;
use serde::{Deserialize, Serialize};

/// Why it goes to no agent. A newer computer's reason reads as `Refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Why {
    /// It waited longer than one is kept.
    Waited,
    /// Its session is not on the computer any more.
    SessionGone,
    /// The computer it was written to is not one of the account's as it was.
    ComputerGone,
    /// The computer can't read it.
    Unreadable,
    /// Its session goes on on another computer.
    Moved { to: Option<Id> },
    #[serde(other)]
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotSent {
    pub message: Id,
    pub host: Id,
    /// Empty where the computer could not read which one it is for.
    pub session: String,
    pub why: Why,
}

impl NotSent {
    /// The event that says so, created at `now` in seconds.
    pub fn content(&self, now: u64) -> NotificationContent {
        NotificationContent {
            version: NOTIFICATION_CONTENT_VERSION,
            kind: NotificationKind::Unknown,
            host: self.host,
            project: String::new(),
            session: self.session.clone(),
            conversation: None,
            turn: None,
            request: Some(self.message.to_string()),
            title: String::new(),
            text: serde_json::to_string(&self.why).ok(),
            created: now,
            expires: now + NOTIFICATION_SECONDS,
        }
    }

    pub fn read(content: &NotificationContent) -> Option<Self> {
        let is = content.version == NOTIFICATION_CONTENT_VERSION
            && content.kind == NotificationKind::Unknown
            && content.project.is_empty()
            && content.turn.is_none();
        Some(Self {
            message: content.request.as_ref().filter(|_| is)?.parse().ok()?,
            host: content.host,
            session: content.session.clone(),
            why: serde_json::from_str(content.text.as_ref()?).ok()?,
        })
    }
}
