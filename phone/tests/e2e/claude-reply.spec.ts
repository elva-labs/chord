import { expect, test } from "@playwright/test";
import type { IntegratedEventBody } from "../../src/core";
import { relaySnapshot, said } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone, tellEvent } from "./fake";

function command(call: string): IntegratedEventBody[] {
  return [
    { type: "toolStarted", parent: null, call, name: "Bash", kind: "command" },
    { type: "toolFinished", parent: null, call, output: "ok", error: false, changes: [], truncated: false },
  ];
}

for (const source of ["live", "history"]) {
  test(`Claude's mid-turn reply separates folded commands from ${source}`, async ({ page }) => {
    const start: IntegratedEventBody[] = [said("start", "Check it."), { type: "turnStarted", messages: ["start"] }];
    const events: IntegratedEventBody[] = [
      { type: "message", message: "question", text: "Did it build?", state: "taken", images: [], error: null },
      ...command("one"),
      ...command("two"),
      // The Claude reader omits the signature and sends the paired block as text.
      { type: "text", block: "reply#1", text: "Yes, it built.", parent: null, done: true },
      ...command("three"),
      { type: "thinking", block: "other#0", text: "Consider the exit code.", parent: null, done: true },
      { type: "text", block: "final#0", text: "Tests passed.", parent: null, done: true },
      { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null },
    ];
    const live = source === "live";
    const items = (live ? start : [...start, ...events]).map((event, i) => ({ event, at: NOW + i }));
    await installFakePhone(page, {
      sessions: {
        inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")],
        sessions: [session("reply", "Build", { harness: "claude-code", running: live })],
      },
      conversations: { reply: { snapshot: live ? relaySnapshot() : null, history: { cut: false, items } } },
    });
    await page.goto("/");
    await page.locator('[data-testid="session-row"][data-token="reply"]').click();
    await expect(page.getByText("Check it.", { exact: true })).toBeVisible();
    if (live) {
      for (const event of events) {
        if (event.type === "text" && event.block === "reply#1")
          await tellEvent(page, { ...event, type: "thinking", text: "Yes", done: false });
        await tellEvent(page, event);
      }
    }
    const words = page.getByTestId("agent-text");
    await expect(words).toHaveText(["Yes, it built.", "Tests passed."]);
    await expect(page.getByText("Consider the exit code.")).toBeHidden();
    const folds = page.getByTestId("work-line");
    await expect(folds).toHaveCount(2);
    for (const fold of await folds.all()) await expect(fold).toHaveAttribute("aria-expanded", "false");
    const reply = (await words.first().boundingBox())!;
    const before = (await folds.first().boundingBox())!;
    const after = (await folds.last().boundingBox())!;
    expect(before.y + before.height).toBeLessThanOrEqual(reply.y);
    expect(reply.y + reply.height).toBeLessThanOrEqual(after.y);
    expect(after.y + after.height).toBeLessThanOrEqual((await words.last().boundingBox())!.y);
  });
}
