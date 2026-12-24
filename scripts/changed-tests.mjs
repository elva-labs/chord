// Says which tests a change adds or alters, for the stress job to run many
// times over under load.
//
//   node scripts/changed-tests.mjs [base] [head]
//
// Compares two commits, by default the merge commit a pull request's CI
// checks out against its first parent, and prints key=value lines for the
// gate job's output:
//
//   rust_filter  a nextest filter expression naming the Rust tests, or empty
//   rust_count   how many Rust tests it names
//   rust_tests   their names, space separated
//   unit_files   the Vitest files added or changed, space separated, or empty
//   phone_unit_files  the phone app's Vitest files added or changed, relative
//                to the phone app's folder, space separated, or empty
//
// A Rust test counts as changed when a line inside it, its attributes or its
// doc comment changed. A function in test code that is not a test, a helper
// such as a wait or a fixture, brings in every test in its file that calls
// it. Tests are matched by name within their crate, so a test of the same
// name in another module of that crate runs too. The code is read as
// rustfmt leaves it: a function ends at the first closing brace at its own
// indentation.

import { execFileSync } from "node:child_process";

const base = process.argv[2] ?? "HEAD^1";
const head = process.argv[3] ?? "HEAD";

/** The crates whose changed tests CI runs under load, by where their sources
    live. The account contract is a workspace of its own, which CI tests once
    in its own job. */
const CRATES = [
  ["src-tauri/crates/core/", "chord-core"],
  ["src-tauri/crates/link/", "chord-link"],
  ["src-tauri/src/", "chord"],
  ["src-tauri/tests/", "chord"],
  ["phone/src-tauri/src/", "chord-phone"],
  ["phone/src-tauri/tests/", "chord-phone"],
];

function git(...args) {
  return execFileSync("git", args, { encoding: "utf8", maxBuffer: 256 << 20 });
}

/** The files present after the change that it added, changed or renamed,
    each with the path it had before. */
function changedFiles() {
  const out = git("diff", "--name-status", "-M", "-z", base, head).split("\0");
  const files = [];
  for (let i = 0; i < out.length - 1; ) {
    const status = out[i++];
    if (status.startsWith("R")) {
      const before = out[i++];
      files.push({ path: out[i++], before });
    } else if (status === "D") {
      i++;
    } else {
      const path = out[i++];
      files.push({ path, before: path });
    }
  }
  return files;
}

/** The line numbers, counted from 1 in the new file, the change touched.
    A deletion marks the lines either side of where it was. A file moved is
    compared with the one it came from, so only its edits count. */
function touchedLines({ path, before }) {
  const diff = git("diff", "-U0", "-M", base, head, "--", before, path);
  const lines = new Set();
  for (const match of diff.matchAll(/^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@/gm)) {
    const start = Number(match[1]);
    const count = match[2] === undefined ? 1 : Number(match[2]);
    if (count === 0) {
      lines.add(start);
      lines.add(start + 1);
    }
    for (let n = start; n < start + count; n++) lines.add(n);
  }
  return lines;
}

const TEST_ATTRIBUTE = /^#\[(?:[\w:]+::)?test\b/;
const FN = /^(\s*)(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)/;
const CFG_TEST = /^\s*#\[cfg\(test\)\]/;
const MOD = /^(\s*)(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/;

/** Where the item that opens on line `at` with `indent` closes. */
function closing(lines, at, indent) {
  const opener = lines[at];
  if (/\}\s*$/.test(opener) || /;\s*$/.test(opener)) return at;
  for (let i = at + 1; i < lines.length; i++) {
    if (lines[i] === `${indent}}`) return i;
  }
  return lines.length - 1;
}

/** Every function in a Rust file: its name, its span counted from 1 with
    the attributes and doc comment above it, whether it is a test, and
    whether it sits in test code. */
function functions(path, source) {
  const lines = source.split("\n");
  const testFile =
    /(^|\/)tests?\.rs$|_tests?\.rs$|\/tests\//.test(path) || path.startsWith("src-tauri/tests/");
  const testSpans = [];
  for (let i = 0; i < lines.length; i++) {
    if (!CFG_TEST.test(lines[i])) continue;
    let j = i + 1;
    while (j < lines.length && /^\s*#\[/.test(lines[j])) j++;
    const mod = MOD.exec(lines[j] ?? "");
    if (mod) testSpans.push([i, closing(lines, j, mod[1])]);
  }
  const found = [];
  for (let i = 0; i < lines.length; i++) {
    const fn = FN.exec(lines[i]);
    if (!fn) continue;
    let start = i;
    let test = false;
    while (start > 0 && /^\s*(#\[|#!\[|\/\/\/|\/\/)/.test(lines[start - 1])) {
      start--;
      if (TEST_ATTRIBUTE.test(lines[start].trim())) test = true;
    }
    const end = closing(lines, i, fn[1]);
    const inTests = testFile || testSpans.some(([a, b]) => i >= a && i <= b);
    found.push({ name: fn[2], start: start + 1, end: end + 1, test, inTests, body: lines.slice(i, end + 1).join("\n") });
  }
  return found;
}

function crateOf(path) {
  for (const [prefix, crate] of CRATES) if (path.startsWith(prefix)) return crate;
  return null;
}

const files = changedFiles();
const byCrate = new Map();

for (const file of files) {
  const { path } = file;
  if (!path.endsWith(".rs")) continue;
  const crate = crateOf(path);
  if (!crate) continue;
  const touched = touchedLines(file);
  if (touched.size === 0) continue;
  const fns = functions(path, git("show", `${head}:${path}`));
  const hit = (f) => [...touched].some((n) => n >= f.start && n <= f.end);
  const names = byCrate.get(crate) ?? new Set();
  const helpers = new Set();
  for (const f of fns) {
    if (!hit(f)) continue;
    if (f.test) names.add(f.name);
    else if (f.inTests) helpers.add(f.name);
  }
  if (helpers.size > 0) {
    const calls = new RegExp(`\\b(?:${[...helpers].join("|")})\\s*(?:::<[^>]*>)?\\(`);
    for (const f of fns) if (f.test && calls.test(f.body)) names.add(f.name);
  }
  if (names.size > 0) byCrate.set(crate, names);
}

const parts = [];
const all = [];
for (const [crate, names] of [...byCrate].sort()) {
  const sorted = [...names].sort();
  all.push(...sorted);
  parts.push(`(package(${crate}) & test(/(^|::)(${sorted.join("|")})$/))`);
  console.error(`${crate}: ${sorted.length} test(s)\n  ${sorted.join("\n  ")}`);
}

const paths = files.map((f) => f.path);
const unit = paths.filter((f) => /^tests\/unit\/.+\.test\.ts$/.test(f));
const phoneUnit = paths
  .filter((f) => /^phone\/tests\/unit\/.+\.test\.ts$/.test(f))
  .map((f) => f.slice("phone/".length));
const spaced = [...unit, ...phoneUnit].filter((f) => /\s/.test(f));
if (spaced.length > 0) {
  console.error(`A unit test file's path holds whitespace, which the stress job cannot pass on:\n  ${spaced.join("\n  ")}`);
  process.exit(1);
}
if (unit.length > 0) console.error(`vitest: ${unit.length} file(s)\n  ${unit.join("\n  ")}`);
if (phoneUnit.length > 0)
  console.error(`phone vitest: ${phoneUnit.length} file(s)\n  ${phoneUnit.join("\n  ")}`);

console.log(`rust_filter=${parts.join(" | ")}`);
console.log(`rust_count=${all.length}`);
console.log(`rust_tests=${all.join(" ")}`);
console.log(`unit_files=${unit.join(" ")}`);
console.log(`phone_unit_files=${phoneUnit.join(" ")}`);
