import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, existsSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";

test("Android builds scope the Firebase file to npm, even on failure", () => {
  const cwd = mkdtempSync(join(tmpdir(), "chord-android-"));
  const app = "phone/src-tauri/gen/android/app";
  try {
    mkdirSync(join(cwd, app), { recursive: true });
    writeFileSync(join(cwd, "npm"), `#!/bin/bash
set -eu
file=${app}/google-services.json
if [[ $ORG_GRADLE_PROJECT_chordFcm == true ]]; then
  [[ -z \${GOOGLE_SERVICES_JSON:-} && $(cat "$file") == 'test config' ]]
  exit 42
fi
[[ ! -e "$file" ]]
`, { mode: 0o700 });
    for (const config of ["", "test config"]) {
      const result = spawnSync("bash", [resolve("scripts/build-android.sh")], {
        cwd, env: { ...process.env, PATH: cwd + ":" + process.env.PATH, GOOGLE_SERVICES_JSON: config },
      });
      assert.equal(result.status, config ? 42 : 0);
      assert.ok(!existsSync(join(cwd, app, "google-services.json")));
    }
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});
