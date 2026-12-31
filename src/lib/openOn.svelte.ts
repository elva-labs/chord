/**
 * Picking a session on another machine opens the machine's project and
 * selects the session in it.
 *
 * Only the host knows which conversation and run belong to the token.
 * The same host guards a resume against a simultaneous start.
 */
import { machineLists } from "$lib/machineLists.svelte";
import { tick } from "svelte";
import { movedAwayOf, movedHost, movedMachineId } from "$lib/movedAway.svelte";
import { onItsWay, onReattach } from "$lib/continuing.svelte";
import { core, type ElsewhereSession, type SessionHereRow } from "$lib/core";
import { closeElsewhere, closeElsewhereIfMoved, elsewhere, host, leaveHosted, showElsewhere } from "$lib/elsewhere.svelte";
import { broughtForward } from "$lib/goingOn.svelte";
import { bringUnsent, dropKept, followHeldRun, handleOf } from "$lib/integrated.svelte";
import { openOnOf } from "$lib/openable";
import { atStart, readRelay } from "$lib/relay.svelte";
import { keepSpot } from "$lib/spot";
import { hostOf } from "$lib/remotePath";
import { holderOf } from "$lib/rowHolding";
import { byKey, close, closeHere, followTerminal, isLive, movedForward, reopened, rowOfToken, sessions, type Session } from "$lib/sessions.svelte";
import { observeHeld, takeQuestions, waitForHeldRun } from "$lib/sessionsHeld.svelte";
import { goTo, isOpen, openProject, workspace } from "$lib/workspace.svelte";

export const openOn = $state({
  awaiting: {} as Record<string, { machine: string; seen?: number }>,
  /** Why opening failed with the machine there, by token. It waits to be
      asked again. */
  failed: {} as Record<string, string>,
  /** Openings that failed as their machine went away, by token. Each opens
      again by itself once the machine is there: at once the first time,
      and past a wait while `waits`. `said` once the failure is said though
      the machine is only looked for. */
  lost: {} as Record<string, { why: string; waits: boolean; said: boolean }>,
});

/** How long an opening is awaited, its machine's discovery included, and
    how long a failure is kept quiet while the machine is looked for. */
export const OPEN_WAIT = 20_000;
/** The longest wait before another try. */
const LONGEST_WAIT = 60_000;
/** Failures further apart than this are not of one flapping connection. */
const APART = 5 * 60_000;

/** The failures of each session one after another, by token. */
interface Streak {
  count: number;
  first: number;
  last: number;
  /** Whether the user was told of one, or waited long enough to be. */
  told: boolean;
  timers: ReturnType<typeof setTimeout>[];
}
const streaks = new Map<string, Streak>();

/** The latest opening of each session, by token, and whether it should
    retry when the machine is available. */
const attempts = new Map<string, { retry: boolean }>();

/** Notes in `attempt` when the machine of `one` goes away, until stopped. */
function watchFor(one: ElsewhereSession, attempt: { retry: boolean }): () => void {
  return $effect.root(() => {
    $effect(() => {
      if (openOnOf(one)?.kind !== "open") attempt.retry = true;
    });
  });
}

function forget(token: string) {
  for (const timer of streaks.get(token)?.timers ?? []) clearTimeout(timer);
  streaks.delete(token);
  delete openOn.lost[token];
}

/** The failure `why` of the session `token` was its machine going away. */
function lose(token: string, why: string) {
  delete openOn.failed[token];
  const streak = streaks.get(token);
  if (streak === undefined) return;
  streak.timers.forEach(clearTimeout);
  const now = Date.now();
  const wait = streak.count < 2 ? 0 : Math.min(LONGEST_WAIT, 1000 * 2 ** (streak.count - 1)) - (now - streak.last);
  const quiet = streak.told ? 0 : OPEN_WAIT - (now - streak.first);
  openOn.lost[token] = { why, waits: wait > 0, said: quiet <= 0 };
  const after = (ms: number, then: (lost: (typeof openOn.lost)[string]) => void) =>
    setTimeout(() => {
      const lost = openOn.lost[token];
      if (lost !== undefined) then(lost);
    }, ms);
  streak.timers = [];
  if (wait > 0) streak.timers.push(after(wait, (lost) => (lost.waits = false)));
  if (quiet > 0) streak.timers.push(after(quiet, (lost) => (lost.said = true)));
}

/** Opening the session `token` ended with `why`. Where its machine went
    away meanwhile, or never was there, that ended it, and the session
    opens again by itself. `overdue` says that the user has waited for it
    long enough to be told even so. */
export function openingFailed(token: string, why: string, overdue = false) {
  const now = Date.now();
  const before = streaks.get(token);
  const streak = before !== undefined && now - before.last < APART ? before : { count: 0, first: now, last: now, told: false, timers: [] };
  before?.timers.forEach(clearTimeout);
  streak.count += 1;
  streak.last = now;
  streak.told ||= overdue;
  streaks.set(token, streak);
  const attempt = attempts.get(token);
  if (attempt?.retry || (overdue && (!attempt || movedAwayOf(token)))) lose(token, why);
  else {
    delete openOn.lost[token];
    openOn.failed[token] = why;
  }
  showElsewhere(token, "still");
}

/** The machine of the session `token` is away. One that could not be
    opened before opens again by itself on its return: a request often
    fails before the relay is seen to have dropped. */
export function machineAway(token: string) {
  const why = openOn.failed[token];
  if (why !== undefined) lose(token, why);
}

/** Why `one` is not open though its machine is there or looked for, to be
    said on its line. */
export function openingSaid(one: ElsewhereSession): string | null {
  const failed = openOn.failed[one.token];
  if (failed !== undefined) return failed;
  const lost = openOn.lost[one.token];
  if (lost === undefined) return null;
  const kind = openOnOf(one)?.kind;
  return (kind === "open" && lost.waits) || (kind === "looking" && lost.said) ? lost.why : null;
}

/** A delayed listing ends the wait only on the destination of this move. */
export function arrivalListed(one: ElsewhereSession) {
  const pending = openOn.awaiting[one.token];
  const row = listedArrival(one);
  return pending?.machine === one.machineId && row?.generation !== undefined && row.generation !== pending.seen;
}

function listedArrival(one: ElsewhereSession) {
  return machineLists.machines.find(machine => machine.machine === one.machineId || machine.device === one.machineId)
    ?.rows.find(row => row.token === one.token);
}

/** A pick waits for discovery. A session on its way here is shown with its
    line, and one whose machine is out of reach with why. */
export function actionFor(one: ElsewhereSession): "wait" | "open" | "still" {
  if (onItsWay(one.token)) return "still";
  const kind = openOnOf(one)?.kind;
  if (kind === "looking") return "wait";
  return kind === "open" ? "open" : "still";
}

/** The terminal view supplies the grid and attaches to the pty while the
    opening line stays in front. A missing pty must not wake a new run. */
async function terminalReady(row: Session, run: string): Promise<boolean> {
  if (row.status !== "running" && row.status !== "starting") {
    if (row.status !== "dormant") {
      // Unmount the view of a terminal that ended before attaching again.
      row.status = "dormant";
      await tick();
      if (byKey(row.key) !== row) return false;
    }
    followTerminal(row, run);
  }
  if (row.status === "starting") {
    await new Promise<void>((resolve) => {
      const stop = $effect.root(() => {
        $effect(() => {
          if (byKey(row.key)?.status === "starting") return;
          queueMicrotask(stop);
          resolve();
        });
      });
    });
  }
  return byKey(row.key)?.ptyId === run && row.status === "running";
}

/** A project opening here can also bring in a row through the host's
    list of runs. Both paths use the same row and the same snapshot. */
async function followHeld(path: string, held: SessionHereRow, run: string): Promise<Session> {
  const terminal = held.terminal;
  const existing = holderOf({ ...held, run, project: path, from: held.briefingFrom, byHand: held.detached },
    (row) => terminal || row.kind === "integrated");
  const row = existing ?? reopened(
    path, held.conversation, held.harness, held.cwd, held.model, held.harnessAccount,
    terminal ? "terminal" : "integrated", null, true, held.token,
  );
  row.fromMachineList = { ...held, run };
  takeQuestions(row, row.fromMachineList);
  if (!existing) {
    row.title = held.title ?? row.title;
    row.profile = held.profile;
    row.unread = held.unread;
  }
  if (terminal) {
    // Its terminal is on the conversation the session went on to.
    if (existing && !isLive(row) && row.id !== null && held.conversation !== null && row.id !== held.conversation) {
      const from = row.id;
      movedForward(row, { id: held.conversation, agent: held.harness, account: held.harnessAccount });
      broughtForward(row.key, from, held.conversation);
    }
    if (!await terminalReady(row, run)) {
      if (!existing && row.ptyId === null) close(row.key, true);
      throw new Error("the terminal could not be opened");
    }
    return row;
  }
  const how = await followHeldRun(row, run, held.conversation, held.run !== null, { agent: held.harness, account: held.harnessAccount });
  if (how !== "up" || handleOf(row.key) !== run) {
    // A row made only for a failed attachment must never wake as a
    // separate run. Closing it must leave the host's run alone.
    if (!existing && handleOf(row.key) === null) {
      dropKept(row.key);
      close(row.key, true);
    }
    throw new Error(how === "gone" ? "the session ended while opening" : "the live conversation could not be read");
  }
  return row;
}

/** Opens the machine of the other machine's session `one` through the
    relay, opens its project there, and selects the session in it. Answers
    the row selected, or null with why kept by `openingFailed`. */
export async function openOnMachine(one: ElsewhereSession): Promise<Session | null> {
  const offered = openOnOf(one);
  if (offered?.kind !== "open") return null;
  const token = one.token;
  const name = offered.name;
  const home = movedAwayOf(token);
  const followsMove = home && !home.deleted && movedMachineId(home) === one.machineId;
  // A pick by hand starts over, and is not held back by earlier failures.
  if (elsewhere.at?.mode !== "still") forget(token);
  showElsewhere(token, "opening");
  // Each pick has its own identity, even when the same row is picked again.
  const at = elsewhere.at;
  const current = () => {
    closeElsewhereIfMoved();
    if (elsewhere.at !== at) return false;
    const latest = movedAwayOf(token);
    if (followsMove && (latest?.machineId !== home.machineId || latest.deleted || latest.at !== home.at)) {
      closeElsewhere();
      return false;
    }
    return true;
  };
  delete openOn.failed[token];
  delete openOn.awaiting[token];
  const attempt = { retry: false };
  attempts.set(token, attempt);
  const unwatch = watchFor(one, attempt);
  let path: string | null = null;
  let watching: ReturnType<typeof observeHeld> | undefined;
  try {
    const opened = await core().relayOpen(offered.device);
    if (!current()) return null;
    if (followsMove && one.machineId === offered.device) {
      await readRelay();
      if (!current()) return null;
    } else {
      void readRelay();
    }
    if (followsMove && opened.host !== movedHost(home))
      throw new Error("the session’s machine could not be identified");
    watching = observeHeld(opened.host, token);
    const { rows } = await core().sessionsHeld(opened.host);
    if (!current()) return null;
    let held = watching.read(rows.find((row) => row.token === token));
    if (!held) {
      // The claim can precede publication of the row. Retry with the same
      // backoff as a lost connection while this move stays on screen.
      if (followsMove) {
        if ((streaks.get(token)?.count ?? 0) >= 5) {
          openOn.awaiting[token] = { machine: one.machineId, seen: listedArrival(one)?.generation };
          throw new Error(`check the session in the project’s past sessions on ${name} and check folder trust there`);
        }
        attempt.retry = true;
      }
      throw new Error(`${atStart(name)} ${followsMove ? "has not listed this session yet" : "no longer lists this session"}`);
    }
    if (hostOf(held.project) !== opened.host) throw new Error("the project is on another machine");
    if (held.startError && !held.run && !held.terminal && !held.conversation && !held.needsTrust) {
      openingFailed(token, `Couldn't open ${name}: ${held.startError.replace(/\.$/, "")}.`);
      return null;
    }
    if (held.terminal && held.run === null)
      throw new Error(`this terminal session needs to be started on ${name}`);
    // The project is opened for this session alone, whose row stays where
    // it is, unless the user has it open already.
    if (!isOpen(held.project)) host(held.project);
    path = await openProject(held.project, "background");
    if (!current()) return null;
    if (path === null) throw new Error(workspace.error ?? `${atStart(name)} couldn't open its project`);
    held = watching.read(held);
    if (!held || held.project !== path) throw new Error("the session is no longer available");
    if (held.needsTrust && !held.run) {
      const row = holderOf({ ...held, project: path }) ?? reopened(path, held.conversation, held.harness,
        held.cwd, held.model, held.harnessAccount, "integrated", null, true, token);
      row.title = held.title;
      row.fromMachineList = held;
      takeQuestions(row, held);
      forget(token);
      keepSpot(token);
      goTo(row.key);
      return row;
    }
    let run = held.run;
    if (run === null) {
      if (!held.conversation) throw new Error("the session has no conversation to resume");
      try {
        run = (await core().sessionsHeldResume(path, token)).id;
      } catch (error) {
        if (!current()) return null;
        if (!/runs already|being started again|session already running:/.test(String(error))) throw error;
        const started = await waitForHeldRun(opened.host, held.project, token);
        if (!started) throw new Error("the session is still starting");
        held = started;
        run = held.run;
      }
      if (!current()) return null;
    }
    if (!isOpen(path) || !run?.startsWith(`${opened.host}#`)) throw new Error("the session is no longer available");
    const latest = watching.read(held);
    if (!latest || latest.project !== path) throw new Error("the session is no longer available");
    const row = await followHeld(path, latest, latest.run ?? run);
    if (!current()) return null;
    if (followsMove) {
      for (const previous of [...sessions.all]) {
        if (previous.token !== token || !hostOf(previous.project) || hostOf(previous.project) === opened.host) continue;
        bringUnsent(row, previous);
        closeHere(previous.key);
        leaveHosted(previous.project);
      }
    }
    forget(token);
    keepSpot(token);
    goTo(row.key);
    if (held.unread) void core().sessionsHeldRead(path, token, held.lastTurn).catch(() => {});
    return row;
  } catch (error) {
    if (!current()) return null;
    const why = String(error).replace(/^Error: /, "");
    if (followsMove && /connection (reset|lost|closed|refused)|disconnected|timed? out|timeout|broken pipe|still starting|network (error|unreachable)/i.test(why))
      attempt.retry = true;
    openingFailed(
      token,
      why.startsWith("no such method")
        ? `${atStart(name)} needs Chord updated before its sessions can be opened from here.`
        : `Couldn't open ${name}: ${why}.`,
    );
    return null;
  } finally {
    watching?.stop();
    unwatch();
    if (attempts.get(token) === attempt) attempts.delete(token);
    // A pick given up leaves no project behind that no row leads to; one
    // that is opening now may be opening the same project.
    if (elsewhere.at?.mode !== "opening") leaveHosted(path);
  }
}

/** Picks up a session opened live on its machine again once a move of it
    here stopped, since the machine ended its run to let it go. */
export async function reattach(one: ElsewhereSession): Promise<void> {
  const row = rowOfToken(one.token, (session) => hostOf(session.project) !== null);
  const offered = openOnOf(one);
  if (row === undefined || offered?.kind !== "open") return;
  try {
    const opened = await core().relayOpen(offered.device);
    const held = (await core().sessionsHeld(opened.host)).rows.find((each) => each.token === one.token);
    if (held === undefined || (held.terminal && held.run === null)) return;
    const run = held.run ?? (await core().sessionsHeldResume(row.project, one.token)).id;
    if (byKey(row.key) === row && handleOf(row.key) !== run && row.ptyId !== run) await followHeld(row.project, held, run);
  } catch {
    // The row says that its session stopped, and offers to resume it.
  }
}

// A move that stops here has the session picked up on its machine again.
onReattach(reattach);

/** Test seam. */
export function resetOpenOn() {
  for (const token of [...streaks.keys()]) forget(token);
  openOn.awaiting = {};
  openOn.failed = {};
  openOn.lost = {};
  attempts.clear();
}
