import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Codex's own switches, Speed, Summary and Web search: each added from the
// plus, its own chip with an icon and a value once away from its default,
// behind the plus where there is no room, and greyed or noted where what it
// is set to does not apply yet.

const H = "int-1";
const COMPOSER = "[data-testid='conversation'].active [data-testid='composer']";

const agent = (page: Page, script: string) =>
  page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);

const part = (page: Page, id: string) => page.locator(`${COMPOSER} [data-testid='${id}']`);
const option = (page: Page, name: string) => page.getByTestId("more-option").filter({ hasText: name });

async function open(page: Page, width: number, kept?: Record<string, string>) {
  await page.setViewportSize({ width, height: 900 });
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["codex"],
    integrable: ["codex"],
    settings: {
      integrated: ["codex"],
      ...(kept === undefined ? {} : { lastChosen: { codex: { agentSettings: kept } } }),
    },
  } as Parameters<typeof installFakeCore>[1]);
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(part(page, "composer-input")).toBeFocused();
}

/** Sets one switch from the plus. */
async function add(page: Page, name: string, key: string, value: string) {
  await part(page, "more-chip").click();
  await option(page, name).click();
  const menu = page.getByTestId(`${key}-menu`);
  await expect(menu).toBeVisible();
  const composer = (await page.locator(COMPOSER).boundingBox())!;
  const box = (await menu.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(composer.x - 0.5);
  expect(box.x + box.width).toBeLessThanOrEqual(composer.x + composer.width + 0.5);
  await page.locator(`[data-testid='${key}-option'][data-value='${value}']`).click();
  await expect(part(page, "composer-input")).toBeFocused();
}

/** The row's parts on screen from the left, each whole, on one line and
    clear of the next. */
async function oneLine(page: Page) {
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
    if (at > 0) expect(one.left, `${one.id} is clear of ${parts[at - 1].id}`).toBeGreaterThanOrEqual(parts[at - 1].right);
    if (one.id !== "model-chip") expect(one.cut, `${one.id} is whole`).toBe(false);
  }
  return parts.map((one) => one.id);
}

test("adds each switch from the plus as a chip of its own, with its icon and value", async ({ page }) => {
  await open(page, 1440);
  for (const key of ["speed", "summary", "search"]) await expect(part(page, `${key}-chip`)).toHaveCount(0);
  await part(page, "more-chip").click();
  await expect(page.getByTestId("more-option").locator(".name")).toContainText(["Speed", "Summary", "Web search"]);
  await page.keyboard.press("Escape");

  await add(page, "Speed", "speed", "priority");
  await add(page, "Summary", "summary", "detailed");
  await expect(part(page, "speed-chip")).toHaveText("Fast");
  await expect(part(page, "summary-chip")).toHaveText("Detailed");
  for (const key of ["speed", "summary"]) await expect(part(page, `${key}-chip`).locator(".ic svg")).toBeVisible();
  await expect(part(page, "speed-chip")).toHaveAttribute("title", "Speed: Fast. 2x speed, increased usage");
  // Kept for new Codex sessions.
  await expect
    .poll(() =>
      page.evaluate(() => {
        const writes = (window as unknown as { __settingsWrites?: { lastChosen?: unknown }[] }).__settingsWrites ?? [];
        return writes.at(-1)?.lastChosen;
      }),
    )
    .toEqual({ codex: { agentSettings: { speed: "priority", summary: "detailed" } } });
  const row = await oneLine(page);
  expect(row).toContain("speed-chip");
  expect(row).toContain("summary-chip");

  // Back at its default, the chip goes once the row is left.
  await part(page, "summary-chip").click();
  await page.locator("[data-testid='summary-option'][data-value='none']").click();
  await page.mouse.move(5, 5);
  await part(page, "composer-input").blur();
  await expect(part(page, "summary-chip")).toHaveCount(0);
});

test("says web search applies from the next start until it does", async ({ page }) => {
  await open(page, 1440);
  await add(page, "Web search", "search", "live");
  const chip = part(page, "search-chip");
  await expect(chip).toHaveText("Live");
  await expect(chip).toHaveAttribute("title", /Applies from the session's next start, Cached until then$/);
  await expect(chip).toHaveClass(/\bdim\b/);
  await chip.click();
  await expect(page.getByTestId("search-menu")).toContainText("Applies from the session's next start, Cached until then");

  // Full access searches live whatever the cache setting, so nothing waits.
  await page.keyboard.press("Escape");
  await agent(page, `f.configure("${H}", { mode: "full-access" });`);
  await page.mouse.move(5, 5);
  // Escape put the keyboard back on the chip.
  await expect(chip).toBeFocused();
  await chip.blur();
  await expect(chip).toHaveCount(0);
});

test("keeps a web search put back to its default in the row until the next start", async ({ page }) => {
  await open(page, 1440, { search: "live" });
  const chip = part(page, "search-chip");
  await expect(chip).toHaveText("Live");
  await expect(chip).not.toHaveClass(/\bdim\b/);
  await chip.click();
  await page.locator("[data-testid='search-option'][data-value='cached']").click();
  await page.mouse.move(5, 5);
  await part(page, "composer-input").blur();
  await expect(chip).toHaveText("Cached");
  await expect(chip).toHaveClass(/\bdim\b/);
  await expect(chip).toHaveAttribute("title", /next start, Live until then$/);
});

test("a switch put back to its default is sent, and an untouched one is not", async ({ page }) => {
  await open(page, 1440, { speed: "priority" });
  const sent = () =>
    page.evaluate(() =>
      (window as unknown as { __integrated: { calls: { method: string; settings?: { agent?: object } }[] } }).__integrated.calls
        .filter((call) => call.method === "configure")
        .map((call) => call.settings?.agent),
    );
  await part(page, "speed-chip").click();
  await page.locator("[data-testid='speed-option'][data-value='default']").click();
  await expect.poll(sent).toEqual([{ speed: "default" }]);
});

test("greys Fast on a model without it and says why", async ({ page }) => {
  await open(page, 1440);
  await agent(page, `f.configure("${H}", { model: "gpt-5-mini" });`);
  await add(page, "Speed", "speed", "priority");
  const chip = part(page, "speed-chip");
  await expect(chip).toHaveClass(/\bdim\b/);
  await expect(chip).toHaveAttribute("title", /has no Fast$/);
  await page.mouse.move(5, 5);
  const colour = (id: string) => part(page, id).evaluate((el) => getComputedStyle(el).color);
  expect(await colour("speed-chip")).not.toBe(await colour("mode-chip"));
});

test("puts switches with no room behind the plus, which counts them and lists their values", async ({ page }) => {
  await open(page, 800);
  await add(page, "Speed", "speed", "priority");
  await add(page, "Summary", "summary", "detailed");
  await add(page, "Web search", "search", "live");
  await page.mouse.move(5, 5);
  await part(page, "composer-input").blur();
  const row = await oneLine(page);
  const behind = ["speed-chip", "summary-chip", "search-chip"].filter((id) => !row.includes(id));
  expect(behind.length).toBeGreaterThan(0);
  const plus = part(page, "more-chip");
  await expect(plus).toHaveText(String(behind.length));
  await plus.click();
  const names: Record<string, RegExp> = {
    "speed-chip": /Speed\s*Fast/,
    "summary-chip": /Summary\s*Detailed/,
    "search-chip": /Web search\s*Live\s*Applies from the session's next start, Cached until then/,
  };
  for (const id of behind) await expect(page.getByTestId("more-option").filter({ hasText: names[id] })).toBeVisible();
});
