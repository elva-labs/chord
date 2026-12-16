//! The edge every command answers the page through.

use std::panic::{catch_unwind, AssertUnwindSafe};

use serde::Serialize;

/// What a command answers the page with when it fails: words for the
/// person at the phone. It never carries a key or a token, nor the text
/// of a panic, which may.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub message: String,
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Runs a command's body, and answers a panic in it as a failure instead
/// of letting it unwind into the runtime. The command's name, and nothing
/// of the panic, goes to the app's log.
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
