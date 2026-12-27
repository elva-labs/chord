import { drawnPart } from "$lib/thread";
import { Parser } from "htmlparser2";
import { writable } from "svelte/store";
import type { Conversation, ToolCall } from "$lib/conversation.svelte";
import type { Phone } from "./phone";

export type Swipe = (dx: number, dy: number, end: boolean) => void;

export type Presented = {
  index: number;
  name: string | null;
  size: number;
  kind: "image" | "document" | "diagram" | "page" | "unsupported";
};
/** A null call means the host knows only the journal time. Older hosts
    omit the field entirely and need argument matching. */
export type Presentation = { call?: string | null; id: string; caption: string | null; at: number; files: Presented[] };
export type Copy = { data: string; mime: string; digest: string; changed: boolean };
type Part = Copy & { start: number; total: number; unchanged?: boolean };

export function title(row: Presentation) {
  return row.caption?.trim() || row.files[0]?.name || "Presented file";
}

export function kind(file: Presented) {
  switch (file.kind) {
    case "page": return "Mockup";
    case "diagram": return "Diagram";
    case "image": return "Image";
    case "document": return "Document";
    default:
      if (/\.(mp4|mov|webm|m4v)$/i.test(file.name ?? "")) return "Video";
      if (/\.(mp3|wav|m4a|ogg)$/i.test(file.name ?? "")) return "Audio";
      return /\.pdf$/i.test(file.name ?? "") ? "PDF" : "File";
  }
}

export function description({ files }: Presentation) {
  const name = kind(files[0]);
  if (files.length === 1) return name;
  if (name === "Audio" && files.every(f => kind(f) === name)) return files.length + " audio files";
  return files.length + " " + (files.every(f => kind(f) === name) ? (name === "PDF" ? name : name.toLowerCase()) + "s" : "files");
}

export function isPresent(call: ToolCall | null): call is ToolCall {
  return !!call && !call.parent && !call.error && call.done && !call.withdrawn &&
    call.answer?.choice !== "deny" && call.answer?.choice !== "cancel" &&
    !call.decisions?.some(decision => decision.outcome === "refused") &&
    call.name === "mcp__chord__present";
}

function callKey(call: ToolCall) {
  // Only a complete JSON value can stand in for missing or cut arguments.
  let value = call.inputTruncated || call.input == null ? call.inputText : call.input;
  if (typeof value === "string") {
    try { value = JSON.parse(value); }
    catch { return null; }
  }
  const input = value as { files?: unknown; caption?: unknown } | null;
  if (!Array.isArray(input?.files) || !input.files.length ||
      !input.files.every(path => typeof path === "string" && path.trim())) return null;
  const names = input.files.map(path => path.trim().split(/[\\/]/).at(-1));
  const caption = typeof input.caption === "string" ? Array.from(input.caption.trim()).slice(0, 512).join("") : "";
  return JSON.stringify([caption || null, names]);
}

/** A partial transcript or a bounded record can omit some repetitions.
    Choose the closest times without crossing two matches. Equal costs
    favour the newest end, which both histories retain. */
function pairRepeated(calls: ToolCall[], rows: Presentation[], pairs: Map<string, Presentation>) {
  const moreCalls = calls.length > rows.length;
  const count = Math.min(calls.length, rows.length);
  const extra = Math.abs(calls.length - rows.length);
  // cost[skip] is the least total distance after matching this prefix
  // of the shorter list and skipping that many entries of the longer.
  const cost = new Float64Array(extra + 1);
  const chosen: Uint8Array[] = [];
  for (let i = 0; i < count; i++) {
    const take = new Uint8Array(extra + 1);
    for (let skip = 0; skip <= extra; skip++) {
      const call = calls[moreCalls ? i + skip : i];
      const row = rows[moreCalls ? i : i + skip];
      const distance = Math.max(0, call.at - row.at, row.at - call.until);
      const match = cost[skip] + distance;
      if (skip === 0 || match <= cost[skip - 1]) {
        take[skip] = 1;
        cost[skip] = match;
      } else cost[skip] = cost[skip - 1];
    }
    chosen.push(take);
  }
  let skip = extra;
  for (let i = count - 1; i >= 0; i--) {
    while (!chosen[i][skip]) skip--;
    pairs.set(calls[moreCalls ? i + skip : i].call, rows[moreCalls ? i : i + skip]);
  }
}

export function cards(conversation: Conversation, rows: Presentation[]) {
  const pairs = new Map<string, Presentation>();
  if (!rows.length) return pairs;
  const exact = new Map<string, Presentation>();
  const groups = new Map<string, { calls: ToolCall[]; rows: Presentation[] }>();
  for (const row of rows) {
    if (row.call !== undefined) {
      if (row.call) exact.set(row.call, row);
      continue;
    }
    const key = JSON.stringify([row.caption, row.files.map(file => file.name)]);
    const group = groups.get(key) ?? { calls: [], rows: [] };
    group.rows.push(row);
    groups.set(key, group);
  }
  for (const entry of conversation.entries) {
    if (entry.kind !== "agent") continue;
    for (const part of entry.parts) {
      if (part.kind !== "tool" || part.parent || !drawnPart(part)) continue;
      // Previous conversations carry the host's scope before the call id.
      const id = part.call.replace(/^[a-f0-9]{64}:/, "");
      const row = exact.get(id);
      if (row) {
        pairs.set(part.call, row);
        exact.delete(id);
        continue;
      }
      if (!groups.size || !isPresent(part)) continue;
      const key = callKey(part);
      if (key) groups.get(key)?.calls.push(part);
    }
  }
  for (const { calls, rows } of groups.values()) pairRepeated(calls, rows, pairs);
  return pairs;
}

/** Media can retain distinct files beyond the last 128 calls. A call
    description has all its files, including any omitted by Media. */
export function unpaired(rows: Presentation[], media: Presentation[] | null, pairs: Map<string, Presentation>) {
  const remaining = new Map(rows.map(row => [row.id, row]));
  for (const row of media ?? []) if (!remaining.has(row.id)) remaining.set(row.id, row);
  for (const row of pairs.values()) remaining.delete(row.id);
  return [...remaining.values()].sort((a, b) => a.at - b.at);
}

const PART = 24 * 1024;
const MAX = 8 * 1024 * 1024;
const image = /^image\/(png|jpeg|gif|webp|avif|x-icon|svg\+xml|bmp)$/;
/** A document can only ask the computer for decoded names below it. */
export function relativeImage(src: string) {
  let path;
  try { path = decodeURIComponent(src.split(/[?#]/, 1)[0]); }
  catch { return null; }
  if (new TextEncoder().encode(path).length > 1024 || /[:\\%\0]/.test(path)) return null;
  const parts = path.split("/").filter(part => part !== ".");
  if (!parts.length || parts.some(part => !part || part.startsWith("."))) return null;
  return parts.join("/");
}

export function dataUrl(copy: Copy) {
  return `data:${copy.mime};base64,${copy.data}`;
}
export function contents(copy: Copy) {
  return new TextDecoder().decode(Uint8Array.from(atob(copy.data), c => c.charCodeAt(0)));
}

// A new offset-zero request replaces the connection’s unfinished file.
// Keep active transfers separate and abandon cancelled ones between parts.
const queues = new Map<string, Promise<void>>();
async function serial<T>(machine: string, read: () => Promise<T>) {
  const result = (queues.get(machine) ?? Promise.resolve()).then(read);
  const tail = result.then(() => {}, () => {});
  queues.set(machine, tail);
  try { return await result; }
  finally { if (queues.get(machine) === tail) queues.delete(machine); }
}

export class Files {
  readonly viewing = writable(false);
  private previews = new Map<string, Copy>();
  previewOf(id: string, index: number) {
    return this.previews.get(JSON.stringify([id, index, null]));
  }

  private remember(key: string, value: Copy) {
    this.previews.delete(key);
    this.previews.set(key, value);
    let bytes = 0;
    let count = 0;
    for (const [id, copy] of [...this.previews].reverse()) {
      if (count >= 64 || bytes + copy.data.length > 6 * 1024 * 1024) {
        this.previews.delete(id);
      } else {
        bytes += copy.data.length;
        count++;
      }
    }
  }

  constructor(private phone: Phone, private machine: string, private token: string) {}

  async open(id: string, file: Presented, online: boolean, signal: AbortSignal,
    show: (copy: Copy) => void, preview = false, path?: string) {
    const { phone, machine, token } = this;
    const key = JSON.stringify([id, file.index, path]);
    const memory = this.previews.get(key);
    const still = file.kind === "image" && !path;
    if (memory && preview) {
      this.remember(key, memory);
      show(memory);
      return;
    }
    if (memory && online) show(memory);
    const saved = preview && still && online ? null
      : await phone.presentedCache?.(machine, token, key, preview).catch(() => null);
    const known = saved ?? (still ? undefined : memory);
    signal.throwIfAborted();
    if (saved) {
      if (preview || (!path && file.kind === "page")) this.remember(key, saved);
      show(saved);
    }
    if (!online || (preview && (saved || !still && file.size > 1024 * 1024))) return;
    const copy = await serial(machine, async () => {
      let first: Part | undefined;
      let data = "";
      for (let offset = 0; ; offset += PART) {
        signal.throwIfAborted();
        const part: Part = await phone.conversationCall(machine, token, "phone_presented_file", {
          id, index: file.index, path, offset, ...(preview && still ? { preview: true } : {}), knownDigest: offset === 0 ? known?.digest : undefined,
        });
        first ??= part;
        const mime = part.mime;
        const valid = path ? image.test(mime) || (file.kind === "page" && /^(text\/css|font\/(woff2?|ttf|otf))$/.test(mime))
          : file.kind === "page" ? mime === "text/html"
          : file.kind === "image" ? image.test(mime)
          : file.kind === "document" ? mime === "text/markdown" : file.kind === "diagram" && mime === "text/vnd.mermaid";
        if (!valid || part.start !== offset || !Number.isInteger(part.total) || part.total < offset ||
            part.total > MAX || part.total !== first.total || mime !== first.mime ||
            typeof first.digest !== "string" || !first.digest || typeof part.changed !== "boolean") {
          throw new Error("Invalid presented file.");
        }
        if (part.unchanged && !offset && known && known.digest === part.digest) return { ...known, changed: part.changed };
        if (typeof part.data !== "string" || part.data.length > 32768 ||
            atob(part.data).length !== Math.min(PART, part.total - offset)) throw new Error("Invalid file part.");
        data += part.data;
        if (offset + PART >= part.total) return { mime, data, digest: first.digest, changed: first.changed };
      }
    });
    signal.throwIfAborted();
    if (saved?.digest === copy.digest && saved.changed === copy.changed) return;
    if (preview) this.remember(key, copy);
    else if (!path && !still && (memory || file.kind === "page")) this.remember(key, copy);
    show(copy);
    if (!preview) void phone.presentedCache?.(machine, token, key, false, copy).catch(() => {});
  }
}

// A list can show many pages. Parse only the first 32 KiB of each as
// text, without constructing a browser document or loading resources.
export function pageExcerpt(copy: Copy) {
  let text = "", hidden = 0;
  const skip = new Set(["script","style","head","template","noscript"]);
  const parser = new Parser({
    onopentag(name) { if (skip.has(name)) hidden++; },
    onclosetag(name) {
      if (skip.has(name)) hidden--;
      if (!hidden && text && !text.endsWith("\n")) text += "\n";
    },
    ontext(words) { if (!hidden && text.length < 420) text += words.replace(/\s+/g," "); },
  });
  parser.end(contents({...copy,data:copy.data.slice(0,43688)}));
  return text.trim().slice(0,420);
}

/** Opening a card directly can use only what the current turn shows. */
export function questionFor(conversation: Conversation, presented: Map<string, Presentation>, request: string) {
  let latest: string | undefined;
  for (const entry of conversation.entries) {
    if (entry.kind === "user") latest = undefined;
    if (entry.kind !== "agent" || entry.turn !== conversation.turn?.id) continue;
    for (const part of entry.parts) {
      if (part.kind === "tool" && isPresent(part)) latest = presented.get(part.call)?.id;
      if (part.kind === "question") {
        if (part.request === request && part.outcome === "open") return latest;
        if (part.outcome !== "open") latest = undefined;
      }
    }
  }
}

/** Text after the file belongs to this sheet only until the next input or turn. */
export function closingFor(conversation: Conversation, presented: Map<string, Presentation>,
    notice: import("./notifications.svelte").PresentedNotice) {
  let turn: number | undefined;
  let words: string | undefined;
  const ended = notice.finishedAt;
  for (const entry of conversation.entries) {
    if (entry.kind === "user") {
      if (turn !== undefined || (ended && (conversation.messages[entry.message]?.at ?? 0) > ended)) return null;
      words = undefined;
    }
    if (entry.kind !== "agent") continue;
    if (turn !== undefined && entry.turn !== turn) return null;
    const began = conversation.turns[entry.turn]?.startedAt;
    if (ended && began != null && began > ended) return null;
    for (const part of entry.parts) {
      if (part.kind === "tool" && presented.get(part.call)?.id === notice.id) {
        turn = entry.turn;
        words = undefined;
      }
      if (part.kind === "text" && part.done && !part.gap && part.text.trim() &&
          (turn !== undefined || part.until >= (notice.row?.at ?? 0))) words = part.text;
    }
  }
  if (conversation.turn || conversation.waiting.length) return null;
  return words ?? notice.closing ?? "";
}
