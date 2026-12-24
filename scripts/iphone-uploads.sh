#!/usr/bin/env bash
# Build the phone's debug app for a stand-in account service on this Mac, and
# check on a fresh iPhone that iOS sends a sealed message while the app is
# ended.
set -euo pipefail

cd "$(dirname "$0")/.."
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
# Tauri passes PATH to xcodebuild but drops DEVELOPER_DIR.
export PATH="$DEVELOPER_DIR/usr/bin:$PATH"
export CHORD_ACCOUNT_ISSUER=http://127.0.0.1:47321
apple=phone/src-tauri/gen/apple
(
  cd "$apple"
  mkdir -p Externals assets
  xcodegen generate
)
npm run phone:tauri -- ios build --ci --debug --target aarch64-sim \
  --config "$PWD/phone/src-tauri/tauri.ios.dev.conf.json"

scratch=$(mktemp -d)
device=
cleanup() {
  if [ -n "$device" ]; then
    xcrun simctl shutdown "$device" || true
    xcrun simctl delete "$device"
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT

# iOS makes no upload to a plain http address unless the app says it may, which
# only this copy does.
app="$scratch/Chord.app"
cp -R "$apple/build/arm64-sim/Chord.app" "$app"
plutil -insert NSAppTransportSecurity -json '{"NSAllowsLocalNetworking":true}' "$app/Info.plist"
codesign --force --sign - --preserve-metadata=entitlements,identifier "$app"

model=com.apple.CoreSimulator.SimDeviceType.iPhone-17
runtime=$(xcrun simctl list runtimes -j | jq -er --arg model "$model" '
  [.runtimes[] | select(.isAvailable and (.identifier | contains(".iOS-27-"))
    and any(.supportedDeviceTypes[]; .identifier == $model))]
  | max_by(.version | split(".") | map(tonumber)) | .identifier')
device=$(xcrun simctl create "Chord uploads $$" "$model" "$runtime")
xcrun simctl bootstatus "$device" -b
node scripts/iphone-uploads.mjs "$device" "$app"
