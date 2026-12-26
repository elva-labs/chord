/**
 * Sessions on the user's other machines. The core keeps them: it writes
 * this machine's sessions of projects that sync to the account, deciding
 * which and when, and the account overview carries the other machines'
 * sessions back. The window tells the core of every session it holds,
 * draws the other machines' under each project in a fold of their own
 * below Earlier, and opens a picked session on its machine when possible.
 *
 * One whose agent cannot bring its conversation along can start a fresh
 * session of the same harness in this project, briefed with its notes.
 */
import { goOnFromElsewhere } from "$lib/goingOn.svelte";
import { apart } from "$lib/relay.svelte";
import {
  ACCOUNT_SHOWN,
  chordAccount,
  isProjectSynced,
  sameProjectIdentity,
} from "$lib/chordAccount.svelte";
import { formatBytes } from "$lib/accountStorage.svelte";
import {
  core,
  type ElsewhereNotes,
  type ElsewhereSession,
  type LeftOutFile,
  type ContinueWaitingRun,
  type ProjectInfo,
  type SessionHereRow,
  type SessionSyncRow,
  type WorkState,
} from "$lib/core";
import { continuing, thereOf, type Move } from "$lib/continuing.svelte";
import { installed } from "$lib/harness.svelte";
import { GOING_ON_WAIT } from "$lib/instructions";
import { movedAwayOf } from "$lib/movedAway.svelte";
import { openOnOf } from "$lib/openable";
import { hostOf } from "$lib/remotePath";
import { sources } from "$lib/sourceHold.svelte";
import { outsideFolder } from "$lib/senders.svelte";
import {
  create,
  isLive,
  lastActive,
  midTurn,
  named,
  rowName,
  sessions,
  starterTokenOf,
  type Session,
} from "$lib/sessions.svelte";
import { isActive } from "$lib/projects.svelte";
import { close as closeProject, onScreen, workspace } from "$lib/workspace.svelte";

/** How often the times are said again, in milliseconds. */
export const TICK_MS = 30_000;

/** The most commits not pushed the core counts; more read as this many. */
export const UNPUSHED_MOST = 999;

/** A pick waits to know whether its machine can be opened, is opening
    there, or stays here with its line, as it cannot be opened now. */
type Mode = "pick" | "opening" | "still";

const HOSTED_KEY = "chord.openedForSession";

function readHosted(): string[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(HOSTED_KEY) ?? "[]");
    return Array.isArray(kept) ? kept.filter((path) => typeof path === "string") : [];
  } catch {
    return [];
  }
}

function setHosted(paths: string[]) {
  elsewhere.hosted = paths;
  try {
    localStorage.setItem(HOSTED_KEY, JSON.stringify(paths));
  } catch {
    // Non-fatal: the project is listed again after a restart.
  }
}

/** The project at `path` was opened for a session of its machine alone. */
export function host(path: string) {
  if (!elsewhere.hosted.includes(path)) setHosted([...elsewhere.hosted, path]);
}

/** The project at `path` is one of the user's own to see, or was closed. */
export function unhost(path: string) {
  if (elsewhere.hosted.includes(path)) setHosted(elsewhere.hosted.filter((one) => one !== path));
}

/** Closes the project at `path` where it was opened for a session of
    another machine alone and holds none any more. */
export function leaveHosted(path: string | null) {
  if (path === null || !elsewhere.hosted.includes(path)) return;
  if (sessions.all.some((one) => one.project === path)) return;
  unhost(path);
  closeProject(path);
}

/** Whether the project at `path` was opened for a session alone, and each
    of its sessions has its row under a project of this machine. */
export function isHosted(path: string): boolean {
  if (!elsewhere.hosted.includes(path)) return false;
  const rows = sessions.all.filter((session) => session.project === path);
  return rows.every((row) => projectShowing(row.token) !== null);
}

/** The open project another machine's session `token` has its row under:
    one that went from here keeps the row it had. */
export function projectShowing(token: string): string | null {
  const kept = sessions.all.find((row) => row.token === token && hostOf(row.project) === null && movedAwayOf(token) !== null);
  if (kept !== undefined) return kept.project;
  return (
    workspace.open.find((project) => elsewhereFor(project.path).some((one) => one.token === token))?.path ?? null
  );
}

export const elsewhere = $state({
  /** The token of the other machine's session on screen, if any. */
  open: null as string | null,
  /** The session and project in front when it was put on screen; the
      selection gives way once either changes. `over` says that it was
      shown here with its line, which stays while its machine opens. */
  at: null as { session: string | null; project: string | null; mode: Mode; over: boolean } | null,
  /** The token whose briefing is being fetched to go on from its notes. */
  going: null as string | null,
  /** Why going on from its notes failed, by token. */
  failed: {} as Record<string, string>,
  /** The projects of other machines opened for a session of theirs alone,
      by path. The sessions pane does not list them: the session keeps its
      row under this machine's project. */
  hosted: readHosted(),
  /** The time now, said again every [`TICK_MS`]. */
  now: Date.now(),
  /** The open projects the sessions pane draws in use, with their
      sessions under them, as it last drew them. A project under Inactive,
      or not yet sorted into either, is not among them. */
  inUse: [] as string[],
});

function projectOf(path: string): ProjectInfo | null {
  return workspace.open.find((project) => project.path === path) ?? null;
}

/** Whether the other machines' sessions of the project at `path` are
    shown: the account is signed in and holds its keys, the Sessions
    switch is on, and the project syncs. */
export function showsElsewhere(path: string): boolean {
  const overview = chordAccount.overview;
  if (!ACCOUNT_SHOWN || !overview.signedIn || overview.keys !== "held" || !overview.switches.sessions) return false;
  return isProjectSynced(overview, projectOf(path)?.identity);
}

/** The other machines' sessions of the project at `path`, newest first,
    but for those this window holds; then each run of continuing one here
    that waits on the user and the account does not list, whatever the
    account says of it now or with no account at all, so it stays
    within reach. */
export function elsewhereFor(path: string): ElsewhereSession[] {
  if (elsewhere.hosted.includes(path)) return [];
  const identity = projectOf(path)?.identity;
  const overview = chordAccount.overview;
  const record = overview.projects.find((project) => sameProjectIdentity(project.identity, identity));
  // A session continued here is this machine's from then on, though the
  // overview may list it a while longer. A row of a project on another
  // machine holds that machine's session, which stays listed under other
  // projects until it is live in this window; under its own project its
  // row stands for it. A project opened for the session alone has no rows
  // of its own in the pane, so the session stays listed.
  const here = new Set(
    sessions.all
      .filter((session) => !elsewhere.hosted.includes(session.project))
      .filter((session) => session.project === path || hostOf(session.project) === null || isLive(session))
      .map((session) => session.token),
  );
  const listed =
    !showsElsewhere(path) || record === undefined
      ? []
      : (overview.elsewhere ?? []).filter((one) => one.project === record.id && !here.has(one.token));
  const waiting = continuing.waiting
    .filter((run) => waitsUnder(run) === path && !listed.some((one) => one.token === run.token))
    .map((run) => waitingRow(run, record?.id ?? ""));
  return [...listed, ...waiting];
}

/** The project in use a run that waits is shown under: its own project,
    or else the project in use its checkout is in. A run with neither,
    though its project be open under Inactive, is shown in the fold of its
    own at the foot of the sessions pane. */
function waitsUnder(run: ContinueWaitingRun): string | null {
  const open = workspace.open.map((project) => project.path).filter((path) => elsewhere.inUse.includes(path));
  if (run.project !== null) {
    const own = open.find((path) => samePath(run.project!, path));
    if (own !== undefined) return own;
  }
  const checkout = run.waiting.checkout;
  if (checkout === "") return null;
  return open.find((path) => samePath(checkout, path) || within(checkout, path)) ?? null;
}

/** A run of continuing that waits on the user with no project in use to
    be shown under, as a row, with the project it moves into: its
    own, or none when its record names none. */
export interface WaitingAlone {
  session: ElsewhereSession;
  project: string;
}

/** The runs that wait on the user with no project in use to be shown
    under, whether or not any project is open, in the order the core lists them.
    The sessions pane draws them in the fold "Waits on you" at its foot,
    which is not there while this is empty. */
export function waitingAlone(): WaitingAlone[] {
  const shown = new Set(workspace.open.flatMap((project) => elsewhereFor(project.path).map((one) => one.token)));
  return continuing.waiting
    .filter((run) => waitsUnder(run) === null && !shown.has(run.token))
    .map((run) => ({ session: waitingRow(run, ""), project: run.project ?? "" }));
}

const bare = (path: string) => path.replace(/[\\/]+$/, "");

/** Whether two paths name the same folder, a trailing separator aside. */
export function samePath(a: string, b: string): boolean {
  return bare(a) === bare(b);
}

/** Whether `path` lies inside the folder `folder`. */
function within(path: string, folder: string): boolean {
  const base = bare(folder);
  return path.startsWith(`${base}/`) || path.startsWith(`${base}\\`);
}

/** A run of continuing that waits on the user, as a row of the session it
    continued, from what the core saved of it. */
export function waitingRow(run: ContinueWaitingRun, project: string): ElsewhereSession {
  return {
    token: run.token,
    project,
    title: run.title,
    harness: run.harness,
    harnessAccount: run.harnessAccount,
    started: null,
    lastTurn: null,
    machineId: run.machineId ?? "",
    machine: run.machine,
    turn: "idle",
    turnAt: null,
    work: null,
    workAt: null,
    worktree: null,
    snapshot: null,
    notes: { brief: null, notes: [], items: [] },
  };
}

/** The session on screen from another machine, with the project it is
    shown under. A session of this machine that went on on another is
    shown under its row's project, to bring it back here, and a run that
    waits with no project in use to be shown under goes with its own. */
export function openElsewhere(): { session: ElsewhereSession; project: string } | null {
  const token = elsewhere.open;
  if (token === null) return null;
  for (const project of workspace.open) {
    const session = elsewhereFor(project.path).find((one) => one.token === token);
    if (session !== undefined) return { session, project: project.path };
  }
  const alone = waitingAlone().find((one) => one.session.token === token);
  if (alone !== undefined) return alone;
  const row = sessions.all.find((session) => session.token === token);
  const there = thereOf(token);
  if (row !== undefined && there !== null && (showsElsewhere(row.project) || chordAccount.overview.movedAway?.some((one) => one.token === token)))
    return { session: there, project: row.project };
  return null;
}

export function showElsewhere(token: string, mode: Mode = "pick") {
  if (elsewhere.open === token && elsewhere.at && elsewhere.at.mode !== "still" && mode !== "still") {
    // Discovery and connecting share one pick, including its deadline.
    if (mode === "opening") elsewhere.at.mode = mode;
    return;
  }
  const over = mode !== "still" && elsewhere.open === token && elsewhere.at?.mode === "still";
  elsewhere.open = token;
  elsewhere.at = { session: sessions.active, project: workspace.active, mode, over };
}

export function closeElsewhere() {
  elsewhere.open = null;
  elsewhere.at = null;
}

/** Closes the selection once the session or project in front is no longer the
    one it was put on screen over. */
export function closeElsewhereIfMoved() {
  const at = elsewhere.at;
  if (at !== null && (sessions.active !== at.session || workspace.active !== at.project)) closeElsewhere();
}

/** Whether a session of another machine has work there that has not
    reached a remote: commits not pushed or files not committed. */
export function unpushedThere(one: ElsewhereSession): boolean {
  const work = one.work;
  return work !== null && !work.unavailable && (work.unpushed > 0 || work.changed.count > 0);
}

/** Whether a session kept notes to go on from: a brief, notes or open
    items. */
export function keptNotes(notes: ElsewhereNotes): boolean {
  return notes.brief !== null || notes.notes.length > 0 || notes.items.length > 0;
}

/** How many commits are not pushed, as said: the core's cap reads as
    more. */
function commitsWord(count: number): string {
  return count >= UNPUSHED_MOST ? `${UNPUSHED_MOST}+` : String(count);
}

/** Whether the fold of a project's other machines' sessions stands open
    before the user opens or closes it: while one of them runs there or
    has work not pushed, or it is on its way here. */
export function opensByItself(list: ElsewhereSession[]): boolean {
  return list.some(
    (one) =>
      one.turn === "running" ||
      unpushedThere(one) ||
      (one.workSince ?? null) !== null ||
      continuing.moves[one.token] !== undefined,
  );
}

/** The machine a session is on, by its name, or a stand-in until the
    machines were listed. A tag of the machine is drawn only once it has
    its name. */
export function machineName(one: ElsewhereSession): string {
  return one.machine === null ? "another machine" : apart(one.machine);
}

/** The name a session of another machine is shown by. */
export function elsewhereName(one: ElsewhereSession): string {
  const title = one.title?.trim();
  return title === undefined || title === "" ? "Untitled session" : title;
}

/** When a session of another machine last did something, in
    milliseconds. */
export function lastThere(one: ElsewhereSession): number | null {
  return one.lastTurn ?? one.turnAt ?? one.started;
}

/** One part of a row's second line: its words and whether it is warm,
    for what cannot come along, or live, for a turn running. */
export interface RowPart {
  text: string;
  tone: "warm" | "live" | null;
}

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** The row's second line while the session moves, here or to another
    machine. */
export function movePart(token: string, move: Move): RowPart {
  const to = continuing.to[token];
  if (to !== undefined) {
    if (move.phase === "failed") return { text: `Could not move to ${to.name}`, tone: "warm" };
    if (move.phase === "moving")
      return sources[token]?.waiting
        ? { text: `Moves to ${to.name} when it is done`, tone: null }
        : { text: `Moving to ${to.name}`, tone: "live" };
  }
  switch (move.phase) {
    case "moving":
      return sources[token]?.waiting ? { text: "Moves here when it is done", tone: null } : { text: "Moving here", tone: "live" };
    case "asking":
      return { text: "Its move needs an answer", tone: "warm" };
    case "failed":
      return { text: "Could not move here", tone: "warm" };
    case "returning":
      return { text: "Moving back", tone: "live" };
    case "unsure":
      return move.waiting.onlyForget ? { text: "Its move needs a look", tone: "warm" } : { text: "Moving here", tone: "live" };
  }
}

/** The row's second line after the machine: how its move here stands, or
    at most two of how the session stands there. `note` is the last thing
    it said, known while it is open live. Work not pushed is said quietly,
    since it comes along; what cannot come along is warm. */
export function rowParts(one: ElsewhereSession, note: string | null = null): RowPart[] {
  const move = continuing.moves[one.token];
  if (move !== undefined && !(move.phase === "failed" && !move.again)) return [movePart(one.token, move)];
  if (note !== null) return [{ text: note, tone: null }];
  const parts: RowPart[] = [];
  if (one.turn === "running") parts.push({ text: "Running there", tone: "live" });
  if (one.turn === "cutOff") parts.push({ text: "Cut off mid-turn", tone: "warm" });
  const there = openOnOf(one);
  const away = there?.kind === "off" ? (there.word ?? null) : null;
  if (away !== null) parts.push({ text: away, tone: null });
  if (one.snapshot?.tooLarge === true) parts.push({ text: "Too large to carry", tone: "warm" });
  if (one.snapshot?.leftOut?.some((f) => f.reason === "inCommit" || f.reason === "scanLimit"))
    parts.push({ text: "Nothing in account", tone: "warm" });
  if ((one.workSince ?? null) !== null) parts.push({ text: "Newer work there", tone: "warm" });
  if (away !== null) return parts.slice(0, 2);
  const work = one.work;
  if (work !== null && work.unavailable) parts.push({ text: "Work state unavailable", tone: null });
  else if (work !== null) {
    if (work.changed.count > 0) parts.push({ text: `${work.changed.count} not committed`, tone: null });
    if (work.unpushed > 0) parts.push({ text: `${commitsWord(work.unpushed)} not pushed`, tone: null });
  }
  if (parts.length === 0)
    parts.push({
      text: work === null ? "No work state yet" : !work.remote ? "No remote" : !work.fetched ? "Not fetched" : "All pushed",
      tone: null,
    });
  return parts.slice(0, 2);
}

/** When the work snapshot the account holds for `one` was taken, when it
    holds one that carries. */
export function carriedAt(one: ElsewhereSession): number | null {
  const snap = one.snapshot ?? null;
  return snap !== null && !snap.tooLarge && snap.stream != null && one.snapshotRemoved !== true ? snap.at : null;
}

/** Why a file stayed on its machine. */
export function leftOutTip(file: LeftOutFile, machine: string): string {
  switch (file.reason) {
    case "tooLarge":
      return `Larger than the 10 MB a file can be. It stays on ${machine}.`;
    case "snapshotLimit":
      return `Left out to stay under the 64 MB snapshot limit. It stays on ${machine}.`;
    case "neverCarry":
      return `Matched ${file.pattern ?? "Chord's never-carry list"} on Chord's never-carry list. It stays on ${machine}.`;
    case "projectNever":
      return `Matched ${file.pattern ?? "a project pattern"} on this project's never-carry list. It stays on ${machine}.`;
    case "inCommit":
      return `Matched ${file.pattern ?? "a never-carry pattern"} in an unpushed commit, so nothing from this checkout was carried. Chord checks file names against the never-carry list and this project's patterns, not file contents. Remove or rewrite it on ${machine}.`;
    case "ignored":
      return `Ignored by git and force-staged. Git-ignored files never travel and stay on ${machine}.`;
    case "lfs":
      return `Git LFS object not pushed to the LFS server; only its pointer is in the account. It stays on ${machine}.`;
    case "unreadable":
      return `Git could not add this file, or it is an absolute symlink. It stays on ${machine}.`;
    case "nestedRepo":
      return `Nested git repository. It stays on ${machine}.`;
    case "scanLimit":
      return file.pattern === "noRemote"
        ? `This checkout has no remote to compare with, so its commits could not be checked against the never-carry list and nothing from it was carried. Add and fetch a remote on ${machine}.`
        : `There were too many unpushed commits to check against the never-carry list, so nothing from this checkout was carried. Push the commits from ${machine} so the rest can be checked.`;
  }
}

/** The time of day a moment fell at, as it is said. */
export function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** How long ago, as it is said. */
export function agoWords(ms: number, now = Date.now()): string {
  const minutes = Math.max(0, Math.floor((now - ms) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${plural(minutes, "minute", "minutes")} ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${plural(hours, "hour", "hours")} ago`;
  return `${plural(Math.floor(hours / 24), "day", "days")} ago`;
}

/** What the changes pane says in its place while another machine's
    session is on screen. */
export function awayWords(one: ElsewhereSession): string {
  const whose = `${machineName(one)}'s`;
  return `This is ${whose} session. Its changes show here once it is open or moves here.`;
}

/** Starts a fresh session of the same harness in the project, briefed
    from the notes of the other machine's session `token`, and named as
    it was. The harness is this project's default when the session's is
    not installed here. */
export async function goOnFromNotes(token: string, project: string): Promise<Session | null> {
  const one = elsewhereFor(project).find((candidate) => candidate.token === token);
  if (one === undefined || elsewhere.going !== null || !keptNotes(one.notes)) return null;
  elsewhere.going = token;
  delete elsewhere.failed[token];
  try {
    const briefing = await core().accountElsewhereBriefing(token);
    const agent = one.harness !== null && installed().includes(one.harness) ? one.harness : undefined;
    const session = create(project, null, agent, null, `${briefing}\n\n${GOING_ON_WAIT}`);
    if (one.conversation) goOnFromElsewhere(session, one.conversation, briefing);
    if (one.title !== null && one.title.trim() !== "") named(session.key, one.title.trim());
    closeElsewhere();
    return session;
  } catch (error) {
    elsewhere.failed[token] = String(error).replace(/^Error: /, "");
    return null;
  } finally {
    elsewhere.going = null;
  }
}

/** The token of the session that started this one, for the core; none for
    an agent the workbench did not start, which no record can stand for. */
function sessionStarter(session: Session): string | null {
  const starter = starterTokenOf(session);
  return starter === null || outsideFolder(starter) !== null ? null : starter;
}

/** What the core is told of a session this window holds. */
export function rowOf(session: Session): SessionSyncRow {
  return {
    token: session.token,
    project: session.project,
    title: rowName(session),
    harness: session.agent,
    conversation: session.id,
    harnessAccount: session.account,
    started: session.startedAt,
    lastTurn: lastActive(session),
    running: midTurn(session),
    cwd: session.startIn ?? session.cwd,
    starter: sessionStarter(session),
  };
}

/** Tells the core of every session this window holds, each as `rowFor`
    says it, whenever they change; the core decides what it writes and
    when. Says the time again every [`TICK_MS`] for the times shown.
    Answers the way to stop. */
export function followSessionsHere(rowFor: (session: Session) => SessionHereRow): () => void {
  let last = "";
  const tick = setInterval(() => (elsewhere.now = Date.now()), TICK_MS);
  const stop = $effect.root(() => {
    $effect(() => {
      const rows = sessions.all.filter((session) => session.status !== "failed").map(rowFor);
      const current = onScreen();
      const projects = workspace.open.map(({ path, name, identity }) => ({
        path, name, identity: identity ?? null, inactive: !isActive(path, current, elsewhere.now),
      }));
      const said = JSON.stringify({ rows, projects });
      if (said === last) return;
      last = said;
      core()
        .accountSessionsHere(rows, projects)
        .catch(() => (last = ""));
    });
  });
  return () => {
    clearInterval(tick);
    stop();
  };
}
