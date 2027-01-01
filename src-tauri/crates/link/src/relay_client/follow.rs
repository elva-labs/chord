//! Catching up a held list on a new opening of a relay session.
use crate::connection::Connection;
use serde_json::Value;
use std::time::{Duration, Instant};

pub const STAGE_WAIT: Duration = Duration::from_secs(5);

pub fn retry(tries: u32, stage: Duration) -> (Duration, Duration) {
    (
        Duration::from_secs(1 << tries.min(2)),
        (stage * 2).min(Duration::from_secs(20)),
    )
}

pub fn replayed(previous: Option<&str>, answer: &Value) -> bool {
    answer["resumed"] == true && previous.is_some() && previous == answer["instance"].as_str()
}

/// A ping reply follows all replayed events. A fresh snapshot races live
/// events, so the owner checks for intervening changes under its rows lock.
pub fn catch_up(
    connection: &Connection,
    replay: bool,
    wait: Duration,
    params: Value,
    mut asking: impl FnMut(bool),
    mut accept: impl FnMut(Value, bool) -> bool,
) -> Result<(), String> {
    if replay {
        asking(true);
        return connection
            .call_within("ping", Value::Null, wait)
            .map(|_| ());
    }
    let since = Instant::now();
    for attempt in 1..=4 {
        asking(false);
        let answer = connection.call_within(
            "sessions_held",
            params.clone(),
            wait.saturating_sub(since.elapsed()),
        )?;
        if accept(answer, attempt == 4) {
            return Ok(());
        }
    }
    Err("the held list changed while it was being read".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Accept,
    Hello,
    List,
    Replay,
}

/// A single greeting and its initial list or replay barrier.
pub struct Attempt(Box<dyn FnOnce(Option<Stage>) + Send>);

impl Attempt {
    pub(super) fn new(report: impl FnOnce(Option<Stage>) + Send + 'static) -> Self {
        Self(Box::new(report))
    }

    pub fn succeeded(self) {
        (self.0)(None);
    }

    pub fn failed(self, error: &str) {
        for (method, stage) in [
            ("hello", Stage::Hello),
            ("sessions_held", Stage::List),
            ("ping", Stage::Replay),
        ] {
            if error == crate::connection::no_answer(method) {
                (self.0)(Some(stage));
                return;
            }
        }
    }
}

#[test]
fn only_an_unanswered_opening_step_requests_recovery() {
    for (error, expected) in [
        ("no answer to hello in time", Some(Stage::Hello)),
        ("no answer to sessions_held in time", Some(Stage::List)),
        ("no answer to ping in time", Some(Stage::Replay)),
        ("no answer to pty_write in time", None),
        ("the connection closed", None),
        ("unknown method", None),
    ] {
        let (send, received) = std::sync::mpsc::channel();
        Attempt::new(move |stage| send.send(stage).unwrap()).failed(error);
        assert_eq!(received.try_recv().ok().flatten(), expected);
    }
}
