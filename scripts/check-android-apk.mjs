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
// The probes of a debug build are in one module, which reads this name.
const library = execFileSync("unzip", ["-p", apk, "lib/arm64-v8a/libchord_phone_lib.so"], { maxBuffer: 1 << 30 });
assert.ok(library.length > 0, "The APK's library is empty");
assert.ok(!library.includes("CHORD_PROBE_CODE"), "The APK holds a debug build's probe");
const allowed = new Set([
  "android.permission.CAMERA",
  "android.permission.VIBRATE",
  "android.permission.INTERNET",
  "android.permission.ACCESS_NETWORK_STATE",
  "android.permission.ACCESS_LOCAL_NETWORK",
  "android.permission.POST_NOTIFICATIONS",
  // WorkManager's own manifest asks for these to run and reschedule work.
  "android.permission.WAKE_LOCK",
  "android.permission.RECEIVE_BOOT_COMPLETED",
  "android.permission.FOREGROUND_SERVICE",
  "android.permission.USE_BIOMETRIC",
  "android.permission.USE_FINGERPRINT",
  "com.elvalabs.chord.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION",
]);
const fcm = process.env.EXPECT_FCM === "true";
const receive = "com.google.android.c2dm.permission.RECEIVE";
if (fcm) allowed.add(receive);
const unexpected = [...badging.matchAll(/uses-permission[^:]*: name='([^']+)'/g)]
  .map(([, permission]) => permission)
  .filter((permission) => !allowed.has(permission));
assert.deepEqual(unexpected, [], `Unexpected permissions: ${unexpected.join(", ")}`);
if (fcm) assert.ok(badging.includes(`uses-permission: name='${receive}'`));

const components = {
  service: new Set([
    "androidx.camera.core.impl.MetadataHolderService",
    "androidx.room.MultiInstanceInvalidationService",
    "androidx.work.impl.background.systemjob.SystemJobService",
    "androidx.work.impl.foreground.SystemForegroundService",
    "com.google.android.datatransport.runtime.backends.TransportBackendDiscovery",
    "com.google.android.datatransport.runtime.scheduling.jobscheduling.JobInfoSchedulerService",
    "com.google.mlkit.common.internal.MlKitComponentDiscoveryService",
  ]),
  receiver: new Set([
    "androidx.profileinstaller.ProfileInstallReceiver",
    "androidx.work.impl.background.systemalarm.RescheduleReceiver",
    "androidx.work.impl.diagnostics.DiagnosticsReceiver",
    "androidx.work.impl.utils.ForceStopRunnable$BroadcastReceiver",
    "com.elvalabs.chord.NotificationPermissionReceiver",
    "com.elvalabs.chord.RelayDiagnosticsReceiver",
    "com.google.android.datatransport.runtime.scheduling.jobscheduling.AlarmManagerSchedulerBroadcastReceiver",
  ]),
};
const initProvider = "com.google.firebase.provider.FirebaseInitProvider";
const messaging = new Map([
  [initProvider, "provider"],
  ["com.elvalabs.chord.ChordMessagingService", "service"],
  ["com.google.firebase.messaging.FirebaseMessagingService", "service"],
  ["com.google.firebase.components.ComponentDiscoveryService", "service"],
  ["com.google.firebase.iid.FirebaseInstanceIdReceiver", "receiver"],
]);
const disabled = new Set(["firebase_messaging_auto_init_enabled", "firebase_analytics_collection_enabled"]);

// Each element's attributes end at the next element, including nested intent filters.
for (const element of manifest.split(/^\s*E: /m)) {
  const kind = element.split(/\s/, 1)[0];
  const name = element.match(/android:name(?:\(0x\w+\))?="([^"]+)"/)?.[1];
  if (kind === "meta-data" && disabled.has(name)) {
    assert.match(element, /android:value[^\n]*=false\b/);
    disabled.delete(name);
  }
  if (kind === "service" || kind === "receiver") {
    if (components[kind].has(name)) continue;
  } else if (kind !== "provider" || name !== initProvider) {
    continue;
  }
  assert.ok(fcm && messaging.get(name) === kind, `Unexpected ${kind}: ${name}`);
  if (kind === "provider") {
    assert.doesNotMatch(element, /android:enabled[^\n]*=false\b/);
  }
  if (kind === "service" || kind === "provider") {
    assert.match(element, /android:exported[^\n]*=false\b/);
  } else {
    assert.match(element, /android:permission[^\n]*="com\.google\.android\.c2dm\.permission\.SEND"/);
  }
  messaging.delete(name);
}
if (fcm) {
  assert.deepEqual([...messaging.keys()], [], "Missing Firebase components");
  assert.deepEqual([...disabled], [], "Missing Firebase opt-out metadata");
}
console.log("Production APK identity, platform, permissions and components verified.");
