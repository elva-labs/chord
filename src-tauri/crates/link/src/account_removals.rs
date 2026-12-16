//! Writing the account's signed removals: every device this one removes is
//! named in a statement signed with its DSK, which goes to the API with the
//! removal itself and which every other device verifies, as
//! [`RemovalLog`](crate::account_crypto::removals::RemovalLog) does.
//!
//! A statement continues the log's head as the API last gave it. The API
//! refuses one that does not with `409 devices_changed` and removes
//! nothing, so the head is read again and the statement signed again.

use crate::account_api::{ApiClient, Error};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::removals::{sign_removal, statement_hash};
use crate::account_crypto::wire::{
    Id, RemovalHead, RemovalStatement, RemoveDevice, SignOutEverywhere,
};
use crate::account_signin::now;
use crate::account_store::Account;

/// How many times a removal is signed at most, each time after the head as
/// it is then.
const ATTEMPTS: u32 = 3;

/// The device that signs: the one the caller's token is for, and the keys
/// it is registered with.
pub struct Signer {
    account: Id,
    device: Id,
    keys: DeviceKeys,
}

impl Signer {
    /// The signer of `record` as `this`, the token's device, or `None` when
    /// the record holds no keys for it. A registration whose answer is still
    /// out may have gone through, so its keys count.
    pub fn of(record: &Account, this: &Id) -> Option<Self> {
        let keys = match &record.pending_device {
            Some(pending) if pending.device == *this => &pending.keys,
            _ if record.device() == Some(this) => record.device_keys()?,
            _ => return None,
        };
        Some(Signer {
            account: *record.id(),
            device: *this,
            keys: keys.clone(),
        })
    }

    fn sign(&self, head: &RemovalHead, removed: &Id) -> RemovalStatement {
        sign_removal(
            &self.keys,
            &self.account,
            head,
            removed,
            &self.device,
            now(),
        )
    }

    /// Statements that this device removes each of `devices`, the first
    /// after `head` and each after the one before it. This device is
    /// removed last, since a removed device's statements do not count.
    fn sign_all(&self, head: &RemovalHead, devices: &[Id]) -> Vec<RemovalStatement> {
        let (this, others): (Vec<Id>, Vec<Id>) =
            devices.iter().partition(|device| **device == self.device);
        let mut head = *head;
        others
            .iter()
            .chain(&this)
            .map(|device| {
                let statement = self.sign(&head, device);
                head = statement.head(statement_hash(&self.account, &statement));
                statement
            })
            .collect()
    }
}

/// Signs the removal of `device` after the log's head and has `send` make
/// the request that carries it.
pub fn with_removal<T>(
    api: &ApiClient<'_>,
    signer: &Signer,
    device: &Id,
    send: impl Fn(RemovalStatement) -> Result<T, Error>,
) -> Result<T, Error> {
    until_taken(|| send(signer.sign(&api.removal_head()?, device)))
}

/// Removes `device`, another than the signer's, with a signed removal.
pub fn remove(api: &ApiClient<'_>, signer: &Signer, device: &Id) -> Result<(), Error> {
    with_removal(api, signer, device, |removal| {
        api.remove_device(
            device,
            &RemoveDevice {
                removal: Some(removal),
            },
        )
    })
}

/// Removes the caller's own device, with a signed removal when `signer`
/// holds its keys. The machine forgets its keys and tokens whatever comes
/// of this, so a removal the API did not take signed is asked for once more
/// without the statement: the device is better gone with no statement than
/// left registered. A server that was not reached is not asked again.
pub fn remove_this(api: &ApiClient<'_>, signer: Option<&Signer>) -> Result<(), Error> {
    if let Some(signer) = signer {
        let signed = with_removal(api, signer, &signer.device, |removal| {
            api.remove_this_device(&RemoveDevice {
                removal: Some(removal),
            })
        });
        match signed {
            Err(
                Error::DevicesChanged
                | Error::DeviceRequired
                | Error::BadRequest
                | Error::Invalid(_)
                | Error::Server(_)
                | Error::Status(_),
            ) => {}
            settled => return settled,
        }
    }
    api.remove_this_device(&RemoveDevice::default())
}

/// Signs every device out, with a signed removal of each device listed when
/// `signer` holds this device's keys.
pub fn sign_out_everywhere(api: &ApiClient<'_>, signer: Option<&Signer>) -> Result<(), Error> {
    let Some(signer) = signer else {
        return api.sign_out_everywhere(&SignOutEverywhere::default());
    };
    until_taken(|| {
        let list = api.devices()?;
        let devices: Vec<Id> = list.devices.iter().map(|device| device.id).collect();
        api.sign_out_everywhere(&SignOutEverywhere {
            removals: signer.sign_all(&list.removals, &devices),
        })
    })
}

/// Makes `attempt` again while the API says the log or the devices moved
/// since they were read, at most [`ATTEMPTS`] times.
fn until_taken<T>(mut attempt: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
    for _ in 1..ATTEMPTS {
        match attempt() {
            Err(Error::DevicesChanged) => {}
            settled => return settled,
        }
    }
    attempt()
}

#[cfg(test)]
mod tests;
