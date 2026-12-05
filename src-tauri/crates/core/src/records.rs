//! A harness's own records of its sessions, read through one trait.
//!
//! Each harness keeps the sessions it has had where it chooses and in a
//! format of its own: Claude Code in transcript files under its
//! configuration directory, Codex in an index and rollouts under its home,
//! read partly through Codex itself. The core asks every harness the same
//! questions through [`Records`], reached from its adapter, and never
//! chooses a reader by the harness's name. A harness whose adapter gives no
//! records has no past sessions, titles or history in Chord, its
//! conversations are taken up whole, none is held at a point, and none can
//! go back.
//!
//! The readers themselves live in their own modules and read defensively:
//! a record in a format they do not know is missing, never an error. The
//! implementations here only hand them what they read from.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::adapter::Description;
use crate::going_on::GoingOn;
use crate::integrated::{Back, History, Point, Points};
use crate::rewind::Held;
use crate::transcripts::Transcript;

/// Why a message cannot be gone back to: it is not in the conversation.
pub(crate) const UNSAID: &str = "That message is not in the conversation as the agent keeps it.";

/// Why no message of a Claude Code conversation can be gone back to.
const UNFOLLOWED: &str = "Claude Code's record of this conversation could not be followed.";

/// Why a Claude Code conversation cannot go back to before a message.
const COMPACTED: &str =
    "The conversation was compacted after this message, so it cannot go back to before it.";

/// Why a Codex conversation cannot go back to before a message alone.
const TAKEN_INTO: &str = "Codex took this message into a turn that was running, which goes back with the message that began it.";

/// Why a conversation of a harness that goes back no way cannot go back.
pub(crate) fn cannot_go_back(agent: &str) -> String {
    format!("{agent} cannot go back")
}

/// What a harness's records are read with, for one call: built once by the
/// core from the account the call names, so the callers pass nothing that
/// belongs to one harness.
pub struct RecordsCtx<'a> {
    /// The core's startup registry.
    pub registry: &'a crate::adapter::Registry,
    /// The harness whose records they are.
    pub harness: &'a Description,
    /// The user's home.
    pub home: &'a Path,
    /// The harness's directory under the account the call names: the
    /// account's own, else the one the captured environment names, else
    /// the harness's default directory under the home.
    pub dir: PathBuf,
    /// The account's directory for the harness as the window gave it, with
    /// `~` expanded, when it gave one. None for the harness's own, which a
    /// harness that resolves its directory itself is then left to find.
    pub given: Option<PathBuf>,
    /// The captured environment, which the harness's programs run with.
    pub vars: &'a HashMap<String, String>,
    /// The points conversations went back to, held until they go on.
    pub held: &'a Held,
}

impl<'a> RecordsCtx<'a> {
    /// The context for `harness` under the account whose directory for it
    /// is `config_dir`, or the harness's own.
    pub fn new(
        registry: &'a crate::adapter::Registry,
        harness: &'a Description,
        home: &'a Path,
        config_dir: Option<&str>,
        vars: &'a HashMap<String, String>,
        held: &'a Held,
    ) -> Self {
        Self {
            registry,
            harness,
            home,
            dir: crate::account::harness_dir(harness, home, config_dir, vars),
            given: config_dir
                .filter(|dir| !dir.trim().is_empty())
                .map(|dir| crate::account::expand(home, dir)),
            vars,
            held,
        }
    }
}

/// How a harness's past sessions and what was said in them are read.
pub trait Records: Send + Sync {
    /// The sessions the harness has had in `project`, newest first.
    fn list(&self, ctx: &RecordsCtx, project: &Path) -> Vec<Transcript> {
        self.list_many(ctx, &[project.to_path_buf()])
            .pop()
            .unwrap_or_default()
    }

    /// The past sessions of each project given, in the order given. One
    /// read of the harness's records serves them all, since a call per
    /// project is too slow for the sessions pane.
    fn list_many(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<Transcript>>;

    /// What the harness calls a session now, where it keeps a name for it.
    fn title(&self, ctx: &RecordsCtx, session: &str) -> Option<String>;

    /// What a conversation said and did before, as the events a session of
    /// it would have sent. `cwd` is the folder under the project it ran in,
    /// when not the project itself. An error says why it could not be read.
    fn history(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<History, String>;

    /// How a conversation is taken up again: whole, missing where its
    /// records were read and hold nothing of it, or from its notes where it
    /// is cold and large, or always with `take.always`. Each harness checks
    /// what it can in its own order. Whole by default.
    fn going_on(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
        _take: &TakeUp,
    ) -> GoingOn {
        crate::going_on::whole()
    }

    /// The entry a conversation is held at, where it went back to one and
    /// has not gone on since. None by default.
    fn held(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
    ) -> Option<String> {
        None
    }

    /// The newest entry of a conversation's record, which a hold at an
    /// earlier entry is kept against. None by default, and where it cannot
    /// be read.
    fn leaf(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
    ) -> Option<String> {
        None
    }

    /// Where a conversation can go back to: each message of the user's in
    /// it as the harness keeps it now, oldest first, and whether the
    /// conversation and the files can each go back to before it. None by
    /// default, which the window draws as a conversation that cannot go
    /// back.
    fn points(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
    ) -> Result<Points, String> {
        Ok(Points::default())
    }

    /// How a conversation goes back to before `message`, the conversation
    /// with `conversation` and the files with `files`, and the entry it is
    /// held at already. Fails, with nothing changed, where it cannot go
    /// back there, and by default.
    #[allow(clippy::too_many_arguments)]
    fn back(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
        _message: &str,
        _conversation: bool,
        _files: bool,
    ) -> Result<GoingBack, String> {
        Err(cannot_go_back(&ctx.harness.id))
    }

    /// The tokens and context of a conversation's last turn, for the usage
    /// log of a session in a terminal. None by default.
    fn last_turn(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
    ) -> Option<serde_json::Value> {
        None
    }
}

/// What a conversation is taken up with, for one call to
/// [`Records::going_on`].
pub struct TakeUp<'a> {
    /// Whether notes are switched on. With them off a conversation is
    /// still looked for, so one nothing is stored under is missing.
    pub notes_on: bool,
    /// The session's brief and list, given the time in seconds after which
    /// a note was kept on a turn the conversation went back on.
    pub notes: &'a dyn Fn(Option<i64>) -> Option<String>,
    /// The time, in milliseconds.
    pub now: u64,
    /// Whether it goes on from its notes whatever its size and however long
    /// it rested.
    pub always: bool,
}

/// How a conversation goes back, as [`Records::back`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoingBack {
    pub back: Back,
    /// The entry the conversation is held at already, from going back
    /// before, which it goes on from where it does not go back now.
    pub held: Option<String>,
}

/// Claude Code's records: a transcript file per session under the
/// configuration directory, in a folder named for the project.
pub struct ClaudeCodeRecords;

pub static CLAUDE_CODE_RECORDS: ClaudeCodeRecords = ClaudeCodeRecords;

impl Records for ClaudeCodeRecords {
    fn list(&self, ctx: &RecordsCtx, project: &Path) -> Vec<Transcript> {
        crate::transcripts::list(&ctx.dir, project)
    }

    fn list_many(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
        crate::transcripts::list_many(&ctx.dir, projects)
    }

    /// The name the user gave the session, which its transcript keeps.
    fn title(&self, ctx: &RecordsCtx, session: &str) -> Option<String> {
        crate::transcripts::given_name(&ctx.dir, session)
    }

    /// Read from the session's transcript in the project, or in the folder
    /// under it the session ran in. A conversation held at the point it
    /// went back to reads as far as that point.
    fn history(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<History, String> {
        let Some(path) = crate::claude_history::find(&ctx.dir, project, cwd, session) else {
            return Err(format!(
                "Claude Code has no transcript of it in {}",
                crate::account::shown(ctx.home, &ctx.dir)
            ));
        };
        let leaf = crate::claude_history::leaf(&path);
        let at = ctx.held.at(session, leaf.as_deref());
        Ok(crate::claude_history::read_until(&path, at.as_deref()))
    }

    /// Whole where the transcript folders could not be read, missing where
    /// they hold no transcript of it, whole with notes off, and otherwise
    /// judged and briefed as it stands at the point it is held at.
    fn going_on(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        take: &TakeUp,
    ) -> GoingOn {
        let path = match crate::claude_history::locate(&ctx.dir, project, cwd, session) {
            Ok(Some(path)) => path,
            Ok(None) => return crate::going_on::missing(take.notes),
            Err(_) => return crate::going_on::whole(),
        };
        if !take.notes_on {
            return crate::going_on::whole();
        }
        let leaf = crate::claude_history::leaf(&path);
        let held = ctx.held.at(session, leaf.as_deref());
        if take.always {
            crate::going_on::from_notes(&path, take.notes, take.now, held.as_deref())
        } else {
            crate::going_on::judge(&path, take.notes, take.now, held.as_deref())
        }
    }

    /// Held until the transcript holds the cut, which Claude Code writes
    /// with the next message sent from the point.
    fn held(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<String> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session)?;
        let leaf = crate::claude_history::leaf(&path);
        ctx.held.at(session, leaf.as_deref())
    }

    fn leaf(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<String> {
        crate::claude_history::find(&ctx.dir, project, cwd, session)
            .and_then(|path| crate::claude_history::leaf(&path))
    }

    /// Read from the transcript, as far as the point the conversation is
    /// held at. A message after a compaction cannot take the conversation
    /// back to before it.
    fn points(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<Points, String> {
        let Some(path) = crate::claude_history::find(&ctx.dir, project, cwd, session) else {
            return Ok(Points::default());
        };
        let leaf = crate::claude_history::leaf(&path);
        let at = ctx.held.at(session, leaf.as_deref());
        let Some(marks) = crate::claude_history::marks(&path, at.as_deref()) else {
            return Ok(Points {
                points: Vec::new(),
                why: Some(UNFOLLOWED.into()),
            });
        };
        Ok(Points {
            points: marks
                .into_iter()
                .map(|mark| Point {
                    message: mark.message,
                    conversation: mark.resumable,
                    files: mark.files,
                    why: (!mark.resumable).then(|| COMPACTED.to_string()),
                })
                .collect(),
            why: None,
        })
    }

    /// By starting again from the entry before the message, or with the
    /// files alone where the conversation stays.
    #[allow(clippy::too_many_arguments)]
    fn back(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        message: &str,
        conversation: bool,
        files: bool,
    ) -> Result<GoingBack, String> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session).ok_or(UNSAID)?;
        let leaf = crate::claude_history::leaf(&path);
        let held = ctx.held.at(session, leaf.as_deref());
        let mark = crate::claude_history::marks(&path, held.as_deref())
            .ok_or(UNFOLLOWED)?
            .into_iter()
            .find(|mark| mark.message == message)
            .ok_or(UNSAID)?;
        if files && !mark.files {
            return Err("Claude Code kept no files from before this message.".into());
        }
        let back = if !conversation {
            Back::Files
        } else if !mark.resumable {
            return Err(COMPACTED.into());
        } else {
            Back::Entry(mark.at)
        };
        Ok(GoingBack { back, held })
    }

    /// Read from the transcript.
    fn last_turn(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<serde_json::Value> {
        crate::claude_history::find(&ctx.dir, project, cwd, session)
            .and_then(|path| crate::usage::last_turn(&path))
    }
}

/// Codex's records: its index of threads under its home, and each
/// thread's turns read through a Codex of its own.
pub struct CodexRecords;

pub static CODEX_RECORDS: CodexRecords = CodexRecords;

impl Records for CodexRecords {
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

    /// Read through a Codex started under the account's home, or with no
    /// home named, so that Codex finds its own as it would anywhere.
    fn history(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<History, String> {
        crate::codex_history::read_thread(ctx.vars, ctx.given.as_deref(), project, cwd, session)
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
        crate::going_on::judge_rollout(&rollout, take.notes, take.now, take.always)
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
        Ok(crate::antigravity_history::read(ctx.registry, &path))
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
            return if crate::antigravity_index::conversations_kept(&ctx.dir) {
                crate::going_on::missing(take.notes)
            } else {
                crate::going_on::whole()
            };
        }
        if !take.notes_on {
            return crate::going_on::whole();
        }
        crate::going_on::judge_transcript(&path, take.notes, take.now, take.always)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{CLAUDE_CODE_HARNESS, CODEX_HARNESS};
    use crate::scratch::Scratch;

    const HOME: &str = "/home/u";

    /// A directory that is absolute where the tests run.
    const ELSEWHERE: &str = if cfg!(windows) {
        r"C:\elsewhere\dir"
    } else {
        "/elsewhere/dir"
    };

    fn vars(harness: &Description, value: Option<&str>) -> HashMap<String, String> {
        value
            .map(|value| (harness.dir_var.to_string(), value.to_string()))
            .into_iter()
            .collect()
    }

    fn context<'a>(
        harness: &'a Description,
        config_dir: Option<&str>,
        vars: &'a HashMap<String, String>,
        held: &'a Held,
    ) -> RecordsCtx<'a> {
        RecordsCtx::new(
            crate::adapter::test_registry(),
            harness,
            Path::new(HOME),
            config_dir,
            vars,
            held,
        )
    }

    #[test]
    fn with_no_account_an_absolute_variable_is_the_directory_and_nothing_is_given() {
        let held = Held::new(None);
        for harness in [&CLAUDE_CODE_HARNESS, &CODEX_HARNESS] {
            let vars = vars(harness, Some(ELSEWHERE));
            let ctx = context(harness, None, &vars, &held);
            assert_eq!(ctx.dir, PathBuf::from(ELSEWHERE));
            assert_eq!(ctx.given, None);
        }
    }

    #[test]
    fn with_no_account_a_relative_variable_leaves_the_default_directory_and_nothing_given() {
        let held = Held::new(None);
        for harness in [&CLAUDE_CODE_HARNESS, &CODEX_HARNESS] {
            let vars = vars(harness, Some("rel"));
            let ctx = context(harness, None, &vars, &held);
            assert_eq!(ctx.dir, Path::new(HOME).join(harness.default_dir.as_ref()));
            assert_eq!(ctx.given, None);
        }
    }

    #[test]
    fn an_account_directory_is_expanded_in_both_the_directory_and_what_is_given() {
        let held = Held::new(None);
        for harness in [&CLAUDE_CODE_HARNESS, &CODEX_HARNESS] {
            let vars = vars(harness, Some("/elsewhere/dir"));
            let ctx = context(harness, Some("~/a"), &vars, &held);
            assert_eq!(ctx.dir, PathBuf::from("/home/u/a"));
            assert_eq!(ctx.given, Some(PathBuf::from("/home/u/a")));
        }
    }

    #[test]
    fn a_blank_account_directory_is_no_account() {
        let held = Held::new(None);
        for harness in [&CLAUDE_CODE_HARNESS, &CODEX_HARNESS] {
            let vars = vars(harness, None);
            let blank = context(harness, Some("  "), &vars, &held);
            let none = context(harness, None, &vars, &held);
            assert_eq!(blank.dir, none.dir);
            assert_eq!(
                blank.dir,
                Path::new(HOME).join(harness.default_dir.as_ref())
            );
            assert_eq!(blank.given, None);
        }
    }

    /// A `codex` that writes its environment beside itself and exits.
    #[cfg(unix)]
    const CODEX_WRITING_ITS_ENV: (&str, &str) = (
        "codex",
        "#!/bin/sh\nenv > \"$(dirname \"$0\")/env\"\nexit 1\n",
    );
    #[cfg(windows)]
    const CODEX_WRITING_ITS_ENV: (&str, &str) =
        ("codex.cmd", "@set > \"%~dp0env\"\r\n@exit /b 1\r\n");

    /// The `CODEX_HOME` a Codex started by `CodexRecords::history`, or by
    /// `CodexRecords::points` where `points` is set, runs with, seen by a
    /// `codex` on the PATH that writes its environment and exits.
    fn codex_home_seen(
        config_dir: Option<&str>,
        variable: Option<&str>,
        points: bool,
    ) -> Vec<String> {
        let dir = Scratch::new("records-codex-home");
        let (name, script) = CODEX_WRITING_ITS_ENV;
        crate::executable::write(dir.join(name), script).unwrap();
        let mut vars = vars(&CODEX_HARNESS, variable);
        let path = std::env::join_paths([&*dir, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
        vars.insert("PATH".into(), path.to_string_lossy().into_owned());
        let held = Held::new(None);
        let ctx = context(&CODEX_HARNESS, config_dir, &vars, &held);
        let project = dir.join("project");
        let session = "019a0000-0000-7000-8000-000000000001";
        if points {
            let _ = CODEX_RECORDS.points(&ctx, &project, None, session);
        } else {
            let _ = CODEX_RECORDS.history(&ctx, &project, None, session);
        }
        std::fs::read_to_string(dir.join("env"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with("CODEX_HOME="))
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn codex_history_and_points_are_read_with_the_account_s_directory_as_given() {
        for points in [false, true] {
            assert_eq!(
                codex_home_seen(Some("~/a"), None, points),
                [format!(
                    "CODEX_HOME={}",
                    Path::new(HOME).join("a").display()
                )]
            );
        }
    }

    #[test]
    fn codex_history_and_points_leave_its_own_home_to_codex_where_no_account_is_named() {
        // The resolved directory would be the default under the home, which
        // Codex would not use for a relative variable it was started with.
        for points in [false, true] {
            assert_eq!(
                codex_home_seen(None, Some("rel"), points),
                ["CODEX_HOME=rel".to_string()]
            );
            assert!(codex_home_seen(None, None, points).is_empty());
        }
    }

    /// Antigravity CLI's records are read under its folder in the home,
    /// whatever account directory the call names, since nothing moves it.
    #[test]
    fn antigravity_records_list_title_and_read_a_conversation_under_its_folder() {
        use crate::antigravity::ANTIGRAVITY_HARNESS;
        let home = Scratch::new("records-antigravity");
        let project = home.join("project");
        let cli = home.join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&cli).unwrap();
        let db = rusqlite::Connection::open(cli.join("conversation_summaries.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE conversation_summaries (conversation_id text, title text, preview text, \
             step_count integer, last_modified_time datetime, workspace_uris text);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO conversation_summaries VALUES ('c1', 'A title', 'asked', 2, \
             '2026-12-01 09:00:00+00:00', ?1)",
            [
                serde_json::json!([url::Url::from_file_path(&project).unwrap().to_string()])
                    .to_string(),
            ],
        )
        .unwrap();
        drop(db);
        let logs = cli.join("brain/c1/.system_generated/logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(
            logs.join("transcript.jsonl"),
            "{\"step_index\":0,\"type\":\"USER_INPUT\",\"created_at\":\"2026-12-01T09:00:00Z\",\"content\":\"<USER_REQUEST>hi</USER_REQUEST>\"}\n",
        )
        .unwrap();

        let held = Held::new(None);
        let vars = HashMap::new();
        let ctx = RecordsCtx::new(
            crate::adapter::test_registry(),
            &ANTIGRAVITY_HARNESS,
            &home,
            Some("~/elsewhere"),
            &vars,
            &held,
        );
        let listed = ANTIGRAVITY_RECORDS.list(&ctx, &project);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title.as_deref(), Some("A title"));
        assert_eq!(
            ANTIGRAVITY_RECORDS.title(&ctx, "c1").as_deref(),
            Some("A title")
        );
        let history = ANTIGRAVITY_RECORDS
            .history(&ctx, &project, None, "c1")
            .unwrap();
        assert!(matches!(
            &history.items[0].event,
            crate::integrated::Event::Message { text: Some(text), .. } if text == "hi"
        ));
        let missing = ANTIGRAVITY_RECORDS
            .history(&ctx, &project, None, "c2")
            .unwrap_err();
        assert_eq!(
            missing,
            format!(
                "Antigravity CLI has no record of it in ~{}.gemini",
                std::path::MAIN_SEPARATOR
            )
        );
        assert!(ANTIGRAVITY_RECORDS
            .history(&ctx, &project, None, "../c1")
            .is_err());
    }
}
