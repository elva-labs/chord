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
  /** The computer's answer about this exact first item. The cache may
      drop entire pages without consulting the webview. */
  beginning?: { cursor: string | null; state: StartState };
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
  part?: { head?: string; first?: string; chain?: string[]; confirmedGaps?: string[]; start?: string; startCut?: boolean; unlinked?: boolean; cursor?: string; anchors?: (string | null)[]; keys?: string[]; edges?: boolean[]; ids: string[]; before: boolean; after: boolean; missing: boolean; shortened: boolean };
};

export type StartState = "unknown" | "more" | "start" | "cut";
export type HistoryRead = "cache" | "tail" | "earlier" | "catchup" | "reset" | "gap" | "failed";

function canPage(state: StartState) {
  return state === "more" || state === "unknown";
}

/** Only a tail or a before reply speaks for the beginning of a window.
    A delta speaks for its own items, even when it contains none. */
function windowStart(history: ReadHistory, state: StartState): ReadHistory {
  const cursor = history.part?.ids[0] ?? null;
  const before = canPage(state) && cursor !== null;
  return { ...history, beginning: { cursor, state }, cut: state !== "start",
    part: history.part && { ...history.part, before } };
}

function answerStart(read: ReadHistory): StartState {
  if (read.part?.before === true) return "more";
  if (read.part?.ids.length && (read.part.start !== undefined ||
      (read.part.first !== undefined && read.part.first !== read.part.ids[0]))) return "more";
  if (read.part && read.part.before !== false) return "unknown";
  if (read.cut === true) return "cut";
  return read.cut === false ? "start" : "unknown";
}

/** A saved boolean alone cannot prove that the beginning survived trimming. */
export function restoreHistory(saved: ReadHistory): ReadHistory {
  const cursor = saved.part?.ids[0] ?? null;
  const proof = saved.beginning;
  const known = proof && proof.cursor === cursor && !(saved.cut && proof.state === "start");
  const restored = windowStart(saved, saved.part?.before ? "more" : known ? proof.state : "unknown");
  const part = restored.part;
  // Parallel arrays from an older cache may still include a discarded prefix.
  // A stale key would make an earlier page delete an unrelated retained item.
  if (part && part.keys && part.keys.length !== part.ids.length)
    part.keys = part.ids.map(id => id.split("@")[0]);
  if (part?.edges && part.edges.length !== part.ids.length) delete part.edges;
  return cutAtGap(restored);
}

export function historyStart(history: ReadHistory | null, live: IntegratedHistory["items"] = []) {
  const state = history?.beginning?.state ?? "unknown";
  const cursor = history?.part?.ids[0];
  const at = history?.items[0]?.at ?? live[0]?.at;
  return {
    state,
    before: canPage(state) ? cursor : undefined,
    from: state === "start" ? -Infinity : at ?? Infinity,
  };
}

/** An unavailable reset probe does not confirm the start of the tail. */
export function uncertainStart(tail: ReadHistory): ReadHistory {
  return windowStart(tail, "unknown");
}

/** A changed last item invalidates its cursor. A full cursor at the start
    of the replacement still proves every item preceding it in that scope.
    Keep only this verified prefix, never the superseded end of the run. */
export function resetPrefix(kept: ReadHistory, tail: ReadHistory): ReadHistory | null {
  const part = kept.part;
  const first = tail.part?.ids[0];
  if (!part || !first || part.head !== tail.part?.head) return null;
  const at = part.ids.indexOf(first);
  if (at <= 0) return null;
  return { ...kept, items: kept.items.slice(0, at), part: { ...part,
    cursor: undefined, ids: part.ids.slice(0, at), keys: part.keys?.slice(0, at),
    edges: part.edges?.slice(0, at) } };
}

/** A delta extends a verified prefix. A replacement stands on its own. */
export function joinHistory(kept: ReadHistory | null, read: ReadHistory, direction: "before" | "after"): ReadHistory {
  if (!kept?.part || !read.part || read.part.missing || (direction === "after" && kept.part.ids.length === 0)) return windowStart(read, answerStart(read));
  const descriptions = {
    // A complete record supersedes saved ids, including after a reset.
    presentations: !read.presentations || !read.earlierPresentations ? read.presentations :
      [...new Map([...(kept.presentations ?? []), ...read.presentations].map(row => [row.id, row])).values()].slice(-128),
    earlierPresentations: read.earlierPresentations,
  };
  if (direction === "before") {
    // The cache can trim the older side of a gap. Only the current
    // before reply can confirm that every scope crossed is empty or gone.
    const newer = kept.items[0]?.scope;
    const older = read.items.at(-1)?.scope;
    const confirmedGaps = (kept.part.confirmedGaps ?? []).filter(saved =>
      !newer || !older || newer === older || !saved.startsWith(newer + "/"));
    const skipped = gap(read.part.chain, older, newer);
    if (skipped) confirmedGaps.push(skipped);
    const known = new Set(read.part.keys ?? read.part.ids);
    const keep = kept.part.ids.map((_, at) => at).filter((at) => !known.has(kept.part!.keys?.[at] ?? kept.part!.ids[at]));
    return windowStart({
      ...descriptions,
      models: kept.models ?? read.models,
      items: [...read.items, ...keep.map((at) => kept.items[at])], cut: read.cut, plan: read.items[0]?.scope === kept.part.head ? read.plan : kept.plan,
      part: { ...kept.part, confirmedGaps,
        keys: [...(read.part.keys ?? read.part.ids), ...keep.map((at) => kept.part!.keys?.[at] ?? kept.part!.ids[at])],
        edges: read.part.edges && kept.part.edges ? [...read.part.edges, ...keep.map((at) => kept.part!.edges![at])] : undefined,
        shortened: kept.part.shortened || read.part.shortened,
        ids: [...read.part.ids, ...keep.map((at) => kept.part!.ids[at])],
      },
    }, answerStart(read));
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
  // A delta's before flag refers to the delta, not the saved prefix.
  // Compare only within one transcript, including on an empty catch-up.
  const first = read.part.start ?? read.part.first;
  const scope = read.items[0]?.scope ?? kept.items.at(-1)?.scope;
  const missingPrefix = first !== undefined && items[0]?.scope === scope && ids[0] !== first;
  if (linked) items[0] = { ...items[0], wentOn: true, startCut: read.part.startCut };
  const state = linked || missingPrefix ? "more" : historyStart(kept).state;
  return windowStart({ ...descriptions, items, models: kept.models ?? read.models, cut: kept.cut, plan: kept.part.head === read.part.head ? kept.plan ?? read.plan : read.plan, part: { ...read.part, confirmedGaps: kept.part.confirmedGaps, cursor: read.part.cursor ?? kept.part.cursor, ids, keys, edges,
    shortened: kept.part.shortened || read.part.shortened } }, state);
}

function gap(chain: string[] | undefined, older?: string, newer?: string) {
  if (!chain || !older || !newer || older === newer) return;
  const start = chain.indexOf(newer);
  const end = chain.indexOf(older);
  if (start >= 0 && end > start + 1) return chain.slice(start, end + 1).join("/");
}

/** Keep the newest continuous suffix. Its first cursor lets ordinary
    earlier paging recover everything before it, including split turns. */
export function cutAtGap(history: ReadHistory, canCut?: () => boolean): ReadHistory {
  const part = history.part;
  if (!part?.chain) return history;
  for (let at = history.items.length - 1; at > 0; at--) {
    const skipped = gap(part.chain, history.items[at - 1].scope, history.items[at].scope);
    if (!skipped || part.confirmedGaps?.includes(skipped)) continue;
    if (canCut && !canCut()) return history;
    return windowStart({ ...history, items: history.items.slice(at), part: { ...part,
      ids: part.ids.slice(at), keys: part.keys?.slice(at), edges: part.edges?.slice(at) } }, "more");
  }
  return history;
}
