#!/usr/bin/env bash
# Fails when a crate a phone builds on depends on anything of the desktop's,
# on any platform:
#
#   chord-link   the account and the relay: no git, ptys, file watching,
#                SQLite, the window or the core itself
#   chord-phone  the phone app, on chord-link alone: none of that either,
#                apart from the window, which on a phone is Tauri's
#
# Run it from anywhere in the repository.
set -euo pipefail

cd "$(dirname "$0")/../src-tauri"

core='chord-core|git2|libgit2-sys|portable-pty|notify|rusqlite|libsqlite3-sys'
window='tauri|wry|webkit2gtk'
status=0

check() {
  local crate=$1 forbidden=$2
  local tree found
  tree=$(cargo tree -p "$crate" -e normal --target all --prefix none)
  found=$(awk '{ print $1 }' <<<"$tree" | sort -u | grep -E "^($forbidden)$" || true)
  if [ -n "$found" ]; then
    echo "$crate depends on what only the desktop has:"
    echo "$found"
    status=1
  else
    echo "$crate depends on nothing of the desktop's."
  fi
}

check chord-link "$core|$window"
check chord-phone "$core"

exit $status
