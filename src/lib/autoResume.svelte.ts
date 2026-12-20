/**
 * A conversation the usage limit cut short goes on by itself once the
 * limit resets, where the user chose so on its composer.
 *
 * The choice is the conversation's own, off unless turned on. The last one
 * made is kept with the settings for the machine, and a conversation takes
 * it when its run first starts in the window. A session another session
 * started has no choice of its own: it follows the session that started
 * it, for as long as the window has that one.
 *
 * It is offered to Claude Code and Codex conversations whose account has a
 * session window, the five hours a plan meters work over, in its usage
 * figures. An account with none is offered nothing, and a conversation
 * moved to one stops waiting.
 *
 * Only a turn the agent itself reported as refused by that window is
 * waited for: the core says so in an event of its own just before the
 * turn's end, and nothing else is read as one. A turn the user stopped,
 * one that finished, one that failed otherwise, a week's limit and a
 * session waiting on an answer are left as they are. What is waited for is
 * held in the window alone, so quitting the app ends it, and so does the
 * run ending, user input taken into a turn or the agent doing work.
 * A command or compaction the user asks for ends the wait too.
 * Turning the choice off on the composer or moving the conversation to
 * an account with no session window ends the wait for good. Once the
 * choice is on again, only a turn the limit cuts short
 * after that is waited for. The notice the conversation shows under the
 * turn the limit cut short is the other way to choose: continuing from it
 * turns the conversation's choice on and waits for that turn, and
 * cancelling turns it off. Either is this conversation's alone, and the
 * choice a new conversation takes stays as it was.
 *
 * At the time the window resets, and a minute for the server to agree,
 * the account's usage is read again. The conversation goes on only where
 * figures read since the reset show the window open: its run is started
 * again as a fresh conversation from its notes, whatever its size, and
 * sent one line asking it to go on, unless the choice was turned off or
 * the user wrote to it while it started. A window that reads as used up until
 * a later time is waited for until then. Where the figures cannot be read
 * for a quarter of an hour of tries, counted from the first one made, the
 * wait ends and the conversation says so. A pause in the tries, as when
 * the machine sleeps, starts the quarter of an hour over.
 * A limit that ends the turn sent is waited for like any other where it is a
 * later session window than the one waited for, so the conversation goes on
 * at every reset. Where the limit refuses the turn sent at once, the window
 * waited for being in fact still shut, the conversation says so and waits
 * for the user.
 *
 * While notes are switched off the run is not started again: it is sent
 * the line as it is and goes on with the whole of its conversation.
 */

import { reviewTakeovers } from "$lib/reviewTakeovers.svelte";
import { savedLogin, sessionDir } from "$lib/logins.svelte";
import { core, type Settings } from "$lib/core";
import { capsOf } from "$lib/harness.svelte";
import { clock, heardAnswer, limitsOf, readStateOf, toneOf } from "$lib/limits.svelte";
import { failureWords, namesOf } from "$lib/limitsWords";
import { persist } from "$lib/persist";
import { hostOf } from "$lib/remote.svelte";
import { byKey, type Session } from "$lib/sessions.svelte";
import { switches } from "$lib/switches.svelte";

/** A turn the session window's limit cut short, and the wait for it. */
export interface Stopped {
  /** When the window starts over, in milliseconds. */
  resetsAt: number;
  phase: "waiting" | "reading" | "starting";
  /** When the unbroken run of tries to read the usage since the reset
      began, and when its latest was made, in milliseconds. */
  tries?: { first: number; latest: number };
}

/** How long after the reset the usage is first read. */
export const MARGIN = 60_000;
/** How much later than the reset waited for a session window's reset must
    be to count as a new window, not the same one with the time moved a
    little by the server. A new window starts hours later. */
export const SAME_WINDOW_WITHIN = 15 * 60_000;
/** How often the waits are looked at. */
export const LOOK_EVERY = 20_000;
/** How long the usage is tried for where no read of it since the reset
    comes. */
export const GIVE_UP_AFTER = 15 * 60_000;
/** How far apart two tries must be for the later one to begin the count
    towards GIVE_UP_AFTER over. */
export const PAUSED_AFTER = 5 * 60_000;
/** The line the agent is sent to go on. */
export const GO_ON = "The usage limit that stopped you has reset. Go on from where you stopped.";

/** What the conversation says where it could not go on from its notes. */
const NOT_FROM_NOTES = "Did not go on by itself: the conversation could not be started again from its notes.";
/** What it says where, with notes switched off, its run was not at rest. */
const NOT_AT_REST = "Did not go on by itself: the session was not at rest when the limit reset.";

export const autoResume = $state({
  /** The user's last choice, which a conversation takes as it starts. */
  next: false,
  /** Each conversation's own choice, by row key, once it has one. */
  rows: {} as Record<string, boolean>,
  /** The turns the limit cut short that still await work, by row key. */
  stopped: {} as Record<string, Stopped>,
  /** When the session window resets, in milliseconds, for each row whose
      turn it cut short, waited for or not, until work continues. */
  limited: {} as Record<string, number>,
});

/** The rows whose running turn is the one sent to go on, with the reset
    that was waited for, in milliseconds. */
const tried = new Map<string, number>();

/** What the store needs of the integrated sessions, set by them. */
export interface Hands {
  /** Starts the row's run again as a fresh conversation from its notes,
      or with notes switched off leaves the run at rest to go on whole;
      false where it could not, with nothing changed. */
  goOn(key: string, at: number): Promise<boolean>;
  /** Sends the row's agent a line as the workbench's own; `lost` runs
      where it never reaches the agent. */
  send(key: string, text: string, lost: () => void): boolean;
  /** Whether a message of the user's waits for the row's agent. */
  written(key: string): boolean;
  /** Writes a quiet line into the row's conversation. */
  say(key: string, text: string, warning: boolean): void;
}

let hands: Hands | null = null;

export function setHands(given: Hands | null) {
  hands = given;
}

/** This part of the settings. */
export function autoResumeSettings(): Pick<Settings, "autoResume"> {
  return { autoResume: autoResume.next };
}

/** Takes the core's word for the machine. Anything but true is off. */
export function adoptAutoResume(value: unknown) {
  autoResume.next = value === true;
}

/** The row of the session that started a session, told by the module
    that knows who started what. */
let parentOf: (session: Session) => Session | null = () => null;

export function parentsFrom(how: (session: Session) => Session | null) {
  parentOf = how;
}

/** The session whose choice a session goes by: itself, or the one that
    started it while the window has that one, and so on up. */
function chooser(session: Session): Session {
  let at = session;
  for (let step = 0; step < 8; step += 1) {
    const parent = parentOf(at);
    if (parent === null || parent.key === at.key) break;
    at = parent;
  }
  return at;
}

/** The session a session's choice is set by, where that is another: the
    one that started it. */
export function followed(session: Session): Session | null {
  const other = chooser(session);
  return other.key === session.key ? null : other;
}

/** Whether the conversation can go on by itself at all: a conversation of
    a harness that goes on after a limit by starting a run at rest again,
    whose account's figures hold a session window. */
export function offered(session: Session): boolean {
  const caps = capsOf(session.agent);
  if (session.kind !== "integrated" || !caps.goesOnAfterLimit || !(caps.restartsOnGoingBack || caps.goesOnFromNotes)) return false;
  const report = limitsOf(hostOf(session.project), session.agent, session.account, savedLogin(session)?.folder || undefined);
  return report !== null && report.windows.some((window) => window.kind === "session");
}

/** Whether the conversation goes on by itself, as chosen for it. */
export function isOn(session: Session): boolean {
  if (reviewTakeovers.has(session.token)) return false;
  if (!offered(session)) return false;
  return autoResume.rows[chooser(session).key] ?? autoResume.next;
}

/** The row's run starts: it takes the last choice, unless it has one. */
export function settle(key: string) {
  if (autoResume.rows[key] === undefined) autoResume.rows[key] = autoResume.next;
}

/** The user chose on a conversation's composer. The choice is kept for
    the next new conversation too. Turned off, what the conversation
    waited for is let go, and so is what the sessions it started did. */
export function choose(key: string, on: boolean) {
  if (autoResume.next !== on) {
    autoResume.next = on;
    persist({ autoResume: on });
  }
  chooseHere(key, on);
}

/** The user chose on the notice of the turn the limit cut short: the
    choice is this conversation's alone, and the next new conversation
    still takes the last one made on a composer. Turned off, what the
    conversation waited for is let go, and so is what the sessions it
    started did. */
export function chooseHere(key: string, on: boolean) {
  autoResume.rows[key] = on;
  if (!on) forget(key);
  look();
}

/** When the conversation goes on by itself, in milliseconds: the reset
    of the window that cut its turn short. Null where it does not. */
export function resumesAt(session: Session | null): number | null {
  if (session === null) return null;
  const stopped = autoResume.stopped[session.key];
  if (stopped === undefined || session.status !== "running" || !isOn(session)) return null;
  return stopped.resetsAt;
}

/** What a row and the status bar say of a conversation that waits to go
    on: `resumes 14:00`. Null where it does not. */
export function resumesWords(session: Session | null): string | null {
  const at = resumesAt(session);
  return at === null ? null : `resumes ${clock(at)}`;
}

let timer: ReturnType<typeof setInterval> | null = null;

function watch() {
  const any = Object.keys(autoResume.stopped).length > 0;
  if (any && timer === null) timer = setInterval(() => look(), LOOK_EVERY);
  if (!any && timer !== null) {
    clearInterval(timer);
    timer = null;
  }
}

function forget(key: string) {
  delete autoResume.stopped[key];
  watch();
}

/**
 * The agent said the usage limit refused the turn that just ended:
 * `window` is the window used up and `resetsAt` when it starts over, in
 * seconds. Only the session window with a time is waited for, and only
 * where the choice is on as the turn ends; where it is off, the turn is
 * kept so its notice can still wait for it. Where the turn was the one
 * sent to go on, the limit refused it at once where it is not a session
 * window later than the one waited for by more than SAME_WINDOW_WITHIN: the
 * conversation says so and waits for the user. A later session window is
 * waited for like any fresh limit.
 */
export function limitEnded(key: string, window: string | null, resetsAt: number | null) {
  const waited = tried.get(key);
  tried.delete(key);
  const fresh = window === "session" && resetsAt !== null && resetsAt * 1000 > (waited ?? 0) + SAME_WINDOW_WITHIN;
  if (waited !== undefined && !fresh) {
    delete autoResume.limited[key];
    forget(key);
    hands?.say(key, "The usage limit stopped it again. It does not go on by itself until you write to it.", true);
    return;
  }
  const session = byKey(key);
  if (window !== "session" || resetsAt === null || session === null) {
    delete autoResume.limited[key];
    forget(key);
    return;
  }
  autoResume.limited[key] = resetsAt * 1000;
  if (!isOn(session)) {
    forget(key);
    return;
  }
  autoResume.stopped[key] = { resetsAt: resetsAt * 1000, phase: "waiting" };
  watch();
}

/** The user chose, on the notice of the turn the limit cut short, that
    the conversation goes on when it resets: its own choice is turned on,
    and that turn is waited for. False where there is no such turn to wait
    for. */
export function continueAfterLimit(key: string): boolean {
  const at = autoResume.limited[key];
  const session = byKey(key);
  if (at === undefined || session === null || !offered(session) || followed(session) !== null) return false;
  chooseHere(key, true);
  autoResume.stopped[key] = { resetsAt: at, phase: "waiting" };
  watch();
  look();
  return true;
}

/** User activity or work by the agent ends the wait and clears the
    notice. An empty automatic turn keeps both, including the notice
    when the choice is off. Its start invalidates a pending usage read.
    A restart already underway keeps its wait until it finishes. */
export function turnMoved(key: string, began: boolean, automatic = false) {
  if (!began) tried.delete(key);
  const stopped = autoResume.stopped[key];
  if (automatic) {
    if (began && stopped?.phase === "reading") autoResume.stopped[key] = { ...stopped, phase: "waiting" };
    return;
  }
  delete autoResume.limited[key];
  forget(key);
}

/** The row's run ended, or the row is gone. */
export function runOver(key: string) {
  tried.delete(key);
  delete autoResume.limited[key];
  forget(key);
}

/** Whether figures read since the reset show the session window open,
    used up until a later time, or neither yet. */
function standing(session: Session, stopped: Stopped, now: number): "open" | "none" | "unread" | number | "shut" {
  const report = limitsOf(hostOf(session.project), session.agent, session.account, savedLogin(session)?.folder || undefined);
  if (report === null || (report.readAt ?? 0) * 1000 < stopped.resetsAt) return "unread";
  const window = report.windows.find((one) => one.kind === "session");
  if (window === undefined) return "none";
  if (toneOf(window) !== "error") return "open";
  const later = window.resetsAt === null ? null : window.resetsAt * 1000;
  return later !== null && later > now ? later : "shut";
}

/** Why the last read of a session's account failed, as a sentence to
    follow another, or nothing where its machine did not say. */
function whyUnread(session: Session): string {
  const failure = readStateOf(hostOf(session.project), session.agent, session.account, savedLogin(session)?.folder || undefined)?.failure ?? null;
  if (failure === null) return "";
  const dir = sessionDir(session) ?? null;
  return ` ${failureWords(session.agent, namesOf(session.agent), failure, dir)}`;
}

async function goOn(session: Session, stopped: Stopped, now: number) {
  const key = session.key;
  stopped.phase = "reading";
  const before = stopped.tries;
  const first = before === undefined || now - before.latest >= PAUSED_AFTER ? now : before.first;
  stopped.tries = { first, latest: now };
  try {
    const answer = await core().accountLimits({
      project: session.project,
      agent: session.agent,
      configDir: sessionDir(session),
      read: true,
      worked: true,
      since: Math.ceil(stopped.resetsAt / 1000),
      state: true,
    });
    heardAnswer(hostOf(session.project), session.agent, session.account, answer, savedLogin(session)?.folder || undefined);
  } catch {
    // Read as figures that did not come.
  }
  const row = byKey(key);
  // The wait was ended, or the choice turned off, while the usage was read.
  if (row === null || autoResume.stopped[key] !== stopped || resumesAt(row) === null) {
    stopped.phase = "waiting";
    return;
  }
  const stands = standing(row, stopped, now);
  if (stands === "unread") {
    stopped.phase = "waiting";
    if (now - first >= GIVE_UP_AFTER) {
      forget(key);
      hands?.say(key, `Did not go on by itself: the usage could not be read after the limit reset.${whyUnread(row)}`, true);
    }
    return;
  }
  if (typeof stands === "number") {
    stopped.resetsAt = stands;
    delete stopped.tries;
    stopped.phase = "waiting";
    return;
  }
  if (stands !== "open") {
    forget(key);
    if (stands === "shut") hands?.say(key, "Did not go on by itself: the usage limit still holds.", true);
    return;
  }
  stopped.phase = "starting";
  const went = (await hands?.goOn(key, stopped.resetsAt)) ?? false;
  if (autoResume.stopped[key] !== stopped) return;
  forget(key);
  if (!went) {
    hands?.say(key, switches.notes ? NOT_FROM_NOTES : NOT_AT_REST, true);
    return;
  }
  delete autoResume.limited[key];
  // The run is up to be sent the line. It is the user's where they
  // turned the choice off or wrote to it meanwhile: nothing more is sent.
  const up = byKey(key);
  if (up === null || !isOn(up) || hands?.written(key) === true) return;
  tried.set(key, stopped.resetsAt);
  if (hands?.send(key, GO_ON, () => tried.delete(key)) !== true) tried.delete(key);
}

/** Looks at every wait: one whose row is gone, no longer runs or no longer
    has the choice on ends, and one whose time has come reads the usage
    and goes on. */
export function look(now = Date.now()): Promise<void> {
  const going: Promise<void>[] = [];
  for (const [key, stopped] of Object.entries(autoResume.stopped)) {
    const session = byKey(key);
    if (session === null || session.status !== "running") {
      forget(key);
      continue;
    }
    if (stopped.phase !== "waiting") continue;
    if (!isOn(session)) {
      forget(key);
      continue;
    }
    // Something of the user's is under way in the row: it is theirs now.
    if (session.working || session.needs !== null) continue;
    if (now < stopped.resetsAt + MARGIN) continue;
    going.push(goOn(session, autoResume.stopped[key], now));
  }
  return Promise.all(going).then(() => {});
}

/** Test seam. */
export function resetAutoResume() {
  autoResume.next = false;
  for (const key of Object.keys(autoResume.rows)) delete autoResume.rows[key];
  for (const key of Object.keys(autoResume.stopped)) delete autoResume.stopped[key];
  for (const key of Object.keys(autoResume.limited)) delete autoResume.limited[key];
  tried.clear();
  watch();
}
