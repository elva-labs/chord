use super::*;
use crate::scratch::Scratch;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;

/// Records every command and answers from a script of (program prefix,
/// output); anything unscripted succeeds with no output.
struct Fake {
    ran: RefCell<Vec<String>>,
    answers: Vec<(&'static str, Output)>,
}

impl Fake {
    fn new() -> Self {
        Fake {
            ran: RefCell::new(Vec::new()),
            answers: Vec::new(),
        }
    }
    fn says(mut self, command: &'static str, code: i32, text: &str) -> Self {
        self.answers.push((
            command,
            Output {
                code: Some(code),
                text: text.to_string(),
            },
        ));
        self
    }
    fn ran(&self) -> Vec<String> {
        self.ran.borrow().clone()
    }
}

impl Runner for Fake {
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        self.ran.borrow_mut().push(line.clone());
        for (prefix, out) in &self.answers {
            if line.starts_with(prefix) {
                return Ok(out.clone());
            }
        }
        Ok(Output {
            code: Some(0),
            text: String::new(),
        })
    }
}

struct Answer(bool, RefCell<Vec<String>>);

impl Prompt for Answer {
    fn confirm(&self, question: &str) -> bool {
        self.1.borrow_mut().push(question.to_string());
        self.0
    }
}

fn setup<'a>(platform: Platform, home: &'a Path, exe: &'a Path) -> Setup<'a> {
    Setup {
        platform,
        home,
        config_home: None,
        uid: 501,
        user: "dev",
        exe,
    }
}

#[test]
fn macos_install_writes_the_agent_and_boots_it_out_then_in() {
    let home = Scratch::new("service-mac");
    let exe = Path::new("/opt/chord/chord-remote");
    let s = setup(Platform::Macos, &home, exe);
    let runner = Fake::new().says("launchctl bootout", 113, "Could not find service");
    let asked = Answer(true, RefCell::default());
    assert_eq!(s.install(&runner, &asked).unwrap(), Linger::NotNeeded);
    let file = home.join("Library/LaunchAgents/com.elva-labs.chord.remote.plist");
    assert_eq!(s.file(), file);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("<string>com.elva-labs.chord.remote</string>"));
    assert!(text.contains("<string>/opt/chord/chord-remote</string>\n\t\t<string>daemon</string>\n\t\t<string>--service</string>"));
    assert!(text.contains("<key>KeepAlive</key>\n\t<true/>"));
    assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
    assert!(text.contains("<key>LimitLoadToSessionType</key>\n\t<string>Background</string>"));
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert_eq!(
        runner.ran(),
        vec![
            "launchctl bootout gui/501/com.elva-labs.chord.remote".to_string(),
            "launchctl bootout user/501/com.elva-labs.chord.remote".to_string(),
            format!("launchctl bootstrap user/501 {}", file.display()),
        ]
    );
    assert!(asked.1.borrow().is_empty());
    assert!(s.is_installed());
}

#[test]
fn the_plist_escapes_the_path() {
    let text = plist(Path::new("/tmp/a & b/<x>\"'/chord-remote"));
    assert!(text.contains("<string>/tmp/a &amp; b/&lt;x&gt;&quot;&apos;/chord-remote</string>"));
}

#[test]
fn the_unit_quotes_the_path() {
    let text = unit(Path::new("/tmp/my dir/100%/$x/\"q\"/chord-remote"));
    assert!(text
        .contains("ExecStart=\"/tmp/my dir/100%%/$$x/\\\"q\\\"/chord-remote\" daemon --service\n"));
    assert!(text.contains("Restart=always\nRestartSec=2\n"));
    assert!(text.contains("[Install]\nWantedBy=default.target\n"));
}

#[test]
fn macos_restart_kickstarts_and_uninstall_boots_out_and_removes() {
    let home = Scratch::new("service-mac-restart");
    let exe = Path::new("/x/chord-remote");
    let s = setup(Platform::Macos, &home, exe);
    let runner = Fake::new();
    s.install(&runner, &Answer(true, RefCell::default()))
        .unwrap();
    let restart = Fake::new();
    s.restart(&restart).unwrap();
    assert_eq!(
        restart.ran(),
        vec!["launchctl kickstart -k user/501/com.elva-labs.chord.remote"]
    );
    let start = Fake::new();
    s.start(&start).unwrap();
    assert_eq!(
        start.ran(),
        vec!["launchctl kickstart user/501/com.elva-labs.chord.remote"]
    );
    let gone = Fake::new();
    s.uninstall(&gone).unwrap();
    assert_eq!(
        gone.ran(),
        vec![
            "launchctl bootout gui/501/com.elva-labs.chord.remote",
            "launchctl bootout user/501/com.elva-labs.chord.remote",
        ]
    );
    assert!(!s.is_installed());
    s.uninstall(&Fake::new()).unwrap();
}

#[test]
fn linux_install_writes_the_unit_under_xdg_and_enables_it() {
    let home = Scratch::new("service-linux");
    let xdg = home.join("xdg");
    let exe = Path::new("/x/chord-remote");
    let mut s = setup(Platform::Linux, &home, exe);
    s.config_home = Some(&xdg);
    let runner = Fake::new().says("loginctl show-user", 0, "Linger=yes\n");
    let asked = Answer(false, RefCell::default());
    assert_eq!(s.install(&runner, &asked).unwrap(), Linger::Already);
    assert!(xdg.join("systemd/user/chord-remote.service").is_file());
    assert_eq!(
        runner.ran(),
        vec![
            "systemctl --user daemon-reload",
            "systemctl --user enable --now chord-remote.service",
            "loginctl show-user dev --property=Linger",
        ]
    );
    assert!(asked.1.borrow().is_empty());
}

#[test]
fn linux_defaults_to_dot_config() {
    let home = Path::new("/home/dev");
    let s = setup(Platform::Linux, home, Path::new("/x"));
    assert_eq!(
        s.file(),
        Path::new("/home/dev/.config/systemd/user/chord-remote.service")
    );
}

#[test]
fn linger_off_and_agreed_is_enabled() {
    let home = Scratch::new("service-linger-yes");
    let s = setup(Platform::Linux, &home, Path::new("/x/chord-remote"));
    let runner = Fake::new().says("loginctl show-user", 0, "Linger=no\n");
    let asked = Answer(true, RefCell::default());
    assert_eq!(s.install(&runner, &asked).unwrap(), Linger::Enabled);
    assert_eq!(asked.1.borrow().len(), 1);
    assert_eq!(runner.ran().last().unwrap(), "loginctl enable-linger dev");
}

#[test]
fn linger_off_and_declined_installs_anyway() {
    let home = Scratch::new("service-linger-no");
    let s = setup(Platform::Linux, &home, Path::new("/x/chord-remote"));
    let runner = Fake::new().says("loginctl show-user", 0, "Linger=no\n");
    let asked = Answer(false, RefCell::default());
    assert_eq!(s.install(&runner, &asked).unwrap(), Linger::Declined);
    assert!(s.is_installed());
    assert!(!runner.ran().iter().any(|c| c.contains("enable-linger")));
}

#[test]
fn linux_restart_and_uninstall() {
    let home = Scratch::new("service-linux-un");
    let s = setup(Platform::Linux, &home, Path::new("/x/chord-remote"));
    s.install(&Fake::new(), &Answer(false, RefCell::default()))
        .unwrap();
    let restart = Fake::new();
    s.restart(&restart).unwrap();
    assert_eq!(
        restart.ran(),
        vec!["systemctl --user restart chord-remote.service"]
    );
    let start = Fake::new();
    s.start(&start).unwrap();
    assert_eq!(
        start.ran(),
        vec!["systemctl --user start chord-remote.service"]
    );
    let gone = Fake::new();
    s.uninstall(&gone).unwrap();
    assert_eq!(
        gone.ran(),
        vec![
            "systemctl --user disable --now chord-remote.service",
            "systemctl --user daemon-reload",
        ]
    );
    assert!(!s.is_installed());
}

#[test]
fn a_failing_command_is_reported_with_its_name_and_output() {
    let home = Scratch::new("service-fail");
    let s = setup(Platform::Linux, &home, Path::new("/x/chord-remote"));
    let runner = Fake::new().says("systemctl --user enable", 1, "Failed to connect to bus\n");
    let err = s
        .install(&runner, &Answer(false, RefCell::default()))
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "`systemctl --user enable --now chord-remote.service` exited with status 1: Failed to connect to bus"
    );
    let mac = setup(Platform::Macos, &home, Path::new("/x/chord-remote"));
    let err = mac
        .restart(&Fake::new().says("launchctl kickstart", 3, ""))
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "`launchctl kickstart -k user/501/com.elva-labs.chord.remote` exited with status 3."
    );
}

#[test]
fn a_homebrew_build_runs_by_its_formulas_link() {
    assert_eq!(
        service_exe(Path::new(
            "/opt/homebrew/Cellar/chord-remote/1.0.0/bin/chord-remote"
        )),
        Path::new("/opt/homebrew/opt/chord-remote/bin/chord-remote")
    );
    assert_eq!(
        service_exe(Path::new(
            "/home/linuxbrew/.linuxbrew/Cellar/chord-remote/1.0.0_1/bin/chord-remote"
        )),
        Path::new("/home/linuxbrew/.linuxbrew/opt/chord-remote/bin/chord-remote")
    );
    assert_eq!(
        service_exe(Path::new("/home/ada/.local/bin/chord-remote")),
        Path::new("/home/ada/.local/bin/chord-remote")
    );
}

#[test]
fn the_unit_has_no_limit_on_starts() {
    let text = unit(Path::new("/usr/local/bin/chord-remote"));
    assert!(text.contains("[Unit]\nDescription=Chord remote daemon\nStartLimitIntervalSec=0\n"));
}

#[test]
fn macos_start_loads_an_agent_no_domain_holds_into_the_users() {
    let home = Scratch::new("service-mac-unloaded");
    let s = setup(Platform::Macos, &home, Path::new("/x/chord-remote"));
    let runner = Fake::new().says("launchctl kickstart", 113, "Could not find service");
    s.start(&runner).unwrap();
    assert_eq!(
        runner.ran(),
        vec![
            "launchctl kickstart user/501/com.elva-labs.chord.remote".to_string(),
            "launchctl bootout gui/501/com.elva-labs.chord.remote".to_string(),
            format!("launchctl bootstrap user/501 {}", s.file().display()),
        ]
    );
    let restart = Fake::new().says("launchctl kickstart", 113, "");
    s.restart(&restart).unwrap();
    assert_eq!(
        restart.ran().last().unwrap(),
        &format!("launchctl bootstrap user/501 {}", s.file().display())
    );
}
