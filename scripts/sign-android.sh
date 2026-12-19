#!/usr/bin/env bash
# The signing key exists only in a private temporary directory for this step.
set -euo pipefail
: "${ANDROID_KEYSTORE:?ANDROID_KEYSTORE is required}"
: "${ANDROID_KEYSTORE_PASSWORD:?ANDROID_KEYSTORE_PASSWORD is required}"
: "${ANDROID_KEY_ALIAS:?ANDROID_KEY_ALIAS is required}"
: "${RUNNER_TEMP:?RUNNER_TEMP is required}"
: "${ANDROID_BUILD_TOOLS:?ANDROID_BUILD_TOOLS is required}"
input=${1:?unsigned APK required}
output=${2:?signed APK required}
keydir=$(mktemp -d "$RUNNER_TEMP/android-sign.XXXXXX")
trap 'rm -rf "$keydir"' EXIT
umask 077
printf '%s' "$ANDROID_KEYSTORE" | base64 --decode > "$keydir/release.p12"
unset ANDROID_KEYSTORE
keytool -exportcert -storetype PKCS12 -keystore "$keydir/release.p12" \
  -storepass:env ANDROID_KEYSTORE_PASSWORD -alias "$ANDROID_KEY_ALIAS" \
  -file "$keydir/certificate.der" >/dev/null 2>&1
expected=$(openssl dgst -sha256 "$keydir/certificate.der" | awk '{print $NF}')
"$ANDROID_BUILD_TOOLS/zipalign" -f -p 4 "$input" "$keydir/aligned.apk"
"$ANDROID_BUILD_TOOLS/apksigner" sign --v4-signing-enabled false --ks "$keydir/release.p12" \
  --ks-type PKCS12 --ks-key-alias "$ANDROID_KEY_ALIAS" \
  --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEYSTORE_PASSWORD \
  --out "$output" "$keydir/aligned.apk"
"$ANDROID_BUILD_TOOLS/apksigner" verify --verbose --print-certs "$output" > "$keydir/verified"
actual=$(sed -n 's/^.* certificate SHA-256 digest: //p' "$keydir/verified")
[[ "$actual" == "$expected" ]] || { echo 'APK signing certificate mismatch' >&2; exit 1; }
grep -qx 'Number of signers: 1' "$keydir/verified"
node scripts/check-android-apk.mjs "$output"
node scripts/check-android-registrars.mjs "$output"
