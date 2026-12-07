/**
 * Continuing another machine's session here, from its card. The core reads
 * the checks, fetches and lays the work, places the conversation and makes
 * this machine its home; the card shows each step as the core tells it.
 * Once the core answers that it continued, the window resumes the placed
 * conversation in the folder answered, under the session's own token, and
 * has the one line of what came go ahead of the first message the user
 * sends it.
 *
 * When the core cannot read whether the account took this machine as the
 * home, the run waits on the user: claim it again, undo it, or, once an
 * undo stopped partway, keep it as it is. The core keeps that run across
 * restarts and its checks carry it, so the card shows it again.
 */
import { formatBytes } from "$lib/accountStorage.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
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
} from "$lib/core";
import { clock, closeElsewhere } from "$lib/elsewhere.svelte";
import { harnessName } from "$lib/harness.svelte";
import { CONTINUED_HEAD } from "$lib/instructions";
import { tellAhead } from "$lib/integrated.svelte";
import { create, keepTokenFor, named, type Session } from "$lib/sessions.svelte";
import { workspace } from "$lib/workspace.svelte";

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

export const continuing = $state({
  /** The checks last read, by token. */
  checks: {} as Record<string, ContinueChecks>,
  /** Why the checks could not be read, by token. */
  failedChecks: {} as Record<string, string>,
  /** Where the user switched the work to go, by token. */
  into: {} as Record<string, ContinueDestination>,
  /** Runs under way, ended or waiting, by token. */
  runs: {} as Record<string, Run>,
});

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

const words = (error: unknown) => String(error).replace(/^Error: /, "");

function folders(): string[] {
  return workspace.open.map((project) => project.path);
}

/** Reads the checks of the session `token` again, with the work going
    where the user switched it. */
export async function readChecks(token: string): Promise<void> {
  try {
    const checks = await core().accountContinueChecks(token, folders(), continuing.into[token] ?? null, null);
    continuing.checks[token] = checks;
    delete continuing.failedChecks[token];
    const run = continuing.runs[token];
    const waiting = checks.unsure ?? null;
    if (waiting !== null && run?.phase !== "running") {
      const left = run?.phase === "unsure" ? run.left : null;
      continuing.runs[token] = { phase: "unsure", acting: null, left, ...waiting };
    } else if (waiting === null && run?.phase === "unsure" && run.acting === null) {
      delete continuing.runs[token];
    }
  } catch (error) {
    continuing.failedChecks[token] = words(error);
  }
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

/** Continues the session `token` of the project at `project` here. */
export async function continueHere(token: string, project: string, title: string | null): Promise<Session | null> {
  const checks = continuing.checks[token];
  if (checks === undefined || !checks.canContinue || continuing.runs[token]?.phase === "running") return null;
  const backOn = workspace.open.find((one) => one.path === project)?.branch ?? null;
  const into = checks.into;
  continuing.runs[token] = { phase: "running", steps: fresh(), cancelling: false };
  const stop = await core().onAccountContinueProgress((progress) => {
    const run = continuing.runs[progress.token];
    if (progress.token !== token || run?.phase !== "running") return;
    const was = run.steps[progress.step];
    run.steps[progress.step] = {
      state: progress.state,
      count: progress.count ?? was.count,
      remote: progress.remote ?? was.remote,
    };
  });
  try {
    const outcome = await core().accountContinue({
      token,
      folders: folders(),
      into: continuing.into[token] ?? null,
      account: null,
    });
    return settle(token, project, title, outcome, { backOn, into });
  } catch (error) {
    continuing.runs[token] = { phase: "ended", title: "It could not continue here.", detail: words(error) };
    return null;
  } finally {
    stop();
  }
}

/** Asks the core to stop the run of `token` before its next step. */
export function cancelContinuing(token: string) {
  const run = continuing.runs[token];
  if (run?.phase !== "running" || run.cancelling) return;
  run.cancelling = true;
  void core().accountContinueCancel(token);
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
      closeElsewhere();
      return session;
    }
    case "refused":
      continuing.runs[token] = {
        phase: "ended",
        title: "Something changed since the card was read.",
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
        title: `${outcome.machine ?? "Another machine"} took it first.`,
        detail: `It continues there now. ${undoneWords(outcome.left, at)}`,
      };
      void readChecks(token);
      return null;
    case "unsure":
      continuing.runs[token] = {
        phase: "unsure",
        acting: null,
        left: null,
        reason: outcome.reason,
        checkout: outcome.checkout,
        kept: outcome.kept,
        whole: outcome.whole,
      };
      return null;
  }
}

/** Resumes the conversation placed here in the folder answered, under the
    session's own token and name, with the line of what came waiting to
    go ahead of the first message the user sends it. */
function resume(project: string, title: string | null, continued: Continued): Session {
  keepTokenFor(continued.placed.session, continued.token, project);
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
  );
  if (title !== null && title.trim() !== "") named(session.key, title.trim());
  tellAhead(session.key, toldLine(continued, chordAccount.overview.machineName));
  return session;
}

/** Claims the home again for the run of `token` that waits. */
export async function claimAgain(token: string, project: string, title: string | null): Promise<Session | null> {
  const run = continuing.runs[token];
  if (run?.phase !== "unsure" || run.acting !== null) return null;
  run.acting = "claim";
  const backOn = workspace.open.find((one) => one.path === project)?.branch ?? null;
  try {
    const outcome = await core().accountContinueClaim(token);
    return settle(token, project, title, outcome, { backOn, into: null });
  } catch (error) {
    run.acting = null;
    run.reason = words(error);
    return null;
  }
}

/** Undoes the run of `token` that waits. When it stops partway, the run
    waits on with what is left. */
export async function undoContinuing(token: string, project: string): Promise<void> {
  const run = continuing.runs[token];
  if (run?.phase !== "unsure" || run.acting !== null) return;
  run.acting = "undo";
  const backOn = workspace.open.find((one) => one.path === project)?.branch ?? null;
  try {
    const left = await core().accountContinueUndo(token);
    if (left === null) {
      continuing.runs[token] = { phase: "ended", title: "Undone.", detail: undoneWords(null, { backOn, into: null }) };
    } else {
      run.acting = null;
      run.left = left;
      run.whole = false;
    }
  } catch (error) {
    run.acting = null;
    run.left = words(error);
  }
  void readChecks(token);
}

/** Lets go of the run of `token` that waits, keeping the conversation and
    the work as they are. */
export async function keepAsItIs(token: string): Promise<void> {
  const run = continuing.runs[token];
  if (run?.phase !== "unsure" || run.acting !== null) return;
  run.acting = "forget";
  try {
    await core().accountContinueForget(token);
    continuing.runs[token] = {
      phase: "ended",
      title: "Kept as it is.",
      detail: `The work stays in ${run.checkout}${run.kept === null ? "" : `, and this checkout's own changes on ${run.kept}`}.`,
    };
  } catch (error) {
    run.acting = null;
    run.left = words(error);
  }
  void readChecks(token);
}

/** Takes the ended run of `token` off the card. */
export function dismissRun(token: string) {
  if (continuing.runs[token]?.phase === "ended") delete continuing.runs[token];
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
  const from = continued.machine ?? "another machine";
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

/** The words of a step as the card shows it, by where it stands. */
export function stepWords(step: RunStep, now: StepNow, harness: string | null): { text: string; value: string } {
  const product = harness === null ? "the agent" : harnessName(harness);
  const done = now.state === "done";
  switch (step) {
    case "conversation":
      return {
        text: done ? "Conversation fetched" : "Fetching the conversation",
        value: done && now.count !== null ? formatBytes(now.count) : "",
      };
    case "commits":
      if (now.state === "fetching") return { text: `Fetching from ${now.remote ?? "the remote"}`, value: "" };
      return {
        text: done
          ? now.count !== null && now.count > 0
            ? `${plural(now.count, "commit", "commits")} ready`
            : "Commits ready"
          : "Taking in the commits",
        value: "",
      };
    case "files":
      return {
        text: done
          ? now.count !== null && now.count > 0
            ? `${plural(now.count, "file", "files")} placed`
            : "Files placed"
          : "Placing the files",
        value: "",
      };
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
        shown.push({ line, title: "This checkout's own changes go to a branch first" });
        break;
      case "checkoutBusy":
        shown.push({ line, title: "This checkout is busy" });
        break;
      case "noCommit":
        shown.push({ line, title: "There is no commit to go on from" });
        break;
    }
  }
  return shown;
}

/** The strip above the buttons for a warning about the other machine. */
export function stripOf(checks: ContinueChecks, machine: string): { title: string; tip: string; kind: "running" | "newer" } | null {
  const running = checks.lines.find((line) => line.kind === "runningThere");
  if (running !== undefined) return { title: "Continue in both places.", tip: running.text, kind: "running" };
  const newer = checks.lines.find((line) => line.kind === "newerThere") ?? checks.lines.find((line) => line.kind === "cutOff");
  if (newer !== undefined) return { title: `Newer work is still on ${machine}.`, tip: newer.text, kind: "newer" };
  return null;
}
