//! Signed-in machine fixtures over the fake HTTP transport and keychain.
use super::{Fake, BASE};
use crate::account_api::Api;
use crate::account_crypto::{
    device::{certify, DeviceKeys},
    envelope::seal_label,
    key::AccountKey,
    keyring::EpochKeys,
    rotation::ChainEnd,
    wire::{Bytes, Device, Id, Platform},
};
use crate::account_signin::Client;
use crate::account_store::{self, keychain::MemoryKeychain, AccountStore, Tokens};
use crate::scratch::Scratch;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;
use std::sync::Arc;
use zeroize::Zeroizing;
pub fn id(n: u8) -> Id {
    Id::from([n; 16])
}
pub fn access(device: u8) -> Zeroizing<String> {
    Zeroizing::new(format!(
        "e30.{}.sig",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&json!({"sub":id(1),"did":id(device)})).unwrap())
    ))
}
pub fn tokens(device: u8) -> Tokens {
    Tokens::new(
        access(device),
        crate::account_signin::now() + 3600,
        Zeroizing::new("refresh-secret".into()),
    )
}
pub struct World {
    pub home: Scratch,
    pub chain: MemoryKeychain,
    pub store: AccountStore,
    pub fake: Fake,
    pub client: Client,
}
impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}
impl World {
    pub fn new() -> Self {
        let home = Scratch::new("account-devices");
        let chain = MemoryKeychain::default();
        let store = AccountStore::new(chain.clone(), home.path());
        store.enter(&id(1)).unwrap();
        store
            .update(&id(1), |r| {
                let key = AccountKey::generate();
                let aspk = key.derive(&id(1)).aspk();
                r.set_key(key);
                r.set_chain(ChainEnd { epoch: 1, aspk }, EpochKeys::first())?;
                r.set_device(id(2), DeviceKeys::generate());
                r.set_tokens(tokens(2));
                Ok(())
            })
            .unwrap();
        let fake = Fake::default();
        let client = Client::new(BASE, fake.clone(), store.clone()).unwrap();
        Self {
            home,
            chain,
            store,
            fake,
            client,
        }
    }
    pub fn record(&self) -> account_store::Account {
        self.store.load().unwrap().unwrap()
    }
    pub fn api(&self) -> Api {
        Api::of_sign_in(Arc::new(self.client.clone()), self.fake.clone()).unwrap()
    }
    /// Device `n` as the account lists it, with the keys the record holds
    /// when it is this machine's.
    pub fn device(&self, n: u8, name: &str) -> Device {
        let record = self.record();
        let keys = record
            .device_keys()
            .filter(|_| record.device() == Some(&id(n)))
            .map_or_else(DeviceKeys::generate, Clone::clone);
        Device {
            id: id(n),
            certificate: certify(
                &record.key().unwrap().derive(&id(1)).ask,
                &id(1),
                &id(n),
                &keys.dsk_public(),
                &keys.dxk_public(),
                15,
            ),
            label: Bytes::from(seal_label(
                record.epoch_keys().unwrap(),
                &id(1),
                &id(n),
                name,
            )),
            platform: Platform::Windows,
            chord_version: "2.3.4".into(),
            registered: 23,
            last_seen: 47,
            current: false,
            added_by: None,
            collects_messages: false,
            collects_parts: false,
        }
    }
    pub fn assert_session_dropped(&self) {
        let r = self.record();
        assert!(r.tokens().is_none() && r.device_keys().is_none());
        assert!(r.key().is_some() && r.trusted().is_some() && r.epoch_keys().is_some());
        assert_eq!(r.highest_seen(), 1);
        assert_eq!(r.device(), Some(&id(2)));
    }
}
pub fn discovery() -> serde_json::Value {
    json!({"issuer":format!("{BASE}/"),"authorization_endpoint":format!("{BASE}/connect/authorize"),"token_endpoint":format!("{BASE}/connect/token"),"pushed_authorization_request_endpoint":format!("{BASE}/connect/par"),"revocation_endpoint":format!("{BASE}/connect/revoke"),"device_authorization_endpoint":format!("{BASE}/connect/device")})
}
