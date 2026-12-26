import type { Conversation, ToolCall } from "$lib/conversation.svelte";
import type { Phone } from "./phone";

export type Presented = {
  index: number;
  name: string | null;
  size: number;
  kind: "image" | "document" | "diagram" | "page" | "unsupported";
};
export type Presentation = { id: string; caption: string | null; at: number; files: Presented[] };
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

export function isPresent(call: ToolCall | null) {
  return call && !call.parent && !call.error && call.done &&
    ["mcp__chord__present", "chord.present", "present"].includes(call.name);
}

/** History redacts arguments. Both lists retain their newest end, even
    when the first turns of a conversation haven't been read yet. */
export function cards(conversation: Conversation, rows: Presentation[]) {
  const pairs = new Map<string, Presentation>();
  if (!rows.length) return pairs;
  let i = rows.length;
  for (const entry of conversation.entries.slice().reverse()) {
    if (entry.kind !== "agent") continue;
    for (const part of entry.parts.slice().reverse()) {
      if (!i) return pairs;
      if (part.kind === "tool" && isPresent(part)) pairs.set(part.call, rows[--i]);
    }
  }
  return pairs;
}

const PART = 24 * 1024;
const MAX = 8 * 1024 * 1024;
const image = /^image\/(png|jpeg|gif|webp|svg\+xml|bmp)$/;
export function dataUrl(copy: Copy) {
  return `data:${copy.mime};base64,${copy.data}`;
}
export function contents(copy: Copy) {
  return new TextDecoder().decode(Uint8Array.from(atob(copy.data), c => c.charCodeAt(0)));
}

// The host keeps one unfinished file per connection. Skip queued reads
// after navigation, but finish a started transfer to release its slot.
const queues = new Map<string, Promise<void>>();
async function serial<T>(machine: string, read: () => Promise<T>) {
  const result = (queues.get(machine) ?? Promise.resolve()).then(read);
  const tail = result.then(() => {}, () => {});
  queues.set(machine, tail);
  try { return await result; }
  finally { if (queues.get(machine) === tail) queues.delete(machine); }
}

export class Files {
  constructor(private phone: Phone, private machine: string, private token: string) {}

  async open(id: string, file: Presented, online: boolean, signal: AbortSignal,
    show: (copy: Copy) => void, preview = false, path?: string) {
    const { phone, machine, token } = this;
    const key = JSON.stringify([id, file.index, path]);
    const saved = await phone.presentedCache?.(machine, token, key, preview).catch(() => null);
    signal.throwIfAborted();
    if (saved) show(saved);
    if (!online || (preview && (saved || file.size > 1024 * 1024))) return;
    const copy = await serial(machine, async () => {
      signal.throwIfAborted();
      let first: Part | undefined;
      let data = "";
      for (let offset = 0; ; offset += PART) {
        const part: Part = await phone.conversationCall(machine, token, "phone_presented_file", {
          id, index: file.index, path, offset, knownDigest: offset === 0 ? saved?.digest : undefined,
        });
        first ??= part;
        const mime = part.mime;
        const valid = path || file.kind === "image" ? image.test(mime)
          : file.kind === "document" ? mime === "text/markdown" : file.kind === "diagram" && mime === "text/vnd.mermaid";
        if (!valid || part.start !== offset || !Number.isInteger(part.total) || part.total < offset ||
            part.total > MAX || part.total !== first.total || mime !== first.mime ||
            typeof first.digest !== "string" || !first.digest || typeof part.changed !== "boolean") {
          throw new Error("Invalid presented file.");
        }
        if (part.unchanged && !offset && saved && saved.digest === part.digest) return { ...saved, changed: part.changed };
        if (typeof part.data !== "string" || part.data.length > 32768 ||
            atob(part.data).length !== Math.min(PART, part.total - offset)) throw new Error("Invalid file part.");
        data += part.data;
        if (offset + PART >= part.total) return { mime, data, digest: first.digest, changed: first.changed };
      }
    });
    signal.throwIfAborted();
    if (saved?.digest === copy.digest && saved.changed === copy.changed) return;
    show(copy);
    if (!preview) void phone.presentedCache?.(machine, token, key, false, copy).catch(() => {});
  }
}
