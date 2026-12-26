#!/usr/bin/env bash
# Says which parts of CI a pull request's changed files can affect.
#
#   scripts/ci-areas.sh < changed-files.txt          prints key=value lines
#   scripts/ci-areas.sh --jobs < changed-files.txt   prints the jobs that run
#   scripts/ci-areas.sh --all                        everything runs
#
# One path per line on standard input. The output is the gate job's:
#
#   rust      the core and the app's Rust, and what its tests read
#   frontend  the Svelte app, its unit and browser tests, and what they read
#   words     the naming check, which reads text in src, src-tauri, docs and README
#   phone     the phone app's page: its types, units and browser tests, which
#             take the desktop's style sheets and shared components too
#   apk       the phone app's Android build, of its page, its crate and the
#             chord-link it builds on
#   emulator  the phone app's device check on an emulator: the Android build,
#             which the check installs, and the check itself
#   simulator the iPhone app, its page and the storage tests in the phone and chord-link
#   docs_only neither rust, frontend nor phone applies; only the naming check runs
#
# A path the script does not recognise sets every flag, so a new kind of file
# is tested until someone says what it affects.

set -euo pipefail

rust=false
frontend=false
words=false
phone=false
apk=false
simulator=false
device=false

everything() {
  rust=true
  frontend=true
  words=true
  phone=true
  apk=true
  simulator=true
}

# Paths that change nothing a test can see.
inert() {
  case "$1" in
    src/* | src-tauri/* | tests/* | static/* | phone/* | docs/app-icon.png) return 1 ;;
    .claude/* | .codex/* | .vscode/* | .gitignore | .gitattributes | LICENSE) return 0 ;;
    docs/* | *.md) return 0 ;;
  esac
  return 1
}

# Files outside src-tauri that the Rust tests read.
rust_reads() {
  case "$1" in
    known-plugins.toml | tests/fixtures/* | src/lib/agents.svelte.ts) return 0 ;;
    docs/grok.md | docs/manifests.md) return 0 ;;
  esac
  return 1
}

# Files inside src-tauri that the unit, browser and driver tests read.
frontend_reads() {
  case "$1" in
    src-tauri/frame-policy.txt | src-tauri/tauri.conf.json | src-tauri/tauri.dev.conf.json) return 0 ;;
    src-tauri/windows/hooks.nsh | src-tauri/crates/core/fixtures/gate-reasons.json) return 0 ;;
    src-tauri/crates/link/src/protocol.rs | src-tauri/crates/core/src/settings.rs) return 0 ;;
    src-tauri/crates/core/src/styles.rs | src-tauri/crates/core/src/going_on.rs) return 0 ;;
    src-tauri/crates/core/src/more.rs | src-tauri/crates/core/src/going_on_tests.rs) return 0 ;;
    src-tauri/crates/core/src/claude_history_tests.rs | src-tauri/crates/core/src/claude_stream.rs) return 0 ;;
  esac
  return 1
}

classify() {
  local path=$1
  case "$path" in
    .github/* | scripts/*)
      everything
      return
      ;;
  esac
  # The naming check scans text in these places.
  case "$path" in
    src/* | docs/* | README.md) words=true ;;
    src-tauri/*.rs | src-tauri/*.json | src-tauri/*.toml) words=true ;;
    package.json | package-lock.json) words=true ;;
  esac
  # Read by the browser tier.
  case "$path" in
    README.md | docs/app-icon.png) frontend=true ;;
  esac
  if rust_reads "$path"; then
    rust=true
  fi
  if frontend_reads "$path"; then
    frontend=true
  fi
  # The phone app takes the desktop's style sheets and components, and
  # builds on chord-link and the workspace's lock file.
  case "$path" in
    src/lib/*) phone=true simulator=true ;;
    src-tauri/crates/link/* | src-tauri/Cargo.toml | src-tauri/Cargo.lock) apk=true simulator=true ;;
    package.json | package-lock.json | dev-port.js | svelte-warnings.js) phone=true apk=true simulator=true ;;
  esac
  if inert "$path"; then
    return
  fi
  case "$path" in
    phone/src-tauri/gen/android/*) apk=true ;;
    phone/src-tauri/gen/apple/* | phone/src-tauri/Info.ios.plist | phone/src-tauri/tauri.ios*.json) simulator=true ;;
    phone/src-tauri/*) rust=true apk=true simulator=true ;;
    phone/tests/device/*) phone=true device=true ;;
    phone/tests/* | phone/playwright.config.ts) phone=true ;;
    phone/*) phone=true apk=true simulator=true ;;
    src-tauri/*) rust=true ;;
    Cargo.toml | Cargo.lock | rust-toolchain | rust-toolchain.toml) rust=true ;;
    src/* | tests/* | static/*) frontend=true ;;
    package.json | package-lock.json | dev-port.js | window-policy.js | svelte-warnings.js) frontend=true ;;
    vite.config.* | svelte.config.* | tsconfig*.json | vitest*.ts | playwright.config.*) frontend=true ;;
    known-plugins.toml | docs/app-icon.png) ;;
    *) everything ;;
  esac
}

mode="flags"
if [ "${1:-}" = "--jobs" ]; then
  mode="jobs"
fi

if [ "${1:-}" = "--all" ]; then
  everything
else
  while IFS= read -r path || [ -n "$path" ]; do
    [ -n "$path" ] && classify "$path"
  done
fi

emulator=false
if $apk || $device; then
  emulator=true
fi

docs_only=false
if ! $rust && ! $frontend && ! $phone && ! $apk && ! $simulator; then
  docs_only=true
fi

if [ "$mode" = "jobs" ]; then
  echo "Gate"
  $words && echo "Words"
  $frontend && echo "Frontend"
  $frontend && echo "Browser tests (chromium 1 to 4 of 4, webkit 1 and 2 of 2)"
  $rust && echo "Core (Linux, macOS)"
  $rust && echo "Daemon (musl)"
  $phone && echo "Phone"
  $apk && echo "Phone APK (arm64)"
  $emulator && echo "Phone on an emulator"
  $simulator && echo "Phone on an iPhone simulator (merge queue)"
  if $rust || $frontend; then echo "Real app (Linux)"; fi
  echo "CI passed"
else
  echo "rust=$rust"
  echo "frontend=$frontend"
  echo "words=$words"
  echo "phone=$phone"
  echo "apk=$apk"
  echo "emulator=$emulator"
  echo "simulator=$simulator"
  echo "docs_only=$docs_only"
fi
