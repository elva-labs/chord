import { expect, test } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

for (const look of ["modern", "terminal"]) {
  test(`Claude's reply to a mid-turn message stays above the folded work in ${look}`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], look } });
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
      f.think(h, "");
      f.think(h, "Yes, the build passed. I will check the tests.");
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
    await expect(words).toHaveText(["Yes, the build passed. I will check the tests.", "All tests passed."]);
    const work = run.getByTestId("work-line");
    await expect(work).toHaveAttribute("aria-expanded", "false");
    await expect(run.getByText("Consider the exit code.")).toBeHidden();
    const line = (await work.boundingBox())!;
    const reply = (await words.first().boundingBox())!;
    expect(reply.y + reply.height).toBeLessThanOrEqual(line.y);
    expect(line.y + line.height).toBeLessThanOrEqual((await words.last().boundingBox())!.y);
  });
}
