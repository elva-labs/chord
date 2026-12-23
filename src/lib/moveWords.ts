/**
 * The words of a session's move here: what its one line says at each
 * point, the questions that stop it, the line where it arrived, and what
 * its agent is told ahead of the first message.
 */
import { formatBytes } from "$lib/accountStorage.svelte";
import type { AccountOverview, CannotAsk, ContinueCheckLine, Continued, ElsewhereSession, LeftOutFile, NoCopy } from "$lib/core";
import { carriedAt, clock, keptNotes, lastThere, leftOutTip, machineName } from "$lib/elsewhere.svelte";
import { harnessLabel, harnessName } from "$lib/harness.svelte";
import { CONTINUED_HEAD } from "$lib/instructions";
import { apart, atStart } from "$lib/relay.svelte";
import type { OpenOn } from "$lib/openable";
import { dayName } from "$lib/thread";

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** Something the user settles before a session moves. */
export interface Question {
  text: string;
  tip: string | null;
  /** The checks that raised it, which going on accepts. */
  ids: string[];
  /** What the main button does: go on past it, or fix it, after which the
      move goes on by itself. None where nothing here can. */
  way: { kind: "accept" | "install" | "account" | "notes"; label: string } | null;
  /** The agent or account the move waits to be here. */
  missing: { harness: string; account: string | null } | null;
  /** Another account it can move under. */
  other: string | null;
}

/** When the copy of `one` in the account is from. */
function copyAt(one: ElsewhereSession): number | null {
  return one.copy?.at ?? carriedAt(one) ?? lastThere(one);
}

/** A copy's time as it is said, with its day when that is not today. */
function saidAt(at: number): string {
  const day = dayName(at);
  return day === "today" ? clock(at) : `${day} ${clock(at)}`;
}

/** How the copy of a session stands in its view. */
export interface CopySeen {
  /** The copy on screen, and when it is from where that is known. */
  shown: { head: string; at: number | null } | null;
  /** Why the copy the account holds now cannot be read; null while it is
      read or shown. With a copy on screen, that one is older. */
  none: { why: NoCopy; reason: string | null } | null;
}

/** What the line says of a session that is not open live on its machine. */
export interface Still {
  text: string;
  tip: string | null;
  /** The text says how far the copy a move goes on from reaches, so the
      move does not ask about that again. */
  copy: boolean;
  /** It can be moved here. */
  move: boolean;
  /** Reads the copy again, where that failed. */
  again: (() => void) | null;
}

/** Why the copy of `one` cannot be read, to go on from why its machine
    cannot be opened. */
function noCopyWords(why: NoCopy, one: ElsewhereSession): string {
  switch (why) {
    case "notSynced":
      return "its conversation has not reached your account";
    case "removed":
      return "your account no longer holds its conversation";
    case "damaged":
      return "its copy in your account is damaged";
    case "newer":
      return "its copy needs a newer Chord or agent than this machine has";
    case "changing":
      return "its copy in your account did not match its record";
    case "agent":
      return `${one.harness === null ? "its agent" : harnessName(one.harness)} cannot read its copy on this machine`;
    case "unreached":
      return "your account cannot be reached to read its copy";
    case "cancelled":
    case "failed":
      return "its copy could not be read here";
  }
}

const capital = (text: string) => `${text.charAt(0).toUpperCase()}${text.slice(1)}`;

/** The line of `one` while it is not open live: `there` is whether its
    machine can be opened, `failed` why opening it failed, `movable`
    whether it can move here, and `again` reads the copy again. */
export function stillLine(
  one: ElsewhereSession,
  there: OpenOn | null,
  failed: string | null,
  { shown, none }: CopySeen,
  movable: boolean,
  again: () => void,
): Still {
  // An older copy on screen stays while a newer one cannot be read.
  const older = shown !== null && none !== null;
  const missing = older ? null : none;
  const at = shown === null ? copyAt(one) : shown.at;
  const its = at === null ? "its last copy" : `its copy from ${saidAt(at)}`;
  const line = (text: string, tip: string | null, move = movable): Still => ({
    text: older ? `${text} A newer copy could not be read.` : text,
    tip: none === null ? tip : (none.reason ?? (older ? `${capital(noCopyWords(none.why, one))}.` : tip)),
    copy: false,
    move,
    again: older || (none !== null && ["changing", "unreached", "cancelled", "failed"].includes(none.why)) ? again : null,
  });
  if (failed !== null)
    return line(`${failed} ${missing === null ? `This is ${its}` : capital(noCopyWords(missing.why, one))}.`, null);
  if (there?.kind === "open")
    return { text: `Opening on ${there.name}…`, tip: null, copy: false, move: false, again: null };
  if (there?.kind === "looking")
    return line(missing === null ? `Looking for ${there.name}. This is ${its}.` : `Looking for ${there.name}…`, null, false);
  const midway = one.turn !== "idle" || (one.workSince ?? null) !== null;
  // The move goes on from the copy the account holds now.
  const current = shown === null || shown.head === one.copy?.head;
  if (none === null && midway && current && there?.kind !== "closed")
    return { ...line("", null), ...copyLine(one), copy: true };
  const why = there?.line ?? `${atStart(machineName(one))} cannot be reached now.`;
  const asleep = there?.kind === "off" && there.word !== undefined;
  const rest = missing === null ? `this is ${its}` : noCopyWords(missing.why, one);
  // What the user is asked to do stands as a sentence of its own.
  const text = why.startsWith("Update ") ? `${why} ${capital(rest)}.` : `${why.slice(0, -1)}, and ${rest}.`;
  return line(text, asleep ? null : (there?.tip ?? null));
}

/** A machine cut off in a turn, or with work it could not send: how far
    the copy goes. */
export function copyLine(one: ElsewhereSession): { text: string; tip: string } {
  const machine = machineName(one);
  const at = copyAt(one);
  const lead =
    one.turn === "cutOff"
      ? `${atStart(machine)} fell asleep during a turn`
      : one.turn === "running"
        ? `${atStart(machine)} was in a turn when it was last heard from`
        : `${atStart(machine)} has newer work it could not send`;
  return {
    text: `${lead}, so this goes on from ${at === null ? "its last copy" : saidAt(at)}.`,
    tip: `Anything done there after that stays on ${machine}, kept on a branch of its own.`,
  };
}

function filesQuestion(files: LeftOutFile[], more: number, machine: string, sent: boolean): { text: string; tip: string } {
  const count = files.length + more;
  const at = sent ? "here" : `on ${machine}`;
  const names = files.map((file) => `${file.path}: ${leftOutTip(file, machine)}`);
  if (more > 0) names.push(`And ${plural(more, "more file", "more files")}.`);
  const tip = names.join("\n");
  if (count !== 1 || files.length === 0) return { text: `${plural(count, "file", "files")} cannot move and stay ${at}.`, tip };
  const name = files[0].path.split("/").pop()!;
  const why = files[0].reason === "tooLarge" ? "is too large to move" : "cannot move";
  return { text: `${name} ${why} and stays ${at}.`, tip };
}

/** Which checks a machine that is reachable settles by itself: it sends
    its latest before it lets go of the session. */
const SENT_FIRST: ContinueCheckLine["kind"][] = ["noConversation", "workNotCarried", "newerThere", "runningThere", "cutOff", "noCommit"];

/** The checks the user is not asked about: their work goes to a place of
    its own, and the agent is told what differs. */
const QUIET: ContinueCheckLine["kind"][] = ["version", "acrossSystems", "workGoes", "keepsChanges", "checkoutBusy"];

/** What to ask before the move of `one` goes on, from the checks as read;
    null when nothing stands in its way. `sends` says the machine is
    reachable and has yet to send its latest, `held` that it has. `to`
    names the machine it is sent to from this one, whose checks they are:
    nothing missing there can be put right from here. */
export function questionOf(
  lines: ContinueCheckLine[],
  one: ElsewhereSession,
  accepted: ReadonlySet<string>,
  stage: "sends" | "held" | "copy",
  accounts: (harness: string, missing: string) => string | null = () => null,
  to: string | null = null,
): Question | null {
  const machine = to === null ? machineName(one) : "this machine";
  const stays = to === null ? `stays on ${machine}` : "stays here";
  const there = to ?? "this machine";
  const open = lines.filter(
    (line) =>
      line.level !== "info" &&
      !(line.level === "warn" && (QUIET.includes(line.kind) || accepted.has(line.id))) &&
      !(stage === "sends" && SENT_FIRST.includes(line.kind)) &&
      !(stage === "held" && line.level === "warn" && ["newerThere", "runningThere", "cutOff"].includes(line.kind)),
  );
  // What nothing gets past comes first: there is no use in accepting a
  // loss for a move that cannot be made.
  const line = open.find((each) => each.level === "refuse") ?? open[0];
  if (line === undefined) return null;
  const question = (text: string, more: Partial<Question> = {}): Question => ({
    text,
    // The other machine's own words are about itself.
    tip: line.text === text || to !== null ? null : line.text,
    ids: [line.id],
    way: line.level === "refuse" ? null : { kind: "accept", label: to === null ? "Move here" : `Move to ${to}` },
    missing: null,
    other: null,
    ...more,
  });
  switch (line.kind) {
    case "leftOut":
      return question("", { ...filesQuestion(line.files, line.more, machine, to !== null), way: { kind: "accept", label: line.files.length + line.more === 1 ? "Move without it" : "Move without them" } });
    case "workNotCarried": {
      const why = {
        tooLarge: "is too large to move",
        heldBack: "holds files that never leave it",
        removed: "is no longer in your account",
        none: "has not reached your account",
      }[line.why];
      return question(`Its work ${why} and ${stays}.`, {
        way: line.level === "refuse" ? null : { kind: "accept", label: "Move without it" },
      });
    }
    case "cutOff":
    case "newerThere":
    case "runningThere": {
      const same = open.filter((each) => ["newerThere", "runningThere", "cutOff"].includes(each.kind));
      return question("", { ...copyLine(one), ids: same.map((each) => each.id) });
    }
    case "noHarness": {
      const name = line.harness === null ? "Its agent" : harnessName(line.harness);
      return question(`${name} is not installed on ${there}.`, {
        way: line.harness === null || to !== null ? null : { kind: "install", label: `Install ${name}…` },
        missing: line.harness === null || to !== null ? null : { harness: line.harness, account: null },
      });
    }
    case "noAccount": {
      const harness = one.harness ?? "";
      const name = harness === "" ? "account" : `${harnessName(harness)} account`;
      return question(`Its ${name}, ${line.account}, is not on ${there}.`, {
        way: to === null ? { kind: "account", label: "Sign in…" } : null,
        missing: to === null ? { harness, account: line.account } : null,
        other: accounts(harness, line.account),
      });
    }
    case "cannotCarry":
      return question(`${harnessName(line.harness)} cannot bring its conversation along.`, {
        way: to === null && keptNotes(one.notes) ? { kind: "notes", label: "Start from its notes" } : null,
      });
    case "notReadyHere":
      return question(`${harnessName(line.harness)} cannot take its conversation on ${there} yet.`);
    case "noConversation":
      return question(`Its conversation has not reached your account, so it ${stays}.`);
    case "noProject":
      return question(`Its project is not open on ${there}.`);
    case "noCommit":
      return question(`There is no commit ${to === null ? "here" : `on ${to}`} for its work to go on from.`);
    case "version":
      return question(`It needs ${one.harness === null ? "its agent" : harnessName(one.harness)} ${line.from}, and ${there} has ${line.here}.`);
    case "placing":
      return line.level === "warn"
        ? question(`Moving it replaces the older copy ${harnessName(line.harness)} has ${to === null ? "here" : `on ${to}`}.`)
        : question(`${harnessName(line.harness)} on ${there} cannot take its conversation.`);
    case "recordUnreadable":
      return question(`An earlier move ${to === null ? "here" : `to ${to}`} could not be read back.`);
    default:
      return to === null
        ? question(line.text)
        : question(line.level === "refuse" ? `${atStart(to)} cannot take it.` : `${atStart(to)} takes it with a change.`, {
            tip: line.text,
          });
  }
}

/** Why the machine the checks are from cannot take the session, in a few
    words for the menu; null where it can, also once a question is
    answered. */
export function cannotTake(lines: ContinueCheckLine[], one: ElsewhereSession): string | null {
  const line = lines.find((each) => each.level === "refuse" && each.kind !== "noAccount" && !SENT_FIRST.includes(each.kind));
  if (line === undefined) return null;
  const agent = one.harness === null ? "Its agent" : harnessLabel(one.harness);
  switch (line.kind) {
    case "noHarness":
      return `${agent} is not installed there`;
    case "noProject":
      return "Its project is not open there";
    case "version":
      return `${agent} there is ${line.here}, and it needs ${line.from}`;
    case "cannotCarry":
      return `${agent} cannot bring its conversation along`;
    case "notReadyHere":
    case "placing":
      return `${agent} there cannot take its conversation`;
    default:
      return "It cannot take this session now";
  }
}

/** Bytes that came out of all that come, in the unit of the whole:
    "6 of 18 MB". */
export function partWords(count: number, total: number): string {
  const whole = formatBytes(total);
  const unit = whole.slice(whole.lastIndexOf(" ") + 1);
  const part = formatBytes(Math.min(count, total));
  const cut = part.lastIndexOf(" ");
  if (part.slice(cut + 1) === unit) return `${part.slice(0, cut)} of ${whole}`;
  return `${part} of ${whole}`;
}

/** The tip of the line where a session arrived: where its work is. */
export function arrivedTip(at: { checkout: string | null; worktree: boolean; branch: string | null; kept: string | null }): string {
  if (at.checkout === null) return "Its work went with it.";
  const branch = at.branch === null ? "" : `, on ${at.branch}`;
  const kept = at.kept === null ? "" : ` What this checkout had before is on ${at.kept}.`;
  return `Its work is in ${at.worktree ? "a new worktree, " : ""}${at.checkout}${branch}.${kept}`;
}

type Asked = Pick<AccountOverview, "loaded" | "unreadable" | "signedIn" | "signInRanOut" | "signedOutEverywhere" | "sync">;

/** What has to happen before this machine can ask its account anything:
    the user signs in, for the first time or again, or it syncs. Null while
    it can ask. */
function beforeAsking(overview: Asked): "signIn" | "signInAgain" | "sync" | null {
  if (overview.signInRanOut || overview.signedOutEverywhere !== null) return "signInAgain";
  if (overview.loaded && !overview.unreadable && !overview.signedIn) return "signIn";
  return overview.sync.state === "off" || overview.sync.state === "stopped" ? "sync" : null;
}

/** How to find out where a session on its way back is, while the account
    it moved here in cannot be asked. */
export function cannotAskWords(why: CannotAsk, overview: Asked): string {
  if (why === "deleted") return "The account it moved here in was deleted, so Chord cannot find out.";
  if (why === "otherAccount") return "Sign in to the account it moved here in to find out.";
  const before = beforeAsking(overview);
  if (before === "signInAgain") return "Sign in to your account again to find out.";
  if (before === "signIn") return "Sign in to your account to find out.";
  return "Chord finds out once this machine syncs with your account.";
}

/** The tip of a line that waits for the account's answer: when it is asked
    again, and the `reason` it has not answered. */
export function unansweredWords(reason: string, overview: Asked): string {
  const again = {
    signIn: "once you sign in",
    signInAgain: "once you sign in again",
    sync: "once this machine syncs with it",
  };
  const before = beforeAsking(overview);
  return `Your account has not answered yet, and is asked again ${before === null ? "until it does" : again[before]}. ${reason}`;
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
