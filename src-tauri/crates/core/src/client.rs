//! The near end of the wire: a core somewhere else, as an object here.
//!
//! A [`Connection`] owns what carries the conversation, a process such as
//! ssh that joins two stdios or a [`Carried`] stream such as a relay
//! session, and turns its lines back into answers and events. Calls block until their answer comes, which is how
//! the desktop app's blocking pool likes them. Events go to one callback,
//! and a pty's bytes to the [`Output`] attached for that pty; bytes that
//! arrive before anyone has attached wait for them.
//!
//! A connection whose process has gone can be opened again with a new one.
//! It keeps what it needs to pick up where it was: the far end's instance
//! and the number of the last event it heard, which its next hello names,
//! and for each pty the offset of the next byte it has not had, from which
//! [`Connection::reattach_terminals`] asks for the rest. Where the far end
//! no longer holds a pty's bytes from there, its next bytes come marked
//! truncated, and the pty's reset is run before them with the terminal
//! modes they start in.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::events::Output;
use crate::protocol::{output_bytes, Message, Request};

/// How long an answer may take. Long, because a remote `git status` on a
/// cold disk is slow and a wrong guess here turns into a spurious error.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

/// The tail of the process's stderr kept for error messages: what ssh said
/// is the whole explanation when a connection fails.
const STDERR_KEEP: usize = 4096;

/// How long an explanation waits for the last of stderr once the process is
/// gone. The pipe closes with the process, so this is only ever the gap
/// between one thread seeing the end and another.
const STDERR_GRACE: Duration = Duration::from_millis(500);

/// The tail of what the process wrote to stderr, and whether the pipe has
/// closed: an explanation of a dead connection waits for the close, so the
/// last thing the process said is in it.
#[derive(Default)]
struct Stderr {
    text: Mutex<String>,
    done: Mutex<bool>,
    closed: Condvar,
}

impl Stderr {
    fn said(&self, wait: bool) -> String {
        if wait {
            let done = self.done.lock().expect("stderr lock");
            let _ = self
                .closed
                .wait_timeout_while(done, STDERR_GRACE, |done| !*done)
                .expect("stderr lock");
        }
        self.text.lock().expect("stderr lock").trim().to_string()
    }
}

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
type Waiting = (u64, mpsc::Sender<Result<Value, String>>);

/// A stream that carries one opening in place of a process: the lines the
/// far end sends, where this end's lines go, what ends it, and what it says
/// of why it ended, for an error.
pub struct Carried {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    /// Ends the stream; the reader then reaches its end.
    pub end: Box<dyn FnOnce() + Send>,
    /// Why the stream ended, or nothing while it has not.
    pub said: Arc<dyn Fn() -> String + Send + Sync>,
}

/// What carries one opening.
enum Carrier {
    Process(Child),
    Carried(Option<Box<dyn FnOnce() + Send>>),
}

/// What carries one opening, where this end's lines go, and what it said.
struct Link {
    carrier: Carrier,
    input: Box<dyn Write + Send>,
    said: Said,
}

enum Said {
    Stderr(Arc<Stderr>),
    Carried(Arc<dyn Fn() -> String + Send + Sync>),
}

impl Link {
    /// Ends what carries the opening.
    fn end(&mut self) {
        match &mut self.carrier {
            Carrier::Process(child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            Carrier::Carried(end) => {
                if let Some(end) = end.take() {
                    end();
                }
            }
        }
    }
}

/// Where this end is in the far end's events: the instance that numbered
/// them and the number of the last one heard. No instance for a far end
/// whose sessions end with the connection.
#[derive(Default)]
struct Place {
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
    /// Starts the process and the threads that read it. `on_event` gets
    /// every event but a pty's bytes; those go to the attached output.
    pub fn open(command: &mut Command, on_event: OnEvent) -> Result<Arc<Self>, String> {
        let connection = Self::unopened(on_event);
        connection.reopen(command)?;
        Ok(connection)
    }

    /// A connection with no process yet, not alive until [`Self::reopen`]
    /// starts one. `on_event` is as for [`Self::open`].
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

    /// Opens the connection again with a new process, where the last one
    /// has gone. Calls made from here go to it; nothing is said to the far
    /// end until the caller's hello.
    pub fn reopen(self: &Arc<Self>, command: &mut Command) -> Result<(), String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start the connection: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let kept = Arc::new(Stderr::default());
        std::thread::spawn({
            let kept = Arc::clone(&kept);
            move || keep_tail(stderr, kept)
        });
        self.take_link(
            Link {
                carrier: Carrier::Process(child),
                input: Box::new(stdin),
                said: Said::Stderr(kept),
            },
            Box::new(stdout),
        );
        Ok(())
    }

    /// Opens the connection again over a stream that is already up, as
    /// [`Self::reopen`] does with a process.
    pub fn reopen_carried(self: &Arc<Self>, carried: Carried) {
        self.take_link(
            Link {
                carrier: Carrier::Carried(Some(carried.end)),
                input: carried.writer,
                said: Said::Carried(carried.said),
            },
            carried.reader,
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
            self.place.lock().expect("place lock").hello = None;
            *self.about.lock().expect("about lock") = None;
            self.alive.store(true, Ordering::SeqCst);
            opening
        };
        std::thread::spawn({
            let connection = Arc::clone(self);
            move || connection.read(output, opening)
        });
    }

    fn read(&self, stdout: impl Read, opening: u64) {
        for line in BufReader::new(stdout).lines() {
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
                        (self.on_event)(crate::hub::CLIENTS, json!({ "clients": clients }));
                    }
                    let sender = self.pending.lock().expect("pending lock").remove(&id);
                    if let Some((_, sender)) = sender {
                        let _ = sender.send(match error {
                            Some(error) => Err(error),
                            None => Ok(result.unwrap_or(Value::Null)),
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
                        if event == crate::pty::SESSION_ENDED {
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
        let why = self.explain("the connection closed");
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

    /// What the process said on stderr, or the stream of why it ended,
    /// appended to a reason. Once the process is gone this has all of it.
    pub fn explain(&self, reason: &str) -> String {
        let said = self
            .link
            .lock()
            .expect("link lock")
            .as_ref()
            .map(|link| match &link.said {
                Said::Stderr(stderr) => Said::Stderr(Arc::clone(stderr)),
                Said::Carried(said) => Said::Carried(Arc::clone(said)),
            });
        let said = match said {
            Some(Said::Stderr(stderr)) => stderr.said(!self.is_alive()),
            Some(Said::Carried(said)) => said(),
            None => String::new(),
        };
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
        self.send(method, params, timeout, false)
    }

    /// The hello that opens every opening, naming where this end was in
    /// the far end's events when it has been somewhere: a far end that
    /// still has what came after sends it, and says it resumed.
    pub fn hello(&self, mut params: Value, timeout: Duration) -> Result<Value, String> {
        if let Some(resume) = self.place.lock().expect("place lock").resume() {
            params["resume"] = resume;
        }
        self.send("hello", params, timeout, true)
    }

    fn send(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        hello: bool,
    ) -> Result<Value, String> {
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
            match link.as_mut().filter(|_| self.is_alive()) {
                None => None,
                Some(link) => {
                    let opening = self.opening.load(Ordering::SeqCst);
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
                return Err(self.explain("the connection is closed"));
            }
            Some(true) => {}
        }
        match receiver.recv_timeout(timeout) {
            Ok(answer) => answer,
            Err(_) => {
                self.pending.lock().expect("pending lock").remove(&id);
                Err(self.explain(&format!("no answer to {method} in time")))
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

    /// Which opening the process is, counting from the first.
    pub fn opening(&self) -> u64 {
        self.opening.load(Ordering::SeqCst)
    }

    /// Ends the process where it is still opening `opening`: one opened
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

    /// Ends the process. A far end that keeps its sessions keeps them; one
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
        Some(json!({ "instance": instance, "seq": self.seq }))
    }

    /// Takes in a hello's answer: the instance it names, and the number the
    /// events after it follow on from.
    fn settle(&mut self, answer: &Value) {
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

/// The event the connection itself raises when the far end goes away. The
/// payload is the reason, with what the process said.
pub const CLOSED: &str = "connection_closed";

fn keep_tail(mut stderr: impl Read, kept: Arc<Stderr>) {
    let mut buffer = [0u8; 1024];
    loop {
        match stderr.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut text = kept.text.lock().expect("stderr lock");
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                if text.len() > STDERR_KEEP {
                    let cut = text.len() - STDERR_KEEP;
                    let at = text
                        .char_indices()
                        .map(|(i, _)| i)
                        .find(|&i| i >= cut)
                        .unwrap_or(0);
                    text.drain(..at);
                }
            }
        }
    }
    *kept.done.lock().expect("stderr lock") = true;
    kept.closed.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(seen: &Arc<Mutex<Vec<u8>>>) -> Output {
        let seen = Arc::clone(seen);
        Box::new(move |bytes| {
            seen.lock().unwrap().extend_from_slice(bytes);
            true
        })
    }

    #[test]
    fn bytes_that_come_first_wait_for_the_output() {
        let mut outputs = Outputs::default();
        outputs.deliver("pty-1", b"hel", None, None);
        outputs.deliver("pty-1", b"lo", None, None);
        let seen = Arc::new(Mutex::new(Vec::new()));
        outputs.attach("pty-1", kept(&seen), None);
        outputs.deliver("pty-1", b"!", None, None);
        assert_eq!(seen.lock().unwrap().as_slice(), b"hello!");
    }

    #[test]
    fn an_output_that_declines_is_dropped() {
        let mut outputs = Outputs::default();
        outputs.attach("pty-1", Box::new(|_| false), None);
        outputs.deliver("pty-1", b"x", None, None);
        assert!(outputs.attached.is_empty());
        // From here the bytes wait again rather than vanish.
        outputs.deliver("pty-1", b"y", None, None);
        assert_eq!(outputs.early["pty-1"], b"y");
    }

    #[test]
    fn bytes_sent_again_from_an_earlier_offset_are_had_once() {
        let mut outputs = Outputs::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        outputs.attach("pty-1", kept(&seen), None);
        outputs.deliver("pty-1", b"hello", Some(0), None);
        // A reattach that starts inside what was had sends the rest only.
        outputs.deliver("pty-1", b"llo world", Some(2), None);
        outputs.deliver("pty-1", b"world", Some(6), None);
        outputs.deliver("pty-1", b"!", Some(11), None);
        assert_eq!(seen.lock().unwrap().as_slice(), b"hello world!");
        assert_eq!(outputs.next["pty-1"], 12);
    }

    #[test]
    fn a_pty_taken_up_again_is_sent_from_the_start_past_bytes_still_on_their_way() {
        let mut outputs = Outputs::default();
        let old = Arc::new(Mutex::new(Vec::new()));
        outputs.attach("pty-1", kept(&old), None);
        outputs.deliver("pty-1", b"one-2\n", Some(0), None);
        let new = Arc::new(Mutex::new(Vec::new()));
        outputs.rewind("pty-1", kept(&new), None);
        // Sent live before the far end took the attach.
        outputs.deliver("pty-1", b"$ ", Some(6), None);
        outputs.deliver("pty-1", b"one-2\n$ ", Some(0), None);
        outputs.deliver("pty-1", b"two", Some(8), None);
        assert_eq!(new.lock().unwrap().as_slice(), b"one-2\n$ two");
    }

    #[test]
    fn a_pty_taken_up_again_past_what_the_far_end_holds_starts_at_the_jump() {
        let mut outputs = Outputs::default();
        let new = Arc::new(Mutex::new(Vec::new()));
        outputs.rewind("pty-1", kept(&new), None);
        outputs.deliver("pty-1", b"stale", Some(700), None);
        outputs.deliver("pty-1", b"kept", Some(500), Some(""));
        assert_eq!(new.lock().unwrap().as_slice(), b"kept");
        assert_eq!(outputs.next["pty-1"], 504);
    }

    #[test]
    fn bytes_that_jump_reset_the_terminal_with_their_modes_first() {
        let mut outputs = Outputs::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let resets = Arc::new(Mutex::new(Vec::<String>::new()));
        let reset: OnReset = Box::new({
            let resets = Arc::clone(&resets);
            let seen = Arc::clone(&seen);
            move |modes| {
                resets.lock().unwrap().push(modes.to_string());
                seen.lock().unwrap().clear();
            }
        });
        outputs.attach("pty-1", kept(&seen), Some(reset));
        outputs.deliver("pty-1", b"old", Some(0), None);
        outputs.deliver("pty-1", b"new", Some(500), Some("\x1b[?2004h"));
        assert_eq!(*resets.lock().unwrap(), ["\x1b[?2004h"]);
        assert_eq!(seen.lock().unwrap().as_slice(), b"new");
        assert_eq!(outputs.next["pty-1"], 503);
    }

    #[test]
    fn a_jump_before_anyone_attached_resets_once_they_do() {
        let mut outputs = Outputs::default();
        outputs.deliver("pty-1", b"lost", Some(0), None);
        outputs.deliver("pty-1", b"kept", Some(90), Some(""));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let resets = Arc::new(Mutex::new(0));
        outputs.attach(
            "pty-1",
            kept(&seen),
            Some(Box::new({
                let resets = Arc::clone(&resets);
                move |_| *resets.lock().unwrap() += 1
            })),
        );
        assert_eq!(*resets.lock().unwrap(), 1);
        assert_eq!(seen.lock().unwrap().as_slice(), b"kept");
    }

    #[test]
    fn a_hello_answer_sets_where_the_next_resumes_from() {
        let mut place = Place::default();
        assert_eq!(place.resume(), None);
        place.settle(&json!({ "instance": "abc", "seq": 7, "resumed": false }));
        place.seq = place.seq.max(9);
        assert_eq!(place.resume(), Some(json!({ "instance": "abc", "seq": 9 })));
        // A far end that names no instance ends its sessions with the
        // connection, and nothing is resumed from it.
        place.settle(&json!({ "protocol": 1, "version": "x" }));
        assert_eq!(place.resume(), None);
    }

    #[test]
    fn keeps_only_the_tail_of_stderr() {
        let kept = Arc::new(Stderr::default());
        let long = "x".repeat(STDERR_KEEP + 100) + "end";
        keep_tail(long.as_bytes(), Arc::clone(&kept));
        let text = kept.said(true);
        assert!(text.len() <= STDERR_KEEP);
        assert!(text.ends_with("end"));
    }

    #[cfg(unix)]
    fn gone(connection: &Connection) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while connection.is_alive() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!connection.is_alive());
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_never_speaks_is_not_connected_for_long() {
        let connection = Connection::open(
            Command::new("sh").args(["-c", "echo nope >&2; exit 3"]),
            Box::new(|_, _| {}),
        )
        .unwrap();
        gone(&connection);
        let error = connection.call("ping", Value::Null).unwrap_err();
        assert!(error.contains("nope"), "{error}");
    }

    /// A far end that answers one line with what `answer` prints, then
    /// ends.
    #[cfg(unix)]
    fn once(answer: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", &format!("read -r line; {answer}")]);
        command
    }

    #[cfg(unix)]
    #[test]
    fn opens_again_after_its_process_goes_and_tells_the_owner_once_each_time() {
        let closed = Arc::new(Mutex::new(0));
        let connection = Connection::open(
            &mut once(r#"echo '{"id":1,"result":{"pong":1}}'"#),
            Box::new({
                let closed = Arc::clone(&closed);
                move |event, _| {
                    if event == CLOSED {
                        *closed.lock().unwrap() += 1;
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(connection.call("ping", Value::Null).unwrap()["pong"], 1);
        gone(&connection);
        connection
            .reopen(&mut once(r#"echo '{"id":2,"result":{"pong":2}}'"#))
            .unwrap();
        assert_eq!(connection.call("ping", Value::Null).unwrap()["pong"], 2);
        gone(&connection);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*closed.lock().unwrap(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn closing_an_opening_leaves_the_one_that_replaced_it() {
        let connection = Connection::open(&mut once("sleep 5"), Box::new(|_, _| {})).unwrap();
        let first = connection.opening();
        connection.reopen(&mut once("sleep 5")).unwrap();
        connection.close_opening(first);
        assert!(connection.is_alive());
        connection.close_opening(connection.opening());
        assert!(!connection.is_alive());
    }

    #[cfg(unix)]
    #[test]
    fn the_hello_names_where_it_was_and_events_after_the_answer_count_from_it() {
        let connection = Connection::open(
            &mut once(
                r#"echo '{"id":1,"result":{"protocol":1,"instance":"i1","seq":4,"resumed":false}}'; echo '{"event":"tick","payload":{},"seq":5}'; sleep 5"#,
            ),
            Box::new(|_, _| {}),
        )
        .unwrap();
        connection.hello(json!({}), Duration::from_secs(5)).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while connection.place.lock().unwrap().seq < 5 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(connection.keeps_sessions());
        assert_eq!(
            connection.place.lock().unwrap().resume(),
            Some(json!({ "instance": "i1", "seq": 5 }))
        );
        connection.close();
    }

    #[cfg(unix)]
    #[test]
    fn the_clients_a_hello_answer_lists_are_told_ahead_of_the_events_after_it() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let connection = Connection::open(
            &mut once(
                r#"sleep 0.3; echo '{"id":1,"result":{"protocol":1,"instance":"i1","seq":4,"resumed":false,"clients":[{"client":"c-s","label":"studio","since":1}]}}'; echo '{"event":"tick","payload":{},"seq":5}'; sleep 5"#,
            ),
            Box::new({
                let heard = Arc::clone(&heard);
                move |event, payload| heard.lock().unwrap().push((event.to_string(), payload))
            }),
        )
        .unwrap();
        connection.hello(json!({}), Duration::from_secs(5)).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while heard.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let heard = heard.lock().unwrap().clone();
        assert_eq!(heard[0].0, crate::hub::CLIENTS);
        assert_eq!(heard[0].1["clients"][0]["label"], "studio");
        assert_eq!(heard[1].0, "tick");
        connection.close();
    }

    #[cfg(unix)]
    #[test]
    fn what_a_hello_answer_says_of_the_daemon_is_kept_accepted_or_refused() {
        let connection = Connection::open(
            &mut once(
                r#"sleep 0.3; echo '{"id":1,"error":"too old","about":{"waiting":"0.9.4","running":{"integrated":2,"ptys":1}}}'; sleep 5"#,
            ),
            Box::new(|_, _| {}),
        )
        .unwrap();
        assert!(connection.about().is_none());
        assert!(connection.hello(json!({}), Duration::from_secs(5)).is_err());
        let about = connection.about().unwrap();
        assert_eq!(about["waiting"], "0.9.4");
        assert_eq!(about["running"]["integrated"], 2);
        connection.close();

        let plain = Connection::open(
            &mut once(r#"sleep 0.3; echo '{"id":1,"result":{"protocol":1}}'; sleep 5"#),
            Box::new(|_, _| {}),
        )
        .unwrap();
        plain.hello(json!({}), Duration::from_secs(5)).unwrap();
        assert!(plain.about().is_none());
        plain.close();
    }
}
