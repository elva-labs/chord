// Fails when code under src/lib reaches the core by a relative path. The
// shared code imports the core as `$lib/core`, which the desktop resolves to
// its own core and the phone to the phone's, so a relative import would put
// the desktop's core into the phone's page.
//
//   node scripts/core-seam.mjs

import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const lib = join(root, "src", "lib");
const core = join(lib, "core");
const sources = /\.(ts|js|svelte)$/;
const specifiers = /(?:\bfrom\s*|\bimport\s*\(\s*|\bvi\.mock\(\s*|\bimport\s+)["']([^"']+)["']/g;

function* files(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* files(path);
    else if (sources.test(entry.name)) yield path;
  }
}

const found = [];
for (const file of files(lib)) {
  const lines = readFileSync(file, "utf8").split("\n");
  lines.forEach((line, index) => {
    for (const [, specifier] of line.matchAll(specifiers)) {
      if (!specifier.startsWith(".")) continue;
      const target = resolve(dirname(file), specifier).replace(/\.(ts|js)$/, "");
      if (target === core) {
        found.push(`${relative(root, file)}:${index + 1}: ${line.trim()}`);
      }
    }
  });
}

if (found.length > 0) {
  console.error("Import the core as $lib/core, not by a relative path:");
  for (const line of found) console.error(`  ${line}`);
  process.exit(1);
}
console.log("Code under src/lib reaches the core through $lib/core alone.");
