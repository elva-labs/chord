//! The reviewer this machine's settings pin, and what it runs on.
//!
//! The settings, the accounts and the harnesses are read for each review,
//! so a change of any of them holds from the next one on. Which reviewer is
//! pinned is kept in memory as well, for the thread that reads an agent,
//! which must not wait on a file. Built-in harnesses, endpoints and bridges
//! are asked anew each time. An added harness is kept running between
//! reviews, in [`crate::reviewer_pool`].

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
    acp::reviewer::Kept,
    adapter::SharedRegistry,
    command_review::POLICY,
    review_worker::Reviewers,
    reviewer::{
        opencode, review,
        services::{self, Keys, Service, Services},
        AskUser, Harnesses, Pin, Request, Response, Route, Transport,
    },
    reviewer_pool::{Key, Pool},
    settings::{Settings, Store},
    short_lived::Cancel,
};

/// How often the agents kept are held against the settings and the clock.
const TIDY: Duration = Duration::from_secs(60);

type Vars = dyn Fn() -> &'static HashMap<String, String> + Send + Sync;

/// What the reviewers of a machine are made of.
pub(crate) struct Machine {
    pub home: PathBuf,
    pub registry: SharedRegistry,
    pub settings: Arc<Store>,
    /// The endpoints' keys.
    pub keys: Arc<Keys>,
    /// The folders no bridge is started from.
    pub projects: Box<dyn Fn() -> Vec<PathBuf> + Send + Sync>,
    pub vars: Box<Vars>,
    pub managed: fn(&HashMap<String, String>) -> bool,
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

    /// Whether a route's reviewer is kept running.
    fn keeps(&self, pin: &Pin) -> bool {
        self.registry
            .snapshot()
            .adapter_for(&pin.route)
            .is_some_and(|harness| harness.source().is_some())
    }

    fn key(&self, settings: &Settings, pin: &Pin) -> Result<Key, String> {
        self.reviewers(settings, |machine| {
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
        self.reviewers(&self.settings(), |machine| {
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
            Kept::start(
                launch.command,
                scratch,
                cwd,
                &pin.model,
                deadline,
                Some(cancel),
            )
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
    services: BTreeMap<String, Service>,
}

impl Chosen {
    fn of(settings: Settings) -> Self {
        Self {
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
            chosen: Mutex::new(Chosen::of(machine.settings())),
            changes: AtomicU64::new(0),
            reading: Mutex::default(),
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
        let now = Chosen::of(self.machine.settings());
        let mut chosen = open(&self.chosen);
        let changed = *chosen != now;
        if changed {
            self.changes.fetch_add(1, Ordering::SeqCst);
        }
        *chosen = now;
        changed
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
        settings.reviewer.as_ref() == Some(pin)
            && machine.key(&settings, pin).is_ok_and(|now| now == *key)
    })
}

impl Reviewers for Here {
    fn selected(&self) -> Option<Pin> {
        open(&self.chosen).pin.clone()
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

    fn prepare(&self, pin: &Pin, cancel: &Cancel) {
        // What keeps an agent from starting is said by the review it fails.
        if let Some(key) = Some(pin)
            .filter(|pin| self.machine.keeps(pin))
            .and_then(|pin| self.machine.key(&self.machine.settings(), pin).ok())
        {
            self.pool.prepare(pin, key, cancel);
            self.watch();
        }
    }

    fn standing(&self, pin: &Pin) -> Result<String, AskUser> {
        let settings = self.machine.settings();
        if settings.reviewer.as_ref() != Some(pin) {
            self.read();
            return Err("another reviewer was chosen".into());
        }
        if self.machine.keeps(pin) {
            let key = self.machine.key(&settings, pin)?;
            return Ok(format!("{key:02x?}"));
        }
        self.machine
            .reviewers(&settings, |machine| machine.standing(pin))
    }

    fn review(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        let settings = self.machine.settings();
        if settings.reviewer.as_ref() != Some(pin) {
            self.read();
            return Err("another reviewer was chosen".into());
        }
        self.machine.reviewers(&settings, |machine| {
            if self.machine.keeps(pin) && request.policy == POLICY {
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

/// The machine's reviewers, with an added harness's review given to the
/// agent kept.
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
