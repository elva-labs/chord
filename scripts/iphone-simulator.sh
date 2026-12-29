#!/usr/bin/env bash
# Build the phone's debug app and check its lock and its pairing on
# a fresh iPhone, with a simulated face answering the prompt.
set -euo pipefail

cd "$(dirname "$0")/.."
# Tauri passes PATH to xcodebuild but drops DEVELOPER_DIR.
if [ -n "${DEVELOPER_DIR:-}" ]; then
  export PATH="$DEVELOPER_DIR/usr/bin:$PATH"
fi
apple=phone/src-tauri/gen/apple
if [ -z "${CHORD_SECOND_IPHONE:-}" ]; then
  (
    cd "$apple"
    mkdir -p Externals assets
    xcodegen generate
  )
  # Xcode signs a simulator build ad hoc, with no identity. The keychain refuses
  # an app that is not signed at all.
  npm run phone:tauri -- ios build --ci --debug --target aarch64-sim \
    --config "$PWD/phone/src-tauri/tauri.ios.dev.conf.json"
fi

app="$apple/build/arm64-sim/Chord.app"
bundle=com.elvalabs.chord.dev
test "$(plutil -extract CFBundleIdentifier raw "$app/Info.plist")" = "$bundle"
# Simulator entitlements live in the executable. Read the arm64 words
# in byte order to check what Xcode actually embedded.
xcrun otool -X -s __TEXT __entitlements "$app/Chord" | python3 -c '
import plistlib, sys
data = b"".join(bytes.fromhex(word)[::-1] for line in sys.stdin for word in line.split()[1:])
if plistlib.loads(data)["aps-environment"] != "development":
    sys.exit("The simulator needs the APNs sandbox")
'
for key in CFBundleShortVersionString CFBundleVersion; do
  expected=$(plutil -extract "$key" raw "$apple/chord-phone_iOS/Info.plist")
  test "$(plutil -extract "$key" raw "$app/Info.plist")" = "$expected"
done

. scripts/iphone-boot.sh
name="Chord $$"
picture=${1:-}
screen=
answering=
stop_answering() {
  if [ -n "$answering" ]; then
    kill "$answering" || true
    wait "$answering" || true
    answering=
  fi
}
cleanup() {
  status=$?
  local gone=
  stop_answering
  if [ "$status" -ne 0 ] && [ -n "$screen" ] && iphone_gone; then
    gone=1
    echo "The simulator is gone from the Mac." >&2
  fi
  if [ "$status" -ne 0 ] && [ -z "$gone" ] && [ -n "${screen:-}" ]; then
    echo "What the system said of the prompt:"
    simctl 60 spawn "$device" log show --last 15m --style compact \
      --predicate 'subsystem == "com.apple.LocalAuthentication" AND (process == "Chord" OR process == "coreauthd")' |
      grep -iE 'cancel|error|fail|interactive|evaluat' | tail -n 60 || true
  fi
  remove_iphone "$name"
  if [ -n "${screen:-}" ]; then
    rm -f "$screen/page.png" "$screen/read"
    rmdir "$screen"
  fi
  # A fresh iPhone gets the same check, once, with the app already built.
  if [ -n "$gone" ] && [ -z "${CHORD_SECOND_IPHONE:-}" ]; then
    echo "Starting over with a fresh one." >&2
    CHORD_SECOND_IPHONE=1 exec "$PWD/scripts/iphone-simulator.sh" ${picture:+"$picture"}
  fi
}
trap cleanup EXIT
start_iphone "$name" "$app"

screen=$(mktemp -d)
xcrun swiftc phone/src-tauri/ios/Sources/NoticeState.swift scripts/iphone-notices.swift -o "$screen/read"
"$screen/read"
xcrun swiftc scripts/iphone-screen.swift -o "$screen/read"
# Waits for the first text, failing if any of the others shows meanwhile.
check_screen() {
  "$screen/read" "$device" "$screen/page.png" "$@"
}
face() {
  simctl 60 spawn "$device" notifyutil "$@"
}
# Shows the prompt a face until the screen has the text. A face shown as the
# prompt comes up is lost, so it is shown again.
answer() {
  while :; do
    face -p "com.apple.BiometricKit_Sim.pearl.$1"
    sleep 5
  done &
  answering=$!
  check_screen "${@:2}"
  stop_answering
}
leave() {
  simctl 60 launch "$device" com.apple.Preferences
  check_screen Settings
}
# A different PID means the app restarted instead of returning.
return_to_app() {
  local now
  now=$(simctl 60 launch "$device" "$bundle")
  if [ "$now" != "$launch" ]; then
    echo "The app restarted instead of returning: it was \"$launch\" and is \"$now\". What the system said of its end:"
    simctl 60 spawn "$device" log show --last 5m --style compact \
      --predicate "process IN {\"runningboardd\", \"SpringBoard\", \"ReportCrash\", \"launchd_sim\"} AND eventMessage CONTAINS \"$bundle\"" |
      grep -iE 'exit|terminat|kill|crash|watchdog|jetsam|0x8badf00d' | tail -n 40 || true
    return 1
  fi
}

# Waits for the prompt. iOS gives up on showing one that takes it more than
# five seconds, which a busy virtual Mac can need, and the app asks again only
# once it is returned to.
prompted() {
  local status=0
  check_screen "$prompt" "$open" || status=$?
  if [ "$status" -eq 2 ]; then
    echo "No prompt came, so the app is left and returned to once."
    leave
    return_to_app
    status=0
    check_screen "$prompt" "$open" || status=$?
  fi
  return "$status"
}

# The prompt's title is a line of its own. Chord's lock page names Face ID too,
# in a sentence, and shows before the prompt does.
prompt="=Face ID"
open="Your sessions, on your phone"
locked="Chord is locked"

for page in scripts/iphone-screens/locked-*.png; do
  "$screen/read" --picture "$page" "$locked"
  if "$screen/read" --picture "$page" "$prompt"; then
    echo "The lock page in $page reads as the system's prompt"
    exit 1
  fi
done

face -s com.apple.BiometricKit.enrollmentChanged 1
face -p com.apple.BiometricKit.enrollmentChanged
launch=$(simctl 300 launch "$device" "$bundle")
echo "$launch"

echo "It starts locked, and the page is covered while the scene is inactive."
prompted
check_screen "$prompt" "$open" "$locked"

echo "A face that is not recognised, and a prompt put away, leave it closed."
answer nomatch "Face Not Recognized" "$open"
leave
return_to_app
prompted

echo "A face that matches opens it."
answer match "$open"

echo "Leaving locks it, and it shows nothing on the way back."
leave
return_to_app
prompted
answer match "$open"
if [ -n "$picture" ]; then
  cp "$screen/page.png" "$picture"
fi

echo "A pairing code reaches the app, which refuses it as it talks to no account."
# Nothing can type on a simulator, so the app's debug build enters the code.
simctl 60 terminate "$device" "$bundle"
SIMCTL_CHILD_CHORD_PROBE_CODE=HX4F9KQ2 simctl 60 launch "$device" "$bundle"
prompted
answer match "Refused: This build of Chord talks to no account"
