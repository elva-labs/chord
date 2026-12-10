use super::*;
use crate::events::testing::Recorder;
use crate::scratch::Scratch;
use std::time::{Duration, Instant};

#[test]
fn a_process_s_ancestors_run_from_it_up_through_its_parents() {
    let own = std::process::id();
    let mine = ancestors(own);
    assert_eq!(mine[0], own);
    assert!(mine.len() > 1, "{mine:?}");
    #[cfg(unix)]
    {
        // A grandchild: the shell is its parent and this process the
        // shell's.
        let mut shell = std::process::Command::new("sh")
            .args(["-c", "sleep 30 & echo $!; wait"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(shell.stdout.as_mut().unwrap()),
            &mut line,
        )
        .unwrap();
        let grandchild: u32 = line.trim().parse().unwrap();
        let line = ancestors(grandchild);
        assert_eq!(&line[..3], &[grandchild, shell.id(), own], "{line:?}");
        // SAFETY: the grandchild is ours to end.
        unsafe { libc::kill(grandchild as i32, libc::SIGKILL) };
        let _ = shell.wait();
    }
}

#[cfg(unix)]
#[test]
fn the_socket_is_named_for_the_core_and_stays_within_a_socket_s_length() {
    let home = Scratch::new("channel-path");
    let path = socket_path(&home, 4242).unwrap();
    assert!(path.ends_with("secrets-4242.sock"), "{}", path.display());
    let deep = Scratch::new(&format!("channel-path-{}", "d".repeat(120)));
    let path = socket_path(&deep, 4242).unwrap();
    assert!(path.starts_with("/tmp"), "{}", path.display());
    assert!(path.as_os_str().len() <= crate::daemon::SOCKET_PATH_MOST);
    assert_eq!(socket_path(&deep, 4242).unwrap(), path, "found again");
}

#[cfg(unix)]
#[test]
fn the_sockets_of_cores_that_are_gone_are_swept_away() {
    let home = Scratch::new("channel-sweep");
    let mut gone = std::process::Command::new("true").spawn().unwrap();
    let pid = gone.id();
    gone.wait().unwrap();
    let stale = socket_path(&home, pid).unwrap();
    std::fs::write(&stale, "").unwrap();
    let secrets = Arc::new(Secrets::new(&home, Arc::new(Recorder::default())));
    serve(&home, secrets).unwrap();
    assert!(!stale.exists());
    assert!(socket_path(&home, std::process::id()).unwrap().exists());
}

#[test]
fn no_core_above_means_no_session() {
    let home = Scratch::new("channel-none");
    assert_eq!(
        connect(&home).err(),
        Some(crate::secrets::NO_SESSION.to_string())
    );
}

/// A core listening under `home`, with this process as the harness of the
/// session `tok`.
fn serving(home: &Path) -> (Arc<Secrets>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let secrets = Arc::new(Secrets::new(home, recorder.clone()));
    secrets.bind("pty-1", "tok");
    let own = std::process::id();
    secrets.set_harness(Arc::new(move |_| Some(own)));
    serve(home, Arc::clone(&secrets)).unwrap();
    (secrets, recorder)
}

fn heard(recorder: &Recorder, name: &str) -> Option<serde_json::Value> {
    recorder
        .events
        .lock()
        .unwrap()
        .iter()
        .find(|(event, _)| event == name)
        .map(|(_, payload)| payload.clone())
}

fn send(conn: &mut Conn, call: &Call) {
    let mut line = serde_json::to_vec(call).unwrap();
    line.push(b'\n');
    conn.write_all(&line).unwrap();
}

fn ask(name: &str) -> Call {
    Call {
        tool: crate::secrets::ASK_TOOL.into(),
        arguments: serde_json::json!({ "name": name, "why": "To run the migration" }),
        cwd: "/p".into(),
        session: Some("tok".into()),
        wait: None,
    }
}

#[test]
fn closing_the_channel_ends_the_call() {
    let home = Scratch::new("channel-close");
    let (secrets, recorder) = serving(&home);
    let mut conn = connect(&home).unwrap();
    send(&mut conn, &ask("DB_PASSWORD"));
    let until = Instant::now() + Duration::from_secs(10);
    let asked = loop {
        if let Some(asked) = heard(&recorder, crate::secrets::SECRET_REQUEST) {
            break asked;
        }
        assert!(Instant::now() < until, "no card");
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(conn);
    while heard(&recorder, crate::secrets::SECRET_CANCEL).is_none() {
        assert!(Instant::now() < until, "the card stayed");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        secrets.give(asked["id"].as_str().unwrap(), None),
        Err(crate::secrets::ENDED.to_string())
    );
}

#[test]
fn an_unreadable_call_is_answered_so() {
    let home = Scratch::new("channel-unreadable");
    serving(&home);
    let mut conn = connect(&home).unwrap();
    conn.write_all(b"not json\n").unwrap();
    let mut answer = Vec::new();
    std::io::BufRead::read_until(&mut std::io::BufReader::new(&conn), b'\n', &mut answer).unwrap();
    let answer: Answer = serde_json::from_slice(&answer).unwrap();
    assert_eq!(
        answer.error.as_deref(),
        Some("Chord could not read the secret call.")
    );
}

#[test]
fn a_line_longer_than_a_call_may_be_is_not_read() {
    let home = Scratch::new("channel-long");
    serving(&home);
    let mut conn = connect(&home).unwrap();
    let long = vec![b'x'; CALL_MOST + 10];
    let _ = conn.write_all(&long);
    let mut answer = Vec::new();
    let _ = conn.read_to_end(&mut answer);
    assert!(answer.is_empty(), "{}", String::from_utf8_lossy(&answer));
}

#[test]
fn a_process_in_no_session_is_refused_before_its_call_is_read() {
    let home = Scratch::new("channel-refused");
    let recorder = Arc::new(Recorder::default());
    let secrets = Arc::new(Secrets::new(&home, recorder.clone()));
    secrets.bind("pty-1", "tok");
    let mut other = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let harness = other.id();
    secrets.set_harness(Arc::new(move |_| Some(harness)));
    serve(&home, Arc::clone(&secrets)).unwrap();
    let conn = connect(&home).unwrap();
    let mut answer = Vec::new();
    std::io::BufRead::read_until(&mut std::io::BufReader::new(&conn), b'\n', &mut answer).unwrap();
    let answer: Answer = serde_json::from_slice(&answer).unwrap();
    assert_eq!(answer.error.as_deref(), Some(crate::secrets::NO_SESSION));
    let _ = other.kill();
    let _ = other.wait();
}

#[test]
fn a_call_must_be_written_whole_within_one_deadline() {
    let home = Scratch::new("channel-slow");
    let (_secrets, recorder) = serving(&home);
    let mut conn = connect(&home).unwrap();
    let mut line = serde_json::to_vec(&ask("DB_PASSWORD")).unwrap();
    line.push(b'\n');
    // Each byte comes well within the deadline, the whole line after it.
    let started = Instant::now();
    for byte in &line[..7] {
        let _ = conn.write_all(&[*byte]);
        std::thread::sleep(Duration::from_millis(1000));
    }
    assert!(started.elapsed() > CALL_WITHIN);
    let _ = conn.write_all(&line[7..]);
    let mut answer = Vec::new();
    let _ = conn.read_to_end(&mut answer);
    assert!(answer.is_empty(), "{}", String::from_utf8_lossy(&answer));
    assert!(heard(&recorder, crate::secrets::SECRET_REQUEST).is_none());
}

#[cfg(unix)]
#[test]
fn a_channel_listened_on_by_another_process_than_it_is_named_for_is_passed_over() {
    let home = Scratch::new("channel-impostor");
    let own = std::process::id();
    let parent = ancestors(own)[1];
    // This process listens where the parent's channel would be.
    let path = socket_path(&home, parent).unwrap();
    let _impostor = std::os::unix::net::UnixListener::bind(&path).unwrap();
    assert_eq!(
        connect(&home).err(),
        Some(crate::secrets::NO_SESSION.to_string())
    );
    let mine = std::os::unix::net::UnixStream::connect(&path).unwrap();
    assert!(!listens_as(&mine, parent));
    assert!(listens_as(&mine, own));
}
