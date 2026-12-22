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
//! of the run's. That repository has a default branch of its own, kept with
//! its members as [`Apart`]. The run's sessions were at work before the
//! first of them joins there, so what the repository says then is a claim
//! like any other, its dates and its log of the branch among it. The remote
//! and its address are recorded as that member joins, and the branch counts
//! once the remote at that address has the commit it is at here and no push
//! from a repository of the run since it began is known to have put it
//! there; see [`recorded_apart`] and [`confirmed`]. Where no branch can be
//! recorded then, none is later, since one that appears may be the sessions'
//! own making. The log is read only for what speaks against the branch: a
//! push, or a gap.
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
use crate::manifest::escaped;
use crate::run::{Member, Run};

/// How long the remote may take to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// How long fetching what the remote's branch has and the repository has
/// not may take after that. No reading waits that long: the fetch goes on,
/// and a later one has the answer.
const FETCHED_WITHIN: Duration = Duration::from_secs(120);

/// How long nothing is fetched again after a fetch that took longer than
/// that. What it got is lost, so the next would begin from nothing.
const RESTS: Duration = Duration::from_secs(600);

/// How long git may take to end once asked to, before it is killed.
#[cfg(unix)]
const ENDS_WITHIN: Duration = Duration::from_secs(2);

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
            // Longer than the asking takes, so it ends with an answer where
            // nothing large is to be fetched for it.
            Patience::Answer => ANSWER_WITHIN + Duration::from_secs(5),
            Patience::Hook => Duration::from_secs(2),
        }
    }
}

/// The name in a test repository's configuration of the folder that
/// answers for its remote's address. One between its two words, as
/// `chordtest.<address>.remote`, is of that address alone.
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
    /// The repository, by the git directory its worktrees share. Empty
    /// where the folder was in none as its member joined, or in the lead's
    /// with no commit shared with the run: no branch was followed there,
    /// and none is in a repository put in its place.
    pub repository: String,
    /// The branch, none where the repository followed none then. That
    /// stands for the rest of the run, whatever the repository follows
    /// later.
    pub followed: Option<Followed>,
    /// When the branch was recorded.
    pub since: i64,
    /// Whether the remote said that it has the commit recorded, and no push
    /// from a repository of the run is known to have put it there. Nothing
    /// is counted from that commit until then.
    pub sure: bool,
    /// Whether the repository had no remote at all as the first member
    /// joined there, so its change counts from the commit it was at then. A
    /// remote added later changes nothing.
    #[serde(default)]
    pub no_remote: bool,
    /// The newest commit known to be on the branch at the remote, once one
    /// after the recorded is.
    pub landed: Option<String>,
    /// A commit known to have been pushed to it from a repository of the
    /// run.
    pub pushed: Option<String>,
}

impl Apart {
    /// The newest commit known to be on the branch, none while the remote
    /// has not confirmed one.
    pub fn tip(&self) -> Option<&String> {
        self.landed
            .as_ref()
            .or(self.followed.as_ref().map(|followed| &followed.tip))
            .filter(|_| self.sure)
    }

    /// The branch and the address it is asked about at, for the user to
    /// read, once the remote confirmed it. Any session can write both, so
    /// what would not show as itself, such as a line break, is escaped.
    pub fn named(&self) -> Option<String> {
        let followed = self.followed.as_ref().filter(|_| self.sure)?;
        Some(escaped(&format!(
            "{} of {}",
            followed.branch,
            without_secrets(&followed.url)
        )))
    }
}

/// A remote's address without what may be a secret in it: the user and
/// password before the host, and a query.
fn without_secrets(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = host.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}{path}")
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
/// follows now, with the remote still to confirm it; see [`confirmed`]. A
/// commit the repository's log says was pushed to the branch since the run
/// began, at `began`, is kept from here on, since the log may be gone later.
/// Asks no remote.
pub(crate) fn recorded_apart(dir: &Path, began: i64) -> Option<Apart> {
    let followed = recorded(dir)?;
    let repo = git::open(dir).ok()?;
    let tip = Oid::from_str(&followed.tip).ok()?;
    let pushed = pushed_in(&repo, &followed, Some(began), &|commit| {
        git::from_start(&repo, tip, commit)
    });
    Some(Apart {
        repository: git::common_dir(dir)?.to_string_lossy().into_owned(),
        followed: Some(followed),
        since: crate::notes::now(),
        sure: false,
        no_remote: false,
        landed: None,
        pushed: pushed.map(|commit| commit.to_string()),
    })
}

/// Whether the folder's repository has no remote at all. One that has a
/// remote Chord cannot follow is not such a repository.
pub(crate) fn no_remote(dir: &Path) -> bool {
    git::open(dir).is_ok_and(|repo| repo.remotes().is_ok_and(|remotes| remotes.is_empty()))
}

/// Why the branch recorded of another repository is not confirmed.
pub(crate) struct Unconfirmed {
    /// The reason, and what clears the gate.
    pub why: String,
    /// A commit known to have been pushed to it from a repository of the
    /// run.
    pub pushed: Option<String>,
}

/// The commit the branch `run` follows is at here, once the remote at the
/// address recorded has it, no push from a repository of the run since it
/// began, at `began`, is known to have put it or a commit before it there,
/// and git's log of the branch shows no gap since it was recorded. When a
/// push was made is as the log has it: who can forge that can delete the
/// entry as well.
pub(crate) fn confirmed(
    run: &Run,
    began: i64,
    members: &[Member],
    others: &[&Path],
    patience: Patience,
) -> Result<String, Unconfirmed> {
    let Some(followed) = &run.followed else {
        return Err(Unconfirmed {
            why: cleared(None),
            pushed: None,
        });
    };
    let told = || -> Result<Oid, Untaken> {
        let repo = git::open(&run.folder).map_err(|_| Untaken::Unrecorded)?;
        let start = Oid::from_str(&followed.tip).map_err(|_| Untaken::Unrecorded)?;
        let here = format!("refs/remotes/{}/{}", followed.remote, followed.branch);
        let tip = repo
            .find_remote(&followed.remote)
            .and_then(|_| repo.find_reference(&here))
            .ok()
            .and_then(|reference| reference.target())
            .ok_or(Untaken::Gone)?;
        let holds = |commit: Oid| git::from_start(&repo, tip, commit);
        let before = run
            .pushed
            .as_deref()
            .and_then(|commit| Oid::from_str(commit).ok());
        let pushed = before
            .filter(|commit| holds(*commit))
            .or_else(|| pushed_from(&repo, followed, members, others, Some(began), &holds));
        if let Some(commit) = pushed {
            return Err(Untaken::Pushed(commit));
        }
        // A clone keeps no log of the branch until it first moves.
        let unmoved = tip == start
            && repo
                .reflog(&here)
                .is_ok_and(|log| !started_over(&log, run.at));
        if !unmoved && !recorded_since(&repo, &here, tip, start, run.at) {
            return Err(Untaken::Unrecorded);
        }
        at_remote(&repo, tip, asked(run, followed, tip, members, patience)?)?;
        Ok(tip)
    };
    told().map(|tip| tip.to_string()).map_err(|untaken| {
        let (why, clears) = untaken.said(followed, &run.folder);
        Unconfirmed {
            why: format!("{why} {}", cleared(clears.as_deref())),
            pushed: match untaken {
                Untaken::Pushed(commit) => Some(commit.to_string()),
                _ => run.pushed.clone(),
            },
        }
    })
}

/// What a run knows of the default branch of a repository, read in
/// `run.folder`, a folder in it. `members` are the sessions in that
/// repository, each with the commit the change in its folder began at, and
/// `others` the folders the run has elsewhere, which may have pushed to it.
pub(crate) fn read(run: &Run, members: &[Member], others: &[&Path], patience: Patience) -> Landed {
    let starts: Vec<_> = std::iter::once((&run.folder, &run.base))
        .chain(members.iter().map(|member| (&member.folder, &member.base)))
        .filter_map(|(folder, base)| Some((folder, Oid::from_str(base.as_deref()?).ok()?)))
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
        starts.iter().any(|(folder, start)| {
            if tip == *start {
                return false;
            }
            if git::from_start(&repo, tip, *start) {
                return true;
            }
            // A squash can leave the start off the branch even when
            // the folder has taken commits from it.
            let Ok(here) = git::open(folder) else {
                return false;
            };
            here.head()
                .and_then(|head| head.peel_to_commit())
                .is_ok_and(|head| {
                    git::shared_change(&here, head.id(), tip, *start).is_some()
                        || (head.id() != *start
                            && git::from_start(&here, head.id(), *start)
                            && recorded
                                .and_then(|id| Oid::from_str(id).ok())
                                .is_some_and(|floor| git::from_start(&repo, tip, floor)))
                })
        })
    };
    let known = known.and_then(|known| Oid::from_str(known).ok());
    let knows = |tip: Oid| known.is_some_and(|known| git::from_start(&repo, known, tip));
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
    let name = escaped(&format!("{}/{}", followed.remote, followed.branch));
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
        // What another remote's branch of that name says more is in the
        // change, and the one recorded is not there to say why.
        if tips_named(&repo, &followed.branch)
            .into_iter()
            .any(|tip| !knows(tip) && says_more(tip))
        {
            let (why, clears) = Untaken::Gone.said(followed, &run.folder);
            landed.unsure = Some(held(&name, &why, clears.as_deref()));
        }
        return landed;
    };
    if knows(tip) || !says_more(tip) {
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

/// The commits the branch is at on each remote of the repository, as it has
/// them.
fn tips_named(repo: &Repository, branch: &str) -> Vec<Oid> {
    let Ok(remotes) = repo.remotes() else {
        return Vec::new();
    };
    let named = remotes.iter().flatten().flatten();
    named
        .filter_map(|remote| {
            repo.find_reference(&format!("refs/remotes/{remote}/{branch}"))
                .ok()?
                .target()
        })
        .collect()
}

/// The name the remote at the address recorded has in the folder's
/// repository now, where that is another than the one recorded.
fn named_now(followed: &Followed, folder: &Path) -> Option<String> {
    let repo = git::open(folder).ok()?;
    let remotes = repo.remotes().ok()?;
    let found = remotes.iter().flatten().flatten().find(|name| {
        *name != followed.remote
            && repo
                .find_remote(name)
                .is_ok_and(|remote| remote.url().ok() == Some(followed.url.as_str()))
    });
    found.map(str::to_string)
}

/// Why commits of the default branch are in the change in `folder`, counted
/// from `base`, and what clears the gate, where the folder is in a clone of
/// the lead's repository that has newer ones than the lead's has. What
/// counts as merged is read in the lead's alone. None where that has them
/// all, or `landed` says of itself why it holds.
pub(crate) fn ahead_of_the_lead(
    run: &Run,
    folder: &Path,
    base: Option<&str>,
    landed: &Landed,
) -> Option<String> {
    if landed.unsure.is_some() || git::common_dir(folder) == git::common_dir(&run.folder) {
        return None;
    }
    let repo = git::open(folder).ok()?;
    let head = repo.head().ok()?.peel_to_commit().ok()?.id();
    let base = Oid::from_str(base?).ok()?;
    let tips = match &run.followed {
        Some(followed) => tips_named(&repo, &followed.branch),
        None => git::followed_ref(&repo)
            .map(|(.., tip)| tip)
            .into_iter()
            .collect(),
    };
    let known = landed.tip.as_ref().and_then(|tip| Oid::from_str(tip).ok());
    tips.into_iter()
        .filter_map(|tip| git::shared_change(&repo, head, tip, base))
        .find(|shared| !known.is_some_and(|known| git::from_start(&repo, known, *shared)))?;
    let (why, clears) = match &run.followed {
        Some(followed) => (
            "Chord goes by the lead's repository there, and the lead's repository has not got them.",
            Some(format!(
                "run `git fetch {}` in {}",
                escaped(&followed.remote),
                run.folder.display()
            )),
        ),
        None => (
            "Chord has no record of that branch from when the run began.",
            None,
        ),
    };
    Some(format!(
        "The change in {} has commits of the default branch that Chord does not count as merged. {why} {}",
        folder.display(),
        cleared(clears.as_deref())
    ))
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

/// What clears a gate that holds for what nothing in the repository can
/// change any more.
pub(crate) const FOR_GOOD: &str = "Only its agent's approval or the user's waiver clears the gate.";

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
    /// The remote's branch is at a commit that could not be fetched.
    Behind,
    /// The remote, or its branch here, is not in the repository any more.
    Gone,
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
        let [remote, branch] = [&followed.remote, &followed.branch].map(|name| escaped(name));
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
                format!(
                    "Chord is asking the remote {remote} where its {branch} is and whether it has the commit here, and still waits for the answer."
                ),
                Some("call the gates tool, which waits for the answer".into()),
            ),
            Untaken::Elsewhere => (
                format!("{remote}/{branch} here is not what the remote {remote} has."),
                Some(fetch),
            ),
            Untaken::Behind => (
                format!("The remote {remote} has newer commits there that Chord could not fetch."),
                Some(fetch),
            ),
            Untaken::Gone => (
                format!(
                    "The repository had the remote {remote} with a branch {branch} when Chord recorded it for the run, and has it no more."
                ),
                named_now(followed, folder).map(|now| {
                    format!("give the remote {} its name {remote} back", escaped(&now))
                }),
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
        .or_else(|| pushed_from(repo, followed, members, others, None, &holds));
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
/// repository or from that of another folder of the run, since `since`
/// where that is given.
fn pushed_from(
    repo: &Repository,
    followed: &Followed,
    members: &[Member],
    others: &[&Path],
    since: Option<i64>,
    holds: &dyn Fn(Oid) -> bool,
) -> Option<Oid> {
    pushed_in(repo, followed, since, holds).or_else(|| {
        members
            .iter()
            .map(|member| member.folder.as_path())
            .chain(others.iter().copied())
            .filter_map(|folder| git::open(folder).ok())
            .filter(|other| other.commondir() != repo.commondir())
            .find_map(|other| pushed_in(&other, followed, since, holds))
    })
}

/// A commit for which `holds` that the repository's records say was
/// pushed to the branch followed, at any of its remotes, since another may
/// be at the same address. Its worktrees share those records, so a push
/// from any of them counts. With `since`, one from before then does not,
/// while one whose date cannot be read does.
fn pushed_in(
    repo: &Repository,
    followed: &Followed,
    since: Option<i64>,
    holds: &dyn Fn(Oid) -> bool,
) -> Option<Oid> {
    let branch = &followed.branch;
    let remotes = repo.remotes().ok()?;
    let named = remotes.iter().flatten().flatten();
    let found = named.chain([followed.remote.as_str()]).find_map(|remote| {
        let log = repo.commondir().join("logs/refs/remotes").join(remote);
        let log = std::fs::read(log.join(branch)).ok()?;
        String::from_utf8_lossy(&log)
            .lines()
            .rev()
            .filter_map(pushed_by)
            .filter(|(_, at)| since.zip(*at).is_none_or(|(since, at)| at >= since))
            .map(|(commit, _)| commit)
            .find(|commit| holds(*commit))
    });
    found
}

/// The commit a line of git's log of a branch says was pushed, and when,
/// none where its date cannot be read. None for any other line. Read here,
/// since libgit2 passes over a line whose date it cannot read.
fn pushed_by(line: &str) -> Option<(Oid, Option<i64>)> {
    let (entry, message) = line.split_once('\t')?;
    if !message.starts_with("update by push") {
        return None;
    }
    let commit = Oid::from_str(entry.split(' ').nth(1)?).ok()?;
    let at = entry
        .rsplit_once("> ")
        .and_then(|(_, date)| date.split(' ').next()?.parse().ok())
        .filter(|at| *at > 0);
    Some((commit, at))
}

/// Whether git's record of the branch `here` goes back without a gap from
/// `tip` to `began`, the commit it was at when the run began at `at`, and
/// was not started over since.
fn recorded_since(repo: &Repository, here: &str, tip: Oid, began: Oid, at: i64) -> bool {
    let Ok(log) = repo.reflog(here) else {
        return false;
    };
    if started_over(&log, at) {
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

/// Whether the log of a branch was begun after `at`.
fn started_over(log: &git2::Reflog, at: i64) -> bool {
    log.iter()
        .any(|entry| entry.id_old().is_zero() && entry.committer().when().seconds() > at)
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

/// The fetches ended for taking too long, by what they were about and when
/// they were.
#[derive(Default)]
struct CutOff(Mutex<HashMap<About, Instant>>);

impl CutOff {
    /// What `fetch` came to, or that it was late, without running it, where
    /// the last about the same was ended for that within `rests` before.
    fn unless_lately(
        &self,
        about: &About,
        rests: Duration,
        fetch: impl FnOnce() -> Result<(), Silent>,
    ) -> Result<(), Silent> {
        let held = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held().get(about).is_some_and(|at| at.elapsed() < rests) {
            return Err(Silent::Late);
        }
        let came = fetch();
        if came == Err(Silent::Late) {
            held().insert(about.clone(), Instant::now());
        } else {
            held().remove(about);
        }
        came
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
    let (asks, to) = (about.clone(), followed.clone());
    QUESTIONS
        .answered(about, (tip, fetched), patience.most(), move || {
            ask(&asks, &to)
        })
        .ok_or(Untaken::Asking)?
        .map_err(Untaken::Silent)
}

/// Asks the remote for the branch's commit, and fetches it where the
/// repository has not got it, so its history says what it comes after. A
/// remote that others merge to is ahead of any fetch most of the time. Where
/// it cannot be fetched, or fetching it was cut off lately, the commit is
/// answered all the same.
fn ask(about: &About, followed: &Followed) -> Answer {
    static CUT_OFF: std::sync::LazyLock<CutOff> = std::sync::LazyLock::new(CutOff::default);
    let dir = about.0.as_path();
    let name = format!("refs/heads/{}", followed.branch);
    let mut command = reaching(dir, followed)?;
    command.args(["ls-remote", "--", &followed.url, &name]);
    let there = within(&mut command, ANSWER_WITHIN, |line| {
        let (commit, found) = line.split_once('\t')?;
        (found == name).then(|| Oid::from_str(commit).ok())?
    })?
    .ok_or(Silent::NoBranch)?;
    let here = git::open(dir).is_ok_and(|repo| repo.find_commit(there).is_ok());
    if !here {
        let _ = CUT_OFF.unless_lately(about, RESTS, || fetch(dir, followed, &name));
    }
    Ok(there)
}

/// Fetches the objects of the branch `name` from the address recorded, and
/// nothing else: no reference is moved or made, no tag taken or pruned,
/// `FETCH_HEAD` and where a shallow clone is cut off stay as they are, and
/// no hook, clearing up of the repository or command its settings name is
/// run.
fn fetch(dir: &Path, followed: &Followed, name: &str) -> Result<(), Silent> {
    let mut command = reaching(dir, followed)?;
    command
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["-c", "gc.auto=0", "-c", "maintenance.auto=false"])
        .args(["-c", "fetch.writeCommitGraph=false"])
        .args(["-c", "fetch.bundleURI="])
        .args(["-c", "core.alternateRefsCommand=true"])
        .args(["fetch", "--quiet", "--no-write-fetch-head", "--refmap="])
        .args(["--no-tags", "--no-prune", "--no-recurse-submodules"])
        .args(["--", &followed.url, name]);
    within(&mut command, FETCHED_WITHIN, |_| None::<()>).map(|_| ())
}

/// Git in the folder, to reach the remote with no prompt of any kind.
fn reaching(dir: &Path, followed: &Followed) -> Result<std::process::Command, Silent> {
    let mut command = git::command(dir);
    #[cfg(test)]
    {
        let alone = format!("chordtest.{}.remote", followed.url);
        let there = git::run(dir, &["config", "--get", &alone])
            .or_else(|_| git::run(dir, &["config", "--get", STANDS_IN]))
            .map_err(|_| Silent::Refused)?;
        command.args(["-c", &format!("url.{there}.insteadOf={}", followed.url)]);
    }
    #[cfg(not(test))]
    let _ = followed;
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GCM_INTERACTIVE", "never");
    Ok(command)
}

/// The first line a command printed that `wanted` takes, once it ended
/// well; none where it printed no such line. One that takes longer than
/// `most` is asked to end, with what it started, and killed where it does
/// not. The command's own end is what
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
                end(&mut child);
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

/// Ends a command that leads its process group, with what it started: asked
/// to first, so git takes away its locks and what else it clears up, and
/// killed where any of it is still there after [`ENDS_WITHIN`].
fn end(child: &mut std::process::Child) {
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(child.id()) {
        let signal = |signal| unsafe { libc::killpg(group, signal) } == 0;
        signal(libc::SIGTERM);
        let until = Instant::now() + ENDS_WITHIN;
        loop {
            // Once the leader is waited for, the group is there only while
            // something it started is.
            let ended = !matches!(child.try_wait(), Ok(None));
            if ended && !signal(0) {
                return;
            }
            if Instant::now() >= until {
                if ended {
                    signal(libc::SIGKILL);
                    return;
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    crate::integrated::kill_tree(child);
    let _ = child.wait();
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

    #[cfg(unix)]
    #[test]
    fn a_command_cut_off_may_clear_up_and_is_killed_where_it_does_not_end() {
        let dir = crate::scratch::Scratch::new("cut-off");
        let [cleared, group] =
            ["cleared", "group"].map(|name| dir.join(name).display().to_string());
        let line = format!("trap 'echo > \"{cleared}\"; exit' TERM; while :; do sleep 0.1; done");
        // On a loaded machine the shell may be too slow to be ready in the
        // time it has, or to clear up, so it is given more of it.
        let mut most = Duration::from_millis(200);
        for _ in 0..8 {
            let said = within(&mut shell(&line), most, |_| Some(()));
            assert_eq!(said, Err(Silent::Late));
            if Path::new(&cleared).exists() {
                break;
            }
            most *= 2;
        }
        assert!(Path::new(&cleared).exists());

        let line = format!("trap '' TERM; echo $$ > '{group}'; sleep 600 & wait; sleep 600");
        let mut most = Duration::from_millis(200);
        let read = || std::fs::read_to_string(&group).unwrap_or_default();
        while read().trim().is_empty() {
            let said = within(&mut shell(&line), most, |_| Some(()));
            assert_eq!(said, Err(Silent::Late));
            most *= 2;
        }
        let group = read().trim().parse::<i32>().unwrap();
        // What the shell left is gone once the system has waited for it.
        while unsafe { libc::killpg(group, 0) } == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_fetch_cut_off_is_not_begun_again_at_once() {
        let cut_off = CutOff::default();
        let about = |of: &str| (PathBuf::from("/p"), of.to_string(), "main".to_string());
        let never = || -> Result<(), Silent> { panic!("fetched again") };
        let late = || Err(Silent::Late);
        assert_eq!(cut_off.unless_lately(&about("one"), LONG, late), late());
        assert_eq!(cut_off.unless_lately(&about("one"), LONG, never), late());
        assert_eq!(
            cut_off.unless_lately(&about("two"), LONG, || Ok(())),
            Ok(())
        );
        let one = about("one");
        assert_eq!(
            cut_off.unless_lately(&one, Duration::ZERO, || Ok(())),
            Ok(())
        );
        let refused = || Err(Silent::Refused);
        assert_eq!(cut_off.unless_lately(&one, LONG, refused), refused());
        assert_eq!(cut_off.unless_lately(&one, LONG, || Ok(())), Ok(()));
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
