//! Host-owned waits. A wait exists even when no phone wants an event.
//! The durable transition and its outgoing work share a transaction.
use crate::account_crypto::{
    envelope::{seal_named, NamedNotification},
    keyring::EpochKeys,
    wire::*,
};
use rusqlite::{params, Connection, OptionalExtension, Result, Transaction, TransactionBehavior};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod delivery;
mod not_sent;
pub(crate) use not_sent::NOT_SENT_MS;
mod outbox;
mod source;
#[cfg(test)]
mod tests;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Choices {
    /// The phone whose choices these are.
    #[serde(skip)]
    phone: Option<Id>,
    on: bool,
    question: Option<bool>,
    permission: Option<bool>,
    #[serde(rename = "conductQuestions")]
    conduct: bool,
    finished: Option<bool>,
    text: Option<bool>,
    machines: Vec<String>,
    #[serde(deserialize_with = "chord_link::account_inbox::folder_choices")]
    projects: BTreeMap<String, Vec<String>>,
}

type Projects = Box<dyn Fn(&str) -> Option<Vec<String>> + Send + Sync>;

struct Account {
    account: Id,
    host: Id,
    keys: EpochKeys,
    phones: Vec<Choices>,
    projects: Projects,
}
impl Account {
    fn wants(&self, path: &str, kind: NotificationKind, conduct: bool) -> Option<(String, bool)> {
        if self.phones.is_empty() {
            return None;
        }
        let ids = (self.projects)(path)?;
        let host = self.host.to_string();
        let mut text = None;
        for phone in &self.phones {
            let enabled = match kind {
                NotificationKind::Question => phone.question,
                NotificationKind::Permission => phone.permission,
                NotificationKind::Finished => phone.finished,
                NotificationKind::Unknown => return None,
            };
            if phone.on
                && (!conduct || phone.conduct)
                && enabled != Some(false)
                && !phone.machines.contains(&host)
                && !phone
                    .projects
                    .get(&host)
                    .is_some_and(|off| ids.iter().any(|id| off.contains(id)))
            {
                text = Some(text.unwrap_or(false) || phone.text.unwrap_or(true));
            }
        }
        Some((ids.first()?.clone(), text?))
    }
}

#[derive(Clone)]
struct Session {
    token: String,
    project: String,
    harness: String,
    title: String,
    starter: Option<String>,
}
#[derive(Clone)]
struct Wait {
    session: Session,
    kind: NotificationKind,
    request: String,
    text: Option<String>,
    presentation: Option<serde_json::Value>,
}
impl Wait {
    fn conversation(&self) -> &str {
        self.session
            .starter
            .as_deref()
            .unwrap_or(&self.session.token)
    }
}

struct Pending {
    check_input: bool,
    due: u64,
    wait: Wait,
    turn: Option<i64>,
    expires: u64,
}
#[derive(Default)]
struct Quiet {
    discovering: bool,
    idle: Option<Arc<dyn Fn() -> u64 + Send + Sync>>,
    open: HashMap<(String, String), u64>,
    pending: Vec<Pending>,
    not_sent: Vec<not_sent::Unsent>,
}
impl Quiet {
    /// A request can appear in the session itself and in its starter's dock.
    fn open_until(&self, wait: &Wait) -> u64 {
        self.open
            .iter()
            .filter(|((token, _), _)| token == &wait.session.token || token == wait.conversation())
            .map(|(_, expiry)| *expiry)
            .max()
            .unwrap_or_default()
    }
}

pub(crate) struct Host {
    home: std::path::PathBuf,
    pub(crate) instance: std::sync::OnceLock<String>,
    hosting: std::path::PathBuf,
    chats: std::path::PathBuf,
    chat_tokens: Mutex<std::collections::HashSet<String>>,
    pub(crate) daemon: bool,
    inventory: std::sync::OnceLock<()>,
    held: Mutex<Option<(Id, Option<EpochKeys>)>>,
    sender: std::sync::OnceLock<std::thread::Thread>,
    timer: std::sync::OnceLock<std::thread::Thread>,
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    sync: Mutex<delivery::SyncState>,
    refresh: std::sync::atomic::AtomicBool,
    input: std::sync::atomic::AtomicU64,
    db: Mutex<Connection>,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    quiet: Mutex<Quiet>,
    /// Where it is kept which messages phones are still to be told of.
    taken: std::sync::OnceLock<std::sync::Weak<crate::taken::Taken>>,
    account: Mutex<Option<Arc<Account>>>,
    runs: Mutex<HashMap<String, source::Run>>,
    /// Session tokens whose alerts survive idle expiry while the row is held.
    idle_stops: Mutex<std::collections::HashSet<String>>,
}
fn clean(text: &str, limit: usize) -> String {
    let mut line = String::new();
    for c in text.chars().filter(|c| !c.is_control()) {
        if line.len() + c.len_utf8() > limit {
            break;
        }
        line.push(c);
    }
    line
}

impl Host {
    pub(crate) fn new(home: &Path, daemon: bool) -> Option<Arc<Self>> {
        let dir = crate::home::dir(home);
        std::fs::create_dir_all(&dir).ok()?;
        let db = crate::stores::NOTIFICATIONS
            .open(&dir.join(if daemon {
                "remote-notifications.db"
            } else {
                "notifications.db"
            }))
            .ok()?;
        let chat_tokens = db
            .prepare("SELECT token FROM chat_tokens")
            .ok()?
            .query_map([], |row| row.get::<_, String>(0))
            .ok()?
            .collect::<rusqlite::Result<_>>()
            .ok()?;
        let host = Arc::new(Self {
            home: home.to_owned(),
            instance: Default::default(),
            hosting: crate::desktop_host::settings_path(&dir),
            chats: crate::chats::path(home),
            chat_tokens: Mutex::new(chat_tokens),
            daemon,
            inventory: Default::default(),
            held: Default::default(),
            sender: Default::default(),
            timer: Default::default(),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
            sync: Default::default(),
            refresh: Default::default(),
            input: Default::default(),
            db: Mutex::new(db),
            clock: Box::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64
            }),
            quiet: Mutex::default(),
            taken: Default::default(),
            account: Mutex::default(),
            runs: Mutex::default(),
            idle_stops: Mutex::default(),
        });
        // A conduct question cannot survive the window that asked it.
        host.write(|tx| {
            let mut query =
                tx.prepare("SELECT session,request FROM waits WHERE request GLOB 'conduct-*'")?;
            let old = query
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (token, request) in old {
                Self::end(tx, &token, Some(&request))?;
            }
            Ok(())
        })
        .ok()?;
        Some(host)
    }
    pub(crate) fn was_chat(&self, token: &str) -> bool {
        self.chat_tokens.lock().unwrap().contains(token)
    }

    // Children and undelivered messages can outlive a chat and the host process.
    fn remember_chat(&self, token: &str) -> Result<()> {
        if self.was_chat(token) {
            return Ok(());
        }
        self.db.lock().unwrap().execute(
            "INSERT OR IGNORE INTO chat_tokens(token) VALUES (?1)",
            [token],
        )?;
        self.chat_tokens.lock().unwrap().insert(token.into());
        Ok(())
    }

    pub(crate) fn choices_changed(&self) {
        if !self
            .refresh
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            if let Some(worker) = self.sender.get() {
                worker.unpark();
            }
        }
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }
    fn write<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let result = self.transaction(f)?;
        if let Some(worker) = self.sender.get() {
            worker.unpark()
        }
        Ok(result)
    }
    fn transaction<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = f(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    fn wait(&self, mut wait: Wait) -> Result<()> {
        let now = self.now();
        let token = &wait.session.token.clone();
        let conversation = wait.conversation().to_owned();
        let mut quiet = self.quiet.lock().unwrap();
        let account = self.account.lock().unwrap().clone();
        quiet.open.retain(|_, expiry| *expiry > now);
        let delayed = quiet.open_until(&wait) > now;
        self.write(|tx| {
            // A question with no request is answered by the next message.
            // Its turn is what a device sees when it opens the conversation.
            let question = wait.kind == NotificationKind::Question && wait.request.is_empty();
            // A quiet-time decision can drop the pending delivery without
            // creating an event. Only an event consumes the one alert.
            let mut question_since = None;
            if question {
                let previous = tx.query_row(
                    "UPDATE waits SET question=? WHERE session=? AND question IS NOT NULL
                     RETURNING turn,event IS NOT NULL,coalesce(question_since,turn)",
                    params![wait.text, token],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?, row.get::<_, i64>(2)?)),
                ).optional()?;
                if let Some((turn, sent, since)) = previous {
                    if sent {
                        return Ok(());
                    }
                    if let Some(pending) = quiet.pending.iter_mut().find(|p|
                        p.wait.session.token == *token && p.turn == Some(turn)) {
                        pending.wait.text.clone_from(&wait.text);
                        return Ok(());
                    }
                    // A retry gets a fresh delivery turn, but still belongs
                    // to the same unanswered question on every desktop.
                    question_since = Some(since);
                    Self::end(tx, token, Some(""))?;
                }
            } else if wait.kind == NotificationKind::Finished && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM waits WHERE session=? AND question IS NOT NULL)",
                [token], |row| row.get::<_, bool>(0))? {
                // A background turn can finish alongside an unanswered
                // question. Give its wait a distinct internal key.
                wait.request = uuid::Uuid::new_v4().to_string();
            }
            let turn = if question || wait.kind == NotificationKind::Finished {
                Self::end_turn(tx, token)?;
                Some(tx.query_row(
                    "INSERT INTO turns(token,last,seen) VALUES(?,?,0)
                    ON CONFLICT(token) DO UPDATE SET last=max(last+1,excluded.last) RETURNING last",
                    params![token, now as i64],
                    |row| row.get::<_, i64>(0),
                )?)
            } else {
                None
            };
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO waits(session,conversation,request,turn,question,question_since) VALUES(?,?,?,?,?,?)",
                params![token, conversation, wait.request, turn, wait.text.as_deref().filter(|_| question), question_since],
            )?;
            if inserted == 0
                || [token.as_str(), &conversation, &wait.request]
                    .iter()
                    .any(|s| s.len() > NOTIFICATION_TOKEN_BYTES || s.chars().any(char::is_control))
            {
                return Ok(());
            }
            if account.is_none() && !quiet.discovering {
                return Ok(());
            }
            if delayed || quiet.idle.is_some() || account.is_none() {
                let check_input = quiet.idle.is_some();
                quiet.pending.push(Pending {
                    check_input,
                    due: now + if delayed { 5000 } else { 0 },
                    wait: wait.clone(),
                    turn,
                    expires: now + 3_600_000,
                });
                if let Some(timer) = self.timer.get() {
                    timer.unpark()
                }
                Ok(())
            } else if let Some(account) = account {
                self.create(tx, &account, &wait, turn, now)
            } else {
                Ok(())
            }
        })
    }

    fn sharing(&self, account: Id) -> bool {
        match std::fs::read(&self.hosting) {
            Ok(bytes) => serde_json::from_slice::<crate::desktop_host::Accounts>(&bytes)
                .is_ok_and(|book| book.get(Some(&account.to_string())).open),
            Err(error) => self.daemon && error.kind() == std::io::ErrorKind::NotFound,
        }
    }
    fn create(
        &self,
        tx: &Transaction,
        account: &Account,
        wait: &Wait,
        turn: Option<i64>,
        now: u64,
    ) -> Result<()> {
        if !self.sharing(account.account) || Path::new(&wait.session.project) == self.chats {
            return Ok(());
        }
        let mut kind = wait.kind;
        let wanted = account.wants(
            &wait.session.project,
            kind,
            wait.request.starts_with("conduct-"),
        );
        let Some((project, text)) = wanted.or_else(|| {
            if kind != NotificationKind::Question || turn.is_none() {
                return None;
            }
            kind = NotificationKind::Finished;
            account.wants(&wait.session.project, kind, false)
        }) else {
            return Ok(());
        };
        let token = &wait.session.token;
        let conversation = wait.conversation();
        let mut content = NotificationContent {
            version: NOTIFICATION_CONTENT_VERSION,
            kind,
            host: account.host,
            project,
            session: token.clone(),
            conversation: (conversation != token
                && !self.chat_tokens.lock().unwrap().contains(conversation))
            .then(|| conversation.to_owned()),
            turn: turn.map(|t| t as u64),
            request: turn.is_none().then(|| wait.request.clone()),
            title: clean(&wait.session.title, NOTIFICATION_TITLE_BYTES),
            text: wait
                .text
                .as_deref()
                .filter(|_| text && kind != NotificationKind::Finished)
                .and_then(|s| s.lines().next())
                .map(|s| clean(s, NOTIFICATION_TEXT_BYTES))
                .filter(|s| !s.is_empty()),
            created: 0,
            expires: 0,
        };
        let id = outbox::new_id()?;
        let changed = tx.execute(
            "UPDATE waits SET event=? WHERE session=? AND request=? AND turn IS ? AND seen=0 AND event IS NULL",
            params![id.to_string(), content.session, wait.request, content.turn.map(|t| t as i64)],
        )?;
        if changed == 0 {
            return Ok(());
        }
        content.created = now / 1000;
        content.expires = content.created + NOTIFICATION_SECONDS;
        self.enqueue(tx, account, id, &content, Some(wait), now)
    }

    /// Seals the event `id` under the newest key and queues it.
    fn enqueue(
        &self,
        tx: &Transaction,
        account: &Account,
        id: Id,
        content: &NotificationContent,
        wait: Option<&Wait>,
        now: u64,
    ) -> Result<()> {
        let held = self.held.lock().unwrap();
        let keys = match held.as_ref() {
            Some((id, Some(keys))) if *id == account.account => keys,
            None => &account.keys,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        let session = wait.map(|w| &w.session);
        let mut named = NamedNotification {
            body: content.clone(),
            presentation: wait.and_then(|w| w.presentation.clone()),
            project_name: session.and_then(|s| {
                Path::new(&s.project)
                    .file_name()?
                    .to_str()
                    .map(|name| clean(name, 128))
            }),
            harness: session
                .map(|s| clean(&s.harness, 64))
                .filter(|s| !s.is_empty()),
        };
        // A long question needs a live read. Never truncate its choices or
        // let optional context crowd out the route to the conversation.
        for field in ["asked", "closing", "row", "presentation"] {
            if named.presentation.is_none()
                || serde_json::to_vec(&named)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?
                    .len()
                    < NOTIFICATION_PADDED_BYTES
            {
                break;
            }
            if field == "presentation" {
                named.presentation = None;
            } else if let Some(fields) = named
                .presentation
                .as_mut()
                .and_then(serde_json::Value::as_object_mut)
            {
                if field == "closing" {
                    if let Some(words) = fields.get_mut(field) {
                        if let Some(text) = words.as_str().filter(|s| s.len() > 64) {
                            *words =
                                format!("…{}", &text[text.ceil_char_boundary(text.len() - 64)..])
                                    .into();
                            continue;
                        }
                    }
                }
                fields.remove(field);
            }
        }
        let sealed = seal_named(keys, &account.account, &id, &named)
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        outbox::enqueue(
            tx,
            account.account,
            &CreateNotification {
                id,
                sealed: Bytes(sealed),
            },
            account.host,
            now as i64,
        )
    }

    pub(crate) fn enabled(&self) -> bool {
        self.account
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|account| account.phones.iter().any(|phone| phone.on))
    }

    fn recent_input(&self, idle: u64) -> bool {
        if idle != u64::MAX {
            return idle < 180_000;
        }
        let last = self.input.load(std::sync::atomic::Ordering::Relaxed);
        last != 0 && self.now().saturating_sub(last) < 180_000
    }

    fn flush(&self) -> Result<()> {
        let read = {
            let q = self.quiet.lock().unwrap();
            if q.pending.iter().any(|p| p.check_input) {
                q.idle.clone()
            } else {
                None
            }
        };
        let activity = read.map(|read| self.recent_input(read()));
        let now = self.now();
        let mut quiet = self.quiet.lock().unwrap();
        let mut index = 0;
        while index < quiet.pending.len() {
            if quiet.pending[index].check_input {
                let Some(active) = activity else { break };
                if active {
                    quiet.pending.swap_remove(index);
                    continue;
                }
                quiet.pending[index].check_input = false;
            }
            let pending = &quiet.pending[index];
            if now >= pending.expires {
                quiet.pending.swap_remove(index);
                continue;
            }
            let Some(account) = self.account.lock().unwrap().clone() else {
                index += 1;
                continue;
            };
            if now < pending.due && quiet.open_until(&pending.wait) > now {
                index += 1;
                continue;
            }
            self.write(|tx| self.create(tx, &account, &pending.wait, pending.turn, now))?;
            quiet.pending.swap_remove(index);
        }
        self.flush_not_sent(&mut quiet, now)
    }

    // A window can still be asking after the caller has ended its turn.
    fn end_turn(tx: &Transaction, token: &str) -> Result<()> {
        Self::end_matching(tx, token, None, true)
    }

    fn end(tx: &Transaction, token: &str, request: Option<&str>) -> Result<()> {
        Self::end_matching(tx, token, request, false)
    }

    fn end_matching(
        tx: &Transaction,
        token: &str,
        request: Option<&str>,
        turn_only: bool,
    ) -> Result<()> {
        // The empty request covers both a turn question and any Finished
        // notice beside it, which has its own internal key.
        let mut stmt = tx.prepare(
            "DELETE FROM waits WHERE session=?1 AND (?2 IS NULL OR request=?2 OR (?2='' AND turn IS NOT NULL))
             AND (NOT ?3 OR (question IS NULL AND request NOT GLOB 'conduct-*')) RETURNING event",
        )?;
        for event in stmt.query_map(params![token, request, turn_only], |r| {
            r.get::<_, Option<String>>(0)
        })? {
            if let Some(id) = event? {
                outbox::advance(tx, &id, true)?
            }
        }
        Ok(())
    }
    pub(crate) fn resolve(&self, token: &str, request: Option<&str>) -> Result<()> {
        let mut quiet = self.quiet.lock().unwrap();
        self.write(|tx| Self::end(tx, token, request))?;
        quiet.pending.retain(|p| {
            p.wait.session.token != token
                || match request {
                    None => false,
                    Some("") => p.turn.is_none(),
                    Some(id) => p.wait.request != id,
                }
        });
        Ok(())
    }

    pub(crate) fn seen(&self, token: &str, turn: Option<u64>, requests: &[String]) -> Result<()> {
        let turn = turn.and_then(|t| i64::try_from(t).ok());
        self.write(|tx| {
            if let Some(turn) = turn {
                tx.execute(
                    "UPDATE turns SET seen=max(seen,min(last,?)) WHERE token=?",
                    params![turn, token],
                )?;
            }
            // A seen report names a page and request id. If two sessions
            // on that page use the same id, neither can be inferred.
            let mut stmt = tx.prepare(
                "UPDATE waits SET seen=1 WHERE seen=0 AND
                 ((conversation=?1 AND turn<=?2 AND turn<=(SELECT last FROM turns WHERE token=?1 AND seen=last))
                 OR (turn IS NULL AND request=?3 AND (session=?1 OR conversation=?1)
                     AND 1=(SELECT count(*) FROM waits WHERE turn IS NULL AND request=?3
                            AND (session=?1 OR conversation=?1)))) RETURNING event",
            )?;
            for request in std::iter::once(None).chain(requests.iter().map(Some)) {
                let events = stmt.query_map(params![token, turn, request], |r| {
                    r.get::<_, Option<String>>(0)
                })?;
                for event in events {
                    if let Some(id) = event? {
                        outbox::advance(tx, &id, false)?;
                    }
                }
            }
            Ok(())
        })
    }

    /// Only the host knows a terminal permission's request id. Include its
    /// session so a dock showing one child never reads another child's ask.
    pub(crate) fn unseen(&self, token: &str) -> Result<serde_json::Value> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare(
            "SELECT session, request, turn FROM waits
             WHERE (conversation=?1 OR session=?1) AND seen=0 ORDER BY rowid",
        )?;
        let mut rows = query.query([token])?;
        let mut turn = None;
        let mut requests = Vec::new();
        while let Some(row) = rows.next()? {
            if let Some(at) = row.get::<_, Option<i64>>(2)? {
                turn = Some(at);
            } else {
                requests.push((row.get::<_, String>(0)?, row.get::<_, String>(1)?));
            }
        }
        Ok(serde_json::json!({"turn":turn,"requests":requests}))
    }

    pub(crate) fn disconnect(&self, client: &str) {
        let mut quiet = self.quiet.lock().unwrap();
        quiet.open.retain(|(_, owner), _| owner != client);
        drop(quiet);
        let _ = self.wake_pending();
    }

    pub(crate) fn on_screen(&self, token: &str) -> bool {
        let now = self.now();
        self.quiet
            .lock()
            .unwrap()
            .open
            .iter()
            .any(|((t, _), until)| t == token && *until > now)
    }

    pub(crate) fn report_open(&self, token: &str, client: String, open: bool) -> Result<()> {
        let key = (token.to_string(), client);
        let mut quiet = self.quiet.lock().unwrap();
        if open {
            quiet.open.insert(key, self.now() + 30_000);
        } else {
            quiet.open.remove(&key);
        }
        drop(quiet);
        self.wake_pending()
    }

    fn wake_pending(&self) -> Result<()> {
        if let Some(timer) = self.timer.get() {
            timer.unpark();
            Ok(())
        } else {
            self.flush()
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        for thread in [self.sender.get(), self.timer.get()].into_iter().flatten() {
            thread.unpark()
        }
    }
}
