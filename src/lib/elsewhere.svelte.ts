/**
 * Sessions on the user's other machines. The core keeps them: it writes
 * this machine's sessions of projects that sync to the account, deciding
 * which and when, and the account overview carries the other machines'
 * sessions back. The window tells the core of every session it holds,
 * draws the other machines' under each project in a fold of their own
 * below Earlier, and shows one picked there as a card in the
 * conversation's place.
 *
 * A session of another machine is read only here. Its card offers to go on
 * from its notes: a fresh session of the same harness in this project,
 * briefed with what its notes said as they reached the account.
 */
import {
  ACCOUNT_SHOWN,
  chordAccount,
  isProjectSynced,
  sameProjectIdentity,
} from "$lib/chordAccount.svelte";
import {
  core,
  type ElsewhereNotes,
  type ElsewhereSession,
  type ProjectInfo,
  type SessionHereRow,
  type WorkState,
} from "$lib/core";
import { installed } from "$lib/harness.svelte";
import { GOING_ON_WAIT } from "$lib/instructions";
import { create, lastActive, midTurn, named, rowName, sessions, type Session } from "$lib/sessions.svelte";
import { workspace } from "$lib/workspace.svelte";

/** How often the card's times are said again, in milliseconds. */
export const TICK_MS = 30_000;

/** The most commits not pushed the core counts; more read as this many. */
export const UNPUSHED_MOST = 999;

export const elsewhere = $state({
  /** The token of the other machine's session on screen, if any. */
  open: null as string | null,
  /** The session and project in front when it was put on screen; the
      card gives way once either changes. */
  at: null as { session: string | null; project: string | null } | null,
  /** The token whose briefing is being fetched to go on from its notes. */
  going: null as string | null,
  /** Why going on from its notes failed, by token. */
  failed: {} as Record<string, string>,
  /** The token whose card asks whether to start here while it still
      runs there. */
  asking: null as string | null,
  /** The time now, said again every [`TICK_MS`]. */
  now: Date.now(),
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

/** The other machines' sessions of the project at `path`, newest first. */
export function elsewhereFor(path: string): ElsewhereSession[] {
  if (!showsElsewhere(path)) return [];
  const identity = projectOf(path)?.identity;
  const overview = chordAccount.overview;
  const record = overview.projects.find((project) => sameProjectIdentity(project.identity, identity));
  if (record === undefined) return [];
  return (overview.elsewhere ?? []).filter((one) => one.project === record.id);
}

/** The session on screen from another machine, with the project it is
    shown under. */
export function openElsewhere(): { session: ElsewhereSession; project: string } | null {
  const token = elsewhere.open;
  if (token === null) return null;
  for (const project of workspace.open) {
    const session = elsewhereFor(project.path).find((one) => one.token === token);
    if (session !== undefined) return { session, project: project.path };
  }
  return null;
}

export function showElsewhere(token: string) {
  elsewhere.open = token;
  elsewhere.at = { session: sessions.active, project: workspace.active };
}

export function closeElsewhere() {
  elsewhere.open = null;
  elsewhere.at = null;
  elsewhere.asking = null;
}

/** Closes the card once the session or project in front is no longer the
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
    has work not pushed. */
export function opensByItself(list: ElsewhereSession[]): boolean {
  return list.some((one) => one.turn === "running" || unpushedThere(one));
}

/** The machine a session is on, by its name, or a stand-in until the
    machines were listed. A tag of the machine is drawn only once it has
    its name. */
export function machineName(one: ElsewhereSession): string {
  return one.machine ?? "another machine";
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
    for what has not reached a remote, or live, for a turn running. */
export interface RowPart {
  text: string;
  tone: "warm" | "live" | null;
}

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** The row's second line after the machine: at most two of how its turn
    and work stand there. */
export function rowParts(one: ElsewhereSession): RowPart[] {
  const parts: RowPart[] = [];
  if (one.turn === "running") parts.push({ text: "Running there", tone: "live" });
  if (one.turn === "cutOff") parts.push({ text: "Cut off mid-turn", tone: "warm" });
  const work = one.work;
  if (work !== null && work.unavailable) return [...parts, { text: "Work state unavailable", tone: null }].slice(0, 2);
  if (work !== null && work.changed.count > 0) parts.push({ text: `${work.changed.count} not committed`, tone: "warm" });
  if (work !== null && work.unpushed > 0)
    parts.push({ text: `${commitsWord(work.unpushed)} not pushed`, tone: "warm" });
  if (parts.length === 0)
    parts.push({
      text: work === null ? "No work state yet" : !work.remote ? "No remote" : !work.fetched ? "Not fetched" : "All pushed",
      tone: null,
    });
  return parts.slice(0, 2);
}

/** A line of the card's work: its words, the more it says, and its mark. */
export interface WorkLine {
  icon: "branch" | "files" | "ok";
  text: string;
  tip: string;
}

/** Names the first changed files by their paths and counts the rest, as
    a sentence. */
function fileNames(work: WorkState): string {
  const names = work.changed.files.map((file) => file.path);
  const shown = names.slice(0, 3);
  const rest = work.changed.count - shown.length;
  if (rest > 0) return `${shown.join(", ")} and ${rest} more.`;
  if (shown.length <= 1) return `${shown.join("")}.`;
  return `${shown.slice(0, -1).join(", ")} and ${shown[shown.length - 1]}.`;
}

/** The card's lines for how the work stands there. */
export function workLines(work: WorkState): WorkLine[] {
  const branch = work.branch === null ? "A detached commit" : `Branch ${work.branch}`;
  const at = work.head === null ? "It has no commit yet." : `At ${work.head.slice(0, 7)}.`;
  const files = plural(work.changed.count, "file", "files");
  const changedLine = (): WorkLine => ({ icon: "files", text: `${files} not committed`, tip: fileNames(work) });
  if (work.unavailable)
    return [{ icon: "files", text: "Work state unavailable", tip: "Git could not say how the files or the commits stand there." }];
  if (work.head === null) {
    const lines: WorkLine[] = [{ icon: "branch", text: `${branch}, no commits yet`, tip: "Nothing was committed there." }];
    if (work.changed.count > 0) lines.push(changedLine());
    return lines;
  }
  if (!work.remote) {
    const lines: WorkLine[] = [
      { icon: "branch", text: `${branch}, no remote`, tip: `${at} The repository there has no remote to push to.` },
    ];
    if (work.changed.count > 0) lines.push(changedLine());
    return lines;
  }
  if (!work.fetched) {
    const lines: WorkLine[] = [
      {
        icon: "branch",
        text: `${branch}, not fetched`,
        tip: `${at} Nothing was fetched from its remote there, so what is pushed is not known.`,
      },
    ];
    if (work.changed.count > 0) lines.push(changedLine());
    return lines;
  }
  if (work.unpushed > 0) {
    const commits = work.unpushed >= UNPUSHED_MOST ? `${UNPUSHED_MOST}+ commits` : plural(work.unpushed, "commit", "commits");
    const lines: WorkLine[] = [
      {
        icon: "branch",
        text: `${branch}, ${commits} not pushed`,
        tip: work.upstream === null ? `${at} It has no upstream.` : at,
      },
    ];
    if (work.changed.count > 0) lines.push(changedLine());
    return lines;
  }
  if (work.changed.count > 0)
    return [{ icon: "files", text: `${branch}, ${files} not committed`, tip: `Everything is pushed but these: ${fileNames(work)}` }];
  return [{ icon: "ok", text: `${branch}, all pushed`, tip: `${at} Nothing is left to commit.` }];
}

/** The time of day a moment fell at, as the card says it. */
export function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** How long ago, as the card's line says it. */
export function agoWords(ms: number, now = Date.now()): string {
  const minutes = Math.max(0, Math.floor((now - ms) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${plural(minutes, "minute", "minutes")} ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${plural(hours, "hour", "hours")} ago`;
  return `${plural(Math.floor(hours / 24), "day", "days")} ago`;
}

/** The card's first line before the harness account: where the session
    is and how its turn stands there. */
export function kicker(one: ElsewhereSession, now = Date.now()): string {
  const machine = machineName(one);
  if (one.turn === "running") return `Running on ${machine} now`;
  if (one.turn === "cutOff") return one.turnAt === null ? `On ${machine} · cut off` : `On ${machine} · cut off at ${clock(one.turnAt)}`;
  const last = lastThere(one);
  return last === null ? `On ${machine}` : `On ${machine} · last turn ${agoWords(last, now)}`;
}

/** Why the card's way to go on from its notes is off, or null while it
    is on. */
export function goOnOff(one: ElsewhereSession): string | null {
  return keptNotes(one.notes) ? null : "It kept no notes";
}

/** The line that asks first while the session still runs there. */
export function stillRunningWords(one: ElsewhereSession): string {
  return `It's still running on ${machineName(one)}. Start here anyway?`;
}

/** What the changes pane says in its place while another machine's
    session is on screen. */
export function awayWords(one: ElsewhereSession): string {
  const whose = one.machine === null ? "another machine's" : `${one.machine}'s`;
  const work = one.work === null ? "Its work is not known here yet." : "Its work is on the card.";
  return `This is ${whose} session. ${work}`;
}

/** What the off composer under the card says. */
export function composerWords(one: ElsewhereSession): string {
  return one.turn === "running" ? `Running on ${machineName(one)}` : "Continue to write here";
}

/** Starts a fresh session of the same harness in the project, briefed
    from the notes of the other machine's session `token`, and named as
    it was. The harness is this project's default when the session's is
    not installed here. */
export async function goOnFromNotes(token: string, project: string): Promise<Session | null> {
  const one = elsewhereFor(project).find((candidate) => candidate.token === token);
  if (one === undefined || elsewhere.going !== null || goOnOff(one) !== null) return null;
  elsewhere.asking = null;
  elsewhere.going = token;
  delete elsewhere.failed[token];
  try {
    const briefing = await core().accountElsewhereBriefing(token);
    const agent = one.harness !== null && installed().includes(one.harness) ? one.harness : undefined;
    const session = create(project, null, agent, null, `${briefing}\n\n${GOING_ON_WAIT}`);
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

/** What the core is told of a session this window holds. */
export function rowOf(session: Session): SessionHereRow {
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
  };
}

/** Tells the core of every session this window holds whenever they
    change; the core decides what it writes and when. Says the time again
    every [`TICK_MS`] for the card's times. Answers the way to stop. */
export function followSessionsHere(): () => void {
  let last = "";
  const tick = setInterval(() => (elsewhere.now = Date.now()), TICK_MS);
  const stop = $effect.root(() => {
    $effect(() => {
      const rows = sessions.all.filter((session) => session.status !== "failed").map(rowOf);
      const said = JSON.stringify(rows);
      if (said === last) return;
      last = said;
      core()
        .accountSessionsHere(rows)
        .catch(() => (last = ""));
    });
  });
  return () => {
    clearInterval(tick);
    stop();
  };
}
