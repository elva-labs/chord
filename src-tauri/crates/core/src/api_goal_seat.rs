//! The core's [`Seat`] for Chord's goal loop: the goals in the session
//! store, the integrated sessions as the core started them, their runs,
//! and the judge under each session's account.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::goal_loop::{Refused, Seat, Wait};
use crate::goals::{Goal, GoalEngine, Lanes, Owed};
use crate::integrated::SessionState;
use crate::judge::{Answer, Turn};
use crate::session_store::SessionStore;

use super::Run;

/// The folder the judge runs in, in the workbench's own directory.
const JUDGE_FOLDER: &str = "judge";

pub(super) struct CoreSeat {
    pub(super) store: Option<Arc<SessionStore>>,
    pub(super) lanes: Arc<Lanes>,
    pub(super) integrated: Arc<crate::integrated::Sessions>,
    pub(super) runs: Arc<Mutex<HashMap<String, Run>>>,
    pub(super) registry: crate::adapter::SharedRegistry,
    pub(super) home: Option<PathBuf>,
    pub(super) limits: Arc<crate::limits::Limits>,
    /// What judges in a test in place of a harness's judge.
    #[cfg(all(test, unix))]
    pub(super) judging: Judging,
}

/// A judge a test puts in place of a harness's, where it put one.
#[cfg(all(test, unix))]
pub(crate) type Judging =
    Arc<Mutex<Option<Box<dyn Fn(&Turn) -> Result<Answer, String> + Send + Sync>>>>;

/// What goal work is carried out with, keeping goals in `store`, in
/// order per conversation by `lanes`.
fn desk(
    store: &Arc<SessionStore>,
    lanes: &Arc<Lanes>,
    sessions: &Arc<crate::integrated::Sessions>,
) -> crate::goal_watch::Desk {
    crate::goal_watch::Desk {
        lanes: Arc::clone(lanes),
        store: Arc::clone(store),
        sessions: Arc::clone(sessions),
    }
}

/// The conversations of the members of the run `lead` leads, none where it
/// leads none, or what its goal waits on first: a gate of the run that is
/// open, or a run that cannot be read, whose gates have passed nothing. A
/// session the store says is in no run, or any while agents are switched
/// off, waits on no run, as for a push.
fn past_its_gates(
    registry: &crate::adapter::Registry,
    home: &Path,
    lead: &str,
) -> Result<Vec<String>, Wait> {
    let state = match crate::run::state_at_once(home, lead) {
        Ok(Some(state)) => state,
        Ok(None) => return Ok(Vec::new()),
        Err(_) if !crate::run::in_run(registry, home, lead) => return Ok(Vec::new()),
        Err(_) => return Err(Wait::Blocked("its run cannot be read".into())),
    };
    if state.gates.iter().any(|gate| gate.standing.open()) {
        return Err(Wait::Blocked("a gate of its run is open".into()));
    }
    Ok(state
        .members
        .into_iter()
        .filter_map(|member| member.session)
        .collect())
}

impl CoreSeat {
    fn run(&self, session: &str) -> Option<Run> {
        self.runs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(session)
            .cloned()
    }

    /// Whether an integrated session is at work or asks: not idle. Read
    /// as the session stands, without waiting for its news to go out.
    fn busy(&self, session: &str) -> bool {
        crate::integrated::standing(&self.integrated, session)
            .is_ok_and(|(state, _)| state != SessionState::Idle)
    }

    /// The conversation an integrated session runs, once it said.
    fn conversation_of(&self, session: &str) -> Option<String> {
        crate::integrated::standing(&self.integrated, session)
            .ok()?
            .1
    }
}

impl Seat for CoreSeat {
    fn goal(&self, conversation: &str) -> Option<Goal> {
        self.store.as_ref()?.goal(conversation).ok().flatten()
    }

    fn peek(&self, conversation: &str) -> Option<Goal> {
        self.store.as_ref()?.peek_goal(conversation)
    }

    fn report(
        &self,
        conversation: &str,
        generation: &str,
        change: &mut dyn FnMut(&mut Goal),
    ) -> Result<Option<Goal>, String> {
        let store = self.store.as_ref().ok_or("no home directory")?;
        desk(store, &self.lanes, &self.integrated).report(conversation, generation, change)
    }

    fn waits(&self, session: &str, conversation: &str) -> Option<Wait> {
        let registry = self.registry.snapshot();
        let Ok((state, _)) = crate::integrated::standing(&self.integrated, session) else {
            return Some(Wait::Busy("the session is not running".into()));
        };
        match state {
            SessionState::Working => return Some(Wait::Busy("the session is working".into())),
            SessionState::Asking => return Some(Wait::Busy("the session asks the user".into())),
            SessionState::Idle => {}
        }
        let run = self.run(session);
        let mut members = Vec::new();
        if let (Some(home), Some(token)) = (
            self.home.as_deref(),
            run.as_ref().and_then(|run| run.token.as_deref()),
        ) {
            match past_its_gates(&registry, home, token) {
                Ok(found) => members = found,
                Err(wait) => return Some(wait),
            }
        }
        let started_here = |id: &str| {
            self.run(id)
                .and_then(|run| run.starter)
                .is_some_and(|starter| starter == conversation)
        };
        let waits_on_members = self.integrated.ids().iter().any(|id| {
            id != session
                && (started_here(id)
                    || self
                        .conversation_of(id)
                        .is_some_and(|conversation| members.contains(&conversation)))
                && self.busy(id)
        });
        waits_on_members.then(|| Wait::Blocked("it waits on the sessions it started".into()))
    }

    fn limit_spent(&self, session: &str) -> bool {
        self.limits.spent(session, self.now())
    }

    fn diff_stat(&self, session: &str) -> Option<String> {
        let run = self.run(session)?;
        crate::git::diff_stat(run.cwd.as_deref().unwrap_or(&run.project))
    }

    fn judge(&self, session: &str, turn: &Turn) -> Result<Answer, String> {
        let registry = self.registry.snapshot();
        #[cfg(all(test, unix))]
        if let Some(judge) = self
            .judging
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            return judge(turn);
        }
        let run = self.run(session).ok_or("the session is not running")?;
        let home = self.home.as_deref().ok_or("no home directory")?;
        let vars = crate::env::environment().vars.clone();
        let config_dir = run
            .config_dir
            .as_deref()
            .filter(|dir| !dir.trim().is_empty())
            .map(|dir| crate::account::expand(home, dir));
        let signed_in = |harness: &dyn crate::adapter::Harness, dir: Option<&Path>| {
            let mut vars = vars.clone();
            let var = harness.describe().dir_var.to_string();
            if let Some(dir) = dir.filter(|_| !var.is_empty()) {
                vars.insert(var, dir.to_string_lossy().into_owned());
            }
            harness
                .signed_in(&crate::adapter::AccountCtx {
                    home,
                    vars: &vars,
                    keychain: &crate::setup::keychain_holds,
                })
                .unwrap_or(true)
        };
        let account = crate::judge::Account {
            harness: &run.agent,
            config_dir: config_dir.as_deref(),
            dirs: run.account.as_ref(),
        };
        let chosen = crate::judge::choose(&registry, &vars, &account, home, &signed_in)?;
        let folder = crate::home::dir(home).join(JUDGE_FOLDER);
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("{} could not be made: {e}", folder.display()))?;
        let ctx = crate::judge::RunCtx {
            exact: false,
            cancel: None,
            vars: &vars,
            home,
            config_dir: chosen.config_dir.as_deref(),
            folder: &folder,
            deadline: std::time::Instant::now() + crate::judge::JUDGE_WAIT,
            models: &chosen.harness.describe().judge_models,
        };
        crate::judge::ask(&chosen, &ctx, turn)
    }

    fn activity(&self, session: &str) -> Option<u64> {
        crate::integrated::activity(&self.integrated, session).ok()
    }

    fn deliver(
        &self,
        session: &str,
        conversation: &str,
        generation: &str,
        activity: u64,
        message: &str,
        text: &str,
        admit: &mut dyn FnMut(&Goal) -> Result<Goal, String>,
    ) -> Result<Goal, Refused> {
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| Refused::No("no home directory".into()))?;
        self.lanes.run(conversation, || {
            deliver(store, generation, conversation, admit, || {
                if let Some(wait) = self.waits(session, conversation) {
                    return Err(Refused::Waits(wait));
                }
                crate::integrated::send_when_idle(
                    &self.integrated,
                    session,
                    conversation,
                    activity,
                    message,
                    text,
                )
                .map_err(Refused::No)
            })
        })
    }
}

/// Sends a goal line by `send` under the store's lock, which every goal
/// request and every other Chord on the store waits for: only while the
/// goal of `conversation` is the setting `generation` names, run by
/// Chord, and `admit` lets it, and never while a try owed to the goal
/// cannot be written. The line's try is reserved beside the goals before
/// it goes, and the line does not go where that cannot be done; once the
/// session took it, the try is marked as gone. The goal is kept as `admit`
/// made it once the line went; where that could not be written, the try
/// stays owed to the goal for the next write of it, by any Chord on the
/// store, and the goal as `admit` made it is answered. A reservation left
/// behind counts nothing: the next write pauses the goal.
/// Called in the conversation's lane.
pub(super) fn deliver(
    store: &SessionStore,
    generation: &str,
    conversation: &str,
    admit: &mut dyn FnMut(&Goal) -> Result<Goal, String>,
    send: impl FnOnce() -> Result<(), Refused>,
) -> Result<Goal, Refused> {
    let mut went: Result<Goal, Refused> = Err(Refused::No("the goal was not read".into()));
    let mut send = Some(send);
    let kept = store.edit_goal_owing(conversation, |kept, owe| {
        let Some(goal) = kept
            .clone()
            .filter(|goal| goal.generation == generation)
            .filter(|goal| goal.engine.known() == Some(GoalEngine::Chord))
        else {
            went = Err(Refused::No("the goal was cleared or set again".into()));
            return Ok(kept);
        };
        let after = match admit(&goal) {
            Ok(after) => after,
            Err(why) => {
                went = Err(Refused::No(why));
                return Ok(kept);
            }
        };
        let counts = goal.tries != after.tries;
        let reserved = Owed::of(&goal, &after);
        if counts {
            if let Err(error) = owe(Some(&reserved)) {
                went = Err(Refused::No(format!(
                    "the goal line's try could not be kept: {error}"
                )));
                return Ok(kept);
            }
        }
        match send.take().map_or(Ok(()), |send| send()) {
            Ok(()) => {
                if counts {
                    if let Err(error) = owe(Some(&reserved.gone())) {
                        // Left reserved, it pauses the goal should the
                        // count below not be written either.
                        eprintln!("chord: {error}");
                    }
                }
                went = Ok(after.clone());
                Ok(Some(after))
            }
            Err(refused) => {
                if counts {
                    if let Err(error) = owe(None) {
                        // Left reserved, it counts nothing and pauses the
                        // goal at its next write.
                        eprintln!("chord: {error}");
                    }
                }
                went = Err(refused);
                Ok(kept)
            }
        }
    });
    match (kept, went) {
        (Ok(_), went) => went,
        (Err(error), Ok(after)) => {
            eprintln!("chord: a goal line went whose try is owed: {error}");
            Ok(after)
        }
        (Err(error), Err(_)) => Err(Refused::No(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::MOST_TRIES;
    use crate::scratch::Scratch;

    #[test]
    fn a_goal_waits_while_its_run_cannot_be_read() {
        let registry = crate::adapter::test_registry();
        let home = Scratch::new("goal-run-unread");
        assert_eq!(
            past_its_gates(registry, home.path(), "lead"),
            Ok(Vec::new())
        );
        let folder = crate::run::folder(home.path());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("runs.db"), "not a store of any kind").unwrap();
        // Nothing says whether it leads a run, so it waits, as a push does.
        let unread = Err(Wait::Blocked("its run cannot be read".into()));
        assert_eq!(past_its_gates(registry, home.path(), "lead"), unread);
        crate::run::tests::agents_switched(home.path(), false);
        assert_eq!(
            past_its_gates(registry, home.path(), "lead"),
            Ok(Vec::new())
        );
    }

    #[test]
    fn only_a_goal_in_a_run_that_cannot_be_read_waits_and_it_goes_on_once_it_can() {
        let registry = crate::adapter::test_registry();
        let (home, _dir) =
            crate::run::tests::started("goal-run-half-read", crate::team::QUICK_FIX, &[]);
        // The plan's gate is open as the run begins.
        let read = past_its_gates(registry, home.path(), "lead");
        assert_eq!(read, Err(Wait::Blocked("a gate of its run is open".into())));
        // A store whose gates hold what this build cannot read: the run is
        // there, its gates cannot be read.
        let store = crate::run::folder(home.path()).join("runs.db");
        let old = rusqlite::Connection::open(&store).unwrap();
        let rounds: i64 = old
            .query_row("SELECT MAX(rounds) FROM gates", [], |row| row.get(0))
            .unwrap();
        old.execute_batch("UPDATE gates SET rounds = 'many'")
            .unwrap();
        let unread = Err(Wait::Blocked("its run cannot be read".into()));
        assert_eq!(past_its_gates(registry, home.path(), "lead"), unread);
        assert_eq!(
            past_its_gates(registry, home.path(), "alone"),
            Ok(Vec::new())
        );
        crate::run::tests::agents_switched(home.path(), false);
        assert_eq!(
            past_its_gates(registry, home.path(), "lead"),
            Ok(Vec::new())
        );
        crate::run::tests::agents_switched(home.path(), true);
        old.execute("UPDATE gates SET rounds = ?1", [rounds])
            .unwrap();
        assert_eq!(past_its_gates(registry, home.path(), "lead"), read);
    }

    /// A desk keeping goals in `store`, in order by `lanes`, for a turn's
    /// report.
    fn reported(store: &Arc<SessionStore>, lanes: &Arc<Lanes>) -> crate::goal_watch::Desk {
        desk(store, lanes, &Arc::default())
    }

    /// A store with a goal Chord runs for `c1`.
    fn store_with(
        name: &str,
        change: impl FnOnce(&mut Goal),
    ) -> (Scratch, Arc<SessionStore>, Goal) {
        let home = Scratch::new(name);
        let store = Arc::new(SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        ));
        store
            .hand_over(crate::session_store::SessionData::default())
            .unwrap();
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        change(&mut goal);
        store.edit_goal("c1", |_| Ok(Some(goal.clone()))).unwrap();
        (home, store, goal)
    }

    fn one_more(goal: &Goal) -> Result<Goal, String> {
        let mut after = goal.clone();
        match after.next_try(2) {
            crate::goals::Verdict::GoesOn => {
                after.went_on(2);
                Ok(after)
            }
            _ => Err("no try left".into()),
        }
    }

    /// A line goes and its try is counted in one step; a line refused,
    /// for a goal set again or paused or out of tries, counts nothing and
    /// is not sent.
    #[test]
    fn a_line_and_its_try_are_one_step_with_the_goal() {
        let (_home, store, goal) = store_with("goal-deliver", |_| {});
        let mut sent = 0;
        let went = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            sent += 1;
            Ok(())
        });
        assert_eq!(went.unwrap().tries, 1);
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, 1);
        assert_eq!(sent, 1);

        // Refused by the session: no try.
        let refused = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            Err(Refused::No("not idle".into()))
        });
        assert_eq!(refused.unwrap_err(), Refused::No("not idle".into()));
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, 1);

        // Another generation: nothing is sent.
        let mut sent = 0;
        let stale = deliver(&store, "another", "c1", &mut one_more, || {
            sent += 1;
            Ok(())
        });
        assert!(stale.is_err());
        assert_eq!(sent, 0);

        // Paused meanwhile: nothing is sent.
        store
            .edit_goal("c1", |kept| {
                Ok(kept.map(|mut kept| {
                    kept.pause(3);
                    kept
                }))
            })
            .unwrap();
        let paused = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            sent += 1;
            Ok(())
        });
        assert!(paused.is_err());
        assert_eq!(sent, 0);
    }

    /// Two Chords that each found a try left both reach the store's step;
    /// only the tries the cap leaves go.
    #[test]
    fn two_deliveries_never_pass_the_cap() {
        let (_home, store, goal) =
            store_with("goal-deliver-cap", |goal| goal.tries = MOST_TRIES - 1);
        let mut sent = 0;
        for _ in 0..2 {
            let _ = deliver(&store, &goal.generation, "c1", &mut one_more, || {
                sent += 1;
                Ok(())
            });
        }
        assert_eq!(sent, 1);
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, MOST_TRIES);
    }

    /// Keeps the store from being written while it is held, by standing a
    /// folder where its staging file goes.
    fn unwritable(store: &SessionStore) -> PathBuf {
        let staging = store.path().with_file_name(format!(
            "{}.tmp",
            store.path().file_name().unwrap().to_string_lossy()
        ));
        std::fs::create_dir_all(staging.join("held")).unwrap();
        staging
    }

    /// The try kept beside the goals for `c1`, if any.
    fn owed(store: &SessionStore) -> Option<Owed> {
        owed_at(&store.path().with_file_name("sessions.json.owed"))
    }

    /// The try kept for `c1` beside the store in `home`, if any.
    fn owed_in(home: &Scratch) -> Option<Owed> {
        let store = SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        );
        owed(&store)
    }

    fn owed_at(path: &Path) -> Option<Owed> {
        let text = std::fs::read_to_string(path).ok()?;
        let all: HashMap<String, Owed> = serde_json::from_str(&text).unwrap();
        all.get("c1").cloned()
    }

    /// Sends one line for `goal` through `store`, counting it in `sent`.
    fn line(store: &SessionStore, goal: &Goal, sent: &mut u32) -> Result<Goal, Refused> {
        deliver(store, &goal.generation, "c1", &mut one_more, || {
            *sent += 1;
            Ok(())
        })
    }

    /// The tries the store file itself holds for `c1`, without the try
    /// kept beside it.
    fn written_tries(store: &SessionStore) -> u32 {
        written(store.path()).goals["c1"].tries
    }

    /// The store as its file holds it, read without applying anything.
    fn written(path: &Path) -> crate::session_store::SessionData {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// A line the session took whose try could not be written is not a
    /// refusal: its try was kept beside the goals before it went, no line
    /// goes while it cannot be written, and once the store can be written
    /// again the try is counted before anything else, so the goal never
    /// has more tries than the cap.
    #[test]
    fn a_line_that_went_uncounted_is_owed_and_holds_every_line_after() {
        let (_home, store, goal) =
            store_with("goal-deliver-owed", |goal| goal.tries = MOST_TRIES - 1);
        let mut sent = 0;
        let staging = unwritable(&store);
        assert_eq!(line(&store, &goal, &mut sent).unwrap().tries, MOST_TRIES);
        assert_eq!(sent, 1);
        assert_eq!(written_tries(&store), MOST_TRIES - 1);
        let debt = owed(&store).unwrap();
        assert_eq!((debt.before, debt.after), (MOST_TRIES - 1, MOST_TRIES));
        assert!(debt.went, "marked as gone once the session took it");
        // Read, the goal has the try counted.
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, MOST_TRIES);

        // Still unwritable: nothing goes, and the try is still owed.
        let held = line(&store, &goal, &mut sent);
        assert!(matches!(held, Err(Refused::No(why)) if why.contains("not counted yet")));
        assert_eq!(sent, 1);
        assert!(owed(&store).is_some());

        // Writable again: the next line counts the owed try first, and the
        // goal is out of tries.
        std::fs::remove_dir_all(&staging).unwrap();
        let out = line(&store, &goal, &mut sent);
        assert_eq!(out, Err(Refused::No("no try left".into())));
        assert_eq!(sent, 1);
        assert_eq!(written_tries(&store), MOST_TRIES);
        assert!(owed(&store).is_none());
    }

    /// A line whose try cannot be kept beside the goals does not go.
    #[test]
    fn a_line_whose_try_cannot_be_kept_does_not_go() {
        let (_home, store, goal) = store_with("goal-deliver-unkept", |_| {});
        let journal = store.path().with_file_name("sessions.json.owed.tmp");
        std::fs::create_dir_all(journal.join("held")).unwrap();
        let mut sent = 0;
        let refused = line(&store, &goal, &mut sent);
        assert!(matches!(refused, Err(Refused::No(why)) if why.contains("could not be kept")));
        assert_eq!(sent, 0);
        assert_eq!(written_tries(&store), 0);
    }

    /// A line the session refuses takes its kept try back.
    #[test]
    fn a_refused_line_takes_its_kept_try_back() {
        let (_home, store, goal) = store_with("goal-deliver-taken-back", |_| {});
        let refused = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            assert!(owed(&store).is_some(), "kept before the line goes");
            Err(Refused::No("not idle".into()))
        });
        assert_eq!(refused, Err(Refused::No("not idle".into())));
        assert!(owed(&store).is_none());
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, 0);
    }

    /// A Chord that stops after reserving a line's try and before the
    /// session took the line leaves the reservation behind. A Chord
    /// started afresh counts no try for it: the goal keeps the tries whose
    /// lines went and is paused, so no line goes until Resume, which
    /// counts afresh.
    #[test]
    fn a_line_reserved_but_not_taken_before_a_restart_counts_no_try() {
        let (home, store, goal) =
            store_with("goal-reserved-restart", |goal| goal.tries = MOST_TRIES - 1);
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            deliver(&store, &goal.generation, "c1", &mut one_more, || {
                panic!("Chord stops before the session takes the line")
            })
        }));
        assert!(stopped.is_err());
        drop(store);
        let left = owed_in(&home).unwrap();
        assert!(!left.went);

        let restarted = SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        );
        assert_eq!(restarted.goal("c1").unwrap().unwrap().tries, MOST_TRIES - 1);
        let mut sent = 0;
        assert!(line(&restarted, &goal, &mut sent).is_err());
        assert_eq!(sent, 0);
        assert!(owed(&restarted).is_none());
        let kept = restarted.goal("c1").unwrap().unwrap();
        assert_eq!(kept.tries, MOST_TRIES - 1, "only lines that went count");
        assert!(kept.paused);
    }

    /// A reservation left by a Chord that stopped shows its goal paused,
    /// and why, from the first read of the store after a restart, before
    /// anything writes the goal.
    #[test]
    fn a_line_reserved_before_a_restart_shows_its_goal_paused_from_the_first_read() {
        let (home, store, goal) = store_with("goal-reserved-first-read", |goal| goal.tries = 3);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            deliver(&store, &goal.generation, "c1", &mut one_more, || {
                panic!("Chord stops before the session takes the line")
            })
        }));
        drop(store);
        let path = crate::session_store::store_path(home.path());
        assert!(
            !written(&path).goals["c1"].paused,
            "nothing wrote the goal yet"
        );

        let restarted = SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        );
        let read = restarted.get().unwrap().data.goals["c1"].clone();
        assert!(read.paused);
        assert_eq!(read.tries, 3, "only lines that went count");
        assert_eq!(
            read.last_check.as_ref().map(|check| check.reason.as_str()),
            Some(crate::goals::UNKNOWN_LINE)
        );
        assert!(owed(&restarted).is_none());
        assert_eq!(restarted.goal("c1").unwrap().unwrap(), read);
    }

    /// The goal loop's peek at a goal answers while the store's lock is
    /// held, as a goal request holds it while the session it waits on
    /// says something: the goal as last written, its setting and engine.
    #[test]
    fn a_peek_at_the_goal_answers_while_the_store_is_held() {
        let (_home, store, goal) = store_with("goal-peek-held", |goal| goal.tries = 2);
        let (peeked, _) = store
            .hold_goal("c1", |_| (store.peek_goal("c1"), None))
            .unwrap();
        let peeked = peeked.unwrap();
        assert_eq!(
            (peeked.generation, peeked.engine.known()),
            (goal.generation, Some(GoalEngine::Chord))
        );
        assert!(store.peek_goal("c2").is_none());
    }

    /// The goal a reservation paused goes on once the user resumes it.
    #[test]
    fn a_reserved_line_pauses_the_goal_and_resume_lets_lines_go_again() {
        let (home, store, goal) = store_with("goal-reserved-resume", |goal| goal.tries = 2);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            deliver(&store, &goal.generation, "c1", &mut one_more, || {
                panic!("Chord stops before the session takes the line")
            })
        }));
        drop(store);
        let restarted = SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        );
        let mut sent = 0;
        assert!(line(&restarted, &goal, &mut sent).is_err());
        assert_eq!(sent, 0);
        let paused = restarted.goal("c1").unwrap().unwrap();
        assert!(paused.paused);
        assert_eq!(paused.tries, 2);

        restarted
            .edit_goal("c1", |kept| {
                Ok(kept.map(|mut kept| {
                    kept.resume(9);
                    kept
                }))
            })
            .unwrap();
        let resumed = restarted.goal("c1").unwrap().unwrap();
        assert_eq!(line(&restarted, &resumed, &mut sent).unwrap().tries, 1);
        assert_eq!(sent, 1);
    }

    /// A line the session refused whose reservation cannot be dropped
    /// counts no try: the reservation left behind pauses the goal.
    #[test]
    fn a_refused_line_whose_reservation_stays_counts_no_try() {
        let (_home, store, goal) = store_with("goal-refused-stays", |goal| goal.tries = 3);
        // Another conversation's try beside it, so that dropping this one
        // rewrites the journal instead of removing it.
        let other = Owed {
            generation: "g".into(),
            streak: "s".into(),
            before: 0,
            after: 1,
            went: true,
        };
        let journal = store.path().with_file_name("sessions.json.owed");
        std::fs::write(
            &journal,
            serde_json::to_string(&HashMap::from([("c2", &other)])).unwrap(),
        )
        .unwrap();
        let staging = store.path().with_file_name("sessions.json.owed.tmp");
        let refused = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            std::fs::create_dir_all(staging.join("held")).unwrap();
            Err(Refused::No("not idle".into()))
        });
        assert_eq!(refused, Err(Refused::No("not idle".into())));
        std::fs::remove_dir_all(&staging).unwrap();
        assert!(!owed(&store).unwrap().went);

        let mut sent = 0;
        assert!(line(&store, &goal, &mut sent).is_err());
        assert_eq!(sent, 0);
        let kept = store.goal("c1").unwrap().unwrap();
        assert_eq!(kept.tries, 3);
        assert!(kept.paused);
        assert!(owed(&store).is_none());
    }

    /// Another Chord on the store, with lanes of its own, sees the try
    /// owed by this one: it sends nothing while the try cannot be written,
    /// and counts it before its own line once it can. Five lines go for
    /// five tries, never six.
    #[test]
    fn another_chord_counts_a_try_this_one_owes() {
        let (home, store, goal) =
            store_with("goal-owed-two-chords", |goal| goal.tries = MOST_TRIES - 1);
        let other = SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        );
        let mut sent = 0;
        let staging = unwritable(&store);
        line(&store, &goal, &mut sent).unwrap();
        assert_eq!(sent, 1);

        // During: the other Chord sends nothing.
        let held = line(&other, &goal, &mut sent);
        assert!(matches!(held, Err(Refused::No(why)) if why.contains("not counted yet")));
        assert_eq!(sent, 1);

        // After: it counts the owed try first, and the goal is out of tries.
        std::fs::remove_dir_all(&staging).unwrap();
        assert_eq!(
            line(&other, &goal, &mut sent),
            Err(Refused::No("no try left".into()))
        );
        assert_eq!(sent, 1);
        assert_eq!(written_tries(&other), MOST_TRIES);
        assert!(owed(&other).is_none());
    }

    /// A Chord started afresh on the store, as after a restart, finds the
    /// try the one before it owed, and counts it before anything else.
    #[test]
    fn a_try_owed_before_a_restart_is_counted_after_it() {
        let (home, store, goal) = store_with("goal-owed-restart", |goal| goal.tries = 2);
        let staging = unwritable(&store);
        line(&store, &goal, &mut 0).unwrap();
        drop(store);
        std::fs::remove_dir_all(&staging).unwrap();

        let restarted = Arc::new(SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        ));
        assert_eq!(restarted.goal("c1").unwrap().unwrap().tries, 3);
        let usage = reported(&restarted, &Arc::default())
            .report("c1", &goal.generation, |goal| goal.tokens_used += 10)
            .unwrap()
            .unwrap();
        assert_eq!((usage.tries, usage.tokens_used), (3, 10));
        assert_eq!(written_tries(&restarted), 3);
        assert!(owed(&restarted).is_none());
    }

    /// The turn's report is the first write once the store can be written
    /// again: it counts the owed try with its own change, and a message of
    /// the user's reported then counts the tries afresh after it.
    #[test]
    fn a_report_counts_the_owed_try_before_its_own_change() {
        let (_home, store, goal) = store_with("goal-report-owed", |goal| goal.tries = 2);
        let lanes = Arc::default();
        let staging = unwritable(&store);
        line(&store, &goal, &mut 0).unwrap();
        std::fs::remove_dir_all(&staging).unwrap();
        let usage = reported(&store, &lanes)
            .report("c1", &goal.generation, |goal| goal.tokens_used += 10)
            .unwrap()
            .unwrap();
        assert_eq!((usage.tries, usage.tokens_used), (3, 10));
        assert!(owed(&store).is_none());

        // Owed again, and the user writes: the try is counted, then the
        // tries are counted afresh.
        let staging = unwritable(&store);
        line(&store, &goal, &mut 0).unwrap();
        std::fs::remove_dir_all(&staging).unwrap();
        let wrote = reported(&store, &lanes)
            .report("c1", &goal.generation, Goal::user_wrote)
            .unwrap()
            .unwrap();
        assert_eq!(wrote.tries, 0);
        assert!(owed(&store).is_none());
    }

    /// A try owed to an earlier count of tries is never laid over a later
    /// one, even where the later count reached the same number: the user
    /// counted the tries afresh and two lines went since.
    #[test]
    fn an_owed_try_is_not_laid_over_a_later_count_of_the_same_number() {
        let (_home, store, goal) = store_with("goal-owed-recount", |goal| goal.tries = 2);
        let earlier = Owed {
            generation: goal.generation.clone(),
            streak: goal.streak.clone(),
            before: 2,
            after: 3,
            went: true,
        };
        // The tries counted afresh, and two lines since: two again, in a
        // count of its own.
        store
            .edit_goal("c1", |kept| {
                Ok(kept.map(|mut kept| {
                    kept.user_wrote();
                    kept.tries = 2;
                    kept
                }))
            })
            .unwrap();
        let later = store.goal("c1").unwrap().unwrap();
        assert_ne!(later.streak, goal.streak);
        // The earlier count's try, left beside the goals.
        std::fs::write(
            store.path().with_file_name("sessions.json.owed"),
            serde_json::to_string(&HashMap::from([("c1", &earlier)])).unwrap(),
        )
        .unwrap();
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, 2);
        let went = line(&store, &later, &mut 0).unwrap();
        assert_eq!(went.tries, 3);
        assert_eq!(written_tries(&store), 3);
        assert!(owed(&store).is_none());
    }

    /// A goal set again while a try was owed to the setting before keeps
    /// none of it.
    #[test]
    fn an_owed_try_is_not_laid_over_a_goal_set_again() {
        let (_home, store, goal) = store_with("goal-owed-other", |goal| goal.tries = 2);
        let staging = unwritable(&store);
        line(&store, &goal, &mut 0).unwrap();
        std::fs::remove_dir_all(&staging).unwrap();
        let again = Goal::new("ship more", None, GoalEngine::Chord, 5).unwrap();
        store.edit_goal("c1", |_| Ok(Some(again.clone()))).unwrap();
        assert_eq!(store.goal("c1").unwrap().unwrap(), again);
        assert!(owed(&store).is_none());
    }
}
