//! Chord on another machine.
//!
//! `chord-remote serve` is the core with no window, spoken to over
//! stdin and stdout: one JSON object a line, requests in, answers and events
//! out. The desktop app starts it over SSH and drives it exactly as it
//! drives its own core; nothing on this side knows it is remote.
//!
//! `serve` runs the core itself and ends when stdin does, stopping what it
//! ran. On Unix, a connection whose hello asks for the daemon with
//! `daemon: true` is piped instead to `chord-remote daemon`, which outlives
//! the connection: `serve` reaches the daemon's socket, starting the daemon
//! where none answers. Either way each request gets a thread, so a slow
//! `git status` never holds up a keystroke bound for a pty, and what goes
//! out goes through the core's hub.
//!
//! `chord-remote askpass <prompt>` is the helper a `secret_run` with
//! `askpass` points ssh, sudo and git at: it asks the core that runs the
//! command for the secret and prints it for a password prompt.

use std::io::BufRead;
use std::sync::{Arc, Once};
use std::time::Duration;

use chord_core::hub::{Hub, Limits};
use chord_core::protocol::Request;
use chord_core::Core;

/// How long what is queued for stdout may take to go out once stdin ends.
const LAST_WORDS: Duration = Duration::from_secs(5);

/// Runs the core in this process with stdout as the hub's one client,
/// until stdin ends: `first`, the line already read, and then the rest.
fn inline(registry: chord_core::adapter::Registry, first: String, rest: impl BufRead) {
    let hub = Hub::new(Limits::default());
    let core = Arc::new(Core::with_registry(hub.clone(), registry));
    if let Err(error) = core.start() {
        eprintln!("session log: {error}");
    }
    // Stdout is the one client. One that falls so far behind that the hub
    // cuts it off has lost what it was sent, so the daemon ends as it would
    // at the end of stdin. It hears every event from the first, those the
    // core emitted while starting included.
    let cut_off = {
        let core = Arc::clone(&core);
        Box::new(move || {
            std::thread::spawn(move || {
                eprintln!("the desktop fell too far behind");
                stop_all(&core);
                std::process::exit(1);
            });
        })
    };
    let (client, _) = hub.connect(Box::new(std::io::stdout()), Some(cut_off), Some(0));

    let lines = std::iter::once(Ok(first)).chain(rest.lines());
    for line in lines {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(error) => {
                eprintln!("not a request: {error}");
                continue;
            }
        };
        let core = Arc::clone(&core);
        let hub = Arc::clone(&hub);
        std::thread::spawn(move || hub.serve(&core, client, request));
    }
    stop_all(&core);
    hub.flush(client, LAST_WORDS);
}

/// Reads the connection's first line, and serves it and the rest here or
/// through the daemon as it asks.
fn serve(registry: chord_core::adapter::Registry) {
    let mut stdin = std::io::stdin().lock();
    let mut first = String::new();
    if stdin.read_line(&mut first).is_err() {
        first.clear();
    }
    #[cfg(unix)]
    if chord_core::daemon::asks_for_daemon(&first) {
        drop(registry);
        front(&first, stdin);
        return;
    }
    inline(registry, first, stdin)
}

/// Pipes stdio to the daemon, started where none runs, `hello` first.
#[cfg(unix)]
fn front(hello: &str, stdin: std::io::StdinLock<'static>) {
    let (Some(home), Ok(exe)) = (chord_core::api::home_directory(), std::env::current_exe()) else {
        eprintln!("no home directory, or no path to this program");
        std::process::exit(1);
    };
    // Stdin's buffer is the process's own, so the pipe's own lock on it
    // reads on from where this one stopped.
    drop(stdin);
    match chord_core::daemon::front(&exe, &home, hello) {
        Ok((stream, heard)) => chord_core::daemon::pipe(stream, &heard),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// Stops the daemon and every session it runs, for someone at the machine.
#[cfg(unix)]
fn stop() {
    let Some(home) = chord_core::api::home_directory() else {
        eprintln!("no home directory");
        std::process::exit(1);
    };
    match chord_core::daemon::stop(&home) {
        Ok(true) => println!("stopped the daemon and its sessions"),
        Ok(false) => println!("no daemon runs"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// Says whether the daemon runs, and what it runs.
#[cfg(unix)]
fn status() {
    let Some(home) = chord_core::api::home_directory() else {
        eprintln!("no home directory");
        std::process::exit(1);
    };
    match chord_core::daemon::status(&home) {
        Ok(Some(status)) => println!(
            "{}",
            serde_json::to_string_pretty(&status).unwrap_or_default()
        ),
        Ok(None) => println!("no daemon runs"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// The desktop is gone: no agent or sign-in is left running for it. Runs
/// once, whichever of stdin's end and a cut-off comes first.
fn stop_all(core: &Core) {
    static STOPPED: Once = Once::new();
    STOPPED.call_once(|| {
        core.sign_in_cancel_all();
        core.integrated_stop_all();
    });
}

/// `connect [--host <address>] [--port <n>]`: pairs this machine with a
/// desktop by printing a token to paste there.
fn connect(args: impl Iterator<Item = String>) {
    let mut host = None;
    let mut port = 22u16;
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--host" => host = args.next(),
            "--port" => {
                port = match args.next().and_then(|p| p.parse().ok()) {
                    Some(port) => port,
                    None => {
                        eprintln!("--port takes a number");
                        std::process::exit(2);
                    }
                }
            }
            other => {
                eprintln!("connect does not take {other}");
                std::process::exit(2);
            }
        }
    }
    let Some(home) = chord_core::api::home_directory() else {
        eprintln!("no home directory");
        std::process::exit(1);
    };
    match chord_core::pair::connect(&home, &chord_core::pair::own_path(), host, port) {
        Ok(token) => {
            let addresses = chord_core::pair::Pairing::decode(&token)
                .map(|pairing| pairing.addresses().join(", "))
                .unwrap_or_default();
            println!("Paste this into Chord, under Remote:");
            println!();
            println!("{token}");
            println!();
            println!("It reaches this machine at {addresses}, trying each in turn, on port {port}. It holds a key that can run this daemon here and nothing else. To take it back, remove the chord line from ~/.ssh/authorized_keys.");
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// Moves an install made under the app's earlier name over, when there is
/// one: the daemon's folder, the pairings and the agents' settings. Says so
/// when asked to, on stdout, which `serve` keeps for the protocol, and
/// says whether it went through; why not goes to stderr.
fn migrate(registry: &chord_core::adapter::Registry, say: bool) -> bool {
    let Some(home) = chord_core::api::home_directory() else {
        return true;
    };
    if !chord_core::migrate::needed(&home) {
        if say {
            println!("nothing to move");
        }
        return true;
    }
    let env = &chord_core::env::environment().vars;
    match chord_core::migrate::run(registry, &home, Some(&chord_core::pair::own_path()), env) {
        Ok(Some(note)) => {
            if say {
                println!(
                    "moved the earlier install over; {} says what changed",
                    note.display()
                );
            }
            true
        }
        Ok(None) => true,
        Err(error) => {
            eprintln!("moving the earlier install over: {error}");
            false
        }
    }
}

fn main() {
    // A run's askpass helper answers before anything else is read: it is
    // started for each password prompt.
    if std::env::args().nth(1).as_deref() == Some("askpass") {
        let prompt = std::env::args().skip(2).collect::<Vec<_>>().join(" ");
        std::process::exit(chord_core::secrets::askpass(&prompt));
    }
    let registry =
        chord_core::adapter::Registry::with_manifests(chord_core::api::home_directory().as_deref());
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("serve") => {
            if chord_core::migrate::on_start() {
                migrate(&registry, false);
            }
            serve(registry)
        }
        #[cfg(unix)]
        Some("daemon") => {
            if chord_core::migrate::on_start() {
                migrate(&registry, false);
            }
            std::process::exit(chord_core::daemon::run(registry))
        }
        #[cfg(unix)]
        Some("stop") => stop(),
        #[cfg(unix)]
        Some("status") => status(),
        Some("connect") => {
            if chord_core::migrate::on_start() {
                migrate(&registry, true);
            }
            connect(args)
        }
        Some("migrate") => {
            if !migrate(&registry, true) {
                std::process::exit(1);
            }
        }
        Some("mcp") => match chord_core::api::home_directory() {
            Some(home) => chord_core::mcp::serve(&registry, &home),
            None => {
                eprintln!("no home directory");
                std::process::exit(1);
            }
        },
        // Run by a prompt hook, whose output the agent reads: with no home
        // there is nothing to say, and saying nothing lets the prompt go.
        Some("reports") => {
            if let Some(home) = chord_core::api::home_directory() {
                chord_core::mcp::prompt_hook(&home);
            }
        }
        Some("--version" | "version") => println!("{}", env!("CARGO_PKG_VERSION")),
        command => {
            if let Some(handler) = registry
                .adapters()
                .filter_map(|harness| harness.installer())
                .flat_map(|installer| installer.hook_commands())
                .find(|handler| Some(handler.name) == command)
            {
                let home = chord_core::api::home_directory();
                let status = (handler.run)(&registry, home.as_deref(), &args.collect::<Vec<_>>());
                std::process::exit(status);
            }
            if cfg!(unix) {
                eprintln!("usage: chord-remote serve | daemon | stop | status | connect [--host <address>] [--port <n>] | migrate | mcp | reports | askpass <prompt> | version");
            } else {
                eprintln!("usage: chord-remote serve | connect [--host <address>] [--port <n>] | migrate | mcp | reports | version");
            }
            std::process::exit(2);
        }
    }
}
