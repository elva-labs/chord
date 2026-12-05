import type { HarnessId, LimitsFailure, LimitsState } from "$lib/core";
import { harnessDescriptor, harnessLabel } from "$lib/harness.svelte";
import { clock, resetWhen } from "$lib/limits.svelte";

/**
 * What the status bar and its popover say of where an account's reads
 * stand: why there are no figures or why the newer read failed, what Chord
 * does next, and whether a read by hand is offered.
 *
 * The core tells a failure as a kind; the words are the window's. Each is
 * said quietly: the bar shows a mark or a clock, and the reason is in its
 * hover and the popover.
 */

/** A harness's names as the words use them: its product name, such as
    Codex, and the program looked up on the PATH, such as codex. */
export interface Names {
  product: string;
  binary: string;
}

/** A harness's names, as the core describes it. */
export function namesOf(agent: HarnessId): Names {
  return { product: harnessLabel(agent), binary: harnessDescriptor(agent)?.binary ?? agent };
}

/** What the bar and the popover say of an account's reads. */
export interface Said {
  /** The quiet mark's hover, where there are no figures and a reason for
      it; null where no mark is drawn. */
  mark: string | null;
  /** The popover's paragraph of why, or null where there is nothing to
      say. */
  why: string | null;
  /** What Chord does next, for the popover's foot; empty where nothing is
      said. */
  next: string;
  /** Whether the newer read failed while figures stand. */
  failed: boolean;
  /** Whether a read by hand is offered: not where a read waits on a turn,
      since it could start a sign-in. */
  refresh: boolean;
}

/** The reason in full, as the popover says it. `dir` is the account's
    folder as the user would write it, where it is known. */
export function failureWords(agent: HarnessId, names: Names, failure: LimitsFailure, dir: string | null): string {
  const { product, binary } = names;
  switch (failure.kind) {
    case "signedOut":
      if (agent === "claude-code")
        return `Not signed in to ${product} on this account. Sign in with /login in a session of it.`;
      if (agent === "codex") return `This account is not signed in to ${product}. Run ${binary} login in a terminal and sign in.`;
      if ((agent as string) === "antigravity") return `${product} is not signed in. Run ${binary} in a terminal to sign in.`;
      return `${product} is not signed in on this account.`;
    case "noPlan":
      return noPlanWords(names, agent);
    case "noFolder":
      return dir === null
        ? `Nobody has signed in to ${product} with this account yet: its folder is not there.`
        : `Nobody has signed in to ${product} with this account yet. Its folder, ${dir}, is not there.`;
    case "missing":
      return `${product} was not found. Chord looks for ${binary} on the PATH your login shell sets up.`;
    case "tooOld":
      return `This ${product} cannot report its usage. Update ${product} to see it here.`;
    case "unknown":
      return `${product} answered in a way this version of Chord does not read, likely after an update of ${binary}. A newer Chord should read it.`;
    case "late":
      return `${product} did not answer in time.`;
    case "failed": {
      const words = failure.words?.trim().replace(/[.\s]+$/, "") ?? "";
      return words === "" ? `${product} could not read the usage.` : `${product} could not read the usage: ${words}.`;
    }
  }
}

/** The reason in short, for the bar's hover after "Usage not read: ". */
export function failureShort(names: Names, failure: LimitsFailure): string {
  const { product, binary } = names;
  switch (failure.kind) {
    case "signedOut":
      return `not signed in to ${product}`;
    case "noPlan":
      return "no plan limits to show";
    case "noFolder":
      return `nobody has signed in to ${product} with this account`;
    case "missing":
      return `${binary} was not found`;
    case "tooOld":
      return `this ${product} cannot report its usage`;
    case "unknown":
      return `${product} answered in a way Chord does not read`;
    case "late":
      return `${product} did not answer in time`;
    case "failed":
      return `${product} could not read it`;
  }
}

/** What an account with no plan limits says: not a failure, but a login
    with none to show, which may be one with no login at all. */
export function noPlanWords(names: Names, agent?: HarnessId): string {
  if ((agent as string) === "antigravity")
    return `This account has no plan limits to show. A login with an API key or a cloud provider has none. Run ${names.binary} in a terminal to sign in.`;
  return `This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has ${names.product} with no login; sign in with /login to see a plan's.`;
}

/** Why a read waits on a turn where none has failed: none has been made
    in this run. */
export function waitWords(agent: HarnessId): string {
  const page = (agent as string) === "antigravity" ? "a Google sign-in page" : "a sign-in page";
  return `Not read yet. Chord reads it once a session of this account finishes a turn, since reading it without a sign-in opens ${page}.`;
}

/** The words a sentence starts with, made to follow a colon: the first
    letter lower case, unless the first word is a name. */
export function following(sentence: string, names: Names): string {
  if (sentence.startsWith(names.product) || sentence.startsWith(names.binary)) return sentence;
  return sentence.charAt(0).toLowerCase() + sentence.slice(1);
}

/** What Chord does next, as the popover's foot says it. Where no figures
    stand, a failure the next try may well end, a late answer or the
    agent's own words, says the time of day as well, unless `figures`. */
export function nextWords(state: LimitsState, now: number, figures = false): string {
  if (state.waits === "turn")
    return state.failure?.kind === "signedOut"
      ? "Reads again after a session of this account finishes a turn"
      : "Read after the first finished turn";
  if (state.failure === null || state.nextReadAt === null) return "";
  const at = Math.max(state.nextReadAt * 1000, now + 60_000);
  // Whole minutes, rounded up, so the wait is never said shorter than it is.
  const minutes = Math.ceil((at - now) / 60_000);
  const passing = !figures && (state.failure.kind === "late" || state.failure.kind === "failed");
  return `Tries again ${resetWhen(now + minutes * 60_000, now)}${passing ? `, at ${clock(at)}` : ""}`;
}

/** What the bar and the popover say of an account's reads, with figures
    shown or none. */
export function said(
  agent: HarnessId,
  names: Names,
  state: LimitsState | null,
  figures: boolean,
  dir: string | null,
  now: number,
): Said {
  if (state === null) return { mark: null, why: null, next: "", failed: false, refresh: false };
  const failure = state.failure;
  const refresh = state.waits === null;
  // No plan limits is a state of the login, said without a retry to wait for.
  if (failure?.kind === "noPlan")
    return { mark: figures ? null : "No plan limits to show", why: noPlanWords(names, agent), next: "", failed: false, refresh };
  const next = nextWords(state, now, figures);
  if (figures) {
    const why = failure === null ? null : `The newer read failed: ${following(failureWords(agent, names, failure, dir), names)}`;
    return { mark: null, why, next, failed: failure !== null, refresh };
  }
  if (failure !== null)
    return {
      mark: `Usage not read: ${failureShort(names, failure)}`,
      why: failureWords(agent, names, failure, dir),
      next,
      failed: true,
      refresh,
    };
  if (state.waits === "turn")
    return { mark: "Read after the first finished turn", why: waitWords(agent), next, failed: false, refresh };
  return { mark: null, why: null, next, failed: false, refresh };
}
