//! The one way in for messages from other devices, and what becomes of
//! those a process that ended left behind.

use std::collections::{HashMap, HashSet};
use std::sync::Weak;
use std::time::Duration;

use super::*;
use chord_link::account_inbox::Why;

use crate::caller::By;
use crate::held_moves::Mark;
use crate::integrated::{Event, Image, MessageSender};
use crate::late::Before;
use crate::mailbox::Checked;
use crate::taken::{
    Body, Found, Incoming, Row, Sender, Signed, State, Taken, Vouched, Waits, TOO_OLD,
};

/// Why a message the agent may have read is not handed over again. A phone
/// knows this answer by its words.
pub(crate) const UNKNOWN: &str = "Chord can't tell whether the agent read the message";

/// Why a message of a phone that was removed is given to no agent.
pub(crate) const REMOVED: &str = "the phone it came from was removed";

/// Why a message that waited here too long is given to no agent.
pub(crate) const WAITED: &str = "it waited for more than 3 days";

/// Why a message that says another device signed it is not taken.
const NOT_ITS_OWN: &str = "the message was signed by another device than the one connected";

/// Why a message kept without the device it is from is given to no agent.
const OF_NOBODY: &str = "Chord can't tell which device the message came from";

const ALREADY: &str = "that message was sent already";

const TOO_FAR_AHEAD: &str = "the message says it was written at a time still to come";
const LET_GO: &str = "the session let go of that message before the agent took it";

/// How long after a session finds an old agent still at work it looks again,
/// and the longest it waits between two looks.
const LOOKS: (Duration, Duration) = (Duration::from_millis(250), Duration::from_secs(5));

/// How long an agent of an earlier process that still runs may take over a
/// message it was handed. One that hangs may never say, so after this it
/// can't be told whether the agent read the message.
const HANGS: Duration = Duration::from_secs(6 * 60 * 60);

/// The agents of earlier processes that still run with a message of a
/// session here, watched in the background until they end.
#[derive(Default)]
pub(super) struct OldAgents {
    core: std::sync::OnceLock<Weak<Core>>,
    /// The agents of each session watched, one thread per session.
    watched: Mutex<HashMap<String, HashSet<String>>>,
}

impl OldAgents {
    fn watched(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashSet<String>>> {
        self.watched.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(all(test, unix))]
    fn watching(&self) -> usize {
        self.watched().len()
    }
}

/// Hands over what the old agents of the session `token` leave as each
/// ends, and has what one keeps for longer than [`HANGS`] settled. It holds
/// the core only while it looks, so it ends with the app.
fn watch(core: &Weak<Core>, token: &str) {
    let mut wait = LOOKS.0;
    loop {
        std::thread::sleep(wait);
        wait = (wait * 2).min(LOOKS.1);
        let Some(core) = core.upgrade() else {
            return;
        };
        let agents = core.old_agents.watched().get(token).cloned();
        let ended: Vec<String> = agents
            .unwrap_or_default()
            .into_iter()
            .filter(|agent| !crate::processes::runs(agent) || core.hangs(token, agent))
            .collect();
        if !ended.is_empty() {
            if let Some(agents) = core.old_agents.watched().get_mut(token) {
                agents.retain(|agent| !ended.contains(agent));
            }
            // A session with no run now looks as its next one starts.
            if let Some(id) = core.live_run(token) {
                core.hand_over_left(&id);
            }
            wait = LOOKS.0;
        }
        let mut watched = core.old_agents.watched();
        if watched.get(token).is_none_or(HashSet::is_empty) {
            watched.remove(token);
            return;
        }
    }
}

/// Whether the agent of `row` had the message for longer than [`HANGS`].
/// Every row on its way says when it went. One that did not would not be
/// taken for one that went long ago.
fn overdue(row: &Row) -> bool {
    row.handed.is_some_and(|handed| {
        crate::integrated::now_millis().saturating_sub(handed) > HANGS.as_millis() as u64
    })
}

/// Where a session's harness keeps its histories.
struct Place {
    agent: String,
    project: PathBuf,
    cwd: Option<PathBuf>,
    config_dir: Option<String>,
}

/// Whether words read as a slash command rather than a path.
fn commands(text: &str) -> bool {
    text.trim_start()
        .strip_prefix('/')
        .and_then(|name| name.split_whitespace().next())
        .is_some_and(|name| !name.contains('/'))
}

/// Why what became of the message of `row` is not known.
fn unknown(row: &Row) -> &'static str {
    if row.of_nobody() {
        OF_NOBODY
    } else {
        UNKNOWN
    }
}

fn holds(history: &crate::integrated::History, message: &str) -> bool {
    history
        .items
        .iter()
        .any(|said| matches!(&said.event, Event::Message { message: id, .. } if id == message))
}

/// What [`Core::integrated_taken`] answers.
#[derive(Debug, Default, serde::Serialize)]
pub struct TakenStates {
    /// The state of each message asked about that is known here.
    pub states: HashMap<String, State>,
    /// Why each of those that are held goes to no agent yet, where it is
    /// for more than its session.
    pub waits: HashMap<String, Waits>,
    /// The device of the machine each of those that left with their session
    /// went to, which is asked what became of it.
    pub moved: HashMap<String, String>,
}

impl Core {
    /// Gives the core itself, for what it does in the background.
    pub(crate) fn knows_itself(self: &Arc<Self>) {
        let _ = self.old_agents.core.set(Arc::downgrade(self));
    }

    /// Watches `agents`, which still run with messages of the session
    /// `token`, and hands those over once they ended.
    fn watch_old(&self, token: &str, agents: HashSet<String>) {
        let Some(core) = self.old_agents.core.get().cloned() else {
            return;
        };
        if agents.is_empty() {
            return;
        }
        let mut watched = self.old_agents.watched();
        if let Some(already) = watched.get_mut(token) {
            already.extend(agents);
            return;
        }
        let session = token.to_string();
        let thread = std::thread::Builder::new()
            .name("old-agents".into())
            .spawn(move || watch(&core, &session));
        match thread {
            Ok(_) => {
                watched.insert(token.to_string(), agents);
            }
            Err(error) => eprintln!("chord: an old agent is not watched: {error}"),
        }
    }

    /// Whether the old agent `agent` keeps a message of the session `token`
    /// for longer than it may.
    fn hangs(&self, token: &str, agent: &str) -> bool {
        let left = self
            .integrated
            .taken
            .as_ref()
            .map(|taken| taken.left(token));
        left.and_then(Result::ok).is_some_and(|rows| {
            rows.iter().any(|row| {
                row.state == State::Handing && row.agent.as_deref() == Some(agent) && overdue(row)
            })
        })
    }

    /// Takes in a message for the session `id`, from another device where
    /// one is calling, and hands it to the agent. A device's message is
    /// taken at most once, whichever way and however often it comes, also
    /// where this process or an earlier one ended partway. `written` is
    /// when the device says it was written, in milliseconds, and `signed`
    /// what the account knows it by, for one its phone leaves in the
    /// mailbox too. `after` is the message the phone wrote before it: while
    /// that waits here or in the mailbox, this one waits behind it.
    #[allow(clippy::too_many_arguments)]
    pub fn integrated_take_in(
        &self,
        id: &str,
        message: &str,
        text: &str,
        images: &[Image],
        answering: &[String],
        sender: Option<MessageSender>,
        written: Option<u64>,
        signed: Option<&Signed>,
        after: Option<&str>,
        request: Option<&str>,
    ) -> Result<(), String> {
        let request = request.filter(|_| sender.is_none());
        let (Some(by), Some(taken)) = (crate::caller::current(), &self.integrated.taken) else {
            return self.integrated_send_written(
                id, message, text, images, answering, sender, None, request,
            );
        };
        let device = crate::caller::device();
        if signed.is_some_and(|signed| device.as_ref() != Some(&signed.from)) {
            return Err(NOT_ITS_OWN.into());
        }
        let token = crate::integrated::token(&self.integrated, id);
        let signed =
            signed.filter(|signed| written.is_some() && crate::mailbox::names(message, signed));
        if signed.is_some_and(|signed| crate::mailbox::too_far_ahead(signed.written)) {
            return Err(TOO_FAR_AHEAD.into());
        }
        if signed.is_some() && token.is_none() {
            // The one in the mailbox names the session to start.
            return Err("the session does not run".into());
        }
        let session = token.unwrap_or_else(|| id.to_string());
        let run = self.run(id).ok();
        // A run that had it takes no message under that id again. An older
        // phone that hears so reads what became of it.
        let had = crate::integrated::given(&self.integrated, id, message);
        let (again, older_had) = (written.is_none() && !had, written.is_none() && had);
        // A phone's clock may be ahead of this machine's.
        let written = written
            .filter(|_| sender.is_none())
            .map(|at| at.min(crate::integrated::now_millis()));
        let incoming = Incoming {
            message,
            session: &session,
            harness: run.as_ref().map_or("", |run| &run.agent),
            written,
            again,
            signed,
            device: device.as_deref(),
            after: after.filter(|_| written.is_some() && device.is_some()),
            body: Body {
                user_request: request.map(str::to_owned),
                text: text.to_string(),
                images: images.to_vec(),
                answering: answering.to_vec(),
                by,
            },
        };
        let mut found = taken.take(&incoming)?;
        if found == Found::Known(State::Handing) && !taken.is_open(message) {
            if let Some(row) = taken.row(message)? {
                self.settle_left(taken, &row);
                found = taken.take(&incoming)?;
            }
        }
        match found {
            Found::Ours => {}
            Found::Left if self.held_for_move(&session).is_some() => {
                // It goes along with its session, or waits here again.
                taken.leave(message);
                return Err(ALREADY.into());
            }
            Found::Left => {
                let row = taken.row(message).ok().flatten();
                if row.is_some_and(|row| self.has(&row)) {
                    taken.settle(message, State::Given);
                    return Err(ALREADY.into());
                }
            }
            Found::Known(_) if older_had => return Err(ALREADY.into()),
            Found::Known(State::Unknown) => return Err(UNKNOWN.into()),
            Found::Known(State::Passed | State::Refused) => return Err(LET_GO.into()),
            Found::Known(State::Held | State::Handing | State::Given | State::Moved) => {
                return Err(ALREADY.into())
            }
        }
        // One the agent has answered so above, however old it is.
        let row = taken.row(message)?;
        if let Some(row) = row.filter(Row::too_old) {
            self.let_go(taken, &row, State::Passed, Why::Waited);
            self.one_may_follow();
            let left = found == Found::Left;
            return Err(if left { LET_GO } else { TOO_OLD }.into());
        }
        if signed.is_some_and(|signed| !self.claims(message, signed)) {
            return Err(LET_GO.into());
        }
        if self.waits_behind(taken, message)? {
            return Ok(());
        }
        let sent = self.send_taken(id, message, &incoming.body, sender, written);
        if let Err(error) = &sent {
            if crate::integrated::given(&self.integrated, id, message) {
                return sent;
            }
            if signed.is_none() {
                taken.forget(message);
            } else if self.waits_on(taken, id, message, error) {
                // The account counts it as this machine's by now.
                return Ok(());
            } else {
                match taken.row(message)? {
                    Some(row) => self.let_go(taken, &row, State::Refused, Why::Refused),
                    None => taken.settle(message, State::Refused),
                }
            }
        }
        self.one_may_follow();
        sent
    }

    /// Leaves a message that just came to the mailbox's thread where the
    /// one its phone wrote before it still waits. False where it goes now.
    fn waits_behind(&self, taken: &Taken, message: &str) -> Result<bool, String> {
        if self.mailbox.get().is_none() {
            return Ok(false);
        }
        let Some(row) = taken.row(message)? else {
            return Ok(false);
        };
        if self.waits_for(taken, &row)?.is_none() {
            return Ok(false);
        }
        taken.leave(message);
        self.mail_waits(taken, message);
        self.mail_may_wait();
        Ok(true)
    }

    /// A message went, or goes to no agent: the one written after it may go.
    fn one_may_follow(&self) {
        if let Some(mailbox) = self.mailbox.get() {
            mailbox.sessions_changed();
        }
    }

    /// Whether a message that did not go waits for the session's next run,
    /// which it does where the run and not the message was why.
    fn waits_on(&self, taken: &Taken, id: &str, message: &str, error: &str) -> bool {
        // One going back to the machine it came from may stay after all.
        let run_goes = !self.integrated.running(id)
            || error == crate::integrated::GOING_BACK
            || self.goes_on_here(id).is_err();
        if run_goes && self.stays_behind(taken, message) {
            return false;
        }
        if run_goes {
            // The words went nowhere, so the next run is handed them.
            if let Err(error) = taken.unhand(message) {
                eprintln!("chord: {error}");
            }
            taken.leave(message);
        }
        run_goes
    }

    /// The record of the move the session `token` is held here for, where it
    /// is. One that does not read holds the session as well.
    pub(crate) fn held_for_move(&self, token: &str) -> Option<Option<Mark>> {
        let home = self.home()?;
        match crate::held_moves::read(home, token) {
            Ok(mark) => mark.map(Some),
            Err(_) => Some(None),
        }
    }

    /// Whether the message waits here with a session that is held for a
    /// move, so that it may be on its way to another machine.
    pub(crate) fn leaves_with(&self, taken: &Taken, message: &str) -> bool {
        let row = taken.row(message).ok().flatten();
        row.is_some_and(|row| {
            matches!(row.state, State::Held | State::Handing)
                && self.held_for_move(&row.session).is_some()
        })
    }

    /// Whether the session of a message leaves this machine, or has left
    /// it, without the message.
    fn stays_behind(&self, taken: &Taken, message: &str) -> bool {
        let Ok(Some(row)) = taken.row(message) else {
            return false;
        };
        match self.held_for_move(&row.session) {
            Some(Some(mark)) => !mark.queue.iter().any(|one| one["message"] == message),
            Some(None) => false,
            None => self.continues_on(&row.session).is_some(),
        }
    }

    /// Settles what can be settled of the messages of the session `token`
    /// before it is frozen for a move. False while an old agent may still
    /// read one of them, which `now` ends: nobody can tell of it then.
    pub(super) fn settle_before_move(&self, token: &str, now: bool) -> Result<bool, String> {
        let Some(taken) = &self.integrated.taken else {
            return Ok(true);
        };
        if let Some(mailbox) = self.mailbox.get() {
            mailbox.claims_owed(self, taken, token)?;
        }
        let mut settled = true;
        for row in taken.left(token)? {
            let (mut state, mut here) = self.settle_left(taken, &row);
            if state == State::Handing && now {
                here = taken.settle_handed(&row.message, row.handed, State::Unknown)?;
                state = State::Unknown;
            }
            settled &= state != State::Handing;
            if let Some(id) = self.live_run(token).filter(|_| here) {
                if state == State::Unknown {
                    self.tell_left(&id, &row, unknown(&row));
                }
            }
        }
        Ok(settled)
    }

    /// Hands the run `id` the message of `entry`, which came with the
    /// session `token` as that moved here. It is written down first, and
    /// from then on it goes as any other that waits here. The account is
    /// asked about its phone for each message anew. The phones it gave no
    /// answer for are in `silent`, whose other messages wait unasked. An error says why the entry is still
    /// needed.
    pub(super) fn deliver_moved(
        &self,
        taken: &Taken,
        id: &str,
        token: &str,
        entry: &serde_json::Value,
        silent: &mut HashSet<String>,
    ) -> Result<(), String> {
        let row = taken
            .arrived(token, &self.harness_of(id), entry)?
            .ok_or("it could not be written down")?;
        if taken.is_open(&row.message) {
            return Ok(());
        }
        match self.settle_left(taken, &row) {
            (State::Held, _) => {}
            (State::Unknown, true) => {
                self.tell_left(id, &row, unknown(&row));
                return Ok(());
            }
            _ => return Ok(()),
        }
        // Without a mailbox nothing looks again at one that waits.
        if self.mailbox.get().is_some() && self.waits_for(taken, &row)?.is_some() {
            self.hand_over(taken, id, &row);
            return Ok(());
        }
        let vouched = match &row.sender {
            Sender::Device(phone) if silent.contains(phone) => Vouched::Unknown(Waits::Account),
            Sender::Device(phone) => {
                let vouched = taken.ask_of_moved(phone);
                if matches!(vouched, Vouched::Unknown(_)) {
                    silent.insert(phone.clone());
                }
                vouched
            }
            _ => Vouched::Yes,
        };
        match vouched {
            Vouched::Yes => self.give(taken, id, &row),
            Vouched::Removed => self.drop_removed(taken, &row),
            // The mailbox's thread asks again.
            Vouched::Unknown(_) => self.hand_over(taken, id, &row),
        }
        Ok(())
    }

    /// Hands the run `id` the one message `checked` is of, whose phone the
    /// account said just now was not removed.
    pub(crate) fn hand_over_checked(&self, taken: &Taken, id: &str, checked: Checked) {
        match taken.row(checked.message()) {
            Ok(Some(row)) => match self.settle_left(taken, &row) {
                (State::Held, _) => self.give(taken, id, &row),
                (State::Unknown, true) => self.tell_left(id, &row, unknown(&row)),
                _ => {}
            },
            Ok(None) => {}
            Err(error) => eprintln!("chord: {error}"),
        }
    }

    /// A message waits here whose phone was removed. It goes to no agent.
    pub(crate) fn drop_removed(&self, taken: &Taken, row: &Row) {
        taken.settle(&row.message, State::Passed);
        if let Some(id) = self.live_run(&row.session) {
            self.tell_left(&id, row, REMOVED);
        }
    }

    /// Settles a message that goes to no agent, and has its phone told `why`.
    pub(crate) fn let_go(&self, taken: &Taken, row: &Row, state: State, why: Why) {
        taken.settle_untold(&row.message, state, why);
        self.row_not_sent(row, why);
    }

    /// Settles a message that waited here too long, which goes to no agent.
    /// False where a run has it.
    pub(crate) fn drop_old(&self, taken: &Taken, row: &Row) -> bool {
        if !taken.claim(&row.message) {
            return false;
        }
        self.passed_old(taken, row);
        true
    }

    /// The same for one the caller claimed here.
    fn passed_old(&self, taken: &Taken, row: &Row) {
        self.let_go(taken, row, State::Passed, Why::Waited);
        if let Some(id) = self.live_run(&row.session) {
            self.tell_left(&id, row, WAITED);
        }
    }

    /// Drops the messages of removed phones that the run `id` has and its
    /// agent has not taken, where the account answers.
    pub(crate) fn drop_removed_open(&self, id: &str) {
        let (Some(taken), Some(token)) = (
            &self.integrated.taken,
            crate::integrated::token(&self.integrated, id),
        ) else {
            return;
        };
        let mut said = HashMap::new();
        for row in taken.in_the_mail().unwrap_or_default() {
            let asks = Some(&row)
                .filter(|row| row.session == token)
                .and_then(|row| taken.asks_first(&row.message));
            let Some(asks) = asks else {
                continue;
            };
            let said = said.entry(asks).or_insert_with_key(|asks| taken.ask(asks));
            if *said == Vouched::Removed {
                crate::integrated::drop_removed(&self.integrated, id, &row.message);
            }
        }
    }

    /// Why the message of `row` goes to no agent before the account was
    /// asked for it or of its phone. `None` where nothing is to be asked.
    fn waits(&self, row: &Row) -> Option<Waits> {
        if row.unclaimed() {
            return Some(Waits::Claim);
        }
        row.needs_check().then(|| {
            let closed = self.mailbox.get().is_some_and(|mailbox| !mailbox.is_open());
            if closed && !row.along {
                Waits::Closed
            } else {
                Waits::Account
            }
        })
    }

    /// Takes back a message its phone asked the account for after this
    /// machine had it, where the agent has not read it.
    pub(crate) fn take_back_mailed(&self, taken: &Taken, message: &str) {
        let Ok(Some(row)) = taken.row(message) else {
            return;
        };
        if row.state != State::Held || self.take_back_left(message) {
            return;
        }
        let by = By {
            client: String::new(),
            label: row.label,
        };
        if let Some(id) = self.live_run(&row.session) {
            // One the agent has by now stays, as its phone is told.
            let _ = crate::caller::acting(Some(by), || self.integrated_withdraw(&id, message));
        }
    }

    /// Whether the session is known not to be on this machine. Nothing is
    /// known while no window tells its sessions, or where the store they are
    /// kept in is not there to be read.
    pub(crate) fn lacks_session(&self, token: &str) -> bool {
        let headless = self
            .integrated
            .notifications
            .as_ref()
            .is_some_and(|host| host.daemon);
        let held = self.sessions_held();
        (self.sessions_held.window_tells() || headless)
            && !held.iter().any(|row| row.token == token)
            && self.live_run(token).is_none()
            && self.continues_on(token).is_none()
            && self
                .session_store_get()
                .is_ok_and(|kept| kept.stored && !kept.unreadable)
    }

    /// Takes back a message of the session `token`, run by `id` where it
    /// runs, for the device that signed it. An answer says that no agent is
    /// given it, by whichever way it still comes: one never seen here is
    /// refused from now on. An error says nothing of the kind.
    pub fn integrated_take_back(
        &self,
        id: &str,
        token: &str,
        message: &str,
        signed: &Signed,
    ) -> Result<(), String> {
        if crate::caller::device().as_ref() != Some(&signed.from) {
            return Err(NOT_ITS_OWN.into());
        }
        let Some(taken) = &self.integrated.taken else {
            return self.integrated_withdraw(id, message);
        };
        // An answer that comes meanwhile finds what was written of it here.
        let hold = taken
            .hold_answer(message)
            .ok_or("that answer is being given")?;
        if let Some(answer) = self.take_back_answer(taken, message) {
            return answer;
        }
        taken.never(message, token, signed)?;
        drop(hold);
        self.one_may_follow();
        match taken.row(message)?.map(|row| row.state) {
            Some(State::Passed | State::Refused) => Ok(()),
            _ => self.integrated_withdraw(id, message),
        }
    }

    /// What became of a message no run of this process has, as far as can
    /// be told now.
    pub(crate) fn fate_of(&self, row: &Row) -> State {
        match row.state {
            State::Handing => self.fate(row),
            state => state,
        }
    }

    /// The harness of the run `id`, empty where that is gone.
    pub(crate) fn harness_of(&self, id: &str) -> String {
        self.run(id).map(|run| run.agent).unwrap_or_default()
    }

    fn send_taken(
        &self,
        id: &str,
        message: &str,
        body: &Body,
        sender: Option<MessageSender>,
        written: Option<u64>,
    ) -> Result<(), String> {
        let written = written.map(|at| (at, self.missed_before(id, at)));
        self.integrated_send_written(
            id,
            message,
            &body.text,
            &body.images,
            &body.answering,
            sender,
            written,
            body.user_request.as_deref(),
        )
    }

    /// What became of the messages `messages` that other devices sent to
    /// the session `token`. One that waits here for a run is handed over
    /// where the session has one.
    pub fn integrated_taken(
        &self,
        token: &str,
        messages: &[String],
    ) -> Result<TakenStates, String> {
        let mut said = TakenStates::default();
        let Some(taken) = &self.integrated.taken else {
            return Ok(said);
        };
        let live = self.live_run(token);
        let mut came = None;
        for message in messages {
            if let Some(answer) = taken.answer(message)? {
                if answer.session == token {
                    said.states.insert(message.clone(), answer.state);
                }
                continue;
            }
            let row = taken.row(message)?.filter(|row| row.session == token);
            // One that came along with the session has its row here only
            // once the next run is started.
            if row.as_ref().is_none_or(|row| row.state == State::Moved)
                && came
                    .get_or_insert_with(|| self.came_along(token))
                    .contains(message)
            {
                said.states.insert(message.clone(), State::Held);
                continue;
            }
            let Some(row) = row else {
                continue;
            };
            if let (State::Moved, Some(to)) = (row.state, &row.went) {
                said.moved.insert(message.clone(), to.clone());
            }
            let state = if taken.is_open(message) {
                row.state
            } else {
                match (self.settle_left(taken, &row).0, &live) {
                    (State::Held, Some(id)) if row.body.is_some() => {
                        self.hand_over(taken, id, &row);
                        taken.row(message)?.map_or(State::Held, |row| row.state)
                    }
                    // Only the device has the words, and sends it again.
                    (State::Held, _) if row.body.is_none() && row.sealed.is_none() => continue,
                    (state, _) => state,
                }
            };
            if state == State::Held && !taken.is_open(message) {
                if let Some(waits) = self.waits(&row) {
                    said.waits.insert(message.clone(), waits);
                }
            }
            said.states.insert(message.clone(), state);
        }
        Ok(said)
    }

    /// The messages of other devices that came along with the session
    /// `token` and wait for its next run.
    fn came_along(&self, token: &str) -> HashSet<String> {
        let queue = self
            .home
            .as_ref()
            .map(|home| crate::held_moves::queued(home, token));
        queue
            .and_then(Result::ok)
            .unwrap_or_default()
            .iter()
            .filter(|entry| crate::taken::moving::device_of(entry).is_some())
            .filter_map(|entry| Some(entry["message"].as_str()?.to_string()))
            .collect()
    }

    /// Hands the run `id` the messages an earlier run of its session left,
    /// in the order written, and tells of those that may have been read. One
    /// whose agent still runs is looked at again once that ends.
    pub(crate) fn hand_over_left(&self, id: &str) {
        let (Some(taken), Some(token)) = (
            &self.integrated.taken,
            crate::integrated::token(&self.integrated, id),
        ) else {
            return;
        };
        let rows = taken.left(&token).unwrap_or_else(|error| {
            eprintln!("chord: {error}");
            vec![]
        });
        let mut old = HashSet::new();
        for row in rows {
            match self.settle_left(taken, &row) {
                (State::Held, _) => self.hand_over(taken, id, &row),
                (State::Unknown, true) => self.tell_left(id, &row, unknown(&row)),
                (State::Handing, _) => old.extend(row.agent),
                _ => {}
            }
        }
        self.watch_old(&token, old);
        if let Some(mailbox) = self.mailbox.get() {
            mailbox.sessions_changed();
        }
    }

    /// Hands over what was left as the session of `run` went back, which
    /// takes no message until it has, whether or not it did.
    pub(super) fn hand_over_left_going_back(&self, run: &Run) {
        let token = run.token.as_deref().map(str::trim);
        if let Some(id) = token.and_then(|token| self.live_run(token)) {
            self.hand_over_left(&id);
        }
    }

    /// Takes back a message that waits here for its session's next run.
    /// False where no such message does.
    pub(super) fn take_back_left(&self, message: &str) -> bool {
        let Some(taken) = &self.integrated.taken else {
            return false;
        };
        let row = taken.row(message).ok().flatten();
        let left = taken.claim(message);
        if left && self.leaves_with(taken, message) {
            taken.leave(message);
            return false;
        }
        if left {
            taken.settle(message, State::Passed);
            if let Some(id) = row.and_then(|row| self.live_run(&row.session)) {
                crate::integrated::left_taken_back(&self.integrated, &id, message);
            }
            self.one_may_follow();
        }
        left
    }

    /// Hands the run `id` a message that waits here. One from the mailbox,
    /// or left by an earlier process, is given by the mailbox's thread once
    /// the account said that its phone was not removed, and the windows are
    /// told that it waits for that.
    fn hand_over(&self, taken: &Taken, id: &str, row: &Row) {
        if !row.needs_check() {
            return self.give(taken, id, row);
        }
        self.tell_waits(id, row);
        self.mail_may_wait();
    }

    /// Tells the windows of the run `id` why the message of `row` waits.
    fn tell_waits(&self, id: &str, row: &Row) {
        if let (Some(waits), Some(body)) = (self.waits(row), &row.body) {
            crate::caller::acting(Some(body.by.clone()), || {
                crate::integrated::left_waiting(
                    &self.integrated,
                    id,
                    &row.message,
                    &body.text,
                    &body.images,
                    row.written,
                    waits,
                )
            });
        }
    }

    /// The account could not say whether the phone of the held message
    /// `message` was removed: the windows of its session are told.
    pub(crate) fn mail_waits(&self, taken: &Taken, message: &str) {
        let Ok(Some(row)) = taken.row(message) else {
            return;
        };
        if row.state != State::Held || taken.is_open(message) {
            return;
        }
        if let Some(id) = self.live_run(&row.session) {
            self.tell_waits(&id, &row);
        }
    }

    /// Gives the run `id` a message whose sender needs no more asking.
    fn give(&self, taken: &Taken, id: &str, row: &Row) {
        let Some(body) = &row.body else {
            return;
        };
        if !taken.claim(&row.message) {
            return;
        }
        if self.has(row) {
            taken.settle(&row.message, State::Given);
            return;
        }
        if row.too_old() {
            return self.passed_old(taken, row);
        }
        let owed = row.claim.as_ref().filter(|claim| claim.owed);
        if owed.is_some_and(|claim| !self.claims(&row.message, &claim.signed)) {
            return;
        }
        let sent = crate::caller::acting(Some(body.by.clone()), || {
            self.send_taken(id, &row.message, body, None, row.written)
        });
        if let Err(error) = sent {
            if crate::integrated::given(&self.integrated, id, &row.message) {
                return;
            }
            if !self.waits_on(taken, id, &row.message, &error) {
                self.let_go(taken, row, State::Refused, Why::Refused);
                self.tell_left(id, row, &error);
            }
        }
    }

    fn tell_left(&self, id: &str, row: &Row, error: &str) {
        let Some(body) = &row.body else {
            return;
        };
        crate::caller::acting(Some(body.by.clone()), || {
            crate::integrated::left_behind(
                &self.integrated,
                id,
                &row.message,
                &body.text,
                &body.images,
                row.written,
                error,
            )
        });
    }

    /// The state of a message no run of this process has, with one found on
    /// its way to the agent held against the harness's own history first,
    /// and whether it was this call that settled it. One that waits and
    /// does not say whose it is can be asked about nowhere, so it is not
    /// given and its phone is told that it is not known.
    fn settle_left(&self, taken: &Taken, row: &Row) -> (State, bool) {
        if row.of_nobody() {
            if !taken.claim(&row.message) {
                return (row.state, false);
            }
            taken.settle(&row.message, State::Unknown);
            return (State::Unknown, true);
        }
        if row.state != State::Handing {
            return (row.state, false);
        }
        let state = self.fate(row);
        if state == State::Handing {
            return (state, false);
        }
        match taken.settle_handed(&row.message, row.handed, state) {
            Ok(true) => (state, true),
            Ok(false) => {
                let now = taken.row(&row.message).ok().flatten();
                (now.map_or(State::Handing, |row| row.state), false)
            }
            Err(error) => {
                eprintln!("chord: {error}");
                (State::Handing, false)
            }
        }
    }

    /// Whether the session's history has the message under its id.
    fn has(&self, row: &Row) -> bool {
        let Some(place) = self.place_of(row) else {
            return false;
        };
        self.conversations(row)
            .iter()
            .filter_map(|conversation| self.history_of(&place, conversation))
            .any(|history| holds(&history, &row.message))
    }

    /// What became of a message whose process ended as it was handed over:
    /// `held` only where the history shows the agent does not have it,
    /// `handing` while the agent it went to still runs, and `unknown` once
    /// that had it for longer than [`HANGS`].
    fn fate(&self, row: &Row) -> State {
        let read = || -> Vec<Option<crate::integrated::History>> {
            let Some(place) = self.place_of(row) else {
                return vec![];
            };
            self.conversations(row)
                .iter()
                .map(|conversation| self.history_of(&place, conversation))
                .collect()
        };
        let found = |histories: &[Option<crate::integrated::History>]| {
            histories
                .iter()
                .flatten()
                .any(|history| holds(history, &row.message))
        };
        if found(&read()) {
            return State::Given;
        }
        if row.agent.as_deref().is_some_and(crate::processes::runs) {
            if overdue(row) {
                return State::Unknown;
            }
            return State::Handing;
        }
        // The agent may have written it as it ended, after the read above.
        let histories = read();
        if found(&histories) {
            return State::Given;
        }
        // A harness may write a command as something else, or not at all.
        let command = row.body.as_ref().is_some_and(|body| commands(&body.text));
        if command || row.conversation.is_none() || histories.is_empty() {
            return State::Unknown;
        }
        let handed = row.handed.unwrap_or(0);
        let lacks = |history: &crate::integrated::History| {
            let reaches =
                !history.cut || history.items.first().is_some_and(|said| said.at < handed);
            reaches && !self.said_under_another_id(row, history, handed)
        };
        if histories
            .iter()
            .all(|history| history.as_ref().is_some_and(lacks))
        {
            State::Held
        } else {
            State::Unknown
        }
    }

    /// Whether the history has the message's words since it was handed
    /// over, as a harness that keeps ids of its own writes them. Words that
    /// are not known may be any.
    fn said_under_another_id(
        &self,
        row: &Row,
        history: &crate::integrated::History,
        handed: u64,
    ) -> bool {
        // The harness's clock is this machine's, read to the second by some.
        let since = handed.saturating_sub(1_000);
        history.items.iter().any(|said| {
            let Event::Message { text, .. } = &said.event else {
                return false;
            };
            said.at >= since
                && row.body.as_ref().is_none_or(|body| {
                    let text = text.as_deref().unwrap_or_default();
                    text.trim_end().ends_with(body.text.trim())
                })
        })
    }

    /// The conversations a message may be in: the one it was handed over in,
    /// where that was known, and those its session went on in since.
    fn conversations(&self, row: &Row) -> Vec<String> {
        let live = self.live_run(&row.session);
        let run = live.as_deref().and_then(|id| self.run(id).ok());
        let held = self.sessions_held();
        let held = held.into_iter().find(|held| held.token == row.session);
        let mut all: Vec<String> = vec![];
        for conversation in [
            row.conversation.clone(),
            run.and_then(|run| run.session),
            live.and_then(|id| crate::integrated::conversation(&self.integrated, &id).ok()),
            held.and_then(|held| held.conversation),
        ]
        .into_iter()
        .flatten()
        {
            if !all.contains(&conversation) {
                all.push(conversation);
            }
        }
        all
    }

    /// Where the histories of a message's session are.
    fn place_of(&self, row: &Row) -> Option<Place> {
        let run = {
            let runs = self
                .runs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            runs.values()
                .filter(|run| run.agent == row.harness)
                .find(|run| run.token.as_deref().map(str::trim) == Some(row.session.as_str()))
                .cloned()
        };
        if let Some(run) = run {
            return Some(Place {
                agent: run.agent,
                project: run.project,
                cwd: run.cwd,
                config_dir: run.config_dir,
            });
        }
        let held = self
            .sessions_held()
            .into_iter()
            .find(|held| held.token == row.session && held.harness == row.harness)?;
        let config_dir = match held.harness_account.as_deref() {
            Some(name) => self.account_dir(name, &held.harness).ok()?,
            None => None,
        };
        Some(Place {
            agent: held.harness,
            project: PathBuf::from(held.project),
            cwd: held.cwd.map(PathBuf::from),
            config_dir,
        })
    }

    fn history_of(&self, place: &Place, conversation: &str) -> Option<crate::integrated::History> {
        self.integrated_history(
            &place.agent,
            &place.project,
            place.cwd.as_deref(),
            conversation,
            place.config_dir.as_deref(),
        )
        .ok()
        .flatten()
    }

    /// What the session went through between `written` and the run it is
    /// in, by its history.
    fn missed_before(&self, id: &str, written: u64) -> Before {
        let Some(resumed) = crate::integrated::resumed_at(&self.integrated, id)
            .filter(|resumed| *resumed > written)
        else {
            return Before::default();
        };
        let Some(history) = self.run(id).ok().and_then(|run| {
            self.integrated_history(
                &run.agent,
                &run.project,
                run.cwd.as_deref(),
                run.session.as_deref()?,
                run.config_dir.as_deref(),
            )
            .ok()
            .flatten()
        }) else {
            return Before::default();
        };
        let mut before = Before::default();
        for said in history.items.iter().filter(|said| said.at < resumed) {
            match &said.event {
                Event::TurnEnded { .. } if said.at > written => before.turns += 1,
                Event::Message {
                    sender: None | Some(None),
                    written: at,
                    ..
                } if at.unwrap_or(said.at) > written => before.newer += 1,
                _ => {}
            }
        }
        before
    }

    /// Adds when the messages of a history were written, where a device
    /// said.
    pub(super) fn history_written(&self, history: &mut crate::integrated::History) {
        let Some(taken) = &self.integrated.taken else {
            return;
        };
        let times = taken.written();
        if times.is_empty() {
            return;
        }
        for said in &mut history.items {
            if let Event::Message {
                message, written, ..
            } = &mut said.event
            {
                *written = times.get(message).copied();
            }
        }
    }
}

#[cfg(all(test, unix))]
#[path = "api_taken_tests.rs"]
mod tests;
