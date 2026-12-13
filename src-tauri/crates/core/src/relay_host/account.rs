//! The account a signed-in `chord-remote` hosts for, read through its
//! sign-in client, and the machine id it names itself by.

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::account_api::Error as ApiError;
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::wire::{DeviceList, Id, RelayConfig, RemovalPage, SigningPublicKey};
use crate::account_keys::{self, Keys};
use crate::account_signin::{Client, Error as SignInError};

use super::{HostAccount, Identity, Token, Unready};

/// How many removals one request reads.
const REMOVALS_PAGE: u32 = 100;

/// The account `client` is signed in to, as the host reads it.
pub struct ClientAccount {
    client: Client,
}

impl ClientAccount {
    pub fn new(client: Client) -> Self {
        ClientAccount { client }
    }
}

impl ClientAccount {
    /// The account the store is signed in to and the ASPK it trusts.
    fn trusted(&self) -> Result<(Id, Option<SigningPublicKey>), Unready> {
        let record = self
            .client
            .store()
            .load()
            .map_err(|error| Unready::Failed(error.to_string()))?
            .ok_or(Unready::SignedOut)?;
        let aspk = record.trusted().map(|trusted| trusted.aspk.clone());
        Ok((*record.id(), aspk))
    }
}

impl HostAccount for ClientAccount {
    fn identity(&self) -> Result<Identity, Unready> {
        let record = self
            .client
            .store()
            .load()
            .map_err(|error| Unready::Failed(error.to_string()))?
            .ok_or(Unready::SignedOut)?;
        let (Some(device), Some(keys), Some(trusted)) =
            (record.device(), record.device_keys(), record.trusted())
        else {
            return Err(Unready::SignedOut);
        };
        Ok(Identity {
            account: *record.id(),
            device: *device,
            keys: DeviceKeys::from_secrets(&keys.secrets()),
            aspks: vec![trusted.aspk.clone()],
        })
    }

    fn token(&self, stale: Option<&str>) -> Result<Token, Unready> {
        let access = match stale {
            Some(stale) => self.client.renew_access_token(stale),
            None => self.client.access_token(),
        }
        .map_err(signin_unready)?;
        let (iat, exp) = times(&access)
            .ok_or_else(|| Unready::Failed("an access token without its times".into()))?;
        Ok(Token { access, iat, exp })
    }

    fn relay(&self) -> Result<RelayConfig, Unready> {
        let (_, api, _) = self.client.account_snapshot().map_err(api_unready)?;
        api.relay().map_err(api_unready)
    }

    fn devices(&self) -> Result<DeviceList, Unready> {
        let (_, api, _) = self.client.account_snapshot().map_err(api_unready)?;
        api.devices().map_err(api_unready)
    }

    fn removals(&self, after: u32) -> Result<RemovalPage, Unready> {
        let (_, api, _) = self.client.account_snapshot().map_err(api_unready)?;
        api.removals(after, Some(REMOVALS_PAGE))
            .map_err(api_unready)
    }

    fn follow_keys(
        &self,
        from: &SigningPublicKey,
    ) -> Result<Option<Vec<SigningPublicKey>>, Unready> {
        let (account, _) = self.trusted()?;
        let (_, api, _) = self.client.account_snapshot().map_err(api_unready)?;
        match account_keys::ask(&api, self.client.store(), &account) {
            Ok(Keys::Held | Keys::Made) => {}
            // Keys this machine cannot follow: the account was reset, and
            // nothing it trusted stands. It reads as signed out until it
            // signs out and in again.
            Ok(Keys::NotHeld(_) | Keys::None | Keys::Gone) => {
                eprintln!(
                    "the account was reset on another machine: sign this machine out and in again"
                );
                return Err(Unready::SignedOut);
            }
            Err(account_keys::Error::Api(error)) => return Err(api_unready(error)),
            Err(error) => return Err(Unready::Failed(error.to_string())),
        }
        let (_, now) = self.trusted()?;
        let now = now.ok_or(Unready::SignedOut)?;
        if now == *from {
            return Ok(Some(Vec::new()));
        }
        // The store took up `now` along a chain it verified from the ASPK
        // it trusted; the host checks the chain from its own.
        let keys = api.account_keys(None).map_err(api_unready)?;
        if keys.aspk != now {
            return Err(Unready::Failed(
                "the account's keys changed while they were read".into(),
            ));
        }
        Ok(super::chain_between(from, &now, &account, &keys.rotations))
    }

    fn removed_here(&self) -> Vec<Id> {
        self.client
            .store()
            .load()
            .ok()
            .flatten()
            .map(|record| record.removed().iter().copied().collect())
            .unwrap_or_default()
    }
}

/// The `iat` and `exp` an access token carries, unverified: the host only
/// times its connection by them.
fn times(access: &str) -> Option<(u64, u64)> {
    #[derive(Deserialize)]
    struct Claims {
        iat: u64,
        exp: u64,
    }
    let payload = access.split('.').nth(1)?;
    let bytes = Zeroizing::new(URL_SAFE_NO_PAD.decode(payload).ok()?);
    let claims: Claims = serde_json::from_slice(&bytes).ok()?;
    Some((claims.iat, claims.exp))
}

fn signin_unready(error: SignInError) -> Unready {
    match error {
        SignInError::NotSignedIn | SignInError::SignedOut => Unready::SignedOut,
        other => Unready::Failed(other.to_string()),
    }
}

fn api_unready(error: ApiError) -> Unready {
    match error {
        ApiError::NotSignedIn
        | ApiError::SignedOut
        | ApiError::SignedOutEverywhere
        | ApiError::DeviceRemoved => Unready::SignedOut,
        ApiError::SignIn(error) => signin_unready(error),
        other => Unready::Failed(other.to_string()),
    }
}

/// Where `chord-remote` keeps its machine id.
pub fn machine_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("remote").join("machine")
}

/// The machine id `chord-remote` names itself by in `hello`, made and
/// kept the first time it is asked for. It is never sent to the account.
pub fn machine_id(home: &Path) -> std::io::Result<String> {
    let path = machine_path(home);
    if let Ok(kept) = std::fs::read_to_string(&path) {
        let kept = kept.trim();
        if !kept.is_empty() {
            return Ok(kept.to_string());
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("partial");
    std::fs::write(&partial, &id)?;
    std::fs::rename(partial, &path)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_id_is_made_once_and_kept() {
        let home = crate::scratch::Scratch::new("relay-machine-id");
        let first = machine_id(home.path()).unwrap();
        assert!(!first.is_empty());
        assert_eq!(machine_id(home.path()).unwrap(), first);
    }

    #[test]
    fn a_tokens_times_are_read_from_its_claims() {
        let claims = URL_SAFE_NO_PAD.encode(br#"{"sub":"a","iat":100,"exp":1000}"#);
        assert_eq!(times(&format!("h.{claims}.s")), Some((100, 1000)));
        assert_eq!(times("not a token"), None);
    }
}
