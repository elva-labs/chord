import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, asLinux, installFakeCore, sessionBox, sessionRowOf, startNew } from "./fake";

/**
 * One key goes back to the session last on screen, and one starts a new
 * one. The rows of go to in the order they were seen, where Enter lands,
 * and what the key for something new does in each mode, from the keyboard
 * and from the + of the list.
 */

const OTHER = "/home/ada/dev/other";

/** Sessions drawn by the app, each with a composer. */
const IN_CHORD = { ...NO_WORKFLOW, integrated: ["claude-code"] };

const mac = (page: Page) =>
  page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" }));

const palette = (page: Page) => page.getByTestId("palette");
const ready = (page: Page) => page.locator("[data-testid='palette-row'][data-kind='ready']");
const under = (page: Page) => page.getByTestId("palette-group");
const sessionRows = (page: Page) => page.locator("[data-testid='palette-row'][data-kind='session']");
const shell = (page: Page) => page.getByTestId("shell");

async function open(page: Page, more: Record<string, unknown> = {}) {
  await installFakeCore(page, { open: [PROJECT, OTHER], settings: NO_WORKFLOW, ...more });
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
}

/** A new session from the header of a project, on screen once started. */
async function start(page: Page, project: string, number: number) {
  await page.locator(`[data-row="project:${project}"]`).getByTestId("project-new-session").click();
  await startNew(page);
  await expect(sessionBox(page, number, project)).toHaveClass(/\bon\b/);
}

const menuKeys = (page: Page) =>
  page.evaluate(() => Object.keys((window as unknown as { __menuKeys?: Record<string, unknown> }).__menuKeys ?? {}));

test.describe("going back", () => {
  test.beforeEach(async ({ page }) => {
    await mac(page);
    await open(page);
    await start(page, PROJECT, 1);
    await start(page, PROJECT, 2);
    await start(page, OTHER, 1);
  });

  test("goes to the session before, and again to the one it came from", async ({ page }) => {
    await page.keyboard.press("Meta+p");
    await expect(under(page).first()).toHaveText("Last seen");
    await expect(sessionRows(page)).toHaveCount(2);
    await page.keyboard.press("Enter");
    await expect(palette(page)).toHaveCount(0);
    await expect(sessionBox(page, 2, PROJECT)).toHaveClass(/\bon\b/);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    await page.keyboard.press("Meta+p");
    await page.keyboard.press("Enter");
    await expect(sessionBox(page, 1, OTHER)).toHaveClass(/\bon\b/);
  });

  test("keeps the order over a restart", async ({ page }) => {
    await sessionRowOf(page, 1, PROJECT).click();
    await expect(sessionBox(page, 1, PROJECT)).toHaveClass(/\bon\b/);
    const order = await page.evaluate(() => localStorage.getItem("chord.seenSessions"));
    expect(JSON.parse(order!).tokens).toHaveLength(3);
    await page.reload();
    await expect(page.locator("section[data-pane='agent']")).toBeVisible();
    await expect
      .poll(() => page.evaluate(() => localStorage.getItem("chord.seenSessions")))
      .toBe(order);
  });

  test("goes back past the ones only stepped by", async ({ page }) => {
    await start(page, PROJECT, 3);
    const on = page.locator("[data-row^='session:'].on");
    const at = () => on.getAttribute("data-ordinal");
    const passed: (string | null)[] = [];
    for (let step = 0; step < 2; step++) {
      const before = await at();
      await page.keyboard.press("Meta+Shift+ArrowDown");
      await expect.poll(at).not.toBe(before);
      passed.push(await at());
    }
    expect(passed.sort()).toEqual(["1", "2"]);
    await page.keyboard.press("Meta+p");
    await page.keyboard.press("Enter");
    await expect(sessionBox(page, 3, PROJECT)).toHaveClass(/\bon\b/);
  });

  test("puts the list away on the same key, with the keyboard back in the agent", async ({ page }) => {
    await page.keyboard.press("Meta+p");
    await expect(page.getByTestId("palette-field")).toBeFocused();
    await page.keyboard.press("Meta+p");
    await expect(palette(page)).toHaveCount(0);
    await expect(sessionBox(page, 1, OTHER)).toHaveClass(/\bon\b/);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
  });
});

test("goes back to one put away on screen once written in, and past one left without a word", async ({ page }) => {
  await mac(page);
  await open(page, { settings: IN_CHORD });
  await start(page, PROJECT, 1);
  await start(page, PROJECT, 2);
  await start(page, OTHER, 1);
  const earlier = page.getByTestId("earlier-fold");
  const putAway = async () => {
    await sessionBox(page, 1, OTHER).hover();
    await sessionBox(page, 1, OTHER).getByTestId("close-session").click();
    await expect(earlier).toHaveCount(1);
  };
  await putAway();
  await page.locator("[data-testid='composer-input']:visible").fill("Look again");
  await page.keyboard.press("Enter");
  await expect(earlier).toHaveCount(0);
  await sessionRowOf(page, 1, PROJECT).click();
  await expect(sessionBox(page, 1, PROJECT)).toHaveClass(/\bon\b/);
  await page.keyboard.press("Meta+p");
  await expect(sessionRows(page)).toHaveCount(2);
  await page.keyboard.press("Enter");
  await expect(sessionBox(page, 1, OTHER)).toHaveClass(/\bon\b/);
  await putAway();
  await sessionRowOf(page, 2, PROJECT).click();
  await expect(sessionBox(page, 2, PROJECT)).toHaveClass(/\bon\b/);
  await page.keyboard.press("Meta+p");
  await expect(sessionRows(page)).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(sessionBox(page, 1, PROJECT)).toHaveClass(/\bon\b/);
});

test.describe("something new", () => {
  test("is a session in the agent view, in the project on screen, started by Enter", async ({ page }) => {
    await mac(page);
    await open(page);
    await start(page, OTHER, 1);
    await page.keyboard.press("Meta+n");
    await expect(palette(page)).toHaveAttribute("data-mode", "new");
    await expect(ready(page)).toBeVisible();
    await expect(shell(page)).toHaveAttribute("data-mode", "working");
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    // The same key again puts it away, and nothing started.
    await page.keyboard.press("Meta+n");
    await expect(palette(page)).toHaveCount(0);
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await page.keyboard.press("Meta+n");
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(sessionBox(page, 2, OTHER)).toHaveClass(/\bon\b/);
    // And the way back is one key and Enter.
    await page.keyboard.press("Meta+p");
    await page.keyboard.press("Enter");
    await expect(sessionBox(page, 1, OTHER)).toHaveClass(/\bon\b/);
  });

  test("does not start on a key held down", async ({ page }) => {
    await mac(page);
    await open(page);
    await start(page, OTHER, 1);
    await page.keyboard.press("Meta+n");
    await expect(ready(page)).toBeVisible();
    const enter = (repeat: boolean) =>
      page.getByTestId("palette-field").evaluate((field, repeat) => {
        const event = new KeyboardEvent("keydown", { key: "Enter", repeat, bubbles: true, cancelable: true });
        field.dispatchEvent(event);
      }, repeat);
    await enter(true);
    await expect(ready(page)).toBeVisible();
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await enter(false);
    await expect(sessionBox(page, 2, OTHER)).toHaveClass(/\bon\b/);
  });

  for (const look of ["modern", "terminal"])
    test(`says what typing does in words the field holds, ${look}`, async ({ page }) => {
      await mac(page);
      await open(page, { settings: { ...IN_CHORD, look } });
      await start(page, OTHER, 1);
      await page.keyboard.press("Meta+n");
      const field = page.getByTestId("palette-field");
      // The terminal look's letters are too wide for the whole hint in any window.
      if (look === "modern") await expect(field).toHaveAttribute("placeholder", /^Enter starts it, or type an agent/);
      await page.setViewportSize({ width: 480, height: 640 });
      await expect(field).toHaveAttribute(
        "placeholder",
        look === "modern" ? "Enter starts it, or type to change" : "Enter starts it",
      );
      const [words, room] = await field.evaluate((field: HTMLInputElement) => {
        const style = getComputedStyle(field);
        const pen = document.createElement("canvas").getContext("2d")!;
        pen.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
        return [pen.measureText(field.placeholder).width, field.clientWidth];
      });
      expect(words).toBeLessThanOrEqual(room);
    });

  test("lets Backspace take the project out, to pick another", async ({ page }) => {
    await mac(page);
    await open(page);
    await start(page, OTHER, 1);
    await page.keyboard.press("Meta+n");
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("Backspace");
    await expect(ready(page)).toHaveCount(0);
    await expect(page.locator("[data-testid='palette-row'][data-kind='choice']")).toHaveCount(2);
  });

  test("is the same line from the + of the list", async ({ page }) => {
    await open(page);
    await start(page, OTHER, 1);
    await page.getByTestId("new-session").click();
    await expect(ready(page)).toBeVisible();
    await startNew(page);
    await expect(sessionBox(page, 2, OTHER)).toHaveClass(/\bon\b/);
  });

  test("switches from go to and back, one list at a time", async ({ page }) => {
    await mac(page);
    await open(page);
    await start(page, PROJECT, 1);
    await page.keyboard.press("Meta+p");
    await expect(palette(page)).toHaveAttribute("data-mode", "goto");
    await page.keyboard.press("Meta+n");
    await expect(palette(page)).toHaveAttribute("data-mode", "new");
    await page.keyboard.press("Meta+p");
    await expect(palette(page)).toHaveAttribute("data-mode", "goto");
  });

  test("is a file in the editor, and the File menu shows the key at the one it does", async ({ page }) => {
    await mac(page);
    await open(page);
    await start(page, PROJECT, 1);
    await expect.poll(() => menuKeys(page)).toContain("session.new");
    expect(await menuKeys(page)).not.toContain("file.untitled");
    await page.keyboard.press("Meta+Shift+E");
    await expect(shell(page)).toHaveAttribute("data-mode", "editing");
    await expect.poll(() => menuKeys(page)).toContain("file.untitled");
    expect(await menuKeys(page)).not.toContain("session.new");
    await page.keyboard.press("Meta+n");
    await expect(page.getByTestId("editor-tab")).toHaveCount(1);
    await expect(palette(page)).toHaveCount(0);
  });

  test("starts from the File menu in either mode", async ({ page }) => {
    await open(page);
    await start(page, PROJECT, 1);
    await page.getByTestId("mode-editor").click();
    await page.evaluate(() =>
      (window as unknown as { __menuAction: (action: string) => void }).__menuAction("session.new"),
    );
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(sessionBox(page, 2, PROJECT)).toHaveClass(/\bon\b/);
  });

  test("keeps a key the user moved, each then the same in both modes", async ({ page }) => {
    await mac(page);
    await open(page);
    await start(page, PROJECT, 1);
    await page.keyboard.press("Meta+,");
    await page.getByTestId("settings-tab-keys").click();
    await expect(page.getByTestId("chord-note-session.new")).toHaveText("In the agent view");
    await expect(page.getByTestId("chord-note-file.untitled")).toHaveText("In the editor");
    await page.getByTestId("chord-file.untitled").click();
    await page.keyboard.press("Meta+Shift+u");
    await expect(page.getByTestId("chord-note-session.new")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect.poll(() => menuKeys(page)).toEqual(expect.arrayContaining(["session.new", "file.untitled"]));
    await page.keyboard.press("Meta+Shift+E");
    await expect(shell(page)).toHaveAttribute("data-mode", "editing");
    await page.keyboard.press("Meta+n");
    await expect(ready(page)).toBeVisible();
    await expect(page.getByTestId("editor-tab")).toHaveCount(0);
  });

  test("leaves Ctrl+N to a terminal on Windows and Linux, and the settings say so", async ({ page }) => {
    await asLinux(page);
    await open(page);
    await page.keyboard.press("Control+1");
    await page.keyboard.press("Control+n");
    await expect(palette(page)).toHaveAttribute("data-mode", "new");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Control+j");
    await expect(page.locator("section[data-pane='terminal'] .xterm-helper-textarea").first()).toBeFocused();
    await page.keyboard.press("Control+n");
    await expect
      .poll(() =>
        page.evaluate(() =>
          ((window as unknown as { __written?: [string, string][] }).__written ?? []).map(([, data]) => data),
        ),
      )
      .toContain("\u000e");
    await expect(palette(page)).toHaveCount(0);
    await page.keyboard.press("Control+,");
    await page.getByTestId("settings-tab-keys").click();
    await expect(page.getByTestId("chord-note-session.new")).toHaveText(
      "In the agent view. In a terminal the key stays the terminal's",
    );
  });
});
