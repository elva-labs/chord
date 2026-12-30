import { windowStorage } from "$lib/windowStorage";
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
    been sent a message since, how many files were not committed where it
    took the team up, and whether no start of it has gone through yet, so
    the next start begins the run from here rather than going on with one
    the lead led before. */
export interface TakenUp {
  begun: boolean;
  held: number;
  at: number;
  fromHere: boolean;
}

function read(): Record<string, TakenUp> {
  const out: Record<string, TakenUp> = {};
  try {
    const raw = windowStorage.getItem(KEY);
    const kept: unknown = raw === null ? null : JSON.parse(raw);
    if (kept === null || typeof kept !== "object") return out;
    for (const [token, one] of Object.entries(kept as Record<string, unknown>)) {
      const { begun, held, at, fromHere } = (one ?? {}) as Partial<Record<keyof TakenUp, unknown>>;
      if (typeof begun !== "boolean" || typeof held !== "number" || typeof at !== "number") continue;
      out[token] = { begun, held, at, fromHere: fromHere === true };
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
    windowStorage.setItem(KEY, JSON.stringify(Object.fromEntries(newest)));
  } catch {
    // Non-fatal: what was taken up is known while the window lasts.
  }
}

/** The lead took its team up where its session was, with `held` files not
    committed there, or none known. Its run begins from here at its next
    start. */
export function tookUpHere(token: string, held: number | null) {
  takenUp.of[token] = { begun: true, held: held ?? 0, at: Date.now(), fromHere: true };
  save();
}

/** Whether the lead's next start begins the run of the team it took up
    from here: no start of it has gone through since it took the team up. */
export function startsFromHere(token: string): boolean {
  return takenUp.of[token]?.fromHere === true;
}

/** A start of the lead went through: a run it took up from here is begun. */
export function startedFromHere(token: string) {
  const one = takenUp.of[token];
  if (one === undefined || !one.fromHere) return;
  if (!one.begun && one.held === 0) delete takenUp.of[token];
  else one.fromHere = false;
  save();
}

/** What is kept of the run the lead took up partway through its session,
    to put back with `putBack`. */
export function takenUpOf(token: string): TakenUp | null {
  const one = takenUp.of[token];
  return one === undefined ? null : { ...one };
}

/** Puts back what was kept of the lead's run taken up partway through,
    as `takenUpOf` read it. */
export function putBack(token: string, one: TakenUp | null) {
  if (one === null) delete takenUp.of[token];
  else takenUp.of[token] = { ...one };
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
  if (one.held === 0 && !one.fromHere) delete takenUp.of[token];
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

const LINES_KEY = "chord.teamLines";

/** A line in a session's thread where it took up a team, left one or
    switched, and when. */
export interface TeamLine {
  text: string;
  at: number;
}

function readLines(): Record<string, TeamLine[]> {
  const out: Record<string, TeamLine[]> = {};
  try {
    const raw = windowStorage.getItem(LINES_KEY);
    const kept: unknown = raw === null ? null : JSON.parse(raw);
    if (kept === null || typeof kept !== "object") return out;
    for (const [token, lines] of Object.entries(kept as Record<string, unknown>)) {
      if (!Array.isArray(lines)) continue;
      const read = lines.flatMap((line: unknown) => {
        const { text, at } = (line ?? {}) as Partial<Record<keyof TeamLine, unknown>>;
        return typeof text === "string" && typeof at === "number" ? [{ text, at }] : [];
      });
      if (read.length > 0) out[token] = read;
    }
  } catch {
    // A store that cannot be read holds no lines.
  }
  return out;
}

/** The thread's team lines, by the token of the session they are in, kept
    across restarts for the thread to draw them where they stood. */
let teamLines = readLines();

/** Reads the kept team lines again, as a window opening does. */
export function rereadTeamLines() {
  teamLines = readLines();
}

/** Keeps a team line of the session with `token`. The sessions whose
    latest line is newest are kept, `MOST` of them. */
export function keepTeamLine(token: string, line: TeamLine) {
  teamLines[token] = [...(teamLines[token] ?? []), line];
  const newest = Object.entries(teamLines)
    .sort(([, a], [, b]) => (b.at(-1)?.at ?? 0) - (a.at(-1)?.at ?? 0))
    .slice(0, MOST);
  teamLines = Object.fromEntries(newest);
  try {
    windowStorage.setItem(LINES_KEY, JSON.stringify(teamLines));
  } catch {
    // Non-fatal: the line is drawn while the window lasts.
  }
}

/** Whether any session of the window is known to have taken up a team
    partway through. */
export const anyTeamLines = (): boolean =>
  Object.keys(teamLines).length > 0 || Object.keys(takenUp.of).length > 0;

const OWED_KEY = "chord.teamLineOwed";

function readOwed(): Record<string, TeamLine> {
  const out: Record<string, TeamLine> = {};
  try {
    const raw = windowStorage.getItem(OWED_KEY);
    const kept: unknown = raw === null ? null : JSON.parse(raw);
    if (kept === null || typeof kept !== "object") return out;
    for (const [token, line] of Object.entries(kept as Record<string, unknown>)) {
      const { text, at } = (line ?? {}) as Partial<Record<keyof TeamLine, unknown>>;
      if (typeof text === "string" && typeof at === "number") out[token] = { text, at };
    }
  } catch {
    // A store that cannot be read owes no line.
  }
  return out;
}

/** The line of a switch that left a run, by the token of the session, from
    the switch until the line is kept: the app may be quit between the
    two, and the line is then kept once the next start of the session
    goes through. */
let owed = readOwed();

function saveOwed() {
  const newest = Object.entries(owed)
    .sort(([, a], [, b]) => b.at - a.at)
    .slice(0, MOST);
  owed = Object.fromEntries(newest);
  try {
    windowStorage.setItem(OWED_KEY, JSON.stringify(owed));
  } catch {
    // Non-fatal: the line is kept while the window lasts.
  }
}

/** A switch is leaving a run: its line is owed until it is kept. */
export function owesTeamLine(token: string, line: TeamLine) {
  owed[token] = line;
  saveOwed();
}

/** The switch's line is kept, or the switch did not go: none is owed. */
export function owesNoTeamLine(token: string) {
  if (!(token in owed)) return;
  delete owed[token];
  saveOwed();
}

/** Reads the owed lines again, as a window opening does. */
export function rereadOwedLines() {
  owed = readOwed();
}

/** A start of the session went through: the line it owes, if any, is
    kept and returned for the thread to draw. */
export function keepOwedTeamLine(token: string): TeamLine | null {
  const line = owed[token];
  if (line === undefined) return null;
  owesNoTeamLine(token);
  keepTeamLine(token, line);
  return line;
}

/** The team lines kept for the session with `token`, oldest first. */
export function teamLinesOf(token: string): TeamLine[] {
  return teamLines[token] ?? [];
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
    open and that the run no longer waits for it, or with nothing open, that
    its approvals no longer hold; then what begins. */
export function endAskWords(run: RunState, begins: string): string {
  const open = stillOpen(run, "the");
  const waits = run.gates.filter(holds);
  const one = new Set(waits.map((gate) => gate.gate.who)).size === 1 && new Set(waits.map((gate) => gate.gate.when)).size === 1;
  const stop = open === "" ? "Its approvals no longer hold." : `${open}, and the run no longer waits for ${one ? "it" : "them"}.`;
  return begins === "" ? stop : `${stop} ${begins}`;
}
