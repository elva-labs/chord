//! Between a host's sessions and the hub it serves: each session accepted
//! is joined as a client of the hub on a thread of its own, the lines the
//! session's client sends are read by the hub as that client's requests,
//! and what the hub writes to the client comes back to the runner, with
//! the session it is for, as an event of the runner's own.

use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc};
use std::thread;

use serde_json::Value;

use crate::account_crypto::wire::Id;
use crate::hub::Closer;
use crate::served::Served;

use super::bridge::{Lines, Writer};

/// The hub's clients for a runner's sessions, by session.
pub(crate) struct Link<E> {
    served: Arc<Served>,
    events: mpsc::Sender<E>,
    /// The runner's event for a line the hub wrote to a session's client.
    line: fn(Id, String) -> E,
    /// The runner's event for a session's client having left the hub.
    gone: fn(Id) -> E,
    clients: HashMap<Id, mpsc::Sender<String>>,
    /// Sessions whose first line has not come yet.
    fresh: HashSet<Id>,
}

impl<E: Send + 'static> Link<E> {
    pub(crate) fn new(
        served: Arc<Served>,
        events: mpsc::Sender<E>,
        line: fn(Id, String) -> E,
        gone: fn(Id) -> E,
    ) -> Self {
        Link {
            served,
            events,
            line,
            gone,
            clients: HashMap::new(),
            fresh: HashSet::new(),
        }
    }

    /// Joins a client of the hub for a session just accepted.
    pub(crate) fn attach(&mut self, session: Id) {
        let (lines, from) = mpsc::channel();
        self.clients.insert(session, lines);
        self.fresh.insert(session);
        let writer = Writer::new(session, self.events.clone(), self.line);
        let (gone, left) = (self.events.clone(), self.events.clone());
        let event = self.gone;
        let closer: Closer = Box::new(move || {
            let _ = gone.send(event(session));
        });
        let served = Arc::clone(&self.served);
        thread::spawn(move || {
            if let Some(client) = served.client(Lines::new(from), Box::new(writer), Some(closer)) {
                served.hub.leave(client);
            }
            let _ = left.send(event(session));
        });
    }

    /// Hands the session's lines to its client of the hub, and says
    /// whether the first of them was a hello asking for a restart.
    pub(crate) fn lines(&mut self, session: Id, lines: Vec<String>) -> bool {
        let mut restart = false;
        for line in lines {
            if self.fresh.remove(&session) && asks_restart(&line) {
                restart = true;
            }
            if let Some(client) = self.clients.get(&session) {
                let _ = client.send(line);
            }
        }
        restart
    }

    /// The session ended, or its client left: the client's stream ends,
    /// and with it the client.
    pub(crate) fn detach(&mut self, session: Id) {
        self.clients.remove(&session);
        self.fresh.remove(&session);
    }

    /// Ends every client's stream.
    pub(crate) fn clear(&mut self) {
        self.clients.clear();
        self.fresh.clear();
    }
}

/// Whether a session's first line is a hello asking for a restart.
fn asks_restart(line: &str) -> bool {
    serde_json::from_str::<Value>(line)
        .is_ok_and(|value| value["method"] == "hello" && value["params"]["restart"] == true)
}
