import { demo } from "./demo/demo.svelte";
/**
 * The phone's sessions list: the list the app's Rust makes, and how the
 * screen draws it.
 *
 * By default what needs the person, a session that asks or that finished
 * unread, is pinned on top across projects as Needs you, and every other
 * session stands under its project with its machine as a tag. The view
 * menu groups by project only instead, where asking rows stay in their
 * project, and orders the projects by last used or by name. The chips
 * show one machine's sessions, and the search field narrows the list to
 * the sessions and projects whose names hold what is typed. A project with
 * nothing live or asking and nothing for a week folds under Inactive, as
 * the desktop's default.
 *
 * A machine that is away says so under its first open project, as the
 * desktop does for a remote one: asleep or offline with when it was last
 * seen and Try now, closed to other machines with how to open it, too old
 * with what to update. Its rows come from its last read, drawn dimmed. The
 * card of a machine asleep or offline can be put away; it stays away, across
 * starts too, until the machine is seen online again. While the relay is
 * not connected one line at the top says so in place of every machine's.
 *
 * Outside the demo the page stores the view and the cards put away.
 */

import { projectSummary, type ProjectActivity } from "$lib/projectSummary";
import { sessionForest, type SessionTree as Tree } from "$lib/sessionForest";
import { splitEarlier } from "$lib/sessionFold";
import { Display } from "./recovery.svelte";
import { waitWords } from "./teamRun";
import type { Tracked } from "./projects.svelte";
import type { FollowedMachine, ListedSession, Phone, SessionsList } from "./phone";

export const display = new Display();

export type Grouping = "needs" | "project";
export type Ordering = "used" | "name";

/** The list as the app last gave it, none before it has, and whether the
    app failed to give one when last asked. */
export const following = $state<{ list: SessionsList | null; failed: boolean }>({ list: null, failed: false });

export const view = $state<{
  group: Grouping;
  order: Ordering;
  /** The machine the chips show alone, by device; null for all. */
  machine: string | null;
  query: string;
  inactiveOpen: boolean;
  /** Folded projects on this phone, keyed by machine and folder. */
  folded: Record<string, boolean>;
  /** Temporary folds for the current search only. */
  searchFolds: Record<string, boolean>;
  /** The cards put away, by device and last seen time. */
  putAway: Record<string, number>;
}>({ group: "needs", order: "used", machine: null, query: "", inactiveOpen: false, folded: {}, searchFolds: {}, putAway: {} });

const MAX_FOLDS = 512;
const FOLDS_KEY = "chord-phone-project-folds";
const VIEW_KEY = "chord-phone-sessions-view";
const PUT_AWAY_KEY = "chord-phone-put-away";

/** Green within this, then yellow, as the desktop's dots. */
export const GREEN_FOR = 4 * 86_400_000;
/** A project with nothing for this long folds under Inactive. */
export const INACTIVE_AFTER = 7 * 86_400_000;

/** Reads the view and the cards put away as the last run left them. A
    value of a shape this version does not know is passed over. */
export function loadView() {
  if (demo()) return;
  const folds: Record<string, boolean> = {};
  for (const [key, folded] of Object.entries(read(FOLDS_KEY))) if (folded === true) folds[key] = true;
  pruneFolds(folds);
  view.folded = folds;
  const kept = read(VIEW_KEY);
  if (kept.group === "needs" || kept.group === "project") view.group = kept.group;
  if (kept.order === "used" || kept.order === "name") view.order = kept.order;
  const putAway: Record<string, number> = {};
  for (const [device, since] of Object.entries(read(PUT_AWAY_KEY))) if (typeof since === "number") putAway[device] = since;
  view.putAway = putAway;
}

function read(key: string): Record<string, unknown> {
  try {
    const kept = JSON.parse(localStorage.getItem(key) ?? "{}") as unknown;
    return kept !== null && typeof kept === "object" && !Array.isArray(kept) ? (kept as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

function keep(key: string, value: unknown) {
  if (demo()) return;
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Kept for this run only.
  }
}

// Keep folder paths out of webview storage. The id covers the machine too.
function foldId(key: string) {
  let hash = 14695981039346656037n;
  for (let i = 0; i < key.length; i++)
    hash = BigInt.asUintN(64, (hash ^ BigInt(key.charCodeAt(i))) * 1099511628211n);
  return hash.toString(36);
}

function projectId(key: string) {
  return foldId(key.split("\n", 1)[0]) + "." + foldId(key);
}

function pruneFolds(folds: Record<string, boolean>, list?: SessionsList) {
  const devices = list?.inAccount ? new Set(list.machines.map(m => foldId(m.device))) : null;
  let kept = 0;
  let changed = false;
  for (const id of Object.keys(folds).reverse()) {
    if ((devices && !devices.has(id.split(".")[0])) || ++kept > MAX_FOLDS) {
      delete folds[id];
      changed = true;
    }
  }
  if (changed && list) keep(FOLDS_KEY, folds);
}

export function foldProjects(groups: ProjectGroup[], folded: boolean) {
  const searching = view.query.trim() !== "";
  const folds = searching ? view.searchFolds : view.folded;
  for (const group of groups) {
    if (!group.jobs && !group.trees.length && !group.earlier.length) continue;
    const id = projectId(group.key);
    if (folded) folds[id] = true;
    else delete folds[id];
  }
  if (!searching) {
    pruneFolds(folds);
    keep(FOLDS_KEY, folds);
  }
}

export function setGroup(group: Grouping) {
  view.group = group;
  keep(VIEW_KEY, { group: view.group, order: view.order });
}

export function setOrder(order: Ordering) {
  view.order = order;
  keep(VIEW_KEY, { group: view.group, order: view.order });
}

/** Shows one machine's sessions alone, or all with null. */
export function showMachine(device: string | null) {
  view.machine = device;
}

/** Takes in a new list: a machine seen online has its card shown again the
    next time it is away. */
export function take(list: SessionsList) {
  pruneFolds(view.folded, list);
  display.update(list, following.list);
  following.list = list;
  let forgot = false;
  for (const machine of list.machines) {
    if (machine.state === "online" && view.putAway[machine.device] !== undefined) {
      delete view.putAway[machine.device];
      forgot = true;
    }
  }
  if (forgot) keep(PUT_AWAY_KEY, view.putAway);
  if (view.machine !== null && !list.machines.some((machine) => machine.device === view.machine)) view.machine = null;
}

/** Follows the list the app gives until the returned function is called. */
export async function followSessions(phone: Phone, signal?: AbortSignal): Promise<() => void> {
  loadView();
  following.failed = false;
  let heard = false;
  let stop = () => {};
  try {
    stop = await phone.onSessions((list) => {
      if (signal?.aborted) return;
      heard = true;
      take(list);
    });
    const now = await phone.sessions();
    // A list the event brought meanwhile is newer.
    if (!heard && !signal?.aborted) take(now);
  } catch {
    // The event may still bring it.
    if (!signal?.aborted) following.failed = true;
  }
  return stop;
}

/** The machine's name for a sentence, or for its start. */
export function machineName(machine: FollowedMachine | undefined): string {
  return machine?.name ?? "another machine";
}

function atStart(words: string): string {
  return words === "another machine" ? "Another machine" : words;
}

/** When a session was last active: now while a turn runs, else its last
    turn, else its start. */
export function activeAt(session: ListedSession, now: number): number {
  if (session.running === true) return now;
  return session.lastTurn ?? session.started ?? 0;
}

/** What a session waits on. A computer that is away keeps no questions in
    the list, but an approval that waited for the user still does. */
export function waitsOn(session: ListedSession): ListedSession["waits"] {
  return session.waits ?? (savedWait(session) ? "permission" : null);
}

function savedWait({ held, teamRun }: ListedSession) {
  return held || teamRun?.agent !== null ? null : waitWords(teamRun.waiting);
}

/** Whether a session needs the person: it asks, or it finished unread. */
export function needsYou(session: ListedSession): boolean {
  return waitsOn(session) !== null || session.unread;
}

/** The dot's classes, as the desktop's: a ring while it asks, the accent
    while unread, green and breathing while a turn runs, green or yellow by
    how lately a live one was active, the quiet grey once it ended. A
    session of a machine away, which only its records tell, is an open
    circle. */
export function dotOf(session: ListedSession, now: number): string {
  if (waitsOn(session) !== null) return "permission";
  if (session.unread) return "unread";
  if (!session.held) return session.running ? "away working" : "away";
  if (session.running) return "live working";
  if (!session.live || (session.starter != null && session.running === false)) return "";
  return now - activeAt(session, now) <= GREEN_FOR ? "live" : "stale";
}

/** The time a row shows: now while a turn runs, else how long ago. */
export function timeWords(session: Pick<ListedSession, "running" | "lastTurn" | "started">, now: number): string {
  if (session.running === true) return "now";
  const at = session.lastTurn ?? session.started;
  if (at === null) return "";
  const minutes = Math.floor(Math.max(0, now - at) / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days}d`;
  return new Date(at).toLocaleDateString([], { month: "short", day: "numeric" });
}

/** What the second line of a row that needs the person says: what it waits
    for, or on an older machine that does not say, only on what. */
export function needsWords(session: ListedSession): string | null {
  if (session.waits === "unknown") return "Needs you";
  if (session.waits !== null && session.waitsFor) return session.waitsFor;
  if (session.waits === "permission") return "Wants your permission";
  if (session.waits === "question") return "Has a question";
  const saved = savedWait(session);
  if (saved) return saved.who + saved.rest;
  if (session.unread) return "Finished";
  return null;
}

/** What a machine away says under its first open project. */
export interface Away {
  device: string;
  text: string;
  /** When it was last seen, where that says anything. */
  seen: string | null;
  tryNow: boolean;
  quiet?: boolean;
  /** It says only that the machine is asleep or offline. */
  closable: boolean;
}

export function awayOf(machine: FollowedMachine, now: number): Away | null {
  const name = machineName(machine);
  const card = (text: string, seen: boolean, closable: boolean): Away => ({
    device: machine.device,
    text,
    seen: seen ? lastSeenLine(machine.lastSeen, now) : null,
    tryNow: true,
    quiet: machine.follows === "connecting" || machine.state === "looking" || machine.state === "offline",
    closable,
  });
  if (machine.follows === "connecting") return card(`${atStart(name)} is online but isn’t answering.`, false, false);
  if (machine.state === "looking") return card(`Looking for ${name}…`, false, false);
  if (machine.state === "app_update")
    return card(`This app is too old for Chord on ${name}. Update it to see all of ${name}'s sessions here.`, false, false);
  if (machine.follows === "update")
    return card(
      `Chord on ${name} is too old to tell its sessions to this phone. Update it there to see all of them here.`,
      false,
      false,
    );
  if (machine.state === "asleep")
    return card(`${atStart(name)} is asleep. Its sessions wait there and come back when it wakes.`, true, true);
  if (machine.state === "offline")
    return card(
      `${atStart(name)} is offline.`,
      true,
      true,
    );
  if (machine.state === "closed")
    return card(
      `${atStart(name)} doesn't let other machines open it. To see all its sessions here, turn it on there: Settings › Your machines › Use this machine from my others.`,
      false,
      false,
    );
  return null;
}

/** When a machine was last seen: the time of day where that was today,
    else how long ago. */
export function lastSeenLine(seconds: number, now: number): string | null {
  if (seconds <= 0) return null;
  const seen = new Date(seconds * 1000);
  if (seen.toDateString() === new Date(now).toDateString())
    return `Last seen ${seen.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
  const days = Math.max(1, Math.round((now - seconds * 1000) / 86_400_000));
  return days === 1 ? "Last seen yesterday" : `Last seen ${days} days ago`;
}

/** The line at the top while the relay is not connected, or null. */
export function relayLine(list: SessionsList): { text: string; tryNow: boolean } | null {
  switch (list.relay.state) {
    case "connected":
      return null;
    case "starting":
    case "connecting":
    case "signed_out":
      return { text: "Reaching your machines.", tryNow: false };
    case "waiting":
      return { text: "Can't reach your machines.", tryNow: true };
    case "upgrade":
      return { text: "This app is too old to reach your machines. Update it to see all their sessions.", tryNow: false };
    default:
      return {
        text: "Opening machines through your Chord account is off for now.",
        tryNow: true,
      };
  }
}

/** A project of one machine, as the list draws it. */
export interface ProjectGroup {
  jobs?: Tracked[];
  key: string;
  name: string;
  machine: FollowedMachine | undefined;
  sessions: ListedSession[];
  trees: SessionTree[];
  earlier: SessionTree[];
  folded: boolean;
  away: Away | null;
  /** Its machine is away: its rows are drawn dimmed. */
  dim: boolean;
  activeAt: number;
}

export interface Drawn {
  needs: ListedSession[];
  needsTrees: SessionTree[];
  projects: ProjectGroup[];
  inactive: ProjectGroup[];
  relay: { text: string; tryNow: boolean } | null;
}

const byActivity = (now: number) => (a: ListedSession, b: ListedSession) =>
  activeAt(b, now) - activeAt(a, now) || a.token.localeCompare(b.token);

/** The list as the screen draws it, from the list the app gave and the
    view. */
export function drawn(
  list: SessionsList,
  shown: Pick<typeof view, "group" | "order" | "machine" | "query" | "putAway"> & Partial<Pick<typeof view, "folded" | "searchFolds">>,
  now: number,
  recovery?: Display,
  jobs: Tracked[] = [],
): Drawn {
  const machines = new Map(list.machines.map((machine) => [machine.device, machine]));
  const relay = relayLine(list);
  const query = shown.query.trim().toLowerCase();
  const matches = (session: ListedSession) =>
    query === "" ||
    (session.title ?? session.harness ?? "").toLowerCase().includes(query) ||
    session.projectName.toLowerCase().includes(query);
  // Establish reachability before search removes a matching child's starter.
  const available = list.sessions.filter(row => shown.machine === null || row.machine === shown.machine);
  const tokens = new Set(available.map(row => row.token));
  const visible = new Set<ListedSession>();
  function visit(row: SessionTree, attached: boolean) {
    const show = attached || live(row.session) || needsYou(row.session);
    if (show) visible.add(row.session);
    for (const child of row.children) visit(child, show);
  }
  for (const root of sessionForest(available))
    visit(root, root.session.starter == null || tokens.has(root.session.starter));
  const sessions = available
    .filter(session => visible.has(session))
    .filter(matches)
    .sort(byActivity(now));

  const pinned = shown.group === "needs";
  const needs = pinned ? sessions.filter(needsYou) : [];
  const groups = new Map<string, ProjectGroup>();
  const away = (machine: FollowedMachine | undefined) => {
    if (machine === undefined || relay !== null || recovery?.pending(machine.device)) return null;
    const card = awayOf(machine, now);
    if (card === null || (card.closable && shown.putAway[machine.device] === machine.lastSeen)) return null;
    return card;
  };
  for (const session of sessions) {
    const key = sessionKeyOfProject(session);
    let group = groups.get(key);
    if (group === undefined) {
      const machine = machines.get(session.machine);
      group = {
        key,
        name: session.projectName,
        machine,
        sessions: [],
        trees: [],
        earlier: [],
        folded: (query ? shown.searchFolds : shown.folded)?.[projectId(key)] === true,
        away: away(machine),
        dim: machine !== undefined && machine.follows !== "held" && !recovery?.pending(machine.device),
        activeAt: 0,
      };
      groups.set(key, group);
    }
    group.activeAt = Math.max(group.activeAt, activeAt(session, now));
    if (!(pinned && needsYou(session))) group.sessions.push(session);
  }
  for (const row of jobs) {
    const { job, at } = row;
    const machine = machines.get(row.machine);
    if (!machine || (shown.machine !== null && shown.machine !== row.machine)) continue;
    if (query && ![job.name, job.text].some(s => s?.toLowerCase().includes(query))) continue;
    const key = row.machine + "\n" + job.project;
    const group: ProjectGroup = groups.get(key) ?? {
      key, name: job.name, machine, sessions: [], trees: [], earlier: [],
      folded: (query ? shown.searchFolds : shown.folded)?.[projectId(key)] === true,
      away: away(machine), dim: machine.follows !== "held", activeAt: at,
    };
    (group.jobs ??= []).push(row);
    group.activeAt = Math.max(group.activeAt, at);
    if (group.away && machine.state === "asleep" && job.state === "cloning") {
      group.away = { ...group.away, closable: false, text: machineName(machine) +
        (job.text ? " is asleep. The clone and your message wait there." : " is asleep. The clone waits there.") };
    }
    groups.set(key, group);
  }
  // A machine away whose card would stand under none of its projects has
  // it under its own name, while no search narrows the list.
  if (query === "")
    for (const machine of list.machines) {
      if (shown.machine !== null && shown.machine !== machine.device) continue;
      if ([...groups.values()].some((group) => group.machine === machine)) continue;
      const card = away(machine);
      if (card === null) continue;
      groups.set(`${machine.device}\n`, {
        key: `${machine.device}\n`,
        name: machineName(machine),
        machine: undefined,
        sessions: [],
        trees: [],
        earlier: [],
        folded: false,
        away: card,
        dim: true,
        activeAt: 0,
      });
    }

  const needsTrees: SessionTree[] = [];
  function detachPinned(nodes: SessionTree[]): SessionTree[] {
    return nodes.filter((node) => {
      node.children = detachPinned(node.children);
      if (pinned && needsYou(node.session)) {
        needsTrees.push(node);
        return false;
      }
      return true;
    });
  }
  const busy = new Set<string>();
  const wanting = new Set<string>();
  // What its machine says of a project. That one is active holds only
  // while the machine is heard, as time alone ends it.
  const inactiveThere = new Map<string, boolean>();
  for (const root of sessionForest(sessions, list.sessions)) {
    const group = groups.get(sessionKeyOfProject(root.session))!;
    group.trees.push(root);
    if (liveTree(root)) busy.add(group.key);
    if (needsTree(root)) wanting.add(group.key);
    const { inactive, held } = root.session;
    if (inactive === true || (inactive === false && held))
      inactiveThere.set(group.key, inactive && inactiveThere.get(group.key) !== false);
  }
  for (const group of groups.values()) {
    const rows = group.trees;
    const { entries, tail } = splitEarlier(rows, now, node => ({
      at: activeAt(node.session, now),
      live: live(node.session),
      keep: query !== "" || liveTree(node),
      moved: query === "" && node.session.earlier === true && !needsYou(node.session) && !node.children.some(needsTree),
    }));
    group.trees = detachPinned(entries);
    group.earlier = tail;
  }
  needsTrees.sort((a, b) => byActivity(now)(a.session, b.session));
  const ordered = [...groups.values()]
    .filter((group) => group.jobs || group.trees.length > 0 || group.earlier.length > 0 || group.away !== null)
    .sort((a, b) =>
      shown.order === "name"
        ? a.name.localeCompare(b.name) || machineName(a.machine).localeCompare(machineName(b.machine))
        : b.activeAt - a.activeAt || a.key.localeCompare(b.key),
    );
  // Prefer a project with rows over one left empty by pinning.
  const populated = new Set(ordered.filter(g => g.jobs || g.trees.length || g.earlier.length).map(g => g.machine?.device));
  const inUse = (group: ProjectGroup) => {
    if (group.jobs || query !== "" || wanting.has(group.key)) return true;
    const inactive = inactiveThere.get(group.key);
    if (inactive !== undefined) return !inactive;
    return busy.has(group.key) || now - group.activeAt <= INACTIVE_AFTER;
  };
  const active = new Set(ordered.filter(inUse).map(g => g.machine?.device));
  const activeFirst = new Set<ProjectGroup>();
  const reported = new Set<string>();
  for (const group of ordered) {
    if (!group.away) continue;
    const device = group.away.device;
    const empty = !group.jobs && !group.trees.length && !group.earlier.length;
    if (empty) group.folded = false;
    if (reported.has(device) || (empty && populated.has(device))) {
      group.away = null;
    } else if (!active.has(device)) {
      // Only inactive projects. Reserve the first slot even when folded.
      reported.add(device);
      activeFirst.add(group);
      if (group.folded) group.away = null;
    } else if (group.folded || !inUse(group)) {
      group.away = null;
    } else {
      reported.add(device);
    }
  }
  const filled = ordered.filter(group => group.jobs || group.trees.length || group.earlier.length || group.away);
  const aboveInactive = (group: ProjectGroup) => activeFirst.has(group) || inUse(group);
  return {
    needs,
    needsTrees,
    projects: filled.filter(aboveInactive),
    inactive: filled.filter((group) => !aboveInactive(group)),
    relay,
  };
}

/** Puts away a machine's card until it is next seen online. */
export function putAway(away: Away) {
  if (!away.closable) return;
  const machine = following.list?.machines.find((candidate) => candidate.device === away.device);
  if (machine === undefined) return;
  view.putAway[away.device] = machine.lastSeen;
  keep(PUT_AWAY_KEY, view.putAway);
}

let savedView: typeof view | undefined;

export function switchList(sample: boolean) {
  if (sample) savedView = $state.snapshot(view);
  resetSessions();
  if (!sample && savedView) {
    Object.assign(view, savedView);
    savedView = undefined;
  }
}

export function resetSessions() {
  display.clear();
  following.list = null;
  following.failed = false;
  view.group = "needs";
  view.order = "used";
  view.machine = null;
  view.query = "";
  view.inactiveOpen = false;
  view.putAway = {};
  view.folded = {};
  view.searchFolds = {};
  for (const key of Object.keys(expanded)) delete expanded[key];
}

/** Folds stay as the person left them for this app run. */
export const expanded = $state<Record<string, boolean>>({});
export const sessionKey = (session: ListedSession) => session.machine + "\n" + session.token;
const sessionKeyOfProject = (session: ListedSession) => session.machine + "\n" + session.project;

function live(session: ListedSession): boolean {
  return session.live || session.running === true;
}

function needsTree(node: SessionTree): boolean {
  return needsYou(node.session) || node.children.some(needsTree);
}

export function liveTree(node: SessionTree): boolean {
  return needsYou(node.session) || live(node.session) || node.children.some(liveTree);
}

/** An idle run keeps its project reachable but belongs under Done unless
    it has attention or work below it. */
export function currentChild(node: SessionTree): boolean {
  const { session, children } = node;
  return needsYou(session) || session.running === true || (session.live && session.running === null) || children.some(currentChild);
}

/** Follow the displayed tree after pinning, including folded starters.
    Finished children belong to Done, even when it is open. */
export function summaryOf(group: ProjectGroup, now: number) {
  function* activities(nodes: SessionTree[], earlier: boolean): Generator<ProjectActivity> {
    for (const { session, children } of nodes) {
      yield {
        asking: waitsOn(session) !== null,
        unread: session.unread,
        working: session.running === true,
        recent: now - activeAt(session, now) <= GREEN_FOR,
        earlier,
      };
      yield* activities(children.filter(currentChild), earlier);
    }
  }
  const roots = [...group.trees, ...group.earlier];
  const jobs = (group.jobs ?? []).map(({ job }) => ({
    working: job.state === "cloning" || job.state === "starting",
    asking: false, unread: false, recent: job.state === "ready", earlier: false,
  }));
  const summary = projectSummary([...jobs, ...activities(group.trees, false), ...activities(group.earlier, true)]);
  if (!group.dim && (jobs.length || roots.some(node => node.session.held))) return summary;
  return { ...summary, dot: "away" as const, lastActive: summary.working > 0, working: 0 };
}

export type SessionTree = Tree<ListedSession>;
export { sessionForest };
export function startedWords(children: ListedSession[]): string {
  const asking = children.filter(needsYou).length;
  const running = children.filter((session) => !needsYou(session) && session.running === true).length;
  const open = children.filter(session => !needsYou(session) && session.live && session.running === null).length;
  const done = children.length - asking - running - open;
  return [
    running ? `${running} running` : "",
    asking ? `${asking} needs you` : "",
    open ? `${open} open` : "",
    done ? `${done} done` : "",
  ].filter(Boolean).join(", ");
}
