//! The permission reviewers of the machine: the one chosen, the routes to
//! choose from, and the endpoints and bridges the user configured.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::Core;
use crate::adapter::Registry;
use crate::env;
use crate::reviewer::automatic::{Change, Choice, Context, Grant};
use crate::reviewer::services::{chosen, Editor, KeyChange, Keys, Listed, Machine, Services};
use crate::reviewer::{review, AskUser, Harnesses, Pin, Request, Response, Route, Transport};
use crate::settings::Settings;

/// The folders of the projects open here and of those with sessions Chord
/// knows.
pub(super) fn project_folders(
    open: &Mutex<Vec<PathBuf>>,
    store: Option<&crate::session_store::SessionStore>,
) -> Vec<PathBuf> {
    let mut folders = open.lock().expect("open projects").clone();
    if let Some(Ok(stored)) = store.map(|store| store.get()) {
        let data = stored.data;
        let kept = data.tokens.into_values().map(|token| token.project);
        folders.extend(data.mine.into_keys().chain(kept).map(PathBuf::from));
    }
    folders.retain(|folder| folder.is_absolute());
    folders.sort();
    folders.dedup();
    folders
}

fn grants(settings: &Settings) -> Vec<Grant> {
    settings
        .reviewer_hosted
        .iter()
        .filter_map(|v| serde_json::from_value(v.clone()).ok())
        .collect()
}

/// Conversation updates read the worker's catalogue without starting discovery.
/// Keeping this flag inside the context makes older hosts refuse a cached read.
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StatusRequest {
    route: String,
    account: Option<String>,
    cached: bool,
}

impl Core {
    pub fn reviewer_status(&self, request: StatusRequest) -> Result<Value, String> {
        let host = self.reviews.as_ref().ok_or("no reviewer host")?;
        let context = Context {
            route: request.route,
            account: request.account,
        };
        let catalogue = if request.cached {
            host.cached_catalogue()
        } else {
            host.discover()?
        };
        let settings = self.settings()?.load().settings;
        let choice = Choice::of(&settings);
        let hosted = grants(&settings);
        let inactive: Vec<_> = hosted
            .iter()
            .filter(|g| {
                !catalogue
                    .groups
                    .iter()
                    .any(|group| group.grant.as_ref() == Some(*g))
            })
            .collect();
        let automatic = host.pick(&catalogue, &context, std::time::Instant::now());
        let outage = if !catalogue.pending && matches!(choice, Choice::Automatic) {
            host.outage(&context, automatic.pin.as_ref(), false).0
        } else {
            None
        };
        let selected = match &choice {
            Choice::Pinned { pin } => Some(pin),
            Choice::Automatic => outage.as_ref(),
            Choice::Rules => None,
        };
        let pause = selected
            .and_then(|pin| host.pause_reason(pin, std::time::Instant::now()))
            .map(|(failure, reason)| json!({ "failure": failure, "reason": reason }));
        Ok(json!({
            "supported": true, "choice": choice, "routes": catalogue.groups,
            "hosted": hosted, "inactive": inactive, "pending": catalogue.pending,
            "automatic": automatic, "outage": outage, "pause": pause
        }))
    }

    /// The window returns the login identities it actually showed, in
    /// order. A stale page cannot authorize a replacement login.
    pub fn reviewer_configure(&self, change: Change) -> Result<(), String> {
        let host = self.reviews.as_ref().ok_or("no reviewer host")?;
        let mut patch = json!({});
        if let Some(choice) = change.choice {
            let automatic = matches!(choice, Choice::Automatic);
            let pin = match choice {
                Choice::Pinned { pin } => Some(pin),
                _ => None,
            };
            patch = json!({"reviewer":pin,"reviewerAutomatic":automatic});
        }
        const STALE: &str = "The hosted accounts changed. Look again before saving.";
        let changing = change.hosted.is_some();
        if let Some(hosted) = change.hosted {
            let shown = change.hosted_before.as_ref().ok_or(STALE)?;
            if *shown != grants(&self.settings()?.load().settings) {
                return Err(STALE.into());
            }
            const INVALID: &str = "Refresh the reviewer accounts and choose each login once.";
            if hosted
                .iter()
                .enumerate()
                .any(|(index, g)| hosted[..index].contains(g))
            {
                return Err(INVALID.into());
            }
            // Removing or reordering permissions never needs a provider.
            let mut additions = hosted.iter().filter(|g| !shown.contains(g)).peekable();
            if additions.peek().is_some() {
                let catalogue = host.discover()?;
                if !additions.all(|g| {
                    catalogue
                        .groups
                        .iter()
                        .any(|group| group.grant.as_ref() == Some(g))
                }) {
                    return Err(INVALID.into());
                }
            }
            patch["reviewerHosted"] = json!(hosted);
        }
        let before = self.settings()?.load().settings;
        self.settings()?.update(&mut |now, _| {
            if changing && change.hosted_before.as_ref() != Some(&grants(now)) {
                return Err(STALE.into());
            }
            if before.accounts != now.accounts
                || before.reviewer_services != now.reviewer_services
                || before.reviewer_hosted != now.reviewer_hosted
            {
                return Err(STALE.into());
            }
            if let Some(pin) = patch.get("reviewer").filter(|p| !p.is_null()) {
                let pin = serde_json::from_value(pin.clone()).map_err(|_| "invalid reviewer")?;
                chosen(&now.reviewer_services, &pin).map_err(|why| why.reason)?;
            }
            let mut change = patch.clone();
            if let Some(list) = change
                .get_mut("reviewerHosted")
                .and_then(Value::as_array_mut)
            {
                list.extend(
                    now.reviewer_hosted
                        .iter()
                        .filter(|v| serde_json::from_value::<Grant>((*v).clone()).is_err())
                        .cloned(),
                );
            }
            Ok(change)
        })?;
        if patch
            .get("reviewerHosted")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        {
            host.withdrawn();
        }
        host.refresh();
        if patch.get("reviewer").is_some_and(|pin| !pin.is_null()) {
            host.chosen();
        }
        Ok(())
    }

    /// Every route on this machine with its models. The endpoints are asked
    /// for theirs, so this waits on the network.
    pub fn reviewer_routes(&self) -> Result<Vec<Route>, String> {
        let settings = self.settings()?.load().settings;
        let registry = self.registry.snapshot();
        Ok(self.review_transports(&registry, &settings)?.routes())
    }

    fn review_transports<'a>(
        &'a self,
        registry: &'a Registry,
        settings: &'a Settings,
    ) -> Result<Machine<'a>, String> {
        let home = self.home().ok_or("no home directory")?;
        let vars = &env::environment().vars;
        Ok(Machine {
            harnesses: Harnesses {
                managed: crate::reviewer::opencode::managed,
                home,
                registry,
                accounts: &settings.accounts,
                vars,
            },
            services: Services {
                list: &settings.reviewer_services,
                keys: &self.reviewer_keys,
                vars,
                home,
                projects: if settings.reviewer_services.is_empty() {
                    Vec::new()
                } else {
                    self.project_folders()
                },
                runs_here: crate::listeners::only_ollama,
            },
        })
    }

    /// The folders of the projects open here and of those with sessions
    /// Chord knows.
    fn project_folders(&self) -> Vec<PathBuf> {
        project_folders(&self.integrated.projects, self.session_store.as_deref())
    }

    pub fn review(&self, request: &Request) -> Result<Response, AskUser> {
        let settings = self.settings()?.load().settings;
        let pin = settings.reviewer.clone().ok_or("no reviewer selected")?;
        let registry = self.registry.snapshot();
        let routes = self.review_transports(&registry, &settings)?;
        review(&routes, &pin, request)
    }

    pub fn reviewer_get(&self) -> Result<Option<Pin>, String> {
        Ok(self.settings()?.load().settings.reviewer)
    }

    /// Chooses the reviewer. An endpoint or a bridge is chosen as its route
    /// told it, and is refused where it has changed since.
    pub fn reviewer_set(&self, pin: Option<Pin>) -> Result<Option<Pin>, String> {
        if let Some(pin) = &pin {
            chosen(&self.settings()?.load().settings.reviewer_services, pin)
                .map_err(|why| why.reason)?;
        }
        Ok(self.settings_set(&json!({ "reviewer": pin }))?.reviewer)
    }

    /// Keeps the endpoints' keys among the app's own keychain items. A core
    /// with no window keeps them apart, where it can reach them alone.
    pub fn keep_reviewer_keys_as_the_app(&self) {
        self.reviewer_keys.of_the_app();
    }

    fn reviewer_editor(&self) -> Result<Editor<'_>, String> {
        let keys: &Arc<Keys> = &self.reviewer_keys;
        Ok(Editor {
            store: self.settings()?,
            keys,
        })
    }

    /// The endpoints and bridges of this machine, as configured.
    pub fn reviewer_services(&self) -> Result<Vec<Listed>, String> {
        Ok(self.reviewer_editor()?.list())
    }

    /// Adds an endpoint or a bridge, and the endpoint's key.
    pub fn reviewer_service_add(&self, service: Value, key: KeyChange) -> Result<Listed, String> {
        self.reviewer_editor()?.add(service, key)
    }

    /// Replaces an endpoint or a bridge as a whole. An endpoint's key stays
    /// where `key` says so, and only while its address does.
    pub fn reviewer_service_change(
        &self,
        id: &str,
        service: Value,
        key: KeyChange,
    ) -> Result<Listed, String> {
        self.reviewer_editor()?.change(id, service, key)
    }

    pub fn reviewer_service_remove(&self, id: &str) -> Result<(), String> {
        self.reviewer_editor()?.remove(id)
    }

    #[cfg(test)]
    pub(crate) fn keep_reviewer_keys_in(
        &self,
        keychain: impl crate::account_store::keychain::Keychain + 'static,
    ) {
        self.reviewer_keys.keep_in(keychain);
    }
}
