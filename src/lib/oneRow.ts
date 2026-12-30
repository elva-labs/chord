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
  /** Where each stands among those the project took up, oldest first, or
      -1 for one it does not hold. */
  place: (id: string) => number;
  /** Opened by hand as a session of its own. */
  detached: (id: string) => boolean;
  forked: (id: string) => boolean;
  /** The conversation the others are to lead up to, where one is asked for. */
  last?: string;
}

export interface Joined {
  /** What a conversation goes on from in place of what its link says. */
  from: Map<string, string>;
  /** The conversation a going back was undone from, by the one it went back
      to, which holds all it says. */
  undone: Map<string, string[]>;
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

export function joinRow(group: RowGroup): Joined {
  const { ids, link } = group;
  const from = new Map<string, string>(), undone = new Map<string, string[]>();
  const joined = { from, undone };
  if (ids.length < 2) return joined;

  const behind = new Set<string>();
  for (const id of ids) for (const earlier of earlierOf(link(id))) reach(earlier, link, behind);
  const left = new Set<string>(), empty = new Set<string>();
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
    left.delete(took);
  }

  // A fork, and a conversation the row says it left without going on from
  // it, stand apart with all that went on from them.
  const heads = ids.filter((id) => {
    if (behind.has(id) || group.detached(id)) return false;
    const own = new Set<string>();
    reach(id, link, own);
    return ![...own].some((at) => left.has(at) || group.forked(at));
  });
  if (heads.length < 2) return joined;
  const timed = heads.every((id) => group.time(id) !== null);
  heads.sort((a, b) =>
    Number(a === group.last) - Number(b === group.last) ||
    (timed ? group.time(a)! - group.time(b)! : 0) ||
    group.place(a) - group.place(b) ||
    (a < b ? -1 : a > b ? 1 : 0));

  const before = new Set<string>();
  reach(heads[0], link, before);
  for (let i = 1; i < heads.length; i += 1) {
    // The oldest of this one's own line that the line so far does not hold.
    let first = heads[i];
    const line = new Set([first]);
    for (;;) {
      const next = link(first)?.from ?? null;
      if (next === null || before.has(next) || line.has(next)) break;
      line.add(next);
      first = next;
    }
    from.set(first, heads[i - 1]);
    reach(heads[i], link, before);
  }
  return joined;
}
