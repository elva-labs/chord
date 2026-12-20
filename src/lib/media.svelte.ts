/**
 * Media the agent presented: images, PDFs, documents, pages and diagrams, kept per session
 * as one item per set of files and opened in the changes pane's viewer,
 * every file of the set down the page. Presenting the same files again
 * brings the item to the top with the new caption and shows the files as
 * they are now, so a document worked on over many turns is one row.
 *
 * The agent's request names files and where the agent runs; the session on
 * that directory, in the project it is under, is the one the files belong
 * to, or the project itself when no session is. The list names files on
 * disk and shows them as they are now, and it survives a restart the way
 * session names do. A file outside the project's own checkout also has a
 * copy kept for it, which is shown only once the file is gone; a copy lasts
 * as long as its row. A file known to be gone with no copy left comes off
 * its row, and a row left with no file goes. A session that goes on from its notes under
 * a new conversation keeps listing what its earlier conversations
 * presented.
 */

import { linkOf } from "$lib/integrated.svelte";
import type { Conversation } from "$lib/conversation.svelte";
import { quickChats } from "$lib/quickChats.svelte";
import { core, type Media, type PresentRequest } from "$lib/core";
import { hostOf } from "$lib/remotePath";
import { ensureSessionStore, sessionStoreReady } from "$lib/sessionStore";
import { wholeLineageOf } from "$lib/goingOn.svelte";
import { forProject, sessions } from "$lib/sessions.svelte";
import { held, projectFor, relativeTo, sessionFor } from "$lib/show.svelte";
import { activate, workspace } from "$lib/workspace.svelte";
import { closeViewer, files as viewer, showMedia } from "$lib/files.svelte";
import { drawDocument, IMAGE_BYTES, type ProjectImage } from "$lib/markdown";

export interface MediaItem {
  id: string;
  /** The conversation entry that held this presentation. */
  after?: string;
  /** The agent's session id, which is the same after a restart, or
      `project:<path>` when no session with an id was found. */
  owner: string;
  project: string;
  /** The presenting session keeps its token across conversation ids.
      Older rows may only have an owner. */
  token?: string;
  files: string[];
  caption: string | null;
  /** Seconds since the epoch, of the latest call for these files. */
  at: number;
  /** The copy kept of a file, by the file's path, on the same machine.
      Files of the project's own checkout have none. */
  copies?: Record<string, string>;
  /** Files of the call that came off the row, being gone with no copy. */
  dropped?: string[];
}

/** The core's words for a file that is not there. */
const GONE = "this file is gone";

const KEY = "chord.media";
/** The most items kept in all. A session's media is never dropped for
    its own count; past this, the oldest items of conversations no open
    session lists go first. */
const KEEP = 1000;

export const media = $state({
  items: [] as MediaItem[],
  /** How many calls each item has had since the window opened, by its
      id: what draws a page again when it is presented again, however
      soon. Not kept across a restart. */
  calls: {} as Record<string, number>,
  /** Counts what asks for the rows to be looked at again: a read that
      found a file gone, or copies that have arrived. */
  missed: 0,
});

let loaded = false;

export function loadMedia() {
  loaded = true;
  try {
    const raw = localStorage.getItem(KEY);
    const parsed: unknown = raw === null ? [] : JSON.parse(raw);
    media.items = Array.isArray(parsed)
      ? parsed.filter(
          (item): item is MediaItem =>
            item !== null &&
            typeof item === "object" &&
            typeof (item as MediaItem).id === "string" &&
            Array.isArray((item as MediaItem).files),
        )
      : [];
  } catch {
    media.items = [];
  }
}

function save() {
  try {
    localStorage.setItem(KEY, JSON.stringify(media.items));
    return true;
  } catch {
    return false;
  }
}

/** Repair each machine once, after its bindings arrive. A failed scan or
    write leaves the machine eligible for another try on the next launch. */
export async function repairMedia() {
  const machines = new Map<string | null, string>();
  for (const item of media.items) {
    if (item.token === undefined && typeof item.project === "string")
      machines.set(hostOf(item.project), item.project);
  }
  await Promise.all([...machines].map(async ([host, project]) => {
    const key = `chord.mediaTokens:${host ?? "local"}`;
    try {
      if (localStorage.getItem(key) === "1") return;
      if (!sessionStoreReady(host)) await ensureSessionStore(project);
      if (!sessionStoreReady(host)) return;
      const tokens = await core().usageTokens(project);
      let changed = false;
      for (const item of media.items) {
        if (item.token !== undefined || hostOf(item.project) !== host) continue;
        const token = tokens[item.owner];
        if (typeof token !== "string" || !token || sessions.quarantined.includes(item.owner)) continue;
        const binding = sessions.tokens[item.owner];
        if (binding !== undefined && binding.token !== token) continue;
        item.token = token;
        changed = true;
      }
      if (!changed || save()) localStorage.setItem(key, "1");
    } catch {
      // The machine may be offline or running a core without usage tokens.
    }
  }));
}

/** The session the request is for, by its agent's id: the running one
    whose token the request names, anywhere in the window; else the project
    itself. A session whose id is not known yet cannot own
    anything, since the id is what the list is kept by. */
export function ownerFor(request: PresentRequest, project: string): string {
  return sessionFor(request)?.id ?? `project:${project}`;
}

/** The same files, in any order: the same item, whichever way the agent
    listed them this time. */
function sameFiles(a: string[], b: string[]): boolean {
  if (a.length !== b.length) return false;
  const sorted = [...b].sort();
  return [...a].sort().every((file, i) => file === sorted[i]);
}

/** One string for a set of files, the same in any order. */
function filesKey(files: string[]): string {
  return JSON.stringify([...files].sort());
}

/** The files of the call a row is for, those off the row included. */
function calledWith(item: MediaItem): string[] {
  return [...item.files, ...(item.dropped ?? [])];
}

/** The owners whose media a session lists: the conversations it went on
    from and itself, or the project's own alone. */
function ownersOf(owner: string): Set<string> {
  return new Set(owner.startsWith("project:") ? [owner] : wholeLineageOf(owner));
}

/** Older presentations can still have a session binding in the core. */
function tokenOf(item: MediaItem): string | undefined {
  if (item.token !== undefined) return item.token;
  const kept = sessions.tokens[item.owner];
  if (kept?.project === item.project && !sessions.quarantined.includes(item.owner)) return kept.token;
  return undefined;
}

/** The items for a session, newest first, and the project's own when it
    is asked for. A session lists the media of every conversation it went
    on from as well as its own, and what it presented before its id was
    known; a set of files presented in more than one
    of them is listed once, as its latest call has it. */
export function itemsFor(owner: string, token: string | null = null): MediaItem[] {
  const line = ownersOf(owner);
  const listed: MediaItem[] = [];
  const seen = new Set<string>();
  for (const item of [...media.items].reverse()) {
    if (!line.has(item.owner) && (token === null || tokenOf(item) !== token)) continue;
    const key = filesKey(calledWith(item));
    if (seen.has(key)) continue;
    seen.add(key);
    listed.push(item);
  }
  return listed;
}

/** The turn that presented an item, including media kept before entry anchors. */
export function presentationTurn(item: MediaItem, conversation: Conversation): number | null {
  const anchored = conversation.entries.find(entry => entry.key === item.after);
  if (anchored?.kind === "agent") return anchored.turn;
  const turns = Object.values(conversation.turns).filter(turn => turn.startedAt !== null && turn.startedAt <= item.at * 1000 + 999);
  return turns.sort((a, b) => (b.startedAt ?? 0) - (a.startedAt ?? 0))[0]?.id ?? null;
}

/** What the changes pane lists: the active session's, or with none the
    project's own. */
export function listed(): MediaItem[] {
  const project = workspace.active;
  if (project === null) return [];
  const active = forProject(project).find(
    (session) => session.key === sessions.active,
  );
  if (active !== undefined && active.id !== null) return itemsFor(active.id, active.token);
  return itemsFor(`project:${project}`);
}

/** The agent presented files: kept on the session, and opened, now or
    when the user switches to the session. */
export function presented(request: PresentRequest, now = Date.now()) {
  if (!loaded) loadMedia();
  const project = projectFor({
    ...request,
    path: request.files[0] ?? request.cwd,
    from: 1,
    to: 1,
    note: null,
  });
  if (project === null) return;
  const owner = ownerFor(request, project);
  const caller = sessionFor(request);
  const token = caller?.token;
  // A row is reused only under the same owner: an earlier conversation's
  // item stays where it is for the other sessions that went on from it.
  const again = media.items.find(
    (candidate) =>
      candidate.owner === owner &&
      (sameFiles(candidate.files, request.files) ||
        sameFiles(calledWith(candidate), request.files)),
  );
  const carried = again?.copies;
  const conversation = caller === null ? null : linkOf(caller.key)?.conversation;
  const anchor = conversation?.entries.findLast(entry => entry.kind === "agent" && (conversation.current === null || entry.turn === conversation.current));
  const item: MediaItem = {
    ...(carried === undefined ? {} : { copies: { ...carried } }),
    id:
      again?.id ??
      `${now.toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
    owner,
    ...(anchor === undefined ? {} : { after: anchor.key }),
    project,
    ...(token === undefined ? {} : { token }),
    files: request.files,
    caption: request.caption,
    at: Math.floor(now / 1000),
  };
  if (again !== undefined) {
    media.items = media.items.filter((candidate) => candidate !== again);
  }
  media.items.push(item);
  media.calls[item.id] = (media.calls[item.id] ?? 0) + 1;
  trim();
  save();
  void keepCopies(item.id, request.files, project);
  const open = () => {
    if (workspace.active !== project) activate(project);
    showMedia(item);
  };
  if (quickChats.open && caller?.key === quickChats.key) return;
  if (held(request, open)) return;
  open();
}

/** Keeps the list under `KEEP`: the oldest items go, those of
    conversations an open session lists last of all, never one of them. */
function trim() {
  let extra = media.items.length - KEEP;
  if (extra <= 0) return;
  const open = new Set<string>();
  for (const session of sessions.all)
    if (session.id !== null) for (const id of wholeLineageOf(session.id)) open.add(id);
  const tokens = new Set(sessions.all.map((session) => session.token));
  const drop = new Set<string>();
  for (const item of media.items) {
    if (extra === 0) break;
    const token = tokenOf(item);
    if (open.has(item.owner) || (token !== undefined && tokens.has(token))) continue;
    drop.add(item.id);
    extra -= 1;
  }
  for (const item of media.items) if (drop.has(item.id)) forget(Object.values(item.copies ?? {}));
  media.items = media.items.filter((item) => !drop.has(item.id));
}

/** The latest call whose copies are still being made, by the row's id. */
const keeping = new Map<string, number>();

/** Has the core copy those of a row's files that are outside the project's
    own checkout. A file it made no copy of keeps the one it had. */
async function keepCopies(id: string, files: string[], project: string) {
  const call = media.calls[id];
  keeping.set(id, call);
  let kept: (string | null)[];
  try {
    kept = await core().keepMedia(files, project);
  } catch {
    // A machine whose core keeps no copies: the files are shown live.
    return;
  } finally {
    if (keeping.get(id) === call) {
      keeping.delete(id);
      media.missed += 1;
    }
  }
  const made = kept.filter((copy): copy is string => copy !== null);
  const item = media.items.find((candidate) => candidate.id === id);
  // A later call for these files, or the row's removal, leaves these
  // copies with no row to belong to.
  if (item === undefined || media.calls[id] !== call) {
    forget(made);
    return;
  }
  if (made.length === 0) return;
  const copies = { ...item.copies };
  const replaced: string[] = [];
  files.forEach((file, i) => {
    const copy = kept[i];
    if (copy === null || copy === undefined) return;
    if (copies[file] !== undefined) replaced.push(copies[file]);
    copies[file] = copy;
  });
  item.copies = copies;
  save();
  forget(replaced);
}

/** Removes copies no row holds any longer. */
function forget(copies: string[]) {
  if (copies.length === 0) return;
  void core()
    .forgetMedia(copies)
    .catch(() => {});
}

/** What one of a row's files could be shown from. */
function placesOf(item: MediaItem, file: string): string[] {
  const copy = item.copies?.[file];
  return copy === undefined ? [file] : [file, copy];
}

/** Which of each row's files are gone with no copy left, by the row's id,
    for the rows that have any. A row on a machine that cannot be asked has
    none. */
async function goneFiles(rows: MediaItem[]): Promise<Map<string, string[]>> {
  // One question for each project, so each goes to a single machine.
  const asked = new Map<string, Set<string>>();
  const held = rows.map((row) => ({
    id: row.id,
    project: row.project,
    files: row.files.map((file) => ({ file, places: placesOf(row, file) })),
  }));
  for (const row of held) {
    const paths = asked.get(row.project) ?? new Set<string>();
    for (const { places } of row.files) for (const path of places) paths.add(path);
    asked.set(row.project, paths);
  }
  const missing = new Map<string, Set<string>>();
  await Promise.all(
    [...asked].map(async ([project, paths]) => {
      const list = [...paths];
      try {
        const answers = await core().mediaGone(list);
        missing.set(project, new Set(list.filter((_, i) => answers[i] === true)));
      } catch {
        // Not known: the rows stay as they are.
      }
    }),
  );
  const gone = new Map<string, string[]>();
  for (const row of held) {
    const away = missing.get(row.project);
    const files = row.files
      .filter(({ places }) => places.every((path) => away?.has(path)))
      .map(({ file }) => file);
    if (files.length > 0) gone.set(row.id, files);
  }
  return gone;
}

/** How long after files are found gone they are asked about once more, so
    one being written anew stays. */
export const SETTLE = 2000;

/** The rows waiting to be asked about once more, by id. */
const doubted = new Set<string>();

/** Looks for files that are gone with no copy left among these rows, and
    the rows of other conversations for the same files. What is still gone
    after `SETTLE` comes off its row, and a row left with no file goes. */
export async function lookForGone(items: MediaItem[]) {
  const wanted = new Set(items.map((item) => filesKey(calledWith(item))));
  const rows = media.items.filter(
    (row) =>
      wanted.has(filesKey(calledWith(row))) && !doubted.has(row.id) && !keeping.has(row.id),
  );
  const found = await goneFiles(rows);
  const suspects = rows.filter((row) => found.has(row.id) && !doubted.has(row.id));
  if (suspects.length === 0) return;
  const calls = new Map(suspects.map((row) => [row.id, media.calls[row.id]]));
  for (const row of suspects) doubted.add(row.id);
  // A row presented again in the meantime is left for the next look.
  const unchanged = (row: MediaItem) =>
    media.calls[row.id] === calls.get(row.id) && !keeping.has(row.id);
  let overtaken = false;
  try {
    await new Promise((done) => setTimeout(done, SETTLE));
    const now = media.items.filter((row) => calls.has(row.id) && unchanged(row));
    const still = await goneFiles(now);
    let changed = false;
    for (const row of now) {
      const files = still.get(row.id)?.filter((file) => found.get(row.id)?.includes(file));
      if (files === undefined || files.length === 0 || !unchanged(row)) continue;
      drop(row.id, files);
      changed = true;
    }
    if (changed) save();
    overtaken = media.items.some((row) => calls.has(row.id) && !unchanged(row));
  } finally {
    for (const row of suspects) doubted.delete(row.id);
    if (overtaken) media.missed += 1;
  }
}

/** Takes files off a row, and their copies. A row left with no file goes. */
function drop(id: string, files: string[]) {
  const at = media.items.findIndex((row) => row.id === id);
  if (at === -1) return;
  const row = media.items[at];
  const copies = Object.entries(row.copies ?? {});
  forget(copies.filter(([file]) => files.includes(file)).map(([, copy]) => copy));
  const left = row.files.filter((file) => !files.includes(file));
  if (left.length === 0) {
    media.items.splice(at, 1);
    delete media.calls[id];
    return;
  }
  // A new row in its place: the viewer keeps the one it opened, and says
  // which of its files are gone.
  media.items[at] = {
    ...row,
    files: left,
    copies: Object.fromEntries(copies.filter(([file]) => !files.includes(file))),
    dropped: [...(row.dropped ?? []), ...files],
  };
}

/** A call from the list, opened in the viewer again. */
export function openItem(item: MediaItem) {
  showMedia(item);
}

/** What the viewer shows for a file: an image or a PDF as a data URL, a
    Markdown document rendered to HTML, or the reason it cannot be shown. */
export type Loaded =
  | { mime: string; url: string }
  /** A document, and the addresses on the web of the images it holds
      back, in the order it names them. */
  | { mime: string; html: string; held: string[] }
  /** An HTML page, shown in a frame of its own. */
  | { mime: string; page: string }
  /** A Mermaid diagram's source, drawn in the window. */
  | { mime: string; diagram: string }
  /** The file is not there, and no copy of it is. */
  | { gone: true }
  | { error: string };


/** The bytes a base64 `data:` address holds, as a blob of its type. */
export function blobOf(address: string): Blob {
  const comma = address.indexOf(",");
  const type = address.slice("data:".length, comma).replace(/;base64$/, "");
  const bytes = Uint8Array.from(atob(address.slice(comma + 1)), (char) => char.charCodeAt(0));
  return new Blob([bytes], { type });
}

function decode(base64: string): string {
  const bytes = Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

/** How many of the images a document names in its project are read for
    it at most; past that, an image shows as its text. With the bytes
    `IMAGE_BYTES` allows, which are drawn turns on the document and its
    files alone, never on the order their reads land in. */
const IMAGES_READ = 64;

/** The file an address relative to a document names: without a query or
    a fragment, and its escapes decoded. */
function named(address: string): string {
  const path = address.replace(/[?#][\s\S]*$/, "");
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

/** How many bytes of images fetched from the web are kept for drawing a
    document again; past that, the oldest go. */
const WEB_KEPT = 32 * 1024 * 1024;

/** Images fetched from the web, as `data:` addresses by the address they
    were fetched from, oldest first, with their size. */
const webKept = new Map<string, { src: string; size: number }>();
let webKeptBytes = 0;

/** The images at `addresses` on the web, fetched by the core, four at a
    time, as `data:` addresses by the address. One kept from before is not
    fetched again. One that could not be fetched, or is not an image, is
    left out, and so is any not begun once `stale` says the document is no
    longer wanted. */
async function fetchWebImages(
  addresses: string[],
  stale: () => boolean,
): Promise<Map<string, string>> {
  const fetched = new Map<string, string>();
  const queue = addresses.slice(0, IMAGES_READ);
  const fetcher = async () => {
    for (let address = queue.shift(); address !== undefined && !stale(); address = queue.shift()) {
      const kept = webKept.get(address);
      if (kept !== undefined) {
        webKept.delete(address);
        webKept.set(address, kept);
        fetched.set(address, kept.src);
        continue;
      }
      try {
        const found = await core().fetchWebImage(address);
        if (!found.mime.startsWith("image/")) continue;
        const src = `data:${found.mime};base64,${found.data}`;
        fetched.set(address, src);
        webKept.set(address, { src, size: found.size });
        webKeptBytes += found.size;
        for (const [old, { size }] of webKept) {
          if (webKeptBytes <= WEB_KEPT || old === address) break;
          webKept.delete(old);
          webKeptBytes -= size;
        }
      } catch {
        // Not fetched: it shows as its text.
      }
    }
  };
  await Promise.all(Array.from({ length: 4 }, fetcher));
  return fetched;
}

/** The images a document at `at` in the project at `root` names by
    `addresses`, in the order it first names them, read where the project
    is, four at a time, by those addresses. One the document may not draw
    is left out. No read is begun once those read come to more than
    `IMAGE_BYTES`: the document names each of them before any address not
    yet begun, and `image` counts them as it draws them, so it can draw
    none named after them. Nor is one begun once `stale` says the document
    is no longer wanted. */
async function readImages(
  root: string,
  at: string,
  addresses: string[],
  stale: () => boolean,
): Promise<Map<string, ProjectImage>> {
  const read = new Map<string, ProjectImage>();
  const queue = addresses.slice(0, IMAGES_READ);
  let bytes = 0;
  const reader = async () => {
    for (
      let address = queue.shift();
      address !== undefined && bytes <= IMAGE_BYTES && !stale();
      address = queue.shift()
    ) {
      try {
        const found = await core().readDocumentImage(root, at, named(address));
        if (!found.mime.startsWith("image/")) continue;
        bytes += found.size;
        read.set(address, { src: `data:${found.mime};base64,${found.data}`, size: found.size });
      } catch {
        // Not an image the document may draw: it shows as its text.
      }
    }
  };
  await Promise.all(Array.from({ length: 4 }, reader));
  return read;
}

/** A file read for the viewer. A Markdown document in the project at
    `root` draws the images it names by a path relative to itself from the
    project, and stops reading them once `stale` says the file is no
    longer wanted; one outside it, or with no project, draws only those
    written in it. An image from the web is drawn only when `allowed`
    holds its address. When the file is gone, the `copy` kept of it is
    read in its place. */
export async function load(
  path: string,
  root: string | null = null,
  stale: () => boolean = () => false,
  copy: string | null = null,
  allowed: ReadonlySet<string> = new Set(),
): Promise<Loaded & { from?: string }> {
  const found = await loadAt(path, root, stale, allowed);
  if (!("gone" in found)) return found;
  if (copy !== null) {
    const kept = await loadAt(copy, null, stale, allowed);
    if (!("gone" in kept)) return { ...kept, from: copy };
  }
  media.missed += 1;
  return found;
}

async function loadAt(
  path: string,
  root: string | null,
  stale: () => boolean,
  allowed: ReadonlySet<string>,
): Promise<Loaded> {
  try {
    const found: Media = await core().readMedia(path);
    if (found.mime === "text/markdown") {
      const markdown = decode(found.data);
      const first = drawDocument(markdown, new Map(), allowed);
      const at = root === null ? null : relativeTo(path, root);
      const [images, web] = await Promise.all([
        root === null || !at || first.wanted.length === 0
          ? new Map<string, ProjectImage>()
          : readImages(root, at, first.wanted, stale),
        fetchWebImages(first.web, stale),
      ]);
      const drawn =
        images.size === 0 && web.size === 0 ? first : drawDocument(markdown, images, allowed, web);
      return { mime: found.mime, html: drawn.html, held: drawn.held };
    }
    if (found.mime === "text/html") {
      return { mime: found.mime, page: decode(found.data) };
    }
    if (found.mime === "text/vnd.mermaid") {
      return { mime: found.mime, diagram: decode(found.data) };
    }
    return { mime: found.mime, url: `data:${found.mime};base64,${found.data}` };
  } catch (error) {
    return String(error).endsWith(GONE) ? { gone: true } : { error: String(error) };
  }
}

/** Test seam. */
export function resetMedia() {
  loaded = true;
  media.items = [];
  media.calls = {};
  media.missed = 0;
  keeping.clear();
  doubted.clear();
  webKept.clear();
  webKeptBytes = 0;
}
