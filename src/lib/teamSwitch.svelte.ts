import { SvelteSet } from "svelte/reactivity";
import { core, type RunState, type Team } from "$lib/core";
import { holds } from "$lib/runSteps";

/**
 * Picking a team partway through a session, leaving one, or switching
 * from one to another. A session leads one team at a time. Taking one up
 * is not asked: the list's preview says what it does. While a run is on
 * and not handed over, leaving it for another team, an agent or no agent
 * ends that run first, which is asked once in the run's line above the
 * composer; after the hand-over it ends without asking.
 */

/** A pick that ends the run the session leads, waiting for the user's
    word: what the ask says begins, the button's words, and what it does. */
export interface SwitchAsk {
  begins: string;
  button: string;
  go: () => void;
}

/** The pick waiting for the user's word, by session key. */
export const switchAsks = $state({ of: {} as Record<string, SwitchAsk> });

/** How many files were not committed where a session took a team up, by
    session key, while its run has not built: what its Build row says the
    run already holds. */
export const heldBefore = $state({ of: {} as Record<string, number> });

/** The leads, by token, whose run began where the session was, until
    their next message: the run stands at Plan until then, the work from
    before it not counting as its own begun. */
export const beganHere = new SvelteSet<string>();

/** How many files are not committed in a folder, or null where git cannot
    say. */
export async function uncommittedIn(folder: string): Promise<number | null> {
  try {
    return (await core().gitStatus(folder)).length;
  } catch {
    return null;
  }
}

const listed = (names: string[]) =>
  names.length <= 1 ? (names[0] ?? "") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;

/** Who has not approved what in a run, as a sentence with no full stop:
    `the` or `its` before the plan and the change. Empty where nothing is
    open. */
export function stillOpen(run: RunState, article: "the" | "its"): string {
  const said = (["plan", "change"] as const).flatMap((when) => {
    const who = [...new Set(run.gates.filter((gate) => gate.gate.when === when && holds(gate)).map((gate) => gate.gate.who))];
    if (who.length === 0) return [];
    return [`${listed(who)} ${who.length === 1 ? "has" : "have"} not approved ${article} ${when}`];
  });
  return said.join(", and ");
}

/** What the preview of a team says picking it does in a session under
    way: where its run begins and what the uncommitted work becomes, and
    who builds where the team names a builder; or, while another team's
    run is on, that the run ends first with what is still open there. */
export function pickNotes(team: Team, uncommitted: number | null, leading: RunState | null): string[] {
  if (leading !== null) {
    const open = stillOpen(leading, "its");
    return [
      `Ends the run of ${leading.run.team.name} first.${open === "" ? "" : ` ${open}.`}`,
      "Then begins here, with what is not committed as its change.",
    ];
  }
  const files = uncommitted === 1 ? "The 1 uncommitted file counts" : `The ${uncommitted} uncommitted files count`;
  const begins = uncommitted === null || uncommitted === 0 ? "Begins here." : `Begins here. ${files} as its change.`;
  const builder = team.build?.trim() || null;
  return builder === null ? [begins] : [begins, `This session then reads only; ${builder} builds.`];
}

/** What the run's line asks before a pick ends the run: what is still
    open, that its gates stop holding, and what begins. */
export function endAskWords(run: RunState, begins: string): string {
  const open = stillOpen(run, "the");
  const stop = open === "" ? "Its gates stop holding." : `${open}, and its gates stop holding.`;
  return begins === "" ? stop : `${stop} ${begins}`;
}
