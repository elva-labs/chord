//! A harness's own records of its sessions, read through one trait.
//!
//! Each harness keeps the sessions it has had where it chooses and in a
//! format of its own: Claude Code in transcript files under its
//! configuration directory, Codex in an index and rollouts under its home,
//! read partly through Codex itself. The core asks every harness the same
//! questions through [`Records`], reached from its adapter, and never
//! chooses a reader by the harness's name. A harness whose adapter gives no
//! records has no past sessions, titles or history in Chord.
//!
//! The readers themselves live in their own modules and read defensively:
//! a record in a format they do not know is missing, never an error. The
//! implementations here only hand them what they read from.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::adapter::Harness;
use crate::integrated::History;
use crate::rewind::Held;
use crate::transcripts::Transcript;

/// What a harness's records are read with, for one call: built once by the
/// core from the account the call names, so the callers pass nothing that
/// belongs to one harness.
pub struct RecordsCtx<'a> {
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
        harness: &Harness,
        home: &'a Path,
        config_dir: Option<&str>,
        vars: &'a HashMap<String, String>,
        held: &'a Held,
    ) -> Self {
        Self {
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
}
