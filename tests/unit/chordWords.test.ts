import { expect, it } from "vitest";
import { oldWording } from "../../scripts/chord-words.mjs";

it("rejects common-noun branding in runtime text and docs", () => {
  for (const file of ["src/lib/more.ts", "src/lib/More.svelte", "src-tauri/crates/core/src/more.rs", "docs/more.md", "README.md"]) {
    for (const text of ['"From the workbench, not the user"', '"The Workbench sees each turn"', '"in the\nworkbench"', '"the workbench\'s settings"']) {
      expect(oldWording(file, text).length).toBe(1);
    }
    expect(oldWording(file, '"From Chord, not the user"')).toEqual([]);
  }
});

it("leaves code comments and identifiers alone, but checks strings beside them", () => {
  const file = "src-tauri/crates/core/src/more.rs";
  const source = `// the workbench
/* The workbench */
const workbench = "workbench:";
const text = "the workbench"; // Chord
const raw = r#"From the workbench, not the user: "hello""#;
`;
  expect(oldWording(file, source).map(({ line }) => line)).toEqual([4, 5]);
  expect(oldWording("src/lib/More.svelte", '<!-- the workbench -->\n<p>The workbench</p>')[0].line).toBe(2);
  expect(oldWording("src/lib/more.ts", 'const nested = `a ${ok ? `b` : `c`}`; // the workbench').length).toBe(0);
  expect(oldWording("src/lib/more.ts", 'const regex = /"|`/; /* the workbench */ const shown = "the workbench";').length).toBe(1);
  expect(oldWording("src/lib/more.ts", 'const url = "https://host/the workbench";').length).toBe(1);
  expect(oldWording("docs/more.md", '<!-- the workbench -->').length).toBe(1);
});

it("catches the label Workbench, not identifiers or the earlier name", () => {
  const file = "src/lib/more.ts";
  expect(oldWording(file, 'const label = { name: "Workbench" };').length).toBe(1);
  expect(oldWording("docs/more.md", "It reads as You or Workbench.").length).toBe(1);
  expect(oldWording(file, "class WorkbenchNoticeDelegate {}")).toEqual([]);
  expect(oldWording("docs/more.md", "Chord was called Agent Workbench.")).toEqual([]);
});

it("legacy readers have exact exceptions that do not cover new output", () => {
  const file = "src/lib/instructions.ts";
  const reader = 'const legacyMarker = (marker: string) => marker.replace("Chord", "the workbench");';
  expect(oldWording(file, reader)).toEqual([]);
  expect(oldWording(file, `${reader} const output = "the workbench";`).length).toBe(2);
  expect(oldWording(file, 'const output = "From the workbench, not the user";').length).toBe(1);
});

it("reads an old transcript's still-working line", () => {
  const file = "src/lib/instructions.ts";
  const old =
    '". Answer the user as your turn\'s final message and end the turn there; the workbench writes to you when one of them stops or asks.",';
  expect(oldWording(file, old)).toEqual([]);
  expect(oldWording(file, old.replace("writes", "sends")).length).toBe(1);
});
