import { expect, test } from "@playwright/test";
import type { IntegratedEventBody, IntegratedHistory } from "../../src/core";
import { relaySnapshot, said } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone } from "./fake";

/**
 * A conversation of a few thousand parts draws only what is near the view,
 * as a long thread does on the desktop, so opening it costs no more the
 * longer it is, and its top is reached by scrolling up.
 */

const TURNS = 600;

function longHistory(): IntegratedHistory {
  const items: IntegratedHistory["items"] = [];
  let at = NOW - TURNS * 60_000;
  const push = (event: IntegratedEventBody) => items.push({ at: (at += 1000), event, ...(event.type === "turnStarted" ? { model: "opus" } : {}) });
  for (let turn = 0; turn < TURNS; turn += 1) {
    push(said(`m${turn}`, `Question ${turn}: what does the relay do with frame ${turn}?`));
    push({ type: "turnStarted", messages: [`m${turn}`] });
    push({ type: "text", block: `a${turn}`, parent: null, text: `Looking at frame ${turn} in \`relay/frames.rs\`.`, done: true });
    for (const n of [0, 1]) {
      const call = `c${turn}-${n}`;
      push({ type: "toolStarted", call, parent: null, name: "Bash", kind: "command" });
      push({ type: "toolInput", call, parent: null, delta: null, input: { command: `cargo test frame_${turn}_${n}` }, truncated: false });
      push({ type: "toolFinished", call, parent: null, output: "ok", error: false, truncated: false, changes: [] });
    }
    push({ type: "text", block: `b${turn}`, parent: null, text: `Frame ${turn} is kept until the reader catches up, then dropped. **Answer ${turn}.**`, done: true });
    push({ type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 20_000, usage: null });
  }
  return { items, cut: false };
}

test("a conversation of a few thousand parts draws only what is near the view", async ({ page }) => {
  const history = longHistory();
  await page.clock.install({ time: NOW });
  await installFakePhone(page, {
    sessions: {
      inAccount: true,
      relay: { state: "connected" },
      machines: [machine(STUDIO, "studio")],
      sessions: [session("long", "A long conversation", { harness: "claude-code" })],
    },
    conversations: { long: { snapshot: relaySnapshot(false), history } },
  });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="long"]').click();
  await expect(page.getByText(`Answer ${TURNS - 1}.`)).toBeVisible();

  const drawn = () => page.locator("[data-row]").count();
  expect(await drawn()).toBeLessThan(120);

  // Scrolling up reaches the start of the conversation.
  await page.evaluate(async () => {
    const thread = document.querySelector<HTMLElement>(".thread")!;
    for (let step = 0; step < 400 && thread.scrollTop > 0; step += 1) {
      thread.scrollTop = 0;
      await new Promise((done) => requestAnimationFrame(done));
    }
  });
  await expect(page.getByText("Question 0: what does the relay do with frame 0?")).toBeVisible();
  expect(await drawn()).toBeLessThan(120);
});
