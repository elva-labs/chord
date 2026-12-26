//! Phone-owned notification preferences and push address. The sealed
//! local copy is also the pending write, including its original stamps.
use super::*;
use crate::account_sync::{
    body::{Body, Entry},
    clock::Clock,
    open_body,
};

const KIND: &str = "notifications";

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Saved {
    #[serde(flatten)]
    pub choices: Choices,
    #[serde(default, rename = "_sync")]
    pub body: Body,
}

impl Choices {
    /// Only fields edited on this phone get new stamps. The optional
    /// text field belongs to clients that expose that choice.
    pub fn edit(&self, body: &mut Body, device: Id, now_ms: u64) {
        let mut clock = Clock::default();
        for entry in body.fields.values() {
            clock.observe(entry.stamp, now_ms);
        }
        let mut fields = serde_json::json!({
            "on":self.on, "question":self.question.unwrap_or(true),
            "permission":self.permission.unwrap_or(true),"finished":self.finished.unwrap_or(true),
            "machines":self.machines,"projects":self.projects
        });
        if let Some(text) = self.text {
            fields["text"] = text.into();
        }
        for (field, value) in fields.as_object().expect("preference fields") {
            let current = body.fields.get(field);
            if current.is_some_and(|e| e.value == *value) {
                continue;
            }
            let mut entry = Entry::new(value.clone(), clock.stamp_over(current, now_ms), device);
            if let Some(old) = current {
                entry.rest = old.rest.clone();
            }
            body.set(field, entry);
        }
    }
}

impl Cache {
    pub(super) fn saved(&self, held: &account_store::Account) -> Result<Saved, Error> {
        let Some(local) = &self.local else {
            return Ok(Saved::default());
        };
        let raw = open_record(
            held.epoch_keys().ok_or(Error::NotSignedIn)?,
            &place(&self.account, &self.device.to_string()),
            local.as_slice(),
        )
        .map_err(|_| Error::Invalid("choices"))?;
        let mut saved: Saved =
            serde_json::from_slice(&raw).map_err(|_| Error::Invalid("choices"))?;
        saved.choices.text = saved
            .body
            .fields
            .get("text")
            .and_then(|e| e.value.as_bool());
        Ok(saved)
    }

    pub(super) fn keep(&mut self, held: &account_store::Account, body: &Body) -> Result<(), Error> {
        let choices = serde_json::from_value(crate::account_records::values(body).into())
            .map_err(|_| Error::Invalid("choices"))?;
        let raw = serde_json::to_vec(&Saved {
            choices,
            body: body.clone(),
        })
        .map_err(|_| Error::Invalid("choices"))?;
        self.local = Some(
            seal_record(
                held.epoch_keys().ok_or(Error::NotSignedIn)?,
                &place(&self.account, &self.device.to_string()),
                &raw,
            )
            .map_err(|_| Error::Invalid("choices"))?
            .into(),
        );
        Ok(())
    }
}

pub(super) fn remote(
    api: &Api,
    held: &account_store::Account,
    device: Id,
) -> Result<(u64, Body), Error> {
    let id = device.to_string();
    let record = match api.record(KIND, &id) {
        Ok(r) if r.kind == KIND && r.id == id && r.schema == 1 => r,
        Ok(_) => return Err(Error::Invalid("notification record")),
        Err(Error::NotFound) => return Ok((0, Body::default())),
        Err(e) => return Err(e),
    };
    if record.deleted {
        return Ok((record.version, Body::default()));
    }
    let location = RecordPlace {
        account: held.id(),
        id: &id,
        kind: KIND,
        version: record.version,
        schema: 1,
    };
    let raw = record.body.ok_or(Error::Invalid("missing choices"))?;
    let body = open_body(
        held.epoch_keys().ok_or(Error::NotSignedIn)?,
        &location,
        raw.as_slice(),
    )
    .map_err(|_| Error::Invalid("notification fields"))?;
    Ok((record.version, body))
}

fn publish(
    api: &Api,
    held: &account_store::Account,
    device: Id,
    local: &Body,
    published: impl FnOnce(),
) -> Result<Body, Error> {
    let id = device.to_string();
    for _ in 0..4 {
        let (version, mut body) = remote(api, held, device)?;
        if body.merge(local).is_empty() {
            return Ok(body);
        }
        let location = RecordPlace {
            account: held.id(),
            kind: KIND,
            id: &id,
            version: version.checked_add(1).ok_or(Error::Invalid("version"))?,
            schema: 1,
        };
        let bytes = seal_record(
            held.epoch_keys().ok_or(Error::NotSignedIn)?,
            &location,
            &body.to_json(),
        )
        .map_err(|_| Error::Invalid("choices"))?;
        let put = PutRecord {
            if_version: version,
            schema: 1,
            body: bytes.into(),
            deleted: false,
        };
        match api.put_record(KIND, &id, &put) {
            Ok(_) => {
                published();
                return Ok(body);
            }
            Err(Error::Conflict { .. }) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(Error::Invalid("concurrent notification edits"))
}

#[derive(Clone, Copy)]
pub enum PushTarget {
    Firebase,
    AppleSandbox,
    AppleProduction,
}

impl PushTarget {
    fn registration(self, address: String) -> PushRegistration {
        let (provider, environment, address_version) = match self {
            Self::Firebase => (
                PushProvider::Fcm,
                if cfg!(debug_assertions) {
                    PushEnvironment::Dev
                } else {
                    PushEnvironment::Production
                },
                FCM_REGISTRATION_TOKEN,
            ),
            Self::AppleSandbox => (
                PushProvider::Apns,
                PushEnvironment::Sandbox,
                APNS_DEVICE_TOKEN,
            ),
            Self::AppleProduction => (
                PushProvider::Apns,
                PushEnvironment::Production,
                APNS_DEVICE_TOKEN,
            ),
        };
        PushRegistration {
            provider,
            environment,
            address_version,
            address,
        }
    }

    pub(super) fn supported(self, cap: &NotificationsCapability) -> bool {
        // The capability checks the token format even before the phone asks for one.
        cap.takes(&self.registration("00".into()))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Registration {
    Idle,
    OlderService,
    Unsupported,
    RefreshIn(u64),
}

/// Called under the account operation lock. Only the provider sees the
/// token outside the authenticated request. WorkManager keeps no token.
pub fn maintain(
    client: &Client,
    allowed: bool,
    token: impl FnOnce() -> Option<String>,
) -> Result<Registration, Error> {
    maintain_with_publish(client, allowed, token, || {})
}

/// Tells the running app as soon as a choices write succeeds, independently
/// of push registration, which may need to wait for the provider.
pub fn maintain_with_publish(
    client: &Client,
    allowed: bool,
    token: impl FnOnce() -> Option<String>,
    published: impl FnOnce(),
) -> Result<Registration, Error> {
    maintain_for(client, PushTarget::Firebase, allowed, token, published)
}

pub fn maintain_for(
    client: &Client,
    target: PushTarget,
    allowed: bool,
    token: impl FnOnce() -> Option<String>,
    published: impl FnOnce(),
) -> Result<Registration, Error> {
    let path = client.store().folder().join(FILE);
    if !path.exists() {
        return Ok(Registration::Idle);
    }
    let (held, api, device) = client.account_snapshot()?;
    let api = api.asking_once();
    let mut cache = Cache::load(&path, *held.id(), device).map_err(|_| Error::Invalid("inbox"))?;
    if cache.local.is_none() {
        return Ok(Registration::Idle);
    }
    let mut saved = cache.saved(&held)?;
    if saved.body.fields.is_empty() {
        saved.choices.edit(
            &mut saved.body,
            device,
            client.phone_now().saturating_mul(1000),
        );
    }
    // A sleeping phone advertises its cards with its push preferences.
    let capability = crate::protocol::CONDUCT_QUESTIONS;
    if !saved.body.fields.contains_key(capability) {
        let now = client.phone_now().saturating_mul(1000);
        let stamp = Clock::default().stamp_over(None, now);
        saved
            .body
            .set(capability, Entry::new(true.into(), stamp, device));
    }
    let remove = !allowed || !saved.choices.on;
    let deletion = if remove {
        api.unregister_push()
    } else {
        Ok(())
    };
    let body = publish(&api, &held, device, &saved.body, published)?;
    cache.keep(&held, &body)?;
    cache.save(&path).map_err(|_| Error::Invalid("inbox"))?;
    let enabled = cache.choices(&held).is_some_and(|c| c.on);
    if !allowed || !enabled {
        let result = if remove {
            deletion
        } else {
            api.unregister_push()
        };
        return match result {
            Ok(()) => Ok(Registration::Idle),
            Err(Error::NotFound) => Ok(Registration::OlderService),
            Err(error) => Err(error),
        };
    }
    let account = api.account()?;
    if account.id != *held.id() {
        return Err(Error::SessionChanged);
    }
    let Some(cap) = account.notifications.filter(|c| c.is_available()) else {
        return Ok(Registration::OlderService);
    };
    if !target.supported(&cap) {
        return Ok(Registration::Unsupported);
    }
    let Some(address) = token() else {
        return Ok(Registration::Idle);
    };
    // Fetching the provider token can release the account lock. A sign-out
    // or a newer choices write takes precedence over this worker.
    let latest = current(client)?;
    if latest.id() != held.id()
        || latest.device() != Some(&device)
        || Cache::load(&path, *held.id(), device)
            .map_err(|_| Error::Invalid("inbox"))?
            .local
            != cache.local
    {
        return Err(Error::SessionChanged);
    }
    if address.is_empty() || address.len() > PUSH_ADDRESS_BYTES {
        return Err(Error::Invalid("push address"));
    }
    let registration = target.registration(address);
    if !cap.takes(&registration) {
        return Err(Error::Invalid("push address"));
    }
    match api.register_push(&registration) {
        Ok(answer) => Ok(Registration::RefreshIn(
            answer.refresh_by.saturating_sub(client.phone_now()),
        )),
        Err(Error::NotFound) => Ok(Registration::OlderService),
        Err(e) => Err(e),
    }
}

/// Best effort before removing the phone itself, which also removes its registration.
pub fn unregister(client: &Client) {
    if client.store().folder().join(FILE).exists() {
        if let Ok((_, api, _)) = client.account_snapshot() {
            let _ = api.asking_once().unregister_push();
        }
    }
}
