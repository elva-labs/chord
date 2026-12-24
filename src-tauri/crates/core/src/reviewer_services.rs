//! Permission reviewers that are no harness: HTTP inference endpoints and
//! bridge programs, which the user configures on this machine.
//!
//! The settings hold what each one is, and for an endpoint with a key the
//! name of the keychain item that holds it. The item says which address
//! the key was given for, and the key goes to no other, whatever the
//! settings say by then.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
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
    /// The keychain item that holds the key, never the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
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

    fn key(&self) -> Option<&str> {
        self.endpoint()?.key.as_deref()
    }

    fn origin(&self) -> Option<String> {
        http::address(self.endpoint()?)
            .ok()
            .map(|url| http::origin(&url))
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
                if endpoint
                    .key
                    .as_deref()
                    .is_some_and(|key| uuid::Uuid::parse_str(key).is_err())
                {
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

/// The keychain this process keeps the endpoints' keys in, opened when a
/// key is first needed.
pub struct Keys {
    home: Option<PathBuf>,
    app: AtomicBool,
    opened: Mutex<Option<Arc<dyn Keychain>>>,
    /// Held while a service and its key are changed together.
    changing: Mutex<()>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn item(key: &str) -> String {
    format!("reviewer-key-{key}")
}

impl Keys {
    pub(crate) fn new(home: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            home,
            app: AtomicBool::new(false),
            opened: Mutex::default(),
            changing: Mutex::default(),
        })
    }

    /// Uses the app's own keychain items rather than those of a core that
    /// runs with no window.
    pub(crate) fn of_the_app(&self) {
        self.app.store(true, Ordering::SeqCst);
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
        let app = self.app.load(Ordering::SeqCst);
        let chain = keychain::for_reviewers(&crate::home::dir(home), app)
            .map_err(|error| error.to_string())?;
        *opened = Some(Arc::clone(&chain));
        Ok(chain)
    }

    fn bytes(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        self.chain()?
            .get(&item(key))
            .map_err(|error| error.to_string())
    }

    fn put(&self, key: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        let chain = self.chain()?;
        match bytes {
            Some(bytes) => chain.set(&item(key), bytes),
            None => chain.delete(&item(key)),
        }
        .map_err(|error| error.to_string())
    }

    /// The key `endpoint` has for `origin`, by `deadline`: the system may
    /// ask the user before it answers.
    pub(super) fn key_for(
        self: &Arc<Self>,
        endpoint: &Endpoint,
        origin: &str,
        deadline: Instant,
    ) -> Result<Option<Zeroizing<String>>, AskUser> {
        let Some(key) = endpoint.key.clone() else {
            return Ok(None);
        };
        let signed_out = |reason: &str| AskUser::new(Failure::SignedOut, reason);
        let (sender, answer) = mpsc::channel();
        let keys = Arc::clone(self);
        std::thread::spawn(move || {
            let _ = sender.send(keys.bytes(&key));
        });
        let kept = answer
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| AskUser::new(Failure::TimedOut, "the keychain did not answer in time"))?
            .map_err(|_| signed_out("the endpoint's key could not be read from the keychain"))?
            .ok_or_else(|| signed_out("this machine holds no key for the endpoint"))?;
        let (given_for, key) = std::str::from_utf8(&kept)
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

/// A service as the commands answer with it, without its key's reference.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub id: String,
    /// The route a pin names it by.
    pub route: String,
    /// Whether it has a key. Listing its models tells whether that works.
    pub keyed: bool,
    #[serde(flatten)]
    pub service: Service,
}

impl Listed {
    fn of(id: &str, service: &Service) -> Self {
        let mut shown = service.clone();
        if let Service::Ollama(endpoint) | Service::OpenAi(endpoint) = &mut shown {
            endpoint.key = None;
        }
        Self {
            id: id.to_owned(),
            route: format!("{ROUTE}{id}"),
            keyed: service.key().is_some(),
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
            .map(|(id, service)| Listed::of(id, service))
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
    /// and its key with it. A change that fails leaves both as they were.
    fn put(
        &self,
        id: Option<&str>,
        service: Option<Value>,
        key: KeyChange,
    ) -> Result<Option<Listed>, String> {
        let _changing = held(&self.keys.changing);
        let services = self.store.load().settings.reviewer_services;
        let before = match id {
            Some(id) => Some(services.get(id).ok_or("no such reviewer on this machine")?),
            None => None,
        };
        let new_id = || uuid::Uuid::new_v4().to_string();
        let id = id.map_or_else(new_id, str::to_owned);
        let mut service = match service {
            Some(value) if value.get("key").is_some() => {
                return Err("give the key beside the reviewer, not in it".into());
            }
            Some(value) => Some(read(&id, &value)?),
            None => None,
        };
        if let Some(service) = &service {
            let name = service.name().to_lowercase();
            if services
                .iter()
                .any(|(other, kept)| *other != id && kept.name().to_lowercase() == name)
            {
                return Err("another reviewer has that name".into());
            }
        }

        let old = before.and_then(Service::key).map(str::to_owned);
        let origin = service.as_ref().and_then(Service::origin);
        // The key's reference from here on, and its item where that changes.
        let (reference, change) = match (key, &origin) {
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
                let reference = old.clone().unwrap_or_else(new_id);
                (Some(reference.clone()), Some((reference, Some(bytes))))
            }
            (KeyChange::Keep, Some(origin)) if old.is_some() => {
                if before.and_then(Service::origin).as_ref() != Some(origin) {
                    return Err(
                        "the key was given for another address; give it again or remove it".into(),
                    );
                }
                (old, None)
            }
            _ => (None, old.map(|old| (old, None))),
        };
        if let Some(Service::Ollama(endpoint) | Service::OpenAi(endpoint)) = &mut service {
            endpoint.key = reference;
        }

        let undo = match &change {
            Some((reference, bytes)) => {
                // One that cannot be read can still be replaced or removed,
                // with nothing to go back to.
                let kept = self.keys.bytes(reference);
                self.keys
                    .put(reference, bytes.as_ref().map(|bytes| bytes.as_slice()))?;
                kept.ok().map(|kept| (reference, kept))
            }
            None => None,
        };
        let before = before.cloned();
        let written = self.store.update(&mut |settings, _| {
            let mut services = settings.reviewer_services.clone();
            if services.get(&id) != before.as_ref() {
                return Err("the reviewer was changed meanwhile".into());
            }
            match &service {
                Some(service) => services.insert(id.clone(), service.clone()),
                None => services.remove(&id),
            };
            Ok(serde_json::json!({ FIELD: services }))
        });
        if let Err(error) = written {
            if let Some((reference, kept)) = undo {
                let kept = kept.as_ref().map(|bytes| bytes.as_slice());
                let _ = self.keys.put(reference, kept);
            }
            return Err(error);
        }
        Ok(service.map(|service| Listed::of(&id, &service)))
    }
}

/// The routes through the machine's services.
pub(crate) struct Services<'a> {
    pub list: &'a BTreeMap<String, Service>,
    pub keys: &'a Arc<Keys>,
    pub vars: &'a std::collections::HashMap<String, String>,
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

    fn route(&self, id: &str, service: &Service) -> Route {
        let (mut models, found) = match service {
            Service::Bridge(bridge) => {
                let ready = bridge::program(self, bridge).map(|_| http::Models::default());
                (bridge.models.clone(), ready)
            }
            Service::Ollama(endpoint) | Service::OpenAi(endpoint) => {
                let api = self.api(service).expect("an endpoint has an API");
                (
                    endpoint.models.clone(),
                    api.models(Instant::now() + LIST_WAIT),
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
            local_models: found.local,
            failure: refused.as_ref().map(|why| why.failure),
            unavailable: refused.map(|why| why.reason),
        }
    }
}

impl Transport for Services<'_> {
    fn routes(&self) -> Vec<Route> {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = self
                .list
                .iter()
                .map(|(id, service)| scope.spawn(move || self.route(id, service)))
                .collect();
            jobs.into_iter().map(|job| job.join().unwrap()).collect()
        })
    }

    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        let service = pin
            .route
            .strip_prefix(ROUTE)
            .and_then(|id| self.list.get(id))
            .ok_or("the reviewer is not configured on this machine")?;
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
