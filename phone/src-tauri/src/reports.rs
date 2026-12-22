//! What the phone's own code reports, read into the platform's terms. The
//! Android platform reads its Kotlin plugin with these, the iPhone's its
//! Swift plugin, and both the biometric plugin; they are kept apart from
//! them so the tests run on any machine.

use serde::Deserialize;

use crate::platform::{Change, Lock, Network, Prompted, Wrapped};

#[cfg(any(test, target_os = "ios"))]
pub(crate) mod iphone;

/// What the Kotlin plugin says of the phone.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Told {
    pub locked: bool,
    pub secured: bool,
    pub online: bool,
    pub metered: bool,
    #[serde(default)]
    pub identity: u64,
}

/// What the app's own plugin reports as it happens.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Reported {
    Foreground {
        foreground: bool,
    },
    Lock {
        locked: bool,
    },
    Secured {
        secured: bool,
    },
    Network {
        online: bool,
        metered: bool,
        #[serde(default)]
        identity: u64,
    },
    Settled {
        cover: i32,
    },
}

/// A report in the platform's terms.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Report {
    Change(Change),
    /// Every change the phone held back while the app was away has been
    /// reported, so the cover with this number can go once the page has
    /// heard them.
    Settled(i32),
}

impl From<Reported> for Report {
    fn from(reported: Reported) -> Self {
        Report::Change(match reported {
            Reported::Foreground { foreground } => Change::Foreground(foreground),
            Reported::Lock { locked } => Change::Lock(lock(locked)),
            Reported::Secured { secured } => Change::Secured(secured),
            Reported::Network {
                online,
                metered,
                identity,
            } => Change::Network(network(online, metered, identity)),
            Reported::Settled { cover } => return Report::Settled(cover),
        })
    }
}

pub(crate) fn lock(locked: bool) -> Lock {
    if locked {
        Lock::Locked
    } else {
        Lock::Unlocked
    }
}

pub(crate) fn network(online: bool, metered: bool, identity: u64) -> Network {
    if online {
        Network::Online { metered, identity }
    } else {
        Network::Offline
    }
}

/// The name a wrapped key is kept under in the store.
pub(crate) fn kept_name(wrapped: &Wrapped) -> String {
    let hex: String = wrapped.0.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("phone-wrapped-{hex}")
}

/// The prompt's answer from the code the biometric plugin rejects with.
pub(crate) fn prompted(code: Option<&str>) -> Prompted {
    match code {
        Some("authenticationFailed" | "biometryLockout") => Prompted::Failed,
        _ => Prompted::Cancelled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Option<Report> {
        serde_json::from_str::<Reported>(json).ok().map(Into::into)
    }

    #[test]
    fn reported_changes_read_as_the_platform_says_them() {
        assert_eq!(
            parse(r#"{"kind":"lock","locked":true}"#),
            Some(Report::Change(Change::Lock(Lock::Locked)))
        );
        assert_eq!(
            parse(r#"{"kind":"secured","secured":false}"#),
            Some(Report::Change(Change::Secured(false)))
        );
        assert_eq!(
            parse(r#"{"kind":"network","online":true,"metered":true}"#),
            Some(Report::Change(Change::Network(Network::Online {
                metered: true,
                identity: 0
            })))
        );
        assert_eq!(
            parse(r#"{"kind":"settled","cover":3}"#),
            Some(Report::Settled(3))
        );
        assert_eq!(parse(r#"{"kind":"other"}"#), None);
    }

    #[test]
    fn network_identity_survives_the_android_report() {
        assert_eq!(
            parse(r#"{"kind":"network","online":true,"metered":false,"identity":123}"#),
            Some(Report::Change(Change::Network(Network::Online {
                metered: false,
                identity: 123
            })))
        );
    }

    #[test]
    fn what_the_phone_is_told_reads_whole() {
        let told: Told = serde_json::from_str(
            r#"{"locked":false,"secured":true,"online":false,"metered":false}"#,
        )
        .unwrap();
        assert_eq!(lock(told.locked), Lock::Unlocked);
        assert!(told.secured);
        assert_eq!(
            network(told.online, told.metered, told.identity),
            Network::Offline
        );
    }

    #[test]
    fn only_a_failed_try_is_a_failure() {
        assert_eq!(prompted(Some("authenticationFailed")), Prompted::Failed);
        assert_eq!(prompted(Some("biometryLockout")), Prompted::Failed);
        assert_eq!(prompted(Some("userCancel")), Prompted::Cancelled);
        assert_eq!(prompted(Some("systemCancel")), Prompted::Cancelled);
        assert_eq!(prompted(None), Prompted::Cancelled);
    }

    #[test]
    fn a_wrapped_key_is_kept_under_its_name_in_hex() {
        assert_eq!(
            kept_name(&Wrapped(vec![0x00, 0xab, 0x10])),
            "phone-wrapped-00ab10"
        );
    }
}
