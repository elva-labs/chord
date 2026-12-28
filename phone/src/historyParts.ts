import type { IntegratedHistory } from "./core";

type Item = IntegratedHistory["items"][number] & { scope?: string; wentOn?: boolean; startCut?: boolean };

/** Harness ids are local to a transcript. Only the current transcript
    shares its ids with events from the live run. Keep saved items intact
    so a change of head also scopes the messages already on the phone. */
export function forThread(item: Item, head?: string): Item {
  if (!item.scope || item.scope === head) return item;
  const name = (id: string) => `${item.scope}:${id}`;
  const event = { ...item.event };
  if (event.type === "message") event.message = name(event.message);
  if (event.type === "turnStarted") event.messages = event.messages.map(name);
  if ("block" in event) event.block = name(event.block);
  if ("parent" in event && event.parent) event.parent = name(event.parent);
  if ("call" in event && event.call) event.call = name(event.call);
  if ("command" in event && event.command) event.command = name(event.command);
  if ("request" in event) event.request = name(event.request);
  if ("task" in event) event.task = name(event.task);
  if (event.type === "answered" && event.inChat) event.inChat = name(event.inChat);
  return { ...item, event };
}

/** A whole history from an older desktop, or a turn-aligned part. */
export type ReadHistory = {
  items: Item[];
  cut: boolean;
  media?: import("./presentations").Presentation[];
  presentations?: import("./presentations").Presentation[];
  earlierPresentations?: boolean;
  models?: import("$lib/conversation.svelte").Conversation["inheritedModels"];
  live?: IntegratedHistory["items"];
  /** The list of steps made before what this holds, from a computer that
      tells it. */
  plan?: import("./core").CurrentPlan;
  part?: { head?: string; chain?: string[]; partialBefore?: string; unavailable?: string[]; start?: string; startCut?: boolean; unlinked?: boolean; cursor?: string; anchors?: (string | null)[]; keys?: string[]; edges?: boolean[]; ids: string[]; before: boolean; after: boolean; missing: boolean; shortened: boolean };
};

/** Joins only answers from the same cursor chain. A missing cursor replaces it,
    and so does what follows an empty read, which says nothing of what stands before. */
export function joinHistory(kept: ReadHistory | null, read: ReadHistory, direction: "before" | "after"): ReadHistory {
  if (!kept?.part || !read.part || read.part.missing || (direction === "after" && kept.part.ids.length === 0)) return read;
  const descriptions = {
    // A complete record supersedes saved ids, including after a reset.
    presentations: !read.presentations || !read.earlierPresentations ? read.presentations :
      [...new Map([...(kept.presentations ?? []), ...read.presentations].map(row => [row.id, row])).values()].slice(-128),
    earlierPresentations: read.earlierPresentations,
  };
  if (direction === "before") {
    const known = new Set(read.part.keys ?? read.part.ids);
    const keep = kept.part.ids.map((_, at) => at).filter((at) => !known.has(kept.part!.keys?.[at] ?? kept.part!.ids[at]));
    return {
      ...descriptions,
      models: kept.models ?? read.models,
      items: [...read.items, ...keep.map((at) => kept.items[at])], cut: read.cut, plan: read.items[0]?.scope === kept.part.head ? read.plan : kept.plan,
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
  // A link may be recorded after the phone saved the first message.
  // An empty delta can still tell us that this item has a predecessor.
  const linked = read.part.start !== undefined && read.part.start === ids[0];
  if (linked) items[0] = { ...items[0], wentOn: true, startCut: read.part.startCut };
  return { ...descriptions, items, models: kept.models ?? read.models, cut: kept.cut || linked, plan: kept.part.head === read.part.head ? kept.plan ?? read.plan : read.plan, part: { ...read.part, partialBefore: kept.part.partialBefore, unavailable: kept.part.unavailable, cursor: read.part.cursor ?? kept.part.cursor, ids, keys, edges,
    shortened: kept.part.shortened || read.part.shortened, before: kept.part.before || linked } };
}

/** Only a boundary still present in the saved items needs backfilling.
    When the cache trims its older side, ordinary earlier paging takes over. */
export function historyGap(history: ReadHistory) {
  const part = history.part;
  if (!part?.chain) return;
  const order = new Map(part.chain.map((scope, index) => [scope, index]));
  for (let at = history.items.length - 1; at > 0; at--) {
    const older = history.items[at - 1].scope;
    const newer = history.items[at].scope;
    if (!older || !newer || older === newer) continue;
    const end = order.get(older);
    const start = order.get(newer);
    const cursor = part.ids[at];
    const partial = cursor === part.partialBefore;
    if (start === undefined || end === undefined || end <= start + (partial ? 0 : 1)) continue;
    const key = part.chain.slice(start, end + 1).join("/");
    if (!part.unavailable?.includes(key)) return { at, cursor, start, end, partial, key };
  }
}

export function insertHistoryPage(history: ReadHistory, gap: NonNullable<ReturnType<typeof historyGap>>, page: ReadHistory) {
  const part = history.part!;
  const read = page.part;
  if (!read || read.missing || read.unlinked) throw new Error("History boundary unavailable.");
  const chain = part.chain!;
  const scope = page.items[0]?.scope;
  const index = scope ? chain.indexOf(scope) : -1;
  const unavailable = new Set(part.unavailable);
  // A before read skips deleted transcripts. Remember the exact skipped
  // sequence so a different chain can be checked independently.
  if (!page.items.length || index >= gap.end) {
    unavailable.add(gap.key);
    part.unavailable = [...unavailable];
    return history;
  }
  if (index < gap.start || (index === gap.start && !gap.partial) || !read.ids[0] || part.ids.includes(read.ids[0]))
    throw new Error("History did not advance.");
  if (index > gap.start + 1) unavailable.add(chain.slice(gap.start, index + 1).join("/"));
  const anchor = part.keys?.[gap.at] ?? gap.cursor;
  const joined = joinHistory(history, { ...history, items: page.items, part: {
    ...part, ids: read.ids, keys: read.keys, edges: read.edges,
    anchors: page.items.map(() => anchor), shortened: read.shortened,
  } }, "after");
  joined.part!.partialBefore = read.before && read.start !== read.ids[0] ? read.ids[0] : undefined;
  joined.part!.unavailable = [...unavailable];
  return joined;
}
