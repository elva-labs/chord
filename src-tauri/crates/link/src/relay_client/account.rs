//! What the relay's client and a host read from the account they are
//! signed in to, and the account a sign-in client holds, read through it.

use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::account_api::Error as ApiError;
use crate::account_crypto::wire::{
    DeviceList, FrameHeader, FrameKind, Id, RelayConfig, RemovalPage, RemovalStatement,
    SigningPublicKey, Topic,
};
use crate::account_keys::{self, Keys};
use crate::account_signin::{Client, Error as SignInError};

use super::Identity;

/// An access token, with the times it was issued at and expires at.
pub struct Token {
    pub access: Zeroizing<String>,
    pub iat: u64,
    pub exp: u64,
}

/// Why the host is not connected, as the account says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unready {
    /// The machine is not signed in, or has not registered its device.
    SignedOut,
    /// The service requires another discovery after this delay.
    RelayUnavailable(std::time::Duration),
    /// Anything else, in words, tried again after a while.
    Failed(String),
}

/// What the host reads from the account it is signed in to. Every call may
/// block on the network.
pub trait HostAccount: Send + Sync {
    /// Who this machine is in the account.
    fn identity(&self) -> Result<Identity, Unready>;
    /// An access token, a fresh one when `stale` is the one held.
    fn token(&self, stale: Option<&str>) -> Result<Token, Unready>;
    /// Monotonic time for the lifetime of a relay ticket.
    fn relay_now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }
    /// Elapsed wall time includes sleep on platforms whose monotonic clock pauses.
    fn relay_wall(&self) -> std::time::SystemTime {
        std::time::SystemTime::now()
    }
    /// `GET /v1/relay`.
    fn relay(&self) -> Result<RelayConfig, Unready>;
    /// `GET /v1/devices`.
    fn devices(&self) -> Result<DeviceList, Unready>;
    fn labels(&self, _list: &DeviceList) -> std::collections::HashMap<Id, String> {
        Default::default()
    }
    /// `GET /v1/devices/removals?after=<after>`.
    fn removals(&self, after: u32) -> Result<RemovalPage, Unready>;
    /// Watch local changes without waiting for another network read.
    fn watch_access(&self, _access: &Arc<crate::account_store::Access>) {}

    fn authority_now(&self) -> Option<std::time::Duration> {
        super::Authority::now()
    }

    /// The signed and local removals for the identity making the read.
    fn local_removals(
        &self,
        me: &Identity,
    ) -> Result<(Option<RemovalStatement>, Vec<Id>), Unready> {
        Ok((self.signed_here(&me.device), self.removed_here()))
    }

    /// The devices this machine removed itself.
    fn removed_here(&self) -> Vec<Id>;
    /// The last removal this machine signed as `device` that the account
    /// took. Its log holds it from then on, whatever the server gives.
    fn signed_here(&self, _device: &Id) -> Option<RemovalStatement> {
        None
    }
    /// Something may wait in the account's mailbox for this device: it has
    /// just connected to the relay, or the API said so.
    fn mail(&self) {}
    /// Reads the account's keys and takes up a new account key that a chain
    /// of rotation statements leads to from the ASPK this machine trusts,
    /// so that [`identity`](Self::identity) trusts the new ASPK. Says which
    /// ASPKs a chain of statements that verifies leads through from `from`
    /// to the one trusted now, the latest first and `from` left out, none
    /// when it trusts `from` still, and `None` when no such chain leads
    /// there. An account that was reset is [`Unready::SignedOut`].
    fn follow_keys(
        &self,
        from: &SigningPublicKey,
    ) -> Result<Option<Vec<SigningPublicKey>>, Unready>;
}

/// Whether `frame`, heard on `topic`, is the API saying that something
/// waits in the mailbox for `device`.
pub fn says_mail(topic: &Topic, frame: &[u8], device: &Id) -> bool {
    matches!(topic, Topic::ServerTo { to, .. } if to == device)
        && FrameHeader::parse(frame).is_ok_and(|(header, _)| header.kind == FrameKind::Mail)
}

/// How many removals one request reads.
const REMOVALS_PAGE: u32 = 100;

/// The account `client` is signed in to, as the host reads it.
pub struct ClientAccount {
    client: Client,
    mail: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl ClientAccount {
    pub fn new(client: Client) -> Self {
        ClientAccount { client, mail: None }
    }

    /// The same, telling `mail` when something may wait in the account's
    /// mailbox.
    pub fn telling(client: Client, mail: Arc<dyn Fn() + Send + Sync>) -> Self {
        ClientAccount {
            client,
            mail: Some(mail),
        }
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
        if record.needs_setup() {
            return Err(Unready::SignedOut);
        }
        let (Some(device), Some(keys), Some(trusted)) =
            (record.device(), record.device_keys(), record.trusted())
        else {
            return Err(Unready::SignedOut);
        };
        Ok(Identity {
            account: *record.id(),
            device: *device,
            keys: keys.clone(),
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
        api.relay().map_err(|error| match error {
            ApiError::RelayUnavailable(after) => Unready::RelayUnavailable(after),
            other => api_unready(other),
        })
    }

    fn devices(&self) -> Result<DeviceList, Unready> {
        let (record, api, _) = self.client.account_snapshot().map_err(api_unready)?;
        let list = api.devices().map_err(api_unready)?;
        crate::account_devices::remember(&self.client, &record, &list)
            .map_err(|e| Unready::Failed(e.to_string()))?;
        Ok(list)
    }

    fn labels(&self, list: &DeviceList) -> std::collections::HashMap<Id, String> {
        let Ok(Some(record)) = self.client.store().load() else {
            return Default::default();
        };
        let Some(keys) = record.epoch_keys() else {
            return Default::default();
        };
        list.devices
            .iter()
            .filter_map(|d| {
                let name = crate::account_crypto::envelope::open_label(
                    keys,
                    record.id(),
                    &d.id,
                    &d.label.0,
                )
                .ok()?;
                Some((d.id, name))
            })
            .collect()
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
            // The account was reset or the next key needs explicit setup.
            // No session can use it until setup succeeds.
            Ok(Keys::NotHeld(_) | Keys::None | Keys::Gone) => {
                eprintln!("This machine cannot verify the new account key. Run chord-remote sign-in to set up again.");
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

    fn mail(&self) {
        if let Some(mail) = &self.mail {
            mail();
        }
    }

    fn watch_access(&self, access: &Arc<crate::account_store::Access>) {
        self.client.store().watch_access(access);
    }

    fn local_removals(
        &self,
        me: &Identity,
    ) -> Result<(Option<RemovalStatement>, Vec<Id>), Unready> {
        let record = self
            .client
            .store()
            .load()
            .map_err(|error| Unready::Failed(error.to_string()))?
            .ok_or(Unready::SignedOut)?;
        if *record.id() != me.account
            || record.device() != Some(&me.device)
            || record.device_keys().is_none()
        {
            return Err(Unready::SignedOut);
        }
        Ok((
            record.signed_removals().taken(&me.device).cloned(),
            record.removed().iter().copied().collect(),
        ))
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

    fn signed_here(&self, device: &Id) -> Option<RemovalStatement> {
        let record = self.client.store().load().ok().flatten()?;
        record.signed_removals().taken(device).cloned()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tokens_times_are_read_from_its_claims() {
        let claims = URL_SAFE_NO_PAD.encode(br#"{"sub":"a","iat":100,"exp":1000}"#);
        assert_eq!(times(&format!("h.{claims}.s")), Some((100, 1000)));
        assert_eq!(times("not a token"), None);
    }
}
