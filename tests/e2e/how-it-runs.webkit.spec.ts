import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, SETTINGS_FILE, installFakeCore, paletteChoice } from "./fake";

// How a new session runs, in Chord or in a terminal: the line says it, and
// Change opens with the way in use selected, so Enter straight away keeps
// it, however the list is reached.

const WORK = {
  list: { Work: { directories: { "claude-code": "~/.claude-work" } } },
  everywhere: null,
  overrides: { [PROJECT]: "Work" },
};

const WAYS = [
  { way: "in a terminal", other: "in Chord", integrated: [] as string[] },
  { way: "in Chord", other: "in a terminal", integrated: ["claude-code", "codex"] },
];

const rows = (page: Page) => page.getByTestId("palette-row");
const ready = (page: Page) => page.locator("[data-testid='palette-row'][data-kind='ready']");
const change = (page: Page) => page.locator("[data-testid='palette-row'][data-kind='change']");
const chosen = (page: Page) => page.locator("[data-testid='palette-row'][aria-selected='true']");
const line = (page: Page) => ready(page).getByTestId("palette-detail");
const row = (page: Page, harness: string, way: string) =>
  paletteChoice(page, way === "in Chord" ? `${harness} in Chord` : harness);

async function open(page: Page, integrated: string[], more: { agents?: string[]; accounts?: object } = {}) {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: more.agents ?? ["claude-code"],
    integrable: ["claude-code", "codex"],
    settings: { ...NO_WORKFLOW, integrated, ...(more.accounts ? { accounts: more.accounts } : {}) },
  });
  await page.goto("/");
  await ask(page);
}

/** Opens the palette on the project's line. */
async function ask(page: Page) {
  await page.getByTestId("project-new-session").click();
  await expect(ready(page)).toHaveAttribute("aria-selected", "true");
}

/** Change, by its key. */
async function changeByKey(page: Page) {
  await page.keyboard.press("ArrowDown");
  await expect(chosen(page)).toHaveAttribute("data-kind", "change");
  await page.keyboard.press("Enter");
}

/** The way in use is the one row selected, to the eye, to the keyboard and
    to a screen reader, and says why it is. */
async function selected(page: Page, harness: string, way: string, why = "your setting") {
  const own = row(page, harness, way);
  await expect(own).toHaveAttribute("aria-selected", "true");
  await expect(chosen(page)).toHaveCount(1);
  await expect(page.getByTestId("palette-field")).toBeFocused();
  await expect(page.getByTestId("palette-field")).toHaveAttribute("aria-activedescendant", (await own.getAttribute("id"))!);
  await expect(own).toHaveAccessibleName(new RegExp(`^${harness}.*${way}.*${why}$`));
  await expect(page.getByTestId("palette-end").filter({ hasText: /./ })).toHaveText([why]);
}

/** A session came up, and it runs the way named. */
async function runs(page: Page, way: string) {
  await expect(page.getByTestId("palette")).toHaveCount(0);
  if (way === "in Chord") await expect(page.getByTestId("composer-input")).toBeVisible();
  else await expect(page.locator("section[data-pane='agent'] .xterm")).toBeVisible();
}

for (const { way, other, integrated } of WAYS) {
  test.describe(`where sessions start ${way}`, () => {
    test("the line says so, and Change by key keeps it on Enter", async ({ page }) => {
      await open(page, integrated);
      await expect(line(page)).toHaveText(`Claude Code · ${way}`);
      await changeByKey(page);
      // The two ways keep their places, a terminal first.
      await expect(rows(page)).toHaveCount(2);
      await expect(rows(page).first()).toContainText("in a terminal");
      await selected(page, "Claude Code", way);
      await page.keyboard.press("Enter");
      await runs(page, way);
    });

    test("Change by mouse keeps it under a pointer at rest, and it stays marked once the pointer moves on", async ({ page }) => {
      await open(page, integrated);
      // Rows of the list come up where the pointer is.
      const at = (await change(page).boundingBox())!;
      await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
      await page.mouse.down();
      await page.mouse.up();
      await selected(page, "Claude Code", way);
      await page.mouse.move(at.x + at.width / 2 + 3, at.y + at.height / 2);
      await selected(page, "Claude Code", way);

      const box = (await row(page, "Claude Code", other).boundingBox())!;
      await page.mouse.move(box.x + 40, box.y + box.height / 2, { steps: 4 });
      await page.mouse.move(box.x + 90, box.y + box.height / 2, { steps: 4 });
      await expect(row(page, "Claude Code", other)).toHaveAttribute("aria-selected", "true");
      await expect(row(page, "Claude Code", way).getByTestId("palette-end")).toHaveText("your setting");
      await expect(row(page, "Claude Code", other).getByTestId("palette-end")).toHaveText("");
    });

    test("a double click on Change and a key held down start nothing", async ({ page }) => {
      await open(page, integrated);
      await change(page).dblclick();
      await selected(page, "Claude Code", way);
      await page.getByTestId("palette-field").evaluate((field) => {
        field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true }));
      });
      await selected(page, "Claude Code", way);
      await expect(page.getByTestId("session-row")).toHaveCount(0);
    });

    test("it is selected again after Backspace", async ({ page }) => {
      await open(page, integrated);
      await changeByKey(page);
      await page.keyboard.press(way === "in Chord" ? "ArrowUp" : "ArrowDown");
      await expect(row(page, "Claude Code", other)).toHaveAttribute("aria-selected", "true");
      await page.keyboard.press("Backspace");
      await expect(ready(page)).toHaveAttribute("aria-selected", "true");
      await changeByKey(page);
      await selected(page, "Claude Code", way);
      await page.keyboard.press("Enter");
      await runs(page, way);
    });

    test("it is selected after the account, and after stepping back to the account", async ({ page }) => {
      await open(page, integrated, { accounts: WORK });
      await expect(line(page)).toHaveText(`Work account · Claude Code · ${way} · Work login`);
      const hints = page.getByTestId("palette-hints");
      await changeByKey(page);
      await expect(paletteChoice(page, "Work")).toHaveAttribute("aria-selected", "true");
      await expect(hints).toContainText("choose");
      await page.keyboard.press("Enter");
      await selected(page, "Claude Code", way);
      await expect(hints).toContainText("start");
      await page.keyboard.press("Backspace");
      await expect(paletteChoice(page, "Work")).toHaveAttribute("aria-selected", "true");
      await page.keyboard.press("Enter");
      await selected(page, "Claude Code", way);
      await page.keyboard.press("Enter");
      await runs(page, way);
    });

    test("with several harnesses it is the one in use, on its way", async ({ page }) => {
      await open(page, integrated, { agents: ["claude-code", "codex"] });
      await changeByKey(page);
      await expect(rows(page)).toHaveCount(4);
      await selected(page, "Claude Code", way);
      await row(page, "Codex", way).click();
      await runs(page, way);

      await ask(page);
      await expect(line(page)).toHaveText(`Codex · ${way}`);
      await changeByKey(page);
      await selected(page, "Codex", way, "last picked");
    });

    test("a way picked is the project's from then on, until the setting is switched", async ({ page }) => {
      await open(page, integrated);
      await changeByKey(page);
      await row(page, "Claude Code", other).click();
      await runs(page, other);

      await page.reload();
      await ask(page);
      await expect(line(page)).toHaveText(`Claude Code · ${other}`);
      await changeByKey(page);
      await selected(page, "Claude Code", other, "last picked");
      await page.keyboard.press("Escape");

      await setIntegrated(page, integrated.length > 0 ? [] : ["claude-code"]);
      await setIntegrated(page, integrated);
      await ask(page);
      await expect(line(page)).toHaveText(`Claude Code · ${way}`);
      await changeByKey(page);
      await selected(page, "Claude Code", way);
    });
  });
}

/** The settings' harnesses in Chord, changed from outside the window. */
async function setIntegrated(page: Page, to: string[]) {
  await page.evaluate(
    ([key, to]) => {
      const next = { ...JSON.parse(localStorage.getItem(key as string) ?? "{}"), integrated: to };
      localStorage.setItem(key as string, JSON.stringify(next));
      (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged(next);
    },
    [SETTINGS_FILE, to] as const,
  );
}

for (const where of ["on the line", "under Change"]) {
  test(`typing a way ${where} changes the way and not the harness in use`, async ({ page }) => {
    await open(page, ["claude-code", "codex"], { agents: ["claude-code", "codex"] });
    await changeByKey(page);
    await row(page, "Codex", "in Chord").click();
    await runs(page, "in Chord");

    await ask(page);
    await expect(line(page)).toHaveText("Codex · in Chord");
    if (where === "under Change") await changeByKey(page);
    await page.keyboard.type("cod");
    await expect(row(page, "Codex", "in Chord")).toHaveAttribute("aria-selected", "true");
    await page.getByTestId("palette-field").fill("term");
    await expect(rows(page)).toHaveCount(2);
    await expect(row(page, "Codex", "in a terminal")).toHaveAttribute("aria-selected", "true");
    await expect(chosen(page)).toHaveCount(1);
    await page.keyboard.press("Enter");
    await runs(page, "in a terminal");
    await ask(page);
    await expect(line(page)).toHaveText("Codex · in a terminal");
  });
}

test("a cursor not moved follows a setting switched while the list is open, and one moved stays", async ({ page }) => {
  await open(page, []);
  await changeByKey(page);
  await selected(page, "Claude Code", "in a terminal");
  await setIntegrated(page, ["claude-code"]);
  await selected(page, "Claude Code", "in Chord");

  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowDown");
  await setIntegrated(page, []);
  await expect(row(page, "Claude Code", "in a terminal").getByTestId("palette-end")).toHaveText("your setting");
  await expect(row(page, "Claude Code", "in Chord")).toHaveAttribute("aria-selected", "true");
});

test("an agent picked where sessions start in a terminal starts in Chord that once, and the list says so", async ({ page }) => {
  await open(page, []);
  await page.locator("[data-testid='palette-row'][data-kind='as']").click();
  await page.keyboard.type("reviewer");
  const reviewer = paletteChoice(page, "Reviewer");
  await expect(reviewer).toHaveAttribute("aria-selected", "true");
  await expect(page.getByTestId("palette-once")).toBeVisible();
  await expect(reviewer).toHaveAccessibleName(/Starts in Chord, this time only/);
  await page.setViewportSize({ width: 520, height: 700 });
  await expect(page.getByTestId("palette-side")).toBeHidden();
  await expect(page.getByTestId("palette-once-below")).toBeVisible();
  await page.keyboard.press("Enter");
  await runs(page, "in Chord");
  await page.setViewportSize({ width: 1440, height: 900 });

  await ask(page);
  await expect(line(page)).toHaveText("Claude Code · in a terminal");
});
