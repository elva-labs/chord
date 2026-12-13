//! Where a path or a pty id points. A plain path is on this machine. One
//! that starts with `ssh://host` is on a machine reached over ssh, and one
//! that starts with `chord://<machine id>` is on one of the account's
//! machines reached through the relay. The part after the host goes to that
//! machine unchanged.
//!
//! The host of an ssh path is its `user@name`, as ssh names it. The host
//! of a relay path is the whole `chord://<machine id>`, so the two never
//! meet: a host key that starts with [`CHORD`] is a relay machine, and any
//! other is an ssh one.

/// The scheme of a path on a machine reached over ssh.
pub const SSH: &str = "ssh://";

/// The scheme of a path on one of the account's machines, through the relay.
pub const CHORD: &str = "chord://";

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
    let (after, keep) = if let Some(after) = value.strip_prefix(SSH) {
        (after, "")
    } else if let Some(after) = value.strip_prefix(CHORD) {
        (after, CHORD)
    } else {
        return Route::Local(value.to_string());
    };
    let end = after.find(['/', '#']).unwrap_or(after.len());
    let host = format!("{keep}{}", &after[..end]);
    let tail = &after[end..];
    let rest = tail.strip_prefix('#').unwrap_or(tail).to_string();
    Route::Remote { host, rest }
}

/// Whether `host` is one of the account's machines, reached through the
/// relay.
pub fn is_relay(host: &str) -> bool {
    host.starts_with(CHORD)
}

/// The machine id of a relay host, or none for an ssh host.
pub fn machine_of(host: &str) -> Option<&str> {
    host.strip_prefix(CHORD)
        .filter(|machine| !machine.is_empty())
}

/// The host key of the account's machine with `machine` as its id.
pub fn relay_host(machine: &str) -> String {
    format!("{CHORD}{machine}")
}

/// The start every path on `host` shares.
fn root(host: &str) -> String {
    if is_relay(host) {
        host.to_string()
    } else {
        format!("{SSH}{host}")
    }
}

/// A path on the host, as the window sees it.
///
/// The result always routes to `host` with a path there, whatever the host
/// sent: a path that does not start with `/` is put under the root, so it
/// can neither run on into the host's name, as `en/srv` after `box` would
/// name `boxen`, nor be read as a pty id, as `#pty-1` would.
pub fn with_host(host: &str, path: &str) -> String {
    let root = root(host);
    if path.is_empty() || path.starts_with('/') {
        format!("{root}{path}")
    } else {
        format!("{root}/{path}")
    }
}

/// A pty id on the host, as the window sees it.
pub fn with_host_id(host: &str, id: &str) -> String {
    format!("{}#{id}", root(host))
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
    fn an_ssh_path_names_its_user_and_host() {
        assert_eq!(
            route("ssh://ada@lab/home/ada/repo"),
            Route::Remote {
                host: "ada@lab".into(),
                rest: "/home/ada/repo".into()
            }
        );
        assert!(!is_relay("ada@lab"));
        assert_eq!(machine_of("ada@lab"), None);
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
        assert!(is_relay(&host));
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
    fn a_path_from_the_host_always_stays_on_it() {
        assert_eq!(with_host("lab", "/repo"), "ssh://lab/repo");
        assert_eq!(with_host("lab", "en/srv"), "ssh://lab/en/srv");
        assert_eq!(with_host("chord://m1", "en/srv"), "chord://m1/en/srv");
        assert_eq!(with_host("chord://m1", "#pty-1"), "chord://m1/#pty-1");
        assert_eq!(with_host("chord://m1", ""), "chord://m1");
        assert_eq!(with_host_id("lab", "pty-1"), "ssh://lab#pty-1");
    }
}
