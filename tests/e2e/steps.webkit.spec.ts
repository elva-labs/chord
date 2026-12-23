import { expect, test, type Page } from "@playwright/test";
import { lead, tell } from "./teamRun";
import { PROJECT, installFakeCore, startNew } from "./fake";

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeVisible();
}

function act(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated, id = "int-1"; ${script} })()`);
}

const begin = 'f.send(id, crypto.randomUUID(), "Check the export"); f.startTurn(id);';
const list = (n: number, at: number) => `f.plan(id, Array.from({length: ${n}}, (_, i) => ({
  text: "Step " + (i + 1), status: i + 1 === ${at} ? "active" : i + 1 < ${at} ? "done" : "pending"
}))); `;

test("steps open upwards at the current item and yield to an unanswered question", async ({ page }) => {
  await open(page);
  const line = page.getByTestId("step-line");
  const rows = page.getByTestId("step-list");
  const composer = page.getByTestId("composer");
  await act(page, begin + list(1, 1));
  await expect(line).toHaveCount(0);
  await act(page, list(24, 18));
  await expect(line).toContainText("18 of 24");
  await expect(page.getByTestId("planned-toggle")).toHaveCount(0);
  const pos = (await line.boundingBox())!;
  expect(pos.height).toBe(32);
  expect((await composer.boundingBox())!.y - pos.y - pos.height).toBeCloseTo(6, 0);
  await line.click();
  await expect(rows).toBeVisible();
  expect((await rows.boundingBox())!.height).toBe(268);
  expect((await line.boundingBox())!.y).toBe(pos.y);
  await expect(rows.locator("li").nth(17)).toBeInViewport();
  expect(await rows.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await act(page, 'f.ask(id, "Bash", { command: "cargo test" });');
  const dock = page.getByTestId("permission-dock");
  await expect(dock).toBeVisible();
  await expect(rows).toHaveCount(0);
  await expect(line).toContainText("Step 18");
  expect((await dock.boundingBox())!.y).toBeGreaterThan((await line.boundingBox())!.y);
  await page.getByTestId("choice-allow").click();
  await expect(rows).toBeVisible();
  await act(page, 'f.endTurn(id, "interrupted");');
  await expect(line).toContainText("Stopped at 18 of 24");
  await expect(rows).toContainText("Not finished");
  await act(page, begin);
  await expect(line).toHaveCount(0);
  await page.getByTestId("planned-toggle").click();
  await expect(rows).toContainText("Not finished");
  await act(page, list(6, 3) + "f.endTurn(id);");
  await expect(line).toHaveText("Ended with 4 of 6 steps left");
});

test("a repeated update resumes stopped steps through a refused message", async ({ page }) => {
  await open(page);
  const line = page.getByTestId("step-line");
  await act(page, begin + list(2, 1) + 'f.endTurn(id, "interrupted");');
  await expect(line).toContainText("Stopped at 1 of 2");
  await act(page, begin);
  await expect(line).toHaveCount(0);
  await act(page, list(2, 1));
  await expect(line).toHaveText("1 of 2 Step 1");
  await act(page, 'const message = crypto.randomUUID(); f.send(id, message, "more"); f.drop(id, message, "refused");');
  await expect(line).toHaveText("1 of 2 Step 1");
  await act(page, 'f.task(id, null, {kind:"shell", background:true, description:"npm run dev"}); f.endTurn(id);');
  await expect(line).toHaveText("1 of 2 Step 1");
});

test("the last of 61 steps scrolls within the list and leaves the composer in place", async ({ page }) => {
  await open(page);
  await act(page, begin + list(61, 58));
  const line = page.getByTestId("step-line");
  const input = page.getByTestId("composer-input");
  await expect(line).toContainText("58 of 61");
  const top = (await input.boundingBox())!.y;
  await line.click();
  const items = page.getByTestId("step-list").locator("li");
  await expect(items.nth(57)).toBeInViewport();
  await items.last().locator(".sr").evaluate((el) => el.scrollIntoView());
  await expect(items.last()).toBeInViewport();
  await expect(input).toBeInViewport();
  expect((await input.boundingBox())!.y).toBe(top);
});

test("a fresh list waits for work and keyboard close returns to the composer", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page);
  const line = page.getByTestId("step-line");
  await act(page, begin + list(2, 2) + list(2, 3));
  await expect(line).toHaveText("All 2 steps done");
  await act(page, list(1, 0) + list(2, 0) + list(3, 0));
  await expect(line).toHaveCount(0);
  await act(page, 'f.plan(id, [{text:"Review",status:"done"}, {text:"Ship",status:"pending"}]);');
  await expect(line).toContainText("1 of 2");
  await expect(line).toContainText("Review");
  await line.press("Enter");
  await expect(page.getByTestId("step-list")).toBeVisible();
  await act(page, list(2, 3) + "f.endTurn(id);");
  await expect(line).toHaveText("All 2 steps done");
  await line.press("Enter");
  await expect(page.getByTestId("composer-input")).toBeFocused();
});

test("finished steps wait for the user before giving the list to history", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page);
  await page.clock.install({ time: new Date("2026-01-01T10:00:00Z") });
  await page.clock.pauseAt(new Date("2026-01-01T10:01:00Z"));
  const line = page.getByTestId("step-line");
  await act(page, begin + list(6, 0));
  await expect(line).toHaveCount(0);
  await act(page, list(6, 3));
  await expect(line).toContainText("Step 3");
  expect(await line.getByTestId("step-words").evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
  await act(page, list(8, 3));
  await expect(line).toContainText("3 of 8");
  await act(page, list(6, 7));
  await expect(line).toHaveText("All 6 steps done");
  await page.clock.fastForward(3000);
  await line.evaluate((el: HTMLButtonElement) => el.click());
  await act(page, "f.endTurn(id);");
  await page.clock.fastForward(1800);
  await expect(page.getByTestId("step-list")).toBeVisible();
  const pos = (await line.boundingBox())!;
  await page.mouse.click(pos.x + 12, pos.y + 12);
  await page.clock.fastForward(2000);
  await expect(line).toBeVisible();
  await page.mouse.move(1, 1);
  await page.clock.fastForward(1);
  await expect(line).toHaveCount(0);
  const kept = page.getByTestId("planned-toggle");
  await expect(kept).toHaveText("Planned 6 steps, all done");
  await kept.evaluate((el: HTMLButtonElement) => el.click());
  await expect(page.getByTestId("step-list").locator("li")).toHaveCount(6);
});

test("a finished list stays gone when the agent goes on by itself, until it takes it up again", async ({ page }) => {
  await open(page);
  const line = page.getByTestId("step-line");
  await act(page, begin + list(6, 3));
  await expect(line).toContainText("Step 3");
  await act(page, list(6, 7) + "f.endTurn(id);");
  await expect(line).toHaveText("All 6 steps done");
  await expect(line).toHaveCount(0);
  await act(page, 'f.startTurn(id, []); f.emit(id, { type: "text", block: "woken", parent: null, text: "The export finished.", done: true });');
  await expect(page.getByText("The export finished.")).toBeVisible();
  await expect(line).toHaveCount(0);
  await act(page, list(6, 6));
  await expect(line).toContainText("Step 6");
  await act(page, list(6, 7) + "f.endTurn(id);");
  await expect(line).toHaveText("All 6 steps done");
  await expect(line).toHaveCount(0);
});

test("the Sessions switch leaves list tools to the harness at the next start", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await expect(page.getByTestId("start-agent")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-sessions").click();
  const toggle = page.getByTestId("step-tools");
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await page.getByTestId("settings-close").click();
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect.poll(() => page.evaluate("window.__integrated.calls.find(c => c.method === 'start')?.options.agentSettings")).toMatchObject({ stepTools: "off" });
});

test("the run shares its box with steps, then the goal holds their count", async ({ page }) => {
  const token = await lead(page);
  await tell(page, token, { plan: true, gates: [{ who: "Reviewer", when: "change" }] });
  const run = page.getByTestId("gate-line");
  await expect(run).toBeVisible();
  const id = await page.evaluate("window.__integrated.calls.filter(c => c.method === 'start').length");
  await act(page, `{const id = "int-${id}"; f.startTurn(id); ${list(6, 3)}}`);
  const line = page.getByTestId("step-line");
  await expect(line).toBeVisible();
  const strip = (await run.boundingBox())!;
  expect((await line.boundingBox())!.y).toBeGreaterThanOrEqual(strip.y + strip.height);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Goal" }).click();
  await page.keyboard.type("No invoice is ever sent twice");
  await page.keyboard.press("Enter");
  const count = page.getByTestId("goal-line").getByTestId("step-count");
  await expect(count).toHaveText("3 of 6");
  await expect(line).toHaveCount(0);
  const pos = (await count.boundingBox())!;
  await count.click();
  await expect(page.getByTestId("step-list")).toBeVisible();
  expect((await count.boundingBox())!.y).toBe(pos.y);
  await expect(page.getByTestId("goal-body")).toHaveCount(0);
});
