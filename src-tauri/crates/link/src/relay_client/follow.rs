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
