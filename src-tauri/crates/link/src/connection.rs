//! The near end of the wire: a core somewhere else, as an object here.
//!
//! A [`Connection`] owns the stream that carries the conversation, such as
//! a relay session as [`Carried`], and turns its lines back into answers
//! and events. Calls block until their answer comes, so an app makes them
//! off its main thread. Events go to one callback, and a pty's bytes to the
//! [`Output`] attached for that pty; bytes that arrive before anyone has
//! attached wait for them.
//!
//! A connection whose stream has ended can be opened again with a new one.
//! It keeps what it needs to pick up where it was: the far end's instance
//! and the number of the last event it heard, which its next hello names,
//! and for each pty the offset of the next byte it has not had, from which
//! [`Connection::reattach_terminals`] asks for the rest. Where the far end
//! no longer holds a pty's bytes from there, its next bytes come marked
//! truncated, and the pty's reset is run before them with the terminal
//! modes they start in.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::protocol::{output_bytes, Message, Output, Request, CLIENTS, SESSION_ENDED};

pub use crate::relay::Carried;

/// How long an answer may take. Long, because a remote `git status` on a
/// cold disk is slow and a wrong guess here turns into a spurious error.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

/// What the stream has said of why it ended, for an error. It is told
/// whether the opening is over, so one whose last words may still be on
/// their way can wait for them then, and answer at once while it is not.
pub type Said = Arc<dyn Fn(bool) -> String + Send + Sync>;

pub type OnEvent = Box<dyn Fn(&str, Value) + Send + Sync>;

/// The `about` beside an answer on its line, where it has one.
fn about_of(line: &str) -> Option<Value> {
    let mut answer = serde_json::from_str::<Value>(line).ok()?;
    answer
        .get_mut("about")
        .map(Value::take)
        .filter(Value::is_object)
}

/// Run when a pty's bytes jump past the ones sent before: the terminal is
/// to be reset and put in the modes given, as escape sequences, before the
/// bytes that follow.
pub type OnReset = Box<dyn FnMut(&str) + Send>;

/// What the first exchange on a connection settled about the far end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    /// The protocol both ends speak; None for a daemon from before
    /// protocol numbers, which speaks only its own version's.
    pub protocol: Option<u32>,
    /// The daemon's build version.
    pub version: String,
}

/// A call waiting for its answer: the opening it went out on, and where
/// the answer goes.
type Waiting = (u64, mpsc::Sender<Result<Result<Value, String>, String>>);

/// What ends one opening's stream, where this end's lines go, and what the
/// stream said.
struct Link {
    end: Option<Box<dyn FnOnce() + Send>>,
    input: Box<dyn Write + Send>,
    said: Said,
}

impl Link {
    /// Ends the stream that carries the opening.
    fn end(&mut self) {
        if let Some(end) = self.end.take() {
            end();
        }
    }
}

/// Where this end is in the far end's events: the instance that numbered
/// them and the number of the last one heard. No instance for a far end
/// whose sessions end with the connection.
#[derive(Default)]
struct Place {
    screens: bool,
    shown: Option<Vec<String>>,
    // A different run can advance the shared cursor past these pieces.
    pieces: HashMap<String, u64>,
    notifications: bool,
    notification_refresh: bool,
    session_hold: bool,
    create_project: bool,
    session_take_in: bool,
    clone_repository: bool,
    instance: Option<String>,
    seq: u64,
    /// The request that is the hello of the current opening, whose answer
    /// sets the place before any event after it is heard.
    hello: Option<u64>,
}

pub struct Connection {
    link: Mutex<Option<Link>>,
    /// Counts the openings; a reader hears only its own.
    opening: AtomicU64,
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Waiting>>,
    outputs: Mutex<Outputs>,
    alive: AtomicBool,
    peer: Mutex<Option<Peer>>,
    /// What the answer to the latest opening's hello said of the far end's
    /// daemon besides the answer, accepted or refused.
    about: Mutex<Option<Value>>,
    place: Mutex<Place>,
    on_event: Arc<OnEvent>,
    /// The methods the far end said it does not have, so a caller with a
    /// way around one stops asking. Forgotten at each opening, which may
    /// reach a newer build.
    pub lacking: Lacking,
}

/// Methods a far end does not have, as its callers found.
#[derive(Default)]
pub struct Lacking(Mutex<std::collections::HashSet<String>>);

impl Lacking {
    pub fn has(&self, method: &str) -> bool {
        self.0.lock().expect("lacking lock").contains(method)
    }

    pub fn note(&self, method: &str) {
        self.0
            .lock()
            .expect("lacking lock")
            .insert(method.to_string());
    }

    fn forget(&self) {
        self.0.lock().expect("lacking lock").clear();
    }
}

/// A pty's bytes on their way to whoever shows them.
struct Terminal {
    output: Output,
    reset: Option<OnReset>,
}

#[derive(Default)]
struct Outputs {
    attached: HashMap<String, Terminal>,
    /// Bytes for a pty nobody has attached to yet: the answer naming the
    /// pty and its first output race, and the bytes must not lose.
    early: HashMap<String, Vec<u8>>,
    /// The modes a pty's early bytes start in, where they came truncated.
    early_reset: HashMap<String, String>,
    /// For each pty, the offset of the next byte not yet had, where the
    /// far end numbers them.
    next: HashMap<String, u64>,
    /// The ptys taken up again from the start whose bytes from there have
    /// not begun to come. Bytes sent live before the far end took the
    /// attach are still on their way, and the bytes from the start send
    /// them again, so until those begin such bytes go no further.
    rewound: HashSet<String>,
}

impl Outputs {
    /// A pty's bytes, from `offset` where the far end numbers them, and
    /// with the modes to restore where they jump past what came before.
    /// Bytes had already, as a reattach that overlaps sends again, go no
    /// further.
    fn deliver(&mut self, id: &str, bytes: &[u8], offset: Option<u64>, reset: Option<&str>) {
        let mut bytes = bytes;
        if self.rewound.contains(id) {
            // The bytes from the start begin at the first byte, or where
            // they jump past what the far end no longer holds.
            if offset.is_some_and(|offset| offset > 0) && reset.is_none() {
                return;
            }
            self.rewound.remove(id);
        }
        if let Some(offset) = offset {
            let end = offset + bytes.len() as u64;
            if reset.is_none() {
                if let Some(&had) = self.next.get(id) {
                    if end <= had && !bytes.is_empty() {
                        return;
                    }
                    let seen = had.saturating_sub(offset) as usize;
                    bytes = &bytes[seen.min(bytes.len())..];
                }
            }
            self.next.insert(id.to_string(), end);
        }
        match self.attached.get_mut(id) {
            Some(terminal) => {
                if let (Some(modes), Some(on_reset)) = (reset, terminal.reset.as_mut()) {
                    on_reset(modes);
                }
                if !bytes.is_empty() && !(terminal.output)(bytes) {
                    self.attached.remove(id);
                }
            }
            None => {
                if let Some(modes) = reset {
                    self.early.remove(id);
                    self.early_reset.insert(id.to_string(), modes.to_string());
                }
                self.early.entry(id.to_string()).or_default().extend(bytes)
            }
        }
    }

    fn attach(&mut self, id: &str, mut output: Output, mut reset: Option<OnReset>) {
        if let Some(modes) = self.early_reset.remove(id) {
            if let Some(on_reset) = reset.as_mut() {
                on_reset(&modes);
            }
        }
        if let Some(early) = self.early.remove(id) {
            if !output(&early) {
                return;
            }
        }
        self.attached
            .insert(id.to_string(), Terminal { output, reset });
    }

    /// Attaches `output` in place of what a pty had, to be sent its bytes
    /// from the start: what this end had of it goes.
    fn rewind(&mut self, id: &str, output: Output, reset: Option<OnReset>) {
        self.detach(id);
        self.attach(id, output, reset);
        self.rewound.insert(id.to_string());
    }

    fn detach(&mut self, id: &str) {
        self.attached.remove(id);
        self.early.remove(id);
        self.early_reset.remove(id);
        self.next.remove(id);
        self.rewound.remove(id);
    }
}

impl Connection {
    pub fn can_clone_repository(&self) -> bool {
        self.place.lock().expect("place lock").clone_repository
    }

    /// A connection with no stream yet, not alive until
    /// [`Self::reopen_carried`] gives it one. `on_event` gets every event
    /// but a pty's bytes; those go to the attached output.
    pub fn unopened(on_event: OnEvent) -> Arc<Self> {
        Arc::new(Self {
            link: Mutex::new(None),
            opening: AtomicU64::new(0),
            next: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            outputs: Mutex::new(Outputs::default()),
            alive: AtomicBool::new(false),
            peer: Mutex::new(None),
            about: Mutex::new(None),
            place: Mutex::new(Place::default()),
            on_event: Arc::new(on_event),
            lacking: Lacking::default(),
        })
    }

    /// Opens the connection, for the first time or again, over a stream
    /// that is already up. Calls made from here go to it; nothing is said
    /// to the far end until the caller's hello.
    pub fn reopen_carried(self: &Arc<Self>, carried: Carried) {
        let said = carried.said;
        self.reopen_over(
            carried.reader,
            carried.writer,
            carried.end,
            Arc::new(move |_| said()),
        );
    }

    /// The same, over a stream whose last words may come after its end:
    /// `said` is told whether to wait for them.
    pub fn reopen_over(
        self: &Arc<Self>,
        reader: Box<dyn Read + Send>,
        writer: Box<dyn Write + Send>,
        end: Box<dyn FnOnce() + Send>,
        said: Said,
    ) {
        self.take_link(
            Link {
                end: Some(end),
                input: writer,
                said,
            },
            reader,
        );
    }

    fn take_link(self: &Arc<Self>, link: Link, output: Box<dyn Read + Send>) {
        self.lacking.forget();
        let opening = {
            let mut held = self.link.lock().expect("link lock");
            if let Some(mut old) = held.take() {
                old.end();
            }
            *held = Some(link);
            let opening = self.opening.fetch_add(1, Ordering::SeqCst) + 1;
            {
                let mut place = self.place.lock().expect("place lock");
                place.hello = None;
                place.screens = false;
                place.notifications = false;
                place.notification_refresh = false;
                place.session_hold = false;
                place.create_project = false;
                place.session_take_in = false;
                place.clone_repository = false;
            }
            *self.about.lock().expect("about lock") = None;
            self.alive.store(true, Ordering::SeqCst);
            opening
        };
        std::thread::spawn({
            let connection = Arc::clone(self);
            move || connection.read(output, opening)
        });
    }

    fn read(&self, output: impl Read, opening: u64) {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<Message>(&line) else {
                continue;
            };
            match message {
                Message::Response { id, result, error } => {
                    let present = {
                        let mut place = self.place.lock().expect("place lock");
                        let mut present = None;
                        if place.hello == Some(id) {
                            place.hello = None;
                            *self.about.lock().expect("about lock") = about_of(&line);
                            if let Some(answer) = result.as_ref().filter(|_| error.is_none()) {
                                place.settle(answer);
                                present = answer.get("clients").filter(|c| c.is_array()).cloned();
                            }
                        }
                        present
                    };
                    // The clients there as the far end took this one in,
                    // told ahead of any event that follows its hello, so a
                    // change missed while away is not missed here.
                    if let Some(clients) = present {
                        (self.on_event)(CLIENTS, json!({ "clients": clients }));
                    }
                    let sender = self.pending.lock().expect("pending lock").remove(&id);
                    if let Some((_, sender)) = sender {
                        let _ = sender.send(match error {
                            Some(error) => Ok(Err(error)),
                            None => Ok(Ok(result.unwrap_or(Value::Null))),
                        });
                    }
                }
                Message::Event {
                    event,
                    payload,
                    seq,
                } => {
                    // What an opening that was replaced still had buffered
                    // came before the new one's hello, which already
                    // settled where this end stands.
                    if self.opening.load(Ordering::SeqCst) != opening {
                        continue;
                    }
                    if let Some(seq) = seq {
                        let mut place = self.place.lock().expect("place lock");
                        place.seq = place.seq.max(seq);
                        if place.screens && event == "integrated_event" {
                            if let Some(id) = payload["id"].as_str() {
                                if crate::protocol::stream_piece(&payload).is_some() {
                                    place.pieces.insert(id.to_owned(), seq);
                                } else {
                                    place.pieces.remove(id);
                                }
                            }
                        }
                    }
                    if let Some((id, bytes)) = output_bytes(&event, &payload) {
                        let offset = payload.get("offset").and_then(Value::as_u64);
                        let reset = (payload["truncated"] == true)
                            .then(|| payload["restore"].as_str().unwrap_or(""));
                        self.outputs
                            .lock()
                            .expect("outputs lock")
                            .deliver(&id, &bytes, offset, reset);
                    } else {
                        if event == SESSION_ENDED {
                            if let Some(id) = payload.get("id").and_then(Value::as_str) {
                                self.outputs.lock().expect("outputs lock").detach(id);
                            }
                        }
                        (self.on_event)(&event, payload);
                    }
                }
            }
        }
        // The far end of this opening is gone: everyone waiting on it hears
        // so, and, where no later opening has taken its place, so does the
        // owner.
        let current = {
            let _link = self.link.lock().expect("link lock");
            let current = self.opening.load(Ordering::SeqCst) == opening;
            if current {
                self.alive.store(false, Ordering::SeqCst);
            }
            current
        };
        let waiting: Vec<_> = {
            let mut pending = self.pending.lock().expect("pending lock");
            let theirs: Vec<u64> = pending
                .iter()
                .filter(|(_, (of, _))| *of == opening)
                .map(|(id, _)| *id)
                .collect();
            theirs
                .into_iter()
                .filter_map(|id| pending.remove(&id))
                .map(|(_, sender)| sender)
                .collect()
        };
        let why = self.explain(CLOSED_UNDER);
        for sender in waiting {
            let _ = sender.send(Err(why.clone()));
        }
        if current {
            (self.on_event)(CLOSED, Value::String(why));
        }
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// What the stream said of why it ended, appended to a reason. Once it
    /// is gone this has all of it.
    pub fn explain(&self, reason: &str) -> String {
        let said = self
            .link
            .lock()
            .expect("link lock")
            .as_ref()
            .map(|link| Arc::clone(&link.said));
        let said = said.map_or_else(String::new, |said| said(!self.is_alive()));
        if said.is_empty() {
            reason.to_string()
        } else {
            format!("{reason}: {said}")
        }
    }

    /// Sends a request and waits for its answer.
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call_within(method, params, CALL_TIMEOUT)
    }

    /// The same, with its own patience: the first exchange over a fresh
    /// connection should not take a minute to fail.
    pub fn call_within(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        self.send(method, params, timeout, None, false)?
    }

    /// The same as [`Connection::call`], over the opening `opening` only:
    /// once the stream ended, or another was opened, nothing is sent.
    pub fn call_on(&self, opening: u64, method: &str, params: Value) -> Result<Value, String> {
        self.call_on_within(opening, method, params, CALL_TIMEOUT)
    }

    /// Like `call_on` for short-lived reports with their own deadline.
    pub fn call_on_within(
        &self,
        opening: u64,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        self.send(method, params, timeout, Some(opening), false)?
    }

    /// Calls on one opening, keeping a peer refusal separate from transport loss.
    pub fn call_on_answer(
        &self,
        opening: u64,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, String>, String> {
        self.send(method, params, CALL_TIMEOUT, Some(opening), false)
    }

    /// The hello that opens every opening, naming where this end was in
    /// the far end's events when it has been somewhere: a far end that
    /// still has what came after sends it, and says it resumed.
    pub fn hello(&self, mut params: Value, timeout: Duration) -> Result<Value, String> {
        if let Some(resume) = self.place.lock().expect("place lock").resume() {
            params["resume"] = resume;
        }
        let offered = crate::protocol::can(&params, crate::protocol::ON_SCREEN);
        let answer = self.send("hello", params, timeout, None, true)??;
        if offered && crate::protocol::can(&answer, crate::protocol::ON_SCREEN) {
            self.report_screen(None);
        }
        Ok(answer)
    }

    /// Replace the complete set on this connection. None means the window
    /// cannot yet say which runs it shows.
    pub fn on_screen(&self, shown: Option<Vec<String>>) {
        self.report_screen(Some(shown));
    }

    fn report_screen(&self, update: Option<Option<Vec<String>>>) {
        let mut link = self.link.lock().expect("link lock");
        let mut place = self.place.lock().expect("place lock");
        if let Some(shown) = update {
            if place.shown == shown {
                return;
            }
            place.shown = shown;
        }
        if let Some(link) = link.as_mut().filter(|_| place.screens) {
            let params = json!({"onScreen": place.shown});
            let _ = writeln!(link.input, "{}{params}}}", crate::protocol::SCREEN_PING)
                .and_then(|_| link.input.flush());
        }
    }

    /// Keeps a refusal from the peer separate from a request that got no answer.
    pub fn call_answer(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, String>, String> {
        self.send(method, params, CALL_TIMEOUT, None, false)
    }

    fn send(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        on: Option<u64>,
        hello: bool,
    ) -> Result<Result<Value, String>, String> {
        if !self.is_alive() {
            return Err(self.explain("not connected"));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        let line = serde_json::to_string(&Request {
            id,
            method: method.to_string(),
            params,
        })
        .map_err(|e| e.to_string())?;
        let written = {
            let mut link = self.link.lock().expect("link lock");
            // Counted under the link's lock, as each opening is.
            let opening = self.opening.load(Ordering::SeqCst);
            let goes = self.is_alive() && on.is_none_or(|on| on == opening);
            if method == "notification_choices_changed"
                && !self.place.lock().expect("place lock").notification_refresh
            {
                return Err("notification refresh needs a newer host".into());
            }
            if matches!(method, "sessions_held_open" | "sessions_held_seen")
                && !self.accepts_notification_reports()
            {
                return Err("notification reports need a newer host".into());
            }
            match link.as_mut().filter(|_| goes) {
                None => None,
                Some(link) => {
                    self.pending
                        .lock()
                        .expect("pending lock")
                        .insert(id, (opening, sender));
                    if hello {
                        self.place.lock().expect("place lock").hello = Some(id);
                    }
                    Some(
                        writeln!(link.input, "{line}")
                            .and_then(|_| link.input.flush())
                            .is_ok(),
                    )
                }
            }
        };
        match written {
            None => return Err(self.explain("not connected")),
            Some(false) => {
                self.pending.lock().expect("pending lock").remove(&id);
                return Err(self.explain(CLOSED_WRITING));
            }
            Some(true) => {}
        }
        match receiver.recv_timeout(timeout) {
            Ok(answer) => answer,
            Err(_) => {
                self.pending.lock().expect("pending lock").remove(&id);
                Err(self.explain(&no_answer(method)))
            }
        }
    }

    /// Keeps what the first exchange of an opening settled.
    pub fn agree(&self, peer: Peer) {
        *self.peer.lock().expect("peer lock") = Some(peer);
    }

    /// What the first exchange of the latest opening settled, once it has.
    pub fn peer(&self) -> Option<Peer> {
        self.peer.lock().expect("peer lock").clone()
    }

    /// What the far end's answer to the latest opening's hello said of its
    /// daemon besides the answer, accepted or refused: `waiting`, a newer
    /// build there that runs once this daemon ends; `running`, what the
    /// daemon runs, said with `waiting`; `installed`, how its build was put
    /// there.
    pub fn about(&self) -> Option<Value> {
        self.about.lock().expect("about lock").clone()
    }

    /// Only a desktop with a source hold can stop a session for a move.
    pub fn session_hold(&self) -> bool {
        self.place.lock().expect("place lock").session_hold
    }

    pub fn can_create_project(&self) -> bool {
        self.place.lock().expect("place lock").create_project
    }

    /// Whether a session can be sent to the far end.
    pub fn session_take_in(&self) -> bool {
        self.place.lock().expect("place lock").session_take_in
    }

    /// Whether this opening's hello advertised notification reports.
    pub fn accepts_notification_reports(&self) -> bool {
        self.place.lock().expect("place lock").notifications
    }

    /// Whether the far end keeps its sessions when the connection goes: it
    /// named an instance in its hello.
    pub fn keeps_sessions(&self) -> bool {
        self.place.lock().expect("place lock").instance.is_some()
    }

    /// The far end's instance, as its last hello named it.
    pub fn instance(&self) -> Option<String> {
        self.place.lock().expect("place lock").instance.clone()
    }

    /// Where a pty's bytes go from now on, including any that came first.
    pub fn attach_output(&self, id: &str, output: Output) {
        self.attach_terminal(id, output, None);
    }

    /// The same, with what resets the terminal where its bytes jump past
    /// what it was sent before.
    pub fn attach_terminal(&self, id: &str, output: Output, reset: Option<OnReset>) {
        self.outputs
            .lock()
            .expect("outputs lock")
            .attach(id, output, reset);
    }

    /// The ptys with an output attached here.
    pub fn terminals(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .outputs
            .lock()
            .expect("outputs lock")
            .attached
            .keys()
            .cloned()
            .collect();
        ids.sort();
        ids
    }

    /// Asks the far end, after a new opening, for the bytes of each pty
    /// attached here from the first this end has not had. A pty `running`
    /// does not name, where it is given, or that the far end no longer
    /// has, has ended: it is let go of here, and handed back.
    pub fn reattach_terminals(&self, running: Option<&[String]>) -> Vec<String> {
        let mut gone = Vec::new();
        for id in self.terminals() {
            if running.is_some_and(|running| !running.contains(&id)) {
                gone.push(id);
                continue;
            }
            let from = self
                .outputs
                .lock()
                .expect("outputs lock")
                .next
                .get(&id)
                .copied()
                .unwrap_or(0);
            if let Err(error) = self.call("pty_attach", json!({ "id": id, "from": from })) {
                if error.contains("no such session") {
                    gone.push(id);
                }
            }
        }
        let mut outputs = self.outputs.lock().expect("outputs lock");
        for id in &gone {
            outputs.detach(id);
        }
        gone
    }

    /// Shows a pty again from the first byte the far end still keeps, to a
    /// new `output`: whatever this end had of it before goes, so those
    /// bytes are sent again rather than dropped as had. Answers how the pty
    /// ended where it already has, its end event's payload less the id, as
    /// that event went out before this attach. Fails where the far end
    /// runs no such pty, and the pty is then let go of here.
    pub fn reattach_terminal(
        &self,
        id: &str,
        output: Output,
        reset: Option<OnReset>,
    ) -> Result<Option<Value>, String> {
        self.outputs
            .lock()
            .expect("outputs lock")
            .rewind(id, output, reset);
        match self.call("pty_attach", json!({ "id": id, "from": 0 })) {
            Ok(answer) => {
                // A far end that held none of its bytes sent none from the
                // start, and what comes from here is live.
                self.outputs
                    .lock()
                    .expect("outputs lock")
                    .rewound
                    .remove(id);
                Ok(answer.get("ended").filter(|e| !e.is_null()).cloned())
            }
            Err(error) => {
                self.detach_terminal(id);
                Err(error)
            }
        }
    }

    /// Lets go of a pty here: its bytes go nowhere from now on.
    pub fn detach_terminal(&self, id: &str) {
        self.outputs.lock().expect("outputs lock").detach(id);
    }

    /// Which opening the stream is, counting from the first.
    pub fn opening(&self) -> u64 {
        self.opening.load(Ordering::SeqCst)
    }

    /// Ends the stream where it is still opening `opening`: one opened
    /// again since is left alone.
    pub fn close_opening(&self, opening: u64) {
        let mut link = self.link.lock().expect("link lock");
        if self.opening.load(Ordering::SeqCst) != opening {
            return;
        }
        self.alive.store(false, Ordering::SeqCst);
        if let Some(link) = link.as_mut() {
            link.end();
        }
    }

    /// Ends the stream. A far end that keeps its sessions keeps them; one
    /// that does not ends every session it was running.
    pub fn close(&self) {
        self.alive.store(false, Ordering::SeqCst);
        let mut link = self.link.lock().expect("link lock");
        if let Some(link) = link.as_mut() {
            link.end();
        }
    }
}

impl Place {
    /// What a hello names to pick up from here, once a far end that keeps
    /// its sessions has been heard.
    fn resume(&self) -> Option<Value> {
        let instance = self.instance.as_ref()?;
        let mut resume = json!({ "instance": instance, "seq": self.seq });
        if !self.pieces.is_empty() {
            resume["pieces"] = json!(self.pieces);
        }
        Some(resume)
    }

    /// Takes in a hello's answer: the instance it names, and the number the
    /// events after it follow on from.
    fn settle(&mut self, answer: &Value) {
        self.screens = crate::protocol::can(answer, crate::protocol::ON_SCREEN);
        if !self.screens || answer["resumed"] != true {
            self.pieces.clear();
        }
        let transfers = crate::protocol::can(answer, "sessionTransfer");
        self.session_hold = transfers && crate::protocol::can(answer, "sessionHold");
        self.create_project = crate::protocol::can(answer, crate::protocol::CREATE_PROJECT);
        self.clone_repository = crate::protocol::can(answer, "cloneRepository");
        self.session_take_in = transfers && crate::protocol::can(answer, "sessionTakeIn");
        self.notifications = crate::protocol::can(answer, crate::protocol::NOTIFICATIONS);
        self.notification_refresh =
            crate::protocol::can(answer, crate::protocol::NOTIFICATION_REFRESH);
        match answer["instance"].as_str() {
            Some(instance) => {
                self.instance = Some(instance.to_string());
                self.seq = answer["seq"].as_u64().unwrap_or(0);
            }
            None => {
                self.instance = None;
                self.seq = 0;
            }
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Ok(mut link) = self.link.lock() {
            if let Some(link) = link.as_mut() {
                link.end();
            }
        }
    }
}

/// How the failures of a call start whose request may have reached the
/// other end all the same: the stream closed before its answer, or as it
/// was written, or no answer came in time.
const CLOSED_UNDER: &str = "the connection closed";
const CLOSED_WRITING: &str = "the connection is closed";
const NO_ANSWER: &str = "no answer";

pub(crate) fn no_answer(method: &str) -> String {
    format!("{NO_ANSWER} to {method} in time")
}

/// Whether a call failed with the other end's answer not known: what it
/// asked may have been done there. Any other failure is a refusal, or a
/// call never sent.
pub fn unanswered(error: &str) -> bool {
    [CLOSED_UNDER, CLOSED_WRITING, NO_ANSWER]
        .iter()
        .any(|start| error.starts_with(start))
}

/// The event the connection itself raises when the far end goes away. The
/// payload is the reason, with what the stream said.
pub const CLOSED: &str = "connection_closed";

#[cfg(test)]
#[path = "connection/tests.rs"]
mod tests;
