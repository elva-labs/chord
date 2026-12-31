use super::*;
use crate::events::testing::Recorder;
use crate::scratch::Scratch;
use crate::secret_channel::Peer;

const CANARY: &str = "c4n4ry/s3cr3t+v4lue?&\"";

struct Bench {
    #[cfg_attr(not(unix), allow(dead_code))]
    home: Scratch,
    secrets: Arc<Secrets>,
    recorder: Arc<Recorder>,
    /// Each ask's answer: given at once, or to come.
    asked: Mutex<HashMap<String, Result<Receiver<Answer>, Answer>>>,
}

fn bench(label: &str) -> Bench {
    let home = Scratch::new(&format!("secrets-{label}"));
    let recorder = Arc::new(Recorder::default());
    let secrets = Arc::new(Secrets::new(&home, recorder.clone()));
    Bench {
        home,
        secrets,
        recorder,
        asked: Mutex::default(),
    }
}

fn ask_call(name: &str) -> Call {
    Call {
        tool: ASK_TOOL.to_string(),
        arguments: json!({ "name": name, "why": "To run the migration" }),
        cwd: "/p".to_string(),
        session: None,
        wait: None,
    }
}

#[cfg(unix)]
fn run_call(cwd: &Path, arguments: Value) -> Call {
    Call {
        tool: RUN_TOOL.to_string(),
        arguments,
        cwd: cwd.to_string_lossy().to_string(),
        session: None,
        wait: None,
    }
}

impl Bench {
    fn events(&self, name: &str) -> Vec<Value> {
        self.recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == name)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    fn ask(&self, id: &str, session: &str, name: &str) {
        let opened = self.secrets.open_ask(id, session, &ask_call(name));
        lock(&self.asked).insert(id.to_string(), opened);
    }

    /// The answer to the ask `id`, where it has one yet.
    fn answer(&self, id: &str) -> Option<Answer> {
        let mut asked = lock(&self.asked);
        match asked.remove(id)? {
            Err(answer) => Some(answer),
            Ok(answered) => match answered.try_recv() {
                Ok(answer) => Some(answer),
                Err(mpsc::TryRecvError::Empty) => {
                    asked.insert(id.to_string(), Ok(answered));
                    None
                }
                Err(mpsc::TryRecvError::Disconnected) => None,
            },
        }
    }

    fn hold(&self, session: &str, name: &str, value: &str) {
        let id = uuid::Uuid::new_v4().to_string();
        self.ask(&id, session, name);
        self.secrets
            .give(&id, Some(Zeroizing::new(value.to_string())))
            .unwrap();
        self.answer(&id).unwrap();
    }

    #[cfg(unix)]
    fn run(&self, session: &str, cwd: &Path, arguments: Value) -> Answer {
        self.secrets.run(
            &uuid::Uuid::new_v4().to_string(),
            session,
            &run_call(cwd, arguments),
        )
    }

    /// Every file under the workbench's directory, as bytes.
    #[cfg(unix)]
    fn files_on_disk(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, found);
                } else if let Ok(bytes) = std::fs::read(&path) {
                    found.push((path, bytes));
                }
            }
        }
        let mut found = Vec::new();
        walk(&crate::home::dir(&self.home), &mut found);
        found
    }
}

fn content(answer: &Answer) -> &str {
    answer.content.as_deref().unwrap_or_else(|| {
        panic!("no content: {:?}", answer.error);
    })
}

#[cfg(unix)]
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

// Hiding.

#[test]
fn every_form_of_a_value_is_hidden() {
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    use base64::Engine;
    let value = "pa ss/wo+rd?\"é";
    let json = serde_json::to_string(value).unwrap();
    let shown = [
        value.to_string(),
        STANDARD.encode(value),
        STANDARD_NO_PAD.encode(value),
        URL_SAFE.encode(value),
        URL_SAFE_NO_PAD.encode(value),
        "pa%20ss%2Fwo%2Brd%3F%22%C3%A9".to_string(),
        "pa%20ss%2fwo%2brd%3f%22%c3%a9".to_string(),
        "pa+ss%2Fwo%2Brd%3F%22%C3%A9".to_string(),
        "pa+ss%2fwo%2brd%3f%22%c3%a9".to_string(),
        json[1..json.len() - 1].to_string(),
        r#"pa ss/wo+rd?\"\u00e9"#.to_string(),
        r#"pa ss/wo+rd?\"\u00E9"#.to_string(),
        hex::encode(value),
        hex::encode_upper(value),
    ];
    for form in &shown {
        let (hidden, counts) = hide(&format!("before {form} after"), &[("PW", value)]);
        assert_eq!(hidden, "before [PW] after", "{form}");
        assert_eq!(counts["PW"], 1, "{form}");
    }
    let (hidden, counts) = hide(&shown.join("\n"), &[("PW", value)]);
    assert!(!hidden.contains("ss"), "{hidden}");
    assert_eq!(counts["PW"], shown.len());
}

#[test]
fn a_value_s_base64_is_hidden_wherever_it_falls_in_a_longer_encoded_text() {
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use base64::Engine;
    let value = "c4n4ry/s3cr3t+v4lue";
    for before in ["", "A", "DB=", "DB_PASSWORD="] {
        for after in ["", "\n", "\nNEXT=1\n"] {
            let text = format!("{before}{value}{after}");
            for encoded in [STANDARD.encode(&text), URL_SAFE_NO_PAD.encode(&text)] {
                let (hidden, counts) = hide(&encoded, &[("PW", value)]);
                assert_eq!(counts["PW"], 1, "{before:?} {after:?} {encoded}");
                assert!(hidden.contains("[PW]"), "{hidden}");
            }
        }
    }
}

#[test]
fn a_python_style_json_escape_of_an_astral_character_is_hidden() {
    let value = "pa\u{1F511}ss";
    let (hidden, counts) = hide(r#"{"pw": "pa\ud83d\udd11ss"}"#, &[("PW", value)]);
    assert_eq!(hidden, r#"{"pw": "[PW]"}"#);
    assert_eq!(counts["PW"], 1);
}

#[test]
fn several_values_are_hidden_each_by_its_name() {
    let (hidden, counts) = hide(
        "user=admin1 pass=hunter22 again hunter22",
        &[("USER", "admin1"), ("PASS", "hunter22")],
    );
    assert_eq!(hidden, "user=[USER] pass=[PASS] again [PASS]");
    assert_eq!(counts["USER"], 1);
    assert_eq!(counts["PASS"], 2);
}

#[test]
fn the_longest_of_overlapping_values_is_hidden_first() {
    let (hidden, counts) = hide(
        "abcdefghijkl and abcdefgh",
        &[("SHORT", "abcdefgh"), ("LONG", "abcdefghijkl")],
    );
    assert_eq!(hidden, "[LONG] and [SHORT]");
    assert_eq!(counts["LONG"], 1);
    assert_eq!(counts["SHORT"], 1);
}

#[test]
fn a_value_at_the_very_start_and_end_is_hidden() {
    let (hidden, counts) = hide("hunter22 middle hunter22", &[("PW", "hunter22")]);
    assert_eq!(hidden, "[PW] middle [PW]");
    assert_eq!(counts["PW"], 2);
    let (hidden, _) = hide("hunter22", &[("PW", "hunter22")]);
    assert_eq!(hidden, "[PW]");
}

#[test]
fn a_value_cut_at_the_front_of_kept_output_goes_with_what_is_left_out() {
    let forms = sorted(forms("PW", "secret"));
    let margin = forms.iter().map(|form| form.bytes.len()).max().unwrap();
    let mut bytes = b"ecret".to_vec();
    bytes.resize(margin, b'.');
    bytes.extend_from_slice(b"kept secret");
    let (shown, counts) = replace(&bytes, &forms, margin, |name| format!("[{name}]"));
    assert_eq!(String::from_utf8(shown).unwrap(), "kept [PW]");
    assert_eq!(counts["PW"], 1);
}

#[test]
fn a_swap_puts_each_held_value_as_its_placeholder() {
    let bench = bench("swap");
    bench.hold("tok", "DB_PASSWORD", "hunter22");
    bench.hold("tok", "API_TOKEN", "hunter22-long");
    let swapped = bench.secrets.swap("tok", "use hunter22-long then hunter22");
    assert_eq!(
        swapped.text,
        "use {{secret:API_TOKEN}} then {{secret:DB_PASSWORD}}"
    );
    assert_eq!(swapped.names, ["API_TOKEN", "DB_PASSWORD"]);
    let untouched = bench.secrets.swap("tok", "nothing here");
    assert_eq!(untouched.text, "nothing here");
    assert!(untouched.names.is_empty());
    assert!(bench.secrets.swap("other", "hunter22").names.is_empty());
}

#[test]
fn a_name_is_an_environment_variable_s() {
    for good in ["DB_PASSWORD", "_X", "A1", &"A".repeat(64)] {
        assert!(valid_name(good), "{good}");
    }
    for bad in ["", "db_password", "1A", "A-B", "A B", &"A".repeat(65)] {
        assert!(!valid_name(bad), "{bad}");
    }
}

#[test]
fn only_a_password_or_passphrase_prompt_is_answered() {
    for asked in [
        "user@host's password:",
        "Password: ",
        "Enter passphrase for key '/home/u/.ssh/id_ed25519': ",
        "[sudo] password for u: ",
        "Password for 'https://u@example.com': ",
    ] {
        assert!(password_prompt(asked), "{asked}");
    }
    for asked in [
        "Are you sure you want to continue connecting (yes/no/[fingerprint])?",
        "Username for 'https://example.com': ",
        "Verification code:",
        "",
    ] {
        assert!(!password_prompt(asked), "{asked}");
    }
}

// The ask.

#[test]
fn a_given_secret_answers_with_its_name_and_never_its_value() {
    let bench = bench("given");
    bench.ask("k-1", "tok", "DB_PASSWORD");
    let asked = bench.events(SECRET_REQUEST);
    assert_eq!(
        asked,
        [json!({
            "id": "k-1",
            "name": "DB_PASSWORD",
            "why": "To run the migration",
            "cwd": "/p",
            "session": "tok",
        })]
    );
    assert!(bench.answer("k-1").is_none(), "the ask waits on the user");
    bench
        .secrets
        .give("k-1", Some(Zeroizing::new(CANARY.to_string())))
        .unwrap();
    let answer = bench.answer("k-1").unwrap();
    assert_eq!(content(&answer), given("DB_PASSWORD"));
    assert!(!content(&answer).contains(CANARY));
    assert_eq!(
        bench.events(SECRETS_CHANGED),
        [json!({ "session": "tok", "names": ["DB_PASSWORD"] })]
    );
    assert_eq!(
        bench.secrets.names(),
        BTreeMap::from([("tok".to_string(), vec!["DB_PASSWORD".to_string()])])
    );
    assert!(std::env::var("DB_PASSWORD").is_err());
    let told = format!("{:?}", bench.recorder.events.lock().unwrap());
    assert!(!told.contains("c4n4ry"), "{told}");
}

#[test]
fn a_reload_replays_only_unanswered_prompts() {
    let bench = bench("declined");
    bench.ask("first", "tok", "FIRST");
    let prompt = bench.events(SECRET_REQUEST)[0].clone();
    bench.secrets.replay_prompts();
    assert_eq!(bench.events(SECRET_REQUEST), [prompt.clone(), prompt]);
    bench.secrets.give("first", None).unwrap();
    bench.secrets.replay_prompts();
    assert_eq!(bench.events(SECRET_REQUEST).len(), 2);
}

#[test]
fn decline_closes_the_prompt() {
    let bench = bench("declined-close");
    bench.ask("k-1", "tok", "DB_PASSWORD");
    bench.secrets.give("k-1", None).unwrap();
    assert_eq!(bench.events(SECRET_CANCEL), [json!({"id":"k-1"})]);
    assert_eq!(
        content(&bench.answer("k-1").unwrap()),
        declined("DB_PASSWORD")
    );
    assert!(bench.secrets.names().is_empty());
    assert!(bench.events(SECRETS_CHANGED).is_empty());
    assert_eq!(bench.secrets.give("k-1", None), Err(ENDED.to_string()));
}

#[test]
fn a_name_held_is_reused_with_no_card() {
    let bench = bench("reused");
    bench.hold("tok", "DB_PASSWORD", CANARY);
    let cards = bench.events(SECRET_REQUEST).len();
    bench.ask("k-2", "tok", "DB_PASSWORD");
    assert_eq!(
        content(&bench.answer("k-2").unwrap()),
        reused("DB_PASSWORD")
    );
    assert_eq!(bench.events(SECRET_REQUEST).len(), cards);
    // Another session holding nothing is asked.
    bench.ask("k-3", "other", "DB_PASSWORD");
    assert_eq!(bench.events(SECRET_REQUEST).len(), cards + 1);
}

#[test]
fn a_value_shorter_than_four_characters_is_refused_and_the_ask_stays_open() {
    let bench = bench("short");
    bench.ask("k-1", "tok", "PIN");
    assert_eq!(
        bench
            .secrets
            .give("k-1", Some(Zeroizing::new("abc".into()))),
        Err(TOO_SHORT.to_string())
    );
    bench
        .secrets
        .give("k-1", Some(Zeroizing::new("abcd".into())))
        .unwrap();
    assert_eq!(content(&bench.answer("k-1").unwrap()), given("PIN"));
}

#[test]
fn a_give_after_the_ask_was_cancelled_is_refused_and_keeps_nothing() {
    let bench = bench("cancelled");
    bench.ask("k-1", "tok", "DB_PASSWORD");
    bench.secrets.cancel("k-1");
    assert_eq!(bench.events(SECRET_CANCEL), [json!({ "id": "k-1" })]);
    assert_eq!(
        bench
            .secrets
            .give("k-1", Some(Zeroizing::new(CANARY.to_string()))),
        Err(ENDED.to_string())
    );
    assert!(bench.secrets.names().is_empty());
    assert!(bench.answer("k-1").is_none());
    assert_eq!(
        bench.secrets.give("never-asked", None),
        Err(ENDED.to_string())
    );
}

#[test]
fn a_give_past_the_ask_s_time_is_refused_and_keeps_nothing() {
    let bench = bench("late");
    bench.ask("k-1", "tok", "DB_PASSWORD");
    lock(&bench.secrets.asks).get_mut("k-1").unwrap().until =
        Instant::now() - Duration::from_secs(1);
    assert_eq!(
        bench
            .secrets
            .give("k-1", Some(Zeroizing::new(CANARY.to_string()))),
        Err(ENDED.to_string())
    );
    assert!(bench.secrets.names().is_empty());
    assert_eq!(bench.events(SECRET_CANCEL), [json!({ "id": "k-1" })]);
}

#[test]
fn forgetting_a_name_with_an_ask_open_closes_it_as_declined() {
    let bench = bench("forget-open");
    bench.ask("k-1", "tok", "DB_PASSWORD");
    bench.secrets.forget("tok", "DB_PASSWORD");
    assert_eq!(bench.events(SECRET_CANCEL), [json!({ "id": "k-1" })]);
    assert_eq!(
        content(&bench.answer("k-1").unwrap()),
        declined("DB_PASSWORD")
    );
    assert_eq!(
        bench
            .secrets
            .give("k-1", Some(Zeroizing::new(CANARY.into()))),
        Err(ENDED.to_string())
    );
}

#[test]
fn an_ask_from_no_session_s_harness_or_with_a_bad_name_is_refused() {
    let bench = bench("refused");
    let call = ask_call("DB_PASSWORD");
    let own = std::process::id();
    let me = || Peer::now(own).unwrap();
    assert_eq!(
        bench.secrets.call(None, "k-1", &call).error.as_deref(),
        Some(NO_SESSION)
    );
    assert_eq!(bench.secrets.session_of(&me()), None, "no harness is known");
    bench.secrets.set_harness(Arc::new(move |_| Some(own)));
    bench.secrets.own_any_harness();
    assert_eq!(
        bench.secrets.session_of(&me()),
        None,
        "no session process is bound"
    );
    assert_eq!(
        bench.secrets.call(Some(" "), "k-1", &call).error.as_deref(),
        Some(NO_SESSION)
    );
    bench.ask("k-2", "tok", "db-password");
    assert!(bench.answer("k-2").unwrap().error.is_some());
    assert!(bench.events(SECRET_REQUEST).is_empty());
}

#[test]
fn a_call_acts_for_the_session_whose_harness_the_caller_descends_from() {
    let bench = bench("session-of");
    let mut harness = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let (theirs, own) = (harness.id(), std::process::id());
    bench.secrets.bind("pty-1", "tok");
    bench.secrets.bind("pty-2", "other");
    bench.secrets.set_harness(Arc::new(move |id| match id {
        "pty-1" => Some(own),
        "pty-2" => Some(theirs),
        _ => None,
    }));
    bench.secrets.own_any_harness();
    let session_of = |pid: u32| bench.secrets.session_of(&Peer::now(pid).unwrap());
    assert_eq!(session_of(own).as_deref(), Some("tok"));
    assert_eq!(session_of(theirs).as_deref(), Some("other"));
    // A process the harness started is in its session.
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    assert_eq!(session_of(child.id()).as_deref(), Some("tok"));
    for process in [&mut harness, &mut child] {
        let _ = process.kill();
        let _ = process.wait();
    }
    bench.secrets.ended("pty-1");
    assert_eq!(session_of(own), None);
}

#[test]
fn a_peer_whose_pid_has_come_to_name_another_process_is_in_no_session() {
    let bench = bench("moved");
    let own = std::process::id();
    bench.secrets.bind("pty-1", "tok");
    bench.secrets.set_harness(Arc::new(move |_| Some(own)));
    bench.secrets.own_any_harness();
    // The process that connected, pinned as it was then.
    let mut gone = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let connected = Peer::now(gone.id()).unwrap();
    assert!(connected.still());
    let _ = gone.kill();
    let _ = gone.wait();
    assert!(!connected.still(), "an ended process is not still there");
    // Its pid now names a process under the session's harness: this one.
    let moved = Peer::moved(own, connected);
    assert!(!moved.still());
    assert_eq!(bench.secrets.session_of(&moved), None);
    assert_eq!(
        bench
            .secrets
            .session_of(&Peer::now(own).unwrap())
            .as_deref(),
        Some("tok")
    );
}

#[cfg(unix)]
#[test]
fn only_a_child_of_the_core_that_has_not_ended_is_a_harness() {
    use crate::secret_channel::own_child;
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    assert!(own_child(child.id()));
    let _ = child.kill();
    let until = Instant::now() + Duration::from_secs(5);
    while own_child(child.id()) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!own_child(child.id()), "an ended child, not yet reaped");
    let _ = child.wait();
    assert!(!own_child(child.id()), "a reaped child");
    assert!(!own_child(std::process::id()), "this process");
    assert!(!own_child(1), "a process this one did not start");
}

#[cfg(unix)]
#[test]
fn a_reaped_harness_s_pid_still_in_the_table_names_no_session() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let bench = bench("reaped");
    bench.secrets.bind("pty-1", "tok");
    let mut harness = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let pid = harness.id();
    let named = Arc::new(AtomicU32::new(pid));
    let table = Arc::clone(&named);
    bench
        .secrets
        .set_harness(Arc::new(move |_| Some(table.load(Ordering::SeqCst))));
    let caller = Peer::now(pid).unwrap();
    assert_eq!(bench.secrets.session_of(&caller).as_deref(), Some("tok"));
    // The harness ends and is reaped while the table still names it.
    let _ = harness.kill();
    let _ = harness.wait();
    assert_eq!(bench.secrets.session_of(&caller), None);
    // Its pid given to another process, which calls: this process stands
    // in for it, a process the core did not start whose pid the table
    // names, pinned as itself.
    named.store(std::process::id(), Ordering::SeqCst);
    let reused = Peer::now(std::process::id()).unwrap();
    assert!(reused.still());
    assert_eq!(bench.secrets.session_of(&reused), None);
}

#[test]
fn a_fork_a_carried_session_or_one_an_agent_started_holds_nothing_of_the_session_it_came_from() {
    // Each runs under a token of its own, and a value is held only under
    // the token it was given for.
    let bench = bench("other-tokens");
    bench.hold("tok", "DB_PASSWORD", CANARY);
    for token in ["fork-tok", "carried-tok", "started-tok"] {
        bench.ask(token, token, "DB_PASSWORD");
        assert!(
            bench.answer(token).is_none(),
            "{token} is asked, not reused"
        );
        assert!(!bench.secrets.swap(token, CANARY).text.contains("{{secret:"));
        #[cfg(unix)]
        assert_eq!(
            bench
                .run(
                    token,
                    &bench.home,
                    json!({ "command": "true", "env": ["DB_PASSWORD"] })
                )
                .error,
            Some(not_held("DB_PASSWORD"))
        );
    }
    assert_eq!(bench.secrets.names().len(), 1);
}

// The store.

#[test]
fn forgetting_drops_the_value() {
    let bench = bench("forget");
    bench.hold("tok", "DB_PASSWORD", CANARY);
    bench.hold("tok", "API_TOKEN", "token-value");
    bench.secrets.forget("tok", "DB_PASSWORD");
    assert_eq!(
        bench.events(SECRETS_CHANGED).last().unwrap(),
        &json!({ "session": "tok", "names": ["API_TOKEN"] })
    );
    assert!(!lock(&bench.secrets.held)["tok"].contains_key("DB_PASSWORD"));
    bench.secrets.forget("tok", "API_TOKEN");
    assert!(lock(&bench.secrets.held).get("tok").is_none());
    assert_eq!(
        bench.events(SECRETS_CHANGED).last().unwrap(),
        &json!({ "session": "tok", "names": [] })
    );
    // Forgetting what is not held is no error.
    bench.secrets.forget("tok", "NEVER");
}

/// Waits until `done`, or fails after a few seconds.
fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_session_s_secrets_go_a_grace_after_its_last_process_ends() {
    let bench = bench("ended");
    // Long enough that the checks made within it are made in time on a
    // loaded machine.
    bench.secrets.set_grace(Duration::from_millis(500));
    bench.secrets.bind("pty-1", "tok");
    bench.secrets.bind("pty-2", "tok");
    bench.secrets.bind("pty-3", "other");
    bench.hold("tok", "DB_PASSWORD", CANARY);
    bench.hold("other", "API_TOKEN", "token-value");
    let mut closed = bench.events(SECRET_CANCEL);
    assert_eq!(closed.len(), 2);
    bench.ask("k-1", "tok", "SECOND");
    bench.secrets.ended("pty-1");
    assert!(lock(&bench.secrets.bound).holds("tok"));
    assert_eq!(bench.secrets.names().len(), 2, "another process holds it");
    bench.secrets.ended("pty-2");
    assert_eq!(bench.secrets.names().len(), 2, "kept through the grace");
    // The secrets go before the session is told, so wait for the telling.
    let dropped = json!({ "session": "tok", "names": [] });
    until("the session is told its secrets dropped", || {
        bench.events(SECRETS_CHANGED).last() == Some(&dropped)
    });
    assert_eq!(
        bench.secrets.names(),
        BTreeMap::from([("other".to_string(), vec!["API_TOKEN".to_string()])])
    );
    closed.push(json!({"id":"k-1"}));
    assert_eq!(bench.events(SECRET_CANCEL), closed);
    // A process that was never bound changes nothing.
    bench.secrets.ended("pty-9");
    assert!(lock(&bench.secrets.bound).holds("other"));
    assert_eq!(bench.secrets.names().len(), 1);
}

#[test]
fn a_process_that_binds_the_token_within_the_grace_keeps_the_secrets() {
    let bench = bench("rebound");
    bench.secrets.set_grace(Duration::from_millis(300));
    bench.secrets.bind("pty-1", "tok");
    bench.hold("tok", "DB_PASSWORD", CANARY);
    bench.secrets.ended("pty-1");
    bench.secrets.bind("conversation-1", "tok");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(bench.secrets.names().len(), 1);
    // Even when the new process ends again within the first grace, the
    // first grace drops nothing; the second one does.
    let changes = bench.events(SECRETS_CHANGED).len();
    bench.secrets.bind("pty-2", "tok");
    bench.secrets.ended("conversation-1");
    bench.secrets.ended("pty-2");
    bench.secrets.bind("pty-3", "tok");
    bench.secrets.ended("pty-3");
    until("the session is told its secrets dropped", || {
        bench.events(SECRETS_CHANGED).len() > changes
    });
    assert!(bench.secrets.names().is_empty());
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(bench.events(SECRETS_CHANGED).len(), changes + 1);
}

// The run.

#[cfg(unix)]
mod runs {
    use super::*;

    fn sha256(bytes: &[u8]) -> String {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(bytes))
    }

    /// A command that prints the SHA-256 of its stdin, wherever it runs.
    const HASH_STDIN: &str = "if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1";

    #[test]
    fn the_command_sees_the_variable_and_its_answer_has_it_hidden() {
        let bench = bench("run-env");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": "printf '%s\\n' \"$DB_PASSWORD\"", "env": ["DB_PASSWORD"] }),
        );
        assert_eq!(
            content(&answer),
            "[DB_PASSWORD]\nexit 0\nChord hid DB_PASSWORD in the output 1 time."
        );
        assert!(std::env::var("DB_PASSWORD").is_err());
    }

    #[test]
    fn stdin_gets_the_exact_bytes_then_ends() {
        let bench = bench("run-stdin");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": HASH_STDIN, "stdin": "DB_PASSWORD" }),
        );
        assert_eq!(
            content(&answer),
            format!("{}\nexit 0", sha256(CANARY.as_bytes()))
        );
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": "wc -c | tr -d ' '", "stdin": "DB_PASSWORD" }),
        );
        assert_eq!(content(&answer), format!("{}\nexit 0", CANARY.len()));
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": "cat", "stdin": "DB_PASSWORD" }),
        );
        assert_eq!(
            content(&answer),
            "[DB_PASSWORD]\nexit 0\nChord hid DB_PASSWORD in the output 1 time."
        );
    }

    #[test]
    fn without_stdin_the_command_reads_nothing() {
        let bench = bench("run-no-stdin");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let started = Instant::now();
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": "cat; echo done", "env": ["DB_PASSWORD"], "timeout": 20 }),
        );
        assert_eq!(content(&answer), "done\nexit 0");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_command_runs_in_the_session_s_folder_and_answers_its_exit() {
        let bench = bench("run-folder");
        let folder = Scratch::new("secrets-run-folder-cwd");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let answer = bench.run(
            "tok",
            &folder,
            json!({ "command": "pwd -P; sleep 0.3; echo oops >&2; exit 3", "env": ["DB_PASSWORD"] }),
        );
        let canonical = std::fs::canonicalize(&*folder).unwrap();
        assert_eq!(
            content(&answer),
            format!("{}\noops\nexit 3", canonical.display())
        );
        assert!(answer.error.is_none());
    }

    #[test]
    fn a_command_past_its_time_is_killed() {
        let bench = bench("run-timeout");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let started = Instant::now();
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": "echo started; sleep 30", "env": ["DB_PASSWORD"], "timeout": 1 }),
        );
        assert_eq!(content(&answer), "started\ntimed out after 1 s");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn only_the_last_of_long_output_is_kept() {
        let bench = bench("run-cap");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({
                "command": "i=0; while [ $i -lt 4000 ]; do echo \"line $i $DB_PASSWORD\"; i=$((i+1)); done",
                "env": ["DB_PASSWORD"],
            }),
        );
        let text = content(&answer);
        assert!(text.starts_with("[output before the last 64 KB left out]\n"));
        assert!(text.len() < OUTPUT_KEPT + 4096, "{}", text.len());
        assert!(text.contains("line 3999 [DB_PASSWORD]\nexit 0\nChord hid DB_PASSWORD"));
        assert!(!text.contains("c4n4ry"));
        assert!(!text.contains("4ry/"), "no piece of the value is left");
    }

    #[test]
    fn a_value_one_stream_writes_in_two_pieces_is_hidden_however_the_other_falls_between() {
        let bench = bench("run-interleaved");
        bench.hold("tok", "DB_PASSWORD", "c4n4ry-interleaved-value");
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({
                "command": "printf 'c4n4ry-inter'; sleep 0.3; printf 'noise\\n' >&2; sleep 0.3; printf 'leaved-value\\n'",
                "env": ["DB_PASSWORD"],
            }),
        );
        assert_eq!(
            content(&answer),
            "[DB_PASSWORD]\nnoise\nexit 0\nChord hid DB_PASSWORD in the output 1 time."
        );
    }

    #[test]
    fn what_a_command_leaves_running_ends_with_it() {
        let bench = bench("run-background");
        let folder = Scratch::new("secrets-run-background-pid");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let started = Instant::now();
        let answer = bench.run(
            "tok",
            &folder,
            json!({
                "command": "sleep 60 >/dev/null 2>&1 & echo $! > left; echo started",
                "env": ["DB_PASSWORD"],
            }),
        );
        assert_eq!(content(&answer), "started\nexit 0");
        assert!(started.elapsed() < Duration::from_secs(10));
        let left: i32 = std::fs::read_to_string(folder.join("left"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        until("the background child ends", || {
            // SAFETY: signal 0 only asks whether the process is there.
            let there = unsafe { libc::kill(left, 0) } == 0;
            // A child ended but not yet reaped by its parent, which is gone,
            // is reaped by init; until then it is a zombie, which holds no
            // memory of the value.
            !there || zombie(left)
        });
    }

    /// Whether `pid` has ended and waits only to be reaped.
    fn zombie(pid: i32) -> bool {
        std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim().starts_with('Z'))
    }

    #[test]
    fn a_name_not_held_is_refused() {
        let bench = bench("run-unknown");
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": "true", "env": ["DB_PASSWORD"] }),
        );
        assert_eq!(answer.error, Some(not_held("DB_PASSWORD")));
        bench.hold("tok", "DB_PASSWORD", CANARY);
        bench.secrets.forget("tok", "DB_PASSWORD");
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({ "command": "true", "stdin": "DB_PASSWORD" }),
        );
        assert_eq!(answer.error, Some(not_held("DB_PASSWORD")));
        let answer = bench.run("tok", &bench.home, json!({ "command": "true" }));
        assert!(answer.error.unwrap().contains("at least one of"));
    }

    #[test]
    fn forgetting_a_secret_stops_the_command_using_it() {
        let bench = bench("run-forget");
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let secrets = Arc::clone(&bench.secrets);
        let home = bench.home.to_path_buf();
        let running = std::thread::spawn(move || {
            secrets.run(
                "r-1",
                "tok",
                &run_call(
                    &home,
                    json!({ "command": "sleep 30", "env": ["DB_PASSWORD"] }),
                ),
            )
        });
        let started = Instant::now();
        while lock(&bench.secrets.runs).is_empty() {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(200));
        bench.secrets.forget("tok", "DB_PASSWORD");
        let answer = running.join().unwrap();
        assert_eq!(content(&answer), "stopped: the user forgot DB_PASSWORD");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_fake_gh_reads_the_secret_from_stdin_and_its_answer_holds_none_of_it() {
        let bench = bench("run-gh");
        let bin = Scratch::new("secrets-run-gh-bin");
        std::fs::write(
            bin.join("gh"),
            "#!/bin/sh\n[ \"$1 $2 $3\" = \"secret set DB_PASSWORD\" ] || exit 2\ncat > \"$(dirname \"$0\")/got\"\necho \"Set Actions secret DB_PASSWORD for elva/api\"\n",
        )
        .unwrap();
        crate::executable::write(bin.join("gh"), std::fs::read(bin.join("gh")).unwrap()).unwrap();
        bench.hold("tok", "DB_PASSWORD", CANARY);
        let answer = bench.run(
            "tok",
            &bench.home,
            json!({
                "command": format!("PATH='{}':\"$PATH\" gh secret set DB_PASSWORD --env staging", bin.display()),
                "stdin": "DB_PASSWORD",
            }),
        );
        assert_eq!(
            content(&answer),
            "Set Actions secret DB_PASSWORD for elva/api\nexit 0"
        );
        assert_eq!(std::fs::read(bin.join("got")).unwrap(), CANARY.as_bytes());
    }

    /// Asks a run's askpass as the helper does.
    fn ask_askpass(socket: &Path, token: &str, prompt: &str) -> Option<Vec<u8>> {
        let mut stream = std::os::unix::net::UnixStream::connect(socket).ok()?;
        let mut line = serde_json::to_vec(&json!({ "token": token, "prompt": prompt })).unwrap();
        line.push(b'\n');
        stream.write_all(&line).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).unwrap();
        Some(reply)
    }

    #[test]
    fn askpass_answers_its_own_token_and_a_password_prompt_only_and_only_once() {
        let home = Scratch::new("secrets-askpass");
        let askpass = Askpass::open(
            &home,
            Path::new("/no/chord-remote"),
            Zeroizing::new(CANARY.to_string()),
            |_| true,
        )
        .unwrap();
        // This test stands for the run's shell.
        askpass.root.set(std::process::id()).unwrap();
        let env: HashMap<String, std::ffi::OsString> = askpass.env().into_iter().collect();
        assert_eq!(env["SSH_ASKPASS"], askpass.wrapper.as_os_str());
        assert_eq!(env["SSH_ASKPASS_REQUIRE"], "force");
        assert_eq!(env["SUDO_ASKPASS"], askpass.wrapper.as_os_str());
        assert_eq!(env["GIT_ASKPASS"], askpass.wrapper.as_os_str());
        assert_eq!(env[ASKPASS_TOKEN_VAR].len(), 64);
        assert!(env.values().all(|value| value.to_string_lossy() != CANARY));
        let wrapper = std::fs::read_to_string(&askpass.wrapper).unwrap();
        assert_eq!(
            wrapper,
            "#!/bin/sh\nexec '/no/chord-remote' askpass \"$@\"\n"
        );
        let token = askpass.token.to_string();
        let socket = askpass.socket.clone();
        assert_eq!(
            ask_askpass(
                &socket,
                &token,
                "Are you sure you want to continue connecting (yes/no/[fingerprint])?"
            )
            .unwrap(),
            b"0"
        );
        let wrong = "0".repeat(64);
        assert_eq!(
            ask_askpass(&socket, &wrong, "user@host's password:").unwrap(),
            b"0"
        );
        let mut answered = b"1".to_vec();
        answered.extend_from_slice(CANARY.as_bytes());
        assert_eq!(
            ask_askpass(&socket, &token, "user@host's password:").unwrap(),
            answered
        );
        assert_eq!(
            ask_askpass(&socket, &token, "user@host's password:").unwrap(),
            b"0",
            "the value is given once"
        );
        let folder = askpass.folder.clone();
        drop(askpass);
        assert!(!folder.exists());
        assert!(ask_askpass(&socket, &token, "user@host's password:").is_none());
    }

    #[test]
    fn askpass_refuses_a_process_outside_the_run() {
        let home = Scratch::new("secrets-askpass-outside");
        let askpass = Askpass::open(
            &home,
            Path::new("/no/chord-remote"),
            Zeroizing::new(CANARY.to_string()),
            crate::secret_channel::own_child,
        )
        .unwrap();
        let mut shell = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        askpass.root.set(shell.id()).unwrap();
        let token = askpass.token.to_string();
        assert_eq!(
            ask_askpass(&askpass.socket, &token, "user@host's password:").unwrap(),
            b"0"
        );
        let _ = shell.kill();
        let _ = shell.wait();
        let unstarted = Askpass::open(
            &home,
            Path::new("/no/chord-remote"),
            Zeroizing::new(CANARY.to_string()),
            crate::secret_channel::own_child,
        )
        .unwrap();
        let token = unstarted.token.to_string();
        assert_eq!(
            ask_askpass(&unstarted.socket, &token, "user@host's password:").unwrap(),
            b"0",
            "nothing is given before the run's shell starts"
        );
        // A process under a pid that is not the core's own unended child,
        // as the run's shell's pid given to another process once reaped:
        // this process stands in for it.
        let reused = Askpass::open(
            &home,
            Path::new("/no/chord-remote"),
            Zeroizing::new(CANARY.to_string()),
            crate::secret_channel::own_child,
        )
        .unwrap();
        reused.root.set(std::process::id()).unwrap();
        let token = reused.token.to_string();
        assert_eq!(
            ask_askpass(&reused.socket, &token, "user@host's password:").unwrap(),
            b"0",
            "a run's shell that is no longer the core's"
        );
    }

    /// One call over the core's channel, as the tool server makes it.
    fn over_channel(home: &Path, call: &Call) -> Answer {
        use std::io::BufRead;
        let mut conn = crate::secret_channel::connect(home).unwrap();
        let mut line = serde_json::to_vec(call).unwrap();
        line.push(b'\n');
        conn.write_all(&line).unwrap();
        let mut answer = Vec::new();
        std::io::BufReader::new(&conn)
            .read_until(b'\n', &mut answer)
            .unwrap();
        serde_json::from_slice(&answer).unwrap()
    }

    #[test]
    fn no_value_is_left_on_disk() {
        let bench = bench("run-disk");
        let own = std::process::id();
        bench.secrets.bind("pty-1", "tok");
        bench.secrets.set_harness(Arc::new(move |_| Some(own)));
        bench.secrets.own_any_harness();
        bench.secrets.own_any_harness();
        crate::secret_channel::serve(&bench.home, Arc::clone(&bench.secrets)).unwrap();
        bench.hold("tok", "DB_PASSWORD", CANARY);
        bench.ask("k-2", "tok", "DB_PASSWORD");
        for arguments in [
            json!({ "command": "printf %s \"$DB_PASSWORD\"", "env": ["DB_PASSWORD"] }),
            json!({ "command": "cat", "stdin": "DB_PASSWORD" }),
        ] {
            let answer = over_channel(&bench.home, &run_call(&bench.home, arguments));
            assert!(content(&answer).starts_with("[DB_PASSWORD]"), "{answer:?}");
        }
        let files = bench.files_on_disk();
        for (path, bytes) in files {
            assert!(!contains(&bytes, CANARY.as_bytes()), "{}", path.display());
            assert!(!contains(&bytes, b"c4n4ry"), "{}", path.display());
        }
    }
}
