//! Reading the last copy of another machine's session, published as
//! machine a publishes one.

use super::*;
use crate::account_here::{LastCopy, NoCopy};

const CLAUDE: &str = "claude-code";
const SESSION: &str = "11111111-2222-4333-8444-555555555555";

impl Two {
    /// Publishes a conversation of Claude Code's held on machine a, whose
    /// last message has an image, under `handle` or the one it has.
    fn publish_claude(&self, handle: Option<Conversation>) {
        let a_repo = dunce::canonicalize(&self.a_repo).unwrap();
        let folder = a_repo.join("src");
        let home = self._a_home.join("claude");
        let dir = crate::claude_records::directory_for(&home, &folder);
        fs::create_dir_all(&dir).unwrap();
        let line = |uuid: &str, parent: Option<&str>, content: serde_json::Value| {
            json!({
                "type": "user", "uuid": uuid, "parentUuid": parent, "sessionId": SESSION,
                "cwd": folder.to_string_lossy(), "timestamp": "2026-12-23T14:20:00.000Z",
                "message": { "role": "user", "content": content },
            })
            .to_string()
        };
        let text = format!(
            "{}\n{}\n",
            line("a1", None, json!("Show today's tide times")),
            line(
                "a2",
                Some("a1"),
                json!([
                    { "type": "text", "text": "Like this" },
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo=" } },
                ])
            ),
        );
        fs::write(dir.join(format!("{SESSION}.jsonl")), text).unwrap();
        let vars = std::collections::HashMap::new();
        let ctx = CarryCtx {
            account_dir: &home,
            state_dir: &self._a_home,
            vars: &vars,
        };
        let claude = crate::adapter::ClaudeCode;
        let conversation = claude.conversation(&ctx, SESSION, &folder).unwrap();
        let taken = claude.take_out(&ctx, &conversation).unwrap();
        self.publish_as(
            false,
            CLAUDE,
            SESSION,
            &taken,
            &handle.unwrap_or(conversation),
            &Version::new("2.1.0"),
        );
    }

    fn copy(&self, id: &str) -> LastCopy {
        let page = self.here.last_copy_page();
        self.here.last_copy(id, TOKEN, Some(&self.repo), page)
    }

    fn no_copy(&self) -> NoCopy {
        match self.copy("one") {
            LastCopy::None { why, .. } => why,
            here => panic!("{here:?}"),
        }
    }
}

#[test]
fn the_last_copy_reads_as_a_history_and_the_session_stays_where_it_is() {
    let two = Two::new("copy-reads");
    two.publish_claude(None);
    let listed = two.here.inner().elsewhere().remove(0);
    let written = two.server.state().records.clone();
    let LastCopy::Here {
        agent,
        project,
        cwd,
        session,
        config_dir,
        head,
        at,
    } = two.copy("one")
    else {
        panic!("no copy");
    };
    let repo = dunce::canonicalize(&two.repo).unwrap();
    assert_eq!(agent, CLAUDE);
    assert_eq!(Path::new(&project), repo);
    // The folder it ran in there is the one of the project here.
    assert_eq!(Path::new(&cwd), repo.join("src"));
    let shown = listed.copy.unwrap();
    assert_eq!((shown.head, Some(shown.at)), (head, at));
    assert_eq!(at, Some(T0 + 200));

    let config = PathBuf::from(&config_dir);
    let core = crate::api::Core::at_home_with_registry(
        Arc::new(Recorder::default()),
        Some(two._a_home.join("reader")),
        crate::adapter::Registry::default(),
    );
    let history = core
        .integrated_history_apart(
            &agent,
            Path::new(&project),
            Some(Path::new(&cwd)),
            &session,
            Some(&config_dir),
        )
        .unwrap()
        .unwrap();
    let read = serde_json::to_value(&history).unwrap();
    let said: Vec<_> = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["event"]["type"] == "message")
        .collect();
    assert_eq!(said[0]["event"]["text"], "Show today's tide times");
    // Its images stay behind until each is asked for.
    let image = &said[1]["event"]["images"][0];
    assert_eq!(image["data"], "");
    let images = core
        .history_images(
            &agent,
            Path::new(&project),
            Some(Path::new(&cwd)),
            &session,
            Some(&config_dir),
            &[image["ref"].as_str().unwrap().to_string()],
        )
        .unwrap();
    assert_eq!(images[0].as_ref().unwrap().data, "iVBORw0KGgo=");

    // Reading wrote nothing to the account and nothing beside the copy.
    assert_eq!(two.server.state().records, written);
    assert_eq!(two.home_there(), Some(id(3)));
    assert!(two.here.inner().continue_waiting().is_empty());
    assert!(!two._home._home.join(".claude").exists());

    two.here.last_copy_done("another");
    assert!(config.exists());
    two.here.last_copy_done("one");
    assert!(!config.parent().unwrap().exists());
}

/// Leaves a copy in `temp` whose Chord ended without letting go of it.
pub(super) fn leave_behind(temp: &Path) {
    let left = temp.join(format!("chord-copy-{SESSION}"));
    fs::create_dir_all(&left).unwrap();
    fs::write(left.join("lock"), "").unwrap();
}

fn folder(copy: LastCopy) -> PathBuf {
    match copy {
        LastCopy::Here { config_dir, .. } => PathBuf::from(config_dir),
        none => panic!("{none:?}"),
    }
}

#[test]
fn a_copy_left_behind_goes_as_chord_starts() {
    let two = Two::new("copy-left");
    let left = two
        .here
        .inner()
        .copies_in()
        .join(format!("chord-copy-{SESSION}"));
    assert!(left.parent().unwrap().exists());
    until("the copy left behind to go", || !left.exists());
}

#[test]
fn no_copy_goes_while_the_window_reads_it_and_all_go_with_the_window_or_chord() {
    let two = Two::new("copy-many");
    two.publish_claude(None);
    let read = || -> Vec<_> { (0..8).map(|n| folder(two.copy(&n.to_string()))).collect() };
    let all = read();
    assert!(all.iter().all(|at| at.exists()));
    // Reading one again under its id takes its place.
    let again = folder(two.copy("4"));
    assert!(again.exists() && !all[4].exists());
    two.here.last_copies_done();
    assert!(all.iter().chain([&again]).all(|at| !at.exists()));

    let all = read();
    two.here.ending(Duration::from_secs(5));
    assert!(all.iter().all(|at| !at.exists()));
}

#[test]
fn a_page_that_is_gone_reads_no_copy_however_late_it_is_heard() {
    let two = Two::new("copy-late");
    two.publish_claude(None);
    let page = two.here.last_copy_page();
    two.here.last_copies_done();
    let late = two.here.last_copy("late", TOKEN, Some(&two.repo), page);
    let cancelled = LastCopy::None {
        why: NoCopy::Cancelled,
        reason: None,
    };
    assert_eq!(late, cancelled);
    assert!(two.here.inner().slot().copies.is_empty());
    // The page in its place reads, until Chord ends.
    assert!(folder(two.copy("new")).exists());
    two.here.ending(Duration::from_secs(5));
    assert_eq!(two.copy("after"), cancelled);
}

#[test]
fn a_copy_being_laid_out_as_chord_ends_leaves_nothing_of_it() {
    let two = Two::new("copy-ends");
    two.publish_claude(None);
    until("the copy left behind to go", || {
        copies_there(&two).is_empty()
    });
    // Laying a copy out waits for this.
    let laying = crate::carry_files::lock();
    std::thread::scope(|scope| {
        let read = scope.spawn(|| two.copy("one"));
        until("the copy's folder", || {
            copies_there(&two)
                .iter()
                .any(|at| at.join("files").join("state").is_dir())
        });
        two.here.ending(Duration::from_secs(5));
        for at in copies_there(&two) {
            assert!(!at.join("files").is_dir());
        }
        drop(laying);
        let none = LastCopy::None {
            why: NoCopy::Cancelled,
            reason: None,
        };
        assert_eq!(read.join().unwrap(), none);
    });
    assert!(copies_there(&two).is_empty());
}

fn copies_there(two: &Two) -> Vec<PathBuf> {
    fs::read_dir(two.here.inner().copies_in())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

/// Why a thread of Codex's published as `text` has no copy to read.
fn codex_refuses(label: &str, text: impl Fn(&str) -> String) -> NoCopy {
    let two = Two::new(label);
    let folder = dunce::canonicalize(&two.a_repo).unwrap().join("src");
    let cwd = folder.to_string_lossy();
    let home = two._a_home.join("codex");
    let path = RelativePath::new(format!("sessions/2026/12/01/{}", codex_rollout_name())).unwrap();
    let file = path.join_under(&home);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        &file,
        crate::codex_carry::tests::first(CODEX_THREAD, &cwd, None, "legacy"),
    )
    .unwrap();
    let vars = std::collections::HashMap::new();
    let ctx = CarryCtx {
        account_dir: &home,
        state_dir: &two._a_home,
        vars: &vars,
    };
    let conversation = crate::adapter::Codex
        .conversation(&ctx, CODEX_THREAD, &folder)
        .unwrap();
    fs::write(&file, text(&cwd)).unwrap();
    let taken = TakenOut {
        root: home.clone(),
        entries: vec![Entry {
            path,
            growth: Growth::Append,
            content: Content::File,
        }],
    };
    two.publish_as(
        false,
        "codex",
        CODEX_THREAD,
        &taken,
        &conversation,
        &codex_version(),
    );
    two.no_copy()
}

#[test]
fn a_copy_says_newer_only_when_it_is() {
    use crate::codex_carry::tests::first;
    let form = |cwd: &str| first(CODEX_THREAD, cwd, None, "segmented");
    assert_eq!(codex_refuses("copy-form", form), NoCopy::Newer);
    let part = |cwd: &str| {
        let base = "019a1111-2222-7333-8444-555566660000";
        first(CODEX_THREAD, cwd, Some(base), "paginated")
    };
    assert_eq!(codex_refuses("copy-part", part), NoCopy::Damaged);
    let other = |_: &str| "not a rollout\n".to_string();
    assert_eq!(codex_refuses("copy-other", other), NoCopy::Damaged);
}

#[test]
fn a_copy_that_is_missing_removed_changing_or_too_new_says_which() {
    let two = Two::new("copy-none");
    two.publish_claude(Some(Conversation::new(2, json!({ "id": SESSION }))));
    assert_eq!(two.no_copy(), NoCopy::Newer);

    let two = Two::new("copy-damaged");
    two.publish_claude(None);
    let stream = two
        .engine()
        .carrying(TOKEN)
        .unwrap()
        .unwrap()
        .stream
        .unwrap();
    {
        let mut state = two.server.state();
        for (key, object) in state.objects.iter_mut() {
            if key.0 == stream.id {
                let last = object.len() - 1;
                object[last] ^= 1;
            }
        }
    }
    assert_eq!(two.no_copy(), NoCopy::Changing);
    two.server
        .state()
        .transcripts
        .get_mut(&stream.id)
        .unwrap()
        .removed_at = Some(1);
    assert_eq!(two.no_copy(), NoCopy::Removed);
    // None of them is held once it is refused.
    assert!(two.here.inner().slot().copies.is_empty());
}

#[test]
fn a_session_with_no_conversation_in_the_account_has_no_copy() {
    let two = Two::new("copy-not-synced");
    two.a
        .sessions_here(
            &[SessionHere {
                token: TOKEN.into(),
                project: two.project.clone(),
                title: None,
                harness: CLAUDE.into(),
                conversation: None,
                harness_account: None,
                started: Some(T0),
                last_turn: Some(T0),
                running: false,
                work: None,
                starter: None,
                detached: None,
            }],
            &[],
            &[],
            T0 + 100,
        )
        .unwrap();
    two.a.flush(T0 + 5_000, true).unwrap();
    two.engine().pull(T0 + 6_000).unwrap();
    assert_eq!(two.here.inner().elsewhere()[0].copy, None);
    assert_eq!(two.no_copy(), NoCopy::NotSynced);
}

/// The texts of the messages and replies the copy reads as, in order.
fn told(two: &Two, copy: LastCopy) -> Vec<String> {
    let LastCopy::Here {
        agent,
        project,
        cwd,
        session,
        config_dir,
        ..
    } = copy
    else {
        panic!("{copy:?}");
    };
    let core = crate::api::Core::at_home_with_registry(
        Arc::new(Recorder::default()),
        Some(two._a_home.join("reader")),
        crate::adapter::Registry::default(),
    );
    let history = core
        .integrated_history_apart(
            &agent,
            Path::new(&project),
            Some(Path::new(&cwd)),
            &session,
            Some(&config_dir),
        )
        .unwrap()
        .unwrap();
    serde_json::to_value(&history).unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| ["message", "text"].contains(&item["event"]["type"].as_str().unwrap()))
        .map(|item| item["event"]["text"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_copy_of_antigravitys_bound_to_its_folder_there_reads_here() {
    use crate::antigravity_carry::{tests::write_database, CONVERSATION_LAYOUT};
    use crate::antigravity_index::CLI_DIR;
    const AGY: &str = "antigravity";
    let two = Two::new("copy-agy");
    let folder = dunce::canonicalize(&two.a_repo).unwrap().join("src");
    let home = two._a_home.join("agy");
    let cli = home.join(CLI_DIR);
    write_database(
        &cli.join("conversations").join(format!("{SESSION}.db")),
        SESSION,
        2,
        CONVERSATION_LAYOUT,
    );
    let logs = cli
        .join("brain")
        .join(SESSION)
        .join(".system_generated/logs");
    fs::create_dir_all(&logs).unwrap();
    let step = |index: u64, source: &str, kind: &str, content: &str| {
        json!({
            "step_index": index, "source": source, "type": kind, "status": "DONE",
            "created_at": "2026-12-23T14:20:00Z", "content": content,
        })
    };
    fs::write(
        logs.join("transcript.jsonl"),
        format!(
            "{}\n{}\n",
            step(
                0,
                "USER_EXPLICIT",
                "USER_INPUT",
                "<USER_REQUEST>\nShow today's tide times\n</USER_REQUEST>"
            ),
            step(1, "MODEL", "PLANNER_RESPONSE", "They are on the map."),
        ),
    )
    .unwrap();
    let vars = std::collections::HashMap::new();
    let ctx = CarryCtx {
        account_dir: &home,
        state_dir: &two._a_home,
        vars: &vars,
    };
    let agy = crate::antigravity::Antigravity;
    let conversation = agy.conversation(&ctx, SESSION, &folder).unwrap();
    let taken = agy.take_out(&ctx, &conversation).unwrap();
    two.publish_as(
        false,
        AGY,
        SESSION,
        &taken,
        &conversation,
        &Version::new("1.5.24"),
    );
    // Where no variable moves its home, a copy would land among the user's
    // own conversations, so there is none to read.
    if !cfg!(target_os = "macos") {
        assert_eq!(two.no_copy(), NoCopy::Agent);
        assert!(!two._home._home.join(".gemini").exists());
        return;
    }
    assert_eq!(
        told(&two, two.copy("one")),
        ["Show today's tide times", "They are on the map."]
    );
}

/// Placing a thread of Codex's asks its app-server, under the copy's own
/// home: no login, no network and nothing of the user's.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_reads_a_copy_under_a_home_of_its_own() {
    let two = Two::new("copy-codex");
    let folder = dunce::canonicalize(&two.a_repo).unwrap().join("src");
    let cwd = folder.to_string_lossy().to_string();
    let line = |kind: &str, payload: serde_json::Value| json!({ "timestamp": "2026-12-01T10:00:01.000Z", "type": kind, "payload": payload });
    // Codex reads a thread whose first line says what started it.
    let mut meta: serde_json::Value = serde_json::from_str(&crate::codex_carry::tests::first(
        CODEX_THREAD,
        &cwd,
        None,
        "legacy",
    ))
    .unwrap();
    for (key, value) in [("originator", "chord"), ("source", "vscode")] {
        meta["payload"][key] = json!(value);
    }
    let rollout = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
        meta,
        line(
            "event_msg",
            json!({ "type": "task_started", "turn_id": "turn-1", "model_context_window": 1000 })
        ),
        line(
            "response_item",
            json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "Show today's tide times" }] })
        ),
        line(
            "event_msg",
            json!({ "type": "user_message", "message": "Show today's tide times", "images": [] })
        ),
        line(
            "event_msg",
            json!({ "type": "agent_message", "message": "They are on the map." })
        ),
        line(
            "response_item",
            json!({ "type": "message", "role": "assistant", "content": [{ "type": "output_text", "text": "They are on the map." }] })
        ),
        line(
            "event_msg",
            json!({ "type": "task_complete", "turn_id": "turn-1", "last_agent_message": "They are on the map." })
        ),
    );
    let home = two._a_home.join("codex");
    let file = home.join("sessions/2026/12/01").join(codex_rollout_name());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, rollout).unwrap();
    let vars = std::collections::HashMap::new();
    let ctx = CarryCtx {
        account_dir: &home,
        state_dir: &two._a_home,
        vars: &vars,
    };
    let codex = crate::adapter::Codex;
    let conversation = codex.conversation(&ctx, CODEX_THREAD, &folder).unwrap();
    let taken = codex.take_out(&ctx, &conversation).unwrap();
    two.publish_as(
        false,
        "codex",
        CODEX_THREAD,
        &taken,
        &conversation,
        &codex_version(),
    );
    assert_eq!(
        told(&two, two.copy("one")),
        ["Show today's tide times", "They are on the map."]
    );
}
