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
/** Hosts without a harness call id need argument matching. */
export type ScrollArea = {left:number;right:number;start:number;end:number;up:boolean;down:boolean};
export type Presentation = { browser?: string; liveAt?: number; call?: string | null; id: string; caption: string | null; at: number; files: Presented[] };
export type Copy = { data: string; mime: string; digest: string; changed: boolean };
type Part = Copy & { snapshot?: string; start: number; total: number; unchanged?: boolean; large?: boolean };

export function title(row: Presentation, index = 0) {
  return row.caption?.trim() || row.files[index]?.name || "Presented file";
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

export function description({ files, browser }: Presentation) {
  if (browser) return "Page · " + browser;
  const name = kind(files[0]);
  if (files.length === 1) return name;
  if (name === "Audio" && files.every(f => kind(f) === name)) return files.length + " audio files";
  return files.length + " " + (files.every(f => kind(f) === name) ? (name === "PDF" ? name : name.toLowerCase()) + "s" : "files");
}

export function isPresent(call: ToolCall | null): call is ToolCall {
  return !!call && !call.parent && !call.error && call.done && !call.withdrawn &&
    call.answer?.choice !== "deny" && call.answer?.choice !== "cancel" &&
    !call.decisions?.some(decision => decision.outcome === "refused") &&
    (call.name === "mcp__chord__present" ||
      (call.name === "mcp__chord__browser_open" && callKey(call) === "browser"));
}

function callKey(call: ToolCall) {
  // Only a complete JSON value can stand in for missing or cut arguments.
  let value = call.inputTruncated || call.input == null ? call.inputText : call.input;
  if (typeof value === "string") {
    try { value = JSON.parse(value); }
    catch { return null; }
  }
  if (call.name === "mcp__chord__browser_open")
    return (value as {present?: unknown} | null)?.present === true ? "browser" : null;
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
    if (row.call) {
      exact.set(row.call, row);
      continue;
    }
    const key = row.browser ? "browser" : JSON.stringify([row.caption, row.files.map(file => file.name)]);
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
const LARGE = 4 * PART;
const PREVIEW_LIMIT = 1024 * 1024;
const fitsPreview = (copy: Copy) => copy.data.length <= Math.ceil(PREVIEW_LIMIT / 3) * 4;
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

// Older WebViews lack the native decoder. Fill a single buffer there
// without materializing an array of individual characters.
export function decode(data: string) {
  const native = Uint8Array as typeof Uint8Array & { fromBase64?(data: string): Uint8Array<ArrayBuffer> };
  if (native.fromBase64) return native.fromBase64(data);
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < bytes.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

export function contents(copy: Copy) {
  return new TextDecoder().decode(decode(copy.data));
}

const READ_TIMEOUT = 15_000;
export class Stalled extends Error {}

// A native call can outlive the view or its deadline. Only its timely
// answer can advance the transfer or update the saved copy.
async function within<T>(signal: AbortSignal, ms: number, call: (active: AbortSignal) => Promise<T>) {
  signal.throwIfAborted();
  const controller = new AbortController();
  const abort = () => controller.abort(signal.reason);
  signal.addEventListener("abort", abort);
  const timer = setTimeout(() => controller.abort(new Stalled()), ms);
  const stopped = new Promise<never>((_, reject) => {
    controller.signal.addEventListener("abort", () => reject(controller.signal.reason), { once: true });
  });
  try { return await Promise.race([call(controller.signal), stopped]); }
  finally {
    clearTimeout(timer);
    signal.removeEventListener("abort", abort);
  }
}

// A cancelled native request may still own the computer's transfer slot.
// Retry only an explicit busy refusal, within the same part deadline.
function readPart(signal: AbortSignal, request: () => Promise<Part>, cached?: Promise<Copy | null>) {
  return within(signal, READ_TIMEOUT, async active => {
    for (let delay = 100; ; delay = Math.min(1000, delay * 2)) {
      active.throwIfAborted();
      try {
        const response = request().then(part => ({ part }));
        if (!cached) return await response;
        const result = await Promise.race([response, cached.then(copy => copy && { copy })]);
        return result ?? await response;
      }
      catch (error) {
        if ((error as { message?: string })?.message !== "Another presentation is still transferring.") throw error;
        await new Promise(resolve => setTimeout(resolve, delay));
      }
    }
  });
}

// A new offset-zero request replaces the connection’s unfinished file.
// Serialize live reads, releasing the queue on cancellation or timeout.
const queues = new Map<string, Promise<void>>();
const players = new Map<string, Set<() => void>>();
async function serial<T>(machine: string, read: () => Promise<T>, interrupt?: () => void) {
  // A foreground request preempts even a stalled player. Its next
  // attempt joins the tail with the ranges it has already received.
  if (interrupt) {
    const waiting = players.get(machine) ?? new Set();
    waiting.add(interrupt);
    players.set(machine, waiting);
  } else {
    players.get(machine)?.forEach(stop => stop());
  }
  const result = (queues.get(machine) ?? Promise.resolve()).then(read);
  const tail = result.then(() => {}, () => {});
  queues.set(machine, tail);
  try { return await result; }
  finally {
    if (interrupt) players.get(machine)?.delete(interrupt);
    if (queues.get(machine) === tail) {
      queues.delete(machine);
      players.delete(machine);
    }
  }
}

type Progress = (received: number, total: number) => void;

type Prefix = {
  data: string;
  digest: string;
  mime: string;
  total: number;
  offset: number;
  // Keep gaps in 24 KiB units so a smaller retry can reuse large replies.
  ahead?: Map<number, string>;
  small?: boolean;
};

async function verified(data: string, digest: string) {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", decode(data)));
  return btoa(String.fromCharCode(...hash)).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "") === digest;
}

function checkData(part: Part, size: number) {
  if (typeof part.data !== "string" || part.data.length > size / 3 * 4 ||
      atob(part.data).length !== Math.min(size, part.total - part.start)) throw new Error("Invalid file part.");
}

// A snapshot belongs to one open. Reopening asks for the first gap and
// carries forward later ranges only after the computer confirms the digest.
async function ranges(signal: AbortSignal, first: Part, prefix: Prefix,
    request: (offset: number) => Promise<Part>, matching?: Promise<Copy | null>,
    resource?: ResourceRead, progress?: Progress): Promise<Copy | null> {
  const { total, mime, digest, changed, snapshot } = first;
  const size = first.large ? LARGE : PART;
  prefix.small = !first.large;
  const ahead = prefix.ahead ??= new Map();
  let received = prefix.offset;
  for (const start of ahead.keys()) received += Math.min(PART, total - start);
  function accept(part: Part) {
    for (let i = 0; i < size && part.start + i < total; i += PART) {
      const start = part.start + i;
      if (!ahead.has(start)) received += Math.min(PART, total - start);
      ahead.set(start, part.data.slice(i / 3 * 4, (i + PART) / 3 * 4));
    }
    while (ahead.has(prefix.offset)) {
      prefix.data += ahead.get(prefix.offset)!;
      ahead.delete(prefix.offset);
      prefix.offset = Math.min(total, prefix.offset + PART);
    }
    progress?.(received, total);
  }
  accept(first);
  if (resource && total > LARGE && !first.start && !resource.yieldToOthers()) {
    await within(signal, READ_TIMEOUT, () => new Promise(resolve => requestAnimationFrame(resolve)));
  }

  const controller = new AbortController();
  const stop = () => controller.abort(signal.reason);
  signal.throwIfAborted();
  signal.addEventListener("abort", stop);
  const fetch = async (offset: number) => {
    const start = performance.now();
    const result = await readPart(controller.signal, () => request(offset), matching);
    return { offset, elapsed: performance.now() - start, result };
  };
  const pending = new Map<number, ReturnType<typeof fetch>>();
  let next = prefix.offset;
  let limit = 2, best = Infinity, quick = 0;
  try {
    while (prefix.offset < total) {
      signal.throwIfAborted();
      if (total > LARGE && resource?.yieldToOthers()) return null;
      while (pending.size < limit && next < total) {
        if (next >= prefix.offset && !ahead.has(next)) pending.set(next, fetch(next));
        next += size;
      }
      const { offset, elapsed, result } = await Promise.race(pending.values());
      pending.delete(offset);
      signal.throwIfAborted();
      if ("copy" in result) return result.copy;
      const { part } = result;
      if (part.snapshot !== snapshot || part.start !== offset || part.total !== total || part.mime !== mime ||
          part.large !== first.large || part.changed !== changed || part.unchanged ||
          (part.digest !== undefined && part.digest !== digest)) throw new Error("Invalid file part.");
      checkData(part, size);
      accept(part);
      // Increase once per quick window. A queueing delay costs half a window.
      best = Math.min(best, elapsed);
      if (elapsed > best * 1.6 + 10) {
        limit = Math.max(2, Math.floor(limit / 2));
        quick = 0;
      } else if (++quick >= limit) {
        limit = Math.min(4, limit + 1);
        quick = 0;
      }
    }
    signal.throwIfAborted();
    if (!await verified(prefix.data, digest)) throw new Error("Invalid presented file.");
    return { data: prefix.data, digest, mime, changed };
  } finally {
    signal.removeEventListener("abort", stop);
    controller.abort();
  }
}

/** What of a file is here, in the unit of the whole. The first figure is as
    wide as the last, so nothing beside it moves while it counts. */
export function amountWords(received: number, total: number) {
  const mega = total >= 1_000_000;
  const figure = (bytes: number) => mega ? (bytes / 1_000_000).toFixed(1) : String(Math.max(1, Math.round(bytes / 1000)));
  const whole = figure(total);
  // Rounded down, as the last of it is still on its way.
  const part = received >= total ? whole
    : mega ? (Math.floor(received / 100_000) / 10).toFixed(1) : String(Math.floor(received / 1000));
  return `${part.padStart(whole.length, "\u2007")} of ${whole} ${mega ? "MB" : "KB"}`;
}

// Owned by one open file. Only complete copies enter the disk cache.
export type PageRead = { prefix?: Prefix };
export const pageTooLarge = "This page is too large for the phone.";
export const fileTooLarge = "This file is too large for the phone.";

// Owned by one opening. Only one player assembles a file at a time.
// Reserve in-flight replies until the native calls settle, even if the
// reader stops waiting for them. A cancellation cannot refund received bytes.
export class PlayerBudget {
  private remaining = 32 * 1024 * 1024;
  private held = new Map<number, number>();

  get smallParts() { return this.remaining < LARGE; }
  hold(id: number, bytes: number) { this.held.set(id, bytes); }
  release(id: number) { this.held.delete(id); }
  has(id: number) { return this.held.has(id); }

  check(total: number, missing: number) {
    if (total > MAX) throw new Error(fileTooLarge);
    let held = total;
    for (const size of this.held.values()) held += size;
    if (held > 16 * 1024 * 1024 || missing > this.remaining) throw new Error(pageTooLarge);
  }

  async part(limit: number, request: () => Promise<Part>) {
    if (this.remaining < limit) throw new Error(pageTooLarge);
    const reserved = limit;
    this.remaining -= reserved;
    let received = 0;
    try {
      const part = await request();
      const data = part.data;
      received = data.length / 4 * 3 - (data.endsWith("==") ? 2 : data.endsWith("=") ? 1 : 0);
      if (part.total > MAX) throw new Error(fileTooLarge);
      if (received > reserved) throw new Error(pageTooLarge);
      return part;
    } finally {
      this.remaining += reserved - received;
    }
  }
}

export type ResourceRead = PageRead & {
  yieldToOthers: () => boolean;
  player?: { budget: PlayerBudget; interrupt: () => void };
};

export class Files {
  readonly viewing = writable(false);
  private previews = new Map<string, Copy & { reduced?: boolean }>();
  previewOf(id: string, index: number) {
    return this.previews.get(JSON.stringify([id, index, null]));
  }

  private remember(key: string, value: Copy & { reduced?: boolean }) {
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

  private browserQueue = Promise.resolve();
  browser(params: Record<string, unknown>) {
    const next = this.browserQueue.then(() => this.readBrowser(params));
    this.browserQueue = next.then(() => {}, () => {});
    return next;
  }

  private readBrowser(params: Record<string, unknown>) {
    return this.phone.conversationCall<
      { state: "frame"; jpeg: string; top: number; tall: boolean; direct: boolean; bottom: boolean; address: string; more?: boolean; details?: {title:string;paused:boolean;leader:boolean;areas:ScrollArea[]} } |
      { state: "part"; jpeg:string; more:boolean } |
      { state: "waiting" | "stalled" | "closed" | "elsewhere" | "large" }
    >(this.machine, this.token, "phone_browser", params);
  }

  onResume(resume: () => void) {
    const visible = () => { if (!document.hidden) resume(); };
    document.addEventListener("visibilitychange", visible);
    const stop = this.phone.onForeground?.(visible);
    return () => {
      document.removeEventListener("visibilitychange", visible);
      void stop?.then(remove => remove());
    };
  }

  async open(id: string, file: Presented, online: boolean, signal: AbortSignal,
    show: (copy: Copy, placeholder?: boolean) => void, preview: boolean | "reduced" = false, path?: string, smallParts = false,
    readState: PageRead | ResourceRead = {}, progress?: Progress) {
    const { phone, machine, token } = this;
    const resource = "yieldToOthers" in readState ? readState : undefined;
    const player = resource?.player;
    const key = JSON.stringify([id, file.index, path]);
    const cached = player ? undefined : this.previews.get(key);
    // A reduced page must never run in the viewer or validate a full read.
    const memory = !preview && cached?.reduced ? undefined : cached;
    const page = file.kind === "page" && !path;
    const pagePreview = preview && page;
    const still = file.kind === "image" && !path;
    if (memory && preview && (!page || fitsPreview(memory))) {
      this.remember(key, memory);
      show(memory);
      return;
    }
    if (memory && online && !preview) show(memory, still);
    // A slow cache lookup can still spare the remaining parts once the
    // computer supplies the digest. A late result never paints on its own.
    const cache: { copy?: Copy | null } = {};
    const lookup = player || !phone.presentedCache || (preview && still && online) ? null
      : phone.presentedCache(machine, token, key, !!preview).catch(() => null).then(value => cache.copy = value);
    const saved = lookup && await within(signal, online ? 500 : READ_TIMEOUT, () => lookup).catch(() => null);
    signal.throwIfAborted();
    if (saved && (!pagePreview || fitsPreview(saved))) {
      if (preview || (page && fitsPreview(saved))) this.remember(key, saved);
      show(saved);
      if (preview) return;
    }
    if (!online || (preview && !page && !still && file.size > PREVIEW_LIMIT)) return;
    if ((still || page) && !preview && !cached && !saved && file.size > (smallParts ? PART : LARGE)
        && !/\.svg$/i.test(file.name ?? "")) {
      // The card may only have fetched the first two files.
      try {
        await this.open(id, file, online, signal, value => show(value, true), "reduced");
      } catch (error) {
        signal.throwIfAborted();
        if (error instanceof Stalled) throw error;
        // Some formats can only be opened at full size.
      }
    }
    let reduced = pagePreview;
    const state = resource ?? (!path && !preview ? readState : undefined);
    const read = () => serial(machine, async () => {
      const request = (params: Record<string, unknown>, limit: number) => {
        const fetch = () => phone.conversationCall<Part>(machine, token, "phone_presented_file", params);
        return player ? player.budget.part(limit, fetch) : fetch();
      };
      let first: Part | undefined;
      let matching: Promise<Copy | null> | undefined;
      if (state?.prefix && state.prefix.offset >= state.prefix.total) state.prefix = undefined;
      let resume = state?.prefix;
      let prefix = resume;
      let data = resume?.data ?? "";
      let offset = resume?.offset ?? 0;
      let canPause = true;
      // A prefix from a small-part host may not end at a large-part boundary.
      const small = smallParts || player?.budget.smallParts || offset % LARGE !== 0 || resume?.small === true;
      for (;;) {
        signal.throwIfAborted();
        const singlePart = reduced || (preview && still);
        const known = singlePart ? undefined : cache.copy ?? (still || pagePreview ? undefined : memory);
        const result = await readPart(signal, () => request({
          id, index: file.index, path, offset, ...(small ? { smallParts: true } : {}),
          ...(singlePart ? { preview: true } : {}), knownDigest: resume?.digest ?? (offset === 0 ? known?.digest : undefined),
        }, first ? Math.min(first.large ? LARGE : PART, first.total - offset) : small ? PART : LARGE), matching).catch(error => {
          // Image-only hosts refuse page previews. A card reads a small page whole.
          if (reduced && preview !== "reduced" && file.size <= PREVIEW_LIMIT && error?.message === "This file is not available to the phone.") {
            reduced = false;
            return null;
          }
          // Older hosts refuse a digest at a nonzero offset.
          if (resume && error?.message === "This file is not available to the phone.") return null;
          throw error;
        });
        signal.throwIfAborted();
        if (!result) {
          if (state) state.prefix = undefined;
          prefix = undefined;
          canPause = false;
          resume = undefined;
          offset = 0;
          data = "";
          continue;
        }
        if ("copy" in result) return result.copy;
        const { part } = result;
        if (resume) {
          if (part.start === 0) {
            if (state) state.prefix = undefined;
            prefix = undefined;
            canPause = part.digest !== resume.digest;
            offset = 0;
            data = "";
          } else if (part.digest !== resume.digest || part.mime !== resume.mime || part.total !== resume.total) {
            throw new Error("Invalid resumed file.");
          }
          resume = undefined;
        }
        first ??= part;
        const size = part.large === true ? LARGE : PART;
        const mime = part.mime;

        const valid = player ? path && file.kind === "page" && /^(video\/(mp4|webm|quicktime|ogg)|audio\/(mpeg|mp4|wav|ogg|flac))$/.test(mime)
          : path ? image.test(mime) || (file.kind === "page" && /^(text\/css|font\/(woff2?|ttf|otf))$/.test(mime))
          : file.kind === "page" ? mime === "text/html"
          : file.kind === "image" ? image.test(mime)
          : file.kind === "document" ? mime === "text/markdown" : file.kind === "diagram" && mime === "text/vnd.mermaid";
        if (!valid || part.large !== first.large || (singlePart && (part.large || part.total > PART)) ||
            (pagePreview && part.total > PREVIEW_LIMIT) ||
            part.start !== offset || !Number.isInteger(part.total) || part.total < offset ||
            part.total > MAX || part.total !== first.total || mime !== first.mime ||
            typeof first.digest !== "string" || !first.digest || typeof part.changed !== "boolean") {
          throw new Error("Invalid presented file.");
        }
        if (part.unchanged && !offset && known && known.digest === part.digest) return { ...known, changed: part.changed };
        checkData(part, size);
        if (player && part === first) {
          let missing = Math.max(0, part.total - offset - size);
          for (const start of prefix?.ahead?.keys() ?? []) {
            if (start >= offset + size) missing -= Math.min(PART, part.total - start);
          }
          player.budget.check(part.total, missing);
        }
        if (!offset && lookup && !pagePreview) {
          const match = (value: Copy | null) => value?.digest === part.digest && value.mime === mime
            ? { data: value.data, digest: part.digest, mime, changed: part.changed } : null;
          if (cache.copy === undefined) matching = lookup.then(match);
          else {
            const hit = match(cache.copy);
            if (hit) return hit;
          }
        }
        if (typeof part.snapshot === "string" && part.snapshot && part === first && !singlePart) {
          const saved = prefix ?? { data, offset, digest: part.digest, mime, total: part.total };
          if (state) state.prefix = saved;
          return ranges(signal, part, saved, start => request({
            id, index: file.index, path, offset: start, snapshot: part.snapshot,
            ...(part.large ? {} : { smallParts: true }),
          }, Math.min(size, part.total - start)), matching, canPause ? resource : undefined, progress);
        }
        data += part.data;
        progress?.(Math.min(offset + size, part.total), part.total);
        offset += size;
        if (offset >= part.total) {
          if (player && !await verified(data, first.digest)) throw new Error("Invalid presented file.");
          return { mime, data, digest: first.digest, changed: first.changed };
        }
        if (resource) {
          resource.prefix = { data, digest: first.digest, mime, total: part.total, offset };
          if (canPause && part.total > LARGE) {
            // Let sibling requests posted by the same frame reach the queue.
            if (part.start === 0 && !resource.yieldToOthers()) {
              await within(signal, READ_TIMEOUT, () => new Promise(resolve => requestAnimationFrame(resolve)));
            }
            if (resource.yieldToOthers()) return null;
          }
        }
      }
    }, player?.interrupt);
    const copy = await read().catch(error => {
      signal.throwIfAborted();
      if (path || !state?.prefix || state.prefix.offset >= state.prefix.total ||
          !(error instanceof Stalled || error?.message === "This transfer expired. Open the file again." ||
            (error?.message && !error.refused && !(error instanceof Error)))) throw error;
      return read();
    });
    signal.throwIfAborted();
    if (!copy) return;
    if (state) state.prefix = undefined;
    if (!pagePreview && cache.copy?.digest === copy.digest && cache.copy.changed === copy.changed) {
      if (!saved) show(copy);
      return;
    }
    if (preview) this.remember(key, reduced ? { ...copy, reduced } : copy);
    else if (!path && !still && (page ? fitsPreview(copy) : memory)) this.remember(key, copy);
    show(copy);
    if (!preview && !player) void phone.presentedCache?.(machine, token, key, false, copy).catch(() => {});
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
