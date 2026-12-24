//! The seam over the operating system's keychain: named items of bytes under
//! one service name. [`SystemKeychain`] is the Keychain on macOS, the
//! Credential Manager on Windows, the Secret Service on Linux, the data
//! protection keychain on iOS and the Keystore on Android.
//! [`FileKeychain`] keeps the items in files, for `chord-remote` on a
//! machine with no keychain of its own.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

/// Names the account's items in the keychain. It stays as it is, whatever
/// the app's identifier is, since items kept under it are found by it alone.
/// macOS also keeps with each item which apps may read it, known by their
/// signature and identifier, and asks the user before another reads it. A
/// user who says no leaves the item as it was, and the read fails with
/// [`KeychainError::Refused`].
const SERVICE: &str = "com.elva-labs.chord.account";

/// The service the account's items are kept under. A debug build takes a name
/// of its own and never reads or writes the installed app's items.
pub fn service_name() -> String {
    let build = if cfg!(debug_assertions) { ".dev" } else { "" };
    format!("{SERVICE}{build}")
}

/// Names `chord-remote`'s items in a system keychain, apart from the app's,
/// so that the two never share an item on the same machine.
const REMOTE_SERVICE: &str = "com.elva-labs.chord.remote";

/// The service `chord-remote`'s items are kept under where it uses the
/// system keychain. A debug build takes a name of its own, as for
/// [`service_name`].
pub fn remote_service_name() -> String {
    let build = if cfg!(debug_assertions) { ".dev" } else { "" };
    format!("{REMOTE_SERVICE}{build}")
}

/// Names the keys of the permission reviewers the user configured, apart
/// from the account's items, which come and go with the account.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
const REVIEWER_SERVICE: &str = "com.elva-labs.chord.reviewers";

/// The keychain the permission reviewers' keys are kept in. The app, `app`,
/// uses the system's. `chord-remote` uses the system's too where it takes a
/// write, under a service of its own, and otherwise files of the user's own
/// in `remote/reviewers` in `folder`, the app's folder.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub fn for_reviewers(
    folder: &std::path::Path,
    app: bool,
) -> Result<Arc<dyn Keychain>, KeychainError> {
    let build = if cfg!(debug_assertions) { ".dev" } else { "" };
    if app {
        let system = SystemKeychain::for_service(format!("{REVIEWER_SERVICE}{build}"))?;
        return Ok(Arc::new(system));
    }
    let service = format!("{REVIEWER_SERVICE}.remote{build}");
    #[cfg(unix)]
    {
        let system = if files_only() {
            None
        } else {
            SystemKeychain::for_service(service).ok()
        };
        Ok(Arc::new(SystemOrFiles {
            system,
            files: FileKeychain::new(&folder.join("remote").join("reviewers"))?,
        }))
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(Arc::new(SystemKeychain::for_service(service)?))
    }
}

/// Items kept in a system keychain where it takes a write, and in files
/// where it does not, as a locked one or a machine without one. Files that
/// hold an item are where it is read.
#[cfg(any(target_os = "macos", target_os = "linux"))]
struct SystemOrFiles<S> {
    system: Option<S>,
    files: FileKeychain,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl<S: Keychain> Keychain for SystemOrFiles<S> {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
        match (self.files.get(name)?, &self.system) {
            (None, Some(system)) => system.get(name),
            (found, _) => Ok(found),
        }
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
        match &self.system {
            Some(system) if system.set(name, value).is_ok() => self.files.delete(name),
            _ => self.files.set(name, value),
        }
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        // Either may hold it, so both are tried before one that fails is
        // told of.
        let in_system = match &self.system {
            Some(system) => system.delete(name),
            None => Ok(()),
        };
        self.files.delete(name).and(in_system)
    }

    fn item_limit(&self) -> usize {
        self.files.item_limit()
    }
}

/// Set in a debug build's environment, `chord-remote` keeps its items in
/// files and never asks the system keychain, which is not in the home a
/// test gives it.
pub const FILES_ONLY_VAR: &str = "CHORD_REMOTE_KEYCHAIN_IN_FILES";

/// Whether `chord-remote` keeps its items in files alone: a debug build run
/// with [`FILES_ONLY_VAR`] set.
pub fn files_only() -> bool {
    cfg!(debug_assertions) && std::env::var_os(FILES_ONLY_VAR).is_some()
}

/// The keychain an [`AccountStore`](super::AccountStore) keeps its items in.
pub trait Keychain: Send + Sync {
    /// The item's bytes, or `None` when there is no such item. An item that
    /// is there and cannot be read is an error.
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError>;

    /// Creates the item or replaces its bytes, as a whole or not at all.
    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError>;

    /// Removes the item. Removing one that is not there succeeds.
    fn delete(&self, name: &str) -> Result<(), KeychainError>;

    /// Clears this service without consulting its account index. Only an
    /// application owning the service offers this. Recovery markers in
    /// `retain` stay until the caller has confirmed deletion completed.
    fn clear_service(&self, _retain: &[&str]) -> Option<Result<(), KeychainError>> {
        None
    }

    /// The most bytes one item holds.
    fn item_limit(&self) -> usize;
}

/// Why the keychain did not do what it was asked. The text is the
/// platform's and never holds an item's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainError {
    /// There is no keychain to talk to.
    Unavailable(String),
    /// The keychain is locked, or access to it was refused.
    Locked(String),
    /// The user said no when the system asked whether the app may use an
    /// item, so asking again would show them the question again.
    Refused(String),
    /// Anything else the platform reports.
    Failed(String),
    /// The folder `chord-remote` keeps its items in where it has no system
    /// keychain could not be read or written, in words.
    Files(String),
}

impl fmt::Display for KeychainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(target_os = "linux")]
            KeychainError::Unavailable(why) => write!(
                f,
                "Chord keeps your account's keys in the Secret Service, and none answered. \
                 Start one, such as GNOME Keyring or KWallet, and try again. ({why})"
            ),
            #[cfg(not(target_os = "linux"))]
            KeychainError::Unavailable(why) => {
                write!(f, "the system keychain is not available: {why}")
            }
            KeychainError::Locked(why) | KeychainError::Refused(why) => {
                write!(f, "the system keychain is locked or refused access: {why}")
            }
            KeychainError::Failed(why) => write!(f, "the system keychain failed: {why}"),
            KeychainError::Files(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for KeychainError {}

/// The last time the user refused the keychain, for as long as it stands.
/// Clones are the same memory.
#[derive(Clone, Default)]
pub(super) struct Refusal(Arc<Mutex<Option<KeychainError>>>);

impl Refusal {
    fn kept(&self) -> MutexGuard<'_, Option<KeychainError>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets the refusal, and says whether there was one.
    pub(super) fn forget(&self) -> bool {
        self.kept().take().is_some()
    }
}

/// A keychain that is not asked again once the user has refused it: every
/// call after that fails with the same refusal until it is forgotten. The
/// account is read again and again in the background, and each read would
/// otherwise put the system's question back on the screen.
pub(super) struct Remembering<K> {
    pub(super) keychain: K,
    pub(super) refusal: Refusal,
}

impl<K: Keychain> Remembering<K> {
    fn call<T>(
        &self,
        call: impl FnOnce(&K) -> Result<T, KeychainError>,
    ) -> Result<T, KeychainError> {
        if let Some(refused) = &*self.refusal.kept() {
            return Err(refused.clone());
        }
        // The memory is not held while the system may be asking the user.
        let answer = call(&self.keychain);
        if let Err(refused @ KeychainError::Refused(_)) = &answer {
            *self.refusal.kept() = Some(refused.clone());
        }
        answer
    }
}

impl<K: Keychain> Keychain for Remembering<K> {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
        self.call(|keychain| keychain.get(name))
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
        self.call(|keychain| keychain.set(name, value))
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        self.call(|keychain| keychain.delete(name))
    }

    fn item_limit(&self) -> usize {
        self.keychain.item_limit()
    }
}

#[cfg(unix)]
mod file;
#[cfg(unix)]
pub use file::FileKeychain;

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub use system::SystemKeychain;

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
mod system {
    use std::sync::Arc;

    use keyring_core::{CredentialStore, Entry, Error};
    use zeroize::Zeroizing;

    use super::{service_name, Keychain, KeychainError};

    /// The operating system's keychain. Its calls block, and may wait for the
    /// user to unlock it or allow access, so they are made off any thread
    /// that must stay responsive and outside an async runtime.
    pub struct SystemKeychain {
        store: Arc<CredentialStore>,
        service: String,
    }

    impl SystemKeychain {
        /// This build's items in the system keychain. On Linux this fails
        /// with [`KeychainError::Unavailable`] when no Secret Service
        /// answers; there is nowhere else the keys are kept.
        pub fn new() -> Result<Self, KeychainError> {
            Self::for_service(service_name())
        }

        pub(crate) fn for_service(service: String) -> Result<Self, KeychainError> {
            Ok(SystemKeychain {
                store: platform_store()?,
                service,
            })
        }

        fn entry(&self, name: &str) -> Result<Entry, KeychainError> {
            // A credential Windows keeps for this machine only: the default
            // roams with a domain profile, and device keys belong to one
            // machine.
            #[cfg(target_os = "windows")]
            let modifiers = Some(std::collections::HashMap::from([("persistence", "local")]));
            #[cfg(target_os = "ios")]
            let modifiers = Some(std::collections::HashMap::from([(
                "access-policy",
                "when-unlocked-this-device-only",
            )]));
            #[cfg(not(any(target_os = "windows", target_os = "ios")))]
            let modifiers: Option<std::collections::HashMap<&str, &str>> = None;
            self.store
                .build(&self.service, name, modifiers.as_ref())
                .map_err(explain)
        }
    }

    #[cfg(target_os = "macos")]
    fn platform_store() -> Result<Arc<CredentialStore>, KeychainError> {
        let store = apple_native_keyring_store::keychain::Store::new().map_err(unavailable)?;
        Ok(store)
    }

    #[cfg(target_os = "windows")]
    fn platform_store() -> Result<Arc<CredentialStore>, KeychainError> {
        let store = windows_native_keyring_store::Store::new().map_err(unavailable)?;
        Ok(store)
    }

    #[cfg(target_os = "linux")]
    fn platform_store() -> Result<Arc<CredentialStore>, KeychainError> {
        let store = zbus_secret_service_keyring_store::Store::new().map_err(unavailable)?;
        Ok(store)
    }

    #[cfg(target_os = "ios")]
    fn platform_store() -> Result<Arc<CredentialStore>, KeychainError> {
        let store = apple_native_keyring_store::protected::Store::new_with_configuration(
            &std::collections::HashMap::from([("cloud-sync", "false")]),
        )
        .map_err(unavailable)?;
        Ok(store)
    }

    /// The Keystore, through the context the app gave the NDK before the
    /// first call; without it this fails rather than guessing one.
    #[cfg(target_os = "android")]
    fn platform_store() -> Result<Arc<CredentialStore>, KeychainError> {
        let store = android_native_keyring_store::Store::new().map_err(unavailable)?;
        Ok(store)
    }

    fn unavailable(error: Error) -> KeychainError {
        let (KeychainError::Unavailable(why)
        | KeychainError::Locked(why)
        | KeychainError::Refused(why)
        | KeychainError::Failed(why)
        | KeychainError::Files(why)) = explain(error);
        KeychainError::Unavailable(why)
    }

    /// The Security framework's code for an error.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn status(why: &(dyn std::error::Error + Send + Sync + 'static)) -> Option<i32> {
        why.downcast_ref::<security_framework::base::Error>()
            .map(|why| why.code())
    }

    /// The error in words. Only the platform's own failures are quoted: the
    /// other variants can carry an item's bytes.
    fn explain(error: Error) -> KeychainError {
        match error {
            // `errSecInteractionNotAllowed`: the keychain is locked and the
            // system could not ask the user.
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            Error::PlatformFailure(why) if status(&*why) == Some(-25308) => {
                KeychainError::Locked(why.to_string())
            }
            // `errSecAuthFailed` and `errSecUserCanceled`: the user was
            // asked and said no.
            #[cfg(target_os = "macos")]
            Error::PlatformFailure(why) if matches!(status(&*why), Some(-25293 | -128)) => {
                KeychainError::Refused(why.to_string())
            }
            // The Secret Service has no default collection to keep items in.
            #[cfg(target_os = "linux")]
            Error::NoStorageAccess(why)
                if matches!(
                    why.downcast_ref::<secret_service::Error>(),
                    Some(secret_service::Error::NoResult)
                ) =>
            {
                KeychainError::Unavailable(why.to_string())
            }
            Error::NoStorageAccess(why) => KeychainError::Locked(why.to_string()),
            Error::PlatformFailure(why) => KeychainError::Failed(why.to_string()),
            Error::TooLong(what, limit) => {
                KeychainError::Failed(format!("{what} is longer than {limit}"))
            }
            Error::Ambiguous(_) => {
                KeychainError::Failed("more than one item has the same name".into())
            }
            _ => KeychainError::Failed("the request was not accepted".into()),
        }
    }

    #[cfg(target_os = "ios")]
    impl SystemKeychain {
        fn service_query(&self) -> security_framework::item::ItemSearchOptions {
            use security_framework::item::{CloudSync, ItemClass, ItemSearchOptions};

            let mut query = ItemSearchOptions::new();
            query
                .class(ItemClass::generic_password())
                .service(&self.service)
                .cloud_sync(CloudSync::MatchSyncAny);
            query
        }

        fn clear_ios(&self, retain: &[&str]) -> Result<(), KeychainError> {
            use security_framework::item::Limit;

            fn checked<T: Default>(
                result: security_framework::base::Result<T>,
            ) -> Result<T, KeychainError> {
                match result {
                    Ok(value) => Ok(value),
                    Err(error) if error.code() == objc2_security::errSecItemNotFound => {
                        Ok(T::default())
                    }
                    Err(error) => Err(explain(Error::PlatformFailure(Box::new(error)))),
                }
            }

            // First launch deletes the whole service in a single SecItemDelete,
            // without reading any item or relying on the account index.
            if retain.is_empty() {
                return checked(self.service_query().delete());
            }

            // Account recovery keeps its markers until the wipe completes.
            // Ask only for attributes, including items requiring authentication.
            let items = checked(
                self.service_query()
                    .load_attributes(true)
                    .limit(Limit::All)
                    .search(),
            )?;
            // SAFETY: Security provides this immutable string for the process lifetime.
            let account: &objc2_core_foundation::CFString =
                unsafe { objc2_security::kSecAttrAccount };
            let account = account.to_string();
            for item in items {
                let name = item
                    .simplify_dict()
                    .and_then(|mut attrs| attrs.remove(&account))
                    .ok_or_else(|| KeychainError::Failed("a service item has no account".into()))?;
                if !retain.contains(&name.as_str()) {
                    checked(self.service_query().account(&name).delete())?;
                }
            }
            Ok(())
        }
    }

    impl Keychain for SystemKeychain {
        #[cfg(target_os = "ios")]
        fn clear_service(&self, retain: &[&str]) -> Option<Result<(), KeychainError>> {
            Some(self.clear_ios(retain))
        }

        #[cfg(target_os = "android")]
        fn clear_service(&self, retain: &[&str]) -> Option<Result<(), KeychainError>> {
            Some((|| {
                for entry in self
                    .store
                    .search(&std::collections::HashMap::new())
                    .map_err(explain)?
                {
                    let (service, user) = entry.get_specifiers().ok_or_else(|| {
                        KeychainError::Failed("a service item has no specifier".into())
                    })?;
                    if service == self.service && !retain.contains(&user.as_str()) {
                        match entry.delete_credential() {
                            Ok(()) | Err(Error::NoEntry) => {}
                            Err(error) => return Err(explain(error)),
                        }
                    }
                }
                Ok(())
            })())
        }

        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
            match self.entry(name)?.get_secret() {
                Ok(value) => Ok(Some(Zeroizing::new(value))),
                Err(Error::NoEntry) => Ok(None),
                Err(error) => Err(explain(error)),
            }
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
            self.entry(name)?.set_secret(value).map_err(explain)
        }

        fn delete(&self, name: &str) -> Result<(), KeychainError> {
            match self.entry(name)?.delete_credential() {
                Ok(()) | Err(Error::NoEntry) => Ok(()),
                Err(error) => Err(explain(error)),
            }
        }

        fn item_limit(&self) -> usize {
            // `CRED_MAX_CREDENTIAL_BLOB_SIZE`. The others set no limit an
            // account's record comes near.
            if cfg!(target_os = "windows") {
                5 * 512
            } else {
                usize::MAX
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[cfg(target_os = "ios")]
        #[test]
        fn ios_storage_device_only_and_service_wipe() {
            use objc2_security::{
                kSecAttrAccessible, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            };
            use security_framework::item::CloudSync;

            struct Scratch(SystemKeychain);
            impl Drop for Scratch {
                fn drop(&mut self) {
                    let _ = self.0.service_query().delete();
                }
            }
            let scratch = || {
                Scratch(
                    SystemKeychain::for_service(format!("chord.test.{}", uuid::Uuid::new_v4()))
                        .unwrap(),
                )
            };
            let first = scratch();
            let other = scratch();
            let chain = &first.0;
            other.0.set("one", b"other").unwrap();
            for value in [b"new", b"two"] {
                chain.set("one", value).unwrap();
                let items = chain
                    .service_query()
                    .account("one")
                    .cloud_sync(CloudSync::MatchSyncNo)
                    .load_attributes(true)
                    .search()
                    .unwrap();
                let attrs = items[0].simplify_dict().unwrap();
                // SAFETY: Both are immutable Security framework string constants.
                let (key, class) = unsafe {
                    (
                        kSecAttrAccessible,
                        kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                    )
                };
                assert_eq!(attrs.get(&key.to_string()), Some(&class.to_string()));
                assert_eq!(chain.get("one").unwrap().unwrap().as_slice(), value);
            }
            chain.set("marker", b"keep").unwrap();
            chain.clear_service(&["marker"]).unwrap().unwrap();
            assert!(chain.get("one").unwrap().is_none());
            assert!(chain.get("marker").unwrap().is_some());
            chain.set("unindexed", b"leftover").unwrap();
            chain.clear_service(&[]).unwrap().unwrap();
            assert_eq!(
                chain
                    .service_query()
                    .load_attributes(true)
                    .search()
                    .unwrap_err()
                    .code(),
                objc2_security::errSecItemNotFound
            );
            chain.clear_service(&[]).unwrap().unwrap();
            assert_eq!(other.0.get("one").unwrap().unwrap().as_slice(), b"other");
            other.0.clear_service(&[]).unwrap().unwrap();
        }

        type Kind = fn(String) -> KeychainError;

        #[test]
        fn platform_errors_are_told_apart() {
            let failed: Kind = KeychainError::Failed;
            let locked: Kind = KeychainError::Locked;
            let plain = || Box::<dyn std::error::Error + Send + Sync>::from("why");
            // Only macOS and Linux have errors of their own to add.
            #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(unused_mut))]
            let mut table = vec![
                (Error::NoStorageAccess(plain()), locked),
                (Error::PlatformFailure(plain()), failed),
                (Error::TooLong("name".into(), 1), failed),
                (Error::BadEncoding(b"secret".to_vec()), failed),
            ];
            #[cfg(target_os = "macos")]
            let refused: Kind = KeychainError::Refused;
            #[cfg(target_os = "macos")]
            for (code, kind) in [
                (-25308, locked),
                (-25293, refused),
                (-128, refused),
                (-50, failed),
            ] {
                let why = security_framework::base::Error::from_code(code);
                table.push((Error::PlatformFailure(Box::new(why)), kind));
            }
            #[cfg(target_os = "linux")]
            {
                use secret_service::Error as Service;
                let unavailable: Kind = KeychainError::Unavailable;
                for (why, kind) in [
                    (Service::NoResult, unavailable),
                    (Service::Locked, locked),
                    (Service::Prompt, locked),
                ] {
                    table.push((Error::NoStorageAccess(Box::new(why)), kind));
                }
            }
            for (error, kind) in table {
                let shown = format!("{error:?}");
                let explained = explain(error);
                assert_eq!(
                    std::mem::discriminant(&explained),
                    std::mem::discriminant(&kind(String::new())),
                    "{shown}"
                );
                assert!(!explained.to_string().contains("secret"), "{shown}");
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use memory::MemoryKeychain;

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod system_or_files_tests {
    use super::*;

    #[test]
    fn an_item_goes_to_files_only_while_the_system_refuses_it() {
        let home = crate::scratch::Scratch::new("reviewer-keys");
        let system = MemoryKeychain::default();
        let both = SystemOrFiles {
            system: Some(system.clone()),
            files: FileKeychain::new(home.path()).unwrap(),
        };
        let read = |name: &str| both.get(name).unwrap().map(|item| item.to_vec());
        both.set("a", b"one").unwrap();
        assert_eq!(system.items()["a"], b"one");
        assert!(both.files.get("a").unwrap().is_none());

        system.refuse(Some(KeychainError::Locked("locked".into())));
        assert!(both.get("a").is_err());
        assert!(both.delete("a").is_err());
        both.set("a", b"two").unwrap();
        assert_eq!(read("a").unwrap(), b"two");

        system.refuse(None);
        assert_eq!(read("a").unwrap(), b"two");
        both.set("a", b"three").unwrap();
        assert!(both.files.get("a").unwrap().is_none());
        both.delete("a").unwrap();
        assert_eq!(read("a"), None);

        // Both places are tried, and one that fails is told of.
        both.files.set("b", b"file").unwrap();
        system.tamper("b", Some(b"system".to_vec()));
        system.refuse(Some(KeychainError::Locked("locked".into())));
        assert!(both.delete("b").is_err());
        assert!(both.files.get("b").unwrap().is_none());
        system.refuse(None);
        both.delete("b").unwrap();
        assert!(system.items().is_empty());
    }
}

#[cfg(any(test, feature = "test-support"))]
mod memory {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, MutexGuard};

    use zeroize::Zeroizing;

    use super::{Keychain, KeychainError};

    /// A keychain held in memory, for tests. Clones share their items.
    #[derive(Clone)]
    pub struct MemoryKeychain(Arc<Mutex<State>>);

    struct State {
        items: BTreeMap<String, Vec<u8>>,
        snapshots: Option<Vec<BTreeMap<String, Vec<u8>>>>,
        owns_service: bool,
        limit: usize,
        /// How many more changes succeed before every one fails.
        changes_left: Option<usize>,
        refusal: Option<KeychainError>,
        /// Items that cannot be read, as when access to each is asked for
        /// on its own.
        refused: BTreeMap<String, KeychainError>,
        /// How many times an item was asked for.
        reads: usize,
        on_read: Option<OnRead>,
    }

    type OnRead = Arc<dyn Fn(usize) + Send + Sync>;

    impl Default for MemoryKeychain {
        fn default() -> Self {
            Self::with_limit(usize::MAX)
        }
    }

    impl MemoryKeychain {
        pub fn with_limit(limit: usize) -> Self {
            MemoryKeychain(Arc::new(Mutex::new(State {
                items: BTreeMap::new(),
                snapshots: None,
                owns_service: false,
                limit,
                changes_left: None,
                refusal: None,
                refused: BTreeMap::new(),
                reads: 0,
                on_read: None,
            })))
        }

        fn state(&self) -> MutexGuard<'_, State> {
            self.0.lock().expect("no test panics holding the keychain")
        }

        /// A copy of everything held, with the same limit and nothing set
        /// to fail.
        pub fn copy(&self) -> Self {
            let state = self.state();
            let copy = Self::with_limit(state.limit);
            copy.state().items = state.items.clone();
            copy.state().owns_service = state.owns_service;
            copy
        }

        /// Records the durable state after each successful mutation.
        pub fn record_changes(&self) {
            self.state().snapshots = Some(Vec::new());
        }

        pub fn snapshots(&self) -> Vec<Self> {
            let state = self.state();
            state
                .snapshots
                .as_ref()
                .unwrap()
                .iter()
                .map(|items| {
                    let copy = Self::with_limit(state.limit);
                    copy.state().items = items.clone();
                    copy.state().owns_service = state.owns_service;
                    copy
                })
                .collect()
        }

        pub fn service_owner() -> Self {
            let chain = Self::default();
            chain.set_service_owner(true);
            chain
        }

        pub fn set_service_owner(&self, owns: bool) {
            self.state().owns_service = owns;
        }

        pub fn items(&self) -> BTreeMap<String, Vec<u8>> {
            self.state().items.clone()
        }

        /// Puts bytes in place of an item, or removes it, past any failure.
        pub fn tamper(&self, name: &str, value: Option<Vec<u8>>) {
            let mut state = self.state();
            match value {
                Some(value) => state.items.insert(name.to_string(), value),
                None => state.items.remove(name),
            };
        }

        /// Lets `changes` more writes and deletes through and fails the
        /// rest, as a process that stops partway does.
        pub fn stop_after(&self, changes: Option<usize>) {
            self.state().changes_left = changes;
        }

        /// Fails every call with this error.
        pub fn refuse(&self, error: Option<KeychainError>) {
            self.state().refusal = error;
        }

        /// How many times an item was asked for, given or not.
        pub fn reads(&self) -> usize {
            self.state().reads
        }

        /// Calls `told` as each item is asked for, before it is answered,
        /// with how many have been, this one included.
        pub fn on_read(&self, told: impl Fn(usize) + Send + Sync + 'static) {
            self.state().on_read = Some(Arc::new(told));
        }

        /// Fails every read of one item with this error.
        pub fn refuse_item(&self, name: &str, error: Option<KeychainError>) {
            let mut state = self.state();
            match error {
                Some(error) => state.refused.insert(name.to_string(), error),
                None => state.refused.remove(name),
            };
        }

        fn change(&self) -> Result<MutexGuard<'_, State>, KeychainError> {
            let mut state = self.state();
            if let Some(error) = &state.refusal {
                return Err(error.clone());
            }
            match &mut state.changes_left {
                Some(0) => return Err(KeychainError::Failed("stopped".into())),
                Some(left) => *left -= 1,
                None => {}
            }
            Ok(state)
        }
    }

    impl Keychain for MemoryKeychain {
        fn clear_service(&self, retain: &[&str]) -> Option<Result<(), KeychainError>> {
            if !self.state().owns_service {
                return None;
            }
            Some((|| {
                for name in self.items().keys() {
                    if !retain.contains(&name.as_str()) {
                        self.delete(name)?;
                    }
                }
                Ok(())
            })())
        }

        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
            let (read, told) = {
                let mut state = self.state();
                state.reads += 1;
                (state.reads, state.on_read.clone())
            };
            if let Some(told) = told {
                told(read);
            }
            let state = self.state();
            if let Some(error) = &state.refusal {
                return Err(error.clone());
            }
            if let Some(error) = state.refused.get(name) {
                return Err(error.clone());
            }
            Ok(state.items.get(name).cloned().map(Zeroizing::new))
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
            let mut state = self.change()?;
            if value.len() > state.limit {
                return Err(KeychainError::Failed("the item is too long".into()));
            }
            state.items.insert(name.to_string(), value.to_vec());
            let items = state.items.clone();
            if let Some(snapshots) = &mut state.snapshots {
                snapshots.push(items);
            }
            Ok(())
        }

        fn delete(&self, name: &str) -> Result<(), KeychainError> {
            let mut state = self.change()?;
            state.items.remove(name);
            let items = state.items.clone();
            if let Some(snapshots) = &mut state.snapshots {
                snapshots.push(items);
            }
            Ok(())
        }

        fn item_limit(&self) -> usize {
            self.state().limit
        }
    }
}
