#!/usr/bin/env bash
# Fails when chord-link, the crate a phone builds on, depends on anything of
# the desktop's, on any platform: git, ptys, file watching, SQLite, the
# window or the core itself. Run it from anywhere in the repository.
set -euo pipefail

cd "$(dirname "$0")/../src-tauri"

desktop='^(chord-core|git2|libgit2-sys|portable-pty|notify|rusqlite|libsqlite3-sys|tauri|wry|webkit2gtk)$'

tree=$(cargo tree -p chord-link -e normal --target all --prefix none)
found=$(awk '{ print $1 }' <<<"$tree" | sort -u | grep -E "$desktop" || true)

if [ -n "$found" ]; then
  echo "chord-link depends on what only the desktop has:"
  echo "$found"
  exit 1
fi
echo "chord-link depends on nothing of the desktop's."
