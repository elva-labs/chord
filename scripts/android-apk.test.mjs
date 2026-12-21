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
    run((extra) => {
      writeFileSync(join(folder, "aapt2"), `#!/usr/bin/env node\nprocess.stdout.write(process.argv.includes("badging") ? ${JSON.stringify(badging)} + ${JSON.stringify(extra)} : ${JSON.stringify(manifest)});\n`, { mode: 0o700 });
      return spawnSync(process.execPath, ["scripts/check-android-apk.mjs", "test.apk"], {
        env: { ...process.env, ANDROID_BUILD_TOOLS: folder }, encoding: "utf8",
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
