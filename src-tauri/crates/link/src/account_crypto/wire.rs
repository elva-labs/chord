//! Account wire v0.14 with the optional device proof on each rotation.
pub use chord_account_wire::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProof {
    pub device_id: Id,
    pub signature: HybridSignature,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationStatement {
    pub account_id: Id,
    pub from_epoch: u32,
    pub to_epoch: u32,
    pub aspk: SigningPublicKey,
    pub created: u64,
    pub signature: HybridSignature,
    #[serde(
        default,
        deserialize_with = "device_proof",
        skip_serializing_if = "Option::is_none"
    )]
    pub device_proof: Option<DeviceProof>,
}

/// A malformed optional signature cannot authorize an advance. Keep the
/// account keyring readable for explicit setup and for trusted history.
fn device_proof<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<DeviceProof>, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(serde_json::from_value(value).ok())
}

impl RotationStatement {
    pub fn signing_bytes(&self) -> Vec<u8> {
        chord_account_wire::RotationStatement {
            account_id: self.account_id,
            from_epoch: self.from_epoch,
            to_epoch: self.to_epoch,
            aspk: self.aspk.clone(),
            created: self.created,
            signature: self.signature.clone(),
        }
        .signing_bytes()
    }

    fn device_bytes(&self, id: &Id) -> Vec<u8> {
        super::bytes::ByteString::default()
            .lp(b"chord rotate device v1")
            .lp(id.as_bytes())
            .lp(&self.signing_bytes())
            .finish()
    }

    pub(crate) fn approve(&mut self, device_id: Id, keys: &super::device::DeviceKeys) {
        self.device_proof = Some(DeviceProof {
            device_id,
            signature: keys.sign(&self.device_bytes(&device_id)),
        });
    }

    pub(crate) fn verify_device(
        &self,
        known: &std::collections::BTreeMap<Id, SigningPublicKey>,
        removed: &super::rotation::RemovedDevices,
    ) -> Result<(), super::Error> {
        let proof = self.device_proof.as_ref().ok_or(super::Error::Signature)?;
        let key = known
            .get(&proof.device_id)
            .filter(|_| !removed.contains(&proof.device_id))
            .ok_or(super::Error::Signature)?;
        super::hybrid::verify_hybrid(key, &self.device_bytes(&proof.device_id), &proof.signature)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountKeys {
    pub aspk: SigningPublicKey,
    pub keyring: Keyring,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rotations: Vec<RotationStatement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotateKeys {
    pub statement: RotationStatement,
    pub keyring: Keyring,
    pub certificates: Vec<DeviceCertificate>,
    #[serde(default)]
    pub sealed: Vec<SealedKeyFor>,
    #[serde(default)]
    pub devices_version: u64,
}
