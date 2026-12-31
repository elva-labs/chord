/**
 * Moving another machine's session here. The machine holds the session,
 * waiting for a turn or for sessions it started unless told to move now,
 * and sends its latest; the core then fetches and lays the work, places
 * the conversation and makes this machine its home; and the window resumes
 * the conversation under the session's own token, with the one line of
 * what came ahead of the first message the user sends it.
 *
 * Each session has its own progress line. Questions share a dialog.
 * Nothing is asked in the ordinary case. A question comes when
 * work would stay behind, or when the agent or account is missing, which
 * once it is there lets the move go on by itself. The machine is let go
 * while a question stands, so the session can still be used there.
 *
 * When the core cannot read whether the account took this machine as the
 * home, it is asked again until it is known. The core keeps such a move
 * across restarts and lists it by itself.
 *
 * A session that moved can be moved back until its first message here,
 * which the core sees whichever device sends it. While the account has not
 * answered whether it went back, the session goes on nowhere here, and the
 * core is asked again until it has, at once when the account changes. The
 * core lists such a session, also after a restart, and is asked about it
 * once the rows open before the start are back: told that it went, the core
 * lets go of it, and a row restored after that would be a session of this
 * machine. Where the account cannot be asked, the user can start it here all
 * the same, once they confirmed it.
 */
import { windowStorage } from "$lib/windowStorage";
import { SvelteMap } from "svelte/reactivity";
import { untrack } from "svelte";
import { accounts, dirFor, known, OWN_LABEL } from "$lib/accounts.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
import { keepLine } from "$lib/continuedLines";
import {
  core,
  type CannotAsk,
  type Continued,
  type ContinueChecks,
  type ContinueOutcome,
  type ContinueStep,
  type ContinueWaiting,
  type ContinueWaitingRun,
  type ElsewhereSession,
  type MovedBack,
  type MovedHere,
} from "$lib/core";
import { closeElsewhere, elsewhere, leaveHosted, machineName, samePath, showElsewhere } from "$lib/elsewhere.svelte";
import { sayError } from "$lib/flash.svelte";
import { applyDetect, capsOf, installed } from "$lib/harness.svelte";
import { LARGE } from "$lib/goingOn.svelte";
import { arrivedLogin, loginUnread, readLoginStore, sessionDir } from "$lib/logins.svelte";
import { switches } from "$lib/switches.svelte";
import { broughtBack, movedAwayOf, movedMachineId } from "$lib/movedAway.svelte";
import { moveTrust } from "$lib/moveTrust";
import { questionOf, toldLine, type Question } from "$lib/moveWords";
import { openOnOf } from "$lib/openable";
import { apart, apartAtStart } from "$lib/relay.svelte";
import { keepSpot } from "$lib/spot";
import { identityOf, preparations, prepareProject, projectAt, sourceOf } from "$lib/sessionProject.svelte";
import { machineLists } from "$lib/machineLists.svelte";
import { hostFor } from "$lib/machineGroups";
import { besideProject, hostOf } from "$lib/remotePath";
import { canIntegrate } from "$lib/sessionKind.svelte";
import { byKey, close, create, keepTokenFor, label, named, placeAt, rowOfToken, sessions, toldName, type Session } from "$lib/sessions.svelte";
import { cancelHold, checkSource, HoldFailure, holdSource, moveNow as interruptSource, releaseSource, sources } from "$lib/sourceHold.svelte";
import { startup } from "$lib/startup.svelte";
import { handOver } from "$lib/terminals.svelte";
import { goTo, openProject, workspace } from "$lib/workspace.svelte";

/** Where the move of a session stands, as its one line shows it. */
export type Move =
  /** On its way. `late` once its home is being written, when it is too
      late to cancel, and `reason` why the account has not said yet where a
      session sent from here is. */
  | { phase: "moving"; count: number | null; total: number | null; cancelling: boolean; late: boolean; reason?: string }
  | { phase: "asking"; question: Question; waitingForSetup?: boolean }
  /** It stopped, and everything is put back but what `tip` names. */
  | { phase: "failed"; text: string; tip: string | null; again: boolean; restored?: boolean }
  /** Whether its home moved here is not known yet. */
  | { phase: "unsure"; waiting: ContinueWaiting; acting: boolean; tries: number }
  /** Going back to where it came from. `reason` is why the account's last
      answer left open whether it is there. `anyway` is why the account
      cannot be asked, where the user may say that it is not there. */
  | { phase: "returning"; reason: string | null; tries: number; anyway: CannotAsk | null };

/** Where a session that moved here came from, for the line that says so. */
export interface Arrived extends Pick<Continued, "notesMissing" | "notesTooLarge" | "earlier"> {
  switchFromNotes?: boolean;
  machineId: string;
  machine: string;
  at: number;
  checkout: string;
  worktree: boolean;
  branch: string | null;
  kept: string | null;
  /** Messages that waited there came along and went on here. */
  queued: boolean;
  /** It can still be moved back. */
  undo: boolean;
}

export const continuing = $state({
  /** The moves under way, stopped or waiting, by token. */
  moves: {} as Record<string, Move>,
  /** The machine a session of this one is sent to, by token, for as long
      as its move says anything. A move with none is one here. */
  to: {} as Record<string, { device: string; name: string }>,
  /** The sessions that moved here, by token. */
  arrived: {} as Record<string, Arrived>,
  /** The moves the core lists as waiting for the account's answer. */
  waiting: [] as ContinueWaitingRun[],
});

/** Starts the run of a session again. The integrated runs hand it in, as
    they import this module. */
let resumeRun: (key: string) => void = () => {};
export function onResumeRun(given: typeof resumeRun) {
  resumeRun = given;
}
export const resumeRow = (key: string) => resumeRun(key);

/** Picks up a session open live on its machine again, handed in likewise. */
let reattach: (one: ElsewhereSession) => Promise<void> = async () => {};
export function onReattach(given: typeof reattach) {
  reattach = given;
}

/** What a composer holds that was not sent, handed in likewise: taken out
    of the row `key`, and put into the one that takes its place. */
type Drafts<T = unknown> = {
  take: (key: string) => T;
  put: (key: string, drafts: T[]) => void;
  restoreFailed: (key: string, to: string) => void;
};
let drafts: Drafts = { take: () => null, put: () => {}, restoreFailed: () => {} };
export function onDrafts<T>(given: Drafts<T>) {
  drafts = given as Drafts;
}

export const restoreFailed = (key: string, to: string) => drafts.restoreFailed(key, to);

/** Puts what is not sent yet in the rows `from` into the row `to`. */
export function moveDrafts(from: string[], to: string) {
  drafts.put(to, from.map((key) => drafts.take(key)));
}

/** How the user answers a question: go on past it, give the move up, or
    move under another account. */
export type Answer = "go" | "cancel" | { account: string };
const answers = new SvelteMap<string, {
  resolve: (answer: Answer) => void;
  name: string;
  project: string;
  source: string;
  machineId?: string;
}>();

/** The attempt of each move whose request has gone to the core, by token:
    a cancel names it. */
const invoked = new Map<string, string>();

/** The number of the latest listing of the waiting moves; an action on
    one makes it newer, so a listing read before the action does not
    count. */
let listing = 0;

export const words = (error: unknown) => String(error).replace(/^Error: /, "");

/** Identify a session by its home as well as its token. */
export function thereOf(token: string): ElsewhereSession | null {
  const moved = movedAwayOf(token);
  const local = moved && rowHere(token);
  if (moved && local) {
    if (moved.deleted) return null;
    const machineId = movedMachineId(moved);
    const home = machineLists.machines.find(m => m.machine === machineId);
    const listed = home?.rows.find(row => row.token === token);
    return {
      token, project: local.project, title: listed?.title ?? local.title, harness: listed?.harness ?? local.agent,
      harnessAccount: listed?.harnessAccount ?? null, machineId, machine: home?.name ?? moved.machine,
      started: listed?.started ?? null, lastTurn: listed?.lastTurn ?? null,
      turn: listed?.running ? "running" : "idle",
    };
  }
  if (elsewhere.listed?.session.token === token) return elsewhere.listed.session;
  const live = rowOfToken(token, row => hostOf(row.project) !== null);
  const machine = live && machineLists.machines.find(m => hostFor(m) === hostOf(live.project));
  if (live && machine && machine.machine !== null) return {
    token, project: live.project, title: live.title, harness: live.agent, harnessAccount: live.account,
    machineId: machine.machine, machine: machine.name, started: live.startedAt, lastTurn: null,
    turn: machine.rows.find(row => row.token === token)?.running ? "running" : "idle",
  };
  return null;
}

export const nameOf = (machine: string | null) => (machine === null ? "another machine" : apart(machine));

/** Whether the session `token` is the one on screen. */
export function onScreen(token: string): boolean {
  if (elsewhere.open !== null) return elsewhere.open === token;
  return sessions.active !== null && byKey(sessions.active)?.token === token;
}

/** Whether the session `token` takes no message while it moves: it is on
    its way, and no longer waits for its turn there to end. */
export function onItsWay(token: string): boolean {
  const move = continuing.moves[token];
  if (preparations[token]?.cancel || move === undefined || move.phase === "asking" || move.phase === "failed") return false;
  return move.phase !== "moving" || sources[token]?.waiting !== true;
}

/** Whether a move of `token` is under way, asked about or not. */
export function moving(token: string): boolean {
  const phase = continuing.moves[token]?.phase;
  return phase !== undefined && phase !== "failed";
}

/** An account of `harness` a session can move under in place of
    `missing`: the one chosen for every project, else the agent's own. */
function otherAccount(harness: string, missing: string): string | null {
  if (!installed().includes(harness)) return null;
  const wanted = accounts.everywhere;
  if (wanted !== null && wanted !== missing && accounts.list[wanted]?.[harness] !== undefined) return wanted;
  return missing.toLowerCase() === OWN_LABEL.toLowerCase() ? null : OWN_LABEL;
}

/** Whether what a question waits for is on this machine now. */
function there(question: Question): boolean {
  const { missing } = question;
  if (missing === null || !installed().includes(missing.harness)) return false;
  return missing.account === null || accounts.list[missing.account]?.[missing.harness] !== undefined;
}

function fail(token: string, machine: string, tip: string | null) {
  continuing.moves[token] = {
    phase: "failed",
    text: `It could not move here, so it is still on ${machine}.`,
    tip,
    again: true,
  };
}

export const cancelled = (token: string) => {
  const move = continuing.moves[token];
  return move?.phase !== "moving" || move.cancelling;
};

/** Whether the user cancelled the move of `token` on its way. */
const givenUp = (token: string) => continuing.moves[token]?.phase === "moving" && cancelled(token);

/** The oldest unanswered question, even when another move started first. */
export function nextMoveQuestion() {
  for (const [token, { name, project, source }] of answers) {
    const move = continuing.moves[token];
    if (move?.phase !== "asking" || move.waitingForSetup) continue;
    if (continuing.to[token] && !rowHere(token)) continue;
    return { token, question: move.question, name, project, source };
  }
  return null;
}

export function waitForSetup(token: string, waiting: boolean) {
  const move = continuing.moves[token];
  if (move?.phase === "asking") move.waitingForSetup = waiting;
}

export function ask(token: string, question: Question, one?: ElsewhereSession): Promise<Answer> {
  const row = sessions.all.find(session => session.token === token);
  const name = row ? toldName(row) : one?.title || "New session";
  const project = row?.project ?? (elsewhere.listed?.session.token === token ? elsewhere.listed.project : one?.project ?? "");
  const source = one ? machineName(one) : chordAccount.overview.machineName || "this machine";
  continuing.moves[token] = { phase: "asking", question };
  return new Promise<Answer>(resolve => answers.set(token, { resolve, name, project, source, machineId: one?.machineId })).then((answer) => {
    answers.delete(token);
    return answer;
  });
}

/** Answers the question of the session `token`. */
export function answerMove(token: string, answer: Answer) {
  answers.get(token)?.resolve(answer);
}

/** Waits while the relay finds out whether the machine of `one` is there. */
async function found(one: ElsewhereSession): Promise<void> {
  for (let tries = 0; tries < 40 && openOnOf(one)?.kind === "looking" && !cancelled(one.token); tries++)
    await new Promise((resolve) => setTimeout(resolve, 250));
}

/** Preview the change from the source transcript. The receiving core
    checks the final copy again after any outstanding turn finishes. */
export async function explainSwitch(question: Question, one: ElsewhereSession, notes: boolean | undefined, local?: Session) {
  if (!question.other || !one.harness) return question;
  const agent = one.harness;
  let fromNotes: boolean | undefined;
  if (notes === false) fromNotes = false;
  else if (notes && capsOf(agent).resumesAcrossAccounts === false) fromNotes = true;
  if (notes && !fromNotes) {
    const machine = machineLists.machines.find(m => m.machine === one.machineId);
    const listed = machine?.rows.find(r => r.token === one.token);
    const live = local ?? rowOfToken(one.token, r => hostOf(r.project) !== null);
    const row = live ?? (machine && listed && {
      agent, token: one.token, id: listed.conversation, account: listed.harnessAccount,
      project: besideProject(hostFor(machine), listed.project),
      startIn: listed.cwd ? besideProject(hostFor(machine), listed.cwd) : null,
    });
    if (row?.id) {
      try {
        if (loginUnread(row)) await readLoginStore(row.project);
        const { context } = await core().goingOn({
          agent, project: row.project, cwd: row.startIn ?? undefined, session: row.id,
          token: one.token, configDir: sessionDir(row),
        });
        if (context != null) fromNotes = context >= LARGE;
      } catch {
        // The destination checks the final copy.
      }
    }
  }
  const at = local ? "there" : "here";
  const consequence = fromNotes === undefined
    ? `You can still read the earlier messages ${at}.`
    : fromNotes
    ? `Your first message ${at} starts a new conversation from its notes. You can still read the earlier messages.`
    : "The whole conversation comes along.";
  return {
    ...question,
    consequence: question.way ? `With ${question.other}, ${consequence[0].toLowerCase()}${consequence.slice(1)}` : consequence,
  };
}

/** Moves the session here after its machine offers a fresh copy. */
export async function moveHere(token: string): Promise<Session | null> {
  const one = thereOf(token);
  if (one === null || moving(token)) return null;
  const machine = nameOf(one.machine);
  delete continuing.to[token];
  const accepted = new Set<string>();
  let account: string | null = null;
  let cloned: string | undefined;
  let checkout: string | undefined;
  const folders = () => checkout ? [checkout] : workspace.open.map(project => project.path);
  const withClone = (text: string) => cloned ? `${text} The project was cloned to ${cloned}.` : text;
  let rounds = 0;
  const describeClone = () => {
    const move = continuing.moves[token];
    if (!cloned || move?.phase !== "failed") return;
    move.text = withClone([move.text, move.tip].filter(Boolean).join(" "));
    move.tip = null;
  };
  const begin = () => {
    continuing.moves[token] = { phase: "moving", count: null, total: null, cancelling: false, late: false };
  };
  /** Asks what stands in the way; whether the move goes on. */
  const settled = async (question: Question, requiresTrust: boolean): Promise<boolean> => {
    const explained = await explainSwitch(question, one, switches.notes);
    const answer = cancelled(token) ? "cancel" : await ask(token, { ...explained, clone: cloned && withClone("").trim() }, one);
    if (answer === "cancel" || (requiresTrust && answer !== "go")) {
      delete continuing.moves[token];
      return false;
    }
    if (typeof answer === "object") account = answer.account;
    else for (const id of question.ids) accepted.add(id);
    return true;
  };
  // A cancel holds while the machine is let go and between two rounds.
  while (!givenUp(token)) {
    begin();
    let trust: Awaited<ReturnType<typeof moveTrust>> = null;
    let release = true;
    let question: Question | null = null;
    let stop = () => {};
    try {
      await found(one);
      if (cancelled(token)) break;
      const ways = (lines: ContinueChecks["lines"], stage: "sends" | "held") =>
        questionOf(lines, one, accepted, stage, otherAccount);
      const access = openOnOf(one);
      const home = machineLists.machines.find(m => m.machine === one.machineId);
      const source = home?.rows.find(r => r.token === token);
      const login = source ? source.harnessAccount : one.harnessAccount;
      if (access?.kind === "open" && account === null && login && !known(login)) {
        question = ways([{ kind: "noAccount", account: login, id: "account", level: "refuse", text: "" }], "sends");
      }
      const identity = sourceOf(token, one.machineId) ?? identityOf(one.project);
      if (identity) checkout ??= projectAt(identity, null);
      if (access?.kind === "open" && !question) {
        if (identity && !checkout) {
          const { host } = await core().relayOpen(access.device);
          await checkSource(token, host);
          if (cancelled(token)) break;
          const prepared = await prepareProject(token, identity, undefined, undefined, path => { cloned = path; });
          if (!prepared) break;
          checkout = prepared;
        } else if (!identity && (elsewhere.listed?.session.token === token || hostOf(one.project) !== null)) {
          throw new Error("This project has no git remote.");
        }
      }
      if (access?.kind !== "open") {
        continuing.moves[token] = { phase: "failed", again: true, tip: null,
          text: withClone(access?.kind === "off" && access.line.includes("newer Chord")
            ? access.line : `${machine} must be awake and reachable to move this session.`) };
        return null;
      }
      if (!question) {
        // A live session may not have published a transferable copy yet.
        const preview = await core().accountContinueChecks(token, folders(), null, account, true).catch(error => {
          if (words(error) === "That session is not on another machine") return null;
          throw error;
        });
        if (cancelled(token)) break;
        if (!preview && checkout && !cloned) {
          const harness = source?.harness ?? one.harness;
          const selected = account ?? login;
          if (harness && (selected === OWN_LABEL || known(selected))) {
            trust = await moveTrust(checkout, harness, selected, "this computer", dirFor(selected, harness),
              source?.cwd && source.cwd !== source.project
                ? { projectRoot: source.project, folder: source.cwd, platform: home?.platform ?? "unknown" }
                : undefined);
            question = trust?.question ?? null;
          }
        }
        if (preview) {
          checkout ??= preview.project ?? undefined;
          question = ways(preview.lines, "sends");
          if (!question && preview.trustFolder && preview.harness) {
            trust = await moveTrust(preview.trustFolder, preview.harness, account ?? preview.harnessAccount, "this computer", preview.trustConfig);
            question = trust?.question ?? null;
          }
        }
      }
      if (cancelled(token)) break;
      if (question === null) {
        const claim = await holdSource(one, () => cancelled(token));
        if (cancelled(token) || claim === undefined) break;
        const checks = await core().accountContinueChecks(token, folders(), null, account, true);
        if (cancelled(token)) break;
        checkout ??= checks.project ?? undefined;
        question = ways(checks.lines, "held");
        if (!question && checks.trustFolder && checks.harness) {
          trust = await moveTrust(checks.trustFolder, checks.harness, account ?? checks.harnessAccount, "this computer", checks.trustConfig);
          question = trust?.question ?? null;
        }
        if (question === null) {
          stop = await core().onAccountContinueProgress((progress) => {
            const move = continuing.moves[token];
            if (progress.token !== token || move?.phase !== "moving") return;
            const loading = progress.state === "loading";
            move.count = loading ? progress.count : null;
            move.total = loading ? (progress.total ?? null) : null;
            if (progress.step === "home" && progress.state === "started") move.late = true;
          });
          if (cancelled(token)) break;
          invoked.set(token, crypto.randomUUID());
          const outcome = await core().accountContinue(
            {
              token,
              claim,
              folders: folders(),
              into: null,
              account,
              warnings: checks.lines.filter((line) => line.level === "warn").map((line) => line.id).concat([...accepted]),
            },
            invoked.get(token)!,
          );
          release = outcome.outcome !== "continued" && outcome.outcome !== "unsure";
          if (outcome.outcome !== "refused") {
            const session = settle(token, checks.project ?? "", one.title, machine, outcome);
            describeClone();
            return session;
          }
          question = ways(outcome.lines, "held");
          // What changed is nothing to ask about: the next round reads it.
          if (question === null) {
            if (++rounds < 3) continue;
            throw new Error(outcome.lines.map((line) => line.text).join(" "));
          }
        }
      }
    } catch (error) {
      if (cancelled(token)) delete continuing.moves[token];
      else if (error instanceof HoldFailure) continuing.moves[token] = { phase: "failed", again: true, text: `It could not move here, so it is still on ${machine}. ${error.message}`, tip: null };
      else fail(token, machine, words(error));
      describeClone();
      void reattach(one);
      return null;
    } finally {
      invoked.delete(token);
      stop();
      await releaseSource(token, release);
    }
    if (givenUp(token)) break;
    if (!(await settled(question, trust !== null))) {
      void reattach(one);
      return null;
    }
    if (trust) {
      try {
        await trust.grant();
      } catch (error) {
        fail(token, machine, words(error));
        void reattach(one);
        return null;
      }
    }
  }
  // Every way out of the loop above is a cancel before the core began.
  delete continuing.moves[token];
  void reattach(one);
  return null;
}

/** Interrupts the turn the move of `token` waits for. */
export function moveNow(token: string) {
  interruptSource(token);
}

/** Stops the move of `token`: before its request goes, in the window;
    after, by asking the core to stop before its next step. */
export function cancelMove(token: string) {
  const move = continuing.moves[token];
  if (move?.phase === "asking") return answerMove(token, "cancel");
  if (move?.phase !== "moving" || move.cancelling || move.late) return;
  move.cancelling = true;
  cancelHold(token);
  const attempt = invoked.get(token);
  if (attempt !== undefined) void core().accountContinueCancel(attempt);
}

/** Takes the line of a stopped move away. */
export function dismissMove(token: string) {
  if (continuing.moves[token]?.phase !== "failed") return;
  delete continuing.moves[token];
  delete continuing.to[token];
}

export const STEP_WORDS: Record<ContinueStep, string> = {
  conversation: "fetching the conversation",
  commits: "taking in the commits",
  files: "placing the files",
  placing: "placing the conversation",
  home: "moving its home here",
};

export const leftWords = (left: string | null) => (left === null ? "" : ` Not all of it could be undone: ${left}.`);

/** What the line says for how a move ended, and the row it goes on in. */
function settle(
  token: string,
  project: string,
  title: string | null,
  machine: string,
  outcome: Exclude<ContinueOutcome, { outcome: "refused" }>,
): Session | null {
  switch (outcome.outcome) {
    case "continued": {
      const session = resume(project === "" ? outcome.project : project, title, outcome);
      delete continuing.moves[token];
      return session;
    }
    case "failed":
      fail(token, machine, `It stopped while ${STEP_WORDS[outcome.step]}: ${outcome.reason.replace(/\.?$/, ".")}${leftWords(outcome.left)}`);
      break;
    case "cancelled":
      if (outcome.left === null) delete continuing.moves[token];
      else fail(token, machine, leftWords(outcome.left).trim());
      break;
    case "moved":
      continuing.moves[token] = {
        phase: "failed",
        text: `${outcome.machine === null ? "Another machine" : apartAtStart(outcome.machine)} took it first, so it is there now.`,
        tip: outcome.left === null ? null : leftWords(outcome.left).trim(),
        again: false,
      };
      return null;
    case "unsure": {
      const { outcome: _, ...waiting } = outcome;
      const was = continuing.moves[token];
      continuing.moves[token] = { phase: "unsure", waiting, acting: false, tries: was?.phase === "unsure" ? was.tries : 0 };
      void refreshWaiting();
      askAgain(token);
      return null;
    }
  }
  const one = thereOf(token);
  if (one !== null) void reattach(one);
  return null;
}

/** Resumes the conversation placed here in the folder answered, under the
    session's own token and name, with the line of what came waiting to
    go ahead of the first message the user sends it. It opens in the
    conversation view whatever way its agent's sessions run, since that
    view is what carries the line; the user can reopen it in a terminal
    from there. An agent Chord cannot drive in messages opens in a
    terminal, which carries no line and offers no way back. What is on
    screen stays there unless it is this session. */
function resume(project: string, title: string | null, continued: Continued): Session {
  const { token } = continued;
  const claim = claimOf(continued);
  stayed.delete(token);
  cameUnder.set(token, claim);
  forgetTaken(token);
  const shown = onScreen(token);
  const front = sessions.active;
  // The row it had here, as one that went on on another machine and comes
  // back or one opened live on its machine, gives its place to the resumed
  // one. The shells of a row opened on its machine are that machine's.
  // One sent from here and open live there has both.
  const live = rowOfToken(token, (one) => hostOf(one.project) !== null);
  const held = rowHere(token) ?? live;
  const at = held === undefined || held === live ? -1 : sessions.all.indexOf(held);
  const unsent = [...new Set([held, live])].flatMap((row) => (row === undefined ? [] : [drafts.take(row.key)]));
  if (held !== undefined) close(held.key, held !== live);
  if (live !== undefined && held !== live) close(live.key);
  broughtBack(token);
  keepTokenFor(continued.placed.session, token, project);
  keepLine(token, toldLine(continued, chordAccount.overview.machineName));
  const integrated = canIntegrate(continued.harness);
  // The account it runs under is the one its conversation was placed in:
  // none is the agent's own, whatever this project starts under.
  const session = create(
    project,
    continued.placed.session,
    continued.harness,
    continued.folder === project ? null : continued.folder,
    null,
    null,
    continued.harnessAccount,
    undefined,
    integrated ? "integrated" : undefined,
  );
  arrivedLogin(session);
  if (continued.switchFromNotes !== undefined) session.switchFromNotes = continued.switchFromNotes;
  if (claim !== null) unrecorded.set(token, { claim, key: session.key });
  if (integrated) drafts.put(session.key, unsent);
  if (held !== undefined && at >= 0) {
    placeAt(session.key, at);
    handOver(held.key, { project, session: session.key });
  }
  if (title !== null && title.trim() !== "") named(session.key, title.trim());
  continuing.arrived[token] = {
    earlier: continued.earlier, notesMissing: continued.notesMissing, notesTooLarge: continued.notesTooLarge, switchFromNotes: continued.switchFromNotes,
    machineId: continued.machineId,
    machine: nameOf(continued.machine),
    at: Date.now(),
    checkout: continued.checkout,
    worktree: continued.worktree,
    branch: continued.branch,
    kept: continued.kept,
    queued: (continued.transfer?.queue.length ?? 0) > 0,
    undo: false,
  };
  if (integrated) void refreshArrived();
  else stayHere(token);
  if (shown) {
    keepSpot(token);
    closeElsewhere();
    goTo(session.key);
  }
  leaveHosted(live?.project ?? null);
  if (!shown) sessions.active = front !== null && byKey(front) !== null ? front : null;
  return session;
}

/** The sessions that went on here in this window since they moved, with
    the claim they had moved under: that move is not offered to be undone,
    whatever a listing read before says. */
const stayed = new Map<string, string | null>();

/** The claim a session moved here under; null where its machine offered it
    under none. */
const claimOf = (continued: Continued) => continued.transfer?.id ?? null;

const TAKEN = "chord.arrivals";

/** The claim each session last got its row here for, by token, kept across
    reloads: an arrival gives a session its row once. A claim is written
    down once its row is on the record of the open rows, or was closed
    before it got there, so an arrival cut off before that gets its row at
    the next start. It is kept for as long as the core keeps the arrival. */
function readTaken(): Record<string, string> {
  try {
    const read: unknown = JSON.parse(windowStorage.getItem(TAKEN) ?? "{}");
    return read !== null && typeof read === "object" ? (read as Record<string, string>) : {};
  } catch {
    return {};
  }
}
let taken = readTaken();

export function restoreArrivals(saved: unknown) {
  if (saved && typeof saved === "object" && !Array.isArray(saved))
    for (const [token, claim] of Object.entries(saved))
      if (typeof claim === "string") taken[token] = claim;
}

/** A snapshot records the arrival together with its row or explicit close. */
export function recordedArrivals(keys: ReadonlySet<string>) {
  const arrivals = { ...taken };
  for (const [token, { claim, key }] of unrecorded)
    if (keys.has(key) || byKey(key) === null) arrivals[token] = claim;
  return arrivals;
}

/** The claim each session came in under in this window, by token, also one
    whose row is not on the record yet or whose arrival the core let go of. */
const cameUnder = new Map<string, string | null>();

/** The arrivals whose row is not on the record of the open rows yet, by
    token, with that row. */
const unrecorded = new Map<string, { claim: string; key: string }>();

/** The record of the open rows was written with the rows `keys` on it. */
export function rowsRecorded(keys: ReadonlySet<string>) {
  for (const [token, { claim, key }] of unrecorded) {
    // One the user closed meanwhile had its row too.
    if (!keys.has(key) && byKey(key) !== null) continue;
    unrecorded.delete(token);
    saveTaken({ ...taken, [token]: claim });
  }
}

function forgetTaken(token: string) {
  if (taken[token] === undefined) return;
  const { [token]: _, ...others } = taken;
  saveTaken(others);
}

/** Lets go of the claims of `before` whose arrival is not in `list`, all
    that the core keeps: those are never listed again. */
function dropTaken(before: Record<string, string>, list: MovedHere[]) {
  const kept = new Map(list.map((one) => [one.token, claimOf(one.continued)]));
  const over = Object.entries(before).filter(([token, claim]) => taken[token] === claim && kept.get(token) !== claim);
  if (over.length === 0) return;
  const left = { ...taken };
  for (const [token, claim] of over) {
    if (!cameUnder.has(token)) cameUnder.set(token, claim);
    delete left[token];
  }
  saveTaken(left);
}

function saveTaken(now: Record<string, string>) {
  taken = now;
  try {
    windowStorage.setItem(TAKEN, JSON.stringify(taken));
  } catch {
    // Known while the window lasts.
  }
}

/** The number of the latest listing of the sessions that moved here; a
    move back makes it newer, so a listing read before it does not count. */
let arrivals = 0;

/** Reads which sessions can still be moved back, and which are on their
    way back. With `rowsBack`, once this window's rows are, one that moved
    here with no window to hear it gets its row. */
export async function refreshArrived(rowsBack = false): Promise<void> {
  const read = ++arrivals;
  const before = taken;
  let all: MovedHere[];
  try {
    all = await core().accountMovedHere();
  } catch {
    return;
  }
  if (read !== arrivals) return;
  dropTaken(before, all);
  const list = all.filter((one) => one.here !== false);
  const can = new Set(list.map((one) => one.token));
  for (const [token, one] of Object.entries(continuing.arrived)) if (!can.has(token)) one.undo = false;
  for (const one of list) {
    const { token, at, checkout, worktree, branch, kept, returning, undo } = one;
    if (stayed.get(token) === claimOf(one.continued) && !returning) continue;
    const queued = !undo && !returning;
    continuing.arrived[token] = { earlier: one.continued.earlier, notesMissing: one.continued.notesMissing, notesTooLarge: one.continued.notesTooLarge, switchFromNotes: one.continued.switchFromNotes, machineId: one.machineId, machine: nameOf(one.machine), at, checkout, worktree, branch, kept, queued, undo };
    if (returning && !moving(token)) {
      continuing.moves[token] = { phase: "returning", reason: NOT_ASKED, tries: 0, anyway: null };
      askBack(token);
    }
    if (rowsBack && !returning) void openArrived(one);
  }
}

/** This machine's row of the session `token`. */
export const rowHere = (token: string) =>
  rowOfToken(token, (one) => hostOf(one.project) === null);

/** Opens a row for a session that moved here while no window heard it, as
    one reloaded meanwhile or one another machine sent. The row it kept here
    from before it went gives its place. An arrival that had its row is
    known by its claim, so one the user closed since stays closed; one with
    no claim is known by its conversation, kept under its token. */
async function openArrived({ token, title, continued }: MovedHere): Promise<void> {
  const claim = claimOf(continued);
  const fresh = () =>
    claim === null
      ? rowHere(token) === undefined && sessions.tokens[continued.placed.session]?.token !== token && !stayed.has(token)
      : cameUnder.get(token) !== claim && taken[token] !== claim;
  const wanted = () => fresh() && !moving(token) && continuing.arrived[token] !== undefined;
  if (!wanted()) return;
  const open = workspace.open.find((one) => samePath(one.path, continued.project))?.path;
  const project = open ?? (await openProject(continued.project, "background"));
  if (project === null || !wanted()) return;
  // Only an arrival that still needs its row supersedes a stopped move.
  dismissMove(token);
  resume(project, title, continued);
}

/** The session `token` goes on here: its first message was sent, so it is
    no longer offered to go back. */
export function stayHere(token: string) {
  const claim = cameUnder.get(token) ?? taken[token] ?? null;
  if (stayed.get(token) === claim) return;
  stayed.set(token, claim);
  // The core sees the message too, so one sent before the sessions that
  // moved here were read ends the way back as well.
  const one = continuing.arrived[token];
  if (one === undefined) return;
  one.undo = false;
  void core().accountStayHere(token).catch(() => stayed.delete(token));
}

/** Moves the session `token` back to the machine it came from. Files
    changed here since stay as they are, and its line says so. */
export async function undoMove(token: string): Promise<void> {
  if (continuing.arrived[token]?.undo !== true || moving(token)) return;
  continuing.moves[token] = { phase: "returning", reason: null, tries: 0, anyway: null };
  await goBack(token);
}

/** What the line says once a session went back but for what stays here. */
function backWords(from: string, back: Extract<MovedBack, { outcome: "back" }>): string {
  const where = back.machine === null ? `Moved back to ${from}.` : `It is on ${apart(back.machine)} now.`;
  if (back.files && back.conversation) return `${where} Files changed here and its conversation stay here too.`;
  if (back.files) return `${where} Files changed here stay.`;
  if (back.conversation) return `${where} A copy of its conversation stays here.`;
  return where;
}

/** Says that the session `token` may be back where it came from, and asks
    again later. */
function stillReturning(token: string, reason: string, anyway: CannotAsk | null) {
  const move = continuing.moves[token];
  const tries = move?.phase === "returning" ? move.tries + 1 : 1;
  continuing.moves[token] = { phase: "returning", reason, tries, anyway };
  askBack(token);
}

/** Whether the core has the session `token` on its way back. */
async function listedReturning(token: string): Promise<boolean> {
  const list = await core().accountMovedHere().catch((): MovedHere[] => []);
  return list.some((one) => one.token === token && one.returning);
}

/** The sessions whose way back the core is asked about now, and those to
    ask about again as soon as it answers. */
const asking = new Set<string>();
const askNext = new Set<string>();

/** Asks the core to give the session `token` back, one request at a time.
    Before the rows are back it only stays on its way: it is asked about
    once they are. */
async function goBack(token: string): Promise<void> {
  if (!startup.settled) return;
  if (asking.has(token)) {
    askNext.add(token);
    return;
  }
  clearTimeout(asks.get(token));
  asks.delete(token);
  asking.add(token);
  try {
    await giveBack(token);
  } finally {
    asking.delete(token);
  }
  if (askNext.delete(token)) askNow(token);
}

/** Asks at once whether the session `token` went back, and from then on as
    often as at first. */
function askNow(token: string) {
  const move = continuing.moves[token];
  if (move?.phase !== "returning") return;
  move.tries = 0;
  void goBack(token);
}

/** Gives the session `token` back, which ends its run here first, and asks
    again later where the account's answer leaves open whether it went. */
async function giveBack(token: string): Promise<void> {
  const arrival = continuing.arrived[token];
  const from = arrival?.machine ?? "another machine";
  // A listing read before it went, or while it did, does not count.
  arrivals += 1;
  try {
    const back = await core().accountMoveBack(token).finally(() => (arrivals += 1));
    if (back.outcome === "unsure") {
      // The user started it here meanwhile.
      if (continuing.moves[token]?.phase !== "returning") return;
      stillReturning(token, back.reason, back.anyway);
      return;
    }
    const row = rowHere(token);
    const shown = onScreen(token);
    delete continuing.arrived[token];
    if (back.outcome === "gone") {
      // With no row on either machine, its line has nowhere to stand.
      delete continuing.moves[token];
      const name = row === undefined ? "The session" : label(row);
      sayError(`${name} went back to ${from} and is no longer in your account. Its conversation here is under Earlier.`);
    } else if (back.left === null && back.machine === null) delete continuing.moves[token];
    else
      continuing.moves[token] = {
        phase: "failed",
        text: backWords(from, back),
        tip: back.left === null ? null : `What stays: ${back.left}`,
        again: false,
      };
    if (row !== undefined) close(row.key);
    if (shown && back.outcome === "back") {
      const machine = machineLists.machines.find(m => m.machine === arrival?.machineId);
      const source = machine?.rows.find(r => r.token === token);
      if (machine && source && machine.machine && back.machine === null) {
        const project = besideProject(hostFor(machine), source.project);
        elsewhere.listed = { project, session: {
          token, project, title: source.title, harness: source.harness, harnessAccount: source.harnessAccount,
          machineId: machine.machine, machine: machine.name, started: source.started, lastTurn: source.lastTurn,
          turn: source.running ? "running" : "idle",
        }};
      }
      showElsewhere(token);
    }
    // Its row is closed first: until the core hears this, it starts the
    // session nowhere here and writes nothing of it.
    void core().accountMovedBackTold(token).catch(() => {});
  } catch (error) {
    if (continuing.moves[token]?.phase !== "returning") return;
    if (await listedReturning(token)) return stillReturning(token, words(error), null);
    continuing.moves[token] = {
      phase: "failed",
      text: `It could not move back to ${from}, so it is still here.`,
      tip: words(error),
      again: false,
    };
    const row = rowHere(token);
    if (row !== undefined) resumeRun(row.key);
    void refreshArrived();
  }
}

/** Starts the session `token` here that was on its way back, once the user
    confirmed that it is not there. The core refuses while the account can
    be asked. */
export async function startReturning(token: string): Promise<void> {
  const move = continuing.moves[token];
  if (move?.phase !== "returning" || move.anyway === null) return;
  move.anyway = null;
  try {
    await core().sessionStartHereAnyway(token);
  } catch (error) {
    const now = continuing.moves[token];
    if (now?.phase === "returning") now.reason = words(error);
    return;
  }
  clearTimeout(asks.get(token));
  asks.delete(token);
  arrivals += 1;
  delete continuing.moves[token];
  const one = continuing.arrived[token];
  if (one !== undefined) one.undo = false;
  const row = rowHere(token);
  if (row !== undefined) resumeRun(row.key);
}

/** Why a session is still on its way back before this window asked. */
const NOT_ASKED = "It has not said yet where the session is.";

/** Asks again, in a while, whether the session `token` went back. */
function askBack(token: string) {
  const move = continuing.moves[token];
  if (move?.phase !== "returning" || asks.has(token) || !startup.settled) return;
  const wait = ASK_AGAIN[Math.min(move.tries, ASK_AGAIN.length - 1)] * 1000;
  asks.set(token, setTimeout(() => {
    asks.delete(token);
    if (continuing.moves[token]?.phase === "returning") void goBack(token);
  }, wait));
}

/** How long the account is left between the times it is asked again, in
    seconds; the last for every time after. */
export const ASK_AGAIN = [3, 6, 12, 30, 60];
const asks = new Map<string, ReturnType<typeof setTimeout>>();

/** Asks the account again, in a while, whether the move of `token` took. */
function askAgain(token: string) {
  const move = continuing.moves[token];
  if (move?.phase !== "unsure" || move.waiting.onlyForget || asks.has(token)) return;
  const wait = ASK_AGAIN[Math.min(move.tries, ASK_AGAIN.length - 1)] * 1000;
  asks.set(token, setTimeout(() => {
    asks.delete(token);
    void settleUnsure(token);
  }, wait));
}

/** Finishes the move of `token` whose home is not known: takes it again,
    or takes back the rest where an undo of it stopped partway. A move into
    a project that is not open waits until it is, or until the session is
    on screen, which opens it. */
export async function settleUnsure(token: string): Promise<void> {
  const move = continuing.moves[token];
  if (move?.phase !== "unsure" || move.acting || move.waiting.onlyForget) return;
  const run = continuing.waiting.find((one) => one.token === token);
  const project = run?.project ?? "";
  const open = workspace.open.find((one) => samePath(one.path, project))?.path ?? null;
  move.tries += 1;
  // One that is here already has no other row to be opened from.
  if (move.waiting.whole && run?.takenIn !== true && project !== "" && open === null && !onScreen(token)) return askAgain(token);
  move.acting = true;
  listing += 1;
  try {
    if (move.waiting.whole) {
      const into = project === "" ? "" : (open ?? (await openProject(project, "background")));
      if (into !== null) {
        const machine = nameOf(run?.machine ?? thereOf(token)?.machine ?? null);
        const outcome = await core().accountContinueClaim(token);
        if (outcome.outcome !== "refused") settle(token, into, run?.title ?? null, machine, outcome);
      }
    } else if ((await core().accountContinueUndo(token)).left === null) {
      delete continuing.moves[token];
    }
  } catch {
    // The account is asked again.
  }
  const now = continuing.moves[token];
  if (now?.phase === "unsure") now.acting = false;
  await refreshWaiting();
  askAgain(token);
}

/** Lets go of the move of `token` that could not be read back, keeping
    what it put here. */
export async function forgetMove(token: string): Promise<void> {
  const move = continuing.moves[token];
  if (move?.phase !== "unsure" || move.acting) return;
  move.acting = true;
  listing += 1;
  try {
    await core().accountContinueForget(token);
    delete continuing.moves[token];
    continuing.waiting = continuing.waiting.filter((one) => one.token !== token);
  } catch (error) {
    move.acting = false;
    move.waiting.reason = words(error);
  }
  void refreshWaiting();
}

/** Reads the moves whose home is not known from the core, and goes on
    asking about each. A listing read before an action began does not
    count. */
export async function refreshWaiting(): Promise<void> {
  const read = ++listing;
  let list: ContinueWaitingRun[];
  try {
    list = await core().accountContinueWaiting();
  } catch {
    return;
  }
  if (read !== listing) return;
  continuing.waiting = list;
  const listed = new Set(list.map((one) => one.token));
  for (const one of list) {
    const move = continuing.moves[one.token];
    if (move !== undefined && (move.phase !== "unsure" || move.acting)) continue;
    continuing.moves[one.token] = { phase: "unsure", waiting: one.waiting, acting: false, tries: move?.tries ?? 0 };
    askAgain(one.token);
  }
  for (const [token, move] of Object.entries(continuing.moves))
    if (move.phase === "unsure" && !move.acting && !listed.has(token)) delete continuing.moves[token];
}

/** Test seam: nothing moves, moved or waits. */
export function resetContinuing() {
  for (const timer of asks.values()) clearTimeout(timer);
  asks.clear();
  asking.clear();
  askNext.clear();
  answers.clear();
  invoked.clear();
  stayed.clear();
  cameUnder.clear();
  unrecorded.clear();
  taken = readTaken();
  continuing.moves = {};
  continuing.to = {};
  continuing.arrived = {};
  continuing.waiting = [];
}

/** Follows the moves that wait: reads those the core lists now and
    whenever the account changes, and lets a move go on once the agent or
    account it waits for is here. The account is asked at once about each
    session on its way back when the rows open before the start are back, and
    when this machine signs out, in, or in to another account. Answers the
    way to stop. */
export function followContinuing(): () => void {
  const key = "chord.moveLines";
  try {
    const saved: [string, Move, { device: string; name: string } | null][] = JSON.parse(windowStorage.getItem(key) ?? "[]");
    for (const [token, move, to] of saved) {
      if (move.phase !== "asking" && move.phase !== "failed") continue;
      continuing.moves[token] = move.phase === "asking"
        ? { phase: "failed", text: [move.question.text, move.question.clone].filter(Boolean).join(" "), tip: move.question.tip, again: true, restored: true }
        : { ...move, restored: true };
      if (to) continuing.to[token] = to;
    }
  } catch {
    // A damaged record cannot hold up the sessions.
  }
  return $effect.root(() => {
    $effect(() => {
      if (!startup.settled) return;
      for (const [token, move] of Object.entries(continuing.moves)) {
        if (move.phase !== "failed" || !move.restored) continue;
        if (sessions.all.some(row => row.token === token)) continue;
        if (!continuing.to[token] && (!machineLists.ready || thereOf(token) ||
          machineLists.machines.some(machine => machine.rows.some(row => row.token === token)))) continue;
        dismissMove(token);
      }
    });
    $effect(() => {
      const lines = Object.entries(continuing.moves)
        .filter(([, move]) => move.phase === "asking" || move.phase === "failed")
        .map(([token, move]) => [token, move, continuing.to[token]]);
      try {
        windowStorage.setItem(key, JSON.stringify(lines));
      } catch {
        // The lines last while the window does.
      }
    });
    $effect(() => {
      void chordAccount.overview;
      const back = startup.settled;
      untrack(() => {
        void refreshWaiting();
        void refreshArrived(back);
      });
    });
    const account = $derived.by(() => {
      const { signedIn, login, signInRanOut, sync } = chordAccount.overview;
      return JSON.stringify([signedIn, login, signInRanOut, sync.state === "off" || sync.state === "stopped"]);
    });
    $effect(() => {
      void account;
      if (startup.settled) untrack(() => Object.keys(continuing.moves).forEach(askNow));
    });
    $effect(() => {
      for (const [token, move] of Object.entries(continuing.moves)) {
        if (move.phase !== "asking") continue;
        if (move.waitingForSetup && machineLists.ready) {
          const id = answers.get(token)?.machineId;
          const machine = machineLists.machines.find(m => m.machine === id);
          if (machine?.state === "online" && !machine.rows.some(row => row.token === token)) {
            untrack(() => cancelMove(token));
            continue;
          }
        }
        if (continuing.to[token] && !rowHere(token)) untrack(() => cancelMove(token));
        else if (there(move.question)) untrack(() => answerMove(token, "go"));
      }
    });
    // An install in a terminal can finish without another visit to Setup.
    $effect(() => {
      const agents = new Set<string>();
      for (const move of Object.values(continuing.moves)) {
        if (move.phase !== "asking" || !move.waitingForSetup) continue;
        const missing = move.question.missing;
        if (missing?.account === null && !installed().includes(missing.harness)) agents.add(missing.harness);
      }
      if (!agents.size) return;
      let stopped = false;
      const check = async () => {
        await Promise.all([...agents].map(async id => {
          try {
            const report = await core().detect(id);
            if (!stopped && report.path !== null) applyDetect(report, true);
          } catch {
            // A later check can still find the agent.
          }
        }));
        if (!stopped) timer = setTimeout(check, 5000);
      };
      let timer = setTimeout(check, 5000);
      return () => {
        stopped = true;
        clearTimeout(timer);
      };
    });
    // A terminal does not say when something is first written in it, so a
    // session reopened in one has gone on here.
    $effect(() => {
      for (const row of sessions.all)
        if (row.kind === "terminal" && hostOf(row.project) === null && continuing.arrived[row.token]?.undo)
          untrack(() => stayHere(row.token));
    });
  });
}
