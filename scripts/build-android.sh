#!/usr/bin/env bash
# Build the arm64 preview or a debug-signed development APK.
set -euo pipefail
export ORG_GRADLE_PROJECT_chordFcm=false
if [[ -n ${GOOGLE_SERVICES_JSON:-} ]]; then
  config=phone/src-tauri/gen/android/app/google-services.json
  (umask 077; set -C; printf '%s' "$GOOGLE_SERVICES_JSON" > "$config")
  trap 'rm -f "$config"' EXIT
  unset GOOGLE_SERVICES_JSON
  export ORG_GRADLE_PROJECT_chordFcm=true
fi
npm run phone:tauri -- android build --apk --target aarch64 --ci "$@"
