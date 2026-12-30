//! The desktop as a client of the relay: the client of
//! [`chord_link::relay_client`], hosting with the desktop's own hosting. A
//! session it opens carries Chord's protocol as JSON lines, so the router
//! hands it to a [`crate::client::Connection`] and nothing above the
//! transport knows the difference.
//!
//! A desktop that lets other machines open it hosts on the same
//! connection, since the relay takes one connection per device: its `here`
//! then says it may be opened, and every session another device opens to
//! it is one client of the hub over the desktop's own core, as a session
//! to a headless machine is a client of its daemon's hub.

mod hosting;
pub mod watch;

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use serde::Serialize;

use crate::account_crypto::wire::Id;
use crate::relay::mqtt::Carrier;
use crate::relay_host::HostAccount;
use crate::served::Served;

pub use chord_link::relay_client::{
    hello_over, map_path, removals_path, rows, Event, Heard, Listed, MachineMap, Row, Standing,
    HOST_SLEEPING, IDENTIFY_TIMEOUT, OPEN_TIMEOUT, PROBE_WAIT, RANGE,
};
pub use hosting::{Desktop, DESKTOP_UPDATES};

/// What a desktop hosts with: the core and hub it serves, and the machine
/// id its paths are named by.
pub struct Hosting {
    pub account: crate::account_crypto::wire::Id,
    pub served: Arc<Served>,
    pub machine: String,
}

/// A device with sessions open to this desktop, and how many.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Attached {
    pub device: String,
    pub sessions: usize,
}

/// The desktop's client of the relay, which hosts as the desktop does.
/// Clones are the same client.
#[derive(Clone)]
pub struct RelayClient(chord_link::relay_client::RelayClient<Desktop>);

impl Deref for RelayClient {
    type Target = chord_link::relay_client::RelayClient<Desktop>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl RelayClient {
    /// Starts the client for `account` on a thread of its own, trying
    /// `carriers` in turn, keeping the machine map at `map` and the
    /// removals it verified at `removals`. A desktop follows no kind of
    /// record here, so it answers every check of record versions with no
    /// version, whether it hosts or not.
    /// `changed` runs whenever where the relay stands or what was heard of
    /// a device changes.
    pub fn start(
        account: Arc<dyn HostAccount>,
        carriers: Vec<Carrier>,
        map: PathBuf,
        removals: PathBuf,
        changed: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        RelayClient(chord_link::relay_client::RelayClient::start(
            account,
            Desktop::default(),
            carriers,
            map,
            removals,
            Arc::new(chord_link::relay_client::NoRecords),
            changed,
        ))
    }

    #[cfg(target_os = "macos")]
    pub fn enable_direct(&self) {
        self.tell(Event::EnableDirect(
            chord_link::relay::direct::driver::Setup::desktop(),
        ));
    }

    /// Lets the account's other machines open this desktop with `hosting`,
    /// or with `None` closes it to them, ending every session they have
    /// open here.
    pub fn host(&self, hosting: Option<Hosting>) {
        self.0.tell(Event::Host(hosting));
    }

    /// The devices attached to this desktop, each with how many sessions.
    pub fn attached(&self) -> Vec<Attached> {
        self.0
            .attached_here()
            .iter()
            .map(|(device, sessions)| Attached {
                device: device.to_string(),
                sessions: *sessions,
            })
            .collect()
    }

    /// Closes every session `device` has open to this desktop now. It may
    /// open one again; shutting it out for good is removing it from the
    /// account.
    pub fn disconnect(&self, device: Id) {
        self.0.tell(Event::Disconnect(device));
    }

    /// The system is going to sleep: each machine attached is told, and
    /// this waits up to `within` for that to go out. Watchers hear it too.
    pub fn going_to_sleep(&self, within: Duration) {
        let (done, wait) = mpsc::channel();
        self.0.tell(Event::Sleeping(done));
        let _ = wait.recv_timeout(within);
    }
}

#[cfg(test)]
#[path = "relay_client/tests.rs"]
mod tests;
