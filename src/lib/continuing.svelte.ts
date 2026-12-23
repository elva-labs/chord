/**
 * Continuing another machine's session here, from its card. The core reads
 * the checks, fetches and lays the work, places the conversation and makes
 * this machine its home; the card shows each step as the core tells it.
 * Once the core answers that it continued, the window resumes the placed
 * conversation in the folder answered, under the session's own token, and
 * has the one line of what came go ahead of the first message the user
 * sends it.
 *
 * Each read of the checks is numbered, and only the latest one counts: a
 * read that comes back after a newer one, or after a run began, is
 * dropped. Continue waits while a read is under way, and sends where the
 * shown checks put the work, so what runs is what the card showed.
 *
 * When the core cannot read whether the account took this machine as the
 * home, the run waits on the user: claim it again, undo it, or, once an
 * undo stopped partway, keep it as it is. The core keeps that run across
 * restarts and lists it by itself, so the card shows it again whatever
 * the account says of the session now, or with no account at all.
 *
 * A warning on the card can be followed: the user is told when the account
 * says the turn there is over, or when it holds a snapshot of the work
 * there newer than the one the warning was about. A session the account
 * stops listing for a while keeps its watch.
 */
import { apart, apartAtStart } from "$lib/relay.svelte";
import { cancelHold, holdSource, releaseSource } from "$lib/sourceHold.svelte";
import { untrack } from "svelte";
import { formatBytes } from "$lib/accountStorage.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
import { keepLine } from "$lib/continuedLines";
import {
  core,
  type Continued,
  type ContinueCheckLine,
  type ContinueChecks,
  type ContinueDestination,
  type ContinueOutcome,
  type ContinueProgress,
  type ContinueStep,
  type ContinueWaiting,
  type ContinueWaitingRun,
  type ElsewhereSession,
} from "$lib/core";
import { agoWords, carriedAt, clock, closeElsewhere, samePath, showElsewhere } from "$lib/elsewhere.svelte";
import { harnessName } from "$lib/harness.svelte";
import { CONTINUED_HEAD } from "$lib/instructions";
import { broughtBack } from "$lib/movedAway.svelte";
import { tell } from "$lib/notify.svelte";
import { canIntegrate } from "$lib/sessionKind.svelte";
import { close, create, keepTokenFor, named, placeAt, sessions, type Session } from "$lib/sessions.svelte";
import { handOver } from "$lib/terminals.svelte";
import { openProject, workspace } from "$lib/workspace.svelte";

/** A step of the run as the card shows it: the core's, then starting. */
export type RunStep = ContinueStep | "starting";

/** The card's steps, in the order the core runs them. */
export const RUN_STEPS: RunStep[] = ["conversation", "commits", "files", "placing", "home", "starting"];

/** Where a step of the run stands. */
export interface StepNow {
  state: "waiting" | ContinueProgress["state"];
  count: number | null;
  remote: string | null;
}

/** A run of continuing, as its card shows it. */
export type Run =
  | {
      phase: "running";
      steps: Record<RunStep, StepNow>;
      /** Cancel was asked for; the core stops before its next step. */
      cancelling: boolean;
    }
  /** It stopped: what happened and what became of what it did. */
  | { phase: "ended"; title: string; detail: string }
  /** Whether the home moved here could not be read. `left` is what an
      undo could not take back. */
  | ({ phase: "unsure"; acting: "claim" | "undo" | "forget" | null; left: string | null } & ContinueWaiting);

/** A warning the user asked to be told the end of: the turn there
    stopping, or the newer work there reaching the account, which counts
    once the account holds a snapshot newer than `from`, the snapshot it
    held when the watch began. */
export interface Watch {
  kind: "stops" | "arrives";
  from: number | null;
}

export const continuing = $state({
  /** The checks last read, by token. */
  checks: {} as Record<string, ContinueChecks>,
  /** Why the checks could not be read, by token. */
  failedChecks: {} as Record<string, string>,
  /** Where the user switched the work to go, by token. */
  into: {} as Record<string, ContinueDestination>,
  /** A read of the checks is under way, by token. */
  checking: {} as Record<string, boolean>,
  /** Runs under way, ended or waiting, by token. */
  runs: {} as Record<string, Run>,
  /** The runs that wait on the user, as the core lists them. */
  waiting: [] as ContinueWaitingRun[],
  /** The warnings the user asked to be told the end of, by token. */
  watching: {} as Record<string, Watch>,
});

/** The number of the latest read of the checks, by token. */
const reads: Record<string, number> = {};

/** The attempt of each run whose request has gone to the core, by token: a
    cancel names it, and a cancel before it goes stops the run in the
    window alone. */
const invoked = new Map<string, string>();

/** The number of the latest listing of the waiting runs; an action on one
    moves it, so a listing read before the action does not count. */
let listing = 0;

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

const words = (error: unknown) => String(error).replace(/^Error: /, "");

function folders(): string[] {
  return workspace.open.map((project) => project.path);
}

/** Reads the checks of the session `token` again, with the work going
    where the user switched it. Only the latest read counts. */
export async function readChecks(token: string): Promise<void> {
  const read = (reads[token] = (reads[token] ?? 0) + 1);
  continuing.checking[token] = true;
  try {
    const checks = await core().accountContinueChecks(token, folders(), continuing.into[token] ?? null, null);
    if (reads[token] !== read) return;
    continuing.checks[token] = checks;
    delete continuing.failedChecks[token];
  } catch (error) {
    if (reads[token] !== read) return;
    continuing.failedChecks[token] = words(error);
  } finally {
    if (reads[token] === read) delete continuing.checking[token];
  }
}

/** Drops every read of the checks of `token` still under way. */
function dropReads(token: string) {
  reads[token] = (reads[token] ?? 0) + 1;
  delete continuing.checking[token];
}

/** Whether Continue can go with the checks shown: they are read for where
    the user put the work, and no read is under way. */
export function checksReady(token: string): boolean {
  const checks = continuing.checks[token];
  if (checks === undefined || continuing.checking[token] === true) return false;
  const wanted = continuing.into[token];
  return wanted === undefined || checks.into === wanted;
}

/** Sends the work of the session `token` to the other place. */
export function switchPlace(token: string) {
  const now = continuing.checks[token]?.into ?? null;
  continuing.into[token] = now === "worktree" ? "checkout" : "worktree";
  void readChecks(token);
}

function fresh(): Record<RunStep, StepNow> {
  return Object.fromEntries(
    RUN_STEPS.map((step) => [step, { state: "waiting", count: null, remote: null }]),
  ) as Record<RunStep, StepNow>;
}

/** Continues the session `token` of the project at `project` here, with
    the work going where the checks shown put it. */
export async function continueHere(token: string, project: string, title: string | null): Promise<Session | null> {
  const checks = continuing.checks[token];
  const phase = continuing.runs[token]?.phase;
  if (checks === undefined || !checks.canContinue || !checksReady(token) || phase === "running" || phase === "unsure")
    return null;
  dropReads(token);
  const backOn = workspace.open.find((one) => one.path === project)?.branch ?? null;
  const into = checks.into;
  continuing.runs[token] = { phase: "running", steps: fresh(), cancelling: false };
  let stop: () => void;
  try {
    stop = await core().onAccountContinueProgress((progress) => {
      const run = continuing.runs[progress.token];
      if (progress.token !== token || run?.phase !== "running") return;
      const was = run.steps[progress.step];
      run.steps[progress.step] = {
        state: progress.state,
        count: progress.count ?? was.count,
        remote: progress.remote ?? was.remote,
      };
    });
  } catch (error) {
    continuing.runs[token] = { phase: "ended", title: "It could not continue here.", detail: words(error) };
    void readChecks(token);
    return null;
  }
  let cancel = true;
  try {
    const one = chordAccount.overview.elsewhere?.find((row) => row.token === token);
    const transfer = one && await holdSource(one, () => {
      const current = continuing.runs[token];
      return current?.phase !== "running" || current.cancelling;
    });
    const now = continuing.runs[token];
    if (now?.phase === "running" && now.cancelling) {
      continuing.runs[token] = { phase: "ended", title: "Cancelled.", detail: "Nothing was done here." };
      void readChecks(token);
      return null;
    }
    invoked.set(token, crypto.randomUUID());
    const outcome = await core().accountContinue(
      {
        token,
        ...(transfer === undefined ? {} : { transfer }),
        folders: folders(),
        into,
        account: null,
        warnings: checks.lines.filter((line) => line.level === "warn").map((line) => line.id),
      },
      invoked.get(token)!,
    );
    cancel = outcome.outcome !== "continued" && outcome.outcome !== "unsure";
    return settle(token, project, title, outcome, { backOn, into });
  } catch (error) {
    continuing.runs[token] = { phase: "ended", title: "It could not continue here.", detail: words(error) };
    void readChecks(token);
    return null;
  } finally {
    invoked.delete(token);
    stop();
    await releaseSource(token, cancel);
  }
}

/** Stops the run of `token`: before its request goes, in the window; after,
    by asking the core to stop it before its next step. */
export function cancelContinuing(token: string) {
  const run = continuing.runs[token];
  if (run?.phase !== "running" || run.cancelling) return;
  run.cancelling = true;
  cancelHold(token);
  const attempt = invoked.get(token);
  if (attempt !== undefined) void core().accountContinueCancel(attempt);
}

/** What became of what a run did, as the card says it. */
export function undoneWords(left: string | null, at: { backOn: string | null; into: ContinueDestination | null }): string {
  if (left !== null) return `Not all of it could be undone: ${left}.`;
  if (at.into === "worktree") return "What it did here was undone, and the new worktree removed.";
  if (at.backOn !== null) return `What it did here was undone. This checkout is back on ${at.backOn}.`;
  return "What it did here was undone.";
}

const STEP_WORDS: Record<ContinueStep, string> = {
  conversation: "fetching the conversation",
  commits: "taking in the commits",
  files: "laying the files",
  placing: "placing the conversation",
  home: "moving its home here",
};

/** The card's state for how a run ended. */
function settle(
  token: string,
  project: string,
  title: string | null,
  outcome: ContinueOutcome,
  at: { backOn: string | null; into: ContinueDestination | null },
): Session | null {
  switch (outcome.outcome) {
    case "continued": {
      const run = continuing.runs[token];
      if (run?.phase === "running") run.steps.starting = { state: "started", count: null, remote: null };
      const session = resume(project, title, outcome);
      delete continuing.runs[token];
      delete continuing.checks[token];
      delete continuing.into[token];
      delete continuing.watching[token];
      closeElsewhere();
      return session;
    }
    case "refused":
      continuing.runs[token] = {
        phase: "ended",
        title: outcome.lines.every((line) => line.kind === "placing")
          ? outcome.lines.every((line) => line.level === "warn")
            ? "A warning came up once its conversation was read. Nothing was done here."
            : "Its conversation cannot be placed here. Nothing was done here."
          : outcome.lines.every((line) => line.level === "warn")
            ? "A warning came up since the card was read."
            : "Something changed since the card was read.",
        detail: outcome.lines.map((line) => line.text).join(" "),
      };
      void readChecks(token);
      return null;
    case "failed":
      continuing.runs[token] = {
        phase: "ended",
        title: `It stopped while ${STEP_WORDS[outcome.step]}.`,
        detail: `${outcome.reason.replace(/\.?$/, ".")} ${undoneWords(outcome.left, at)}`,
      };
      void readChecks(token);
      return null;
    case "cancelled":
      continuing.runs[token] = { phase: "ended", title: "Cancelled.", detail: undoneWords(outcome.left, at) };
      void readChecks(token);
      return null;
    case "moved":
      continuing.runs[token] = {
        phase: "ended",
        title: `${outcome.machine === null ? "Another machine" : apartAtStart(outcome.machine)} took it first.`,
        detail: `It continues there now. ${undoneWords(outcome.left, at)}`,
      };
      void readChecks(token);
      return null;
    case "unsure": {
      const { outcome: _, ...waiting } = outcome;
      continuing.runs[token] = { phase: "unsure", acting: null, left: null, ...waiting };
      void refreshWaiting();
      return null;
    }
  }
}

/** Where a waiting run's checkout is back on once undone, as its receipt
    says. */
function atOf(run: ContinueWaiting): { backOn: string | null; into: ContinueDestination } {
  return { backOn: run.backOn, into: run.worktree ? "worktree" : "checkout" };
}

/** Resumes the conversation placed here in the folder answered, under the
    session's own token and name, with the line of what came waiting to
    go ahead of the first message the user sends it. It opens in the
    conversation view whatever way its agent's sessions run, since that
    view is what carries the line; the user can reopen it in a terminal
    from there, and the line waits for the next message sent in the
    conversation view. An agent Chord cannot drive in messages opens in a
    terminal, which carries no line. */
function resume(project: string, title: string | null, continued: Continued): Session {
  // A session of this machine that went on on another and comes back has
  // its row here still: the resumed one takes its place, with its shells.
  const held = sessions.all.find((one) => one.token === continued.token);
  const at = held === undefined ? -1 : sessions.all.indexOf(held);
  if (held !== undefined) close(held.key, true);
  broughtBack(continued.token);
  keepTokenFor(continued.placed.session, continued.token, project);
  keepLine(continued.token, toldLine(continued, chordAccount.overview.machineName));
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
    canIntegrate(continued.harness) ? "integrated" : undefined,
  );
  if (held !== undefined) {
    placeAt(session.key, at);
    handOver(held.key, { project, session: session.key });
  }
  if (title !== null && title.trim() !== "") named(session.key, title.trim());
  return session;
}

/** Claims the home again for the run of `token` that waits. A run of a
    project not open, as one claimed from the fold at the foot may be,
    opens its project first, so the session continued is drawn under it;
    when it cannot be opened nothing is claimed, and the run waits on with
    why. */
export async function claimAgain(token: string, project: string, title: string | null): Promise<Session | null> {
  const run = continuing.runs[token];
  if (run?.phase !== "unsure" || run.acting !== null || !run.whole || run.onlyForget) return null;
  run.acting = "claim";
  listing += 1;
  const at = atOf(run);
  try {
    const into = await projectToClaimInto(project);
    if (into === null) {
      run.acting = null;
      run.left = `Its project could not be opened, so nothing was claimed. ${words(workspace.error ?? "")}`.trim();
      return null;
    }
    const outcome = await core().accountContinueClaim(token);
    return settle(token, into, title, outcome, at);
  } catch (error) {
    run.acting = null;
    run.left = words(error);
    return null;
  } finally {
    void refreshWaiting();
  }
}

/** The open project a run of `project` continues in: the one open at that
    path, else the project opened for it under the path the core gave, or
    null when it could not be opened. A run with no project continues in
    none. */
async function projectToClaimInto(project: string): Promise<string | null> {
  if (project === "") return project;
  const open = workspace.open.find((one) => samePath(one.path, project));
  return open !== undefined ? open.path : openProject(project);
}

/** Undoes the run of `token` that waits. When it stops partway, the run
    waits on with what is left. */
export async function undoContinuing(token: string): Promise<void> {
  const run = continuing.runs[token];
  if (run?.phase !== "unsure" || run.acting !== null || run.onlyForget) return;
  run.acting = "undo";
  listing += 1;
  try {
    const undone = await core().accountContinueUndo(token);
    if (undone.left === null) {
      unlist(token);
      continuing.runs[token] = {
        phase: "ended",
        title: "Undone.",
        detail: undoneWords(null, { backOn: undone.backOn, into: undone.worktree ? "worktree" : "checkout" }),
      };
    } else {
      run.acting = null;
      run.left = undone.left;
      run.whole = false;
    }
  } catch (error) {
    run.acting = null;
    run.left = words(error);
  }
  void refreshWaiting();
  void readChecks(token);
}

/** Lets go of the run of `token` that waits, keeping the conversation and
    the work as they are. */
export async function keepAsItIs(token: string): Promise<void> {
  const run = continuing.runs[token];
  if (run?.phase !== "unsure" || run.acting !== null) return;
  run.acting = "forget";
  listing += 1;
  try {
    await core().accountContinueForget(token);
    unlist(token);
    continuing.runs[token] = {
      phase: "ended",
      title: "Kept as it is.",
      detail: `The work stays in ${run.checkout}${run.kept === null ? "" : `, and this checkout's own changes on ${run.kept}`}.`,
    };
  } catch (error) {
    run.acting = null;
    run.left = words(error);
  }
  void refreshWaiting();
  void readChecks(token);
}

/** The tokens of the runs the core lists as waiting, as last read, less
    any let go or undone since. */
let lastListed = $state(new Set<string>());

/** Whether the run of `token` ended and the core no longer lists it: it
    has no row, and its card alone says how it ended until it is left. */
export function runGone(token: string): boolean {
  return continuing.runs[token]?.phase === "ended" && !lastListed.has(token);
}

/** The core no longer holds the run of `token`. */
function unlist(token: string) {
  if (!lastListed.has(token)) return;
  const next = new Set(lastListed);
  next.delete(token);
  lastListed = next;
}

/** Test seam: no run waits, and none was listed. */
export function resetWaiting() {
  continuing.waiting = [];
  lastListed = new Set();
}

/** Reads the runs that wait on the user from the core, and has each one's
    card show it waiting. A run being claimed, undone or let go is left to
    its action, and a listing read before an action began does not count. */
export async function refreshWaiting(): Promise<void> {
  const read = ++listing;
  let list: ContinueWaitingRun[];
  try {
    list = await core().accountContinueWaiting();
  } catch {
    return;
  }
  if (read !== listing) return;
  const listed = new Set(list.map((one) => one.token));
  lastListed = listed;
  // A run that ended stays known until its card lets the ending go, so
  // the card can say what became of it; it has no row meanwhile.
  const ended = continuing.waiting.filter(
    (one) => !listed.has(one.token) && continuing.runs[one.token]?.phase === "ended",
  );
  continuing.waiting = [...list, ...ended];
  for (const one of list) {
    const run = continuing.runs[one.token];
    if (run?.phase === "running" || (run?.phase === "unsure" && run.acting !== null)) continue;
    const left = run?.phase === "unsure" ? run.left : null;
    continuing.runs[one.token] = { phase: "unsure", acting: null, left, ...one.waiting };
  }
  for (const [token, run] of Object.entries(continuing.runs))
    if (run.phase === "unsure" && run.acting === null && !listed.has(token)) delete continuing.runs[token];
}

/** Asks to be told when the warning on the card of `one` ends, or takes
    the ask back. */
export function toggleWatch(one: ElsewhereSession, kind: Watch["kind"]) {
  if (continuing.watching[one.token]?.kind === kind) delete continuing.watching[one.token];
  else continuing.watching[one.token] = { kind, from: carriedAt(one) };
}

/** Whether what a watch waits for has come, for the session as the account
    lists it now. One the account does not list now has not: the watch
    waits for it to be listed again. A turn has stopped once the account
    says it is idle; a turn cut off has not. Newer work has reached the
    account once it holds a snapshot newer than the watched one, taken no
    earlier than the first change it knows of there. */
export function watchEnded(watch: Watch, now: ElsewhereSession | undefined): boolean {
  if (now === undefined) return false;
  if (watch.kind === "stops") return now.turn === "idle";
  const at = carriedAt(now);
  if (at === null || (watch.from !== null && at <= watch.from)) return false;
  const since = now.workSince ?? null;
  return since === null || at >= since;
}

/** What the user is told when a watch ends. */
export function watchWords(watch: Watch, one: ElsewhereSession): { title: string; body: string } {
  const machine = one.machine === null ? "The other machine" : apart(one.machine);
  const name = one.title?.trim() || "Untitled session";
  return watch.kind === "stops"
    ? { title: name, body: `Its turn on ${machine} stopped. It can be continued here.` }
    : { title: name, body: `Its newer work from ${machine} reached the account.` };
}

/** Lists the runs that wait on the user now and whenever the account
    changes, and tells the user of each watch that ends. Answers the way
    to stop. */
export function followContinuing(): () => void {
  void refreshWaiting();
  return $effect.root(() => {
    $effect(() => {
      void chordAccount.overview;
      untrack(() => void refreshWaiting());
    });
    $effect(() => {
      const listed = chordAccount.overview.elsewhere ?? [];
      for (const [token, watch] of Object.entries(continuing.watching)) {
        const now = listed.find((one) => one.token === token);
        if (now === undefined || !watchEnded(watch, now)) continue;
        untrack(() => {
          delete continuing.watching[token];
          const said = watchWords(watch, now);
          tell(JSON.stringify(["continue-watch", token]), said.title, said.body, () => showElsewhere(token));
        });
      }
    });
  });
}

/** Takes the ended run of `token` off the card, and forgets the run once
    the core no longer lists it as waiting. */
export function dismissRun(token: string) {
  if (continuing.runs[token]?.phase !== "ended") return;
  delete continuing.runs[token];
  if (!lastListed.has(token)) continuing.waiting = continuing.waiting.filter((one) => one.token !== token);
}

/** A list read out: "a", "a and b", "a, b, and c". */
function listed(parts: string[]): string {
  if (parts.length <= 1) return parts.join("");
  if (parts.length === 2) return `${parts[0]} and ${parts[1]}`;
  return `${parts.slice(0, -1).join(", ")}, and ${parts[parts.length - 1]}`;
}

/** The one line the agent is told ahead of the first message the user
    sends a session continued on `here`: where it moved from, what came
    with it and what was left out, and where paths in the project start. */
export function toldLine(continued: Continued, here: string): string {
  const from = continued.machine === null ? "another machine" : apart(continued.machine);
  const came = ["the conversation"];
  const branch = continued.branch === null ? "a detached commit" : `branch ${continued.branch}`;
  if (continued.workNotCarried === null) {
    const at = continued.head === null ? "" : ` at ${continued.head.slice(0, 7)}`;
    const commits =
      continued.unpushed > 0 ? ` with ${plural(continued.unpushed, "commit", "commits")} not pushed` : "";
    came.push(`${branch}${at}${commits}`);
    if (continued.changed > 0) {
      const asOf = continued.workAt === null ? "" : ` as of ${clock(continued.workAt)}`;
      came.push(`${plural(continued.changed, "file", "files")} not committed${asOf}`);
    }
  }
  const parts = [`${CONTINUED_HEAD}${here}, moved from ${from}. With it came ${listed(came)}.`];
  if (continued.workNotCarried !== null)
    parts.push(`Its work did not come; it goes on from ${branch} as the remote has it.`);
  if (continued.leftOut.length > 0) {
    const named = continued.leftOut.map((file) =>
      file.size === undefined || file.size === null ? file.path : `${file.path}, ${formatBytes(file.size)}`,
    );
    const more = continued.leftOutMore > 0 ? ` and ${continued.leftOutMore} more` : "";
    parts.push(`Left out: ${named.join("; ")}${more}.`);
  }
  const root = continued.worktree ? continued.checkout : continued.project;
  parts.push(`Paths in the project now start at ${root}; anything outside the project may differ.`);
  return parts.join(" ");
}

/** What the card knows of the work coming, for its steps. */
export interface Coming {
  /** The commit the branch is at, and the branch. */
  head: string | null;
  branch: string | null;
  /** Files not committed there. */
  files: number;
}

/** The words of a step being undone, undone, stopped by a failure or by a
    cancel. */
function backWords(step: RunStep, state: StepNow["state"], product: string): string | null {
  const back: Record<RunStep, [string, string, string, string]> = {
    conversation: ["Dropping the conversation", "Conversation dropped", "Could not fetch the conversation", "Cancelled before the conversation came"],
    commits: ["Taking the commits back", "Commits taken back", "Could not take in the commits", "Cancelled before the commits"],
    files: ["Taking the files back out", "Files taken back out", "Could not place the files", "Cancelled before the files"],
    placing: [`Taking it out of ${product}`, `Taken out of ${product}`, `Could not place it in ${product}`, `Cancelled before placing it in ${product}`],
    home: ["Undoing its home", "Its home is as it was", "Could not move its home here", "Cancelled before its home moved"],
    starting: ["Stopping", "Stopped", `Could not start ${product}`, "Cancelled"],
  };
  const [undoing, undone, failed, cancelled] = back[step];
  switch (state) {
    case "undoing":
      return undoing;
    case "undone":
      return undone;
    case "failed":
      return failed;
    case "cancelled":
      return cancelled;
    default:
      return null;
  }
}

/** The words of a step as the card shows it, by where it stands, with its
    value and the tip of what it did. */
export function stepWords(
  step: RunStep,
  now: StepNow,
  harness: string | null,
  coming: Coming = { head: null, branch: null, files: 0 },
): { text: string; value: string; tip?: string } {
  const product = harness === null ? "the agent" : harnessName(harness);
  const done = now.state === "done";
  const back = backWords(step, now.state, product);
  if (back !== null) return { text: back, value: "" };
  switch (step) {
    case "conversation":
      return {
        text: done ? "Conversation ready" : "Fetching the conversation",
        value: done && now.count !== null ? formatBytes(now.count) : "",
        tip: done ? "Fetched from the account and checked." : undefined,
      };
    case "commits": {
      if (now.state === "fetching") return { text: `Fetching from ${now.remote ?? "the remote"}`, value: "" };
      const short = coming.head === null ? "" : coming.head.slice(0, 7);
      return {
        text: done
          ? now.count !== null && now.count > 0
            ? `${plural(now.count, "commit", "commits")} ready`
            : "Commits ready"
          : "Taking in the commits",
        value: done ? short : "",
        tip: done && coming.branch !== null ? `On branch ${coming.branch}.` : undefined,
      };
    }
    case "files": {
      const files = now.count ?? coming.files;
      return {
        text: done
          ? files > 0
            ? `${plural(files, "file", "files")} placed`
            : "Files placed"
          : files > 0
            ? `Placing ${plural(files, "file", "files")}`
            : "Placing the files",
        value: "",
      };
    }
    case "placing":
      return { text: done ? `Placed in ${product}` : `Placing it in ${product}`, value: "" };
    case "home":
      return { text: done ? "Its home is here now" : "Moving its home here", value: "" };
    case "starting":
      return { text: `Starting ${product}`, value: "" };
  }
}

/** A check's line as the card shows it: short words, the core's sentence
    as its tip. */
export interface CheckShown {
  line: ContinueCheckLine;
  title: string;
  code?: string;
  /** Words after `code`. */
  after?: string;
  /** The way out the line offers. */
  action?: "change" | "install" | "account";
}

/** The card's lines for the checks, without those the strip or the work's
    own lines already say. */
export function checkLines(checks: ContinueChecks, project: string, snapshotSays: boolean): CheckShown[] {
  const shown: CheckShown[] = [];
  const switchable = checks.places.length > 1;
  for (const line of checks.lines) {
    switch (line.kind) {
      case "runningThere":
      case "cutOff":
      case "newerThere":
        break;
      case "leftOut":
      case "workNotCarried":
        if (!snapshotSays)
          shown.push({ line, title: line.kind === "leftOut" ? "Some files are left out" : "Its work did not reach the account" });
        break;
      case "noProject":
        shown.push({ line, title: "The project is not open here" });
        break;
      case "noHarness":
        shown.push({
          line,
          title: `${line.harness === null ? "Its agent" : harnessName(line.harness)} is not installed here`,
          action: line.harness === null ? undefined : "install",
        });
        break;
      case "cannotCarry":
        shown.push({ line, title: `${harnessName(line.harness)} cannot carry its conversation` });
        break;
      case "notReadyHere":
        shown.push({ line, title: `${harnessName(line.harness)} cannot take its conversation here yet` });
        break;
      case "noAccount":
        shown.push({ line, title: `The account ${line.account} is not here`, action: "account" });
        break;
      case "noConversation":
        shown.push({ line, title: "Its conversation has not reached the account" });
        break;
      case "version":
        shown.push({ line, title: `It ran on version ${line.from}, here is ${line.here}` });
        break;
      case "acrossSystems":
        shown.push({ line, title: "It ran on another system" });
        break;
      case "placing":
        shown.push({
          line,
          title:
            line.level === "warn"
              ? `Continuing loses what ${harnessName(line.harness)} here kept of it`
              : `${harnessName(line.harness)} here cannot take it in`,
        });
        break;
      case "workGoes": {
        const action = switchable ? ("change" as const) : undefined;
        if (line.into === "checkout") {
          const place = checks.places.find((one) => one.into === "checkout");
          const clean = place !== undefined && !place.changesHere && !place.busy;
          shown.push({ line, title: clean ? "This checkout · clean" : "This checkout", action });
        } else {
          const folder =
            line.folder.startsWith(`${project}/`) || line.folder.startsWith(`${project}\\`)
              ? line.folder.slice(project.length + 1)
              : line.folder;
          shown.push({ line, title: "New worktree: ", code: folder, action });
        }
        break;
      }
      case "keepsChanges":
        shown.push({ line, title: "This checkout's own changes go to ", code: line.name, after: " first" });
        break;
      case "checkoutBusy":
        shown.push({ line, title: "This checkout is busy" });
        break;
      case "noCommit":
        shown.push({ line, title: "There is no commit to go on from" });
        break;
      case "recordUnreadable":
        shown.push({ line, title: "Runs left waiting could not be read" });
        break;
    }
  }
  return shown;
}

/** The strip above the buttons for a warning about the other machine,
    said from the times the checks give: when the turn there started, when
    the machine went quiet, when files changed there, and when the work in
    the account is from. Both are said when it runs and has newer work. */
export function stripOf(
  checks: ContinueChecks,
  machine: string,
  workAt: number | null = null,
  now = Date.now(),
): { title: string; tip: string; kind: "running" | "newer" } | null {
  let running: string | null = null;
  let newer: string | null = null;
  for (const line of checks.lines) {
    if (line.kind === "runningThere") {
      const started = line.since === null ? `${machine} is in a turn now.` : `${machine} started its turn ${agoWords(line.since, now)}.`;
      const after = workAt === null ? "from now on" : `after ${clock(workAt)}`;
      running = `${started} Continuing here runs it in two places: what ${machine} does ${after} stays on ${machine}, kept on a branch of its own.`;
    } else if (line.kind === "cutOff") {
      const at = line.at === null ? "during a turn" : `during a turn at ${clock(line.at)}`;
      const copy = line.workAt === null ? "" : ` The work here is from ${clock(line.workAt)}.`;
      newer = `${machine} went to sleep or quit ${at}.${copy} What it did after that is still on ${machine}.`;
    } else if (line.kind === "newerThere" && newer === null) {
      const copy = line.workAt === null ? "" : ` The work here is from ${clock(line.workAt)}.`;
      newer = `${machine} changed files at ${clock(line.since)} that have not reached the account.${copy}`;
    }
  }
  if (running !== null)
    return { title: "Continue in both places.", tip: newer === null ? running : `${running} ${newer}`, kind: "running" };
  if (newer !== null) return { title: `Newer work is still on ${machine}.`, tip: newer, kind: "newer" };
  return null;
}
