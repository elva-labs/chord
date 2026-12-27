use super::super::tests::{decide_request, permission_driver, permission_request, update};
use super::*;
use crate::{
    conversation_policy::{Decision, Outcome, Rule},
    review_worker::tests::{pin, Fake},
    reviewer::AskUser,
    scratch::Scratch,
};
use std::sync::{
    mpsc::{channel, Receiver},
    Mutex,
};

struct Bench {
    root: Scratch,
    driver: AcpDriver,
    fake: Arc<Fake>,
    woken: Receiver<Instant>,
    now: Arc<Mutex<Instant>>,
}

fn bench(name: &str, policy: Policy) -> Bench {
    let root = Scratch::new(name);
    let mut driver = permission_driver(&root, Some(policy));
    let fake = Fake::pinned();
    let (wake, woken) = channel();
    driver.review_host(Host::new(fake.clone()), wake, None);
    driver.requested("check the sample");
    let now = Arc::new(Mutex::new(Instant::now()));
    let clock = now.clone();
    driver.now = Box::new(move || *clock.lock().unwrap());
    Bench {
        root,
        driver,
        fake,
        woken,
        now,
    }
}

impl Bench {
    fn command(&self, call: &str, command: &str) -> Value {
        permission_request(json!({
            "toolCallId": call,
            "kind": "execute",
            "rawInput": { "command": command, "cwd": self.root.path() },
        }))
    }

    fn ask(&mut self, id: i64, call: &str, command: &str) -> Reading {
        let params = self.command(call, command);
        let mut out = Reading::default();
        self.driver.permission(json!(id), &params, &mut out);
        out
    }

    fn pass(&self, time: Duration) {
        *self.now.lock().unwrap() += time;
    }

    /// Lets the driver look whenever it is woken, until something comes of
    /// it.
    fn settled(&mut self) -> Reading {
        loop {
            self.woken
                .recv_timeout(Duration::from_secs(30))
                .expect("nothing woke the driver");
            let out = self.driver.later();
            if !out.writes.is_empty() || !out.events.is_empty() {
                return out;
            }
        }
    }
}

fn silent(out: &Reading) {
    assert!(out.writes.is_empty() && out.events.is_empty(), "{out:?}");
}

fn allowed(out: &Reading, id: i64) -> &Decision {
    assert_eq!(
        out.writes,
        [acp_rpc::answer(&json!(id), asks::selected("one"))]
    );
    let [Event::PermissionDecision { decision, .. }] = &out.events[..] else {
        panic!("{out:?}")
    };
    assert_eq!(decision.outcome, Outcome::Allowed);
    decision
}

/// The card a request came to: its key and its reason.
fn card(out: &Reading) -> (String, String) {
    assert!(out.writes.is_empty(), "{out:?}");
    let Some(Event::PermissionAsked {
        request,
        review: Some(review),
        ..
    }) = out.events.last()
    else {
        panic!("{out:?}")
    };
    (request.clone(), review.reason.clone())
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_valid_allow_answers_once_and_says_who_gave_it() {
    let mut bench = bench("review-allow", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    let asked = bench.fake.asked(0);
    assert_eq!(asked["command"], "sample-tool check");
    assert_eq!(asked["cwd"], "project");
    assert_eq!(asked["latest_user_request"], "check the sample");
    assert!(!asked
        .to_string()
        .contains(bench.root.path().to_str().unwrap()));
    bench.pass(Duration::from_millis(640));
    bench.fake.answer(0, "allow", "Checks the sample.");
    let mut out = bench.settled();
    // The row was due by then; it may be told in the same look or before.
    if matches!(out.events[..], [Event::PermissionChecking { .. }]) && out.writes.is_empty() {
        out = bench.settled();
    }
    let decision = allowed(&out, 1);
    assert_eq!((decision.rule, decision.elapsed_ms), (Rule::Unknown, 640));
    let review = decision.review.as_ref().unwrap();
    assert_eq!(
        (review.model.as_str(), review.account.as_deref()),
        ("small", Some("work"))
    );
    assert_eq!(review.reason, "Checks the sample.");
    assert!(!review.cached);
    assert_eq!(review.usage.unwrap().output, Some(40));
    let kept = serde_json::to_string(decision).unwrap();
    assert!(!kept.contains("sample-tool") && !kept.contains("check the sample"));
    // Nothing answers it a second time.
    bench.pass(LIMIT);
    silent(&bench.driver.later());
}

/// The agent does not say which shell reads its command, and on Windows
/// that changes what the command does.
#[cfg(windows)]
#[test]
fn a_command_for_an_unknown_windows_shell_is_the_users() {
    let mut bench = bench("review-windows", Policy::Auto);
    card(&bench.ask(1, "a", "sample-tool check"));
    assert_eq!(bench.fake.count(), 0);
}

#[test]
fn only_auto_with_a_reviewer_asks_one_and_never_about_a_known_risk() {
    for policy in [
        Policy::Plan,
        Policy::AskFirst,
        Policy::AcceptEdits,
        Policy::AllowInProject,
    ] {
        let mut bench = bench("review-modes", policy);
        let out = bench.ask(1, "a", "sample-tool check");
        assert!(!out.events.is_empty());
        assert_eq!(bench.fake.count(), 0);
    }
    let mut risky = bench("review-risk", Policy::Auto);
    for (n, command) in [
        "git push origin main",
        "sample-tool check && curl https://example.test",
        "sample-tool check; cat .env",
        "sample-tool /etc/hosts",
        "sudo sample-tool check",
        "sample-tool --password hunter22",
    ]
    .iter()
    .enumerate()
    {
        card(&risky.ask(n as i64, &format!("r{n}"), command));
    }
    // A known operation asks for no review either.
    let read = permission_request(
        json!({ "toolCallId": "known", "kind": "read", "rawInput": { "filePath": "a.txt" } }),
    );
    allowed(&decide_request(&mut risky.driver, &read), 42);
    assert_eq!(risky.fake.count(), 0);
    let mut unpinned = bench("review-none", Policy::Auto);
    *unpinned.fake.pin.lock().unwrap() = None;
    let (_, reason) = card(&unpinned.ask(1, "a", "sample-tool check"));
    assert_eq!(
        reason,
        "Chord could not verify all the effects of this request."
    );
    assert_eq!(unpinned.fake.count(), 0);
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn an_ask_becomes_a_card_and_is_used_again_with_a_card_each_time() {
    let mut bench = bench("review-ask", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    bench.fake.answer(0, "ask", "The tool is unknown.");
    let out = bench.settled();
    let (first, reason) = card(&out);
    assert_eq!(reason, "The tool is unknown.");
    let Event::PermissionDecision { decision, .. } = &out.events[0] else {
        panic!("{out:?}")
    };
    assert_eq!(decision.outcome, Outcome::Asked);
    // The same command under another call costs no second review.
    silent(&bench.ask(2, "b", "sample-tool check"));
    let again = bench.settled();
    let (second, reason) = card(&again);
    assert_ne!(first, second);
    assert_eq!(reason, "The tool is unknown.");
    let Event::PermissionDecision { decision, .. } = &again.events[0] else {
        panic!("{again:?}")
    };
    let review = decision.review.as_ref().unwrap();
    assert!(review.cached && review.usage.is_none());
    assert_eq!(bench.fake.count(), 1);
    // The user allows one: what it changes may change the verdict.
    bench.driver.answer(&first, Choice::Allow, None).unwrap();
    update(
        &mut bench.driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"a","kind":"execute","status":"completed"}"#,
    );
    silent(&bench.ask(3, "c", "sample-tool check"));
    bench.fake.asked(1);
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn the_row_says_it_is_checked_and_three_seconds_end_the_wait() {
    let mut bench = bench("review-slow", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    bench.fake.asked(0);
    bench.pass(Duration::from_millis(399));
    silent(&bench.driver.later());
    bench.pass(Duration::from_millis(1));
    let out = bench.driver.later();
    assert!(
        matches!(&out.events[..], [Event::PermissionChecking { call }] if call == "a"),
        "{out:?}"
    );
    silent(&bench.driver.later());
    bench.pass(Duration::from_millis(2600));
    let out = bench.driver.later();
    let (request, reason) = card(&out);
    assert!(reason.contains("3 seconds"), "{reason}");
    assert!(out
        .events
        .iter()
        .any(|event| matches!(event, Event::Notice { message, .. } if message.contains("small"))));
    bench.fake.cancelled(0);
    // An answer that comes after all finds nobody, and the card stands.
    bench.fake.answer(0, "allow", "Late.");
    while bench.woken.recv_timeout(Duration::from_millis(50)).is_ok() {
        silent(&bench.driver.later());
    }
    // It is left alone for a while, and its failure was told already.
    let out = bench.ask(2, "b", "sample-tool other");
    assert!(card(&out).1.contains("left alone"), "{out:?}");
    assert_eq!(bench.fake.count(), 1);
    assert!(!out
        .events
        .iter()
        .any(|event| matches!(event, Event::Notice { .. })));
    let line = bench.driver.answer(&request, Choice::Allow, None).unwrap();
    assert_eq!(line, acp_rpc::answer(&json!(1), asks::selected("one")));
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_failed_reviewer_is_kept_and_no_other_is_tried() {
    let mut bench = bench("review-failed", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    bench
        .fake
        .reply(0, Err(AskUser::from("reviewer is not signed in")));
    let out = bench.settled();
    let (_, reason) = card(&out);
    assert_eq!(
        reason,
        "The reviewer could not answer: reviewer is not signed in."
    );
    assert_eq!(bench.fake.count(), 1);
    assert_eq!(*bench.fake.pin.lock().unwrap(), Some(pin("work")));
    // A failure is no verdict to use again, once its pause is over.
    bench.pass(Duration::from_secs(29));
    card(&bench.ask(2, "b", "sample-tool check"));
    assert_eq!(bench.fake.count(), 1);
    bench.pass(Duration::from_secs(1));
    silent(&bench.ask(3, "c", "sample-tool check"));
    bench.fake.asked(1);
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_reviewer_that_became_another_meanwhile_gives_no_verdict() {
    let mut bench = bench("review-moved", Policy::Auto);
    for n in 0..2 {
        silent(&bench.ask(n, &format!("call{n}"), "sample-tool check"));
        bench.fake.asked(n as usize);
        // Its key, its login or its settings changed under the same pin.
        *bench.fake.standing.lock().unwrap() = format!("another{n}");
        bench.fake.answer(n as usize, "allow", "Fine.");
        let out = bench.settled();
        assert!(card(&out).1.contains("changed"), "{out:?}");
        // That is no failure of the reviewer's.
        assert_eq!(out.events.len(), 1, "{out:?}");
    }
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_verdict_is_too_late_once_acting_on_it_took_the_rest_of_the_time() {
    let mut late = 0;
    for turn in 1.. {
        let mut bench = bench(&format!("review-late-{turn}"), Policy::Auto);
        silent(&bench.ask(1, "a", "sample-tool check"));
        bench.fake.asked(0);
        let deadline = bench.driver.waiting[0].deadline;
        bench.fake.answer(0, "allow", "Fine.");
        // The time is up as the clock is read for the `turn`th time.
        let reads = Arc::new(Mutex::new((0, deadline)));
        let (seen, start) = (reads.clone(), *bench.now.lock().unwrap());
        bench.driver.now = Box::new(move || {
            let mut seen = seen.lock().unwrap();
            seen.0 += 1;
            seen.1 = if seen.0 >= turn { deadline } else { start };
            seen.1
        });
        let out = bench.settled();
        let (count, last) = *reads.lock().unwrap();
        if out.writes.is_empty() {
            card(&out);
            late += 1;
        } else {
            allowed(&out, 1);
            assert!(last < deadline, "allowed late, at look {count}");
        }
        if count < turn {
            break;
        }
    }
    assert!(late >= 3, "{late}");
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn the_time_a_review_has_runs_from_the_request() {
    let mut bench = bench("review-began", Policy::Auto);
    // A clock that moves as it is read stands for slow work on the way.
    let clock = bench.now.clone();
    bench.driver.now = Box::new(move || {
        let mut now = clock.lock().unwrap();
        *now += Duration::from_millis(100);
        *now
    });
    let before = *bench.now.lock().unwrap();
    silent(&bench.ask(1, "a", "sample-tool check"));
    let took = *bench.now.lock().unwrap() - before;
    assert!(took >= Duration::from_millis(200));
    let waiting = &bench.driver.waiting[0];
    assert_eq!(
        waiting.deadline,
        before + Duration::from_millis(100) + LIMIT
    );
    let WaitFor::Review(running, _) = &waiting.reason else {
        panic!("not under review")
    };
    assert!(running.given < LIMIT);
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn stopping_or_withdrawing_cancels_the_review_and_the_request() {
    for how in ["stop", "withdraw", "end", "reject", "close"] {
        let mut bench = bench("review-stop", Policy::Auto);
        silent(&bench.ask(1, "a", "sample-tool check"));
        bench.fake.asked(0);
        let writes =
            match how {
                "stop" => bench.driver.interrupt(),
                "close" => bench.driver.closing(),
                "withdraw" => bench
                    .driver
                    .read(
                        r#"{"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":1}}"#,
                    )
                    .writes,
                "end" => {
                    bench
                        .driver
                        .read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#)
                        .writes
                }
                // Turned down before the turn's first update.
                _ => {
                    bench
                        .driver
                        .read(r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"no"},"id":3}"#)
                        .writes
                }
            };
        let cancelled = acp_rpc::answer(&json!(1), asks::cancelled());
        assert_eq!(
            writes.iter().filter(|line| **line == cancelled).count(),
            1,
            "{how}: {writes:?}"
        );
        bench.fake.cancelled(0);
        bench.pass(LIMIT);
        let out = bench.driver.later();
        assert!(out.writes.is_empty(), "{how}: {out:?}");
    }
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_mode_change_judges_the_request_by_the_new_mode() {
    for (policy, option) in [(Policy::Plan, Some("no")), (Policy::AskFirst, None)] {
        let mut bench = bench("review-mode", Policy::Auto);
        silent(&bench.ask(1, "a", "sample-tool check"));
        bench.fake.asked(0);
        bench.driver.control(&Control::SetPolicy(policy)).unwrap();
        // An answer already on its way is of the old mode.
        bench.fake.answer(0, "allow", "Fine.");
        let out = bench.settled();
        match option {
            Some(option) => assert_eq!(
                out.writes,
                [acp_rpc::answer(&json!(1), asks::selected(option))]
            ),
            None => {
                card(&out);
            }
        }
        assert_eq!(bench.fake.count(), 1);
    }
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn steering_asks_again_with_the_new_words() {
    let mut bench = bench("review-steer", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    bench.fake.asked(0);
    bench.driver.requested("leave the sample alone");
    bench.fake.cancelled(0);
    // Woken by the message, the driver starts a second review.
    while bench.fake.count() < 2 {
        let _ = bench.woken.recv_timeout(Duration::from_millis(10));
        silent(&bench.driver.later());
    }
    assert_eq!(
        bench.fake.asked(1)["latest_user_request"],
        "leave the sample alone"
    );
    bench.fake.answer(1, "ask", "The user stopped this.");
    assert_eq!(card(&bench.settled()).1, "The user stopped this.");
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_second_request_is_the_users_while_one_is_reviewed() {
    let mut bench = bench("review-two", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    let (request, _) = card(&bench.ask(2, "b", "sample-tool other"));
    assert_eq!(bench.fake.asked(0)["command"], "sample-tool check");
    // The user's answer to one has the other judged afresh. The command
    // allowed here may still run, so the other is the user's too.
    bench.driver.answer(&request, Choice::Allow, None).unwrap();
    bench.fake.cancelled(0);
    let out = bench.settled();
    assert!(card(&out).1.contains("Another tool"), "{out:?}");
    assert_eq!(bench.fake.count(), 1);
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_changed_file_input_or_pin_voids_an_allow() {
    for change in ["file", "input", "pin", "finished"] {
        let mut bench = bench("review-drift", Policy::Auto);
        std::fs::write(bench.root.path().join("tool"), "one").unwrap();
        let announced = json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "a",
            "kind": "execute",
            "status": "in_progress",
            "rawInput": { "command": "./tool check", "cwd": bench.root.path() },
        });
        update(&mut bench.driver, &announced.to_string());
        silent(&bench.ask(1, "a", "./tool check"));
        bench.fake.asked(0);
        match change {
            "file" => std::fs::write(bench.root.path().join("tool"), "another").unwrap(),
            "pin" => *bench.fake.pin.lock().unwrap() = Some(pin("personal")),
            "finished" => {
                let out = update(
                    &mut bench.driver,
                    r#"{"sessionUpdate":"tool_call_update","toolCallId":"a","status":"failed"}"#,
                );
                assert_eq!(out.writes, [acp_rpc::answer(&json!(1), asks::cancelled())]);
                continue;
            }
            _ => {
                let changed = json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "a",
                    "rawInput": { "command": "./tool wipe", "cwd": bench.root.path() },
                });
                card(&update(&mut bench.driver, &changed.to_string()));
                continue;
            }
        }
        bench.fake.answer(0, "allow", "Fine.");
        let out = bench.settled();
        assert!(card(&out).1.contains("changed"), "{change}: {out:?}");
    }
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_hold_that_came_meanwhile_refuses_a_reviewed_command() {
    let mut bench = bench("review-hold", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    bench.fake.asked(0);
    let home = super::super::tests::run_held("review-hold-home");
    bench.driver.run = Some((home.to_path_buf(), "lead".into()));
    bench.fake.answer(0, "allow", "Fine.");
    let out = bench.settled();
    assert_eq!(
        out.writes,
        [acp_rpc::answer(&json!(1), asks::selected("no"))]
    );
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_command_without_the_users_words_is_not_sent() {
    let root = Scratch::new("review-words");
    let mut driver = permission_driver(&root, Some(Policy::Auto));
    let fake = Fake::pinned();
    let (wake, _woken) = channel();
    driver.review_host(Host::new(fake.clone()), wake, None);
    let params = permission_request(json!({
        "toolCallId": "a",
        "kind": "execute",
        "rawInput": { "command": "sample-tool check", "cwd": root.path() },
    }));
    let (_, reason) = card(&decide_request(&mut driver, &params));
    assert!(reason.contains("no request of yours"), "{reason}");
    assert_eq!(fake.count(), 0);
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn nothing_the_rules_expanded_leaves_the_machine() {
    let mut bench = bench("review-sentinel", Policy::Auto);
    let root = bench.root.path().to_path_buf();
    std::fs::write(
        root.join("package.json"),
        r#"{"scripts":{"test":"SENTINEL-tool --SENTINEL-flag && cat SENTINEL-file"}}"#,
    )
    .unwrap();
    std::fs::write(root.join("SENTINEL-value"), "SENTINEL").unwrap();
    std::fs::write(root.join("script.js"), "SENTINEL").unwrap();
    bench
        .driver
        .environment
        .insert("SAMPLE".into(), "SENTINEL-value".into());
    let mut sent = 0;
    for (n, command) in [
        "npm test",
        "sample-tool $SAMPLE",
        "sample-tool --file=\"$SAMPLE\"",
        "sample-tool check; cat $SAMPLE",
        "node script.js \"$SAMPLE\"",
    ]
    .iter()
    .enumerate()
    {
        bench.ask(n as i64, &format!("c{n}"), command);
        // One the user is asked about at once is not sent at all.
        if bench.driver.waiting.is_empty() {
            continue;
        }
        let asked = bench.fake.asked(sent);
        sent += 1;
        assert_eq!(asked["command"], *command);
        assert!(!asked["unresolved"].as_array().unwrap().is_empty());
        assert!(!asked.to_string().contains("SENTINEL"), "{asked}");
        bench
            .driver
            .withdrawn(&json!({ "requestId": n }), &mut Reading::default());
    }
    assert!(sent > 1, "{sent}");
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn a_review_ends_with_a_turn_that_never_began_and_never_reaches_the_next() {
    let mut bench = bench("review-rejected", Policy::Auto);
    silent(&bench.ask(1, "a", "sample-tool check"));
    bench.fake.asked(0);
    // One that outlived its turn is of no use to the next.
    let left = bench.driver.waiting.pop().unwrap();
    bench
        .driver
        .read(r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"no"},"id":3}"#);
    bench.driver.message("n", "again", &[]).unwrap();
    bench.driver.waiting.push(left);
    bench.fake.answer(0, "allow", "Fine.");
    let out = bench.settled();
    assert_eq!(out.writes, [acp_rpc::answer(&json!(1), asks::cancelled())]);
}

/// What is said of a call by an update that names no session.
fn unnamed(bench: &mut Bench, update: Value) -> Reading {
    let line =
        json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": update } });
    bench.driver.read(&line.to_string())
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn an_update_without_a_session_withdraws_what_it_casts_doubt_on() {
    let cancelled = acp_rpc::answer(&json!(1), asks::cancelled());
    for (update, withdrawn) in [
        (json!({ "status": "completed" }), true),
        (json!({ "rawInput": { "command": "other" } }), true),
        (json!({ "rawInput": { "timeout": 1 } }), true),
        (json!({ "status": "in_progress" }), false),
        (json!({ "toolCallId": "b", "status": "completed" }), false),
    ] {
        let mut bench = bench("review-unnamed", Policy::Auto);
        silent(&bench.ask(1, "a", "sample-tool check"));
        bench.fake.asked(0);
        let mut said = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a" });
        for (key, value) in update.as_object().unwrap() {
            said[key] = value.clone();
        }
        let out = unnamed(&mut bench, said);
        assert_eq!(out.writes.contains(&cancelled), withdrawn, "{update}");
        if withdrawn {
            bench.fake.cancelled(0);
        } else {
            bench.fake.answer(0, "allow", "Fine.");
            allowed(&bench.settled(), 1);
        }
    }
    // The same holds of a request that waits for its input.
    let mut bench = bench("review-unnamed-input", Policy::Auto);
    bench.driver.read(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s", "update": { "sessionUpdate": "tool_call", "toolCallId": "a", "kind": "execute", "status": "pending", "rawInput": { "command": "sample-tool check" } } } }).to_string());
    let params = permission_request(
        json!({ "toolCallId": "a", "kind": "execute", "rawInput": { "command": "sample-tool check" } }),
    );
    let mut out = Reading::default();
    bench.driver.permission(json!(1), &params, &mut out);
    assert!(out.writes.is_empty() && out.events.is_empty(), "{out:?}");
    let out = unnamed(
        &mut bench,
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "rawInput": { "command": "other" } }),
    );
    assert_eq!(out.writes, [cancelled]);
}

#[test]
#[cfg_attr(windows, ignore = "Windows shell unknown, the user is asked")]
fn the_row_stops_saying_it_is_checked_however_the_review_ends() {
    for how in ["stop", "withdraw", "unnamed", "end", "reject"] {
        let mut bench = bench("review-row", Policy::Auto);
        silent(&bench.ask(1, "a", "sample-tool check"));
        bench.fake.asked(0);
        bench.pass(SHOW_AFTER);
        let shown = bench.driver.later();
        assert!(matches!(
            shown.events[..],
            [Event::PermissionChecking { .. }]
        ));
        let out = match how {
            "stop" => {
                bench.driver.interrupt();
                bench.settled()
            }
            "withdraw" => bench
                .driver
                .read(r#"{"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":1}}"#),
            "unnamed" => unnamed(
                &mut bench,
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "status": "failed" }),
            ),
            "end" => bench
                .driver
                .read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#),
            _ => bench
                .driver
                .read(r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"no"},"id":3}"#),
        };
        let ends = |out: &Reading| {
            let checked =
                |event: &&Event| matches!(event, Event::PermissionChecked { call } if call == "a");
            out.events.iter().filter(checked).count()
        };
        assert_eq!(ends(&out), 1, "{how}: {out:?}");
        assert_eq!(ends(&bench.driver.later()), 0, "{how}");
    }
}

#[test]
fn an_outage_keeps_its_notice_id_across_reads_and_recovery_gets_a_new_one() {
    let notice = reviewer_outage();
    let first = serde_json::to_value(&notice).unwrap();
    assert_eq!(first["type"], "notice");
    assert!(first["reviewerOutage"].is_string());
    assert!(first["message"]
        .as_str()
        .unwrap()
        .contains("Chord asks you"));
    assert_eq!(first, serde_json::to_value(&notice).unwrap());
    let next = serde_json::to_value(reviewer_outage()).unwrap();
    assert_ne!(first["reviewerOutage"], next["reviewerOutage"]);
    let plain = Event::Notice {
        level: NoticeLevel::Warning,
        message: first["message"].as_str().unwrap().into(),
        reviewer_outage: None,
    };
    assert!(serde_json::to_value(plain)
        .unwrap()
        .get("reviewerOutage")
        .is_none());
}
