//! The desktop as a client of the relay: the account's machines, and
//! opening one of them. The client starts with the app for the account
//! this machine is signed in to, reads whether the relay is on for it, and
//! connects only when it is. The window hears `relay_changed` whenever
//! where the relay stands or which machines are there changes, and asks
//! for the list again.
//!
//! The same client hosts this desktop for the account's other machines
//! once the person lets them open it, a setting kept for this machine
//! alone. The window hears `hosting_changed` whenever that or the machines
//! attached may have changed, and asks for the hosting state again. While
//! keeping the machine awake is on and a machine is attached, the system
//! is held from sleeping on its own.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chord_core::account_crypto::wire::Id;
use chord_core::desktop_host::{self, HostingSettings, KeepAwake, PowerHold};
use chord_core::relay::mqtt::Carrier;
use chord_core::relay_client::{
    map_path, removals_path, rows, Hosting, Listed, RelayClient, Standing,
};
use chord_core::relay_host::ClientAccount;
use chord_core::remote_path::relay_host;
use chord_core::served::Served;
use chord_core::Core;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

/// Where the relay stands or which machines are there changed: the window
/// asks for the list again.
pub const RELAY_CHANGED: &str = "relay_changed";

/// Whether this desktop may be opened, or which machines are attached to
/// it, may have changed: the window asks for the hosting state again.
pub const HOSTING_CHANGED: &str = "hosting_changed";

/// The longest the app's end waits for the machines attached to be told
/// it is quitting.
const QUIT_TELL: Duration = Duration::from_secs(2);

/// The longest a sleep waits for the machines attached to be told of it.
const SLEEP_TELL: Duration = Duration::from_secs(2);

/// The desktop's client of the relay, started the first time it is needed.
pub struct Relay {
    client: Arc<OnceLock<RelayClient>>,
    /// The name each machine id was last listed with, for what is said of
    /// a machine before the window has a name for it.
    names: Mutex<HashMap<String, String>>,
    /// The core and hub this desktop serves the machines that open it.
    served: Arc<Served>,
    /// Where the hosting settings are kept, where the app has a folder.
    settings_path: Option<PathBuf>,
    settings: Mutex<HostingSettings>,
    keep_awake: Arc<Mutex<KeepAwake>>,
}

impl Relay {
    /// The client of the relay, not yet started, that hosts with `served`
    /// and holds the machine awake with `power`.
    pub fn new(served: Arc<Served>, power: Box<dyn PowerHold>) -> Self {
        let settings_path = chord_core::api::home_directory()
            .map(|home| desktop_host::settings_path(&chord_core::home::dir(&home)));
        let settings = settings_path
            .as_deref()
            .map(HostingSettings::read)
            .unwrap_or_default();
        Relay {
            client: Arc::default(),
            names: Mutex::default(),
            served,
            settings_path,
            keep_awake: Arc::new(Mutex::new(KeepAwake::new(power, settings.keep_awake))),
            settings: Mutex::new(settings),
        }
    }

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
        let (app, started, keep_awake) = (
            app.clone(),
            Arc::clone(&self.client),
            Arc::clone(&self.keep_awake),
        );
        let client = RelayClient::start(
            Arc::new(ClientAccount::new(sign_in)),
            vec![Carrier::Tls, Carrier::WebSocket],
            map_path(&chord_core::home::dir(&home)),
            removals_path(&chord_core::home::dir(&home)),
            Arc::new(move || {
                if let Some(client) = started.get() {
                    lock(&keep_awake).attached(!client.attached().is_empty());
                    try_back(&app, client);
                }
                let _ = app.emit(RELAY_CHANGED, Value::Null);
                let _ = app.emit(HOSTING_CHANGED, Value::Null);
            }),
        );
        let mut kept_this = false;
        let client = self.client.get_or_init(|| {
            kept_this = true;
            client
        });
        if kept_this && lock(&self.settings).open {
            client.host(Some(self.hosting()));
        }
        Ok(client)
    }

    /// What this desktop hosts with: its core and hub, named by the id
    /// its window gives every machine it opens, which is its machine id.
    fn hosting(&self) -> Hosting {
        Hosting {
            served: Arc::clone(&self.served),
            machine: crate::remote::client_by().client,
        }
    }

    /// Whether this desktop may be opened, whether it keeps the machine
    /// awake while it is, whether it holds it awake now, and the machines
    /// attached: `{ open, keepAwake, heldAwake, attached: [{ device,
    /// sessions }] }`.
    pub fn hosting_state(&self) -> Value {
        let settings = *lock(&self.settings);
        let attached = self
            .client
            .get()
            .map(RelayClient::attached)
            .unwrap_or_default();
        json!({
            "open": settings.open,
            "keepAwake": settings.keep_awake,
            "heldAwake": lock(&self.keep_awake).held(),
            "attached": attached,
        })
    }

    /// Lets the account's other machines open this desktop, or closes it
    /// to them, ending every session they have open here. Kept for this
    /// machine. Opening it needs the relay's client, so a machine that is
    /// not signed in keeps it closed.
    pub fn set_open(&self, app: &AppHandle, core: &Core, open: bool) -> Result<(), String> {
        if open {
            let client = self.client(app, core)?;
            self.keep(|settings| settings.open = true)?;
            client.host(Some(self.hosting()));
        } else {
            self.keep(|settings| settings.open = false)?;
            if let Some(client) = self.client.get() {
                client.host(None);
            }
        }
        let _ = app.emit(HOSTING_CHANGED, Value::Null);
        Ok(())
    }

    /// Whether to keep the machine awake while another is attached. Kept
    /// for this machine.
    pub fn set_keep_awake(&self, app: &AppHandle, on: bool) -> Result<(), String> {
        self.keep(|settings| settings.keep_awake = on)?;
        lock(&self.keep_awake).want(on);
        let _ = app.emit(HOSTING_CHANGED, Value::Null);
        Ok(())
    }

    /// Changes the hosting settings and keeps them.
    fn keep(&self, change: impl FnOnce(&mut HostingSettings)) -> Result<(), String> {
        let mut settings = lock(&self.settings);
        let mut changed = *settings;
        change(&mut changed);
        if let Some(path) = &self.settings_path {
            changed
                .write(path)
                .map_err(|error| format!("keeping the hosting settings: {error}"))?;
        }
        *settings = changed;
        Ok(())
    }

    /// Closes every session the machine `device` has open to this desktop
    /// now. It may open one again.
    pub fn disconnect(&self, device: &str) -> Result<(), String> {
        let device: Id = device
            .parse()
            .map_err(|_| "that is not a machine of your account".to_string())?;
        if let Some(client) = self.client.get() {
            client.disconnect(device);
        }
        Ok(())
    }

    /// The system is going to sleep: each machine attached is told, so it
    /// can say this one is asleep rather than gone.
    pub fn going_to_sleep(&self) {
        if let Some(client) = self.client.get() {
            client.going_to_sleep(SLEEP_TELL);
        }
    }

    /// The app is quitting: each machine attached is told, the client
    /// stops, and the machine is let sleep.
    pub fn quit(&self) {
        if let Some(client) = self.client.get() {
            client.quit(QUIT_TELL);
        }
        lock(&self.keep_awake).end();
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

    /// The machine `machine` said it is going to sleep: it is listed asleep
    /// until it is there again.
    pub fn slept(&self, app: &AppHandle, machine: &str) {
        let Some(client) = self.client.get() else {
            return;
        };
        let Some(device) = client.machines().device(machine) else {
            return;
        };
        if client.slept(&device) {
            let _ = app.emit(RELAY_CHANGED, Value::Null);
        }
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

/// Each machine the relay heard again after it was asleep, gone or never
/// heard: a lost connection to it is tried now rather than after its wait.
fn try_back(app: &AppHandle, client: &RelayClient) {
    let back = client.take_back();
    if back.is_empty() {
        return;
    }
    let Some(remotes) = app.try_state::<Arc<crate::remote::Remotes>>() else {
        return;
    };
    for device in back {
        if let Some(machine) = client.machines().machine(&device) {
            remotes.there_again(&relay_host(&machine));
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
