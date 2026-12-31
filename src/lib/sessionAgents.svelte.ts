/**
 * The agent each session works as, picked on the composer's chip: by the
 * row's key while the row is open, and by the conversation's id once it is
 * known, so that a session resumed or reopened, after a restart too, shows
 * the agent and starts reading only as it was. The newest few hundred are
 * kept.
 *
 * The agent's text goes ahead of the next message the user sends, once;
 * the conversation holds it from then on, so a resumed session is not told
 * again. A session another started as an agent has the text in its prompt,
 * and starts at the agent's effort. An installed agent that runs as itself
 * is told nothing: its harness is started as it, on every run of the
 * session, by the name kept with it.
 *
 * Apart from that, the last agent picked is kept for each purpose a pick
 * is made for: the composer's own, and a plugin's ask card for a review,
 * which starts on its own last pick and leaves the composer's as it was.
 * The palette's new session keeps its own last pick for each project,
 * which the next new session there starts as.
 */

import { limitsChanged } from "$lib/limitsChange";
import { windowStorage } from "$lib/windowStorage";
import type { HarnessId } from "$lib/core";
import { agentNote, agentNoteReadsOnly } from "$lib/instructions";

/** What a session is kept working as: the agent's key and title, whether
    it still reads only, which picking another mode ends, and, for one that
    runs as itself, the harness that runs it and the name it goes by. */
export interface SessionAgent {
  key: string;
  title: string;
  readsOnly: boolean;
  runsAs?: RunsAs;
}

/** An installed agent that runs as itself: its harness, and the name that
    harness starts it by. */
export interface RunsAs {
  harness: HarnessId;
  name: string;
}

/** What a pick or a start takes of an agent. */
interface Picked {
  key: string;
  title: string;
  readsOnly: boolean;
  runsAs?: string;
  harness?: HarnessId;
}

function kept(agent: Picked): SessionAgent {
  return {
    key: agent.key,
    title: agent.title,
    readsOnly: agent.readsOnly,
    ...(agent.runsAs === undefined || agent.harness === undefined
      ? {}
      : { runsAs: { harness: agent.harness, name: agent.runsAs } }),
  };
}

const KEY = "chord.sessionAgents";
const LAST_KEY = "chord.lastAgents";
const PICKED_KEY = "chord.pickedAgents";
const MOST = 500;

/** What each purpose a pick is made for last picked. */
export type AgentPurpose = "composer" | "review";

const byRow = $state<Record<string, SessionAgent | null>>({});
/** The note that goes ahead of the row's next message of the user's. */
const ahead = new Map<string, string>();
/** The effort a started row's first run starts at, its agent's. */
const startsAt = new Map<string, string>();
/** The effort a start named for the row's first run, which goes before
    its agent's. */
const startsOwn = new Map<string, string>();
let byId: Map<string, SessionAgent> | null = null;
/** The agent last picked for a new session in each project, by its key,
    or null where none was: the window's own memory, kept between runs on
    this machine. */
const picked = $state<{ byProject: Record<string, string | null> }>({ byProject: {} });

function isAgent(value: unknown): value is SessionAgent {
  if (typeof value !== "object" || value === null) return false;
  const kept = value as Record<string, unknown>;
  const runsAs = kept.runsAs as Record<string, unknown> | undefined;
  return (
    typeof kept.key === "string" &&
    typeof kept.title === "string" &&
    typeof kept.readsOnly === "boolean" &&
    (runsAs === undefined ||
      (typeof runsAs === "object" &&
        runsAs !== null &&
        typeof runsAs.harness === "string" &&
        typeof runsAs.name === "string"))
  );
}

function read(): Map<string, SessionAgent> {
  if (byId !== null) return byId;
  byId = new Map();
  try {
    const raw = windowStorage.getItem(KEY);
    const stored: unknown = raw === null ? null : JSON.parse(raw);
    if (Array.isArray(stored))
      for (const entry of stored)
        if (Array.isArray(entry) && typeof entry[0] === "string" && isAgent(entry[1])) byId.set(entry[0], entry[1]);
  } catch {
    // None is kept, then: each session starts with no agent.
  }
  return byId;
}

function write(kept: Map<string, SessionAgent>) {
  while (kept.size > MOST) kept.delete(kept.keys().next().value as string);
  try {
    windowStorage.setItem(KEY, JSON.stringify([...kept]));
  } catch {
    // Non-fatal: the agents do not outlast the window.
  }
}

function keepById(id: string, agent: SessionAgent | null) {
  const kept = read();
  kept.delete(id);
  if (agent !== null) kept.set(id, agent);
  write(kept);
  limitsChanged();
}

/** The agent the row's session works as, or null for none: the one picked
    on the row, else the one its conversation was kept with. */
export function agentOfRow(key: string, id: string | null): SessionAgent | null {
  if (key in byRow) return byRow[key];
  return id === null ? null : (read().get(id) ?? null);
}

/** The name the row's session on `harness` is started as, where its agent
    is one of that harness's own that runs as itself, or null. */
export function runsAsOn(key: string, id: string | null, harness: HarnessId): string | null {
  const runsAs = agentOfRow(key, id)?.runsAs;
  return runsAs !== undefined && runsAs.harness === harness ? runsAs.name : null;
}

/** The row's session works as `agent` from its next message, or as none,
    which is picked only before its first: the conversation is told of the
    agent with that message, unless it runs as itself. */
export function pickAgent(key: string, id: string | null, agent: (Picked & { text: string }) | null) {
  const picked = agent === null ? null : kept(agent);
  byRow[key] = picked;
  if (id !== null) keepById(id, picked);
  if (agent !== null && picked?.runsAs === undefined)
    ahead.set(key, agentNote(agent.title, agent.text, agent.readsOnly));
  else ahead.delete(key);
}

/** The row's session was started as `agent`, which its prompt tells it
    of: it starts at `effort`, where that is not null, and reading only as
    the agent does. */
export function startAs(key: string, agent: Picked, effort: string | null) {
  byRow[key] = kept(agent);
  ahead.delete(key);
  if (effort !== null) startsAt.set(key, effort);
  else startsAt.delete(key);
}

/** The row's first run starts at `effort`, its agent's, or at the
    session's own where that is null. */
export function startAtEffort(key: string, effort: string | null) {
  if (effort !== null) startsAt.set(key, effort);
  else startsAt.delete(key);
}

/** The row's first run starts at `effort`, the one its starter named, or
    at what its agent and the account say where that is null. */
export function startAtOwnEffort(key: string, effort: string | null) {
  if (effort !== null) startsOwn.set(key, effort);
  else startsOwn.delete(key);
}

/** The effort the row's starter named for its first run, or null. */
export function ownStartsAt(key: string): string | null {
  return startsOwn.get(key) ?? null;
}

/** The effort the row's agent has its session start at, or null for the
    session's own. */
export function agentStartsAt(key: string): string | null {
  return startsAt.get(key) ?? null;
}

/** The row's session reads only or no longer does, by the user's choice of
    mode or the agent's: kept with its agent, and said in its note where
    that is still to be sent. */
export function agentReadsOnly(key: string, id: string | null, on: boolean) {
  const agent = agentOfRow(key, id);
  if (agent === null || agent.readsOnly === on) return;
  const changed = { ...agent, readsOnly: on };
  byRow[key] = changed;
  if (id !== null) keepById(id, changed);
  const note = ahead.get(key);
  if (note !== undefined) ahead.set(key, agentNoteReadsOnly(note, on));
}

/** The row's conversation is now known by `id`, where it was known by
    `before`, or by none: the agent picked on the row is kept by it, else
    the one the conversation was kept with by `before`. */
export function agentIdentified(key: string, id: string, before: string | null) {
  if (key in byRow) keepById(id, byRow[key]);
  else if (before !== null) {
    const kept = read().get(before);
    if (kept !== undefined) keepById(id, kept);
  }
}

/** The row at `from`, null for one still to be made, moves to the
    conversation `to`: the agent picked on the row goes with it, else the one
    `to` was kept with, else that of `from`. */
export function agentGoesOn(key: string | null, from: string, to: string) {
  const next = key !== null && key in byRow ? byRow[key] : (read().get(to) ?? read().get(from) ?? null);
  if (key !== null && next !== null) byRow[key] = next;
  if (next !== null || read().has(to)) keepById(to, next);
}

/** The conversations kept with an agent. */
export function agentConversations(): Iterable<string> {
  return read().keys();
}

/** Until a conversation has an id, only the row knows its role and first effort. */
export function firstRole(key: string) {
  return {
    agent: agentOfRow(key, null),
    note: ahead.get(key) ?? null,
    effort: agentStartsAt(key),
    own: ownStartsAt(key),
  };
}

export function restoreFirstRole(key: string, harness: HarnessId, role: ReturnType<typeof firstRole>): boolean {
  if (!role || (role.agent !== null && (!isAgent(role.agent) ||
      (role.agent.runsAs && role.agent.runsAs.harness !== harness))) ||
      [role.note, role.effort, role.own].some(value => value !== null && typeof value !== "string")) return false;
  byRow[key] = role.agent;
  if (role.note !== null) ahead.set(key, role.note);
  startAtEffort(key, role.effort);
  startAtOwnEffort(key, role.own);
  return true;
}

/** The note to send ahead of the row's next message, given once. */
export function agentAhead(key: string): string | null {
  const note = ahead.get(key);
  if (note === undefined) return null;
  ahead.delete(key);
  return note;
}

/** Whether the row's agent is still to be told: picked, and nothing sent
    since. */
export function agentWaits(key: string): boolean {
  return ahead.has(key);
}

/** Puts the note back for a message that never reached the agent, unless
    another was picked since. */
export function agentAheadBack(key: string, note: string) {
  if (!ahead.has(key)) ahead.set(key, note);
}

/** The row is closed: what it picked stays kept by its conversation. */
export function forgetAgentRow(key: string) {
  delete byRow[key];
  ahead.delete(key);
  startsAt.delete(key);
}

/** The last pick for each purpose: an agent's key, or null where none was
    picked on purpose. A purpose with no entry was never picked for. */
function readLast(): Partial<Record<AgentPurpose, string | null>> {
  try {
    const raw = windowStorage.getItem(LAST_KEY);
    const stored: unknown = raw === null ? null : JSON.parse(raw);
    if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return {};
    return Object.fromEntries(Object.entries(stored).filter(([, key]) => typeof key === "string" || key === null));
  } catch {
    return {};
  }
}

/** The agent last picked for `purpose`, by its key, or null for none. */
export function lastAgent(purpose: AgentPurpose): string | null {
  return readLast()[purpose] ?? null;
}

/** The agent last picked for `purpose`, by its key; null where none was
    picked, and undefined where nothing was picked for it yet. */
export function lastPick(purpose: AgentPurpose): string | null | undefined {
  return readLast()[purpose];
}

/** `key` is the agent last picked for `purpose`, or null for none. */
export function keepLastAgent(purpose: AgentPurpose, key: string | null) {
  const last = readLast();
  last[purpose] = key;
  try {
    windowStorage.setItem(LAST_KEY, JSON.stringify(last));
  } catch {
    // Non-fatal: the pick does not outlast the window.
  }
}

/** The agent last picked for a new session in a project, by its key; null
    where none was, or where none was picked there yet. */
export function agentPickedIn(project: string): string | null {
  return picked.byProject[project] ?? null;
}

/** `key` is the agent last picked for a new session in a project, or null
    for none. */
export function pickAgentIn(project: string, key: string | null) {
  if ((picked.byProject[project] ?? null) === key) return;
  picked.byProject[project] = key;
  try {
    windowStorage.setItem(PICKED_KEY, JSON.stringify(picked.byProject));
  } catch {
    // Non-fatal: the pick does not survive a restart.
  }
}

/** The projects an agent was picked in for a new session. */
export function projectsPickedIn(): string[] {
  return Object.keys(picked.byProject);
}

/** The picks kept from the last run. One that does not read is dropped. */
export function loadPickedAgents() {
  try {
    const raw = windowStorage.getItem(PICKED_KEY);
    if (raw === null) return;
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return;
    const kept: Record<string, string | null> = {};
    for (const [project, key] of Object.entries(stored))
      if (key === null || typeof key === "string") kept[project] = key;
    picked.byProject = kept;
  } catch {
    // Nothing picked, then.
  }
}

/** Test seam: what each row and conversation works as, forgotten, and
    read again from the storage. */
export function resetSessionAgents() {
  for (const key of Object.keys(byRow)) delete byRow[key];
  ahead.clear();
  startsAt.clear();
  startsOwn.clear();
  byId = null;
}

/** Test seam. */
export function resetPickedAgents() {
  picked.byProject = {};
}
