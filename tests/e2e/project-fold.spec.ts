import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, columnsAtRest, foldedWidth, installFakeCore, startNew } from "./fake";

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

test("the arrow keeps the session on screen, the name opens, and bulk folds survive reload", async ({ page }) => {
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
  await head(page).getByTestId("project-summary").click();
  await expect(fold).toHaveAttribute("aria-expanded", "true");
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
      await expect(page.getByTestId("project-head").first()).toHaveAttribute("data-row", `project:${PROJECT}`);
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
      await expect(fold).toHaveAttribute("aria-expanded", "true");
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
