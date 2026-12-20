import type { IntegratedHistory } from "./core";

/** A whole history from an older desktop, or a turn-aligned part. */
export type ReadHistory = IntegratedHistory & {
  models?: import("$lib/conversation.svelte").Conversation["inheritedModels"];
  live?: LiveItem[];
  part?: { cursor?: string; anchors?: (string | null)[]; keys?: string[]; edges?: boolean[]; ids: string[]; before: boolean; after: boolean; missing: boolean; shortened: boolean };
};

/** Joins only answers from the same cursor chain. A missing cursor replaces it,
    and so does what follows an empty read, which says nothing of what stands before. */
export function joinHistory(kept: ReadHistory | null, read: ReadHistory, direction: "before" | "after"): ReadHistory {
  if (!kept?.part || !read.part || read.part.missing || (direction === "after" && kept.part.ids.length === 0)) return read;
  if (direction === "before") {
    const known = new Set(read.part.keys ?? read.part.ids);
    const keep = kept.part.ids.map((_, at) => at).filter((at) => !known.has(kept.part!.keys?.[at] ?? kept.part!.ids[at]));
    return {
      models: kept.models ?? read.models,
      items: [...read.items, ...keep.map((at) => kept.items[at])], cut: read.cut,
      part: { ...kept.part,
        keys: [...(read.part.keys ?? read.part.ids), ...keep.map((at) => kept.part!.keys?.[at] ?? kept.part!.ids[at])],
        edges: read.part.edges && kept.part.edges ? [...read.part.edges, ...keep.map((at) => kept.part!.edges![at])] : undefined,
        shortened: kept.part.shortened || read.part.shortened, before: read.part.before,
        ids: [...read.part.ids, ...keep.map((at) => kept.part!.ids[at])],
      },
    };
  }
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
  return { items, models: kept.models ?? read.models, cut: kept.cut, part: { ...read.part, cursor: read.part.cursor ?? kept.part.cursor, ids, keys, edges,
    shortened: kept.part.shortened || read.part.shortened, before: kept.part.before } };
}

/** Live boundaries not yet present in the transcript. */
export type LiveItem = IntegratedHistory["items"][number] & { boundaryHistory?: string[] };
export const boundaryKey = (item: IntegratedHistory["items"][number]) => item.event.type === "compacted"
  ? JSON.stringify([item.at, item.event.reason, item.event.tokensBefore, item.event.tokensAfter]) : "";
export function unmatchedCompactions(live: LiveItem[], read: IntegratedHistory["items"]) {
  const available = read.filter(item => item.event.type === "compacted");
  const consumed = new Set<number>();
  return live.filter(item => item.event.type === "compacted").filter(item => {
    const known = new Set(item.boundaryHistory ?? []);
    const at = available.findIndex((other, index) => {
      if (consumed.has(index) || other.event.type !== "compacted" || item.event.type !== "compacted") return false;
      const same = other.event.reason === item.event.reason && other.event.tokensBefore === item.event.tokensBefore && other.event.tokensAfter === item.event.tokensAfter;
      // Counted reports can confirm the latest boundary read before their event.
      // A reason-only report requires a boundary absent when it arrived.
      const alreadyRead = item.event.tokensBefore !== null && item.event.tokensAfter !== null && index === available.length - 1;
      return same && (!known.has(boundaryKey(other)) || alreadyRead);
    });
    if (at < 0) return true;
    consumed.add(at);
    return false;
  });
}
