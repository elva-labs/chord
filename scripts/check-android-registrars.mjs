// The barcode reader makes the registrars the manifest names through their
// constructor without arguments, which shrinking can drop unseen.
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";
import { join } from "node:path";

const apk = process.argv[2];
const tools = process.env.ANDROID_BUILD_TOOLS;
const run = (tool, ...args) =>
  execFileSync(join(tools, tool), [...args, apk], { encoding: "utf8", maxBuffer: 1024 ** 3 });

const manifest = run("aapt2", "dump", "xmltree", "--file", "AndroidManifest.xml");
const registrars = new Set(
  [...manifest.matchAll(/"com\.google\.firebase\.components:([\w.$]+)"/g)].map(([, name]) => name),
);
assert.ok(registrars.size > 0, "The manifest names no registrar, so the barcode reader is not in the APK");

const made = new Set();
for (const part of run("dexdump", "-l", "plain").split(/^Class #/m)) {
  const name = part.match(/Class descriptor\s*: 'L([^;]+);'/)?.[1].replaceAll("/", ".");
  if (registrars.has(name) && /name\s*: '<init>'\s*type\s*: '\(\)V'\s*access\s*: 0x\w+ \(PUBLIC\b/.test(part)) made.add(name);
}
for (const name of registrars) {
  assert.ok(made.has(name), `${name} has no public constructor without arguments, so the barcode reader cannot start`);
}
console.log(`The barcode reader can make its ${registrars.size} registrars.`);
