/**
 * What the turn that named a file did to it, for the viewer to show while
 * the file has no uncommitted changes: the turn's own edits as a diff,
 * whether the file still holds what they left, and whether a commit made
 * since holds it.
 */

import type { Part } from "$lib/conversation.svelte";
import { core } from "$lib/core";
import type { DiffLine, IntegratedFileChange } from "$lib/core";
import { changeLines } from "$lib/thread";

/** One turn's own change to a file, as lines of a diff. */
export interface TurnChange {
  lines: DiffLine[];
  truncated: boolean;
  /** Whether a commit made since the turn's first edit of the file holds
      the change. */
  committed: Promise<boolean>;
}

/** The edits a turn made to one file, in the order made, and when the
    first of them was. */
export interface Edits {
  changes: IntegratedFileChange[];
  at: number;
}

/** The edits the calls made to one file. `named` tells whether a path they
    give is the file. */
export function editsOf(parts: Part[], named: (path: string) => boolean): Edits {
  const edits: Edits = { changes: [], at: Infinity };
  for (const part of parts) {
    if (part.kind !== "tool" || part.error) continue;
    for (const change of part.changes) {
      if (change.kind === "delete" || !named(change.to ?? change.path) || changeLines(change).length === 0) continue;
      edits.changes.push(change);
      edits.at = Math.min(edits.at, part.at);
    }
  }
  return edits;
}

/** The edits as the lines of a diff, with their numbers. */
export function editLines(changes: IntegratedFileChange[]): DiffLine[] {
  const lines: DiffLine[] = [];
  for (const change of changes) {
    const drawn = changeLines(change);
    if (change.hunks.length === 0) lines.push({ kind: "hunk", text: `@@ -0,0 +1,${drawn.length} @@`, old: null, new: null });
    let at = 0;
    let [from, to] = [1, 1];
    for (const line of drawn) {
      if (line.kind === "hunk") {
        const hunk = change.hunks[at++];
        [from, to] = [hunk.oldStart, hunk.newStart];
        lines.push({ ...line, old: null, new: null });
      } else
        lines.push({
          ...line,
          old: line.kind === "add" ? null : from++,
          new: line.kind === "del" ? null : to++,
        });
    }
  }
  return lines;
}

const bare = (line: string) => line.replace(/\r$/, "");
const said = (line: string) => line.trim() !== "";

/** Whether `run` stands in `lines` from `at`. */
function standsAt(lines: string[], run: string[], at: number): boolean {
  return at >= 0 && at + run.length <= lines.length && run.every((line, n) => lines[at + n] === line);
}

/** Every place `run` stands in `lines`. */
function places(lines: string[], run: string[]): number[] {
  const found: number[] = [];
  if (run.length === 0) return found;
  for (let at = lines.indexOf(run[0]); at !== -1; at = lines.indexOf(run[0], at + 1))
    if (standsAt(lines, run, at)) found.push(at);
  return found;
}

/** Where a hunk's lines stand in `lines`, or null where that is not sure.
    At the line the hunk names they are its own. Moved from there, they are
    only when a line around them came with them, they stand in one place,
    and what the hunk replaced stands nowhere else. */
function placeOf(lines: string[], left: string[], was: string[], start: number, around: boolean): number | null {
  if (left.length === 0) {
    const gone = was.some(said) && places(lines, was).length === 0;
    return gone ? Math.min(Math.max(start, 0), lines.length) : null;
  }
  if (standsAt(lines, left, start)) return start;
  if (!around) return null;
  const found = places(lines, left);
  if (found.length !== 1) return null;
  const [at] = found;
  // The lines around an addition stand at one end of it.
  const own = [at, at + left.length - was.length];
  return places(lines, was).every((place) => own.includes(place)) ? at : null;
}

/** What a file that holds `content` held before the edits, found by taking
    them back from the last to the first; null when the file does not hold
    what they left, when that is not sure, and when they left nothing. */
export function contentBefore(changes: IntegratedFileChange[], content: string[]): string[] | null {
  const now = content.map(bare);
  let lines = now;
  for (const change of changes.toReversed()) {
    if (change.hunks.length === 0) {
      // A file written whole: nothing done to it before that is left.
      const wrote = changeLines(change).map((line) => bare(line.text));
      return wrote.some(said) && standsAt(lines, wrote, 0) ? lines.slice(wrote.length) : null;
    }
    for (const hunk of change.hunks.toReversed()) {
      const own = hunk.lines.filter((line) => !line.startsWith("\\")).map(bare);
      const left = own.filter((line) => !line.startsWith("-")).map((line) => line.slice(1));
      const was = own.filter((line) => !line.startsWith("+")).map((line) => line.slice(1));
      const around = own.some((line) => line.startsWith(" ") && said(line));
      const at = placeOf(lines, left, was, hunk.newStart - 1, around);
      if (at === null) return null;
      lines = [...lines.slice(0, at), ...was, ...lines.slice(at + left.length)];
    }
  }
  return lines.length === now.length && standsAt(now, lines, 0) ? null : lines;
}

/** How many more times each line is in `lines` than in `than`. */
function more(lines: string[], than: string[]): Map<string, number> {
  const count = new Map<string, number>();
  for (const line of lines.filter(said)) count.set(line, (count.get(line) ?? 0) + 1);
  for (const line of than) if (count.has(line)) count.set(line, count.get(line)! - 1);
  for (const [line, times] of count) if (times <= 0) count.delete(line);
  return count;
}

/** Whether commits with these lines in their diffs hold all that changed
    between `before` and `after`. */
export function holds(diff: DiffLine[], before: string[], after: string[]): boolean {
  const covers = (kind: "add" | "del", changed: Map<string, number>) => {
    const lines = diff.filter((line) => line.kind === kind).map((line) => bare(line.text));
    const there = more(lines, []);
    return [...changed].every(([line, times]) => (there.get(line) ?? 0) >= times);
  };
  const [added, taken] = [more(after, before), more(before, after)];
  return added.size + taken.size > 0 && covers("add", added) && covers("del", taken);
}

/** How many commits made since are looked in, from the first of them. */
const LOOKED_IN = 20;

/** Whether commits made since `at` hold what changed in the file between
    `before` and `after`. False where it cannot be told. */
async function committedSince(root: string, path: string, at: number, before: string[], after: string[]) {
  try {
    const { commits } = await core().gitReviewTargets(root);
    // A commit's time is in whole seconds.
    const since = commits.filter((commit) => (commit.time + 1) * 1000 > at).slice(-LOOKED_IN);
    const diffs = await Promise.all(
      since.map((commit) => core().gitRangeDiff(root, { type: "commit", sha: commit.sha }, path)),
    );
    return holds(diffs.flatMap((diff) => diff.lines), before, after.map(bare));
  } catch {
    return false;
  }
}

/** What the turn's calls did to the file, while the file still holds what
    they left; null otherwise. `renamed` says a rename is not committed,
    which may be this file's: git names one by the path it had. */
export async function turnChange(
  root: string,
  path: string,
  parts: Part[],
  named: (path: string) => boolean,
  renamed: boolean,
): Promise<TurnChange | null> {
  const { changes, at } = editsOf(parts, named);
  if (changes.length === 0) return null;
  const content = await core().gitContent(root, path).catch(() => null);
  if (content === null || content.binary) return null;
  const before = contentBefore(changes, content.lines);
  if (before === null) return null;
  return {
    lines: editLines(changes),
    truncated: changes.some((change) => change.truncated),
    committed: renamed ? Promise.resolve(false) : committedSince(root, path, at, before, content.lines),
  };
}
