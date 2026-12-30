import { expect, test } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, sessionRowOf, startNew } from "./fake";
import type { FakeIntegrated } from "../fakeIntegrated";

for (const look of ["modern", "terminal"]) {
  for (const appearance of ["light", "dark"]) {
    test(`a turn question stays reachable with Cmd+. after a look in ${look} ${appearance}`, async ({ page }) => {
      await page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" }));
      await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"], look, appearance } });
      await page.goto("/");
      await page.getByTestId("start-agent").click();
      await startNew(page);
      const composer = page.getByTestId("composer-input").filter({ visible: true });
      await composer.fill("Choose a region");
      await page.keyboard.press("Enter");
      const first = sessionRowOf(page, 1);
      await expect(first).toHaveAttribute("title", "Choose a region");
      await page.getByTestId("project-new-session").first().click();
      await startNew(page);
      const second = sessionRowOf(page, 2);
      await expect(second).toBeVisible();
      await page.evaluate(() => {
        const f = (window as unknown as { __integrated: FakeIntegrated }).__integrated;
        f.startTurn("int-1");
        f.emit("int-1", { type: "text", block: "a", parent: null, text: "East or west?", done: true });
        f.emit("int-1", { type: "turnEnded", outcome: "done", needsUser: { id: 7, line: "East or west?" }, error: null, usage: null, durationMs: null, totalCostUsd: null });
      });
      const line = first.getByTestId("session-note");
      await expect(line).toHaveText("East or west?");
      await first.click();
      await expect(first.locator(".dot")).not.toHaveClass(/unread/);
      await expect(line).toBeVisible();
      await second.click();
      await page.evaluate(() => {
        const f = (window as unknown as { __integrated: FakeIntegrated }).__integrated;
        f.send("int-1", crypto.randomUUID(), "Background task finished", [], [], undefined, { kind: "chord" });
        f.startTurn("int-1");
        f.endTurn("int-1");
      });
      await expect(line).toHaveText("East or west?");
      await page.evaluate(() => {
        const f = (window as unknown as { __integrated: FakeIntegrated }).__integrated;
        f.startTurn("int-1", []);
        f.emit("int-1", { type: "turnEnded", outcome: "done", needsUser: { id: 7, line: "Which region?" }, error: null, usage: null, durationMs: null, totalCostUsd: null });
      });
      await expect(line).toHaveText("Which region?");
      await page.keyboard.press("Meta+.");
      await expect(composer).toBeFocused();
      await expect(first.locator("..")).toHaveClass(/\bon\b/);
      await expect(page.getByTestId("question-dock")).toHaveCount(0);
      if (process.env.CHORD_SHOTS) {
        await page.locator("section[data-pane='sessions']").screenshot({ path: `${process.env.CHORD_SHOTS}/${look}-${appearance}.png` });
      }
      await composer.fill("West");
      await page.keyboard.press("Enter");
      await expect(line).toHaveCount(0);
      await expect(first.locator(".dot")).not.toHaveClass(/permission/);
    });
  }
}
