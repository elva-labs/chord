import { windowStorage } from "$lib/windowStorage";
import { editStarts } from "$lib/startAsk.svelte";
import type { InactiveAfter, Settings } from "$lib/core";
import type { ProjectSort } from "$lib/layout.svelte";
import { lastSegment } from "$lib/paths";
import { isStartedFolded, setStartedFolded } from "$lib/startedFolds.svelte";
import { persist } from "$lib/persist";
import { isLive, knownActive, sessions, transcriptAt, turnAt, type Session } from "$lib/sessions.svelte";
import { isChatsFolder } from "$lib/chats.svelte";

/**
 * The projects as the sessions pane splits and orders them.
 *
 * A project is active while a session drawn under it is live or unread,
 * while it is the one on screen, or while it was in use within a span the
 * settings name. The rest fold under Inactive at the foot of the pane.
 * The user may also file a project there by hand: until something happens
 * in it after that, only a live or unread session, or being on screen, keeps
 * it active, whatever the span.
 *
 * The order is the user's alone: when a project was last brought forward,
 * or had a session started or picked in it, and for a project the window
 * has no such record of, when one of its own transcripts was last written.
 * What the agents do keeps a project out of Inactive and never moves it.
 * The projects are put in that order as the window starts and when the user
 * picks the sort. Between those each keeps its place, whatever is used.
 */

const USED_KEY = "chord.used";
const FOLDS_KEY = "chord.foldedProjects";
const FILED_KEY = "chord.filed";
const EARLIER_KEY = "chord.openedEarlier";

export const projects = $state({
  /** Paths of folded headers, independent of the Inactive list. */
  folded: [] as string[],
  /** Paths of the projects whose Earlier fold is open. Kept between runs. */
  earlierOpen: [] as string[],
  /** When each project was last on screen in this run, by path. Leaving one
      does not fold it under Inactive before the span is over. */
  shown: {} as Record<string, number>,
  /** When each project was last brought forward, in milliseconds, by
      path. Kept between runs. */
  used: {} as Record<string, number>,
  /** When each project was last filed under Inactive by hand, in
      milliseconds, by path. Kept between runs. */
  filed: {} as Record<string, number>,
  /** How long a project goes unused before it folds under Inactive. */
  inactiveAfter: "week" as InactiveAfter,
});

/** The spans a project may stay active for without use, in the order they
    are offered, with the milliseconds each stands for. Never has no limit:
    nothing folds. */
export const INACTIVE_AFTER: {
  choice: InactiveAfter;
  label: string;
  ms: number | null;
}[] = [
  { choice: "day", label: "1 day", ms: 24 * 60 * 60 * 1000 },
  { choice: "week", label: "7 days", ms: 7 * 24 * 60 * 60 * 1000 },
  { choice: "month", label: "30 days", ms: 30 * 24 * 60 * 60 * 1000 },
  { choice: "never", label: "Never", ms: null },
];

function isInactiveAfter(value: unknown): value is InactiveAfter {
  return INACTIVE_AFTER.some((span) => span.choice === value);
}

/** The split's part of the settings. */
export function inactiveAfterSettings(): Pick<Settings, "inactiveAfter"> {
  return { inactiveAfter: projects.inactiveAfter };
}

/** Takes the core's word for the span. A value it does not know is a
    week, the span every setup starts with. */
export function adoptInactiveAfter(value: unknown) {
  projects.inactiveAfter = isInactiveAfter(value) ? value : "week";
}

export function setInactiveAfter(value: InactiveAfter) {
  if (projects.inactiveAfter === value) return;
  projects.inactiveAfter = value;
  projects.shown = {};
  persist({ inactiveAfter: value });
}

export function projectFolded(path: string): boolean {
  return projects.folded.includes(path);
}

export function foldProjects(paths: string[], folded: boolean) {
  const next = new Set(projects.folded);
  for (const path of paths) {
    if (folded) next.add(path);
    else next.delete(path);
  }
  if (next.size === projects.folded.length) return;
  projects.folded = [...next];
  saveFolds(FOLDS_KEY, projects.folded);
}

function saveFolds(key: string, paths: string[]) {
  try {
    windowStorage.setItem(key, JSON.stringify(paths));
  } catch {
    // The folds still hold for this run.
  }
}

export function earlierOpen(path: string): boolean {
  return projects.earlierOpen.includes(path);
}

export function openEarlier(path: string, open: boolean) {
  if (open === earlierOpen(path)) return;
  projects.earlierOpen = open
    ? [...projects.earlierOpen, path]
    : projects.earlierOpen.filter((other) => other !== path);
  saveFolds(EARLIER_KEY, projects.earlierOpen);
}

// Another window's folds reach this one as they are made, so neither
// writes over the other's from a stale copy.
if (typeof window !== "undefined")
  window.addEventListener("storage", (event) => {
    if (event.key === FOLDS_KEY || event.key === null) projects.folded = loadFolds(FOLDS_KEY);
    if (event.key === EARLIER_KEY || event.key === null) projects.earlierOpen = loadFolds(EARLIER_KEY);
  });

/** The project is on screen. */
export function wasShown(path: string, now = Date.now()) {
  projects.shown[path] = now;
}

/** Opens what a row the user just made stands under: its project, and its
    starter where it hangs under one. */
export function showNewRow(session: Session) {
  const parent = drawing.parentOf(session);
  if (parent && isStartedFolded(parent)) setStartedFolded(parent, false);
  const path = parent?.project ?? session.project;
  touch(path);
  foldProjects([path], false);
}

/** The user brought the project forward, or started or picked a session
    in it: it counts as used now. Nothing else stamps it: neither the window
    putting a project in front as it opens, nor an agent asking to show
    something in one. */
export function touch(path: string, now = Date.now()) {
  // The chats folder is never a project, so it is never used as one.
  if (isChatsFolder(path)) return;
  projects.used[path] = now;
  save(USED_KEY, projects.used);
}

/** The user filed the project under Inactive. The mark is never earlier
    than the latest activity known, which a machine whose clock runs ahead
    may date after now. */
export function file(path: string, now = Date.now()) {
  projects.filed[path] = Math.max(now, lastActive(path) ?? now);
  save(FILED_KEY, projects.filed);
}

/** Drops a closed project from the records, so they hold no more than the
    projects the user keeps open. */
export function forgetProject(path: string) {
  editStarts({ forget: path });
  foldProjects([path], false);
  openEarlier(path, false);
  delete projects.shown[path];
  closing.add(path);
  if (path in projects.used) {
    delete projects.used[path];
    save(USED_KEY, projects.used);
  }
  if (path in projects.filed) {
    delete projects.filed[path];
    save(FILED_KEY, projects.filed);
  }
}

function save(key: string, times: Record<string, number>) {
  try {
    windowStorage.setItem(key, JSON.stringify(times));
  } catch {
    // Non-fatal: the time does not survive a restart.
  }
}

/** What is remembered between runs. A corrupt entry reads as nothing
    remembered. */
export function loadUsed() {
  projects.folded = loadFolds(FOLDS_KEY);
  projects.earlierOpen = loadFolds(EARLIER_KEY);
  projects.used = load(USED_KEY) ?? projects.used;
  projects.filed = load(FILED_KEY) ?? projects.filed;
}

/** An unreadable list reads as none. */
function loadFolds(key: string): string[] {
  try {
    const paths: unknown = JSON.parse(windowStorage.getItem(key) ?? "[]");
    return Array.isArray(paths) ? [...new Set(paths.filter((path) => typeof path === "string"))] : [];
  } catch {
    return [];
  }
}

function load(key: string): Record<string, number> | null {
  try {
    const raw = windowStorage.getItem(key);
    if (raw === null) return null;
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null) return null;
    const times: Record<string, number> = {};
    for (const [path, at] of Object.entries(stored)) {
      if (typeof at === "number" && Number.isFinite(at)) times[path] = at;
    }
    return times;
  } catch {
    return null;
  }
}

/** The rows by project, in the window's order. */
const byProject = $derived.by(() => {
  const index = new Map<string, Session[]>();
  for (const session of sessions.all) {
    const list = index.get(session.project);
    if (list === undefined) index.set(session.project, [session]);
    else list.push(session);
  }
  return index;
});

function rowsOf(path: string): Session[] {
  return byProject.get(path) ?? [];
}

/** Where the pane draws a row: under its own project, or hanging under
    the session that started it. Told by the module that knows who started
    what; until then every row is drawn in its own project. */
interface Drawing {
  ownFor: (project: string) => Session[];
  childrenOf: (session: Session) => Session[];
  parentOf: (session: Session) => Session | null;
  /** What a live session is up to that only the modules that hold its
      conversation and its asks know: a turn, a compaction or a message
      waiting for one, or a question or secret open. */
  doing: (session: Session) => "working" | "asking" | null;
}

let drawing: Drawing = {
  ownFor: rowsOf,
  childrenOf: () => [],
  parentOf: () => null,
  doing: () => null,
};

export function drawnWith(how: Drawing) {
  drawing = how;
}

/** The project a row is drawn under: its starter's while it hangs under
    one, else its own. */
export function drawnIn(session: Session): string {
  return drawing.parentOf(session)?.project ?? session.project;
}

/** The rows drawn under a project: its own, and the sessions those
    started, wherever they run. */
function drawnUnder(path: string): Session[] {
  const own = drawing.ownFor(path);
  return [...own, ...own.flatMap(drawing.childrenOf)];
}

/** How many of the sessions drawn under the project are live. */
export function liveUnder(path: string): number {
  return drawnUnder(path).filter(isLive).length;
}

/** When a session of the project was last used by its transcripts, in
    milliseconds, the latest over those drawn under it, or null when it has none: its own, but for those of
    sessions that hang under a starter in another project, and those of
    sessions that hang under one of its rows from another project. */
function written(path: string): number | null {
  const elsewhere = new Set(
    rowsOf(path)
      .filter((session) => session.id !== null && drawnIn(session) !== path)
      .map((session) => session.id),
  );
  let latest: number | null = null;
  for (const entry of sessions.history[path] ?? []) {
    if (elsewhere.has(entry.id)) continue;
    const at = turnAt(entry);
    if (latest === null || at > latest) latest = at;
  }
  for (const row of drawing.ownFor(path)) {
    for (const kid of drawing.childrenOf(row)) {
      if (kid.project === path || kid.id === null) continue;
      const at = transcriptAt(kid.project, kid.id);
      if (at !== null && (latest === null || at > latest)) latest = at;
    }
  }
  return latest;
}

/** When the user last used the project, in milliseconds, which is what
    the projects are ordered by: the window's own record, else the newest
    transcript of its own, else null. */
export function lastUsed(path: string): number | null {
  return projects.used[path] ?? written(path);
}

/** When anything last happened in the project, in milliseconds, or null
    when nothing says: the user using it, a row drawn under it changing,
    or a transcript of its own being written. A row left from the last quit
    says it through when it was last active, since the row itself was only
    drawn again at the start. With `byWork` set, a row counts only by what
    happened in its session, never by the row changing what it says: a row
    drawn again, a terminal taken up again or a run coming up is no
    activity. */
export function lastActive(path: string, byWork = false): number | null {
  let latest = projects.used[path] ?? null;
  const later = (at: number | null) => {
    if (at !== null && (latest === null || at > latest)) latest = at;
  };
  for (const session of drawnUnder(path)) {
    later(session.status === "dormant" || byWork ? knownActive(session) : session.changedAt);
  }
  later(written(path));
  return latest;
}

/** Whether a session drawn under the project is live or waiting for the
    user, which keeps it active however long ago it was used or filed. */
export function holdsActive(path: string): boolean {
  return drawnUnder(path).some((session) => isLive(session) || session.unread || session.needsUser);
}

/** What keeps a session from being at rest: it works (a turn, a message
    waiting for one, something in its background, or sessions it started),
    it waits for an answer, or it is unread. A terminal session that is
    still holds nothing: filing stops nothing, and what it does next brings
    the project back. Null for a session at rest, and for one not running
    that is read. */
export type Holding = "working" | "asking" | "unread";

export function holding(session: Session): Holding | null {
  if (session.needsUser) return "asking";
  if (isLive(session)) {
    const doing = drawing.doing(session);
    if (session.needs === "permission" || doing === "asking") return "asking";
    if (
      session.working ||
      session.delegated ||
      session.background.length > 0 ||
      session.status === "starting" ||
      doing === "working"
    )
      return "working";
    return session.unread ? "unread" : null;
  }
  return session.unread ? "unread" : null;
}

/** How many sessions drawn under the project hold it, by what holds them. */
export function holdings(path: string): Record<Holding, number> {
  const count: Record<Holding, number> = { working: 0, asking: 0, unread: 0 };
  for (const session of drawnUnder(path)) {
    const held = holding(session);
    if (held !== null) count[held] += 1;
  }
  return count;
}

/** Whether anything under the project is not at rest, which is what keeps
    a project filed by hand under Inactive from being filed at all, and
    brings it out again. */
export function holdsFiled(path: string): boolean {
  return drawnUnder(path).some((session) => holding(session) !== null);
}

/** Whether a project is active: a session drawn under it is live or
    waiting for the user, it is on screen, or it was there or something
    happened in it within the span, and since it was filed if it was. Once filed, a
    session keeps it active only while it is not at rest. With the span
    set to never, every project not filed since its last activity is. */
export function isActive(
  path: string,
  current: string | null,
  now = Date.now(),
): boolean {
  if (path === current) return true;
  const filed = projects.filed[path];
  // Filed by hand and untouched since, only a session not at rest brings it
  // back: one at rest goes on running under Inactive.
  if (filed !== undefined) {
    const worked = lastActive(path, true);
    if (worked === null || worked <= filed) return holdsFiled(path);
  }
  const at = lastActive(path);
  if (holdsActive(path)) return true;
  const span = INACTIVE_AFTER.find(
    (choice) => choice.choice === projects.inactiveAfter,
  )?.ms;
  if (span === null || span === undefined) return true;
  const latest = Math.max(at ?? -Infinity, projects.shown[path] ?? -Infinity);
  return now - latest <= span;
}

/** The projects in the order chosen: the latest used first, the ones
    nothing dates last, or by folder name. Ties go by path, so the order
    never flickers. */
export function sortProjects(paths: string[], sort: ProjectSort, started?: Map<string, number>): string[] {
  const name = (path: string) => lastSegment(path).toLowerCase();
  const used = new Map(
    paths.map((path) => [path, started?.get(path) ?? lastUsed(path) ?? -Infinity]),
  );
  return [...paths].sort((a, b) => {
    if (sort === "used") {
      const at = used.get(b)! - used.get(a)!;
      if (at !== 0 && !Number.isNaN(at)) return at;
    }
    const byName = name(a).localeCompare(name(b));
    return byName !== 0 ? byName : a.localeCompare(b);
  });
}

/** What each project is ordered by in the list by last use: when it was
    last used as it was first drawn. Not kept, so a start orders afresh. */
const places = new Map<string, number>();
/** Projects closed since the places were last worked out. */
const closing = new Set<string>();
const sorting = $state({ asked: 0 });

/** The user picked the sort: the projects are put in order again. */
export function orderAgain() {
  places.clear();
  sorting.asked += 1;
}

/** The place of each project drawn, the higher the earlier in the list.
    `used` says when each was last used, 0 while nothing does, and `read`
    whether all that could say so has been read. The projects in `last` go
    after every one in `active`, in their order. */
export function placesOf(
  used: Map<string, number>,
  read: (path: string) => boolean,
  active: string[],
  last: string[],
): Map<string, number> {
  void sorting.asked;
  for (const path of closing) if (!used.has(path)) places.delete(path);
  closing.clear();
  for (const [path, at] of used) if (!places.has(path) && (at > 0 || read(path))) places.set(path, at);
  if (last.length > 0) {
    const others = active.filter((path) => !last.includes(path)).map((path) => places.get(path) ?? 0);
    const foot = Math.min(...others, 0);
    last.forEach((path, at) => places.set(path, foot - 1 - at));
  }
  return new Map([...used.keys()].map((path) => [path, places.get(path) ?? -Infinity]));
}

/** How often an inactive project's history is read again while the
    window is looked at. The active ones are read on every tick of the
    history clock; nothing much happens in an inactive one, but work done
    there outside the app still wakes it. */
export const QUIET_EVERY = 5 * 60_000;

/** When the inactive projects' histories were last asked for. */
let quietAt = -Infinity;

/** The projects whose history the clock reads now: the active ones every
    time, and the inactive ones as well once every few minutes, and on the
    first reading after `readQuietNext`. */
export function historyDue(
  paths: string[],
  current: string | null,
  now = Date.now(),
): string[] {
  if (now - quietAt >= QUIET_EVERY) {
    quietAt = now;
    return paths;
  }
  return paths.filter((path) => isActive(path, current, now));
}

/** The window came back into view: the next reading takes in the
    inactive projects as well. */
export function readQuietNext() {
  quietAt = -Infinity;
}

/** The projects split into the active and the inactive, each in the
    order chosen. A project that is not active by what is known, and whose
    transcripts have not been read yet, is in neither until they are: they
    may well make it active, and it would move as soon as it was drawn. */
export function splitProjects(
  paths: string[],
  current: string | null,
  sort: ProjectSort,
  now = Date.now(),
): { active: string[]; inactive: string[] } {
  const ordered = sortProjects(paths, sort);
  const active = new Set(
    ordered.filter((path) => isActive(path, current, now)),
  );
  return {
    active: ordered.filter((path) => active.has(path)),
    inactive: ordered.filter(
      (path) => !active.has(path) && sessions.history[path] !== undefined,
    ),
  };
}

/**
 * An order that holds still: the ids already in `shown` keep their places
 * among themselves, the ones gone from `next` drop out, and each new one
 * goes in after the id it follows in `next`, or first when it follows
 * none.
 */
export function steady(shown: string[], next: string[]): string[] {
  const wanted = new Set(next);
  const out = shown.filter((id) => wanted.has(id));
  const placed = new Set(out);
  next.forEach((id, at) => {
    if (placed.has(id)) return;
    let after = at - 1;
    while (after >= 0 && !placed.has(next[after])) after -= 1;
    out.splice(after < 0 ? 0 : out.indexOf(next[after]) + 1, 0, id);
    placed.add(id);
  });
  return out;
}

/** Test seam. */
export function resetProjects() {
  projects.folded = [];
  projects.earlierOpen = [];
  projects.shown = {};
  places.clear();
  closing.clear();
  projects.used = {};
  projects.filed = {};
  projects.inactiveAfter = "week";
  quietAt = -Infinity;
}
