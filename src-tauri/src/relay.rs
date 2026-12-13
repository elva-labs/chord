//! The desktop as a client of the relay: the account's machines, and
//! opening one of them. The client starts with the app for the account
//! this machine is signed in to, reads whether the relay is on for it, and
//! connects only when it is. The window hears `relay_changed` whenever
//! where the relay stands or which machines are there changes, and asks
//! for the list again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use chord_core::account_crypto::wire::Id;
use chord_core::relay::mqtt::Carrier;
use chord_core::relay_client::{map_path, removals_path, rows, Listed, RelayClient, Standing};
use chord_core::relay_host::ClientAccount;
use chord_core::remote_path::relay_host;
use chord_core::Core;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

/// Where the relay stands or which machines are there changed: the window
/// asks for the list again.
pub const RELAY_CHANGED: &str = "relay_changed";

/// The desktop's client of the relay, started the first time it is needed.
#[derive(Default)]
pub struct Relay {
    client: OnceLock<RelayClient>,
    /// The name each machine id was last listed with, for what is said of
    /// a machine before the window has a name for it.
    names: Mutex<HashMap<String, String>>,
}

impl Relay {
    /// Starts the client for the account this machine is signed in to.
    pub fn start(&self, app: &AppHandle, core: &Core) {
        if let Err(error) = self.client(app, core) {
            eprintln!("relay: {error}");
        }
    }

    /// The client, started where it is not yet.
    pub fn client(&self, app: &AppHandle, core: &Core) -> Result<&RelayClient, String> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        let sign_in = core.account()?.sign_in_client()?;
        let home = chord_core::api::home_directory().ok_or("no home directory")?;
        let app = app.clone();
        let client = RelayClient::start(
            Arc::new(ClientAccount::new(sign_in)),
            vec![Carrier::Tls, Carrier::WebSocket],
            map_path(&chord_core::home::dir(&home)),
            removals_path(&chord_core::home::dir(&home)),
            Arc::new(move || {
                let _ = app.emit(RELAY_CHANGED, Value::Null);
            }),
        );
        Ok(self.client.get_or_init(|| client))
    }

    /// Where the relay stands and the account's machines but this one,
    /// `{ relay, machines }`. The machines are listed only while the relay
    /// is connected, since none can be opened otherwise.
    pub fn machines(&self, app: &AppHandle, core: &Core) -> Result<Value, String> {
        let client = self.client(app, core)?;
        let standing = client.standing();
        if standing != Standing::Connected {
            return Ok(json!({ "relay": standing.json(), "machines": [] }));
        }
        let listed: Vec<Listed> = core
            .account()?
            .machines()?
            .into_iter()
            .filter_map(|machine| {
                Some(Listed {
                    device: machine.id.parse::<Id>().ok()?,
                    name: machine.label,
                    platform: machine.platform,
                    chord_version: machine.version,
                    last_seen: machine.last_seen,
                    current: machine.current,
                })
            })
            .collect();
        let rows = rows(&listed, &client.heard(), client.machines());
        {
            let mut names = lock(&self.names);
            for row in &rows {
                if let (Some(machine), Some(name)) = (&row.machine, &row.name) {
                    names.insert(machine.clone(), name.clone());
                }
            }
        }
        Ok(json!({ "relay": standing.json(), "machines": rows }))
    }

    /// Says the machine woke, so a client that is running connects again.
    pub fn woke(&self) {
        if let Some(client) = self.client.get() {
            client.woke();
        }
    }

    /// Reads the account again and asks who is there.
    pub fn look(&self, app: &AppHandle, core: &Core) -> Result<(), String> {
        self.client(app, core)?.look();
        Ok(())
    }

    /// The host key of the machine `device` is, asking its daemon which
    /// machine it is where this app has not opened it before.
    pub fn host_of(&self, app: &AppHandle, core: &Core, device: &str) -> Result<String, String> {
        let client = self.client(app, core)?;
        let device: Id = device
            .parse()
            .map_err(|_| "that is not a machine of your account".to_string())?;
        let machine = match client.machines().machine(&device) {
            Some(machine) => machine,
            None => client.identify(device)?,
        };
        Ok(relay_host(&machine))
    }

    /// The machine's name as it was last listed, or a stand-in.
    pub fn name(&self, machine: &str) -> String {
        lock(&self.names)
            .get(machine)
            .cloned()
            .unwrap_or_else(|| "The machine".to_string())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
