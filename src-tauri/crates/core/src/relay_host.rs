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

pub mod host;
pub(crate) mod link;
mod machine;
#[cfg(unix)]
mod run;

use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{json, Value};

use crate::account_crypto::wire::Id;

pub use chord_link::relay_client::bridge;
pub use chord_link::relay_client::{
    carried, chain_between, load_removals, read_peers, save_removals, says_mail, ClientAccount,
    HostAccount, Identity, KeptRemovals, Peers, Token, Unready,
};
pub use host::{Host, Out};
pub use machine::{machine_id, machine_path};
#[cfg(unix)]
pub use run::{Carriers, Handle, Runner, UpdateHere};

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
    let mut account =
        crate::remote_signin::NamingAccount::new(client.clone(), crate::home::dir(home));
    // The daemon runs for the account's other devices alone.
    account.mailbox = Some(served.core.collect_mail(client.clone(), || true));
    if let Some(host) = &served.core.integrated.notifications {
        served.core.sessions_held();
        account.notifications = Some(Arc::downgrade(host));
        host.daemon_worker(client, home);
    }
    let runner = Runner {
        account: Arc::new(account),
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

/// Where the host keeps the removals it took, so that it reads only past
/// them: the account and the device they were kept for, the ASPK they were
/// verified under and those before it in the chain, the hash of each
/// statement, the devices removed, which of those are unverified, and the
/// heads other devices hold that the log has not reached, as JSON.
pub fn removals_path(app: &Path) -> PathBuf {
    chord_link::relay_client::host_removals_path(app)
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
