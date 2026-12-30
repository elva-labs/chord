import { untrack } from "svelte";
import { current, push, route, type Route } from "./route.svelte";
import type { Presentation } from "./presentations";
import type { IntegratedImage } from "./core";
import type { Ask } from "./commandRuns";
import type { Spot } from "$lib/spot";

export class Zoom {
  scale = $state(1);
  x = $state(0);
  y = $state(0);
}

export class Position extends Zoom {
  inline = $state<number>();
  detail = $state(new Zoom());
}

const controls = ["model", "effort", "mode", "controls", "commands", "compact", "context", "confirm"] as const;
type Control = typeof controls[number];

/** What each sheet and menu is when it is closed. */
const closed = {
  menu: false, clone: undefined, steps: false, rowMenu: undefined, machines: false, rename: undefined,
  confirming: false, choice: null, places: false, trusting: undefined, sheet: null, run: null, command: null,
} as const;
export type Sheet = keyof typeof closed;
const sheets = Object.keys(closed) as Sheet[];

/** The route outlives its components while App lock occupies the screen.
    A second visit to the same session has its own route and place. */
export class Place {
  menu = $state(false);
  clone = $state<string>();
  steps = $state(false);
  rowMenu = $state<string>();
  media = $state(false);
  mediaTop = $state(0);
  top = $state(0);
  machines = $state(false);
  rename = $state<string>();
  confirming = $state(false);
  choice = $state<"On" | "Project" | "Agent" | null>(null);
  places = $state(false);
  /** The job or the folder New session asks trust for. */
  trusting = $state<string>();
  sheet = $state<Control | null>(null);
  /** What the sheet of the team's run shows, from its first view to the
      one on top: the run, the plan, an approval or waiving one, by its id. */
  run = $state.raw<string[] | null>(null);
  /** The offered command the user looks at before it runs. Its words are
      kept in memory only. */
  command = $state.raw<Ask | null>(null);
  pending = $state<string | null>(null);
  search = $state("");
  writing = $state(false);
  spot: Spot | null = null;
  folded = $state(false);
  reply = $state<{ request: string | null; finishedAt?: number }>();
  picture = $state.raw<{ message?: string; index: number; image?: IntegratedImage; thumbnail?: string }>();
  viewer = $state<string>();
  row = $state.raw<Presentation>();
  index = $state(0);
  point = $state(new Position());
  /** The file is being opened again and nothing of it shows yet. */
  opening = $state(false);
  /** The file came from storage and has not shown since. */
  restored = false;
  /** The controls on screen that show each open sheet. */
  owners = new Map<Sheet, Set<object>>();

  forget(sheet: Sheet) {
    Object.assign(this, { [sheet]: closed[sheet] });
    if (sheet === "sheet") { this.pending = null; this.search = ""; }
  }

  /** Forgets the sheets that no control on screen shows. */
  forgetHidden() {
    for (const sheet of sheets) if (!this.owners.get(sheet)?.size) this.forget(sheet);
  }

  /** How far a file from storage has come. The mark is on disk before the
      file is read, and is taken away once the file or words in its place
      show. */
  reached(state: "opening" | "waiting" | "shown") {
    if (!this.restored) return;
    if (state === "shown") this.restored = false;
    this.opening = state === "opening";
    savePlace(device);
  }

  select(row?: Presentation) {
    this.viewer = row?.id;
    this.row = row;
    this.choose(row?.files[0]?.index ?? 0);
    this.folded = false;
    this.reply = undefined;
  }

  choose(index: number) {
    this.index = index;
    this.point = new Position();
    this.opening = this.restored = false;
  }
}

// Only App still runs its effects when the lock replaces the page.
// Read positions while the outgoing elements are still laid out.
type Reader = (locking: boolean) => void;
const readers = new Set<Reader>();

export function beforeLock(read: Reader) {
  readers.add(read);
  return () => { readers.delete(read); };
}

/** Reads every position, as the app is locked or only hidden. */
export function capturePlace(locking: boolean) {
  for (const read of readers) read(locking);
}

// Teardowns see state as it was before the change that runs them, so what
// they need to know of the lock is no rune.
let locked = false;

export function lockPlace(now: boolean) {
  locked = now;
}

/** Ties an open sheet or menu to the control that shows it. Only a lock or
    a restart keeps one whose control has left. `standing` says whether the
    control is on screen: `false` once something else has its place, `null`
    while that is not known yet. */
export function ownSheet(page: Place, sheet: Sheet, standing: () => boolean | null = () => true) {
  const owner = {};
  $effect(() => {
    const value = page[sheet];
    const here = standing();
    if (here === null || value === closed[sheet]) return;
    if (!here) {
      untrack(() => page.forget(sheet));
      return;
    }
    let owners = page.owners.get(sheet);
    if (!owners) page.owners.set(sheet, owners = new Set());
    owners.add(owner);
    return () => {
      owners.delete(owner);
      if (locked) return;
      // One that moves on to another sheet, or stays, owns it again by then.
      queueMicrotask(() => {
        if (page[sheet] === value && !owners.has(owner)) page.forget(sheet);
      });
    };
  });
}

/** What a lock or a restart kept comes back by itself only until the person
    uses the screen, so nothing opens under a finger later. */
export function screenUsed() {
  for (const entry of route.stack) places.get(entry)?.forgetHidden();
}

/** A screen under another one has no sheet open. */
export function closeUnder() {
  for (const entry of route.stack.slice(0, -1)) {
    const place = places.get(entry);
    if (place) for (const sheet of sheets) place.forget(sheet);
  }
}

let places = new WeakMap<Route, Place>();

export function placeOf(route = current()) {
  let place = places.get(route);
  if (!place) {
    place = new Place();
    places.set(route, place);
  }
  return place;
}

const key = "chord-phone-place-v1";
/** The device the stored place belongs to. */
let device: string | null = null;

export function forgetPlace() {
  places = new WeakMap();
  try { localStorage.removeItem(key); } catch { /* Storage is optional. */ }
}

/** Only destinations, identifiers and positions belong here. Rows, notice
    payloads and editable text can all contain private words. */
function recordOf(device: string | null) {
  const route = current();
  const p = placeOf(route);
  const { screen } = route;
  let destination;
  if (screen === "session" && (p.viewer || p.picture || p.steps || p.media || p.menu || p.sheet || p.run || p.writing)) {
    const { scale, x, y, inline, detail } = p.point;
    destination = {
      machine: route.machine, token: route.token, viewer: p.viewer, index: p.index,
      scale, x, y, inline,
      detail: inline === undefined ? undefined : { x: detail.x, y: detail.y, scale: detail.scale },
      request: p.reply?.request, finishedAt: p.reply?.finishedAt,
      folded: p.folded, media: p.media, mediaTop: p.mediaTop, menu: p.menu,
      picture: p.picture?.message, attachment: p.picture?.index, steps: p.steps,
      sheet: p.sheet === "confirm" ? "mode" : p.sheet,
      run: p.run,
      // The system ends hidden pages for its own reasons, not the file's.
      opening: (p.opening && !locked && !document.hidden) || undefined,
    };
  } else if (screen === "settings" || screen === "notifications") {
    destination = { machines: p.machines, top: p.top };
  } else if (screen === "new") {
    destination = { choice: p.choice, places: p.places, top: p.top };
  } else if (screen === "sessions" && (p.menu || p.rowMenu || p.clone)) {
    destination = { menu: p.menu, rowMenu: p.rowMenu, clone: p.clone, top: p.top };
  }
  return destination && { device, screen, ...destination };
}

export function placeRecord(device: string | null) {
  const record = recordOf(device);
  return record ? JSON.stringify(record) : null;
}

const positions = new Set(["x", "y", "scale", "top", "mediaTop"]);

/** What the record says is on screen, whatever the positions in it. */
export function placeShown(device: string | null) {
  return JSON.stringify(recordOf(device), (key, value) => positions.has(key) ? undefined : value);
}

export function savePlace(of: string | null) {
  device = of;
  const record = placeRecord(of);
  try {
    if (record) localStorage.setItem(key, record);
    else localStorage.removeItem(key);
  } catch { /* The in-memory route still survives a lock. */ }
}

function id(value: unknown): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= 1024;
}

function runView(value: unknown) {
  return typeof value === "string" && /^(run|plan|hand|(gate|waive):\d{1,15})$/.test(value);
}

function pixels(value: unknown) {
  return typeof value === "number" && Math.abs(value) <= 1e8 ? value : 0;
}

/** Rebuild the parent screens first. Each mounted sheet adds its own Back
    step, just as on a tap. A fresh web view may have no browser history. */
export function restorePlace(device: string | null) {
  open(device);
  // On disk before anything of the file is read.
  if (placeOf().restored) savePlace(device);
}

function open(device: string | null) {
  if (current().screen !== "sessions") return;
  let saved;
  try { saved = JSON.parse(localStorage.getItem(key) ?? "null"); } catch { return; }
  if (!saved || saved.device !== device) return;
  switch (saved.screen) {
    case "session": {
      if (!id(saved.machine) || !id(saved.token)) return;
      push({ screen: "session", machine: saved.machine, token: saved.token });
      const p = placeOf();
      p.menu = saved.menu === true;
      p.media = saved.media === true;
      p.mediaTop = pixels(saved.mediaTop);
      p.steps = saved.steps === true;
      p.sheet = controls.find(value => value !== "confirm" && value === saved.sheet) ?? null;
      if (Array.isArray(saved.run) && saved.run.length > 0 && saved.run.length <= 3 && saved.run.every(runView)) p.run = saved.run;
      // A file that ended the page before it showed would end it again.
      if (saved.opening === true) return;
      if (id(saved.viewer) && Number.isSafeInteger(saved.index) && saved.index >= 0) {
        p.viewer = saved.viewer;
        p.index = saved.index;
        p.folded = saved.folded === true;
        if (saved.request === null || id(saved.request)) {
          p.reply = { request: saved.request, finishedAt: Number.isSafeInteger(saved.finishedAt) ? saved.finishedAt : undefined };
        }
        if (Number.isSafeInteger(saved.inline) && saved.inline >= 0) {
          p.point.inline = saved.inline;
          p.point.detail.x = pixels(saved.detail?.x);
          p.point.detail.y = pixels(saved.detail?.y);
          const scale = pixels(saved.detail?.scale);
          p.point.detail.scale = scale >= 1 && scale <= 8 ? scale : 1;
        }
      } else if (id(saved.picture) && Number.isSafeInteger(saved.attachment) && saved.attachment >= 0) {
        p.picture = { message: saved.picture, index: saved.attachment };
      }
      if (p.picture || p.viewer) {
        p.restored = p.opening = true;
        const scale = pixels(saved.scale);
        p.point.scale = scale >= 1 && scale <= 8 ? scale : 1;
        p.point.x = pixels(saved.x);
        p.point.y = pixels(saved.y);
      }
      break;
    }
    case "settings":
    case "notifications":
      push({ screen: "settings" });
      if (saved.screen === "notifications") push({ screen: "notifications" });
      placeOf().machines = saved.machines === true;
      placeOf().top = pixels(saved.top);
      break;
    case "new":
      push({ screen: "new" });
      if (["On", "Project", "Agent"].includes(saved.choice)) placeOf().choice = saved.choice;
      placeOf().places = saved.places === true;
      placeOf().top = pixels(saved.top);
      break;
    case "sessions":
      placeOf().menu = saved.menu === true;
      placeOf().top = pixels(saved.top);
      if (id(saved.clone)) placeOf().clone = saved.clone;
      if (id(saved.rowMenu)) placeOf().rowMenu = saved.rowMenu;
  }
}

/** Settings can grow after the notification preferences arrive. */
export function rememberScroll(node: HTMLElement) {
  const page = untrack(() => placeOf());
  const top = untrack(() => page.top);
  const scroll = () => { page.top = window.scrollY; };
  let observer: ResizeObserver | undefined;
  let there = !top;
  const arrived = () => { there = true; observer?.disconnect(); };
  if (top) {
    observer = new ResizeObserver(() => {
      if (window.scrollY > 0) return arrived();
      window.scrollTo(0, top);
      if (window.scrollY >= top) arrived();
    });
    observer.observe(node);
  }
  window.addEventListener("scroll", scroll);
  const stop = beforeLock(() => { if (there) scroll(); });
  return () => {
    stop();
    observer?.disconnect();
    window.removeEventListener("scroll", scroll);
  };
}
