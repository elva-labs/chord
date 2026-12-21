//! The edge every command answers the page through.

use std::panic::{self, catch_unwind, AssertUnwindSafe, Location};

use serde::Serialize;

/// What a command answers the page with when it fails: words for the
/// person at the phone. It never carries a key or a token, nor the text
/// of a panic, which may.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub message: String,
    /// The machine may have acted but its reply never arrived.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
    /// The peer answered with a refusal.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub refused: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub completed: bool,
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unsure: false,
            refused: false,
            completed: false,
        }
    }

    pub fn refusal(message: String) -> Self {
        Self {
            refused: true,
            ..Self::new(message)
        }
    }

    pub fn of_call(error: String) -> Self {
        Self {
            unsure: chord_link::connection::unanswered(&error),
            ..Self::new(error)
        }
    }
}

/// Logs each panic by where it happened alone. A panic's text may hold a
/// key or a token, so it never reaches the log, from a command or from any
/// other thread.
pub fn log_panics_by_location() {
    panic::set_hook(Box::new(|info| {
        eprintln!("{}", panic_line(info.location()))
    }));
}

/// The log's line for a panic at `location`.
fn panic_line(location: Option<&Location<'_>>) -> String {
    match location {
        Some(at) => format!(
            "chord-phone: a panic at {}:{}:{}",
            at.file(),
            at.line(),
            at.column()
        ),
        None => "chord-phone: a panic".to_string(),
    }
}

/// Runs a command's body, and answers a panic in it as a failure instead
/// of letting it unwind into the runtime. The command's name goes to the
/// app's log, beside the panic's location that the hook writes.
pub fn edge<T>(command: &str, body: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(answer) => answer,
        Err(_) => {
            eprintln!("chord-phone: the command {command} panicked");
            Err(Failure::new("Something went wrong in Chord. Try again."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_logged_by_its_location_alone() {
        let at = Location::caller();
        assert_eq!(
            panic_line(Some(at)),
            format!(
                "chord-phone: a panic at {}:{}:{}",
                at.file(),
                at.line(),
                at.column()
            )
        );
        assert_eq!(panic_line(None), "chord-phone: a panic");
    }

    #[test]
    fn answers_what_the_body_answers() {
        assert_eq!(edge("ok", || Ok::<_, Failure>(7)), Ok(7));
        assert_eq!(
            edge::<()>("refused", || Err(Failure::new("No."))),
            Err(Failure::new("No."))
        );
    }

    #[test]
    fn a_panic_is_a_failure_that_says_nothing_of_it() {
        let answer = edge::<()>("panics", || panic!("secret-token-material"));
        let failure = answer.unwrap_err();
        assert!(!failure.message.contains("secret"));
        assert_eq!(
            serde_json::to_value(&failure).unwrap(),
            serde_json::json!({ "message": "Something went wrong in Chord. Try again." })
        );
    }
}
