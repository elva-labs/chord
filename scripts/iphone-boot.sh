# shellcheck shell=bash
# Sourced by the iPhone checks: a simulator that has started, within limits.

# simctl can hang with a simulator that does not answer.
simctl() {
  local seconds=$1
  shift
  perl -e 'alarm shift; exec @ARGV' "$seconds" xcrun simctl "$@"
}

device=

# By name, since a device may be there whose making was cut off.
remove_iphone() {
  simctl 60 shutdown "$1" 2> /dev/null || true
  simctl 60 delete "$1" || true
}

install_apps() {
  local app
  for app in "$@"; do
    simctl 180 install "$device" "$app" || return 1
  done
}

# A virtual Mac can lose a simulator that had started. Only a list that was
# read and does not have the device says so.
iphone_gone() {
  local devices
  devices=$(simctl 60 list devices -j) || return 1
  jq -e --arg device "$device" \
    '[.devices[][] | select(.udid == $device)] | length == 0' > /dev/null <<< "$devices"
}

# Sets device to a fresh iPhone of this name with the given apps on it. A first
# start, or the first install after it, can hang for good on a virtual Mac, so
# one that takes too long gives way to another.
start_iphone() {
  local name=$1 model=com.apple.CoreSimulator.SimDeviceType.iPhone-17 runtime attempt
  shift
  # The runner's available runtimes can differ from its installed SDKs, and
  # some support a single other model.
  runtime=$(simctl 60 list runtimes -j | jq -er --arg model "$model" '
    [.runtimes[] | select(.isAvailable and (.identifier | contains(".iOS-27-"))
      and any(.supportedDeviceTypes[]; .identifier == $model))]
    | max_by(.version | split(".") | map(tonumber)) | .identifier') || return 1
  for attempt in 1 2 3; do
    if device=$(simctl 60 create "$name" "$model" "$runtime") &&
      simctl "${CHORD_BOOT_SECONDS:-300}" bootstatus "$device" -b &&
      install_apps "$@"; then
      return 0
    fi
    echo "The simulator did not start or take the app (attempt $attempt of 3)" >&2
    remove_iphone "$name"
  done
  return 1
}
