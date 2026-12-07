/**
 * What a file tree's row draws that is worked out from its name alone: the
 * kind of icon a file takes, and the name cut to the room the row has.
 * Pure, so both are tested without a page.
 */

/** The kinds of file the tree draws an icon for. */
export type FileKind = "text" | "code" | "hidden" | "plain";

const TEXT = new Set(["md", "markdown", "mdx", "txt", "rst", "adoc", "org", "log", "csv", "tsv"]);

const CODE = new Set([
  "c",
  "cc",
  "cjs",
  "cpp",
  "cs",
  "css",
  "cts",
  "dart",
  "ex",
  "exs",
  "go",
  "h",
  "hcl",
  "hpp",
  "hs",
  "htm",
  "html",
  "java",
  "js",
  "json",
  "jsonc",
  "jsx",
  "kt",
  "less",
  "lua",
  "m",
  "mjs",
  "ml",
  "mts",
  "nix",
  "php",
  "pl",
  "proto",
  "ps1",
  "py",
  "rb",
  "rs",
  "sass",
  "scala",
  "scss",
  "sh",
  "sql",
  "svelte",
  "swift",
  "tf",
  "tfvars",
  "toml",
  "ts",
  "tsx",
  "vue",
  "xml",
  "yaml",
  "yml",
  "zig",
  "zsh",
]);

/** Where a name's extension begins, the dot included, or -1 when it has
    none. A name that only starts with a dot, `.gitignore`, has none. */
function extensionAt(name: string): number {
  const dot = name.lastIndexOf(".");
  return dot > 0 && dot < name.length - 1 ? dot : -1;
}

/** The kind of a file by its name: its extension first, then whether it is
    hidden. */
export function kindOf(name: string): FileKind {
  const dot = extensionAt(name);
  if (dot !== -1) {
    const extension = name.slice(dot + 1).toLowerCase();
    if (TEXT.has(extension)) return "text";
    if (CODE.has(extension)) return "code";
  }
  return name.startsWith(".") ? "hidden" : "plain";
}

export const ELLIPSIS = "…";

/**
 * A name cut in the middle to fit `room`, as `measure` says how wide a
 * string is drawn: the start, an ellipsis, and the end, which keeps the
 * extension whole and about a third of what is kept. A name that fits is
 * returned as it is. When not even the ellipsis and the extension fit, the
 * name is cut at its end instead, and to the ellipsis alone at the least.
 */
export function cutMiddle(name: string, room: number, measure: (text: string) => number): string {
  if (measure(name) <= room) return name;
  // Counted in code points, so a cut never falls inside a character drawn
  // from two UTF-16 units.
  const chars = Array.from(name);
  const dot = extensionAt(name);
  const extension = dot === -1 ? 0 : Array.from(name.slice(dot)).length;
  const part = (from: number, to?: number) => chars.slice(from, to).join("");

  // The name with `kept` of its characters kept, the rest given to the
  // ellipsis.
  const cut = (kept: number) => {
    const tail = Math.min(kept, Math.max(extension, Math.round(kept / 3)));
    return part(0, kept - tail) + ELLIPSIS + part(chars.length - tail);
  };

  const kept = most(chars.length - 1, (count) => measure(cut(count)) <= room);
  // Nothing kept before the extension: the end cut reads better than an
  // ellipsis and a bare extension.
  if (kept <= extension) {
    const head = most(chars.length - 1, (count) => measure(part(0, count) + ELLIPSIS) <= room);
    return part(0, head) + ELLIPSIS;
  }
  return cut(kept);
}

/** The largest count from 0 to `top` that `fits`, found by halving: a
    longer cut is never narrower than a shorter one. 0 when none fits. */
function most(top: number, fits: (count: number) => boolean): number {
  let low = 0;
  let high = top;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (fits(mid)) low = mid;
    else high = mid - 1;
  }
  return low;
}

/** What each status letter says, in words. */
const STATUS_WORDS: Record<string, string> = {
  M: "modified",
  A: "added",
  D: "deleted",
  R: "renamed",
  C: "conflicted",
};

/** What a row says besides its name: its status, its change stat and
    whether it is unsaved. */
export interface RowFacts {
  status: string | null;
  add?: number;
  del?: number;
  unsaved?: boolean;
  /** A folded folder with a change beneath it. */
  changesInside?: boolean;
}

function lines(count: number, done: string): string {
  return `${count} ${count === 1 ? "line" : "lines"} ${done}`;
}

/**
 * A row's name as a screen reader reads it: the whole name, then its status,
 * change stat and unsaved edits in words, which the row draws as a letter,
 * counts and dots.
 */
export function rowLabel(name: string, facts: RowFacts): string {
  const parts = [name];
  if (facts.status !== null) parts.push(STATUS_WORDS[facts.status] ?? facts.status);
  if (facts.changesInside) parts.push("changes inside");
  if (facts.add) parts.push(lines(facts.add, "added"));
  if (facts.del) parts.push(lines(facts.del, "removed"));
  if (facts.unsaved) parts.push("unsaved");
  return parts.join(", ");
}
