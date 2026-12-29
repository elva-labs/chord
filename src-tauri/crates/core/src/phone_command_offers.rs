//! Only complete, literal code that the user can read in one direction.
use crate::integrated::{Event, History};
use pulldown_cmark::{Event as Markdown, Options, Parser, Tag, TagEnd};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub(super) fn visible(text: &str) -> bool {
    static HIDDEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}[\p{Zs}&&[^ ]]\u{2800}\p{Default_Ignorable_Code_Point}]",
        )
        .unwrap()
    });
    !HIDDEN.is_match(text)
}

fn commands(text: &str) -> Vec<String> {
    // History truncates on a UTF-8 boundary without marking a cut block.
    if text.len() >= History::TEXT_KEEP - 3 || !text.contains("! ") || text.contains(['\r', '\0']) {
        return vec![];
    }
    let mut found = vec![];
    let mut line = |code: &str| {
        if let Some(raw) = code.strip_prefix("! ") {
            let command = raw.trim_matches(' ');
            if !command.is_empty()
                && command.len() <= 8192
                && visible(raw)
                && command.trim() == command
            {
                found.push(command.to_owned());
            }
        }
    };
    let mut block = None;
    let mut images = 0;
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Markdown::Start(Tag::Image { .. }) => images += 1,
            Markdown::End(TagEnd::Image) => images -= 1,
            _ if images > 0 => {}
            Markdown::Code(code) if !text[range.clone()].contains('\n') => line(&code),
            Markdown::Start(Tag::CodeBlock(_)) => block = Some(String::new()),
            Markdown::Text(part) => {
                if let Some(code) = &mut block {
                    code.push_str(&part);
                }
            }
            Markdown::End(TagEnd::CodeBlock) => {
                if let Some(code) = block.take() {
                    code.split('\n').for_each(&mut line);
                }
            }
            _ => {}
        }
    }
    found
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Line {
    pub block: String,
    pub text: String,
    pub index: usize,
    digest: [u8; 32],
    // A replacement in a live stream invalidates even a later restoration.
    revision: u64,
}

/// A replacement supersedes the whole block, including while it streams.
#[derive(Debug, Default, Clone)]
pub(crate) struct Blocks {
    by_block: BTreeMap<String, (u64, Vec<Line>)>,
    sequence: u64,
    revision: u64,
}

impl Blocks {
    /// A cut releases the shadow on saved history. Keep revision numbers
    /// increasing even if the harness reuses a removed block id.
    pub(crate) fn clear(&mut self) {
        self.by_block.clear();
    }

    pub(crate) fn observe(&mut self, event: &Event) {
        if matches!(
            event,
            Event::Text {
                parent: None,
                done: true,
                ..
            }
        ) {
            self.revision += 1;
        }
        self.read(event);
    }

    pub(super) fn read(&mut self, event: &Event) {
        let Event::Text {
            block,
            parent: None,
            text,
            done,
            may_offer_command,
        } = event
        else {
            return;
        };
        let (age, lines) = self.by_block.entry(block.clone()).or_default();
        lines.clear();
        if *done && *may_offer_command && block.len() <= 1024 {
            let found = commands(text);
            if !found.is_empty() {
                self.sequence += 1;
                *age = self.sequence;
                let digest = Sha256::digest(text).into();
                let skip = found.len().saturating_sub(1024);
                lines.extend(
                    found
                        .into_iter()
                        .enumerate()
                        .skip(skip)
                        .map(|(index, text)| Line {
                            block: block.clone(),
                            text,
                            index,
                            digest,
                            revision: self.revision,
                        }),
                );
            }
        }
    }

    pub(crate) fn lines(&self) -> impl Iterator<Item = &Line> {
        let mut blocks: Vec<_> = self
            .by_block
            .values()
            .filter(|(_, lines)| !lines.is_empty())
            .collect();
        blocks.sort_unstable_by_key(|(age, _)| std::cmp::Reverse(*age));
        blocks.into_iter().flat_map(|(_, lines)| lines.iter().rev())
    }

    pub(super) fn contains(&self, line: &Line) -> bool {
        self.by_block
            .get(&line.block)
            .is_some_and(|(_, lines)| lines.contains(line))
    }

    pub(super) fn shadow(&mut self, live: &Self) {
        self.by_block
            .retain(|block, _| !live.by_block.contains_key(block));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_shared_with_the_window() {
        let examples: Vec<(String, Vec<String>)> =
            serde_json::from_str(include_str!("../../../../tests/phone-command-offers.json"))
                .unwrap();
        for (markdown, expected) in examples {
            assert_eq!(commands(&markdown), expected, "{markdown:?}");
        }
    }

    #[test]
    fn only_whole_visible_lines() {
        for bad in [
            "\t", "\r", "\n", "\0", "\x1b", "\u{0085}", "\u{061c}", "\u{034f}", "\u{3164}",
            "\u{2067}", "\u{202e}", "\u{200b}", "\u{2028}", "\u{2029}", "\u{feff}", "\u{00a0}",
            "\u{3000}", "\u{2800}",
        ] {
            assert!(commands(&format!("`! echo{bad}x`")).is_empty(), "{bad:?}");
        }
        let line = |n| format!("`! {}`", "x".repeat(n));
        assert_eq!(commands(&line(8192)), ["x".repeat(8192)]);
        assert!(commands(&line(8193)).is_empty());
        assert!(commands(&format!("{}`! x`", " ".repeat(History::TEXT_KEEP))).is_empty());
    }

    #[test]
    fn only_the_last_finished_main_block_counts() {
        let mut blocks = Blocks::default();
        let event = |text: &str, parent, done| Event::Text {
            may_offer_command: true,
            block: "b".into(),
            text: text.into(),
            parent,
            done,
        };
        blocks.observe(&event("`! child`", Some("child".into()), true));
        blocks.observe(&Event::Text {
            block: "b".into(),
            text: "`! no`".into(),
            may_offer_command: false,
            parent: None,
            done: true,
        });
        blocks.observe(&Event::Plan {
            call: None,
            parent: None,
            text: Some("`! x`".into()),
            steps: vec![],
        });
        blocks.observe(&Event::ToolFinished {
            call: "b".into(),
            parent: None,
            output: "`! x`".into(),
            error: false,
            truncated: false,
            changes: vec![],
        });
        blocks.observe(&Event::Thinking {
            block: "b".into(),
            text: "`! secret`".into(),
            parent: None,
            done: true,
        });
        assert_eq!(blocks.lines().count(), 0);
        blocks.observe(&event("`! x`", None, true));
        let original = blocks.lines().next().unwrap().clone();
        for (words, done) in [
            ("`! x`", false),
            ("changed `! x`", true),
            ("", true),
            ("`! x`", true),
        ] {
            blocks.observe(&event(words, None, done));
            assert!(!blocks.contains(&original));
        }
    }
}
