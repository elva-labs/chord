//! Between a session's records and the hub's lines. The hub writes and
//! reads Chord's protocol as JSON lines, as `chord-remote serve` does; a session
//! carries each line as a record, except a terminal's output, which goes
//! as its raw bytes and is made back into the `pty_output` event it stood
//! for at the other end.

use std::io::{self, BufRead, Read, Write};
use std::sync::mpsc;

use base64::Engine;
use serde_json::{json, Value};

use crate::account_crypto::wire::{Id, MAX_RECORD_BYTES, RECORD_HEADER_BYTES};
use crate::relay::records::{Incoming, Outgoing};

/// The record for one line the hub sends: a terminal's output as its
/// bytes, an event as a streamed line, anything else as a message that
/// goes at once. Output the hub marks `truncated` keeps its line, since
/// the bytes alone would lose what it says.
pub fn outgoing(line: &str) -> Outgoing {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Outgoing::Message(line.to_string());
    };
    if line.len() > MAX_RECORD_BYTES - RECORD_HEADER_BYTES
        && value.get("id").is_some_and(Value::is_u64)
        && value.get("result").is_some()
        && value.get("method").is_none()
        && value.get("event").is_none()
    {
        return Outgoing::Message(
            json!({
                "id": value["id"],
                "error": "The desktop's reply exceeds the relay's 16 MiB message limit."
            })
            .to_string(),
        );
    }
    let Some(event) = value.get("event").and_then(Value::as_str) else {
        return Outgoing::Message(line.to_string());
    };
    if event == crate::protocol::PTY_OUTPUT {
        if let Some(terminal) = terminal_output(&value["payload"]) {
            return terminal;
        }
    }
    Outgoing::Event(line.to_string())
}

fn terminal_output(payload: &Value) -> Option<Outgoing> {
    let object = payload.as_object()?;
    if object.len() != 3 {
        return None;
    }
    let terminal = object.get("id")?.as_str()?.to_string();
    let offset = object.get("offset")?.as_u64()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(object.get("data")?.as_str()?)
        .ok()?;
    Some(Outgoing::Terminal {
        terminal,
        offset,
        bytes,
    })
}

/// The line a record read from a session stands for.
pub fn incoming_line(incoming: Incoming) -> String {
    match incoming {
        Incoming::Line(line) => line,
        Incoming::Terminal {
            terminal,
            offset,
            bytes,
        } => json!({
            "event": crate::protocol::PTY_OUTPUT,
            "payload": {
                "id": terminal,
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
                "offset": offset,
            },
        })
        .to_string(),
    }
}

/// The lines a session's client sends, read by the hub as a stream. It
/// ends when the session does, which drops the sender.
pub struct Lines {
    from: mpsc::Receiver<String>,
    held: Vec<u8>,
    at: usize,
}

impl Lines {
    pub fn new(from: mpsc::Receiver<String>) -> Self {
        Lines {
            from,
            held: Vec::new(),
            at: 0,
        }
    }
}

impl Read for Lines {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let available = self.fill_buf()?;
        let n = available.len().min(buf.len());
        buf[..n].copy_from_slice(&available[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Lines {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.at >= self.held.len() {
            match self.from.recv() {
                Ok(line) => {
                    self.held = line.into_bytes();
                    self.held.push(b'\n');
                    self.at = 0;
                }
                Err(_) => return Ok(&[]),
            }
        }
        Ok(&self.held[self.at..])
    }

    fn consume(&mut self, amount: usize) {
        self.at = (self.at + amount).min(self.held.len());
    }
}

/// What the hub writes to a session's client, cut into lines and handed to
/// the host with the session they are for.
pub struct Writer<T> {
    session: Id,
    to: mpsc::Sender<T>,
    wrap: fn(Id, String) -> T,
    partial: Vec<u8>,
}

impl<T> Writer<T> {
    pub fn new(session: Id, to: mpsc::Sender<T>, wrap: fn(Id, String) -> T) -> Self {
        Writer {
            session,
            to,
            wrap,
            partial: Vec::new(),
        }
    }
}

impl<T> Write for Writer<T> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.partial.extend_from_slice(bytes);
        while let Some(end) = self.partial.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line[..end]).into_owned();
            if line.is_empty() {
                continue;
            }
            self.to
                .send((self.wrap)(self.session, line))
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the host has stopped"))?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_crypto::wire::{MAX_RECORD_BYTES, RECORD_HEADER_BYTES};

    #[test]
    fn an_oversized_answer_reports_the_limit_without_ending_the_session() {
        let line = json!({ "id": 7, "result": "x".repeat(18_000_000) }).to_string();
        let Outgoing::Message(answer) = outgoing(&line) else {
            panic!("a message")
        };
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["id"], 7);
        assert!(answer["error"].as_str().unwrap().contains("16 MiB"));
        assert!(answer.get("result").is_none());
        assert!(outgoing(&answer.to_string()).encode().len() <= MAX_RECORD_BYTES);
    }

    #[test]
    fn an_answer_at_the_limit_is_unchanged() {
        let overhead = json!({ "id": 7, "result": "" }).to_string().len();
        let line = json!({ "id": 7, "result": "x".repeat(MAX_RECORD_BYTES - RECORD_HEADER_BYTES - overhead) }).to_string();
        assert_eq!(outgoing(&line), Outgoing::Message(line));
    }
}
