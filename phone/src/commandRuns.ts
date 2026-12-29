/**
 * The runs of commands an agent offered that were started from this phone,
 * as they are kept on it, and the words each is told in.
 */
import type { PhoneCommandOffers, PhoneCommandState } from "./phone";

/** What stood on the sheet as Run was pressed. */
export interface Ask {
  offer: string;
  block: string;
  command: string;
  folder: string;
}

/** Why the phone itself did not send a command. */
type Unsent = "unsaved" | "away" | "locked";

/** Why a command did not run. The computer gives a reason or, for one that
    never reached it, none; `said` is a refusal in words of its own. */
export type Why = Exclude<PhoneCommandState["reason"], null> | Unsent | "never" | { said: string };

export interface Run extends Ask {
  id: string;
  /** When it was pressed, in milliseconds. */
  at: number;
  /** On its way; sent, with no answer; with the computer; not run; or the
      computer can't tell. Only the computer's word leads out of `lost`. */
  phase: "going" | "lost" | "taken" | "refused" | "unknown";
  why?: Why;
  /** It waited at the computer before it came to nothing. */
  waited?: boolean;
  /** The session had no process as it was pressed. */
  starts?: boolean;
}

export interface SavedCommands {
  runs: readonly Run[];
  offers: PhoneCommandOffers | null;
  /** The runs that came to nothing and were put away, whose rows a
      conversation read again leaves out. */
  away?: readonly string[];
}

/** How many of those are kept. */
const AWAY_KEPT = 200;

export const putAway = (away: readonly string[] | undefined, ids: readonly string[]) => [...new Set([...(away ?? []), ...ids])].slice(-AWAY_KEPT);

/** How long a computer remembers what became of a command. */
export const REMEMBERED = 30 * 24 * 60 * 60 * 1000;

/** How much of what was offered is kept for a computer that is away. */
const KEPT = 32 * 1024;

/** The newest offers that fit on the phone. */
export function keptOffers(offers: PhoneCommandOffers): PhoneCommandOffers {
  let room = KEPT;
  return { ...offers, offers: offers.offers.filter(({ offer, block, command }) => (room -= offer.length + block.length + command.length) >= 0) };
}

/** What was kept, under what was done since. One that was on its way as the
    app ended may have got there: it is asked about, never sent. */
export function restoredCommands(saved: SavedCommands | undefined, now: SavedCommands): SavedCommands {
  if (!saved) return now;
  const known = new Set(now.runs.map(({ id }) => id));
  const runs = saved.runs.filter(({ id }) => !known.has(id)).map((run) => (run.phase === "going" ? { ...run, phase: "lost" as const } : run));
  const away = putAway(saved.away, now.away ?? []);
  return { runs: [...runs, ...now.runs], offers: now.offers ?? saved.offers, ...(away.length ? { away } : {}) };
}

/** Why a command did not run, and whether looking at it again may help. */
export function refusal(run: Pick<Run, "why" | "waited">, place: string): { text: string; again: boolean } {
  const { why = "never" } = run;
  const told = (text: string, again = true) => ({ text: `Not run. ${text}`, again });
  if (typeof why === "object") return told(why.said);
  switch (why) {
    case "unsaved": return told("This phone couldn’t save it first.");
    case "away": return told(`${place} was away.`);
    case "locked": return told("Chord was locked.");
    case "offer":
      return run.waited ? told("The conversation went on while it waited.") : told(`${place} couldn’t find this in the conversation.`, false);
    case "folder": return told("The session is now in another folder.");
    case "session": return told("The session changed.");
    case "restart": return told(`Chord restarted on ${place}.`);
    case "spent": return told("It was already run. Look for it in the conversation.");
    case "expired": return told("It was looked at too long ago.");
    case "removed": return told(`This phone no longer has access to ${place}.`, false);
    case "account": return told(`${place} couldn’t check this phone with your account.`);
    case "withdrawn": return told("It was taken back.");
    case "cancelled": case "never": return told(`${place} didn’t get it.`);
  }
}

