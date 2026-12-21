// Inspect the packaged manifest, including attributes merged from libraries.
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";
import { join } from "node:path";
import { readFileSync } from "node:fs";
import { androidVersion } from "./android-version.mjs";
const apk = process.argv[2];
const aapt = join(process.env.ANDROID_BUILD_TOOLS, "aapt2");
const dump = (...args) => execFileSync(aapt, ["dump", ...args, apk], { encoding: "utf8" });
const badging = dump("badging");
const { version } = JSON.parse(readFileSync(new URL("../phone/src-tauri/tauri.conf.json", import.meta.url), "utf8"));
assert.ok(badging.includes(`versionName='${version}'`));
assert.ok(badging.includes(`versionCode='${androidVersion(version)}'`));
const manifest = dump("xmltree", "--file", "AndroidManifest.xml");
assert.match(badging, /package: name='com\.elvalabs\.chord'/);
assert.match(badging, /application-label:'Chord'/);
assert.match(badging, /(?:minSdkVersion|sdkVersion):'30'/);
assert.match(badging, /^native-code: 'arm64-v8a'$/m);
assert.doesNotMatch(badging, /application-debuggable/);
assert.doesNotMatch(badging, /^\s*uses-feature: name='android\.hardware\.camera[^']*'/m);
assert.match(badging, /uses-feature-not-required: name='android\.hardware\.camera\.any'/);
assert.doesNotMatch(manifest, /android:debuggable[^\n]*=(?:\(type 0x12\))?(?:0xffffffff|true)/);
assert.match(manifest, /android:allowBackup[^\n]*=(?:\(type 0x12\))?(?:0x0|false)/);
assert.match(manifest, /android:usesCleartextTraffic[^\n]*=(?:\(type 0x12\))?(?:0x0|false)/);
const allowed = new Set([
  "android.permission.CAMERA",
  "android.permission.VIBRATE",
  "android.permission.INTERNET",
  "android.permission.ACCESS_NETWORK_STATE",
  "android.permission.POST_NOTIFICATIONS",
  // WorkManager's own manifest asks for these to run and reschedule work.
  "android.permission.WAKE_LOCK",
  "android.permission.RECEIVE_BOOT_COMPLETED",
  "android.permission.FOREGROUND_SERVICE",
  "android.permission.USE_BIOMETRIC",
  "android.permission.USE_FINGERPRINT",
  "com.elvalabs.chord.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION",
]);
const unexpected = [...badging.matchAll(/uses-permission[^:]*: name='([^']+)'/g)]
  .map(([, permission]) => permission)
  .filter((permission) => !allowed.has(permission));
assert.deepEqual(unexpected, [], `Unexpected permissions: ${unexpected.join(", ")}`);
console.log("APK has the production identity, arm64, Android 11 minimum, no debugging, backup or cleartext, and expected permissions.");
