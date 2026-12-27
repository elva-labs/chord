// Puts the name Chord wherever the app's name is shown to people or to the
// agents, and says what still names the app the old way, and why.
//
//   node scripts/chord-words.mjs          rewrite every tracked text file
//   node scripts/chord-words.mjs --check  change nothing; list what is left
//
// The rewrite is safe to run again, after other branches merge: it only
// replaces the shown name, and a line that says what the app was called
// before ("formerly Agent Workbench") is left as it is. The identifiers
// that carried the old name are Chord's too, and only what an install or
// the release still needs names the old one: the bundle identifier it had,
// the browser's data store, the migration that moves an install over, the
// old casks, formulas and Linux package the new ones replace. The check
// lists each line that still holds one, under the reason it stays, and
// exits with an error if a line holds an old name for no reason it knows.
//
// The check also reads what people and agents are shown: the strings and
// markup in src/ and src-tauri, and all of docs/ and the README. It fails on
// "the workbench" and on the label Workbench there. Lines that read the old
// wording of a message an earlier version wrote, and never write it, are
// excepted by their exact text in LEGACY_WORDING.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import * as ts from "typescript/ast";
import { parseTypeScript } from "./parse-typescript.mjs";

const root = join(fileURLToPath(import.meta.url), "..", "..");

/** The shown name, the release assets named after it, and the
    repository's address, in order.
    @type {Array<[RegExp, string]>} */
const WORDS = [
  [/Agent\.Workbench_/g, "Chord_"],
  [/Agent Workbench/g, "Chord"],
  [/elva-labs\/agent-workbench(?!-plugins)/g, "elva-labs/chord"],
];

/** A line that says what the app was called before keeps the old name. */
const HISTORY = /formerly|was called|earlier name|earlier address/i;

/** The repository's address before it moved to elva-labs/chord. GitHub
    redirects it, but nothing in the tree should lean on that: a line
    naming it fails the check whatever else it names, unless it says what
    the address was. The plugins repository keeps its own name. */
const OLD_REPOSITORY = /elva-labs\/agent-workbench(?!-plugins)/i;

/** The migration and its tests, which name the old app on purpose: the
    check lists them, and the rewrite leaves them as they are. */
const MIGRATION = /(^|\/)migrate(_tests)?\.rs$|(^|\/)migrate\/window_data\.rs$|^src-tauri\/src\/earlier\.rs$|(^|\/)migrate(\.test)?\.ts$|tests\/upgrade\.rs$|fixtures\/migrate\//;

/** Files that name the old app on purpose throughout. */
const SKIP = new Set(["scripts/chord-words.mjs", "src-tauri/windows/hooks.nsh"]);

/** The earlier name in any form an identifier took: the name, the
    environment variables, the window's storage keys, the custom scheme
    and the core crate. */
const OLD_NAME = /agent[ ._-]?workbench/i;
const OLD_IDENTIFIER = /\bWORKBENCH_[A-Z]|["'`]workbench\.[a-z]|awb-page|\bawb\b|workbench[-_]core/;
const OLD = { test: (/** @type {string} */ line) => OLD_NAME.test(line) || OLD_IDENTIFIER.test(line) };

/** What still names the app the old way, and why it stays: the first rule
    whose pattern matches a line, in a file its path picks when it names
    one.
    @type {Array<[RegExp | { test: (line: string) => boolean }, string, RegExp?]>} */
const KEPT = [
  [/com\.elva-labs\.agent-workbench/, "the earlier bundle identifier, whose window storage the migration brings over and the uninstallers delete", /(^|\/)migrate\/window_data\.rs$|^scripts\/cask\.sh$|^docs\/(reference\/settings|release)\.md$/],
  [/former = \[.*agent-workbench-plugins|`elva-labs\/agent-workbench-plugins`/, "the plugins repository's former address, which installs that stored it are moved off", /known-plugins\.toml$|release\.md$/],
  [/agent-workbench1/, "the embedded browser's data store, which holds its sign-ins"],
  [OLD, "the migration from the earlier names, the one place that knows them, and its tests", MIGRATION],
  [/mcp__agent-workbench__wait|\.agent-workbench\/"|"workbench\.open"/, "the migration's tests", /thread\.test\.ts$|orchestrator\.spec\.ts$/],
  [/"\.agent-workbench"|\/\.agent-workbench\/chats\//, "the folder an older computer keeps its chats in, which the phone tells them by", /(^|\/)sessions\/recovery\.rs$/],
  [/agent-workbench-remote serve/, "a key line written for the daemon under its earlier name, which the clean-up removes", /ssh_leftovers\.rs$/],
  [/agent-workbench@beta|cask: \[?"agent-workbench|Casks\/agent-workbench|--cask agent-workbench|cask "agent-workbench|cask is still `agent-workbench`|"agent-workbench": "chord"|`chord` and `agent-workbench`|chord@beta\s*$|^# names agent-workbench\.|token="agent-workbench"|conflicts='.*agent-workbench/, "the old casks, which the new ones conflict with or replace"],
  [/agent-workbench-remote/, "the old formulas and daemon, which the tap renames and the migration replaces", /release\.md$/],
  [/"(conflicts|replaces|provides|obsoletes)": \["agent-workbench"\]|where it was `agent-workbench`|provides `agent-workbench`/, "the Linux package the app had under its earlier name, which Chord's replaces"],
  [/target: "awb"|helper="awb"/, "the helper's earlier name, which the casks link beside chord and the earlier cask's bundle still holds", /cask\.sh$/],
  [HISTORY, "says what the app was called before"],
];


/** The text a reader is shown, with comments blanked and strings kept whole.
    @param {string} file
    @param {string} source */
export function readerText(file, source) {
  if (/^(docs\/|README(?:\.|$))/.test(file)) return source;
  if (file.endsWith(".ts")) {
    const parsed = parseTypeScript(file, source);
    /** @type {Map<number, number>} */
    const comments = new Map();
    const visit = (/** @type {ts.Node} */ node) => {
      for (const range of [
        ...(ts.getLeadingCommentRanges(source, node.pos) ?? []),
        ...(ts.getTrailingCommentRanges(source, node.end) ?? []),
      ]) comments.set(range.pos, range.end);
      node.forEachChild(visit);
    };
    visit(parsed);
    let visible = source;
    for (const [start, end] of [...comments].sort(([a], [b]) => b - a)) {
      visible = visible.slice(0, start) + visible.slice(start, end).replace(/[^\n]/g, " ") + visible.slice(end);
    }
    return visible;
  }
  return source.replace(
    /r(#+|)"[\s\S]*?"\1|"(?:\\[\s\S]|[^"\\])*"|'(?:\\.|[^'\\\n])*'|`(?:\\[\s\S]|[^`\\])*`|<!--[^]*?-->|\/\*[^]*?\*\/|\/\/[^\n]*/g,
    (token) => /^(<!--|\/\*|\/\/)/.test(token) ? token.replace(/[^\n]/g, " ") : token,
  );
}

/** Exact source lines that read the old wording, never write it. A new
    sentence on the same line cannot inherit their exception. */
const LEGACY_WORDING = new Map([
  ["src-tauri/crates/core/src/going_on_tests.rs", new Set([
    'for head in [HEAD.to_string(), HEAD.replacen("Chord", "the workbench", 1)] {',
    'for end in [END.to_string(), END.replacen("Chord", "the workbench", 1)] {',
    'UNANSWERED_HEAD.replacen("Chord", "the workbench", 1),',
  ])],
  ["src-tauri/crates/core/src/claude_history_tests.rs", new Set([
    'for name in ["Chord", "the workbench"] {',
  ])],
  ["src/lib/instructions.ts", new Set([
    'const legacyMarker = (marker: string) => marker.replace("Chord", "the workbench");',
    '". Answer the user as your turn\'s final message and end the turn there; the workbench writes to you when one of them stops or asks.",',
    'const AGENT_HEAD = /^From (?:Chord|the workbench), not the user: from this message on, work as the agent "(.*)", as described below\\.$/;',
  ])],
  ["src-tauri/crates/core/src/going_on.rs", new Set([
    'line == marker || line == marker.replacen("Chord", "the workbench", 1)',
  ])],
  ["docs/reference/sessions.md", new Set([
    'A line of Chord\'s own that says "the workbench" where it now says Chord, as one written by an earlier version does, is read and folded the same way.',
  ])],
  ["src-tauri/crates/core/src/claude_stream.rs", new Set([
    'line == STOPPED_TO_DELIVER || line == STOPPED_TO_DELIVER.replacen("Chord", "the workbench", 1)',
  ])],
]);

/** "the workbench" in any case, or the capitalised label Workbench that is
    not the end of "Agent Workbench" and not followed by an uppercase
    letter, which keeps identifiers such as WorkbenchNoticeDelegate out. */
const BARE_OLD_WORD = /\b[Tt][Hh][Ee]\s+[Ww][Oo][Rr][Kk][Bb][Ee][Nn][Cc][Hh]\b|(?<!Agent\s)\bWorkbench\b(?![A-Z])/g;

/** Old wording in runtime text or docs, with the line it begins on.
    @param {string} file
    @param {string} source */
export function oldWording(file, source) {
  if (!/^(src\/|src-tauri\/.*\.(?:rs|json|toml)$|docs\/.*\.md$|README(?:\.|$))/.test(file)) return [];
  const visible = readerText(file, source);
  const found = [];
  for (const match of visible.matchAll(BARE_OLD_WORD)) {
    const line = source.slice(0, match.index).split("\n").length;
    const text = source.split("\n")[line - 1].trim();
    if (LEGACY_WORDING.get(file)?.has(text)) continue;
    found.push({ line, text });
  }
  return found;
}

function main() {
  const files = execFileSync("git", ["ls-files", "-z"], { cwd: root, encoding: "utf8" })
    .split("\0")
    .filter((file) => file !== "" && !SKIP.has(file));

  /** The file as text, or null for one that is not.
      @param {string} file */
  function text(file) {
    const bytes = readFileSync(join(root, file));
    return bytes.includes(0) ? null : bytes.toString("utf8");
  }

  const check = process.argv.includes("--check");
  let changed = 0;
  const kept = new Map();
  const unexplained = [];

  for (const file of files) {
    const before = text(file);
    if (before === null) continue;
    for (const { line, text } of oldWording(file, before)) {
      unexplained.push(`${file}:${line}: ${text} (reader-facing text says Chord)`);
    }
    const lines = before.split("\n");
    const after = lines.map((line) =>
      HISTORY.test(line) || MIGRATION.test(file) ? line : WORDS.reduce((done, [from, to]) => done.replace(from, to), line),
    );
    if (!check && after.join("\n") !== before) {
      writeFileSync(join(root, file), after.join("\n"));
      changed += 1;
    }
    (check ? lines : after).forEach((line, index) => {
      if (!OLD.test(line)) return;
      const where = `${file}:${index + 1}`;
      if (OLD_REPOSITORY.test(line) && !HISTORY.test(line)) {
        unexplained.push(`${where}: ${line.trim()} (the repository is elva-labs/chord)`);
        return;
      }
      const reason = KEPT.find(([pattern, , path]) => pattern.test(line) && (path === undefined || path.test(file)))?.[1];
      if (reason === undefined) unexplained.push(`${where}: ${line.trim()}`);
      else kept.set(reason, [...(kept.get(reason) ?? []), where]);
    });
  }

  if (!check) console.log(`rewrote ${changed} files`);
  for (const [reason, places] of kept) {
    const byFile = new Map();
    for (const place of places) {
      const file = place.slice(0, place.lastIndexOf(":"));
      byFile.set(file, (byFile.get(file) ?? 0) + 1);
    }
    console.log(`\n${places.length} kept: ${reason}`);
    for (const [file, count] of byFile) console.log(`  ${file} (${count})`);
  }
  if (unexplained.length > 0) {
    console.log(`\n${unexplained.length} name the old app for no known reason:`);
    for (const line of unexplained) console.log(`  ${line}`);
    process.exitCode = 1;
  }

}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
