//! Antigravity CLI's records and how a conversation is taken up again.

use std::path::{Path, PathBuf};

use crate::going_on::{decided, GoingOn, EXCHANGES};
use crate::integrated::History;
use crate::records::{Records, RecordsCtx, TakeUp};
use crate::transcripts::Transcript;

/// Antigravity CLI's records: its index of conversations, and the
/// readable record it writes of each, under its folder in the home.
pub struct AntigravityRecords;

pub static ANTIGRAVITY_RECORDS: AntigravityRecords = AntigravityRecords;

impl Records for AntigravityRecords {
    fn list(&self, ctx: &RecordsCtx, project: &Path) -> Vec<Transcript> {
        crate::antigravity_index::list(&ctx.dir, project)
    }

    fn list_many(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
        crate::antigravity_index::list_many(&ctx.dir, projects)
    }

    /// The title the index keeps for the conversation, else its first
    /// prompt.
    fn title(&self, ctx: &RecordsCtx, session: &str) -> Option<String> {
        crate::antigravity_index::title_of(&ctx.dir, session)
    }

    fn command_file(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
    ) -> Option<std::path::PathBuf> {
        crate::antigravity_index::transcript_path(&ctx.dir, session)
    }

    /// Read from the conversation's readable record, which is kept by id
    /// wherever the conversation ran.
    fn history(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
    ) -> Result<History, String> {
        let path = crate::antigravity_index::transcript_path(&ctx.dir, session)
            .filter(|path| path.is_file())
            .ok_or_else(|| {
                format!(
                    "Antigravity CLI has no record of it in {}",
                    crate::account::shown(ctx.home, &ctx.dir)
                )
            })?;
        crate::history_read_cache::try_read(&path, "antigravity".into(), || {
            crate::antigravity_history::try_read(ctx.registry, &path)
        })
    }

    /// Judged from the conversation's stored state and readable record.
    /// Missing where both `conversations/` and `conversation_summaries.db`
    /// are readable and neither holds the conversation (as after
    /// `agy conversations clean`, which leaves the readable log behind), or
    /// where `brain/` is readable and holds no readable record of it; whole
    /// where none of that says it is gone.
    fn going_on(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
        take: &TakeUp,
    ) -> GoingOn {
        if crate::antigravity_index::cleaned(&ctx.dir, session) {
            return crate::going_on::missing(take.notes);
        }
        let Some(path) = crate::antigravity_index::transcript_path(&ctx.dir, session) else {
            return crate::going_on::whole();
        };
        if !path.is_file() {
            return if matches!(path.try_exists(), Ok(false))
                && crate::antigravity_index::conversations_kept(&ctx.dir)
            {
                crate::going_on::missing(take.notes)
            } else {
                crate::going_on::whole()
            };
        }
        if !take.notes_on {
            return crate::going_on::whole();
        }
        judge_transcript(&path, take.notes, take.now, take.always)
    }
}

/// How an Antigravity CLI conversation is taken up again, from its readable
/// record, with the readings [`crate::antigravity_history::standing`] takes
/// where the CLI does not say. The briefing names the record that holds
/// every step whole. A record that does not say how the conversation stands
/// is resumed whole.
fn judge_transcript(
    transcript: &Path,
    notes: impl FnOnce(Option<i64>) -> Option<String>,
    now: u64,
    always: bool,
) -> GoingOn {
    let standing = crate::antigravity_history::standing(transcript);
    let searched = crate::antigravity_history::searched(transcript);
    decided(&searched, standing, notes, now, always, false, || {
        (
            crate::antigravity_history::first_said(transcript),
            crate::antigravity_history::last_said(transcript, EXCHANGES),
        )
    })
}
