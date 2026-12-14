//! A headless machine hosting over the relay, as the account design's relay
//! section and the plan for `chord-remote` set it out. While the machine is
//! signed in and registered, the daemon keeps a connection to the relay,
//! says it lets itself be opened, and takes a session from any device of
//! its account that may open it. Each session is one client of the
//! daemon's hub, as a connection through `chord-remote serve` is, so methods, events and
//! resuming are the same however a client reaches the daemon.
//!
//! A device may open this host when the device list the host last read
//! shows it with a certificate that verifies against the ASPK the machine
//! trusts, no removal the host verified names it, and the machine did not
//! remove it itself. The host reads the device list and the removal log
//! when it connects, when the API nudges it, when another device says in
//! its `here` that it holds removals past the host's, and every few
//! minutes. A device that may no longer open the host has its sessions
//! closed at once. When another device holds removals the server does not
//! give this host, the host accepts no session until it can read them.

mod account;
pub(crate) mod bridge;
pub mod host;
pub(crate) mod link;
#[cfg(unix)]
mod run;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::account_crypto::hybrid::verify_hybrid;
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::wire::{
    DeviceList, Id, RelayConfig, RemovalHead, RemovalPage, RotationStatement, Sha256,
    SigningPublicKey,
};

pub use account::{machine_id, machine_path, ClientAccount};
pub use host::{Host, Identity, Out, Peers};
#[cfg(unix)]
pub use run::{Carriers, Handle, Runner, UpdateHere};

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
    /// `GET /v1/relay`.
    fn relay(&self) -> Result<RelayConfig, Unready>;
    /// `GET /v1/devices`.
    fn devices(&self) -> Result<DeviceList, Unready>;
    /// `GET /v1/devices/removals?after=<after>`.
    fn removals(&self, after: u32) -> Result<RemovalPage, Unready>;
    /// The devices this machine removed itself.
    fn removed_here(&self) -> Vec<Id>;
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

/// Starts hosting over the relay for the account `chord-remote` is signed
/// in to under `home`, beside the daemon that `served` is, and names the
/// machine in `hello`. `restart` ends the daemon so that its service starts
/// the build on the disk, and `update` puts the latest build there. Says
/// why on stderr and starts nothing when the machine has no sign-in client
/// or machine id.
#[cfg(unix)]
pub fn start(
    home: &Path,
    served: &Arc<crate::daemon::Served>,
    restart: Option<Arc<dyn Fn() + Send + Sync>>,
    update: Option<UpdateHere>,
) -> Option<Handle> {
    let client = match crate::remote_signin::client(home) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("not hosting over the relay: {error}");
            return None;
        }
    };
    let machine = match machine_id(home) {
        Ok(machine) => machine,
        Err(error) => {
            eprintln!("not hosting over the relay: no machine id: {error}");
            return None;
        }
    };
    let status = Arc::new(Status::default());
    served.host_over_relay(&machine, Arc::clone(&status));
    let runner = Runner {
        account: Arc::new(ClientAccount::new(client)),
        served: Arc::clone(served),
        status,
        removals: removals_path(&crate::home::dir(home)),
        carriers: vec![
            crate::relay::mqtt::Carrier::Tls,
            crate::relay::mqtt::Carrier::WebSocket,
        ],
        restart,
        update,
    };
    Some(runner.start())
}

/// Reads the device list, and the removal log past what `log` holds, and
/// says whether a removal is withheld. `wanted` holds the heads other
/// devices said they hold, each by the device that said it; a head counts
/// while its device may open this host and is dropped once the log holds
/// it. A removal is withheld while any head is left: the log the server
/// gives does not reach it, or forks from it.
pub fn read_peers(
    account: &dyn HostAccount,
    me: &Identity,
    mut log: RemovalLog,
    wanted: &mut HashMap<Id, RemovalHead>,
) -> Result<(Peers, bool), Unready> {
    let list = account.devices()?;
    loop {
        let page = account.removals(log.head().seq)?;
        let taken = log.take(&me.account, &me.aspks, &page.removals);
        if taken.refused.is_some() || page.next.is_none() || taken.added == 0 {
            break;
        }
    }
    let aspk = me
        .aspks
        .first()
        .ok_or_else(|| Unready::Failed("no account signing key is trusted".into()))?;
    let peers = Peers::new(&me.account, aspk, &list, log, account.removed_here());
    wanted.retain(|from, head| peers.allowed(from).is_ok() && !peers.removals().holds(head));
    let withheld = !wanted.is_empty();
    Ok((peers, withheld))
}

/// The ASPKs the removals a host holds stand under once `device`, this
/// machine's device now, follows the account's keys, given `held`, the
/// device they were kept for and the ASPKs they were verified under, the
/// latest first, and `newer`, the ASPKs a chain of rotation statements
/// leads through from the latest of those, as
/// [`HostAccount::follow_keys`] says them. They are kept when the same
/// device followed such a chain, under every ASPK on it and every one
/// before. Otherwise, as after a new sign-in, `None`: they are read again
/// from the start.
pub fn carried(
    held: (&Id, &[SigningPublicKey]),
    device: &Id,
    newer: Option<&[SigningPublicKey]>,
) -> Option<Vec<SigningPublicKey>> {
    let (held_device, aspks) = held;
    if held_device != device || aspks.is_empty() {
        return None;
    }
    let mut carried = newer?.to_vec();
    carried.extend(aspks.iter().cloned());
    Some(carried)
}

/// The ASPKs a chain of `statements` leads through from `from` to `to`,
/// the latest first and `from` left out, or `None` when none does. Each
/// statement on it is for `account`, goes up one epoch from the one before
/// it, and is signed by the ASPK the one before it established, the first
/// by `from`.
pub fn chain_between(
    from: &SigningPublicKey,
    to: &SigningPublicKey,
    account: &Id,
    statements: &[RotationStatement],
) -> Option<Vec<SigningPublicKey>> {
    if from == to {
        return Some(Vec::new());
    }
    let starts = (0..statements.len()).filter(|&at| at == 0 || statements[at - 1].aspk == *from);
    'start: for start in starts {
        let mut signer = from;
        let mut epoch = statements[start].from_epoch;
        let mut passed = Vec::new();
        for statement in &statements[start..] {
            let follows = statement.account_id == *account
                && statement.from_epoch == epoch
                && epoch.checked_add(1) == Some(statement.to_epoch)
                && verify_hybrid(signer, &statement.signing_bytes(), &statement.signature).is_ok();
            if !follows {
                continue 'start;
            }
            signer = &statement.aspk;
            epoch = statement.to_epoch;
            passed.push(statement.aspk.clone());
            if statement.aspk == *to {
                passed.reverse();
                return Some(passed);
            }
        }
    }
    None
}

/// Where the host keeps the removals it verified, so that it reads only
/// past them: the account and the device they were kept for, the ASPK they
/// were verified under and those before it in the chain, the hash of each
/// statement and the devices removed, as JSON.
pub fn removals_path(app: &Path) -> PathBuf {
    app.join("remote").join("removals.json")
}

/// Removals a host verified, as [`load_removals`] reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRemovals {
    pub log: RemovalLog,
    /// The device they were kept for.
    pub device: Id,
    /// The ASPKs they were verified under, the latest first.
    pub aspks: Vec<SigningPublicKey>,
}

/// The removals kept at `path` for `account`; `None` for a log kept for
/// another account, or one whose form this build does not read. See
/// [`carried`] for whether they still hold.
pub fn load_removals(path: &Path, account: &Id) -> Option<KeptRemovals> {
    let value: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if value["account"] != json!(account) {
        return None;
    }
    let device: Id = serde_json::from_value(value["device"].clone()).ok()?;
    let mut aspks: Vec<SigningPublicKey> =
        vec![serde_json::from_value(value["aspk"].clone()).ok()?];
    if let Some(earlier) = value.get("earlier") {
        aspks.extend(serde_json::from_value::<Vec<SigningPublicKey>>(earlier.clone()).ok()?);
    }
    let hashes: Vec<Sha256> = serde_json::from_value(value["hashes"].clone()).ok()?;
    let removed: Vec<Id> = serde_json::from_value(value["removed"].clone()).ok()?;
    Some(KeptRemovals {
        log: RemovalLog::from_parts(hashes, removed),
        device,
        aspks,
    })
}

/// Keeps `log` for `account` and `device`, verified under `aspks`, the
/// latest first, at `path`, replacing what was there whole.
pub fn save_removals(
    path: &Path,
    account: &Id,
    device: &Id,
    aspks: &[SigningPublicKey],
    log: &RemovalLog,
) -> std::io::Result<()> {
    let (Some(aspk), earlier) = (aspks.first(), aspks.get(1..).unwrap_or_default()) else {
        return Err(std::io::Error::other("no account signing key is trusted"));
    };
    let value = json!({
        "account": account,
        "device": device,
        "aspk": aspk,
        "earlier": earlier,
        "hashes": log.hashes(),
        "removed": log.removed().collect::<Vec<_>>(),
    });
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, serde_json::to_vec_pretty(&value)?)?;
    std::fs::rename(partial, path)
}

/// What `chord-remote status` and `relay_status` say of the host.
#[derive(Default)]
pub struct Status(Mutex<Value>);

impl Status {
    /// The host's state: `signed_out`, `connecting`, `connected`, `off`
    /// with why, or `waiting` after a failure with what failed.
    pub fn set(&self, state: &str, detail: Option<&str>) {
        let mut value = self.lock();
        if value["state"] != json!(state) {
            value["since"] = json!(unix_now());
        }
        value["state"] = json!(state);
        match detail {
            Some(detail) => value["detail"] = json!(detail),
            None => {
                if let Some(object) = value.as_object_mut() {
                    object.remove("detail");
                }
            }
        }
    }

    /// The account and device the host is signed in as, and the relay it
    /// connects to.
    pub fn set_identity(&self, account: &Id, device: &Id, relay: Option<&str>) {
        let mut value = self.lock();
        value["account"] = json!(account);
        value["device"] = json!(device);
        value["relay"] = json!(relay);
    }

    /// The devices with sessions open here, and how many each.
    pub fn set_attached(&self, attached: &[(Id, usize)]) {
        let list: Vec<Value> = attached
            .iter()
            .map(|(device, sessions)| json!({ "device": device, "sessions": sessions }))
            .collect();
        self.lock()["attached"] = json!(list);
    }

    /// The account the host is signed in to, once it knows.
    pub fn account(&self) -> Option<String> {
        self.lock()["account"].as_str().map(str::to_string)
    }

    pub fn json(&self) -> Value {
        let value = self.lock().clone();
        if value.is_null() {
            json!({ "state": "starting" })
        } else {
            value
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Value> {
        let mut value = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if value.is_null() {
            *value = json!({});
        }
        value
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
#[path = "relay_host/host_tests.rs"]
mod host_tests;

#[cfg(test)]
#[path = "relay_host/test_support.rs"]
pub(crate) mod test_support;

#[cfg(all(test, unix))]
#[path = "relay_host/run_tests.rs"]
mod run_tests;
