//! The reviewer this machine's settings pin, and what it runs on.
//!
//! The settings, the accounts and the harnesses are read for each review,
//! so a change of any of them holds from the next one on. A built-in
//! harness is started for the one review. An added one is kept running
//! between them, in [`crate::reviewer_pool`].

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    acp::reviewer::Kept,
    adapter::SharedRegistry,
    command_review::POLICY,
    review_worker::Reviewers,
    reviewer::{opencode, review, AskUser, Harnesses, Pin, Request, Response, Route, Transport},
    reviewer_pool::{Key, Pool},
    settings::{Accounts, Store},
    short_lived::Cancel,
};

/// How often the agents kept are held against the settings and the clock.
const TIDY: Duration = Duration::from_secs(60);

type Vars = dyn Fn() -> &'static HashMap<String, String> + Send + Sync;

struct Machine {
    home: PathBuf,
    registry: SharedRegistry,
    settings: Arc<Store>,
    vars: Box<Vars>,
    managed: fn(&HashMap<String, String>) -> bool,
}

impl Machine {
    /// Runs `with` on the harnesses and accounts as they are now.
    fn harnesses<T>(&self, accounts: &Accounts, with: impl FnOnce(&Harnesses) -> T) -> T {
        with(&Harnesses {
            registry: &self.registry.snapshot(),
            home: &self.home,
            vars: (self.vars)(),
            accounts,
            managed: self.managed,
        })
    }

    fn accounts(&self) -> Accounts {
        self.settings.load().settings.accounts
    }

    /// Whether a route's reviewer is kept running.
    fn keeps(&self, pin: &Pin) -> bool {
        self.registry
            .snapshot()
            .adapter_for(&pin.route)
            .is_some_and(|harness| harness.source().is_some())
    }

    fn key(&self, pin: &Pin) -> Result<Key, String> {
        self.harnesses(&self.accounts(), |routes| {
            let place = Path::new("scratch");
            let request = question(Instant::now() + Duration::from_secs(5), None);
            Ok(routes.isolated(pin, place, place, &request)?.key())
        })
    }

    fn start(
        &self,
        pin: &Pin,
        key: &Key,
        deadline: Instant,
        cancel: Cancel,
    ) -> Result<Kept, String> {
        self.harnesses(&self.accounts(), |routes| {
            let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
            let cwd = scratch.path().join("work");
            std::fs::create_dir(&cwd).map_err(|e| e.to_string())?;
            let request = question(deadline, Some(cancel.clone()));
            let isolated = routes.isolated(pin, scratch.path(), &cwd, &request)?;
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

pub(crate) struct Here {
    machine: Arc<Machine>,
    pool: Arc<Pool<Kept>>,
    tidying: Arc<AtomicBool>,
}

impl Here {
    pub(crate) fn new(
        home: &Path,
        registry: SharedRegistry,
        settings: Arc<Store>,
        vars: impl Fn() -> &'static HashMap<String, String> + Send + Sync + 'static,
        managed: fn(&HashMap<String, String>) -> bool,
    ) -> Arc<Self> {
        let machine = Arc::new(Machine {
            home: home.to_owned(),
            registry,
            settings,
            vars: Box::new(vars),
            managed,
        });
        let starting = Arc::clone(&machine);
        Arc::new(Self {
            machine,
            pool: Arc::new(Pool::new(
                move |pin, key, deadline, cancel| starting.start(pin, key, deadline, cancel),
                Instant::now,
            )),
            tidying: Arc::default(),
        })
    }

    /// Ends the agents that are no longer pinned, or whose configuration or
    /// login changed.
    pub(crate) fn tidy(&self) {
        tidy(&self.machine, &self.pool);
    }

    pub(crate) fn end_all(&self) {
        self.pool.end_all();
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
    let selected = machine.settings.load().settings.reviewer;
    pool.sweep(|pin, key| {
        selected.as_ref() == Some(pin) && machine.key(pin).is_ok_and(|now| now == *key)
    })
}

impl Reviewers for Here {
    fn selected(&self) -> Option<Pin> {
        self.machine.settings.load().settings.reviewer
    }

    fn prepare(&self, pin: &Pin) {
        // What keeps an agent from starting is said by the review it fails.
        if let Some(key) = Some(pin)
            .filter(|pin| self.machine.keeps(pin))
            .and_then(|pin| self.machine.key(pin).ok())
        {
            self.pool.prepare(pin, key);
            self.watch();
        }
    }

    fn review(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        self.machine.harnesses(&self.machine.accounts(), |routes| {
            let warm = Warm { here: self, routes };
            if self.machine.keeps(pin) && request.policy == POLICY {
                review(&warm, pin, request)
            } else {
                review(routes, pin, request)
            }
        })
    }
}

/// The harnesses, with an added one's review given to the agent kept.
struct Warm<'a> {
    here: &'a Here,
    routes: &'a Harnesses<'a>,
}

impl Transport for Warm<'_> {
    fn routes(&self) -> Vec<Route> {
        self.routes.routes()
    }

    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        let key = self.here.machine.key(pin)?;
        self.here.watch();
        Ok(self.here.pool.review(pin, key, request)?)
    }
}

#[cfg(all(test, unix))]
#[path = "reviewer_here_tests.rs"]
mod tests;
