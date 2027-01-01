//! Between a host's sessions and the hub it serves: each session accepted
//! is joined as a client of the hub on a thread of its own, the lines the
//! session's client sends are read by the hub as that client's requests,
//! and what the hub writes to the client comes back to the runner, with
//! the session it is for, as an event of the runner's own.

use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc};
use std::thread;

use serde_json::{json, Value};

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
    /// Computers' sessions whose first line has not come yet. Only a
    /// computer may ask something of the host itself.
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

    /// Joins a client of the hub for a session just accepted, which `peer`
    /// opened.
    pub(crate) fn attach(&mut self, session: Id, peer: crate::caller::RelayDevice) {
        let (lines, from) = mpsc::channel();
        self.clients.insert(session, lines);
        if peer.is_computer() {
            self.fresh.insert(session);
        }
        let writer = Writer::new(session, self.events.clone(), self.line);
        let (gone, left) = (self.events.clone(), self.events.clone());
        let event = self.gone;
        let closer: Closer = Box::new(move || {
            let _ = gone.send(event(session));
        });
        let served = Arc::clone(&self.served);
        thread::spawn(move || {
            crate::relay::scheduling::interactive();
            let (reader, device) = (Lines::new(from), Some(peer));
            if let Some(client) = served.client_of(reader, Box::new(writer), Some(closer), device) {
                served.hub.leave(client);
            }
            let _ = left.send(event(session));
        });
    }

    pub(crate) fn fresh(&self, session: Id) -> bool {
        self.fresh.contains(&session)
    }

    /// Hands the session's lines to its client of the hub, and says what
    /// the first of them asked of the host itself, where it did. A hello
    /// asking for an update is the host's to answer, and the hub is not
    /// handed it.
    pub(crate) fn lines(&mut self, session: Id, lines: Vec<String>) -> Option<Asked> {
        let mut asked = None;
        for line in lines {
            if self.fresh.remove(&session) {
                asked = asks(&line);
                if matches!(asked, Some(Asked::Update(_))) {
                    continue;
                }
            }
            if let Some(client) = self.clients.get(&session) {
                let _ = client.send(line);
            }
        }
        asked
    }

    /// Where a line for the session's client goes, past the hub.
    pub(crate) fn answer(&self, session: Id) -> impl Fn(String) + Send + 'static {
        let (events, line) = (self.events.clone(), self.line);
        move |said| {
            let _ = events.send(line(session, said));
        }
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

/// What a session's first line may ask of the host itself, in a hello,
/// whatever protocol either end speaks.
#[derive(Debug, PartialEq)]
pub(crate) enum Asked {
    /// `restart: true`: an older daemon is stopped and the build on the
    /// disk started.
    Restart,
    /// `update: true`: the build is updated to the latest of its channel
    /// and started. Holds the hello's id, for the answer.
    Update(Value),
}

fn asks(line: &str) -> Option<Asked> {
    let value = serde_json::from_str::<Value>(line).ok()?;
    if value["method"] != "hello" {
        return None;
    }
    if value["params"]["update"] == true {
        Some(Asked::Update(value["id"].clone()))
    } else if value["params"]["restart"] == true {
        Some(Asked::Restart)
    } else {
        None
    }
}

/// The answer to a hello that asked for an update: the version put on the
/// disk as `updated`, the one already there as `current`, or why not.
pub(crate) fn update_answer(id: &Value, outcome: Result<Option<String>, String>) -> String {
    let answer = match outcome {
        Ok(Some(version)) => json!({ "id": id, "result": { "updated": version } }),
        Ok(None) => json!({ "id": id, "result": { "current": env!("CARGO_PKG_VERSION") } }),
        Err(error) => json!({ "id": id, "error": error }),
    };
    answer.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_crypto::wire::Platform;

    #[test]
    fn only_a_computer_restarts_or_updates_the_host() {
        crate::scratch::isolate();
        let hub = crate::hub::Hub::new(crate::hub::Limits::default());
        let core = Arc::new(crate::api::Core::new(hub.clone()));
        let served = Served::desktop(core, hub);
        let (events, _heard) = mpsc::channel();
        let mut link = Link::new(served, events, |_, _| (), |_| ());
        let session = Id::from([7; 16]);
        for (platform, may) in [
            (Some(Platform::Linux), true),
            (Some(Platform::Android), false),
            (Some(Platform::Ios), false),
            (None, false),
        ] {
            for ask in ["restart", "update"] {
                let id = Id::from([4; 16]);
                link.attach(session, crate::caller::RelayDevice { id, platform });
                let hello = json!({"id": 1, "method": "hello", "params": {ask: true}});
                let asked = link.lines(session, vec![hello.to_string()]);
                assert_eq!(asked.is_some(), may, "{platform:?} {ask}");
                link.detach(session);
            }
        }
    }

    #[test]
    fn a_hello_asks_for_a_restart_or_an_update_and_nothing_else_does() {
        assert_eq!(
            asks(r#"{"id":1,"method":"hello","params":{"restart":true}}"#),
            Some(Asked::Restart)
        );
        assert_eq!(
            asks(r#"{"id":4,"method":"hello","params":{"update":true,"restart":true}}"#),
            Some(Asked::Update(Value::from(4)))
        );
        assert_eq!(asks(r#"{"id":1,"method":"hello","params":{}}"#), None);
        assert_eq!(
            asks(r#"{"id":1,"method":"ping","params":{"update":true}}"#),
            None
        );
        assert_eq!(asks("not json"), None);
    }
}
