//! Git hooks for conversations in a team. Git for Windows runs these with sh too.
use std::{collections::HashMap, fs, io, path::Path, process::Command};

const HOOKS: &str = "applypatch-msg pre-applypatch post-applypatch pre-commit pre-merge-commit \
prepare-commit-msg commit-msg post-commit pre-rebase post-checkout post-merge pre-push \
pre-receive update proc-receive post-receive post-update reference-transaction push-to-checkout \
pre-auto-gc post-rewrite sendemail-validate fsmonitor-watchman p4-changelist p4-prepare-changelist \
p4-post-changelist p4-pre-submit post-index-change";

// Resolve the original hook with Git, in the hook's working directory. Keep
// the final newline of the ref list across shell command substitution.
const SCRIPT: &str = r#"#!/bin/sh
set -e
n=${CHORD_PUSH_INDEX:?}
if test "$GIT_CONFIG_COUNT" -eq "$((n + 1))"; then
    unset "GIT_CONFIG_KEY_$n" "GIT_CONFIG_VALUE_$n"
    export GIT_CONFIG_COUNT=$n
else
    # A wrapper appended more settings. Leave their indices intact.
    export "GIT_CONFIG_KEY_$n=chord.placeholder" "GIT_CONFIG_VALUE_$n="
fi
name=${0##*/}
if test "$name" = pre-push; then
    refs=$(cat && printf .)
    refs=${refs%.}
    printf '%s' "$refs" | "$CHORD_PUSH_GATE" push-gate "$CHORD_PUSH_HOME" "$CHORD_SESSION" || {
        echo 'Chord refused the push. Check the Hand over gates before retrying.' >&2
        exit 1
    }
fi
hook=$(git rev-parse --git-path "hooks/$name")
if ! test -x "$hook"; then
    if test -f "$hook" && test "$(git config --bool advice.ignoredHook || :)" != false; then
        echo "hint: The '$hook' hook was ignored because it's not set as executable." >&2
        echo "hint: Disable this message with git config set advice.ignoredHook false" >&2
    fi
    exit 0
fi
if test "$name" = pre-push; then
    printf '%s' "$refs" | "$hook" "$@"
else
    exec "$hook" "$@"
fi
"#;

/// Append one entry to the login environment's Git configuration. The
/// directory is shared by sessions, so publish complete scripts together.
pub fn install(
    command: &mut Command,
    vars: &HashMap<String, String>,
    home: &Path,
    daemon: &Path,
) -> Result<(), String> {
    let n = vars
        .get("GIT_CONFIG_COUNT")
        .map_or("0", String::as_str)
        .parse::<u32>()
        .ok()
        .filter(|n| *n < i32::MAX as u32)
        .ok_or("Invalid GIT_CONFIG_COUNT")?;
    let dir = crate::home::dir(home).join("git-hooks-v2");
    publish(&dir)
        .map_err(|e| format!("Cannot install Chord's Git hooks in {}: {e}", dir.display()))?;
    command
        .env("GIT_CONFIG_COUNT", (n + 1).to_string())
        .env(format!("GIT_CONFIG_KEY_{n}"), "core.hooksPath")
        .env(format!("GIT_CONFIG_VALUE_{n}"), dir)
        .env("CHORD_PUSH_INDEX", n.to_string())
        .env("CHORD_PUSH_GATE", daemon)
        .env("CHORD_PUSH_HOME", home);
    Ok(())
}

fn publish(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let temp = dir.with_extension(uuid::Uuid::new_v4().simple().to_string());
    fs::create_dir_all(&temp)?;
    for name in HOOKS.split_whitespace() {
        let path = temp.join(name);
        fs::write(&path, SCRIPT)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
    }
    if let Err(e) = fs::rename(&temp, dir) {
        fs::remove_dir_all(temp)?;
        if !dir.is_dir() {
            return Err(e);
        }
    }
    Ok(())
}
