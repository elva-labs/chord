//! The messages other devices sent to this machine's sessions, each taken at
//! most once, also across a crash or a restart.
//!
//! Every message from another device goes in through [`Taken::take`], which
//! writes its row before anything reaches the agent, whichever way it came.
//! A row goes forward through these states:
//!
//! - `held`: the machine has it and the agent does not. One kept with its
//!   words is handed over by the session's next run.
//! - `handing`: written just before the words go to the harness. A row found
//!   so after a crash is held against the harness's own history.
//! - `given`: the agent took it.
//! - `passed`: it was taken back, or its run let go of it.
//! - `refused`: the harness would not take it.
//! - `unknown`: a crash left no way to tell whether the agent read it. It is
//!   never handed over again.
//! - `moved`: it went to another machine along with its session.
//!
//! One the agent is not known to have is `held` again where a phone that
//! does not say when it was written sends it again, which it does under the
//! same id.
//!
//! A message may also wait in the account's mailbox. Its row then says so
//! from before it is claimed there, so that a crash at any moment leaves
//! either the mailbox or the row with it. One that came only that way is
//! kept in its envelope and goes to no agent until the claim is answered:
//! the phone may still take it back. The parts of its images are kept with
//! the envelope.
//!
//! Every row says which device of the account its message is from, by the
//! connection it came over or the signature in the mailbox. One that waits
//! is given to an agent only once the account says that device was not
//! removed. A row that does not say is `unknown`.
//!
//! The words are kept only while the row is `held` or `handing`. One that
//! waited here for as long as the account keeps a message is `passed`. Rows
//! go [`KEEP`] after they were written, and a message older than that is not
//! taken from anyone.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use chord_link::account_inbox::Why;
use chord_link::account_mail::Part;
use rusqlite::{params, Connection, OptionalExtension, Row as SqlRow};
use serde::{Deserialize, Serialize};

use crate::caller::By;
use crate::integrated::{now_millis, Image};
use crate::mailbox::Mailbox;

/// How long a row is kept, which is longer than a message may wait.
pub(crate) const KEEP: Duration = Duration::from_secs(60 * 24 * 60 * 60);

/// Why a message that waited too long on its way is not taken. A phone knows
/// this answer by its words.
pub(crate) const TOO_OLD: &str = "the message is too old to be taken";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Held,
    Handing,
    Given,
    Passed,
    Refused,
    Unknown,
    /// This machine can't tell what becomes of it, which is what a phone
    /// that knows no such state is told. Others ask where it went.
    #[serde(rename = "unknown")]
    Moved,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Held => "held",
            State::Handing => "handing",
            State::Given => "given",
            State::Passed => "passed",
            State::Refused => "refused",
            State::Unknown => "unknown",
            State::Moved => "moved",
        }
    }

    /// A state a later Chord added says nothing this one can act on.
    fn read(name: &str) -> State {
        match name {
            "held" => State::Held,
            "handing" => State::Handing,
            "given" => State::Given,
            "passed" => State::Passed,
            "refused" => State::Refused,
            "moved" => State::Moved,
            _ => State::Unknown,
        }
    }
}

/// What is handed over, kept until the agent has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Body {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_request: Option<String>,
    pub text: String,
    #[serde(default)]
    pub images: Vec<Image>,
    #[serde(default)]
    pub answering: Vec<String>,
    /// The device that sent it, as its events name it.
    #[serde(default)]
    pub by: By,
}

/// What the account knows a message by: the device id of the phone that
/// signed it, and when it says it was written, in seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub from: String,
    pub written: u64,
}

/// A message found in the account's mailbox.
#[derive(Debug, Clone)]
pub(crate) struct Mailed<'a> {
    pub message: &'a str,
    pub session: &'a str,
    pub signed: &'a Signed,
    pub sealed: &'a [u8],
    pub after: Option<&'a str>,
    pub label: &'a str,
    /// The parts of its images.
    pub parts: &'a [Part],
}

/// Why a message that waits here goes to no agent yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Waits {
    /// It is still the account's: only its sealed copy is here, and it may
    /// yet be refused or taken back there.
    Claim,
    /// The account has not said yet that its phone was not removed.
    Account,
    /// The same, and it is not asked while other devices may not open this
    /// machine.
    Closed,
}

/// What the account says of a phone whose message waited in a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vouched {
    /// It was not removed.
    Yes,
    Removed,
    /// It gave no answer, for this.
    Unknown(Waits),
}

/// Whether a message was claimed in the account's mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Claim {
    pub signed: Signed,
    pub owed: bool,
}

/// A message as it comes in.
pub(crate) struct Incoming<'a> {
    pub message: &'a str,
    pub session: &'a str,
    pub harness: &'a str,
    /// Absent from a device that does not say. Its words are not kept, so
    /// only the device itself sends the message again after a crash.
    pub written: Option<u64>,
    /// The device sends one the agent is not known to have again under its
    /// first id, as one that does not say when it was written does.
    pub again: bool,
    /// The device leaves it in the account's mailbox too.
    pub signed: Option<&'a Signed>,
    /// The device of the account whose own connection it came over. None
    /// for a client that did not come by the account.
    pub device: Option<&'a str>,
    /// The message its phone wrote before it.
    pub after: Option<&'a str>,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub message: String,
    pub session: String,
    pub state: State,
    pub written: Option<u64>,
    pub handed: Option<u64>,
    pub harness: String,
    /// The conversation it was handed over in, where that was known.
    pub conversation: Option<String>,
    /// The harness's process it was handed to.
    pub agent: Option<String>,
    pub body: Option<Body>,
    /// When it came here.
    pub taken: u64,
    /// The name of the phone, for a message that came by the mailbox.
    pub label: String,
    /// The message before it, by the phone that wrote it.
    pub after: Option<String>,
    /// Its envelope, until its words are kept or have gone.
    pub sealed: Option<Vec<u8>>,
    pub sender: Sender,
    pub claim: Option<Claim>,
    /// It came along as its session moved here. The machine it came from
    /// took it in, so it is given here also while other devices may not
    /// open this one.
    pub along: bool,
    /// The device of the machine it went to with its session. On one that
    /// is held, that it is being refused in the account, see
    /// [`Row::refusing`].
    pub went: Option<String>,
}

/// A phone the account is asked about for one message in a run.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Asks {
    pub phone: String,
    /// The message came along with its session, see [`Row::along`].
    pub along: bool,
}

impl Asks {
    /// Whether what the account said for this holds for `other` too. One
    /// that did not come along also needs this machine to be open.
    pub(crate) fn answers(&self, other: &Asks) -> bool {
        self.phone == other.phone && (other.along || !self.along)
    }
}

/// Where a message is from, as far as its row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sender {
    /// A device of the account, by its id.
    Device(String),
    /// A client that did not come by the account, such as a computer over
    /// SSH, whose access the account has no say in.
    NoAccount,
    /// The row does not say.
    NotKept,
}

impl Sender {
    fn read(kept: Option<String>) -> Sender {
        match kept {
            None => Sender::NotKept,
            Some(id) if id.is_empty() => Sender::NoAccount,
            Some(id) => Sender::Device(id),
        }
    }
}

impl Row {
    /// Whether the account must say that its phone was not removed before
    /// the agent is given the message, once it waits here. As it comes over
    /// its phone's own live connection it is given without.
    pub(crate) fn needs_check(&self) -> bool {
        self.sender != Sender::NoAccount
    }

    /// Whether it waits with its words and nothing says whose they are, so
    /// nothing can be asked about it.
    pub(crate) fn of_nobody(&self) -> bool {
        self.state == State::Held && self.body.is_some() && self.sender == Sender::NotKept
    }

    /// Whether the account was asked to end it, since its session went to
    /// another machine, and has not answered. The phone may have sent its
    /// words there by now, so no agent here is given it before the account
    /// says how it stands.
    pub(crate) fn refusing(&self) -> bool {
        self.state == State::Held && self.went.is_some()
    }

    /// Whether it waited too long to be given to an agent, by the earlier
    /// of the times its phone signed and named. One of a client that did not
    /// come by the account waits as long as it takes.
    pub(crate) fn too_old(&self) -> bool {
        let signed = self.claim.as_ref().map(|claim| claim.signed.written);
        let written = signed.into_iter().chain(self.written.map(|at| at / 1_000));
        let written = written.min();
        self.sender != Sender::NoAccount && written.is_some_and(crate::mailbox::too_old)
    }

    /// Whether it waits for the mailbox to say it is this machine's.
    pub(crate) fn unclaimed(&self) -> bool {
        self.state == State::Held
            && self.body.is_none()
            && self.claim.as_ref().is_some_and(|claim| claim.owed)
    }
}

/// That the phone of a message is still to be told that it went to no
/// agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Untold {
    pub why: Why,
    /// It is told no more from then on, in milliseconds.
    pub until: u64,
}

/// What was known of a message as it came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    /// Nothing: the caller hands it over.
    Ours,
    /// It is kept here and no run has it: the caller hands it over, unless
    /// the history has it.
    Left,
    Known(State),
}

#[derive(Default)]
pub struct Taken {
    home: Option<PathBuf>,
    conn: Mutex<Option<Connection>>,
    /// The messages a run of this process has or is being handed, each with
    /// when it was last handed over. Every event of every session waits for
    /// this lock, so it is never held as the store is read or written.
    open: Mutex<HashMap<String, Option<u64>>>,
    /// The messages a run of this process let go of, which its agent may
    /// still say it took.
    let_go: Mutex<HashSet<String>>,
    answers: answers::Answers,
    /// What asks the account about phones.
    mailbox: OnceLock<Weak<Mailbox>>,
    /// Where a test ends the process.
    #[cfg(test)]
    dies: Mutex<Option<(Point, bool)>>,
}

/// A moment a test may end the process at.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    AfterHeld,
    AfterMailed,
    AfterClaim,
    AfterClaimed,
    BeforeHanding,
    AfterHanding,
    BeforeGiven,
    AfterGiven,
    AfterLetGo,
}

const COLUMNS: &str = "message, session, state, written, handed, harness, conversation, agent,
    body, taken, phone, after, sealed, sender, signed, claimed, along, went";

fn row(row: &SqlRow) -> rusqlite::Result<Row> {
    let body: Option<String> = row.get(8)?;
    let number = |at: usize| -> rusqlite::Result<Option<u64>> {
        Ok(row.get::<_, Option<i64>>(at)?.map(|n| n.max(0) as u64))
    };
    let (sender, signed): (Option<String>, _) = (row.get(13)?, number(14)?);
    let claimed: Option<bool> = row.get(15)?;
    let claim = sender.clone().zip(signed).zip(claimed);
    Ok(Row {
        message: row.get(0)?,
        session: row.get(1)?,
        state: State::read(&row.get::<_, String>(2)?),
        written: number(3)?,
        handed: number(4)?,
        harness: row.get(5)?,
        conversation: row.get(6)?,
        agent: row.get(7)?,
        body: body.and_then(|body| serde_json::from_str(&body).ok()),
        taken: number(9)?.unwrap_or(0),
        label: row.get(10)?,
        after: row.get(11)?,
        sealed: row.get(12)?,
        sender: Sender::read(sender),
        claim: claim.map(|((from, written), claimed)| Claim {
            signed: Signed { from, written },
            owed: !claimed,
        }),
        along: row.get::<_, Option<bool>>(16)?.unwrap_or_default(),
        went: row.get(17)?,
    })
}

impl Taken {
    pub(crate) fn new(home: Option<PathBuf>) -> Self {
        Self {
            home,
            ..Default::default()
        }
    }

    /// Runs `act` on the store. Without a home nothing is kept, and the
    /// answer is `none`.
    fn with<T>(
        &self,
        none: T,
        make: bool,
        act: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        let Some(home) = &self.home else {
            return Ok(none);
        };
        #[cfg(test)]
        if self.dead() {
            return Err("the process ended".into());
        }
        let mut held = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_none() {
            if !make && !crate::run::store_is_there(home) {
                return Ok(none);
            }
            *held = Some(crate::run::open_store(home)?);
        }
        let conn = held.as_ref().expect("opened above");
        act(conn).map_err(|e| format!("the message could not be kept: {e}"))
    }

    fn open(&self) -> std::sync::MutexGuard<'_, HashMap<String, Option<u64>>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Has the account asked about phones by way of `mailbox`.
    pub(crate) fn asks_by(&self, mailbox: &Arc<Mailbox>) {
        let _ = self.mailbox.set(Arc::downgrade(mailbox));
    }

    /// The phone of a message a run has, where the account must say that it
    /// was not removed before the message goes.
    pub(crate) fn asks_first(&self, message: &str) -> Option<Asks> {
        let mailbox = self.mailbox.get()?.upgrade()?;
        let row = self.row(message).ok()?.filter(|_| self.is_open(message))?;
        let Sender::Device(phone) = row.sender else {
            return None;
        };
        let along = row.along;
        let asks = along || mailbox.collects().unwrap_or(row.claim.is_some());
        asks.then_some(Asks { phone, along })
    }

    /// Asks the account about `phone`, whose message came here with its
    /// session. That machine took it, so it is asked also while other
    /// devices may not open this one. Without a mailbox nothing can be asked
    /// and the message goes, as one sent here directly does.
    pub(crate) fn ask_of_moved(&self, phone: &str) -> Vouched {
        match self.mailbox.get().and_then(Weak::upgrade) {
            Some(mailbox) => mailbox.ask_also_closed(phone),
            None => Vouched::Yes,
        }
    }

    /// Asks the account for a message in a run.
    pub(crate) fn ask(&self, asks: &Asks) -> Vouched {
        if asks.along {
            return self.ask_of_moved(&asks.phone);
        }
        match self.mailbox.get().and_then(Weak::upgrade) {
            Some(mailbox) => mailbox.ask(&asks.phone),
            None => Vouched::Unknown(Waits::Account),
        }
    }

    /// Whether `said` of the phone `phone` holds for this message.
    pub(crate) fn concerns(&self, message: &str, phone: &str, said: Vouched) -> bool {
        let row = self.row(message).ok().flatten();
        row.is_some_and(|row| {
            row.sender == Sender::Device(phone.to_string())
                && !(row.along && said == Vouched::Unknown(Waits::Closed))
        })
    }

    /// Whether a run has a message of a phone's that its agent has not
    /// taken.
    pub(crate) fn waits_in_a_run(&self) -> bool {
        let rows = self.in_the_mail().unwrap_or_default();
        rows.iter().any(|row| self.is_open(&row.message))
    }

    /// Messages went from a run to wait for the account.
    pub(crate) fn waits_outside(&self) {
        if let Some(mailbox) = self.mailbox.get().and_then(Weak::upgrade) {
            mailbox.hint();
        }
    }

    /// Whether a run of this process has the message.
    pub(crate) fn is_open(&self, message: &str) -> bool {
        self.open().contains_key(message)
    }

    /// Whether what a run says became of the message counts here: any word
    /// while the run has it, and once it let go of it, that its agent took
    /// it after all.
    pub(crate) fn counts(&self, message: &str, state: State) -> bool {
        self.is_open(message)
            || (state == State::Given
                && self
                    .let_go
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains(message))
    }

    /// Makes a message this caller's own. False where another has it.
    fn reserve(&self, message: &str) -> bool {
        let mut open = self.open();
        let free = !open.contains_key(message);
        if free {
            open.insert(message.to_string(), None);
        }
        free
    }

    /// Takes a message in. Only one caller is told it is its own to hand
    /// over, however many ways the message came.
    pub(crate) fn take(&self, new: &Incoming) -> Result<Found, String> {
        let now = now_millis();
        if new
            .written
            .is_some_and(|at| now.saturating_sub(at) > KEEP.as_millis() as u64)
        {
            return Err(TOO_OLD.into());
        }
        if !self.reserve(new.message) {
            let known = self.row(new.message)?;
            return Ok(Found::Known(known.map_or(State::Held, |row| row.state)));
        }
        let found = self.keep(new, now);
        if !matches!(found, Ok(Found::Ours | Found::Left)) {
            self.leave(new.message);
        }
        #[cfg(test)]
        self.reaches(Point::AfterHeld);
        found
    }

    /// Writes the row of a message this caller reserved, where there is
    /// none.
    fn keep(&self, new: &Incoming, now: u64) -> Result<Found, String> {
        let body = new
            .written
            .and_then(|_| serde_json::to_string(&new.body).ok());
        let sender = new.device.unwrap_or_default();
        self.with(Found::Ours, true, |conn| {
            conn.execute(
                "DELETE FROM taken_messages WHERE taken < ?1",
                [now.saturating_sub(KEEP.as_millis() as u64) as i64],
            )?;
            let made = conn.execute(
                "INSERT OR IGNORE INTO taken_messages
                    (message, phone, session, state, written, taken, harness, body,
                     sender, signed, claimed, after)
                 VALUES (?1, ?2, ?3, 'held', ?4, ?5, ?6, ?7, ?8, ?9,
                     CASE WHEN ?9 IS NOT NULL THEN 0 END, ?10)",
                params![
                    new.message,
                    new.body.by.client,
                    new.session,
                    new.written.map(|at| at as i64),
                    now as i64,
                    new.harness,
                    body,
                    sender,
                    new.signed.map(|signed| signed.written as i64),
                    new.after,
                ],
            )?;
            if made == 1 {
                return Ok(Found::Ours);
            }
            let (state, others): (_, bool) = conn.query_row(
                "SELECT state, (signed IS NOT NULL AND sender <> ?2) OR went IS NOT NULL
                 FROM taken_messages WHERE message = ?1",
                [new.message, sender],
                |row| Ok((State::read(&row.get::<_, String>(0)?), row.get(1)?)),
            )?;
            if state == State::Held {
                if others {
                    // The mailbox has it from another device, which signed
                    // it, or was asked to end it.
                    return Ok(Found::Known(state));
                }
                // One the mailbox gave first has no words here yet. Words
                // that wait here are of the device the row names, so where
                // that changes they change with it.
                conn.execute(
                    "UPDATE taken_messages
                     SET body = CASE WHEN sender IS ?5 THEN COALESCE(body, ?2) ELSE ?2 END,
                         harness = ?3, sender = ?5, after = COALESCE(after, ?6)
                     WHERE message = ?1 AND state = 'held' AND session = ?4",
                    params![
                        new.message,
                        body,
                        new.harness,
                        new.session,
                        sender,
                        new.after
                    ],
                )?;
                return Ok(Found::Left);
            }
            let let_go = matches!(state, State::Passed | State::Refused | State::Unknown);
            if !(new.again && let_go) {
                return Ok(Found::Known(state));
            }
            // The conversation stays, whose history may have it by now.
            let taken = conn.execute(
                "UPDATE taken_messages
                 SET state = 'held', session = ?2, harness = ?3, written = ?4, body = ?5,
                     taken = ?6, handed = NULL, agent = NULL, untold = NULL,
                     sender = CASE WHEN signed IS NULL THEN ?8 ELSE sender END
                 WHERE message = ?1 AND state = ?7",
                params![
                    new.message,
                    new.session,
                    new.harness,
                    new.written.map(|at| at as i64),
                    body,
                    now as i64,
                    state.name(),
                    sender
                ],
            )?;
            Ok(if taken == 1 {
                Found::Left
            } else {
                Found::Known(State::Held)
            })
        })
    }

    /// Writes down a message found in the mailbox, before it is claimed
    /// there. One that is known here already only owes the claim, whatever
    /// became of it, but words that wait here and are not known to be this
    /// phone's give way to its envelope. False where another phone's message has the id.
    pub(crate) fn mailed(&self, mail: &Mailed) -> Result<bool, String> {
        let now = now_millis();
        let kept = self.with(false, true, |conn| {
            let whole = conn.unchecked_transaction()?;
            conn.execute(
                "INSERT OR IGNORE INTO taken_messages
                    (message, phone, session, state, written, taken, harness,
                     sealed, sender, signed, after, claimed)
                 VALUES (?1, ?2, ?3, 'held', ?4, ?5, '', ?6, ?7, ?8, ?9, 0)",
                params![
                    mail.message,
                    mail.label,
                    mail.session,
                    mail.signed.written.saturating_mul(1_000).min(now) as i64,
                    now as i64,
                    mail.sealed,
                    mail.signed.from,
                    mail.signed.written as i64,
                    mail.after,
                ],
            )?;
            let own = conn.execute(
                "UPDATE taken_messages
                 SET sender = ?2, signed = ?3, claimed = 0,
                     body = CASE WHEN state = 'held' AND sender IS NULL THEN NULL ELSE body END,
                     sealed = CASE WHEN state = 'held' AND sender IS NULL THEN ?4 ELSE sealed END
                 WHERE message = ?1 AND (sender IS NULL OR sender = ?2)",
                params![
                    mail.message,
                    mail.signed.from,
                    mail.signed.written as i64,
                    mail.sealed
                ],
            )? == 1;
            if own {
                parts::name(conn, mail.message, mail.parts)?;
            }
            whole.commit()?;
            Ok(own)
        });
        #[cfg(test)]
        self.reaches(Point::AfterMailed);
        kept
    }

    /// The mailbox answered the claim. `body` is what its envelope held,
    /// for one that waits here in it, and goes to a session of `harness`.
    pub(crate) fn claimed(
        &self,
        message: &str,
        harness: &str,
        body: Option<&Body>,
    ) -> Result<(), String> {
        #[cfg(test)]
        self.reaches(Point::AfterClaim);
        let body = body.and_then(|body| serde_json::to_string(body).ok());
        self.with((), false, |conn| {
            conn.execute(
                "UPDATE taken_messages
                 SET claimed = 1, sealed = NULL,
                     went = CASE WHEN state = 'moved' THEN went END,
                     harness = CASE WHEN harness = '' THEN ?3 ELSE harness END,
                     body = CASE WHEN state = 'held' THEN COALESCE(body, ?2) ELSE body END
                 WHERE message = ?1",
                params![message, body, harness],
            )
            .map(|_| ())
        })?;
        #[cfg(test)]
        self.reaches(Point::AfterClaimed);
        Ok(())
    }

    /// The account is about to be asked to end the message, whose session
    /// went to the machine `to`. That holds until [`Taken::claimed`], also
    /// after a restart.
    pub(crate) fn refuses(&self, message: &str, to: Option<&str>) -> Result<(), String> {
        self.with((), true, |conn| {
            conn.execute(
                "UPDATE taken_messages SET went = ?2 WHERE message = ?1 AND state = 'held'",
                params![message, to.unwrap_or_default()],
            )
            .map(|_| ())
        })
    }

    /// The messages that owe a claim in the mailbox, and those that wait
    /// here for what the account says of their device, in the order written.
    pub(crate) fn in_the_mail(&self) -> Result<Vec<Row>, String> {
        self.with(vec![], false, |conn| {
            conn.prepare(&format!(
                "SELECT {COLUMNS} FROM taken_messages
                 WHERE claimed = 0
                    OR (sender <> '' AND state IN ('held', 'handing') AND body IS NOT NULL)
                 ORDER BY written, rowid"
            ))?
            .query_map([], row)?
            .collect()
        })
    }

    /// Writes down that a message never seen here goes to no agent, should
    /// it still come. One that is known stays as it is.
    pub(crate) fn never(
        &self,
        message: &str,
        session: &str,
        signed: &Signed,
    ) -> Result<(), String> {
        let now = now_millis() as i64;
        self.with((), true, |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO taken_messages
                    (message, phone, session, state, written, taken, harness,
                     sender, signed, claimed)
                 VALUES (?1, '', ?2, 'passed', ?3, ?4, '', ?5, ?6, 1)",
                params![
                    message,
                    session,
                    signed.written.saturating_mul(1_000).min(now as u64) as i64,
                    now,
                    signed.from,
                    signed.written as i64,
                ],
            )
            .map(|_| ())
        })
    }

    /// Takes a held message an earlier process left for this one to hand
    /// over. False where another caller has it.
    pub(crate) fn claim(&self, message: &str) -> bool {
        if !self.reserve(message) {
            return false;
        }
        let held = self
            .row(message)
            .is_ok_and(|row| row.is_some_and(|row| row.state == State::Held));
        if !held {
            self.leave(message);
        }
        held
    }

    /// Lets a held message wait for the session's next run.
    pub(crate) fn leave(&self, message: &str) {
        self.open().remove(message);
    }

    /// The message never went to the agent, and its sender was told so: its
    /// id may be used again.
    pub(crate) fn forget(&self, message: &str) {
        self.said(self.with(0, false, |conn| {
            conn.execute(
                "DELETE FROM taken_messages
                 WHERE message = ?1 AND state IN ('held', 'handing')",
                [message],
            )
        }));
        self.open().remove(message);
    }

    /// The words are about to go to the harness. Fails where the message is
    /// not held any more, or that cannot be written down.
    pub(crate) fn handing(
        &self,
        message: &str,
        conversation: Option<&str>,
        agent: Option<&str>,
    ) -> Result<(), String> {
        if !self.is_open(message) {
            return Ok(());
        }
        #[cfg(test)]
        self.reaches(Point::BeforeHanding);
        let handed = now_millis();
        let went = self.with(1, true, |conn| {
            conn.execute(
                "UPDATE taken_messages
                 SET state = 'handing', handed = ?2, conversation = ?3, agent = ?4,
                     sealed = NULL
                 WHERE message = ?1 AND state = 'held'",
                params![message, handed as i64, conversation, agent],
            )
        })?;
        #[cfg(test)]
        self.reaches(Point::AfterHanding);
        #[cfg(test)]
        if self.dead() {
            return Err("the process ended".into());
        }
        if went == 1 {
            if let Some(at) = self.open().get_mut(message) {
                *at = Some(handed);
            }
            Ok(())
        } else {
            Err("that message was sent already".into())
        }
    }

    /// The harness did not take the words this process handed it after all.
    pub(crate) fn unhand(&self, message: &str) -> Result<(), String> {
        let handed = self.open().get(message).copied().flatten();
        self.settle_handed(message, handed, State::Held).map(|_| ())
    }

    /// What became of a message found on its way since `handed`. False where
    /// it has gone on since: whoever moved it knows more.
    pub(crate) fn settle_handed(
        &self,
        message: &str,
        handed: Option<u64>,
        state: State,
    ) -> Result<bool, String> {
        let (held, given) = (state == State::Held, state == State::Given);
        self.with(0, false, |conn| {
            conn.execute(
                "UPDATE taken_messages
                 SET state = ?3,
                     handed = CASE WHEN ?4 THEN NULL ELSE handed END,
                     body = CASE WHEN ?4 THEN body END,
                     given = CASE WHEN ?5 THEN ?6 END
                 WHERE message = ?1 AND state = 'handing' AND handed IS ?2",
                params![
                    message,
                    handed.map(|at| at as i64),
                    state.name(),
                    held,
                    given,
                    now_millis() as i64
                ],
            )
        })
        .map(|changed| changed == 1)
    }

    /// What became of a message, for good. That the agent took it counts
    /// over whatever was thought before.
    pub(crate) fn settle(&self, message: &str, state: State) {
        self.ends(message, state, None);
    }

    /// The same of one that goes to no agent, whose phone is still to be told
    /// `why`. That is kept with it until [`Taken::told`].
    pub(crate) fn settle_untold(&self, message: &str, state: State, why: Why) {
        let until = now_millis() + crate::notifications::NOT_SENT_MS;
        self.ends(message, state, Some(Untold { why, until }));
        #[cfg(test)]
        self.reaches(Point::AfterLetGo);
    }

    /// The messages whose phones an earlier process did not get to tell, in
    /// the order written.
    pub(crate) fn untold(&self) -> Result<Vec<(Row, Untold)>, String> {
        let now = now_millis();
        let kept: Vec<(Row, String)> = self.with(vec![], false, |conn| {
            conn.prepare(&format!(
                "SELECT {COLUMNS}, untold FROM taken_messages
                 WHERE untold IS NOT NULL ORDER BY written, rowid"
            ))?
            .query_map([], |kept| Ok((row(kept)?, kept.get("untold")?)))?
            .collect()
        })?;
        let untold = kept.into_iter().filter_map(|(row, untold)| {
            let untold: Untold = serde_json::from_str(&untold).ok()?;
            (untold.until > now).then_some((row, untold))
        });
        Ok(untold.collect())
    }

    /// What its phone is told of the message is no more this store's to keep.
    pub(crate) fn told(&self, message: &str) {
        self.said(self.with(0, false, |conn| {
            conn.execute(
                "UPDATE taken_messages SET untold = NULL
                 WHERE message = ?1 AND untold IS NOT NULL",
                [message],
            )
        }));
    }

    fn ends(&self, message: &str, state: State, untold: Option<Untold>) {
        #[cfg(test)]
        if state == State::Given {
            self.reaches(Point::BeforeGiven);
        }
        let given = state == State::Given;
        let untold = untold.and_then(|untold| serde_json::to_string(&untold).ok());
        self.said(self.with(0, false, |conn| {
            conn.execute(
                "UPDATE taken_messages
                 SET state = ?2, body = NULL, sealed = NULL,
                     given = CASE WHEN ?3 THEN ?4 END, untold = ?5
                 WHERE message = ?1
                   AND (state IN ('held', 'handing') OR (?3 AND state <> 'given'))",
                params![message, state.name(), given, now_millis() as i64, untold],
            )
        }));
        {
            let mut let_go = self.let_go.lock().unwrap_or_else(|e| e.into_inner());
            if given {
                let_go.remove(message);
            } else {
                let_go.insert(message.to_string());
            }
        }
        self.open().remove(message);
        #[cfg(test)]
        if given {
            self.reaches(Point::AfterGiven);
        }
    }

    /// The row of a message.
    pub(crate) fn row(&self, message: &str) -> Result<Option<Row>, String> {
        self.with(None, false, |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM taken_messages WHERE message = ?1"),
                [message],
                row,
            )
            .optional()
        })
    }

    /// The messages an earlier run of the session left with their words, in
    /// the order written.
    pub(crate) fn left(&self, session: &str) -> Result<Vec<Row>, String> {
        let mut rows = self.waiting(session)?;
        let open = self.open();
        rows.retain(|row: &Row| !open.contains_key(&row.message));
        Ok(rows)
    }

    /// When each message kept here was written, for those that say.
    pub(crate) fn written(&self) -> HashMap<String, u64> {
        self.with(HashMap::new(), false, |conn| {
            conn.prepare("SELECT message, written FROM taken_messages WHERE written IS NOT NULL")?
                .query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as u64)))?
                .collect()
        })
        .unwrap_or_default()
    }

    /// A write after the fact: without it the harness's history still says
    /// what became of the message.
    fn said<T>(&self, wrote: Result<T, String>) {
        if let Err(error) = wrote {
            #[cfg(test)]
            if self.dead() {
                return;
            }
            eprintln!("chord: {error}");
        }
    }

    /// Has the message have come here `by` earlier.
    #[cfg(test)]
    pub(crate) fn age(&self, message: &str, by: Duration) {
        self.with(0, false, |conn| {
            conn.execute(
                "UPDATE taken_messages SET taken = taken - ?2 WHERE message = ?1",
                params![message, by.as_millis() as i64],
            )
        })
        .unwrap();
    }

    /// Has the message have gone to its agent `by` earlier.
    #[cfg(test)]
    pub(crate) fn handed_earlier(&self, message: &str, by: Duration) {
        self.with(0, false, |conn| {
            conn.execute(
                "UPDATE taken_messages SET handed = handed - ?2 WHERE message = ?1",
                params![message, by.as_millis() as i64],
            )
        })
        .unwrap();
    }

    /// Has the message have been signed at `written`.
    #[cfg(test)]
    pub(crate) fn signed_at(&self, message: &str, written: u64) {
        self.with(0, false, |conn| {
            conn.execute(
                "UPDATE taken_messages SET signed = ?2 WHERE message = ?1",
                params![message, written as i64],
            )
        })
        .unwrap();
    }

    /// Has the row not say whose message it is.
    #[cfg(test)]
    pub(crate) fn forget_sender(&self, message: &str) {
        self.with(0, false, |conn| {
            conn.execute(
                "UPDATE taken_messages SET sender = NULL WHERE message = ?1",
                [message],
            )
        })
        .unwrap();
    }

    /// Ends the process, as far as the store can tell, at `point`.
    #[cfg(test)]
    pub(crate) fn dies_at(&self, point: Point) {
        *self.dies.lock().unwrap() = Some((point, false));
    }

    #[cfg(test)]
    pub(crate) fn reaches(&self, at: Point) {
        if let Some((point, dead)) = self.dies.lock().unwrap().as_mut() {
            *dead |= *point == at;
        }
    }

    #[cfg(test)]
    pub(crate) fn dead(&self) -> bool {
        self.dies.lock().unwrap().is_some_and(|(_, dead)| dead)
    }
}

#[path = "taken_answers.rs"]
pub(crate) mod answers;
#[path = "taken_moving.rs"]
pub(crate) mod moving;
#[path = "taken_parts.rs"]
pub(crate) mod parts;

#[cfg(test)]
#[path = "taken_tests.rs"]
mod tests;
