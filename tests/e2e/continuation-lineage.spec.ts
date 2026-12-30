import { expect, test } from "@playwright/test";
import { PROJECT, SESSION_STORE_FILE, installFakeCore } from "./fake";

test("saved ancestors remain visible beyond the legacy limit", async ({ page }) => {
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
    await expect(page.getByTestId("session-row")).toHaveCount(2);
    await expect(page.getByTestId("session-row").filter({ hasText: "Continued work" })).toBeVisible();
    await expect(page.getByTestId("session-row").filter({ hasText: "Earlier work" })).toHaveCount(0);
    await expect(page.getByTestId("session-row").filter({ hasText: "Independent work" })).toBeVisible();
    if (pass === 0) await page.reload();
  }
});

test("Media recovers presentations across a broken chain and keeps them after restart", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], transcripts: [
    { id: "current", title: "Current", modified: Math.floor(Date.now() / 1000), size: 100 },
  ] });
  await page.addInitScript(({ project, file }) => {
    if (localStorage.getItem(file) !== null) {
      localStorage.removeItem("fake.usageTokens");
      return;
    }
    localStorage.setItem(file, JSON.stringify({
      version: 1, revision: 1, mine: { [project]: ["current"] }, names: { current: "Current" },
      ownNames: [], placeholderNames: [], tokens: { current: { token: "stable", project } },
    }));
    localStorage.setItem("chord.open", JSON.stringify({
      open: [{ project, id: "current", agent: "claude-code", startIn: null, model: null }], active: "current",
    }));
    localStorage.setItem("fake.usageTokens", JSON.stringify({ first: "stable" }));
    localStorage.setItem("chord.media", JSON.stringify(["first", "unrelated", "current"].map((id) => ({
      id, owner: id, project, files: [project + "/" + id + ".png"], caption: id + " mockup", at: 1,
    }))));
  }, { project: PROJECT, file: SESSION_STORE_FILE });
  await page.goto("/");
  for (let pass = 0; pass < 2; pass++) {
    const fold = page.getByTestId("media-fold");
    await expect(fold).toContainText("Media (2)");
    if (await fold.getAttribute("aria-expanded") === "false") await fold.click();
    await expect(page.getByText("first mockup", { exact: true })).toBeVisible();
    await expect(page.getByText("unrelated mockup", { exact: true })).toHaveCount(0);
    if (pass === 0) await page.reload();
  }
});

test("a session with a wrong and a missing link is one row, also after an end without warning", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  const ids = ["first", "second", "third", "fourth"];
  await installFakeCore(page, { open: [PROJECT], transcripts: [
    ...ids.map((id, at) => ({ id, title: `Checkout ${id}`, modified: now - 100 + at, size: 100 })),
    { id: "alone", title: "Independent work", modified: now, size: 100 },
  ] });
  await page.addInitScript(({ project, file, ids, now }) => {
    if (localStorage.getItem(file) !== null) return;
    const after = (from: string) => ({ from, back: null, took: from });
    localStorage.setItem(file, JSON.stringify({ version: 1, revision: 1, mine: { [project]: [...ids, "alone"] },
      names: { ...Object.fromEntries(ids.map((id) => [id, `Checkout ${id}`])), alone: "Independent work" }, ownNames: [], placeholderNames: [],
      tokens: Object.fromEntries(ids.map((id) => [id, { token: "checkout", project }])),
      continuations: { second: after("first"), third: after("first") } }));
    localStorage.setItem("chord.open", JSON.stringify({ version: "1.0.0-beta.49", active: null,
      open: [{ project, id: "first", agent: "claude-code", startIn: null, model: null, active: (now - 100) * 1000 }] }));
  }, { project: PROJECT, file: SESSION_STORE_FILE, ids, now });
  await page.goto("/");
  for (let pass = 0; pass < 2; pass++) {
    await expect(page.getByTestId("session-row").filter({ hasText: "Checkout fourth" })).toBeVisible();
    await expect(page.getByTestId("session-row").filter({ hasText: "Checkout" })).toHaveCount(1);
    await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
    if (pass === 0) await page.reload();
  }
});
