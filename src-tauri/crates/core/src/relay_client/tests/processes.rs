//! The parent owns the broker and both scratch homes. Each child runs one
//! relay runner. Only test commands and observations travel on the pipes.
use super::*;
use crate::account_crypto::device::DeviceSecrets;
use crate::events::Sink;
use crate::relay::fake_broker::Traffic;
use crate::relay_host::test_support::{id, machine_with_keys};
use base64::Engine;
use chord_link::relay::direct::driver::TestNetwork;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{atomic::Ordering::SeqCst, mpsc};

const CHILD: &str = "CHORD_DIRECT_TEST_ENDPOINT";
const MAC: u8 = 1;
const PHONE: u8 = 2;

struct Endpoint {
    process: Child,
    replies: mpsc::Receiver<u64>,
    reader: Option<std::thread::JoinHandle<()>>,
    traffic: Arc<Mutex<Traffic>>,
    _home: Scratch,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Endpoint {
    fn start(broker: &Broker, device: u8, direct: bool) -> Self {
        let home = Scratch::new("direct-process");
        broker.allow(account(), id(device), "test");
        let traffic = broker.limit(id(device));
        let test = concat!(module_path!(), "::direct_between_processes");
        let process = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test.split_once("::").unwrap().1, "--nocapture"])
            .env(CHILD, format!("{} {device} {direct}", broker.port))
            .env("TMPDIR", home.path())
            .env("TMP", home.path())
            .env("TEMP", home.path())
            .env(crate::adapter::HOME_VAR, home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (send, replies) = mpsc::channel();
        let mut endpoint = Self {
            process,
            replies,
            reader: None,
            traffic,
            _home: home,
        };
        let stdout = endpoint.process.stdout.take().unwrap();
        endpoint.reader = Some(std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(reply) = line.strip_prefix("endpoint ") {
                    let _ = send.send(reply.parse().unwrap());
                }
            }
        }));
        endpoint.reply("startup");
        endpoint
    }

    fn reply(&self, command: &str) -> u64 {
        self.replies
            .recv_timeout(2 * PATIENCE)
            .unwrap_or_else(|e| panic!("waiting for {command}: {e}"))
    }

    fn tell(&mut self, command: &str) {
        writeln!(self.process.stdin.as_mut().unwrap(), "{command}").unwrap();
    }

    fn ask(&mut self, command: &str) -> u64 {
        self.tell(command);
        self.reply(command)
    }

    fn kill(&mut self) {
        self.process.kill().unwrap();
        assert!(!self.process.wait().unwrap().success());
    }

    fn data(&self) -> Vec<u64> {
        self.traffic
            .lock()
            .unwrap()
            .frames
            .iter()
            .map(|&(n, _)| n)
            .filter(|&n| n < 1 << 63)
            .collect()
    }

    fn bytes(&self) -> usize {
        self.traffic.lock().unwrap().bytes
    }
}

fn pair(broker: &Broker, direct: bool) -> (Endpoint, Endpoint) {
    let mut mac = Endpoint::start(broker, MAC, direct);
    let mut phone = Endpoint::start(broker, PHONE, direct);
    mac.ask("ready");
    phone.ask("ready");
    (mac, phone)
}

fn transfer(upload: bool, direct: bool) {
    let broker = Broker::scoped();
    let (mut mac, mut phone) = pair(&broker, direct);
    let (sender, receiver) = if upload {
        (&mut phone, &mut mac)
    } else {
        (&mut mac, &mut phone)
    };
    let before = sender.bytes() + receiver.bytes();
    let start = Instant::now();
    let mut arrivals = Vec::new();
    let mut counters = Vec::new();
    for n in 1..=6 {
        if n == 4 && direct {
            // Confirm the entire first image before a failure can replay it.
            sender.ask(&format!("confirmed {}", counters[1]));
            receiver.ask("cut");
        }
        // A phone upload waits for a ping reply. Time delivery at the Mac
        // independently of the return trip.
        sender.tell(&format!("send {n}"));
        counters.push(receiver.ask(&format!("receive {n}")));
        arrivals.push(Instant::now());
        sender.reply("send");
        if n == 4 && direct {
            receiver.ask("cut-observed");
            sender.ask("failed");
        }
    }
    let longest = arrivals.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    let first = arrivals[1] - start;
    let total = sender.bytes() + receiver.bytes() - before;
    phone.ask("close");
    mac.ask("detached");
    let data = if upload { phone.data() } else { mac.data() };
    if direct {
        // Lines 1 and 2 have separate submissions. Every number after
        // line 1 through completion of line 2 belongs to the first PNG.
        let image = counters[0] + 1..=counters[1];
        assert!(counters[1] > counters[0] + 1);
        assert!(
            counters[3] > counters[2],
            "no part of the second PNG arrived on the link"
        );
        assert!(
            data.iter().all(|n| !image.contains(n)),
            "image {image:?} on relay {data:?}"
        );
        assert!(data.iter().any(|n| n > image.end()), "no fallback");
    } else {
        assert!(!data.is_empty());
    }
    println!("upload={upload} direct={direct} relay={total} first={first:?} longest={longest:?}");
}

fn lost_process(kill_phone: bool) {
    let broker = Broker::scoped();
    let (mut mac, mut phone) = pair(&broker, true);
    let (victim, survivor) = if kill_phone {
        (&mut phone, &mut mac)
    } else {
        (&mut mac, &mut phone)
    };
    let before = survivor.data();
    victim.kill();
    survivor.ask("failed");
    if kill_phone {
        // The Mac's silence limit starts with unconfirmed output.
        survivor.ask("send 1");
    }
    until(
        "the survivor's data or foreground probe reached the broker",
        || survivor.data().len() > before.len(),
    );
    if kill_phone {
        survivor.ask("expire 30");
    } else {
        survivor.ask("alive 50");
        let probe = survivor.data();
        let _restarted = Endpoint::start(&broker, MAC, true);
        until("the ping replayed after the Mac returned", || {
            survivor.data().len() > probe.len()
        });
        survivor.ask("expire 10");
    }
}

#[test]
fn a_foreground_check_starts_the_reply_clock_when_the_mac_stays_gone() {
    let broker = Broker::scoped();
    let (mut mac, mut phone) = pair(&broker, true);
    let before = phone.data().len();
    mac.kill();
    phone.ask("failed");
    until("the failure ping reached the broker", || {
        phone.data().len() > before
    });
    phone.ask("alive 50");
    phone.ask("foreground");
    phone.ask("expire 10");
}

#[test]
fn direct_between_processes() {
    if let Ok(args) = std::env::var(CHILD) {
        let mut fields = args.split_whitespace();
        child(
            fields.next().unwrap().parse().unwrap(),
            fields.next().unwrap().parse::<u8>().unwrap() == MAC,
            fields.next().unwrap().parse().unwrap(),
        );
        return;
    }
    for upload in [false, true] {
        transfer(upload, false);
        transfer(upload, true);
        lost_process(upload);
    }
}

// Both processes construct the same two certified test devices.
fn device(seed: u8) -> Machine {
    let keys = DeviceKeys::from_secrets(&DeviceSecrets {
        dsk_ed25519: Zeroizing::new([seed; 32]),
        dsk_ml_dsa: Zeroizing::new([seed + 2; 32]),
        dxk: Zeroizing::new([seed + 4; 32]),
    });
    machine_with_keys(seed, &ask(1), keys)
}

fn line(n: u64) -> Value {
    if !matches!(n, 2 | 4) {
        return json!({"number": n});
    }
    // A PNG with enough entropy to occupy several sealed frames after zstd.
    use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
    let mut state = n + 1;
    let pixels: Vec<_> = (0..288 * 256 * 3)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&pixels, 288, 256, ExtendedColorType::Rgb8)
        .unwrap();
    json!({"number": n, "image": base64::engine::general_purpose::STANDARD.encode(png)})
}

fn child(port: u16, host: bool, direct: bool) {
    crate::scratch::isolate();
    let (mac, phone) = (device(MAC), device(PHONE));
    let reading = fake(
        if host { &mac } else { &phone },
        "test",
        port,
        RelayState::On,
        listed(&[&mac, &phone]),
    );
    let home = std::env::temp_dir();
    let (send, lines) = mpsc::channel();
    let mut desktop = Desktop::default();
    desktop.delivered = Some(send);
    let client = RelayClient(chord_link::relay_client::RelayClient::start(
        Arc::new(reading),
        desktop,
        vec![Carrier::PlainTcp],
        map_path(&home),
        removals_path(&home),
        Arc::new(chord_link::relay_client::NoRecords),
        Arc::new(|| {}),
    ));
    until("relay connection", || {
        client.standing() == Standing::Connected
    });
    let hub = host.then(desktop_hub);
    if let Some((served, _, _)) = &hub {
        client.host(Some(Hosting {
            account: account(),
            served: served.clone(),
            machine: HERE_MACHINE.into(),
        }));
    }
    let net = TestNetwork::default();
    if direct {
        // Only the route lookup uses this neighbouring address. Both
        // processes bind the Mac's own address and talk only to each other.
        #[cfg(target_os = "macos")]
        if let Ok(peer) = std::env::var("CHORD_TEST_LAN_ROUTE") {
            let binding = chord_link::relay::direct::addresses::listener(peer.parse().unwrap())
                .expect("a directly connected private interface");
            assert!(net.local.set(binding).is_ok());
        }
        client.tell(Event::DirectForTest {
            host,
            network: net.clone(),
        });
    }

    let (events, heard) = mpsc::channel();
    let (closed, ended) = mpsc::channel();
    let connection = Connection::unopened(Box::new(move |name, payload| {
        if name == "numbered" {
            let _ = events.send(payload);
        } else if name == crate::client::CLOSED {
            let _ = closed.send(());
        }
    }));
    if !host {
        until("openable Mac", || {
            client
                .heard()
                .get(&mac.id)
                .is_some_and(|h| h.openable && h.online)
        });
        connection.reopen_carried(client.open(mac.id).unwrap());
        let reply = connection
            .hello(
                json!({
                    "client":"regular", "label":"opening",
                    "protocol":[RANGE.oldest,RANGE.newest], "can":["frameRepair"]
                }),
                PATIENCE,
            )
            .unwrap();
        assert_eq!(reply["machine"], HERE_MACHINE);
    }
    let payloads: Vec<_> = (0..=6).map(line).collect();
    let numbered = |line: String| {
        let mut request: Value = serde_json::from_str(&line).unwrap();
        request["params"].get("number")?;
        Some(request["params"].take())
    };
    println!("\nendpoint 0");
    for command in std::io::stdin().lock().lines() {
        let command = command.unwrap();
        let (action, arg) = command.split_once(' ').unwrap_or((&command, "0"));
        let n: usize = arg.parse().unwrap();
        match action {
            "ready" => {
                if direct {
                    until("link joined", || net.linked.load(SeqCst));
                }
                if host {
                    until("one session", || client.attached().len() == 1);
                }
            }
            "send" => {
                if let Some((_, sink, _)) = &hub {
                    sink.emit("numbered", payloads[n].clone());
                } else {
                    connection
                        .call_within("ping", payloads[n].clone(), PATIENCE)
                        .unwrap();
                }
            }
            "receive" => {
                let received = if host {
                    loop {
                        if let Some(value) = numbered(lines.recv_timeout(PATIENCE).unwrap()) {
                            break value;
                        }
                    }
                } else {
                    heard.recv_timeout(PATIENCE).unwrap()
                };
                assert!(
                    received == payloads[n],
                    "expected line {n}, got {}",
                    received["number"]
                );
            }
            "confirmed" => until("first image confirmed", || {
                net.confirmed.load(SeqCst) >= n as u64
            }),
            "cut" => net.cut_at_part.store(true, SeqCst),
            "cut-observed" => assert!(!net.cut_at_part.load(SeqCst)),
            "failed" => until("socket failure", || {
                net.failures.load(SeqCst) == 1
                    && net.workers.load(SeqCst) == 0
                    && !net.linked.load(SeqCst)
            }),
            "foreground" => {
                let journal = home.join("remote/relay-events.log");
                let count = |event: &str| {
                    std::fs::read_to_string(&journal)
                        .unwrap_or_default()
                        .lines()
                        .filter(|line| line.split(' ').nth(1) == Some(event))
                        .count()
                };
                // "alive" moves the clock past the wait for a stalled
                // stream. A connection renewed during the check answers in
                // its place, so the check starts on the one that stays.
                until("the stalled stream was renewed", || {
                    count("renewed") >= count("stream-renewal")
                });
                client.check();
                until("the broker answered the foreground check", || {
                    count("check-answered") > 0
                });
            }
            "alive" | "expire" => {
                if !host {
                    assert_eq!(net.probes.load(SeqCst), 1);
                }
                let (reply, count) = mpsc::channel();
                client.tell(Event::DrainForTest(Duration::from_secs(n as u64), reply));
                let alive = action == "alive";
                assert_eq!(count.recv_timeout(PATIENCE).unwrap(), usize::from(alive));
                if alive {
                    assert!(connection.is_alive());
                } else if host {
                    assert!(client.attached().is_empty());
                } else {
                    ended.recv_timeout(PATIENCE).unwrap();
                    assert!(!connection.is_alive());
                }
            }
            "close" => {
                // The reply follows all preceding events on the same stream.
                connection
                    .call_within("ping", Value::Null, PATIENCE)
                    .unwrap();
                connection.close();
                ended.recv_timeout(PATIENCE).unwrap();
            }
            "detached" => until("Mac detached", || client.attached().is_empty()),
            _ => panic!("unknown command {command}"),
        }
        if matches!(action, "close" | "detached") {
            assert!(lines.try_iter().filter_map(numbered).next().is_none());
            assert!(heard.try_recv().is_err());
        }
        println!("endpoint {}", net.received.load(SeqCst));
    }
    client.stop();
}
