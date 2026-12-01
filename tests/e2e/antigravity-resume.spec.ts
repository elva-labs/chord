import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startWith } from "./fake";

const AGENT = "section[data-pane='agent']";

type Past = { id: string; modified: number; size: number; title: string | null; agent?: string };

const spawns = (page: Page) =>
  page.evaluate(
    () => (window as unknown as { __spawns?: { agent?: string; ptyId: string }[] }).__spawns ?? [],
  );

/** Reads the project's past sessions again, as the window does when it
    comes back into view, and waits for the reading. */
async function readHistory(page: Page) {
  await page.evaluate(() => {
    (window as unknown as { __historyReads?: string[][] }).__historyReads = [];
    window.dispatchEvent(new Event("blur"));
    window.dispatchEvent(new Event("focus"));
  });
  await expect
    .poll(() =>
      page.evaluate(() => (window as unknown as { __historyReads?: string[][] }).__historyReads?.flat() ?? []),
    )
    .toContain(PROJECT);
}

/** The names the Resume dialog offers, opened from the project's Earlier
    line and closed again. */
async function offered(page: Page): Promise<string[]> {
  await page.getByTestId("earlier-fold").click();
  await expect(page.getByTestId("resume")).toBeVisible();
  const names = await page.getByTestId("resume-row").allInnerTexts();
  await page.getByTestId("resume-close").click();
  await expect(page.getByTestId("resume")).toHaveCount(0);
  return names;
}

// Antigravity CLI lists a conversation in its index as the first prompt
// goes in, a moment before its id reaches the row writing it. Neither then
// nor once the row holds the id is the conversation offered to resume a
// second time beside the row; one the row is not writing is.
test("offers no conversation a running Antigravity row is writing", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["claude-code", "antigravity"],
    transcripts: [{ id: "agy-before", modified: now - 3600, size: 10, title: "Earlier work", agent: "antigravity" }],
  });
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();

  await page.getByTestId("start-agent").click();
  await startWith(page, "Antigravity CLI");
  await expect.poll(() => spawns(page)).toHaveLength(1);
  const [spawned] = await spawns(page);
  expect(spawned.agent).toBe("antigravity");

  await page.evaluate(() => {
    const w = window as unknown as { __transcripts: Past[] };
    w.__transcripts.push({
      id: "agy-own",
      modified: Math.ceil(Date.now() / 1000),
      size: 10,
      title: "The row's own work",
      agent: "antigravity",
    });
  });
  await readHistory(page);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  expect(await offered(page)).toEqual([expect.stringContaining("Earlier work")]);

  await page.evaluate(
    (ptyId) =>
      (
        window as unknown as {
          __identify: (identified: { ptyId: string; sessionId: string; title: string | null }) => void;
        }
      ).__identify({ ptyId, sessionId: "agy-own", title: null }),
    spawned.ptyId,
  );
  await readHistory(page);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  expect(await offered(page)).toEqual([expect.stringContaining("Earlier work")]);
});
