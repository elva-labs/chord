//! Where a path or a pty id points. A plain path is on this machine. One
//! that starts with `chord://<machine id>` is on one of the account's
//! machines, reached through the relay. The part after the host goes to
//! that machine unchanged.
//!
//! A path that starts with `ssh://<user@name>` was kept by a Chord that
//! reached machines over ssh. It is read as on another machine, so it is
//! never taken for one here, and nothing connects to its host.
//!
//! A host is the whole start of its paths, scheme included.

/// The scheme of a path on one of the account's machines, through the relay.
pub const CHORD: &str = "chord://";

/// The scheme of a path on a machine Chord once reached over ssh.
pub const SSH: &str = "ssh://";

/// Where a path or a pty id points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Local(String),
    /// `rest` is the path on the host, or the pty id there.
    Remote {
        host: String,
        rest: String,
    },
}

pub fn route(value: &str) -> Route {
    let Some(scheme) = [CHORD, SSH]
        .into_iter()
        .find(|scheme| value.starts_with(scheme))
    else {
        return Route::Local(value.to_string());
    };
    let end = value[scheme.len()..]
        .find(['/', '#'])
        .map_or(value.len(), |at| scheme.len() + at);
    let (host, tail) = value.split_at(end);
    Route::Remote {
        host: host.to_string(),
        // A Windows path needs a slash between the host and the drive
        // or UNC prefix. That slash belongs to the address alone.
        rest: match tail.as_bytes() {
            [b'/', b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..] | [b'/', b'\\', b'\\', ..] => {
                &tail[1..]
            }
            _ => tail.strip_prefix('#').unwrap_or(tail),
        }
        .to_string(),
    }
}

/// The machine id of a host, or none for one that is not a machine of the
/// account's.
pub fn machine_of(host: &str) -> Option<&str> {
    host.strip_prefix(CHORD)
        .filter(|machine| !machine.is_empty())
}

/// The host of the account's machine with `machine` as its id.
pub fn relay_host(machine: &str) -> String {
    format!("{CHORD}{machine}")
}

/// A path on the host, as the window sees it.
///
/// The result always routes to `host` with a path there, whatever the host
/// sent: a path that does not start with `/` is put under the root, so it
/// can neither run on into the host's name, as `en/srv` after `box` would
/// name `boxen`, nor be read as a pty id, as `#pty-1` would.
pub fn with_host(host: &str, path: &str) -> String {
    if path.is_empty() || path.starts_with('/') {
        format!("{host}{path}")
    } else {
        format!("{host}/{path}")
    }
}

/// A pty id on the host, as the window sees it.
pub fn with_host_id(host: &str, id: &str) -> String {
    format!("{host}#{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_path_is_local() {
        assert_eq!(route("/home/ada"), Route::Local("/home/ada".into()));
        assert_eq!(route("C:\\repo"), Route::Local("C:\\repo".into()));
    }

    #[test]
    fn a_path_kept_from_ssh_is_on_another_machine_that_is_not_the_accounts() {
        assert_eq!(
            route("ssh://ada@lab/home/ada/repo"),
            Route::Remote {
                host: "ssh://ada@lab".into(),
                rest: "/home/ada/repo".into()
            }
        );
        assert_eq!(machine_of("ssh://ada@lab"), None);
    }

    #[test]
    fn a_chord_path_keeps_its_scheme_in_the_host() {
        let machine = "8d0c5a7e-2f61-4a8e-9a39-6f1f0f2c1b44";
        let path = format!("chord://{machine}/home/ada/repo");
        let Route::Remote { host, rest } = route(&path) else {
            panic!("a chord path is remote");
        };
        assert_eq!(host, relay_host(machine));
        assert_eq!(rest, "/home/ada/repo");
        assert_eq!(machine_of(&host), Some(machine));
        assert_eq!(with_host(&host, &rest), path);
        assert_eq!(
            route(&format!("chord://{machine}#pty-3")),
            Route::Remote {
                host: host.clone(),
                rest: "pty-3".into()
            }
        );
        assert_eq!(
            with_host_id(&host, "pty-3"),
            format!("chord://{machine}#pty-3")
        );
        assert_eq!(machine_of("chord://"), None);
    }

    #[test]
    fn windows_paths_round_trip_through_a_machine_address() {
        for path in [r"C:\Users\user\work", r"\\server\share\work"] {
            let Route::Remote { rest, .. } = route(&with_host("chord://box", path)) else {
                panic!("expected a remote path");
            };
            assert_eq!(rest, path);
        }
    }

    #[test]
    fn a_path_from_the_host_always_stays_on_it() {
        assert_eq!(with_host("chord://m1", "/repo"), "chord://m1/repo");
        assert_eq!(with_host("chord://m1", "en/srv"), "chord://m1/en/srv");
        assert_eq!(with_host("chord://m1", "#pty-1"), "chord://m1/#pty-1");
        assert_eq!(with_host("chord://m1", ""), "chord://m1");
        assert_eq!(with_host_id("chord://m1", "pty-1"), "chord://m1#pty-1");
    }
}
