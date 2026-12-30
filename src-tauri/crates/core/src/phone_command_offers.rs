//! Only complete, literal code that the user can read in one direction.
use crate::integrated::{Event, History};
use pulldown_cmark::{Event as Markdown, Options, Parser, Tag, TagEnd};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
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

fn commands(text: &str, complete_reply: bool) -> Vec<String> {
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
            Markdown::Start(Tag::CodeBlock(kind)) => {
                block = Some((String::new(), kind.is_fenced(), range.start));
            }
            Markdown::Text(part) => {
                if let Some((code, _, end)) = &mut block {
                    *end = range.end;
                    code.push_str(&part);
                }
            }
            Markdown::End(TagEnd::CodeBlock) => {
                if let Some((code, fenced, end)) = block.take() {
                    // The parser closes a fence implicitly at EOF or the
                    // end of a container. Only an explicit fence extends
                    // the source range past the last code text.
                    if fenced && end == range.end {
                        let whole = code.strip_suffix('\n').unwrap_or(&code);
                        if let Some((prefix, _)) = whole.rsplit_once('\n') {
                            prefix.lines().for_each(&mut line);
                        }
                    } else if fenced || complete_reply || !text[range.end..].trim().is_empty() {
                        code.lines().for_each(&mut line);
                    }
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
    // File histories use timestamps. ACP's opening replay is already
    // limited to the conversation before this run.
    saved_at: Option<u64>,
    // A replacement in a live stream invalidates even a later restoration.
    revision: u64,
}

/// A replacement supersedes the whole block, including while it streams.
#[derive(Debug, Default, Clone)]
pub(crate) struct Blocks {
    by_block: BTreeMap<String, (u64, Vec<Line>)>,
    sequence: u64,
    through: Option<u64>,
    // Offers in the current turn stay private until its outcome is known.
    turn: Option<u64>,
    refused: bool,
    seen: HashSet<[u8; 32]>,
    pub(crate) replay: Option<Arc<History>>,
    pub(crate) before: Option<u64>,
    revision: u64,
}

impl Blocks {
    /// A cut releases the shadow on saved history. Keep revision numbers
    /// increasing even if the harness reuses a removed block id.
    pub(crate) fn clear(&mut self) {
        self.by_block.clear();
        self.seen.clear();
        self.replay = None;
        self.before = Some(crate::integrated::now_millis());
        self.turn = None;
        self.refused = false;
    }

    pub(super) fn saved(history: &History, timed: bool) -> Self {
        let mut blocks = Self::default();
        for item in &history.items {
            if timed && matches!(item.event, Event::Text { parent: None, .. }) {
                // A missing timestamp cannot establish that this or any later
                // reply predates a live session.
                let at = if item.at == 0 { u64::MAX } else { item.at };
                blocks.through = Some(at.max(blocks.through.unwrap_or_default()));
            }
            blocks.read(&item.event);
        }
        blocks.by_block.retain(|_, (_, lines)| !lines.is_empty());
        blocks
    }

    pub(crate) fn refuse_turn(&mut self) {
        self.refused = true;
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
        if let Event::Text {
            parent: None,
            text,
            done: true,
            ..
        } = event
        {
            // A saved copy can have a different id, even for refused
            // replies and earlier versions of a replaced block.
            if text.contains("! ") {
                self.seen.insert(Sha256::digest(text).into());
            }
        }
        self.read(event);
    }

    pub(super) fn read(&mut self, event: &Event) {
        match event {
            Event::TurnStarted { .. } => {
                self.turn.get_or_insert(self.sequence);
            }
            Event::TurnEnded { outcome, .. } => {
                let refused = std::mem::take(&mut self.refused);
                if let Some(start) = self.turn.take() {
                    if refused || *outcome != crate::integrated::Outcome::Done {
                        for (age, lines) in self.by_block.values_mut() {
                            if *age > start {
                                lines.clear();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        let Event::Text {
            block,
            parent: None,
            text,
            done,
            may_offer_command,
            complete_reply,
        } = event
        else {
            return;
        };
        let (age, lines) = self.by_block.entry(block.clone()).or_default();
        lines.clear();
        if *done && *may_offer_command && block.len() <= 1024 {
            let found = commands(text, *complete_reply);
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
                            saved_at: self.through,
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
            .filter(|(age, lines)| !lines.is_empty() && self.turn.is_none_or(|start| *age <= start))
            .collect();
        blocks.sort_unstable_by_key(|(age, _)| std::cmp::Reverse(*age));
        blocks.into_iter().flat_map(|(_, lines)| lines.iter().rev())
    }

    pub(super) fn contains(&self, line: &Line) -> bool {
        self.by_block.get(&line.block).is_some_and(|(age, lines)| {
            self.turn.is_none_or(|start| *age <= start) && lines.contains(line)
        })
    }

    pub(super) fn shadows(&self, line: &Line) -> bool {
        self.by_block.contains_key(&line.block)
            || self.seen.contains(&line.digest)
            || line
                .saved_at
                .zip(self.before)
                .is_some_and(|(at, before)| at >= before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acp_opening_and_history_agree_on_blocks_and_offers() {
        use crate::manifest_records::{replayed, CommandReplay};
        use serde_json::json;

        let user = |text: &str| json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":text}});
        let agent = |text: &str| json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}});
        let tool = || json!({"sessionUpdate":"tool_call","toolCallId":"t","title":"read","kind":"read","status":"completed"});
        let resource = json!({"sessionUpdate":"user_message_chunk","content":{"type":"resource_link","uri":"file:///a","name":"a","text":"/status"}});
        let cut = "~~~sh\n! echo partial";
        // The opening replay keeps only candidate text, without tools,
        // user messages or replies that cannot contain an offer.
        let candidates = |history: &History| {
            history
                .items
                .iter()
                .filter_map(|item| match &item.event {
                    Event::Text {
                        block,
                        text,
                        may_offer_command: true,
                        ..
                    } if text.contains("! ") => Some((block.clone(), text.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for (case, updates, expected) in [
            (
                "ordinary",
                vec![
                    user("hi"),
                    agent("`! one`"),
                    tool(),
                    agent("`! two`"),
                    user("go"),
                    agent("`! three`"),
                ],
                vec![
                    ("replayed-5", "three"),
                    ("replayed-3", "two"),
                    ("replayed-2", "one"),
                ],
            ),
            (
                "tool only",
                vec![user("hi"), tool(), user("go"), agent("`! three`")],
                vec![("replayed-3", "three")],
            ),
            (
                "then slash",
                vec![
                    user("hi"),
                    tool(),
                    user("/status"),
                    agent("Run `! harness`"),
                ],
                vec![],
            ),
            (
                "after slash",
                vec![user("/status"), tool(), user("go"), agent("`! mine`")],
                vec![("replayed-3", "mine")],
            ),
            (
                "resource only",
                vec![
                    user("hi"),
                    agent(cut),
                    resource.clone(),
                    agent("\nOK, stopped."),
                ],
                vec![],
            ),
            (
                "resource then offer",
                vec![user("hi"), agent(cut), resource, agent("\nRun `! whole`")],
                vec![("replayed-4", "whole")],
            ),
            (
                "text boundary",
                vec![
                    user("hi"),
                    agent(cut),
                    user("stop"),
                    agent("\nOK, stopped."),
                ],
                vec![],
            ),
        ] {
            let mut opening = CommandReplay::new();
            for update in &updates {
                opening.update(update);
            }
            let opening = opening.finish();
            let live = Blocks::saved(&opening, false);
            for policies in [false, true] {
                let history = replayed(crate::adapter::test_registry(), &updates, policies);
                assert_eq!(
                    candidates(&opening),
                    candidates(&history),
                    "{case}, policies={policies}"
                );
                let saved = Blocks::saved(&history, false);
                assert_eq!(
                    live.lines().collect::<Vec<_>>(),
                    saved.lines().collect::<Vec<_>>(),
                    "{case}, policies={policies}"
                );
            }
            assert_eq!(
                live.lines()
                    .map(|l| (l.block.as_str(), l.text.as_str()))
                    .collect::<Vec<_>>(),
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn unfinished_blocks_never_offer_a_cut_line() {
        for fence in ["```", "~~~~"] {
            for suffix in ["", "\n", "\n``"] {
                let text = format!("{fence}sh\n! first\n! cut{suffix}");
                let expected = if suffix == "\n``" {
                    vec!["first", "cut"]
                } else {
                    vec!["first"]
                };
                assert_eq!(super::commands(&text, true), expected);
            }
        }
        assert!(commands("> ```\n> ! cut\nafter").is_empty());
        assert_eq!(commands("> ```\n> ! whole\n> ```"), ["whole"]);
        assert!(commands("    ! x\n    ! cut\n").is_empty());
        assert_eq!(super::commands("    ! whole", true), ["whole"]);
        assert_eq!(commands("    ! whole\n\nafter"), ["whole"]);
    }

    fn commands(text: &str) -> Vec<String> {
        super::commands(text, false)
    }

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
    fn only_saved_text_before_the_current_run_counts() {
        let saved = Blocks::saved(
            &History {
                cut: false,
                items: [1, 10, 11, 0]
                    .into_iter()
                    .map(|at| crate::integrated::Said {
                        at,
                        model: None,
                        event: Event::Text {
                            block: at.to_string(),
                            text: format!("`! echo {at}`"),
                            parent: None,
                            done: true,
                            may_offer_command: true,
                            complete_reply: true,
                        },
                    })
                    .collect(),
            },
            true,
        );
        let live = Blocks {
            before: Some(10),
            ..Default::default()
        };
        assert_eq!(
            saved
                .lines()
                .filter(|l| !live.shadows(l))
                .map(|l| l.block.as_str())
                .collect::<Vec<_>>(),
            ["1"]
        );
        assert_eq!(saved.lines().count(), 4);
    }

    #[test]
    fn only_the_last_finished_main_block_counts() {
        let mut blocks = Blocks::default();
        let event = |text: &str, parent, done| Event::Text {
            complete_reply: false,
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
            complete_reply: false,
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
