import { expect, test } from "@playwright/test";
import { PROJECT, SESSION_STORE_FILE, installFakeCore } from "./fake";

test("core lineage keeps stale ancestors out of open and past rows beyond the legacy limit", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, { open: [PROJECT], transcripts: [
    { id: "old", title: "Earlier work", modified: now, size: 100 },
    { id: "new", title: "Continued work", modified: now, size: 100 },
    { id: "alone", title: "Independent work", modified: now, size: 100 },
  ] });
  await page.addInitScript(({ project, file }) => {
    localStorage.removeItem("chord.wentOn");
    if (localStorage.getItem(file) !== null) return;
    const continuations = Object.fromEntries([
      ["new", { from: "old", back: null, took: "old" }],
      ...Array.from({ length: 600 }, (_, i) => [`child-${i}`, { from: `parent-${i}`, back: null, took: null }]),
    ]);
    localStorage.setItem(file, JSON.stringify({ version: 1, revision: 1, mine: { [project]: ["old", "new", "alone"] },
      names: { old: "Earlier work", new: "Continued work", alone: "Independent work" }, ownNames: [], placeholderNames: [], tokens: {}, continuations }));
    localStorage.setItem("chord.open", JSON.stringify({ open: ["old", "new", "alone"].map((id) => ({ project, id, agent: "claude-code", startIn: null, model: null })), active: "new" }));
  }, { project: PROJECT, file: SESSION_STORE_FILE });
  await page.goto("/");
  for (let pass = 0; pass < 2; pass++) {
    const fold = page.getByTestId("earlier-fold");
    await expect(fold).toHaveCount(1);
    if (await fold.getAttribute("aria-expanded") !== "true") await fold.click();
    await expect(page.getByTestId("session-row")).toHaveCount(2);
    await expect(page.getByTestId("session-row").filter({ hasText: "Continued work" })).toBeVisible();
    await expect(page.getByTestId("session-row").filter({ hasText: "Earlier work" })).toHaveCount(0);
    await expect(page.getByTestId("session-row").filter({ hasText: "Independent work" })).toBeVisible();
    await expect(page.getByTestId("past-session").filter({ hasText: "Earlier work" })).toHaveCount(0);
    if (pass === 0) await page.reload();
  }
});
