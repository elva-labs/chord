//! What the iPhone answers when asked, read so that whatever it leaves
//! unsaid keeps the app closed.

use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Deserialize;

use super::{lock, network, Report};
use crate::platform::{Change, Lock, Network, Standing};

/// What the Swift plugin says of the phone.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct ToldByIphone {
    pub locked: bool,
    /// None when iOS did not say whether the phone has a passcode.
    #[serde(default)]
    pub secured: Option<bool>,
    pub online: bool,
    pub metered: bool,
    pub identity: u64,
}

impl ToldByIphone {
    /// Unlocked only when the phone says so and the app's lock has heard
    /// of every lock reported before.
    pub fn lock(told: Option<Self>, unheard: &Unheard) -> Lock {
        lock(unheard.any() || told.is_none_or(|told| told.locked))
    }

    /// A phone that does not say whether it has a passcode reads as locked
    /// and not as one without: the app closes, and keeps the words that
    /// removing the passcode erases.
    pub fn standing(told: Option<Self>, unheard: &Unheard) -> Standing {
        let secured = told.and_then(|told| told.secured);
        Standing {
            lock: match secured {
                Some(_) => Self::lock(told, unheard),
                None => Lock::Locked,
            },
            secured: secured.unwrap_or(true),
        }
    }

    pub fn network(&self) -> Network {
        network(self.online, self.metered, self.identity)
    }
}

/// How many times the phone was reported locked without the app's lock
/// having heard of it yet. An app back from being suspended goes on where
/// it stopped, which may be between the two.
#[derive(Debug, Default)]
pub(crate) struct Unheard(AtomicUsize);

impl Unheard {
    pub fn arrived(&self, report: &Report) {
        if *report == Report::Change(Change::Lock(Lock::Locked)) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    pub fn heard(&self, change: Change) {
        if change == Change::Lock(Lock::Locked) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub fn any(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iphone(json: &str) -> Option<ToldByIphone> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn an_iphone_that_says_all_reads_as_it_says() {
        let unheard = Unheard::default();
        let open =
            iphone(r#"{"locked":false,"secured":true,"online":true,"metered":true,"identity":2}"#);
        assert_eq!(
            ToldByIphone::standing(open, &unheard),
            Standing {
                lock: Lock::Unlocked,
                secured: true
            }
        );
        assert_eq!(
            open.unwrap().network(),
            Network::Online {
                metered: true,
                identity: 2
            }
        );
        let bare = iphone(
            r#"{"locked":false,"secured":false,"online":false,"metered":false,"identity":0}"#,
        );
        assert!(!ToldByIphone::standing(bare, &unheard).secured);
        assert_eq!(bare.unwrap().network(), Network::Offline);
    }

    #[test]
    fn an_iphone_that_does_not_say_reads_as_locked_and_not_as_unsecured() {
        let unheard = Unheard::default();
        let closed = Standing {
            lock: Lock::Locked,
            secured: true,
        };
        let unsure = iphone(r#"{"locked":false,"online":true,"metered":false,"identity":1}"#);
        assert_eq!(unsure.unwrap().secured, None);
        assert_eq!(ToldByIphone::standing(unsure, &unheard), closed);
        assert_eq!(ToldByIphone::standing(None, &unheard), closed);
        assert_eq!(ToldByIphone::lock(None, &unheard), Lock::Locked);
    }

    #[test]
    fn an_iphone_reads_as_locked_until_every_lock_reported_is_heard() {
        let unheard = Unheard::default();
        let open =
            iphone(r#"{"locked":false,"secured":true,"online":true,"metered":false,"identity":1}"#);
        let locked = Change::Lock(Lock::Locked);
        unheard.arrived(&Report::Change(locked));
        unheard.arrived(&Report::Change(Change::Foreground(false)));
        unheard.arrived(&Report::Change(locked));
        unheard.heard(locked);
        unheard.heard(Change::Foreground(false));
        assert_eq!(ToldByIphone::lock(open, &unheard), Lock::Locked);
        assert_eq!(ToldByIphone::standing(open, &unheard).lock, Lock::Locked);
        unheard.heard(locked);
        assert_eq!(ToldByIphone::lock(open, &unheard), Lock::Unlocked);
    }
}
