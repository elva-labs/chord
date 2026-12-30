import { describe, expect, it } from "vitest";
import cases from "../fixtures/one-row.json";
import { joinRow, type RowGroup, type RowLink } from "$lib/oneRow";

interface Case {
  name: string;
  ids: string[];
  links: Record<string, RowLink>;
  times: Record<string, number>;
  began?: Record<string, number>;
  mine: string[];
  detached: string[];
  forks: string[];
  rows: string[];
  chain: Record<string, string[]>;
}

const group = (one: Case): RowGroup => ({
  ids: one.ids,
  link: (id) => one.links[id],
  time: (id) => one.times[id] ?? null,
  place: (id) => one.mine.indexOf(id),
  began: (id) => one.began?.[id] ?? null,
  detached: (id) => (one.detached.includes(id) ? "closed" : null),
  forked: (id) => one.forks.includes(id),
});

describe("the conversations of one token in one project", () => {
  it.each(cases as unknown as Case[])("$name", (one) => {
    const { from, undone } = joinRow(group(one));
    const behind = new Set<string>();
    for (const id of one.ids)
      for (const earlier of [from.get(id), one.links[id]?.from, one.links[id]?.back, ...(undone.get(id) ?? [])])
        if (typeof earlier === "string") behind.add(earlier);
    expect(one.ids.filter((id) => !behind.has(id))).toEqual(one.rows);
    for (const [head, expected] of Object.entries(one.chain)) {
      const joined = from;
      const chain = [head];
      for (;;) {
        const next = joined.get(chain[0]) ?? one.links[chain[0]]?.from;
        if (typeof next !== "string" || chain.includes(next)) break;
        chain.unshift(next);
      }
      expect(chain).toEqual(expected);
    }
  });
});
