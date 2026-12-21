//! Ownership and handoff of one review across harness attempts.
use std::path::{Path, PathBuf};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{failed, Runs};

/// The exact review continued by each attempt. A replacement spends no round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub gate: i64,
    pub on: String,
    pub plan: Option<i64>,
    pub folder: PathBuf,
    pub round: u32,
}

/// The identity actually used by a harness, including its directory source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signature {
    pub harness: String,
    pub model: String,
    pub effort: Option<String>,
    pub account: Option<String>,
    pub directory: Option<String>,
}

/// A durable attempt. Only brief and recorded findings cross harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    #[serde(default)]
    pub reported_signature: Option<Signature>,
    #[serde(default)]
    pub limited_at: Option<u64>,
    #[serde(default)]
    pub launch: Option<Launch>,
    pub token: String,
    pub lead: String,
    pub review: String,
    pub role: String,
    pub scope: Scope,
    pub worktree: PathBuf,
    pub brief: String,
    pub findings: String,
    pub signature: Signature,
    pub choice: usize,
    pub state: String,
    pub resets_at: Option<u64>,
    pub reason: Option<String>,
}

/// The start context, kept without any conversation transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    #[serde(default)]
    pub choices: Vec<crate::agents::Fallback>,
    #[serde(default)]
    pub ask_every_start: bool,
    #[serde(default)]
    pub primary: Option<Signature>,
    pub harness: String,
    pub project: PathBuf,
    pub mode: Option<String>,
    pub account: crate::account::Dirs,
    pub instructions: String,
}

/// Updates facts reported by the harness or notes explicitly recorded for handoff.
pub fn update(home: &Path, token: &str, change: impl FnOnce(&mut Attempt)) -> Result<(), String> {
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        if let Some(mut attempt) = get(runs, token)? {
            if attempt.state == "active" {
                change(&mut attempt);
                put(runs, &attempt)?;
            }
        }
        Ok(())
    })
}

/// Facts from a resumed conversation sign its next verdict, without changing its last one.
pub fn reported(home: &Path, token: &str, change: impl FnOnce(&mut Attempt)) -> Result<(), String> {
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        if let Some(mut attempt) = get(runs, token)? {
            match attempt.state.as_str() {
                "active" => change(&mut attempt),
                "completed" => {
                    let mut next = attempt.clone();
                    if let Some(signature) = &attempt.reported_signature {
                        next.signature = signature.clone();
                    }
                    change(&mut next);
                    attempt.reported_signature = Some(next.signature);
                }
                _ => return Ok(()),
            }
            put(runs, &attempt)?;
        }
        Ok(())
    })
}

fn get(runs: &Runs, token: &str) -> Result<Option<Attempt>, String> {
    runs.conn
        .query_row(
            "SELECT data FROM review_attempts WHERE token = ?1",
            [token],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(failed)?
        .map(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
        .transpose()
}

fn put(runs: &Runs, attempt: &Attempt) -> Result<(), String> {
    runs.conn
        .execute(
            "INSERT INTO review_attempts(token,lead,review,state,data) VALUES (?1,?2,?3,?4,?5)
        ON CONFLICT(token) DO UPDATE SET state=excluded.state,data=excluded.data",
            params![
                attempt.token,
                attempt.lead,
                attempt.review,
                attempt.state,
                serde_json::to_string(attempt).map_err(|e| e.to_string())?
            ],
        )
        .map_err(failed)?;
    Ok(())
}

pub fn read(home: &Path, token: &str) -> Result<Option<Attempt>, String> {
    Runs::existing(home)?
        .map(|r| get(&r, token))
        .transpose()
        .map(Option::flatten)
}

pub fn list(home: &Path, lead: &str) -> Result<Vec<Attempt>, String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(Vec::new());
    };
    list_in(&runs, lead)
}

pub(super) fn list_in(runs: &Runs, lead: &str) -> Result<Vec<Attempt>, String> {
    let mut statement = runs
        .conn
        .prepare("SELECT data FROM review_attempts WHERE lead=?1 ORDER BY rowid")
        .map_err(failed)?;
    let rows = statement
        .query_map([lead], |row| row.get::<_, String>(0))
        .map_err(failed)?;
    rows.map(|row| serde_json::from_str(&row.map_err(failed)?).map_err(|e| e.to_string()))
        .collect()
}

/// Registers the first attempt once. Reopening it never clears a verdict.
pub fn begin(home: &Path, attempt: &Attempt) -> Result<(), String> {
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        if let Some(mut old)=get(runs,&attempt.token)? {
            if old.review == attempt.review { return Ok(()) }
            if old.state!="completed" && old.state!="active" { return Err("This attempt no longer owns its review.".into()) }
            if old.state=="active" { old.state="superseded".into(); put(runs,&old)?; }
            runs.conn.execute("UPDATE review_attempts SET token=?1 WHERE token=?2",params![uuid::Uuid::new_v4().to_string(),attempt.token]).map_err(failed)?;
        }
        if !attempt.state.eq("active") { return Err("A review begins with an active attempt.".into()) }
        if !runs.member(&attempt.token)?.is_some_and(|m| m.reads_only && m.lead == attempt.lead && m.agent == attempt.role) {
            return Err("Only a read-only member of this run may review.".into());
        }
        let completed: bool = runs.conn.query_row("SELECT EXISTS(SELECT 1 FROM review_attempts WHERE lead=?1 AND review=?2 AND state='completed')", params![attempt.lead,attempt.review], |r|r.get(0)).map_err(failed)?;
        if completed { return Err("This review already has a verdict.".into()) }
        put(runs, attempt)
    })
}

/// A limited attempt whose conversation goes on before another took over
/// owns its review again.
pub fn taken_up(home: &Path, token: &str) -> Result<(), String> {
    let Some(runs) = Runs::existing(home)? else {
        return Ok(());
    };
    runs.at_once(|runs| {
        if let Some(mut attempt) = get(runs, token)? {
            if attempt.state == "limited" {
                attempt.state = "active".into();
                attempt.resets_at = None;
                put(runs, &attempt)?;
            }
        }
        Ok(())
    })
}

/// Records an exhausted attempt before any replacement is allowed to start.
pub fn limited(home: &Path, token: &str, resets_at: Option<u64>) -> Result<bool, String> {
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        let Some(mut old) = get(runs, token)? else {
            return Ok(false);
        };
        if old.state != "active" {
            return Ok(false);
        }
        old.state = "limited".into();
        old.resets_at = resets_at;
        old.limited_at = Some(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        );
        old.reason = Some(format!("{} reached its usage limit", old.signature.model));
        put(runs, &old)?;
        Ok(true)
    })
}

/// Transfers ownership once, keeping the review and handoff exactly as recorded.
pub fn replace(
    home: &Path,
    token: &str,
    next_token: &str,
    signature: Signature,
    choice: usize,
) -> Result<Attempt, String> {
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        let mut old = get(runs, token)?.ok_or("No review attempt has that token.")?;
        if old.state != "limited" {
            return Err("That attempt is no longer waiting for takeover.".into());
        }
        if get(runs, next_token)?.is_some() {
            return Err("That attempt token is already used.".into());
        }
        old.state = "superseded".into();
        put(runs, &old)?;
        let next = Attempt {
            token: next_token.into(),
            signature,
            choice,
            state: "active".into(),
            resets_at: None,
            limited_at: None,
            reported_signature: None,
            ..old
        };
        put(runs, &next)?;
        Ok(next)
    })
}

/// Saves evidence for the next reviewer without recording a verdict.
pub fn notes(home: &Path, token: &str, findings: &str) -> Result<(), String> {
    if findings.chars().count() > super::FINDINGS_MOST {
        return Err("The review notes are too long.".into());
    }
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        let mut attempt = get(runs, token)?.ok_or("No review attempt has that token.")?;
        if attempt.state != "active" {
            return Err("This attempt no longer owns the review.".into());
        }
        attempt.findings = findings.into();
        put(runs, &attempt)
    })
}

/// A declined or failed start waits for an explicit retry, without spending a round.
pub fn hold(home: &Path, token: &str) -> Result<(), String> {
    update(home, token, |a| {
        a.state = "held".into();
    })
}

pub fn resume(home: &Path, token: &str) -> Result<Attempt, String> {
    let runs = Runs::open(home)?;
    runs.at_once(|runs| {
        let mut a = get(runs, token)?.ok_or("No review attempt has that token.")?;
        if a.state != "held" && a.state != "active" {
            return Err("This attempt cannot start again.".into());
        }
        a.state = "active".into();
        put(runs, &a)?;
        Ok(a)
    })
}

/// Called inside the same transaction that writes the verdict.
pub(super) fn accept(
    runs: &Runs,
    token: &str,
    on: &str,
    gates: &[i64],
    plan: Option<i64>,
    folder: Option<&Path>,
) -> Result<(), String> {
    let Some(mut attempt) = get(runs, token)? else {
        return Ok(());
    };
    if !matches!(attempt.state.as_str(), "active" | "completed") {
        return Err("This review attempt no longer owns the review.".into());
    }
    attempt.scope.on = on.into();
    attempt.scope.plan = plan;
    if let Some(folder) = folder {
        attempt.scope.folder = folder.into();
    }
    if !gates.contains(&attempt.scope.gate) {
        if let Some(gate) = gates.first() {
            attempt.scope.gate = *gate;
        }
    }
    if let Some(signature) = attempt.reported_signature.take() {
        attempt.signature = signature;
    }
    attempt.state = "completed".into();
    put(runs, &attempt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn attempt() -> Attempt {
        Attempt {
            launch: Some(Launch {
                choices: Vec::new(),
                ask_every_start: false,
                primary: None,
                project: "/project".into(),
                harness: "claude-code".into(),
                mode: Some("default".into()),
                account: Default::default(),
                instructions: "Read only.".into(),
            }),
            token: "review-a".into(),
            lead: "lead".into(),
            review: "scope-1".into(),
            role: "Reviewer".into(),
            scope: Scope {
                gate: 1,
                on: "change".into(),
                plan: None,
                folder: "/project".into(),
                round: 1,
            },
            worktree: "/project".into(),
            brief: "Check the change.".into(),
            findings: "Recorded evidence.".into(),
            signature: Signature {
                harness: "claude-code".into(),
                model: "opus".into(),
                effort: Some("high".into()),
                account: Some("Review".into()),
                directory: Some("~/.claude-review".into()),
            },
            choice: 0,
            state: "active".into(),
            resets_at: None,
            limited_at: None,
            reported_signature: None,
            reason: None,
        }
    }

    fn seed(home: &Path) -> Attempt {
        let a = attempt();
        let runs = Runs::open(home).unwrap();
        put(&runs, &a).unwrap();
        a
    }

    #[test]
    fn owning_attempt_takes_rereads_and_withdrawals_on_every_ordinary_gate() {
        use crate::run::{self, Read};
        use crate::team::When;
        let mut team = run::tests::team(crate::team::QUICK_FIX);
        let mut gate = team.gates[0].clone();
        gate.when = When::Plan;
        team.gates.insert(0, gate);
        let (home, dir) =
            run::tests::started_with("review-reread", &team, &[("review-a", "Reviewer", true)]);
        let plan = run::plan(&home, "lead", "First plan", &[]).unwrap();
        let mut a = attempt();
        a.worktree = dir.to_path_buf();
        a.scope.folder = dir.to_path_buf();
        a.scope.plan = Some(plan.version);
        a.scope.on = plan.hash;
        begin(&home, &a).unwrap();
        let ordinary = run::state(&home, "lead").unwrap().unwrap();
        assert!(!crate::mcp::gates_text(&ordinary).contains("Review attempt"));
        let mut takeover = ordinary.clone();
        takeover.attempts[0].limited_at = Some(1);
        let mut finished = takeover.attempts[0].clone();
        finished.token = "next-reviewer".into();
        finished.signature.harness = "codex".into();
        takeover.attempts.push(finished);
        let text = crate::mcp::gates_text(&takeover);
        assert!(text.contains("Continued after Claude Code · Opus reached its usage limit."));
        assert!(!text.contains("directory"));
        assert!(!text.contains(".claude-review"));
        let next = run::plan(&home, "lead", "Another plan", &[]).unwrap();
        run::tests::write(&dir, "src/main.rs", "fn main() { changed() }\n");
        let current = run::state(&home, "lead").unwrap().unwrap().places[0]
            .change
            .clone()
            .unwrap();
        for when in [When::Plan, When::Change] {
            let read = || {
                if when == When::Plan {
                    Read::Plan {
                        version: next.version,
                    }
                } else {
                    Read::Change {
                        folder: Some(&dir),
                        change: &current,
                    }
                }
            };
            run::verdict(&home, &a.token, read(), true, "Approved", "", None).unwrap();
            run::verdict(
                &home,
                &a.token,
                read(),
                false,
                "Approval withdrawn",
                "",
                None,
            )
            .unwrap();
            let saved = super::read(&home, &a.token).unwrap().unwrap();
            assert_eq!(
                saved.scope.plan,
                (when == When::Plan).then_some(next.version)
            );
            assert_ne!(saved.scope.on, a.scope.on);
        }
        assert_eq!(
            Runs::open(&home).unwrap().verdicts("lead").unwrap().len(),
            4
        );
    }

    #[test]
    fn takeover_survives_reopen_and_preserves_every_review_constraint() {
        let home = Scratch::new("review-attempts-reopen");
        let old = seed(&home);
        assert!(limited(&home, &old.token, Some(1234)).unwrap());
        let signature = Signature {
            harness: "codex".into(),
            model: "gpt-5.4".into(),
            account: None,
            directory: None,
            effort: Some("high".into()),
        };
        let next = replace(&home, &old.token, "review-b", signature.clone(), 1).unwrap();
        assert_eq!(next.scope, old.scope);
        assert_eq!(next.launch, old.launch);
        assert_eq!(next.worktree, old.worktree);
        assert_eq!(next.brief, old.brief);
        assert_eq!(next.findings, old.findings);
        assert_eq!(next.role, old.role);
        assert_eq!(
            read(&home, "review-b").unwrap().unwrap().signature,
            signature
        );
        let runs = Runs::open(&home).unwrap();
        assert!(runs
            .at_once(|r| accept(r, &old.token, "change", &[1], None, None))
            .is_err());
        runs.at_once(|r| accept(r, "review-b", "change", &[1], None, None))
            .unwrap();
        assert!(!limited(&home, "review-b", None).unwrap());
        assert!(replace(&home, "review-b", "review-c", signature, 2).is_err());
    }

    #[test]
    fn a_limited_attempt_the_user_takes_up_again_owns_its_review_until_replaced() {
        let home = Scratch::new("review-attempts-taken-up");
        let a = seed(&home);
        assert!(limited(&home, &a.token, Some(1234)).unwrap());
        taken_up(&home, &a.token).unwrap();
        assert!(replace(&home, &a.token, "review-b", a.signature.clone(), 1).is_err());
        assert!(limited(&home, &a.token, Some(1234)).unwrap());
        replace(&home, &a.token, "review-b", a.signature.clone(), 1).unwrap();
        taken_up(&home, &a.token).unwrap();
        assert_eq!(read(&home, &a.token).unwrap().unwrap().state, "superseded");
    }

    #[test]
    fn another_changed_scope_archives_the_signature_of_a_finished_review() {
        let (home, dir) = crate::run::tests::started(
            "review-another-scope",
            crate::team::QUICK_FIX,
            &[("review-a", "Reviewer", true)],
        );
        let mut first = attempt();
        first.worktree = dir.to_path_buf();
        begin(&home, &first).unwrap();
        let runs = Runs::open(&home).unwrap();
        runs.at_once(|r| accept(r, &first.token, "change", &[1], None, None))
            .unwrap();
        let mut next = first.clone();
        next.review = "scope-2".into();
        next.scope.on = "another-change".into();
        next.signature.model = "sonnet".into();
        begin(&home, &next).unwrap();
        let history = list(&home, "lead").unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].state, "completed");
        assert_eq!(history[0].signature.model, "opus");
        assert_eq!(
            read(&home, &next.token).unwrap().unwrap().signature.model,
            "sonnet"
        );
    }

    #[test]
    fn concurrent_verdict_and_takeover_cannot_both_win() {
        use std::sync::{Arc, Barrier};
        let home = Scratch::new("review-attempts-race");
        let a = seed(&home);
        let barrier = Arc::new(Barrier::new(2));
        let path = home.to_path_buf();
        let ready = barrier.clone();
        let token = a.token.clone();
        let verdict = std::thread::spawn(move || {
            let runs = Runs::open(&path).unwrap();
            ready.wait();
            runs.at_once(|r| accept(r, &token, "change", &[1], None, None))
                .is_ok()
        });
        barrier.wait();
        let moved = limited(&home, &a.token, None).unwrap();
        assert_ne!(verdict.join().unwrap(), moved);
    }

    #[test]
    fn a_verdict_and_limit_have_only_one_winner() {
        let home = Scratch::new("review-attempts-verdict");
        let a = seed(&home);
        let runs = Runs::open(&home).unwrap();
        runs.at_once(|r| {
            accept(
                r,
                &a.token,
                "other",
                &[1],
                Some(2),
                Some(Path::new("/another")),
            )
        })
        .unwrap();
        let updated = read(&home, &a.token).unwrap().unwrap();
        assert_eq!(updated.scope.on, "other");
        assert_eq!(updated.scope.plan, Some(2));
        assert_eq!(updated.scope.folder, Path::new("/another"));
        runs.at_once(|r| accept(r, &a.token, "change", &[1], None, None))
            .unwrap();
        assert!(!limited(&home, &a.token, Some(123)).unwrap());
        reported(&home, &a.token, |a| {
            a.signature.model = "sonnet".into();
        })
        .unwrap();
        assert_eq!(
            read(&home, &a.token).unwrap().unwrap().signature.model,
            "opus"
        );
        runs.at_once(|r| accept(r, &a.token, "change", &[1], None, None))
            .unwrap();
        assert_eq!(
            read(&home, &a.token).unwrap().unwrap().signature.model,
            "sonnet"
        );
    }
}
