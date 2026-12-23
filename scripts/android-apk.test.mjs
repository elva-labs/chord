import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { androidVersion } from "./android-version.mjs";

const { version } = JSON.parse(readFileSync(new URL("../phone/src-tauri/tauri.conf.json", import.meta.url), "utf8"));
const badging = `package: name='com.elvalabs.chord' versionCode='${androidVersion(version)}' versionName='${version}'
minSdkVersion:'30'
application-label:'Chord'
native-code: 'arm64-v8a'
uses-permission: name='android.permission.CAMERA'
uses-permission: name='android.permission.VIBRATE'
feature-group: label=''
  uses-feature-not-required: name='android.hardware.camera.any'
`;
const manifest = `A: android:allowBackup(0x01010280)=false
A: android:usesCleartextTraffic(0x010104ec)=false
`;

function withCheck(run) {
  const folder = mkdtempSync(join(tmpdir(), "chord-apk-check-"));
  try {
    run((extra, xml = "", fcm = false, library = "chord-phone: ") => {
      writeFileSync(join(folder, "aapt2"), `#!/usr/bin/env node\nprocess.stdout.write(process.argv.includes("badging") ? ${JSON.stringify(badging)} + ${JSON.stringify(extra)} : ${JSON.stringify(manifest + xml)});\n`, { mode: 0o700 });
      writeFileSync(join(folder, "unzip"), `#!/usr/bin/env node\nprocess.stdout.write(process.argv.at(-1) === "lib/arm64-v8a/libchord_phone_lib.so" ? ${JSON.stringify(library)} : "");\n`, { mode: 0o700 });
      return spawnSync(process.execPath, ["scripts/check-android-apk.mjs", "test.apk"], {
        env: { ...process.env, PATH: `${folder}:${process.env.PATH}`, ANDROID_BUILD_TOOLS: folder, EXPECT_FCM: String(fcm) }, encoding: "utf8",
      });
    });
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

test("APK verification rejects a permission-implied required camera", () => {
  withCheck((check) => {
    assert.equal(check("").status, 0);
    assert.notEqual(check("  uses-feature: name='android.hardware.camera'\n  uses-implied-feature: name='android.hardware.camera' reason='requested android.permission.CAMERA permission'\n").status, 0);
    assert.notEqual(check("uses-permission: name='android.permission.RECORD_AUDIO'\n").status, 0);
  });
});

test("APK verification allows notifications and their scheduling, and names every unexpected permission", () => {
  withCheck((check) => {
    const scheduling = ["POST_NOTIFICATIONS", "WAKE_LOCK", "RECEIVE_BOOT_COMPLETED", "FOREGROUND_SERVICE"];
    assert.equal(check(scheduling.map((p) => `uses-permission: name='android.permission.${p}'\n`).join("")).status, 0);
    const result = check("uses-permission: name='android.permission.RECORD_AUDIO'\nuses-permission: name='android.permission.READ_CONTACTS'\n");
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Unexpected permissions: android\.permission\.RECORD_AUDIO, android\.permission\.READ_CONTACTS/);
  });
});

test("APK verification rejects the probe of a debug build and a library it cannot read", () => {
  withCheck((check) => {
    const probed = check("", "", false, "\0CHORD_PROBE_CODE\0");
    assert.notEqual(probed.status, 0);
    assert.match(probed.stderr, /holds a debug build's probe/);
    assert.notEqual(check("", "", false, "").status, 0);
  });
});

const receive = "uses-permission: name='com.google.android.c2dm.permission.RECEIVE'\n";
const provider = `E: provider
  A: android:name="com.google.firebase.provider.FirebaseInitProvider"
  A: android:exported=false
`;
const firebase = `E: service
  A: android:name="com.elvalabs.chord.ChordMessagingService"
  A: android:exported=false
E: service
  A: android:name="com.google.firebase.messaging.FirebaseMessagingService"
  A: android:exported=false
E: service
  A: android:name="com.google.firebase.components.ComponentDiscoveryService"
  A: android:exported=false
E: receiver
  A: android:name="com.google.firebase.iid.FirebaseInstanceIdReceiver"
  A: android:permission="com.google.android.c2dm.permission.SEND"
E: meta-data
  A: android:name="firebase_messaging_auto_init_enabled"
  A: android:value=false
E: meta-data
  A: android:name="firebase_analytics_collection_enabled"
  A: android:value=false
${provider}`;

test("APK verification enforces the requested messaging mode", () => {
  withCheck((check) => {
    assert.notEqual(check(receive).status, 0);
    assert.notEqual(check("", provider).status, 0);
    assert.notEqual(check("", firebase).status, 0);
    assert.notEqual(check("", "", true).status, 0);
    assert.equal(check(receive, firebase, true).status, 0);
    for (const xml of [
      firebase.replace("value=false", "value=true"),
      firebase.replace("permission.SEND", "permission.OTHER"),
      firebase.replace(provider, ""),
      firebase + "  A: android:enabled=false\n",
      firebase.replace("exported=false", "exported=true"),
      firebase.replace(provider, provider.replace("exported=false", "exported=true")),
      firebase.replace("ChordMessagingService", "Unknown"),
      firebase + provider,
      firebase + 'E: receiver\n  A: android:name="Unexpected"',
    ]) {
      assert.notEqual(check(receive, xml, true).status, 0);
    }
  });
});
