/**
 * The words of a session's move here: what its one line says at each
 * point, the questions that stop it, the line where it arrived, and what
 * its agent is told ahead of the first message.
 */
import { formatBytes } from "$lib/formatBytes";
import type { AccountOverview, CannotAsk, ContinueCheckLine, Continued, ElsewhereSession, LeftOutFile } from "$lib/core";
import { clock, leftOutTip, machineName } from "$lib/elsewhere.svelte";
import { harnessLabel, harnessName } from "$lib/harness.svelte";
import { CONTINUED_HEAD } from "$lib/instructions";
import { apart, atStart } from "$lib/relay.svelte";

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

export interface Still {
  text: string;
  tip: string | null;
  move: boolean;
}

/** Something the user settles before a session moves. */
export interface Question {
  title?: string;
  target?: string;
  consequence?: string;
  clone?: string;
  left?: { files: LeftOutFile[]; more: number };
  text: string;
  tip: string | null;
  /** The checks that raised it, which going on accepts. */
  ids: string[];
  /** What the main button does: go on past it, or fix it, after which the
      move goes on by itself. None where nothing here can. */
  way: { kind: "accept" | "install" | "account"; label: string } | null;
  /** The agent or account the move waits to be here. */
  missing: { harness: string; account: string | null } | null;
  /** Another account it can move under. */
  other: string | null;
}

export function fileReason(file: LeftOutFile): string {
  switch (file.reason) {
    case "tooLarge": return file.size == null ? "too large" : `too large, ${formatBytes(file.size)}`;
    case "snapshotLimit": return "snapshot size limit";
    case "neverCarry": return "never leaves its machine";
    case "projectNever": return "excluded by the project";
    case "inCommit": return "excluded file in an unpushed commit";
    case "ignored": return "ignored by Git";
    case "lfs": return "Git LFS object not pushed";
    case "unreadable": return "Git could not add it";
    case "nestedRepo": return "nested repository";
    case "scanLimit": return file.pattern === "noRemote" ? "no remote to compare with" : "too many commits to check";
  }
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
  stage: "sends" | "held",
  accounts: (harness: string, missing: string) => string | null = () => null,
  to: string | null = null,
): Question | null {
  const machine = to === null ? machineName(one) : "this machine";
  const stays = to === null ? `stays on ${machine}` : "stays here";
  const there = to ?? "this machine";
  const direction = to === null ? "here" : `to ${to}`;
  const move = `Move ${direction}`;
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
    title: line.level === "refuse" ? `Cannot move ${direction}` : `${move}?`,
    text,
    // The other machine's own words are about itself.
    tip: line.text === text || to !== null ? null : line.text,
    ids: [line.id],
    way: line.level === "refuse" ? null : { kind: "accept", label: move },
    missing: null,
    other: null,
    ...more,
  });
  switch (line.kind) {
    case "leftOut": {
      const count = line.files.length + line.more;
      return question("", {
        ...filesQuestion(line.files, line.more, machine, to !== null),
        title: `${move} without ${plural(count, "file", "files")}?`,
        left: { files: line.files, more: line.more },
        way: { kind: "accept", label: count === 1 ? "Move without it" : "Move without them" },
      });
    }
    case "workNotCarried": {
      const why = {
        tooLarge: "is too large to move",
        heldBack: "holds files that never leave it",
        none: "has not reached your account",
      }[line.why];
      return question(`Its work ${why} and ${stays}.`, {
        ...(line.level === "warn" && { title: `${move} without its work?` }),
        way: line.level === "refuse" ? null : { kind: "accept", label: "Move without it" },
      });
    }
    case "noHarness": {
      const name = line.harness === null ? "Its agent" : harnessLabel(line.harness);
      return question(`${name} is not installed on ${there}.`, {
        tip: null,
        ...(line.harness && to === null && { title: `Install ${name} to move here?` }),
        way: line.harness === null || to !== null ? null : { kind: "install", label: `Install ${name}…` },
        missing: line.harness === null || to !== null ? null : { harness: line.harness, account: null },
      });
    }
    case "noAccount": {
      const harness = one.harness ?? "";
      const other = accounts(harness, line.account);
      const reason = to === null && line.text.includes(line.account)
        ? line.text
        : `The ${line.account} account is not on ${there}.`;
      return question(reason, {
        ...(other ? { title: `${move} with the ${other} account?` }
          : to === null ? { title: `Sign in to move here?` } : {}),
        way: to === null ? { kind: "account", label: "Sign in…" } : null,
        missing: to === null ? { harness, account: line.account } : null,
        other,
      });
    }
    case "cannotCarry":
      return question(`${harnessName(line.harness)} cannot bring its conversation along.`, {
        way: null,
      });
    case "notReadyHere":
      return question(`${harnessName(line.harness)} cannot take its conversation on ${there} yet.`);
    case "noConversation":
      return question(`Its conversation has not reached your account, so it ${stays}.`);
    case "noProject":
      return question(`Its project is not open on ${there}.`);
    case "noCommit":
      return question(`There is no commit ${to === null ? "here" : `on ${to}`} for its work to go on from.`, { tip: null });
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
