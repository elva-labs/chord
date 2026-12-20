//! An account snapshot binds each call to the sign-in that sealed the
//! event. No network request runs on the session or dispatcher thread.
use super::outbox::{Answer, Operation, Sender};
use super::*;
use crate::account_api::{Api, Error};
use crate::account_crypto::envelope::RecordPlace;
use crate::account_signin::Client;
use chord_link::account_sync::{ids::Ids, open_body};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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

fn preferences(api: &Api, account: Id, keys: &EpochKeys) -> Option<Vec<Choices>> {
    let phones = api
        .devices()
        .ok()?
        .devices
        .into_iter()
        .filter(|device| matches!(device.platform, Platform::Android | Platform::Ios))
        .map(|device| device.id.to_string())
        .collect::<Vec<_>>();
    if phones.is_empty() {
        return Some(Vec::new());
    }
    Some(
        list(api, "notifications")?
            .into_iter()
            .filter_map(|record| {
                if record.kind != "notifications"
                    || !phones.contains(&record.id)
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
                serde_json::from_value(serde_json::Value::Object(fields)).ok()
            })
            .collect(),
    )
}

struct Worker {
    client: Client,
    shares: Shares,
    capability: Option<(Id, Id, Instant, bool)>,
}
impl Worker {
    fn refresh(&mut self) -> Option<(Service, Account)> {
        let (record, api, host) = self.client.account_snapshot().ok()?;
        let account = *record.id();
        if record.device() != Some(&host)
            || record.device_keys().is_none()
            || record.tokens().is_none()
        {
            return None;
        }
        let api = api.asking_once();
        let now = Instant::now();
        if !matches!(self.capability, Some((a, h, until, _)) if a == account && h == host && now < until)
        {
            let response = api.account().ok()?;
            let enabled =
                response.id == account && response.notifications.is_some_and(|c| c.is_available());
            self.capability = Some((account, host, now + Duration::from_secs(3600), enabled));
        }
        if !self.capability?.3 {
            return None;
        }
        let keys = record.epoch_keys()?.clone();
        let phones = preferences(&api, account, &keys).unwrap_or_default();
        let ids = Ids::with_account_key(&keys, record.key()?, &account)?;
        let projects = if phones.iter().any(|phone| phone.on) {
            chord_link::account_records::listed_projects(
                account,
                &keys,
                &ids,
                list(&api, "project").unwrap_or_default(),
            )
        } else {
            Vec::new()
        };
        let shares = self.shares.clone();
        let projects = Box::new(move |path: &str| {
            let identity = crate::project::identify(Path::new(path)).ok()?;
            let project = projects.iter().find(|p| {
                p.sync
                    && p.remote == identity.remote()
                    && p.subpath.as_deref() == identity.subpath()
            })?;
            if !shares(account, &project.id) {
                return None;
            }
            let mut ids = project.ids.clone();
            ids.insert(0, project.id.clone());
            Some(ids)
        });
        Some((
            Service {
                api,
                missing: AtomicBool::new(false),
            },
            Account {
                account,
                host,
                keys,
                phones,
                projects,
            },
        ))
    }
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
        host.worker(client, here.notification_sharing());
    }
}

impl Host {
    pub(crate) fn worker(self: &Arc<Self>, client: Client, shares: Shares) {
        if self.started.set(()).is_err() {
            return;
        }
        // The grace period cannot wait behind a blocked HTTP call.
        let timer = Arc::downgrade(self);
        std::thread::spawn(move || {
            while let Some(host) = timer.upgrade() {
                let _ = host.flush();
                drop(host);
                std::thread::park_timeout(Duration::from_millis(100));
            }
        });
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || {
            let mut worker = Worker {
                client,
                shares,
                capability: None,
            };
            let mut service = None;
            let mut refresh = Instant::now();
            while let Some(host) = weak.upgrade() {
                if Instant::now() >= refresh {
                    let snapshot = worker.refresh();
                    let mut current = host.account.lock().unwrap();
                    *current = None;
                    service = snapshot.map(|(api, account)| {
                        let ids = (account.account, account.host);
                        *current = Some(Arc::new(account));
                        (api, ids)
                    });
                    refresh = Instant::now() + Duration::from_secs(60);
                }
                if let Some((api, (account, device))) = &service {
                    let _ = host.drain(*account, *device, api);
                    if api.missing.load(Ordering::Acquire) {
                        if let Some(cap) = &mut worker.capability {
                            cap.3 = false;
                        }
                        *host.account.lock().unwrap() = None;
                        service = None;
                    }
                }
                drop(host);
                std::thread::park_timeout(Duration::from_millis(250));
            }
        });
    }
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
