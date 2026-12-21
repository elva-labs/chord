import { expect, test } from "@playwright/test";
import { installFakePhone } from "./fake";
import { NOW, STUDIO, machine, session } from "../lists";

test("a tool split between pages shows its completed result", async ({ page }) => {
  await installFakePhone(page, { sessions: { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("split", "A split tool", { harness: "claude-code", running: false })] }, conversations: { split: { snapshot: null, partItems: 4, history: { cut: false, items: [
    { at: NOW, event: { type: "message", message: "m", state: "sent", error: null, text: "Run the command", images: [] } },
    { at: NOW, event: { type: "turnStarted", messages: ["m"] } },
    { at: NOW, event: { type: "toolStarted", call: "c", parent: null, name: "Bash", kind: "command" } },
    { at: NOW, event: { type: "toolInput", call: "c", parent: null, delta: null, input: { command: "ls" }, truncated: false } },
    { at: NOW, event: { type: "toolFinished", call: "c", parent: null, output: "The split command completed.", error: false, truncated: false, changes: [] } },
    { at: NOW, event: { type: "text", block: "b", parent: null, text: "The command is done. ".repeat(300), done: true } },
    { at: NOW, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } },
  ] } } } });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="split"]').click();
  const thread = page.getByTestId("thread");
  await thread.evaluate((el) => { el.dispatchEvent(new WheelEvent("wheel")); el.scrollTop = 0; });
  await expect(page.getByText("Run the command", { exact: true })).toBeVisible();
  for (const fold of await page.getByTestId("work-line").all()) await fold.click();
  await page.getByTestId("step-row").first().click();
  await expect(page.getByTestId("step-detail").filter({ hasText: "The split command completed." })).toBeVisible();
});
