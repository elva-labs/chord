//! Phone inbox. Only the wake for an id can sound. A listing reconciles
//! withdrawals and fills the sealed cache without replaying old alerts.
use crate::{
    account_api::{Api, Error},
    account_crypto::{
        device::verify_certificate,
        envelope::{
            epoch_of, open_label, open_notification, open_record, seal_record, RecordPlace,
        },
        wire::*,
    },
    account_phone::keys,
    account_records::{Project, Reader, Synced},
    account_signin::{phone::SKEW, Client},
    account_store,
    relay_client::{load_removals, removals_path},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{ErrorKind, Write},
    path::Path,
};

mod not_sent;
mod registration;
pub use not_sent::{NotSent, Why};
pub use registration::{
    maintain, maintain_for, maintain_with_publish, unregister, PushTarget, Registration,
};

pub const FILE: &str = "inbox.json";
const WINDOW: u64 = 900;

#[derive(Default)]
pub struct Delivery {
    /// A previously verified envelope can identify the channel offline.
    pub cached_kind: Option<NotificationKind>,
    alert: Option<(Id, String, Alert)>,
    pub details: Option<serde_json::Value>,
    destination: Option<serde_json::Value>,
    pub show: Option<(Id, u64)>,
    /// Messages a computer says will reach no agent, each told once. Not
    /// all are of this phone, nor does its user want to hear of each.
    pub not_sent: Vec<NotSent>,
    /// Complete listing after a successful sync, including events that
    /// the system may have displayed without running the app.
    pub waiting: Option<Vec<Id>>,
    /// A periodic listing found an envelope that needs fresh checks.
    pub changed: bool,
    pub cancel: Vec<Id>,
    pub clear: bool,
    pub retry: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alert {
    Request(String),
    Finished,
}

impl Delivery {
    /// Only the event's own session can show the request or finished turn.
    pub fn suppress_visible(&mut self, visible: impl FnOnce(&str, &str, &Alert) -> bool) {
        if let Some((host, token, alert)) = &self.alert {
            if visible(&host.to_string(), token, alert) {
                self.show = None;
                self.details = None;
            }
        }
    }

    fn identify(&mut self, body: &NotificationContent) {
        let alert = match (body.kind, body.request.as_deref(), body.turn) {
            (NotificationKind::Permission | NotificationKind::Question, Some(id), None)
                if !id.is_empty() =>
            {
                Alert::Request(id.into())
            }
            (NotificationKind::Finished, None, Some(_)) => Alert::Finished,
            _ => return,
        };
        self.alert = Some((body.host, body.session.clone(), alert));
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    on: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<bool>,
    question: Option<bool>,
    permission: Option<bool>,
    finished: Option<bool>,
    machines: Vec<String>,
    projects: BTreeMap<String, Vec<String>>,
}

impl Choices {
    fn all(&self, host: Option<&Id>) -> bool {
        self.on
            && host.map_or(self.machines.is_empty(), |h| {
                !self.machines.contains(&h.to_string())
            })
            && self.projects.values().all(Vec::is_empty)
            && ![self.question, self.permission, self.finished].contains(&Some(false))
    }
    /// Whether the phone wants to hear that a message for a session of
    /// `host`, in the project `own`, was not sent. There is no switch of its
    /// own for these. A project that is not known may be one switched off.
    fn takes_not_sent(&self, own: Option<&Project>, host: &Id) -> bool {
        let host = host.to_string();
        let off = self.projects.get(&host).filter(|off| !off.is_empty());
        let muted = off.is_some_and(|off| {
            own.is_none_or(|project| project.ids.iter().any(|id| off.contains(id)))
        });
        self.on && !self.machines.contains(&host) && !muted
    }
    fn takes(&self, projects: &[Project], body: &NotificationContent) -> bool {
        let host = body.host.to_string();
        if !self.on || self.machines.contains(&host) {
            return false;
        }
        let kind = match body.kind {
            NotificationKind::Question => self.question,
            NotificationKind::Permission => self.permission,
            NotificationKind::Finished => self.finished,
            NotificationKind::Unknown => return self.all(Some(&body.host)),
        };
        if kind == Some(false) {
            return false;
        }
        let Some(off) = self.projects.get(&host).filter(|v| !v.is_empty()) else {
            return true;
        };
        !off.contains(&body.project)
            && !projects
                .iter()
                .any(|p| p.ids.contains(&body.project) && p.ids.iter().any(|id| off.contains(id)))
    }
}

#[derive(Serialize, Deserialize)]
struct Cache {
    account: Id,
    device: Id,
    #[serde(default)]
    local: Option<Bytes>,
    #[serde(default)]
    available: bool,
    #[serde(default)]
    unsupported: bool,
    events: BTreeMap<Id, Notification>,
    // Includes offline notices. Keep a tombstone after cancellation so a
    // delayed waiting response cannot restore a notice.
    consumed: BTreeMap<Id, u64>,
    ended: BTreeMap<Id, u64>,
}

impl Cache {
    fn load(path: &Path, account: Id, device: Id) -> std::io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => {
                let held: Self = serde_json::from_slice(&bytes)?;
                if (held.account, held.device) == (account, device) {
                    return Ok(held);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        Ok(Self {
            account,
            device,
            local: None,
            available: false,
            unsupported: false,
            events: BTreeMap::new(),
            consumed: BTreeMap::new(),
            ended: BTreeMap::new(),
        })
    }
    fn save(&self, path: &Path) -> std::io::Result<()> {
        let partial = path.with_extension("json.partial");
        let mut file = File::create(&partial)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        fs::rename(partial, path)
    }
    fn end(&mut self, id: Id, now: u64, out: &mut Delivery) {
        self.events.remove(&id);
        self.ended
            .entry(id)
            .or_insert(now.saturating_add(NOTIFICATION_SECONDS));
        out.cancel.push(id);
    }
    fn show(&mut self, id: Id, now: u64, expires: u64, out: &mut Delivery) {
        if !self.ended.contains_key(&id) && !self.consumed.contains_key(&id) && now < expires {
            self.consumed
                .insert(id, now.saturating_add(NOTIFICATION_SECONDS));
            out.show = Some((id, expires - now));
        }
    }
    fn choices(&self, held: &account_store::Account) -> Option<Choices> {
        self.local.as_ref()?;
        self.saved(held).ok().map(|saved| saved.choices)
    }
    fn refresh(
        &mut self,
        recheck: bool,
        client: &Client,
        api: &Api,
        wake: Option<Id>,
        out: &mut Delivery,
    ) -> Result<(), Error> {
        let now = client.phone_now();
        self.ended.retain(|_, t| *t > now);
        self.consumed.retain(|_, t| *t > now);
        let expired: Vec<_> = self
            .events
            .values()
            .filter(|e| e.expires <= now)
            .map(|e| e.id)
            .collect();
        for id in expired {
            self.end(id, now, out)
        }
        // A periodic withdrawal check can reuse the verified envelopes.
        // Taps, changed preferences and new events still get full checks.
        let listed = if recheck {
            let batch = self.fetch(api, None, now, out)?;
            if batch.iter().all(|e| {
                self.events.get(&e.id) == Some(e)
                    || self.ended.contains_key(&e.id)
                    || e.state != NotificationState::Waiting
                    || e.expires <= now
            }) {
                for event in batch {
                    if self.events.contains_key(&event.id)
                        && (event.state != NotificationState::Waiting || event.expires <= now)
                    {
                        self.end(event.id, now, out);
                    }
                }
                return Ok(());
            }
            Some(batch)
        } else {
            None
        };
        let account = api.account()?;
        if account.id != self.account || !account.notifications.is_some_and(|c| c.is_available()) {
            self.available = false;
            self.events.clear();
            out.clear = true;
            return Ok(());
        }
        self.available = true;
        let held = current(client)?;
        let Some(choices) = self.choices(&held).filter(|c| c.on) else {
            out.clear = true;
            return Ok(());
        };
        let batch = match listed {
            Some(batch) => batch,
            None => self.fetch(api, wake, now, out)?,
        };
        self.verify(client, api, &choices, batch, wake, out)?;
        out.changed = recheck;
        Ok(())
    }

    fn fetch(
        &mut self,
        api: &Api,
        wake: Option<Id>,
        now: u64,
        out: &mut Delivery,
    ) -> Result<Vec<Notification>, Error> {
        let mut batch = Vec::new();
        if let Some(id) = wake {
            match api.notification(&id) {
                Ok(event) if event.id == id => batch.push(event),
                Ok(_) => return Err(Error::Invalid("event id")),
                Err(Error::NotFound) => {
                    self.end(id, now, out);
                    return Ok(Vec::new());
                }
                Err(e) => return Err(e),
            }
        } else {
            let mut after = None;
            let mut pages = 0;
            loop {
                pages += 1;
                if pages > 64 {
                    return Err(Error::TooLarge);
                }
                let page = api.notifications(after.as_ref())?;
                batch.extend(page.notifications);
                if batch.len() > 2000 {
                    return Err(Error::TooLarge);
                }
                let Some(next) = page.next else { break };
                if after.is_some_and(|id: Id| id.to_string() >= next.to_string()) {
                    return Err(Error::Invalid("notification cursor"));
                }
                after = Some(next);
            }
            let present: BTreeSet<_> = batch.iter().map(|e| e.id).collect();
            for id in self.events.keys().copied().collect::<Vec<_>>() {
                if !present.contains(&id) {
                    self.end(id, now, out)
                }
            }
        }
        Ok(batch)
    }

    fn verify(
        &mut self,
        client: &Client,
        api: &Api,
        choices: &Choices,
        batch: Vec<Notification>,
        wake: Option<Id>,
        out: &mut Delivery,
    ) -> Result<(), Error> {
        let now = client.phone_now();
        let mut waiting = Vec::new();
        for event in batch {
            if event.state != NotificationState::Waiting
                || event.expires <= now
                || event.created > now.saturating_add(SKEW)
                || event.expires.saturating_sub(event.created) > NOTIFICATION_SECONDS
            {
                self.end(event.id, now, out);
            } else {
                waiting.push(event)
            }
        }
        if waiting.is_empty() {
            return Ok(());
        }
        let newest = waiting
            .iter()
            .filter_map(|e| e.sealed.as_ref())
            .max_by_key(|s| epoch_of(s.as_slice()).unwrap_or_default());
        let held = Self::keys(client, newest)?;
        let projects = Reader::new(client.clone()).fresh_projects(api, &held)?;
        let devices = api.devices()?;
        let removed = load_removals(&removals_path(client.store().folder()), &self.account);
        let trusted = held.trusted().ok_or(Error::NotSignedIn)?;
        let mut verified = BTreeMap::new();
        for mut event in waiting {
            let id = event.id;
            let host = event.host;
            if self.ended.contains_key(&id) {
                out.cancel.push(id);
                continue;
            }
            let valid = *verified.entry(host).or_insert_with(|| {
                !held.removed().contains(&host)
                    && !removed.as_ref().is_some_and(|r| r.log.removes(&host))
                    && devices.devices.iter().any(|d| {
                        d.id == host
                            && verify_certificate(
                                &trusted.aspk,
                                &self.account,
                                &host,
                                &d.certificate,
                            )
                            .is_ok()
                    })
            });
            if !valid {
                self.end(id, now, out);
                continue;
            }
            event.sealed = event
                .sealed
                .filter(|s| s.as_slice().len() == NOTIFICATION_ENVELOPE_BYTES);
            let notice = event.sealed.as_ref().and_then(|s| {
                crate::account_crypto::envelope::open_notice(
                    held.epoch_keys()?,
                    &self.account,
                    &id,
                    &host,
                    s.as_slice(),
                )
                .ok()
            });
            let (body, presentation) = match notice {
                Some(n) => (Some(n.content), n.presentation),
                None => (None, None),
            };
            let now = client.phone_now();
            let not_sent = body
                .as_ref()
                .filter(|b| b.host == host && b.expires > now)
                .and_then(NotSent::read);
            if let Some(not_sent) = not_sent {
                // Its own notice is the phone's to show, under the
                // message's id, so nothing stands under this one. The
                // choices are asked as that is made.
                self.end(id, now, out);
                out.not_sent.push(not_sent);
                continue;
            }
            let mut expires = event.expires;
            let take = match body.as_ref() {
                Some(b) if b.host != host || b.expires <= now => false,
                Some(b) if b.version == NOTIFICATION_CONTENT_VERSION => {
                    expires = expires.min(b.expires);
                    now < expires
                        && projects
                            .iter()
                            .any(|p| p.sync && p.ids.contains(&b.project))
                        && choices.takes(&projects, b)
                }
                _ => choices.all(Some(&host)),
            };
            if !take {
                self.end(id, now, out);
                continue;
            }
            if wake == Some(id) && now < event.created.saturating_add(WINDOW) {
                self.show(id, now, expires, out);
            }
            if wake == Some(id) {
                if let Some(b) = body.filter(|b| {
                    b.version == NOTIFICATION_CONTENT_VERSION && b.kind != NotificationKind::Unknown
                }) {
                    out.identify(&b);
                    let name = devices.devices.iter().find(|d| d.id == host).and_then(|d| {
                        open_label(held.epoch_keys()?, &self.account, &host, d.label.as_slice())
                            .ok()
                    });
                    let project = projects.iter().find(|p| p.ids.contains(&b.project));
                    let project = project.map(|p| &p.name);
                    let harness = Reader::new(client.clone()).read().ok().and_then(|records| {
                        records
                            .sessions
                            .into_iter()
                            .find(|s| s.home == host && s.token == b.session)
                            .and_then(|s| s.harness)
                    });
                    let presentation = presentation.filter(|p| {
                        matches!(
                            b.kind,
                            NotificationKind::Question | NotificationKind::Finished
                        ) && b.conversation.is_none()
                            && p["id"].is_string()
                    });
                    let hidden = choices.text == Some(false);
                    let private = hidden
                        && matches!(
                            b.kind,
                            NotificationKind::Question | NotificationKind::Finished
                        );
                    out.details = Some(serde_json::json!({
                        "kind": b.kind, "title": (!private).then_some(&b.title), "text": b.text.filter(|_| !hidden),
                        "about": presentation.as_ref().filter(|_| !hidden).map(|p| &p["about"]),
                        "hidden": hidden,
                        "harness": harness, "name": (!private).then_some(&name), "project": (!private).then_some(&project), "remaining": expires-now
                    }));
                    // The desktop can also show the request in its starter's
                    // dock. The phone answers it in the asking session.
                    let token = match b.kind {
                        NotificationKind::Permission | NotificationKind::Question => b.session,
                        _ => b.conversation.unwrap_or(b.session),
                    };
                    let mut destination = serde_json::json!({
                        "machine": host, "token": token,
                        "request": b.request, "title": b.title, "name": name, "project": project
                    });
                    if let Some(shown) = presentation {
                        destination["presentation"] = shown;
                        destination["harness"] = serde_json::json!(harness);
                    }
                    out.destination = Some(destination);
                }
            }
            self.events.insert(id, event);
        }
        Ok(())
    }

    fn keys(client: &Client, bytes: Option<&Bytes>) -> Result<account_store::Account, Error> {
        let mut held = current(client)?;
        let epoch = bytes.and_then(|s| epoch_of(s.as_slice()).ok());
        if held
            .epoch_keys()
            .is_none_or(|keys| epoch.is_some_and(|e| keys.get(e).is_none()))
        {
            keys::take_up(client).map_err(|_| Error::Invalid("notification keys"))?;
            held = current(client)?;
        }
        Ok(held)
    }
}

fn current(client: &Client) -> Result<account_store::Account, Error> {
    keys::held(client).map_err(|error| match error {
        keys::Error::Removed | keys::Error::NotPaired => Error::NotSignedIn,
        _ => Error::Invalid("account store"),
    })
}

fn place<'a>(account: &'a Id, id: &'a str) -> RecordPlace<'a> {
    RecordPlace {
        account,
        id,
        kind: "phone-notifications",
        version: 1,
        schema: 1,
    }
}

/// Local choices share the inbox lock, account binding and atomic replacement.
pub fn settings(client: &Client, save: Option<Choices>) -> Result<serde_json::Value, Error> {
    settings_for(client, save, PushTarget::Firebase)
}

pub fn settings_for(
    client: &Client,
    save: Option<Choices>,
    target: PushTarget,
) -> Result<serde_json::Value, Error> {
    let (held, api, device) = client.account_snapshot()?;
    let path = client.store().folder().join(FILE);
    let mut cache = Cache::load(&path, *held.id(), device).map_err(|_| Error::Invalid("inbox"))?;
    if save.is_none() || !cache.available {
        let account = api.account()?;
        if account.id != *held.id() {
            return Err(Error::SessionChanged);
        }
        cache.available = account
            .notifications
            .as_ref()
            .is_some_and(|c| c.is_available());
        cache.unsupported = account
            .notifications
            .as_ref()
            .is_some_and(|c| !target.supported(c));
        if !cache.available {
            if path.exists() {
                cache.save(&path).map_err(|_| Error::Invalid("inbox"))?;
            }
            return Ok(serde_json::Value::Null);
        }
    }
    let held = Cache::keys(client, None)?;
    if let Some(choices) = save {
        let mut saved = cache.saved(&held)?;
        choices.edit(
            &mut saved.body,
            device,
            client.phone_now().saturating_mul(1000),
        );
        cache.keep(&held, &saved.body)?;
    } else if cache.local.is_none() {
        let (_, body) = registration::remote(&api, &held, device)?;
        if !body.fields.is_empty() {
            cache.keep(&held, &body)?;
        }
    }
    let choices = match cache.choices(&held) {
        Some(c) => c,
        None if cache.local.is_none() => Choices::default(),
        None => return Err(Error::Invalid("choices")),
    };
    cache.save(&path).map_err(|_| Error::Invalid("inbox"))?;
    let synced = Reader::new(client.clone())
        .read()
        .map_err(|_| Error::Invalid("projects"))?;
    let mut projects = Vec::new();
    for p in synced.projects.iter().filter(|p| p.sync) {
        for host in synced
            .sessions
            .iter()
            .filter(|s| s.project == p.id)
            .map(|s| s.home)
            .collect::<BTreeSet<_>>()
        {
            projects.push(serde_json::json!({"host":host,"ids":p.ids,"name":p.name}));
        }
    }
    Ok(serde_json::json!({"choices":choices,"projects":projects,"unsupported":cache.unsupported}))
}

/// Resolve only a freshly verified, still waiting event. No seen write.
pub fn destination(client: &Client, id: Id) -> serde_json::Value {
    // The launcher activity is exported. Only ids previously issued to
    // Android for this registration can open a conversation.
    let Ok(record) = current(client) else {
        return serde_json::json!("unavailable");
    };
    let Some(device) = record.device() else {
        return serde_json::json!("expired");
    };
    let Ok(cache) = Cache::load(&client.store().folder().join(FILE), *record.id(), *device) else {
        return serde_json::json!("unavailable");
    };
    if cache.ended.contains_key(&id)
        || cache
            .consumed
            .get(&id)
            .is_none_or(|t| *t <= client.phone_now())
    {
        return serde_json::json!("expired");
    }
    apple_destination(client, id)
}

/// iOS can display a push without starting Chord. There is no local
/// receipt to require. Only a fresh, verified event can supply the route.
pub fn apple_destination(client: &Client, id: Id) -> serde_json::Value {
    let out = receive(client, Some(id));
    if out.retry {
        return serde_json::json!("unavailable");
    }
    if out.clear || out.cancel.contains(&id) {
        return serde_json::json!("expired");
    }
    out.destination
        .unwrap_or_else(|| serde_json::json!("unavailable"))
}

pub(crate) fn enabled(client: &Client) -> bool {
    let Ok(record) = keys::held(client) else {
        return false;
    };
    let Some(device) = record.device() else {
        return false;
    };
    Cache::load(&client.store().folder().join(FILE), *record.id(), *device)
        .ok()
        .filter(|cache| cache.available)
        .and_then(|cache| cache.choices(&record))
        .is_some_and(|c| c.on)
}

/// What notices of messages that were not sent may say. The devices, the
/// records and the choices are each read once for all of them.
pub struct Sessions {
    client: Client,
    held: account_store::Account,
    choices: Choices,
    records: Synced,
    /// What the account calls its machines, asked with the first notice.
    names: OnceCell<BTreeMap<Id, String>>,
}

impl Sessions {
    /// An error is one of reading them, which may work later.
    pub fn read(client: &Client) -> Result<Self, Error> {
        let held = current(client)?;
        let path = client.store().folder().join(FILE);
        let device = held.device().ok_or(Error::NotSignedIn)?;
        let cache = Cache::load(&path, *held.id(), *device).map_err(|_| Error::Invalid("inbox"))?;
        let choices = match cache.local {
            Some(_) if cache.available => cache.saved(&held)?.choices,
            _ => Choices::default(),
        };
        let records = Reader::new(client.clone()).read();
        Ok(Self {
            client: client.clone(),
            records: records.map_err(|_| Error::Invalid("records"))?,
            held,
            choices,
            names: OnceCell::new(),
        })
    }

    /// What the notice of a message to the session `token` of `host` may say
    /// besides why it was not sent, or `None` where the phone's choices want
    /// no notice of it. It goes without the machine's name where the account
    /// does not tell that now.
    pub fn of(&self, host: &Id, token: &str) -> Option<serde_json::Value> {
        let mut sessions = self.records.sessions.iter();
        let session = sessions.find(|s| s.home == *host && s.token == token);
        let mut projects = self.records.projects.iter();
        let project = session.and_then(|s| projects.find(|p| p.id == s.project));
        if !self.choices.takes_not_sent(project, host) {
            return None;
        }
        Some(serde_json::json!({
            "title": session.map(|s| &s.title), "harness": session.and_then(|s| s.harness.as_ref()),
            "name": self.names.get_or_init(|| self.named().unwrap_or_default()).get(host),
            "project": project.map(|p| &p.name)
        }))
    }

    fn named(&self) -> Option<BTreeMap<Id, String>> {
        let (_, api, _) = self.client.account_snapshot().ok()?;
        let devices = api.asking_once().devices().ok()?;
        let keys = self.held.epoch_keys()?;
        let names = devices.devices.iter().filter_map(|device| {
            let label = device.label.as_slice();
            Some((
                device.id,
                open_label(keys, self.held.id(), &device.id, label).ok()?,
            ))
        });
        Some(names.collect())
    }
}

/// Run under the phone's account operation lock through application of the
/// returned actions. A missing wake means a silent reconciliation.
pub fn receive(client: &Client, wake: Option<Id>) -> Delivery {
    receive_keeping(client, wake, |_| true)
}

/// The same, where `keeps` writes down the messages that were not sent.
/// Their events are only over once it answers true, so that a process that
/// ends in between hears of them again.
pub fn receive_keeping(
    client: &Client,
    wake: Option<Id>,
    keeps: impl Fn(&[NotSent]) -> bool,
) -> Delivery {
    receive_inner(client, wake, false, false, &keeps)
}

/// A foreground Apple push already contains the fixed alert. A failed
/// lookup can still show it unless the phone knows to suppress it. Messages
/// that were not sent have no notice there, and their events end unsaid.
pub fn apple_delivery(client: &Client, wake: Option<Id>, periodic: bool) -> Delivery {
    receive_inner(client, wake, true, periodic && wake.is_none(), &|_| true)
}

fn receive_inner(
    client: &Client,
    wake: Option<Id>,
    apple: bool,
    periodic: bool,
    keeps: &dyn Fn(&[NotSent]) -> bool,
) -> Delivery {
    let mut out = Delivery::default();
    let path = client.store().folder().join(FILE);
    let mut run = || -> Result<(), Error> {
        let (record, api, device) = client.account_snapshot()?;
        if record.phone_finish().is_some() || record.device_keys().is_none() {
            return Err(Error::NotSignedIn);
        }
        let mut cache =
            Cache::load(&path, *record.id(), device).map_err(|_| Error::Invalid("inbox"))?;
        // Work may have been queued before a preference or capability change.
        if wake.is_none() && (!cache.available || !cache.choices(&record).is_some_and(|c| c.on)) {
            return Ok(());
        }
        if let Some(id) = wake.filter(|_| apple) {
            let choices = cache.choices(&record);
            let mut silent =
                cache.ended.contains_key(&id) || choices.as_ref().is_some_and(|c| !c.on);
            if let Some(event) = cache.events.get(&id) {
                let now = client.phone_now();
                silent |= event.expires <= now || event.created.saturating_add(WINDOW) <= now;
                if let Some(body) = event
                    .sealed
                    .as_ref()
                    .and_then(|sealed| {
                        open_notification(
                            record.epoch_keys()?,
                            record.id(),
                            &id,
                            &event.host,
                            sealed.as_slice(),
                        )
                        .ok()
                    })
                    .filter(|body| {
                        body.version == NOTIFICATION_CONTENT_VERSION && body.host == event.host
                    })
                {
                    silent |= body.expires <= now
                        || choices.as_ref().is_some_and(|c| !c.takes(&[], &body));
                    out.identify(&body);
                }
            }
            if silent {
                out.cancel.push(id);
                return Ok(());
            }
        }
        match cache.refresh(periodic, client, &api.asking_once(), wake, &mut out) {
            Ok(()) => (),
            Err(Error::NotFound) => {
                cache.available = false;
                cache.events.clear();
                out.clear = true;
            }
            Err(Error::Unreachable(_)) => {
                out.retry = true;
                if let Some(id) = wake {
                    if cache.available && cache.choices(&record).is_some_and(|c| c.all(None)) {
                        let now = client.phone_now();
                        let mut expires = now.saturating_add(WINDOW);
                        if let Some(event) = cache.events.get(&id) {
                            expires = expires
                                .min(event.expires)
                                .min(event.created.saturating_add(WINDOW));
                            if let Some(body) = event
                                .sealed
                                .as_ref()
                                .and_then(|sealed| {
                                    open_notification(
                                        record.epoch_keys()?,
                                        record.id(),
                                        &id,
                                        &event.host,
                                        sealed.as_slice(),
                                    )
                                    .ok()
                                })
                                .filter(|body| {
                                    body.version == NOTIFICATION_CONTENT_VERSION
                                        && body.host == event.host
                                })
                            {
                                expires = expires.min(body.expires);
                                out.identify(&body);
                                out.cached_kind = Some(body.kind);
                            }
                        }
                        cache.show(id, now, expires, &mut out)
                    }
                }
            }
            Err(e) => return Err(e),
        }
        let current = current(client)?;
        if current.id() != record.id() || current.device() != Some(&device) {
            return Err(Error::SessionChanged);
        }
        if !out.not_sent.is_empty() && !keeps(&out.not_sent) {
            return Err(Error::Invalid("messages not sent"));
        }
        cache.save(&path).map_err(|_| Error::Invalid("inbox"))?;
        if wake.is_none() && !out.retry && !out.clear {
            out.waiting = Some(cache.events.keys().copied().collect());
        }
        Ok(())
    };
    if let Err(e) = run() {
        out.show = None;
        out.not_sent.clear();
        out.details = None;
        out.destination = None;
        if matches!(
            e,
            Error::DeviceRemoved | Error::SignedOut | Error::SignedOutEverywhere
        ) || matches!(
            keys::held(client),
            Err(keys::Error::Removed | keys::Error::NotPaired)
        ) {
            out.clear = true;
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(path.with_extension("json.partial"));
        } else {
            out.retry = true
        }
    }
    if apple && out.retry && !out.clear {
        if let Some(id) = wake.filter(|id| !out.cancel.contains(id)) {
            out.show.get_or_insert((id, WINDOW));
        }
    }
    out
}

#[cfg(test)]
mod tests;
