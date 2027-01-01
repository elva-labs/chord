//! Reviews of commands, away from the thread that reads an agent.
//!
//! A [`Host`] is shared by the sessions of one core. It runs each review on
//! a thread of its own, at most [`PER_ACCOUNT`] at once for one route and
//! account, and turns away what does not fit rather than queue it. Whatever
//! reads a file or waits on a process is done there, so the thread that
//! reads an agent never does. A reviewer that failed is left alone for a
//! while, for every session at once. A
//! [`Desk`] is one session's: the user's latest words, the verdicts of the
//! running turn and the way answers come back. An answer carries the ticket
//! of the review it belongs to, so one whose request is settled, withdrawn
//! or judged afresh finds nobody waiting and is dropped.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Condvar, Mutex, MutexGuard, Weak,
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    command_review::{self, Answer, Cache, Question, Tokens},
    reviewer::automatic::{has_recommendations, Catalogue, Context, Outages, Pick},
    reviewer::{AskUser, Failure, Pin, Request, Response},
    short_lived::Cancel,
};

/// How long a request waits for its reviewer, all of it included.
pub(crate) const LIMIT: Duration = Duration::from_secs(3);
/// The least a reviewer is given for its silence to count as a failure.
const FAIR: Duration = Duration::from_secs(2);
/// How long a review runs before its tool's row says so.
pub(crate) const SHOW_AFTER: Duration = Duration::from_millis(400);
/// The most reviews at once for one route and account.
const PER_ACCOUNT: usize = 2;
/// The most reviews in one turn. Commands after it follow the rules alone.
const PER_TURN: u32 = 20;
/// How long a reviewer that failed is left alone. It doubles with each
/// failure after that, up to [`PAUSE_MOST`].
const PAUSE: Duration = Duration::from_secs(30);
const PAUSE_MOST: Duration = Duration::from_secs(600);
/// How long the end waits for what still runs.
const END: Duration = Duration::from_secs(2);

/// Who can answer a review, and how. The worker looks into neither.
pub(crate) trait Reviewers: Send + Sync {
    /// The reviewer that answers for this machine, none where the rules
    /// decide alone. It is known without waiting on anything.
    fn selected(&self) -> Option<Pin>;
    fn automatic(&self) -> Option<Arc<Catalogue>> {
        None
    }
    fn discover(&self, _prompt: bool, _cancel: &Cancel) -> Result<Arc<Catalogue>, String> {
        Err("Reviewer discovery is unavailable.".into())
    }
    fn signed_in(&self, _route: &str) {}
    /// A number that grows each time another is selected, or the same with
    /// other settings. It is known without waiting on anything.
    fn choice(&self) -> u64 {
        0
    }
    /// Reads who is selected anew, and says whether that changed.
    fn refresh(&self) -> bool {
        false
    }
    /// Gets ready for a review soon to come, unless `cancel` is set. It may
    /// take its time.
    fn prepare(&self, _pin: &Pin, _cancel: &Cancel) {}
    /// None for a route without a local lease. A failed load is retried
    /// independently of reviews and their failure accounting.
    fn load(&self, _pin: &Pin, _cancel: &Cancel) -> Option<bool> {
        None
    }
    /// What a review for `pin` would run as now: its service or its harness,
    /// login and settings. A verdict holds only while this stays the same.
    fn standing(&self, pin: &Pin) -> Result<String, AskUser>;
    fn review(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser>;
    /// Ends whatever is kept running for the next review. Nothing is kept
    /// from here on, until [`Self::open`].
    fn end_all(&self) {}
    fn open(&self) {}
}

type Account = (String, Option<String>);

pub struct Host {
    reviewers: Arc<dyn Reviewers>,
    running: Arc<Mutex<HashMap<Account, usize>>>,
    /// The accounts whose reviewer failed, until it answers again or the
    /// user chooses one.
    failed: Arc<Mutex<HashMap<Pin, Failed>>>,
    outages: Mutex<Outages>,
    discovery: Mutex<Cancel>,
    work: Arc<Work>,
}

/// A reviewer left alone after it failed.
struct Failed {
    why: AskUser,
    /// Discovery can lose the model during the pause.
    local: bool,
    /// What it ran as, where that was known.
    standing: Option<String>,
    /// When it is tried again. None where only the user can mend it: then
    /// it is once it runs as something else.
    until: Option<Instant>,
    /// Whether the time before `until` is one try's, not a pause.
    trying: bool,
    times: u32,
    /// Whether what it runs as is being looked up.
    looking: bool,
}

/// The host's threads, so that the end can stop them and wait for them.
#[derive(Default)]
struct Work {
    state: Mutex<Threads>,
    ended: Condvar,
}

/// Owned by one Auto turn. The desk records its end and drops it on
/// leaving Auto, closing the session or starting another turn.
type Turn = Mutex<Option<Instant>>;
const GRACE: Duration = Duration::from_secs(600);
const RENEW: Duration = Duration::from_secs(90);
const RETRY: Duration = Duration::from_secs(15);

struct Load {
    choice: u64,
    turns: Vec<Weak<Turn>>,
    next: Instant,
}

impl Load {
    fn needed(&mut self, now: Instant, choice: u64) -> bool {
        self.turns.retain(|turn| {
            turn.upgrade().is_some_and(|end| {
                open(&end).is_none_or(|at| now.saturating_duration_since(at) < GRACE)
            })
        });
        choice == self.choice && !self.turns.is_empty()
    }

    fn renewed(&mut self, now: Instant, ok: bool) {
        self.next = now + if ok { RENEW } else { RETRY };
    }
}

#[derive(Default)]
struct Threads {
    loads: HashMap<Pin, Load>,
    closed: bool,
    ids: u64,
    /// What ends each thread that runs, with the choice it reviews under.
    running: HashMap<u64, (Cancel, Option<u64>)>,
}

struct Working(Arc<Work>, u64);

impl Drop for Working {
    fn drop(&mut self) {
        open(&self.0.state).running.remove(&self.1);
        self.0.ended.notify_all();
    }
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One of an account's places, given back when it is dropped.
struct Place(Arc<Mutex<HashMap<Account, usize>>>, Account);

impl Drop for Place {
    fn drop(&mut self) {
        let mut running = open(&self.0);
        if let Some(count) = running.get_mut(&self.1) {
            *count -= 1;
            if *count == 0 {
                running.remove(&self.1);
            }
        }
    }
}

/// Held by the one review a session has running. A review cancelled a
/// moment ago still holds it until its process is gone.
#[derive(Default)]
struct Seat {
    taken: Mutex<bool>,
    free: Condvar,
}

struct Seated(Arc<Seat>);

impl Drop for Seated {
    fn drop(&mut self) {
        *open(&self.0.taken) = false;
        self.0.free.notify_one();
    }
}

impl Seat {
    fn take(self: &Arc<Self>, deadline: Instant) -> Option<Seated> {
        let left = deadline.saturating_duration_since(Instant::now());
        let (mut taken, _) = self
            .free
            .wait_timeout_while(open(&self.taken), left, |taken| *taken)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *taken {
            return None;
        }
        *taken = true;
        drop(taken);
        Some(Seated(Arc::clone(self)))
    }
}

/// What a reviewer answered, with the tokens it said that took.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Answered {
    pub answer: Answer,
    pub usage: Option<Tokens>,
    /// What the reviewer ran as.
    pub standing: String,
    /// Whether it is the turn's earlier verdict, still that of the reviewer.
    pub kept: bool,
}

/// Why a review came to nothing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Trouble {
    /// The reviewer is not what it was as the review began.
    Moved,
    Failed {
        why: AskUser,
        standing: Option<String>,
    },
}

impl From<AskUser> for Trouble {
    fn from(why: AskUser) -> Self {
        Self::Failed {
            why,
            standing: None,
        }
    }
}

impl Host {
    pub(crate) fn new(reviewers: Arc<dyn Reviewers>) -> Arc<Self> {
        Arc::new(Self {
            reviewers,
            running: Arc::default(),
            failed: Arc::default(),
            outages: Mutex::default(),
            discovery: Mutex::default(),
            work: Arc::default(),
        })
    }

    /// Runs `job` on a thread that the end waits for, unless it has come.
    fn spawn(&self, name: &str, cancel: Cancel, job: impl FnOnce() + Send + 'static) -> bool {
        self.spawn_under(name, (cancel, None), job)
    }

    /// [`Self::spawn`] for a review, which ends once `under` is not the
    /// choice any more.
    fn spawn_under(
        &self,
        name: &str,
        under: (Cancel, Option<u64>),
        job: impl FnOnce() + Send + 'static,
    ) -> bool {
        // Counted before the thread is there, so the end cannot miss it.
        let working = {
            let mut threads = open(&self.work.state);
            if threads.closed {
                return false;
            }
            threads.ids += 1;
            let id = threads.ids;
            threads.running.insert(id, under);
            Working(Arc::clone(&self.work), id)
        };
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _working = working;
                job();
            })
            .is_ok()
    }

    /// Ends every review and whatever is kept for the next, and waits a
    /// moment for them to be gone. Nothing is started until a session opens.
    pub(crate) fn end_all(&self) {
        {
            let mut threads = open(&self.work.state);
            threads.closed = true;
            threads.loads.clear();
            self.work.ended.notify_all();
            // Stop the page scans already running. A remote core may
            // still serve Settings after stopping its last session.
            std::mem::take(&mut *open(&self.discovery)).store(true, Ordering::SeqCst);
            for (cancel, _) in threads.running.values() {
                cancel.store(true, Ordering::SeqCst);
            }
        }
        self.reviewers.end_all();
        let _ = self
            .work
            .ended
            .wait_timeout_while(open(&self.work.state), END, |threads| {
                threads.running.values().any(|(_, under)| under.is_some())
            });
        // A session opened meanwhile keeps its reviewer.
        if !open(&self.work.state).closed {
            self.reviewers.open();
        }
    }

    fn open(&self) {
        let mut threads = open(&self.work.state);
        threads.closed = false;
        drop(threads);
        self.reviewers.open();
    }

    /// Ends the reviews begun under a choice that holds no more. It reads
    /// no file, so whoever hears of new settings may call it.
    pub(crate) fn moved(&self) {
        let now = self.reviewers.choice();
        let threads = open(&self.work.state);
        self.work.ended.notify_all();
        for (cancel, under) in threads.running.values() {
            if under.is_some_and(|under| under != now) {
                cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Reads who reviews now. A change is the user's doing, so a reviewer
    /// that failed is tried again.
    pub(crate) fn refresh(&self) {
        if self.reviewers.refresh() {
            self.moved();
            *open(&self.outages) = Outages::default();
            if self.reviewers.automatic().is_none() {
                self.chosen();
            }
        }
        if self.reviewers.automatic().is_none() {
            *open(&self.outages) = Outages::default();
        }
    }

    /// A deliberate withdrawal is silent even when discovery has already
    /// read the settings before the listener.
    pub(crate) fn withdrawn(&self) {
        *open(&self.outages) = Outages::default();
    }

    /// The user chose a reviewer, the same one it may be.
    pub(crate) fn chosen(&self) {
        open(&self.failed).clear();
    }

    pub(crate) fn signed_in(self: &Arc<Self>, route: &str) {
        self.reviewers.signed_in(route);
        self.refresh_soon();
    }

    /// [`Self::refresh`], without the caller waiting.
    pub(crate) fn refresh_soon(self: &Arc<Self>) {
        let host = Arc::clone(self);
        self.spawn("reviewer-settings", Cancel::default(), move || {
            host.refresh();
            if has_recommendations() && host.reviewers.automatic().is_some() {
                host.prepare(Context::default(), None);
            }
        });
    }

    pub(crate) fn cached_catalogue(&self) -> Arc<Catalogue> {
        self.reviewers.automatic().unwrap_or_default()
    }

    pub(crate) fn discover(&self) -> Result<Arc<Catalogue>, String> {
        let cancel = open(&self.discovery).clone();
        self.scan(false, &cancel)
    }

    fn scan(&self, prompt: bool, cancel: &Cancel) -> Result<Arc<Catalogue>, String> {
        let before = self.reviewers.choice();
        let catalogue = self.reviewers.discover(prompt, cancel)?;
        if self.reviewers.choice() != before {
            self.moved();
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("Discovery cancelled.".into());
        }
        let check: Vec<_> = open(&self.failed)
            .iter()
            .filter(|(_, f)| f.until.is_none())
            .map(|(pin, f)| (pin.clone(), f.standing.clone()))
            .collect();
        for (pin, old) in check {
            if self.reviewers.standing(&pin).ok() != old {
                let mut failed = open(&self.failed);
                if failed
                    .get(&pin)
                    .is_some_and(|f| f.until.is_none() && f.standing == old)
                {
                    failed.remove(&pin);
                }
            }
        }
        Ok(catalogue)
    }

    pub(crate) fn pick(&self, catalogue: &Catalogue, context: &Context, now: Instant) -> Pick {
        self.pick_for(catalogue, context, now, None)
    }

    /// The one trial reserved by paused() belongs to this request.
    /// Other commands still see that reviewer as busy.
    fn pick_for(
        &self,
        catalogue: &Catalogue,
        context: &Context,
        now: Instant,
        reserved: Option<&Pin>,
    ) -> Pick {
        let previous = open(&self.outages).last(context).cloned();
        let failures = open(&self.failed);
        let active = |pin: &Pin, f: &Failed| {
            !(f.trying && reserved == Some(pin)) && f.until.is_none_or(|until| now < until)
        };
        // A rate-limited endpoint may also stop listing its models.
        let stopped = previous.as_ref().and_then(|pin| {
            failures
                .get(pin)
                .filter(|f| active(pin, f) && f.why.failure.stops_hosted())
                .filter(|f| !f.local)
                .map(|f| f.why.failure)
        });
        catalogue.pick(context, |pin| {
            if stopped.is_some()
                && !catalogue
                    .candidates
                    .iter()
                    .any(|c| c.local && c.pin == *pin)
            {
                return stopped;
            }
            if failures.iter().any(|(p, f)| {
                p.route == pin.route
                    && p.account == pin.account
                    && f.why.failure == Failure::Limited
                    && active(p, f)
            }) {
                return Some(Failure::Limited);
            }
            failures
                .get(pin)
                .filter(|f| active(pin, f))
                .map(|f| f.why.failure)
        })
    }

    pub(crate) fn outage(
        &self,
        context: &Context,
        pin: Option<&Pin>,
        announce: bool,
    ) -> (Option<Pin>, bool) {
        // An expired pause admits a single trial. Only its answer
        // establishes recovery and rearms the notice.
        if pin.is_some_and(|p| open(&self.failed).contains_key(p)) {
            return (open(&self.outages).last(context).cloned(), false);
        }
        open(&self.outages).observe(context, pin, announce)
    }

    /// One worker per pin. A new turn wakes a waiting worker immediately.
    /// A turn arriving during a load requests a refresh once it finishes.
    fn load(&self, pin: Pin, turn: Weak<Turn>, cancel: &Cancel) {
        let mut threads = open(&self.work.state);
        if cancel.load(Ordering::SeqCst) || threads.closed {
            return;
        }
        let now = Instant::now();
        let choice = self.reviewers.choice();
        if let Some(load) = threads.loads.get_mut(&pin) {
            if load.choice != choice {
                load.turns.clear();
                load.choice = choice;
            }
            if !load.turns.iter().any(|old| old.ptr_eq(&turn)) {
                load.turns.push(turn);
                load.next = now;
                self.work.ended.notify_all();
            }
            return;
        }
        threads.loads.insert(
            pin.clone(),
            Load {
                choice,
                turns: vec![turn],
                next: now,
            },
        );
        loop {
            let now = Instant::now();
            let load = threads.loads.get_mut(&pin).expect("registered load");
            if !load.needed(now, self.reviewers.choice()) {
                break;
            }
            let wait = load.next.saturating_duration_since(now);
            if wait.is_zero() {
                let joined = load.turns.len();
                drop(threads);
                let result = self.reviewers.load(&pin, cancel);
                threads = open(&self.work.state);
                if cancel.load(Ordering::SeqCst) {
                    return;
                }
                let Some(ok) = result else { break };
                let load = threads.loads.get_mut(&pin).unwrap();
                if load.turns.len() == joined {
                    load.renewed(Instant::now(), ok);
                }
            } else {
                threads = self
                    .work
                    .ended
                    .wait_timeout(threads, wait)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                if cancel.load(Ordering::SeqCst) {
                    return;
                }
            }
        }
        threads.loads.remove(&pin);
    }

    /// Gets the selected reviewer ready, without the caller waiting.
    fn prepare(self: &Arc<Self>, context: Context, turn: Option<Weak<Turn>>) {
        let (host, cancel) = (Arc::clone(self), Cancel::default());
        self.spawn("review-prepare", cancel.clone(), move || {
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            host.refresh();
            let selected = if host.reviewers.automatic().is_some() {
                if !has_recommendations() || cancel.load(Ordering::SeqCst) {
                    return;
                }
                let catalogue = host.scan(true, &cancel);
                let Ok(catalogue) = catalogue else { return };
                let pick = host.pick(&catalogue, &context, Instant::now());
                host.outage(&context, pick.pin.as_ref(), false);
                pick.pin
            } else {
                host.reviewers.selected()
            };
            if let Some(pin) = selected.filter(|_| !cancel.load(Ordering::SeqCst)) {
                if crate::reviewer::services::Services::has(&pin.route) {
                    if let Some(turn) = turn {
                        host.load(pin, turn, &cancel);
                    }
                } else {
                    host.reviewers.prepare(&pin, &cancel);
                }
            }
        });
    }

    fn place(&self, pin: &Pin) -> Option<Place> {
        let account = account(pin);
        let mut running = open(&self.running);
        let count = running.entry(account.clone()).or_default();
        if *count >= PER_ACCOUNT {
            return None;
        }
        *count += 1;
        Some(Place(Arc::clone(&self.running), account))
    }

    /// Starts a review under the choice given, unless its account has as
    /// many as it may.
    fn start(
        self: &Arc<Self>,
        (pin, choice, context): (Pin, u64, Context),
        input: Value,
        deadline: Instant,
        cancel: Cancel,
        seat: Arc<Seat>,
        done: impl FnOnce(Result<Answered, Trouble>) + Send + 'static,
    ) -> bool {
        let Some(place) = self.place(&pin) else {
            return false;
        };
        let host = Arc::clone(self);
        self.spawn_under("review", (cancel.clone(), Some(choice)), move || {
            let _place = place;
            let result = match seat.take(deadline) {
                Some(_seated) => ask(&host, &context, &pin, choice, &input, deadline, cancel),
                None => Err(AskUser::timed_out().into()),
            };
            done(result);
        })
    }

    /// Looks whether a verdict given earlier is still its reviewer's.
    fn confirm(
        &self,
        (pin, choice): (Pin, u64),
        (answer, standing): (Answer, String),
        cancel: Cancel,
        done: impl FnOnce(Result<Answered, Trouble>) + Send + 'static,
    ) -> bool {
        let reviewers = Arc::clone(&self.reviewers);
        self.spawn("review-kept", cancel, move || {
            done(match reviewers.standing(&pin) {
                Ok(now) if now == standing && reviewers.choice() == choice => Ok(Answered {
                    answer,
                    usage: None,
                    standing,
                    kept: true,
                }),
                _ => Err(Trouble::Moved),
            });
        })
    }

    /// Settings can inspect a pause without starting a trial or a login check.
    pub(crate) fn pause_reason(&self, pin: &Pin, now: Instant) -> Option<(Failure, String)> {
        let failed = open(&self.failed);
        let f = failed.get(pin)?;
        f.until
            .is_none_or(|until| now < until)
            .then(|| (f.why.failure, command_review::plain(&f.why.reason)))
    }

    /// Why this reviewer is not asked now, where it is left alone. Where its
    /// pause is over it is tried by one request at a time.
    fn paused(&self, pin: &Pin, now: Instant) -> Option<String> {
        let mut all = open(&self.failed);
        let failed = all.get_mut(pin)?;
        let reason = command_review::plain(&failed.why.reason);
        match failed.until {
            Some(until) if now < until => Some(format!(
                "The reviewer failed a moment ago and is left alone for a while: {reason}."
            )),
            Some(_) => {
                failed.until = Some(now + LIMIT);
                failed.trying = true;
                None
            }
            None => {
                if !std::mem::replace(&mut failed.looking, true) {
                    drop(all);
                    self.look(pin.clone());
                }
                Some(format!(
                    "The reviewer cannot answer until you see to it: {reason}."
                ))
            }
        }
    }

    /// Looks whether a reviewer only the user can mend runs as something
    /// else by now, and has it tried again if so.
    fn look(&self, pin: Pin) {
        let (reviewers, all) = (Arc::clone(&self.reviewers), Arc::clone(&self.failed));
        self.spawn("reviewer-look", Cancel::default(), move || {
            let now = reviewers.standing(&pin).ok();
            let mut all = open(&all);
            if let Some(failed) = all.get_mut(&pin) {
                failed.looking = false;
                if failed.standing != now {
                    all.remove(&pin);
                }
            }
        });
    }

    /// Leaves a reviewer alone after a failure, and says whether that is
    /// news.
    fn fails(&self, pin: &Pin, why: AskUser, standing: Option<String>, now: Instant) -> bool {
        let mut all = open(&self.failed);
        let before = all.get(pin);
        // Two requests can fail at once, which is one failure.
        if before
            .is_some_and(|failed| !failed.trying && failed.until.is_none_or(|until| now < until))
        {
            return false;
        }
        let (news, times) = (before.is_none(), before.map_or(0, |failed| failed.times));
        let until = match why.failure {
            Failure::Changed | Failure::SignedOut => None,
            _ => Some(now + PAUSE.saturating_mul(1 << times.min(5)).min(PAUSE_MOST)),
        };
        let local = self
            .reviewers
            .automatic()
            .is_some_and(|list| list.candidates.iter().any(|c| c.local && c.pin == *pin));
        all.insert(
            pin.clone(),
            Failed {
                why,
                local,
                standing,
                until,
                trying: false,
                times: times + 1,
                looking: false,
            },
        );
        news
    }

    fn succeeds(&self, pin: &Pin) {
        open(&self.failed).remove(pin);
    }
}

fn account(pin: &Pin) -> Account {
    (pin.route.clone(), pin.account.clone())
}

/// Asks a reviewer, which has to be the same before and after. Whoever is
/// chosen once `choice` moved, the same one too, is not asked and does not
/// answer for it.
fn ask(
    host: &Host,
    context: &Context,
    pin: &Pin,
    choice: u64,
    input: &Value,
    deadline: Instant,
    cancel: Cancel,
) -> Result<Answered, Trouble> {
    let reviewers = &host.reviewers;
    let moved = || reviewers.choice() != choice;
    if moved() {
        return Err(Trouble::Moved);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(AskUser::from("review cancelled").into());
    }
    let standing = reviewers.standing(pin);
    // What moves from here on also sets `cancel`, which each route looks at
    // before it sends.
    if moved() {
        return Err(Trouble::Moved);
    }
    let standing = standing?;
    // Ranking is per session. A recovered account can change this
    // session's destination while the worker waits for its seat. Once
    // dispatched, the original binding governs the answer.
    if let Some(list) = reviewers.automatic() {
        let current = host.pick_for(&list, context, Instant::now(), Some(pin));
        if current.pin.as_ref() != Some(pin) || moved() {
            return Err(Trouble::Moved);
        }
    }
    let verdict = reviewers
        .review(
            pin,
            &Request {
                policy: command_review::POLICY,
                input,
                schema: &command_review::schema(),
                deadline,
                cancel: Some(cancel),
            },
        )
        .and_then(|response| {
            if response.model != pin.model {
                return Err(AskUser::new(
                    Failure::AnotherModel,
                    "another model answered the review",
                ));
            }
            let answer = Answer::of(&response.answer)
                .map_err(|why| AskUser::new(Failure::Malformed, why))?;
            Ok((answer, response.usage.as_ref().and_then(Tokens::of)))
        });
    if moved() || reviewers.standing(pin).as_ref() != Ok(&standing) || moved() {
        return Err(Trouble::Moved);
    }
    match verdict {
        Ok((answer, usage)) => Ok(Answered {
            answer,
            usage,
            standing,
            kept: false,
        }),
        Err(why) => Err(Trouble::Failed {
            why,
            standing: Some(standing),
        }),
    }
}

/// A review a request waits on. Dropping it cancels the review.
#[derive(Debug)]
pub(crate) struct Running {
    ticket: u64,
    /// The turn it was asked in.
    turn: u64,
    pub pin: Pin,
    /// The choice the pin was selected under.
    choice: u64,
    pub key: [u8; 32],
    pub since: Instant,
    /// How long it was given.
    pub given: Duration,
    /// Whether the tool's row was told.
    pub shown: bool,
    /// Whether only an earlier verdict is looked at again, and nobody asked.
    pub kept: bool,
    /// Whether what it was asked about may have changed, so that the
    /// request is to be judged afresh.
    pub stale: bool,
    cancel: Cancel,
}

impl Running {
    /// Stops the review and has its request judged afresh.
    pub(crate) fn outdated(&mut self) {
        self.stale = true;
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Whether it had too little time for running out of it to say anything
    /// of the reviewer.
    pub(crate) fn was_rushed(&self, why: &AskUser) -> bool {
        why.failure == Failure::TimedOut && self.given < FAIR
    }

    pub(crate) fn is(&self, ticket: u64) -> bool {
        !self.stale && self.ticket == ticket
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// How a question stands with a session's reviewer.
pub(crate) enum Consulted {
    Started(Box<Running>),
    /// It is the user's to answer, for this reason.
    Ask(String),
}

type Done = (u64, Result<Answered, Trouble>);

pub(crate) struct Desk {
    pub(crate) context: Context,
    pub(crate) reassessing: Option<Pin>,
    host: Option<Arc<Host>>,
    local: Option<Arc<Turn>>,
    /// Wakes the session's driver at a time.
    wake: Option<Sender<Instant>>,
    done: Sender<Done>,
    answers: Receiver<Done>,
    seat: Arc<Seat>,
    request: Option<String>,
    cache: Cache,
    /// The reviews of the running turn.
    used: u32,
    tickets: u64,
    /// The choice who is selected was last read under.
    choice: u64,
    /// The turns that are over.
    turns: u64,
}

impl Default for Desk {
    fn default() -> Self {
        let (done, answers) = mpsc::channel();
        Self {
            context: Context::default(),
            reassessing: None,
            host: None,
            local: None,
            wake: None,
            done,
            answers,
            seat: Arc::default(),
            request: None,
            cache: Cache::default(),
            used: 0,
            tickets: 0,
            choice: 0,
            turns: 0,
        }
    }
}

impl Desk {
    pub(crate) fn open(&mut self, host: Arc<Host>, wake: Sender<Instant>) {
        host.open();
        self.host = Some(host);
        self.wake = Some(wake);
    }

    pub(crate) fn selected(&mut self, now: Instant, settling: Option<&Pin>) -> (Option<Pin>, bool) {
        let Some(host) = &self.host else {
            return (None, false);
        };
        self.choice = host.reviewers.choice();
        let Some(catalogue) = host.reviewers.automatic() else {
            return (host.reviewers.selected(), false);
        };
        if let Some(pin) = settling {
            return (Some(pin.clone()), false);
        }
        if catalogue.pending {
            return (None, false);
        }
        let pin = host.pick(&catalogue, &self.context, now).pin;
        let (_, news) = host.outage(&self.context, pin.as_ref(), true);
        (pin, news)
    }

    pub(crate) fn automatic(&self) -> bool {
        self.host
            .as_ref()
            .is_some_and(|host| host.reviewers.automatic().is_some())
    }

    /// Whether nobody was chosen since `running` was given its reviewer.
    pub(crate) fn is_chosen(&self, running: &Running) -> bool {
        self.host
            .as_ref()
            .is_some_and(|host| host.reviewers.choice() == running.choice)
    }

    pub(crate) fn auto_turn(&mut self, running: bool) {
        self.local = running.then(Arc::default);
        if !running {
            if let Some(host) = &self.host {
                let _state = open(&host.work.state);
                host.work.ended.notify_all();
            }
        }
    }

    pub(crate) fn prepare(&self) {
        if let Some(host) = &self.host {
            host.prepare(
                self.context.clone(),
                self.local.as_ref().map(Arc::downgrade),
            );
        }
    }

    /// The user's own latest words to the session.
    pub(crate) fn request(&self) -> Option<&str> {
        self.request.as_deref()
    }

    pub(crate) fn requested(&mut self, text: &str) {
        self.request = Some(text.to_string());
        self.cache.clear();
    }

    /// Something a verdict may rest on changed.
    pub(crate) fn changed(&mut self) {
        self.cache.clear();
    }

    pub(crate) fn turn_over(&mut self) {
        if let Some(turn) = &self.local {
            open(turn).get_or_insert_with(Instant::now);
        }
        self.cache.clear();
        self.used = 0;
        self.turns += 1;
    }

    pub(crate) fn is_of_this_turn(&self, running: &Running) -> bool {
        running.turn == self.turns
    }

    /// Has the driver look again at once.
    pub(crate) fn look(&self) {
        self.look_at(Instant::now());
    }

    fn look_at(&self, at: Instant) {
        if let Some(wake) = &self.wake {
            let _ = wake.send(at);
        }
    }

    pub(crate) fn answered(&self) -> Option<Done> {
        self.answers.try_recv().ok()
    }

    /// Keeps a verdict to ask for the rest of the turn. One that allowed is
    /// for its command alone.
    pub(crate) fn keep(&mut self, key: [u8; 32], now: Instant, answered: &Answered) {
        if !answered.answer.allow {
            let kept = (answered.answer.clone(), answered.standing.clone());
            self.cache.put(key, now, kept);
        }
    }

    /// Leaves this reviewer alone, and says whether its failure is to be
    /// told now.
    pub(crate) fn fails(
        &self,
        pin: &Pin,
        why: AskUser,
        standing: Option<String>,
        now: Instant,
    ) -> bool {
        self.host
            .as_ref()
            .is_some_and(|host| host.fails(pin, why, standing, now))
    }

    pub(crate) fn succeeds(&self, pin: &Pin) {
        if let Some(host) = &self.host {
            host.succeeds(pin);
            if self.automatic() {
                host.outage(&self.context, Some(pin), false);
            }
        }
    }

    /// Asks for a verdict on `question`, or for the turn's own to be looked
    /// at again. It is waited for until [`LIMIT`] after `since`; `now` is by
    /// the same clock. `busy` says another request of the session is being
    /// reviewed.
    pub(crate) fn consult(
        &mut self,
        pin: Pin,
        question: Question,
        since: Instant,
        now: Instant,
        busy: bool,
    ) -> Consulted {
        let ask = |why: &str| Consulted::Ask(why.into());
        let Some(host) = &self.host else {
            return ask("No reviewer is available.");
        };
        let left = (since + LIMIT).saturating_duration_since(now);
        if left.is_zero() {
            return ask("There was no time left to check this command.");
        }
        self.tickets += 1;
        let ticket = self.tickets;
        let cancel: Cancel = Arc::new(AtomicBool::new(false));
        let (done, wake) = (self.done.clone(), self.wake.clone());
        let start = Instant::now();
        let told = move |result| {
            if done.send((ticket, result)).is_ok() {
                if let Some(wake) = wake {
                    let _ = wake.send(Instant::now());
                }
            }
        };
        let kept = self.cache.get(&question.key, now);
        let running_kept = kept.is_some();
        if let Some(kept) = kept {
            if !host.confirm((pin.clone(), self.choice), kept, Arc::clone(&cancel), told) {
                return ask("The reviewer could not be asked.");
            }
        } else {
            if busy {
                return ask("Chord was already checking another command.");
            }
            if self.used >= PER_TURN {
                return ask(
                    "This turn used its 20 command reviews. The rules decide until it ends.",
                );
            }
            if let Some(why) = host.paused(&pin, now) {
                return Consulted::Ask(why);
            }
            let started = host.start(
                (pin.clone(), self.choice, self.context.clone()),
                question.input,
                start + left,
                Arc::clone(&cancel),
                Arc::clone(&self.seat),
                told,
            );
            if !started {
                return ask("The reviewer was busy with other sessions.");
            }
            self.used += 1;
        }
        self.look_at(start + SHOW_AFTER);
        self.look_at(start + left);
        Consulted::Started(Box::new(Running {
            ticket,
            turn: self.turns,
            kept: running_kept,
            pin,
            choice: self.choice,
            key: question.key,
            since,
            given: left,
            shown: false,
            stale: false,
            cancel,
        }))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn pin(account: &str) -> Pin {
        Pin {
            route: "fake".into(),
            account: Some(account.into()),
            model: "small".into(),
            binding: None,
        }
    }

    /// A reviewer in a test's hands: each review waits for its answer.
    #[derive(Default)]
    pub(crate) struct Fake {
        pub pin: Mutex<Option<Pin>>,
        pub catalogue: Mutex<Option<Arc<Catalogue>>>,
        /// What it runs as.
        pub standing: Mutex<String>,
        pub choice: std::sync::atomic::AtomicU64,
        /// Whether another is chosen, and this one again, as it is looked up.
        pub moves: AtomicBool,
        state: Mutex<State>,
        moved: Condvar,
    }

    #[derive(Default)]
    struct State {
        loads: usize,
        asked: Vec<Value>,
        answers: HashMap<usize, Result<Response, AskUser>>,
        cancelled: std::collections::HashSet<usize>,
    }

    impl Fake {
        pub(crate) fn pinned() -> Arc<Self> {
            let fake = Self::default();
            *open(&fake.pin) = Some(pin("work"));
            Arc::new(fake)
        }

        fn until<T>(&self, mut look: impl FnMut(&State) -> Option<T>) -> T {
            let mut found = None;
            let (_state, waited) = self
                .moved
                .wait_timeout_while(open(&self.state), Duration::from_secs(30), |state| {
                    found = look(state);
                    found.is_none()
                })
                .unwrap();
            assert!(!waited.timed_out(), "the reviewer never got there");
            found.unwrap()
        }

        /// What the review numbered `n` was asked, once it is.
        pub(crate) fn asked(&self, n: usize) -> Value {
            self.until(|state| state.asked.get(n).cloned())
        }

        pub(crate) fn count(&self) -> usize {
            open(&self.state).asked.len()
        }

        pub(crate) fn cancelled(&self, n: usize) {
            self.until(|state| state.cancelled.contains(&n).then_some(()))
        }

        pub(crate) fn answer(&self, n: usize, verdict: &str, reason: &str) {
            self.reply(
                n,
                Ok(Response {
                    model: "small".into(),
                    answer: json!({ "verdict": verdict, "reason": reason }),
                    usage: Some(json!({ "input_tokens": 800, "output_tokens": 40 })),
                }),
            );
        }

        pub(crate) fn reply(&self, n: usize, reply: Result<Response, AskUser>) {
            open(&self.state).answers.insert(n, reply);
            self.moved.notify_all();
        }
    }

    impl Reviewers for Fake {
        fn automatic(&self) -> Option<Arc<Catalogue>> {
            open(&self.catalogue).clone()
        }

        fn selected(&self) -> Option<Pin> {
            open(&self.pin).clone()
        }

        fn choice(&self) -> u64 {
            self.choice.load(Ordering::SeqCst)
        }

        fn load(&self, _: &Pin, _: &Cancel) -> Option<bool> {
            let mut state = open(&self.state);
            state.loads += 1;
            self.moved.notify_all();
            Some(state.loads != 2)
        }

        fn standing(&self, _: &Pin) -> Result<String, AskUser> {
            if self.moves.load(Ordering::SeqCst) {
                self.choice.fetch_add(2, Ordering::SeqCst);
            }
            Ok(open(&self.standing).clone())
        }

        fn review(&self, _: &Pin, request: &Request) -> Result<Response, AskUser> {
            let mut state = open(&self.state);
            let n = state.asked.len();
            state.asked.push(request.input.clone());
            self.moved.notify_all();
            loop {
                if let Some(reply) = state.answers.remove(&n) {
                    return reply;
                }
                let cancel = request.cancel.as_ref().unwrap();
                if cancel.load(Ordering::SeqCst) || Instant::now() >= request.deadline {
                    state.cancelled.insert(n);
                    self.moved.notify_all();
                    return Err(AskUser::timed_out());
                }
                state = self
                    .moved
                    .wait_timeout(state, Duration::from_millis(5))
                    .unwrap()
                    .0;
            }
        }
    }

    fn question(n: u8) -> Question {
        Question {
            input: json!({ "n": n }),
            key: [n; 32],
        }
    }

    fn desk(host: &Arc<Host>) -> (Desk, Receiver<Instant>) {
        let (wake, woken) = mpsc::channel();
        let mut desk = Desk::default();
        desk.open(Arc::clone(host), wake);
        (desk, woken)
    }

    const LONG: Duration = Duration::from_secs(60);

    fn started(consulted: Consulted) -> Box<Running> {
        match consulted {
            Consulted::Started(running) => running,
            Consulted::Ask(why) => panic!("{why}"),
        }
    }

    fn done(desk: &Desk) -> Done {
        desk.answers.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    #[test]
    fn a_failed_renewal_retries_and_the_last_turn_sets_the_grace_period() {
        let fake = Fake::pinned();
        let pin = fake.selected().unwrap();
        let first = Arc::new(Turn::default());
        let second = Arc::new(Turn::default());
        let now = Instant::now();
        let mut load = Load {
            choice: 0,
            turns: vec![Arc::downgrade(&first), Arc::downgrade(&second)],
            next: now,
        };
        *open(&first) = Some(now);
        let mut at = now + GRACE;
        for delay in [RENEW, RETRY, RENEW] {
            assert!(load.needed(at, 0));
            let success = fake.load(&pin, &Cancel::default()).unwrap();
            load.renewed(at, success);
            assert_eq!(load.next, at + delay);
            at = load.next;
        }
        *open(&second) = Some(at);
        assert!(load.needed(at + GRACE - Duration::from_secs(1), 0));
        assert!(!load.needed(at + GRACE, 0));
        assert_eq!(open(&fake.state).loads, 3);
    }

    #[test]
    fn idle_sessions_do_not_load_and_a_new_turn_wakes_the_lease() {
        let fake = Fake::pinned();
        open(&fake.pin).as_mut().unwrap().route = "service:local".into();
        let host = Host::new(fake.clone());
        let (mut session, _wake) = desk(&host);
        let idle = || {
            let (_state, waited) = host
                .work
                .ended
                .wait_timeout_while(open(&host.work.state), LONG, |threads| {
                    !threads.running.is_empty()
                })
                .unwrap();
            assert!(!waited.timed_out());
        };
        session.prepare();
        idle();
        assert_eq!(open(&fake.state).loads, 0);
        session.auto_turn(true);
        session.prepare();
        fake.until(|state| (state.loads >= 1).then_some(()));
        session.turn_over();
        assert!(open(session.local.as_ref().unwrap()).is_some());
        session.auto_turn(true);
        session.prepare();
        fake.until(|state| (state.loads >= 2).then_some(()));
        session.auto_turn(false);
        idle();
        assert!(open(&host.work.state).loads.is_empty());
        session.auto_turn(true);
        session.prepare();
        fake.until(|state| (state.loads >= 3).then_some(()));
        fake.choice.fetch_add(1, Ordering::SeqCst);
        host.moved();
        idle();
        assert!(open(&host.work.state).loads.is_empty());
        session.auto_turn(true);
        session.prepare();
        fake.until(|state| (state.loads >= 4).then_some(()));
        host.end_all();
        idle();
        assert!(open(&host.work.state).loads.is_empty());
        assert!(open(&host.failed).is_empty());
    }

    #[test]
    fn an_account_has_two_places_and_gives_each_back() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let now = Instant::now();
        let (mut one, _w1) = desk(&host);
        let (mut two, _w2) = desk(&host);
        let (mut three, _w3) = desk(&host);
        let first = started(one.consult(pin("work"), question(1), now + LONG, now, false));
        let _second = started(two.consult(pin("work"), question(2), now + LONG, now, false));
        assert!(matches!(
            three.consult(pin("work"), question(3), now + LONG, now, false),
            Consulted::Ask(_)
        ));
        // Another account of the route has places of its own.
        let _other = started(three.consult(pin("personal"), question(3), now + LONG, now, false));
        fake.asked(2);
        let n = (0..3).find(|n| fake.asked(*n)["n"] == 1).unwrap();
        fake.answer(n, "allow", "Fine.");
        let (ticket, result) = done(&one);
        assert!(first.is(ticket));
        let answered = result.unwrap();
        assert!(answered.answer.allow);
        assert_eq!(answered.usage.unwrap().input, Some(800));
        // The place is free once the thread is gone, a moment after it answered.
        while open(&host.running).get(&("fake".into(), Some("work".into()))) == Some(&2) {
            std::thread::yield_now();
        }
        started(three.consult(pin("work"), question(4), now + LONG, now, false));
    }

    #[test]
    fn a_session_waits_for_its_cancelled_review_to_be_gone() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let (mut desk, woken) = desk(&host);
        let now = Instant::now();
        let first = started(desk.consult(pin("work"), question(1), now + LONG, now, false));
        fake.asked(0);
        assert!(matches!(
            desk.consult(pin("work"), question(2), now + LONG, now, true),
            Consulted::Ask(_)
        ));
        drop(first);
        let second = started(desk.consult(pin("work"), question(2), now + LONG, now, false));
        fake.cancelled(0);
        fake.asked(1);
        // A review gives its seat back before it reports, so the second is
        // answered only once the first has.
        let late = done(&desk);
        assert!(!second.is(late.0) && late.1.is_err());
        fake.answer(1, "ask", "Unknown tool.");
        let (ticket, result) = done(&desk);
        assert!(second.is(ticket));
        assert!(!result.unwrap().answer.allow);
        assert!(woken.try_iter().count() >= 5);
    }

    #[test]
    fn a_turn_has_twenty_reviews_and_kept_verdicts_cost_none() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let (mut desk, _woken) = desk(&host);
        let now = Instant::now();
        for n in 0..PER_TURN as u8 {
            let _running = started(desk.consult(pin("work"), question(n), now + LONG, now, false));
            fake.answer(n.into(), "ask", "Unknown.");
            let answered = done(&desk).1.unwrap();
            desk.keep([n; 32], now, &answered);
            while !open(&host.running).is_empty() {
                std::thread::yield_now();
            }
        }
        assert!(matches!(
            desk.consult(pin("work"), question(99), now + LONG, now, false),
            Consulted::Ask(why) if why.contains("20")
        ));
        let kept = started(desk.consult(pin("work"), question(3), now + LONG, now, true));
        let (ticket, result) = done(&desk);
        assert!(kept.is(ticket) && kept.kept && result.unwrap().kept);
        // One given by a reviewer that is another by now counts no more.
        *open(&fake.standing) = "another".into();
        let _kept = started(desk.consult(pin("work"), question(4), now + LONG, now, true));
        assert_eq!(done(&desk).1, Err(Trouble::Moved));
        assert_eq!(fake.count(), 20);
        desk.turn_over();
        started(desk.consult(pin("work"), question(3), now + LONG, now, false));
    }

    #[test]
    fn another_model_or_a_loose_verdict_is_a_failure_told_once() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let answer = |model: &str, answer: Value| {
            fake.reply(
                fake.count(),
                Ok(Response {
                    model: model.into(),
                    answer,
                    usage: None,
                }),
            );
            ask(
                &host,
                &Context::default(),
                &pin("work"),
                0,
                &json!({}),
                Instant::now() + LONG,
                Arc::default(),
            )
        };
        let good = json!({"verdict":"allow","reason":"Fine."});
        assert!(answer("small", good.clone()).is_ok());
        assert!(answer("large", good).is_err());
        assert!(answer("small", json!({"verdict":"allow"})).is_err());
        // The reviewer became another while it answered.
        let changing = std::thread::spawn({
            let (fake, n) = (fake.clone(), fake.count());
            move || {
                fake.asked(n);
                *open(&fake.standing) = "another".into();
                fake.answer(n, "allow", "Fine.");
            }
        });
        let moved = ask(
            &host,
            &Context::default(),
            &pin("work"),
            0,
            &json!({}),
            Instant::now() + LONG,
            Arc::default(),
        );
        assert_eq!(moved, Err(Trouble::Moved));
        changing.join().unwrap();
        let now = Instant::now();
        let fails = |account| host.fails(&pin(account), AskUser::timed_out(), None, now);
        assert!(fails("work"));
        assert!(!fails("work"));
        assert!(fails("personal"));
        host.succeeds(&pin("work"));
        assert!(fails("work"));
    }

    #[test]
    fn automatic_rechecks_the_session_pick_before_dispatch_but_keeps_an_answer_in_flight() {
        use crate::reviewer::automatic::tests::candidate;
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let (mut desk, _wake) = desk(&host);
        let work = pin("work");
        desk.context.account = work.account.clone();
        let publish = |recovered: bool| {
            let mut list = Catalogue::default();
            for (name, order) in [("personal", 0), ("work", 1)] {
                if name == "work" && !recovered {
                    continue;
                }
                let mut c = candidate("fake", Some(name), false, order);
                c.pin = pin(name);
                list.candidates.push(c);
            }
            *open(&fake.catalogue) = Some(Arc::new(list));
        };
        publish(false);
        let now = Instant::now();
        let old = desk.selected(now, None).0.unwrap();
        assert_eq!(old, pin("personal"));
        publish(true);
        fake.answer(0, "allow", "Fine.");
        let stale = started(desk.consult(old, question(1), now + LONG, now, false));
        assert_eq!(done(&desk).1, Err(Trouble::Moved));
        assert_eq!(fake.count(), 0);
        drop(stale);
        open(&fake.state).answers.clear();
        assert_eq!(desk.selected(now, None).0, Some(work.clone()));
        let running = started(desk.consult(work.clone(), question(2), now + LONG, now, false));
        fake.asked(0);
        host.fails(&work, AskUser::new(Failure::Offline, "offline"), None, now);
        fake.answer(0, "allow", "Fine.");
        assert_eq!(desk.selected(now, None).0, Some(pin("personal")));
        assert!(done(&desk).1.unwrap().answer.allow);
        assert!(desk.is_chosen(&running));
        assert_eq!(desk.selected(now, Some(&work)).0, Some(work.clone()));
        desk.succeeds(&work);
        assert_eq!(desk.selected(now, None).0, Some(work.clone()));

        // The reservation itself must not disqualify the first trial.
        host.fails(&work, AskUser::new(Failure::Limited, "quota"), None, now);
        assert_eq!(desk.selected(now, None).0, None);
        let trial = now + PAUSE;
        assert_eq!(desk.selected(trial, None).0, Some(work.clone()));
        fake.answer(1, "allow", "Fine.");
        let _trial = started(desk.consult(work, question(3), trial + LONG, trial, false));
        assert!(done(&desk).1.unwrap().answer.allow);
    }

    #[test]
    fn a_review_is_bound_to_the_choice_it_was_begun_under() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let (mut desk, _woken) = desk(&host);
        let now = Instant::now();
        let mut consult = |n| {
            let pin = desk.selected(Instant::now(), None).0.unwrap();
            let running = started(desk.consult(pin, question(n), now + LONG, now, false));
            (running, done(&desk).1)
        };
        // Another was chosen before anything was sent, and this one again.
        fake.moves.store(true, Ordering::SeqCst);
        assert_eq!(consult(1).1, Err(Trouble::Moved));
        assert_eq!(fake.count(), 0);
        fake.moves.store(false, Ordering::SeqCst);
        // The same while it was at work, which ends the review.
        let changing = std::thread::spawn({
            let (fake, host) = (fake.clone(), host.clone());
            move || {
                fake.asked(0);
                fake.choice.fetch_add(2, Ordering::SeqCst);
                host.moved();
                fake.cancelled(0);
            }
        });
        assert_eq!(consult(2).1, Err(Trouble::Moved));
        changing.join().unwrap();
        // The same after it answered.
        fake.answer(1, "allow", "Fine.");
        let (running, answered) = consult(3);
        assert!(answered.unwrap().answer.allow);
        assert!(desk.is_chosen(&running));
        fake.choice.fetch_add(2, Ordering::SeqCst);
        assert!(!desk.is_chosen(&running));
        // None of it is held against the reviewer.
        assert_eq!(host.paused(&pin("work"), now), None);
    }

    #[test]
    fn a_failed_reviewer_is_left_alone_longer_each_time_for_every_session() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let mut now = Instant::now();
        for (n, pause) in [30, 60, 120, 240, 480, 600, 600].into_iter().enumerate() {
            let pause = Duration::from_secs(pause);
            assert_eq!(host.paused(&pin("work"), now), None);
            if n > 0 {
                // One request tries it, the others wait for what comes of it.
                assert!(host.paused(&pin("work"), now).is_some());
            }
            let news = host.fails(&pin("work"), AskUser::timed_out(), None, now);
            assert_eq!(news, n == 0);
            // Another request that failed at the same time adds nothing.
            assert!(!host.fails(&pin("work"), AskUser::timed_out(), None, now));
            assert_eq!(host.paused(&pin("personal"), now), None);
            now += pause - Duration::from_millis(1);
            assert!(host.paused(&pin("work"), now).is_some());
            now += Duration::from_millis(1);
        }
        // The next session is told without a review.
        now -= Duration::from_secs(1);
        let (mut desk, _woken) = desk(&host);
        let asked = desk.consult(pin("work"), question(1), now, now, false);
        assert!(matches!(asked, Consulted::Ask(why) if why.contains("review timed out")));
        assert_eq!(fake.count(), 0);
        host.chosen();
        assert_eq!(host.paused(&pin("work"), now), None);
    }

    #[test]
    fn what_only_the_user_can_mend_is_not_tried_until_it_is_another() {
        for failure in [Failure::SignedOut, Failure::Changed] {
            let fake = Fake::pinned();
            let host = Host::new(fake.clone());
            let now = Instant::now();
            let why = AskUser::new(failure, "sign in");
            assert!(host.fails(&pin("work"), why, Some(String::new()), now));
            let later = now + 100 * PAUSE_MOST;
            assert_eq!(
                host.pause_reason(&pin("work"), later),
                Some((failure, "sign in".into()))
            );
            let idle = || {
                while !open(&host.work.state).running.is_empty() {
                    std::thread::yield_now();
                }
            };
            for _ in 0..3 {
                let said = host.paused(&pin("work"), later).unwrap();
                assert!(said.contains("sign in"), "{said}");
                idle();
            }
            *open(&fake.standing) = "signed in".into();
            assert!(host.paused(&pin("work"), later).is_some());
            idle();
            assert_eq!(host.paused(&pin("work"), later), None);
            assert_eq!(fake.count(), 0);
        }
    }

    #[test]
    fn the_end_stops_what_runs_and_lets_nothing_begin() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let (mut one, _woken) = desk(&host);
        let now = Instant::now();
        let _running = started(one.consult(pin("work"), question(1), now + LONG, now, false));
        fake.asked(0);
        host.end_all();
        assert!(open(&host.work.state).running.is_empty());
        fake.cancelled(0);
        one.prepare();
        assert!(matches!(
            one.consult(pin("work"), question(2), now + LONG, now, false),
            Consulted::Ask(_)
        ));
        assert!(open(&host.work.state).running.is_empty());
        assert!(open(&host.running).is_empty());
        assert_eq!(fake.count(), 1);
        // A session opened afterwards has its reviewer again.
        let (mut two, _woken) = desk(&host);
        let _running = started(two.consult(pin("work"), question(3), now + LONG, now, false));
        fake.asked(1);
    }
}
