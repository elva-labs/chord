//! Reviewers on this machine, their logins and their availability.
//!
//! The settings, the accounts and the harnesses are read for each review,
//! so a change of any of them holds from the next one on. Which reviewer is
//! chosen is kept in memory as well, for the thread that reads an agent,
//! which must not wait on a file. Claude Code waits for one review per process.
//! An added harness opens a new session per review in the same process.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, Weak,
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    acp::reviewer::Kept as Added,
    adapter::SharedRegistry,
    command_review::POLICY,
    review_worker::Reviewers,
    reviewer::{
        automatic::{Catalogue, Choice, Grant, RECOMMENDED},
        opencode, review,
        services::{self, Keys, Service, Services},
        AskUser, Harnesses, Pin, Request, Response, Route, Transport,
    },
    reviewer_pool::{Agent, Key, Pool},
    settings::{Settings, Store},
    short_lived::Cancel,
};

/// How often the agents kept are held against the settings and the clock.
const TIDY: Duration = Duration::from_secs(60);

enum Kept {
    Added(Box<Added>),
    Once(Box<dyn crate::judge::Waiting>),
}

impl Agent for Kept {
    fn review(&mut self, request: &Request) -> Result<Response, String> {
        match self {
            Self::Added(agent) => agent.review(request),
            Self::Once(agent) => agent.review(request),
        }
    }

    fn reusable(&self) -> bool {
        matches!(self, Self::Added(_))
    }

    fn renew(&mut self, deadline: Instant, cancel: Cancel) -> Result<(), String> {
        match self {
            Self::Added(agent) => agent.renew(deadline, cancel),
            Self::Once(_) => Err("this reviewer requires a new process".into()),
        }
    }
}

type Vars = dyn Fn() -> &'static HashMap<String, String> + Send + Sync;

/// What the reviewers of a machine are made of.
pub(crate) struct Machine {
    pub home: PathBuf,
    pub registry: SharedRegistry,
    pub settings: Arc<Store>,
    /// The endpoints' keys.
    pub keys: Arc<Keys>,
    pub limits: Arc<crate::limits::Limits>,
    /// The folders no bridge is started from.
    pub projects: Box<dyn Fn() -> Vec<PathBuf> + Send + Sync>,
    pub vars: Box<Vars>,
    pub managed: fn(&HashMap<String, String>) -> bool,
}

fn matches_window(m: &str, model: &str, entries: &[crate::models::ModelEntry]) -> bool {
    m.eq_ignore_ascii_case(model)
        || entries.iter().any(|entry| {
            entry.label.eq_ignore_ascii_case(m)
                && (entry.id.as_ref() == model
                    || model
                        .split('-')
                        .any(|part| part.eq_ignore_ascii_case(&entry.id)))
        })
}

impl Machine {
    fn settings(&self) -> Settings {
        self.settings.load().settings
    }

    /// Runs `with` on every reviewer of the machine as it is now.
    fn reviewers<T>(&self, settings: &Settings, with: impl FnOnce(&services::Machine) -> T) -> T {
        let vars = (self.vars)();
        with(&services::Machine {
            harnesses: Harnesses {
                registry: &self.registry.snapshot(),
                home: &self.home,
                vars,
                accounts: &settings.accounts,
                managed: self.managed,
            },
            services: Services {
                list: &settings.reviewer_services,
                keys: &self.keys,
                vars,
                home: &self.home,
                projects: if settings.reviewer_services.is_empty() {
                    Vec::new()
                } else {
                    (self.projects)()
                },
                runs_here: crate::listeners::only_ollama,
            },
        })
    }

    fn identity(&self, settings: &Settings, pin: &Pin) -> Option<String> {
        if self.added(pin) {
            return self.reviewers(settings, |m| {
                let mut group = pin.clone();
                group.model.clear();
                let place = Path::new("scratch");
                m.harnesses
                    .isolated(
                        &group,
                        place,
                        place,
                        &question(Instant::now() + Duration::from_secs(5), None),
                    )
                    .ok()
                    .and_then(|prepared| prepared.identity())
            });
        }
        self.reviewers(settings, |m| {
            if Services::has(&pin.route) {
                m.standing(pin).ok()
            } else {
                m.harnesses.identity(pin)
            }
        })
    }

    fn limited(
        &self,
        settings: &Settings,
        route: &str,
        account: Option<&str>,
        models: &[String],
    ) -> Vec<String> {
        use crate::integrated::{now_seconds, Event, LimitSeverity};
        let registry = self.registry.snapshot();
        let Some(h) = registry.adapter_for(route).filter(|h| h.limits().is_some()) else {
            return vec![];
        };
        let directory =
            account.and_then(|name| settings.accounts.list.get(name)?.directories.of(route));
        let dir = crate::account::harness_dir(h.describe(), &self.home, directory, (self.vars)());
        let Some(Event::Limits { windows, .. }) = self.limits.held(route, &dir) else {
            return vec![];
        };
        let now = now_seconds();
        models
            .iter()
            .filter(|model| {
                windows.iter().any(|w| {
                    (w.percent >= 100. || w.severity == Some(LimitSeverity::Reached))
                        && w.resets_at.is_none_or(|at| at > now)
                        && w.model
                            .as_ref()
                            .is_none_or(|m| matches_window(m, model, &h.describe().models))
                })
            })
            .cloned()
            .collect()
    }

    fn added(&self, pin: &Pin) -> bool {
        self.registry
            .snapshot()
            .adapter_for(&pin.route)
            .is_some_and(|h| h.source().is_some())
    }

    fn prepares_judge(&self, pin: &Pin) -> bool {
        self.registry
            .snapshot()
            .adapter_for(&pin.route)
            .and_then(|h| h.judge())
            .and_then(|runner| runner.preparation())
            .is_some()
    }

    fn key(&self, settings: &Settings, pin: &Pin) -> Result<Key, String> {
        self.reviewers(settings, |machine| {
            if self.prepares_judge(pin) {
                use sha2::{Digest, Sha256};
                let standing = machine.harnesses.standing(pin).map_err(|why| why.reason)?;
                return Ok(Sha256::digest(standing).into());
            }
            let place = Path::new("scratch");
            let request = question(Instant::now() + Duration::from_secs(5), None);
            let isolated = machine.harnesses.isolated(pin, place, place, &request)?;
            Ok(isolated.key())
        })
    }

    fn start(
        &self,
        pin: &Pin,
        key: &Key,
        deadline: Instant,
        cancel: Cancel,
    ) -> Result<Kept, String> {
        let settings = self.settings();
        if self.prepares_judge(pin) {
            if self.key(&settings, pin)? != *key || cancel.load(Ordering::SeqCst) {
                return Err("the reviewer changed as it started".into());
            }
            return self.reviewers(&settings, |machine| {
                machine
                    .harnesses
                    .prepare_judge(pin, deadline, cancel)
                    .map(Kept::Once)
            });
        }
        self.reviewers(&settings, |machine| {
            let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
            let cwd = scratch.path().join("work");
            std::fs::create_dir(&cwd).map_err(|e| e.to_string())?;
            let request = question(deadline, Some(cancel.clone()));
            let isolated = machine
                .harnesses
                .isolated(pin, scratch.path(), &cwd, &request)?;
            if isolated.key() != *key {
                return Err("the reviewer's configuration changed as it started".into());
            }
            let launch: opencode::Launch = isolated.verified()?;
            Added::start(
                launch.command,
                scratch,
                cwd,
                &pin.model,
                deadline,
                Some(cancel),
            )
            .map(|agent| Kept::Added(Box::new(agent)))
        })
    }
}

/// What an agent is started for: the policy is in its configuration, the
/// command comes later.
fn question(deadline: Instant, cancel: Option<Cancel>) -> Request<'static> {
    Request {
        policy: POLICY,
        input: &Value::Null,
        schema: &Value::Null,
        deadline,
        cancel,
    }
}

/// What of the settings says who reviews.
#[derive(Clone, PartialEq)]
struct Chosen {
    pin: Option<Pin>,
    automatic: bool,
    hosted: Vec<Value>,
    accounts: crate::settings::Accounts,
    services: BTreeMap<String, Service>,
    routes: Vec<(String, Option<String>)>,
}

impl Chosen {
    fn of(settings: Settings, machine: &Machine) -> Self {
        Self {
            routes: machine.registry.snapshot().signature(),
            automatic: matches!(Choice::of(&settings), Choice::Automatic),
            hosted: settings.reviewer_hosted,
            accounts: settings.accounts,
            pin: settings.reviewer,
            services: settings.reviewer_services,
        }
    }
}

pub(crate) struct Here {
    machine: Arc<Machine>,
    pool: Arc<Pool<Kept>>,
    tidying: Arc<AtomicBool>,
    chosen: Mutex<Chosen>,
    catalogue: Mutex<Arc<Catalogue>>,
    /// Completion time, full settings scan, and selection generation.
    discovering: Mutex<Option<(Instant, bool, u64)>>,
    /// How often `chosen` became another. The settings count what they
    /// announce themselves; a file changed under them is seen here.
    changes: AtomicU64,
    /// Held while the settings are read into `chosen`, so that what is read
    /// last is what is kept.
    reading: Mutex<()>,
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Here {
    pub(crate) fn new(machine: Machine) -> Arc<Self> {
        let machine = Arc::new(machine);
        let starting = Arc::clone(&machine);
        Arc::new(Self {
            chosen: Mutex::new(Chosen::of(machine.settings(), &machine)),
            changes: AtomicU64::new(0),
            reading: Mutex::default(),
            catalogue: Mutex::new(Arc::new(Catalogue {
                pending: true,
                ..Default::default()
            })),
            discovering: Mutex::default(),
            machine,
            pool: Arc::new(Pool::new(
                move |pin, key, deadline, cancel| starting.start(pin, key, deadline, cancel),
                Instant::now,
            )),
            tidying: Arc::default(),
        })
    }

    /// Reads the settings into memory, and says whether who reviews changed.
    fn read(&self) -> bool {
        let _reading = open(&self.reading);
        let now = Chosen::of(self.machine.settings(), &self.machine);
        let mut chosen = open(&self.chosen);
        let changed = *chosen != now;
        if changed {
            self.changes.fetch_add(1, Ordering::SeqCst);
            *open(&self.catalogue) = Arc::new(Catalogue {
                pending: true,
                ..Default::default()
            });
        }
        *chosen = now;
        changed
    }

    /// Recheck the login and permission on the worker, even when a
    /// settings notification or a discovery result is still in flight.
    fn authorized(&self, settings: &Settings, pin: &Pin, deadline: Option<Instant>) -> bool {
        if let Some(chosen) = &settings.reviewer {
            return chosen == pin;
        }
        if !settings.reviewer_automatic {
            return false;
        }
        // A settings announcement advances choice before its listener
        // refreshes the catalogue. Refuse even a still-enabled account
        // if the ranking was made under a different grant order.
        let current = Chosen::of(settings.clone(), &self.machine);
        let catalogue = {
            let chosen = open(&self.chosen);
            if *chosen != current {
                return false;
            }
            open(&self.catalogue).clone()
        };
        let Some(c) = catalogue.eligible(pin) else {
            return false;
        };
        if self.machine.identity(settings, pin).as_ref() != Some(&c.identity) {
            return false;
        }
        if c.local {
            return deadline.is_none_or(|at| {
                self.machine.reviewers(settings, |m| {
                    m.services.still_local(pin, at, c.score.digest)
                })
            });
        }
        settings.reviewer_hosted.contains(&serde_json::json!(Grant {
            route: pin.route.clone(),
            account: pin.account.clone(),
            identity: c.identity.clone()
        }))
    }

    /// Tidies now and then for as long as an agent is kept.
    fn watch(&self) {
        if self.tidying.swap(true, Ordering::SeqCst) {
            return;
        }
        let (machine, pool, tidying): (Weak<Machine>, Weak<Pool<Kept>>, _) = (
            Arc::downgrade(&self.machine),
            Arc::downgrade(&self.pool),
            Arc::clone(&self.tidying),
        );
        let spawned = std::thread::Builder::new()
            .name("reviewer-tidy".into())
            .spawn(move || loop {
                std::thread::sleep(TIDY);
                let (Some(machine), Some(pool)) = (machine.upgrade(), pool.upgrade()) else {
                    return;
                };
                if !tidy(&machine, &pool) {
                    tidying.store(false, Ordering::SeqCst);
                    // One started since the look is watched from here on.
                    if !pool.holds_any() || tidying.swap(true, Ordering::SeqCst) {
                        return;
                    }
                }
            });
        if spawned.is_err() {
            self.tidying.store(false, Ordering::SeqCst);
        }
    }
}

fn tidy(machine: &Machine, pool: &Pool<Kept>) -> bool {
    if !pool.holds_any() {
        return false;
    }
    let settings = machine.settings();
    pool.sweep(|pin, key| {
        (settings.reviewer.as_ref() == Some(pin) || settings.reviewer_automatic)
            && machine.key(&settings, pin).is_ok_and(|now| now == *key)
    })
}

impl Reviewers for Here {
    fn selected(&self) -> Option<Pin> {
        open(&self.chosen).pin.clone()
    }

    fn automatic(&self) -> Option<Arc<Catalogue>> {
        open(&self.chosen)
            .automatic
            .then(|| open(&self.catalogue).clone())
    }

    fn discover(&self, prompt: bool, cancel: &Cancel) -> Result<Arc<Catalogue>, String> {
        use crate::reviewer::automatic::wanted;
        let requested = Instant::now();
        // One scan owns the guard until publication. A waiter shares
        // its result only while it covers the requested settings.
        let mut scan = open(&self.discovering);
        let check = || {
            if cancel.load(Ordering::SeqCst) {
                Err("Discovery cancelled.")
            } else {
                Ok(())
            }
        };
        check()?;
        self.read();
        let generation = self.choice();
        if scan.is_some_and(|(at, full, version)| {
            generation == version
                && (full || prompt)
                && (at >= requested || prompt && at.elapsed() < Duration::from_secs(10))
        }) {
            return Ok(open(&self.catalogue).clone());
        }
        let settings = self.machine.settings();
        let mut expected = Chosen::of(settings.clone(), &self.machine);
        let routes = self.machine.reviewers(&settings, |m| {
            let mut routes = m.harnesses.scan(cancel, |route, account| {
                !prompt
                    || wanted(route)
                        && settings
                            .reviewer_hosted
                            .iter()
                            .any(|g| g["route"] == route && g["account"].as_str() == account)
            });
            if !prompt || wanted("ollama") {
                routes.extend(m.services.scan(cancel, prompt));
            }
            routes
        });
        check()?;
        let mut catalogue = Catalogue::default();
        for route in routes {
            check()?;
            let pin = Pin {
                route: route.route.clone(),
                account: route.account.clone(),
                model: String::new(),
                binding: route.binding.clone(),
            };
            let identity = self.machine.identity(&settings, &pin);
            let limited = self.machine.limited(
                &settings,
                &route.route,
                route.account.as_deref(),
                &route.models,
            );
            catalogue.add(
                route,
                identity,
                &settings.reviewer_hosted,
                limited,
                RECOMMENDED,
            );
        }
        let grants: Vec<_> = settings
            .reviewer_hosted
            .iter()
            .filter(|v| {
                let Ok(g) = serde_json::from_value::<Grant>((*v).clone()) else {
                    return true;
                };
                !catalogue
                    .groups
                    .iter()
                    .filter_map(|group| group.grant.as_ref())
                    .any(|other| {
                        other.route == g.route
                            && other.account == g.account
                            && other.identity != g.identity
                    })
            })
            .collect();
        check()?;
        if grants.len() != settings.reviewer_hosted.len() {
            self.machine.settings.update(&mut |now, _| {
                if now.reviewer_hosted != settings.reviewer_hosted {
                    return Err("Reviewer accounts changed.".into());
                }
                Ok(serde_json::json!({"reviewerHosted":grants}))
            })?;
        }
        let _reading = open(&self.reading);
        let now = Chosen::of(self.machine.settings(), &self.machine);
        expected.hosted = grants.into_iter().cloned().collect();
        if now != expected
            || (generation != self.choice() && expected.hosted == settings.reviewer_hosted)
        {
            return Err("Reviewer settings changed during discovery.".into());
        }
        let catalogue = Arc::new(catalogue);
        let mut chosen = open(&self.chosen);
        check()?;
        let mut previous = open(&self.catalogue);
        if *chosen != now || (now.automatic && catalogue.withdraws_from(&previous)) {
            self.changes.fetch_add(1, Ordering::SeqCst);
        }
        *chosen = now;
        *previous = catalogue.clone();
        *scan = Some((Instant::now(), !prompt, self.choice()));
        Ok(catalogue)
    }

    fn signed_in(&self, route: &str) {
        self.pool.sweep(|pin, _| pin.route != route);
        {
            let _reading = open(&self.reading);
            self.changes.fetch_add(1, Ordering::SeqCst);
            *open(&self.catalogue) = Arc::new(Catalogue {
                pending: true,
                ..Default::default()
            });
        }
        let settings = self.machine.settings();
        let mut grants = settings.reviewer_hosted.clone();
        grants.retain(|v| {
            let Ok(g) = serde_json::from_value::<Grant>(v.clone()) else {
                return true;
            };
            if g.route != route {
                return true;
            }
            let group = Pin {
                route: g.route,
                account: g.account,
                model: String::new(),
                binding: None,
            };
            self.machine
                .identity(&settings, &group)
                .is_none_or(|id| id == g.identity)
        });
        if grants != settings.reviewer_hosted {
            // Discovery and the worker also check the identity if a
            // concurrent settings edit prevents this write.
            let _ = self.machine.settings.update(&mut |now, _| {
                if now.reviewer_hosted != settings.reviewer_hosted {
                    return Ok(serde_json::json!({}));
                }
                Ok(serde_json::json!({"reviewerHosted":grants}))
            });
        }
    }

    fn choice(&self) -> u64 {
        self.changes.load(Ordering::SeqCst) + self.machine.settings.reviewer_choices()
    }

    fn refresh(&self) -> bool {
        let changed = self.read();
        // An agent no longer pinned, or pinned under another login, goes.
        tidy(&self.machine, &self.pool);
        changed
    }

    fn load(&self, pin: &Pin, cancel: &Cancel) -> bool {
        let settings = self.machine.settings();
        self.authorized(
            &settings,
            pin,
            Some(Instant::now() + crate::reviewer_pool::START),
        ) && self
            .machine
            .reviewers(&settings, |m| m.services.load(pin, cancel))
    }

    fn prepare(&self, pin: &Pin, cancel: &Cancel) {
        // What keeps an agent from starting is said by the review it fails.
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        if let Some(key) = Some(pin)
            .filter(|pin| self.machine.added(pin) || self.machine.prepares_judge(pin))
            .and_then(|pin| self.machine.key(&self.machine.settings(), pin).ok())
        {
            self.pool.prepare(pin, key, cancel);
            self.watch();
        }
    }

    fn standing(&self, pin: &Pin) -> Result<String, AskUser> {
        let settings = self.machine.settings();
        if matches!(Choice::of(&settings), Choice::Automatic)
            && !self
                .machine
                .limited(
                    &settings,
                    &pin.route,
                    pin.account.as_deref(),
                    std::slice::from_ref(&pin.model),
                )
                .is_empty()
        {
            return Err(AskUser::new(
                crate::reviewer::Failure::Limited,
                "the reviewer account has reached its limit",
            ));
        }
        if !self.authorized(&settings, pin, None) {
            self.read();
            return Err("another reviewer was chosen".into());
        }
        if self.machine.added(pin) {
            let key = self.machine.key(&settings, pin)?;
            return Ok(format!("{key:02x?}"));
        }
        self.machine
            .reviewers(&settings, |machine| machine.standing(pin))
    }

    fn review(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        let settings = self.machine.settings();
        if !self.authorized(&settings, pin, Some(request.deadline)) {
            self.read();
            return Err("another reviewer was chosen".into());
        }
        self.machine.reviewers(&settings, |machine| {
            if request.policy == POLICY
                && (self.machine.added(pin)
                    || self.machine.prepares_judge(pin)
                        && request.schema == &crate::command_review::schema())
            {
                let warm = Warm {
                    here: self,
                    settings: &settings,
                    machine,
                };
                review(&warm, pin, request)
            } else {
                review(machine, pin, request)
            }
        })
    }

    fn end_all(&self) {
        self.pool.end_all();
    }

    fn open(&self) {
        self.pool.open();
    }
}

/// Sends a screened review to the process prepared for this exact configuration.
struct Warm<'a> {
    here: &'a Here,
    settings: &'a Settings,
    machine: &'a services::Machine<'a>,
}

impl Transport for Warm<'_> {
    fn routes(&self) -> Vec<Route> {
        self.machine.routes()
    }

    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        let key = self.here.machine.key(self.settings, pin)?;
        self.here.watch();
        Ok(self.here.pool.review(pin, key, request)?)
    }
}

#[cfg(all(test, unix))]
#[path = "reviewer_here_tests.rs"]
mod tests;
