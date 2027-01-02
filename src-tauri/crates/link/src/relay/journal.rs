//! Bounded connection diagnostics. Entries contain fixed words, durations and counts.

use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LIMIT: usize = 32 * 1024;
static WRITING: Mutex<()> = Mutex::new(());

#[derive(Clone)]
pub struct Journal(PathBuf, Arc<Mutex<HashMap<Direct, Instant>>>);

/// Fixed categories are also the only keys retained for rate limiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direct {
    Disabled,
    Setup,
    Host,
    Phone,
    Peer,
    Hello,
    NoRepair,
    NoPath,
    Negotiated,
    Viewing,
    Unviewed,
    NoSession,
    Locked,
    Background,
    Sleep,
    Network,
    Authority,
    Wait,
    Bridge,
    Offline,
    Transport,
    Untrusted,
    Interface,
    Address,
    Denied,
    Ask,
    Busy,
    Limited,
    Watch,
    Route,
    Bind,
    ListenFailed,
    AcceptFailed,
    DialFailed,
    Offer,
    Stale,
    Changed,
    Invalid,
    Permission,
    Deferred,
    Dial,
    Connect,
    Tls,
    WrongEndpoint,
    Handshake,
    Proof,
    Timeout,
    Join,
    Closed,
    Write,
    Leave,
    Receipt,
    Pong,
    Returned,
    Lost,
    Finish,
    Session,
    Relay,
    Replaced,
}

impl Direct {
    fn words(self) -> &'static str {
        match self {
            Self::Disabled => "direct-disabled",
            Self::Setup => "direct-setup",
            Self::Host => "direct-host",
            Self::Phone => "direct-phone",
            Self::Peer => "direct-peer",
            Self::Hello => "direct-hello",
            Self::NoRepair => "direct-no-repair",
            Self::NoPath => "direct-no-path",
            Self::Negotiated => "direct-negotiated",
            Self::Viewing => "direct-viewing",
            Self::Unviewed => "direct-unviewed",
            Self::NoSession => "direct-no-session",
            Self::Locked => "direct-locked",
            Self::Background => "direct-background",
            Self::Sleep => "direct-sleep",
            Self::Network => "direct-network",
            Self::Authority => "direct-authority",
            Self::Wait => "direct-wait",
            Self::Bridge => "direct-bridge",
            Self::Offline => "direct-offline",
            Self::Transport => "direct-transport",
            Self::Untrusted => "direct-untrusted",
            Self::Interface => "direct-interface",
            Self::Address => "direct-address",
            Self::Denied => "direct-denied",
            Self::Ask => "direct-ask",
            Self::Busy => "direct-busy",
            Self::Limited => "direct-limited",
            Self::Watch => "direct-watch",
            Self::Route => "direct-route",
            Self::ListenFailed => "direct-listen-failed",
            Self::AcceptFailed => "direct-accept-failed",
            Self::DialFailed => "direct-dial-failed",
            Self::Bind => "direct-bind",
            Self::Offer => "direct-offer",
            Self::Stale => "direct-stale",
            Self::Changed => "direct-changed",
            Self::Invalid => "direct-invalid",
            Self::Permission => "direct-permission",
            Self::Deferred => "direct-deferred",
            Self::Dial => "direct-dial",
            Self::Connect => "direct-connect",
            Self::Tls => "direct-tls",
            Self::WrongEndpoint => "direct-wrong-endpoint",
            Self::Handshake => "direct-handshake",
            Self::Proof => "direct-proof",
            Self::Timeout => "direct-timeout",
            Self::Join => "direct-join",
            Self::Closed => "direct-closed",
            Self::Write => "direct-write",
            Self::Leave => "direct-leave",
            Self::Receipt => "direct-receipt",
            Self::Pong => "direct-pong",
            Self::Returned => "direct-returned",
            Self::Lost => "direct-lost",
            Self::Finish => "direct-finish",
            Self::Session => "direct-session",
            Self::Relay => "direct-relay",
            Self::Replaced => "direct-replaced",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryRead {
    Cache,
    Tail,
    Earlier,
    Catchup,
    Reset,
    Gap,
    Failed,
}

impl HistoryRead {
    fn words(self) -> &'static str {
        match self {
            Self::Cache => "cache",
            Self::Tail => "tail",
            Self::Earlier => "earlier",
            Self::Catchup => "catchup",
            Self::Reset => "reset",
            Self::Gap => "gap",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryStart {
    Unknown,
    More,
    Start,
    Cut,
}

impl HistoryStart {
    fn words(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::More => "more",
            Self::Start => "start",
            Self::Cut => "cut",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Direct(Direct),
    DirectReady,
    DirectJoined,
    DirectEnded(Direct),
    Connected,
    DropDeadline,
    DropNetwork,
    DropIdentity,
    DropRenewal,
    DropTransport,
    DropDisconnected,
    DropRefused,
    DropTakeover,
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
    PeerGone(Option<crate::account_crypto::wire::Platform>),
    PeerHold,
    Unpublished,
    PeerTakeover,
    PeerClosed,
    PeerBeforeHello,
    PeerBeforeReply,
    PeerWatch,
    PeerClient,
    PeerAuxiliary,
    LocalFinish,
    InterruptedFinish,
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
    OpenTimeout(crate::relay_client::follow::Stage),
    History(HistoryRead, HistoryStart),
    ConversationDrawn {
        drawn: u32,
        cache: Option<u32>,
        follow: Option<u32>,
        snapshot: Option<u32>,
        history: Option<u32>,
    },
    StreamRenewal,
    OpenRenewal,
    FollowOpen,
    FollowHello,
    FollowList,
    FollowRetry,
    FollowLive,
    FollowReplay,
}

impl Event {
    pub fn dropped(ending: &super::mqtt::Ending) -> Self {
        use super::mqtt::Ending;
        match ending {
            Ending::NotAuthorized => Self::DropRefused,
            Ending::TakenOver => Self::DropTakeover,
            Ending::Dropped(_) => Self::DropTransport,
            Ending::Disconnected => Self::DropDisconnected,
        }
    }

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
            Self::Direct(reason) => reason.words(),
            Self::DirectReady => "direct-ready",
            Self::DirectJoined => "direct-joined",
            Self::DirectEnded(_) => "direct-ended",
            Self::Connected => "connected",
            Self::DropDeadline => "dropped deadline",
            Self::DropNetwork => "dropped network",
            Self::DropIdentity => "dropped identity",
            Self::DropRenewal => "dropped renewal",
            Self::DropTransport => "dropped transport",
            Self::DropDisconnected => "dropped disconnected",
            Self::DropRefused => "dropped refused",
            Self::DropTakeover => "dropped takeover",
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
            Self::PeerTakeover => "peer-takeover",
            Self::PeerHold => "peer-hold",
            Self::Unpublished => "open-not-published",
            Self::PeerGone(platform) => {
                use crate::account_crypto::wire::Platform;
                match platform {
                    Some(Platform::Android | Platform::Ios) => "peer-gone phone",
                    Some(_) => "peer-gone computer",
                    None => "peer-gone unknown",
                }
            }
            Self::PeerBeforeHello => "session-ended peer-close before-hello",
            Self::PeerBeforeReply => "session-ended peer-close before-reply",
            Self::PeerWatch => "session-ended peer-close watch",
            Self::PeerClient => "session-ended peer-close client",
            Self::PeerAuxiliary => "session-ended peer-close auxiliary",
            Self::LocalFinish => "session-ended local-finish",
            Self::InterruptedFinish => "session-ended interrupted-finish",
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
            Self::OpenTimeout(stage) => {
                use crate::relay_client::follow::Stage;
                match stage {
                    Stage::Accept => "open-timeout accept",
                    Stage::Hello => "open-timeout hello",
                    Stage::List => "open-timeout list",
                    Stage::Replay => "open-timeout replay",
                }
            }
            Self::History(..) => "history",
            Self::ConversationDrawn { .. } => "conversation-drawn",
            Self::StreamRenewal => "stream-renewal",
            Self::OpenRenewal => "open-renewal",
            Self::AcceptExpired => "session-ended accept-deadline",
        }
    }
}

impl Journal {
    pub fn new(folder: &Path) -> Self {
        Self(folder.join("relay-events.log"), Default::default())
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

    pub fn direct(&self, reason: Direct) {
        self.direct_at(reason, Instant::now());
    }

    fn direct_at(&self, reason: Direct, now: Instant) {
        let mut recent = self
            .1
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if recent
            .get(&reason)
            .is_some_and(|at| now.duration_since(*at) < Duration::from_secs(60))
        {
            return;
        }
        recent.insert(reason, now);
        drop(recent);
        self.record(Event::Direct(reason));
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
            Event::History(read, start) => format!(" {} {}", read.words(), start.words()),
            Event::ConversationDrawn {
                drawn,
                cache,
                follow,
                snapshot,
                history,
            } => {
                let ms =
                    |value: Option<u32>| value.map_or_else(|| "-".to_owned(), |n| format!("{n}ms"));
                format!(
                    " {drawn}ms cache {} follow {} snapshot {} history {}",
                    ms(cache),
                    ms(follow),
                    ms(snapshot),
                    ms(history)
                )
            }
            Event::DirectEnded(reason) => format!(" {}", reason.words()),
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
    fn drops_and_departures_use_only_fixed_categories() {
        use crate::account_crypto::wire::Platform;
        use crate::relay::mqtt::Ending;
        assert_eq!(
            Event::dropped(&Ending::Dropped("private detail".into())).words(),
            "dropped transport"
        );
        assert_eq!(
            Event::PeerGone(Some(Platform::Android)).words(),
            "peer-gone phone"
        );
        assert_eq!(
            Event::PeerGone(Some(Platform::Macos)).words(),
            "peer-gone computer"
        );
        assert_eq!(Event::PeerGone(None).words(), "peer-gone unknown");
    }

    #[test]
    fn every_link_end_has_its_reason_even_when_repeated() {
        let scratch = crate::scratch::Scratch::new("direct-end");
        let journal = Journal::new(scratch.path());
        for reason in [Direct::Finish, Direct::Receipt, Direct::Receipt] {
            journal.record(Event::DirectEnded(reason));
        }
        let text = std::fs::read_to_string(&journal.0).unwrap();
        assert_eq!(
            text.lines()
                .map(|line| line.split_once(' ').unwrap().1)
                .collect::<Vec<_>>(),
            [
                "direct-ended direct-finish",
                "direct-ended direct-receipt",
                "direct-ended direct-receipt"
            ]
        );
    }

    #[test]
    fn history_only_accepts_fixed_categories() {
        let scratch = crate::scratch::Scratch::new("history-journal");
        let journal = Journal::new(scratch.path());
        journal
            .write(Event::History(HistoryRead::Earlier, HistoryStart::More))
            .unwrap();
        let log = std::fs::read_to_string(&journal.0).unwrap();
        assert_eq!(log.split_once(' ').unwrap().1, "history earlier more\n");
        assert!(serde_json::from_str::<HistoryStart>(r#""some text""#).is_err());
    }

    #[test]
    fn direct_reasons_are_limited_independently_across_clones() {
        let scratch = crate::scratch::Scratch::new("direct-journal");
        let journal = Journal::new(scratch.path());
        let now = Instant::now();
        for _ in 0..100 {
            journal.direct_at(Direct::Authority, now);
            journal.clone().direct_at(Direct::NoPath, now);
        }
        journal.direct_at(Direct::Authority, now + Duration::from_secs(60));
        let text = std::fs::read_to_string(&journal.0).unwrap();
        assert_eq!(
            text.lines()
                .map(|line| line.split_once(' ').unwrap().1)
                .collect::<Vec<_>>(),
            ["direct-authority", "direct-no-path", "direct-authority"]
        );
    }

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
