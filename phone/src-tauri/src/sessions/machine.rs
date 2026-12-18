//! The phone's connection to one machine it follows.
//!
//! It is opened over a stream the relay carries, says hello naming the
//! protocols the phone speaks, and asks `sessions_held`. From then on the
//! machine's `sessions_held` events keep the rows. A machine whose Chord
//! has no hello, speaks no protocol the phone does, or has no
//! `sessions_held` is one to update, and its connection is closed.
//!
//! Every call goes through [`Machine::call`], which refuses a method that
//! is not one of [`PHONE_METHODS`]: the phone starts no new session there,
//! and reads no file or terminal.
//!
//! An event may come while the answer to `sessions_held` is on its way, and
//! the two cannot be ordered. Rows are taken from an answer only when no
//! event came while it was asked; otherwise it is asked again.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chord_link::connection::{Carried, Connection, Peer, CLOSED};
use chord_link::protocol::{pick, unknown_method, PHONE_METHODS, PROTOCOL, PROTOCOL_OLDEST};
use serde_json::{json, Value};

use super::held::{answered, Changes, HeldRow, SESSIONS_HELD};
use super::Link;

/// How long the hello may take over a stream that is already up.
pub const HELLO_WAIT: Duration = Duration::from_secs(20);

/// How often `sessions_held` is asked before an answer is taken with
/// events beside it.
const ASKS: usize = 4;

/// What the phone hears of a machine after it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// The rows changed.
    Changed,
    /// The connection closed.
    Closed,
}

pub type OnHeard = Arc<dyn Fn(Heard) + Send + Sync>;

enum Told {
    /// Not answered yet, with how many events came since it was last asked.
    Asking(usize),
    Held(Vec<HeldRow>),
    Update,
}

/// An open connection to a machine, and what it told.
pub struct Machine {
    connection: Arc<Connection>,
    told: Arc<Mutex<Told>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Machine {
    /// Opens the machine over `carried`, says hello as `label`, and asks
    /// its sessions. It blocks until they are told, or until the machine
    /// turns out to need an update. `heard` is told of each change after.
    pub fn open(carried: Carried, label: &str, heard: OnHeard) -> Result<Arc<Machine>, String> {
        let told = Arc::new(Mutex::new(Told::Asking(0)));
        let events = Arc::clone(&told);
        let connection = Connection::unopened(Box::new(move |event, payload| match event {
            SESSIONS_HELD => {
                let mut told = lock(&events);
                match &mut *told {
                    Told::Held(rows) => Changes::read(&payload).apply(rows),
                    Told::Asking(count) => *count += 1,
                    Told::Update => return,
                }
                drop(told);
                heard(Heard::Changed);
            }
            CLOSED => heard(Heard::Closed),
            _ => {}
        }));
        connection.reopen_carried(carried);
        let machine = Arc::new(Machine { connection, told });
        let hello = machine.connection.hello(
            json!({ "label": label, "protocol": [PROTOCOL_OLDEST, PROTOCOL] }),
            HELLO_WAIT,
        );
        match greeting(hello) {
            Greeting::Speaks(peer) => machine.connection.agree(peer),
            Greeting::Update => {
                machine.needs_update();
                return Ok(machine);
            }
            Greeting::Failed(why) => {
                machine.connection.close();
                return Err(why);
            }
        }
        for ask in 1..=ASKS {
            *lock(&machine.told) = Told::Asking(0);
            match machine.call("sessions_held", Value::Null) {
                Ok(answer) => {
                    let mut told = lock(&machine.told);
                    if matches!(*told, Told::Asking(0)) || ask == ASKS {
                        *told = Told::Held(answered(&answer));
                        break;
                    }
                }
                Err(error) if unknown_method(&error) => {
                    machine.needs_update();
                    break;
                }
                Err(error) => {
                    machine.connection.close();
                    return Err(error);
                }
            }
        }
        Ok(machine)
    }

    fn needs_update(&self) {
        *lock(&self.told) = Told::Update;
        self.connection.close();
    }

    /// What the machine told of its sessions.
    pub fn link(&self) -> Link {
        match &*lock(&self.told) {
            Told::Asking(_) => Link::Connecting,
            Told::Held(rows) => Link::Held(rows.clone()),
            Told::Update => Link::Update,
        }
    }

    /// Whether the connection is up, or the machine needs an update and so
    /// is not asked again.
    pub fn standing(&self) -> bool {
        self.connection.is_alive() || matches!(*lock(&self.told), Told::Update)
    }

    /// Calls `method` on the machine, one of [`PHONE_METHODS`] only.
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        if !PHONE_METHODS.contains(&method) {
            return Err(format!("the phone does not call {method}"));
        }
        self.connection.call(method, params)
    }

    pub fn close(&self) {
        self.connection.close();
    }
}

enum Greeting {
    Speaks(Peer),
    Update,
    Failed(String),
}

/// What the answer to the hello makes of the machine.
fn greeting(answer: Result<Value, String>) -> Greeting {
    let answer = match answer {
        // No hello: a build from before protocol numbers.
        Err(error) if unknown_method(&error) => return Greeting::Update,
        Err(error) if chord_link::protocol::refused(&error).is_some() => return Greeting::Update,
        Err(error) => return Greeting::Failed(error),
        Ok(answer) => answer,
    };
    let Some(picked) = answer["protocol"]
        .as_u64()
        .and_then(|picked| u32::try_from(picked).ok())
    else {
        return Greeting::Update;
    };
    match pick([picked, picked], [PROTOCOL_OLDEST, PROTOCOL]) {
        Ok(_) => Greeting::Speaks(Peer {
            protocol: Some(picked),
            version: answer["version"].as_str().unwrap_or("?").to_string(),
        }),
        Err(_) => Greeting::Update,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Instant;

    /// One direction of an in-memory stream.
    struct Pipe {
        from: mpsc::Receiver<Vec<u8>>,
        left: Vec<u8>,
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.left.is_empty() {
                match self.from.recv() {
                    Ok(bytes) => self.left = bytes,
                    Err(_) => return Ok(0),
                }
            }
            let n = buf.len().min(self.left.len());
            buf[..n].copy_from_slice(&self.left[..n]);
            self.left.drain(..n);
            Ok(n)
        }
    }

    struct Sink(Option<mpsc::Sender<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            match &self.0 {
                Some(to) if to.send(buf.to_vec()).is_ok() => Ok(buf.len()),
                _ => Err(std::io::ErrorKind::BrokenPipe.into()),
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A machine's core at the far end of a stream, answered by `answer`
    /// for each request, which may also send events first.
    pub(crate) struct FarEnd {
        pub(crate) calls: Arc<Mutex<Vec<String>>>,
        /// The params of each request, in order.
        pub(crate) params: Arc<Mutex<Vec<Value>>>,
        to_phone: Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>>,
        pub(crate) ended: Arc<AtomicBool>,
    }

    pub(crate) type Answer = Box<dyn Fn(&str, &FarEnd) -> Result<Value, String> + Send>;

    impl FarEnd {
        pub(crate) fn start(answer: Answer) -> (Carried, FarEnd) {
            let (to_core, from_phone) = mpsc::channel::<Vec<u8>>();
            let (to_phone, from_core) = mpsc::channel::<Vec<u8>>();
            let to_phone = Arc::new(Mutex::new(Some(to_phone)));
            let far = FarEnd {
                calls: Arc::default(),
                params: Arc::default(),
                to_phone: Arc::clone(&to_phone),
                ended: Arc::default(),
            };
            let serving = FarEnd {
                calls: Arc::clone(&far.calls),
                params: Arc::clone(&far.params),
                to_phone: Arc::clone(&far.to_phone),
                ended: Arc::clone(&far.ended),
            };
            std::thread::spawn(move || {
                let lines = BufReader::new(Pipe {
                    from: from_phone,
                    left: Vec::new(),
                });
                for line in lines.lines() {
                    let Ok(line) = line else { break };
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let method = request["method"].as_str().unwrap().to_string();
                    lock(&serving.calls).push(method.clone());
                    lock(&serving.params).push(request["params"].clone());
                    let reply = match answer(&method, &serving) {
                        Ok(result) => json!({ "id": request["id"], "result": result }),
                        Err(error) => json!({ "id": request["id"], "error": error }),
                    };
                    serving.send(&reply);
                }
            });
            let end_far = Arc::clone(&to_phone);
            let ended = Arc::clone(&far.ended);
            let carried = Carried {
                reader: Box::new(Pipe {
                    from: from_core,
                    left: Vec::new(),
                }),
                writer: Box::new(Sink(Some(to_core))),
                end: Box::new(move || {
                    ended.store(true, Ordering::SeqCst);
                    lock(&end_far).take();
                }),
                said: Arc::new(String::new),
            };
            (carried, far)
        }

        pub(crate) fn send(&self, line: &Value) {
            if let Some(to) = &*lock(&self.to_phone) {
                let _ = to.send(format!("{line}\n").into_bytes());
            }
        }

        pub(crate) fn event(&self, payload: Value) {
            self.send(&json!({ "event": SESSIONS_HELD, "payload": payload }));
        }

        /// Ends the stream from the machine's side.
        pub(crate) fn hang_up(&self) {
            lock(&self.to_phone).take();
        }
    }

    pub(crate) fn hello_ok() -> Result<Value, String> {
        Ok(json!({ "protocol": PROTOCOL, "version": "1.0.0", "machine": "m-1" }))
    }

    pub(crate) fn row(token: &str) -> Value {
        json!({ "token": token, "project": "/work/chord", "harness": "claude", "unread": false })
    }

    pub(crate) fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "waited for {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn tokens(machine: &Machine) -> Vec<String> {
        match machine.link() {
            Link::Held(rows) => rows.into_iter().map(|row| row.token).collect(),
            other => panic!("not held: {other:?}"),
        }
    }

    fn quiet() -> OnHeard {
        Arc::new(|_| {})
    }

    #[test]
    fn says_hello_asks_the_sessions_and_follows_their_changes() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            "sessions_held" => Ok(json!({ "rows": [row("a"), row("b")] })),
            _ => Err("no".into()),
        }));
        let (heard_tx, heard_rx) = mpsc::channel();
        let heard_tx = Mutex::new(heard_tx);
        let machine = Machine::open(
            carried,
            "Pixel 9",
            Arc::new(move |heard| lock(&heard_tx).send(heard).unwrap()),
        )
        .unwrap();
        assert_eq!(tokens(&machine), ["a", "b"]);
        assert_eq!(*lock(&far.calls), ["hello", "sessions_held"]);

        far.event(json!({ "rows": [row("c")], "gone": ["a"] }));
        assert_eq!(
            heard_rx.recv_timeout(Duration::from_secs(10)),
            Ok(Heard::Changed)
        );
        assert_eq!(tokens(&machine), ["b", "c"]);
        assert!(machine.standing());

        far.hang_up();
        assert_eq!(
            heard_rx.recv_timeout(Duration::from_secs(10)),
            Ok(Heard::Closed)
        );
        until("the connection is down", || !machine.standing());
    }

    #[test]
    fn the_hello_names_the_phone_and_the_protocols_it_speaks_and_no_client() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            _ => Ok(json!({ "rows": [] })),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet()).unwrap();
        assert_eq!(machine.link(), Link::Held(vec![]));
        assert_eq!(
            lock(&far.params)[0],
            json!({ "label": "Pixel 9", "protocol": [PROTOCOL_OLDEST, PROTOCOL] })
        );
    }

    #[test]
    fn an_event_while_the_sessions_are_asked_has_them_asked_again() {
        let asked = Arc::new(Mutex::new(0));
        let counted = Arc::clone(&asked);
        let (carried, _far) = FarEnd::start(Box::new(move |method, far| match method {
            "hello" => hello_ok(),
            "sessions_held" => {
                let mut asked = lock(&counted);
                *asked += 1;
                if *asked == 1 {
                    far.event(json!({ "rows": [row("old")], "gone": [] }));
                    Ok(json!({ "rows": [row("old")] }))
                } else {
                    Ok(json!({ "rows": [row("new")] }))
                }
            }
            _ => Err("no".into()),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet()).unwrap();
        assert_eq!(tokens(&machine), ["new"]);
        assert_eq!(*lock(&asked), 2);
    }

    #[test]
    fn a_machine_without_sessions_held_needs_an_update_and_is_let_go() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            _ => Err("no such method: sessions_held".into()),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet()).unwrap();
        assert_eq!(machine.link(), Link::Update);
        assert!(machine.standing(), "a machine to update is not asked again");
        until("the stream is ended", || far.ended.load(Ordering::SeqCst));
    }

    #[test]
    fn a_machine_that_speaks_no_protocol_of_the_phone_s_needs_an_update() {
        for hello in [
            Err("no such method: hello".to_string()),
            Ok(json!({ "version": "0.9.0" })),
            Ok(json!({ "protocol": PROTOCOL + 1, "version": "9.0.0" })),
            Err(chord_link::protocol::refusal(
                "0.9.0",
                [0, 0],
                [PROTOCOL_OLDEST, PROTOCOL],
                chord_link::protocol::Behind::Daemon,
            )),
        ] {
            let (carried, far) = FarEnd::start(Box::new(move |method, _| match method {
                "hello" => hello.clone(),
                _ => Ok(json!({ "rows": [] })),
            }));
            let machine = Machine::open(carried, "Pixel 9", quiet()).unwrap();
            assert_eq!(machine.link(), Link::Update);
            assert_eq!(*lock(&far.calls), ["hello"]);
        }
    }

    #[test]
    fn a_machine_that_refuses_is_a_failure_and_its_stream_ends() {
        let (carried, far) = FarEnd::start(Box::new(|_, _| Err("not allowed".into())));
        assert_eq!(
            Machine::open(carried, "Pixel 9", quiet()).err(),
            Some("not allowed".to_string())
        );
        until("the stream is ended", || far.ended.load(Ordering::SeqCst));
    }

    #[test]
    fn only_the_phone_s_methods_are_called() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            _ => Ok(json!({ "rows": [] })),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet()).unwrap();
        for method in ["start", "pty_write", "read_file", "integrated_start"] {
            assert!(machine.call(method, Value::Null).is_err());
        }
        assert!(machine.call("ping", Value::Null).is_ok());
        assert_eq!(*lock(&far.calls), ["hello", "sessions_held", "ping"]);
    }
}
