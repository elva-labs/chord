//! Chord on another machine.
//!
//! `chord-remote serve` is the core with no window, spoken to over
//! stdin and stdout: one JSON object a line, requests in, answers and events
//! out, as the desktop drives its own core; nothing on this side knows it
//! is remote.
//!
//! `serve` runs the core itself and ends when stdin does, stopping what it
//! ran. On Unix, a connection whose hello asks for the daemon with
//! `daemon: true` is piped instead to `chord-remote daemon`, which outlives
//! the connection: `serve` reaches the daemon's socket, starting the daemon
//! where none answers. Either way each request gets a thread, so a slow
//! `git status` never holds up a keystroke bound for a pty, and what goes
//! out goes through the core's hub.
//!
//! `chord-remote sign-in` signs the machine in to a Chord account and
//! installs the service that keeps the daemon running, which then hosts
//! over the relay for the account's other devices; `sign-out` undoes both.
//! `update` replaces this binary with the latest release and restarts the
//! service.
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
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let service = || {
        with_service(&home, |setup| {
            if !setup.is_installed() {
                return Ok(false);
            }
            let runner = chord_core::remote_service::System;
            setup
                .start(&runner)
                .map(|()| true)
                .map_err(|e| e.to_string())
        })
        .and_then(|started| started)
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let service = || Ok(false);
    match chord_core::daemon::front(&exe, &home, hello, &service) {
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
        core.stop_clones();
        core.sign_in_cancel_all();
        core.integrated_stop_all();
        core.wait_clones();
    });
}

/// What `serve` and the daemon do first, where
/// [`chord_core::migrate::on_start`] says so: an install under the app's
/// earlier name is moved over, and the keys in `~/.ssh/authorized_keys`
/// that could only run the daemon are removed.
fn prepare(registry: &chord_core::adapter::Registry) {
    if chord_core::migrate::on_start() && migrate(registry, false) {
        unpair(false);
    }
}

/// [`unpair`] as a command someone runs does it: quietly, and where
/// [`chord_core::migrate::on_start`] says so.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn unpair_on_run() {
    if chord_core::migrate::on_start() {
        unpair(false);
    }
}

/// Removes the keys in `~/.ssh/authorized_keys` that could only run the
/// daemon, which nothing uses: another machine is reached through the
/// relay. Says so when asked to, as [`migrate`] does.
fn unpair(say: bool) -> bool {
    let Some(home) = chord_core::api::home_directory() else {
        return true;
    };
    match chord_core::ssh_leftovers::unpair(&home) {
        Ok(removed) => {
            if removed && say {
                println!("removed Chord's keys from ~/.ssh/authorized_keys");
            }
            true
        }
        Err(error) => {
            eprintln!("removing Chord's keys from ~/.ssh/authorized_keys: {error}");
            false
        }
    }
}

/// Moves an install made under the app's earlier name over, when there is
/// one: the daemon's folder and the agents' settings. Says so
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
    match chord_core::migrate::run(registry, &home, env) {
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

/// Hands `action` the service as it is set up for this user and binary.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn with_service<T>(
    home: &std::path::Path,
    action: impl FnOnce(&chord_core::remote_service::Setup<'_>) -> T,
) -> Result<T, String> {
    use chord_core::remote_service::{Platform, Setup};
    let platform = Platform::current().ok_or("no service manager for this system")?;
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map(|real| chord_core::remote_service::service_exe(&real))
        .map_err(|e| format!("no path to this program: {e}"))?;
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .map_err(|_| "USER is not set")?;
    Ok(action(&Setup {
        platform,
        home,
        config_home: config_home.as_deref(),
        uid,
        user: &user,
        exe: &exe,
    }))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn home_or_exit() -> std::path::PathBuf {
    chord_core::api::home_directory().unwrap_or_else(|| {
        eprintln!("no home directory");
        std::process::exit(1);
    })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn fail(error: impl std::fmt::Display) -> ! {
    eprintln!("{error}");
    std::process::exit(1);
}

/// `sign-in [--key]`: signs in with a device code, takes the account key by
/// pairing or, with `--key`, by typing it, and installs the service.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn sign_in(args: impl Iterator<Item = String>) {
    use chord_core::remote_service::{Linger, System, Terminal};
    let mut key = false;
    for arg in args {
        match arg.as_str() {
            "--key" => key = true,
            other => {
                eprintln!("sign-in does not take {other}");
                std::process::exit(2);
            }
        }
    }
    let home = home_or_exit();
    match chord_core::remote_signin::run_sign_in(&home, key) {
        Ok(true) => {}
        // Signed out again, having said why: no service to install.
        Ok(false) => std::process::exit(1),
        Err(error) => fail(error),
    }
    if let Err(error) = chord_core::relay_host::machine_id(&home) {
        fail(format!("could not keep this machine's id: {error}"));
    }
    match with_service(&home, |setup| setup.install(&System, &Terminal)) {
        Ok(Ok(linger)) => {
            println!("The service keeps Chord running here, open to the account's other devices.");
            if linger == Linger::Declined {
                println!("It stops when you log out.");
            }
        }
        Ok(Err(error)) => fail(format!(
            "signed in, but the service could not be installed: {error}"
        )),
        Err(error) => fail(format!(
            "signed in, but the service could not be installed: {error}"
        )),
    }
}

/// `sign-out`: stops the daemon and its sessions, removes the service, and
/// signs out of the account.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn sign_out() {
    use chord_core::remote_service::System;
    let home = home_or_exit();
    // Asked over its socket, the daemon stops its sessions before it ends;
    // the service manager would only send it a signal.
    if let Err(error) = chord_core::daemon::stop(&home) {
        eprintln!("the daemon could not be stopped: {error}");
    }
    match with_service(&home, |setup| setup.uninstall(&System)) {
        Ok(Ok(())) => {}
        Ok(Err(error)) => eprintln!("the service could not be removed: {error}"),
        Err(error) => eprintln!("the service could not be removed: {error}"),
    }
    if let Err(error) = chord_core::remote_signin::run_sign_out(&home) {
        fail(error);
    }
}

/// `status`: the daemon's own status as JSON, as on any machine, with
/// `account`, what this machine is in the account, and `relay`, what the
/// daemon says of its hosting over the relay, added where the machine is in
/// an account.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn remote_status() {
    let home = home_or_exit();
    let account = match chord_core::remote_signin::client(&home)
        .and_then(|client| chord_core::remote_signin::status(&client))
    {
        Ok(account) => account,
        Err(error) => {
            eprintln!("{error}");
            None
        }
    };
    let Some(account) = account else {
        return status();
    };
    let mut value = match chord_core::daemon::status(&home) {
        Ok(Some(status)) => status,
        Ok(None) => serde_json::json!({ "running": false }),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    value["account"] = serde_json::json!({
        "account": account.account,
        "device": account.device,
        "login": account.login,
        "signed_in": account.signed_in,
        "registered": account.registered,
    });
    match chord_core::daemon::relay_status(&home) {
        Ok(Some(relay)) => value["relay"] = relay,
        Ok(None) => {}
        Err(error) => eprintln!("{error}"),
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&value).unwrap_or_default()
    );
}

/// `update [--version <tag>] [--channel stable|beta] [--force]`: replaces
/// this binary with a release of its channel and restarts the service,
/// asking first when sessions run. A channel given is kept for later
/// updates.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn update(args: impl Iterator<Item = String>) {
    use chord_core::remote_service::{Prompt, System, Terminal};
    use chord_core::remote_update::{Channel, Options, Outcome};
    let mut options = Options::default();
    let mut asked = None;
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" => match args.next() {
                Some(version) => options.version = Some(version),
                None => {
                    eprintln!("--version takes a release tag");
                    std::process::exit(2);
                }
            },
            "--channel" => match args.next().as_deref().and_then(Channel::parse) {
                Some(channel) => asked = Some(channel),
                None => {
                    eprintln!("--channel takes stable or beta");
                    std::process::exit(2);
                }
            },
            "--force" => options.force = true,
            other => {
                eprintln!("update does not take {other}");
                std::process::exit(2);
            }
        }
    }
    let home = home_or_exit();
    let outcome = update_on_disk(&home, asked, options);
    match outcome {
        Ok(Outcome::Updated { from, to }) => {
            println!("updated from {from} to {to}");
            let busy = chord_core::daemon::status(&home)
                .ok()
                .flatten()
                .is_some_and(|status| {
                    status["ptys"].as_u64().unwrap_or(0)
                        + status["integrated"].as_u64().unwrap_or(0)
                        > 0
                });
            let installed = with_service(&home, |setup| setup.is_installed()).unwrap_or(false);
            if !installed {
                return;
            }
            if busy && !Terminal.confirm("Restarting stops the sessions running here. Restart now?")
            {
                println!("the new build starts with the next restart");
                return;
            }
            // Asked over its socket, whichever daemon runs stops its
            // sessions and ends. The service is then restarted, so the new
            // build runs even where a daemon of the old one was waiting for
            // the lock; nothing runs in it yet for the restart to cut off.
            if let Err(error) = chord_core::daemon::stop(&home) {
                fail(error);
            }
            match with_service(&home, |setup| setup.restart(&System)) {
                Ok(Ok(())) => println!("restarted the service"),
                Ok(Err(error)) => fail(error),
                Err(error) => fail(error),
            }
        }
        Ok(Outcome::Current { version }) => println!(
            "{version} is the latest on the {} channel",
            chord_core::remote_update::resolve_channel(&home, asked, env!("CARGO_PKG_VERSION"))
                .name()
        ),
        Ok(Outcome::Refused(why)) => fail(why),
        Err(error) => fail(error),
    }
}

/// Puts a release of the binary's channel, or of `asked` where given and
/// then kept for later updates, over this binary on the disk. What runs
/// goes on running the build it started with.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn update_on_disk(
    home: &std::path::Path,
    asked: Option<chord_core::remote_update::Channel>,
    mut options: chord_core::remote_update::Options,
) -> Result<chord_core::remote_update::Outcome, String> {
    use chord_core::remote_update::{
        keep_channel, resolve_channel, Digest, Https, Machine, Outcome, Spawn, Update,
    };
    options.channel = resolve_channel(home, asked, env!("CARGO_PKG_VERSION"));
    let exe = std::env::current_exe().map_err(|e| format!("no path to this program: {e}"))?;
    let machine = Machine::current().ok_or("no release is built for this machine")?;
    let fetch = Https::new();
    let update = Update {
        fetch: &fetch,
        probe: &Spawn,
        verify: &[&Digest],
        machine,
        current: env!("CARGO_PKG_VERSION"),
        exe: &exe,
    };
    let outcome = update.run(&options).map_err(|e| e.to_string())?;
    if matches!(outcome, Outcome::Updated { .. } | Outcome::Current { .. }) {
        if let Err(error) = keep_channel(home, options.channel) {
            eprintln!(
                "could not keep the {} channel: {error}",
                options.channel.name()
            );
        }
    }
    Ok(outcome)
}

/// `daemon [--service]`: the daemon, run by the service with `--service`,
/// hosting over the relay while the machine is signed in. One `serve`
/// started hosts when the service's daemon, waiting for its lock, asks.
#[cfg(unix)]
fn daemon(args: impl Iterator<Item = String>) -> i32 {
    let mut service = false;
    for arg in args {
        match arg.as_str() {
            "--service" => service = true,
            other => {
                eprintln!("daemon does not take {other}");
                return 2;
            }
        }
    }
    let registry =
        chord_core::adapter::Registry::with_manifests(chord_core::api::home_directory().as_deref());
    prepare(&registry);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let host: Option<chord_core::daemon::StartHost> =
        chord_core::api::home_directory().map(|home| -> chord_core::daemon::StartHost {
            Box::new(move |served| {
                let restart = {
                    let served = std::sync::Arc::clone(served);
                    std::sync::Arc::new(move || served.restart())
                        as std::sync::Arc<dyn Fn() + Send + Sync>
                };
                let update: chord_core::relay_host::UpdateHere = {
                    let home = home.clone();
                    std::sync::Arc::new(move || {
                        use chord_core::remote_update::{Options, Outcome};
                        match update_on_disk(&home, None, Options::default())? {
                            Outcome::Updated { to, .. } => Ok(Some(to)),
                            Outcome::Current { .. } => Ok(None),
                            Outcome::Refused(why) => Err(why),
                        }
                    })
                };
                chord_core::relay_host::start(&home, served, Some(restart), Some(update))
            })
        });
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let host = None;
    chord_core::daemon::run_with(registry, service, host)
}

fn main() {
    // A run's askpass helper answers before anything else is read: it is
    // started for each password prompt.
    if std::env::args().nth(1).as_deref() == Some("askpass") {
        let prompt = std::env::args().skip(2).collect::<Vec<_>>().join(" ");
        std::process::exit(chord_core::secrets::askpass(&prompt));
    }
    if std::env::args().nth(1).as_deref() == Some("push-gate") {
        let home = std::path::PathBuf::from(std::env::args_os().nth(2).unwrap_or_default());
        let token = std::env::args().nth(3).unwrap_or_default();
        let registry = chord_core::adapter::Registry::with_manifests(Some(&home));
        use std::io::Read;
        let mut refs = Vec::new();
        let result = std::io::stdin()
            .read_to_end(&mut refs)
            .map_err(|e| e.to_string())
            .and_then(|_| chord_core::run::check_push(&registry, &home, &token, &refs));
        if let Err(reason) = result {
            eprintln!("{reason}");
            std::process::exit(1);
        }
        return;
    }
    let registry =
        chord_core::adapter::Registry::with_manifests(chord_core::api::home_directory().as_deref());
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("serve") => {
            prepare(&registry);
            serve(registry)
        }
        #[cfg(unix)]
        Some("daemon") => {
            drop(registry);
            std::process::exit(daemon(args))
        }
        #[cfg(unix)]
        Some("stop") => stop(),
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        Some("status") => {
            unpair_on_run();
            remote_status()
        }
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
        Some("status") => status(),
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        Some("sign-in") => {
            unpair_on_run();
            sign_in(args)
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        Some("sign-out") => sign_out(),
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        Some("update") => {
            unpair_on_run();
            update(args)
        }
        Some("migrate") => {
            if !(migrate(&registry, true) && unpair(true)) {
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
                eprintln!("usage: chord-remote serve | daemon [--service] | sign-in [--key] | sign-out | status | update [--version <tag>] [--channel stable|beta] [--force] | stop | migrate | mcp | reports | askpass <prompt> | version");
            } else {
                eprintln!("usage: chord-remote serve | migrate | mcp | reports | version");
            }
            std::process::exit(2);
        }
    }
}
