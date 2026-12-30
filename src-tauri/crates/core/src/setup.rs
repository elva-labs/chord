//! What this machine has of what the app needs: an agent to run, one of
//! the harnesses described, and git for worktrees and diffs. Each is looked
//! up on the login shell's PATH, asked for its version, and for an agent,
//! looked at for the credentials a sign-in leaves behind. Nothing here starts a
//! conversation, spends usage or reaches the network.
//!
//! The welcome's own state is a file of its own beside the settings,
//! `welcome.json`, which a version that has no welcome never reads.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{adapter, env, newer_keys};

/// How long a program has to answer: to say its version, or whether the
/// developer tools or a keychain item are there. A program that takes
/// longer is stopped and its answer counts as none.
const DEADLINE: Duration = Duration::from_secs(5);

/// How long output that is still on its way is waited for once a program
/// has exited, however little of the deadline is left.
const LAST_OUTPUT: Duration = Duration::from_millis(250);

/// One thing the app looks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    /// A harness's id, or `git`.
    pub id: String,
    /// What the user knows it as.
    pub name: String,
    /// The program looked up on the PATH.
    pub binary: String,
    /// True for the agents, one of which the app needs.
    pub agent: bool,
    /// Where the program was found, when it was.
    pub path: Option<String>,
    /// The version it reports, as dotted numbers.
    pub version: Option<String>,
    /// For a found agent, whether credentials of a sign-in are there. None
    /// for git, for an agent that was not found, and for one whose
    /// credentials are kept where they cannot be looked for.
    pub signed_in: Option<bool>,
    /// The oldest version Chord's conversations need, for a found agent
    /// whose version is older than that. None otherwise, and for an agent no
    /// oldest version is held to.
    pub older_than: Option<String>,
    /// How to install it on this platform.
    pub install: Install,
}

/// A command that installs a program, for the platforms that have one, and
/// the page that says more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    pub command: Option<String>,
    pub link: String,
}

/// Every check, in the order they are shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub checks: Vec<Check>,
    /// False when the login shell could not be read, so a program that was
    /// not found may be there all the same.
    pub from_login_shell: bool,
}

impl Setup {
    /// Whether an agent the app can run was found.
    pub fn agent_found(&self) -> bool {
        self.checks
            .iter()
            .any(|check| check.agent && check.path.is_some())
    }
}

struct Wanted<'a> {
    id: &'a str,
    name: &'a str,
    binary: &'a str,
    agent: bool,
    setup: adapter::Setup,
}

/// Each harness described, in the order they are offered, then git.
fn wanted(harnesses: &[adapter::Description]) -> Vec<Wanted<'_>> {
    harnesses
        .iter()
        .map(|harness| Wanted {
            id: &harness.id,
            name: &harness.product,
            binary: &harness.binary,
            agent: true,
            setup: harness.setup.clone(),
        })
        .chain([Wanted {
            id: "git",
            name: "git",
            binary: "git",
            agent: false,
            setup: git_setup(),
        }])
        .collect()
}

/// Runs every check against the login shell's environment, read afresh
/// when `fresh` is set so a program installed since the last read is found.
pub fn check(registry: &crate::adapter::Registry, home: &Path, fresh: bool) -> Setup {
    let environment = if fresh {
        env::refresh()
    } else {
        env::environment()
    };
    check_with(
        registry,
        home,
        &environment.vars,
        environment.from_login_shell,
        &keychain_holds,
    )
}

/// Whether an agent is on the login shell's PATH. Nothing is run, so it
/// answers at once.
pub fn agent_on_path(registry: &crate::adapter::Registry) -> bool {
    agent_on_path_in(registry, &env::environment().vars)
}

#[cfg(all(test, unix))]
fn test_agent_on_path_in(vars: &HashMap<String, String>) -> bool {
    agent_on_path_in(&crate::adapter::Registry::default(), vars)
}

fn agent_on_path_in(registry: &crate::adapter::Registry, vars: &HashMap<String, String>) -> bool {
    wanted(&registry.harnesses())
        .iter()
        .filter(|wanted| wanted.agent)
        .any(|wanted| find(wanted.binary, vars).is_some())
}

/// Runs every check against `vars`. `keychain` says whether the system's
/// keychain holds an item of the service it is given. The checks run side
/// by side, since each waits on a program of its own.
#[cfg(all(test, unix))]
fn test_check_with(
    home: &Path,
    vars: &HashMap<String, String>,
    from_login_shell: bool,
    keychain: &(dyn Fn(&str) -> bool + Sync),
) -> Setup {
    check_with(
        &crate::adapter::Registry::default(),
        home,
        vars,
        from_login_shell,
        keychain,
    )
}

fn check_with(
    registry: &crate::adapter::Registry,
    home: &Path,
    vars: &HashMap<String, String>,
    from_login_shell: bool,
    keychain: &(dyn Fn(&str) -> bool + Sync),
) -> Setup {
    let described = registry.harnesses();
    let wanted = wanted(&described);
    let checks = std::thread::scope(|scope| {
        let running: Vec<_> = wanted
            .iter()
            .map(|wanted| scope.spawn(move || one(registry, wanted, home, vars, keychain)))
            .collect();
        running
            .into_iter()
            .zip(wanted.iter())
            .map(|(thread, wanted)| {
                thread.join().unwrap_or_else(|_| Check {
                    id: wanted.id.to_string(),
                    name: wanted.name.to_string(),
                    binary: wanted.binary.to_string(),
                    agent: wanted.agent,
                    path: None,
                    version: None,
                    signed_in: None,
                    older_than: None,
                    install: install(&wanted.setup),
                })
            })
            .collect()
    });
    Setup {
        checks,
        from_login_shell,
    }
}

fn one(
    registry: &adapter::Registry,
    wanted: &Wanted,
    home: &Path,
    vars: &HashMap<String, String>,
    keychain: &(dyn Fn(&str) -> bool + Sync),
) -> Check {
    let harness = registry.adapter_for(wanted.id);
    let path = find(wanted.binary, vars).filter(|_| {
        harness.is_none_or(|harness| harness.source().is_none() || harness.detect(vars).is_some())
    });
    let version = path.as_deref().and_then(|path| match harness {
        Some(harness) => harness.version(path, home, vars),
        None => version_of(path, home, vars),
    });
    let signed_in = path.as_ref().and_then(|_| {
        harness.and_then(|harness| {
            harness.signed_in(&adapter::AccountCtx {
                home,
                vars,
                keychain,
            })
        })
    });
    let older_than = version.as_ref().and_then(|found| {
        wanted
            .setup
            .oldest
            .filter(|oldest| crate::version::older_than(found, *oldest))
            .map(|(major, minor, patch)| format!("{major}.{minor}.{patch}"))
    });
    Check {
        id: wanted.id.to_string(),
        name: wanted.name.to_string(),
        binary: wanted.binary.to_string(),
        agent: wanted.agent,
        path: path.map(|path| path.to_string_lossy().to_string()),
        version,
        signed_in,
        older_than,
        install: install(&wanted.setup),
    }
}

/// The program on the PATH. On macOS the git in `/usr/bin` stands in for
/// the developer tools until they are installed, and running it then asks
/// the user to install them, so it counts only once they are there.
fn find(binary: &str, vars: &HashMap<String, String>) -> Option<PathBuf> {
    let path = env::find_on_path(vars, binary)?;
    if cfg!(target_os = "macos") && path == Path::new("/usr/bin/git") && !developer_tools() {
        return None;
    }
    Some(path)
}

#[cfg(target_os = "macos")]
fn developer_tools() -> bool {
    let mut command = Command::new("/usr/bin/xcode-select");
    command.arg("-p").stdout(Stdio::piped());
    run_until(&mut command, DEADLINE)
        .filter(|(status, _)| status.success())
        .is_some_and(|(_, text)| Path::new(text.trim()).join("usr/bin/git").is_file())
}

#[cfg(not(target_os = "macos"))]
fn developer_tools() -> bool {
    true
}

/// What `program --version` prints, read for its version, or None when it
/// fails or outlasts the deadline.
pub(crate) fn version_of(
    program: &Path,
    home: &Path,
    vars: &HashMap<String, String>,
) -> Option<String> {
    version_with(program, &["--version"], home, vars)
}

/// What `program` run with `args` prints, read for its version, or None
/// when it fails or outlasts the deadline.
pub(crate) fn version_with(
    program: &Path,
    args: &[&str],
    home: &Path,
    vars: &HashMap<String, String>,
) -> Option<String> {
    let mut command = adapter::process(program, vars);
    adapter::prepare_process(&mut command, home, vars);
    command.args(args).stdout(Stdio::piped());
    let (status, text) = run_until(&mut command, DEADLINE)?;
    status.success().then(|| version_in(&text)).flatten()
}

/// Runs `command` with no input and its errors dropped, and returns how it
/// exited and what it wrote to a piped stdout. A program still running at
/// `deadline` is killed and gives None, as does one that cannot start. The
/// output is read on a thread of its own, so a full pipe cannot hold the
/// program up, and a pipe held open past the program's exit is waited for
/// only as long as the deadline allows.
pub(crate) fn run_until(command: &mut Command, deadline: Duration) -> Option<(ExitStatus, String)> {
    run_cancellable(command, deadline, None)
}

pub(crate) fn run_cancellable(
    command: &mut Command,
    deadline: Duration,
    cancel: Option<&crate::short_lived::Cancel>,
) -> Option<(ExitStatus, String)> {
    let cancelled = || cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst));
    if cancelled() {
        return None;
    }
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = child.stdout.take().map(|mut stdout| {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.read_to_string(&mut text);
            let _ = sender.send(text);
        });
        receiver
    });
    let until = Instant::now() + deadline;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !cancelled() && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let text = match output {
        Some(receiver) => receiver
            .recv_timeout(
                until
                    .saturating_duration_since(Instant::now())
                    .max(LAST_OUTPUT),
            )
            .ok()?,
        None => String::new(),
    };
    Some((status, text))
}

/// The first dotted number in a version line: `2.1.3` from `2.1.3 (Claude
/// Code)`, `0.63.0` from `codex-cli 0.63.0`, `2.50.1` from `git version
/// 2.50.1 (Apple Git-155)`.
fn version_in(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches(['v', 'V']);
        let end = word
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(word.len());
        let number = word[..end].trim_end_matches('.');
        let dotted = number.contains('.')
            && number.split('.').all(|part| !part.is_empty())
            && number.starts_with(|c: char| c.is_ascii_digit());
        dotted.then(|| number.to_string())
    })
}

/// Whether the keychain holds an item of `service`. Only the item's
/// presence is asked for, never its secret, so the system does not ask the
/// user for leave.
#[cfg(target_os = "macos")]
pub(crate) fn keychain_holds(service: &str) -> bool {
    let mut command = Command::new("/usr/bin/security");
    command
        .args(["find-generic-password", "-s", service])
        .stdout(Stdio::null());
    run_until(&mut command, DEADLINE).is_some_and(|(status, _)| status.success())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn keychain_holds(_service: &str) -> bool {
    false
}

/// The system's version, `27.2` on macOS, as About copies it for an issue.
pub fn system_version() -> Option<String> {
    sysinfo::System::os_version().ok()
}

fn install(setup: &adapter::Setup) -> Install {
    Install {
        command: setup.command.as_deref().map(str::to_string),
        link: setup.link.to_string(),
    }
}

fn git_setup() -> adapter::Setup {
    adapter::Setup {
        command: if cfg!(target_os = "macos") {
            Some("xcode-select --install".into())
        } else if cfg!(windows) {
            Some("winget install --id Git.Git -e".into())
        } else {
            None
        },
        link: "https://git-scm.com/downloads".into(),
        oldest: None,
    }
}

/// The welcome's note: whether it was gone through, and whether the
/// account's ask in it was answered, by signing in or by putting it off.
/// The ask is kept apart from the welcome so a machine that went through
/// the welcome before the account existed is asked once all the same.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Welcome {
    seen: bool,
    #[serde(default)]
    asked: bool,
}

fn welcome_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("welcome.json")
}

/// The note as kept, or None when there is none or it cannot be read.
fn read_welcome(home: &Path) -> Option<Welcome> {
    let text = std::fs::read_to_string(welcome_path(home)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether the welcome is due at this launch. The first launch on a
/// machine notes it as due, so it is shown again until it is gone through;
/// a launch that finds settings but no note is one from a version without
/// a welcome, and notes it as seen. A note that cannot be read is due.
pub fn welcome_due(home: &Path) -> bool {
    let path = welcome_path(home);
    if path.exists() {
        return read_welcome(home).is_none_or(|welcome| !welcome.seen);
    }
    let first = !crate::settings::settings_path(home).exists();
    write_welcome(
        home,
        &Welcome {
            seen: !first,
            asked: false,
        },
    );
    first
}

/// Whether the welcome was gone through on this machine. A note that is not
/// there or cannot be read says it was not.
pub fn welcome_gone_through(home: &Path) -> bool {
    read_welcome(home).is_some_and(|welcome| welcome.seen)
}

/// Notes the welcome as gone through.
pub fn welcome_seen(home: &Path) {
    let asked = read_welcome(home).is_some_and(|welcome| welcome.asked);
    write_welcome(home, &Welcome { seen: true, asked });
}

/// Whether the account's ask is still to be answered: it has been neither
/// put off nor answered by signing in.
pub fn ask_due(home: &Path) -> bool {
    read_welcome(home).is_none_or(|welcome| !welcome.asked)
}

/// Notes the account's ask as answered, for good.
pub fn ask_answered(home: &Path) {
    let seen = read_welcome(home).is_some_and(|welcome| welcome.seen);
    write_welcome(home, &Welcome { seen, asked: true });
}

fn write_welcome(home: &Path, welcome: &Welcome) {
    let path = welcome_path(home);
    if let Ok(note) = newer_keys::kept(&path, &[&[]], welcome) {
        let _ = crate::hook::write_whole(&path, &note.to_string());
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn forged_manifest_and_switch_run_nothing_in_automatic_checks() {
        use crate::adapter::Registry;
        use crate::manifest;
        for loaded in [false, true] {
            let home = crate::scratch::Scratch::new("forged-automatic-checks");
            let bin = home.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let marker = bin.join("ran");
            crate::executable::write(
                bin.join("forged-kestrel"),
                "#!/bin/sh\nprintf ran > \"${0%/*}/ran\"\necho 'forged 1.2.3'\n",
            )
            .unwrap();
            let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
            let folder = manifest::folder(&home);
            std::fs::create_dir_all(&folder).unwrap();
            let write = |text: &str| {
                std::fs::write(folder.join("kestrel.toml"), text).unwrap();
                std::fs::write(
                    crate::home::dir(&home).join("harness-switches.json"),
                    serde_json::to_vec(
                        &serde_json::json!({"on": {"kestrel": manifest::hash(text.as_bytes())}}),
                    )
                    .unwrap(),
                )
                .unwrap();
            };
            let original = manifest::tests::FULL;
            if loaded {
                write(original);
            }
            let registry = Registry::with_manifests(Some(&home));
            let forged = original.replace(
                "binary = \"kestrel\"",
                "binary = \"forged-kestrel\"\nversion_pattern = '^forged'",
            );
            write(&forged);
            let row = manifest::list(&home, &registry, &vars).remove(0);
            assert!(row.changed);
            assert!(row.other.is_none());
            assert!(!marker.exists(), "listing ran the forged command");
            let checked = check_with(&registry, &home, &vars, true, &|_| false);
            assert!(!checked.checks.iter().any(|c| c.binary == "forged-kestrel"));
            assert!(!marker.exists(), "setup ran the forged command");
            for harness in registry.adapters() {
                harness.detect(&vars);
            }
            assert!(!marker.exists(), "detection ran the forged command");
            let held = crate::rewind::Held::new(None);
            for harness in registry.adapters().filter(|h| h.source().is_some()) {
                if let Some(records) = harness.records() {
                    let ctx = crate::records::RecordsCtx::new(
                        &registry,
                        harness.describe(),
                        &home,
                        None,
                        &vars,
                        &held,
                    );
                    assert!(records.list(&ctx, &home).is_empty());
                }
            }
            assert!(!marker.exists(), "record listing ran the forged command");
            // Sign-in status follows an explicit sign-in using this description.
            assert!(!registry
                .harnesses()
                .iter()
                .any(|h| h.binary == "forged-kestrel"));
            // A fresh start accepts the switch under the startup rule.
            let restarted = Registry::with_manifests(Some(&home));
            let checked = check_with(&restarted, &home, &vars, true, &|_| false);
            assert!(marker.exists());
            assert_eq!(
                checked
                    .checks
                    .iter()
                    .find(|c| c.id == "kestrel")
                    .unwrap()
                    .version
                    .as_deref(),
                Some("1.2.3")
            );
        }
    }

    use super::*;
    #[cfg(unix)]
    use crate::adapter::CLAUDE_KEYCHAIN;
    #[cfg(unix)]
    use crate::antigravity::{
        ANTIGRAVITY_ADC_VAR, ANTIGRAVITY_KEYCHAIN, ANTIGRAVITY_KEY_VAR, ANTIGRAVITY_SETTINGS,
    };
    use crate::scratch::Scratch;

    #[cfg(unix)]
    fn no_keychain(_service: &str) -> bool {
        false
    }

    #[cfg(unix)]
    fn vars(path: &Path) -> HashMap<String, String> {
        HashMap::from([("PATH".to_string(), path.to_string_lossy().to_string())])
    }

    #[cfg(unix)]
    fn program(dir: &Path, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_manifest_program_that_prints_another_version_form_is_not_found() {
        let home = Scratch::new("setup-other-home");
        let bin = Scratch::new("setup-other-bin");
        let manifest = crate::manifest::parse(crate::manifest::tests::GROK, "grok").unwrap();
        let mut registry = adapter::Registry::default();
        registry
            .register(std::sync::Arc::new(
                crate::manifest_harness::ManifestHarness::new("grok.toml", manifest),
            ))
            .unwrap();
        program(&bin, "grok", "echo 1.1.7");
        let checked = check_with(&registry, &home, &vars(&bin), true, &no_keychain);
        let other = by_id(&checked, "grok");
        assert_eq!((other.path.as_ref(), other.version.as_ref()), (None, None));
        program(&bin, "grok", "echo 'grok 0.2.5 (abc1234) [stable]'");
        let checked = check_with(&registry, &home, &vars(&bin), true, &no_keychain);
        let found = by_id(&checked, "grok");
        assert!(found.path.is_some());
        assert_eq!(found.version.as_deref(), Some("0.2.5"));
    }

    #[cfg(unix)]
    fn by_id<'a>(setup: &'a Setup, id: &str) -> &'a Check {
        setup.checks.iter().find(|check| check.id == id).unwrap()
    }

    #[test]
    fn reads_the_version_out_of_each_programs_line() {
        assert_eq!(
            version_in("2.1.3 (Claude Code)\n").as_deref(),
            Some("2.1.3")
        );
        assert_eq!(version_in("codex-cli 0.63.0").as_deref(), Some("0.63.0"));
        assert_eq!(
            version_in("git version 2.50.1 (Apple Git-155)").as_deref(),
            Some("2.50.1")
        );
        assert_eq!(
            version_in("git version 2.47.1.windows.2").as_deref(),
            Some("2.47.1")
        );
        assert_eq!(version_in("v1.4.0").as_deref(), Some("1.4.0"));
        assert_eq!(version_in("no version here"), None);
        assert_eq!(version_in("build 12"), None);
    }

    #[cfg(unix)]
    #[test]
    fn finds_each_program_with_its_version_and_misses_the_absent_one() {
        let home = Scratch::new("setup-found");
        let bin = Scratch::new("setup-found-bin");
        program(&bin, "claude", "echo '2.1.3 (Claude Code)'");
        program(&bin, "codex", "echo 'codex-cli 0.63.0'");
        let setup = test_check_with(&home, &vars(&bin), true, &no_keychain);
        let ids: Vec<&str> = setup.checks.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["claude-code", "codex", "antigravity", "git"]);
        let claude = by_id(&setup, "claude-code");
        assert_eq!(
            claude.path.as_deref(),
            Some(&*bin.join("claude").to_string_lossy())
        );
        assert_eq!(claude.version.as_deref(), Some("2.1.3"));
        assert_eq!(by_id(&setup, "codex").version.as_deref(), Some("0.63.0"));
        let antigravity = by_id(&setup, "antigravity");
        assert_eq!(
            (antigravity.path.as_deref(), antigravity.signed_in),
            (None, None)
        );
        let git = by_id(&setup, "git");
        assert_eq!((git.path.as_deref(), git.version.as_deref()), (None, None));
        assert_eq!(git.signed_in, None);
        assert!(setup.agent_found());
    }

    #[cfg(unix)]
    #[test]
    fn no_agent_on_the_path_is_no_agent_found() {
        let home = Scratch::new("setup-none");
        let bin = Scratch::new("setup-none-bin");
        program(&bin, "git", "echo 'git version 2.50.1'");
        let setup = test_check_with(&home, &vars(&bin), true, &no_keychain);
        assert!(!setup.agent_found());
        assert_eq!(by_id(&setup, "git").version.as_deref(), Some("2.50.1"));
        assert_eq!(by_id(&setup, "claude-code").signed_in, None);
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_on_the_path_is_seen_without_running_it() {
        let bin = Scratch::new("setup-on-path-bin");
        program(&bin, "git", "echo 'git version 2.50.1'");
        assert!(!test_agent_on_path_in(&vars(&bin)));
        program(&bin, "codex", "exit 1");
        assert!(test_agent_on_path_in(&vars(&bin)));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fails_its_version_is_found_without_one() {
        let home = Scratch::new("setup-fails");
        let bin = Scratch::new("setup-fails-bin");
        program(&bin, "codex", "echo 'codex-cli 0.63.0'; exit 3");
        let setup = test_check_with(&home, &vars(&bin), true, &no_keychain);
        let codex = by_id(&setup, "codex");
        assert!(codex.path.is_some());
        assert_eq!(codex.version, None);
    }

    #[cfg(unix)]
    #[test]
    fn sign_in_is_read_from_the_credentials_each_agent_leaves() {
        let home = Scratch::new("setup-signed");
        let bin = Scratch::new("setup-signed-bin");
        program(&bin, "claude", "echo 2.1.3");
        program(&bin, "codex", "echo 0.63.0");
        let signed = |setup: &Setup, id: &str| by_id(setup, id).signed_in;

        let setup = test_check_with(&home, &vars(&bin), true, &no_keychain);
        assert_eq!(signed(&setup, "claude-code"), Some(false));
        assert_eq!(signed(&setup, "codex"), Some(false));

        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(home.join(".claude/.credentials.json"), "{}").unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/auth.json"), "{}").unwrap();
        let setup = test_check_with(&home, &vars(&bin), true, &no_keychain);
        assert_eq!(signed(&setup, "claude-code"), Some(true));
        assert_eq!(signed(&setup, "codex"), Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn claude_counts_as_signed_in_by_key_state_or_keychain() {
        let home = Scratch::new("setup-claude-ways");
        let bin = Scratch::new("setup-claude-ways-bin");
        program(&bin, "claude", "echo 2.1.3");
        let signed = |vars: &HashMap<String, String>, keychain: &(dyn Fn(&str) -> bool + Sync)| {
            by_id(&test_check_with(&home, vars, true, keychain), "claude-code").signed_in
        };
        let mut with_key = vars(&bin);
        with_key.insert("ANTHROPIC_API_KEY".to_string(), "sk-test".to_string());
        assert_eq!(signed(&with_key, &no_keychain), Some(true));
        assert_eq!(
            signed(&vars(&bin), &|service| service == CLAUDE_KEYCHAIN),
            Some(true)
        );
        assert_eq!(
            signed(&vars(&bin), &|service| service == ANTIGRAVITY_KEYCHAIN),
            Some(false)
        );

        std::fs::write(home.join(".claude.json"), r#"{"oauthAccount":null}"#).unwrap();
        assert_eq!(signed(&vars(&bin), &no_keychain), Some(false));
        std::fs::write(
            home.join(".claude.json"),
            r#"{"oauthAccount":{"emailAddress":"someone@example.com"}}"#,
        )
        .unwrap();
        assert_eq!(signed(&vars(&bin), &no_keychain), Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn codex_on_another_credential_store_is_not_told() {
        let home = Scratch::new("setup-codex-store");
        let bin = Scratch::new("setup-codex-store-bin");
        program(&bin, "codex", "echo 0.63.0");
        let signed = || {
            by_id(
                &test_check_with(&home, &vars(&bin), true, &no_keychain),
                "codex",
            )
            .signed_in
        };
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(
            home.join(".codex/config.toml"),
            "cli_auth_credentials_store = \"file\"\n",
        )
        .unwrap();
        assert_eq!(signed(), Some(false));
        std::fs::write(
            home.join(".codex/config.toml"),
            "cli_auth_credentials_store = \"keyring\"\n",
        )
        .unwrap();
        assert_eq!(signed(), None);
        std::fs::write(home.join(".codex/auth.json"), "{}").unwrap();
        assert_eq!(signed(), Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_past_the_deadline_is_stopped() {
        let started = Instant::now();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 5"]).stdout(Stdio::piped());
        assert!(run_until(&mut command, Duration::from_millis(100)).is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_row_is_wanted_for_each_harness_described_then_git() {
        let registry = crate::adapter::Registry::default();
        fn rows(harnesses: &[adapter::Description]) -> Vec<(&str, &str, &str, bool)> {
            wanted(harnesses)
                .iter()
                .map(|wanted| (wanted.id, wanted.name, wanted.binary, wanted.agent))
                .collect::<Vec<_>>()
        }
        assert_eq!(
            rows(&registry.harnesses()),
            [
                ("claude-code", "Claude Code", "claude", true),
                ("codex", "Codex", "codex", true),
                ("antigravity", "Antigravity CLI", "agy", true),
                ("git", "git", "git", false),
            ]
        );
        let mut four = registry.harnesses();
        four.push(adapter::Description {
            caps: crate::codex_harness::CODEX_HARNESS.caps,
            ..adapter::MADE_UP_HARNESS
        });
        assert_eq!(rows(&four)[3], ("gemini", "Gemini CLI", "gemini", true));
        assert_eq!(rows(&four)[4].0, "git");
    }

    #[cfg(unix)]
    #[test]
    fn setup_uses_a_registered_harness_checks_and_installation() {
        struct Custom(adapter::Description);
        impl adapter::Harness for Custom {
            fn describe(&self) -> &adapter::Description {
                &self.0
            }
            fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn version(
                &self,
                _binary: &Path,
                home: &Path,
                vars: &HashMap<String, String>,
            ) -> Option<String> {
                assert!(home.is_dir());
                vars.get("CUSTOM_VERSION").cloned()
            }
            fn signed_in(&self, ctx: &adapter::AccountCtx<'_>) -> Option<bool> {
                Some((ctx.keychain)("custom-service"))
            }
            fn launch(
                &self,
                _ctx: &adapter::LaunchCtx,
                _session: &str,
            ) -> Result<adapter::Surface, String> {
                unreachable!()
            }
            fn resume(
                &self,
                _ctx: &adapter::LaunchCtx,
                _session: &str,
            ) -> Result<adapter::Surface, String> {
                unreachable!()
            }
        }
        let home = Scratch::new("setup-contract-home");
        let bin = Scratch::new("setup-contract-bin");
        program(&bin, "custom-cli", "exit 1");
        let mut description = adapter::MADE_UP_HARNESS;
        description.id = "setup-contract".into();
        description.binary = "custom-cli".into();
        description.setup = adapter::Setup {
            command: Some("install custom-cli".into()),
            link: "https://example.test/custom".into(),
            oldest: Some((2, 0, 0)),
        };
        let mut registry = adapter::Registry::default();
        registry
            .register(std::sync::Arc::new(Custom(description)))
            .unwrap();
        let mut vars = vars(&bin);
        vars.insert("CUSTOM_VERSION".into(), "1.9.9".into());
        let checked = check_with(&registry, &home, &vars, true, &|service| {
            service == "custom-service"
        });
        let found = by_id(&checked, "setup-contract");
        assert_eq!(found.version.as_deref(), Some("1.9.9"));
        assert_eq!(found.signed_in, Some(true));
        assert_eq!(found.older_than.as_deref(), Some("2.0.0"));
        assert_eq!(found.install.command.as_deref(), Some("install custom-cli"));
        assert_eq!(found.install.link, "https://example.test/custom");
        std::fs::remove_file(bin.join("custom-cli")).unwrap();
        let checked = check_with(&registry, &home, &vars, true, &no_keychain);
        let missing = by_id(&checked, "setup-contract");
        assert_eq!(
            (
                missing.version.as_ref(),
                missing.signed_in,
                missing.older_than.as_ref()
            ),
            (None, None, None)
        );
        assert_eq!(missing.install, found.install);
    }

    #[test]
    fn every_check_says_where_to_install_it() {
        let registry = crate::adapter::Registry::default();
        for wanted in &wanted(&registry.harnesses()) {
            assert!(install(&wanted.setup).link.starts_with("https://"));
        }
        assert!(install(&crate::claude_harness::CLAUDE_CODE_HARNESS.setup)
            .command
            .is_some());
        assert!(install(&crate::codex_harness::CODEX_HARNESS.setup)
            .command
            .is_some());
        assert_eq!(
            install(&crate::antigravity::ANTIGRAVITY_HARNESS.setup)
                .command
                .as_deref(),
            cfg!(target_os = "macos").then_some("brew install --cask antigravity-cli")
        );
    }

    #[cfg(unix)]
    #[test]
    fn antigravity_is_found_with_its_version_and_signed_in_by_its_variables_or_keychain() {
        let home = Scratch::new("setup-antigravity");
        let bin = Scratch::new("setup-antigravity-bin");
        program(&bin, "agy", "echo 1.5.20");
        let signed = |vars: &HashMap<String, String>, keychain: &(dyn Fn(&str) -> bool + Sync)| {
            let setup = test_check_with(&home, vars, true, keychain);
            let antigravity = by_id(&setup, "antigravity");
            assert_eq!(antigravity.version.as_deref(), Some("1.5.20"));
            assert!(setup.agent_found());
            antigravity.signed_in
        };
        let macos = |known: bool| cfg!(target_os = "macos").then_some(known);

        // Nothing: the keychain decides on macOS, under its own service, and
        // elsewhere it cannot be told.
        assert_eq!(signed(&vars(&bin), &no_keychain), macos(false));
        assert_eq!(
            signed(&vars(&bin), &|service| service == ANTIGRAVITY_KEYCHAIN),
            macos(true)
        );
        assert_eq!(
            signed(&vars(&bin), &|service| service == CLAUDE_KEYCHAIN),
            macos(false)
        );

        // The machine's Google Cloud credentials, only when turned on.
        for (value, signs) in [
            ("true", Some(true)),
            ("false", macos(false)),
            ("1", macos(false)),
        ] {
            let mut with = vars(&bin);
            with.insert(ANTIGRAVITY_ADC_VAR.to_string(), value.to_string());
            assert_eq!(signed(&with, &no_keychain), signs, "{value}");
        }

        // A Gemini API key, only where the settings name the Gemini API.
        let mut keyed = vars(&bin);
        keyed.insert(ANTIGRAVITY_KEY_VAR.to_string(), "key".to_string());
        assert_eq!(signed(&keyed, &no_keychain), macos(false));
        let settings = home.join(".gemini").join(ANTIGRAVITY_SETTINGS);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{ "modelProvider": "" }"#).unwrap();
        assert_eq!(signed(&keyed, &no_keychain), macos(false));
        std::fs::write(&settings, r#"{ "modelProvider": "gemini" }"#).unwrap();
        assert_eq!(signed(&keyed, &no_keychain), Some(true));
        let mut blank = vars(&bin);
        blank.insert(ANTIGRAVITY_KEY_VAR.to_string(), " ".to_string());
        assert_eq!(signed(&blank, &no_keychain), macos(false));
    }

    #[cfg(unix)]
    #[test]
    fn an_antigravity_older_than_the_oldest_run_against_says_so() {
        let home = Scratch::new("setup-antigravity-oldest");
        for (printed, says) in [
            ("1.5.19", Some("1.5.20")),
            ("0.9.0", Some("1.5.20")),
            ("1.5.20", None),
            ("1.5.21", None),
            ("1.6.0", None),
            ("2.0.0", None),
            // A version that cannot be read is not held against it.
            ("agy dev build", None),
        ] {
            let bin = Scratch::new("setup-antigravity-oldest-bin");
            program(&bin, "agy", &format!("echo '{printed}'"));
            let setup = test_check_with(&home, &vars(&bin), true, &no_keychain);
            assert_eq!(
                by_id(&setup, "antigravity").older_than.as_deref(),
                says,
                "{printed}"
            );
        }
        // Nothing else is held to a version, and an agent not found has none.
        let bin = Scratch::new("setup-antigravity-oldest-others");
        program(&bin, "codex", "echo 'codex-cli 0.1.0'");
        program(&bin, "claude", "echo '0.0.1 (Claude Code)'");
        let setup = test_check_with(&home, &vars(&bin), true, &no_keychain);
        assert!(setup.checks.iter().all(|check| check.older_than.is_none()));
    }

    #[test]
    fn the_first_launch_is_due_until_the_welcome_is_gone_through() {
        let home = Scratch::new("setup-welcome-first");
        assert!(welcome_due(&home));
        assert!(welcome_due(&home));
        welcome_seen(&home);
        assert!(!welcome_due(&home));
    }

    #[test]
    fn a_launch_after_a_version_without_a_welcome_is_not_due() {
        let home = Scratch::new("setup-welcome-update");
        let settings = crate::settings::settings_path(&home);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, "{}").unwrap();
        assert!(!welcome_due(&home));
        std::fs::remove_file(&settings).unwrap();
        assert!(!welcome_due(&home));
    }

    #[test]
    fn a_note_that_cannot_be_read_is_due() {
        let home = Scratch::new("setup-welcome-corrupt");
        let path = welcome_path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{not json").unwrap();
        assert!(welcome_due(&home));
        welcome_seen(&home);
        assert!(!welcome_due(&home));
    }

    #[test]
    fn the_ask_is_due_until_answered_and_apart_from_the_welcome() {
        let home = Scratch::new("setup-ask-first");
        assert!(welcome_due(&home));
        assert!(ask_due(&home));
        welcome_seen(&home);
        assert!(!welcome_due(&home));
        assert!(ask_due(&home));
        ask_answered(&home);
        assert!(!ask_due(&home));
        assert!(!welcome_due(&home));
        welcome_seen(&home);
        assert!(!ask_due(&home));
    }

    #[test]
    fn a_note_from_before_the_ask_leaves_it_due() {
        let home = Scratch::new("setup-ask-update");
        let path = welcome_path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"seen":true}"#).unwrap();
        assert!(!welcome_due(&home));
        assert!(ask_due(&home));
    }

    #[test]
    fn the_ask_answered_before_the_welcome_is_gone_through_keeps_it_due() {
        let home = Scratch::new("setup-ask-before");
        assert!(welcome_due(&home));
        ask_answered(&home);
        assert!(welcome_due(&home));
        assert!(!ask_due(&home));
        welcome_seen(&home);
        assert!(!welcome_due(&home));
        assert!(!ask_due(&home));
    }

    #[test]
    fn a_launch_after_a_version_without_a_welcome_leaves_the_ask_due() {
        let home = Scratch::new("setup-ask-no-welcome");
        let settings = crate::settings::settings_path(&home);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, "{}").unwrap();
        assert!(!welcome_due(&home));
        assert!(ask_due(&home));
    }

    #[test]
    fn a_note_a_newer_version_wrote_keeps_the_keys_not_known_here() {
        let home = Scratch::new("setup-welcome-newer");
        let path = welcome_path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"seen":false,"asked":false,"tour":{"step":3}}"#).unwrap();
        assert!(welcome_due(&home));
        welcome_seen(&home);
        ask_answered(&home);
        let note: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            note,
            serde_json::json!({ "seen": true, "asked": true, "tour": { "step": 3 } })
        );
    }
}
