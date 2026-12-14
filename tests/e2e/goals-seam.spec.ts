import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SESSION_STORE_FILE, installFakeCore } from "./fake";

const AGENT = "section[data-pane='agent']";
const REMOTE = "chord://lab/home/ada/dev/demo";

/** The fake core's goal requests, run in the page as the window runs them.
    Each answers with what the request gave, or the error it was refused
    with, and the goal events told meanwhile. */
async function goals(page: Page) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
  await page.evaluate(
    async ({ local, remote }) => {
      const w = window as unknown as Record<string, unknown> & {
        __CHORD_CORE__: import("../../src/lib/core").Core;
      };
      const told: unknown[] = [];
      w.__told = told;
      await w.__CHORD_CORE__.onGoalChanged((event) => told.push({ changed: event }));
      await w.__CHORD_CORE__.onGoalCleared((event) => told.push({ cleared: event }));
      for (const project of [local, remote]) {
        await w.__CHORD_CORE__.sessionStoreHandOver(project, {} as never);
      }
    },
    { local: PROJECT, remote: REMOTE },
  );
  return async (method: "goalSet" | "goalClear" | "goalPause" | "goalResume" | "goalBudget", ...args: unknown[]) =>
    page.evaluate(
      async ({ method, args }) => {
        const w = window as unknown as Record<string, unknown> & {
          __CHORD_CORE__: Record<string, (...args: unknown[]) => Promise<unknown>>;
          __told: unknown[];
        };
        const before = w.__told.length;
        try {
          const answer = await w.__CHORD_CORE__[method](...args);
          return { answer, told: w.__told.slice(before) };
        } catch (error) {
          return { error: String((error as Error).message ?? error), told: w.__told.slice(before) };
        }
      },
      { method, args },
    );
}

const stored = (page: Page, project: string, conversation: string) =>
  page.evaluate(
    async ({ project, conversation }) => {
      const core = (window as unknown as { __CHORD_CORE__: import("../../src/lib/core").Core }).__CHORD_CORE__;
      return (await core.sessionStoreGet(project)).data.goals?.[conversation] ?? null;
    },
    { project, conversation },
  );

test("refuses what the core refuses, before any engine is asked", async ({ page }) => {
  const ask = await goals(page);
  const codex = { project: PROJECT, conversation: "c1", harness: "codex" };
  expect((await ask("goalSet", { ...codex, conversation: "" }, "ship")).error).toContain("none was named");
  expect((await ask("goalSet", { ...codex, harness: "nothing-such" }, "ship")).error).toBe(
    "no harness is called nothing-such",
  );
  expect((await ask("goalSet", { ...codex, session: "s-gone" }, "ship")).error).toBe("no session s-gone runs here");
  expect((await ask("goalSet", codex, "  ")).error).toBe("a goal needs an objective");
  expect((await ask("goalSet", codex, "x".repeat(4001))).error).toBe("a goal's objective is at most 4000 characters");
  expect((await ask("goalSet", codex, "ship", 0)).error).toBe("a goal's budget is more than no tokens");
  expect((await ask("goalSet", { ...codex, harness: "claude-code" }, "ship", 10)).error).toBe(
    "Claude Code keeps no budget for a goal",
  );
  expect((await ask("goalPause", { ...codex, harness: "nothing-such" }, "g")).error).toBe(
    "no harness is called nothing-such",
  );
  expect((await ask("goalClear", { ...codex, harness: "nothing-such" }, "g")).error).toBe(
    "no harness is called nothing-such",
  );
  expect((await ask("goalPause", codex, "g")).error).toBe("this session has no goal");
  expect(await page.evaluate(() => (window as unknown as { __goalAsks?: unknown[] }).__goalAsks ?? [])).toEqual([]);
});

test("answers, tells and keeps the same goal, and tells nothing for a request that changes nothing", async ({
  page,
}) => {
  const ask = await goals(page);
  const codex = { project: PROJECT, conversation: "c1", harness: "codex" };
  const set = await ask("goalSet", codex, " ship ", 500);
  const goal = set.answer as Record<string, unknown>;
  expect(goal).toMatchObject({ objective: "ship", engine: "native", budget: 500, paused: false });
  expect(typeof goal.generation).toBe("string");
  expect(set.told).toEqual([{ changed: { conversation: "c1", goal } }]);
  expect(await stored(page, PROJECT, "c1")).toEqual(goal);

  const named = goal.generation;
  const paused = await ask("goalPause", codex, named);
  expect(paused.answer).toMatchObject({ paused: true, generation: goal.generation });
  expect(paused.told).toEqual([{ changed: { conversation: "c1", goal: paused.answer } }]);
  expect(await stored(page, PROJECT, "c1")).toEqual(paused.answer);
  const again = await ask("goalPause", codex, named);
  expect(again).toEqual({ answer: paused.answer, told: [] });

  const resumed = await ask("goalResume", codex, named);
  expect(resumed.answer).toMatchObject({ paused: false });
  expect(resumed.told).toEqual([{ changed: { conversation: "c1", goal: resumed.answer } }]);
  expect(await ask("goalResume", codex, named)).toEqual({ answer: resumed.answer, told: [] });

  // A budget changes on the same setting of the goal, keeping what was
  // spent, and one at or below that is refused.
  const budgeted = await ask("goalBudget", codex, named, 900);
  expect(budgeted.answer).toMatchObject({ budget: 900, tokensUsed: 0, generation: goal.generation });
  expect(budgeted.told).toEqual([{ changed: { conversation: "c1", goal: budgeted.answer } }]);
  expect(await ask("goalBudget", codex, named, 900)).toEqual({ answer: budgeted.answer, told: [] });
  expect((await ask("goalBudget", codex, named, 0)).error).toBe(
    "a budget of 0 tokens is not more than the 0 spent on the goal",
  );
  expect((await ask("goalBudget", { ...codex, harness: "claude-code" }, named, 900)).error).toBe(
    "Claude Code keeps no budget for a goal",
  );

  expect(await ask("goalClear", codex, named)).toEqual({ answer: true, told: [{ cleared: { conversation: "c1" } }] });
  expect(await ask("goalClear", codex, named)).toEqual({ answer: false, told: [] });
  expect(await stored(page, PROJECT, "c1")).toBeNull();

  // A set again is a new setting of the goal.
  const first = (await ask("goalSet", codex, "ship")).answer as { generation: string };
  const second = (await ask("goalSet", codex, "ship")).answer as { generation: string };
  expect(second.generation).not.toBe(first.generation);
});

test("tells a remote core's goal with its host", async ({ page }) => {
  const ask = await goals(page);
  const remote = { project: REMOTE, conversation: "r1", harness: "antigravity" };
  const set = await ask("goalSet", remote, "ship");
  expect(set.answer).toMatchObject({ engine: "chord" });
  expect(set.told).toEqual([{ changed: { host: "chord://lab", conversation: "r1", goal: set.answer } }]);
  expect(await stored(page, REMOTE, "r1")).toEqual(set.answer);
  expect(await stored(page, PROJECT, "r1")).toBeNull();
  const generation = (set.answer as { generation: string }).generation;
  expect(await ask("goalClear", remote, generation)).toEqual({
    answer: true,
    told: [{ cleared: { host: "chord://lab", conversation: "r1" } }],
  });
});

test("refuses a request made for a goal since set again, before any engine is asked", async ({ page }) => {
  const ask = await goals(page);
  const codex = { project: PROJECT, conversation: "c1", harness: "codex" };
  const first = (await ask("goalSet", codex, "first")).answer as { generation: string };
  const second = (await ask("goalSet", codex, "second")).answer;
  const asks = () => page.evaluate(() => (window as unknown as { __goalAsks?: unknown[] }).__goalAsks?.length ?? 0);
  const before = await asks();
  const replaced = "the goal was set again since this request was made";
  for (const method of ["goalClear", "goalPause", "goalResume"] as const) {
    expect(await ask(method, codex, first.generation)).toEqual({ error: replaced, told: [] });
  }
  expect(await asks()).toBe(before);
  expect(await stored(page, PROJECT, "c1")).toEqual(second);
});

test("pauses and resumes no goal an engine it does not know runs, and clears it", async ({ page }) => {
  const ask = await goals(page);
  const codex = { project: PROJECT, conversation: "c1", harness: "codex" };
  const set = (await ask("goalSet", codex, "ship")).answer as Record<string, unknown> & { generation: string };
  const later = { ...set, engine: "remote" };
  await page.evaluate(
    ({ key, later }) => {
      const data = JSON.parse(localStorage.getItem(key) ?? "{}");
      data.goals = { ...data.goals, c1: later };
      localStorage.setItem(key, JSON.stringify(data));
    },
    { key: SESSION_STORE_FILE, later },
  );
  const refused = "a later version of Chord runs this goal";
  expect(await ask("goalPause", codex, set.generation)).toEqual({ error: refused, told: [] });
  expect(await stored(page, PROJECT, "c1")).toEqual(later);
  // A paused one is not resumed either.
  const paused = { ...later, paused: true };
  await page.evaluate(
    ({ key, paused }) => {
      const data = JSON.parse(localStorage.getItem(key) ?? "{}");
      data.goals = { ...data.goals, c1: paused };
      localStorage.setItem(key, JSON.stringify(data));
    },
    { key: SESSION_STORE_FILE, paused },
  );
  expect(await ask("goalResume", codex, set.generation)).toEqual({ error: refused, told: [] });
  expect(await stored(page, PROJECT, "c1")).toEqual(paused);
  const asks = () => page.evaluate(() => (window as unknown as { __goalAsks?: unknown[] }).__goalAsks?.length ?? 0);
  const before = await asks();
  expect(await ask("goalClear", codex, set.generation)).toEqual({
    answer: true,
    told: [{ cleared: { conversation: "c1" } }],
  });
  expect(await asks()).toBe(before);
});
