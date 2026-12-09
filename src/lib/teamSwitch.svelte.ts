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

const KEY = "chord.teamTakenUp";
/** How many runs taken up partway through a session are kept at most. */
const MOST = 100;

/** A run a lead took up partway through its session: whether the lead has
    been sent a message since, and how many files were not committed where
    it took the team up. */
interface TakenUp {
  begun: boolean;
  held: number;
  at: number;
}

function read(): Record<string, TakenUp> {
  const out: Record<string, TakenUp> = {};
  try {
    const raw = localStorage.getItem(KEY);
    const kept: unknown = raw === null ? null : JSON.parse(raw);
    if (kept === null || typeof kept !== "object") return out;
    for (const [token, one] of Object.entries(kept as Record<string, unknown>)) {
      const { begun, held, at } = (one ?? {}) as Partial<Record<keyof TakenUp, unknown>>;
      if (typeof begun !== "boolean" || typeof held !== "number" || typeof at !== "number") continue;
      out[token] = { begun, held, at };
    }
  } catch {
    // A store that cannot be read holds no run taken up.
  }
  return out;
}

/** The runs taken up partway through a session, by their lead's token,
    kept across restarts: the run stands at Plan until the lead's next
    message, and its Build row says what it held from before until it has
    built. */
const takenUp = $state({ of: read() });

function save() {
  const newest = Object.entries(takenUp.of)
    .sort(([, a], [, b]) => b.at - a.at)
    .slice(0, MOST);
  try {
    localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(newest)));
  } catch {
    // Non-fatal: what was taken up is known while the window lasts.
  }
}

/** The lead took its team up where its session was, with `held` files not
    committed there, or none known. */
export function tookUpHere(token: string, held: number | null) {
  takenUp.of[token] = { begun: true, held: held ?? 0, at: Date.now() };
  save();
}

/** How many files were not committed where the lead took its run up, as
    read again once it did. */
function heldAt(token: string, held: number) {
  const one = takenUp.of[token];
  if (one === undefined || one.held === held) return;
  one.held = held;
  save();
}

/** The lead took its team up in `folder`: how much is not committed there
    is read again, for files changed while the list was open. */
export function rereadHeld(token: string, folder: string) {
  void uncommittedIn(folder).then((count) => {
    if (count !== null) heldAt(token, count);
  });
}

/** The lead was sent a message: its run stands where its record says. */
export function spokeTo(token: string) {
  const one = takenUp.of[token];
  if (one === undefined || !one.begun) return;
  if (one.held === 0) delete takenUp.of[token];
  else one.begun = false;
  save();
}

/** The lead leads no run it took up partway through its session. */
export function noneTakenUp(token: string) {
  if (!(token in takenUp.of)) return;
  delete takenUp.of[token];
  save();
}

/** Whether the lead's run began where its session was and the lead has
    not been sent a message since. */
export function beganHere(token: string): boolean {
  return takenUp.of[token]?.begun === true;
}

/** How many files were not committed where the lead took its run up:
    what its Build row says the run already holds, until it has built. */
export function heldBefore(token: string): number {
  return takenUp.of[token]?.held ?? 0;
}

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
