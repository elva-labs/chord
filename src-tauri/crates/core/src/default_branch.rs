//! The default branch of the remote a run follows, as the run may trust
//! it: which commit on it the core itself knows the remote to have had.
//!
//! Everything in the repository is open to the run's sessions: its
//! remote-tracking branches, what `origin/HEAD` names, the remotes'
//! addresses and the settings git reaches them with. So the remote, its
//! address, the branch's name and the commit it was at are recorded when
//! the run begins, as [`Followed`], with a digest of those settings. The
//! remote-tracking branch is after that only a claim. Where it moved, it is
//! taken once the remote at the recorded address, asked with
//! `git ls-remote`, holds that commit on the recorded branch, and its
//! record of updates here shows no push. The commit last taken so is kept
//! with the run, and is the one that counts until another is taken, so the
//! remote is asked only when the branch moved, and once about each commit
//! it moved to; see [`answered`]. Where it is not taken,
//! [`Landed::unsure`] says why, and what is on it counts as the run's.
//!
//! A member may work in another repository, one whose history has nothing
//! of the run's. That repository has a default branch of its own, known the
//! same way and kept with its members as [`Apart`]: recorded as the first
//! of them joins, at the commit git's log says the branch was at when the
//! run began, so what moved it since is asked about as for the lead's. A
//! member recorded without one has it recorded later, and then counts by it
//! only once that commit is known to have been there before the run began,
//! by that log, or the remote has it and no push from here put it there;
//! see [`recorded_from`] and [`confirmed`].
//!
//! Which commits come before which is read from the commits' own objects,
//! which nothing in the repository can change; see [`git::from_start`]. Git
//! itself also goes by two files, `info/grafts` and `shallow`, and so does
//! what a reviewer reads with it. While the first is there, or the second
//! is not as it was when its folder joined the run, nothing counts as
//! merged; see [`altered`].

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{mpsc, Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use git2::{Oid, Repository};
use serde::{Deserialize, Serialize};

use crate::git;
use crate::run::{Member, Run};

/// How long the remote may take to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// How long a reading waits for the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Patience {
    /// Until it comes or the remote is given up on.
    Answer,
    /// A moment, for a hook that holds an agent up. The asking goes on, and
    /// the next reading has its answer.
    Hook,
}

impl Patience {
    fn most(self) -> Duration {
        match self {
            // Longer than the asking takes, so it ends with an answer.
            Patience::Answer => ANSWER_WITHIN + Duration::from_secs(5),
            Patience::Hook => Duration::from_secs(2),
        }
    }
}

/// The name in a test repository's configuration of the folder that
/// answers for its remote's address.
#[cfg(test)]
pub(crate) const STANDS_IN: &str = "chordtest.remote";

/// The default branch a run follows, as it was when the run began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Followed {
    /// The remote's name here.
    pub remote: String,
    /// The address the remote is asked at.
    pub url: String,
    /// The branch, by its name on the remote.
    pub branch: String,
    /// A digest of the settings git reaches the address with, which may
    /// hold secrets and are not kept themselves.
    pub settings: String,
    /// The commit the branch was at here.
    pub tip: String,
    /// A digest of where the repository's history is cut off; see
    /// [`cut_off`].
    pub shallow: String,
}

/// What a run knows of the default branch of a repository other than the
/// lead's that its members work in, kept with each of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Apart {
    /// The repository, by the git directory its worktrees share.
    pub repository: String,
    /// The branch, none where the repository followed none.
    pub followed: Option<Followed>,
    /// When the branch was at the commit recorded: as the run began, or as
    /// it was recorded for a branch fetched first since.
    pub since: i64,
    /// Whether that commit is known to be the remote's, by git's log from
    /// before the run began or by the remote's own word.
    pub sure: bool,
    /// The newest commit known to be on the branch at the remote, once one
    /// after the recorded is.
    pub landed: Option<String>,
    /// A commit known to have been pushed to it from a repository of the
    /// run.
    pub pushed: Option<String>,
}

impl Apart {
    /// The newest commit known to be on the branch.
    pub fn tip(&self) -> Option<&String> {
        self.landed
            .as_ref()
            .or(self.followed.as_ref().map(|followed| &followed.tip))
    }
}

/// What is known of a run's default branch now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Landed {
    /// The newest commit known to be on the branch at the remote; none
    /// where the run follows no branch.
    pub tip: Option<String>,
    /// A commit pushed to the branch from a repository of the run since it
    /// began.
    pub pushed: Option<String>,
    /// Why the branch as it is here now is not taken, where it says more
    /// than `tip` does.
    pub unsure: Option<String>,
}

/// The default branch the folder follows now, for a run that begins there.
pub(crate) fn recorded(dir: &Path) -> Option<Followed> {
    let repo = git::open(dir).ok()?;
    let (remote, url, reference, tip) = git::followed_ref(&repo)?;
    let branch = reference
        .name()
        .ok()?
        .strip_prefix(&format!("refs/remotes/{remote}/"))?
        .to_string();
    let settings = settings(dir, &url).ok()?;
    Some(Followed {
        remote,
        url,
        branch,
        settings,
        tip: tip.to_string(),
        shallow: cut_off(&repo),
    })
}

/// The default branch the folder, in a repository other than the lead's,
/// followed when the run began at `began`, as far as git's log of the
/// branch tells: at the commit it was at then. A branch whose log begins
/// since is taken at the commit the log begins from, one first fetched
/// since at the one it is at now, and neither is sure.
pub(crate) fn recorded_from(dir: &Path, began: i64) -> Option<Apart> {
    let repo = git::open(dir).ok()?;
    let mut followed = recorded(dir)?;
    let here = format!("refs/remotes/{}/{}", followed.remote, followed.branch);
    let now = Oid::from_str(&followed.tip).ok()?;
    let (mut at, mut since, mut sure) = (now, began, false);
    for entry in repo.reflog(&here).iter().flat_map(|log| log.iter()) {
        if entry.id_new() != at {
            at = now;
            break;
        }
        if entry.committer().when().seconds() < began {
            sure = true;
            break;
        }
        if entry.id_old().is_zero() {
            (at, since) = (now, crate::notes::now());
            break;
        }
        at = entry.id_old();
    }
    followed.tip = at.to_string();
    Some(Apart {
        repository: git::common_dir(dir)?.to_string_lossy().into_owned(),
        followed: Some(followed),
        since,
        sure,
        landed: None,
        pushed: None,
    })
}

/// Whether the remote has the commit recorded of the branch `run` follows,
/// and no push from a repository of the run put it there; or else why that
/// cannot be told and what clears the gate, for a record that is not sure.
pub(crate) fn confirmed(
    run: &Run,
    members: &[Member],
    others: &[&Path],
    patience: Patience,
) -> Result<(), String> {
    let Some(followed) = &run.followed else {
        return Err(cleared(None));
    };
    let told = || -> Result<(), Untaken> {
        let repo = git::open(&run.folder).map_err(|_| Untaken::Unrecorded)?;
        let tip = Oid::from_str(&followed.tip).map_err(|_| Untaken::Unrecorded)?;
        let holds = |commit: Oid| git::from_start(&repo, tip, commit);
        if let Some(commit) = pushed_from(&repo, followed, members, others, &holds) {
            return Err(Untaken::Pushed(commit));
        }
        let here = format!("refs/remotes/{}/{}", followed.remote, followed.branch);
        let now = repo
            .find_reference(&here)
            .ok()
            .and_then(|reference| reference.target())
            .unwrap_or(tip);
        at_remote(&repo, tip, asked(run, followed, now, members, patience)?)
    };
    told().map_err(|untaken| {
        let (why, clears) = untaken.said(followed, &run.folder);
        format!("{why} {}", cleared(clears.as_deref()))
    })
}

/// What a run knows of the default branch of a repository, read in
/// `run.folder`, a folder in it. `members` are the sessions in that
/// repository, each with the commit the change in its folder began at, and
/// `others` the folders the run has elsewhere, which may have pushed to it.
pub(crate) fn read(run: &Run, members: &[Member], others: &[&Path], patience: Patience) -> Landed {
    let bases = members.iter().map(|member| &member.base);
    let starts: Vec<Oid> = [&run.base]
        .into_iter()
        .chain(bases)
        .flatten()
        .filter_map(|start| Oid::from_str(start).ok())
        .collect();
    let recorded = run.followed.as_ref().map(|followed| &followed.tip);
    let known = run.landed.as_ref().or(recorded);
    let mut landed = Landed {
        tip: known.cloned(),
        pushed: run.pushed.clone(),
        unsure: None,
    };
    let Ok(repo) = git::open(&run.folder) else {
        return landed;
    };
    let says_more = |tip: Oid| {
        starts
            .iter()
            .any(|start| tip != *start && git::from_start(&repo, tip, *start))
    };
    let Some(followed) = &run.followed else {
        if git::followed_ref(&repo).is_some_and(|(.., tip)| says_more(tip)) {
            landed.unsure = Some(held(
                "the remote's default branch",
                "Chord has no record of that branch from when the run began.",
                None,
            ));
        }
        return landed;
    };
    let name = format!("{}/{}", followed.remote, followed.branch);
    if let Some((why, clears)) = altered(&repo, run, followed, members) {
        return Landed {
            tip: None,
            unsure: Some(format!(
                "Chord counts nothing as merged into {name}, so all of the run's work stays in the change. {why} {}",
                cleared(Some(&clears))
            )),
            ..landed
        };
    }
    let here = format!("refs/remotes/{}/{}", followed.remote, followed.branch);
    // One that only names another branch has no target of its own, and its
    // record says nothing of where that one moved.
    let Some(tip) = repo
        .find_reference(&here)
        .ok()
        .and_then(|reference| reference.target())
    else {
        return landed;
    };
    let known = known.and_then(|known| Oid::from_str(known).ok());
    if known.is_some_and(|known| git::from_start(&repo, known, tip)) || !says_more(tip) {
        return landed;
    }
    match taken(&repo, run, &here, tip, members, others, patience) {
        Ok(()) => landed.tip = Some(tip.to_string()),
        Err(untaken) => {
            let (why, clears) = untaken.said(followed, &run.folder);
            landed.unsure = Some(held(&name, &why, clears.as_deref()));
            if let Untaken::Pushed(commit) = untaken {
                landed.pushed = Some(commit.to_string());
            }
        }
    }
    landed
}

/// That what is new on the branch `name` is held, `why`, and what clears
/// the gate.
fn held(name: &str, why: &str, clears: Option<&str>) -> String {
    format!(
        "Chord does not count what is new on {name} as merged, so the run's work there stays in the change. {why} {}",
        cleared(clears)
    )
}

/// What clears a gate that holds for that: `first`, where something does,
/// or its agent's approval.
pub(crate) fn cleared(first: Option<&str>) -> String {
    match first {
        Some(first) => {
            format!("To clear the gate, {first}, or have its agent approve the change.")
        }
        None => "To clear the gate, have its agent approve the change.".into(),
    }
}

/// Why the branch as it is here is not taken for the remote's.
enum Untaken {
    /// The commit was pushed to it from a repository of the run.
    Pushed(Oid),
    /// Git's record of how it moved has a gap.
    Unrecorded,
    /// Git's settings for reaching the remote are not those of the start.
    Settings,
    /// The remote did not answer.
    Silent(Silent),
    /// The remote has not answered yet.
    Asking,
    /// The remote's branch does not hold the commit.
    Elsewhere,
    /// The remote's branch is at a commit not fetched.
    Behind,
}

/// Why a remote gave no commit for its branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Silent {
    /// It did not answer in time.
    Late,
    /// It could not be reached, or git could not ask it.
    Refused,
    /// It has no such branch.
    NoBranch,
}

impl Untaken {
    /// The reason in a sentence, and what clears the gate besides its
    /// agent's approval, to follow "To clear the gate,".
    fn said(&self, followed: &Followed, folder: &Path) -> (String, Option<String>) {
        let Followed { remote, branch, .. } = followed;
        let fetch = format!("run `git fetch {remote}` in {}", folder.display());
        let once = format!("{fetch} once {remote} can be reached");
        match self {
            Untaken::Pushed(commit) => {
                let commit = commit.to_string();
                (
                    format!(
                        "Commit {} was pushed there from a repository of the run.",
                        commit.get(..7).unwrap_or(&commit)
                    ),
                    None,
                )
            }
            Untaken::Unrecorded => (
                "Git's log of how that branch moved since the run began is missing or incomplete."
                    .into(),
                None,
            ),
            Untaken::Settings => (
                format!("Git's settings for reaching {remote} changed since the run began."),
                Some("put them back as they were".into()),
            ),
            Untaken::Silent(Silent::Late) => (
                format!(
                    "The remote {remote} did not answer within {} seconds when Chord asked where its {branch} is.",
                    ANSWER_WITHIN.as_secs()
                ),
                Some(once),
            ),
            Untaken::Silent(Silent::Refused) => (
                format!("Chord could not reach the remote {remote} to ask where its {branch} is."),
                Some(once),
            ),
            Untaken::Silent(Silent::NoBranch) => (
                format!("The remote {remote} no longer has a branch {branch}."),
                None,
            ),
            Untaken::Asking => (
                format!("Chord is asking the remote {remote} where its {branch} is."),
                Some("call the gates tool, which waits for the answer".into()),
            ),
            Untaken::Elsewhere => (
                format!("{remote}/{branch} here is not what the remote {remote} has."),
                Some(fetch),
            ),
            Untaken::Behind => (
                format!("The remote {remote} has newer commits there that are not fetched."),
                Some(fetch),
            ),
        }
    }
}

/// Why, in a sentence, a file in a repository of the run may have git show
/// another history than its commits have, and what clears the gate:
/// `info/grafts` gives commits other parents, and so can a line of
/// `shallow`, which also takes parents away. None where the first is not
/// there and the second is as it was when the folder joined the run. What
/// Chord counts as merged does not rest on this: either file may come and
/// go right after it was looked for, and [`git::from_start`] reads neither.
fn altered(
    repo: &Repository,
    run: &Run,
    followed: &Followed,
    members: &[Member],
) -> Option<(String, String)> {
    let own = [(run.folder.as_path(), Some(followed.shallow.as_str()))];
    let others = members
        .iter()
        .map(|member| (member.folder.as_path(), member.shallow.as_deref()));
    own.into_iter().chain(others).find_map(|(folder, began)| {
        let other = (folder != run.folder).then(|| git::open(folder).ok());
        let repo = match &other {
            None => repo,
            Some(other) => other.as_ref()?,
        };
        let grafts = repo.commondir().join("info").join("grafts");
        if grafts.symlink_metadata().is_ok() {
            let grafts = grafts.display();
            return Some((
                format!("The file {grafts} can make git count any commit as merged."),
                "remove that file".into(),
            ));
        }
        (began? != cut_off(repo)).then(|| {
            (
                format!(
                    "The file {} says where git's history is cut off, and it changed since the run began.",
                    repo.commondir().join("shallow").display()
                ),
                "put it back as it was".into(),
            )
        })
    })
}

/// A digest of where the history of the repository is cut off: what the
/// `shallow` file says that git keeps for all of its worktrees, and the one
/// libgit2 reads for a worktree of its own, which git never writes.
pub(crate) fn cut_off(repo: &Repository) -> String {
    let mut whole = Vec::new();
    for dir in [repo.commondir(), repo.path()] {
        let file = std::fs::read(dir.join("shallow")).unwrap_or_default();
        whole.extend_from_slice(&(file.len() as u64).to_be_bytes());
        whole.extend(file);
    }
    Oid::hash_object(git2::ObjectType::Blob, &whole)
        .map(|digest| digest.to_string())
        .unwrap_or_default()
}

/// Whether `tip`, which the branch `here` is at, is the remote's own and
/// got there by no push from the run's repositories.
fn taken(
    repo: &Repository,
    run: &Run,
    here: &str,
    tip: Oid,
    members: &[Member],
    others: &[&Path],
    patience: Patience,
) -> Result<(), Untaken> {
    let followed = run.followed.as_ref().ok_or(Untaken::Unrecorded)?;
    let Ok(began) = Oid::from_str(&followed.tip) else {
        return Err(Untaken::Unrecorded);
    };
    let holds =
        |commit: Oid| git::from_start(repo, tip, commit) && !git::from_start(repo, began, commit);
    let before = run
        .pushed
        .as_deref()
        .and_then(|commit| Oid::from_str(commit).ok());
    let commit = before
        .filter(|commit| holds(*commit))
        .or_else(|| pushed_from(repo, followed, members, others, &holds));
    if let Some(commit) = commit {
        return Err(Untaken::Pushed(commit));
    }
    if !recorded_since(repo, here, tip, began, run.at) {
        return Err(Untaken::Unrecorded);
    }
    at_remote(repo, tip, asked(run, followed, tip, members, patience)?)
}

/// Whether the remote's branch, at `there`, holds `tip`.
fn at_remote(repo: &Repository, tip: Oid, there: Oid) -> Result<(), Untaken> {
    if there == tip || git::from_start(repo, there, tip) {
        return Ok(());
    }
    Err(if repo.find_commit(there).is_ok() {
        Untaken::Elsewhere
    } else {
        Untaken::Behind
    })
}

/// A commit for which `holds` pushed to the branch followed from the
/// repository or from that of another folder of the run.
fn pushed_from(
    repo: &Repository,
    followed: &Followed,
    members: &[Member],
    others: &[&Path],
    holds: &dyn Fn(Oid) -> bool,
) -> Option<Oid> {
    pushed_in(repo, followed, holds).or_else(|| {
        members
            .iter()
            .map(|member| member.folder.as_path())
            .chain(others.iter().copied())
            .filter_map(|folder| git::open(folder).ok())
            .filter(|other| other.commondir() != repo.commondir())
            .find_map(|other| pushed_in(&other, followed, holds))
    })
}

/// A commit for which `holds` that the repository's records say was
/// pushed to the branch followed, at any of its remotes, since another may
/// be at the same address. Its worktrees share those records, so a push
/// from any of them counts.
fn pushed_in(repo: &Repository, followed: &Followed, holds: &dyn Fn(Oid) -> bool) -> Option<Oid> {
    let branch = &followed.branch;
    let remotes = repo.remotes().ok()?;
    let named = remotes.iter().flatten().flatten();
    let found = named.chain([followed.remote.as_str()]).find_map(|remote| {
        let log = repo
            .reflog(&format!("refs/remotes/{remote}/{branch}"))
            .ok()?;
        let pushed = log
            .iter()
            .filter(|entry| {
                entry
                    .message()
                    .ok()
                    .flatten()
                    .is_some_and(|by| by.starts_with("update by push"))
            })
            .map(|entry| entry.id_new())
            .find(|commit| holds(*commit));
        pushed
    });
    found
}

/// Whether git's record of the branch `here` goes back without a gap from
/// `tip` to `began`, the commit it was at when the run began at `at`, and
/// was not started over since.
fn recorded_since(repo: &Repository, here: &str, tip: Oid, began: Oid, at: i64) -> bool {
    let Ok(log) = repo.reflog(here) else {
        return false;
    };
    let started_over = log
        .iter()
        .any(|entry| entry.id_old().is_zero() && entry.committer().when().seconds() > at);
    if started_over {
        return false;
    }
    let mut next = tip;
    for entry in log.iter() {
        if entry.id_new() != next {
            return false;
        }
        next = entry.id_old();
        if entry.id_new() == began || next == began {
            return true;
        }
    }
    false
}

/// What the remote said of its branch: the commit it is at, or why it said
/// none.
type Answer = Result<Oid, Silent>;

/// A question put to a remote, answered once it has.
#[derive(Default)]
struct Asking {
    answer: Mutex<Option<Answer>>,
    came: Condvar,
}

/// What a question is about: the run's folder, the remote's address and the
/// branch.
type About = (PathBuf, String, String);

/// When a question is asked: the commit the branch is at here, and when a
/// folder of the run last fetched.
type Moment = (Oid, Option<SystemTime>);

/// The questions put to remotes, the last of each.
#[derive(Default)]
struct Questions(Mutex<HashMap<About, (Moment, Arc<Asking>)>>);

impl Questions {
    /// The answer to a question, put by `ask` apart from here where it was
    /// not put at this moment before. None where it takes longer than
    /// `most`, and the next call waits for the same answer.
    fn answered(
        &self,
        about: About,
        moment: Moment,
        most: Duration,
        ask: impl FnOnce() -> Answer + Send + 'static,
    ) -> Option<Answer> {
        let asking = {
            let mut put = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            match put.get(&about) {
                Some((at, asking)) if *at == moment => asking.clone(),
                _ => {
                    let asking = Arc::new(Asking::default());
                    put.insert(about, (moment, asking.clone()));
                    let told = asking.clone();
                    std::thread::spawn(move || {
                        let answer = ask();
                        *told.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
                        told.came.notify_all();
                    });
                    asking
                }
            }
        };
        let answer = asking.answer.lock().unwrap_or_else(PoisonError::into_inner);
        let (answer, _) = asking
            .came
            .wait_timeout_while(answer, most, |answer| answer.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        *answer
    }
}

/// The commit the recorded branch is at on the remote, asked about for
/// `tip`. The remote is asked once about each commit, whatever it answers,
/// since each asking may have the user unlock a key, and again only after a
/// fetch in a folder of the run, which reaches the remote itself.
fn asked(
    run: &Run,
    followed: &Followed,
    tip: Oid,
    members: &[Member],
    patience: Patience,
) -> Result<Oid, Untaken> {
    static QUESTIONS: std::sync::LazyLock<Questions> = std::sync::LazyLock::new(Questions::default);
    if settings(&run.folder, &followed.url).as_ref() != Ok(&followed.settings) {
        return Err(Untaken::Settings);
    }
    let about = (
        run.folder.clone(),
        followed.url.clone(),
        followed.branch.clone(),
    );
    let fetched = members
        .iter()
        .map(|member| &member.folder)
        .chain([&run.folder])
        .filter_map(|folder| {
            let file = git::open(folder).ok()?.path().join("FETCH_HEAD");
            file.metadata().ok()?.modified().ok()
        })
        .max();
    let (dir, to) = (run.folder.clone(), followed.clone());
    QUESTIONS
        .answered(about, (tip, fetched), patience.most(), move || {
            ask(&dir, &to)
        })
        .ok_or(Untaken::Asking)?
        .map_err(Untaken::Silent)
}

/// Asks the remote for the branch's commit, with no prompt of any kind.
fn ask(dir: &Path, followed: &Followed) -> Answer {
    let mut command = git::command(dir);
    #[cfg(test)]
    {
        let there = git::run(dir, &["config", "--get", STANDS_IN]).map_err(|_| Silent::Refused)?;
        command.args(["-c", &format!("url.{there}.insteadOf={}", followed.url)]);
    }
    let name = format!("refs/heads/{}", followed.branch);
    command
        .args(["ls-remote", "--", &followed.url, &name])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GCM_INTERACTIVE", "never");
    within(&mut command, ANSWER_WITHIN, |line| {
        let (commit, found) = line.split_once('\t')?;
        (found == name).then(|| Oid::from_str(commit).ok())?
    })?
    .ok_or(Silent::NoBranch)
}

/// The first line a command printed that `wanted` takes, once it ended
/// well; none where it printed no such line. One that takes longer than
/// `most` is ended, with what it started. The command's own end is what
/// counts: a program it left running may hold its output open for longer.
fn within<T>(
    command: &mut std::process::Command,
    most: Duration,
    wanted: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, Silent> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let until = Instant::now() + most;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Silent::Refused)?;
    let (tell, told) = mpsc::channel();
    let out = child.stdout.take();
    std::thread::spawn(move || {
        for line in out.into_iter().flat_map(|out| BufReader::new(out).lines()) {
            if line.is_ok_and(|line| tell.send(line).is_err()) {
                break;
            }
        }
    });
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                crate::integrated::kill_tree(&mut child);
                let _ = child.wait();
                return Err(Silent::Late);
            }
        }
    };
    if !ended.success() {
        return Err(Silent::Refused);
    }
    // What it printed is in the pipe by now, and read in a moment.
    let left = until
        .saturating_duration_since(Instant::now())
        .max(Duration::from_secs(1));
    let until = Instant::now() + left;
    while let Ok(line) = told.recv_timeout(until.saturating_duration_since(Instant::now())) {
        if let Some(found) = wanted(&line) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// A digest of every setting, wherever it is kept, that says where or how
/// git reaches `url`: another address in its place, the program that
/// connects, a proxy, or a remote named as the address is.
fn settings(dir: &Path, url: &str) -> Result<String, String> {
    const REACHING: [&str; 9] = [
        "url.",
        "http.",
        "https.",
        "credential.",
        "ssh.",
        "protocol.",
        "core.sshcommand",
        "core.gitproxy",
        "core.askpass",
    ];
    let all = git::run(dir, &["config", "--null", "--list", "--includes"])
        .map_err(|e| format!("git's settings cannot be read: {e}"))?;
    let named = format!("remote.{url}.");
    let reaching: Vec<&str> = all
        .split('\0')
        .filter(|entry| {
            let key = entry.split('\n').next().unwrap_or("");
            let lower = key.to_ascii_lowercase();
            key.starts_with(&named) || REACHING.iter().any(|start| lower.starts_with(start))
        })
        .collect();
    Oid::hash_object(git2::ObjectType::Blob, reaching.join("\0").as_bytes())
        .map(|digest| digest.to_string())
        .map_err(|e| e.message().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(300);

    #[cfg(unix)]
    fn shell(line: &str) -> std::process::Command {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", line]);
        command
    }

    #[cfg(unix)]
    #[test]
    fn a_remote_that_does_not_answer_in_time_is_given_up_on() {
        let said = within(
            &mut shell("sleep 600 & wait"),
            Duration::from_secs(1),
            |_| Some(()),
        );
        assert_eq!(said, Err(Silent::Late));
    }

    #[cfg(unix)]
    #[test]
    fn what_git_leaves_running_does_not_hold_its_answer_up() {
        // The shell leads its group, so its own id ends what it left.
        let group = within(&mut shell("echo $$; sleep 600 &"), LONG, |line| {
            line.parse::<i32>().ok()
        });
        let group = group.unwrap().unwrap();
        assert_eq!(unsafe { libc::killpg(group, libc::SIGKILL) }, 0);

        let file = crate::scratch::Scratch::new("left-running");
        let file = file.join("group");
        let failing = format!("echo $$ > '{}'; sleep 600 & exit 3", file.display());
        let said = within(&mut shell(&failing), LONG, |_| Some(()));
        assert_eq!(said, Err(Silent::Refused));
        let group = std::fs::read_to_string(&file).unwrap();
        let group = group.trim().parse::<i32>().unwrap();
        assert_eq!(unsafe { libc::killpg(group, libc::SIGKILL) }, 0);
    }

    #[test]
    fn a_question_is_put_once_a_moment_and_a_hook_does_not_wait_it_out() {
        let questions = Questions::default();
        let about = || (PathBuf::from("/p"), "url".to_string(), "main".to_string());
        let one = Oid::from_str(&"1".repeat(40)).unwrap();
        let two = Oid::from_str(&"2".repeat(40)).unwrap();
        let (answer, waits) = mpsc::channel::<Answer>();
        let never = || -> Answer { panic!("asked again") };
        let hook = questions.answered(about(), (one, None), Duration::ZERO, move || {
            waits.recv().unwrap()
        });
        assert_eq!(hook, None, "it goes on without the hook");
        answer.send(Err(Silent::Refused)).unwrap();
        for _ in 0..2 {
            let said = questions.answered(about(), (one, None), LONG, never);
            assert_eq!(said, Some(Err(Silent::Refused)), "kept, though none came");
        }
        let fetched = Some(SystemTime::UNIX_EPOCH);
        let said = questions.answered(about(), (one, fetched), LONG, move || Ok(one));
        assert_eq!(said, Some(Ok(one)), "a fetch has it put again");
        let said = questions.answered(about(), (two, fetched), LONG, move || Ok(two));
        assert_eq!(said, Some(Ok(two)), "another commit is another question");
    }
}
