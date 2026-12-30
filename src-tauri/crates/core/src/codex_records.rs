//! Codex's records and how a conversation is taken up again.

use std::path::{Path, PathBuf};

use crate::going_on::{decided, GoingOn, EXCHANGES};
use crate::integrated::{Back, History, Point, Points};
use crate::records::{GoingBack, Records, RecordsCtx, TakeUp, FIRST, UNSAID};
use crate::transcripts::Transcript;

/// Why a Codex conversation cannot go back to before a message alone.
const TAKEN_INTO: &str = "Codex took this message into a turn that was running, which goes back with the message that began it.";

/// Codex's records: its index of threads under its home, and each
/// thread's turns read through a Codex of its own.
pub struct CodexRecords;

pub static CODEX_RECORDS: CodexRecords = CodexRecords;

pub(crate) fn first_briefing(path: &Path, id: &str) -> Option<String> {
    use crate::history_repair::{content, rows, source};
    for row in rows(path)? {
        let row = row?;
        let payload = &row["payload"];
        match row["type"].as_str()? {
            "session_meta" if payload["id"] != id || !payload["forked_from_id"].is_null() => {
                return None
            }
            "event_msg" => match payload["type"].as_str()? {
                "user_message" => return source(payload["message"].as_str()?),
                "item_completed" if payload["item"]["type"] == "UserMessage" => {
                    return source(content(&payload["item"]["content"])?)
                }
                "agent_message" | "task_complete" => return None,
                _ => {}
            },
            "response_item" if payload["type"] == "message" && payload["role"] == "user" => {
                let text = content(&payload["content"])?;
                // Codex emits environment and project instructions as
                // user-role context before the first user input.
                if !text.starts_with("<environment_context>")
                    && !text.starts_with("# AGENTS.md instructions for ")
                {
                    return source(text);
                }
            }

            _ => {}
        }
    }
    None
}

impl Records for CodexRecords {
    fn briefing_source(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
    ) -> Option<String> {
        let path = crate::codex::rollout_path(&ctx.dir, session)?;
        first_briefing(&path, session)
    }

    fn list(&self, ctx: &RecordsCtx, project: &Path) -> Vec<Transcript> {
        crate::codex::list(&ctx.dir, project)
    }

    fn list_many(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
        crate::codex::list_many(&ctx.dir, projects)
    }

    /// The name the index keeps for the thread.
    fn title(&self, ctx: &RecordsCtx, session: &str) -> Option<String> {
        crate::codex::title_of(&ctx.dir, session)
    }

    fn command_file(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
    ) -> Option<std::path::PathBuf> {
        crate::codex::rollout_path(&ctx.dir, session)
    }

    fn turns(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
    ) -> Option<crate::one_row::Turns> {
        crate::codex::turns_of(&ctx.dir, session)
    }

    /// Read through a Codex started under the account's home, or with no
    /// home named, so that Codex finds its own as it would anywhere.
    fn history(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<History, String> {
        let load = || {
            crate::codex_history::read_thread(ctx.vars, ctx.given.as_deref(), project, cwd, session)
        };
        if let Some(path) = crate::codex::rollout_path(&ctx.dir, session) {
            crate::history_read_cache::try_read(&path, "codex".into(), load)
        } else {
            load()
        }
    }

    /// Missing where the index has no such thread, whole with notes off or
    /// where it has no rollout, and otherwise judged from the rollout. A
    /// Codex conversation is never held at a point.
    fn going_on(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
        take: &TakeUp,
    ) -> GoingOn {
        if crate::codex::thread_missing(&ctx.dir, session) {
            return crate::going_on::missing(take.notes);
        }
        if !take.notes_on {
            return crate::going_on::whole();
        }
        let Some(rollout) = crate::codex::rollout_path(&ctx.dir, session) else {
            return crate::going_on::whole();
        };
        judge_rollout(&rollout, take.notes, take.now, take.always)
    }

    /// Read through a Codex of its own, as a history is, which takes a
    /// second or two. A message taken into a turn that was running goes
    /// back with the message that began it.
    fn points(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<Points, String> {
        let (marks, why) =
            crate::codex_history::marks(ctx.vars, ctx.given.as_deref(), project, cwd, session)?;
        Ok(Points {
            points: marks
                .into_iter()
                .map(|mark| Point {
                    message: mark.message,
                    conversation: mark.first,
                    files: false,
                    why: (!mark.first).then(|| TAKEN_INTO.to_string()),
                })
                .collect(),
            why: why.map(str::to_string),
        })
    }

    /// In the running process, to before the turn the message began. Codex
    /// puts no files back.
    #[allow(clippy::too_many_arguments)]
    fn back(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        message: &str,
        _conversation: bool,
        files: bool,
    ) -> Result<GoingBack, String> {
        if files {
            return Err(crate::codex_app_server::NO_FILES.into());
        }
        let (marks, why) =
            crate::codex_history::marks(ctx.vars, ctx.given.as_deref(), project, cwd, session)?;
        if let Some(why) = why {
            return Err(why.into());
        }
        let mark = marks
            .into_iter()
            .find(|mark| mark.message == message)
            .ok_or(UNSAID)?;
        if !mark.first {
            return Err(TAKEN_INTO.into());
        }
        Ok(GoingBack {
            back: Back::Turn(mark.turn),
            held: None,
        })
    }

    /// Keeping the turn before the one the message began, so the fork
    /// holds what going back to before it would keep.
    fn fork_at(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        message: Option<&str>,
    ) -> Result<Option<String>, String> {
        let Some(message) = message else {
            return Ok(None);
        };
        let (marks, why) =
            crate::codex_history::marks(ctx.vars, ctx.given.as_deref(), project, cwd, session)?;
        if let Some(why) = why {
            return Err(why.into());
        }
        let mark = marks
            .into_iter()
            .find(|mark| mark.message == message)
            .ok_or(UNSAID)?;
        if !mark.first {
            return Err(TAKEN_INTO.into());
        }
        mark.before.map(Some).ok_or_else(|| FIRST.to_string())
    }

    /// Read from the thread's rollout.
    fn last_turn(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        session: &str,
    ) -> Option<serde_json::Value> {
        crate::codex::rollout_path(&ctx.dir, session)
            .and_then(|path| crate::codex_rollout::last_turn(&path))
    }
}

/// How a Codex conversation is taken up again, from its rollout: as
/// [`crate::claude_records::judge`] takes a Claude Code one up, or with
/// `always` as [`crate::claude_records::from_notes`] does, with the
/// readings [`crate::codex_rollout::standing`] takes where Codex does not
/// say. A rollout that does not say how the conversation stands is resumed
/// whole. A Codex conversation is never held at a point.
pub(crate) fn judge_rollout(
    rollout: &Path,
    notes: impl FnOnce(Option<i64>) -> Option<String>,
    now: u64,
    always: bool,
) -> GoingOn {
    let standing = crate::codex_rollout::standing(rollout);
    decided(rollout, standing, notes, now, always, false, || {
        (
            crate::codex_rollout::first_said(rollout),
            crate::codex_rollout::last_said(rollout, EXCHANGES),
        )
    })
}
