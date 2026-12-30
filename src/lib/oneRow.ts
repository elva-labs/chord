/**
 * A session's token names its row, and every conversation the row had is
 * kept under it. The links between them say which came after which. Where a
 * link is missing or names the wrong conversation, several conversations of
 * one token have nothing after them, and only one of them is the row's
 * current one. The rest are joined ahead of it, oldest first, so the row
 * leads to each of them: the list draws one row and its thread reads them.
 *
 * What is joined here is worked out as it is asked for and is never stored.
 * The core works out the same, and both read the cases in
 * `tests/fixtures/one-row.json`.
 */

export interface RowLink {
  from: string | null;
  back: string | null;
  took: string | null;
}

export interface RowGroup {
  /** The conversations of one token in one project. */
  ids: readonly string[];
  link: (id: string) => RowLink | undefined;
  /** When each last had a turn, null where that is not known. */
  time: (id: string) => number | null;
  /** When each had its first, null where that is not known. */
  began: (id: string) => number | null;
  /** Where each stands among those the project took up, oldest first, or
      -1 for one it does not hold. */
  place: (id: string) => number;
  /** Of a row opened by hand as a session of its own: "open" while it is
      open, "closed" where only its mark is kept. */
  detached: (id: string) => "open" | "closed" | null;
  forked: (id: string) => boolean;
}

/** The conversations of a row that nothing went on from, oldest first: the
    last is the one the row has now. */
export interface Line {
  heads: string[];
  /** Whether their order is by their last turns, all of them known. */
  timed: boolean;
}

export interface Joined {
  /** What a conversation goes on from in place of what its link says. */
  from: Map<string, string>;
  /** The conversation a going back was undone from, by the one it went back
      to, which holds all it says. */
  undone: Map<string, string[]>;
  /** Those of the session's own row, and of the one opened by hand. */
  own: Line;
  byHand: Line;
  /** The conversations of the row opened by hand. */
  marked: Set<string>;
}

const earlierOf = (link: RowLink | undefined): string[] =>
  link === undefined ? [] : [link.from, link.back].filter((id): id is string => id !== null);

/** Adds `id` and all it leads back to. */
function reach(id: string, link: RowGroup["link"], into: Set<string>) {
  const pending = [id];
  while (pending.length > 0) {
    const at = pending.pop()!;
    if (into.has(at)) continue;
    into.add(at);
    pending.push(...earlierOf(link(at)));
  }
}

/** The conversations that belong to the row opened by hand. A mark alone
    does not say so: an end without warning can leave one on a conversation
    the session had already gone on from. Such a one is closed and had no
    turn after the session's next conversation began, and goes with that. */
function markedIn({ ids, detached, began, time }: RowGroup): Set<string> {
  const marked = new Set(ids.filter((id) => detached(id) !== null));
  if (marked.size === 0) return marked;
  const listed = ids.filter((id) => time(id) !== null);
  if (listed.some((id) => began(id) === null)) return marked;
  listed.sort((a, b) => began(a)! - began(b)!);
  for (let at = listed.length - 2; at >= 0; at -= 1) {
    const id = listed[at], next = listed[at + 1];
    if (detached(id) === "closed" && !marked.has(next) && time(id)! <= began(next)!) marked.delete(id);
  }
  return marked;
}

export function joinRow(group: RowGroup): Joined {
  const { ids, link } = group;
  const from = new Map<string, string>(), undone = new Map<string, string[]>();
  const marked = markedIn(group);
  const joined: Joined = { from, undone, own: { heads: [], timed: true }, byHand: { heads: [], timed: true }, marked };

  const behind = new Set<string>();
  for (const id of ids) for (const earlier of earlierOf(link(id))) reach(earlier, link, behind);
  const left = new Set<string>(), empty = new Set<string>(), folded = new Set<string>();
  for (const id of ids) {
    const entry = link(id);
    if (entry === undefined || entry.from !== null || entry.back !== null) continue;
    if (entry.took === null) empty.add(id);
    else {
      // One resumed whole again took the row back from the one it left.
      const again = new Set<string>();
      reach(entry.took, link, again);
      if (!again.has(id)) left.add(entry.took);
    }
  }
  for (const id of ids) {
    const took = link(id)?.took;
    if (took === undefined || took === null || !empty.has(took) || behind.has(took)) continue;
    undone.set(id, [...(undone.get(id) ?? []), took]);
    behind.add(took);
    folded.add(took);
    left.delete(took);
  }

  // The row opened by hand and the session's own are each a line of their
  // own, so what one went on from says nothing of the other.
  joined.own = joinLine(group, ids.filter((id) => !marked.has(id)), left, folded, from);
  joined.byHand = joinLine(group, ids.filter((id) => marked.has(id)), left, folded, from);
  return joined;
}

function joinLine(group: RowGroup, side: string[], left: ReadonlySet<string>, folded: ReadonlySet<string>, from: Map<string, string>): Line {
  const { ids, link } = group;
  const behind = new Set(folded);
  for (const id of side) for (const earlier of earlierOf(link(id))) reach(earlier, link, behind);
  // A fork, and a conversation the row says it left without going on from
  // it, stand apart with all that went on from them.
  const heads = side.filter((id) => {
    if (behind.has(id)) return false;
    const own = new Set<string>();
    reach(id, link, own);
    return ![...own].some((at) => left.has(at) || group.forked(at));
  });
  const timed = heads.every((id) => group.time(id) !== null);
  heads.sort((a, b) =>
    (timed ? group.time(a)! - group.time(b)! : 0) ||
    group.place(a) - group.place(b) ||
    (a < b ? -1 : a > b ? 1 : 0));

  const before = new Set<string>();
  heads.forEach((head, at) => {
    if (at > 0) {
      // The oldest of this one's own line that the line so far does not hold.
      let first = head;
      const line = new Set([first]);
      let apart = false;
      for (;;) {
        const next = link(first)?.from ?? null;
        if (next === null || before.has(next) || line.has(next)) break;
        // What it went on from is the other row's, and stays there.
        if ((apart = ids.includes(next) && !side.includes(next))) break;
        line.add(next);
        first = next;
      }
      if (!apart) from.set(first, heads[at - 1]);
    }
    reach(head, link, before);
  });
  return { heads, timed };
}
