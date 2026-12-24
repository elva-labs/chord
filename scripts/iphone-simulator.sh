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
(
  cd "$apple"
  mkdir -p Externals assets
  xcodegen generate
)
# Xcode signs a simulator build ad hoc, with no identity. The keychain refuses
# an app that is not signed at all.
npm run phone:tauri -- ios build --ci --debug --target aarch64-sim \
  --config "$PWD/phone/src-tauri/tauri.ios.dev.conf.json"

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

# A simulator can stop answering, even during cleanup.
simctl() {
  local seconds=$1
  shift
  perl -e 'alarm shift; exec @ARGV' "$seconds" xcrun simctl "$@"
}

# The runner's available runtimes can differ from its installed SDKs, and some
# support a single other model.
model=com.apple.CoreSimulator.SimDeviceType.iPhone-17
runtime=$(simctl 60 list runtimes -j | jq -er --arg model "$model" '
  [.runtimes[] | select(.isAvailable and (.identifier | contains(".iOS-27-"))
    and any(.supportedDeviceTypes[]; .identifier == $model))]
  | max_by(.version | split(".") | map(tonumber)) | .identifier')
screen=
answering=
device=$(simctl 60 create "Chord $$" "$model" "$runtime")
stop_answering() {
  if [ -n "$answering" ]; then
    kill "$answering" || true
    wait "$answering" || true
    answering=
  fi
}
cleanup() {
  status=$?
  stop_answering
  if [ "$status" -ne 0 ] && [ -n "${screen:-}" ]; then
    echo "What the system said of the prompt:"
    simctl 60 spawn "$device" log show --last 15m --style compact \
      --predicate 'subsystem == "com.apple.LocalAuthentication" AND (process == "Chord" OR process == "coreauthd")' |
      grep -iE 'cancel|error|fail|interactive|evaluat' | tail -n 60 || true
  fi
  simctl 60 shutdown "$device" || true
  simctl 60 delete "$device" || true
  if [ -n "${screen:-}" ]; then
    rm -f "$screen/page.png" "$screen/read"
    rmdir "$screen"
  fi
}
trap cleanup EXIT
simctl 600 bootstatus "$device" -b
simctl 180 install "$device" "$app"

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
  test "$(simctl 60 launch "$device" "$bundle")" = "$launch"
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
launch=$(simctl 180 launch "$device" "$bundle")
echo "$launch"

echo "It starts locked, and the page is covered while the scene is inactive."
check_screen "$prompt" "$open"
check_screen "$prompt" "$open" "$locked"

echo "A face that is not recognised, and a prompt put away, leave it closed."
answer nomatch "Face Not Recognized" "$open"
leave
return_to_app
check_screen "$prompt" "$open"

echo "A face that matches opens it."
answer match "$open"

echo "Leaving locks it, and it shows nothing on the way back."
leave
return_to_app
check_screen "$prompt" "$open"
answer match "$open"
if [ -n "${1:-}" ]; then
  cp "$screen/page.png" "$1"
fi

echo "A pairing code reaches the app, which refuses it as it talks to no account."
# Nothing can type on a simulator, so the app's debug build enters the code.
simctl 60 terminate "$device" "$bundle"
SIMCTL_CHILD_CHORD_PROBE_CODE=HX4F9KQ2 simctl 60 launch "$device" "$bundle"
check_screen "$prompt" "$open"
answer match "Refused: This build of Chord talks to no account"
