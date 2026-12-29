import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { expect, it } from "vitest";

/**
 * `localStorage` takes 5 MiB and refuses what comes after. Everything the
 * window keeps goes through `$lib/windowStorage`, which keeps what grows in
 * the core and handles a refused write. Code that uses `localStorage` itself
 * has neither, so only these name it outside a comment.
 */
const MAY = new Set([
  "lib/windowStorage.ts",
  // Renames the keys of the app's earlier name before the records are read.
  "lib/migrate.ts",
  // Hands `localStorage` to that step.
  "hooks.client.ts",
]);

const SRC = join(import.meta.dirname, "../../src");
const withoutComments = (text: string) =>
  text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/<!--[\s\S]*?-->/g, "").replace(/(^|\s)\/\/.*$/gm, "$1");

it("finds a use of localStorage and passes over a comment on it", () => {
  const uses = (text: string) => withoutComments(text).includes("localStorage");
  expect(uses('const kept = localStorage.getItem("chord.x");')).toBe(true);
  expect(uses("/** Kept in `localStorage`. */\n// localStorage\nconst x = 1;")).toBe(false);
});

it("has nothing in the window use localStorage but the module for it", () => {
  const using = readdirSync(SRC, { recursive: true, encoding: "utf8" })
    .filter((file) => /\.(ts|js|svelte|html)$/.test(file))
    .filter((file) => withoutComments(readFileSync(join(SRC, file), "utf8")).includes("localStorage"))
    .map((file) => relative(SRC, join(SRC, file)).split(sep).join("/"));
  expect(using.filter((file) => !MAY.has(file))).toEqual([]);
});
