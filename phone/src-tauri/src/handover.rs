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

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use chord_link::account_api::{Api, Error};
use chord_link::account_crypto::wire::{Id, MessageState, MESSAGE_SECONDS};
use chord_link::account_mail::Ready;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// What the phone last heard of the account's mailbox. Without it, the
/// mailbox is off until the account is asked again.
pub const KNOWN: &str = "known";
const PARTIAL: &str = "partial";
/// What the name of a message's mark ends in.
const MARK: &str = ".mark";

/// How long after it was written a message is still kept here, by its
/// sealed file alone where the page lost its words. That is well over how
/// long it may wait to be sent, so that the words can be read again.
const KEPT: Duration = Duration::from_secs(35 * 24 * 60 * 60);

/// How long one try waits for another of the same message, from the page or
/// from the system's work.
const TURN: Duration = Duration::from_secs(60);

/// How a message stands, or why the account did not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stood {
    Waiting,
    Taken,
    TakenBack,
    Refused,
    Expired,
    /// The computer is no longer in the account.
    ComputerGone,
    /// The message cannot be left in the account: it takes none, or not
    /// this one.
    Unfit,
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
            Stood::TakenBack | Stood::Refused | Stood::Expired | Stood::ComputerGone
        )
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
            MessageState::Waiting | MessageState::Arriving => Stood::Waiting,
            MessageState::Taken => Stood::Taken,
            MessageState::TakenBack => Stood::TakenBack,
            MessageState::Refused => Stood::Refused,
            MessageState::Expired => Stood::Expired,
            MessageState::Unknown => Stood::Busy,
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
#[derive(Default, Deserialize)]
struct Beside {
    /// The message its words were in before.
    was: Option<Id>,
    /// The message written before it to the same session.
    after: Option<Id>,
    /// It is an answer to a request, which waits for no message and holds
    /// none up: an agent goes on once it is answered.
    #[serde(default)]
    answer: bool,
    /// What the phone's clock was behind the account's as the message was
    /// sealed, in seconds. The time it was signed with counts it in, and
    /// the system's work has no other way to know it.
    #[serde(default)]
    clock: i64,
}

/// What is known of a message. One that lacks any of these is not read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    /// The account may have it.
    tried: bool,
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

/// The folder the sealed messages lie in. The app and the system's work
/// share one for each path, as they share a process.
pub struct Folder {
    path: PathBuf,
    /// Held while files are read and written, never while the account is
    /// asked.
    files: Mutex<()>,
    /// Held for a message while it is left in the account.
    leaving: Mutex<BTreeMap<Id, Arc<Mutex<()>>>>,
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
            leaving: Mutex::default(),
        });
        folders.insert(path.to_path_buf(), Arc::downgrade(&folder));
        folder
    }

    /// Deletes the folder and all in it.
    pub fn clear(&self) -> io::Result<()> {
        let _files = self.files.lock();
        match fs::remove_dir_all(&self.path) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn known(&self) -> Option<Vec<u8>> {
        fs::read(self.path.join(KNOWN)).ok()
    }

    pub fn keep_known(&self, known: &[u8]) -> io::Result<()> {
        let _files = self.files.lock();
        fs::create_dir_all(&self.path)?;
        self.put(KNOWN, known)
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

    /// Keeps the message `id` as it was sealed, by a phone whose clock was
    /// `clock` seconds behind the account's.
    pub fn seal(
        &self,
        id: &Id,
        ready: &Ready,
        was: Option<Id>,
        after: Option<Id>,
        answer: bool,
        clock: i64,
    ) -> io::Result<()> {
        let mut kept = serde_json::json!(ready);
        kept["was"] = serde_json::json!(was);
        kept["after"] = serde_json::json!(after);
        kept["answer"] = answer.into();
        kept["clock"] = clock.into();
        let _files = self.files.lock();
        fs::create_dir_all(&self.path)?;
        // One here that does not read may have left.
        let mark = match self.has(id) {
            true => Mark::may_have_left(),
            false => Mark::default(),
        };
        self.keep(id, &mark)?;
        self.put(&name(id), kept.to_string().as_bytes())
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

    /// Deletes the marks whose messages are not here, as where the process
    /// ended between the two.
    pub fn tidy(&self) {
        let _files = self.files.lock();
        let files = fs::read_dir(&self.path).into_iter().flatten().flatten();
        for file in files {
            let of = file.file_name();
            let of = of.to_string_lossy();
            let of = of.strip_suffix(MARK).and_then(named);
            if of.is_some_and(|id| !self.has(&id)) {
                // One that stays goes the next time.
                let _ = remove(&file.path());
            }
        }
    }

    /// Forgets the messages `gone`.
    pub fn forget<'a>(&self, gone: impl IntoIterator<Item = &'a Id>) {
        let _files = self.files.lock();
        for id in gone {
            step();
            // One that stays is forgotten the next time. The mark goes last:
            // without it the message would be left in the account again.
            if remove(&self.path.join(name(id))).is_ok() {
                step();
                let _ = remove(&self.path.join(mark_name(id)));
            }
        }
    }

    /// What the account said of the message, as far as is known here.
    pub fn stood(&self, id: &Id) -> Option<Stood> {
        self.has(id).then(|| self.mark(id).state).flatten()
    }

    /// Keeps what the account said, and answers what is known from now on.
    /// Nothing is kept of a message that is not here any more.
    fn heard(&self, id: &Id, said: Stood, of_back: bool) -> Stood {
        let _files = self.files.lock();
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
    fn leave(&self, id: &Id, api: &Api, until: Instant) -> Stood {
        let known = self.stood(id);
        let one = Arc::clone(self.leaving.lock().entry(*id).or_default());
        let left = {
            let turn = one.try_lock_until(until);
            turn.map(|_turn| self.leave_now(id, api, known))
        };
        let mut leaving = self.leaving.lock();
        drop(one);
        if (leaving.get(id)).is_some_and(|one| Arc::strong_count(one) == 1) {
            leaving.remove(id);
        }
        left.unwrap_or(Stood::Busy)
    }

    fn leave_now(&self, id: &Id, api: &Api, known: Option<Stood>) -> Stood {
        let ready = match self.read(id) {
            Err(_) => return Stood::Busy,
            Ok(None) => return Stood::Unfit,
            Ok(Some(ready)) => ready,
        };
        let (back, first) = {
            let _files = self.files.lock();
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
            return self.ask_back(id, api, &ready);
        }
        step();
        let answer = api.deposit_message(&ready.deposit);
        step();
        if matches!(&answer, Err(Error::Unreachable(cause)) if first && !cause.may_have_left()) {
            self.never_left(id);
        }
        if matches!(answer, Err(Error::NotFound)) {
            let _files = self.files.lock();
            let _ = remove(&self.path.join(KNOWN));
        }
        let said = stood(answer.map(|held| held.state));
        self.heard(id, said, false)
    }

    /// The first request for the message found no connection.
    fn never_left(&self, id: &Id) {
        let _files = self.files.lock();
        let mut mark = self.mark(id);
        if self.has(id) && !mark.back && mark.state.is_none() {
            mark.tried = false;
            // Not kept, the account is asked about it.
            let _ = self.keep(id, &mark);
        }
    }

    /// Leaves the message in the account for the page, which waits for it.
    pub fn deposit(&self, id: &Id, api: &Api) -> Stood {
        self.leave(id, api, Instant::now() + TURN)
    }

    /// Takes the message back. One that never left the phone never will, and
    /// any other is the account's to end. `asked` runs once it is on the disk
    /// that the account is to be asked.
    pub fn take_back(&self, id: &Id, api: &Api, asked: impl FnOnce()) -> Stood {
        let ready = match self.read(id) {
            Err(_) => return Stood::Busy,
            Ok(None) => return Stood::Unfit,
            Ok(Some(ready)) => ready,
        };
        let kept = {
            let _files = self.files.lock();
            if !self.has(id) {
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
        self.ask_back(id, api, &ready)
    }

    fn ask_back(&self, id: &Id, api: &Api, ready: &Ready) -> Stood {
        step();
        let answer = api.take_back_message(id, &ready.take_back);
        let said = stood(answer.map(|held| held.state));
        step();
        self.heard(id, said, true)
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

    /// Asks the account all it is still to be asked, for the work the system
    /// runs while the app may be closed. Answers whether the system is to
    /// run it again. `stopped` is asked before each message. One that could
    /// not be left there for now holds back those written after it to the
    /// same computer, so that they get there in order.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn hand_over(
        &self,
        api: &Api,
        now: u64,
        until: Instant,
        mut stopped: impl FnMut() -> bool,
    ) -> bool {
        let mut asked = BTreeSet::new();
        let mut behind = BTreeSet::new();
        loop {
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
            if stopped() || Instant::now() >= until {
                return true;
            }
            match self.leave(id, api, until) {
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
        for ended in [TakenBack, Refused, Expired, ComputerGone] {
            for said in [Waiting, Taken, Unfit, Refused] {
                assert_eq!(Stood::after(said, Some(ended)), ended);
            }
        }
    }
}
