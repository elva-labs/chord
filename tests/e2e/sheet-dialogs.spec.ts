import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

/**
 * The Resume dialog and an action's text prompt, drawn in the settings'
 * look: a title with a × at its end, which closes as Escape does, and the
 * keys each dialog answers to.
 */

async function open(page: Page) {
  const now = Date.now();
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: [
      { id: "e-1", modified: now - 3_600_000, size: 100, title: "Retry with jitter", cwd: `${PROJECT}/.claude/worktrees/retry-jitter` },
      { id: "e-2", modified: now - 7_200_000, size: 100, title: "Fix the login redirect" },
    ],
  });
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
}

/** The × stands at the end of the title's row, inside the dialog. */
async function closeAtTitleEnd(page: Page, dialog: string, close: string) {
  const box = (await page.getByTestId(dialog).boundingBox())!;
  const title = (await page.getByTestId(dialog).locator("h2").boundingBox())!;
  const x = (await page.getByTestId(close).boundingBox())!;
  expect(x.x).toBeGreaterThan(title.x + title.width);
  expect(x.x + x.width).toBeLessThanOrEqual(box.x + box.width);
  expect(Math.abs(x.y + x.height / 2 - (title.y + title.height / 2))).toBeLessThanOrEqual(2);
  await expect(page.getByTestId(close)).toHaveAccessibleName("Close");
}

test.describe("the Resume dialog", () => {
  test("closes by its ×, by Escape and by the ground around it", async ({ page }) => {
    await open(page);
    await page.getByTestId("earlier-fold").click();
    await expect(page.getByRole("dialog", { name: /^demo: 2 .*sessions to resume$/ })).toBeVisible();
    await closeAtTitleEnd(page, "resume", "resume-close");
    await page.getByTestId("resume-close").click();
    await expect(page.getByTestId("resume")).toHaveCount(0);

    await page.getByTestId("earlier-fold").click();
    await expect(page.getByTestId("resume-filter")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("resume")).toHaveCount(0);

    await page.getByTestId("earlier-fold").click();
    await page.getByTestId("resume-scrim").click({ position: { x: 10, y: 10 } });
    await expect(page.getByTestId("resume")).toHaveCount(0);
  });

  test("walks its rows with the arrows from the filter, says the worktree under a name, and resumes on Enter", async ({ page }) => {
    await open(page);
    await page.getByTestId("earlier-fold").click();
    const rows = page.getByTestId("resume-row");
    await expect(rows).toHaveCount(2);
    // The worktree is the line under the name, not beside it.
    const name = (await rows.first().locator(".label").boundingBox())!;
    const where = (await rows.first().getByTestId("session-where").boundingBox())!;
    await expect(rows.first().getByTestId("session-where")).toHaveText("retry-jitter");
    expect(where.y).toBeGreaterThanOrEqual(name.y + name.height - 1);

    await expect(rows.first()).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("ArrowDown");
    await expect(rows.nth(1)).toHaveAttribute("aria-selected", "true");
    await expect(rows.first()).toHaveAttribute("aria-selected", "false");
    await expect(page.getByTestId("resume-filter")).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await expect(rows.first()).toHaveAttribute("aria-selected", "true");

    await page.getByTestId("resume-filter").fill("login");
    await expect(rows).toHaveCount(1);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("resume")).toHaveCount(0);
    await expect.poll(() => page.evaluate(() =>
          ((window as unknown as { __spawns?: { session?: string }[] }).__spawns ?? []).map((spawn) => spawn.session),
        )).toEqual(["e-2"]);
  });
});

test.describe("an action's text prompt", () => {
  async function ask(page: Page) {
    await page.evaluate(
      (project) =>
        (window as unknown as { __pluginSection: (event: unknown) => void }).__pluginSection({
          source: "src-1",
          plugin: "github",
          section: "Pull request",
          title: "Pull request",
          detail: null,
          project,
          rows: [],
          actions: [{ id: "note", label: "Note", input: [{ id: "body", label: "Note", kind: "text", options: null, placeholder: null }] }],
          folded: false,
          order: 0,
        }),
      PROJECT,
    );
    if ((await page.getByTestId("plugin-section-action").count()) === 0) await page.getByTestId("plugin-fold").click();
    await page.getByTestId("plugin-section-action").click();
    await expect(page.getByTestId("action-text")).toBeFocused();
  }
  const taken = (page: Page) =>
    page.evaluate(() => ((window as unknown as { __pluginActions?: unknown[] }).__pluginActions ?? []).length);

  test("leaves the action alone on its ×, Escape and Cancel, and runs it on Enter", async ({ page }) => {
    await open(page);
    await ask(page);
    await expect(page.getByRole("dialog", { name: "Note" })).toBeVisible();
    await closeAtTitleEnd(page, "action-input", "action-close");
    await page.getByTestId("action-close").click();
    await expect(page.getByTestId("action-input")).toHaveCount(0);

    await ask(page);
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("action-input")).toHaveCount(0);

    await ask(page);
    await page.getByTestId("action-cancel").click();
    await expect(page.getByTestId("action-input")).toHaveCount(0);
    expect(await taken(page)).toBe(0);

    await ask(page);
    // From the field, Tab goes on to Cancel and Run.
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("action-cancel")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("action-run")).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Shift+Tab");
    await expect(page.getByTestId("action-text")).toBeFocused();
    await page.keyboard.type("from the keys");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("action-input")).toHaveCount(0);
    await expect
      .poll(() =>
        page.evaluate(() => {
          const calls = (window as unknown as { __pluginActions: Record<string, unknown>[] }).__pluginActions;
          return calls[calls.length - 1];
        }),
      )
      .toMatchObject({ action: "note", input: { body: "from the keys" } });
  });
});
