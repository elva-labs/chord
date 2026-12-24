//! Hands the sealed messages of this phone over to the account, for the app
//! and for the work its system runs while the app is closed.
//!
//! What leaves is what lies in the folder: a request sealed and signed as
//! its message was written. Nothing here opens or seals one, and nothing
//! asks for a token, a key or an open app.
//!
//! Beside each message lies its [`Mark`]: whether the account may have it,
//! whether the user asked for it back, and what the account last said of it.
//! The first mark is on the disk before the message is, and each later one
//! before the request it speaks of leaves. So whoever comes next, in this
//! process or a later one, goes on from there, and a message no request left
//! for is taken back without asking the account. A request that found no
//! connection never left, and is marked so again. One whose mark is missing or
//! does not read whole may be in the account. What the account said only goes
//! on, never back.
//!
//! The images of a message are sealed in parts, each in a file of its own
//! that is on the disk before the message is. The account answers a deposit
//! with an address for each part it lacks. Those are put there one by one,
//! and the same deposit again says what is still missing, so an upload that
//! was cut off goes on from the first part that did not get there. A message
//! with a part that does not read here is taken back in the account, since a
//! part that was cut off may still arrive there.
//!
//! On an iPhone the system sends files by itself while the app is closed, see
//! [`System`]. A message it was given may have left at any time, so that is
//! in its mark before the system gets it.
//!
//! The folder goes when the phone leaves its account, and the next account's
//! messages lie in one at the same place. Each has a life of its own, which
//! ends before its files go. An answer that comes after that is dropped, and
//! nothing more of the messages is asked.
//!
//! Where the account names a time to wait, nothing of the kind it limits is
//! asked before that, by the app or by the system's work.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime};

use chord_link::account_api::{Api, Error};
use chord_link::account_crypto::message::digest;
use chord_link::account_crypto::wire::{Id, Message, MessageState, Upload, MESSAGE_SECONDS};
use chord_link::account_mail::Ready;
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};

/// What the phone last heard of the account's mailbox. Without it, the
/// mailbox is off until the account is asked again.
pub const KNOWN: &str = "known";
/// What the user was told of messages that were not sent.
const TOLD: &str = "told";
const PARTIAL: &str = "partial";
/// What the name of a message's mark ends in.
const MARK: &str = ".mark";
/// What the name of a part ends in, after the message's and its number.
const PART: &str = ".part";
/// Until when the account is asked nothing of a kind it limits.
const PAUSE: &str = "pause";

/// The longest the account is not asked for, in seconds. Its limits are by
/// the hour, and the phone's clock may be set back meanwhile.
const LONGEST_PAUSE: u64 = 60 * 60;

/// How often one try puts the parts the account lacks. A part it says it
/// lacks right after it was put there is one it could not take.
const ROUNDS: usize = 3;

/// How long after it was written a message is still kept here, by its
/// sealed file alone where the page lost its words. That is well over how
/// long it may wait to be sent, so that the words can be read again.
const KEPT: Duration = Duration::from_secs(35 * 24 * 60 * 60);

/// How long one try waits for another of the same message, from the page or
/// from the system's work.
const TURN: Duration = Duration::from_secs(60);

/// How often a try that waits for the system looks whether it is to end.
const LOOK: Duration = Duration::from_secs(1);

/// How long the page's try waits for the system to put one more part to its
/// address. That is well over what a part takes on a poor mobile link.
const QUIET: Duration = Duration::from_secs(150);

/// How a message stands, or why the account did not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stood {
    Waiting,
    Taken,
    TakenBack,
    Refused,
    Expired,
    /// The computer is no longer in the account, which never had the
    /// message.
    ComputerGone,
    /// The computer is no longer in the account, which may have had the
    /// message, so the computer may have collected it before.
    ComputerGoneUnsure,
    /// The message cannot be left in the account: it takes none, or not
    /// this one.
    Unfit,
    /// An image of it can't be read, so it goes nowhere.
    Unreadable,
    /// The account was not reached.
    Offline,
    /// The account answered that it cannot now, or the message can't be
    /// read here now.
    Busy,
}

impl Stood {
    /// Whether the account answered.
    fn said(self) -> bool {
        !matches!(self, Stood::Offline | Stood::Busy)
    }

    /// Whether the account gives the message to no computer from now on.
    fn ended(self) -> bool {
        matches!(
            self,
            Stood::TakenBack
                | Stood::Refused
                | Stood::Expired
                | Stood::ComputerGone
                | Stood::ComputerGoneUnsure
                | Stood::Unreadable
        )
    }

    /// Whether that is for a reason only this phone knows.
    pub fn ended_here(self) -> bool {
        matches!(self, Stood::ComputerGone | Stood::Unreadable)
    }

    /// The same of a message the account may have had before it was asked.
    fn had_before(self) -> Stood {
        match self {
            Stood::ComputerGone => Stood::ComputerGoneUnsure,
            _ => self,
        }
    }

    /// What is known once the account said this after `before`.
    fn after(self, before: Option<Stood>) -> Stood {
        match before {
            Some(before) if before.ended() => before,
            Some(Stood::Taken) if self == Stood::Waiting => Stood::Taken,
            _ => self,
        }
    }
}

impl From<MessageState> for Stood {
    fn from(state: MessageState) -> Self {
        match state {
            MessageState::Waiting => Stood::Waiting,
            MessageState::Taken => Stood::Taken,
            MessageState::TakenBack => Stood::TakenBack,
            MessageState::Refused => Stood::Refused,
            MessageState::Expired => Stood::Expired,
            // Its parts are not all there.
            MessageState::Arriving | MessageState::Unknown => Stood::Busy,
        }
    }
}

impl From<&Error> for Stood {
    fn from(error: &Error) -> Self {
        match error {
            Error::Unreachable(_) => Stood::Offline,
            Error::RecipientGone => Stood::ComputerGone,
            Error::NotFound
            | Error::BadRequest
            | Error::Unauthorized
            | Error::DeviceRemoved
            | Error::DeviceRequired
            | Error::TooLarge
            | Error::UpgradeRequired { .. }
            | Error::NotSent(_) => Stood::Unfit,
            _ => Stood::Busy,
        }
    }
}

/// What the file of a message says besides the request.
#[derive(Default, Serialize, Deserialize)]
pub struct Beside {
    /// The message its words were in before.
    pub was: Option<Id>,
    /// The message written before it to the same session.
    pub after: Option<Id>,
    /// It is an answer to a request, which waits for no message and holds
    /// none up: an agent goes on once it is answered.
    #[serde(default)]
    pub answer: bool,
    /// What the phone's clock was behind the account's as the message was
    /// sealed, in seconds. The time it was signed with counts it in, and
    /// the system's work has no other way to know it.
    #[serde(default)]
    pub clock: i64,
    /// How many parts each of its images is in.
    #[serde(default)]
    pub images: Vec<u32>,
}

/// Until when the account is asked for no deposit and for no take-back, in
/// seconds by the phone's clock.
#[derive(Default, Serialize, Deserialize)]
struct Pause {
    #[serde(default)]
    deposits: u64,
    #[serde(default)]
    backs: u64,
}

/// How far the images of a message got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Sent {
    /// Those the account has.
    pub sent: usize,
    pub of: usize,
}

/// The phone's time, going on from when it was handed in.
#[derive(Clone, Copy)]
struct Clock {
    /// In milliseconds.
    started: u64,
    at: SystemTime,
}

impl Clock {
    fn from(started: u64) -> Self {
        Clock {
            started,
            at: SystemTime::now(),
        }
    }

    /// The time now, in seconds. The system's clock counts on while the phone
    /// sleeps.
    fn now(&self) -> u64 {
        let since = self.at.elapsed().unwrap_or_default();
        self.started.saturating_add(since.as_millis() as u64) / 1000
    }
}

/// What one try of a message has: the account, the time and when to end.
struct Try<'a> {
    api: &'a Api,
    clock: Clock,
    /// That of the folder as the try began.
    life: Life,
    /// Whether it is to end, asked before each part.
    stopped: &'a mut dyn FnMut() -> bool,
}

/// What is known of a message. One that lacks any of these is not read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    /// The account may have it.
    tried: bool,
    /// The system was given the request, and sends it whenever it can.
    #[serde(default)]
    handed: bool,
    /// The user asked for it back, so it is left in the account no more.
    back: bool,
    /// The account answered that.
    told_back: bool,
    /// What the account last said.
    #[serde(deserialize_with = "Option::deserialize")]
    state: Option<Stood>,
}

impl Mark {
    /// Of a message that may have left the phone.
    fn may_have_left() -> Self {
        Mark {
            tried: true,
            ..Mark::default()
        }
    }

    /// Whether the account is still to be asked something of the message.
    fn waits(&self) -> bool {
        match self.back {
            true => !self.told_back && !self.state.is_some_and(Stood::ended),
            false => self.state.is_none(),
        }
    }

    /// Whether those written after the message wait for it: it is not in the
    /// account, and may get to the computer by the direct way alone.
    fn holds_up(&self) -> bool {
        !self.back && matches!(self.state, None | Some(Stood::Unfit))
    }
}

/// A message the account is still to be asked something of.
struct Waits {
    id: Id,
    to: Id,
    /// It is to be taken back.
    back: bool,
    /// It is an answer, see [`Beside::answer`].
    answer: bool,
}

/// The time the folder holds the messages of one account. No two are alike in
/// a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Life(u64);

impl Life {
    fn new() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Life(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

/// A system that sends files by itself, also while the app is closed.
pub trait System: Send + Sync {
    /// Gives the system the part in `file` to put to the address `to`, unless
    /// it has that part already or the folder's `life` is over. Answers
    /// whether it has it now.
    fn put(&self, id: &Id, part: u32, to: &Upload, bytes: &[u8], file: &Path, life: Life) -> bool;

    /// Whether the system waits before it puts a part it has. The app puts
    /// that one itself as well, and the system's goes on where the app ends.
    fn puts_off(&self, id: &Id, part: u32) -> bool;

    /// Has the system leave a part, which the app saw to itself.
    fn leave(&self, id: &Id, part: u32);

    /// Waits for `wait` at most until parts of the message have an answer.
    /// Answers which got there and which did not, or nothing where the system
    /// has none of its parts any more.
    fn put_so_far(&self, id: &Id, wait: Duration) -> Option<Vec<(u32, bool)>>;

    /// Has the system send nothing more, and then has the files go by
    /// `remove`. The system is given nothing until that is done.
    fn clear(&self, remove: &mut dyn FnMut());
}

/// What the system is to ask of the account by itself.
#[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
pub struct Handed {
    pub id: Id,
    pub ready: Ready,
    /// To take the message back, and not to hold it.
    pub back: bool,
    /// How long the account said to wait, in seconds.
    pub pause: u64,
}

/// The folder the sealed messages lie in. The app and the system's work
/// share one for each path, as they share a process.
pub struct Folder {
    path: PathBuf,
    /// Held while files are read and written, never while the account is
    /// asked.
    files: Mutex<()>,
    /// Written under `files`.
    life: Mutex<Life>,
    /// Held for a message while it is left in the account.
    leaving: Mutex<BTreeMap<Id, Arc<Mutex<()>>>>,
    /// The numbers of the parts the account lacks of each message that is
    /// being left there.
    missing: Mutex<BTreeMap<Id, BTreeSet<u32>>>,
    /// Held while what the user was told is read and changed.
    telling: Mutex<crate::not_sent::Asked>,
    /// Puts the parts to their addresses, where the system does that.
    system: OnceLock<Arc<dyn System>>,
}

static FOLDERS: Mutex<BTreeMap<PathBuf, Weak<Folder>>> = Mutex::new(BTreeMap::new());

impl Folder {
    pub fn at(path: &Path) -> Arc<Folder> {
        let mut folders = FOLDERS.lock();
        folders.retain(|_, folder| folder.strong_count() > 0);
        if let Some(folder) = folders.get(path).and_then(Weak::upgrade) {
            return folder;
        }
        let folder = Arc::new(Folder {
            path: path.to_path_buf(),
            files: Mutex::default(),
            life: Mutex::new(Life::new()),
            leaving: Mutex::default(),
            missing: Mutex::default(),
            telling: Mutex::default(),
            system: OnceLock::new(),
        });
        folders.insert(path.to_path_buf(), Arc::downgrade(&folder));
        folder
    }

    /// Has `system` put the parts to their addresses from here on. A second
    /// is ignored.
    #[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
    pub fn send_by(&self, system: Arc<dyn System>) {
        let _ = self.system.set(system);
    }

    #[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Deletes the folder and all in it.
    pub fn clear(&self) -> io::Result<()> {
        {
            let _files = self.files.lock();
            *self.life.lock() = Life::new();
        }
        let mut gone = Ok(());
        let mut remove = || {
            let _files = self.files.lock();
            gone = fs::remove_dir_all(&self.path);
        };
        match self.system.get() {
            Some(system) => system.clear(&mut remove),
            None => remove(),
        }
        match gone {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// The life the folder is in now.
    pub fn life(&self) -> Life {
        *self.life.lock()
    }

    /// The hold on the files while `life` lasts, or nothing once it is over.
    /// It lasts for as long as the hold does.
    pub fn within(&self, life: Life) -> Option<MutexGuard<'_, ()>> {
        let files = self.files.lock();
        (self.life() == life).then_some(files)
    }

    pub fn known(&self) -> Option<Vec<u8>> {
        fs::read(self.path.join(KNOWN)).ok()
    }

    /// Keeps what was heard in `life`, and nothing once that is over.
    pub fn keep_known(&self, known: &[u8], life: Life) -> io::Result<()> {
        let Some(_files) = self.within(life) else {
            return Ok(());
        };
        fs::create_dir_all(&self.path)?;
        self.put(KNOWN, known)
    }

    pub fn told(&self) -> Option<Vec<u8>> {
        fs::read(self.path.join(TOLD)).ok()
    }

    /// Keeps what was told in `life`. The caller holds [`Folder::telling`].
    pub fn keep_told(&self, told: &[u8], life: Life) -> io::Result<()> {
        let Some(_files) = self.within(life) else {
            return Err(io::Error::other("the phone left the account"));
        };
        fs::create_dir_all(&self.path)?;
        self.put(TOLD, told)
    }

    pub fn telling(&self) -> parking_lot::MutexGuard<'_, crate::not_sent::Asked> {
        self.telling.lock()
    }

    /// Whether a message ended for a reason that only this phone knows.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn ended_here(&self) -> bool {
        let ended = |id: &Id| self.stood(id).is_some_and(Stood::ended_here);
        self.sealed().iter().any(ended)
    }

    /// Whether the account may have the message, where it is sealed here.
    pub fn may_have_left(&self, id: &Id) -> Option<bool> {
        self.has(id).then(|| self.mark(id).tried)
    }

    /// Whole or not at all, whenever the process ends. The caller holds
    /// `files`.
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        step();
        let partial = self.path.join(PARTIAL);
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        step();
        fs::rename(&partial, self.path.join(name))?;
        #[cfg(unix)]
        fs::File::open(&self.path)?.sync_all()?;
        step();
        Ok(())
    }

    /// Keeps the message `id` as it was sealed, with the parts its images
    /// are in.
    pub fn seal(
        &self,
        id: &Id,
        ready: &Ready,
        parts: &[Vec<u8>],
        beside: &Beside,
    ) -> io::Result<()> {
        #[derive(Serialize)]
        struct Kept<'a> {
            #[serde(flatten)]
            ready: &'a Ready,
            #[serde(flatten)]
            beside: &'a Beside,
        }
        let kept = serde_json::to_vec(&Kept { ready, beside })?;
        let _files = self.files.lock();
        fs::create_dir_all(&self.path)?;
        // One here that does not read may have left.
        let mark = match self.has(id) {
            true => Mark::may_have_left(),
            false => Mark::default(),
        };
        self.keep(id, &mark)?;
        for (part, number) in parts.iter().zip(1..) {
            self.put(&part_name(id, number), part)?;
        }
        self.put(&name(id), &kept)
    }

    /// The part `number` of the message, or nothing where it is not here as
    /// it was sealed. An error is one of reading it, which may work later.
    fn part(&self, id: &Id, ready: &Ready, number: u32) -> io::Result<Option<Vec<u8>>> {
        let at = (number as usize).checked_sub(1);
        let signed = at.and_then(|at| ready.deposit.parts.get(at));
        let part = match fs::read(self.path.join(part_name(id, number))) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            part => part.ok(),
        };
        Ok(part.filter(|part| signed == Some(&digest(part))))
    }

    /// All parts of the message, or nothing where one is not here as it was
    /// sealed.
    pub fn parts(&self, id: &Id, ready: &Ready) -> io::Result<Option<Vec<Vec<u8>>>> {
        let numbers = (1..).zip(&ready.deposit.parts).map(|(number, _)| number);
        numbers.map(|number| self.part(id, ready, number)).collect()
    }

    /// How far the images of the message got, while it is being left in the
    /// account and that has answered.
    pub fn sent(&self, id: &Id) -> Option<Sent> {
        let missing = self.missing.lock().get(id).cloned()?;
        let images = self.beside(id).images;
        let mut first = 1;
        let sent = images.iter().filter(|parts| {
            let own = first..first + **parts;
            first = own.end;
            missing.range(own).next().is_none()
        });
        Some(Sent {
            sent: sent.count(),
            of: images.len(),
        })
    }

    /// The message as it was sealed, or nothing where it is not here. An
    /// error is one of reading it, which may work later.
    pub fn read(&self, id: &Id) -> io::Result<Option<Ready>> {
        let kept = self.bytes(id)?;
        Ok(kept.and_then(|kept| serde_json::from_slice(&kept).ok()))
    }

    /// The message the words of `id` were in before.
    pub fn was(&self, id: &Id) -> Option<Id> {
        self.beside(id).was
    }

    fn beside(&self, id: &Id) -> Beside {
        let kept = self.bytes(id).ok().flatten();
        kept.and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default()
    }

    /// How long ago the message was written, in seconds. `now` is the phone's
    /// time in milliseconds.
    fn age(&self, id: &Id, ready: &Ready, now: u64) -> u64 {
        let now = (now / 1000).saturating_add_signed(self.beside(id).clock);
        now.saturating_sub(ready.deposit.written)
    }

    /// Whether the message waited too long to be sent. No computer takes it
    /// any more, and the account keeps none that old.
    fn too_old(&self, id: &Id, ready: &Ready, now: u64) -> bool {
        self.age(id, ready, now) >= MESSAGE_SECONDS
    }

    /// Whether not even the words of the message are kept any more.
    pub fn forgotten(&self, id: &Id, ready: &Ready, now: u64) -> bool {
        self.age(id, ready, now) > KEPT.as_secs()
    }

    fn bytes(&self, id: &Id) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path.join(name(id))) {
            Ok(kept) => Ok(Some(kept)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn has(&self, id: &Id) -> bool {
        self.path.join(name(id)).exists()
    }

    /// Whether the message was ever sealed here, as far as the disk can
    /// tell: its file or its mark is there, or can't be looked for.
    pub fn sealed_once(&self, id: &Id) -> bool {
        let _files = self.files.lock();
        [name(id), mark_name(id)]
            .iter()
            .any(|file| self.path.join(file).try_exists().unwrap_or(true))
    }

    /// What is known of the message.
    fn mark(&self, id: &Id) -> Mark {
        let kept = fs::read(self.path.join(mark_name(id))).ok();
        kept.and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_else(Mark::may_have_left)
    }

    /// The caller holds `files`.
    fn keep(&self, id: &Id, mark: &Mark) -> io::Result<()> {
        self.put(
            &mark_name(id),
            serde_json::json!(mark).to_string().as_bytes(),
        )
    }

    /// The messages sealed here.
    pub fn sealed(&self) -> Vec<Id> {
        let files = fs::read_dir(&self.path).into_iter().flatten().flatten();
        files
            .filter_map(|file| named(&file.file_name().to_string_lossy()))
            .collect()
    }

    /// Deletes what a process that ended left half done: a file not written
    /// to its end, and the marks and the parts whose messages are not here.
    pub fn tidy(&self) {
        let _files = self.files.lock();
        // One that stays goes the next time, or is written over.
        let _ = remove(&self.path.join(PARTIAL));
        let files = fs::read_dir(&self.path).into_iter().flatten().flatten();
        for file in files {
            let of = file.file_name();
            let of = of.to_string_lossy();
            let of = of.strip_suffix(MARK).and_then(named).or(part_of(&of));
            if of.is_some_and(|id| !self.has(&id)) {
                // One that stays goes the next time.
                let _ = remove(&file.path());
            }
        }
    }

    /// Forgets the messages `gone`.
    pub fn forget<'a>(&self, gone: impl IntoIterator<Item = &'a Id>) {
        let _files = self.files.lock();
        let mut forgotten = BTreeSet::new();
        for id in gone {
            step();
            // One that stays is forgotten the next time. The mark goes last:
            // without it the message would be left in the account again.
            if remove(&self.path.join(name(id))).is_ok() {
                step();
                forgotten.insert(*id);
            }
        }
        if forgotten.is_empty() {
            return;
        }
        let files = fs::read_dir(&self.path).into_iter().flatten().flatten();
        for file in files {
            let of = part_of(&file.file_name().to_string_lossy());
            if of.is_some_and(|id| forgotten.contains(&id)) {
                // One that stays goes as the app opens.
                let _ = remove(&file.path());
                step();
            }
        }
        for id in &forgotten {
            let _ = remove(&self.path.join(mark_name(id)));
        }
    }

    fn pause(&self) -> Pause {
        let kept = fs::read(self.path.join(PAUSE)).ok();
        kept.and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default()
    }

    /// Whether the account named a time to wait that is not over at `now`.
    fn paused(&self, of_back: bool, now: u64) -> bool {
        self.pause_left(of_back, now) > 0
    }

    /// How much of that time is left, in seconds.
    fn pause_left(&self, of_back: bool, now: u64) -> u64 {
        let Pause { deposits, backs } = self.pause();
        let until = if of_back { backs } else { deposits };
        let left = until.saturating_sub(now);
        if left > LONGEST_PAUSE {
            return 0;
        }
        left
    }

    /// Keeps how long the account said to wait, where it did. That counts from
    /// now, as the answer came.
    fn pauses(&self, answer: &Result<Message, Error>, of_back: bool, by: &Try) {
        let Err(Error::RateLimited {
            retry_after: Some(after),
        }) = answer
        else {
            return;
        };
        let until = by.clock.now() + after.as_secs().min(LONGEST_PAUSE);
        let Some(_files) = self.within(by.life) else {
            return;
        };
        let mut pause = self.pause();
        match of_back {
            true => pause.backs = until,
            false => pause.deposits = until,
        }
        // Not kept, the account says it again.
        let _ = self.put(PAUSE, serde_json::json!(pause).to_string().as_bytes());
    }

    /// What the account said of the message, as far as is known here.
    pub fn stood(&self, id: &Id) -> Option<Stood> {
        self.has(id).then(|| self.mark(id).state).flatten()
    }

    /// Keeps what the account said, and answers what is known from now on.
    /// Nothing is kept of a message that is not here any more.
    fn heard(&self, id: &Id, said: Stood, of_back: bool, life: Life) -> Stood {
        let Some(_files) = self.within(life) else {
            return said;
        };
        if !self.has(id) {
            return said;
        }
        let mut mark = self.mark(id);
        if !said.said() {
            // The account may have it from before.
            return mark.state.filter(|_| !of_back).unwrap_or(said);
        }
        let state = said.after(mark.state);
        let kept = mark.clone();
        match of_back {
            // One the account takes no word of stands as it did.
            true if said == Stood::Unfit => mark.told_back = true,
            true => {
                mark.told_back = said != Stood::Waiting;
                mark.state = Some(state);
            }
            false => mark.state = Some(state),
        }
        if mark != kept {
            // Not kept, the account is asked again.
            let _ = self.keep(id, &mark);
        }
        match of_back {
            true => said,
            false => state,
        }
    }

    /// Leaves the message in the account, or takes it back there where the
    /// user asked for that. Another try of the same message is waited for
    /// until `until`, and its answer counts for this one.
    fn leave(&self, id: &Id, by: &mut Try, until: Instant) -> Stood {
        let known = self.stood(id);
        let one = Arc::clone(self.leaving.lock().entry(*id).or_default());
        let left = {
            let turn = one.try_lock_until(until);
            turn.map(|_turn| {
                let stood = self.leave_now(id, by, known);
                self.missing.lock().remove(id);
                stood
            })
        };
        let mut leaving = self.leaving.lock();
        drop(one);
        if (leaving.get(id)).is_some_and(|one| Arc::strong_count(one) == 1) {
            leaving.remove(id);
        }
        left.unwrap_or(Stood::Busy)
    }

    fn leave_now(&self, id: &Id, by: &mut Try, known: Option<Stood>) -> Stood {
        let ready = match self.read(id) {
            Err(_) => return Stood::Busy,
            Ok(None) => return Stood::Unfit,
            Ok(Some(ready)) => ready,
        };
        let (back, first) = {
            let Some(_files) = self.within(by.life) else {
                return Stood::Unfit;
            };
            if !self.has(id) {
                return Stood::Unfit;
            }
            let mut mark = self.mark(id);
            let first = !mark.tried;
            if let Some(state) = mark.state {
                if state.ended() || mark.state != known {
                    return state;
                }
            }
            if !mark.back && self.paused(false, by.clock.now()) {
                return Stood::Busy;
            }
            if !mark.back && !mark.tried {
                mark.tried = true;
                // Taken back later, it would seem never to have left.
                if self.keep(id, &mark).is_err() {
                    return Stood::Busy;
                }
            }
            (mark.back, first)
        };
        if back {
            return self.ask_back(id, &ready, by);
        }
        let mut answer = self.ask_for(id, &ready, by);
        if matches!(&answer, Err(Error::Unreachable(cause)) if first && !cause.may_have_left()) {
            self.never_left(id, by.life);
        }
        let mut had = !first;
        for _ in 0..ROUNDS {
            match &mut answer {
                Ok(held) if held.state == MessageState::Arriving && !held.uploads.is_empty() => {
                    had = true;
                    if let Some(stood) = self.upload(id, &ready, held, by) {
                        return stood;
                    }
                }
                _ => break,
            }
            answer = self.ask_for(id, &ready, by);
        }
        let mut said = stood(answer.map(|held| held.state));
        if had {
            said = said.had_before();
        }
        // Taken back for that by a process that ended before it kept it.
        if said == Stood::TakenBack && matches!(self.parts(id, &ready), Ok(None)) {
            said = Stood::Unreadable;
        }
        self.heard(id, said, false, by.life)
    }

    /// Makes `call` of the account for the message while the folder's life
    /// lasts, and answers what the account said of that very message.
    fn ask(
        &self,
        id: &Id,
        ready: &Ready,
        of_back: bool,
        by: &Try,
        call: impl FnOnce(&Api) -> Result<Message, Error>,
    ) -> Result<Message, Error> {
        if self.within(by.life).is_none() {
            return Err(Error::SessionChanged);
        }
        step();
        let answer = call(by.api).and_then(|held| {
            let of = &ready.deposit;
            let same =
                (held.id, held.from, held.to, held.written) == (*id, of.from, of.to, of.written);
            match same {
                true => Ok(held),
                false => Err(Error::Invalid("the message is another")),
            }
        });
        step();
        self.pauses(&answer, of_back, by);
        answer
    }

    /// Asks the account to hold the message, or what it lacks of it.
    fn ask_for(&self, id: &Id, ready: &Ready, by: &Try) -> Result<Message, Error> {
        let answer = self.ask(id, ready, false, by, |api| {
            api.deposit_message(&ready.deposit)
        });
        let Some(_files) = self.within(by.life) else {
            return answer;
        };
        if matches!(answer, Err(Error::NotFound)) {
            let _ = remove(&self.path.join(KNOWN));
        }
        if let Ok(held) = &answer {
            if !ready.deposit.parts.is_empty() {
                let missing = held.uploads.iter().map(|upload| upload.part).collect();
                self.missing.lock().insert(*id, missing);
            }
        }
        answer
    }

    /// Puts the parts the account lacks of `held` to the addresses it gave.
    /// Answers how the message stands where the account is not to be asked
    /// for it again now.
    fn upload(&self, id: &Id, ready: &Ready, held: &mut Message, by: &mut Try) -> Option<Stood> {
        let mut wanted = std::mem::take(&mut held.uploads);
        let system = self.system.get();
        if let Some(system) = system {
            let mut own = vec![];
            for one in wanted {
                let part = match self.next_part(id, ready, one.part, by) {
                    Err(stood) => return Some(stood),
                    Ok(part) => part,
                };
                let file = self.path.join(part_name(id, one.part));
                let has = system.put(id, one.part, &one.upload, &part, &file, by.life);
                if !has || system.puts_off(id, one.part) {
                    own.push(one);
                }
            }
            wanted = own;
        }
        for wanted in wanted {
            let part = match self.next_part(id, ready, wanted.part, by) {
                Err(stood) => return Some(stood),
                Ok(part) => part,
            };
            step();
            let put = by.api.upload_part(wanted.upload, &part);
            step();
            match put {
                Ok(()) => {
                    if let Some(missing) = self.missing.lock().get_mut(id) {
                        missing.remove(&wanted.part);
                    }
                    system.inspect(|system| system.leave(id, wanted.part));
                }
                // The address may be out of time, and the account gives another.
                Err(Error::Storage(_)) => {
                    system.inspect(|system| system.leave(id, wanted.part));
                    return None;
                }
                Err(Error::Unreachable(_)) => return Some(Stood::Offline),
                Err(_) => return Some(Stood::Busy),
            }
        }
        system.and_then(|system| self.wait_for(&**system, id, ready, by))
    }

    /// The part that is to leave next, or how the message stands where none
    /// is to.
    fn next_part(
        &self,
        id: &Id,
        ready: &Ready,
        number: u32,
        by: &mut Try,
    ) -> Result<Vec<u8>, Stood> {
        let back = {
            let files = self.within(by.life);
            if files.is_none() || !self.has(id) {
                return Err(Stood::Unfit);
            }
            self.mark(id).back
        };
        if back {
            return Err(self.ask_back(id, ready, by));
        }
        if (by.stopped)() {
            return Err(Stood::Busy);
        }
        match self.part(id, ready, number) {
            Err(_) => Err(Stood::Busy),
            Ok(Some(part)) => Ok(part),
            Ok(None) => Err(self.unreadable(id, ready, by)),
        }
    }

    /// Waits until the system has put the parts it was given to their
    /// addresses, or has given up on some. It keeps those it has when this
    /// ends before.
    fn wait_for(&self, system: &dyn System, id: &Id, ready: &Ready, by: &mut Try) -> Option<Stood> {
        let mut last = Instant::now();
        while let Some(put) = system.put_so_far(id, LOOK) {
            for (part, there) in put {
                last = Instant::now();
                if let Some(missing) = self.missing.lock().get_mut(id).filter(|_| there) {
                    missing.remove(&part);
                }
            }
            let back = {
                let files = self.within(by.life);
                if files.is_none() || !self.has(id) {
                    return Some(Stood::Unfit);
                }
                self.mark(id).back
            };
            if back {
                return Some(self.ask_back(id, ready, by));
            }
            if (by.stopped)() {
                return Some(Stood::Busy);
            }
            // The system waits for a network without a word.
            if last.elapsed() > QUIET {
                return Some(Stood::Offline);
            }
        }
        None
    }

    /// An image of the message does not read, so it is taken back. It is
    /// said to be unreadable once no computer can get it.
    fn unreadable(&self, id: &Id, ready: &Ready, by: &Try) -> Stood {
        // Forgotten since, its parts are gone for that.
        if !self.has(id) {
            return Stood::Unfit;
        }
        if self.paused(true, by.clock.now()) {
            return Stood::Busy;
        }
        let answer = self.ask(id, ready, true, by, |api| {
            api.take_back_message(id, &ready.take_back)
        });
        match stood(answer.map(|held| held.state)) {
            Stood::TakenBack => self.heard(id, Stood::Unreadable, false, by.life),
            Stood::Waiting => Stood::Busy,
            said => self.heard(id, said.had_before(), false, by.life),
        }
    }

    /// The first request for the message found no connection.
    fn never_left(&self, id: &Id, life: Life) {
        let Some(_files) = self.within(life) else {
            return;
        };
        let mut mark = self.mark(id);
        if self.has(id) && !mark.back && !mark.handed && mark.state.is_none() {
            mark.tried = false;
            // Not kept, the account is asked about it.
            let _ = self.keep(id, &mark);
        }
    }

    /// Leaves the message in the account for the page, which waits for it.
    /// `now` is the phone's time in milliseconds.
    pub fn deposit(&self, id: &Id, api: &Api, now: u64) -> Stood {
        let mut by = Try {
            api,
            clock: Clock::from(now),
            life: self.life(),
            stopped: &mut || false,
        };
        self.leave(id, &mut by, Instant::now() + TURN)
    }

    /// Takes the message back. One that never left the phone never will, and
    /// any other is the account's to end. `asked` runs once it is on the disk
    /// that the account is to be asked. `now` is the phone's time in
    /// milliseconds.
    pub fn take_back(&self, id: &Id, api: &Api, now: u64, asked: impl FnOnce()) -> Stood {
        let life = self.life();
        let ready = match self.read(id) {
            Err(_) => return Stood::Busy,
            Ok(None) => return Stood::Unfit,
            Ok(Some(ready)) => ready,
        };
        let kept = {
            let files = self.within(life);
            if files.is_none() || !self.has(id) {
                return Stood::Unfit;
            }
            let mut mark = self.mark(id);
            if let Some(state) = mark.state.filter(|state| state.ended()) {
                return state;
            }
            let first = !mark.back;
            mark.back = true;
            if !mark.tried {
                mark.told_back = true;
                mark.state = Some(Stood::TakenBack);
                return match self.keep(id, &mark) {
                    Ok(()) => Stood::TakenBack,
                    Err(_) => Stood::Busy,
                };
            }
            // Not kept, the page still asks.
            first && self.keep(id, &mark).is_ok()
        };
        if kept {
            asked();
        }
        let by = Try {
            api,
            clock: Clock::from(now),
            life,
            stopped: &mut || false,
        };
        self.ask_back(id, &ready, &by)
    }

    fn ask_back(&self, id: &Id, ready: &Ready, by: &Try) -> Stood {
        if self.paused(true, by.clock.now()) {
            return Stood::Busy;
        }
        let answer = self.ask(id, ready, true, by, |api| {
            api.take_back_message(id, &ready.take_back)
        });
        let said = stood(answer.map(|held| held.state)).had_before();
        self.heard(id, said, true, by.life)
    }

    /// The messages the account is still to be asked something of, the
    /// answers first and each in the order they were written, and those written after one that is not
    /// there left out. `now` is the phone's time in milliseconds.
    fn waiting(&self, now: u64) -> Vec<Waits> {
        let _files = self.files.lock();
        let mut waiting = vec![];
        for id in self.sealed() {
            let Ok(Some(ready)) = self.read(&id) else {
                continue;
            };
            let mark = self.mark(&id);
            let back = mark.back;
            if mark.waits() && !self.too_old(&id, &ready, now) && (back || !self.held_up(&id, now))
            {
                let waits = Waits {
                    id,
                    to: ready.deposit.to,
                    back,
                    answer: self.beside(&id).answer,
                };
                waiting.push((ready.deposit.written, waits));
            }
        }
        waiting.sort_unstable_by_key(|(written, waits)| (!waits.answer, *written, waits.id));
        waiting.into_iter().map(|(_, waits)| waits).collect()
    }

    /// Whether the message waits for one written before it to the same
    /// session. Where that one was taken back, the one before it counts.
    fn held_up(&self, id: &Id, now: u64) -> bool {
        let mut seen = BTreeSet::from([*id]);
        let mut before = self.beside(id).after;
        while let Some(id) = before.filter(|id| seen.insert(*id)) {
            let here = self.read(&id).ok().flatten();
            if here.is_none_or(|here| self.too_old(&id, &here, now)) {
                return false;
            }
            let mark = self.mark(&id);
            if !mark.back {
                return mark.holds_up();
            }
            before = self.beside(&id).after;
        }
        false
    }

    /// Whether the account is still to be asked something.
    pub fn waits(&self, now: u64) -> bool {
        !self.waiting(now).is_empty()
    }

    /// What the system is to ask the account by itself, marked as given to it.
    /// Nothing where one of the marks could not be kept. A message `skipped`
    /// is left out.
    #[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
    pub fn to_hand(&self, now: u64, skipped: impl Fn(&Id) -> bool) -> io::Result<Vec<Handed>> {
        let mut given = vec![];
        for Waits { id, .. } in self.waiting(now) {
            let _files = self.files.lock();
            let Some(ready) = self.read(&id)? else {
                continue;
            };
            let mark = self.mark(&id);
            if !mark.waits() || (!mark.back && skipped(&id)) {
                continue;
            }
            if !mark.handed || !mark.tried {
                let handed = Mark {
                    tried: true,
                    handed: true,
                    ..mark.clone()
                };
                self.keep(&id, &handed)?;
            }
            given.push(Handed {
                id,
                ready,
                back: mark.back,
                pause: self.pause_left(mark.back, now / 1000),
            });
        }
        Ok(given)
    }

    /// The messages the account is still to hold.
    #[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
    pub fn to_leave(&self, now: u64) -> Vec<Id> {
        let waiting = self.waiting(now).into_iter();
        (waiting.filter(|waits| !waits.back))
            .map(|waits| waits.id)
            .collect()
    }

    /// Asks the account all it is still to be asked, for the work the system
    /// runs while the app may be closed. Answers whether the system is to
    /// run it again. `stopped` is asked before each message and each part of
    /// one. A message that could
    /// not be left there for now holds back those written after it to the
    /// same computer, so that they get there in order.
    #[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
    pub fn hand_over(
        &self,
        api: &Api,
        now: u64,
        until: Instant,
        mut stopped: impl FnMut() -> bool,
    ) -> bool {
        let clock = Clock::from(now);
        let life = self.life();
        let mut stopped = || stopped() || Instant::now() >= until;
        let mut asked = BTreeSet::new();
        let mut behind = BTreeSet::new();
        loop {
            if self.within(life).is_none() {
                return false;
            }
            let waiting = self.waiting(now);
            let next = waiting.iter().find(|waits| {
                let in_order = waits.back || waits.answer || !behind.contains(&waits.to);
                !asked.contains(&waits.id) && in_order
            });
            let Some(Waits {
                id,
                to,
                back,
                answer,
            }) = next
            else {
                return !waiting.is_empty();
            };
            if stopped() {
                return true;
            }
            let mut by = Try {
                api,
                clock,
                life,
                stopped: &mut stopped,
            };
            match self.leave(id, &mut by, until) {
                Stood::Offline => return true,
                Stood::Busy if !back && !answer => _ = behind.insert(*to),
                _ => {}
            }
            // Asked again only the next time, whatever was answered.
            asked.insert(*id);
        }
    }
}

fn stood(answer: Result<MessageState, Error>) -> Stood {
    match answer {
        Ok(state) => state.into(),
        Err(error) => (&error).into(),
    }
}

fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The file the message `id` is kept in.
pub fn name(id: &Id) -> String {
    let digits = id.0.iter().map(|byte| format!("{byte:02x}"));
    digits.collect()
}

fn mark_name(id: &Id) -> String {
    name(id) + MARK
}

/// The file of the part `number` of the message `id`.
fn part_name(id: &Id, number: u32) -> String {
    format!("{}.{number}{PART}", name(id))
}

/// The message the file called `file` holds a part of.
fn part_of(file: &str) -> Option<Id> {
    let (id, _) = file.strip_suffix(PART)?.split_once('.')?;
    named(id)
}

/// The message whose file is called `name`.
pub fn named(name: &str) -> Option<Id> {
    if name.len() != 32 || !name.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let mut id = [0; 16];
    for (at, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&name[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(Id::from(id))
}

/// Between two steps that a process may end between.
#[cfg(not(test))]
fn step() {}

#[cfg(test)]
use ends::step;

/// Ends the thread, as a killed process does, at a chosen step.
#[cfg(test)]
pub(crate) mod ends {
    use std::cell::Cell;
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

    thread_local!(static LEFT: Cell<Option<usize>> = const { Cell::new(None) });

    struct Ended;

    pub(super) fn step() {
        match LEFT.get() {
            Some(0) => resume_unwind(Box::new(Ended)),
            Some(left) => LEFT.set(Some(left - 1)),
            None => {}
        }
    }

    /// Runs `what` to its end within a run that ends at a step.
    pub fn without<T>(what: impl FnOnce() -> T) -> T {
        let left = LEFT.take();
        let done = what();
        LEFT.set(left);
        done
    }

    /// Runs `what` until its step `at`. Answers whether it got to its end.
    pub fn at(at: usize, what: impl FnOnce()) -> bool {
        LEFT.set(Some(at));
        let ran = catch_unwind(AssertUnwindSafe(what));
        LEFT.set(None);
        match ran {
            Ok(()) => true,
            Err(why) if why.is::<Ended>() => false,
            Err(why) => resume_unwind(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Stood::{self, *};

    #[test]
    fn what_the_account_said_only_goes_on() {
        assert_eq!(Taken.after(Some(Waiting)), Taken);
        assert_eq!(Waiting.after(Some(Taken)), Taken);
        assert_eq!(TakenBack.after(Some(Taken)), TakenBack);
        assert_eq!(Waiting.after(Some(Unfit)), Waiting);
        for ended in [
            TakenBack,
            Refused,
            Expired,
            ComputerGone,
            ComputerGoneUnsure,
            Unreadable,
        ] {
            for said in [Waiting, Taken, Unfit, Refused] {
                assert_eq!(Stood::after(said, Some(ended)), ended);
            }
        }
    }
}
