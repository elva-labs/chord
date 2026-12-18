import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";

test("signing fails before touching a key when any signing secret is missing", () => {
  const names = ["ANDROID_KEYSTORE", "ANDROID_KEYSTORE_PASSWORD", "ANDROID_KEY_ALIAS"];
  for (const missing of names) {
    const env = { ...process.env, ...Object.fromEntries(names.map((name) => [name, "test-only"])) };
    delete env[missing];
    const result = spawnSync("bash", ["scripts/sign-android.sh", "absent.apk", "signed.apk"], { env, encoding: "utf8" });
    assert.notEqual(result.status, 0);
    assert.ok(result.stderr.includes(`${missing} is required`));
    assert.ok(!result.stderr.includes("test-only"));
  }
});
