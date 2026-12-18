//! Following over the account a paired phone's client is in: the relay
//! client with no hosting, the account's machines, and the record reader.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chord_link::account_crypto::phone_pairing;
use chord_link::account_crypto::wire::{Id, Platform};
use chord_link::account_devices;
use chord_link::account_records::{Reader, Synced};
use chord_link::account_signin::Client;
use chord_link::connection::Carried;
use chord_link::relay::mqtt::Carrier;
use chord_link::relay_client::{
    map_path, removals_path, rows, ClientAccount, Listed, NoHost, RelayClient, Row, Standing,
};

use super::follow::{Changed, Records, Relay};

/// How often the account's machines are listed again, besides when the
/// records say they changed and when asked to look.
const LIST_EVERY: Duration = Duration::from_secs(5 * 60);

/// The relay client of a phone, which hosts nothing, and the account's
/// machines it lists.
pub struct AccountRelay {
    client: Client,
    relay: RelayClient<NoHost>,
    listed: Mutex<Option<(Instant, Vec<Listed>)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AccountRelay {
    /// Starts the relay client of `client`, keeping its machine map and
    /// removals in `folder`, and answering other devices' checks of record
    /// versions from `reader`.
    pub fn start(client: Client, reader: Arc<Reader>, folder: &Path, changed: Changed) -> Self {
        let relay = RelayClient::start(
            Arc::new(ClientAccount::new(client.clone())),
            NoHost,
            vec![Carrier::Tls, Carrier::WebSocket],
            map_path(folder),
            removals_path(folder),
            reader,
            changed,
        );
        AccountRelay {
            client,
            relay,
            listed: Mutex::default(),
        }
    }

    /// The account's machines, listed again when the last listing is old.
    /// A listing that fails keeps the last one.
    fn listed(&self) -> Vec<Listed> {
        let mut listed = lock(&self.listed);
        let fresh = listed
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < LIST_EVERY);
        if !fresh {
            if let Ok(machines) = account_devices::list(&self.client) {
                let machines = machines
                    .devices
                    .into_iter()
                    .filter(|machine| phone_pairing::platform_name(machine.platform).is_none())
                    .map(|machine| Listed {
                        device: machine.id,
                        name: machine.label.ok().map(|label| label.to_string()),
                        platform: platform_name(machine.platform),
                        chord_version: machine.chord_version,
                        last_seen: machine.last_seen,
                        current: machine.current,
                    })
                    .collect();
                *listed = Some((Instant::now(), machines));
            }
        }
        listed
            .as_ref()
            .map(|(_, machines)| clone_listed(machines))
            .unwrap_or_default()
    }
}

fn clone_listed(listed: &[Listed]) -> Vec<Listed> {
    listed
        .iter()
        .map(|machine| Listed {
            device: machine.device,
            name: machine.name.clone(),
            platform: machine.platform.clone(),
            chord_version: machine.chord_version.clone(),
            last_seen: machine.last_seen,
            current: machine.current,
        })
        .collect()
}

/// A platform as the account names it.
fn platform_name(platform: Platform) -> String {
    serde_json::to_value(platform)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

impl Relay for AccountRelay {
    fn standing(&self) -> Standing {
        self.relay.standing()
    }

    /// While the relay is not connected nothing is heard of any machine,
    /// so each is offline.
    fn rows(&self) -> Vec<Row> {
        let connected = self.relay.standing() == Standing::Connected;
        let mut rows = rows(&self.listed(), &self.relay.heard(), self.relay.machines());
        if !connected {
            for row in &mut rows {
                row.state = "offline";
                row.choosable = false;
            }
        }
        rows
    }

    fn open(&self, device: &str) -> Result<Carried, String> {
        let device: Id = device
            .parse()
            .map_err(|_| format!("{device} is not a machine's id"))?;
        self.relay.open(device)
    }

    fn look(&self) {
        lock(&self.listed).take();
        self.relay.look();
    }

    fn reconnect(&self) {
        self.relay.woke();
    }

    fn stop(&self) {
        self.relay.stop();
    }
}

/// The synced records, from the reader.
pub struct AccountRecords(pub Arc<Reader>);

impl Records for AccountRecords {
    fn refresh(&self) -> bool {
        self.0
            .refresh()
            .map(|refreshed| refreshed.devices)
            .unwrap_or(false)
    }

    /// Nothing while the records do not read.
    fn read(&self) -> Synced {
        self.0.read().unwrap_or_default()
    }
}
