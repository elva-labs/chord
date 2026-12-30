/**
 * A conversation taken up again goes on from its notes when it is cold and
 * large: its row starts a fresh conversation of the agent's, the same row
 * with the same name and token, and the first message it is sent that is
 * not a command carries the briefing the core wrote, the brief and list of
 * notes, how it began, its last exchanges and where its transcript is.
 * Until then the briefing is kept by the fresh conversation's id, so a
 * stop, a restart or a reload in between still briefs it. Warm or small, it is
 * resumed whole, and so is one the user asks to have whole from the row's
 * menu. The core judges which from the transcript, or a Codex
 * conversation's rollout; the window acts on it.
 * A conversation that goes on by itself once a usage limit resets goes on
 * from its notes whatever its size and rest, and so does a started one
 * whose context reached its figure, as `integrated.svelte` says.
 *
 * The fresh conversation's id is kept as going on from the old one, so
 * its row draws the old conversation's messages above its own after a
 * restart too, and what the window keeps by the old id follows it.
 */
import { windowStorage } from "$lib/windowStorage";
import type { RunBriefing, SettledRow } from "$lib/coreTypes";
import { SvelteSet } from "svelte/reactivity";
import { choseDefault } from "$lib/sessionModels";
import { switches } from "$lib/switches.svelte";
import { known } from "$lib/accounts.svelte";
import { loginUnread, readLoginStore, sessionDir } from "$lib/logins.svelte";
import { writeContinuation, onContinuationSnapshot } from "$lib/continuationStore";
import { hiddenAncestors } from "$lib/continuationVisibility";
import { joinRow, type Joined } from "$lib/oneRow";
import { hostOf } from "$lib/remotePath";
import { core, type HarnessId, type SessionContinuation, type SessionStoreData, type GoingOn } from "$lib/core";
import { logUsage } from "$lib/usageLog";
import type { Session } from "$lib/sessions.svelte";

/** The context from which the core treats a cold conversation as large. */
export const LARGE = 100_000;

/** A row's run that went on from notes: the conversation it went on from,
    that conversation's context in tokens when its transcript said, the
    briefing until a message that is not a command takes it, and whether
    anything has been said to the fresh run beyond the briefing. `heard`
    marks a run that did something for a command, which stays spoken to
    whatever becomes of the briefing. `lost` marks a run whose `from` holds
    nothing stored: there is nothing to resume whole. Its ancestry stays
    with the row. `alone` marks one whose row went on from
    nothing before it, so nothing kept by `from` moves to the fresh run.
    `id` is the fresh run's own, once known. `given` is the briefing
    once it went, which a going back to before it gives back. `sending`
    is the briefing a message has taken and is still on its way with,
    kept by the id until the message has gone, so a reload meanwhile
    still briefs the run. */
export interface Went {
  model?: string;
  from: string;
  context: number | null;
  briefing: string | null;
  spoken: boolean;
  heard?: boolean;
  lost?: boolean;
  alone?: boolean;
  id?: string;
  given?: string;
  sending?: string;
}

const SKIPPED_KEY = "chord.skippedSuccessors";
const LINEAGE_KEY = "chord.wentOn";
/** The conversations a going back started, by id, with the one each
    replaced. */
const BACK_KEY = "chord.goneBack";
/** The id each row went by right before it took the one it goes by, by
    that one. */
const TOOK_KEY = "chord.tookOver";
/** The fresh conversations whose briefing has not gone yet, by id. */
const HELD_KEY = "chord.briefings";
/** The most briefings kept. */
const HELD_MOST = 100;
/** How long a briefing is kept from when it was last written, in
    milliseconds. One kept without a time is kept until it goes. */
const HELD_FOR = 30 * 86_400_000;
/** The most ids kept in each legacy window copy. */
const LINEAGE_MOST = 500;
/** The most conversations one row's earlier messages are read from. */
const CHAIN_MOST = 8;

export const going = $state({
  /** The runs that went on, by row key, while the run lasts. */
  runs: {} as Record<string, Went>,
  /** Each conversation that went on from another, by its id, with that
      one's id. */
  lineage: {} as Record<string, string>,
  /** Each conversation that took another's place by going back to before
      its first message, or that a row left to resume whole the one it
      went on from, by its id, with that one's id. */
  back: {} as Record<string, string>,
  /** Each conversation a row took up in place of another, going on from
      its notes, going back or undoing that, or resuming whole, by its id,
      with the id the row went by right before. */
  took: {} as Record<string, string>,
});

/** What a row's run held before a going back gave its briefing back, by
    row key, while the going back can be undone. */
const beforeBack: Record<string, Pick<Went, "briefing" | "spoken" | "heard">> = {};

/** The rows whose next start resumes whole, as the user asked. */
const whole = new Set<string>();

/** Each fresh conversation whose briefing has not gone yet, by its id,
    with what its row's run held: what its next start goes on with. */
let held: Record<string, Went> | null = null;
/** When each briefing kept was last written, where that is known. */
const heldAt: Record<string, number> = {};

const externalStarts = new Map<string, { from: string; briefing?: string }>();
const graphEpoch = $state({ value: 0 });
const hostLinks = new Map<string | null, Record<string, SessionContinuation>>();
const projects = new Map<string, string>();
/** A row resumed an ancestor instead of these unavailable successors.
    They still own their history, but do not redirect requests for the ancestor. */
const skipped = new SvelteSet<string>();
const listedByHost = new Map<string | null, Set<string>>();
const listedByProject = new Map<string, Set<string>>();

/** When each conversation last had a turn, and its first, in seconds. */
function takeTimes(project: string, times: Record<string, number>, starts: Record<string, number>) {
  let reordered = false;
  const rows = rowsByHost.get(hostOf(project));
  for (const [kept, told] of [[modified, times], [begun, starts]] as const)
    for (const [id, at] of Object.entries(told)) {
      if (kept.get(id) === at) continue;
      kept.set(id, at);
      if (rows?.groupOf.has(id)) reordered = true;
    }
  if (reordered) graphEpoch.value++;
}

/** Takes the conversations the project currently lists on disk. */
export function takeListedTranscripts(project: string, ids: string[], times: Record<string, number> = {}, starts: Record<string, number> = {}) {
  load();
  takeTimes(project, times, starts);
  listedByProject.set(project, new Set(ids));
  const before = skipped.size;
  for (const id of ids) {
    projects.set(id, project);
    skipped.delete(id);
  }
  if (skipped.size !== before) saveSkipped();
}
/** What each machine's core keeps of its conversations besides the links:
    the rows they belong to, by token and project. */
interface Rows {
  groups: Map<string, string[]>;
  /** The group of each conversation that shares its token. */
  groupOf: Map<string, string>;
  place: Map<string, number>;
  detached: Record<string, string>;
  tokens: SessionStoreData["tokens"];
  forks: Set<string>;
  /** Tells one snapshot's rows from another's. */
  said: string;
}
const rowsByHost = new Map<string | null, Rows>();
const joinedByHost = new Map<string | null, { epoch: number; rows: Map<string, Joined> }>();

/** The conversations known to be of a session another one started, with
    those before and after them by their links. */
function startsIn(data: SessionStoreData): Set<string> {
  const starts = new Set([...(data.usageStarters ?? []), ...Object.keys(data.desktop?.starters ?? {})]);
  const beside = new Map<string, string[]>();
  for (const [id, link] of Object.entries(data.continuations ?? {}))
    for (const earlier of [link?.from, link?.back]) if (typeof earlier === "string") {
      beside.set(id, [...(beside.get(id) ?? []), earlier]);
      beside.set(earlier, [...(beside.get(earlier) ?? []), id]);
    }
  const pending = [...starts];
  while (pending.length > 0)
    for (const id of beside.get(pending.pop()!) ?? []) if (!starts.has(id)) {
      starts.add(id);
      pending.push(id);
    }
  return starts;
}

function takeRows(host: string | null, data: SessionStoreData) {
  const unsure = new Set(data.quarantined ?? []);
  // The list leaves a started session out, so none of the user's own is
  // joined with one: no row would lead to it.
  const starts = startsIn(data);
  const all = new Map<string, string[]>();
  for (const [id, { token, project }] of Object.entries(data.tokens)) {
    if (unsure.has(id)) continue;
    const key = `${project}\n${token}${starts.has(id) ? "\nstarted" : ""}`;
    const ids = all.get(key);
    if (ids === undefined) all.set(key, [id]);
    else ids.push(id);
  }
  const groups = new Map([...all].filter(([, ids]) => ids.length > 1));
  const groupOf = new Map<string, string>(), place = new Map<string, number>();
  for (const [key, ids] of groups) {
    ids.sort();
    for (const id of ids) groupOf.set(id, key);
  }
  for (const ids of Object.values(data.mine))
    ids.forEach((id, at) => { if (groupOf.has(id)) place.set(id, at); });
  const detached = data.desktop?.detached ?? {};
  const forks = new Set(Object.keys(data.forks ?? {}).filter((id) => groupOf.has(id)));
  const said = [
    ...[...groups].map(([key, ids]) => `${key}\t${ids.map((id) => `${id} ${place.get(id) ?? ""}`).join("\t")}`),
    ...[...groupOf.keys()].filter((id) => detached[id] !== undefined).map((id) => `${id} ${detached[id]}`),
    "",
    ...forks,
  ].join("\n");
  if (rowsByHost.get(host)?.said === said) return;
  rowsByHost.set(host, { groups, groupOf, place, detached, tokens: data.tokens, forks, said });
  graphEpoch.value++;
}

function linkOn(host: string | null, id: string): SessionContinuation | undefined {
  const graph = hostLinks.get(host);
  if (graph !== undefined) return graph[id];
  return going.lineage[id] === undefined && going.back[id] === undefined && going.took[id] === undefined ? undefined : entryOf(id);
}

/** The conversations of the session of `id`, itself among them. */
export function conversationsOf(project: string, id: string): readonly string[] {
  const rows = rowsByHost.get(hostOf(project));
  return rows?.groups.get(rows.groupOf.get(id) ?? "") ?? [id];
}

/** The previous conversation in the run, without joins inferred from times. */
export function predecessorOf(project: string, id: string): string | undefined {
  load();
  void graphEpoch.value;
  const link = linkOn(hostOf(project), id);
  return link?.back ?? link?.from ?? undefined;
}

/** How conversations are to be taken in place of what the core keeps of
    them: of a row opened by hand that is open, or closed, or of the
    session's own row. */
export type Marks = ReadonlyMap<string, "open" | "closed" | null>;

/** The conversations of the token `id` has, joined as `oneRow` says, or
    only those of them `only` takes. */
function joinedFor(host: string | null, id: string, marks?: Marks, only?: (id: string) => boolean): Joined | undefined {
  const rows = rowsByHost.get(host);
  const key = rows?.groupOf.get(id);
  if (rows === undefined || key === undefined) return undefined;
  const all = rows.groups.get(key)!;
  const ids = only === undefined ? all : all.filter(only);
  const stored = (one: string) => rows.detached[one] !== undefined && rows.detached[one] === rows.tokens[one]?.token ? "closed" : null;
  const differs = ids.length !== all.length || marks !== undefined && ids.some((one) => marks.has(one) && marks.get(one) !== stored(one));
  const cached = joinedByHost.get(host);
  const kept = !differs && cached?.epoch === graphEpoch.value ? cached.rows.get(key) : undefined;
  if (kept !== undefined) return kept;
  const joined = joinRow({
    ids,
    link: (one) => linkOn(host, one),
    time: (one) => modified.get(one) ?? null,
    began: (one) => begun.get(one) ?? null,
    place: (one) => rows.place.get(one) ?? -1,
    detached: (one) => { const mark = marks?.get(one); return mark === undefined ? stored(one) : mark; },
    forked: (one) => rows.forks.has(one),
  });
  if (!differs) {
    if (cached?.epoch === graphEpoch.value) cached.rows.set(key, joined);
    else joinedByHost.set(host, { epoch: graphEpoch.value, rows: new Map([[key, joined]]) });
  }
  return joined;
}

/** Of conversations opened by hand, those that still stand apart from their
    session's own row. */
export function standingApart(project: string, marks: Marks): Set<string> {
  void graphEpoch.value;
  const host = hostOf(project);
  return new Set([...marks.keys()].filter((id) => marks.get(id) !== null && joinedFor(host, id, marks)?.marked.has(id) !== false));
}

const supported = new Set<string | null>();
const persisted = new Map<string, SessionContinuation>();
const importing = new Set<string>();
const modified = new Map<string, number>();
const begun = new Map<string, number>();

/** Whether the core still lists the conversation, independent of transcript lookup. */
function listed(id: string): boolean {
  return [...listedByHost.values(), ...listedByProject.values()].some((ids) => ids.has(id));
}

/** Takes one machine's core-owned lineage and imports legacy entries only
    where the core has never recorded that conversation. */
export function takeStoredContinuations(host: string | null, data: SessionStoreData) {
  load();
  listedByHost.set(host, new Set(Object.values(data.mine).flat()));
  for (const [project, ids] of Object.entries(data.mine))
    for (const id of ids) projects.set(id, project);
  for (const [id, token] of Object.entries(data.tokens)) projects.set(id, token.project);
  takeRows(host, data);
  if (data.continuations === undefined) {
    for (const key of importing) if (key.startsWith(`${host ?? ""}\n`)) importing.delete(key);
    supported.delete(host);
    if (hostLinks.delete(host)) graphEpoch.value++;
    return;
  }
  const previous = hostLinks.get(host);
  supported.add(host);
  const knownEntries = Object.fromEntries(Object.entries(data.continuations).filter(([, entry]) => entry !== null && typeof entry === "object" && !Array.isArray(entry) && [entry.from, entry.back, entry.took].every((value) => value === null || typeof value === "string")));

  for (const [id, entry] of Object.entries(knownEntries)) {
    for (const [record, value] of [[going.lineage, entry.from], [going.back, entry.back], [going.took, entry.took]] as const) {
      if (value === null) delete record[id];
      else record[id] = value;
    }
    persisted.set(id, { ...entry });
    importing.delete(`${host ?? ""}\n${id}`);
  }
  const batch: Record<string, SessionContinuation> = {};
  let destination: string | undefined;
  for (const id of new Set([...Object.keys(going.lineage), ...Object.keys(going.back), ...Object.keys(going.took)])) {
    const project = projects.get(id) ?? projects.get(going.lineage[id]);
    if (project !== undefined && hostOf(project) === host && data.continuations[id] === undefined && importing.has(`${host ?? ""}\n${id}`)) knownEntries[id] = entryOf(id);
    if (project === undefined || hostOf(project) !== host || data.continuations[id] !== undefined || importing.has(`${host ?? ""}\n${id}`)) continue;
    importing.add(`${host ?? ""}\n${id}`);
    projects.set(id, project);
    const entry = entryOf(id);
    persisted.set(id, entry);
    knownEntries[id] = entry;
    batch[id] = entry;
    destination ??= project;
  }
  const changed = previous === undefined || Object.keys(previous).length !== Object.keys(knownEntries).length || Object.entries(knownEntries).some(([id, entry]) => previous[id]?.from !== entry.from || previous[id]?.back !== entry.back || previous[id]?.took !== entry.took);
  hostLinks.set(host, knownEntries);
  if (changed) graphEpoch.value++;
  if (destination !== undefined) {
    const [[id, entry], ...rest] = Object.entries(batch);
    writeContinuation(destination, { op: "continuation", id, ...entry, legacy: true, ...(rest.length ? { also: Object.fromEntries(rest) } : {}) });
  }
  if (changed || destination !== undefined) saveLegacy();
}

function entryOf(id: string): SessionContinuation {
  return { from: going.lineage[id] ?? null, back: going.back[id] ?? null, took: going.took[id] ?? null };
}

let loaded = false;

function load() {
  if (loaded) return;
  loaded = true;
  read(LINEAGE_KEY, going.lineage);
  read(BACK_KEY, going.back);
  read(TOOK_KEY, going.took);
  try {
    const ids: unknown = JSON.parse(windowStorage.getItem(SKIPPED_KEY) ?? "[]");
    if (Array.isArray(ids)) {
      for (const id of ids) if (typeof id === "string" && id !== "") skipped.add(id);
    }
  } catch {
    // An unreadable list leaves all successors eligible.
  }
}

function saveSkipped() {
  try {
    windowStorage.setItem(SKIPPED_KEY, JSON.stringify([...skipped]));
  } catch {
    // The window still skips unavailable successors for this run.
  }
}

/** Reads a record of ids by id into `into`. An unreadable one only means
    the earlier messages are read from the newest conversation alone, and
    a conversation gone back from is listed again. */
function read(key: string, into: Record<string, string>) {
  try {
    const kept: unknown = JSON.parse(windowStorage.getItem(key) ?? "{}");
    if (kept !== null && typeof kept === "object")
      for (const [id, from] of Object.entries(kept))
        if (typeof from === "string" && from !== "") into[id] = from;
  } catch {
    // Nothing kept is read.
  }
}

/** A briefing as it was kept, or null where it is not one. */
function heldFrom(kept: unknown): Went | null {
  if (kept === null || typeof kept !== "object") return null;
  const { from, context, briefing, spoken, heard, lost, alone } = kept as Record<string, unknown>;
  if (typeof from !== "string" || typeof briefing !== "string" || typeof spoken !== "boolean") return null;
  return {
    from,
    context: typeof context === "number" ? context : null,
    briefing,
    spoken,
    ...(heard === true ? { heard: true } : {}),
    ...(lost === true ? { lost: true } : {}),
    ...(alone === true ? { alone: true } : {}),
  };
}

function heldBriefings(): Record<string, Went> {
  if (held !== null) return held;
  held = {};
  try {
    const kept: unknown = JSON.parse(windowStorage.getItem(HELD_KEY) ?? "{}");
    const now = Date.now();
    if (kept !== null && typeof kept === "object" && !Array.isArray(kept))
      for (const [id, entry] of Object.entries(kept)) {
        const went = heldFrom(entry);
        if (went === null) continue;
        const at = (entry as { at?: unknown }).at;
        if (typeof at === "number" && Number.isFinite(at)) {
          if (now - at > HELD_FOR) continue;
          heldAt[id] = at;
        }
        held[id] = went;
      }
  } catch {
    // An unreadable record only means a run stopped before its briefing
    // went is judged again as it starts.
  }
  return held;
}

/** Keeps the run's briefing by its fresh conversation's id while it has
    not gone, and lets it go once it has. */
function hold(went: Went) {
  if (went.id === undefined) return;
  const briefings = heldBriefings();
  const briefing = went.briefing ?? went.sending ?? null;
  if (briefing === null) {
    if (!(went.id in briefings)) return;
    delete briefings[went.id];
    delete heldAt[went.id];
  } else {
    delete briefings[went.id];
    const { id: _, given: _given, sending: __, ...kept } = went;
    briefings[went.id] = { ...kept, briefing };
    heldAt[went.id] = Date.now();
  }
  const ids = Object.keys(briefings);
  for (const id of ids.slice(0, Math.max(0, ids.length - HELD_MOST))) {
    delete briefings[id];
    delete heldAt[id];
  }
  const stored = Object.fromEntries(
    Object.entries(briefings).map(([id, kept]) => [id, id in heldAt ? { ...kept, at: heldAt[id] } : kept]),
  );
  try {
    windowStorage.setItem(HELD_KEY, JSON.stringify(stored));
  } catch {
    // Kept for this run of the window only.
  }
}

/** Lets the briefing kept by the run's fresh conversation go. */
function letGo(went: Went | undefined) {
  if (went !== undefined) hold({ ...went, briefing: null });
}

function save() {
  graphEpoch.value++;
  const changes = new Map<string, Record<string, SessionContinuation>>();
  for (const id of new Set([...persisted.keys(), ...Object.keys(going.lineage), ...Object.keys(going.back), ...Object.keys(going.took)])) {
    const project = projects.get(id);
    if (project === undefined || !supported.has(hostOf(project))) continue;
    const entry = entryOf(id);
    const previous = persisted.get(id);
    if (previous?.from === entry.from && previous.back === entry.back && previous.took === entry.took) continue;
    persisted.set(id, entry);
    const graph = hostLinks.get(hostOf(project));
    if (graph) graph[id] = entry;
    const entries = changes.get(project) ?? {};
    entries[id] = entry;
    changes.set(project, entries);
  }
  for (const [project, entries] of changes) {
    const [[id, entry], ...rest] = Object.entries(entries);
    writeContinuation(project, { op: "continuation", id, ...entry, ...(rest.length ? { also: Object.fromEntries(rest) } : {}) });
  }
  saveLegacy();
}

function saveLegacy() {
  for (const [key, kept] of [
    [LINEAGE_KEY, going.lineage],
    [BACK_KEY, going.back],
    [TOOK_KEY, going.took],
  ] as const) {
    const ids = Object.keys(kept).sort((a, b) => (modified.get(a) ?? 0) - (modified.get(b) ?? 0));
    const copy = Object.fromEntries(ids.slice(-LINEAGE_MOST).map((id) => [id, kept[id]]));
    try {
      const text = JSON.stringify(copy);
      if (windowStorage.getItem(key) !== text) windowStorage.setItem(key, text);
    } catch {
      // Kept for this run of the window only.
    }
  }
}

/** What a row's start found where nothing was stored under the id it
    took up: that id, and the earlier conversation of its chain it went on
    with, or null where none of the chain was stored and it went on fresh.
    `earlier` is whether the chain held conversations before the id, and
    `notes` whether the fresh run is briefed from the session's notes. */
export interface Lost {
  id: string;
  to: string | null;
  earlier: boolean;
  notes: boolean;
}

/** The conversations each row's runs began, were not signed in to and
    answered nothing in, by row key. They hold for that row alone: the same
    conversation opened from the past sessions is asked after as any is. */
const unanswered = new Map<string, Set<string>>();

/** The row's run gave the conversation it began this id, and ended at the
    sign-in with nothing answered in it. */
export function neverAnswered(key: string, id: string) {
  unanswered.set(key, (unanswered.get(key) ?? new Set()).add(id));
}

/** What each row's latest start found missing, by row key, until read. */
const lost: Record<string, Lost> = {};

/** How a conversation is taken up. `always` goes on from the notes
    whatever its size and rest. `running` is a row whose run is up on the
    id, which is never taken as holding nothing. */
export interface TakingUp {
  always?: boolean;
  running?: boolean;
  figure?: number;
}

/**
 * Decides how a row about to start takes its conversation up again, and
 * answers the agent's id to resume, or null to start a fresh conversation,
 * which goes on from the notes where `wentOn` holds a run. A judgement that
 * fails resumes whole. With `always` the conversation goes on from its
 * notes whatever its size and rest, and the id comes back only where it
 * cannot. With `figure`, the context a started conversation goes on from
 * its notes at, one whose context has reached it goes on from them
 * however warm, where the session keeps notes.
 *
 * Where the core looked and nothing is stored under the id, the row goes
 * on with the newest conversation of its chain that is stored, judged as
 * its own would be, and the id that held nothing leaves the chain. A
 * judgement of an earlier one that fails resumes that one whole. Where
 * none is stored, the ids that held nothing leave the chain and the row
 * goes on fresh under a new id, from the notes where there are any.
 * Either way `lostAt` says so once, except for a row with no notes that
 * went on from nothing before the id, which lost nothing and starts
 * fresh. The id of a running row is resumed whole, and so is that of a
 * row under an account the window does not know.
 *
 * A fresh conversation whose briefing has not gone yet is resumed as it
 * is, and its run holds the briefing and what it went on from again. The
 * core is asked only whether it is stored: one sent nothing, not even a
 * command, holds nothing, and its briefing is let go.
 *
 * The id of a conversation whose only run was never answered, as
 * `neverAnswered` told, is taken as missing though the core cannot tell or
 * could not be asked, as an older one on another machine. It lost nothing,
 * and nothing is said of it. The same goes for each such one before it, as
 * every run of a session that failed to sign in leaves one under its token.
 */
export async function takeUp(session: Session, how: TakingUp = {}): Promise<string | null> {
  const from = session.resumedFrom;
  if (from !== null) projects.set(from, session.project);
  const always = how.always === true;
  delete going.runs[session.key];
  delete lost[session.key];
  if (from === null) {
    const earlier = externalStarts.get(session.key);
    if (earlier !== undefined) goOnFromElsewhere(session, earlier.from, earlier.briefing);
    return null;
  }
  const never = unanswered.get(session.key)?.has(from) === true && how.running !== true;
  if (!always && whole.delete(session.key) && !never) {
    logUsage(session, "resume", { from, whole: true, asked: true });
    return from;
  }
  const kept = heldBriefings()[from];
  const holding = (went: Went) => {
    going.runs[session.key] = { ...went, id: from };
    logUsage(session, "resume", { from, whole: true, briefingHeld: true });
    return from;
  };
  if (never) {
    const judged = await judge(session, from, always).catch(() => null);
    if (kept !== undefined) letGo({ ...kept, id: from });
    const nothing = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    return await takeUpStored(session, from, judged?.missing === true ? judged : nothing, always, true);
  }
  try {
    if (session.switchFromNotes && !switches.notes) {
      session.switchFromNotes = false;
      session.arrivedWhole = true;
    }
    const switched = session.switchFromNotes;
    const judged = await judge(session, from, always || switched === true);
    if (switched && (!judged.goesOn || !judged.briefing))
      throw new Error("Could not read the notes for this move. Try again.");
    delete session.switchFromNotes;
    // Under an account the window does not know, the core looked in the
    // agent's own folder, which says nothing of the account's.
    const missing = judged.missing === true && how.running !== true && known(session.account);
    if (kept !== undefined && !missing) return holding(kept);
    if (kept !== undefined) letGo({ ...kept, id: from });
    if (judged.missing !== true) {
      if (switched !== undefined && !always)
        return took(session, from, switched ? judged : { ...judged, goesOn: false }, false, { switched: true });
      const goes = judged.goesOn && judged.briefing !== null;
      if (!always && !goes && how.figure !== undefined && judged.context !== null && judged.context >= how.figure) {
        const atFigure = await judgeAtFigure(session, from).catch(() => null);
        if (atFigure?.notes === true) return took(session, from, atFigure.judged, false, { atFigure: true });
      }
      return took(session, from, judged, always);
    }
    if (missing) return await takeUpStored(session, from, judged, always);
    logUsage(session, "resume", { from, whole: true, missing: true, ...(always ? { afterLimit: true } : {}) });
    return from;
  } catch (error) {
    if (session.switchFromNotes) throw error;
    return kept === undefined ? from : holding(kept);
  }
}

async function judge(session: Session, id: string, always: boolean): Promise<GoingOn> {
  if (loginUnread(session)) await readLoginStore(session.project);
  return core().goingOn({
    agent: session.agent,
    project: session.project,
    cwd: session.startIn ?? undefined,
    session: id,
    configDir: sessionDir(session),
    token: session.token,
    ...(always ? { always: true } : {}),
  });
}

/** Acts on the judgement of a conversation that is stored. */
function took(session: Session, from: string, judged: GoingOn, always: boolean, extra: Record<string, unknown> = {}) {
  if (session.model === null && session.workflow === null && session.profile === null && judged.model && !choseDefault(from, session.agent))
    session.model = judged.model;
  const goes = judged.goesOn && judged.briefing !== null;
  logUsage(session, "resume", {
    from,
    whole: !goes,
    context: judged.context,
    idle: judged.idle,
    ...(always ? { afterLimit: true } : {}),
    ...extra,
  });
  if (!goes) return from;
  keepBriefing(session, from, judged);
  return null;
}

/** What the core judges of the conversation `id` of a row whose run
    reached its figure: the briefing to go on with whatever its size and
    rest, and whether the session keeps notes to go on from, a brief, a
    note or an item. One that keeps none compacts instead. */
export async function judgeAtFigure(session: Session, id: string): Promise<{ judged: GoingOn; notes: boolean }> {
  const [kept, judged] = await Promise.all([
    core().notesKept(session.project, session.token, false),
    judge(session, id, true),
  ]);
  const notes = kept.brief || kept.standing > 0 || kept.open > 0;
  return { judged, notes: notes && judged.missing !== true && judged.briefing !== null };
}

/** The row's run goes on from its notes now, from the conversation `from`
    whose context reached its figure, with what the core judged of it. */
export function goOnAtFigure(session: Session, from: string, judged: GoingOn) {
  projects.set(from, session.project);
  keepBriefing(session, from, judged);
}

function keepBriefing(session: Session, from: string, judged: GoingOn) {
  going.runs[session.key] = {
    from, context: judged.context, briefing: judged.briefing, spoken: false,
    ...(judged.model ? { model: judged.model } : {}),
  };
}

/** A fresh local session goes on from another machine's known conversation.
    Its first prompt already carries the briefing. */
export function goOnFromElsewhere(session: Session, from: string, briefing?: string) {
  externalStarts.set(session.key, { from, briefing });
  projects.set(from, session.project);
  going.runs[session.key] = { from, context: null, briefing: null, spoken: true, ...(briefing === undefined ? {} : { given: briefing }) };
}

/** The fresh run the row went on with at its figure is up: the usage log
    counts the conversation `from` as gone on from. */
export function wentOnAtFigure(session: Session, from: string, judged: GoingOn) {
  logUsage(session, "resume", { from, whole: false, context: judged.context, idle: judged.idle, atFigure: true });
}

/** Takes up the newest stored conversation of the chain `missing` ends,
    or goes on fresh, from the notes `judged` holds, where none is. With
    `never` the conversation was never answered, and is passed over without
    a word, as is each earlier one the row's runs left so. Under an account
    the window does not know, the core cannot say an earlier one is missing,
    and it is resumed whole. */
async function takeUpStored(
  session: Session,
  missing: string,
  judged: GoingOn,
  always: boolean,
  never = false,
) {
  const chain = lineageOf(missing, session.project);
  const before = chain.slice(0, -1).reverse();
  const empty = unanswered.get(session.key);
  const dead = [missing];
  let tell = !never;
  for (const id of before) {
    if (empty?.has(id)) {
      dead.push(id);
      continue;
    }
    let earlier: GoingOn | null;
    try {
      earlier = await judge(session, id, always);
    } catch {
      earlier = null;
    }
    if (earlier !== null && earlier.missing === true) {
      if (known(session.account)) {
        dead.push(id);
        tell = true;
        continue;
      }
      earlier = null;
    }
    for (const gone of dead) skipped.add(gone);
    saveSkipped();
    movedOn(missing, id, session.key);
    if (tell) lost[session.key] = { id: missing, to: id, earlier: true, notes: false };
    // One that could not be judged is resumed whole.
    if (earlier === null) {
      logUsage(session, "resume", { from: id, whole: true, lost: missing, ...(always ? { afterLimit: true } : {}) });
      return id;
    }
    return took(session, id, earlier, always, { lost: missing });
  }
  const notes = judged.briefing !== null;
  const earlier = before.some((id) => !empty?.has(id));
  logUsage(session, "resume", { from: missing, whole: false, lost: missing, ...(always ? { afterLimit: true } : {}) });
  if (!notes && !earlier) return null;
  if (!never || earlier) lost[session.key] = { id: missing, to: null, earlier, notes };
  going.runs[session.key] = {
    from: missing,
    context: null,
    briefing: judged.briefing,
    spoken: false,
    lost: true,
    ...(earlier ? {} : { alone: true }),
  };
  return null;
}

/** What the row's latest start found missing, said once. */
export function lostAt(key: string): Lost | null {
  const found = lost[key] ?? null;
  delete lost[key];
  return found;
}

/** The earlier conversation a pending window briefing needs for a move.
    The core uses its own briefing record first. */
export function pendingBriefingFrom(session: Session): string | undefined {
  if (!session.id) return;
  const went = going.runs[session.key] ?? heldBriefings()[session.id];
  if (went?.briefing && went.from !== session.id && (!went.id || went.id === session.id)) return went.from;
}

/** The row's run went on from notes, and from what. */
export function wentOn(key: string): Went | null {
  return going.runs[key] ?? null;
}

/** What a row can resume whole: the conversation its run went on from,
    with the context it had, until the fresh run is spoken to: sent the
    briefing with a message, or made to do something by a command. A
    command that only changes the session, as a rename does, leaves it on
    offer. Resumed whole after that, the old conversation would not hold
    what was said since, while the row still drew it. None for a row whose
    run went on from none, or from one that holds nothing. */
export function wholeOf(session: { key: string }): Went | null {
  const went = going.runs[session.key];
  return went === undefined || went.spoken || went.lost === true ? null : went;
}

/** The run's state supersedes a window copy, which may predate a send
    on a different device. Keep the copy readable by earlier windows. */
export function coreBriefing(key: string, state: RunBriefing, id?: string) {
  const given = state.message != null;
  const went: Went = {
    from: state.from, context: state.context, id,
    briefing: given ? null : state.briefing,
    spoken: given || state.spoken,
    ...(given ? { given: state.briefing } : {}),
    ...(state.spoken ? { heard: true } : {}),
    ...(state.lost ? { lost: true } : {}),
    ...(state.alone ? { alone: true } : {}),
  };
  going.runs[key] = went;
  hold(went);
}

/** The briefing to send ahead of the run's first message that is not a
    command, given once. `said` is whether a message goes with it, which
    the fresh run is then spoken to with. With `sending` the briefing is
    kept until `briefingGone` says the message carrying it has gone. */
export function briefingFor(key: string, said = true, sending = false): string | null {
  const went = going.runs[key];
  if (went === undefined || went.briefing === null) return null;
  const briefing = went.briefing;
  went.briefing = null;
  went.given = briefing;
  if (sending) went.sending = briefing;
  if (said) went.spoken = true;
  hold(went);
  return briefing;
}

/** The message that carried the row's briefing has gone to the agent, so
    the briefing is no longer kept for it. */
export function briefingGone(key: string, briefing: string) {
  const went = going.runs[key];
  if (went === undefined || went.sending !== briefing) return;
  delete went.sending;
  hold(went);
}

/** A row taken up again after a reload, on the run of the fresh
    conversation `id`, holds again the briefing kept by that id while the
    message that was to carry it had not gone. */
export function briefingKept(key: string, id: string) {
  if (going.runs[key] !== undefined) return;
  const kept = heldBriefings()[id];
  if (kept !== undefined) going.runs[key] = { ...kept, id };
}

/** Puts the briefing back for a message that carried it and never reached
    the agent. A run a command made do something stays spoken to. */
export function briefingBack(key: string, briefing: string) {
  const went = going.runs[key];
  if (went !== undefined && went.briefing === null) {
    went.briefing = briefing;
    delete went.sending;
    went.spoken = went.heard === true;
    hold(went);
  }
}

/** Something was said to the row's run or done by it, which can no longer
    be resumed whole without losing it. */
export function spoke(key: string) {
  const went = going.runs[key];
  if (went === undefined || (went.spoken && went.heard === true)) return;
  went.spoken = true;
  went.heard = true;
  hold(went);
}

/** The conversations the rows with these keys went on from, while their
    runs last: the rows go on with them, and the list does not offer them
    again, whether the fresh runs' ids are known yet or not. One the core
    found nothing under is not theirs, so the list still offers it where
    it turns up. */
export function leftBy(keys: readonly string[]): Set<string> {
  const left = new Set<string>();
  for (const key of keys) {
    const went = going.runs[key];
    if (went !== undefined && went.lost !== true) left.add(went.from);
  }
  return left;
}

let movedOn: (from: string, to: string, key: string) => void = () => {};

/** Hears a conversation that went on under a new id, to move what is kept
    by the old one. */
export function onWentOn(handler: ((from: string, to: string, key: string) => void) | null) {
  movedOn = handler ?? (() => {});
}

/** The fresh run's own id is known: it is kept as going on from the old
    conversation, unless that one holds nothing, and what is kept by the
    old id follows it, unless the row went on from nothing before it. The
    briefing, while it has not gone, is kept by the id. */
export function identified(key: string, id: string) {
  const went = going.runs[key];
  if (went === undefined || id === went.from || went.id !== undefined) return;
  went.id = id;
  modified.set(id, Date.now() / 1000);
  externalStarts.delete(key);
  const project = projects.get(went.from);
  if (project !== undefined) projects.set(id, project);
  load();
  const ancestors = lineageOf(went.from);
  if ((went.alone !== true || listed(went.from)) && !ancestors.includes(id)) {
    going.lineage[id] = went.from;
  }
  going.took[id] = went.from;
  save();
  if (went.alone !== true) movedOn(went.from, id, key);
  hold(went);
}

/** The shared visibility rule for closed conversations and saved open rows.
    `marks` are what the window knows of rows opened by hand as sessions of
    their own, besides what the core keeps of them. */
export function hiddenConversations(
  project: string,
  visible: ReadonlySet<string>,
  protectedIds: ReadonlySet<string> = new Set(),
  anchors: ReadonlySet<string> = visible,
  marks?: Marks,
): Set<string> {
  load();
  void graphEpoch.value;
  const host = hostOf(project);
  const entries = hostLinks.get(host);
  const links = new Map<string, string[]>();
  if (entries) {
    for (const [id, entry] of Object.entries(entries)) links.set(id, [entry.from, entry.back].filter((value): value is string => value !== null));
  } else {
    for (const id of visible) {
      const hosts = new Set<string | null>([host]);
      for (const [project, ids] of listedByProject) if (ids.has(id)) hosts.add(hostOf(project));
      for (const [machine, ids] of listedByHost) if (ids.has(id)) hosts.add(machine);
      for (const [machine, entries] of hostLinks) if (entries[id] !== undefined) hosts.add(machine);
      if (hosts.size === 1) links.set(id, [going.lineage[id], going.back[id]].filter((value): value is string => value !== undefined));
    }
  }
  joinRows(host, project, links, visible, marks);
  return hiddenAncestors(links, visible, protectedIds, anchors);
}

/** Adds to `links` what joins the conversations of each row of `project`.
    One of the row's that is not listed is passed over: the row's thread
    passes over it too, and still reads those before it. */
function joinRows(host: string | null, project: string, links: Map<string, string[]>, visible: ReadonlySet<string>, marks?: Marks) {
  const rows = rowsByHost.get(host);
  if (rows === undefined) return;
  for (const [key, ids] of rows.groups) {
    if (!key.startsWith(`${project}\n`)) continue;
    const { from, undone } = joinedFor(host, ids[0], marks)!;
    for (const [id, earlier] of from) links.set(id, [...(links.get(id) ?? []), earlier]);
    for (const [id, earlier] of undone) links.set(id, [...(links.get(id) ?? []), ...earlier]);
    const through = new Map<string, string[]>();
    for (const id of ids) {
      if (!visible.has(id)) continue;
      const parents = new Set<string>(), seen = new Set([id]), pending = [...(links.get(id) ?? [])];
      while (pending.length > 0) {
        const at = pending.pop()!;
        if (seen.has(at)) continue;
        seen.add(at);
        if (visible.has(at) || rows.groupOf.get(at) !== key) parents.add(at);
        else pending.push(...(links.get(at) ?? []));
      }
      through.set(id, [...parents]);
    }
    for (const [id, parents] of through) links.set(id, parents);
  }
}

/** Every step from a conversation to the one that went on from it or took
    its place, as [that one, the conversation]. */
function steps(): [string, string][] {
  return [...Object.entries(going.lineage), ...Object.entries(going.back)].filter(([id]) => !skipped.has(id));
}

/**
 * The row's conversation `from` is replaced by `to`, which the agent
 * started in its place: a going back to before its first message, or the
 * undoing of one. `to` takes `from`'s place in the lineage, so the row's
 * earlier messages are those `from` went on from and not `from`'s own, and
 * `from` is kept as gone back from, so it is never listed as a session of
 * its own. What is kept by `from` follows `to`. Where `to` is the
 * conversation `from` took the place of, the going back is undone and
 * all of that goes back as it was.
 *
 * A row's fresh run gone back to before its first message is briefed
 * again with its next one, the briefing having gone with what was cut.
 */
export function replacedBy(key: string, from: string, to: string) {
  if (from === to) return;
  const project = projects.get(from);
  if (project !== undefined) projects.set(to, project);
  load();
  const undoing = going.back[from] === to;
  const before = going.lineage[from];
  delete going.lineage[from];
  if (before !== undefined && before !== to) going.lineage[to] = before;
  if (undoing) delete going.back[from];
  else going.back[to] = from;
  going.took[to] = from;
  // The conversation an undoing leaves took nothing over: what it says is
  // all in the one it went back to.
  if (undoing) delete going.took[from];
  save();
  movedOn(from, to, key);
  const went = going.runs[key];
  if (went === undefined || went.id !== from) {
    delete beforeBack[key];
    return;
  }
  letGo(went);
  went.id = to;
  if (undoing) {
    const kept = beforeBack[key];
    went.briefing = kept?.briefing ?? null;
    went.spoken = kept?.spoken ?? true;
    if (kept?.heard === true) went.heard = true;
    else delete went.heard;
    delete beforeBack[key];
  } else if (went.given !== undefined) {
    beforeBack[key] = { briefing: went.briefing, spoken: went.spoken, ...(went.heard ? { heard: true } : {}) };
    went.briefing = went.given;
    went.spoken = false;
    delete went.heard;
  }
  hold(went);
}

/** A row taken up again from a run that outlived the window: where the
    run went on from notes and its briefing has not gone, it holds the
    briefing and what it went on from again, as a start does. */
export function rejoinedRun(key: string, id: string) {
  if (going.runs[key] !== undefined) return;
  const kept = heldBriefings()[id];
  if (kept !== undefined) going.runs[key] = { ...kept, id };
}

/** The newest conversation that went on from the one `given` names, by
    its whole id or the start of it; null where none went on from it. */
export function wentOnFrom(given: string): string | null {
  const found = wentOnFromThose(given);
  return found.length === 1 ? newestFrom(found[0]) : null;
}

/** Whether a fresh run went on from this exact conversation on this machine.
    Its transcript can be gone while the earlier conversation is still offered. */
export function wentOnFromConversation(project: string, id: string): boolean {
  load();
  const graph = hostLinks.get(hostOf(project));
  return graph === undefined
    ? Object.values(going.lineage).includes(id)
    : Object.values(graph).some(entry => entry.from === id) ||
      [...(joinedFor(hostOf(project), id)?.from.values() ?? [])].includes(id);
}

/** Which conversation the row at `id` has now, `to` where that is another.
    Null where the links leave several with nothing after them and when each
    last had a turn is not known: nothing then says which it is. One the
    project no longer holds, as an archived one, is left out. `byHand` is
    whether the row was opened by hand as a session of its own. */
export function orderOf(project: string, id: string, byHand: boolean): { to: string | null } | null {
  load();
  void graphEpoch.value;
  const host = hostOf(project);
  const rows = rowsByHost.get(host);
  if (rows?.groupOf.get(id)?.startsWith(`${project}\n`) !== true) return { to: null };
  const { from, own, byHand: apart } = joinedFor(host, id, new Map([[id, byHand ? "open" : null]]), (one) => one === id || rows.place.has(one))!;
  const { heads, timed } = byHand ? apart : own;
  const end = heads.at(-1);
  // Alone in its line, or one that stands apart from it.
  if (end === undefined || end === id) return heads.length < 2 || timed ? { to: null } : null;
  const line = new Set<string>(), pending = [end];
  while (pending.length > 0) {
    const at = pending.pop()!;
    if (line.has(at)) continue;
    line.add(at);
    const link = linkOn(host, at);
    for (const earlier of [from.get(at), link?.from, link?.back]) if (typeof earlier === "string") pending.push(earlier);
  }
  if (!line.has(id)) return { to: null };
  if (heads.length > 1 && !timed) return null;
  return { to: skipped.has(end) ? null : end };
}

/** The conversation the row at `id` had gone on to, or null where `id` is
    the newest of its session. A recorded link tells it alone. One only
    worked out must have had a turn since `active`, in milliseconds, the
    last the row had. */
export function currentOf(project: string, id: string, active: number | null, byHand = false): string | null {
  const to = orderOf(project, id, byHand)?.to ?? null;
  if (to === null) return null;
  const host = hostOf(project);
  const seen = new Set<string>(), pending = [to];
  while (pending.length > 0) {
    const at = pending.pop()!;
    if (at === id) return to;
    if (seen.has(at)) continue;
    seen.add(at);
    const link = linkOn(host, at);
    for (const earlier of [link?.from, link?.back]) if (typeof earlier === "string") pending.push(earlier);
  }
  const turn = modified.get(to);
  return turn !== undefined && active !== null && turn * 1000 >= active ? to : null;
}

/** Whether a row at `id` is not to start as it is: nothing says yet which
    conversation it has now, or it is another. */
export function unsettled(project: string, id: string, byHand: boolean): boolean {
  const order = orderOf(project, id, byHand);
  return order === null || order.to !== null;
}

/** How long a start waits to be told which conversation its session has
    now. */
const SETTLE_MS = 5_000;

/** `orderOf` once it is known, or null where it is not within `ms`. */
function orderWithin(project: string, id: string, byHand: boolean, ms: number): Promise<{ to: string | null } | null> {
  const known = orderOf(project, id, byHand);
  if (known !== null || ms <= 0) return Promise.resolve(known);
  return new Promise((resolve) => {
    const finish = (order: { to: string | null } | null) => {
      clearTimeout(timer);
      queueMicrotask(stop);
      resolve(order);
    };
    const timer = setTimeout(() => finish(null), ms);
    const stop = $effect.root(() => {
      $effect(() => {
        const order = orderOf(project, id, byHand);
        if (order !== null) finish(order);
      });
    });
  });
}

/** Asks the core which conversation the row at `id` has now. It reads only
    that session's conversations. Where it cannot say, as on a machine with
    an older core, the project's history may, also when that is read
    meanwhile. Null where neither does in time. */
export async function settleOrder(agent: HarnessId, project: string, id: string, byHand: boolean): Promise<SettledRow | null> {
  const until = Date.now() + SETTLE_MS;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const asking = async () => core().settleRow(agent, project, id, byHand);
  const settled = await Promise.race([
    asking().catch(() => null),
    new Promise<null>((resolve) => { timer = setTimeout(() => resolve(null), SETTLE_MS); }),
  ]);
  clearTimeout(timer);
  if (settled === null) {
    const order = await orderWithin(project, id, byHand, until - Date.now());
    return order === null ? null : { current: order.to ?? id, conversations: {} };
  }
  const { current, conversations } = settled;
  const known = Object.entries(conversations);
  takeTimes(project,
    Object.fromEntries(known.map(([one, { last }]) => [one, last])),
    Object.fromEntries(known.flatMap(([one, { began }]) => (began === null ? [] : [[one, began]]))));
  // One the core did not read, and the history lists with a later turn, is
  // the one the session is on.
  const order = orderOf(project, id, byHand);
  const listed = order === null ? current : order.to ?? id;
  if (conversations[listed] === undefined && (modified.get(listed) ?? 0) > (conversations[current]?.last ?? Infinity))
    return { current: listed, conversations };
  return settled;
}

/** A row left on `from` as the window went comes back on `to`, which its
    session had gone on to: what is kept by the old id follows it. */
export function broughtForward(key: string, from: string, to: string) {
  movedOn(from, to, key);
}

/** The newest conversation of each chain where one went on from a
    conversation `given` names, by its whole id or the start of it. */
export function wentOnTo(given: string): string[] {
  return [...new Set(wentOnFromThose(given).map(newestFrom))];
}

/** The conversations that went on from one `given` names. */
function wentOnFromThose(given: string): string[] {
  load();
  return steps()
    .filter(([, from]) => from.startsWith(given))
    .map(([id]) => id);
}

/** The newest conversation that went on from `id`, or `id` itself. */
function newestFrom(id: string): string {
  let at = id;
  for (let step = 0; step < CHAIN_MOST; step += 1) {
    const next = steps().find(([, from]) => from === at)?.[0];
    if (next === undefined) break;
    at = next;
  }
  return at;
}

/** Each conversation that went on from another, by its id, with that
    one's id. */
export function lineage(): Readonly<Record<string, string>> {
  load();
  return going.lineage;
}

/** The conversation a row's run under `id` takes over from: the id the
    row went by right before it took `id`, whether it went on from notes,
    went back to before the first message, undid that, or resumed whole
    the conversation it went on from. Null where it takes over from none.
    `key` is null for a session no row runs, and `id` is null for a fresh
    run about to start, whose own is not known yet. */
export function takesOverFrom(key: string | null, id: string | null): string | null {
  load();
  const back = id === null ? undefined : (going.took[id] ?? going.back[id]);
  if (back !== undefined) return back;
  const from = key === null ? undefined : going.runs[key]?.from;
  if (from !== undefined && from !== id) return from;
  return id === null ? null : (going.lineage[id] ?? null);
}

/** The conversations a row's messages are read from, oldest first, ending
    with `id`. */
export function lineageOf(id: string, project?: string, limit = CHAIN_MOST): string[] {
  load();
  const chain = [id];
  const graph = project === undefined ? undefined : hostLinks.get(hostOf(project));
  if (project !== undefined) void graphEpoch.value;
  const joined = project === undefined ? undefined : joinedFor(hostOf(project), id);
  const before = (key: string) => joined?.from.get(key) ?? (graph === undefined ? going.lineage[key] : graph[key]?.from ?? undefined);
  let at = before(id);
  while (at !== undefined && chain.length < limit && !chain.includes(at)) {
    chain.unshift(at);
    at = before(at);
  }
  return chain;
}

/** Every conversation a row went on from or that one took the place of,
    oldest first, ending with `id`, however long the chain: what belongs to
    a session for as long as it exists, as media does. */
export function wholeLineageOf(id: string, project?: string): string[] {
  load();
  if (project !== undefined) void graphEpoch.value;
  const graph = project === undefined ? undefined : hostLinks.get(hostOf(project));
  const joined = project === undefined ? undefined : joinedFor(hostOf(project), id);
  const from = (id: string) => joined?.from.get(id) ?? (graph === undefined ? going.lineage[id] : graph[id]?.from ?? undefined);
  const back = (id: string) => graph === undefined ? going.back[id] : graph[id]?.back ?? undefined;
  const chain: string[] = [];
  const seen = new Set<string>();
  const stack: {id:string; after:boolean}[] = [{id,after:false}];
  while(stack.length) {
    const next=stack.pop()!;
    if(next.after) { chain.push(next.id); continue; }
    if(seen.has(next.id)) continue;
    seen.add(next.id);
    stack.push({id:next.id,after:true});
    const replaced=back(next.id), earlier=from(next.id);
    for(const undone of joined?.undone.get(next.id)??[])stack.push({id:undone,after:false});
    if(replaced!==undefined)stack.push({id:replaced,after:false});
    if(earlier!==undefined)stack.push({id:earlier,after:false});
  }
  return chain;
}

/** Whether the user asked for the row's next start to resume the
    conversation it names whole. */
export function asksWhole(key: string): boolean {
  return whole.has(key);
}

/** The row's run no longer counts as one that went on. */
export function forgetWent(key: string) {
  externalStarts.delete(key);
  letGo(going.runs[key]);
  delete going.runs[key];
}

/** Resume the named conversation once, leaving its links intact. */
export function resumeInPlace(key: string) {
  whole.add(key);
}

/** The row's next start resumes whole, and its run no longer counts as
    one that went on: the fresh run it leaves no longer goes on from the
    conversation it resumes, which takes its place, and what is kept by
    the fresh run follows that conversation back. */
export function askWhole(key: string) {
  resumeInPlace(key);
  const went = going.runs[key];
  letGo(went);
  delete going.runs[key];
  if (went?.id === undefined || went.id === went.from) return;
  load();
  if (going.lineage[went.id] === went.from) delete going.lineage[went.id];
  going.back[went.from] = went.id;
  going.took[went.from] = went.id;
  save();
  movedOn(went.id, went.from, key);
}

/** A context as the row's menu says it: 412k tokens. */
export function tokensText(context: number): string {
  if (context >= 1_000_000) return `${(context / 1_000_000).toFixed(1).replace(/\.0$/, "")}M tokens`;
  return `${Math.round(context / 1000)}k tokens`;
}

onContinuationSnapshot(takeStoredContinuations);

// Read once as the window starts, so nothing read inside a derived value
// writes to the state.
load();

/** Test seam. */
export function resetGoingOn() {
  for (const key of Object.keys(going.runs)) delete going.runs[key];
  for (const id of Object.keys(going.lineage)) delete going.lineage[id];
  for (const id of Object.keys(going.back)) delete going.back[id];
  for (const id of Object.keys(going.took)) delete going.took[id];
  for (const key of Object.keys(beforeBack)) delete beforeBack[key];
  externalStarts.clear();
  importing.clear();
  modified.clear();
  begun.clear();
  graphEpoch.value++;
  hostLinks.clear();
  rowsByHost.clear();
  joinedByHost.clear();
  projects.clear();
  skipped.clear();
  listedByHost.clear();
  listedByProject.clear();
  supported.clear();
  persisted.clear();
  whole.clear();
  unanswered.clear();
  for (const key of Object.keys(lost)) delete lost[key];
  held = null;
  for (const id of Object.keys(heldAt)) delete heldAt[id];
  loaded = false;
}
