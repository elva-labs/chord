import { beforeEach, describe, expect, it, vi } from "vitest";
import { describeMadeUp } from "../madeUpHarness";
import type { GoalChanged, GoalCleared, SessionGoal, SessionGoalCheck } from "$lib/core";
import type { Entry } from "$lib/conversation.svelte";

let changed: ((event: GoalChanged) => void) | null = null;
let cleared: ((event: GoalCleared) => void) | null = null;
const asked: { method: string; args: unknown[] }[] = [];

vi.mock("$lib/core", () => ({
  core: () => ({
    async onGoalChanged(handler: (event: GoalChanged) => void) {
      changed = handler;
      return () => {};
    },
    async onGoalCleared(handler: (event: GoalCleared) => void) {
      cleared = handler;
      return () => {};
    },
    async goalSet(...args: unknown[]) {
      asked.push({ method: "goalSet", args });
      throw new Error("a goal needs an objective");
    },
    async goalClear(...args: unknown[]) {
      asked.push({ method: "goalClear", args });
      return true;
    },
  }),
}));

const goals = await import("$lib/goals.svelte");

const PROJECT = "/home/ada/dev/demo";
const REMOTE = "ssh://lab/home/ada/dev/demo";

function goal(more: Partial<SessionGoal> = {}): SessionGoal {
  return {
    objective: "Ship the CSV export",
    generation: "g1",
    status: "active",
    origin: "user",
    engine: "native",
    tokensUsed: 0,
    secondsUsed: 0,
    tries: 0,
    paused: false,
    setAt: 1_800_000_000,
    updatedAt: 1_800_000_000,
    ...more,
  };
}

const kinds = (project = PROJECT, id = "c1") =>
  goals.goalLinesOf(project, id).map((item) => (item.kind === "line" ? item.line : `checks:${item.checks.length}`));

beforeEach(async () => {
  goals.resetGoals();
  asked.length = 0;
  await goals.followGoals();
});

describe("the goals of a session store", () => {
  it("takes a machine's first snapshot as it is, and writes what changes after it", () => {
    goals.takeStoredGoals(null, { c1: goal() });
    expect(goals.goalOf(PROJECT, "c1")?.objective).toBe("Ship the CSV export");
    expect(kinds()).toEqual([]);

    goals.takeStoredGoals(null, { c1: goal({ paused: true }) });
    goals.takeStoredGoals(null, { c1: goal({ paused: true }) });
    goals.takeStoredGoals(null, {});
    expect(goals.goalOf(PROJECT, "c1")).toBeNull();
    expect(kinds()).toEqual(["paused", "cleared"]);
  });

  it("keeps each machine's goals apart", () => {
    goals.takeStoredGoals(null, { c1: goal() });
    goals.takeStoredGoals("lab", { c1: goal({ objective: "Elsewhere" }) });
    goals.takeStoredGoals(null, {});
    expect(goals.goalOf(PROJECT, "c1")).toBeNull();
    expect(goals.goalOf(REMOTE, "c1")?.objective).toBe("Elsewhere");
  });

  it("hears a change once, by its event or by the snapshot that follows it", () => {
    goals.takeStoredGoals(null, {});
    changed!({ conversation: "c1", goal: goal() });
    goals.takeStoredGoals(null, { c1: goal() });
    expect(kinds()).toEqual(["set"]);
    changed!({ conversation: "c1", goal: goal({ generation: "g2" }) });
    cleared!({ conversation: "c1" });
    expect(kinds()).toEqual(["set", "set", "cleared"]);
  });
});

describe("the goal's lines in the thread", () => {
  const anchor = { after: "e3", running: true };
  /** A thread of two turns: turn 6 began at 100 s and turn 7 at 200 s. */
  const entries: Entry[] = [
    { kind: "user", key: "e1", message: "m1" },
    { kind: "agent", key: "e2", turn: 6, parts: [], at: 100_000 },
    { kind: "user", key: "e3", message: "m2" },
    { kind: "agent", key: "e4", turn: 7, parts: [], at: 200_000 },
  ];
  const check = (at: number, more: Partial<SessionGoalCheck> = {}): SessionGoalCheck => ({
    at,
    met: false,
    reason: `r${at}`,
    engine: "native",
    tries: 0,
    ...more,
  });
  const lines = (project = PROJECT, id = "c1") => goals.goalCheckLines(goals.goalChecksOf(project, id), entries);

  it("says a pause lets the running turn finish", () => {
    const stop = goals.anchorGoal(goals.goalKey(null, "c1"), () => anchor);
    goals.takeStoredGoals(null, {});
    changed!({ conversation: "c1", goal: goal() });
    changed!({ conversation: "c1", goal: goal({ paused: true }) });
    expect(kinds()).toEqual(["set", "paused"]);
    expect(goals.goalLinesOf(PROJECT, "c1")[1]).toMatchObject({ detail: "this turn finishes, then no more", after: "e3" });
    stop();
  });

  it("draws the checks the core keeps in the turns they followed, from the first snapshot on", () => {
    goals.takeStoredGoals(null, { c1: goal({ checks: [check(150), check(210), check(230), check(260)] }) });
    const drawn = lines();
    expect(drawn).toHaveLength(2);
    expect(drawn[0]).toMatchObject({ after: "e2", turn: 6, met: false });
    expect(drawn[1]).toMatchObject({ after: "e4", turn: 7, met: false });
    expect(drawn[1].checks.map((said) => said.reason)).toEqual(["r210", "r230", "r260"]);
    expect(goals.checksSaid(drawn[1])).toEqual({ count: "3 goal checks", verdict: "not yet", then: null });
    // The same line keeps its id as it is drawn again.
    expect(lines()[1].id).toBe(drawn[1].id);
  });

  it("says what Chord's judge asked, and ends a turn's checks with a met one", () => {
    const chord = { engine: "chord" as const };
    goals.takeStoredGoals(null, {
      c1: goal({ ...chord, checks: [check(210, { ...chord, tries: 2, sent: "Keep working towards the goal" })] }),
    });
    const [first] = lines();
    expect(goals.checksSaid(first)).toEqual({ count: "Goal check", verdict: "not yet", then: "asked to go on, 2 of 5" });
    expect(first.checks[0].sent).toBe("Keep working towards the goal");
    changed!({
      conversation: "c1",
      goal: goal({ ...chord, status: "met", checks: [check(210, { ...chord, tries: 2 }), check(240, { ...chord, met: true, reason: undefined })] }),
    });
    const [met] = lines();
    expect(met).toMatchObject({ met: true });
    expect(met.checks.map((said) => said.reason)).toEqual(["r210", null]);
  });

  it("keeps the checks of a goal set again, and hears those of a core that keeps none", () => {
    goals.takeStoredGoals(null, { c1: goal({ checks: [check(150)] }) });
    changed!({ conversation: "c1", goal: goal({ generation: "g2" }) });
    changed!({ conversation: "c1", goal: goal({ generation: "g2", lastCheck: { reason: "late", at: 220 } }) });
    changed!({ conversation: "c1", goal: goal({ generation: "g2", status: "met", lastCheck: { reason: "late", at: 220 } }) });
    const drawn = lines();
    expect(drawn.map((group) => group.after)).toEqual(["e2", "e4"]);
    expect(drawn[1].checks.map((said) => said.reason)).toEqual(["late", null]);
    expect(drawn[1].met).toBe(true);
  });

  it("says a resume of a stopped goal, and stuck and stopped", () => {
    goals.takeStoredGoals(null, { c1: goal() });
    changed!({ conversation: "c1", goal: goal({ status: "stuck" }) });
    changed!({ conversation: "c1", goal: goal({ status: "stopped", tries: 5 }) });
    changed!({ conversation: "c1", goal: goal({ status: "active" }) });
    expect(kinds()).toEqual(["stuck", "stopped", "resumed"]);
    expect(goals.lineSaid("stopped")).toBe("Goal stopped after 5 tries");
  });

  it("says a budget changed on the same goal quietly, with what was spent of it", () => {
    goals.takeStoredGoals(null, { c1: goal({ budget: 200_000, tokensUsed: 200_000, status: "budgetSpent" }) });
    changed!({ conversation: "c1", goal: goal({ budget: 400_000, tokensUsed: 200_000 }) });
    changed!({ conversation: "c1", goal: goal({ budget: 300_000, tokensUsed: 210_000 }) });
    changed!({ conversation: "c1", goal: goal({ tokensUsed: 210_000 }) });
    expect(kinds()).toEqual(["budgetRaised", "budgetLowered", "budgetRaised"]);
    expect(goals.goalLinesOf(PROJECT, "c1").map((item) => (item.kind === "line" ? item.detail : null))).toEqual([
      "200k of 400k tokens",
      "210k of 300k tokens",
      "no limit",
    ]);
    expect(goals.lineSaid("budgetRaised")).toBe("Budget raised");
    // A goal set again with another budget is a new goal, not a change.
    changed!({ conversation: "c1", goal: goal({ generation: "g2", budget: 9000 }) });
    expect(kinds().at(-1)).toBe("set");
  });
});

describe("what the window says of a goal", () => {
  it("names who checks it from the engine it keeps and the harness's own words", () => {
    const own = describeMadeUp("own-goals", { goals: "native" }, { product: "Own CLI", goalCheck: "{product} checks at each stop" });
    const bare = describeMadeUp("bare-goals", { goals: "native" }, { product: "Bare CLI" });
    expect(goals.whoChecks(goal(), own)).toBe("Own CLI checks at each stop");
    expect(goals.whoChecks(goal({ engine: "chord" }), own)).toBe("Chord checks after each turn");
    expect(goals.whoChecks(goal(), bare)).toBe("Bare CLI checks the goal itself");
    expect(goals.whoWillCheck(own, "chord")).toBe("Chord checks after each turn");
    expect(goals.whoChecks(goal({ engine: "chord", judge: { model: "Haiku", harness: own } }), bare)).toBe(
      "Chord checks after each turn, with Haiku through Own CLI",
    );
  });

  it("puts a met or stopped goal on its row, and nothing for one at work", () => {
    expect(goals.goalNote(goal({ status: "met" }))).toEqual({ text: "Goal met", tone: "ok" });
    expect(goals.goalNote(goal({ status: "stopped" }))).toEqual({ text: "Goal stopped", tone: "warm" });
    expect(goals.goalNote(goal({ status: "budgetSpent" }))).toEqual({ text: "Goal budget spent", tone: "warm" });
    expect(goals.goalNote(goal({ paused: true }))).toBeNull();
    expect(goals.goalNote(null)).toBeNull();
    expect(goals.spent(goal({ tokensUsed: 41_000, secondsUsed: 720 }))).toBe("41k tokens · 12 min");
    expect(goals.spent(goal({ tokensUsed: 1_200_000, secondsUsed: 75 * 60 }))).toBe("1.2M tokens · 1 h 15 min");
  });

  it("reads a budget as the form writes it, and measures what is spent against it", () => {
    expect(goals.readBudget("")).toBeNull();
    expect(goals.readBudget(" 200k ")).toBe(200_000);
    expect(goals.readBudget("1.5M")).toBe(1_500_000);
    expect(goals.readBudget("120,000")).toBe(120_000);
    expect(goals.readBudget("0")).toBeUndefined();
    expect(goals.readBudget("-5")).toBeUndefined();
    expect(goals.readBudget("lots")).toBeUndefined();
    expect(goals.readBudget("1,250,000")).toBe(1_250_000);
    expect(goals.readBudget("1,5M")).toBeUndefined();
    expect(goals.budgetRefusal("1,5M")).toBe("Write a decimal with a point, such as 1.5M.");
    expect(goals.readBudget("12,00")).toBeUndefined();
    expect(goals.readBudget("1200,000")).toBeUndefined();
    expect(goals.readBudget("1.5")).toBeUndefined();
    expect(goals.budgetRefusal("500")).toBe("A budget is at least 1k tokens.");
    expect(goals.readBudget("1.")).toBeUndefined();
    expect(goals.budgetRefusal("1.")).toBeNull();
    expect(goals.budgetRefusal("200k")).toBeNull();
    expect(goals.budgetRefusal("lots")).toBe("Write a number of tokens, such as 200k.");
    // For a goal with tokens spent on it, the budget is its total.
    expect(goals.readBudget("400k", 200_000)).toBe(400_000);
    expect(goals.readBudget("200k", 200_000)).toBeUndefined();
    expect(goals.budgetRefusal("150k", 200_000)).toBe("More than the 200k spent so far.");
    expect(goals.readBudget("", 200_000)).toBeNull();
    // What was spent is said exactly where the rounded figure would hide it,
    // so a figure above what is said is never refused.
    expect(goals.spentWritten(200_000)).toBe("200k");
    expect(goals.spentWritten(200_400)).toBe("200,400");
    expect(goals.budgetRefusal("200.2k", 200_400)).toBe("More than the 200,400 spent so far.");
    expect(goals.readBudget("200.5k", 200_400)).toBe(200_500);
    // Raise budget offers twice the total, or twice what was spent past it.
    expect(goals.raisedBudget(goal({ budget: 200_000, tokensUsed: 200_000 }))).toBe(400_000);
    expect(goals.raisedBudget(goal({ budget: 200_000, tokensUsed: 200_400 }))).toBe(401_000);
    for (const budget of [200_000, 3_000_000, 12_345, 1_500_000]) expect(goals.readBudget(goals.budgetWritten(budget))).toBe(budget);
    expect(goals.budgetWritten(1_500_000)).toBe("1.5M");
    expect(goals.budgetWritten(1_250_000)).toBe("1250k");
    expect(goals.budgetWritten(undefined)).toBe("");
    expect(goals.budgetShare(goal())).toBeNull();
    expect(goals.budgetShare(goal({ budget: 200_000, tokensUsed: 41_000 }))).toBeCloseTo(0.205);
    expect(goals.budgetShare(goal({ budget: 200_000, tokensUsed: 210_000 }))).toBe(1);
  });

  it("says a goal's budget where it was set", () => {
    goals.takeStoredGoals(null, {});
    changed!({ conversation: "c1", goal: goal({ budget: 200_000 }) });
    expect(goals.goalLinesOf(PROJECT, "c1")).toMatchObject([{ line: "set", detail: "200k token budget" }]);
  });

  it("asks for a budget with the goal", async () => {
    const target = { project: PROJECT, conversation: "c1", harness: "codex" };
    await goals.setGoal(target, "Ship it", 200_000);
    expect(asked).toEqual([{ method: "goalSet", args: [target, "Ship it", 200_000] }]);
  });

  it("says why a request was refused, and takes what the core kept", async () => {
    const target = { project: PROJECT, conversation: "c1", harness: "codex" };
    expect(await goals.setGoal(target, "")).toBe("a goal needs an objective");
    goals.takeStoredGoals(null, { c1: goal() });
    expect(await goals.clearGoal(target, "g1")).toBeNull();
    expect(goals.goalOf(PROJECT, "c1")).toBeNull();
    expect(asked.map((one) => one.method)).toEqual(["goalSet", "goalClear"]);
  });
});
