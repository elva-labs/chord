import { expect, test, type Page } from "@playwright/test";
import type { IntegratedEventBody, IntegratedHistory } from "../../src/core";
import { relaySnapshot, said } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone, moveInsets, tellEvent } from "./fake";

/**
 * A conversation of a few thousand parts draws only what is near the view,
 * as a long thread does on the desktop, so opening it costs no more the
 * longer it is, and its top is reached by scrolling up.
 */

const TURNS = 600;

function longHistory(turns = TURNS): IntegratedHistory {
  const items: IntegratedHistory["items"] = [];
  let at = NOW - turns * 60_000;
  const push = (event: IntegratedEventBody) => items.push({ at: (at += 1000), event, ...(event.type === "turnStarted" ? { model: "opus" } : {}) });
  for (let turn = 0; turn < turns; turn += 1) {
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

async function openTurns(page: Page, turns: number) {
  await installFakePhone(page, {
    sessions: { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("long", "Conversation", { harness: "claude-code", running: true })] },
    conversations: { long: { snapshot: relaySnapshot(), history: longHistory(turns) } },
  });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="long"]').click();
  await expect(page.getByText(`Answer ${turns - 1}.`)).toBeInViewport();
}

for (const turns of [12, 200]) {
  test(`a touch scroll holds when text arrives before the movement, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    await tellEvent(page, { type: "turnStarted", messages: [] });
    const thread = page.getByTestId("thread");
    const write = (text: string) => tellEvent(page, { type: "text", block: "live", parent: null, text, done: false });
    await write("Beginning.\n\n");
    await expect(thread.getByText("Beginning.")).toBeInViewport();
    await expect.poll(() => thread.evaluate(el => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThan(2);
    // The browser delivers the touch, lays out more of the reply, then
    // moves the view and tells the page about that scroll.
    await thread.evaluate(el => el.dispatchEvent(new Event("touchmove", { bubbles: true })));
    await write("Between touch and scroll.\n\n");
    await expect(thread).toContainText("Between touch and scroll.");
    const top = await thread.evaluate(el => {
      el.scrollTop -= 300;
      return el.scrollTop;
    });
    await write("More words below.\n\n");
    await expect(page.getByTestId("jump-latest")).toBeVisible();
    await expect.poll(() => thread.evaluate(el => el.scrollTop)).toBeCloseTo(top, 0);
    await page.getByTestId("jump-latest").tap();
    await expect(thread.getByText("More words below.")).toBeInViewport();
  });
}

for (const turns of [8, TURNS]) {
  test(`composer resizing keeps the foot with ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    const field = page.getByTestId("composer-field");
    const foot = async () => {
      await expect.poll(() => page.getByTestId("thread").evaluate(el => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThan(2);
    };
    await foot();
    await tellEvent(page, { type: "turnStarted", messages: [] });
    await page.getByTestId("thread").evaluate(el => {
      el.dispatchEvent(new Event("scroll"));
      el.dispatchEvent(new Event("touchmove", { bubbles: true }));
      el.scrollTop -= 300;
      el.dispatchEvent(new Event("scroll"));
    });
    await tellEvent(page, { type: "text", block: "momentum", parent: null, text: "Writing during the fling", done: false });
    await expect(page.getByTestId("jump-latest")).toBeVisible();
    // The finger leaves, and momentum reaches the foot 1.8 s later.
    await page.getByTestId("thread").evaluate(el => {
      const now = performance.now.bind(performance);
      let later = 0;
      performance.now = () => now() + later;
      el.dispatchEvent(new Event("touchmove", { bubbles: true }));
      for (const left of [200, 100, 0]) {
        later += 600;
        el.scrollTop = el.scrollHeight - el.clientHeight - left;
        el.dispatchEvent(new Event("scroll"));
      }
    });
    await foot();
    await field.fill(Array(7).fill("draft line").join("\n"));
    await expect.poll(async () => {
      const composer = await page.getByTestId("composer").boundingBox();
      return page.locator(".col").evaluate(el => el.getBoundingClientRect().bottom).then(bottom => bottom - composer!.y);
    }).toBeLessThanOrEqual(0);
    await foot();
    for (const keyboard of [320, 360, 0]) {
      await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard });
      await tellEvent(page, { type: "text", block: "live-resize", parent: null, text: "More words while composing.\n".repeat(10), done: false });
      await foot();
    }
    await page.setViewportSize({ width: 412, height: 650 });
    await foot();
    await page.setViewportSize({ width: 412, height: 915 });
    await foot();
    await field.evaluate(el => { el.style.fontSize = "17.25px"; });
    await field.fill(Array(20).fill("draft line").join("\n"));
    await foot();
    await expect.poll(() => field.evaluate(el => {
      const lines = el.getBoundingClientRect().height / parseFloat(getComputedStyle(el).lineHeight);
      return Math.abs(lines - Math.round(lines));
    })).toBeLessThan(0.01);
    await field.press("ControlOrMeta+End");
    await expect.poll(() => field.evaluate(el => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThan(2);
    const middle = await field.evaluate(el => {
      const field = el as HTMLTextAreaElement;
      const line = parseFloat(getComputedStyle(field).lineHeight);
      field.setSelectionRange(10 * "draft line\n".length, 10 * "draft line\n".length);
      field.scrollTop = 8 * line + 3;
      return { top: field.scrollTop, line };
    });
    await page.keyboard.insertText("x");
    await expect.poll(() => field.evaluate(el => el.scrollTop)).toBeCloseTo(middle.top, 0);
    expect(10 * middle.line - middle.top).toBeGreaterThanOrEqual(0);
    expect(11 * middle.line - middle.top).toBeLessThan(await field.evaluate(el => el.clientHeight));
    await field.fill("");
    await foot();
    await tellEvent(page, { type: "questionAsked", request: "resize-question", call: null, parent: null, questions: [{ question: "Continue?", header: "Next", multiple: false, secret: false, other: true, options: [{ label: "Yes", description: "Continue working" }] }] });
    await expect(page.getByTestId("conversation-ask")).toBeVisible();
    await foot();
    await tellEvent(page, { type: "answered", request: "resize-question", choice: "allow", answers: null, message: null });
    await expect(field).toBeVisible();
    await foot();
    const thread = page.getByTestId("thread");
    await thread.evaluate(el => {
      el.dispatchEvent(new Event("scroll"));
      el.dispatchEvent(new Event("touchmove", { bubbles: true }));
      el.scrollTop -= 250;
      el.dispatchEvent(new Event("scroll"));
    });
    const place = await thread.evaluate(el => el.scrollTop);
    for (const keyboard of [320, 360, 0]) {
      await field.fill("one\ntwo\nthree");
      await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard });
      await tellEvent(page, { type: "text", block: "live-below", parent: null, text: "Writing below the reader.\n".repeat(10), done: false });
      await expect.poll(() => thread.evaluate(el => el.scrollTop)).toBeCloseTo(place, 0);
    }
  });
}
