use super::*;

// Run alone with --include-ignored so the test core gets a scratch home.
#[test]
#[ignore = "manual relay latency measurement"]
fn measure_relay_latency() {
    assert!(!crate::scratch::runs_the_users_own());
    let world = desktops();
    world.host();
    let dir = world._scratch.path();
    let project = dir.join("demo");
    let folder = crate::claude_records::directory_for(dir, &project);
    std::fs::create_dir_all(&folder).unwrap();
    let mut transcript = String::new();
    for i in 1..=240 {
        let parent = if i == 1 {
            String::new()
        } else {
            format!("u{}", i - 1)
        };
        let row = json!({
            "type":"user", "uuid":format!("u{i}"), "parentUuid":parent,
            "timestamp":"2026-03-04T10:00:00Z",
            "message":{"role":"user","content":format!("message {i} {}", "hello ".repeat(100))}
        });
        transcript.push_str(&row.to_string());
        transcript.push('\n');
    }
    let file = folder.join("s1.jsonl");
    std::fs::write(&file, transcript).unwrap();
    let params = json!({"agent":"claude-code","project":project,"session":"s1",
        "configDir":dir,"imagesApart":true,"part":{}});
    let names = ["open", "ping", "history", "hub", "spawn", "read", "local"];
    let mut samples = names.map(|_| Vec::new());
    let start = Instant::now();
    for i in 0..=30 {
        let now = Instant::now();
        let (peer, _) = world.open();
        let open = now.elapsed();
        let now = Instant::now();
        peer.call("ping", Value::Null).unwrap();
        let ping = now.elapsed();
        let now = Instant::now();
        let page = peer.call("integrated_history", params.clone()).unwrap();
        let history = now.elapsed();
        assert!(!page["items"].as_array().unwrap().is_empty());
        assert_eq!(page["part"]["missing"], false);
        let now = Instant::now();
        world.served.hub.attached();
        let lock = now.elapsed();
        peer.close();
        let now = Instant::now();
        let wake = std::thread::spawn(move || now.elapsed()).join().unwrap();
        let now = Instant::now();
        std::fs::read(&file).unwrap();
        let read = now.elapsed();
        let now = Instant::now();
        crate::protocol::dispatch(
            &world.served.core,
            "integrated_history",
            params.clone(),
            |_| Box::new(|_| true),
        )
        .unwrap();
        let local = now.elapsed();
        if i > 0 {
            for (column, value) in samples
                .iter_mut()
                .zip([open, ping, history, lock, wake, read, local])
            {
                column.push(value.as_secs_f64() * 1000.);
            }
        }
        if i > 0 && start.elapsed() > Duration::from_secs(22) {
            break;
        }
    }
    for (name, mut times) in names.into_iter().zip(samples) {
        times.sort_by(f64::total_cmp);
        let n = times.len();
        eprintln!(
            "{name} n={n} median={:.3} p95={:.3} ms",
            times[(n - 1) / 2],
            times[(95 * n).div_ceil(100) - 1]
        );
    }
}
