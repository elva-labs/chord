/**
 * What the turn that named a file did to it, for the viewer to show while
 * the file has no uncommitted changes: the turn's own edits as a diff, and
 * whether the file still holds what they left.
 */

import type { Part } from "$lib/conversation.svelte";
import { core } from "$lib/core";
import type { DiffLine, IntegratedFileChange } from "$lib/core";
import { changeLines } from "$lib/thread";

/** One turn's own change to a file, as lines of a diff. */
export interface TurnChange {
  lines: DiffLine[];
  truncated: boolean;
}

/** The edits the calls made to one file, in the order made. `named` tells
    whether a path they give is the file. */
export function editsOf(parts: Part[], named: (path: string) => boolean): IntegratedFileChange[] {
  const edits: IntegratedFileChange[] = [];
  for (const part of parts) {
    if (part.kind !== "tool" || part.error) continue;
    for (const change of part.changes) {
      if (change.kind === "delete" || !named(change.to ?? change.path) || changeLines(change).length === 0) continue;
      edits.push(change);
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

/** Lines of a hunk with those around them: what they left, what was there
    before, and the line, from 0, they were written at. */
interface Piece {
  left: string[];
  was: string[];
  start: number;
  /** The unchanged lines among them. */
  around: string[];
}

function piece(own: string[], start: number): Piece {
  const without = (sign: string) => own.filter((line) => !line.startsWith(sign)).map((line) => line.slice(1));
  return {
    left: without("-"),
    was: without("+"),
    start,
    around: own.filter((line) => line.startsWith(" ")).map((line) => line.slice(1)),
  };
}

/** Each run of changed lines in a hunk, with only the nearest unchanged
    line on each side of it. */
function runs(own: string[], start: number): Piece[] {
  const found: Piece[] = [];
  const kept = (n: number) => own[n]?.startsWith(" ") === true;
  let line = start;
  for (let from = 0; from < own.length; ) {
    if (kept(from)) {
      from++;
      line++;
      continue;
    }
    let to = from;
    while (to < own.length && !kept(to)) to++;
    const lead = from > 0 ? 1 : 0;
    found.push(piece(own.slice(from - lead, to + 1), line - lead));
    line += own.slice(from, to).filter((changed) => !changed.startsWith("-")).length;
    from = to;
  }
  return found;
}

/** Whether what was there before stands anywhere but where `at` has what
    was left of it. The lines around an addition stand at one end of it. */
function wasElsewhere(lines: string[], { left, was }: Piece, at: number): boolean {
  const own = [at, at + left.length - was.length];
  return places(lines, was).some((place) => !own.includes(place));
}

/** Where a whole hunk's lines stand in `lines`, or null where that is not
    sure. At the line the hunk names they are its own. Moved from there,
    they are only when a line around them came with them, they stand in one
    place, and what the hunk replaced stands nowhere else. */
function placeOf(lines: string[], hunk: Piece): number | null {
  const { left, was, start, around } = hunk;
  if (left.length === 0) return was.some(said) && places(lines, was).length === 0 ? Math.min(Math.max(start, 0), lines.length) : null;
  if (standsAt(lines, left, start)) return start;
  if (!around.some(said)) return null;
  const found = places(lines, left);
  return found.length === 1 && !wasElsewhere(lines, hunk, found[0]) ? found[0] : null;
}

/** Where a run stands with its nearest lines, or null where that is not
    sure. So few lines may be another's: they have to stand in one place,
    with what the run replaced nowhere else, and either at the line they
    were written at or beside a line the file has only once. */
function placeOfRun(lines: string[], run: Piece): number | null {
  if (run.around.length === 0) return null;
  const found = places(lines, run.left);
  if (found.length !== 1 || wasElsewhere(lines, run, found[0])) return null;
  const once = (line: string) => said(line) && places(lines, [line]).length === 1;
  return found[0] === run.start || run.around.some(once) ? found[0] : null;
}

/** What a file that holds `content` held before the edits, found by taking
    them back from the last to the first; null when the file does not hold
    what they left, when that is not sure, and when they left nothing.
    `cut` says the file goes on after `content`: nothing is known of an
    edit made there. */
export function contentBefore(changes: IntegratedFileChange[], content: string[], cut = false): string[] | null {
  const now = content.map(bare);
  let lines = now;
  const takeBack = ({ left, was }: Piece, at: number) => {
    lines = [...lines.slice(0, at), ...was, ...lines.slice(at + left.length)];
  };
  for (const change of changes.toReversed()) {
    if (change.hunks.length === 0) {
      // A file written whole: nothing done to it before that is left.
      const wrote = changeLines(change).map((line) => bare(line.text));
      return wrote.some(said) && standsAt(lines, wrote, 0) ? lines.slice(wrote.length) : null;
    }
    for (const hunk of change.hunks.toReversed()) {
      const own = hunk.lines.filter((line) => !line.startsWith("\\")).map(bare);
      const whole = piece(own, hunk.newStart - 1);
      if (cut && whole.start + Math.max(whole.left.length, whole.was.length) > lines.length) return null;
      const at = placeOf(lines, whole);
      if (at !== null) {
        takeBack(whole, at);
        continue;
      }
      // A later edit close by changes the lines further out.
      for (const run of runs(own, whole.start).toReversed()) {
        const place = placeOfRun(lines, run);
        if (place === null) return null;
        takeBack(run, place);
      }
    }
  }
  return lines.length === now.length && standsAt(now, lines, 0) ? null : lines;
}

/** What the turn's calls did to the file, while the file still holds what
    they left; null otherwise. */
export async function turnChange(
  root: string,
  path: string,
  parts: Part[],
  named: (path: string) => boolean,
): Promise<TurnChange | null> {
  const changes = editsOf(parts, named);
  if (changes.length === 0) return null;
  const content = await core().gitContent(root, path).catch(() => null);
  if (content === null || content.binary) return null;
  if (contentBefore(changes, content.lines, content.truncated) === null) return null;
  return { lines: editLines(changes), truncated: changes.some((change) => change.truncated) };
}
