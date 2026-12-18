import { expect, test } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

for (const look of ["modern", "terminal"])
  for (const appearance of ["light", "dark"])
    test(`Codex explains a hold and presents an allowed escalation, ${look} ${appearance}`, async ({ page }) => {
      await installFakeCore(page, {
        open: [PROJECT], agents: ["codex"], integrable: ["codex"],
        settings: { integrated: ["codex"], look, appearance },
      });
      await page.goto("/");
      await page.getByTestId("start-agent").click();
      await startNew(page);
      await page.getByTestId("composer-input").fill("Open an issue");
      await page.keyboard.press("Enter");
      await page.evaluate(() => {
        const f = (window as unknown as { __integrated: {
          startTurn(id: string): void;
          configure(id: string, settings: { mode: string; readsOnly: boolean }): unknown;
          ask(id: string, tool: string, input: unknown): void;
        } }).__integrated;
        f.configure("int-1", { mode: "full-access", readsOnly: true });
        f.startTurn("int-1");
        f.ask("int-1", "commandExecution", { command: "gh issue create --title bug --body details" });
      });
      const mode = page.getByTestId("mode-chip");
      await expect(mode).toContainText("Reads only");
      await expect(mode).toContainText("Full access");
      await expect(mode).toHaveAttribute("title", /Approvals come to you/);
      await mode.click();
      await expect(page.getByTestId("mode-menu")).toContainText("Edits are refused and the sandbox is read only");
      await page.keyboard.press("Escape");
      const dock = page.getByTestId("permission-dock");
      await expect(dock).toBeVisible();
      await expect(dock).toContainText("gh issue create");
      const box = (await dock.boundingBox())!;
      const composer = (await page.getByTestId("composer-input").boundingBox())!;
      expect(box.height).toBeGreaterThan(0);
      expect(box.y + box.height).toBeLessThanOrEqual(composer.y);
      if (process.env.CHORD_SCREENSHOTS)
        await page.screenshot({ path: `${process.env.CHORD_SCREENSHOTS}/permissions-${look}-${appearance}.png` });
      await page.getByTestId("choice-allow").click();
      await expect(dock).toHaveCount(0);
      await expect(mode).toContainText("Full access");
      const held = "Handing over is held: Reviewer has not approved the change. Read the gates tool for what clears the hold; obtain the gate's approval or a user waiver, and commit any work still held.";
      await page.evaluate((message) => {
        const f = (window as unknown as { __integrated: { notice(id: string, text: string, level: string): void } }).__integrated;
        f.notice("int-1", message, "warning");
      }, held);
      await expect(page.getByTestId("thread").getByText(held, { exact: true })).toBeVisible();
      await expect(dock).toHaveCount(0);
    });
