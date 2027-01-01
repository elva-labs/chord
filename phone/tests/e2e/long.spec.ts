import { expect, test, type Page } from "@playwright/test";
import { topWord, wordAt } from "../../../tests/e2e/readingLine";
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

const thread = (page: Page) => page.getByTestId("thread");
const gap = (page: Page) => thread(page).evaluate(el => el.scrollHeight - el.clientHeight - el.scrollTop);
const foot = (page: Page) => expect.poll(() => gap(page)).toBeLessThan(2);

// WebKit has no driver for a swipe. Send Touch objects there and supply
// the scroll separately, as for a fling that outlasts the finger.
async function finger(page: Page, dy: number) {
  const view = thread(page);
  for (const [type, y] of [["touchstart", 300], ["touchmove", 300 + dy]] as const)
    await view.dispatchEvent(type, { touches: [{ identifier: 0, clientX: 180, clientY: y }] });
  await view.dispatchEvent("touchend", { touches: [] });
}

async function drag(page: Page, dx: number, dy: number) {
  const target = dx ? thread(page).locator("pre").last() : thread(page);
  const box = (await target.boundingBox())!;
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  const cdp = await page.context().newCDPSession(page);
  for (const step of [0, 0.3, 0.6, 1]) {
    const point = { x: x + step * dx, y: y + step * dy };
    await cdp.send("Input.dispatchTouchEvent", { type: step ? "touchMove" : "touchStart", touchPoints: [point] });
  }
  // Release without flinging, so the position we measure is the drag's.
  await cdp.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
  await cdp.detach();
}

for (const turns of [12, 200]) {
  test(`turning the phone keeps the line being read, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    const portrait = page.viewportSize()!;
    const landscape = { width: portrait.height, height: portrait.width };
    const view = thread(page);
    const rotate = async (size: typeof portrait) => {
      await page.setViewportSize(size);
      await expect.poll(() => view.evaluate(el => el.clientWidth > el.clientHeight)).toBe(size === landscape);
    };
    for (const size of [landscape, portrait]) {
      await rotate(size);
      await foot(page);
    }
    const text = Array.from({ length: 600 }, (_, n) => `w${turns}x${n}`).join(" ");
    await tellEvent(page, { type: "text", block: "long", parent: null, text, done: true });
    await expect(view).toContainText(`w${turns}x599`);
    await foot(page);
    await finger(page, 180);
    await view.evaluate(el => {
      el.scrollTop -= 900;
      el.dispatchEvent(new Event("scroll"));
    });
    await expect.poll(() => gap(page)).toBeGreaterThan(890);
    const read = await topWord(page);
    for (const size of [landscape, portrait]) {
      await rotate(size);
      await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
    }
  });

  test(`a touch scroll holds through a streaming reply, ${turns} turns`, async ({ page, browserName }) => {
    await openTurns(page, turns);
    await tellEvent(page, { type: "turnStarted", messages: [] });
    const view = thread(page);
    const write = (text: string) => tellEvent(page, { type: "text", block: "live", parent: null, text, done: false });
    await write("Beginning.\n\n");
    await expect(view.getByText("Beginning.")).toBeInViewport();
    await foot(page);
    const start = await view.evaluate((el, webkit) => {
      el.addEventListener("touchmove", () => {
        const tell = (window as unknown as { __TELL_EVENT__: (e: IntegratedEventBody) => void }).__TELL_EVENT__;
        tell({ type: "text", block: "live", parent: null, text: "Between touch and scroll.\n\n", done: false });
        if (webkit) requestAnimationFrame(() => requestAnimationFrame(() => { el.scrollTop -= 180; }));
      }, { once: true });
      return el.scrollTop;
    }, browserName === "webkit");
    if (browserName === "chromium") await drag(page, 0, 180);
    else await finger(page, 180);
    await expect(view).toContainText("Between touch and scroll.");
    await expect.poll(() => view.evaluate(el => el.scrollTop)).toBeLessThanOrEqual(start - 150);
    const top = await view.evaluate(el => el.scrollTop);
    await write("More words below.\n\n");
    await expect(page.getByTestId("jump-latest")).toBeVisible();
    await expect.poll(() => view.evaluate(el => el.scrollTop)).toBeCloseTo(top, 0);
    await page.getByTestId("jump-latest").tap();
    await expect(view.getByText("More words below.")).toBeInViewport();
  });
}

test("a small downward layout shift cannot end an upward touch scroll", async ({ page }) => {
  await openTurns(page, 12);
  await foot(page);
  const view = thread(page);
  const top = await view.evaluate(el => {
    // Keep both movements in the same task as the gesture. The reply
    // grows by 34 px and shifts the view down 8 px before the drag lands.
    for (const [type, clientY] of [["touchstart", 300], ["touchmove", 354]] as const) {
      el.dispatchEvent(Object.assign(new Event(type, { bubbles: true }), { touches: [{ clientX: 180, clientY }] }));
    }
    el.style.paddingBottom = `${parseFloat(getComputedStyle(el).paddingBottom) + 34}px`;
    el.scrollTop += 8;
    el.dispatchEvent(new Event("scroll"));
    el.scrollTop -= 39;
    el.dispatchEvent(new Event("scroll"));
    return el.scrollTop;
  });
  await view.dispatchEvent("touchend", { touches: [] });
  await tellEvent(page, { type: "text", block: "live", parent: null, text: "More words below.", done: false });
  await expect(page.getByTestId("jump-latest")).toBeVisible();
  await expect.poll(() => view.evaluate(el => el.scrollTop)).toBeCloseTo(top, 0);
});

test("a sideways drag, a pinch and a trembling press keep following", async ({ page, browserName }) => {
  await openTurns(page, 12);
  const write = (block: string, text: string) => tellEvent(page, { type: "text", block, parent: null, text, done: true });
  await write("code", "```rust\n" + "wide code ".repeat(30) + "\n```");
  const code = thread(page).locator("pre").last();
  await expect(code).toBeInViewport();
  await foot(page);
  if (browserName === "chromium") {
    await drag(page, -90, 3);
    await expect.poll(() => code.evaluate(el => el.scrollLeft)).toBeGreaterThan(0);
  } else {
    await code.dispatchEvent("touchstart", { touches: [{ identifier: 0, clientX: 180, clientY: 300 }] });
    await code.dispatchEvent("touchmove", { touches: [{ identifier: 0, clientX: 90, clientY: 303 }] });
    await code.dispatchEvent("touchend", { touches: [] });
  }
  // A little vertical drift during either gesture is not a scroll up.
  await thread(page).evaluate(el => { el.scrollTop -= 3; });
  await write("after-code", "After the code.");
  await foot(page);
  const points = (gap: number) => [300 - gap, 300 + gap].map((clientY, identifier) => ({ identifier, clientX: 180, clientY }));
  await thread(page).dispatchEvent("touchstart", { touches: points(20) });
  await thread(page).dispatchEvent("touchmove", { touches: points(5) });
  await thread(page).dispatchEvent("touchend", { touches: [] });
  await thread(page).evaluate(el => { el.scrollTop -= 3; });
  await write("after-pinch", "After the pinch.");
  await foot(page);
  await finger(page, 1);
  await write("more", "More words below.");
  await expect(thread(page).getByText("More words below.")).toBeInViewport();
  await foot(page);
});

test("the last line stays over the keyboard after a small fold opens", async ({ page }) => {
  await openTurns(page, 12);
  await tellEvent(page, { type: "text", block: "fold", parent: null, text: "<details><summary>Fold</summary>\n\none line\n\n</details>\n\nThe last line.", done: true });
  await foot(page);
  await thread(page).locator("summary").last().tap();
  await expect(thread(page).getByText("one line", { exact: true })).toBeVisible();
  const before = (await thread(page).boundingBox())!.height;
  await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard: 340 });
  await expect.poll(async () => (await thread(page).boundingBox())!.height).toBeLessThan(before - 250);
  await expect(thread(page).getByText("The last line.")).toBeInViewport();
  await foot(page);
});

for (const turns of [8, TURNS]) {
  test(`composer resizing keeps the foot with ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    const field = page.getByTestId("composer-field");
    await foot(page);
    await tellEvent(page, { type: "turnStarted", messages: [] });
    await finger(page, 100);
    await page.getByTestId("thread").evaluate(el => {
      el.scrollTop -= 300;
      el.dispatchEvent(new Event("scroll"));
    });
    await tellEvent(page, { type: "text", block: "momentum", parent: null, text: "Writing during the fling", done: false });
    await expect(page.getByTestId("jump-latest")).toBeVisible();
    // The finger leaves, and momentum reaches the foot 1.8 s later.
    await finger(page, -100);
    await page.getByTestId("thread").evaluate(el => {
      const now = performance.now.bind(performance);
      let later = 0;
      performance.now = () => now() + later;
      for (const left of [200, 100, 0]) {
        later += 600;
        el.scrollTop = el.scrollHeight - el.clientHeight - left;
        el.dispatchEvent(new Event("scroll"));
      }
    });
    await foot(page);
    await field.fill(Array(7).fill("draft line").join("\n"));
    await expect.poll(async () => {
      const composer = await page.getByTestId("composer").boundingBox();
      return page.locator(".col").evaluate(el => el.getBoundingClientRect().bottom).then(bottom => bottom - composer!.y);
    }).toBeLessThanOrEqual(0);
    await foot(page);
    for (const keyboard of [320, 360, 0]) {
      await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard });
      await tellEvent(page, { type: "text", block: "live-resize", parent: null, text: "More words while composing.\n".repeat(10), done: false });
      await foot(page);
    }
    await page.setViewportSize({ width: 412, height: 650 });
    await foot(page);
    await page.setViewportSize({ width: 412, height: 915 });
    await foot(page);
    await field.evaluate(el => { el.style.fontSize = "17.25px"; });
    await field.fill(Array(20).fill("draft line").join("\n"));
    await foot(page);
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
    await foot(page);
    await tellEvent(page, { type: "questionAsked", request: "resize-question", call: null, parent: null, questions: [{ question: "Continue?", header: "Next", multiple: false, secret: false, other: true, options: [{ label: "Yes", description: "Continue working" }] }] });
    await expect(page.getByTestId("conversation-ask")).toBeVisible();
    await foot(page);
    await tellEvent(page, { type: "answered", request: "resize-question", choice: "allow", answers: null, message: null });
    await expect(field).toBeVisible();
    await foot(page);
    const thread = page.getByTestId("thread");
    await finger(page, 100);
    await thread.evaluate(el => {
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
