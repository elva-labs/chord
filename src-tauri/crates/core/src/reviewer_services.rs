//! Permission reviewers that are no harness: HTTP inference endpoints and
//! bridge programs, which the user configures on this machine.
//!
//! The settings hold what each one is, and for an endpoint with a key the
//! name of the keychain item that holds it. The item says which address
//! the key was given for, and the key goes to no other, whatever the
//! settings say by then.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::{bridge, http, AskUser, Failure, Pin, Request, Response, Route, Transport};
use crate::account_store::keychain::{self, Keychain};
use crate::settings;

/// The settings field that holds the services, by id.
pub const FIELD: &str = "reviewerServices";

/// What a service's route begins with. No harness's id holds a colon.
const ROUTE: &str = "service:";

/// How long an endpoint has to list its models.
const LIST_WAIT: Duration = Duration::from_secs(5);

const MOST_SERVICES: usize = 32;
const LONGEST_NAME: usize = 40;
const MOST_MODELS: usize = 256;
const LONGEST_MODEL: usize = 256;
/// Windows keeps no longer item, and no provider's key comes near it.
const LONGEST_KEY: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Service {
    /// A server that speaks Ollama's own API.
    Ollama(Endpoint),
    /// A server that speaks OpenAI's chat completions.
    OpenAi(Endpoint),
    Bridge(Bridge),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub name: String,
    /// The address the API's own paths are put after.
    pub url: String,
    /// The item of the app's keychain that holds the key, never the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The same for a core with no window on this machine, which has items
    /// of its own and shares these settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_key: Option<String>,
    /// Models the user named, for a server that lists none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// Whether plain http may leave this machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain_http: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bridge {
    pub name: String,
    /// An absolute path, started as it is with no shell.
    pub program: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// The argument the model follows. The model is always the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_arg: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

impl Endpoint {
    /// The item of the app, or of a core with no window.
    fn item(&self, app: bool) -> &Option<String> {
        if app {
            &self.key
        } else {
            &self.remote_key
        }
    }
}

impl Service {
    pub(crate) fn name(&self) -> &str {
        match self {
            Service::Ollama(endpoint) | Service::OpenAi(endpoint) => &endpoint.name,
            Service::Bridge(bridge) => &bridge.name,
        }
    }

    fn endpoint(&self) -> Option<&Endpoint> {
        match self {
            Service::Ollama(endpoint) | Service::OpenAi(endpoint) => Some(endpoint),
            Service::Bridge(_) => None,
        }
    }

    fn endpoint_mut(&mut self) -> Option<&mut Endpoint> {
        match self {
            Service::Ollama(endpoint) | Service::OpenAi(endpoint) => Some(endpoint),
            Service::Bridge(_) => None,
        }
    }

    fn key(&self, app: bool) -> Option<&str> {
        self.endpoint()?.item(app).as_deref()
    }

    fn origin(&self) -> Option<String> {
        http::address(self.endpoint()?)
            .ok()
            .map(|url| http::origin(&url))
    }

    /// What a pin holds of the service it was made for: a digest of where a
    /// review goes and as whom, which the names and the models listed are
    /// no part of. A new key is another item, so it changes this too.
    pub(crate) fn binding(&self) -> String {
        let of = |kind: &str, endpoint: &Endpoint| {
            let url = http::address(endpoint).map_or_else(|_| endpoint.url.clone(), String::from);
            json!([
                kind,
                url.trim_end_matches('/'),
                endpoint.key,
                endpoint.remote_key
            ])
        };
        let what = match self {
            Service::Ollama(endpoint) => of("ollama", endpoint),
            Service::OpenAi(endpoint) => of("openai", endpoint),
            Service::Bridge(bridge) => {
                json!(["bridge", bridge.program, bridge.args, bridge.model_arg])
            }
        };
        Sha256::digest(what.to_string())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Whether it can be used as written, or why not. The reason never
    /// quotes a value, which may hold a key put in the wrong place.
    fn check(&self) -> Result<(), String> {
        let name = self.name();
        if name.is_empty()
            || name.trim() != name
            || name.chars().count() > LONGEST_NAME
            || name.chars().any(char::is_control)
        {
            return Err(format!(
                "a reviewer's name is 1 to {LONGEST_NAME} characters on one line"
            ));
        }
        let models = match self {
            Service::Ollama(endpoint) | Service::OpenAi(endpoint) => {
                http::address(endpoint)?;
                let mut items = endpoint.key.iter().chain(&endpoint.remote_key);
                if !items.all(|item| is_item(item)) {
                    return Err("a key is kept in the keychain, not in the settings".into());
                }
                &endpoint.models
            }
            Service::Bridge(bridge) => {
                bridge::check(bridge)?;
                &bridge.models
            }
        };
        if models.len() > MOST_MODELS || !models.iter().all(|model| valid_model(model)) {
            return Err("a reviewer's models are a list of model ids".into());
        }
        Ok(())
    }
}

pub(super) fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= LONGEST_MODEL
        && model.trim() == model
        && !model.starts_with('-')
        && !model.chars().any(char::is_control)
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The service a pin names, where it is still the one that was chosen.
/// None for a pin on a harness.
pub(crate) fn chosen<'a>(
    services: &'a BTreeMap<String, Service>,
    pin: &Pin,
) -> Result<Option<&'a Service>, AskUser> {
    let Some(id) = pin.route.strip_prefix(ROUTE) else {
        return Ok(None);
    };
    let service = services
        .get(id)
        .ok_or("the reviewer is not configured on this machine")?;
    if pin.binding.as_deref() != Some(service.binding().as_str()) {
        return Err(AskUser::new(
            Failure::Changed,
            "the reviewer is not what it was when it was chosen; choose it again",
        ));
    }
    Ok(Some(service))
}

/// One entry of the settings' table, or why it is not used.
pub(crate) fn read(id: &str, value: &Value) -> Result<Service, String> {
    if !valid_id(id) {
        return Err("a reviewer's id is letters, digits and hyphens".into());
    }
    let service: Service = serde_json::from_value(value.clone()).map_err(|_| {
        "a reviewer is an ollama or openai endpoint with a name and a url, or a bridge with a name and a program"
    })?;
    service.check()?;
    Ok(service)
}

/// The settings' whole table.
pub(crate) fn read_all(value: &Value) -> Result<BTreeMap<String, Service>, String> {
    let table = value
        .as_object()
        .ok_or("the reviewers are a table of endpoints and bridges by id")?;
    if table.len() > MOST_SERVICES {
        return Err(too_many());
    }
    table
        .iter()
        .map(|(id, value)| Ok((id.clone(), read(id, value)?)))
        .collect()
}

pub(crate) fn too_many() -> String {
    format!("the settings hold {MOST_SERVICES} reviewers at most")
}

pub(crate) fn is_full(services: &BTreeMap<String, Service>) -> bool {
    services.len() >= MOST_SERVICES
}

/// What the keychain answered for one item.
type Kept = Arc<Result<Option<Zeroizing<Vec<u8>>>, String>>;

/// One item being asked for, which everyone who needs it waits on.
#[derive(Default)]
struct Lookup {
    kept: Mutex<Option<Kept>>,
    told: Condvar,
}

/// The keychain this process keeps the endpoints' keys in, opened when a
/// key is first needed.
pub struct Keys {
    home: Option<PathBuf>,
    app: AtomicBool,
    opened: Mutex<Option<Arc<dyn Keychain>>>,
    /// The items being asked for. The system may have asked the user, and
    /// is not made to ask again meanwhile.
    looking: Mutex<HashMap<String, Arc<Lookup>>>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the name of a key's item begins with, so that a key written into
/// the settings is not taken for one.
const ITEM: &str = "reviewer-key-";

/// The name of an item for a new key. An item is written once.
fn new_item() -> String {
    format!("{ITEM}{}", uuid::Uuid::new_v4())
}

fn is_item(key: &str) -> bool {
    key.strip_prefix(ITEM)
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
}

impl Keys {
    pub(crate) fn new(home: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            home,
            app: AtomicBool::new(false),
            opened: Mutex::default(),
            looking: Mutex::default(),
        })
    }

    /// Uses the app's own keychain items rather than those of a core that
    /// runs with no window.
    pub(crate) fn of_the_app(&self) {
        self.app.store(true, Ordering::SeqCst);
    }

    fn is_of_the_app(&self) -> bool {
        self.app.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn keep_in(&self, keychain: impl Keychain + 'static) {
        *held(&self.opened) = Some(Arc::new(keychain));
    }

    fn chain(&self) -> Result<Arc<dyn Keychain>, String> {
        let mut opened = held(&self.opened);
        if let Some(chain) = &*opened {
            return Ok(Arc::clone(chain));
        }
        let home = self.home.as_deref().ok_or("no home directory")?;
        let app = self.is_of_the_app();
        let chain = keychain::for_reviewers(&crate::home::dir(home), app)
            .map_err(|error| error.to_string())?;
        *opened = Some(Arc::clone(&chain));
        Ok(chain)
    }

    fn bytes(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        self.chain()?.get(key).map_err(|error| error.to_string())
    }

    fn put(&self, key: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        let chain = self.chain()?;
        match bytes {
            Some(bytes) => chain.set(key, bytes),
            None => chain.delete(key),
        }
        .map_err(|error| error.to_string())
    }

    /// What the keychain holds as `key`, where it answers by `deadline`.
    fn look_up(self: &Arc<Self>, key: &str, deadline: Instant) -> Option<Kept> {
        let lookup = {
            let mut looking = held(&self.looking);
            if let Some(lookup) = looking.get(key) {
                Arc::clone(lookup)
            } else {
                let lookup = Arc::new(Lookup::default());
                looking.insert(key.to_owned(), Arc::clone(&lookup));
                let (keys, key, told) = (Arc::clone(self), key.to_owned(), Arc::clone(&lookup));
                std::thread::spawn(move || {
                    let kept = Arc::new(keys.bytes(&key));
                    held(&keys.looking).remove(&key);
                    *held(&told.kept) = Some(kept);
                    told.told.notify_all();
                });
                lookup
            }
        };
        let left = deadline.saturating_duration_since(Instant::now());
        let (kept, _) = lookup
            .told
            .wait_timeout_while(held(&lookup.kept), left, |kept| kept.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        kept.clone()
    }

    /// The key `endpoint` has for `origin`, by `deadline`: the system may
    /// ask the user before it answers.
    pub(super) fn key_for(
        self: &Arc<Self>,
        endpoint: &Endpoint,
        origin: &str,
        deadline: Instant,
    ) -> Result<Option<Zeroizing<String>>, AskUser> {
        let signed_out = |reason: &str| AskUser::new(Failure::SignedOut, reason);
        let app = self.is_of_the_app();
        let Some(key) = endpoint.item(app) else {
            // An endpoint that takes a key is not asked without one.
            return match endpoint.item(!app) {
                Some(_) => Err(signed_out("the endpoint's key was not given here")),
                None => Ok(None),
            };
        };
        let kept = self.look_up(key, deadline).ok_or_else(|| {
            AskUser::new(Failure::TimedOut, "the keychain did not answer in time")
        })?;
        let kept = kept
            .as_ref()
            .as_ref()
            // A keychain can be locked for a moment, which is no lost login.
            .map_err(|_| "the endpoint's key could not be read from the keychain")?
            .as_ref()
            .ok_or_else(|| signed_out("this machine holds no key for the endpoint"))?;
        let (given_for, key) = std::str::from_utf8(kept)
            .ok()
            .and_then(|text| text.split_once('\n'))
            .ok_or_else(|| signed_out("the endpoint's key cannot be read"))?;
        if given_for != origin {
            return Err(signed_out(
                "the endpoint's key was given for another address; enter it again",
            ));
        }
        Ok(Some(Zeroizing::new(key.to_owned())))
    }
}

/// What a change does with an endpoint's key.
pub enum KeyChange {
    Keep,
    Remove,
    Set(Zeroizing<String>),
}

impl KeyChange {
    /// The `key` of a request's parameters: left out keeps the key and
    /// null removes it.
    pub fn read(value: Option<Value>) -> Result<Self, String> {
        match value {
            None => Ok(KeyChange::Keep),
            Some(Value::Null) => Ok(KeyChange::Remove),
            Some(Value::String(key)) => Ok(KeyChange::Set(Zeroizing::new(key))),
            Some(_) => Err("a key is text, or null for none".into()),
        }
    }
}

/// A service as the commands answer with it, without its keys' items.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub id: String,
    /// The route a pin names it by.
    pub route: String,
    /// Whether it has a key of whoever answers. Listing its models tells whether that works.
    pub keyed: bool,
    #[serde(flatten)]
    pub service: Service,
}

impl Listed {
    fn of(id: &str, service: &Service, app: bool) -> Self {
        let mut shown = service.clone();
        if let Some(endpoint) = shown.endpoint_mut() {
            endpoint.key = None;
            endpoint.remote_key = None;
        }
        Self {
            id: id.to_owned(),
            route: format!("{ROUTE}{id}"),
            keyed: service.key(app).is_some(),
            service: shown,
        }
    }
}

/// The machine's services, for the commands that change them.
pub(crate) struct Editor<'a> {
    pub store: &'a settings::Store,
    pub keys: &'a Keys,
}

impl Editor<'_> {
    pub fn list(&self) -> Vec<Listed> {
        let services = self.store.load().settings.reviewer_services;
        services
            .iter()
            .map(|(id, service)| Listed::of(id, service, self.keys.is_of_the_app()))
            .collect()
    }

    pub fn add(&self, service: Value, key: KeyChange) -> Result<Listed, String> {
        self.put(None, Some(service), key)
            .map(|listed| listed.expect("an added reviewer is listed"))
    }

    pub fn change(&self, id: &str, service: Value, key: KeyChange) -> Result<Listed, String> {
        self.put(Some(id), Some(service), key)
            .map(|listed| listed.expect("a changed reviewer is listed"))
    }

    /// Removes a service and its key. A pin on it stays, and says that the
    /// reviewer is gone.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.put(Some(id), None, KeyChange::Remove).map(|_| ())
    }

    /// Puts `service` in place of the one under `id`, or under a new id,
    /// and its key with it. A new key is kept before the settings name it,
    /// and an old one deleted once they do not, so a review under way
    /// finds the key it began with or none. A change that is not saved
    /// leaves both as they were.
    fn put(
        &self,
        id: Option<&str>,
        service: Option<Value>,
        key: KeyChange,
    ) -> Result<Option<Listed>, String> {
        let app = self.keys.is_of_the_app();
        let services = self.store.load().settings.reviewer_services;
        let before = match id {
            Some(id) => Some(services.get(id).ok_or("no such reviewer on this machine")?),
            None => None,
        };
        let id = id.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
        let mut service = match service {
            Some(value) if value.get("key").or(value.get("remoteKey")).is_some() => {
                return Err("give the key beside the reviewer, not in it".into());
            }
            Some(value) => Some(read(&id, &value)?),
            None => None,
        };
        name_is_free(&services, &id, service.as_ref())?;

        let old = before.and_then(|before| before.key(app)).map(str::to_owned);
        let origin = service.as_ref().and_then(Service::origin);
        let mut added = None;
        let reference = match (key, &origin) {
            (KeyChange::Set(_), None) => return Err("a bridge takes no key".into()),
            (KeyChange::Set(key), Some(origin)) => {
                if key.is_empty()
                    || key.len() > LONGEST_KEY
                    || !key.bytes().all(|byte| byte.is_ascii_graphic())
                {
                    return Err("a key is one line of plain characters with no spaces".into());
                }
                let mut bytes = Zeroizing::new(Vec::with_capacity(origin.len() + key.len() + 1));
                bytes.extend_from_slice(origin.as_bytes());
                bytes.push(b'\n');
                bytes.extend_from_slice(key.as_bytes());
                let item = new_item();
                self.keys.put(&item, Some(&bytes))?;
                added = Some(item.clone());
                Some(item)
            }
            (KeyChange::Keep, Some(origin)) if old.is_some() => {
                if before.and_then(Service::origin).as_ref() != Some(origin) {
                    return Err(
                        "the key was given for another address; give it again or remove it".into(),
                    );
                }
                old.clone()
            }
            _ => None,
        };
        if let Some(endpoint) = service.as_mut().and_then(Service::endpoint_mut) {
            // The other's key goes to the address it was given for alone.
            let others = before
                .and_then(|before| before.key(!app))
                .map(str::to_owned);
            (endpoint.key, endpoint.remote_key) = if app {
                (reference.clone(), others)
            } else {
                (others, reference.clone())
            };
        }

        let written = self.store.update(&mut |settings, _| {
            let mut services = settings.reviewer_services.clone();
            if services.get(&id) != before {
                return Err("the reviewer was changed meanwhile".into());
            }
            name_is_free(&services, &id, service.as_ref())?;
            match &service {
                Some(service) => services.insert(id.clone(), service.clone()),
                None => services.remove(&id),
            };
            Ok(json!({ FIELD: services }))
        });
        if let Err(error) = written {
            return Err(match added.map(|item| self.delete(&item)) {
                Some(Err(left)) => format!("{error}. The new key is not used, but {left}"),
                _ => error,
            });
        }
        if let Some(old) = old.filter(|old| reference.as_ref() != Some(old)) {
            self.delete(&old)
                .map_err(|left| format!("the change is saved, but {left}"))?;
        }
        Ok(service.map(|service| Listed::of(&id, &service, app)))
    }

    /// Deletes a key's item, or says which one is left.
    fn delete(&self, item: &str) -> Result<(), String> {
        self.keys.put(item, None).map_err(|error| {
            format!(
                "the keychain item {item} could not be deleted and may still hold a key ({error})"
            )
        })
    }
}

fn name_is_free(
    services: &BTreeMap<String, Service>,
    id: &str,
    service: Option<&Service>,
) -> Result<(), String> {
    let Some(name) = service.map(|service| service.name().to_lowercase()) else {
        return Ok(());
    };
    let taken =
        |(other, kept): (&String, &Service)| other != id && kept.name().to_lowercase() == name;
    if services.iter().any(taken) {
        return Err("another reviewer has that name".into());
    }
    Ok(())
}

/// The routes through the machine's services.
pub(crate) struct Services<'a> {
    pub list: &'a BTreeMap<String, Service>,
    pub keys: &'a Arc<Keys>,
    pub vars: &'a HashMap<String, String>,
    pub home: &'a Path,
    /// The folders no bridge is started from.
    pub projects: Vec<PathBuf>,
    /// Whether the server on a port of this machine is Ollama itself.
    pub runs_here: fn(u16) -> bool,
}

impl Services<'_> {
    /// Whether a pin's route is one of these, on the machine or gone.
    pub fn has(route: &str) -> bool {
        route.starts_with(ROUTE)
    }

    fn api<'a>(&'a self, service: &'a Service) -> Option<http::Api<'a>> {
        let ollama = matches!(service, Service::Ollama(_));
        Some(http::Api {
            endpoint: service.endpoint()?,
            ollama,
            keys: self.keys,
            runs_here: self.runs_here,
        })
    }

    pub(crate) fn load(&self, pin: &Pin, cancel: &crate::short_lived::Cancel) -> bool {
        pin.account.is_none()
            && valid_model(&pin.model)
            && chosen(self.list, pin)
                .ok()
                .flatten()
                .and_then(|service| self.api(service))
                .is_some_and(|api| api.load(&pin.model, cancel))
    }

    pub(crate) fn still_local(&self, pin: &Pin, deadline: Instant, digest: Option<&str>) -> bool {
        chosen(self.list, pin)
            .ok()
            .flatten()
            .and_then(|s| self.api(s))
            .and_then(|api| api.models(deadline, None).ok())
            .is_some_and(|models| {
                models.local.contains(&pin.model)
                    && digest.is_some()
                    && models.digests.get(&pin.model).map(String::as_str) == digest
            })
    }

    fn route(&self, id: &str, service: &Service, cancel: &crate::short_lived::Cancel) -> Route {
        let (mut models, found) = match service {
            Service::Bridge(bridge) => {
                let ready = bridge::program(self, bridge, None).map(|_| http::Models::default());
                (bridge.models.clone(), ready)
            }
            Service::Ollama(endpoint) | Service::OpenAi(endpoint) => {
                let api = self.api(service).expect("an endpoint has an API");
                (
                    endpoint.models.clone(),
                    api.models(Instant::now() + LIST_WAIT, Some(cancel.clone())),
                )
            }
        };
        let (found, refused) = match found {
            Ok(found) => (found, None),
            Err(why) => (http::Models::default(), Some(why)),
        };
        for model in found.all {
            if !models.contains(&model) {
                models.push(model);
            }
        }
        Route {
            route: format!("{ROUTE}{id}"),
            name: service.name().to_owned(),
            account: None,
            local: !models.is_empty() && models.iter().all(|model| found.local.contains(model)),
            models,
            ollama: matches!(service, Service::Ollama(_)).then_some(found.digests),
            local_models: found.local,
            binding: Some(service.binding()),
            failure: refused.as_ref().map(|why| why.failure),
            unavailable: refused.map(|why| why.reason),
        }
    }
}

impl Services<'_> {
    /// What a review for `pin` goes to now, or why it cannot. For a bridge
    /// its files as they are now have a part in it.
    pub(crate) fn standing(&self, pin: &Pin) -> Result<String, AskUser> {
        let service = chosen(self.list, pin)?.ok_or("not an endpoint or a bridge")?;
        let mut hash = Sha256::new();
        hash.update(service.binding());
        if let Service::Bridge(bridge) = service {
            hash.update(bridge::files(self, bridge, None)?);
        }
        Ok(super::digest(hash))
    }
}

impl Services<'_> {
    pub(crate) fn scan(
        &self,
        cancel: &crate::short_lived::Cancel,
        only_ollama: bool,
    ) -> Vec<Route> {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = self
                .list
                .iter()
                .filter(|(_, s)| !only_ollama || matches!(s, Service::Ollama(_)))
                .map(|(id, service)| {
                    scope.spawn(move || {
                        (!cancel.load(std::sync::atomic::Ordering::SeqCst))
                            .then(|| self.route(id, service, cancel))
                    })
                })
                .collect();
            jobs.into_iter()
                .filter_map(|job| job.join().unwrap())
                .collect()
        })
    }
}
impl Transport for Services<'_> {
    fn routes(&self) -> Vec<Route> {
        self.scan(&Default::default(), false)
    }
    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        let service = chosen(self.list, pin)?.ok_or("not an endpoint or a bridge")?;
        if pin.account.is_some() {
            return Err("an endpoint or a bridge has no harness account".into());
        }
        if !valid_model(&pin.model) {
            return Err(AskUser::new(Failure::UnknownModel, "not a model id"));
        }
        match service {
            Service::Bridge(bridge) => bridge::send(self, bridge, &pin.model, request),
            Service::Ollama(_) | Service::OpenAi(_) => self
                .api(service)
                .expect("an endpoint has an API")
                .send(&pin.model, request),
        }
    }
}

/// Every reviewer of the machine: the harnesses and the services.
pub(crate) struct Machine<'a> {
    pub harnesses: super::Harnesses<'a>,
    pub services: Services<'a>,
}

impl Machine<'_> {
    /// What a review for `pin` runs as now. It differs once the service, the
    /// login or the harness is another.
    pub(crate) fn standing(&self, pin: &Pin) -> Result<String, AskUser> {
        if Services::has(&pin.route) {
            self.services.standing(pin)
        } else {
            self.harnesses.standing(pin)
        }
    }
}

impl Transport for Machine<'_> {
    fn routes(&self) -> Vec<Route> {
        let mut routes = self.harnesses.routes();
        routes.extend(self.services.routes());
        routes
    }

    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        if Services::has(&pin.route) {
            self.services.send(pin, request)
        } else {
            self.harnesses.send(pin, request)
        }
    }
}

#[cfg(test)]
#[path = "reviewer_services_tests.rs"]
mod tests;
