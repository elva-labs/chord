#!/usr/bin/env bash
# Build the phone's debug app and check its closed page on a fresh iPhone.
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
npm run phone:tauri -- ios build --ci --debug --no-sign --target aarch64-sim \
  --config "$PWD/phone/src-tauri/tauri.ios.dev.conf.json"

app="$apple/build/arm64-sim/Chord.app"
bundle=com.elvalabs.chord.dev
test "$(plutil -extract CFBundleIdentifier raw "$app/Info.plist")" = "$bundle"
for key in CFBundleShortVersionString CFBundleVersion; do
  expected=$(plutil -extract "$key" raw "$apple/chord-phone_iOS/Info.plist")
  test "$(plutil -extract "$key" raw "$app/Info.plist")" = "$expected"
done

# The runner's available runtimes can differ from its installed SDKs, and some
# support a single other model.
model=com.apple.CoreSimulator.SimDeviceType.iPhone-17
runtime=$(xcrun simctl list runtimes -j | jq -er --arg model "$model" '
  [.runtimes[] | select(.isAvailable and (.identifier | contains(".iOS-27-"))
    and any(.supportedDeviceTypes[]; .identifier == $model))]
  | max_by(.version | split(".") | map(tonumber)) | .identifier')
screen=
device=$(xcrun simctl create "Chord $$" "$model" "$runtime")
cleanup() {
  xcrun simctl shutdown "$device" || true
  xcrun simctl delete "$device"
  if [ -n "${screen:-}" ]; then
    rm -f "$screen/page.png"
    rmdir "$screen"
  fi
}
trap cleanup EXIT
xcrun simctl bootstatus "$device" -b
xcrun simctl install "$device" "$app"
launch=$(xcrun simctl launch "$device" "$bundle")
echo "$launch"

screen=$(mktemp -d)
page="Chord cannot open secure storage"
check_screen() {
  xcrun swift scripts/iphone-screen.swift "$device" "$screen/page.png" "$1"
}

check_screen "$page"
xcrun simctl launch "$device" com.apple.Preferences
check_screen Settings
# A different PID means the app restarted instead of returning.
test "$(xcrun simctl launch "$device" "$bundle")" = "$launch"
check_screen "$page"
if [ -n "${1:-}" ]; then
  cp "$screen/page.png" "$1"
fi
