//! Debug app and worker access to the existing credential store by context.
//! No NDK context is installed: the Activity owns that global.

use std::sync::Arc;

use android_native_keyring_store::{AndroidContext, Store};
use chord_link::account_store::{keychain::service_name, Keychain, KeychainError};
use jni::objects::JObject;
use jni::Env;
use keyring_core::{CredentialStore, Entry, Error};
use zeroize::Zeroizing;

pub struct Stores(Arc<CredentialStore>);

impl Stores {
    pub fn open(env: &mut Env, application: &JObject) -> Result<Self, KeychainError> {
        // SAFETY: Both JNI versions borrow the callback's live environment
        // and context. Neither wrapper owns or deletes the context reference.
        let context = unsafe {
            let mut legacy =
                jni_legacy::JNIEnv::from_raw(env.get_raw().cast()).map_err(|_| failed())?;
            let object = jni_legacy::objects::JObject::from_raw(application.as_raw().cast());
            AndroidContext::new(&mut legacy, &object).map_err(|_| failed())?
        };
        let store = Store::new_with_context(context, Default::default()).map_err(|_| failed())?;
        let stores = Self(store);
        stores.get("phone-opened")?;
        Ok(stores)
    }

    fn entry(&self, name: &str) -> Result<Entry, KeychainError> {
        self.0
            .build(&service_name(), name, None)
            .map_err(|_| failed())
    }
}

fn failed() -> KeychainError {
    KeychainError::Failed("the Android credential store did not answer".into())
}

impl Keychain for Stores {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
        match self.entry(name)?.get_secret() {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(failed()),
        }
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
        self.entry(name)?.set_secret(value).map_err(|_| failed())
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(_) => Err(failed()),
        }
    }

    fn clear_service(&self, retain: &[&str]) -> Option<Result<(), KeychainError>> {
        Some((|| {
            for entry in self.0.search(&Default::default()).map_err(|_| failed())? {
                let (service, user) = entry.get_specifiers().ok_or_else(failed)?;
                if service == service_name() && !retain.contains(&user.as_str()) {
                    match entry.delete_credential() {
                        Ok(()) | Err(Error::NoEntry) => (),
                        Err(_) => return Err(failed()),
                    }
                }
            }
            Ok(())
        })())
    }

    fn item_limit(&self) -> usize {
        usize::MAX
    }
}
