//! The ids of the account's records that are drawn from what the record is
//! of, so that every device arrives at the same one and the server, which
//! sees ids, cannot tell what they were drawn from.
//!
//! A named thing's id, and a session's, is drawn from its kind and its name
//! with the account's epoch 1 key: 16 bytes of HKDF-SHA256, in hex. A
//! `project` record's is drawn from its identity with the account key held
//! when it was made.

use std::fmt;

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use super::project::ProjectIdentity;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::wire::Id;
use crate::account_crypto::ProjectIdKey;

/// What a record id is drawn with.
const ID_INFO: &[u8] = b"chord record id v1";

/// Draws records' ids.
pub struct Ids {
    key: Zeroizing<[u8; 32]>,
    project: Option<ProjectIdKey>,
    /// Whether the account has had a new account key since its first, so
    /// that its `project` records can be under ids this device's key does
    /// not draw.
    rekeyed: bool,
}

impl Ids {
    /// None when `keys` do not hold epoch 1, which every id but a
    /// `project` record's is drawn from.
    pub fn new(keys: &EpochKeys, account: &Id) -> Option<Self> {
        let first = keys.get(1)?;
        let mut key = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(account.as_bytes()), first.as_bytes())
            .expand(ID_INFO, key.as_mut_slice())
            .expect("32 bytes is a valid HKDF-SHA256 length");
        Some(Ids {
            key,
            project: None,
            rekeyed: keys.latest().epoch() > 1,
        })
    }

    /// [`new`](Self::new), drawing `project` records' ids too, with
    /// `account_key`.
    pub fn with_account_key(
        keys: &EpochKeys,
        account_key: &AccountKey,
        account: &Id,
    ) -> Option<Self> {
        let mut ids = Self::new(keys, account)?;
        ids.project = Some(account_key.project_id_key(account));
        Some(ids)
    }

    /// The id a new `project` record for `identity` is made under, derived
    /// from the account key over a length-delimited encoding of its parts.
    pub fn project_id(&self, identity: &ProjectIdentity) -> String {
        self.project
            .as_ref()
            .expect("project ids require the account key")
            .id_bytes(&identity.hash_input())
    }

    /// Whether `id` can be the id of a `project` record of `identity`: the
    /// one the account key draws or, once the account has had a new key,
    /// any well formed one, since an earlier key may have drawn it.
    pub fn draws(&self, id: &str, identity: &ProjectIdentity) -> bool {
        if self.rekeyed {
            is_project_id(id)
        } else {
            self.project_id(identity) == id
        }
    }

    /// The record id of the thing of `kind` called `name`, with `name` as
    /// its kind compares names.
    pub fn id(&self, kind: &str, name: &str) -> String {
        let mut info = Vec::with_capacity(ID_INFO.len() + kind.len() + name.len() + 8);
        info.extend_from_slice(ID_INFO);
        for part in [kind.as_bytes(), name.as_bytes()] {
            info.extend_from_slice(&(part.len() as u32).to_be_bytes());
            info.extend_from_slice(part);
        }
        let mut out = [0u8; 16];
        Hkdf::<Sha256>::from_prk(self.key.as_slice())
            .expect("32 bytes is a valid HKDF-SHA256 key")
            .expand(&info, &mut out)
            .expect("16 bytes is a valid HKDF-SHA256 length");
        out.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl fmt::Debug for Ids {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Ids(..)")
    }
}

/// Whether a `project` record's id is well formed: 32 lowercase hex digits.
pub fn is_project_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
