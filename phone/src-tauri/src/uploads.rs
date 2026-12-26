//! Sends the sealed messages by the iPhone's own uploads, which go on while
//! the app is suspended or was ended by the system.
//!
//! iOS suspends an app seconds after it leaves the screen. What it goes on
//! with is an upload of a file it was given before, so each request that is
//! still to be made is given to it as soon as its message is sealed: the
//! deposit or the take-back, and the parts of images once the account has
//! named their addresses. None needs a key, a token or an unlocked phone.
//! While the app runs, the page asks the account as well. The account keeps
//! a message once however often it is left there.
//!
//! When the uploads are done, iOS wakes the app or starts it again. The
//! [`handover`](crate::handover) then goes on from the answers for a few
//! seconds, as Android's work does, and gives iOS what is left. What failed
//! is given again with a pause, which grows while the app's process lasts.
//! iOS has that next try before the app makes one of its own: it wakes the
//! app only for uploads it has, and may suspend it at any time.
//!
//! An upload is known by its [`Task`], since a request may be given to iOS
//! again under the same name while the end of the one before is still to be
//! told.
//!
//! iOS holds back an upload it is given while the app is off the screen, by a
//! minute or more. Parts given to it then are put by the app itself as well
//! while it is awake, and iOS has them for when the app is suspended before
//! they got there.
//!
//! An upload can't be called back for certain, so a message given to iOS
//! counts as one that may have left the phone, and is taken back in the
//! account.
//!
//! An app swiped away in the app switcher loses its uploads, and iOS starts
//! none of it again until it is opened. They are given again then, before
//! the app is unlocked.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chord_link::account_api::Api;
use chord_link::account_crypto::message::digest;
use chord_link::account_crypto::wire::{Id, Upload};
use chord_link::account_mail::Ready;
use chord_link::account_signin::http::{Cause, Failure, Http, Request, Response};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::bounded::Bounded;
use crate::handover::{name, named, Folder, Handed, Life, System};

/// The folder of the requests' bodies, among the sealed messages.
const BODIES: &str = "system";

/// How long one run goes on. iOS gives an app it woke about 30 seconds.
const RUN: Duration = Duration::from_secs(20);

/// The pause before a request that failed is made again, in seconds. It
/// doubles with each.
const BACKOFF: u64 = 30;
const LONGEST_BACKOFF: u64 = 60 * 60;

/// An upload for iOS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Start {
    /// What iOS keeps with the upload and tells of its end by.
    pub tag: String,
    pub url: String,
    pub method: &'static str,
    pub headers: BTreeMap<String, String>,
    pub file: PathBuf,
    /// How long iOS is to wait before it starts, in seconds.
    pub delay: u64,
}

/// iOS's uploads, each known by its tag.
pub trait Uploads: Send + Sync {
    /// Whether iOS has the upload now.
    fn start(&self, start: Start) -> bool;

    fn cancel(&self, tags: Vec<String>);

    /// Cancels every upload iOS has, whoever started it.
    fn cancel_all(&self);

    /// The app is done for now with what was told `until` then.
    fn rest(&self, until: Until);
}

/// The last of the wakes and of the times the app left the screen that were
/// told, by their numbers.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Until {
    pub wake: u64,
    pub left: u64,
}

/// How the app finds things as it starts.
#[derive(Debug, Default, Deserialize)]
pub struct Found {
    /// The tags of the uploads iOS has from before.
    pub tags: Vec<String>,
    /// The app is off the screen.
    pub behind: bool,
}

/// What iOS says of the uploads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Told {
    /// The upload `tag` ended, with the server's answer or without.
    Done {
        tag: String,
        #[serde(default)]
        status: Option<u16>,
        #[serde(default)]
        body: String,
        /// The address that was asked, and the one that answered. iOS
        /// follows redirects of such an upload without asking.
        #[serde(default)]
        asked: Option<String>,
        #[serde(default)]
        answered: Option<String>,
    },
    /// The app left the screen for the time numbered `left`, and runs for
    /// some seconds more.
    Left { left: u64 },
    /// The app is on its way to the screen.
    Came,
    /// iOS has told all it woke the app for the time numbered `wake`.
    Finished { wake: u64 },
}

#[derive(Default)]
struct Under {
    /// The uploads iOS has, by name.
    way: BTreeMap<String, Task>,
    /// An attempt before this one was given to iOS by an earlier process.
    born: u64,
    /// Those of them it was given while the app was off the screen.
    off: BTreeSet<String>,
    /// The app is off the screen.
    behind: bool,
    /// How the parts of messages ended that nobody has asked about yet.
    put: BTreeMap<Id, Vec<(u32, bool)>>,
    /// The messages whose parts someone waits for.
    waited: BTreeSet<Id>,
    /// How often a request was given again.
    again: BTreeMap<String, u32>,
}

/// The sealed messages on their way by iOS's uploads.
pub struct ByIphone {
    folder: Arc<Folder>,
    issuer: String,
    uploads: Arc<dyn Uploads>,
    answers: Mutex<Answers>,
    http: Arc<dyn Http>,
    /// Whether the phone is leaving its account.
    leaving: Box<dyn Fn() -> bool + Send + Sync>,
    now: Box<dyn Fn() -> u64 + Send + Sync>,
    under: Mutex<Under>,
    changed: Condvar,
    until: Mutex<Until>,
    /// Held while requests are given to iOS, and for the whole of a wipe.
    handing: Mutex<()>,
    kicks: OnceLock<Sender<Kick>>,
}

/// Why a run is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kick {
    /// The app started or left the screen, so all is given to iOS first.
    Give,
    /// iOS told something.
    Heard,
}

impl ByIphone {
    /// Sends what is sealed in `folder` to the account service at `issuer`.
    pub fn new(
        folder: Arc<Folder>,
        issuer: String,
        uploads: Arc<dyn Uploads>,
        found: Found,
        http: Arc<dyn Http>,
        leaving: impl Fn() -> bool + Send + Sync + 'static,
        now: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Arc<Self> {
        let born = attempt();
        let mut way = BTreeMap::new();
        let mut stray = vec![];
        for tag in found.tags {
            let Some(task) = Task::read(&tag) else {
                stray.push(tag);
                continue;
            };
            // Of two by one name the later one stays.
            match way.get(&task.name) {
                Some(Task { attempt, .. }) if *attempt > task.attempt => stray.push(tag),
                _ => {
                    let other = way.insert(task.name.clone(), task);
                    stray.extend(other.map(|other| other.tag()));
                }
            }
        }
        if !stray.is_empty() {
            uploads.cancel(stray);
        }
        let by = Arc::new(ByIphone {
            folder: Arc::clone(&folder),
            issuer,
            uploads,
            answers: Mutex::default(),
            http,
            leaving: Box::new(leaving),
            now: Box::new(now),
            under: Mutex::new(Under {
                way,
                born,
                behind: found.behind,
                ..Under::default()
            }),
            changed: Condvar::new(),
            until: Mutex::default(),
            handing: Mutex::default(),
            kicks: OnceLock::new(),
        });
        folder.send_by(by.clone());
        by
    }

    /// Runs on a thread of its own from here on, and at once.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub fn begin(self: &Arc<Self>) {
        let (kicks, due) = std::sync::mpsc::channel();
        let _ = kicks.send(Kick::Give);
        let _ = self.kicks.set(kicks);
        let by = Arc::clone(self);
        std::thread::spawn(move || by.runs(due));
    }

    fn runs(&self, due: Receiver<Kick>) {
        while let Ok(first) = due.recv() {
            let give = std::iter::once(first).chain(due.try_iter());
            // All of them count, so none is left out by a short circuit.
            let give = give.filter(|kick| *kick == Kick::Give).count() > 0;
            self.run(give);
        }
    }

    fn kick(&self, kick: Kick) {
        if let Some(kicks) = self.kicks.get() {
            let _ = kicks.send(kick);
        }
    }

    /// Goes on with what waits for some seconds. iOS has the next try of all
    /// of it before the app makes its own, and what is left after.
    pub fn run(&self, give: bool) {
        let until = *self.until.lock();
        self.hand(!give);
        // iOS can deliver the previous process's answers while it takes
        // the next uploads. Use those before spending the wake on a POST.
        let answers = std::mem::take(&mut *self.answers.lock());
        let ends = Instant::now() + RUN;
        let http = Heard {
            answers: Mutex::new(answers),
            http: Bounded {
                http: Arc::clone(&self.http),
                until: ends,
            },
        };
        if let Ok(api) = Api::without_sign_in(&self.issuer, http) {
            let api = api.asking_once();
            (self.folder).hand_over(&api, (self.now)(), ends, || (self.leaving)());
        }
        self.hand(true);
        self.uploads.rest(until);
    }

    /// What iOS says, in the order it says it.
    pub fn told(&self, told: Told) {
        match told {
            Told::Left { left } => {
                self.under.lock().behind = true;
                self.until.lock().left = left;
                self.kick(Kick::Give);
            }
            Told::Came => self.under.lock().behind = false,
            Told::Finished { wake } => {
                self.until.lock().wake = wake;
                self.kick(Kick::Heard);
            }
            Told::Done {
                tag,
                status,
                body,
                asked,
                answered,
            } => {
                // What another address says is no answer of the one asked.
                let here = asked.is_some() && asked == answered;
                if self.done(&tag, status.filter(|_| here), body) {
                    self.kick(Kick::Heard);
                }
            }
        }
    }

    /// Answers whether a run is to go on from it.
    fn done(&self, tag: &str, status: Option<u16>, body: String) -> bool {
        let Some(task) = Task::read(tag) else {
            return false;
        };
        let known = Name::read(&task.name);
        let mut under = self.under.lock();
        let held = under.way.get(&task.name);
        if held == Some(&task) {
            under.ended(&task.name);
        } else if task.attempt >= under.born || held.is_some_and(|held| held.asked != task.asked) {
            // It was left or replaced.
            return false;
        }
        let Some((id, Asks::Part(part))) = known else {
            // An answer without its body says nothing.
            if let Some(status) = status.filter(|_| !body.is_empty()) {
                let body = Zeroizing::new(body.into_bytes());
                let answer = Response { status, body };
                self.answers.lock().insert(task.asked, answer);
            }
            return true;
        };
        let there = status.is_some_and(|status| (200..300).contains(&status));
        under.put.entry(id).or_default().push((part, there));
        self.changed.notify_all();
        !under.waited.contains(&id) && !under.has_parts(&id)
    }

    /// The request that leaves the message in the account, or takes it back.
    fn request(&self, id: &Id, ready: &Ready, back: bool) -> Option<Request> {
        made(&self.issuer, |api| match back {
            true => drop(api.take_back_message(id, &ready.take_back)),
            false => drop(api.deposit_message(&ready.deposit)),
        })
    }

    /// Gives iOS all that waits, and has it leave the rest. What was given
    /// before stays unless it is to wait for longer now, and `again` has the
    /// others wait. Answers whether iOS has
    /// all of it.
    pub fn hand(&self, again: bool) -> bool {
        let _handing = self.handing.lock();
        if (self.leaving)() {
            self.keep_only(&BTreeSet::new());
            return true;
        }
        let with_parts = |id: &Id| self.under.lock().has_parts(id);
        let Ok(waits) = self.folder.to_hand((self.now)(), with_parts) else {
            return false;
        };
        let mut wanted = BTreeSet::new();
        let mut all = true;
        for handed in waits {
            let asks = if handed.back {
                Asks::Back
            } else {
                Asks::Deposit
            };
            let upload = Name::write(&handed.id, asks);
            all &= self.give(&handed, &upload, again);
            wanted.insert(upload);
        }
        self.keep_only(&wanted);
        all
    }

    fn give(&self, handed: &Handed, upload: &str, again: bool) -> bool {
        let now = (self.now)() / 1000;
        let backoff = {
            let mut under = self.under.lock();
            if !again {
                under.again.remove(upload);
            }
            let held = under.way.get(upload).map(|task| task.due);
            let stays = held.is_some_and(|due| match (handed.pause, again) {
                (0, true) => true,
                (0, false) => due <= now,
                (pause, true) => due + 1 >= now + pause,
                (pause, false) => due.abs_diff(now + pause) <= 1,
            });
            if stays {
                return true;
            }
            if !again || held.is_some() {
                0
            } else {
                let times = under.again.entry(upload.into()).or_default();
                *times += 1;
                (BACKOFF << (*times - 1).min(7)).min(LONGEST_BACKOFF)
            }
        };
        let Some(request) = self.request(&handed.id, &handed.ready, handed.back) else {
            return false;
        };
        let bodies = self.folder.path().join(BODIES);
        let file = bodies.join(upload);
        let body = request.body.as_ref().map_or(&[][..], |body| body);
        // The bytes are the same each time, so an upload that reads the file
        // meanwhile must not see it empty.
        if fs::read(&file).ok().as_deref() != Some(body) {
            let written = fs::create_dir_all(&bodies).and_then(|()| fs::write(&file, body));
            if written.is_err() {
                return false;
            }
        }
        self.start(upload, &request, file, backoff.max(handed.pause))
    }

    /// Gives iOS the request in place of the one it has by that name.
    fn start(&self, upload: &str, request: &Request, file: PathBuf, delay: u64) -> bool {
        let task = Task {
            name: upload.to_string(),
            attempt: attempt(),
            asked: key(request),
            due: (self.now)() / 1000 + delay,
        };
        let tag = task.tag();
        // It is under way before iOS can say that it ended.
        let before = {
            let mut under = self.under.lock();
            let was_off = under.off.contains(upload);
            if under.behind {
                under.off.insert(upload.to_string());
            } else {
                under.off.remove(upload);
            }
            let before = under.way.insert(upload.to_string(), task.clone());
            before.map(|before| (before, was_off))
        };
        let headers = request.headers.iter();
        let started = self.uploads.start(Start {
            tag,
            url: request.url.clone(),
            method: request.method.as_str(),
            headers: headers
                .map(|(name, value)| (name.clone(), value.to_string()))
                .collect(),
            file,
            delay,
        });
        if started {
            if let Some((before, _)) = before {
                self.uploads.cancel(vec![before.tag()]);
            }
            return true;
        }
        let mut under = self.under.lock();
        if under.way.get(upload) == Some(&task) {
            under.ended(upload);
            if let Some((before, was_off)) = before {
                if was_off {
                    under.off.insert(upload.to_string());
                }
                under.way.insert(upload.to_string(), before);
            }
        }
        false
    }

    /// Has iOS leave every request but those `wanted`, and the parts of
    /// messages that wait for nothing more. The caller holds `handing`.
    fn keep_only(&self, wanted: &BTreeSet<String>) {
        let waits: BTreeSet<Id> = match (self.leaving)() {
            true => BTreeSet::new(),
            false => self.folder.to_leave((self.now)()).into_iter().collect(),
        };
        let gone: Vec<String> = {
            let mut under = self.under.lock();
            let stays = |upload: &String| match Name::read(upload) {
                Some((id, Asks::Part(_))) => waits.contains(&id),
                _ => wanted.contains(upload),
            };
            under.put.retain(|id, _| waits.contains(id));
            under.again.retain(|upload, _| wanted.contains(upload));
            let gone = under.way.values().filter(|task| !stays(&task.name));
            let gone: Vec<_> = gone.map(Task::tag).collect();
            under.way.retain(|upload, _| stays(upload));
            under.off.retain(stays);
            gone
        };
        if !gone.is_empty() {
            self.changed.notify_all();
            self.uploads.cancel(gone);
        }
        let bodies = fs::read_dir(self.folder.path().join(BODIES));
        for file in bodies.into_iter().flatten().flatten() {
            if !wanted.contains(&*file.file_name().to_string_lossy()) {
                // One that stays goes the next time.
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

impl Under {
    /// Answers what iOS had by that name.
    fn ended(&mut self, upload: &str) -> Option<Task> {
        self.off.remove(upload);
        self.way.remove(upload)
    }

    fn has_parts(&self, id: &Id) -> bool {
        let named = self.way.keys().filter_map(|upload| Name::read(upload));
        let mut parts = named.filter(|(_, asks)| matches!(asks, Asks::Part(_)));
        parts.any(|(of, _)| of == *id)
    }
}

impl System for ByIphone {
    fn put(&self, id: &Id, part: u32, to: &Upload, bytes: &[u8], file: &Path, life: Life) -> bool {
        // A wipe ends the life first, and then waits for this.
        let _handing = self.handing.lock();
        if self.folder.life() != life {
            return false;
        }
        let upload = Name::write(id, Asks::Part(part));
        {
            let mut under = self.under.lock();
            if under.way.contains_key(&upload) {
                return true;
            }
            if let Some(put) = under.put.get_mut(id) {
                put.retain(|(one, _)| *one != part);
            }
        }
        let request = made(&self.issuer, |api| {
            let to = Upload {
                url: to.url.clone(),
                headers: to.headers.clone(),
                expires: to.expires,
            };
            drop(api.upload_part(to, bytes));
        });
        request.is_some_and(|request| self.start(&upload, &request, file.to_path_buf(), 0))
    }

    fn puts_off(&self, id: &Id, part: u32) -> bool {
        let upload = Name::write(id, Asks::Part(part));
        self.under.lock().off.contains(&upload)
    }

    fn leave(&self, id: &Id, part: u32) {
        let upload = Name::write(id, Asks::Part(part));
        let ended = self.under.lock().ended(&upload);
        if let Some(task) = ended {
            self.changed.notify_all();
            self.uploads.cancel(vec![task.tag()]);
        }
    }

    fn put_so_far(&self, id: &Id, wait: Duration) -> Option<Vec<(u32, bool)>> {
        let until = Instant::now() + wait;
        let mut under = self.under.lock();
        under.waited.insert(*id);
        let put = loop {
            if let Some(put) = under.put.remove(id).filter(|put| !put.is_empty()) {
                break Some(put);
            }
            if !under.has_parts(id) {
                break None;
            }
            if self.changed.wait_until(&mut under, until).timed_out() {
                break Some(vec![]);
            }
        };
        under.waited.remove(id);
        put
    }

    fn clear(&self, remove: &mut dyn FnMut()) {
        let _handing = self.handing.lock();
        {
            let mut under = self.under.lock();
            *under = Under {
                behind: under.behind,
                waited: std::mem::take(&mut under.waited),
                ..Under::default()
            };
            self.answers.lock().clear();
        }
        self.changed.notify_all();
        self.uploads.cancel_all();
        remove();
    }
}

/// One attempt of an upload, which iOS keeps with it while the app is closed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Task {
    name: String,
    attempt: u64,
    /// What it asks, see [`key`].
    asked: String,
    /// When iOS may start it, in seconds by the phone's clock.
    due: u64,
}

impl Task {
    fn tag(&self) -> String {
        let Task {
            name,
            attempt,
            asked,
            due,
        } = self;
        format!("{name} {attempt} {asked} {due}")
    }

    fn read(tag: &str) -> Option<Self> {
        let mut words = tag.split(' ');
        let task = Task {
            name: words.next()?.into(),
            attempt: words.next()?.parse().ok()?,
            asked: words.next()?.into(),
            due: words.next()?.parse().ok()?,
        };
        words.next().is_none().then_some(task)
    }
}

/// The number of a new attempt, higher than any before in this process and,
/// while the phone's clock is right, in earlier ones.
fn attempt() -> u64 {
    static LAST: Mutex<u64> = Mutex::new(0);
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = since.map_or(0, |since| since.as_nanos() as u64);
    let mut last = LAST.lock();
    *last = now.max(*last + 1);
    *last
}

/// What an upload asks for a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    Deposit,
    Back,
    Part(u32),
}

/// The name of an upload.
struct Name;

impl Name {
    fn write(id: &Id, asks: Asks) -> String {
        let id = name(id);
        match asks {
            Asks::Deposit => format!("{id}.deposit"),
            Asks::Back => format!("{id}.back"),
            Asks::Part(part) => format!("{id}.{part}"),
        }
    }

    fn read(upload: &str) -> Option<(Id, Asks)> {
        let (id, asks) = upload.split_once('.')?;
        let asks = match asks {
            "deposit" => Asks::Deposit,
            "back" => Asks::Back,
            part => Asks::Part(part.parse().ok()?),
        };
        Some((named(id)?, asks))
    }
}

/// The request `call` makes, which goes nowhere.
fn made(issuer: &str, call: impl FnOnce(&Api)) -> Option<Request> {
    #[derive(Default)]
    struct Made(Mutex<Option<Request>>);
    impl Http for Made {
        fn send(&self, request: &Request) -> Result<Response, Failure> {
            *self.0.lock() = Some(Request {
                method: request.method,
                url: request.url.clone(),
                headers: request.headers.clone(),
                body: request.body.clone(),
                limit: request.limit,
                timeout: request.timeout,
            });
            Err(Failure(Cause::not_connected("it is only made")))
        }
    }
    let made = Arc::new(Made::default());
    let api = Api::without_sign_in(issuer, Arc::clone(&made)).ok()?;
    call(&api.asking_once());
    let request = made.0.lock().take();
    request
}

/// What a request asks, as one word without what it says.
fn key(request: &Request) -> String {
    let body = request.body.as_ref().map_or(&[][..], |body| body);
    let asks = format!(
        "{} {} {:?}",
        request.method.as_str(),
        request.url,
        digest(body)
    );
    let mut key = String::new();
    for byte in digest(asks.as_bytes()).0 {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// What the account answered iOS, by the [`key`] of the request.
type Answers = BTreeMap<String, Response>;

/// Answers a request as the account answered iOS, once, and asks the account
/// any other.
struct Heard<H> {
    answers: Mutex<Answers>,
    http: H,
}

impl<H: Http> Http for Heard<H> {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let heard = self.answers.lock().remove(&key(request));
        match heard {
            Some(answer) => Ok(answer),
            None => self.http.send(request),
        }
    }
}
