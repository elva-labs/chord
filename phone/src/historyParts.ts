import type { IntegratedHistory } from "./core";

/** A whole history from an older desktop, or a turn-aligned part. */
export type ReadHistory = IntegratedHistory & {
  live?: IntegratedHistory["items"];
  part?: { cursor?: string; anchors?: (string | null)[]; keys?: string[]; edges?: boolean[]; ids: string[]; before: boolean; after: boolean; missing: boolean; shortened: boolean };
};

/** Joins only answers from the same cursor chain. A missing cursor replaces it. */
export function joinHistory(kept: ReadHistory | null, read: ReadHistory, direction: "before" | "after"): ReadHistory {
  if (!kept?.part || !read.part || read.part.missing) return read;
  if (direction === "before") return {
    items: [...read.items, ...kept.items], cut: read.cut,
    part: { ...kept.part, keys: read.part.keys && kept.part.keys ? [...read.part.keys, ...kept.part.keys] : undefined, edges: read.part.edges && kept.part.edges ? [...read.part.edges, ...kept.part.edges] : undefined, shortened: kept.part.shortened || read.part.shortened, before: read.part.before, ids: [...read.part.ids, ...kept.part.ids] },
  };
  const items = [...kept.items];
  const ids = [...kept.part.ids];
  const keys = [...(kept.part.keys ?? kept.part.ids)];
  const edges = kept.part.edges ? [...kept.part.edges] : undefined;
  read.part.ids.forEach((id, n) => {
    const key = read.part!.keys?.[n] ?? id;
    const at = keys.indexOf(key);
    if (at < 0) {
      const anchor = read.part!.anchors?.[n];
      const before = anchor ? keys.indexOf(anchor) : -1;
      const slot = before < 0 ? items.length : before;
      keys.splice(slot, 0, key); items.splice(slot, 0, read.items[n]); ids.splice(slot, 0, id);
      edges?.splice(slot, 0, read.part!.edges?.[n] ?? false);
    } else { items[at] = read.items[n]; ids[at] = id; }
  });
  return { items, cut: kept.cut, part: { ...read.part, ids, keys, edges,
    shortened: kept.part.shortened || read.part.shortened, before: kept.part.before } };
}
