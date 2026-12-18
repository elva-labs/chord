import { test } from "node:test";
import assert from "node:assert/strict";
import { androidVersion } from "./android-version.mjs";

test("betas, stable releases and later versions have increasing codes", () => {
  const versions = ["0.99.99", "1.0.0-beta.1", "1.0.0-beta.27", "1.0.0-beta.998", "1.0.0", "1.0.1-beta.1", "1.0.1", "1.1.0-beta.1", "2.0.0-beta.1", "209.99.99"];
  const codes = versions.map(androidVersion);
  for (let i = 1; i < codes.length; i++) assert.ok(codes[i] > codes[i - 1]);
  assert.ok(codes.at(-1) < 2_100_000_000);
});
test("rebuilding a tag is deterministic and ignores the tag prefix", () => {
  assert.equal(androidVersion("v1.0.0-beta.27"), 10_000_027);
  assert.equal(androidVersion("1.0.0-beta.27"), androidVersion("v1.0.0-beta.27"));
});
test("rejects versions that cannot be represented without collisions", () => {
  for (const version of ["", "main", "1.0", "01.0.0", "1.0.0-beta.0", "1.0.0-beta.01", "1.0.0-beta.999", "1.0.0-rc.1", "1.0.0+build", "210.0.0", "1.100.0", "1.0.100"]) {
    assert.throws(() => androidVersion(version), undefined, version);
  }
});

test("the release version includes both phone manifests", async () => {
  const { readFile } = await import("node:fs/promises");
  const root = new URL("../", import.meta.url);
  const json = async (file) => JSON.parse(await readFile(new URL(file, root), "utf8"));
  const version = (await json("package.json")).version;
  assert.equal((await json("phone/src-tauri/tauri.conf.json")).version, version);
  const cargo = await readFile(new URL("phone/src-tauri/Cargo.toml", root), "utf8");
  assert.equal(/^version = "([^"]+)"/m.exec(cargo)[1], version);
  androidVersion(version);
});
