import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

/**
 * A conversation reopened draws what it said before from a history that
 * comes without its images, and reads each image as it comes into view.
 * A core that sends the images inside the history has them drawn as they
 * came.
 */

const ROW = "[data-testid='session-row']";
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
const THREAD = "[data-testid='conversation']:visible [data-testid='thread']";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

/** The refs of each read of a history's images, in order. */
function imageReads(page: Page): Promise<string[][]> {
  return page.evaluate(() =>
    (window as unknown as { __integrated: { calls: { method: string; refs?: string[] }[] } }).__integrated.calls
      .filter((call) => call.method === "historyImages")
      .map((call) => call.refs ?? []),
  );
}

/** A conversation of many turns an hour ago, its first and last question
    each with an image. */
function earlier(turns: number) {
  const at = Date.now() - 3_600_000;
  return Array.from({ length: turns }, (_, i) => {
    const images = i === 0 || i === turns - 1 ? [{ mediaType: "image/png", data: PNG }] : [];
    return [
      { at: at + i, event: { type: "message", message: `m-${i}`, state: "sent", error: null, text: `Question ${i}`, images } },
      { at: at + i, model: "claude-sonnet-5-5", event: { type: "turnStarted", messages: [`m-${i}`] } },
      { at: at + i, event: { type: "text", block: `b-${i}`, parent: null, text: `Answer ${i}`, done: true } },
      { at: at + i, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 5, usage: null } },
    ];
  }).flat();
}

async function reopen(page: Page, olderCore: boolean) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect.poll(() => page.evaluate(() => ((window as unknown as { __spawns?: unknown[] }).__spawns ?? []).length)).toBe(1);
  for (const kind of ["prompt", "stop"])
    await page.evaluate(
      (kind) => (window as unknown as { __sessionEvent: (event: unknown) => void }).__sessionEvent({ sessionId: "session-1", kind }),
      kind,
    );
  await agent(page, `f.transcript("session-1", ${JSON.stringify(earlier(120))});${olderCore ? " f.imagesInside();" : ""}`);
  await page.locator(ROW).click({ button: "right" });
  await page.getByTestId("session-menu-reopen").click();
  await expect(page.locator("[data-testid='conversation']:visible [data-testid='user-message']").last()).toContainText("Question 119");
}

test("reads an image of a conversation reopened only as it comes into view", async ({ page }) => {
  await reopen(page, false);
  const history = await page.evaluate(() =>
    (window as unknown as { __integrated: { calls: { method: string; options?: { imagesApart?: boolean } }[] } }).__integrated.calls.find(
      (call) => call.method === "history",
    ),
  );
  expect(history?.options?.imagesApart).toBe(true);
  // The last question's image is in view and read; the first's is not.
  const last = page.locator("[data-testid='conversation']:visible [data-testid='user-message']").filter({ hasText: "Question 119" });
  await expect(last.getByTestId("sent-image").locator("img")).toHaveAttribute("src", `data:image/png;base64,${PNG}`);
  expect(await imageReads(page)).toEqual([["m-119/0"]]);

  await page.locator(THREAD).evaluate((thread) => thread.scrollTo({ top: 0 }));
  const first = page.locator("[data-testid='conversation']:visible [data-testid='user-message']").filter({ hasText: "Question 0" });
  await expect(first.getByTestId("sent-image").locator("img")).toHaveAttribute("src", `data:image/png;base64,${PNG}`);
  expect((await imageReads(page)).at(-1)).toEqual(["m-0/0"]);
});

test("draws the images a core sends inside the history as they came, reading none", async ({ page }) => {
  await reopen(page, true);
  const last = page.locator("[data-testid='conversation']:visible [data-testid='user-message']").filter({ hasText: "Question 119" });
  await expect(last.getByTestId("sent-image").locator("img")).toHaveAttribute("src", `data:image/png;base64,${PNG}`);
  expect(await imageReads(page)).toEqual([]);
});
