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
//! is given again with a growing pause.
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
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use chord_link::account_api::Api;
use chord_link::account_crypto::message::digest;
use chord_link::account_crypto::wire::{Id, Upload};
use chord_link::account_mail::Ready;
use chord_link::account_signin::http::{Cause, Failure, Http, Request, Response};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::handover::{name, named, Folder, Handed, System};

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
    pub name: String,
    pub url: String,
    pub method: &'static str,
    pub headers: BTreeMap<String, String>,
    pub file: PathBuf,
    /// How long iOS is to wait before it starts, in seconds.
    pub delay: u64,
}

/// iOS's uploads. Each has a name, and there is one of a name at a time.
pub trait Uploads: Send + Sync {
    /// Whether iOS has the upload now. One of its name that is still to wait
    /// is replaced by one that is not.
    fn start(&self, start: Start) -> bool;

    fn cancel(&self, names: Vec<String>);

    /// The app is done for now with what iOS woke it for.
    fn rest(&self);
}

/// How the app finds things as it starts.
#[derive(Debug, Default, Deserialize)]
pub struct Found {
    /// The uploads iOS has from before.
    pub names: Vec<String>,
    /// The app is off the screen.
    pub behind: bool,
}

/// What iOS says of the uploads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Told {
    /// The upload `name` ended, with the server's answer or without.
    Done {
        name: String,
        #[serde(default)]
        status: Option<u16>,
        #[serde(default)]
        body: String,
    },
    /// The app left the screen, and runs for some seconds more.
    Left,
    /// The app is on its way to the screen.
    Came,
    /// iOS has told all it woke the app for.
    Finished,
}

#[derive(Default)]
struct Under {
    /// The uploads iOS has.
    way: BTreeSet<String>,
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
    answers: Arc<Answers>,
    http: Arc<dyn Http>,
    /// Whether the phone is leaving its account.
    leaving: Box<dyn Fn() -> bool + Send + Sync>,
    now: Box<dyn Fn() -> u64 + Send + Sync>,
    under: Mutex<Under>,
    changed: Condvar,
    /// Held while requests are given to iOS.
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
        let by = Arc::new(ByIphone {
            folder: Arc::clone(&folder),
            issuer,
            uploads,
            answers: Arc::default(),
            http,
            leaving: Box::new(leaving),
            now: Box::new(now),
            under: Mutex::new(Under {
                way: found.names.into_iter().collect(),
                behind: found.behind,
                ..Under::default()
            }),
            changed: Condvar::new(),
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

    /// Goes on with what waits for some seconds, and gives iOS what is left.
    pub fn run(&self, give: bool) {
        if give {
            self.hand(false);
        }
        let http = Heard {
            answers: Arc::clone(&self.answers),
            http: Arc::clone(&self.http),
        };
        if let Ok(api) = Api::without_sign_in(&self.issuer, http) {
            let until = Instant::now() + RUN;
            let api = api.asking_once();
            (self.folder).hand_over(&api, (self.now)(), until, || (self.leaving)());
        }
        // An answer is good for the run it came before.
        self.answers.0.lock().clear();
        self.hand(true);
        self.uploads.rest();
    }

    /// What iOS says, in the order it says it.
    pub fn told(&self, told: Told) {
        match told {
            Told::Left => {
                self.under.lock().behind = true;
                self.kick(Kick::Give);
            }
            Told::Came => self.under.lock().behind = false,
            Told::Finished => self.kick(Kick::Heard),
            Told::Done { name, status, body } => {
                if self.done(&name, status, body) {
                    self.kick(Kick::Heard);
                }
            }
        }
    }

    /// Answers whether a run is to go on from it.
    fn done(&self, upload: &str, status: Option<u16>, body: String) -> bool {
        let known = Name::read(upload);
        if let Some((id, Asks::Deposit | Asks::Back)) = &known {
            let back = matches!(known, Some((_, Asks::Back)));
            // An answer without its body says nothing.
            if let Some(status) = status.filter(|_| !body.is_empty()) {
                self.keep_answer(id, back, status, body);
            }
        }
        let mut under = self.under.lock();
        under.ended(upload);
        let Some((id, Asks::Part(part))) = known else {
            return true;
        };
        let there = status.is_some_and(|status| (200..300).contains(&status));
        under.put.entry(id).or_default().push((part, there));
        self.changed.notify_all();
        !under.waited.contains(&id) && !under.has_parts(&id)
    }

    fn keep_answer(&self, id: &Id, back: bool, status: u16, body: String) {
        let ready = self.folder.read(id).ok().flatten();
        let request = ready.and_then(|ready| self.request(id, &ready, back));
        if let Some(request) = request {
            let body = Zeroizing::new(body.into_bytes());
            let answer = Response { status, body };
            self.answers.0.lock().insert(key(&request), answer);
        }
    }

    /// The request that leaves the message in the account, or takes it back.
    fn request(&self, id: &Id, ready: &Ready, back: bool) -> Option<Request> {
        made(&self.issuer, |api| match back {
            true => drop(api.take_back_message(id, &ready.take_back)),
            false => drop(api.deposit_message(&ready.deposit)),
        })
    }

    /// Gives iOS all that waits, and has it leave the rest. What was given
    /// before stays, and `again` has the others wait. Answers whether iOS has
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
        let backoff = {
            let mut under = self.under.lock();
            if !again {
                under.again.remove(upload);
                0
            } else if under.way.contains(upload) {
                return true;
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

    fn start(&self, upload: &str, request: &Request, file: PathBuf, delay: u64) -> bool {
        // It is under way before iOS can say that it ended.
        let new = {
            let mut under = self.under.lock();
            let new = under.way.insert(upload.to_string());
            if new && under.behind {
                under.off.insert(upload.to_string());
            }
            new
        };
        let headers = request.headers.iter();
        let started = self.uploads.start(Start {
            name: upload.to_string(),
            url: request.url.clone(),
            method: request.method.as_str(),
            headers: headers
                .map(|(name, value)| (name.clone(), value.to_string()))
                .collect(),
            file,
            delay,
        });
        if !started && new {
            self.under.lock().ended(upload);
        }
        started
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
            let gone = under.way.iter().filter(|upload| !stays(upload));
            let gone: Vec<_> = gone.cloned().collect();
            under.way.retain(stays);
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
    /// Answers whether iOS had it.
    fn ended(&mut self, upload: &str) -> bool {
        self.off.remove(upload);
        self.way.remove(upload)
    }

    fn has_parts(&self, id: &Id) -> bool {
        let named = self.way.iter().filter_map(|upload| Name::read(upload));
        let mut parts = named.filter(|(_, asks)| matches!(asks, Asks::Part(_)));
        parts.any(|(of, _)| of == *id)
    }
}

impl System for ByIphone {
    fn put(&self, id: &Id, part: u32, to: &Upload, bytes: &[u8], file: &Path) -> bool {
        let upload = Name::write(id, Asks::Part(part));
        {
            let mut under = self.under.lock();
            if under.way.contains(&upload) {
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
        if self.under.lock().ended(&upload) {
            self.changed.notify_all();
            self.uploads.cancel(vec![upload]);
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

    fn clear(&self) {
        let _handing = self.handing.lock();
        let gone = {
            let mut under = self.under.lock();
            under.put.clear();
            under.again.clear();
            under.off.clear();
            std::mem::take(&mut under.way)
        };
        self.answers.0.lock().clear();
        self.changed.notify_all();
        if !gone.is_empty() {
            self.uploads.cancel(gone.into_iter().collect());
        }
    }
}

/// What an upload asks for a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    Deposit,
    Back,
    Part(u32),
}

/// The name of an upload, which iOS keeps with it while the app is closed.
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

/// What the account answered iOS, by what it was asked.
#[derive(Default)]
struct Answers(Mutex<BTreeMap<String, Response>>);

fn key(request: &Request) -> String {
    let body = request.body.as_ref().map_or(&[][..], |body| body);
    format!("{} {:?}", request.url, digest(body))
}

/// Answers a request as the account answered iOS, once, and asks the account
/// any other.
struct Heard {
    answers: Arc<Answers>,
    http: Arc<dyn Http>,
}

impl Http for Heard {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let heard = self.answers.0.lock().remove(&key(request));
        match heard {
            Some(answer) => Ok(answer),
            None => self.http.send(request),
        }
    }
}
