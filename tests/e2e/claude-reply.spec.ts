import { expect, test } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

for (const look of ["modern", "terminal"]) {
  test(`Claude's reply to a mid-turn message stays above the folded work in ${look}`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], keepIntegrated: true, settings: { integrated: ["claude-code"], look } });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await page.evaluate(`(() => {
      const f = window.__integrated;
      const h = "int-1";
      f.send(h, crypto.randomUUID(), "Check the build.");
      f.startTurn(h);
      f.tool(h, "Bash", { command: "npm run build" }, "ok", { kind: "command" });
      const message = crypto.randomUUID();
      f.send(h, message, "Did it build?");
      f.emit(h, { type: "message", message, state: "taken", text: "Did it build?", images: [], error: null });
      f.tool(h, "Bash", { command: "ls" }, "ok", { kind: "command" });
      f.tool(h, "Bash", { command: "ls dist" }, "ok", { kind: "command" });
      f.emit(h, { type: "thinking", block: "reply#1", parent: null, text: "Yes,", done: false });
      f.emit(h, { type: "text", block: "reply#1", parent: null, text: "Yes, the build passed. I will check the tests.", done: true });
      f.tool(h, "Bash", { command: "npm test" }, "ok", { kind: "command" });
    })()`);
    const run = page.getByTestId("agent-run").last();
    const words = run.getByTestId("agent-text");
    await expect(words).toHaveText("Yes, the build passed. I will check the tests.");
    await page.evaluate(`(() => {
      const f = window.__integrated;
      f.think("int-1", "Consider the exit code.");
      f.emit("int-1", { type: "text", block: "final", parent: null, text: "All tests passed.", done: true });
      f.endTurn("int-1");
    })()`);
    for (const source of ["live", "history"]) {
      if (source === "history") await page.reload();
      await expect(words).toHaveText(["Yes, the build passed. I will check the tests.", "All tests passed."]);
      const work = run.getByTestId("work-line");
      await expect(work).toHaveCount(2);
      await expect(work.first()).toContainText("2 commands");
      await expect(work.last()).toContainText("1 command");
      for (const fold of await work.all()) await expect(fold).toHaveAttribute("aria-expanded", "false");
      await expect(run.getByText("Consider the exit code.")).toBeHidden();
      const before = (await work.first().boundingBox())!;
      const reply = (await words.first().boundingBox())!;
      const after = (await work.last().boundingBox())!;
      expect(before.y + before.height).toBeLessThanOrEqual(reply.y);
      expect(reply.y + reply.height).toBeLessThanOrEqual(after.y);
      expect(after.y + after.height).toBeLessThanOrEqual((await words.last().boundingBox())!.y);
      if (process.env.CHORD_REPLY_SHOTS && source === "live") {
        for (const colorScheme of ["light", "dark"] as const) {
          await page.emulateMedia({ colorScheme });
          await run.screenshot({path: process.env.CHORD_REPLY_SHOTS + "/" + look + colorScheme + ".png"});
        }
      }
    }
  });
}
