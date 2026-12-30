import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Settings found by name in the command palette, and the one text size all
// conversations are drawn at.

const MOD = "ControlOrMeta";
const COMMANDS = `${MOD}+Shift+P`;

const field = (page: Page) => page.getByTestId("palette-field");
const rows = (page: Page) => page.getByTestId("palette-row");
const setting = (page: Page, label: string) => rows(page).and(page.locator("[data-kind='setting']")).filter({ hasText: label });
const foot = (page: Page) => page.getByTestId("palette-hints");
const lit = (page: Page) => page.locator("[data-lit]");

async function open(page: Page, options: Parameters<typeof installFakeCore>[1] = {}) {
  await installFakeCore(page, { open: [PROJECT], ...options });
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
}

async function type(page: Page, text: string) {
  await page.keyboard.press(COMMANDS);
  await expect(field(page)).toBeFocused();
  await page.keyboard.type(text);
}

/** Stops the page's clock, so how far apart two presses are does not
    depend on the machine. */
const holdClock = (page: Page) =>
  page.evaluate(() => {
    const held = window as unknown as { __now: number };
    held.__now = performance.now();
    performance.now = () => held.__now;
  });
const passTime = (page: Page, ms: number) =>
  page.evaluate((ms) => void ((window as unknown as { __now: number }).__now += ms), ms);

/** The row lit is whole inside what the tab shows. */
async function inView(page: Page) {
  const row = (await lit(page).boundingBox())!;
  const view = (await page.getByTestId("settings-scroll").boundingBox())!;
  expect(row.y).toBeGreaterThanOrEqual(view.y);
  expect(row.y + row.height).toBeLessThanOrEqual(view.y + view.height + 1);
}

test("a word finds a setting, and Enter opens it without changing it", async ({ page }) => {
  await open(page);
  await type(page, "dark");
  await expect(rows(page)).toHaveCount(1);
  await expect(setting(page, "Light or dark")).toContainText("Appearance");
  await expect(setting(page, "Light or dark").getByTestId("palette-end")).toHaveText("System");
  await expect(page.getByTestId("palette-group")).toHaveText("Settings");
  await expect(foot(page)).toContainText("open");
  await page.keyboard.press("Enter");

  await expect(page.getByTestId("palette")).toHaveCount(0);
  await expect(page.getByTestId("settings-heading")).toHaveText("Appearance");
  await expect(lit(page)).toContainText("Light or dark");
  await expect(page.getByTestId("theme-system")).toBeFocused();
  await expect(page.getByTestId("theme-system")).toHaveAttribute("aria-checked", "true");

  // The next key goes to the control, and the light goes.
  await page.keyboard.press("Tab");
  await expect(lit(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("settings")).toHaveCount(0);
});

test("commands come first, and settings join from the second letter", async ({ page }) => {
  await open(page);
  await type(page, "t");
  await expect(page.locator("[data-kind='setting']")).toHaveCount(0);
  await page.keyboard.type("ext");
  const kinds = await rows(page).evaluateAll((all) => all.map((row) => (row as HTMLElement).dataset.kind));
  expect(kinds.indexOf("setting")).toBeGreaterThan(0);
  expect(kinds.lastIndexOf("action")).toBeLessThan(kinds.indexOf("setting"));
  await expect(foot(page)).toContainText("run");
  for (let at = 0; at < kinds.indexOf("setting"); at++) await page.keyboard.press("ArrowDown");
  await expect(foot(page)).toContainText("open");
});

test("a setting typed by its name is what Enter opens, with the command under it", async ({ page }) => {
  await open(page);
  await type(page, "text size");
  await expect(page.getByTestId("palette-group")).toHaveText(["Settings", "Commands"]);
  await expect(rows(page).first()).toContainText("Conversation text size");
  await expect(rows(page).nth(1)).toContainText("Text at its usual size");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("text-smaller")).toBeFocused();
  await expect(lit(page)).toContainText("Conversation text size");
});

test("a tab is found by what it holds, and opens with the keyboard on it", async ({ page }) => {
  await open(page);
  await type(page, "shortcut");
  await expect(rows(page).first()).toContainText("Keys");
  await rows(page).first().click();
  await expect(page.getByTestId("settings-heading")).toHaveText("Keys");
  await expect(page.getByTestId("settings-tab-keys")).toBeFocused();
  await expect(lit(page)).toHaveCount(0);
});

for (const height of [900, 420])
  test(`a row far down its tab is brought into view, ${height} high`, async ({ page }) => {
    await page.setViewportSize({ width: 760, height });
    await open(page);
    await type(page, "fold inactive");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("inactive-after")).toBeFocused();
    await expect(lit(page)).toContainText("Fold inactive projects after");
    await inView(page);

    // A click anywhere puts the light out.
    await page.getByTestId("settings-heading").click();
    await expect(lit(page)).toHaveCount(0);
  });

test("a heading gives the keyboard to the choice under it", async ({ page }) => {
  await open(page);
  await type(page, "which account");
  await page.keyboard.press("Enter");
  await expect(lit(page)).toHaveText("Which account");
  await expect(page.getByTestId("account-everywhere-option").first()).toBeFocused();
  await inView(page);
});

test("Enter held down, or a double click, changes nothing where it lands", async ({ page }) => {
  await open(page);
  await type(page, "chime");
  await holdClock(page);
  await page.keyboard.down("Enter");
  await expect(page.getByTestId("chime")).toBeFocused();
  // Long after the time of a second quick press, and an odd number of
  // times, so a switch that took them would end switched.
  await passTime(page, 5000);
  for (let held = 0; held < 3; held++) await page.keyboard.down("Enter");
  await expect(page.getByTestId("chime")).toHaveAttribute("aria-checked", "false");
  await page.keyboard.up("Enter");
  // A press of its own works the switch.
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("chime")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");

  await type(page, "chime");
  const box = (await setting(page, "Chime").boundingBox())!;
  await page.mouse.move(box.x + 40, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.up();
  await expect(page.getByTestId("settings")).toBeVisible();
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  await expect(page.getByTestId("settings")).toBeVisible();
  await expect(lit(page)).toContainText("Chime");
  await expect(page.getByTestId("chime")).toHaveAttribute("aria-checked", "true");
});

for (const key of ["Enter", "Space"])
  test(`a second quick ${key} changes nothing where it lands, and a later one works`, async ({ page }) => {
    await open(page);
    await type(page, "chime");
    await holdClock(page);
    await page.keyboard.press("Enter");
    const chime = page.getByTestId("chime");
    await expect(chime).toBeFocused();
    await passTime(page, 300);
    await page.keyboard.press(key);
    await expect(chime).toHaveAttribute("aria-checked", "false");
    await expect(lit(page)).toContainText("Chime");
    await passTime(page, 300);
    await page.keyboard.press(key);
    await expect(chime).toHaveAttribute("aria-checked", "true");
    // From then on the keys are the control's own, however quick.
    await page.keyboard.press(key);
    await expect(chime).toHaveAttribute("aria-checked", "false");
  });

test("the conversation's text follows the keys and the row in Settings, and is kept", async ({ page }) => {
  await open(page, { settings: { integrated: ["claude-code"] } });
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const input = page.getByTestId("composer-input");
  await expect(input).toBeEnabled();
  await input.fill("Look for a berth by its number");
  await page.keyboard.press("Enter");
  const said = page.getByTestId("user-message");
  await expect(said).toBeVisible();
  const size = (of: typeof said) => of.evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
  // The controls under the field keep their size.
  const chip = page.getByTestId("composer").locator(".bar .chip").first();
  const usual = { said: await size(said), input: await size(input), chip: await chip.boundingBox() };

  await page.keyboard.press(`${MOD}+=`);
  await expect(page.getByTestId("flash-readout")).toHaveText("Conversation text 110 %");
  expect(await size(input)).toBeCloseTo(usual.input * 1.1, 1);
  expect(await size(said)).toBeCloseTo(usual.said * 1.1, 1);

  await type(page, "text size");
  await expect(setting(page, "Conversation text size").getByTestId("palette-end")).toHaveText("110 %");
  await setting(page, "Conversation text size").click();
  const larger = page.getByTestId("text-larger");
  await expect(page.getByTestId("text-smaller")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(larger).toBeFocused();
  for (let step = 0; step < 6; step++) await page.keyboard.press("Enter");
  await expect(page.getByTestId("text-size")).toHaveText("200 %");
  await expect(larger).toHaveAttribute("aria-disabled", "true");
  await expect(larger).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("settings")).toHaveCount(0);
  expect(await size(said)).toBeCloseTo(usual.said * 2, 1);
  const large = (await chip.boundingBox())!;
  expect([large.width, large.height]).toEqual([usual.chip!.width, usual.chip!.height]);

  // One line written fits the field, and a message in it grows the field.
  await input.fill("one");
  const fits = () => input.evaluate((el) => el.scrollHeight - el.clientHeight);
  expect(await fits()).toBeLessThanOrEqual(1);
  await input.fill("one\ntwo\nthree");
  await expect.poll(fits).toBeLessThanOrEqual(1);
  // The field grows as its text does.
  await page.keyboard.press(`${MOD}+0`);
  await expect.poll(() => size(input)).toBeCloseTo(usual.input, 1);
  await expect.poll(fits).toBeLessThanOrEqual(1);
  const small = (await input.boundingBox())!.height;
  for (let step = 0; step < 5; step++) await page.keyboard.press(`${MOD}+=`);
  await expect.poll(() => size(input)).toBeCloseTo(usual.input * 2, 1);
  await expect.poll(fits).toBeLessThanOrEqual(1);
  expect((await input.boundingBox())!.height).toBeGreaterThan(small * 1.7);

  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("style", /--text-scale: 2/);
  await page.keyboard.press(COMMANDS);
  await page.keyboard.type("text size");
  await expect(setting(page, "Conversation text size").getByTestId("palette-end")).toHaveText("200 %");
});
