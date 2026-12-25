use std::collections::HashMap;

use super::*;
use crate::account_api::fake::machine::id;
use crate::scratch::Scratch;

const NOW: u64 = 1_764_316_800_000;

fn one(running: bool, state_at: Option<u64>) -> Elsewhere {
    Elsewhere {
        token: "t".into(),
        project: "0".repeat(32),
        title: Some("Storage meter".into()),
        harness: Some("claude".into()),
        harness_account: None,
        conversation: Some("source-conversation".into()),
        started: None,
        last_turn: None,
        home: id(3),
        running,
        state_at,
        work: None,
        work_at: None,
        worktree: None,
        snapshot: None,
        snapshot_removed: false,
        work_since: None,
        notes: NotesHere::default(),
        starter: None,
        copy: None,
    }
}

/// A listing taken at `NOW` by this machine's clock, while the account's
/// clock read `NOW + skew_ms`, that saw machine 3 `secs_ago` before then.
fn listed(secs_ago: u64, skew_ms: i64) -> Machines {
    let account = (NOW as i64 + skew_ms) as u64;
    Machines {
        at: Some(NOW),
        seen: [(id(3), account / 1000 - secs_ago)].into_iter().collect(),
        clock: Some((account, NOW)),
        ..Machines::default()
    }
}

fn seen(secs_ago: u64) -> Machines {
    listed(secs_ago, 0)
}

#[test]
fn a_running_turn_reads_as_running_while_its_machine_was_seen_lately() {
    let labels: HashMap<Id, String> = [(id(3), "Mac mini".to_string())].into_iter().collect();
    let (shown, flip) = view(one(true, Some(NOW - 3_600_000)), &labels, &seen(60), NOW);
    assert_eq!(shown.turn, TurnThere::Running);
    assert_eq!(shown.machine.as_deref(), Some("Mac mini"));
    assert_eq!(shown.machine_id, id(3).to_string());
    assert_eq!(flip, Some(NOW + (SEEN_MARGIN_SECS - 60) * 1000));
}

#[test]
fn a_running_turn_whose_machine_was_not_seen_since_reads_as_cut_off_at_its_last_sighting() {
    let (shown, flip) = view(
        one(true, Some(NOW - 3_600_000)),
        &HashMap::new(),
        &seen(SEEN_MARGIN_SECS + 60),
        NOW,
    );
    assert_eq!(shown.turn, TurnThere::CutOff);
    assert_eq!(shown.machine, None);
    assert_eq!(flip, None);
    assert_eq!(shown.turn_at, Some(NOW - (SEEN_MARGIN_SECS + 60) * 1000));
}

#[test]
fn the_account_clock_decides_whatever_this_machines_clock_says() {
    // This machine's clock is 15 minutes behind the account's: the other
    // machine seen 13 minutes ago by the account's clock is cut off.
    let slow = view(
        one(true, None),
        &HashMap::new(),
        &listed(13 * 60, 15 * 60_000),
        NOW,
    )
    .0;
    assert_eq!(slow.turn, TurnThere::CutOff);
    // And 15 minutes ahead: one seen a minute ago still runs.
    let fast = view(
        one(true, None),
        &HashMap::new(),
        &listed(60, -15 * 60_000),
        NOW,
    )
    .0;
    assert_eq!(fast.turn, TurnThere::Running);
    // Time passing since the listing counts.
    let later = view(
        one(true, None),
        &HashMap::new(),
        &listed(60, 15 * 60_000),
        NOW + SEEN_MARGIN_SECS * 1000,
    )
    .0;
    assert_eq!(later.turn, TurnThere::CutOff);
}

#[test]
fn with_no_listing_the_time_the_turn_started_stands_for_when_it_was_seen() {
    let fresh = view(
        one(true, Some(NOW - 60_000)),
        &HashMap::new(),
        &Machines::default(),
        NOW,
    )
    .0;
    assert_eq!(fresh.turn, TurnThere::Running);
    let old = view(
        one(true, Some(NOW - SEEN_MARGIN_SECS * 1000 - 1)),
        &HashMap::new(),
        &Machines::default(),
        NOW,
    )
    .0;
    assert_eq!(old.turn, TurnThere::CutOff);
    let idle = view(one(false, None), &HashMap::new(), &seen(5), NOW).0;
    assert_eq!(idle.turn, TurnThere::Idle);
}

#[test]
fn a_worktree_is_named_by_its_path_from_the_project_root() {
    let project = Scratch::new("elsewhere-worktree");
    let inside = project.join(".claude/worktrees/review");
    std::fs::create_dir_all(&inside).unwrap();
    assert_eq!(worktree_of(&project, &project), None);
    assert_eq!(
        worktree_of(&project, &inside).as_deref(),
        Some(".claude/worktrees/review")
    );
    let outside = Scratch::new("elsewhere-outside");
    let name = outside.file_name().unwrap().to_string_lossy().to_string();
    assert_eq!(worktree_of(&project, &outside), Some(name));
}

#[test]
fn the_briefing_names_the_machine_and_lists_what_reached_the_account() {
    let held = NotesHere {
        brief: Some(BriefLine {
            text: "The storage meter".into(),
            at: 1_764_316_800,
        }),
        notes: vec![NoteLine {
            id: 4,
            title: "Meter drawn".into(),
            summary: "It reads the size from the sync status.".into(),
            at: 1_764_316_800,
        }],
        items: vec![ItemLine {
            id: 2,
            text: "Full state and text".into(),
            at: 1_764_316_800,
        }],
    };
    let notes = briefing_notes(&held).unwrap();
    let text = crate::going_on::elsewhere_briefing("Mac\nmini", &notes);
    let text = crate::going_on::text_with_source(&text, "source-conversation");
    assert!(text.contains("Earlier conversation id: \"source-conversation\"."));
    assert!(text.contains("ran on Mac mini"), "{text}");
    assert!(text.contains(crate::going_on::OWED_ELSEWHERE), "{text}");
    assert!(!text.contains("close them by number"), "{text}");
    assert!(text.contains("> The storage meter"), "{text}");
    assert!(text.contains("Meter drawn"), "{text}");
    assert!(text.contains("Full state and text"), "{text}");
    assert!(text.ends_with(crate::going_on::END), "{text}");

    // With no notes there is nothing to go on from.
    assert_eq!(briefing_notes(&NotesHere::default()), None);
}

#[test]
fn a_machine_the_listing_does_not_hold_is_not_known() {
    assert!(known(&Machines::default(), &id(3)));
    assert!(known(&seen(60), &id(3)));
    assert!(!known(&seen(60), &id(4)));
}

fn row(token: &str, running: bool) -> SessionRow {
    SessionRow {
        token: token.into(),
        project: "/p".into(),
        title: None,
        harness: "claude".into(),
        conversation: None,
        harness_account: None,
        started: None,
        last_turn: None,
        running,
        cwd: None,
        starter: None,
        detached: None,
    }
}

#[test]
fn what_a_session_waits_for_stays_out_of_the_synced_record_and_of_any_log() {
    let held: crate::sessions_held::HeldRow = serde_json::from_value(serde_json::json!({
        "token": "t", "project": "/p", "title": "Fix it", "harness": "claude",
        "conversation": "c", "harnessAccount": null, "started": 1, "lastTurn": 2,
        "running": true, "cwd": null, "waits": "permission",
        "waitsFor": "Wants to run deploy --token hunter2"
    }))
    .unwrap();
    assert!(serde_json::to_string(&held).unwrap().contains("hunter2"));
    let synced = SessionRow::from(&held);
    assert_eq!(synced.title.as_deref(), Some("Fix it"));
    // The row the record is written from shows every field it has.
    assert!(!format!("{synced:?}").contains("hunter2"));
    let changes = crate::sessions_held::Changes {
        rows: vec![held],
        gone: vec![],
    };
    assert!(!format!("{changes:?}").contains("hunter2"));
}

#[test]
fn only_explicit_session_removals_reach_reconnecting_phones() {
    let mut held = Held::default();
    held.report(vec![row("a", false)], NOW);
    held.report(vec![], NOW);
    assert!(held.removed.is_empty());
    held.forget(vec!["a".into()], NOW);
    assert_eq!(held.removed, ["a"]);
    held.report(vec![row("a", false)], NOW);
    assert!(held.removed.is_empty());
}

#[test]
fn rows_that_changed_are_written_once_they_settle() {
    // A pass just ended, so only the change makes one due.
    let mut held = Held {
        written_at: Some(NOW - 1),
        ..Default::default()
    };
    assert!(held.report(vec![row("a", false)], NOW));
    assert!(!held.report(vec![row("a", false)], NOW + 10));
    assert!(held.start(NOW + SETTLE_MS - 1, true).is_none());
    // What is due waits while the Sessions switch is off.
    assert!(held.start(NOW + SETTLE_MS, false).is_none());
    let pass = held.start(NOW + SETTLE_MS, true).unwrap();
    assert!(pass.fresh);
    assert!(pass.ended.is_empty());
    // A pass under way starts no other.
    assert!(held.report(vec![row("a", false), row("b", false)], NOW + SETTLE_MS));
    assert!(held.start(NOW + 2 * SETTLE_MS, true).is_none());
    held.finish(NOW + 2 * SETTLE_MS, BTreeMap::new());
    assert!(held.start(NOW + 2 * SETTLE_MS, true).is_some());
}

#[test]
fn a_turn_that_ended_or_a_session_that_left_mid_turn_is_written_at_once() {
    let mut held = Held::default();
    held.report(vec![row("a", true), row("b", true), row("c", false)], NOW);
    held.start(NOW + SETTLE_MS, true).unwrap();
    held.finish(NOW + SETTLE_MS, BTreeMap::new());
    // a ended its turn, b left the window while running, c left idle.
    held.report(vec![row("a", false)], NOW + 5_000);
    let pass = held.start(NOW + 5_000, true).unwrap();
    assert_eq!(pass.ended, vec!["a".to_string(), "b".to_string()]);
    assert!(held.ended.is_empty());
}

#[test]
fn held_rows_are_written_again_a_while_after_the_last_pass_ended() {
    let mut held = Held::default();
    held.report(vec![row("a", false)], NOW);
    held.start(NOW + SETTLE_MS, true).unwrap();
    let ended = NOW + SETTLE_MS + 30_000;
    held.finish(ended, BTreeMap::new());
    assert!(held.start(ended + WORK_EVERY_MS - 1, true).is_none());
    // Not while the Sessions switch is off.
    assert!(held.start(ended + WORK_EVERY_MS, false).is_none());
    let pass = held.start(ended + WORK_EVERY_MS, true).unwrap();
    assert!(!pass.fresh);
    held.finish(ended + WORK_EVERY_MS, BTreeMap::new());
    // Nor with no rows.
    held.report(Vec::new(), ended + WORK_EVERY_MS);
    held.start(ended + WORK_EVERY_MS + SETTLE_MS, true).unwrap();
    held.finish(ended + WORK_EVERY_MS + SETTLE_MS, BTreeMap::new());
    assert!(held.start(ended + 3 * WORK_EVERY_MS, true).is_none());
}

#[test]
fn a_checkout_whose_git_files_did_not_move_is_read_from_the_last_pass_on_the_timer() {
    let dir = Scratch::new("elsewhere-read-cache");
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .args(args)
            .current_dir(&*dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(done.status.success());
    };
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "-c",
        "user.email=t@e.com",
        "-c",
        "user.name=T",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "one",
    ]);
    let mut read = BTreeMap::new();
    let first = read_work(&dir, &mut read, true, NOW).unwrap();
    assert_eq!(first.changed.count, 0);
    std::fs::write(dir.join("new.txt"), "x").unwrap();
    // On the timer, within the full read's time, the last read stands.
    assert_eq!(
        read_work(&dir, &mut read, true, NOW + 1_000),
        Some(first.clone())
    );
    // A pass for rows that changed, or one past the full read's time, reads.
    assert_eq!(
        read_work(&dir, &mut read, false, NOW + 1_000)
            .unwrap()
            .changed
            .count,
        1
    );
    std::fs::remove_file(dir.join("new.txt")).unwrap();
    assert_eq!(
        read_work(&dir, &mut read, true, NOW + 1_000 + FULL_READ_EVERY_MS)
            .unwrap()
            .changed
            .count,
        0
    );
}

#[test]
fn a_turn_that_ended_and_runs_again_before_the_pass_is_not_written_as_ended() {
    let mut held = Held::default();
    held.report(vec![row("a", true), row("b", true)], NOW);
    held.start(NOW + SETTLE_MS, true).unwrap();
    // A slow pass is still writing when a's turn ends and starts again.
    held.report(vec![row("a", false), row("b", false)], NOW + 3_000);
    held.report(vec![row("a", true), row("b", false)], NOW + 3_500);
    assert_eq!(held.ended, vec!["b".to_string()]);
    held.finish(NOW + 4_000, BTreeMap::new());
    let pass = held.start(NOW + 4_000, true).unwrap();
    assert_eq!(pass.ended, vec!["b".to_string()]);
}

#[test]
fn a_session_archived_or_pruned_off_the_list_is_forgotten_by_the_next_pass_and_not_written() {
    let mut held = Held::default();
    held.report(vec![row("a", true), row("b", false)], NOW);
    held.start(NOW + SETTLE_MS, true).unwrap();
    held.finish(NOW + SETTLE_MS, BTreeMap::new());
    held.forget(vec!["a".to_string()], NOW + 5_000);
    // The window's rows still hold it for a moment; the pass leaves it out.
    held.report(vec![row("a", false), row("b", false)], NOW + 5_000);
    let pass = held.start(NOW + 5_000, true).unwrap();
    assert_eq!(pass.forget, vec!["a".to_string()]);
    assert!(pass.ended.is_empty());
    assert_eq!(
        pass.rows
            .iter()
            .map(|row| row.token.as_str())
            .collect::<Vec<_>>(),
        vec!["b"]
    );
    held.finish(NOW + 6_000, BTreeMap::new());
    assert!(held.forget.is_empty());
}

#[test]
fn a_session_the_window_holds_again_is_not_forgotten() {
    let mut held = Held::default();
    held.report(vec![row("a", false), row("b", false)], NOW);
    held.forget(vec!["a".into(), "b".into()], NOW);
    held.report(vec![], NOW + 1);
    held.report(vec![row("a", false)], NOW + 2);
    let pass = held.start(NOW + SETTLE_MS + 2, true).unwrap();
    assert_eq!(pass.forget, ["b"]);
    assert_eq!(pass.rows.len(), 1);

    // Nor where it comes back while a pass that could not forget it runs.
    held.report(vec![row("a", false), row("b", false)], NOW + 5_000);
    held.forget_later(vec!["b".into()]);
    held.finish(NOW + 6_000, BTreeMap::new());
    assert!(held.forget.is_empty());
}

#[test]
fn the_window_closing_holds_no_rows_and_ends_the_turns_it_showed() {
    let mut held = Held::default();
    held.report(vec![row("a", true)], NOW);
    held.start(NOW + SETTLE_MS, true).unwrap();
    held.finish(NOW + SETTLE_MS, BTreeMap::new());
    held.report(Vec::new(), NOW + 9_000);
    let pass = held.start(NOW + 9_000, true).unwrap();
    assert_eq!(pass.ended, vec!["a".to_string()]);
    held.finish(NOW + 9_000, BTreeMap::new());
    assert!(held.start(NOW + 9_000 + 2 * WORK_EVERY_MS, true).is_none());
}

#[test]
fn sync_excludes_only_the_chat_folder() {
    use crate::events::testing::Recorder;
    let home = Scratch::new("sync-chats");
    let settings = Arc::new(crate::settings::Store::new(
        &home,
        Arc::new(Recorder::default()),
    ));
    let here = super::super::AccountHere::new(&home, settings, None, Arc::new(Recorder::default()));
    let mut chat = row("private", true);
    chat.project = crate::chats::path(&home).to_string_lossy().into_owned();
    let mut child = row("review", true);
    child.project = home.join("work/chats").to_string_lossy().into_owned();
    child.starter = Some(chat.token.clone());
    here.sessions_here(vec![chat, child]).unwrap();
    let slot = here.inner().slot();
    assert_eq!(slot.held.rows.len(), 1);
    assert_eq!(slot.held.rows[0].token, "review");
}

#[test]
fn a_pass_that_panics_still_ends_and_keeps_what_it_read() {
    use crate::events::testing::Recorder;
    let home = Scratch::new("elsewhere-panic");
    let settings = Arc::new(crate::settings::Store::new(
        &home,
        Arc::new(Recorder::default()),
    ));
    let here = super::super::AccountHere::new(&home, settings, None, Arc::new(Recorder::default()));
    let inner = Arc::clone(here.inner());
    inner.slot().held.report(vec![row("a", false)], 0);
    let pass = inner.slot().held.start(SETTLE_MS, true).unwrap();
    assert!(inner.slot().held.writing);
    let mut read = pass.read;
    read.insert(
        PathBuf::from("/c"),
        Read {
            at: 1,
            fingerprint: None,
            state: None,
        },
    );
    let owner = Arc::clone(&inner);
    let ended = std::thread::spawn(move || {
        let _writing = Writing { inner: owner, read };
        panic!("git failed under the pass");
    })
    .join();
    assert!(ended.is_err());
    let slot = inner.slot();
    assert!(!slot.held.writing);
    assert!(slot.held.written_at.is_some());
    assert!(slot.held.read.contains_key(Path::new("/c")));
}

#[test]
fn a_turn_due_to_read_as_cut_off_waits_for_a_listing_taken_after_it_was_due() {
    use crate::events::testing::Recorder;
    let home = Scratch::new("elsewhere-turn-due");
    let settings = Arc::new(crate::settings::Store::new(
        &home,
        Arc::new(Recorder::default()),
    ));
    let here = super::super::AccountHere::new(&home, settings, None, Arc::new(Recorder::default()));
    let inner = Arc::clone(here.inner());
    let now = inner.time.now();
    // Listed a minute before the flip: too old to say the machine is gone.
    {
        let mut slot = inner.slot();
        slot.machines.at = Some(now - 60_000);
        slot.machines.flip_at = Some(now - 1);
    }
    assert!(!inner.turn_due());
    assert!(inner.slot().machines.wanted);
    // A listing at or after the flip builds the overview again.
    {
        let mut slot = inner.slot();
        slot.machines.wanted = false;
        slot.machines.at = Some(now);
        slot.machines.flip_at = Some(now - 1);
    }
    assert!(inner.turn_due());
    assert!(inner.slot().machines.flip_at.is_none());
}
