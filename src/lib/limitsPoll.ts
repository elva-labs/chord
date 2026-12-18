import { savedLogin, sessionDir, folderForAccount, resolveChoices, loginForChoice } from "$lib/logins.svelte";
import { core, type HarnessId } from "$lib/core";
import { accounts, dirFor } from "$lib/accounts.svelte";
import { HARNESSES } from "$lib/harness.svelte";
import { heardAnswer, limitsOf, readingByHand } from "$lib/limits.svelte";
import { hostOf } from "$lib/remote.svelte";
import { byKey, isLive, sessions, type Session } from "$lib/sessions.svelte";

/**
 * Keeps the usage figures of the accounts in use fresh.
 *
 * An account is in use while a session of it runs here, or while one of its
 * sessions is on screen. Its figures are asked of the core of the machine
 * the session's project is on, which reads them only when its own schedule
 * says a read is due: when the newest is five minutes old where a session
 * of the account worked since, or half an hour old where none did, never
 * twice at once, and later after a read that failed. So the window asks
 * often and cheaply, says whether the account's sessions worked, and the
 * core decides.
 *
 * The first time an account is asked for in this window, the figures the
 * machine kept are taken first, so they show with their age at once; then
 * the machine is asked to read. After that the accounts in use are asked
 * for every minute while the window is in use, and a session's account at
 * once when the session comes on screen. Only one question for an account
 * is out at a time.
 *
 * The window is in use while it is shown and the user has pressed a key,
 * pressed or moved the pointer, scrolled or brought the window forward in
 * the last ten minutes. Focus alone is not use, nor is the app focusing an
 * element or putting a session on screen of its own accord: a window left
 * in front of an unattended machine asks for nothing, and the first act
 * after asks at once. A question that fails says nothing; the next minute
 * asks again.
 *
 * Each answer says where the machine's reads of the account stand beside
 * its figures, so the window can say why there are none or why they are
 * old. The user may also ask for one read of an account now, which the
 * machine makes within its own bounds.
 */

/** How often the accounts in use are asked for while the window is in use. */
export const ASK_EVERY = 60_000;
/** How long after the user last acted the window stops being in use. */
export const IDLE_AFTER = 10 * 60_000;

/** An account in use: the machine, the agent and the account's name, with
    a project on that machine for the question to go to. */
export interface InUse {
  host: string | null;
  project: string;
  agent: HarnessId;
  account: string | null;
  folder?: string;
  directory?: string;
}

function keyOf(use: InUse): string {
  return JSON.stringify([use.host, use.agent, use.folder ?? folderForAccount(use.host, use.agent, use.account)]);
}

/** A session's account in use, or none for an agent with no figures, or
    an account no longer in the list, whose directories are not known. */
function useOf(session: Session): InUse | null {
  if (!HARNESSES.includes(session.agent)) return null;
  if (!savedLogin(session) && session.account !== null && accounts.list[session.account] === undefined) return null;
  return {
    host: hostOf(session.project),
    project: session.project,
    agent: session.agent,
    account: session.account,
    folder: savedLogin(session)?.folder || undefined,
    directory: sessionDir(session),
  };
}

/** Each account once: those of the sessions that run, and of the one on
    screen. */
export function accountsInUse(): InUse[] {
  const found = new Map<string, InUse>();
  for (const session of sessions.all) {
    if (!isLive(session) && session.key !== sessions.active) continue;
    const use = useOf(session);
    if (use !== null && !found.has(keyOf(use))) found.set(keyOf(use), use);
  }
  return [...found.values()];
}

/** The questions out, by account. */
const asking = new Map<string, Promise<void>>();
/** The accounts whose kept figures were taken in this window. */
const seen = new Set<string>();
/** When a session of each account was last seen at work, by account. */
const workedAt = new Map<string, number>();
/** The id of this run of the window, made when it starts and kept nowhere:
    the machine keeps the last count told under each id, so a window that
    starts over is a new one to it. */
const RUN = Math.random().toString(36).slice(2) + Date.now().toString(36);

/** How many turns of the sessions of each account were heard to end in this
    window's run, by account: a session whose hooks or events report it seen
    at work and then not. A count, so that the machine compares no time of
    this window's. */
const turnEnds = new Map<string, number>();

/** The sessions at work when the sessions were last looked at, by key. */
const atWork = new Set<string>();

/** A session is at work, so its account's figures may move. */
export function noteWork(session: Session, now = Date.now()) {
  const use = useOf(session);
  if (use !== null) workedAt.set(keyOf(use), now);
}

/** Takes in which sessions are at work, as their state changes: one at
    work, and one that has just stopped, worked up to now, and ended a turn
    where its hooks or its events say when it works. A turn that runs on
    past a read so counts as work since it. A terminal whose work is only
    guessed from what it draws ends no turn here: an agent asking the user
    to sign in draws as well. */
export function lookAtWork(all: readonly Session[], now = Date.now()) {
  const was = new Set(atWork);
  atWork.clear();
  for (const session of all) {
    if (session.working) atWork.add(session.key);
    if (session.working || was.has(session.key)) noteWork(session, now);
    if (!session.working && was.has(session.key) && (session.exact || session.kind === "integrated")) {
      const use = useOf(session);
      if (use !== null) turnEnds.set(keyOf(use), (turnEnds.get(keyOf(use)) ?? 0) + 1);
    }
  }
}

/** Whether a session of the account worked since its figures were read:
    one is at work now, or one was seen at work after the read. */
function workedSince(use: InUse): boolean {
  const key = keyOf(use);
  const atWork = sessions.all.some((session) => {
    if (!isLive(session) || !session.working) return false;
    const other = useOf(session);
    return other !== null && keyOf(other) === key;
  });
  if (atWork) return true;
  const worked = workedAt.get(key);
  if (worked === undefined) return false;
  const readAt = limitsOf(use.host, use.agent, use.account, use.folder)?.readAt ?? 0;
  return worked >= readAt * 1000;
}

/** What is told of the turns of the account: how many ended in this run
    and the run's id, or neither before one has. */
function turnsOf(use: InUse): { turnEnds?: number; turnRun?: string } {
  const ends = turnEnds.get(keyOf(use));
  return ends === undefined ? {} : { turnEnds: ends, turnRun: RUN };
}

async function take(use: InUse, read: boolean): Promise<void> {
  try {
    if (!use.folder) {
      await resolveChoices(use.project, use.agent);
      const login = loginForChoice(use.project, use.agent, use.account);
      use.folder = login?.folder || undefined;
      if (login) use.directory = login.directory ?? undefined;
    }
    const answer = await core().accountLimits({
      project: use.project,
      agent: use.agent,
      configDir: use.folder ? use.directory : use.directory ?? dirFor(use.account, use.agent),
      read,
      worked: read && workedSince(use),
      ...turnsOf(use),
      state: true,
    });
    heardAnswer(use.host, use.agent, use.account, answer, use.folder);
  } catch {
    // Quiet: the figures stay as they were, and the next minute asks again.
  }
}

/** Asks for an account's figures, unless a question for it is out. Resolves
    once the answer is taken. */
export function askFor(use: InUse): Promise<void> {
  const key = keyOf(use);
  const out = asking.get(key);
  if (out !== undefined) return out;
  const first = !seen.has(key);
  seen.add(key);
  const asked = (async () => {
    if (first) await take(use, false);
    await take(use, true);
  })().finally(() => asking.delete(key));
  asking.set(key, asked);
  return asked;
}

/** How often a read by hand the machine refused as one under way asks
    again whether that read has ended, and how many times at most. */
export const REREAD_EVERY = 2_000;
const REREAD_TIMES = 60;

/** Asks the machine of a session's account to read its figures now, as the
    user asks. The machine refuses a read under way, one within a minute of
    the last, and one that waits on a turn; what it answers is taken
    either way. Where a read was under way, it asks again until that read's
    answer has landed, so Reading ends with it. A question that fails says
    nothing. */
export async function refreshFor(session: Session): Promise<void> {
  const use = useOf(session);
  if (use === null) return;
  readingByHand(use.host, use.agent, use.account, true, use.folder);
  try {
    const answer = await core().refreshLimits({
      project: use.project,
      agent: use.agent,
      configDir: use.folder ? use.directory : use.directory ?? dirFor(use.account, use.agent),
      ...turnsOf(use),
    });
    heardAnswer(use.host, use.agent, use.account, answer, use.folder);
    let stillReading = answer?.refused === "reading";
    for (let times = 0; stillReading && times < REREAD_TIMES; times++) {
      await new Promise((done) => setTimeout(done, REREAD_EVERY));
      const now = await core().accountLimits({
        project: use.project,
        agent: use.agent,
        configDir: use.folder ? use.directory : use.directory ?? dirFor(use.account, use.agent),
        read: false,
        worked: false,
        ...turnsOf(use),
        state: true,
      });
      heardAnswer(use.host, use.agent, use.account, now, use.folder);
      stillReading = now !== null && !("type" in now) && now.state.reading;
    }
  } catch {
    // Quiet: an older machine has no read by hand, and the figures stay.
  } finally {
    readingByHand(use.host, use.agent, use.account, false, use.folder);
  }
}

/** Asks for the figures of every account in use. */
export async function askAll(): Promise<void> {
  const uses = accountsInUse();
  await Promise.all(uses.map(use => resolveChoices(use.project, use.agent)));
  await Promise.all(accountsInUse().map(askFor));
}

/** Asks for the account of the session with this key, as it comes on
    screen, while the window is in use. A session the app puts on screen
    in a window left alone asks nothing: the first act asks for it. */
export function askForSession(key: string): Promise<void> {
  if (!inUse()) return Promise.resolve();
  const session = byKey(key);
  const use = session === null ? null : useOf(session);
  return use === null ? Promise.resolve() : askFor(use);
}

let lastUsed = 0;

/** Whether the window is in use at `now`. */
export function inUse(now = Date.now()): boolean {
  if (typeof document !== "undefined" && document.visibilityState === "hidden") return false;
  return now - lastUsed < IDLE_AFTER;
}

/** The user acted: the window is in use, and after a long while not, every
    account in use is asked for at once. */
export function used(now = Date.now()) {
  const back = !inUse(now);
  lastUsed = now;
  if (back) void askAll();
}

const ACTS = ["keydown", "pointerdown", "pointermove", "wheel"] as const;

/** Keeps the figures of the accounts in use fresh while the window is in
    use, asking for them at once. Returns a stop function. */
export function followLimits(target: Window = window): () => void {
  const act = () => used();
  for (const name of ACTS) target.addEventListener(name, act, { capture: true, passive: true });
  // The window brought forward, not an element of it focused, which the
  // app does on its own as sessions come on screen.
  const forward = (event: Event) => {
    if (event.eventPhase === Event.AT_TARGET) used();
  };
  target.addEventListener("focus", forward);
  const shown = () => {
    if (target.document.visibilityState === "visible") used();
  };
  target.document.addEventListener("visibilitychange", shown);
  lastUsed = Date.now();
  void askAll();
  const timer = setInterval(() => {
    if (inUse()) void askAll();
  }, ASK_EVERY);
  return () => {
    clearInterval(timer);
    for (const name of ACTS) target.removeEventListener(name, act, { capture: true });
    target.removeEventListener("focus", forward);
    target.document.removeEventListener("visibilitychange", shown);
  };
}

/** Test seam. */
export function resetLimitsPoll() {
  asking.clear();
  seen.clear();
  workedAt.clear();
  turnEnds.clear();
  atWork.clear();
  lastUsed = 0;
}
