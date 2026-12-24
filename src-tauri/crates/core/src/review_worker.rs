//! Reviews of commands, away from the thread that reads an agent.
//!
//! A [`Host`] is shared by the sessions of one core. It runs each review on
//! a thread of its own, at most [`PER_ACCOUNT`] at once for one route and
//! account, and turns away what does not fit rather than queue it. A
//! [`Desk`] is one session's: the user's latest words, the verdicts of the
//! running turn and the way answers come back. An answer carries the ticket
//! of the review it belongs to, so one whose request is settled, withdrawn
//! or judged afresh finds nobody waiting and is dropped.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    command_review::{self, Answer, Cache, Question, Tokens},
    reviewer::{AskUser, Pin, Request, Response},
    short_lived::Cancel,
};

/// How long a request waits for its reviewer, all of it included.
pub(crate) const LIMIT: Duration = Duration::from_secs(3);
/// How long a review runs before its tool's row says so.
pub(crate) const SHOW_AFTER: Duration = Duration::from_millis(400);
/// The most reviews at once for one route and account.
const PER_ACCOUNT: usize = 2;
/// The most reviews in one turn. Commands after it follow the rules alone.
const PER_TURN: u32 = 20;

/// Who can answer a review, and how. The worker looks into neither.
pub(crate) trait Reviewers: Send + Sync {
    /// The reviewer that answers for this machine now, none where the rules
    /// decide alone.
    fn selected(&self) -> Option<Pin>;
    /// Gets ready for a review soon to come. It may take its time.
    fn prepare(&self, _pin: &Pin) {}
    fn review(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser>;
}

type Account = (String, Option<String>);

pub struct Host {
    reviewers: Arc<dyn Reviewers>,
    running: Arc<Mutex<HashMap<Account, usize>>>,
    /// The reviewers whose failure was told, until one of theirs succeeds.
    failed: Mutex<HashSet<(Account, String)>>,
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
}

impl Host {
    pub(crate) fn new(reviewers: Arc<dyn Reviewers>) -> Arc<Self> {
        Arc::new(Self {
            reviewers,
            running: Arc::default(),
            failed: Mutex::default(),
        })
    }

    /// Gets the selected reviewer ready, without the caller waiting.
    fn prepare(&self) {
        let reviewers = Arc::clone(&self.reviewers);
        let _ = std::thread::Builder::new()
            .name("review-prepare".into())
            .spawn(move || {
                if let Some(pin) = reviewers.selected() {
                    reviewers.prepare(&pin);
                }
            });
    }

    fn place(&self, pin: &Pin) -> Option<Place> {
        let account = (pin.route.clone(), pin.account.clone());
        let mut running = open(&self.running);
        let count = running.entry(account.clone()).or_default();
        if *count >= PER_ACCOUNT {
            return None;
        }
        *count += 1;
        Some(Place(Arc::clone(&self.running), account))
    }

    /// Starts a review, unless its account has as many as it may.
    fn start(
        &self,
        pin: Pin,
        input: Value,
        deadline: Instant,
        cancel: Cancel,
        seat: Arc<Seat>,
        done: impl FnOnce(Result<Answered, String>) + Send + 'static,
    ) -> bool {
        let Some(place) = self.place(&pin) else {
            return false;
        };
        let reviewers = Arc::clone(&self.reviewers);
        std::thread::Builder::new()
            .name("review".into())
            .spawn(move || {
                let _place = place;
                let result = match seat.take(deadline) {
                    Some(_seated) => ask(&*reviewers, &pin, &input, deadline, cancel),
                    None => Err("review timed out".into()),
                };
                done(result);
            })
            .is_ok()
    }

    /// Whether a failure of this reviewer is news.
    fn fails(&self, pin: &Pin) -> bool {
        open(&self.failed).insert(identity(pin))
    }

    fn succeeds(&self, pin: &Pin) {
        open(&self.failed).remove(&identity(pin));
    }
}

fn identity(pin: &Pin) -> (Account, String) {
    ((pin.route.clone(), pin.account.clone()), pin.model.clone())
}

fn ask(
    reviewers: &dyn Reviewers,
    pin: &Pin,
    input: &Value,
    deadline: Instant,
    cancel: Cancel,
) -> Result<Answered, String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("review cancelled".into());
    }
    let response = reviewers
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
        .map_err(|AskUser { reason, .. }| command_review::plain(&reason))?;
    if response.model != pin.model {
        return Err("another model answered the review".into());
    }
    Ok(Answered {
        answer: Answer::of(&response.answer)?,
        usage: response.usage.as_ref().and_then(Tokens::of),
    })
}

/// A review a request waits on. Dropping it cancels the review.
#[derive(Debug)]
pub(crate) struct Running {
    ticket: u64,
    /// The turn it was asked in.
    turn: u64,
    pub pin: Pin,
    pub key: [u8; 32],
    pub since: Instant,
    /// Whether the tool's row was told.
    pub shown: bool,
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
    /// The turn has this verdict already.
    Kept(Answer),
    Started(Box<Running>),
    /// It is the user's to answer, for this reason.
    Ask(&'static str),
}

type Done = (u64, Result<Answered, String>);

pub(crate) struct Desk {
    host: Option<Arc<Host>>,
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
    /// The turns that are over.
    turns: u64,
}

impl Default for Desk {
    fn default() -> Self {
        let (done, answers) = mpsc::channel();
        Self {
            host: None,
            wake: None,
            done,
            answers,
            seat: Arc::default(),
            request: None,
            cache: Cache::default(),
            used: 0,
            tickets: 0,
            turns: 0,
        }
    }
}

impl Desk {
    pub(crate) fn open(&mut self, host: Arc<Host>, wake: Sender<Instant>) {
        self.host = Some(host);
        self.wake = Some(wake);
    }

    pub(crate) fn selected(&self) -> Option<Pin> {
        self.host.as_ref()?.reviewers.selected()
    }

    pub(crate) fn prepare(&self) {
        if let Some(host) = &self.host {
            host.prepare();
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

    pub(crate) fn keep(&mut self, key: [u8; 32], now: Instant, answer: Answer) {
        self.cache.put(key, now, answer);
    }

    /// Whether this reviewer's failure is to be told now.
    pub(crate) fn fails(&self, pin: &Pin) -> bool {
        self.host.as_ref().is_some_and(|host| host.fails(pin))
    }

    pub(crate) fn succeeds(&self, pin: &Pin) {
        if let Some(host) = &self.host {
            host.succeeds(pin);
        }
    }

    /// Finds the verdict on `question` among the turn's, or asks for one
    /// that is waited for until `left` from `now`. `busy` says another
    /// request of the session is being reviewed.
    pub(crate) fn consult(
        &mut self,
        pin: Pin,
        question: Question,
        now: Instant,
        left: Duration,
        busy: bool,
    ) -> Consulted {
        if let Some(answer) = self.cache.get(&question.key, now) {
            return Consulted::Kept(answer);
        }
        let Some(host) = &self.host else {
            return Consulted::Ask("No reviewer is available.");
        };
        if busy {
            return Consulted::Ask("Chord was already checking another command.");
        }
        if self.used >= PER_TURN {
            return Consulted::Ask(
                "This turn used its 20 command reviews. The rules decide until it ends.",
            );
        }
        if left.is_zero() {
            return Consulted::Ask("There was no time left to check this command.");
        }
        self.tickets += 1;
        let ticket = self.tickets;
        let cancel: Cancel = Arc::new(AtomicBool::new(false));
        let (done, wake) = (self.done.clone(), self.wake.clone());
        let start = Instant::now();
        let started = host.start(
            pin.clone(),
            question.input,
            start + left,
            Arc::clone(&cancel),
            Arc::clone(&self.seat),
            move |result| {
                if done.send((ticket, result)).is_ok() {
                    if let Some(wake) = wake {
                        let _ = wake.send(Instant::now());
                    }
                }
            },
        );
        if !started {
            return Consulted::Ask("The reviewer was busy with other sessions.");
        }
        self.used += 1;
        self.look_at(start + SHOW_AFTER);
        self.look_at(start + left);
        Consulted::Started(Box::new(Running {
            ticket,
            turn: self.turns,
            pin,
            key: question.key,
            since: now,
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
        state: Mutex<State>,
        moved: Condvar,
    }

    #[derive(Default)]
    struct State {
        asked: Vec<Value>,
        answers: HashMap<usize, Result<Response, AskUser>>,
        cancelled: HashSet<usize>,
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
        fn selected(&self) -> Option<Pin> {
            open(&self.pin).clone()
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
            Consulted::Kept(_) => panic!("kept"),
            Consulted::Ask(why) => panic!("{why}"),
        }
    }

    fn done(desk: &Desk) -> Done {
        desk.answers.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    #[test]
    fn an_account_has_two_places_and_gives_each_back() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let now = Instant::now();
        let (mut one, _w1) = desk(&host);
        let (mut two, _w2) = desk(&host);
        let (mut three, _w3) = desk(&host);
        let first = started(one.consult(pin("work"), question(1), now, LONG, false));
        let _second = started(two.consult(pin("work"), question(2), now, LONG, false));
        assert!(matches!(
            three.consult(pin("work"), question(3), now, LONG, false),
            Consulted::Ask(_)
        ));
        // Another account of the route has places of its own.
        let _other = started(three.consult(pin("personal"), question(3), now, LONG, false));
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
        started(three.consult(pin("work"), question(4), now, LONG, false));
    }

    #[test]
    fn a_session_waits_for_its_cancelled_review_to_be_gone() {
        let fake = Fake::pinned();
        let host = Host::new(fake.clone());
        let (mut desk, woken) = desk(&host);
        let now = Instant::now();
        let first = started(desk.consult(pin("work"), question(1), now, LONG, false));
        fake.asked(0);
        assert!(matches!(
            desk.consult(pin("work"), question(2), now, LONG, true),
            Consulted::Ask(_)
        ));
        drop(first);
        let second = started(desk.consult(pin("work"), question(2), now, LONG, false));
        fake.cancelled(0);
        fake.asked(1);
        fake.answer(1, "ask", "Unknown tool.");
        let late = done(&desk);
        assert!(!second.is(late.0) && late.1.is_err());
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
            let _running = started(desk.consult(pin("work"), question(n), now, LONG, false));
            fake.answer(n.into(), "ask", "Unknown.");
            let answered = done(&desk).1.unwrap();
            desk.keep([n; 32], now, answered.answer);
            while !open(&host.running).is_empty() {
                std::thread::yield_now();
            }
        }
        assert!(matches!(
            desk.consult(pin("work"), question(99), now, LONG, false),
            Consulted::Ask(why) if why.contains("20")
        ));
        assert!(matches!(
            desk.consult(pin("work"), question(3), now, LONG, true),
            Consulted::Kept(_)
        ));
        assert_eq!(fake.count(), 20);
        desk.turn_over();
        started(desk.consult(pin("work"), question(3), now, LONG, false));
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
                &*fake,
                &pin("work"),
                &json!({}),
                Instant::now() + LONG,
                Arc::default(),
            )
        };
        let good = json!({"verdict":"allow","reason":"Fine."});
        assert!(answer("small", good.clone()).is_ok());
        assert!(answer("large", good).is_err());
        assert!(answer("small", json!({"verdict":"allow"})).is_err());
        assert!(host.fails(&pin("work")));
        assert!(!host.fails(&pin("work")));
        assert!(host.fails(&pin("personal")));
        host.succeeds(&pin("work"));
        assert!(host.fails(&pin("work")));
    }
}
