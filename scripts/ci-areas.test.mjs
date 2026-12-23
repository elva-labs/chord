import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";

test("either side of iPhone storage selects the merge queue simulator", () => {
  for (const path of [
    "phone/src-tauri/src/ios_storage.rs",
    "src-tauri/crates/link/src/account_store/keychain.rs",
  ]) {
    const flags = execFileSync("scripts/ci-areas.sh", {
      input: path + "\n",
      encoding: "utf8",
    });
    assert.match(flags, /^simulator=true$/m, path);
  }
});
