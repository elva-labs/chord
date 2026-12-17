//! What Android's own code reports, read into the platform's terms. The
//! Android platform reads its Kotlin plugin and the biometric plugin with
//! these; they are kept apart from it so the tests run on any machine.

use serde::Deserialize;

use crate::platform::{Change, Lock, Network, Prompted, Wrapped};

/// What the Kotlin plugin says of the phone.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Told {
    pub locked: bool,
    pub secured: bool,
    pub online: bool,
    pub metered: bool,
}

/// A change the Kotlin plugin reports.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Reported {
    Lock { locked: bool },
    Secured { secured: bool },
    Network { online: bool, metered: bool },
}

impl From<Reported> for Change {
    fn from(reported: Reported) -> Self {
        match reported {
            Reported::Lock { locked } => Change::Lock(lock(locked)),
            Reported::Secured { secured } => Change::Secured(secured),
            Reported::Network { online, metered } => Change::Network(network(online, metered)),
        }
    }
}

pub(crate) fn lock(locked: bool) -> Lock {
    if locked {
        Lock::Locked
    } else {
        Lock::Unlocked
    }
}

pub(crate) fn network(online: bool, metered: bool) -> Network {
    if online {
        Network::Online { metered }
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

    fn parse(json: &str) -> Option<Change> {
        serde_json::from_str::<Reported>(json).ok().map(Into::into)
    }

    #[test]
    fn reported_changes_read_as_the_platform_says_them() {
        assert_eq!(
            parse(r#"{"kind":"lock","locked":true}"#),
            Some(Change::Lock(Lock::Locked))
        );
        assert_eq!(
            parse(r#"{"kind":"secured","secured":false}"#),
            Some(Change::Secured(false))
        );
        assert_eq!(
            parse(r#"{"kind":"network","online":true,"metered":true}"#),
            Some(Change::Network(Network::Online { metered: true }))
        );
        assert_eq!(parse(r#"{"kind":"other"}"#), None);
    }

    #[test]
    fn what_the_phone_is_told_reads_whole() {
        let told: Told = serde_json::from_str(
            r#"{"locked":false,"secured":true,"online":false,"metered":false}"#,
        )
        .unwrap();
        assert_eq!(lock(told.locked), Lock::Unlocked);
        assert!(told.secured);
        assert_eq!(network(told.online, told.metered), Network::Offline);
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
