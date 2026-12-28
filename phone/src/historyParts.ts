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
  part?: { head?: string; chain?: string[]; crossed?: string[]; start?: string; startCut?: boolean; unlinked?: boolean; cursor?: string; anchors?: (string | null)[]; keys?: string[]; edges?: boolean[]; ids: string[]; before: boolean; after: boolean; missing: boolean; shortened: boolean };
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
    // A before page comes from the nearest readable transcript. Its
    // crossing proves that the intervening scopes had no messages.
    const skipped = gap(kept.part.chain, read.items.at(-1)?.scope, kept.items[0]?.scope);
    const crossed = new Set(kept.part.crossed);
    if (skipped) crossed.add(skipped);
    const known = new Set(read.part.keys ?? read.part.ids);
    const keep = kept.part.ids.map((_, at) => at).filter((at) => !known.has(kept.part!.keys?.[at] ?? kept.part!.ids[at]));
    return {
      ...descriptions,
      models: kept.models ?? read.models,
      items: [...read.items, ...keep.map((at) => kept.items[at])], cut: read.cut, plan: read.items[0]?.scope === kept.part.head ? read.plan : kept.plan,
      part: { ...kept.part, crossed: [...crossed],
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
  return { ...descriptions, items, models: kept.models ?? read.models, cut: kept.cut || linked, plan: kept.part.head === read.part.head ? kept.plan ?? read.plan : read.plan, part: { ...read.part, crossed: kept.part.crossed, cursor: read.part.cursor ?? kept.part.cursor, ids, keys, edges,
    shortened: kept.part.shortened || read.part.shortened, before: kept.part.before || linked } };
}

function gap(chain: string[] | undefined, older?: string, newer?: string) {
  if (!chain || !older || !newer || older === newer) return;
  const start = chain.indexOf(newer);
  const end = chain.indexOf(older);
  if (start >= 0 && end > start + 1) return chain.slice(start, end + 1).join("/");
}

/** Keep the newest continuous suffix. Its first cursor lets ordinary
    earlier paging recover everything before it, including split turns. */
export function cutAtGap(history: ReadHistory, canCut?: (firstMessage?: string) => boolean): ReadHistory {
  const part = history.part;
  if (!part?.chain) return history;
  for (let at = history.items.length - 1; at > 0; at--) {
    const skipped = gap(part.chain, history.items[at - 1].scope, history.items[at].scope);
    if (!skipped || part.crossed?.includes(skipped)) continue;
    const items = history.items.slice(at);
    const first = items.find(item => item.event.type === "message");
    const event = first && forThread(first, part.head).event;
    if (canCut && !canCut(event?.type === "message" ? event.message : undefined)) return history;
    return { ...history, items, cut: true, part: { ...part, before: true,
      ids: part.ids.slice(at), keys: part.keys?.slice(at), edges: part.edges?.slice(at) } };
  }
  return history;
}
