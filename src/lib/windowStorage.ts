/**
 * What the window remembers between runs. Every part of the window reads and
 * writes through here, and nothing else touches `localStorage`.
 *
 * WebKit gives a page 5 MiB of `localStorage` and refuses every write past
 * it, so only the keys in `SMALL` stay there: choices of a fixed size, and
 * lists no longer than the user's projects and machines. Every other key,
 * a new one included, is kept in the core's database of the window's
 * records. They are read once, before anything else in the window is
 * loaded, and served from memory. A change goes to the core at once, all
 * keys changed together in one transaction, so no record on disk is newer
 * than another it was written with.
 *
 * A value found in `localStorage` under a key the core keeps is taken in:
 * joined with what the core has, written there with a digest of the text it
 * came from, and removed only once the core says it is on disk. Stopped
 * between any two of these steps, the next start finds either a text not
 * taken in yet or one the core's record names as taken. The version before
 * writes such a value when it runs after this one, and it is taken in the
 * same way.
 *
 * A write `localStorage` refuses moves that key to the core as well, by the
 * same steps, and it stays there.
 *
 * With no core to keep the records, as in a development window, all keys
 * are in `localStorage`.
 */

export interface WindowRecord {
  /** Absent for a key that was taken away. */
  text?: string | null;
  /** The digest of the `localStorage` text last taken in. */
  taken?: string | null;
}

export interface WindowRecordsWrite {
  /** The run of the window it is from. */
  run: string;
  /** Its place among that run's writes. */
  turn: number;
  records: Record<string, WindowRecord>;
}

export interface WindowRecordsKeeper {
  read(): Promise<Record<string, WindowRecord>>;
  /** Answers once the records are on disk. */
  write(write: WindowRecordsWrite): Promise<void>;
}

const PREFIX = "chord.";

/** Set in the write that first moves a full storage's keys to the core:
    what the window kept there may lack what was written since it filled. */
export const WAS_FULL = "chord.storageWasFull";

const SMALL = new Set(
  [
    // How the window looks, painted before the core answers.
    "backgrounds", "cards", "compact", "editorSize", "keys", "layout", "look", "mono", "palette",
    "quickChatGeometry", "renderer", "sans", "theme", "themes", "userStyles", "wordWrap", "zoom",
    // Answers and choices of a fixed size.
    "clones", "desktopRun", "hooks", "hostingOffer", "notices", "orchestratorFolder",
    // One entry for each project, machine, account or plugin.
    "account.offered", "agents", "filed", "foldedProjects", "harnesses", "lastAgents",
    "machines.awayCardsClosed", "machines.desktops", "machines.seen", "pickedAccounts",
    "pickedAgents", "pickedProfiles", "plugins.trusted", "sessionStoreHandedOver", "used",
    "workspace",
    // At most 500 ids, and followed through storage events.
    "earlierSessions",
  ].map((key) => PREFIX + key),
);
const SMALL_PREFIXES = ["cloneParent.", "machine.", "mediaTokens:", "reviewers.v1:"].map((key) => PREFIX + key);

/** Records of how things stand, where the newer one is right as a whole. */
const LATEST = new Set(
  ["askDrafts", "folds", "later", "moveLines", "open", "remoteShells", "sent", "waiting"].map((key) => PREFIX + key),
);
/** How many levels of keys are joined, where it is not one. */
const LEVELS: Record<string, number> = {
  [`${PREFIX}runs`]: 2,
  [`${PREFIX}sessionStoreAcked`]: 2,
  [`${PREFIX}sessionStoreSeed`]: 3,
};

const RETRY_MS = 1000;
const RETRY_MOST_MS = 15_000;
/** How long the first write may hold the window's start up. */
const START_MS = 10_000;

const isSmall = (key: string) => SMALL.has(key) || SMALL_PREFIXES.some((prefix) => key.startsWith(prefix));

let keeper: WindowRecordsKeeper | null = null;
const records = new Map<string, string>();
const dirty = new Set<string>();
/** The digest of the `localStorage` text each key was taken in from, until
    the core has it and the text is removed. */
const taking = new Map<string, string>();
let run = "";
let turn = 0;
let writing = 0;
let scheduled = false;
let leaving = false;
let failures = 0;
let retry: ReturnType<typeof setTimeout> | null = null;

/** Why something the window remembers is not kept: the core could not write
    it, which is tried again, or there is no room and no core. */
export type StorageTrouble = "unsaved" | "full";
let trouble: StorageTrouble | null = null;
let onTrouble: ((trouble: StorageTrouble) => void) | null = null;

/** Hears of trouble once each time it begins, and at once of any there is. */
export function onStorageTrouble(handler: ((trouble: StorageTrouble) => void) | null) {
  onTrouble = handler;
  if (trouble !== null) handler?.(trouble);
}

function inTrouble(what: StorageTrouble, error: unknown) {
  if (trouble === what) return;
  trouble = what;
  console.warn(`The window's records are not kept (${what})`, error);
  onTrouble?.(what);
}

/** Tells one stored text from another. It guards against nothing else. */
export function digestOf(text: string): string {
  let a = 0xdeadbeef;
  let b = 0x41c6ce57;
  for (let at = 0; at < text.length; at++) {
    const code = text.charCodeAt(at);
    a = Math.imul(a ^ code, 2654435761);
    b = Math.imul(b ^ code, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return [text.length, b >>> 0, a >>> 0].map((part) => part.toString(16)).join("-");
}

const isTable = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** What makes two entries of a list the same one. */
function identity(entry: unknown): string {
  if (Array.isArray(entry)) return JSON.stringify(entry[0]);
  if (!isTable(entry)) return JSON.stringify(entry);
  if (typeof entry.path === "string") return JSON.stringify([entry.project, entry.path]);
  return typeof entry.id === "string" ? entry.id : JSON.stringify(entry);
}

function join(kept: unknown, newer: unknown, levels: number): unknown {
  if (Array.isArray(kept) && Array.isArray(newer)) {
    const has = new Set(newer.map(identity));
    return [...kept.filter((entry) => !has.has(identity(entry))), ...newer];
  }
  if (levels === 0 || !isTable(kept) || !isTable(newer)) return newer;
  const joined = { ...kept };
  for (const [key, value] of Object.entries(newer))
    joined[key] = Object.hasOwn(kept, key) ? join(kept[key], value, levels - 1) : value;
  return joined;
}

/** `newer` was written by a version that could not see `kept`, so what it
    lacks was not taken away. */
export function joinRecords(key: string, kept: string, newer: string): string {
  if (LATEST.has(key) || isSmall(key)) return newer;
  try {
    return JSON.stringify(join(JSON.parse(kept), JSON.parse(newer), LEVELS[key] ?? 1));
  } catch {
    return kept;
  }
}

/** Whether there is so little room that writes have been refused. */
function isFull(): boolean {
  const key = `${PREFIX}machine.room`;
  try {
    localStorage.setItem(key, "x".repeat(64 * 1024));
    return false;
  } catch {
    return true;
  } finally {
    localStorage.removeItem(key);
  }
}

/** Reads the records the core keeps and takes in what `localStorage` holds
    of them. Where the core cannot be read, the window goes on with
    `localStorage`, and what it writes there is taken in at a later start. */
export async function openWindowStorage(given: WindowRecordsKeeper): Promise<void> {
  let kept: Record<string, WindowRecord>;
  try {
    kept = await given.read();
    if (!isTable(kept)) return;
  } catch (error) {
    inTrouble("unsaved", error);
    return;
  }
  for (const [key, record] of Object.entries(kept)) if (typeof record.text === "string") records.set(key, record.text);
  for (const key of Object.keys(localStorage).filter((key) => key.startsWith(PREFIX))) {
    const text = localStorage.getItem(key);
    const held = kept[key];
    if (text === null || (isSmall(key) && typeof held?.text !== "string")) continue;
    const digest = digestOf(text);
    if (held !== undefined && (held.taken === digest || held.text === text)) {
      localStorage.removeItem(key);
      continue;
    }
    records.set(key, typeof held?.text === "string" ? joinRecords(key, held.text, text) : text);
    taking.set(key, digest);
    dirty.add(key);
  }
  if (taking.size > 0 && isFull()) {
    records.set(WAS_FULL, "1");
    dirty.add(WAS_FULL);
  }
  run = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
  keeper = given;
  if (dirty.size === 0) return;
  let late: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([send(), new Promise<void>((resolve) => (late = setTimeout(resolve, START_MS)))]);
  clearTimeout(late);
}

async function send(): Promise<void> {
  if (keeper === null || dirty.size === 0 || (writing > 0 && !leaving)) return;
  if (retry !== null) clearTimeout(retry);
  retry = null;
  const from = keeper;
  const sent: Record<string, WindowRecord> = {};
  for (const key of dirty) {
    const taken = taking.get(key);
    sent[key] = { text: records.get(key) ?? null, ...(taken === undefined ? {} : { taken }) };
  }
  dirty.clear();
  turn += 1;
  writing += 1;
  try {
    await from.write({ run, turn, records: sent });
    if (from !== keeper) return;
    failures = 0;
    if (trouble === "unsaved") trouble = null;
    for (const [key, { taken }] of Object.entries(sent)) if (typeof taken === "string") takenIn(key, taken);
  } catch (error) {
    if (from !== keeper) return;
    for (const key of Object.keys(sent)) dirty.add(key);
    inTrouble("unsaved", error);
    retry ??= setTimeout(() => {
      retry = null;
      void send();
    }, Math.min(RETRY_MOST_MS, RETRY_MS * 2 ** failures));
    failures += 1;
  } finally {
    if (from === keeper) {
      writing -= 1;
      if (retry === null) void send();
    }
  }
}

/** The core has the text on disk. One written since by another window stays
    to be taken in at the next start. */
function takenIn(key: string, digest: string) {
  if (taking.get(key) !== digest) return;
  taking.delete(key);
  const text = localStorage.getItem(key);
  if (text !== null && digestOf(text) === digest) localStorage.removeItem(key);
}

function changed(key: string) {
  dirty.add(key);
  if (scheduled) return;
  scheduled = true;
  queueMicrotask(() => {
    scheduled = false;
    if (retry === null || leaving) void send();
  });
}

function keep(key: string, text: string) {
  if (records.get(key) === text) return;
  records.set(key, text);
  changed(key);
}

const inCore = (key: string) => keeper !== null && (records.has(key) || !isSmall(key));

export const windowStorage = {
  getItem(key: string): string | null {
    return inCore(key) ? (records.get(key) ?? null) : localStorage.getItem(key);
  },
  /** Throws only where the text is kept nowhere: `localStorage` refused it
      and there is no core. */
  setItem(key: string, text: string) {
    if (inCore(key)) {
      keep(key, text);
      return;
    }
    try {
      localStorage.setItem(key, text);
    } catch (error) {
      if (keeper === null) {
        inTrouble("full", error);
        throw error;
      }
      const old = localStorage.getItem(key);
      if (old !== null) taking.set(key, digestOf(old));
      keep(key, text);
    }
  },
  removeItem(key: string) {
    if (!inCore(key)) {
      localStorage.removeItem(key);
      return;
    }
    if (!records.delete(key)) return;
    changed(key);
  },
  keys(prefix: string): string[] {
    const found = Object.keys(localStorage).filter((key) => !inCore(key));
    return [...found, ...records.keys()].filter((key) => key.startsWith(prefix));
  },
};

/** Waits until the core has all there is to write, or could not write it. */
export async function flushWindowStorage(): Promise<void> {
  while (retry === null && (scheduled || writing > 0 || dirty.size > 0))
    await new Promise((resolve) => setTimeout(resolve, 0));
}

// The page can go before an answer comes, so what changed last is sent
// without waiting for the write before it.
if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => {
    leaving = true;
    void send();
  });
  window.addEventListener("pageshow", () => {
    leaving = false;
  });
}

/** Test seam: forgets the core and what is in memory, as a restart does. */
export function resetWindowStorage() {
  keeper = null;
  for (const held of [records, dirty, taking]) held.clear();
  if (retry !== null) clearTimeout(retry);
  retry = null;
  turn = writing = failures = 0;
  leaving = false;
  trouble = null;
  onTrouble = null;
}
