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
//! Each harness's implementation lives in its own modules, and its readers
//! read defensively: a record in a format they do not know is missing,
//! never an error.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::adapter::Description;
use crate::going_on::GoingOn;
use crate::integrated::{Back, History, Points};
use crate::rewind::Held;
use crate::transcripts::Transcript;

/// Why a message cannot be gone back to: it is not in the conversation.
pub(crate) const UNSAID: &str = "That message is not in the conversation as the agent keeps it.";

/// Why a conversation of a harness that goes back no way cannot go back.
pub(crate) fn cannot_go_back(agent: &str) -> String {
    format!("{agent} cannot go back")
}

/// Why a conversation of a harness that forks only at its end cannot fork
/// from before a message, by the harness's product.
pub(crate) fn cannot_fork_at(product: &str) -> String {
    format!("{product} forks a conversation only from its end")
}

/// Why a conversation the harness keeps nothing of yet cannot fork.
pub(crate) const EMPTY: &str = "There is nothing in the conversation to fork yet.";

/// Why a conversation cannot fork from before its first message: that
/// would be a new conversation.
pub(crate) const FIRST: &str = "There is nothing before the first message to fork from.";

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
    /// A history read is to have its images apart: a harness that can
    /// leaves their data out as it reads, and the core takes out what is
    /// left.
    pub images_apart: bool,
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
            images_apart: false,
        }
    }
}

/// A plain list makes no claim about completeness. ACP can confirm
/// that it reached the last page, even when there were no sessions.
#[derive(serde::Serialize)]
#[serde(untagged)]
pub enum Listing {
    Listed(Vec<Transcript>),
    Complete { complete: Vec<Transcript> },
    Unread { unread: Vec<Transcript> },
}

impl Listing {
    pub fn rows(self) -> Vec<Transcript> {
        match self {
            Self::Listed(rows)
            | Self::Complete { complete: rows }
            | Self::Unread { unread: rows } => rows,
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

    /// The sessions pane uses this reading to decide what it can forget.
    fn listings(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Listing> {
        self.list_many(ctx, projects)
            .into_iter()
            .map(Listing::Listed)
            .collect()
    }

    /// What the harness calls a session now, where it keeps a name for it.
    fn title(&self, ctx: &RecordsCtx, session: &str) -> Option<String>;

    /// The source named by Chord's briefing at the start of the first input.
    fn briefing_source(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
    ) -> Option<String> {
        None
    }

    /// The file whose changes invalidate an offer read from history.
    /// Without one the phone needs a replay from the session itself.
    fn command_file(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
    ) -> Option<PathBuf> {
        None
    }

    /// Whether a conversation's own record says when it had its turns, and
    /// that nothing is stored of it. Where not, only the list of a project
    /// says anything of it.
    fn answers_alone(&self) -> bool {
        true
    }

    /// When a conversation had its last turn and its first, in seconds since
    /// the epoch, read from its own record alone. None where nothing is
    /// stored of it or it has no record of its own to read.
    fn turns(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<crate::one_row::Turns> {
        let path = self.command_file(ctx, project, cwd, session)?;
        crate::one_row::Turns::read(&path, None)
    }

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

    /// The images that refs of the conversation's history read with its
    /// images apart name, in their order, each with its data; None for one
    /// its records no longer hold. By default its history is read once,
    /// whole, for all of them.
    fn images(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        refs: &[String],
    ) -> Result<Vec<Option<crate::integrated::Image>>, String> {
        let history = self.history(ctx, project, cwd, session)?;
        Ok(refs
            .iter()
            .map(|at| {
                history
                    .image(at)
                    .filter(|image| !image.data.is_empty())
                    .cloned()
            })
            .collect())
    }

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

    /// With notes off the harness checks for absence without preparing a
    /// briefing. A failed lookup leaves the conversation's status unknown.
    fn missing(&self, ctx: &RecordsCtx, project: &Path, cwd: Option<&Path>, session: &str) -> bool {
        let take = TakeUp {
            notes_on: false,
            notes: &|_| None,
            now: crate::notes::now() as u64 * 1000,
            always: false,
        };
        self.going_on(ctx, project, cwd, session, &take).missing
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

    /// Where a fork of a conversation goes on from, in the harness's own
    /// terms: from before `message`, a message of the user's, where one is
    /// given, else from the end of the conversation as the harness keeps it
    /// now. None for an end the harness finds itself. Fails, with nothing
    /// changed, where it cannot fork there, and by default for a message.
    fn fork_at(
        &self,
        ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
        message: Option<&str>,
    ) -> Result<Option<String>, String> {
        match message {
            None => Ok(None),
            Some(_) => Err(cannot_fork_at(&ctx.harness.product)),
        }
    }

    /// Where a fork from the end of a conversation goes on from, in the
    /// harness's own terms, kept so the same fork can be made again once
    /// the conversation has gone on. None by default, where a fork made
    /// again goes on from the end as it is then.
    fn fork_end(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
    ) -> Option<String> {
        None
    }

    /// Whether a conversation still holds `entry`, a point
    /// [`Records::fork_at`] or [`Records::fork_end`] answered, so a fork
    /// can be made again from it. True by default.
    fn holds(
        &self,
        _ctx: &RecordsCtx,
        _project: &Path,
        _cwd: Option<&Path>,
        _session: &str,
        _entry: &str,
    ) -> bool {
        true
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::antigravity_records::ANTIGRAVITY_RECORDS;
    use crate::claude_harness::CLAUDE_CODE_HARNESS;
    use crate::codex_harness::CODEX_HARNESS;
    use crate::codex_records::CODEX_RECORDS;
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

    /// Antigravity CLI's records are read under its folder in the home the
    /// account runs under: the account's directory on macOS, where it is a
    /// home of its own, and the user's home elsewhere, where nothing moves
    /// it.
    #[test]
    fn antigravity_records_list_title_and_read_a_conversation_under_its_folder() {
        use crate::antigravity::ANTIGRAVITY_HARNESS;
        let home = Scratch::new("records-antigravity");
        let project = home.join("project");
        let runs_under = if cfg!(target_os = "macos") {
            home.join("elsewhere")
        } else {
            home.to_path_buf()
        };
        let cli = runs_under.join(".gemini/antigravity-cli");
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
        let shown = if cfg!(target_os = "macos") {
            format!("~{0}elsewhere{0}.gemini", std::path::MAIN_SEPARATOR)
        } else {
            format!("~{}.gemini", std::path::MAIN_SEPARATOR)
        };
        assert_eq!(
            missing,
            format!("Antigravity CLI has no record of it in {shown}")
        );
        assert!(ANTIGRAVITY_RECORDS
            .history(&ctx, &project, None, "../c1")
            .is_err());
    }
}
