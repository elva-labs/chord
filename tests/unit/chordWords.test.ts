import { test } from "vitest";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { oldWording } from "../../scripts/chord-words.mjs";

test("rejects common-noun branding in runtime text and docs", () => {
  for (const file of ["src/lib/more.ts", "src/lib/More.svelte", "src-tauri/crates/core/src/more.rs", "docs/more.md", "README.md"]) {
    for (const text of ['"From the workbench, not the user"', '"The Workbench sees each turn"', '"in the\nworkbench"', '"the workbench\'s settings"']) {
      assert.equal(oldWording(file, text).length, 1, `${file}: ${text}`);
    }
    assert.deepEqual(oldWording(file, '"From Chord, not the user"'), []);
  }
});

test("leaves code comments and identifiers alone, but checks strings beside them", () => {
  const file = "src-tauri/crates/core/src/more.rs";
  const source = `// the workbench
/* The workbench */
const workbench = "workbench:";
const text = "the workbench"; // Chord
const raw = r#"From the workbench, not the user: "hello""#;
`;
  assert.deepEqual(oldWording(file, source).map(({ line }) => line), [4, 5]);
  assert.equal(oldWording("src/lib/More.svelte", '<!-- the workbench -->\n<p>The workbench</p>')[0].line, 2);
  assert.equal(oldWording("src/lib/more.ts", 'const nested = `a ${ok ? `b` : `c`}`; // the workbench').length, 0);
  assert.equal(oldWording("src/lib/more.ts", 'const regex = /"|`/; /* the workbench */ const shown = "the workbench";').length, 1);
  assert.equal(oldWording("src/lib/more.ts", 'const url = "https://host/the workbench";').length, 1);
  assert.equal(oldWording("docs/more.md", '<!-- the workbench -->').length, 1);
});

test("legacy readers have exact exceptions that do not cover new output", () => {
  const file = "src/lib/instructions.ts";
  const reader = 'const legacyMarker = (marker: string) => marker.replace("Chord", "the workbench");';
  assert.deepEqual(oldWording(file, reader), []);
  assert.equal(oldWording(file, `${reader} const output = "the workbench";`).length, 2);
  assert.equal(oldWording(file, 'const output = "From the workbench, not the user";').length, 1);
});

test("the repository passes the complete rename check", () => {
  execFileSync(process.execPath, ["scripts/chord-words.mjs", "--check"], { stdio: "inherit" });
});
