use super::{
    address::Address,
    run::{self, Failure},
    ssh, Machine,
};
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Check {
    Readable {
        url: String,
    },
    Refused {
        message: String,
    },
    UnknownKey {
        url: String,
        host: String,
        port: u16,
        fingerprint: String,
        published: Option<bool>,
    },
    ChangedKey {
        host: String,
    },
    Unreachable,
    NoGit,
}

/// Only Git's diagnostics go to the client. SSH debug traces, headers,
/// helper output containing credentials and URL user information stay here.
pub fn diagnostic(stderr: &str) -> String {
    use std::sync::LazyLock;
    static SECRETS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:[a-z]+://)[^/\s]*@|[?][^\s]*|(?:password|authorization|cookie|secret|token|bearer|private key|gh[pousr]_|github_pat_|glpat-).*").unwrap()
    });
    if stderr.contains("PRIVATE KEY-----") {
        return "Git returned a private key in its diagnostics".into();
    }
    let text = stderr
        .lines()
        .filter(|s| {
            ![
                "debug1:",
                "debug2:",
                "debug3:",
                "OpenSSH_",
                "Authenticated to ",
                "Transferred: ",
                "Bytes per second:",
            ]
            .iter()
            .any(|p| s.starts_with(p))
        })
        .map(|s| SECRETS.replace_all(s, "[redacted]").into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    text.chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .take(8192)
        .collect()
}

fn classify(host: &str, url: &str, raw: &str, ssh: bool) -> Check {
    if ssh
        && (raw.contains("REMOTE HOST IDENTIFICATION HAS CHANGED")
            || raw.contains("REVOKED HOST KEY")
            || raw.contains("host key has changed"))
    {
        return Check::ChangedKey { host: host.into() };
    }
    if let Some(key) = ssh::unknown(raw).filter(|_| ssh) {
        return Check::UnknownKey {
            url: url.into(),
            published: ssh::published(&key.host, &key.fingerprint),
            host: key.host,
            port: key.port,
            fingerprint: key.fingerprint,
        };
    }
    let lower = raw.to_ascii_lowercase();
    if [
        "could not resolve host",
        "could not resolve hostname",
        "connection timed out",
        "connection refused",
        "network is unreachable",
        "no route to host",
        "failed to connect to",
        "operation timed out",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return Check::Unreachable;
    }
    Check::Refused {
        message: diagnostic(raw),
    }
}

impl Machine {
    pub fn probe(&self, url: &str) -> Check {
        let result = (|| {
            let tmp = tempfile::tempdir().map_err(|e| Failure::Refused(e.to_string()))?;
            let effective = self.resolved(tmp.path(), url)?;
            let mut cmd = self.git(tmp.path())?;
            cmd.args(["ls-remote", "--", url]);
            match run::run(cmd, Duration::from_secs(12), |_| true) {
                Err(Failure::Refused(raw)) => Ok(classify(
                    &effective.host,
                    url,
                    &raw,
                    effective.first.as_deref() == Some("ssh"),
                )),
                Err(e) => Err(e),
                Ok(()) => Ok(Check::Readable { url: url.into() }),
            }
        })();
        match result {
            Ok(check) => check,
            Err(Failure::Missing) => Check::NoGit,
            Err(Failure::Timeout) => Check::Unreachable,
            Err(Failure::Refused(raw)) => Check::Refused {
                message: diagnostic(&raw),
            },
        }
    }

    pub fn check(&self, a: Address) -> Check {
        let ssh = match a.first.as_deref() {
            Some(form) => form == "ssh",
            None => {
                self.vars.contains_key("SSH_AUTH_SOCK")
                    || ["id_ed25519", "id_ecdsa", "id_rsa"]
                        .iter()
                        .any(|name| self.home.join(".ssh").join(name).is_file())
            }
        };
        let (one, two) = if ssh {
            (a.ssh, a.https)
        } else {
            (a.https, a.ssh)
        };
        let first = self.probe(&one);
        if matches!(
            first,
            Check::Readable { .. }
                | Check::NoGit
                | Check::ChangedKey { .. }
                | Check::UnknownKey { .. }
        ) {
            return first;
        }
        match (first, self.probe(&two)) {
            (Check::Refused { message: a }, Check::Refused { message: b }) => Check::Refused {
                message: format!("{a}\n\n{b}"),
            },
            (refused @ Check::Refused { .. }, Check::Unreachable) => refused,
            (_, second) => second,
        }
    }
}

#[test]
fn only_explicit_server_errors_get_specific_answers() {
    let fp = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";
    let lines=format!("debug1: Server host key: ssh-ed25519 {fp}\r\nNo ED25519 host key is known for github.com and you have requested strict checking.\r\nHost key verification failed.");
    let answer = |text: &str| classify("github.com", "git@github.com:team/demo", text, true);
    assert!(matches!(
        answer(&lines),
        Check::UnknownKey {
            published: Some(true),
            ..
        }
    ));
    assert!(matches!(
        answer(&format!("{lines}\nREMOTE HOST IDENTIFICATION HAS CHANGED!")),
        Check::ChangedKey { .. }
    ));
    assert!(matches!(
        answer("Host key verification failed."),
        Check::Refused { .. }
    ));
    assert!(matches!(
        answer("ssh: Could not resolve hostname forge.test"),
        Check::Unreachable
    ));
}
