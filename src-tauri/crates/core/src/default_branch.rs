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
//! remote is asked only when the branch moved. Where it is not taken,
//! [`Landed::unsure`] says why, and what is on it counts as the run's.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::{mpsc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use git2::{Oid, Repository};
use serde::{Deserialize, Serialize};

use crate::git;
use crate::run::Run;

/// How long the remote may take to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// How long an answer about one commit is used before the remote is asked
/// about it again, and how long one that did not come is, which waits
/// longer, as each try may hold a turn up or ask the user to unlock a key.
const ASK_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 15 });
const TRY_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 60 });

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
    })
}

/// What a run knows of its default branch, read in the folder it began in.
/// `starts` are the commits the changes in its folders began at, and
/// `folders` every folder its other sessions work in.
pub(crate) fn read(run: &Run, starts: &[&str], folders: &[&Path]) -> Landed {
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
            .filter_map(|start| Oid::from_str(start).ok())
            .any(|start| tip != start && git::from_start(&repo, tip, start))
    };
    let Some(followed) = &run.followed else {
        if git::followed_ref(&repo).is_some_and(|(.., tip)| says_more(tip)) {
            landed.unsure = Some(
                "The remote's default branch was not recorded when the run began, so everything new on it counts as the run's."
                    .into(),
            );
        }
        return landed;
    };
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
    let name = format!("{}/{}", followed.remote, followed.branch);
    let why = match taken(&repo, run, followed, &here, tip, folders) {
        Ok(()) => {
            landed.tip = Some(tip.to_string());
            return landed;
        }
        Err(Untaken::Pushed(commit)) => {
            let commit = commit.to_string();
            let why = format!(
                "it has the commit {} pushed to it from a repository of the run",
                commit.get(..7).unwrap_or(&commit)
            );
            landed.pushed = Some(commit);
            why
        }
        Err(Untaken::Unsure(why)) => why,
    };
    landed.unsure = Some(format!("What is new on {name} counts as the run's: {why}."));
    landed
}

/// Why the branch as it is here is not taken for the remote's.
enum Untaken {
    Pushed(Oid),
    Unsure(String),
}

/// Whether `tip`, which the branch `here` is at, is the remote's own and
/// got there by no push from the run's repositories.
fn taken(
    repo: &Repository,
    run: &Run,
    followed: &Followed,
    here: &str,
    tip: Oid,
    folders: &[&Path],
) -> Result<(), Untaken> {
    let unsure = |why: String| Err(Untaken::Unsure(why));
    let Ok(began) = Oid::from_str(&followed.tip) else {
        return unsure("the commit it was at when the run began cannot be read".into());
    };
    let holds =
        |commit: Oid| git::from_start(repo, tip, commit) && !git::from_start(repo, began, commit);
    let before = run
        .pushed
        .as_deref()
        .and_then(|commit| Oid::from_str(commit).ok());
    let commit = before
        .filter(|commit| holds(*commit))
        .or_else(|| pushed_in(repo, followed, &holds))
        .or_else(|| {
            folders
                .iter()
                .filter_map(|folder| git::open(folder).ok())
                .filter(|other| other.commondir() != repo.commondir())
                .find_map(|other| pushed_in(&other, followed, &holds))
        });
    if let Some(commit) = commit {
        return Err(Untaken::Pushed(commit));
    }
    if !recorded_since(repo, here, tip, began, run.at) {
        return unsure(
            "git's record here of how it moved since the run began is missing or broken".into(),
        );
    }
    let remote = &followed.remote;
    let there = match asked(&run.folder, followed, tip) {
        Ok(there) => there,
        Err(why) => return unsure(format!("{remote} could not be asked what it holds: {why}")),
    };
    if there == tip || git::from_start(repo, there, tip) {
        return Ok(());
    }
    unsure(if repo.find_commit(there).is_ok() {
        format!("it is not what {remote} holds; git fetch {remote} sets it right")
    } else {
        format!("{remote} has moved on from it since; git fetch {remote} brings it up to date")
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

/// What the remote answered about a commit, and when.
type Answers = HashMap<(String, String, Oid), (Instant, Result<Oid, String>)>;

/// The commit the recorded branch is at on the remote, asked about for
/// `tip`. An answer is used again for a while, so a window that reads the
/// run often asks seldom, and another commit is always asked about anew.
fn asked(dir: &Path, followed: &Followed, tip: Oid) -> Result<Oid, String> {
    static ANSWERS: Mutex<Option<Answers>> = Mutex::new(None);
    if settings(dir, &followed.url)? != followed.settings {
        return Err(
            "git's settings for reaching it are not those it had when the run began".into(),
        );
    }
    let about = (followed.url.clone(), followed.branch.clone(), tip);
    let lasts = |answer: &Result<Oid, String>| match answer {
        Ok(_) => ASK_AGAIN,
        Err(_) => TRY_AGAIN,
    };
    let held = || ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((when, answer)) = held().as_ref().and_then(|answers| answers.get(&about)) {
        if when.elapsed() < lasts(answer) {
            return answer.clone();
        }
    }
    let answer = ask(dir, followed);
    let mut answers = held();
    let answers = answers.get_or_insert_default();
    answers.retain(|_, (when, answer)| when.elapsed() < lasts(answer));
    answers.insert(about, (Instant::now(), answer.clone()));
    answer
}

/// Asks the remote for the branch's commit, with no prompt of any kind.
fn ask(dir: &Path, followed: &Followed) -> Result<Oid, String> {
    let mut command = git::command(dir);
    #[cfg(test)]
    {
        let there = git::run(dir, &["config", "--get", STANDS_IN])
            .map_err(|_| "no folder stands in for it".to_string())?;
        command.args(["-c", &format!("url.{there}.insteadOf={}", followed.url)]);
    }
    let name = format!("refs/heads/{}", followed.branch);
    command
        .args(["ls-remote", "--", &followed.url, &name])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GCM_INTERACTIVE", "never");
    let printed = within(&mut command, ANSWER_WITHIN)?;
    printed
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .find(|(_, found)| *found == name)
        .and_then(|(commit, _)| Oid::from_str(commit).ok())
        .ok_or_else(|| format!("it has no branch {}", followed.branch))
}

/// What a command printed, or why it failed. One that takes longer than
/// `most` is ended, with what it started.
fn within(command: &mut std::process::Command, most: Duration) -> Result<String, String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let until = Instant::now() + most;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git could not be run: {e}"))?;
    // Read apart from here, as a program git started may hold the pipes
    // open past the end of git itself.
    let (tell, told) = mpsc::channel();
    let (out, err) = (child.stdout.take(), child.stderr.take());
    std::thread::spawn(move || {
        let errors = std::thread::spawn(move || all_of(err));
        let printed = all_of(out);
        let _ = tell.send((printed, errors.join().unwrap_or_default()));
    });
    let late = || format!("no answer in {} seconds", most.as_secs());
    let Ok((printed, errors)) = told.recv_timeout(most) else {
        crate::integrated::kill_tree(&mut child);
        let _ = child.wait();
        return Err(late());
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(printed),
            Ok(Some(_)) => {
                return Err(errors
                    .lines()
                    .map(str::trim)
                    .rfind(|line| !line.is_empty())
                    .unwrap_or("git failed")
                    .trim_end_matches('.')
                    .to_string())
            }
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                crate::integrated::kill_tree(&mut child);
                let _ = child.wait();
                return Err(late());
            }
        }
    }
}

fn all_of(pipe: Option<impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_remote_that_does_not_answer_in_time_is_given_up_on() {
        let mut slow = std::process::Command::new("sh");
        slow.args(["-c", "sleep 600 & wait"]);
        let said = within(&mut slow, Duration::from_secs(1)).unwrap_err();
        assert_eq!(said, "no answer in 1 seconds");
    }
}
