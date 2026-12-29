import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/** What looks like a dialog and holds no window: why each does not. */
const NOT_DIALOGS: Record<string, string> = {
  "Palette.svelte": "has shortcuts of its own, which the window asks about beside the dialogs",
  "RowMenu.svelte": "a menu",
  "ImageMenu.svelte": "a menu",
  "CompactEdge.svelte": "asks whether a dialog is up",
  "HostingOffer.svelte": "asks whether a dialog is up",
  "ConfirmStrip.svelte": "a question in a strip, which holds only the keyboard",
  "SaveAs.svelte": "a field in a strip, which holds only the keyboard",
  "ConductCard.svelte": "drawn by the ask that floats, which says so, and by the dock",
  "SecretCard.svelte": "drawn by the ask that floats, which says so, and by the dock",
  "McpApp.svelte": "a question inside the conversation",
};

const MARKS = /aria-modal|showModal|"alertdialog"|class="(s-)?scrim"|variant="sheet"/;

describe("the dialogs over the window", () => {
  it("each say so, so the shortcuts stay off what is behind and close finds it", () => {
    const files = readdirSync("src", { recursive: true, encoding: "utf8" }).filter((path) => path.endsWith(".svelte"));
    const looks = files.filter((path) => MARKS.test(readFileSync(join("src", path), "utf8")));
    expect(looks.length).toBeGreaterThan(15);
    const silent = looks.filter((path) => {
      const name = path.split(/[\\/]/).at(-1)!;
      return !(name in NOT_DIALOGS) && !readFileSync(join("src", path), "utf8").includes("{@attach windowDialog(");
    });
    expect(silent).toEqual([]);
  });
});
