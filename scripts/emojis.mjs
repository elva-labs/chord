// Writes the list of emojis the message box completes by name, from the
// emojibase-data package (MIT):
//
//   node scripts/emojis.mjs          rewrite src/lib/emojis/emojis.json
//   node scripts/emojis.mjs --check  change nothing; fail if the file is not
//                                    what the package gives
//
// Each entry is [emoji, names, keywords], names and keywords each one string
// of words with a space between. The names are GitHub's, the first being the
// one shown, then Slack's where they differ (`thinking`, `thinking_face`).
// An emoji newer than the oldest macOS Chord supports can draw is left out,
// as is one with neither a GitHub nor a Slack name. The package's licence is
// copied beside the list.

import { copyFileSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const pkg = join(root, "node_modules", "emojibase-data");
const out = join(root, "src", "lib", "emojis");

/** The newest Unicode emoji version macOS 13 (Ventura), the oldest macOS the
    cask allows, draws. */
const NEWEST = 14;

const read = (path) => JSON.parse(readFileSync(join(pkg, ...path), "utf8"));
const data = read(["en", "data.json"]);
const github = read(["en", "shortcodes", "github.json"]);
const slack = read(["en", "shortcodes", "iamcal.json"]);

const listed = (codes, hex) => [codes[hex] ?? []].flat();

const drawn = data
  .filter((item) => item.version <= NEWEST)
  .sort((a, b) => (a.order ?? 1e9) - (b.order ?? 1e9));

// A name is one emoji's. GitHub's come first, so where Slack gives a name
// to another emoji than GitHub does, GitHub's holds.
const owner = new Map();
const namesOf = new Map();
for (const codes of [github, slack])
  for (const item of drawn)
    for (const name of listed(codes, item.hexcode)) {
      if (owner.has(name)) continue;
      owner.set(name, item.hexcode);
      namesOf.set(item.hexcode, [...(namesOf.get(item.hexcode) ?? []), name]);
    }

const entries = drawn.flatMap((item) => {
  const names = namesOf.get(item.hexcode) ?? [];
  if (names.length === 0) return [];
  const words = new Set(names.flatMap((name) => name.split("_")));
  const keywords = [...new Set([...(item.tags ?? []), ...item.label.split(/[\s:,]+/)])]
    .map((word) => word.toLowerCase())
    .filter((word) => word !== "" && !words.has(word));
  return [[item.emoji, names.join(" "), keywords.join(" ")]];
});

const text = `${JSON.stringify(entries)}\n`;
const file = join(out, "emojis.json");
if (process.argv.includes("--check")) {
  if (readFileSync(file, "utf8") !== text) {
    console.error("src/lib/emojis/emojis.json is not what scripts/emojis.mjs writes; run it.");
    process.exit(1);
  }
} else {
  writeFileSync(file, text);
  copyFileSync(join(pkg, "LICENSE"), join(out, "LICENSE-emojibase-data"));
  console.log(`${entries.length} emojis, ${text.length} bytes`);
}
