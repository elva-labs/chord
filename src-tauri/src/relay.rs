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
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chord_core::account_crypto::wire::Id;
use chord_core::client::Carried;
use chord_core::desktop_host::{self, HostingSettings, KeepAwake, PowerHold};
use chord_core::relay::mqtt::Carrier;
use chord_core::relay_client::{
    map_path, removals_path, Attached, Hosting, Listed, RelayClient, Standing, DESKTOP_UPDATES,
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

/// How long a machine asked to update has to download, check and put its
/// new build in place.
const UPDATE_WAIT: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Access {
    book: Option<desktop_host::Accounts>,
    owner: Option<Id>,
    current: HostingSettings,
}

/// The desktop's client of the relay, started the first time it is needed.
pub struct Relay {
    pub lists: Arc<chord_core::relay_client::watch::Lists>,
    client: Arc<OnceLock<RelayClient>>,
    /// The name each machine id was last listed with, for what is said of
    /// a machine before the window has a name for it.
    names: Mutex<HashMap<String, String>>,
    /// The core and hub this desktop serves the machines that open it.
    served: Arc<Served>,
    /// Where the hosting settings are kept, where the app has a folder.
    settings_path: Option<PathBuf>,
    settings: Arc<Mutex<Access>>,
    keep_awake: Arc<Mutex<KeepAwake>>,
    /// When each device attached now was first seen attached, in seconds.
    since: Arc<Mutex<HashMap<String, u64>>>,
}

impl Relay {
    /// The client of the relay, not yet started, that hosts with `served`
    /// and holds the machine awake with `power`.
    pub fn new(served: Arc<Served>, power: Box<dyn PowerHold>) -> Self {
        let settings_path = chord_core::api::home_directory()
            .map(|home| desktop_host::settings_path(&chord_core::home::dir(&home)));
        Relay {
            lists: Arc::default(),
            client: Arc::default(),
            names: Mutex::default(),
            served,
            settings_path,
            keep_awake: Arc::new(Mutex::new(KeepAwake::new(power, false))),
            settings: Arc::default(),
            since: Arc::default(),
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
        let (app, started, keep_awake, since) = (
            app.clone(),
            Arc::clone(&self.client),
            Arc::clone(&self.keep_awake),
            Arc::clone(&self.since),
        );
        // Phones leave messages for this desktop only while it lets the
        // account's devices open it.
        let settings = Arc::clone(&self.settings);
        let core = Arc::downgrade(&self.served.core);
        let mailbox = self.served.core.collect_mail(sign_in.clone(), move || {
            let access = lock(&settings);
            access.current.open
                && access.owner
                    == core
                        .upgrade()
                        .and_then(|core| core.account().ok()?.hosting_id())
        });
        let lists = self.lists.clone();
        let window = app.clone();
        let window_for_host = app.clone();
        let client = RelayClient::start(
            Arc::new(ClientAccount::telling(
                sign_in,
                Arc::new(move || mailbox.hint()),
            )),
            vec![Carrier::Tls, Carrier::WebSocket],
            map_path(&chord_core::home::dir(&home)),
            removals_path(&chord_core::home::dir(&home)),
            Arc::new(move || {
                lists.changed();
                if let Some(client) = started.get() {
                    let attached = client.attached();
                    lock(&keep_awake).attached(!attached.is_empty());
                    note_since(&mut lock(&since), &attached, unix_now());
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
        if kept_this {
            #[cfg(target_os = "macos")]
            client.enable_direct();
            let path = chord_core::home::dir(&home).join("remote/held-lists.json");
            self.lists.start(
                self.served.core.clone(),
                client.clone(),
                path,
                move |change| {
                    let _ = window.emit_to("main", "machine_lists_changed", change);
                },
            );
        }
        if kept_this {
            self.apply(&window_for_host, &lock(&self.settings));
        }
        Ok(client)
    }

    /// What this desktop hosts with: its core and hub, named by the id
    /// its window gives every machine it opens, which is its machine id.
    fn hosting(&self, account: Id) -> Hosting {
        Hosting {
            account,
            served: Arc::clone(&self.served),
            machine: crate::remote::client_by().client,
        }
    }

    /// Whether this desktop may be opened, whether it keeps the machine
    /// awake while it is, whether it holds it awake now, and the machines
    /// attached with when each was first seen attached, in seconds:
    /// `{ open, keepAwake, heldAwake, attached: [{ device, sessions, since
    /// }] }`.
    pub fn hosting_state(&self) -> Value {
        let access = lock(&self.settings);
        let settings = access.current;
        let attached = self
            .client
            .get()
            .map(RelayClient::attached)
            .unwrap_or_default();
        let attached: Vec<Value> = {
            let mut since = lock(&self.since);
            note_since(&mut since, &attached, unix_now());
            attached
                .iter()
                .map(|one| {
                    json!({
                        "device": one.device,
                        "sessions": one.sessions,
                        "since": since.get(&one.device).copied().unwrap_or_default(),
                    })
                })
                .collect()
        };
        json!({
            "owner": access.owner.map(|id| id.to_string()),
            "answered": settings.answered,
            "open": settings.open,
            "keepAwake": settings.keep_awake,
            "heldAwake": lock(&self.keep_awake).held(),
            "attached": attached,
        })
    }

    pub fn account_changed(&self, app: &AppHandle) {
        use chord_core::account_here::Standing;
        let Ok(account) = self.served.core.account() else {
            return;
        };
        let mut access = lock(&self.settings);
        let owner = account.hosting_id();
        if access.book.is_none() {
            if matches!(account.standing(), Standing::Unread | Standing::Unreadable) {
                return;
            }
            let Some(path) = self.settings_path.as_deref() else {
                return;
            };
            let id = owner.map(|id| id.to_string());
            access.book =
                Some(desktop_host::Accounts::load(path, id.as_deref()).unwrap_or_default());
        }
        if access.owner == owner {
            return;
        }
        if let Some(client) = self.client.get() {
            client.host(None);
        }
        if access.owner.is_some() {
            self.served.core.phone_host_closed();
        }
        access.owner = owner;
        access.current = access
            .book
            .as_ref()
            .unwrap()
            .get(owner.map(|id| id.to_string()).as_deref());
        self.apply(app, &access);
    }

    fn apply(&self, app: &AppHandle, access: &Access) {
        if let Some(client) = self.client.get() {
            client.host(
                access
                    .owner
                    .filter(|_| access.current.open)
                    .map(|id| self.hosting(id)),
            );
        }
        lock(&self.keep_awake).want(access.current.keep_awake);
        self.served.core.mail_may_wait();
        let _ = app.emit(HOSTING_CHANGED, Value::Null);
    }

    pub fn set_open(
        &self,
        app: &AppHandle,
        core: &Core,
        owner: String,
        open: Option<bool>,
    ) -> Result<(), String> {
        if open == Some(true) {
            self.client(app, core)?;
        }
        self.keep(app, owner, |settings| {
            if let Some(open) = open {
                settings.open = open;
            }
            settings.answered = true;
        })
    }

    pub fn set_keep_awake(&self, app: &AppHandle, owner: String, on: bool) -> Result<(), String> {
        self.keep(app, owner, |settings| settings.keep_awake = on)
    }

    fn keep(
        &self,
        app: &AppHandle,
        owner: String,
        change: impl FnOnce(&mut HostingSettings),
    ) -> Result<(), String> {
        let mut access = lock(&self.settings);
        if access.owner.is_none_or(|id| id.to_string() != owner)
            || self.served.core.account()?.hosting_id() != access.owner
        {
            return Err("The account changed. Try again.".into());
        }
        let mut next = access.current;
        change(&mut next);
        access.book.as_mut().ok_or("No hosting settings")?.set(
            self.settings_path.as_deref().ok_or("No home directory")?,
            &owner,
            next,
        )?;
        if !next.open {
            self.served.core.phone_host_closed();
        }
        access.current = next;
        self.apply(app, &access);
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
        self.lists.quit();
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
                    // Only phones leave messages.
                    collects: false,
                })
            })
            .collect();
        let rows = client.rows(&listed);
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

    /// Asks one of the account's machines, by its device id, to put the
    /// latest build of its channel in place and start it: over a session of
    /// its own, a hello with `update: true`, which a host answers whatever
    /// protocol it speaks. Answers `{ updated }` with the version put there
    /// or `{ current }` with the one it runs; the machine is listed again as
    /// it comes back. A desktop is not updated this way: `{ desktop: true }`.
    pub fn update_there(
        &self,
        app: &AppHandle,
        core: &Core,
        device: &str,
    ) -> Result<Value, String> {
        let client = self.client(app, core)?;
        let device = device
            .parse::<Id>()
            .map_err(|_| "no such machine".to_string())?;
        let Carried {
            reader,
            mut writer,
            end,
            said,
        } = client.open(device)?;
        let hello = json!({ "id": 1, "method": "hello", "params": { "update": true } });
        if writeln!(writer, "{hello}")
            .and_then(|()| writer.flush())
            .is_err()
        {
            end();
            return Err(match said() {
                why if why.is_empty() => "the machine could not be reached".to_string(),
                why => why,
            });
        }
        let (answer, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { return };
                let Ok(line) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if line["id"] == 1 {
                    let _ = answer.send(line);
                    return;
                }
            }
        });
        let heard = heard.recv_timeout(UPDATE_WAIT);
        end();
        let answer = heard.map_err(|_| match said() {
            why if why.is_empty() => "the machine did not answer".to_string(),
            why => why,
        })?;
        update_said(&answer)
    }

    /// The machine `machine` said it is going to sleep: it is listed asleep
    /// until it is there again.
    pub fn slept<R: tauri::Runtime>(&self, app: &AppHandle<R>, machine: &str) {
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

    /// The machine's name as it was last listed, where it has been.
    pub fn name(&self, machine: &str) -> Option<String> {
        lock(&self.names).get(machine).cloned()
    }
}

/// What a machine's answer to a hello with `update: true` says: `{ updated
/// }`, `{ current }`, or `{ desktop: true }` for a desktop, whose Chord
/// updates itself. A desktop refuses the update in words of its own, or
/// answers as it does any hello where its build does not know the ask;
/// that answer says nothing of how it was installed, as a daemon's does.
fn update_said(answer: &Value) -> Result<Value, String> {
    if let Some(error) = answer["error"].as_str() {
        if error == DESKTOP_UPDATES {
            return Ok(json!({ "desktop": true }));
        }
        return Err(error.to_string());
    }
    let result = &answer["result"];
    if result.get("updated").is_some() || result.get("current").is_some() {
        return Ok(result.clone());
    }
    if answer["about"]["installed"].is_null() {
        return Ok(json!({ "desktop": true }));
    }
    Err("Chord on that machine does not update from here; update it there".to_string())
}

/// Keeps when each device attached now was first seen attached, and
/// forgets those no longer attached.
fn note_since(since: &mut HashMap<String, u64>, attached: &[Attached], now: u64) {
    since.retain(|device, _| attached.iter().any(|one| &one.device == device));
    for one in attached {
        since.entry(one.device.clone()).or_insert(now);
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_is_told_from_a_daemon_by_its_answer_to_an_update() {
        let desktop = Ok(json!({ "desktop": true }));
        assert_eq!(
            update_said(&json!({ "id": 1, "error": DESKTOP_UPDATES })),
            desktop
        );
        // A build that does not know the ask answers as any hello.
        assert_eq!(
            update_said(&json!({ "id": 1, "result": { "protocol": 3 } })),
            desktop
        );
        assert!(update_said(
            &json!({ "id": 1, "result": { "protocol": 3 }, "about": { "installed": "relay" } })
        )
        .is_err());
        assert_eq!(
            update_said(&json!({ "id": 1, "error": "no room on the disk" })),
            Err("no room on the disk".to_string())
        );
        for said in [json!({ "updated": "1.0.0" }), json!({ "current": "1.0.0" })] {
            assert_eq!(update_said(&json!({ "id": 1, "result": said })), Ok(said));
        }
    }

    fn attached(devices: &[&str]) -> Vec<Attached> {
        devices
            .iter()
            .map(|device| Attached {
                device: (*device).to_string(),
                sessions: 1,
            })
            .collect()
    }

    #[test]
    fn a_device_keeps_when_it_first_attached_until_it_leaves() {
        let mut since = HashMap::new();
        note_since(&mut since, &attached(&["a"]), 10);
        note_since(&mut since, &attached(&["a", "b"]), 20);
        assert_eq!(since.get("a"), Some(&10));
        assert_eq!(since.get("b"), Some(&20));
        note_since(&mut since, &attached(&["b"]), 30);
        assert_eq!(since.get("a"), None);
        note_since(&mut since, &attached(&["a", "b"]), 40);
        assert_eq!(since.get("a"), Some(&40));
        assert_eq!(since.get("b"), Some(&20));
    }
}
