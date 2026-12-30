import { windowStorage } from "$lib/windowStorage";
import { tick } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import {
  core,
  type ChangedFile,
  type DiffLine,
  type GitRange,
  type GrepHit,
  type TreePart,
  type TreeRead,
} from "$lib/core";
import type { MediaItem } from "$lib/media.svelte";
import {
  browser,
  hide as hideBrowser,
  ownTabs,
  open as openBrowserTab,
  show as showBrowserView,
} from "$lib/browser.svelte";
import { enterReview, exitReview, layout, togglePane } from "$lib/layout.svelte";
import { lastSegment } from "$lib/paths";
import type { TurnChange } from "$lib/turnChange";
import { buildTree, type TreeNode } from "$lib/tree";
import { pathOn } from "$lib/remote.svelte";
import { unfollow, watchRoot, workspace } from "$lib/workspace.svelte";

/**
 * What the changes pane is showing.
 *
 * Two controls, and they are connected, which is why they share a head:
 *
 *   scope — which files are listed. Changed is `git status`; all files is the
 *           index plus untracked, honouring .gitignore. A second data source,
 *           not a filter over the first.
 *   view  — how the selected file is shown. Diff, content, or rendered,
 *           which a file the app can render has: a Markdown, HTML, Mermaid
 *           or SVG file as a reader sees it. The rendered view belongs to
 *           the file it was chosen on. The viewer's bar has the switch. The
 *           one picked holds from file to file while the viewer is open, and
 *           the viewer opens on the diff again the next time.
 *
 * The connection: a file with no changes has no diff to show, so widening the
 * scope is exactly what puts files in the list that can only be read as
 * content. The viewer resolves that itself rather than making you notice,
 * and a Markdown file with no diff opens rendered. A picture git calls
 * binary, an image or a PDF, is shown as one whatever the view.
 *
 * In place of the working tree, the pane can list a range: the changes
 * since the head left a base branch, uncommitted ones included, or one
 * commit's. While it does, the list and every diff come from that range,
 * the pane says which it is, and the scope, a lines search, a file opened
 * from elsewhere, or the way back puts the working tree's changes in its
 * place again.
 *
 * Everything here comes from the core. The core holds no state of its own for
 * this: the watcher says the tree moved and the pane asks again, because
 * re-running `git status` is cheap and being right is worth more than being
 * clever about diffing two states.
 */

export type Scope = "changed" | "all";
export type View = "diff" | "content" | "rendered";

export interface FileEntry {
  path: string;
  /** null means unchanged: listed only in the all-files scope. */
  status: string | null;
  add?: number;
  del?: number;
  binary?: boolean;
}

export type SearchMode = "files" | "lines";

/** Typing pauses this long before a search runs: a query is typed, not sent. */
export const SEARCH_DELAY = 250;

export const files = $state({
  scope: "changed" as Scope,
  /** The view the user picked, the diff until they pick another. */
  view: "diff" as View,
  /** The file whose rendered view was chosen. Markdown keeps the rendered
      view from file to file; any other kind shows it only for this file. */
  renderedFor: null as string | null,
  selected: null as string | null,
  /** What the agent presented, when the viewer holds that rather than a
      file: every file of one call, down the viewer. */
  media: null as MediaItem | null,
  /** An image the user sent, when the viewer holds that: its source as a
      data URL and the name it is shown under. */
  picture: null as { src: string; caption: string } | null,
  /** A plugin's own page, when the viewer holds that: the page as the
      plugin last sent it, and how much room it asks for. */
  pluginView: null as {
    key: string;
    source: string;
    plugin: string;
    project: string;
    width: "wide" | "full";
    html: string;
  } | null,

  /**
   * The search field. In files mode the query narrows the tree to paths
   * holding it; in lines mode it is searched for inside the files, and the
   * hits stand in for the tree.
   */
  query: "",
  mode: "files" as SearchMode,
  hits: [] as GrepHit[],
  hitsTruncated: false,
  searching: false,
  /** Bumped when a chord asks for the field, which the pane answers by
      putting the keyboard in it. */
  fieldRequests: 0,
  /** A line the viewer should scroll to and mark, from a search hit. */
  /** The place a search hit, a reference in the agent's output or the
      agent's own show request asked for: a line, or a range of them, and
      what was said about it. */
  target: null as {
    path: string;
    line: number;
    to?: number;
    note?: string | null;
    /** The agent asked for the file's diff: the viewer says so when there
        is none to show. */
    diff?: boolean;
    /** The commit or range whose change to the file is shown, in place of
        its uncommitted changes. */
    rev?: string | null;
    /** The view what was asked for is shown in, in place of the one the
        user picked, until they pick again or go to another file. */
    view?: View | null;
    /** What the turn whose answer named the file did to it, shown as its
        diff while the file has no uncommitted changes. */
    turn?: TurnChange | null;
  } | null,
  /** A file an agent asked to open that the viewer cannot show, and why,
      in place of any file. */
  unshown: null as { path: string; why: string } | null,
  /** The lines the user selected with the mouse in the viewer. Kept, and
      drawn, after the keyboard has gone elsewhere, so what was pointed at
      is still on screen when the agent is asked about it. */
  picked: null as { path: string; from: number; to: number } | null,

  changed: [] as FileEntry[],
  everything: [] as FileEntry[],
  /** The range of commits listed in place of the working tree's changes,
      null while the working tree's are. */
  range: null as GitRange | null,
  /** The files the range changed, while one is listed. */
  inRange: [] as FileEntry[],
  /** Loaded lazily: the all-files list is only worth asking for when shown. */
  everythingLoaded: false,

  diff: null as {
    lines: DiffLine[];
    binary: boolean;
    truncated: boolean;
  } | null,
  content: null as {
    lines: string[];
    binary: boolean;
    truncated: boolean;
  } | null,
  loading: false,
  error: null as string | null,
  /** The tree `changed` was read from, null until one is read whole. */
  readFrom: null as string | null,
  /** Counts the reads of the working tree, for what shows a file of it
      and reads the file again when the tree moves: the media the agent
      presented above all. */
  treeReads: 0,
  /** Counts the changes the core saw to the files the viewer shows as
      they are on disk, wherever they are: a document presented from
      outside the tree, a picture in an ignored directory. */
  shownReads: 0,

  /**
   * Folders you opened and folders you closed, kept for the project and saved
   * with it. A folder with no entry in either falls back to the default: open
   * when something beneath it changed, unless it holds more changes than the
   * tree opens of itself (`OPEN_AT_MOST`). That way widening the scope to
   * hundreds of files does not bury the handful the agent touched, a folder
   * of thousands of new files stays one row, and a folder you chose stays as
   * you chose it whatever changes inside it.
   * Closing a folder keeps the choices made inside it, so it opens again as
   * it was.
   */
  expanded: new SvelteSet<string>(),
  collapsed: new SvelteSet<string>(),
  /** Folders shown open on the way to the selected file, never saved. They
      fold again as you left them once the selection moves elsewhere. */
  lent: new SvelteSet<string>(),
});

/** Where the folders chosen in each project are kept between runs, keyed by
    the project's path. The folders of a project are the same in each of its
    worktrees, so a fold holds across its sessions. */
const FOLDS_KEY = "chord.folds";
/** The projects whose folds are kept; the one used longest ago goes first. */
const KEPT_PROJECTS = 50;
/** The folders opened and the folders closed kept for each project; the
    choice made longest ago goes first. */
const KEPT_FOLDS = 500;
/** How long a folder can be missing from the full listing before its fold
    is forgotten. A folder another branch has comes back on a switch. */
const FORGET_AFTER = 30 * 24 * 60 * 60 * 1000;

interface KeptFolds {
  open: string[];
  closed: string[];
  /** When each folder with a fold was first missing from the full listing. */
  missing: Record<string, number>;
}

/** The project the folds in `files` belong to, or null when none is open. */
let foldsFor: string | null = null;
/** When each folder with a fold in `files` was first missing from the full
    listing; a folder seen again leaves it. */
const missingSince = new Map<string, number>();

function readFolds(): Record<string, KeptFolds> {
  try {
    const raw = windowStorage.getItem(FOLDS_KEY);
    if (raw === null) return {};
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return {};
    const kept: Record<string, KeptFolds> = {};
    for (const [project, entry] of Object.entries(stored)) {
      if (typeof entry !== "object" || entry === null) continue;
      const { open, closed, missing } = entry as Record<string, unknown>;
      const paths = (list: unknown) =>
        Array.isArray(list) ? list.filter((path): path is string => typeof path === "string") : [];
      const since: Record<string, number> = {};
      if (typeof missing === "object" && missing !== null && !Array.isArray(missing)) {
        for (const [path, time] of Object.entries(missing))
          if (typeof time === "number" && Number.isFinite(time)) since[path] = time;
      }
      kept[project] = { open: paths(open), closed: paths(closed), missing: since };
    }
    return kept;
  } catch {
    // Nothing kept reads as every folder at its default.
    return {};
  }
}

function saveFolds() {
  if (foldsFor === null) return;
  for (const set of [files.expanded, files.collapsed]) {
    for (const path of [...set].slice(0, Math.max(0, set.size - KEPT_FOLDS))) set.delete(path);
  }
  for (const path of [...missingSince.keys()])
    if (!files.expanded.has(path) && !files.collapsed.has(path)) missingSince.delete(path);
  const kept = readFolds();
  delete kept[foldsFor];
  if (files.expanded.size > 0 || files.collapsed.size > 0)
    kept[foldsFor] = {
      open: [...files.expanded],
      closed: [...files.collapsed],
      missing: Object.fromEntries(missingSince),
    };
  const projects = Object.keys(kept);
  for (const project of projects.slice(0, Math.max(0, projects.length - KEPT_PROJECTS)))
    delete kept[project];
  try {
    windowStorage.setItem(FOLDS_KEY, JSON.stringify(kept));
  } catch {
    // Non-fatal: the folds hold for this run and start at the default next.
  }
}

/** Takes up the folds kept for the project open now. */
function loadFolds() {
  foldsFor = workspace.active;
  files.expanded.clear();
  files.collapsed.clear();
  files.lent.clear();
  missingSince.clear();
  if (foldsFor === null) return;
  const kept = readFolds()[foldsFor];
  if (kept === undefined) return;
  for (const path of kept.open) files.expanded.add(path);
  for (const path of kept.closed) files.collapsed.add(path);
  for (const [path, since] of Object.entries(kept.missing)) missingSince.set(path, since);
}

/** Forgets the folds kept for folders the full listing has not had for
    `FORGET_AFTER`, and notes when the others went missing. */
function pruneFolds() {
  const folders = new Set<string>();
  for (const { path } of files.everything) {
    for (let cut = path.indexOf("/"); cut !== -1; cut = path.indexOf("/", cut + 1))
      folders.add(path.slice(0, cut));
  }
  const now = Date.now();
  let changed = false;
  for (const set of [files.expanded, files.collapsed]) {
    for (const path of [...set]) {
      const since = missingSince.get(path);
      if (folders.has(path)) {
        if (since !== undefined) {
          missingSince.delete(path);
          changed = true;
        }
      } else if (since === undefined) {
        missingSince.set(path, now);
        changed = true;
      } else if (now - since >= FORGET_AFTER) {
        set.delete(path);
        changed = true;
      }
    }
  }
  if (changed) saveFolds();
}

function fromChanged(file: ChangedFile): FileEntry {
  return {
    path: file.path,
    status: file.status,
    add: file.add,
    del: file.del,
    binary: file.binary,
  };
}

/**
 * Which read of the tree is the current one. The watcher fires in bursts and
 * the project can change mid-read, so every answer is checked against the
 * question that is still being asked before it lands; an answer to an older
 * question is dropped rather than painted over a newer one.
 */
let treeRead = 0;
let fileRead = 0;

/** The latest read of the tree, settled or still being answered. */
let reading: Promise<void> = Promise.resolve();

/** Resolves when the latest read of the tree has landed, so what needs
    the list waits for it rather than reading one that is on its way. */
export function treeSettled(): Promise<void> {
  return reading;
}

/** Re-reads the working tree. Called on open and whenever the watcher fires. */
export function refresh(): Promise<void> {
  reading = readTree();
  return reading;
}

/** The core's error for a tree read a newer read of the same tree
    stopped. */
export const SUPERSEDED = "superseded by a newer read";

/** The versions of the status and the listing the window holds, as the
    core numbered them, and the listing itself: the core sends what changed
    since them. Null holds nothing yet. */
let statusVersion: number | null = null;
let filesVersion: number | null = null;
let listing = $state.raw<string[]>([]);

/** Asks the core for the tree as it is now, as what changed since what the
    window holds. A core that has no such read answers whole. */
async function readParts(root: string, all: boolean): Promise<TreeRead> {
  const own = core();
  if (own.gitTree !== undefined)
    return own.gitTree(root, statusVersion, all ? filesVersion : null, all);
  const whole = <T>(entries: T[]): TreePart<T> => ({
    version: 0,
    full: entries,
    added: [],
    removed: [],
  });
  const [status, paths] = await Promise.all([
    own.gitStatus(root),
    all ? own.gitFiles(root) : Promise.resolve(null),
  ]);
  return { status: whole(status), files: paths === null ? null : whole(paths) };
}

/** `entries` brought up to date by a part of the read, or null when the
    part changed nothing. */
function applied<T>(entries: T[], part: TreePart<T>, path: (entry: T) => string): T[] | null {
  if (part.full !== null) return part.full;
  if (part.added.length === 0 && part.removed.length === 0) return null;
  const byPath = new Map(entries.map((entry) => [path(entry), entry]));
  for (const gone of part.removed) byPath.delete(gone);
  for (const entry of part.added) byPath.set(path(entry), entry);
  return [...byPath.values()].sort((a, b) => (path(a) < path(b) ? -1 : path(a) > path(b) ? 1 : 0));
}

async function readTree() {
  const root = watchRoot();
  const read = ++treeRead;
  if (root === null) {
    files.changed = [];
    files.everything = [];
    files.everythingLoaded = false;
    statusVersion = null;
    filesVersion = null;
    listing = [];
    return;
  }

  const all = files.everythingLoaded || files.scope === "all";
  let answer: TreeRead;
  try {
    try {
      answer = await readParts(root, all);
    } catch (error) {
      // A newer read stopped this one. One of this window's own lands in
      // its place; one from elsewhere, another window on the tree or
      // another desktop on its machine, answers that one instead, so this
      // window asks once more.
      if (read !== treeRead || !String(error).includes(SUPERSEDED)) throw error;
      answer = await readParts(root, all);
    }
  } catch (error) {
    if (read !== treeRead || String(error).includes(SUPERSEDED)) return;
    files.changed = [];
    files.readFrom = null;
    files.error = String(error);
    statusVersion = null;
    return;
  }
  if (read !== treeRead) return;

  // A tree that did not move changes nothing here, so nothing that draws
  // the list runs again.
  const status = answer.status;
  const changed = applied(
    files.changed,
    { ...status, full: status.full?.map(fromChanged) ?? null, added: status.added.map(fromChanged) },
    (file) => file.path,
  );
  statusVersion = status.version;
  if (changed !== null) files.changed = changed;
  files.error = null;
  files.readFrom = root;
  files.treeReads += 1;

  if (answer.files !== null) {
    const paths = applied(listing, answer.files, (path) => path);
    filesVersion = answer.files.version;
    if (paths !== null) listing = paths;
    if (paths !== null || changed !== null || !files.everythingLoaded) loadEverything();
  }
  // A commit's changes stay as they are; changes against a branch run to
  // the working tree, so they move with it.
  if (read === treeRead && files.range?.type === "base") await loadRange(read);
  // The open file may have been changed by the agent, so its diff is stale.
  if (read === treeRead && files.selected !== null) await loadSelected();
  // The files moved, so what matched may have too.
  if (read === treeRead && searchingLines()) void search();
}

/** Every file of the listing, the changed ones with their status and
    counts, from the listing and the status the window holds. */
function loadEverything() {
  const changedByPath = new Map(files.changed.map((file) => [file.path, file]));
  const everything: FileEntry[] = listing.map(
    (path) => changedByPath.get(path) ?? { path, status: null },
  );
  // A deleted file is in status but no longer on disk, so it is not in the
  // listing. It still belongs in the tree.
  const listed = new Set(listing);
  for (const file of files.changed) if (!listed.has(file.path)) everything.push(file);
  everything.sort((a, b) => a.path.localeCompare(b.path));
  files.everything = everything;
  files.everythingLoaded = true;
  pruneFolds();
}

/** Every path of the folder `root` as the pane reads it, or null while it
    does not read them all. */
export function listingOf(root: string): string[] | null {
  return files.readFrom === root && files.everythingLoaded ? listing : null;
}

export function listed(): FileEntry[] {
  if (files.range !== null) return files.inRange;
  return files.scope === "changed" ? files.changed : files.everything;
}

/** Whether the working tree's changes are listed and there are none: read,
    not still on the way. */
export function unchanged(): boolean {
  return (
    files.range === null &&
    files.scope === "changed" &&
    files.changed.length === 0 &&
    files.readFrom !== null &&
    files.readFrom === watchRoot()
  );
}

/** Which range is the one listed: counted up each time it changes, so a
    read of an earlier one does not land in its place. */
let rangeShown = 0;

/** Reads the files the listed range changed into `inRange`; false where
    it could not be read, which `error` says. `read` is the read of the
    tree it is part of, null for one of its own. */
async function loadRange(read: number | null): Promise<boolean> {
  const root = watchRoot();
  const range = files.range === null ? null : $state.snapshot(files.range);
  const shown = rangeShown;
  if (root === null || range === null) return false;
  const current = () => shown === rangeShown && (read === null || read === treeRead);
  try {
    const listed = (await core().gitRangeStatus(root, range)).map(fromChanged);
    if (!current()) return false;
    files.inRange = listed;
    files.error = null;
    return true;
  } catch (error) {
    if (current()) {
      files.inRange = [];
      files.error = String(error);
    }
    return false;
  }
}

/** What the pane says it lists while it lists a range. */
export function rangeSaid(range: GitRange): string {
  if (range.type === "base") return `Changes against ${range.branch}`;
  if (range.type === "between") return `Changes in ${range.from}..${range.to}`;
  return `Commit ${range.sha.slice(0, 7)}`;
}

/** Lists a range of commits in place of the working tree's changes and
    opens the viewer on the first file it changed. */
export async function showRangeChanges(range: GitRange) {
  rangeShown += 1;
  files.range = range;
  files.inRange = [];
  // A range lists files by path; a lines search is of the working tree, and
  // the text typed for it would narrow the range's paths to nothing.
  if (files.mode === "lines") clearQuery();
  setMode("files");
  deselect();
  enterReview();
  if (!(await loadRange(null))) return;
  const first = files.inRange[0];
  if (first !== undefined) await select(first.path);
}

/** Back from a range to the working tree's changes, keeping the open file
    where the working tree lists it too. */
export async function leaveRange() {
  if (files.range === null) return;
  rangeShown += 1;
  files.range = null;
  files.inRange = [];
  // What failed was reading the range, which is no longer asked for.
  files.error = null;
  if (files.selected !== null && listed().some((file) => file.path === files.selected)) await loadSelected();
  else if (files.selected !== null) {
    files.selected = null;
    files.diff = null;
    files.content = null;
    fileRead += 1;
  }
}

/** Whether the tree is being narrowed by the field right now. */
export function filtering(): boolean {
  return files.mode === "files" && files.query.trim() !== "";
}

/** Whether the hits stand in for the tree right now. */
export function searchingLines(): boolean {
  return files.mode === "lines" && files.query.trim() !== "";
}

/** A path holds the query when every word of the query is in it, in any
    order: `cache mod` finds `src/cache/mod.rs`. Case does not count. */
export function matches(path: string, query: string): boolean {
  const haystack = path.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter((word) => word !== "")
    .every((word) => haystack.includes(word));
}

/** What the tree shows: the listing, narrowed by the field in files mode. */
export function visible(): FileEntry[] {
  if (!filtering()) return listed();
  return listed().filter((file) => matches(file.path, files.query));
}

export function setQuery(query: string) {
  files.query = query;
  if (files.mode === "lines") scheduleSearch();
}

export function setMode(mode: SearchMode) {
  if (files.mode === mode) return;
  files.mode = mode;
  if (mode === "lines") {
    // Lines are searched in the working tree, so a range listed in its
    // place would name files the hits are not from.
    void leaveRange();
    scheduleSearch();
  } else {
    files.hits = [];
    files.hitsTruncated = false;
  }
}

export function clearQuery() {
  files.query = "";
  files.hits = [];
  files.hitsTruncated = false;
  files.searching = false;
}

/** A chord asked for the field: switch it to the mode and hand it the keys. */
export function requestField(mode: SearchMode) {
  setMode(mode);
  files.fieldRequests += 1;
}

let searchTimer: ReturnType<typeof setTimeout> | null = null;
let searchRead = 0;

function scheduleSearch() {
  if (searchTimer !== null) clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    searchTimer = null;
    void search();
  }, SEARCH_DELAY);
}

/** Runs the lines search now. Only the latest answer lands: a slow search
    for an earlier query must not overwrite a quick one for the current. */
export async function search() {
  if (searchTimer !== null) {
    clearTimeout(searchTimer);
    searchTimer = null;
  }
  const root = watchRoot();
  const query = files.query.trim();
  if (root === null || files.mode !== "lines" || query === "") {
    files.hits = [];
    files.hitsTruncated = false;
    files.searching = false;
    return;
  }
  const read = ++searchRead;
  files.searching = true;
  try {
    const result = await core().gitGrep(root, query, files.scope);
    if (read !== searchRead) return;
    files.hits = result.hits;
    files.hitsTruncated = result.truncated;
    files.error = null;
  } catch (error) {
    if (read !== searchRead) return;
    files.hits = [];
    files.hitsTruncated = false;
    files.error = String(error);
  } finally {
    if (read === searchRead) files.searching = false;
  }
}

/** Opens a file at a line: the whole file, scrolled and marked there. */
export async function openAt(path: string, line: number) {
  await leaveRange();
  files.target = { path, line, view: "content" };
  await select(path);
}

/** Opens a file at a range of lines with a note above it, in the viewer:
    what the agent asked to show, or a reference in its output. A file git
    has not changed is not in the tree until the scope takes in everything,
    so it does. */
export async function showRange(
  path: string,
  from: number,
  to: number,
  note: string | null,
) {
  await leaveRange();
  await widen(path);
  files.target = { path, line: from, to: Math.max(from, to), note, view: "content" };
  await choose(path);
  enterReview();
}

/** Opens a file's diff in the viewer with a note above it: what the agent
    asked to show of its changes, against the last commit or in the commit
    or range `rev`. A file with no change to show opens as it is, and the
    viewer says so. */
export async function showDiff(path: string, note: string | null, rev: string | null = null) {
  await leaveRange();
  await widen(path);
  files.target = { path, line: 0, note, diff: true, rev, view: "diff" };
  await choose(path);
  enterReview();
}

/** Counts the files opened by name, so of two asked for close together the
    later is the one shown. */
let asks = 0;

/** Opens a file an answer names, in the view the user has on: its diff to
    begin with, or the file as it is when it has none, at the lines named.
    True once it is open; false when another file was asked for by name
    since, or it is no longer wanted. */
export async function showNamed(
  path: string,
  named: {
    lines: { from: number; to: number } | null;
    /** Finds what the turn did to the file, asked for one with no
        uncommitted changes. */
    turn: () => Promise<TurnChange | null>;
    /** Whether the answer is still the one on screen. */
    wanted: () => boolean;
  },
): Promise<boolean> {
  const asked = ++asks;
  const wanted = () => asked === asks && named.wanted();
  await leaveRange();
  const turn = isChanged(path) ? null : await named.turn();
  if (!wanted()) return false;
  await widen(path);
  if (!wanted()) return false;
  // Lines are pointed at in the file as it is where it has no diff: a
  // rendered page has none to mark.
  const view = named.lines !== null && turn === null && !isChanged(path) ? "content" : null;
  files.target = { path, line: named.lines?.from ?? 0, to: named.lines?.to, turn, view };
  await choose(path);
  if (!wanted()) return false;
  enterReview();
  return true;
}

/** Whether the file is known to have uncommitted changes. One renamed since
    the last commit has them under the path it had. */
export function isChanged(path: string): boolean {
  return files.changed.some((file) => file.path === path);
}

/** Whether a rename is not committed. Git names it by the path the file
    had, so any other file may be the one renamed. */
function renaming(): boolean {
  return files.changed.some((file) => file.status === "R");
}

/** Whether a file that is not among the changed ones is known to have no
    uncommitted changes. */
export function knownClean(): boolean {
  return files.readFrom !== null && files.readFrom === watchRoot() && !renaming();
}

/** Lists every file when `path` is not among the changed ones. */
async function widen(path: string) {
  if (files.scope !== "all" && !isChanged(path)) await setScope("all");
}

/** Selects the file the agent named. One the listing does not have yet,
    made since the tree was last read, is looked for once more in a fresh
    read; one it still lacks the viewer says it cannot show. */
async function choose(path: string) {
  await select(path);
  if (selectedEntry() !== null) return;
  await refresh();
  await select(path);
  if (selectedEntry() !== null) return;
  cannotShow(
    path,
    `Git doesn't list this file in ${lastSegment(watchRoot() ?? "")}, so it can't be shown here.`,
  );
}

/** Resolves once the tree for the root on screen has been read. A change
    of project, session or followed checkout clears the tree and reads it
    again after the change lands, so what opens a file waits for that
    rather than choosing from a tree about to be cleared. */
export async function settled(): Promise<void> {
  await tick();
  await reading;
}

/** Says in the viewer that a file the agent asked to open cannot be shown,
    and why, in place of any file. The keyboard stays where it was: there
    is nothing in the tree to put it on. */
export function cannotShow(path: string, why: string) {
  deselect();
  files.unshown = { path, why };
  const focus = layout.focus;
  enterReview();
  layout.focus = focus;
}

/** The user picked a file in the tree: what an agent asked to show of it,
    a place or a commit's change, gives way to the file as it is now. */
export async function pickFile(path: string) {
  files.target = null;
  await select(path);
}

export function changedCount() {
  return files.changed.length;
}

export function selectedEntry(): FileEntry | null {
  if (files.selected === null) return null;
  return listed().find((file) => file.path === files.selected) ?? null;
}

/** A file has a diff to show if git changed it and it is not binary, or
    the agent asked for its change in a commit or range. */
export function canDiff(entry: FileEntry | null): boolean {
  if (revOf(entry) !== null || turnOf(entry) !== null) return entry?.binary !== true;
  return entry !== null && entry.status !== null && entry.binary !== true;
}

/** The commit or range the agent asked to see the file's change in, when
    it is this file the viewer was asked for. */
export function revOf(entry: FileEntry | null): string | null {
  if (entry === null || files.target?.path !== entry.path) return null;
  return files.target.rev ?? null;
}

/** What the turn that named the file did to it, while that is its diff: the
    file has no uncommitted changes of its own. */
export function turnOf(entry: FileEntry | null): TurnChange | null {
  if (entry === null || files.range !== null || files.target?.path !== entry.path) return null;
  return isChanged(entry.path) ? null : (files.target.turn ?? null);
}

/** The range a revision the agent named stands for: `from..to` between
    two commits, an end left out being the head, and anything else one
    commit. The tool server has refused any it cannot read. */
export function rangeOfRev(rev: string | null): GitRange | null {
  if (rev === null) return null;
  const ends = rev.split("..");
  if (ends.length === 1) return { type: "commit", sha: rev };
  return { type: "between", from: ends[0] || "HEAD", to: ends.slice(1).join("..") || "HEAD" };
}

/** A file can be shown rendered if it is a Markdown document still there. */
export function canRender(entry: FileEntry | null): boolean {
  return (
    entry !== null &&
    files.range === null &&
    entry.status !== "D" &&
    entry.binary !== true &&
    /\.(md|markdown)$/i.test(entry.path)
  );
}

/** A file can be previewed if the app renders its kind: Markdown, HTML, a
    Mermaid diagram or SVG, still there. A page is drawn as one presented
    by an agent is. */
export function canPreview(entry: FileEntry | null): boolean {
  return (
    entry !== null &&
    files.range === null &&
    entry.status !== "D" &&
    entry.binary !== true &&
    /\.(md|markdown|html?|mmd|mermaid|svg)$/i.test(entry.path)
  );
}

/** A binary file the viewer shows as a picture rather than declining: an
    image or a PDF, by its extension, read where it is. The listing says of
    a changed file whether it is binary, and what was read of any other. */
export function isPicture(entry: FileEntry | null): boolean {
  return (
    entry !== null &&
    files.range === null &&
    entry.status !== "D" &&
    (entry.binary === true ||
      (entry.binary === undefined && files.selected === entry.path && files.content?.binary === true)) &&
    /\.(png|jpe?g|gif|webp|bmp|pdf)$/i.test(entry.path)
  );
}

/** The folder of the tree, on the machine the project is on. */
export function treeRoot(): string | null {
  const root = watchRoot();
  return root === null ? null : pathOn(root).replace(/[\\/]+$/, "");
}

/** A file of the tree, absolute, on the machine the project is on. */
export function absolute(path: string): string | null {
  const root = treeRoot();
  return root === null ? null : `${root}/${path}`;
}

/** The views the selected file has, in the order the chord walks them. */
export function views(entry = selectedEntry()): View[] {
  // A range's files are read only as its diff: the working tree holds
  // them as they are now, not as the range left them.
  if (files.range !== null) return ["diff"];
  const own: View[] = [];
  if (canDiff(entry)) own.push("diff");
  // Nothing is left of a deleted file but its diff.
  if (entry?.status !== "D" || own.length === 0) own.push("content");
  if (canPreview(entry)) own.push("rendered");
  return own;
}

/** The view asked for with the place on screen, else the one the user
    picked. */
export function chosenView(): View {
  const target = files.target;
  if (target?.view && target.path === files.selected) return target.view;
  return pickedView();
}

/** The view the user picked, with a rendered view that was chosen for
    another file, of a kind that does not carry, read as the diff. */
export function pickedView(): View {
  if (
    files.view === "rendered" &&
    files.renderedFor !== files.selected &&
    !canRender(selectedEntry())
  )
    return "diff";
  return files.view;
}

/**
 * What the viewer actually renders. A view the file does not have falls
 * to the richest one it does rather than showing an empty diff, so
 * widening the scope never lands you on a blank pane: a Markdown file
 * with no diff opens rendered, a changed code file on its diff, anything
 * else as content.
 */
export function effectiveView(): View {
  const entry = selectedEntry();
  const own = views(entry);
  const chosen = chosenView();
  if (own.includes(chosen)) return chosen;
  if (canRender(entry)) return "rendered";
  return own[0];
}

async function loadSelected() {
  const root = watchRoot();
  const entry = selectedEntry();
  const read = ++fileRead;
  if (root === null || entry === null) {
    files.diff = null;
    files.content = null;
    files.loading = false;
    return;
  }

  files.loading = true;
  const range = files.range === null ? null : $state.snapshot(files.range);
  try {
    const asked = range ?? rangeOfRev(revOf(entry));
    const turn = turnOf(entry);
    const diff = !canDiff(entry)
      ? null
      : turn !== null
        ? { lines: turn.lines, binary: false, truncated: turn.truncated }
        : asked === null
          ? await core().gitDiff(root, entry.path)
          : await core().gitRangeDiff(root, asked, entry.path);
    // A deleted file has a diff but nothing left to read, and a range's
    // file is read only as its diff.
    const content =
      entry.status === "D" || range !== null ? null : await core().gitContent(root, entry.path);
    if (read !== fileRead) return;
    files.diff = diff;
    files.content = content;
    files.error = null;
  } catch (error) {
    if (read === fileRead) files.error = String(error);
  } finally {
    if (read === fileRead) files.loading = false;
  }
}

/** The core saw a file the viewer shows change: what shows it reads it
    again. */
export function shownChanged() {
  files.shownReads += 1;
}

/** Puts away whatever other kind the viewer was holding: media, a plugin's
    page, or the browser. Called by whichever kind is taking the viewer, so
    only one is ever showing. */
function leaveOtherKinds() {
  files.unshown = null;
  files.media = null;
  files.picture = null;
  files.pluginView = null;
  if (browser.showing) hideBrowser();
}

export async function select(path: string) {
  if (files.target !== null && files.target.path !== path) files.target = null;
  if (files.picked !== null && files.picked.path !== path) files.picked = null;
  leaveOtherKinds();
  if (files.renderedFor !== null && files.renderedFor !== path)
    files.renderedFor = null;
  files.selected = path;
  lend(path);
  await loadSelected();
}

/** Nothing chosen: the tree shows no highlight and the viewer has nothing. */
export function deselect() {
  files.target = null;
  files.picked = null;
  leaveOtherKinds();
  files.renderedFor = null;
  files.lent.clear();
  if (files.selected === null) return;
  files.selected = null;
  files.diff = null;
  files.content = null;
  fileRead += 1;
}

/** The user selected lines of the open file with the mouse, or let the
    selection go with a click in the viewer. */
export function pick(range: { from: number; to: number } | null) {
  if (files.selected === null || range === null) {
    files.picked = null;
    return;
  }
  files.picked = {
    path: files.selected,
    from: Math.min(range.from, range.to),
    to: Math.max(range.from, range.to),
  };
}

/** Shows what the agent presented in the viewer, in place of any file. */
export function showMedia(item: MediaItem) {
  deselect();
  files.media = item;
  enterReview();
}

/** Shows an image the user sent in the viewer, in place of any file. */
export function showPicture(picture: NonNullable<typeof files.picture>) {
  deselect();
  files.picture = picture;
  enterReview();
}

/** Shows a plugin's page in the viewer, in place of any file. */
export function showPluginView(page: NonNullable<typeof files.pluginView>) {
  deselect();
  files.pluginView = page;
  enterReview();
}

/** Shows the embedded browser in the viewer, in place of any file, media or
    plugin page. */
export function showBrowser() {
  deselect();
  showBrowserView();
  enterReview();
}

/** Shows the browser, opening a tab first when none is open yet: what the
    "⋯" menu's Browser item does. */
export async function openBrowser() {
  if (ownTabs().length === 0) await openBrowserTab();
  showBrowser();
}

/** Opens a new tab and shows the browser on it: what the Browser fold's
    header action does, whatever is open already. */
export async function newBrowserTab() {
  await openBrowserTab();
  showBrowser();
}

/** Where the keyboard goes back to when the viewer closes, for a file
    opened from a name in an answer. `hold` runs before the viewer comes, and
    before it goes, and says whether what was clicked is still there to go
    back to; `focus` runs after it has gone. */
export interface WayBack {
  hold: () => boolean;
  focus: () => void;
}

let wayBack: WayBack | null = null;

/** The viewer was opened from a name in an answer: closing it leads back
    there. */
export function comeBackTo(back: WayBack | null) {
  wayBack = back;
}

/** Where closing the viewer leads the keyboard, null for the tree. */
export function leadsBackTo(): WayBack | null {
  return wayBack;
}

/** The viewer has closed: it opens on the diff the next time, and leads
    back to nothing. */
export function viewerGone() {
  files.view = "diff";
  wayBack = null;
}

/** Holds the file name to return to when the viewer gives up the keyboard.
    The name must still be in view, or have been there when the viewer took
    the conversation's place. */
export function holdViewerReturn() {
  const back = wayBack;
  return layout.mode === "reviewing" && layout.focus === "changes" && back?.hold() ? back : null;
}

/** Done reading: the file is let go and the viewer closes, if it was open. */
export function closeViewer() {
  const back = holdViewerReturn();
  putViewerAway();
  back?.focus();
}

/** The viewer closes for what is not the user's reading being done, such as
    a switch of session: the keyboard is not led back anywhere. */
export function putViewerAway() {
  deselect();
  viewerGone();
  exitReview();
  unfollow();
}

export async function setScope(scope: Scope) {
  await leaveRange();
  files.scope = scope;
  if (scope === "all" && !files.everythingLoaded) await refresh();

  // Narrowing the scope can drop the open file out of the list.
  if (
    files.selected !== null &&
    !listed().some((file) => file.path === files.selected)
  ) {
    files.selected = null;
    files.diff = null;
    files.content = null;
    fileRead += 1;
  }
}

export function setView(view: View) {
  if (files.target?.view) files.target.view = null;
  files.view = view;
  files.renderedFor = view === "rendered" ? files.selected : null;
}

/** The view the view key goes to, null while the file has only one. */
export function nextView(): View | null {
  const own = views();
  if (own.length < 2) return null;
  return own[(own.indexOf(effectiveView()) + 1) % own.length];
}

/** The chord walks the views the file has, round and round. */
export function toggleView() {
  const next = nextView();
  if (next !== null) setView(next);
}

/** The scope the scope key goes to. */
export function nextScope() {
  return files.scope === "changed" ? "all" : "changed";
}

export function toggleScope() {
  return setScope(nextScope());
}

/** A folder row of the tree: its path, and the chain of folders it stands
    for when the tree compressed several into it. */
type Folder = { path: string; hasChange: boolean; opens?: boolean; chain?: string[] };

function members(node: Folder): string[] {
  return node.chain ?? [node.path];
}

export function isOpen(node: Folder): boolean {
  // A narrowed tree is all matches: every folder on the way to one is open,
  // or the match would be hidden by a fold.
  if (filtering()) return true;
  const paths = members(node);
  if (paths.some((path) => files.lent.has(path))) return true;
  if (paths.some((path) => files.collapsed.has(path))) return false;
  if (paths.some((path) => files.expanded.has(path))) return true;
  return node.opens ?? node.hasChange;
}

/** Folds or opens a folder as you asked, and keeps that for the project.
    Every folder of a compressed row takes the choice, so it holds when the
    tree later shows them apart. */
export function toggleDir(node: Folder) {
  const next = !isOpen(node);
  for (const path of members(node)) {
    files.lent.delete(path);
    files.expanded.delete(path);
    files.collapsed.delete(path);
    (next ? files.expanded : files.collapsed).add(path);
  }
  saveFolds();
}

/** Closes every folder of the tree: the ones you opened, the ones on the
    way to the selected file, and the ones open of themselves for what
    changed beneath them, as the tree settles those. */
export function collapseAll() {
  files.lent.clear();
  files.expanded.clear();
  const close = (nodes: TreeNode[]) => {
    for (const node of nodes) {
      if (!node.dir) continue;
      if (node.opens) for (const path of members(node)) files.collapsed.add(path);
      close(node.children);
    }
  };
  close(buildTree(listed()));
  saveFolds();
}

function ancestors(path: string): string[] {
  const segments = path.split("/");
  segments.pop();
  const found: string[] = [];
  let prefix = "";
  for (const segment of segments) {
    prefix = prefix === "" ? segment : `${prefix}/${segment}`;
    found.push(prefix);
  }
  return found;
}

/** Shows every folder on the way to the selected file open, without
    changing what is kept, so a selection is never hidden and the folds you
    chose come back once it moves on. */
function lend(path: string) {
  files.lent.clear();
  for (const prefix of ancestors(path)) files.lent.add(prefix);
}

/** Opens every folder on the way to a path and keeps them open: for a file
    or folder you just made or moved there. */
export function reveal(path: string) {
  for (const prefix of ancestors(path)) {
    files.collapsed.delete(prefix);
    files.expanded.delete(prefix);
    files.expanded.add(prefix);
  }
  saveFolds();
}

export function basename(path: string) {
  return lastSegment(path);
}

/** Called when the tree to show changes: none of the old one applies, and
    the folds are the ones kept for the project open now. */
export function clear() {
  treeRead += 1;
  fileRead += 1;
  files.changed = [];
  files.readFrom = null;
  files.everything = [];
  files.everythingLoaded = false;
  statusVersion = null;
  filesVersion = null;
  listing = [];
  rangeShown += 1;
  files.range = null;
  files.inRange = [];
  files.selected = null;
  files.renderedFor = null;
  files.diff = null;
  files.content = null;
  files.error = null;
  files.loading = false;
  // Editor mode lists every file; agent mode starts on what changed.
  files.scope = layout.mode === "editing" ? "all" : "changed";
  files.query = "";
  files.mode = "files";
  files.hits = [];
  files.hitsTruncated = false;
  files.searching = false;
  files.target = null;
  files.unshown = null;
  files.picture = null;
  files.pluginView = null;
  loadFolds();
}
