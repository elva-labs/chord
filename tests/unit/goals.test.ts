import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { describeMadeUp } from "../madeUpHarness";
import type { GoalChanged, GoalCleared, SessionGoal, SessionGoalCheck } from "$lib/core";
import type { Entry } from "$lib/conversation.svelte";
import { checksSaid, lineSaid, sentFolded } from "$lib/threadLines";

let changed: ((event: GoalChanged) => void) | null = null;
let cleared: ((event: GoalCleared) => void) | null = null;
const asked: { method: string; args: unknown[] }[] = [];

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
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
const REMOTE = "chord://lab/home/ada/dev/demo";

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
    goals.takeStoredGoals("chord://lab", { c1: goal({ objective: "Elsewhere" }) });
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
  const anchor = { after: "e3", agent: "e2", running: true };
  /** The agent's text in block `block`, heard from `at` until `until`. */
  const text = (block: string, at: number, until: number) => ({
    kind: "text" as const,
    block,
    text: "…",
    done: true,
    gap: false,
    at,
    until,
  });
  /** A thread of two turns as a goal runs them: turn 6 from 0 to 5 s, its
      check at 5.2 s, and turn 7 started by Chord's line `m2` at 5.4 s, all
      within the same second. */
  const entries: Entry[] = [
    { kind: "user", key: "e1", message: "m1" },
    { kind: "agent", key: "e2", turn: 6, parts: [text("msg_a#0", 1_000, 5_000)], at: 0 },
    { kind: "user", key: "e3", message: "m2" },
    { kind: "agent", key: "e4", turn: 7, parts: [text("blk-b", 5_600, 9_000)], at: 5_400 },
  ];
  const check = (ms: number, more: Partial<SessionGoalCheck> = {}): SessionGoalCheck => ({
    generation: "g1",
    at: Math.floor(ms / 1000),
    ms,
    met: false,
    reason: `r${ms}`,
    engine: "chord",
    tries: 0,
    ...more,
  });
  const take = (checks: SessionGoalCheck[], kept: Record<string, SessionGoal> = { c1: goal() }) =>
    goals.takeStoredGoals(null, kept, { c1: checks });
  const lines = (project = PROJECT, id = "c1") => goals.goalCheckLines(goals.goalChecksOf(project, id), entries);

  it("says a pause lets the running turn finish", () => {
    const stop = goals.anchorGoal(goals.goalKey(null, "c1"), () => anchor);
    goals.takeStoredGoals(null, {}, {});
    changed!({ conversation: "c1", goal: goal() });
    changed!({ conversation: "c1", goal: goal({ paused: true }) });
    expect(kinds()).toEqual(["set", "paused"]);
    expect(goals.goalLinesOf(PROJECT, "c1")[1]).toMatchObject({ detail: "this turn finishes, then no more", after: "e3" });
    stop();
  });

  it("draws a check in the turn it judged when the next began within the same second", () => {
    // By the line Chord sent after it, by the text the turn ended with,
    // and by time against the turn's end.
    for (const anchored of [{ line: "m2" }, { after: "msg_a#0" }, { after: "msg_a" }, {}]) {
      take([check(5_200, anchored)]);
      const drawn = lines();
      expect(drawn, JSON.stringify(anchored)).toHaveLength(1);
      expect(drawn[0]).toMatchObject({ after: "e2", turn: 6 });
    }
  });

  it("draws a check in the turn it judged with a remote clock ahead", () => {
    // The remote core's clock is 3 s ahead of the window's: its check of
    // turn 6 reads 8.2 s, after turn 7 began here.
    const ahead = 3_000;
    take([check(5_200 + ahead, { line: "m2" }), check(9_100 + ahead, { after: "blk-b" })]);
    expect(lines().map((group) => group.after)).toEqual(["e2", "e4"]);
  });

  it("puts a check before every turn's end with the first, and only by time", () => {
    take([check(-60_000)]);
    expect(lines().map((group) => group.after)).toEqual(["e2"]);
  });

  it("says what Chord's judge asked, and ends a turn's checks with a met one", () => {
    take([check(5_100, { tries: 2, sent: "Keep working towards the goal", line: "m2" })]);
    const [first] = lines();
    expect(checksSaid(first)).toEqual({ count: "Goal check", verdict: "not yet", then: "asked to go on, 2 of 5" });
    expect(first.checks[0].sent).toBe("Keep working towards the goal");
    take([check(5_100, { tries: 2, line: "m2" }), check(5_150, { met: true, reason: undefined, after: "msg_a#0", n: 2 })]);
    const [met] = lines();
    expect(met).toMatchObject({ met: true, after: "e2" });
    expect(met.checks.map((said) => said.reason)).toEqual(["r5100", null]);
    // The same line keeps its id as it is drawn again.
    expect(lines()[0].id).toBe(met.id);
  });

  it("draws one line for the checks of goals set one after another in the same turn", () => {
    take([
      check(5_100, { met: true, reason: undefined, after: "msg_a#0" }),
      check(5_150, { generation: "g2", after: "msg_a#0" }),
    ]);
    const drawn = lines();
    expect(drawn).toHaveLength(1);
    expect(drawn[0].checks.map((said) => said.reason)).toEqual([null, "r5150"]);
    expect(drawn[0].met).toBe(true);
  });

  it("keeps the checks of a goal set again or cleared, as the core keeps them", () => {
    take([check(5_200, { line: "m2" }), check(9_100, { generation: "g2", after: "blk-b" })], {});
    expect(lines().map((group) => group.after)).toEqual(["e2", "e4"]);
  });

  it("hears the checks of a core that keeps none, where the thread stood then", () => {
    const stop = goals.anchorGoal(goals.goalKey(null, "c1"), () => anchor);
    goals.takeStoredGoals(null, { c1: goal() });
    changed!({ conversation: "c1", goal: goal({ lastCheck: { reason: "late", at: 9_999 } }) });
    changed!({ conversation: "c1", goal: goal({ status: "met", lastCheck: { reason: "late", at: 9_999 } }) });
    const drawn = lines();
    expect(drawn.map((group) => group.after)).toEqual(["e2"]);
    expect(drawn[0].checks.map((said) => said.reason)).toEqual(["late", null]);
    stop();
  });

  it("hears no met check from a core that keeps none where the harness finds it met unchecked", () => {
    const harness = describeMadeUp("unchecked-goals", { goals: "native" }, { goalCheck: "{product} checks its own work" });
    const stop = goals.anchorGoal(goals.goalKey(null, "c1"), () => ({ ...anchor, harness }));
    goals.takeStoredGoals(null, { c1: goal() });
    changed!({ conversation: "c1", goal: goal({ status: "met" }) });
    expect(lines()).toEqual([]);
    expect(kinds()).toEqual(["met"]);
    // Chord's judge on the same harness finds it met with a check.
    changed!({ conversation: "c1", goal: goal({ generation: "g2", engine: "chord" }) });
    changed!({ conversation: "c1", goal: goal({ generation: "g2", engine: "chord", status: "met" }) });
    expect(lines().map((group) => group.met)).toEqual([true]);
    stop();
  });

  it("folds the line Chord sent to what it asked", () => {
    const line =
      "Chord's goal check found the goal not met yet. Its finding:\n\n> no tests\n\nKeep working towards the goal:\n\nShip the export. Then the docs.";
    expect(sentFolded(line)).toEqual({ folded: "Keep working towards the goal: Ship the export.", more: true });
    expect(sentFolded("Keep working towards the goal:\n\nShip it")).toEqual({
      folded: "Keep working towards the goal: Ship it",
      more: false,
    });
    expect(sentFolded("Keep going")).toEqual({ folded: "Keep going", more: false });
    expect(sentFolded("Work on v1.2 now\nthen more")).toEqual({ folded: "Work on v1.2 now", more: true });
  });

  it("says a resume of a stopped goal, and stuck and stopped", () => {
    goals.takeStoredGoals(null, { c1: goal() });
    changed!({ conversation: "c1", goal: goal({ status: "stuck" }) });
    changed!({ conversation: "c1", goal: goal({ status: "stopped", tries: 5 }) });
    changed!({ conversation: "c1", goal: goal({ status: "active" }) });
    expect(kinds()).toEqual(["stuck", "stopped", "resumed"]);
    expect(lineSaid("stopped")).toBe("Goal stopped after 5 tries");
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
    expect(lineSaid("budgetRaised")).toBe("Budget raised");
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
