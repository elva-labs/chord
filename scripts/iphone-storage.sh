#!/usr/bin/env bash
# Run Rust storage tests as apps so Security sees a simulator app container.
set -euo pipefail

cd "$(dirname "$0")/../src-tauri"
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
export PATH="$DEVELOPER_DIR/usr/bin:$PATH"
export IPHONEOS_DEPLOYMENT_TARGET=18.0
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

for crate in link phone; do
  app="$scratch/$crate.app"
  bundle="com.elvalabs.chord.storage.$crate"
  # The simulator reads the app identifier from the executable's entitlement
  # sections. This gives each test app its own default keychain group.
  cat > "$scratch/$crate.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>application-identifier</key><string>CHORDTESTS.$bundle</string>
</dict></plist>
PLIST
  # The DER entitlement dictionary contains the same single string as the plist.
  openssl asn1parse -genconf /dev/stdin -noout -out "$scratch/$crate.der" <<ASN1
asn1=IMPLICIT:16A,SEQUENCE:entitlements
[entitlements]
version=INTEGER:1
dictionary=IMPLICIT:16,SEQUENCE:items
[items]
identifier=SEQUENCE:entry
[entry]
key=UTF8:application-identifier
value=UTF8:CHORDTESTS.$bundle
ASN1
  binary=$(cargo rustc --locked --target aarch64-apple-ios-sim -p "chord-$crate" \
    --lib --profile test --message-format=json-render-diagnostics -- \
    -C "link-arg=-Wl,-sectcreate,__TEXT,__entitlements,$scratch/$crate.plist" \
    -C "link-arg=-Wl,-sectcreate,__TEXT,__ents_der,$scratch/$crate.der" |
    jq -r 'select(.reason == "compiler-artifact" and .profile.test and .executable) | .executable')
  mkdir "$app"
  cp "$binary" "$app/Tests"
  cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>Tests</string>
  <key>CFBundleIdentifier</key><string>$bundle</string>
  <key>CFBundleName</key><string>$crate</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>MinimumOSVersion</key><string>18.0</string>
  <key>UIDeviceFamily</key><array><integer>1</integer></array>
</dict></plist>
PLIST
done

model=com.apple.CoreSimulator.SimDeviceType.iPhone-17
runtime=$(xcrun simctl list runtimes -j | jq -er --arg model "$model" '
  [.runtimes[] | select(.isAvailable and (.identifier | contains(".iOS-27-"))
    and any(.supportedDeviceTypes[]; .identifier == $model))]
  | max_by(.version | split(".") | map(tonumber)) | .identifier')
device=$(xcrun simctl create "Chord storage $$" "$model" "$runtime")
xcrun simctl bootstatus "$device" -b
# The tests keep the app from finishing its launch, which iOS ends after a
# time a slow virtual Mac can reach.
xcrun simctl spawn "$device" defaults write com.apple.springboard FBLaunchWatchdogScale 10
for crate in link phone; do
  bundle="com.elvalabs.chord.storage.$crate"
  xcrun simctl install "$device" "$scratch/$crate.app"
  # What the app prints just before it exits can be lost on the way through
  # simctl's console. A file has to lie inside the simulator.
  output="$(xcrun simctl get_app_container "$device" "$bundle" data)/tmp/output"
  touch "$output"
  xcrun simctl launch --stdout="$output" --stderr="$output" "$device" "$bundle" ios_storage
  for _ in $(seq 480); do
    if grep -q 'test result: ' "$output"; then break; fi
    sleep 1
  done
  cat "$output"
  if ! grep -Eq 'test result: ok\. [1-9][0-9]* passed' "$output"; then
    xcrun simctl spawn "$device" log show --last 10m --style compact \
      --predicate "process IN {'SpringBoard', 'runningboardd'} AND eventMessage CONTAINS '$bundle'" | tail -40
    exit 1
  fi
done
