import { expect, test, type Page } from "@playwright/test";
import { topWord, wordAt } from "./readingLine";
import { NO_WORKFLOW, PROJECT, columnsAtRest, installFakeCore, openEarlier, startNew } from "./fake";

// What the size of the conversations' text does to what is on screen: the
// reader's place stays, and every answer of a card can still be reached.

const LARGER = "ControlOrMeta+=";
const SMALLER = "ControlOrMeta+-";

const agent = (page: Page, script: string) => page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
const thread = (page: Page) => page.locator("[data-testid='thread']:visible");
const fromFoot = (page: Page) => thread(page).evaluate((node) => node.scrollHeight - node.scrollTop - node.clientHeight);
const scale = (page: Page) => page.evaluate(() => document.documentElement.style.getPropertyValue("--text-scale") || "1");

/** Presses a size key and waits until the page is drawn at the new size. */
async function step(page: Page, key: string, to: string) {
  await page.keyboard.press(key);
  await expect.poll(() => scale(page)).toBe(to);
  await drawn(page);
}

const drawn = (page: Page) =>
  page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));

const PAST = "past-sized";

/** A conversation of `turns` turns, whose replies run over many lines with
    code among their words. */
async function openTurns(page: Page, turns: number, wordsPerTurn = 150) {
  const now = Date.now();
  const items: unknown[] = [];
  let at = now - turns * 60_000 - 3_600_000;
  for (let turn = 1; turn <= turns; turn++) {
    const words = Array.from({ length: wordsPerTurn }, (_, n) => (n % 23 === 22 ? `\`w${turn}x${n}\`` : `w${turn}x${n}`));
    const text = `${words.slice(0, 100).join(" ")}\n\n${words.slice(100).join(" ")}`;
    items.push({ at, event: { type: "message", message: `m-${turn}`, state: "sent", error: null, text: `Question ${turn}`, images: [] } });
    items.push({ at, event: { type: "turnStarted", messages: [`m-${turn}`] } });
    items.push({ at, event: { type: "text", block: `b-${turn}`, parent: null, text, done: true } });
    items.push({ at, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1000, usage: null } });
    at += 60_000;
  }
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { ...NO_WORKFLOW, integrated: ["claude-code"] },
    transcripts: [{ id: PAST, modified: Math.floor(now / 1000) - 60, size: 100, title: "Question 1" }],
  });
  await page.addInitScript(
    ({ project, past }) => localStorage.setItem("chord.mine", JSON.stringify({ [project]: [past] })),
    { project: PROJECT, past: PAST },
  );
  await page.goto("/");
  await agent(page, `f.transcript("${PAST}", ${JSON.stringify(items)});`);
  await openEarlier(page);
  await page.getByTestId("past-session").click();
  await expect(page.getByTestId("agent-text").last()).toContainText(`w${turns}x0 `);
  await expect.poll(() => fromFoot(page)).toBeLessThan(2);
}

/** Scrolls up from the foot by the wheel, and waits until it is there. */
async function scrollUp(page: Page, by: number) {
  await thread(page).hover();
  await page.mouse.wheel(0, -by);
  await expect.poll(() => fromFoot(page)).toBeGreaterThan(by - 60);
  await drawn(page);
  // On to where the line at the top is one of a reply.
  await expect
    .poll(async () => {
      const { at } = await topWord(page);
      if (at > 3) await page.mouse.wheel(0, -80);
      await drawn(page);
      return at;
    })
    .toBeLessThanOrEqual(3);
  await drawn(page);
}

for (const turns of [12, 200]) {
  test(`a wheel up holds through a streaming reply, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    await agent(page, `
      f.startTurn("int-1");
      f.emit("int-1", { type: "text", block: "burst", parent: null, text: "Beginning.\\n\\n", done: false });
    `);
    await expect(thread(page).getByText("Beginning.")).toBeInViewport();
    await expect.poll(() => fromFoot(page)).toBeLessThan(2);
    await thread(page).hover();
    const start = await thread(page).evaluate(node => node.scrollTop);
    // Start the burst on the wheel itself, before the browser reports
    // the movement. Keep writing as it lands.
    await agent(page, `
      const view = document.querySelector('[data-testid="thread"]');
      view.addEventListener("wheel", () => {
        let n = 0;
        function write() {
          f.emit("int-1", { type: "text", block: "burst", parent: null, text: "Line " + ++n + "\\n\\n", done: false });
          if (n < 20) requestAnimationFrame(write);
          else view.dataset.written = "yes";
        }
        write();
      }, { once: true });
    `);
    await page.mouse.wheel(0, -1500);
    await expect(thread(page)).toHaveAttribute("data-written", "yes");
    await expect.poll(() => thread(page).evaluate(node => node.scrollTop)).toBeLessThanOrEqual(start - 1499);
    await expect(page.getByTestId("jump-latest")).toBeVisible();
    const read = await topWord(page);
    await agent(page, `f.endTurn("int-1"); f.turn("int-1", "Another reply");`);
    await drawn(page);
    await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
  });

  for (const input of ["PageUp", "scrollbar", "small wheel"]) {
    test(`${input} leaves the foot while text arrives, ${turns} turns`, async ({ page }) => {
      await openTurns(page, turns);
      const view = thread(page);
      await view.focus();
      const start = await view.evaluate(node => node.scrollTop);
      const write = () => agent(page, `f.turn("int-1", "Another reply below.");`);
      if (input === "scrollbar") {
        await view.evaluate(node => {
          const edge = node.getBoundingClientRect();
          node.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: edge.right - 4, clientY: edge.bottom - 20 }));
        });
        await write();
        await drawn(page);
        await view.evaluate(node => {
          // A long drag can end before the browser reports its movement.
          const now = performance.now();
          performance.now = () => now + 2000;
          node.scrollTop -= 300;
          window.dispatchEvent(new PointerEvent("pointerup"));
        });
      } else if (input === "PageUp") {
        await page.keyboard.press("PageUp");
      } else {
        await view.hover();
        await page.mouse.wheel(0, -8);
      }
      await expect.poll(() => view.evaluate(node => node.scrollTop)).toBeLessThan(start - 4);
      await write();
      await expect(page.getByTestId("jump-latest")).toBeVisible();
      await expect.poll(() => view.evaluate(node => node.scrollTop)).toBeLessThan(start - 4);
    });
  }

  test(`the line read stays through window and pane width changes, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns, 450);
    const resize = async (width: number) => {
      await page.setViewportSize({ width, height: 900 });
      await columnsAtRest(page);
    };
    for (const width of [900, 1440]) {
      await resize(width);
      await reaches(page);
    }
    await scrollUp(page, 1500);
    const read = await topWord(page);
    const holds = async (width: number) => {
      await resize(width);
      await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at), `at ${width}px`).toBeLessThan(3);
    };
    // A single jump, then small steps and both side panes folding.
    await holds(900);
    await holds(1440);
    const steps = [1420, 1400, 1380, 1360, 960, 900, 880, 640, 600];
    for (const width of [...steps, 560, ...steps.reverse(), 1440]) await holds(width);

    await page.getByTestId("file-tree").getByRole("treeitem", { name: /^lib\.rs,/ }).click();
    await expect(page.getByTestId("viewer")).toBeInViewport();
    await holds(1200);
    await resize(900);
    await expect(page.getByTestId("thread")).toBeHidden();
    await holds(1200);
    await holds(1440);
  });

  test(`the same line returns after hiding the agent beside the editor, ${turns} turns`, async ({ page }) => {
    // At the editor's width the place being read lies beyond the entire
    // height of the wider thread.
    await openTurns(page, turns, 450);
    await scrollUp(page, 1500);
    const read = await topWord(page);
    await page.getByTestId("mode-editor").click();
    await columnsAtRest(page);
    await page.getByTestId("toggle-right").click();
    await columnsAtRest(page);
    await expect(page.getByTestId("thread")).toBeHidden();
    await page.getByTestId("toggle-right").click();
    await columnsAtRest(page);
    await expect(thread(page)).toBeVisible();
    await page.getByTestId("mode-agent").click();
    await columnsAtRest(page);
    await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
  });
}

async function reply(page: Page, text = "One.\n\nTwo.\n\nMore words below.") {
  await agent(page, `f.turn("int-1", ${JSON.stringify(text)});`);
  await expect(thread(page).getByTestId("agent-text").last()).toBeVisible();
  await drawn(page);
}

const reaches = (page: Page) => expect.poll(() => fromFoot(page)).toBeLessThan(2);

test("a sideways wheel over code or a table keeps following", async ({ page }) => {
  await openTurns(page, 1, 450);
  await reply(page, "```rust\n" + "wide code ".repeat(60) + "\n```\n\n| a | b |\n|---|---|\n| " + "cell".repeat(80) + " | b |");
  for (const selector of ["pre", "table"]) {
    const wide = thread(page).locator(selector).last();
    await wide.hover({ position: { x: 100, y: 10 } });
    await page.mouse.wheel(40, -1);
    await expect.poll(() => wide.evaluate(node => node.scrollLeft)).toBeGreaterThan(0);
    await reply(page);
    await reaches(page);
  }
});

test("zoom and sideways gestures leave the thread following through vertical drift", async ({ page }) => {
  await openTurns(page, 12);
  for (const gesture of [{ ctrlKey: true }, { deltaX: 40 }]) {
    await thread(page).evaluate((node, gesture) => {
      node.dispatchEvent(new WheelEvent("wheel", { ...gesture, deltaY: -3 }));
      node.scrollTop -= 3;
    }, gesture);
    await reply(page);
    await reaches(page);
  }
});

test("an upward input holds the view briefly and follows again when nothing moves", async ({ page }) => {
  await openTurns(page, 12);
  const start = await thread(page).evaluate(node => node.scrollTop);
  await agent(page, `
    const view = document.querySelector('[data-testid="thread"]');
    const wheel = new WheelEvent("wheel", { deltaY: -10, cancelable: true });
    wheel.preventDefault();
    view.dispatchEvent(wheel);
    f.turn("int-1", "A reply before any movement.");
    requestAnimationFrame(() => requestAnimationFrame(() => { view.dataset.top = String(view.scrollTop); }));
  `);
  await expect(thread(page)).toHaveAttribute("data-top", String(start));
  await expect(thread(page).getByText("A reply before any movement.")).toBeInViewport();
  await reaches(page);
});

test("a downward wheel at a clamped foot follows without moving", async ({ page }) => {
  await openTurns(page, 12);
  const view = thread(page);
  await view.evaluate(node => { node.style.paddingBottom = "400px"; node.scrollTop = node.scrollHeight; });
  await view.hover();
  await page.mouse.wheel(0, -200);
  await expect.poll(() => fromFoot(page)).toBeGreaterThan(150);
  await view.evaluate(node => { node.style.paddingBottom = ""; });
  await reaches(page);
  await view.dispatchEvent("wheel", { deltaY: 100 });
  await reply(page);
  await reaches(page);
});

test("a downward scroll follows within 32 px, even if a reply beats the scroll event", async ({ page }) => {
  await openTurns(page, 12);
  const view = thread(page);
  await view.hover();
  await page.mouse.wheel(0, -200);
  await expect.poll(() => fromFoot(page)).toBe(200);
  await page.mouse.wheel(0, 160);
  await expect.poll(() => fromFoot(page)).toBe(40);
  await page.mouse.wheel(0, 35);
  await reaches(page);
  // Both movements and the extra content arrive in one task. The
  // browser only delivers the scroll event for their combined result.
  await view.evaluate(node => {
    for (const deltaY of [-200, 168]) {
      const wheel = new WheelEvent("wheel", { deltaY, cancelable: true });
      wheel.preventDefault();
      node.dispatchEvent(wheel);
      node.scrollTop += deltaY;
    }
    const more = document.createElement("div");
    more.style.height = "300px";
    node.querySelector(".col")!.appendChild(more);
  });
  await reaches(page);
  await reply(page);
  await reaches(page);
});

test("letting go of a stationary scrollbar catches up with replies", async ({ page }) => {
  await openTurns(page, 200);
  const view = thread(page);
  const top = await view.evaluate(node => {
    const edge = node.getBoundingClientRect();
    node.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: edge.right - 4, clientY: edge.bottom - 20 }));
    return node.scrollTop;
  });
  await reply(page);
  expect(await view.evaluate(node => node.scrollTop)).toBe(top);
  expect(await fromFoot(page)).toBeGreaterThan(50);
  await view.dispatchEvent("pointerup");
  await reaches(page);
});

test("the last line stays over a growing composer after a fold opens", async ({ page }) => {
  await openTurns(page, 200);
  await reply(page, "<details><summary>Fold</summary>\n\n</details>\n\nLast line.");
  await reaches(page);
  await thread(page).locator("summary").last().click();
  await expect(thread(page).locator("details[open]")).toHaveCount(1);
  await reaches(page);
  await page.getByTestId("composer-input").last().focus();
  for (let n = 0; n < 8; n++) await page.keyboard.press("Shift+Enter");
  await expect(thread(page).getByText("Last line.")).toBeInViewport();
  await reaches(page);
});

test("Page Up holds a reply until the key moves the view, then offers Latest", async ({ page }) => {
  await page.clock.install();
  await page.clock.pauseAt(new Date(Date.now() + 60_000));
  await openTurns(page, 12);
  const view = thread(page);
  await view.focus();
  const top = await view.evaluate(node => node.scrollTop);
  // On a slow page the key's movement can come after both the frames
  // reserved for a wheel and the entire interval for its momentum.
  await agent(page, `
    const view = document.querySelector('[data-testid="thread"]');
    view.addEventListener("keydown", event => {
      event.preventDefault();
      f.turn("int-1", "A reply between the key and its movement.");
    }, { once: true });
  `);
  await page.keyboard.press("PageUp");
  await expect(view).toContainText("A reply between the key and its movement.");
  await page.clock.runFor(1500);
  expect(await view.evaluate(node => node.scrollTop)).toBe(top);
  await view.evaluate(node => { node.scrollTop -= 300; });
  await page.clock.resume();
  await expect.poll(() => view.evaluate(node => node.scrollTop)).toBeCloseTo(top - 300, 0);
  await expect(page.getByTestId("jump-latest")).toBeVisible();
});

test("Page Up with no room above keeps following", async ({ page }) => {
  await openTurns(page, 1, 30);
  const view = thread(page);
  await view.focus();
  await expect.poll(() => view.evaluate(node => node.scrollTop)).toBe(0);
  await page.keyboard.press("PageUp");
  await reply(page, "More words below. ".repeat(400));
  await expect.poll(() => view.evaluate(node => node.scrollTop)).toBeGreaterThan(0);
  await reaches(page);
  await expect(page.getByTestId("jump-latest")).toBeHidden();
});

test("a view clamped upward to the foot keeps following", async ({ page }) => {
  await openTurns(page, 12);
  const view = thread(page);
  await view.evaluate(node => { node.style.paddingBottom = "400px"; node.scrollTop = node.scrollHeight; });
  await drawn(page);
  // A change of height absorbs the movement before the scroll is heard.
  await view.evaluate(node => {
    const wheel = new WheelEvent("wheel", { deltaY: -10, cancelable: true });
    wheel.preventDefault();
    node.dispatchEvent(wheel);
    node.style.paddingBottom = "";
    node.dispatchEvent(new Event("scroll"));
  });
  await reply(page);
  await reaches(page);
});

test("momentum reaching an old foot after more text stays with the reader", async ({ page }) => {
  await openTurns(page, 12);
  const view = thread(page);
  await view.hover();
  await page.mouse.wheel(0, -300);
  await expect.poll(() => fromFoot(page)).toBe(300);
  await drawn(page);
  const top = await view.evaluate(node => {
    const wheel = new WheelEvent("wheel", { deltaY: 100, cancelable: true });
    wheel.preventDefault();
    node.dispatchEvent(wheel);
    node.scrollTop += 100;
    node.dispatchEvent(new Event("scroll"));
    const more = document.createElement("div");
    more.style.height = "300px";
    node.querySelector(".col")!.appendChild(more);
    node.scrollTop += 200;
    return node.scrollTop;
  });
  await reply(page);
  await expect(page.getByTestId("jump-latest")).toBeVisible();
  expect(await view.evaluate(node => node.scrollTop)).toBe(top);
});

for (const turns of [12, 30, 200])
  test(`the line read stays where it is as the size changes, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    await scrollUp(page, 1500);
    const read = await topWord(page);
    const off = async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at);
    for (const to of ["1.1", "1.25", "1.5", "1.75", "2"]) {
      await step(page, LARGER, to);
      await expect.poll(off, `at ${to}`).toBeLessThan(3);
    }
    for (const to of ["1.75", "1.5", "1.25", "1.1", "1", "0.9"]) {
      await step(page, SMALLER, to);
      await expect.poll(off, `back at ${to}`).toBeLessThan(3);
    }
  });

test("the line read stays where it is after one large scroll", async ({ page }) => {
  await openTurns(page, 200);
  await thread(page).hover();
  // One event goes past every row drawn, on to where a reply's line is at
  // the top, and nothing scrolls after it.
  await expect
    .poll(async () => {
      const from = await fromFoot(page);
      await page.mouse.wheel(0, -1500);
      await expect.poll(() => fromFoot(page)).toBeGreaterThan(from + 1000);
      await drawn(page);
      return (await topWord(page)).at;
    })
    .toBeLessThanOrEqual(3);
  const read = await topWord(page);
  for (const [key, to] of [
    [LARGER, "1.1"],
    [LARGER, "1.25"],
    [LARGER, "1.5"],
    [SMALLER, "1.25"],
  ]) {
    await step(page, key, to);
    await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at), `at ${to}`).toBeLessThan(3);
  }
});

test("a scroll reads no text", async ({ page }) => {
  await openTurns(page, 12);
  await thread(page).hover();
  await page.evaluate(() => {
    const counted = window as unknown as { ranges: number };
    counted.ranges = 0;
    const range = document.createRange.bind(document);
    document.createRange = () => {
      counted.ranges += 1;
      return range();
    };
  });
  for (let n = 0; n < 5; n++) {
    const from = await fromFoot(page);
    await page.mouse.wheel(0, -200);
    await expect.poll(() => fromFoot(page)).toBeGreaterThan(from + 150);
    await drawn(page);
  }
  const ranges = () => page.evaluate(() => (window as unknown as { ranges: number }).ranges);
  expect(await ranges()).toBe(0);
  await step(page, LARGER, "1.1");
  expect(await ranges()).toBeGreaterThan(0);
});

for (const turns of [12, 200])
  for (const how of ["click", "key"])
    test(`a thread that follows its foot goes on after a ${how} and a change of size, ${turns} turns`, async ({ page }) => {
      await openTurns(page, turns);
      await agent(
        page,
        `f.startTurn("int-1");
         let n = 0;
         window.streaming = setInterval(() => {
           n += 1;
           f.emit("int-1", { type: "text", block: "live", parent: null, text: "live" + n + " [link](https://example.com)\\n\\n", done: false });
         }, 15);`,
      );
      await expect(thread(page)).toContainText("live20 ");
      // The size changes once text has come after the press, and in any case
      // while the press is still a new one.
      await thread(page).evaluate((node) => {
        const pressed = () => {
          const since = performance.now();
          const look = () => {
            const away = node.scrollHeight - node.scrollTop - node.clientHeight;
            if (away < 40 && performance.now() - since < 300) return void requestAnimationFrame(look);
            localStorage.setItem("chord.textSize", "110");
            window.dispatchEvent(new StorageEvent("storage", { key: "chord.textSize" }));
          };
          requestAnimationFrame(look);
        };
        for (const type of ["pointerdown", "keydown"]) node.addEventListener(type, pressed, { once: true });
      });
      if (how === "click") await thread(page).click({ position: { x: 5, y: 200 } });
      else {
        // Onto the last link in view, which moves nothing.
        await thread(page).focus();
        await page.keyboard.press("ArrowUp");
      }
      await expect.poll(() => scale(page)).toBe("1.1");
      await expect(thread(page)).toContainText("live120 ");
      await page.evaluate(() => clearInterval((window as unknown as { streaming: number }).streaming));
      await expect.poll(() => fromFoot(page)).toBeLessThan(2);
    });

for (const turns of [12, 200])
  test(`a thread at its foot stays there as the size changes, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    for (const how of ["keyboard", "click"]) {
      if (how === "keyboard") await thread(page).focus();
      else await thread(page).click({ position: { x: 5, y: 200 } });
      await step(page, LARGER, "1.1");
      await expect.poll(() => fromFoot(page), how).toBeLessThan(2);
      await step(page, LARGER, "1.25");
      await expect.poll(() => fromFoot(page), how).toBeLessThan(2);
      await step(page, "ControlOrMeta+0", "1");
      await expect.poll(() => fromFoot(page), how).toBeLessThan(2);
    }
  });

for (const turns of [12, 200])
  test(`a conversation out of view keeps its place through a change of size, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    await scrollUp(page, 1500);
    const read = await topWord(page);
    await page.getByTestId("new-session").click();
    await startNew(page);
    await expect(page.getByText(`w${turns}x0 `).first()).toBeHidden();
    await step(page, LARGER, "1.1");
    await step(page, LARGER, "1.25");
    await page.getByTestId("session-row").filter({ hasText: "Question 1" }).first().click();
    await expect(thread(page)).toContainText(read.word);
    await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
  });

for (const turns of [12, 200])
  test(`a conversation behind the editor keeps its place through a change of size, ${turns} turns`, async ({ page }) => {
    // The editor takes the whole of a narrow window.
    await page.setViewportSize({ width: 760, height: 900 });
    await openTurns(page, turns);
    await scrollUp(page, 1500);
    const read = await topWord(page);
    await page.getByTestId("mode-editor").click();
    await expect(page.getByTestId("thread")).toHaveCount(1);
    await expect(page.getByTestId("thread")).toBeHidden();
    // Another window of the app chose the size.
    await page.evaluate(() => {
      localStorage.setItem("chord.textSize", "125");
      window.dispatchEvent(new StorageEvent("storage", { key: "chord.textSize" }));
    });
    await expect.poll(() => scale(page)).toBe("1.25");
    await page.getByTestId("mode-agent").click();
    await expect(thread(page)).toContainText(read.word);
    await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
  });

for (const look of ["modern", "terminal"])
  test(`the numbers of a list keep clear of the line beside the reply, ${look}`, async ({ page }) => {
    await page.setViewportSize({ width: 700, height: 640 });
    await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"], look } });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await expect(page.getByTestId("composer-input")).toBeEnabled();
    const list = Array.from({ length: 11 }, (_, n) => `${n + 1}. Point ${n + 1}`).join("\n");
    await agent(page, `f.turn("int-1", ${JSON.stringify(list)});`);
    const item = page.getByTestId("agent-text").locator("li").nth(9);
    for (const to of ["1.1", "1.25", "1.5", "1.75", "2"]) {
      await step(page, LARGER, to);
      const room = await item.evaluate((li) => {
        const line = li.closest("[data-testid='agent-run']")!;
        const number = document.createElement("span");
        number.style.cssText = "position:absolute;white-space:pre";
        number.textContent = "10. ";
        li.append(number);
        const width = number.getBoundingClientRect().width;
        number.remove();
        return li.getBoundingClientRect().left - line.getBoundingClientRect().left - width;
      });
      expect(room, `at ${to}`).toBeGreaterThan(2);
    }
  });

const COMMAND =
  "cd packages/search && npm run build -- --mode production --out dist/search && cp -R dist/search ../../public/search && npm test -- --run search berths";

/** Asks for a command with every answer there is. */
const ask = (page: Page, id: string) =>
  agent(
    page,
    `f.emit(${JSON.stringify(id)}, { type: "permissionAsked", request: "r-1", call: null, parent: null, tool: "Bash",
      input: { command: ${JSON.stringify(COMMAND)} }, truncated: false, description: "Build the search pages", path: null,
      choices: [
        { choice: "allow", remembers: null, message: false },
        { choice: "allowSession", remembers: "npm run build", message: false },
        { choice: "allowAlways", remembers: "npm run build", message: false },
        { choice: "deny", remembers: null, message: true },
        { choice: "cancel", remembers: null, message: false },
      ] });`,
  );

/** Every answer comes whole under the pointer by the wheel alone. */
async function allInReach(page: Page) {
  const card = page.locator("[data-testid='permission-dock']:visible");
  await expect(card).toBeVisible();
  await card.getByTestId("choice-more").evaluate((more) => (more as HTMLElement).click());
  const wanted = ["allow", "allowSession", "allowAlways", "deny", "cancel", "more"];
  await expect(card.locator("[data-choice]")).toHaveCount(wanted.length);
  const seen = new Set<string>();
  const box = (await card.boundingBox())!;
  const view = page.viewportSize()!;
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height).toBeLessThanOrEqual(view.height);
  // On the card's own edge, clear of the command, which scrolls by itself.
  await page.mouse.move(box.x + 6, box.y + box.height / 2);
  await expect
    .poll(
      async () => {
        for (const id of await card.evaluate((node) => {
          const inside = node.getBoundingClientRect();
          return [...node.querySelectorAll<HTMLElement>("[data-choice]")]
            .filter((button) => {
              const at = button.getBoundingClientRect();
              const hit = (y: number) => button.contains(document.elementFromPoint(at.left + at.width / 2, y));
              return at.top >= inside.top && at.bottom <= inside.bottom && hit(at.top + 2) && hit(at.bottom - 2);
            })
            .map((button) => button.dataset.choice!);
        }))
          seen.add(id);
        await page.mouse.wheel(0, 40);
        return [...seen].sort();
      },
      { intervals: [60], timeout: 10_000 },
    )
    .toEqual([...wanted].sort());
}

for (const percent of [100, 150, 200])
  for (const [width, height] of [
    [1440, 900],
    [1100, 700],
    [760, 600],
    [760, 420],
  ])
    test(`every answer of a permission is in reach at ${percent} %, ${width}x${height}`, async ({ page }) => {
      await page.addInitScript((percent) => localStorage.setItem("chord.textSize", String(percent)), percent);
      await page.setViewportSize({ width, height });
      await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
      await page.goto("/");
      await page.getByTestId("start-agent").click();
      await startNew(page);
      await expect(page.getByTestId("composer-input")).toBeEnabled();
      await agent(page, `f.startTurn("int-1");`);
      await ask(page, "int-1");
      await allInReach(page);
    });

for (const height of [900, 600])
  test(`a quick chat sizes its text by the keys, and keeps every answer in reach, ${height} high`, async ({ page }) => {
    await page.setViewportSize({ width: 1100, height });
    await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
    await page.goto("/");
    await page.getByTestId("quick-chats-bubble").click();
    const chat = page.getByTestId("quick-chats-window");
    const input = chat.getByTestId("composer-input");
    await expect(input).toBeFocused();
    const size = () => input.evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    const usual = await size();
    for (const to of ["1.1", "1.25", "1.5", "1.75", "2"]) await step(page, LARGER, to);
    await expect(page.getByTestId("flash-readout")).toHaveText("Conversation text 200 %");
    expect(await size()).toBeCloseTo(usual * 2, 1);

    type Call = { method: string; id: string };
    const started = () =>
      page.evaluate(() => (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls.find((call) => call.method === "start")?.id);
    await expect.poll(started).toBeTruthy();
    const id = (await started())!;
    await agent(page, `f.startTurn(${JSON.stringify(id)});`);
    await ask(page, id);
    await allInReach(page);
    const inside = (await chat.boundingBox())!;
    const field = (await chat.getByTestId("composer").boundingBox())!;
    expect(field.y + field.height).toBeLessThanOrEqual(inside.y + inside.height);
    // What the empty field says is not cut.
    await expect(input).toHaveAttribute("placeholder", "↑ to answer, or write a message");
    const [has, needs] = await input.evaluate((el) => {
      const copy = document.createElement("div");
      const style = getComputedStyle(el);
      copy.style.cssText = `position:absolute;visibility:hidden;font:${style.font};letter-spacing:${style.letterSpacing};width:${el.clientWidth - 4}px;line-height:normal`;
      copy.textContent = (el as HTMLTextAreaElement).placeholder;
      document.body.append(copy);
      const lines = copy.offsetHeight;
      copy.remove();
      return [el.clientHeight, lines];
    });
    expect(has).toBeGreaterThanOrEqual(needs - 8);
  });

async function openLongFold(page: Page) {
  await openTurns(page, 12);
  await page.getByTestId("composer-input").fill("One\nTwo\nThree");
  const lines = Array.from({ length: 60 }, (_, n) => `Inside ${n}.`).join("\n\n");
  const text = `<details><summary>All of it</summary>\n\n${lines}\n\n</details>`;
  await agent(page, `f.turn("int-1", ${JSON.stringify(text)});`);
  const heading = thread(page).locator("summary");
  await expect(heading).toBeInViewport();
  await reaches(page);
  await heading.click();
  await expect.poll(() => fromFoot(page)).toBeGreaterThan(1000);
  return heading;
}

test("a long fold holds through a late frame and larger text with a draft", async ({ page }) => {
  // The thread's first scheduled follow runs after the fold opens.
  await page.clock.install();
  await page.clock.pauseAt(new Date(Date.now() + 60_000));
  const heading = await openLongFold(page);
  await page.clock.resume();
  await drawn(page);
  await expect(heading).toBeInViewport();
  const height = await thread(page).evaluate(node => node.clientHeight);
  await page.getByTestId("composer-input").focus();
  await step(page, LARGER, "1.1");
  await expect.poll(() => thread(page).evaluate(node => node.clientHeight)).toBeLessThan(height);
  await expect.poll(() => fromFoot(page)).toBeGreaterThan(1000);
});

for (const change of ["larger text", "a longer draft", "a reply"]) {
  test(`scrolling into a fold keeps the reader there through ${change}`, async ({ page }) => {
    await openLongFold(page);
    const input = page.getByTestId("composer-input");
    const view = thread(page);
    const open = await fromFoot(page);
    await view.hover();
    await page.mouse.wheel(0, 300);
    await expect.poll(() => fromFoot(page)).toBeCloseTo(open - 300, 0);
    const line = view.getByText("Inside 1.", { exact: true });
    await expect(line).toBeInViewport();
    const height = await view.evaluate(node => node.clientHeight);
    await input.focus();
    if (change === "a reply") {
      await reply(page, "The next reply.");
      await expect(page.getByTestId("jump-latest")).toBeVisible();
    } else {
      await page.keyboard.press(change === "larger text" ? LARGER : "Shift+Enter");
      await expect.poll(() => view.evaluate(node => node.clientHeight)).toBeLessThan(height);
      await drawn(page);
    }
    await expect(line).toBeInViewport();
  });
}

test("a fold opened at the foot stays where it is as the size changes", async ({ page }) => {
  await openTurns(page, 12);
  const lines = Array.from({ length: 60 }, (_, n) => `w99x${n}`).join("\n\n");
  await agent(page, `f.turn("int-1", ${JSON.stringify(`<details><summary>All of it</summary>\n\n${lines}\n\n</details>`)});`);
  const fold = thread(page).locator("summary");
  await expect(fold).toBeVisible();
  await expect.poll(() => fromFoot(page)).toBeLessThan(2);
  await fold.click();
  await expect.poll(() => fromFoot(page)).toBeGreaterThan(500);
  await drawn(page);
  const read = await topWord(page);
  for (const width of [900, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    await columnsAtRest(page);
    await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
  }
  const foot = await fromFoot(page);
  await step(page, LARGER, "1.1");
  expect(await fromFoot(page)).toBeGreaterThan(foot - 50);
  expect(Math.abs((await wordAt(page, read.word))! - read.at)).toBeLessThan(12);
  await agent(page, `f.turn("int-1", "After the fold.");`);
  await expect(thread(page).getByText("After the fold.")).toBeInViewport();
  await expect.poll(() => fromFoot(page)).toBeLessThan(2);
});

for (const look of ["modern", "terminal"])
  test(`the small text of a question grows with the rest, ${look}`, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 900 });
    await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"], look } });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await expect(page.getByTestId("composer-input")).toBeEnabled();
    const list = Array.from({ length: 11 }, (_, n) => `${n + 1}. Point ${n + 1} of the plan`).join("\n");
    await agent(page, `f.turn("int-1", ${JSON.stringify(list)});`);
    await expect(page.getByTestId("agent-text")).toBeVisible();
    await agent(
      page,
      `f.startTurn("int-1");
       f.emit("int-1", { type: "questionAsked", request: "q-1", call: null, parent: null, questions: [
         { header: "Backend", question: "Which one keeps the berths?", multiple: false, optional: false, other: false, secret: false,
           options: [{ label: "The file", description: "" }, { label: "The database", description: "" }] }] });`,
    );
    const card = page.getByTestId("question-dock");
    await expect(card).toBeVisible();
    const small = { chip: card.locator(".chip"), key: card.locator("[data-ask-key]").first() };
    const measure = async () => {
      const of = async (at: typeof small.chip) => ({
        text: await at.evaluate((el) => parseFloat(getComputedStyle(el).fontSize)),
        height: (await at.boundingBox())!.height,
      });
      return { chip: await of(small.chip), key: await of(small.key) };
    };
    const usual = await measure();
    for (const to of ["1.1", "1.25", "1.5", "1.75", "2"]) await step(page, LARGER, to);
    const large = await measure();
    for (const name of ["chip", "key"] as const) {
      expect(large[name].text).toBeCloseTo(usual[name].text * 2, 1);
      expect(large[name].height).toBeCloseTo(usual[name].height * 2, 0);
    }
  });
