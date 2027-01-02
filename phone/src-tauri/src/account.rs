//! The account stores and client shared by the app and background work.

use parking_lot::Mutex;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use chord_link::account_api::Api;
use chord_link::account_signin::{device::SystemClock, http::Http, Client};
use chord_link::account_store::{AccountStore, Keychain};

use crate::pairing::{Account, SharedKeychain};

pub fn open(folder: &Path, keychain: Arc<dyn Keychain>, http: Arc<dyn Http>) -> Option<Account> {
    let issuer = crate::stage::configured().issuer?;
    std::fs::create_dir_all(folder).ok()?;
    let store = AccountStore::new(SharedKeychain(keychain), folder);
    let api = Api::without_sign_in(&issuer, http.clone()).ok()?;
    let client = Client::phone(&issuer, http, store.clone(), SystemClock).ok()?;
    Some(Account {
        api,
        store,
        client,
        media: Default::default(),
        calls: CALLS.get_or_init(Default::default).clone(),
    })
}

// Both entry points live in the app process. Sign-out waits through the
// worker's last account check and the synchronous Android post.
static CALLS: OnceLock<Arc<Mutex<()>>> = OnceLock::new();
