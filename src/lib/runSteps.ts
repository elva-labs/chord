import type { RunGateState, RunState } from "$lib/core";

/**
 * Which step of its team's flow a run is on, worked out from what the core
 * records of it and from who is working now: Plan, the approvals of the
 * plan, Build, the approvals of the change, Hand over, and done. A run is
 * done once its lead recorded the hand-over and the work is still what it
 * handed over, or once its work is merged; until then a run whose
 * approvals all stand rests at Hand over.
 */

export type Step = "plan" | "planGates" | "build" | "changeGates" | "handOver" | "done";

const ORDER: Step[] = ["plan", "planGates", "build", "changeGates", "handOver", "done"];

/** Who is at work: the run's lead, and any session of a member. */
export interface Working {
  lead: boolean;
  member: (agent: string) => boolean;
}

export const holds = (gate: RunGateState) => gate.standing === "waiting" || gate.standing === "outOfDate";

const gatesOn = (run: RunState, when: "plan" | "change") =>
  run.gates.filter((gate) => gate.gate.when === when && gate.standing !== "notNeeded");

/** Who plans or builds, by title; null is the lead. */
const roleOf = (run: RunState, role: "plan" | "build") => run.run.team?.[role]?.trim() || null;

export const planner = (run: RunState) => roleOf(run, "plan");
export const builder = (run: RunState) => roleOf(run, "build");

function changed(run: RunState) {
  return run.places.filter((place) => place.merged || ("ok" in place.changed && place.changed.ok.length > 0));
}

/** Why a folder of the run's work cannot be read, where one cannot. */
export function unreadWork(run: RunState): string | null {
  for (const place of run.places) {
    if (place.merged) continue;
    if ("error" in place.change) return place.change.error;
    if ("error" in place.changed) return place.changed.error;
  }
  return null;
}

export function stepOf(run: RunState, working: Working): Step {
  const plan = gatesOn(run, "plan");
  const change = gatesOn(run, "change");
  const places = changed(run);
  const open = run.gates.some(holds);
  if (places.length > 0 && places.every((place) => place.merged) && !open && unreadWork(run) === null) return "done";

  const build = builder(run);
  const joined = build !== null && (run.members ?? []).some((member) => member.agent === build);
  const started = run.plan !== null || places.length > 0 || joined || run.gates.some((gate) => gate.verdict !== null);
  if (!started) return "plan";
  // Files that differ from the base are no sign of building while a plan
  // is owed: the folder may have held them before the run.
  if (run.plan === null && plan.some(holds)) return "plan";
  if (plan.some(holds)) return "planGates";

  if (build !== null && working.member(build)) return "build";
  if (run.handedOver != null && !open) return "done";
  if (places.length === 0) return "build";
  if (change.some((gate) => holds(gate) && gate.gate.who !== build && working.member(gate.gate.who))) return "changeGates";
  if (build === null && working.lead && (change.length === 0 || change.some(holds))) return "build";
  if (change.some(holds)) return "changeGates";
  return "handOver";
}

/** Whether a run on `step` is past `other`. */
export const past = (step: Step, other: Step) => ORDER.indexOf(step) > ORDER.indexOf(other);

/** The gate that waits for the user, where one on the step does. */
export function waitingOnYou(run: RunState): RunGateState | null {
  return run.gates.find((gate) => holds(gate) && gate.atLimit) ?? null;
}

/** How the approvals of the plan or the change stand: how many passed of
    how many, or null where the team has none that apply. */
export function approvals(run: RunState, when: "plan" | "change"): { passed: number; of: number } | null {
  const gates = gatesOn(run, when);
  if (gates.length === 0) return null;
  return { passed: gates.filter((gate) => !holds(gate)).length, of: gates.length };
}

const times = (count: number) => (count === 1 ? "once" : count === 2 ? "twice" : `${count} times`);
const sentence = (text: string) => /^https?:\/\//i.test(text) ? text : text.charAt(0).toLocaleUpperCase() + text.slice(1);

/** A number as a place in a series: 1st, 2nd, 3rd, 4th, 11th, 21st. */
export function ordinal(n: number): string {
  const tens = n % 100;
  const suffix = tens >= 11 && tens <= 13 ? "th" : (["th", "st", "nd", "rd"][n % 10] ?? "th");
  return `${n}${suffix}`;
}

/** The round of a gate the user allowed last, counted from its first: its
    rounds and the rounds allowed past them. Null where none was allowed. */
export function allowedRound(gate: RunGateState): number | null {
  const allowed = gate.allowed ?? 0;
  return allowed > 0 ? gate.gate.rounds + allowed : null;
}

/** The round the user would allow next, counted from the gate's first. */
export const nextRound = (gate: RunGateState): number => gate.gate.rounds + (gate.allowed ?? 0) + 1;

/** Whether the round a gate's approver is at is one the user allowed: one
    was, and the gate asked for changes as many times as its rounds. */
export const inAllowedRound = (gate: RunGateState) =>
  allowedRound(gate) !== null && !gate.atLimit && gate.asks >= gate.gate.rounds;

/** The round a gate that holds after asking for changes is in, against
    its rounds: "Round 3 of 5". Null before it asked, at its limit, and in
    a round the user allowed, which say more of their own. */
export function roundOf(gate: RunGateState): string | null {
  if (!holds(gate) || gate.atLimit || gate.asks === 0 || inAllowedRound(gate)) return null;
  return `Round ${gate.asks + 1} of ${gate.gate.rounds}`;
}

/** The core's words on a gate, which name the user and call an approval a
    gate as the agents do, as the user reads them. What the user wrote as a
    waiver's reason stays as written. */
export function forYou(reason: string | null): string {
  const said = reason ?? "";
  const given = /^the user waived (.+?)'s gate: /.exec(said);
  if (given !== null) return `you waived ${given[1]}'s approval: ${said.slice(given[0].length)}`;
  const earlier = /^the user waived (.+?)'s gate for an earlier (plan|change), and /.exec(said);
  if (earlier !== null) return `you waived ${earlier[1]}'s approval for an earlier ${earlier[2]}, and ${forYou(said.slice(earlier[0].length))}`;
  return said
    .replace("the gate waits for the user, who may allow another round or waive it", "the approval waits for you: allow another round or waive it")
    .replace(/ in (a round|rounds) the user allowed;/, " in $1 you allowed;")
    .replace(/^the user allowed /, "you allowed ");
}

/** The line the lead is sent as from the user once they allowed a round. */
export const roundLine = (gate: RunGateState) => `I allowed ${gate.gate.who} another round on the ${gate.gate.when}.`;

/** What the strip says is happening: who, and what they do. `who` is empty
    where the words are the core's own, and both are where nothing is left
    to say. `step` is null while the lead is not running. */
export function saying(run: RunState, step: Step | null, working: Working): { who: string; what: string } {
  const limit = waitingOnYou(run);
  if (limit !== null) return { who: limit.gate.who, what: `asked for changes ${times(limit.asks)}` };
  const broken = unreadWork(run);
  if (broken !== null) return { who: "", what: sentence(broken) };
  if (step === null) {
    const held = run.gates.find(holds);
    return held === undefined ? { who: "Lead", what: "is not running" } : { who: "", what: sentence(forYou(held.reason)) };
  }
  const plans = planner(run);
  const builds = builder(run);
  const writes = plans === null ? working.lead : working.member(plans);
  if (step === "plan") {
    if (writes) return { who: plans ?? "Lead", what: "is writing the plan" };
    return { who: plans ?? "Lead", what: "writes the plan" };
  }
  if (step === "planGates" || step === "changeGates") {
    const when = step === "planGates" ? "plan" : "change";
    const gates = gatesOn(run, when).filter(holds);
    const reading = gates.find((gate) => working.member(gate.gate.who));
    if (reading !== undefined) {
      const round = allowedRound(reading);
      const what = `is reading the ${when}`;
      return { who: reading.gate.who, what: round !== null && inAllowedRound(reading) ? `${what} in a ${ordinal(round)} round you allowed` : what };
    }
    if (when === "plan" && writes && gates.some((gate) => gate.verdict?.approved === false))
      return { who: plans ?? "Lead", what: "is revising the plan" };
    return { who: "", what: sentence(forYou(gates[0]?.reason ?? "")) };
  }
  if (step === "build") {
    const busy = builds === null ? working.lead : working.member(builds);
    return { who: builds ?? "Lead", what: busy ? "is building" : "builds next" };
  }
  if (step === "done" && run.handedOver != null) return { who: "", what: "Done · handed over" };
  const kept = run.gates.find((gate) => gate.standing === "kept");
  if (kept !== undefined) return { who: "", what: sentence(kept.reason) };
  if (step !== "handOver") return { who: "", what: "" };
  return { who: "Lead", what: working.lead ? "is handing over" : "hands over" };
}

/** The lead's row: the step by name, and the approvals it is at. */
export function rowStep(run: RunState, step: Step): { name: string; approvals: string | null } {
  if (step === "done") return { name: "Done · handed over", approvals: null };
  if (step === "handOver") return { name: "Hand over", approvals: null };
  const when = step === "planGates" ? "plan" : step === "changeGates" ? "change" : null;
  const at = when === null ? null : approvals(run, when);
  return {
    name: step === "plan" || step === "planGates" ? "Plan" : "Build",
    approvals: at === null ? null : `${at.passed} of ${at.of}`,
  };
}

/** What a member's row says it is doing, or null where the run has
    nothing to say of it. `token` names the session and `busy` says whether
    that one is at work. */
export function memberWords(run: RunState, step: Step, token: string, busy: boolean): string | null {
  const agent = (run.members ?? []).find((member) => member.token === token)?.agent;
  if (agent === undefined) return null;
  const own = run.gates.filter((gate) => gate.gate.who === agent);
  if (busy) {
    if (agent === builder(run) && !past("build", step)) return "building";
    if (agent === planner(run) && (step === "plan" || step === "planGates")) return "planning";
    const on = own.find((gate) => holds(gate) && step === (gate.gate.when === "plan" ? "planGates" : "changeGates"));
    if (on !== undefined) return `reading the ${on.gate.when}`;
    return null;
  }
  // A verdict is said only while its gate still stands by it.
  const given = own
    .filter((gate) => gate.verdict?.token === token)
    .filter((gate) => (gate.verdict!.approved ? gate.standing === "approved" || gate.standing === "kept" : holds(gate)))
    .sort((a, b) => b.verdict!.at - a.verdict!.at)[0];
  if (given !== undefined)
    return given.verdict!.approved ? `approved the ${given.gate.when}` : "asked for changes";
  if (agent === builder(run)) return past("build", step) ? "builds next" : past(step, "build") ? "built" : null;
  if (agent === planner(run) && run.plan !== null) return "wrote the plan";
  return null;
}

/** Compact addresses for the closed strip. Keep the original text for speech and details. */
export function shortLinks(text: string): string {
  return text.replace(/https?:\/\/[^\s<>"']+[^\s<>"'.,;:!?)\]}]/gi, address => {
    let url: URL;
    try {
      url = new URL(address);
    } catch {
      return address;
    }
    const issue = url.pathname.match(/^\/[^/]+\/([^/]+)\/(?:pull|issues)\/(\d+)(?:\/|$)/);
    if (issue) return `${issue[1]} #${issue[2]}`;
    const first = url.pathname.split("/")[1];
    const path = first ? "/" + first.slice(0, 16) : "";
    const cut = url.pathname.length > Math.max(1, path.length) || url.search || url.hash;
    return url.host + path + (cut ? (url.pathname.startsWith(path + "/") ? "/…" : "…") : "");
  });
}
