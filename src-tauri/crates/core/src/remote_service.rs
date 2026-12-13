//! The service that keeps `chord-remote daemon` running on a headless
//! machine: a launchd agent in the user's background domain on macOS, a
//! systemd user unit on Linux. The
//! service runs `<exe> daemon --service`; that process exits 0 when asked to
//! restart or retire, and the service starts it again whatever its status.
//!
//! Every external command goes through a [`Runner`], every path derives from
//! the home and config folder in [`Setup`], and the person is asked through a
//! [`Prompt`], so nothing here reads the environment or starts a process
//! on its own.

use std::fmt;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The launchd label and the plist's name without its extension.
pub const LABEL: &str = "com.elva-labs.chord.remote";
/// The systemd unit's file name.
pub const UNIT: &str = "chord-remote.service";
/// What `launchctl kickstart` exits with for a service no domain has loaded.
const NOT_LOADED: i32 = 113;

/// Which service manager is driven. Both are available on every OS so each
/// can be exercised anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Macos,
    Linux,
}

impl Platform {
    /// The manager of the machine this build runs on, if it has one.
    pub fn current() -> Option<Platform> {
        if cfg!(target_os = "macos") {
            Some(Platform::Macos)
        } else if cfg!(target_os = "linux") {
            Some(Platform::Linux)
        } else {
            None
        }
    }
}

/// What a finished command said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub code: Option<i32>,
    /// Its standard output and error, as text.
    pub text: String,
}

impl Output {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

/// Runs a program to its end.
pub trait Runner {
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output>;
}

/// [`Runner`] that starts the real program.
pub struct System;

impl Runner for System {
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let out = Command::new(program).args(args).output()?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok(Output {
            code: out.status.code(),
            text,
        })
    }
}

/// Asks the person a yes or no question.
pub trait Prompt {
    fn confirm(&self, question: &str) -> bool;
}

/// [`Prompt`] on the terminal: the question on standard error, the answer
/// from standard input. Anything but `y` or `yes` is a no, and so is a
/// closed input.
pub struct Terminal;

impl Prompt for Terminal {
    fn confirm(&self, question: &str) -> bool {
        eprint!("{question} [y/N] ");
        let _ = io::stderr().flush();
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).is_err() {
            return false;
        }
        matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
    }
}

/// Where the service lives and who it runs as.
#[derive(Debug, Clone)]
pub struct Setup<'a> {
    pub platform: Platform,
    pub home: &'a Path,
    /// `XDG_CONFIG_HOME` when set and absolute; `~/.config` otherwise.
    pub config_home: Option<&'a Path>,
    pub uid: u32,
    pub user: &'a str,
    /// The binary the service runs, as a real path.
    pub exe: &'a Path,
}

/// Whether the service runs while its user is logged out. Only systemd needs
/// it asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Linger {
    /// launchd agents of the user's domain survive logging out on their own.
    NotNeeded,
    Already,
    Enabled,
    /// The person said no: the service stops when they log out.
    Declined,
}

/// A failure, as a sentence for a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Setup<'_> {
    /// The file that describes the service.
    pub fn file(&self) -> PathBuf {
        match self.platform {
            Platform::Macos => self
                .home
                .join("Library/LaunchAgents")
                .join(format!("{LABEL}.plist")),
            Platform::Linux => self
                .config_home
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.home.join(".config"))
                .join("systemd/user")
                .join(UNIT),
        }
    }

    pub fn is_installed(&self) -> bool {
        self.file().is_file()
    }

    /// The launchd service in the user's domain, which stands while any
    /// session of the user does, ssh or the desktop, and with none.
    fn target(&self) -> String {
        format!("{}/{LABEL}", self.domain())
    }

    fn domain(&self) -> String {
        format!("user/{}", self.uid)
    }

    /// The same service in the desktop session's domain, where an agent
    /// loaded with an older plist may still run.
    fn gui_target(&self) -> String {
        format!("gui/{}/{LABEL}", self.uid)
    }

    /// Takes the service out of every domain it may be loaded in. Not
    /// loaded is the usual answer and nothing to report.
    fn boot_out(&self, runner: &dyn Runner) {
        for target in [self.gui_target(), self.target()] {
            let _ = runner.run("launchctl", &args(&["bootout", &target]));
        }
    }

    /// Loads the agent into the user's domain, which runs it at once.
    fn boot_in(&self, runner: &dyn Runner) -> Result<(), Error> {
        let file = self.file().display().to_string();
        self.must(runner, "launchctl", &["bootstrap", &self.domain(), &file])
    }

    /// Writes the service file, starts the service and, on Linux, makes it
    /// outlive the user's login when the person agrees.
    pub fn install(&self, runner: &dyn Runner, prompt: &dyn Prompt) -> Result<Linger, Error> {
        let file = self.file();
        let body = match self.platform {
            Platform::Macos => plist(self.exe),
            Platform::Linux => unit(self.exe),
        };
        write_atomic(&file, body.as_bytes())
            .map_err(|e| Error(format!("Could not write {}: {e}.", file.display())))?;
        match self.platform {
            Platform::Macos => {
                self.boot_out(runner);
                self.boot_in(runner)?;
                Ok(Linger::NotNeeded)
            }
            Platform::Linux => {
                self.must(runner, "systemctl", &["--user", "daemon-reload"])?;
                self.must(runner, "systemctl", &["--user", "enable", "--now", UNIT])?;
                self.linger(runner, prompt)
            }
        }
    }

    /// Starts the daemon again, whatever it is doing.
    pub fn restart(&self, runner: &dyn Runner) -> Result<(), Error> {
        match self.platform {
            Platform::Macos => self.kickstart(runner, &["-k"]),
            Platform::Linux => self.must(runner, "systemctl", &["--user", "restart", UNIT]),
        }
    }

    /// Starts the daemon unless it runs already.
    pub fn start(&self, runner: &dyn Runner) -> Result<(), Error> {
        match self.platform {
            Platform::Macos => self.kickstart(runner, &[]),
            Platform::Linux => self.must(runner, "systemctl", &["--user", "start", UNIT]),
        }
    }

    /// Kickstarts the agent, loading it into the user's domain first when it
    /// is not loaded there, as when the machine started again and no one has
    /// logged in since, or the agent was installed into the desktop domain.
    fn kickstart(&self, runner: &dyn Runner, flags: &[&str]) -> Result<(), Error> {
        let target = self.target();
        let mut rest = vec!["kickstart"];
        rest.extend(flags);
        rest.push(&target);
        let first = runner.run("launchctl", &args(&rest));
        if first.as_ref().is_ok_and(Output::success) {
            return Ok(());
        }
        if first.is_ok_and(|out| out.code == Some(NOT_LOADED)) {
            let _ = runner.run("launchctl", &args(&["bootout", &self.gui_target()]));
            return self.boot_in(runner);
        }
        self.must(runner, "launchctl", &rest)
    }

    /// Stops the service and removes its file. A service that is not
    /// installed is not an error.
    pub fn uninstall(&self, runner: &dyn Runner) -> Result<(), Error> {
        let file = self.file();
        match self.platform {
            Platform::Macos => self.boot_out(runner),
            Platform::Linux => {
                if file.exists() {
                    let _ = runner.run("systemctl", &args(&["--user", "disable", "--now", UNIT]));
                }
            }
        }
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(Error(format!("Could not remove {}: {e}.", file.display())));
            }
        }
        if self.platform == Platform::Linux {
            self.must(runner, "systemctl", &["--user", "daemon-reload"])?;
        }
        Ok(())
    }

    fn linger(&self, runner: &dyn Runner, prompt: &dyn Prompt) -> Result<Linger, Error> {
        let shown = runner
            .run(
                "loginctl",
                &args(&["show-user", self.user, "--property=Linger"]),
            )
            .ok()
            .filter(Output::success);
        if shown.is_some_and(|o| o.text.trim() == "Linger=yes") {
            return Ok(Linger::Already);
        }
        let question = format!(
            "The service stops when {} logs out unless lingering is on. Turn it on with `loginctl enable-linger {}`?",
            self.user, self.user
        );
        if !prompt.confirm(&question) {
            return Ok(Linger::Declined);
        }
        self.must(runner, "loginctl", &["enable-linger", self.user])?;
        Ok(Linger::Enabled)
    }

    fn must(&self, runner: &dyn Runner, program: &str, rest: &[&str]) -> Result<(), Error> {
        let rest = args(rest);
        let shown = format!("{program} {}", rest.join(" "));
        match runner.run(program, &rest) {
            Err(e) => Err(Error(format!("Could not run `{shown}`: {e}."))),
            Ok(out) if out.success() => Ok(()),
            Ok(out) => {
                let how = match out.code {
                    Some(code) => format!("exited with status {code}"),
                    None => "was stopped by a signal".to_string(),
                };
                let said = out.text.trim();
                Err(Error(if said.is_empty() {
                    format!("`{shown}` {how}.")
                } else {
                    format!("`{shown}` {how}: {said}")
                }))
            }
        }
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// The launchd agent that runs the daemon and starts it again whenever it
/// ends. It loads only into the user's background domain, which launchd
/// takes it into with or without a desktop login.
pub fn plist(exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{}</string>
		<string>daemon</string>
		<string>--service</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<true/>
	<key>LimitLoadToSessionType</key>
	<string>Background</string>
	<key>StandardOutPath</key>
	<string>/dev/null</string>
	<key>StandardErrorPath</key>
	<string>/dev/null</string>
</dict>
</plist>
"#,
        xml_escape(&exe.to_string_lossy())
    )
}

/// The systemd user unit that runs the daemon and restarts it whenever it
/// ends, with no limit on how often it starts, so a run of quick failures
/// does not leave it stopped for good.
pub fn unit(exe: &Path) -> String {
    format!(
        "[Unit]\nDescription=Chord remote daemon\nStartLimitIntervalSec=0\n\n[Service]\nExecStart={} daemon --service\nRestart=always\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n",
        systemd_quote(&exe.to_string_lossy())
    )
}

/// The path the service runs `real` by: for a Homebrew build, whose real
/// path is in a folder of one version under `Cellar`, the formula's link
/// under `opt`, which follows upgrades and outlives the cleanup of the
/// version it names now; any other path as it is.
pub fn service_exe(real: &Path) -> PathBuf {
    let parts: Vec<_> = real.components().collect();
    let Some(cellar) = parts.iter().rposition(|part| part.as_os_str() == "Cellar") else {
        return real.to_path_buf();
    };
    // <prefix>/Cellar/<formula>/<version>/<rest...>
    if parts.len() < cellar + 4 {
        return real.to_path_buf();
    }
    let mut path: PathBuf = parts[..cellar].iter().collect();
    path.push("opt");
    path.push(parts[cellar + 1]);
    path.extend(&parts[cellar + 3..]);
    path
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// A word of an `ExecStart=` line in double quotes: backslash and quote are
/// escaped, `%` and `$` doubled so systemd does not expand them.
fn systemd_quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Writes through a temporary file beside the target and renames it over,
/// so a reader sees the old file or the whole new one.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
#[path = "remote_service_tests.rs"]
mod tests;
