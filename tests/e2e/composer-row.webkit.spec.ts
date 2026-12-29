import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// The composer's row of chips: one line at every width, what it has no
// room for behind the plus, which counts it, and every menu of it inside
// the composer. A window 1000 wide with the Changes pane open gives the
// row the least room, less than one 800 wide.

const H = "int-1";
const COMPOSER = "[data-testid='conversation'].active [data-testid='composer']";

type Harness = "claude-code" | "codex" | "antigravity";

const agent = (page: Page, script: string) =>
  page.evaluate(`(() => { const f = window.__integrated; const now = Math.floor(Date.now() / 1000); ${script} })()`);

const part = (page: Page, id: string) => page.locator(`${COMPOSER} [data-testid='${id}']`);
const option = (page: Page, name: string) => page.getByTestId("more-option").filter({ hasText: name });

async function open(page: Page, harness: Harness, width: number) {
  await page.setViewportSize({ width, height: 900 });
  // The plus holds one more entry on macOS; the row is measured without it.
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "Linux x86_64" }));
  await installFakeCore(page, {
    open: [PROJECT],
    ...(harness === "claude-code" ? {} : { agents: [harness], integrable: [harness] }),
    settings: { integrated: [harness] },
  } as Parameters<typeof installFakeCore>[1]);
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(part(page, "composer-input")).toBeFocused();
  await agent(page, `f.context("${H}", 84000, 200000);`);
}

/** Claude Code away from its defaults: an effort, Bypass permissions and
    auto-resume on. */
async function everythingSet(page: Page, width: number) {
  await open(page, "claude-code", width);
  await agent(
    page,
    `f.configure("${H}", { effort: "high", mode: "bypassPermissions" });
     f.limits("${H}", [{ kind: "session", percent: 40, resetsAt: now + 3600 }, { kind: "weekly", percent: 12 }]);`,
  );
  await part(page, "more-chip").click();
  await option(page, "Auto-resume").click();
  await page.getByTestId("resume-option").filter({ hasText: "On" }).first().click();
  await page.mouse.move(5, 5);
  await expect(part(page, "composer-input")).toBeFocused();
}

/** The row's parts on screen, from the left: each whole, on one line, clear
    of the next and inside the composer, with Send at the end. */
async function oneLine(page: Page) {
  const composer = (await page.locator(COMPOSER).boundingBox())!;
  const parts = await page.locator(`${COMPOSER} .bar`).evaluate((bar) =>
    [...bar.querySelectorAll<HTMLElement>("button, [data-testid='composer-context']")].map((el) => {
      const { x, y, width, height } = el.getBoundingClientRect();
      const text = el.querySelector(".text");
      return {
        id: el.dataset.testid ?? "",
        left: x,
        right: x + width,
        middle: y + height / 2,
        cut: el.scrollWidth > el.clientWidth + 1 || (text !== null && text.scrollWidth > text.clientWidth),
      };
    }),
  );
  for (const [at, one] of parts.entries()) {
    expect(Math.abs(one.middle - parts[0].middle), `${one.id} is on the line`).toBeLessThan(1.5);
    expect(one.left).toBeGreaterThanOrEqual(composer.x);
    if (at > 0) expect(one.left, `${one.id} is clear of ${parts[at - 1].id}`).toBeGreaterThanOrEqual(parts[at - 1].right);
    if (!["model-chip", "chat-account-chip"].includes(one.id)) expect(one.cut, `${one.id} is whole`).toBe(false);
  }
  const last = parts.at(-1)!;
  expect(last.id).toBe("send");
  expect(Math.abs(composer.x + composer.width - last.right - 12)).toBeLessThan(1);
  return parts.map((one) => one.id);
}

async function inside(page: Page, menu: Locator) {
  await expect(menu).toBeVisible();
  const composer = (await page.locator(COMPOSER).boundingBox())!;
  const box = (await menu.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(composer.x - 0.5);
  expect(box.x + box.width).toBeLessThanOrEqual(composer.x + composer.width + 0.5);
}

test("shows every chip on one line where there is room", async ({ page }) => {
  await everythingSet(page, 1440);
  expect(await oneLine(page)).toEqual([
    "attach",
    "model-chip",
    "effort-chip",
    "mode-chip",
    "resume-chip",
    "more-chip",
    "composer-context",
    "send",
  ]);
  await expect(part(page, "more-chip")).toHaveText("");
  await expect(part(page, "composer-context")).toHaveText("42%");
  await expect(part(page, "composer-context")).toHaveAttribute("title", "84k of 200k tokens");
});

test("puts what has no room behind the plus, which counts it, and brings it back with the room", async ({ page }) => {
  await everythingSet(page, 1000);
  const row = await oneLine(page);
  expect(row).toEqual(["attach", "model-chip", "mode-chip", "more-chip", "send"]);
  const plus = part(page, "more-chip");
  await expect(plus).toHaveText("2");
  await expect(plus).toHaveAccessibleName("More settings, 2 set");
  await expect(plus).toHaveAttribute("title", "No room in the row: Effort High, Auto-resume On. 42% of context, 84k of 200k tokens");

  await page.setViewportSize({ width: 800, height: 900 });
  await expect(plus).toHaveText("1");
  expect(await oneLine(page)).toEqual(["attach", "model-chip", "effort-chip", "mode-chip", "more-chip", "composer-context", "send"]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(plus).toHaveText("");
  await expect(part(page, "resume-chip")).toHaveText("Resume");
  await oneLine(page);
});

test("brings the context share back into the room the effort leaves", async ({ page }) => {
  await everythingSet(page, 1000);
  await expect(part(page, "composer-context")).toHaveCount(0);
  // A shorter mode leaves room for the share once the effort has gone.
  await agent(page, `f.configure("${H}", { mode: "acceptEdits" });`);
  await expect(part(page, "composer-context")).toHaveText("42%");
  expect(await oneLine(page)).toEqual(["attach", "model-chip", "mode-chip", "more-chip", "composer-context", "send"]);
  await expect(part(page, "more-chip")).toHaveText("2");
  await expect(part(page, "more-chip")).toHaveAttribute("title", "No room in the row: Effort High, Auto-resume On");
});

test("lists what is behind the plus with its value, then what can be added, then the actions", async ({ page }) => {
  await everythingSet(page, 1000);
  const plus = part(page, "more-chip");
  await plus.click();
  const menu = page.getByTestId("more-menu");
  await inside(page, menu);
  await expect(page.getByTestId("more-menu-section")).toHaveText(["Set, no room in the row", "Add"]);
  // One to add says only its name.
  await expect(page.getByTestId("more-option").locator(".name")).toHaveText([/^Effort\s*High$/, /^Auto-resume\s*On$/, "Agent or team", "Goal…"]);
  await expect(page.getByTestId("more-option-end")).toHaveText(["High", "On"]);
  await expect(page.getByTestId("more-menu-rule")).toHaveCount(2);
  await expect(page.getByTestId("more-menu-note")).toHaveText("42% of context, 84k of 200k tokens");

  // One with no room has its menu over the plus, and what is picked there
  // is what the plus says next.
  await option(page, "Effort").click();
  await inside(page, page.getByTestId("effort-menu"));
  await expect(page.getByTestId("effort-option").filter({ hasText: "High" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("effort-menu")).toHaveCount(0);
  await expect(plus).toBeFocused();
  await plus.click();
  await option(page, "Effort").click();
  await page.getByTestId("effort-option").filter({ hasText: "Low" }).click();
  await expect(part(page, "composer-input")).toBeFocused();
  await expect(plus).toHaveAttribute("title", /Effort Low/);
});

test("a mode added where there is no room is picked over the plus and takes the effort's place", async ({ page }) => {
  await open(page, "codex", 1000);
  await agent(page, `f.configure("${H}", { effort: "high", mode: "read-only" });`);
  await expect(part(page, "effort-chip")).toBeVisible();
  await expect(part(page, "mode-chip")).toHaveCount(0);
  await part(page, "more-chip").click();
  await expect(option(page, "Mode").locator(".name")).toHaveText("Mode");
  await option(page, "Mode").click();
  await inside(page, page.getByTestId("mode-menu"));
  await page.getByTestId("mode-option").filter({ hasText: "Full access" }).click();
  await expect(part(page, "mode-chip")).toHaveText("Full access");
  await expect(part(page, "more-chip")).toHaveText("1");
  expect(await oneLine(page)).toEqual(["attach", "model-chip", "mode-chip", "more-chip", "send"]);
});

for (const [harness, mode] of [
  ["claude-code", "bypassPermissions"],
  ["codex", "untrusted, workspace-write"],
  ["antigravity", "accept-edits"],
] as const)
  test(`keeps ${harness}'s mode while a turn runs and a message is written`, async ({ page }) => {
    await open(page, harness, 1000);
    await agent(page, `f.configure("${H}", { effort: "high", mode: "${mode}" }); f.startTurn("${H}");`);
    await part(page, "composer-input").fill("and also the tests");
    await expect(part(page, "stop")).toBeVisible();
    expect(await oneLine(page)).toEqual(["attach", "model-chip", "mode-chip", "more-chip", "stop", "send"]);
    if (harness !== "antigravity") return;
    // The model's name is what is cut, and its tooltip says it whole.
    const name = part(page, "model-chip").locator(".text");
    expect(await name.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
    await expect(part(page, "model-chip")).toHaveAttribute("title", /^Gemini 4 Neon\./);
  });

for (const width of [1440, 1000, 800])
  test(`opens every menu of the row inside the composer at ${width}`, async ({ page }) => {
    await everythingSet(page, width);
    for (const which of ["model", "effort", "mode", "resume", "agent"]) {
      const chip = part(page, `${which}-chip`);
      if ((await chip.count()) > 0) await chip.click();
      else {
        await part(page, "more-chip").click();
        await option(page, { effort: "Effort", mode: "Mode", resume: "Auto-resume", agent: "Agent" }[which]!).click();
      }
      await inside(page, page.getByTestId(`${which}-menu`));
      await page.keyboard.press("Escape");
      await expect(page.getByTestId(`${which}-menu`)).toHaveCount(0);
    }
  });

test("auto-resume's menu, opened from its own chip, keeps inside a narrow composer", async ({ page }) => {
  await everythingSet(page, 800);
  // With the effort gone there is room for the chip, near the row's end.
  await agent(page, `f.configure("${H}", { model: "haiku" });`);
  const chip = part(page, "resume-chip");
  await chip.click();
  await inside(page, page.getByTestId("resume-menu"));
});

for (const [harness, modes] of [
  ["claude-code", [["plan", "Plan"], ["acceptEdits", "Edits"], ["auto", "Auto"], ["bypassPermissions", "Bypass"]]],
  ["codex", [["untrusted, workspace-write", "Ask first"], ["auto", "Auto"], ["auto-review", "Auto review"], ["full-access", "Full access"]]],
  ["antigravity", [["plan", "Plan"], ["accept-edits", "Edits"], ["auto", "Auto"]]],
] as const)
  test(`says ${harness}'s mode in a word with an icon, and warns only of one that asks nothing`, async ({ page }) => {
    const colour = () => part(page, "mode-chip").locator(".ic").evaluate((el) => getComputedStyle(el).color);
    await open(page, harness, 1440);
    const calm = new Set<string>();
    for (const [mode, word] of modes) {
      await agent(page, `f.configure("${H}", { mode: "${mode}" });`);
      await expect(part(page, "mode-chip")).toHaveText(word);
      await expect(part(page, "mode-chip").locator(".ic svg")).toBeVisible();
      if (word === "Bypass" || word === "Full access") expect(calm).not.toContain(await colour());
      else calm.add(await colour());
    }
    expect(calm.size).toBe(1);
  });

test("lists the modes from the narrowest, each with its whole name and a line", async ({ page }) => {
  await open(page, "claude-code", 1440);
  await agent(page, `f.configure("${H}", { mode: "bypassPermissions" });`);
  await part(page, "mode-chip").click();
  await expect(page.getByTestId("mode-menu-heading")).toHaveText("Mode · Claude Code");
  const modes = page.getByTestId("mode-option");
  await expect(modes.locator(".name")).toHaveText(["Plan", "Default", "Don't ask", "Accept edits", "Auto", "Bypass permissions"]);
  await expect(modes.locator(".about")).toHaveCount(6);
  // Ours each take one line.
  const heights = await modes.locator(".about").evaluateAll((all) =>
    all.slice(0, 5).map((el) => el.getBoundingClientRect().height / parseFloat(getComputedStyle(el).fontSize)),
  );
  for (const lines of heights) expect(lines).toBeLessThan(2);
});

test("a model for the next turn is said over the row where the row has no room for it", async ({ page }) => {
  await open(page, "claude-code", 1000);
  await agent(page, `f.configure("${H}", { effort: "high", mode: "bypassPermissions" }); f.startTurn("${H}");`);
  await part(page, "model-chip").click();
  await page.getByTestId("model-option").filter({ hasText: "Haiku" }).click();
  const after = part(page, "model-after-turn");
  await expect(after).toHaveText("Haiku from the next turn");
  const [said, bar] = [(await after.boundingBox())!, (await page.locator(`${COMPOSER} .bar`).boundingBox())!];
  expect(said.y + said.height).toBeLessThanOrEqual(bar.y);
});

const longAccount = "International product development and infrastructure engineering department";

async function quickChat(page: Page, initial = "Work") {
  await page.addInitScript(() => localStorage.setItem("chord.quickChatGeometry", JSON.stringify({
    left: 20, bottom: 60, width: 455, height: 520, moved: true,
  })));
  await installFakeCore(page, { open: [PROJECT], settings: { accounts: {
    list: {
      Work: { directories: { "claude-code": "/accounts/work" } },
      [longAccount]: { directories: { "claude-code": "/accounts/long" } },
    },
    everywhere: initial, overrides: {},
  } } });
  await page.goto("/");
  await page.getByTestId("quick-chats-bubble").click();
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("chat-account-chip")).toHaveText(initial);
  await expect(panel.getByTestId("model-chip")).toBeEnabled();
  await panel.evaluate(async el => { await Promise.all(el.getAnimations().map(a => a.finished)); });
  return panel;
}

test("quick chat counts the account before Send", async ({ page }) => {
  const panel = await quickChat(page);
  await agent(page, `f.configure("int-1", { model: "Opus 5.6", effort: "medium", mode: "auto" });
    f.limits("int-1", [{ kind: "session", percent: 40, resetsAt: now + 3600 }]);`);
  await panel.getByTestId("more-chip").click();
  await option(page, "Auto-resume").click();
  await page.getByTestId("resume-option").filter({ hasText: "On" }).first().click();
  await page.mouse.move(5, 5);
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await expect(panel.getByTestId("model-chip")).toHaveText("Opus 5.6");
  await expect(panel.getByTestId("mode-chip")).toHaveText("Auto");
  await expect(panel.getByTestId("more-chip")).toHaveAttribute("title", /Effort Medium, Auto-resume On/);
  await oneLine(page);
  await sweep(panel);
  await agent(page, `f.startTurn("int-1");`);
  await panel.getByTestId("composer-input").fill("and the tests");
  await expect(panel.getByTestId("stop")).toBeVisible();
  await expect(panel.getByTestId("chat-account-chip")).toHaveCount(0);
  await sweep(panel);
});

async function sweep(panel: Locator) {
  await panel.getByTestId("conversation").evaluate(el => {
    el.style.setProperty("--conv-size", "22px");
    el.style.setProperty("--conv-meta", "18px");
  });
  for (let width = 320; width <= 740; width += 20) {
    await panel.evaluate((el, width) => {
      el.style.width = width + "px";
      return new Promise<void>(resolve => {
        const observer = new ResizeObserver(() => {
          observer.disconnect();
          requestAnimationFrame(() => resolve());
        });
        observer.observe(el);
      });
    }, width);
    await oneLine(panel.page());
  }
}

test("quick chat shortens a changed account and keeps its menu inside both composers", async ({ page }) => {
  const panel = await quickChat(page);
  const account = page.getByTestId("chat-account-chip");
  const menu = page.getByTestId("chat-account-menu");
  await account.click();
  await inside(page, menu);
  await menu.getByText(longAccount, { exact: true }).click();
  await expect(account).toHaveAccessibleName(`Chat account: ${longAccount}`);
  await expect(account).toHaveAttribute("title", longAccount);
  const label = account.locator(".text");
  await expect(label).toHaveCSS("text-overflow", "ellipsis");
  expect(await label.evaluate(el => el.scrollWidth > el.clientWidth)).toBe(true);
  await sweep(panel);
  await panel.getByRole("button", { name: "Open in the middle" }).click();
  await expect(panel).toBeHidden();
  await page.setViewportSize({ width: 1000, height: 900 });
  await expect(account).toHaveText(longAccount);
  await oneLine(page);
  await account.click();
  await inside(page, menu);
  await menu.getByText("Work", { exact: true }).click();
  await expect(account).toHaveText("Work");
  await oneLine(page);
});

test("quick chat fits a long account on the first frame", async ({ page }) => {
  await page.addInitScript(() => {
    const observer = new MutationObserver(() => {
      const account = document.querySelector('[data-testid="chat-account-chip"]');
      const composer = account?.closest('[data-testid="composer"]');
      if (!composer) return;
      observer.disconnect();
      const size = new ResizeObserver(() => {
        size.disconnect();
        requestAnimationFrame(() => {
          const send = composer.querySelector('[data-testid="send"]')!;
          const gap = composer.getBoundingClientRect().right - send.getBoundingClientRect().right;
          composer.setAttribute("data-first-gap", String(gap));
        });
      });
      size.observe(composer);
    });
    observer.observe(document, { childList: true, subtree: true });
  });
  const panel = await quickChat(page, longAccount);
  const composer = panel.getByTestId("composer");
  await expect(composer).toHaveAttribute("data-first-gap", /.+/);
  expect(Number(await composer.getAttribute("data-first-gap"))).toBeGreaterThan(10);
  await oneLine(page);
});
