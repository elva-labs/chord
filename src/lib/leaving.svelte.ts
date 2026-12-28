/**
 * What closing the window takes with it, and the shells closing a session
 * or a project takes.
 *
 * Closing the window ends the app, and every session and shell running in
 * it with it. The question names only what can be lost by that: a session
 * working on a turn, whose turn is cut, a shell with something running in
 * it, and files with unsaved edits. A session open and at rest loses
 * nothing, since it comes back as a row to resume, so it is neither counted
 * nor mentioned. The core holds the window's close, by any way it is asked
 * for, and the app's quit, while a session works, a shell is busy or the
 * editor holds unsaved edits, and the window decides whether to ask. The
 * window keeps the core told whether a session works or a shell is busy;
 * the editor tells it about the edits.
 *
 * Sessions and shells on another machine run on there when the app quits,
 * kept by that machine: the question says so, names what keeps running
 * where, and offers to stop them there first. It asks by the same rule
 * as for those here, so an idle session there asks nothing.
 *
 * Closing a session closes the shells that belong to it, and closing a
 * project every shell that started in it, so either asks first while one of
 * those is busy, in the same words.
 */

import { untrack } from "svelte";
import { clones } from "$lib/cloneJobs.svelte";
import { lastSegment } from "$lib/paths";
import { runIdOf } from "$lib/integrated.svelte";
import { core, type StopPreview } from "$lib/core";
import { hostOf, machineName } from "$lib/remote.svelte";
import { reconnect } from "$lib/reconnect.svelte";
import { othersOn } from "$lib/computers.svelte";
import { anyUnsaved, confirmLeave, editor, leaveRequested } from "$lib/editor.svelte";
import { conducting } from "$lib/orchestrator.svelte";
import { byKey as sessionByKey, isLive, midTurn, sessions, shownName } from "$lib/sessions.svelte";
import {
  belongsTo,
  forOwner,
  forProject,
  label,
  ownerOnScreen,
  runningIn,
  shortCommand,
  terminals,
  withOwner,
  type Shell,
} from "$lib/terminals.svelte";

/** A shell with something running in it, as the question names it. */
export interface BusyShell {
  label: string;
  /** The machine it runs on, `chord://<machine id>`; null for this one. */
  host?: string | null;
  id?: string;
  /** What runs in it, the first started first. */
  running: string[];
}

export function localClones() {
  return clones.rows.flatMap(({ job }) =>
    !hostOf(job.path) && job.state === "running" ? [lastSegment(job.path)] : []);
}

export const leaving = $state({
  /** The busy shells the question names, once they are read. */
  busy: [] as BusyShell[],
  away: [] as Away[],
  checking: false,
});

/** How long a shell's processes are waited for before the window decides
    without them: well inside the time the core waits for the question. */
export const READ_WITHIN = 1500;

/** The sessions that would lose a turn: how many are on one, how many
    of those wait on the user for a permission, and how many of the waiting
    run in Chord, whose question or permission comes back when the app
    opens again. A session on a turn is what the sessions pane's dot calls
    working, or one stopped mid-turn on a permission, so the question and
    the rows agree. A session at rest, or stopped with something unread,
    loses nothing. */
export interface Open {
  count: number;
  waiting: number;
  restores: number;
}

/** The sessions on a turn, as the question counts them. */
export function running(): Open {
  return tally(onTurn());
}

/** The sessions on a turn here, which stop with the app. */
export function runningHere(): Open {
  return tally(onTurn().filter((session) => hostOf(session.project) === null));
}

/** What runs on on another machine when the app quits, by machine. */
export interface Away {
  host: string;
  count: number;
  waiting: number;
  /** Its busy shells. */
  shells: number;
  /** A missing preview never authorises a stop. */
  preview: StopPreview | null;
  unavailable?: "offline" | "unsupported" | "unanswered";
}

/** Capture ids before any process or ownership reads can yield. A run
    replacing one of these rows never enters this question. */
export async function runningAway(busy: Promise<BusyShell[]>): Promise<Away[]> {
  const turns = onTurn().flatMap((session) => {
    const host = hostOf(session.project);
    if (!host) return [];
    const id = runIdOf(session)?.replace(host + "#", "");
    return id ? [{ host, id, integrated: session.kind === "integrated", waiting: session.needs === "permission" }] : [];
  });
  const shells = await busy;
  const hosts = new Set([...turns.map((turn) => turn.host), ...shells.flatMap((shell) => shell.host ? [shell.host] : [])]);
  const answers = await Promise.all([...hosts].map(async (host): Promise<Away> => {
    const unavailable = (why: Away["unavailable"]): Away =>
      ({ host, count: 0, waiting: 0, shells: 0, preview: null, unavailable: why });
    if (reconnect.hosts[host] !== undefined) return unavailable("offline");
    let available: StopPreview | null;
    try {
      available = await core().remoteStopChecked(host, { leaving: null });
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      // Hosts with only the project stop expect the process id at the top level.
      const legacy = reason.startsWith("no such method") || reason.startsWith("bad parameters: missing field `run`");
      return unavailable(legacy ? "unsupported" : "unanswered");
    }
    if (!available) return unavailable("unanswered");
    const selected = turns.filter((turn) =>
      turn.host === host && (turn.integrated ? available.integrated : available.agents).includes(turn.id),
    );
    const terminals = shells.flatMap((shell) =>
      shell.host === host && shell.id && available.terminals.includes(shell.id) ? [shell.id] : [],
    );
    return {
      host,
      count: selected.length,
      waiting: selected.filter((turn) => turn.waiting).length,
      shells: terminals.length,
      preview: {
        run: available.run,
        integrated: selected.filter((turn) => turn.integrated).map((turn) => turn.id),
        agents: selected.filter((turn) => !turn.integrated).map((turn) => turn.id),
        terminals,
      },
    };
  }));
  return answers.filter((one) => !one.preview || one.count + one.shells > 0);
}

function onTurn() {
  return sessions.all.filter((session) => midTurn(session) || (isLive(session) && conducting(session)));
}

function tally(turn: ReturnType<typeof onTurn>): Open {
  const waiting = turn.filter((session) => session.needs === "permission");
  return {
    count: turn.length,
    waiting: waiting.length,
    restores: waiting.filter((session) => session.kind === "integrated").length,
  };
}

/** Whether a shell has a process behind it. */
function isOpen(shell: Shell): boolean {
  return shell.ptyId !== null && shell.status === "running";
}

/** The shells with a process behind them, in every project. */
function openShells(): Shell[] {
  return terminals.all.filter(isOpen);
}

/** A shell named from where the user is: alone when it is one of the
    owner's on screen, else with whose it is. */
function fromScreen(shell: Shell): string {
  if (belongsTo(shell, ownerOnScreen())) return label(shell);
  return withOwner(shell);
}

/** A shell named for the question about closing its project: alone when
    it is the project's own, else with its session. */
function inProject(shell: Shell): string {
  const session = shell.session === null ? null : sessionByKey(shell.session);
  return session === null ? label(shell) : `${label(shell)} of ${shownName(session)}`;
}

/** Keeps the core told whether a session works or a shell is open. Runs in an
    effect root: call once, from the page. */
export function watchRunning() {
  $effect(() => {
    const any = localClones().length > 0 || running().count > 0 || openShells().length > 0;
    untrack(() => void core().setRunning(any).catch(() => {}));
  });
}

/** Of these shells, the ones with something still running in them, each
    named for the question: by default every open shell, one not on screen
    saying which session or project it belongs to. A shell whose processes
    are not read in time counts as idle. */
export async function busyShells(shells: Shell[] = openShells(), name: (shell: Shell) => string = fromScreen): Promise<BusyShell[]> {
  const read = await Promise.all(
    shells.filter(isOpen).map(async (shell) => {
      const late = new Promise<string[]>((done) => setTimeout(() => done([]), READ_WITHIN));
      const id = shell.ptyId!;
      const running = await Promise.race([runningIn(id), late]);
      const host = hostOf(shell.project);
      return host === null ? { label: name(shell), running } : { label: name(shell), running, host, id: id.replace(host + "#", "") };
    }),
  );
  return read.filter((shell) => shell.running.length > 0);
}

/** What is being closed from the sessions pane: a session, by its key, or
    a project, by its path. */
export type Closed = { session: string } | { project: string };

/** The busy shells closing a session or a project would stop: the
    session's own, or every shell that started in the project. A session's
    are named alone; a project's own are too, and a session's say which. */
export function busyGoing(closed: Closed): Promise<BusyShell[]> {
  if ("session" in closed) {
    const session = sessionByKey(closed.session);
    if (session === null) return Promise.resolve([]);
    return busyShells(forOwner({ project: session.project, session: session.key }), label);
  }
  return busyShells(forProject(closed.project), inProject);
}

/** The core held back the window's close or the app's quit. With sessions
    running or edits unsaved the question goes up at once, and names the
    busy shells once they are read; otherwise the shells are read first,
    and the window goes at once when none is busy. */
export async function leaveAsked(ask: { kind: "window" | "quit"; generation: number }) {
  leaving.busy = [];
  leaving.away = [];
  leaving.checking = running().count > runningHere().count || openShells().some((shell) => hostOf(shell.project) !== null);
  const immediate = localClones().length > 0 || running().count > 0 || anyUnsaved();
  const busy = busyShells();
  const away = runningAway(busy);
  if (immediate) leaveRequested(ask);
  const current = () => editor.asking?.kind === "leave" && editor.asking.generation === ask.generation;
  const shells = await busy;
  if (immediate && !current()) return;
  leaving.busy = shells;
  if (!immediate && shells.length) leaveRequested(ask);
  const checked = await away;
  if ((immediate || shells.length) && !current()) return;
  leaving.checking = false;
  leaving.away = checked;
  if (!checked.length && !shells.some((shell) => !shell.host) && !localClones().length && !runningHere().count && !anyUnsaved()) {
    if (current()) editor.asking = null;
    confirmLeave(ask.kind);
  } else if (!current()) leaveRequested(ask);
}

/** A count and its noun, kept together on one line. */
function counted(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** What is working or running, as one noun phrase: sessions working, busy
    shells running, or both. */
function what(count: number, shells: number): string {
  return [
    count > 0 ? `${counted(count, "session", "sessions")} working` : null,
    shells > 0 ? `${counted(shells, "busy shell", "busy shells")} running` : null,
  ]
    .filter((part) => part !== null)
    .join(" and ");
}

/** The shells alone, as one noun phrase. */
function shellsRunning(shells: number): string {
  return `${counted(shells, "busy shell", "busy shells")} running`;
}

/** Where the busy shells' first commands run. */
function shellsSentence(busy: BusyShell[]): string {
  const first = (shell: BusyShell) => `“${shortCommand(shell.running[0])}”`;
  if (busy.length === 1) {
    const [shell] = busy;
    const more = shell.running.length - 1;
    return more === 0
      ? `${first(shell)} is running in ${shell.label}.`
      : `${first(shell)} and ${counted(more, "more", "more")} are running in ${shell.label}.`;
  }
  const [one, two, ...rest] = busy;
  const named = `${first(one)} is running in ${one.label}`;
  if (rest.length === 0) return `${named}, and ${first(two)} in ${two.label}.`;
  return `${named}, ${first(two)} in ${two.label}, and something in ${counted(rest.length, "more", "more")}.`;
}

/** Names in a list: "a", "a and b", "a, b and c". */
function listed(names: string[]): string {
  if (names.length <= 1) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}

/** Sessions and shells together, as one noun phrase. */
function things(count: number, shells: number, shellWord = "busy shell"): string {
  return [
    count > 0 ? counted(count, "session", "sessions") : null,
    shells > 0 ? counted(shells, shellWord, `${shellWord}s`) : null,
  ]
    .filter((part) => part !== null)
    .join(" and ");
}

/** The question when something runs on another machine: what keeps
    running where, and what here stops with the app. */
function awayQuestion(
  kind: "window" | "quit",
  open: Open,
  busy: BusyShell[],
  away: Away[],
): { question: string; detail: string; action: string; stopAction?: string } {
  const { count, waiting } = open;
  const action = kind === "quit" ? "Quit" : "Close window";
  const outSaid = away.filter((one) => !one.preview).map((one) => {
    const name = machineName(one.host);
    if (one.unavailable === "unanswered") return `${name} did not answer, so work there will keep running.`;
    return one.unavailable === "offline"
      ? `${name} is out of reach, so nothing there can be stopped from here.`
      : `Work on ${name} will keep running. Update Chord on ${name} to stop individual runs when leaving.`;
  });
  away = away.filter((one) => one.preview !== null);
  if (!away.length) {
    const local = runningQuestion(kind, open, busy);
    return { ...local, detail: [count || busy.length ? local.detail : "", ...outSaid].filter(Boolean).join(" ") };
  }
  const where = listed(away.map((one) => machineName(one.host)));
  const awayCount = away.reduce((sum, one) => sum + one.count, 0);
  const awayWaiting = away.reduce((sum, one) => sum + one.waiting, 0);
  const awayShells = away.reduce((sum, one) => sum + one.shells, 0);
  const awayTotal = awayCount + awayShells;
  const ask = (what: string) => (kind === "quit" ? `Quit with ${what}?` : `Close the window with ${what}?`);
  const pickUp = (total: number) => `and Chord picks ${total === 1 ? "it" : "them"} up when it opens again.`;
  // Another computer following what runs there, which stopping stops for
  // it too.
  const others = [
    ...new Set(away.flatMap((one) => othersOn(one.host).map((present) => present.label || "another computer"))),
  ];
  const followed =
    others.length === 0
      ? []
      : [`${listed(others)} ${others.length === 1 ? "is" : "are"} following ${awayTotal === 1 ? "it" : "them"} too.`];
  if (count === 0 && busy.length === 0) {
    const doing = [
      awayCount - awayWaiting > 0 ? `${awayCount - awayWaiting} ${awayCount - awayWaiting === 1 ? "is" : "are"} working` : null,
      awayWaiting > 0 ? `${awayWaiting} ${awayWaiting === 1 ? "is" : "are"} waiting on you` : null,
    ].filter((part) => part !== null);
    const sentences =
      awayTotal > 1 && doing.length > 0
        ? [`${doing.join(" and ")}.`]
        : awayWaiting > 0
          ? ["It is waiting on you."]
          : [];
    sentences.push(`${awayTotal === 1 ? "It keeps" : "They keep"} running on ${where}, ${pickUp(awayTotal)}`, ...followed, ...outSaid);
    return {
      question: ask(`${things(awayCount, awayShells)} running on ${where}`),
      detail: sentences.join(" "),
      action,
      stopAction: kind === "quit" ? "Stop them and quit" : "Stop them and close",
    };
  }
  const here = count + busy.length;
  const hereSaid = [
    count > 0 ? `${count} here ${count === 1 ? "is" : "are"} working` : null,
    busy.length > 0 ? `${counted(busy.length, "busy shell", "busy shells")} here ${busy.length === 1 ? "is" : "are"} running` : null,
  ]
    .filter((part) => part !== null)
    .join(" and ");
  const sentences: string[] = [];
  if (waiting > 0) sentences.push(waitingSentence(open, " here"));
  return {
    question: ask(`${things(count + awayCount, busy.length + awayShells)} running`),
    detail: [
      ...sentences,
      `${hereSaid} and ${here === 1 ? "stops" : "stop"} with the app.`,
      `${awayTotal} on ${where} ${awayTotal === 1 ? "keeps" : "keep"} running there, ${pickUp(awayTotal)}`,
      ...followed,
      ...outSaid,
    ].join(" "),
    action,
    stopAction: kind === "quit" ? "Stop all and quit" : "Stop all and close",
  };
}

/** The question and what it says, for sessions working or shells busy
    and nothing unsaved. With something running on another machine, it
    says what keeps running there and offers to stop it first. */
export function runningQuestion(
  kind: "window" | "quit",
  open: Open,
  busy: BusyShell[] = [],
  away: Away[] = [],
): { question: string; detail: string; action: string; stopAction?: string } {
  if (away.length > 0) return awayQuestion(kind, open, busy, away);
  const { count, waiting } = open;
  const action = kind === "quit" ? "Quit" : "Close window";
  const total = count + busy.length;
  // Everything ended while the question was up.
  if (total === 0) {
    return { question: kind === "quit" ? "Quit?" : "Close the window?", detail: "Nothing is running now.", action };
  }
  const lost = what(count, busy.length);
  const question = kind === "quit" ? `Quit with ${lost}?` : `Close the window with ${lost}?`;
  const sentences: string[] = [];
  if (waiting > 0) sentences.push(waitingSentence(open, ""));
  if (busy.length > 0) sentences.push(shellsSentence(busy));
  const them = total === 1 ? "it" : "them";
  sentences.push(kind === "quit" ? `Quitting stops ${them}.` : `Closing the window quits the app and stops ${them}.`);
  return { question, detail: sentences.join(" "), action };
}

/** That sessions `where` wait on the user, and, of those that run in
    Chord, that what they ask comes back when the app opens again. A
    session in a terminal asks its agent's own way, which ends with it. */
function waitingSentence({ count, waiting, restores }: Open, where: string): string {
  const said =
    count === 1
      ? `The session${where} is waiting on you`
      : `${waiting} of the sessions${where} ${waiting === 1 ? "is" : "are"} waiting on you`;
  if (restores === 0) return `${said}.`;
  if (restores === waiting) return `${said}, and what ${waiting === 1 ? "it asks" : "they ask"} comes back when Chord opens again.`;
  return `${said}, and what ${restores} of them ${restores === 1 ? "asks" : "ask"} comes back when Chord opens again.`;
}

/** What the unsaved question adds about sessions working and busy shells
    running, if any. */
export function runningAside({ count }: Open, busy: BusyShell[] = []): string {
  const total = count + busy.length;
  if (total === 0) return "";
  const parts: string[] = [];
  if (count > 0) parts.push(`${counted(count, "session", "sessions")} ${count === 1 ? "is" : "are"} working`);
  if (busy.length > 0) parts.push(`${counted(busy.length, "busy shell", "busy shells")} ${busy.length === 1 ? "is" : "are"} running`);
  return ` ${parts.join(", and ")}, and ${total === 1 ? "stops" : "stop"} with the app.`;
}

/** The question before a session or a project closes while shells that go
    with it are busy, and nothing is unsaved: the window's words, for what
    is closed. */
export function closingQuestion(
  kind: "session" | "project",
  name: string,
  busy: BusyShell[],
): { question: string; detail: string; action: string } {
  const them = busy.length === 1 ? "it" : "them";
  return {
    question: `Close ${name} with ${shellsRunning(busy.length)}?`,
    detail: `${shellsSentence(busy)} Closing the ${kind} stops ${them}.`,
    action: kind === "session" ? "Close session" : "Close project",
  };
}

/** What the unsaved question about closing a session or a project adds
    about the busy shells that go with it, if any. */
export function closingAside(kind: "session" | "project", busy: BusyShell[]): string {
  if (busy.length === 0) return "";
  return ` ${counted(busy.length, "busy shell", "busy shells")} ${busy.length === 1 ? "is" : "are"} running, and ${busy.length === 1 ? "stops" : "stop"} with the ${kind}.`;
}
