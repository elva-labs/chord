//! What a session waits for from the user, in one short line, as a machine
//! tells another device of the account: "Wants to run cargo test", or the
//! question its agent asked.
//!
//! The line may hold a command, a path or a question, so it goes only over
//! the encrypted connection between two of the account's devices, and its
//! debug text says its length and nothing of what it holds.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

/// The most characters a line holds, the mark of a cut among them.
pub const LONGEST: usize = 160;

/// One line of at most [`LONGEST`] characters, never empty.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct WaitLine(String);

impl WaitLine {
    /// `text` as a line: each run of white space and control characters as
    /// one space, characters that draw nothing or turn the direction of
    /// the text left out, and what is past the bound cut with an ellipsis.
    /// None where nothing is left.
    pub fn of(text: &str) -> Option<Self> {
        let mut line = String::new();
        let mut held = 0;
        let mut gap = false;
        for c in text.chars().take(8192) {
            if c.is_whitespace() || c.is_control() {
                gap = held > 0;
                continue;
            }
            if unseen(c) {
                continue;
            }
            for next in gap.then_some(' ').into_iter().chain([c]) {
                if held == LONGEST {
                    let cut = line.pop().map_or(line.len(), |_| line.trim_end().len());
                    line.truncate(cut);
                    line.push('…');
                    return Some(WaitLine(line));
                }
                line.push(next);
                held += 1;
            }
            gap = false;
        }
        (held > 0).then_some(WaitLine(line))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether a character draws nothing or changes the direction of the text
/// around it.
fn unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

impl fmt::Debug for WaitLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WaitLine({} characters)", self.0.chars().count())
    }
}

/// Reads a line another build wrote, bounding it again. What is not text
/// reads as none, so a row that holds it still reads.
pub fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Option<WaitLine>, D::Error> {
    let said = serde_json::Value::deserialize(from)?;
    Ok(said.as_str().and_then(WaitLine::of))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Row {
        #[serde(default, deserialize_with = "read")]
        line: Option<WaitLine>,
    }

    fn row(json: &str) -> Option<WaitLine> {
        serde_json::from_str::<Row>(json).unwrap().line
    }

    #[test]
    fn a_line_is_one_line_within_its_bound() {
        let of = |text: &str| WaitLine::of(text).map(|line| line.0);
        assert_eq!(
            of("  Wants to run cargo\n\t test  "),
            Some("Wants to run cargo test".into())
        );
        assert_eq!(of(" \n"), None);
        assert_eq!(of("rm \u{202e}txt.a\u{200b}"), Some("rm txt.a".into()));
        let whole = "é".repeat(LONGEST);
        assert_eq!(of(&whole), Some(whole.clone()));
        let cut = of(&"é".repeat(LONGEST + 1)).unwrap();
        assert_eq!(cut.chars().count(), LONGEST);
        assert!(cut.ends_with("é…"));
        let words = of(&"a ".repeat(LONGEST)).unwrap();
        assert!(words.ends_with("a…"), "no space before the cut: {words}");
    }

    #[test]
    fn a_line_read_is_bounded_again_and_one_that_is_no_text_is_none() {
        assert_eq!(row("{}"), None);
        assert_eq!(row(r#"{"line":null}"#), None);
        assert_eq!(row(r#"{"line":3}"#), None);
        assert_eq!(row(r#"{"line":""}"#), None);
        let long = format!(r#"{{"line":"{}"}}"#, "a".repeat(5_000));
        assert_eq!(row(&long).unwrap().as_str().chars().count(), LONGEST);
    }

    #[test]
    fn its_debug_text_holds_nothing_of_it() {
        let line = WaitLine::of("Wants to run deploy --token hunter2").unwrap();
        let said = format!("{line:?} {:?}", row(r#"{"line":"hunter2"}"#));
        assert!(
            !said.contains("hunter2") && !said.contains("deploy"),
            "{said}"
        );
    }
}
