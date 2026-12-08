import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// An integrated Codex session's own subagents hang under its row on the
// rail as Claude Code's do, and each opens its own conversation, read
// only, over the session's. The fake's first integrated session is int-1.

const SESSIONS = "section[data-pane='sessions']";
const AGENT = "section[data-pane='agent']";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

const shown = (page: Page): Locator => page.locator("[data-testid='conversation'].active");
const input = (page: Page) => shown(page).getByTestId("composer-input");
const rows = (page: Page) => page.locator(`${SESSIONS} [data-testid='subagent-row']`);
const row = (page: Page, about: string) => rows(page).filter({ hasText: about });
const view = (page: Page) => page.getByTestId("subagent-thread");

const MAP = "Map how invoices are exported today";
const TESTS = "Write tests for the CSV columns";

/** A Codex session on screen, sent a message and at work on it. */
async function working(page: Page) {
  await installFakeCore(page, { open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(input(page)).toBeEnabled();
  await input(page).fill("Add CSV export to the invoices page. Use subagents to look around first.");
  await input(page).press("Enter");
  await agent(page, `f.startTurn("int-1");`);
}

/** Codex starting a subagent as it does: the call returns at once and the
    subagent runs on as a task whose id is its thread's. */
function spawn(page: Page, thread: string, about: string, role: string, nickname: string | null = null) {
  const prompt = `${about}.\nReport the files. Do not change anything.`;
  return agent(
    page,
    `const call = f.startTool("int-1", "spawnAgent", { prompt: ${JSON.stringify(prompt)}, model: "gpt-5.5", effort: "low" }, { kind: "agent" });
     f.finishTool("int-1", call, "");
     f.task("int-1", call, { task: ${JSON.stringify(thread)}, role: ${JSON.stringify(role)}, nickname: ${JSON.stringify(nickname)}, prompt: ${JSON.stringify(prompt)} });
     return call;`,
  ) as Promise<string>;
}

/** Codex waiting on its subagents, as a step of its own. */
function waitOn(page: Page, threads: string[]) {
  return agent(
    page,
    `const call = f.startTool("int-1", "wait", { act: "wait", subagents: ${JSON.stringify(threads)}, prompt: null }, { kind: "subagents" });
     f.finishTool("int-1", call, "");
     return call;`,
  ) as Promise<string>;
}

/** What the subagent's own thread holds, as Codex keeps it. */
function childThread(page: Page, thread: string, about: string) {
  const at = Date.now() - 60_000;
  const items = [
    { at, event: { type: "message", message: "m-asked", state: "sent", error: null, text: `${about}.\nReport the files. Do not change anything.`, images: [] } },
    { at, event: { type: "turnStarted", messages: ["m-asked"] } },
    { at: at + 1000, event: { type: "toolStarted", call: "r1", parent: null, name: "commandExecution", kind: "read" } },
    { at: at + 1000, event: { type: "toolInput", call: "r1", parent: null, delta: null, input: { path: "src/invoices/InvoiceTable.tsx" }, truncated: false } },
    { at: at + 1500, event: { type: "toolFinished", call: "r1", parent: null, output: "", error: false, truncated: false, changes: [] } },
    { at: at + 5000, event: { type: "text", block: "t1", parent: null, text: "The table is built in `InvoiceTable.tsx` from `useInvoiceFilters()`, which reads status, customer and date range from the URL.", done: true } },
    { at: at + 5000, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 5000, usage: null } },
  ];
  return agent(page, `f.transcript(${JSON.stringify(thread)}, ${JSON.stringify(items)}, "codex");`);
}

test.describe("Codex's own subagents", () => {
  test("hang under the row as Claude Code's do, and go with the turn", async ({ page }) => {
    await working(page);
    const first = await spawn(page, "child-map", MAP, "explorer");
    await spawn(page, "child-tests", TESTS, "default");
    await expect(rows(page)).toHaveCount(2);
    await expect(row(page, MAP).getByTestId("subagent-note")).toHaveText("explorer");
    await expect(row(page, TESTS).getByTestId("subagent-note")).toHaveText("general");
    await expect(page.locator(`${SESSIONS} [data-testid='subagent-summary']`)).toHaveText("2 subagents running");

    // The step that started it says it runs, though its call returned,
    // and the wait on them reads as a step of its own.
    const wait = await waitOn(page, ["child-map", "child-tests"]);
    await shown(page).getByTestId("work-line").first().click();
    const step = shown(page).locator(`[data-call="${first}"]`);
    await expect(step.getByTestId("step-status")).toHaveText("running");
    await expect(step.getByTestId("step-head")).toContainText(`Started a subagent for “${MAP}`);
    await expect(shown(page).locator(`[data-call="${wait}"]`).getByTestId("step-head")).toContainText("Waited on 2 subagents");

    await agent(page, `f.finishTask("int-1", "child-map", "completed", "found", { reports: false });`);
    await expect(row(page, MAP)).toHaveAttribute("data-state", "done");
    await agent(page, `f.finishTask("int-1", "child-tests", "failed", null, { reports: false });`);
    await expect(row(page, TESTS)).toHaveAttribute("data-state", "failed");
    await expect(row(page, TESTS).getByTestId("subagent-note")).toHaveText("failed");

    await page.mouse.move(900, 500);
    await agent(page, `f.endTurn("int-1");`);
    await expect(rows(page)).toHaveCount(0);
    // Its step keeps the way to its thread.
    await step.getByTestId("step-head").hover();
    await expect(step.getByTestId("step-open-thread")).toBeVisible();
  });

  test("a row opens its subagent's conversation read only, and leads back", async ({ page }) => {
    await working(page);
    await childThread(page, "child-map", MAP);
    await spawn(page, "child-map", MAP, "explorer", "Ada");
    await spawn(page, "child-tests", TESTS, "worker");

    await row(page, MAP).click();
    await expect(view(page)).toBeVisible();
    await expect(view(page)).toHaveAttribute("data-thread", "child-map");
    // What it was asked, from its session, then its own work and answer.
    await expect(view(page).getByTestId("user-message").first()).toContainText(MAP);
    const parent = await page.locator(`${SESSIONS} [data-testid='session-row']`).first().getAttribute("title");
    await expect(view(page).getByTestId("message-sender").first()).toHaveText(parent!);
    await expect(view(page).getByTestId("user-message").first()).toHaveClass(/asked/);
    await expect(view(page).getByTestId("user-message").first().locator("header")).toContainText("asked");
    await expect(view(page)).toContainText("useInvoiceFilters()");
    // No composer: a line in its place leads back.
    await expect(view(page).getByTestId("composer-input")).toHaveCount(0);
    // The session's composer is under it, out of reach.
    const composer = (await input(page).boundingBox())!;
    const over = await page.evaluate(
      ({ x, y }) => document.elementFromPoint(x, y)?.closest("[data-testid='subagent-thread']") !== null,
      { x: composer.x + composer.width / 2, y: composer.y + composer.height / 2 },
    );
    expect(over).toBe(true);
    await expect(view(page).getByTestId("subagent-thread-held")).toContainText("Write to it there.");
    // A long name for the session stays on one line, whole in the tooltip.
    const back = view(page).getByTestId("subagent-thread-back");
    await expect(back).toHaveAttribute("title", `Back to ${parent}`);
    await expect(view(page).getByTestId("subagent-thread-parent")).toHaveAttribute("title", parent!);
    expect((await back.boundingBox())!.height).toBeLessThan(30);
    expect((await view(page).getByTestId("subagent-thread-held").boundingBox())!.height).toBeLessThan(60);

    // The header names it under its session, with its kind.
    const header = page.locator(`${AGENT} > header`);
    await expect(header.getByTestId("subagent-thread-crumb")).toBeVisible();
    await expect(header.locator(".title")).toContainText(MAP);
    await expect(header.getByTestId("subagent-thread-kind")).toHaveText("explorer");
    // Codex's nickname for it is in the title's tooltip only.
    await expect(header.locator(".title")).toHaveAttribute("title", /, called Ada$/);
    await expect(header.locator(".title")).not.toContainText("Ada");
    await expect(header.locator(".meta")).toHaveText("Codex subagent");

    // Its row is the one marked, not its session's.
    await expect(page.locator(`${SESSIONS} .session.sub.on`)).toHaveCount(1);
    await expect(page.locator(`${SESSIONS} .session.sub.on`)).toContainText(MAP);
    await expect(page.locator(`${SESSIONS} .session.on:not(.sub)`)).toHaveCount(0);

    // It covers the session's conversation where it stands.
    const covers = await view(page).boundingBox();
    const under = await page.locator(`${AGENT} .body`).boundingBox();
    expect(covers!.width).toBeCloseTo(under!.width, 0);

    // Esc goes back, and so does the button.
    await view(page).getByTestId("thread").click({ position: { x: 20, y: 20 } });
    await page.keyboard.press("Escape");
    await expect(view(page)).toHaveCount(0);
    await expect(input(page)).toBeVisible();
    await expect(page.locator(`${SESSIONS} .session.on:not(.sub)`)).toHaveCount(1);

    await row(page, MAP).click();
    await expect(view(page)).toBeVisible();
    await view(page).getByTestId("subagent-thread-back").click();
    await expect(view(page)).toHaveCount(0);

    // The crumb in the header leads back too.
    await row(page, MAP).click();
    await page.getByTestId("subagent-thread-crumb").click();
    await expect(view(page)).toHaveCount(0);

    // And its step opens it from the conversation.
    await shown(page).getByTestId("work-line").first().click();
    const step = shown(page).locator("[data-tool='agent']").first();
    await step.getByTestId("step-row").click();
    await expect(step.getByTestId("step-subagent")).toContainText("explorer");
    await step.getByTestId("step-thread-link").click();
    await expect(view(page)).toHaveAttribute("data-thread", "child-map");
  });

  test("the session under an open subagent takes no keyboard, and has it back when it closes", async ({ page }) => {
    await working(page);
    await childThread(page, "child-map", MAP);
    await spawn(page, "child-map", MAP, "explorer");
    const sends = () => agent(page, `return f.calls.filter((c) => c.method === "send").length;`) as Promise<number>;
    const before = await sends();
    await row(page, MAP).click();
    await expect(view(page)).toBeVisible();
    // The keyboard starts in it, and the session's composer is out of reach.
    await expect(view(page)).toBeFocused();
    await expect(shown(page)).toHaveAttribute("inert", "");
    for (let i = 0; i < 25; i++) {
      await page.keyboard.press("Tab");
      const within = await page.evaluate(() => {
        const at = document.activeElement;
        return at === null || at === document.body ? "body" : at.closest("[data-testid='conversation']") !== null ? "session" : "other";
      });
      expect(within).not.toBe("session");
    }
    await page.keyboard.type("Not for the session");
    await page.keyboard.press("Enter");
    expect(await sends()).toBe(before);
    await expect(view(page)).toBeVisible();

    // Back, with the keyboard still in it, leads it to the composer.
    await view(page).getByTestId("subagent-thread-back").focus();
    await page.keyboard.press("Enter");
    await expect(view(page)).toHaveCount(0);
    await expect(shown(page)).not.toHaveAttribute("inert", /.*/);
    await expect(input(page)).toBeFocused();
    await expect(input(page)).toHaveValue("");
  });

  test("reads a subagent's conversation one read at a time, and none after it is left", async ({ page }) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await working(page);
    await childThread(page, "child-map", MAP);
    await spawn(page, "child-map", MAP, "explorer");
    const reads = () =>
      agent(page, `return f.calls.filter((c) => c.method === "history" && c.options.session === "child-map").length;`) as Promise<number>;
    await agent(page, `f.holdHistory();`);
    await row(page, MAP).click();
    await expect(view(page)).toBeVisible();
    // The polls that come while the first read is out are not started.
    await page.waitForTimeout(8500);
    expect(await reads()).toBe(1);
    // Left while the read is out, its answer lands on nothing.
    await view(page).getByTestId("subagent-thread-back").click();
    await expect(view(page)).toHaveCount(0);
    await agent(page, `f.releaseHistory();`);
    await page.waitForTimeout(4500);
    expect(await reads()).toBe(1);
    expect(errors).toEqual([]);
  });

  test("an open subagent's conversation is read again through its later runs", async ({ page }) => {
    await working(page);
    await childThread(page, "child-map", MAP);
    await spawn(page, "child-map", MAP, "explorer");
    const reads = () =>
      agent(page, `return f.calls.filter((c) => c.method === "history" && c.options.session === "child-map").length;`) as Promise<number>;
    await row(page, MAP).click();
    await expect(view(page)).toBeVisible();
    await page.mouse.move(900, 500);
    await expect.poll(reads).toBe(1);
    await agent(page, `f.finishTask("int-1", "child-map", "completed", "found", { reports: false });`);
    await expect.poll(reads).toBe(2);
    await page.waitForTimeout(4500);
    expect(await reads()).toBe(2);

    // Codex sets it working again under a call of its own, with the view still open.
    await agent(
      page,
      `const call = f.startTool("int-1", "sendInput", { act: "message", subagents: ["child-map"], prompt: "Look at the dates too" }, { kind: "subagents" });
       f.finishTool("int-1", call, "");
       f.task("int-1", call, { task: "run-2", thread: "child-map", role: "explorer", prompt: "Look at the dates too" });`,
    );
    await expect.poll(reads, { timeout: 10_000 }).toBeGreaterThan(2);
    await agent(page, `f.finishTask("int-1", "run-2", "completed", "dates", { reports: false });`);
    await page.waitForTimeout(500);
    const ended = await reads();
    await page.waitForTimeout(4500);
    expect(await reads()).toBe(ended);
  });

  for (const appearance of ["light", "dark"] as const) {
    test(`an opened subagent in ${appearance}`, async ({ page }) => {
      await working(page);
      await page.evaluate(
        (appearance) =>
          (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged({
            look: "modern",
            appearance,
          }),
        appearance,
      );
      await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
      await childThread(page, "child-map", MAP);
      await spawn(page, "child-map", MAP, "explorer", "Ada");
      await spawn(page, "child-dates", "Check the date format on invoices", "explorer");
      await agent(page, `f.finishTask("int-1", "child-dates", "completed", null, { reports: false });`);
      await waitOn(page, ["child-map"]);
      await shown(page).getByTestId("work-line").first().click();
      await page.waitForTimeout(300);
      if (process.env.CHORD_SUBAGENT_SHOTS)
        await page.screenshot({ path: `${process.env.CHORD_SUBAGENT_SHOTS}/rows-${appearance}.png` });
      await row(page, MAP).click();
      await expect(view(page)).toContainText("useInvoiceFilters()");
      // The rows' fill moves over in a moment.
      await expect(page.locator(`${SESSIONS} .session.sub.on`)).toContainText(MAP);
      await page.waitForTimeout(300);
      if (process.env.CHORD_SUBAGENT_SHOTS)
        await page.screenshot({ path: `${process.env.CHORD_SUBAGENT_SHOTS}/open-${appearance}.png` });
    });
  }
});
