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

. scripts/iphone-boot.sh

scratch=$(mktemp -d)
name="Chord uploads $$"
cleanup() {
  remove_iphone "$name"
  rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# iOS makes no upload to a plain http address unless the app says it may, which
# only this copy does.
app="$scratch/Chord.app"
cp -R "$apple/build/arm64-sim/Chord.app" "$app"
plutil -insert NSAppTransportSecurity -json '{"NSAllowsLocalNetworking":true}' "$app/Info.plist"
codesign --force --sign - --preserve-metadata=entitlements,identifier "$app"

start_iphone "$name"
node scripts/iphone-uploads.mjs "$device" "$app"
