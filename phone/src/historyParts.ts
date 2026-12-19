import type { IntegratedHistory } from "./core";

/** A whole history from an older desktop, or a turn-aligned part. */
export type ReadHistory = IntegratedHistory & {
  live?: IntegratedHistory["items"];
  part?: { edges?: boolean[]; ids: string[]; before: boolean; after: boolean; missing: boolean; shortened: boolean };
};

/** Joins only answers from the same cursor chain. A missing cursor replaces it. */
export function joinHistory(kept: ReadHistory | null, read: ReadHistory, direction: "before" | "after"): ReadHistory {
  if (!kept?.part || !read.part || read.part.missing) return read;
  if (direction === "before") return {
    items: [...read.items, ...kept.items], cut: kept.cut || read.cut,
    part: { ...kept.part, edges: read.part.edges && kept.part.edges ? [...read.part.edges, ...kept.part.edges] : undefined, shortened: kept.part.shortened || read.part.shortened, before: read.part.before, ids: [...read.part.ids, ...kept.part.ids] },
  };
  const overlap = read.part.ids.length === 0 ? -1 : kept.part.ids.indexOf(read.part.ids[0]);
  const end = overlap < 0 ? kept.items.length : overlap;
  return {
    items: [...kept.items.slice(0, end), ...read.items], cut: kept.cut || read.cut,
    part: { ...read.part, edges: kept.part.edges && read.part.edges ? [...kept.part.edges.slice(0, end), ...read.part.edges] : undefined, shortened: kept.part.shortened || read.part.shortened, before: kept.part.before, ids: [...kept.part.ids.slice(0, end), ...read.part.ids] },
  };
}
