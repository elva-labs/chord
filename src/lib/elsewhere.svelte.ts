/**
 * Sessions on the user's other machines. The core keeps them: it writes
 * this machine's sessions of projects that sync to the account, deciding
 * which and when, and the account overview carries the other machines'
 * sessions back. The window tells the core of every session it holds,
 * draws the other machines' under each project in a fold of their own
 * below Earlier, and opens a picked session on its machine when possible.
 *
 * Its card offers to continue here or start a fresh session of the
 * same harness in this project, briefed with its notes.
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
import { continuing, runGone } from "$lib/continuing.svelte";
import { installed } from "$lib/harness.svelte";
import { GOING_ON_WAIT } from "$lib/instructions";
import { hostOf } from "$lib/remotePath";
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
import { workspace } from "$lib/workspace.svelte";

/** How often the card's times are said again, in milliseconds. */
export const TICK_MS = 30_000;

/** The most commits not pushed the core counts; more read as this many. */
export const UNPUSHED_MOST = 999;

/** A pick waits to know whether its machine can be opened, is opening
    there, or stays here with its line, as it cannot be opened now. */
type Mode = "pick" | "opening" | "still";

export const elsewhere = $state({
  /** The token of the other machine's session on screen, if any. */
  open: null as string | null,
  /** The session and project in front when it was put on screen; the
      selection gives way once either changes. */
  at: null as { session: string | null; project: string | null; mode: Mode } | null,
  /** The token whose briefing is being fetched to go on from its notes. */
  going: null as string | null,
  /** Why going on from its notes failed, by token. */
  failed: {} as Record<string, string>,
  /** The token whose card asks whether to start here while it still
      runs there. */
  asking: null as string | null,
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
    account says of it now or with no account at all, so its card stays
    within reach. */
export function elsewhereFor(path: string): ElsewhereSession[] {
  const identity = projectOf(path)?.identity;
  const overview = chordAccount.overview;
  const record = overview.projects.find((project) => sameProjectIdentity(project.identity, identity));
  // A session continued here is this machine's from then on, though the
  // overview may list it a while longer. A row of a project on another
  // machine holds that machine's session, which stays listed under other
  // projects until it is live in this window; under its own project its
  // row stands for it.
  const here = new Set(
    sessions.all
      .filter((session) => session.project === path || hostOf(session.project) === null || isLive(session))
      .map((session) => session.token),
  );
  const listed =
    !showsElsewhere(path) || record === undefined
      ? []
      : (overview.elsewhere ?? []).filter((one) => one.project === record.id && !here.has(one.token));
  const waiting = continuing.waiting
    .filter((run) => !runGone(run.token) && waitsUnder(run) === path && !listed.some((one) => one.token === run.token))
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
    be shown under, as a row, with the project its card continues in: its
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
    .filter((run) => !runGone(run.token) && waitsUnder(run) === null && !shown.has(run.token))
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
  // A run that ended and is no longer listed has no row, but its card
  // stays to say how it ended until it is left.
  const ended = continuing.waiting.find((run) => run.token === token && runGone(token));
  if (ended !== undefined) return { session: waitingRow(ended, ""), project: waitsUnder(ended) ?? ended.project ?? "" };
  const row = sessions.all.find((session) => session.token === token);
  const there = (chordAccount.overview.elsewhere ?? []).find((one) => one.token === token);
  if (row !== undefined && there !== undefined && showsElsewhere(row.project))
    return { session: there, project: row.project };
  return null;
}

export function showElsewhere(token: string, mode: Mode = "pick") {
  if (elsewhere.open === token && elsewhere.at && elsewhere.at.mode !== "still" && mode !== "still") {
    // Discovery and connecting share one pick, including its deadline.
    if (mode === "opening") elsewhere.at.mode = mode;
    return;
  }
  elsewhere.open = token;
  elsewhere.at = { session: sessions.active, project: workspace.active, mode };
  elsewhere.asking = null;
}

export function closeElsewhere() {
  elsewhere.open = null;
  elsewhere.at = null;
  elsewhere.asking = null;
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
    has work not pushed, or its card shows a run of continuing it here. */
export function opensByItself(list: ElsewhereSession[]): boolean {
  return list.some(
    (one) =>
      one.turn === "running" ||
      unpushedThere(one) ||
      (one.workSince ?? null) !== null ||
      continuing.runs[one.token] !== undefined,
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
    for what has not reached a remote, or live, for a turn running. */
export interface RowPart {
  text: string;
  tone: "warm" | "live" | null;
}

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** The row's second line after the machine: at most two of how its turn
    and work stand there. */
export function rowParts(one: ElsewhereSession): RowPart[] {
  if (continuing.runs[one.token]?.phase === "unsure") return [{ text: "Continuing waits on you", tone: "warm" }];
  const parts: RowPart[] = [];
  if (one.turn === "running") parts.push({ text: "Running there", tone: "live" });
  if (one.turn === "cutOff") parts.push({ text: "Cut off mid-turn", tone: "warm" });
  const work = one.work;
  if (work !== null && work.unavailable) return [...parts, { text: "Work state unavailable", tone: null }].slice(0, 2);
  if (one.snapshot?.tooLarge === true) parts.push({ text: "Too large to carry", tone: "warm" });
  if (
    one.snapshot?.leftOut?.some(
      (f) => f.reason === "inCommit" || f.reason === "scanLimit",
    )
  )
    parts.push({ text: "Nothing in account", tone: "warm" });
  if (work !== null && work.changed.count > 0) parts.push({ text: `${work.changed.count} not committed`, tone: "warm" });
  if (work !== null && work.unpushed > 0)
    parts.push({ text: `${commitsWord(work.unpushed)} not pushed`, tone: "warm" });
  if ((one.workSince ?? null) !== null) parts.push({ text: "Newer work there", tone: "warm" });
  if (parts.length === 0)
    parts.push({
      text: work === null ? "No work state yet" : !work.remote ? "No remote" : !work.fetched ? "Not fetched" : "All pushed",
      tone: null,
    });
  return parts.slice(0, 2);
}

/** A line of the card's work: its words, optional monospace path, trailing
    quiet hint, tooltip text, and mark. */
export interface WorkLine {
  icon: "branch" | "files" | "ok" | "warn" | "info";
  text: string;
  /** Optional text before `code` (e.g. `"Left out: "`). */
  prefix?: string;
  /** Optional monospace path rendered in `<code>`. */
  code?: string;
  /** Optional text after `code` (e.g. `", 48 MB"`). */
  suffix?: string;
  /** Optional trailing quiet label at the line's end. */
  action?: string;
  tip: string;
  testid?: string;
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

/** When the work shown on the card was captured: the snapshot's time when
    a copy is in the account, otherwise when git status was last read. */
export function workAsOf(one: ElsewhereSession): number | null {
  return carriedAt(one) ?? one.workAt;
}

/** When the work snapshot the account holds for `one` was taken, when it
    holds one that carries. */
export function carriedAt(one: ElsewhereSession): number | null {
  const snap = one.snapshot ?? null;
  return snap !== null && !snap.tooLarge && snap.stream != null && one.snapshotRemoved !== true ? snap.at : null;
}

/** Tooltip for the "Newer work is still on <machine>" warning strip. */
export function newerWorkTip(one: ElsewhereSession): string {
  const since = one.workSince;
  const copyAt = workAsOf(one);
  const lead = one.turn === "cutOff" ? "It slept or quit during a turn. " : "";
  const changes =
    since !== null && since !== undefined
      ? `Changes from ${clock(since)} have not reached the account.`
      : "Newer changes have not reached the account.";
  const copy = copyAt !== null ? ` This copy is from ${clock(copyAt)}.` : "";
  return `${lead}${changes}${copy}`;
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

function inCommitLine(file: LeftOutFile, machine: string): WorkLine {
  return {
    icon: "warn",
    text: `Nothing from this checkout is in the account: ${file.path} is in its unpushed commits.`,
    prefix: "Nothing from this checkout is in the account: ",
    code: file.path,
    suffix: " is in its unpushed commits.",
    tip: leftOutTip(file, machine),
    testid: "elsewhere-snapshot-line",
  };
}

function leftOutLine(file: LeftOutFile, machine: string): WorkLine {
  const suffix = file.size !== null && file.size !== undefined ? `, ${formatBytes(file.size)}` : "";
  return {
    icon: "warn",
    text: `Left out: ${file.path}${suffix}`,
    prefix: "Left out: ",
    code: file.path,
    suffix,
    tip: leftOutTip(file, machine),
    testid: "elsewhere-left-out-line",
  };
}

/** The card's lines describing what work snapshot is in the account and
    which files were held back from it. */
export function snapshotLines(one: ElsewhereSession): WorkLine[] {
  const machine = machineName(one);
  const snap = one.snapshot ?? null;
  if (snap !== null && snap.tooLarge) {
    return [
      {
        icon: "warn",
        text: `Too large to carry · ${formatBytes(snap.size)}`,
        action: "Push the commits",
        tip: `Commits not pushed and changed tracked files are over the 64 MB snapshot limit. Push the commits from ${machine} so the rest fits (this hint is read-only here).`,
        testid: "elsewhere-snapshot-line",
      },
    ];
  }
  if (snap !== null) {
    const scanLimit = (snap.leftOut ?? []).find((file) => file.reason === "scanLimit");
    if (scanLimit !== undefined && snap.stream == null) {
      const noRemote = scanLimit.pattern === "noRemote" || one.work?.remote === false;
      const tipFile = noRemote ? { ...scanLimit, pattern: "noRemote" } : scanLimit;
      return [
        {
          icon: "warn",
          text: noRemote
            ? "No remote to compare with, so its commits can't be checked."
            : "Too many commits not pushed to check. Push them.",
          tip: leftOutTip(tipFile, machine),
          testid: "elsewhere-snapshot-line",
        },
      ];
    }
    const inCommit = (snap.leftOut ?? []).filter((file) => file.reason === "inCommit");
    if (inCommit.length > 0 && snap.stream == null) {
      const more = snap.leftOutMore ?? 0;
      const lines: WorkLine[] = [];
      if (inCommit.length <= 3 && more === 0) {
        for (const file of inCommit) lines.push(inCommitLine(file, machine));
      } else {
        for (const file of inCommit.slice(0, 2)) lines.push(inCommitLine(file, machine));
        const rest = inCommit.slice(2);
        const restCount = rest.length + more;
        const sample = rest
          .slice(0, 4)
          .map((file) => file.path)
          .join(", ");
        lines.push({
          icon: "warn",
          text: `Nothing from this checkout is in the account: ${plural(restCount, "more file", "more files")} matched in its unpushed commits.`,
          tip:
            sample !== ""
              ? `Also matched in unpushed commits on ${machine}: ${sample}. Chord checks file names against the never-carry list and project patterns, not file contents.`
              : `Additional files matched in unpushed commits on ${machine}. Chord checks file names, not file contents.`,
          testid: "elsewhere-left-out-line",
        });
      }
      return lines;
    }
  }
  if (snap !== null && one.snapshotRemoved === true) {
    return [
      {
        icon: "warn",
        text: "Its work is no longer in the account",
        tip: `The copy from ${clock(snap.at)} was removed to make room in storage. What is pushed to the remote stays there.`,
        testid: "elsewhere-snapshot-line",
      },
    ];
  }
  if (snap !== null) {
    const lines: WorkLine[] = [
      {
        icon: "ok",
        text: `In your account · ${formatBytes(snap.size)}`,
        tip: `Encrypted copy from ${clock(snap.at)} holding unpushed commits, staged files and the working tree. Filtered by file name against the never-carry list and git ignores; file contents are not scanned.`,
        testid: "elsewhere-snapshot-line",
      },
    ];
    const items = snap.leftOut ?? [];
    const more = snap.leftOutMore ?? 0;
    if (items.length <= 3 && more === 0) {
      for (const file of items) lines.push(leftOutLine(file, machine));
    } else if (items.length > 0 || more > 0) {
      for (const file of items.slice(0, 2)) lines.push(leftOutLine(file, machine));
      const rest = items.slice(2);
      const restCount = rest.length + more;
      const sample = rest
        .slice(0, 4)
        .map((file) => file.path)
        .join(", ");
      const moreWords =
        rest.length > 4 || more > 0
          ? `${sample}${sample ? " and more" : ""}`
          : sample;
      lines.push({
        icon: "warn",
        text: `Left out: ${plural(restCount, "more file", "more files")}`,
        tip:
          moreWords !== ""
            ? `Also stayed on ${machine}: ${moreWords}.`
            : `Additional files stayed on ${machine}.`,
        testid: "elsewhere-left-out-line",
      });
    }
    return lines;
  }
  const work = one.work;
  if (work !== null && !work.unavailable && (work.unpushed > 0 || work.changed.count > 0)) {
    return [
      {
        icon: "info",
        text: "Not in the account yet",
        tip: `No copy of this work has reached your account yet from ${machine}.`,
        testid: "elsewhere-snapshot-line",
      },
    ];
  }
  return [];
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
  const whose = `${machineName(one)}'s`;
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
    when. Says the time again every [`TICK_MS`] for the card's times.
    Answers the way to stop. */
export function followSessionsHere(rowFor: (session: Session) => SessionHereRow): () => void {
  let last = "";
  const tick = setInterval(() => (elsewhere.now = Date.now()), TICK_MS);
  const stop = $effect.root(() => {
    $effect(() => {
      const rows = sessions.all.filter((session) => session.status !== "failed").map(rowFor);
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
