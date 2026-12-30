//! Bounded connection diagnostics. Entries contain fixed words, durations and counts.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const LIMIT: usize = 32 * 1024;
static WRITING: Mutex<()> = Mutex::new(());

#[derive(Clone)]
pub struct Journal(PathBuf);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    DirectReady,
    DirectJoined,
    DirectEnded,
    Connected,
    Dropped,
    Renewed(usize),
    RenewalFailed,
    CheckQueued,
    CheckSent,
    CheckAnswered,
    CheckExpired,
    UploadReplay,
    UploadStalled,
    NetworkChanged,
    NetworkRenewal,
    NetworkProperties,
    NetworkRepeated,
    NetworkOffline,
    Foreground,
    Background,
    BackgroundClosed,
    SessionEnded,
    ProbeExpired,
    ProbeQueued,
    ProbeAnswered,
    LocalGap,
    PeerGap,
    PeerReconnected,
    PeerGone,
    PeerClosed,
    AuthorizationChanged,
    Stopped,
    BrokerSessionEnded,
    SizeLimit,
    SessionExpired,
    SessionSilent,
    SessionQuitting,
    HandshakeFailed,
    Unreadable,
    AcceptExpired,
    FollowOpen,
    FollowHello,
    FollowList,
    FollowRetry,
    FollowLive,
    FollowReplay,
}

impl Event {
    pub fn ended(end: super::session::End) -> Self {
        use super::session::End;
        use crate::account_crypto::wire::CloseReason;
        match end {
            End::Closed(CloseReason::Gap) => Self::PeerGap,
            End::Close(CloseReason::Gap) => Self::LocalGap,
            End::Closed(CloseReason::Removed | CloseReason::NotAllowed)
            | End::Close(CloseReason::Removed | CloseReason::NotAllowed) => {
                Self::AuthorizationChanged
            }
            End::Closed(CloseReason::TooLarge) | End::Close(CloseReason::TooLarge) => {
                Self::SizeLimit
            }
            End::Closed(CloseReason::Expired) | End::Close(CloseReason::Expired) => {
                Self::SessionExpired
            }
            End::Closed(CloseReason::Quitting) | End::Close(CloseReason::Quitting) => {
                Self::SessionQuitting
            }
            End::Closed(CloseReason::HandshakeFailed)
            | End::Close(CloseReason::HandshakeFailed) => Self::HandshakeFailed,
            End::Closed(CloseReason::Unreadable) | End::Close(CloseReason::Unreadable) => {
                Self::Unreadable
            }
            End::Closed(_) => Self::PeerClosed,
            _ => Self::SessionEnded,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::DirectReady => "direct-ready",
            Self::DirectJoined => "direct-joined",
            Self::DirectEnded => "direct-ended",
            Self::Connected => "connected",
            Self::Dropped => "dropped",
            Self::Renewed(_) => "renewed",
            Self::RenewalFailed => "renewal-failed",
            Self::CheckQueued => "check-queued",
            Self::CheckSent => "check-sent",
            Self::CheckAnswered => "check-answered",
            Self::UploadStalled => "upload-stalled",
            Self::UploadReplay => "upload-replay",
            Self::CheckExpired => "check-expired",
            Self::NetworkChanged => "network-changed",
            Self::NetworkRenewal => "network-renewal",
            Self::NetworkProperties => "network-properties",
            Self::NetworkRepeated => "network-repeated",
            Self::NetworkOffline => "network-offline",
            Self::Foreground => "foreground",
            Self::Background => "background",
            Self::BackgroundClosed => "background-closed",
            Self::SessionEnded => "session-ended local-close",
            Self::ProbeExpired => "session-ended probe-expired",
            Self::ProbeQueued => "probe-queued",
            Self::ProbeAnswered => "probe-answered",
            Self::LocalGap => "session-ended local-gap",
            Self::PeerGap => "session-ended peer-gap",
            Self::PeerReconnected => "peer-reconnected",
            Self::PeerGone => "peer-gone",
            Self::PeerClosed => "session-ended peer-close",
            Self::AuthorizationChanged => "session-ended authorization-changed",
            Self::Stopped => "stopped",
            Self::BrokerSessionEnded => "session-ended broker-drop",
            Self::SizeLimit => "session-ended size-limit",
            Self::SessionSilent => "session-ended peer-silent",
            Self::SessionExpired => "session-ended expired",
            Self::SessionQuitting => "session-ended quitting",
            Self::HandshakeFailed => "session-ended handshake-failed",
            Self::Unreadable => "session-ended unreadable",
            Self::FollowOpen => "follow-open",
            Self::FollowHello => "follow-hello",
            Self::FollowList => "follow-list",
            Self::FollowRetry => "follow-retry",
            Self::FollowLive => "follow-live",
            Self::FollowReplay => "follow-replay",
            Self::AcceptExpired => "session-ended accept-deadline",
        }
    }
}

impl Journal {
    pub fn new(folder: &Path) -> Self {
        Self(folder.join("relay-events.log"))
    }

    pub fn clear(&self) -> io::Result<()> {
        let _writing = WRITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match std::fs::remove_file(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub fn record(&self, event: Event) {
        let _ = self.write(event);
    }

    /// Stage duration contains no account or device identifiers.
    pub fn elapsed(&self, event: Event, elapsed: std::time::Duration) {
        let _ = self.append(event, Some(elapsed));
    }

    fn write(&self, event: Event) -> io::Result<()> {
        self.append(event, None)
    }

    fn append(&self, event: Event, elapsed: Option<std::time::Duration>) -> io::Result<()> {
        let _writing = WRITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let detail = match event {
            Event::Renewed(count) => format!(" {count}"),
            _ => elapsed
                .map(|d| format!(" {}ms", d.as_millis()))
                .unwrap_or_default(),
        };
        let line = format!("{time} {}{detail}\n", event.words());
        let parent = self.0.parent().expect("journal folder");
        std::fs::create_dir_all(parent)?;
        let mut options = std::fs::OpenOptions::new();
        // Write access, since Windows refuses to shorten a file opened for appending alone.
        options.create(true).read(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&self.0)?;
        file.lock()?;
        if file.metadata()?.len() + line.len() as u64 > LIMIT as u64 {
            // Retain complete recent lines, with room for another half file.
            file.seek(SeekFrom::Start(
                file.metadata()?.len().saturating_sub((LIMIT / 2) as u64),
            ))?;
            let mut bytes = Vec::with_capacity(LIMIT / 2);
            (&mut file)
                .take((LIMIT / 2) as u64)
                .read_to_end(&mut bytes)?;
            let start = 0;
            let start = bytes[start..]
                .iter()
                .position(|b| *b == b'\n')
                .map_or(bytes.len(), |at| start + at + 1);
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&bytes[start..])?;
        }
        file.seek(SeekFrom::End(0))?;
        file.write_all(line.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_close_preserves_its_reason_in_the_fixed_journal_words() {
        use crate::account_crypto::wire::CloseReason;
        use crate::relay::session::End;
        let scratch = crate::scratch::Scratch::new("relay-journal-reason");
        let journal = Journal::new(scratch.path());
        journal
            .write(Event::ended(End::Closed(CloseReason::Gap)))
            .unwrap();
        journal
            .write(Event::ended(End::Close(CloseReason::Gap)))
            .unwrap();
        journal
            .write(Event::ended(End::Closed(CloseReason::Removed)))
            .unwrap();
        let log = std::fs::read_to_string(&journal.0).unwrap();
        let words: Vec<_> = log
            .lines()
            .map(|line| line.split_once(' ').unwrap().1)
            .collect();
        assert_eq!(
            words,
            [
                "session-ended peer-gap",
                "session-ended local-gap",
                "session-ended authorization-changed"
            ]
        );
    }

    #[test]
    fn the_journal_is_bounded_and_contains_only_times_and_fixed_words() {
        let scratch = crate::scratch::Scratch::new("relay-journal");
        let journal = Journal::new(scratch.path());
        for _ in 0..2000 {
            journal.write(Event::Connected).unwrap();
        }
        journal.write(Event::NetworkChanged).unwrap();
        let bytes = std::fs::read(&journal.0).unwrap();
        assert!(bytes.len() <= LIMIT);
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.ends_with(" network-changed\n"));
        for line in text.lines() {
            let (time, words) = line.split_once(' ').unwrap();
            assert!(time.parse::<u128>().is_ok());
            assert!(["connected", "network-changed"].contains(&words));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&journal.0).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
