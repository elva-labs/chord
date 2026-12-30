import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, columnsAtRest, foldedWidth, installFakeCore, startNew, openEarlier } from "./fake";

const LONG = "/work/a-very-long-project-name-with-no-room-to-spare";
const head = (page: Page) => page.locator(`[data-row="project:${LONG}"]`);
const pane = (page: Page) => page.locator("section[data-pane='sessions']");

async function open(page: Page, look = "modern", appearance = "light") {
  await installFakeCore(page, { open: [LONG, PROJECT], settings: { ...NO_WORKFLOW, look, appearance } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await expect(head(page)).toHaveClass(/\bon\b/);
}

test("the arrow keeps the session on screen, the name leaves the fold, and bulk folds survive reload", async ({ page }) => {
  await open(page);
  const fold = head(page).getByTestId("project-fold");
  await fold.click({ modifiers: ["Alt"] });
  await expect(page.getByTestId("project-summary")).toHaveCount(2);
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await page.reload();
  await expect(page.getByTestId("project-summary")).toHaveCount(2);
  await fold.click({ modifiers: ["Alt"] });
  await expect(page.getByTestId("project-summary")).toHaveCount(0);
  await head(page).click({ button: "right" });
  await page.getByTestId("project-menu-fold-others").click();
  await expect(page.getByTestId("project-summary")).toHaveCount(1);
  await expect(fold).toHaveAttribute("aria-expanded", "true");
  await head(page).click({ button: "right" });
  await page.getByTestId("project-menu-fold").click();
  await expect(head(page)).toHaveClass(/\bmarked\b/);
  await head(page).getByTestId("project-summary").click();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await fold.click();
  await expect(head(page)).not.toHaveClass(/\bmarked\b/);
  await expect(page.getByTestId("session-row")).toBeVisible();
});

const geometry = (page: Page) => pane(page).locator(".tree [data-row]").evaluateAll(rows =>
  rows.map(row => {
    const { y, height } = row.getBoundingClientRect();
    return [row.getAttribute("data-row"), y, height];
  }),
);

for (const look of ["modern", "terminal"]) {
  for (const platform of ["MacIntel", "Linux x86_64"]) {
    test(`keeps rows still as activity and column width change in ${look} on ${platform}`, async ({ page }) => {
      const mac = platform === "MacIntel";
      const appearance = mac ? "dark" : "light";
      await page.addInitScript(value => Object.defineProperty(Navigator.prototype, "platform", { get: () => value }), platform);
      await open(page, look, appearance);
      const project = head(page);
      const summary = project.getByTestId("project-summary");
      const fold = project.getByTestId("project-fold");
      const event = (kind: string) => page.evaluate(kind => {
        (window as unknown as { __sessionEvent: (event: unknown) => void })
          .__sessionEvent({ sessionId: "session-1", kind });
      }, kind);
      await page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-new-session").click();
      await startNew(page);
      await page.mouse.move(900, 450);
      await expect(page.getByTestId("session-row")).toHaveCount(2);
      await columnsAtRest(page);
      const name = project.locator(".name");
      const initial = (await name.boundingBox())!;
      await fold.click();
      await expect(summary).toHaveAttribute("title", "At rest");
      const before = await geometry(page);
      const dot = summary.locator(".dot");
      const x = (await dot.boundingBox())!.x;
      for (const [kind, title, state] of [
        ["prompt", "1 working", "working"],
        ["permission", "1 asks", "permission"],
        ["stop", "1 done", "unread"],
      ]) {
        await event(kind);
        await expect(summary).toHaveAttribute("title", title);
        await expect(dot).toHaveClass(new RegExp(state));
        await expect(summary).toHaveText(kind === "prompt" ? "" : "1");
        expect((await dot.boundingBox())!.x).toBe(x);
        expect(await geometry(page)).toEqual(before);
      }
      const chord = mac ? "Meta+b" : "Control+b";
      await page.mouse.move(900, 450);
      await page.keyboard.press(chord);
      const width = await foldedWidth(page);
      await expect.poll(async () => (await pane(page).boundingBox())!.width).toBeCloseTo(width, 0);
      await columnsAtRest(page);
      expect(await geometry(page)).toEqual(before);
      const narrow = (await name.boundingBox())!;
      expect([narrow.x, narrow.y]).toEqual([initial.x, initial.y]);
      const mark = (await dot.boundingBox())!;
      expect(mark.x + mark.width).toBeLessThan(narrow.x);
      await expect(fold.locator("svg")).toBeHidden();
      await page.keyboard.press(chord);
      await expect(page.getByTestId("unfold-sessions")).toHaveCount(0);
      await columnsAtRest(page);
      expect(await geometry(page)).toEqual(before);
      await page.keyboard.press(mac ? "Meta+." : "Control+.");
      await expect(project).toHaveClass(/\bmarked\b/);
      await expect(fold).toHaveAttribute("aria-expanded", "false");
      await fold.click();
      await expect(page.getByTestId("session-row")).toHaveCount(2);
    });
  }
}

test("the header clicked from the agent owns the cursor and Inactive shares its arrow column", async ({ page }) => {
  await open(page);
  const other = page.locator(`[data-row="project:${PROJECT}"]`);
  await other.getByTestId("project-fold").click();
  await expect(other).toHaveClass(/cursor/);
  await page.keyboard.press("ArrowRight");
  await expect(other.getByTestId("project-summary")).toHaveCount(0);
  await other.click({ button: "right" });
  await page.getByTestId("project-menu-inactive").click();
  const inactive = page.getByTestId("inactive-fold");
  await expect(inactive).toBeVisible();
  const arrow = head(page).getByTestId("project-fold").locator("svg");
  expect((await inactive.locator("svg").boundingBox())!.x).toBe((await arrow.boundingBox())!.x);
  await head(page).getByTestId("project-fold").click();
  await page.keyboard.press("ArrowDown");
  await expect(inactive).toHaveClass(/cursor/);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(page.locator('[data-row^="idle:"]')).toHaveClass(/cursor/);
  await page.keyboard.press("ArrowLeft");
  await expect(inactive).toHaveClass(/cursor/);
});

test("a recent past session stays green when its project leaves the screen", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT, LONG],
    transcripts: [{ id: "recent", title: "Recent work", modified: Math.floor(Date.now() / 1000), size: 100 }],
  });
  await page.addInitScript(path => localStorage.setItem("chord.mine", JSON.stringify({ [path]: ["recent"] })), PROJECT);
  await page.goto("/");
  await openEarlier(page);
  await expect(page.getByTestId("past-session")).toBeVisible();
  await page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-fold").click();
  const dot = page.getByTestId("project-summary").locator(".dot");
  await expect(dot).toHaveClass(/recent/);
  await head(page).locator(".name").click();
  await expect(head(page)).toHaveClass(/\bon\b/);
  await expect(dot).toHaveClass(/recent/);
});

test("an empty project has a quiet dot", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await page.getByTestId("project-fold").click();
  const mark = page.getByTestId("project-summary");
  await expect(mark).toHaveAttribute("title", "No sessions");
  await expect(mark.locator(".dot")).not.toHaveClass(/stale|recent|live|permission|unread|working/);
});

test("the project menu tooltip follows the fold", async ({ page }) => {
  await open(page);
  const more = head(page).getByTestId("project-more");
  await expect(more).toHaveAttribute("title", /collapse, collapse all others/i);
  await head(page).getByTestId("project-fold").click();
  await expect(more).toHaveAttribute("title", /expand, collapse all others/i);
});

test("the terminal arrow has a full target without shifting the name", async ({ page }) => {
  await open(page, "terminal");
  const fold = head(page).getByTestId("project-fold");
  const box = (await fold.boundingBox())!;
  expect(box.width).toBeGreaterThanOrEqual(18);
  expect((await head(page).locator(".name").boundingBox())!.x - box.x).toBe(12);
  await fold.click({ position: { x: 16, y: 10 } });
  await expect(fold).toHaveAttribute("aria-expanded", "false");
});

for (const look of ["modern", "terminal"]) {
  test(`project tags fit beside short names in ${look}`, async ({ page }) => {
    const accounts = {
      list: { "Client work": { directories: { "claude-code": "~/.claude-work" } } },
      everywhere: "Client work", overrides: {},
    };
    await installFakeCore(page, { open: [PROJECT, LONG], settings: { look, accounts } });
    await page.goto("/");
    const tag = page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-account");
    await expect(tag).toBeVisible();
    for (const closed of [false, true]) {
      if (closed) await head(page).getByTestId("project-fold").click({ modifiers: ["Alt"] });
      expect(await tag.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
      expect(await head(page).getByTestId("project-account").evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
      expect((await head(page).locator(".name").boundingBox())!.width).toBeGreaterThan(24);
    }
  });
}

test("the machine tag fits its open and collapsed project", async ({ page }) => {
  await installFakeCore(page, { open: ["chord://build-node/work/shop"], settings: { look: "terminal" } });
  await page.goto("/");
  const tag = page.getByTestId("project-host");
  await expect(tag).toHaveText("build-node");
  expect(await tag.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.getByTestId("project-fold").click();
  expect(await tag.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
});
