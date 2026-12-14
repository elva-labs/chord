//! Clears what Chord kept for reaching machines over ssh, which it does not
//! do: another machine is reached through the account's relay.
//!
//! The desktop's own folder held a key for each paired machine, the host
//! keys it knew, and the list of machines. The keys open nothing but
//! Chord's daemon and are deleted with the host keys. The list is renamed
//! and kept, so the user can read which machines to sign in.
//!
//! A paired machine held a line in `~/.ssh/authorized_keys` whose key could
//! only run the daemon. That line is removed, and every other line of the
//! file is left byte for byte as it is.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::hook;
use crate::migrate::runs_daemon;

/// The list of paired machines, and the name it is kept under.
const REMOTES: &str = "remotes.json";
pub const KEPT_REMOTES: &str = "remotes-from-ssh.json";

/// Deletes the app's ssh keys and known hosts from its folder under `home`
/// and renames the list of machines. Doing it again changes nothing. Each
/// is tried whether or not another fails; the error names those that did.
pub fn clear_desktop(home: &Path) -> Result<(), String> {
    let dir = crate::home::dir(home);
    let mut failed = Vec::new();
    let mut tried = |path: PathBuf, done: std::io::Result<()>| match done {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            failed.push(format!("{}: {error}", path.display()));
        }
        _ => {}
    };
    let keys = dir.join("keys");
    tried(keys.clone(), std::fs::remove_dir_all(&keys));
    let known_hosts = dir.join("known_hosts");
    tried(known_hosts.clone(), std::fs::remove_file(&known_hosts));
    let remotes = dir.join(REMOTES);
    tried(
        remotes.clone(),
        std::fs::rename(&remotes, dir.join(KEPT_REMOTES)),
    );
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

pub(crate) fn authorized_keys(home: &Path) -> PathBuf {
    home.join(".ssh").join("authorized_keys")
}

/// Removes the lines of `~/.ssh/authorized_keys` whose key could only run
/// Chord's daemon. Says whether there were any. A file that changes while
/// this runs is left for the next time.
pub fn unpair(home: &Path) -> Result<bool, String> {
    let path = authorized_keys(home);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("could not be read: {error}")),
    };
    let kept: String = text
        .split_inclusive('\n')
        .filter(|line| !only_runs_daemon(line))
        .collect();
    if kept == text {
        return Ok(false);
    }
    hook::write_whole_over(&path, &kept, Some(&text))
}

/// Whether a line's forced command is the daemon serving, under the app's
/// present name or its earlier one, and nothing else. A command that runs
/// more than that is the user's own.
fn only_runs_daemon(line: &str) -> bool {
    split_options(line.trim())
        .and_then(|(options, _)| command_option(options).map(|(start, end)| &options[start..end]))
        .and_then(|command| command.strip_suffix(" serve"))
        .is_some_and(|program| {
            runs_daemon(program)
                && !program.contains(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|'))
        })
}

/// A line of authorized_keys split into its options and the key after
/// them, at the first space outside quotes. None for a line without
/// options.
fn split_options(line: &str) -> Option<(&str, &str)> {
    let (mut quoted, mut escaped) = (false, false);
    for (at, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => {
                let options = &line[..at];
                return options
                    .contains('=')
                    .then(|| (options, line[at..].trim_start()));
            }
            _ => {}
        }
    }
    None
}

/// Where the value of the `command="…"` option is in a line's options,
/// whichever place it has among them.
fn command_option(options: &str) -> Option<(usize, usize)> {
    let (mut quoted, mut escaped) = (false, false);
    let mut starts = vec![0];
    for (at, c) in options.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => starts.push(at + 1),
            _ => {}
        }
    }
    const NAME: &str = "command=\"";
    let start = starts.into_iter().find(|start| {
        options
            .get(*start..*start + NAME.len())
            .is_some_and(|name| name.eq_ignore_ascii_case(NAME))
    })? + NAME.len();
    let mut escaped = false;
    for (at, c) in options[start..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Some((start, start + at)),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const OWN: &str = "ssh-ed25519 AAAA me@laptop";

    fn authorized(home: &Path, text: &str) -> PathBuf {
        let path = authorized_keys(home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_line_is_chords_when_all_its_key_can_do_is_run_the_daemon() {
        for line in [
            "command=\"/h/.chord/bin/chord-remote serve\",restrict ssh-ed25519 AAAA chord chord",
            "command=\"/h/.agent-workbench/bin/agent-workbench-remote serve\",restrict ssh-ed25519 AAAA agent-workbench",
            "from=\"10.0.0.1,10.0.0.2\",command=\"/opt/homebrew/bin/chord-remote serve\",no-pty ssh-ed25519 AAAA me@laptop",
            "restrict,Command=\"chord-remote serve\" ssh-ed25519 AAAA\r\n",
        ] {
            assert!(only_runs_daemon(line), "{line}");
        }
        for line in [
            "",
            "# command=\"chord-remote serve\"",
            "ssh-ed25519 AAAA chord",
            "command=\"/usr/bin/other serve\",restrict ssh-ed25519 AAAA chord",
            "command=\"chord-remote serve --weird\" ssh-ed25519 AAAA chord",
            "command=\"/bin/chord-remote-wrapper serve\" ssh-ed25519 AAAA",
            "command=\"backup; /bin/chord-remote serve\" ssh-ed25519 AAAA",
            "environment=\"A=command=\\\"chord-remote serve\\\"\" ssh-ed25519 AAAA",
        ] {
            assert!(!only_runs_daemon(line), "{line}");
        }
    }

    #[test]
    fn unpairing_removes_chords_lines_and_leaves_the_rest_as_they_are() {
        let home = Scratch::new("ssh-leftovers-unpair");
        let path = authorized(
            &home,
            &format!("# mine\r\n\n{OWN}\ncommand=\"/h/.chord/bin/chord-remote serve\",restrict ssh-ed25519 BBBB chord\n  {OWN} two"),
        );
        assert_eq!(unpair(&home), Ok(true));
        let left = format!("# mine\r\n\n{OWN}\n  {OWN} two");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), left);
        assert_eq!(unpair(&home), Ok(false));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), left);
    }

    #[test]
    fn a_last_line_without_a_newline_goes_and_the_line_before_keeps_its_own() {
        let home = Scratch::new("ssh-leftovers-last");
        let path = authorized(
            &home,
            &format!("{OWN}\ncommand=\"chord-remote serve\",restrict ssh-ed25519 BBBB chord"),
        );
        assert_eq!(unpair(&home), Ok(true));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{OWN}\n"));
    }

    #[test]
    fn a_file_that_is_not_text_is_left_as_it_is() {
        let home = Scratch::new("ssh-leftovers-binary");
        let path = authorized(&home, "");
        let bytes = b"command=\"chord-remote serve\" ssh-ed25519 BBBB\n\xff\xfe\n";
        std::fs::write(&path, bytes).unwrap();
        assert!(unpair(&home).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_changed_where_it_points_and_stays_linked() {
        let home = Scratch::new("ssh-leftovers-link");
        let target = home.join("kept").join("authorized_keys");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(
            &target,
            format!("{OWN}\ncommand=\"chord-remote serve\",restrict ssh-ed25519 BBBB chord\n"),
        )
        .unwrap();
        let link = authorized_keys(&home);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(unpair(&home), Ok(true));
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            format!("{OWN}\n")
        );
        let left: Vec<_> = std::fs::read_dir(link.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["authorized_keys"]);
    }

    #[cfg(unix)]
    #[test]
    fn unpairing_keeps_who_may_read_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let home = Scratch::new("ssh-leftovers-mode");
        let path = authorized(
            &home,
            "command=\"chord-remote serve\",restrict ssh-ed25519 BBBB chord\n",
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(unpair(&home), Ok(true));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_machine_with_no_authorized_keys_has_nothing_to_remove() {
        let home = Scratch::new("ssh-leftovers-none");
        assert_eq!(unpair(&home), Ok(false));
        assert!(!home.join(".ssh").exists());
    }

    #[test]
    fn the_desktops_keys_and_known_hosts_go_and_the_list_is_kept_renamed() {
        let home = Scratch::new("ssh-leftovers-desktop");
        let dir = crate::home::dir(&home);
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(dir.join("keys").join("ada_lab"), "key").unwrap();
        std::fs::write(dir.join("known_hosts"), "lab ssh-ed25519 AAAA\n").unwrap();
        std::fs::write(dir.join(REMOTES), "[]").unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        for _ in 0..2 {
            clear_desktop(&home).unwrap();
            assert!(!dir.join("keys").exists());
            assert!(!dir.join("known_hosts").exists());
            assert!(!dir.join(REMOTES).exists());
            assert_eq!(
                std::fs::read_to_string(dir.join(KEPT_REMOTES)).unwrap(),
                "[]"
            );
            assert!(dir.join("settings.json").exists());
        }
    }

    #[test]
    fn a_home_chord_never_ran_in_is_left_without_a_folder() {
        let home = Scratch::new("ssh-leftovers-fresh");
        clear_desktop(&home).unwrap();
        assert_eq!(std::fs::read_dir(&*home).unwrap().count(), 0);
    }
}
