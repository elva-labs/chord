//! A session under an account whose directory is a home of its own, as an
//! Antigravity CLI account is: the harness runs under that home, and the
//! commands its agent runs under the user's.
//!
//! The harness is pointed at the account with `HOME`, since it keeps its
//! login under the home and no variable of its own moves it. Every process
//! it starts inherits that home, so a command the agent runs would find the
//! account's home where the user's is: no git identity, no `gh` login, none
//! of the user's other dotfiles or tools' settings. Two variables put the
//! user's home back where it matters:
//!
//! - [`USER_HOME_VAR`] names the user's home, which Chord's daemon takes
//!   over `HOME`, so its tool server and hooks, which the harness starts,
//!   find the user's files.
//! - `ZDOTDIR` names a folder of Chord's whose `.zshenv` sets `HOME` back
//!   to the user's and `ZDOTDIR` back to what it was, takes
//!   [`USER_HOME_VAR`] away, then reads the user's own `.zshenv`. zsh
//!   reads that file first in every shell it starts, and later the user's
//!   other startup files under the home it now has. `agy` runs the agent's
//!   commands in `/bin/zsh -c` whatever the user's shell, so each of them
//!   runs with the user's home, startup files and everything under that
//!   home.
//!
//! Where the user's environment already has a `ZDOTDIR`, zsh's own rule
//! for that environment holds: the user's `.zshenv` is read from that
//! folder, not the home. Only what an exported variable carries reaches a
//! shell from a `.zshenv` in the home that set it.
//!
//! What the harness starts other than through zsh keeps the account's home:
//! a server or hook of the user's, the account's or the folder's own that
//! the harness runs directly. `BASH_ENV` is not used for bash: the `agy`
//! that Homebrew installs is a bash script, which would read it and give
//! `agy` itself the user's home.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::adapter::{HOME_VAR, USER_HOME_VAR};

/// The variable zsh reads its startup files from.
pub const ZDOTDIR_VAR: &str = "ZDOTDIR";

/// The variable that holds the `ZDOTDIR` the user's environment had, for
/// Chord's `.zshenv` to set back. Not set where it had none.
pub const USER_ZDOTDIR_VAR: &str = "CHORD_ZDOTDIR";

/// Chord's `.zshenv`, which zsh reads first in a shell started under an
/// account's home.
const ZSHENV: &str = r#"# Written by Chord for a session under an account's home: puts the user's
# home and startup files back for every zsh the session starts.
if [[ -n $CHORD_HOME ]]; then export HOME="$CHORD_HOME"; fi
unset CHORD_HOME
if (( ${+CHORD_ZDOTDIR} )); then
  export ZDOTDIR="$CHORD_ZDOTDIR"
  unset CHORD_ZDOTDIR
else
  unset ZDOTDIR
fi
if [[ -r "${ZDOTDIR:-$HOME}/.zshenv" ]]; then source "${ZDOTDIR:-$HOME}/.zshenv"; fi
"#;

/// The folder Chord's `.zshenv` is in, under the app's own folder.
pub fn zdotdir(home: &Path) -> PathBuf {
    crate::home::dir(home).join("account-home")
}

/// Writes Chord's `.zshenv` where it is not as it should be, whole and
/// moved into place, so a zsh starting meanwhile reads the old text or the
/// new and never part of one.
fn write_zshenv(home: &Path) -> Result<PathBuf, String> {
    let dir = zdotdir(home);
    let path = dir.join(".zshenv");
    if std::fs::read_to_string(&path).is_ok_and(|text| text == ZSHENV) {
        return Ok(dir);
    }
    crate::hook::write_whole(&path, ZSHENV)?;
    Ok(dir)
}

/// The variables a harness is started with to run under the account's home
/// `account`, the user's home being `home` and `env` the environment it is
/// started with otherwise, as the module says. Chord's `.zshenv` is written
/// first where it is not there.
pub fn vars(
    home: &Path,
    account: &Path,
    env: &HashMap<String, String>,
) -> Result<Vec<(String, String)>, String> {
    let zdotdir = write_zshenv(home)?;
    let mut vars = vec![
        (HOME_VAR.to_string(), account.to_string_lossy().into_owned()),
        (
            USER_HOME_VAR.to_string(),
            home.to_string_lossy().into_owned(),
        ),
        (
            ZDOTDIR_VAR.to_string(),
            zdotdir.to_string_lossy().into_owned(),
        ),
    ];
    if let Some(own) = env.get(ZDOTDIR_VAR) {
        vars.push((USER_ZDOTDIR_VAR.to_string(), own.clone()));
    }
    Ok(vars)
}

#[cfg(test)]
#[path = "account_home_tests.rs"]
mod tests;
