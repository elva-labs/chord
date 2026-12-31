/**
 * Sending a session of this machine to another of the user's machines.
 * This machine holds the session under a claim, as it does for a machine
 * that takes one, and asks the other to take it in: that one continues it
 * with the run a move made from its own window has, and says how far it is
 * each time it is asked again.
 *
 * However that ends, or when nothing is heard any more, ending the hold is
 * what says where the session is. The account answers it, so the session
 * goes on here only once it said that it did not go, and until it has
 * answered the session goes on nowhere here.
 *
 * It is one state per session, kept with the moves here and drawn as the
 * same one line. A session that went keeps its row, which opens it live on
 * its machine, and can be undone until its first message there.
 */
import { windowStorage } from "$lib/windowStorage";
import { isMac, isWindows } from "$lib/platform";
import { untrack } from "svelte";
import { OWN_LABEL } from "$lib/accounts.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
import {
  ASK_AGAIN,
  ask,
  cancelled,
  cancelMove,
  continuing,
  explainSwitch,
  leftWords,
  moveDrafts,
  moving,
  nameOf,
  onScreen,
  restoreFailed,
  resumeRow,
  rowHere,
  thereOf,
  STEP_WORDS,
  words,
  type Arrived,
} from "$lib/continuing.svelte";
import { core, type ContinueChecks, type ContinueOutcome, type ElsewhereSession, type MovedBack, type RelayMachine, type TakenIn } from "$lib/core";
import { clock, closeElsewhere, leaveHosted } from "$lib/elsewhere.svelte";
import { movedAwayOf, movingHere } from "$lib/movedAway.svelte";
import { cannotTake, questionOf, type Question } from "$lib/moveWords";
import { openOnOf } from "$lib/openable";
import { apart, atStart, readRelay, relay } from "$lib/relay.svelte";
import { harnessLabel } from "$lib/harness.svelte";
import { forgetReturned, machineLists } from "$lib/machineLists.svelte";
import { destinationHint, cloneHint, identityOf, prepareProject, projectAt } from "$lib/sessionProject.svelte";
import { moveTrust } from "$lib/moveTrust";
import { besideProject, hostOf, pathOn } from "$lib/remotePath";
import { byKey, closeHere, isLive, lastActive, leftToStart, rowOfToken, wake, type Session } from "$lib/sessions.svelte";
import { askedWhere, checkSource, endHold, HoldFailure, holdOn } from "$lib/sourceHold.svelte";
import { goTo } from "$lib/workspace.svelte";

/** A session sent from here, as the line says where it went. */
export interface Sent extends Omit<Arrived, "machineId" | "checkout" | "undo" | "at"> {
  /** When it went, as the overview says; null until that lists the move. */
  at: number | null;
  /** Where its work is there; none when that was not heard. */
  checkout: string | null;
  device: string;
  /** The claim it was sent under, and the device id it was offered to. */
  claim: string;
  target: string;
  /** Whether it can come back, as that machine keeps the move; null until
      it said so. */
  undo: boolean | null;
}

const KEY = "chord.sent";

function readSent(): Record<string, Sent> {
  try {
    const read: unknown = JSON.parse(windowStorage.getItem(KEY) ?? "{}");
    return read !== null && typeof read === "object" ? (read as Record<string, Sent>) : {};
  } catch {
    return {};
  }
}

export const sending = $state({
  /** The sessions that went from here, by token. */
  sent: readSent(),
  /** Why a machine cannot take a session, by both, as it answered since the
      menu opened; null where it can. */
  hints: {} as Record<string, string>,
  cannot: {} as Record<string, string | null>,
});

/** How many sent sessions are kept, the latest first. */
const KEPT = 40;

function save() {
  const at = (one: Sent) => one.at ?? Number.MAX_SAFE_INTEGER;
  const kept = Object.entries(sending.sent).sort(([, a], [, b]) => at(b) - at(a)).slice(0, KEPT);
  try {
    windowStorage.setItem(KEY, JSON.stringify(Object.fromEntries(kept)));
  } catch {
    // The line lasts while the window does.
  }
}

/** The move of the session `token` as this machine sent it, while that is
    the last one it made. */
export function sentOf(token: string): Sent | null {
  const one = sending.sent[token];
  const moved = movedAwayOf(token);
  return one !== undefined && moved !== null && (one.at === null || one.at === moved.at) ? one : null;
}

/** Follows the account's record of moves away and back. Answers the way
    to stop. */
export function followSent(): () => void {
  return $effect.root(() => {
    // Undo on the other computer reaches this window through the account.
    // A saved move with a date was already confirmed before this window
    // opened. Its return may be in the first overview we hear.
    const away = new Map<string, { at: number; live?: string }>();
    for (const [token, sent] of Object.entries(sending.sent)) {
      if (sent?.at != null) away.set(token, { at: sent.at });
    }
    $effect(() => {
      const { loaded, signedIn, sync, movedAway } = chordAccount.overview;
      if (!signedIn) {
        if (loaded) away.clear();
        return;
      }
      if (!movedAway || sync.state !== "running") return;
      const back = new Set(away.keys());
      for (const move of movedAway) {
        const { token, at } = move;
        back.delete(token);
        if (move.stage !== "done" || move.deleted) {
          away.delete(token);
          continue;
        }
        const last = away.get(token);
        const live = liveThere(token)?.key ?? (last?.at === at ? last.live : undefined);
        away.set(token, { at, live });
      }
      for (const token of back) {
        // The projects reopen separately. Wait for the first live row,
        // but never apply its return to a later row with the same token.
        const move = away.get(token)!;
        const live = liveThere(token)?.key;
        if (moving(token) || sending.sent[token]?.at === null || (move.live && move.live !== live)) {
          away.delete(token);
          back.delete(token);
          continue;
        }
        move.live = live;
        if (movingHere(token) || !rowHere(token) || !live) back.delete(token);
      }
      if (!back.size) return;
      // A new transfer also clears the old home. Its arrival opens the
      // placed conversation instead of resuming the copy kept here.
      let current = true;
      let retry: ReturnType<typeof setTimeout>;
      let tries = 0;
      function checkArrivals() {
        void core().accountMovedHere().then((arrivals) => {
          if (!current) return;
          for (const token of back) {
            away.delete(token);
            if (!arrivals.some((one) => one.token === token && one.here !== false)) comesBack(token);
          }
        }, () => {
          if (!current) return;
          const seconds = ASK_AGAIN[Math.min(tries++, ASK_AGAIN.length - 1)];
          retry = setTimeout(checkArrivals, seconds * 1000);
        });
      }
      checkArrivals();
      return () => {
        current = false;
        clearTimeout(retry);
      };
    });
    // Tie the saved line to the move once the overview lists it.
    $effect(() => {
      for (const { token, at } of chordAccount.overview.movedAway ?? []) {
        const one = sending.sent[token];
        if (one === undefined || one.at !== null) continue;
        one.at = at;
        untrack(save);
        void untrack(() => hearUndo(token));
      }
    });
  });
}

/** The session `token` went on there, so it is not offered to come back. */
export function wentOnThere(token: string) {
  const one = sending.sent[token];
  if (one === undefined || one.undo === false) return;
  one.undo = false;
  save();
}

/** Whether the session `token` is on its way from here, waiting for its
    turn or past it: its conversation stays on screen meanwhile. */
export function sendingAway(token: string): boolean {
  return continuing.to[token] !== undefined && continuing.moves[token]?.phase === "moving";
}

/** Whether the row `session`, which went on on another machine, opens
    live there: its work here is settled and that machine can be opened. */
export function opensThere(session: Session): ElsewhereSession | null {
  const moved = movedAwayOf(session.token);
  if (moved === null || moved.stage !== "done" || moved.deleted || hostOf(session.project) !== null) return null;
  const there = thereOf(session.token);
  return there !== null && openOnOf(there)?.kind === "open" ? there : null;
}

export { thereOf };

/** A machine the menu offers, with why it cannot take the session. */
export interface Target {
  device: string;
  name: string;
  why: string | null;
  hint?: string;
}

function since(word: string, machine: RelayMachine, now: number): string {
  const ms = machine.lastSeen * 1000;
  if (new Date(ms).toDateString() === new Date(now).toDateString()) return `${word} since ${clock(ms)}`;
  const day = new Date(ms).toLocaleDateString([], { day: "numeric", month: "long" });
  return `${word} since ${day}`;
}

function whyNot(machine: RelayMachine, token: string, now: number): string | null {
  if (machine.looking || machine.state === "looking") return "Looking for this machine…";
  switch (machine.state) {
    case "asleep":
      return since("Asleep", machine, now);
    case "offline":
      return since("Offline", machine, now);
    case "closed":
      return "Not open to your other machines";
    case "update":
      return "Needs a newer Chord";
    case "app_update":
      return "Update Chord on this machine first";
    case "online":
      return machine.choosable ? (sending.cannot[`${machine.device} ${token}`] ?? null) : "Not open to your other machines";
  }
}

/** The machines the session `token` can be sent to: in the `order` of
    device they were listed in before, and else those that can take it
    first. */
export function targetsFor(token: string, order: readonly string[] = [], now = Date.now()): Target[] {
  const place = (one: Target) => {
    const at = order.indexOf(one.device);
    return at === -1 ? order.length + Number(one.why !== null) : at;
  };
  return relay.machines
    .map((machine) => ({
      device: machine.device,
      name: machine.name === null ? "Another machine" : atStart(apart(machine.name)),
      why: whyNot(machine, token, now),
      hint: sending.hints[`${machine.device} ${token}`],
    }))
    .sort((a, b) => place(a) - place(b));
}

/** What a session of this machine reads as where the words are of one the
    account lists. */
const asListed = (row: Session) =>
  ({
    token: row.token,
    harness: row.agent,
    machine: null,
    turn: "idle",
    notes: { brief: null, notes: [], items: [] },
  }) as unknown as ElsewhereSession;

/** The receiving machine can check the login and version before the
    account lists the session. Older machines ignore these fields. */
async function agentOf(row: Session) {
  const local = await core().setupChecks(false).catch(() => null);
  const release = local?.checks.find(check => check.id === row.agent)?.version;
  return { harness: row.agent, harnessAccount: row.account, version: release ? { release } : undefined };
}

type Checked = Extract<TakenIn, { state: "checks" }>;

function beforeCopy(answer: Checked) {
  return [...(answer.prerequisites ?? []), ...(answer.checks?.lines ?? [])]
    .filter(line => line.kind !== "noProject");
}

function signedOut(row: Session, account: string | null) {
  return `${harnessLabel(row.agent)} is signed out of ${account ?? row.account ?? OWN_LABEL}`;
}

/** Which asking of the machines is the latest. */
let asked = 0;

/** Asks each machine that is there whether it can take the session of
    `row`, for the menu that opens. What they answered for an earlier one
    does not count, also where it comes in later. A machine that does not answer stays offered:
    sending it there says why it could not. */
export function askTargets(row: Session) {
  const ask = ++asked;
  sending.cannot = {};
  sending.hints = {};
  const agent = agentOf(row);
  for (const machine of relay.machines) {
    if (machine.state !== "online" || !machine.choosable) continue;
    const key = `${machine.device} ${row.token}`;
    const hint = destinationHint(identityOf(row.project), "chord://" + machine.machine);
    if (hint) sending.hints[key] = hint;
    void (async () => {
      const { host } = await core().relayOpen(machine.device);
      const answer = await core().sessionTakeIn(host, { token: row.token, ...await agent });
      if (ask !== asked) return;
      if (answer.state === "older") sending.cannot[key] = "Needs a newer Chord";
      else if (answer.state === "server") sending.cannot[key] = "A server cannot take sessions yet";
      else if (answer.state === "checks") {
        const identity = identityOf(row.project);
        const lines = beforeCopy(answer);
        const account = lines.find(line => line.kind === "noAccount");
        const why = cannotTake(lines, asListed(row));
        if (why) sending.cannot[key] = why;
        else if (!identity) sending.cannot[key] = "This project has no git remote";
        else if (account) sending.hints[key] = `Missing account: ${account.account}`;
        else if (answer.signedOut) sending.hints[key] = signedOut(row, null);
        else if (!needsCopy(answer.checks)) delete sending.hints[key];
        else {
          const missing = !projectAt(identity, host);
          if (missing) sending.hints[key] = cloneHint(identity);
          if (!answer.checks && !answer.prerequisites) {
            const reason = await missingHarness(host, row);
            if (ask === asked && reason) sending.cannot[key] = reason;
          }
        }
      }
    })().catch(() => {});
  }
}

function needsCopy(checks: ContinueChecks | null) {
  return checks === null || checks.project === null || checks.lines.some(line => line.kind === "noProject");
}

async function missingHarness(host: string, row: Session) {
  const report = await core().setupChecks(false, host + "/");
  return report.checks.some(c => c.agent && c.id === row.agent && c.path !== null)
    ? null : `${harnessLabel(row.agent)} is not installed there`;
}

const POLL = 500;
const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** How many polls in a row can go unanswered while the other machine takes
    the session in: it goes on without the connection. */
const UNHEARD = 60;

/** Waits until `holds`, for `ms` at most. */
async function until(holds: () => boolean, ms: number): Promise<boolean> {
  const by = Date.now() + ms;
  while (!holds()) {
    if (Date.now() >= by) return false;
    await pause(250);
  }
  return true;
}

/** The checks of a machine once the account shows it the session as it was
    held, which reaches it a moment later. */
async function checksThere(host: string, name: string, token: string, account: string | null, folder?: string): Promise<ContinueChecks> {
  for (let tries = 0; tries < 20 && !cancelled(token); tries++) {
    const answer = await core().sessionTakeIn(host, { token, account, folder });
    if (answer.state === "checks" && answer.checks !== null) return answer.checks;
    await pause(POLL);
  }
  throw new Error(`${atStart(name)} could not find this session in your account in time.`);
}

/** Has the machine of `host` take the session in under `claim`, and says
    on the line how far it is, until it ended there. */
async function takenIn(
  host: string,
  request: { token: string; folder?: string; claim: string; account: string | null; warnings: string[] },
): Promise<ContinueOutcome> {
  const { token } = request;
  let unheard = 0;
  for (;;) {
    try {
      const answer = await core().sessionTakeIn(host, { ...request, cancel: cancelled(token) });
      unheard = 0;
      if (answer.state === "ended") return answer.outcome;
      if (answer.state === "failed") throw { ended: answer.reason };
      if (answer.state !== "working") throw { ended: "It cannot take sessions in." };
      const move = continuing.moves[token];
      if (move?.phase === "moving") {
        const loading = answer.progress?.state === "loading";
        move.count = loading ? answer.progress!.count : null;
        move.total = loading ? (answer.progress!.total ?? null) : null;
        move.late = answer.late;
      }
    } catch (error) {
      const ended = (error as { ended?: string } | null)?.ended;
      if (ended !== undefined) throw new Error(ended);
      if (++unheard >= UNHEARD || cancelled(token)) throw error;
    }
    await pause(POLL);
  }
}

/** Ends the hold and answers where the account says the session is, asked
    again until it does. Null once the session has no row here or its move
    was let go of. */
async function whereItIs(token: string, end = endHold(token)): Promise<"moved" | "released" | null> {
  if (end === null) return "released";
  for (let tries = 0; ; tries++) {
    try {
      return await end();
    } catch (error) {
      const move = continuing.moves[token];
      if (move?.phase !== "moving" || rowHere(token) === undefined) return null;
      move.late = true;
      move.reason = words(error);
      await pause(ASK_AGAIN[Math.min(tries, ASK_AGAIN.length - 1)] * 1000);
    }
  }
}

/** Starts the session of `row` here again, as the user finds it. */
function goesOnHere(row: Session, wasRunning = false) {
  const { token } = row;
  const { moving: held } = chordAccount.overview;
  if (held?.includes(token)) chordAccount.overview.moving = held.filter((one) => one !== token);
  if (row.kind === "integrated") return resumeRow(row.key);
  // A running terminal keeps its place among the live rows even when
  // the user switched conversations while the other machine answered.
  if (leftToStart(row.key) && (wasRunning || onScreen(token))) wake(row.key);
}

function fail(token: string, tip: string | null, again = true, text?: string) {
  const name = continuing.to[token]?.name ?? "the other machine";
  continuing.moves[token] = {
    phase: "failed",
    text: text ?? `It could not move to ${name}, so it is still here.`,
    tip,
    again,
  };
}

/** Why the run there ended without the session, for the tip. */
function whyStopped(outcome: Exclude<ContinueOutcome, { outcome: "refused" }>, name: string): string | null {
  switch (outcome.outcome) {
    case "failed":
      return `${atStart(name)} stopped while ${outcome.step === "home" ? "moving its home there" : STEP_WORDS[outcome.step]}: ${outcome.reason.replace(/\.?$/, ".")}${leftWords(outcome.left)}`;
    case "cancelled":
      return outcome.left === null ? null : leftWords(outcome.left).trim();
    case "unsure":
      return outcome.reason;
    default:
      return null;
  }
}

/** Keeps where the session `token` went, for its line, its Undo and what
    stood in its composer, also before the overview lists the move. */
function keepSent(token: string, sent: Pick<Sent, "device" | "machine" | "claim" | "target">, outcome: ContinueOutcome | null) {
  const at = movedAwayOf(token)?.at ?? null;
  const there = outcome?.outcome === "continued" ? outcome : null;
  sending.sent[token] = {
    ...sent,
    at,
    earlier: there?.earlier, notesMissing: there?.notesMissing, notesTooLarge: there?.notesTooLarge, switchFromNotes: there?.switchFromNotes,
    checkout: there?.checkout ?? null,
    worktree: there?.worktree ?? false,
    branch: there?.branch ?? null,
    kept: there?.kept ?? null,
    queued: (there?.transfer?.queue.length ?? 0) > 0,
    undo: null,
  };
  save();
  void hearUndo(token);
}

const hearing = new Set<string>();

/** Asks the machine the session `token` went to how it keeps the move,
    until it answers or for a few minutes at most. Only it knows whether
    messages came along or the session went on there. */
export async function hearUndo(token: string): Promise<void> {
  const one = sentOf(token);
  if (one === null || one.undo !== null || hearing.has(token)) return;
  const { device, claim } = one;
  const waits = () => sentOf(token) === one && one.undo === null;
  hearing.add(token);
  try {
    for (let tries = 0; waits(); tries++) {
      try {
        const { host } = await core().relayOpen(device);
        const answer = await core().sessionTakeIn(host, { token, claim, arrival: true });
        if (!waits()) return;
        if (answer.state === "arrival") {
          const { moved } = answer;
          one.undo = moved?.undo ?? false;
          if (moved !== null) {
            const { checkout, worktree, branch, kept } = moved;
            Object.assign(one, { earlier: moved.continued?.earlier, notesMissing: moved.continued?.notesMissing, notesTooLarge: moved.continued?.notesTooLarge, switchFromNotes: moved.continued?.switchFromNotes ?? one.switchFromNotes, checkout, worktree, branch, kept, queued: !moved.undo && !moved.returning });
          }
          return save();
        }
      } catch {
        // It is asked again.
      }
      if (tries >= ASK_AGAIN.length) return;
      await pause(ASK_AGAIN[tries] * 1000);
    }
  } finally {
    hearing.delete(token);
  }
}

/** Sends the session `token` of this machine to the one of `device`.
    Answers whether it went. */
export async function moveTo(token: string, device: string): Promise<boolean> {
  const row = rowHere(token);
  const machine = relay.machines.find((one) => one.device === device);
  if (row === undefined || moving(token)) return false;
  const name = continuing.to[token]?.device === device ? continuing.to[token].name : nameOf(machine?.name ?? null);
  continuing.to[token] = { device, name };
  const accepted = new Set<string>();
  let account: string | null = null;
  const other = (_harness: string, missing: string) =>
    missing.toLowerCase() === OWN_LABEL.toLowerCase() ? null : OWN_LABEL;
  const ways = (checks: ContinueChecks["lines"], stage: "sends" | "held") =>
    questionOf(checks, asListed(row), accepted, stage, other, name);
  // A session at rest here stays at rest when it does not go.
  let folder: string | undefined;
  let cloned: string | undefined;
  let notes: boolean | undefined;
  const checkTrust = (host: string, destination: string, config?: string, map = false) => {
    const project = besideProject(host, destination);
    if (hostOf(project) !== host) throw new Error("The project is on another machine.");
    const cwd = row.startIn ?? row.cwd;
    return moveTrust(project, row.agent, account ?? row.account, name, config,
      map && cwd && cwd !== row.project
        ? { projectRoot: row.project, folder: cwd, platform: isWindows() ? "windows" : isMac() ? "macos" : "linux" }
        : undefined);
  };
  const withClone = (text: string) => cloned ? `${text} The project was cloned to ${cloned} on ${name}.` : text;
  for (let rounds = 1; ; rounds++) {
    const ran = isLive(row);
    continuing.moves[token] = { phase: "moving", count: null, total: null, cancelling: false, late: false };
    let question: Question | null = null;
    let outcome: ContinueOutcome | null = null;
    let trouble: string | null = null;
    let trust: Awaited<ReturnType<typeof moveTrust>> = null;
    let holdFailed = false;
    let held = false;
    let holding = false;
    let offered = { claim: "", target: "" };
    try {
      const { host } = await core().relayOpen(device);
      const agent = await agentOf(row);
      let first = await core().sessionTakeIn(host, { token, account, folder, ...agent });
      if (first.state === "older") throw new Error(`${atStart(name)} needs a newer Chord before it can take sessions.`);
      if (first.state === "server") throw new Error(`${atStart(name)} is a server, which cannot take sessions yet.`);
      if (first.state !== "checks") throw new Error(`${atStart(name)} did not say whether it can take it.`);
      const identity = identityOf(row.project);
      if (!identity) throw new Error("This project has no git remote.");
      notes = first.notesOn;
      question = ways(beforeCopy(first), "sends");
      if (!question && first.signedOut && !accepted.has("signed-out")) {
        const login = account ?? row.account ?? OWN_LABEL;
        const alternative = other(row.agent, login);
        question = {
          title: alternative ? `Move to ${name} with the ${alternative} account?` : `Move to ${name} anyway?`,
          text: `${signedOut(row, account)} on ${name}.`,
          tip: null, way: { kind: "accept", label: "Move anyway" }, ids: ["signed-out"], missing: null, other: alternative,
        };
      }
      if (!question && needsCopy(first.checks) && !folder && !cancelled(token)) {
        const missing = first.checks === null && !first.prerequisites ? await missingHarness(host, row) : null;
        if (missing) throw new Error(missing);
        if (cancelled(token)) throw new Error("Cancelled");
        const target = machineLists.machines.find(m => m.device === device) ??
          (machine && { ...machine, state: "online" as const, projects: [], rows: [] });
        if (!target || host !== "chord://" + target.machine) throw new Error("The machine changed. Pick it again.");
        await checkSource(token, row.project, first.device);
        if (cancelled(token)) throw new Error("Cancelled");
        const path = await prepareProject(token, identity, target, undefined, path => { cloned = pathOn(path); });
        if (!path) {
          cancelMove(token);
          throw new Error("Cancelled");
        }
        folder = pathOn(path);
        first = await core().sessionTakeIn(host, { token, account, folder, ...agent });
        if (first.state !== "checks") throw new Error("The machine could not check the project.");
      }
      folder ??= first.checks?.project ?? undefined;
      question ??= ways(first.checks?.lines ?? [], "sends");
      // Before the source publishes its offer only the matched checkout
      // and the destination's agent prerequisites are available.
      const destination = first.checks === null && !cloned ? folder : first.checks?.trustFolder;
      if (!question && destination && !cancelled(token)) {
        trust = await checkTrust(host, destination, first.checks === null ? first.trustConfig : first.checks.trustConfig, first.checks === null);
        question = trust?.question ?? null;
      }
      if (question === null && !cancelled(token)) {
        // The end of a process updates changedAt, the fallback for a
        // session whose history has no time for its last turn.
        if (ran) row.activeAt ??= lastActive(row);
        holding = true;
        const claim = await holdOn(token, row.project, first.device, () => cancelled(token), first.takesMessages, first.takesNotes ? first.notesOn : undefined, first.takesCommandResults);
        held = claim !== undefined;
        offered = { claim: claim ?? "", target: first.device };
        if (claim !== undefined && !cancelled(token)) {
          const checks = await checksThere(host, name, token, account, folder);
          question = ways(checks.lines, "held");
          if (!question && checks.trustFolder && !cancelled(token)) {
            trust = await checkTrust(host, checks.trustFolder, checks.trustConfig);
            question = trust?.question ?? null;
          }
          if (question === null && !cancelled(token)) {
            const warnings = checks.lines.filter((line) => line.level === "warn").map((line) => line.id).concat([...accepted]);
            outcome = await takenIn(host, { token, claim, account, warnings, folder });
            if (outcome.outcome === "refused") question = ways(outcome.lines, "held");
          }
        }
      }
    } catch (error) {
      holdFailed = error instanceof HoldFailure;
      trouble = words(error);
    }
    const stopped = cancelled(token);
    const where = await whereItIs(token);
    if (where === null) return false;
    if (where === "moved") {
      // Its line stays until the row knows where it went.
      const move = continuing.moves[token];
      if (move?.phase === "moving") Object.assign(move, { late: true, count: null, total: null, reason: undefined });
      await until(() => movedAwayOf(token)?.stage === "done", 20_000);
      keepSent(token, { device, machine: name, ...offered }, outcome);
      delete continuing.moves[token];
      delete continuing.to[token];
      return true;
    }
    if (ran && holding && (held || !isLive(row)) && byKey(row.key) !== null) goesOnHere(row, true);
    if (stopped) {
      const left = outcome?.outcome === "cancelled" ? outcome.left : null;
      if (cloned) fail(token, null, false, withClone(`Move cancelled.${leftWords(left)}`));
      else if (left !== null) fail(token, leftWords(left).trim(), false);
      else {
        delete continuing.moves[token];
        delete continuing.to[token];
      }
      return false;
    }
    if (question !== null) {
      const explained = await explainSwitch(question, asListed(row), notes, row);
      if (cancelled(token) || !byKey(row.key)) {
        delete continuing.moves[token];
        delete continuing.to[token];
        return false;
      }
      const answer = await ask(token, { ...explained, clone: cloned && withClone("").trim() });
      if (answer === "cancel" || !byKey(row.key)) {
        delete continuing.moves[token];
        delete continuing.to[token];
        return false;
      }
      if (trust && answer === "go") {
        try {
          await trust.grant();
        } catch (error) {
          fail(token, words(error));
          return false;
        }
      } else if (typeof answer === "object") account = answer.account;
      else for (const id of question.ids) accepted.add(id);
      rounds = 0;
      continue;
    }
    // What changed there is nothing to ask about: the next round reads it.
    if (outcome?.outcome === "refused" && rounds < 3) continue;
    const reason = trouble ?? (outcome === null || outcome.outcome === "refused"
      ? (outcome?.lines.map(line => line.text).join(" ") ?? null)
      : whyStopped(outcome, name));
    if (cloned) fail(token, null, true, withClone(`The session is still here. ${reason || "The move stopped."}`));
    else if (holdFailed && reason) fail(token, null, true, `It could not move to ${name}, so it is still here. ${reason}`);
    else fail(token, reason);
    return false;
  }
}

/** What the line says once a session is back but for what stays there. */
function backWords(name: string, back: Extract<MovedBack, { outcome: "back" }>): string | null {
  if (back.machine !== null) return `It is on ${apart(back.machine)} now.`;
  if (back.files && back.conversation) return `Moved back here. Files changed on ${name} and its conversation there stay there too.`;
  if (back.files) return `Moved back here. Files changed on ${name} stay there.`;
  if (back.conversation) return `Moved back here. A copy of its conversation stays on ${name}.`;
  return back.left === null ? null : "Moved back here.";
}

/** How often a machine that does not answer is asked to give a session
    back. */
const GIVE_BACK_TRIES = 3;

/** Has the machine the session `token` was sent to give it back, and goes
    on with it here. Only that machine knows whether it went on there. */
export async function undoSent(token: string): Promise<void> {
  const one = sentOf(token);
  if (one?.undo !== true || moving(token)) return;
  const { device, machine: name, claim, target } = one;
  /** Where the account says that the session is. */
  const askWhere = () => {
    const row = rowHere(token);
    return whereItIs(token, row === undefined ? null : () => askedWhere(token, row.project, claim, target));
  };
  const plain: MovedBack = { outcome: "back", machine: null, left: null, conversation: false, files: false };
  delete continuing.to[token];
  continuing.moves[token] = { phase: "moving", count: null, total: null, cancelling: false, late: true };
  const failed = (text: string, tip: string | null) => {
    continuing.moves[token] = { phase: "failed", text, tip, again: false };
  };
  let back: MovedBack;
  for (let tries = 1; ; tries++) {
    try {
      const { host } = await core().relayOpen(device);
      back = await core().sessionMoveBack(host, token, claim);
    } catch (error) {
      if (tries < GIVE_BACK_TRIES) {
        await pause(ASK_AGAIN[0] * 1000);
        continue;
      }
      void readRelay();
      // It may have given it back all the same, with its answer lost.
      const where = await askWhere();
      if (where === null) return;
      if (where === "moved") {
        const at = movedAwayOf(token)?.machine;
        return failed(`It could not move back, so it is still on ${at === undefined ? name : nameOf(at)}.`, words(error));
      }
      back = plain;
      break;
    }
    if (back.outcome !== "unsure") break;
    const move = continuing.moves[token];
    if (move?.phase !== "moving") return;
    move.reason = back.reason;
    await pause(ASK_AGAIN[Math.min(tries, ASK_AGAIN.length) - 1] * 1000);
  }
  if (back.outcome === "gone") return failed("It is no longer in your account.", null);
  // Asked again after a lost answer it only knows that the session left.
  if (back.machine !== null) {
    const where = await askWhere();
    if (where === null) return;
    if (where === "released") back = plain;
  }
  const said = backWords(name, back);
  if (back.machine === null) await until(() => movedAwayOf(token) === null, 60_000);
  if (movedAwayOf(token) === null) comesBack(token);
  else wentOnThere(token);
  if (said === null) delete continuing.moves[token];
  else failed(said, back.left === null ? null : `What stays: ${back.left}`);
}

const liveThere = (token: string) =>
  rowOfToken(token, (one) => hostOf(one.project) !== null);

/** Puts the row the session had here in place of the one open live there. */
function comesBack(token: string) {
  delete sending.sent[token];
  save();
  const shown = onScreen(token);
  const live = liveThere(token);
  const row = rowHere(token);
  if (live !== undefined && row !== undefined) {
    restoreFailed(live.key, row.key);
    moveDrafts([live.key], row.key);
    forgetReturned(hostOf(live.project)!, token);
  }
  if (live !== undefined) closeHere(live.key);
  if (row !== undefined && shown) {
    closeElsewhere();
    goTo(row.key);
  }
  leaveHosted(live?.project ?? null);
  if (row !== undefined) goesOnHere(row);
}

/** Test seam. */
export function resetSending() {
  sending.sent = {};
  sending.cannot = {};
  sending.hints = {};
  hearing.clear();
}
