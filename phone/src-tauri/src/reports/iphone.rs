//! What the iPhone answers when asked, read so that whatever it leaves
//! unsaid keeps the app closed.

use serde::Deserialize;

use super::{lock, network};
use crate::platform::{Lock, Network, Standing};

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
    /// Unlocked only when the phone says so.
    pub fn lock(told: Option<Self>) -> Lock {
        lock(told.is_none_or(|told| told.locked))
    }

    /// A phone that does not say whether it has a passcode reads as locked
    /// and not as one without: the app closes, and keeps the words that
    /// removing the passcode erases.
    pub fn standing(told: Option<Self>) -> Standing {
        let secured = told.and_then(|told| told.secured);
        Standing {
            lock: match secured {
                Some(_) => Self::lock(told),
                None => Lock::Locked,
            },
            secured: secured.unwrap_or(true),
        }
    }

    pub fn network(&self) -> Network {
        network(self.online, self.metered, self.identity)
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
        let open =
            iphone(r#"{"locked":false,"secured":true,"online":true,"metered":true,"identity":2}"#);
        assert_eq!(
            ToldByIphone::standing(open),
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
        assert!(!ToldByIphone::standing(bare).secured);
        assert_eq!(bare.unwrap().network(), Network::Offline);
    }

    #[test]
    fn an_iphone_that_does_not_say_reads_as_locked_and_not_as_unsecured() {
        let closed = Standing {
            lock: Lock::Locked,
            secured: true,
        };
        let unsure = iphone(r#"{"locked":false,"online":true,"metered":false,"identity":1}"#);
        assert_eq!(unsure.unwrap().secured, None);
        assert_eq!(ToldByIphone::standing(unsure), closed);
        assert_eq!(ToldByIphone::standing(None), closed);
        assert_eq!(ToldByIphone::lock(None), Lock::Locked);
    }
}
