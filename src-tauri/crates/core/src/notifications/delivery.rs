//! An account snapshot binds each call to the sign-in that sealed the
//! event. No network request runs on the session or dispatcher thread.
use super::outbox::{Answer, Operation, Sender};
use super::*;
use crate::account_api::{Api, Error};
use crate::account_crypto::envelope::RecordPlace;
use crate::account_signin::Client;
use chord_link::account_sync::{ids::Ids, open_body};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

struct Service {
    api: Api,
    missing: AtomicBool,
}

impl Sender for Service {
    fn send(&self, op: Operation) -> Answer {
        let creating = matches!(op, Operation::Create(_));
        if self.missing.load(Ordering::Acquire) {
            return Answer::Retry;
        }
        let result = match op {
            Operation::Create(event) => self.api.create_notification(&event).map(|_| ()),
            Operation::Seen(id) => self.api.notification_seen(&id),
            Operation::Resolve(id) => self.api.resolve_notification(&id),
        };
        match result {
            Ok(()) => Answer::Ok,
            Err(Error::NotFound) if creating => {
                self.missing.store(true, Ordering::Release);
                Answer::Drop
            }
            Err(Error::NotFound | Error::BadRequest) => Answer::Drop,
            Err(Error::RateLimited { .. }) if creating => Answer::Drop,
            Err(Error::RateLimited {
                retry_after: Some(delay),
            }) => Answer::After(delay),
            Err(_) => Answer::Retry,
        }
    }
}

fn list(api: &Api, kind: &str) -> Option<Vec<Record>> {
    let mut records = Vec::new();
    let mut after = None;
    for _ in 0..32 {
        let page = api.records(Some(kind), after.as_deref()).ok()?;
        records.extend(page.records);
        after = page.next;
        if after.is_none() {
            return Some(records);
        }
    }
    None
}

fn preferences(
    records: &[Record],
    phones: &std::collections::HashSet<Id>,
    account: Id,
    keys: &EpochKeys,
) -> Vec<Choices> {
    records
        .iter()
        .filter_map(|record| {
            if record.kind != "notifications"
                || !phones.iter().any(|id| id.to_string() == record.id)
                || record.schema != 1
                || record.deleted
            {
                return None;
            }
            let place = RecordPlace {
                account: &account,
                kind: &record.kind,
                id: &record.id,
                version: record.version,
                schema: record.schema,
            };
            let body = open_body(keys, &place, record.body.as_ref()?.as_slice()).ok()?;
            let fields = body
                .fields
                .into_iter()
                .filter(|(_, entry)| !entry.value.is_null())
                .map(|(key, entry)| (key, entry.value))
                .collect();
            let choices = serde_json::from_value(serde_json::Value::Object(fields)).ok()?;
            Some(Choices {
                phone: record.id.parse().ok(),
                ..choices
            })
        })
        .collect()
}

#[derive(Clone, Default)]
pub(super) struct SyncState {
    account: Option<Id>,
    device: Option<Id>,
    generation: u64,
    phones: std::collections::HashSet<Id>,
    listed: bool,
    changes: u64,
    revision: u64,
    #[cfg(not(target_env = "musl"))]
    engine: Option<Arc<crate::account_sync::Engine>>,
}

impl Host {
    fn update(&self, mut next: SyncState) {
        let mut state = self.sync.lock().unwrap();
        let changed = (state.account, state.device, state.generation)
            != (next.account, next.device, next.generation);
        if state.revision != 0
            && !changed
            && state.phones == next.phones
            && state.changes == next.changes
            && state.listed == next.listed
        {
            #[cfg(not(target_env = "musl"))]
            if !matches!((&state.engine,&next.engine),(Some(a),Some(b)) if !Arc::ptr_eq(a,b)) {
                return;
            }
            #[cfg(target_env = "musl")]
            return;
        }
        if changed || state.revision == 0 {
            let mut quiet = self.quiet.lock().unwrap();
            *self.account.lock().unwrap() = None;
            *self.held.lock().unwrap() = next.account.map(|id| (id, None));
            quiet.discovering = next.account.is_some();
            if state.revision != 0 || next.account.is_none() {
                quiet.pending.clear();
                quiet.not_sent.clear();
            }
            if state.account.is_some() || next.account.is_none() {
                let _ = self.transaction(|tx| tx.execute("DELETE FROM outbox", []));
            }
        }
        next.revision = state.revision + 1;
        *state = next;
        if let Some(worker) = self.sender.get() {
            worker.unpark()
        }
    }

    #[cfg(not(target_env = "musl"))]
    pub(crate) fn desktop_sync(
        &self,
        engine: Option<Arc<crate::account_sync::Engine>>,
        generation: u64,
        listed: bool,
        phones: &std::collections::HashSet<Id>,
    ) {
        let account = engine.as_ref().map(|e| e.account_id());
        let changes = engine
            .as_ref()
            .map_or(0, |e| e.notification_changes.load(Ordering::Relaxed));
        self.update(SyncState {
            account,
            engine,
            generation,
            listed,
            phones: phones.clone(),
            changes,
            ..Default::default()
        });
    }

    #[cfg(unix)]
    pub(crate) fn relay_devices(&self, list: &DeviceList) {
        let identity = {
            let s = self.sync.lock().unwrap();
            s.account.zip(s.device)
        };
        self.relay_sync(identity, Some(list))
    }
    #[cfg(unix)]
    pub(crate) fn relay_sync(&self, identity: Option<(Id, Id)>, devices: Option<&DeviceList>) {
        let Some((account, device)) = identity else {
            self.update(SyncState::default());
            return;
        };
        let mut state = self.sync.lock().unwrap().clone();
        if state.account != Some(account) || state.device != Some(device) {
            state = SyncState {
                account: Some(account),
                device: Some(device),
                ..Default::default()
            };
        }
        if let Some(list) = devices {
            state.listed = true;
            // The daemon has no sync feed. Follow the relay peer refresh.
            state.changes = state.changes.wrapping_add(1);
            state.phones = list
                .devices
                .iter()
                .filter(|d| matches!(d.platform, Platform::Android | Platform::Ios))
                .map(|d| d.id)
                .collect();
        }
        self.update(state);
    }
}

struct Login {
    record: crate::account_store::Account,
    service: Service,
    host: Id,
    generation: u64,
    check: u64,
    next_hint: u64,
    enabled: bool,
    records: Option<Vec<Record>>,
    changes: u64,
}
impl Login {
    fn load(client: &Client, state: &SyncState) -> Option<Self> {
        let (record, api, host) = client.account_snapshot().ok()?;
        if Some(*record.id()) != state.account
            || state.device.is_some_and(|id| id != host)
            || record.device() != Some(&host)
            || record.device_keys().is_none()
            || record.tokens().is_none()
        {
            return None;
        }
        Some(Self {
            record,
            host,
            service: Service {
                api: api.asking_once(),
                missing: AtomicBool::new(true),
            },
            generation: state.generation,
            check: 0,
            next_hint: 0,
            enabled: false,
            records: None,
            changes: 0,
        })
    }

    fn refresh(&mut self, state: &SyncState, home: &Path) -> Option<Account> {
        let account = *self.record.id();
        let api = &self.service.api;
        let keys = self.record.epoch_keys()?.clone();
        let phones = if state.phones.is_empty() {
            vec![]
        } else {
            if self.records.is_none() || self.changes != state.changes {
                self.records = Some(list(api, "notifications")?);
                self.changes = state.changes;
            }
            preferences(self.records.as_deref()?, &state.phones, account, &keys)
        };
        let projects = self.projects(state, home, &keys, phones.iter().any(|phone| phone.on))?;
        Some(Account {
            account,
            host: self.host,
            keys,
            phones,
            projects,
        })
    }

    fn projects(
        &self,
        _state: &SyncState,
        _home: &Path,
        keys: &EpochKeys,
        wanted: bool,
    ) -> Option<Projects> {
        let account = *self.record.id();
        #[cfg(not(target_env = "musl"))]
        if let Some(engine) = &_state.engine {
            let ids = crate::account_sync::items::Ids::with_account_key(
                keys,
                self.record.key()?,
                &account,
            )?;
            let engine = engine.clone();
            return Some(Box::new(move |path| {
                let identity = crate::project::identify(Path::new(path)).ok()?;
                engine.notification_project(&ids, &identity)
            }));
        }
        let ids = Ids::with_account_key(keys, self.record.key()?, &account)?;
        let projects = if wanted {
            chord_link::account_records::listed_projects(
                account,
                keys,
                &ids,
                list(&self.service.api, "project")?,
            )
        } else {
            Vec::new()
        };
        #[cfg(not(target_env = "musl"))]
        let folder = crate::account_sync::state::Folder::new(_home, &account);
        #[cfg(target_env = "musl")]
        let switch = crate::home::account_folder(_home, &account).join("sync.json");
        Some(Box::new(move |path| {
            #[cfg(target_env = "musl")]
            if !shares_sessions(&switch) {
                return None;
            }
            #[cfg(not(target_env = "musl"))]
            if !folder.peek().ok()?.switches.sessions {
                return None;
            }
            let identity = crate::project::identify(Path::new(path)).ok()?;
            matching(&projects, identity.remote(), identity.subpath())
        }))
    }
}

#[cfg(any(test, target_env = "musl"))]
fn shares_sessions(path: &Path) -> bool {
    // Static Linux hosts do not build the desktop sync engine.
    match std::fs::File::open(path) {
        Ok(file) => serde_json::from_reader::<_, serde_json::Value>(file).is_ok_and(|value| {
            value
                .pointer("/switches/sessions")
                .is_none_or(|v| v.as_bool() == Some(true))
        }),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

fn matching(
    projects: &[chord_link::account_records::Project],
    remote: &str,
    subpath: Option<&str>,
) -> Option<Vec<String>> {
    let project = projects
        .iter()
        .find(|p| p.sync && p.remote == remote && p.subpath.as_deref() == subpath)?;
    let mut ids = project.ids.clone();
    ids.insert(0, project.id.clone());
    Some(ids)
}

impl crate::Core {
    #[cfg(not(target_env = "musl"))]
    pub fn start_desktop_notifications(&self) {
        let Some(host) = self.integrated.notifications.as_ref() else {
            return;
        };
        let Ok(here) = self.account().cloned() else {
            return;
        };
        let Ok(client) = here.sign_in_client() else {
            return;
        };
        host.quiet.lock().unwrap().idle = Some(Arc::new(desktop_idle));
        here.watch_notifications(host);
        host.worker(client, Path::new(""), None);
    }
    #[cfg(not(target_env = "musl"))]
    pub fn notification_present(&self) -> bool {
        self.integrated
            .notifications
            .as_ref()
            .is_some_and(|host| host.recent_input(desktop_idle()) && unlocked())
    }

    #[cfg(not(target_env = "musl"))]
    pub fn needs_notification_input(&self) -> bool {
        self.integrated
            .notifications
            .as_ref()
            .is_some_and(|host| host.needs_window_input(cfg!(target_os = "linux"), desktop_idle))
    }

    pub fn notification_input(&self) {
        if let Some(host) = &self.integrated.notifications {
            host.record_input(self.home().filter(|_| cfg!(target_os = "linux")));
        }
    }
}

impl Host {
    #[cfg(not(target_env = "musl"))]
    fn needs_window_input(&self, share_with_daemon: bool, idle: impl FnOnce() -> u64) -> bool {
        // The desktop cannot infer the daemon's idle API from its own.
        self.enabled() && (share_with_daemon || idle() == u64::MAX)
    }

    fn record_input(&self, shared_home: Option<&Path>) {
        // A report can already be in flight when the account changes.
        if !self.enabled() {
            return;
        }
        let at = self.now();
        self.input.store(at, Ordering::Relaxed);
        #[cfg(any(target_os = "linux", all(test, unix)))]
        if let Some(home) = shared_home {
            let _ = mark_input(home, at);
        }
        #[cfg(not(any(target_os = "linux", all(test, unix))))]
        let _ = shared_home;
    }
}

// The desktop and the local service can have different display environments.
// Only the time of the last input is shared, as the mtime of an empty file
// in the user's private run directory. It never crosses a host connection.
#[cfg(any(target_os = "linux", all(test, unix)))]
fn input_marker(home: &Path) -> Option<std::path::PathBuf> {
    Some(
        crate::daemon::Place::of(home)
            .ok()?
            .run
            .join("window-input"),
    )
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn mark_input(home: &Path, at: u64) -> Option<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let marker = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(input_marker(home)?)
        .ok()?;
    marker
        .set_modified(std::time::UNIX_EPOCH + Duration::from_millis(at))
        .ok()
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn window_idle(marker: &Path, now: u64) -> u64 {
    std::fs::symlink_metadata(marker)
        .ok()
        .filter(|m| m.is_file())
        .and_then(|m| m.modified().ok())
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|at| now.checked_sub(at.as_millis() as u64))
        .unwrap_or(u64::MAX)
}

fn park(delay: Option<Duration>) {
    match delay {
        Some(time) => std::thread::park_timeout(time),
        None => std::thread::park(),
    }
}

impl Host {
    fn watch_keys(self: &Arc<Self>, client: &Client) {
        let weak = Arc::downgrade(self);
        client.store().watch_epochs(move |id, keys| {
            let Some(host) = weak.upgrade() else { return };
            let mut held = host.held.lock().unwrap();
            let Some((account, current)) = held.as_mut() else {
                return;
            };
            if id == account
                && current.as_ref().map(|k| k.latest().epoch()) != keys.map(|k| k.latest().epoch())
            {
                *current = keys.cloned();
                if let Some(worker) = host.sender.get() {
                    worker.unpark()
                }
            }
        });
    }

    fn disable(&self) {
        let mut quiet = self.quiet.lock().unwrap();
        quiet.discovering = false;
        quiet.pending.clear();
        quiet.not_sent.clear();
        *self.account.lock().unwrap() = None;
    }

    fn grace(&self) -> Option<Duration> {
        if self.flush().is_err() {
            return Some(Duration::from_secs(1));
        }
        let quiet = self.quiet.lock().unwrap();
        let now = self.now();
        quiet
            .pending
            .iter()
            .map(|p| {
                if quiet.discovering {
                    return Duration::from_millis(p.expires.saturating_sub(now));
                }
                let close = quiet.open_until(&p.wait);
                Duration::from_millis(p.due.min(close).saturating_sub(now))
            })
            .chain(quiet.not_sent.iter().map(|m| m.left(now)))
            .min()
    }

    #[cfg(any(target_os = "linux", all(test, unix)))]
    fn watch_window(self: &Arc<Self>, quiet: &mut Quiet, marker: std::path::PathBuf) {
        let native = quiet.idle.take();
        let host = Arc::downgrade(self);
        quiet.idle = Some(Arc::new(move || {
            let idle = native.as_ref().map_or(u64::MAX, |read| read());
            if idle != u64::MAX {
                return idle;
            }
            host.upgrade()
                .map_or(u64::MAX, |host| window_idle(&marker, host.now()))
        }));
    }

    #[cfg(unix)]
    pub(crate) fn daemon_worker(self: &Arc<Self>, client: Client, home: &Path) {
        self.worker(client, home, has_display().then_some(desktop_idle));
    }

    fn worker(self: &Arc<Self>, client: Client, home: &Path, display: Option<fn() -> u64>) {
        {
            let state = self.sync.lock().unwrap();
            if state.revision == 0 {
                self.quiet.lock().unwrap().discovering = true;
            }
        }
        if self.daemon {
            let mut quiet = self.quiet.lock().unwrap();
            if let Some(read) = display {
                quiet.idle = Some(Arc::new(read));
            }
            #[cfg(target_os = "linux")]
            if let Some(marker) = input_marker(home) {
                self.watch_window(&mut quiet, marker);
            }
        }
        self.tell_untold();
        self.watch_keys(&client);
        let home = home.to_owned();
        let weak = Arc::downgrade(self);
        self.timer.get_or_init(|| {
            std::thread::spawn(move || {
                while let Some(host) = weak.upgrade() {
                    let delay = host.grace();
                    drop(host);
                    park(delay);
                }
            })
            .thread()
            .clone()
        });
        let weak = Arc::downgrade(self);
        self.sender.get_or_init(|| {
            std::thread::spawn(move || {
                let mut login = None;
                let mut revision = 0;
                while let Some(host) = weak.upgrade() {
                    let delay = host.deliver(&client, &home, &mut login, &mut revision);
                    drop(host);
                    park(delay);
                }
            })
            .thread()
            .clone()
        });
    }

    fn deliver(
        &self,
        client: &Client,
        home: &Path,
        slot: &mut Option<Login>,
        revision: &mut u64,
    ) -> Option<Duration> {
        let state = self.sync.lock().unwrap().clone();
        let Some(account) = state.account else {
            *slot = None;
            return None;
        };
        let retry = Duration::from_secs(60);
        if slot.as_ref().is_none_or(|l| {
            *l.record.id() != account
                || l.generation != state.generation
                || state.device.is_some_and(|d| d != l.host)
        }) {
            let Some(login) = Login::load(client, &state) else {
                return Some(retry);
            };
            let current = self.sync.lock().unwrap();
            if current.revision != state.revision {
                return Some(Duration::ZERO);
            }
            if self
                .transaction(|tx| {
                    tx.execute(
                        "DELETE FROM outbox WHERE account<>? OR host<>?",
                        params![account.to_string(), login.host.to_string()],
                    )
                })
                .is_err()
            {
                return Some(retry);
            }
            *slot = Some(login);
        }
        let login = slot.as_mut()?;
        let epoch = self
            .held
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|(_, keys)| keys.as_ref().map(|k| k.latest().epoch()));
        if epoch.is_none() {
            *slot = None;
            return Some(retry);
        }
        if epoch != login.record.epoch_keys().map(|k| k.latest().epoch()) {
            let Ok(Some(record)) = client.store().account(&account) else {
                return Some(retry);
            };
            login.record = record;
            *revision = 0;
        }
        let now = self.now();
        if now >= login.check {
            login.check = now + 60_000;
            if let Ok(response) = login.service.api.account() {
                if self.sync.lock().unwrap().revision != state.revision {
                    return Some(Duration::ZERO);
                }
                login.check = self.now() + 3_600_000;
                login.enabled = response.id == account
                    && response.notifications.is_some_and(|c| c.is_available());
                login
                    .service
                    .missing
                    .store(!login.enabled, Ordering::Release);
                if !login.enabled {
                    self.disable()
                }
                if state.device.is_some() {
                    login.records = None;
                    *revision = 0
                }
            }
        }
        let mut delay = Duration::from_millis(login.check.saturating_sub(self.now()));
        if !login.enabled {
            return Some(delay);
        }
        // Consume one hint per interval across all connections. A write during
        // a read leaves a trailing hint, including while that read is in flight.
        let mut hinted = false;
        if state.listed && self.refresh.load(Ordering::Relaxed) {
            let now = self.now();
            if now >= login.next_hint {
                self.refresh.store(false, Ordering::Relaxed);
                login.next_hint = now + 3_000;
                login.records = None;
                hinted = true;
            } else {
                delay = delay.min(Duration::from_millis(login.next_hint - now));
            }
        }
        if state.listed
            && (hinted || *revision != state.revision || self.account.lock().unwrap().is_none())
        {
            if let Some(snapshot) = login.refresh(&state, home) {
                let current = self.sync.lock().unwrap();
                if current.revision != state.revision {
                    return Some(Duration::ZERO);
                }
                let mut quiet = self.quiet.lock().unwrap();
                quiet.discovering = false;
                *self.account.lock().unwrap() = Some(Arc::new(snapshot));
                if let Some(timer) = self.timer.get() {
                    timer.unpark()
                }
                *revision = state.revision;
            } else {
                if hinted {
                    self.refresh.store(true, Ordering::Relaxed);
                    login.next_hint = self.now() + 60_000;
                }
                delay = delay.min(retry)
            }
        }
        if self.sync.lock().unwrap().revision != state.revision {
            return Some(Duration::ZERO);
        }
        // Old creates wait until the window or daemon has closed orphan waits.
        if self.inventory.get().is_none() {
            return Some(delay);
        }
        let due = || {
            self.next_due(login.host)
                .map(|at| at.map(|t| Duration::from_millis(t.saturating_sub(self.now()))))
        };
        if matches!(due(), Ok(Some(Duration::ZERO)))
            && self.drain(account, login.host, &login.service).is_err()
        {
            return Some(retry);
        }
        if login.service.missing.load(Ordering::Acquire) {
            login.enabled = false;
            self.disable();
            return Some(delay);
        }
        Some(match due() {
            Ok(Some(wait)) => wait.min(delay),
            Ok(None) => delay,
            Err(_) => retry,
        })
    }
}

#[cfg(target_os = "macos")]
fn has_display() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
    }
    // SAFETY: this reads the current display identifier and takes no pointers.
    unsafe { CGMainDisplayID() != 0 }
}

#[cfg(target_os = "macos")]
fn unlocked() -> bool {
    use std::ffi::{c_char, c_void};
    type Ref = *const c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> Ref;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(allocator: Ref, value: *const c_char, encoding: u32) -> Ref;
        fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
        fn CFRelease(value: Ref);
        static kCFBooleanTrue: Ref;
    }
    // SAFETY: the two owned objects live through the lookup and are
    // released exactly once. The result is a borrowed CFBoolean singleton.
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            return false;
        }
        let key = CFStringCreateWithCString(
            std::ptr::null(),
            c"CGSSessionScreenIsLocked".as_ptr(),
            0x08000100,
        );
        let unlocked = !key.is_null() && CFDictionaryGetValue(session, key) != kCFBooleanTrue;
        if !key.is_null() {
            CFRelease(key);
        }
        CFRelease(session);
        unlocked
    }
}

#[cfg(target_env = "musl")]
fn has_display() -> bool {
    false
}

#[cfg(target_env = "musl")]
fn desktop_idle() -> u64 {
    u64::MAX
}

#[cfg(target_os = "windows")]
fn unlocked() -> bool {
    use std::ffi::c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenInputDesktop(flags: u32, inherit: i32, access: u32) -> *mut c_void;
        fn CloseDesktop(desktop: *mut c_void) -> i32;
    }
    // SAFETY: query DESKTOP_SWITCHDESKTOP access to the input desktop.
    // The secure lock desktop denies this access. No desktop is switched.
    unsafe {
        let handle = OpenInputDesktop(0, 0, 0x100);
        if handle.is_null() {
            return false;
        }
        CloseDesktop(handle);
        true
    }
}

#[cfg(all(target_os = "linux", not(target_env = "musl")))]
fn has_display() -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}

#[cfg(all(target_os = "linux", not(target_env = "musl")))]
fn unlocked() -> bool {
    // The window can retain focus behind a compositor's lock screen.
    zbus::block_on(async {
        let bus = zbus::Connection::session().await.ok()?;
        for (service, path) in [
            (
                "org.freedesktop.ScreenSaver",
                "/org/freedesktop/ScreenSaver",
            ),
            ("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"),
        ] {
            let Ok(proxy) = zbus::Proxy::new(&bus, service, path, service).await else {
                continue;
            };
            let active: zbus::Result<bool> = proxy.call("GetActive", &()).await;
            if let Ok(locked) = active {
                return Some(!locked);
            }
        }
        None
    })
    .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn desktop_idle() -> u64 {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    }
    // SAFETY: combined session state and the any-input selector take no pointers.
    let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
    (seconds * 1000.0) as u64
}

#[cfg(target_os = "windows")]
fn desktop_idle() -> u64 {
    #[repr(C)]
    struct Input {
        size: u32,
        time: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastInputInfo(info: *mut Input) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount() -> u32;
    }
    let mut info = Input {
        size: std::mem::size_of::<Input>() as u32,
        time: 0,
    };
    // SAFETY: the initialized LASTINPUTINFO is writable for the call.
    unsafe {
        if GetLastInputInfo(&mut info) != 0 {
            GetTickCount().wrapping_sub(info.time) as u64
        } else {
            u64::MAX
        }
    }
}

#[cfg(all(target_os = "linux", not(target_env = "musl")))]
fn desktop_idle() -> u64 {
    // Compositors that publish idle time use milliseconds on Mutter
    // and seconds on the freedesktop screensaver interface.
    zbus::block_on(async {
        let bus = zbus::Connection::session().await.ok()?;
        for (service, path, interface, method) in [
            (
                "org.gnome.Mutter.IdleMonitor",
                "/org/gnome/Mutter/IdleMonitor/Core",
                "org.gnome.Mutter.IdleMonitor",
                "GetIdletime",
            ),
            (
                "org.freedesktop.ScreenSaver",
                "/org/freedesktop/ScreenSaver",
                "org.freedesktop.ScreenSaver",
                "GetSessionIdleTime",
            ),
        ] {
            let Ok(proxy) = zbus::Proxy::new(&bus, service, path, interface).await else {
                continue;
            };
            if method == "GetIdletime" {
                let ms: zbus::Result<u64> = proxy.call(method, &()).await;
                if let Ok(ms) = ms {
                    return Some(ms);
                }
            } else {
                let seconds: zbus::Result<u32> = proxy.call(method, &()).await;
                if let Ok(seconds) = seconds {
                    return Some(u64::from(seconds) * 1000);
                }
            }
        }
        None
    })
    .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_api::fake::{api_as, Fake};
    use serde_json::json;

    #[test]
    fn disabled_and_missing_endpoints_stop_delivery_and_limits_delay_resolves() {
        let fake = Fake::default();
        let service = Service {
            api: api_as(&fake, 1).asking_once(),
            missing: AtomicBool::new(true),
        };
        let id = Id::from([9; 16]);
        let create = || {
            Operation::Create(CreateNotification {
                id,
                sealed: Bytes(vec![1; NOTIFICATION_ENVELOPE_BYTES]),
            })
        };
        assert!(matches!(service.send(create()), Answer::Retry));
        assert!(fake.sent().is_empty());
        service.missing.store(false, Ordering::Release);
        fake.answer(404, &json!({"error":"not_found"}))
            .answer(429, &json!({"error":"rate_limited","retry_after":90}))
            .answer(429, &json!({"error":"rate_limited","retry_after":60}))
            .answer(404, &json!({"error":"not_found"}));
        assert!(matches!(service.send(Operation::Seen(id)), Answer::Drop));
        assert!(
            matches!(service.send(Operation::Resolve(id)),Answer::After(d) if d==Duration::from_secs(90))
        );
        assert!(matches!(service.send(create()), Answer::Drop));
        assert!(matches!(service.send(create()), Answer::Drop));
        assert!(matches!(service.send(create()), Answer::Retry));
        assert_eq!(fake.sent().len(), 4);
    }

    #[test]
    fn phone_choices_open_on_the_host_with_the_same_filters() {
        let phone = Id::from([3; 16]);
        let host = Id::from([2; 16]).to_string();
        let account = Id::from([1; 16]);
        let keys = EpochKeys::first();
        let choices: chord_link::account_inbox::Choices = serde_json::from_value(json!({
            "on":true,"question":false,"permission":true,"finished":false,
            "machines":[host],"projects":{(host.clone()):["project"]}
        }))
        .unwrap();
        let mut body = chord_link::account_sync::body::Body::default();
        choices.edit(&mut body, phone, 100);
        let id = phone.to_string();
        let place = RecordPlace {
            account: &account,
            kind: "notifications",
            id: &id,
            version: 1,
            schema: 1,
        };
        let bytes =
            crate::account_crypto::envelope::seal_record(&keys, &place, &body.to_json()).unwrap();
        let record = Record {
            kind: "notifications".into(),
            id,
            version: 1,
            schema: 1,
            updated: 0,
            updated_by: phone,
            chord_version: String::new(),
            size: bytes.len() as u64,
            deleted: false,
            body: Some(bytes.into()),
        };
        let read = preferences(&[record], &[phone].into(), account, &keys);
        assert!(read[0].on);
        assert_eq!(read[0].question, Some(false));
        assert_eq!(read[0].permission, Some(true));
        assert_eq!(read[0].finished, Some(false));
        assert_eq!(read[0].machines, std::slice::from_ref(&host));
        assert_eq!(read[0].projects[&host], ["project"]);
        assert_eq!(read[0].text, None);
    }

    #[test]
    fn removed_phones_cannot_enable_text() {
        use chord_link::account_sync::body::{Body, Entry, Stamp};
        let phone = Id::from([3; 16]);
        let account = Id::from([1; 16]);
        let keys = EpochKeys::first();
        let mut body = Body::default();
        body.set("on", Entry::new(json!(true), Stamp::new(1, 0), phone));
        let id = phone.to_string();
        let place = RecordPlace {
            account: &account,
            kind: "notifications",
            id: &id,
            version: 1,
            schema: 1,
        };
        let bytes =
            crate::account_crypto::envelope::seal_record(&keys, &place, &body.to_json()).unwrap();
        let records = [Record {
            kind: "notifications".into(),
            id,
            version: 1,
            schema: 1,
            updated: 0,
            updated_by: phone,
            chord_version: String::new(),
            size: bytes.len() as u64,
            deleted: false,
            body: Some(bytes.into()),
        }];
        assert!(preferences(&records, &[phone].into(), account, &keys)[0].on);
        assert!(preferences(&records, &Default::default(), account, &keys).is_empty());
    }

    #[test]
    fn only_a_shared_project_at_the_same_subpath_matches() {
        let home = crate::scratch::Scratch::new("remote-switch");
        let path = home.path().join("sync.json");
        assert!(shares_sessions(&path));
        std::fs::write(&path, br#"{"switches":{"sessions":false}}"#).unwrap();
        assert!(!shares_sessions(&path));
        let mut projects = [chord_link::account_records::Project {
            id: "id".into(),
            ids: vec!["alias".into()],
            name: "name".into(),
            remote: "repo".into(),
            subpath: Some("sub".into()),
            sync: true,
        }];
        assert_eq!(
            matching(&projects, "repo", Some("sub")).unwrap(),
            ["id", "alias"]
        );
        assert!(matching(&projects, "repo", None).is_none());
        assert!(matching(&projects, "other", Some("sub")).is_none());
        projects[0].sync = false;
        assert!(matching(&projects, "repo", Some("sub")).is_none());
    }
}

#[cfg(test)]
mod loop_tests {
    use super::*;
    use crate::account_api::fake::machine::{id, World};
    use crate::account_crypto::envelope::{epoch_of, open_notification};
    use crate::notifications::tests::{ask, configure, count};
    use std::sync::atomic::AtomicU64;

    struct Loop {
        world: World,
        host: Arc<Host>,
        clock: Arc<AtomicU64>,
        login: Option<Login>,
        revision: u64,
    }

    impl Loop {
        fn new(daemon: bool) -> Self {
            let world = World::new();
            let clock = Arc::new(AtomicU64::new(1_770_000_000_000));
            let mut host = Host::new(world.home.path(), daemon).unwrap();
            let tick = clock.clone();
            Arc::get_mut(&mut host).unwrap().clock = Box::new(move || tick.load(Ordering::Relaxed));
            host.watch_keys(&world.client);
            host.update(SyncState {
                account: Some(id(1)),
                device: daemon.then(|| id(2)),
                listed: true,
                ..Default::default()
            });
            host.reconcile(&[]).unwrap();
            Self {
                world,
                host,
                clock,
                login: None,
                revision: 0,
            }
        }

        fn enable(&self) {
            self.world.fake.answer(
                200,
                &crate::account_crypto::wire::Account {
                    messages: None,
                    notifications: Some(NotificationsCapability {
                        state: NotificationsState::On,
                        senders: vec![],
                    }),
                    id: id(1),
                    created: 1,
                    terms_version: "1".into(),
                    terms_accepted: 1,
                    usage: Default::default(),
                    limits: Default::default(),
                    settings: Default::default(),
                    feed: 0,
                },
            );
        }
        fn step(&mut self) -> Option<Duration> {
            self.host.deliver(
                &self.world.client,
                self.world.home.path(),
                &mut self.login,
                &mut self.revision,
            )
        }
        fn advance(&self, seconds: u64) {
            self.clock.fetch_add(seconds * 1000, Ordering::Relaxed);
        }
        fn ready(&mut self) {
            self.enable();
            assert_eq!(self.step(), Some(Duration::from_secs(3600)));
            configure(&self.host);
        }
        fn rotate(&self) {
            self.world
                .store
                .update(&id(1), |record| {
                    let mut end = record.trusted().unwrap().clone();
                    end.epoch += 1;
                    record.set_chain(end, record.epoch_keys().unwrap().next())
                })
                .unwrap();
        }
    }

    #[test]
    fn choice_hints_coalesce_and_read_the_last_edit_without_a_peer_refresh() {
        use chord_link::account_sync::body::{Body, Entry, Stamp};
        let mut run = Loop::new(true);
        run.host.sync.lock().unwrap().phones.insert(id(3));
        let page = |records| RecordPage {
            records,
            next: None,
            feed: 0,
        };
        run.enable();
        run.world.fake.answer(200, &page(vec![]));
        run.step();
        assert!(!run.host.enabled());

        let mut body = Body::default();
        body.set(
            "on",
            Entry::new(serde_json::json!(true), Stamp::new(1, 0), id(3)),
        );
        let phone = id(3).to_string();
        let place = RecordPlace {
            account: &id(1),
            kind: "notifications",
            id: &phone,
            version: 1,
            schema: 1,
        };
        let bytes = crate::account_crypto::envelope::seal_record(
            run.world.record().epoch_keys().unwrap(),
            &place,
            &body.to_json(),
        )
        .unwrap();
        let on = Record {
            id: phone,
            kind: "notifications".into(),
            schema: 1,
            version: 1,
            updated: 1,
            updated_by: id(3),
            chord_version: String::new(),
            size: bytes.len() as u64,
            deleted: false,
            body: Some(bytes.into()),
        };
        run.world
            .fake
            .answer(200, &page(vec![on]))
            .answer(200, &page(vec![]));
        run.host.choices_changed();
        run.step();
        assert!(run.host.enabled());
        for _ in 0..100 {
            run.host.choices_changed();
            assert_eq!(run.step(), Some(Duration::from_secs(3)));
        }
        assert_eq!(run.world.fake.sent().len(), 4);
        run.world.fake.answer(200, &page(vec![]));
        run.advance(3);
        run.step();
        assert!(!run.host.enabled());
        assert_eq!(run.world.fake.sent().len(), 5);
    }

    #[test]
    fn offline_discovery_retries_after_a_minute_and_a_late_wake_expires_old_work() {
        let mut run = Loop::new(false);
        run.world.fake.fail();
        assert_eq!(run.step(), Some(Duration::from_secs(60)));
        run.host.wait(ask("one")).unwrap();
        run.host.wait(ask("answered")).unwrap();
        run.host.resolve("token", Some("answered")).unwrap();
        run.advance(59);
        assert_eq!(run.step(), Some(Duration::from_secs(1)));
        assert_eq!(run.world.fake.sent().len(), 1);
        run.advance(1);
        run.ready();
        run.host.flush().unwrap();
        assert_eq!(count(&run.host), 1);
        run.advance(86401);
        run.enable();
        run.step();
        assert_eq!(run.world.fake.sent().len(), 3);
        assert_eq!(count(&run.host), 0);
    }

    #[test]
    fn sign_out_and_switch_discard_all_prior_envelopes() {
        for next in [None, Some(id(3))] {
            let mut run = Loop::new(false);
            run.ready();
            run.host.wait(ask("one")).unwrap();
            assert_eq!(count(&run.host), 1);
            run.host.update(SyncState {
                account: next,
                ..Default::default()
            });
            run.step();
            assert_eq!(count(&run.host), 0);
            assert!(run.host.account.lock().unwrap().is_none());
            assert_eq!(run.world.fake.sent().len(), 1);
        }
    }

    #[test]
    fn rotation_reseals_unsent_work_and_replaces_uncertain_creates() {
        let mut run = Loop::new(false);
        run.ready();
        let old = run.world.record().epoch_keys().unwrap().clone();
        run.host.wait(ask("uncertain")).unwrap();
        run.world.fake.fail();
        run.step();
        let first: CreateNotification =
            serde_json::from_value(run.world.fake.last().json()).unwrap();
        run.host.wait(ask("queued")).unwrap();
        run.rotate();
        run.advance(2);
        run.world
            .fake
            .answer(400, &serde_json::json!({"error":"bad_request"}))
            .empty(204)
            .fail();
        run.step();
        let calls = run.world.fake.sent();
        let changed: CreateNotification = serde_json::from_value(calls[2].json()).unwrap();
        assert_eq!(epoch_of(changed.sealed.as_slice()).unwrap(), 2);
        assert!(
            open_notification(&old, &id(1), &changed.id, &id(2), changed.sealed.as_slice())
                .is_err()
        );
        let keys = run.world.record().epoch_keys().unwrap().clone();
        assert_eq!(
            open_notification(
                &keys,
                &id(1),
                &changed.id,
                &id(2),
                changed.sealed.as_slice()
            )
            .unwrap()
            .request
            .as_deref(),
            Some("queued")
        );
        assert!(calls[3].path().ends_with(&format!("/{}/resolve", first.id)));
        let replacement: CreateNotification = serde_json::from_value(calls[4].json()).unwrap();
        assert_ne!(replacement.id, first.id);
        assert!(open_notification(
            &old,
            &id(1),
            &replacement.id,
            &id(2),
            replacement.sealed.as_slice()
        )
        .is_err());
        assert_eq!(
            open_notification(
                &keys,
                &id(1),
                &replacement.id,
                &id(2),
                replacement.sealed.as_slice()
            )
            .unwrap(),
            open_notification(&old, &id(1), &first.id, &id(2), first.sealed.as_slice()).unwrap()
        );
        run.host.resolve("token", Some("uncertain")).unwrap();
        run.world.fake.empty(204);
        run.step();
        assert!(run
            .world
            .fake
            .last()
            .path()
            .ends_with(&format!("/{}/resolve", replacement.id)));
        assert_eq!(count(&run.host), 0);
    }

    #[test]
    fn worker_uses_the_display_only_for_a_daemon_with_a_screen() {
        for (daemon, display, expected) in [
            (true, true, 42),
            (true, false, u64::MAX),
            (false, true, u64::MAX),
        ] {
            let world = World::new();
            let host = Host::new(world.home.path(), daemon).unwrap();
            host.worker(
                world.client.clone(),
                world.home.path(),
                display.then_some(|| 42),
            );
            let idle = host.quiet.lock().unwrap().idle.clone();
            assert_eq!(idle.map_or(u64::MAX, |read| read()), expected);
        }
    }

    #[test]
    fn worker_tells_first_what_the_process_before_did_not() {
        use crate::taken::{Mailed, Signed, State, Taken};
        use chord_link::account_inbox::Why;
        let world = World::new();
        let taken = Arc::new(Taken::new(Some(world.home.path().to_path_buf())));
        let (from, message) = (Id::from([7; 16]), Id::from([9; 16]));
        let id = crate::mailbox::message_id(&message);
        let mailed = Mailed {
            message: &id,
            session: "t-1",
            signed: &Signed {
                from: from.to_string(),
                written: 1,
            },
            sealed: b"sealed",
            after: None,
            label: "Pixel",
            parts: &[],
        };
        assert!(taken.mailed(&mailed).unwrap());
        taken.settle_untold(&id, State::Refused, Why::Refused);
        let host = Host::new(world.home.path(), false).unwrap();
        host.tells_of(&taken);
        host.worker(world.client.clone(), world.home.path(), None);
        let told = [(from, message, "t-1".to_string(), Why::Refused)];
        assert_eq!(host.told_not_sent(), told);
    }

    #[cfg(all(unix, not(target_env = "musl")))]
    #[test]
    fn desktop_with_native_idle_supplies_input_to_a_daemon_without_it() {
        let mut run = Loop::new(true);
        run.ready();
        let home = run.world.home.path();
        let marker = input_marker(home).unwrap();
        let mut desktop = Host::new(home, false).unwrap();
        let clock = run.clock.clone();
        Arc::get_mut(&mut desktop).unwrap().clock = Box::new(move || clock.load(Ordering::Relaxed));
        assert!(!desktop.needs_window_input(true, || 42));
        desktop.record_input(Some(home));
        assert!(!marker.exists());

        configure(&desktop);
        assert!(!desktop.needs_window_input(false, || 42));
        assert!(desktop.needs_window_input(true, || 42));
        desktop.record_input(Some(home));
        let host = &run.host;
        host.watch_window(&mut host.quiet.lock().unwrap(), marker);
        host.wait(ask("quiet")).unwrap();
        host.flush().unwrap();
        assert_eq!(count(host), 0);
        run.advance(180);
        host.wait(ask("away")).unwrap();
        host.flush().unwrap();
        assert_eq!(count(host), 1);
    }

    #[cfg(unix)]
    #[test]
    fn only_a_local_window_with_recent_input_substitutes_for_an_unknown_idle_time() {
        let mut run = Loop::new(true);
        run.ready();
        let marker = input_marker(run.world.home.path()).unwrap();
        let host = &run.host;
        {
            let mut quiet = host.quiet.lock().unwrap();
            quiet.idle = Some(Arc::new(|| u64::MAX));
            host.watch_window(&mut quiet, marker);
        }
        let other = crate::scratch::Scratch::new("other-input");
        let at = run.clock.load(Ordering::Relaxed);
        mark_input(&other, at).unwrap();
        host.wait(ask("absent")).unwrap();
        host.flush().unwrap();
        assert_eq!(count(host), 1);
        mark_input(run.world.home.path(), at).unwrap();
        run.advance(179);
        host.wait(ask("quiet")).unwrap();
        host.flush().unwrap();
        assert_eq!(count(host), 1);
        run.advance(1);
        host.wait(ask("expired")).unwrap();
        host.flush().unwrap();
        assert_eq!(count(host), 2);
    }

    #[test]
    fn two_desktops_then_no_windows_on_a_headless_host() {
        let mut run = Loop::new(true);
        run.ready();
        let host = run.host.clone();
        for client in ["a", "b"] {
            host.report_open("token", client.into(), true).unwrap();
        }
        host.wait(ask("first")).unwrap();
        host.report_open("token", "a".into(), false).unwrap();
        run.advance(4);
        host.flush().unwrap();
        assert_eq!(count(&host), 0);
        host.seen("token", None, &["first".into()]).unwrap();
        host.report_open("token", "b".into(), false).unwrap();
        assert_eq!(count(&host), 0);
        host.wait(ask("alone")).unwrap();
        assert_eq!(count(&host), 1);
        run.world.fake.fail();
        run.step();
        let sent = run.world.fake.last();
        assert!(sent.path().ends_with("/notifications"));
        let event: CreateNotification = serde_json::from_value(sent.json()).unwrap();
        assert_eq!(event.sealed.as_slice().len(), NOTIFICATION_ENVELOPE_BYTES);
        host.seen("token", None, &["alone".into()]).unwrap();
        run.world.fake.empty(204);
        run.step();
        assert!(run
            .world
            .fake
            .last()
            .path()
            .ends_with(&format!("/{}/resolve", event.id)));
        assert_eq!(count(&host), 0);
    }

    #[test]
    fn desktop_and_daemon_use_the_epoch_received_after_an_earlier_read() {
        for daemon in [false, true] {
            let mut run = Loop::new(daemon);
            run.ready();
            run.world.record();
            run.step();
            run.rotate();
            run.host.wait(ask("new")).unwrap();
            run.world
                .fake
                .answer(400, &serde_json::json!({"error":"bad_request"}));
            run.step();
            let sent: CreateNotification =
                serde_json::from_value(run.world.fake.last().json()).unwrap();
            assert_eq!(epoch_of(sent.sealed.as_slice()).unwrap(), 2);
            assert_eq!(
                run.login
                    .unwrap()
                    .record
                    .epoch_keys()
                    .unwrap()
                    .latest()
                    .epoch(),
                2
            );
        }
    }
}
