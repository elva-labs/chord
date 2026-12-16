//! SSH host aliases in git remotes, resolved through this machine's ssh
//! configuration.
//!
//! A remote such as `git@github.com-work:team/repo.git` names a `Host` from
//! `~/.ssh/config` rather than the host git connects to. Only the machine
//! whose configuration holds the alias knows where it leads, so the remote is
//! rewritten there, to the host, port and user ssh would use, before it is
//! compared with a remote from another machine.
//!
//! Resolution reads the configuration with `ssh -G`, which connects nowhere.
//! A remote that is not SSH, already names a known forge, or whose host ssh
//! leaves as it is stays untouched, and so does any remote when ssh is
//! missing, fails or takes too long.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// How long `ssh -G` may take before the remote is left as written.
const PATIENCE: Duration = Duration::from_secs(3);

/// Where ssh connects for a host name: the host, port and login user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub hostname: String,
    pub port: u16,
    pub user: String,
}

/// What ssh is asked about for a remote: its host as written, and the user
/// and port the URL names, which git hands to ssh as `-l` and `-p`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lookup<'a> {
    pub host: &'a str,
    pub user: Option<&'a str>,
    pub port: Option<u16>,
}

/// `url` with an SSH host alias replaced by the endpoint `resolve` gives for
/// it, or `url` itself when there is nothing to replace.
pub fn unalias(url: &str, resolve: impl FnOnce(&Lookup) -> Option<Endpoint>) -> String {
    let Some(remote) = SshRemote::parse(url) else {
        return url.to_string();
    };
    if remote.host.is_empty()
        || remote.host.starts_with('-')
        || remote.host.starts_with('[')
        || crate::project::canonical_forge_host(
            &remote.host.to_ascii_lowercase(),
            remote.port.filter(|port| *port != 22),
            true,
        )
        .is_some()
    {
        return url.to_string();
    }
    let Some(endpoint) = resolve(&Lookup {
        host: remote.host,
        user: remote.user,
        port: remote.port,
    }) else {
        return url.to_string();
    };
    // Git hands a port written in the URL to ssh as `-p`, which wins over
    // the configuration.
    let port = remote.port.unwrap_or(endpoint.port);
    if endpoint.hostname.is_empty()
        || (endpoint.hostname.eq_ignore_ascii_case(remote.host)
            && port == remote.port.unwrap_or(22))
    {
        return url.to_string();
    }
    let user = remote.user.unwrap_or(endpoint.user.as_str());
    let user = if user.is_empty() {
        String::new()
    } else {
        format!("{user}@")
    };
    let host = if endpoint.hostname.contains(':') {
        format!("[{}]", endpoint.hostname)
    } else {
        endpoint.hostname.clone()
    };
    match remote.path {
        Path::Scp(path) if port == 22 => format!("{user}{host}:{path}"),
        Path::Scp(path) => {
            let forge = crate::project::canonical_forge_host(
                &endpoint.hostname.to_ascii_lowercase(),
                Some(port),
                true,
            )
            .is_some();
            let path = if path.starts_with('/') {
                path.to_string()
            } else if path.starts_with('~') || forge {
                format!("/{path}")
            } else {
                format!("/~/{path}")
            };
            format!("ssh://{user}{host}:{port}{path}")
        }
        Path::Url(path) => format!("ssh://{user}{host}:{port}{path}"),
    }
}

/// The endpoint this machine's ssh configuration gives for `lookup`, or
/// `None` when ssh cannot say within [`PATIENCE`].
pub fn resolve_with_ssh(lookup: &Lookup) -> Option<Endpoint> {
    ask_ssh(lookup, None, PATIENCE)
}

/// [`resolve_with_ssh`], reading the configuration file `config` alone
/// where one is given, and waiting for ssh at most `patience`.
fn ask_ssh(
    lookup: &Lookup,
    config: Option<&std::path::Path>,
    patience: Duration,
) -> Option<Endpoint> {
    if lookup.host.starts_with('-') || lookup.user.is_some_and(|user| user.starts_with('-')) {
        return None;
    }
    let mut command = Command::new("ssh");
    command.arg("-G");
    if let Some(config) = config {
        command.arg("-F").arg(config);
    }
    if let Some(user) = lookup.user {
        command.args(["-l", user]);
    }
    if let Some(port) = lookup.port {
        command.args(["-p", &port.to_string()]);
    }
    command
        .args(["--", lookup.host])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, read) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let ok = stdout.read_to_string(&mut text).is_ok();
        let _ = send.send(ok.then_some(text));
    });
    let text = match read.recv_timeout(patience) {
        Ok(text) => text,
        Err(_) => {
            let _ = child.kill();
            None
        }
    };
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    parse_config(&text?)
}

/// The endpoint in `ssh -G` output: its `hostname`, `port` and `user` lines.
fn parse_config(text: &str) -> Option<Endpoint> {
    let mut hostname = None;
    let mut port = None;
    let mut user = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        let value = value.trim();
        match key {
            "hostname" => hostname = Some(value.to_string()),
            "port" => port = value.parse().ok(),
            "user" => user = Some(value.to_string()),
            _ => {}
        }
    }
    Some(Endpoint {
        hostname: hostname.filter(|h| !h.is_empty())?,
        port: port?,
        user: user.unwrap_or_default(),
    })
}

/// The path of an SSH remote as written: after the `:` of the scp-like form,
/// or from the `/` after the authority of an `ssh://` URL.
enum Path<'a> {
    Scp(&'a str),
    Url(&'a str),
}

/// The parts of an SSH remote that ssh reads: user, host and port.
struct SshRemote<'a> {
    user: Option<&'a str>,
    /// As written: ssh matches `Host` patterns case-sensitively.
    host: &'a str,
    port: Option<u16>,
    path: Path<'a>,
}

impl<'a> SshRemote<'a> {
    fn parse(url: &'a str) -> Option<Self> {
        let url = url.trim();
        if let Some((scheme, rest)) = url.split_once("://") {
            if !matches!(
                scheme.to_ascii_lowercase().as_str(),
                "ssh" | "git+ssh" | "ssh+git"
            ) {
                return None;
            }
            let end = rest.find('/').unwrap_or(rest.len());
            let (authority, path) = rest.split_at(end);
            let (user, host_port) = match authority.rsplit_once('@') {
                Some((user, host_port)) => (Some(user), host_port),
                None => (None, authority),
            };
            if user.is_some_and(|user| user.contains(':') || user.contains('%')) {
                return None;
            }
            let (host, port) = match host_port.rsplit_once(':') {
                Some((host, port)) if !host.starts_with('[') || host.ends_with(']') => {
                    (host, Some(port.parse().ok()?))
                }
                _ => (host_port, None),
            };
            Some(Self {
                user,
                host,
                port,
                path: Path::Url(path),
            })
        } else {
            let first = url.find(['/', '\\', ':', '@', '['])?;
            let (user, rest) = match url.as_bytes()[first] {
                b'@' => (Some(&url[..first]), &url[first + 1..]),
                b':' => (None, url),
                _ => return None,
            };
            let (host, path) = rest.split_once(':')?;
            if host.len() < 2 || host.contains(['/', '\\', '@', '[', ']']) {
                return None;
            }
            Some(Self {
                user,
                host,
                port: None,
                path: Path::Scp(path),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(hostname: &str, port: u16, user: &str) -> Option<Endpoint> {
        Some(Endpoint {
            hostname: hostname.into(),
            port,
            user: user.into(),
        })
    }

    fn github(asked: &Lookup) -> Option<Endpoint> {
        if asked.host == "github.com-chord" {
            to("github.com", 22, "me")
        } else {
            None
        }
    }

    #[test]
    fn an_alias_of_a_forge_resolves_to_the_forge_identity() {
        for url in [
            "git@github.com-chord:elva-labs/chord.git",
            "github.com-chord:elva-labs/chord.git",
            "ssh://git@github.com-chord/elva-labs/chord.git",
            "ssh://github.com-chord:22/elva-labs/chord.git",
        ] {
            let resolved = unalias(url, github);
            assert_eq!(
                crate::project::normalise_remote_url(&resolved).as_deref(),
                Some("github.com/elva-labs/chord"),
                "{url} became {resolved}"
            );
        }
    }

    #[test]
    fn an_alias_to_a_forge_over_another_port_keeps_the_forge_path() {
        let resolved = unalias("git@gh443:elva-labs/chord.git", |_| {
            to("ssh.github.com", 443, "git")
        });
        assert_eq!(
            crate::project::normalise_remote_url(&resolved).as_deref(),
            Some("github.com/elva-labs/chord"),
            "{resolved}"
        );
    }

    #[test]
    fn an_alias_of_another_host_keeps_user_port_and_home_relative_path() {
        let resolve = |_: &Lookup| to("git.example.com", 2222, "deploy");
        assert_eq!(
            unalias("box:team/repo.git", resolve),
            "ssh://deploy@git.example.com:2222/~/team/repo.git"
        );
        assert_eq!(
            unalias("me@box:/srv/repo.git", resolve),
            "ssh://me@git.example.com:2222/srv/repo.git"
        );
        assert_eq!(
            unalias("box:~other/repo.git", resolve),
            "ssh://deploy@git.example.com:2222/~other/repo.git"
        );
        assert_eq!(
            unalias("box:team/repo.git", |_| to("git.example.com", 22, "deploy")),
            "deploy@git.example.com:team/repo.git"
        );
        assert_eq!(unalias("box:repo", |_| to("::1", 22, "")), "[::1]:repo");
    }

    #[test]
    fn a_port_written_in_the_url_wins_over_the_configuration() {
        let resolve = |_: &Lookup| to("git.example.com", 2200, "git");
        let normalised = |url| crate::project::normalise_remote_url(&unalias(url, resolve));
        assert_eq!(
            normalised("ssh://git@box:2222/team/repo.git").as_deref(),
            Some("git@git.example.com:2222/team/repo.git")
        );
        assert_ne!(
            normalised("ssh://git@box:2222/team/repo.git"),
            normalised("ssh://git@box:2223/team/repo.git")
        );
        assert_eq!(
            normalised("ssh://git@box:22/team/repo.git").as_deref(),
            Some("git@git.example.com/team/repo.git")
        );
        assert_eq!(
            normalised("ssh://git@box/team/repo.git").as_deref(),
            Some("git@git.example.com:2200/team/repo.git")
        );
        assert_eq!(
            unalias("ssh://git@box:22/team/repo.git", |_| to("box", 2200, "git")),
            "ssh://git@box:22/team/repo.git"
        );
    }

    #[test]
    fn asks_about_the_host_as_written() {
        let resolve = |asked: &Lookup| {
            if asked.host == "Work" {
                to("github.com", 22, "git")
            } else {
                None
            }
        };
        for url in ["git@Work:team/repo.git", "ssh://git@Work/team/repo.git"] {
            assert_eq!(
                crate::project::normalise_remote_url(&unalias(url, resolve)).as_deref(),
                Some("github.com/team/repo"),
                "{url}"
            );
        }
        assert_eq!(
            unalias("git@work:team/repo.git", resolve),
            "git@work:team/repo.git"
        );
        let asked = std::cell::Cell::new(false);
        unalias("git@GitHub.com:team/repo.git", |_| {
            asked.set(true);
            None
        });
        assert!(!asked.get(), "a forge host in any case is never looked up");
    }

    #[test]
    fn two_aliases_of_different_repositories_stay_different() {
        let a = unalias("git@work:team/one.git", |_| to("github.com", 22, "git"));
        let b = unalias("git@home:team/two.git", |_| to("github.com", 22, "git"));
        assert_ne!(
            crate::project::normalise_remote_url(&a),
            crate::project::normalise_remote_url(&b)
        );
        let c = unalias("git@work:team/one.git", |_| to("gitlab.com", 22, "git"));
        assert_ne!(
            crate::project::normalise_remote_url(&a),
            crate::project::normalise_remote_url(&c)
        );
    }

    #[test]
    fn leaves_a_remote_alone_when_there_is_no_alias_to_resolve() {
        let asked = std::cell::Cell::new(0);
        let count = |_: &Lookup| {
            asked.set(asked.get() + 1);
            to("elsewhere.example", 22, "x")
        };
        for url in [
            "https://github.com/elva-labs/chord.git",
            "git@github.com:elva-labs/chord.git",
            "ssh://git@ssh.github.com:443/elva-labs/chord.git",
            "git://example.com/repo.git",
            "/srv/repo.git",
            "./repo",
            "C:\\repo",
            "-oProxyCommand=x:repo",
            "git@[::1]:repo",
            "file:///srv/repo.git",
        ] {
            assert_eq!(unalias(url, count), url);
        }
        assert_eq!(asked.get(), 0);
        for (url, endpoint) in [
            ("git@box:repo.git", None),
            ("git@box:repo.git", to("box", 22, "someone")),
            ("ssh://box:2222/repo.git", to("box", 2222, "someone")),
            ("git@box:repo.git", to("", 22, "someone")),
        ] {
            assert_eq!(unalias(url, |_| endpoint.clone()), url);
        }
    }

    #[test]
    fn hands_the_user_and_port_written_in_the_url_to_the_lookup() {
        let mut seen = Vec::new();
        for url in [
            "git@Work:team/repo.git",
            "ssh://me@Work:2222/team/repo.git",
            "Work:team/repo.git",
        ] {
            unalias(url, |asked| {
                seen.push((
                    asked.host.to_string(),
                    asked.user.map(str::to_string),
                    asked.port,
                ));
                None
            });
        }
        let work = || "Work".to_string();
        assert_eq!(
            seen,
            [
                (work(), Some("git".into()), None),
                (work(), Some("me".into()), Some(2222)),
                (work(), None, None),
            ]
        );
    }

    /// How long the tests wait for a real ssh, far longer than it takes on
    /// a loaded machine.
    const TEST_PATIENCE: Duration = Duration::from_secs(120);

    /// Runs the real ssh against a configuration file of the test's own,
    /// where ssh is installed.
    #[test]
    fn ssh_resolves_an_alias_from_its_configuration() {
        if Command::new("ssh").arg("-V").output().is_err() {
            return;
        }
        let dir = crate::scratch::Scratch::new("ssh-alias-config");
        let config = dir.join("config");
        std::fs::write(
            &config,
            "Match originalhost Work user special\n  Port 4444\n\nHost Work\n  HostName git.example.com\n  Port 2222\n  User deploy\n",
        )
        .unwrap();
        let ask = |user, port| {
            ask_ssh(
                &Lookup {
                    host: "Work",
                    user,
                    port,
                },
                Some(&config),
                TEST_PATIENCE,
            )
        };
        assert_eq!(ask(None, None), to("git.example.com", 2222, "deploy"));
        assert_eq!(ask(Some("me"), Some(22)), to("git.example.com", 22, "me"));
        assert_eq!(
            ask(Some("special"), None),
            to("git.example.com", 4444, "special")
        );
        assert_eq!(
            ask_ssh(
                &Lookup {
                    host: "work",
                    user: None,
                    port: None
                },
                Some(&config),
                TEST_PATIENCE,
            )
            .map(|endpoint| endpoint.hostname),
            Some("work".into())
        );
        assert_eq!(
            ask_ssh(
                &Lookup {
                    host: "-oProxyCommand=x",
                    user: None,
                    port: None
                },
                Some(&config),
                TEST_PATIENCE,
            ),
            None
        );
    }

    #[test]
    fn reads_the_endpoint_from_ssh_config_output() {
        let text = "user git\nhostname github.com\nport 443\nidentityfile ~/.ssh/id\n";
        assert_eq!(parse_config(text), to("github.com", 443, "git"));
        assert_eq!(parse_config("user git\nport 22\n"), None);
        assert_eq!(parse_config("hostname h\nport x\n"), None);
    }
}
